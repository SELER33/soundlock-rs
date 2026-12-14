pub mod flyout;
pub mod settings;
pub mod tray;

use crate::config::{is_system_dark_mode, ThemeMode};
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
};

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub dark: bool,
    pub bg: D2D1_COLOR_F,
    pub card: D2D1_COLOR_F,
    pub card_hover: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub warning: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub track_bg: D2D1_COLOR_F,
    pub meter_bg: D2D1_COLOR_F,
    pub white: D2D1_COLOR_F,
}

#[inline]
pub const fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

impl ThemePalette {
    pub fn resolve(mode: ThemeMode) -> Self {
        let dark = match mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => is_system_dark_mode(),
        };
        if dark {
            Self {
                dark: true,
                bg: rgba(0x14171F, 1.0),
                card: rgba(0x1D222E, 1.0),
                card_hover: rgba(0x262D3D, 1.0),
                border: rgba(0x2E3748, 1.0),
                text_primary: rgba(0xF1F5F9, 1.0),
                text_secondary: rgba(0x94A3B8, 1.0),
                accent: rgba(0x10B981, 1.0),
                accent_hover: rgba(0x059669, 1.0),
                accent_soft: rgba(0x10B981, 0.18),
                warning: rgba(0xF59E0B, 1.0),
                danger: rgba(0xEF4444, 1.0),
                track_bg: rgba(0x2B3345, 1.0),
                meter_bg: rgba(0x0F1218, 1.0),
                white: rgba(0xFFFFFF, 1.0),
            }
        } else {
            Self {
                dark: false,
                bg: rgba(0xF3F5F9, 1.0),
                card: rgba(0xFFFFFF, 1.0),
                card_hover: rgba(0xEEF2F7, 1.0),
                border: rgba(0xD8E0EC, 1.0),
                text_primary: rgba(0x0F172A, 1.0),
                text_secondary: rgba(0x64748B, 1.0),
                accent: rgba(0x059669, 1.0),
                accent_hover: rgba(0x047857, 1.0),
                accent_soft: rgba(0x059669, 0.14),
                warning: rgba(0xD97706, 1.0),
                danger: rgba(0xDC2626, 1.0),
                track_bg: rgba(0xCBD5E1, 1.0),
                meter_bg: rgba(0xE2E8F0, 1.0),
                white: rgba(0xFFFFFF, 1.0),
            }
        }
    }
}

pub struct D2DFactories {
    pub d2d: ID2D1Factory,
    pub _dwrite: IDWriteFactory,
    pub fmt_title: IDWriteTextFormat,
    pub fmt_section: IDWriteTextFormat,
    pub fmt_body: IDWriteTextFormat,
    pub fmt_small: IDWriteTextFormat,
    pub fmt_big_num: IDWriteTextFormat,
}

impl D2DFactories {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let make_fmt = |size: f32, weight| -> windows::core::Result<IDWriteTextFormat> {
                let fmt = dwrite.CreateTextFormat(
                    w!("Microsoft YaHei UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                Ok(fmt)
            };

            let fmt_title = make_fmt(14.0, DWRITE_FONT_WEIGHT_BOLD)?;
            let fmt_section = make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let fmt_body = make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            let fmt_small = make_fmt(10.5, DWRITE_FONT_WEIGHT_NORMAL)?;
            let fmt_big_num = make_fmt(22.0, DWRITE_FONT_WEIGHT_BOLD)?;

            Ok(Self {
                d2d,
                _dwrite: dwrite,
                fmt_title,
                fmt_section,
                fmt_body,
                fmt_small,
                fmt_big_num,
            })
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DipRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl DipRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

pub fn make_brush(
    rt: &ID2D1HwndRenderTarget,
    color: D2D1_COLOR_F,
) -> windows::core::Result<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&color, None) }
}

pub fn fill_round_rect(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    radius: f32,
    color: D2D1_COLOR_F,
) {
    if let Ok(brush) = make_brush(rt, color) {
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            rt.FillRoundedRectangle(&rr, &brush);
        }
    }
}

pub fn stroke_round_rect(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    radius: f32,
    color: D2D1_COLOR_F,
    width: f32,
) {
    if let Ok(brush) = make_brush(rt, color) {
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            rt.DrawRoundedRectangle(&rr, &brush, width, None);
        }
    }
}

pub fn draw_line(
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: D2D1_COLOR_F,
    width: f32,
) {
    if let Ok(brush) = make_brush(rt, color) {
        unsafe {
            rt.DrawLine(
                D2D_POINT_2F { x: x0, y: y0 },
                D2D_POINT_2F { x: x1, y: y1 },
                &brush,
                width,
                None,
            );
        }
    }
}

pub fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: DipRect,
    color: D2D1_COLOR_F,
    align: DWRITE_TEXT_ALIGNMENT,
) {
    if let Ok(brush) = make_brush(rt, color) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetTextAlignment(align);
            rt.DrawText(
                &wide,
                fmt,
                &rect.to_d2d(),
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

pub fn apply_dwm_window_style(hwnd: HWND, dark: bool) {
    unsafe {
        let dark_val = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
    }
}

/// Multi-monitor aware positioning: places the flyout cleanly inside the active monitor's
/// work area (`rcWork`), respecting taskbar position (bottom/top/left/right) and DPI.
pub fn position_flyout_near_cursor(
    hwnd: HWND,
    width_px: i32,
    height_px: i32,
    always_on_top: bool,
) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let margin = 10;
        let mut x = pt.x - width_px / 2;
        let mut y = pt.y - height_px - margin;

        // If taskbar is at top, open below cursor
        if y < work.top + margin {
            y = work.top + margin;
        }
        // Clamp within current monitor's work area
        if y + height_px > work.bottom - margin {
            y = (work.bottom - height_px - margin).max(work.top + margin);
        }
        if x < work.left + margin {
            x = work.left + margin;
        }
        if x + width_px > work.right - margin {
            x = (work.right - width_px - margin).max(work.left + margin);
        }

        let insert_after = if always_on_top {
            HWND_TOPMOST
        } else {
            HWND_TOPMOST // Flyout always floats above taskbar while open
        };

        let _ = SetWindowPos(
            hwnd,
            insert_after,
            x,
            y,
            width_px,
            height_px,
            SWP_SHOWWINDOW,
        );
    }
}

pub fn center_window_on_cursor_monitor(hwnd: HWND, width_px: i32, height_px: i32) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let x = work.left + ((work.right - work.left) - width_px) / 2;
        let y = work.top + ((work.bottom - work.top) - height_px) / 2;
        let _ = SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            x,
            y,
            width_px,
            height_px,
            SWP_NOACTIVATE,
        );
    }
}
