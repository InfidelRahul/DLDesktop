// SPDX-License-Identifier: MIT OR Apache-2.0
//! Foundational retained UI elements completing the DLKit basic component library:
//! `FabComponent`, `ToggleButtonComponent`, `BadgeComponent`, `ChipComponent`,
//! `AvatarComponent`, `IconComponent`, and `ImageContainerComponent`.
//!
//! Every component uses semantic `ResolvedTheme` colors (via `KitTheme`), supports
//! keyboard/pointer/touch activation where interactive, and emits accurate
//! `A11yNode` semantics.

use std::any::Any;
use std::sync::Arc;

use dl_core::{ColorRgba, Rect};
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{IconName, IconVariant};
use crate::runtime::command::CommandId;
use crate::runtime::event::{
    keycode, A11yAction, EventOutcome, EventPhase, PointerButton, UiEvent,
};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::tokens::{ElevationToken, RadiusScale};

/// Elevated floating action button (icon-only circular or extended pill).
pub struct FabComponent {
    pub icon: IconName,
    pub label: Option<String>,
    pub command: Option<CommandId>,
    pub on_click: Option<Box<dyn FnMut()>>,
}

impl FabComponent {
    pub fn new(icon: IconName) -> Self {
        Self {
            icon,
            label: None,
            command: None,
            on_click: None,
        }
    }

    pub fn extended(icon: IconName, label: impl Into<String>) -> Self {
        Self {
            icon,
            label: Some(label.into()),
            command: None,
            on_click: None,
        }
    }

    pub fn command(mut self, cmd: impl Into<CommandId>) -> Self {
        self.command = Some(cmd.into());
        self
    }

    pub fn on_click(mut self, cb: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Box::new(cb));
        self
    }

    fn activate(&mut self, ctx: &mut EventContext<'_>) {
        if !ctx.interaction.enabled {
            return;
        }
        if let Some(cmd) = &self.command {
            ctx.emit_command(cmd.clone());
        }
        if let Some(cb) = &mut self.on_click {
            cb();
        }
        ctx.request_repaint();
    }
}

