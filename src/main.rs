#![windows_subsystem = "windows"]

mod audio;
mod config;
mod icon;
mod i18n;
mod ui;

use audio::{AudioCommand, AudioEngineHandle, AudioSnapshot, WM_APP_AUDIO_STATE};
use config::{set_autostart, to_wide, AppConfig, LimiterMode};
use icon::{create_tray_icon, IconState};
use i18n::{format_template, strings};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use ui::flyout::{FlyoutHit, FlyoutRenderer, FLYOUT_HEIGHT_DIP, FLYOUT_WIDTH_DIP};
use ui::settings::{SettingsAction, SettingsRenderer, SETTINGS_HEIGHT_DIP, SETTINGS_WIDTH_DIP};
use ui::tray::{TrayIcon, TrayMenuAction, WM_APP_TRAY};
use ui::{
    apply_dwm_window_style, center_window_on_cursor_monitor, position_flyout_near_cursor,
    D2DFactories, ThemePalette,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, TME_LEAVE, TRACKMOUSEEVENT,
    VK_DOWN, VK_ESCAPE, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, FindWindowW,
    GetMessageW, GetWindowLongPtrW, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    GWL_EXSTYLE,
    GWL_STYLE, HICON, HTCAPTION, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDC_ARROW,
    MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_RESTORE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DPICHANGED, WM_ENDSESSION,
    WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONUP,
    WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

const WM_APP_SHOW_FLYOUT: u32 = 0x8000 + 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const NIN_SELECT: u32 = 0x0400;
const TIMER_FLYOUT_UI: usize = 1;
const TIMER_SETTINGS_UI: usize = 2;
const HOTKEY_TOGGLE_ID: i32 = 1;

const FLYOUT_CLASS: PCWSTR = w!("SoundLockRS_Flyout");
const SETTINGS_CLASS: PCWSTR = w!("SoundLockRS_Settings");

struct AppState {
    config: AppConfig,
    factories: D2DFactories,
    flyout_hwnd: HWND,
    settings_hwnd: Option<HWND>,
    app_icon: HICON,
    tray: TrayIcon,
    audio: AudioEngineHandle,
    flyout_ui: FlyoutRenderer,
    settings_ui: SettingsRenderer,
    taskbar_created_msg: u32,
    flyout_visible: bool,
    last_deactivate: Instant,
    tracking_flyout_mouse: bool,
    tracking_settings_mouse: bool,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut borrow = cell.try_borrow_mut().ok()?;
        borrow.as_mut().map(f)
    })
}

fn dip_to_px(dip: f32, dpi: u32) -> i32 {
    ((dip * dpi as f32) / 96.0).round() as i32
}

fn px_to_dip(px: i32, dpi: u32) -> f32 {
    (px as f32 * 96.0) / dpi.max(96) as f32
}

