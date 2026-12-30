// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-edit`: first-party DLDesktop plain-text and Markdown document editor
//! built entirely on `dl-kit`'s retained runtime, component library, and
//! piece-table editing engine (`dl_kit::editor`).

use std::any::Any;
use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use dl_kit::components::*;
use dl_kit::editor::*;
use dl_kit::icon_system::IconName;
use dl_kit::layout::InsetsPx;
use dl_kit::overlays::DialogKind;
use dl_kit::runtime::*;
use dl_kit::sdk::{accent_swatch, AccentColor, ColorRgba, Rect, Size};
use dl_platform_linux::services::linux_service_registry;
use dl_ui::FontFace;

const CMD_NEW: &str = "file.new";
const CMD_OPEN: &str = "file.open";
const CMD_SAVE: &str = "file.save";
const CMD_SAVE_AS: &str = "file.save_as";
const CMD_CLOSE_TAB: &str = "edit.close_tab";
const CMD_UNDO: &str = "edit.undo";
const CMD_REDO: &str = "edit.redo";
const CMD_CUT: &str = "edit.cut";
const CMD_COPY: &str = "edit.copy";
const CMD_PASTE: &str = "edit.paste";
const CMD_SELECT_ALL: &str = "edit.select_all";
const CMD_FIND: &str = "edit.find";
const CMD_FIND_NEXT: &str = "edit.find_next";
const CMD_REPLACE_ALL: &str = "edit.replace_all";
const CMD_TOGGLE_WRAP: &str = "view.toggle_wrap";
const CMD_TOGGLE_NUMBERS: &str = "view.toggle_line_numbers";
const CMD_PREVIEW_MODE: &str = "view.cycle_preview";
const CMD_ZOOM_IN: &str = "view.zoom_in";
const CMD_ZOOM_OUT: &str = "view.zoom_out";
const CMD_TOGGLE_LE: &str = "format.toggle_line_ending";
const CMD_CONFIRM_DISCARD: &str = "dialog.discard";
const CMD_CONFIRM_CANCEL: &str = "dialog.cancel";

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
}

impl EditorTab {
    pub fn untitled(id: u64) -> Self {
        Self {
            id,
            path: None,
            title: format!("Untitled-{id}.txt"),
            buffer: PieceTableBuffer::new(""),
            language: SyntaxLanguage::Plain,
            cursor_byte: 0,
            anchor_byte: None,
            scroll_line: 0,
            disk_mtime: None,
            external_conflict: false,
        }
    }

    pub fn from_file(id: u64, path: PathBuf) -> Result<Self, String> {
        let bytes = fs::read(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let language = SyntaxLanguage::from_extension(ext);
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Document")
            .to_owned();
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
        })
    }

    pub fn tab_label(&self) -> String {
        if self.buffer.is_dirty() {
            format!("* {}", self.title)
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
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        self.language = SyntaxLanguage::from_extension(ext);
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            self.title = name.to_owned();
        }
        Ok(())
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
        let raw = self.buffer.to_string_raw();
        Some(raw[s.min(raw.len())..e.min(raw.len())].to_owned())
    }

    pub fn insert_text(&mut self, text: &str) {
        if let Some((s, e)) = self.selection_range() {
            self.buffer.delete(s, e);
            self.cursor_byte = s;
            self.anchor_byte = None;
        }
        self.buffer.insert(self.cursor_byte, text);
        self.cursor_byte += text.replace("\r\n", "\n").replace('\r', "\n").len();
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

    pub fn point_to_byte(
        &mut self,
        pos: dl_core::Point,
        bounds: Rect,
        font_px: f32,
        show_line_numbers: bool,
    ) -> usize {
        let gutter_w = if show_line_numbers { 46 } else { 0 };
        let line_h = (font_px * 1.5).round().max(18.0) as i32;
        let rel_row = ((pos.y - (bounds.y + 8)).max(0) / line_h) as usize;
        let max_ln = self.buffer.line_count().saturating_sub(1);
        let target_ln = (self.scroll_line + rel_row).min(max_ln);
        let char_w = (font_px * 0.62).max(5.0);
        let rel_x = (pos.x - (bounds.x + gutter_w + 12)).max(0) as f32;
        let approx_col = (rel_x / char_w).round() as usize;
        let line_txt = self.buffer.line_text(target_ln);
        let mut byte_col = 0usize;
        for (i, ch) in line_txt.chars().enumerate() {
            if i >= approx_col {
                break;
            }
            byte_col += ch.len_utf8();
        }
        self.buffer.line_col_to_byte(target_ln, byte_col)
    }

    fn apply_selection_extend(&mut self, extend: bool) {
        if extend && self.anchor_byte.is_none() {
            self.anchor_byte = Some(self.cursor_byte);
        } else if !extend {
            self.anchor_byte = None;
        }
    }
}

pub struct EditorSharedState {
    pub tabs: Vec<EditorTab>,
    pub active: usize,
    pub next_id: u64,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub preview_mode: PreviewMode,
    pub font_px: f32,
    pub find_query: String,
    pub replace_query: String,
    pub show_find: bool,
    pub last_find_idx: usize,
    pub recent: RecentDocuments,
    pub status: String,
    pub recovery_dir: PathBuf,
    pub confirm_close_idx: Option<usize>,
    pub dragging_selection: bool,
    pub context_menu_pos: Option<dl_core::Point>,
}

impl Default for EditorSharedState {
    fn default() -> Self {
        let recovery_dir = env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .unwrap_or_else(env::temp_dir)
            .join("dl/dl-edit-recovery");
        Self {
            tabs: vec![EditorTab::untitled(1)],
            active: 0,
            next_id: 2,
            word_wrap: true,
            show_line_numbers: true,
            preview_mode: PreviewMode::EditorOnly,
            font_px: 13.0,
            find_query: String::new(),
            replace_query: String::new(),
            show_find: false,
            last_find_idx: 0,
            recent: RecentDocuments::new(10),
            status: "Ready".into(),
            recovery_dir,
            confirm_close_idx: None,
            dragging_selection: false,
            context_menu_pos: None,
        }
    }
}

