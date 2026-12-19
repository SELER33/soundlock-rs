#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    ZhCn,
    EnUs,
    RuRu,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Language::ZhCn => "zh",
            Language::EnUs => "en",
            Language::RuRu => "ru",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" | "en_us" => Language::EnUs,
            "ru" | "ru-ru" | "ru_ru" => Language::RuRu,
            _ => Language::ZhCn,
        }
    }

    pub fn native_label(self) -> &'static str {
        match self {
            Language::ZhCn => "中文",
            Language::EnUs => "English",
            Language::RuRu => "Русский",
        }
    }
}

pub struct Strings {
    // Flyout
    pub pin_button: &'static str,
    pub mode_master: &'static str,
    pub mode_channel: &'static str,
    pub mode_app: &'static str,
    pub muted_prefix: &'static str,
    pub default_prefix: &'static str,
    pub no_output_device: &'static str,
    pub enable_idle: &'static str,
    pub enable_limiting: &'static str,
    pub enable_active: &'static str,
    pub footer_hint_hotkey: &'static str,
    pub footer_hint_no_hotkey: &'static str,
    pub sub_channels: &'static str,
    pub stereo_link: &'static str,
    pub per_channel: &'static str,
    pub active_apps: &'static str,

    // Settings window
    pub settings_window_title: &'static str,
    pub settings_banner_title: &'static str,
    pub settings_banner_subtitle: &'static str,
    pub section_output_device: &'static str,
    pub section_limiter_mode: &'static str,
    pub section_acoustic: &'static str,
    pub section_general: &'static str,
    pub default_device_row: &'static str,
    pub default_tag: &'static str,
    pub mode_master_title: &'static str,
    pub mode_master_sub: &'static str,
    pub mode_channel_title: &'static str,
    pub mode_channel_sub: &'static str,
    pub mode_app_title: &'static str,
    pub mode_app_sub: &'static str,
    pub stereo_link_toggle: &'static str,
    pub ch_left: &'static str,
    pub ch_right: &'static str,
    pub ch_center: &'static str,
    pub ch_lfe: &'static str,
    pub ch_n: &'static str,
    pub perapp_header: &'static str,
    pub refresh_btn: &'static str,
    pub perapp_empty: &'static str,
    pub status_limited: &'static str,
    pub status_excluded: &'static str,
    pub avg_window_header: &'static str,
    pub win_0: &'static str,
    pub win_500: &'static str,
    pub win_1500: &'static str,
    pub win_3000: &'static str,
    pub release_header: &'static str,
    pub release_fast: &'static str,
    pub release_std: &'static str,
    pub release_smooth: &'static str,
    pub toggle_autostart: &'static str,
    pub toggle_auto_enable: &'static str,
    pub toggle_always_on_top: &'static str,
    pub toggle_hotkey: &'static str,
    pub theme_label: &'static str,
    pub theme_system: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub language_label: &'static str,

    // Tray menu & tooltips
    pub tray_enable: &'static str,
    pub tray_disable: &'static str,
    pub tray_show_panel: &'static str,
    pub tray_mode_submenu: &'static str,
    pub tray_mode_master: &'static str,
    pub tray_mode_channel: &'static str,
    pub tray_mode_app: &'static str,
    pub tray_device_submenu: &'static str,
    pub tray_device_default: &'static str,
    pub tray_device_default_tag: &'static str,
    pub tray_always_on_top: &'static str,
    pub tray_settings: &'static str,
    pub tray_exit: &'static str,
    pub tooltip_limiting: &'static str,
    pub tooltip_enabled: &'static str,
    pub tooltip_paused: &'static str,
}

