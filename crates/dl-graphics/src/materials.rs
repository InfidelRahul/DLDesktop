// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable Horizon Glass material classes and animated transitions.

use dl_core::{ColorRgba, MaterialPolicy, MaterialQuality, ThemeMode};

/// Standard DLDesktop material classes (clean-room Horizon Glass palette).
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
    /// Adaptive floating Dock capsule material.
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
    pub tint: ColorRgba,
    pub tint_alpha: f32,
    pub saturation_boost: f32,
    pub specular_top_highlight: f32,
    pub border_alpha: f32,
    pub shadow_spread_px: f32,
    pub shadow_offset_y_px: f32,
    pub shadow_alpha: f32,
    pub refraction_mix: f32,
}

/// Centralized fallback reason reported by Horizon Glass resolution so renderers,
/// diagnostics, and accessibility tools inspect one authoritative decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FallbackMode {
    None,
    TranslucentNoBlur,
    SolidHighContrast,
    SolidSoftware,
}

/// Reusable material configuration specifying class, opacity, and optional blur override.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialConfig {
    pub class: MaterialClass,
    pub opacity_pct: u8,
    pub allow_blur: bool,
}

impl MaterialConfig {
    pub const fn new(class: MaterialClass, opacity_pct: u8) -> Self {
        Self {
            class,
            opacity_pct,
            allow_blur: true,
        }
    }

    pub const fn without_blur(mut self) -> Self {
        self.allow_blur = false;
        self
    }
}

/// Fully resolved Horizon Glass style pairing shader parameters with fallback state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialStyle {
    pub class: MaterialClass,
    pub params: MaterialParams,
    pub fallback: FallbackMode,
    pub high_contrast: bool,
    pub reduced_motion: bool,
}

