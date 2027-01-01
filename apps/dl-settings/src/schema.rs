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
//!   (backward-compatible with `dl-session`).

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use dl_core::{DisplayPreset, DisplayScaleOverride, DockPosition, UiStyle};
use dl_kit::sdk::icons::IconName;
use dl_kit::sdk::theme::{HlgTheme, ThemeId, ThemeRegistry};
use dl_kit::sdk::{AccentColor, ThemeMode, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT};

pub const CONFIG_VERSION: u32 = 10;
pub const OPACITY_MIN: u8 = 0;
pub const OPACITY_MAX: u8 = 100;
pub const TEXT_SIZE_MIN: u8 = 11;
pub const TEXT_SIZE_MAX: u8 = 18;
pub const DOCK_SIZE_MIN: u8 = 36;
pub const DOCK_SIZE_MAX: u8 = 72;
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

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

/// Metadata describing an individual searchable setting across all 16 categories.
#[derive(Clone, Copy, Debug)]
pub struct SettingMeta {
    pub id: &'static str,
    pub target_key: &'static str,
    pub category: SettingsCategory,
    pub label: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub id: &'static str,
    pub target_key: &'static str,
    pub category: SettingsCategory,
    pub label: &'static str,
    pub description: &'static str,
    pub current_value: String,
    pub score: u16,
}

