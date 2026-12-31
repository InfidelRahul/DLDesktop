// SPDX-License-Identifier: MIT OR Apache-2.0
//! Horizon Luminous Glass chrome components for `dl-edit`:
//! responsive action toolbar, multi-tab document strip (close/new/overflow/menu),
//! external-modification conflict banner, status bar chips, preferences panel,
//! recent-documents picker, unsaved-changes confirmation, and context menu.
//!
//! Uses semantic tokens from `dl_kit::sdk::*` exclusively (zero hardcoded RGB).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use dl_kit::sdk::prelude::*;

use crate::state::*;

/// Responsive HLG toolbar that shows icons+labels on wide layouts and clean
/// icon-only targets on narrow/portrait widths so controls never clip.
pub struct CompactActionStrip {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

struct StripItem {
    cmd: &'static str,
    icon: IconName,
    label: &'static str,
    active: bool,
    enabled: bool,
}

impl CompactActionStrip {
    fn items(st: &EditorSharedState) -> Vec<StripItem> {
        let tab = st.current();
        vec![
            StripItem {
                cmd: CMD_NEW,
                icon: IconName::Add,
                label: "New",
                active: false,
                enabled: true,
            },
            StripItem {
                cmd: CMD_OPEN,
                icon: IconName::FolderOpen,
                label: "Open",
                active: false,
                enabled: true,
            },
            StripItem {
                cmd: CMD_SAVE,
                icon: IconName::Save,
                label: "Save",
                active: tab.buffer.is_dirty() && !tab.read_only,
                enabled: !tab.read_only,
            },
            StripItem {
                cmd: CMD_SAVE_ALL,
                icon: IconName::SaveAll,
                label: "All",
                active: false,
                enabled: st.tabs.iter().any(|t| t.buffer.is_dirty() && !t.read_only),
            },
            StripItem {
                cmd: CMD_UNDO,
                icon: IconName::Undo,
                label: "Undo",
                active: false,
                enabled: !tab.read_only && tab.buffer.can_undo(),
            },
            StripItem {
                cmd: CMD_REDO,
                icon: IconName::Redo,
                label: "Redo",
                active: false,
                enabled: !tab.read_only && tab.buffer.can_redo(),
            },
            StripItem {
                cmd: CMD_FIND,
                icon: IconName::Search,
                label: "Find",
                active: st.show_find,
                enabled: true,
            },
            StripItem {
                cmd: CMD_PREVIEW_MODE,
                icon: IconName::Preview,
                label: st.preview_mode.label(),
                active: st.preview_mode != crate::prefs::PreviewMode::EditorOnly,
                enabled: true,
            },
            StripItem {
                cmd: CMD_RECENT_TOGGLE,
                icon: IconName::Recent,
                label: "Recent",
                active: st.show_recent,
                enabled: true,
            },
            StripItem {
                cmd: CMD_PREFS_TOGGLE,
                icon: IconName::SettingsSliders,
                label: "Prefs",
                active: st.show_prefs,
                enabled: true,
            },
        ]
    }

