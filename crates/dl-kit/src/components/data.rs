// SPDX-License-Identifier: MIT OR Apache-2.0
//! Data presentation components: virtualized `ListViewComponent`, `ListItemComponent`,
//! sortable `DataTableComponent`, `TreeViewComponent`, `TimelineComponent`,
//! `EmptyStateComponent`, `SkeletonComponent`, `ProgressBarComponent`, and `SpinnerComponent`.

use std::any::Any;

use dl_core::Rect;
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::data::{SelectionModel, SortOrder, TableColumn, TimelineItem, TreeRow};
use crate::icon_system::{IconName, IconVariant};
use crate::layout::ScrollState;
use crate::runtime::event::{EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::tokens::RadiusScale;

/// Key/value list row component.
pub struct ListItemComponent {
    pub title: String,
    pub value: String,
    pub selected: bool,
}

impl ListItemComponent {
    pub fn new(title: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            value: value.into(),
            selected: false,
        }
    }
}

impl Component for ListItemComponent {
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
        let lt = env.resolved_theme().recipes.list_table;
        MeasureResult::new(
            constraints.max_w,
            env.min_hit_target().max(lt.row_height_px),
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
        let lt = theme.recipes().list_table;
        let bg = if self.selected {
            theme.resolved().colors.accent.primary.with_alpha(52)
        } else {
            theme.control_bg()
        };
        painter.fill_rounded_rect(
            bounds,
            theme.resolved().radii.control,
            bg,
            Some(theme.divider()),
        );
        let key_w = (bounds.width * 36 / 100).clamp(96, 180);
        let pad_x = lt.cell_pad_x_px as i32;
        painter.draw_text_vcentered(
            Rect::new(bounds.x + pad_x, bounds.y, key_w, bounds.height),
            &self.title,
            theme.resolved().colors.text.secondary,
            FontFace::SansBold,
            env.text_base_px,
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 22 + key_w as i32,
                bounds.y,
                bounds.width.saturating_sub(key_w + 36),
                bounds.height,
            ),
            &self.value,
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::ListItem, &self.title, bounds);
        n.value_text = Some(self.value.clone());
        n.checked = Some(self.selected);
        Some(n)
    }
}

/// Virtualized list rendering only visible items (scales cleanly to 10,000+ rows).
pub struct ListViewComponent {
    pub items: Vec<(String, String)>,
    pub row_height: u32,
    pub scroll: ScrollState,
    pub selection: SelectionModel,
    pub last_rendered_count: std::cell::Cell<usize>,
    pub on_activate: Option<Box<dyn FnMut(usize)>>,
}

impl ListViewComponent {
    pub fn new(items: Vec<(String, String)>, row_height: u32) -> Self {
        Self {
            items,
            row_height: row_height.max(28),
            scroll: ScrollState::default(),
            selection: SelectionModel::default(),
            last_rendered_count: std::cell::Cell::new(0),
            on_activate: None,
        }
    }

    fn effective_row_height(&self, env: &Environment) -> u32 {
        let lt = env.resolved_theme().recipes.list_table;
        self.row_height
            .max(lt.row_height_px.min(self.row_height.max(36)))
    }
}

