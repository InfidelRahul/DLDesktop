// SPDX-License-Identifier: MIT OR Apache-2.0
//! Overlays, menus, dialogs (with modal focus/accessibility trapping), sheets,
//! tooltips, toasts, and command-palette components.

use std::any::Any;

use dl_core::{ColorRgba, Rect};
use dl_graphics::MaterialClass;
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole, LiveRegion};
use crate::icon_system::{IconName, IconVariant};
use crate::overlays::{fuzzy_score, DialogKind, ToastItem};
use crate::runtime::command::CommandDescriptor;
use crate::runtime::command::CommandId;
use crate::runtime::event::{keycode, EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::menu::ResolvedMenuEntry;
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::tokens::{ElevationToken, RadiusScale};

/// Positions a floating overlay (popover, dropdown, context menu, or tooltip)
/// near `anchor`, flipping above the anchor when the bottom overflows and
/// clamping inside `viewport` with a small collision margin.
pub fn clamp_overlay_rect(anchor: Rect, overlay_size: dl_core::Size, viewport: Rect) -> Rect {
    let margin = 8i32;
    let max_w = viewport.width.saturating_sub((margin * 2) as u32).max(1);
    let max_h = viewport.height.saturating_sub((margin * 2) as u32).max(1);
    let w = overlay_size.width.min(max_w);
    let h = overlay_size.height.min(max_h);
    let mut x = anchor.x;
    if x + w as i32 > viewport.right() - margin {
        x = viewport.right() - margin - w as i32;
    }
    if x < viewport.x + margin {
        x = viewport.x + margin;
    }
    let below_y = anchor.bottom() + 4;
    let y = if below_y + h as i32 <= viewport.bottom() - margin {
        below_y
    } else {
        let above_y = anchor.y - h as i32 - 4;
        if above_y >= viewport.y + margin {
            above_y
        } else {
            (viewport.bottom() - margin - h as i32).max(viewport.y + margin)
        }
    };
    Rect::new(x, y, w, h)
}

/// Command-backed menu popup supporting separators, disabled rows, checkmarks,
/// shortcut hints, and submenu indicators.
pub struct MenuViewComponent {
    pub entries: Vec<ResolvedMenuEntry>,
    pub hovered_index: Option<usize>,
}

impl Component for MenuViewComponent {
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
        let menu_r = env.resolved_theme().recipes.menu;
        let h: u32 = self
            .entries
            .iter()
            .map(|e| {
                if matches!(e, ResolvedMenuEntry::Separator) {
                    menu_r.separator_pad_y_px.saturating_mul(2) + 1
                } else {
                    menu_r.item_height_px.clamp(32, 44)
                }
            })
            .sum::<u32>()
            + 12;
        MeasureResult::new(240u32.min(constraints.max_w), h.min(constraints.max_h))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let menu_r = theme.recipes().menu;
        painter.draw_material_role(
            bounds,
            menu_r.surface.radius_px,
            menu_r.surface.role,
            menu_r.surface.elevation,
        );
        let mut y = bounds.y + 6;
        let row_h = menu_r.item_height_px.clamp(32, 44);
        for (idx, entry) in self.entries.iter().enumerate() {
            match entry {
                ResolvedMenuEntry::Separator => {
                    let sep_pad = menu_r.separator_pad_y_px as i32;
                    painter.fill_rect(
                        Rect::new(
                            bounds.x + 10,
                            y + sep_pad,
                            bounds.width.saturating_sub(20),
                            1,
                        ),
                        theme.divider(),
                    );
                    y += sep_pad * 2 + 1;
                }
                ResolvedMenuEntry::Action {
                    label,
                    shortcut,
                    icon,
                    enabled,
                    checked,
                    ..
                } => {
                    let row = Rect::new(
                        bounds.x + 6,
                        y,
                        bounds.width.saturating_sub(12),
                        row_h.saturating_sub(2),
                    );
                    if self.hovered_index == Some(idx) && *enabled {
                        painter.fill_rounded_rect(
                            row,
                            7.0,
                            theme.resolved().colors.accent.primary,
                            None,
                        );
                    }
                    let fg = if !enabled {
                        theme.resolved().colors.text.tertiary
                    } else if self.hovered_index == Some(idx) {
                        theme.resolved().colors.accent.primary.on_color()
                    } else {
                        theme.resolved().colors.text.primary
                    };
                    let mut x = row.x + 10;
                    if let Some(ch) = checked {
                        if *ch {
                            painter.draw_icon(
                                Rect::new(x, row.y + 9, 14, 14),
                                IconName::Check,
                                IconVariant::Outline,
                                fg,
                            );
                        }
                        x += 20;
                    } else if let Some(ic) = icon {
                        painter.draw_icon(
                            Rect::new(x, row.y + 9, 14, 14),
                            *ic,
                            IconVariant::Outline,
                            fg,
                        );
                        x += 20;
                    }
                    painter.draw_text_vcentered(
                        Rect::new(x, row.y, row.width.saturating_sub(92), row.height),
                        label,
                        fg,
                        FontFace::Sans,
                        env.text_base_px,
                    );
                    if let Some(sc) = shortcut {
                        painter.draw_text_vcentered(
                            Rect::new(row.right() - 78, row.y, 70, row.height),
                            sc,
                            if self.hovered_index == Some(idx) {
                                fg
                            } else {
                                theme.resolved().colors.text.tertiary
                            },
                            FontFace::Mono,
                            10.5,
                        );
                    }
                    y += row_h as i32;
                }
                ResolvedMenuEntry::Submenu { title, icon, .. } => {
                    let row = Rect::new(
                        bounds.x + 6,
                        y,
                        bounds.width.saturating_sub(12),
                        row_h.saturating_sub(2),
                    );
                    let mut x = row.x + 10;
                    if let Some(ic) = icon {
                        painter.draw_icon(
                            Rect::new(x, row.y + 9, 14, 14),
                            *ic,
                            IconVariant::Outline,
                            theme.resolved().colors.text.primary,
                        );
                        x += 20;
                    }
                    painter.draw_text_vcentered(
                        Rect::new(x, row.y, row.width.saturating_sub(48), row.height),
                        title,
                        theme.resolved().colors.text.primary,
                        FontFace::Sans,
                        env.text_base_px,
                    );
                    painter.draw_icon(
                        Rect::new(row.right() - 20, row.y + 10, 12, 12),
                        IconName::ChevronRight,
                        IconVariant::Outline,
                        theme.resolved().colors.text.secondary,
                    );
                    y += row_h as i32;
                }
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let row_at = |entries: &[ResolvedMenuEntry], base_y: i32, py: i32| -> Option<usize> {
            let menu_r = ctx.env.resolved_theme().recipes.menu;
            let item_h = menu_r.item_height_px.clamp(32, 44) as i32;
            let sep_h = (menu_r.separator_pad_y_px.saturating_mul(2) + 1) as i32;
            let mut y = base_y + 6;
            for (i, e) in entries.iter().enumerate() {
                let h = if matches!(e, ResolvedMenuEntry::Separator) {
                    sep_h
                } else {
                    item_h
                };
                if py >= y && py < y + h {
                    return Some(i);
                }
                y += h;
            }
            None
        };
        match event {
            UiEvent::PointerMove { pos, .. } => {
                let hit = row_at(&self.entries, ctx.bounds.y, pos.y);
                if hit != self.hovered_index {
                    self.hovered_index = hit;
                    ctx.request_repaint();
                }
                EventOutcome::Handled
            }
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                if let Some(idx) = row_at(&self.entries, ctx.bounds.y, pos.y) {
                    if let Some(ResolvedMenuEntry::Action {
                        command,
                        enabled: true,
                        ..
                    }) = self.entries.get(idx)
                    {
                        ctx.emit_command(command.clone());
                        return EventOutcome::StopPropagation;
                    }
                }
                EventOutcome::Ignored
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Menu, "Menu", bounds))
    }
}

/// Modal dialog container trapping keyboard, pointer, and accessibility focus.
pub struct DialogComponent {
    pub kind: DialogKind,
    pub title: String,
    pub body: String,
    pub dialog_size: (u32, u32),
}

impl DialogComponent {
    pub fn new(kind: DialogKind, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            body: body.into(),
            dialog_size: (400, 200),
        }
    }
}

