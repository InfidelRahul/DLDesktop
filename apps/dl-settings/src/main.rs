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

use dl_core::{
    AccentColor, ColorRgba, DesignTokens, DisplayPreset, DisplayScaleOverride, Point, Rect,
    ThemeMode, UiStyle,
};
use dl_ui::wayland_app::{AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

pub const CONFIG_VERSION: u32 = 4;
const FOOTER_H: u32 = 44;
const OPACITY_MIN: u8 = 10;
const OPACITY_MAX: u8 = 100;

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
        let token = raw.trim().split_whitespace().next().unwrap_or("");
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

const WALLPAPER_NAMES: [&str; 4] = ["Golden", "Alpine", "Nebula", "Azure"];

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

    const fn short_label(self) -> &'static str {
        match self {
            Self::Appearance => "Style",
            Self::Display => "Display",
            Self::UiStyle => "Mode",
            Self::Accessibility => "Access",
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

    const fn icon(self) -> BootstrapIcon {
        match self {
            Self::Appearance => BootstrapIcon::Palette,
            Self::Display => BootstrapIcon::Display,
            Self::UiStyle => BootstrapIcon::Layers,
            Self::Accessibility => BootstrapIcon::Eye,
            Self::About => BootstrapIcon::Cpu,
        }
    }

    const fn badge_color(self) -> ColorRgba {
        match self {
            Self::Appearance => ColorRgba::rgb(52, 132, 248),
            Self::Display => ColorRgba::rgb(28, 168, 224),
            Self::UiStyle => ColorRgba::rgb(132, 92, 242),
            Self::Accessibility => ColorRgba::rgb(246, 152, 42),
            Self::About => ColorRgba::rgb(24, 178, 152),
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
    pub glass_opacity_pct: u8,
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
            glass_opacity_pct: 30,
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
        "version = {}\ntheme = \"{}\"\naccent = \"{}\"\nui_style = \"{}\"\nblur_enabled = {}\nglass_opacity_pct = {}\nwallpaper_id = {}\nresolution_preset = {}\nscale_override = {}\nreduced_motion = {}\nhigh_contrast = {}\ndock_auto_hide = {}\n",
        s.version,
        s.theme_pref.as_str(),
        s.accent.as_str(),
        ui_style,
        s.blur_enabled,
        s.glass_opacity_pct.clamp(OPACITY_MIN, OPACITY_MAX),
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
            "glass_opacity_pct" => {
                if let Ok(pct) = val.parse::<u8>() {
                    s.glass_opacity_pct = pct.clamp(OPACITY_MIN, OPACITY_MAX);
                }
            }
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
enum HitTarget {
    Nav(SettingsPage),
    SearchBox,
    Theme(ThemePref),
    Accent(AccentColor),
    Wallpaper(u8),
    HardwareMode(HardwareMode),
    ScaleOverride(u8),
    BlurToggle,
    UiStyle(UiStyle),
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
    search_focused: bool,
    scroll_y: i32,
    max_scroll: i32,
    drag: Option<(i32, i32, i32, bool)>,
    slider_rect: Option<Rect>,
    slider_dragging: bool,
    status: String,
    logical_w: u32,
    logical_h: u32,
    scale: i32,
    active_hw_mode: HardwareMode,
    hit_targets: Vec<(Rect, HitTarget)>,
}

impl SettingsApp {
    fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        Self {
            config_dir,
            settings,
            page: SettingsPage::Appearance,
            search_query: String::new(),
            search_focused: false,
            scroll_y: 0,
            max_scroll: 0,
            drag: None,
            slider_rect: None,
            slider_dragging: false,
            status: "Live sync ready".into(),
            logical_w: 715,
            logical_h: 620,
            scale: 1,
            active_hw_mode: HardwareMode {
                width: 0,
                height: 0,
                refresh_hz: 60,
            },
            hit_targets: Vec::new(),
        }
    }

    fn save(&mut self, msg: &str) {
        self.status = match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => msg.into(),
            Err(err) => err,
        };
    }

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

    fn update_opacity_from_x(&mut self, x: i32, commit: bool) -> bool {
        let Some(sr) = self.slider_rect else {
            return false;
        };
        let t = ((x - sr.x) as f32 / sr.width.max(1) as f32).clamp(0.0, 1.0);
        let pct = (OPACITY_MIN as f32 + t * (OPACITY_MAX - OPACITY_MIN) as f32).round() as u8;
        let changed = pct != self.settings.glass_opacity_pct;
        self.settings.glass_opacity_pct = pct;
        if commit {
            self.save("Opacity updated");
        }
        changed || commit
    }

    fn apply_hit(&mut self, target: HitTarget) {
        self.search_focused = false;
        match target {
            HitTarget::Nav(p) => {
                if self.page != p {
                    self.page = p;
                    self.scroll_y = 0;
                }
            }
            HitTarget::SearchBox => {
                self.search_focused = true;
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

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        let p = Point { x, y };
        if let Some((_, target)) = self
            .hit_targets
            .iter()
            .rev()
            .find(|(r, _)| r.contains(p))
            .cloned()
        {
            self.apply_hit(target);
            return true;
        }
        if self.search_focused {
            self.search_focused = false;
            return true;
        }
        false
    }
}

fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

fn overlaps_v(r: Rect, top: i32, bottom: i32) -> bool {
    r.bottom() > top && r.y < bottom
}

fn draw_slider(
    canvas: &mut Canvas,
    track_area: Rect,
    frac: f32,
    accent: ColorRgba,
    off_bg: ColorRgba,
    s: i32,
) {
    let sf = s as f32;
    let th = 4u32;
    let ty = track_area.y + ((track_area.height.saturating_sub(th)) / 2) as i32;
    let track = Rect::new(track_area.x, ty, track_area.width, th);
    canvas.fill_rounded_rect(sr(track, s), 2.0 * sf, off_bg, None);
    let fill_w = ((track_area.width as f32) * frac.clamp(0.0, 1.0)).round() as u32;
    if fill_w > 0 {
        canvas.fill_rounded_rect(
            sr(Rect::new(track.x, track.y, fill_w, th), s),
            2.0 * sf,
            accent,
            None,
        );
    }
    let knob_d = 15u32;
    let kx = track.x + fill_w as i32 - (knob_d / 2) as i32;
    let ky = track_area.y + ((track_area.height.saturating_sub(knob_d)) / 2) as i32;
    let knob = Rect::new(
        kx.clamp(track.x - 2, track.right() - knob_d as i32 + 2),
        ky,
        knob_d,
        knob_d,
    );
    canvas.fill_rounded_rect_shadow(sr(knob, s), knob_d as f32 * 0.5 * sf, 4.0 * sf, s, 96);
    canvas.fill_rounded_rect_gradient(
        sr(knob, s),
        knob_d as f32 * 0.5 * sf,
        ColorRgba::rgb(255, 255, 255),
        ColorRgba::rgb(236, 240, 248),
        Some(ColorRgba::rgba(0, 0, 0, 32)),
        None,
    );
}

impl WaylandApp for SettingsApp {
    fn app_id(&self) -> &str {
        "org.dl.settings"
    }

    fn title(&self) -> &str {
        "Settings"
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4);
    }

    fn on_output_mode(&mut self, width: u32, height: u32, refresh_hz: u32) {
        if width >= 320 && height >= 240 {
            self.active_hw_mode = HardwareMode {
                width,
                height,
                refresh_hz: refresh_hz.max(30),
            };
        }
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                let content_x = sidebar_width(self.logical_w) as i32;
                let view_top = 0i32;
                let view_bot = self.logical_h.saturating_sub(FOOTER_H) as i32;
                if y >= view_top && y < view_bot {
                    if let Some(sl) = self.slider_rect {
                        let hit = Rect::new(sl.x - 8, sl.y - 8, sl.width + 16, sl.height + 16);
                        if hit.contains(Point { x, y }) {
                            self.slider_dragging = true;
                            return self.update_opacity_from_x(x, false);
                        }
                    }
                    if x >= content_x {
                        self.drag = Some((x, y, self.scroll_y, false));
                        return false;
                    }
                }
                self.handle_tap(x, y)
            }
            AppEvent::PointerMove { x, y, .. } | AppEvent::TouchMotion { x, y, .. } => {
                if self.slider_dragging {
                    return self.update_opacity_from_x(x, false);
                }
                if let Some((_sx, sy, start_scroll, ref mut moved)) = self.drag {
                    let dy = y - sy;
                    if dy.abs() >= 8 {
                        *moved = true;
                    }
                    if *moved {
                        self.scroll_y = (start_scroll - dy).clamp(0, self.max_scroll);
                        return true;
                    }
                }
                false
            }
            AppEvent::PointerUp { x, y, .. } => {
                if self.slider_dragging {
                    self.slider_dragging = false;
                    return self.update_opacity_from_x(x, true);
                }
                if let Some((_, _, _, moved)) = self.drag.take() {
                    if !moved {
                        return self.handle_tap(x, y);
                    }
                }
                false
            }
            AppEvent::TouchUp { .. } => {
                if self.slider_dragging {
                    self.slider_dragging = false;
                    self.save("Opacity updated");
                    return true;
                }
                if let Some((sx, sy, _, moved)) = self.drag.take() {
                    if !moved {
                        return self.handle_tap(sx, sy);
                    }
                }
                false
            }
            AppEvent::Key {
                keycode,
                pressed: true,
            } => {
                if !self.search_focused {
                    return false;
                }
                match keycode {
                    dl_kit::runtime::event::keycode::ESC => {
                        self.search_query.clear();
                        self.search_focused = false;
                        true
                    }
                    dl_kit::runtime::event::keycode::BACKSPACE => {
                        self.search_query.pop();
                        true
                    }
                    dl_kit::runtime::event::keycode::ENTER => {
                        if let Some(&first) = self.filtered_pages().first() {
                            self.page = first;
                            self.scroll_y = 0;
                        }
                        self.search_focused = false;
                        true
                    }
                    code => {
                        if let Some(ch) =
                            dl_kit::runtime::event::keycode::evdev_to_char(code, false)
                        {
                            if self.search_query.len() < 32 {
                                self.search_query.push(ch);
                                if let Some(&first) = self.filtered_pages().first() {
                                    self.page = first;
                                }
                                return true;
                            }
                        }
                        false
                    }
                }
            }
            AppEvent::Scroll { dy } => {
                let next = (self.scroll_y + dy.round() as i32).clamp(0, self.max_scroll);
                if next != self.scroll_y {
                    self.scroll_y = next;
                    return true;
                }
                false
            }
            AppEvent::Resize { width, height } => {
                self.logical_w = width;
                self.logical_h = height;
                self.scroll_y = self.scroll_y.clamp(0, self.max_scroll);
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let mode = self.settings.theme_pref.resolved_mode();
        let dark = mode == ThemeMode::Dark;
        let t = DesignTokens::for_mode(mode).with_accent(self.settings.accent);
        let w = (canvas.width() / s as usize) as u32;
        let h = (canvas.height() / s as usize) as u32;
        self.logical_w = w;
        self.logical_h = h;
        self.hit_targets.clear();
        self.slider_rect = None;

        let sans = FontAtlas::for_face(FontFace::Sans);
        let bold = FontAtlas::for_face(FontFace::SansBold);

        // Horizon Glass Settings hierarchy: frosted translucent rail + clean content pane.
        let pct = self
            .settings
            .glass_opacity_pct
            .clamp(OPACITY_MIN, OPACITY_MAX) as u16;
        let side_a = ((pct * 150) / 100 + 28).clamp(42, 206) as u8;
        let bg = if dark {
            ColorRgba::rgba(24, 26, 32, 240)
        } else {
            ColorRgba::rgba(247, 248, 251, 242)
        };
        let sidebar_bg = if dark {
            ColorRgba::rgba(18, 20, 28, side_a)
        } else {
            ColorRgba::rgba(234, 238, 246, side_a)
        };
        let card_top = if dark {
            ColorRgba::rgba(255, 255, 255, 16)
        } else {
            ColorRgba::rgba(255, 255, 255, 236)
        };
        let card_bot = if dark {
            ColorRgba::rgba(255, 255, 255, 10)
        } else {
            ColorRgba::rgba(252, 253, 255, 230)
        };
        let pill_off = if dark {
            ColorRgba::rgba(255, 255, 255, 22)
        } else {
            ColorRgba::rgba(18, 22, 40, 16)
        };
        let border = Some(if dark {
            ColorRgba::rgba(255, 255, 255, 26)
        } else {
            ColorRgba::rgba(18, 22, 40, 22)
        });
        let divider = if dark {
            ColorRgba::rgba(255, 255, 255, 24)
        } else {
            ColorRgba::rgba(18, 22, 40, 20)
        };
        let off_track = if dark {
            ColorRgba::rgb(68, 74, 90)
        } else {
            ColorRgba::rgb(206, 212, 226)
        };

        canvas.clear(bg);

        let sidebar_w = sidebar_width(w);
        let view_top = 0i32;
        let view_bot = h.saturating_sub(FOOTER_H) as i32;
        let view_h = (view_bot - view_top).max(1) as u32;
        let content_x = sidebar_w as i32 + 22;
        let content_w = w.saturating_sub(sidebar_w + 42);
        let spacious = content_w >= 680;

        let page_start = view_top + if spacious { 14 } else { 12 };
        let mut cursor_y = page_start - self.scroll_y;

        // Page heading (26px on spacious) + optional top-right search bar (260x26, r=13).
        let heading_px = if spacious { 26.0 } else { 18.0 };
        let hdr_h = if spacious { 50i32 } else { 38i32 };
        let hdr_rect = Rect::new(content_x, cursor_y, content_w, hdr_h as u32);
        if overlaps_v(hdr_rect, view_top, view_bot) {
            let title_max_w = if spacious {
                content_w.saturating_sub(280)
            } else {
                content_w
            };
            canvas.draw_text_ttf(
                content_x * s,
                cursor_y * s,
                self.page.label(),
                t.text_primary,
                FontFace::SansBold,
                heading_px * sf,
                Some(title_max_w * s as u32),
            );
            canvas.draw_text_ttf(
                content_x * s,
                (cursor_y + if spacious { 30 } else { 21 }) * s,
                self.page.subtitle(),
                t.text_secondary,
                FontFace::Sans,
                (if spacious { 12.5 } else { 10.5 }) * sf,
                Some(title_max_w * s as u32),
            );
            if spacious {
                let sw = 260u32;
                let sh = 26u32;
                let sbox = Rect::new(
                    content_x + content_w as i32 - sw as i32,
                    cursor_y + 2,
                    sw,
                    sh,
                );
                let sborder = if self.search_focused {
                    Some(t.accent)
                } else {
                    border
                };
                canvas.fill_rounded_rect(sr(sbox, s), 13.0 * sf, pill_off, sborder);
                dl_kit::draw_bootstrap_compat(
                    canvas,
                    sr(Rect::new(sbox.x + 10, sbox.y + 6, 14, 14), s),
                    BootstrapIcon::Search,
                    t.text_secondary,
                );
                let qtext = if self.search_query.is_empty() {
                    "Search settings..."
                } else {
                    self.search_query.as_str()
                };
                let qty = sans.centered_text_y(sbox.y * s, sbox.height * s as u32, 11.5 * sf);
                canvas.draw_text_ttf(
                    (sbox.x + 30) * s,
                    qty,
                    qtext,
                    if self.search_query.is_empty() {
                        t.text_secondary
                    } else {
                        t.text_primary
                    },
                    FontFace::Sans,
                    11.5 * sf,
                    Some((sbox.width.saturating_sub(38)) * s as u32),
                );
                self.hit_targets.push((sbox, HitTarget::SearchBox));
            }
        }
        cursor_y += hdr_h + 6;

        match self.page {
            SettingsPage::Appearance => {
                // Side-by-side Live Preview only on spacious landscape; stacked cleanly below Wallpaper otherwise.
                let show_side_preview = spacious;
                let prev_w = 340u32;
                let prev_h = 220u32;
                let left_w = if show_side_preview {
                    content_w.saturating_sub(prev_w + 18)
                } else {
                    content_w
                };

                // Theme Mode: Light / Dark / Auto pills (100x30 on spacious).
                let lbl = Rect::new(content_x, cursor_y, left_w, 18);
                if overlaps_v(lbl, view_top, view_bot) {
                    canvas.draw_text_ttf(
                        lbl.x * s,
                        lbl.y * s,
                        "Theme Mode",
                        t.text_primary,
                        FontFace::SansBold,
                        (if spacious { 12.5 } else { 11.5 }) * sf,
                        Some(lbl.width * s as u32),
                    );
                }
                let py = cursor_y + 20;
                let gap = 8u32;
                let pw = if spacious {
                    100u32.min(left_w.saturating_sub(gap * 2) / 3)
                } else {
                    left_w.saturating_sub(gap * 2) / 3
                };
                for (i, (pref, icon, label)) in [
                    (ThemePref::Light, BootstrapIcon::Sun, "Light"),
                    (ThemePref::Dark, BootstrapIcon::MoonStars, "Dark"),
                    (ThemePref::Auto, BootstrapIcon::BrightnessHigh, "Auto"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(content_x + (i as u32 * (pw + gap)) as i32, py, pw, 30);
                    let active = self.settings.theme_pref == pref;
                    if overlaps_v(r, view_top, view_bot) {
                        canvas.fill_rounded_rect(
                            sr(r, s),
                            15.0 * sf,
                            if active { t.accent } else { pill_off },
                            border,
                        );
                        let fg = if active {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            t.text_primary
                        };
                        let tx = r.x + 10;
                        dl_kit::draw_bootstrap_compat(
                            canvas,
                            sr(Rect::new(tx, r.y + 8, 14, 14), s),
                            icon,
                            fg,
                        );
                        let ty = sans.centered_text_y(r.y * s, r.height * s as u32, 11.5 * sf);
                        canvas.draw_text_ttf(
                            (tx + 18) * s,
                            ty,
                            label,
                            fg,
                            if active {
                                FontFace::SansBold
                            } else {
                                FontFace::Sans
                            },
                            11.5 * sf,
                            Some((r.width.saturating_sub(32)) * s as u32),
                        );
                        self.hit_targets.push((r, HitTarget::Theme(pref)));
                    }
                }

                // Live Desktop Preview card (340x220 beside controls on spacious landscape).
                let draw_preview = |canvas: &mut Canvas, prev: Rect| {
                    canvas.fill_rounded_rect_shadow(sr(prev, s), 11.0 * sf, 10.0 * sf, 4 * s, 90);
                    let p_sr = sr(prev, s);
                    canvas.draw_wallpaper_variant(p_sr, dark, self.settings.wallpaper_id);
                    canvas.fill_rounded_rect(p_sr, 11.0 * sf, ColorRgba::rgba(0, 0, 0, 0), border);
                    let tb_a =
                        ((self.settings.glass_opacity_pct as u16 * 120) / 100).min(200) as u8;
                    let mtb_h = if prev.width >= 260 { 14 } else { 10 };
                    canvas.fill_rounded_rect(
                        sr(Rect::new(prev.x, prev.y, prev.width, mtb_h), s),
                        0.0,
                        if dark {
                            ColorRgba::rgba(12, 18, 42, tb_a)
                        } else {
                            ColorRgba::rgba(255, 255, 255, tb_a)
                        },
                        None,
                    );
                    let mw = Rect::new(
                        prev.x + prev.width as i32 / 8,
                        prev.y + mtb_h as i32 + 12,
                        prev.width * 3 / 4,
                        prev.height * 52 / 100,
                    );
                    canvas.fill_rounded_rect_shadow(sr(mw, s), 7.0 * sf, 6.0 * sf, 3 * s, 82);
                    let win_a = ((self.settings.glass_opacity_pct as u16 * 245) / 100)
                        .clamp(110, 245) as u8;
                    canvas.fill_rounded_rect(
                        sr(mw, s),
                        7.0 * sf,
                        if dark {
                            ColorRgba::rgba(26, 30, 42, win_a)
                        } else {
                            ColorRgba::rgba(248, 248, 252, win_a)
                        },
                        Some(t.accent),
                    );
                    let dd = if prev.width >= 260 { 6 } else { 5 };
                    for (di, col) in [
                        ColorRgba::rgb(255, 95, 87),
                        ColorRgba::rgb(254, 188, 46),
                        ColorRgba::rgb(40, 200, 64),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        canvas.fill_rounded_rect(
                            sr(
                                Rect::new(
                                    mw.x + 8 + (di as i32) * (dd as i32 + 4),
                                    mw.y + 6,
                                    dd,
                                    dd,
                                ),
                                s,
                            ),
                            dd as f32 * 0.5 * sf,
                            col,
                            None,
                        );
                    }
                    let md_h = if prev.width >= 260 { 24 } else { 16 };
                    let md = Rect::new(
                        prev.x + prev.width as i32 / 6,
                        prev.bottom() - md_h as i32 - 8,
                        prev.width * 2 / 3,
                        md_h,
                    );
                    let dk_a =
                        ((self.settings.glass_opacity_pct as u16 * 125) / 100).clamp(24, 210) as u8;
                    canvas.fill_rounded_rect(
                        sr(md, s),
                        7.0 * sf,
                        ColorRgba::rgba(255, 255, 255, dk_a),
                        Some(ColorRgba::rgba(255, 255, 255, 130)),
                    );
                    let icon_cnt = if prev.width >= 260 { 6 } else { 4 };
                    let mi_s = md_h.saturating_sub(8);
                    let mi_step = (md.width.saturating_sub(16)) / icon_cnt;
                    for di in 0..icon_cnt {
                        canvas.fill_rounded_rect(
                            sr(
                                Rect::new(md.x + 9 + (di * mi_step) as i32, md.y + 4, mi_s, mi_s),
                                s,
                            ),
                            3.5 * sf,
                            if di == 0 {
                                t.accent
                            } else {
                                ColorRgba::rgba(255, 255, 255, 224)
                            },
                            None,
                        );
                    }
                };
                if show_side_preview {
                    let prev = Rect::new(content_x + left_w as i32 + 18, cursor_y, prev_w, prev_h);
                    if overlaps_v(prev, view_top, view_bot) {
                        draw_preview(canvas, prev);
                    }
                }
                cursor_y += 60;

                // Accent Color: 8 real live swatches (26px d, gap 10px).
                let albl = Rect::new(content_x, cursor_y, left_w, 18);
                if overlaps_v(albl, view_top, view_bot) {
                    canvas.draw_text_ttf(
                        albl.x * s,
                        albl.y * s,
                        "Accent Color",
                        t.text_primary,
                        FontFace::SansBold,
                        (if spacious { 12.5 } else { 11.5 }) * sf,
                        Some(albl.width * s as u32),
                    );
                }
                let sy = cursor_y + 22;
                let sw_d = if spacious { 26u32 } else { 22u32 };
                let sw_step = if spacious {
                    (sw_d + 10).min(left_w.saturating_sub(sw_d) / 7)
                } else {
                    ((left_w.saturating_sub(sw_d)) / 7).clamp(24, 36)
                };
                for (i, ac) in AccentColor::ALL.into_iter().enumerate() {
                    let sr_rect =
                        Rect::new(content_x + (i as u32 * sw_step) as i32, sy, sw_d, sw_d);
                    if overlaps_v(sr_rect, view_top, view_bot) {
                        if self.settings.accent == ac {
                            let ring = Rect::new(
                                sr_rect.x - 3,
                                sr_rect.y - 3,
                                sr_rect.width + 6,
                                sr_rect.height + 6,
                            );
                            canvas.fill_rounded_rect(
                                sr(ring, s),
                                (sw_d as f32 * 0.5 + 3.0) * sf,
                                ColorRgba::rgba(255, 255, 255, 0),
                                Some(ac.color(mode)),
                            );
                        }
                        canvas.fill_rounded_rect(
                            sr(sr_rect, s),
                            (sw_d as f32 * 0.5) * sf,
                            ac.color(mode),
                            Some(ColorRgba::rgba(255, 255, 255, 92)),
                        );
                        self.hit_targets.push((
                            Rect::new(
                                sr_rect.x - 4,
                                sr_rect.y - 4,
                                sr_rect.width + 8,
                                sr_rect.height + 8,
                            ),
                            HitTarget::Accent(ac),
                        ));
                    }
                }
                cursor_y += 58;

                // Wallpaper Thumbnails (4 real selectable scenic wallpapers, 86x68, r=9, gap=8).
                let wlbl = Rect::new(content_x, cursor_y, left_w, 18);
                if overlaps_v(wlbl, view_top, view_bot) {
                    canvas.draw_text_ttf(
                        wlbl.x * s,
                        wlbl.y * s,
                        "Wallpaper",
                        t.text_primary,
                        FontFace::SansBold,
                        (if spacious { 12.5 } else { 11.5 }) * sf,
                        Some(wlbl.width * s as u32),
                    );
                }
                let wy = cursor_y + 22;
                let wgap = 8u32;
                let wp_avail = if show_side_preview { left_w } else { content_w };
                let tw = (wp_avail.saturating_sub(wgap * 3) / 4).clamp(52, 86);
                let th = ((tw * 68) / 86).clamp(44, 68);
                for wp_id in 0..4u8 {
                    let tr = Rect::new(content_x + (wp_id as u32 * (tw + wgap)) as i32, wy, tw, th);
                    if overlaps_v(tr, view_top, view_bot) {
                        let tr_sr = sr(tr, s);
                        let sel = self.settings.wallpaper_id == wp_id;
                        canvas.draw_wallpaper_variant(tr_sr, dark, wp_id);
                        canvas.fill_rounded_rect(
                            tr_sr,
                            9.0 * sf,
                            ColorRgba::rgba(0, 0, 0, 0),
                            Some(if sel {
                                t.accent
                            } else {
                                ColorRgba::rgba(255, 255, 255, 90)
                            }),
                        );
                        if sel {
                            let chk = Rect::new(tr.right() - 22, tr.bottom() - 22, 18, 18);
                            canvas.fill_rounded_rect(
                                sr(chk, s),
                                9.0 * sf,
                                t.accent,
                                Some(ColorRgba::rgb(255, 255, 255)),
                            );
                            dl_kit::draw_bootstrap_compat(
                                canvas,
                                sr(Rect::new(chk.x + 3, chk.y + 3, 12, 12), s),
                                BootstrapIcon::Check,
                                ColorRgba::rgb(255, 255, 255),
                            );
                        }
                        canvas.draw_text_ttf(
                            (tr.x + 6) * s,
                            (tr.bottom() - 16) * s,
                            WALLPAPER_NAMES[wp_id as usize],
                            ColorRgba::rgb(255, 255, 255),
                            FontFace::SansBold,
                            9.5 * sf,
                            Some((tw.saturating_sub(24)) * s as u32),
                        );
                        self.hit_targets.push((tr, HitTarget::Wallpaper(wp_id)));
                    }
                }
                cursor_y += th as i32 + 34;

                if !show_side_preview {
                    let ph = (content_w * 156 / 320).clamp(112, 180);
                    let prev = Rect::new(content_x, cursor_y, content_w, ph);
                    if overlaps_v(prev, view_top, view_bot) {
                        draw_preview(canvas, prev);
                    }
                    cursor_y += ph as i32 + 16;
                } else {
                    cursor_y += 6;
                }

                if spacious {
                    // Bottom 3 real-state cards row (h=118, gap=10) matching blueprint Section 4.
                    let cgap = 10u32;
                    let cw = content_w.saturating_sub(cgap * 2) / 3;
                    let ch = 118u32;

                    // Card 1: Transparency & Blur (interactive opacity/blur slider + live blur toggle!)
                    let c1 = Rect::new(content_x, cursor_y, cw, ch);
                    if overlaps_v(c1, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(c1, s),
                            12.0 * sf,
                            card_top,
                            card_bot,
                            border,
                            None,
                        );
                        canvas.draw_text_ttf(
                            (c1.x + 14) * s,
                            (c1.y + 12) * s,
                            "Blur & Transparency",
                            t.text_primary,
                            FontFace::SansBold,
                            12.0 * sf,
                            Some((cw.saturating_sub(62)) * s as u32),
                        );
                        let pct_lbl = format!("{}%", self.settings.glass_opacity_pct);
                        canvas.draw_text_ttf(
                            (c1.right() - 46) * s,
                            (c1.y + 12) * s,
                            &pct_lbl,
                            t.text_secondary,
                            FontFace::SansBold,
                            11.5 * sf,
                            Some(38 * s as u32),
                        );
                        let sl = Rect::new(c1.x + 14, c1.y + 42, cw.saturating_sub(28), 22);
                        let frac = (self.settings.glass_opacity_pct.saturating_sub(OPACITY_MIN))
                            as f32
                            / (OPACITY_MAX - OPACITY_MIN) as f32;
                        draw_slider(canvas, sl, frac, t.accent, off_track, s);
                        self.slider_rect = Some(sl);

                        let sw_row = Rect::new(c1.x + 14, c1.y + 78, cw.saturating_sub(28), 28);
                        canvas.draw_text_ttf(
                            sw_row.x * s,
                            sans.centered_text_y(sw_row.y * s, sw_row.height * s as u32, 11.5 * sf),
                            "Enable Blur",
                            t.text_primary,
                            FontFace::Sans,
                            11.5 * sf,
                            Some((cw.saturating_sub(78)) * s as u32),
                        );
                        let sw = Rect::new(c1.right() - 48, sw_row.y + 4, 34, 19);
                        canvas.draw_toggle_switch(
                            sr(sw, s),
                            self.settings.blur_enabled,
                            t.accent,
                            off_track,
                        );
                        self.hit_targets.push((sw_row, HitTarget::BlurToggle));
                    }

                    // Card 2: Visual Effects (3 live toggles)
                    let c2 = Rect::new(content_x + (cw + cgap) as i32, cursor_y, cw, ch);
                    if overlaps_v(c2, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(c2, s),
                            12.0 * sf,
                            card_top,
                            card_bot,
                            border,
                            None,
                        );
                        canvas.draw_text_ttf(
                            (c2.x + 14) * s,
                            (c2.y + 12) * s,
                            "Visual Effects",
                            t.text_primary,
                            FontFace::SansBold,
                            12.0 * sf,
                            Some((cw.saturating_sub(28)) * s as u32),
                        );
                        for (ri, (label, on, hit)) in [
                            (
                                "Dock Auto-Hide",
                                self.settings.dock_auto_hide,
                                HitTarget::DockAutoHide,
                            ),
                            (
                                "Reduced Motion",
                                self.settings.reduced_motion,
                                HitTarget::ReducedMotion,
                            ),
                            (
                                "High Contrast",
                                self.settings.high_contrast,
                                HitTarget::HighContrast,
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let row = Rect::new(
                                c2.x + 12,
                                c2.y + 36 + (ri as i32) * 25,
                                cw.saturating_sub(24),
                                24,
                            );
                            canvas.draw_text_ttf(
                                (row.x + 2) * s,
                                sans.centered_text_y(row.y * s, row.height * s as u32, 11.0 * sf),
                                label,
                                t.text_primary,
                                FontFace::Sans,
                                11.0 * sf,
                                Some((cw.saturating_sub(72)) * s as u32),
                            );
                            canvas.draw_toggle_switch(
                                sr(Rect::new(row.right() - 36, row.y + 2, 34, 19), s),
                                on,
                                t.accent,
                                off_track,
                            );
                            self.hit_targets.push((row, hit));
                        }
                    }

                    // Card 3: Font & Text (bundled Inter / JetBrains Mono / Bootstrap Icons info)
                    let c3 = Rect::new(content_x + ((cw + cgap) * 2) as i32, cursor_y, cw, ch);
                    if overlaps_v(c3, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(c3, s),
                            12.0 * sf,
                            card_top,
                            card_bot,
                            border,
                            None,
                        );
                        canvas.draw_text_ttf(
                            (c3.x + 14) * s,
                            (c3.y + 12) * s,
                            "Font & Text",
                            t.text_primary,
                            FontFace::SansBold,
                            12.0 * sf,
                            Some((cw.saturating_sub(28)) * s as u32),
                        );
                        for (li, text) in [
                            "Inter 4.1 & Display",
                            "JetBrains Mono 2.304",
                            "Horizon Glass (532 glyphs)",
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            canvas.draw_text_ttf(
                                (c3.x + 14) * s,
                                (c3.y + 40 + (li as i32) * 24) * s,
                                text,
                                if li == 0 {
                                    t.text_primary
                                } else {
                                    t.text_secondary
                                },
                                FontFace::Sans,
                                11.0 * sf,
                                Some((cw.saturating_sub(28)) * s as u32),
                            );
                        }
                    }
                    cursor_y += ch as i32 + 10;
                } else {
                    // Compact Transparency & Blur card with slider + toggle.
                    let card = Rect::new(content_x, cursor_y, content_w, 84);
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(card, s),
                            12.0 * sf,
                            card_top,
                            card_bot,
                            border,
                            None,
                        );
                        canvas.draw_text_ttf(
                            (card.x + 12) * s,
                            (card.y + 10) * s,
                            "Glass Opacity",
                            t.text_primary,
                            FontFace::SansBold,
                            11.5 * sf,
                            Some((content_w.saturating_sub(68)) * s as u32),
                        );
                        let pct_lbl = format!("{}%", self.settings.glass_opacity_pct);
                        canvas.draw_text_ttf(
                            (card.right() - 46) * s,
                            (card.y + 10) * s,
                            &pct_lbl,
                            t.text_secondary,
                            FontFace::SansBold,
                            11.0 * sf,
                            Some(38 * s as u32),
                        );
                        let sl =
                            Rect::new(card.x + 12, card.y + 28, card.width.saturating_sub(24), 20);
                        let frac = (self.settings.glass_opacity_pct.saturating_sub(OPACITY_MIN))
                            as f32
                            / (OPACITY_MAX - OPACITY_MIN) as f32;
                        draw_slider(canvas, sl, frac, t.accent, off_track, s);
                        self.slider_rect = Some(sl);

                        let sw_row =
                            Rect::new(card.x + 12, card.y + 52, card.width.saturating_sub(24), 26);
                        canvas.draw_text_ttf(
                            sw_row.x * s,
                            sans.centered_text_y(sw_row.y * s, sw_row.height * s as u32, 11.5 * sf),
                            "Liquid Glass Blur",
                            t.text_primary,
                            FontFace::Sans,
                            11.5 * sf,
                            Some((card.width.saturating_sub(80)) * s as u32),
                        );
                        let sw = Rect::new(card.right() - 46, sw_row.y + 3, 34, 19);
                        canvas.draw_toggle_switch(
                            sr(sw, s),
                            self.settings.blur_enabled,
                            t.accent,
                            off_track,
                        );
                        self.hit_targets.push((sw_row, HitTarget::BlurToggle));
                    }
                    cursor_y += 94;
                }
            }
            SettingsPage::Display => {
                let hw_modes = load_hardware_modes(self.active_hw_mode);
                let cur_hw =
                    if self.active_hw_mode.width >= 320 && self.active_hw_mode.height >= 240 {
                        self.active_hw_mode
                    } else {
                        hw_modes.first().copied().unwrap_or(HardwareMode {
                            width: w.saturating_mul(self.scale.max(1) as u32),
                            height: h.saturating_mul(self.scale.max(1) as u32),
                            refresh_hz: 60,
                        })
                    };
                let cur_ov = DisplayScaleOverride::from_id(self.settings.scale_override);
                let cur_info = DisplayPreset::Standard720.output_info(
                    1,
                    cur_hw.width,
                    cur_hw.height,
                    cur_ov,
                    cur_hw.refresh_hz * 1000,
                    dl_core::Rotation::Normal,
                    dl_core::Insets::zero(),
                );
                let cur_scale_str = format!("{:.2}", cur_info.scale_f32());
                let cur_scale_trim = cur_scale_str.trim_end_matches('0').trim_end_matches('.');

                // Active hardware display summary card.
                let info = Rect::new(content_x, cursor_y, content_w, 46);
                if overlaps_v(info, view_top, view_bot) {
                    canvas.fill_rounded_rect_gradient(
                        sr(info, s),
                        11.0 * sf,
                        card_top,
                        card_bot,
                        border,
                        None,
                    );
                    let line1 = format!(
                        "{}×{} @ {}Hz  (Native Hardware)",
                        cur_hw.width, cur_hw.height, cur_hw.refresh_hz
                    );
                    let line2 = format!(
                        "Retina desktop: {}×{} @ {}× ({})",
                        cur_info.logical_size.width,
                        cur_info.logical_size.height,
                        cur_scale_trim,
                        cur_ov.label()
                    );
                    canvas.draw_text_ttf(
                        (info.x + 12) * s,
                        (info.y + 8) * s,
                        &line1,
                        t.text_primary,
                        FontFace::SansBold,
                        11.5 * sf,
                        Some((info.width.saturating_sub(24)) * s as u32),
                    );
                    canvas.draw_text_ttf(
                        (info.x + 12) * s,
                        (info.y + 25) * s,
                        &line2,
                        t.text_secondary,
                        FontFace::Sans,
                        10.5 * sf,
                        Some((info.width.saturating_sub(24)) * s as u32),
                    );
                }
                cursor_y += 58;

                // Section 1: Native Hardware Modes ONLY (no software-side fake resolutions).
                let hw_hdr = Rect::new(content_x, cursor_y, content_w, 18);
                if overlaps_v(hw_hdr, view_top, view_bot) {
                    canvas.draw_text_ttf(
                        hw_hdr.x * s,
                        hw_hdr.y * s,
                        "Hardware Display Mode",
                        t.text_primary,
                        FontFace::SansBold,
                        12.0 * sf,
                        Some(hw_hdr.width * s as u32),
                    );
                }
                cursor_y += 22;

                let list_modes = if hw_modes.is_empty() {
                    vec![cur_hw]
                } else {
                    hw_modes
                };
                let multi_mode = list_modes.len() > 1;
                for m in &list_modes {
                    let card = Rect::new(content_x, cursor_y, content_w, 46);
                    let sel = m.width == cur_hw.width && m.height == cur_hw.height;
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(card, s),
                            10.0 * sf,
                            if sel { t.accent } else { card_top },
                            if sel { t.accent } else { card_bot },
                            if sel {
                                Some(ColorRgba::rgba(255, 255, 255, 110))
                            } else {
                                border
                            },
                            None,
                        );
                        let badge = Rect::new(card.x + 10, card.y + 10, 26, 26);
                        canvas.fill_rounded_rect(
                            sr(badge, s),
                            7.0 * sf,
                            if sel {
                                ColorRgba::rgba(255, 255, 255, 58)
                            } else {
                                ColorRgba::rgb(28, 168, 224)
                            },
                            None,
                        );
                        dl_kit::draw_bootstrap_compat(
                            canvas,
                            sr(Rect::new(badge.x + 5, badge.y + 5, 16, 16), s),
                            BootstrapIcon::Display,
                            ColorRgba::rgb(255, 255, 255),
                        );
                        let fg = if sel {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            t.text_primary
                        };
                        let sc = if sel {
                            ColorRgba::rgba(255, 255, 255, 220)
                        } else {
                            t.text_secondary
                        };
                        let title = format!("{}×{} @ {}Hz", m.width, m.height, m.refresh_hz);
                        let sub = if sel {
                            "Active native panel mode"
                        } else {
                            "Switch native mode (resets scale to Auto)"
                        };
                        canvas.draw_text_ttf(
                            (card.x + 44) * s,
                            (card.y + 8) * s,
                            &title,
                            fg,
                            FontFace::SansBold,
                            12.0 * sf,
                            Some((card.width.saturating_sub(76)) * s as u32),
                        );
                        canvas.draw_text_ttf(
                            (card.x + 44) * s,
                            (card.y + 25) * s,
                            sub,
                            sc,
                            FontFace::Sans,
                            10.0 * sf,
                            Some((card.width.saturating_sub(76)) * s as u32),
                        );
                        if sel {
                            dl_kit::draw_bootstrap_compat(
                                canvas,
                                sr(Rect::new(card.right() - 26, card.y + 15, 16, 16), s),
                                BootstrapIcon::Check,
                                ColorRgba::rgb(255, 255, 255),
                            );
                        }
                        self.hit_targets.push((card, HitTarget::HardwareMode(*m)));
                    }
                    cursor_y += 52;
                }
                if !multi_mode {
                    let note = Rect::new(content_x, cursor_y - 2, content_w, 16);
                    if overlaps_v(note, view_top, view_bot) {
                        canvas.draw_text_ttf(
                            note.x * s,
                            note.y * s,
                            "Single native hardware mode reported · adjust size with Retina Scaling below.",
                            t.text_secondary,
                            FontFace::Sans,
                            10.0 * sf,
                            Some(note.width * s as u32),
                        );
                    }
                    cursor_y += 18;
                }
                cursor_y += 8;

                // Section 2: Retina Scaling (exact logical desktop dimensions computed from active hardware mode).
                let sc_hdr = Rect::new(content_x, cursor_y, content_w, 18);
                if overlaps_v(sc_hdr, view_top, view_bot) {
                    canvas.draw_text_ttf(
                        sc_hdr.x * s,
                        sc_hdr.y * s,
                        "Retina Scaling",
                        t.text_primary,
                        FontFace::SansBold,
                        12.0 * sf,
                        Some(sc_hdr.width * s as u32),
                    );
                }
                cursor_y += 22;

                for ov in DisplayScaleOverride::ALL {
                    let row_info = DisplayPreset::Standard720.output_info(
                        1,
                        cur_hw.width,
                        cur_hw.height,
                        ov,
                        cur_hw.refresh_hz * 1000,
                        dl_core::Rotation::Normal,
                        dl_core::Insets::zero(),
                    );
                    let row = Rect::new(content_x, cursor_y, content_w, 40);
                    let active_ov = self.settings.scale_override == ov.id();
                    if overlaps_v(row, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(row, s),
                            9.0 * sf,
                            if active_ov { t.accent } else { card_top },
                            if active_ov { t.accent } else { card_bot },
                            if active_ov {
                                Some(ColorRgba::rgba(255, 255, 255, 110))
                            } else {
                                border
                            },
                            None,
                        );
                        let fg = if active_ov {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            t.text_primary
                        };
                        let sc = if active_ov {
                            ColorRgba::rgba(255, 255, 255, 224)
                        } else {
                            t.text_secondary
                        };
                        let label = if ov == DisplayScaleOverride::Auto {
                            "Auto (Recommended)"
                        } else if ov == DisplayScaleOverride::Scale100 {
                            "1.0x (Native 1:1)"
                        } else {
                            ov.label()
                        };
                        let right_txt = format!(
                            "{}×{}",
                            row_info.logical_size.width, row_info.logical_size.height
                        );
                        let ly = bold.centered_text_y(row.y * s, row.height * s as u32, 11.5 * sf);
                        canvas.draw_text_ttf(
                            (row.x + 12) * s,
                            ly,
                            label,
                            fg,
                            if active_ov {
                                FontFace::SansBold
                            } else {
                                FontFace::Sans
                            },
                            11.5 * sf,
                            Some((row.width.saturating_sub(130)) * s as u32),
                        );
                        let rtw = sans.measure_width(&right_txt, 11.0 * sf).ceil() as i32;
                        let right_edge = if active_ov {
                            row.right() - 32
                        } else {
                            row.right() - 14
                        };
                        canvas.draw_text_ttf(
                            right_edge * s - rtw,
                            sans.centered_text_y(row.y * s, row.height * s as u32, 11.0 * sf),
                            &right_txt,
                            sc,
                            FontFace::Sans,
                            11.0 * sf,
                            Some(100 * s as u32),
                        );
                        if active_ov {
                            dl_kit::draw_bootstrap_compat(
                                canvas,
                                sr(Rect::new(row.right() - 24, row.y + 12, 16, 16), s),
                                BootstrapIcon::Check,
                                ColorRgba::rgb(255, 255, 255),
                            );
                        }
                        self.hit_targets
                            .push((row, HitTarget::ScaleOverride(ov.id())));
                    }
                    cursor_y += 45;
                }
            }
            SettingsPage::UiStyle => {
                let gap = 12u32;
                let half = content_w.saturating_sub(gap) / 2;
                for (i, (style, icon, icon_c, title, sub)) in [
                    (
                        UiStyle::Desktop,
                        BootstrapIcon::Display,
                        ColorRgba::rgb(46, 128, 248),
                        "Desktop",
                        "Clean wallpaper",
                    ),
                    (
                        UiStyle::Mobile,
                        BootstrapIcon::Phone,
                        ColorRgba::rgb(124, 92, 236),
                        "Mobile",
                        "Scrollable grid",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(
                        content_x + (i as u32 * (half + gap)) as i32,
                        cursor_y,
                        half,
                        82,
                    );
                    let sel = self.settings.ui_style == style;
                    if overlaps_v(r, view_top, view_bot) {
                        canvas.fill_rounded_rect_shadow(sr(r, s), 13.0 * sf, 6.0 * sf, 2 * s, 72);
                        canvas.fill_rounded_rect_gradient(
                            sr(r, s),
                            13.0 * sf,
                            if sel { t.accent } else { card_top },
                            if sel { t.accent } else { card_bot },
                            if sel {
                                Some(ColorRgba::rgba(255, 255, 255, 130))
                            } else {
                                border
                            },
                            Some(ColorRgba::rgba(255, 255, 255, if sel { 90 } else { 40 })),
                        );
                        let sq = Rect::new(r.x + 12, r.y + 12, 28, 28);
                        canvas.fill_rounded_rect(
                            sr(sq, s),
                            8.0 * sf,
                            if sel {
                                ColorRgba::rgba(255, 255, 255, 58)
                            } else {
                                icon_c
                            },
                            None,
                        );
                        dl_kit::draw_bootstrap_compat(
                            canvas,
                            sr(Rect::new(sq.x + 6, sq.y + 6, 16, 16), s),
                            icon,
                            ColorRgba::rgb(255, 255, 255),
                        );
                        if sel {
                            dl_kit::draw_bootstrap_compat(
                                canvas,
                                sr(Rect::new(r.right() - 26, r.y + 12, 16, 16), s),
                                BootstrapIcon::Check,
                                ColorRgba::rgb(255, 255, 255),
                            );
                        }
                        let fg = if sel {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            t.text_primary
                        };
                        let sc = if sel {
                            ColorRgba::rgba(255, 255, 255, 220)
                        } else {
                            t.text_secondary
                        };
                        canvas.draw_text_ttf(
                            (r.x + 12) * s,
                            (r.y + 46) * s,
                            title,
                            fg,
                            FontFace::SansBold,
                            13.0 * sf,
                            Some((r.width.saturating_sub(20)) * s as u32),
                        );
                        canvas.draw_text_ttf(
                            (r.x + 12) * s,
                            (r.y + 62) * s,
                            sub,
                            sc,
                            FontFace::Sans,
                            10.5 * sf,
                            Some((r.width.saturating_sub(20)) * s as u32),
                        );
                        self.hit_targets.push((r, HitTarget::UiStyle(style)));
                    }
                }
                cursor_y += 94;

                let card = Rect::new(content_x, cursor_y, content_w, 48);
                if overlaps_v(card, view_top, view_bot) {
                    canvas.fill_rounded_rect_gradient(
                        sr(card, s),
                        12.0 * sf,
                        card_top,
                        card_bot,
                        border,
                        None,
                    );
                    let badge = Rect::new(card.x + 10, card.y + 10, 28, 28);
                    canvas.fill_rounded_rect(
                        sr(badge, s),
                        8.0 * sf,
                        ColorRgba::rgb(24, 178, 152),
                        None,
                    );
                    dl_kit::draw_bootstrap_compat(
                        canvas,
                        sr(Rect::new(badge.x + 6, badge.y + 6, 16, 16), s),
                        BootstrapIcon::Layers,
                        ColorRgba::rgb(255, 255, 255),
                    );
                    let ly = sans.centered_text_y(card.y * s, card.height * s as u32, 12.5 * sf);
                    canvas.draw_text_ttf(
                        (card.x + 48) * s,
                        ly,
                        "Dock Auto-Hide",
                        t.text_primary,
                        FontFace::Sans,
                        12.5 * sf,
                        Some((card.width.saturating_sub(110)) * s as u32),
                    );
                    let sw = Rect::new(card.right() - 48, card.y + 14, 34, 19);
                    canvas.draw_toggle_switch(
                        sr(sw, s),
                        self.settings.dock_auto_hide,
                        t.accent,
                        off_track,
                    );
                    self.hit_targets.push((card, HitTarget::DockAutoHide));
                }
                cursor_y += 58;
            }
            SettingsPage::Accessibility => {
                for (ic, bc, label, on, hit) in [
                    (
                        BootstrapIcon::Eye,
                        ColorRgba::rgb(246, 152, 42),
                        "Reduced Motion",
                        self.settings.reduced_motion,
                        HitTarget::ReducedMotion,
                    ),
                    (
                        BootstrapIcon::Palette,
                        ColorRgba::rgb(148, 92, 242),
                        "High Contrast",
                        self.settings.high_contrast,
                        HitTarget::HighContrast,
                    ),
                ] {
                    let card = Rect::new(content_x, cursor_y, content_w, 50);
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(card, s),
                            12.0 * sf,
                            card_top,
                            card_bot,
                            border,
                            None,
                        );
                        let badge = Rect::new(card.x + 10, card.y + 11, 28, 28);
                        canvas.fill_rounded_rect(sr(badge, s), 8.0 * sf, bc, None);
                        dl_kit::draw_bootstrap_compat(
                            canvas,
                            sr(Rect::new(badge.x + 6, badge.y + 6, 16, 16), s),
                            ic,
                            ColorRgba::rgb(255, 255, 255),
                        );
                        let ly =
                            sans.centered_text_y(card.y * s, card.height * s as u32, 12.5 * sf);
                        canvas.draw_text_ttf(
                            (card.x + 48) * s,
                            ly,
                            label,
                            t.text_primary,
                            FontFace::Sans,
                            12.5 * sf,
                            Some((card.width.saturating_sub(110)) * s as u32),
                        );
                        let sw = Rect::new(card.right() - 48, card.y + 15, 34, 19);
                        canvas.draw_toggle_switch(sr(sw, s), on, t.accent, off_track);
                        self.hit_targets.push((card, hit));
                    }
                    cursor_y += 58;
                }
            }
            SettingsPage::About => {
                let os_name = fs::read_to_string("/etc/os-release")
                    .ok()
                    .and_then(|txt| {
                        txt.lines()
                            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                            .map(|v| v.trim().trim_matches('"').to_owned())
                    })
                    .unwrap_or_else(|| "Linux".into());
                let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
                    .map(|s| s.trim().to_owned())
                    .unwrap_or_else(|_| "unknown".into());
                let mem_mib = fs::read_to_string("/proc/meminfo")
                    .ok()
                    .and_then(|txt| {
                        txt.lines().find_map(|l| {
                            l.strip_prefix("MemTotal:")?
                                .split_whitespace()
                                .next()?
                                .parse::<u64>()
                                .ok()
                                .map(|kib| format!("{} MiB", kib / 1024))
                        })
                    })
                    .unwrap_or_else(|| "unavailable".into());
                let cfg_path = self.config_dir.to_string_lossy().into_owned();
                let about_rows: Vec<(&str, String)> = vec![
                    ("Desktop", "DLDesktop 0.2.0 · Horizon Glass".into()),
                    ("OS", os_name),
                    ("Kernel", kernel),
                    (
                        "Arch / RAM",
                        format!("{} · {}", std::env::consts::ARCH, mem_mib),
                    ),
                    ("Toolkit", "DLKit v0.2 (20 modular subsystems)".into()),
                    ("Typography", "Inter 4.1 & JetBrains Mono 2.304".into()),
                    ("Icons", "Horizon Glass (532 glyphs, 40 app icons)".into()),
                    ("Browser", "Chromium 156 (Debian arm64)".into()),
                    ("License", "MIT OR Apache-2.0 (Clean-room)".into()),
                    ("Config", cfg_path),
                ];
                for (k, v) in about_rows {
                    let card = Rect::new(content_x, cursor_y, content_w, 38);
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(
                            sr(card, s),
                            10.0 * sf,
                            card_top,
                            card_bot,
                            border,
                            None,
                        );
                        let ky =
                            bold.centered_text_y(card.y * s, card.height * s as u32, 11.2 * sf);
                        canvas.draw_text_ttf(
                            (card.x + 12) * s,
                            ky,
                            k,
                            t.text_secondary,
                            FontFace::SansBold,
                            11.2 * sf,
                            Some(92 * s as u32),
                        );
                        canvas.draw_text_ttf(
                            (card.x + 104) * s,
                            ky,
                            &v,
                            t.text_primary,
                            FontFace::Sans,
                            11.2 * sf,
                            Some((card.width.saturating_sub(114)) * s as u32),
                        );
                    }
                    cursor_y += 44;
                }
            }
        }

        let content_h = (cursor_y - (page_start - self.scroll_y) + 12).max(0) as u32;
        self.max_scroll = content_h.saturating_sub(view_h) as i32;
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll);

        if self.max_scroll > 0 {
            let track_h = view_h.saturating_sub(16);
            let thumb_h = ((track_h as u64 * view_h as u64) / content_h.max(1) as u64)
                .max(22)
                .min(track_h as u64) as u32;
            let travel = track_h.saturating_sub(thumb_h) as i32;
            let ty = view_top + 8 + (self.scroll_y * travel) / self.max_scroll.max(1);
            canvas.fill_rounded_rect(
                sr(Rect::new(w as i32 - 6, ty, 3, thumb_h), s),
                1.5 * sf,
                ColorRgba::rgba(140, 152, 174, 150),
                None,
            );
        }

        // Always-visible frosted navigation rail (200px on 760px balanced Horizon Glass panel).
        let pages = self.filtered_pages();
        canvas.fill_rect(
            sr(Rect::new(0, 0, sidebar_w, h.saturating_sub(FOOTER_H)), s),
            sidebar_bg,
        );
        canvas.fill_rect(
            sr(
                Rect::new(sidebar_w as i32 - 1, 0, 1, h.saturating_sub(FOOTER_H)),
                s,
            ),
            divider,
        );

        // Search field at top of navigation rail.
        let sbox = Rect::new(10, 10, sidebar_w.saturating_sub(20), 26);
        let sborder = if self.search_focused {
            Some(t.accent)
        } else {
            border
        };
        canvas.fill_rounded_rect(sr(sbox, s), 8.0 * sf, pill_off, sborder);
        dl_kit::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(sbox.x + 8, sbox.y + 6, 13, 13), s),
            BootstrapIcon::Search,
            t.text_secondary,
        );
        let qtext = if self.search_query.is_empty() {
            "Search"
        } else {
            self.search_query.as_str()
        };
        let qty = sans.centered_text_y(sbox.y * s, sbox.height * s as u32, 11.5 * sf);
        canvas.draw_text_ttf(
            (sbox.x + 26) * s,
            qty,
            qtext,
            if self.search_query.is_empty() {
                t.text_secondary
            } else {
                t.text_primary
            },
            FontFace::Sans,
            11.5 * sf,
            Some((sbox.width.saturating_sub(32)) * s as u32),
        );
        self.hit_targets.push((sbox, HitTarget::SearchBox));

        let row_h = 34u32;
        let row_step = 37i32;
        let badge_d = 22u32;
        let active_row_bg = if dark {
            ColorRgba::rgba(255, 255, 255, 26)
        } else {
            ColorRgba::rgba(18, 22, 40, 20)
        };
        for (i, p) in pages.into_iter().enumerate() {
            let ry = 46 + (i as i32) * row_step;
            let row = Rect::new(10, ry, sidebar_w.saturating_sub(20), row_h);
            let active = self.page == p;
            if active {
                canvas.fill_rounded_rect(sr(row, s), 8.0 * sf, active_row_bg, None);
            }
            let by = row.y + ((row.height.saturating_sub(badge_d)) / 2) as i32;
            let badge = Rect::new(row.x + 7, by, badge_d, badge_d);
            canvas.fill_rounded_rect(sr(badge, s), 6.0 * sf, p.badge_color(), None);
            let ip = ((badge_d.saturating_sub(13)) / 2) as i32;
            dl_kit::draw_bootstrap_compat(
                canvas,
                sr(Rect::new(badge.x + ip, badge.y + ip, 13, 13), s),
                p.icon(),
                ColorRgba::rgb(255, 255, 255),
            );
            let text_x = badge.right() + 9;
            let text_w = (row.right() - text_x - 6).max(10) as u32;
            let face = if active {
                FontFace::SansBold
            } else {
                FontFace::Sans
            };
            let ty = (if active { &bold } else { &sans }).centered_text_y(
                row.y * s,
                row.height * s as u32,
                12.5 * sf,
            );
            let label = if sidebar_w >= 164 {
                p.label()
            } else {
                p.short_label()
            };
            canvas.draw_text_ttf(
                text_x * s,
                ty,
                label,
                t.text_primary,
                face,
                12.5 * sf,
                Some(text_w * s as u32),
            );
            self.hit_targets.push((row, HitTarget::Nav(p)));
        }

        // Fixed footer bar (116x29 Reset + status + 116x29 Apply Changes).
        let footer = Rect::new(0, view_bot, w, FOOTER_H);
        canvas.fill_rect(sr(footer, s), sidebar_bg);
        canvas.fill_rect(sr(Rect::new(0, view_bot, w, 1), s), divider);
        let btn_w = 116u32.min(w.saturating_sub(90) / 2);
        let btn_h = 29u32;
        let btn_y = view_bot + ((FOOTER_H.saturating_sub(btn_h)) / 2) as i32;
        let reset = Rect::new(14, btn_y, btn_w, btn_h);
        canvas.fill_rounded_rect(sr(reset, s), 14.5 * sf, pill_off, border);
        canvas.draw_text_ttf_centered(
            sr(reset, s),
            "Reset",
            t.text_primary,
            FontFace::Sans,
            11.5 * sf,
            false,
        );
        self.hit_targets.push((reset, HitTarget::ResetDefaults));

        let apply = Rect::new(w as i32 - btn_w as i32 - 14, btn_y, btn_w, btn_h);
        canvas.fill_rounded_rect(sr(apply, s), 14.5 * sf, t.accent, None);
        dl_kit::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(apply.x + 12, apply.y + 8, 13, 13), s),
            BootstrapIcon::Check,
            ColorRgba::rgb(255, 255, 255),
        );
        let aty = bold.centered_text_y(apply.y * s, apply.height * s as u32, 11.0 * sf);
        canvas.draw_text_ttf(
            (apply.x + 28) * s,
            aty,
            if btn_w >= 100 {
                "Apply Changes"
            } else {
                "Apply"
            },
            ColorRgba::rgb(255, 255, 255),
            FontFace::SansBold,
            11.0 * sf,
            Some((apply.width.saturating_sub(34)) * s as u32),
        );
        self.hit_targets.push((apply, HitTarget::ApplyChanges));

        let st_space = (apply.x - reset.right()).max(0) as u32;
        if st_space >= 80 {
            let st_x = reset.right() + 14;
            dl_kit::draw_bootstrap_compat(
                canvas,
                sr(Rect::new(st_x, view_bot + 15, 13, 13), s),
                BootstrapIcon::ShieldCheck,
                t.accent,
            );
            let sy = sans.centered_text_y(view_bot * s, FOOTER_H * s as u32, 11.0 * sf);
            canvas.draw_text_ttf(
                (st_x + 18) * s,
                sy,
                &self.status,
                t.text_secondary,
                FontFace::Sans,
                11.0 * sf,
                Some(st_space.saturating_sub(40) * s as u32),
            );
        }
    }
}

