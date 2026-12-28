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
use crate::runtime::event::{keycode, EventOutcome, EventPhase, PointerButton, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::menu::ResolvedMenuEntry;
use crate::runtime::painter::Painter;
use crate::runtime::tree::{Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction};
use crate::tokens::{ElevationToken, RadiusScale};

/// Command-backed menu popup supporting separators, disabled rows, checkmarks,
/// shortcut hints, and submenu indicators.
pub struct MenuViewComponent {
    pub entries: Vec<ResolvedMenuEntry>,
    pub hovered_index: Option<usize>,
}

impl Component for MenuViewComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::PointerAndKeyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        let h: u32 = self.entries.iter().map(|e| if matches!(e, ResolvedMenuEntry::Separator) { 9 } else { 34 }).sum::<u32>() + 12;
        MeasureResult::new(240u32.min(constraints.max_w), h.min(constraints.max_h))
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, env: &Environment) {
        let theme = *painter.theme();
        painter.draw_material(bounds, RadiusScale::DEFAULT.menu, MaterialClass::Floating, ElevationToken::HIGH);
        let mut y = bounds.y + 6;
        for (idx, entry) in self.entries.iter().enumerate() {
            match entry {
                ResolvedMenuEntry::Separator => {
                    painter.fill_rect(Rect::new(bounds.x + 10, y + 4, bounds.width.saturating_sub(20), 1), theme.divider);
                    y += 9;
                }
                ResolvedMenuEntry::Action { label, shortcut, icon, enabled, checked, .. } => {
                    let row = Rect::new(bounds.x + 6, y, bounds.width.saturating_sub(12), 32);
                    if self.hovered_index == Some(idx) && *enabled {
                        painter.fill_rounded_rect(row, 7.0, theme.tokens.accent, None);
                    }
                    let fg = if !enabled { theme.tokens.text_tertiary } else if self.hovered_index == Some(idx) { theme.tokens.accent.on_color() } else { theme.tokens.text_primary };
                    let mut x = row.x + 10;
                    if let Some(ch) = checked {
                        if *ch { painter.draw_icon(Rect::new(x, row.y + 9, 14, 14), IconName::Check, IconVariant::Outline, fg); }
                        x += 20;
                    } else if let Some(ic) = icon {
                        painter.draw_icon(Rect::new(x, row.y + 9, 14, 14), *ic, IconVariant::Outline, fg);
                        x += 20;
                    }
                    painter.draw_text_vcentered(Rect::new(x, row.y, row.width.saturating_sub(92), row.height), label, fg, FontFace::Sans, env.text_base_px);
                    if let Some(sc) = shortcut {
                        painter.draw_text_vcentered(Rect::new(row.right() - 78, row.y, 70, row.height), sc, if self.hovered_index == Some(idx) { fg } else { theme.tokens.text_tertiary }, FontFace::Mono, 10.5);
                    }
                    y += 34;
                }
                ResolvedMenuEntry::Submenu { title, icon, .. } => {
                    let row = Rect::new(bounds.x + 6, y, bounds.width.saturating_sub(12), 32);
                    let mut x = row.x + 10;
                    if let Some(ic) = icon {
                        painter.draw_icon(Rect::new(x, row.y + 9, 14, 14), *ic, IconVariant::Outline, theme.tokens.text_primary);
                        x += 20;
                    }
                    painter.draw_text_vcentered(Rect::new(x, row.y, row.width.saturating_sub(48), row.height), title, theme.tokens.text_primary, FontFace::Sans, env.text_base_px);
                    painter.draw_icon(Rect::new(row.right() - 20, row.y + 10, 12, 12), IconName::ChevronRight, IconVariant::Outline, theme.tokens.text_secondary);
                    y += 34;
                }
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target { return EventOutcome::Ignored; }
        let row_at = |entries: &[ResolvedMenuEntry], base_y: i32, py: i32| -> Option<usize> {
            let mut y = base_y + 6;
            for (i, e) in entries.iter().enumerate() {
                let h = if matches!(e, ResolvedMenuEntry::Separator) { 9 } else { 34 };
                if py >= y && py < y + h { return Some(i); }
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
            UiEvent::PointerUp { pos, button: PointerButton::Primary, .. } | UiEvent::TouchUp { pos, .. } => {
                if let Some(idx) = row_at(&self.entries, ctx.bounds.y, pos.y) {
                    if let Some(ResolvedMenuEntry::Action { command, enabled: true, .. }) = self.entries.get(idx) {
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
        Self { kind, title: title.into(), body: body.into(), dialog_size: (400, 200) }
    }
}

impl Component for DialogComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn is_modal_scope(&self) -> bool { true }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::None }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let w = self.dialog_size.0.min(bounds.width.saturating_sub(32));
        let h = self.dialog_size.1.min(bounds.height.saturating_sub(32));
        let card = Rect::new(bounds.x + (bounds.width as i32 - w as i32) / 2, bounds.y + (bounds.height as i32 - h as i32) / 2, w, h);
        let footer = Rect::new(card.x + 18, card.bottom() - 56, card.width.saturating_sub(36), 40);
        if children.is_empty() { return Vec::new(); }
        let cw = footer.width.saturating_sub((children.len().saturating_sub(1) as u32) * 10) / children.len() as u32;
        (0..children.len())
            .map(|i| Rect::new(footer.x + (i as u32 * (cw + 10)) as i32, footer.y, cw, footer.height))
            .collect()
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, env: &Environment) {
        painter.fill_rect(bounds, ColorRgba::rgba(6, 8, 16, 130));
        let w = self.dialog_size.0.min(bounds.width.saturating_sub(32));
        let h = self.dialog_size.1.min(bounds.height.saturating_sub(32));
        let card = Rect::new(bounds.x + (bounds.width as i32 - w as i32) / 2, bounds.y + (bounds.height as i32 - h as i32) / 2, w, h);
        painter.draw_material(card, RadiusScale::DEFAULT.panel, MaterialClass::Modal, ElevationToken::MODAL);
        painter.draw_text(card.x + 20, card.y + 20, &self.title, painter.theme().tokens.text_primary, FontFace::SansBold, env.text_base_px + 3.0, Some(card.width.saturating_sub(40)));
        painter.draw_text(card.x + 20, card.y + 52, &self.body, painter.theme().tokens.text_secondary, FontFace::Sans, env.text_base_px, Some(card.width.saturating_sub(40)));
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
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    fn measure(&mut self, constraints: LayoutConstraints, children: &[MeasureResult], _: &Environment) -> MeasureResult {
        let cw = children.iter().map(|c| c.size.width).max().unwrap_or(180);
        let ch: u32 = children.iter().map(|c| c.size.height).sum();
        let sz = constraints.clamp(cw + 20, ch + 20);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        vec![Rect::new(bounds.x + 10, bounds.y + 10, bounds.width.saturating_sub(20), bounds.height.saturating_sub(20)); children.len()]
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        painter.draw_material(bounds, RadiusScale::DEFAULT.menu, MaterialClass::Floating, ElevationToken::HIGH);
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Popover, self.title.as_deref().unwrap_or("Popover"), bounds))
    }
}

/// Lightweight tooltip overlay component.
pub struct TooltipComponent {
    pub text: String,
}

impl Component for TooltipComponent {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        let tw = dl_ui::FontAtlas::for_face(FontFace::SansBold).measure_width(&self.text, 11.5).ceil() as u32 + 18;
        MeasureResult::new(tw.min(constraints.max_w), 28)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        painter.draw_material(bounds, 8.0, MaterialClass::Floating, ElevationToken::MEDIUM);
        painter.draw_text_centered(bounds, &self.text, painter.theme().tokens.text_primary, FontFace::SansBold, 11.5);
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Tooltip, &self.text, bounds))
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
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn is_modal_scope(&self) -> bool { true }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let inner = match self.placement {
            SheetPlacement::Bottom => {
                let h = self.extent_px.min(bounds.height.saturating_sub(24));
                Rect::new(bounds.x + 16, bounds.bottom() - h as i32 + 24, bounds.width.saturating_sub(32), h.saturating_sub(32))
            }
            SheetPlacement::SideRight => {
                let w = self.extent_px.min(bounds.width.saturating_sub(24));
                Rect::new(bounds.right() - w as i32 + 16, bounds.y + 16, w.saturating_sub(32), bounds.height.saturating_sub(32))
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
        painter.draw_material(panel, RadiusScale::DEFAULT.panel, MaterialClass::Modal, ElevationToken::HIGH);
        if self.placement == SheetPlacement::Bottom {
            painter.fill_rounded_rect(Rect::new(panel.x + (panel.width as i32 - 44) / 2, panel.y + 8, 44, 4), 2.0, painter.theme().divider, None);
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
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        MeasureResult::new(320u32.min(constraints.max_w), self.items.len() as u32 * 64)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, env: &Environment) {
        for (i, item) in self.items.iter().enumerate() {
            let r = Rect::new(bounds.x, bounds.y + i as i32 * 64, bounds.width, 56);
            painter.draw_material(r, RadiusScale::DEFAULT.card, MaterialClass::Floating, ElevationToken::HIGH);
            painter.draw_text(r.x + 14, r.y + 9, &item.title, painter.theme().tokens.text_primary, FontFace::SansBold, env.text_base_px, Some(r.width.saturating_sub(28)));
            painter.draw_text(r.x + 14, r.y + 29, &item.body, painter.theme().tokens.text_secondary, FontFace::Sans, 11.5, Some(r.width.saturating_sub(28)));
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
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn is_modal_scope(&self) -> bool { true }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::Keyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        MeasureResult::new(480u32.min(constraints.max_w), 320u32.min(constraints.max_h))
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, env: &Environment) {
        let theme = *painter.theme();
        painter.draw_material(bounds, RadiusScale::DEFAULT.panel, MaterialClass::Modal, ElevationToken::MODAL);
        let search_r = Rect::new(bounds.x + 12, bounds.y + 12, bounds.width.saturating_sub(24), 40);
        painter.fill_rounded_rect(search_r, RadiusScale::DEFAULT.control, theme.control_bg, Some(theme.tokens.accent));
        let shown = if self.query.is_empty() { "Type a command..." } else { &self.query };
        painter.draw_text_vcentered(Rect::new(search_r.x + 12, search_r.y, search_r.width.saturating_sub(24), search_r.height), shown, if self.query.is_empty() { theme.tokens.text_tertiary } else { theme.tokens.text_primary }, FontFace::Sans, env.text_base_px);
        for (i, cmd) in self.matches().into_iter().enumerate() {
            let row = Rect::new(bounds.x + 12, search_r.bottom() + 8 + i as i32 * 34, bounds.width.saturating_sub(24), 32);
            if i == self.selected {
                painter.fill_rounded_rect(row, 7.0, theme.tokens.accent, None);
            }
            let fg = if i == self.selected { theme.tokens.accent.on_color() } else if !cmd.enabled { theme.tokens.text_tertiary } else { theme.tokens.text_primary };
            painter.draw_text_vcentered(Rect::new(row.x + 10, row.y, row.width.saturating_sub(96), row.height), &cmd.title, fg, FontFace::Sans, env.text_base_px);
            if let Some(sc) = &cmd.shortcut {
                painter.draw_text_vcentered(Rect::new(row.right() - 80, row.y, 72, row.height), &sc.display, fg, FontFace::Mono, 10.5);
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if let UiEvent::KeyDown { keycode: code, modifiers, text, .. } = event {
            let len = self.matches().len();
            match *code {
                keycode::DOWN if len > 0 => { self.selected = (self.selected + 1) % len; ctx.request_repaint(); return EventOutcome::StopPropagation; }
                keycode::UP if len > 0 => { self.selected = (self.selected + len - 1) % len; ctx.request_repaint(); return EventOutcome::StopPropagation; }
                keycode::ENTER => {
                    if let Some(cmd) = self.matches().get(self.selected) {
                        if cmd.enabled {
                            ctx.emit_command(cmd.id.clone());
                            return EventOutcome::StopPropagation;
                        }
                    }
                }
                keycode::BACKSPACE => { self.query.pop(); self.selected = 0; ctx.dirty.insert(DirtyFlags::PAINT); return EventOutcome::StopPropagation; }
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
        Some(A11yNode::new(id.raw(), A11yRole::Dialog, "Command Palette", bounds))
    }
}
