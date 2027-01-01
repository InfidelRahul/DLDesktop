// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-design`: canonical design system for DLDesktop (Horizon Glass).
//!
//! Owns the primitive palette, semantic color tokens, typography, geometry,
//! spacing, elevation, Z-layering, motion specifications, responsive density,
//! semantic material roles, component visual recipes, and centralized theme
//! resolution. Depends only on `dl-core` and `dl-graphics` (never the reverse).

pub mod colour_system;
pub mod contract;
pub mod density;
pub mod geometry;
pub mod materials;
pub mod motion;
pub mod package;
pub mod palette;
pub mod recipes;
pub mod registry;
pub mod responsive;
pub mod semantic;
pub mod system;
pub mod themes;
pub mod typography;

pub use colour_system::{
    alpha_composite, is_wcag_large_text, meets_wcag_22, meets_wcag_22_composited,
    pairing_contrast_ratio, resolve_foreground, resolve_foreground_for_theme,
    resolve_foreground_over_range, resolve_foreground_strict, validate_approved_pairings,
    ApprovedPairing, ContrastTarget, DlColorCategory, DlColorId, DlPaletteV1, FocusRingColours,
    ForegroundContrastError, ForegroundRequest, InteractionState, ResolvedForeground,
    SurfaceRemediation, SurfaceStack, TypographyRole, APPROVED_PAIRINGS, PALETTE_VERSION,
    WCAG_LARGE_BOLD_MIN_PX, WCAG_LARGE_TEXT_MIN_PX,
};
pub use contract::{
    EffectsThemeTokens, IconThemeTokens, MaterialFamily, MaterialFamilyProfile,
    MaterialSystemTokens, ThemeCapabilities, ThemeContext, ThemeContractVersion, ThemeDefinition,
    ThemeId, ThemeMetadata, ThemeValidationError, TypographySystemTokens, WindowChromeThemeTokens,
};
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
pub use package::{
    parse_package_manifest_toml, validate_package_file_on_dir, validate_package_manifest,
    validate_relative_asset_path, ThemeAssetDecl, ThemeAssetKind, ThemePackageError,
    ThemePackageLimits, ThemePackageManifest, THEME_PACKAGE_FORMAT_VERSION,
};
pub use palette::{
    accent_swatch, HlgOpticalTokens, IconTilePalette, NeutralPalette, StatusPalette,
};
pub use recipes::{
    BannerRecipe, ButtonMetrics, ButtonRecipe, ButtonSize, ChipRecipe, ComponentRecipes,
    DialogRecipe, DockItemRecipe, InputRecipe, InspectorRecipe, ListTableRecipe, MenuRecipe,
    NavEntryRecipe, PickerRecipe, SearchFieldRecipe, StateViewRecipe, TabRecipe, ToastRecipe,
    ToggleRecipe, ToolbarRecipe, WindowChromeRecipe,
};
pub use registry::{AppThemeOverrides, ThemeError, ThemeRegistry, ThemeRuntime};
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
pub use themes::HlgTheme;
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
                assert_eq!(t.colors.accent.primary, accent_swatch(accent, expected));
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

    #[test]
    fn builtin_registry_contains_exactly_hlg_and_satisfies_contract() {
        let reg = ThemeRegistry::builtin();
        assert_eq!(reg.len(), 1);
        assert!(!reg.is_empty());
        assert_eq!(reg.default_id(), ThemeId::HLG);
        assert!(reg.contains(&ThemeId::HLG));
        let discovered = reg.discover();
        assert_eq!(discovered.len(), 1);
        let hlg = discovered[0];
        assert_eq!(hlg.id, ThemeId::HLG);
        assert_eq!(hlg.name, "Horizon Luminous Glass");
        assert_eq!(hlg.contract_version, ThemeContractVersion::CURRENT);
        assert!(hlg.capabilities.independent_blur_opacity);
        assert!(hlg.capabilities.light_mode && hlg.capabilities.dark_mode);
        assert!(hlg.capabilities.adaptive_mode);
        assert!(hlg.capabilities.satin_material && hlg.capabilities.smoked_material);
        HlgTheme
            .validate()
            .expect("HLG must pass contract validation");
        // Duplicate registration is rejected.
        let mut reg_mut = ThemeRegistry::builtin();
        assert!(matches!(
            reg_mut.register(std::sync::Arc::new(HlgTheme)),
            Err(ThemeError::DuplicateId(ThemeId::HLG))
        ));
    }

    #[test]
    fn theme_runtime_caches_propagates_live_and_falls_back_to_hlg() {
        use std::cell::Cell;
        use std::rc::Rc;

        let mut rt = ThemeRuntime::new(DesignSystem::default());
        assert_eq!(rt.active_id(), ThemeId::HLG);
        assert_eq!(rt.resolved().theme_id, ThemeId::HLG);
        assert_eq!(
            rt.resolved().contract_version,
            ThemeContractVersion::CURRENT
        );
        assert_eq!(rt.revision(), 1);
        assert!(rt.last_fallback_reason().is_none());

        let events = Rc::new(Cell::new(0u32));
        let events_cb = Rc::clone(&events);
        let tok = rt.subscribe(move |_rev, _resolved| {
            events_cb.set(events_cb.get() + 1);
        });

        // No-op update does not bump revision or notify listeners.
        assert_eq!(rt.update_system(rt.system()), 1);
        assert_eq!(events.get(), 0);

        // Live appearance + blur change notifies listener without restart.
        let mut sys = rt.system();
        sys.appearance = AppearancePreference::Light;
        sys.glass_blur_pct = 55;
        let rev2 = rt.update_system(sys);
        assert_eq!(rev2, 2);
        assert_eq!(events.get(), 1);
        assert_eq!(rt.resolved().mode, ThemeMode::Light);
        assert_eq!(rt.resolved().glass_blur_pct, 55);

        // Corrupt / unknown persisted theme ID safely falls back to HLG.
        let (_rev, reason) = rt.activate_or_fallback("../bad theme!");
        assert_eq!(rt.active_id(), ThemeId::HLG);
        assert!(reason.is_some());
        let (_rev, missing_reason) = rt.activate_or_fallback("org.example.theme.missing");
        assert_eq!(rt.active_id(), ThemeId::HLG);
        assert!(missing_reason.is_some());

        // Scoped app overrides never mutate desktop-wide active theme.
        let ov = AppThemeOverrides {
            density: Some(DensityMode::PointerFirst),
            blur_enabled: Some(false),
            ..AppThemeOverrides::default()
        };
        let scoped = rt.resolve_with_app_overrides(&ov);
        assert_eq!(scoped.density.mode, DensityMode::PointerFirst);
        assert_eq!(scoped.glass_blur_pct, 0);
        assert_eq!(rt.resolved().glass_blur_pct, 55);

        assert!(rt.unsubscribe(tok));
    }

    #[test]
    fn theme_registry_rejects_incompatible_and_low_contrast_themes() {
        struct BadContractTheme;
        impl ThemeDefinition for BadContractTheme {
            fn metadata(&self) -> ThemeMetadata {
                let mut m = HlgTheme::METADATA;
                m.id = ThemeId::from_static("org.test.theme.future");
                m.contract_version = ThemeContractVersion::new(2, 0, 0);
                m
            }
            fn colors(&self, c: ThemeContext) -> SemanticColors {
                HlgTheme.colors(c)
            }
            fn materials(&self, c: ThemeContext) -> MaterialSystemTokens {
                HlgTheme.materials(c)
            }
            fn typography(&self, c: ThemeContext) -> TypographySystemTokens {
                HlgTheme.typography(c)
            }
            fn spacing(&self, c: ThemeContext) -> SpacingScale {
                HlgTheme.spacing(c)
            }
            fn radii(&self, c: ThemeContext) -> RadiusScale {
                HlgTheme.radii(c)
            }
            fn borders(&self, c: ThemeContext) -> BorderWidthScale {
                HlgTheme.borders(c)
            }
            fn icons(&self, c: ThemeContext) -> IconThemeTokens {
                HlgTheme.icons(c)
            }
            fn controls(&self, c: ThemeContext) -> ControlHeightScale {
                HlgTheme.controls(c)
            }
            fn recipes(&self, c: ThemeContext, d: DensityMetrics) -> ComponentRecipes {
                HlgTheme.recipes(c, d)
            }
            fn window_chrome(&self, c: ThemeContext) -> WindowChromeThemeTokens {
                HlgTheme.window_chrome(c)
            }
            fn effects(&self, c: ThemeContext) -> EffectsThemeTokens {
                HlgTheme.effects(c)
            }
            fn lighting(&self, c: ThemeContext) -> HlgLighting {
                HlgTheme.lighting(c)
            }
            fn resolve_material_style(
                &self,
                r: MaterialRole,
                c: ThemeContext,
                p: MaterialPolicy,
                i: u8,
            ) -> MaterialStyle {
                HlgTheme.resolve_material_style(r, c, p, i)
            }
        }

        struct LowContrastTheme;
        impl ThemeDefinition for LowContrastTheme {
            fn metadata(&self) -> ThemeMetadata {
                let mut m = HlgTheme::METADATA;
                m.id = ThemeId::from_static("org.test.theme.lowcontrast");
                m
            }
            fn colors(&self, c: ThemeContext) -> SemanticColors {
                let mut cols = HlgTheme.colors(c);
                cols.text.primary = cols.surface.canvas;
                cols
            }
            fn materials(&self, c: ThemeContext) -> MaterialSystemTokens {
                HlgTheme.materials(c)
            }
            fn typography(&self, c: ThemeContext) -> TypographySystemTokens {
                HlgTheme.typography(c)
            }
            fn spacing(&self, c: ThemeContext) -> SpacingScale {
                HlgTheme.spacing(c)
            }
            fn radii(&self, c: ThemeContext) -> RadiusScale {
                HlgTheme.radii(c)
            }
            fn borders(&self, c: ThemeContext) -> BorderWidthScale {
                HlgTheme.borders(c)
            }
            fn icons(&self, c: ThemeContext) -> IconThemeTokens {
                HlgTheme.icons(c)
            }
            fn controls(&self, c: ThemeContext) -> ControlHeightScale {
                HlgTheme.controls(c)
            }
            fn recipes(&self, c: ThemeContext, d: DensityMetrics) -> ComponentRecipes {
                HlgTheme.recipes(c, d)
            }
            fn window_chrome(&self, c: ThemeContext) -> WindowChromeThemeTokens {
                HlgTheme.window_chrome(c)
            }
            fn effects(&self, c: ThemeContext) -> EffectsThemeTokens {
                HlgTheme.effects(c)
            }
            fn lighting(&self, c: ThemeContext) -> HlgLighting {
                HlgTheme.lighting(c)
            }
            fn resolve_material_style(
                &self,
                r: MaterialRole,
                c: ThemeContext,
                p: MaterialPolicy,
                i: u8,
            ) -> MaterialStyle {
                HlgTheme.resolve_material_style(r, c, p, i)
            }
        }

        let mut reg = ThemeRegistry::builtin();
        assert!(matches!(
            reg.register(std::sync::Arc::new(BadContractTheme)),
            Err(ThemeError::IncompatibleContract { .. })
        ));
        assert!(matches!(
            reg.register(std::sync::Arc::new(LowContrastTheme)),
            Err(ThemeError::Validation(
                ThemeValidationError::ContrastTooLow(_)
            ))
        ));
        assert_eq!(reg.len(), 1);
    }

    #[test]
    fn theme_package_manifest_parser_and_security_validation() {
        let sha = "a".repeat(64);
        let good = format!(
            "format_version = 1\n\
id = \"org.example.theme.spec\"\n\
name = \"Spec Test\"\n\
version = \"0.1.0\"\n\
contract_version = \"1.0.0\"\n\
min_dldesktop_version = \"0.2.0\"\n\
license = \"MIT\"\n\
author = \"Test\"\n\
[capabilities]\n\
light_mode = true\n\
dark_mode = true\n\
adaptive_mode = true\n\
[[assets]]\n\
name = \"backdrop\"\n\
path = \"assets/bg.png\"\n\
kind = \"wallpaper\"\n\
size_bytes = 1024\n\
sha256 = \"{sha}\"\n"
        );
        let limits = ThemePackageLimits::default();
        let parsed = parse_package_manifest_toml(&good, &limits).expect("parse valid manifest");
        validate_package_manifest(&parsed, ThemeContractVersion::CURRENT, (0, 2, 0), &limits)
            .expect("validate valid manifest");

        for bad_path in [
            "../secret.png",
            "/etc/passwd",
            "assets\\bg.png",
            "C:/windows/bg.png",
            "http://example.com/bg.png",
            "assets//bg.png",
            "assets/./bg.png",
            "",
        ] {
            assert!(
                validate_relative_asset_path(bad_path).is_err(),
                "expected rejection for path '{bad_path}'"
            );
        }

        // Oversized manifest rejected.
        let tiny_limits = ThemePackageLimits {
            max_manifest_bytes: 32,
            ..limits
        };
        assert!(matches!(
            parse_package_manifest_toml(&good, &tiny_limits),
            Err(ThemePackageError::ManifestTooLarge(_))
        ));

        // Incompatible format version & desktop version rejected.
        let mut bad_fmt = parsed.clone();
        bad_fmt.format_version = 99;
        assert!(matches!(
            validate_package_manifest(&bad_fmt, ThemeContractVersion::CURRENT, (0, 2, 0), &limits),
            Err(ThemePackageError::UnsupportedFormatVersion(99))
        ));
        let mut bad_ver = parsed;
        bad_ver.min_dldesktop_version = (9, 0, 0);
        assert!(matches!(
            validate_package_manifest(&bad_ver, ThemeContractVersion::CURRENT, (0, 2, 0), &limits),
            Err(ThemePackageError::IncompatibleDesktopVersion)
        ));

        // Disk validator rejects symlinks and allows bounded regular files inside root.
        let tmp = std::env::temp_dir().join(format!("dl_theme_pkg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("assets")).unwrap();
        let real = tmp.join("assets/bg.png");
        std::fs::write(&real, b"pngdata").unwrap();
        let ok_decl = ThemeAssetDecl {
            logical_name: "bg".into(),
            relative_path: "assets/bg.png".into(),
            kind: ThemeAssetKind::Wallpaper,
            size_bytes: 64,
            sha256_hex: sha.clone(),
        };
        validate_package_file_on_dir(&tmp, &ok_decl, &limits).expect("regular file allowed");
        #[cfg(unix)]
        {
            let link = tmp.join("assets/link.png");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let sym_decl = ThemeAssetDecl {
                logical_name: "link".into(),
                relative_path: "assets/link.png".into(),
                kind: ThemeAssetKind::Wallpaper,
                size_bytes: 64,
                sha256_hex: sha,
            };
            assert!(matches!(
                validate_package_file_on_dir(&tmp, &sym_decl, &limits),
                Err(ThemePackageError::SymlinkForbidden(_))
            ));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn theme_runtime_switch_and_cached_reads_stay_fast() {
        let mut rt = ThemeRuntime::new(DesignSystem::default());
        let start = std::time::Instant::now();
        for i in 0..10_000u32 {
            let _ = rt.resolved().colors.text.primary;
            if i % 1000 == 0 {
                let mut sys = rt.system();
                sys.appearance = if (i / 1000).is_multiple_of(2) {
                    AppearancePreference::Light
                } else {
                    AppearancePreference::Dark
                };
                rt.update_system(sys);
            }
        }
        assert!(start.elapsed().as_millis() < 250);
    }
}
