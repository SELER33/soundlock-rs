/// Pure DSP/limiter math module — zero OS dependencies, fully unit-tested.
///
/// Key improvements over original SoundLock.exe:
/// 1. O(1) RingBuffer with periodic exact re-summation (no 1196-byte memmove per tick, no float drift).
/// 2. True dB-domain gain reduction (eliminates linear-peak vs log-scalar distortion).
/// 3. Instant Attack + smooth configurable dB/s Release envelope.
/// 4. Arbitrary channel count support + optional Stereo Link (prevents stereo image shifting).
/// 5. Smooth baseline takeover on external volume change (no 3-second disable/ear-blast).

pub const MIN_PEAK_LINEAR: f32 = 1e-5;
pub const FLOOR_DB: f32 = -100.0;
/// Unified perceptual reference range so the same slider percentage maps to
/// the exact same dB ceiling across audio devices with different hardware ranges.
pub const REF_MIN_DB: f32 = -60.0;
pub const REF_MAX_DB: f32 = 0.0;

#[inline]
pub fn linear_to_db(linear: f32) -> f32 {
    if linear <= MIN_PEAK_LINEAR {
        FLOOR_DB
    } else {
        20.0 * linear.log10()
    }
}

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if db <= FLOOR_DB {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

/// Maps a perceptual slider percentage (0..=100) to a consistent dB ceiling
/// using the unified [-60 dB, 0 dB] reference range, clamped to the device's
/// supported [device_min_db, min(device_max_db, 0 dB)] bounds.
///
/// With `p^0.45` over [-60, 0] dB:
/// - 100% =  0.0 dB
/// -  70% ≈ -8.9 dB
/// -  50% ≈ -16.1 dB
/// -  25% ≈ -27.8 dB
/// -   0% = device minimum dB (full attenuation floor)
#[inline]
pub fn percent_to_db(percent: u32, device_min_db: f32, device_max_db: f32) -> f32 {
    let ceiling_max = device_max_db.min(REF_MAX_DB);
    let floor_min = device_min_db.min(ceiling_max);
    let p = (percent.min(100) as f32) / 100.0;
    if p <= 0.0 {
        return floor_min;
    }
    if p >= 1.0 {
        return ceiling_max;
    }
    let curved = p.powf(0.45);
    let ref_db = REF_MIN_DB + curved * (REF_MAX_DB - REF_MIN_DB);
    ref_db.clamp(floor_min, ceiling_max)
}

/// Inverse mapping from dB to perceptual slider position 0.0..=1.0 for meter rendering,
/// aligned 1:1 with `percent_to_db` over the unified [-60 dB, 0 dB] reference range.
#[inline]
pub fn db_to_meter_pos(db: f32, _device_min_db: f32, _device_max_db: f32) -> f32 {
    let range = REF_MAX_DB - REF_MIN_DB;
    let norm = ((db - REF_MIN_DB) / range).clamp(0.0, 1.0);
    norm.powf(1.0 / 0.45).clamp(0.0, 1.0)
}

/// Fixed-capacity O(1) ring buffer with drift-free running mean.
#[derive(Debug, Clone)]
pub struct RingBuffer {
    buf: Vec<f32>,
    cap: usize,
    head: usize,
    len: usize,
    sum: f64,
    ops_since_resum: u32,
}

impl RingBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            buf: vec![0.0; cap],
            cap,
            head: 0,
            len: 0,
            sum: 0.0,
            ops_since_resum: 0,
        }
    }

    pub fn resize_capacity(&mut self, new_capacity: usize) {
        let new_cap = new_capacity.max(1);
        if new_cap == self.cap {
            return;
        }
        *self = Self::new(new_cap);
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
        self.sum = 0.0;
        self.ops_since_resum = 0;
    }

    pub fn push(&mut self, value: f32) {
        if self.len == self.cap {
            let old = self.buf[self.head];
            self.sum -= old as f64;
        } else {
            self.len += 1;
        }
        self.buf[self.head] = value;
        self.sum += value as f64;
        self.head = (self.head + 1) % self.cap;

        self.ops_since_resum += 1;
        // Periodically recompute exact sum to eliminate cumulative floating-point drift
        if self.ops_since_resum >= 4096 {
            self.sum = self.buf[..self.len].iter().map(|&v| v as f64).sum();
            self.ops_since_resum = 0;
        }
    }

    pub fn mean(&self) -> f32 {
        if self.len == 0 {
            0.0
        } else {
            (self.sum / self.len as f64).max(0.0) as f32
        }
    }
}

