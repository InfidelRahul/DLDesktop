// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable editor viewport component providing:
//! - per-span inline syntax highlighting across all 18 supported languages
//! - active-line band, multi-line selection overlay, search-match highlights
//! - horizontal scrolling (`scroll_x`), independent Markdown preview scroll
//! - cursor caret, IME preedit underline (preserved across unrelated updates)
//! - draggable touch selection handles with scroll vs tap disambiguation
//! - clickable/draggable scrollbar, draggable split divider (auto-stacked `<600px`)
//! - read-only mode enforcement (navigation/selection/copy/search still allowed)

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use dl_kit::sdk::editor::*;
use dl_kit::sdk::prelude::*;

use crate::prefs::EditorPrefs;
use crate::state::{
    editor_pane_rects, gutter_width_px, line_height_px, max_wrap_cols, scrollbar_thumb_rect,
    EditorSharedState, TouchHandle,
};

pub struct EditorViewportComponent {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl EditorViewportComponent {
    fn hit_selection_handle(st: &EditorSharedState, pos: Point) -> Option<TouchHandle> {
        use dl_kit::sdk::touch::SelectionHandleKind;
        let (sp, ep) = match (st.selection_handle_start, st.selection_handle_end) {
            (Some(s), Some(e)) => (s, e),
            (Some(s), None) => (s, s),
            (None, Some(e)) => (e, e),
            (None, None) => return None,
        };
        let mut sel = dl_kit::sdk::touch::TextTouchSelection::new();
        sel.anchor = 0;
        sel.cursor = if st.selection_handle_start.is_some() {
            1
        } else {
            0
        };
        match sel.hit_test_handle(pos, sp, ep) {
            Some(SelectionHandleKind::Start) => Some(TouchHandle::Start),
            Some(SelectionHandleKind::End) | Some(SelectionHandleKind::Insertion) => {
                Some(TouchHandle::End)
            }
            None => None,
        }
    }

    fn apply_toolbar_action(
        st: &mut EditorSharedState,
        act: dl_kit::sdk::touch::SelectionToolbarAction,
        ctx: &mut EventContext<'_>,
    ) {
        use dl_kit::sdk::touch::SelectionToolbarAction as STA;
        match act {
            STA::SelectAll => {
                let len = st.current().buffer.byte_len();
                let tab = st.current_mut();
                tab.anchor_byte = Some(0);
                tab.cursor_byte = len;
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                let vp = st.last_viewport_rect;
                let tctx = st.toolbar_context(has_clip);
                st.touch_interaction.show_toolbar(
                    Rect::new(vp.x + 24, vp.y + 48, 48, 24),
                    vp,
                    tctx,
                );
            }
            STA::Copy => {
                ctx.clipboard_write = st.current().selected_text();
                st.touch_interaction.dismiss_toolbar();
            }
            STA::Cut => {
                if !st.current().read_only {
                    ctx.clipboard_write = st.current().selected_text();
                    st.current_mut().insert_text("");
                    st.mark_doc_state_dirty();
                }
                st.touch_interaction.dismiss_toolbar();
            }
            STA::Paste => {
                if !st.current().read_only {
                    if let Some(p) = ctx.clipboard_read.clone() {
                        st.current_mut().insert_text(&p);
                        st.mark_doc_state_dirty();
                    }
                }
                st.touch_interaction.dismiss_toolbar();
            }
            STA::Share => st.touch_interaction.dismiss_toolbar(),
        }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }

    fn apply_scrollbar_drag(st: &mut EditorSharedState, py: i32) {
        let er = st.last_editor_rect;
        let line_h = line_height_px(st.prefs.font_px, st.prefs.line_spacing);
        let vis = ((er.height as i32 - 16) / line_h).max(1) as usize;
        let total = st.current_mut().buffer.line_count();
        if total <= vis {
            st.current_mut().scroll_line = 0;
            return;
        }
        let max_scroll = total.saturating_sub(vis);
        let track_top = er.y + 6;
        let track_h = er.height.saturating_sub(12).max(1) as f32;
        let frac = ((py - track_top) as f32 / track_h).clamp(0.0, 1.0);
        st.current_mut().scroll_line = (frac * max_scroll as f32).round() as usize;
        st.mark_doc_state_dirty();
    }

    fn apply_split_drag(st: &mut EditorSharedState, pos: Point, stacked: bool) {
        let vp = st.last_viewport_rect;
        if stacked {
            let h = vp.height.max(1) as f32;
            st.split_ratio = ((pos.y - vp.y) as f32 / h).clamp(0.25, 0.75);
        } else {
            let w = vp.width.max(1) as f32;
            st.split_ratio = ((pos.x - vp.x) as f32 / w).clamp(0.25, 0.75);
        }
        st.mark_doc_state_dirty();
    }

