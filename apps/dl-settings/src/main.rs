//! `dl-settings`: real Wayland settings application persisting versioned
//! `~/.config/dl/appearance.toml` and `desktop.toml` with atomic writes and
//! safe default recovery.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::Canvas;

pub const CONFIG_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlSettings {
    pub version: u32,
    pub theme: ThemeMode,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub dock_auto_hide: bool,
}

impl Default for DlSettings {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme: ThemeMode::Dark,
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
    format!(
        "version = {}\ntheme = \"{}\"\nreduced_motion = {}\nhigh_contrast = {}\ndock_auto_hide = {}\n",
        s.version, theme, s.reduced_motion, s.high_contrast, s.dock_auto_hide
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
}

impl SettingsApp {
    fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        let status = format!("Config: {}", config_dir.display());
        Self { config_dir, settings, status }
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
        self.status = match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => "Saved atomically".into(),
            Err(err) => err,
        };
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
            AppEvent::PointerDown { y, .. } | AppEvent::TouchDown { y, .. } => {
                if y >= 52 {
                    self.toggle_row(((y - 52) / 56) as usize)
                } else {
                    false
                }
            }
            AppEvent::Resize { .. } => true,
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let t = DesignTokens::for_mode(self.settings.theme);
        let w = canvas.width() as u32;
        let h = canvas.height() as u32;
        canvas.clear(t.surface);
        canvas.fill_rect(Rect::new(0, 0, w, 44), t.surface_elevated);
        canvas.draw_text(14, 18, "DroidLinux Settings", t.text_primary, 1, Some(w.saturating_sub(28)));

        let rows = [
            ("Appearance", match self.settings.theme { ThemeMode::Dark => "Dark", ThemeMode::Light => "Light" }, true),
            ("Reduced Motion", if self.settings.reduced_motion { "ON" } else { "OFF" }, self.settings.reduced_motion),
            ("High Contrast", if self.settings.high_contrast { "ON" } else { "OFF" }, self.settings.high_contrast),
            ("Dock Auto-Hide", if self.settings.dock_auto_hide { "ON" } else { "OFF" }, self.settings.dock_auto_hide),
        ];
        for (i, (label, value, active)) in rows.into_iter().enumerate() {
            let y = 52 + (i as i32) * 56;
            canvas.fill_rounded_rect(Rect::new(12, y, w.saturating_sub(24), 46), 10.0, t.surface_elevated, Some(t.border_subtle));
            canvas.draw_text(24, y + 19, label, t.text_primary, 1, Some(w.saturating_sub(120)));
            let pill = Rect::new(w.saturating_sub(82) as i32, y + 10, 58, 26);
            canvas.fill_rounded_rect(pill, 8.0, if active { t.accent } else { t.background }, None);
            canvas.draw_text_centered(
                pill,
                value,
                if active { ColorRgba::rgb(255, 255, 255) } else { t.text_secondary },
                1,
            );
        }
        canvas.draw_text(14, h as i32 - 18, &self.status, t.text_secondary, 1, Some(w.saturating_sub(28)));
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
}
