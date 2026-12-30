// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared Horizon Glass surface primitives built atop a single canonical
//! `MaterialRole` + `Painter::draw_material_style` rendering path:
//! - `GlassSurface`
//! - `GlassCard`
//! - `GlassPanel`
//! - `FloatingSurface`
//! - `ModalSurface`
//! - `GlassPopover`
//! - `DockSurface`
//!
//! Zero duplicated blur, tint, border, shadow, or fallback drawing logic.

use std::any::Any;

use dl_core::Rect;
use dl_design::{ElevationToken, MaterialRecipe, MaterialRole};

use crate::a11y::{A11yNode, A11yRole};
use crate::layout::InsetsPx;
use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::tree::{Component, Environment, NodeId, NodeInteraction};

/// Resolves `role` from the active `ResolvedTheme::recipes` snapshot so
/// theme-level recipe overrides automatically propagate to all glass primitives.
fn active_material_recipe(theme: &crate::KitTheme, role: MaterialRole) -> MaterialRecipe {
    let r = theme.recipes();
    match role {
        MaterialRole::Card => r.card,
        MaterialRole::Panel => r.panel,
        MaterialRole::Floating => r.floating,
        MaterialRole::Modal => r.modal,
        MaterialRole::Popover => r.popover,
        MaterialRole::Dock => r.dock,
        MaterialRole::Sidebar => r.sidebar,
        MaterialRole::Notification => r.notification,
        _ => MaterialRecipe::for_role(role),
    }
}

/// Shared internal paint helper used by every Horizon Glass surface primitive.
fn paint_glass_recipe(
    painter: &mut Painter<'_>,
    bounds: Rect,
    recipe: MaterialRecipe,
    radius_override: Option<f32>,
) {
    let radius = radius_override.unwrap_or(recipe.radius_px);
    painter.draw_material_role(bounds, radius, recipe.role, recipe.elevation);
}

fn measure_padded(
    constraints: LayoutConstraints,
    children: &[MeasureResult],
    padding: InsetsPx,
) -> MeasureResult {
    let cw = children.iter().map(|c| c.size.width).max().unwrap_or(0);
    let ch = children.iter().map(|c| c.size.height).max().unwrap_or(0);
    let sz = constraints.clamp(
        cw + padding.left + padding.right,
        ch + padding.top + padding.bottom,
    );
    MeasureResult::new(sz.width, sz.height)
}

fn arrange_padded(bounds: Rect, children_len: usize, padding: InsetsPx) -> Vec<Rect> {
    let inner = padding.apply(bounds);
    vec![inner; children_len]
}

/// Core configurable Horizon Glass surface backed by any `MaterialRole`.
pub struct GlassSurface {
    pub role: MaterialRole,
    pub radius_override: Option<f32>,
    pub padding: InsetsPx,
    pub elevation_override: Option<ElevationToken>,
    pub a11y_role: A11yRole,
    pub a11y_label: Option<String>,
    pub modal: bool,
}

impl GlassSurface {
    pub const fn new(role: MaterialRole) -> Self {
        let recipe = MaterialRecipe::for_role(role);
        Self {
            role,
            radius_override: None,
            padding: InsetsPx::all(recipe.default_padding_px),
            elevation_override: None,
            a11y_role: A11yRole::Card,
            a11y_label: None,
            modal: false,
        }
    }

    pub fn radius(mut self, radius_px: f32) -> Self {
        self.radius_override = Some(radius_px);
        self
    }

    pub fn padding(mut self, padding: InsetsPx) -> Self {
        self.padding = padding;
        self
    }

    pub fn elevation(mut self, elevation: ElevationToken) -> Self {
        self.elevation_override = Some(elevation);
        self
    }

    pub fn a11y(mut self, role: A11yRole, label: impl Into<String>) -> Self {
        self.a11y_role = role;
        self.a11y_label = Some(label.into());
        self
    }

    pub fn recipe(&self) -> MaterialRecipe {
        let mut r = MaterialRecipe::for_role(self.role);
        if let Some(el) = self.elevation_override {
            r.elevation = el;
        }
        r
    }
}

impl Component for GlassSurface {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        self.modal
    }
    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        measure_padded(constraints, children, self.padding)
    }
    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        arrange_padded(bounds, children.len(), self.padding)
    }
    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let mut recipe = active_material_recipe(painter.theme(), self.role);
        if let Some(el) = self.elevation_override {
            recipe.elevation = el;
        }
        paint_glass_recipe(painter, bounds, recipe, self.radius_override);
    }
    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        self.a11y_label
            .as_ref()
            .map(|lbl| A11yNode::new(id.raw(), self.a11y_role, lbl, bounds))
    }
}