pub const SETTING_CATALOG: &[SettingMeta] = &[
    // Appearance
    SettingMeta {
        id: "theme_mode",
        target_key: "theme_pills",
        category: SettingsCategory::Appearance,
        label: "Theme Mode",
        description: "Light, Dark, or Adaptive desktop appearance",
        keywords: "theme light dark auto adaptive mode appearance",
    },
    SettingMeta {
        id: "accent_color",
        target_key: "accent_swatches",
        category: SettingsCategory::Appearance,
        label: "Accent Color",
        description: "Primary DLDesign highlight color swatch",
        keywords: "accent color swatch blue purple pink red orange yellow green teal",
    },
    SettingMeta {
        id: "wallpaper",
        target_key: "wallpaper_picker",
        category: SettingsCategory::Appearance,
        label: "Wallpaper",
        description: "Built-in Horizon/Prism gallery or custom image",
        keywords: "wallpaper background image horizon prism custom gallery browse",
    },
    SettingMeta {
        id: "glass_blur",
        target_key: "blur_slider",
        category: SettingsCategory::Appearance,
        label: "Background Blur",
        description: "Independent HLG background blur intensity",
        keywords: "blur frosted glass transparency hlg intensity",
    },
    SettingMeta {
        id: "glass_opacity",
        target_key: "opacity_slider",
        category: SettingsCategory::Appearance,
        label: "Surface Opacity",
        description: "Independent HLG optical glass tint opacity",
        keywords: "opacity tint glass translucency transparency hlg",
    },
    SettingMeta {
        id: "blur_enabled",
        target_key: "blur_switch",
        category: SettingsCategory::Appearance,
        label: "Enable Blur",
        description: "Toggle frosted backdrop blur effects",
        keywords: "blur enable toggle glass effects",
    },
    SettingMeta {
        id: "window_animations",
        target_key: "win_anim_sw",
        category: SettingsCategory::Appearance,
        label: "Window Animations",
        description: "Open, close, and resize motion transitions",
        keywords: "animations window motion visual effects",
    },
    SettingMeta {
        id: "dock_animations",
        target_key: "dock_anim_sw",
        category: SettingsCategory::Appearance,
        label: "Dock Animations",
        description: "Launch bounce and edge transitions for the Dock",
        keywords: "animations dock motion visual effects",
    },
    SettingMeta {
        id: "blur_behind_panels",
        target_key: "panel_blur_sw",
        category: SettingsCategory::Appearance,
        label: "Blur Behind Panels",
        description: "Apply frosted blur behind Top Bar and overlays",
        keywords: "blur panel topbar overlay frosted",
    },
    SettingMeta {
        id: "font_family",
        target_key: "font_sel",
        category: SettingsCategory::Appearance,
        label: "Interface Font",
        description: "Primary typography family (Inter, JetBrains Mono, System Sans)",
        keywords: "font family typography inter jetbrains mono sans",
    },
    SettingMeta {
        id: "text_size",
        target_key: "text_size_slider",
        category: SettingsCategory::Appearance,
        label: "Text Size & Scaling",
        description: "Base interface text scale in logical pixels",
        keywords: "text size font scale scaling readability",
    },
    SettingMeta {
        id: "ui_density",
        target_key: "density_seg",
        category: SettingsCategory::Appearance,
        label: "Interface Density",
        description: "Compact, Default, or Spacious control spacing",
        keywords: "density spacing scaling compact comfortable spacious",
    },
    // Desktop
    SettingMeta {
        id: "ui_style",
        target_key: "ui_style_seg",
        category: SettingsCategory::Desktop,
        label: "UI Style",
        description: "Switch between Desktop and Mobile launcher layouts",
        keywords: "ui style desktop mobile grid overview",
    },
    SettingMeta {
        id: "workspace_count",
        target_key: "ws_count_slider",
        category: SettingsCategory::Desktop,
        label: "Workspace Count",
        description: "Number of virtual workspaces (1–8)",
        keywords: "workspace count virtual desktop overview",
    },
    // Dock
    SettingMeta {
        id: "dock_position",
        target_key: "dock_position_seg",
        category: SettingsCategory::Dock,
        label: "Dock Position",
        description: "Single Dock edge: Bottom, Left, or Right",
        keywords: "dock position bottom left right edge upright",
    },
    SettingMeta {
        id: "dock_auto_hide",
        target_key: "dock_hide_sw",
        category: SettingsCategory::Dock,
        label: "Auto-Hide Dock",
        description: "Automatically hide the Dock when inactive",
        keywords: "dock auto hide visibility edge",
    },
    SettingMeta {
        id: "dock_size",
        target_key: "dock_size_slider",
        category: SettingsCategory::Dock,
        label: "Dock Icon Size",
        description: "Logical Dock icon slot size (36–72px)",
        keywords: "dock size icon scale height width",
    },
    SettingMeta {
        id: "dock_magnification",
        target_key: "dock_mag_sw",
        category: SettingsCategory::Dock,
        label: "Dock Magnification",
        description: "Magnify Dock icons under pointer hover",
        keywords: "dock magnification hover zoom",
    },
    SettingMeta {
        id: "dock_running_indicators",
        target_key: "dock_ind_sw",
        category: SettingsCategory::Dock,
        label: "Running Indicators",
        description: "Show status dots beneath active apps",
        keywords: "dock running indicators dots active apps",
    },
    // Top Bar
    SettingMeta {
        id: "topbar_blur",
        target_key: "panel_blur_sw_topbar",
        category: SettingsCategory::TopBar,
        label: "Top Bar Blur",
        description: "Frosted optical glass behind Top Bar panel",
        keywords: "top bar panel blur clock status",
    },
    // Windows
    SettingMeta {
        id: "windows_animations",
        target_key: "win_anim_sw_windows",
        category: SettingsCategory::Windows,
        label: "Window Motion",
        description: "Enable smooth window open/close transitions",
        keywords: "windows animation motion transitions",
    },
    SettingMeta {
        id: "focus_follows_pointer",
        target_key: "focus_ptr_sw",
        category: SettingsCategory::Windows,
        label: "Focus Follows Pointer",
        description: "Focus windows automatically when hovering",
        keywords: "windows focus pointer hover mouse",
    },
    SettingMeta {
        id: "titlebar_buttons_side",
        target_key: "tb_side_seg",
        category: SettingsCategory::Windows,
        label: "Titlebar Controls Side",
        description: "Place close/minimize/maximize on Left or Right",
        keywords: "titlebar buttons controls left right close maximize",
    },
    // Display
    SettingMeta {
        id: "display_mode",
        target_key: "mode_select",
        category: SettingsCategory::Display,
        label: "Display Resolution",
        description: "Hardware mode with 30s Keep/Revert confirmation",
        keywords: "display resolution mode width height refresh hz monitor",
    },
    SettingMeta {
        id: "display_scale",
        target_key: "scale_select",
        category: SettingsCategory::Display,
        label: "Display Scaling",
        description: "Retina / HiDPI fractional and integer scale override",
        keywords: "display scaling scale retina hidpi fractional 1x 1.5x 2x dpi",
    },
    SettingMeta {
        id: "display_orientation",
        target_key: "orient_seg",
        category: SettingsCategory::Display,
        label: "Display Orientation",
        description: "Auto, Landscape, or Portrait output rotation",
        keywords: "display orientation rotate landscape portrait",
    },
    // Input & Gestures
    SettingMeta {
        id: "input_devices",
        target_key: "input_info",
        category: SettingsCategory::Input,
        label: "Keyboard, Mouse & Touch",
        description: "libinput, XKB, and wl_seat routing boundary",
        keywords: "input keyboard mouse trackpad touch pointer libinput xkb",
    },
    SettingMeta {
        id: "touch_long_press",
        target_key: "touch_lp_slider",
        category: SettingsCategory::Gestures,
        label: "Long-Press Delay",
        description: "Hold duration before contextual actions open (250–1500 ms)",
        keywords: "touch long press delay hold gesture timing",
    },
    SettingMeta {
        id: "touch_double_tap",
        target_key: "touch_dt_slider",
        category: SettingsCategory::Gestures,
        label: "Double-Tap Interval",
        description: "Maximum delay between taps for double-tap (150–700 ms)",
        keywords: "touch double tap interval timing gesture",
    },
    SettingMeta {
        id: "touch_edge_zone",
        target_key: "touch_edge_slider",
        category: SettingsCategory::Gestures,
        label: "System Edge Gesture Region",
        description: "Logical edge width reserved for system swipes (8–64 px)",
        keywords: "touch edge swipe region zone gesture",
    },
    SettingMeta {
        id: "touch_momentum",
        target_key: "touch_momentum_sw",
        category: SettingsCategory::Gestures,
        label: "Scroll Momentum",
        description: "Smooth inertial deceleration after touch scroll flings",
        keywords: "touch scroll momentum inertia deceleration",
    },
    SettingMeta {
        id: "touch_three_finger",
        target_key: "touch_3f_sw",
        category: SettingsCategory::Gestures,
        label: "3-Finger Workspace Swipe",
        description: "Use three-finger swipes to navigate workspaces",
        keywords: "touch three finger workspace swipe multitouch",
    },
    SettingMeta {
        id: "touch_four_finger",
        target_key: "touch_4f_sw",
        category: SettingsCategory::Gestures,
        label: "4-Finger Overview Gesture",
        description: "Use four-finger swipes to open Overview",
        keywords: "touch four finger overview multitouch",
    },
    // Notifications
    SettingMeta {
        id: "dnd",
        target_key: "dnd_sw",
        category: SettingsCategory::Notifications,
        label: "Do Not Disturb",
        description: "Silence desktop notification banners",
        keywords: "notifications do not disturb dnd mute alerts",
    },
    // Sound
    SettingMeta {
        id: "sound_volume",
        target_key: "sound_vol_slider",
        category: SettingsCategory::Sound,
        label: "Output Volume",
        description: "Master PipeWire / audio service volume",
        keywords: "sound audio volume speaker pipewire output",
    },
    SettingMeta {
        id: "sound_mute",
        target_key: "sound_mute_sw",
        category: SettingsCategory::Sound,
        label: "Mute Audio",
        description: "Silence default audio output device",
        keywords: "sound mute audio silent speaker",
    },
    // Network & Bluetooth
    SettingMeta {
        id: "wifi",
        target_key: "wifi_toggle_btn",
        category: SettingsCategory::Network,
        label: "Wi-Fi",
        description: "Toggle wireless networking via NetworkManager",
        keywords: "network wifi wireless internet nmcli",
    },
    SettingMeta {
        id: "bluetooth",
        target_key: "bt_toggle_btn",
        category: SettingsCategory::Network,
        label: "Bluetooth",
        description: "Toggle Bluetooth radio via BlueZ",
        keywords: "network bluetooth bluez paired wireless",
    },
    // Power
    SettingMeta {
        id: "screen_timeout",
        target_key: "timeout_sel",
        category: SettingsCategory::Power,
        label: "Screen Timeout",
        description: "Idle minutes before dimming or blanking",
        keywords: "power battery screen timeout sleep blank idle",
    },
    // Applications & Users
    SettingMeta {
        id: "autostart_apps",
        target_key: "apps_status",
        category: SettingsCategory::Applications,
        label: "Startup Applications",
        description: "XDG autostart entries and default apps",
        keywords: "applications apps startup autostart defaults mime",
    },
    SettingMeta {
        id: "user_account",
        target_key: "users_status",
        category: SettingsCategory::UsersSecurity,
        label: "User Account & Isolation",
        description: "Current UID, session sockets, and polkit boundary",
        keywords: "users security account uid session lock polkit",
    },
    SettingMeta {
        id: "autologin_status",
        target_key: "autologin_status",
        category: SettingsCategory::UsersSecurity,
        label: "Automatic Login (Sign-in & Security)",
        description: "Password-free boot-only greetd initial_session status (requires admin auth)",
        keywords: "autologin automatic login greetd initial session boot password security",
    },
    SettingMeta {
        id: "auth_after_sleep",
        target_key: "auth_after_sleep_sw",
        category: SettingsCategory::UsersSecurity,
        label: "Require Password After Sleep",
        description: "Lock session automatically on suspend/resume",
        keywords: "sleep resume suspend lock password authentication security",
    },
    SettingMeta {
        id: "auth_after_lock",
        target_key: "auth_after_lock_sw",
        category: SettingsCategory::UsersSecurity,
        label: "Require Password After Lock",
        description: "Enforce Linux PAM/greetd authentication to unlock session",
        keywords: "lock unlock password pam security screen",
    },
    // Accessibility
    SettingMeta {
        id: "reduced_motion",
        target_key: "motion_sw",
        category: SettingsCategory::Accessibility,
        label: "Reduce Motion",
        description: "Minimize shell and control animations",
        keywords: "accessibility reduced motion animations vestibular",
    },
    SettingMeta {
        id: "high_contrast",
        target_key: "contrast_sw",
        category: SettingsCategory::Accessibility,
        label: "High Contrast",
        description: "Increase border and surface contrast for legibility",
        keywords: "accessibility high contrast readability wcag",
    },
    // System
    SettingMeta {
        id: "system_about",
        target_key: "system_info",
        category: SettingsCategory::System,
        label: "About DLDesktop",
        description: "Version, hardware, storage, and license summary",
        keywords: "system about version hardware storage disk cpu memory ram",
    },
];