static ZH_CN: Strings = Strings {
    pin_button: "常驻桌面",
    mode_master: "主音量",
    mode_channel: "分声道",
    mode_app: "按应用",
    muted_prefix: "[已静音]",
    default_prefix: "默认 ·",
    no_output_device: "无可用输出设备",
    enable_idle: "点击启用音量限制",
    enable_limiting: "正在限幅保护中",
    enable_active: "已启用音量限制",
    footer_hint_hotkey: "Ctrl+Alt+Shift+L 开关 · 滚轮微调",
    footer_hint_no_hotkey: "滚轮微调阈值 · 右键托盘更多选项",
    sub_channels: "{} 声道",
    stereo_link: "立体声联动",
    per_channel: "独立声道",
    active_apps: "{} 个活跃应用",

    settings_window_title: "SoundLock RS - 设置",
    settings_banner_title: "SoundLock RS 高级设置",
    settings_banner_subtitle: "所有修改即时生效并自动保存 · 按 Esc 关闭",
    section_output_device: "输出设备",
    section_limiter_mode: "限幅模式",
    section_acoustic: "声学引擎参数 (自适应 WASAPI 响应式限幅)",
    section_general: "常规与外观",
    default_device_row: "跟随系统默认输出设备 (推荐 · 自动适配蓝牙切换)",
    default_tag: "[当前默认]",
    mode_master_title: "主音量联动",
    mode_master_sub: "全局一致",
    mode_channel_title: "分声道限幅",
    mode_channel_sub: "支持多声道",
    mode_app_title: "按应用独立",
    mode_app_sub: "不拉主音量",
    stereo_link_toggle: "立体声联动 (Stereo Link · 防止左右声像偏移)",
    ch_left: "CH 1 (L)",
    ch_right: "CH 2 (R)",
    ch_center: "CH 3 (C)",
    ch_lfe: "CH 4 (LFE)",
    ch_n: "CH {}",
    perapp_header: "当前活跃音频会话 (点击切换限幅 / 排除)",
    refresh_btn: "刷新",
    perapp_empty: "暂无正在播放声音的应用（播放音频后自动出现）",
    status_limited: "限制中",
    status_excluded: "已排除",
    avg_window_header: "滑动平滑窗口 (减少抽吸感)",
    win_0: "0ms 纯瞬态",
    win_500: "500ms 标准",
    win_1500: "1.5s 柔和",
    win_3000: "3.0s 经典",
    release_header: "音量恢复速度 (Release)",
    release_fast: "快速 (48 dB/s)",
    release_std: "标准 (24 dB/s)",
    release_smooth: "平缓 (12 dB/s)",
    toggle_autostart: "开机自动启动 (安全引用路径)",
    toggle_auto_enable: "启动程序时自动启用音量限制",
    toggle_always_on_top: "常驻桌面 (始终置顶显示主面板)",
    toggle_hotkey: "启用全局快捷键 (Ctrl+Alt+Shift+L 一键开关)",
    theme_label: "界面主题",
    theme_system: "跟随系统",
    theme_dark: "深色",
    theme_light: "浅色",
    language_label: "界面语言",

    tray_enable: "启用音量限制 ({}% / {} dB)",
    tray_disable: "暂停音量限制 (当前 {}% / {} dB)",
    tray_show_panel: "显示主控制面板",
    tray_mode_submenu: "限幅模式",
    tray_mode_master: "主音量联动 (Master)",
    tray_mode_channel: "分声道限幅 (Per-Channel)",
    tray_mode_app: "按应用独立限幅 (Per-App)",
    tray_device_submenu: "输出设备",
    tray_device_default: "跟随系统默认设备",
    tray_device_default_tag: "[默认]",
    tray_always_on_top: "常驻桌面 (置顶)",
    tray_settings: "高级设置...",
    tray_exit: "退出 SoundLock RS",
    tooltip_limiting: "SoundLock RS - 限幅中 (-{} dB) | 上限 {}% ({} dB) [{}]",
    tooltip_enabled: "SoundLock RS - 已启用 ({}% / {} dB) [{}]",
    tooltip_paused: "SoundLock RS - 已暂停 ({}%) [{}]",
};

