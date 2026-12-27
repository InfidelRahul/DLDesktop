//! `dl-settings`: HiDPI Wayland settings app styled after modern desktop
//! System Settings with Bootstrap Icons, visual Light/Dark preview cards,
//! macOS/iOS pill toggle switches, and atomic `~/.config/dl/appearance.toml`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Point, Rect, ThemeMode, UiStyle};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

pub const CONFIG_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlSettings {
    pub version: u32,
    pub theme: ThemeMode,
    pub ui_style: UiStyle,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub dock_auto_hide: bool,
}

impl Default for DlSettings {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme: ThemeMode::Dark,
            ui_style: UiStyle::Desktop,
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
    let theme = match s.theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    let ui_style = match s.ui_style {
        UiStyle::Desktop => "desktop",
        UiStyle::Mobile => "mobile",
    };
    format!(
        "version = {}\ntheme = \"{}\"\nui_style = \"{}\"\nreduced_motion = {}\nhigh_contrast = {}\ndock_auto_hide = {}\n",
        s.version, theme, ui_style, s.reduced_motion, s.high_contrast, s.dock_auto_hide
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
                s.theme = if val.eq_ignore_ascii_case("light") {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
            }
            "ui_style" => {
                s.ui_style = if val.eq_ignore_ascii_case("mobile") {
                    UiStyle::Mobile
                } else {
                    UiStyle::Desktop
                };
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

#[derive(Clone, Copy)]
struct Layout {
    content_x: i32,
    content_w: u32,
    sidebar_w: u32,
    desktop_btn: Rect,
    mobile_btn: Rect,
    dark_card: Rect,
    light_card: Rect,
    row_reduced: Rect,
    row_contrast: Rect,
    row_dock: Rect,
}

struct SettingsApp {
    config_dir: PathBuf,
    settings: DlSettings,
    status: String,
    logical_w: u32,
    logical_h: u32,
    scale: i32,
}

impl SettingsApp {
    fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        let status = format!("Synced: {}", config_dir.display());
        Self {
            config_dir,
            settings,
            status,
            logical_w: 380,
            logical_h: 560,
            scale: 1,
        }
    }

    fn save(&mut self) {
        self.status = match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => "Saved — updates desktop live".into(),
            Err(err) => err,
        };
    }

    fn compute_layout(w: u32) -> Layout {
        let wide = w >= 540;
        let sidebar_w = if wide { 164u32 } else { 0 };
        let content_x = sidebar_w as i32 + 16;
        let content_w = w.saturating_sub(sidebar_w + 32);
        let gap = 12u32;
        let half = content_w.saturating_sub(gap) / 2;

        let ui_y = 76;
        let desktop_btn = Rect::new(content_x, ui_y, half, 78);
        let mobile_btn = Rect::new(content_x + (half + gap) as i32, ui_y, half, 78);

        let theme_y = 188;
        let dark_card = Rect::new(content_x, theme_y, half, 82);
        let light_card = Rect::new(content_x + (half + gap) as i32, theme_y, half, 82);

        let rows_y = 304;
        let row_h = 52u32;
        let row_reduced = Rect::new(content_x, rows_y, content_w, row_h);
        let row_contrast = Rect::new(content_x, rows_y + (row_h + 1) as i32, content_w, row_h);
        let row_dock = Rect::new(content_x, rows_y + ((row_h + 1) * 2) as i32, content_w, row_h);

        Layout {
            content_x,
            content_w,
            sidebar_w,
            desktop_btn,
            mobile_btn,
            dark_card,
            light_card,
            row_reduced,
            row_contrast,
            row_dock,
        }
    }

    fn ui_style_buttons(w: u32) -> (Rect, Rect) {
        let l = Self::compute_layout(w);
        (l.desktop_btn, l.mobile_btn)
    }

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        let l = Self::compute_layout(self.logical_w);
        let p = Point { x, y };
        if l.desktop_btn.contains(p) {
            self.settings.ui_style = UiStyle::Desktop;
            self.save();
            return true;
        }
        if l.mobile_btn.contains(p) {
            self.settings.ui_style = UiStyle::Mobile;
            self.save();
            return true;
        }
        if l.dark_card.contains(p) {
            self.settings.theme = ThemeMode::Dark;
            self.save();
            return true;
        }
        if l.light_card.contains(p) {
            self.settings.theme = ThemeMode::Light;
            self.save();
            return true;
        }
        if l.row_reduced.contains(p) {
            self.settings.reduced_motion = !self.settings.reduced_motion;
            self.save();
            return true;
        }
        if l.row_contrast.contains(p) {
            self.settings.high_contrast = !self.settings.high_contrast;
            self.save();
            return true;
        }
        if l.row_dock.contains(p) {
            self.settings.dock_auto_hide = !self.settings.dock_auto_hide;
            self.save();
            return true;
        }
        false
    }
}

fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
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
                self.handle_tap(x, y)
            }
            AppEvent::Resize { width, height } => {
                self.logical_w = width;
                self.logical_h = height;
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let dark = self.settings.theme == ThemeMode::Dark;
        let t = DesignTokens::for_mode(self.settings.theme);
        let w = (canvas.width() / s as usize) as u32;
        let h = (canvas.height() / s as usize) as u32;
        self.logical_w = w;
        self.logical_h = h;
        let l = Self::compute_layout(w);
        let sans = FontAtlas::for_face(FontFace::Sans);
        let bold = FontAtlas::for_face(FontFace::SansBold);

        let bg = if dark { ColorRgba::rgb(24, 28, 36) } else { ColorRgba::rgb(242, 245, 250) };
        let card_top = if dark { ColorRgba::rgb(38, 44, 56) } else { ColorRgba::rgb(255, 255, 255) };
        let card_bot = if dark { ColorRgba::rgb(32, 37, 48) } else { ColorRgba::rgb(249, 251, 254) };
        let border = Some(if dark {
            ColorRgba::rgba(255, 255, 255, 32)
        } else {
            ColorRgba::rgba(15, 23, 42, 22)
        });
        let divider = if dark {
            ColorRgba::rgba(255, 255, 255, 22)
        } else {
            ColorRgba::rgba(15, 23, 42, 18)
        };
        let off_track = if dark {
            ColorRgba::rgb(62, 68, 82)
        } else {
            ColorRgba::rgb(208, 214, 226)
        };

        canvas.clear(bg);

        // Wide sidebar (authentic desktop System Settings layout).
        if l.sidebar_w > 0 {
            let sb_bg = if dark { ColorRgba::rgb(30, 34, 44) } else { ColorRgba::rgb(232, 236, 244) };
            canvas.fill_rect(sr(Rect::new(0, 0, l.sidebar_w, h), s), sb_bg);
            canvas.fill_rect(sr(Rect::new(l.sidebar_w as i32 - 1, 0, 1, h), s), divider);
            let nav_items = [
                (BootstrapIcon::Display, ColorRgba::rgb(52, 132, 248), "UI Style", true),
                (BootstrapIcon::Palette, ColorRgba::rgb(142, 96, 244), "Appearance", false),
                (BootstrapIcon::Layers, ColorRgba::rgb(24, 178, 152), "Dock & Bar", false),
                (BootstrapIcon::Eye, ColorRgba::rgb(246, 152, 42), "Accessibility", false),
            ];
            for (i, (ic, badge_c, label, active)) in nav_items.into_iter().enumerate() {
                let ry = 56 + (i as i32) * 40;
                let row = Rect::new(10, ry, l.sidebar_w - 20, 32);
                if active {
                    canvas.fill_rounded_rect(sr(row, s), 9.0 * sf, t.accent, None);
                }
                let badge = Rect::new(row.x + 7, row.y + 5, 22, 22);
                canvas.fill_rounded_rect(sr(badge, s), 6.0 * sf, badge_c, None);
                canvas.draw_bootstrap_icon(
                    sr(Rect::new(badge.x + 4, badge.y + 4, 14, 14), s),
                    ic,
                    ColorRgba::rgb(255, 255, 255),
                );
                let fg = if active { ColorRgba::rgb(255, 255, 255) } else { t.text_primary };
                let ly = sans.centered_text_y(row.y * s, row.height * s as u32, 12.5 * sf);
                canvas.draw_text_ttf(
                    (row.x + 36) * s,
                    ly,
                    label,
                    fg,
                    if active { FontFace::SansBold } else { FontFace::Sans },
                    12.5 * sf,
                    Some((row.width.saturating_sub(42)) * s as u32),
                );
            }
        }

        // Top header bar with subtle divider.
        let hdr = Rect::new(l.sidebar_w as i32, 0, w.saturating_sub(l.sidebar_w), 48);
        canvas.fill_rect(sr(hdr, s), if dark { ColorRgba::rgb(30, 35, 45) } else { ColorRgba::rgb(252, 253, 255) });
        canvas.fill_rect(sr(Rect::new(hdr.x, 47, hdr.width, 1), s), divider);
        let h_badge = Rect::new(l.content_x, 11, 26, 26);
        canvas.fill_rounded_rect_gradient(
            sr(h_badge, s),
            7.0 * sf,
            ColorRgba::rgb(138, 152, 174),
            ColorRgba::rgb(72, 82, 102),
            Some(ColorRgba::rgba(255, 255, 255, 86)),
            None,
        );
        canvas.draw_bootstrap_icon(
            sr(Rect::new(h_badge.x + 5, h_badge.y + 5, 16, 16), s),
            BootstrapIcon::Gear,
            ColorRgba::rgb(255, 255, 255),
        );
        let title_y = bold.centered_text_y(0, 48 * s as u32, 15.5 * sf);
        canvas.draw_text_ttf(
            (l.content_x + 34) * s,
            title_y,
            "Settings",
            t.text_primary,
            FontFace::SansBold,
            15.5 * sf,
            Some((l.content_w.saturating_sub(36)) * s as u32),
        );

        // Section 1: UI Style (Desktop vs. Mobile).
        canvas.draw_text_ttf(
            l.content_x * s,
            56 * s,
            "UI Style",
            t.text_secondary,
            FontFace::SansBold,
            11.5 * sf,
            Some(l.content_w * s as u32),
        );
        for (rect, icon, icon_c, title, subtitle, selected) in [
            (
                l.desktop_btn,
                BootstrapIcon::Display,
                ColorRgba::rgb(46, 128, 248),
                "Desktop",
                "Clean wallpaper",
                self.settings.ui_style == UiStyle::Desktop,
            ),
            (
                l.mobile_btn,
                BootstrapIcon::Phone,
                ColorRgba::rgb(124, 92, 236),
                "Mobile",
                "Scrollable grid",
                self.settings.ui_style == UiStyle::Mobile,
            ),
        ] {
            let (top_c, bot_c) = if selected {
                (ColorRgba::rgb(78, 152, 255), ColorRgba::rgb(32, 108, 238))
            } else {
                (card_top, card_bot)
            };
            canvas.fill_rounded_rect_shadow(sr(rect, s), 14.0 * sf, 6.0 * sf, 2 * s, if dark { 88 } else { 42 });
            canvas.fill_rounded_rect_gradient(
                sr(rect, s),
                14.0 * sf,
                top_c,
                bot_c,
                Some(if selected {
                    ColorRgba::rgba(255, 255, 255, 118)
                } else {
                    border.unwrap()
                }),
                Some(ColorRgba::rgba(255, 255, 255, if selected { 96 } else { 52 })),
            );
            let sq = Rect::new(rect.x + 12, rect.y + 12, 30, 30);
            canvas.fill_rounded_rect(
                sr(sq, s),
                8.0 * sf,
                if selected { ColorRgba::rgba(255, 255, 255, 58) } else { icon_c },
                None,
            );
            canvas.draw_bootstrap_icon(
                sr(Rect::new(sq.x + 7, sq.y + 7, 16, 16), s),
                icon,
                ColorRgba::rgb(255, 255, 255),
            );
            if selected {
                canvas.draw_bootstrap_icon(
                    sr(Rect::new(rect.right() - 26, rect.y + 12, 16, 16), s),
                    BootstrapIcon::Check,
                    ColorRgba::rgb(255, 255, 255),
                );
            }
            let fg = if selected { ColorRgba::rgb(255, 255, 255) } else { t.text_primary };
            let sub = if selected { ColorRgba::rgba(255, 255, 255, 222) } else { t.text_secondary };
            canvas.draw_text_ttf(
                (rect.x + 12) * s,
                (rect.y + 46) * s,
                title,
                fg,
                FontFace::SansBold,
                13.0 * sf,
                Some((rect.width.saturating_sub(20)) * s as u32),
            );
            canvas.draw_text_ttf(
                (rect.x + 12) * s,
                (rect.y + 61) * s,
                subtitle,
                sub,
                FontFace::Sans,
                10.5 * sf,
                Some((rect.width.saturating_sub(20)) * s as u32),
            );
        }

        // Section 2: Appearance visual preview cards (Dark twilight / Light coastal).
        canvas.draw_text_ttf(
            l.content_x * s,
            168 * s,
            "Appearance",
            t.text_secondary,
            FontFace::SansBold,
            11.5 * sf,
            Some(l.content_w * s as u32),
        );
        for (rect, label, is_dark_card, selected) in [
            (l.dark_card, "Dark", true, self.settings.theme == ThemeMode::Dark),
            (l.light_card, "Light", false, self.settings.theme == ThemeMode::Light),
        ] {
            canvas.fill_rounded_rect_shadow(sr(rect, s), 13.0 * sf, 6.0 * sf, 2 * s, if dark { 80 } else { 38 });
            canvas.fill_rounded_rect_gradient(
                sr(rect, s),
                13.0 * sf,
                card_top,
                card_bot,
                Some(if selected { t.accent } else { border.unwrap() }),
                None,
            );
            let thumb = Rect::new(rect.x + 6, rect.y + 6, rect.width.saturating_sub(12), 50);
            let (ptop, pbot) = if is_dark_card {
                (ColorRgba::rgb(26, 38, 74), ColorRgba::rgb(142, 76, 88))
            } else {
                (ColorRgba::rgb(138, 186, 240), ColorRgba::rgb(246, 214, 186))
            };
            canvas.fill_rounded_rect_gradient(sr(thumb, s), 9.0 * sf, ptop, pbot, border, None);
            // Tiny mock window inside preview card to communicate theme mood immediately.
            let mini_win = Rect::new(thumb.x + 12, thumb.y + 12, thumb.width.saturating_sub(24), 28);
            canvas.fill_rounded_rect(
                sr(mini_win, s),
                5.0 * sf,
                if is_dark_card {
                    ColorRgba::rgba(28, 34, 46, 232)
                } else {
                    ColorRgba::rgba(255, 255, 255, 238)
                },
                border,
            );
            canvas.draw_text_ttf_centered(
                sr(Rect::new(rect.x, rect.y + 58, rect.width, 20), s),
                label,
                if selected { t.accent } else { t.text_primary },
                FontFace::SansBold,
                11.5 * sf,
                false,
            );
        }

        // Section 3: Grouped preferences card with colored squircle Bootstrap Icons & toggle switches.
        canvas.draw_text_ttf(
            l.content_x * s,
            284 * s,
            "Preferences",
            t.text_secondary,
            FontFace::SansBold,
            11.5 * sf,
            Some(l.content_w * s as u32),
        );
        let group = Rect::new(l.content_x, l.row_reduced.y, l.content_w, 52 * 3 + 2);
        canvas.fill_rounded_rect_shadow(sr(group, s), 13.0 * sf, 6.0 * sf, 2 * s, if dark { 80 } else { 36 });
        canvas.fill_rounded_rect_gradient(sr(group, s), 13.0 * sf, card_top, card_bot, border, None);

        let toggles = [
            (l.row_reduced, BootstrapIcon::Eye, ColorRgba::rgb(246, 152, 42), "Reduced Motion", self.settings.reduced_motion),
            (l.row_contrast, BootstrapIcon::Palette, ColorRgba::rgb(148, 92, 242), "High Contrast", self.settings.high_contrast),
            (l.row_dock, BootstrapIcon::Layers, ColorRgba::rgb(24, 178, 152), "Dock Auto-Hide", self.settings.dock_auto_hide),
        ];
        for (idx, (row, ic, badge_c, label, on)) in toggles.into_iter().enumerate() {
            if idx > 0 {
                canvas.fill_rect(
                    sr(Rect::new(row.x + 52, row.y, row.width.saturating_sub(64), 1), s),
                    divider,
                );
            }
            let badge = Rect::new(row.x + 12, row.y + 11, 30, 30);
            canvas.fill_rounded_rect(sr(badge, s), 8.0 * sf, badge_c, None);
            canvas.draw_bootstrap_icon(
                sr(Rect::new(badge.x + 7, badge.y + 7, 16, 16), s),
                ic,
                ColorRgba::rgb(255, 255, 255),
            );
            let ly = sans.centered_text_y(row.y * s, row.height * s as u32, 13.0 * sf);
            canvas.draw_text_ttf(
                (row.x + 52) * s,
                ly,
                label,
                t.text_primary,
                FontFace::Sans,
                13.0 * sf,
                Some((row.width.saturating_sub(118)) * s as u32),
            );
            let sw = Rect::new(row.right() - 56, row.y + 13, 44, 26);
            canvas.draw_toggle_switch(sr(sw, s), on, t.accent, off_track);
        }

        // Status footer.
        canvas.draw_bootstrap_icon(
            sr(Rect::new(l.content_x, h as i32 - 26, 14, 14), s),
            BootstrapIcon::ShieldCheck,
            t.accent,
        );
        canvas.draw_text_ttf(
            (l.content_x + 20) * s,
            (h as i32 - 26) * s,
            &self.status,
            t.text_secondary,
            FontFace::Sans,
            10.5 * sf,
            Some((l.content_w.saturating_sub(24)) * s as u32),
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
    fn round_trips_atomic_config_and_recovers_from_invalid() {
        let dir = env::temp_dir().join(format!("dl_settings_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let desired = DlSettings {
            version: CONFIG_VERSION,
            theme: ThemeMode::Light,
            ui_style: UiStyle::Mobile,
            reduced_motion: true,
            high_contrast: false,
            dock_auto_hide: true,
        };
        save_settings_atomic(&dir, &desired).unwrap();
        assert_eq!(load_settings(&dir), desired);
        assert!(!dir.join("appearance.toml.tmp").exists());

        fs::write(dir.join("appearance.toml"), "garbage===not-valid\n").unwrap();
        assert_eq!(load_settings(&dir), DlSettings::default());
        assert_eq!(DlSettings::default().ui_style, UiStyle::Desktop);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_style_and_theme_controls_toggle_and_persist() {
        let dir = env::temp_dir().join(format!("dl_settings_ui_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut app = SettingsApp::new(dir.clone());
        let l = SettingsApp::compute_layout(380);
        let (desktop_btn, mobile_btn) = SettingsApp::ui_style_buttons(380);
        assert!(app.handle_tap(mobile_btn.x + 12, mobile_btn.y + 12));
        assert_eq!(load_settings(&dir).ui_style, UiStyle::Mobile);
        assert!(app.handle_tap(desktop_btn.x + 12, desktop_btn.y + 12));
        assert_eq!(load_settings(&dir).ui_style, UiStyle::Desktop);
        assert!(app.handle_tap(l.light_card.x + 12, l.light_card.y + 12));
        assert_eq!(load_settings(&dir).theme, ThemeMode::Light);
        assert!(app.handle_tap(l.row_reduced.x + 12, l.row_reduced.y + 12));
        assert!(load_settings(&dir).reduced_motion);
        let _ = fs::remove_dir_all(&dir);
    }
}