impl Component for DialogComponent {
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
        FocusPolicy::None
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let dlg_max = ctx.env.resolved_theme().recipes.dialog.max_width_px;
            let w = self
                .dialog_size
                .0
                .min(dlg_max)
                .min(ctx.bounds.width.saturating_sub(32));
            let h = self.dialog_size.1.min(ctx.bounds.height.saturating_sub(32));
            let card = Rect::new(
                ctx.bounds.x + (ctx.bounds.width as i32 - w as i32) / 2,
                ctx.bounds.y + (ctx.bounds.height as i32 - h as i32) / 2,
                w,
                h,
            );
            if !card.contains(*pos) {
                ctx.emit_command(CommandId::new("dialog.cancel"));
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let dlg_max = env.resolved_theme().recipes.dialog.max_width_px;
        let w = self
            .dialog_size
            .0
            .min(dlg_max)
            .min(bounds.width.saturating_sub(32));
        let h = self.dialog_size.1.min(bounds.height.saturating_sub(32));
        let card = Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + (bounds.height as i32 - h as i32) / 2,
            w,
            h,
        );
        let footer = Rect::new(
            card.x + 18,
            card.bottom() - 56,
            card.width.saturating_sub(36),
            40,
        );
        if children.is_empty() {
            return Vec::new();
        }
        let cw = footer
            .width
            .saturating_sub((children.len().saturating_sub(1) as u32) * 10)
            / children.len() as u32;
        (0..children.len())
            .map(|i| {
                Rect::new(
                    footer.x + (i as u32 * (cw + 10)) as i32,
                    footer.y,
                    cw,
                    footer.height,
                )
            })
            .collect()
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        painter.fill_rect(bounds, ColorRgba::rgba(6, 8, 16, 130));
        let dlg_r = env.resolved_theme().recipes.dialog;
        let w = self
            .dialog_size
            .0
            .min(dlg_r.max_width_px)
            .min(bounds.width.saturating_sub(32));
        let h = self.dialog_size.1.min(bounds.height.saturating_sub(32));
        let card = Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + (bounds.height as i32 - h as i32) / 2,
            w,
            h,
        );
        painter.draw_material_role(
            card,
            dlg_r.surface.radius_px,
            dlg_r.surface.role,
            dlg_r.surface.elevation,
        );
        painter.draw_text(
            card.x + 20,
            card.y + 20,
            &self.title,
            painter.theme().resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px + 3.0,
            Some(card.width.saturating_sub(40)),
        );
        painter.draw_text(
            card.x + 20,
            card.y + 52,
            &self.body,
            painter.theme().resolved().colors.text.secondary,
            FontFace::Sans,
            env.text_base_px,
            Some(card.width.saturating_sub(40)),
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Dialog, &self.title, bounds);
        n.description = Some(self.body.clone());
        Some(n)
    }
}

