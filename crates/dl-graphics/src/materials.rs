// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable Horizon Luminous Glass (HLG) material classes, independent
//! blur/opacity/tint resolution, separated lighting layers, and transitions.

use dl_core::{ColorRgba, MaterialPolicy, MaterialQuality, ThemeMode};

/// Default background blur percentage (`0..=100`, HLG specification: `30%`).
pub const HLG_DEFAULT_BLUR_PCT: u8 = 30;
/// Default optical tint opacity percentage (`0..=100`, light frosted crystal glass).
pub const HLG_DEFAULT_OPACITY_PCT: u8 = 20;
/// Edge & tint colour intensity ratio (`~9.57%` of original proposed chroma).
pub const HLG_EDGE_TINT_INTENSITY: f32 = 0.0957;
/// Default nearly-colourless optical ice-blue tint (whisper-cool lens glass).
pub const HLG_DEFAULT_OPTICAL_TINT: ColorRgba = ColorRgba::rgb(232, 241, 250);

/// Three-layer separated lighting architecture for HLG Crystal Edges:
/// 1. `permanent_edge_alpha` — always visible, even at `0%` blur and `0%` opacity.
/// 2. `environmental_reflection` — ambient surface sheen; never reduces permanent edges.
/// 3. `interaction_highlight` — context-sensitive hover/press/focus illumination.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HlgLighting {
    pub permanent_edge_alpha: f32,
    pub environmental_reflection: f32,
    pub interaction_highlight: f32,
    pub corner_refraction: f32,
    pub luminous_shadow_alpha: f32,
    pub edge_tint_intensity: f32,
}

impl Default for HlgLighting {
    fn default() -> Self {
        Self {
            permanent_edge_alpha: 0.62,
            environmental_reflection: 0.16,
            interaction_highlight: 0.0,
            corner_refraction: 0.34,
            luminous_shadow_alpha: 0.22,
            edge_tint_intensity: HLG_EDGE_TINT_INTENSITY,
        }
    }
}

impl HlgLighting {
    /// Returns a copy boosted for pointer hover, active press, or keyboard focus
    /// while leaving permanent edge illumination intact.
    pub const fn with_interaction(mut self, boost: f32) -> Self {
        self.interaction_highlight = boost;
        self
    }

    /// Combines neutral white with an ultra-subtle ice-blue edge tint (~`9.57%` intensity).
    pub fn crystal_edge_color(&self, base_tint: ColorRgba) -> ColorRgba {
        let k = self.edge_tint_intensity.clamp(0.0, 0.25);
        let r = (255.0 * (1.0 - k) + base_tint.r as f32 * k)
            .round()
            .clamp(0.0, 255.0) as u8;
        let g = (255.0 * (1.0 - k) + base_tint.g as f32 * k)
            .round()
            .clamp(0.0, 255.0) as u8;
        let b = (255.0 * (1.0 - k) + base_tint.b as f32 * k)
            .round()
            .clamp(0.0, 255.0) as u8;
        let a = (self.permanent_edge_alpha.clamp(0.18, 1.0) * 255.0).round() as u8;
        ColorRgba::rgba(r, g, b, a)
    }
}

/// Standard DLDesktop material classes (clean-room Horizon Luminous Glass palette).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialClass {
    /// Base opaque/near-opaque workspace surface.
    Base,
    /// Highest transparency for slim global bar and minimal overlays.
    Clear,
    /// Balanced frosted backdrop blur for secondary panels and sheets.
    Frosted,
    /// General translucent content surface without heavy elevation.
    Translucent,
    /// Slightly denser translucent surface for raised cards and inspector panes.
    Elevated,
    /// Floating application window chrome and active surfaces.
    Floating,
    /// Deep-scrim focused sheet for launcher, dialogs, and power menus.
    Modal,
    /// Adaptive floating Dock capsule material (identical across Bottom/Left/Right).
    Dock,
    /// Side navigation rail and sidebar backing material.
    Sidebar,
    /// Lightweight contextual popover and menu material.
    Popover,
    /// High-legibility notification banner and center card material.
    Notification,
    /// Opaque accessible fallback when blur is disabled or unavailable.
    SolidFallback,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialParams {
    pub blur_radius_px: f32,
    pub blur_pct: u8,
    pub opacity_pct: u8,
    pub tint: ColorRgba,
    pub tint_alpha: f32,
    pub saturation_boost: f32,
    pub specular_top_highlight: f32,
    pub border_alpha: f32,
    pub shadow_spread_px: f32,
    pub shadow_offset_y_px: f32,
    pub shadow_alpha: f32,
    pub refraction_mix: f32,
    pub lighting: HlgLighting,
}

