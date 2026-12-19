pub mod limiter;

use crate::config::{AppConfig, LimiterMode, RestoreState};
use limiter::{db_to_meter_pos, linear_to_db, percent_to_db, process_session_limiter, ChannelLimiter};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{implement, Interface, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, S_OK, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    IAudioMeterInformation,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    ISimpleAudioVolume, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, EDataFlow, ERole,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateGuid, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateWaitableTimerExW, GetCurrentThread, OpenProcess,
    QueryFullProcessImageNameW, SetEvent, SetThreadPriority, SetWaitableTimer,
    WaitForMultipleObjects, WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, THREAD_PRIORITY_ABOVE_NORMAL,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_AUDIO_STATE: u32 = 0x8000 + 10;

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub pid: u32,
    pub name: String,
    pub peak: f32,
    pub gr_db: f32,
    pub excluded: bool,
}

#[derive(Debug, Clone)]
pub struct AudioSnapshot {
    pub enabled: bool,
    pub active_device_id: Option<String>,
    pub active_device_name: String,
    pub is_default_device: bool,
    pub devices: Vec<DeviceInfo>,
    pub channel_count: usize,
    pub channel_peaks: Vec<f32>,
    pub channel_holds: Vec<f32>,
    pub master_peak: f32,
    pub master_hold: f32,
    pub gain_reduction_db: f32,
    pub is_limiting: bool,
    pub min_db: f32,
    pub max_db: f32,
    pub threshold_db: f32,
    pub base_master_db: f32,
    pub muted: bool,
    pub sessions: Vec<SessionInfo>,
}

impl Default for AudioSnapshot {
    fn default() -> Self {
        Self {
            enabled: false,
            active_device_id: None,
            active_device_name: String::new(),
            is_default_device: true,
            devices: Vec::new(),
            channel_count: 2,
            channel_peaks: vec![0.0; 2],
            channel_holds: vec![0.0; 2],
            master_peak: 0.0,
            master_hold: 0.0,
            gain_reduction_db: 0.0,
            is_limiting: false,
            min_db: -65.25,
            max_db: 0.0,
            threshold_db: -12.0,
            base_master_db: 0.0,
            muted: false,
            sessions: Vec::new(),
        }
    }
}

pub enum AudioCommand {
    SetEnabled(bool),
    UpdateConfig(AppConfig),
    SetUiVisible(bool),
    RefreshSessions,
    Shutdown,
}

enum InternalEvent {
    DevicesChanged,
    DefaultDeviceChanged,
    ExternalVolumeChange {
        muted: bool,
    },
}

struct SendHandle(HANDLE);
unsafe impl Send for SendHandle {}
unsafe impl Sync for SendHandle {}

pub struct AudioEngineHandle {
    tx: mpsc::Sender<AudioCommand>,
    wake_event: Arc<SendHandle>,
    pub snapshot: Arc<Mutex<AudioSnapshot>>,
    pub enabled_flag: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl AudioEngineHandle {
    pub fn start(initial_config: AppConfig, ui_hwnd: HWND) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let wake_handle = unsafe {
            CreateEventW(None, false, false, PCWSTR::null())
                .map_err(|e| format!("CreateEventW failed: {e}"))?
        };
        let wake_event = Arc::new(SendHandle(wake_handle));
        let snapshot = Arc::new(Mutex::new(AudioSnapshot::default()));
        let enabled_flag = Arc::new(AtomicBool::new(initial_config.auto_enable));

        let wake_clone = wake_event.clone();
        let snap_clone = snapshot.clone();
        let enabled_clone = enabled_flag.clone();
        let hwnd_raw = ui_hwnd.0 as isize;

        let join = thread::Builder::new()
            .name("soundlock-audio".to_string())
            .spawn(move || {
                run_audio_thread(
                    initial_config,
                    rx,
                    wake_clone,
                    snap_clone,
                    enabled_clone,
                    HWND(hwnd_raw as *mut _),
                );
            })
            .map_err(|e| {
                unsafe {
                    let _ = CloseHandle(wake_handle);
                }
                format!("Failed to spawn audio thread: {e}")
            })?;

        Ok(Self {
            tx,
            wake_event,
            snapshot,
            enabled_flag,
            join: Some(join),
        })
    }

