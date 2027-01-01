// SPDX-License-Identifier: MIT OR Apache-2.0
//! Validated TOML configuration, VS Code Dark+ theme, Zsh profile, and
//! keybinding loader for `dl-terminal`.
//!
//! Layout under `~/.config/dldesktop/terminal/` (or `$XDG_CONFIG_HOME/dldesktop/terminal/`):
//! - `config.toml`
//! - `themes/<theme>.toml` (default: `themes/vscode-dark.toml`)
//! - `profiles/<profile>.toml` (default: `profiles/zsh.toml`)
//! - `keybindings.toml`

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::ColorRgba;
use serde::{Deserialize, Serialize};

pub const DEFAULT_SCROLLBACK: usize = 10_000;
const MIN_SCROLLBACK: usize = 100;
const MAX_SCROLLBACK: usize = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyleConfig {
    #[default]
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalConfig {
    pub default_profile: String,
    pub theme: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub line_spacing: f32,
    pub scrollback_lines: usize,
    pub cursor_style: CursorStyleConfig,
    pub cursor_blink: bool,
    pub copy_on_select: bool,
    pub confirm_close_running: bool,
    pub show_status_bar: bool,
    pub background_opacity: f32,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            default_profile: "zsh".into(),
            theme: "vscode-dark".into(),
            font_family: "JetBrains Mono".into(),
            font_size: 13.5,
            font_weight: 400,
            line_spacing: 1.38,
            scrollback_lines: DEFAULT_SCROLLBACK,
            cursor_style: CursorStyleConfig::Block,
            cursor_blink: false,
            copy_on_select: false,
            confirm_close_running: true,
            show_status_bar: true,
            background_opacity: 0.96,
        }
    }
}

impl TerminalConfig {
    pub fn validated(mut self) -> Self {
        if self.default_profile.trim().is_empty() {
            self.default_profile = "zsh".into();
        }
        if self.theme.trim().is_empty() {
            self.theme = "vscode-dark".into();
        }
        if self.font_family.trim().is_empty() {
            self.font_family = "JetBrains Mono".into();
        }
        self.font_size = self.font_size.clamp(8.0, 36.0);
        self.font_weight = self.font_weight.clamp(100, 900);
        self.line_spacing = self.line_spacing.clamp(1.0, 2.2);
        self.scrollback_lines = self.scrollback_lines.clamp(MIN_SCROLLBACK, MAX_SCROLLBACK);
        self.background_opacity = self.background_opacity.clamp(0.4, 1.0);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub name: String,
    pub background: String,
    pub foreground: String,
    pub muted_foreground: String,
    pub header_background: String,
    pub tab_bar_background: String,
    pub tab_active_background: String,
    pub status_background: String,
    pub border: String,
    pub cursor: String,
    pub cursor_text: String,
    pub selection: String,
    pub search_match: String,
    pub search_active: String,
    pub accent: String,
    pub success: String,
    pub warning: String,
    pub danger: String,
    pub ansi: [String; 16],
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self::vscode_dark()
    }
}

impl ThemeConfig {
    /// Original VS Code Dark+ inspired color scheme for developer clarity.
    pub fn vscode_dark() -> Self {
        Self {
            name: "VS Code Dark+".into(),
            background: "#1E1E1E".into(),
            foreground: "#D4D4D4".into(),
            muted_foreground: "#858585".into(),
            header_background: "#252526".into(),
            tab_bar_background: "#202022".into(),
            tab_active_background: "#1E1E1E".into(),
            status_background: "#252526".into(),
            border: "#343438".into(),
            cursor: "#AEAFAD".into(),
            cursor_text: "#1E1E1E".into(),
            selection: "#264F78B8".into(),
            search_match: "#613214B8".into(),
            search_active: "#EA5C00D8".into(),
            accent: "#0A84FF".into(),
            success: "#4EC9B0".into(),
            warning: "#DCDCAA".into(),
            danger: "#F44747".into(),
            ansi: [
                "#1E1E1E".into(), // 0 black
                "#F44747".into(), // 1 red
                "#6A9955".into(), // 2 green
                "#D7BA7D".into(), // 3 yellow
                "#569CD6".into(), // 4 blue
                "#C586C0".into(), // 5 magenta
                "#4EC9B0".into(), // 6 cyan
                "#D4D4D4".into(), // 7 white
                "#808080".into(), // 8 bright black
                "#FF6B6B".into(), // 9 bright red
                "#B5CEA8".into(), // 10 bright green
                "#DCDCAA".into(), // 11 bright yellow
                "#9CDCFE".into(), // 12 bright blue
                "#D69ADE".into(), // 13 bright magenta
                "#4FC1FF".into(), // 14 bright cyan
                "#FFFFFF".into(), // 15 bright white
            ],
        }
    }

