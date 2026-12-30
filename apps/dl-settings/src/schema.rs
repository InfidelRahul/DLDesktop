// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical typed settings schema, validation, v1..v6 migration, atomic
//! persistence (`~/.config/dl/appearance.toml`), and search/category catalog
//! for `dl-settings`.
//!
//! Ownership boundaries:
//! - Existing `dl-session` IPC v4 fields (`theme`, `accent`, `ui_style`,
//!   `blur_enabled`, `glass_blur_pct`, `glass_opacity_pct`, `dock_position`,
//!   `wallpaper_id`, `resolution_preset`, `scale_override`, `reduced_motion`,
//!   `high_contrast`, `dock_auto_hide`) sync live to `dl-compositor`/`dl-shell`.
//! - Additive fields are validated and persisted in the same single config file
//!   (backward-compatible with `dl-session`), honestly tagged with `SyncScope`.

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use dl_core::{DisplayPreset, DisplayScaleOverride, DockPosition, UiStyle};
use dl_kit::sdk::icons::IconName;
use dl_kit::sdk::services::ServiceCapabilities;
use dl_kit::sdk::{AccentColor, ThemeMode, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT};

pub const CONFIG_VERSION: u32 = 6;
pub const OPACITY_MIN: u8 = 0;
pub const OPACITY_MAX: u8 = 100;
pub const TEXT_SIZE_MIN: u8 = 11;
pub const TEXT_SIZE_MAX: u8 = 18;
pub const DOCK_SIZE_MIN: u8 = 36;
pub const DOCK_SIZE_MAX: u8 = 72;
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncScope {
    LiveCompositor,
    SystemService,
    PersistedLocal,
    Unavailable,
}