impl EditorSharedState {
    /// Restores any pending autosave crash-recovery drafts from `recovery_dir`.
    pub fn restore_recovery_drafts(&mut self) -> usize {
        let drafts = list_recovery_snapshots(&self.recovery_dir);
        let mut restored = 0usize;
        for (key, bytes) in drafts {
            let id = self.next_id;
            self.next_id += 1;
            let tab = EditorTab {
                id,
                path: None,
                title: format!("Recovered-{key}.txt"),
                buffer: PieceTableBuffer::from_bytes(&bytes),
                language: SyntaxLanguage::Plain,
                cursor_byte: 0,
                anchor_byte: None,
                scroll_line: 0,
                disk_mtime: None,
                external_conflict: false,
            };
            if self.tabs.len() == 1 && self.tabs[0].path.is_none() && self.tabs[0].buffer.is_empty()
            {
                self.tabs[0] = tab;
            } else {
                self.tabs.push(tab);
            }
            self.active = self.tabs.len() - 1;
            restored += 1;
        }
        if restored > 0 {
            self.status = format!("Restored {restored} recovery draft(s)");
        }
        restored
    }
    pub fn current(&self) -> &EditorTab {
        &self.tabs[self.active.min(self.tabs.len() - 1)]
    }

    pub fn current_mut(&mut self) -> &mut EditorTab {
        let idx = self.active.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }

    pub fn open_path(&mut self, path: PathBuf) -> Result<(), String> {
        let tab = EditorTab::from_file(self.next_id, path.clone())?;
        self.next_id += 1;
        self.recent.push(path);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.status = format!("Opened {}", self.current().title);
        Ok(())
    }