/// Centralized fallback reason reported by Horizon Luminous Glass resolution so
/// renderers, diagnostics, and accessibility tools inspect one authoritative decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FallbackMode {
    None,
    TranslucentNoBlur,
    SolidHighContrast,
    SolidSoftware,
}

/// Reusable HLG material configuration with **independent** blur (`0..=100%`),
/// opacity (`0..=100%`), colour tint, and interaction highlight intensity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialConfig {
    pub class: MaterialClass,
    pub opacity_pct: u8,
    pub blur_pct: u8,
    pub tint_override: Option<ColorRgba>,
    pub interaction_pct: u8,
    pub allow_blur: bool,
}

impl MaterialConfig {
    pub const fn new(class: MaterialClass, opacity_pct: u8) -> Self {
        Self {
            class,
            opacity_pct,
            blur_pct: HLG_DEFAULT_BLUR_PCT,
            tint_override: None,
            interaction_pct: 0,
            allow_blur: true,
        }
    }

    pub const fn with_blur_pct(mut self, blur_pct: u8) -> Self {
        self.blur_pct = if blur_pct > 100 { 100 } else { blur_pct };
        self
    }

    pub const fn with_tint(mut self, tint: ColorRgba) -> Self {
        self.tint_override = Some(tint);
        self
    }

    pub const fn with_interaction_pct(mut self, interaction_pct: u8) -> Self {
        self.interaction_pct = if interaction_pct > 100 {
            100
        } else {
            interaction_pct
        };
        self
    }

    pub const fn without_blur(mut self) -> Self {
        self.allow_blur = false;
        self
    }
}

/// Fully resolved Horizon Luminous Glass style pairing optical params with fallback state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialStyle {
    pub class: MaterialClass,
    pub params: MaterialParams,
    pub fallback: FallbackMode,
    pub high_contrast: bool,
    pub reduced_motion: bool,
}

impl MaterialStyle {
    /// Centralized accessibility- and capability-aware Horizon Luminous Glass resolver.
    pub fn resolve(
        class: MaterialClass,
        mode: ThemeMode,
        opacity_pct: u8,
        policy: MaterialPolicy,
    ) -> Self {
        Self::resolve_config(MaterialConfig::new(class, opacity_pct), mode, policy)
    }

    pub fn resolve_config(config: MaterialConfig, mode: ThemeMode, policy: MaterialPolicy) -> Self {
        let mut eff_policy = policy;
        let fallback = if policy.high_contrast {
            eff_policy.quality = MaterialQuality::Solid;
            FallbackMode::SolidHighContrast
        } else if policy.quality == MaterialQuality::Solid
            || config.class == MaterialClass::SolidFallback
        {
            eff_policy.quality = MaterialQuality::Solid;
            FallbackMode::SolidSoftware
        } else if !config.allow_blur
            || config.blur_pct == 0
            || policy.quality == MaterialQuality::TranslucentFlat
        {
            eff_policy.quality = MaterialQuality::TranslucentFlat;
            FallbackMode::TranslucentNoBlur
        } else {
            FallbackMode::None
        };
        let params = config.class.resolve_config(config, mode, eff_policy);
        Self {
            class: config.class,
            params,
            fallback,
            high_contrast: policy.high_contrast,
            reduced_motion: policy.reduced_motion,
        }
    }
}

