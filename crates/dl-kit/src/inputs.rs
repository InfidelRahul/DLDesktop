// SPDX-License-Identifier: MIT OR Apache-2.0
//! Text input and editing models/widgets: password, search, number, multiline
//! text area, code editor gutter, inline edit, token/chip input, autocomplete,
//! date/time/color picker models, prefix/suffix, and validation state.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::{sr, TextField};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationState {
    Valid,
    Warning(String),
    Error(String),
}

/// Decorated input supporting password masking, search icon, prefix/suffix,
/// character counter, and validation messaging.
#[derive(Clone, Debug)]
pub struct InputField {
    pub field: TextField,
    pub masked: bool,
    pub is_search: bool,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub max_chars: Option<usize>,
    pub validation: ValidationState,
}

impl InputField {
    pub fn plain(placeholder: impl Into<String>) -> Self {
        Self {
            field: TextField::new(placeholder),
            masked: false,
            is_search: false,
            prefix: None,
            suffix: None,
            max_chars: None,
            validation: ValidationState::Valid,
        }
    }

    pub fn password(placeholder: impl Into<String>) -> Self {
        let mut s = Self::plain(placeholder);
        s.masked = true;
        s
    }

    pub fn search(placeholder: impl Into<String>) -> Self {
        let mut s = Self::plain(placeholder);
        s.is_search = true;
        s
    }

    pub fn url_or_path(placeholder: impl Into<String>, prefix: impl Into<String>) -> Self {
        let mut s = Self::plain(placeholder);
        s.prefix = Some(prefix.into());
        s
    }

    pub fn displayed_text(&self) -> String {
        if self.masked {
            "•".repeat(self.field.text.chars().count())
        } else {
            self.field.text.clone()
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, rect: Rect, theme: &KitTheme) {
        let s = theme.scale();
        let sf = s as f32;
        let border = match &self.validation {
            ValidationState::Error(_) => Some(dl_design::StatusPalette::ERROR),
            ValidationState::Warning(_) => Some(dl_design::StatusPalette::WARNING),
            ValidationState::Valid if self.field.focused => {
                Some(theme.resolved().colors.accent.primary)
            }
            ValidationState::Valid => Some(theme.divider()),
        };
        canvas.fill_rounded_rect(sr(rect, s), 9.0 * sf, theme.control_bg(), border);
        let mut x = rect.x + 10;
        let mut avail = rect.width.saturating_sub(20);
        if self.is_search {
            crate::icon_system::draw_bootstrap_compat(
                canvas,
                sr(
                    Rect::new(x, rect.y + (rect.height as i32 - 14) / 2, 14, 14),
                    s,
                ),
                BootstrapIcon::Search,
                theme.resolved().colors.text.tertiary,
            );
            x += 20;
            avail = avail.saturating_sub(20);
        }
        let sans = FontAtlas::for_face(FontFace::Sans);
        let px = 12.5 * sf;
        let ty = sans.centered_text_y(rect.y * s, rect.height * s as u32, px);
        if let Some(p) = &self.prefix {
            let pw = sans.measure_width(p, px).ceil() as i32 / s + 6;
            canvas.draw_text_ttf(
                x * s,
                ty,
                p,
                theme.resolved().colors.text.tertiary,
                FontFace::Sans,
                px,
                None,
            );
            x += pw;
            avail = avail.saturating_sub(pw as u32);
        }
        let shown = self.displayed_text();
        let (txt, fg) = if shown.is_empty() {
            (
                self.field.placeholder.as_str(),
                theme.resolved().colors.text.tertiary,
            )
        } else {
            (shown.as_str(), theme.resolved().colors.text.primary)
        };
        let suffix_reserve = if self.suffix.is_some() || self.max_chars.is_some() {
            54
        } else {
            0
        };
        canvas.draw_text_ttf(
            x * s,
            ty,
            txt,
            fg,
            FontFace::Sans,
            px,
            Some(avail.saturating_sub(suffix_reserve) * s as u32),
        );
        if let Some(max) = self.max_chars {
            let counter = format!("{}/{}", self.field.text.chars().count(), max);
            canvas.draw_text_ttf(
                (rect.right() - 48) * s,
                ty,
                &counter,
                theme.resolved().colors.text.tertiary,
                FontFace::Mono,
                9.5 * sf,
                Some(42 * s as u32),
            );
        } else if let Some(suf) = &self.suffix {
            canvas.draw_text_ttf(
                (rect.right() - 44) * s,
                ty,
                suf,
                theme.resolved().colors.text.tertiary,
                FontFace::Sans,
                10.5 * sf,
                Some(38 * s as u32),
            );
        }
    }
}

/// Multiline plain/code text area with line count, word count, and optional line gutter.
#[derive(Clone, Debug, Default)]
pub struct TextArea {
    pub lines: Vec<String>,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub show_line_numbers: bool,
}

impl TextArea {
    pub fn from_text(text: &str, code_mode: bool) -> Self {
        let lines: Vec<String> = if text.is_empty() {
            vec![String::new()]
        } else {
            text.lines().map(str::to_owned).collect()
        };
        Self {
            lines,
            cursor_line: 0,
            cursor_col: 0,
            show_line_numbers: code_mode,
        }
    }