pub fn setting_value_label(id: &str, s: &DlSettings) -> String {
    match id {
        "theme_mode" => s.theme_pref.as_str().into(),
        "accent_color" => s.accent.as_str().into(),
        "wallpaper" => {
            if !s.custom_wallpaper_path.is_empty() {
                Path::new(&s.custom_wallpaper_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Custom")
                    .into()
            } else {
                WALLPAPER_NAMES[s.wallpaper_id.min(3) as usize].into()
            }
        }
        "glass_blur" => format!("{}%", s.glass_blur_pct),
        "glass_opacity" => format!("{}%", s.glass_opacity_pct),
        "blur_enabled" => on_off(s.blur_enabled),
        "window_animations" | "windows_animations" => on_off(s.window_animations),
        "dock_animations" => on_off(s.dock_animations),
        "blur_behind_panels" | "topbar_blur" => on_off(s.blur_behind_panels),
        "font_family" => s.font_family.label().into(),
        "text_size" => format!("{}px", s.text_size_px),
        "ui_density" => s.ui_density.as_str().into(),
        "ui_style" => match s.ui_style {
            UiStyle::Desktop => "Desktop".into(),
            UiStyle::Mobile => "Mobile".into(),
        },
        "workspace_count" => format!("{}", s.workspace_count),
        "dock_position" => s.dock_position.as_str().into(),
        "dock_auto_hide" => on_off(s.dock_auto_hide),
        "dock_size" => format!("{}px", s.dock_size_px),
        "dock_magnification" => on_off(s.dock_magnification),
        "dock_running_indicators" => on_off(s.dock_running_indicators),
        "focus_follows_pointer" => on_off(s.focus_follows_pointer),
        "titlebar_buttons_side" => s.titlebar_buttons_side.as_str().into(),
        "display_scale" => DisplayScaleOverride::from_id(s.scale_override)
            .label()
            .into(),
        "display_orientation" => s.orientation_pref.as_str().into(),
        "dnd" => on_off(s.dnd_enabled),
        "screen_timeout" => {
            if s.screen_timeout_min == 0 {
                "Never".into()
            } else {
                format!("{} min", s.screen_timeout_min)
            }
        }
        "reduced_motion" => on_off(s.reduced_motion),
        "high_contrast" => on_off(s.high_contrast),
        "touch_long_press" => format!("{} ms", s.touch_long_press_ms),
        "touch_double_tap" => format!("{} ms", s.touch_double_tap_ms),
        "touch_edge_zone" => format!("{} px", s.touch_edge_zone_px),
        "touch_momentum" => on_off(s.touch_scroll_momentum),
        "touch_three_finger" => on_off(s.touch_three_finger_swipe),
        "touch_four_finger" => on_off(s.touch_four_finger_overview),
        _ => String::new(),
    }
}

fn on_off(v: bool) -> String {
    if v { "On" } else { "Off" }.into()
}

/// Live ranked search over individual settings across all 16 categories.
pub fn search_settings(query: &str, settings: &DlSettings) -> Vec<SearchResult> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut results = Vec::new();
    for meta in SETTING_CATALOG {
        let lbl = meta.label.to_ascii_lowercase();
        let cat = meta.category.label().to_ascii_lowercase();
        let desc = meta.description.to_ascii_lowercase();
        let kw = meta.keywords;
        let val = setting_value_label(meta.id, settings);
        let val_low = val.to_ascii_lowercase();

        let matched = terms.iter().all(|t| {
            lbl.contains(t)
                || cat.contains(t)
                || desc.contains(t)
                || kw.contains(t)
                || val_low.contains(t)
        });
        if !matched {
            continue;
        }
        let score = if lbl == q {
            100
        } else if lbl.starts_with(&q) {
            90
        } else if kw.split_whitespace().any(|w| w.starts_with(&q)) {
            75
        } else if cat.starts_with(&q) {
            65
        } else if lbl.contains(&q) {
            60
        } else if desc.contains(&q) || val_low.contains(&q) {
            45
        } else {
            30
        };
        results.push(SearchResult {
            id: meta.id,
            target_key: meta.target_key,
            category: meta.category,
            label: meta.label,
            description: meta.description,
            current_value: val,
            score,
        });
    }
    results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(b.label)));
    results
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlSettings {
    pub version: u32,
    // --- Live compositor-synced fields (dl-session IPC v4) ---
    /// Active theme ID persisted through the DLDesign theme registry (only built-in: HLG).
    pub theme_id: String,
    pub theme_pref: ThemePref,
    pub accent: AccentColor,
    pub ui_style: UiStyle,
    pub blur_enabled: bool,
    pub glass_blur_pct: u8,
    pub glass_opacity_pct: u8,
    pub dock_position: DockPosition,
    pub wallpaper_id: u8,
    pub custom_wallpaper_path: String,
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
    // --- Native DL Touch & Gestures configuration (v9, validated via TouchGestureConfig) ---
    pub touch_long_press_ms: u32,
    pub touch_double_tap_ms: u32,
    pub touch_tap_tolerance_px: u8,
    pub touch_drag_threshold_px: u8,
    pub touch_edge_zone_px: u8,
    pub touch_scroll_momentum: bool,
    pub touch_three_finger_swipe: bool,
    pub touch_four_finger_overview: bool,
    // --- Security & Session Lock policy (v10, password-free) ---
    pub require_auth_after_sleep: bool,
    pub require_auth_after_lock: bool,
    pub auto_lock_enabled: bool,
    pub last_category: SettingsCategory,
}