impl MaterialClass {
    /// Resolves physical optical parameters with default `30%` independent blur.
    pub fn resolve(
        self,
        mode: ThemeMode,
        opacity_pct: u8,
        policy: MaterialPolicy,
    ) -> MaterialParams {
        self.resolve_config(MaterialConfig::new(self, opacity_pct), mode, policy)
    }

    /// Resolves physical optical parameters where `blur_pct` (`0..=100`) and
    /// `opacity_pct` (`0..=100`) remain strictly independent.
    pub fn resolve_config(
        self,
        config: MaterialConfig,
        mode: ThemeMode,
        policy: MaterialPolicy,
    ) -> MaterialParams {
        let dark = mode == ThemeMode::Dark;
        let op_pct = config.opacity_pct.min(100);
        let bl_pct = config.blur_pct.min(100);
        let opacity_t = op_pct as f32 / 100.0;
        let blur_t = bl_pct as f32 / 100.0;
        let interaction = config.interaction_pct.min(100) as f32 / 100.0;

        if policy.quality == MaterialQuality::Solid || self == Self::SolidFallback {
            let tint = config.tint_override.unwrap_or_else(|| {
                if dark {
                    ColorRgba::rgb(26, 30, 42)
                } else {
                    ColorRgba::rgb(245, 248, 252)
                }
            });
            let perm = if policy.high_contrast { 0.88 } else { 0.42 };
            return MaterialParams {
                blur_radius_px: 0.0,
                blur_pct: 0,
                opacity_pct: 100,
                tint,
                tint_alpha: 0.98,
                saturation_boost: 1.0,
                specular_top_highlight: if dark { 0.14 } else { 0.34 },
                border_alpha: if policy.high_contrast { 0.65 } else { 0.28 },
                shadow_spread_px: 14.0,
                shadow_offset_y_px: 6.0,
                shadow_alpha: if dark { 0.42 } else { 0.22 },
                refraction_mix: 0.0,
                lighting: HlgLighting {
                    permanent_edge_alpha: perm,
                    environmental_reflection: if dark { 0.08 } else { 0.14 },
                    interaction_highlight: interaction * 0.25,
                    corner_refraction: if policy.high_contrast { 0.0 } else { 0.12 },
                    luminous_shadow_alpha: 0.14,
                    edge_tint_intensity: HLG_EDGE_TINT_INTENSITY,
                },
            };
        }

        let blur_ok = config.allow_blur && policy.quality == MaterialQuality::GlassBlur;
        let (default_rgb, class_weight, blur_max, sat, spread, oy, sa, refr, perm_edge) =
            match (self, dark) {
                (Self::Base, true) => ((18, 22, 34), 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.18),
                (Self::Base, false) => ((238, 243, 250), 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.24),
                (Self::Clear, true) => {
                    ((228, 240, 252), 0.72, 22.0, 1.18, 0.0, 0.0, 0.0, 0.30, 0.48)
                }
                (Self::Clear, false) => {
                    ((242, 247, 253), 0.78, 22.0, 1.14, 0.0, 0.0, 0.0, 0.28, 0.54)
                }
                (Self::Translucent, true) => (
                    (226, 238, 252),
                    0.85,
                    24.0,
                    1.20,
                    12.0,
                    4.0,
                    0.18,
                    0.34,
                    0.56,
                ),
                (Self::Translucent, false) => (
                    (238, 245, 252),
                    0.88,
                    24.0,
                    1.16,
                    10.0,
                    4.0,
                    0.14,
                    0.30,
                    0.62,
                ),
                (Self::Frosted, true) => (
                    (222, 236, 252),
                    0.96,
                    28.0,
                    1.26,
                    20.0,
                    8.0,
                    0.26,
                    0.42,
                    0.66,
                ),
                (Self::Frosted, false) => (
                    (236, 244, 253),
                    0.98,
                    28.0,
                    1.20,
                    18.0,
                    8.0,
                    0.18,
                    0.38,
                    0.70,
                ),
                (Self::Elevated, true) => (
                    (226, 238, 252),
                    1.0,
                    26.0,
                    1.22,
                    18.0,
                    6.0,
                    0.24,
                    0.36,
                    0.64,
                ),
                (Self::Elevated, false) => (
                    (238, 245, 253),
                    1.0,
                    26.0,
                    1.18,
                    16.0,
                    6.0,
                    0.18,
                    0.32,
                    0.68,
                ),
                (Self::Floating, true) => (
                    (224, 238, 253),
                    1.0,
                    30.0,
                    1.24,
                    26.0,
                    10.0,
                    0.30,
                    0.44,
                    0.70,
                ),
                (Self::Floating, false) => (
                    (238, 245, 253),
                    1.0,
                    30.0,
                    1.20,
                    22.0,
                    8.0,
                    0.20,
                    0.40,
                    0.74,
                ),
                (Self::Dock, true) => (
                    (228, 240, 253),
                    1.0,
                    30.0,
                    1.28,
                    26.0,
                    10.0,
                    0.32,
                    0.46,
                    0.76,
                ),
                (Self::Dock, false) => (
                    (240, 246, 254),
                    1.0,
                    30.0,
                    1.22,
                    22.0,
                    8.0,
                    0.22,
                    0.42,
                    0.80,
                ),
                (Self::Sidebar, true) => (
                    (216, 230, 248),
                    1.0,
                    24.0,
                    1.18,
                    10.0,
                    0.0,
                    0.14,
                    0.26,
                    0.50,
                ),
                (Self::Sidebar, false) => {
                    ((232, 241, 251), 1.0, 24.0, 1.14, 8.0, 0.0, 0.10, 0.22, 0.56)
                }
                (Self::Popover, true) => (
                    (226, 238, 252),
                    1.0,
                    28.0,
                    1.24,
                    24.0,
                    8.0,
                    0.30,
                    0.42,
                    0.72,
                ),
                (Self::Popover, false) => (
                    (240, 246, 254),
                    1.0,
                    28.0,
                    1.20,
                    20.0,
                    8.0,
                    0.20,
                    0.38,
                    0.76,
                ),
                (Self::Notification, true) => (
                    (228, 240, 253),
                    1.0,
                    28.0,
                    1.24,
                    22.0,
                    8.0,
                    0.28,
                    0.40,
                    0.74,
                ),
                (Self::Notification, false) => (
                    (242, 248, 254),
                    1.0,
                    28.0,
                    1.18,
                    18.0,
                    6.0,
                    0.18,
                    0.36,
                    0.78,
                ),
                (Self::Modal, true) => (
                    (218, 232, 250),
                    1.0,
                    34.0,
                    1.28,
                    34.0,
                    12.0,
                    0.38,
                    0.48,
                    0.76,
                ),
                (Self::Modal, false) => (
                    (236, 243, 252),
                    1.0,
                    34.0,
                    1.22,
                    28.0,
                    10.0,
                    0.24,
                    0.44,
                    0.80,
                ),
                (Self::SolidFallback, _) => unreachable!(),
            };

        // Keep default optical tint nearly colourless (~9.57% ice-blue chroma shift).
        let raw_tint = config.tint_override.unwrap_or(ColorRgba::rgb(
            default_rgb.0,
            default_rgb.1,
            default_rgb.2,
        ));
        let k = if config.tint_override.is_some() {
            1.0
        } else {
            // Subtle optical crystal tint: whisper of ice-blue without plastic cast.
            HLG_EDGE_TINT_INTENSITY * 2.8
        };
        let neutral = if dark { 228.0 } else { 246.0 };
        let tint = if config.tint_override.is_some() {
            raw_tint
        } else {
            ColorRgba::rgb(
                (neutral * (1.0 - k) + raw_tint.r as f32 * k)
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (neutral * (1.0 - k) + raw_tint.g as f32 * k)
                    .round()
                    .clamp(0.0, 255.0) as u8,
                ((neutral + 8.0).min(255.0) * (1.0 - k) + raw_tint.b as f32 * k)
                    .round()
                    .clamp(0.0, 255.0) as u8,
            )
        };

        // STRICT INDEPENDENCE:
        // - blur_radius_px depends ONLY on blur_pct (never opacity_pct).
        // - tint_alpha depends ONLY on opacity_pct (0% opacity -> 0.0 transparent glass).
        let blur_radius_px = if blur_ok && bl_pct > 0 {
            blur_max * blur_t
        } else {
            0.0
        };
        let tint_alpha = if op_pct == 0 {
            0.0
        } else {
            (opacity_t * class_weight).clamp(0.0, 1.0)
        };

        let lighting = HlgLighting {
            // Permanent edge illumination ALWAYS survives even at 0% blur & 0% opacity.
            permanent_edge_alpha: perm_edge,
            environmental_reflection: if dark { 0.14 } else { 0.22 },
            interaction_highlight: interaction * 0.32,
            corner_refraction: if blur_ok { refr } else { refr * 0.65 },
            luminous_shadow_alpha: (sa * 0.85_f32).clamp(0.0, 0.45),
            edge_tint_intensity: HLG_EDGE_TINT_INTENSITY,
        };

        MaterialParams {
            blur_radius_px,
            blur_pct: if blur_ok { bl_pct } else { 0 },
            opacity_pct: op_pct,
            tint,
            tint_alpha,
            saturation_boost: if blur_ok && bl_pct > 0 {
                1.0 + (sat - 1.0) * blur_t
            } else {
                1.04
            },
            specular_top_highlight: (lighting.permanent_edge_alpha * 0.72).clamp(0.28, 0.78),
            border_alpha: lighting.permanent_edge_alpha,
            shadow_spread_px: spread,
            shadow_offset_y_px: oy,
            shadow_alpha: sa,
            refraction_mix: if blur_ok {
                refr * (0.45 + 0.55 * blur_t)
            } else {
                0.0
            },
            lighting,
        }
    }
}

