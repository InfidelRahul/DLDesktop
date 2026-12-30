//! `dl-settings`: multi-page, scrollable, responsive HiDPI Wayland System Settings.
//!
//! Follows the 720-unit desktop blueprint with genuine live-persisted settings
//! in `~/.config/dl/appearance.toml` (synced live via `dl-session` IPC v2):
//! theme mode (`Light`/`Dark`/`Auto`), 8 accent colors, 4 wallpapers,
//! glass opacity slider (`30%–100%`), Liquid Glass blur toggle, UI style
//! (`Desktop`/`Mobile`), Dock auto-hide, reduced motion, high contrast,
//! and live sidebar search filtering.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{DisplayPreset, DisplayScaleOverride, DockPosition, UiStyle};
use dl_kit::sdk::{AccentColor, ColorRgba, ThemeMode};

pub const CONFIG_VERSION: u32 = 5;
const OPACITY_MIN: u8 = 0;
const OPACITY_MAX: u8 = 100;
const BLUR_DEFAULT: u8 = 30;

#[cfg_attr(not(test), allow(dead_code))]
fn sidebar_width(w: u32) -> u32 {
    if w >= 640 {
        200
    } else if w >= 460 {
        164
    } else {
        132
    }
}

fn display_bridge_dir() -> PathBuf {
    if let Ok(dir) = env::var("DL_DISPLAY_BRIDGE_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(xdg) = env::var("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dl");
        }
    }
    PathBuf::from("/tmp/dl-runtime")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HardwareMode {
    width: u32,
    height: u32,
    refresh_hz: u32,
}

fn parse_hardware_modes_text(text: &str) -> Vec<HardwareMode> {
    let mut modes: Vec<HardwareMode> = Vec::new();
    for raw in text.lines() {
        let token = raw.split_whitespace().next().unwrap_or("");
        let (res_part, hz_part) = token.split_once('@').unwrap_or((token, "60"));
        let Some((ws, hs)) = res_part.split_once('x') else {
            continue;
        };
        let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs.parse::<u32>()) else {
            continue;
        };
        if w < 320 || h < 240 {
            continue;
        }
        let hz = hz_part.parse::<u32>().unwrap_or(60).clamp(30, 360);
        if let Some(existing) = modes.iter_mut().find(|m| m.width == w && m.height == h) {
            existing.refresh_hz = existing.refresh_hz.max(hz);
        } else {
            modes.push(HardwareMode {
                width: w,
                height: h,
                refresh_hz: hz,
            });
        }
    }
    modes.sort_by(|a, b| {
        (b.width as u64 * b.height as u64)
            .cmp(&(a.width as u64 * a.height as u64))
            .then_with(|| b.refresh_hz.cmp(&a.refresh_hz))
    });
    modes
}

fn load_hardware_modes(active: HardwareMode) -> Vec<HardwareMode> {
    let modes_path = display_bridge_dir().join("display-modes.txt");
    let mut modes = fs::read_to_string(modes_path)
        .map(|s| parse_hardware_modes_text(&s))
        .unwrap_or_default();
    if active.width >= 320 && active.height >= 240 {
        // Align mode list orientation with the live Wayland physical mode.
        let portrait = active.height >= active.width;
        for m in &mut modes {
            if (m.height >= m.width) != portrait {
                core::mem::swap(&mut m.width, &mut m.height);
            }
        }
        if let Some(existing) = modes
            .iter_mut()
            .find(|m| m.width == active.width && m.height == active.height)
        {
            existing.refresh_hz = existing.refresh_hz.max(active.refresh_hz);
        } else {
            modes.push(active);
        }
        modes.sort_by(|a, b| {
            (b.width as u64 * b.height as u64)
                .cmp(&(a.width as u64 * a.height as u64))
                .then_with(|| b.refresh_hz.cmp(&a.refresh_hz))
        });
        modes.dedup_by(|a, b| a.width == b.width && a.height == b.height);
    }
    modes
}

fn request_hardware_mode_switch(mode: HardwareMode) {
    let bridge = display_bridge_dir();
    if !bridge.is_dir() {
        return;
    }
    let tmp = bridge.join("display-mode.req.tmp");
    let dst = bridge.join("display-mode.req");
    let body = format!("{}x{}\n", mode.width, mode.height);
    if fs::write(&tmp, body).is_ok() {
        let _ = fs::rename(&tmp, &dst);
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
            Self::Auto => {
                // SAFETY: POSIX `time` / `localtime_r` stack calls.
                unsafe {
                    let now = time(core::ptr::null_mut());
                    let mut tm = core::mem::zeroed::<Tm>();
                    if !localtime_r(&now, &mut tm).is_null() {
                        return if (6..19).contains(&tm.tm_hour) {
                            ThemeMode::Light
                        } else {
                            ThemeMode::Dark
                        };
                    }
                }
                ThemeMode::Dark
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    Appearance,
    Display,
    UiStyle,
    Accessibility,
    About,
}

#[cfg_attr(not(test), allow(dead_code))]
impl SettingsPage {
    const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Display,
        Self::UiStyle,
        Self::Accessibility,
        Self::About,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Display => "Display",
            Self::UiStyle => "UI Style",
            Self::Accessibility => "Accessibility",
            Self::About => "About",
        }
    }

    const fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Themes, wallpaper and style",
            Self::Display => "Resolution and UI scaling",
            Self::UiStyle => "Clean desktop or app grid",
            Self::Accessibility => "Motion & contrast options",
            Self::About => "DLDesktop info & licensing",
        }
    }

    const fn search_keywords(self) -> &'static str {
        match self {
            Self::Appearance => "appearance theme light dark auto accent color wallpaper blur opacity transparency glass font icons",
            Self::Display => "display resolution hardware native retina scale hidpi refresh hz",
            Self::UiStyle => "ui style desktop mobile grid dock auto hide workspace",
            Self::Accessibility => "accessibility reduced motion high contrast visual effects",
            Self::About => "about version dldesktop horizon glass dlkit inter jetbrains icons chromium license config",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlSettings {
    pub version: u32,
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
}

impl Default for DlSettings {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme_pref: ThemePref::Dark,
            accent: AccentColor::Blue,
            ui_style: UiStyle::Desktop,
            blur_enabled: true,
            glass_blur_pct: BLUR_DEFAULT,
            glass_opacity_pct: 20,
            dock_position: DockPosition::Bottom,
            wallpaper_id: 0,
            resolution_preset: 0,
            scale_override: 0,
            reduced_motion: false,
            high_contrast: false,
            dock_auto_hide: false,
        }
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
    let ui_style = match s.ui_style {
        UiStyle::Desktop => "desktop",
        UiStyle::Mobile => "mobile",
    };
    format!(
        "version = {}\ntheme = \"{}\"\naccent = \"{}\"\nui_style = \"{}\"\nblur_enabled = {}\nglass_blur_pct = {}\nglass_opacity_pct = {}\ndock_position = \"{}\"\nwallpaper_id = {}\nresolution_preset = {}\nscale_override = {}\nreduced_motion = {}\nhigh_contrast = {}\ndock_auto_hide = {}\n",
        s.version,
        s.theme_pref.as_str(),
        s.accent.as_str(),
        ui_style,
        s.blur_enabled,
        s.glass_blur_pct.min(100),
        s.glass_opacity_pct.clamp(OPACITY_MIN, OPACITY_MAX),
        s.dock_position.as_str(),
        s.wallpaper_id.min(3),
        s.resolution_preset.min(DisplayPreset::MAX_ID),
        s.scale_override.min(DisplayScaleOverride::MAX_ID),
        s.reduced_motion,
        s.high_contrast,
        s.dock_auto_hide
    )
}

