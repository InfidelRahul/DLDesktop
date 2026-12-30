// SPDX-License-Identifier: MIT OR Apache-2.0
//! Horizon Glass theme adapter backed directly by `dl_design::ResolvedTheme`.

use dl_core::{AccentColor, ColorRgba, DesignTokens, MaterialPolicy, MaterialQuality, ThemeMode};
use dl_design::{AppearancePreference, DensityMode, DesignSystem, MaterialRole, ResolvedTheme};
use dl_graphics::{MaterialClass, MaterialParams, MaterialStyle};

#[derive(Clone, Copy, Debug)]
pub struct KitTheme {
    pub mode: ThemeMode,
    pub tokens: DesignTokens,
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
        let tokens = resolved.legacy_tokens();
        let surface_card = resolved.material(MaterialRole::Card).params;
        let surface_elevated = resolved.material(MaterialRole::Floating).params;
        Self {
            mode: resolved.mode,
            tokens,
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

    pub fn with_glass_opacity(mut self, opacity_pct: u8) -> Self {
        self.glass_opacity_pct = opacity_pct.clamp(10, 100);
        self.resolved.glass_opacity_pct = self.glass_opacity_pct;
        self.surface_card = self.resolved.material(MaterialRole::Card).params;
        self.surface_elevated = self.resolved.material(MaterialRole::Floating).params;
        self
    }

    /// Resolves any `MaterialClass` against this theme's live policy and opacity.
    pub fn resolve_material(&self, class: MaterialClass) -> MaterialParams {
        self.resolve_style(class).params
    }

    /// Resolves full `MaterialStyle` including centralized `FallbackMode`.
    pub fn resolve_style(&self, class: MaterialClass) -> MaterialStyle {
        MaterialStyle::resolve(
            class,
            self.mode,
            self.glass_opacity_pct,
            self.material_policy,
        )
    }

    /// Resolves a semantic `dl_design::MaterialRole` against this theme.
    pub fn resolve_role(&self, role: MaterialRole) -> MaterialStyle {
        role.resolve_style(self.mode, self.glass_opacity_pct, self.material_policy)
    }
}