struct SettingsRuntimeApp {
    shared: std::rc::Rc<std::cell::RefCell<SettingsApp>>,
    window_id: Option<dl_kit::runtime::WindowId>,
    sidebar_node: Option<dl_kit::runtime::NodeId>,
    heading_node: Option<dl_kit::runtime::NodeId>,
    theme_node: Option<dl_kit::runtime::NodeId>,
    ui_style_node: Option<dl_kit::runtime::NodeId>,
    blur_node: Option<dl_kit::runtime::NodeId>,
    dock_hide_node: Option<dl_kit::runtime::NodeId>,
    motion_node: Option<dl_kit::runtime::NodeId>,
    contrast_node: Option<dl_kit::runtime::NodeId>,
    opacity_node: Option<dl_kit::runtime::NodeId>,
    caps_node: Option<dl_kit::runtime::NodeId>,
    status_node: Option<dl_kit::runtime::NodeId>,
}

impl SettingsRuntimeApp {
    fn new(config_dir: PathBuf) -> Self {
        Self {
            shared: std::rc::Rc::new(std::cell::RefCell::new(SettingsApp::new(config_dir))),
            window_id: None,
            sidebar_node: None,
            heading_node: None,
            theme_node: None,
            ui_style_node: None,
            blur_node: None,
            dock_hide_node: None,
            motion_node: None,
            contrast_node: None,
            opacity_node: None,
            caps_node: None,
            status_node: None,
        }
    }

