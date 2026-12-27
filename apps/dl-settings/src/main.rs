//! `dl-settings`: multi-page, scrollable, responsive HiDPI Wayland System Settings.
//!
//! Persists versioned `~/.config/dl/appearance.toml` atomically; every control
//! (`theme`, `accent`, `blur_enabled`, `ui_style`, `reduced_motion`,
//! `high_contrast`, `dock_auto_hide`) is real and synced live via `dl-session`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{AccentColor, ColorRgba, DesignTokens, Point, Rect, ThemeMode, UiStyle};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

pub const CONFIG_VERSION: u32 = 2;
const FOOTER_H: u32 = 38;
const TAB_BAR_H: u32 = 42;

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
    UiStyle,
    Accessibility,
    About,
}

impl SettingsPage {
    const ALL: [Self; 4] = [Self::Appearance, Self::UiStyle, Self::Accessibility, Self::About];

    const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::UiStyle => "UI Style",
            Self::Accessibility => "Accessibility",
            Self::About => "About",
        }
    }

    const fn short_label(self) -> &'static str {
        match self {
            Self::Appearance => "Style",
            Self::UiStyle => "Mode",
            Self::Accessibility => "Access",
            Self::About => "About",
        }
    }

    const fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Themes, accent color & blur",
            Self::UiStyle => "Clean desktop or app grid",
            Self::Accessibility => "Motion & contrast options",
            Self::About => "DroidLinux Desktop info",
        }
    }

    const fn icon(self) -> BootstrapIcon {
        match self {
            Self::Appearance => BootstrapIcon::Palette,
            Self::UiStyle => BootstrapIcon::Display,
            Self::Accessibility => BootstrapIcon::Eye,
            Self::About => BootstrapIcon::Layers,
        }
    }

    const fn badge_color(self) -> ColorRgba {
        match self {
            Self::Appearance => ColorRgba::rgb(52, 132, 248),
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
        "version = {}\ntheme = \"{}\"\naccent = \"{}\"\nui_style = \"{}\"\nblur_enabled = {}\nreduced_motion = {}\nhigh_contrast = {}\ndock_auto_hide = {}\n",
        s.version,
        s.theme_pref.as_str(),
        s.accent.as_str(),
        ui_style,
        s.blur_enabled,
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
        let Some((k, v)) = line.split_once('=') else { continue };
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
    Theme(ThemePref),
    Accent(AccentColor),
    BlurToggle,
    UiStyle(UiStyle),
    DockAutoHide,
    ReducedMotion,
    HighContrast,
    ResetDefaults,
}

struct SettingsApp {
    config_dir: PathBuf,
    settings: DlSettings,
    page: SettingsPage,
    scroll_y: i32,
    max_scroll: i32,
    drag: Option<(i32, i32, bool)>,
    status: String,
    logical_w: u32,
    logical_h: u32,
    scale: i32,
    hit_targets: Vec<(Rect, HitTarget)>,
}

impl SettingsApp {
    fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        Self {
            config_dir,
            settings,
            page: SettingsPage::Appearance,
            scroll_y: 0,
            max_scroll: 0,
            drag: None,
            status: "Live sync ready".into(),
            logical_w: 560,
            logical_h: 320,
            scale: 1,
            hit_targets: Vec::new(),
        }
    }

    fn save(&mut self) {
        self.status = match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => "Saved live".into(),
            Err(err) => err,
        };
    }

    fn apply_hit(&mut self, target: HitTarget) {
        match target {
            HitTarget::Nav(p) => {
                if self.page != p {
                    self.page = p;
                    self.scroll_y = 0;
                }
            }
            HitTarget::Theme(pref) => {
                self.settings.theme_pref = pref;
                self.save();
            }
            HitTarget::Accent(a) => {
                self.settings.accent = a;
                self.save();
            }
            HitTarget::BlurToggle => {
                self.settings.blur_enabled = !self.settings.blur_enabled;
                self.save();
            }
            HitTarget::UiStyle(style) => {
                self.settings.ui_style = style;
                self.save();
            }
            HitTarget::DockAutoHide => {
                self.settings.dock_auto_hide = !self.settings.dock_auto_hide;
                self.save();
            }
            HitTarget::ReducedMotion => {
                self.settings.reduced_motion = !self.settings.reduced_motion;
                self.save();
            }
            HitTarget::HighContrast => {
                self.settings.high_contrast = !self.settings.high_contrast;
                self.save();
            }
            HitTarget::ResetDefaults => {
                self.settings = DlSettings::default();
                self.save();
            }
        }
    }

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        let p = Point { x, y };
        if let Some((_, target)) = self.hit_targets.iter().find(|(r, _)| r.contains(p)).cloned() {
            self.apply_hit(target);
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
        self.scale = scale.clamp(1, 3);
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                let wide = self.logical_w >= 540 && self.logical_w * 5 >= self.logical_h * 4;
                let content_x = if wide { 160 } else { 0 };
                let view_top = if wide { 0 } else { TAB_BAR_H as i32 };
                let view_bot = self.logical_h.saturating_sub(FOOTER_H) as i32;
                if x >= content_x && y >= view_top && y < view_bot {
                    self.drag = Some((y, self.scroll_y, false));
                    return false;
                }
                self.handle_tap(x, y)
            }
            AppEvent::PointerMove { y, .. } | AppEvent::TouchMotion { y, .. } => {
                if let Some((sy, start_scroll, ref mut moved)) = self.drag {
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
                if let Some((_, _, moved)) = self.drag.take() {
                    if !moved {
                        return self.handle_tap(x, y);
                    }
                }
                false
            }
            AppEvent::TouchUp { .. } => {
                self.drag = None;
                false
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

        let sans = FontAtlas::for_face(FontFace::Sans);
        let bold = FontAtlas::for_face(FontFace::SansBold);

        let bg = if dark { ColorRgba::rgb(26, 30, 40) } else { ColorRgba::rgb(242, 245, 251) };
        let sidebar_bg = if dark { ColorRgba::rgb(32, 36, 48) } else { ColorRgba::rgb(232, 236, 246) };
        let card_top = if dark { ColorRgba::rgb(42, 48, 62) } else { ColorRgba::rgb(255, 255, 255) };
        let card_bot = if dark { ColorRgba::rgb(34, 39, 52) } else { ColorRgba::rgb(248, 250, 254) };
        let pill_off = if dark { ColorRgba::rgb(52, 58, 74) } else { ColorRgba::rgb(226, 232, 242) };
        let border = Some(if dark {
            ColorRgba::rgba(255, 255, 255, 34)
        } else {
            ColorRgba::rgba(15, 23, 42, 22)
        });
        let divider = if dark {
            ColorRgba::rgba(255, 255, 255, 24)
        } else {
            ColorRgba::rgba(15, 23, 42, 20)
        };
        let off_track = if dark {
            ColorRgba::rgb(68, 74, 90)
        } else {
            ColorRgba::rgb(206, 212, 226)
        };

        canvas.clear(bg);

        let wide = w >= 540 && w * 5 >= h * 4;
        let sidebar_w = if wide { 160u32 } else { 0 };
        let view_top = if wide { 0i32 } else { TAB_BAR_H as i32 };
        let view_bot = h.saturating_sub(FOOTER_H) as i32;
        let view_h = (view_bot - view_top).max(1) as u32;
        let content_x = sidebar_w as i32 + 20;
        let content_w = w.saturating_sub(sidebar_w + 40);
        let spacious = content_w >= 560;

        // Scrollable page body (rendered first, then clipped cleanly under header/footer bars).
        let mut cursor_y = view_top + if spacious { 18 } else { 12 } - self.scroll_y;
        let page_start = view_top + if spacious { 18 } else { 12 };

        // Page title + subtitle.
        let heading_px = if spacious { 24.0 } else { 17.0 };
        let hdr_h = if spacious { 46i32 } else { 36i32 };
        let hdr_rect = Rect::new(content_x, cursor_y, content_w, hdr_h as u32);
        if overlaps_v(hdr_rect, view_top, view_bot) {
            canvas.draw_text_ttf(
                content_x * s,
                cursor_y * s,
                self.page.label(),
                t.text_primary,
                FontFace::SansBold,
                heading_px * sf,
                Some(content_w * s as u32),
            );
            canvas.draw_text_ttf(
                content_x * s,
                (cursor_y + if spacious { 28 } else { 20 }) * s,
                self.page.subtitle(),
                t.text_secondary,
                FontFace::Sans,
                (if spacious { 12.0 } else { 10.5 }) * sf,
                Some(content_w * s as u32),
            );
        }
        cursor_y += hdr_h + 6;

        match self.page {
            SettingsPage::Appearance => {
                let show_preview = content_w >= 390;
                let prev_w = if spacious { 320u32.min(content_w * 40 / 100) } else { 148u32 };
                let prev_h = if spacious { 204u32 } else { 98u32 };
                let left_w = if show_preview { content_w.saturating_sub(prev_w + 18) } else { content_w };

                // Theme Mode: Light / Dark / Auto segmented pills.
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
                let py = cursor_y + 22;
                let gap = 8u32;
                let pw = left_w.saturating_sub(gap * 2).min(316) / 3;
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
                        canvas.fill_rounded_rect(sr(r, s), 15.0 * sf, if active { t.accent } else { pill_off }, border);
                        let fg = if active { ColorRgba::rgb(255, 255, 255) } else { t.text_primary };
                        let ic_sz = 13u32;
                        let tx = r.x + 10;
                        canvas.draw_bootstrap_icon(sr(Rect::new(tx, r.y + 8, ic_sz, ic_sz), s), icon, fg);
                        let ty = sans.centered_text_y(r.y * s, r.height * s as u32, 11.5 * sf);
                        canvas.draw_text_ttf(
                            (tx + 17) * s,
                            ty,
                            label,
                            fg,
                            if active { FontFace::SansBold } else { FontFace::Sans },
                            11.5 * sf,
                            Some((r.width.saturating_sub(30)) * s as u32),
                        );
                        self.hit_targets.push((r, HitTarget::Theme(pref)));
                    }
                }

                // Live miniature desktop preview on right side of Appearance pane.
                if show_preview {
                    let prev = Rect::new(content_x + left_w as i32 + 18, cursor_y - if spacious { 18 } else { 0 }, prev_w, prev_h);
                    if overlaps_v(prev, view_top, view_bot) {
                        let (ptop, pbot) = if dark {
                            (ColorRgba::rgb(30, 40, 78), ColorRgba::rgb(164, 86, 84))
                        } else {
                            (ColorRgba::rgb(112, 168, 236), ColorRgba::rgb(246, 204, 168))
                        };
                        canvas.fill_rounded_rect_shadow(sr(prev, s), 11.0 * sf, 10.0 * sf, 4 * s, 86);
                        canvas.fill_rounded_rect_gradient(sr(prev, s), 11.0 * sf, ptop, pbot, border, Some(ColorRgba::rgba(255, 255, 255, 92)));
                        // Mini top bar
                        let mtb_h = if spacious { 14 } else { 9 };
                        canvas.fill_rounded_rect(
                            sr(Rect::new(prev.x + 1, prev.y + 1, prev.width - 2, mtb_h), s),
                            4.0 * sf,
                            ColorRgba::rgba(12, 18, 42, if dark { 76 } else { 32 }),
                            None,
                        );
                        // Mini window + left traffic dots
                        let mw = Rect::new(prev.x + prev.width as i32 / 8, prev.y + mtb_h as i32 + 12, prev.width * 3 / 4, prev_h / 2);
                        canvas.fill_rounded_rect_shadow(sr(mw, s), 7.0 * sf, 6.0 * sf, 3 * s, 72);
                        canvas.fill_rounded_rect(
                            sr(mw, s),
                            7.0 * sf,
                            if dark { ColorRgba::rgba(26, 30, 42, 236) } else { ColorRgba::rgba(255, 255, 255, 240) },
                            Some(t.accent),
                        );
                        let dd = if spacious { 6 } else { 5 };
                        for (di, col) in [
                            ColorRgba::rgb(255, 99, 91),
                            ColorRgba::rgb(255, 196, 54),
                            ColorRgba::rgb(46, 210, 78),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            canvas.fill_rounded_rect(
                                sr(Rect::new(mw.x + 8 + (di as i32) * (dd as i32 + 4), mw.y + 6, dd, dd), s),
                                dd as f32 * 0.5 * sf,
                                col,
                                None,
                            );
                        }
                        // Mini frosted glass dock
                        let md_h = if spacious { 20 } else { 12 };
                        let md = Rect::new(prev.x + prev.width as i32 / 6, prev.bottom() - md_h as i32 - 8, prev.width * 2 / 3, md_h);
                        canvas.fill_rounded_rect(sr(md, s), 6.0 * sf, ColorRgba::rgba(255, 255, 255, if dark { 42 } else { 96 }), border);
                        let icon_cnt = if spacious { 6 } else { 4 };
                        let mi_s = md_h.saturating_sub(6);
                        let mi_step = (md.width.saturating_sub(14)) / icon_cnt;
                        for di in 0..icon_cnt {
                            canvas.fill_rounded_rect(
                                sr(Rect::new(md.x + 8 + (di * mi_step) as i32, md.y + 3, mi_s, mi_s), s),
                                3.0 * sf,
                                if di == 0 { t.accent } else { ColorRgba::rgba(255, 255, 255, 214) },
                                None,
                            );
                        }
                    }
                }
                cursor_y += 66;

                // Accent Color: 8 real live swatches.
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
                let sy = cursor_y + 24;
                let sw_d = if spacious { 26u32 } else { 22u32 };
                let sw_step = ((left_w.saturating_sub(sw_d)) / 7).clamp(26, 36);
                for (i, ac) in AccentColor::ALL.into_iter().enumerate() {
                    let sr_rect = Rect::new(content_x + (i as u32 * sw_step) as i32, sy, sw_d, sw_d);
                    if overlaps_v(sr_rect, view_top, view_bot) {
                        if self.settings.accent == ac {
                            let ring = Rect::new(sr_rect.x - 3, sr_rect.y - 3, sr_rect.width + 6, sr_rect.height + 6);
                            canvas.fill_rounded_rect(sr(ring, s), (sw_d as f32 * 0.5 + 3.0) * sf, ColorRgba::rgba(255, 255, 255, 0), Some(ac.color(mode)));
                        }
                        canvas.fill_rounded_rect(sr(sr_rect, s), (sw_d as f32 * 0.5) * sf, ac.color(mode), Some(ColorRgba::rgba(255, 255, 255, 92)));
                        self.hit_targets.push((
                            Rect::new(sr_rect.x - 4, sr_rect.y - 4, sr_rect.width + 8, sr_rect.height + 8),
                            HitTarget::Accent(ac),
                        ));
                    }
                }
                cursor_y += if spacious { 136 } else { 62 };

                if spacious {
                    // Bottom 3 real-state cards row matching the 720-unit desktop blueprint.
                    let cgap = 12u32;
                    let cw = content_w.saturating_sub(cgap * 2) / 3;
                    let ch = 126u32;

                    // Card 1: Transparency & Blur (live toggle)
                    let c1 = Rect::new(content_x, cursor_y, cw, ch);
                    if overlaps_v(c1, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(sr(c1, s), 12.0 * sf, card_top, card_bot, border, None);
                        canvas.draw_text_ttf((c1.x + 14) * s, (c1.y + 12) * s, "Transparency & Blur", t.text_primary, FontFace::SansBold, 12.0 * sf, Some((cw.saturating_sub(28)) * s as u32));
                        canvas.draw_text_ttf((c1.x + 14) * s, (c1.y + 30) * s, "Real GLES2 Gaussian backdrop", t.text_secondary, FontFace::Sans, 10.0 * sf, Some((cw.saturating_sub(28)) * s as u32));
                        let sw_row = Rect::new(c1.x + 14, c1.y + 66, cw.saturating_sub(28), 36);
                        canvas.draw_text_ttf(sw_row.x * s, sans.centered_text_y(sw_row.y * s, sw_row.height * s as u32, 11.5 * sf), "Enable Blur", t.text_primary, FontFace::Sans, 11.5 * sf, Some((cw.saturating_sub(80)) * s as u32));
                        canvas.draw_toggle_switch(sr(Rect::new(c1.right() - 48, sw_row.y + 8, 34, 19), s), self.settings.blur_enabled, t.accent, off_track);
                        self.hit_targets.push((c1, HitTarget::BlurToggle));
                    }

                    // Card 2: Visual Effects (live toggles!)
                    let c2 = Rect::new(content_x + (cw + cgap) as i32, cursor_y, cw, ch);
                    if overlaps_v(c2, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(sr(c2, s), 12.0 * sf, card_top, card_bot, border, None);
                        canvas.draw_text_ttf((c2.x + 14) * s, (c2.y + 12) * s, "Visual Effects", t.text_primary, FontFace::SansBold, 12.0 * sf, Some((cw.saturating_sub(28)) * s as u32));
                        for (ri, (label, on, hit)) in [
                            ("Dock Auto-Hide", self.settings.dock_auto_hide, HitTarget::DockAutoHide),
                            ("Reduced Motion", self.settings.reduced_motion, HitTarget::ReducedMotion),
                            ("High Contrast", self.settings.high_contrast, HitTarget::HighContrast),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let row = Rect::new(c2.x + 12, c2.y + 38 + (ri as i32) * 26, cw.saturating_sub(24), 24);
                            canvas.draw_text_ttf((row.x + 2) * s, sans.centered_text_y(row.y * s, row.height * s as u32, 11.0 * sf), label, t.text_primary, FontFace::Sans, 11.0 * sf, Some((cw.saturating_sub(72)) * s as u32));
                            canvas.draw_toggle_switch(sr(Rect::new(row.right() - 36, row.y + 2, 34, 19), s), on, t.accent, off_track);
                            self.hit_targets.push((row, hit));
                        }
                    }

                    // Card 3: Font & Text (real bundled font/icon details)
                    let c3 = Rect::new(content_x + ((cw + cgap) * 2) as i32, cursor_y, cw, ch);
                    if overlaps_v(c3, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(sr(c3, s), 12.0 * sf, card_top, card_bot, border, None);
                        canvas.draw_text_ttf((c3.x + 14) * s, (c3.y + 12) * s, "Font & Icons", t.text_primary, FontFace::SansBold, 12.0 * sf, Some((cw.saturating_sub(28)) * s as u32));
                        for (li, text) in [
                            "Inter 4.1 & Display",
                            "JetBrains Mono 2.304",
                            "Bootstrap Icons 1.13.2",
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            canvas.draw_text_ttf(
                                (c3.x + 14) * s,
                                (c3.y + 42 + (li as i32) * 24) * s,
                                text,
                                if li == 0 { t.text_primary } else { t.text_secondary },
                                FontFace::Sans,
                                11.0 * sf,
                                Some((cw.saturating_sub(28)) * s as u32),
                            );
                        }
                    }
                    cursor_y += ch as i32 + 12;
                } else {
                    // Compact Transparency & Blur card (live toggle!).
                    let card = Rect::new(content_x, cursor_y, content_w, 48);
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(sr(card, s), 12.0 * sf, card_top, card_bot, border, None);
                        let badge = Rect::new(card.x + 10, card.y + 10, 28, 28);
                        canvas.fill_rounded_rect(sr(badge, s), 8.0 * sf, t.accent, None);
                        canvas.draw_bootstrap_icon(sr(Rect::new(badge.x + 6, badge.y + 6, 16, 16), s), BootstrapIcon::BrightnessHigh, ColorRgba::rgb(255, 255, 255));
                        let ly = sans.centered_text_y(card.y * s, card.height * s as u32, 12.5 * sf);
                        canvas.draw_text_ttf(
                            (card.x + 48) * s,
                            ly,
                            "Liquid Glass Blur",
                            t.text_primary,
                            FontFace::Sans,
                            12.5 * sf,
                            Some((card.width.saturating_sub(110)) * s as u32),
                        );
                        let sw = Rect::new(card.right() - 46, card.y + 14, 34, 19);
                        canvas.draw_toggle_switch(sr(sw, s), self.settings.blur_enabled, t.accent, off_track);
                        self.hit_targets.push((card, HitTarget::BlurToggle));
                    }
                    cursor_y += 58;
                }
            }
            SettingsPage::UiStyle => {
                let gap = 12u32;
                let half = content_w.saturating_sub(gap) / 2;
                for (i, (style, icon, icon_c, title, sub)) in [
                    (UiStyle::Desktop, BootstrapIcon::Display, ColorRgba::rgb(46, 128, 248), "Desktop", "Clean wallpaper"),
                    (UiStyle::Mobile, BootstrapIcon::Phone, ColorRgba::rgb(124, 92, 236), "Mobile", "Scrollable grid"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(content_x + (i as u32 * (half + gap)) as i32, cursor_y, half, 82);
                    let sel = self.settings.ui_style == style;
                    if overlaps_v(r, view_top, view_bot) {
                        canvas.fill_rounded_rect_shadow(sr(r, s), 13.0 * sf, 6.0 * sf, 2 * s, 72);
                        canvas.fill_rounded_rect_gradient(
                            sr(r, s),
                            13.0 * sf,
                            if sel { t.accent } else { card_top },
                            if sel { t.accent } else { card_bot },
                            if sel { Some(ColorRgba::rgba(255, 255, 255, 130)) } else { border },
                            Some(ColorRgba::rgba(255, 255, 255, if sel { 90 } else { 40 })),
                        );
                        let sq = Rect::new(r.x + 12, r.y + 12, 28, 28);
                        canvas.fill_rounded_rect(
                            sr(sq, s),
                            8.0 * sf,
                            if sel { ColorRgba::rgba(255, 255, 255, 58) } else { icon_c },
                            None,
                        );
                        canvas.draw_bootstrap_icon(sr(Rect::new(sq.x + 6, sq.y + 6, 16, 16), s), icon, ColorRgba::rgb(255, 255, 255));
                        if sel {
                            canvas.draw_bootstrap_icon(sr(Rect::new(r.right() - 26, r.y + 12, 16, 16), s), BootstrapIcon::Check, ColorRgba::rgb(255, 255, 255));
                        }
                        let fg = if sel { ColorRgba::rgb(255, 255, 255) } else { t.text_primary };
                        let sc = if sel { ColorRgba::rgba(255, 255, 255, 220) } else { t.text_secondary };
                        canvas.draw_text_ttf((r.x + 12) * s, (r.y + 46) * s, title, fg, FontFace::SansBold, 13.0 * sf, Some((r.width.saturating_sub(20)) * s as u32));
                        canvas.draw_text_ttf((r.x + 12) * s, (r.y + 62) * s, sub, sc, FontFace::Sans, 10.5 * sf, Some((r.width.saturating_sub(20)) * s as u32));
                        self.hit_targets.push((r, HitTarget::UiStyle(style)));
                    }
                }
                cursor_y += 94;

                let card = Rect::new(content_x, cursor_y, content_w, 48);
                if overlaps_v(card, view_top, view_bot) {
                    canvas.fill_rounded_rect_gradient(sr(card, s), 12.0 * sf, card_top, card_bot, border, None);
                    let badge = Rect::new(card.x + 10, card.y + 10, 28, 28);
                    canvas.fill_rounded_rect(sr(badge, s), 8.0 * sf, ColorRgba::rgb(24, 178, 152), None);
                    canvas.draw_bootstrap_icon(sr(Rect::new(badge.x + 6, badge.y + 6, 16, 16), s), BootstrapIcon::Layers, ColorRgba::rgb(255, 255, 255));
                    let ly = sans.centered_text_y(card.y * s, card.height * s as u32, 12.5 * sf);
                    canvas.draw_text_ttf((card.x + 48) * s, ly, "Dock Auto-Hide", t.text_primary, FontFace::Sans, 12.5 * sf, Some((card.width.saturating_sub(110)) * s as u32));
                    let sw = Rect::new(card.right() - 54, card.y + 12, 42, 24);
                    canvas.draw_toggle_switch(sr(sw, s), self.settings.dock_auto_hide, t.accent, off_track);
                    self.hit_targets.push((card, HitTarget::DockAutoHide));
                }
                cursor_y += 58;
            }
            SettingsPage::Accessibility => {
                for (ic, bc, label, on, hit) in [
                    (BootstrapIcon::Eye, ColorRgba::rgb(246, 152, 42), "Reduced Motion", self.settings.reduced_motion, HitTarget::ReducedMotion),
                    (BootstrapIcon::Palette, ColorRgba::rgb(148, 92, 242), "High Contrast", self.settings.high_contrast, HitTarget::HighContrast),
                ] {
                    let card = Rect::new(content_x, cursor_y, content_w, 50);
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(sr(card, s), 12.0 * sf, card_top, card_bot, border, None);
                        let badge = Rect::new(card.x + 10, card.y + 11, 28, 28);
                        canvas.fill_rounded_rect(sr(badge, s), 8.0 * sf, bc, None);
                        canvas.draw_bootstrap_icon(sr(Rect::new(badge.x + 6, badge.y + 6, 16, 16), s), ic, ColorRgba::rgb(255, 255, 255));
                        let ly = sans.centered_text_y(card.y * s, card.height * s as u32, 12.5 * sf);
                        canvas.draw_text_ttf((card.x + 48) * s, ly, label, t.text_primary, FontFace::Sans, 12.5 * sf, Some((card.width.saturating_sub(110)) * s as u32));
                        let sw = Rect::new(card.right() - 54, card.y + 13, 42, 24);
                        canvas.draw_toggle_switch(sr(sw, s), on, t.accent, off_track);
                        self.hit_targets.push((card, hit));
                    }
                    cursor_y += 58;
                }
            }
            SettingsPage::About => {
                for (k, v) in [
                    ("Desktop", "DroidLinux Desktop (dl) 0.2.0"),
                    ("Typography", "Inter 4.1 & JetBrains Mono 2.304"),
                    ("Icons", "Bootstrap Icons 1.13.2 (MIT)"),
                    ("Config", &self.config_dir.to_string_lossy().into_owned()),
                ] {
                    let card = Rect::new(content_x, cursor_y, content_w, 40);
                    if overlaps_v(card, view_top, view_bot) {
                        canvas.fill_rounded_rect_gradient(sr(card, s), 10.0 * sf, card_top, card_bot, border, None);
                        let ky = bold.centered_text_y(card.y * s, card.height * s as u32, 11.5 * sf);
                        canvas.draw_text_ttf((card.x + 12) * s, ky, k, t.text_secondary, FontFace::SansBold, 11.5 * sf, Some(90 * s as u32));
                        canvas.draw_text_ttf((card.x + 96) * s, ky, v, t.text_primary, FontFace::Sans, 11.5 * sf, Some((card.width.saturating_sub(106)) * s as u32));
                    }
                    cursor_y += 46;
                }
            }
        }

        let content_h = (cursor_y - (page_start - self.scroll_y) + 12).max(0) as u32;
        self.max_scroll = content_h.saturating_sub(view_h) as i32;
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll);

        // Scrollbar thumb inside right viewport edge when scrollable.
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

        // Fixed sidebar (wide) or pill tab bar (compact portrait) masks scrolled top edge cleanly.
        if wide {
            canvas.fill_rect(sr(Rect::new(0, 0, sidebar_w, h.saturating_sub(FOOTER_H)), s), sidebar_bg);
            canvas.fill_rect(sr(Rect::new(sidebar_w as i32 - 1, 0, 1, h.saturating_sub(FOOTER_H)), s), divider);
            for (i, p) in SettingsPage::ALL.into_iter().enumerate() {
                let ry = 12 + (i as i32) * 38;
                let row = Rect::new(10, ry, sidebar_w - 20, 32);
                let active = self.page == p;
                if active {
                    canvas.fill_rounded_rect(sr(row, s), 9.0 * sf, t.accent, None);
                }
                let badge = Rect::new(row.x + 7, row.y + 5, 22, 22);
                canvas.fill_rounded_rect(
                    sr(badge, s),
                    6.0 * sf,
                    if active { ColorRgba::rgba(255, 255, 255, 58) } else { p.badge_color() },
                    None,
                );
                canvas.draw_bootstrap_icon(
                    sr(Rect::new(badge.x + 4, badge.y + 4, 14, 14), s),
                    p.icon(),
                    ColorRgba::rgb(255, 255, 255),
                );
                let fg = if active { ColorRgba::rgb(255, 255, 255) } else { t.text_primary };
                let ly = sans.centered_text_y(row.y * s, row.height * s as u32, 12.0 * sf);
                canvas.draw_text_ttf(
                    (row.x + 35) * s,
                    ly,
                    p.label(),
                    fg,
                    if active { FontFace::SansBold } else { FontFace::Sans },
                    12.0 * sf,
                    Some((row.width.saturating_sub(40)) * s as u32),
                );
                self.hit_targets.push((row, HitTarget::Nav(p)));
            }
        } else {
            canvas.fill_rect(sr(Rect::new(0, 0, w, TAB_BAR_H), s), sidebar_bg);
            canvas.fill_rect(sr(Rect::new(0, TAB_BAR_H as i32 - 1, w, 1), s), divider);
            let gap = 6u32;
            let tw = w.saturating_sub(16 + gap * 3) / 4;
            for (i, p) in SettingsPage::ALL.into_iter().enumerate() {
                let tab = Rect::new(8 + (i as u32 * (tw + gap)) as i32, 7, tw, 28);
                let active = self.page == p;
                canvas.fill_rounded_rect(
                    sr(tab, s),
                    14.0 * sf,
                    if active { t.accent } else { pill_off },
                    None,
                );
                canvas.draw_text_ttf_centered(
                    sr(tab, s),
                    p.short_label(),
                    if active { ColorRgba::rgb(255, 255, 255) } else { t.text_primary },
                    FontFace::SansBold,
                    11.0 * sf,
                    false,
                );
                self.hit_targets.push((tab, HitTarget::Nav(p)));
            }
        }

        // Fixed footer bar (NEVER overlaps scrollable body!).
        let footer = Rect::new(0, view_bot, w, FOOTER_H);
        canvas.fill_rect(sr(footer, s), sidebar_bg);
        canvas.fill_rect(sr(Rect::new(0, view_bot, w, 1), s), divider);
        let reset = Rect::new(12, view_bot + 7, 74, 24);
        canvas.fill_rounded_rect(sr(reset, s), 12.0 * sf, pill_off, border);
        canvas.draw_text_ttf_centered(sr(reset, s), "Reset", t.text_primary, FontFace::SansBold, 10.5 * sf, false);
        self.hit_targets.push((reset, HitTarget::ResetDefaults));

        canvas.draw_bootstrap_icon(
            sr(Rect::new(reset.right() + 12, view_bot + 12, 13, 13), s),
            BootstrapIcon::ShieldCheck,
            t.accent,
        );
        let sy = sans.centered_text_y(view_bot * s, FOOTER_H * s as u32, 10.5 * sf);
        canvas.draw_text_ttf(
            (reset.right() + 30) * s,
            sy,
            &self.status,
            t.text_secondary,
            FontFace::Sans,
            10.5 * sf,
            Some((w.saturating_sub(124)) * s as u32),
        );
    }
}

fn main() {
    let mut app = SettingsApp::new(default_config_dir());
    if let Err(err) = run_app(&mut app, None) {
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
            if !matches!(target, HitTarget::ResetDefaults | HitTarget::Nav(_)) {
                assert!(rect.y < view_bot, "hit target leaked into footer: {rect:?} {target:?}");
            }
        }
        // Switch to UI Style page and toggle Mobile mode.
        app.apply_hit(HitTarget::Nav(SettingsPage::UiStyle));
        app.apply_hit(HitTarget::UiStyle(UiStyle::Mobile));
        assert_eq!(load_settings(&dir).ui_style, UiStyle::Mobile);
        // Switch accent & blur on Appearance page.
        app.apply_hit(HitTarget::Nav(SettingsPage::Appearance));
        app.apply_hit(HitTarget::Accent(AccentColor::Teal));
        app.apply_hit(HitTarget::BlurToggle);
        let saved = load_settings(&dir);
        assert_eq!(saved.accent, AccentColor::Teal);
        assert!(!saved.blur_enabled);
        let _ = fs::remove_dir_all(&dir);
    }
}
