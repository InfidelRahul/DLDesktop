// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stateful text, rich-text, text-field, multiline editor, token input, and
//! autocomplete components backed by `TextBuffer` (selection, clipboard, IME, undo/redo).

use std::any::Any;

use dl_core::{ColorRgba, Rect};
use dl_ui::{FontAtlas, FontFace};

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{IconName, IconVariant};
use crate::inputs::{filter_autocomplete, ValidationState};
use crate::runtime::event::{keycode, EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::text_input::TextBuffer;
use crate::runtime::tree::{Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction};
use crate::tokens::RadiusScale;

/// Single-line or heading text component with baseline measurement and RTL awareness.
pub struct LabelComponent {
    pub text: String,
    pub font_size_px: f32,
    pub bold: bool,
    pub mono: bool,
    pub color: Option<ColorRgba>,
    pub role: A11yRole,
}

impl LabelComponent {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), font_size_px: 0.0, bold: false, mono: false, color: None, role: A11yRole::Label }
    }

    pub fn heading(text: impl Into<String>, px: f32) -> Self {
        Self { text: text.into(), font_size_px: px, bold: true, mono: false, color: None, role: A11yRole::Heading }
    }

    pub fn muted(text: impl Into<String>) -> Self {
        Self { text: text.into(), font_size_px: 12.0, bold: false, mono: false, color: None, role: A11yRole::Label }
    }
}

impl Component for LabelComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], env: &Environment) -> MeasureResult {
        let px = if self.font_size_px > 0.0 { self.font_size_px } else { env.text_base_px };
        let face = if self.mono { FontFace::Mono } else if self.bold { FontFace::SansBold } else { FontFace::Sans };
        let w = FontAtlas::for_face(face).measure_width(&self.text, px).ceil() as u32 + 2;
        let h = (px * 1.4).ceil() as u32;
        let sz = constraints.clamp(w, h);
        MeasureResult::with_baseline(sz.width, sz.height, (px * 1.05).round() as u32)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, env: &Environment) {
        let px = if self.font_size_px > 0.0 { self.font_size_px } else { env.text_base_px };
        let face = if self.mono { FontFace::Mono } else if self.bold { FontFace::SansBold } else { FontFace::Sans };
        let fg = self.color.unwrap_or(painter.theme().tokens.text_primary);
        painter.draw_text_vcentered(bounds, &self.text, fg, face, px);
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), self.role, &self.text, bounds))
    }
}

#[derive(Clone, Debug)]
pub struct RichSpan {
    pub text: String,
    pub bold: bool,
    pub mono: bool,
    pub color: Option<ColorRgba>,
}

/// Multi-span rich text display component.
pub struct RichTextComponent {
    pub spans: Vec<RichSpan>,
}