impl MaterialStyle {
    /// Centralized accessibility- and capability-aware Horizon Glass resolver.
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
        } else if !config.allow_blur || policy.quality == MaterialQuality::TranslucentFlat {
            eff_policy.quality = MaterialQuality::TranslucentFlat;
            FallbackMode::TranslucentNoBlur
        } else {
            FallbackMode::None
        };
        let params = config.class.resolve(mode, config.opacity_pct, eff_policy);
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
    /// Resolves physical shader parameters for `mode`, user `opacity_pct` (`10..=100`),
    /// and runtime `MaterialPolicy` without ever producing illegible contrast.
    pub fn resolve(
        self,
        mode: ThemeMode,
        opacity_pct: u8,
        policy: MaterialPolicy,
    ) -> MaterialParams {
        let dark = mode == ThemeMode::Dark;
        let t = (opacity_pct.clamp(10, 100) as f32) / 100.0;
        if policy.quality == MaterialQuality::Solid || self == Self::SolidFallback {
            let tint = if dark {
                ColorRgba::rgb(26, 29, 38)
            } else {
                ColorRgba::rgb(245, 247, 252)
            };
            return MaterialParams {
                blur_radius_px: 0.0,
                tint,
                tint_alpha: 0.98,
                saturation_boost: 1.0,
                specular_top_highlight: if dark { 0.08 } else { 0.24 },
                border_alpha: if policy.high_contrast { 0.42 } else { 0.16 },
                shadow_spread_px: 14.0,
                shadow_offset_y_px: 6.0,
                shadow_alpha: if dark { 0.42 } else { 0.24 },
                refraction_mix: 0.0,
            };
        }

        let blur_ok = policy.quality == MaterialQuality::GlassBlur;
        let (rgb, lo, hi, blur_max, sat, spread, oy, sa, refr) = match (self, dark) {
            (Self::Base, true) => ((19, 21, 29), 0.90, 0.98, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0),
            (Self::Base, false) => ((238, 240, 247), 0.92, 0.99, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0),
            (Self::Clear, true) => ((13, 16, 26), 0.06, 0.42, 24.0, 1.38, 0.0, 0.0, 0.0, 0.55),
            (Self::Clear, false) => ((250, 252, 255), 0.08, 0.48, 24.0, 1.34, 0.0, 0.0, 0.0, 0.50),
            (Self::Translucent, true) => {
                ((20, 23, 34), 0.16, 0.62, 22.0, 1.40, 10.0, 4.0, 0.24, 0.58)
            }
            (Self::Translucent, false) => (
                (248, 250, 254),
                0.22,
                0.68,
                22.0,
                1.36,
                8.0,
                4.0,
                0.16,
                0.52,
            ),
            (Self::Frosted, true) => ((16, 20, 34), 0.14, 0.54, 30.0, 1.56, 20.0, 8.0, 0.36, 0.80),
            (Self::Frosted, false) => (
                (248, 250, 255),
                0.18,
                0.58,
                30.0,
                1.50,
                18.0,
                8.0,
                0.22,
                0.72,
            ),
            (Self::Elevated, true) => ((22, 26, 38), 0.24, 0.72, 26.0, 1.48, 18.0, 6.0, 0.34, 0.65),
            (Self::Elevated, false) => (
                (249, 251, 255),
                0.30,
                0.76,
                26.0,
                1.42,
                16.0,
                6.0,
                0.20,
                0.58,
            ),
            (Self::Floating, true) => {
                ((18, 21, 30), 0.20, 0.82, 28.0, 1.52, 26.0, 10.0, 0.42, 0.75)
            }
            (Self::Floating, false) => (
                (246, 248, 253),
                0.26,
                0.86,
                28.0,
                1.46,
                22.0,
                8.0,
                0.24,
                0.65,
            ),
            (Self::Dock, true) => ((26, 29, 42), 0.34, 0.68, 32.0, 1.58, 26.0, 10.0, 0.44, 0.84),
            (Self::Dock, false) => (
                (244, 246, 252),
                0.38,
                0.72,
                32.0,
                1.50,
                22.0,
                8.0,
                0.24,
                0.76,
            ),
            (Self::Sidebar, true) => ((19, 22, 32), 0.62, 0.88, 24.0, 1.38, 12.0, 0.0, 0.20, 0.50),
            (Self::Sidebar, false) => (
                (239, 242, 249),
                0.68,
                0.90,
                24.0,
                1.34,
                10.0,
                0.0,
                0.12,
                0.44,
            ),
            (Self::Popover, true) => ((22, 25, 36), 0.46, 0.86, 28.0, 1.52, 24.0, 8.0, 0.42, 0.72),
            (Self::Popover, false) => (
                (250, 251, 255),
                0.56,
                0.90,
                28.0,
                1.44,
                20.0,
                8.0,
                0.24,
                0.64,
            ),
            (Self::Notification, true) => {
                ((20, 24, 36), 0.54, 0.90, 28.0, 1.48, 22.0, 8.0, 0.40, 0.68)
            }
            (Self::Notification, false) => (
                (250, 252, 255),
                0.62,
                0.92,
                28.0,
                1.40,
                18.0,
                6.0,
                0.22,
                0.60,
            ),
            (Self::Modal, true) => ((14, 16, 25), 0.46, 0.88, 36.0, 1.60, 34.0, 12.0, 0.52, 0.90),
            (Self::Modal, false) => (
                (248, 249, 254),
                0.52,
                0.90,
                36.0,
                1.52,
                28.0,
                10.0,
                0.28,
                0.82,
            ),
            (Self::SolidFallback, _) => unreachable!(),
        };
        let min_floor = if policy.high_contrast { 0.82 } else { 0.0 };
        MaterialParams {
            blur_radius_px: if blur_ok {
                blur_max * (0.25 + 0.75 * t)
            } else {
                0.0
            },
            tint: ColorRgba::rgb(rgb.0, rgb.1, rgb.2),
            tint_alpha: (lo + (hi - lo) * t).max(min_floor).clamp(0.04, 0.96),
            saturation_boost: if blur_ok { sat } else { 1.08 },
            specular_top_highlight: if dark { 0.11 } else { 0.36 },
            border_alpha: if policy.high_contrast {
                0.42
            } else if dark {
                0.14
            } else {
                0.18
            },
            shadow_spread_px: spread,
            shadow_offset_y_px: oy,
            shadow_alpha: sa,
            refraction_mix: if blur_ok { refr * (0.3 + 0.7 * t) } else { 0.0 },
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
        // Smooth cubic ease-out curve.
        let inv = 1.0 - raw_t;
        let t = 1.0 - inv * inv * inv;
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        MaterialParams {
            blur_radius_px: lerp(self.from.blur_radius_px, self.to.blur_radius_px),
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
        }
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed_ms >= self.duration_ms
    }
}