impl SyncScope {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::LiveCompositor => "Live synced to DLDesktop",
            Self::SystemService => "System service integration",
            Self::PersistedLocal => "Saved to appearance.toml (shell binding pending)",
            Self::Unavailable => "Unavailable on this host",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThemePref {
    Light,
    #[default]
    Dark,
    Auto,
}

impl ThemePref {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Auto => "auto",
        }
    }

    pub fn from_name(val: &str) -> Self {
        if val.eq_ignore_ascii_case("light") {
            Self::Light
        } else if val.eq_ignore_ascii_case("auto") {
            Self::Auto
        } else {
            Self::Dark
        }
    }

    #[allow(dead_code)]
    pub fn resolved_mode(self) -> ThemeMode {
        #[repr(C)]
        struct Tm {
            tm_sec: i32,
            tm_min: i32,
            tm_hour: i32,
            tm_mday: i32,
            tm_mon: i32,
            tm_year: i32,
            tm_wday: i32,
            tm_yday: i32,
            tm_isdst: i32,
            tm_gmtoff: isize,
            tm_zone: *const core::ffi::c_char,
        }
        extern "C" {
            fn time(tloc: *mut i64) -> i64;
            fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
        }
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::Auto => unsafe {
                let now = time(core::ptr::null_mut());
                let mut tm = core::mem::zeroed::<Tm>();
                if !localtime_r(&now, &mut tm).is_null() {
                    return if (6..19).contains(&tm.tm_hour) {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    };
                }
                ThemeMode::Dark
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FontFamilyPref {
    #[default]
    Inter,
    JetBrainsMono,
    SystemSans,
}

impl FontFamilyPref {
    pub const ALL: [Self; 3] = [Self::Inter, Self::JetBrainsMono, Self::SystemSans];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::JetBrainsMono => "JetBrains Mono",
            Self::SystemSans => "System Sans",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inter => "inter",
            Self::JetBrainsMono => "jetbrains-mono",
            Self::SystemSans => "system-sans",
        }
    }

    pub fn from_name(val: &str) -> Self {
        match val.trim().to_ascii_lowercase().as_str() {
            "jetbrains-mono" | "jetbrains mono" => Self::JetBrainsMono,
            "system-sans" | "system sans" => Self::SystemSans,
            _ => Self::Inter,
        }
    }

    pub fn from_idx(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or_default()
    }

    pub const fn idx(self) -> usize {
        match self {
            Self::Inter => 0,
            Self::JetBrainsMono => 1,
            Self::SystemSans => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UiDensityPref {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl UiDensityPref {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
            Self::Spacious => "spacious",
        }
    }

    pub fn from_name(val: &str) -> Self {
        match val.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "spacious" => Self::Spacious,
            _ => Self::Comfortable,
        }
    }

    pub const fn idx(self) -> usize {
        match self {
            Self::Compact => 0,
            Self::Comfortable => 1,
            Self::Spacious => 2,
        }
    }

    pub const fn from_idx(i: usize) -> Self {
        match i {
            0 => Self::Compact,
            2 => Self::Spacious,
            _ => Self::Comfortable,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TitlebarSide {
    #[default]
    Left,
    Right,
}

impl TitlebarSide {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_name(val: &str) -> Self {
        if val.eq_ignore_ascii_case("right") {
            Self::Right
        } else {
            Self::Left
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OrientationPref {
    #[default]
    Auto,
    Landscape,
    Portrait,
}

impl OrientationPref {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Landscape => "landscape",
            Self::Portrait => "portrait",
        }
    }

    pub fn from_name(val: &str) -> Self {
        match val.trim().to_ascii_lowercase().as_str() {
            "landscape" => Self::Landscape,
            "portrait" => Self::Portrait,
            _ => Self::Auto,
        }
    }

    pub const fn idx(self) -> usize {
        match self {
            Self::Auto => 0,
            Self::Landscape => 1,
            Self::Portrait => 2,
        }
    }

    pub const fn from_idx(i: usize) -> Self {
        match i {
            1 => Self::Landscape,
            2 => Self::Portrait,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Appearance,
    Desktop,
    Dock,
    TopBar,
    Windows,
    Display,
    Input,
    Gestures,
    Notifications,
    Sound,
    Network,
    Power,
    Applications,
    UsersSecurity,
    Accessibility,
    System,
}

impl SettingsCategory {
    pub const ALL: [Self; 16] = [
        Self::Appearance,
        Self::Desktop,
        Self::Dock,
        Self::TopBar,
        Self::Windows,
        Self::Display,
        Self::Input,
        Self::Gestures,
        Self::Notifications,
        Self::Sound,
        Self::Network,
        Self::Power,
        Self::Applications,
        Self::UsersSecurity,
        Self::Accessibility,
        Self::System,
    ];

    pub const fn sync_scope(self, caps: &ServiceCapabilities) -> SyncScope {
        match self {
            Self::Appearance | Self::Dock | Self::Desktop | Self::Accessibility => {
                SyncScope::LiveCompositor
            }
            Self::Notifications => {
                if caps.notifications {
                    SyncScope::SystemService
                } else {
                    SyncScope::Unavailable
                }
            }
            Self::Sound => {
                if caps.audio {
                    SyncScope::SystemService
                } else {
                    SyncScope::Unavailable
                }
            }
            Self::Network => {
                if caps.network || caps.bluetooth {
                    SyncScope::SystemService
                } else {
                    SyncScope::Unavailable
                }
            }
            Self::Power => {
                if caps.power {
                    SyncScope::SystemService
                } else {
                    SyncScope::Unavailable
                }
            }
            Self::Applications => {
                if caps.autostart {
                    SyncScope::SystemService
                } else {
                    SyncScope::Unavailable
                }
            }
            Self::Display | Self::TopBar | Self::Windows | Self::UsersSecurity | Self::System => {
                SyncScope::PersistedLocal
            }
            Self::Input | Self::Gestures => SyncScope::Unavailable,
        }
    }

    pub const fn as_key(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Desktop => "desktop",
            Self::Dock => "dock",
            Self::TopBar => "topbar",
            Self::Windows => "windows",
            Self::Display => "display",
            Self::Input => "input",
            Self::Gestures => "gestures",
            Self::Notifications => "notifications",
            Self::Sound => "sound",
            Self::Network => "network",
            Self::Power => "power",
            Self::Applications => "applications",
            Self::UsersSecurity => "users",
            Self::Accessibility => "accessibility",
            Self::System => "system",
        }
    }

    pub fn from_key(key: &str) -> Self {
        let lower = key.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|c| c.as_key() == lower)
            .unwrap_or_default()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Desktop => "Desktop",
            Self::Dock => "Dock",
            Self::TopBar => "Top Bar",
            Self::Windows => "Windows",
            Self::Display => "Display",
            Self::Input => "Input",
            Self::Gestures => "Gestures",
            Self::Notifications => "Notifications",
            Self::Sound => "Sound",
            Self::Network => "Network",
            Self::Power => "Power",
            Self::Applications => "Applications",
            Self::UsersSecurity => "Users & Security",
            Self::Accessibility => "Accessibility",
            Self::System => "System",
        }
    }

    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Themes, wallpaper and style",
            Self::Desktop => "Workspace and behavior",
            Self::Dock => "Customize your Dock",
            Self::TopBar => "Panel and status icons",
            Self::Windows => "Window management",
            Self::Display => "Resolution and scaling",
            Self::Input => "Mouse, keyboard and touch",
            Self::Gestures => "Touch gestures and actions",
            Self::Notifications => "Alerts and notifications",
            Self::Sound => "Audio and output",
            Self::Network => "Wi-Fi, Bluetooth and Internet",
            Self::Power => "Battery and power saving",
            Self::Applications => "Defaults and startup apps",
            Self::UsersSecurity => "Account, session and lock",
            Self::Accessibility => "Motion and contrast",
            Self::System => "Hardware, storage and About",
        }
    }

    pub const fn icon(self) -> IconName {
        match self {
            Self::Appearance => IconName::ColorProfile,
            Self::Desktop => IconName::Desktop,
            Self::Dock => IconName::ApplicationGrid,
            Self::TopBar => IconName::Desktop,
            Self::Windows => IconName::Window,
            Self::Display => IconName::Display,
            Self::Input => IconName::Keyboard,
            Self::Gestures => IconName::Device,
            Self::Notifications => IconName::NotificationBell,
            Self::Sound => IconName::VolumeUp,
            Self::Network => IconName::Wifi,
            Self::Power => IconName::Power,
            Self::Applications => IconName::ApplicationGrid,
            Self::UsersSecurity => IconName::User,
            Self::Accessibility => IconName::Accessibility,
            Self::System => IconName::Information,
        }
    }

    pub const fn search_keywords(self) -> &'static str {
        match self {
            Self::Appearance => "appearance theme light dark auto adaptive accent color wallpaper horizon prism blur opacity transparency glass visual effects animations font inter jetbrains text size density",
            Self::Desktop => "desktop workspace ui style mobile grid overview count",
            Self::Dock => "dock position bottom left right auto hide size magnification running indicators",
            Self::TopBar => "top bar panel status icons blur clock",
            Self::Windows => "windows floating focus pointer titlebar buttons animations resize",
            Self::Display => "display monitor resolution hardware native retina scale hidpi refresh hz orientation portrait landscape revert",
            Self::Input => "input mouse trackpad keyboard touch pointer cursor libinput xkb",
            Self::Gestures => "gestures touch swipe pinch arbiter actions",
            Self::Notifications => "notifications alerts do not disturb dnd test banner",
            Self::Sound => "sound audio volume mute speaker pipewire output input",
            Self::Network => "network wifi bluetooth internet nmcli bluez connection",
            Self::Power => "power battery charging timeout suspend saving upower",
            Self::Applications => "applications apps default startup autostart desktop mime",
            Self::UsersSecurity => "users security account session lock polkit pam uid socket",
            Self::Accessibility => "accessibility reduced motion high contrast text size at-spi orca",
            Self::System => "system about version dldesktop hardware cpu memory ram storage disk kernel",
        }
    }

    pub fn sync_note(self, caps: &ServiceCapabilities) -> String {
        let svc = |ok: bool, name: &str| {
            if ok {
                format!("Connected via {name}")
            } else {
                format!("Unavailable on this host ({name} not detected)")
            }
        };
        let detail = match self {
            Self::Appearance | Self::Dock => {
                "Theme, accent, wallpaper, blur, opacity, UI style & dock position sync live via dl-session."
                    .into()
            }
            Self::Desktop => {
                "UI Style syncs live via dl-session; workspace count is saved in appearance.toml."
                    .into()
            }
            Self::TopBar => {
                "Blur Behind Panels is saved in appearance.toml; status icons follow shell state."
                    .into()
            }
            Self::Windows => {
                "Managed by dl-compositor (Smithay 0.7). Window preferences saved in appearance.toml."
                    .into()
            }
            Self::Display => {
                "Hardware mode switches route via $DL_DISPLAY_BRIDGE_DIR with a 15s auto-revert safety guard."
                    .into()
            }
            Self::Input | Self::Gestures => {
                "Routed via libinput/XKB and dl-core GestureArbiter. Per-device tuning daemon pending."
                    .into()
            }
            Self::Notifications => svc(caps.notifications, "org.freedesktop.Notifications"),
            Self::Sound => svc(caps.audio, "PipeWire / audio service"),
            Self::Network => format!(
                "Wi-Fi: {}  ·  Bluetooth: {}",
                svc(caps.network, "NetworkManager / nmcli"),
                svc(caps.bluetooth, "BlueZ / bluetoothctl")
            ),
            Self::Power => svc(caps.power, "UPower / sysfs power_supply"),
            Self::Applications => svc(caps.autostart, "XDG autostart directories"),
            Self::UsersSecurity => {
                "Session sockets isolate per UID (0700/0600). Account editing uses host polkit/passwd."
                    .into()
            }
            Self::Accessibility => format!(
                "Motion & contrast sync live; {}",
                svc(caps.at_spi_bus, "AT-SPI2 DBus bridge")
            ),
            Self::System => "DLDesktop v0.2.0 — Horizon Luminous Glass / DLKit / Smithay 0.7.".into(),
        };
        format!("[{}] {detail}", self.sync_scope(caps).badge())
    }
}

pub fn filter_categories(query: &str) -> Vec<SettingsCategory> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return SettingsCategory::ALL.to_vec();
    }
    SettingsCategory::ALL
        .into_iter()
        .filter(|c| {
            c.label().to_ascii_lowercase().contains(&q)
                || c.subtitle().to_ascii_lowercase().contains(&q)
                || c.search_keywords().contains(&q)
        })
        .collect()
}

