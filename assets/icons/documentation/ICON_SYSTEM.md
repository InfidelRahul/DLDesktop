# DLDesktop Horizon Glass Icon System

- **License:** `MIT OR Apache-2.0` (100% original vector designs, zero third-party proprietary artwork)
- **Glyph master grid:** `24 × 24` logical units, live area `2..22`, default stroke `1.75px`, round caps & joins
- **Supported glyph sizes:** `12, 16, 20, 24, 28, 32, 40, 48` px (rendered cleanly at `1×`, `1.5×`, `2×`, `3×` via analytical SDF coverage in `dl-kit::icon_system`)
- **Application master grid:** `1024 × 1024` rounded squircle (`rx=212` on `880×880` body), multi-stop linear/radial gradients, specular glass rim, grounded drop shadows, and `standard`/`light`/`dark` appearance variants
- **Counts:** `532` canonical glyphs (`2660` variant files) + `40` dimensional application icons (`120` appearance files)

## Directory Layout

- `assets/icons/glyphs/<category>/<name>.svg` — canonical outline SVGs across 17 categories
- `assets/icons/applications/<category>/<name>.svg` — 40 layered `1024 × 1024` app icons
- `assets/icons/variants/{outline,filled,duotone,hierarchical,monochrome}/<name>.svg`
- `assets/icons/variants/{app-light,app-dark}/<name>.svg`
- `assets/icons/previews/*.png` — analytical SDF anti-aliased contact sheets & size checks
- `assets/icons/metadata/{catalog.json,missing-report.md,validation-report.json}`

## Rust API (`crates/dl-kit/src/icon_system.rs`)

```rust
use dl_kit::icon_system::{AppIconId, Appearance, DLAppIcon, DLIcon, DLIconCache, DLIconRenderer, IconColor, IconName, IconVariant};

let icon = DLIcon::new(IconName::Wifi)
    .size(24)
    .variant(IconVariant::Duotone)
    .color(IconColor::Accent);
DLIconRenderer::draw_icon(&mut canvas, (20, 20), &icon, &theme, &mut cache);

let app = DLAppIcon::new(AppIconId::Files)
    .size(64)
    .appearance(Appearance::Adaptive);
DLIconRenderer::draw_app_icon(&mut canvas, (80, 20), &app, &theme);
```

## Regenerating & Validating

```bash
python3 scripts/generate_icons.py
python3 scripts/validate-icons.py
```
