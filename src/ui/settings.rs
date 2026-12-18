use crate::audio::AudioSnapshot;
use crate::config::{is_autostart_enabled, AppConfig, LimiterMode, ThemeMode};
use crate::i18n::{format_template, strings, Language};
use crate::ui::{
    apply_dwm_window_style, draw_text, fill_round_rect, make_brush, rgba, stroke_round_rect,
    D2DFactories, DipRect, ThemePalette,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    ID2D1HwndRenderTarget, D2D1_ELLIPSE, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

pub const SETTINGS_WIDTH_DIP: f32 = 490.0;
pub const SETTINGS_HEIGHT_DIP: f32 = 620.0;

#[derive(Debug, Clone, PartialEq)]
pub enum SettingsAction {
    SelectDevice(Option<String>),
    SetMode(LimiterMode),
    ToggleChannel(usize),
    ToggleStereoLink,
    ToggleAppExcluded(String),
    RefreshSessions,
    SetWindowMs(u32),
    SetReleaseSpeed(f32),
    ToggleAutostart,
    ToggleAutoEnable,
    ToggleAlwaysOnTop,
    ToggleHotkey,
    SetTheme(ThemeMode),
    SetLanguage(Language),
}

struct HitItem {
    rect: DipRect,
    action: SettingsAction,
}

pub struct SettingsRenderer {
    rt: Option<ID2D1HwndRenderTarget>,
    hit_items: Vec<HitItem>,
    pub scroll_y: f32,
    pub max_scroll: f32,
    pub hover_idx: Option<usize>,
    last_dark: Option<bool>,
    pub autostart_cached: bool,
}

impl SettingsRenderer {
    pub fn new() -> Self {
        Self {
            rt: None,
            hit_items: Vec::new(),
            scroll_y: 0.0,
            max_scroll: 0.0,
            hover_idx: None,
            last_dark: None,
            autostart_cached: is_autostart_enabled(),
        }
    }

    pub fn refresh_autostart_cache(&mut self) {
        self.autostart_cached = is_autostart_enabled();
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

    pub fn scroll_by(&mut self, delta_dip: f32) {
        self.scroll_y = (self.scroll_y + delta_dip).clamp(0.0, self.max_scroll);
    }

    pub fn update_hover(&mut self, x: f32, y: f32) -> bool {
        let new_idx = self.hit_items.iter().position(|it| it.rect.contains(x, y));
        let changed = new_idx != self.hover_idx;
        self.hover_idx = new_idx;
        changed
    }

    pub fn hit_action(&self, x: f32, y: f32) -> Option<SettingsAction> {
        self.hit_items
            .iter()
            .find(|it| it.rect.contains(x, y))
            .map(|it| it.action.clone())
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

        let (view_w, view_h) = unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            (
                ((rc.right - rc.left) as f32 * 96.0 / dpi).max(300.0),
                ((rc.bottom - rc.top) as f32 * 96.0 / dpi).max(300.0),
            )
        };

        let scroll_y = self.scroll_y;
        let hover_idx = self.hover_idx;
        let autostart = self.autostart_cached;

        let Ok(rt) = self.ensure_target(hwnd, factories) else {
            return;
        };

        let mut hits: Vec<HitItem> = Vec::with_capacity(48);

        let pad = 18.0;
        let content_w = view_w - pad * 2.0 - 6.0; // leave room for scrollbar
        let mut y = 16.0 - scroll_y;

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&palette.bg));

            let is_hovered = |idx: usize| hover_idx == Some(idx);

            // Title Banner
            draw_text(
                rt,
                &factories.fmt_title,
                s.settings_banner_title,
                DipRect::new(pad, y, content_w, 24.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            draw_text(
                rt,
                &factories.fmt_small,
                s.settings_banner_subtitle,
                DipRect::new(pad, y + 22.0, content_w, 16.0),
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            y += 48.0;

            // === SECTION 1: Output Device ===
            draw_text(
                rt,
                &factories.fmt_section,
                s.section_output_device,
                DipRect::new(pad, y, content_w, 20.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            y += 24.0;

            let dev_rows = 1 + snap.devices.len();
            let dev_card_h = 8.0 + dev_rows as f32 * 34.0 + 4.0;
            fill_round_rect(rt, DipRect::new(pad, y, content_w, dev_card_h), 10.0, palette.card);
            stroke_round_rect(
                rt,
                DipRect::new(pad, y, content_w, dev_card_h),
                10.0,
                palette.border,
                0.75,
            );

            let mut row_y = y + 6.0;
            // Default device row
            {
                let idx = hits.len();
                let r = DipRect::new(pad + 6.0, row_y, content_w - 12.0, 30.0);
                let selected = config.device_id.is_none();
                draw_radio_row(
                    rt,
                    factories,
                    &palette,
                    r,
                    s.default_device_row,
                    selected,
                    is_hovered(idx),
                );
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SelectDevice(None),
                });
                row_y += 34.0;
            }
            for dev in &snap.devices {
                let idx = hits.len();
                let r = DipRect::new(pad + 6.0, row_y, content_w - 12.0, 30.0);
                let selected = config.device_id.as_deref() == Some(dev.id.as_str());
                let label = if dev.is_default {
                    format!("{}  {}", dev.name, s.default_tag)
                } else {
                    dev.name.clone()
                };
                draw_radio_row(rt, factories, &palette, r, &label, selected, is_hovered(idx));
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SelectDevice(Some(dev.id.clone())),
                });
                row_y += 34.0;
            }
            y += dev_card_h + 16.0;

            // === SECTION 2: Limiter Mode & Channels / Per-App ===
            draw_text(
                rt,
                &factories.fmt_section,
                s.section_limiter_mode,
                DipRect::new(pad, y, content_w, 20.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            y += 24.0;

            let pill_w = (content_w - 12.0) / 3.0;
            let modes = [
                (
                    LimiterMode::Master,
                    s.mode_master_title,
                    s.mode_master_sub,
                ),
                (
                    LimiterMode::PerChannel,
                    s.mode_channel_title,
                    s.mode_channel_sub,
                ),
                (LimiterMode::PerApp, s.mode_app_title, s.mode_app_sub),
            ];
            for (i, (m, title, sub)) in modes.into_iter().enumerate() {
                let idx = hits.len();
                let r = DipRect::new(pad + i as f32 * (pill_w + 6.0), y, pill_w, 48.0);
                let active = config.mode == m;
                fill_round_rect(
                    rt,
                    r,
                    8.0,
                    if active {
                        palette.accent_soft
                    } else if is_hovered(idx) {
                        palette.card_hover
                    } else {
                        palette.card
                    },
                );
                stroke_round_rect(
                    rt,
                    r,
                    8.0,
                    if active { palette.accent } else { palette.border },
                    if active { 1.5 } else { 0.75 },
                );
                draw_text(
                    rt,
                    &factories.fmt_body,
                    title,
                    DipRect::new(r.x, r.y + 6.0, r.w, 18.0),
                    if active {
                        palette.accent
                    } else {
                        palette.text_primary
                    },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                );
                draw_text(
                    rt,
                    &factories.fmt_small,
                    sub,
                    DipRect::new(r.x, r.y + 25.0, r.w, 16.0),
                    palette.text_secondary,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                );
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SetMode(m),
                });
            }
            y += 58.0;

            // Mode-specific detail card
            match config.mode {
                LimiterMode::PerChannel => {
                    let ch_count = snap.channel_count.max(1);
                    let cols = 4usize;
                    let rows = (ch_count + cols - 1) / cols;
                    let card_h = 46.0 + rows as f32 * 34.0 + 10.0;
                    fill_round_rect(rt, DipRect::new(pad, y, content_w, card_h), 10.0, palette.card);
                    stroke_round_rect(
                        rt,
                        DipRect::new(pad, y, content_w, card_h),
                        10.0,
                        palette.border,
                        0.75,
                    );

                    // Stereo Link toggle
                    let idx = hits.len();
                    let link_r = DipRect::new(pad + 10.0, y + 8.0, content_w - 20.0, 30.0);
                    draw_toggle_row(
                        rt,
                        factories,
                        &palette,
                        link_r,
                        s.stereo_link_toggle,
                        config.stereo_link,
                        is_hovered(idx),
                    );
                    hits.push(HitItem {
                        rect: link_r,
                        action: SettingsAction::ToggleStereoLink,
                    });

                    // Dynamic Channel Chips
                    let chip_w = (content_w - 20.0 - (cols as f32 - 1.0) * 6.0) / cols as f32;
                    for ch in 0..ch_count {
                        let idx = hits.len();
                        let r_idx = ch / cols;
                        let c_idx = ch % cols;
                        let cr = DipRect::new(
                            pad + 10.0 + c_idx as f32 * (chip_w + 6.0),
                            y + 46.0 + r_idx as f32 * 34.0,
                            chip_w,
                            28.0,
                        );
                        let on = config.is_channel_enabled(ch);
                        let ch_name = match ch {
                            0 => s.ch_left.to_string(),
                            1 => s.ch_right.to_string(),
                            2 => s.ch_center.to_string(),
                            3 => s.ch_lfe.to_string(),
                            n => format_template(s.ch_n, &[&(n + 1).to_string()]),
                        };
                        fill_round_rect(
                            rt,
                            cr,
                            6.0,
                            if on {
                                palette.accent_soft
                            } else if is_hovered(idx) {
                                palette.card_hover
                            } else {
                                palette.bg
                            },
                        );
                        stroke_round_rect(
                            rt,
                            cr,
                            6.0,
                            if on { palette.accent } else { palette.border },
                            1.0,
                        );
                        draw_text(
                            rt,
                            &factories.fmt_small,
                            &ch_name,
                            cr,
                            if on {
                                palette.accent
                            } else {
                                palette.text_secondary
                            },
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        );
                        hits.push(HitItem {
                            rect: cr,
                            action: SettingsAction::ToggleChannel(ch),
                        });
                    }
                    y += card_h + 16.0;
                }
                LimiterMode::PerApp => {
                    let row_cnt = snap.sessions.len().max(1);
                    let card_h = 38.0 + row_cnt as f32 * 34.0 + 8.0;
                    fill_round_rect(rt, DipRect::new(pad, y, content_w, card_h), 10.0, palette.card);
                    stroke_round_rect(
                        rt,
                        DipRect::new(pad, y, content_w, card_h),
                        10.0,
                        palette.border,
                        0.75,
                    );

                    draw_text(
                        rt,
                        &factories.fmt_small,
                        s.perapp_header,
                        DipRect::new(pad + 12.0, y + 8.0, content_w - 86.0, 22.0),
                        palette.text_secondary,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );

                    // Refresh button
                    let ref_idx = hits.len();
                    let ref_r = DipRect::new(pad + content_w - 66.0, y + 7.0, 56.0, 24.0);
                    fill_round_rect(
                        rt,
                        ref_r,
                        5.0,
                        if is_hovered(ref_idx) {
                            palette.card_hover
                        } else {
                            palette.bg
                        },
                    );
                    stroke_round_rect(rt, ref_r, 5.0, palette.border, 0.75);
                    draw_text(
                        rt,
                        &factories.fmt_small,
                        s.refresh_btn,
                        ref_r,
                        palette.text_primary,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    );
                    hits.push(HitItem {
                        rect: ref_r,
                        action: SettingsAction::RefreshSessions,
                    });

                    if snap.sessions.is_empty() {
                        draw_text(
                            rt,
                            &factories.fmt_small,
                            s.perapp_empty,
                            DipRect::new(pad + 12.0, y + 38.0, content_w - 24.0, 28.0),
                            palette.text_secondary,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        );
                    } else {
                        let mut sy = y + 38.0;
                        for sess in &snap.sessions {
                            let idx = hits.len();
                            let sr = DipRect::new(pad + 8.0, sy, content_w - 16.0, 30.0);
                            if is_hovered(idx) {
                                fill_round_rect(rt, sr, 6.0, palette.card_hover);
                            }
                            // App name
                            draw_text(
                                rt,
                                &factories.fmt_body,
                                &sess.name,
                                DipRect::new(sr.x + 8.0, sr.y, 175.0, sr.h),
                                if sess.excluded {
                                    palette.text_secondary
                                } else {
                                    palette.text_primary
                                },
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                            );
                            // Mini live peak bar
                            let mbar = DipRect::new(sr.x + 190.0, sr.y + 11.0, 110.0, 8.0);
                            fill_round_rect(rt, mbar, 4.0, palette.meter_bg);
                            let pw = (mbar.w * sess.peak.clamp(0.0, 1.0)).max(0.0);
                            if pw > 1.0 {
                                fill_round_rect(
                                    rt,
                                    DipRect::new(mbar.x, mbar.y, pw, mbar.h),
                                    4.0,
                                    if sess.gr_db > 0.3 {
                                        palette.warning
                                    } else {
                                        palette.accent
                                    },
                                );
                            }
                            // Status badge
                            let badge = DipRect::new(sr.x + sr.w - 74.0, sr.y + 4.0, 68.0, 22.0);
                            fill_round_rect(
                                rt,
                                badge,
                                5.0,
                                if sess.excluded {
                                    palette.bg
                                } else {
                                    palette.accent_soft
                                },
                            );
                            draw_text(
                                rt,
                                &factories.fmt_small,
                                if sess.excluded {
                                    s.status_excluded
                                } else {
                                    s.status_limited
                                },
                                badge,
                                if sess.excluded {
                                    palette.text_secondary
                                } else {
                                    palette.accent
                                },
                                DWRITE_TEXT_ALIGNMENT_CENTER,
                            );
                            hits.push(HitItem {
                                rect: sr,
                                action: SettingsAction::ToggleAppExcluded(sess.name.clone()),
                            });
                            sy += 34.0;
                        }
                    }
                    y += card_h + 16.0;
                }
                LimiterMode::Master => {}
            }

            // === SECTION 3: Acoustic Engine Parameters ===
            draw_text(
                rt,
                &factories.fmt_section,
                s.section_acoustic,
                DipRect::new(pad, y, content_w, 20.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            y += 24.0;

            let ac_h = 112.0;
            fill_round_rect(rt, DipRect::new(pad, y, content_w, ac_h), 10.0, palette.card);
            stroke_round_rect(
                rt,
                DipRect::new(pad, y, content_w, ac_h),
                10.0,
                palette.border,
                0.75,
            );

            // Averaging window
            draw_text(
                rt,
                &factories.fmt_small,
                s.avg_window_header,
                DipRect::new(pad + 12.0, y + 8.0, content_w - 24.0, 18.0),
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let win_opts = [
                (0u32, s.win_0),
                (500, s.win_500),
                (1500, s.win_1500),
                (3000, s.win_3000),
            ];
            let w_chip = (content_w - 24.0 - 18.0) / 4.0;
            for (i, (ms, lbl)) in win_opts.into_iter().enumerate() {
                let idx = hits.len();
                let r = DipRect::new(
                    pad + 12.0 + i as f32 * (w_chip + 6.0),
                    y + 28.0,
                    w_chip,
                    24.0,
                );
                let active = config.window_ms == ms;
                draw_chip(rt, factories, &palette, r, lbl, active, is_hovered(idx));
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SetWindowMs(ms),
                });
            }

            // Release speed
            draw_text(
                rt,
                &factories.fmt_small,
                s.release_header,
                DipRect::new(pad + 12.0, y + 60.0, content_w - 24.0, 18.0),
                palette.text_secondary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let rel_opts = [
                (48.0f32, s.release_fast),
                (24.0, s.release_std),
                (12.0, s.release_smooth),
            ];
            let r_chip = (content_w - 24.0 - 12.0) / 3.0;
            for (i, (spd, lbl)) in rel_opts.into_iter().enumerate() {
                let idx = hits.len();
                let r = DipRect::new(
                    pad + 12.0 + i as f32 * (r_chip + 6.0),
                    y + 80.0,
                    r_chip,
                    24.0,
                );
                let active = (config.release_db_per_sec - spd).abs() < 2.0;
                draw_chip(rt, factories, &palette, r, lbl, active, is_hovered(idx));
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SetReleaseSpeed(spd),
                });
            }
            y += ac_h + 16.0;

            // === SECTION 4: General & Appearance ===
            draw_text(
                rt,
                &factories.fmt_section,
                s.section_general,
                DipRect::new(pad, y, content_w, 20.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            y += 24.0;

            let gen_h = 232.0;
            fill_round_rect(rt, DipRect::new(pad, y, content_w, gen_h), 10.0, palette.card);
            stroke_round_rect(
                rt,
                DipRect::new(pad, y, content_w, gen_h),
                10.0,
                palette.border,
                0.75,
            );

            let toggles = [
                (
                    s.toggle_autostart,
                    autostart,
                    SettingsAction::ToggleAutostart,
                ),
                (
                    s.toggle_auto_enable,
                    config.auto_enable,
                    SettingsAction::ToggleAutoEnable,
                ),
                (
                    s.toggle_always_on_top,
                    config.always_on_top,
                    SettingsAction::ToggleAlwaysOnTop,
                ),
                (
                    s.toggle_hotkey,
                    config.hotkey_enabled,
                    SettingsAction::ToggleHotkey,
                ),
            ];

            let mut ty = y + 8.0;
            for (label, val, act) in toggles {
                let idx = hits.len();
                let r = DipRect::new(pad + 10.0, ty, content_w - 20.0, 32.0);
                draw_toggle_row(rt, factories, &palette, r, label, val, is_hovered(idx));
                hits.push(HitItem {
                    rect: r,
                    action: act,
                });
                ty += 36.0;
            }

            // Theme selector row
            draw_text(
                rt,
                &factories.fmt_body,
                s.theme_label,
                DipRect::new(pad + 18.0, ty + 4.0, 100.0, 26.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let themes = [ThemeMode::System, ThemeMode::Dark, ThemeMode::Light];
            let th_w = 78.0;
            let th_start_x = pad + content_w - 10.0 - (th_w * 3.0 + 12.0);
            for (i, tm) in themes.into_iter().enumerate() {
                let idx = hits.len();
                let r = DipRect::new(th_start_x + i as f32 * (th_w + 6.0), ty + 5.0, th_w, 24.0);
                let theme_label = match tm {
                    ThemeMode::System => s.theme_system,
                    ThemeMode::Dark => s.theme_dark,
                    ThemeMode::Light => s.theme_light,
                };
                draw_chip(
                    rt,
                    factories,
                    &palette,
                    r,
                    theme_label,
                    config.theme == tm,
                    is_hovered(idx),
                );
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SetTheme(tm),
                });
            }

            // Language selector row
            ty += 38.0;
            draw_text(
                rt,
                &factories.fmt_body,
                s.language_label,
                DipRect::new(pad + 18.0, ty + 4.0, 100.0, 26.0),
                palette.text_primary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let langs = [Language::ZhCn, Language::EnUs, Language::RuRu];
            for (i, lang) in langs.into_iter().enumerate() {
                let idx = hits.len();
                let r = DipRect::new(th_start_x + i as f32 * (th_w + 6.0), ty + 5.0, th_w, 24.0);
                draw_chip(
                    rt,
                    factories,
                    &palette,
                    r,
                    lang.native_label(),
                    config.language == lang,
                    is_hovered(idx),
                );
                hits.push(HitItem {
                    rect: r,
                    action: SettingsAction::SetLanguage(lang),
                });
            }
            y += gen_h + 18.0;

            let total_content_h = y + scroll_y;
            let max_scroll = (total_content_h - view_h).max(0.0);

            // Subtle vertical scrollbar when content overflows
            if max_scroll > 1.0 {
                let bar_track_h = view_h - 16.0;
                let thumb_h = ((view_h / total_content_h) * bar_track_h).clamp(28.0, bar_track_h);
                let thumb_y = 8.0 + (scroll_y / max_scroll) * (bar_track_h - thumb_h);
                fill_round_rect(
                    rt,
                    DipRect::new(view_w - 8.0, thumb_y, 4.0, thumb_h),
                    2.0,
                    rgba(0x94A3B8, 0.45),
                );
            }

            let res = rt.EndDraw(None, None);
            self.max_scroll = max_scroll;
            if self.scroll_y > max_scroll {
                self.scroll_y = max_scroll;
            }
            self.hit_items = hits;
            if res.is_err() {
                self.rt = None;
            }
        }
    }
}

fn draw_radio_row(
    rt: &ID2D1HwndRenderTarget,
    factories: &D2DFactories,
    palette: &ThemePalette,
    r: DipRect,
    label: &str,
    selected: bool,
    hovered: bool,
) {
    if selected {
        fill_round_rect(rt, r, 6.0, palette.accent_soft);
    } else if hovered {
        fill_round_rect(rt, r, 6.0, palette.card_hover);
    }
    let cx = r.x + 14.0;
    let cy = r.y + r.h * 0.5;
    unsafe {
        if let Ok(b) = make_brush(
            rt,
            if selected {
                palette.accent
            } else {
                palette.text_secondary
            },
        ) {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 6.5,
                    radiusY: 6.5,
                },
                &b,
                1.5,
                None,
            );
            if selected {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 3.5,
                        radiusY: 3.5,
                    },
                    &b,
                );
            }
        }
    }
    draw_text(
        rt,
        &factories.fmt_body,
        label,
        DipRect::new(r.x + 28.0, r.y, r.w - 36.0, r.h),
        if selected {
            palette.accent
        } else {
            palette.text_primary
        },
        DWRITE_TEXT_ALIGNMENT_LEADING,
    );
}