static EN_US: Strings = Strings {
    pin_button: "Pin Top",
    mode_master: "Master",
    mode_channel: "Channel",
    mode_app: "Per-App",
    muted_prefix: "[Muted]",
    default_prefix: "Default ·",
    no_output_device: "No output devices",
    enable_idle: "Enable Sound Lock",
    enable_limiting: "Limiting Active",
    enable_active: "Sound Lock Enabled",
    footer_hint_hotkey: "Ctrl+Alt+Shift+L toggle · Scroll to adjust",
    footer_hint_no_hotkey: "Scroll to adjust · Right-click tray for more",
    sub_channels: "{} ch",
    stereo_link: "Stereo Link",
    per_channel: "Per-Channel",
    active_apps: "{} active apps",

    settings_window_title: "SoundLock RS - Settings",
    settings_banner_title: "SoundLock RS Settings",
    settings_banner_subtitle: "Changes apply instantly and save automatically · Press Esc to close",
    section_output_device: "Output Device",
    section_limiter_mode: "Limiter Mode",
    section_acoustic: "Acoustic Engine Parameters (Adaptive WASAPI Limiter)",
    section_general: "General & Appearance",
    default_device_row: "Follow system default output device (Recommended)",
    default_tag: "[Default]",
    mode_master_title: "Master Link",
    mode_master_sub: "Global",
    mode_channel_title: "Per-Channel",
    mode_channel_sub: "Multi-channel",
    mode_app_title: "Per-App",
    mode_app_sub: "No master pull",
    stereo_link_toggle: "Stereo Link (prevents left/right image shift)",
    ch_left: "CH 1 (L)",
    ch_right: "CH 2 (R)",
    ch_center: "CH 3 (C)",
    ch_lfe: "CH 4 (LFE)",
    ch_n: "CH {}",
    perapp_header: "Active audio sessions (click to toggle limit / exclude)",
    refresh_btn: "Refresh",
    perapp_empty: "No apps playing audio (appear automatically when playing)",
    status_limited: "Limited",
    status_excluded: "Excluded",
    avg_window_header: "Averaging Window (reduces pumping)",
    win_0: "0ms Instant",
    win_500: "500ms Standard",
    win_1500: "1.5s Smooth",
    win_3000: "3.0s Classic",
    release_header: "Release Speed (Release)",
    release_fast: "Fast (48 dB/s)",
    release_std: "Standard (24 dB/s)",
    release_smooth: "Smooth (12 dB/s)",
    toggle_autostart: "Launch on startup (safely quoted path)",
    toggle_auto_enable: "Auto-enable Sound Lock on startup",
    toggle_always_on_top: "Always on top (pinned panel)",
    toggle_hotkey: "Global hotkey (Ctrl+Alt+Shift+L toggle)",
    theme_label: "Theme",
    theme_system: "System",
    theme_dark: "Dark",
    theme_light: "Light",
    language_label: "Language",

    tray_enable: "Enable Sound Lock ({}% / {} dB)",
    tray_disable: "Pause Sound Lock (now {}% / {} dB)",
    tray_show_panel: "Show Control Panel",
    tray_mode_submenu: "Limiter Mode",
    tray_mode_master: "Master Link (Master)",
    tray_mode_channel: "Per-Channel Limiting (Per-Channel)",
    tray_mode_app: "Per-App Limiting (Per-App)",
    tray_device_submenu: "Output Device",
    tray_device_default: "Follow System Default",
    tray_device_default_tag: "[Default]",
    tray_always_on_top: "Always on Top",
    tray_settings: "Settings...",
    tray_exit: "Exit SoundLock RS",
    tooltip_limiting: "SoundLock RS - Limiting (-{} dB) | Limit {}% ({} dB) [{}]",
    tooltip_enabled: "SoundLock RS - Enabled ({}% / {} dB) [{}]",
    tooltip_paused: "SoundLock RS - Paused ({}%) [{}]",
};