pub const WALLPAPER_NAMES: [&str; 4] = ["Horizon Day", "Horizon Dusk", "Prism Dark", "Prism Light"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlSettings {
    pub version: u32,
    // --- Live compositor-synced fields (dl-session IPC v4) ---
    pub theme_pref: ThemePref,
    pub accent: AccentColor,
    pub ui_style: UiStyle,
    pub blur_enabled: bool,
    pub glass_blur_pct: u8,
    pub glass_opacity_pct: u8,
    pub dock_position: DockPosition,
    pub wallpaper_id: u8,
    pub resolution_preset: u8,
    pub scale_override: u8,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub dock_auto_hide: bool,
    // --- Additive v6 typed settings (persisted in appearance.toml) ---
    pub window_animations: bool,
    pub dock_animations: bool,
    pub blur_behind_panels: bool,
    pub font_family: FontFamilyPref,
    pub text_size_px: u8,
    pub ui_density: UiDensityPref,
    pub dock_size_px: u8,
    pub dock_magnification: bool,
    pub dock_running_indicators: bool,
    pub workspace_count: u8,
    pub focus_follows_pointer: bool,
    pub titlebar_buttons_side: TitlebarSide,
    pub orientation_pref: OrientationPref,
    pub dnd_enabled: bool,
    pub screen_timeout_min: u16,
    pub last_category: SettingsCategory,
}

impl Default for DlSettings {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme_pref: ThemePref::Dark,
            accent: AccentColor::Blue,
            ui_style: UiStyle::Desktop,
            blur_enabled: true,
            glass_blur_pct: HLG_DEFAULT_BLUR_PCT,
            glass_opacity_pct: HLG_DEFAULT_OPACITY_PCT,
            dock_position: DockPosition::Bottom,
            wallpaper_id: 0,
            resolution_preset: DisplayPreset::Standard720.id(),
            scale_override: DisplayScaleOverride::Auto.id(),
            reduced_motion: false,
            high_contrast: false,
            dock_auto_hide: false,
            window_animations: true,
            dock_animations: true,
            blur_behind_panels: true,
            font_family: FontFamilyPref::Inter,
            text_size_px: 14,
            ui_density: UiDensityPref::Comfortable,
            dock_size_px: 52,
            dock_magnification: true,
            dock_running_indicators: true,
            workspace_count: 4,
            focus_follows_pointer: false,
            titlebar_buttons_side: TitlebarSide::Left,
            orientation_pref: OrientationPref::Auto,
            dnd_enabled: false,
            screen_timeout_min: 10,
            last_category: SettingsCategory::Appearance,
        }
    }
}

