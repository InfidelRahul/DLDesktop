// SPDX-License-Identifier: MIT OR Apache-2.0
//! **Horizon Luminous Glass (HLG)** — the default and sole built-in theme
//! implementing [`crate::contract::ThemeDefinition`].
//!
//! Preserves HLG's exact established visual identity without redesign:
//! - Hybrid optical glass with `Clear`, `Frosted`, `Smoked`, `Satin`, and `Solid` families.
//! - Subtle near-colourless ice-blue lens tint (`rgb(232, 241, 250)` at ~9.57% edge intensity).
//! - Default `30%` background blur, strictly independent from opacity (`20%` default).
//! - Permanent crystal hairline edge illumination across all blur/opacity settings.
//! - Adaptive Light (luminous frosted daylight) and Dark (smoked obsidian) modes.

use dl_core::{MaterialPolicy, ThemeMode};
use dl_graphics::{
    HlgLighting, MaterialConfig, MaterialStyle, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT,
    HLG_DEFAULT_OPTICAL_TINT, HLG_EDGE_TINT_INTENSITY,
};

use crate::contract::{
    EffectsThemeTokens, IconThemeTokens, MaterialFamilyProfile, MaterialSystemTokens,
    ThemeCapabilities, ThemeContext, ThemeContractVersion, ThemeDefinition, ThemeId, ThemeMetadata,
    TypographySystemTokens, WindowChromeThemeTokens,
};
use crate::density::DensityMetrics;
use crate::geometry::{
    BorderWidthScale, ControlHeightScale, ElevationToken, IconSizeScale, RadiusScale, SpacingScale,
};
use crate::materials::MaterialRole;
use crate::motion::{MotionSpec, SpringSpec};
use crate::palette::NeutralPalette;
use crate::recipes::ComponentRecipes;
use crate::semantic::SemanticColors;
use crate::typography::TypeScale;

const SANS_FALLBACKS: &[&str] = &["Noto Sans", "Liberation Sans", "DejaVu Sans", "sans-serif"];
const MONO_FALLBACKS: &[&str] = &[
    "Noto Sans Mono",
    "Liberation Mono",
    "DejaVu Sans Mono",
    "monospace",
];
const DISPLAY_FALLBACKS: &[&str] = &["Inter", "Noto Sans", "DejaVu Sans", "sans-serif"];

/// Horizon Luminous Glass (HLG) — sole built-in theme implementation.
#[derive(Clone, Copy, Debug, Default)]
pub struct HlgTheme;

impl HlgTheme {
    pub const ID: ThemeId = ThemeId::HLG;
    pub const VERSION: (u16, u16, u16) = (0, 2, 0);

    pub const METADATA: ThemeMetadata = ThemeMetadata {
        id: Self::ID,
        name: "Horizon Luminous Glass",
        short_name: "HLG",
        description: "Hybrid optical-glass theme with independent blur and opacity, permanent crystal edges, and adaptive Light/Dark appearance.",
        version: Self::VERSION,
        contract_version: ThemeContractVersion::CURRENT,
        author: "DLDesktop Contributors",
        license: "MIT OR Apache-2.0",
        capabilities: ThemeCapabilities {
            light_mode: true,
            dark_mode: true,
            adaptive_mode: true,
            independent_blur_opacity: true,
            accent_customization: true,
            high_contrast: true,
            reduced_motion: true,
            reduced_transparency: true,
            satin_material: true,
            smoked_material: true,
        },
    };
}

impl ThemeDefinition for HlgTheme {
    fn metadata(&self) -> ThemeMetadata {
        Self::METADATA
    }

    fn colors(&self, ctx: ThemeContext) -> SemanticColors {
        SemanticColors::resolve(ctx.mode, ctx.accent, ctx.high_contrast)
    }

    fn materials(&self, ctx: ThemeContext) -> MaterialSystemTokens {
        let dark = ctx.mode == ThemeMode::Dark;
        let default_tint = ctx.glass_tint.unwrap_or(HLG_DEFAULT_OPTICAL_TINT);
        let smoked_tint = if dark {
            NeutralPalette::OBSIDIAN_900
        } else {
            NeutralPalette::SLATE_800
        };
        let solid_tint = if dark {
            NeutralPalette::SLATE_850
        } else {
            NeutralPalette::CLOUD_100
        };

        MaterialSystemTokens {
            clear: MaterialFamilyProfile {
                tint: default_tint,
                default_blur_pct: 18,
                default_opacity_pct: 10,
                permanent_edge_alpha: if dark { 0.48 } else { 0.54 },
                reflection_strength: if dark { 0.14 } else { 0.22 },
                refraction_strength: 0.28,
                shadow_alpha: 0.0,
            },
            frosted: MaterialFamilyProfile {
                tint: default_tint,
                default_blur_pct: HLG_DEFAULT_BLUR_PCT,
                default_opacity_pct: HLG_DEFAULT_OPACITY_PCT,
                permanent_edge_alpha: if dark { 0.66 } else { 0.70 },
                reflection_strength: if dark { 0.16 } else { 0.24 },
                refraction_strength: if dark { 0.42 } else { 0.38 },
                shadow_alpha: if dark { 0.26 } else { 0.18 },
            },
            smoked: MaterialFamilyProfile {
                tint: smoked_tint,
                default_blur_pct: 36,
                default_opacity_pct: if dark { 42 } else { 32 },
                permanent_edge_alpha: if dark { 0.72 } else { 0.62 },
                reflection_strength: 0.14,
                refraction_strength: 0.34,
                shadow_alpha: if dark { 0.34 } else { 0.22 },
            },
            satin: MaterialFamilyProfile {
                tint: default_tint,
                default_blur_pct: 24,
                default_opacity_pct: if dark { 28 } else { 34 },
                permanent_edge_alpha: if dark { 0.64 } else { 0.68 },
                reflection_strength: if dark { 0.18 } else { 0.26 },
                refraction_strength: 0.32,
                shadow_alpha: if dark { 0.22 } else { 0.16 },
            },
            solid: MaterialFamilyProfile {
                tint: solid_tint,
                default_blur_pct: 0,
                default_opacity_pct: 98,
                permanent_edge_alpha: if ctx.high_contrast { 0.88 } else { 0.42 },
                reflection_strength: if dark { 0.08 } else { 0.14 },
                refraction_strength: 0.0,
                shadow_alpha: if dark { 0.42 } else { 0.22 },
            },
            default_blur_pct: HLG_DEFAULT_BLUR_PCT,
            default_opacity_pct: HLG_DEFAULT_OPACITY_PCT,
            default_tint,
            edge_tint_intensity: HLG_EDGE_TINT_INTENSITY,
        }
    }