/// Floating popover wrapper.
pub struct PopoverComponent {
    pub title: Option<String>,
}

impl Component for PopoverComponent {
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
        let pad = env.resolved_theme().recipes.popover.default_padding_px;
        let cw = children.iter().map(|c| c.size.width).max().unwrap_or(180);
        let ch: u32 = children.iter().map(|c| c.size.height).sum();
        let sz = constraints.clamp(cw + pad.saturating_mul(2), ch + pad.saturating_mul(2));
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let pad = env.resolved_theme().recipes.popover.default_padding_px;
        let both = pad.saturating_mul(2);
        vec![
            Rect::new(
                bounds.x + pad as i32,
                bounds.y + pad as i32,
                bounds.width.saturating_sub(both),
                bounds.height.saturating_sub(both)
            );
            children.len()
        ]
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let pop = painter.theme().recipes().popover;
        painter.draw_material_role(bounds, pop.radius_px, pop.role, pop.elevation);
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Popover,
            self.title.as_deref().unwrap_or("Popover"),
            bounds,
        ))
    }
}

/// Lightweight tooltip overlay component.
pub struct TooltipComponent {
    pub text: String,
}

impl Component for TooltipComponent {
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
        let tw = dl_ui::FontAtlas::for_face(FontFace::SansBold)
            .measure_width(&self.text, 11.5)
            .ceil() as u32
            + 18;
        MeasureResult::new(tw.min(constraints.max_w), 28)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let pop = painter.theme().recipes().popover;
        painter.draw_material_role(bounds, pop.radius_px.min(10.0), pop.role, pop.elevation);
        painter.draw_text_centered(
            bounds,
            &self.text,
            painter.theme().resolved().colors.text.primary,
            FontFace::SansBold,
            11.5,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Tooltip,
            &self.text,
            bounds,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPlacement {
    Bottom,
    SideRight,
}

/// Bottom sheet or side sheet overlay with grab handle.
pub struct SheetComponent {
    pub placement: SheetPlacement,
    pub extent_px: u32,
}

impl Component for SheetComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        true
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = event {
            let panel = match self.placement {
                SheetPlacement::Bottom => {
                    let h = self.extent_px.min(ctx.bounds.height.saturating_sub(24));
                    Rect::new(
                        ctx.bounds.x,
                        ctx.bounds.bottom() - h as i32,
                        ctx.bounds.width,
                        h,
                    )
                }
                SheetPlacement::SideRight => {
                    let w = self.extent_px.min(ctx.bounds.width.saturating_sub(24));
                    Rect::new(
                        ctx.bounds.right() - w as i32,
                        ctx.bounds.y,
                        w,
                        ctx.bounds.height,
                    )
                }
            };
            if !panel.contains(*pos) {
                ctx.emit_command(CommandId::new("sheet.dismiss"));
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let pad = env.resolved_theme().recipes.modal.default_padding_px;
        let both = pad.saturating_mul(2);
        let inner = match self.placement {
            SheetPlacement::Bottom => {
                let h = self.extent_px.min(bounds.height.saturating_sub(24));
                Rect::new(
                    bounds.x + pad as i32,
                    bounds.bottom() - h as i32 + pad as i32 + 8,
                    bounds.width.saturating_sub(both),
                    h.saturating_sub(both + 8),
                )
            }
            SheetPlacement::SideRight => {
                let w = self.extent_px.min(bounds.width.saturating_sub(24));
                Rect::new(
                    bounds.right() - w as i32 + pad as i32,
                    bounds.y + pad as i32,
                    w.saturating_sub(both),
                    bounds.height.saturating_sub(both),
                )
            }
        };
        vec![inner; children.len()]
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        painter.fill_rect(bounds, ColorRgba::rgba(6, 8, 16, 110));
        let panel = match self.placement {
            SheetPlacement::Bottom => {
                let h = self.extent_px.min(bounds.height.saturating_sub(24));
                Rect::new(bounds.x, bounds.bottom() - h as i32, bounds.width, h)
            }
            SheetPlacement::SideRight => {
                let w = self.extent_px.min(bounds.width.saturating_sub(24));
                Rect::new(bounds.right() - w as i32, bounds.y, w, bounds.height)
            }
        };
        let modal = painter.theme().recipes().modal;
        painter.draw_material_role(panel, modal.radius_px, modal.role, modal.elevation);
        if self.placement == SheetPlacement::Bottom {
            painter.fill_rounded_rect(
                Rect::new(panel.x + (panel.width as i32 - 44) / 2, panel.y + 8, 44, 4),
                2.0,
                painter.theme().divider(),
                None,
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Dialog, "Sheet", bounds))
    }
}

/// Renders active toast / snackbar notifications with assertive live-region semantics.
pub struct ToastHostComponent {
    pub items: Vec<ToastItem>,
}

impl Component for ToastHostComponent {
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
        let tr = env.resolved_theme().recipes.toast;
        let row_h = 56 + tr.gap_px;
        MeasureResult::new(
            tr.max_width_px.min(constraints.max_w),
            self.items.len() as u32 * row_h,
        )
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let tr = painter.theme().recipes().toast;
        let row_h = 56 + tr.gap_px;
        for (i, item) in self.items.iter().enumerate() {
            let r = Rect::new(
                bounds.x,
                bounds.y + i as i32 * row_h as i32,
                bounds.width,
                56,
            );
            painter.draw_material_role(
                r,
                tr.surface.radius_px,
                tr.surface.role,
                tr.surface.elevation,
            );
            painter.draw_text(
                r.x + 14,
                r.y + 9,
                &item.title,
                painter.theme().resolved().colors.text.primary,
                FontFace::SansBold,
                env.text_base_px,
                Some(r.width.saturating_sub(28)),
            );
            painter.draw_text(
                r.x + 14,
                r.y + 29,
                &item.body,
                painter.theme().resolved().colors.text.secondary,
                FontFace::Sans,
                11.5,
                Some(r.width.saturating_sub(28)),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let first = self.items.first()?;
        let mut n = A11yNode::alert(id.raw(), format!("{}: {}", first.title, first.body), bounds);
        n.live = LiveRegion::Assertive;
        Some(n)
    }
}

/// Command palette fuzzy-filtering registered `CommandDescriptor`s and emitting chosen commands.
pub struct CommandPaletteComponent {
    pub query: String,
    pub commands: Vec<CommandDescriptor>,
    pub selected: usize,
}

impl CommandPaletteComponent {
    pub fn matches(&self) -> Vec<&CommandDescriptor> {
        let mut scored: Vec<(i32, &CommandDescriptor)> = self
            .commands
            .iter()
            .filter_map(|d| fuzzy_score(&self.query, &d.title).map(|s| (s, d)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        scored.into_iter().take(8).map(|(_, d)| d).collect()
    }
}

impl Component for CommandPaletteComponent {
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
        FocusPolicy::Keyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(480u32.min(constraints.max_w), 320u32.min(constraints.max_h))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let dlg_r = theme.recipes().dialog;
        painter.draw_material_role(
            bounds,
            dlg_r.surface.radius_px,
            dlg_r.surface.role,
            dlg_r.surface.elevation,
        );
        let search_r = Rect::new(
            bounds.x + 12,
            bounds.y + 12,
            bounds.width.saturating_sub(24),
            40,
        );
        painter.fill_rounded_rect(
            search_r,
            RadiusScale::DEFAULT.control,
            theme.control_bg(),
            Some(theme.resolved().colors.accent.primary),
        );
        let shown = if self.query.is_empty() {
            "Type a command..."
        } else {
            &self.query
        };
        painter.draw_text_vcentered(
            Rect::new(
                search_r.x + 12,
                search_r.y,
                search_r.width.saturating_sub(24),
                search_r.height,
            ),
            shown,
            if self.query.is_empty() {
                theme.resolved().colors.text.tertiary
            } else {
                theme.resolved().colors.text.primary
            },
            FontFace::Sans,
            env.text_base_px,
        );
        for (i, cmd) in self.matches().into_iter().enumerate() {
            let row = Rect::new(
                bounds.x + 12,
                search_r.bottom() + 8 + i as i32 * 34,
                bounds.width.saturating_sub(24),
                32,
            );
            if i == self.selected {
                painter.fill_rounded_rect(row, 7.0, theme.resolved().colors.accent.primary, None);
            }
            let fg = if i == self.selected {
                theme.resolved().colors.accent.primary.on_color()
            } else if !cmd.enabled {
                theme.resolved().colors.text.tertiary
            } else {
                theme.resolved().colors.text.primary
            };
            painter.draw_text_vcentered(
                Rect::new(row.x + 10, row.y, row.width.saturating_sub(96), row.height),
                &cmd.title,
                fg,
                FontFace::Sans,
                env.text_base_px,
            );
            if let Some(sc) = &cmd.shortcut {
                painter.draw_text_vcentered(
                    Rect::new(row.right() - 80, row.y, 72, row.height),
                    &sc.display,
                    fg,
                    FontFace::Mono,
                    10.5,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::KeyDown {
            keycode: code,
            modifiers,
            text,
            ..
        } = event
        {
            let len = self.matches().len();
            match *code {
                keycode::DOWN if len > 0 => {
                    self.selected = (self.selected + 1) % len;
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                keycode::UP if len > 0 => {
                    self.selected = (self.selected + len - 1) % len;
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                keycode::ENTER => {
                    if let Some(cmd) = self.matches().get(self.selected) {
                        if cmd.enabled {
                            ctx.emit_command(cmd.id.clone());
                            return EventOutcome::StopPropagation;
                        }
                    }
                }
                keycode::BACKSPACE => {
                    self.query.pop();
                    self.selected = 0;
                    ctx.dirty.insert(DirtyFlags::PAINT);
                    return EventOutcome::StopPropagation;
                }
                _ => {
                    if let Some(t) = text {
                        self.query.push_str(t);
                        self.selected = 0;
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    } else if let Some(ch) = keycode::evdev_to_char(*code, modifiers.shift) {
                        self.query.push(ch);
                        self.selected = 0;
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Dialog,
            "Command Palette",
            bounds,
        ))
    }
}

/// Inline validation or error strip rendered beneath form controls.
pub struct InlineErrorComponent {
    pub message: String,
}

impl InlineErrorComponent {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl Component for InlineErrorComponent {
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
        let h = if self.message.is_empty() { 0 } else { 22 };
        MeasureResult::new(constraints.max_w, h)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        if self.message.is_empty() {
            return;
        }
        let err = painter.theme().resolved().colors.status.error;
        painter.draw_icon(
            Rect::new(bounds.x, bounds.y + 3, 14, 14),
            IconName::Warning,
            IconVariant::Outline,
            err,
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 20,
                bounds.y,
                bounds.width.saturating_sub(20),
                bounds.height,
            ),
            &self.message,
            err,
            FontFace::Sans,
            env.text_base_px - 1.5,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        if self.message.is_empty() {
            return None;
        }
        let mut n = A11yNode::new(id.raw(), A11yRole::Alert, &self.message, bounds);
        n.live = LiveRegion::Assertive;
        Some(n)
    }
}

/// Dismissible informational/warning/error status banner with optional action command.
pub struct BannerComponent {
    pub title: String,
    pub body: String,
    pub kind: DialogKind,
    pub dismissed: bool,
    pub action_label: Option<String>,
    pub action_command: Option<CommandId>,
}

impl BannerComponent {
    pub fn new(kind: DialogKind, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            kind,
            dismissed: false,
            action_label: None,
            action_command: None,
        }
    }

    pub fn action(mut self, label: impl Into<String>, cmd: impl Into<CommandId>) -> Self {
        self.action_label = Some(label.into());
        self.action_command = Some(cmd.into());
        self
    }
}

impl Component for BannerComponent {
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
        if self.dismissed {
            return MeasureResult::new(constraints.max_w, 0);
        }
        MeasureResult::new(constraints.max_w, env.min_hit_target().max(48))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        if self.dismissed {
            return;
        }
        let theme = *painter.theme();
        let bn_r = theme.recipes().banner;
        let tint = match self.kind {
            DialogKind::Error => theme.resolved().colors.status.error,
            DialogKind::Warning => theme.resolved().colors.status.warning,
            _ => theme.resolved().colors.accent.primary,
        };
        painter.fill_rounded_rect(
            bounds,
            bn_r.radius_px,
            tint.with_alpha(38),
            Some(tint.with_alpha(120)),
        );
        let text = if self.body.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.title, self.body)
        };
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + bn_r.pad_x_px as i32,
                bounds.y,
                bounds.width.saturating_sub(110),
                bounds.height,
            ),
            &text,
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
        if let Some(ref lbl) = self.action_label {
            painter.draw_text_vcentered(
                Rect::new(bounds.right() - 96, bounds.y, 64, bounds.height),
                lbl,
                tint,
                FontFace::SansBold,
                env.text_base_px - 1.0,
            );
        }
        painter.draw_icon(
            Rect::new(
                bounds.right() - 26,
                bounds.y + (bounds.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::WindowClose,
            IconVariant::Outline,
            theme.resolved().colors.text.secondary,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if self.dismissed || ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } = event {
            if pos.x >= ctx.bounds.right() - 32 {
                self.dismissed = true;
                ctx.dirty
                    .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                return EventOutcome::StopPropagation;
            }
            if let Some(ref cmd) = self.action_command {
                ctx.emit_command(cmd.clone());
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        if self.dismissed {
            return None;
        }
        let mut n = A11yNode::new(id.raw(), A11yRole::Alert, &self.title, bounds);
        n.live = LiveRegion::Polite;
        Some(n)
    }
}

/// System print panel offering printer selection, copy count stepper, and Print/Cancel commands.
pub struct PrintPanelComponent {
    pub document_title: String,
    pub printers: Vec<String>,
    pub selected_printer: usize,
    pub copies: u16,
    pub print_command: Option<CommandId>,
    pub cancel_command: Option<CommandId>,
}

impl PrintPanelComponent {
    pub fn new(document_title: impl Into<String>, printers: Vec<String>) -> Self {
        let list = if printers.is_empty() {
            vec!["Default Printer".into()]
        } else {
            printers
        };
        Self {
            document_title: document_title.into(),
            printers: list,
            selected_printer: 0,
            copies: 1,
            print_command: Some(CommandId::new("print.submit")),
            cancel_command: Some(CommandId::new("print.cancel")),
        }
    }

    pub fn selected_printer_name(&self) -> &str {
        self.printers
            .get(self.selected_printer)
            .map(String::as_str)
            .unwrap_or("Default Printer")
    }
}

impl Component for PrintPanelComponent {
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
        MeasureResult::new(constraints.max_w.clamp(260, 360), 178)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        painter.draw_material(
            bounds,
            RadiusScale::DEFAULT.panel,
            MaterialClass::Modal,
            ElevationToken::HIGH,
        );
        painter.draw_text(
            bounds.x + 16,
            bounds.y + 12,
            &format!("Print — {}", self.document_title),
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px + 1.0,
            Some(bounds.width.saturating_sub(32)),
        );
        painter.fill_rounded_rect(
            Rect::new(
                bounds.x + 16,
                bounds.y + 42,
                bounds.width.saturating_sub(32),
                34,
            ),
            8.0,
            theme.control_bg(),
            Some(theme.divider()),
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 26,
                bounds.y + 42,
                bounds.width.saturating_sub(52),
                34,
            ),
            &format!("Printer: {}", self.selected_printer_name()),
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
        painter.fill_rounded_rect(
            Rect::new(
                bounds.x + 16,
                bounds.y + 84,
                bounds.width.saturating_sub(32),
                34,
            ),
            8.0,
            theme.control_bg(),
            Some(theme.divider()),
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 26,
                bounds.y + 84,
                bounds.width.saturating_sub(52),
                34,
            ),
            &format!("Copies: -   {}   +", self.copies),
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
        let half = (bounds.width.saturating_sub(40)) / 2;
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 16, bounds.y + 130, half, 34),
            8.0,
            theme.control_hover(),
            None,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 16, bounds.y + 130, half, 34),
            "Cancel",
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 24 + half as i32, bounds.y + 130, half, 34),
            8.0,
            theme.resolved().colors.accent.primary,
            None,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 24 + half as i32, bounds.y + 130, half, 34),
            "Print",
            theme.resolved().colors.accent.primary.on_color(),
            FontFace::SansBold,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                let ry = pos.y - ctx.bounds.y;
                if (42..76).contains(&ry) {
                    self.selected_printer = (self.selected_printer + 1) % self.printers.len();
                } else if (84..118).contains(&ry) {
                    if pos.x < ctx.bounds.x + ctx.bounds.width as i32 / 2 {
                        self.copies = self.copies.saturating_sub(1).max(1);
                    } else {
                        self.copies = (self.copies + 1).min(99);
                    }
                } else if ry >= 126 {
                    if pos.x < ctx.bounds.x + ctx.bounds.width as i32 / 2 {
                        if let Some(ref c) = self.cancel_command {
                            ctx.emit_command(c.clone());
                        }
                    } else if let Some(ref c) = self.print_command {
                        ctx.emit_command(c.clone());
                    }
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::UP | keycode::RIGHT,
                ..
            } => {
                self.copies = (self.copies + 1).min(99);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::DOWN | keycode::LEFT,
                ..
            } => {
                self.copies = self.copies.saturating_sub(1).max(1);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::ESC,
                ..
            } => {
                if let Some(ref c) = self.cancel_command {
                    ctx.emit_command(c.clone());
                }
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::ENTER,
                ..
            } => {
                if let Some(ref c) = self.print_command {
                    ctx.emit_command(c.clone());
                }
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Dialog, "Print Panel", bounds);
        n.focused = state.focused;
        n.value_text = Some(format!("{} x{}", self.selected_printer_name(), self.copies));
        Some(n)
    }
}

/// Interactive color panel combining RGB channel bars, curated swatches, and hex readout.
pub struct ColorPanelComponent {
    pub color: ColorRgba,
    pub swatches: Vec<ColorRgba>,
    pub on_change: Option<Box<dyn FnMut(ColorRgba)>>,
}

impl ColorPanelComponent {
    pub fn new(initial: ColorRgba) -> Self {
        Self {
            color: initial,
            swatches: vec![
                ColorRgba::rgb(10, 132, 255),
                ColorRgba::rgb(175, 82, 222),
                ColorRgba::rgb(255, 45, 146),
                ColorRgba::rgb(255, 69, 58),
                ColorRgba::rgb(255, 159, 10),
                ColorRgba::rgb(48, 209, 88),
            ],
            on_change: None,
        }
    }

    pub fn hex(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}",
            self.color.r, self.color.g, self.color.b
        )
    }
}

impl Component for ColorPanelComponent {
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
        MeasureResult::new(constraints.max_w.clamp(200, 280), 156)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        painter.draw_material(
            bounds,
            RadiusScale::DEFAULT.panel,
            MaterialClass::Floating,
            ElevationToken::MEDIUM,
        );
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 14, bounds.y + 14, 48, 30),
            8.0,
            self.color,
            Some(theme.divider()),
        );
        painter.draw_text_vcentered(
            Rect::new(bounds.x + 72, bounds.y + 14, 120, 30),
            &self.hex(),
            theme.resolved().colors.text.primary,
            FontFace::Mono,
            13.0,
        );
        // R / G / B bars
        let channels = [
            (self.color.r, ColorRgba::rgb(255, 69, 58)),
            (self.color.g, ColorRgba::rgb(48, 209, 88)),
            (self.color.b, ColorRgba::rgb(10, 132, 255)),
        ];
        let bw = bounds.width.saturating_sub(28);
        for (i, (val, tint)) in channels.iter().enumerate() {
            let y = bounds.y + 56 + i as i32 * 22;
            painter.fill_rounded_rect(
                Rect::new(bounds.x + 14, y, bw, 10),
                5.0,
                theme.track_off(),
                None,
            );
            let fw = (bw as f32 * (*val as f32 / 255.0)) as u32;
            if fw > 0 {
                painter.fill_rounded_rect(Rect::new(bounds.x + 14, y, fw, 10), 5.0, *tint, None);
            }
        }
        // Swatches
        for (i, sw) in self.swatches.iter().enumerate() {
            let x = bounds.x + 14 + i as i32 * 32;
            if x + 24 > bounds.right() {
                break;
            }
            painter.fill_rounded_rect(
                Rect::new(x, bounds.y + 122, 24, 22),
                6.0,
                *sw,
                Some(theme.divider()),
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let mut changed = false;
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                let ry = pos.y - ctx.bounds.y;
                if (50..118).contains(&ry) {
                    let frac = ((pos.x - (ctx.bounds.x + 14)) as f32
                        / ctx.bounds.width.saturating_sub(28).max(1) as f32)
                        .clamp(0.0, 1.0);
                    let byte = (frac * 255.0).round() as u8;
                    if ry < 72 {
                        self.color.r = byte;
                    } else if ry < 94 {
                        self.color.g = byte;
                    } else {
                        self.color.b = byte;
                    }
                    changed = true;
                } else if ry >= 118 {
                    let idx = ((pos.x - (ctx.bounds.x + 14)).max(0) / 32) as usize;
                    if let Some(&sw) = self.swatches.get(idx) {
                        self.color = sw;
                        changed = true;
                    }
                }
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            } => {
                self.color.b = self.color.b.saturating_add(16);
                changed = true;
            }
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            } => {
                self.color.b = self.color.b.saturating_sub(16);
                changed = true;
            }
            _ => return EventOutcome::Ignored,
        }
        if changed {
            if let Some(cb) = &mut self.on_change {
                cb(self.color);
            }
            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Dialog, "Color Panel", bounds);
        n.focused = state.focused;
        n.value_text = Some(self.hex());
        Some(n)
    }
}

