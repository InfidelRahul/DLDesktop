# DLDesign Extensible Theme Architecture

**Status:** Implemented & automated-tested (`dl-design 9/9`, `dl-kit 43+9+7`, `dl-gallery 25/25` baselines, `12/12` architecture boundary rules). Live Wayland / physical-device runtime verification remains pending.  
**Default & Sole Built-In Theme:** **Horizon Luminous Glass (HLG)** (`org.dldesktop.theme.hlg`, contract `1.0.0`, theme version `0.2.0`).

> **Scope invariant:** Only **HLG** is implemented, registered, and shipped. Do not add alternative themes, sample themes, theme packs, or marketplace code. This architecture ensures additional contract-compliant themes can be added later without rewriting `dl-kit`, `dl-shell`, `dl-compositor`, or first-party applications.

## Architectural Layers

```text
ThemeContract (dl_design::contract)     — defines what a theme must supply
      ▲
HlgTheme (dl_design::themes::hlg)       — sole built-in visual implementation
      ▲
ThemeRegistry (dl_design::registry)     — discovery, uniqueness, contract validation
      ▲
ThemeRuntime (dl_design::registry)      — cached active theme, revision & live listeners
      ▲
ThemeResolver / ResolvedTheme           — Copy snapshot (colors, materials, typography,
                                          geometry, recipes, window chrome, effects, icons)
      ▲
KitTheme / Environment (dl-kit)         — immutable UI snapshot & subtree propagation
      ▲
DLKit components · DL Shell · Compositor · First-party apps
```

## 1. Versioned Theme Contract (`crates/dl-design/src/contract.rs`)

- `ThemeContractVersion::CURRENT = 1.0.0`. Compatibility rule: matching `major`, `theme.minor <= runtime.minor`.
- `ThemeId`: compact, allocation-free, `Copy` validated ASCII identifier (`3..=64` bytes, `[a-z0-9._-]`, starts/ends alphanumeric, forbids `..`). Built-in constant: `ThemeId::HLG = "org.dldesktop.theme.hlg"`.
- `ThemeCapabilities` & `ThemeMetadata`: Light, Dark, Adaptive, independent blur/opacity, accent customization, high contrast, reduced motion, reduced transparency, Satin, and Smoked material flags.
- Required systems on `pub trait ThemeDefinition: Send + Sync`:
  - **Colour:** `colors(ctx) -> SemanticColors` (backgrounds, foregrounds, primary/secondary/tertiary surfaces, accent, semantic status, borders/separators, focus, hover/pressed/selection/disabled states).
  - **Materials:** `materials(ctx) -> MaterialSystemTokens` covering all 5 families (`Clear`, `Frosted`, `Smoked`, `Satin`, `Solid`), default blur/opacity/tint, permanent edge alpha, reflection, refraction, and shadow alpha, plus `resolve_material_style(...)`.
  - **Typography:** `typography(ctx) -> TypographySystemTokens` (font family stacks + fallbacks, display/heading/body/label tracking, `TypeScale`).
  - **Geometry:** `spacing`, `radii`, `borders`, `controls`, responsive `DensityMetrics`.
  - **Component Recipes:** `recipes(ctx, density) -> ComponentRecipes`.
  - **Window Chrome:** `window_chrome(ctx) -> WindowChromeThemeTokens` (active/inactive border alpha, active/inactive shadows, titlebar radius, control spacing, inactive dim alpha).
  - **Effects & Interaction:** `effects(ctx) -> EffectsThemeTokens` (motion specs, springs, focus ring width/offset, hover/pressed/selected/disabled/loading percentages, reduced-transparency floor, reduced-motion cap).
  - **Icons:** `icons(ctx) -> IconThemeTokens` (size ladder, optical stroke, inactive/disabled alpha, active accent boost).
  - **Validation:** Default `ThemeDefinition::validate()` verifies metadata completeness, ID syntax, contract compatibility, appearance support, WCAG AA contrast (`text.primary` vs `surface.canvas`), material bounds, spacing, control heights, and typography minimums.

## 2. HLG Implementation (`crates/dl-design/src/themes/hlg.rs`)