/// Interpolates smoothly between two `MaterialParams` snapshots for state transitions.
#[derive(Clone, Copy, Debug)]
pub struct MaterialTransition {
    from: MaterialParams,
    to: MaterialParams,
    elapsed_ms: u32,
    duration_ms: u32,
}

impl MaterialTransition {
    pub fn new(from: MaterialParams, to: MaterialParams, duration_ms: u32) -> Self {
        Self {
            from,
            to,
            elapsed_ms: 0,
            duration_ms,
        }
    }

    pub fn advance(&mut self, delta_ms: u32) -> MaterialParams {
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);
        let raw_t = if self.duration_ms == 0 {
            1.0
        } else {
            (self.elapsed_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        };
        let inv = 1.0 - raw_t;
        let t = 1.0 - inv * inv * inv;
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        MaterialParams {
            blur_radius_px: lerp(self.from.blur_radius_px, self.to.blur_radius_px),
            blur_pct: lerp(self.from.blur_pct as f32, self.to.blur_pct as f32).round() as u8,
            opacity_pct: lerp(self.from.opacity_pct as f32, self.to.opacity_pct as f32).round()
                as u8,
            tint: ColorRgba::rgba(
                lerp(self.from.tint.r as f32, self.to.tint.r as f32).round() as u8,
                lerp(self.from.tint.g as f32, self.to.tint.g as f32).round() as u8,
                lerp(self.from.tint.b as f32, self.to.tint.b as f32).round() as u8,
                255,
            ),
            tint_alpha: lerp(self.from.tint_alpha, self.to.tint_alpha),
            saturation_boost: lerp(self.from.saturation_boost, self.to.saturation_boost),
            specular_top_highlight: lerp(
                self.from.specular_top_highlight,
                self.to.specular_top_highlight,
            ),
            border_alpha: lerp(self.from.border_alpha, self.to.border_alpha),
            shadow_spread_px: lerp(self.from.shadow_spread_px, self.to.shadow_spread_px),
            shadow_offset_y_px: lerp(self.from.shadow_offset_y_px, self.to.shadow_offset_y_px),
            shadow_alpha: lerp(self.from.shadow_alpha, self.to.shadow_alpha),
            refraction_mix: lerp(self.from.refraction_mix, self.to.refraction_mix),
            lighting: HlgLighting {
                permanent_edge_alpha: lerp(
                    self.from.lighting.permanent_edge_alpha,
                    self.to.lighting.permanent_edge_alpha,
                ),
                environmental_reflection: lerp(
                    self.from.lighting.environmental_reflection,
                    self.to.lighting.environmental_reflection,
                ),
                interaction_highlight: lerp(
                    self.from.lighting.interaction_highlight,
                    self.to.lighting.interaction_highlight,
                ),
                corner_refraction: lerp(
                    self.from.lighting.corner_refraction,
                    self.to.lighting.corner_refraction,
                ),
                luminous_shadow_alpha: lerp(
                    self.from.lighting.luminous_shadow_alpha,
                    self.to.lighting.luminous_shadow_alpha,
                ),
                edge_tint_intensity: lerp(
                    self.from.lighting.edge_tint_intensity,
                    self.to.lighting.edge_tint_intensity,
                ),
            },
        }
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed_ms >= self.duration_ms
    }
}

