// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable Horizon Luminous Glass (HLG) component wrappers built directly atop
//! canonical `dl-kit` components, `ComponentRecipes`, and `Painter`'s unified
//! optical-glass rendering pipeline (zero duplicate layout/theme engines).
//!
//! Together with [`crate::components::glass`], exports the complete HLG set:
//! `GlassSurface`, `GlassPanel`, `GlassWindow`, `GlassCard`, `GlassButton`,
//! `GlassIconButton`, `GlassDialog`, `GlassPopover`, `GlassMenu`, `GlassToolbar`,
//! `GlassTooltip`, `GlassNotification`, `GlassSlider`, `GlassToggle`,
//! `GlassInput`, `GlassSearch`, `GlassDock`, `GlassDockItem`, `DesktopIcon`,
//! `SystemBar`, and `ControlCenter`.

use std::any::Any;

use dl_core::{DockPosition, Point, Rect};
use dl_design::{ElevationToken, HlgOpticalTokens, MaterialRole, NeutralPalette, StatusPalette};
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::components::{
    ButtonComponent, DialogComponent, DockItemComponent, DockSurface, MenuViewComponent,
    ModalSurface, SliderComponent, SwitchComponent, TextFieldComponent, ToolbarComponent,
    TooltipComponent,
};
use crate::controls::ButtonVariant;
use crate::icon_system::{AppIconId, IconName, IconVariant};
use crate::layout::InsetsPx;
use crate::overlays::{DialogKind, MenuItem};
use crate::runtime::command::CommandId;
use crate::runtime::event::{EventOutcome, EventPhase, UiEvent};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};

/// Floating translucent HLG application window frame with single-owner decorations.
///
/// - When `env.server_side_decorations == true` (Wayland compositor owns SSD),
///   renders the translucent HLG body without a duplicate titlebar or controls.
/// - When `env.server_side_decorations == false` (standalone / CSD preview),
///   renders **exactly one** rounded-square pill control group placed strictly
///   on the **left** (default) or **right** according to `env.titlebar_buttons_right`.
pub struct GlassWindow {
    pub title: String,
    pub active: bool,
    pub icon: Option<IconName>,
    pub titlebar_height_override: Option<u32>,
}

impl GlassWindow {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            active: true,
            icon: None,
            titlebar_height_override: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    fn effective_titlebar_h(&self, env: &Environment) -> u32 {
        if env.server_side_decorations {
            return 0;
        }
        let wc = env.resolved_theme().recipes.window_chrome;
        self.titlebar_height_override
            .unwrap_or(wc.titlebar_height_px.clamp(34, 40))
    }

    /// Returns `(close_btn, min_btn, max_btn)` in exact logical order for the single control group.
    fn control_rects(bounds: Rect, tb_h: u32, on_right: bool) -> [Rect; 3] {
        let sz = 18u32;
        let gap = 6i32;
        let cy = bounds.y + ((tb_h as i32 - sz as i32) / 2).max(0);
        if on_right {
            let close_r = Rect::new(bounds.right() - 12 - sz as i32, cy, sz, sz);
            let max_r = Rect::new(close_r.x - gap - sz as i32, cy, sz, sz);
            let min_r = Rect::new(max_r.x - gap - sz as i32, cy, sz, sz);
            [close_r, min_r, max_r]
        } else {
            let close_l = Rect::new(bounds.x + 12, cy, sz, sz);
            let min_l = Rect::new(close_l.right() + gap, cy, sz, sz);
            let max_l = Rect::new(min_l.right() + gap, cy, sz, sz);
            [close_l, min_l, max_l]
        }
    }
}

