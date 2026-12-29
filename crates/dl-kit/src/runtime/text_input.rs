// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable text editing engine: Unicode-safe cursor & selection, multiline
//! navigation, scrolling metrics, clipboard helpers, IME preedit/commit,
//! undo/redo integration, RTL direction metadata, and font-fallback descriptor.

use crate::runtime::event::ImeEvent;
use crate::runtime::history::{HistoryStack, TextReplaceOp};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextDirection {
    #[default]
    Ltr,
    Rtl,
}

impl TextDirection {
    pub fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreeditState {
    pub text: String,
    pub cursor_start: usize,
    pub cursor_end: usize,
}

/// Complete single-line or multiline editable buffer with selection, IME, and undo/redo.
pub struct TextBuffer {
    text: String,
    /// Char index of the moving caret.
    cursor: usize,
    /// Char index of selection anchor (when `Some`, selection is `min..max`).
    anchor: Option<usize>,
    pub multiline: bool,
    pub direction: TextDirection,
    pub font_fallback: Vec<String>,
    pub preedit: Option<PreeditState>,
    pub scroll_y_lines: usize,
    history: HistoryStack<String>,
}

impl std::fmt::Debug for TextBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextBuffer")
            .field("text", &self.text)
            .field("cursor", &self.cursor)
            .field("anchor", &self.anchor)
            .field("multiline", &self.multiline)
            .field("direction", &self.direction)
            .field("preedit", &self.preedit)
            .finish()
    }
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new("", false)
    }
}