impl Component for FabComponent {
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
        let btn_r = env.resolved_theme().recipes.button;
        let h = env.min_hit_target().max(btn_r.min_height_px.max(52));
        let w = match &self.label {
            Some(lbl) if !lbl.is_empty() => {
                let tw = dl_ui::FontAtlas::for_face(FontFace::SansBold)
                    .measure_width(lbl, env.text_base_px)
                    .ceil() as u32;
                tw + 20 + btn_r.icon_gap_px + btn_r.pad_x_px.saturating_mul(2)
            }
            _ => h,
        };
        let sz = constraints.clamp(w, h);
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
        let base = if !state.enabled {
            theme.resolved().colors.interaction.disabled
        } else if state.pressed {
            theme
                .resolved()
                .colors
                .accent
                .primary
                .scale_brightness(0.84)
        } else if state.hovered {
            theme
                .resolved()
                .colors
                .accent
                .primary
                .scale_brightness(1.08)
        } else {
            theme.resolved().colors.accent.primary
        };
        let fg = base.on_color();
        let radius = (bounds.height as f32 * 0.5).min(RadiusScale::DEFAULT.pill);
        painter.draw_elevation_shadow(bounds, radius, ElevationToken::MEDIUM);
        painter.fill_rounded_rect(bounds, radius, base, None);
        if let Some(lbl) = self.label.as_deref().filter(|s| !s.is_empty()) {
            let iy = bounds.y + (bounds.height as i32 - 20) / 2;
            painter.draw_icon(
                Rect::new(bounds.x + 16, iy, 20, 20),
                self.icon,
                IconVariant::Outline,
                fg,
            );
            painter.draw_text_vcentered(
                Rect::new(
                    bounds.x + 42,
                    bounds.y,
                    bounds.width.saturating_sub(56),
                    bounds.height,
                ),
                lbl,
                fg,
                FontFace::SansBold,
                env.text_base_px,
            );
        } else {
            let ix = bounds.x + (bounds.width as i32 - 22) / 2;
            let iy = bounds.y + (bounds.height as i32 - 22) / 2;
            painter.draw_icon(
                Rect::new(ix, iy, 22, 22),
                self.icon,
                IconVariant::Outline,
                fg,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerUp {
                button: PointerButton::Primary,
                pos,
                ..
            }
            | UiEvent::TouchUp { pos, .. }
                if ctx.bounds.contains(*pos) =>
            {
                self.activate(ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if matches!(*code, keycode::ENTER | keycode::SPACE) =>
            {
                self.activate(ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::Accessibility(A11yAction::Activate) => {
                self.activate(ctx);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let lbl = self
            .label
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.icon.label());
        let mut n = A11yNode::button(id.raw(), lbl, bounds, state.focused);
        n.disabled = !state.enabled;
        n.action_command = self.command.as_ref().map(|c| c.as_str().to_owned());
        Some(n)
    }
}

/// Stateful toggle button persisting an active/pressed boolean state.
pub struct ToggleButtonComponent {
    pub label: String,
    pub icon: Option<IconName>,
    pub selected: bool,
    pub on_toggle: Option<Box<dyn FnMut(bool)>>,
}

impl ToggleButtonComponent {
    pub fn new(label: impl Into<String>, selected: bool) -> Self {
        Self {
            label: label.into(),
            icon: None,
            selected,
            on_toggle: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn on_toggle(mut self, cb: impl FnMut(bool) + 'static) -> Self {
        self.on_toggle = Some(Box::new(cb));
        self
    }

    fn toggle(&mut self, ctx: &mut EventContext<'_>) {
        if !ctx.interaction.enabled {
            return;
        }
        self.selected = !self.selected;
        if let Some(cb) = &mut self.on_toggle {
            cb(self.selected);
        }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }
}

impl Component for ToggleButtonComponent {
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
        let btn_r = env.resolved_theme().recipes.button;
        let tw = dl_ui::FontAtlas::for_face(FontFace::SansBold)
            .measure_width(&self.label, env.text_base_px)
            .ceil() as u32;
        let ic_w = if self.icon.is_some() {
            16 + btn_r.icon_gap_px
        } else {
            0
        };
        let sz = constraints.clamp(
            (tw + ic_w + btn_r.pad_x_px.saturating_mul(2)).max(env.min_hit_target()),
            env.min_hit_target().max(btn_r.min_height_px),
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
        let (bg, fg, border) = if self.selected {
            let b = if state.pressed {
                theme
                    .resolved()
                    .colors
                    .accent
                    .primary
                    .scale_brightness(0.86)
            } else {
                theme.resolved().colors.accent.primary
            };
            (b, b.on_color(), None)
        } else {
            (
                if state.hovered || state.pressed {
                    theme.control_hover()
                } else {
                    theme.control_bg()
                },
                theme.resolved().colors.text.primary,
                Some(theme.divider()),
            )
        };
        let fg = if state.enabled {
            fg
        } else {
            theme.resolved().colors.text.tertiary
        };
        painter.fill_rounded_rect(bounds, theme.recipes().button.radius_px, bg, border);
        if let Some(ic) = self.icon {
            let iy = bounds.y + (bounds.height as i32 - 16) / 2;
            painter.draw_icon(
                Rect::new(bounds.x + 10, iy, 16, 16),
                ic,
                if self.selected {
                    IconVariant::Filled
                } else {
                    IconVariant::Outline
                },
                fg,
            );
            painter.draw_text_vcentered(
                Rect::new(
                    bounds.x + 32,
                    bounds.y,
                    bounds.width.saturating_sub(42),
                    bounds.height,
                ),
                &self.label,
                fg,
                FontFace::SansBold,
                env.text_base_px,
            );
        } else {
            painter.draw_text_centered(
                bounds,
                &self.label,
                fg,
                FontFace::SansBold,
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerUp {
                button: PointerButton::Primary,
                pos,
                ..
            }
            | UiEvent::TouchUp { pos, .. }
                if ctx.bounds.contains(*pos) =>
            {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if matches!(*code, keycode::ENTER | keycode::SPACE) =>
            {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::Accessibility(A11yAction::Activate) => {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::button(id.raw(), &self.label, bounds, state.focused);
        n.checked = Some(self.selected);
        n.disabled = !state.enabled;
        Some(n)
    }
}

/// Compact semantic badge pill for counts, statuses, or categories.
pub struct BadgeComponent {
    pub text: String,
    pub tint: Option<ColorRgba>,
}

impl BadgeComponent {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tint: None,
        }
    }

    pub fn tint(mut self, color: ColorRgba) -> Self {
        self.tint = Some(color);
        self
    }
}

impl Component for BadgeComponent {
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
        let chip_r = env.resolved_theme().recipes.chip;
        let tw = dl_ui::FontAtlas::for_face(FontFace::SansBold)
            .measure_width(&self.text, env.type_scale().label)
            .ceil() as u32;
        MeasureResult::new(
            (tw + chip_r.pad_x_px).max(22).min(constraints.max_w),
            chip_r.height_px.min(26),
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
        let chip_r = theme.recipes().chip;
        let bg = self
            .tint
            .unwrap_or_else(|| theme.resolved().colors.accent.primary.with_alpha(56));
        let fg = if self.tint.is_some() {
            bg.on_color()
        } else if theme.mode() == dl_core::ThemeMode::Dark {
            theme.resolved().colors.text.primary
        } else {
            theme.resolved().colors.accent.ink
        };
        painter.fill_rounded_rect(
            bounds,
            (bounds.height as f32 * 0.5).min(chip_r.radius_px),
            bg,
            None,
        );
        painter.draw_text_centered(
            bounds,
            &self.text,
            fg,
            FontFace::SansBold,
            env.type_scale().label,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Status,
            &self.text,
            bounds,
        ))
    }
}

/// Interactive chip / tag supporting selection and optional dismiss action.
pub struct ChipComponent {
    pub label: String,
    pub selected: bool,
    pub closable: bool,
    pub on_click: Option<Box<dyn FnMut()>>,
    pub on_close: Option<Box<dyn FnMut()>>,
}

impl ChipComponent {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            selected: false,
            closable: false,
            on_click: None,
            on_close: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }
}

impl Component for ChipComponent {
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
        let chip_r = env.resolved_theme().recipes.chip;
        let tw = dl_ui::FontAtlas::for_face(FontFace::Sans)
            .measure_width(&self.label, env.type_scale().label)
            .ceil() as u32;
        let close_w = if self.closable { 20 } else { 0 };
        let sz = constraints.clamp(
            tw + close_w + chip_r.pad_x_px.saturating_mul(2),
            env.min_hit_target().max(chip_r.height_px),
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
        let bg = if self.selected {
            theme.resolved().colors.accent.soft
        } else if state.hovered {
            theme.control_hover()
        } else {
            theme.control_bg()
        };
        let border = if self.selected {
            theme.resolved().colors.accent.primary
        } else {
            theme.divider()
        };
        let fg = if self.selected {
            theme.resolved().colors.accent.ink
        } else {
            theme.resolved().colors.text.primary
        };
        let chip_r = theme.recipes().chip;
        painter.fill_rounded_rect(
            bounds,
            (bounds.height as f32 * 0.5).min(chip_r.radius_px),
            bg,
            Some(border),
        );
        let close_w = if self.closable { 20 } else { 0 };
        let pad_x = chip_r.pad_x_px.min(16) as i32;
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + pad_x,
                bounds.y,
                bounds.width.saturating_sub(pad_x as u32 + 8 + close_w),
                bounds.height,
            ),
            &self.label,
            fg,
            FontFace::Sans,
            env.type_scale().label,
        );
        if self.closable {
            let cy = bounds.y + (bounds.height as i32 - 12) / 2;
            painter.draw_icon(
                Rect::new(bounds.right() - 20, cy, 12, 12),
                IconName::WindowClose,
                IconVariant::Outline,
                fg,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerUp {
                button: PointerButton::Primary,
                pos,
                ..
            }
            | UiEvent::TouchUp { pos, .. }
                if ctx.bounds.contains(*pos) =>
            {
                if self.closable && pos.x >= ctx.bounds.right() - 24 {
                    if let Some(cb) = &mut self.on_close {
                        cb();
                    }
                    ctx.emit_command(CommandId::new("chip.close"));
                } else {
                    self.selected = !self.selected;
                    if let Some(cb) = &mut self.on_click {
                        cb();
                    }
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if matches!(*code, keycode::ENTER | keycode::SPACE) =>
            {
                self.selected = !self.selected;
                if let Some(cb) = &mut self.on_click {
                    cb();
                }
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::button(id.raw(), &self.label, bounds, state.focused);
        n.checked = Some(self.selected);
        Some(n)
    }
}

/// Circular user/entity avatar displaying initials and optional presence indicator.
pub struct AvatarComponent {
    pub initials: String,
    pub size_px: u32,
    pub tint: Option<ColorRgba>,
    pub online: Option<bool>,
}

impl AvatarComponent {
    pub fn new(initials: impl Into<String>, size_px: u32) -> Self {
        Self {
            initials: initials.into(),
            size_px: size_px.clamp(24, 96),
            tint: None,
            online: None,
        }
    }
}

impl Component for AvatarComponent {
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
        MeasureResult::new(self.size_px, self.size_px)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let side = bounds.width.min(bounds.height);
        let circle = Rect::new(
            bounds.x + (bounds.width as i32 - side as i32) / 2,
            bounds.y + (bounds.height as i32 - side as i32) / 2,
            side,
            side,
        );
        let bg = self.tint.unwrap_or(theme.resolved().colors.accent.primary);
        painter.fill_rounded_rect(circle, side as f32 * 0.5, bg, Some(theme.divider()));
        painter.draw_text_centered(
            circle,
            &self.initials,
            bg.on_color(),
            FontFace::SansBold,
            (side as f32 * 0.36).clamp(10.0, 28.0),
        );
        if let Some(online) = self.online {
            let dot = (side / 4).clamp(8, 14);
            let dr = Rect::new(
                circle.right() - dot as i32,
                circle.bottom() - dot as i32,
                dot,
                dot,
            );
            let c = if online {
                theme.resolved().colors.status.success
            } else {
                theme.resolved().colors.text.tertiary
            };
            painter.fill_rounded_rect(
                dr,
                dot as f32 * 0.5,
                c,
                Some(theme.resolved().colors.surface.canvas),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Label,
            &self.initials,
            bounds,
        ))
    }
}

/// Vector icon display component powered by the SDF `DLIcon` system.
pub struct IconComponent {
    pub name: IconName,
    pub variant: IconVariant,
    pub size_px: u32,
    pub tint: Option<ColorRgba>,
    pub decorative: bool,
}

impl IconComponent {
    pub fn new(name: IconName, size_px: u32) -> Self {
        Self {
            name,
            variant: IconVariant::Outline,
            size_px: size_px.clamp(12, 128),
            tint: None,
            decorative: false,
        }
    }
}

impl Component for IconComponent {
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
        MeasureResult::new(self.size_px, self.size_px)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let fg = self
            .tint
            .unwrap_or_else(|| painter.theme().resolved().colors.text.primary);
        let side = self.size_px.min(bounds.width).min(bounds.height);
        let dst = Rect::new(
            bounds.x + (bounds.width as i32 - side as i32) / 2,
            bounds.y + (bounds.height as i32 - side as i32) / 2,
            side,
            side,
        );
        painter.draw_icon(dst, self.name, self.variant, fg);
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        if self.decorative {
            return None;
        }
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Label,
            self.name.label(),
            bounds,
        ))
    }
}

/// Cover-scaled rounded image container with clean fallback placeholder.
pub struct ImageContainerComponent {
    pub width: u32,
    pub height: u32,
    pub rgba: Option<Arc<[u8]>>,
    pub radius: f32,
    pub alt: String,
}

impl ImageContainerComponent {
    pub fn new(alt: impl Into<String>, radius: f32) -> Self {
        Self {
            width: 0,
            height: 0,
            rgba: None,
            radius,
            alt: alt.into(),
        }
    }

    pub fn from_rgba(
        alt: impl Into<String>,
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        radius: f32,
    ) -> Self {
        Self {
            width,
            height,
            rgba: Some(rgba),
            radius,
            alt: alt.into(),
        }
    }
}

impl Component for ImageContainerComponent {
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
        let w = if self.width > 0 { self.width } else { 120 };
        let h = if self.height > 0 { self.height } else { 80 };
        let sz = constraints.clamp(w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(
            bounds,
            self.radius,
            theme.control_bg(),
            Some(theme.divider()),
        );
        if let Some(ref data) = self.rgba {
            if self.width > 0 && self.height > 0 {
                painter.draw_image_rgba(bounds, self.width as usize, self.height as usize, data);
                return;
            }
        }
        let side = 24u32.min(bounds.width).min(bounds.height);
        let ir = Rect::new(
            bounds.x + (bounds.width as i32 - side as i32) / 2,
            bounds.y + (bounds.height as i32 - side as i32) / 2,
            side,
            side,
        );
        painter.draw_icon(
            ir,
            IconName::ImageFile,
            IconVariant::Outline,
            theme.resolved().colors.text.tertiary,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Label, &self.alt, bounds))
    }
}
