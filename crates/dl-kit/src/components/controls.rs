// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stateful interactive standard controls implementing `Component`.

use std::any::Any;

use dl_core::{ColorRgba, Point, Rect};
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::controls::{ButtonSize, ButtonVariant, CheckState};
use crate::icon_system::{IconName, IconVariant};
use crate::runtime::command::CommandId;
use crate::runtime::event::{
    keycode, A11yAction, EventOutcome, EventPhase, PointerButton, UiEvent,
};
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{
    Component, Environment, EventContext, FocusPolicy, NodeId, NodeInteraction,
};
use crate::tokens::RadiusScale;
use dl_design::{ElevationToken, MaterialRole, NeutralPalette};

/// Shared Horizon Luminous Glass optical-glass surface renderer used across
/// `ButtonComponent`, `GlassButton`, `GlassIconButton`, `SplitButtonComponent`,
/// `ToggleButtonComponent`, and `FabComponent`.
///
/// Returns `(drawn_rect, foreground_color)`. Pressing applies a restrained inward
/// visual inset without shifting surrounding layout.
pub(crate) fn paint_hlg_button_surface(
    painter: &mut Painter<'_>,
    bounds: Rect,
    radius: f32,
    variant: ButtonVariant,
    selected: bool,
    state: NodeInteraction,
    env: &Environment,
) -> (Rect, ColorRgba) {
    let theme = *painter.theme();
    let colors = theme.resolved().colors;
    let btn_r = theme.recipes().button;
    let dark = theme.mode() == dl_core::ThemeMode::Dark;
    let enabled = state.enabled;
    let pressed = enabled && state.pressed;
    let hovered = enabled && state.hovered;
    let inset = if pressed && !env.reduce_motion {
        btn_r.pressed_inset_px
    } else {
        0
    };
    let draw_r = if inset > 0 && bounds.width > inset * 2 + 4 && bounds.height > inset * 2 + 4 {
        Rect::new(
            bounds.x + inset as i32,
            bounds.y + inset as i32,
            bounds.width - inset * 2,
            bounds.height - inset * 2,
        )
    } else {
        bounds
    };
    let draw_rad = (radius - inset as f32).max(4.0);
    let elev = if enabled && !pressed {
        ElevationToken::LOW
    } else {
        ElevationToken::NONE
    };
    let eff_primary = selected && !matches!(variant, ButtonVariant::Destructive);

    let fg = if !enabled {
        match variant {
            ButtonVariant::Primary | ButtonVariant::Destructive => {
                let base = if matches!(variant, ButtonVariant::Destructive) {
                    colors.status.error
                } else {
                    colors.accent.primary
                };
                let fill_alpha = if dark { 86 } else { 102 };
                painter.fill_rounded_gradient_glass(
                    draw_r,
                    draw_rad,
                    base.with_alpha(fill_alpha),
                    base.scale_brightness(0.92)
                        .with_alpha(if dark { 76 } else { 94 }),
                    Some(colors.border.subtle),
                    None,
                );
                let eff_bg = dl_design::SurfaceStack::new(colors.surface.canvas)
                    .with_layer(base.with_alpha(fill_alpha))
                    .composite();
                painter
                    .resolve_foreground(
                        eff_bg,
                        dl_design::TypographyRole::Label,
                        14.0,
                        false,
                        dl_design::InteractionState::Disabled,
                    )
                    .color
            }
            ButtonVariant::Secondary => {
                painter.fill_rounded_rect(
                    draw_r,
                    draw_rad,
                    if dark {
                        NeutralPalette::WHITE.with_alpha(18)
                    } else {
                        NeutralPalette::WHITE.with_alpha(96)
                    },
                    Some(colors.border.subtle.with_alpha(96)),
                );
                colors.text.tertiary
            }
            ButtonVariant::Tertiary | ButtonVariant::Ghost => colors.text.tertiary,
        }
    } else if eff_primary || matches!(variant, ButtonVariant::Primary) {
        let base = colors.accent.primary;
        let (top_k, bot_k, edge_a, spec_a) = if pressed {
            (0.90, 0.83, 86, 68)
        } else if hovered {
            (1.13, 0.98, 120, 162)
        } else {
            (1.07, 0.93, 96, 124)
        };
        if !pressed {
            painter.draw_elevation_shadow(draw_r, draw_rad, elev);
        }
        let border = if dark {
            NeutralPalette::WHITE.with_alpha(edge_a)
        } else {
            base.scale_brightness(0.76).with_alpha(165)
        };
        painter.fill_rounded_gradient_glass(
            draw_r,
            draw_rad,
            base.scale_brightness(top_k).with_alpha(238),
            base.scale_brightness(bot_k).with_alpha(244),
            Some(border),
            Some(NeutralPalette::WHITE.with_alpha(spec_a)),
        );
        dl_design::adaptive_ink(base)
    } else if matches!(variant, ButtonVariant::Destructive) {
        let red = colors.status.error;
        let (top_k, bot_k, spec_a) = if pressed {
            (0.90, 0.82, 60)
        } else if hovered {
            (1.11, 0.97, 148)
        } else {
            (1.05, 0.92, 114)
        };
        if !pressed {
            painter.draw_elevation_shadow(draw_r, draw_rad, elev);
        }
        let border = if dark {
            NeutralPalette::WHITE.with_alpha(90)
        } else {
            red.scale_brightness(0.72).with_alpha(180)
        };
        painter.fill_rounded_gradient_glass(
            draw_r,
            draw_rad,
            red.scale_brightness(top_k).with_alpha(236),
            red.scale_brightness(bot_k).with_alpha(244),
            Some(border),
            Some(NeutralPalette::WHITE.with_alpha(spec_a)),
        );
        colors.status.on_error
    } else if matches!(variant, ButtonVariant::Secondary) {
        let inter = if pressed {
            btn_r.pressed_interaction_pct
        } else if hovered {
            btn_r.hover_interaction_pct
        } else {
            0
        };
        painter.draw_material_role_interactive(draw_r, draw_rad, MaterialRole::Card, elev, inter);
        let fill_overlay = if dark {
            NeutralPalette::WHITE.with_alpha(if pressed {
                18
            } else if hovered {
                42
            } else {
                26
            })
        } else {
            NeutralPalette::WHITE.with_alpha(if pressed {
                118
            } else if hovered {
                192
            } else {
                156
            })
        };
        painter.fill_rounded_rect(
            draw_r,
            draw_rad,
            fill_overlay,
            Some(if hovered {
                colors.border.strong
            } else {
                colors.border.subtle
            }),
        );
        if !pressed && draw_r.width > 12 {
            painter.fill_rect(
                Rect::new(
                    draw_r.x + (draw_rad as i32).min(draw_r.width as i32 / 3),
                    draw_r.y + 1,
                    draw_r
                        .width
                        .saturating_sub(((draw_rad as u32) * 2).min(draw_r.width * 2 / 3)),
                    1,
                ),
                NeutralPalette::WHITE.with_alpha(if dark {
                    if hovered {
                        78
                    } else {
                        48
                    }
                } else if hovered {
                    186
                } else {
                    142
                }),
            );
        }
        colors.text.primary
    } else if matches!(variant, ButtonVariant::Tertiary) {
        if hovered || pressed {
            painter.draw_material_role_interactive(
                draw_r,
                draw_rad,
                MaterialRole::Translucent,
                ElevationToken::NONE,
                if pressed {
                    btn_r.pressed_interaction_pct
                } else {
                    btn_r.hover_interaction_pct
                },
            );
            painter.fill_rounded_rect(
                draw_r,
                draw_rad,
                colors.accent.primary.with_alpha(if dark {
                    if pressed {
                        52
                    } else {
                        32
                    }
                } else if pressed {
                    42
                } else {
                    22
                }),
                Some(
                    colors
                        .accent
                        .primary
                        .with_alpha(if pressed { 96 } else { 52 }),
                ),
            );
        }
        colors.accent.ink
    } else {
        if hovered || pressed {
            painter.draw_material_role_interactive(
                draw_r,
                draw_rad,
                MaterialRole::Translucent,
                ElevationToken::NONE,
                if pressed {
                    btn_r.pressed_interaction_pct
                } else {
                    btn_r.hover_interaction_pct
                },
            );
            painter.fill_rounded_rect(
                draw_r,
                draw_rad,
                if dark {
                    NeutralPalette::WHITE.with_alpha(if pressed { 44 } else { 24 })
                } else {
                    ColorRgba::rgba(18, 22, 40, if pressed { 34 } else { 18 })
                },
                Some(
                    colors
                        .border
                        .subtle
                        .with_alpha(if pressed { 140 } else { 88 }),
                ),
            );
        }
        colors.text.primary
    };

    if state.focused {
        painter.draw_focus_ring(bounds, radius);
    }
    (draw_r, fg)
}