    fn rects(bounds: Rect, count: usize, show_labels: bool) -> Vec<Rect> {
        let pad = 6i32;
        let gap = 4i32;
        let avail = (bounds.width as i32 - pad * 2 - gap * (count.saturating_sub(1) as i32)).max(1);
        let max_btn = if show_labels { 82 } else { 42 };
        let w = (avail / count.max(1) as i32).clamp(28, max_btn);
        let h = bounds.height.saturating_sub(10).max(26);
        let y = bounds.y + 5;
        (0..count)
            .map(|i| Rect::new(bounds.x + pad + i as i32 * (w + gap), y, w as u32, h))
            .collect()
    }
}

impl Component for CompactActionStrip {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let h = if env.touch_first {
            env.min_hit_target().max(44)
        } else {
            42
        };
        MeasureResult::new(constraints.max_w, h)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let c = theme.resolved().colors;
        painter.draw_material_role(
            bounds,
            theme.recipes().toolbar.surface.radius_px,
            MaterialRole::Translucent,
            ElevationToken::NONE,
        );
        let st = self.shared.borrow();
        let items = Self::items(&st);
        let show_labels = bounds.width >= dl_kit::sdk::ResponsiveBreakpoints::TOOLBAR_LABELS_MIN;
        let slots = Self::rects(bounds, items.len(), show_labels);
        for (item, r) in items.iter().zip(slots.iter()) {
            let bg = if item.active {
                c.accent.soft
            } else {
                c.surface.control.with_alpha(0)
            };
            let border = item.active.then_some(c.accent.primary.with_alpha(120));
            if item.active {
                painter.fill_rounded_rect(*r, 8.0, bg, border);
            }
            let fg = if !item.enabled {
                c.interaction.disabled
            } else if item.active {
                c.accent.ink
            } else {
                c.text.primary
            };
            if show_labels {
                painter.draw_icon(
                    Rect::new(r.x + 8, r.y + (r.height as i32 - 15) / 2, 15, 15),
                    item.icon,
                    IconVariant::Outline,
                    fg,
                );
                painter.draw_text_vcentered(
                    Rect::new(r.x + 28, r.y, r.width.saturating_sub(32), r.height),
                    item.label,
                    fg,
                    FontFace::Sans,
                    (env.text_base_px - 1.0).max(11.0),
                );
            } else {
                let isz = 16u32.min(r.width.saturating_sub(8));
                painter.draw_icon(
                    Rect::new(
                        r.x + (r.width as i32 - isz as i32) / 2,
                        r.y + (r.height as i32 - isz as i32) / 2,
                        isz,
                        isz,
                    ),
                    item.icon,
                    IconVariant::Outline,
                    fg,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let pos = match event {
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => *pos,
            _ => return EventOutcome::Ignored,
        };
        let st = self.shared.borrow();
        let items = Self::items(&st);
        let show_labels =
            ctx.bounds.width >= dl_kit::sdk::ResponsiveBreakpoints::TOOLBAR_LABELS_MIN;
        let slots = Self::rects(ctx.bounds, items.len(), show_labels);
        for (item, r) in items.iter().zip(slots.iter()) {
            if r.contains(pos) {
                if item.enabled {
                    ctx.emit_command(CommandId::new(item.cmd));
                }
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Toolbar, "Editor Toolbar", bounds);
        n.description = Some(
            "New, Open, Save, Save All, Undo, Redo, Find, Preview, Recent, Preferences".into(),
        );
        Some(n)
    }
}

/// Multi-tab document strip with dirty indicator, per-tab close button (`×`),
/// `+` new tab button, overflow scroll arrows, and secondary-click context menu.
pub struct DocumentStrip {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

struct TabLayout {
    prev_btn: Option<Rect>,
    next_btn: Option<Rect>,
    add_btn: Rect,
    tabs: Vec<(usize, Rect, Rect)>, // (tab_index, tab_rect, close_rect)
}

impl DocumentStrip {
    fn layout(bounds: Rect, count: usize, scroll: usize) -> TabLayout {
        let add_w = 34u32;
        let add_btn = Rect::new(
            bounds.right() - add_w as i32 - 4,
            bounds.y + 4,
            add_w,
            bounds.height.saturating_sub(8),
        );
        let area_x = bounds.x + 4;
        let area_w = (add_btn.x - area_x - 4).max(80) as u32;
        let min_tab_w = 112u32;
        let overflows = (count as u32) * min_tab_w > area_w && count > 1;
        let (prev_btn, next_btn, tabs_x, tabs_w) = if overflows {
            let aw = 26u32;
            (
                Some(Rect::new(
                    area_x,
                    bounds.y + 4,
                    aw,
                    bounds.height.saturating_sub(8),
                )),
                Some(Rect::new(
                    add_btn.x - aw as i32 - 4,
                    bounds.y + 4,
                    aw,
                    bounds.height.saturating_sub(8),
                )),
                area_x + aw as i32 + 4,
                area_w.saturating_sub(aw * 2 + 8).max(40),
            )
        } else {
            (None, None, area_x, area_w)
        };
        let visible_cap = if overflows {
            (tabs_w / min_tab_w).max(1) as usize
        } else {
            count.max(1)
        };
        let start = scroll.min(count.saturating_sub(visible_cap));
        let end = (start + visible_cap).min(count);
        let vis_n = (end - start).max(1) as u32;
        let tw = ((tabs_w.saturating_sub((vis_n - 1) * 4)) / vis_n).clamp(56, 220);
        let mut tabs = Vec::with_capacity(end - start);
        for (slot, idx) in (start..end).enumerate() {
            let rx = tabs_x + (slot as u32 * (tw + 4)) as i32;
            let tr = Rect::new(rx, bounds.y + 4, tw, bounds.height.saturating_sub(8));
            let cr = Rect::new(tr.right() - 24, tr.y + (tr.height as i32 - 20) / 2, 20, 20);
            tabs.push((idx, tr, cr));
        }
        TabLayout {
            prev_btn,
            next_btn,
            add_btn,
            tabs,
        }
    }
}

impl Component for DocumentStrip {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let h = env.resolved_theme().recipes.tab.height_px.max(36);
        MeasureResult::new(constraints.max_w, h)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let c = theme.resolved().colors;
        painter.fill_rounded_rect(
            bounds,
            theme.recipes().tab.radius_px,
            c.surface.sidebar,
            Some(c.border.subtle),
        );
        let st = self.shared.borrow();
        let lay = Self::layout(bounds, st.tabs.len(), st.tab_scroll);

        if let Some(prev) = lay.prev_btn {
            painter.fill_rounded_rect(prev, 6.0, c.surface.control, None);
            painter.draw_icon(
                Rect::new(prev.x + 6, prev.y + (prev.height as i32 - 14) / 2, 14, 14),
                IconName::ChevronLeft,
                IconVariant::Outline,
                c.text.secondary,
            );
        }
        for (idx, tr, cr) in &lay.tabs {
            let tab = &st.tabs[*idx];
            let active = *idx == st.active;
            painter.fill_rounded_rect(
                *tr,
                7.0,
                if active {
                    c.accent.soft
                } else {
                    c.interaction.hover
                },
                Some(if active {
                    c.accent.primary.with_alpha(150)
                } else {
                    c.border.subtle
                }),
            );
            let mut tx = tr.x + 10;
            if tab.buffer.is_dirty() {
                painter.fill_rounded_rect(
                    Rect::new(tx, tr.y + (tr.height as i32 - 7) / 2, 7, 7),
                    3.5,
                    c.status.warning,
                    None,
                );
                tx += 12;
            }
            let text_w = (cr.x - tx - 4).max(16) as u32;
            let disp_title = if tab.read_only {
                format!("[RO] {}", tab.title)
            } else {
                tab.title.clone()
            };
            painter.draw_text_vcentered(
                Rect::new(tx, tr.y, text_w, tr.height),
                &disp_title,
                if active {
                    c.text.primary
                } else {
                    c.text.secondary
                },
                if active {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                (env.text_base_px - 1.0).max(11.0),
            );
            painter.draw_icon(
                Rect::new(cr.x + 4, cr.y + 4, 12, 12),
                IconName::Cross,
                IconVariant::Outline,
                if active {
                    c.text.secondary
                } else {
                    c.text.tertiary
                },
            );
        }
        if let Some(next) = lay.next_btn {
            painter.fill_rounded_rect(next, 6.0, c.surface.control, None);
            painter.draw_icon(
                Rect::new(next.x + 6, next.y + (next.height as i32 - 14) / 2, 14, 14),
                IconName::ChevronRight,
                IconVariant::Outline,
                c.text.secondary,
            );
        }
        painter.fill_rounded_rect(lay.add_btn, 7.0, c.surface.control, Some(c.border.subtle));
        painter.draw_icon(
            Rect::new(
                lay.add_btn.x + (lay.add_btn.width as i32 - 15) / 2,
                lay.add_btn.y + (lay.add_btn.height as i32 - 15) / 2,
                15,
                15,
            ),
            IconName::Plus,
            IconVariant::Outline,
            c.text.primary,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let mut st = self.shared.borrow_mut();
        let lay = Self::layout(ctx.bounds, st.tabs.len(), st.tab_scroll);
        match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Secondary,
                ..
            } => {
                for (idx, tr, _) in &lay.tabs {
                    if tr.contains(*pos) {
                        st.context_menu = Some((ContextMenuKind::Tab(*idx), *pos));
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                if lay.add_btn.contains(*pos) {
                    st.new_tab();
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    ctx.emit_command(CommandId::new("ui.sync"));
                    return EventOutcome::StopPropagation;
                }
                if lay.prev_btn.is_some_and(|r| r.contains(*pos)) {
                    st.tab_scroll = st.tab_scroll.saturating_sub(1);
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                if lay.next_btn.is_some_and(|r| r.contains(*pos)) {
                    st.tab_scroll = (st.tab_scroll + 1).min(st.tabs.len().saturating_sub(1));
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                for (idx, tr, cr) in &lay.tabs {
                    if cr.contains(*pos) {
                        st.request_close_tab(*idx);
                        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        ctx.emit_command(CommandId::new("ui.sync"));
                        return EventOutcome::StopPropagation;
                    }
                    if tr.contains(*pos) {
                        st.switch_to_tab(*idx);
                        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        ctx.emit_command(CommandId::new("ui.sync"));
                        return EventOutcome::StopPropagation;
                    }
                }
                EventOutcome::Ignored
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let st = self.shared.borrow();
        let mut n = A11yNode::new(id.raw(), A11yRole::TabList, "Open Documents", bounds);
        n.description = Some(format!(
            "{} tab(s), active: {}",
            st.tabs.len(),
            st.current().tab_label()
        ));
        Some(n)
    }
}

/// Warning banner displayed when the active file changed on disk externally.
pub struct ConflictNotice {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl ConflictNotice {
    fn buttons(bounds: Rect) -> [(Rect, &'static str, &'static str); 3] {
        let bw = 84u32;
        let bh = bounds.height.saturating_sub(12).max(24);
        let y = bounds.y + 6;
        let right = bounds.right() - 8;
        [
            (
                Rect::new(right - (bw as i32) * 3 - 12, y, bw, bh),
                "Reload",
                CMD_CONFLICT_RELOAD,
            ),
            (
                Rect::new(right - (bw as i32) * 2 - 6, y, bw, bh),
                "Overwrite",
                CMD_CONFLICT_OVERWRITE,
            ),
            (
                Rect::new(right - bw as i32, y, bw, bh),
                "Dismiss",
                CMD_CONFLICT_DISMISS,
            ),
        ]
    }
}

impl Component for ConflictNotice {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, 40)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        painter.fill_rounded_rect(
            bounds,
            8.0,
            c.status.warning.with_alpha(48),
            Some(c.status.warning),
        );
        painter.draw_icon(
            Rect::new(
                bounds.x + 10,
                bounds.y + (bounds.height as i32 - 16) / 2,
                16,
                16,
            ),
            IconName::WarningTriangle,
            IconVariant::Outline,
            c.status.warning,
        );
        let btns = Self::buttons(bounds);
        let msg_w = (btns[0].0.x - (bounds.x + 34) - 8).max(40) as u32;
        let msg = format!(
            "{} changed on disk. Choose how to resolve:",
            self.shared.borrow().current().title
        );
        painter.draw_text_vcentered(
            Rect::new(bounds.x + 34, bounds.y, msg_w, bounds.height),
            &msg,
            c.text.primary,
            FontFace::SansBold,
            (env.text_base_px - 1.0).max(11.0),
        );
        for (r, label, cmd) in btns {
            let bg = if cmd == CMD_CONFLICT_OVERWRITE {
                c.status.error.with_alpha(180)
            } else {
                c.surface.control
            };
            let fg = if cmd == CMD_CONFLICT_OVERWRITE {
                c.accent.foreground
            } else {
                c.text.primary
            };
            painter.fill_rounded_rect(r, 6.0, bg, Some(c.border.subtle));
            painter.draw_text_centered(r, label, fg, FontFace::SansBold, 11.5);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            for (r, _, cmd) in Self::buttons(ctx.bounds) {
                if r.contains(*pos) {
                    ctx.emit_command(CommandId::new(cmd));
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Alert,
            "External File Conflict",
            bounds,
        ))
    }
}

/// Action controls paired with the Find/Replace text inputs (Prev, Next, Case,
/// Replace, Replace All, Match count, Close).
pub struct FindActionRow {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl FindActionRow {
    fn controls(
        bounds: Rect,
        show_replace: bool,
        cs: bool,
        ww: bool,
    ) -> Vec<(Rect, String, &'static str, bool)> {
        let mut defs: Vec<(String, &'static str, bool)> = vec![
            (if cs { "Aa*" } else { "Aa" }.into(), CMD_FIND_CASE, cs),
            (if ww { "W*" } else { "W" }.into(), CMD_FIND_WHOLE_WORD, ww),
            ("Prev".into(), CMD_FIND_PREV, false),
            ("Next".into(), CMD_FIND_NEXT, false),
        ];
        if show_replace {
            defs.push(("Rep".into(), CMD_REPLACE_ONE, false));
            defs.push(("All".into(), CMD_REPLACE_ALL, false));
        }
        defs.push(("X".into(), CMD_FIND_CLOSE, false));

        let gap = 4i32;
        let bh = bounds.height.saturating_sub(6).max(24);
        let y = bounds.y + 3;
        let btn_w = ((bounds.width as i32 - gap * (defs.len() as i32)) / (defs.len() as i32 + 1))
            .clamp(26, 52) as u32;
        let mut x = bounds.x;
        defs.into_iter()
            .map(|(lbl, cmd, active)| {
                let r = Rect::new(x, y, btn_w, bh);
                x += btn_w as i32 + gap;
                (r, lbl, cmd, active)
            })
            .collect()
    }
}

impl Component for FindActionRow {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let show_rep = self.shared.borrow().show_replace;
        let w = if show_rep { 386 } else { 264 }.min(constraints.max_w);
        let h = env.min_hit_target().max(34);
        MeasureResult::new(w, h)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        let ctrls = Self::controls(
            bounds,
            st.show_replace,
            st.find_case_sensitive,
            st.find_whole_word,
        );
        let mut last_r = bounds.x;
        for (r, label, _, active) in &ctrls {
            painter.fill_rounded_rect(
                *r,
                6.0,
                if *active {
                    c.accent.soft
                } else {
                    c.surface.control
                },
                Some(if *active {
                    c.accent.primary
                } else {
                    c.border.subtle
                }),
            );
            painter.draw_text_centered(
                *r,
                label,
                if *active {
                    c.accent.ink
                } else {
                    c.text.primary
                },
                FontFace::SansBold,
                11.0,
            );
            last_r = r.right() + 6;
        }
        if !st.find_match_label.is_empty() && last_r < bounds.right() - 16 {
            painter.draw_text_vcentered(
                Rect::new(
                    last_r,
                    bounds.y,
                    (bounds.right() - last_r) as u32,
                    bounds.height,
                ),
                &st.find_match_label,
                c.text.secondary,
                FontFace::Mono,
                10.5,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let (show_rep, cs, ww) = {
                let s = self.shared.borrow();
                (s.show_replace, s.find_case_sensitive, s.find_whole_word)
            };
            for (r, _, cmd, _) in Self::controls(ctx.bounds, show_rep, cs, ww) {
                if r.contains(*pos) {
                    ctx.emit_command(CommandId::new(cmd));
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Toolbar,
            "Find and Replace Controls",
            bounds,
        );
        let lbl = self.shared.borrow().find_match_label.clone();
        if !lbl.is_empty() {
            n.description = Some(format!("Matches: {lbl}"));
        }
        Some(n)
    }
}

/// Interactive status bar with clickable Language, Encoding, and Line Ending pills.
pub struct StatusStrip {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl StatusStrip {
    fn chip_rects(bounds: Rect) -> [(Rect, &'static str); 4] {
        let ch = bounds.height.saturating_sub(4).max(20);
        let y = bounds.y + 2;
        let le_w = 48u32;
        let enc_w = 80u32;
        let lang_w = 84u32;
        let ro_w = 38u32;
        let le_r = Rect::new(bounds.right() - le_w as i32 - 4, y, le_w, ch);
        let enc_r = Rect::new(le_r.x - enc_w as i32 - 4, y, enc_w, ch);
        let lang_r = Rect::new(enc_r.x - lang_w as i32 - 4, y, lang_w, ch);
        let ro_r = Rect::new(lang_r.x - ro_w as i32 - 4, y, ro_w, ch);
        [
            (ro_r, CMD_TOGGLE_READONLY),
            (lang_r, CMD_CYCLE_LANGUAGE),
            (enc_r, CMD_CYCLE_ENCODING),
            (le_r, CMD_TOGGLE_LE),
        ]
    }
}

impl Component for StatusStrip {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, 28)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        painter.fill_rounded_rect(bounds, 6.0, c.surface.sidebar, Some(c.border.subtle));
        let mut st = self.shared.borrow_mut();
        let chips = Self::chip_rects(bounds);
        let show_chips = bounds.width >= dl_kit::sdk::ResponsiveBreakpoints::STATUS_CHIPS_MIN;
        let text_max = if show_chips {
            (chips[0].0.x - bounds.x - 14).max(40) as u32
        } else {
            bounds.width.saturating_sub(16)
        };
        let cursor = st.current().cursor_byte;
        let (ln, col) = st.current_mut().buffer.byte_to_line_col(cursor);
        let (lines, words, chars) = st.current_mut().buffer.stats();
        let dirty = if st.current().read_only {
            "Read-Only"
        } else if st.current().buffer.is_dirty() {
            "Modified"
        } else {
            "Saved"
        };
        let left_text = if show_chips {
            format!(
                "Ln {}, Col {}  ·  {}L {}W {}C  ·  {dirty}  ·  {}",
                ln + 1,
                col + 1,
                lines,
                words,
                chars,
                st.status
            )
        } else {
            format!("{}:{}  ·  {dirty}  ·  {}", ln + 1, col + 1, st.status)
        };
        painter.draw_text_vcentered(
            Rect::new(bounds.x + 8, bounds.y, text_max, bounds.height),
            &left_text,
            c.text.secondary,
            FontFace::Mono,
            10.5,
        );
        if show_chips {
            let tab = st.current();
            let labels = [
                if tab.read_only { "RO" } else { "RW" },
                tab.language.label(),
                tab.buffer.encoding.label(),
                tab.buffer.line_ending.label(),
            ];
            for ((r, _), lbl) in chips.iter().zip(labels.iter()) {
                let active_ro = *lbl == "RO";
                painter.fill_rounded_rect(
                    *r,
                    5.0,
                    if active_ro {
                        c.status.warning.with_alpha(64)
                    } else {
                        c.surface.control
                    },
                    Some(if active_ro {
                        c.status.warning
                    } else {
                        c.border.subtle
                    }),
                );
                painter.draw_text_centered(*r, lbl, c.text.primary, FontFace::Mono, 10.0);
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target
            || ctx.bounds.width < dl_kit::sdk::ResponsiveBreakpoints::STATUS_CHIPS_MIN
        {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            for (r, cmd) in Self::chip_rects(ctx.bounds) {
                if r.contains(*pos) {
                    ctx.emit_command(CommandId::new(cmd));
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Status, "Editor Status", bounds);
        n.description = Some(self.shared.borrow_mut().status_line());
        n.live = LiveRegion::Polite;
        Some(n)
    }
}

/// Centered modal confirmation overlay for unsaved changes (Save / Discard / Cancel).
pub struct ConfirmChangesOverlay {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl ConfirmChangesOverlay {
    fn card_and_buttons(bounds: Rect) -> (Rect, [(Rect, &'static str, &'static str); 3]) {
        let w = 400u32.min(bounds.width.saturating_sub(28));
        let h = 164u32.min(bounds.height.saturating_sub(28));
        let card = Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + (bounds.height as i32 - h as i32) / 2,
            w,
            h,
        );
        let gap = 10i32;
        let bw = (card.width.saturating_sub(36 + gap as u32 * 2)) / 3;
        let by = card.bottom() - 50;
        let btns = [
            (
                Rect::new(card.x + 18, by, bw, 34),
                "Cancel",
                CMD_CONFIRM_CANCEL,
            ),
            (
                Rect::new(card.x + 18 + bw as i32 + gap, by, bw, 34),
                "Discard",
                CMD_CONFIRM_DISCARD,
            ),
            (
                Rect::new(card.x + 18 + (bw as i32 + gap) * 2, by, bw, 34),
                "Save",
                CMD_CONFIRM_SAVE,
            ),
        ];
        (card, btns)
    }
}

impl Component for ConfirmChangesOverlay {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        true
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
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
        _: NodeInteraction,
        env: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        painter.fill_rect(bounds, c.overlay.scrim);
        let (card, btns) = Self::card_and_buttons(bounds);
        painter.draw_material_role(card, 16.0, MaterialRole::Popover, ElevationToken::HIGH);
        painter.fill_rounded_rect(
            card,
            16.0,
            if painter.theme().mode() == ThemeMode::Light {
                c.surface.elevated.with_alpha(250)
            } else {
                c.overlay.panel.with_alpha(244)
            },
            Some(c.border.strong),
        );

        let msg = match self.shared.borrow().confirm_action {
            Some(ConfirmAction::All) => "One or more open documents have unsaved changes.",
            Some(ConfirmAction::Others(_)) => "Other open documents have unsaved changes.",
            _ => "Unsaved changes exist. Save before closing?",
        };
        painter.draw_text(
            card.x + 20,
            card.y + 18,
            "Unsaved Changes",
            c.text.primary,
            FontFace::SansBold,
            env.text_base_px + 3.0,
            Some(card.width.saturating_sub(40)),
        );
        let max_chars = ((card.width.saturating_sub(40)) as f32 / (env.text_base_px * 0.56))
            .floor()
            .max(20.0) as usize;
        for (li, line) in dl_kit::sdk::editor::wrap_line(msg, max_chars)
            .into_iter()
            .take(2)
            .enumerate()
        {
            painter.draw_text(
                card.x + 20,
                card.y + 52 + li as i32 * 19,
                &line,
                c.text.secondary,
                FontFace::Sans,
                env.text_base_px,
                Some(card.width.saturating_sub(40)),
            );
        }
        for (r, label, cmd) in btns {
            let (bg, fg) = if cmd == CMD_CONFIRM_SAVE {
                (c.accent.primary, c.accent.foreground)
            } else if cmd == CMD_CONFIRM_DISCARD {
                (c.status.error, c.accent.foreground)
            } else {
                (c.surface.control, c.text.primary)
            };
            painter.fill_rounded_rect(r, 8.0, bg, Some(c.border.subtle));
            painter.draw_text_centered(r, label, fg, FontFace::SansBold, 12.5);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let (card, btns) = Self::card_and_buttons(ctx.bounds);
            for (r, _, cmd) in btns {
                if r.contains(*pos) {
                    ctx.emit_command(CommandId::new(cmd));
                    return EventOutcome::StopPropagation;
                }
            }
            if !card.contains(*pos) {
                ctx.emit_command(CommandId::new(CMD_CONFIRM_CANCEL));
                return EventOutcome::StopPropagation;
            }
        }
        if let UiEvent::KeyDown {
            keycode: keycode::ESC,
            ..
        } = event
        {
            ctx.emit_command(CommandId::new(CMD_CONFIRM_CANCEL));
            return EventOutcome::StopPropagation;
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Dialog,
            "Unsaved Changes Confirmation",
            bounds,
        ))
    }
}

/// Centered modal preferences overlay persisting all 12 editor settings.
pub struct EditorPrefsOverlay {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

struct PrefRow {
    label: &'static str,
    value: String,
    cmd: &'static str,
}

impl EditorPrefsOverlay {
    fn rows(st: &EditorSharedState) -> Vec<PrefRow> {
        let p = &st.prefs;
        vec![
            PrefRow {
                label: "Font Family",
                value: p.font_family.label().into(),
                cmd: CMD_PREF_FONT_FAMILY,
            },
            PrefRow {
                label: "Font Size",
                value: format!("{:.1} px", p.font_px),
                cmd: CMD_PREF_FONT_INC,
            },
            PrefRow {
                label: "Line Spacing",
                value: format!("{:.2}x", p.line_spacing),
                cmd: CMD_PREF_LINE_SPACING,
            },
            PrefRow {
                label: "Word Wrap",
                value: on_off(p.word_wrap).into(),
                cmd: CMD_PREF_WRAP,
            },
            PrefRow {
                label: "Line Numbers",
                value: on_off(p.show_line_numbers).into(),
                cmd: CMD_PREF_NUMBERS,
            },
            PrefRow {
                label: "Tab Width",
                value: format!("{} spaces", p.tab_width),
                cmd: CMD_PREF_TAB_WIDTH,
            },
            PrefRow {
                label: "Indentation",
                value: p.indent_mode.label().into(),
                cmd: CMD_PREF_INDENT_MODE,
            },
            PrefRow {
                label: "Default Encoding",
                value: p.default_encoding.label().into(),
                cmd: CMD_PREF_ENCODING,
            },
            PrefRow {
                label: "Default Line Ending",
                value: p.default_line_ending.label().into(),
                cmd: CMD_PREF_LE,
            },
            PrefRow {
                label: "Syntax Highlighting",
                value: on_off(p.syntax_highlighting).into(),
                cmd: CMD_PREF_SYNTAX,
            },
            PrefRow {
                label: "Markdown View Mode",
                value: p.default_preview_mode.label().into(),
                cmd: CMD_PREF_PREVIEW,
            },
            PrefRow {
                label: "Autosave Recovery",
                value: on_off(p.autosave_enabled).into(),
                cmd: CMD_PREF_AUTOSAVE,
            },
        ]
    }

    fn card_rect(bounds: Rect) -> Rect {
        let w = 460u32.min(bounds.width.saturating_sub(24));
        let h = 486u32.min(bounds.height.saturating_sub(24));
        Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + (bounds.height as i32 - h as i32) / 2,
            w,
            h,
        )
    }
}

fn on_off(b: bool) -> &'static str {
    if b {
        "On"
    } else {
        "Off"
    }
}

impl Component for EditorPrefsOverlay {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        true
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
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
        _: NodeInteraction,
        env: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        painter.fill_rect(bounds, c.overlay.scrim);
        let card = Self::card_rect(bounds);
        painter.draw_material_role(card, 16.0, MaterialRole::Popover, ElevationToken::HIGH);
        painter.fill_rounded_rect(
            card,
            16.0,
            if painter.theme().mode() == ThemeMode::Light {
                c.surface.elevated.with_alpha(250)
            } else {
                c.overlay.panel.with_alpha(244)
            },
            Some(c.border.strong),
        );

        painter.draw_text(
            card.x + 20,
            card.y + 16,
            "Editor Preferences",
            c.text.primary,
            FontFace::SansBold,
            env.text_base_px + 3.0,
            Some(card.width.saturating_sub(80)),
        );
        let done_r = Rect::new(card.right() - 78, card.y + 12, 62, 28);
        painter.fill_rounded_rect(done_r, 7.0, c.accent.primary, None);
        painter.draw_text_centered(
            done_r,
            "Done",
            c.accent.foreground,
            FontFace::SansBold,
            11.5,
        );

        let st = self.shared.borrow();
        let rows = Self::rows(&st);
        let body_top = card.y + 52;
        let avail_h = (card.bottom() - body_top - 12).max(100) as u32;
        let row_h = (avail_h / rows.len() as u32).clamp(24, 34);
        for (i, row) in rows.iter().enumerate() {
            let rr = Rect::new(
                card.x + 14,
                body_top + (i as u32 * row_h) as i32,
                card.width.saturating_sub(28),
                row_h.saturating_sub(3),
            );
            painter.fill_rounded_rect(rr, 7.0, c.surface.control, Some(c.border.subtle));
            painter.draw_text_vcentered(
                Rect::new(rr.x + 12, rr.y, rr.width.saturating_sub(148), rr.height),
                row.label,
                c.text.primary,
                FontFace::Sans,
                12.0,
            );
            if row.cmd == CMD_PREF_FONT_INC {
                let dec_r = Rect::new(rr.right() - 134, rr.y + 3, 28, rr.height.saturating_sub(6));
                let inc_r = Rect::new(rr.right() - 36, rr.y + 3, 28, rr.height.saturating_sub(6));
                painter.fill_rounded_rect(dec_r, 5.0, c.accent.soft, None);
                painter.draw_text_centered(dec_r, "-", c.accent.ink, FontFace::SansBold, 12.0);
                painter.draw_text_centered(
                    Rect::new(
                        dec_r.right() + 4,
                        rr.y,
                        (inc_r.x - dec_r.right() - 8).max(20) as u32,
                        rr.height,
                    ),
                    &row.value,
                    c.text.primary,
                    FontFace::Mono,
                    11.0,
                );
                painter.fill_rounded_rect(inc_r, 5.0, c.accent.soft, None);
                painter.draw_text_centered(inc_r, "+", c.accent.ink, FontFace::SansBold, 12.0);
            } else {
                let val_r = Rect::new(rr.right() - 132, rr.y + 3, 122, rr.height.saturating_sub(6));
                painter.fill_rounded_rect(val_r, 5.0, c.accent.soft, None);
                painter.draw_text_centered(val_r, &row.value, c.accent.ink, FontFace::Mono, 11.0);
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::KeyDown {
            keycode: keycode::ESC,
            ..
        } = event
        {
            ctx.emit_command(CommandId::new(CMD_PREFS_CLOSE));
            return EventOutcome::StopPropagation;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let card = Self::card_rect(ctx.bounds);
            let done_r = Rect::new(card.right() - 78, card.y + 12, 62, 28);
            if done_r.contains(*pos) || !card.contains(*pos) {
                ctx.emit_command(CommandId::new(CMD_PREFS_CLOSE));
                return EventOutcome::StopPropagation;
            }
            let st = self.shared.borrow();
            let rows = Self::rows(&st);
            let body_top = card.y + 52;
            let avail_h = (card.bottom() - body_top - 12).max(100) as u32;
            let row_h = (avail_h / rows.len() as u32).clamp(24, 34);
            for (i, row) in rows.iter().enumerate() {
                let rr = Rect::new(
                    card.x + 14,
                    body_top + (i as u32 * row_h) as i32,
                    card.width.saturating_sub(28),
                    row_h.saturating_sub(3),
                );
                if rr.contains(*pos) {
                    if row.cmd == CMD_PREF_FONT_INC {
                        let dec_r =
                            Rect::new(rr.right() - 134, rr.y + 3, 28, rr.height.saturating_sub(6));
                        if dec_r.contains(*pos) {
                            ctx.emit_command(CommandId::new(CMD_PREF_FONT_DEC));
                            return EventOutcome::StopPropagation;
                        }
                    }
                    ctx.emit_command(CommandId::new(row.cmd));
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Dialog,
            "Editor Preferences",
            bounds,
        ))
    }
}

/// Recent documents modal overlay backed by persisted MRU list.
pub struct RecentDocsOverlay {
    pub shared: Rc<RefCell<EditorSharedState>>,
}

impl RecentDocsOverlay {
    fn card_rect(bounds: Rect) -> Rect {
        let w = 440u32.min(bounds.width.saturating_sub(24));
        let h = 360u32.min(bounds.height.saturating_sub(24));
        Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + (bounds.height as i32 - h as i32) / 2,
            w,
            h,
        )
    }
}

impl Component for RecentDocsOverlay {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        true
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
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
        _: NodeInteraction,
        env: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        painter.fill_rect(bounds, c.overlay.scrim);
        let card = Self::card_rect(bounds);
        painter.draw_material_role(card, 16.0, MaterialRole::Popover, ElevationToken::HIGH);
        painter.fill_rounded_rect(
            card,
            16.0,
            if painter.theme().mode() == ThemeMode::Light {
                c.surface.elevated.with_alpha(250)
            } else {
                c.overlay.panel.with_alpha(244)
            },
            Some(c.border.strong),
        );

        painter.draw_text(
            card.x + 20,
            card.y + 16,
            "Recent Documents",
            c.text.primary,
            FontFace::SansBold,
            env.text_base_px + 3.0,
            Some(card.width.saturating_sub(150)),
        );
        let clear_r = Rect::new(card.right() - 138, card.y + 12, 58, 28);
        let close_r = Rect::new(card.right() - 72, card.y + 12, 56, 28);
        painter.fill_rounded_rect(clear_r, 7.0, c.surface.control, Some(c.border.subtle));
        painter.draw_text_centered(clear_r, "Clear", c.text.secondary, FontFace::SansBold, 11.5);
        painter.fill_rounded_rect(close_r, 7.0, c.accent.primary, None);
        painter.draw_text_centered(
            close_r,
            "Close",
            c.accent.foreground,
            FontFace::SansBold,
            11.5,
        );

        let st = self.shared.borrow();
        let items = st.recent.items();
        if items.is_empty() {
            painter.draw_text_centered(
                Rect::new(card.x + 20, card.y + 80, card.width.saturating_sub(40), 120),
                "No recent documents yet.",
                c.text.tertiary,
                FontFace::Sans,
                13.0,
            );
            return;
        }
        let mut y = card.y + 56;
        for (i, p) in items.iter().take(8).enumerate() {
            let rr = Rect::new(card.x + 14, y, card.width.saturating_sub(28), 34);
            let _ = i;
            painter.fill_rounded_rect(rr, 7.0, c.surface.control, Some(c.border.subtle));
            painter.draw_icon(
                Rect::new(rr.x + 10, rr.y + 9, 16, 16),
                IconName::TextFile,
                IconVariant::Outline,
                c.accent.primary,
            );
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("Document");
            let full_str = p.to_string_lossy();
            let avail_w = rr.width.saturating_sub(46);
            let approx_chars = (avail_w as f32 / 6.8).floor().max(12.0) as usize;
            let raw_label = format!("{name}  -  {full_str}");
            let label = truncate_middle(&raw_label, approx_chars);
            painter.push_clip(rr);
            painter.draw_text_vcentered(
                Rect::new(rr.x + 34, rr.y, avail_w, rr.height),
                &label,
                c.text.primary,
                FontFace::Sans,
                11.5,
            );
            painter.restore();
            y += 38;
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::KeyDown {
            keycode: keycode::ESC,
            ..
        } = event
        {
            ctx.emit_command(CommandId::new(CMD_RECENT_CLOSE));
            return EventOutcome::StopPropagation;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let card = Self::card_rect(ctx.bounds);
            let clear_r = Rect::new(card.right() - 138, card.y + 12, 58, 28);
            let close_r = Rect::new(card.right() - 72, card.y + 12, 56, 28);
            if clear_r.contains(*pos) {
                ctx.emit_command(CommandId::new(CMD_RECENT_CLEAR));
                return EventOutcome::StopPropagation;
            }
            if close_r.contains(*pos) || !card.contains(*pos) {
                ctx.emit_command(CommandId::new(CMD_RECENT_CLOSE));
                return EventOutcome::StopPropagation;
            }
            let count = self.shared.borrow().recent.items().len().min(8);
            let mut y = card.y + 56;
            for i in 0..count {
                let rr = Rect::new(card.x + 14, y, card.width.saturating_sub(28), 34);
                if rr.contains(*pos) {
                    ctx.emit_command(CommandId::new(format!("{CMD_OPEN_RECENT_PREFIX}{i}")));
                    return EventOutcome::StopPropagation;
                }
                y += 38;
            }
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Dialog,
            "Recent Documents",
            bounds,
        ))
    }
}

/// Positioned floating context menu for both the editor canvas and document tabs.
pub struct FloatingMenuOverlay {
    pub shared: Rc<RefCell<EditorSharedState>>,
    hovered: Option<usize>,
}

impl FloatingMenuOverlay {
    pub fn new(shared: Rc<RefCell<EditorSharedState>>) -> Self {
        Self {
            shared,
            hovered: None,
        }
    }

    fn entries(kind: ContextMenuKind) -> Vec<(&'static str, Option<&'static str>, &'static str)> {
        match kind {
            ContextMenuKind::Editor => vec![
                ("Cut", Some("Ctrl+X"), CMD_CUT),
                ("Copy", Some("Ctrl+C"), CMD_COPY),
                ("Paste", Some("Ctrl+V"), CMD_PASTE),
                ("Select All", Some("Ctrl+A"), CMD_SELECT_ALL),
                ("Find", Some("Ctrl+F"), CMD_FIND),
                ("Find & Replace", Some("Ctrl+H"), CMD_FIND_REPLACE),
            ],
            ContextMenuKind::Tab(_) => vec![
                ("Close Tab", Some("Ctrl+W"), CMD_CLOSE_TAB),
                ("Close Others", None, CMD_CLOSE_OTHER_TABS),
                ("Close All", None, CMD_CLOSE_ALL_TABS),
                ("Copy File Path", None, CMD_TAB_COPY_PATH),
            ],
        }
    }

    fn menu_rect(bounds: Rect, anchor: Point, count: usize) -> Rect {
        let w = 216u32.min(bounds.width.saturating_sub(16));
        let h = (count as u32) * 32 + 12;
        let x = anchor.x.clamp(
            bounds.x + 8,
            (bounds.right() - w as i32 - 8).max(bounds.x + 8),
        );
        let y = anchor.y.clamp(
            bounds.y + 8,
            (bounds.bottom() - h as i32 - 8).max(bounds.y + 8),
        );
        Rect::new(x, y, w, h)
    }
}

impl Component for FloatingMenuOverlay {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let Some((kind, anchor)) = self.shared.borrow().context_menu else {
            return;
        };
        let c = painter.theme().resolved().colors;
        let items = Self::entries(kind);
        let mr = Self::menu_rect(bounds, anchor, items.len());
        painter.draw_material_role(mr, 12.0, MaterialRole::Popover, ElevationToken::HIGH);
        painter.fill_rounded_rect(
            mr,
            12.0,
            if painter.theme().mode() == ThemeMode::Light {
                c.surface.elevated.with_alpha(252)
            } else {
                c.overlay.panel.with_alpha(248)
            },
            Some(c.border.strong),
        );
        for (i, (label, sc, _)) in items.iter().enumerate() {
            let rr = Rect::new(
                mr.x + 6,
                mr.y + 6 + (i as i32) * 32,
                mr.width.saturating_sub(12),
                28,
            );
            let active = self.hovered == Some(i);
            if active {
                painter.fill_rounded_rect(rr, 7.0, c.accent.primary, None);
            }
            let fg = if active {
                c.accent.foreground
            } else {
                c.text.primary
            };
            painter.draw_text_vcentered(
                Rect::new(rr.x + 10, rr.y, rr.width.saturating_sub(74), rr.height),
                label,
                fg,
                FontFace::Sans,
                12.0,
            );
            if let Some(s) = sc {
                painter.draw_text_vcentered(
                    Rect::new(rr.right() - 68, rr.y, 60, rr.height),
                    s,
                    if active { fg } else { c.text.tertiary },
                    FontFace::Mono,
                    10.0,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let Some((kind, anchor)) = self.shared.borrow().context_menu else {
            return EventOutcome::Ignored;
        };
        let items = Self::entries(kind);
        let mr = Self::menu_rect(ctx.bounds, anchor, items.len());
        match event {
            UiEvent::PointerMove { pos, .. } => {
                let hit = if mr.contains(*pos) {
                    let rel = (pos.y - (mr.y + 6)).max(0) as usize / 32;
                    (rel < items.len()).then_some(rel)
                } else {
                    None
                };
                if hit != self.hovered {
                    self.hovered = hit;
                    ctx.request_repaint();
                }
                EventOutcome::Handled
            }
            UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } => {
                if mr.contains(*pos) {
                    let rel = (pos.y - (mr.y + 6)).max(0) as usize / 32;
                    if let Some((_, _, cmd)) = items.get(rel) {
                        ctx.emit_command(CommandId::new(*cmd));
                        return EventOutcome::StopPropagation;
                    }
                }
                self.shared.borrow_mut().context_menu = None;
                ctx.emit_command(CommandId::new("ui.sync"));
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::ESC,
                ..
            } => {
                self.shared.borrow_mut().context_menu = None;
                ctx.emit_command(CommandId::new("ui.sync"));
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Menu,
            "Context Menu",
            bounds,
        ))
    }
}

fn truncate_middle(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return text.to_owned();
    }
    let head = max_chars / 2 - 1;
    let tail = max_chars - head - 3;
    let mut out = String::with_capacity(max_chars);
    for ch in &chars[..head] {
        out.push(*ch);
    }
    out.push_str("...");
    for ch in &chars[chars.len() - tail..] {
        out.push(*ch);
    }
    out
}