/// Item descriptor for optional radial contextual menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadialMenuItem {
    pub label: String,
    pub icon: Option<IconName>,
    pub command: CommandId,
}

/// Optional radial contextual menu centered around a pointer/touch origin.
/// Complements (never replaces) standard `MenuViewComponent` popups.
pub struct RadialMenuComponent {
    pub items: Vec<RadialMenuItem>,
    pub selected: Option<usize>,
    pub open: bool,
    pub cancel_command: Option<CommandId>,
}

impl RadialMenuComponent {
    pub fn new(items: Vec<RadialMenuItem>) -> Self {
        Self {
            items,
            selected: None,
            open: true,
            cancel_command: None,
        }
    }

    pub fn hit_sector(&self, bounds: Rect, pos: dl_core::Point) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        let cx = bounds.x + bounds.width as i32 / 2;
        let cy = bounds.y + bounds.height as i32 / 2;
        let dx = (pos.x - cx) as f32;
        let dy = (pos.y - cy) as f32;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 24.0 || dist > (bounds.width.min(bounds.height) as f32 * 0.52) {
            return None;
        }
        let mut angle = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
        if angle < 0.0 {
            angle += std::f32::consts::TAU;
        }
        let step = std::f32::consts::TAU / self.items.len() as f32;
        Some(((angle / step).floor() as usize).min(self.items.len() - 1))
    }
}