impl Component for GlassWindow {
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
        let tb_h = self.effective_titlebar_h(env);
        let cw = children.iter().map(|c| c.size.width).max().unwrap_or(0);
        let ch: u32 = children.iter().map(|c| c.size.height).sum();
        let sz = constraints.clamp(cw.max(240), ch.saturating_add(tb_h).max(160));
        MeasureResult::new(sz.width, sz.height)
    }
    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let tb_h = self.effective_titlebar_h(env).min(bounds.height);
        let body = Rect::new(
            bounds.x,
            bounds.y + tb_h as i32,
            bounds.width,
            bounds.height.saturating_sub(tb_h),
        );
        vec![body; children.len()]
    }
    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let wc = painter.theme().recipes().window_chrome;
        let tb_h = self.effective_titlebar_h(env);
        let inter = if state.hovered || self.active { 14 } else { 0 };
        let radius = if env.server_side_decorations {
            0.0
        } else {
            wc.radius_px
        };
        painter.draw_material_role_interactive(
            bounds,
            radius,
            MaterialRole::Floating,
            if env.server_side_decorations {
                ElevationToken::NONE
            } else {
                ElevationToken::HIGH
            },
            inter,
        );
        if tb_h == 0 {
            return;
        }
        let colors = painter.theme().resolved().colors;
        let dark = painter.theme().mode() == dl_core::ThemeMode::Dark;
        // Subtle separator below single titlebar.
        let sep_y = bounds.y + tb_h as i32;
        painter.fill_rect(
            Rect::new(bounds.x + 12, sep_y, bounds.width.saturating_sub(24), 1),
            colors.border.subtle,
        );
        let on_right = env.titlebar_buttons_right;
        let controls = Self::control_rects(bounds, tb_h, on_right);
        let specs = [
            (
                controls[0],
                IconName::WindowClose,
                StatusPalette::ERROR.with_alpha(if self.active { 222 } else { 112 }),
                true,
            ),
            (
                controls[1],
                IconName::Minus,
                NeutralPalette::WHITE.with_alpha(if dark { 38 } else { 206 }),
                false,
            ),
            (
                controls[2],
                IconName::WindowMaximize,
                NeutralPalette::WHITE.with_alpha(if dark { 38 } else { 206 }),
                false,
            ),
        ];
        for (r, glyph, fill, is_close) in specs {
            painter.fill_rounded_rect(
                r,
                5.0,
                fill,
                Some(if self.active {
                    colors.border.strong
                } else {
                    colors.border.subtle
                }),
            );
            let fg = if is_close && self.active {
                colors.status.on_error
            } else if self.active {
                colors.text.primary
            } else {
                colors.text.tertiary
            };
            painter.draw_icon(
                Rect::new(r.x + 4, r.y + 4, 10, 10),
                glyph,
                IconVariant::Outline,
                fg,
            );
        }
        let (title_x, avail_w) = if on_right {
            let right_edge = controls[1].x - 12;
            let start = bounds.x + 14;
            (start, right_edge.saturating_sub(start).max(0) as u32)
        } else {
            let start = controls[2].right() + 14;
            let right_edge = bounds.right() - 14;
            (start, right_edge.saturating_sub(start).max(0) as u32)
        };
        let mut tx = title_x;
        let mut tw = avail_w;
        if let Some(icon) = self.icon {
            if tw >= 24 {
                painter.draw_icon(
                    Rect::new(tx, bounds.y + (tb_h as i32 - 15) / 2, 15, 15),
                    icon,
                    IconVariant::Outline,
                    colors.text.primary,
                );
                tx += 22;
                tw = tw.saturating_sub(22);
            }
        }
        painter.draw_text_vcentered(
            Rect::new(tx, bounds.y, tw, tb_h),
            &self.title,
            colors.text.primary,
            FontFace::SansBold,
            env.text_base_px.max(13.0),
        );
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || ctx.env.server_side_decorations {
            return EventOutcome::Ignored;
        }
        let tb_h = self.effective_titlebar_h(ctx.env);
        if tb_h == 0 {
            return EventOutcome::Ignored;
        }
        let pos = match ev {
            UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } => *pos,
            _ => return EventOutcome::Ignored,
        };
        let controls = Self::control_rects(ctx.bounds, tb_h, ctx.env.titlebar_buttons_right);
        for (idx, r) in controls.into_iter().enumerate() {
            let hit = Rect::new(r.x - 4, r.y - 4, r.width + 8, r.height + 8);
            if hit.contains(pos) {
                let cmd = match idx {
                    0 => "window.close",
                    1 => "window.minimize",
                    _ => "window.maximize",
                };
                ctx.emit_command(CommandId::new(cmd));
                return EventOutcome::StopPropagation;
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

/// Translucent HLG button wrapping the canonical [`ButtonComponent`].
pub struct GlassButton {
    pub inner: ButtonComponent,
}

impl GlassButton {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            inner: ButtonComponent::new(label),
        }
    }
    pub fn icon(mut self, icon: IconName) -> Self {
        self.inner = self.inner.icon(icon);
        self
    }
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.inner = self.inner.variant(v);
        self
    }
    pub fn size(mut self, s: crate::controls::ButtonSize) -> Self {
        self.inner = self.inner.size(s);
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.inner = self.inner.selected(selected);
        self
    }
    pub fn loading(mut self, loading: bool) -> Self {
        self.inner = self.inner.loading(loading);
        self
    }
    pub fn command(mut self, cmd: impl Into<CommandId>) -> Self {
        self.inner = self.inner.command(cmd);
        self
    }
}

impl Component for GlassButton {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.inner.focus_policy()
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// Compact circular/rounded-square HLG icon-only button using the shared
/// optical-glass button renderer (theme-adaptive ink, focus ring, loading state).
pub struct GlassIconButton {
    pub icon: IconName,
    pub label: String,
    pub command: CommandId,
    pub circular: bool,
    pub size_px: u32,
    pub variant: ButtonVariant,
    pub selected: bool,
    pub loading: bool,
}

impl GlassIconButton {
    pub fn new(icon: IconName, label: impl Into<String>, command: impl Into<CommandId>) -> Self {
        Self {
            icon,
            label: label.into(),
            command: command.into(),
            circular: false,
            size_px: 34,
            variant: ButtonVariant::Secondary,
            selected: false,
            loading: false,
        }
    }