impl Component for ListViewComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clips_children(&self) -> bool {
        true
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
        let row_h = self.effective_row_height(env);
        self.scroll.content_len_px = self.items.len() as u32 * row_h;
        let h = self
            .scroll
            .content_len_px
            .min(constraints.max_h)
            .max(constraints.min_h);
        self.scroll.viewport_len_px = h;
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
        let row_h = self.effective_row_height(env);
        let pad_x = theme.recipes().list_table.cell_pad_x_px as i32;
        let mut sc = self.scroll;
        sc.viewport_len_px = bounds.height;
        sc.content_len_px = self.items.len() as u32 * row_h;
        let range = sc.visible_range(self.items.len(), row_h, 1);
        self.last_rendered_count.set(range.len());
        for idx in range {
            let (ref title, ref subtitle) = self.items[idx];
            let y = bounds.y + (idx as u32 * row_h) as i32 - sc.offset_px as i32;
            let row = Rect::new(bounds.x, y, bounds.width, row_h.saturating_sub(2));
            let bg = if self.selection.contains(idx) {
                theme.resolved().colors.accent.primary.with_alpha(58)
            } else {
                theme.control_bg()
            };
            painter.fill_rounded_rect(
                row,
                theme.resolved().radii.control,
                bg,
                Some(theme.divider()),
            );
            painter.draw_text_vcentered(
                Rect::new(row.x + pad_x, row.y, row.width * 4 / 10, row.height),
                title,
                theme.resolved().colors.text.primary,
                FontFace::SansBold,
                env.text_base_px,
            );
            painter.draw_text_vcentered(
                Rect::new(
                    row.x + pad_x + (row.width * 4 / 10) as i32,
                    row.y,
                    row.width * 55 / 100,
                    row.height,
                ),
                subtitle,
                theme.resolved().colors.text.secondary,
                FontFace::Sans,
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let row_h = self.effective_row_height(ctx.env);
        match event {
            UiEvent::Scroll { dy, .. } => {
                self.scroll.content_len_px = self.items.len() as u32 * row_h;
                self.scroll.viewport_len_px = ctx.bounds.height;
                self.scroll.scroll_by(dy.round() as i32);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                let idx = ((pos.y - ctx.bounds.y + self.scroll.offset_px as i32).max(0) as u32
                    / row_h) as usize;
                if idx < self.items.len() {
                    self.selection.select_single(idx);
                    if let Some(cb) = &mut self.on_activate {
                        cb(idx);
                    }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::List, "List", bounds);
        n.value_text = Some(format!("{} items", self.items.len()));
        Some(n)
    }
}

/// Sortable, selectable data table component.
pub struct DataTableComponent {
    pub columns: Vec<TableColumn>,
    pub rows: Vec<Vec<String>>,
    pub sort: Option<(usize, SortOrder)>,
    pub selection: SelectionModel,
    pub on_sort: Option<Box<dyn FnMut(usize, SortOrder)>>,
}

impl DataTableComponent {
    /// Resolves responsive column widths within `avail_w`: scales down
    /// proportionally when narrower than preferred totals, and expands the
    /// final column when wider so wide/ultrawide tables stay balanced.
    fn resolve_col_widths(&self, avail_w: u32) -> Vec<u32> {
        let count = self.columns.len();
        if count == 0 {
            return Vec::new();
        }
        let total_pref: u32 = self.columns.iter().map(|c| c.width_px.max(36)).sum();
        if avail_w == 0 || total_pref == 0 {
            return self.columns.iter().map(|c| c.width_px.max(36)).collect();
        }
        if total_pref > avail_w {
            let mut used = 0u32;
            self.columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    if i + 1 == count {
                        avail_w.saturating_sub(used).max(24)
                    } else {
                        let w = ((c.width_px.max(36) as u64 * avail_w as u64) / total_pref as u64)
                            .max(32) as u32;
                        let clamped = w.min(avail_w.saturating_sub(used));
                        used = used.saturating_add(clamped);
                        clamped
                    }
                })
                .collect()
        } else {
            let extra = avail_w.saturating_sub(total_pref);
            self.columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let base = c.width_px.max(36);
                    if i + 1 == count {
                        base.saturating_add(extra)
                    } else {
                        base
                    }
                })
                .collect()
        }
    }
}

