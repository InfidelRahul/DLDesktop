// SPDX-License-Identifier: MIT OR Apache-2.0
//! Versioned theme contract separating **what a theme must provide** from any
//! concrete visual implementation.
//!
//! Only **Horizon Luminous Glass (HLG)** implements this contract in the
//! built-in distribution (`themes::HlgTheme`). Future compatible themes can
//! implement [`ThemeDefinition`] without rewriting `dl-kit`, `dl-shell`, the
//! compositor, or first-party applications.

use core::fmt;

use dl_core::{AccentColor, ColorRgba, MaterialPolicy, ThemeMode};
use dl_graphics::{HlgLighting, MaterialStyle};

use crate::density::{DensityMetrics, DensityMode};
use crate::geometry::{
    BorderWidthScale, ControlHeightScale, ElevationToken, IconSizeScale, RadiusScale, SpacingScale,
};
use crate::materials::MaterialRole;
use crate::motion::{MotionSpec, SpringSpec};
use crate::recipes::ComponentRecipes;
use crate::semantic::SemanticColors;
use crate::system::{meets_wcag_aa, AppearancePreference};
use crate::typography::TypeScale;

/// Semantic version of the DLDesign theme contract (`major.minor.patch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThemeContractVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl ThemeContractVersion {
    /// Current theme contract implemented by this build of `dl-design`.
    pub const CURRENT: Self = Self::new(1, 0, 0);

    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Returns `true` when a theme targeting `self` is compatible with a runtime
    /// implementing `runtime` (matching major version, minor <= runtime minor).
    pub const fn is_compatible_with(self, runtime: Self) -> bool {
        self.major == runtime.major && self.minor <= runtime.minor
    }
}

impl fmt::Display for ThemeContractVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Stable, compact, allocation-free theme identifier (`Copy`, ASCII, `3..=64` bytes).
///
/// Allowed characters: lowercase ASCII letters, digits, `.`, `_`, and `-`.
/// Must begin and end with an ASCII alphanumeric byte and never contain `..`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThemeId {
    bytes: [u8; Self::MAX_LEN],
    len: u8,
}

impl ThemeId {
    pub const MAX_LEN: usize = 64;
    pub const MIN_LEN: usize = 3;

    /// The canonical and only built-in shipped theme ID: Horizon Luminous Glass.
    pub const HLG: Self = Self::from_static("org.dldesktop.theme.hlg");

    /// Compile-time constructor for validated built-in static theme IDs.
    pub const fn from_static(raw: &'static str) -> Self {
        let b = raw.as_bytes();
        assert!(b.len() >= Self::MIN_LEN && b.len() <= Self::MAX_LEN);
        let mut buf = [0u8; Self::MAX_LEN];
        let mut i = 0;
        while i < b.len() {
            let ch = b[i];
            let valid = ch.is_ascii_lowercase()
                || ch.is_ascii_digit()
                || ch == b'.'
                || ch == b'_'
                || ch == b'-';
            assert!(valid);
            if i > 0 && ch == b'.' && b[i - 1] == b'.' {
                panic!("ThemeId cannot contain consecutive dots");
            }
            buf[i] = ch;
            i += 1;
        }
        assert!(b[0].is_ascii_alphanumeric() && b[b.len() - 1].is_ascii_alphanumeric());
        Self {
            bytes: buf,
            len: b.len() as u8,
        }
    }

    /// Parses and validates an external or persisted theme identifier string.
    pub fn parse(raw: &str) -> Result<Self, ThemeValidationError> {
        let trimmed = raw.trim();
        let b = trimmed.as_bytes();
        if b.len() < Self::MIN_LEN || b.len() > Self::MAX_LEN {
            return Err(ThemeValidationError::InvalidId(
                "theme ID length must be 3..=64 ASCII bytes",
            ));
        }
        if !b[0].is_ascii_alphanumeric() || !b[b.len() - 1].is_ascii_alphanumeric() {
            return Err(ThemeValidationError::InvalidId(
                "theme ID must start and end with an ASCII letter or digit",
            ));
        }
        let mut buf = [0u8; Self::MAX_LEN];
        for (i, &ch) in b.iter().enumerate() {
            let valid = ch.is_ascii_lowercase()
                || ch.is_ascii_digit()
                || ch == b'.'
                || ch == b'_'
                || ch == b'-';
            if !valid {
                return Err(ThemeValidationError::InvalidId(
                    "theme ID allows only lowercase ASCII letters, digits, '.', '_', '-'",
                ));
            }
            if i > 0 && ch == b'.' && b[i - 1] == b'.' {
                return Err(ThemeValidationError::InvalidId(
                    "theme ID cannot contain '..'",
                ));
            }
            buf[i] = ch;
        }
        Ok(Self {
            bytes: buf,
            len: b.len() as u8,
        })
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        // Guaranteed valid ASCII by construction in `from_static` and `parse`.
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("org.dldesktop.theme.hlg")
    }
}