    pub fn send(&self, cmd: AudioCommand) {
        if let AudioCommand::SetEnabled(e) = &cmd {
            self.enabled_flag.store(*e, Ordering::Relaxed);
        }
        let _ = self.tx.send(cmd);
        unsafe {
            let _ = SetEvent(self.wake_event.0);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled_flag.load(Ordering::Relaxed)
    }

    /// Idempotent shutdown: sends Shutdown, joins audio thread so all volumes are
    /// guaranteed restored, and closes the wake handle exactly once.
    pub fn shutdown(&mut self) {
        if let Some(j) = self.join.take() {
            self.send(AudioCommand::Shutdown);
            let _ = j.join();
            unsafe {
                let _ = CloseHandle(self.wake_event.0);
            }
        }
    }
}

impl Drop for AudioEngineHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[implement(IMMNotificationClient)]
struct DeviceNotifyClient {
    tx: mpsc::Sender<InternalEvent>,
    wake: Arc<SendHandle>,
}

impl IMMNotificationClient_Impl for DeviceNotifyClient_Impl {
    fn OnDeviceStateChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _dwnewstate: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(InternalEvent::DevicesChanged);
        unsafe {
            let _ = SetEvent(self.wake.0);
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(InternalEvent::DevicesChanged);
        unsafe {
            let _ = SetEvent(self.wake.0);
        }
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(InternalEvent::DevicesChanged);
        unsafe {
            let _ = SetEvent(self.wake.0);
        }
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && role == eConsole {
            let _ = self.tx.send(InternalEvent::DefaultDeviceChanged);
            unsafe {
                let _ = SetEvent(self.wake.0);
            }
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeNotifyClient {
    app_guid: GUID,
    tx: mpsc::Sender<InternalEvent>,
    wake: Arc<SendHandle>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeNotifyClient_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if pnotify.is_null() {
            return Ok(());
        }
        unsafe {
            let data = &*pnotify;
            if data.guidEventContext != self.app_guid {
                let _ = self.tx.send(InternalEvent::ExternalVolumeChange {
                    muted: data.bMuted.as_bool(),
                });
                let _ = SetEvent(self.wake.0);
            }
        }
        Ok(())
    }
}

struct TrackedSession {
    pid: u32,
    name: String,
    vol: ISimpleAudioVolume,
    meter: IAudioMeterInformation,
    base_vol: f32,
    last_set_vol: f32,
    limiter: ChannelLimiter,
    last_peak: f32,
    last_gr_db: f32,
}

struct ActiveEndpoint {
    id: String,
    name: String,
    app_guid: GUID,
    callbacks_released: bool,
    restore_state_dirty: bool,
    endpoint_vol: IAudioEndpointVolume,
    meter: IAudioMeterInformation,
    session_mgr: Option<IAudioSessionManager2>,
    vol_cb: IAudioEndpointVolumeCallback,
    min_db: f32,
    max_db: f32,
    channel_count: usize,
    base_master_db: f32,
    last_set_master_db: f32,
    base_channel_dbs: Vec<f32>,
    last_set_channel_dbs: Vec<f32>,
    muted: bool,
    master_limiter: ChannelLimiter,
    channel_limiters: Vec<ChannelLimiter>,
    sessions: HashMap<u32, TrackedSession>,
    last_session_scan: Instant,
}

impl Drop for ActiveEndpoint {
    fn drop(&mut self) {
        let guid = self.app_guid;
        self.restore_volumes(&guid);
        self.release_callbacks();
    }
}

impl ActiveEndpoint {
    fn release_callbacks(&mut self) {
        if !self.callbacks_released {
            self.callbacks_released = true;
            unsafe {
                let _ = self
                    .endpoint_vol
                    .UnregisterControlChangeNotify(&self.vol_cb);
            }
        }
    }

    fn capture_baselines(&mut self) {
        unsafe {
            if let Ok(db) = self.endpoint_vol.GetMasterVolumeLevel() {
                self.base_master_db = db.clamp(self.min_db, self.max_db);
                self.last_set_master_db = self.base_master_db;
            }
            if let Ok(m) = self.endpoint_vol.GetMute() {
                self.muted = m.as_bool();
            }
            self.base_channel_dbs.resize(self.channel_count, self.base_master_db);
            self.last_set_channel_dbs
                .resize(self.channel_count, self.base_master_db);
            for ch in 0..self.channel_count {
                if let Ok(db) = self.endpoint_vol.GetChannelVolumeLevel(ch as u32) {
                    let clamped = db.clamp(self.min_db, self.max_db);
                    self.base_channel_dbs[ch] = clamped;
                    self.last_set_channel_dbs[ch] = clamped;
                }
            }
        }
        self.master_limiter.reset();
        for lim in &mut self.channel_limiters {
            lim.reset();
        }
        self.clear_restore_state();
    }

    fn restore_volumes(&mut self, app_guid: &GUID) {
        unsafe {
            if (self.last_set_master_db - self.base_master_db).abs() > 0.05 {
                let _ = self
                    .endpoint_vol
                    .SetMasterVolumeLevel(self.base_master_db, app_guid);
                self.last_set_master_db = self.base_master_db;
            }
            for ch in 0..self.channel_count {
                if ch < self.base_channel_dbs.len()
                    && ch < self.last_set_channel_dbs.len()
                    && (self.last_set_channel_dbs[ch] - self.base_channel_dbs[ch]).abs() > 0.05
                {
                    let _ = self.endpoint_vol.SetChannelVolumeLevel(
                        ch as u32,
                        self.base_channel_dbs[ch],
                        app_guid,
                    );
                    self.last_set_channel_dbs[ch] = self.base_channel_dbs[ch];
                }
            }
            for sess in self.sessions.values_mut() {
                if (sess.last_set_vol - sess.base_vol).abs() > 0.005 {
                    let _ = sess.vol.SetMasterVolume(sess.base_vol, app_guid);
                    sess.last_set_vol = sess.base_vol;
                }
                sess.limiter.reset();
                sess.last_gr_db = 0.0;
            }
        }
        self.master_limiter.reset();
        for lim in &mut self.channel_limiters {
            lim.reset();
        }
        self.clear_restore_state();
    }

    fn mark_restore_state(&mut self, mode: LimiterMode) {
        if !self.restore_state_dirty {
            RestoreState {
                device_id: self.id.clone(),
                mode,
                base_master_db: self.base_master_db,
                base_channel_dbs: self.base_channel_dbs.clone(),
            }
            .save();
            self.restore_state_dirty = true;
        }
    }

    fn clear_restore_state(&mut self) {
        if self.restore_state_dirty {
            RestoreState::clear();
            self.restore_state_dirty = false;
        }
    }

    fn set_window_samples(&mut self, samples: usize) {
        self.master_limiter.set_window_samples(samples);
        for lim in &mut self.channel_limiters {
            lim.set_window_samples(samples);
        }
        for sess in self.sessions.values_mut() {
            sess.limiter.set_window_samples(samples);
        }
    }

    fn refresh_sessions(&mut self, window_samples: usize) {
        let Some(ref mgr) = self.session_mgr else {
            return;
        };
        self.last_session_scan = Instant::now();
        let mut alive_pids = Vec::new();
        unsafe {
            let Ok(enumerator) = mgr.GetSessionEnumerator() else {
                return;
            };
            let Ok(count) = enumerator.GetCount() else {
                return;
            };
            for i in 0..count {
                let Ok(ctrl) = enumerator.GetSession(i) else {
                    continue;
                };
                let Ok(state) = ctrl.GetState() else {
                    continue;
                };
                if state != AudioSessionStateActive {
                    continue;
                }
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                // IsSystemSoundsSession() returns S_OK (0) for system sounds and
                // S_FALSE (1) for normal apps. Both have HRESULT::is_ok() == true,
                // so we MUST compare explicitly against S_OK!
                if is_system_sounds_hr(ctrl2.IsSystemSoundsSession()) {
                    continue;
                }
                let Ok(pid) = ctrl2.GetProcessId() else {
                    continue;
                };
                if pid == 0 {
                    continue;
                }
                alive_pids.push(pid);

                if !self.sessions.contains_key(&pid) {
                    let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else {
                        continue;
                    };
                    let Ok(meter) = ctrl.cast::<IAudioMeterInformation>() else {
                        continue;
                    };
                    let cur_vol = vol.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                    let name = get_process_exe_name(pid).unwrap_or_else(|| format!("PID {}", pid));
                    self.sessions.insert(
                        pid,
                        TrackedSession {
                            pid,
                            name,
                            vol,
                            meter,
                            base_vol: cur_vol,
                            last_set_vol: cur_vol,
                            limiter: ChannelLimiter::new(window_samples),
                            last_peak: 0.0,
                            last_gr_db: 0.0,
                        },
                    );
                }
            }
        }
        self.sessions.retain(|pid, _| alive_pids.contains(pid));
    }
}

fn get_process_exe_name(pid: u32) -> Option<String> {
    unsafe {
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            hproc,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(hproc);
        if res.is_ok() && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let file = full.rsplit(['\\', '/']).next().unwrap_or(&full);
            Some(file.to_string())
        } else {
            None
        }
    }
}

fn get_device_id(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let raw = dev.GetId().ok()?;
        let s = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        s
    }
}

fn get_device_friendly_name(dev: &IMMDevice) -> String {
    unsafe {
        if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
            if let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) {
                if let Ok(pwstr) = PropVariantToStringAlloc(&prop) {
                    let s = pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pwstr.0 as *const _));
                    if !s.is_empty() {
                        return s;
                    }
                }
            }
        }
    }
    "Unknown Output Device".to_string()
}

