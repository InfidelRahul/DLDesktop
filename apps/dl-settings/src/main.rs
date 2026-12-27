//! `dl-settings`: real Wayland settings application persisting versioned
//! `~/.config/dl/appearance.toml` with atomic writes and safe default recovery.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode, UiStyle};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{Canvas, FontAtlas, FontFace};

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

struct SettingsApp {
    config_dir: PathBuf,
    settings: DlSettings,
    status: String,
    width: u32,
}

impl SettingsApp {
    fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        let status = format!("Config: {}", config_dir.display());
        Self { config_dir, settings, status, width: 380 }
    }

    fn save(&mut self) {
        self.status = match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => "Saved atomically".into(),
            Err(err) => err,
        };
    }

    fn ui_style_buttons(w: u32) -> (Rect, Rect) {
        let gap = 10u32;
        let pad = 12u32;
        let half = w.saturating_sub(pad * 2 + gap) / 2;
        let y = 78;
        let h = 62;
        (
            Rect::new(pad as i32, y, half, h),
            Rect::new((pad + half + gap) as i32, y, half, h),
        )
    }

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        let (desktop_btn, mobile_btn) = Self::ui_style_buttons(self.width);
        let p = dl_core::Point { x, y };
        if desktop_btn.contains(p) {
            self.settings.ui_style = UiStyle::Desktop;
            self.save();
            return true;
        }
        if mobile_btn.contains(p) {
            self.settings.ui_style = UiStyle::Mobile;
            self.save();
            return true;
        }
        if y >= 176 {
            let row = ((y - 176) / 54) as usize;
            return self.toggle_row(row);
        }
        false
    }

    fn toggle_row(&mut self, row: usize) -> bool {
        match row {
            0 => {
                self.settings.theme = match self.settings.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
            }
            1 => self.settings.reduced_motion = !self.settings.reduced_motion,
            2 => self.settings.high_contrast = !self.settings.high_contrast,
            3 => self.settings.dock_auto_hide = !self.settings.dock_auto_hide,
            _ => return false,
        }
        self.save();
        true
    }
}

impl WaylandApp for SettingsApp {
    fn app_id(&self) -> &str {
        "org.dl.settings"
    }

    fn title(&self) -> &str {
        "Settings"
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                self.handle_tap(x, y)
            }
            AppEvent::Resize { width, .. } => {
                self.width = width;
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let t = DesignTokens::for_mode(self.settings.theme);
        let w = canvas.width() as u32;
        let h = canvas.height() as u32;
        self.width = w;
        let sans = FontAtlas::for_face(FontFace::Sans);
        let bold = FontAtlas::for_face(FontFace::SansBold);

        canvas.clear(t.surface);
        canvas.fill_rect(Rect::new(0, 0, w, 46), t.surface_elevated);
        let title_y = bold.centered_text_y(0, 46, 15.0);
        canvas.draw_text_ttf(14, title_y, "DroidLinux Settings", t.text_primary, FontFace::SansBold, 15.0, Some(w.saturating_sub(28)));

        // UI Style section (Desktop = clean wallpaper; Mobile = scrollable app grid).
        canvas.draw_text_ttf(14, 56, "UI Style", t.text_secondary, FontFace::SansBold, 12.0, Some(w.saturating_sub(28)));
        let (desktop_btn, mobile_btn) = Self::ui_style_buttons(w);
        for (rect, title, subtitle, selected) in [
            (desktop_btn, "Desktop Mode", "Clean wallpaper", self.settings.ui_style == UiStyle::Desktop),
            (mobile_btn, "Mobile Mode", "Scrollable grid", self.settings.ui_style == UiStyle::Mobile),
        ] {
            let bg = if selected { t.accent } else { t.surface_elevated };
            let fg = if selected { ColorRgba::rgb(255, 255, 255) } else { t.text_primary };
            let sub = if selected { ColorRgba::rgba(255, 255, 255, 215) } else { t.text_secondary };
            canvas.fill_rounded_rect(rect, 12.0, bg, Some(if selected { t.accent } else { t.border_subtle }));
            canvas.draw_text_ttf_centered(Rect::new(rect.x, rect.y + 8, rect.width, 24), title, fg, FontFace::SansBold, 13.0, false);
            canvas.draw_text_ttf_centered(Rect::new(rect.x, rect.y + 32, rect.width, 20), subtitle, sub, FontFace::Sans, 11.0, false);
        }

        // Appearance & Behavior section.
        canvas.draw_text_ttf(14, 154, "Appearance", t.text_secondary, FontFace::SansBold, 12.0, Some(w.saturating_sub(28)));
        let rows = [
            ("Theme", match self.settings.theme { ThemeMode::Dark => "Dark", ThemeMode::Light => "Light" }, true),
            ("Reduced Motion", if self.settings.reduced_motion { "ON" } else { "OFF" }, self.settings.reduced_motion),
            ("High Contrast", if self.settings.high_contrast { "ON" } else { "OFF" }, self.settings.high_contrast),
            ("Dock Auto-Hide", if self.settings.dock_auto_hide { "ON" } else { "OFF" }, self.settings.dock_auto_hide),
        ];
        for (i, (label, value, active)) in rows.into_iter().enumerate() {
            let y = 176 + (i as i32) * 54;
            let row_rect = Rect::new(12, y, w.saturating_sub(24), 46);
            canvas.fill_rounded_rect(row_rect, 10.0, t.surface_elevated, Some(t.border_subtle));
            let ly = sans.centered_text_y(row_rect.y, row_rect.height, 13.0);
            canvas.draw_text_ttf(24, ly, label, t.text_primary, FontFace::Sans, 13.0, Some(w.saturating_sub(120)));
            let pill = Rect::new(w.saturating_sub(84) as i32, y + 10, 60, 26);
            canvas.fill_rounded_rect(pill, 8.0, if active { t.accent } else { t.background }, None);
            canvas.draw_text_ttf_centered(
                pill,
                value,
                if active { ColorRgba::rgb(255, 255, 255) } else { t.text_secondary },
                FontFace::SansBold,
                11.0,
                false,
            );
        }
        canvas.draw_text_ttf(14, h as i32 - 22, &self.status, t.text_secondary, FontFace::Sans, 11.0, Some(w.saturating_sub(28)));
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
    fn ui_style_buttons_toggle_and_persist() {
        let dir = env::temp_dir().join(format!("dl_settings_ui_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut app = SettingsApp::new(dir.clone());
        let (desktop_btn, mobile_btn) = SettingsApp::ui_style_buttons(380);
        assert!(app.handle_tap(mobile_btn.x + 12, mobile_btn.y + 12));
        assert_eq!(load_settings(&dir).ui_style, UiStyle::Mobile);
        assert!(app.handle_tap(desktop_btn.x + 12, desktop_btn.y + 12));
        assert_eq!(load_settings(&dir).ui_style, UiStyle::Desktop);
        let _ = fs::remove_dir_all(&dir);
    }
}