impl Default for DlSettings {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme_id: HlgTheme::ID.as_str().to_owned(),
            theme_pref: ThemePref::Dark,
            accent: AccentColor::Blue,
            ui_style: UiStyle::Desktop,
            blur_enabled: true,
            glass_blur_pct: HLG_DEFAULT_BLUR_PCT,
            glass_opacity_pct: HLG_DEFAULT_OPACITY_PCT,
            dock_position: DockPosition::Bottom,
            wallpaper_id: 0,
            custom_wallpaper_path: String::new(),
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
            touch_long_press_ms: dl_core::DEFAULT_LONG_PRESS_MS,
            touch_double_tap_ms: dl_core::DEFAULT_DOUBLE_TAP_MS,
            touch_tap_tolerance_px: dl_core::DEFAULT_TOUCH_SLOP_PX as u8,
            touch_drag_threshold_px: dl_core::DEFAULT_DRAG_THRESHOLD_PX as u8,
            touch_edge_zone_px: dl_core::DEFAULT_EDGE_ZONE_PX as u8,
            touch_scroll_momentum: true,
            touch_three_finger_swipe: true,
            touch_four_finger_overview: true,
            require_auth_after_sleep: true,
            require_auth_after_lock: true,
            auto_lock_enabled: true,
            last_category: SettingsCategory::Appearance,
        }
    }
}

