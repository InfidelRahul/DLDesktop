// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable form composition, grouped actions, status, key-value readout,
//! circular progress ring, and selectable card components built directly on
//! canonical `dl-design` tokens, HLG optical glass, and `dl-kit` semantics.

use std::any::Any;

use dl_core::{ColorRgba, Point, Rect};
use dl_design::{ElevationToken, MaterialRole, NeutralPalette};
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole, LiveRegion};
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

/// Semantic status tone paired with an icon and text label so status is never
/// communicated by color alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StatusTone {
    Success,
    Warning,
    Error,
    #[default]
    Info,
    Offline,
}

impl StatusTone {
    pub const fn icon(self) -> IconName {
        match self {
            Self::Success => IconName::Check,
            Self::Warning => IconName::Warning,
            Self::Error => IconName::CloseCircle,
            Self::Info => IconName::Information,
            Self::Offline => IconName::Cross,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Success => "OK",
            Self::Warning => "Warning",
            Self::Error => "Error",
            Self::Info => "Info",
            Self::Offline => "Offline",
        }
    }
}

/// Non-color-only semantic status indicator (dot + icon + label).
pub struct StatusIndicatorComponent {
    pub tone: StatusTone,
    pub text: String,
}

impl StatusIndicatorComponent {
    pub fn new(tone: StatusTone, text: impl Into<String>) -> Self {
        Self {
            tone,
            text: text.into(),
        }
    }
}

impl Component for StatusIndicatorComponent {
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
        let px = (env.text_base_px - 1.0).max(11.0);
        let tw = dl_ui::FontAtlas::for_face(FontFace::SansBold)
            .measure_width(&self.text, px)
            .ceil() as u32;
        let sz = constraints.clamp(tw + 44, 24);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let dark = painter.theme().mode() == dl_core::ThemeMode::Dark;
        let c = painter.theme().resolved().colors;
        let tone_col = match self.tone {
            StatusTone::Success => c.status.success,
            StatusTone::Warning => c.status.warning,
            StatusTone::Error => c.status.error,
            StatusTone::Info => c.status.info,
            StatusTone::Offline => c.text.tertiary,
        };
        let accent_ink = tone_col.scale_brightness(if dark { 1.24 } else { 0.74 });
        let px = (env.text_base_px - 1.0).max(11.0);
        let pill_r = bounds.height as f32 * 0.5;
        painter.fill_rounded_rect(
            bounds,
            pill_r,
            tone_col.with_alpha(if dark { 48 } else { 32 }),
            Some(accent_ink.with_alpha(if dark { 128 } else { 112 })),
        );
        let ic_y = bounds.y + (bounds.height as i32 - 12) / 2;
        painter.draw_icon(
            Rect::new(bounds.x + 8, ic_y, 12, 12),
            self.tone.icon(),
            IconVariant::Outline,
            accent_ink,
        );
        painter.draw_text_vcentered(
            Rect::new(
                bounds.x + 25,
                bounds.y,
                bounds.width.saturating_sub(32),
                bounds.height,
            ),
            &self.text,
            c.text.primary,
            FontFace::SansBold,
            px,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Label,
            format!("{}: {}", self.tone.label(), self.text),
            bounds,
        );
        n.live = if matches!(self.tone, StatusTone::Error | StatusTone::Warning) {
            LiveRegion::Assertive
        } else {
            LiveRegion::Off
        };
        Some(n)
    }
}

/// Clean key-value readout row for System, About, Properties, and Inspector panes.
pub struct KeyValueRowComponent {
    pub key: String,
    pub value: String,
    pub mono_value: bool,
}

impl KeyValueRowComponent {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            mono_value: false,
        }
    }

    pub fn mono(mut self, mono: bool) -> Self {
        self.mono_value = mono;
        self
    }
}