pub fn parse_settings(text: &str) -> DlSettings {
    let mut s = DlSettings::default();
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
                    s.version = ver;
                }
            }
            "theme" => {
                s.theme_pref = if val.eq_ignore_ascii_case("light") {
                    ThemePref::Light
                } else if val.eq_ignore_ascii_case("auto") {
                    ThemePref::Auto
                } else {
                    ThemePref::Dark
                };
            }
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
                    s.glass_blur_pct = pct.min(100);
                }
            }
            "glass_opacity_pct" => {
                if let Ok(pct) = val.parse::<u8>() {
                    s.glass_opacity_pct = pct.clamp(OPACITY_MIN, OPACITY_MAX);
                }
            }
            "dock_position" => s.dock_position = DockPosition::from_name(val),
            "wallpaper_id" => {
                if let Ok(id) = val.parse::<u8>() {
                    s.wallpaper_id = id.min(3);
                }
            }
            "resolution_preset" => {
                if let Ok(id) = val.parse::<u8>() {
                    s.resolution_preset = id.min(DisplayPreset::MAX_ID);
                }
            }
            "scale_override" => {
                if let Ok(id) = val.parse::<u8>() {
                    s.scale_override = id.min(DisplayScaleOverride::MAX_ID);
                }
            }
            "reduced_motion" => s.reduced_motion = val.eq_ignore_ascii_case("true"),
            "high_contrast" => s.high_contrast = val.eq_ignore_ascii_case("true"),
            "dock_auto_hide" => s.dock_auto_hide = val.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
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
    let tmp = dir.join("appearance.toml.tmp");
    fs::write(&tmp, serialize_appearance(s)).map_err(|e| format!("write temp config: {e}"))?;
    fs::rename(&tmp, &target).map_err(|e| format!("commit config: {e}"))?;
    Ok(())
}

#[derive(Clone, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
enum HitTarget {
    Nav(SettingsPage),
    Theme(ThemePref),
    Accent(AccentColor),
    Wallpaper(u8),
    HardwareMode(HardwareMode),
    ScaleOverride(u8),
    BlurToggle,
    UiStyle(UiStyle),
    DockPosition(DockPosition),
    DockAutoHide,
    ReducedMotion,
    HighContrast,
    ResetDefaults,
    ApplyChanges,
}

struct SettingsApp {
    config_dir: PathBuf,
    settings: DlSettings,
    page: SettingsPage,
    search_query: String,
    status: String,
    active_hw_mode: HardwareMode,
}