/// Renders an integrated spinner ring inside `bounds` without altering button geometry.
pub(crate) fn paint_button_spinner(
    painter: &mut Painter<'_>,
    center: Point,
    diameter_px: u32,
    fg: ColorRgba,
) {
    let rad = (diameter_px as f32 * 0.5).max(4.5);
    painter.draw_arc_ring(
        center,
        rad,
        1.9,
        0.0,
        std::f32::consts::TAU,
        fg.with_alpha((fg.a / 5).max(32)),
    );
    painter.draw_arc_ring(center, rad, 1.9, -1.1, std::f32::consts::PI * 1.15, fg);
}

/// Button supporting variants, size tiers, icon-only mode, selected & loading
/// states, keyboard focus/activation, command dispatch, and optional callback.
pub struct ButtonComponent {
    pub label: String,
    pub icon: Option<IconName>,
    pub variant: ButtonVariant,
    pub size: ButtonSize,
    pub selected: bool,
    pub loading: bool,
    pub command: Option<CommandId>,
    pub on_click: Option<Box<dyn FnMut()>>,
}

impl ButtonComponent {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Default,
            selected: false,
            loading: false,
            command: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }

    pub fn size(mut self, s: ButtonSize) -> Self {
        self.size = s;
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

    pub fn primary(label: impl Into<String>) -> Self {
        Self::new(label).variant(ButtonVariant::Primary)
    }

    pub fn tertiary(label: impl Into<String>) -> Self {
        Self::new(label).variant(ButtonVariant::Tertiary)
    }

    pub fn ghost(label: impl Into<String>) -> Self {
        Self::new(label).variant(ButtonVariant::Ghost)
    }

    pub fn destructive(label: impl Into<String>) -> Self {
        Self::new(label).variant(ButtonVariant::Destructive)
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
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
        if self.loading || !ctx.interaction.enabled {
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

impl Component for ButtonComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        use crate::gestures::TouchCapabilities as TC;
        TC::TAP
            .union(TC::LONG_PRESS)
            .union(TC::KEYBOARD)
            .union(TC::POINTER)
            .union(TC::A11Y_ACTION)
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let m = env
            .resolved_theme()
            .recipes
            .button
            .resolve_size(self.size, env.text_base_px);
        let text_w = dl_ui::FontAtlas::for_face(FontFace::SansBold)
            .measure_width(&self.label, m.font_px)
            .ceil() as u32;
        let has_leading = self.icon.is_some() || self.loading;
        let lead_w = if has_leading {
            if self.label.is_empty() {
                m.icon_size_px
            } else {
                m.icon_size_px + m.icon_gap_px
            }
        } else {
            0
        };
        let pad_x = if self.label.is_empty() {
            m.pad_x_px.min(m.height_px / 2)
        } else {
            m.pad_x_px.saturating_mul(2)
        };
        let min_h = match self.size {
            ButtonSize::Compact => m.height_px,
            ButtonSize::Touch => m.height_px.max(44),
            _ => env.min_hit_target().max(m.height_px),
        };
        let w = (text_w + lead_w + pad_x).max(min_h);
        let sz = constraints.clamp(w, min_h);
        MeasureResult::with_baseline(sz.width, sz.height, sz.height / 2 + 4)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let btn_r = painter.theme().recipes().button;
        let m = btn_r.resolve_size(self.size, env.text_base_px);
        let effective_state = NodeInteraction {
            hovered: state.hovered && !self.loading,
            pressed: state.pressed && !self.loading,
            ..state
        };
        let (draw_r, fg) = paint_hlg_button_surface(
            painter,
            bounds,
            m.radius_px,
            self.variant,
            self.selected,
            effective_state,
            env,
        );
        let face = if matches!(
            self.variant,
            ButtonVariant::Primary | ButtonVariant::Destructive
        ) || self.selected
        {
            FontFace::SansBold
        } else {
            FontFace::Sans
        };
        let text = self.label.as_str();
        let has_glyph = self.icon.is_some() || self.loading;
        let icon_d = m.icon_size_px.min(draw_r.height.saturating_sub(8));
        if has_glyph {
            let iy = draw_r.y + ((draw_r.height.saturating_sub(icon_d)) / 2) as i32;
            if text.is_empty() {
                if self.loading {
                    paint_button_spinner(
                        painter,
                        Point {
                            x: draw_r.x + (draw_r.width / 2) as i32,
                            y: draw_r.y + (draw_r.height / 2) as i32,
                        },
                        btn_r.spinner_size_px.min(icon_d),
                        fg,
                    );
                } else if let Some(ic) = self.icon {
                    let ix = draw_r.x + ((draw_r.width.saturating_sub(icon_d)) / 2) as i32;
                    painter.draw_icon(
                        Rect::new(ix, iy, icon_d, icon_d),
                        ic,
                        if self.selected {
                            IconVariant::Filled
                        } else {
                            IconVariant::Outline
                        },
                        fg,
                    );
                }
            } else {
                let tw = painter.measure_text(text, face, m.font_px).ceil() as u32;
                let total_w = icon_d + m.icon_gap_px + tw;
                let start_x = if total_w + 8 <= draw_r.width {
                    draw_r.x + ((draw_r.width - total_w) / 2) as i32
                } else {
                    draw_r.x + m.pad_x_px.min(12) as i32
                };
                if self.loading {
                    paint_button_spinner(
                        painter,
                        Point {
                            x: start_x + (icon_d / 2) as i32,
                            y: draw_r.y + (draw_r.height / 2) as i32,
                        },
                        btn_r.spinner_size_px.min(icon_d),
                        fg,
                    );
                } else if let Some(ic) = self.icon {
                    painter.draw_icon(
                        Rect::new(start_x, iy, icon_d, icon_d),
                        ic,
                        if self.selected {
                            IconVariant::Filled
                        } else {
                            IconVariant::Outline
                        },
                        fg,
                    );
                }
                let tr = Rect::new(
                    start_x + icon_d as i32 + m.icon_gap_px as i32,
                    draw_r.y,
                    draw_r
                        .right()
                        .saturating_sub(start_x + icon_d as i32 + m.icon_gap_px as i32 + 4)
                        .max(0) as u32,
                    draw_r.height,
                );
                painter.draw_text_vcentered(tr, text, fg, face, m.font_px);
            }
        } else {
            painter.draw_text_centered(draw_r, text, fg, face, m.font_px);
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
            | UiEvent::TouchUp { pos, .. } => {
                if ctx.bounds.contains(*pos) {
                    self.activate(ctx);
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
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
        let mut n = A11yNode::button(
            id.raw(),
            if self.label.is_empty() {
                self.icon.map(|ic| ic.label()).unwrap_or("Button")
            } else {
                &self.label
            },
            bounds,
            state.focused,
        );
        n.disabled = !state.enabled || self.loading;
        if self.selected {
            n.checked = Some(true);
        }
        if self.loading {
            n.value_text = Some("loading".into());
        } else if matches!(self.variant, ButtonVariant::Destructive) {
            n.value_text = Some("destructive".into());
        }
        n.action_command = self.command.as_ref().map(|c| c.as_str().to_owned());
        Some(n)
    }
}

/// Split button exposing independent primary and dropdown actions.
pub struct SplitButtonComponent {
    pub label: String,
    pub variant: ButtonVariant,
    pub primary_command: Option<CommandId>,
    pub dropdown_command: Option<CommandId>,
    pub dropdown_open: bool,
}

impl Component for SplitButtonComponent {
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
        let sz = constraints.clamp(
            (tw + btn_r.pad_x_px.saturating_mul(2) + 34).max(96),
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
        let m = painter
            .theme()
            .recipes()
            .button
            .resolve_size(ButtonSize::Default, env.text_base_px);
        let (draw_r, fg) = paint_hlg_button_surface(
            painter,
            bounds,
            m.radius_px,
            self.variant,
            false,
            state,
            env,
        );
        let drop_w = 32u32.min(draw_r.width / 3);
        let main_r = Rect::new(
            draw_r.x,
            draw_r.y,
            draw_r.width.saturating_sub(drop_w),
            draw_r.height,
        );
        let drop_r = Rect::new(main_r.right(), draw_r.y, drop_w, draw_r.height);
        painter.fill_rect(
            Rect::new(drop_r.x, draw_r.y + 7, 1, draw_r.height.saturating_sub(14)),
            fg.with_alpha(58),
        );
        if self.dropdown_open {
            painter.fill_rounded_rect(
                Rect::new(
                    drop_r.x + 2,
                    drop_r.y + 2,
                    drop_r.width.saturating_sub(4),
                    drop_r.height.saturating_sub(4),
                ),
                (m.radius_px - 3.0).max(4.0),
                fg.with_alpha(32),
                None,
            );
        }
        let face = if matches!(
            self.variant,
            ButtonVariant::Primary | ButtonVariant::Destructive
        ) {
            FontFace::SansBold
        } else {
            FontFace::Sans
        };
        painter.draw_text_centered(main_r, &self.label, fg, face, m.font_px);
        let ic = Rect::new(
            drop_r.x + (drop_r.width as i32 - 14) / 2,
            drop_r.y + (drop_r.height as i32 - 14) / 2,
            14,
            14,
        );
        painter.draw_icon(ic, IconName::ChevronDown, IconVariant::Outline, fg);
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let drop_w = 32u32.min(ctx.bounds.width / 3);
        let split_x = ctx.bounds.right() - drop_w as i32;
        if let UiEvent::PointerUp {
            pos,
            button: PointerButton::Primary,
            ..
        }
        | UiEvent::TouchUp { pos, .. } = event
        {
            if pos.x >= split_x {
                self.dropdown_open = !self.dropdown_open;
                if let Some(cmd) = &self.dropdown_command {
                    ctx.emit_command(cmd.clone());
                }
            } else if let Some(cmd) = &self.primary_command {
                ctx.emit_command(cmd.clone());
            }
            ctx.request_repaint();
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::button(id.raw(), &self.label, bounds, state.focused);
        n.value_text = Some(
            if self.dropdown_open {
                "expanded"
            } else {
                "collapsed"
            }
            .into(),
        );
        Some(n)
    }
}

/// Interactive switch / toggle with optional label and description.
pub struct SwitchComponent {
    pub label: String,
    pub description: Option<String>,
    pub checked: bool,
    pub command: Option<CommandId>,
    pub on_change: Option<Box<dyn FnMut(bool)>>,
}

impl SwitchComponent {
    pub fn new(label: impl Into<String>, checked: bool) -> Self {
        Self {
            label: label.into(),
            description: None,
            checked,
            command: None,
            on_change: None,
        }
    }

    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn command(mut self, cmd: impl Into<CommandId>) -> Self {
        self.command = Some(cmd.into());
        self
    }

    pub fn on_change(mut self, cb: impl FnMut(bool) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    fn toggle(&mut self, ctx: &mut EventContext<'_>) {
        self.checked = !self.checked;
        if let Some(cb) = &mut self.on_change {
            cb(self.checked);
        }
        if let Some(cmd) = &self.command {
            ctx.emit_command(cmd.clone());
        }
        ctx.dirty.insert(
            crate::runtime::tree::DirtyFlags::PAINT | crate::runtime::tree::DirtyFlags::SEMANTICS,
        );
        ctx.announce(
            format!("{} {}", self.label, if self.checked { "on" } else { "off" }),
            false,
        );
    }
}

impl Component for SwitchComponent {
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
        let tg = env.resolved_theme().recipes.toggle;
        let h = if self.description.is_some() {
            52.max(tg.min_hit_target_px)
        } else {
            env.min_hit_target().max(tg.switch_height_px)
        };
        let w = constraints.max_w.clamp(160, 480);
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
        let tg = theme.recipes().toggle;
        let sw_w = tg.switch_width_px;
        let sw_h = tg.switch_height_px;
        let sw_x = if env.direction.is_rtl() {
            bounds.x
        } else {
            bounds.right() - sw_w as i32
        };
        let sw_r = Rect::new(
            sw_x,
            bounds.y + (bounds.height as i32 - sw_h as i32) / 2,
            sw_w,
            sw_h,
        );
        let text_x = if env.direction.is_rtl() {
            bounds.x + sw_w as i32 + 12
        } else {
            bounds.x
        };
        let text_w = bounds.width.saturating_sub(sw_w + 14);
        let fg = if state.enabled {
            theme.resolved().colors.text.primary
        } else {
            theme.resolved().colors.text.tertiary
        };
        if let Some(desc) = &self.description {
            painter.draw_text(
                text_x,
                bounds.y + 6,
                &self.label,
                fg,
                FontFace::SansBold,
                env.text_base_px,
                Some(text_w),
            );
            painter.draw_text(
                text_x,
                bounds.y + 26,
                desc,
                theme.resolved().colors.text.secondary,
                FontFace::Sans,
                (env.text_base_px - 1.5).max(10.0),
                Some(text_w),
            );
        } else {
            painter.draw_text_vcentered(
                Rect::new(text_x, bounds.y, text_w, bounds.height),
                &self.label,
                fg,
                FontFace::SansBold,
                env.text_base_px,
            );
        }
        let phys = dl_core::scale_120_rect(sw_r, painter.scale_120());
        let on_col = if state.enabled {
            theme.resolved().colors.accent.primary
        } else {
            theme.resolved().colors.accent.primary.with_alpha(110)
        };
        let off_col = if state.enabled {
            theme.track_off()
        } else {
            theme.track_off().with_alpha(110)
        };
        painter
            .canvas_mut()
            .draw_toggle_switch(phys, self.checked, on_col, off_col);
        if state.focused {
            painter.draw_focus_ring(sw_r, sw_h as f32 * 0.5);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerUp {
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { .. }
            | UiEvent::Accessibility(A11yAction::Activate) => {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if matches!(*code, keycode::ENTER | keycode::SPACE) =>
            {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::switch(id.raw(), &self.label, bounds, self.checked);
        n.description = self.description.clone();
        n.disabled = !state.enabled;
        n.action_command = self.command.as_ref().map(|c| c.as_str().to_owned());
        Some(n)
    }
}

/// Tri-state checkbox (`Unchecked`, `Checked`, `Indeterminate`).
pub struct CheckboxComponent {
    pub label: String,
    pub state: CheckState,
    pub on_change: Option<Box<dyn FnMut(CheckState)>>,
}

impl CheckboxComponent {
    pub fn new(label: impl Into<String>, state: CheckState) -> Self {
        Self {
            label: label.into(),
            state,
            on_change: None,
        }
    }

    pub fn on_change(mut self, cb: impl FnMut(CheckState) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    fn toggle(&mut self, ctx: &mut EventContext<'_>) {
        self.state = self.state.toggle();
        if let Some(cb) = &mut self.on_change {
            cb(self.state);
        }
        ctx.dirty.insert(
            crate::runtime::tree::DirtyFlags::PAINT | crate::runtime::tree::DirtyFlags::SEMANTICS,
        );
    }
}

impl Component for CheckboxComponent {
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
        let tg = env.resolved_theme().recipes.toggle;
        let tw = dl_ui::FontAtlas::for_face(FontFace::Sans)
            .measure_width(&self.label, env.text_base_px)
            .ceil() as u32;
        let sz = constraints.clamp(
            tw + tg.checkbox_size_px + 18,
            env.min_hit_target().max(tg.checkbox_size_px + 8),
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
        let tg = theme.recipes().toggle;
        let d = tg.checkbox_size_px;
        let bx = bounds.x + 2;
        let by = bounds.y + (bounds.height as i32 - d as i32) / 2;
        let active = !matches!(self.state, CheckState::Unchecked);
        let box_r = Rect::new(bx, by, d, d);
        if active {
            let acc = theme.resolved().colors.accent.primary;
            painter.fill_rounded_gradient_glass(
                box_r,
                tg.checkbox_radius_px,
                acc.scale_brightness(if state.hovered { 1.12 } else { 1.06 })
                    .with_alpha(if state.enabled { 242 } else { 112 }),
                acc.scale_brightness(0.92)
                    .with_alpha(if state.enabled { 248 } else { 102 }),
                Some(if theme.mode() == dl_core::ThemeMode::Dark {
                    NeutralPalette::WHITE.with_alpha(72)
                } else {
                    acc.scale_brightness(0.76).with_alpha(150)
                }),
                Some(NeutralPalette::WHITE.with_alpha(if state.enabled { 120 } else { 42 })),
            );
        } else {
            painter.draw_material_role_interactive(
                box_r,
                tg.checkbox_radius_px,
                MaterialRole::Card,
                ElevationToken::NONE,
                if state.hovered && state.enabled {
                    42
                } else {
                    0
                },
            );
            painter.fill_rounded_rect(
                box_r,
                tg.checkbox_radius_px,
                if theme.mode() == dl_core::ThemeMode::Dark {
                    ColorRgba::rgba(12, 16, 26, 128)
                } else {
                    NeutralPalette::WHITE.with_alpha(178)
                },
                Some(if state.hovered && state.enabled {
                    theme.resolved().colors.border.strong
                } else {
                    theme.divider()
                }),
            );
        }
        if state.focused {
            painter.draw_focus_ring(box_r, tg.checkbox_radius_px);
        }
        match self.state {
            CheckState::Checked => painter.draw_icon(
                Rect::new(bx + 3, by + 3, 14, 14),
                IconName::Check,
                IconVariant::Outline,
                theme.resolved().colors.accent.foreground,
            ),
            CheckState::Indeterminate => painter.draw_icon(
                Rect::new(bx + 3, by + 3, 14, 14),
                IconName::Remove,
                IconVariant::Outline,
                theme.resolved().colors.accent.foreground,
            ),
            CheckState::Unchecked => {}
        }
        let fg = if state.enabled {
            theme.resolved().colors.text.primary
        } else {
            theme.resolved().colors.text.tertiary
        };
        painter.draw_text_vcentered(
            Rect::new(
                bx + d as i32 + 10,
                bounds.y,
                bounds.width.saturating_sub(d + 16),
                bounds.height,
            ),
            &self.label,
            fg,
            FontFace::Sans,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerUp {
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { .. }
            | UiEvent::Accessibility(A11yAction::Activate) => {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if matches!(*code, keycode::ENTER | keycode::SPACE) =>
            {
                self.toggle(ctx);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::checkbox(
            id.raw(),
            &self.label,
            bounds,
            self.state == CheckState::Checked,
        );
        if self.state == CheckState::Indeterminate {
            n.value_text = Some("mixed".into());
        }
        n.disabled = !state.enabled;
        Some(n)
    }
}

/// Mutually exclusive radio button group.
pub struct RadioGroupComponent {
    pub options: Vec<String>,
    pub selected: usize,
    pub on_change: Option<Box<dyn FnMut(usize)>>,
}

impl RadioGroupComponent {
    pub fn new(options: Vec<String>, selected: usize) -> Self {
        Self {
            options,
            selected,
            on_change: None,
        }
    }

    pub fn on_change(mut self, cb: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    fn select(&mut self, idx: usize, ctx: &mut EventContext<'_>) {
        if idx < self.options.len() && idx != self.selected {
            self.selected = idx;
            if let Some(cb) = &mut self.on_change {
                cb(idx);
            }
            ctx.dirty.insert(
                crate::runtime::tree::DirtyFlags::PAINT
                    | crate::runtime::tree::DirtyFlags::SEMANTICS,
            );
        }
    }
}

impl Component for RadioGroupComponent {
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
        let tg = env.resolved_theme().recipes.toggle;
        let row_h = tg.min_hit_target_px.max(32);
        let h = row_h * self.options.len().max(1) as u32;
        let sz = constraints.clamp(constraints.max_w.clamp(120, 320), h);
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
        let tg = theme.recipes().toggle;
        let row_h = (bounds.height / self.options.len().max(1) as u32).max(24);
        let d = tg.radio_size_px;
        let rad = d as f32 * 0.5;
        let inner_d = (d / 2).max(6);
        let inset = (d.saturating_sub(inner_d) / 2) as i32;
        for (i, label) in self.options.iter().enumerate() {
            let ry = bounds.y + (i as u32 * row_h) as i32;
            let cy = ry + (row_h as i32 - d as i32) / 2;
            let sel = i == self.selected;
            let dot_r = Rect::new(bounds.x + 2, cy, d, d);
            painter.draw_material_role_interactive(
                dot_r,
                rad,
                MaterialRole::Card,
                ElevationToken::NONE,
                if sel { 36 } else { 0 },
            );
            painter.fill_rounded_rect(
                dot_r,
                rad,
                if theme.mode() == dl_core::ThemeMode::Dark {
                    ColorRgba::rgba(12, 16, 26, 128)
                } else {
                    NeutralPalette::WHITE.with_alpha(178)
                },
                Some(if sel {
                    theme.resolved().colors.accent.primary
                } else if state.hovered && state.enabled {
                    theme.resolved().colors.border.strong
                } else {
                    theme.divider()
                }),
            );
            if sel {
                let acc = theme.resolved().colors.accent.primary;
                painter.fill_rounded_gradient_glass(
                    Rect::new(bounds.x + 2 + inset, cy + inset, inner_d, inner_d),
                    inner_d as f32 * 0.5,
                    acc.scale_brightness(1.08),
                    acc.scale_brightness(0.92),
                    None,
                    Some(NeutralPalette::WHITE.with_alpha(120)),
                );
                if state.focused {
                    painter.draw_focus_ring(dot_r, rad);
                }
            }
            painter.draw_text_vcentered(
                Rect::new(
                    bounds.x + d as i32 + 10,
                    ry,
                    bounds.width.saturating_sub(d + 14),
                    row_h,
                ),
                label,
                if state.enabled {
                    theme.resolved().colors.text.primary
                } else {
                    theme.resolved().colors.text.tertiary
                },
                FontFace::Sans,
                env.text_base_px,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || self.options.is_empty() {
            return EventOutcome::Ignored;
        }
        let row_h = (ctx.bounds.height / self.options.len() as u32).max(1);
        match event {
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                let idx = ((pos.y - ctx.bounds.y).max(0) as u32 / row_h) as usize;
                self.select(idx.min(self.options.len() - 1), ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::DOWN,
                ..
            } => {
                self.select((self.selected + 1) % self.options.len(), ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::UP,
                ..
            } => {
                self.select(
                    (self.selected + self.options.len() - 1) % self.options.len(),
                    ctx,
                );
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Radio, "Options", bounds);
        n.value_text = self.options.get(self.selected).cloned();
        Some(n)
    }
}

/// Interactive single-value slider (`0.0..=1.0`).
pub struct SliderComponent {
    pub label: String,
    pub value: f32,
    pub dragging: bool,
    pub command_prefix: Option<String>,
    pub on_change: Option<Box<dyn FnMut(f32)>>,
}

impl SliderComponent {
    pub fn new(label: impl Into<String>, value: f32) -> Self {
        Self {
            label: label.into(),
            value: value.clamp(0.0, 1.0),
            dragging: false,
            command_prefix: None,
            on_change: None,
        }
    }

    pub fn command_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.command_prefix = Some(prefix.into());
        self
    }

    pub fn on_change(mut self, cb: impl FnMut(f32) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    fn emit_change(&self, ctx: &mut EventContext<'_>) {
        if let Some(ref prefix) = self.command_prefix {
            let pct = (self.value * 100.0).round() as u32;
            ctx.emit_command(CommandId::new(format!("{prefix}{pct}")));
        }
    }

    fn set_from_x(&mut self, x: i32, bounds: Rect, ctx: &mut EventContext<'_>) {
        let frac = ((x - bounds.x) as f32 / bounds.width.max(1) as f32).clamp(0.0, 1.0);
        if (frac - self.value).abs() > 0.002 {
            self.value = frac;
            if let Some(cb) = &mut self.on_change {
                cb(self.value);
            }
            self.emit_change(ctx);
            ctx.dirty.insert(
                crate::runtime::tree::DirtyFlags::PAINT
                    | crate::runtime::tree::DirtyFlags::SEMANTICS,
            );
        }
    }
}

impl Component for SliderComponent {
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
        let sz = constraints.clamp(
            constraints.max_w.clamp(120, 260),
            env.min_hit_target().max(28),
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let theme = *painter.theme();
        let th = theme.recipes().toggle.slider_track_h_px;
        let ty = bounds.y + (bounds.height as i32 - th as i32) / 2;
        painter.fill_rounded_rect(
            Rect::new(bounds.x, ty, bounds.width, th),
            th as f32 * 0.5,
            theme.track_off(),
            Some(theme.resolved().colors.border.subtle.with_alpha(96)),
        );
        let fw = (bounds.width as f32 * self.value).round() as u32;
        if fw > 0 {
            let acc = theme.resolved().colors.accent.primary;
            painter.fill_rounded_gradient_glass(
                Rect::new(bounds.x, ty, fw, th),
                th as f32 * 0.5,
                acc.scale_brightness(1.08)
                    .with_alpha(if state.enabled { 244 } else { 112 }),
                acc.scale_brightness(0.92)
                    .with_alpha(if state.enabled { 248 } else { 104 }),
                None,
                Some(NeutralPalette::WHITE.with_alpha(86)),
            );
        }
        let kd = if state.pressed && state.enabled {
            20u32
        } else {
            18u32
        };
        let kx =
            (bounds.x + fw as i32 - (kd / 2) as i32).clamp(bounds.x, bounds.right() - kd as i32);
        let ky = bounds.y + (bounds.height as i32 - kd as i32) / 2;
        let kr = Rect::new(kx, ky, kd, kd);
        let krad = kd as f32 * 0.5;
        if state.enabled {
            painter.draw_elevation_shadow(kr, krad, ElevationToken::LOW);
        }
        painter.fill_rounded_rect(
            kr,
            krad,
            ColorRgba::rgb(255, 255, 255),
            Some(if state.hovered && state.enabled {
                theme.resolved().colors.accent.primary
            } else {
                ColorRgba::rgba(0, 0, 0, 38)
            }),
        );
        if state.focused {
            painter.draw_focus_ring(kr, krad);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => {
                self.dragging = true;
                ctx.capture_pointer = true;
                self.set_from_x(pos.x, ctx.bounds, ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerMove { pos, .. } | UiEvent::TouchMotion { pos, .. }
                if self.dragging =>
            {
                self.set_from_x(pos.x, ctx.bounds, ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. } => {
                self.dragging = false;
                ctx.release_pointer = true;
                EventOutcome::Handled
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            }
            | UiEvent::Accessibility(A11yAction::Increment) => {
                self.value = (self.value + 0.05).min(1.0);
                if let Some(cb) = &mut self.on_change {
                    cb(self.value);
                }
                self.emit_change(ctx);
                ctx.dirty.insert(
                    crate::runtime::tree::DirtyFlags::PAINT
                        | crate::runtime::tree::DirtyFlags::SEMANTICS,
                );
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            }
            | UiEvent::Accessibility(A11yAction::Decrement) => {
                self.value = (self.value - 0.05).max(0.0);
                if let Some(cb) = &mut self.on_change {
                    cb(self.value);
                }
                self.emit_change(ctx);
                ctx.dirty.insert(
                    crate::runtime::tree::DirtyFlags::PAINT
                        | crate::runtime::tree::DirtyFlags::SEMANTICS,
                );
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Slider, &self.label, bounds);
        n.value_text = Some(format!("{}%", (self.value * 100.0).round() as u32));
        n.focused = state.focused;
        n.disabled = !state.enabled;
        Some(n)
    }
}

/// Interactive dual-thumb range slider (`start..=end` in `0.0..=1.0`).
pub struct RangeSliderComponent {
    pub label: String,
    pub start: f32,
    pub end: f32,
    dragging_thumb: Option<bool>, // Some(true)=start, Some(false)=end
}

impl RangeSliderComponent {
    pub fn new(label: impl Into<String>, start: f32, end: f32) -> Self {
        let s = start.clamp(0.0, 1.0);
        Self {
            label: label.into(),
            start: s,
            end: end.clamp(s, 1.0),
            dragging_thumb: None,
        }
    }
}

impl Component for RangeSliderComponent {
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
        let sz = constraints.clamp(
            constraints.max_w.clamp(120, 260),
            env.min_hit_target().max(28),
        );
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let tg = theme.recipes().toggle;
        let th = tg.slider_track_h_px;
        let ty = bounds.y + (bounds.height as i32 - th as i32) / 2;
        painter.fill_rounded_rect(
            Rect::new(bounds.x, ty, bounds.width, th),
            th as f32 * 0.5,
            theme.track_off(),
            None,
        );
        let x0 = bounds.x + (bounds.width as f32 * self.start).round() as i32;
        let x1 = bounds.x + (bounds.width as f32 * self.end).round() as i32;
        painter.fill_rounded_rect(
            Rect::new(x0, ty, (x1 - x0).max(2) as u32, th),
            th as f32 * 0.5,
            theme.resolved().colors.accent.primary,
            None,
        );
        let thumb = tg.slider_thumb_px.clamp(14, 24);
        let ky = bounds.y + (bounds.height as i32 - thumb as i32) / 2;
        for kx in [x0 - thumb as i32 / 2, x1 - thumb as i32 / 2] {
            painter.fill_rounded_rect(
                Rect::new(kx, ky, thumb, thumb),
                thumb as f32 * 0.5,
                dl_design::palette::NeutralPalette::WHITE,
                Some(theme.divider()),
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                let frac = ((pos.x - ctx.bounds.x) as f32 / ctx.bounds.width.max(1) as f32)
                    .clamp(0.0, 1.0);
                let pick_start = (frac - self.start).abs() <= (frac - self.end).abs();
                self.dragging_thumb = Some(pick_start);
                if pick_start {
                    self.start = frac.min(self.end);
                } else {
                    self.end = frac.max(self.start);
                }
                ctx.capture_pointer = true;
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerMove { pos, .. } | UiEvent::TouchMotion { pos, .. } => {
                if let Some(is_start) = self.dragging_thumb {
                    let frac = ((pos.x - ctx.bounds.x) as f32 / ctx.bounds.width.max(1) as f32)
                        .clamp(0.0, 1.0);
                    if is_start {
                        self.start = frac.min(self.end);
                    } else {
                        self.end = frac.max(self.start);
                    }
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. } => {
                self.dragging_thumb = None;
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

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Slider, &self.label, bounds);
        n.value_text = Some(format!(
            "{}%..{}%",
            (self.start * 100.0).round() as u32,
            (self.end * 100.0).round() as u32
        ));
        Some(n)
    }
}

/// Interactive numeric stepper control.
pub struct StepperComponent {
    pub label: String,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub on_change: Option<Box<dyn FnMut(i32)>>,
}

impl StepperComponent {
    pub fn new(label: impl Into<String>, value: i32, min: i32, max: i32, step: i32) -> Self {
        Self {
            label: label.into(),
            value: value.clamp(min, max),
            min,
            max,
            step: step.max(1),
            on_change: None,
        }
    }

    fn delta(&mut self, dir: i32, ctx: &mut EventContext<'_>) {
        let next = self
            .value
            .saturating_add(self.step * dir)
            .clamp(self.min, self.max);
        if next != self.value {
            self.value = next;
            if let Some(cb) = &mut self.on_change {
                cb(next);
            }
            ctx.dirty.insert(
                crate::runtime::tree::DirtyFlags::PAINT
                    | crate::runtime::tree::DirtyFlags::SEMANTICS,
            );
        }
    }
}

impl Component for StepperComponent {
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
        let sz = constraints.clamp(132, env.min_hit_target().max(btn_r.min_height_px));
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
        let btn_r = theme.recipes().button;
        painter.fill_rounded_rect(
            bounds,
            btn_r.radius_px,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let bw = 36u32.min(bounds.width / 3);
        let dec = Rect::new(bounds.x, bounds.y, bw, bounds.height);
        let inc = Rect::new(bounds.right() - bw as i32, bounds.y, bw, bounds.height);
        let mid = Rect::new(
            dec.right(),
            bounds.y,
            bounds.width.saturating_sub(bw * 2),
            bounds.height,
        );
        painter.draw_icon(
            Rect::new(
                dec.x + (bw as i32 - 14) / 2,
                dec.y + (dec.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::Remove,
            IconVariant::Outline,
            theme.resolved().colors.text.primary,
        );
        painter.draw_icon(
            Rect::new(
                inc.x + (bw as i32 - 14) / 2,
                inc.y + (inc.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::Add,
            IconVariant::Outline,
            theme.resolved().colors.text.primary,
        );
        painter.draw_text_centered(
            mid,
            &self.value.to_string(),
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let bw = 36i32.min(ctx.bounds.width as i32 / 3);
        match event {
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                if pos.x < ctx.bounds.x + bw {
                    self.delta(-1, ctx);
                } else if pos.x >= ctx.bounds.right() - bw {
                    self.delta(1, ctx);
                }
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::UP | keycode::RIGHT,
                ..
            }
            | UiEvent::Accessibility(A11yAction::Increment) => {
                self.delta(1, ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::DOWN | keycode::LEFT,
                ..
            }
            | UiEvent::Accessibility(A11yAction::Decrement) => {
                self.delta(-1, ctx);
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Stepper, &self.label, bounds);
        n.value_text = Some(self.value.to_string());
        Some(n)
    }
}

/// Interactive segmented control with single active segment.
pub struct SegmentedControlComponent {
    pub segments: Vec<String>,
    pub active: usize,
    pub on_change: Option<Box<dyn FnMut(usize)>>,
}

impl SegmentedControlComponent {
    pub fn new(segments: Vec<String>, active: usize) -> Self {
        Self {
            segments,
            active,
            on_change: None,
        }
    }

    pub fn on_change(mut self, cb: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    fn select(&mut self, idx: usize, ctx: &mut EventContext<'_>) {
        if idx < self.segments.len() && idx != self.active {
            self.active = idx;
            if let Some(cb) = &mut self.on_change {
                cb(idx);
            }
            ctx.dirty.insert(
                crate::runtime::tree::DirtyFlags::PAINT
                    | crate::runtime::tree::DirtyFlags::SEMANTICS,
            );
        }
    }
}

impl Component for SegmentedControlComponent {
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
        let tab_r = env.resolved_theme().recipes.tab;
        let sz = constraints.clamp(
            (self.segments.len().max(1) as u32 * 96).min(constraints.max_w),
            env.min_hit_target().max(tab_r.height_px),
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
        let colors = theme.resolved().colors;
        let btn_r = theme.recipes().button;
        let dark = theme.mode() == dl_core::ThemeMode::Dark;
        let inset = btn_r.segmented_inset_px;
        let track_rad = btn_r.segmented_radius_px;
        let pill_rad = (track_rad - inset as f32).max(6.0);

        painter.draw_material_role(bounds, track_rad, MaterialRole::Card, ElevationToken::NONE);
        painter.fill_rounded_rect(
            bounds,
            track_rad,
            if dark {
                ColorRgba::rgba(0, 0, 0, 62)
            } else {
                ColorRgba::rgba(18, 22, 40, 22)
            },
            Some(colors.border.subtle),
        );
        if self.segments.is_empty() {
            if state.focused {
                painter.draw_focus_ring(bounds, track_rad);
            }
            return;
        }
        let inner_w = bounds.width.saturating_sub(inset * 2);
        let seg_w = inner_w / self.segments.len() as u32;
        let pill_h = bounds.height.saturating_sub(inset * 2);
        for (i, label) in self.segments.iter().enumerate() {
            let sr = Rect::new(
                bounds.x + inset as i32 + (i as u32 * seg_w) as i32,
                bounds.y + inset as i32,
                seg_w,
                pill_h,
            );
            let active = i == self.active;
            if active {
                let acc = colors.accent.primary;
                painter.draw_elevation_shadow(sr, pill_rad, ElevationToken::LOW);
                painter.fill_rounded_gradient_glass(
                    sr,
                    pill_rad,
                    acc.scale_brightness(1.06)
                        .with_alpha(if state.enabled { 238 } else { 110 }),
                    acc.scale_brightness(0.94)
                        .with_alpha(if state.enabled { 244 } else { 98 }),
                    Some(if dark {
                        NeutralPalette::WHITE.with_alpha(72)
                    } else {
                        acc.scale_brightness(0.78).with_alpha(132)
                    }),
                    Some(NeutralPalette::WHITE.with_alpha(if state.enabled { 118 } else { 42 })),
                );
            } else if i + 1 < self.segments.len() && i + 1 != self.active {
                painter.fill_rect(
                    Rect::new(sr.right(), sr.y + 7, 1, sr.height.saturating_sub(14)),
                    colors.border.subtle,
                );
            }
            let fg = if !state.enabled {
                colors.text.tertiary
            } else if active {
                colors.accent.foreground
            } else {
                colors.text.secondary
            };
            painter.draw_text_centered(
                sr,
                label,
                fg,
                if active {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                (env.text_base_px - 0.5).max(11.0),
            );
        }
        if state.focused {
            painter.draw_focus_ring(bounds, track_rad);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || self.segments.is_empty() {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                let seg_w = (ctx.bounds.width / self.segments.len() as u32).max(1);
                let idx = ((pos.x - ctx.bounds.x).max(0) as u32 / seg_w) as usize;
                self.select(idx.min(self.segments.len() - 1), ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            } => {
                self.select((self.active + 1) % self.segments.len(), ctx);
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            } => {
                self.select(
                    (self.active + self.segments.len() - 1) % self.segments.len(),
                    ctx,
                );
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TabList, "Segmented control", bounds);
        n.value_text = self.segments.get(self.active).cloned();
        Some(n)
    }
}

/// Interactive Select dropdown expanding inline options on tap/Enter.
pub struct SelectComponent {
    pub label: String,
    pub options: Vec<String>,
    pub selected: usize,
    pub open: bool,
    pub on_change: Option<Box<dyn FnMut(usize)>>,
}

impl SelectComponent {
    pub fn new(label: impl Into<String>, options: Vec<String>, selected: usize) -> Self {
        Self {
            label: label.into(),
            options,
            selected,
            open: false,
            on_change: None,
        }
    }
}

impl Component for SelectComponent {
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
        let p_r = env.resolved_theme().recipes.picker;
        let base_h = p_r.min_hit_target_px.max(36);
        let h = if self.open {
            base_h + self.options.len() as u32 * p_r.row_height_px.min(44) + 6
        } else {
            base_h
        };
        let sz = constraints.clamp(constraints.max_w.clamp(120, 240), h);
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
        let colors = theme.resolved().colors;
        let p_r = theme.recipes().picker;
        let pill_h = p_r.min_hit_target_px.max(36).min(bounds.height);
        let pill = Rect::new(bounds.x, bounds.y, bounds.width, pill_h);
        painter.draw_material_role_interactive(
            pill,
            p_r.item_radius_px,
            MaterialRole::Card,
            if state.enabled {
                ElevationToken::LOW
            } else {
                ElevationToken::NONE
            },
            if state.hovered && state.enabled {
                36
            } else {
                0
            },
        );
        painter.fill_rounded_rect(
            pill,
            p_r.item_radius_px,
            if theme.mode() == dl_core::ThemeMode::Dark {
                NeutralPalette::WHITE.with_alpha(24)
            } else {
                NeutralPalette::WHITE.with_alpha(158)
            },
            Some(if self.open {
                colors.accent.primary
            } else if state.hovered && state.enabled {
                colors.border.strong
            } else {
                colors.border.subtle
            }),
        );
        if state.focused {
            painter.draw_focus_ring(pill, p_r.item_radius_px);
        }
        let shown = self
            .options
            .get(self.selected)
            .map(String::as_str)
            .unwrap_or("Select...");
        painter.draw_text_vcentered(
            Rect::new(
                pill.x + 12,
                pill.y,
                pill.width.saturating_sub(36),
                pill.height,
            ),
            shown,
            if state.enabled {
                colors.text.primary
            } else {
                colors.text.tertiary
            },
            FontFace::Sans,
            env.text_base_px,
        );
        painter.draw_icon(
            Rect::new(
                pill.right() - 22,
                pill.y + (pill.height as i32 - 14) / 2,
                14,
                14,
            ),
            IconName::ChevronDown,
            IconVariant::Outline,
            colors.text.secondary,
        );
        if self.open && bounds.height > pill_h + 10 {
            let opt_step = p_r.row_height_px.min(44);
            let menu_r = Rect::new(
                bounds.x,
                pill.bottom() + 4,
                bounds.width,
                bounds.height.saturating_sub(pill_h + 4),
            );
            painter.draw_material_role(
                menu_r,
                p_r.item_radius_px,
                MaterialRole::Popover,
                ElevationToken::MEDIUM,
            );
            painter.fill_rounded_rect(
                menu_r,
                p_r.item_radius_px,
                colors.surface.elevated.with_alpha(192),
                Some(colors.border.strong),
            );
            for (i, opt) in self.options.iter().enumerate() {
                let row = Rect::new(
                    menu_r.x + 4,
                    menu_r.y + 4 + i as i32 * opt_step as i32,
                    menu_r.width.saturating_sub(8),
                    opt_step.saturating_sub(2),
                );
                if i == self.selected {
                    painter.fill_rounded_rect(
                        row,
                        p_r.item_radius_px.min(8.0),
                        theme.resolved().colors.accent.primary.with_alpha(48),
                        None,
                    );
                }
                painter.draw_text_vcentered(
                    Rect::new(row.x + 8, row.y, row.width.saturating_sub(16), row.height),
                    opt,
                    theme.resolved().colors.text.primary,
                    FontFace::Sans,
                    env.text_base_px,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let p_r = ctx.env.resolved_theme().recipes.picker;
        let pill_h = p_r.min_hit_target_px.max(36) as i32;
        let opt_step = p_r.row_height_px.min(44) as i32;
        match event {
            UiEvent::PointerUp {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchUp { pos, .. } => {
                if self.open && pos.y >= ctx.bounds.y + pill_h {
                    let idx = ((pos.y - ctx.bounds.y - pill_h - 4).max(0) / opt_step) as usize;
                    if idx < self.options.len() {
                        self.selected = idx;
                        if let Some(cb) = &mut self.on_change {
                            cb(idx);
                        }
                    }
                    self.open = false;
                } else {
                    self.open = !self.open;
                }
                ctx.request_relayout();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::ENTER | keycode::SPACE,
                ..
            } => {
                self.open = !self.open;
                ctx.request_relayout();
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Select, &self.label, bounds);
        n.value_text = self.options.get(self.selected).cloned();
        Some(n)
    }
}

/// Hold-to-confirm destructive action control with progress fill bar.
pub struct HoldToConfirmComponent {
    pub label: String,
    pub model: crate::controls::HoldToConfirm,
    pub holding: bool,
    pub on_confirm: Option<Box<dyn FnMut()>>,
}

impl HoldToConfirmComponent {
    pub fn new(label: impl Into<String>, required_ms: u32) -> Self {
        Self {
            label: label.into(),
            model: crate::controls::HoldToConfirm::new(required_ms),
            holding: false,
            on_confirm: None,
        }
    }

    pub fn tick(&mut self, delta_ms: u32) -> bool {
        if self.model.advance(delta_ms, self.holding) {
            if let Some(cb) = &mut self.on_confirm {
                cb();
            }
            self.holding = false;
            return true;
        }
        self.holding
    }
}

impl Component for HoldToConfirmComponent {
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
        let sz = constraints.clamp(168, env.min_hit_target().max(40));
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let red = painter.theme().resolved().colors.status.error;
        painter.fill_rounded_rect(
            bounds,
            RadiusScale::DEFAULT.control,
            painter.theme().control_bg(),
            Some(red),
        );
        let prog_w = (bounds.width as f32 * self.model.progress()).round() as u32;
        if prog_w > 0 {
            painter.fill_rounded_rect(
                Rect::new(bounds.x, bounds.y, prog_w, bounds.height),
                RadiusScale::DEFAULT.control,
                red,
                None,
            );
        }
        painter.draw_text_centered(
            bounds,
            &self.label,
            painter.theme().resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown { .. } | UiEvent::TouchDown { .. } => {
                self.holding = true;
                ctx.capture_pointer = true;
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. } => {
                self.holding = false;
                self.model.advance(0, false);
                ctx.release_pointer = true;
                ctx.request_repaint();
                if matches!(event, UiEvent::PointerCancel | UiEvent::TouchCancel { .. }) {
                    EventOutcome::Cancelled
                } else {
                    EventOutcome::Handled
                }
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::button(
            id.raw(),
            &self.label,
            bounds,
            state.focused,
        ))
    }
}

/// Repeat button emitting clicks continuously while held.
pub struct RepeatButtonComponent {
    pub label: String,
    pub command: Option<CommandId>,
    pub interval_ms: u32,
    elapsed_ms: u32,
    pub pressed_count: u64,
    holding: bool,
}

impl RepeatButtonComponent {
    pub fn new(label: impl Into<String>, interval_ms: u32) -> Self {
        Self {
            label: label.into(),
            command: None,
            interval_ms: interval_ms.max(40),
            elapsed_ms: 0,
            pressed_count: 0,
            holding: false,
        }
    }

    pub fn tick(&mut self, dt_ms: u32) -> bool {
        if !self.holding {
            return false;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);
        if self.elapsed_ms >= self.interval_ms {
            self.elapsed_ms -= self.interval_ms;
            self.pressed_count += 1;
            return true;
        }
        false
    }
}

impl Component for RepeatButtonComponent {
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
        let sz = constraints.clamp(120, env.min_hit_target().max(36));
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
        let bg = if state.pressed || self.holding {
            theme.control_hover()
        } else {
            theme.control_bg()
        };
        painter.fill_rounded_rect(
            bounds,
            RadiusScale::DEFAULT.control,
            bg,
            Some(theme.divider()),
        );
        painter.draw_text_centered(
            bounds,
            &self.label,
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown { .. } | UiEvent::TouchDown { .. } => {
                self.holding = true;
                self.elapsed_ms = 0;
                self.pressed_count += 1;
                if let Some(cmd) = &self.command {
                    ctx.emit_command(cmd.clone());
                }
                ctx.capture_pointer = true;
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. } => {
                self.holding = false;
                ctx.release_pointer = true;
                ctx.request_repaint();
                if matches!(event, UiEvent::PointerCancel | UiEvent::TouchCancel { .. }) {
                    EventOutcome::Cancelled
                } else {
                    EventOutcome::Handled
                }
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::button(
            id.raw(),
            &self.label,
            bounds,
            state.focused,
        ))
    }
}

/// Star rating selector supporting pointer, touch, and Left/Right keyboard stepping.
pub struct RatingControlComponent {
    pub value: u8,
    pub max: u8,
    pub on_change: Option<Box<dyn FnMut(u8)>>,
}

impl RatingControlComponent {
    pub fn new(value: u8, max: u8) -> Self {
        let m = max.max(1);
        Self {
            value: value.min(m),
            max: m,
            on_change: None,
        }
    }
}

impl Component for RatingControlComponent {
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
        let sz = constraints.clamp((self.max as u32) * 28, env.min_hit_target().max(32));
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let step = (bounds.width / self.max as u32).max(20) as i32;
        for i in 0..self.max {
            let filled = i < self.value;
            let color = if filled {
                theme.resolved().colors.status.warning
            } else {
                theme.resolved().colors.text.tertiary
            };
            let r = Rect::new(
                bounds.x + i as i32 * step + 4,
                bounds.y + (bounds.height as i32 - 18) / 2,
                18,
                18,
            );
            painter.fill_rounded_rect(r, 9.0, color, None);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let next = match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                let rel = (pos.x - ctx.bounds.x).max(0) as u32;
                let step = (ctx.bounds.width / self.max as u32).max(1);
                Some(((rel / step) as u8 + 1).min(self.max))
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            } => Some((self.value + 1).min(self.max)),
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            } => Some(self.value.saturating_sub(1)),
            _ => None,
        };
        if let Some(v) = next {
            if v != self.value {
                self.value = v;
                if let Some(cb) = &mut self.on_change {
                    cb(v);
                }
                ctx.dirty.insert(
                    crate::runtime::tree::DirtyFlags::PAINT
                        | crate::runtime::tree::DirtyFlags::SEMANTICS,
                );
            }
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Slider,
            format!("Rating {} of {}", self.value, self.max),
            bounds,
        );
        n.focused = state.focused;
        n.value_text = Some(format!("{}/{}", self.value, self.max));
        Some(n)
    }
}

/// Interactive swatch cycling curated Horizon Glass palette colors on click/touch/keyboard.
pub struct ColorWellComponent {
    pub label: String,
    pub selected: usize,
    pub palette: Vec<ColorRgba>,
    pub on_change: Option<Box<dyn FnMut(ColorRgba)>>,
}

impl ColorWellComponent {
    pub fn new(label: impl Into<String>, palette: Vec<ColorRgba>) -> Self {
        Self {
            label: label.into(),
            selected: 0,
            palette,
            on_change: None,
        }
    }

    pub fn current(&self) -> ColorRgba {
        self.palette.get(self.selected).copied().unwrap_or_else(|| {
            dl_design::DesignSystem::default()
                .resolve()
                .colors
                .accent
                .primary
        })
    }
}

impl Component for ColorWellComponent {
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
        let p_r = env.resolved_theme().recipes.picker;
        MeasureResult::new(
            constraints.max_w.clamp(48, 160),
            p_r.min_hit_target_px.max(34),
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
        let p_r = theme.recipes().picker;
        let sw = Rect::new(bounds.x, bounds.y + (bounds.height as i32 - 24) / 2, 32, 24);
        painter.fill_rounded_rect(
            sw,
            p_r.item_radius_px.min(8.0),
            self.current(),
            Some(theme.divider()),
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 40,
                bounds.y,
                bounds.width.saturating_sub(40),
                bounds.height,
            ),
            &self.label,
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target || self.palette.is_empty() {
            return EventOutcome::Ignored;
        }
        let step = matches!(
            event,
            UiEvent::PointerDown { .. }
                | UiEvent::TouchDown { .. }
                | UiEvent::KeyDown {
                    keycode: keycode::ENTER | keycode::SPACE,
                    ..
                }
        );
        if step {
            self.selected = (self.selected + 1) % self.palette.len();
            let c = self.current();
            if let Some(cb) = &mut self.on_change {
                cb(c);
            }
            ctx.request_repaint();
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Button, &self.label, bounds);
        n.focused = state.focused;
        let c = self.current();
        n.value_text = Some(format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b));
        Some(n)
    }
}

/// Interactive `YYYY-MM-DD` date stepper backed by `crate::inputs::DateValue`.
pub struct DatePickerComponent {
    pub value: crate::inputs::DateValue,
}

impl Component for DatePickerComponent {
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
        let p_r = env.resolved_theme().recipes.picker;
        MeasureResult::new(
            constraints.max_w.clamp(120, 180),
            p_r.min_hit_target_px.max(36),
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
        let p_r = theme.recipes().picker;
        painter.fill_rounded_rect(
            bounds,
            p_r.item_radius_px,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let txt = format!(
            "{:04}-{:02}-{:02}",
            self.value.year, self.value.month, self.value.day
        );
        painter.draw_text_centered(
            bounds,
            &txt,
            theme.resolved().colors.text.primary,
            FontFace::Mono,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let delta = match event {
            UiEvent::KeyDown {
                keycode: keycode::UP | keycode::RIGHT,
                ..
            } => 1i32,
            UiEvent::KeyDown {
                keycode: keycode::DOWN | keycode::LEFT,
                ..
            } => -1i32,
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                if pos.x < ctx.bounds.x + ctx.bounds.width as i32 / 2 {
                    -1
                } else {
                    1
                }
            }
            _ => return EventOutcome::Ignored,
        };
        self.value.day = (self.value.day as i32 + delta).clamp(1, 31) as u8;
        ctx.dirty.insert(
            crate::runtime::tree::DirtyFlags::PAINT | crate::runtime::tree::DirtyFlags::SEMANTICS,
        );
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TextInput, "Date", bounds);
        n.focused = state.focused;
        n.value_text = Some(format!(
            "{:04}-{:02}-{:02}",
            self.value.year, self.value.month, self.value.day
        ));
        Some(n)
    }
}

/// Interactive `HH:MM` time stepper backed by `crate::inputs::TimeValue`.
pub struct TimePickerComponent {
    pub value: crate::inputs::TimeValue,
}

impl Component for TimePickerComponent {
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
        let p_r = env.resolved_theme().recipes.picker;
        MeasureResult::new(
            constraints.max_w.clamp(90, 130),
            p_r.min_hit_target_px.max(36),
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
        let p_r = theme.recipes().picker;
        painter.fill_rounded_rect(
            bounds,
            p_r.item_radius_px,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let txt = format!("{:02}:{:02}", self.value.hour, self.value.minute);
        painter.draw_text_centered(
            bounds,
            &txt,
            theme.resolved().colors.text.primary,
            FontFace::Mono,
            env.text_base_px,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let delta = match event {
            UiEvent::KeyDown {
                keycode: keycode::UP | keycode::RIGHT,
                ..
            } => 1i32,
            UiEvent::KeyDown {
                keycode: keycode::DOWN | keycode::LEFT,
                ..
            } => -1i32,
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                if pos.x < ctx.bounds.x + ctx.bounds.width as i32 / 2 {
                    -1
                } else {
                    1
                }
            }
            _ => return EventOutcome::Ignored,
        };
        self.value.minute = (self.value.minute as i32 + delta).rem_euclid(60) as u8;
        ctx.dirty.insert(
            crate::runtime::tree::DirtyFlags::PAINT | crate::runtime::tree::DirtyFlags::SEMANTICS,
        );
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TextInput, "Time", bounds);
        n.focused = state.focused;
        n.value_text = Some(format!("{:02}:{:02}", self.value.hour, self.value.minute));
        Some(n)
    }
}

/// Interactive media transport controls (previous, play/pause, next, seek bar, mute/volume).
pub struct MediaControlsComponent {
    pub title: String,
    pub playing: bool,
    pub muted: bool,
    pub progress: f32,
    pub volume: f32,
    pub command_prev: Option<CommandId>,
    pub command_play_pause: Option<CommandId>,
    pub command_next: Option<CommandId>,
}

impl MediaControlsComponent {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            playing: false,
            muted: false,
            progress: 0.0,
            volume: 0.8,
            command_prev: None,
            command_play_pause: None,
            command_next: None,
        }
    }
}

impl Component for MediaControlsComponent {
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
        MeasureResult::new(
            constraints.max_w.clamp(200, 340),
            env.min_hit_target().max(76),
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
        painter.fill_rounded_rect(
            bounds,
            RadiusScale::DEFAULT.card,
            theme.control_bg(),
            Some(theme.divider()),
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 12,
                bounds.y + 4,
                bounds.width.saturating_sub(68),
                22,
            ),
            &self.title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            env.text_base_px - 0.5,
        );
        let mute_txt = if self.muted { "Muted" } else { "Vol" };
        painter.draw_text_centered(
            Rect::new(bounds.right() - 56, bounds.y + 4, 48, 22),
            mute_txt,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            11.0,
        );
        // Seek bar track
        let track = Rect::new(
            bounds.x + 12,
            bounds.y + 30,
            bounds.width.saturating_sub(24),
            6,
        );
        painter.fill_rounded_rect(track, 3.0, theme.track_off(), None);
        let fill_w = (track.width as f32 * self.progress.clamp(0.0, 1.0)) as u32;
        if fill_w > 0 {
            painter.fill_rounded_rect(
                Rect::new(track.x, track.y, fill_w, 6),
                3.0,
                theme.resolved().colors.accent.primary,
                None,
            );
        }
        // Transport buttons: Prev | Play/Pause | Next
        let by = bounds.y + 42;
        let bw = bounds.width.saturating_sub(32) / 3;
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 10, by, bw, 28),
            6.0,
            theme.control_hover(),
            None,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 10, by, bw, 28),
            "Prev",
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            11.5,
        );
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 16 + bw as i32, by, bw, 28),
            6.0,
            theme.resolved().colors.accent.primary,
            None,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 16 + bw as i32, by, bw, 28),
            if self.playing { "Pause" } else { "Play" },
            theme.resolved().colors.accent.foreground,
            FontFace::SansBold,
            11.5,
        );
        painter.fill_rounded_rect(
            Rect::new(bounds.x + 22 + (bw * 2) as i32, by, bw, 28),
            6.0,
            theme.control_hover(),
            None,
        );
        painter.draw_text_centered(
            Rect::new(bounds.x + 22 + (bw * 2) as i32, by, bw, 28),
            "Next",
            theme.resolved().colors.text.primary,
            FontFace::Sans,
            11.5,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown { pos, .. } | UiEvent::TouchDown { pos, .. } => {
                if pos.y <= ctx.bounds.y + 26 && pos.x >= ctx.bounds.right() - 60 {
                    self.muted = !self.muted;
                } else if pos.y >= ctx.bounds.y + 26 && pos.y <= ctx.bounds.y + 40 {
                    let frac = ((pos.x - (ctx.bounds.x + 12)) as f32
                        / ctx.bounds.width.saturating_sub(24).max(1) as f32)
                        .clamp(0.0, 1.0);
                    self.progress = frac;
                } else {
                    let rel = (pos.x - ctx.bounds.x).max(0) as u32;
                    let w = ctx.bounds.width.max(1);
                    if rel < w / 3 {
                        if let Some(ref c) = self.command_prev {
                            ctx.emit_command(c.clone());
                        }
                    } else if rel < (w * 2) / 3 {
                        self.playing = !self.playing;
                        if let Some(ref c) = self.command_play_pause {
                            ctx.emit_command(c.clone());
                        }
                    } else if let Some(ref c) = self.command_next {
                        ctx.emit_command(c.clone());
                    }
                }
                ctx.dirty.insert(
                    crate::runtime::tree::DirtyFlags::PAINT
                        | crate::runtime::tree::DirtyFlags::SEMANTICS,
                );
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::SPACE | keycode::ENTER,
                ..
            } => {
                self.playing = !self.playing;
                if let Some(ref c) = self.command_play_pause {
                    ctx.emit_command(c.clone());
                }
                ctx.dirty.insert(
                    crate::runtime::tree::DirtyFlags::PAINT
                        | crate::runtime::tree::DirtyFlags::SEMANTICS,
                );
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::RIGHT,
                ..
            } => {
                self.progress = (self.progress + 0.05).min(1.0);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: keycode::LEFT,
                ..
            } => {
                self.progress = (self.progress - 0.05).max(0.0);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Toolbar,
            format!("Media: {}", self.title),
            bounds,
        );
        n.focused = state.focused;
        n.value_text = Some(format!(
            "{} {}%",
            if self.playing { "playing" } else { "paused" },
            (self.progress * 100.0).round() as u32
        ));
        Some(n)
    }
}

/// Ensures unused imports warning doesn't trigger if Point is used in tests.
#[allow(dead_code)]
fn _point_check(_p: Point) {}