    fn format_capabilities_summary(caps: &dl_kit::runtime::ServiceCapabilities) -> String {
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

    fn sync_ui(&mut self, ctx: &mut dl_kit::runtime::AppContext) {
        use dl_kit::components::*;
        use dl_kit::icon_system::IconName;
        use dl_kit::runtime::DirtyFlags;
        let Some(wid) = self.window_id else { return };
        let (
            nav_items,
            active_page,
            heading,
            theme_idx,
            style_idx,
            blur,
            dock_hide,
            motion,
            contrast,
            op_frac,
            status,
        ) = {
            let app = self.shared.borrow();
            let nav_items: Vec<NavEntry> = app
                .filtered_pages()
                .into_iter()
                .map(|p| {
                    let icon = match p {
                        SettingsPage::Appearance => IconName::ColorProfile,
                        SettingsPage::Display => IconName::Display,
                        SettingsPage::UiStyle => IconName::Desktop,
                        SettingsPage::Accessibility => IconName::SettingsSliders,
                        SettingsPage::About => IconName::Information,
                    };
                    NavEntry {
                        id: p as u32,
                        label: p.label().into(),
                        icon,
                        badge: 0,
                    }
                })
                .collect();
            let active_page = app.page as u32;
            let heading = format!("{} — {}", app.page.label(), app.page.subtitle());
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
            (
                nav_items,
                active_page,
                heading,
                theme_idx,
                style_idx,
                app.settings.blur_enabled,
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

impl dl_kit::runtime::Application for SettingsRuntimeApp {
    fn on_startup(&mut self, ctx: &mut dl_kit::runtime::AppContext) {
        use dl_kit::components::*;
        use dl_kit::layout::InsetsPx;
        use dl_kit::runtime::{
            mount_root, CommandDescriptor, LayoutStyle, LengthSpec, MenuBarModel, MenuModel,
            MenuNode, UiNode, WindowOptions,
        };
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
            initial_size: dl_core::Size::new(760, 560),
            min_size: dl_core::Size::new(360, 320),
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
        let mut sidebar = SidebarNavComponent::new(Vec::new(), 0);
        sidebar.on_select = Some(Box::new(move |id| {
            if let Some(p) = SettingsPage::ALL.into_iter().find(|p| *p as u32 == id) {
                sh_nav.borrow_mut().apply_hit(HitTarget::Nav(p));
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
        let mut op_slider = SliderComponent::new("Glass Opacity", 0.5);
        op_slider.on_change = Some(Box::new(move |frac| {
            let pct = (OPACITY_MIN as f32
                + frac.clamp(0.0, 1.0) * (OPACITY_MAX - OPACITY_MIN) as f32)
                .round() as u8;
            let mut app = sh_op.borrow_mut();
            app.settings.glass_opacity_pct = pct;
            app.save("Opacity updated");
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
                UiNode::new(StackComponent::row(12).padding(InsetsPx::all(12)))
                    .key("settings-root")
                    .child(
                        UiNode::new(StackComponent::column(8))
                            .style(LayoutStyle {
                                width: LengthSpec::Fixed(200),
                                ..LayoutStyle::default()
                            })
                            .child(UiNode::new(search).key("search"))
                            .child(UiNode::new(sidebar).key("sidebar").style(LayoutStyle {
                                height: LengthSpec::Grow(1.0),
                                ..LayoutStyle::default()
                            })),
                    )
                    .child(
                        UiNode::new(SurfaceComponent::card())
                            .style(LayoutStyle {
                                width: LengthSpec::Grow(1.0),
                                height: LengthSpec::Grow(1.0),
                                ..LayoutStyle::default()
                            })
                            .child(
                                UiNode::new(StackComponent::column(10).padding(InsetsPx::all(10)))
                                    .child(
                                        UiNode::new(LabelComponent::heading("Appearance", 16.0))
                                            .key("heading"),
                                    )
                                    .child(UiNode::new(theme_seg).key("theme_seg"))
                                    .child(UiNode::new(style_seg).key("style_seg"))
                                    .child(UiNode::new(accent_well).key("accent_well"))
                                    .child(UiNode::new(blur_sw).key("blur_switch"))
                                    .child(UiNode::new(op_slider).key("opacity_slider"))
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
            );
            self.sidebar_node = win.tree.find_by_key("sidebar");
            self.heading_node = win.tree.find_by_key("heading");
            self.theme_node = win.tree.find_by_key("theme_seg");
            self.ui_style_node = win.tree.find_by_key("style_seg");
            self.blur_node = win.tree.find_by_key("blur_switch");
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
        ctx: &mut dl_kit::runtime::AppContext,
        _: dl_kit::runtime::WindowId,
        cmd: &dl_kit::runtime::CommandId,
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
    let runtime = dl_kit::runtime::AppRuntime::new(
        SettingsRuntimeApp::new(default_config_dir()),
        dl_kit::runtime::AppConfig {
            app_id: "org.dl.settings".into(),
            name: "Settings".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        dl_kit::runtime::Environment::default(),
        dl_platform_linux::services::linux_service_registry(),
    );
    if let Err(err) = dl_kit::run_application(runtime, None) {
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
            glass_opacity_pct: 55,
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
    fn multipage_controls_and_footer_never_overlap_in_landscape() {
        let dir = env::temp_dir().join(format!("dl_settings_ui_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut app = SettingsApp::new(dir.clone());
        let mut canvas = Canvas::new(640, 260, dl_ui::PixelFormat::Argb8888);
        app.render(&mut canvas);
        let view_bot = 260 - FOOTER_H as i32;
        for (rect, target) in &app.hit_targets {
            if !matches!(
                target,
                HitTarget::ResetDefaults | HitTarget::ApplyChanges | HitTarget::Nav(_)
            ) {
                assert!(
                    rect.y < view_bot,
                    "hit target leaked into footer: {rect:?} {target:?}"
                );
            }
        }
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
    fn wide_desktop_slider_wallpaper_and_search_work() {
        let dir = env::temp_dir().join(format!("dl_settings_wide_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut app = SettingsApp::new(dir.clone());
        let mut canvas = Canvas::new(1180, 524, dl_ui::PixelFormat::Argb8888);
        app.render(&mut canvas);
        let sl = app
            .slider_rect
            .expect("opacity slider rendered on wide desktop");
        assert!(app.update_opacity_from_x(sl.x + sl.width as i32, true));
        assert_eq!(load_settings(&dir).glass_opacity_pct, OPACITY_MAX);
        assert!(app.update_opacity_from_x(sl.x, true));
        assert_eq!(load_settings(&dir).glass_opacity_pct, OPACITY_MIN);

        app.search_query = "contrast".into();
        assert_eq!(app.filtered_pages(), vec![SettingsPage::Accessibility]);
        app.search_query.clear();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn touch_tap_inside_content_activates_controls() {
        let dir = env::temp_dir().join(format!("dl_settings_touch_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut app = SettingsApp::new(dir.clone());
        let mut canvas = Canvas::new(1180, 524, dl_ui::PixelFormat::Argb8888);
        app.render(&mut canvas);

        let (blur_rect, _) = app
            .hit_targets
            .iter()
            .find(|(_, t)| matches!(t, HitTarget::BlurToggle))
            .cloned()
            .expect("BlurToggle hit target");
        let tx = blur_rect.x + 12;
        let ty = blur_rect.y + 10;
        assert!(!app.on_event(AppEvent::TouchDown {
            slot: 0,
            x: tx,
            y: ty
        }));
        assert!(app.on_event(AppEvent::TouchUp { slot: 0 }));
        assert!(
            !load_settings(&dir).blur_enabled,
            "touch tap must toggle blur_enabled"
        );

        let (wp_rect, _) = app
            .hit_targets
            .iter()
            .find(|(_, t)| matches!(t, HitTarget::Wallpaper(2)))
            .cloned()
            .expect("Wallpaper(2) hit target");
        assert!(!app.on_event(AppEvent::TouchDown {
            slot: 0,
            x: wp_rect.x + 10,
            y: wp_rect.y + 10
        }));
        assert!(app.on_event(AppEvent::TouchUp { slot: 0 }));
        assert_eq!(
            load_settings(&dir).wallpaper_id,
            2,
            "touch tap must switch wallpaper"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn portrait_settings_thumbnails_never_overlap_preview() {
        for (w, h) in [(662usize, 900usize), (420, 700)] {
            let dir = env::temp_dir().join(format!("dl_settings_port_{w}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            let mut app = SettingsApp::new(dir.clone());
            let mut canvas = Canvas::new(w, h, dl_ui::PixelFormat::Argb8888);
            app.render(&mut canvas);
            let sw = sidebar_width(w as u32) as i32;
            // Sidebar Nav items are ALWAYS rendered on the left even in portrait!
            let nav_count = app
                .hit_targets
                .iter()
                .filter(|(r, t)| matches!(t, HitTarget::Nav(_)) && r.right() <= sw)
                .count();
            assert_eq!(
                nav_count, 5,
                "expected 5 vertical sidebar nav rows at {w}x{h}"
            );
            // All 4 wallpaper thumbnails stay strictly inside the content pane right of the sidebar.
            for wp_id in 0..4u8 {
                let (rect, _) = app
                    .hit_targets
                    .iter()
                    .find(|(_, t)| matches!(t, HitTarget::Wallpaper(id) if *id == wp_id))
                    .expect("wallpaper thumbnail hit target");
                assert!(
                    rect.x >= sw && rect.right() <= w as i32,
                    "wallpaper {wp_id} out of bounds at {w}x{h}: {rect:?}"
                );
            }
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
        use dl_kit::runtime::Application;
        let dir = env::temp_dir().join(format!("dl_settings_rt_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut h = dl_kit::runtime::TestHarness::new(
            SettingsRuntimeApp::new(dir.clone()),
            dl_core::Size::new(760, 560),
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
            &dl_kit::runtime::CommandId::new("settings.toggle_blur")
        ));
        assert_ne!(load_settings(&dir).blur_enabled, before);
        assert!(!h.render().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
