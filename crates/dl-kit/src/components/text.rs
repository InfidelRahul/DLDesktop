// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stateful text, rich-text, text-field, multiline editor, token input, and
//! autocomplete components backed by `TextBuffer` (selection, clipboard, IME, undo/redo).

use std::any::Any;

use dl_core::{ColorRgba, Point, Rect};
use dl_ui::{FontAtlas, FontFace};

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{IconName, IconVariant};
use crate::inputs::{filter_autocomplete, ValidationState};
use crate::runtime::event::{keycode, EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::text_input::TextBuffer;
use crate::runtime::tree::{
    Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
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
        Self {
            text: text.into(),
            font_size_px: 0.0,
            bold: false,
            mono: false,
            color: None,
            role: A11yRole::Label,
        }
    }

    pub fn heading(text: impl Into<String>, px: f32) -> Self {
        Self {
            text: text.into(),
            font_size_px: px,
            bold: true,
            mono: false,
            color: None,
            role: A11yRole::Heading,
        }
    }

    pub fn muted(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            font_size_px: 12.0,
            bold: false,
            mono: false,
            color: None,
            role: A11yRole::Label,
        }
    }

    fn font_face(&self) -> FontFace {
        if self.mono {
            FontFace::Mono
        } else if self.bold {
            FontFace::SansBold
        } else {
            FontFace::Sans
        }
    }

    fn effective_px(&self, env: &Environment) -> f32 {
        if self.font_size_px > 0.0 {
            self.font_size_px
        } else {
            env.text_base_px
        }
    }

    fn wrap_lines(&self, face: FontFace, px: f32, max_w: u32) -> Vec<String> {
        let atlas = FontAtlas::for_face(face);
        let limit = max_w.saturating_sub(2) as f32;
        let can_wrap = max_w >= 48 && self.role != A11yRole::Heading;
        let mut out = Vec::new();
        for para in self.text.split('\n') {
            if !can_wrap || para.is_empty() || atlas.measure_width(para, px) <= limit {
                out.push(para.to_owned());
                continue;
            }
            let mut cur = String::new();
            for word in para.split_whitespace() {
                if cur.is_empty() {
                    if atlas.measure_width(word, px) <= limit {
                        cur.push_str(word);
                    } else {
                        for ch in word.chars() {
                            let mut next = cur.clone();
                            next.push(ch);
                            if !cur.is_empty() && atlas.measure_width(&next, px) > limit {
                                out.push(cur);
                                cur = String::new();
                            }
                            cur.push(ch);
                        }
                    }
                    continue;
                }
                let mut candidate = cur.clone();
                candidate.push(' ');
                candidate.push_str(word);
                if atlas.measure_width(&candidate, px) <= limit {
                    cur = candidate;
                } else {
                    out.push(cur);
                    cur = String::new();
                    if atlas.measure_width(word, px) <= limit {
                        cur.push_str(word);
                    } else {
                        for ch in word.chars() {
                            let mut next = cur.clone();
                            next.push(ch);
                            if !cur.is_empty() && atlas.measure_width(&next, px) > limit {
                                out.push(cur);
                                cur = String::new();
                            }
                            cur.push(ch);
                        }
                    }
                }
            }
            if !cur.is_empty() {
                out.push(cur);
            }
        }
        if out.is_empty() {
            out.push(String::new());
        }
        out
    }
}

