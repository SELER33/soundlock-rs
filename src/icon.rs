use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    Disabled,
    Enabled,
    Limiting,
}

/// Programmatically rasterizes a crisp, anti-aliased 32-bit ARGB vector icon
/// (rounded shield badge + sound wave / limiter bar) with zero external assets.
pub fn create_tray_icon(state: IconState, size: i32) -> HICON {
    let size = size.clamp(16, 128);
    let w = size as usize;
    let h = size as usize;
    let mut pixels = vec![0u32; w * h];

    let (bg_top, bg_bot, accent) = match state {
        IconState::Disabled => ((0x64u8, 0x74u8, 0x8Bu8), (0x47u8, 0x55u8, 0x69u8), (0xE2u8, 0xE8u8, 0xF0u8)),
        IconState::Enabled => ((0x10u8, 0xB9u8, 0x81u8), (0x05u8, 0x96u8, 0x69u8), (0xFFu8, 0xFFu8, 0xFFu8)),
        IconState::Limiting => ((0xF9u8, 0x73u8, 0x16u8), (0xEFu8, 0x44u8, 0x44u8), (0xFFu8, 0xFFu8, 0xFFu8)),
    };

    let fs = size as f32;
    let cx = fs * 0.5;
    let cy = fs * 0.5;
    let half = fs * 0.44;
    let corner = fs * 0.24;

    // 2x2 supersampling for crisp anti-aliased edges at any DPI
    for py in 0..h {
        for px in 0..w {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;

            for sy in 0..2 {
                for sx in 0..2 {
                    let x = px as f32 + 0.25 + sx as f32 * 0.5;
                    let y = py as f32 + 0.25 + sy as f32 * 0.5;

                    // Rounded square SDF
                    let dx = (x - cx).abs() - (half - corner);
                    let dy = (y - cy).abs() - (half - corner);
                    let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - corner;

                    if dist <= 0.0 {
                        let t = (y / fs).clamp(0.0, 1.0);
                        let mut r = bg_top.0 as f32 * (1.0 - t) + bg_bot.0 as f32 * t;
                        let mut g = bg_top.1 as f32 * (1.0 - t) + bg_bot.1 as f32 * t;
                        let mut b = bg_top.2 as f32 * (1.0 - t) + bg_bot.2 as f32 * t;

                        // Normalized coords in [-1, 1]
                        let nx = (x - cx) / half;
                        let ny = (y - cy) / half;

                        // Draw horizontal limiter ceiling bar near top + 3 audio bars underneath
                        let mut fg = false;
                        // Ceiling cap line
                        if nx.abs() <= 0.58 && (ny - (-0.42)).abs() <= 0.11 {
                            fg = true;
                        }
                        // 3 vertical equalizer bars capped below the limiter line
                        let bars: [(f32, f32, f32); 3] = [
                            (-0.40, -0.05, 0.55),
                            (0.0, -0.22, 0.55),
                            (0.40, 0.08, 0.55),
                        ];
                        for &(bx, top, bot) in &bars {
                            if (nx - bx).abs() <= 0.12 && ny >= top && ny <= bot {
                                fg = true;
                            }
                        }

                        // Diagonal slash if disabled
                        if state == IconState::Disabled {
                            let diag = (nx - ny).abs();
                            if diag <= 0.10 && nx.abs() <= 0.65 && ny.abs() <= 0.65 {
                                r = 0x1E as f32;
                                g = 0x29 as f32;
                                b = 0x3B as f32;
                                fg = false;
                            }
                        }

                        if fg {
                            r = accent.0 as f32;
                            g = accent.1 as f32;
                            b = accent.2 as f32;
                        }

                        acc_r += r;
                        acc_g += g;
                        acc_b += b;
                        acc_a += 255.0;
                    }
                }
            }

            let a = (acc_a * 0.25).clamp(0.0, 255.0) as u32;
            let (r, g, b) = if acc_a > 0.0 {
                let scale = 255.0 / acc_a;
                // Premultiply alpha for Win32 32-bit icons
                let af = a as f32 / 255.0;
                (
                    ((acc_r * scale * af).clamp(0.0, 255.0)) as u32,
                    ((acc_g * scale * af).clamp(0.0, 255.0)) as u32,
                    ((acc_b * scale * af).clamp(0.0, 255.0)) as u32,
                )
            } else {
                (0, 0, 0)
            };

            // BGRA little-endian packed u32
            pixels[py * w + px] = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_color: HBITMAP = match CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        {
            Ok(bmp) => bmp,
            Err(_) => return HICON::default(),
        };

        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        }

        let mask_bytes = vec![0u8; ((w + 15) / 16) * 2 * h];
        let hbm_mask = CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const _));

        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        hicon
    }
}
