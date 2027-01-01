// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-design`: canonical design system for DLDesktop (Horizon Glass).
//!
//! Owns the primitive palette, semantic color tokens, typography, geometry,
//! spacing, elevation, Z-layering, motion specifications, responsive density,
//! semantic material roles, component visual recipes, and centralized theme
//! resolution. Depends only on `dl-core` and `dl-graphics` (never the reverse).

pub mod density;
pub mod geometry;
pub mod materials;
pub mod motion;
pub mod palette;
pub mod recipes;
pub mod responsive;
pub mod semantic;
pub mod system;
pub mod typography;

pub use density::{DensityMetrics, DensityMode};
pub use dl_core::{
    AccentColor, CanonicalDesignReference, ColorRgba, DockPosition, MaterialPolicy,
    MaterialQuality, ThemeMode, UiStyle, CANONICAL_DESIGN_REFERENCE,
};
pub use dl_graphics::{
    FallbackMode, HlgLighting, MaterialClass, MaterialConfig, MaterialParams, MaterialStyle,
    HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT, HLG_EDGE_TINT_INTENSITY,
};
pub use geometry::{
    BorderWidthScale, ControlHeightScale, ElevationToken, IconSizeScale, RadiusScale, SpacingScale,
    ZLayerTokens,
};
pub use materials::{MaterialRecipe, MaterialRole};
pub use motion::{MotionCurve, MotionSpec, SpringSpec};
pub use palette::{
    accent_swatch, HlgOpticalTokens, IconTilePalette, NeutralPalette, StatusPalette,
};
pub use recipes::{
    BannerRecipe, ButtonMetrics, ButtonRecipe, ButtonSize, ChipRecipe, ComponentRecipes,
    DialogRecipe, DockItemRecipe, InputRecipe, InspectorRecipe, ListTableRecipe, MenuRecipe,
    NavEntryRecipe, PickerRecipe, SearchFieldRecipe, StateViewRecipe, TabRecipe, ToastRecipe,
    ToggleRecipe, ToolbarRecipe, WindowChromeRecipe,
};
pub use responsive::{
    DisplayClass, DisplayValidationTarget, ResponsiveBreakpoints, ResponsivePolicy,
    VALIDATION_DISPLAY_MATRIX,
};
pub use semantic::{
    AccentColors, BorderColors, InteractionColors, OverlayColors, SemanticColors, SurfaceColors,
    TextColors,
};
pub use system::{
    adaptive_ink, meets_wcag_aa, relative_luminance, wcag_contrast_ratio, AppearancePreference,
    DesignSystem, ResolvedTheme, ThemeResolver,
};
pub use typography::{FontFamilyRole, FontWeight, TextStyle, TypeScale};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_resolver_covers_appearances_accents_density_and_accessibility() {
        for pref in [
            AppearancePreference::Light,
            AppearancePreference::Dark,
            AppearancePreference::System,
        ] {
            for accent in AccentColor::ALL {
                let sys = DesignSystem {
                    appearance: pref,
                    system_mode: ThemeMode::Light,
                    accent,
                    ..DesignSystem::default()
                };
                let t = sys.resolve();
                let expected = pref.resolve(ThemeMode::Light);
                assert_eq!(t.mode, expected);
                assert_eq!(t.colors.accent.primary, accent.color(expected));
                assert!(meets_wcag_aa(
                    t.colors.text.primary,
                    t.colors.surface.canvas,
                    false
                ));
                assert_eq!(
                    t.colors.by_name("text.primary"),
                    Some(t.colors.text.primary)
                );
                assert_eq!(
                    t.colors.by_name("status.error"),
                    Some(t.colors.status.error)
                );
                assert_eq!(
                    t.colors.by_name("interaction.focus"),
                    Some(t.colors.interaction.focus)
                );
            }
        }

        let hc = DesignSystem {
            high_contrast: true,
            reduce_motion: true,
            density: DensityMode::PointerFirst,
            ..DesignSystem::default()
        }
        .resolve();
        assert_eq!(hc.material_policy.quality, MaterialQuality::Solid);
        assert!(hc.material_policy.reduced_motion);
        assert_eq!(
            hc.density.min_hit_target_px,
            ControlHeightScale::DEFAULT.compact
        );
        assert_eq!(
            hc.recipes.button.min_height_px,
            ControlHeightScale::DEFAULT.regular
        );
        assert_eq!(
            hc.material(MaterialRole::Modal).fallback,
            FallbackMode::SolidHighContrast
        );

        let touch = DensityMode::TouchFirst.metrics();
        assert!(touch.min_hit_target_px >= 48);
        let touch_r = ComponentRecipes::for_density(touch);
        let ptr_r = ComponentRecipes::for_density(DensityMode::PointerFirst.metrics());
        assert!(touch_r.nav_entry.height_px > ptr_r.nav_entry.height_px);
        assert!(touch_r.list_table.row_height_px > ptr_r.list_table.row_height_px);
        assert!(touch_r.search_field.clear_hit_px >= 48);
        assert!(touch_r.toggle.min_hit_target_px >= 48);
        assert!(touch_r.picker.min_hit_target_px >= 48);
        assert!(wcag_contrast_ratio(NeutralPalette::WHITE, NeutralPalette::INK_950) > 15.0);
        assert_eq!(MotionSpec::WINDOW_OPEN.effective_duration_ms(true), 40);
    }

    #[test]
    fn all_material_roles_resolve_cleanly_across_modes_and_fallbacks() {
        for role in MaterialRole::ALL {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let glass = DesignSystem {
                    appearance: match mode {
                        ThemeMode::Light => AppearancePreference::Light,
                        ThemeMode::Dark => AppearancePreference::Dark,
                    },
                    hardware_accelerated: true,
                    blur_enabled: true,
                    ..DesignSystem::default()
                }
                .resolve();
                let sw = DesignSystem {
                    hardware_accelerated: false,
                    ..DesignSystem::default()
                }
                .resolve();
                let no_blur = DesignSystem {
                    hardware_accelerated: true,
                    blur_enabled: false,
                    ..DesignSystem::default()
                }
                .resolve();
                let s_glass = glass.material(role);
                let s_sw = sw.material(role);
                let s_nb = no_blur.material(role);
                assert!(s_glass.params.tint_alpha > 0.0);
                assert_eq!(s_sw.fallback, FallbackMode::SolidSoftware);
                assert_eq!(s_sw.params.blur_radius_px, 0.0);
                assert_eq!(s_nb.fallback, FallbackMode::TranslucentNoBlur);
                assert_eq!(s_nb.params.blur_radius_px, 0.0);
                assert!(role.min_contrast_ratio(false) >= 4.5);
                assert!(role.min_contrast_ratio(true) >= 7.0);
                assert!(role.fallback_alpha_floor(true) > role.fallback_alpha_floor(false));
            }
        }
    }
}
