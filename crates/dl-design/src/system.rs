// SPDX-License-Identifier: MIT OR Apache-2.0
//! Authoritative `DesignSystem` configuration, `AppearancePreference`,
//! `ResolvedTheme`, centralized `ThemeResolver`, and WCAG 2.x contrast helpers.

use dl_core::{
    normalize_scale_120, AccentColor, ColorRgba, DockPosition, MaterialPolicy, MaterialQuality,
    ThemeMode,
};
use dl_graphics::{
    HlgLighting, MaterialConfig, MaterialStyle, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT,
    HLG_DEFAULT_OPTICAL_TINT,
};

use crate::colour_system::DlPaletteV1;
use crate::contract::{
    EffectsThemeTokens, IconThemeTokens, MaterialSystemTokens, ThemeContext, ThemeContractVersion,
    ThemeDefinition, ThemeId, TypographySystemTokens, WindowChromeThemeTokens,
};
use crate::density::{DensityMetrics, DensityMode};
use crate::geometry::{
    BorderWidthScale, ControlHeightScale, IconSizeScale, RadiusScale, SpacingScale,
};
use crate::materials::MaterialRole;
use crate::recipes::ComponentRecipes;
use crate::semantic::SemanticColors;
use crate::themes::HlgTheme;
use crate::typography::TypeScale;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppearancePreference {
    Light,
    #[default]
    Dark,
    System,
}

impl AppearancePreference {
    pub const fn resolve(self, system_mode: ThemeMode) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => system_mode,
        }
    }
}

/// One authoritative configuration governing visual identity across DLDesktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DesignSystem {
    /// Active theme identifier (default and sole built-in theme: `ThemeId::HLG`).
    pub theme_id: ThemeId,
    pub appearance: AppearancePreference,
    pub system_mode: ThemeMode,
    pub accent: AccentColor,
    pub high_contrast: bool,
    pub reduce_motion: bool,
    pub density: DensityMode,
    pub scale: i32,
    /// Authoritative fractional display scale in 1/120th units (`0` derives from `scale * 120`).
    pub scale_120: u32,
    pub text_base_px: f32,
    /// Independent HLG background blur percentage (`0..=100`, default `30%`).
    pub glass_blur_pct: u8,
    /// Independent HLG optical tint opacity percentage (`0..=100`, default `20%`).
    pub glass_opacity_pct: u8,
    /// Optional custom optical tint colour (default: subtle ice-blue crystal lens tint).
    pub glass_tint: Option<ColorRgba>,
    /// Single configurable Dock position (`Bottom` default, `Left`, `Right`).
    pub dock_position: DockPosition,
    pub blur_enabled: bool,
    pub hardware_accelerated: bool,
}

impl Default for DesignSystem {
    fn default() -> Self {
        Self {
            theme_id: ThemeId::HLG,
            appearance: AppearancePreference::Dark,
            system_mode: ThemeMode::Dark,
            accent: AccentColor::Blue,
            high_contrast: false,
            reduce_motion: false,
            density: DensityMode::TouchFirst,
            scale: 1,
            scale_120: 120,
            text_base_px: 13.0,
            glass_blur_pct: HLG_DEFAULT_BLUR_PCT,
            glass_opacity_pct: HLG_DEFAULT_OPACITY_PCT,
            glass_tint: None,
            dock_position: DockPosition::Bottom,
            blur_enabled: true,
            hardware_accelerated: true,
        }
    }
}

impl DesignSystem {
    pub const fn with_scale(mut self, scale: i32) -> Self {
        self.scale = scale;
        self.scale_120 = (if scale < 1 {
            1
        } else if scale > 4 {
            4
        } else {
            scale
        } as u32)
            * 120;
        self
    }

    pub const fn with_scale_120(mut self, scale_120: u32) -> Self {
        let sc = normalize_scale_120(scale_120, self.scale);
        self.scale_120 = sc;
        self.scale = ((sc + 60) / 120) as i32;
        self
    }

    pub const fn effective_scale_120(self) -> u32 {
        normalize_scale_120(self.scale_120, self.scale)
    }