    fn paint_editor_pane(
        painter: &mut Painter<'_>,
        er: Rect,
        st: &mut EditorSharedState,
        state: NodeInteraction,
        theme: &KitTheme,
    ) {
        let c = theme.resolved().colors;
        let prefs = st.prefs.clone();
        let gutter_w = gutter_width_px(prefs.show_line_numbers);
        let line_h = line_height_px(prefs.font_px, prefs.line_spacing);
        let face = prefs.font_family.font_face();
        let font_px = prefs.font_px;

        let bg = if theme.mode() == ThemeMode::Light {
            c.surface.elevated
        } else {
            c.surface.canvas
        };
        painter.fill_rounded_rect(er, 10.0, bg, None);

        if prefs.show_line_numbers && gutter_w > 0 {
            let gutter_rect = Rect::new(er.x, er.y, gutter_w as u32, er.height);
            painter.fill_rounded_rect(gutter_rect, 10.0, c.surface.sidebar, None);
            painter.fill_rect(
                Rect::new(er.x + gutter_w - 8, er.y, 8, er.height),
                c.surface.sidebar,
            );
            painter.fill_rect(
                Rect::new(er.x + gutter_w, er.y + 4, 1, er.height.saturating_sub(8)),
                c.border.subtle,
            );
        }

        let vis_rows = ((er.height as i32 - 16) / line_h).max(1) as usize;
        let max_cols = max_wrap_cols(er.width, gutter_w, font_px, prefs.word_wrap);
        let scroll_x = if prefs.word_wrap {
            0
        } else {
            st.current().scroll_x.max(0)
        };
        let text_clip_x = er.x + gutter_w + 12;
        let text_x0 = text_clip_x - scroll_x;
        let text_max_w = er.width.saturating_sub((gutter_w + 30) as u32);
        let text_clip_r = Rect::new(text_clip_x, er.y, text_max_w, er.height);

        let find_q = if st.show_find {
            st.find_query.clone()
        } else {
            String::new()
        };
        let find_cs = st.find_case_sensitive;
        let find_ww = st.find_whole_word;

        let (cursor_byte, selection, scroll_line, total_lines, ime_preedit, read_only, search_hits) = {
            let tab = st.current_mut();
            let hits = if find_q.is_empty() {
                Vec::new()
            } else {
                tab.buffer.find_all_opts(&find_q, find_cs, find_ww)
            };
            (
                tab.cursor_byte,
                tab.selection_range(),
                tab.scroll_line,
                tab.buffer.line_count(),
                tab.ime_preedit.clone(),
                tab.read_only,
                hits,
            )
        };
        let (cursor_line, _) = st.current_mut().buffer.byte_to_line_col(cursor_byte);
        let vis_lines = st
            .current_mut()
            .visible_visual_lines(vis_rows, prefs.word_wrap, max_cols);

        let mut handle_start: Option<Point> = None;
        let mut handle_end: Option<Point> = None;
        let mut caret_pos: Option<(i32, i32)> = None;

        painter.push_clip(er);
        let mut y = er.y + 8;
        for vl in &vis_lines {
            if y + line_h > er.bottom() + 2 {
                break;
            }
            if vl.logical_line == cursor_line && selection.is_none() {
                painter.fill_rect(
                    Rect::new(
                        er.x + gutter_w + 1,
                        y,
                        er.width.saturating_sub((gutter_w + 12) as u32),
                        line_h as u32,
                    ),
                    c.interaction.hover,
                );
            }
            if prefs.show_line_numbers && vl.is_first_segment {
                let num_fg = if vl.logical_line == cursor_line {
                    c.text.primary
                } else {
                    c.text.tertiary
                };
                painter.draw_text(
                    er.x + 6,
                    y + ((line_h as f32 - font_px) * 0.25).round() as i32,
                    &format!("{:>4}", vl.logical_line + 1),
                    num_fg,
                    FontFace::Mono,
                    (font_px - 1.5).max(9.0),
                    Some((gutter_w - 10) as u32),
                );
            }

            let text_y = y + ((line_h as f32 - font_px) * 0.22).round() as i32;
            painter.push_clip(text_clip_r);

            for &(hs, he) in &search_hits {
                if he <= vl.start_byte || hs >= vl.end_byte {
                    continue;
                }
                let lo = clamp_utf8(&vl.text, hs.max(vl.start_byte) - vl.start_byte);
                let hi = clamp_utf8(&vl.text, he.min(vl.end_byte) - vl.start_byte);
                let x0 =
                    text_x0 + painter.measure_text(&vl.text[..lo], face, font_px).round() as i32;
                let x1 =
                    text_x0 + painter.measure_text(&vl.text[..hi], face, font_px).round() as i32;
                if x1 < text_clip_x || x0 > text_clip_r.right() {
                    continue;
                }
                let bg_m = if selection == Some((hs, he)) {
                    c.accent.primary.with_alpha(98)
                } else {
                    c.status.warning.with_alpha(72)
                };
                painter.fill_rounded_rect(
                    Rect::new(
                        x0,
                        y + 1,
                        (x1 - x0).max(4) as u32,
                        (line_h - 2).max(12) as u32,
                    ),
                    3.0,
                    bg_m,
                    None,
                );
            }

            if let Some((ss, se)) = selection {
                if ss < vl.end_byte && se > vl.start_byte {
                    let lo = clamp_utf8(&vl.text, ss.max(vl.start_byte) - vl.start_byte);
                    let hi = clamp_utf8(&vl.text, se.min(vl.end_byte) - vl.start_byte);
                    let x0 = text_x0
                        + painter.measure_text(&vl.text[..lo], face, font_px).round() as i32;
                    let mut x1 = text_x0
                        + painter.measure_text(&vl.text[..hi], face, font_px).round() as i32;
                    if se > vl.end_byte && x1 == x0 {
                        x1 = x0 + 6;
                    }
                    painter.fill_rounded_rect(
                        Rect::new(
                            x0,
                            y + 1,
                            (x1 - x0).max(4) as u32,
                            (line_h - 1).max(12) as u32,
                        ),
                        3.0,
                        c.interaction.selection,
                        None,
                    );
                    if ss >= vl.start_byte && ss <= vl.end_byte && x0 >= text_clip_x - 4 {
                        handle_start = Some(Point {
                            x: x0,
                            y: y + line_h,
                        });
                    }
                    if se >= vl.start_byte && se <= vl.end_byte && x1 >= text_clip_x - 4 {
                        handle_end = Some(Point {
                            x: x1,
                            y: y + line_h,
                        });
                    }
                }
            }

            let mut sx = text_x0;
            if prefs.syntax_highlighting {
                for sp in &vl.spans {
                    let s0 = clamp_utf8(&vl.text, sp.start);
                    let s1 = clamp_utf8(&vl.text, sp.end);
                    if s1 <= s0 {
                        continue;
                    }
                    let slice = &vl.text[s0..s1];
                    let adv = painter.measure_text(slice, face, font_px).round() as i32;
                    if sx + adv >= text_clip_x && sx < text_clip_r.right() {
                        let rem = (text_clip_r.right() - sx).max(0) as u32;
                        if rem > 0 {
                            painter.draw_text(
                                sx,
                                text_y,
                                slice,
                                token_color(sp.token, theme),
                                face,
                                font_px,
                                Some(rem),
                            );
                        }
                    }
                    sx += adv;
                }
            } else {
                painter.draw_text(
                    text_x0,
                    text_y,
                    &vl.text,
                    c.text.primary,
                    face,
                    font_px,
                    Some(text_max_w + scroll_x as u32),
                );
            }
            painter.restore();

            let is_caret_line = cursor_byte >= vl.start_byte && cursor_byte <= vl.end_byte;
            if is_caret_line && caret_pos.is_none() {
                let rel = clamp_utf8(&vl.text, cursor_byte - vl.start_byte);
                let cx =
                    text_x0 + painter.measure_text(&vl.text[..rel], face, font_px).round() as i32;
                if cx >= text_clip_x - 2 && cx <= text_clip_r.right() {
                    caret_pos = Some((cx, y));
                }
            }

            y += line_h;
        }

        if st.current().buffer.is_empty() && ime_preedit.is_none() {
            let msg = if read_only {
                "Empty read-only document"
            } else {
                "Start typing or drop a file to edit..."
            };
            painter.draw_text(
                text_clip_x,
                er.y + 8 + ((line_h as f32 - font_px) * 0.22).round() as i32,
                msg,
                c.text.tertiary,
                FontFace::Sans,
                font_px,
                Some(text_max_w),
            );
            caret_pos = Some((text_clip_x, er.y + 8));
        }

        if let (Some((preedit, _, _)), Some((cx, cy))) = (&ime_preedit, caret_pos) {
            if !preedit.is_empty() {
                let pw = painter.measure_text(preedit, face, font_px).ceil() as u32;
                painter.fill_rect(
                    Rect::new(cx, cy + 1, pw.max(6), (line_h - 2).max(12) as u32),
                    c.accent.soft,
                );
                painter.draw_text(
                    cx,
                    cy + ((line_h as f32 - font_px) * 0.22).round() as i32,
                    preedit,
                    c.text.primary,
                    face,
                    font_px,
                    Some(pw + 8),
                );
                painter.fill_rect(Rect::new(cx, cy + line_h - 2, pw.max(6), 2), c.accent.ink);
            }
        }

        if let Some((cx, cy)) = caret_pos {
            let caret_c = if read_only {
                c.text.tertiary
            } else if state.focused {
                c.accent.primary
            } else {
                c.text.tertiary
            };
            painter.fill_rounded_rect(
                Rect::new(cx, cy + 2, 2, (line_h - 4).max(12) as u32),
                1.0,
                caret_c,
                None,
            );
        }

        if let Some(p) = handle_start {
            painter.fill_rounded_rect(
                Rect::new(p.x - 4, p.y - 1, 9, 9),
                4.5,
                c.accent.primary,
                Some(c.accent.foreground),
            );
        }
        if let Some(p) = handle_end {
            painter.fill_rounded_rect(
                Rect::new(p.x - 4, p.y - 1, 9, 9),
                4.5,
                c.accent.primary,
                Some(c.accent.foreground),
            );
        }

        if let Some((track, thumb)) = scrollbar_thumb_rect(er, scroll_line, total_lines, vis_rows) {
            painter.fill_rounded_rect(track, 3.0, c.border.subtle.with_alpha(90), None);
            let thumb_c = if st.dragging_scrollbar {
                c.accent.primary
            } else {
                c.text.tertiary.with_alpha(150)
            };
            painter.fill_rounded_rect(thumb, 3.0, thumb_c, None);
        }

        painter.restore();
        st.last_editor_rect = er;
        st.selection_handle_start = handle_start;
        st.selection_handle_end = handle_end;
        st.touch_interaction.handle_start_pt = handle_start;
        st.touch_interaction.handle_end_pt = handle_end;
    }

