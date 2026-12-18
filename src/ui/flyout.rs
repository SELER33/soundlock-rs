use crate::audio::AudioSnapshot;
use crate::config::{AppConfig, LimiterMode};
use crate::i18n::{format_template, strings};
use crate::ui::{
    apply_dwm_window_style, draw_line, draw_text, fill_round_rect, make_brush, rgba,
    stroke_round_rect, D2DFactories, DipRect, ThemePalette,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1HwndRenderTarget, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

pub const FLYOUT_WIDTH_DIP: f32 = 280.0;
pub const FLYOUT_HEIGHT_DIP: f32 = 382.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlyoutHit {
    None,
    HeaderDrag,
    PinBtn,
    SettingsBtn,
    ModeMaster,
    ModeChannel,
    ModeApp,
    SliderTrack,
    EnableBtn,
}

#[derive(Clone, Copy)]
pub struct FlyoutLayout {
    pub header_drag: DipRect,
    pub pin_btn: DipRect,
    pub settings_btn: DipRect,
    pub device_pill: DipRect,
    pub mode_bar: DipRect,
    pub mode_master: DipRect,
    pub mode_channel: DipRect,
    pub mode_app: DipRect,
    pub main_card: DipRect,
    pub slider_hit: DipRect,
    pub slider_track: DipRect,
    pub meter_area: DipRect,
    pub enable_btn: DipRect,
}

impl FlyoutLayout {
    pub fn compute() -> Self {
        let w = FLYOUT_WIDTH_DIP;
        let pad = 14.0;
        let inner_w = w - pad * 2.0;

        let mode_y = 82.0;
        let mode_h = 28.0;
        let seg_w = (inner_w - 8.0) / 3.0;

        let card_y = 120.0;
        let card_h = 186.0;

        let slider_track = DipRect::new(pad + 44.0, card_y + 48.0, 6.0, 122.0);
        let slider_hit = DipRect::new(pad + 14.0, card_y + 38.0, 66.0, 142.0);
        let meter_area = DipRect::new(pad + 106.0, card_y + 44.0, inner_w - 118.0, 130.0);

        Self {
            header_drag: DipRect::new(0.0, 0.0, w - 110.0, 44.0),
            pin_btn: DipRect::new(w - 106.0, 10.0, 62.0, 26.0),
            settings_btn: DipRect::new(w - 38.0, 10.0, 26.0, 26.0),
            device_pill: DipRect::new(pad, 46.0, inner_w, 26.0),
            mode_bar: DipRect::new(pad, mode_y, inner_w, mode_h),
            mode_master: DipRect::new(pad + 4.0, mode_y + 3.0, seg_w, mode_h - 6.0),
            mode_channel: DipRect::new(pad + 4.0 + seg_w, mode_y + 3.0, seg_w, mode_h - 6.0),
            mode_app: DipRect::new(pad + 4.0 + seg_w * 2.0, mode_y + 3.0, seg_w, mode_h - 6.0),
            main_card: DipRect::new(pad, card_y, inner_w, card_h),
            slider_hit,
            slider_track,
            meter_area,
            enable_btn: DipRect::new(pad, 316.0, inner_w, 38.0),
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> FlyoutHit {
        if self.pin_btn.contains(x, y) {
            FlyoutHit::PinBtn
        } else if self.settings_btn.contains(x, y) {
            FlyoutHit::SettingsBtn
        } else if self.mode_master.contains(x, y) {
            FlyoutHit::ModeMaster
        } else if self.mode_channel.contains(x, y) {
            FlyoutHit::ModeChannel
        } else if self.mode_app.contains(x, y) {
            FlyoutHit::ModeApp
        } else if self.slider_hit.contains(x, y) {
            FlyoutHit::SliderTrack
        } else if self.enable_btn.contains(x, y) {
            FlyoutHit::EnableBtn
        } else if self.header_drag.contains(x, y) {
            FlyoutHit::HeaderDrag
        } else {
            FlyoutHit::None
        }
    }

    pub fn y_to_threshold_percent(&self, y: f32) -> u32 {
        let top = self.slider_track.y;
        let bot = self.slider_track.y + self.slider_track.h;
        let t = ((bot - y) / (bot - top)).clamp(0.0, 1.0);
        (t * 100.0).round() as u32
    }
}

pub struct FlyoutRenderer {
    rt: Option<ID2D1HwndRenderTarget>,
    pub layout: FlyoutLayout,
    pub hover: FlyoutHit,
    pub dragging_slider: bool,
    last_dark: Option<bool>,
}

impl FlyoutRenderer {
    pub fn new() -> Self {
        Self {
            rt: None,
            layout: FlyoutLayout::compute(),
            hover: FlyoutHit::None,
            dragging_slider: false,
            last_dark: None,
        }
    }

    pub fn discard_target(&mut self) {
        self.rt = None;
    }

    fn ensure_target(
        &mut self,
        hwnd: HWND,
        factories: &D2DFactories,
    ) -> windows::core::Result<&ID2D1HwndRenderTarget> {
        if self.rt.is_none() {
            unsafe {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let size = D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                };
                let props = D2D1_RENDER_TARGET_PROPERTIES::default();
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: size,
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                let rt = factories
                    .d2d
                    .CreateHwndRenderTarget(&props, &hwnd_props)?;
                let dpi = GetDpiForWindow(hwnd).max(96) as f32;
                rt.SetDpi(dpi, dpi);
                self.rt = Some(rt);
            }
        }
        Ok(self.rt.as_ref().unwrap())
    }

    pub fn resize(&mut self, hwnd: HWND) {
        if let Some(ref rt) = self.rt {
            unsafe {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let size = D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                };
                let dpi = GetDpiForWindow(hwnd).max(96) as f32;
                rt.SetDpi(dpi, dpi);
                let _ = rt.Resize(&size);
            }
        }
    }

    pub fn render(
        &mut self,
        hwnd: HWND,
        factories: &D2DFactories,
        config: &AppConfig,
        snap: &AudioSnapshot,
    ) {
        let palette = ThemePalette::resolve(config.theme);
        let s = strings(config.language);
        if self.last_dark != Some(palette.dark) {
            apply_dwm_window_style(hwnd, palette.dark);
            self.last_dark = Some(palette.dark);
        }

        let layout = self.layout;
        let hover = self.hover;
        let dragging_slider = self.dragging_slider;

        let Ok(rt) = self.ensure_target(hwnd, factories) else {
            return;
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&palette.bg));

            // Outer subtle border
            stroke_round_rect(
                rt,
                DipRect::new(0.5, 0.5, FLYOUT_WIDTH_DIP - 1.0, FLYOUT_HEIGHT_DIP - 1.0),
                10.0,
                palette.border,
                1.0,
            );

            // 1. Header: status dot + title + pin + settings
            let dot_color = if !snap.enabled {
                palette.text_secondary
            } else if snap.is_limiting {
                palette.warning
            } else {
                palette.accent
            };
            if let Ok(b) = make_brush(rt, dot_color) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: 22.0, y: 24.0 },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    &b,
                );
            }
            draw_text(
                rt,
                &factories.fmt_title,
                "SoundLock RS",
                DipRect::new(34.0, 10.0, FLYOUT_WIDTH_DIP - 146.0, 26.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );

            // Pin button
            let pin_hovered = hover == FlyoutHit::PinBtn;
            if config.always_on_top {
                fill_round_rect(rt, layout.pin_btn, 6.0, palette.accent_soft);
                stroke_round_rect(rt, layout.pin_btn, 6.0, palette.accent, 1.0);
            } else {
                fill_round_rect(
                    rt,
                    layout.pin_btn,
                    6.0,
                    if pin_hovered {
                        palette.card_hover
                    } else {
                        palette.card
                    },
                );
                stroke_round_rect(rt, layout.pin_btn, 6.0, palette.border, 0.75);
            }
            let pin_color = if config.always_on_top {
                palette.accent
            } else if pin_hovered {
                palette.text_primary
            } else {
                palette.text_secondary
            };
            draw_text(
                rt,
                &factories.fmt_small,
                s.pin_button,
                layout.pin_btn,
                pin_color,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );

            // Settings button
            if hover == FlyoutHit::SettingsBtn {
                fill_round_rect(rt, layout.settings_btn, 6.0, palette.card_hover);
            }
            draw_text(
                rt,
                &factories.fmt_title,
                "⚙",
                layout.settings_btn,
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );

            // 2. Device info pill
            fill_round_rect(rt, layout.device_pill, 6.0, palette.card);
            stroke_round_rect(rt, layout.device_pill, 6.0, palette.border, 0.75);
            let dev_text = if snap.active_device_name.is_empty() {
                s.no_output_device.to_string()
            } else if snap.muted {
                format!("{} {}", s.muted_prefix, snap.active_device_name)
            } else if snap.is_default_device {
                format!("{} {}", s.default_prefix, snap.active_device_name)
            } else {
                snap.active_device_name.clone()
            };
            draw_text(
                rt,
                &factories.fmt_small,
                &dev_text,
                DipRect::new(
                    layout.device_pill.x + 8.0,
                    layout.device_pill.y,
                    layout.device_pill.w - 16.0,
                    layout.device_pill.h,
                ),
                if snap.muted {
                    palette.danger
                } else {
                    palette.text_secondary
                },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );

            // 3. Mode segmented control
            fill_round_rect(rt, layout.mode_bar, 7.0, palette.card);
            stroke_round_rect(rt, layout.mode_bar, 7.0, palette.border, 0.75);
            let modes = [
                (
                    LimiterMode::Master,
                    layout.mode_master,
                    FlyoutHit::ModeMaster,
                    s.mode_master,
                ),
                (
                    LimiterMode::PerChannel,
                    layout.mode_channel,
                    FlyoutHit::ModeChannel,
                    s.mode_channel,
                ),
                (
                    LimiterMode::PerApp,
                    layout.mode_app,
                    FlyoutHit::ModeApp,
                    s.mode_app,
                ),
            ];
            for (mode, rect, hit, label) in modes {
                let active = config.mode == mode;
                if active {
                    fill_round_rect(rt, rect, 5.0, palette.accent);
                } else if hover == hit {
                    fill_round_rect(rt, rect, 5.0, palette.card_hover);
                }
                draw_text(
                    rt,
                    &factories.fmt_small,
                    label,
                    rect,
                    if active {
                        palette.white
                    } else {
                        palette.text_secondary
                    },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                );
            }

            // 4. Main card: Left Slider + Right Live Meter
            fill_round_rect(rt, layout.main_card, 10.0, palette.card);
            stroke_round_rect(rt, layout.main_card, 10.0, palette.border, 0.75);

            // Left numeric readout (% and dB)
            let pct_str = format!("{}%", config.threshold_percent);
            draw_text(
                rt,
                &factories.fmt_big_num,
                &pct_str,
                DipRect::new(layout.main_card.x + 10.0, layout.main_card.y + 6.0, 86.0, 26.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );
            let db_str = format!("{:.1} dB", snap.threshold_db);
            draw_text(
                rt,
                &factories.fmt_small,
                &db_str,
                DipRect::new(layout.main_card.x + 10.0, layout.main_card.y + 30.0, 86.0, 15.0),
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );

            // Right header: Gain Reduction badge
            let gr_label = if snap.gain_reduction_db > 0.1 {
                format!("GR -{:.1} dB", snap.gain_reduction_db)
            } else {
                "GR 0.0 dB".to_string()
            };
            let gr_rect = DipRect::new(
                layout.meter_area.x,
                layout.main_card.y + 12.0,
                layout.meter_area.w,
                22.0,
            );
            fill_round_rect(
                rt,
                gr_rect,
                5.0,
                if snap.is_limiting {
                    rgba(0xF59E0B, 0.22)
                } else {
                    palette.meter_bg
                },
            );
            draw_text(
                rt,
                &factories.fmt_small,
                &gr_label,
                gr_rect,
                if snap.is_limiting {
                    palette.warning
                } else {
                    palette.text_secondary
                },
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );

            // Vertical Threshold Slider
            let tr = layout.slider_track;
            fill_round_rect(rt, tr, 3.0, palette.track_bg);

            let frac = (config.threshold_percent as f32 / 100.0).clamp(0.0, 1.0);
            let thumb_y = tr.y + tr.h * (1.0 - frac);
            let fill_rect = DipRect::new(tr.x, thumb_y, tr.w, (tr.y + tr.h - thumb_y).max(0.0));
            let slider_color = if snap.enabled {
                palette.accent
            } else {
                palette.text_secondary
            };
            if fill_rect.h > 0.5 {
                fill_round_rect(rt, fill_rect, 3.0, slider_color);
            }

            // Thumb circle with crisp ring
            let thumb_r = if dragging_slider || hover == FlyoutHit::SliderTrack {
                9.5
            } else {
                8.0
            };
            let thumb_cx = tr.x + tr.w * 0.5;
            if let Ok(b_outer) = make_brush(rt, slider_color) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: thumb_cx,
                            y: thumb_y,
                        },
                        radiusX: thumb_r,
                        radiusY: thumb_r,
                    },
                    &b_outer,
                );
            }
            if let Ok(b_inner) = make_brush(rt, palette.white) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: thumb_cx,
                            y: thumb_y,
                        },
                        radiusX: thumb_r * 0.45,
                        radiusY: thumb_r * 0.45,
                    },
                    &b_inner,
                );
            }

            // Right VU / Peak Meter with Direct2D Linear Gradient
            let mr = layout.meter_area;
            fill_round_rect(rt, mr, 6.0, palette.meter_bg);
            stroke_round_rect(rt, mr, 6.0, palette.border, 0.75);

            let inner_pad = 6.0;
            let bar_top = mr.y + inner_pad;
            let bar_bot = mr.y + mr.h - inner_pad;
            let bar_h = (bar_bot - bar_top).max(1.0);
            let inner_left = mr.x + inner_pad;
            let inner_w = (mr.w - inner_pad * 2.0).max(1.0);

            // Build vertical green -> amber -> red gradient brush
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(0xEF4444, 1.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.30,
                    color: rgba(0xF59E0B, 1.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(0x10B981, 1.0),
                },
            ];
            let grad_brush = rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()
                .and_then(|coll| {
                    rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F {
                                x: inner_left,
                                y: bar_top,
                            },
                            endPoint: D2D_POINT_2F {
                                x: inner_left,
                                y: bar_bot,
                            },
                        },
                        None,
                        &coll,
                    )
                    .ok()
                });

            let bar_count = if config.mode == LimiterMode::PerApp && !snap.sessions.is_empty() {
                snap.sessions.len().min(6)
            } else {
                snap.channel_peaks.len().clamp(1, 8)
            };

            let gap = if bar_count <= 2 { 6.0 } else { 3.0 };
            let bw = ((inner_w - gap * (bar_count as f32 - 1.0)) / bar_count as f32).max(4.0);

            for i in 0..bar_count {
                let bx = inner_left + i as f32 * (bw + gap);
                let (val, hold, dimmed) =
                    if config.mode == LimiterMode::PerApp && !snap.sessions.is_empty() {
                        let s = &snap.sessions[i];
                        (s.peak.clamp(0.0, 1.0), 0.0, s.excluded)
                    } else {
                        let v = snap.channel_peaks.get(i).copied().unwrap_or(0.0);
                        let h = snap.channel_holds.get(i).copied().unwrap_or(0.0);
                        let dim = config.mode == LimiterMode::PerChannel
                            && !config.is_channel_enabled(i);
                        (v, h, dim)
                    };

                // Subtle background slot per bar
                fill_round_rect(
                    rt,
                    DipRect::new(bx, bar_top, bw, bar_h),
                    2.5,
                    rgba(0x94A3B8, if palette.dark { 0.08 } else { 0.16 }),
                );

                // Active peak bar
                let fh = (bar_h * val).clamp(0.0, bar_h);
                if fh > 1.0 {
                    let y0 = bar_bot - fh;
                    if dimmed {
                        fill_round_rect(
                            rt,
                            DipRect::new(bx, y0, bw, fh),
                            2.5,
                            rgba(0x64748B, 0.45),
                        );
                    } else if let Some(ref gb) = grad_brush {
                        rt.FillRectangle(
                            &D2D_RECT_F {
                                left: bx,
                                top: y0,
                                right: bx + bw,
                                bottom: bar_bot,
                            },
                            gb,
                        );
                    }
                }

                // Peak hold cap line
                if hold > 0.02 && !dimmed {
                    let hy = bar_bot - bar_h * hold;
                    draw_line(
                        rt,
                        bx,
                        hy,
                        bx + bw,
                        hy,
                        if palette.dark {
                            rgba(0xF8FAFC, 0.85)
                        } else {
                            rgba(0x0F172A, 0.75)
                        },
                        1.5,
                    );
                }
            }

            // Threshold ceiling line across meter
            let thresh_y = bar_bot - bar_h * frac;
            draw_line(
                rt,
                mr.x + 2.0,
                thresh_y,
                mr.x + mr.w - 2.0,
                thresh_y,
                rgba(0xEF4444, if snap.enabled { 0.95 } else { 0.45 }),
                1.8,
            );

            // 5. Primary Enable / Disable Toggle Button
            let btn_bg = if !snap.enabled {
                if hover == FlyoutHit::EnableBtn {
                    palette.card_hover
                } else {
                    palette.card
                }
            } else if snap.is_limiting {
                palette.warning
            } else if hover == FlyoutHit::EnableBtn {
                palette.accent_hover
            } else {
                palette.accent
            };
            fill_round_rect(rt, layout.enable_btn, 8.0, btn_bg);
            if !snap.enabled {
                stroke_round_rect(rt, layout.enable_btn, 8.0, palette.border, 1.0);
            }

            let btn_text = if !snap.enabled {
                s.enable_idle
            } else if snap.is_limiting {
                s.enable_limiting
            } else {
                s.enable_active
            };
            draw_text(
                rt,
                &factories.fmt_section,
                btn_text,
                layout.enable_btn,
                if snap.enabled {
                    palette.white
                } else {
                    palette.text_primary
                },
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );

            // Footer hint
            let hint = if config.hotkey_enabled {
                s.footer_hint_hotkey
            } else {
                s.footer_hint_no_hotkey
            };
            draw_text(
                rt,
                &factories.fmt_small,
                hint,
                DipRect::new(14.0, 358.0, FLYOUT_WIDTH_DIP - 28.0, 18.0),
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );

            // Small channel/session count badge on bottom-right of meter
            let sub_info = match config.mode {
                LimiterMode::Master => {
                    format_template(s.sub_channels, &[&snap.channel_count.to_string()])
                }
                LimiterMode::PerChannel => {
                    if config.stereo_link {
                        s.stereo_link.to_string()
                    } else {
                        s.per_channel.to_string()
                    }
                }
                LimiterMode::PerApp => {
                    format_template(s.active_apps, &[&snap.sessions.len().to_string()])
                }
            };
            draw_text(
                rt,
                &factories.fmt_small,
                &sub_info,
                DipRect::new(
                    layout.meter_area.x,
                    layout.main_card.y + layout.main_card.h - 14.0,
                    layout.meter_area.w,
                    14.0,
                ),
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );

            if rt.EndDraw(None, None).is_err() {
                self.rt = None;
            }
        }
    }
}