impl Default for ThemeId {
    fn default() -> Self {
        Self::HLG
    }
}

impl fmt::Debug for ThemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ThemeId").field(&self.as_str()).finish()
    }
}

impl fmt::Display for ThemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Capabilities declared by a theme implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThemeCapabilities {
    pub light_mode: bool,
    pub dark_mode: bool,
    pub adaptive_mode: bool,
    pub independent_blur_opacity: bool,
    pub accent_customization: bool,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
    pub satin_material: bool,
    pub smoked_material: bool,
}

impl ThemeCapabilities {
    pub const fn supports_appearance(self, pref: AppearancePreference) -> bool {
        match pref {
            AppearancePreference::Light => self.light_mode,
            AppearancePreference::Dark => self.dark_mode,
            AppearancePreference::System => {
                self.adaptive_mode && (self.light_mode || self.dark_mode)
            }
        }
    }
}

/// Descriptive metadata exposed by every registered theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeMetadata {
    pub id: ThemeId,
    pub name: &'static str,
    pub short_name: &'static str,
    pub description: &'static str,
    pub version: (u16, u16, u16),
    pub contract_version: ThemeContractVersion,
    pub author: &'static str,
    pub license: &'static str,
    pub capabilities: ThemeCapabilities,
}

impl ThemeMetadata {
    pub fn version_string(&self) -> String {
        format!("{}.{}.{}", self.version.0, self.version.1, self.version.2)
    }
}

/// Named material families mandated by the DLDesign theme contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialFamily {
    Clear,
    Frosted,
    Smoked,
    Satin,
    Solid,
}

impl MaterialFamily {
    pub const ALL: [Self; 5] = [
        Self::Clear,
        Self::Frosted,
        Self::Smoked,
        Self::Satin,
        Self::Solid,
    ];
}

/// Optical parameters defining a single [`MaterialFamily`] inside a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialFamilyProfile {
    pub tint: ColorRgba,
    pub default_blur_pct: u8,
    pub default_opacity_pct: u8,
    pub permanent_edge_alpha: f32,
    pub reflection_strength: f32,
    pub refraction_strength: f32,
    pub shadow_alpha: f32,
}

/// Complete material family set provided by a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialSystemTokens {
    pub clear: MaterialFamilyProfile,
    pub frosted: MaterialFamilyProfile,
    pub smoked: MaterialFamilyProfile,
    pub satin: MaterialFamilyProfile,
    pub solid: MaterialFamilyProfile,
    pub default_blur_pct: u8,
    pub default_opacity_pct: u8,
    pub default_tint: ColorRgba,
    pub edge_tint_intensity: f32,
}

impl MaterialSystemTokens {
    #[inline]
    pub const fn family(&self, family: MaterialFamily) -> MaterialFamilyProfile {
        match family {
            MaterialFamily::Clear => self.clear,
            MaterialFamily::Frosted => self.frosted,
            MaterialFamily::Smoked => self.smoked,
            MaterialFamily::Satin => self.satin,
            MaterialFamily::Solid => self.solid,
        }
    }
}

/// Font family stack, tracking/letter-spacing, and resolved type ramp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypographySystemTokens {
    pub sans_family: &'static str,
    pub sans_fallbacks: &'static [&'static str],
    pub mono_family: &'static str,
    pub mono_fallbacks: &'static [&'static str],
    pub display_family: &'static str,
    pub display_fallbacks: &'static [&'static str],
    pub letter_spacing_display_em: f32,
    pub letter_spacing_heading_em: f32,
    pub letter_spacing_body_em: f32,
    pub letter_spacing_label_em: f32,
    pub scale: TypeScale,
}