impl Component for DataTableComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clips_children(&self) -> bool {
        true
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
        let lt = env.resolved_theme().recipes.list_table;
        let h = lt.header_height_px + self.rows.len() as u32 * lt.row_height_px.min(36);
        MeasureResult::new(constraints.max_w, h.min(constraints.max_h))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let lt = theme.recipes().list_table;
        let hdr_h = lt.header_height_px.min(34);
        let row_h = lt.row_height_px.min(36);
        let pad_x = lt.cell_pad_x_px.min(12) as i32;
        let inner_w = bounds.width.saturating_sub((pad_x * 2).max(0) as u32);
        let widths = self.resolve_col_widths(inner_w);
        let hdr = Rect::new(bounds.x, bounds.y, bounds.width, hdr_h);
        painter.fill_rounded_rect(
            hdr,
            theme.resolved().radii.control,
            theme.control_hover(),
            Some(theme.divider()),
        );
        let mut x = hdr.x + pad_x;
        for (ci, col) in self.columns.iter().enumerate() {
            let cw = widths.get(ci).copied().unwrap_or(col.width_px);
            let label = match self.sort {
                Some((sc, SortOrder::Ascending)) if sc == ci => format!("{} ^", col.title),
                Some((sc, SortOrder::Descending)) if sc == ci => format!("{} v", col.title),
                _ => col.title.clone(),
            };
            painter.draw_text_vcentered(
                Rect::new(x, hdr.y, cw, hdr.height),
                &label,
                theme.resolved().colors.text.secondary,
                FontFace::SansBold,
                11.5,
            );
            x += cw as i32;
        }
        for (ri, row) in self.rows.iter().enumerate() {
            let y = hdr.bottom() + ri as i32 * row_h as i32;
            if y > bounds.bottom() {
                break;
            }
            let rr = Rect::new(bounds.x, y, bounds.width, row_h.saturating_sub(2));
            if self.selection.contains(ri) {
                painter.fill_rounded_rect(
                    rr,
                    6.0,
                    theme.resolved().colors.accent.primary.with_alpha(52),
                    None,
                );
            }
            let mut rx = rr.x + pad_x;
            for (ci, col) in self.columns.iter().enumerate() {
                let cw = widths.get(ci).copied().unwrap_or(col.width_px);
                if let Some(cell) = row.get(ci) {
                    painter.draw_text_vcentered(
                        Rect::new(rx, rr.y, cw, rr.height),
                        cell,
                        theme.resolved().colors.text.primary,
                        FontFace::Sans,
                        (env.text_base_px - 0.5).max(11.0),
                    );
                }
                rx += cw as i32;
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let lt = ctx.env.resolved_theme().recipes.list_table;
            let hdr_h = lt.header_height_px.min(34) as i32;
            let row_h = lt.row_height_px.min(36) as i32;
            let pad_x = lt.cell_pad_x_px.min(12) as i32;
            let inner_w = ctx.bounds.width.saturating_sub((pad_x * 2).max(0) as u32);
            let widths = self.resolve_col_widths(inner_w);
            if pos.y < ctx.bounds.y + hdr_h {
                let mut x = ctx.bounds.x + pad_x;
                for (ci, col) in self.columns.iter().enumerate() {
                    let cw = widths.get(ci).copied().unwrap_or(col.width_px);
                    if pos.x >= x && pos.x < x + cw as i32 {
                        let next_order = match self.sort {
                            Some((sc, SortOrder::Ascending)) if sc == ci => SortOrder::Descending,
                            _ => SortOrder::Ascending,
                        };
                        self.sort = Some((ci, next_order));
                        if let Some(cb) = &mut self.on_sort {
                            cb(ci, next_order);
                        }
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                    x += cw as i32;
                }
            } else {
                let ri = ((pos.y - ctx.bounds.y - hdr_h).max(0) / row_h) as usize;
                if ri < self.rows.len() {
                    self.selection.select_single(ri);
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Table,
            "Data Table",
            bounds,
        ))
    }
}

/// Interactive collapsible tree view component.
pub struct TreeViewComponent {
    pub rows: Vec<TreeRow>,
    pub selected_id: Option<u64>,
}

impl Component for TreeViewComponent {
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
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(
            constraints.max_w,
            (self.rows.len() as u32 * 30).min(constraints.max_h),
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
        for (i, row) in self.rows.iter().enumerate() {
            let y = bounds.y + i as i32 * 30;
            if y > bounds.bottom() {
                break;
            }
            let indent = (row.depth as i32) * 18;
            if self.selected_id == Some(row.id) {
                painter.fill_rounded_rect(
                    Rect::new(bounds.x, y, bounds.width, 28),
                    6.0,
                    theme.resolved().colors.accent.primary.with_alpha(54),
                    None,
                );
            }
            if row.has_children {
                painter.draw_icon(
                    Rect::new(bounds.x + indent + 4, y + 8, 12, 12),
                    if row.expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    IconVariant::Outline,
                    theme.resolved().colors.text.secondary,
                );
            }
            painter.draw_text_vcentered(
                Rect::new(
                    bounds.x + indent + 22,
                    y,
                    bounds.width.saturating_sub((indent + 28) as u32),
                    28,
                ),
                &row.label,
                theme.resolved().colors.text.primary,
                FontFace::Sans,
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let idx = ((pos.y - ctx.bounds.y).max(0) / 30) as usize;
            if let Some(row) = self.rows.get_mut(idx) {
                if row.has_children {
                    row.expanded = !row.expanded;
                }
                self.selected_id = Some(row.id);
                ctx.request_repaint();
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::List, "Tree View", bounds);
        n.value_text = Some(format!("{} rows", self.rows.len()));
        Some(n)
    }
}

/// Chronological event timeline component.
pub struct TimelineComponent {
    pub items: Vec<TimelineItem>,
}

impl Component for TimelineComponent {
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
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, self.items.len() as u32 * 48)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        for (i, it) in self.items.iter().enumerate() {
            let y = bounds.y + i as i32 * 48;
            painter.fill_rounded_rect(
                Rect::new(bounds.x + 8, y + 10, 10, 10),
                5.0,
                theme.resolved().colors.accent.primary,
                None,
            );
            if i + 1 < self.items.len() {
                painter.fill_rect(Rect::new(bounds.x + 12, y + 22, 2, 32), theme.divider());
            }
            painter.draw_text(
                bounds.x + 28,
                y + 4,
                &it.title,
                theme.resolved().colors.text.primary,
                FontFace::SansBold,
                env.text_base_px,
                Some(bounds.width.saturating_sub(110)),
            );
            painter.draw_text(
                bounds.x + 28,
                y + 24,
                &it.detail,
                theme.resolved().colors.text.secondary,
                FontFace::Sans,
                11.5,
                Some(bounds.width.saturating_sub(40)),
            );
            painter.draw_text(
                bounds.right() - 78,
                y + 4,
                &it.timestamp,
                theme.resolved().colors.text.tertiary,
                FontFace::Mono,
                10.5,
                Some(72),
            );
        }
    }
}

/// Empty-state placeholder card.
pub struct EmptyStateComponent {
    pub icon: IconName,
    pub title: String,
    pub subtitle: String,
}

impl Component for EmptyStateComponent {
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
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, 120)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let sv = painter.theme().recipes().state_view;
        let ic = sv.icon_size_px;
        let cx = bounds.x + bounds.width as i32 / 2;
        painter.draw_icon(
            Rect::new(cx - ic as i32 / 2, bounds.y + 16, ic, ic),
            self.icon,
            IconVariant::Outline,
            painter.theme().resolved().colors.text.tertiary,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x, bounds.y + 60, bounds.width, 24),
            &self.title,
            painter.theme().resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px + 1.0,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x, bounds.y + 84, bounds.width, 22),
            &self.subtitle,
            painter.theme().resolved().colors.text.secondary,
            FontFace::Sans,
            12.0,
        );
    }
}

