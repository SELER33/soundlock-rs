use crate::audio::AudioSnapshot;
use crate::config::{to_wide, AppConfig, LimiterMode};
use crate::icon::{create_tray_icon, IconState};
use crate::i18n::{format_template, strings};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, PostMessageW,
    SetForegroundWindow, TrackPopupMenuEx, HICON, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, SM_CXSMICON, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN,
    TPM_RIGHTBUTTON, WM_NULL,
};

pub const WM_APP_TRAY: u32 = 0x8000 + 1;
const TRAY_UID: u32 = 0x534C; // 'SL'

// Menu command IDs (explicit IDs avoid all MNS_NOTIFYBYPOS positional bugs!)
pub const CMD_TOGGLE_ENABLE: u32 = 1001;
pub const CMD_SHOW_FLYOUT: u32 = 1002;
pub const CMD_OPEN_SETTINGS: u32 = 1003;
pub const CMD_TOGGLE_TOP: u32 = 1004;
pub const CMD_MODE_MASTER: u32 = 1010;
pub const CMD_MODE_CHANNEL: u32 = 1011;
pub const CMD_MODE_APP: u32 = 1012;
pub const CMD_EXIT: u32 = 1099;
pub const CMD_DEV_DEFAULT: u32 = 2000;
pub const CMD_DEV_BASE: u32 = 2001;

pub enum TrayMenuAction {
    ToggleEnable,
    ShowFlyout,
    OpenSettings,
    ToggleAlwaysOnTop,
    SetMode(LimiterMode),
    SelectDevice(Option<String>),
    Exit,
}