    pub const fn with_density(mut self, density: DensityMode) -> Self {
        self.density = density;
        self
    }

    pub const fn with_appearance(mut self, appearance: AppearancePreference) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn material_policy(self) -> MaterialPolicy {
        let quality = if self.high_contrast || !self.hardware_accelerated {
            MaterialQuality::Solid
        } else if self.blur_enabled {
            MaterialQuality::GlassBlur
        } else {
            MaterialQuality::TranslucentFlat
        };
        MaterialPolicy {
            quality,
            reduced_motion: self.reduce_motion,
            high_contrast: self.high_contrast,
        }
    }

    pub fn resolve(self) -> ResolvedTheme {
        ThemeResolver::resolve(self)
    }
}

/// Immutable resolved theme snapshot consumed by `dl-kit`, `dl-shell`, and apps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedTheme {
    /// Active theme ID resolved through the theme contract (built-in: `ThemeId::HLG`).
    pub theme_id: ThemeId,
    /// Contract version implemented by the active theme.
    pub contract_version: ThemeContractVersion,
    /// Semantic version of the active theme `(major, minor, patch)`.
    pub theme_version: (u16, u16, u16),
    pub mode: ThemeMode,
    pub accent: AccentColor,
    /// Official frozen DLDesign Colour System v1.0 identities (kept strictly
    /// separate from HLG material tokens).
    pub palette: DlPaletteV1,
    pub colors: SemanticColors,
    pub typography: TypeScale,
    pub typography_tokens: TypographySystemTokens,
    pub spacing: SpacingScale,
    pub radii: RadiusScale,
    pub borders: BorderWidthScale,
    pub icons: IconSizeScale,
    pub icon_tokens: IconThemeTokens,
    pub controls: ControlHeightScale,
    pub density: DensityMetrics,
    pub recipes: ComponentRecipes,
    pub material_tokens: MaterialSystemTokens,
    pub window_chrome: WindowChromeThemeTokens,
    pub effects: EffectsThemeTokens,
    pub material_policy: MaterialPolicy,
    pub glass_blur_pct: u8,
    pub glass_opacity_pct: u8,
    pub glass_tint: ColorRgba,
    pub dock_position: DockPosition,
    pub hlg_lighting: HlgLighting,
    pub scale: i32,
    /// Authoritative fractional display scale in 1/120th units (120=1.0x, 180=1.5x, 240=2.0x).
    pub scale_120: u32,
}

impl ResolvedTheme {
    #[inline]
    pub const fn effective_scale_120(&self) -> u32 {
        normalize_scale_120(self.scale_120, self.scale)
    }

    #[inline]
    pub const fn effective_scale_f32(&self) -> f32 {
        self.effective_scale_120() as f32 / 120.0
    }
    pub fn material(&self, role: MaterialRole) -> MaterialStyle {
        self.material_with_interaction(role, 0)
    }

    pub fn material_with_interaction(
        &self,
        role: MaterialRole,
        interaction_pct: u8,
    ) -> MaterialStyle {
        let mut cfg = MaterialConfig::new(role.graphics_class(), self.glass_opacity_pct)
            .with_blur_pct(self.glass_blur_pct)
            .with_interaction_pct(interaction_pct);
        if self.glass_tint != HLG_DEFAULT_OPTICAL_TINT {
            cfg = cfg.with_tint(self.glass_tint);
        }
        MaterialStyle::resolve_config(cfg, self.mode, self.material_policy)
    }

    /// Exports legacy `dl_core::DesignTokens` for sibling `DroidLinux` compatibility.
    #[deprecated(
        since = "0.2.0",
        note = "Consume ResolvedTheme directly; legacy DesignTokens remain only for sibling host compatibility."
    )]
    #[allow(deprecated)]
    pub fn legacy_tokens(&self) -> dl_core::DesignTokens {
        let base = dl_core::DesignTokens::for_mode(self.mode).with_accent(self.accent);
        if self.material_policy.high_contrast {
            base.high_contrast()
        } else {
            base
        }
    }
}