- Preserves HLG's established identity verbatim without redesign:
  - Hybrid optical glass (`Clear`, `Frosted`, `Smoked`, `Satin`, `Solid`).
  - Subtle near-colourless ice-blue lens tint (`rgb(232, 241, 250)`, `~9.57%` edge intensity).
  - Default `30%` background blur, strictly independent from opacity (`20%` default).
  - Permanent baseline crystal hairline edges even at `0%` blur and `0%` opacity.
  - Adaptive Light (luminous frosted daylight) and Dark (smoked obsidian neutral `20.0`) modes.

## 3. Registry, Runtime Cache & Safe Fallback (`crates/dl-design/src/registry.rs`)

- `ThemeRegistry::builtin()` registers **exactly one** theme: `HlgTheme`. Rejects duplicate IDs, incompatible contracts, and invalid themes.
- `ThemeRuntime` holds the active `Arc<dyn ThemeDefinition>`, caches `ResolvedTheme` for O(1) allocation-free reads in hot render paths, tracks a monotonic `revision`, skips no-op updates, and notifies subscribed live listeners on change without application restarts.
- `activate_or_fallback(requested_id)` guarantees missing, malformed, or incompatible persisted theme IDs automatically fall back to `ThemeId::HLG` with an explicit diagnostic reason.
- `AppThemeOverrides` defines the future-compatible scoped per-app override interface (`density`, `blur_enabled`, `text_base_px`, `glass_tint`, `recipe_override`) without introducing separate app-owned theme engines.

## 4. Consumer Integration

- **`dl-kit`:** `KitTheme` exposes read-only accessors for `theme_id()`, `contract_version()`, `theme_version()`, `effects()`, `window_chrome()`, `icon_tokens()`, `material_tokens()`, and `typography_tokens()`. `Environment` propagates `theme_id` through `ComponentTree`. `focus::draw_focus_ring` consumes `effects.focus_ring_offset_px` and `colors.interaction.focus`. `TitleBarComponent` consumes `window_chrome.active_border_alpha` and `inactive_border_alpha`. All new types are re-exported under `dl_kit::sdk::theme`.
- **`dl-shell` & `dl-compositor`:** `ShellState::theme_id` feeds `ShellState::resolved_theme()`, keeping shell, compositor, and applications aligned on one contract.
- **`dl-settings`:** Persists `theme_id` in `appearance.toml` (`CONFIG_VERSION = 8`, migrating `v1..=v7` cleanly). Validates `theme_id` against `ThemeRegistry::builtin()` and restores `ThemeId::HLG` on corrupt or unregistered values. Displays `Theme Mode · Horizon Luminous Glass (HLG)` with zero alternative-theme cards or empty galleries.

## 5. Developer Integration Guide

- Consume theme data solely through `dl_kit::sdk::theme::*` (`Painter::theme()`, `Environment::resolved_theme()`, or `ThemeRuntime`).
- Never hardcode global `ColorRgba::rgb/rgba` palettes, duplicate `ComponentRecipes`, or embed app-local theme engines (enforced by `scripts/check-architecture-boundaries.sh` rules 1–12).
- Use `AppThemeOverrides` only for narrow domain ergonomics (e.g., density or blur opt-out for a canvas surface).
- See [THEME_PACKAGE_SPEC.md](THEME_PACKAGE_SPEC.md) for the versioned future external package format and security rules.

## 6. Verification Breakdown

| Capability | Implemented | Automated Tested | Visually Verified | Live Runtime Verified |
|---|---|---|---|---|
| Versioned contract, `ThemeId`, validation | Yes | Yes (`dl-design 9/9`) | N/A | N/A |
| `HlgTheme` sole built-in theme | Yes | Yes | Yes (`dl-gallery`, `dl-settings`) | Pending |
| `ThemeRegistry` & `ThemeRuntime` live propagation / fallback | Yes | Yes (incl. perf budget) | N/A | Pending |
| `dl-kit` / `dl-shell` / `dl-settings` integration (`v8` migration) | Yes | Yes (`dl-kit`, `dl-shell`, `dl-settings`) | Yes (`ref_0`/`ref_1` PNGs) | Pending |
| Package manifest parser & path/symlink security | Yes | Yes | N/A | N/A |
