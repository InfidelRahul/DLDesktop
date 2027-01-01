// SPDX-License-Identifier: MIT OR Apache-2.0
//! Container & layout components driving two-pass `solve_stack`, `solve_grid`,
//! clipping, scrolling, split dividers, accordion collapse, and aspect-ratio fitting.

use std::any::Any;

use dl_core::{Point, Rect};
use dl_graphics::MaterialClass;
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{IconName, IconVariant};
use crate::layout::{aspect_ratio_fit, split_view, Axis, InsetsPx, ScrollState};
use crate::runtime::event::{EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{
    solve_grid, solve_stack, CrossAlign, LayoutConstraints, LayoutPriority, LengthSpec, MainAlign,
    MeasureResult, StackChildSpec,
};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::tokens::{ElevationToken, RadiusScale};

/// Surface / Card / Panel / GroupBox container with optional Horizon Glass material.
pub struct SurfaceComponent {
    pub radius: f32,
    pub padding: InsetsPx,
    pub material: Option<MaterialClass>,
    pub elevation: ElevationToken,
    pub title: Option<String>,
    pub a11y_label: Option<String>,
    pub role: A11yRole,
}

impl SurfaceComponent {
    pub fn card() -> Self {
        let recipe = dl_design::MaterialRecipe::for_role(dl_design::MaterialRole::Card);
        Self {
            radius: recipe.radius_px,
            padding: InsetsPx::all(recipe.default_padding_px),
            material: Some(recipe.role.graphics_class()),
            elevation: recipe.elevation,
            title: None,
            a11y_label: None,
            role: A11yRole::Card,
        }
    }

    pub fn panel() -> Self {
        let recipe = dl_design::MaterialRecipe::for_role(dl_design::MaterialRole::Panel);
        Self {
            radius: recipe.radius_px,
            padding: InsetsPx::all(recipe.default_padding_px),
            material: Some(recipe.role.graphics_class()),
            elevation: recipe.elevation,
            title: None,
            a11y_label: None,
            role: A11yRole::Card,
        }
    }

    pub fn group(title: impl Into<String>) -> Self {
        Self {
            radius: RadiusScale::DEFAULT.card,
            padding: InsetsPx::all(14),
            material: None,
            elevation: ElevationToken::NONE,
            title: Some(title.into()),
            a11y_label: None,
            role: A11yRole::Card,
        }
    }

    /// Attaches a semantic accessibility role and label without adding visual header chrome.
    pub fn a11y(mut self, role: A11yRole, label: impl Into<String>) -> Self {
        self.role = role;
        self.a11y_label = Some(label.into());
        self
    }
}

impl Component for SurfaceComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let title_h = if self.title.is_some() { 26 } else { 0 };
        let cw = children.iter().map(|c| c.size.width).max().unwrap_or(0);
        let ch: u32 = children.iter().map(|c| c.size.height).max().unwrap_or(0);
        let sz = constraints.clamp(
            cw + self.padding.left + self.padding.right,
            ch + self.padding.top + self.padding.bottom + title_h,
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let title_h = if self.title.is_some() { 26 } else { 0 };
        let inner = self.padding.apply(Rect::new(
            bounds.x,
            bounds.y + title_h,
            bounds.width,
            bounds.height.saturating_sub(title_h as u32),
        ));
        vec![inner; children.len()]
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        if let Some(mat) = self.material {
            painter.draw_material(bounds, self.radius, mat, self.elevation);
        } else {
            painter.fill_rounded_rect(
                bounds,
                self.radius,
                painter.theme().control_bg(),
                Some(painter.theme().divider()),
            );
        }
        if let Some(t) = &self.title {
            painter.draw_text(
                bounds.x + self.padding.left as i32,
                bounds.y + 8,
                t,
                painter.theme().resolved().colors.text.secondary,
                FontFace::SansBold,
                12.0,
                Some(bounds.width.saturating_sub(24)),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        self.title
            .as_ref()
            .or(self.a11y_label.as_ref())
            .map(|t| A11yNode::new(id.raw(), self.role, t, bounds))
    }
}

/// Flex-capable Row / Column stack container backed by `solve_stack`.
pub struct StackComponent {
    pub axis: Axis,
    pub gap: u32,
    pub padding: InsetsPx,
    pub main_align: MainAlign,
    pub cross_align: CrossAlign,
    pub child_specs: Vec<LengthSpec>,
    pub respect_safe_area: bool,
    pub a11y: Option<(A11yRole, String)>,
}

impl StackComponent {
    pub fn row(gap: u32) -> Self {
        Self {
            axis: Axis::Horizontal,
            gap,
            padding: InsetsPx::ZERO,
            main_align: MainAlign::Start,
            cross_align: CrossAlign::Center,
            child_specs: Vec::new(),
            respect_safe_area: false,
            a11y: None,
        }
    }

    pub fn column(gap: u32) -> Self {
        Self {
            axis: Axis::Vertical,
            gap,
            padding: InsetsPx::ZERO,
            main_align: MainAlign::Start,
            cross_align: CrossAlign::Stretch,
            child_specs: Vec::new(),
            respect_safe_area: false,
            a11y: None,
        }
    }

    /// Attaches a semantic accessibility role and label to this layout container.
    pub fn a11y(mut self, role: A11yRole, label: impl Into<String>) -> Self {
        self.a11y = Some((role, label.into()));
        self
    }

    pub fn padding(mut self, p: InsetsPx) -> Self {
        self.padding = p;
        self
    }

    pub fn align(mut self, main: MainAlign, cross: CrossAlign) -> Self {
        self.main_align = main;
        self.cross_align = cross;
        self
    }

    pub fn specs(mut self, specs: Vec<LengthSpec>) -> Self {
        self.child_specs = specs;
        self
    }
}

impl Component for StackComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let pad = if self.respect_safe_area {
            InsetsPx {
                top: self.padding.top + env.safe_area.top,
                right: self.padding.right + env.safe_area.right,
                bottom: self.padding.bottom + env.safe_area.bottom,
                left: self.padding.left + env.safe_area.left,
            }
        } else {
            self.padding
        };
        let total_gap = self
            .gap
            .saturating_mul(children.len().saturating_sub(1) as u32);
        let (cw, ch) = match self.axis {
            Axis::Horizontal => (
                children
                    .iter()
                    .map(|c| c.size.width)
                    .sum::<u32>()
                    .saturating_add(total_gap),
                children.iter().map(|c| c.size.height).max().unwrap_or(0),
            ),
            Axis::Vertical => (
                children.iter().map(|c| c.size.width).max().unwrap_or(0),
                children
                    .iter()
                    .map(|c| c.size.height)
                    .sum::<u32>()
                    .saturating_add(total_gap),
            ),
        };
        let sz = constraints.clamp(cw + pad.left + pad.right, ch + pad.top + pad.bottom);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let pad = if self.respect_safe_area {
            InsetsPx {
                top: self.padding.top + env.safe_area.top,
                right: self.padding.right + env.safe_area.right,
                bottom: self.padding.bottom + env.safe_area.bottom,
                left: self.padding.left + env.safe_area.left,
            }
        } else {
            self.padding
        };
        let inner = pad.apply(bounds);
        let specs: Vec<StackChildSpec> = children
            .iter()
            .enumerate()
            .map(|(i, &m)| StackChildSpec {
                measured: m,
                main_spec: self.child_specs.get(i).copied().unwrap_or(LengthSpec::Hug),
                cross_spec: LengthSpec::Hug,
                min_main: 0,
                max_main: u32::MAX / 2,
                margin: InsetsPx::ZERO,
                compression_resistance: LayoutPriority::DEFAULT,
                hugging: LayoutPriority::DEFAULT,
            })
            .collect();
        solve_stack(
            inner,
            self.axis,
            self.gap,
            self.main_align,
            self.cross_align,
            env.direction,
            &specs,
        )
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        self.a11y
            .as_ref()
            .map(|(role, label)| A11yNode::new(id.raw(), *role, label, bounds))
    }
}