fn get_xy_lparam(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 as u32 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 as u32 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

impl AppState {
    fn snapshot(&self) -> AudioSnapshot {
        self.audio
            .snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    fn current_icon_state(&self, snap: &AudioSnapshot) -> IconState {
        if !snap.enabled {
            IconState::Disabled
        } else if snap.is_limiting {
            IconState::Limiting
        } else {
            IconState::Enabled
        }
    }

    fn format_tooltip(&self, snap: &AudioSnapshot) -> String {
        let s = strings(self.config.language);
        let mode_label = match self.config.mode {
            LimiterMode::Master => s.mode_master,
            LimiterMode::PerChannel => s.mode_channel,
            LimiterMode::PerApp => s.mode_app,
        };
        if snap.enabled {
            if snap.is_limiting {
                format_template(
                    s.tooltip_limiting,
                    &[
                        &format!("{:.1}", snap.gain_reduction_db),
                        &self.config.threshold_percent.to_string(),
                        &format!("{:.1}", snap.threshold_db),
                        mode_label,
                    ],
                )
            } else {
                format_template(
                    s.tooltip_enabled,
                    &[
                        &self.config.threshold_percent.to_string(),
                        &format!("{:.1}", snap.threshold_db),
                        mode_label,
                    ],
                )
            }
        } else {
            format_template(
                s.tooltip_paused,
                &[&self.config.threshold_percent.to_string(), mode_label],
            )
        }
    }

    fn sync_tray(&mut self) {
        let snap = self.snapshot();
        let state = self.current_icon_state(&snap);
        let tip = self.format_tooltip(&snap);
        self.tray.update(state, &tip);
    }

    fn sync_hotkey(&self) {
        unsafe {
            let _ = UnregisterHotKey(self.flyout_hwnd, HOTKEY_TOGGLE_ID);
            if self.config.hotkey_enabled {
                let _ = RegisterHotKey(
                    self.flyout_hwnd,
                    HOTKEY_TOGGLE_ID,
                    HOT_KEY_MODIFIERS(
                        MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0,
                    ),
                    b'L' as u32,
                );
            }
        }
    }

    fn set_enabled(&mut self, enable: bool) {
        self.audio.send(AudioCommand::SetEnabled(enable));
        self.sync_tray();
        self.invalidate_all();
    }

    fn toggle_enabled(&mut self) {
        let next = !self.audio.is_enabled();
        self.set_enabled(next);
    }

    fn apply_config_change(&mut self) {
        self.config.save();
        self.audio
            .send(AudioCommand::UpdateConfig(self.config.clone()));
        self.sync_tray();
        self.invalidate_all();
    }

    fn set_threshold(&mut self, pct: u32) {
        let clamped = pct.min(100);
        if self.config.threshold_percent != clamped {
            self.config.threshold_percent = clamped;
            self.apply_config_change();
        }
    }

    fn set_mode(&mut self, mode: LimiterMode) {
        if self.config.mode != mode {
            self.config.mode = mode;
            self.apply_config_change();
        }
    }

    fn set_always_on_top(&mut self, top: bool) {
        if self.config.always_on_top != top {
            self.config.always_on_top = top;
            self.config.save();
            unsafe {
                let _ = SetWindowPos(
                    self.flyout_hwnd,
                    if top { HWND_TOPMOST } else { HWND_NOTOPMOST },
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            if top && !self.flyout_visible {
                self.show_flyout(false);
            }
            self.invalidate_all();
        }
    }

    fn show_flyout(&mut self, near_cursor: bool) {
        unsafe {
            let dpi = GetDpiForWindow(self.flyout_hwnd).max(96);
            let w_px = dip_to_px(FLYOUT_WIDTH_DIP, dpi);
            let h_px = dip_to_px(FLYOUT_HEIGHT_DIP, dpi);
            if near_cursor {
                position_flyout_near_cursor(
                    self.flyout_hwnd,
                    w_px,
                    h_px,
                    self.config.always_on_top,
                );
            } else {
                let _ = ShowWindow(self.flyout_hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(self.flyout_hwnd);
            self.flyout_visible = true;
            let _ = SetTimer(self.flyout_hwnd, TIMER_FLYOUT_UI, 16, None);
            self.audio.send(AudioCommand::SetUiVisible(true));
            let _ = InvalidateRect(self.flyout_hwnd, None, false);
        }
    }

    fn hide_flyout(&mut self) {
        if !self.flyout_visible {
            return;
        }
        unsafe {
            let _ = KillTimer(self.flyout_hwnd, TIMER_FLYOUT_UI);
            let _ = ShowWindow(self.flyout_hwnd, SW_HIDE);
        }
        self.flyout_visible = false;
        self.flyout_ui.dragging_slider = false;
        let settings_vis = self
            .settings_hwnd
            .map(|h| unsafe { IsWindowVisible(h).as_bool() })
            .unwrap_or(false);
        if !settings_vis {
            self.audio.send(AudioCommand::SetUiVisible(false));
        }
    }

    fn toggle_flyout(&mut self) {
        if self.flyout_visible {
            self.hide_flyout();
        } else if self.last_deactivate.elapsed() > Duration::from_millis(180) {
            self.show_flyout(true);
        }
    }

    fn open_settings(&mut self) {
        self.settings_ui.refresh_autostart_cache();
        if let Some(hwnd) = self.settings_hwnd {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetTimer(hwnd, TIMER_SETTINGS_UI, 100, None);
                self.audio.send(AudioCommand::SetUiVisible(true));
                self.audio.send(AudioCommand::RefreshSessions);
                let _ = InvalidateRect(hwnd, None, false);
            }
            return;
        }

        let settings_title = to_wide(strings(self.config.language).settings_window_title);
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let style =
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME;
            let hwnd = CreateWindowExW(
                Default::default(),
                SETTINGS_CLASS,
                PCWSTR(settings_title.as_ptr()),
                style,
                0,
                0,
                500,
                600,
                None,
                None,
                hinst,
                None,
            );
            if let Ok(hwnd) = hwnd {
                let dpi = GetDpiForWindow(hwnd).max(96);
                let mut rc = RECT {
                    left: 0,
                    top: 0,
                    right: dip_to_px(SETTINGS_WIDTH_DIP, dpi),
                    bottom: dip_to_px(SETTINGS_HEIGHT_DIP, dpi),
                };
                let _ = AdjustWindowRectExForDpi(&mut rc, style, false, Default::default(), dpi);
                center_window_on_cursor_monitor(hwnd, rc.right - rc.left, rc.bottom - rc.top);

                let palette = ThemePalette::resolve(self.config.theme);
                apply_dwm_window_style(hwnd, palette.dark);
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(ICON_SMALL as usize),
                    LPARAM(self.app_icon.0 as isize),
                );
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(ICON_BIG as usize),
                    LPARAM(self.app_icon.0 as isize),
                );

                self.settings_hwnd = Some(hwnd);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetTimer(hwnd, TIMER_SETTINGS_UI, 100, None);
                self.audio.send(AudioCommand::SetUiVisible(true));
                self.audio.send(AudioCommand::RefreshSessions);
            }
        }
    }

    fn handle_settings_action(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::SelectDevice(dev_id) => {
                self.config.device_id = dev_id;
                self.apply_config_change();
            }
            SettingsAction::SetMode(m) => {
                self.set_mode(m);
                if m == LimiterMode::PerApp {
                    self.audio.send(AudioCommand::RefreshSessions);
                }
            }
            SettingsAction::ToggleChannel(ch) => {
                self.config.toggle_channel(ch);
                self.apply_config_change();
            }
            SettingsAction::ToggleStereoLink => {
                self.config.stereo_link = !self.config.stereo_link;
                self.apply_config_change();
            }
            SettingsAction::ToggleAppExcluded(name) => {
                self.config.toggle_app_excluded(&name);
                self.apply_config_change();
            }
            SettingsAction::RefreshSessions => {
                self.audio.send(AudioCommand::RefreshSessions);
            }
            SettingsAction::SetWindowMs(ms) => {
                self.config.window_ms = ms;
                self.apply_config_change();
            }
            SettingsAction::SetReleaseSpeed(spd) => {
                self.config.release_db_per_sec = spd;
                self.apply_config_change();
            }
            SettingsAction::ToggleAutostart => {
                let target = !self.settings_ui.autostart_cached;
                if set_autostart(target) {
                    self.settings_ui.autostart_cached = target;
                }
                self.invalidate_all();
            }
            SettingsAction::ToggleAutoEnable => {
                self.config.auto_enable = !self.config.auto_enable;
                self.config.save();
                self.invalidate_all();
            }
            SettingsAction::ToggleAlwaysOnTop => {
                self.set_always_on_top(!self.config.always_on_top);
            }
            SettingsAction::ToggleHotkey => {
                self.config.hotkey_enabled = !self.config.hotkey_enabled;
                self.config.save();
                self.sync_hotkey();
                self.invalidate_all();
            }
            SettingsAction::SetTheme(tm) => {
                self.config.theme = tm;
                self.config.save();
                self.invalidate_all();
            }
            SettingsAction::SetLanguage(lang) => {
                self.config.language = lang;
                self.config.save();
                if let Some(sh) = self.settings_hwnd {
                    let title = to_wide(strings(lang).settings_window_title);
                    unsafe {
                        let _ = SetWindowTextW(sh, PCWSTR(title.as_ptr()));
                    }
                }
                self.sync_tray();
                self.invalidate_all();
            }
        }
    }

    fn invalidate_all(&self) {
        unsafe {
            if self.flyout_visible {
                let _ = InvalidateRect(self.flyout_hwnd, None, false);
            }
            if let Some(sh) = self.settings_hwnd {
                if IsWindowVisible(sh).as_bool() {
                    let _ = InvalidateRect(sh, None, false);
                }
            }
        }
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    // Single-instance check (Local\ avoids cross-session permission issues)
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\SoundLockRS_SingleInstance_v2")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            if let Ok(existing) = FindWindowW(FLYOUT_CLASS, PCWSTR::null()) {
                let _ = PostMessageW(existing, WM_APP_SHOW_FLYOUT, WPARAM(0), LPARAM(0));
            }
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            CoUninitialize();
        }
        return;
    }

    let config = AppConfig::load();
    let Ok(factories) = D2DFactories::new() else {
        unsafe {
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            CoUninitialize();
        }
        return;
    };
    let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let app_icon = create_tray_icon(IconState::Enabled, 32);

    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

        let flyout_cls = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(flyout_wndproc),
            hInstance: hinst.into(),
            hIcon: app_icon,
            hCursor: cursor,
            lpszClassName: FLYOUT_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&flyout_cls);

        let settings_cls = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wndproc),
            hInstance: hinst.into(),
            hIcon: app_icon,
            hCursor: cursor,
            lpszClassName: SETTINGS_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&settings_cls);
    }

    let flyout_hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            FLYOUT_CLASS,
            w!("SoundLock RS"),
            WS_POPUP,
            0,
            0,
            280,
            382,
            None,
            None,
            hinst,
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(_) => {
            unsafe {
                if !app_icon.is_invalid() {
                    let _ = DestroyIcon(app_icon);
                }
                if let Ok(h) = mutex {
                    let _ = CloseHandle(h);
                }
                CoUninitialize();
            }
            return;
        }
    };

    let dpi = unsafe { GetDpiForWindow(flyout_hwnd).max(96) };
    let w_px = dip_to_px(FLYOUT_WIDTH_DIP, dpi);
    let h_px = dip_to_px(FLYOUT_HEIGHT_DIP, dpi);
    unsafe {
        let _ = SetWindowPos(
            flyout_hwnd,
            HWND_TOPMOST,
            0,
            0,
            w_px,
            h_px,
            SWP_NOMOVE | SWP_NOACTIVATE,
        );
    }

    let palette = ThemePalette::resolve(config.theme);
    apply_dwm_window_style(flyout_hwnd, palette.dark);

    let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let tray = TrayIcon::new(flyout_hwnd);
    let Ok(audio) = AudioEngineHandle::start(config.clone(), flyout_hwnd) else {
        drop(tray);
        unsafe {
            let _ = DestroyWindow(flyout_hwnd);
            if !app_icon.is_invalid() {
                let _ = DestroyIcon(app_icon);
            }
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            CoUninitialize();
        }
        return;
    };

    let show_on_start = config.always_on_top;

    let state = AppState {
        config,
        factories,
        flyout_hwnd,
        settings_hwnd: None,
        app_icon,
        tray,
        audio,
        flyout_ui: FlyoutRenderer::new(),
        settings_ui: SettingsRenderer::new(),
        taskbar_created_msg,
        flyout_visible: false,
        last_deactivate: Instant::now() - Duration::from_secs(1),
        tracking_flyout_mouse: false,
        tracking_settings_mouse: false,
    };

    APP.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    with_app(|app| {
        app.sync_hotkey();
        app.sync_tray();
        if show_on_start {
            app.show_flyout(true);
        }
    });

    // Standard Win32 message loop
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Clean teardown: restore volumes, remove tray icon, close handles
    APP.with(|cell| {
        if let Some(mut app) = cell.borrow_mut().take() {
            app.config.save();
            unsafe {
                let _ = UnregisterHotKey(app.flyout_hwnd, HOTKEY_TOGGLE_ID);
                if let Some(sh) = app.settings_hwnd {
                    let _ = DestroyWindow(sh);
                }
                if !app.app_icon.is_invalid() {
                    let _ = DestroyIcon(app.app_icon);
                }
            }
            app.audio.shutdown();
            drop(app.tray);
        }
    });

    unsafe {
        if let Ok(h) = mutex {
            let _ = CloseHandle(h);
        }
        CoUninitialize();
    }
}