    pub fn autosave_all(&mut self) -> usize {
        let mut count = 0usize;
        for tab in &self.tabs {
            if tab.buffer.is_dirty() {
                if let Ok(bytes) = tab.buffer.to_bytes() {
                    let key = format!("tab_{}", tab.id);
                    if write_recovery_snapshot(&self.recovery_dir, &key, &bytes).is_ok() {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    pub fn status_line(&mut self) -> String {
        let tab = self.current_mut();
        let (line, col) = tab.buffer.byte_to_line_col(tab.cursor_byte);
        let (lines, words, chars) = tab.buffer.stats();
        let conflict = if tab.external_conflict {
            " [CONFLICT]"
        } else {
            ""
        };
        format!(
            "Ln {}, Col {}  ·  {} lines  ·  {} words  ·  {} chars  ·  {}  ·  {}  ·  {}{conflict}  ·  {}",
            line + 1,
            col + 1,
            lines,
            words,
            chars,
            tab.language.label(),
            tab.buffer.encoding.label(),
            tab.buffer.line_ending.label(),
            self.status
        )
    }
}

/// Reusable editor viewport component rendering only visible lines with
/// incremental syntax highlighting and optional live Markdown preview.
pub struct EditorViewportComponent {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl Component for EditorViewportComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }
    fn clips_children(&self) -> bool {
        true
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let theme = *painter.theme();
        let mut st = self.shared.borrow_mut();
        let preview_mode = st.preview_mode;
        let show_nums = st.show_line_numbers;
        let font_px = st.font_px;
        let wrap = st.word_wrap;
        let border = if state.focused {
            Some(theme.resolved.colors.accent.primary)
        } else {
            Some(theme.divider)
        };
        painter.fill_rounded_rect(bounds, 10.0, theme.control_bg, border);

        let (editor_r, preview_r) = match preview_mode {
            PreviewMode::EditorOnly => (Some(bounds), None),
            PreviewMode::PreviewOnly => (None, Some(bounds)),
            PreviewMode::Split => {
                let half = bounds.width / 2;
                (
                    Some(Rect::new(
                        bounds.x,
                        bounds.y,
                        half.saturating_sub(1),
                        bounds.height,
                    )),
                    Some(Rect::new(
                        bounds.x + half as i32 + 1,
                        bounds.y,
                        bounds.width.saturating_sub(half + 1),
                        bounds.height,
                    )),
                )
            }
        };

        let line_h = (font_px * 1.5).round().max(18.0) as i32;
        if let Some(er) = editor_r {
            let gutter_w = if show_nums { 46 } else { 0 };
            if show_nums {
                painter.fill_rect(
                    Rect::new(er.x + gutter_w, er.y + 4, 1, er.height.saturating_sub(8)),
                    theme.divider,
                );
            }
            let vis = ((er.height as i32 - 16) / line_h).max(1) as usize;
            let tab = st.current_mut();
            let lang = tab.language;
            let scroll = tab.scroll_line;
            let max_cols = if wrap {
                ((er.width.saturating_sub((gutter_w + 20) as u32) as f32) / (font_px * 0.62))
                    .floor()
                    .max(12.0) as usize
            } else {
                0
            };
            let lines = tab.buffer.slice_lines(scroll, scroll + vis);
            let mut y = er.y + 8;
            for (line_idx, text) in lines {
                if show_nums {
                    painter.draw_text(
                        er.x + 8,
                        y,
                        &format!("{:>4}", line_idx + 1),
                        theme.resolved.colors.text.tertiary,
                        FontFace::Mono,
                        font_px - 1.5,
                        Some(34),
                    );
                }
                let display_lines = if wrap {
                    wrap_line(&text, max_cols)
                } else {
                    vec![text]
                };
                for seg in display_lines {
                    if y + line_h > er.bottom() {
                        break;
                    }
                    let spans = highlight_line(lang, &seg);
                    let primary_tok = spans.first().map(|s| s.token).unwrap_or(SyntaxToken::Plain);
                    let fg = token_color(primary_tok, &theme);
                    painter.draw_text(
                        er.x + gutter_w + 12,
                        y,
                        &seg,
                        fg,
                        FontFace::Mono,
                        font_px,
                        Some(er.width.saturating_sub((gutter_w + 20) as u32)),
                    );
                    y += line_h;
                }
            }
        }

        if let Some(pr) = preview_r {
            if preview_mode == PreviewMode::Split {
                painter.fill_rect(Rect::new(pr.x - 1, pr.y, 1, pr.height), theme.divider);
            }
            let raw = st.current().buffer.to_string_raw();
            let blocks = parse_markdown(&raw);
            let mut y = pr.y + 12;
            for block in blocks {
                if y >= pr.bottom() - 16 {
                    break;
                }
                match block {
                    MarkdownBlock::Heading { level, text } => {
                        let px = (20.0 - level as f32 * 1.5).max(13.0);
                        painter.draw_text(
                            pr.x + 14,
                            y,
                            &text,
                            theme.resolved.colors.accent.primary,
                            FontFace::SansBold,
                            px,
                            Some(pr.width.saturating_sub(28)),
                        );
                        y += (px * 1.55) as i32;
                    }
                    MarkdownBlock::ListItem(text) => {
                        painter.draw_text(
                            pr.x + 22,
                            y,
                            &format!("• {text}"),
                            theme.resolved.colors.text.primary,
                            FontFace::Sans,
                            font_px,
                            Some(pr.width.saturating_sub(34)),
                        );
                        y += line_h;
                    }
                    MarkdownBlock::BlockQuote(text) => {
                        painter.fill_rect(
                            Rect::new(pr.x + 14, y + 2, 3, (line_h - 4) as u32),
                            theme.resolved.colors.accent.primary,
                        );
                        painter.draw_text(
                            pr.x + 24,
                            y,
                            &text,
                            theme.resolved.colors.text.secondary,
                            FontFace::Sans,
                            font_px,
                            Some(pr.width.saturating_sub(36)),
                        );
                        y += line_h;
                    }
                    MarkdownBlock::CodeBlock { code, .. } => {
                        let h = ((code.lines().count().max(1) as i32) * line_h + 10) as u32;
                        painter.fill_rounded_rect(
                            Rect::new(pr.x + 14, y, pr.width.saturating_sub(28), h),
                            8.0,
                            theme.control_hover,
                            Some(theme.divider),
                        );
                        for (i, cl) in code.lines().enumerate() {
                            painter.draw_text(
                                pr.x + 22,
                                y + 5 + i as i32 * line_h,
                                cl,
                                theme.resolved.colors.text.primary,
                                FontFace::Mono,
                                font_px - 1.0,
                                Some(pr.width.saturating_sub(42)),
                            );
                        }
                        y += h as i32 + 8;
                    }
                    MarkdownBlock::Rule => {
                        painter.fill_rect(
                            Rect::new(pr.x + 14, y + 6, pr.width.saturating_sub(28), 1),
                            theme.divider,
                        );
                        y += 14;
                    }
                    MarkdownBlock::Paragraph(text) => {
                        painter.draw_text(
                            pr.x + 14,
                            y,
                            &text,
                            theme.resolved.colors.text.primary,
                            FontFace::Sans,
                            font_px,
                            Some(pr.width.saturating_sub(28)),
                        );
                        y += line_h + 4;
                    }
                }
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let mut st = self.shared.borrow_mut();
        match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Secondary,
                ..
            } => {
                ctx.request_focus = Some(ctx.node);
                st.context_menu_pos = Some(*pos);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                click_count,
                modifiers,
                ..
            } => {
                ctx.request_focus = Some(ctx.node);
                st.context_menu_pos = None;
                let (font_px, show_nums) = (st.font_px, st.show_line_numbers);
                let byte_pos = st
                    .current_mut()
                    .point_to_byte(*pos, ctx.bounds, font_px, show_nums);
                if *click_count >= 2 {
                    st.current_mut().select_word_at(byte_pos);
                    st.dragging_selection = false;
                } else {
                    let tab = st.current_mut();
                    tab.apply_selection_extend(modifiers.shift);
                    tab.cursor_byte = byte_pos;
                    st.dragging_selection = true;
                    ctx.capture_pointer = true;
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerMove { pos, .. } if st.dragging_selection => {
                let (font_px, show_nums) = (st.font_px, st.show_line_numbers);
                let byte_pos = st
                    .current_mut()
                    .point_to_byte(*pos, ctx.bounds, font_px, show_nums);
                let tab = st.current_mut();
                if tab.anchor_byte.is_none() {
                    tab.anchor_byte = Some(tab.cursor_byte);
                }
                tab.cursor_byte = byte_pos;
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. } => {
                if st.dragging_selection {
                    st.dragging_selection = false;
                    ctx.release_pointer = true;
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::TouchDown { pos, .. } => {
                ctx.request_focus = Some(ctx.node);
                st.context_menu_pos = None;
                let (font_px, show_nums) = (st.font_px, st.show_line_numbers);
                let byte_pos = st
                    .current_mut()
                    .point_to_byte(*pos, ctx.bounds, font_px, show_nums);
                let tab = st.current_mut();
                tab.anchor_byte = None;
                tab.cursor_byte = byte_pos;
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::Scroll { dy, .. } => {
                let tab = st.current_mut();
                let max_l = tab.buffer.line_count().saturating_sub(1);
                let next = (tab.scroll_line as isize + (*dy / 20.0).round() as isize)
                    .clamp(0, max_l as isize) as usize;
                tab.scroll_line = next;
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::Ime(ImeEvent::Commit(txt)) => {
                st.current_mut().insert_text(txt);
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: code,
                text,
                modifiers,
                ..
            } => {
                if modifiers.ctrl {
                    match *code {
                        keycode::KEY_C => {
                            ctx.clipboard_write = st.current().selected_text();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_X => {
                            if let Some((s, e)) = st.current().selection_range() {
                                ctx.clipboard_write = st.current().selected_text();
                                let tab = st.current_mut();
                                tab.buffer.delete(s, e);
                                tab.cursor_byte = s;
                                tab.anchor_byte = None;
                                ctx.request_repaint();
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_V => {
                            if let Some(p) = ctx.clipboard_read.clone() {
                                st.current_mut().insert_text(&p);
                                ctx.request_repaint();
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_A => {
                            let tab = st.current_mut();
                            tab.anchor_byte = Some(0);
                            tab.cursor_byte = tab.buffer.byte_len();
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::LEFT => {
                            st.current_mut().move_word_left(modifiers.shift);
                            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            return EventOutcome::StopPropagation;
                        }
                        keycode::RIGHT => {
                            st.current_mut().move_word_right(modifiers.shift);
                            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            return EventOutcome::StopPropagation;
                        }
                        _ => return EventOutcome::Ignored,
                    }
                }
                match *code {
                    keycode::ENTER => st.current_mut().insert_text("\n"),
                    keycode::BACKSPACE => st.current_mut().backspace(),
                    keycode::DELETE => st.current_mut().delete_forward(),
                    keycode::LEFT => st.current_mut().move_left(modifiers.shift),
                    keycode::RIGHT => st.current_mut().move_right(modifiers.shift),
                    keycode::UP => st.current_mut().move_vertical(-1, modifiers.shift),
                    keycode::DOWN => st.current_mut().move_vertical(1, modifiers.shift),
                    keycode::HOME => st.current_mut().move_line_home(modifiers.shift),
                    keycode::END => st.current_mut().move_line_end(modifiers.shift),
                    keycode::PAGE_UP => st.current_mut().move_vertical(-15, modifiers.shift),
                    keycode::PAGE_DOWN => st.current_mut().move_vertical(15, modifiers.shift),
                    _ => {
                        if let Some(t) = text {
                            st.current_mut().insert_text(t);
                        } else if !modifiers.ctrl && !modifiers.alt {
                            if let Some(ch) = keycode::evdev_to_char(*code, modifiers.shift) {
                                let mut buf = [0u8; 4];
                                st.current_mut().insert_text(ch.encode_utf8(&mut buf));
                            } else {
                                return EventOutcome::Ignored;
                            }
                        } else {
                            return EventOutcome::Ignored;
                        }
                    }
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(
        &self,
        id: NodeId,
        bounds: Rect,
        state: NodeInteraction,
    ) -> Option<dl_kit::a11y::A11yNode> {
        let mut n = dl_kit::a11y::A11yNode::new(
            id.raw(),
            dl_kit::a11y::A11yRole::TextArea,
            &self.shared.borrow().current().title,
            bounds,
        );
        n.focused = state.focused;
        Some(n)
    }
}

fn token_color(tok: SyntaxToken, theme: &dl_kit::KitTheme) -> ColorRgba {
    let c = theme.resolved.colors;
    match tok {
        SyntaxToken::Heading => c.accent.primary,
        SyntaxToken::Keyword => accent_swatch(AccentColor::Purple, theme.mode),
        SyntaxToken::StringLit => c.status.success,
        SyntaxToken::Number => accent_swatch(AccentColor::Orange, theme.mode),
        SyntaxToken::Comment => c.text.tertiary,
        SyntaxToken::Key => c.status.info,
        SyntaxToken::ErrorLevel => c.status.error,
        SyntaxToken::WarnLevel => c.status.warning,
        SyntaxToken::Punct => c.text.secondary,
        SyntaxToken::Plain => c.text.primary,
    }
}

struct EditNodes {
    tabs: NodeId,
    editor: NodeId,
    status: NodeId,
    find_bar: NodeId,
    confirm_dialog: NodeId,
    context_menu: NodeId,
}

pub struct DlEditApp {
    pub shared: Rc<RefCell<EditorSharedState>>,
    initial_path: Option<PathBuf>,
    window_id: Option<WindowId>,
    nodes: Option<EditNodes>,
    autosave_accum_ms: f32,
}

impl DlEditApp {
    pub fn new(initial_path: Option<PathBuf>) -> Self {
        Self {
            shared: Rc::new(RefCell::new(EditorSharedState::default())),
            initial_path,
            window_id: None,
            nodes: None,
            autosave_accum_ms: 0.0,
        }
    }

    fn sync_ui(&mut self, ctx: &mut AppContext) {
        let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) else {
            return;
        };
        let (labels, active, show_find, confirm_open, ctx_menu_open, status_text, win_title) = {
            let mut st = self.shared.borrow_mut();
            let labels: Vec<String> = st.tabs.iter().map(EditorTab::tab_label).collect();
            let active = st.active.min(st.tabs.len().saturating_sub(1));
            let show_find = st.show_find;
            let confirm_open = st.confirm_close_idx.is_some();
            let ctx_menu_open = st.context_menu_pos.is_some();
            let title = format!("{} — DL-Edit", st.current().tab_label());
            let status_text = st.status_line();
            (
                labels,
                active,
                show_find,
                confirm_open,
                ctx_menu_open,
                status_text,
                title,
            )
        };
        if let Some(win) = ctx.window_mut(wid) {
            win.set_title(win_title);
            let _ = win.tree.update::<TabBarComponent, _>(
                nodes.tabs,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tb| {
                    tb.tabs = labels;
                    tb.active = active;
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| {
                    l.text = status_text;
                },
            );
            win.tree.set_visible(nodes.find_bar, show_find);
            win.tree.set_visible(nodes.confirm_dialog, confirm_open);
            win.tree.set_visible(nodes.context_menu, ctx_menu_open);
            win.tree
                .mark_dirty(nodes.editor, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.mark_dirty();
        }
    }
}

impl Application for DlEditApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        if let Some(path) = self.initial_path.take() {
            let _ = self.shared.borrow_mut().open_path(path);
        } else {
            let _ = self.shared.borrow_mut().restore_recovery_drafts();
        }
        let specs = [
            (
                CMD_NEW,
                "New",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_N, "N")),
            ),
            (
                CMD_OPEN,
                "Open...",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_O, "O")),
            ),
            (
                CMD_SAVE,
                "Save",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_S, "S")),
            ),
            (CMD_SAVE_AS, "Save As...", "File", None),
            (
                CMD_CLOSE_TAB,
                "Close Tab",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_W, "W")),
            ),
            (
                CMD_UNDO,
                "Undo",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_Z, "Z")),
            ),
            (
                CMD_REDO,
                "Redo",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_Y, "Y")),
            ),
            (CMD_CUT, "Cut", "Edit", None),
            (CMD_COPY, "Copy", "Edit", None),
            (CMD_PASTE, "Paste", "Edit", None),
            (CMD_SELECT_ALL, "Select All", "Edit", None),
            (
                CMD_FIND,
                "Find",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_F, "F")),
            ),
            (CMD_FIND_NEXT, "Find Next", "Edit", None),
            (CMD_REPLACE_ALL, "Replace All", "Edit", None),
            (CMD_TOGGLE_WRAP, "Word Wrap", "View", None),
            (CMD_TOGGLE_NUMBERS, "Line Numbers", "View", None),
            (CMD_PREVIEW_MODE, "Cycle Preview", "View", None),
            (CMD_ZOOM_IN, "Zoom In", "View", None),
            (CMD_ZOOM_OUT, "Zoom Out", "View", None),
            (CMD_TOGGLE_LE, "Toggle LF/CRLF", "Format", None),
        ];
        for (id, title, cat, sc) in specs {
            let mut d = CommandDescriptor::new(id, title).category(cat);
            if let Some(s) = sc {
                d = d.shortcut(s);
            }
            ctx.commands.register_descriptor(d);
        }
        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("File")
                    .push(MenuNode::action(CMD_NEW))
                    .push(MenuNode::action(CMD_OPEN))
                    .push(MenuNode::action(CMD_SAVE))
                    .push(MenuNode::action(CMD_SAVE_AS))
                    .separator()
                    .push(MenuNode::action(CMD_CLOSE_TAB)),
            )
            .add_menu(
                MenuModel::new("Edit")
                    .push(MenuNode::action(CMD_UNDO))
                    .push(MenuNode::action(CMD_REDO))
                    .separator()
                    .push(MenuNode::action(CMD_CUT))
                    .push(MenuNode::action(CMD_COPY))
                    .push(MenuNode::action(CMD_PASTE))
                    .separator()
                    .push(MenuNode::action(CMD_FIND)),
            )
            .add_menu(
                MenuModel::new("View")
                    .push(MenuNode::action(CMD_TOGGLE_WRAP))
                    .push(MenuNode::action(CMD_TOGGLE_NUMBERS))
                    .push(MenuNode::action(CMD_PREVIEW_MODE))
                    .separator()
                    .push(MenuNode::action(CMD_ZOOM_IN))
                    .push(MenuNode::action(CMD_ZOOM_OUT)),
            )
            .add_menu(MenuModel::new("Format").push(MenuNode::action(CMD_TOGGLE_LE)))
            .add_menu(MenuModel::new("Help").push(MenuNode::action(std_commands::app_about())));

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.edit".into(),
            title: "DL-Edit".into(),
            initial_size: Size::new(920, 620),
            min_size: Size::new(380, 300),
            restore_key: Some("edit-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);
        let shared_for_tabs = Rc::clone(&self.shared);
        let shared_for_vp = Rc::clone(&self.shared);
        let shared_for_find = Rc::clone(&self.shared);
        let shared_for_rep = Rc::clone(&self.shared);
        let initial_tabs: Vec<String> = self
            .shared
            .borrow()
            .tabs
            .iter()
            .map(EditorTab::tab_label)
            .collect();
        let initial_status = self.shared.borrow_mut().status_line();

        if let Some(win) = ctx.window_mut(wid) {
            let mut tab_bar = TabBarComponent::new(initial_tabs, 0);
            tab_bar.on_select = Some(Box::new(move |idx| {
                let mut s = shared_for_tabs.borrow_mut();
                if idx < s.tabs.len() {
                    s.active = idx;
                }
            }));
            let toolbar = ToolbarComponent {
                actions: vec![
                    ToolbarAction {
                        command: CommandId::new(CMD_NEW),
                        label: "New".into(),
                        icon: IconName::Add,
                    },
                    ToolbarAction {
                        command: CommandId::new(CMD_OPEN),
                        label: "Open".into(),
                        icon: IconName::FolderOpen,
                    },
                    ToolbarAction {
                        command: CommandId::new(CMD_SAVE),
                        label: "Save".into(),
                        icon: IconName::Save,
                    },
                    ToolbarAction {
                        command: CommandId::new(CMD_UNDO),
                        label: "Undo".into(),
                        icon: IconName::Undo,
                    },
                    ToolbarAction {
                        command: CommandId::new(CMD_REDO),
                        label: "Redo".into(),
                        icon: IconName::Redo,
                    },
                    ToolbarAction {
                        command: CommandId::new(CMD_FIND),
                        label: "Find".into(),
                        icon: IconName::Search,
                    },
                    ToolbarAction {
                        command: CommandId::new(CMD_PREVIEW_MODE),
                        label: "Preview".into(),
                        icon: IconName::Preview,
                    },
                ],
            };
            let mut find_input = TextFieldComponent::search("Find...");
            find_input.on_change = Some(Box::new(move |q| {
                shared_for_find.borrow_mut().find_query = q.to_owned();
            }));
            let mut rep_input = TextFieldComponent::new("Replace...");
            rep_input.on_change = Some(Box::new(move |r| {
                shared_for_rep.borrow_mut().replace_query = r.to_owned();
            }));

            let root = mount_root(
                &mut win.tree,
                UiNode::new(OverlayContainerComponent)
                    .child(
                        UiNode::new(StackComponent::column(6).padding(InsetsPx::all(10)))
                            .child(UiNode::new(toolbar).key("toolbar"))
                            .child(UiNode::new(tab_bar).key("tabs"))
                            .child(
                                UiNode::new(StackComponent::row(8))
                                    .key("find_bar")
                                    .visible(false)
                                    .child(UiNode::new(find_input).key("find_input"))
                                    .child(UiNode::new(rep_input).key("replace_input"))
                                    .child(UiNode::new(
                                        ButtonComponent::new("Next").command(CMD_FIND_NEXT),
                                    ))
                                    .child(UiNode::new(
                                        ButtonComponent::new("Replace All")
                                            .command(CMD_REPLACE_ALL),
                                    )),
                            )
                            .child(
                                UiNode::new(EditorViewportComponent {
                                    shared: shared_for_vp,
                                })
                                .key("editor")
                                .style(LayoutStyle {
                                    height: LengthSpec::Grow(1.0),
                                    ..LayoutStyle::default()
                                }),
                            )
                            .child(UiNode::new(DividerComponent::horizontal()))
                            .child(
                                UiNode::new(LabelComponent::muted(initial_status)).key("status"),
                            ),
                    )
                    .child(
                        UiNode::new(DialogComponent::new(
                            DialogKind::Confirm,
                            "Unsaved Changes",
                            "Discard changes and close this tab?",
                        ))
                        .key("confirm_dialog")
                        .visible(false)
                        .child(UiNode::new(
                            ButtonComponent::new("Cancel").command(CMD_CONFIRM_CANCEL),
                        ))
                        .child(UiNode::new(
                            ButtonComponent::new("Discard")
                                .variant(dl_kit::controls::ButtonVariant::Destructive)
                                .command(CMD_CONFIRM_DISCARD),
                        )),
                    )
                    .child(
                        UiNode::new(PopoverComponent {
                            title: Some("Edit Actions".into()),
                        })
                        .key("context_menu")
                        .visible(false)
                        .child(UiNode::new(MenuViewComponent {
                            entries: vec![
                                ResolvedMenuEntry::Action {
                                    label: "Cut".into(),
                                    shortcut: Some("Ctrl+X".into()),
                                    icon: Some(IconName::Cut),
                                    enabled: true,
                                    checked: None,
                                    command: CommandId::new(CMD_CUT),
                                },
                                ResolvedMenuEntry::Action {
                                    label: "Copy".into(),
                                    shortcut: Some("Ctrl+C".into()),
                                    icon: Some(IconName::Copy),
                                    enabled: true,
                                    checked: None,
                                    command: CommandId::new(CMD_COPY),
                                },
                                ResolvedMenuEntry::Action {
                                    label: "Paste".into(),
                                    shortcut: Some("Ctrl+V".into()),
                                    icon: Some(IconName::Paste),
                                    enabled: true,
                                    checked: None,
                                    command: CommandId::new(CMD_PASTE),
                                },
                                ResolvedMenuEntry::Separator,
                                ResolvedMenuEntry::Action {
                                    label: "Select All".into(),
                                    shortcut: Some("Ctrl+A".into()),
                                    icon: None,
                                    enabled: true,
                                    checked: None,
                                    command: CommandId::new(CMD_SELECT_ALL),
                                },
                                ResolvedMenuEntry::Action {
                                    label: "Find".into(),
                                    shortcut: Some("Ctrl+F".into()),
                                    icon: Some(IconName::Search),
                                    enabled: true,
                                    checked: None,
                                    command: CommandId::new(CMD_FIND),
                                },
                            ],
                            hovered_index: None,
                        })),
                    ),
            )
            .expect("mount dl-edit tree");

            let _ = root;
            self.nodes = Some(EditNodes {
                tabs: win.tree.find_by_key("tabs").unwrap(),
                editor: win.tree.find_by_key("editor").unwrap(),
                status: win.tree.find_by_key("status").unwrap(),
                find_bar: win.tree.find_by_key("find_bar").unwrap(),
                confirm_dialog: win.tree.find_by_key("confirm_dialog").unwrap(),
                context_menu: win.tree.find_by_key("context_menu").unwrap(),
            });
            if let Some(ed) = win.tree.find_by_key("editor") {
                win.tree.set_focus(ed);
            }
        }
        self.sync_ui(ctx);
    }

    fn on_tick(&mut self, ctx: &mut AppContext, dt_ms: f32) -> bool {
        self.autosave_accum_ms += dt_ms;
        if self.autosave_accum_ms >= 30_000.0 {
            self.autosave_accum_ms = 0.0;
            let mut st = self.shared.borrow_mut();
            let saved = st.autosave_all();
            let conflict = st.current_mut().check_external_modification();
            if saved > 0 || conflict {
                st.status = if conflict {
                    "File changed externally".into()
                } else {
                    format!("Autosaved {saved} draft(s)")
                };
                drop(st);
                self.sync_ui(ctx);
                return true;
            }
        }
        false
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, command: &CommandId) -> bool {
        let mut handled = true;
        match command.as_str() {
            CMD_NEW => {
                let mut st = self.shared.borrow_mut();
                let id = st.next_id;
                st.next_id += 1;
                st.tabs.push(EditorTab::untitled(id));
                st.active = st.tabs.len() - 1;
                st.status = "Created new document".into();
            }
            CMD_OPEN => {
                match ctx.services.file_dialog.open(&FileDialogOptions {
                    title: "Open Document".into(),
                    ..Default::default()
                }) {
                    Ok(paths) => {
                        let mut st = self.shared.borrow_mut();
                        for p in paths {
                            if let Err(e) = st.open_path(PathBuf::from(p)) {
                                st.status = e;
                            }
                        }
                    }
                    Err(e) => self.shared.borrow_mut().status = format!("Open unavailable: {e}"),
                }
            }
            CMD_SAVE => {
                let cur_path = self.shared.borrow().current().path.clone();
                if let Some(p) = cur_path {
                    let mut st = self.shared.borrow_mut();
                    match st.current_mut().save_to(&p) {
                        Ok(()) => {
                            let key = format!("tab_{}", st.current().id);
                            clear_recovery_snapshot(&st.recovery_dir, &key);
                            st.status = "Saved".into();
                        }
                        Err(e) => st.status = e,
                    }
                } else {
                    match ctx.services.file_dialog.save(&FileDialogOptions {
                        title: "Save Document".into(),
                        default_name: Some(self.shared.borrow().current().title.clone()),
                        ..Default::default()
                    }) {
                        Ok(Some(p)) => {
                            let mut st = self.shared.borrow_mut();
                            match st.current_mut().save_to(Path::new(&p)) {
                                Ok(()) => st.status = "Saved".into(),
                                Err(e) => st.status = e,
                            }
                        }
                        Ok(None) | Err(ServiceError::Cancelled) => {}
                        Err(e) => {
                            self.shared.borrow_mut().status = format!("Save unavailable: {e}")
                        }
                    }
                }
            }
            CMD_SAVE_AS => {
                match ctx.services.file_dialog.save(&FileDialogOptions {
                    title: "Save As".into(),
                    default_name: Some(self.shared.borrow().current().title.clone()),
                    ..Default::default()
                }) {
                    Ok(Some(p)) => {
                        let mut st = self.shared.borrow_mut();
                        match st.current_mut().save_to(Path::new(&p)) {
                            Ok(()) => st.status = "Saved copy".into(),
                            Err(e) => st.status = e,
                        }
                    }
                    Ok(None) | Err(ServiceError::Cancelled) => {}
                    Err(e) => self.shared.borrow_mut().status = format!("Save As unavailable: {e}"),
                }
            }
            CMD_CLOSE_TAB => {
                let mut st = self.shared.borrow_mut();
                let idx = st.active;
                if st.tabs[idx].buffer.is_dirty() {
                    st.confirm_close_idx = Some(idx);
                } else if st.tabs.len() > 1 {
                    st.tabs.remove(idx);
                    st.active = st.active.min(st.tabs.len() - 1);
                }
            }
            CMD_CONFIRM_DISCARD => {
                let mut st = self.shared.borrow_mut();
                if let Some(idx) = st.confirm_close_idx.take() {
                    if idx < st.tabs.len() {
                        if st.tabs.len() > 1 {
                            st.tabs.remove(idx);
                            st.active = st.active.min(st.tabs.len() - 1);
                        } else {
                            let id = st.next_id;
                            st.next_id += 1;
                            st.tabs[0] = EditorTab::untitled(id);
                        }
                    }
                }
            }
            CMD_CONFIRM_CANCEL => {
                self.shared.borrow_mut().confirm_close_idx = None;
            }
            CMD_UNDO => {
                let mut st = self.shared.borrow_mut();
                let ok = st.current_mut().buffer.undo();
                st.status = if ok { "Undone" } else { "Nothing to undo" }.into();
            }
            CMD_REDO => {
                let mut st = self.shared.borrow_mut();
                let ok = st.current_mut().buffer.redo();
                st.status = if ok { "Redone" } else { "Nothing to redo" }.into();
            }
            CMD_CUT => {
                let mut st = self.shared.borrow_mut();
                if let Some((s, e)) = st.current().selection_range() {
                    if let Some(txt) = st.current().selected_text() {
                        let _ = ctx.services.clipboard.write_text(&txt);
                    }
                    let tab = st.current_mut();
                    tab.buffer.delete(s, e);
                    tab.cursor_byte = s;
                    tab.anchor_byte = None;
                    st.status = "Cut selection".into();
                } else {
                    st.status = "Nothing selected".into();
                }
            }
            CMD_COPY => {
                let mut st = self.shared.borrow_mut();
                if let Some(txt) = st.current().selected_text() {
                    match ctx.services.clipboard.write_text(&txt) {
                        Ok(()) => st.status = "Copied selection".into(),
                        Err(e) => st.status = format!("Copy failed: {e}"),
                    }
                } else {
                    st.status = "Nothing selected".into();
                }
            }
            CMD_PASTE => {
                let mut st = self.shared.borrow_mut();
                match ctx.services.clipboard.read_text() {
                    Ok(Some(txt)) => {
                        st.current_mut().insert_text(&txt);
                        st.status = "Pasted".into();
                    }
                    Ok(None) => st.status = "Clipboard empty".into(),
                    Err(e) => st.status = format!("Paste failed: {e}"),
                }
            }
            CMD_SELECT_ALL => {
                let mut st = self.shared.borrow_mut();
                let tab = st.current_mut();
                tab.anchor_byte = Some(0);
                tab.cursor_byte = tab.buffer.byte_len();
                st.status = "Selected all".into();
            }
            CMD_FIND => {
                let mut st = self.shared.borrow_mut();
                st.show_find = !st.show_find;
            }
            CMD_FIND_NEXT => {
                let mut st = self.shared.borrow_mut();
                let q = st.find_query.clone();
                let hits = st.current().buffer.find_all(&q, false);
                if let Some(&(s, e)) = hits.get(st.last_find_idx % hits.len().max(1)) {
                    st.last_find_idx = (st.last_find_idx + 1) % hits.len();
                    let tab = st.current_mut();
                    tab.anchor_byte = Some(s);
                    tab.cursor_byte = e;
                    let (ln, _) = tab.buffer.byte_to_line_col(s);
                    tab.scroll_line = ln;
                    st.status = format!("Match {}/{}", st.last_find_idx, hits.len());
                } else {
                    st.status = "No matches".into();
                }
            }
            CMD_REPLACE_ALL => {
                let mut st = self.shared.borrow_mut();
                let q = st.find_query.clone();
                let r = st.replace_query.clone();
                let n = st.current_mut().buffer.replace_all(&q, &r, false);
                st.status = format!("Replaced {n} match(es)");
            }
            CMD_TOGGLE_WRAP => {
                let mut st = self.shared.borrow_mut();
                st.word_wrap = !st.word_wrap;
            }
            CMD_TOGGLE_NUMBERS => {
                let mut st = self.shared.borrow_mut();
                st.show_line_numbers = !st.show_line_numbers;
            }
            CMD_PREVIEW_MODE => {
                let mut st = self.shared.borrow_mut();
                st.preview_mode = st.preview_mode.next();
                st.status = format!("View: {}", st.preview_mode.label());
            }
            CMD_ZOOM_IN => {
                let mut st = self.shared.borrow_mut();
                st.font_px = (st.font_px + 1.0).min(24.0);
            }
            CMD_ZOOM_OUT => {
                let mut st = self.shared.borrow_mut();
                st.font_px = (st.font_px - 1.0).max(9.0);
            }
            CMD_TOGGLE_LE => {
                let mut st = self.shared.borrow_mut();
                let next = if st.current().buffer.line_ending == LineEnding::Lf {
                    LineEnding::CrLf
                } else {
                    LineEnding::Lf
                };
                st.current_mut().buffer.line_ending = next;
                st.status = format!("Line ending: {}", next.label());
            }
            _ => handled = false,
        }
        if handled {
            self.shared.borrow_mut().context_menu_pos = None;
            self.sync_ui(ctx);
        }
        handled
    }
}

fn main() {
    let initial = env::args().nth(1).map(PathBuf::from);
    let runtime = AppRuntime::new(
        DlEditApp::new(initial),
        AppConfig {
            app_id: "org.dl.edit".into(),
            name: "DL-Edit".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        linux_service_registry(),
    );
    if let Err(err) = dl_kit::run_application(runtime, Some(Duration::from_secs(1))) {
        eprintln!("dl-edit: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dl_edit_opens_edits_saves_recovers_replaces_and_previews_markdown() {
        let dir = env::temp_dir().join(format!("dl_edit_app_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let md_path = dir.join("readme.md");
        fs::write(&md_path, "# Hello\r\nold word\r\n").unwrap();

        let mut h = TestHarness::new(DlEditApp::new(Some(md_path.clone())), Size::new(920, 620));
        let wid = h.runtime.ctx.active_window().unwrap();
        assert_eq!(
            h.runtime.app.shared.borrow().current().language,
            SyntaxLanguage::Markdown
        );
        assert_eq!(
            h.runtime.app.shared.borrow().current().buffer.line_ending,
            LineEnding::CrLf
        );

        // Edit + dirty check + unsaved-close confirmation modal.
        h.runtime.app.shared.borrow_mut().find_query = "old".into();
        h.runtime.app.shared.borrow_mut().replace_query = "new".into();
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &CommandId::new(CMD_REPLACE_ALL)
        ));
        assert!(h.runtime.app.shared.borrow().current().buffer.is_dirty());
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_CLOSE_TAB)));
        assert!(h.runtime.app.shared.borrow().confirm_close_idx.is_some());
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &CommandId::new(CMD_CONFIRM_CANCEL)
        ));
        assert!(h.runtime.app.shared.borrow().confirm_close_idx.is_none());

        // Autosave snapshot created on dirty buffer.
        assert_eq!(h.runtime.app.shared.borrow_mut().autosave_all(), 1);

        // Save atomically preserves CRLF and clears dirty flag.
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_SAVE)));
        assert!(!h.runtime.app.shared.borrow().current().buffer.is_dirty());
        assert_eq!(
            fs::read_to_string(&md_path).unwrap(),
            "# Hello\r\nnew word\r\n"
        );

