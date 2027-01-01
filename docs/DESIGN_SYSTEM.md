# Horizon Glass Design System

**Identity:** Original clean-room design language (see [ADR-0002](ADR/0002-clean-room-design-language.md) and [`../legal/DESIGN_ORIGINALITY.md`](../legal/DESIGN_ORIGINALITY.md)).

## Typography & Iconography

- **UI Sans:** `Inter` (`sans_24.dlfa`, `sans_bold_24.dlfa`, SIL OFL-1.1 / Apache-2.0)
- **Monospace:** `JetBrains Mono` (`mono_20.dlfa`, Apache-2.0)
- **Clock Display:** High-resolution numeric atlas (`clock_56.dlfa`)
- **Icons:** `Bootstrap Icons 1.13.2` (`bootstrap_64.dlia`, MIT)

No proprietary Apple fonts, icon packs, or wallpapers are used or bundled.

## Window Controls & Layout Geometry

- Canonical design reference: **`3840 × 2160` (4K UHD, 16:9)** (`CANONICAL_DESIGN_REFERENCE`), used strictly for design specifications and baselines — never hardcoded as runtime window sizes. See [DISPLAY_ARCHITECTURE.md](DISPLAY_ARCHITECTURE.md).
- Window controls use original **Horizon Glass rounded-square pill controls** (`Close`, `Dash`, `Plus` glyphs from Bootstrap Icons), not colored circular traffic lights.
- Centralized responsive breakpoints, display classes (`CompactPortrait`, `LargePortrait`, `CompactLandscape`, `Standard16x9`, `Standard16x10`, `Ultrawide`, `HighRes4K`), readable content widths, dynamic grid columns, and `VALIDATION_DISPLAY_MATRIX` live in `crates/dl-design/src/responsive.rs`.
- Fractional HiDPI scaling uses exact `scale_120` (`60..=480`) through `DesignSystem` → `ResolvedTheme` → `KitTheme` → `Painter` (`dl_core::scale_120_rect`), keeping HLG blur/opacity/edge thickness invariant in logical units across densities.
- Both portrait and landscape are first-class layouts derived from logical dimensions, `scale_120`, and safe-area insets.
- All critical actions provide touch-friendly targets and do not rely on hover-only affordances.

## Palette, Materials & Theme Pipeline

- **Default & sole built-in theme:** **Horizon Luminous Glass (HLG)** (`org.dldesktop.theme.hlg`). See [THEME_ARCHITECTURE.md](THEME_ARCHITECTURE.md) and [THEME_PACKAGE_SPEC.md](THEME_PACKAGE_SPEC.md).
- Canonical visual source: `crates/dl-design` (`contract.rs`, `themes/hlg.rs`, `registry.rs`, `package.rs`, `palette.rs`, `semantic.rs`, `typography.rs`, `geometry.rs`, `density.rs`, `motion.rs`, `materials.rs`, `recipes.rs`, `system.rs`).
- Single resolution pipeline: `DesignSystem → ThemeRuntime / ThemeResolver (ThemeDefinition) → ResolvedTheme → DLKit components → DLGraphics rendering`.
- Default accent: electric blue `#0A84FF` plus 7 alternates with WCAG 2.x adaptive foreground contrast.
- Twelve `MaterialClass` rendering tiers in `crates/dl-graphics/src/materials.rs` mapped from twelve semantic `MaterialRole` entries in `crates/dl-design/src/materials.rs`, with centralized `FallbackMode` (`None`, `TranslucentNoBlur`, `SolidHighContrast`, `SolidSoftware`), `min_contrast_ratio`, and `fallback_alpha_floor`.
- Canonical `ComponentRecipes` covers buttons, inputs, search fields, toggles/sliders, chips, cards/panels/floating/modal/popover/dock/sidebar/notification surfaces, dialogs, menus, navigation entries, tabs, lists/tables, toolbars, banners, toasts, inspectors, pickers, empty/loading/error state views, dock items, and window chrome; `47` `impl Component` blocks are individually verified by `scripts/check_arch_rust.py` (`rule-7`, see [COMPONENT_RECIPES.md](COMPONENT_RECIPES.md)).
- `KitTheme` keeps all authoritative and derived fields private behind read-only accessors (`mode()`, `resolved()`, `control_bg()`, `divider()`, `recipes()`, etc.); controlled transitions (`with_glass_opacity()`, `with_appearance()`, `with_accent()`, `with_density()`, `with_high_contrast()`, `with_reduce_motion()`, `with_material_policy()`) re-resolve atomically via `ThemeResolver::resolve`.
- Legacy `dl_core::DesignTokens`, `ResolvedTheme::legacy_tokens()`, and `ShellState::tokens()` are marked `#[deprecated]` solely for sibling `DroidLinux` compatibility; zero active `DLDesktop` UI/shell/compositor/app code calls them.

## Wallpapers

Four original `1344×756` JPEG backdrops reside under `assets/wallpapers/`:
- `horizon_dusk.jpg` (default dark)
- `horizon_day.jpg` (default light)
- `prism_dark.jpg`
- `prism_light.jpg`

SHA-256 checksums and provenance review notes are recorded in [`../legal/ASSET_PROVENANCE.md`](../legal/ASSET_PROVENANCE.md).
