// SPDX-License-Identifier: MIT OR Apache-2.0
//! Document tabs, editor state, command identifiers, search/replace, recovery,
//! drag-and-drop URI parsing, and shared coordinate/hit-testing geometry.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dl_kit::sdk::editor::*;
use dl_kit::sdk::prelude::*;

use crate::prefs::{
    default_prefs_path, default_recent_path, default_recovery_dir, load_prefs, save_prefs,
    EditorPrefs, PreviewMode,
};

pub const CMD_NEW: &str = "file.new";
pub const CMD_NEW_WINDOW: &str = "file.new_window";
pub const CMD_OPEN: &str = "file.open";
pub const CMD_SAVE: &str = "file.save";
pub const CMD_SAVE_AS: &str = "file.save_as";
pub const CMD_SAVE_ALL: &str = "file.save_all";
pub const CMD_CLOSE_TAB: &str = "file.close_tab";
pub const CMD_CLOSE_OTHER_TABS: &str = "file.close_other_tabs";
pub const CMD_CLOSE_ALL_TABS: &str = "file.close_all_tabs";
pub const CMD_RECENT_TOGGLE: &str = "file.recent_toggle";
pub const CMD_RECENT_CLEAR: &str = "file.recent_clear";
pub const CMD_RECENT_CLOSE: &str = "file.recent_close";
pub const CMD_OPEN_RECENT_PREFIX: &str = "file.open_recent.";
pub const CMD_TAB_COPY_PATH: &str = "tab.copy_path";

pub const CMD_UNDO: &str = "edit.undo";
pub const CMD_REDO: &str = "edit.redo";
pub const CMD_CUT: &str = "edit.cut";
pub const CMD_COPY: &str = "edit.copy";
pub const CMD_PASTE: &str = "edit.paste";
pub const CMD_SELECT_ALL: &str = "edit.select_all";
pub const CMD_FIND: &str = "edit.find";
pub const CMD_FIND_REPLACE: &str = "edit.find_replace";
pub const CMD_FIND_NEXT: &str = "edit.find_next";
pub const CMD_FIND_PREV: &str = "edit.find_prev";
pub const CMD_FIND_CASE: &str = "edit.find_case";
pub const CMD_FIND_CLOSE: &str = "edit.find_close";
pub const CMD_REPLACE_ONE: &str = "edit.replace_one";
pub const CMD_REPLACE_ALL: &str = "edit.replace_all";

pub const CMD_TOGGLE_WRAP: &str = "view.toggle_wrap";
pub const CMD_TOGGLE_NUMBERS: &str = "view.toggle_line_numbers";
pub const CMD_TOGGLE_SYNTAX: &str = "view.toggle_syntax";
pub const CMD_PREVIEW_MODE: &str = "view.cycle_preview";
pub const CMD_ZOOM_IN: &str = "view.zoom_in";
pub const CMD_ZOOM_OUT: &str = "view.zoom_out";
pub const CMD_ZOOM_RESET: &str = "view.zoom_reset";

pub const CMD_TOGGLE_LE: &str = "format.toggle_line_ending";
pub const CMD_CYCLE_ENCODING: &str = "format.cycle_encoding";
pub const CMD_CYCLE_LANGUAGE: &str = "format.cycle_language";

pub const CMD_CONFLICT_RELOAD: &str = "conflict.reload";
pub const CMD_CONFLICT_OVERWRITE: &str = "conflict.overwrite";
pub const CMD_CONFLICT_DISMISS: &str = "conflict.dismiss";

pub const CMD_CONFIRM_SAVE: &str = "dialog.save";
pub const CMD_CONFIRM_DISCARD: &str = "dialog.discard";
pub const CMD_CONFIRM_CANCEL: &str = "dialog.cancel";
pub const CMD_OVERLAY_DISMISS: &str = "overlay.dismiss";

