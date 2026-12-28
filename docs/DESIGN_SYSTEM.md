# Horizon Glass Design System

**Identity:** Original clean-room design language (see [ADR-0002](ADR/0002-clean-room-design-language.md) and [`../legal/DESIGN_ORIGINALITY.md`](../legal/DESIGN_ORIGINALITY.md)).

## Typography & Iconography

- **UI Sans:** `Inter` (`sans_24.dlfa`, `sans_bold_24.dlfa`, SIL OFL-1.1 / Apache-2.0)
- **Monospace:** `JetBrains Mono` (`mono_20.dlfa`, Apache-2.0)
- **Clock Display:** High-resolution numeric atlas (`clock_56.dlfa`)
- **Icons:** `Bootstrap Icons 1.13.2` (`bootstrap_64.dlia`, MIT)

No proprietary Apple fonts, icon packs, or wallpapers are used or bundled.

## Window Controls & Layout Geometry

- Window controls use original **Horizon Glass rounded-square pill controls** (`Close`, `Dash`, `Plus` glyphs from Bootstrap Icons), not colored circular traffic lights.
- Settings uses a balanced `760px` wide container with a `200px` navigation rail on `WideDesktop`/`Tablet` layouts, collapsing cleanly on narrow portrait screens without distorting controls.
- Both portrait and landscape are first-class layouts derived from logical dimensions, `scale_120`, and safe-area insets.
- All critical actions provide touch-friendly targets and do not rely on hover-only affordances.

## Palette & Materials

- Default accent: electric blue `#0A84FF` with light/dark semantic tokens in `crates/dl-core/src/tokens.rs`.
- Six `MaterialClass` tiers (`Chrome`, `Panel`, `Dock`, `Window`, `Card`, `Overlay`) controlled by user transparency/blur preferences, with automatic `high_contrast` and `reduce_motion` overrides.

## Wallpapers

Four original `1344×756` JPEG backdrops reside under `assets/wallpapers/`:
- `horizon_dusk.jpg` (default dark)
- `horizon_day.jpg` (default light)
- `prism_dark.jpg`
- `prism_light.jpg`

SHA-256 checksums and provenance review notes are recorded in [`../legal/ASSET_PROVENANCE.md`](../legal/ASSET_PROVENANCE.md).