/// Loading skeleton shimmer placeholder.
pub struct SkeletonComponent {
    pub height_px: u32,
}

impl Component for SkeletonComponent {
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
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, self.height_px.max(12))
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        painter.fill_rounded_rect(
            bounds,
            RadiusScale::DEFAULT.xs,
            painter.theme().control_hover(),
            None,
        );
    }
}

/// Linear progress bar component (`0.0..=1.0`).
pub struct ProgressBarComponent {
    pub label: String,
    pub fraction: f32,
    pub color: Option<dl_core::ColorRgba>,
}

impl ProgressBarComponent {
    pub fn new(label: impl Into<String>, fraction: f32) -> Self {
        Self {
            label: label.into(),
            fraction: fraction.clamp(0.0, 1.0),
            color: None,
        }
    }
}

impl Component for ProgressBarComponent {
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
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, 10)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let r = bounds.height as f32 * 0.5;
        painter.fill_rounded_rect(
            bounds,
            r,
            theme.track_off(),
            Some(theme.resolved().colors.border.subtle.with_alpha(96)),
        );
        let fw = (bounds.width as f32 * self.fraction.clamp(0.0, 1.0)).round() as u32;
        if fw > 0 {
            let fill = self.color.unwrap_or(theme.resolved().colors.accent.primary);
            painter.fill_rounded_gradient_glass(
                Rect::new(bounds.x, bounds.y, fw, bounds.height),
                r,
                fill.scale_brightness(1.09),
                fill.scale_brightness(0.92),
                None,
                Some(dl_design::NeutralPalette::WHITE.with_alpha(92)),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::ProgressBar, &self.label, bounds);
        n.value_text = Some(format!("{}%", (self.fraction * 100.0).round() as u32));
        Some(n)
    }
}