#[cfg(test)]
mod hlg_tests {
    use super::*;
    use dl_core::PlatformCapabilities;

    #[test]
    fn hlg_blur_opacity_and_edge_lighting_are_strictly_independent() {
        let mut caps = PlatformCapabilities::minimal();
        caps.graphics.hardware_acceleration = true;
        caps.graphics.blur_supported = true;
        let policy = MaterialPolicy::resolve(caps, false, false);

        // 0% blur / 0% opacity: crystal clear transparent glass with permanent crystal edge.
        let clear = MaterialStyle::resolve_config(
            MaterialConfig::new(MaterialClass::Floating, 0).with_blur_pct(0),
            ThemeMode::Light,
            policy,
        );
        assert_eq!(clear.params.blur_radius_px, 0.0);
        assert_eq!(clear.params.tint_alpha, 0.0);
        assert!(clear.params.lighting.permanent_edge_alpha >= 0.5);

        // 30% blur / 0% opacity: transparent but diffused background.
        let diffused = MaterialStyle::resolve_config(
            MaterialConfig::new(MaterialClass::Floating, 0).with_blur_pct(30),
            ThemeMode::Light,
            policy,
        );
        assert!(diffused.params.blur_radius_px > 0.0);
        assert_eq!(diffused.params.tint_alpha, 0.0);
        assert_eq!(
            diffused.params.lighting.permanent_edge_alpha,
            clear.params.lighting.permanent_edge_alpha
        );

        // Changing opacity never alters blur radius; changing blur never alters tint_alpha.
        let op80 = MaterialStyle::resolve_config(
            MaterialConfig::new(MaterialClass::Floating, 80).with_blur_pct(30),
            ThemeMode::Light,
            policy,
        );
        assert_eq!(op80.params.blur_radius_px, diffused.params.blur_radius_px);
        assert!((op80.params.tint_alpha - 0.80).abs() < 0.001);

        let full = MaterialStyle::resolve_config(
            MaterialConfig::new(MaterialClass::Floating, 100).with_blur_pct(100),
            ThemeMode::Light,
            policy,
        );
        assert!(full.params.blur_radius_px > op80.params.blur_radius_px);
        assert!((full.params.tint_alpha - 1.0).abs() < 0.001);

        // Interaction illumination boosts only interaction layer; permanent edge unchanged.
        let hover = MaterialStyle::resolve_config(
            MaterialConfig::new(MaterialClass::Dock, 20)
                .with_blur_pct(30)
                .with_interaction_pct(100),
            ThemeMode::Dark,
            policy,
        );
        assert!(hover.params.lighting.interaction_highlight > 0.2);
        assert!(hover.params.lighting.permanent_edge_alpha >= 0.7);
        assert!((hover.params.lighting.edge_tint_intensity - HLG_EDGE_TINT_INTENSITY).abs() < 1e-4);
    }
}
