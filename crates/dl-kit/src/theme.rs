// SPDX-License-Identifier: MIT OR Apache-2.0
//! Immutable Horizon Glass theme snapshot backed strictly by `dl_design::ResolvedTheme`.
//!
//! All authoritative and derived fields on [`KitTheme`] are private. Callers
//! read resolved tokens, colors, recipes, material policies, and scaling solely
//! through read-only accessors and derive updated snapshots exclusively through
//! controlled `with_*` methods routed through [`ThemeResolver::resolve`].
//! External code therefore cannot mutate cached state out of sync with
//! `ResolvedTheme`.

use dl_core::{AccentColor, ColorRgba, MaterialPolicy, MaterialQuality, ThemeMode};
use dl_design::{
    AppearancePreference, ComponentRecipes, DensityMode, DesignSystem, MaterialRole, ResolvedTheme,
    ThemeResolver,
};
use dl_graphics::{MaterialClass, MaterialParams, MaterialStyle};

#[derive(Clone, Copy, Debug)]
pub struct KitTheme {
    system: DesignSystem,
    resolved: ResolvedTheme,
    surface_card: MaterialParams,
    surface_elevated: MaterialParams,
}

impl KitTheme {
    /// Resolves a fresh immutable [`KitTheme`] directly from `system`.
    pub fn from_system(system: DesignSystem) -> Self {
        let resolved = ThemeResolver::resolve(system);
        Self::from_system_and_resolved(system, resolved)
    }

    /// Constructs an immutable [`KitTheme`] from an already-resolved snapshot.
    pub fn from_resolved(resolved: ResolvedTheme) -> Self {
        let system = DesignSystem {
            appearance: match resolved.mode {
                ThemeMode::Light => AppearancePreference::Light,
                ThemeMode::Dark => AppearancePreference::Dark,
            },
            system_mode: resolved.mode,
            accent: resolved.accent,
            high_contrast: resolved.material_policy.high_contrast,
            reduce_motion: resolved.material_policy.reduced_motion,
            density: resolved.density.mode,
            scale: resolved.scale,
            text_base_px: resolved.typography.body,
            glass_opacity_pct: resolved.glass_opacity_pct,
            blur_enabled: resolved.material_policy.quality == MaterialQuality::GlassBlur,
            hardware_accelerated: resolved.material_policy.quality != MaterialQuality::Solid,
        };
        Self::from_system_and_resolved(system, resolved)
    }