/// Theme-owned window frame, shadow, border, and active/inactive styling tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowChromeThemeTokens {
    pub active_border_alpha: u8,
    pub inactive_border_alpha: u8,
    pub active_shadow: ElevationToken,
    pub inactive_shadow: ElevationToken,
    pub titlebar_radius_px: f32,
    pub controls_spacing_px: u32,
    pub inactive_dim_alpha: u8,
}

/// Theme-owned interaction states, motion timing, easing, and accessibility tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectsThemeTokens {
    pub motion_window_open: MotionSpec,
    pub motion_window_close: MotionSpec,
    pub motion_panel_show: MotionSpec,
    pub motion_toggle: MotionSpec,
    pub motion_hover: MotionSpec,
    pub motion_toast_in: MotionSpec,
    pub spring_buoyant: SpringSpec,
    pub spring_snappy: SpringSpec,
    pub spring_gentle: SpringSpec,
    pub focus_ring_width_px: f32,
    pub focus_ring_offset_px: f32,
    pub hover_interaction_pct: u8,
    pub pressed_interaction_pct: u8,
    pub selected_interaction_pct: u8,
    pub disabled_alpha_pct: u8,
    pub loading_spinner_alpha_pct: u8,
    pub reduced_transparency_floor: f32,
    pub reduced_motion_cap_ms: u32,
}

/// Theme-owned optical icon sizing and foreground-state adaptation tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconThemeTokens {
    pub sizes: IconSizeScale,
    pub optical_stroke_px: f32,
    pub inactive_alpha_pct: u8,
    pub disabled_alpha_pct: u8,
    pub active_accent_boost: f32,
}

/// Resolved runtime parameters passed into a [`ThemeDefinition`] when resolving tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeContext {
    pub mode: ThemeMode,
    pub accent: AccentColor,
    pub high_contrast: bool,
    pub reduce_motion: bool,
    pub density: DensityMode,
    pub text_base_px: f32,
    pub blur_enabled: bool,
    pub hardware_accelerated: bool,
    pub glass_blur_pct: u8,
    pub glass_opacity_pct: u8,
    pub glass_tint: Option<ColorRgba>,
}