/// Overlay / Z-stack container layering children atop one another inside bounds.
pub struct OverlayContainerComponent;

impl Component for OverlayContainerComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let w = children.iter().map(|c| c.size.width).max().unwrap_or(0);
        let h = children.iter().map(|c| c.size.height).max().unwrap_or(0);
        let sz = constraints.clamp(w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        vec![bounds; children.len()]
    }
}

/// Responsive grid container using `solve_grid` (`cols == 0` picks columns automatically).
pub struct GridContainerComponent {
    pub cols: usize,
    pub min_cell_w: u32,
    pub item_h: u32,
    pub gap: u32,
    pub padding: InsetsPx,
}

impl Component for GridContainerComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let avail_w = constraints
            .max_w
            .saturating_sub(self.padding.left + self.padding.right);
        let c = if self.cols > 0 {
            self.cols
        } else {
            ((avail_w + self.gap) / (self.min_cell_w.max(60) + self.gap))
                .max(1)
                .min(children.len().max(1) as u32) as usize
        };
        let rows = children.len().div_ceil(c);
        let h = if self.item_h > 0 {
            rows as u32 * self.item_h + (rows.saturating_sub(1) as u32) * self.gap
        } else {
            let mut total = 0u32;
            for r in 0..rows {
                let start = r * c;
                let end = (start + c).min(children.len());
                let rh = children[start..end]
                    .iter()
                    .map(|ch| ch.size.height)
                    .max()
                    .unwrap_or(0);
                total = total.saturating_add(rh);
            }
            total.saturating_add((rows.saturating_sub(1) as u32) * self.gap)
        };
        let sz = constraints.clamp(
            constraints.max_w,
            h + self.padding.top + self.padding.bottom,
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let inner = self.padding.apply(bounds);
        if self.item_h > 0 {
            return solve_grid(
                inner,
                self.cols,
                self.min_cell_w,
                self.item_h,
                self.gap,
                children.len(),
                env.direction,
            );
        }
        let count = children.len();
        if count == 0 {
            return Vec::new();
        }
        let c = if self.cols > 0 {
            self.cols
        } else {
            let cell = self.min_cell_w.max(60);
            ((inner.width + self.gap) / (cell + self.gap))
                .max(1)
                .min(count as u32) as usize
        };
        let total_gap = self.gap.saturating_mul(c.saturating_sub(1) as u32);
        let cell_w = inner.width.saturating_sub(total_gap) / c as u32;
        let rows = count.div_ceil(c);
        let mut out = vec![Rect::new(0, 0, 0, 0); count];
        let mut y = inner.y;
        for r in 0..rows {
            let start = r * c;
            let end = (start + c).min(count);
            let rh = children[start..end]
                .iter()
                .map(|ch| ch.size.height)
                .max()
                .unwrap_or(0);
            for (offset, ch_rect) in out[start..end].iter_mut().enumerate() {
                let col = if env.direction.is_rtl() {
                    c - 1 - offset
                } else {
                    offset
                } as u32;
                let x = inner.x + (col * (cell_w + self.gap)) as i32;
                *ch_rect = Rect::new(x, y, cell_w, rh);
            }
            y += (rh + self.gap) as i32;
        }
        out
    }
}