/// Per-channel (or master) limiter state operating in dB domain.
#[derive(Debug, Clone)]
pub struct ChannelLimiter {
    history: RingBuffer,
    /// Current applied gain reduction in dB (>= 0.0; 0.0 means no attenuation).
    pub current_gr_db: f32,
    /// Peak hold for UI meter visualization (0.0..=1.0).
    pub peak_hold: f32,
    pub peak_hold_timer: f32,
}

impl ChannelLimiter {
    pub fn new(window_samples: usize) -> Self {
        Self {
            history: RingBuffer::new(window_samples),
            current_gr_db: 0.0,
            peak_hold: 0.0,
            peak_hold_timer: 0.0,
        }
    }

    pub fn set_window_samples(&mut self, window_samples: usize) {
        self.history.resize_capacity(window_samples);
    }

    pub fn reset(&mut self) {
        self.history.clear();
        self.current_gr_db = 0.0;
        self.peak_hold = 0.0;
        self.peak_hold_timer = 0.0;
    }

    /// Computes desired gain reduction in dB (>= 0.0) for a pre-volume endpoint peak.
    ///
    /// - `peak_linear`: pre-endpoint-volume PCM peak `[0.0, 1.0]`
    /// - `base_db`: user's baseline volume in dB
    /// - `threshold_db`: target ceiling in dB
    /// - `release_db_per_sec`: maximum recovery speed in dB/sec
    /// - `dt_sec`: elapsed time since last tick in seconds
    /// - `use_window`: whether moving average smoothing is enabled (`window_ms > 0`)
    pub fn process_endpoint(
        &mut self,
        peak_linear: f32,
        base_db: f32,
        threshold_db: f32,
        release_db_per_sec: f32,
        dt_sec: f32,
        use_window: bool,
    ) -> f32 {
        let peak = peak_linear.clamp(0.0, 1.0);
        if use_window {
            self.history.push(peak);
        }

        let instant_peak_db = linear_to_db(peak);
        let avg_peak_db = if use_window {
            linear_to_db(self.history.mean())
        } else {
            FLOOR_DB
        };

        // Effective output dB if unattenuated at base_db
        let instant_out_db = base_db + instant_peak_db;
        let avg_out_db = base_db + avg_peak_db;

        // Instantaneous required gain reduction (>= 0)
        let gr_instant = (instant_out_db - threshold_db).max(0.0);
        // Windowed average hold prevents jarring pumping during loud passages
        let gr_avg = (avg_out_db - threshold_db).max(0.0);

        let desired_gr = gr_instant.max(gr_avg);

        // Instant Attack (clamp spikes on the very first tick), smooth Release (ramp down GR)
        if desired_gr >= self.current_gr_db {
            self.current_gr_db = desired_gr;
        } else {
            let max_recovery = (release_db_per_sec * dt_sec).max(0.01);
            self.current_gr_db = (self.current_gr_db - max_recovery).max(desired_gr).max(0.0);
        }

        self.current_gr_db
    }

    /// Updates peak hold for UI visualization.
    pub fn update_peak_hold(&mut self, meter_pos: f32, dt_sec: f32) -> f32 {
        let pos = meter_pos.clamp(0.0, 1.0);
        if pos >= self.peak_hold {
            self.peak_hold = pos;
            self.peak_hold_timer = 0.65; // hold peak for 650ms
        } else if self.peak_hold_timer > 0.0 {
            self.peak_hold_timer -= dt_sec;
        } else {
            self.peak_hold = (self.peak_hold - 0.85 * dt_sec).max(pos).max(0.0);
        }
        self.peak_hold
    }
}