impl Component for KeyValueRowComponent {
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
        let h = env.min_hit_target().clamp(26, 34);
        let sz = constraints.clamp(constraints.max_w.clamp(160, 560), h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        let kw = (bounds.width * 40 / 100).clamp(80, 200);
        let vw = bounds.width.saturating_sub(kw + 12);
        painter.draw_text_vcentered(
            Rect::new(bounds.x, bounds.y, kw, bounds.height),
            &self.key,
            c.text.secondary,
            FontFace::Sans,
            env.text_base_px,
        );
        let vface = if self.mono_value {
            FontFace::Mono
        } else {
            FontFace::SansBold
        };
        painter.draw_text_vcentered(
            Rect::new(bounds.x + kw as i32 + 12, bounds.y, vw, bounds.height),
            &self.value,
            c.text.primary,
            vface,
            env.text_base_px,
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Label, &self.key, bounds);
        n.value_text = Some(self.value.clone());
        Some(n)
    }
}

/// Determinate circular optical-glass progress ring (`0.0..=1.0`).
pub struct ProgressRingComponent {
    pub label: String,
    pub fraction: f32,
    pub diameter_px: u32,
    pub show_percent: bool,
}

impl ProgressRingComponent {
    pub fn new(label: impl Into<String>, fraction: f32) -> Self {
        Self {
            label: label.into(),
            fraction: fraction.clamp(0.0, 1.0),
            diameter_px: 44,
            show_percent: true,
        }
    }

    pub fn diameter(mut self, px: u32) -> Self {
        self.diameter_px = px.clamp(20, 128);
        self
    }
}

impl Component for ProgressRingComponent {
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
        let sz = constraints.clamp(self.diameter_px, self.diameter_px);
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
        let c = theme.resolved().colors;
        let d = bounds.width.min(bounds.height).max(20);
        let thick = (d as f32 * 0.11).clamp(2.5, 6.0);
        let r = (d as f32 - thick) * 0.5 - 1.0;
        let center = Point {
            x: bounds.x + (bounds.width / 2) as i32,
            y: bounds.y + (bounds.height / 2) as i32,
        };
        painter.draw_arc_ring(
            center,
            r,
            thick,
            0.0,
            std::f32::consts::TAU,
            theme.track_off(),
        );
        let frac = self.fraction.clamp(0.0, 1.0);
        if frac > 0.001 {
            painter.draw_arc_ring(
                center,
                r,
                thick,
                -std::f32::consts::FRAC_PI_2,
                std::f32::consts::TAU * frac,
                c.accent.primary,
            );
        }
        if self.show_percent && d >= 34 {
            let pct = format!("{}%", (frac * 100.0).round() as u32);
            painter.draw_text_centered(
                bounds,
                &pct,
                c.text.primary,
                FontFace::SansBold,
                (env.text_base_px - 2.0).max(9.5),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::ProgressBar, &self.label, bounds);
        n.value_text = Some(format!(
            "{}%",
            (self.fraction.clamp(0.0, 1.0) * 100.0).round() as u32
        ));
        Some(n)
    }
}

/// Interactive HLG selectable option card with focus ring, keyboard activation,
/// and non-color-only selection checkmark badge.
pub struct SelectableCardComponent {
    pub title: String,
    pub subtitle: String,
    pub icon: Option<IconName>,
    pub selected: bool,
    pub command: Option<CommandId>,
    pub on_select: Option<Box<dyn FnMut()>>,
}

impl SelectableCardComponent {
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>, selected: bool) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            icon: None,
            selected,
            command: None,
            on_select: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn command(mut self, cmd: impl Into<CommandId>) -> Self {
        self.command = Some(cmd.into());
        self
    }

    pub fn on_select(mut self, cb: impl FnMut() + 'static) -> Self {
        self.on_select = Some(Box::new(cb));
        self
    }

    fn activate(&mut self, ctx: &mut EventContext<'_>) {
        if !ctx.interaction.enabled {
            return;
        }
        self.selected = true;
        if let Some(cmd) = &self.command {
            ctx.emit_command(cmd.clone());
        }
        if let Some(cb) = &mut self.on_select {
            cb();
        }
        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }
}