impl DlSettings {
    /// Clamps and normalizes every field into valid safe bounds.
    pub fn validate(&mut self) {
        self.version = CONFIG_VERSION;
        self.glass_blur_pct = self.glass_blur_pct.min(100);
        self.glass_opacity_pct = self.glass_opacity_pct.clamp(OPACITY_MIN, OPACITY_MAX);
        self.wallpaper_id = self.wallpaper_id.min(3);
        self.resolution_preset = self.resolution_preset.min(DisplayPreset::MAX_ID);
        self.scale_override = self.scale_override.min(DisplayScaleOverride::MAX_ID);
        self.text_size_px = self.text_size_px.clamp(TEXT_SIZE_MIN, TEXT_SIZE_MAX);
        self.dock_size_px = self.dock_size_px.clamp(DOCK_SIZE_MIN, DOCK_SIZE_MAX);
        self.workspace_count = self.workspace_count.clamp(1, 8);
        self.screen_timeout_min = self.screen_timeout_min.min(120);
    }
}

pub fn default_config_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dl");
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config/dl");
        }
    }
    PathBuf::from(".config/dl")
}

pub fn serialize_appearance(s: &DlSettings) -> String {
    let mut c = s.clone();
    c.validate();
    let ui_style = match c.ui_style {
        UiStyle::Desktop => "desktop",
        UiStyle::Mobile => "mobile",
    };
    format!(
        "version = {}\n\
theme = \"{}\"\n\
accent = \"{}\"\n\
ui_style = \"{}\"\n\
blur_enabled = {}\n\
glass_blur_pct = {}\n\
glass_opacity_pct = {}\n\
dock_position = \"{}\"\n\
wallpaper_id = {}\n\
resolution_preset = {}\n\
scale_override = {}\n\
reduced_motion = {}\n\
high_contrast = {}\n\
dock_auto_hide = {}\n\
window_animations = {}\n\
dock_animations = {}\n\
blur_behind_panels = {}\n\
font_family = \"{}\"\n\
text_size_px = {}\n\
ui_density = \"{}\"\n\
dock_size_px = {}\n\
dock_magnification = {}\n\
dock_running_indicators = {}\n\
workspace_count = {}\n\
focus_follows_pointer = {}\n\
titlebar_buttons_side = \"{}\"\n\
orientation_pref = \"{}\"\n\
dnd_enabled = {}\n\
screen_timeout_min = {}\n\
last_category = \"{}\"\n",
        CONFIG_VERSION,
        c.theme_pref.as_str(),
        c.accent.as_str(),
        ui_style,
        c.blur_enabled,
        c.glass_blur_pct,
        c.glass_opacity_pct,
        c.dock_position.as_str(),
        c.wallpaper_id,
        c.resolution_preset,
        c.scale_override,
        c.reduced_motion,
        c.high_contrast,
        c.dock_auto_hide,
        c.window_animations,
        c.dock_animations,
        c.blur_behind_panels,
        c.font_family.as_str(),
        c.text_size_px,
        c.ui_density.as_str(),
        c.dock_size_px,
        c.dock_magnification,
        c.dock_running_indicators,
        c.workspace_count,
        c.focus_follows_pointer,
        c.titlebar_buttons_side.as_str(),
        c.orientation_pref.as_str(),
        c.dnd_enabled,
        c.screen_timeout_min,
        c.last_category.as_key(),
    )
}