/// Indeterminate circular spinner rendered via `Painter::draw_arc_ring`.
pub struct SpinnerComponent {
    pub phase_rad: f32,
    pub radius_px: f32,
}

impl Default for SpinnerComponent {
    fn default() -> Self {
        Self {
            phase_rad: 0.0,
            radius_px: 12.0,
        }
    }
}

impl Component for SpinnerComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        _: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let d = (self.radius_px * 2.0 + 6.0).ceil() as u32;
        MeasureResult::new(d, d)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let center = dl_core::Point {
            x: bounds.x + bounds.width as i32 / 2,
            y: bounds.y + bounds.height as i32 / 2,
        };
        painter.draw_arc_ring(
            center,
            self.radius_px,
            2.5,
            0.0,
            std::f32::consts::TAU,
            painter.theme().track_off(),
        );
        painter.draw_arc_ring(
            center,
            self.radius_px,
            2.5,
            self.phase_rad,
            std::f32::consts::PI * 0.9,
            painter.theme().resolved().colors.accent.primary,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::ProgressBar, "Loading", bounds);
        n.value_text = Some("busy".into());
        Some(n)
    }
}

/// Centered loading placeholder combining an animated spinner ring with a status label.
pub struct LoadingStateComponent {
    pub message: String,
    pub phase_rad: f32,
}

impl LoadingStateComponent {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            phase_rad: 0.0,
        }
    }
}

impl Component for LoadingStateComponent {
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
        let sv = env.resolved_theme().recipes.state_view;
        MeasureResult::new(
            constraints.max_w.min(280).max(constraints.min_w),
            constraints.min_h.max(sv.padding_px.saturating_mul(2) + 56),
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
        let cx = bounds.x + bounds.width as i32 / 2;
        let cy = bounds.y + bounds.height as i32 / 2 - 12;
        let center = dl_core::Point { x: cx, y: cy };
        painter.draw_arc_ring(
            center,
            14.0,
            2.5,
            0.0,
            std::f32::consts::TAU,
            theme.track_off(),
        );
        painter.draw_arc_ring(
            center,
            14.0,
            2.5,
            self.phase_rad,
            std::f32::consts::PI * 0.9,
            theme.resolved().colors.accent.primary,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 12, cy + 20, bounds.width.saturating_sub(24), 24),
            &self.message,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            env.text_base_px,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::ProgressBar, &self.message, bounds);
        n.live = crate::a11y::LiveRegion::Polite;
        Some(n)
    }
}