impl Component for RadialMenuComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        self.open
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
        if !self.open {
            return MeasureResult::new(0, 0);
        }
        let d = 220u32.min(constraints.max_w).min(constraints.max_h);
        MeasureResult::new(d, d)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        if !self.open || self.items.is_empty() {
            return;
        }
        let theme = *painter.theme();
        let cx = bounds.x + bounds.width as i32 / 2;
        let cy = bounds.y + bounds.height as i32 / 2;
        let radius = (bounds.width.min(bounds.height) as f32 * 0.34).max(40.0);
        painter.draw_material(
            bounds,
            bounds.width.min(bounds.height) as f32 / 2.0,
            MaterialClass::Floating,
            ElevationToken::HIGH,
        );
        let count = self.items.len();
        for (i, item) in self.items.iter().enumerate() {
            let theta = -std::f32::consts::FRAC_PI_2
                + (i as f32 + 0.5) * (std::f32::consts::TAU / count as f32);
            let px = cx + (radius * theta.cos()).round() as i32 - 34;
            let py = cy + (radius * theta.sin()).round() as i32 - 16;
            let pill = Rect::new(px, py, 68, 32);
            let active = self.selected == Some(i);
            let bg = if active {
                theme.resolved().colors.accent.primary
            } else {
                theme.control_bg()
            };
            let fg = if active {
                theme.resolved().colors.accent.primary.on_color()
            } else {
                theme.resolved().colors.text.primary
            };
            painter.fill_rounded_rect(pill, 16.0, bg, Some(theme.divider()));
            painter.draw_text_centered(
                pill,
                &item.label,
                fg,
                FontFace::SansBold,
                (env.text_base_px - 1.5).max(10.0),
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if !self.open || ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerMove { pos, .. } => {
                let next = self.hit_sector(ctx.bounds, *pos);
                if next != self.selected {
                    self.selected = next;
                    ctx.request_repaint();
                }
                EventOutcome::Handled
            }
            UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } => {
                if let Some(idx) = self.hit_sector(ctx.bounds, *pos) {
                    if let Some(item) = self.items.get(idx) {
                        self.open = false;
                        ctx.emit_command(item.command.clone());
                        ctx.dirty
                            .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        return EventOutcome::StopPropagation;
                    }
                }
                self.open = false;
                if let Some(ref c) = self.cancel_command {
                    ctx.emit_command(c.clone());
                }
                ctx.dirty
                    .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. } => match *code {
                keycode::RIGHT | keycode::DOWN if !self.items.is_empty() => {
                    self.selected = Some(
                        self.selected
                            .map(|i| (i + 1) % self.items.len())
                            .unwrap_or(0),
                    );
                    ctx.request_repaint();
                    EventOutcome::StopPropagation
                }
                keycode::LEFT | keycode::UP if !self.items.is_empty() => {
                    let n = self.items.len();
                    self.selected = Some(self.selected.map(|i| (i + n - 1) % n).unwrap_or(n - 1));
                    ctx.request_repaint();
                    EventOutcome::StopPropagation
                }
                keycode::ENTER => {
                    if let Some(idx) = self.selected {
                        if let Some(item) = self.items.get(idx) {
                            self.open = false;
                            ctx.emit_command(item.command.clone());
                            ctx.dirty.insert(
                                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                            );
                            return EventOutcome::StopPropagation;
                        }
                    }
                    EventOutcome::Ignored
                }
                keycode::ESC => {
                    self.open = false;
                    if let Some(ref c) = self.cancel_command {
                        ctx.emit_command(c.clone());
                    }
                    ctx.dirty
                        .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                    EventOutcome::StopPropagation
                }
                _ => EventOutcome::Ignored,
            },
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        if !self.open {
            return None;
        }
        let mut n = A11yNode::new(id.raw(), A11yRole::Menu, "Radial Menu", bounds);
        n.focused = state.focused;
        n.value_text = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|it| it.label.clone());
        Some(n)
    }
}