impl Component for LabelComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let px = self.effective_px(env);
        let face = self.font_face();
        let line_h = px * 1.4;
        let atlas = FontAtlas::for_face(face);
        let should_wrap = self.text.contains('\n')
            || (self.role != A11yRole::Heading
                && constraints.max_w >= 48
                && constraints.max_w < u32::MAX / 2
                && atlas.measure_width(&self.text, px).ceil() as u32 + 2 > constraints.max_w);
        if should_wrap {
            let lines = self.wrap_lines(face, px, constraints.max_w);
            let w = lines
                .iter()
                .map(|l| atlas.measure_width(l, px).ceil() as u32)
                .max()
                .unwrap_or(0)
                + 2;
            let h = (lines.len().max(1) as f32 * line_h).ceil() as u32;
            let sz = constraints.clamp(w, h);
            return MeasureResult::with_baseline(sz.width, sz.height, (px * 1.05).round() as u32);
        }
        let w = atlas.measure_width(&self.text, px).ceil() as u32 + 2;
        let h = line_h.ceil() as u32;
        let sz = constraints.clamp(w, h);
        MeasureResult::with_baseline(sz.width, sz.height, (px * 1.05).round() as u32)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let px = self.effective_px(env);
        let face = self.font_face();
        let fg = self
            .color
            .unwrap_or(painter.theme().resolved().colors.text.primary);
        let line_h = px * 1.4;
        let should_wrap = self.text.contains('\n')
            || (self.role != A11yRole::Heading
                && bounds.width >= 48
                && FontAtlas::for_face(face)
                    .measure_width(&self.text, px)
                    .ceil() as u32
                    + 2
                    > bounds.width);
        if should_wrap {
            let lines = self.wrap_lines(face, px, bounds.width);
            if lines.len() > 1 {
                for (i, line) in lines.iter().enumerate() {
                    let y = bounds.y + (i as f32 * line_h).round() as i32;
                    if y > bounds.bottom() {
                        break;
                    }
                    painter.draw_text(bounds.x, y, line, fg, face, px, Some(bounds.width));
                }
                return;
            }
            if let Some(only) = lines.first() {
                painter.draw_text_vcentered(bounds, only, fg, face, px);
                return;
            }
        }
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
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let mut total_w = 0u32;
        for sp in &self.spans {
            let face = if sp.mono {
                FontFace::Mono
            } else if sp.bold {
                FontFace::SansBold
            } else {
                FontFace::Sans
            };
            total_w += FontAtlas::for_face(face)
                .measure_width(&sp.text, env.text_base_px)
                .ceil() as u32;
        }
        let h = (env.text_base_px * 1.5).ceil() as u32;
        let sz = constraints.clamp(total_w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let mut x = bounds.x;
        let px = env.text_base_px;
        for sp in &self.spans {
            let face = if sp.mono {
                FontFace::Mono
            } else if sp.bold {
                FontFace::SansBold
            } else {
                FontFace::Sans
            };
            let w = FontAtlas::for_face(face).measure_width(&sp.text, px).ceil() as u32;
            let fg = sp
                .color
                .unwrap_or(painter.theme().resolved().colors.text.primary);
            painter.draw_text_vcentered(
                Rect::new(
                    x,
                    bounds.y,
                    w.min(bounds.right().saturating_sub(x) as u32),
                    bounds.height,
                ),
                &sp.text,
                fg,
                face,
                px,
            );
            x += w as i32;
            if x >= bounds.right() {
                break;
            }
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
    pub read_only: bool,
    pub is_search: bool,
    pub numeric_only: bool,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub max_chars: Option<usize>,
    pub validation: ValidationState,
    pub on_change: Option<Box<dyn FnMut(&str)>>,
    pub on_submit: Option<Box<dyn FnMut(&str)>>,
    pub interaction: crate::text_interaction::TextInteractionController,
    clear_hovered: bool,
    clear_pressed: bool,
}

impl TextFieldComponent {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            placeholder: placeholder.into(),
            buffer: TextBuffer::new("", false),
            masked: false,
            read_only: false,
            is_search: false,
            numeric_only: false,
            prefix: None,
            suffix: None,
            max_chars: None,
            validation: ValidationState::Valid,
            on_change: None,
            on_submit: None,
            interaction: crate::text_interaction::TextInteractionController::default(),
            clear_hovered: false,
            clear_pressed: false,
        }
    }

    fn clear_button_rect(&self, bounds: Rect) -> Option<Rect> {
        if !self.is_search || self.buffer.text().is_empty() {
            return None;
        }
        let box_h = if matches!(self.validation, ValidationState::Valid) {
            bounds.height
        } else {
            bounds.height.saturating_sub(18)
        };
        let sz = 22u32.min(box_h.saturating_sub(8)).max(16);
        Some(Rect::new(
            bounds.right() - sz as i32 - 8,
            bounds.y + (box_h as i32 - sz as i32) / 2,
            sz,
            sz,
        ))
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

    pub fn set_text(&mut self, text: &str) {
        self.buffer = TextBuffer::new(text, false);
    }

    fn char_and_byte_at_x(&self, target_x: i32, bounds: Rect) -> (usize, usize) {
        let shown = self.displayed();
        let pad_x = if self.is_search { 34 } else { 12 };
        let rel_x = (target_x - (bounds.x + pad_x)).max(0) as f32;
        let atlas = FontAtlas::for_face(FontFace::Sans);
        let mut best_char = 0usize;
        let mut best_byte = 0usize;
        let mut prefix = String::new();
        for (idx, (b_idx, ch)) in shown.char_indices().enumerate() {
            let w_before = atlas.measure_width(&prefix, 13.0);
            prefix.push(ch);
            let w_after = atlas.measure_width(&prefix, 13.0);
            if rel_x <= (w_before + w_after) * 0.5 {
                best_char = idx;
                best_byte = b_idx;
                return (best_char, best_byte);
            }
            best_char = idx + 1;
            best_byte = b_idx + ch.len_utf8();
        }
        (best_char, best_byte)
    }

    fn place_caret_at_x(&mut self, target_x: i32, bounds: Rect, select_word: bool) {
        let (best_char, best_byte) = self.char_and_byte_at_x(target_x, bounds);
        if select_word && !self.masked {
            let raw = self.buffer.text().to_owned();
            let (s_b, e_b) = self.interaction.selection.select_word(&raw, best_byte);
            let s_c = raw[..s_b].chars().count();
            let e_c = raw[..e_b].chars().count();
            self.buffer.set_cursor(s_c, false);
            self.buffer.set_cursor(e_c, true);
        } else {
            self.buffer.set_cursor(best_char, false);
            let byte_off = self
                .buffer
                .text()
                .char_indices()
                .nth(best_char)
                .map(|(b, _)| b)
                .unwrap_or(self.buffer.text().len());
            self.interaction.selection.place_caret(byte_off);
        }
        self.sync_handle_points(bounds);
    }

    fn sync_handle_points(&mut self, bounds: Rect) {
        let shown = self.displayed();
        let pad_x = if self.is_search { 34 } else { 12 };
        let base_x = bounds.x + pad_x;
        let atlas = FontAtlas::for_face(FontFace::Sans);
        if let Some((s, e)) = self.buffer.selection_range() {
            let pre_s: String = shown.chars().take(s).collect();
            let pre_e: String = shown.chars().take(e).collect();
            let sx = base_x + atlas.measure_width(&pre_s, 13.0).round() as i32;
            let ex = base_x + atlas.measure_width(&pre_e, 13.0).round() as i32;
            self.interaction.handle_start_pt = Some(Point {
                x: sx,
                y: bounds.y + 8,
            });
            self.interaction.handle_end_pt = Some(Point {
                x: ex,
                y: bounds.y + 8,
            });
        } else {
            let pre: String = shown.chars().take(self.buffer.cursor()).collect();
            let cx = base_x + atlas.measure_width(&pre, 13.0).round() as i32;
            self.interaction.handle_start_pt = None;
            self.interaction.handle_end_pt = Some(Point {
                x: cx,
                y: bounds.y + 8,
            });
        }
    }

    fn toolbar_ctx(
        &self,
        clipboard_has_text: bool,
    ) -> crate::text_interaction::SelectionToolbarContext {
        let sel = self.buffer.selection_range();
        let total = self.buffer.char_count();
        crate::text_interaction::SelectionToolbarContext {
            has_selection: sel.is_some(),
            all_selected: sel.is_some_and(|(s, e)| s == 0 && e == total && total > 0),
            read_only: self.read_only,
            masked: self.masked,
            clipboard_has_text,
            share_supported: false,
        }
    }

    fn expanded_viewport(bounds: Rect) -> Rect {
        Rect::new(
            bounds.x - 160,
            bounds.y - 72,
            bounds.width + 320,
            bounds.height + 144,
        )
    }

    /// Advances internal touch gesture clock so long-press triggers word selection
    /// and opens the contextual selection toolbar while a finger is held down.
    pub fn tick_touch(&mut self, dt_ms: f32, bounds: Rect, clipboard_has_text: bool) -> bool {
        let (lp, _) = self.interaction.tick(dt_ms);
        if let Some(pos) = lp {
            self.place_caret_at_x(pos.x, bounds, !self.masked);
            self.interaction.show_toolbar(
                bounds,
                Self::expanded_viewport(bounds),
                self.toolbar_ctx(clipboard_has_text),
            );
            return true;
        }
        false
    }

    fn apply_toolbar_action(
        &mut self,
        act: crate::text_interaction::SelectionToolbarAction,
        ctx: &mut EventContext<'_>,
    ) {
        use crate::text_interaction::SelectionToolbarAction as STA;
        match act {
            STA::SelectAll => {
                self.buffer.select_all();
                self.interaction.selection.select_all(self.buffer.text());
                self.sync_handle_points(ctx.bounds);
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                self.interaction.show_toolbar(
                    ctx.bounds,
                    Self::expanded_viewport(ctx.bounds),
                    self.toolbar_ctx(has_clip),
                );
            }
            STA::Copy => {
                if !self.masked {
                    ctx.clipboard_write = self.buffer.copy_selection();
                }
                self.interaction.dismiss_toolbar();
            }
            STA::Cut => {
                if !self.masked && !self.read_only {
                    ctx.clipboard_write = self.buffer.cut_selection();
                    if let Some(cb) = &mut self.on_change {
                        cb(self.buffer.text());
                    }
                    self.sync_handle_points(ctx.bounds);
                }
                self.interaction.dismiss_toolbar();
            }
            STA::Paste => {
                if !self.read_only {
                    if let Some(pasted) = ctx.clipboard_read.clone() {
                        self.accept_text(&pasted, ctx);
                        self.sync_handle_points(ctx.bounds);
                    }
                }
                self.interaction.dismiss_toolbar();
            }
            STA::Share => {
                self.interaction.dismiss_toolbar();
            }
        }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }

    pub fn displayed(&self) -> String {
        let raw = self.buffer.display_with_preedit();
        if self.masked {
            "•".repeat(raw.chars().count())
        } else {
            raw
        }
    }

    fn accept_text(&mut self, text: &str, ctx: &mut EventContext<'_>) {
        let filtered: String = if self.numeric_only {
            text.chars()
                .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect()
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
        if let Some(cb) = &mut self.on_change {
            cb(self.buffer.text());
        }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }
}

impl Component for TextFieldComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        use crate::gestures::TouchCapabilities as TC;
        TC::TAP
            .union(TC::DOUBLE_TAP)
            .union(TC::LONG_PRESS)
            .union(TC::TEXT_SELECTION)
            .union(TC::KEYBOARD)
            .union(TC::POINTER)
            .union(TC::A11Y_ACTION)
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let recipes = env.resolved_theme().recipes;
        let base_h = if self.is_search {
            recipes.search_field.height_px
        } else {
            recipes.input.height_px
        };
        let h = env.min_hit_target().max(base_h)
            + if matches!(self.validation, ValidationState::Valid) {
                0
            } else {
                18
            };
        let sz = constraints.clamp(constraints.max_w.clamp(120, 320), h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let has_msg = !matches!(self.validation, ValidationState::Valid);
        let box_h = if has_msg {
            bounds.height.saturating_sub(18)
        } else {
            bounds.height
        };
        let box_r = Rect::new(bounds.x, bounds.y, bounds.width, box_h);
        let border = match &self.validation {
            ValidationState::Error(_) => Some(theme.resolved().colors.status.error),
            ValidationState::Warning(_) => Some(theme.resolved().colors.status.warning),
            ValidationState::Valid if state.focused => Some(theme.resolved().colors.accent.primary),
            ValidationState::Valid => Some(theme.divider()),
        };
        let rad = if self.is_search {
            (box_h as f32 * 0.5).min(theme.recipes().search_field.radius_px)
        } else {
            theme.recipes().input.radius_px
        };
        painter.draw_material_role_interactive(
            box_r,
            rad,
            dl_design::MaterialRole::Card,
            dl_design::ElevationToken::NONE,
            if state.focused {
                26
            } else if state.hovered {
                16
            } else {
                0
            },
        );
        let is_dark = theme.mode() == dl_core::ThemeMode::Dark;
        painter.fill_rounded_rect(
            box_r,
            rad,
            if is_dark {
                dl_core::ColorRgba::rgba(10, 14, 24, 132)
            } else {
                dl_design::NeutralPalette::WHITE.with_alpha(186)
            },
            border,
        );
        if box_r.width > 18 {
            painter.fill_rect(
                Rect::new(
                    box_r.x + (rad as i32).min(box_r.width as i32 / 3),
                    box_r.y + 1,
                    box_r
                        .width
                        .saturating_sub(((rad as u32) * 2).min(box_r.width * 2 / 3)),
                    1,
                ),
                dl_core::ColorRgba::rgba(
                    0,
                    0,
                    0,
                    if theme.mode() == dl_core::ThemeMode::Dark {
                        44
                    } else {
                        18
                    },
                ),
            );
        }
        if state.focused {
            painter.draw_focus_ring(box_r, rad);
        }
        let pad_x = if self.is_search {
            theme.recipes().search_field.pad_x_px
        } else {
            theme.recipes().input.pad_x_px
        } as i32;
        let mut x = box_r.x + pad_x;
        if self.is_search {
            painter.draw_icon(
                Rect::new(x, box_r.y + (box_h as i32 - 14) / 2, 14, 14),
                IconName::Search,
                IconVariant::Outline,
                theme.resolved().colors.text.tertiary,
            );
            x += 20;
        }
        if let Some(p) = &self.prefix {
            let pw = FontAtlas::for_face(FontFace::Sans)
                .measure_width(p, env.text_base_px)
                .ceil() as i32
                + 6;
            painter.draw_text_vcentered(
                Rect::new(x, box_r.y, pw as u32, box_h),
                p,
                theme.resolved().colors.text.tertiary,
                FontFace::Sans,
                env.text_base_px,
            );
            x += pw;
        }
        let shown = self.displayed();
        let (txt, fg) = if shown.is_empty() {
            (
                self.placeholder.as_str(),
                theme.resolved().colors.text.tertiary,
            )
        } else {
            (shown.as_str(), theme.resolved().colors.text.primary)
        };
        let clear_rect = self.clear_button_rect(bounds);
        let reserve = if self.max_chars.is_some() || self.suffix.is_some() {
            54
        } else if clear_rect.is_some() {
            34
        } else {
            12
        };
        let avail_w = (box_r.right() - x - reserve).max(8) as u32;
        // Highlight selection background if focused and selected.
        if state.focused {
            if let Some((s, e)) = self.buffer.selection_range() {
                let atlas = FontAtlas::for_face(FontFace::Sans);
                let pre_chars: String = shown.chars().take(s).collect();
                let sel_chars: String = shown.chars().skip(s).take(e - s).collect();
                let sx = x + atlas.measure_width(&pre_chars, env.text_base_px).round() as i32;
                let sw = atlas.measure_width(&sel_chars, env.text_base_px).round() as u32;
                painter.fill_rect(
                    Rect::new(sx, box_r.y + 8, sw.min(avail_w), box_h.saturating_sub(16)),
                    theme.resolved().colors.accent.primary.with_alpha(80),
                );
            }
        }
        painter.draw_text_vcentered(
            Rect::new(x, box_r.y, avail_w, box_h),
            txt,
            fg,
            FontFace::Sans,
            env.text_base_px,
        );
        if state.focused {
            let before_cursor: String = shown.chars().take(self.buffer.cursor()).collect();
            let cx = x + FontAtlas::for_face(FontFace::Sans)
                .measure_width(&before_cursor, env.text_base_px)
                .round() as i32;
            painter.fill_rect(
                Rect::new(
                    cx.min(box_r.right() - 10),
                    box_r.y + 9,
                    2,
                    box_h.saturating_sub(18),
                ),
                theme.resolved().colors.accent.primary,
            );
        }
        if let Some(max) = self.max_chars {
            let c = format!("{}/{}", self.buffer.char_count(), max);
            painter.draw_text_vcentered(
                Rect::new(box_r.right() - 48, box_r.y, 42, box_h),
                &c,
                theme.resolved().colors.text.tertiary,
                FontFace::Mono,
                10.0,
            );
        } else if let Some(suf) = &self.suffix {
            painter.draw_text_vcentered(
                Rect::new(box_r.right() - 44, box_r.y, 38, box_h),
                suf,
                theme.resolved().colors.text.tertiary,
                FontFace::Sans,
                11.0,
            );
        } else if let Some(cr) = clear_rect {
            let bg = if self.clear_pressed {
                theme.resolved().colors.accent.soft
            } else if self.clear_hovered {
                theme.resolved().colors.border.strong
            } else {
                theme.resolved().colors.surface.elevated.with_alpha(180)
            };
            painter.fill_rounded_rect(cr, cr.height as f32 * 0.5, bg, None);
            let ic_sz = 10u32.min(cr.width.saturating_sub(6));
            painter.draw_icon(
                Rect::new(
                    cr.x + (cr.width as i32 - ic_sz as i32) / 2,
                    cr.y + (cr.height as i32 - ic_sz as i32) / 2,
                    ic_sz,
                    ic_sz,
                ),
                IconName::WindowClose,
                IconVariant::Outline,
                if self.clear_hovered || self.clear_pressed {
                    theme.resolved().colors.text.primary
                } else {
                    theme.resolved().colors.text.secondary
                },
            );
        }
        match &self.validation {
            ValidationState::Error(msg) => {
                let dot = Rect::new(box_r.x + 4, box_r.bottom() + 6, 7, 7);
                painter.fill_rounded_rect(
                    dot,
                    3.5,
                    theme.resolved().colors.status.error,
                    Some(theme.resolved().colors.border.strong),
                );
                painter.draw_text(
                    box_r.x + 15,
                    box_r.bottom() + 2,
                    msg,
                    theme.resolved().colors.text.primary,
                    FontFace::Sans,
                    11.0,
                    Some(bounds.width.saturating_sub(15)),
                );
            }
            ValidationState::Warning(msg) => {
                let dot = Rect::new(box_r.x + 4, box_r.bottom() + 6, 7, 7);
                painter.fill_rounded_rect(
                    dot,
                    3.5,
                    theme.resolved().colors.status.warning,
                    Some(theme.resolved().colors.border.strong),
                );
                painter.draw_text(
                    box_r.x + 15,
                    box_r.bottom() + 2,
                    msg,
                    theme.resolved().colors.text.primary,
                    FontFace::Sans,
                    11.0,
                    Some(bounds.width.saturating_sub(15)),
                );
            }
            ValidationState::Valid => {}
        }
        if state.focused {
            self.interaction
                .paint_handles(painter, box_h.saturating_sub(16) as i32);
            self.interaction.toolbar.paint(painter);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerMove { pos, .. } => {
                let over = self
                    .clear_button_rect(ctx.bounds)
                    .is_some_and(|r| r.contains(*pos));
                if over != self.clear_hovered {
                    self.clear_hovered = over;
                    ctx.request_repaint();
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerLeave => {
                if self.clear_hovered || self.clear_pressed {
                    self.clear_hovered = false;
                    self.clear_pressed = false;
                    ctx.request_repaint();
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                click_count,
                ..
            } => {
                ctx.request_focus = Some(ctx.node);
                if let Some(act) = self.interaction.toolbar.hit_test(*pos) {
                    self.apply_toolbar_action(act, ctx);
                    return EventOutcome::StopPropagation;
                }
                let _ = self.interaction.toolbar.on_outside_interaction(*pos);
                if self
                    .clear_button_rect(ctx.bounds)
                    .is_some_and(|r| r.contains(*pos))
                {
                    self.set_text("");
                    self.clear_hovered = false;
                    self.clear_pressed = false;
                    self.interaction.dismiss_toolbar();
                    if let Some(cb) = &mut self.on_change {
                        cb("");
                    }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                } else {
                    self.place_caret_at_x(pos.x, ctx.bounds, *click_count >= 2);
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                }
                EventOutcome::StopPropagation
            }
            UiEvent::TouchDown { slot, pos } => {
                ctx.request_focus = Some(ctx.node);
                if let Some(act) = self.interaction.touch_down(*slot, *pos, None) {
                    self.apply_toolbar_action(act, ctx);
                    return EventOutcome::StopPropagation;
                }
                if self
                    .clear_button_rect(ctx.bounds)
                    .is_some_and(|r| r.contains(*pos))
                {
                    self.set_text("");
                    self.clear_hovered = false;
                    self.clear_pressed = false;
                    self.interaction.toolbar.dismiss();
                    if let Some(cb) = &mut self.on_change {
                        cb("");
                    }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                } else if self.interaction.is_dragging_handle() {
                    ctx.capture_pointer = true;
                }
                EventOutcome::StopPropagation
            }
            UiEvent::TouchMotion { slot, pos } => {
                if let Some(handle) = self.interaction.selection.active_handle {
                    let (ch_idx, byte_off) = self.char_and_byte_at_x(pos.x, ctx.bounds);
                    self.interaction.selection.update_handle(byte_off);
                    if let Some((s, e)) = self.buffer.selection_range() {
                        match handle {
                            crate::gestures::SelectionHandleKind::Start => {
                                self.buffer.set_cursor(e, false);
                                self.buffer.set_cursor(ch_idx, true);
                            }
                            crate::gestures::SelectionHandleKind::End => {
                                self.buffer.set_cursor(s, false);
                                self.buffer.set_cursor(ch_idx, true);
                            }
                            crate::gestures::SelectionHandleKind::Insertion => {
                                self.buffer.set_cursor(ch_idx, false);
                            }
                        }
                    } else {
                        self.buffer.set_cursor(ch_idx, false);
                    }
                    self.sync_handle_points(ctx.bounds);
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                let _ = self.interaction.touch_motion(*slot, *pos, None);
                EventOutcome::Handled
            }
            UiEvent::TouchUp { slot, pos } => {
                use crate::text_interaction::TextTouchResult as TTR;
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                match self.interaction.touch_up(*slot, *pos, None) {
                    TTR::PlaceCaret { pos: tp } => {
                        self.place_caret_at_x(tp.x, ctx.bounds, false);
                    }
                    TTR::SelectWord { pos: wp } => {
                        self.place_caret_at_x(wp.x, ctx.bounds, !self.masked);
                        self.interaction.show_toolbar(
                            ctx.bounds,
                            Self::expanded_viewport(ctx.bounds),
                            self.toolbar_ctx(has_clip),
                        );
                    }
                    TTR::HandleReleased => {
                        ctx.release_pointer = true;
                        if self.buffer.selection_range().is_some() {
                            self.interaction.show_toolbar(
                                ctx.bounds,
                                Self::expanded_viewport(ctx.bounds),
                                self.toolbar_ctx(has_clip),
                            );
                        }
                    }
                    _ => {}
                }
                if self.clear_pressed {
                    self.clear_pressed = false;
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. } => {
                if self.clear_pressed {
                    self.clear_pressed = false;
                    ctx.request_repaint();
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerCancel | UiEvent::TouchCancel { .. } => {
                self.interaction.cancel();
                if self.clear_pressed {
                    self.clear_pressed = false;
                }
                ctx.release_pointer = true;
                ctx.request_repaint();
                EventOutcome::Cancelled
            }
            UiEvent::Ime(ime) => {
                if self.buffer.handle_ime(ime.clone()) {
                    if let Some(cb) = &mut self.on_change {
                        cb(self.buffer.text());
                    }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::KeyDown {
                keycode: code,
                text,
                modifiers,
                ..
            } => {
                if modifiers.ctrl {
                    match *code {
                        keycode::KEY_A => {
                            self.buffer.select_all();
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_C => {
                            if !self.masked {
                                ctx.clipboard_write = self.buffer.copy_selection();
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_X => {
                            if !self.masked && !self.read_only {
                                ctx.clipboard_write = self.buffer.cut_selection();
                                if let Some(cb) = &mut self.on_change {
                                    cb(self.buffer.text());
                                }
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_V => {
                            if !self.read_only {
                                if let Some(pasted) = ctx.clipboard_read.clone() {
                                    self.accept_text(&pasted, ctx);
                                }
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_Z => {
                            self.buffer.undo();
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_Y => {
                            self.buffer.redo();
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        _ => {}
                    }
                }
                match *code {
                    keycode::BACKSPACE => {
                        self.buffer.backspace();
                        if let Some(cb) = &mut self.on_change {
                            cb(self.buffer.text());
                        }
                        ctx.request_repaint();
                        EventOutcome::StopPropagation
                    }
                    keycode::DELETE => {
                        self.buffer.delete_forward();
                        if let Some(cb) = &mut self.on_change {
                            cb(self.buffer.text());
                        }
                        ctx.request_repaint();
                        EventOutcome::StopPropagation
                    }
                    keycode::LEFT => {
                        self.buffer.move_left(modifiers.shift);
                        ctx.request_repaint();
                        EventOutcome::StopPropagation
                    }
                    keycode::RIGHT => {
                        self.buffer.move_right(modifiers.shift);
                        ctx.request_repaint();
                        EventOutcome::StopPropagation
                    }
                    keycode::HOME => {
                        self.buffer.move_home(modifiers.shift);
                        ctx.request_repaint();
                        EventOutcome::StopPropagation
                    }
                    keycode::END => {
                        self.buffer.move_end(modifiers.shift);
                        ctx.request_repaint();
                        EventOutcome::StopPropagation
                    }
                    keycode::ENTER => {
                        if let Some(cb) = &mut self.on_submit {
                            cb(self.buffer.text());
                        }
                        EventOutcome::StopPropagation
                    }
                    keycode::ESC if self.is_search && !self.buffer.text().is_empty() => {
                        self.set_text("");
                        self.clear_hovered = false;
                        self.clear_pressed = false;
                        if let Some(cb) = &mut self.on_change {
                            cb("");
                        }
                        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        EventOutcome::StopPropagation
                    }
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
        n.value_text = Some(if self.masked {
            format!("{} characters", self.buffer.char_count())
        } else {
            self.buffer.text().to_owned()
        });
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
    pub read_only: bool,
    pub interaction: crate::text_interaction::TextInteractionController,
    scroll_accum_y: f32,
}

impl TextAreaComponent {
    pub fn new(initial: &str, code_mode: bool) -> Self {
        Self {
            buffer: TextBuffer::new(initial, true),
            show_line_numbers: code_mode,
            show_counters: true,
            read_only: false,
            interaction: crate::text_interaction::TextInteractionController::default(),
            scroll_accum_y: 0.0,
        }
    }

    fn face(&self) -> FontFace {
        if self.show_line_numbers {
            FontFace::Mono
        } else {
            FontFace::Sans
        }
    }

    fn text_origin(&self, bounds: Rect) -> (i32, i32) {
        let gutter_w = if self.show_line_numbers { 38 } else { 0 };
        (bounds.x + gutter_w + 10, bounds.y + 8)
    }

    fn char_and_byte_at_point(&self, pos: Point, bounds: Rect, px: f32) -> (usize, usize) {
        let line_h = 20i32;
        let (ox, oy) = self.text_origin(bounds);
        let rel_row = ((pos.y - oy) / line_h).max(0) as usize;
        let target_line = self.buffer.scroll_y_lines + rel_row;
        let text = self.buffer.text();
        let lines: Vec<&str> = text.split('\n').collect();
        let clamped_line = target_line.min(lines.len().saturating_sub(1));
        let mut char_start = 0usize;
        let mut byte_start = 0usize;
        for l in &lines[..clamped_line] {
            char_start += l.chars().count() + 1;
            byte_start += l.len() + 1;
        }
        let line = lines.get(clamped_line).copied().unwrap_or("");
        let rel_x = (pos.x - ox).max(0) as f32;
        let atlas = FontAtlas::for_face(self.face());
        let mut prefix = String::new();
        let mut best_c = 0usize;
        let mut best_b = 0usize;
        for (i, (b, ch)) in line.char_indices().enumerate() {
            let w0 = atlas.measure_width(&prefix, px);
            prefix.push(ch);
            let w1 = atlas.measure_width(&prefix, px);
            if rel_x <= (w0 + w1) * 0.5 {
                best_c = i;
                best_b = b;
                return (char_start + best_c, byte_start + best_b);
            }
            best_c = i + 1;
            best_b = b + ch.len_utf8();
        }
        (char_start + best_c, byte_start + best_b)
    }

    fn char_to_point(&self, char_idx: usize, bounds: Rect, px: f32) -> Option<Point> {
        let line_h = 20i32;
        let (ox, oy) = self.text_origin(bounds);
        let atlas = FontAtlas::for_face(self.face());
        let text = self.buffer.text();
        let mut seen = 0usize;
        for (line_i, line) in text.split('\n').enumerate() {
            let len = line.chars().count();
            if char_idx <= seen + len {
                let col = char_idx - seen;
                let pre: String = line.chars().take(col).collect();
                let x = ox + atlas.measure_width(&pre, px).round() as i32;
                let y = oy + (line_i as i32 - self.buffer.scroll_y_lines as i32) * line_h;
                return Some(Point { x, y });
            }
            seen += len + 1;
        }
        None
    }

    fn sync_handle_points(&mut self, bounds: Rect, px: f32) {
        if let Some((s, e)) = self.buffer.selection_range() {
            self.interaction.handle_start_pt = self.char_to_point(s, bounds, px);
            self.interaction.handle_end_pt = self.char_to_point(e, bounds, px);
        } else {
            self.interaction.handle_start_pt = None;
            self.interaction.handle_end_pt = self.char_to_point(self.buffer.cursor(), bounds, px);
        }
    }

    fn place_caret_or_word(&mut self, pos: Point, bounds: Rect, px: f32, select_word: bool) {
        let (ch_idx, byte_off) = self.char_and_byte_at_point(pos, bounds, px);
        if select_word {
            let raw = self.buffer.text().to_owned();
            let (s_b, e_b) = self.interaction.selection.select_word(&raw, byte_off);
            let s_c = raw[..s_b].chars().count();
            let e_c = raw[..e_b].chars().count();
            self.buffer.set_cursor(s_c, false);
            self.buffer.set_cursor(e_c, true);
        } else {
            self.buffer.set_cursor(ch_idx, false);
            self.interaction.selection.place_caret(byte_off);
        }
        self.sync_handle_points(bounds, px);
    }

    fn toolbar_ctx(
        &self,
        clipboard_has_text: bool,
    ) -> crate::text_interaction::SelectionToolbarContext {
        let sel = self.buffer.selection_range();
        let total = self.buffer.char_count();
        crate::text_interaction::SelectionToolbarContext {
            has_selection: sel.is_some(),
            all_selected: sel.is_some_and(|(s, e)| s == 0 && e == total && total > 0),
            read_only: self.read_only,
            masked: false,
            clipboard_has_text,
            share_supported: false,
        }
    }

    /// Advances internal gesture clock for live long-press word selection and scroll momentum.
    pub fn tick_touch(&mut self, dt_ms: f32, bounds: Rect, clipboard_has_text: bool) -> bool {
        let (lp, (_mdx, mdy)) = self.interaction.tick(dt_ms);
        let mut changed = false;
        if let Some(pos) = lp {
            self.place_caret_or_word(pos, bounds, 12.5, true);
            let anchor = Rect::new(pos.x.saturating_sub(24), pos.y.saturating_sub(10), 48, 20);
            self.interaction
                .show_toolbar(anchor, bounds, self.toolbar_ctx(clipboard_has_text));
            changed = true;
        }
        if mdy.abs() > 0.25 {
            self.scroll_accum_y += mdy;
            let lines = (self.scroll_accum_y / 20.0).trunc() as i32;
            if lines != 0 {
                self.scroll_accum_y -= lines as f32 * 20.0;
                let max_l = self.buffer.line_count().saturating_sub(1) as i32;
                let next = (self.buffer.scroll_y_lines as i32 + lines).clamp(0, max_l) as usize;
                if next != self.buffer.scroll_y_lines {
                    self.buffer.scroll_y_lines = next;
                    self.interaction.on_scroll();
                    self.sync_handle_points(bounds, 12.5);
                    changed = true;
                }
            }
        }
        changed
    }

    fn apply_toolbar_action(
        &mut self,
        act: crate::text_interaction::SelectionToolbarAction,
        ctx: &mut EventContext<'_>,
        px: f32,
        vis: usize,
    ) {
        use crate::text_interaction::SelectionToolbarAction as STA;
        match act {
            STA::SelectAll => {
                self.buffer.select_all();
                self.interaction.selection.select_all(self.buffer.text());
                self.sync_handle_points(ctx.bounds, px);
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                self.interaction.show_toolbar(
                    Rect::new(ctx.bounds.x + 24, ctx.bounds.y + 48, 48, 20),
                    ctx.bounds,
                    self.toolbar_ctx(has_clip),
                );
            }
            STA::Copy => {
                ctx.clipboard_write = self.buffer.copy_selection();
                self.interaction.dismiss_toolbar();
            }
            STA::Cut => {
                if !self.read_only {
                    ctx.clipboard_write = self.buffer.cut_selection();
                    self.sync_handle_points(ctx.bounds, px);
                }
                self.interaction.dismiss_toolbar();
            }
            STA::Paste => {
                if !self.read_only {
                    if let Some(p) = ctx.clipboard_read.clone() {
                        self.buffer.insert_text(&p, None);
                        self.buffer.ensure_cursor_visible(vis);
                        self.sync_handle_points(ctx.bounds, px);
                    }
                }
                self.interaction.dismiss_toolbar();
            }
            STA::Share => self.interaction.dismiss_toolbar(),
        }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }
}

impl Component for TextAreaComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        use crate::gestures::TouchCapabilities as TC;
        TC::TAP
            .union(TC::DOUBLE_TAP)
            .union(TC::LONG_PRESS)
            .union(TC::SCROLL)
            .union(TC::TEXT_SELECTION)
            .union(TC::KEYBOARD)
            .union(TC::POINTER)
            .union(TC::A11Y_ACTION)
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let sz = constraints.clamp(
            constraints.max_w.clamp(160, 480),
            constraints.max_h.clamp(96, 200),
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let in_r = theme.recipes().input;
        let border = if state.focused {
            Some(theme.resolved().colors.accent.primary)
        } else {
            Some(theme.divider())
        };
        painter.fill_rounded_rect(bounds, in_r.radius_px, theme.control_bg(), border);
        let gutter_w = if self.show_line_numbers { 38 } else { 0 };
        if self.show_line_numbers {
            painter.fill_rect(
                Rect::new(
                    bounds.x + gutter_w,
                    bounds.y + 4,
                    1,
                    bounds.height.saturating_sub(26),
                ),
                theme.divider(),
            );
        }
        let line_h = 20i32;
        let footer_h = if self.show_counters { 22i32 } else { 4i32 };
        let vis_lines = ((bounds.height as i32 - footer_h - 10) / line_h).max(1) as usize;
        let disp = self.buffer.display_with_preedit();
        let face = self.face();
        let text_px = (env.text_base_px - 0.5).max(11.0);
        let atlas = FontAtlas::for_face(face);
        let sel_chars = if state.focused {
            self.buffer.selection_range()
        } else {
            None
        };
        let mut char_cursor = 0usize;
        for (line_idx, line) in disp.split('\n').enumerate() {
            let line_len = line.chars().count();
            if line_idx >= self.buffer.scroll_y_lines
                && line_idx < self.buffer.scroll_y_lines + vis_lines
            {
                let vis_idx = line_idx - self.buffer.scroll_y_lines;
                let y = bounds.y + 8 + vis_idx as i32 * line_h;
                if self.show_line_numbers {
                    painter.draw_text(
                        bounds.x + 8,
                        y,
                        &format!("{:>3}", line_idx + 1),
                        theme.resolved().colors.text.tertiary,
                        FontFace::Mono,
                        11.0,
                        Some(26),
                    );
                }
                if let Some((ss, se)) = sel_chars {
                    let lo = ss.max(char_cursor).min(char_cursor + line_len);
                    let hi = se.max(char_cursor).min(char_cursor + line_len);
                    if lo < hi {
                        let pre: String = line.chars().take(lo - char_cursor).collect();
                        let sel_s: String =
                            line.chars().skip(lo - char_cursor).take(hi - lo).collect();
                        let sx = bounds.x
                            + gutter_w
                            + 10
                            + atlas.measure_width(&pre, text_px).round() as i32;
                        let sw = atlas.measure_width(&sel_s, text_px).round().max(4.0) as u32;
                        painter.fill_rect(
                            Rect::new(sx, y, sw, line_h as u32),
                            theme.resolved().colors.accent.primary.with_alpha(80),
                        );
                    }
                }
                painter.draw_text(
                    bounds.x + gutter_w + 10,
                    y,
                    line,
                    theme.resolved().colors.text.primary,
                    face,
                    text_px,
                    Some(bounds.width.saturating_sub((gutter_w + 18) as u32)),
                );
            }
            char_cursor += line_len + 1;
        }
        if state.focused {
            self.interaction.paint_handles(painter, line_h);
            self.interaction.toolbar.paint(painter);
        }
        if self.show_counters {
            let stats = format!(
                "{} words · {} chars · {} lines",
                self.buffer.word_count(),
                self.buffer.char_count(),
                self.buffer.line_count()
            );
            painter.draw_text(
                bounds.x + 12,
                bounds.bottom() - 18,
                &stats,
                theme.resolved().colors.text.tertiary,
                FontFace::Mono,
                10.0,
                Some(bounds.width.saturating_sub(24)),
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let vis = ((ctx.bounds.height as i32 - 32) / 20).max(1) as usize;
        let px = (ctx.env.text_base_px - 0.5).max(11.0);
        match event {
            UiEvent::PointerDown {
                pos, click_count, ..
            } => {
                ctx.request_focus = Some(ctx.node);
                if let Some(act) = self.interaction.toolbar.hit_test(*pos) {
                    self.apply_toolbar_action(act, ctx, px, vis);
                    return EventOutcome::StopPropagation;
                }
                let _ = self.interaction.toolbar.on_outside_interaction(*pos);
                self.place_caret_or_word(*pos, ctx.bounds, px, *click_count >= 2);
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::TouchDown { slot, pos } => {
                ctx.request_focus = Some(ctx.node);
                if let Some(act) = self.interaction.touch_down(*slot, *pos, None) {
                    self.apply_toolbar_action(act, ctx, px, vis);
                    return EventOutcome::StopPropagation;
                }
                if self.interaction.is_dragging_handle() {
                    ctx.capture_pointer = true;
                }
                EventOutcome::StopPropagation
            }
            UiEvent::TouchMotion { slot, pos } => {
                if let Some(handle) = self.interaction.selection.active_handle {
                    let auto_dy = crate::gestures::TextTouchSelection::edge_autoscroll(
                        pos.y,
                        ctx.bounds.y + 8,
                        ctx.bounds.bottom() - 22,
                        24,
                    );
                    if auto_dy != 0 {
                        let max_l = self.buffer.line_count().saturating_sub(1) as i32;
                        let step = if auto_dy > 0 { 1 } else { -1 };
                        self.buffer.scroll_y_lines =
                            (self.buffer.scroll_y_lines as i32 + step).clamp(0, max_l) as usize;
                    }
                    let (ch_idx, byte_off) = self.char_and_byte_at_point(*pos, ctx.bounds, px);
                    self.interaction.selection.update_handle(byte_off);
                    if let Some((s, e)) = self.buffer.selection_range() {
                        match handle {
                            crate::gestures::SelectionHandleKind::Start => {
                                self.buffer.set_cursor(e, false);
                                self.buffer.set_cursor(ch_idx, true);
                            }
                            crate::gestures::SelectionHandleKind::End => {
                                self.buffer.set_cursor(s, false);
                                self.buffer.set_cursor(ch_idx, true);
                            }
                            crate::gestures::SelectionHandleKind::Insertion => {
                                self.buffer.set_cursor(ch_idx, false);
                            }
                        }
                    } else {
                        self.buffer.set_cursor(ch_idx, false);
                    }
                    self.sync_handle_points(ctx.bounds, px);
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                let (_g, _dx, dy) = self.interaction.touch_motion(*slot, *pos, None);
                if self.interaction.is_scrolling() {
                    self.scroll_accum_y += dy as f32;
                    let lines = (self.scroll_accum_y / 20.0).trunc() as i32;
                    if lines != 0 {
                        self.scroll_accum_y -= lines as f32 * 20.0;
                        let max_l = self.buffer.line_count().saturating_sub(1) as i32;
                        let next =
                            (self.buffer.scroll_y_lines as i32 + lines).clamp(0, max_l) as usize;
                        if next != self.buffer.scroll_y_lines {
                            self.buffer.scroll_y_lines = next;
                            self.sync_handle_points(ctx.bounds, px);
                            ctx.request_repaint();
                        }
                    }
                }
                EventOutcome::Handled
            }
            UiEvent::TouchUp { slot, pos } => {
                use crate::text_interaction::TextTouchResult as TTR;
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                match self.interaction.touch_up(*slot, *pos, None) {
                    TTR::PlaceCaret { pos: tp } => {
                        self.place_caret_or_word(tp, ctx.bounds, px, false);
                    }
                    TTR::SelectWord { pos: wp } => {
                        self.place_caret_or_word(wp, ctx.bounds, px, true);
                        self.interaction.show_toolbar(
                            Rect::new(wp.x.saturating_sub(24), wp.y.saturating_sub(10), 48, 20),
                            ctx.bounds,
                            self.toolbar_ctx(has_clip),
                        );
                    }
                    TTR::HandleReleased => {
                        ctx.release_pointer = true;
                        if self.buffer.selection_range().is_some() {
                            self.interaction.show_toolbar(
                                Rect::new(
                                    pos.x.saturating_sub(24),
                                    pos.y.saturating_sub(10),
                                    48,
                                    20,
                                ),
                                ctx.bounds,
                                self.toolbar_ctx(has_clip),
                            );
                        }
                    }
                    _ => {}
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerCancel | UiEvent::TouchCancel { .. } => {
                self.interaction.cancel();
                ctx.release_pointer = true;
                ctx.request_repaint();
                EventOutcome::Cancelled
            }
            UiEvent::Scroll { dy, .. } => {
                let max_l = self.buffer.line_count().saturating_sub(1) as i32;
                let next = (self.buffer.scroll_y_lines as i32 + (*dy / 20.0).round() as i32)
                    .clamp(0, max_l);
                if next as usize == self.buffer.scroll_y_lines && *dy != 0.0 {
                    // Propagate to enclosing scroll container when at top/bottom boundary.
                    return EventOutcome::Ignored;
                }
                self.buffer.scroll_y_lines = next as usize;
                self.interaction.on_scroll();
                self.sync_handle_points(ctx.bounds, px);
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
            UiEvent::KeyDown {
                keycode: code,
                text,
                modifiers,
                ..
            } => {
                if modifiers.ctrl {
                    match *code {
                        keycode::KEY_Z => {
                            self.buffer.undo();
                            self.buffer.ensure_cursor_visible(vis);
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_Y => {
                            self.buffer.redo();
                            self.buffer.ensure_cursor_visible(vis);
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_A => {
                            self.buffer.select_all();
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_C => {
                            ctx.clipboard_write = self.buffer.copy_selection();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_X => {
                            if !self.read_only {
                                ctx.clipboard_write = self.buffer.cut_selection();
                                ctx.request_repaint();
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_V => {
                            if !self.read_only {
                                if let Some(p) = ctx.clipboard_read.clone() {
                                    self.buffer.insert_text(&p, None);
                                    self.buffer.ensure_cursor_visible(vis);
                                    ctx.request_repaint();
                                }
                            }
                            return EventOutcome::StopPropagation;
                        }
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
                                self.buffer
                                    .insert_text(ch.encode_utf8(&mut s), Some("typing"));
                            } else {
                                return EventOutcome::Ignored;
                            }
                        } else {
                            return EventOutcome::Ignored;
                        }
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
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        use crate::gestures::TouchCapabilities as TC;
        TC::KEYBOARD.union(TC::POINTER).union(TC::A11Y_ACTION)
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let in_r = env.resolved_theme().recipes.input;
        let sz = constraints.clamp(
            constraints.max_w.clamp(160, 360),
            env.min_hit_target().max(in_r.height_px),
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let in_r = theme.recipes().input;
        painter.fill_rounded_rect(
            bounds,
            in_r.radius_px,
            theme.control_bg(),
            Some(if state.focused {
                theme.resolved().colors.accent.primary
            } else {
                theme.divider()
            }),
        );
        let mut x = bounds.x + 8;
        for tok in &self.model.tokens {
            let tw = FontAtlas::for_face(FontFace::Sans)
                .measure_width(tok, 11.5)
                .ceil() as u32
                + 22;
            let pill = Rect::new(
                x,
                bounds.y + 8,
                tw.min(bounds.right().saturating_sub(x) as u32),
                bounds.height.saturating_sub(16),
            );
            painter.fill_rounded_rect(
                pill,
                12.0,
                theme.resolved().colors.accent.primary.with_alpha(52),
                Some(theme.resolved().colors.accent.primary),
            );
            painter.draw_text_vcentered(
                Rect::new(
                    pill.x + 8,
                    pill.y,
                    pill.width.saturating_sub(12),
                    pill.height,
                ),
                tok,
                theme.resolved().colors.text.primary,
                FontFace::Sans,
                11.5,
            );
            x += tw as i32 + 6;
            if x >= bounds.right() - 24 {
                break;
            }
        }
        if !self.draft.is_empty() && x < bounds.right() - 16 {
            painter.draw_text_vcentered(
                Rect::new(x, bounds.y, (bounds.right() - x - 8) as u32, bounds.height),
                &self.draft,
                theme.resolved().colors.text.primary,
                FontFace::Sans,
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::KeyDown {
            keycode: code,
            modifiers,
            ..
        } = event
        {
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
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        self.field.touch_capabilities()
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let sugs = self.suggestions().len() as u32;
        let sz = constraints.clamp(
            constraints.max_w.clamp(140, 320),
            env.min_hit_target().max(40) + sugs * 30,
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let input_h = env.min_hit_target().max(40).min(bounds.height);
        self.field.paint(
            painter,
            Rect::new(bounds.x, bounds.y, bounds.width, input_h),
            state,
            env,
        );
        let sugs = self.suggestions();
        if state.focused && !sugs.is_empty() && bounds.height > input_h + 6 {
            let pop = Rect::new(
                bounds.x,
                bounds.y + input_h as i32 + 2,
                bounds.width,
                bounds.height.saturating_sub(input_h + 2),
            );
            painter.fill_rounded_rect(
                pop,
                RadiusScale::DEFAULT.menu,
                painter.theme().control_bg(),
                Some(painter.theme().divider()),
            );
            for (i, s) in sugs.iter().enumerate() {
                painter.draw_text_vcentered(
                    Rect::new(
                        pop.x + 12,
                        pop.y + i as i32 * 30,
                        pop.width.saturating_sub(24),
                        30,
                    ),
                    s,
                    painter.theme().resolved().colors.text.primary,
                    FontFace::Sans,
                    env.text_base_px,
                );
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

/// Interactive combo-box pairing an editable text input with a toggleable dropdown list.
pub struct ComboBoxComponent {
    pub field: TextFieldComponent,
    pub options: Vec<String>,
    pub open: bool,
    pub selected_index: Option<usize>,
    pub on_select: Option<Box<dyn FnMut(usize, &str)>>,
}

impl ComboBoxComponent {
    pub fn new(placeholder: impl Into<String>, options: Vec<String>) -> Self {
        Self {
            field: TextFieldComponent::new(placeholder),
            options,
            open: false,
            selected_index: None,
            on_select: None,
        }
    }

    pub fn filtered_options(&self) -> Vec<(usize, String)> {
        let q = self.field.buffer.text().to_ascii_lowercase();
        self.options
            .iter()
            .enumerate()
            .filter(|(_, o)| q.is_empty() || o.to_ascii_lowercase().contains(&q))
            .take(6)
            .map(|(i, o)| (i, o.clone()))
            .collect()
    }
}

impl Component for ComboBoxComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        self.field.touch_capabilities()
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let ih = env.min_hit_target().max(40);
        let pop_h = if self.open {
            self.filtered_options().len() as u32 * 30 + 6
        } else {
            0
        };
        let sz = constraints.clamp(constraints.max_w.clamp(140, 280), ih + pop_h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let ih = env.min_hit_target().max(40);
        self.field.paint(
            painter,
            Rect::new(bounds.x, bounds.y, bounds.width.saturating_sub(30), ih),
            state,
            env,
        );
        let btn = Rect::new(bounds.right() - 28, bounds.y, 28, ih);
        painter.fill_rounded_rect(
            btn,
            RadiusScale::DEFAULT.control,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let ch = if self.open {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        painter.draw_icon(
            Rect::new(btn.x + 7, btn.y + (ih as i32 - 14) / 2, 14, 14),
            ch,
            IconVariant::Outline,
            theme.resolved().colors.text.secondary,
        );
        if self.open {
            let items = self.filtered_options();
            if !items.is_empty() && bounds.height > ih + 4 {
                let pop = Rect::new(
                    bounds.x,
                    bounds.y + ih as i32 + 2,
                    bounds.width,
                    bounds.height.saturating_sub(ih + 2),
                );
                painter.fill_rounded_rect(
                    pop,
                    RadiusScale::DEFAULT.menu,
                    theme.control_bg(),
                    Some(theme.divider()),
                );
                for (row_i, (orig_i, label)) in items.iter().enumerate() {
                    let row = Rect::new(
                        pop.x + 2,
                        pop.y + 2 + row_i as i32 * 30,
                        pop.width.saturating_sub(4),
                        28,
                    );
                    if self.selected_index == Some(*orig_i) {
                        painter.fill_rounded_rect(
                            row,
                            6.0,
                            theme.resolved().colors.accent.primary.with_alpha(52),
                            None,
                        );
                    }
                    painter.draw_text_vcentered(
                        Rect::new(row.x + 10, row.y, row.width.saturating_sub(20), row.height),
                        label,
                        theme.resolved().colors.text.primary,
                        FontFace::Sans,
                        env.text_base_px,
                    );
                }
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        let ih = ctx.env.min_hit_target().max(40) as i32;
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                ctx.request_focus = Some(ctx.node);
                if pos.y <= ctx.bounds.y + ih && pos.x >= ctx.bounds.right() - 30 {
                    self.open = !self.open;
                    ctx.dirty
                        .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                if self.open && pos.y > ctx.bounds.y + ih {
                    let row_i = ((pos.y - ctx.bounds.y - ih - 4).max(0) / 30) as usize;
                    if let Some((orig_i, val)) = self.filtered_options().get(row_i).cloned() {
                        self.selected_index = Some(orig_i);
                        self.field.buffer.set_text(&val);
                        self.open = false;
                        if let Some(cb) = &mut self.on_select {
                            cb(orig_i, &val);
                        }
                        ctx.dirty
                            .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        return EventOutcome::StopPropagation;
                    }
                }
            }
            UiEvent::KeyDown {
                keycode: keycode::DOWN,
                ..
            } if !self.open => {
                self.open = true;
                ctx.dirty
                    .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                return EventOutcome::StopPropagation;
            }
            UiEvent::KeyDown {
                keycode: keycode::ESC,
                ..
            } if self.open => {
                self.open = false;
                ctx.dirty
                    .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                return EventOutcome::StopPropagation;
            }
            _ => {}
        }
        self.field.handle_event(event, ctx)
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::TextInput,
            &self.field.placeholder,
            bounds,
        );
        n.focused = state.focused;
        n.value_text = Some(self.field.buffer.text().to_owned());
        n.description = Some(if self.open { "expanded" } else { "collapsed" }.into());
        Some(n)
    }
}

/// Interactive font family, weight, and size selector backed by bundled open-source faces.
pub struct FontPickerComponent {
    pub families: Vec<String>,
    pub selected_family: usize,
    pub size_px: u16,
    pub bold: bool,
    pub on_change: Option<Box<dyn FnMut(&str, u16, bool)>>,
}

impl FontPickerComponent {
    pub fn new(families: Vec<String>, size_px: u16, bold: bool) -> Self {
        let fams = if families.is_empty() {
            vec!["Inter".into(), "JetBrains Mono".into()]
        } else {
            families
        };
        Self {
            families: fams,
            selected_family: 0,
            size_px: size_px.clamp(8, 72),
            bold,
            on_change: None,
        }
    }

    pub fn current_family(&self) -> &str {
        self.families
            .get(self.selected_family)
            .map(String::as_str)
            .unwrap_or("Inter")
    }

    fn notify(&mut self) {
        let fam = self.current_family().to_owned();
        if let Some(cb) = &mut self.on_change {
            cb(&fam, self.size_px, self.bold);
        }
    }
}

impl Component for FontPickerComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        use crate::gestures::TouchCapabilities as TC;
        TC::TAP
            .union(TC::KEYBOARD)
            .union(TC::POINTER)
            .union(TC::A11Y_ACTION)
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let p_r = env.resolved_theme().recipes.picker;
        MeasureResult::new(
            constraints.max_w.clamp(200, 340),
            p_r.min_hit_target_px.max(76),
        )
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let card_r = theme.recipes().card;
        painter.fill_rounded_rect(
            bounds,
            card_r.radius_px,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let face = if self.bold {
            FontFace::SansBold
        } else if self.current_family().to_ascii_lowercase().contains("mono") {
            FontFace::Mono
        } else {
            FontFace::Sans
        };
        let summary = format!(
            "{}  ·  {}px  ·  {}",
            self.current_family(),
            self.size_px,
            if self.bold { "Bold" } else { "Regular" }
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 12,
                bounds.y + 4,
                bounds.width.saturating_sub(24),
                32,
            ),
            &summary,
            theme.resolved().colors.text.primary,
            face,
            env.text_base_px,
        );
        let btn_y = bounds.y + 40;
        let third = bounds.width.saturating_sub(28) / 3;
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 10, btn_y, third, 28),
            6.0,
            theme.control_hover(),
            Some(theme.divider()),
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 10, btn_y, third, 28),
            "Next Family",
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            11.5,
        );
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 14 + third as i32, btn_y, third, 28),
            6.0,
            theme.control_hover(),
            Some(theme.divider()),
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 14 + third as i32, btn_y, third, 28),
            "- / + Size",
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            11.5,
        );
        let b_bg = if self.bold {
            theme.resolved().colors.accent.primary
        } else {
            theme.control_hover()
        };
        let b_fg = if self.bold {
            dl_design::adaptive_ink(b_bg)
        } else {
            theme.resolved().colors.text.primary
        };
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 18 + (third * 2) as i32, btn_y, third, 28),
            6.0,
            b_bg,
            Some(theme.divider()),
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 18 + (third * 2) as i32, btn_y, third, 28),
            "Bold",
            b_fg,
            FontFace::SansBold,
            11.5,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let changed = match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                let rel = (pos.x - ctx.bounds.x).max(0) as u32;
                let w = ctx.bounds.width.max(1);
                if rel < w / 3 {
                    self.selected_family = (self.selected_family + 1) % self.families.len();
                } else if rel < (w * 2) / 3 {
                    self.size_px = if rel < w / 2 {
                        self.size_px.saturating_sub(1).max(8)
                    } else {
                        (self.size_px + 1).min(72)
                    };
                } else {
                    self.bold = !self.bold;
                }
                true
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            } => {
                self.size_px = (self.size_px + 1).min(72);
                true
            }
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            } => {
                self.size_px = self.size_px.saturating_sub(1).max(8);
                true
            }
            UiEvent::KeyDown {
                keycode: keycode::ENTER | keycode::SPACE,
                ..
            } => {
                self.bold = !self.bold;
                true
            }
            _ => return EventOutcome::Ignored,
        };
        if changed {
            self.notify();
            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Button, "Font Picker", bounds);
        n.focused = state.focused;
        n.value_text = Some(format!(
            "{} {}px bold={}",
            self.current_family(),
            self.size_px,
            self.bold
        ));
        Some(n)
    }
}