impl Component for SelectableCardComponent {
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
        let h = if self.subtitle.is_empty() { 48 } else { 64 };
        let sz = constraints.clamp(
            constraints.max_w.clamp(160, 360),
            h.max(env.min_hit_target()),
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
        let c = theme.resolved().colors;
        let rad = theme.recipes().card.radius_px;
        let inter = if state.pressed && state.enabled {
            64
        } else if state.hovered && state.enabled {
            34
        } else if self.selected {
            24
        } else {
            0
        };
        painter.draw_material_role_interactive(
            bounds,
            rad,
            MaterialRole::Card,
            if self.selected && state.enabled {
                ElevationToken::MEDIUM
            } else {
                ElevationToken::LOW
            },
            inter,
        );
        let border = if self.selected {
            c.accent.primary
        } else if state.hovered && state.enabled {
            c.border.strong
        } else {
            c.border.subtle
        };
        painter.fill_rounded_rect(
            bounds,
            rad,
            if self.selected {
                c.accent.soft.with_alpha(96)
            } else {
                NeutralPalette::WHITE.with_alpha(0)
            },
            Some(border),
        );
        let mut x = bounds.x + 14;
        if let Some(ic) = self.icon {
            let iy = bounds.y + (bounds.height as i32 - 20) / 2;
            painter.draw_icon(
                Rect::new(x, iy, 20, 20),
                ic,
                if self.selected {
                    IconVariant::Filled
                } else {
                    IconVariant::Outline
                },
                if self.selected {
                    c.accent.primary
                } else {
                    c.text.secondary
                },
            );
            x += 30;
        }
        let text_w = (bounds.right() - x - 34).max(16) as u32;
        if self.subtitle.is_empty() {
            painter.draw_text_vcentered(
                Rect::new(x, bounds.y, text_w, bounds.height),
                &self.title,
                if state.enabled {
                    c.text.primary
                } else {
                    c.text.tertiary
                },
                FontFace::SansBold,
                env.text_base_px,
            );
        } else {
            painter.draw_text(
                x,
                bounds.y + 12,
                &self.title,
                if state.enabled {
                    c.text.primary
                } else {
                    c.text.tertiary
                },
                FontFace::SansBold,
                env.text_base_px,
                Some(text_w),
            );
            painter.draw_text(
                x,
                bounds.y + 33,
                &self.subtitle,
                c.text.secondary,
                FontFace::Sans,
                (env.text_base_px - 1.5).max(10.5),
                Some(text_w),
            );
        }
        if self.selected {
            let badge = Rect::new(
                bounds.right() - 28,
                bounds.y + (bounds.height as i32 - 18) / 2,
                18,
                18,
            );
            painter.fill_rounded_rect(badge, 9.0, c.accent.primary, None);
            painter.draw_icon(
                Rect::new(badge.x + 3, badge.y + 3, 12, 12),
                IconName::Check,
                IconVariant::Outline,
                c.accent.primary.on_color(),
            );
        }
        if state.focused {
            painter.draw_focus_ring(bounds, rad);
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
        let mut n = A11yNode::button(id.raw(), &self.title, bounds, state.focused);
        n.checked = Some(self.selected);
        n.disabled = !state.enabled;
        n.description = (!self.subtitle.is_empty()).then(|| self.subtitle.clone());
        n.action_command = self.command.as_ref().map(|c| c.as_str().to_owned());
        Some(n)
    }
}

/// Unified horizontal optical-glass container grouping adjacent action buttons.
pub struct ButtonGroupComponent {
    pub gap_px: u32,
}

impl Default for ButtonGroupComponent {
    fn default() -> Self {
        Self { gap_px: 2 }
    }
}

impl Component for ButtonGroupComponent {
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
        let gaps = self
            .gap_px
            .saturating_mul(children.len().saturating_sub(1) as u32);
        let w = children
            .iter()
            .map(|c| c.size.width)
            .sum::<u32>()
            .saturating_add(gaps + 6);
        let h = children
            .iter()
            .map(|c| c.size.height)
            .max()
            .unwrap_or(36)
            .saturating_add(6);
        let sz = constraints.clamp(w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let mut x = bounds.x + 3;
        let inner_h = bounds.height.saturating_sub(6);
        children
            .iter()
            .map(|m| {
                let r = Rect::new(x, bounds.y + 3, m.size.width, inner_h);
                x += m.size.width as i32 + self.gap_px as i32;
                r
            })
            .collect()
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let rad = theme.recipes().button.segmented_radius_px;
        painter.draw_material_role(bounds, rad, MaterialRole::Card, ElevationToken::NONE);
        painter.fill_rounded_rect(
            bounds,
            rad,
            if theme.mode() == dl_core::ThemeMode::Dark {
                ColorRgba::rgba(0, 0, 0, 56)
            } else {
                ColorRgba::rgba(18, 22, 40, 20)
            },
            Some(theme.resolved().colors.border.subtle),
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Toolbar,
            "Button group",
            bounds,
        ))
    }
}