#[cfg(test)]
mod specialized_tests {
    use super::*;
    use crate::components::{
        CalendarGridComponent, ComboBoxComponent, FontPickerComponent, MediaControlsComponent,
    };
    use crate::runtime::{ComponentTree, Environment, Modifiers, PointerKind};
    use dl_core::{Point, Size};

    #[test]
    fn t3_6_specialized_components_handle_input_and_emit_a11y() {
        let mut tree = ComponentTree::new(Environment::default());
        let root = tree.insert(crate::components::StackComponent::column(4));
        tree.set_root(root);
        let fp = tree.insert(FontPickerComponent::new(
            vec!["Inter".into(), "JetBrains Mono".into()],
            14,
            false,
        ));
        let cb = tree.insert(ComboBoxComponent::new(
            "Choice",
            vec!["Alpha".into(), "Beta".into()],
        ));
        let cal = tree.insert(CalendarGridComponent::new(2024, 2, 28));
        assert_eq!(CalendarGridComponent::days_in_month(2024, 2), 29);
        assert_eq!(CalendarGridComponent::days_in_month(2025, 2), 28);
        let mc = tree.insert(MediaControlsComponent::new("Track 1"));
        let cp = tree.insert(ColorPanelComponent::new(ColorRgba::rgb(10, 20, 30)));
        tree.set_children(root, vec![fp, cb, cal, mc, cp]);
        assert_eq!(
            tree.get::<ColorPanelComponent>(cp).unwrap().hex(),
            "#0A141E"
        );

        // Trigger keyboard interactions directly on mounted controls.
        tree.set_focus(cal);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::RIGHT,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        assert_eq!(
            tree.get::<CalendarGridComponent>(cal).unwrap().selected_day,
            29
        );

        tree.set_focus(mc);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::SPACE,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        assert!(tree.get::<MediaControlsComponent>(mc).unwrap().playing);

        tree.set_focus(fp);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::ENTER,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        assert!(tree.get::<FontPickerComponent>(fp).unwrap().bold);

        tree.set_focus(cp);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::RIGHT,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        assert_eq!(tree.get::<ColorPanelComponent>(cp).unwrap().color.b, 46);

        tree.set_focus(cb);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::DOWN,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        assert!(tree.get::<ComboBoxComponent>(cb).unwrap().open);

        // PrintPanel is a modal dialog; attach directly as active root to verify modal routing.
        let pp = tree.insert(PrintPanelComponent::new(
            "Doc",
            vec!["PDF".into(), "Laser".into()],
        ));
        tree.set_root(pp);
        tree.set_focus(pp);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::UP,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        assert_eq!(tree.get::<PrintPanelComponent>(pp).unwrap().copies, 2);
        tree.layout(Size::new(360, 200));
        assert!(tree
            .last_a11y_tree
            .nodes
            .iter()
            .any(|n| n.label == "Print Panel"));
        let _ = (PointerKind::Mouse, Point { x: 0, y: 0 });
    }