pub struct TrayIcon {
    hwnd: HWND,
    icon_disabled: HICON,
    icon_enabled: HICON,
    icon_limiting: HICON,
    current_state: IconState,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Self {
        let icon_size = unsafe {
            let dpi = GetDpiForWindow(hwnd).max(96);
            GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16)
        };
        let mut tray = Self {
            hwnd,
            icon_disabled: create_tray_icon(IconState::Disabled, icon_size),
            icon_enabled: create_tray_icon(IconState::Enabled, icon_size),
            icon_limiting: create_tray_icon(IconState::Limiting, icon_size),
            current_state: IconState::Disabled,
            added: false,
        };
        tray.add();
        tray
    }

    pub fn icon_for(&self, state: IconState) -> HICON {
        match state {
            IconState::Disabled => self.icon_disabled,
            IconState::Enabled => self.icon_enabled,
            IconState::Limiting => self.icon_limiting,
        }
    }

    pub fn add(&mut self) {
        let mut nid = self.build_nid(self.current_state, "SoundLock RS");
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                self.added = true;
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
            }
        }
    }

    /// Re-registers the tray icon after Explorer restarts (`TaskbarCreated`).
    pub fn recreate(&mut self, state: IconState, tooltip: &str) {
        self.added = false;
        self.current_state = state;
        let mut nid = self.build_nid(state, tooltip);
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                self.added = true;
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
            }
        }
    }

    /// Cleanly updates tray icon & tooltip without corrupting `uFlags`.
    pub fn update(&mut self, state: IconState, tooltip: &str) {
        self.current_state = state;
        if !self.added {
            self.add();
        }
        let nid = self.build_nid(state, tooltip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn build_nid(&self, state: IconState, tooltip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: self.icon_for(state),
            ..Default::default()
        };
        let wide: Vec<u16> = tooltip.encode_utf16().take(127).collect();
        for (dst, &src) in nid.szTip.iter_mut().zip(wide.iter()) {
            *dst = src;
        }
        nid
    }

    /// Displays a KB135788-compliant native context menu that ALWAYS dismisses cleanly
    /// when clicking anywhere outside or pressing Escape, with zero HMENU leaks.
    pub fn show_context_menu(
        hwnd: HWND,
        config: &AppConfig,
        snap: &AudioSnapshot,
    ) -> Option<TrayMenuAction> {
        unsafe {
            let s = strings(config.language);
            let hmenu = CreatePopupMenu().ok()?;
            let hmode = CreatePopupMenu().ok()?;
            let hdev = CreatePopupMenu().ok()?;

            let append_str = |menu, flags, id: usize, text: &str| {
                let w = to_wide(text);
                let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
            };

            // Toggle Enable
            let toggle_label = if snap.enabled {
                format_template(
                    s.tray_disable,
                    &[
                        &config.threshold_percent.to_string(),
                        &format!("{:.1}", snap.threshold_db),
                    ],
                )
            } else {
                format_template(
                    s.tray_enable,
                    &[
                        &config.threshold_percent.to_string(),
                        &format!("{:.1}", snap.threshold_db),
                    ],
                )
            };
            append_str(
                hmenu,
                MF_STRING | if snap.enabled { MF_CHECKED } else { MF_UNCHECKED },
                CMD_TOGGLE_ENABLE as usize,
                &toggle_label,
            );
            append_str(
                hmenu,
                MF_STRING,
                CMD_SHOW_FLYOUT as usize,
                s.tray_show_panel,
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            // Mode submenu
            let mode_flag = |m: LimiterMode| {
                MF_STRING | if config.mode == m { MF_CHECKED } else { MF_UNCHECKED }
            };
            append_str(
                hmode,
                mode_flag(LimiterMode::Master),
                CMD_MODE_MASTER as usize,
                s.tray_mode_master,
            );
            append_str(
                hmode,
                mode_flag(LimiterMode::PerChannel),
                CMD_MODE_CHANNEL as usize,
                s.tray_mode_channel,
            );
            append_str(
                hmode,
                mode_flag(LimiterMode::PerApp),
                CMD_MODE_APP as usize,
                s.tray_mode_app,
            );
            append_str(hmenu, MF_POPUP, hmode.0 as usize, s.tray_mode_submenu);

            // Device submenu
            append_str(
                hdev,
                MF_STRING
                    | if config.device_id.is_none() {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                CMD_DEV_DEFAULT as usize,
                s.tray_device_default,
            );
            if !snap.devices.is_empty() {
                let _ = AppendMenuW(hdev, MF_SEPARATOR, 0, PCWSTR::null());
            }
            for (idx, dev) in snap.devices.iter().enumerate() {
                let checked = config.device_id.as_deref() == Some(dev.id.as_str());
                let label = if dev.is_default {
                    format!("{} {}", dev.name, s.tray_device_default_tag)
                } else {
                    dev.name.clone()
                };
                append_str(
                    hdev,
                    MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED },
                    (CMD_DEV_BASE as usize) + idx,
                    &label,
                );
            }
            append_str(hmenu, MF_POPUP, hdev.0 as usize, s.tray_device_submenu);

            append_str(
                hmenu,
                MF_STRING
                    | if config.always_on_top {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                CMD_TOGGLE_TOP as usize,
                s.tray_always_on_top,
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_str(hmenu, MF_STRING, CMD_OPEN_SETTINGS as usize, s.tray_settings);
            append_str(hmenu, MF_STRING, CMD_EXIT as usize, s.tray_exit);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);

            // KB135788 fix:
            // 1. Bring owner window to foreground BEFORE TrackPopupMenuEx.
            // 2. Use TPM_RETURNCMD | TPM_NONOTIFY for deterministic selection.
            // 3. Immediately PostMessageW(hwnd, WM_NULL, 0, 0) AFTER TrackPopupMenuEx.
            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_RIGHTBUTTON
                    | TPM_RETURNCMD
                    | TPM_NONOTIFY
                    | TPM_BOTTOMALIGN
                    | TPM_RIGHTALIGN)
                    .0,
                pt.x,
                pt.y,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu); // Automatically destroys child submenus too

            let id = cmd.0 as u32;
            match id {
                0 => None,
                CMD_TOGGLE_ENABLE => Some(TrayMenuAction::ToggleEnable),
                CMD_SHOW_FLYOUT => Some(TrayMenuAction::ShowFlyout),
                CMD_OPEN_SETTINGS => Some(TrayMenuAction::OpenSettings),
                CMD_TOGGLE_TOP => Some(TrayMenuAction::ToggleAlwaysOnTop),
                CMD_MODE_MASTER => Some(TrayMenuAction::SetMode(LimiterMode::Master)),
                CMD_MODE_CHANNEL => Some(TrayMenuAction::SetMode(LimiterMode::PerChannel)),
                CMD_MODE_APP => Some(TrayMenuAction::SetMode(LimiterMode::PerApp)),
                CMD_EXIT => Some(TrayMenuAction::Exit),
                CMD_DEV_DEFAULT => Some(TrayMenuAction::SelectDevice(None)),
                x if x >= CMD_DEV_BASE => {
                    let idx = (x - CMD_DEV_BASE) as usize;
                    snap.devices
                        .get(idx)
                        .map(|d| TrayMenuAction::SelectDevice(Some(d.id.clone())))
                }
                _ => None,
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_UID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
        unsafe {
            if !self.icon_disabled.is_invalid() {
                let _ = DestroyIcon(self.icon_disabled);
            }
            if !self.icon_enabled.is_invalid() {
                let _ = DestroyIcon(self.icon_enabled);
            }
            if !self.icon_limiting.is_invalid() {
                let _ = DestroyIcon(self.icon_limiting);
            }
        }
    }
}