unsafe extern "system" fn flyout_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Handle Explorer restart TaskbarCreated recovery
    let is_taskbar_created = with_app(|app| msg != 0 && msg == app.taskbar_created_msg)
        .unwrap_or(false);
    if is_taskbar_created {
        with_app(|app| {
            let snap = app.snapshot();
            let st = app.current_icon_state(&snap);
            let tip = app.format_tooltip(&snap);
            app.tray.recreate(st, &tip);
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => LRESULT(1), // Zero flicker — Direct2D paints full client area

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            with_app(|app| {
                let snap = app.snapshot();
                app.flyout_ui
                    .render(hwnd, &app.factories, &app.config, &snap);
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }

        WM_SIZE => {
            with_app(|app| app.flyout_ui.resize(hwnd));
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let suggested = *(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOACTIVATE,
            );
            with_app(|app| {
                app.flyout_ui.resize(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            });
            LRESULT(0)
        }

        WM_SETTINGCHANGE => {
            with_app(|app| app.invalidate_all());
            LRESULT(0)
        }

        WM_TIMER if wparam.0 == TIMER_FLYOUT_UI => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }

        WM_APP_AUDIO_STATE => {
            with_app(|app| {
                app.sync_tray();
                app.invalidate_all();
            });
            LRESULT(0)
        }

        WM_APP_SHOW_FLYOUT => {
            with_app(|app| app.show_flyout(true));
            LRESULT(0)
        }

        WM_HOTKEY if wparam.0 as i32 == HOTKEY_TOGGLE_ID => {
            with_app(|app| app.toggle_enabled());
            LRESULT(0)
        }

        WM_APP_TRAY => {
            let event = (lparam.0 as u32) & 0xFFFF;
            match event {
                WM_LBUTTONUP | NIN_SELECT => {
                    with_app(|app| app.toggle_flyout());
                }
                WM_MBUTTONUP => {
                    with_app(|app| app.toggle_enabled());
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    // Clone config & audio snapshot and RELEASE RefCell borrow before
                    // TrackPopupMenuEx runs its modal message loop (prevents re-entrancy).
                    let pair = with_app(|app| (app.config.clone(), app.snapshot()));
                    let menu_result = pair
                        .and_then(|(cfg, snap)| TrayIcon::show_context_menu(hwnd, &cfg, &snap));

                    if let Some(action) = menu_result {
                        match action {
                            TrayMenuAction::ToggleEnable => {
                                with_app(|app| app.toggle_enabled());
                            }
                            TrayMenuAction::ShowFlyout => {
                                with_app(|app| app.show_flyout(true));
                            }
                            TrayMenuAction::OpenSettings => {
                                with_app(|app| app.open_settings());
                            }
                            TrayMenuAction::ToggleAlwaysOnTop => {
                                with_app(|app| app.set_always_on_top(!app.config.always_on_top));
                            }
                            TrayMenuAction::SetMode(m) => {
                                with_app(|app| app.set_mode(m));
                            }
                            TrayMenuAction::SelectDevice(dev_id) => {
                                with_app(|app| {
                                    app.config.device_id = dev_id;
                                    app.apply_config_change();
                                });
                            }
                            TrayMenuAction::Exit => {
                                let _ = DestroyWindow(hwnd);
                            }
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }

        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) as u32;
            if active == WA_INACTIVE {
                with_app(|app| {
                    app.last_deactivate = Instant::now();
                    if !app.config.always_on_top {
                        app.hide_flyout();
                    }
                });
            }
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let (px, py) = get_xy_lparam(lparam);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let x = px_to_dip(px, dpi);
            let y = px_to_dip(py, dpi);

            with_app(|app| {
                if !app.tracking_flyout_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_flyout_mouse = true;
                }

                if app.flyout_ui.dragging_slider {
                    let pct = app.flyout_ui.layout.y_to_threshold_percent(y);
                    app.set_threshold(pct);
                } else {
                    let hit = app.flyout_ui.layout.hit_test(x, y);
                    if app.flyout_ui.hover != hit {
                        app.flyout_ui.hover = hit;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            });
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            with_app(|app| {
                app.tracking_flyout_mouse = false;
                if app.flyout_ui.hover != FlyoutHit::None {
                    app.flyout_ui.hover = FlyoutHit::None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let (px, py) = get_xy_lparam(lparam);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let x = px_to_dip(px, dpi);
            let y = px_to_dip(py, dpi);

            let drag_header = with_app(|app| {
                let hit = app.flyout_ui.layout.hit_test(x, y);
                match hit {
                    FlyoutHit::HeaderDrag => return true,
                    FlyoutHit::PinBtn => app.set_always_on_top(!app.config.always_on_top),
                    FlyoutHit::SettingsBtn => app.open_settings(),
                    FlyoutHit::ModeMaster => app.set_mode(LimiterMode::Master),
                    FlyoutHit::ModeChannel => app.set_mode(LimiterMode::PerChannel),
                    FlyoutHit::ModeApp => app.set_mode(LimiterMode::PerApp),
                    FlyoutHit::EnableBtn => app.toggle_enabled(),
                    FlyoutHit::SliderTrack => {
                        app.flyout_ui.dragging_slider = true;
                        let _ = SetCapture(hwnd);
                        let pct = app.flyout_ui.layout.y_to_threshold_percent(y);
                        app.set_threshold(pct);
                    }
                    FlyoutHit::None => {}
                }
                false
            })
            .unwrap_or(false);

            if drag_header {
                let _ = ReleaseCapture();
                let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            }
            LRESULT(0)
        }

        WM_LBUTTONUP => {
            with_app(|app| {
                if app.flyout_ui.dragging_slider {
                    app.flyout_ui.dragging_slider = false;
                    let _ = ReleaseCapture();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            let shift_down = (GetKeyState(VK_SHIFT.0 as i32) & 0x8000u16 as i16) != 0;
            let step: i32 = if shift_down { 1 } else { 2 };
            let dir = if delta > 0 { step } else { -step };
            with_app(|app| {
                let next = (app.config.threshold_percent as i32 + dir).clamp(0, 100) as u32;
                app.set_threshold(next);
            });
            LRESULT(0)
        }

        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            with_app(|app| {
                if vk == VK_UP.0 {
                    app.set_threshold((app.config.threshold_percent + 1).min(100));
                } else if vk == VK_DOWN.0 {
                    app.set_threshold(app.config.threshold_percent.saturating_sub(1));
                } else if vk == VK_SPACE.0 {
                    app.toggle_enabled();
                } else if vk == VK_ESCAPE.0 && !app.config.always_on_top {
                    app.hide_flyout();
                }
            });
            LRESULT(0)
        }

        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }

        WM_ENDSESSION => {
            // wParam == 0 means logoff/shutdown was cancelled; do not exit!
            if wparam.0 != 0 {
                // Synchronously save config and restore audio volumes BEFORE returning,
                // because Windows may terminate the process immediately after WM_ENDSESSION.
                with_app(|app| {
                    app.config.save();
                    app.audio.shutdown();
                });
            }
            LRESULT(0)
        }

        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_FLYOUT_UI);
            with_app(|app| app.flyout_ui.discard_target());
            PostQuitMessage(0);
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            with_app(|app| {
                let snap = app.snapshot();
                app.settings_ui
                    .render(hwnd, &app.factories, &app.config, &snap);
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }

        WM_SIZE => {
            with_app(|app| {
                app.settings_ui.resize(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            });
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let suggested = *(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOACTIVATE,
            );
            with_app(|app| {
                app.settings_ui.resize(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            });
            LRESULT(0)
        }

        WM_TIMER if wparam.0 == TIMER_SETTINGS_UI => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let (px, py) = get_xy_lparam(lparam);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let x = px_to_dip(px, dpi);
            let y = px_to_dip(py, dpi);

            with_app(|app| {
                if !app.tracking_settings_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_settings_mouse = true;
                }
                if app.settings_ui.update_hover(x, y) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            with_app(|app| {
                app.tracking_settings_mouse = false;
                if app.settings_ui.hover_idx.is_some() {
                    app.settings_ui.hover_idx = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let (px, py) = get_xy_lparam(lparam);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let x = px_to_dip(px, dpi);
            let y = px_to_dip(py, dpi);

            let act = with_app(|app| app.settings_ui.hit_action(x, y)).flatten();
            if let Some(a) = act {
                with_app(|app| app.handle_settings_action(a));
            }
            LRESULT(0)
        }

        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            let scroll = -(delta as f32 / 120.0) * 42.0;
            with_app(|app| {
                app.settings_ui.scroll_by(scroll);
                let _ = InvalidateRect(hwnd, None, false);
            });
            LRESULT(0)
        }

        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }

        WM_CLOSE => {
            let _ = KillTimer(hwnd, TIMER_SETTINGS_UI);
            let _ = ShowWindow(hwnd, SW_HIDE);
            with_app(|app| {
                if !app.flyout_visible {
                    app.audio.send(AudioCommand::SetUiVisible(false));
                }
            });
            LRESULT(0)
        }

        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_SETTINGS_UI);
            with_app(|app| {
                app.settings_ui.discard_target();
                app.settings_hwnd = None;
            });
            LRESULT(0)
        }

        _ => {
            let _ = (GetWindowLongPtrW(hwnd, GWL_STYLE), GetWindowLongPtrW(hwnd, GWL_EXSTYLE));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}