macro_rules! define_glass_primitive {
    ($name:ident, $role:expr, $a11y:expr, $modal:expr, $doc:literal) => {
        #[doc = $doc]
        pub struct $name {
            pub inner: GlassSurface,
        }

        impl $name {
            pub const fn new() -> Self {
                Self {
                    inner: GlassSurface {
                        role: $role,
                        radius_override: None,
                        padding: InsetsPx::all(MaterialRecipe::for_role($role).default_padding_px),
                        elevation_override: None,
                        a11y_role: $a11y,
                        a11y_label: None,
                        modal: $modal,
                    },
                }
            }

            pub fn padding(mut self, padding: InsetsPx) -> Self {
                self.inner.padding = padding;
                self
            }

            pub fn radius(mut self, radius_px: f32) -> Self {
                self.inner.radius_override = Some(radius_px);
                self
            }

            pub fn label(mut self, label: impl Into<String>) -> Self {
                self.inner.a11y_label = Some(label.into());
                self
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl Component for $name {
            fn as_any(&self) -> &dyn Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn Any {
                self
            }
            fn is_modal_scope(&self) -> bool {
                self.inner.is_modal_scope()
            }
            fn measure(
                &mut self,
                constraints: LayoutConstraints,
                children: &[MeasureResult],
                env: &Environment,
            ) -> MeasureResult {
                self.inner.measure(constraints, children, env)
            }
            fn arrange(
                &mut self,
                bounds: Rect,
                children: &[MeasureResult],
                env: &Environment,
            ) -> Vec<Rect> {
                self.inner.arrange(bounds, children, env)
            }
            fn paint(
                &self,
                painter: &mut Painter<'_>,
                bounds: Rect,
                state: NodeInteraction,
                env: &Environment,
            ) {
                self.inner.paint(painter, bounds, state, env);
            }
            fn semantics(
                &self,
                id: NodeId,
                bounds: Rect,
                state: NodeInteraction,
            ) -> Option<A11yNode> {
                self.inner.semantics(id, bounds, state)
            }
        }
    };
}

define_glass_primitive!(
    GlassCard,
    MaterialRole::Card,
    A11yRole::Card,
    false,
    "Elevated card surface using the canonical `MaterialRole::Card` recipe."
);
define_glass_primitive!(
    GlassPanel,
    MaterialRole::Panel,
    A11yRole::Card,
    false,
    "Raised panel / inspector surface using the canonical `MaterialRole::Panel` recipe."
);
define_glass_primitive!(
    FloatingSurface,
    MaterialRole::Floating,
    A11yRole::Window,
    false,
    "Floating window / toolbar surface using the canonical `MaterialRole::Floating` recipe."
);
define_glass_primitive!(
    ModalSurface,
    MaterialRole::Modal,
    A11yRole::Dialog,
    true,
    "Modal overlay surface using the canonical `MaterialRole::Modal` recipe and focus trap."
);
define_glass_primitive!(
    GlassPopover,
    MaterialRole::Popover,
    A11yRole::Popover,
    false,
    "Anchored popover / menu surface using the canonical `MaterialRole::Popover` recipe."
);
define_glass_primitive!(
    DockSurface,
    MaterialRole::Dock,
    A11yRole::Toolbar,
    false,
    "Floating desktop Dock capsule surface using the canonical `MaterialRole::Dock` recipe."
);

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::Size;
    use dl_design::{AppearancePreference, DesignSystem, FallbackMode, ThemeMode};
    use dl_ui::{Canvas, PixelFormat};

    #[test]
    fn all_glass_primitives_render_across_modes_and_fallbacks() {
        for (mode, hc, hw, blur, expected_fb) in [
            (ThemeMode::Dark, false, true, true, FallbackMode::None),
            (ThemeMode::Light, false, true, true, FallbackMode::None),
            (
                ThemeMode::Dark,
                false,
                true,
                false,
                FallbackMode::TranslucentNoBlur,
            ),
            (
                ThemeMode::Dark,
                true,
                true,
                true,
                FallbackMode::SolidHighContrast,
            ),
            (
                ThemeMode::Light,
                false,
                false,
                false,
                FallbackMode::SolidSoftware,
            ),
        ] {
            let sys = DesignSystem {
                appearance: if mode == ThemeMode::Light {
                    AppearancePreference::Light
                } else {
                    AppearancePreference::Dark
                },
                high_contrast: hc,
                hardware_accelerated: hw,
                blur_enabled: blur,
                ..DesignSystem::default()
            };
            let resolved = sys.resolve();
            let theme = crate::KitTheme::from_resolved(resolved);
            for role in MaterialRole::ALL {
                assert_eq!(theme.resolve_role(role).fallback, expected_fb);
            }
            let mut canvas = Canvas::new(220, 120, PixelFormat::Argb8888);
            let mut painter = Painter::new(&mut canvas, &theme, None, None);
            let bounds = Rect::new(12, 12, 180, 80);
            let state = NodeInteraction::default();
            let env = Environment::default();
            GlassCard::new().paint(&mut painter, bounds, state, &env);
            GlassPanel::new().paint(&mut painter, bounds, state, &env);
            FloatingSurface::new().paint(&mut painter, bounds, state, &env);
            ModalSurface::new().paint(&mut painter, bounds, state, &env);
            GlassPopover::new().paint(&mut painter, bounds, state, &env);
            DockSurface::new().paint(&mut painter, bounds, state, &env);
            assert!(canvas.as_bytes().iter().any(|&b| b != 0));
            assert!(ModalSurface::new().is_modal_scope());
            assert!(!GlassCard::new().is_modal_scope());
            let mut card = GlassCard::new();
            assert_eq!(
                card.measure(
                    LayoutConstraints::loose(Size::new(200, 100)),
                    &[MeasureResult::new(60, 20)],
                    &env
                )
                .size
                .width,
                60 + card.inner.padding.left + card.inner.padding.right
            );
        }
    }
}
