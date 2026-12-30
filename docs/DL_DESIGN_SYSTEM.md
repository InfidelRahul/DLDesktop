# DL Design System (Horizon Glass)

**Canonical Owner:** `crates/dl-design/` (`palette`, `semantic`, `typography`, `geometry`, `motion`, `density`, `materials`, `recipes`, `system`).  
**Low-Level Rendering Owner:** `crates/dl-graphics/src/materials.rs` (`MaterialClass`, `MaterialConfig`, `MaterialStyle`, `FallbackMode`, `MaterialTransition`).  
**Compatibility Shims:** `crates/dl-core/src/tokens.rs` (`DesignTokens` marked `#[deprecated]`, kept solely for sibling `DroidLinux`), `crates/dl-kit/src/tokens.rs` (re-exports `dl-design`), `crates/dl-kit/src/theme.rs` (`KitTheme::from_resolved`, zero legacy `tokens` field).  
**Policy:** Strict clean-room visual identity (`legal/IP_POLICY.md`, `MIT OR Apache-2.0`).

## Canonical Configuration (`DesignSystem` & `ThemeResolver`)

- **Appearance & Accent:** `AppearancePreference::{Light, Dark, System}`, `AccentColor` (8 presets), `SemanticColors` (dot-addressable: `text.primary`, `surface.canvas`, `surface.card`, `border.subtle`, `status.error`, `interaction.focus`, etc.) separated from `NeutralPalette` / `StatusPalette`.
- **Accessibility & Density:** `high_contrast`, `reduce_motion`, `DensityMode::{PointerFirst, TouchFirst}`, HiDPI `scale` (`1×..=4×`), and `text_base_px`.
- **Typography:** `TypeScale`, `FontFamilyRole`, `FontWeight`, `TextStyle` backed by bundled **Inter** / **JetBrains Mono** `.dlfa` atlases plus `dl_ui::text_engine::TextShaper`.
- **Geometry, Motion & Recipes:** `SpacingScale`, `RadiusScale`, `BorderWidthScale`, `IconSizeScale`, `ControlHeightScale`, `ElevationToken`, `ZLayerTokens`, `MotionCurve`, `MotionSpec`, `SpringSpec`, and `ComponentRecipes`.

## Shared Horizon Glass Material System

`dl_design::MaterialRole::{Canvas, Card, Panel, Floating, Modal, Popover, Dock, Sidebar, Notification, TopBar, Frosted, Translucent}` maps to `dl_graphics::MaterialClass` and resolves through `MaterialStyle::resolve_config()` with centralized `FallbackMode::{None, TranslucentNoBlur, SolidHighContrast, SolidSoftware}`.

Reusable SDK surface primitives (`dl_kit::components::glass::*`): `GlassSurface`, `GlassCard`, `GlassPanel`, `FloatingSurface`, `ModalSurface`, `GlassPopover`, and `DockSurface` — all built on one `paint_glass_recipe()` / `Painter::draw_material_style()` path.