/// Parses and migrates `v1..=v6` `appearance.toml` into a validated `DlSettings`.
pub fn parse_settings(text: &str) -> DlSettings {
    let mut s = DlSettings::default();
    let mut saw_version = 0u32;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"');
        match key {
            "version" => {
                if let Ok(ver) = val.parse::<u32>() {
                    saw_version = ver;
                }
            }
            "theme" => s.theme_pref = ThemePref::from_name(val),
            "accent" => s.accent = AccentColor::from_name(val),
            "ui_style" => {
                s.ui_style = if val.eq_ignore_ascii_case("mobile") {
                    UiStyle::Mobile
                } else {
                    UiStyle::Desktop
                };
            }
            "blur_enabled" => s.blur_enabled = !val.eq_ignore_ascii_case("false"),
            "glass_blur_pct" => {
                if let Ok(pct) = val.parse::<u8>() {
                    s.glass_blur_pct = pct;
                }
            }
            "glass_opacity_pct" => {
                if let Ok(pct) = val.parse::<u8>() {
                    s.glass_opacity_pct = pct;
                }
            }
            "dock_position" => s.dock_position = DockPosition::from_name(val),
            "wallpaper_id" => {
                if let Ok(id) = val.parse::<u8>() {
                    s.wallpaper_id = id;
                }
            }
            "resolution_preset" => {
                if let Ok(id) = val.parse::<u8>() {
                    s.resolution_preset = id;
                }
            }
            "scale_override" => {
                if let Ok(id) = val.parse::<u8>() {
                    s.scale_override = id;
                }
            }
            "reduced_motion" => s.reduced_motion = val.eq_ignore_ascii_case("true"),
            "high_contrast" => s.high_contrast = val.eq_ignore_ascii_case("true"),
            "dock_auto_hide" => s.dock_auto_hide = val.eq_ignore_ascii_case("true"),
            "window_animations" => s.window_animations = !val.eq_ignore_ascii_case("false"),
            "dock_animations" => s.dock_animations = !val.eq_ignore_ascii_case("false"),
            "blur_behind_panels" => s.blur_behind_panels = !val.eq_ignore_ascii_case("false"),
            "font_family" => s.font_family = FontFamilyPref::from_name(val),
            "text_size_px" => {
                if let Ok(px) = val.parse::<u8>() {
                    s.text_size_px = px;
                }
            }
            "ui_density" => s.ui_density = UiDensityPref::from_name(val),
            "dock_size_px" => {
                if let Ok(px) = val.parse::<u8>() {
                    s.dock_size_px = px;
                }
            }
            "dock_magnification" => s.dock_magnification = !val.eq_ignore_ascii_case("false"),
            "dock_running_indicators" => {
                s.dock_running_indicators = !val.eq_ignore_ascii_case("false");
            }
            "workspace_count" => {
                if let Ok(n) = val.parse::<u8>() {
                    s.workspace_count = n;
                }
            }
            "focus_follows_pointer" => s.focus_follows_pointer = val.eq_ignore_ascii_case("true"),
            "titlebar_buttons_side" => s.titlebar_buttons_side = TitlebarSide::from_name(val),
            "orientation_pref" => s.orientation_pref = OrientationPref::from_name(val),
            "dnd_enabled" => s.dnd_enabled = val.eq_ignore_ascii_case("true"),
            "screen_timeout_min" => {
                if let Ok(m) = val.parse::<u16>() {
                    s.screen_timeout_min = m;
                }
            }
            "last_category" => s.last_category = SettingsCategory::from_key(val),
            _ => {}
        }
    }
    // Migrate pre-v6 defaults cleanly when older schema lacked animations flags.
    if saw_version > 0 && saw_version < 6 && s.reduced_motion {
        s.window_animations = false;
        s.dock_animations = false;
    }
    s.validate();
    s
}

pub fn load_settings(dir: &Path) -> DlSettings {
    let path = dir.join("appearance.toml");
    fs::read_to_string(path)
        .map(|text| parse_settings(&text))
        .unwrap_or_default()
}

pub fn save_settings_atomic(dir: &Path, s: &DlSettings) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create config dir: {e}"))?;
    let target = dir.join("appearance.toml");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("appearance.toml.tmp.{}.{seq}", std::process::id()));
    let body = serialize_appearance(s);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("create temp config: {e}"))?;
    if let Err(e) = f.write_all(body.as_bytes()).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(&tmp);
        return Err(format!("write temp config: {e}"));
    }
    drop(f);
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("commit config: {e}")
    })?;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}