impl SettingsApp {
    fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        Self {
            config_dir,
            settings,
            page: SettingsPage::Appearance,
            search_query: String::new(),
            status: "Live sync ready".into(),
            active_hw_mode: HardwareMode {
                width: 0,
                height: 0,
                refresh_hz: 60,
            },
        }
    }

    fn save(&mut self, msg: &str) {
        self.status = match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => msg.into(),
            Err(err) => err,
        };
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn filtered_pages(&self) -> Vec<SettingsPage> {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return SettingsPage::ALL.to_vec();
        }
        SettingsPage::ALL
            .into_iter()
            .filter(|p| {
                p.label().to_ascii_lowercase().contains(&q)
                    || p.subtitle().to_ascii_lowercase().contains(&q)
                    || p.search_keywords().contains(&q)
            })
            .collect()
    }

    fn apply_hit(&mut self, target: HitTarget) {
        match target {
            HitTarget::Nav(p) => {
                if self.page != p {
                    self.page = p;
                }
            }
            HitTarget::Theme(pref) => {
                self.settings.theme_pref = pref;
                self.save("Saved live");
            }
            HitTarget::Accent(a) => {
                self.settings.accent = a;
                self.save("Saved live");
            }
            HitTarget::Wallpaper(id) => {
                self.settings.wallpaper_id = id.min(3);
                self.save("Wallpaper updated");
            }
            HitTarget::HardwareMode(mode) => {
                // Selecting a native hardware mode resets explicit Retina scale override to Auto
                // so a previous manual scale (e.g. 2.0x) never blocks a resolution change.
                self.settings.resolution_preset = DisplayPreset::Standard720.id();
                self.settings.scale_override = DisplayScaleOverride::Auto.id();
                self.active_hw_mode = mode;
                request_hardware_mode_switch(mode);
                self.save(&format!(
                    "Hardware mode {}x{} requested",
                    mode.width, mode.height
                ));
            }
            HitTarget::ScaleOverride(ov) => {
                self.settings.resolution_preset = DisplayPreset::Standard720.id();
                self.settings.scale_override = ov.min(DisplayScaleOverride::MAX_ID);
                self.save("Retina scale updated");
            }
            HitTarget::BlurToggle => {
                self.settings.blur_enabled = !self.settings.blur_enabled;
                self.save("Saved live");
            }
            HitTarget::UiStyle(style) => {
                self.settings.ui_style = style;
                self.save("Saved live");
            }
            HitTarget::DockPosition(pos) => {
                self.settings.dock_position = pos;
                self.save(&format!("Dock position: {}", pos.as_str()));
            }
            HitTarget::DockAutoHide => {
                self.settings.dock_auto_hide = !self.settings.dock_auto_hide;
                self.save("Saved live");
            }
            HitTarget::ReducedMotion => {
                self.settings.reduced_motion = !self.settings.reduced_motion;
                self.save("Saved live");
            }
            HitTarget::HighContrast => {
                self.settings.high_contrast = !self.settings.high_contrast;
                self.save("Saved live");
            }
            HitTarget::ResetDefaults => {
                self.settings = DlSettings::default();
                self.save("Defaults restored");
            }
            HitTarget::ApplyChanges => {
                self.save("Changes applied");
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsCategory {
    Appearance,
    Display,
    Wallpaper,
    Dock,
    Desktop,
    Windows,
    Workspaces,
    Keyboard,
    MouseTouchpad,
    TouchscreenGestures,
    Sound,
    Network,
    Bluetooth,
    Notifications,
    Accessibility,
    Power,
    Users,
    About,
}

impl SettingsCategory {
    const ALL: [Self; 18] = [
        Self::Appearance,
        Self::Display,
        Self::Wallpaper,
        Self::Dock,
        Self::Desktop,
        Self::Windows,
        Self::Workspaces,
        Self::Keyboard,
        Self::MouseTouchpad,
        Self::TouchscreenGestures,
        Self::Sound,
        Self::Network,
        Self::Bluetooth,
        Self::Notifications,
        Self::Accessibility,
        Self::Power,
        Self::Users,
        Self::About,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Display => "Display",
            Self::Wallpaper => "Wallpaper",
            Self::Dock => "Dock",
            Self::Desktop => "Desktop",
            Self::Windows => "Windows",
            Self::Workspaces => "Workspaces",
            Self::Keyboard => "Keyboard",
            Self::MouseTouchpad => "Mouse & Touchpad",
            Self::TouchscreenGestures => "Touch & Gestures",
            Self::Sound => "Sound",
            Self::Network => "Network",
            Self::Bluetooth => "Bluetooth",
            Self::Notifications => "Notifications",
            Self::Accessibility => "Accessibility",
            Self::Power => "Power",
            Self::Users => "Users",
            Self::About => "About",
        }
    }

    const fn icon(self) -> dl_kit::sdk::icons::IconName {
        use dl_kit::sdk::icons::IconName;
        match self {
            Self::Appearance => IconName::ColorProfile,
            Self::Display => IconName::Display,
            Self::Wallpaper => IconName::ImageFile,
            Self::Dock => IconName::ApplicationGrid,
            Self::Desktop => IconName::Desktop,
            Self::Windows => IconName::Window,
            Self::Workspaces => IconName::WindowOverview,
            Self::Keyboard => IconName::Keyboard,
            Self::MouseTouchpad => IconName::SettingsSliders,
            Self::TouchscreenGestures => IconName::Device,
            Self::Sound => IconName::VolumeUp,
            Self::Network => IconName::Wifi,
            Self::Bluetooth => IconName::Bluetooth,
            Self::Notifications => IconName::NotificationBell,
            Self::Accessibility => IconName::Accessibility,
            Self::Power => IconName::Power,
            Self::Users => IconName::User,
            Self::About => IconName::Information,
        }
    }

    fn backend_boundary_note(self, caps: &dl_kit::sdk::services::ServiceCapabilities) -> String {
        let state = |ok: bool, svc: &str| {
            if ok {
                format!("Connected via {svc}")
            } else {
                format!("Integration boundary: {svc} not detected on this host")
            }
        };
        match self {
            Self::Appearance | Self::Wallpaper => {
                "Persisted live in ~/.config/dl/appearance.toml and synced to dl-compositor."
                    .into()
            }
            Self::Display => {
                "Live hardware modes & HiDPI scale_120 routed via $DL_DISPLAY_BRIDGE_DIR.".into()
            }
            Self::Dock | Self::Desktop => {
                "Persisted live in ~/.config/dl/appearance.toml (UI Style & Dock auto-hide)."
                    .into()
            }
            Self::Windows | Self::Workspaces => {
                "Managed directly by dl-compositor (Smithay floating WM & workspaces).".into()
            }
            Self::Keyboard | Self::MouseTouchpad | Self::TouchscreenGestures => {
                "Input routed through libinput/XKB & GestureArbiter; per-device tuning UI awaits daemon."
                    .into()
            }
            Self::Sound => state(caps.audio, "PipeWire / audio service"),
            Self::Network => state(caps.network, "NetworkManager / nmcli"),
            Self::Bluetooth => state(caps.bluetooth, "BlueZ / bluetoothctl"),
            Self::Notifications => state(caps.notifications, "org.freedesktop.Notifications"),
            Self::Accessibility => format!(
                "Motion & contrast persisted live; {}",
                state(caps.at_spi_bus, "AT-SPI2 DBus bridge")
            ),
            Self::Power => state(caps.power, "UPower / sysfs power_supply"),
            Self::Users => {
                "User accounts managed by standard Linux host tools (passwd / polkit).".into()
            }
            Self::About => "DLDesktop v0.2.0 — Horizon Glass / DLKit / Smithay 0.7.".into(),
        }
    }

    const fn mapped_page(self) -> Option<SettingsPage> {
        match self {
            Self::Appearance | Self::Wallpaper => Some(SettingsPage::Appearance),
            Self::Display => Some(SettingsPage::Display),
            Self::Dock | Self::Desktop => Some(SettingsPage::UiStyle),
            Self::Accessibility => Some(SettingsPage::Accessibility),
            Self::About => Some(SettingsPage::About),
            _ => None,
        }
    }
}

struct SettingsRuntimeApp {
    shared: std::rc::Rc<std::cell::RefCell<SettingsApp>>,
    selected_category: std::rc::Rc<std::cell::Cell<SettingsCategory>>,
    window_id: Option<dl_kit::sdk::app::WindowId>,
    sidebar_node: Option<dl_kit::sdk::app::NodeId>,
    heading_node: Option<dl_kit::sdk::app::NodeId>,
    detail_node: Option<dl_kit::sdk::app::NodeId>,
    theme_node: Option<dl_kit::sdk::app::NodeId>,
    ui_style_node: Option<dl_kit::sdk::app::NodeId>,
    blur_node: Option<dl_kit::sdk::app::NodeId>,
    blur_pct_node: Option<dl_kit::sdk::app::NodeId>,
    dock_pos_node: Option<dl_kit::sdk::app::NodeId>,
    dock_hide_node: Option<dl_kit::sdk::app::NodeId>,
    motion_node: Option<dl_kit::sdk::app::NodeId>,
    contrast_node: Option<dl_kit::sdk::app::NodeId>,
    opacity_node: Option<dl_kit::sdk::app::NodeId>,
    caps_node: Option<dl_kit::sdk::app::NodeId>,
    status_node: Option<dl_kit::sdk::app::NodeId>,
}

impl SettingsRuntimeApp {
    fn new(config_dir: PathBuf) -> Self {
        Self {
            shared: std::rc::Rc::new(std::cell::RefCell::new(SettingsApp::new(config_dir))),
            selected_category: std::rc::Rc::new(std::cell::Cell::new(SettingsCategory::Appearance)),
            window_id: None,
            sidebar_node: None,
            heading_node: None,
            detail_node: None,
            theme_node: None,
            ui_style_node: None,
            blur_node: None,
            blur_pct_node: None,
            dock_pos_node: None,
            dock_hide_node: None,
            motion_node: None,
            contrast_node: None,
            opacity_node: None,
            caps_node: None,
            status_node: None,
        }
    }

    fn format_capabilities_summary(caps: &dl_kit::sdk::services::ServiceCapabilities) -> String {
        let flag = |b: bool| if b { "ready" } else { "unavailable" };
        format!(
            "Services: net={} · bt={} · power={} · audio={} · clip={} · print={} · at-spi={}",
            flag(caps.network),
            flag(caps.bluetooth),
            flag(caps.power),
            flag(caps.audio),
            flag(caps.clipboard),
            flag(caps.print),
            flag(caps.at_spi_bus),
        )
    }

    fn sync_ui(&mut self, ctx: &mut dl_kit::sdk::app::AppContext) {
        use dl_kit::sdk::app::DirtyFlags;
        use dl_kit::sdk::components::*;
        let Some(wid) = self.window_id else { return };
        let selected_cat = self.selected_category.get();
        let (
            nav_items,
            active_page,
            heading,
            detail,
            theme_idx,
            style_idx,
            blur,
            blur_frac,
            dock_pos_idx,
            dock_hide,
            motion,
            contrast,
            op_frac,
            status,
        ) = {
            let app = self.shared.borrow();
            let q = app.search_query.trim().to_ascii_lowercase();
            let nav_items: Vec<NavEntry> = SettingsCategory::ALL
                .into_iter()
                .filter(|c| q.is_empty() || c.label().to_ascii_lowercase().contains(&q))
                .map(|c| NavEntry {
                    id: c as u32,
                    label: c.label().into(),
                    icon: c.icon(),
                    badge: 0,
                })
                .collect();
            let active_page = selected_cat as u32;
            let heading = selected_cat.label().to_owned();
            let detail = selected_cat.backend_boundary_note(&ctx.services.capabilities);
            let theme_idx = match app.settings.theme_pref {
                ThemePref::Light => 0,
                ThemePref::Dark => 1,
                ThemePref::Auto => 2,
            };
            let style_idx = match app.settings.ui_style {
                UiStyle::Desktop => 0,
                UiStyle::Mobile => 1,
            };
            let op_frac = ((app.settings.glass_opacity_pct as f32 - OPACITY_MIN as f32)
                / (OPACITY_MAX - OPACITY_MIN).max(1) as f32)
                .clamp(0.0, 1.0);
            let blur_frac = (app.settings.glass_blur_pct as f32 / 100.0).clamp(0.0, 1.0);
            let dock_pos_idx = app.settings.dock_position.to_u8() as usize;
            (
                nav_items,
                active_page,
                heading,
                detail,
                theme_idx,
                style_idx,
                app.settings.blur_enabled,
                blur_frac,
                dock_pos_idx,
                app.settings.dock_auto_hide,
                app.settings.reduced_motion,
                app.settings.high_contrast,
                op_frac,
                app.status.clone(),
            )
        };
        let summary = Self::format_capabilities_summary(&ctx.services.capabilities);
        if let Some(win) = ctx.window_mut(wid) {
            if let Some(sb) = self.sidebar_node {
                let _ = win.tree.update::<SidebarNavComponent, _>(
                    sb,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.items = nav_items;
                        c.active_id = active_page;
                    },
                );
            }
            if let Some(hd) = self.heading_node {
                let _ = win.tree.update::<LabelComponent, _>(
                    hd,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.text = heading;
                    },
                );
            }
            if let Some(dt) = self.detail_node {
                let _ = win.tree.update::<LabelComponent, _>(
                    dt,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.text = detail;
                    },
                );
            }
            if let Some(th) = self.theme_node {
                let _ = win.tree.update::<SegmentedControlComponent, _>(
                    th,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.active = theme_idx;
                    },
                );
            }
            if let Some(us) = self.ui_style_node {
                let _ = win.tree.update::<SegmentedControlComponent, _>(
                    us,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.active = style_idx;
                    },
                );
            }
            if let Some(n) = self.blur_node {
                let _ = win.tree.update::<SwitchComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.checked = blur;
                    },
                );
            }
            if let Some(n) = self.dock_hide_node {
                let _ = win.tree.update::<SwitchComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.checked = dock_hide;
                    },
                );
            }
            if let Some(n) = self.motion_node {
                let _ = win.tree.update::<SwitchComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.checked = motion;
                    },
                );
            }
            if let Some(n) = self.contrast_node {
                let _ = win.tree.update::<SwitchComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.checked = contrast;
                    },
                );
            }
            if let Some(n) = self.opacity_node {
                let _ = win.tree.update::<SliderComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.value = op_frac;
                    },
                );
            }
            if let Some(n) = self.blur_pct_node {
                let _ = win.tree.update::<SliderComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.value = blur_frac;
                    },
                );
            }
            if let Some(n) = self.dock_pos_node {
                let _ = win.tree.update::<SegmentedControlComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.active = dock_pos_idx;
                    },
                );
            }
            if let Some(n) = self.status_node {
                let _ = win.tree.update::<LabelComponent, _>(
                    n,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.text = status;
                    },
                );
            }
            if let Some(cn) = self.caps_node {
                let _ = win.tree.update::<LabelComponent, _>(
                    cn,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.text = summary;
                    },
                );
            }
            win.mark_dirty();
        }
    }
}