impl TextBuffer {
    pub fn new(initial: &str, multiline: bool) -> Self {
        let cleaned = if multiline {
            initial.to_owned()
        } else {
            initial.replace(['\r', '\n'], " ")
        };
        let len = cleaned.chars().count();
        Self {
            text: cleaned,
            cursor: len,
            anchor: None,
            multiline,
            direction: TextDirection::Ltr,
            font_fallback: vec!["Inter".into(), "JetBrains Mono".into(), "Noto Sans".into()],
            preedit: None,
            scroll_y_lines: 0,
            history: HistoryStack::new(128),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, value: &str) {
        let next = if self.multiline {
            value.to_owned()
        } else {
            value.replace(['\r', '\n'], " ")
        };
        let before = self.text.clone();
        self.text = next.clone();
        self.cursor = self.text.chars().count();
        self.anchor = None;
        self.preedit = None;
        if before != next {
            self.history.clear();
            self.history.mark_saved();
        }
    }

    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    pub fn word_count(&self) -> usize {
        self.text.split_whitespace().count()
    }

    pub fn line_count(&self) -> usize {
        self.text.split('\n').count().max(1)
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns `(line_index, column_char_index)` for the active caret.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let mut line = 0usize;
        let mut col = 0usize;
        for (idx, ch) in self.text.chars().enumerate() {
            if idx == self.cursor {
                break;
            }
            if ch == '\n' {
                line += 1;
                col = 0;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.cursor {
            None
        } else {
            Some((a.min(self.cursor), a.max(self.cursor)))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (s, e) = self.selection_range()?;
        Some(self.text.chars().skip(s).take(e - s).collect())
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.char_count();
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    pub fn set_cursor(&mut self, char_idx: usize, extend_selection: bool) {
        let clamped = char_idx.min(self.char_count());
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = clamped;
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend {
            if let Some((s, _)) = self.selection_range() {
                self.set_cursor(s, false);
                return;
            }
        }
        self.set_cursor(self.cursor.saturating_sub(1), extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend {
            if let Some((_, e)) = self.selection_range() {
                self.set_cursor(e, false);
                return;
            }
        }
        self.set_cursor(self.cursor.saturating_add(1), extend);
    }

    pub fn move_home(&mut self, extend: bool) {
        let (line, _) = self.cursor_line_col();
        let target = self.line_start_char(line);
        self.set_cursor(target, extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        let (line, _) = self.cursor_line_col();
        let target = self.line_end_char(line);
        self.set_cursor(target, extend);
    }

    pub fn move_vertical(&mut self, delta_lines: isize, extend: bool) {
        if !self.multiline {
            return;
        }
        let (line, col) = self.cursor_line_col();
        let max_line = self.line_count().saturating_sub(1) as isize;
        let next_line = (line as isize + delta_lines).clamp(0, max_line) as usize;
        let start = self.line_start_char(next_line);
        let end = self.line_end_char(next_line);
        let target = (start + col).min(end);
        self.set_cursor(target, extend);
    }

    pub fn ensure_cursor_visible(&mut self, visible_lines: usize) {
        let (line, _) = self.cursor_line_col();
        let vis = visible_lines.max(1);
        if line < self.scroll_y_lines {
            self.scroll_y_lines = line;
        } else if line >= self.scroll_y_lines + vis {
            self.scroll_y_lines = line + 1 - vis;
        }
    }

    pub fn insert_text(&mut self, input: &str, coalesce_key: Option<&str>) {
        let sanitized = if self.multiline {
            input.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            input.replace(['\r', '\n'], "")
        };
        if sanitized.is_empty() && self.selection_range().is_none() {
            return;
        }
        let before = self.text.clone();
        let (del_s, del_e) = self.selection_range().unwrap_or((self.cursor, self.cursor));
        let b0 = char_to_byte(&self.text, del_s);
        let b1 = char_to_byte(&self.text, del_e);
        let mut after = String::with_capacity(self.text.len() + sanitized.len());
        after.push_str(&self.text[..b0]);
        after.push_str(&sanitized);
        after.push_str(&self.text[b1..]);
        self.cursor = del_s + sanitized.chars().count();
        self.anchor = None;
        self.preedit = None;
        self.commit_edit(before, after, "Typing", coalesce_key);
    }

    pub fn backspace(&mut self) {
        if self.selection_range().is_some() {
            self.insert_text("", None);
            return;
        }
        if self.cursor == 0 {
            return;
        }
        let before = self.text.clone();
        let del_s = self.cursor - 1;
        let b0 = char_to_byte(&self.text, del_s);
        let b1 = char_to_byte(&self.text, self.cursor);
        let mut after = String::with_capacity(self.text.len());
        after.push_str(&self.text[..b0]);
        after.push_str(&self.text[b1..]);
        self.cursor = del_s;
        self.commit_edit(before, after, "Backspace", Some("backspace"));
    }

    pub fn delete_forward(&mut self) {
        if self.selection_range().is_some() {
            self.insert_text("", None);
            return;
        }
        if self.cursor >= self.char_count() {
            return;
        }
        let before = self.text.clone();
        let b0 = char_to_byte(&self.text, self.cursor);
        let b1 = char_to_byte(&self.text, self.cursor + 1);
        let mut after = String::with_capacity(self.text.len());
        after.push_str(&self.text[..b0]);
        after.push_str(&self.text[b1..]);
        self.commit_edit(before, after, "Delete", Some("delete"));
    }

    pub fn cut_selection(&mut self) -> Option<String> {
        let sel = self.selected_text()?;
        self.insert_text("", None);
        Some(sel)
    }

    pub fn copy_selection(&self) -> Option<String> {
        self.selected_text()
    }

    pub fn handle_ime(&mut self, ev: ImeEvent) -> bool {
        match ev {
            ImeEvent::Preedit {
                text,
                cursor_start,
                cursor_end,
            } => {
                if text.is_empty() {
                    self.preedit = None;
                } else {
                    self.preedit = Some(PreeditState {
                        text,
                        cursor_start,
                        cursor_end,
                    });
                }
                true
            }
            ImeEvent::Commit(committed) => {
                self.preedit = None;
                self.insert_text(&committed, None);
                true
            }
            ImeEvent::DeleteSurrounding {
                before_chars,
                after_chars,
            } => {
                let start = self.cursor.saturating_sub(before_chars);
                let end = self
                    .cursor
                    .saturating_add(after_chars)
                    .min(self.char_count());
                if start < end {
                    self.anchor = Some(start);
                    self.cursor = end;
                    self.insert_text("", None);
                    true
                } else {
                    false
                }
            }
            ImeEvent::Cancel => {
                let had = self.preedit.is_some();
                self.preedit = None;
                had
            }
        }
    }

    pub fn display_with_preedit(&self) -> String {
        let Some(ref pre) = self.preedit else {
            return self.text.clone();
        };
        let b = char_to_byte(&self.text, self.cursor);
        let mut out = String::with_capacity(self.text.len() + pre.text.len());
        out.push_str(&self.text[..b]);
        out.push_str(&pre.text);
        out.push_str(&self.text[b..]);
        out
    }

    pub fn undo(&mut self) -> bool {
        let res = self.history.undo(&mut self.text).is_some();
        if res {
            self.cursor = self.cursor.min(self.char_count());
            self.anchor = None;
            self.preedit = None;
        }
        res
    }

    pub fn redo(&mut self) -> bool {
        let res = self.history.redo(&mut self.text).is_some();
        if res {
            self.cursor = self.cursor.min(self.char_count());
            self.anchor = None;
            self.preedit = None;
        }
        res
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    fn commit_edit(&mut self, before: String, after: String, label: &str, coalesce: Option<&str>) {
        if before == after {
            return;
        }
        self.history.execute(
            &mut self.text,
            Box::new(TextReplaceOp {
                label: label.into(),
                coalesce: coalesce.map(str::to_owned),
                before,
                after,
            }),
        );
    }

    fn line_start_char(&self, target_line: usize) -> usize {
        if target_line == 0 {
            return 0;
        }
        let mut line = 0usize;
        for (idx, ch) in self.text.chars().enumerate() {
            if ch == '\n' {
                line += 1;
                if line == target_line {
                    return idx + 1;
                }
            }
        }
        self.char_count()
    }

    fn line_end_char(&self, target_line: usize) -> usize {
        let start = self.line_start_char(target_line);
        for (offset, ch) in self.text.chars().skip(start).enumerate() {
            if ch == '\n' {
                return start + offset;
            }
        }
        self.char_count()
    }
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

/// Returns `true` for strong right-to-left characters (Hebrew, Arabic, Syriac,
/// Thaana, and Arabic presentation forms) using Unicode codepoint blocks.
pub fn is_rtl_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0590..=0x05FF // Hebrew
            | 0x0600..=0x06FF // Arabic
            | 0x0700..=0x074F // Syriac
            | 0x0750..=0x077F // Arabic Supplement
            | 0x0780..=0x07BF // Thaana
            | 0x08A0..=0x08FF // Arabic Extended-A
            | 0xFB1D..=0xFB4F // Hebrew Presentation Forms
            | 0xFB50..=0xFDFF // Arabic Presentation Forms-A
            | 0xFE70..=0xFEFF // Arabic Presentation Forms-B
    )
}

/// Returns `true` for strong left-to-right alphabetic scripts (Latin, Greek,
/// Cyrillic, Indic Devanagari–Malayalam, Thai, Hangul, Han, Hiragana, Katakana).
pub fn is_strong_ltr_char(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || matches!(
            ch as u32,
            0x00C0..=0x02AF // Latin Extended
                | 0x0370..=0x052F // Greek & Cyrillic
                | 0x0900..=0x0DFF // Indic (Devanagari, Bengali, Gurmukhi, Gujarati, Oriya, Tamil, Telugu, Kannada, Malayalam, Sinhala)
                | 0x0E00..=0x0E7F // Thai
                | 0x3040..=0x30FF // Hiragana & Katakana
                | 0x4E00..=0x9FFF // CJK Unified Ideographs
                | 0xAC00..=0xD7AF // Hangul Syllables
        )
}

/// Implements UAX #9 P2/P3 first-strong paragraph direction detection via
/// `dl_ui::text_engine` (`unicode-bidi`) when `shaping` is enabled.
pub fn detect_paragraph_direction(text: &str) -> TextDirection {
    #[cfg(feature = "shaping")]
    {
        return match dl_ui::text_engine::detect_paragraph_direction(text) {
            dl_ui::text_engine::ScriptDirection::Rtl => TextDirection::Rtl,
            dl_ui::text_engine::ScriptDirection::Ltr => TextDirection::Ltr,
        };
    }
    #[cfg(not(feature = "shaping"))]
    {
        for ch in text.chars() {
            if is_rtl_char(ch) {
                return TextDirection::Rtl;
            }
            if is_strong_ltr_char(ch) {
                return TextDirection::Ltr;
            }
        }
        TextDirection::Ltr
    }
}

/// Reorders a single paragraph into visual display order via `dl_ui::text_engine`
/// (`unicode-bidi` UAX #9) when `shaping` is enabled.
pub fn reorder_bidi_runs(text: &str, base: TextDirection) -> String {
    #[cfg(feature = "shaping")]
    {
        let dir = if base.is_rtl() {
            dl_ui::text_engine::ScriptDirection::Rtl
        } else {
            dl_ui::text_engine::ScriptDirection::Ltr
        };
        return dl_ui::text_engine::reorder_bidi_runs(text, dir);
    }
    #[cfg(not(feature = "shaping"))]
    {
        if text.is_empty() {
            return String::new();
        }
        let has_rtl = text.chars().any(is_rtl_char);
        if !has_rtl && !base.is_rtl() {
            return text.to_owned();
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum RunDir {
            Ltr,
            Rtl,
        }
        let mut runs: Vec<(RunDir, String)> = Vec::new();
        let default_dir = if base.is_rtl() {
            RunDir::Rtl
        } else {
            RunDir::Ltr
        };
        for ch in text.chars() {
            let dir = if is_rtl_char(ch) {
                RunDir::Rtl
            } else if is_strong_ltr_char(ch) {
                RunDir::Ltr
            } else {
                runs.last().map(|(d, _)| *d).unwrap_or(default_dir)
            };
            if let Some((last_d, buf)) = runs.last_mut() {
                if *last_d == dir {
                    buf.push(ch);
                    continue;
                }
            }
            let mut s = String::new();
            s.push(ch);
            runs.push((dir, s));
        }
        if base.is_rtl() {
            runs.reverse();
        }
        let mut out = String::with_capacity(text.len());
        for (dir, seg) in runs {
            if dir == RunDir::Rtl {
                out.extend(seg.chars().rev());
            } else {
                out.push_str(&seg);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_buffer_handles_unicode_selection_ime_clipboard_and_undo() {
        let mut buf = TextBuffer::new("hello\nworld", true);
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.word_count(), 2);
        buf.set_cursor(0, false);
        buf.move_right(true);
        buf.move_right(true);
        assert_eq!(buf.selected_text().as_deref(), Some("he"));
        assert_eq!(buf.copy_selection().as_deref(), Some("he"));
        assert_eq!(buf.cut_selection().as_deref(), Some("he"));
        assert_eq!(buf.text(), "llo\nworld");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hello\nworld");
        assert!(buf.redo());
        assert_eq!(buf.text(), "llo\nworld");

        // IME preedit + Unicode commit
        assert!(buf.handle_ime(ImeEvent::Preedit {
            text: "日本語".into(),
            cursor_start: 0,
            cursor_end: 3
        }));
        assert!(buf.display_with_preedit().starts_with("日本語llo"));
        assert!(buf.handle_ime(ImeEvent::Commit("é".into())));
        assert!(buf.text().starts_with("éllo"));
        assert!(buf.preedit.is_none());

        buf.move_vertical(1, false);
        assert_eq!(buf.cursor_line_col().0, 1);
        buf.ensure_cursor_visible(1);
        assert_eq!(buf.scroll_y_lines, 1);
    }

    #[test]
    fn bidi_detection_and_multilingual_scripts_preserve_integrity() {
        assert_eq!(
            detect_paragraph_direction("Hello world"),
            TextDirection::Ltr
        );
        assert_eq!(detect_paragraph_direction("नमस्ते दुनिया"), TextDirection::Ltr);
        assert_eq!(
            detect_paragraph_direction("مرحبا بالعالم"),
            TextDirection::Rtl
        );
        assert_eq!(detect_paragraph_direction("שלום עולם"), TextDirection::Rtl);
        assert_eq!(
            detect_paragraph_direction("  123 مرحبا"),
            TextDirection::Rtl
        );
        assert_eq!(
            detect_paragraph_direction("日本語テスト"),
            TextDirection::Ltr
        );

        // Mixed RTL base sentence keeps embedded LTR run intact while reversing RTL order.
        let mixed = reorder_bidi_runs("مرحبا DLDesktop", TextDirection::Rtl);
        assert!(mixed.contains("DLDesktop"));
        assert_ne!(mixed, "مرحبا DLDesktop");

        // Indic (Devanagari), Arabic, CJK, and emoji edits keep UTF-8 boundaries intact.
        let mut multi = TextBuffer::new("नमस्ते مرحبا 🚀", true);
        multi.select_all();
        assert_eq!(multi.selected_text().as_deref(), Some("नमस्ते مرحبا 🚀"));
        multi.set_cursor(0, false);
        multi.move_right(true);
        assert_eq!(multi.selected_text().as_deref(), Some("न"));
        multi.insert_text("हिंदी ", None);
        assert!(multi.text().starts_with("हिंदी मस्ते"));
        assert!(multi.undo());
        assert_eq!(multi.text(), "नमस्ते مرحبا 🚀");
    }
}
