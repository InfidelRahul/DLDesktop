// SPDX-License-Identifier: MIT OR Apache-2.0
//! Persisted editor preferences stored under `$XDG_CONFIG_HOME/dl/dl-edit.toml`
//! (matching DLDesktop's shared `appearance.toml` config directory convention).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_kit::sdk::editor::{save_file_atomic, LineEnding, TextEncoding};
use dl_kit::sdk::FontFace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewMode {
    EditorOnly,
    Split,
    PreviewOnly,
}

impl PreviewMode {
    pub fn next(self) -> Self {
        match self {
            Self::EditorOnly => Self::Split,
            Self::Split => Self::PreviewOnly,
            Self::PreviewOnly => Self::EditorOnly,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::EditorOnly => "Edit",
            Self::Split => "Split",
            Self::PreviewOnly => "Preview",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "split" => Self::Split,
            "preview" | "preview_only" | "previewonly" => Self::PreviewOnly,
            _ => Self::EditorOnly,
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::EditorOnly => "edit",
            Self::Split => "split",
            Self::PreviewOnly => "preview",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorFontFamily {
    JetBrainsMono,
    SystemMono,
    DlSans,
}

impl EditorFontFamily {
    pub const fn label(self) -> &'static str {
        match self {
            Self::JetBrainsMono => "JetBrains Mono",
            Self::SystemMono => "System Mono",
            Self::DlSans => "DL Sans",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::JetBrainsMono => "jetbrains-mono",
            Self::SystemMono => "mono",
            Self::DlSans => "sans",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "mono" | "system-mono" => Self::SystemMono,
            "sans" | "dl-sans" | "inter" => Self::DlSans,
            _ => Self::JetBrainsMono,
        }
    }

    pub const fn font_face(self) -> FontFace {
        match self {
            Self::JetBrainsMono | Self::SystemMono => FontFace::Mono,
            Self::DlSans => FontFace::Sans,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::JetBrainsMono => Self::SystemMono,
            Self::SystemMono => Self::DlSans,
            Self::DlSans => Self::JetBrainsMono,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentMode {
    Spaces,
    Tabs,
}

impl IndentMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spaces => "Spaces",
            Self::Tabs => "Tabs",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Spaces => "spaces",
            Self::Tabs => "tabs",
        }
    }

    pub fn from_key(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("tabs") {
            Self::Tabs
        } else {
            Self::Spaces
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Spaces => Self::Tabs,
            Self::Tabs => Self::Spaces,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditorPrefs {
    pub font_family: EditorFontFamily,
    pub font_px: f32,
    pub line_spacing: f32,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub tab_width: u8,
    pub indent_mode: IndentMode,
    pub default_encoding: TextEncoding,
    pub default_line_ending: LineEnding,
    pub syntax_highlighting: bool,
    pub default_preview_mode: PreviewMode,
    pub autosave_enabled: bool,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            font_family: EditorFontFamily::JetBrainsMono,
            font_px: 13.5,
            line_spacing: 1.5,
            word_wrap: true,
            show_line_numbers: true,
            tab_width: 4,
            indent_mode: IndentMode::Spaces,
            default_encoding: TextEncoding::Utf8,
            default_line_ending: LineEnding::Lf,
            syntax_highlighting: true,
            default_preview_mode: PreviewMode::EditorOnly,
            autosave_enabled: true,
        }
    }
}

impl EditorPrefs {
    pub fn indent_text(&self) -> String {
        match self.indent_mode {
            IndentMode::Tabs => "\t".to_owned(),
            IndentMode::Spaces => " ".repeat(self.tab_width.clamp(1, 8) as usize),
        }
    }

    pub fn cycle_line_spacing(&mut self) {
        self.line_spacing = if self.line_spacing < 1.3 {
            1.4
        } else if self.line_spacing < 1.45 {
            1.5
        } else if self.line_spacing < 1.65 {
            1.8
        } else {
            1.2
        };
    }

    pub fn cycle_tab_width(&mut self) {
        self.tab_width = match self.tab_width {
            2 => 4,
            4 => 8,
            _ => 2,
        };
    }

    pub fn to_toml(&self) -> String {
        format!(
            "font_family = \"{}\"\n\
             font_px = {:.1}\n\
             line_spacing = {:.2}\n\
             word_wrap = {}\n\
             show_line_numbers = {}\n\
             tab_width = {}\n\
             indent_mode = \"{}\"\n\
             default_encoding = \"{}\"\n\
             default_line_ending = \"{}\"\n\
             syntax_highlighting = {}\n\
             default_preview_mode = \"{}\"\n\
             autosave_enabled = {}\n",
            self.font_family.key(),
            self.font_px.clamp(9.0, 24.0),
            self.line_spacing.clamp(1.1, 2.2),
            self.word_wrap,
            self.show_line_numbers,
            self.tab_width.clamp(1, 8),
            self.indent_mode.key(),
            self.default_encoding.label(),
            self.default_line_ending.label(),
            self.syntax_highlighting,
            self.default_preview_mode.key(),
            self.autosave_enabled,
        )
    }

    pub fn from_toml(text: &str) -> Self {
        let mut p = Self::default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                continue;
            };
            let val = v.trim().trim_matches('"');
            match k.trim() {
                "font_family" => p.font_family = EditorFontFamily::from_key(val),
                "font_px" => {
                    if let Ok(n) = val.parse::<f32>() {
                        p.font_px = n.clamp(9.0, 24.0);
                    }
                }
                "line_spacing" => {
                    if let Ok(n) = val.parse::<f32>() {
                        p.line_spacing = n.clamp(1.1, 2.2);
                    }
                }
                "word_wrap" => p.word_wrap = val.eq_ignore_ascii_case("true"),
                "show_line_numbers" => p.show_line_numbers = val.eq_ignore_ascii_case("true"),
                "tab_width" => {
                    if let Ok(n) = val.parse::<u8>() {
                        p.tab_width = n.clamp(1, 8);
                    }
                }
                "indent_mode" => p.indent_mode = IndentMode::from_key(val),
                "default_encoding" => p.default_encoding = TextEncoding::from_label(val),
                "default_line_ending" => {
                    p.default_line_ending = if val.eq_ignore_ascii_case("CRLF") {
                        LineEnding::CrLf
                    } else {
                        LineEnding::Lf
                    };
                }
                "syntax_highlighting" => p.syntax_highlighting = val.eq_ignore_ascii_case("true"),
                "default_preview_mode" => p.default_preview_mode = PreviewMode::from_key(val),
                "autosave_enabled" => p.autosave_enabled = val.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        p
    }
}

pub fn default_config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(env::temp_dir)
        .join("dl")
}

pub fn default_state_dir() -> PathBuf {
    env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(env::temp_dir)
        .join("dl")
}

pub fn default_prefs_path() -> PathBuf {
    default_config_dir().join("dl-edit.toml")
}

pub fn default_recent_path() -> PathBuf {
    default_state_dir().join("dl-edit-recent.txt")
}

pub fn default_recovery_dir() -> PathBuf {
    default_state_dir().join("dl-edit-recovery")
}

pub fn load_prefs(path: &Path) -> EditorPrefs {
    fs::read_to_string(path)
        .map(|s| EditorPrefs::from_toml(&s))
        .unwrap_or_default()
}

pub fn save_prefs(path: &Path, prefs: &EditorPrefs) -> Result<(), String> {
    save_file_atomic(path, prefs.to_toml().as_bytes()).map(|_| ())
}