impl Component for RichTextComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], env: &Environment) -> MeasureResult {
        let mut total_w = 0u32;
        for sp in &self.spans {
            let face = if sp.mono { FontFace::Mono } else if sp.bold { FontFace::SansBold } else { FontFace::Sans };
            total_w += FontAtlas::for_face(face).measure_width(&sp.text, env.text_base_px).ceil() as u32;
        }
        let h = (env.text_base_px * 1.5).ceil() as u32;
        let sz = constraints.clamp(total_w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, env: &Environment) {
        let mut x = bounds.x;
        let px = env.text_base_px;
        for sp in &self.spans {
            let face = if sp.mono { FontFace::Mono } else if sp.bold { FontFace::SansBold } else { FontFace::Sans };
            let w = FontAtlas::for_face(face).measure_width(&sp.text, px).ceil() as u32;
            let fg = sp.color.unwrap_or(painter.theme().tokens.text_primary);
            painter.draw_text_vcentered(Rect::new(x, bounds.y, w.min(bounds.right().saturating_sub(x) as u32), bounds.height), &sp.text, fg, face, px);
            x += w as i32;
            if x >= bounds.right() { break; }
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let joined: String = self.spans.iter().map(|s| s.text.as_str()).collect();
        Some(A11yNode::new(id.raw(), A11yRole::Label, joined, bounds))
    }
}

/// Interactive text input supporting password masking, search icon, numeric
/// filter, prefix/suffix, max chars counter, validation state, selection, IME,
/// clipboard copy/cut/paste, and undo/redo.
pub struct TextFieldComponent {
    pub placeholder: String,
    pub buffer: TextBuffer,
    pub masked: bool,
    pub is_search: bool,
    pub numeric_only: bool,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub max_chars: Option<usize>,
    pub validation: ValidationState,
    pub on_change: Option<Box<dyn FnMut(&str)>>,
    pub on_submit: Option<Box<dyn FnMut(&str)>>,
}

impl TextFieldComponent {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            placeholder: placeholder.into(),
            buffer: TextBuffer::new("", false),
            masked: false,
            is_search: false,
            numeric_only: false,
            prefix: None,
            suffix: None,
            max_chars: None,
            validation: ValidationState::Valid,
            on_change: None,
            on_submit: None,
        }
    }

    pub fn password(placeholder: impl Into<String>) -> Self {
        let mut s = Self::new(placeholder);
        s.masked = true;
        s
    }

    pub fn search(placeholder: impl Into<String>) -> Self {
        let mut s = Self::new(placeholder);
        s.is_search = true;
        s
    }

    pub fn displayed(&self) -> String {
        let raw = self.buffer.display_with_preedit();
        if self.masked { "•".repeat(raw.chars().count()) } else { raw }
    }

    fn accept_text(&mut self, text: &str, ctx: &mut EventContext<'_>) {
        let filtered: String = if self.numeric_only {
            text.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect()
        } else {
            text.to_owned()
        };
        if let Some(max) = self.max_chars {
            let room = max.saturating_sub(self.buffer.char_count());
            let capped: String = filtered.chars().take(room).collect();
            self.buffer.insert_text(&capped, Some("typing"));
        } else {
            self.buffer.insert_text(&filtered, Some("typing"));
        }
        if let Some(cb) = &mut self.on_change { cb(self.buffer.text()); }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }
}