    pub fn resolve(&self, opacity: f32) -> ResolvedTheme {
        let fb = Self::vscode_dark();
        let bg_raw = parse_hex_color(&self.background)
            .unwrap_or_else(|| parse_hex_color(&fb.background).expect("valid default"));
        let bg_alpha = (opacity.clamp(0.4, 1.0) * 255.0).round() as u8;
        let bg = ColorRgba::rgba(bg_raw.r, bg_raw.g, bg_raw.b, bg_alpha);
        let mut ansi = [ColorRgba::rgb(0xD4, 0xD4, 0xD4); 16];
        for (i, slot) in ansi.iter_mut().enumerate() {
            *slot = parse_hex_color(&self.ansi[i])
                .or_else(|| parse_hex_color(&fb.ansi[i]))
                .unwrap_or(*slot);
        }
        ResolvedTheme {
            background: bg,
            foreground: color_or(&self.foreground, &fb.foreground),
            muted_foreground: color_or(&self.muted_foreground, &fb.muted_foreground),
            header_background: color_or(&self.header_background, &fb.header_background),
            tab_bar_background: color_or(&self.tab_bar_background, &fb.tab_bar_background),
            tab_active_background: color_or(&self.tab_active_background, &fb.tab_active_background),
            status_background: color_or(&self.status_background, &fb.status_background),
            border: color_or(&self.border, &fb.border),
            cursor: color_or(&self.cursor, &fb.cursor),
            cursor_text: color_or(&self.cursor_text, &fb.cursor_text),
            selection: color_or(&self.selection, &fb.selection),
            search_match: color_or(&self.search_match, &fb.search_match),
            search_active: color_or(&self.search_active, &fb.search_active),
            accent: color_or(&self.accent, &fb.accent),
            success: color_or(&self.success, &fb.success),
            warning: color_or(&self.warning, &fb.warning),
            danger: color_or(&self.danger, &fb.danger),
            ansi,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub background: ColorRgba,
    pub foreground: ColorRgba,
    pub muted_foreground: ColorRgba,
    pub header_background: ColorRgba,
    pub tab_bar_background: ColorRgba,
    pub tab_active_background: ColorRgba,
    pub status_background: ColorRgba,
    pub border: ColorRgba,
    pub cursor: ColorRgba,
    pub cursor_text: ColorRgba,
    pub selection: ColorRgba,
    pub search_match: ColorRgba,
    pub search_active: ColorRgba,
    pub accent: ColorRgba,
    pub success: ColorRgba,
    pub warning: ColorRgba,
    pub danger: ColorRgba,
    pub ansi: [ColorRgba; 16],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileConfig {
    pub name: String,
    pub shell: String,
    pub login_shell: bool,
    pub args: Vec<String>,
    pub working_directory: String,
    pub theme: String,
    pub scrollback_lines: usize,
    pub env: BTreeMap<String, String>,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self::zsh()
    }
}

impl ProfileConfig {
    pub fn zsh() -> Self {
        Self {
            name: "Zsh".into(),
            shell: "/usr/bin/zsh".into(),
            login_shell: true,
            args: Vec::new(),
            working_directory: "/home/admin".into(),
            theme: "vscode-dark".into(),
            scrollback_lines: DEFAULT_SCROLLBACK,
            env: BTreeMap::new(),
        }
    }

    pub fn resolved_shell(&self) -> String {
        let candidates = [
            Some(self.shell.as_str()),
            None,
            Some("/usr/bin/zsh"),
            Some("/bin/zsh"),
            Some("/bin/bash"),
            Some("/bin/sh"),
            Some("/system/bin/sh"),
        ];
        let env_shell = env::var("SHELL").ok();
        for cand in candidates {
            let path = match cand {
                Some(p) => p,
                None => match env_shell.as_deref() {
                    Some(s) if !s.is_empty() => s,
                    _ => continue,
                },
            };
            if Path::new(path).is_file() {
                return path.to_owned();
            }
        }
        "/bin/sh".into()
    }

    pub fn resolved_args(&self, resolved_shell: &str) -> Vec<String> {
        let mut out = self.args.clone();
        if self.login_shell && !out.iter().any(|a| a == "-l" || a == "--login") {
            let base = Path::new(resolved_shell)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if matches!(base, "zsh" | "bash" | "sh" | "fish") {
                out.insert(0, "-l".into());
            }
        }
        out
    }

    pub fn resolved_cwd(&self) -> PathBuf {
        let configured = expand_tilde(&self.working_directory);
        if configured.is_dir() {
            return configured;
        }
        if let Ok(home) = env::var("HOME") {
            let hp = PathBuf::from(home);
            if hp.is_dir() {
                return hp;
            }
        }
        if let Ok(user) = env::var("USER") {
            let up = PathBuf::from(format!("/home/{user}"));
            if up.is_dir() {
                return up;
            }
        }
        PathBuf::from("/")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeybindingsConfig {
    pub new_tab: String,
    pub close_tab: String,
    pub split_terminal: String,
    pub split_horizontal: String,
    pub split_vertical: String,
    pub search: String,
    pub copy: String,
    pub paste: String,
    pub next_tab: String,
    pub prev_tab: String,
    pub clear: String,
    pub zoom_in: String,
    pub zoom_out: String,
    pub zoom_reset: String,
    pub focus_next_pane: String,
    pub close_pane: String,
    pub rename_tab: String,
}

impl Default for KeybindingsConfig {
    fn default() -> Self {
        Self {
            new_tab: "Ctrl+Shift+T".into(),
            close_tab: "Ctrl+Shift+W".into(),
            split_terminal: "Ctrl+Shift+5".into(),
            split_horizontal: "Ctrl+Shift+E".into(),
            split_vertical: "Ctrl+Shift+O".into(),
            search: "Ctrl+Shift+F".into(),
            copy: "Ctrl+Shift+C".into(),
            paste: "Ctrl+Shift+V".into(),
            next_tab: "Ctrl+Tab".into(),
            prev_tab: "Ctrl+Shift+Tab".into(),
            clear: "Ctrl+Shift+L".into(),
            zoom_in: "Ctrl+Shift+=".into(),
            zoom_out: "Ctrl+Shift+-".into(),
            zoom_reset: "Ctrl+Shift+0".into(),
            focus_next_pane: "Ctrl+Shift+]".into(),
            close_pane: "Ctrl+Shift+X".into(),
            rename_tab: "Ctrl+Shift+R".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LoadedSettings {
    pub dir: PathBuf,
    pub config: TerminalConfig,
    #[cfg(test)]
    pub theme: ThemeConfig,
    pub resolved_theme: ResolvedTheme,
    pub profile: ProfileConfig,
    pub keybindings: KeybindingsConfig,
}

impl Default for LoadedSettings {
    fn default() -> Self {
        let config = TerminalConfig::default();
        let theme = ThemeConfig::vscode_dark();
        let resolved_theme = theme.resolve(config.background_opacity);
        Self {
            dir: config_dir(),
            config,
            #[cfg(test)]
            theme,
            resolved_theme,
            profile: ProfileConfig::zsh(),
            keybindings: KeybindingsConfig::default(),
        }
    }
}

impl LoadedSettings {
    pub fn load_from(dir: &Path) -> Self {
        let config: TerminalConfig = read_toml_or_default(&dir.join("config.toml"));
        let config = config.validated();

        let profile_path = dir
            .join("profiles")
            .join(format!("{}.toml", sanitize_name(&config.default_profile)));
        let mut profile: ProfileConfig = read_toml_or_default(&profile_path);
        profile.scrollback_lines = profile
            .scrollback_lines
            .clamp(MIN_SCROLLBACK, MAX_SCROLLBACK);

        let theme_name = if !profile.theme.trim().is_empty() {
            &profile.theme
        } else {
            &config.theme
        };
        let theme_path = dir
            .join("themes")
            .join(format!("{}.toml", sanitize_name(theme_name)));
        let theme: ThemeConfig = read_toml_or_default(&theme_path);
        let resolved_theme = theme.resolve(config.background_opacity);

        let keybindings: KeybindingsConfig = read_toml_or_default(&dir.join("keybindings.toml"));

        Self {
            dir: dir.to_path_buf(),
            config,
            #[cfg(test)]
            theme,
            resolved_theme,
            profile,
            keybindings,
        }
    }

    /// Writes validated starter TOML files only when they do not already exist.
    pub fn ensure_defaults(dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir.join("themes"))
            .map_err(|e| format!("create themes dir failed: {e}"))?;
        fs::create_dir_all(dir.join("profiles"))
            .map_err(|e| format!("create profiles dir failed: {e}"))?;

        write_if_missing(
            &dir.join("config.toml"),
            &toml::to_string_pretty(&TerminalConfig::default())
                .map_err(|e| format!("serialize config.toml: {e}"))?,
        )?;
        write_if_missing(
            &dir.join("themes/vscode-dark.toml"),
            &toml::to_string_pretty(&ThemeConfig::vscode_dark())
                .map_err(|e| format!("serialize vscode-dark.toml: {e}"))?,
        )?;
        write_if_missing(
            &dir.join("profiles/zsh.toml"),
            &toml::to_string_pretty(&ProfileConfig::zsh())
                .map_err(|e| format!("serialize zsh.toml: {e}"))?,
        )?;
        write_if_missing(
            &dir.join("keybindings.toml"),
            &toml::to_string_pretty(&KeybindingsConfig::default())
                .map_err(|e| format!("serialize keybindings.toml: {e}"))?,
        )?;
        Ok(())
    }

    /// Atomically persists the validated `TerminalConfig` (e.g. after pinch-to-zoom)
    /// to `<dir>/config.toml`.
    pub fn save_config(&self) -> Result<(), String> {
        let valid = self.config.clone().validated();
        fs::create_dir_all(&self.dir).map_err(|e| format!("create config dir failed: {e}"))?;
        let text =
            toml::to_string_pretty(&valid).map_err(|e| format!("serialize config.toml: {e}"))?;
        let target = self.dir.join("config.toml");
        let tmp = self
            .dir
            .join(format!("config.toml.tmp.{}", std::process::id()));
        fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &target).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("rename {}: {e}", target.display())
        })
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("dldesktop/terminal");
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".config/dldesktop/terminal");
        }
    }
    PathBuf::from("/tmp/dldesktop-terminal")
}

pub fn parse_hex_color(raw: &str) -> Option<ColorRgba> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some(ColorRgba::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some(ColorRgba::rgba(r, g, b, a))
        }
        _ => None,
    }
}

