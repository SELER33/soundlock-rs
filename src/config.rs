use std::fs;
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimiterMode {
    Master,
    PerChannel,
    PerApp,
}

impl LimiterMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LimiterMode::Master => "master",
            LimiterMode::PerChannel => "per_channel",
            LimiterMode::PerApp => "per_app",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "per_channel" | "channel" => LimiterMode::PerChannel,
            "per_app" | "app" => LimiterMode::PerApp,
            _ => LimiterMode::Master,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            _ => ThemeMode::System,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    /// Threshold on perceptual slider 0..=100 (100 = 0 dB full volume, 0 = min dB)
    pub threshold_percent: u32,
    pub mode: LimiterMode,
    /// None = follow system default output device
    pub device_id: Option<String>,
    /// Bitmask of enabled channels for PerChannel mode (up to 64 channels)
    pub channel_mask: u64,
    /// Link all active channels to the max gain reduction to preserve stereo imaging
    pub stereo_link: bool,
    /// Lowercase process names excluded from Per-App limiting (e.g. "spotify.exe")
    pub excluded_apps: Vec<String>,
    /// Moving average window in milliseconds (0..=3000)
    pub window_ms: u32,
    /// Release recovery speed in dB/sec (e.g., 12.0, 24.0, 48.0)
    pub release_db_per_sec: f32,
    pub auto_enable: bool,
    pub always_on_top: bool,
    pub hotkey_enabled: bool,
    pub theme: ThemeMode,
    pub language: crate::i18n::Language,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            threshold_percent: 70,
            mode: LimiterMode::Master,
            device_id: None,
            channel_mask: u64::MAX,
            stereo_link: true,
            excluded_apps: Vec::new(),
            window_ms: 500,
            release_db_per_sec: 24.0,
            auto_enable: true,
            always_on_top: false,
            hotkey_enabled: false,
            theme: ThemeMode::System,
            language: crate::i18n::Language::ZhCn,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("SoundLockRS").join("config.ini")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let Ok(content) = fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut cfg = Self::default();
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            match k {
                "threshold_percent" => {
                    if let Ok(n) = v.parse::<u32>() {
                        cfg.threshold_percent = n.min(100);
                    }
                }
                "mode" => cfg.mode = LimiterMode::from_str(v),
                "device_id" => {
                    cfg.device_id = if v.is_empty() {
                        None
                    } else {
                        Some(v.to_string())
                    };
                }
                "channel_mask" => {
                    if let Ok(m) = u64::from_str_radix(v.trim_start_matches("0x"), 16)
                        .or_else(|_| v.parse::<u64>())
                    {
                        cfg.channel_mask = m;
                    }
                }
                "stereo_link" => cfg.stereo_link = parse_bool(v, true),
                "excluded_apps" => {
                    cfg.excluded_apps = v
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                "window_ms" => {
                    if let Ok(w) = v.parse::<u32>() {
                        cfg.window_ms = w.min(3000);
                    }
                }
                "release_db_per_sec" => {
                    if let Ok(r) = v.parse::<f32>() {
                        cfg.release_db_per_sec = r.clamp(4.0, 96.0);
                    }
                }
                "auto_enable" => cfg.auto_enable = parse_bool(v, true),
                "always_on_top" => cfg.always_on_top = parse_bool(v, false),
                "hotkey_enabled" => cfg.hotkey_enabled = parse_bool(v, true),
                "theme" => cfg.theme = ThemeMode::from_str(v),
                "language" => cfg.language = crate::i18n::Language::from_str(v),
                _ => {}
            }
        }
        cfg
    }

    /// Atomic save: writes to a temporary file first then renames into place,
    /// preventing corruption or config loss on crash/power-off.
    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let body = format!(
            "# SoundLock RS Configuration\n\
             threshold_percent={}\n\
             mode={}\n\
             device_id={}\n\
             channel_mask=0x{:016x}\n\
             stereo_link={}\n\
             excluded_apps={}\n\
             window_ms={}\n\
             release_db_per_sec={:.1}\n\
             auto_enable={}\n\
             always_on_top={}\n\
             hotkey_enabled={}\n\
             theme={}\n\
             language={}\n",
            self.threshold_percent.min(100),
            self.mode.as_str(),
            self.device_id.as_deref().unwrap_or(""),
            self.channel_mask,
            self.stereo_link,
            self.excluded_apps.join(","),
            self.window_ms,
            self.release_db_per_sec,
            self.auto_enable,
            self.always_on_top,
            self.hotkey_enabled,
            self.theme.as_str(),
            self.language.as_str(),
        );

        let tmp = path.with_extension("ini.tmp");
        if fs::write(&tmp, body).is_ok() {
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::remove_file(&path);
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn is_channel_enabled(&self, ch: usize) -> bool {
        if ch < 64 {
            (self.channel_mask & (1u64 << ch)) != 0
        } else {
            true
        }
    }

    pub fn toggle_channel(&mut self, ch: usize) {
        if ch < 64 {
            self.channel_mask ^= 1u64 << ch;
        }
    }

    pub fn is_app_excluded(&self, exe_name: &str) -> bool {
        let lower = exe_name.to_ascii_lowercase();
        self.excluded_apps.iter().any(|e| e == &lower)
    }

    pub fn toggle_app_excluded(&mut self, exe_name: &str) {
        let lower = exe_name.to_ascii_lowercase();
        if let Some(pos) = self.excluded_apps.iter().position(|e| e == &lower) {
            self.excluded_apps.remove(pos);
        } else {
            self.excluded_apps.push(lower);
        }
    }
}