impl dl_kit::sdk::app::Application for SettingsRuntimeApp {
    fn on_startup(&mut self, ctx: &mut dl_kit::sdk::app::AppContext) {
        use dl_kit::sdk::app::{
            mount_root, CommandDescriptor, MenuBarModel, MenuModel, MenuNode, UiNode, WindowOptions,
        };
        use dl_kit::sdk::components::*;
        use dl_kit::sdk::layout::InsetsPx;
        use dl_kit::sdk::layout::LengthSpec;
        ctx.commands.register_descriptor(
            CommandDescriptor::new("settings.apply", "Apply Changes").category("Settings"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("settings.reset", "Reset Defaults").category("Settings"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("settings.toggle_blur", "Toggle Glass Blur").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new(
                "settings.refresh_capabilities",
                "Refresh System Capabilities",
            )
            .category("System"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("settings.toggle_wifi", "Toggle Wi-Fi").category("Network"),
        );
        ctx.menu_bar = MenuBarModel::new().add_menu(
            MenuModel::new("Settings")
                .push(MenuNode::action("settings.apply"))
                .push(MenuNode::action("settings.toggle_blur"))
                .push(MenuNode::action("settings.refresh_capabilities"))
                .push(MenuNode::action("settings.toggle_wifi"))
                .separator()
                .push(MenuNode::action("settings.reset")),
        );
        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.settings".into(),
            title: "Settings".into(),
            initial_size: dl_kit::sdk::Size::new(760, 560),
            min_size: dl_kit::sdk::Size::new(360, 320),
            restore_key: Some("settings-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);

        let sh_search = std::rc::Rc::clone(&self.shared);
        let mut search = TextFieldComponent::search("Search settings...");
        search.on_change = Some(Box::new(move |q| {
            sh_search.borrow_mut().search_query = q.to_owned();
        }));

        let sh_nav = std::rc::Rc::clone(&self.shared);
        let sel_cat = std::rc::Rc::clone(&self.selected_category);
        let mut sidebar = SidebarNavComponent::new(Vec::new(), 0);
        sidebar.on_select = Some(Box::new(move |id| {
            if let Some(cat) = SettingsCategory::ALL.into_iter().find(|c| *c as u32 == id) {
                sel_cat.set(cat);
                if let Some(p) = cat.mapped_page() {
                    sh_nav.borrow_mut().apply_hit(HitTarget::Nav(p));
                }
            }
        }));

        let sh_theme = std::rc::Rc::clone(&self.shared);
        let theme_seg =
            SegmentedControlComponent::new(vec!["Light".into(), "Dark".into(), "Auto".into()], 1)
                .on_change(move |idx| {
                    let pref = match idx {
                        0 => ThemePref::Light,
                        1 => ThemePref::Dark,
                        _ => ThemePref::Auto,
                    };
                    sh_theme.borrow_mut().apply_hit(HitTarget::Theme(pref));
                });

        let sh_style = std::rc::Rc::clone(&self.shared);
        let style_seg = SegmentedControlComponent::new(vec!["Desktop".into(), "Mobile".into()], 0)
            .on_change(move |idx| {
                let st = if idx == 0 {
                    UiStyle::Desktop
                } else {
                    UiStyle::Mobile
                };
                sh_style.borrow_mut().apply_hit(HitTarget::UiStyle(st));
            });

        let sh_accent = std::rc::Rc::clone(&self.shared);
        let accent_palette: Vec<ColorRgba> = AccentColor::ALL
            .into_iter()
            .map(|a| a.color(ThemeMode::Dark))
            .collect();
        let mut accent_well = ColorWellComponent::new("Accent Color", accent_palette);
        accent_well.on_change = Some(Box::new(move |col| {
            if let Some(ac) = AccentColor::ALL
                .into_iter()
                .find(|a| a.color(ThemeMode::Dark) == col)
            {
                sh_accent.borrow_mut().apply_hit(HitTarget::Accent(ac));
            }
        }));

        let sh_blur = std::rc::Rc::clone(&self.shared);
        let blur_sw = SwitchComponent::new(
            "Blur Behind Windows",
            self.shared.borrow().settings.blur_enabled,
        )
        .on_change(move |_| sh_blur.borrow_mut().apply_hit(HitTarget::BlurToggle));
        let sh_dock = std::rc::Rc::clone(&self.shared);
        let dock_sw = SwitchComponent::new(
            "Dock Auto-Hide",
            self.shared.borrow().settings.dock_auto_hide,
        )
        .on_change(move |_| sh_dock.borrow_mut().apply_hit(HitTarget::DockAutoHide));
        let sh_mot = std::rc::Rc::clone(&self.shared);
        let motion_sw = SwitchComponent::new(
            "Reduce Motion",
            self.shared.borrow().settings.reduced_motion,
        )
        .on_change(move |_| sh_mot.borrow_mut().apply_hit(HitTarget::ReducedMotion));
        let sh_hc = std::rc::Rc::clone(&self.shared);
        let hc_sw =
            SwitchComponent::new("High Contrast", self.shared.borrow().settings.high_contrast)
                .on_change(move |_| sh_hc.borrow_mut().apply_hit(HitTarget::HighContrast));

        let sh_op = std::rc::Rc::clone(&self.shared);
        let mut op_slider = SliderComponent::new("Material Opacity", 0.20);
        op_slider.on_change = Some(Box::new(move |frac| {
            let pct = (OPACITY_MIN as f32
                + frac.clamp(0.0, 1.0) * (OPACITY_MAX - OPACITY_MIN) as f32)
                .round() as u8;
            let mut app = sh_op.borrow_mut();
            app.settings.glass_opacity_pct = pct;
            app.save("Opacity updated");
        }));
        let sh_bl = std::rc::Rc::clone(&self.shared);
        let mut blur_slider = SliderComponent::new("Background Blur", 0.30);
        blur_slider.on_change = Some(Box::new(move |frac| {
            let pct = (frac.clamp(0.0, 1.0) * 100.0).round() as u8;
            let mut app = sh_bl.borrow_mut();
            app.settings.glass_blur_pct = pct;
            app.save("Blur updated");
        }));
        let sh_dp = std::rc::Rc::clone(&self.shared);
        let mut dock_pos_seg = SegmentedControlComponent::new(
            vec!["Bottom".into(), "Left".into(), "Right".into()],
            self.shared.borrow().settings.dock_position.to_u8() as usize,
        );
        dock_pos_seg.on_change = Some(Box::new(move |idx| {
            sh_dp
                .borrow_mut()
                .apply_hit(HitTarget::DockPosition(DockPosition::from_u8(idx as u8)));
        }));

        let modes = load_hardware_modes(self.shared.borrow().active_hw_mode);
        let mode_labels: Vec<String> = modes
            .iter()
            .map(|m| format!("{}x{} @ {}Hz", m.width, m.height, m.refresh_hz))
            .collect();
        let sh_mode = std::rc::Rc::clone(&self.shared);
        let mut mode_sel = SelectComponent::new("Display Mode", mode_labels, 0);
        mode_sel.on_change = Some(Box::new(move |idx| {
            if let Some(&m) = modes.get(idx) {
                sh_mode.borrow_mut().apply_hit(HitTarget::HardwareMode(m));
            }
        }));

        if let Some(win) = ctx.window_mut(wid) {
            let _ = mount_root(
                &mut win.tree,
                UiNode::new(
                    StackComponent::row(12)
                        .padding(InsetsPx::all(12))
                        .specs(vec![LengthSpec::Fixed(200), LengthSpec::Grow(1.0)]),
                )
                .key("settings-root")
                .child(
                    UiNode::new(
                        StackComponent::column(8)
                            .specs(vec![LengthSpec::Hug, LengthSpec::Grow(1.0)]),
                    )
                    .child(UiNode::new(search).key("search"))
                    .child(UiNode::new(sidebar).key("sidebar")),
                )
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(ScrollContainerComponent::new()).child(
                            UiNode::new(StackComponent::column(10).padding(InsetsPx::all(10)))
                                .child(
                                    UiNode::new(LabelComponent::heading("Appearance", 16.0))
                                        .key("heading"),
                                )
                                .child(
                                    UiNode::new(LabelComponent::muted(
                                        "Persisted live in ~/.config/dl/appearance.toml",
                                    ))
                                    .key("category_detail"),
                                )
                                .child(UiNode::new(theme_seg).key("theme_seg"))
                                .child(UiNode::new(style_seg).key("style_seg"))
                                .child(UiNode::new(accent_well).key("accent_well"))
                                .child(UiNode::new(blur_sw).key("blur_switch"))
                                .child(UiNode::new(blur_slider).key("blur_slider"))
                                .child(UiNode::new(op_slider).key("opacity_slider"))
                                .child(
                                    UiNode::new(LabelComponent::muted(
                                        "Dock Position (Personalization → Desktop)",
                                    ))
                                    .key("dock_pos_label"),
                                )
                                .child(UiNode::new(dock_pos_seg).key("dock_position_seg"))
                                .child(UiNode::new(dock_sw).key("dock_switch"))
                                .child(UiNode::new(motion_sw).key("motion_switch"))
                                .child(UiNode::new(hc_sw).key("contrast_switch"))
                                .child(UiNode::new(mode_sel).key("mode_select"))
                                .child(UiNode::new(DividerComponent::horizontal()))
                                .child(
                                    UiNode::new(LabelComponent::muted("Probing services..."))
                                        .key("caps_summary"),
                                )
                                .child(
                                    UiNode::new(StackComponent::row(8))
                                        .child(UiNode::new(
                                            ButtonComponent::new("Probe Services")
                                                .command("settings.refresh_capabilities"),
                                        ))
                                        .child(UiNode::new(
                                            ButtonComponent::new("Reset Defaults")
                                                .command("settings.reset"),
                                        ))
                                        .child(UiNode::new(
                                            ButtonComponent::primary("Apply Changes")
                                                .command("settings.apply"),
                                        )),
                                )
                                .child(
                                    UiNode::new(LabelComponent::muted("Live sync ready"))
                                        .key("status"),
                                ),
                        ),
                    ),
                ),
            );
            self.sidebar_node = win.tree.find_by_key("sidebar");
            self.heading_node = win.tree.find_by_key("heading");
            self.detail_node = win.tree.find_by_key("category_detail");
            self.theme_node = win.tree.find_by_key("theme_seg");
            self.ui_style_node = win.tree.find_by_key("style_seg");
            self.blur_node = win.tree.find_by_key("blur_switch");
            self.blur_pct_node = win.tree.find_by_key("blur_slider");
            self.dock_pos_node = win.tree.find_by_key("dock_position_seg");
            self.dock_hide_node = win.tree.find_by_key("dock_switch");
            self.motion_node = win.tree.find_by_key("motion_switch");
            self.contrast_node = win.tree.find_by_key("contrast_switch");
            self.opacity_node = win.tree.find_by_key("opacity_slider");
            self.caps_node = win.tree.find_by_key("caps_summary");
            self.status_node = win.tree.find_by_key("status");
        }
        self.sync_ui(ctx);
    }

    fn on_command(
        &mut self,
        ctx: &mut dl_kit::sdk::app::AppContext,
        _: dl_kit::sdk::app::WindowId,
        cmd: &dl_kit::sdk::app::CommandId,
    ) -> bool {
        let handled = match cmd.as_str() {
            "settings.apply" => {
                self.shared.borrow_mut().apply_hit(HitTarget::ApplyChanges);
                true
            }
            "settings.reset" => {
                self.shared.borrow_mut().apply_hit(HitTarget::ResetDefaults);
                true
            }
            "settings.toggle_blur" => {
                self.shared.borrow_mut().apply_hit(HitTarget::BlurToggle);
                true
            }
            "settings.refresh_capabilities" => {
                ctx.services.capabilities =
                    dl_platform_linux::services::probe_service_capabilities();
                self.shared.borrow_mut().status = "Refreshed platform capabilities".into();
                true
            }
            "settings.toggle_wifi" => {
                let res = ctx
                    .services
                    .network
                    .status()
                    .and_then(|st| ctx.services.network.set_wifi_enabled(!st.wifi_enabled));
                self.shared.borrow_mut().status = match res {
                    Ok(()) => "Wi-Fi toggled".into(),
                    Err(e) => format!("Wi-Fi unavailable: {e}"),
                };
                true
            }
            _ => false,
        };
        if handled {
            self.sync_ui(ctx);
        }
        handled
    }
}

fn main() {
    let runtime = dl_kit::sdk::app::AppRuntime::new(
        SettingsRuntimeApp::new(default_config_dir()),
        dl_kit::sdk::app::AppConfig {
            app_id: "org.dl.settings".into(),
            name: "Settings".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        dl_kit::sdk::app::Environment::default(),
        dl_platform_linux::services::linux_service_registry(),
    );
    if let Err(err) = dl_kit::sdk::run_application(runtime, None) {
        eprintln!("dl-settings: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_v2_config_and_recovers_from_invalid() {
        let dir = env::temp_dir().join(format!("dl_settings_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let desired = DlSettings {
            version: CONFIG_VERSION,
            theme_pref: ThemePref::Auto,
            accent: AccentColor::Purple,
            ui_style: UiStyle::Mobile,
            blur_enabled: false,
            glass_blur_pct: 45,
            glass_opacity_pct: 55,
            dock_position: DockPosition::Left,
            wallpaper_id: 2,
            resolution_preset: 3,
            scale_override: 5,
            reduced_motion: true,
            high_contrast: false,
            dock_auto_hide: true,
        };
        save_settings_atomic(&dir, &desired).unwrap();
        assert_eq!(load_settings(&dir), desired);
        assert!(!dir.join("appearance.toml.tmp").exists());

        fs::write(dir.join("appearance.toml"), "garbage===not-valid\n").unwrap();
        assert_eq!(load_settings(&dir), DlSettings::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multipage_controls_stay_in_bounds_and_persist_changes() {
        let dir = env::temp_dir().join(format!("dl_settings_ui_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let h = dl_kit::sdk::app::TestHarness::new(
            SettingsRuntimeApp::new(dir.clone()),
            dl_kit::sdk::Size::new(640, 260),
        );
        let wid = h.runtime.ctx.active_window().unwrap();
        let win = h.runtime.ctx.window(wid).unwrap();
        let sidebar = win
            .tree
            .bounds(win.tree.find_by_key("sidebar").unwrap())
            .unwrap();
        assert!(sidebar.x >= 0 && sidebar.right() <= 640);
        assert!(win.tree.find_by_key("blur_switch").is_some());
        assert!(win.tree.find_by_key("status").is_some());

        let mut app = SettingsApp::new(dir.clone());
        app.apply_hit(HitTarget::Nav(SettingsPage::UiStyle));
        app.apply_hit(HitTarget::UiStyle(UiStyle::Mobile));
        assert_eq!(load_settings(&dir).ui_style, UiStyle::Mobile);
        app.apply_hit(HitTarget::Nav(SettingsPage::Appearance));
        app.apply_hit(HitTarget::Accent(AccentColor::Teal));
        app.apply_hit(HitTarget::Wallpaper(3));
        app.apply_hit(HitTarget::BlurToggle);
        let saved = load_settings(&dir);
        assert_eq!(saved.accent, AccentColor::Teal);
        assert_eq!(saved.wallpaper_id, 3);
        assert!(!saved.blur_enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wide_desktop_slider_and_search_work() {
        use dl_kit::sdk::events::{Modifiers, PointerButton, PointerKind, UiEvent};
        use dl_kit::sdk::{Point, Size};
        let dir = env::temp_dir().join(format!("dl_settings_wide_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut h = dl_kit::sdk::app::TestHarness::new(
            SettingsRuntimeApp::new(dir.clone()),
            Size::new(1180, 524),
        );
        let wid = h.runtime.ctx.active_window().unwrap();
        let sl = {
            let win = h.runtime.ctx.window(wid).unwrap();
            let id = win.tree.find_by_key("opacity_slider").unwrap();
            win.tree.bounds(id).expect("opacity slider laid out")
        };
        let cy = sl.y + sl.height as i32 / 2;
        h.send(UiEvent::PointerDown {
            pos: Point {
                x: sl.right() - 1,
                y: cy,
            },
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
        h.send(UiEvent::PointerUp {
            pos: Point {
                x: sl.right() - 1,
                y: cy,
            },
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::default(),
        });
        assert_eq!(load_settings(&dir).glass_opacity_pct, OPACITY_MAX);

        h.send(UiEvent::PointerDown {
            pos: Point { x: sl.x + 1, y: cy },
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
        h.send(UiEvent::PointerUp {
            pos: Point { x: sl.x + 1, y: cy },
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::default(),
        });
        assert_eq!(load_settings(&dir).glass_opacity_pct, OPACITY_MIN);

        let mut app = SettingsApp::new(dir.clone());
        app.search_query = "contrast".into();
        assert_eq!(app.filtered_pages(), vec![SettingsPage::Accessibility]);
        app.search_query.clear();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn touch_tap_inside_content_activates_controls() {
        use dl_kit::sdk::events::UiEvent;
        use dl_kit::sdk::{Point, Size};
        let dir = env::temp_dir().join(format!("dl_settings_touch_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut h = dl_kit::sdk::app::TestHarness::new(
            SettingsRuntimeApp::new(dir.clone()),
            Size::new(1180, 524),
        );
        let wid = h.runtime.ctx.active_window().unwrap();
        let (blur_id, blur_rect) = {
            let win = h.runtime.ctx.window(wid).unwrap();
            let id = win.tree.find_by_key("blur_switch").unwrap();
            (id, win.tree.bounds(id).expect("blur_switch bounds"))
        };
        let p = Point {
            x: blur_rect.x + blur_rect.width as i32 / 2,
            y: blur_rect.y + 10,
        };
        let hit_at_p = h.runtime.ctx.window(wid).unwrap().tree.hit_test(p);
        let before = load_settings(&dir).blur_enabled;
        h.send(UiEvent::TouchDown { slot: 0, pos: p });
        h.send(UiEvent::TouchUp { slot: 0, pos: p });
        assert!(
            blur_rect.height >= 36,
            "blur_switch must keep full touch height: {blur_rect:?}"
        );
        assert_ne!(
            load_settings(&dir).blur_enabled,
            before,
            "touch tap must toggle blur_enabled (blur_id={blur_id:?} blur_rect={blur_rect:?} p={p:?} hit_at_p={hit_at_p:?})"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn portrait_settings_content_stays_within_viewport() {
        for (w, h) in [(662u32, 900u32), (420, 700)] {
            let dir = env::temp_dir().join(format!("dl_settings_port_{w}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            let harness = dl_kit::sdk::app::TestHarness::new(
                SettingsRuntimeApp::new(dir.clone()),
                dl_kit::sdk::Size::new(w, h),
            );
            let wid = harness.runtime.ctx.active_window().unwrap();
            let win = harness.runtime.ctx.window(wid).unwrap();
            let sidebar = win
                .tree
                .bounds(win.tree.find_by_key("sidebar").unwrap())
                .unwrap();
            let blur_r = win
                .tree
                .bounds(win.tree.find_by_key("blur_switch").unwrap())
                .unwrap();
            assert!(
                sidebar.x >= 0 && sidebar.width >= 150 && sidebar.right() <= w as i32,
                "sidebar out of bounds at {w}x{h}: {sidebar:?}"
            );
            assert!(
                blur_r.x >= sidebar.right() && blur_r.right() <= w as i32,
                "content control overlaps sidebar or clips at {w}x{h}: blur={blur_r:?} sidebar={sidebar:?}"
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn hardware_mode_resets_scale_override_and_parses_real_modes() {
        let dir = env::temp_dir().join(format!("dl_settings_hw_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let parsed =
            parse_hardware_modes_text("3168x1440@144 1\n2376x1080@120 2\n3168x1440@60 3\n");
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            (parsed[0].width, parsed[0].height, parsed[0].refresh_hz),
            (3168, 1440, 144)
        );
        assert_eq!(
            (parsed[1].width, parsed[1].height, parsed[1].refresh_hz),
            (2376, 1080, 120)
        );

        assert_eq!(sidebar_width(760), 200);
        let mut app = SettingsApp::new(dir.clone());
        app.apply_hit(HitTarget::ScaleOverride(
            DisplayScaleOverride::Scale200.id(),
        ));
        assert_eq!(
            load_settings(&dir).scale_override,
            DisplayScaleOverride::Scale200.id()
        );

        // Switching hardware mode MUST reset scale_override back to Auto (0).
        app.apply_hit(HitTarget::HardwareMode(parsed[1]));
        let saved = load_settings(&dir);
        assert_eq!(saved.scale_override, DisplayScaleOverride::Auto.id());
        assert_eq!(saved.resolution_preset, DisplayPreset::Standard720.id());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retained_settings_runtime_toggles_blur_via_command() {
        use dl_kit::sdk::app::Application;
        let dir = env::temp_dir().join(format!("dl_settings_rt_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut h = dl_kit::sdk::app::TestHarness::new(
            SettingsRuntimeApp::new(dir.clone()),
            dl_kit::sdk::Size::new(760, 560),
        );
        let wid = h.runtime.ctx.active_window().unwrap();
        {
            let win = h.runtime.ctx.window(wid).unwrap();
            assert!(win.tree.find_by_key("sidebar").is_some());
            assert!(win.tree.find_by_key("search").is_some());
            assert!(win.tree.find_by_key("blur_switch").is_some());
            assert!(win.tree.find_by_key("theme_seg").is_some());
            assert!(win.tree.find_by_key("status").is_some());
        }
        let before = load_settings(&dir).blur_enabled;
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &dl_kit::sdk::app::CommandId::new("settings.toggle_blur")
        ));
        assert_ne!(load_settings(&dir).blur_enabled, before);
        assert!(!h.render().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