    fn typography(&self, ctx: ThemeContext) -> TypographySystemTokens {
        TypographySystemTokens {
            sans_family: "Inter",
            sans_fallbacks: SANS_FALLBACKS,
            mono_family: "JetBrains Mono",
            mono_fallbacks: MONO_FALLBACKS,
            display_family: "Inter",
            display_fallbacks: DISPLAY_FALLBACKS,
            letter_spacing_display_em: -0.025,
            letter_spacing_heading_em: -0.015,
            letter_spacing_body_em: 0.0,
            letter_spacing_label_em: 0.005,
            scale: TypeScale::scaled(ctx.text_base_px),
        }
    }

    fn spacing(&self, _ctx: ThemeContext) -> SpacingScale {
        SpacingScale::DEFAULT
    }

    fn radii(&self, _ctx: ThemeContext) -> RadiusScale {
        RadiusScale::DEFAULT
    }

    fn borders(&self, _ctx: ThemeContext) -> BorderWidthScale {
        BorderWidthScale::DEFAULT
    }

    fn icons(&self, _ctx: ThemeContext) -> IconThemeTokens {
        IconThemeTokens {
            sizes: IconSizeScale::DEFAULT,
            optical_stroke_px: 1.75,
            inactive_alpha_pct: 78,
            disabled_alpha_pct: 42,
            active_accent_boost: 1.08,
        }
    }

    fn controls(&self, _ctx: ThemeContext) -> ControlHeightScale {
        ControlHeightScale::DEFAULT
    }

    fn recipes(&self, _ctx: ThemeContext, density: DensityMetrics) -> ComponentRecipes {
        ComponentRecipes::for_density(density)
    }

    fn window_chrome(&self, ctx: ThemeContext) -> WindowChromeThemeTokens {
        let dark = ctx.mode == ThemeMode::Dark;
        WindowChromeThemeTokens {
            active_border_alpha: if dark { 78 } else { 96 },
            inactive_border_alpha: if dark { 38 } else { 44 },
            active_shadow: ElevationToken::HIGH,
            inactive_shadow: ElevationToken::LOW,
            titlebar_radius_px: RadiusScale::DEFAULT.window,
            controls_spacing_px: SpacingScale::DEFAULT.sm,
            inactive_dim_alpha: if dark { 42 } else { 24 },
        }
    }

    fn effects(&self, _ctx: ThemeContext) -> EffectsThemeTokens {
        EffectsThemeTokens {
            motion_window_open: MotionSpec::WINDOW_OPEN,
            motion_window_close: MotionSpec::WINDOW_CLOSE,
            motion_panel_show: MotionSpec::PANEL_SHOW,
            motion_toggle: MotionSpec::TOGGLE,
            motion_hover: MotionSpec::HOVER,
            motion_toast_in: MotionSpec::TOAST_IN,
            spring_buoyant: SpringSpec::BUOYANT,
            spring_snappy: SpringSpec::SNAPPY,
            spring_gentle: SpringSpec::GENTLE,
            focus_ring_width_px: BorderWidthScale::DEFAULT.focus_ring,
            focus_ring_offset_px: 2.0,
            hover_interaction_pct: 36,
            pressed_interaction_pct: 68,
            selected_interaction_pct: 46,
            disabled_alpha_pct: 45,
            loading_spinner_alpha_pct: 80,
            reduced_transparency_floor: 0.88,
            reduced_motion_cap_ms: 40,
        }
    }

    fn lighting(&self, _ctx: ThemeContext) -> HlgLighting {
        HlgLighting::default()
    }

    fn resolve_material_style(
        &self,
        role: MaterialRole,
        ctx: ThemeContext,
        policy: MaterialPolicy,
        interaction_pct: u8,
    ) -> MaterialStyle {
        let mut cfg = MaterialConfig::new(role.graphics_class(), ctx.glass_opacity_pct)
            .with_blur_pct(ctx.glass_blur_pct)
            .with_interaction_pct(interaction_pct);
        if let Some(tint) = ctx.glass_tint {
            if tint != HLG_DEFAULT_OPTICAL_TINT {
                cfg = cfg.with_tint(tint);
            }
        }
        MaterialStyle::resolve_config(cfg, ctx.mode, policy)
    }
}