/// Structured validation failures returned by [`ThemeDefinition::validate`] or [`ThemeId::parse`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeValidationError {
    InvalidId(&'static str),
    EmptyMetadataField(&'static str),
    IncompatibleContract {
        required: ThemeContractVersion,
        runtime: ThemeContractVersion,
    },
    NoSupportedAppearance,
    ContrastTooLow(&'static str),
    InvalidScale(&'static str),
    InvalidMaterialRange(&'static str),
}

impl fmt::Display for ThemeValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId(msg) => write!(f, "invalid theme ID: {msg}"),
            Self::EmptyMetadataField(field) => write!(f, "empty theme metadata field: {field}"),
            Self::IncompatibleContract { required, runtime } => write!(
                f,
                "incompatible theme contract {required} (runtime supports {runtime})"
            ),
            Self::NoSupportedAppearance => {
                write!(f, "theme must support at least light or dark mode")
            }
            Self::ContrastTooLow(pair) => {
                write!(f, "theme failed WCAG contrast floor for {pair}")
            }
            Self::InvalidScale(field) => write!(f, "invalid zero/out-of-range scale: {field}"),
            Self::InvalidMaterialRange(field) => {
                write!(f, "invalid material range for {field}")
            }
        }
    }
}

impl std::error::Error for ThemeValidationError {}

/// Strongly typed contract every DLDesktop theme must implement.
///
/// Rendering paths resolve a snapshot once through `ThemeRuntime` / `ThemeResolver`
/// rather than invoking trait methods per widget draw call.
pub trait ThemeDefinition: Send + Sync {
    fn metadata(&self) -> ThemeMetadata;
    fn colors(&self, ctx: ThemeContext) -> SemanticColors;
    fn materials(&self, ctx: ThemeContext) -> MaterialSystemTokens;
    fn typography(&self, ctx: ThemeContext) -> TypographySystemTokens;
    fn spacing(&self, ctx: ThemeContext) -> SpacingScale;
    fn radii(&self, ctx: ThemeContext) -> RadiusScale;
    fn borders(&self, ctx: ThemeContext) -> BorderWidthScale;
    fn icons(&self, ctx: ThemeContext) -> IconThemeTokens;
    fn controls(&self, ctx: ThemeContext) -> ControlHeightScale;
    fn recipes(&self, ctx: ThemeContext, density: DensityMetrics) -> ComponentRecipes;
    fn window_chrome(&self, ctx: ThemeContext) -> WindowChromeThemeTokens;
    fn effects(&self, ctx: ThemeContext) -> EffectsThemeTokens;
    fn lighting(&self, ctx: ThemeContext) -> HlgLighting;
    fn resolve_material_style(
        &self,
        role: MaterialRole,
        ctx: ThemeContext,
        policy: MaterialPolicy,
        interaction_pct: u8,
    ) -> MaterialStyle;

    /// Validates metadata, contract compatibility, contrast floors, scales, and
    /// material bounds across supported appearances.
    fn validate(&self) -> Result<(), ThemeValidationError> {
        let meta = self.metadata();
        ThemeId::parse(meta.id.as_str())?;
        if meta.name.trim().is_empty() {
            return Err(ThemeValidationError::EmptyMetadataField("name"));
        }
        if meta.short_name.trim().is_empty() {
            return Err(ThemeValidationError::EmptyMetadataField("short_name"));
        }
        if meta.license.trim().is_empty() {
            return Err(ThemeValidationError::EmptyMetadataField("license"));
        }
        if !meta
            .contract_version
            .is_compatible_with(ThemeContractVersion::CURRENT)
        {
            return Err(ThemeValidationError::IncompatibleContract {
                required: meta.contract_version,
                runtime: ThemeContractVersion::CURRENT,
            });
        }
        if !meta.capabilities.light_mode && !meta.capabilities.dark_mode {
            return Err(ThemeValidationError::NoSupportedAppearance);
        }

        let modes = [
            (meta.capabilities.light_mode, ThemeMode::Light),
            (meta.capabilities.dark_mode, ThemeMode::Dark),
        ];
        for (supported, mode) in modes {
            if !supported {
                continue;
            }
            let ctx = ThemeContext {
                mode,
                accent: AccentColor::Blue,
                high_contrast: false,
                reduce_motion: false,
                density: DensityMode::PointerFirst,
                text_base_px: 13.0,
                blur_enabled: true,
                hardware_accelerated: true,
                glass_blur_pct: 30,
                glass_opacity_pct: 20,
                glass_tint: None,
            };
            let colors = self.colors(ctx);
            if !meets_wcag_aa(colors.text.primary, colors.surface.canvas, false) {
                return Err(ThemeValidationError::ContrastTooLow(
                    "text.primary vs surface.canvas",
                ));
            }
            let mats = self.materials(ctx);
            if mats.default_blur_pct > 100 || mats.default_opacity_pct > 100 {
                return Err(ThemeValidationError::InvalidMaterialRange(
                    "default blur/opacity > 100",
                ));
            }
            for fam in MaterialFamily::ALL {
                let p = mats.family(fam);
                if p.default_blur_pct > 100
                    || p.default_opacity_pct > 100
                    || !(0.0..=1.0).contains(&p.permanent_edge_alpha)
                    || !(0.0..=1.0).contains(&p.reflection_strength)
                    || !(0.0..=1.0).contains(&p.refraction_strength)
                {
                    return Err(ThemeValidationError::InvalidMaterialRange(
                        "material family profile out of bounds",
                    ));
                }
            }
            let sp = self.spacing(ctx);
            if sp.sm == 0 || sp.md == 0 || sp.lg == 0 {
                return Err(ThemeValidationError::InvalidScale("spacing"));
            }
            let ch = self.controls(ctx);
            if ch.compact == 0 || ch.regular < ch.compact || ch.touch_min < 40 {
                return Err(ThemeValidationError::InvalidScale("controls"));
            }
            let typo = self.typography(ctx);
            if typo.sans_family.is_empty() || typo.mono_family.is_empty() || typo.scale.body < 8.0 {
                return Err(ThemeValidationError::InvalidScale("typography"));
            }
        }
        Ok(())
    }
}