fn enumerate_devices(enumerator: &IMMDeviceEnumerator) -> (Vec<DeviceInfo>, Option<String>) {
    let mut list = Vec::new();
    let default_id = unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|d| get_device_id(&d))
    };

    unsafe {
        if let Ok(coll) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = coll.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(dev) = coll.Item(i) {
                    if let Some(id) = get_device_id(&dev) {
                        let name = get_device_friendly_name(&dev);
                        let is_default = default_id.as_deref() == Some(id.as_str());
                        list.push(DeviceInfo {
                            id,
                            name,
                            is_default,
                        });
                    }
                }
            }
        }
    }
    (list, default_id)
}

fn open_endpoint(
    enumerator: &IMMDeviceEnumerator,
    target_device_id: Option<&str>,
    app_guid: GUID,
    int_tx: &mpsc::Sender<InternalEvent>,
    wake: &Arc<SendHandle>,
    window_samples: usize,
) -> Option<ActiveEndpoint> {
    unsafe {
        let device: IMMDevice = if let Some(id) = target_device_id {
            let wide = crate::config::to_wide(id);
            enumerator
                .GetDevice(PCWSTR(wide.as_ptr()))
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eConsole))
                .ok()?
        } else {
            enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()?
        };

        let id = get_device_id(&device)?;
        let name = get_device_friendly_name(&device);
        let endpoint_vol: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None).ok()?;
        let session_mgr: Option<IAudioSessionManager2> = device.Activate(CLSCTX_ALL, None).ok();

        let mut min_db = -65.25f32;
        let mut max_db = 0.0f32;
        let mut inc_db = 0.0f32;
        let _ = endpoint_vol.GetVolumeRange(&mut min_db, &mut max_db, &mut inc_db);
        if max_db <= min_db {
            min_db = -65.25;
            max_db = 0.0;
        }

        let ch_count = meter
            .GetMeteringChannelCount()
            .or_else(|_| endpoint_vol.GetChannelCount())
            .unwrap_or(2)
            .clamp(1, 64) as usize;

        let vol_cb: IAudioEndpointVolumeCallback = VolumeNotifyClient {
            app_guid,
            tx: int_tx.clone(),
            wake: wake.clone(),
        }
        .into();
        let _ = endpoint_vol.RegisterControlChangeNotify(&vol_cb);

        let mut ep = ActiveEndpoint {
            id,
            name,
            app_guid,
            callbacks_released: false,
            restore_state_dirty: false,
            endpoint_vol,
            meter,
            session_mgr,
            vol_cb,
            min_db,
            max_db,
            channel_count: ch_count,
            base_master_db: 0.0,
            last_set_master_db: 0.0,
            base_channel_dbs: vec![0.0; ch_count],
            last_set_channel_dbs: vec![0.0; ch_count],
            muted: false,
            master_limiter: ChannelLimiter::new(window_samples),
            channel_limiters: (0..ch_count)
                .map(|_| ChannelLimiter::new(window_samples))
                .collect(),
            sessions: HashMap::new(),
            last_session_scan: Instant::now() - Duration::from_secs(5),
        };
        ep.capture_baselines();
        Some(ep)
    }
}

