// SPDX-License-Identifier: MIT OR Apache-2.0
//! Window-level UI components using original Horizon Glass pill controls.

use std::any::Any;

use dl_core::Rect;
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{AppIconId, IconName, IconVariant};
use crate::runtime::command::{std_commands, CommandId};
use crate::runtime::event::{EventOutcome, EventPhase, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::window_kit::SnapZone;

/// Title bar hosting window title and original rounded-square pill action buttons.
pub struct TitleBarComponent {
    pub title: String,
    pub active: bool,
    pub show_controls: bool,
}

impl Component for TitleBarComponent {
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
        let wc_r = env.resolved_theme().recipes.window_chrome;
        MeasureResult::new(
            constraints.max_w,
            env.min_hit_target()
                .max(wc_r.titlebar_height_px)
                .clamp(36, 48),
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
        painter.fill_rect(
            bounds,
            if self.active {
                theme.control_hover()
            } else {
                theme.control_bg()
            },
        );
        painter.fill_rect(
            Rect::new(bounds.x, bounds.bottom() - 1, bounds.width, 1),
            theme.divider(),
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 14,
                bounds.y,
                bounds.width.saturating_sub(132),
                bounds.height,
            ),
            &self.title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
        if self.show_controls {
            let wc_r = theme.recipes().window_chrome;
            let wc_t = theme.window_chrome();
            let ctrl_h = wc_r.control_size_px;
            let cy = bounds.y + (bounds.height as i32 - ctrl_h as i32) / 2;
            let edge_alpha = if self.active {
                wc_t.active_border_alpha
            } else {
                wc_t.inactive_border_alpha
            };
            let specs = [
                (bounds.right() - 96, IconName::WindowMinimize),
                (bounds.right() - 66, IconName::WindowMaximize),
                (bounds.right() - 36, IconName::WindowClose),
            ];
            for (x, icon) in specs {
                let r = Rect::new(x, cy, ctrl_h + 4, ctrl_h);
                painter.fill_rounded_rect(
                    r,
                    wc_r.radius_px.min(6.0),
                    theme.control_bg(),
                    Some(theme.divider().with_alpha(edge_alpha)),
                );
                painter.draw_icon(
                    Rect::new(r.x + 6, r.y + 4, 14, 14),
                    icon,
                    IconVariant::Outline,
                    theme.resolved().colors.text.primary,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if self.show_controls && ctx.phase == EventPhase::Target {
            if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
                let ctrl_h = ctx
                    .env
                    .resolved_theme()
                    .recipes
                    .window_chrome
                    .control_size_px;
                let cy = ctx.bounds.y + (ctx.bounds.height as i32 - ctrl_h as i32) / 2;
                let min_r = Rect::new(ctx.bounds.right() - 96, cy, ctrl_h + 4, ctrl_h);
                let max_r = Rect::new(ctx.bounds.right() - 66, cy, ctrl_h + 4, ctrl_h);
                let close_r = Rect::new(ctx.bounds.right() - 36, cy, ctrl_h + 4, ctrl_h);
                if close_r.contains(*pos) {
                    ctx.emit_command(std_commands::file_close_window());
                    return EventOutcome::StopPropagation;
                }
                if max_r.contains(*pos) {
                    ctx.emit_command(CommandId::new("window.maximize"));
                    return EventOutcome::StopPropagation;
                }
                if min_r.contains(*pos) {
                    ctx.emit_command(CommandId::new("window.minimize"));
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Window,
            &self.title,
            bounds,
        ))
    }
}

/// Visual snap-zone highlight preview overlay.
pub struct SnapPreviewComponent {
    pub zone: Option<SnapZone>,
}

impl Component for SnapPreviewComponent {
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
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        if let Some(zone) = self.zone {
            let zr = zone.rect_in(bounds);
            let a = painter.theme().resolved().colors.accent.primary;
            painter.fill_rounded_rect(zr, 14.0, a.with_alpha(52), Some(a));
        }
    }
}

/// Interactive workspace switcher pills.
pub struct WorkspaceSelectorComponent {
    pub count: usize,
    pub active: usize,
    pub on_select: Option<Box<dyn FnMut(usize)>>,
    /// Optional command prefix (e.g. `"shell.workspace."`) emitted on selection.
    pub command_prefix: Option<String>,
}

impl WorkspaceSelectorComponent {
    pub fn new(count: usize, active: usize) -> Self {
        Self {
            count,
            active,
            on_select: None,
            command_prefix: None,
        }
    }

    pub fn command_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.command_prefix = Some(prefix.into());
        self
    }
}

impl Component for WorkspaceSelectorComponent {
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
        _: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(self.count.max(1) as u32 * 38, 32)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let tab_r = theme.recipes().tab;
        for i in 0..self.count {
            let r = Rect::new(bounds.x + i as i32 * 38, bounds.y, 32, bounds.height);
            let active = i == self.active;
            painter.fill_rounded_rect(
                r,
                tab_r.radius_px,
                if active {
                    theme.resolved().colors.accent.primary
                } else {
                    theme.control_bg()
                },
                Some(theme.divider()),
            );
            painter.draw_text_centered(
                r,
                &(i + 1).to_string(),
                if active {
                    theme.resolved().colors.accent.primary.on_color()
                } else {
                    theme.resolved().colors.text.primary
                },
                FontFace::SansBold,
                12.0,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let idx = ((pos.x - ctx.bounds.x).max(0) / 38) as usize;
            if idx < self.count {
                self.active = idx;
                if let Some(cb) = &mut self.on_select {
                    cb(idx);
                }
                if let Some(ref prefix) = self.command_prefix {
                    ctx.emit_command(CommandId::new(format!("{prefix}{idx}")));
                }
                ctx.request_repaint();
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TabList, "Workspaces", bounds);
        n.value_text = Some(format!("{} of {}", self.active + 1, self.count.max(1)));
        Some(n)
    }
}

/// Interactive Dock application item with running bar indicator.
pub struct DockItemComponent {
    pub label: String,
    pub icon_id: AppIconId,
    pub running: bool,
    pub command: CommandId,
}

impl Component for DockItemComponent {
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
        _: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let dock_r = env.resolved_theme().recipes.dock_item;
        let side = dock_r.tile_size_px.max(dock_r.icon_size_px + 4);
        MeasureResult::new(side, side)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let dock_r = painter.theme().recipes().dock_item;
        let max_icon = bounds.width.min(bounds.height).saturating_sub(10);
        let icon_sz = dock_r.icon_size_px.min(max_icon).max(16);
        let lift = if state.hovered { -3 } else { 0 };
        let icon_r = Rect::new(
            bounds.x + (bounds.width as i32 - icon_sz as i32) / 2,
            bounds.y + (bounds.height as i32 - icon_sz as i32) / 2 - 2 + lift,
            icon_sz,
            icon_sz,
        );
        painter.draw_app_icon(icon_r, self.icon_id);
        if self.running {
            let dot_w = dock_r.indicator_size_px.max(4);
            let pill = Rect::new(
                bounds.x + (bounds.width as i32 - dot_w as i32) / 2,
                (icon_r.bottom() + 2).min(bounds.bottom() - 4),
                dot_w,
                3,
            );
            painter.fill_rounded_rect(
                pill,
                1.5,
                painter.theme().resolved().colors.accent.primary,
                None,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::PointerUp { .. } | UiEvent::TouchUp { .. } = event {
            ctx.emit_command(self.command.clone());
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        Some(
            A11yNode::button(id.raw(), &self.label, bounds, state.focused)
                .with_command(self.command.as_str()),
        )
    }
}
