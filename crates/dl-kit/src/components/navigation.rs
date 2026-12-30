// SPDX-License-Identifier: MIT OR Apache-2.0
//! Navigation components: tabs, sidebar, navigation rail, breadcrumb, toolbar,
//! pagination, navigation drawer, history controls, and tree navigation.

use std::any::Any;

use dl_core::Rect;
use dl_ui::{FontAtlas, FontFace};

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{IconName, IconVariant};
use crate::runtime::command::CommandId;
use crate::runtime::event::{keycode, EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::tokens::RadiusScale;

#[derive(Clone, Debug)]
pub struct NavEntry {
    pub id: u32,
    pub label: String,
    pub icon: IconName,
    pub badge: u32,
}

/// Interactive tab bar component.
pub struct TabBarComponent {
    pub tabs: Vec<String>,
    pub active: usize,
    pub on_select: Option<Box<dyn FnMut(usize)>>,
}

impl TabBarComponent {
    pub fn new(tabs: Vec<String>, active: usize) -> Self {
        Self {
            tabs,
            active,
            on_select: None,
        }
    }
}

impl Component for TabBarComponent {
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
        MeasureResult::new(constraints.max_w, env.min_hit_target().max(38))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(bounds, 10.0, theme.control_bg, Some(theme.divider));
        if self.tabs.is_empty() {
            return;
        }
        let tw = bounds.width.saturating_sub(6) / self.tabs.len() as u32;
        for (i, t) in self.tabs.iter().enumerate() {
            let r = Rect::new(
                bounds.x + 3 + (i as u32 * tw) as i32,
                bounds.y + 3,
                tw,
                bounds.height.saturating_sub(6),
            );
            let active = i == self.active;
            if active {
                painter.fill_rounded_rect(r, 7.0, theme.resolved.colors.accent.primary, None);
            }
            painter.draw_text_centered(
                r,
                t,
                if active {
                    theme.resolved.colors.accent.primary.on_color()
                } else {
                    theme.resolved.colors.text.secondary
                },
                if active {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || self.tabs.is_empty() {
            return EventOutcome::Ignored;
        }
        let tw = (ctx.bounds.width / self.tabs.len() as u32).max(1);
        match event {
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                let idx = ((pos.x - ctx.bounds.x).max(0) as u32 / tw) as usize;
                let next = idx.min(self.tabs.len() - 1);
                if next != self.active {
                    self.active = next;
                    if let Some(cb) = &mut self.on_select {
                        cb(next);
                    }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                }
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            } => {
                self.active = (self.active + 1) % self.tabs.len();
                if let Some(cb) = &mut self.on_select {
                    cb(self.active);
                }
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            } => {
                self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
                if let Some(cb) = &mut self.on_select {
                    cb(self.active);
                }
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TabList, "Tabs", bounds);
        n.value_text = self.tabs.get(self.active).cloned();
        Some(n)
    }
}

/// Vertical sidebar navigation list with icon badges and counter pills.
pub struct SidebarNavComponent {
    pub items: Vec<NavEntry>,
    pub active_id: u32,
    pub rail_mode: bool,
    pub on_select: Option<Box<dyn FnMut(u32)>>,
}

impl SidebarNavComponent {
    pub fn new(items: Vec<NavEntry>, active_id: u32) -> Self {
        Self {
            items,
            active_id,
            rail_mode: false,
            on_select: None,
        }
    }
}

impl Component for SidebarNavComponent {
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
        let w = if self.rail_mode { 64 } else { 200 };
        let h = self.items.len() as u32 * env.min_hit_target().max(40) + 12;
        MeasureResult::new(w.min(constraints.max_w), h.min(constraints.max_h))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let row_h = env.min_hit_target().max(40);
        for (i, item) in self.items.iter().enumerate() {
            let r = Rect::new(
                bounds.x + 6,
                bounds.y + 6 + (i as u32 * row_h) as i32,
                bounds.width.saturating_sub(12),
                row_h.saturating_sub(4),
            );
            let active = item.id == self.active_id;
            if active {
                painter.fill_rounded_rect(
                    r,
                    RadiusScale::DEFAULT.control,
                    theme.resolved.colors.accent.primary,
                    None,
                );
            }
            let fg = if active {
                theme.resolved.colors.accent.primary.on_color()
            } else {
                theme.resolved.colors.text.primary
            };
            if self.rail_mode {
                painter.draw_icon(
                    Rect::new(
                        r.x + (r.width as i32 - 18) / 2,
                        r.y + (r.height as i32 - 18) / 2,
                        18,
                        18,
                    ),
                    item.icon,
                    IconVariant::Outline,
                    fg,
                );
            } else {
                painter.draw_icon(
                    Rect::new(r.x + 10, r.y + (r.height as i32 - 16) / 2, 16, 16),
                    item.icon,
                    IconVariant::Outline,
                    fg,
                );
                painter.draw_text_vcentered(
                    Rect::new(r.x + 34, r.y, r.width.saturating_sub(62), r.height),
                    &item.label,
                    fg,
                    if active {
                        FontFace::SansBold
                    } else {
                        FontFace::Sans
                    },
                    env.text_base_px,
                );
                if item.badge > 0 {
                    let b = Rect::new(r.right() - 26, r.y + (r.height as i32 - 18) / 2, 20, 18);
                    painter.fill_rounded_rect(
                        b,
                        9.0,
                        theme.resolved.colors.accent.primary.with_alpha(if active {
                            90
                        } else {
                            220
                        }),
                        None,
                    );
                    painter.draw_text_centered(
                        b,
                        &item.badge.min(99).to_string(),
                        theme.resolved.colors.accent.primary.on_color(),
                        FontFace::SansBold,
                        10.0,
                    );
                }
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || self.items.is_empty() {
            return EventOutcome::Ignored;
        }
        let row_h = ctx.env.min_hit_target().max(40) as i32;
        if let UiEvent::PointerUp {
            pos,
            button: PointerButton::Primary,
            ..
        }
        | UiEvent::TouchUp { pos, .. } = event
        {
            let idx = ((pos.y - ctx.bounds.y - 6).max(0) / row_h) as usize;
            if let Some(item) = self.items.get(idx) {
                if item.id != self.active_id {
                    self.active_id = item.id;
                    if let Some(cb) = &mut self.on_select {
                        cb(item.id);
                    }
                    ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                }
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Navigation,
            "Sidebar",
            bounds,
        ))
    }
}

/// Interactive breadcrumb path bar.
pub struct BreadcrumbComponent {
    pub segments: Vec<String>,
    pub on_click: Option<Box<dyn FnMut(usize)>>,
}

impl Component for BreadcrumbComponent {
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
        MeasureResult::new(constraints.max_w, env.min_hit_target().max(32))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let mut x = bounds.x + 6;
        let atlas = FontAtlas::for_face(FontFace::Sans);
        for (i, seg) in self.segments.iter().enumerate() {
            let w = atlas.measure_width(seg, env.text_base_px).ceil() as u32 + 12;
            let last = i + 1 == self.segments.len();
            painter.draw_text_vcentered(
                Rect::new(x, bounds.y, w, bounds.height),
                seg,
                if last {
                    painter.theme().resolved.colors.text.primary
                } else {
                    painter.theme().resolved.colors.text.secondary
                },
                if last {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                env.text_base_px,
            );
            x += w as i32;
            if !last {
                painter.draw_icon(
                    Rect::new(x, bounds.y + (bounds.height as i32 - 12) / 2, 12, 12),
                    IconName::ChevronRight,
                    IconVariant::Outline,
                    painter.theme().resolved.colors.text.tertiary,
                );
                x += 16;
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let mut x = ctx.bounds.x + 6;
            let atlas = FontAtlas::for_face(FontFace::Sans);
            for (i, seg) in self.segments.iter().enumerate() {
                let w = atlas.measure_width(seg, ctx.env.text_base_px).ceil() as i32 + 12;
                if pos.x >= x && pos.x < x + w {
                    if let Some(cb) = &mut self.on_click {
                        cb(i);
                    }
                    return EventOutcome::StopPropagation;
                }
                x += w + 16;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Navigation,
            self.segments.join(" / "),
            bounds,
        ))
    }
}

/// Command-backed horizontal toolbar component.
#[derive(Clone, Debug)]
pub struct ToolbarAction {
    pub command: CommandId,
    pub label: String,
    pub icon: IconName,
}

pub struct ToolbarComponent {
    pub actions: Vec<ToolbarAction>,
}

impl Component for ToolbarComponent {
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
        MeasureResult::new(constraints.max_w, env.min_hit_target().max(44))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(bounds, 10.0, theme.control_bg, Some(theme.divider));
        let mut x = bounds.x + 8;
        for act in &self.actions {
            let w = (FontAtlas::for_face(FontFace::Sans)
                .measure_width(&act.label, env.text_base_px)
                .ceil() as u32
                + 38)
                .max(44);
            let r = Rect::new(x, bounds.y + 4, w, bounds.height.saturating_sub(8));
            painter.draw_icon(
                Rect::new(r.x + 8, r.y + (r.height as i32 - 14) / 2, 14, 14),
                act.icon,
                IconVariant::Outline,
                theme.resolved.colors.text.primary,
            );
            painter.draw_text_vcentered(
                Rect::new(r.x + 28, r.y, r.width.saturating_sub(32), r.height),
                &act.label,
                theme.resolved.colors.text.primary,
                FontFace::Sans,
                (env.text_base_px - 0.5).max(11.0),
            );
            x += w as i32 + 6;
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let mut x = ctx.bounds.x + 8;
            for act in &self.actions {
                let w = (FontAtlas::for_face(FontFace::Sans)
                    .measure_width(&act.label, ctx.env.text_base_px)
                    .ceil() as u32
                    + 38)
                    .max(44) as i32;
                if pos.x >= x && pos.x < x + w {
                    ctx.emit_command(act.command.clone());
                    return EventOutcome::StopPropagation;
                }
                x += w + 6;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Toolbar,
            "Toolbar",
            bounds,
        ))
    }
}

/// Interactive pagination control (`< page / total >`).
pub struct PaginationComponent {
    pub page: usize,
    pub total_pages: usize,
    pub on_change: Option<Box<dyn FnMut(usize)>>,
}

impl Component for PaginationComponent {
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
        MeasureResult::new(constraints.max_w.min(180), env.min_hit_target().max(36))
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
            RadiusScale::DEFAULT.control,
            theme.control_bg,
            Some(theme.divider),
        );
        let bw = 36i32;
        painter.draw_icon(
            Rect::new(
                bounds.x + 11,
                bounds.y + (bounds.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::ChevronLeft,
            IconVariant::Outline,
            theme.resolved.colors.text.primary,
        );
        painter.draw_icon(
            Rect::new(
                bounds.right() - bw + 11,
                bounds.y + (bounds.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::ChevronRight,
            IconVariant::Outline,
            theme.resolved.colors.text.primary,
        );
        let label = format!("{} / {}", self.page + 1, self.total_pages.max(1));
        painter.draw_text_centered(
            bounds,
            &label,
            theme.resolved.colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            if pos.x < ctx.bounds.x + 40 && self.page > 0 {
                self.page -= 1;
                if let Some(cb) = &mut self.on_change {
                    cb(self.page);
                }
                ctx.request_repaint();
                return EventOutcome::StopPropagation;
            }
            if pos.x > ctx.bounds.right() - 40 && self.page + 1 < self.total_pages {
                self.page += 1;
                if let Some(cb) = &mut self.on_change {
                    cb(self.page);
                }
                ctx.request_repaint();
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Navigation, "Pagination", bounds);
        n.value_text = Some(format!("{} of {}", self.page + 1, self.total_pages.max(1)));
        Some(n)
    }
}

/// Slide-out navigation drawer wrapping child content cleanly.
pub struct NavDrawerComponent {
    pub open: bool,
    pub width_px: u32,
}

impl Component for NavDrawerComponent {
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
            if self.open {
                self.width_px.min(constraints.max_w)
            } else {
                0
            },
            constraints.max_h,
        )
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        vec![bounds; children.len()]
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        if self.open {
            painter.fill_rect(bounds, painter.theme().control_bg);
            painter.fill_rect(
                Rect::new(bounds.right() - 1, bounds.y, 1, bounds.height),
                painter.theme().divider,
            );
        }
    }
}

/// Back / forward / up history button group dispatching standard commands.
pub struct HistoryControlsComponent {
    pub can_back: bool,
    pub can_forward: bool,
    pub back_cmd: CommandId,
    pub forward_cmd: CommandId,
}

impl Component for HistoryControlsComponent {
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
        MeasureResult::new(constraints.max_w.min(84), env.min_hit_target().max(36))
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(bounds, 9.0, theme.control_bg, Some(theme.divider));
        let half = bounds.width as i32 / 2;
        painter.draw_icon(
            Rect::new(
                bounds.x + (half - 14) / 2,
                bounds.y + (bounds.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::ArrowLeft,
            IconVariant::Outline,
            if self.can_back {
                theme.resolved.colors.text.primary
            } else {
                theme.resolved.colors.text.tertiary
            },
        );
        painter.draw_icon(
            Rect::new(
                bounds.x + half + (half - 14) / 2,
                bounds.y + (bounds.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::ArrowRight,
            IconVariant::Outline,
            if self.can_forward {
                theme.resolved.colors.text.primary
            } else {
                theme.resolved.colors.text.tertiary
            },
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let mid = ctx.bounds.x + ctx.bounds.width as i32 / 2;
            if pos.x < mid && self.can_back {
                ctx.emit_command(self.back_cmd.clone());
                return EventOutcome::StopPropagation;
            }
            if pos.x >= mid && self.can_forward {
                ctx.emit_command(self.forward_cmd.clone());
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }
}