    fn from_system_and_resolved(system: DesignSystem, resolved: ResolvedTheme) -> Self {
        let surface_card = resolved.material(MaterialRole::Card).params;
        let surface_elevated = resolved.material(MaterialRole::Floating).params;
        Self {
            system,
            resolved,
            surface_card,
            surface_elevated,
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
        let mut resolved = ThemeResolver::resolve(sys);
        resolved.material_policy = policy;
        Self::from_system_and_resolved(sys, resolved)
    }

    // --- Read-only accessors (single immutable snapshot) ---

    #[inline]
    pub const fn system(&self) -> DesignSystem {
        self.system
    }

    #[inline]
    pub const fn resolved(&self) -> &ResolvedTheme {
        &self.resolved
    }

    #[inline]
    pub const fn mode(&self) -> ThemeMode {
        self.resolved.mode
    }

    #[inline]
    pub const fn material_policy(&self) -> MaterialPolicy {
        self.resolved.material_policy
    }

    #[inline]
    pub const fn glass_opacity_pct(&self) -> u8 {
        self.resolved.glass_opacity_pct
    }

    #[inline]
    pub const fn surface_card(&self) -> MaterialParams {
        self.surface_card
    }

    #[inline]
    pub const fn surface_elevated(&self) -> MaterialParams {
        self.surface_elevated
    }

    #[inline]
    pub const fn control_bg(&self) -> ColorRgba {
        self.resolved.colors.surface.control
    }

    #[inline]
    pub const fn control_hover(&self) -> ColorRgba {
        self.resolved.colors.interaction.hover
    }

    #[inline]
    pub const fn divider(&self) -> ColorRgba {
        self.resolved.colors.border.separator
    }

    #[inline]
    pub const fn track_off(&self) -> ColorRgba {
        self.resolved.colors.surface.track_off
    }

    #[inline]
    pub const fn scale(&self) -> i32 {
        self.resolved.scale
    }

    /// Authoritative component recipes from `ResolvedTheme`.
    #[inline]
    pub const fn recipes(&self) -> &ComponentRecipes {
        &self.resolved.recipes
    }

    // --- Controlled resolver transitions (never mutate derived fields directly) ---

    /// Re-resolves the entire immutable snapshot with a clamped glass opacity.
    pub fn with_glass_opacity(self, opacity_pct: u8) -> Self {
        let mut sys = self.system;
        sys.glass_opacity_pct = opacity_pct.clamp(10, 100);
        let mut resolved = ThemeResolver::resolve(sys);
        resolved.material_policy = self.resolved.material_policy;
        Self::from_system_and_resolved(sys, resolved)
    }

    /// Re-resolves with a new appearance preference (`Light`, `Dark`, or `System`).
    pub fn with_appearance(self, appearance: AppearancePreference) -> Self {
        let mut sys = self.system;
        sys.appearance = appearance;
        Self::from_system(sys)
    }

    /// Re-resolves with a new accent color.
    pub fn with_accent(self, accent: AccentColor) -> Self {
        let mut sys = self.system;
        sys.accent = accent;
        Self::from_system(sys)
    }

    /// Re-resolves with a new density mode (`TouchFirst` or `PointerFirst`).
    pub fn with_density(self, density: DensityMode) -> Self {
        let mut sys = self.system;
        sys.density = density;
        Self::from_system(sys)
    }

    /// Re-resolves with updated high-contrast accessibility mode.
    pub fn with_high_contrast(self, high_contrast: bool) -> Self {
        let mut sys = self.system;
        sys.high_contrast = high_contrast;
        Self::from_system(sys)
    }

    /// Re-resolves with updated reduced-motion accessibility preference.
    pub fn with_reduce_motion(self, reduce_motion: bool) -> Self {
        let mut sys = self.system;
        sys.reduce_motion = reduce_motion;
        Self::from_system(sys)
    }

    /// Re-resolves with an explicit `MaterialPolicy` (e.g., software fallback).
    pub fn with_material_policy(self, policy: MaterialPolicy) -> Self {
        let mut sys = self.system;
        sys.high_contrast = policy.high_contrast;
        sys.reduce_motion = policy.reduced_motion;
        sys.blur_enabled = policy.quality == MaterialQuality::GlassBlur;
        sys.hardware_accelerated = policy.quality != MaterialQuality::Solid;
        let mut resolved = ThemeResolver::resolve(sys);
        resolved.material_policy = policy;
        Self::from_system_and_resolved(sys, resolved)
    }

    /// Returns true if all derived accessors match `self.resolved()` identically.
    pub fn is_consistent(&self) -> bool {
        self.mode() == self.resolved.mode
            && self.material_policy() == self.resolved.material_policy
            && self.glass_opacity_pct() == self.resolved.glass_opacity_pct
            && self.control_bg() == self.resolved.colors.surface.control
            && self.control_hover() == self.resolved.colors.interaction.hover
            && self.divider() == self.resolved.colors.border.separator
            && self.track_off() == self.resolved.colors.surface.track_off
            && self.scale() == self.resolved.scale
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
    use dl_design::FallbackMode;

    #[test]
    fn kit_theme_snapshot_stays_strictly_consistent_with_resolved() {
        let base = DesignSystem::default().resolve();
        let theme = KitTheme::from_resolved(base);
        assert!(theme.is_consistent());
        let adjusted = theme.with_glass_opacity(42);
        assert_eq!(adjusted.glass_opacity_pct(), 42);
        assert_eq!(adjusted.resolved().glass_opacity_pct, 42);
        assert!(adjusted.is_consistent());
        assert_eq!(adjusted.recipes().button, base.recipes.button);
        // Clamping holds for out-of-range inputs.
        assert_eq!(theme.with_glass_opacity(0).glass_opacity_pct(), 10);
        assert_eq!(theme.with_glass_opacity(255).glass_opacity_pct(), 100);
    }

    #[test]
    fn appearance_changes_update_semantic_colors_and_keep_consistency() {
        let dark = KitTheme::from_system(DesignSystem::default());
        let light = dark.with_appearance(AppearancePreference::Light);
        assert_eq!(dark.mode(), ThemeMode::Dark);
        assert_eq!(light.mode(), ThemeMode::Light);
        assert_ne!(
            dark.resolved().colors.surface.canvas,
            light.resolved().colors.surface.canvas
        );
        assert_ne!(dark.control_bg(), light.control_bg());
        assert!(dark.is_consistent());
        assert!(light.is_consistent());
    }

    #[test]
    fn accent_changes_update_dependent_styling_and_keep_consistency() {
        let blue = KitTheme::from_system(DesignSystem::default());
        let purple = blue.with_accent(AccentColor::Purple);
        assert_ne!(
            blue.resolved().colors.accent.primary,
            purple.resolved().colors.accent.primary
        );
        assert_eq!(
            purple.resolved().colors.accent.primary,
            dl_design::accent_swatch(AccentColor::Purple, ThemeMode::Dark)
        );
        assert!(purple.is_consistent());
    }

    #[test]
    fn density_changes_update_component_recipe_dimensions() {
        let touch =
            KitTheme::from_system(DesignSystem::default()).with_density(DensityMode::TouchFirst);
        let pointer = touch.with_density(DensityMode::PointerFirst);
        assert!(touch.recipes().button.min_height_px > pointer.recipes().button.min_height_px);
        assert!(touch.recipes().nav_entry.height_px > pointer.recipes().nav_entry.height_px);
        assert!(
            touch.recipes().window_chrome.titlebar_height_px
                > pointer.recipes().window_chrome.titlebar_height_px
        );
        assert!(touch.is_consistent());
        assert!(pointer.is_consistent());
    }

    #[test]
    fn accessibility_settings_affect_resolved_theme_and_material_fallback() {
        let standard = KitTheme::from_system(DesignSystem::default());
        let hc = standard.with_high_contrast(true);
        assert!(hc.material_policy().high_contrast);
        assert_eq!(
            hc.resolve_role(MaterialRole::Panel).fallback,
            FallbackMode::SolidHighContrast
        );
        let rm = standard.with_reduce_motion(true);
        assert!(rm.material_policy().reduced_motion);
        assert!(hc.is_consistent());
        assert!(rm.is_consistent());
    }

    #[test]
    fn controlled_material_policy_updates_surface_caches_atomically() {
        let gpu = KitTheme::from_system(DesignSystem::default());
        let sw_policy = MaterialPolicy {
            quality: MaterialQuality::Solid,
            reduced_motion: true,
            high_contrast: false,
        };
        let sw = gpu.with_material_policy(sw_policy);
        assert_eq!(sw.material_policy(), sw_policy);
        assert_eq!(
            sw.resolve_role(MaterialRole::Card).fallback,
            FallbackMode::SolidSoftware
        );
        assert_ne!(gpu.surface_card(), sw.surface_card());
        assert!(sw.is_consistent());
    }
}