    fn paint_preview_pane(
        painter: &mut Painter<'_>,
        pr: Rect,
        raw: &str,
        preview_scroll_y: i32,
        prefs: &EditorPrefs,
        theme: &KitTheme,
    ) {
        let c = theme.resolved().colors;
        let bg = if theme.mode() == ThemeMode::Light {
            c.surface.card
        } else {
            c.surface.sidebar
        };
        painter.fill_rounded_rect(pr, 10.0, bg, None);

        let line_h = line_height_px(prefs.font_px, prefs.line_spacing);
        let blocks = parse_markdown(raw);
        let content_x = pr.x + 16;
        let content_w = pr.width.saturating_sub(32);

        painter.push_clip(pr);
        let mut y = pr.y + 14 - preview_scroll_y.max(0);
        for block in blocks {
            if y >= pr.bottom() - 12 {
                break;
            }
            match block {
                MarkdownBlock::Heading { level, text } => {
                    let px = (22.0 - level as f32 * 1.8).max(prefs.font_px);
                    let fg = if level <= 2 {
                        c.accent.ink
                    } else {
                        c.text.primary
                    };
                    if y + (px * 1.45).round() as i32 > pr.y {
                        painter.draw_text(
                            content_x,
                            y,
                            &text,
                            fg,
                            FontFace::SansBold,
                            px,
                            Some(content_w),
                        );
                    }
                    y += (px * 1.45).round() as i32;
                    if level <= 2 {
                        if y > pr.y && y < pr.bottom() - 4 {
                            painter
                                .fill_rect(Rect::new(content_x, y, content_w, 1), c.border.subtle);
                        }
                        y += 6;
                    }
                }
                MarkdownBlock::ListItem(text) => {
                    if y + line_h > pr.y {
                        painter.draw_text(
                            content_x + 4,
                            y,
                            "•",
                            c.accent.primary,
                            FontFace::SansBold,
                            prefs.font_px,
                            Some(14),
                        );
                        draw_inline_spans(
                            painter,
                            content_x + 18,
                            y,
                            content_w.saturating_sub(18),
                            &text,
                            prefs.font_px,
                            theme,
                        );
                    }
                    y += line_h + 2;
                }
                MarkdownBlock::OrderedListItem { index, text } => {
                    if y + line_h > pr.y {
                        let marker = format!("{index}.");
                        painter.draw_text(
                            content_x,
                            y,
                            &marker,
                            c.accent.primary,
                            FontFace::SansBold,
                            prefs.font_px,
                            Some(24),
                        );
                        draw_inline_spans(
                            painter,
                            content_x + 24,
                            y,
                            content_w.saturating_sub(24),
                            &text,
                            prefs.font_px,
                            theme,
                        );
                    }
                    y += line_h + 2;
                }
                MarkdownBlock::TaskItem { checked, text } => {
                    if y + line_h > pr.y {
                        let box_r = Rect::new(content_x + 2, y + 3, 14, 14);
                        painter.fill_rounded_rect(
                            box_r,
                            4.0,
                            if checked {
                                c.accent.primary
                            } else {
                                c.surface.control
                            },
                            Some(if checked {
                                c.accent.primary
                            } else {
                                c.border.strong
                            }),
                        );
                        if checked {
                            painter.draw_icon(
                                Rect::new(box_r.x + 2, box_r.y + 2, 10, 10),
                                IconName::Check,
                                IconVariant::Outline,
                                c.accent.foreground,
                            );
                        }
                        draw_inline_spans(
                            painter,
                            content_x + 22,
                            y,
                            content_w.saturating_sub(22),
                            &text,
                            prefs.font_px,
                            theme,
                        );
                    }
                    y += line_h + 2;
                }
                MarkdownBlock::BlockQuote(text) => {
                    if y + line_h + 8 > pr.y {
                        painter.fill_rounded_rect(
                            Rect::new(content_x, y, content_w, (line_h + 8) as u32),
                            6.0,
                            c.accent.soft.with_alpha(30),
                            None,
                        );
                        painter.fill_rounded_rect(
                            Rect::new(content_x, y + 2, 3, (line_h + 4) as u32),
                            1.5,
                            c.accent.primary,
                            None,
                        );
                        draw_inline_spans(
                            painter,
                            content_x + 12,
                            y + 4,
                            content_w.saturating_sub(18),
                            &text,
                            prefs.font_px,
                            theme,
                        );
                    }
                    y += line_h + 12;
                }
                MarkdownBlock::CodeBlock { lang, code } => {
                    let code_lines: Vec<&str> = if code.is_empty() {
                        vec![""]
                    } else {
                        code.lines().collect()
                    };
                    let header_h = if lang.is_empty() { 0 } else { 18 };
                    let full_h = header_h + (code_lines.len() as i32) * line_h + 12;
                    if y + full_h > pr.y {
                        let top = y.max(pr.y + 4);
                        let box_h = (y + full_h - top).min((pr.bottom() - top - 6).max(0));
                        if box_h >= 22 {
                            painter.fill_rounded_rect(
                                Rect::new(content_x, top, content_w, box_h as u32),
                                8.0,
                                c.surface.control,
                                Some(c.border.subtle),
                            );
                            let mut cy = y + 6;
                            if !lang.is_empty() {
                                if cy >= pr.y + 4 && cy + 14 < pr.bottom() - 6 {
                                    painter.draw_text(
                                        content_x + 10,
                                        cy,
                                        &lang,
                                        c.text.tertiary,
                                        FontFace::Mono,
                                        (prefs.font_px - 2.0).max(9.0),
                                        Some(content_w.saturating_sub(20)),
                                    );
                                }
                                cy += header_h;
                            }
                            let code_lang = SyntaxLanguage::from_name_or_ext(&lang);
                            for cl in code_lines {
                                if cy + line_h > pr.bottom() - 6 {
                                    break;
                                }
                                if cy >= pr.y + 2 {
                                    let mut cx = content_x + 10;
                                    for sp in highlight_line(code_lang, cl) {
                                        let s0 = clamp_utf8(cl, sp.start);
                                        let s1 = clamp_utf8(cl, sp.end);
                                        if s1 <= s0 {
                                            continue;
                                        }
                                        let tok_s = &cl[s0..s1];
                                        let rem =
                                            (content_x + content_w as i32 - 10 - cx).max(0) as u32;
                                        if rem == 0 {
                                            break;
                                        }
                                        painter.draw_text(
                                            cx,
                                            cy,
                                            tok_s,
                                            token_color(sp.token, theme),
                                            FontFace::Mono,
                                            (prefs.font_px - 1.0).max(9.5),
                                            Some(rem),
                                        );
                                        cx += painter
                                            .measure_text(
                                                tok_s,
                                                FontFace::Mono,
                                                (prefs.font_px - 1.0).max(9.5),
                                            )
                                            .round()
                                            as i32;
                                    }
                                }
                                cy += line_h;
                            }
                        }
                    }
                    y += full_h + 10;
                }
                MarkdownBlock::Table { headers, rows } => {
                    let cols = headers.len().max(1);
                    let col_w = (content_w / cols as u32).max(40);
                    let row_h = (line_h + 6) as u32;
                    let total_h = row_h * (1 + rows.len() as u32);
                    if y + total_h as i32 > pr.y && y >= pr.y + 2 {
                        let table_r = Rect::new(
                            content_x,
                            y,
                            content_w,
                            total_h.min((pr.bottom() - y - 6).max(0) as u32),
                        );
                        painter.fill_rounded_rect(
                            table_r,
                            6.0,
                            c.surface.elevated,
                            Some(c.border.subtle),
                        );
                        if y + row_h as i32 <= pr.bottom() - 6 {
                            painter.fill_rounded_rect(
                                Rect::new(content_x, y, content_w, row_h),
                                6.0,
                                c.accent.soft,
                                None,
                            );
                            for (ci, htxt) in headers.iter().enumerate() {
                                let cx = content_x + (ci as u32 * col_w) as i32 + 8;
                                painter.draw_text(
                                    cx,
                                    y + 5,
                                    htxt,
                                    c.text.primary,
                                    FontFace::SansBold,
                                    (prefs.font_px - 0.5).max(10.0),
                                    Some(col_w.saturating_sub(14)),
                                );
                                if ci > 0 {
                                    painter.fill_rect(
                                        Rect::new(
                                            content_x + (ci as u32 * col_w) as i32,
                                            y,
                                            1,
                                            table_r.height,
                                        ),
                                        c.border.subtle,
                                    );
                                }
                            }
                        }
                        let mut ry = y + row_h as i32;
                        for row in rows {
                            if ry + row_h as i32 > pr.bottom() - 6 {
                                break;
                            }
                            painter
                                .fill_rect(Rect::new(content_x, ry, content_w, 1), c.border.subtle);
                            for (ci, cell) in row.iter().take(cols).enumerate() {
                                let cx = content_x + (ci as u32 * col_w) as i32 + 8;
                                draw_inline_spans(
                                    painter,
                                    cx,
                                    ry + 5,
                                    col_w.saturating_sub(14),
                                    cell,
                                    (prefs.font_px - 0.5).max(10.0),
                                    theme,
                                );
                            }
                            ry += row_h as i32;
                        }
                    }
                    y += total_h as i32 + 10;
                }
                MarkdownBlock::Rule => {
                    if y + 6 > pr.y && y + 6 < pr.bottom() - 4 {
                        painter
                            .fill_rect(Rect::new(content_x, y + 6, content_w, 1), c.border.strong);
                    }
                    y += 14;
                }
                MarkdownBlock::Paragraph(text) => {
                    if y + line_h > pr.y {
                        draw_inline_spans(
                            painter,
                            content_x,
                            y,
                            content_w,
                            &text,
                            prefs.font_px,
                            theme,
                        );
                    }
                    y += line_h + 6;
                }
            }
        }
        painter.restore();
    }
}

fn draw_inline_spans(
    painter: &mut Painter<'_>,
    start_x: i32,
    y: i32,
    max_w: u32,
    text: &str,
    px: f32,
    theme: &KitTheme,
) {
    let c = theme.resolved().colors;
    let mut x = start_x;
    let limit = start_x + max_w as i32;
    for span in parse_inline(text) {
        if x >= limit {
            break;
        }
        let rem = (limit - x).max(0) as u32;
        match span {
            InlineSpan::Text(s) => {
                painter.draw_text(x, y, &s, c.text.primary, FontFace::Sans, px, Some(rem));
                x += painter.measure_text(&s, FontFace::Sans, px).round() as i32;
            }
            InlineSpan::Bold(s) => {
                painter.draw_text(x, y, &s, c.text.primary, FontFace::SansBold, px, Some(rem));
                x += painter.measure_text(&s, FontFace::SansBold, px).round() as i32;
            }
            InlineSpan::Italic(s) => {
                painter.draw_text(x, y, &s, c.accent.ink, FontFace::Sans, px, Some(rem));
                x += painter.measure_text(&s, FontFace::Sans, px).round() as i32;
            }
            InlineSpan::Code(s) => {
                let w = painter
                    .measure_text(&s, FontFace::Mono, (px - 1.0).max(9.5))
                    .round() as u32;
                painter.fill_rounded_rect(
                    Rect::new(x, y, (w + 6).min(rem), (px * 1.35).round() as u32),
                    4.0,
                    c.surface.control,
                    Some(c.border.subtle),
                );
                painter.draw_text(
                    x + 3,
                    y + 1,
                    &s,
                    c.accent.ink,
                    FontFace::Mono,
                    (px - 1.0).max(9.5),
                    Some(rem.saturating_sub(6)),
                );
                x += w as i32 + 8;
            }
            InlineSpan::Link { label, .. } => {
                let w = painter.measure_text(&label, FontFace::Sans, px).round() as u32;
                painter.draw_text(
                    x,
                    y,
                    &label,
                    c.accent.primary,
                    FontFace::Sans,
                    px,
                    Some(rem),
                );
                painter.fill_rect(
                    Rect::new(x, y + (px * 1.12).round() as i32, w.min(rem), 1),
                    c.accent.primary,
                );
                x += w as i32;
            }
        }
    }
}

fn clamp_utf8(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

pub fn token_color(tok: SyntaxToken, theme: &KitTheme) -> ColorRgba {
    let c = theme.resolved().colors;
    let mode = theme.mode();
    match tok {
        SyntaxToken::Heading => c.accent.primary,
        SyntaxToken::Keyword => accent_swatch(AccentColor::Purple, mode),
        SyntaxToken::TypeName => accent_swatch(AccentColor::Teal, mode),
        SyntaxToken::StringLit => c.status.success,
        SyntaxToken::Number => accent_swatch(AccentColor::Orange, mode),
        SyntaxToken::Comment => c.text.tertiary,
        SyntaxToken::Key => c.status.info,
        SyntaxToken::ErrorLevel => c.status.error,
        SyntaxToken::WarnLevel => c.status.warning,
        SyntaxToken::Punct => c.text.secondary,
        SyntaxToken::Plain => c.text.primary,
    }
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
        MeasureResult::new(constraints.max_w, constraints.min_h.max(120))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let theme = *painter.theme();
        let c = theme.resolved().colors;
        let mut st = self.shared.borrow_mut();
        st.last_viewport_rect = bounds;
        let preview_mode = st.preview_mode;
        let split_ratio = st.split_ratio;

        let border = if state.focused {
            c.accent.primary
        } else {
            c.border.subtle
        };
        painter.fill_rounded_rect(bounds, 10.0, c.surface.canvas, Some(border));

        let inner = Rect::new(
            bounds.x + 1,
            bounds.y + 1,
            bounds.width.saturating_sub(2),
            bounds.height.saturating_sub(2),
        );
        let (editor_r, preview_r, divider_r, stacked) =
            editor_pane_rects(inner, preview_mode, split_ratio);

        if let Some(er) = editor_r {
            Self::paint_editor_pane(painter, er, &mut st, state, &theme);
        } else {
            st.selection_handle_start = None;
            st.selection_handle_end = None;
        }
        if let Some(dr) = divider_r {
            painter.fill_rect(dr, c.surface.sidebar);
            if stacked {
                painter.fill_rect(
                    Rect::new(dr.x, dr.y + dr.height as i32 / 2, dr.width, 1),
                    c.border.strong,
                );
                let grip_w = 40u32.min(dr.width.saturating_sub(24));
                painter.fill_rounded_rect(
                    Rect::new(
                        dr.x + (dr.width as i32 - grip_w as i32) / 2,
                        dr.y + 2,
                        grip_w,
                        dr.height.saturating_sub(4).max(2),
                    ),
                    2.0,
                    if st.dragging_split {
                        c.accent.primary
                    } else {
                        c.text.tertiary.with_alpha(120)
                    },
                    None,
                );
            } else {
                painter.fill_rect(
                    Rect::new(dr.x + dr.width as i32 / 2, dr.y, 1, dr.height),
                    c.border.strong,
                );
                let grip_h = 36u32.min(dr.height.saturating_sub(16));
                painter.fill_rounded_rect(
                    Rect::new(
                        dr.x + 2,
                        dr.y + (dr.height as i32 - grip_h as i32) / 2,
                        dr.width.saturating_sub(4).max(2),
                        grip_h,
                    ),
                    2.0,
                    if st.dragging_split {
                        c.accent.primary
                    } else {
                        c.text.tertiary.with_alpha(120)
                    },
                    None,
                );
            }
        }
        if let Some(pr) = preview_r {
            let raw = st.current().buffer.to_string_raw();
            let preview_y = st.current().preview_scroll_y;
            let prefs = st.prefs.clone();
            Self::paint_preview_pane(painter, pr, &raw, preview_y, &prefs, &theme);
        }
        if state.focused {
            st.touch_interaction.toolbar.paint(painter);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let mut st = self.shared.borrow_mut();
        st.last_viewport_rect = ctx.bounds;
        let inner = Rect::new(
            ctx.bounds.x + 1,
            ctx.bounds.y + 1,
            ctx.bounds.width.saturating_sub(2),
            ctx.bounds.height.saturating_sub(2),
        );
        let (editor_r, preview_r, divider_r, stacked) =
            editor_pane_rects(inner, st.preview_mode, st.split_ratio);

        match event {
            UiEvent::Drag(DragEvent::Drop { payload, .. }) => {
                if st.open_dropped_payload(payload) > 0 {
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Secondary,
                ..
            } => {
                ctx.request_focus = Some(ctx.node);
                st.context_menu = Some((crate::state::ContextMenuKind::Editor, *pos));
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
                st.context_menu = None;
                if let Some(dr) = divider_r {
                    if dr.contains(*pos) {
                        st.dragging_split = true;
                        ctx.capture_pointer = true;
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                }
                if let Some(handle) = Self::hit_selection_handle(&st, *pos) {
                    st.dragging_handle = Some(handle);
                    ctx.capture_pointer = true;
                    return EventOutcome::StopPropagation;
                }
                let Some(er) = editor_r else {
                    return EventOutcome::StopPropagation;
                };
                if !er.contains(*pos) {
                    return EventOutcome::Ignored;
                }
                let prefs = st.prefs.clone();
                let line_h = line_height_px(prefs.font_px, prefs.line_spacing);
                let vis = ((er.height as i32 - 16) / line_h).max(1) as usize;
                let total = st.current_mut().buffer.line_count();
                if let Some((track, _)) =
                    scrollbar_thumb_rect(er, st.current().scroll_line, total, vis)
                {
                    if pos.x >= track.x - 4 {
                        st.dragging_scrollbar = true;
                        Self::apply_scrollbar_drag(&mut st, pos.y);
                        ctx.capture_pointer = true;
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                }
                let byte_pos = st.current_mut().point_to_byte(*pos, er, &prefs);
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
                st.mark_doc_state_dirty();
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerMove { pos, .. } => {
                if st.dragging_split {
                    Self::apply_split_drag(&mut st, *pos, stacked);
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                if st.dragging_scrollbar {
                    Self::apply_scrollbar_drag(&mut st, pos.y);
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                if let Some(handle) = st.dragging_handle {
                    if let Some(er) = editor_r {
                        let prefs = st.prefs.clone();
                        let bp = st.current_mut().point_to_byte(*pos, er, &prefs);
                        let tab = st.current_mut();
                        if let Some((s, e)) = tab.selection_range() {
                            match handle {
                                TouchHandle::Start => {
                                    tab.anchor_byte = Some(e);
                                    tab.cursor_byte = bp;
                                }
                                TouchHandle::End => {
                                    tab.anchor_byte = Some(s);
                                    tab.cursor_byte = bp;
                                }
                            }
                            st.mark_doc_state_dirty();
                            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        }
                    }
                    return EventOutcome::StopPropagation;
                }
                if st.dragging_selection {
                    if let Some(er) = editor_r {
                        let prefs = st.prefs.clone();
                        let bp = st.current_mut().point_to_byte(*pos, er, &prefs);
                        let tab = st.current_mut();
                        if tab.anchor_byte.is_none() {
                            tab.anchor_byte = Some(tab.cursor_byte);
                        }
                        tab.cursor_byte = bp;
                        st.mark_doc_state_dirty();
                        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    }
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerUp { .. } => {
                if st.dragging_selection
                    || st.dragging_scrollbar
                    || st.dragging_split
                    || st.dragging_handle.is_some()
                {
                    st.dragging_selection = false;
                    st.dragging_scrollbar = false;
                    st.dragging_split = false;
                    st.dragging_handle = None;
                    ctx.release_pointer = true;
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::TouchDown { slot, pos } => {
                ctx.request_focus = Some(ctx.node);
                st.context_menu = None;
                if let Some(act) = st.touch_interaction.touch_down(*slot, *pos, None) {
                    Self::apply_toolbar_action(&mut st, act, ctx);
                    return EventOutcome::StopPropagation;
                }
                if let Some(dr) = divider_r {
                    let hit_div = if stacked {
                        Rect::new(dr.x, dr.y - 8, dr.width, dr.height + 16)
                    } else {
                        Rect::new(dr.x - 8, dr.y, dr.width + 16, dr.height)
                    };
                    if hit_div.contains(*pos) {
                        st.dragging_split = true;
                        st.touch_interaction.cancel();
                        ctx.capture_pointer = true;
                        return EventOutcome::StopPropagation;
                    }
                }
                if let Some(handle) = Self::hit_selection_handle(&st, *pos) {
                    st.dragging_handle = Some(handle);
                    st.touch_interaction.selection.active_handle = Some(match handle {
                        TouchHandle::Start => dl_kit::sdk::touch::SelectionHandleKind::Start,
                        TouchHandle::End => dl_kit::sdk::touch::SelectionHandleKind::End,
                    });
                    ctx.capture_pointer = true;
                    return EventOutcome::StopPropagation;
                }
                st.touch_preview_target = preview_r.is_some_and(|pr| pr.contains(*pos));
                EventOutcome::StopPropagation
            }
            UiEvent::TouchMotion { slot, pos } => {
                if st.dragging_split {
                    Self::apply_split_drag(&mut st, *pos, stacked);
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                if let Some(handle) = st.dragging_handle {
                    if let Some(er) = editor_r {
                        // Edge auto-scroll during selection handle drag on large documents.
                        let auto_dy = dl_kit::sdk::touch::TextTouchSelection::edge_autoscroll(
                            pos.y,
                            er.y + 8,
                            er.bottom() - 8,
                            28,
                        );
                        if auto_dy != 0 {
                            let step = if auto_dy > 0 { 1isize } else { -1isize };
                            let tab = st.current_mut();
                            let max_l = tab.buffer.line_count().saturating_sub(1) as isize;
                            tab.scroll_line =
                                (tab.scroll_line as isize + step).clamp(0, max_l) as usize;
                        }
                        let prefs = st.prefs.clone();
                        let bp = st.current_mut().point_to_byte(*pos, er, &prefs);
                        let tab = st.current_mut();
                        if let Some((s, e)) = tab.selection_range() {
                            match handle {
                                TouchHandle::Start => {
                                    tab.anchor_byte = Some(e);
                                    tab.cursor_byte = bp;
                                }
                                TouchHandle::End => {
                                    tab.anchor_byte = Some(s);
                                    tab.cursor_byte = bp;
                                }
                            }
                            st.mark_doc_state_dirty();
                            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        }
                    }
                    return EventOutcome::StopPropagation;
                }
                let (_g, _dx, dy) = st.touch_interaction.touch_motion(*slot, *pos, None);
                if st.touch_interaction.is_scrolling() && dy != 0 {
                    if st.touch_preview_target {
                        let tab = st.current_mut();
                        tab.preview_scroll_y = (tab.preview_scroll_y + dy).max(0);
                    } else {
                        let lh = line_height_px(st.prefs.font_px, st.prefs.line_spacing).max(1);
                        st.touch_scroll_accum_y += dy as f32;
                        let lines = (st.touch_scroll_accum_y / lh as f32).trunc() as isize;
                        if lines != 0 {
                            st.touch_scroll_accum_y -= lines as f32 * lh as f32;
                            let tab = st.current_mut();
                            let max_l = tab.buffer.line_count().saturating_sub(1) as isize;
                            tab.scroll_line =
                                (tab.scroll_line as isize + lines).clamp(0, max_l) as usize;
                        }
                    }
                    st.mark_doc_state_dirty();
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::TouchCancel { .. } => {
                st.dragging_split = false;
                st.dragging_handle = None;
                st.touch_scroll_accum_y = 0.0;
                st.pending_outgoing_drag = None;
                st.touch_interaction.cancel();
                ctx.release_pointer = true;
                ctx.request_repaint();
                EventOutcome::Cancelled
            }
            UiEvent::TouchUp { slot, pos } => {
                use dl_kit::sdk::touch::TextTouchResult as TTR;
                if st.dragging_split || st.dragging_handle.is_some() {
                    let was_handle = st.dragging_handle.is_some();
                    st.dragging_split = false;
                    st.dragging_handle = None;
                    st.touch_interaction.selection.cancel_drag();
                    ctx.release_pointer = true;
                    if was_handle && st.current().selection_range().is_some() {
                        let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                        let anchor =
                            Rect::new(pos.x.saturating_sub(24), pos.y.saturating_sub(12), 48, 24);
                        let vp = st.last_viewport_rect;
                        let tctx = st.toolbar_context(has_clip);
                        st.touch_interaction.show_toolbar(anchor, vp, tctx);
                    }
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                match st.touch_interaction.touch_up(*slot, *pos, None) {
                    TTR::PlaceCaret { pos: tp } => {
                        if let Some(er) = editor_r {
                            if er.contains(tp) {
                                let prefs = st.prefs.clone();
                                let bp = st.current_mut().point_to_byte(tp, er, &prefs);
                                let tab = st.current_mut();
                                tab.anchor_byte = None;
                                tab.cursor_byte = bp;
                                st.mark_doc_state_dirty();
                                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            }
                        }
                    }
                    TTR::SelectWord { pos: wp } => {
                        if let Some(er) = editor_r {
                            if er.contains(wp) {
                                let prefs = st.prefs.clone();
                                let bp = st.current_mut().point_to_byte(wp, er, &prefs);
                                st.current_mut().select_word_at(bp);
                                let anchor = Rect::new(
                                    wp.x.saturating_sub(24),
                                    wp.y.saturating_sub(12),
                                    48,
                                    24,
                                );
                                let vp = st.last_viewport_rect;
                                let tctx = st.toolbar_context(has_clip);
                                st.touch_interaction.show_toolbar(anchor, vp, tctx);
                                st.mark_doc_state_dirty();
                                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            }
                        }
                    }
                    TTR::Scrolled => {
                        // Momentum velocity is already flung by TextInteractionController::touch_up.
                        st.touch_scroll_accum_y = 0.0;
                    }
                    _ => {}
                }
                EventOutcome::StopPropagation
            }
            UiEvent::Scroll {
                pos,
                dx,
                dy,
                modifiers,
            } => {
                st.touch_interaction.on_scroll();
                if preview_r.is_some_and(|pr| pr.contains(*pos)) {
                    let tab = st.current_mut();
                    tab.preview_scroll_y = (tab.preview_scroll_y + (*dy).round() as i32).max(0);
                    st.mark_doc_state_dirty();
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                let wrap = st.prefs.word_wrap;
                if !wrap && (*dx != 0.0 || modifiers.shift) {
                    let hdelta = if *dx != 0.0 { *dx } else { *dy };
                    let tab = st.current_mut();
                    tab.scroll_x = (tab.scroll_x + hdelta.round() as i32).max(0);
                    st.mark_doc_state_dirty();
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                let tab = st.current_mut();
                let max_l = tab.buffer.line_count().saturating_sub(1);
                let step = if *dy == 0.0 {
                    0
                } else {
                    ((*dy / 16.0).round() as isize).max(if *dy > 0.0 { 1 } else { -3 })
                };
                tab.scroll_line =
                    (tab.scroll_line as isize + step).clamp(0, max_l as isize) as usize;
                st.mark_doc_state_dirty();
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::Ime(ime_ev) => {
                if st.current().read_only {
                    st.status = "Read-only document".into();
                    return EventOutcome::StopPropagation;
                }
                match ime_ev {
                    ImeEvent::Preedit {
                        text,
                        cursor_start,
                        cursor_end,
                    } => {
                        st.current_mut().ime_preedit =
                            Some((text.clone(), *cursor_start, *cursor_end));
                    }
                    ImeEvent::Commit(txt) => {
                        st.current_mut().insert_text(txt);
                        st.mark_doc_state_dirty();
                    }
                    ImeEvent::DeleteSurrounding {
                        before_chars,
                        after_chars,
                    } => {
                        st.current_mut()
                            .delete_surrounding(*before_chars, *after_chars);
                        st.mark_doc_state_dirty();
                    }
                    ImeEvent::Cancel => {
                        st.current_mut().ime_preedit = None;
                    }
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: code,
                text,
                modifiers,
                ..
            } => {
                if *code == keycode::ESC && st.context_menu.is_some() {
                    st.context_menu = None;
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                if modifiers.ctrl {
                    match *code {
                        keycode::KEY_C => {
                            ctx.clipboard_write = st.current().selected_text();
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_X => {
                            if st.current().read_only {
                                st.status = "Read-only document".into();
                                return EventOutcome::StopPropagation;
                            }
                            if let Some((s, e)) = st.current().selection_range() {
                                ctx.clipboard_write = st.current().selected_text();
                                let tab = st.current_mut();
                                tab.buffer.delete(s, e);
                                tab.cursor_byte = s;
                                tab.anchor_byte = None;
                                st.mark_doc_state_dirty();
                                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_V => {
                            if st.current().read_only {
                                st.status = "Read-only document".into();
                                return EventOutcome::StopPropagation;
                            }
                            if let Some(p) = ctx.clipboard_read.clone() {
                                st.current_mut().insert_text(&p);
                                st.mark_doc_state_dirty();
                                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            }
                            return EventOutcome::StopPropagation;
                        }
                        keycode::KEY_A => {
                            let tab = st.current_mut();
                            tab.anchor_byte = Some(0);
                            tab.cursor_byte = tab.buffer.byte_len();
                            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                            return EventOutcome::StopPropagation;
                        }
                        keycode::LEFT => st.current_mut().move_word_left(modifiers.shift),
                        keycode::RIGHT => st.current_mut().move_word_right(modifiers.shift),
                        keycode::HOME => st.current_mut().move_doc_start(modifiers.shift),
                        keycode::END => st.current_mut().move_doc_end(modifiers.shift),
                        _ => return EventOutcome::Ignored,
                    }
                    st.mark_doc_state_dirty();
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                match *code {
                    keycode::ENTER => {
                        if st.current().read_only {
                            st.status = "Read-only document".into();
                        } else {
                            st.current_mut().insert_text("\n");
                        }
                    }
                    keycode::TAB => {
                        if st.current().read_only {
                            st.status = "Read-only document".into();
                        } else {
                            let prefs = st.prefs.clone();
                            st.current_mut().insert_indent(&prefs);
                        }
                    }
                    keycode::BACKSPACE => {
                        if st.current().read_only {
                            st.status = "Read-only document".into();
                        } else {
                            st.current_mut().backspace();
                        }
                    }
                    keycode::DELETE => {
                        if st.current().read_only {
                            st.status = "Read-only document".into();
                        } else {
                            st.current_mut().delete_forward();
                        }
                    }
                    keycode::LEFT => st.current_mut().move_left(modifiers.shift),
                    keycode::RIGHT => st.current_mut().move_right(modifiers.shift),
                    keycode::UP => st.current_mut().move_vertical(-1, modifiers.shift),
                    keycode::DOWN => st.current_mut().move_vertical(1, modifiers.shift),
                    keycode::HOME => st.current_mut().move_line_home(modifiers.shift),
                    keycode::END => st.current_mut().move_line_end(modifiers.shift),
                    keycode::PAGE_UP => st.current_mut().move_vertical(-15, modifiers.shift),
                    keycode::PAGE_DOWN => st.current_mut().move_vertical(15, modifiers.shift),
                    _ => {
                        if st.current().read_only {
                            st.status = "Read-only document".into();
                        } else if let Some(t) = text {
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
                if let Some(er) = editor_r {
                    let lh = line_height_px(st.prefs.font_px, st.prefs.line_spacing);
                    let vis = ((er.height as i32 - 16) / lh).max(1) as usize;
                    st.current_mut().ensure_cursor_visible(vis);
                }
                st.mark_doc_state_dirty();
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut st = self.shared.borrow_mut();
        let tab = st.current_mut();
        let (ln, col) = tab.buffer.byte_to_line_col(tab.cursor_byte);
        let desc = format!(
            "Line {}, Column {}, {}, {}, {}, {}{}",
            ln + 1,
            col + 1,
            tab.language.label(),
            tab.buffer.encoding.label(),
            tab.buffer.line_ending.label(),
            if tab.buffer.is_dirty() {
                "modified"
            } else {
                "saved"
            },
            if tab.read_only { ", read-only" } else { "" }
        );
        let mut n = A11yNode::new(id.raw(), A11yRole::TextArea, &tab.title, bounds);
        n.description = Some(desc);
        n.focused = state.focused;
        Some(n)
    }
}