fn draw_toggle_row(
    rt: &ID2D1HwndRenderTarget,
    factories: &D2DFactories,
    palette: &ThemePalette,
    r: DipRect,
    label: &str,
    checked: bool,
    hovered: bool,
) {
    if hovered {
        fill_round_rect(rt, r, 6.0, palette.card_hover);
    }
    draw_text(
        rt,
        &factories.fmt_body,
        label,
        DipRect::new(r.x + 8.0, r.y, r.w - 60.0, r.h),
        palette.text_primary,
        DWRITE_TEXT_ALIGNMENT_LEADING,
    );

    // Modern pill switch
    let sw = DipRect::new(r.x + r.w - 44.0, r.y + (r.h - 20.0) * 0.5, 38.0, 20.0);
    fill_round_rect(
        rt,
        sw,
        10.0,
        if checked {
            palette.accent
        } else {
            palette.track_bg
        },
    );
    let knob_x = if checked {
        sw.x + sw.w - 10.0
    } else {
        sw.x + 10.0
    };
    let knob_y = sw.y + sw.h * 0.5;
    unsafe {
        if let Ok(b) = make_brush(rt, palette.white) {
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: knob_x,
                        y: knob_y,
                    },
                    radiusX: 7.0,
                    radiusY: 7.0,
                },
                &b,
            );
        }
    }
}

fn draw_chip(
    rt: &ID2D1HwndRenderTarget,
    factories: &D2DFactories,
    palette: &ThemePalette,
    r: DipRect,
    label: &str,
    active: bool,
    hovered: bool,
) {
    fill_round_rect(
        rt,
        r,
        5.0,
        if active {
            palette.accent
        } else if hovered {
            palette.card_hover
        } else {
            palette.bg
        },
    );
    if !active {
        stroke_round_rect(rt, r, 5.0, palette.border, 0.75);
    }
    draw_text(
        rt,
        &factories.fmt_small,
        label,
        r,
        if active {
            palette.white
        } else {
            palette.text_primary
        },
        DWRITE_TEXT_ALIGNMENT_CENTER,
    );
}