/// Recoverable error presentation view with icon, message, and optional Retry command.
pub struct ErrorStateComponent {
    pub title: String,
    pub detail: String,
    pub retry_label: String,
    pub retry_command: Option<crate::runtime::command::CommandId>,
    pub on_retry: Option<Box<dyn FnMut()>>,
}

impl ErrorStateComponent {
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            retry_label: "Retry".into(),
            retry_command: None,
            on_retry: None,
        }
    }

    pub fn retry_command(mut self, cmd: impl Into<crate::runtime::command::CommandId>) -> Self {
        self.retry_command = Some(cmd.into());
        self
    }

    fn retry_rect(&self, bounds: Rect, env: &Environment) -> Rect {
        let w = 112u32;
        let h = env.min_hit_target().max(36);
        Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + 84,
            w,
            h,
        )
    }
}

impl Component for ErrorStateComponent {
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
        let sv = env.resolved_theme().recipes.state_view;
        MeasureResult::new(
            constraints.max_w.min(340).max(constraints.min_w),
            constraints.min_h.max(sv.padding_px.saturating_mul(2) + 92),
        )
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(
            bounds,
            RadiusScale::DEFAULT.card,
            theme.control_bg(),
            Some(dl_design::StatusPalette::ERROR.with_alpha(120)),
        );
        painter.draw_icon(
            Rect::new(
                bounds.x + (bounds.width as i32 - 24) / 2,
                bounds.y + 12,
                24,
                24,
            ),
            IconName::Warning,
            IconVariant::Outline,
            theme.resolved().colors.status.error,
        );
        painter.draw_text_centered(
            Rect::new(
                bounds.x + 12,
                bounds.y + 40,
                bounds.width.saturating_sub(24),
                20,
            ),
            &self.title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px + 1.0,
        );
        painter.draw_text_centered(
            Rect::new(
                bounds.x + 12,
                bounds.y + 60,
                bounds.width.saturating_sub(24),
                20,
            ),
            &self.detail,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            env.text_base_px - 1.0,
        );
        if self.retry_command.is_some() || self.on_retry.is_some() {
            let rr = self.retry_rect(bounds, env);
            let bg = if state.pressed {
                theme
                    .resolved()
                    .colors
                    .accent
                    .primary
                    .scale_brightness(0.84)
            } else {
                theme.resolved().colors.accent.primary
            };
            painter.fill_rounded_rect(rr, RadiusScale::DEFAULT.control, bg, None);
            painter.draw_text_centered(
                rr,
                &self.retry_label,
                dl_design::adaptive_ink(bg),
                FontFace::SansBold,
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let trigger = match event {
            UiEvent::PointerDown {
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { .. } => true,
            UiEvent::KeyDown { keycode, .. } => matches!(
                *keycode,
                crate::runtime::event::keycode::ENTER | crate::runtime::event::keycode::SPACE
            ),
            _ => false,
        };
        if trigger && (self.retry_command.is_some() || self.on_retry.is_some()) {
            if let Some(cmd) = &self.retry_command {
                ctx.emit_command(cmd.clone());
            }
            if let Some(cb) = &mut self.on_retry {
                cb();
            }
            ctx.request_repaint();
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Card,
            format!("Error: {} - {}", self.title, self.detail),
            bounds,
        );
        n.live = crate::a11y::LiveRegion::Assertive;
        n.focused = state.focused;
        Some(n)
    }
}

/// Interactive 7-column monthly calendar grid with leap-year handling, month stepping,
/// and pointer/touch/keyboard day selection.
pub struct CalendarGridComponent {
    pub year: u16,
    pub month: u8,
    pub selected_day: u8,
    pub on_select: Option<Box<dyn FnMut(u16, u8, u8)>>,
}

impl CalendarGridComponent {
    pub fn new(year: u16, month: u8, selected_day: u8) -> Self {
        let m = month.clamp(1, 12);
        let max_d = Self::days_in_month(year, m);
        Self {
            year,
            month: m,
            selected_day: selected_day.clamp(1, max_d),
            on_select: None,
        }
    }

    pub fn is_leap_year(year: u16) -> bool {
        (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
    }

    pub fn days_in_month(year: u16, month: u8) -> u8 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if Self::is_leap_year(year) {
                    29
                } else {
                    28
                }
            }
            _ => 30,
        }
    }