/// Active reactive polling period (~200 Hz, tracks Windows ~10ms audio engine updates with low jitter).
const ACTIVE_TICK_MS: i64 = 5;
/// Low-power standby polling period (20 Hz) after continuous silence while UI is hidden.
const SILENT_TICK_MS: i64 = 50;
/// Duration of silence before stepping down from active polling to low-power standby.
const SILENCE_STANDBY_DELAY: Duration = Duration::from_secs(2);

#[inline]
fn is_system_sounds_hr(hr: HRESULT) -> bool {
    hr == S_OK
}

fn window_ms_to_samples(window_ms: u32) -> usize {
    ((window_ms as usize) / (ACTIVE_TICK_MS as usize)).max(1)
}

/// Recovers endpoint volume if a previous run terminated abnormally (e.g. Task Manager kill
/// or power loss) while actively attenuating Master or Per-Channel volume.
/// Only raises volume back toward the saved baseline when current volume is still lower and
/// the endpoint is not muted, so manual user adjustments above baseline or explicit mutes are respected.
fn recover_previous_volume_if_needed(enumerator: &IMMDeviceEnumerator, app_guid: &GUID) {
    let Some(pending) = RestoreState::load() else {
        return;
    };
    // Clear immediately so a disconnected/stale device never loops recovery on future starts
    RestoreState::clear();

    let wide_id = crate::config::to_wide(&pending.device_id);
    unsafe {
        let Ok(device) = enumerator.GetDevice(PCWSTR(wide_id.as_ptr())) else {
            return;
        };
        let Ok(ep_vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return;
        };
        if ep_vol.GetMute().map(|m| m.as_bool()).unwrap_or(false) {
            return;
        }
        let mut min_db = -65.25f32;
        let mut max_db = 0.0f32;
        let mut inc_db = 0.0f32;
        let _ = ep_vol.GetVolumeRange(&mut min_db, &mut max_db, &mut inc_db);
        if max_db <= min_db {
            min_db = -65.25;
            max_db = 0.0;
        }

        match pending.mode {
            LimiterMode::Master => {
                let target = pending.base_master_db.clamp(min_db, max_db);
                if let Ok(cur) = ep_vol.GetMasterVolumeLevel() {
                    if cur < target - 0.1 {
                        let _ = ep_vol.SetMasterVolumeLevel(target, app_guid);
                    }
                }
            }
            LimiterMode::PerChannel => {
                let ch_count = ep_vol.GetChannelCount().unwrap_or(0) as usize;
                for (ch, &saved_db) in pending.base_channel_dbs.iter().take(ch_count).enumerate() {
                    let target = saved_db.clamp(min_db, max_db);
                    if let Ok(cur) = ep_vol.GetChannelVolumeLevel(ch as u32) {
                        if cur < target - 0.1 {
                            let _ = ep_vol.SetChannelVolumeLevel(ch as u32, target, app_guid);
                        }
                    }
                }
            }
            LimiterMode::PerApp => {}
        }
    }
}