impl DlSettings {
    /// Clamps and normalizes every field into valid safe bounds.
    ///
    /// Any missing, malformed, or unregistered `theme_id` falls back safely to
    /// Horizon Luminous Glass (`ThemeId::HLG`) so the desktop can always start.
    pub fn validate(&mut self) {
        self.version = CONFIG_VERSION;
        let registry = ThemeRegistry::builtin();
        self.theme_id = match ThemeId::parse(&self.theme_id) {
            Ok(id) if registry.contains(&id) => id.as_str().to_owned(),
            _ => ThemeId::HLG.as_str().to_owned(),
        };
        self.glass_blur_pct = self.glass_blur_pct.min(100);
        self.glass_opacity_pct = self.glass_opacity_pct.clamp(OPACITY_MIN, OPACITY_MAX);
        self.wallpaper_id = self.wallpaper_id.min(3);
        self.custom_wallpaper_path = self.custom_wallpaper_path.replace(['"', '\n', '\r'], "");
        self.resolution_preset = self.resolution_preset.min(DisplayPreset::MAX_ID);
        self.scale_override = self.scale_override.min(DisplayScaleOverride::MAX_ID);
        self.text_size_px = self.text_size_px.clamp(TEXT_SIZE_MIN, TEXT_SIZE_MAX);
        self.dock_size_px = self.dock_size_px.clamp(DOCK_SIZE_MIN, DOCK_SIZE_MAX);
        self.workspace_count = self.workspace_count.clamp(1, 8);
        self.screen_timeout_min = self.screen_timeout_min.min(120);
        let cfg = self.touch_gesture_config().validated();
        self.touch_long_press_ms = cfg.long_press_ms;
        self.touch_double_tap_ms = cfg.double_tap_ms;
        self.touch_tap_tolerance_px = cfg.tap_tolerance_px.round() as u8;
        self.touch_drag_threshold_px = cfg.drag_threshold_px.round() as u8;
        self.touch_edge_zone_px = cfg.edge_zone_px as u8;
        self.touch_scroll_momentum = cfg.scroll_momentum_enabled;
        self.touch_three_finger_swipe = cfg.three_finger_workspace_swipe;
        self.touch_four_finger_overview = cfg.four_finger_overview_gesture;
    }