fn color_or(candidate: &str, fallback: &str) -> ColorRgba {
    parse_hex_color(candidate)
        .or_else(|| parse_hex_color(fallback))
        .unwrap_or(ColorRgba::rgb(0xD4, 0xD4, 0xD4))
}

fn read_toml_or_default<T>(path: &Path) -> T
where
    T: Default + for<'de> Deserialize<'de>,
{
    fs::read_to_string(path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_if_missing(path: &Path, content: &str) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

fn sanitize_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        if let Ok(home) = env::var("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = raw.strip_prefix("~/") {
        if let Ok(home) = env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Ensures `dir` appears at most once in `PATH`, prepending it if absent.
pub fn dedup_path_prepend(existing: &str, dir: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let d = dir.trim_end_matches('/');
    if !d.is_empty() {
        parts.push(d);
    }
    for seg in existing.split(':') {
        let s = seg.trim_end_matches('/');
        if s.is_empty() || parts.contains(&s) {
            continue;
        }
        parts.push(s);
    }
    parts.join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_rgb_and_rgba() {
        assert_eq!(parse_hex_color("#1E1E1E"), Some(ColorRgba::rgb(30, 30, 30)));
        assert_eq!(
            parse_hex_color("#264F78B8"),
            Some(ColorRgba::rgba(0x26, 0x4F, 0x78, 0xB8))
        );
        assert_eq!(parse_hex_color("#123"), None);
        assert_eq!(parse_hex_color("invalid"), None);
    }

    #[test]
    fn round_trips_default_toml_configs() {
        let tmp = env::temp_dir().join(format!("dl-term-cfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        LoadedSettings::ensure_defaults(&tmp).expect("write defaults");
        let loaded = LoadedSettings::load_from(&tmp);
        assert_eq!(loaded.profile.name, "Zsh");
        assert_eq!(loaded.profile.shell, "/usr/bin/zsh");
        assert!(loaded.profile.login_shell);
        assert_eq!(loaded.profile.working_directory, "/home/admin");
        assert_eq!(loaded.profile.scrollback_lines, 10_000);
        assert_eq!(loaded.theme.name, "VS Code Dark+");
        assert_eq!(loaded.keybindings.split_terminal, "Ctrl+Shift+5");
        assert_eq!(loaded.keybindings.new_tab, "Ctrl+Shift+T");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn clamps_invalid_numeric_settings_and_dedups_path() {
        let cfg = TerminalConfig {
            font_size: 200.0,
            line_spacing: 0.2,
            scrollback_lines: 5,
            background_opacity: 0.0,
            ..TerminalConfig::default()
        }
        .validated();
        assert_eq!(cfg.font_size, 36.0);
        assert_eq!(cfg.line_spacing, 1.0);
        assert_eq!(cfg.scrollback_lines, MIN_SCROLLBACK);
        assert_eq!(cfg.background_opacity, 0.4);
        assert_eq!(
            dedup_path_prepend(
                "/usr/bin:/home/admin/.cargo/bin:/usr/bin:/bin",
                "/home/admin/.cargo/bin"
            ),
            "/home/admin/.cargo/bin:/usr/bin:/bin"
        );
    }

    #[test]
    fn parses_custom_zsh_profile_override() {
        let raw = r#"
name = "Zsh"
shell = "/usr/bin/zsh"
login_shell = true
working_directory = "/home/admin"
theme = "vscode-dark"
scrollback_lines = 10000
"#;
        let parsed: ProfileConfig = toml::from_str(raw).expect("parse profile");
        assert_eq!(parsed.name, "Zsh");
        assert_eq!(parsed.resolved_args("/usr/bin/zsh"), vec!["-l"]);
        assert_eq!(parsed.scrollback_lines, 10_000);
    }
}