fn run_audio_thread(
    mut config: AppConfig,
    cmd_rx: mpsc::Receiver<AudioCommand>,
    wake_event: Arc<SendHandle>,
    snapshot: Arc<Mutex<AudioSnapshot>>,
    enabled_flag: Arc<AtomicBool>,
    ui_hwnd: HWND,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }

    let app_guid = unsafe { CoCreateGuid().unwrap_or(GUID::from_u128(0x9a42_7b11_3e01_4c9d_8a21_55f9_0011_2233)) };
    let (int_tx, int_rx) = mpsc::channel::<InternalEvent>();

    let enumerator: Option<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };

    // Option B recovery: if a previous instance died mid-attenuation, restore the saved
    // baseline volume BEFORE open_endpoint() captures fresh baselines.
    if let Some(ref e) = enumerator {
        recover_previous_volume_if_needed(e, &app_guid);
    }

    let dev_notify: Option<IMMNotificationClient> = enumerator.as_ref().map(|e| {
        let client: IMMNotificationClient = DeviceNotifyClient {
            tx: int_tx.clone(),
            wake: wake_event.clone(),
        }
        .into();
        unsafe {
            let _ = e.RegisterEndpointNotificationCallback(&client);
        }
        client
    });

    // High-resolution waitable timer (Windows 10 1803+), with graceful fallback if unavailable
    let timer: Option<HANDLE> = unsafe {
        CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
        .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))
        .ok()
    };

    let mut enabled = config.auto_enable;
    enabled_flag.store(enabled, Ordering::Relaxed);
    let mut ui_visible = config.always_on_top;
    let mut win_samples = window_ms_to_samples(config.window_ms);

    let (mut devices, _) = enumerator
        .as_ref()
        .map(enumerate_devices)
        .unwrap_or_default();

    let mut endpoint = enumerator.as_ref().and_then(|e| {
        open_endpoint(
            e,
            config.device_id.as_deref(),
            app_guid,
            &int_tx,
            &wake_event,
            win_samples,
        )
    });

    // Pre-allocated scratch buffers (zero heap allocation inside 4ms loop!)
    let mut peak_scratch = vec![0.0f32; 64];
    let mut ui_peaks = vec![0.0f32; 64];
    let mut ui_holds = vec![0.0f32; 64];

    let mut last_tick = Instant::now();
    let mut last_snap_push = Instant::now();
    let mut prev_limiting = false;
    let mut silent_since: Option<Instant> = None;

    let notify_ui = |hwnd: HWND| {
        if !hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_AUDIO_STATE, WPARAM(0), LPARAM(0));
            }
        }
    };

    // Initial snapshot push
    push_snapshot(
        &snapshot,
        enabled,
        &config,
        &devices,
        endpoint.as_ref(),
        &[],
        &[],
        0.0,
        0.0,
        0.0,
    );
    notify_ui(ui_hwnd);

    let mut running = true;
    while running {
        // 1. Drain UI commands
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                AudioCommand::SetEnabled(new_en) => {
                    if enabled != new_en {
                        enabled = new_en;
                        enabled_flag.store(enabled, Ordering::Relaxed);
                        if let Some(ep) = endpoint.as_mut() {
                            if enabled {
                                ep.capture_baselines();
                                if config.mode == LimiterMode::PerApp {
                                    ep.refresh_sessions(win_samples);
                                }
                            } else {
                                ep.restore_volumes(&app_guid);
                            }
                        }
                        prev_limiting = false;
                        push_snapshot(
                            &snapshot,
                            enabled,
                            &config,
                            &devices,
                            endpoint.as_ref(),
                            &[],
                            &[],
                            0.0,
                            0.0,
                            0.0,
                        );
                        notify_ui(ui_hwnd);
                    }
                }
                AudioCommand::UpdateConfig(new_cfg) => {
                    let device_changed = config.device_id != new_cfg.device_id;
                    let mode_changed = config.mode != new_cfg.mode;
                    let window_changed = config.window_ms != new_cfg.window_ms;
                    config = new_cfg;

                    if window_changed {
                        win_samples = window_ms_to_samples(config.window_ms);
                        if let Some(ep) = endpoint.as_mut() {
                            ep.set_window_samples(win_samples);
                        }
                    }

                    if device_changed {
                        if let Some(mut old) = endpoint.take() {
                            if enabled {
                                old.restore_volumes(&app_guid);
                            }
                            old.release_callbacks();
                        }
                        endpoint = enumerator.as_ref().and_then(|e| {
                            open_endpoint(
                                e,
                                config.device_id.as_deref(),
                                app_guid,
                                &int_tx,
                                &wake_event,
                                win_samples,
                            )
                        });
                    } else if mode_changed {
                        if let Some(ep) = endpoint.as_mut() {
                            if enabled {
                                ep.restore_volumes(&app_guid);
                                ep.capture_baselines();
                                if config.mode == LimiterMode::PerApp {
                                    ep.refresh_sessions(win_samples);
                                }
                            }
                        }
                    }
                    push_snapshot(
                        &snapshot,
                        enabled,
                        &config,
                        &devices,
                        endpoint.as_ref(),
                        &[],
                        &[],
                        0.0,
                        0.0,
                        0.0,
                    );
                    notify_ui(ui_hwnd);
                }
                AudioCommand::SetUiVisible(vis) => {
                    ui_visible = vis;
                    if vis {
                        if let Some(ep) = endpoint.as_mut() {
                            ep.refresh_sessions(win_samples);
                        }
                        last_tick = Instant::now();
                    }
                }
                AudioCommand::RefreshSessions => {
                    if let Some(ep) = endpoint.as_mut() {
                        ep.refresh_sessions(win_samples);
                    }
                    push_snapshot(
                        &snapshot,
                        enabled,
                        &config,
                        &devices,
                        endpoint.as_ref(),
                        &[],
                        &[],
                        0.0,
                        0.0,
                        0.0,
                    );
                    notify_ui(ui_hwnd);
                }
                AudioCommand::Shutdown => {
                    running = false;
                    break;
                }
            }
        }
        if !running {
            break;
        }

        // 2. Drain COM internal events (100% async, never blocks RPC thread)
        let mut need_reopen = false;
        let mut need_reenum = false;
        while let Ok(ev) = int_rx.try_recv() {
            match ev {
                InternalEvent::DevicesChanged => {
                    need_reenum = true;
                    need_reopen = true;
                }
                InternalEvent::DefaultDeviceChanged => {
                    need_reenum = true;
                    if config.device_id.is_none() {
                        need_reopen = true;
                    }
                }
                InternalEvent::ExternalVolumeChange { muted } => {
                    // Smooth baseline takeover: NEVER disable limiter & blast volume!
                    if let Some(ep) = endpoint.as_mut() {
                        ep.muted = muted;
                        if !muted {
                            unsafe {
                                if let Ok(new_db) = ep.endpoint_vol.GetMasterVolumeLevel() {
                                    let clamped = new_db.clamp(ep.min_db, ep.max_db);
                                    ep.base_master_db = clamped;
                                    ep.last_set_master_db = clamped;
                                }
                                for ch in 0..ep.channel_count {
                                    if let Ok(ch_db) = ep.endpoint_vol.GetChannelVolumeLevel(ch as u32)
                                    {
                                        let c = ch_db.clamp(ep.min_db, ep.max_db);
                                        if ch < ep.base_channel_dbs.len() {
                                            ep.base_channel_dbs[ch] = c;
                                            ep.last_set_channel_dbs[ch] = c;
                                        }
                                    }
                                }
                            }
                            // Reset GR smoothly so limiter re-evaluates from new user volume
                            ep.master_limiter.current_gr_db = 0.0;
                            for lim in &mut ep.channel_limiters {
                                lim.current_gr_db = 0.0;
                            }
                            ep.clear_restore_state();
                        }
                    }
                }
            }
        }

        if need_reenum {
            if let Some(ref e) = enumerator {
                let (new_devs, _) = enumerate_devices(e);
                devices = new_devs;
            }
        }
        if need_reopen {
            if let Some(mut old) = endpoint.take() {
                old.release_callbacks();
            }
            endpoint = enumerator.as_ref().and_then(|e| {
                open_endpoint(
                    e,
                    config.device_id.as_deref(),
                    app_guid,
                    &int_tx,
                    &wake_event,
                    win_samples,
                )
            });
            push_snapshot(
                &snapshot,
                enabled,
                &config,
                &devices,
                endpoint.as_ref(),
                &[],
                &[],
                0.0,
                0.0,
                0.0,
            );
            notify_ui(ui_hwnd);
        }

        // 3. Idle power-saving: when disabled AND UI is hidden, sleep with 0 CPU wakeups!
        if !enabled && !ui_visible {
            silent_since = None;
            let handles = [wake_event.0];
            unsafe {
                let _ = WaitForMultipleObjects(&handles, false, u32::MAX);
            }
            last_tick = Instant::now();
            continue;
        }

        // 4. Process audio metering & limiting
        let now = Instant::now();
        let dt_sec = now
            .duration_since(last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        last_tick = now;

        let mut active_gr_db = 0.0f32;
        let mut master_meter_pos = 0.0f32;
        let mut master_hold_pos = 0.0f32;
        let mut ch_len = 0usize;
        let mut has_audio_activity = false;

        if let Some(ep) = endpoint.as_mut() {
            let threshold_db = percent_to_db(config.threshold_percent, ep.min_db, ep.max_db);
            let use_window = config.window_ms > 0;
            ch_len = ep.channel_count.min(64);

            // Always read peaks if enabled or UI visible
            let master_peak = unsafe { ep.meter.GetPeakValue().unwrap_or(0.0).clamp(0.0, 1.0) };
            let got_channels = unsafe {
                ep.meter
                    .GetChannelsPeakValues(&mut peak_scratch[..ch_len])
                    .is_ok()
            };
            if !got_channels {
                for p in &mut peak_scratch[..ch_len] {
                    *p = master_peak;
                }
            }
            if master_peak > limiter::MIN_PEAK_LINEAR
                || peak_scratch[..ch_len]
                    .iter()
                    .any(|&p| p > limiter::MIN_PEAK_LINEAR)
            {
                has_audio_activity = true;
            }

            if enabled && !ep.muted {
                match config.mode {
                    LimiterMode::Master => {
                        let gr = ep.master_limiter.process_endpoint(
                            master_peak,
                            ep.base_master_db,
                            threshold_db,
                            config.release_db_per_sec,
                            dt_sec,
                            use_window,
                        );
                        active_gr_db = gr;
                        let target_db = (ep.base_master_db - gr).clamp(ep.min_db, ep.base_master_db);
                        if (target_db - ep.last_set_master_db).abs() > 0.05 {
                            if target_db < ep.base_master_db - 0.1 {
                                ep.mark_restore_state(LimiterMode::Master);
                            }
                            unsafe {
                                let _ = ep
                                    .endpoint_vol
                                    .SetMasterVolumeLevel(target_db, &app_guid);
                            }
                            ep.last_set_master_db = target_db;
                        }
                        if active_gr_db <= 0.01
                            && (ep.last_set_master_db - ep.base_master_db).abs() <= 0.1
                        {
                            ep.clear_restore_state();
                        }
                    }
                    LimiterMode::PerChannel => {
                        let mut max_gr = 0.0f32;
                        for ch in 0..ch_len {
                            if !config.is_channel_enabled(ch) {
                                ep.channel_limiters[ch].current_gr_db = 0.0;
                                continue;
                            }
                            let gr = ep.channel_limiters[ch].process_endpoint(
                                peak_scratch[ch],
                                ep.base_channel_dbs[ch],
                                threshold_db,
                                config.release_db_per_sec,
                                dt_sec,
                                use_window,
                            );
                            if gr > max_gr {
                                max_gr = gr;
                            }
                        }
                        active_gr_db = max_gr;

                        for ch in 0..ch_len {
                            if !config.is_channel_enabled(ch) {
                                continue;
                            }
                            let applied_gr = if config.stereo_link {
                                max_gr
                            } else {
                                ep.channel_limiters[ch].current_gr_db
                            };
                            let target_db = (ep.base_channel_dbs[ch] - applied_gr)
                                .clamp(ep.min_db, ep.base_channel_dbs[ch]);
                            if (target_db - ep.last_set_channel_dbs[ch]).abs() > 0.05 {
                                if target_db < ep.base_channel_dbs[ch] - 0.1 {
                                    ep.mark_restore_state(LimiterMode::PerChannel);
                                }
                                unsafe {
                                    let _ = ep.endpoint_vol.SetChannelVolumeLevel(
                                        ch as u32,
                                        target_db,
                                        &app_guid,
                                    );
                                }
                                ep.last_set_channel_dbs[ch] = target_db;
                            }
                        }
                        if active_gr_db <= 0.01
                            && (0..ch_len).all(|ch| {
                                (ep.last_set_channel_dbs[ch] - ep.base_channel_dbs[ch]).abs()
                                    <= 0.1
                            })
                        {
                            ep.clear_restore_state();
                        }
                    }
                    LimiterMode::PerApp => {
                        if now.duration_since(ep.last_session_scan) >= Duration::from_millis(500) {
                            ep.refresh_sessions(win_samples);
                        }
                        for sess in ep.sessions.values_mut() {
                            let excluded = config.is_app_excluded(&sess.name);
                            let cur_vol = unsafe { sess.vol.GetMasterVolume().unwrap_or(sess.last_set_vol) };
                            // Detect user manually changing this app's mixer slider
                            if (cur_vol - sess.last_set_vol).abs() > 0.03 {
                                sess.base_vol = cur_vol.clamp(0.0, 1.0);
                                sess.last_set_vol = sess.base_vol;
                                sess.limiter.current_gr_db = 0.0;
                            }
                            let peak = unsafe { sess.meter.GetPeakValue().unwrap_or(0.0).clamp(0.0, 1.0) };
                            sess.last_peak = peak;
                            if peak > limiter::MIN_PEAK_LINEAR {
                                has_audio_activity = true;
                            }

                            if excluded {
                                if (sess.last_set_vol - sess.base_vol).abs() > 0.005 {
                                    unsafe {
                                        let _ = sess.vol.SetMasterVolume(sess.base_vol, &app_guid);
                                    }
                                    sess.last_set_vol = sess.base_vol;
                                }
                                sess.last_gr_db = 0.0;
                                continue;
                            }

                            let target_vol = process_session_limiter(
                                &mut sess.limiter,
                                peak,
                                cur_vol,
                                sess.base_vol,
                                ep.base_master_db,
                                threshold_db,
                                config.release_db_per_sec,
                                dt_sec,
                                use_window,
                            );
                            sess.last_gr_db = sess.limiter.current_gr_db;
                            if sess.last_gr_db > active_gr_db {
                                active_gr_db = sess.last_gr_db;
                            }
                            if (target_vol - sess.last_set_vol).abs() > 0.004 {
                                unsafe {
                                    let _ = sess.vol.SetMasterVolume(target_vol, &app_guid);
                                }
                                sess.last_set_vol = target_vol;
                            }
                        }
                    }
                }
            } else if ui_visible && config.mode == LimiterMode::PerApp {
                if now.duration_since(ep.last_session_scan) >= Duration::from_millis(600) {
                    ep.refresh_sessions(win_samples);
                }
                for sess in ep.sessions.values_mut() {
                    sess.last_peak = unsafe { sess.meter.GetPeakValue().unwrap_or(0.0).clamp(0.0, 1.0) };
                    sess.last_gr_db = 0.0;
                }
            }

            // Compute visual meter positions (actual post-limiting output level in perceptual space)
            if ui_visible {
                let effective_master_db = if enabled && config.mode == LimiterMode::Master {
                    ep.last_set_master_db
                } else {
                    ep.base_master_db
                };
                let master_out_db = if ep.muted {
                    ep.min_db
                } else {
                    effective_master_db + linear_to_db(master_peak)
                };
                master_meter_pos = db_to_meter_pos(master_out_db, ep.min_db, ep.max_db);
                master_hold_pos = ep.master_limiter.update_peak_hold(master_meter_pos, dt_sec);

                for ch in 0..ch_len {
                    let ch_vol_db = if enabled && config.mode == LimiterMode::PerChannel {
                        ep.last_set_channel_dbs[ch]
                    } else if enabled && config.mode == LimiterMode::Master {
                        ep.last_set_master_db
                    } else {
                        ep.base_channel_dbs[ch]
                    };
                    let ch_out_db = if ep.muted {
                        ep.min_db
                    } else {
                        ch_vol_db + linear_to_db(peak_scratch[ch])
                    };
                    let pos = db_to_meter_pos(ch_out_db, ep.min_db, ep.max_db);
                    ui_peaks[ch] = pos;
                    ui_holds[ch] = ep.channel_limiters[ch].update_peak_hold(pos, dt_sec);
                }
            }
        }

        let is_limiting = enabled && active_gr_db > 0.35;
        let limiting_changed = is_limiting != prev_limiting;
        if limiting_changed {
            prev_limiting = is_limiting;
        }

        // Push snapshot at ~60 Hz when UI visible, or immediately when limiting state flips
        let snap_interval = if ui_visible {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(250)
        };
        if limiting_changed || now.duration_since(last_snap_push) >= snap_interval {
            last_snap_push = now;
            push_snapshot(
                &snapshot,
                enabled,
                &config,
                &devices,
                endpoint.as_ref(),
                &ui_peaks[..ch_len],
                &ui_holds[..ch_len],
                master_meter_pos,
                master_hold_pos,
                active_gr_db,
            );
            if limiting_changed {
                notify_ui(ui_hwnd);
            }
        }

        // 5. Adaptive wait: 5ms (200Hz) when audio/limiting/UI is active,
        //    stepping down to 50ms (20Hz) after 2s of silence when UI is hidden.
        let tick_ms = if ui_visible || has_audio_activity || active_gr_db > 0.01 {
            silent_since = None;
            ACTIVE_TICK_MS
        } else {
            let since = *silent_since.get_or_insert(now);
            if now.duration_since(since) >= SILENCE_STANDBY_DELAY {
                SILENT_TICK_MS
            } else {
                ACTIVE_TICK_MS
            }
        };

        if let Some(t) = timer {
            let due: i64 = -(tick_ms * 10_000); // relative time in 100ns units
            unsafe {
                let _ = SetWaitableTimer(t, &due, 0, None, None, false);
                let handles = [wake_event.0, t];
                let res = WaitForMultipleObjects(&handles, false, (tick_ms as u32) + 50);
                let _ = res == WAIT_OBJECT_0;
            }
        } else {
            unsafe {
                let _ = WaitForSingleObject(wake_event.0, tick_ms as u32);
            }
        }
    }

    // Clean shutdown: always restore user's original volumes!
    if let Some(mut ep) = endpoint.take() {
        ep.restore_volumes(&app_guid);
        ep.release_callbacks();
    }
    if let (Some(e), Some(cb)) = (enumerator.as_ref(), dev_notify.as_ref()) {
        unsafe {
            let _ = e.UnregisterEndpointNotificationCallback(cb);
        }
    }
    unsafe {
        if let Some(t) = timer {
            let _ = CloseHandle(t);
        }
        CoUninitialize();
    }
}