    pub fn step_month(&mut self, delta: i32) {
        let total = self.year as i32 * 12 + (self.month as i32 - 1) + delta;
        let next_y = (total.div_euclid(12)).clamp(1970, 9999) as u16;
        let next_m = (total.rem_euclid(12) + 1) as u8;
        self.year = next_y;
        self.month = next_m;
        self.selected_day = self.selected_day.min(Self::days_in_month(next_y, next_m));
    }

    fn first_weekday_sun0(year: u16, month: u8) -> usize {
        // Sakamoto's algorithm (0 = Sunday .. 6 = Saturday).
        const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let mut y = year as i32;
        let m = month as i32;
        if m < 3 {
            y -= 1;
        }
        ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + 1) % 7) as usize
    }
}

impl Component for CalendarGridComponent {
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
        MeasureResult::new(constraints.max_w.clamp(210, 280), 236)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(
            bounds,
            RadiusScale::DEFAULT.card,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let hdr = format!("<   {:04}-{:02}   >", self.year, self.month);
        painter.draw_text_centered(
            Rect::new(bounds.x, bounds.y + 6, bounds.width, 28),
            &hdr,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
        let cell_w = (bounds.width.saturating_sub(16) / 7).max(24) as i32;
        let days_hdr = ["S", "M", "T", "W", "T", "F", "S"];
        for (i, d) in days_hdr.iter().enumerate() {
            painter.draw_text_centered(
                Rect::new(
                    bounds.x + 8 + i as i32 * cell_w,
                    bounds.y + 36,
                    cell_w as u32,
                    20,
                ),
                d,
                theme.resolved().colors.text.tertiary,
                FontFace::SansBold,
                11.0,
            );
        }
        let start_col = Self::first_weekday_sun0(self.year, self.month);
        let total_days = Self::days_in_month(self.year, self.month);
        for day in 1..=total_days {
            let slot = start_col + (day as usize - 1);
            let col = (slot % 7) as i32;
            let row = (slot / 7) as i32;
            let r = Rect::new(
                bounds.x + 8 + col * cell_w,
                bounds.y + 60 + row * 28,
                cell_w as u32 - 2,
                26,
            );
            if day == self.selected_day {
                painter.fill_rounded_rect(r, 6.0, theme.resolved().colors.accent.primary, None);
                painter.draw_text_centered(
                    r,
                    &day.to_string(),
                    theme.resolved().colors.accent.foreground,
                    FontFace::SansBold,
                    12.0,
                );
            } else {
                painter.draw_text_centered(
                    r,
                    &day.to_string(),
                    theme.resolved().colors.text.primary,
                    FontFace::Sans,
                    12.0,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let mut changed = false;
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                if pos.y <= ctx.bounds.y + 36 {
                    if pos.x < ctx.bounds.x + ctx.bounds.width as i32 / 2 {
                        self.step_month(-1);
                    } else {
                        self.step_month(1);
                    }
                    changed = true;
                } else {
                    let cell_w = (ctx.bounds.width.saturating_sub(16) / 7).max(24) as i32;
                    let col = ((pos.x - ctx.bounds.x - 8).max(0) / cell_w).min(6) as usize;
                    let row = ((pos.y - ctx.bounds.y - 60).max(0) / 28) as usize;
                    let slot = row * 7 + col;
                    let start_col = Self::first_weekday_sun0(self.year, self.month);
                    let max_d = Self::days_in_month(self.year, self.month) as usize;
                    if slot >= start_col && slot - start_col < max_d {
                        self.selected_day = (slot - start_col + 1) as u8;
                        changed = true;
                    }
                }
            }
            UiEvent::KeyDown { keycode, .. } => {
                use crate::runtime::event::keycode as kc;
                let max_d = Self::days_in_month(self.year, self.month);
                match *keycode {
                    kc::RIGHT => {
                        self.selected_day = (self.selected_day + 1).min(max_d);
                        changed = true;
                    }
                    kc::LEFT => {
                        self.selected_day = self.selected_day.saturating_sub(1).max(1);
                        changed = true;
                    }
                    kc::DOWN => {
                        self.selected_day = (self.selected_day + 7).min(max_d);
                        changed = true;
                    }
                    kc::UP => {
                        self.selected_day = self.selected_day.saturating_sub(7).max(1);
                        changed = true;
                    }
                    kc::PAGE_DOWN => {
                        self.step_month(1);
                        changed = true;
                    }
                    kc::PAGE_UP => {
                        self.step_month(-1);
                        changed = true;
                    }
                    _ => return EventOutcome::Ignored,
                }
            }
            _ => return EventOutcome::Ignored,
        }
        if changed {
            if let Some(cb) = &mut self.on_select {
                cb(self.year, self.month, self.selected_day);
            }
            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Card,
            format!(
                "Calendar {:04}-{:02}-{:02}",
                self.year, self.month, self.selected_day
            ),
            bounds,
        );
        n.focused = state.focused;
        n.value_text = Some(format!(
            "{:04}-{:02}-{:02}",
            self.year, self.month, self.selected_day
        ));
        Some(n)
    }
}

/// Compact historical sparkline graph rendering normalized `0.0..=1.0` samples
/// using shared DLDesign palette tokens (used by `dl-monitor` and dashboards).
pub struct SparklineComponent {
    pub label: String,
    pub samples: Vec<f32>,
    pub color: Option<dl_core::ColorRgba>,
    pub height_px: u32,
}

impl SparklineComponent {
    pub fn new(label: impl Into<String>, samples: Vec<f32>) -> Self {
        Self {
            label: label.into(),
            samples,
            color: None,
            height_px: 44,
        }
    }

    pub fn latest_pct(&self) -> Option<u8> {
        self.samples
            .last()
            .map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as u8)
    }
}

impl Component for SparklineComponent {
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
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, self.height_px.max(24))
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let tint = self.color.unwrap_or(theme.resolved().colors.accent.primary);
        painter.fill_rounded_rect(
            bounds,
            8.0,
            theme.track_off().with_alpha(90),
            Some(theme.divider()),
        );
        if self.samples.is_empty() || bounds.width <= 8 || bounds.height <= 8 {
            return;
        }
        let inner_w = bounds.width.saturating_sub(8) as usize;
        let inner_h = bounds.height.saturating_sub(8) as f32;
        let count = self.samples.len();
        let bar_w = (inner_w as f32 / count as f32).max(2.0);
        for (i, raw) in self.samples.iter().enumerate() {
            let frac = raw.clamp(0.0, 1.0);
            let h = (frac * inner_h).round().max(2.0) as u32;
            let x = bounds.x + 4 + (i as f32 * bar_w).floor() as i32;
            let y = bounds.bottom() - 4 - h as i32;
            let w = (bar_w.floor() as u32).saturating_sub(1).max(1);
            if x + w as i32 > bounds.right() - 2 {
                break;
            }
            painter.fill_rounded_rect(Rect::new(x, y, w, h), 1.5, tint.with_alpha(190), None);
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::ProgressBar, &self.label, bounds);
        n.value_text = Some(
            self.latest_pct()
                .map(|p| format!("{p}% ({} samples)", self.samples.len()))
                .unwrap_or_else(|| "no samples".into()),
        );
        Some(n)
    }
}