    pub fn char_count(&self) -> usize {
        self.lines.iter().map(|l| l.chars().count()).sum()
    }

    pub fn word_count(&self) -> usize {
        self.lines
            .iter()
            .map(|l| l.split_whitespace().count())
            .sum()
    }

    pub fn insert_newline(&mut self) {
        let cur = self
            .lines
            .get_mut(self.cursor_line)
            .map(|line| {
                let byte_idx = line
                    .char_indices()
                    .nth(self.cursor_col)
                    .map(|(i, _)| i)
                    .unwrap_or(line.len());
                line.split_off(byte_idx)
            })
            .unwrap_or_default();
        self.cursor_line += 1;
        self.cursor_col = 0;
        self.lines.insert(self.cursor_line, cur);
    }

    pub fn draw(&self, canvas: &mut Canvas, rect: Rect, theme: &KitTheme) {
        let s = theme.scale();
        let sf = s as f32;
        canvas.fill_rounded_rect(
            sr(rect, s),
            10.0 * sf,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let gutter_w = if self.show_line_numbers { 34 } else { 0 };
        if self.show_line_numbers {
            canvas.fill_rect(
                sr(
                    Rect::new(
                        rect.x + gutter_w,
                        rect.y + 4,
                        1,
                        rect.height.saturating_sub(8),
                    ),
                    s,
                ),
                theme.divider(),
            );
        }
        let line_h = 20i32;
        let max_lines = (rect.height.saturating_sub(12) as i32 / line_h).max(1) as usize;
        for (i, line) in self.lines.iter().take(max_lines).enumerate() {
            let y = rect.y + 8 + i as i32 * line_h;
            if self.show_line_numbers {
                canvas.draw_text_ttf(
                    (rect.x + 8) * s,
                    y * s,
                    &format!("{:>2}", i + 1),
                    theme.resolved().colors.text.tertiary,
                    FontFace::Mono,
                    10.5 * sf,
                    Some(22 * s as u32),
                );
            }
            canvas.draw_text_ttf(
                (rect.x + gutter_w + 10) * s,
                y * s,
                line,
                theme.resolved().colors.text.primary,
                if self.show_line_numbers {
                    FontFace::Mono
                } else {
                    FontFace::Sans
                },
                11.5 * sf,
                Some(rect.width.saturating_sub((gutter_w + 20) as u32) * s as u32),
            );
        }
    }
}

/// Token / chip input state (tags, recipients, filter chips).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenInput {
    pub tokens: Vec<String>,
}

impl TokenInput {
    pub fn add(&mut self, token: impl Into<String>) {
        let t = token.into().trim().to_owned();
        if !t.is_empty() && !self.tokens.contains(&t) {
            self.tokens.push(t);
        }
    }

    pub fn remove_at(&mut self, idx: usize) {
        if idx < self.tokens.len() {
            self.tokens.remove(idx);
        }
    }
}

/// Filters candidate strings for autocomplete and command inputs.
pub fn filter_autocomplete<'a>(
    candidates: &'a [&'a str],
    query: &str,
    limit: usize,
) -> Vec<&'a str> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return candidates.iter().copied().take(limit).collect();
    }
    let mut scored: Vec<(i32, &'a str)> = candidates
        .iter()
        .copied()
        .filter_map(|c| {
            let lc = c.to_ascii_lowercase();
            if lc == q {
                Some((100, c))
            } else if lc.starts_with(&q) {
                Some((80, c))
            } else if lc.contains(&q) {
                Some((40, c))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored.into_iter().take(limit).map(|(_, c)| c).collect()
}

/// Calendar date model (`YYYY-MM-DD`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateValue {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl DateValue {
    pub fn is_valid(self) -> bool {
        if !(1..=12).contains(&self.month) || self.day == 0 {
            return false;
        }
        let max_d = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                let leap = (self.year % 4 == 0 && self.year % 100 != 0) || self.year % 400 == 0;
                if leap {
                    29
                } else {
                    28
                }
            }
            _ => 0,
        };
        self.day <= max_d
    }
}

/// Time-of-day model (`HH:MM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeValue {
    pub hour: u8,
    pub minute: u8,
}

impl TimeValue {
    pub fn is_valid(self) -> bool {
        self.hour < 24 && self.minute < 60
    }
}

/// Color swatch picker state.
#[derive(Clone, Debug)]
pub struct ColorPickerModel {
    pub palette: Vec<ColorRgba>,
    pub selected: usize,
}

impl ColorPickerModel {
    pub fn current(&self) -> ColorRgba {
        self.palette
            .get(self.selected)
            .copied()
            .unwrap_or(dl_design::DlPaletteV1::BLUE)
    }
}