    #[test]
    fn sparkline_radial_menu_clipboard_history_and_dnd_work() {
        let mut tree = ComponentTree::new(Environment::default());
        let spark = tree.insert(crate::components::SparklineComponent::new(
            "CPU",
            vec![0.1, 0.5, 0.92],
        ));
        assert_eq!(
            tree.get::<crate::components::SparklineComponent>(spark)
                .unwrap()
                .latest_pct(),
            Some(92)
        );
        let radial = tree.insert(RadialMenuComponent::new(vec![
            RadialMenuItem {
                label: "Copy".into(),
                icon: None,
                command: CommandId::new("edit.copy"),
            },
            RadialMenuItem {
                label: "Paste".into(),
                icon: None,
                command: CommandId::new("edit.paste"),
            },
            RadialMenuItem {
                label: "Cut".into(),
                icon: None,
                command: CommandId::new("edit.cut"),
            },
        ]));
        tree.set_root(radial);
        tree.layout(Size::new(240, 240));
        tree.set_focus(radial);
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::RIGHT,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::ENTER,
            text: None,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
        let cmds = tree.take_commands();
        assert_eq!(cmds, vec![CommandId::new("edit.copy")]);
        assert!(!tree.get::<RadialMenuComponent>(radial).unwrap().open);

        let mut clip = crate::system_ui::ClipboardHistory::new(4);
        clip.push("alpha");
        clip.push("beta");
        clip.push("alpha");
        assert_eq!(clip.entries().len(), 2);
        assert_eq!(clip.search("bet").len(), 1);
        clip.remove(1);
        assert_eq!(clip.entries().len(), 1);
        clip.clear();
        assert!(clip.entries().is_empty());

        let mut dnd = crate::gestures::DragDropSession::begin(
            "file:///a.txt",
            "text/uri-list",
            (10, 10),
            true,
        );
        assert!(!dnd.offer_target(1, &["image/png"]));
        assert!(dnd.offer_target(2, &["text/uri-list"]));
        assert_eq!(
            dnd.finish(),
            Some((2, "text/uri-list".into(), "file:///a.txt".into()))
        );
    }
}