/// Scrollable clipping viewport with wheel/drag scrolling and scrollbar indicator.
pub struct ScrollContainerComponent {
    pub scroll: ScrollState,
    drag_last_y: Option<i32>,
}

impl Default for ScrollContainerComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollContainerComponent {
    pub fn new() -> Self {
        Self {
            scroll: ScrollState::default(),
            drag_last_y: None,
        }
    }
}

impl Component for ScrollContainerComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clips_children(&self) -> bool {
        true
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        use crate::gestures::TouchCapabilities as TC;
        TC::SCROLL.union(TC::PAN).union(TC::POINTER)
    }

    fn child_measure_constraints(&self, inner: LayoutConstraints) -> LayoutConstraints {
        LayoutConstraints::loose(dl_core::Size::new(inner.max_w, 16_384))
    }

    fn child_offset(&self) -> Point {
        Point {
            x: 0,
            y: -(self.scroll.offset_px as i32),
        }
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let content_h: u32 = children.iter().map(|c| c.size.height).sum();
        self.scroll.content_len_px = content_h;
        let sz = constraints.clamp(
            constraints.max_w,
            constraints.max_h.min(content_h.max(constraints.min_h)),
        );
        self.scroll.viewport_len_px = sz.height;
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let mut out = Vec::with_capacity(children.len());
        let mut y = bounds.y;
        let mut content_h = 0u32;
        for c in children {
            out.push(Rect::new(bounds.x, y, bounds.width, c.size.height));
            y += c.size.height as i32;
            content_h = content_h.saturating_add(c.size.height);
        }
        self.scroll.content_len_px = content_h;
        self.scroll.viewport_len_px = bounds.height;
        self.scroll.offset_px = self.scroll.offset_px.min(self.scroll.max_offset());
        out
    }

    fn paint_after_children(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        _: &Environment,
    ) {
        if self.scroll.content_len_px <= self.scroll.viewport_len_px
            || self.scroll.viewport_len_px == 0
        {
            return;
        }
        let ratio = self.scroll.viewport_len_px as f32 / self.scroll.content_len_px as f32;
        let bar_h = ((bounds.height as f32 * ratio).round() as u32)
            .max(24)
            .min(bounds.height);
        let max_off = self.scroll.max_offset().max(1) as f32;
        let travel = bounds.height.saturating_sub(bar_h) as f32;
        let bar_y = bounds.y + ((self.scroll.offset_px as f32 / max_off) * travel).round() as i32;
        painter.fill_rounded_rect(
            Rect::new(bounds.right() - 6, bar_y, 4, bar_h),
            2.0,
            painter
                .theme()
                .resolved()
                .colors
                .text
                .tertiary
                .with_alpha(150),
            None,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        match event {
            UiEvent::Scroll { dy, .. } => {
                let prev = self.scroll.offset_px;
                self.scroll.scroll_by(dy.round() as i32);
                if self.scroll.offset_px != prev {
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::TouchDown { pos, .. } if ctx.phase == EventPhase::Capture => {
                self.drag_last_y = Some(pos.y);
                EventOutcome::Ignored
            }
            UiEvent::TouchMotion { pos, .. } if self.drag_last_y.is_some() => {
                let last = self.drag_last_y.unwrap();
                let dy = last - pos.y;
                if dy.abs() > 2 {
                    self.drag_last_y = Some(pos.y);
                    let prev = self.scroll.offset_px as f32;
                    let (next, rem) = crate::gestures::ScrollMomentum::chain_axis(
                        prev,
                        self.scroll.max_offset() as f32,
                        dy as f32,
                    );
                    self.scroll.offset_px = next.round() as u32;
                    ctx.request_repaint();
                    // Propagate unconsumed delta to outer nested scroll container.
                    return if rem.abs() > 0.5 && (next - prev).abs() < 0.5 {
                        EventOutcome::Ignored
                    } else {
                        EventOutcome::Handled
                    };
                }
                EventOutcome::Ignored
            }
            UiEvent::TouchUp { .. } | UiEvent::TouchCancel { .. } => {
                self.drag_last_y = None;
                if matches!(event, UiEvent::TouchCancel { .. }) {
                    EventOutcome::Cancelled
                } else {
                    EventOutcome::Ignored
                }
            }
            _ => EventOutcome::Ignored,
        }
    }
}

/// Interactive split view container with a draggable divider.
pub struct SplitContainerComponent {
    pub axis: Axis,
    pub primary_px: u32,
    pub min_primary_px: u32,
    pub divider_px: u32,
    dragging: bool,
}

impl SplitContainerComponent {
    pub fn horizontal(primary_px: u32) -> Self {
        Self::new(Axis::Horizontal, primary_px)
    }

    pub fn vertical(primary_px: u32) -> Self {
        Self::new(Axis::Vertical, primary_px)
    }

    pub fn new(axis: Axis, primary_px: u32) -> Self {
        Self {
            axis,
            primary_px,
            min_primary_px: 120,
            divider_px: 6,
            dragging: false,
        }
    }
}

impl Component for SplitContainerComponent {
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
        MeasureResult::new(constraints.max_w.min(960), constraints.max_h.min(640))
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let (p, s) = split_view(bounds, self.axis, self.primary_px, self.divider_px);
        match children.len() {
            0 => Vec::new(),
            1 => vec![p],
            _ => {
                let mut out = vec![p, s];
                out.resize(children.len(), s);
                out
            }
        }
    }

    fn paint_after_children(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        _: &Environment,
    ) {
        let (p, _) = split_view(bounds, self.axis, self.primary_px, self.divider_px);
        let div = match self.axis {
            Axis::Horizontal => Rect::new(
                p.right() + self.divider_px as i32 / 2,
                bounds.y,
                1,
                bounds.height,
            ),
            Axis::Vertical => Rect::new(
                bounds.x,
                p.bottom() + self.divider_px as i32 / 2,
                bounds.width,
                1,
            ),
        };
        painter.fill_rect(div, painter.theme().divider());
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        let handle_pos = match self.axis {
            Axis::Horizontal => ctx.bounds.x + self.primary_px as i32,
            Axis::Vertical => ctx.bounds.y + self.primary_px as i32,
        };
        match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => {
                let coord = if self.axis == Axis::Horizontal {
                    pos.x
                } else {
                    pos.y
                };
                if (coord - handle_pos).abs() <= (self.divider_px as i32 + 6) {
                    self.dragging = true;
                    ctx.capture_pointer = true;
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerMove { pos, .. } | UiEvent::TouchMotion { pos, .. }
                if self.dragging =>
            {
                let next = match self.axis {
                    Axis::Horizontal => {
                        (pos.x - ctx.bounds.x).max(self.min_primary_px as i32) as u32
                    }
                    Axis::Vertical => (pos.y - ctx.bounds.y).max(self.min_primary_px as i32) as u32,
                };
                self.primary_px = next;
                ctx.request_relayout();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. }
                if self.dragging =>
            {
                self.dragging = false;
                ctx.release_pointer = true;
                if matches!(event, UiEvent::PointerCancel | UiEvent::TouchCancel { .. }) {
                    EventOutcome::Cancelled
                } else {
                    EventOutcome::Handled
                }
            }
            _ => EventOutcome::Ignored,
        }
    }
}

/// Collapsible accordion container showing/hiding child content.
pub struct AccordionComponent {
    pub title: String,
    pub expanded: bool,
}

impl AccordionComponent {
    pub fn new(title: impl Into<String>, expanded: bool) -> Self {
        Self {
            title: title.into(),
            expanded,
        }
    }
}

impl Component for AccordionComponent {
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
        children: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let hdr_h = env.min_hit_target().max(40);
        let body_h: u32 = if self.expanded {
            children.iter().map(|c| c.size.height).sum()
        } else {
            0
        };
        let sz = constraints.clamp(constraints.max_w, hdr_h + body_h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let hdr_h = env.min_hit_target().max(40) as i32;
        if !self.expanded {
            return vec![Rect::new(bounds.x, bounds.y + hdr_h, 0, 0); children.len()];
        }
        let mut y = bounds.y + hdr_h;
        let mut out = Vec::with_capacity(children.len());
        for c in children {
            out.push(Rect::new(
                bounds.x + 12,
                y,
                bounds.width.saturating_sub(24),
                c.size.height,
            ));
            y += c.size.height as i32;
        }
        out
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let hdr_h = env.min_hit_target().max(40).min(bounds.height);
        let hdr = Rect::new(bounds.x, bounds.y, bounds.width, hdr_h);
        painter.fill_rounded_rect(
            hdr,
            10.0,
            painter.theme().control_bg(),
            Some(painter.theme().divider()),
        );
        let ic = if self.expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        painter.draw_icon(
            Rect::new(hdr.x + 12, hdr.y + (hdr_h as i32 - 14) / 2, 14, 14),
            ic,
            IconVariant::Outline,
            painter.theme().resolved().colors.text.secondary,
        );
        painter.draw_text_vcentered(
            Rect::new(hdr.x + 34, hdr.y, hdr.width.saturating_sub(44), hdr_h),
            &self.title,
            painter.theme().resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        let hdr_h = ctx.env.min_hit_target().max(40) as i32;
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            if pos.y < ctx.bounds.y + hdr_h {
                self.expanded = !self.expanded;
                ctx.request_relayout();
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::button(id.raw(), &self.title, bounds, state.focused);
        n.value_text = Some(
            if self.expanded {
                "expanded"
            } else {
                "collapsed"
            }
            .into(),
        );
        Some(n)
    }
}

/// Resizable region tracking explicit user width/height clamped inside constraints.
pub struct ResizableRegionComponent {
    pub width_px: u32,
    pub height_px: u32,
    pub min_size: (u32, u32),
    resizing: bool,
}

impl ResizableRegionComponent {
    pub fn new(width_px: u32, height_px: u32, min_size: (u32, u32)) -> Self {
        Self {
            width_px,
            height_px,
            min_size,
            resizing: false,
        }
    }
}

impl Component for ResizableRegionComponent {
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
        let sz = constraints.clamp(
            self.width_px.max(self.min_size.0),
            self.height_px.max(self.min_size.1),
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        vec![bounds; children.len()]
    }

    fn paint_after_children(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        _: &Environment,
    ) {
        painter.fill_rounded_rect(
            Rect::new(bounds.right() - 12, bounds.bottom() - 12, 10, 10),
            2.0,
            painter.theme().resolved().colors.text.tertiary,
            None,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. }
                if pos.x >= ctx.bounds.right() - 18 && pos.y >= ctx.bounds.bottom() - 18 =>
            {
                self.resizing = true;
                ctx.capture_pointer = true;
                EventOutcome::StopPropagation
            }
            UiEvent::PointerMove { pos, .. } | UiEvent::TouchMotion { pos, .. }
                if self.resizing =>
            {
                self.width_px = (pos.x - ctx.bounds.x).max(self.min_size.0 as i32) as u32;
                self.height_px = (pos.y - ctx.bounds.y).max(self.min_size.1 as i32) as u32;
                ctx.request_relayout();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. }
                if self.resizing =>
            {
                self.resizing = false;
                ctx.release_pointer = true;
                if matches!(event, UiEvent::PointerCancel | UiEvent::TouchCancel { .. }) {
                    EventOutcome::Cancelled
                } else {
                    EventOutcome::Handled
                }
            }
            _ => EventOutcome::Ignored,
        }
    }
}

/// Centers its single child fitted cleanly to `ratio_w:ratio_h`.
pub struct AspectRatioComponent {
    pub ratio_w: u32,
    pub ratio_h: u32,
}

impl Component for AspectRatioComponent {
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
        let fitted = aspect_ratio_fit(
            Rect::new(0, 0, constraints.max_w, constraints.max_h),
            self.ratio_w,
            self.ratio_h,
        );
        MeasureResult::new(fitted.width, fitted.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let fitted = aspect_ratio_fit(bounds, self.ratio_w, self.ratio_h);
        vec![fitted; children.len()]
    }
}

/// Crisp horizontal or vertical hairline divider component.
pub struct DividerComponent {
    pub axis: Axis,
}

impl DividerComponent {
    pub const fn horizontal() -> Self {
        Self {
            axis: Axis::Horizontal,
        }
    }
    pub const fn vertical() -> Self {
        Self {
            axis: Axis::Vertical,
        }
    }
}

impl Component for DividerComponent {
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
        match self.axis {
            Axis::Horizontal => MeasureResult::new(constraints.max_w, 1),
            Axis::Vertical => MeasureResult::new(1, constraints.max_h),
        }
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        painter.fill_rect(bounds, painter.theme().divider());
    }
}

/// Layered Z-stack container overlapping all children inside the same bounds.
pub struct ZStackComponent {
    pub padding: InsetsPx,
}

impl Default for ZStackComponent {
    fn default() -> Self {
        Self {
            padding: InsetsPx::ZERO,
        }
    }
}

impl Component for ZStackComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let w = children.iter().map(|c| c.size.width).max().unwrap_or(0)
            + self.padding.left
            + self.padding.right;
        let h = children.iter().map(|c| c.size.height).max().unwrap_or(0)
            + self.padding.top
            + self.padding.bottom;
        let sz = constraints.clamp(w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        vec![self.padding.apply(bounds); children.len()]
    }
}

/// Collapsible disclosure section toggling child visibility via pointer, touch, or keyboard.
pub struct DisclosureComponent {
    pub title: String,
    pub expanded: bool,
}

impl DisclosureComponent {
    pub fn new(title: impl Into<String>, expanded: bool) -> Self {
        Self {
            title: title.into(),
            expanded,
        }
    }
}

impl Component for DisclosureComponent {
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
        children: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let hdr = env.min_hit_target().max(34);
        let body_h = if self.expanded {
            children.iter().map(|c| c.size.height).sum::<u32>() + 8
        } else {
            0
        };
        let sz = constraints.clamp(constraints.max_w, hdr + body_h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let hdr = env.min_hit_target().max(34) as i32;
        if !self.expanded {
            return vec![Rect::new(bounds.x, bounds.y + hdr, 0, 0); children.len()];
        }
        let mut y = bounds.y + hdr + 4;
        children
            .iter()
            .map(|c| {
                let r = Rect::new(
                    bounds.x + 12,
                    y,
                    bounds.width.saturating_sub(24),
                    c.size.height,
                );
                y += c.size.height as i32;
                r
            })
            .collect()
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let hdr_h = env.min_hit_target().max(34);
        let hdr = Rect::new(bounds.x, bounds.y, bounds.width, hdr_h);
        let bg = if state.hovered || state.pressed {
            theme.control_hover()
        } else {
            theme.control_bg()
        };
        painter.fill_rounded_rect(hdr, 8.0, bg, Some(theme.divider()));
        let icon = if self.expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        painter.draw_icon(
            Rect::new(hdr.x + 10, hdr.y + (hdr_h as i32 - 14) / 2, 14, 14),
            icon,
            IconVariant::Outline,
            theme.resolved().colors.text.secondary,
        );
        painter.draw_text_vcentered(
            Rect::new(hdr.x + 30, hdr.y, hdr.width.saturating_sub(38), hdr_h),
            &self.title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let hdr_h = ctx.env.min_hit_target().max(34) as i32;
        let toggle = match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => pos.y <= ctx.bounds.y + hdr_h,
            UiEvent::KeyDown { keycode, .. } => matches!(
                *keycode,
                crate::runtime::event::keycode::ENTER | crate::runtime::event::keycode::SPACE
            ),
            _ => false,
        };
        if toggle {
            self.expanded = !self.expanded;
            ctx.dirty.insert(
                crate::runtime::tree::DirtyFlags::LAYOUT
                    | crate::runtime::tree::DirtyFlags::PAINT
                    | crate::runtime::tree::DirtyFlags::SEMANTICS,
            );
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Button, &self.title, bounds);
        n.value_text = Some(
            if self.expanded {
                "expanded"
            } else {
                "collapsed"
            }
            .into(),
        );
        n.focused = state.focused;
        Some(n)
    }
}

/// Property-inspector sidebar container presenting grouped property sections and rows.
pub struct InspectorPanelComponent {
    pub title: String,
    pub rows: Vec<(String, String)>,
}

impl InspectorPanelComponent {
    pub fn new(title: impl Into<String>, rows: Vec<(String, String)>) -> Self {
        Self {
            title: title.into(),
            rows,
        }
    }
}

impl Component for InspectorPanelComponent {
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
        let insp = env.resolved_theme().recipes.inspector;
        let h = 40 + (self.rows.len() as u32) * 30;
        let sz = constraints.clamp(constraints.max_w.min(insp.width_px.max(200)), h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let insp = theme.recipes().inspector;
        painter.draw_material_role(
            bounds,
            insp.surface.radius_px,
            insp.surface.role,
            insp.surface.elevation,
        );
        painter.draw_text(
            bounds.x + 14,
            bounds.y + 10,
            &self.title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px + 1.0,
            Some(bounds.width.saturating_sub(28)),
        );
        painter.fill_rect(
            Rect::new(
                bounds.x + 10,
                bounds.y + 34,
                bounds.width.saturating_sub(20),
                1,
            ),
            theme.divider(),
        );
        for (i, (k, v)) in self.rows.iter().enumerate() {
            let y = bounds.y + 42 + i as i32 * 30;
            if y + 24 > bounds.bottom() {
                break;
            }
            let kw = (bounds.width * 42 / 100).max(60);
            painter.draw_text_vcentered(
                Rect::new(bounds.x + 14, y, kw, 24),
                k,
                theme.resolved().colors.text.secondary,
                FontFace::Sans,
                env.text_base_px - 1.0,
            );
            painter.draw_text_vcentered(
                Rect::new(
                    bounds.x + 18 + kw as i32,
                    y,
                    bounds.width.saturating_sub(kw + 30),
                    24,
                ),
                v,
                theme.resolved().colors.text.primary,
                FontFace::Mono,
                env.text_base_px - 1.5,
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Card, &self.title, bounds))
    }
}