/// Accessible validation summary alert banner listing form-level errors.
pub struct ValidationSummaryComponent {
    pub title: String,
    pub errors: Vec<String>,
}

impl ValidationSummaryComponent {
    pub fn new(title: impl Into<String>, errors: Vec<String>) -> Self {
        Self {
            title: title.into(),
            errors,
        }
    }
}

impl Component for ValidationSummaryComponent {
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
        if self.errors.is_empty() {
            return MeasureResult::default();
        }
        let line_h = (env.text_base_px * 1.45).ceil() as u32;
        let h = 28 + self.errors.len() as u32 * line_h;
        let sz = constraints.clamp(constraints.max_w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        _: NodeInteraction,
        env: &Environment,
    ) {
        if self.errors.is_empty() {
            return;
        }
        let theme = *painter.theme();
        let c = theme.resolved().colors;
        let rad = theme.recipes().banner.radius_px;
        painter.fill_rounded_rect(
            bounds,
            rad,
            c.status.error.with_alpha(28),
            Some(c.status.error.with_alpha(160)),
        );
        painter.draw_icon(
            Rect::new(bounds.x + 12, bounds.y + 10, 15, 15),
            IconName::Warning,
            IconVariant::Outline,
            c.status.error,
        );
        painter.draw_text(
            bounds.x + 34,
            bounds.y + 9,
            &self.title,
            c.text.primary,
            FontFace::SansBold,
            env.text_base_px,
            Some(bounds.width.saturating_sub(46)),
        );
        let line_h = (env.text_base_px * 1.45).ceil() as i32;
        for (i, err) in self.errors.iter().enumerate() {
            painter.draw_text(
                bounds.x + 34,
                bounds.y + 28 + i as i32 * line_h,
                &format!("• {err}"),
                c.text.secondary,
                FontFace::Sans,
                (env.text_base_px - 0.5).max(11.0),
                Some(bounds.width.saturating_sub(46)),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        if self.errors.is_empty() {
            return None;
        }
        let mut n = A11yNode::new(id.raw(), A11yRole::Alert, &self.title, bounds);
        n.live = LiveRegion::Assertive;
        n.value_text = Some(self.errors.join("; "));
        Some(n)
    }
}

/// Reusable form field wrapper rendering label, required marker, helper text,
/// and inline validation error around a single input child.
pub struct FormFieldComponent {
    pub label: String,
    pub required: bool,
    pub helper: Option<String>,
    pub error: Option<String>,
    pub read_only: bool,
}

impl FormFieldComponent {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            required: false,
            helper: None,
            error: None,
            read_only: false,
        }
    }

    pub fn required(mut self, req: bool) -> Self {
        self.required = req;
        self
    }

    pub fn helper(mut self, text: impl Into<String>) -> Self {
        self.helper = Some(text.into());
        self
    }

    pub fn error(mut self, text: impl Into<String>) -> Self {
        self.error = Some(text.into());
        self
    }

    pub fn read_only(mut self, ro: bool) -> Self {
        self.read_only = ro;
        self
    }
}