static RU_RU: Strings = Strings {
    pin_button: "Поверх",
    mode_master: "Общая",
    mode_channel: "Каналы",
    mode_app: "Прилож.",
    muted_prefix: "[Без звука]",
    default_prefix: "По умолч. ·",
    no_output_device: "Нет устройств вывода",
    enable_idle: "Включить лимит",
    enable_limiting: "Ограничение...",
    enable_active: "Лимит включён",
    footer_hint_hotkey: "Ctrl+Alt+Shift+L вкл/выкл · Колесо — порог",
    footer_hint_no_hotkey: "Колесо — порог · ПКМ — меню",
    sub_channels: "{} кан.",
    stereo_link: "Стерео-связь",
    per_channel: "По каналам",
    active_apps: "{} активн.",

    settings_window_title: "SoundLock RS - Настройки",
    settings_banner_title: "Настройки SoundLock RS",
    settings_banner_subtitle: "Изменения применяются сразу и сохраняются · Esc — закрыть",
    section_output_device: "Устройство вывода",
    section_limiter_mode: "Режим ограничения",
    section_acoustic: "Параметры акустики (адаптивный WASAPI-лимитер)",
    section_general: "Общее и внешний вид",
    default_device_row: "Системное устройство по умолчанию (Рекомендуется)",
    default_tag: "[По умолч.]",
    mode_master_title: "Общая громкость",
    mode_master_sub: "Глобально",
    mode_channel_title: "По каналам",
    mode_channel_sub: "Многоканально",
    mode_app_title: "По приложениям",
    mode_app_sub: "Без общей громкости",
    stereo_link_toggle: "Стереосвязь (Stereo Link · без сдвига панорамы)",
    ch_left: "CH 1 (L)",
    ch_right: "CH 2 (R)",
    ch_center: "CH 3 (C)",
    ch_lfe: "CH 4 (LFE)",
    ch_n: "CH {}",
    perapp_header: "Активные аудиосессии (клик — лимит / исключить)",
    refresh_btn: "Обнов.",
    perapp_empty: "Нет приложений со звуком (появятся при воспроизведении)",
    status_limited: "Лимит",
    status_excluded: "Искл.",
    avg_window_header: "Сглаживающее окно (меньше «качания»)",
    win_0: "0мс Мгнов.",
    win_500: "500мс Станд.",
    win_1500: "1.5с Мягко",
    win_3000: "3.0с Класс.",
    release_header: "Скорость восстановления (Release)",
    release_fast: "Быстро (48 dB/s)",
    release_std: "Стандарт (24 dB/s)",
    release_smooth: "Плавно (12 dB/s)",
    toggle_autostart: "Запуск при старте (безопасный путь)",
    toggle_auto_enable: "Автовключение лимита при запуске",
    toggle_always_on_top: "Поверх всех окон (закреплённая панель)",
    toggle_hotkey: "Глобальная клавиша (Ctrl+Alt+Shift+L)",
    theme_label: "Тема",
    theme_system: "Система",
    theme_dark: "Тёмная",
    theme_light: "Светлая",
    language_label: "Язык",

    tray_enable: "Включить ограничение ({}% / {} dB)",
    tray_disable: "Пауза ограничения (сейчас {}% / {} dB)",
    tray_show_panel: "Показать панель",
    tray_mode_submenu: "Режим ограничения",
    tray_mode_master: "Общая громкость (Master)",
    tray_mode_channel: "По каналам (Per-Channel)",
    tray_mode_app: "По приложениям (Per-App)",
    tray_device_submenu: "Устройство вывода",
    tray_device_default: "Системное устройство по умолчанию",
    tray_device_default_tag: "[По умолч.]",
    tray_always_on_top: "Поверх всех окон",
    tray_settings: "Настройки...",
    tray_exit: "Выход SoundLock RS",
    tooltip_limiting: "SoundLock RS - Ограничение (-{} dB) | Порог {}% ({} dB) [{}]",
    tooltip_enabled: "SoundLock RS - Включено ({}% / {} dB) [{}]",
    tooltip_paused: "SoundLock RS - Пауза ({}%) [{}]",
};