/// Computes Per-App session target volume `[0.0, base_vol]`.
/// Session `IAudioMeterInformation` reports peak AFTER `ISimpleAudioVolume` scaling,
/// so we recover the unattenuated signal level `raw_peak = post_peak / current_vol`.
pub fn process_session_limiter(
    limiter: &mut ChannelLimiter,
    post_session_peak: f32,
    current_session_vol: f32,
    base_session_vol: f32,
    endpoint_base_db: f32,
    threshold_db: f32,
    release_db_per_sec: f32,
    dt_sec: f32,
    use_window: bool,
) -> f32 {
    let eff_vol = current_session_vol.max(0.002);
    let raw_peak = (post_session_peak.clamp(0.0, 1.0) / eff_vol).min(4.0);
    // Unattenuated session peak at base_session_vol
    let unattenuated_peak = (raw_peak * base_session_vol).clamp(0.0, 1.0);

    let gr_db = limiter.process_endpoint(
        unattenuated_peak,
        endpoint_base_db,
        threshold_db,
        release_db_per_sec,
        dt_sec,
        use_window,
    );

    if gr_db <= 0.01 {
        base_session_vol.clamp(0.0, 1.0)
    } else {
        let gain_linear = db_to_linear(-gr_db);
        (base_session_vol * gain_linear).clamp(0.002, base_session_vol.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_mean_and_wrap() {
        let mut rb = RingBuffer::new(4);
        rb.push(1.0);
        rb.push(3.0);
        assert!((rb.mean() - 2.0).abs() < 1e-5);
        rb.push(5.0);
        rb.push(7.0);
        assert!((rb.mean() - 4.0).abs() < 1e-5);
        // Wraps around, evicting 1.0
        rb.push(9.0);
        assert!((rb.mean() - 6.0).abs() < 1e-5);
    }

    #[test]
    fn test_db_domain_exact_limiting() {
        let mut lim = ChannelLimiter::new(100);
        // Baseline 0 dB, threshold -12 dB, loud 0 dBFS peak (linear 1.0)
        let gr = lim.process_endpoint(1.0, 0.0, -12.0, 24.0, 0.004, false);
        assert!((gr - 12.0).abs() < 1e-3, "Expected 12 dB GR, got {gr}");

        // Quiet signal (-20 dBFS, linear 0.1) -> GR should release smoothly, not snap to 0
        let gr_next = lim.process_endpoint(0.1, 0.0, -12.0, 24.0, 0.05, false);
        assert!(
            (gr_next - 10.8).abs() < 1e-2,
            "Expected smooth release to ~10.8 dB, got {gr_next}"
        );
    }

    #[test]
    fn test_no_attenuation_below_threshold() {
        let mut lim = ChannelLimiter::new(50);
        // Baseline -15 dB, threshold -12 dB -> even 0 dBFS should have 0 GR
        let gr = lim.process_endpoint(1.0, -15.0, -12.0, 24.0, 0.004, true);
        assert_eq!(gr, 0.0);
    }

    #[test]
    fn test_per_app_session_limiter() {
        let mut lim = ChannelLimiter::new(50);
        // Full-scale peak with base_vol=1.0, endpoint 0 dB, threshold -6.02 dB (~0.5 linear)
        let target = process_session_limiter(&mut lim, 1.0, 1.0, 1.0, 0.0, -6.0206, 24.0, 0.004, false);
        assert!((target - 0.5).abs() < 0.01, "Expected ~0.5, got {target}");
    }

    #[test]
    fn test_cross_device_threshold_consistency() {
        // 70% must produce identical dB ceiling across devices with -65..0, -96..0, and -96..+6 ranges
        let db_a = percent_to_db(70, -65.25, 0.0);
        let db_b = percent_to_db(70, -96.0, 0.0);
        let db_c = percent_to_db(70, -96.0, 6.0);
        assert!((db_a - db_b).abs() < 1e-5);
        assert!((db_a - db_c).abs() < 1e-5);
        assert!((db_a - (-8.90)).abs() < 0.1, "70% should be ~-8.9 dB, got {db_a}");

        // 100% must never exceed 0 dB even on positive-gain hardware endpoints
        assert_eq!(percent_to_db(100, -96.0, 6.0), 0.0);

        // Meter position aligns 1:1 with threshold slider
        for pct in [10u32, 25, 50, 70, 90, 100] {
            let db = percent_to_db(pct, -65.25, 0.0);
            let pos = db_to_meter_pos(db, -65.25, 0.0);
            assert!(
                (pos - pct as f32 / 100.0).abs() < 1e-3,
                "pct={pct}, db={db}, pos={pos}"
            );
        }
    }
}