#[allow(clippy::too_many_arguments)]
fn push_snapshot(
    snapshot: &Arc<Mutex<AudioSnapshot>>,
    enabled: bool,
    config: &AppConfig,
    devices: &[DeviceInfo],
    endpoint: Option<&ActiveEndpoint>,
    ch_peaks: &[f32],
    ch_holds: &[f32],
    master_peak: f32,
    master_hold: f32,
    gr_db: f32,
) {
    let Ok(mut snap) = snapshot.lock() else {
        return;
    };
    snap.enabled = enabled;
    snap.devices = devices.to_vec();
    snap.is_default_device = config.device_id.is_none();
    snap.gain_reduction_db = gr_db;
    snap.is_limiting = enabled && gr_db > 0.35;
    snap.master_peak = master_peak;
    snap.master_hold = master_hold;

    if let Some(ep) = endpoint {
        snap.active_device_id = Some(ep.id.clone());
        snap.active_device_name = ep.name.clone();
        snap.channel_count = ep.channel_count;
        snap.min_db = ep.min_db;
        snap.max_db = ep.max_db;
        snap.threshold_db = percent_to_db(config.threshold_percent, ep.min_db, ep.max_db);
        snap.base_master_db = ep.base_master_db;
        snap.muted = ep.muted;
        if !ch_peaks.is_empty() {
            snap.channel_peaks.clear();
            snap.channel_peaks.extend_from_slice(ch_peaks);
            snap.channel_holds.clear();
            snap.channel_holds.extend_from_slice(ch_holds);
        } else if snap.channel_peaks.len() != ep.channel_count {
            snap.channel_peaks = vec![0.0; ep.channel_count];
            snap.channel_holds = vec![0.0; ep.channel_count];
        }

        let mut sess_list: Vec<SessionInfo> = ep
            .sessions
            .values()
            .map(|s| SessionInfo {
                pid: s.pid,
                name: s.name.clone(),
                peak: s.last_peak,
                gr_db: s.last_gr_db,
                excluded: config.is_app_excluded(&s.name),
            })
            .collect();
        sess_list.sort_by(|a, b| a.name.cmp(&b.name).then(a.pid.cmp(&b.pid)));
        snap.sessions = sess_list;
    } else {
        snap.active_device_id = None;
        snap.active_device_name = String::new();
        snap.channel_count = 0;
        snap.channel_peaks.clear();
        snap.channel_holds.clear();
        snap.sessions.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{E_FAIL, S_FALSE};

    #[test]
    fn test_system_sounds_hresult_check() {
        // S_OK (0) means system sounds session -> skip
        assert!(is_system_sounds_hr(S_OK));
        // S_FALSE (1) means normal application session -> MUST NOT skip!
        assert!(!is_system_sounds_hr(S_FALSE));
        // Error HRESULT -> do not treat as system sounds
        assert!(!is_system_sounds_hr(E_FAIL));
    }
}