pub const CMD_PREFS_TOGGLE: &str = "prefs.toggle";
pub const CMD_PREFS_CLOSE: &str = "prefs.close";
pub const CMD_PREF_FONT_FAMILY: &str = "prefs.font_family";
pub const CMD_PREF_FONT_DEC: &str = "prefs.font_dec";
pub const CMD_PREF_FONT_INC: &str = "prefs.font_inc";
pub const CMD_PREF_LINE_SPACING: &str = "prefs.line_spacing";
pub const CMD_PREF_TAB_WIDTH: &str = "prefs.tab_width";
pub const CMD_PREF_INDENT_MODE: &str = "prefs.indent_mode";
pub const CMD_PREF_ENCODING: &str = "prefs.encoding";
pub const CMD_PREF_LE: &str = "prefs.line_ending";
pub const CMD_PREF_WRAP: &str = "prefs.wrap";
pub const CMD_PREF_NUMBERS: &str = "prefs.numbers";
pub const CMD_PREF_SYNTAX: &str = "prefs.syntax";
pub const CMD_PREF_PREVIEW: &str = "prefs.preview";
pub const CMD_PREF_AUTOSAVE: &str = "prefs.autosave";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    Tab(usize),
    Others(usize),
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuKind {
    Editor,
    Tab(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchHandle {
    Start,
    End,
}

/// Visual layout line mapped back to exact UTF-8 byte offsets in the buffer,
/// carrying syntax spans computed against the **full logical line** so wrapped
/// comments, strings, and keywords keep accurate highlighting across breaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualLine {
    pub logical_line: usize,
    pub is_first_segment: bool,
    pub start_byte: usize,
    pub end_byte: usize,
    pub text: String,
    pub spans: Vec<HighlightSpan>,
}

pub struct EditorTab {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub title: String,
    pub buffer: PieceTableBuffer,
    pub language: SyntaxLanguage,
    pub cursor_byte: usize,
    pub anchor_byte: Option<usize>,
    pub scroll_line: usize,
    pub disk_mtime: Option<SystemTime>,
    pub external_conflict: bool,
    pub ime_preedit: Option<(String, usize, usize)>,
}

impl EditorTab {
    pub fn untitled(id: u64, prefs: &EditorPrefs) -> Self {
        let mut buffer = PieceTableBuffer::new("");
        buffer.encoding = prefs.default_encoding;
        buffer.line_ending = prefs.default_line_ending;
        Self {
            id,
            path: None,
            title: format!("Untitled-{id}.txt"),
            buffer,
            language: SyntaxLanguage::Plain,
            cursor_byte: 0,
            anchor_byte: None,
            scroll_line: 0,
            disk_mtime: None,
            external_conflict: false,
            ime_preedit: None,
        }
    }

    pub fn from_file(id: u64, path: PathBuf) -> Result<Self, String> {
        let bytes = fs::read(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Document")
            .to_owned();
        let language = SyntaxLanguage::from_filename(&title);
        Ok(Self {
            id,
            path: Some(path),
            title,
            buffer: PieceTableBuffer::from_bytes(&bytes),
            language,
            cursor_byte: 0,
            anchor_byte: None,
            scroll_line: 0,
            disk_mtime: mtime,
            external_conflict: false,
            ime_preedit: None,
        })
    }

    pub fn tab_label(&self) -> String {
        if self.buffer.is_dirty() {
            format!("• {}", self.title)
        } else {
            self.title.clone()
        }
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        let bytes = self.buffer.to_bytes()?;
        let mtime = save_file_atomic(path, &bytes)?;
        self.buffer.mark_saved();
        self.path = Some(path.to_path_buf());
        self.disk_mtime = mtime;
        self.external_conflict = false;
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            self.title = name.to_owned();
            self.language = SyntaxLanguage::from_filename(name);
        }
        Ok(())
    }

    pub fn reload_from_disk(&mut self) -> Result<(), String> {
        let Some(ref p) = self.path.clone() else {
            return Err("Document has not been saved to disk".into());
        };
        let bytes = fs::read(p).map_err(|e| format!("reload {}: {e}", p.display()))?;
        let mtime = fs::metadata(p).ok().and_then(|m| m.modified().ok());
        self.buffer = PieceTableBuffer::from_bytes(&bytes);
        self.disk_mtime = mtime;
        self.external_conflict = false;
        self.cursor_byte = self.cursor_byte.min(self.buffer.byte_len());
        self.anchor_byte = None;
        self.scroll_line = self
            .scroll_line
            .min(self.buffer.line_count().saturating_sub(1));
        Ok(())
    }

    pub fn overwrite_to_disk(&mut self) -> Result<(), String> {
        let Some(p) = self.path.clone() else {
            return Err("Document has not been saved to disk".into());
        };
        self.save_to(&p)
    }

    pub fn check_external_modification(&mut self) -> bool {
        if let Some(ref p) = self.path {
            if file_modified_externally(p, self.disk_mtime) {
                self.external_conflict = true;
                return true;
            }
        }
        false
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let a = self.anchor_byte?;
        if a == self.cursor_byte {
            None
        } else {
            Some((a.min(self.cursor_byte), a.max(self.cursor_byte)))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (s, e) = self.selection_range()?;
        let len = self.buffer.byte_len();
        Some(self.buffer.slice_byte_range(s.min(len), e.min(len)))
    }

    pub fn insert_text(&mut self, text: &str) {
        if let Some((s, e)) = self.selection_range() {
            self.buffer.delete(s, e);
            self.cursor_byte = s;
            self.anchor_byte = None;
        }
        let before_len = self.buffer.byte_len();
        self.buffer.insert(self.cursor_byte, text);
        let inserted = self.buffer.byte_len().saturating_sub(before_len);
        self.cursor_byte = (self.cursor_byte + inserted).min(self.buffer.byte_len());
        self.ime_preedit = None;
    }

    pub fn insert_indent(&mut self, prefs: &EditorPrefs) {
        let ind = prefs.indent_text();
        self.insert_text(&ind);
    }

    pub fn delete_surrounding(&mut self, before_chars: usize, after_chars: usize) {
        let raw = self.buffer.to_string_raw();
        let mut s = self.cursor_byte.min(raw.len());
        for _ in 0..before_chars {
            s = prev_grapheme_boundary(&raw, s);
        }
        let mut e = self.cursor_byte.min(raw.len());
        for _ in 0..after_chars {
            e = next_grapheme_boundary(&raw, e);
        }
        if e > s {
            self.buffer.delete(s, e);
            self.cursor_byte = s;
            self.anchor_byte = None;
        }
    }

    pub fn backspace(&mut self) {
        if let Some((s, e)) = self.selection_range() {
            self.buffer.delete(s, e);
            self.cursor_byte = s;
            self.anchor_byte = None;
            return;
        }
        if self.cursor_byte == 0 {
            return;
        }
        let raw = self.buffer.to_string_raw();
        let prev = prev_grapheme_boundary(&raw, self.cursor_byte);
        self.buffer.delete(prev, self.cursor_byte);
        self.cursor_byte = prev;
    }

    pub fn delete_forward(&mut self) {
        if let Some((s, e)) = self.selection_range() {
            self.buffer.delete(s, e);
            self.cursor_byte = s;
            self.anchor_byte = None;
            return;
        }
        let raw = self.buffer.to_string_raw();
        let next = next_grapheme_boundary(&raw, self.cursor_byte);
        if next > self.cursor_byte {
            self.buffer.delete(self.cursor_byte, next);
        }
    }

    pub fn move_left(&mut self, extend: bool) {
        let raw = self.buffer.to_string_raw();
        self.apply_selection_extend(extend);
        self.cursor_byte = prev_grapheme_boundary(&raw, self.cursor_byte);
    }

    pub fn move_right(&mut self, extend: bool) {
        let raw = self.buffer.to_string_raw();
        self.apply_selection_extend(extend);
        self.cursor_byte = next_grapheme_boundary(&raw, self.cursor_byte);
    }

    pub fn move_word_left(&mut self, extend: bool) {
        let raw = self.buffer.to_string_raw();
        self.apply_selection_extend(extend);
        self.cursor_byte = prev_word_boundary(&raw, self.cursor_byte);
    }

    pub fn move_word_right(&mut self, extend: bool) {
        let raw = self.buffer.to_string_raw();
        self.apply_selection_extend(extend);
        self.cursor_byte = next_word_boundary(&raw, self.cursor_byte);
    }

    pub fn move_line_home(&mut self, extend: bool) {
        self.apply_selection_extend(extend);
        let (ln, _) = self.buffer.byte_to_line_col(self.cursor_byte);
        self.cursor_byte = self.buffer.line_col_to_byte(ln, 0);
    }

    pub fn move_line_end(&mut self, extend: bool) {
        self.apply_selection_extend(extend);
        let (ln, _) = self.buffer.byte_to_line_col(self.cursor_byte);
        if let Some((_, end)) = self.buffer.line_byte_bounds(ln) {
            self.cursor_byte = end;
        }
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        self.apply_selection_extend(extend);
        self.cursor_byte = 0;
        self.scroll_line = 0;
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        self.apply_selection_extend(extend);
        self.cursor_byte = self.buffer.byte_len();
        self.scroll_line = self.buffer.line_count().saturating_sub(1);
    }

    pub fn move_vertical(&mut self, delta_lines: isize, extend: bool) {
        self.apply_selection_extend(extend);
        let (ln, col) = self.buffer.byte_to_line_col(self.cursor_byte);
        let max_ln = self.buffer.line_count().saturating_sub(1);
        let target_ln = (ln as isize + delta_lines).clamp(0, max_ln as isize) as usize;
        self.cursor_byte = self.buffer.line_col_to_byte(target_ln, col);
    }

    pub fn select_word_at(&mut self, byte_pos: usize) {
        let raw = self.buffer.to_string_raw();
        let (s, e) = word_range_at(&raw, byte_pos);
        self.anchor_byte = Some(s);
        self.cursor_byte = e;
    }

    pub fn apply_selection_extend(&mut self, extend: bool) {
        if extend && self.anchor_byte.is_none() {
            self.anchor_byte = Some(self.cursor_byte);
        } else if !extend {
            self.anchor_byte = None;
        }
    }

    pub fn ensure_cursor_visible(&mut self, visible_lines: usize) {
        let (ln, _) = self.buffer.byte_to_line_col(self.cursor_byte);
        let vis = visible_lines.max(1);
        if ln < self.scroll_line {
            self.scroll_line = ln;
        } else if ln >= self.scroll_line + vis {
            self.scroll_line = ln + 1 - vis;
        }
    }

    /// Computes wrapped visual lines starting at `self.scroll_line` for up to `max_rows`,
    /// highlighting each logical line once and slicing spans across wrapped segments.
    pub fn visible_visual_lines(
        &mut self,
        max_rows: usize,
        wrap: bool,
        max_cols: usize,
    ) -> Vec<VisualLine> {
        let start_ln = self.scroll_line;
        let lang = self.language;
        let lines = self.buffer.slice_lines(start_ln, start_ln + max_rows + 2);
        let mut out = Vec::with_capacity(max_rows);
        for (line_idx, text) in lines {
            if out.len() >= max_rows {
                break;
            }
            let (line_start, _) = self.buffer.line_byte_bounds(line_idx).unwrap_or((0, 0));
            let full_spans = highlight_line(lang, &text);
            let segs = if wrap && max_cols > 0 {
                wrap_line_offsets(&text, max_cols)
            } else {
                vec![(0, text.len())]
            };
            for (seg_idx, (rel_s, rel_e)) in segs.into_iter().enumerate() {
                if out.len() >= max_rows {
                    break;
                }
                let mut seg_spans = Vec::new();
                for sp in &full_spans {
                    if sp.end <= rel_s || sp.start >= rel_e {
                        continue;
                    }
                    seg_spans.push(HighlightSpan {
                        start: sp.start.max(rel_s) - rel_s,
                        end: sp.end.min(rel_e) - rel_s,
                        token: sp.token,
                    });
                }
                out.push(VisualLine {
                    logical_line: line_idx,
                    is_first_segment: seg_idx == 0,
                    start_byte: line_start + rel_s,
                    end_byte: line_start + rel_e,
                    text: text[rel_s..rel_e].to_owned(),
                    spans: seg_spans,
                });
            }
        }
        out
    }

    /// Maps screen pointer/touch coordinates to exact UTF-8 byte offsets using
    /// `FontAtlas` glyph advances (honoring wrapping and grapheme boundaries).
    pub fn point_to_byte(&mut self, pos: Point, editor_rect: Rect, prefs: &EditorPrefs) -> usize {
        let gutter_w = gutter_width_px(prefs.show_line_numbers);
        let line_h = line_height_px(prefs.font_px, prefs.line_spacing);
        let rel_row = ((pos.y - (editor_rect.y + 8)).max(0) / line_h) as usize;
        let max_cols = max_wrap_cols(editor_rect.width, gutter_w, prefs.font_px, prefs.word_wrap);
        let vis_lines = self.visible_visual_lines(rel_row + 1, prefs.word_wrap, max_cols);
        let Some(vl) = vis_lines.get(rel_row).or_else(|| vis_lines.last()) else {
            return self.buffer.byte_len();
        };
        let atlas = FontAtlas::for_face(prefs.font_family.font_face());
        let text_x0 = editor_rect.x + gutter_w + 12;
        let target_x = (pos.x - text_x0).max(0) as f32;
        let mut best_rel = 0usize;
        let mut cur_rel = 0usize;
        while cur_rel < vl.text.len() {
            let next_rel = next_grapheme_boundary(&vl.text, cur_rel);
            let w_cur = atlas.measure_width(&vl.text[..cur_rel], prefs.font_px);
            let w_next = atlas.measure_width(&vl.text[..next_rel], prefs.font_px);
            if target_x < (w_cur + w_next) * 0.5 {
                best_rel = cur_rel;
                return vl.start_byte + best_rel;
            }
            cur_rel = next_rel;
            best_rel = next_rel;
        }
        vl.start_byte + best_rel.min(vl.text.len())
    }
}

pub fn gutter_width_px(show_line_numbers: bool) -> i32 {
    if show_line_numbers {
        50
    } else {
        0
    }
}

pub fn line_height_px(font_px: f32, line_spacing: f32) -> i32 {
    (font_px * line_spacing).round().max(18.0) as i32
}

pub fn max_wrap_cols(width: u32, gutter_w: i32, font_px: f32, wrap: bool) -> usize {
    if !wrap {
        return 0;
    }
    let avail = width.saturating_sub((gutter_w + 34) as u32) as f32;
    let avg_ch = FontAtlas::for_face(FontFace::Mono)
        .measure_width("M", font_px)
        .max(font_px * 0.55);
    (avail / avg_ch).floor().max(12.0) as usize
}

/// Wraps a logical line returning `(rel_start, rel_end)` byte offsets matching
/// `dl_kit::sdk::editor::wrap_line` boundaries without losing leading/trailing offsets.
pub fn wrap_line_offsets(line: &str, max_cols: usize) -> Vec<(usize, usize)> {
    if max_cols == 0 || line.chars().count() <= max_cols {
        return vec![(0, line.len())];
    }
    let mut out = Vec::new();
    let mut seg_start = 0usize;
    let mut cur_chars = 0usize;
    let mut last_space_end: Option<usize> = None;

    let mut i = 0usize;
    while i < line.len() {
        let ch = line[i..].chars().next().unwrap();
        let next = i + ch.len_utf8();
        cur_chars += 1;
        if ch == ' ' {
            last_space_end = Some(next);
        }
        if cur_chars > max_cols {
            let split_at = if let Some(sp) = last_space_end {
                if sp > seg_start {
                    sp
                } else {
                    i
                }
            } else {
                i
            };
            let trimmed_end = line[seg_start..split_at].trim_end().len() + seg_start;
            out.push((seg_start, trimmed_end.max(seg_start)));
            seg_start = split_at;
            last_space_end = None;
            cur_chars = line[seg_start..next].chars().count();
        }
        i = next;
    }
    if seg_start <= line.len() {
        out.push((seg_start, line.len()));
    }
    if out.is_empty() {
        out.push((0, line.len()));
    }
    out
}

/// Computes `(editor_rect, preview_rect, divider_rect, is_vertical_split)`.
/// On narrow/portrait widths (`bounds.width < 600`), Split mode automatically
/// stacks vertically so both panes receive full readable width.
pub fn editor_pane_rects(
    bounds: Rect,
    preview_mode: PreviewMode,
    split_ratio: f32,
) -> (Option<Rect>, Option<Rect>, Option<Rect>, bool) {
    match preview_mode {
        PreviewMode::EditorOnly => (Some(bounds), None, None, false),
        PreviewMode::PreviewOnly => (None, Some(bounds), None, false),
        PreviewMode::Split if bounds.width < 600 => {
            let div_h = 8u32;
            let usable = bounds.height.saturating_sub(div_h);
            let top_h = ((usable as f32) * split_ratio.clamp(0.25, 0.75)).round() as u32;
            let er = Rect::new(bounds.x, bounds.y, bounds.width, top_h);
            let dr = Rect::new(bounds.x, er.bottom(), bounds.width, div_h);
            let pr = Rect::new(
                bounds.x,
                dr.bottom(),
                bounds.width,
                bounds.height.saturating_sub(top_h + div_h),
            );
            (Some(er), Some(pr), Some(dr), true)
        }
        PreviewMode::Split => {
            let div_w = 8u32;
            let usable = bounds.width.saturating_sub(div_w);
            let left_w = ((usable as f32) * split_ratio.clamp(0.25, 0.75)).round() as u32;
            let er = Rect::new(bounds.x, bounds.y, left_w, bounds.height);
            let dr = Rect::new(er.right(), bounds.y, div_w, bounds.height);
            let pr = Rect::new(
                dr.right(),
                bounds.y,
                bounds.width.saturating_sub(left_w + div_w),
                bounds.height,
            );
            (Some(er), Some(pr), Some(dr), false)
        }
    }
}

pub fn scrollbar_thumb_rect(
    editor_rect: Rect,
    scroll_line: usize,
    total_lines: usize,
    visible_lines: usize,
) -> Option<(Rect, Rect)> {
    if total_lines <= visible_lines || editor_rect.height < 40 {
        return None;
    }
    let track = Rect::new(
        editor_rect.right() - 10,
        editor_rect.y + 6,
        6,
        editor_rect.height.saturating_sub(12),
    );
    let ratio = (visible_lines as f32 / total_lines as f32).clamp(0.08, 1.0);
    let thumb_h = ((track.height as f32) * ratio).round().max(24.0) as u32;
    let max_scroll = total_lines.saturating_sub(visible_lines).max(1);
    let travel = track.height.saturating_sub(thumb_h);
    let pos =
        (scroll_line.min(max_scroll) as f32 / max_scroll as f32 * travel as f32).round() as i32;
    let thumb = Rect::new(track.x, track.y + pos, track.width, thumb_h);
    Some((track, thumb))
}

/// Decodes a `text/uri-list` or plain-path drag-and-drop payload into local file paths.
pub fn parse_dropped_paths(payload: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in payload.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let path_str = if let Some(rest) = trimmed.strip_prefix("file://localhost/") {
            format!("/{}", percent_decode(rest))
        } else if let Some(rest) = trimmed.strip_prefix("file://") {
            percent_decode(rest)
        } else {
            trimmed.to_owned()
        };
        let p = PathBuf::from(path_str);
        if p.is_file() {
            out.push(p);
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub struct EditorSharedState {
    pub tabs: Vec<EditorTab>,
    pub active: usize,
    pub next_id: u64,
    pub prefs: EditorPrefs,
    pub prefs_path: PathBuf,
    pub preview_mode: PreviewMode,
    pub find_query: String,
    pub replace_query: String,
    pub find_case_sensitive: bool,
    pub find_match_label: String,
    pub show_find: bool,
    pub show_replace: bool,
    pub show_prefs: bool,
    pub show_recent: bool,
    pub recent: RecentDocuments,
    pub recent_path: PathBuf,
    pub status: String,
    pub recovery_dir: PathBuf,
    pub confirm_action: Option<ConfirmAction>,
    pub context_menu: Option<(ContextMenuKind, Point)>,
    pub dragging_selection: bool,
    pub dragging_scrollbar: bool,
    pub dragging_split: bool,
    pub dragging_handle: Option<TouchHandle>,
    pub split_ratio: f32,
    pub tab_scroll: usize,
    pub last_editor_rect: Rect,
    pub last_viewport_rect: Rect,
    pub selection_handle_start: Option<Point>,
    pub selection_handle_end: Option<Point>,
}

impl Default for EditorSharedState {
    fn default() -> Self {
        let prefs_path = default_prefs_path();
        let prefs = load_prefs(&prefs_path);
        let recent_path = default_recent_path();
        let recent = RecentDocuments::load_from_file(&recent_path, 12);
        let recovery_dir = default_recovery_dir();
        let preview_mode = prefs.default_preview_mode;
        Self {
            tabs: vec![EditorTab::untitled(1, &prefs)],
            active: 0,
            next_id: 2,
            prefs,
            prefs_path,
            preview_mode,
            find_query: String::new(),
            replace_query: String::new(),
            find_case_sensitive: false,
            find_match_label: String::new(),
            show_find: false,
            show_replace: false,
            show_prefs: false,
            show_recent: false,
            recent,
            recent_path,
            status: "Ready".into(),
            recovery_dir,
            confirm_action: None,
            context_menu: None,
            dragging_selection: false,
            dragging_scrollbar: false,
            dragging_split: false,
            dragging_handle: None,
            split_ratio: 0.5,
            tab_scroll: 0,
            last_editor_rect: Rect::new(0, 0, 800, 480),
            last_viewport_rect: Rect::new(0, 0, 800, 480),
            selection_handle_start: None,
            selection_handle_end: None,
        }
    }
}

impl EditorSharedState {
    pub fn current(&self) -> &EditorTab {
        &self.tabs[self.active.min(self.tabs.len() - 1)]
    }

    pub fn current_mut(&mut self) -> &mut EditorTab {
        let idx = self.active.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }

    pub fn new_tab(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        let tab = EditorTab::untitled(id, &self.prefs);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.status = "Created new document".into();
    }

    pub fn open_path(&mut self, path: PathBuf) -> Result<(), String> {
        if let Some(existing) = self
            .tabs
            .iter()
            .position(|t| t.path.as_ref() == Some(&path))
        {
            self.active = existing;
            self.status = format!("Switched to {}", self.tabs[existing].title);
            return Ok(());
        }
        let tab = EditorTab::from_file(self.next_id, path.clone())?;
        self.next_id += 1;
        self.recent.push(path);
        let _ = self.persist_recent();
        let replace_empty = self.tabs.len() == 1
            && self.tabs[0].path.is_none()
            && self.tabs[0].buffer.is_empty()
            && !self.tabs[0].buffer.is_dirty();
        if replace_empty {
            self.tabs[0] = tab;
            self.active = 0;
        } else {
            self.tabs.push(tab);
            self.active = self.tabs.len() - 1;
        }
        self.status = format!("Opened {}", self.current().title);
        Ok(())
    }

    pub fn open_dropped_payload(&mut self, payload: &str) -> usize {
        let paths = parse_dropped_paths(payload);
        let mut opened = 0usize;
        for p in paths {
            match self.open_path(p) {
                Ok(()) => opened += 1,
                Err(e) => self.status = e,
            }
        }
        opened
    }

    pub fn save_tab_at(&mut self, idx: usize) -> Result<bool, String> {
        let Some(path) = self.tabs.get(idx).and_then(|t| t.path.clone()) else {
            return Ok(false);
        };
        let id = self.tabs[idx].id;
        self.tabs[idx].save_to(&path)?;
        let key = format!("tab_{id}");
        clear_recovery_snapshot(&self.recovery_dir, &key);
        self.recent.push(path);
        let _ = self.persist_recent();
        Ok(true)
    }

    pub fn save_all(&mut self) -> (usize, usize) {
        let mut saved = 0usize;
        let mut untitled_dirty = 0usize;
        for i in 0..self.tabs.len() {
            if !self.tabs[i].buffer.is_dirty() {
                continue;
            }
            if self.tabs[i].path.is_none() {
                untitled_dirty += 1;
                continue;
            }
            match self.save_tab_at(i) {
                Ok(true) => saved += 1,
                Ok(false) => {}
                Err(e) => {
                    self.status = e;
                    return (saved, untitled_dirty);
                }
            }
        }
        self.status = if untitled_dirty > 0 {
            format!("Saved {saved}; {untitled_dirty} untitled tab(s) need Save As")
        } else {
            format!("Saved {saved} document(s)")
        };
        (saved, untitled_dirty)
    }

    pub fn force_close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let key = format!("tab_{}", self.tabs[idx].id);
        clear_recovery_snapshot(&self.recovery_dir, &key);
        if self.tabs.len() > 1 {
            self.tabs.remove(idx);
            self.active = self.active.min(self.tabs.len() - 1);
            self.tab_scroll = self.tab_scroll.min(self.tabs.len().saturating_sub(1));
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.tabs[0] = EditorTab::untitled(id, &self.prefs);
            self.active = 0;
        }
    }

    pub fn request_close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tabs[idx].buffer.is_dirty() {
            self.confirm_action = Some(ConfirmAction::Tab(idx));
        } else {
            self.force_close_tab(idx);
        }
    }

    pub fn request_close_others(&mut self, keep_idx: usize) {
        let any_dirty = self
            .tabs
            .iter()
            .enumerate()
            .any(|(i, t)| i != keep_idx && t.buffer.is_dirty());
        if any_dirty {
            self.confirm_action = Some(ConfirmAction::Others(keep_idx));
        } else {
            self.force_close_others(keep_idx);
        }
    }

    pub fn force_close_others(&mut self, keep_idx: usize) {
        if keep_idx >= self.tabs.len() {
            return;
        }
        let keep = self.tabs.remove(keep_idx);
        for t in self.tabs.drain(..) {
            clear_recovery_snapshot(&self.recovery_dir, &format!("tab_{}", t.id));
        }
        self.tabs.push(keep);
        self.active = 0;
        self.tab_scroll = 0;
    }

    pub fn request_close_all(&mut self) {
        if self.tabs.iter().any(|t| t.buffer.is_dirty()) {
            self.confirm_action = Some(ConfirmAction::All);
        } else {
            self.force_close_all();
        }
    }

    pub fn force_close_all(&mut self) {
        for t in self.tabs.drain(..) {
            clear_recovery_snapshot(&self.recovery_dir, &format!("tab_{}", t.id));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(EditorTab::untitled(id, &self.prefs));
        self.active = 0;
        self.tab_scroll = 0;
    }

    pub fn update_find_stats(&mut self) {
        if self.find_query.is_empty() {
            self.find_match_label.clear();
            return;
        }
        let hits = self
            .current()
            .buffer
            .find_all(&self.find_query, self.find_case_sensitive);
        if hits.is_empty() {
            self.find_match_label = "0/0".into();
        } else {
            let cur = self.current().selection_range();
            let pos = cur
                .and_then(|r| hits.iter().position(|h| *h == r))
                .map(|i| i + 1)
                .unwrap_or(0);
            self.find_match_label = format!("{pos}/{}", hits.len());
        }
    }

    pub fn find_next(&mut self) -> bool {
        let q = self.find_query.clone();
        let cs = self.find_case_sensitive;
        if q.is_empty() {
            self.status = "Enter search text".into();
            self.find_match_label.clear();
            return false;
        }
        let from = self
            .current()
            .selection_range()
            .map(|(_, e)| e)
            .unwrap_or(self.current().cursor_byte);
        let found = self.current().buffer.find_next(&q, from, cs);
        if let Some(((s, e), idx, total)) = found {
            let tab = self.current_mut();
            tab.anchor_byte = Some(s);
            tab.cursor_byte = e;
            let (ln, _) = tab.buffer.byte_to_line_col(s);
            tab.scroll_line = ln.saturating_sub(2);
            self.find_match_label = format!("{idx}/{total}");
            self.status = format!("Match {idx}/{total}");
            true
        } else {
            self.find_match_label = "0/0".into();
            self.status = "No matches".into();
            false
        }
    }

    pub fn find_prev(&mut self) -> bool {
        let q = self.find_query.clone();
        let cs = self.find_case_sensitive;
        if q.is_empty() {
            self.status = "Enter search text".into();
            self.find_match_label.clear();
            return false;
        }
        let from = self
            .current()
            .selection_range()
            .map(|(s, _)| s)
            .unwrap_or(self.current().cursor_byte);
        let found = self.current().buffer.find_prev(&q, from, cs);
        if let Some(((s, e), idx, total)) = found {
            let tab = self.current_mut();
            tab.anchor_byte = Some(s);
            tab.cursor_byte = e;
            let (ln, _) = tab.buffer.byte_to_line_col(s);
            tab.scroll_line = ln.saturating_sub(2);
            self.find_match_label = format!("{idx}/{total}");
            self.status = format!("Match {idx}/{total}");
            true
        } else {
            self.find_match_label = "0/0".into();
            self.status = "No matches".into();
            false
        }
    }

    pub fn replace_current(&mut self) -> bool {
        let q = self.find_query.clone();
        let r = self.replace_query.clone();
        let cs = self.find_case_sensitive;
        if q.is_empty() {
            return false;
        }
        let sel_matches = self.current().selected_text().is_some_and(|sel| {
            if cs {
                sel == q
            } else {
                sel.to_lowercase() == q.to_lowercase()
            }
        });
        if !sel_matches && !self.find_next() {
            return false;
        }
        if let Some((s, e)) = self.current().selection_range() {
            let new_end = self.current_mut().buffer.replace_range(s, e, &r);
            let tab = self.current_mut();
            tab.cursor_byte = new_end;
            tab.anchor_byte = None;
            let _ = self.find_next();
            self.status = "Replaced match".into();
            return true;
        }
        false
    }

    pub fn replace_all(&mut self) -> usize {
        let q = self.find_query.clone();
        let r = self.replace_query.clone();
        let cs = self.find_case_sensitive;
        let n = self.current_mut().buffer.replace_all(&q, &r, cs);
        self.current_mut().cursor_byte = self
            .current()
            .cursor_byte
            .min(self.current().buffer.byte_len());
        self.current_mut().anchor_byte = None;
        self.update_find_stats();
        self.status = format!("Replaced {n} match(es)");
        n
    }

    pub fn autosave_all(&mut self) -> usize {
        if !self.prefs.autosave_enabled {
            return 0;
        }
        let mut count = 0usize;
        for tab in &self.tabs {
            if tab.buffer.is_dirty() {
                if let Ok(bytes) = tab.buffer.to_bytes() {
                    let key = format!("tab_{}", tab.id);
                    if write_recovery_snapshot_with_path(
                        &self.recovery_dir,
                        &key,
                        tab.path.as_deref(),
                        &bytes,
                    )
                    .is_ok()
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Restores any pending autosave crash-recovery drafts and reports corrupt count.
    pub fn restore_recovery_drafts(&mut self) -> usize {
        let (drafts, corrupt) = list_recovery_snapshots_detailed(&self.recovery_dir);
        let mut restored = 0usize;
        for snap in drafts {
            let id = self.next_id;
            self.next_id += 1;
            let title = snap
                .original_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(|n| format!("Recovered-{n}"))
                .unwrap_or_else(|| format!("Recovered-{}.txt", snap.key));
            let lang = snap
                .original_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(SyntaxLanguage::from_filename)
                .unwrap_or(SyntaxLanguage::Plain);
            let mut buffer = PieceTableBuffer::from_bytes(&snap.bytes);
            // Force dirty so user is prompted before closing a recovered draft.
            if !buffer.is_empty() {
                let len = buffer.byte_len();
                buffer.insert(len, " ");
                buffer.delete(len, len + 1);
            }
            let tab = EditorTab {
                id,
                path: snap.original_path,
                title,
                buffer,
                language: lang,
                cursor_byte: 0,
                anchor_byte: None,
                scroll_line: 0,
                disk_mtime: None,
                external_conflict: false,
                ime_preedit: None,
            };
            if self.tabs.len() == 1
                && self.tabs[0].path.is_none()
                && self.tabs[0].buffer.is_empty()
                && !self.tabs[0].buffer.is_dirty()
            {
                self.tabs[0] = tab;
            } else {
                self.tabs.push(tab);
            }
            self.active = self.tabs.len() - 1;
            restored += 1;
        }
        if restored > 0 && corrupt > 0 {
            self.status = format!("Restored {restored} draft(s); quarantined {corrupt} corrupt");
        } else if restored > 0 {
            self.status = format!("Restored {restored} recovery draft(s)");
        } else if corrupt > 0 {
            self.status = format!("Quarantined {corrupt} corrupt recovery snapshot(s)");
        }
        restored
    }

    pub fn persist_prefs(&self) -> Result<(), String> {
        save_prefs(&self.prefs_path, &self.prefs)
    }

    pub fn persist_recent(&self) -> Result<(), String> {
        self.recent.save_to_file(&self.recent_path)
    }

    pub fn status_line(&mut self) -> String {
        let tab = self.current_mut();
        let (line, col) = tab.buffer.byte_to_line_col(tab.cursor_byte);
        let (lines, words, chars) = tab.buffer.stats();
        let modified = if tab.buffer.is_dirty() {
            "Modified"
        } else {
            "Saved"
        };
        let conflict = if tab.external_conflict {
            "  ·  CONFLICT"
        } else {
            ""
        };
        format!(
            "Ln {}, Col {}  ·  {}L {}W {}C  ·  {}  ·  {}  ·  {}  ·  {}{conflict}  ·  {}",
            line + 1,
            col + 1,
            lines,
            words,
            chars,
            tab.language.label(),
            tab.buffer.encoding.label(),
            tab.buffer.line_ending.label(),
            modified,
            self.status
        )
    }
}