impl Component for FormFieldComponent {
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
        let lbl_h = (env.text_base_px * 1.45).ceil() as u32 + 4;
        let child_h = children.first().map(|c| c.size.height).unwrap_or(36);
        let msg_h = if self.error.is_some() || self.helper.is_some() {
            (env.text_base_px * 1.35).ceil() as u32 + 4
        } else {
            0
        };
        let sz = constraints.clamp(constraints.max_w, lbl_h + child_h + msg_h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let lbl_h = (env.text_base_px * 1.45).ceil() as u32 + 4;
        let msg_h = if self.error.is_some() || self.helper.is_some() {
            (env.text_base_px * 1.35).ceil() as u32 + 4
        } else {
            0
        };
        let ch = bounds.height.saturating_sub(lbl_h + msg_h);
        children
            .iter()
            .enumerate()
            .map(|(i, _)| {
                if i == 0 {
                    Rect::new(bounds.x, bounds.y + lbl_h as i32, bounds.width, ch)
                } else {
                    Rect::new(bounds.x, bounds.y, 0, 0)
                }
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
        let c = painter.theme().resolved().colors;
        let caption = if self.required {
            format!("{} *", self.label)
        } else {
            self.label.clone()
        };
        let suffix = if self.read_only { " (Read-only)" } else { "" };
        painter.draw_text(
            bounds.x,
            bounds.y + 1,
            &format!("{caption}{suffix}"),
            if state.enabled {
                c.text.primary
            } else {
                c.text.tertiary
            },
            FontFace::SansBold,
            (env.text_base_px - 0.5).max(11.5),
            Some(bounds.width),
        );
        let msg_px = (env.text_base_px - 1.5).max(10.5);
        let msg_y = bounds.bottom() - (env.text_base_px * 1.35).ceil() as i32;
        if let Some(ref err) = self.error {
            painter.draw_icon(
                Rect::new(bounds.x, msg_y + 1, 12, 12),
                IconName::Warning,
                IconVariant::Outline,
                c.status.error,
            );
            painter.draw_text(
                bounds.x + 17,
                msg_y,
                err,
                c.status.error,
                FontFace::SansBold,
                msg_px,
                Some(bounds.width.saturating_sub(17)),
            );
        } else if let Some(ref helper) = self.helper {
            painter.draw_text(
                bounds.x,
                msg_y,
                helper,
                c.text.tertiary,
                FontFace::Sans,
                msg_px,
                Some(bounds.width),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Card, &self.label, bounds);
        n.disabled = !state.enabled;
        n.description = self.error.clone().or_else(|| self.helper.clone());
        if self.required {
            n.value_text = Some("required".into());
        }
        Some(n)
    }
}

/// Vertical form container spacing fields uniformly and exposing a form role.
pub struct FormContainerComponent {
    pub title: Option<String>,
    pub gap_px: u32,
    pub submitting: bool,
}

impl FormContainerComponent {
    pub fn new(title: Option<impl Into<String>>) -> Self {
        Self {
            title: title.map(Into::into),
            gap_px: 12,
            submitting: false,
        }
    }
}

impl Component for FormContainerComponent {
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
        let hdr_h = if self.title.is_some() { 30 } else { 0 };
        let gaps = self
            .gap_px
            .saturating_mul(children.len().saturating_sub(1) as u32);
        let h: u32 = children
            .iter()
            .map(|c| c.size.height)
            .sum::<u32>()
            .saturating_add(hdr_h + gaps);
        let sz = constraints.clamp(constraints.max_w, h);
        MeasureResult::new(sz.width, sz.height)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        let mut y = bounds.y + if self.title.is_some() { 30 } else { 0 };
        children
            .iter()
            .map(|m| {
                let r = Rect::new(bounds.x, y, bounds.width, m.size.height);
                y += m.size.height as i32 + self.gap_px as i32;
                r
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
        if let Some(ref title) = self.title {
            let c = painter.theme().resolved().colors;
            painter.draw_text(
                bounds.x,
                bounds.y + 2,
                title,
                c.text.primary,
                FontFace::SansBold,
                (env.text_base_px + 2.0).max(14.0),
                Some(bounds.width),
            );
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Card,
            self.title.as_deref().unwrap_or("Form"),
            bounds,
        );
        if self.submitting {
            n.value_text = Some("submitting".into());
        }
        Some(n)
    }
}
