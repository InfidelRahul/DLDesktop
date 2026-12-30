// SPDX-License-Identifier: MIT OR Apache-2.0
//! Horizon Glass theme snapshot backed strictly by `dl_design::ResolvedTheme`.
//!
//! `resolved` is the single authoritative visual snapshot. Cached convenience
//! fields (`mode`, `material_policy`, `glass_opacity_pct`, `surface_card`,
//! `surface_elevated`, `control_bg`, `control_hover`, `divider`, `track_off`,
//! `scale`) are populated exclusively from `resolved` inside `from_resolved()`
//! and refreshed atomically whenever `with_glass_opacity()` re-resolves via
//! `ThemeResolver` so derived state can never drift out of sync.

use dl_core::{AccentColor, ColorRgba, MaterialPolicy, MaterialQuality, ThemeMode};
use dl_design::{
    AppearancePreference, ComponentRecipes, DensityMode, DesignSystem, MaterialRole, ResolvedTheme,
};
use dl_graphics::{MaterialClass, MaterialParams, MaterialStyle};

#[derive(Clone, Copy, Debug)]
pub struct KitTheme {
    pub mode: ThemeMode,
    pub resolved: ResolvedTheme,
    pub material_policy: MaterialPolicy,
    pub glass_opacity_pct: u8,
    pub surface_card: MaterialParams,
    pub surface_elevated: MaterialParams,
    pub control_bg: ColorRgba,
    pub control_hover: ColorRgba,
    pub divider: ColorRgba,
    pub track_off: ColorRgba,
    pub scale: i32,
}

impl KitTheme {
    pub fn from_resolved(resolved: ResolvedTheme) -> Self {
        let surface_card = resolved.material(MaterialRole::Card).params;
        let surface_elevated = resolved.material(MaterialRole::Floating).params;
        Self {
            mode: resolved.mode,
            resolved,
            material_policy: resolved.material_policy,
            glass_opacity_pct: resolved.glass_opacity_pct,
            surface_card,
            surface_elevated,
            control_bg: resolved.colors.surface.control,
            control_hover: resolved.colors.interaction.hover,
            divider: resolved.colors.border.separator,
            track_off: resolved.colors.surface.track_off,
            scale: resolved.scale,
        }
    }

    pub fn new(mode: ThemeMode, accent: AccentColor, policy: MaterialPolicy, scale: i32) -> Self {
        let sys = DesignSystem {
            appearance: match mode {
                ThemeMode::Light => AppearancePreference::Light,
                ThemeMode::Dark => AppearancePreference::Dark,
            },
            system_mode: mode,
            accent,
            high_contrast: policy.high_contrast,
            reduce_motion: policy.reduced_motion,
            density: DensityMode::TouchFirst,
            scale,
            glass_opacity_pct: 76,
            blur_enabled: policy.quality == MaterialQuality::GlassBlur,
            hardware_accelerated: policy.quality != MaterialQuality::Solid,
            ..DesignSystem::default()
        };
        let mut resolved = sys.resolve();
        resolved.material_policy = policy;
        Self::from_resolved(resolved)
    }

    /// Re-derives the entire immutable snapshot with a clamped glass opacity.
    pub fn with_glass_opacity(self, opacity_pct: u8) -> Self {
        let mut resolved = self.resolved;
        resolved.glass_opacity_pct = opacity_pct.clamp(10, 100);
        Self::from_resolved(resolved)
    }

    /// Authoritative component recipes from `ResolvedTheme`.
    pub const fn recipes(&self) -> &ComponentRecipes {
        &self.resolved.recipes
    }

    /// Returns true if cached convenience fields match `self.resolved` identically.
    pub fn is_consistent(&self) -> bool {
        self.mode == self.resolved.mode
            && self.material_policy == self.resolved.material_policy
            && self.glass_opacity_pct == self.resolved.glass_opacity_pct
            && self.control_bg == self.resolved.colors.surface.control
            && self.control_hover == self.resolved.colors.interaction.hover
            && self.divider == self.resolved.colors.border.separator
            && self.track_off == self.resolved.colors.surface.track_off
            && self.scale == self.resolved.scale
            && self.surface_card == self.resolved.material(MaterialRole::Card).params
            && self.surface_elevated == self.resolved.material(MaterialRole::Floating).params
    }

    /// Resolves any `MaterialClass` against this theme's live policy and opacity.
    pub fn resolve_material(&self, class: MaterialClass) -> MaterialParams {
        self.resolve_style(class).params
    }

    /// Resolves full `MaterialStyle` including centralized `FallbackMode`.
    pub fn resolve_style(&self, class: MaterialClass) -> MaterialStyle {
        MaterialStyle::resolve(
            class,
            self.resolved.mode,
            self.resolved.glass_opacity_pct,
            self.resolved.material_policy,
        )
    }

    /// Resolves a semantic `dl_design::MaterialRole` against this theme.
    pub fn resolve_role(&self, role: MaterialRole) -> MaterialStyle {
        role.resolve_style(
            self.resolved.mode,
            self.resolved.glass_opacity_pct,
            self.resolved.material_policy,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_theme_snapshot_stays_strictly_consistent_with_resolved() {
        let base = DesignSystem::default().resolve();
        let theme = KitTheme::from_resolved(base);
        assert!(theme.is_consistent());
        let adjusted = theme.with_glass_opacity(42);
        assert_eq!(adjusted.glass_opacity_pct, 42);
        assert_eq!(adjusted.resolved.glass_opacity_pct, 42);
        assert!(adjusted.is_consistent());
        assert_eq!(adjusted.recipes().button, base.recipes.button);
    }
}