impl Component for TextFieldComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::PointerAndKeyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], env: &Environment) -> MeasureResult {
        let h = env.min_hit_target().max(40) + if matches!(self.validation, ValidationState::Valid) { 0 } else { 18 };
        let sz = constraints.clamp(constraints.max_w.min(320).max(120), h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, state: NodeInteraction, env: &Environment) {
        let theme = *painter.theme();
        let has_msg = !matches!(self.validation, ValidationState::Valid);
        let box_h = if has_msg { bounds.height.saturating_sub(18) } else { bounds.height };
        let box_r = Rect::new(bounds.x, bounds.y, bounds.width, box_h);
        let border = match &self.validation {
            ValidationState::Error(_) => Some(ColorRgba::rgb(255, 69, 58)),
            ValidationState::Warning(_) => Some(ColorRgba::rgb(255, 195, 10)),
            ValidationState::Valid if state.focused => Some(theme.tokens.accent),
            ValidationState::Valid => Some(theme.divider),
        };
        painter.fill_rounded_rect(box_r, RadiusScale::DEFAULT.control, theme.control_bg, border);
        let mut x = box_r.x + 12;
        if self.is_search {
            painter.draw_icon(Rect::new(x, box_r.y + (box_h as i32 - 14) / 2, 14, 14), IconName::Search, IconVariant::Outline, theme.tokens.text_tertiary);
            x += 20;
        }
        if let Some(p) = &self.prefix {
            let pw = FontAtlas::for_face(FontFace::Sans).measure_width(p, env.text_base_px).ceil() as i32 + 6;
            painter.draw_text_vcentered(Rect::new(x, box_r.y, pw as u32, box_h), p, theme.tokens.text_tertiary, FontFace::Sans, env.text_base_px);
            x += pw;
        }
        let shown = self.displayed();
        let (txt, fg) = if shown.is_empty() { (self.placeholder.as_str(), theme.tokens.text_tertiary) } else { (shown.as_str(), theme.tokens.text_primary) };
        let reserve = if self.max_chars.is_some() || self.suffix.is_some() { 54 } else { 12 };
        let avail_w = (box_r.right() - x - reserve).max(8) as u32;
        // Highlight selection background if focused and selected.
        if state.focused {
            if let Some((s, e)) = self.buffer.selection_range() {
                let atlas = FontAtlas::for_face(FontFace::Sans);
                let pre_chars: String = shown.chars().take(s).collect();
                let sel_chars: String = shown.chars().skip(s).take(e - s).collect();
                let sx = x + atlas.measure_width(&pre_chars, env.text_base_px).round() as i32;
                let sw = atlas.measure_width(&sel_chars, env.text_base_px).round() as u32;
                painter.fill_rect(Rect::new(sx, box_r.y + 8, sw.min(avail_w), box_h.saturating_sub(16)), theme.tokens.accent.with_alpha(80));
            }
        }
        painter.draw_text_vcentered(Rect::new(x, box_r.y, avail_w, box_h), txt, fg, FontFace::Sans, env.text_base_px);
        if state.focused {
            let before_cursor: String = shown.chars().take(self.buffer.cursor()).collect();
            let cx = x + FontAtlas::for_face(FontFace::Sans).measure_width(&before_cursor, env.text_base_px).round() as i32;
            painter.fill_rect(Rect::new(cx.min(box_r.right() - 10), box_r.y + 9, 2, box_h.saturating_sub(18)), theme.tokens.accent);
        }
        if let Some(max) = self.max_chars {
            let c = format!("{}/{}", self.buffer.char_count(), max);
            painter.draw_text_vcentered(Rect::new(box_r.right() - 48, box_r.y, 42, box_h), &c, theme.tokens.text_tertiary, FontFace::Mono, 10.0);
        } else if let Some(suf) = &self.suffix {
            painter.draw_text_vcentered(Rect::new(box_r.right() - 44, box_r.y, 38, box_h), suf, theme.tokens.text_tertiary, FontFace::Sans, 11.0);
        }
        match &self.validation {
            ValidationState::Error(msg) => painter.draw_text(box_r.x + 4, box_r.bottom() + 2, msg, ColorRgba::rgb(255, 69, 58), FontFace::Sans, 11.0, Some(bounds.width)),
            ValidationState::Warning(msg) => painter.draw_text(box_r.x + 4, box_r.bottom() + 2, msg, ColorRgba::rgb(255, 195, 10), FontFace::Sans, 11.0, Some(bounds.width)),
            ValidationState::Valid => {}
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown { button: PointerButton::Primary, .. } | UiEvent::TouchDown { .. } => {
                ctx.request_focus = Some(ctx.node);
                EventOutcome::StopPropagation
            }
            UiEvent::Ime(ime) => {
                if self.buffer.handle_ime(ime.clone()) {
                    if let Some(cb) = &mut self.on_change { cb(self.buffer.text()); }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::KeyDown { keycode: code, text, modifiers, .. } => {
                if modifiers.ctrl {
                    match *code {
                        keycode::KEY_A => { self.buffer.select_all(); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_C => { ctx.clipboard_write = self.buffer.copy_selection(); return EventOutcome::StopPropagation; }
                        keycode::KEY_X => { ctx.clipboard_write = self.buffer.cut_selection(); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_V => {
                            if let Some(pasted) = ctx.clipboard_read.clone() { self.accept_text(&pasted, ctx); }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_Z => { self.buffer.undo(); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_Y => { self.buffer.redo(); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        _ => {}
                    }
                }
                match *code {
                    keycode::BACKSPACE => { self.buffer.backspace(); if let Some(cb) = &mut self.on_change { cb(self.buffer.text()); } ctx.request_repaint(); EventOutcome::StopPropagation }
                    keycode::DELETE => { self.buffer.delete_forward(); if let Some(cb) = &mut self.on_change { cb(self.buffer.text()); } ctx.request_repaint(); EventOutcome::StopPropagation }
                    keycode::LEFT => { self.buffer.move_left(modifiers.shift); ctx.request_repaint(); EventOutcome::StopPropagation }
                    keycode::RIGHT => { self.buffer.move_right(modifiers.shift); ctx.request_repaint(); EventOutcome::StopPropagation }
                    keycode::HOME => { self.buffer.move_home(modifiers.shift); ctx.request_repaint(); EventOutcome::StopPropagation }
                    keycode::END => { self.buffer.move_end(modifiers.shift); ctx.request_repaint(); EventOutcome::StopPropagation }
                    keycode::ENTER => { if let Some(cb) = &mut self.on_submit { cb(self.buffer.text()); } EventOutcome::StopPropagation }
                    _ => {
                        if let Some(t) = text {
                            self.accept_text(t, ctx);
                            EventOutcome::StopPropagation
                        } else if !modifiers.ctrl && !modifiers.alt {
                            if let Some(ch) = keycode::evdev_to_char(*code, modifiers.shift) {
                                let mut s = [0u8; 4];
                                self.accept_text(ch.encode_utf8(&mut s), ctx);
                                EventOutcome::StopPropagation
                            } else {
                                EventOutcome::Ignored
                            }
                        } else {
                            EventOutcome::Ignored
                        }
                    }
                }
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::text_input(id.raw(), &self.placeholder, bounds, state.focused);
        n.value_text = Some(if self.masked { format!("{} characters", self.buffer.char_count()) } else { self.buffer.text().to_owned() });
        n.description = match &self.validation {
            ValidationState::Error(e) => Some(e.clone()),
            ValidationState::Warning(w) => Some(w.clone()),
            ValidationState::Valid => None,
        };
        n.disabled = !state.enabled;
        Some(n)
    }
}

/// Multiline text / code editor component with gutter, scrolling, word/char counters, and undo/redo.
pub struct TextAreaComponent {
    pub buffer: TextBuffer,
    pub show_line_numbers: bool,
    pub show_counters: bool,
}

impl TextAreaComponent {
    pub fn new(initial: &str, code_mode: bool) -> Self {
        Self { buffer: TextBuffer::new(initial, true), show_line_numbers: code_mode, show_counters: true }
    }
}

impl Component for TextAreaComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::PointerAndKeyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        let sz = constraints.clamp(constraints.max_w.min(480).max(160), constraints.max_h.min(200).max(96));
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, state: NodeInteraction, env: &Environment) {
        let theme = *painter.theme();
        let border = if state.focused { Some(theme.tokens.accent) } else { Some(theme.divider) };
        painter.fill_rounded_rect(bounds, 10.0, theme.control_bg, border);
        let gutter_w = if self.show_line_numbers { 38 } else { 0 };
        if self.show_line_numbers {
            painter.fill_rect(Rect::new(bounds.x + gutter_w, bounds.y + 4, 1, bounds.height.saturating_sub(26)), theme.divider);
        }
        let line_h = 20i32;
        let footer_h = if self.show_counters { 22i32 } else { 4i32 };
        let vis_lines = ((bounds.height as i32 - footer_h - 10) / line_h).max(1) as usize;
        let disp = self.buffer.display_with_preedit();
        let face = if self.show_line_numbers { FontFace::Mono } else { FontFace::Sans };
        for (idx, line) in disp.split('\n').skip(self.buffer.scroll_y_lines).take(vis_lines).enumerate() {
            let line_no = self.buffer.scroll_y_lines + idx + 1;
            let y = bounds.y + 8 + idx as i32 * line_h;
            if self.show_line_numbers {
                painter.draw_text(bounds.x + 8, y, &format!("{:>3}", line_no), theme.tokens.text_tertiary, FontFace::Mono, 11.0, Some(26));
            }
            painter.draw_text(bounds.x + gutter_w + 10, y, line, theme.tokens.text_primary, face, (env.text_base_px - 0.5).max(11.0), Some(bounds.width.saturating_sub((gutter_w + 18) as u32)));
        }
        if self.show_counters {
            let stats = format!("{} words · {} chars · {} lines", self.buffer.word_count(), self.buffer.char_count(), self.buffer.line_count());
            painter.draw_text(bounds.x + 12, bounds.bottom() - 18, &stats, theme.tokens.text_tertiary, FontFace::Mono, 10.0, Some(bounds.width.saturating_sub(24)));
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target { return EventOutcome::Ignored; }
        let vis = ((ctx.bounds.height as i32 - 32) / 20).max(1) as usize;
        match event {
            UiEvent::PointerDown { .. } | UiEvent::TouchDown { .. } => { ctx.request_focus = Some(ctx.node); EventOutcome::StopPropagation }
            UiEvent::Scroll { dy, .. } => {
                let next = (self.buffer.scroll_y_lines as i32 + (*dy / 20.0).round() as i32).clamp(0, self.buffer.line_count().saturating_sub(1) as i32);
                self.buffer.scroll_y_lines = next as usize;
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::Ime(ime) => {
                if self.buffer.handle_ime(ime.clone()) {
                    self.buffer.ensure_cursor_visible(vis);
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::KeyDown { keycode: code, text, modifiers, .. } => {
                if modifiers.ctrl {
                    match *code {
                        keycode::KEY_Z => { self.buffer.undo(); self.buffer.ensure_cursor_visible(vis); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_Y => { self.buffer.redo(); self.buffer.ensure_cursor_visible(vis); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_A => { self.buffer.select_all(); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_C => { ctx.clipboard_write = self.buffer.copy_selection(); return EventOutcome::StopPropagation; }
                        keycode::KEY_X => { ctx.clipboard_write = self.buffer.cut_selection(); ctx.request_repaint(); return EventOutcome::StopPropagation; }
                        keycode::KEY_V => { if let Some(p) = ctx.clipboard_read.clone() { self.buffer.insert_text(&p, None); self.buffer.ensure_cursor_visible(vis); ctx.request_repaint(); } return EventOutcome::StopPropagation; }
                        _ => {}
                    }
                }
                match *code {
                    keycode::ENTER => self.buffer.insert_text("\n", None),
                    keycode::BACKSPACE => self.buffer.backspace(),
                    keycode::DELETE => self.buffer.delete_forward(),
                    keycode::LEFT => self.buffer.move_left(modifiers.shift),
                    keycode::RIGHT => self.buffer.move_right(modifiers.shift),
                    keycode::UP => self.buffer.move_vertical(-1, modifiers.shift),
                    keycode::DOWN => self.buffer.move_vertical(1, modifiers.shift),
                    keycode::HOME => self.buffer.move_home(modifiers.shift),
                    keycode::END => self.buffer.move_end(modifiers.shift),
                    _ => {
                        if let Some(t) = text {
                            self.buffer.insert_text(t, Some("typing"));
                        } else if !modifiers.ctrl && !modifiers.alt {
                            if let Some(ch) = keycode::evdev_to_char(*code, modifiers.shift) {
                                let mut s = [0u8; 4];
                                self.buffer.insert_text(ch.encode_utf8(&mut s), Some("typing"));
                            } else { return EventOutcome::Ignored; }
                        } else { return EventOutcome::Ignored; }
                    }
                }
                self.buffer.ensure_cursor_visible(vis);
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TextArea, "Editor", bounds);
        n.value_text = Some(self.buffer.text().to_owned());
        n.focused = state.focused;
        Some(n)
    }
}

/// Interactive chip/token input storing deduplicated tags.
pub struct TokenInputComponent {
    pub model: crate::inputs::TokenInput,
    pub draft: String,
}

impl Component for TokenInputComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::PointerAndKeyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], env: &Environment) -> MeasureResult {
        let sz = constraints.clamp(constraints.max_w.min(360).max(160), env.min_hit_target().max(42));
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, state: NodeInteraction, env: &Environment) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(bounds, RadiusScale::DEFAULT.control, theme.control_bg, Some(if state.focused { theme.tokens.accent } else { theme.divider }));
        let mut x = bounds.x + 8;
        for tok in &self.model.tokens {
            let tw = FontAtlas::for_face(FontFace::Sans).measure_width(tok, 11.5).ceil() as u32 + 22;
            let pill = Rect::new(x, bounds.y + 8, tw.min(bounds.right().saturating_sub(x) as u32), bounds.height.saturating_sub(16));
            painter.fill_rounded_rect(pill, 12.0, theme.tokens.accent.with_alpha(52), Some(theme.tokens.accent));
            painter.draw_text_vcentered(Rect::new(pill.x + 8, pill.y, pill.width.saturating_sub(12), pill.height), tok, theme.tokens.text_primary, FontFace::Sans, 11.5);
            x += tw as i32 + 6;
            if x >= bounds.right() - 24 { break; }
        }
        if !self.draft.is_empty() && x < bounds.right() - 16 {
            painter.draw_text_vcentered(Rect::new(x, bounds.y, (bounds.right() - x - 8) as u32, bounds.height), &self.draft, theme.tokens.text_primary, FontFace::Sans, env.text_base_px);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target { return EventOutcome::Ignored; }
        if let UiEvent::KeyDown { keycode: code, modifiers, .. } = event {
            match *code {
                keycode::ENTER => {
                    if !self.draft.trim().is_empty() {
                        let tok = std::mem::take(&mut self.draft);
                        self.model.add(tok);
                        ctx.request_repaint();
                    }
                    return EventOutcome::StopPropagation;
                }
                keycode::BACKSPACE => {
                    if self.draft.is_empty() && !self.model.tokens.is_empty() {
                        self.model.remove_at(self.model.tokens.len() - 1);
                    } else {
                        self.draft.pop();
                    }
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                _ => {
                    if let Some(ch) = keycode::evdev_to_char(*code, modifiers.shift) {
                        self.draft.push(ch);
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::text_input(id.raw(), "Tags", bounds, state.focused);
        n.value_text = Some(self.model.tokens.join(", "));
        Some(n)
    }
}

/// Searchable autocomplete input pairing live text filtering with suggestion list.
pub struct AutocompleteComponent {
    pub field: TextFieldComponent,
    pub candidates: Vec<String>,
    pub selected: Option<String>,
}

impl AutocompleteComponent {
    pub fn suggestions(&self) -> Vec<String> {
        let refs: Vec<&str> = self.candidates.iter().map(String::as_str).collect();
        filter_autocomplete(&refs, self.field.buffer.text(), 5)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}

impl Component for AutocompleteComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::PointerAndKeyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], env: &Environment) -> MeasureResult {
        let sugs = self.suggestions().len() as u32;
        let sz = constraints.clamp(constraints.max_w.min(320).max(140), env.min_hit_target().max(40) + sugs * 30);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, state: NodeInteraction, env: &Environment) {
        let input_h = env.min_hit_target().max(40).min(bounds.height);
        self.field.paint(painter, Rect::new(bounds.x, bounds.y, bounds.width, input_h), state, env);
        let sugs = self.suggestions();
        if state.focused && !sugs.is_empty() && bounds.height > input_h + 6 {
            let pop = Rect::new(bounds.x, bounds.y + input_h as i32 + 2, bounds.width, bounds.height.saturating_sub(input_h + 2));
            painter.fill_rounded_rect(pop, RadiusScale::DEFAULT.menu, painter.theme().control_bg, Some(painter.theme().divider));
            for (i, s) in sugs.iter().enumerate() {
                painter.draw_text_vcentered(Rect::new(pop.x + 12, pop.y + i as i32 * 30, pop.width.saturating_sub(24), 30), s, painter.theme().tokens.text_primary, FontFace::Sans, env.text_base_px);
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        let input_h = ctx.env.min_hit_target().max(40) as i32;
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            if pos.y >= ctx.bounds.y + input_h {
                let idx = ((pos.y - ctx.bounds.y - input_h - 2).max(0) / 30) as usize;
                if let Some(choice) = self.suggestions().get(idx).cloned() {
                    self.field.buffer.set_text(&choice);
                    self.selected = Some(choice);
                    ctx.request_relayout();
                    return EventOutcome::StopPropagation;
                }
            }
        }
        let r = self.field.handle_event(event, ctx);
        if r.is_consumed() {
            ctx.request_relayout();
        }
        r
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        self.field.semantics(id, bounds, state)
    }
}
