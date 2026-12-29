# DL Design System (Horizon Glass)

**Owners:** `crates/dl-core/src/tokens.rs`, `crates/dl-graphics/src/materials.rs`, `crates/dl-kit/src/tokens.rs`, `crates/dl-kit/src/theme.rs`.  
**Policy:** Strict clean-room visual identity (`legal/IP_POLICY.md`, `MIT OR Apache-2.0`).

## Tokens

- **Appearance & Accent:** `ThemeMode::{Dark, Light}`, `AccentColor` palette with `on_color()` WCAG-aware contrast ink.
- **Typography:** `TypeScale` backed by bundled **Inter** (`SIL OFL-1.1 / Apache-2.0`) and **JetBrains Mono** (`Apache-2.0`) `.dlfa` atlases (ASCII `0x20..=0x7E`; non-ASCII shaping awaits `rustybuzz`/`cosmic-text`).
- **Geometry & Spacing:** `RadiusScale`, `SpacingScale`, `InsetsPx`, `ElevationToken`.
- **Motion:** `MotionCurve`, `MotionSpec`, `SpringSpec` with automatic collapse when `Environment::reduce_motion` is enabled.
- **Touch & Density:** `Environment::min_hit_target()` enforces `>=44px` hit targets in touch-first mode and crisp desktop sizing otherwise; `scale` drives HiDPI rendering across `1×..=4×`.

## Material System (`dl-graphics`)

`MaterialClass::{Clear, Frosted, Elevated, Floating, Modal, SolidFallback}` resolves through `MaterialPolicy` so translucent glass degrades gracefully to readable opaque surfaces when blur/transparency is disabled or unsupported by the active GPU backend.