        // Preview split renders cleanly without mutating source.
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &CommandId::new(CMD_PREVIEW_MODE)
        ));
        assert!(!h.render().is_empty());
        assert_eq!(
            h.runtime
                .app
                .shared
                .borrow()
                .current()
                .buffer
                .to_string_raw(),
            "# Hello\nnew word\n"
        );

        // Clipboard commands (Select All -> Copy -> Cut -> Paste) round-trip via service registry.
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_SELECT_ALL)));
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_COPY)));
        assert_eq!(
            h.runtime
                .ctx
                .services
                .clipboard
                .read_text()
                .unwrap()
                .as_deref(),
            Some("# Hello\nnew word\n")
        );
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_CUT)));
        assert_eq!(h.runtime.app.shared.borrow().current().buffer.byte_len(), 0);
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_PASTE)));
        assert_eq!(
            h.runtime
                .app
                .shared
                .borrow()
                .current()
                .buffer
                .to_string_raw(),
            "# Hello\nnew word\n"
        );

        // Word, home/end, vertical, and shift-selection navigation.
        {
            let mut st = h.runtime.app.shared.borrow_mut();
            let tab = st.current_mut();
            tab.cursor_byte = 0;
            tab.anchor_byte = None;
            tab.move_vertical(1, false);
            assert_eq!(tab.buffer.byte_to_line_col(tab.cursor_byte).0, 1);
            tab.move_line_home(false);
            tab.move_word_right(true);
            assert_eq!(tab.selected_text().as_deref(), Some("new"));
            tab.move_line_end(false);
            tab.select_word_at(9);
            assert_eq!(tab.selected_text().as_deref(), Some("new"));
            let pt_byte = tab.point_to_byte(
                dl_core::Point { x: 80, y: 12 },
                Rect::new(0, 0, 800, 500),
                13.0,
                true,
            );
            assert!(pt_byte <= tab.buffer.byte_len());
        }

        // Crash-recovery draft restoration + multilingual UTF-8 safety (Hindi, Arabic, CJK, emoji).
        let rec_dir = dir.join("recovery");
        write_recovery_snapshot(&rec_dir, "draft1", "recovered नमस्ते مرحبا 🚀".as_bytes()).unwrap();
        let mut fresh = EditorSharedState {
            recovery_dir: rec_dir,
            ..EditorSharedState::default()
        };
        assert_eq!(fresh.restore_recovery_drafts(), 1);
        assert_eq!(
            fresh.current().buffer.to_string_raw(),
            "recovered नमस्ते مرحبا 🚀"
        );

        // Context menu popup becomes visible when requested and hides on command execution.
        h.runtime.app.shared.borrow_mut().context_menu_pos =
            Some(dl_core::Point { x: 100, y: 120 });
        h.runtime.app.sync_ui(&mut h.runtime.ctx);
        assert!(!h.render().is_empty());
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_SELECT_ALL)));
        assert!(h.runtime.app.shared.borrow().context_menu_pos.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