    /// Exports the validated centralized [`dl_core::TouchGestureConfig`].
    pub fn touch_gesture_config(&self) -> dl_core::TouchGestureConfig {
        dl_core::TouchGestureConfig {
            long_press_ms: self.touch_long_press_ms,
            double_tap_ms: self.touch_double_tap_ms,
            tap_tolerance_px: self.touch_tap_tolerance_px as f32,
            drag_threshold_px: self.touch_drag_threshold_px as f32,
            edge_zone_px: self.touch_edge_zone_px as i32,
            scroll_momentum_enabled: self.touch_scroll_momentum,
            three_finger_workspace_swipe: self.touch_three_finger_swipe,
            four_finger_overview_gesture: self.touch_four_finger_overview,
            reduced_motion: self.reduced_motion,
            ..dl_core::TouchGestureConfig::default()
        }
        .validated()
    }

    /// Resets **only** the persisted settings owned by `cat`, preserving all
    /// unrelated categories verbatim.
    pub fn reset_category(&mut self, cat: SettingsCategory) {
        let d = Self::default();
        match cat {
            SettingsCategory::Appearance => {
                self.theme_id = d.theme_id;
                self.theme_pref = d.theme_pref;
                self.accent = d.accent;
                self.wallpaper_id = d.wallpaper_id;
                self.custom_wallpaper_path = d.custom_wallpaper_path;
                self.blur_enabled = d.blur_enabled;
                self.glass_blur_pct = d.glass_blur_pct;
                self.glass_opacity_pct = d.glass_opacity_pct;
                self.window_animations = d.window_animations;
                self.dock_animations = d.dock_animations;
                self.blur_behind_panels = d.blur_behind_panels;
                self.font_family = d.font_family;
                self.text_size_px = d.text_size_px;
                self.ui_density = d.ui_density;
            }
            SettingsCategory::Desktop => {
                self.ui_style = d.ui_style;
                self.workspace_count = d.workspace_count;
            }
            SettingsCategory::Dock => {
                self.dock_position = d.dock_position;
                self.dock_auto_hide = d.dock_auto_hide;
                self.dock_size_px = d.dock_size_px;
                self.dock_magnification = d.dock_magnification;
                self.dock_running_indicators = d.dock_running_indicators;
            }
            SettingsCategory::TopBar => {
                self.blur_behind_panels = d.blur_behind_panels;
            }
            SettingsCategory::Windows => {
                self.window_animations = d.window_animations;
                self.focus_follows_pointer = d.focus_follows_pointer;
                self.titlebar_buttons_side = d.titlebar_buttons_side;
            }
            SettingsCategory::Display => {
                self.resolution_preset = d.resolution_preset;
                self.scale_override = d.scale_override;
                self.orientation_pref = d.orientation_pref;
            }
            SettingsCategory::Notifications => {
                self.dnd_enabled = d.dnd_enabled;
            }
            SettingsCategory::Power => {
                self.screen_timeout_min = d.screen_timeout_min;
            }
            SettingsCategory::Accessibility => {
                self.reduced_motion = d.reduced_motion;
                self.high_contrast = d.high_contrast;
            }
            SettingsCategory::Gestures => {
                self.touch_long_press_ms = d.touch_long_press_ms;
                self.touch_double_tap_ms = d.touch_double_tap_ms;
                self.touch_tap_tolerance_px = d.touch_tap_tolerance_px;
                self.touch_drag_threshold_px = d.touch_drag_threshold_px;
                self.touch_edge_zone_px = d.touch_edge_zone_px;
                self.touch_scroll_momentum = d.touch_scroll_momentum;
                self.touch_three_finger_swipe = d.touch_three_finger_swipe;
                self.touch_four_finger_overview = d.touch_four_finger_overview;
            }
            SettingsCategory::UsersSecurity => {
                self.require_auth_after_sleep = d.require_auth_after_sleep;
                self.require_auth_after_lock = d.require_auth_after_lock;
                self.auto_lock_enabled = d.auto_lock_enabled;
            }
            SettingsCategory::Input
            | SettingsCategory::Sound
            | SettingsCategory::Network
            | SettingsCategory::Applications
            | SettingsCategory::System => {}
        }
        self.validate();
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
theme_id = \"{}\"\n\
theme = \"{}\"\n\
accent = \"{}\"\n\
ui_style = \"{}\"\n\
blur_enabled = {}\n\
glass_blur_pct = {}\n\
glass_opacity_pct = {}\n\
dock_position = \"{}\"\n\
wallpaper_id = {}\n\
custom_wallpaper_path = \"{}\"\n\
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
touch_long_press_ms = {}\n\
touch_double_tap_ms = {}\n\
touch_tap_tolerance_px = {}\n\
touch_drag_threshold_px = {}\n\
touch_edge_zone_px = {}\n\
touch_scroll_momentum = {}\n\
touch_three_finger_swipe = {}\n\
touch_four_finger_overview = {}\n\
require_auth_after_sleep = {}\n\
require_auth_after_lock = {}\n\
auto_lock_enabled = {}\n\
last_category = \"{}\"\n",
        CONFIG_VERSION,
        c.theme_id,
        c.theme_pref.as_str(),
        c.accent.as_str(),
        ui_style,
        c.blur_enabled,
        c.glass_blur_pct,
        c.glass_opacity_pct,
        c.dock_position.as_str(),
        c.wallpaper_id,
        c.custom_wallpaper_path,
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
        c.touch_long_press_ms,
        c.touch_double_tap_ms,
        c.touch_tap_tolerance_px,
        c.touch_drag_threshold_px,
        c.touch_edge_zone_px,
        c.touch_scroll_momentum,
        c.touch_three_finger_swipe,
        c.touch_four_finger_overview,
        c.require_auth_after_sleep,
        c.require_auth_after_lock,
        c.auto_lock_enabled,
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
            "theme_id" => s.theme_id = val.to_owned(),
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
            "custom_wallpaper_path" => {
                s.custom_wallpaper_path = val.to_owned();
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
            "touch_long_press_ms" => {
                if let Ok(ms) = val.parse::<u32>() {
                    s.touch_long_press_ms = ms;
                }
            }
            "touch_double_tap_ms" => {
                if let Ok(ms) = val.parse::<u32>() {
                    s.touch_double_tap_ms = ms;
                }
            }
            "touch_tap_tolerance_px" => {
                if let Ok(px) = val.parse::<u8>() {
                    s.touch_tap_tolerance_px = px;
                }
            }
            "touch_drag_threshold_px" => {
                if let Ok(px) = val.parse::<u8>() {
                    s.touch_drag_threshold_px = px;
                }
            }
            "touch_edge_zone_px" => {
                if let Ok(px) = val.parse::<u8>() {
                    s.touch_edge_zone_px = px;
                }
            }
            "touch_scroll_momentum" => {
                s.touch_scroll_momentum = !val.eq_ignore_ascii_case("false");
            }
            "touch_three_finger_swipe" => {
                s.touch_three_finger_swipe = !val.eq_ignore_ascii_case("false");
            }
            "touch_four_finger_overview" => {
                s.touch_four_finger_overview = !val.eq_ignore_ascii_case("false");
            }
            "require_auth_after_sleep" => {
                s.require_auth_after_sleep = !val.eq_ignore_ascii_case("false");
            }
            "require_auth_after_lock" => {
                s.require_auth_after_lock = !val.eq_ignore_ascii_case("false");
            }
            "auto_lock_enabled" => {
                s.auto_lock_enabled = !val.eq_ignore_ascii_case("false");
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
    let existed = dir.exists();
    fs::create_dir_all(dir).map_err(|e| format!("create config dir: {e}"))?;
    #[cfg(unix)]
    if !existed {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    let target = dir.join("appearance.toml");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("appearance.toml.tmp.{}.{seq}", std::process::id()));
    let body = serialize_appearance(s);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&tmp)
        .map_err(|e| format!("create temp config: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("set config permissions: {e}")
            })?;
    }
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