fn parse_bool(s: &str, default: bool) -> bool {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "SoundLockRS";

pub fn is_autostart_enabled() -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value = to_wide(RUN_VALUE);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let _guard = RegKeyGuard(hkey);
        let mut size: u32 = 0;
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        ) == ERROR_SUCCESS
            && size > 2
    }
}

/// Properly quotes executable path (handles spaces safely), writes exact UTF-16 byte size,
/// and guarantees registry key handle cleanup via RAII.
pub fn set_autostart(enable: bool) -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value = to_wide(RUN_VALUE);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let _guard = RegKeyGuard(hkey);

        if enable {
            let mut buf = vec![0u16; 1024];
            let len = GetModuleFileNameW(None, &mut buf) as usize;
            if len == 0 || len >= buf.len() {
                return false;
            }
            let exe_path = String::from_utf16_lossy(&buf[..len]);
            let quoted = format!("\"{}\"", exe_path);
            let wide = to_wide(&quoted);
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, PCWSTR(value.as_ptr()), 0, REG_SZ, Some(bytes)) == ERROR_SUCCESS
        } else {
            let err = RegDeleteValueW(hkey, PCWSTR(value.as_ptr()));
            err == ERROR_SUCCESS || err.0 == 2 // ERROR_FILE_NOT_FOUND
        }
    }
}

/// Detects whether Windows Apps are using Dark Mode.
pub fn is_system_dark_mode() -> bool {
    let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value = to_wide("AppsUseLightTheme");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return true;
        }
        let _guard = RegKeyGuard(hkey);
        let mut data: u32 = 1;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let res = RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut std::ffi::c_void),
            Some(&mut size),
        );
        if res == ERROR_SUCCESS {
            data == 0
        } else {
            true
        }
    }
}

/// Persistent recovery snapshot written only at the boundary when endpoint volume
/// starts being attenuated, and cleared as soon as volume returns to baseline or on
/// clean exit. If the process is killed via Task Manager or power is lost mid-limiting,
/// the next startup detects this file and restores the original baseline volume before
/// capturing baselines (avoiding adopting the attenuated level as the new baseline).
#[derive(Debug, Clone, PartialEq)]
pub struct RestoreState {
    pub device_id: String,
    pub mode: LimiterMode,
    pub base_master_db: f32,
    pub base_channel_dbs: Vec<f32>,
}

impl RestoreState {
    pub fn state_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("SoundLockRS").join("restore.state")
    }

    pub fn serialize(&self) -> String {
        let chs: Vec<String> = self
            .base_channel_dbs
            .iter()
            .map(|v| format!("{:.3}", v))
            .collect();
        format!(
            "device_id={}\nmode={}\nbase_master_db={:.3}\nbase_channel_dbs={}\n",
            self.device_id,
            self.mode.as_str(),
            self.base_master_db,
            chs.join(","),
        )
    }

    pub fn parse(content: &str) -> Option<Self> {
        let mut device_id: Option<String> = None;
        let mut mode: Option<LimiterMode> = None;
        let mut base_master_db: Option<f32> = None;
        let mut base_channel_dbs: Vec<f32> = Vec::new();

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "device_id" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        device_id = Some(s.to_string());
                    }
                }
                "mode" => mode = Some(LimiterMode::from_str(v)),
                "base_master_db" => {
                    if let Ok(db) = v.trim().parse::<f32>() {
                        if db.is_finite() {
                            base_master_db = Some(db);
                        }
                    }
                }
                "base_channel_dbs" => {
                    base_channel_dbs = v
                        .split(',')
                        .filter_map(|s| s.trim().parse::<f32>().ok())
                        .filter(|db| db.is_finite())
                        .collect();
                }
                _ => {}
            }
        }

        Some(Self {
            device_id: device_id?,
            mode: mode.unwrap_or(LimiterMode::Master),
            base_master_db: base_master_db?,
            base_channel_dbs,
        })
    }

    pub fn load() -> Option<Self> {
        let content = fs::read_to_string(Self::state_path()).ok()?;
        Self::parse(&content)
    }

    pub fn save(&self) {
        let path = Self::state_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("state.tmp");
        if fs::write(&tmp, self.serialize()).is_ok() {
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::remove_file(&path);
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn clear() {
        let _ = fs::remove_file(Self::state_path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_restore_state_roundtrip() {
        let orig = RestoreState {
            device_id: "{0.0.0.00000000}.{12345678-abcd-ef01-2345-6789abcdef01}".to_string(),
            mode: LimiterMode::PerChannel,
            base_master_db: -4.25,
            base_channel_dbs: vec![-4.25, -5.5],
        };
        let raw = orig.serialize();
        let parsed = RestoreState::parse(&raw).expect("valid restore state");
        assert_eq!(parsed.device_id, orig.device_id);
        assert_eq!(parsed.mode, orig.mode);
        assert!((parsed.base_master_db - orig.base_master_db).abs() < 1e-3);
        assert_eq!(parsed.base_channel_dbs.len(), 2);
        assert!((parsed.base_channel_dbs[0] - (-4.25)).abs() < 1e-3);
        assert!((parsed.base_channel_dbs[1] - (-5.5)).abs() < 1e-3);
    }

    #[test]
    fn test_restore_state_rejects_incomplete() {
        assert!(RestoreState::parse("").is_none());
        assert!(RestoreState::parse("device_id=abc\n").is_none());
        assert!(RestoreState::parse("base_master_db=-3.0\n").is_none());
    }
}