pub fn strings(lang: Language) -> &'static Strings {
    match lang {
        Language::ZhCn => &ZH_CN,
        Language::EnUs => &EN_US,
        Language::RuRu => &RU_RU,
    }
}

/// Fills sequential `{}` placeholders in a runtime localization template.
pub fn format_template(template: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = template;
    for arg in args {
        if let Some(pos) = rest.find("{}") {
            out.push_str(&rest[..pos]);
            out.push_str(arg);
            rest = &rest[pos + 2..];
        } else {
            break;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_roundtrip() {
        for lang in [Language::ZhCn, Language::EnUs, Language::RuRu] {
            assert_eq!(Language::from_str(lang.as_str()), lang);
        }
        assert_eq!(Language::from_str("unknown"), Language::ZhCn);
        assert_eq!(Language::from_str(""), Language::ZhCn);
        assert_eq!(Language::from_str("EN"), Language::EnUs);
        assert_eq!(Language::from_str("RU"), Language::RuRu);
    }

    fn assert_all_non_empty(s: &Strings, lang: Language) {
        let items = [
            s.pin_button,
            s.mode_master,
            s.mode_channel,
            s.mode_app,
            s.muted_prefix,
            s.default_prefix,
            s.no_output_device,
            s.enable_idle,
            s.enable_limiting,
            s.enable_active,
            s.footer_hint_hotkey,
            s.footer_hint_no_hotkey,
            s.sub_channels,
            s.stereo_link,
            s.per_channel,
            s.active_apps,
            s.settings_window_title,
            s.settings_banner_title,
            s.settings_banner_subtitle,
            s.section_output_device,
            s.section_limiter_mode,
            s.section_acoustic,
            s.section_general,
            s.default_device_row,
            s.default_tag,
            s.mode_master_title,
            s.mode_master_sub,
            s.mode_channel_title,
            s.mode_channel_sub,
            s.mode_app_title,
            s.mode_app_sub,
            s.stereo_link_toggle,
            s.ch_left,
            s.ch_right,
            s.ch_center,
            s.ch_lfe,
            s.ch_n,
            s.perapp_header,
            s.refresh_btn,
            s.perapp_empty,
            s.status_limited,
            s.status_excluded,
            s.avg_window_header,
            s.win_0,
            s.win_500,
            s.win_1500,
            s.win_3000,
            s.release_header,
            s.release_fast,
            s.release_std,
            s.release_smooth,
            s.toggle_autostart,
            s.toggle_auto_enable,
            s.toggle_always_on_top,
            s.toggle_hotkey,
            s.theme_label,
            s.theme_system,
            s.theme_dark,
            s.theme_light,
            s.language_label,
            s.tray_enable,
            s.tray_disable,
            s.tray_show_panel,
            s.tray_mode_submenu,
            s.tray_mode_master,
            s.tray_mode_channel,
            s.tray_mode_app,
            s.tray_device_submenu,
            s.tray_device_default,
            s.tray_device_default_tag,
            s.tray_always_on_top,
            s.tray_settings,
            s.tray_exit,
            s.tooltip_limiting,
            s.tooltip_enabled,
            s.tooltip_paused,
        ];
        assert!(!items.is_empty(), "empty table for {:?}", lang);
        for text in items {
            assert!(!text.trim().is_empty(), "empty string for {:?}", lang);
        }
    }

    #[test]
    fn all_languages_have_non_empty_strings() {
        for lang in [Language::ZhCn, Language::EnUs, Language::RuRu] {
            let s = strings(lang);
            assert_all_non_empty(s, lang);
            assert!(!lang.native_label().is_empty());
        }
    }
}