/// Centralized single-source theme resolver backed by [`ThemeDefinition`].
pub struct ThemeResolver;

impl ThemeResolver {
    /// Resolves `system` through the built-in theme (currently HLG only).
    /// Unknown theme IDs fall back safely to [`HlgTheme`].
    pub fn resolve(system: DesignSystem) -> ResolvedTheme {
        Self::resolve_with_theme(&HlgTheme, system)
    }

    /// Resolves `system` through any validated [`ThemeDefinition`] implementation
    /// without dynamic lookup or heap allocation.
    pub fn resolve_with_theme(theme: &dyn ThemeDefinition, system: DesignSystem) -> ResolvedTheme {
        let meta = theme.metadata();
        let mode = system.appearance.resolve(system.system_mode);
        let policy = system.material_policy();
        let blur_pct = if system.blur_enabled {
            system.glass_blur_pct.min(100)
        } else {
            0
        };
        let opacity_pct = system.glass_opacity_pct.min(100);
        let ctx = ThemeContext {
            mode,
            accent: system.accent,
            high_contrast: system.high_contrast,
            reduce_motion: system.reduce_motion,
            density: system.density,
            text_base_px: system.text_base_px,
            blur_enabled: system.blur_enabled,
            hardware_accelerated: system.hardware_accelerated,
            glass_blur_pct: blur_pct,
            glass_opacity_pct: opacity_pct,
            glass_tint: system.glass_tint,
        };
        let density = system.density.metrics();
        let typography_tokens = theme.typography(ctx);
        let icon_tokens = theme.icons(ctx);
        let material_tokens = theme.materials(ctx);
        let eff_scale_120 = system.effective_scale_120();

        ResolvedTheme {
            theme_id: meta.id,
            contract_version: meta.contract_version,
            theme_version: meta.version,
            mode,
            accent: system.accent,
            palette: DlPaletteV1::V1,
            colors: theme.colors(ctx),
            typography: typography_tokens.scale,
            typography_tokens,
            spacing: theme.spacing(ctx),
            radii: theme.radii(ctx),
            borders: theme.borders(ctx),
            icons: icon_tokens.sizes,
            icon_tokens,
            controls: theme.controls(ctx),
            density,
            recipes: theme.recipes(ctx, density),
            material_tokens,
            window_chrome: theme.window_chrome(ctx),
            effects: theme.effects(ctx),
            material_policy: policy,
            glass_blur_pct: blur_pct,
            glass_opacity_pct: opacity_pct,
            glass_tint: system.glass_tint.unwrap_or(material_tokens.default_tint),
            dock_position: system.dock_position,
            hlg_lighting: theme.lighting(ctx),
            scale: ((eff_scale_120 + 60) / 120).clamp(1, 4) as i32,
            scale_120: eff_scale_120,
        }
    }
}

/// Official WCAG 2.2 relative luminance (`0.0..=1.0`, sRGB threshold `0.04045`).
pub fn relative_luminance(c: ColorRgba) -> f32 {
    fn lin(ch: u8) -> f32 {
        let s = ch as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG 2.2 contrast ratio (`1.0..=21.0`).
pub fn wcag_contrast_ratio(fg: ColorRgba, bg: ColorRgba) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn meets_wcag_aa(fg: ColorRgba, bg: ColorRgba, large_text: bool) -> bool {
    let min = if large_text { 3.0 } else { 4.5 };
    wcag_contrast_ratio(fg, bg) >= min
}

/// Ensures foreground ink uses strictly official opaque DL Black (`#000000`) or
/// DL White (`#FFFFFF`), resolving normal-text AA contrast over `bg` via the
/// centralized typography foreground policy.
pub fn adaptive_ink(bg: ColorRgba) -> ColorRgba {
    crate::colour_system::resolve_foreground(crate::colour_system::ForegroundRequest::new(
        ThemeMode::Light,
        bg,
        crate::colour_system::TypographyRole::Body,
        14.0,
        false,
        crate::colour_system::InteractionState::Default,
    ))
    .color
}