    pub fn circular(mut self, circular: bool) -> Self {
        self.circular = circular;
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: crate::controls::ButtonSize) -> Self {
        self.size_px = match size {
            crate::controls::ButtonSize::Compact => 28,
            crate::controls::ButtonSize::Default => 34,
            crate::controls::ButtonSize::Large => 46,
            crate::controls::ButtonSize::Touch => 44,
        };
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
}

impl Component for GlassIconButton {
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
        c: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let s = if env.touch_first {
            self.size_px.max(env.min_hit_target().min(44))
        } else {
            self.size_px
        };
        let sz = c.clamp(s, s);
        MeasureResult::new(sz.width, sz.height)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        let btn_r = painter.theme().recipes().button;
        let rad = if self.circular {
            b.width.min(b.height) as f32 * 0.5
        } else {
            btn_r.radius_px.min(b.width.min(b.height) as f32 * 0.34)
        };
        let effective_state = NodeInteraction {
            hovered: s.hovered && !self.loading,
            pressed: s.pressed && !self.loading,
            ..s
        };
        let (draw_r, fg) = crate::components::controls::paint_hlg_button_surface(
            painter,
            b,
            rad,
            self.variant,
            self.selected,
            effective_state,
            env,
        );
        if self.loading {
            crate::components::controls::paint_button_spinner(
                painter,
                Point {
                    x: draw_r.x + (draw_r.width / 2) as i32,
                    y: draw_r.y + (draw_r.height / 2) as i32,
                },
                btn_r.spinner_size_px.min(draw_r.width.saturating_sub(10)),
                fg,
            );
            return;
        }
        let isz = (draw_r.width.min(draw_r.height) * 50 / 100).clamp(12, 22);
        let ir = Rect::new(
            draw_r.x + (draw_r.width as i32 - isz as i32) / 2,
            draw_r.y + (draw_r.height as i32 - isz as i32) / 2,
            isz,
            isz,
        );
        painter.draw_icon(
            ir,
            self.icon,
            if self.selected {
                IconVariant::Filled
            } else {
                IconVariant::Outline
            },
            fg,
        );
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || !ctx.interaction.enabled || self.loading {
            return EventOutcome::Ignored;
        }
        match ev {
            UiEvent::PointerUp { .. } | UiEvent::TouchUp { .. } => {
                ctx.emit_command(self.command.clone());
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if matches!(
                    *code,
                    crate::runtime::event::keycode::ENTER | crate::runtime::event::keycode::SPACE
                ) =>
            {
                ctx.emit_command(self.command.clone());
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::button(id.raw(), &self.label, b, s.focused);
        n.disabled = !s.enabled || self.loading;
        if self.selected {
            n.checked = Some(true);
        }
        if self.loading {
            n.value_text = Some("loading".into());
        }
        n.action_command = Some(self.command.as_str().to_owned());
        Some(n)
    }
}

/// Modal HLG dialog composing [`ModalSurface`] and [`DialogComponent`].
pub struct GlassDialog {
    pub inner: DialogComponent,
}

impl GlassDialog {
    pub fn new(kind: DialogKind, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            inner: DialogComponent::new(kind, title, body),
        }
    }
}

impl Component for GlassDialog {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        true
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn arrange(&mut self, b: Rect, ch: &[MeasureResult], env: &Environment) -> Vec<Rect> {
        self.inner.arrange(b, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        let _ = ModalSurface::new();
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// HLG contextual menu wrapping [`MenuViewComponent`].
pub struct GlassMenu {
    pub inner: MenuViewComponent,
}

impl Component for GlassMenu {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        painter.draw_material_role(
            b,
            painter.theme().recipes().popover.radius_px,
            MaterialRole::Popover,
            ElevationToken::HIGH,
        );
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// HLG toolbar wrapping [`ToolbarComponent`].
pub struct GlassToolbar {
    pub inner: ToolbarComponent,
}

impl Component for GlassToolbar {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        painter.draw_material_role(
            b,
            painter.theme().recipes().toolbar.surface.radius_px,
            MaterialRole::Translucent,
            ElevationToken::NONE,
        );
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// HLG tooltip wrapping [`TooltipComponent`].
pub struct GlassTooltip {
    pub inner: TooltipComponent,
}

impl GlassTooltip {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            inner: TooltipComponent { text: text.into() },
        }
    }
}

impl Component for GlassTooltip {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// Floating HLG notification card matching the approved desktop prototype:
/// green/semantic status circle, bold title, body copy, and top-right dismiss `×`.
pub struct GlassNotification {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub status: DialogKind,
    pub dismiss_command: CommandId,
}

impl GlassNotification {
    pub fn new(id: u64, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            body: body.into(),
            status: DialogKind::Info,
            dismiss_command: CommandId::new(format!("shell.dismiss_notification.{id}")),
        }
    }

    pub fn success(mut self) -> Self {
        self.status = DialogKind::Info;
        self
    }
}

impl Component for GlassNotification {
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
        c: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let w = env.resolved_theme().recipes.toast.max_width_px.min(312);
        let sz = c.clamp(w, 72);
        MeasureResult::new(sz.width, sz.height)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        let r = painter.theme().recipes().notification.radius_px.max(18.0);
        let inter = if s.hovered { 28 } else { 0 };
        painter.draw_material_role_interactive(
            b,
            r,
            MaterialRole::Notification,
            ElevationToken::HIGH,
            inter,
        );
        // Semantic status circle (green check matching Welcome notification).
        let badge_c = match self.status {
            DialogKind::Warning => StatusPalette::WARNING,
            DialogKind::Error => StatusPalette::ERROR,
            _ => StatusPalette::SUCCESS,
        };
        let circle = Rect::new(b.x + 14, b.y + (b.height as i32 - 34) / 2, 34, 34);
        painter.fill_rounded_rect(circle, 17.0, badge_c, None);
        painter.draw_icon(
            Rect::new(circle.x + 8, circle.y + 8, 18, 18),
            IconName::Check,
            IconVariant::Outline,
            dl_design::adaptive_ink(badge_c),
        );
        let tx = circle.right() + 14;
        let tw = (b.right() - tx - 28).max(40) as u32;
        painter.draw_text_vcentered(
            Rect::new(tx, b.y + 12, tw, 24),
            &self.title,
            NeutralPalette::WHITE,
            FontFace::SansBold,
            env.text_base_px.max(13.5),
        );
        painter.draw_text_vcentered(
            Rect::new(tx, b.y + 34, tw, 22),
            &self.body,
            NeutralPalette::WHITE.with_alpha(220),
            FontFace::Sans,
            (env.text_base_px - 1.0).max(11.0),
        );
        // Dismiss control `×`.
        painter.draw_icon(
            Rect::new(b.right() - 26, b.y + 12, 13, 13),
            IconName::Cross,
            IconVariant::Outline,
            NeutralPalette::WHITE.with_alpha(210),
        );
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase == EventPhase::Target {
            if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = ev {
                let close_r = Rect::new(ctx.bounds.right() - 36, ctx.bounds.y, 36, 36);
                if close_r.contains(*pos) {
                    ctx.emit_command(self.dismiss_command.clone());
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }
    fn semantics(&self, id: NodeId, b: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Alert, &self.title, b);
        n.description = Some(self.body.clone());
        n.action_command = Some(self.dismiss_command.as_str().to_owned());
        Some(n)
    }
}

/// HLG slider wrapping [`SliderComponent`].
pub struct GlassSlider {
    pub inner: SliderComponent,
}

impl GlassSlider {
    pub fn new(label: impl Into<String>, value: f32) -> Self {
        Self {
            inner: SliderComponent::new(label, value),
        }
    }
}

impl Component for GlassSlider {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.inner.focus_policy()
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// HLG toggle wrapping [`SwitchComponent`].
pub struct GlassToggle {
    pub inner: SwitchComponent,
}

impl GlassToggle {
    pub fn new(label: impl Into<String>, checked: bool) -> Self {
        Self {
            inner: SwitchComponent::new(label, checked),
        }
    }
}

impl Component for GlassToggle {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.inner.focus_policy()
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// HLG text input wrapping [`TextFieldComponent`].
pub struct GlassInput {
    pub inner: TextFieldComponent,
}

impl GlassInput {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            inner: TextFieldComponent::new(placeholder),
        }
    }
}

impl Component for GlassInput {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.inner.focus_policy()
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// HLG pill search input wrapping [`TextFieldComponent::search`].
pub struct GlassSearch {
    pub inner: TextFieldComponent,
}

impl GlassSearch {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            inner: TextFieldComponent::search(placeholder),
        }
    }
}

impl Component for GlassSearch {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.inner.focus_policy()
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// Single authoritative HLG Dock capsule supporting `Bottom` (default), `Left`,
/// and `Right` with **identical** material, opacity, blur, tint, crystal edge,
/// corner radius, and upright (`0°`) icon layout.
pub struct GlassDock {
    pub position: DockPosition,
    pub inner: DockSurface,
}

impl GlassDock {
    pub fn new(position: DockPosition) -> Self {
        Self {
            position,
            inner: DockSurface::new()
                .radius(dl_design::RadiusScale::DEFAULT.dock)
                .padding(InsetsPx::all(8))
                .label("Dock"),
        }
    }
}

impl Component for GlassDock {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn arrange(&mut self, b: Rect, ch: &[MeasureResult], env: &Environment) -> Vec<Rect> {
        self.inner.arrange(b, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        // Identical HLG optical material, radius, blur, opacity, tint & crystal edge
        // regardless of whether position is Bottom, Left, or Right.
        self.inner.paint(painter, b, s, env);
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// Upright HLG Dock item wrapping [`DockItemComponent`].
pub struct GlassDockItem {
    pub inner: DockItemComponent,
}

impl GlassDockItem {
    pub fn new(
        label: impl Into<String>,
        icon_id: AppIconId,
        running: bool,
        command: impl Into<CommandId>,
    ) -> Self {
        Self {
            inner: DockItemComponent {
                label: label.into(),
                icon_id,
                running,
                command: command.into(),
            },
        }
    }
}

impl Component for GlassDockItem {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.inner.focus_policy()
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        ch: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        self.inner.measure(c, ch, env)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        self.inner.paint(painter, b, s, env);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.inner.handle_event(ev, ctx)
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        self.inner.semantics(id, b, s)
    }
}

/// Original DLDesign desktop workspace icon with shadowed crisp label.
pub struct DesktopIcon {
    pub label: String,
    pub icon_id: AppIconId,
    pub command: CommandId,
    pub selected: bool,
}

impl DesktopIcon {
    pub fn new(
        label: impl Into<String>,
        icon_id: AppIconId,
        command: impl Into<CommandId>,
    ) -> Self {
        Self {
            label: label.into(),
            icon_id,
            command: command.into(),
            selected: false,
        }
    }
}

impl Component for DesktopIcon {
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
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let sz = c.clamp(78, 74);
        MeasureResult::new(sz.width, sz.height)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, s: NodeInteraction, env: &Environment) {
        if self.selected || s.hovered {
            painter.draw_material_role_interactive(
                b,
                12.0,
                MaterialRole::Translucent,
                ElevationToken::NONE,
                if self.selected { 55 } else { 32 },
            );
        }
        let tile = 44u32;
        let ir = Rect::new(
            b.x + (b.width as i32 - tile as i32) / 2,
            b.y + 4,
            tile,
            tile,
        );
        painter.draw_app_icon(ir, self.icon_id);
        let lr = Rect::new(b.x + 1, ir.bottom() + 3, b.width.saturating_sub(2), 18);
        let px = (env.text_base_px - 1.5).clamp(10.5, 12.0);
        // Subtle shadow behind white desktop icon label for legibility over any wallpaper.
        painter.draw_text_centered(
            Rect::new(lr.x, lr.y + 1, lr.width, lr.height),
            &self.label,
            NeutralPalette::BLACK.with_alpha(150),
            FontFace::Sans,
            px,
        );
        painter.draw_text_centered(lr, &self.label, NeutralPalette::WHITE, FontFace::Sans, px);
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase == EventPhase::Target
            && matches!(ev, UiEvent::PointerUp { .. } | UiEvent::TouchUp { .. })
        {
            ctx.emit_command(self.command.clone());
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }
    fn semantics(&self, id: NodeId, b: Rect, s: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Button, &self.label, b);
        n.focused = s.focused;
        n.action_command = Some(self.command.as_str().to_owned());
        Some(n)
    }
}

/// Top horizontal HLG System Bar matching the approved desktop prototype.
pub struct SystemBar {
    pub app_name: String,
    pub menus: Vec<String>,
    pub date_time: String,
    pub wifi_on: bool,
    pub bluetooth_on: bool,
    pub battery_pct: Option<u8>,
    pub unread_alerts: bool,
}

impl SystemBar {
    pub fn new(app_name: impl Into<String>, date_time: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            menus: vec![
                "File".into(),
                "Edit".into(),
                "View".into(),
                "Go".into(),
                "Window".into(),
                "Help".into(),
            ],
            date_time: date_time.into(),
            wifi_on: true,
            bluetooth_on: true,
            battery_pct: Some(88),
            unread_alerts: false,
        }
    }
}

impl Component for SystemBar {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let h = if env.touch_first { 34 } else { 30 };
        let sz = c.clamp(c.max_w, h);
        MeasureResult::new(sz.width, sz.height)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, _: NodeInteraction, env: &Environment) {
        painter.draw_material_role(b, 0.0, MaterialRole::TopBar, ElevationToken::NONE);
        // Bottom crystal hairline.
        painter.fill_rect(
            Rect::new(b.x, b.bottom() - 1, b.width, 1),
            HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(64),
        );
        // Original geometric prism emblem (DLDesktop clean-room identity).
        let em = Rect::new(b.x + 14, b.y + (b.height as i32 - 16) / 2, 16, 16);
        painter.draw_icon(
            em,
            IconName::Dashboard,
            IconVariant::Filled,
            NeutralPalette::WHITE,
        );
        let mut x = em.right() + 8;
        let px = env.text_base_px.clamp(12.0, 13.5);
        let brand_w = painter
            .measure_text(&self.app_name, FontFace::SansBold, px)
            .ceil() as u32
            + 6;
        painter.draw_text_vcentered(
            Rect::new(x, b.y, brand_w, b.height),
            &self.app_name,
            NeutralPalette::WHITE,
            FontFace::SansBold,
            px,
        );
        x += brand_w as i32 + 18;
        if b.width >= 680 {
            for m in &self.menus {
                let mw = painter.measure_text(m, FontFace::Sans, px).ceil() as u32 + 6;
                painter.draw_text_vcentered(
                    Rect::new(x, b.y, mw, b.height),
                    m,
                    NeutralPalette::WHITE.with_alpha(232),
                    FontFace::Sans,
                    px,
                );
                x += mw as i32 + 14;
            }
        }
        // Right status cluster: date/time, notification bell, battery, bluetooth, wifi.
        let mut rx = b.right() - 16;
        let dt_w = painter
            .measure_text(&self.date_time, FontFace::Sans, px)
            .ceil() as i32
            + 4;
        rx -= dt_w;
        painter.draw_text_vcentered(
            Rect::new(rx, b.y, dt_w as u32, b.height),
            &self.date_time,
            NeutralPalette::WHITE,
            FontFace::Sans,
            px,
        );
        rx -= 28;
        let icy = b.y + (b.height as i32 - 15) / 2;
        painter.draw_icon(
            Rect::new(rx, icy, 15, 15),
            IconName::NotificationBell,
            IconVariant::Outline,
            if self.unread_alerts {
                StatusPalette::INFO
            } else {
                NeutralPalette::WHITE
            },
        );
        if self.battery_pct.is_some() {
            rx -= 26;
            painter.draw_icon(
                Rect::new(rx, icy, 16, 15),
                IconName::BatteryFull,
                IconVariant::Outline,
                NeutralPalette::WHITE,
            );
        }
        if self.bluetooth_on {
            rx -= 24;
            painter.draw_icon(
                Rect::new(rx, icy, 15, 15),
                IconName::Bluetooth,
                IconVariant::Outline,
                NeutralPalette::WHITE,
            );
        }
        if self.wifi_on {
            rx -= 24;
            painter.draw_icon(
                Rect::new(rx, icy, 15, 15),
                IconName::Wifi,
                IconVariant::Outline,
                NeutralPalette::WHITE,
            );
        }
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase == EventPhase::Target {
            if let UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } = ev {
                let b = ctx.bounds;
                if pos.x <= b.x + 120 {
                    ctx.emit_command("shell.open_system_menu");
                    return EventOutcome::StopPropagation;
                }
                if pos.x >= b.right() - 165 && pos.x <= b.right() - 120 {
                    ctx.emit_command("shell.open_notifications");
                    return EventOutcome::StopPropagation;
                }
                if pos.x > b.right() - 120 {
                    ctx.emit_command("shell.open_quick_settings");
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }
    fn semantics(&self, id: NodeId, b: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(id.raw(), A11yRole::Toolbar, "System Bar", b))
    }
}

/// Right-side floating HLG Control Center matching the approved prototype:
/// user profile + Online dot + power button, 3 connectivity tiles, 2 sliders,
/// and 3 bottom mode/settings tiles.
pub struct ControlCenter {
    pub user_name: String,
    pub status_text: String,
    pub wifi_on: bool,
    pub bluetooth_on: bool,
    pub airplane_on: bool,
    pub brightness_pct: u8,
    pub volume_pct: u8,
    pub dark_mode: bool,
    pub focus_mode: bool,
}

impl Default for ControlCenter {
    fn default() -> Self {
        Self {
            user_name: "Admin".into(),
            status_text: "Online".into(),
            wifi_on: true,
            bluetooth_on: true,
            airplane_on: false,
            brightness_pct: 72,
            volume_pct: 60,
            dark_mode: false,
            focus_mode: false,
        }
    }
}

impl ControlCenter {
    fn tile_rects(b: Rect) -> ([Rect; 3], [Rect; 2], [Rect; 3], Rect) {
        let pad = 16i32;
        let inner_w = (b.width as i32 - pad * 2).max(120) as u32;
        let gap = 10u32;
        let tile_w = (inner_w.saturating_sub(gap * 2)) / 3;
        let power = Rect::new(b.right() - pad - 38, b.y + 18, 38, 38);
        let row1_y = b.y + 76;
        let row1 = [
            Rect::new(b.x + pad, row1_y, tile_w, 84),
            Rect::new(b.x + pad + (tile_w + gap) as i32, row1_y, tile_w, 84),
            Rect::new(b.x + pad + ((tile_w + gap) * 2) as i32, row1_y, tile_w, 84),
        ];
        let sl_y = row1_y + 98;
        let sliders = [
            Rect::new(b.x + pad, sl_y, inner_w, 34),
            Rect::new(b.x + pad, sl_y + 40, inner_w, 34),
        ];
        let row2_y = sl_y + 88;
        let row2 = [
            Rect::new(b.x + pad, row2_y, tile_w, 76),
            Rect::new(b.x + pad + (tile_w + gap) as i32, row2_y, tile_w, 76),
            Rect::new(b.x + pad + ((tile_w + gap) * 2) as i32, row2_y, tile_w, 76),
        ];
        (row1, sliders, row2, power)
    }

    fn paint_tile(
        painter: &mut Painter<'_>,
        r: Rect,
        icon: IconName,
        title: &str,
        sub: Option<&str>,
        active: bool,
        accent: dl_core::ColorRgba,
        light_surface: bool,
    ) {
        let inter = if active {
            if light_surface {
                48
            } else {
                26
            }
        } else {
            0
        };
        painter.draw_material_role_interactive(
            r,
            14.0,
            MaterialRole::Translucent,
            ElevationToken::NONE,
            inter,
        );
        let cy = if sub.is_some() { r.y + 10 } else { r.y + 16 };
        let fg_primary = if light_surface {
            NeutralPalette::INK_900
        } else {
            NeutralPalette::WHITE
        };
        let fg_sub = if light_surface {
            NeutralPalette::INK_700
        } else {
            NeutralPalette::WHITE.with_alpha(205)
        };
        let ic_col = if active { accent } else { fg_primary };
        if active && sub.is_some() {
            let circ = Rect::new(r.x + (r.width as i32 - 34) / 2, cy, 34, 34);
            painter.fill_rounded_rect(circ, 17.0, accent.with_alpha(62), None);
            painter.draw_icon(
                Rect::new(circ.x + 7, circ.y + 7, 20, 20),
                icon,
                IconVariant::Outline,
                ic_col,
            );
        } else {
            painter.draw_icon(
                Rect::new(r.x + (r.width as i32 - 20) / 2, cy + 7, 20, 20),
                icon,
                IconVariant::Outline,
                ic_col,
            );
        }
        let title_y = if sub.is_some() { r.y + 47 } else { r.y + 46 };
        painter.draw_text_centered(
            Rect::new(r.x + 2, title_y, r.width.saturating_sub(4), 18),
            title,
            fg_primary,
            FontFace::SansBold,
            11.5,
        );
        if let Some(sub_txt) = sub {
            painter.draw_text_centered(
                Rect::new(r.x + 2, r.y + 64, r.width.saturating_sub(4), 15),
                sub_txt,
                fg_sub,
                FontFace::Sans,
                10.0,
            );
        }
    }

    fn paint_slider(
        painter: &mut Painter<'_>,
        r: Rect,
        icon: IconName,
        pct: u8,
        accent: dl_core::ColorRgba,
        light_surface: bool,
    ) {
        let fg = if light_surface {
            NeutralPalette::INK_900
        } else {
            NeutralPalette::WHITE
        };
        painter.draw_icon(
            Rect::new(r.x + 4, r.y + (r.height as i32 - 18) / 2, 18, 18),
            icon,
            IconVariant::Outline,
            fg,
        );
        let track_x = r.x + 34;
        let track_w = r.width.saturating_sub(82).max(40);
        let ty = r.y + (r.height as i32 - 4) / 2;
        painter.fill_rounded_rect(
            Rect::new(track_x, ty, track_w, 4),
            2.0,
            if light_surface {
                NeutralPalette::INK_900.with_alpha(52)
            } else {
                NeutralPalette::WHITE.with_alpha(86)
            },
            None,
        );
        let fill_w = (track_w as f32 * pct.min(100) as f32 / 100.0).round() as u32;
        if fill_w > 0 {
            painter.fill_rounded_rect(Rect::new(track_x, ty, fill_w, 4), 2.0, accent, None);
        }
        let kx = track_x + fill_w as i32 - 8;
        painter.fill_rounded_rect(
            Rect::new(kx, r.y + (r.height as i32 - 16) / 2, 16, 16),
            8.0,
            NeutralPalette::WHITE,
            Some(NeutralPalette::INK_900.with_alpha(30)),
        );
        painter.draw_text_vcentered(
            Rect::new(r.right() - 40, r.y, 40, r.height),
            &format!("{pct}%"),
            fg,
            FontFace::SansBold,
            11.5,
        );
    }
}

impl Component for ControlCenter {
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
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let sz = c.clamp(296, 354);
        MeasureResult::new(sz.width, sz.height)
    }
    fn paint(&self, painter: &mut Painter<'_>, b: Rect, _: NodeInteraction, _: &Environment) {
        let accent = painter.theme().resolved().colors.accent.primary;
        painter.draw_material_role(b, 22.0, MaterialRole::Floating, ElevationToken::HIGH);
        let (row1, sliders, row2, power) = Self::tile_rects(b);
        // Header: Avatar circle + user name + green online status + power button.
        let av = Rect::new(b.x + 16, b.y + 14, 46, 46);
        painter.fill_rounded_rect(
            av,
            23.0,
            accent.with_alpha(150),
            Some(HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(180)),
        );
        let init = self
            .user_name
            .chars()
            .next()
            .unwrap_or('A')
            .to_ascii_uppercase()
            .to_string();
        painter.draw_text_centered(av, &init, NeutralPalette::WHITE, FontFace::SansBold, 18.0);
        painter.draw_text_vcentered(
            Rect::new(av.right() + 12, b.y + 15, 140, 24),
            &self.user_name,
            NeutralPalette::WHITE,
            FontFace::SansBold,
            15.0,
        );
        painter.fill_rounded_rect(
            Rect::new(av.right() + 12, b.y + 43, 8, 8),
            4.0,
            StatusPalette::SUCCESS,
            None,
        );
        painter.draw_text_vcentered(
            Rect::new(av.right() + 25, b.y + 39, 100, 16),
            &self.status_text,
            NeutralPalette::WHITE.with_alpha(225),
            FontFace::Sans,
            11.5,
        );
        painter.draw_material_role(power, 19.0, MaterialRole::Translucent, ElevationToken::NONE);
        painter.draw_icon(
            Rect::new(power.x + 10, power.y + 10, 18, 18),
            IconName::Power,
            IconVariant::Outline,
            NeutralPalette::WHITE,
        );
        // Row 1: connectivity tiles (bright frosted sky area -> crisp dark ink matching prototype).
        Self::paint_tile(
            painter,
            row1[0],
            IconName::Wifi,
            "Wi-Fi",
            Some(if self.wifi_on { "Connected" } else { "Off" }),
            self.wifi_on,
            accent,
            true,
        );
        Self::paint_tile(
            painter,
            row1[1],
            IconName::Bluetooth,
            "Bluetooth",
            Some(if self.bluetooth_on { "On" } else { "Off" }),
            self.bluetooth_on,
            accent,
            true,
        );
        Self::paint_tile(
            painter,
            row1[2],
            IconName::AirplaneMode,
            "Airplane",
            Some(if self.airplane_on { "On" } else { "Off" }),
            self.airplane_on,
            accent,
            true,
        );
        // Sliders card.
        let sl_box = Rect::new(sliders[0].x, sliders[0].y - 4, sliders[0].width, 82);
        painter.draw_material_role_interactive(
            sl_box,
            14.0,
            MaterialRole::Translucent,
            ElevationToken::NONE,
            24,
        );
        Self::paint_slider(
            painter,
            sliders[0],
            IconName::Brightness,
            self.brightness_pct,
            accent,
            true,
        );
        Self::paint_slider(
            painter,
            sliders[1],
            IconName::VolumeUp,
            self.volume_pct,
            accent,
            true,
        );
        // Row 2: mode & settings tiles (darker alpine/water backdrop -> crisp white ink).
        Self::paint_tile(
            painter,
            row2[0],
            IconName::NightLight,
            "Dark Mode",
            None,
            self.dark_mode,
            accent,
            false,
        );
        Self::paint_tile(
            painter,
            row2[1],
            IconName::Focus,
            "Focus",
            None,
            self.focus_mode,
            accent,
            false,
        );
        Self::paint_tile(
            painter,
            row2[2],
            IconName::Settings,
            "Settings",
            None,
            false,
            accent,
            false,
        );
    }
    fn handle_event(&mut self, ev: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let Some(pos) = (match ev {
            UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } => Some(*pos),
            _ => None,
        }) else {
            return EventOutcome::Ignored;
        };
        let (row1, sliders, row2, power) = Self::tile_rects(ctx.bounds);
        let hit = |r: Rect, p: Point| r.contains(p);
        if hit(power, pos) {
            ctx.emit_command("shell.open_system_menu");
            return EventOutcome::StopPropagation;
        }
        if hit(row1[0], pos) {
            self.wifi_on = !self.wifi_on;
            ctx.emit_command("shell.toggle_wifi");
            return EventOutcome::StopPropagation;
        }
        if hit(row1[1], pos) {
            self.bluetooth_on = !self.bluetooth_on;
            ctx.emit_command("shell.toggle_bluetooth");
            return EventOutcome::StopPropagation;
        }
        if hit(row1[2], pos) {
            self.airplane_on = !self.airplane_on;
            ctx.emit_command("shell.toggle_airplane");
            return EventOutcome::StopPropagation;
        }
        if hit(sliders[0], pos) {
            let track_x = sliders[0].x + 34;
            let track_w = sliders[0].width.saturating_sub(82).max(40) as f32;
            let pct = (((pos.x - track_x) as f32 / track_w).clamp(0.25, 1.0) * 100.0).round() as u8;
            self.brightness_pct = pct;
            ctx.emit_command(CommandId::new(format!("shell.brightness.{pct}")));
            return EventOutcome::StopPropagation;
        }
        if hit(sliders[1], pos) {
            let track_x = sliders[1].x + 34;
            let track_w = sliders[1].width.saturating_sub(82).max(40) as f32;
            let pct = (((pos.x - track_x) as f32 / track_w).clamp(0.0, 1.0) * 100.0).round() as u8;
            self.volume_pct = pct;
            ctx.emit_command(CommandId::new(format!("shell.volume.{pct}")));
            return EventOutcome::StopPropagation;
        }
        if hit(row2[0], pos) {
            self.dark_mode = !self.dark_mode;
            ctx.emit_command("shell.toggle_theme");
            return EventOutcome::StopPropagation;
        }
        if hit(row2[1], pos) {
            self.focus_mode = !self.focus_mode;
            ctx.emit_command("shell.toggle_dnd");
            return EventOutcome::StopPropagation;
        }
        if hit(row2[2], pos) {
            ctx.emit_command("shell.launch.org.dl.settings.desktop");
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }
    fn semantics(&self, id: NodeId, b: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Popover,
            "Control Center",
            b,
        ))
    }
}

/// Convenience helper returning `MenuItem` list compatibility re-export.
pub type GlassMenuItem = MenuItem;
