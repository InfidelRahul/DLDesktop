# Visual System and Interaction Language

## Direction

**DLDesktop** uses the original **Horizon Glass** / **Horizon Luminous Glass (HLG)** design language (per `docs/ADR/0002-clean-room-design-language.md` and `legal/TRADEMARK_POLICY.md`). Pursue calm hierarchy, spatial clarity, depth, and material refinement with a strictly original visual identity — never copying proprietary third-party icons, window control silhouettes, trademarks, or exact UI artwork.

## Principles

- Clear hierarchy before decoration.
- Desktop workspace remains visually primary.
- Surfaces communicate grouping, elevation, and interaction (`MaterialClass`).
- Translucency and optical tint opacity (`0–100%`, independent of blur `0–100%`) must preserve readable contrast over arbitrary wallpapers and windows.
- Use restrained blur, subtle crystal highlights, and depth rather than thick borders everywhere.
- Motion should communicate state change and spatial continuity (`Transaction`, `TransitionSpec`).
- Adaptive light/dark themes (`HlgTheme`, `ThemeRegistry`, live `ThemeRuntime`) must preserve semantic color meaning.
- Respect reduced-motion, reduced-effects, and accessibility settings.

## Design tokens, Colour System v1.0 & `ComponentRecipes`

Centralize all visual definitions in **`crates/dl-design`** and consume them through **`dl_kit::sdk`** and `Environment`/active `ResolvedTheme`:
- **DLDesign Colour System v1.0** (`PALETTE_VERSION = "1.0.0"`, `DlColorId`, `DlPaletteV1`, `SurfaceStack`, `APPROVED_PAIRINGS`, `FocusRingColours::V1`, `StatusPalette`, `accent_swatch`, pure opaque text foreground policy via `resolve_foreground*`).
- Typography scale and weights backed exclusively by open-source bundled fonts (**Inter 4.1**, **JetBrains Mono 2.304**) and icons (**Bootstrap Icons 1.13.2** + Horizon Glass SVG library), tracked in `legal/ASSET_PROVENANCE.md`.
- Spacing scale, corner radii, density metrics, elevation/shadow levels, material opacity/blur levels, semantic status colors, and animation duration/easing.
- Canonical **`ComponentRecipes`** consumed directly inside `DLKit` components (`rule-7` in `scripts/check-architecture-boundaries.sh`).

Do not:
- hardcode `ColorRgba::rgb/rgba` outside `crates/dl-design/src/palette.rs` (only scoped VT/ANSI palette math in `apps/dl-terminal/src/{config,emulator,render}.rs` is exempt);
- call `fill_rounded_rect_gradient` / `fill_rounded_rect_shadow` directly in shell or app code;
- resolve `DesignSystem::default().resolve()` globally in apps or shell scene;
- let an external host theme become the source of truth for desktop styling.

## Materials (`MaterialClass`)

`dl-graphics` implements 6 core Horizon Glass material concepts (`Clear`, `Frosted`, `Elevated`, `Floating`, `Modal`, `SolidFallback`) expanded into **12 `MaterialClass` presets**: `Base`, `Clear`, `Frosted`, `Translucent`, `Elevated`, `Floating`, `Modal`, `Dock`, `Sidebar`, `Popover`, `Notification`, and `SolidFallback`.

## Portrait and landscape

Portrait is a designed workspace, not a compressed landscape layout:
- use space intentionally for Dock, windows, and Overview;
- maintain visible desktop context;
- keep the Dock recognizably a desktop `GlassDock` (identical styling and upright icons across `Bottom`/`Left`/`Right`);
- use compact original pill window controls (`Minimize`, `Maximize`, `Close`) and accessible resize affordances.

Landscape expands the same model:
- preserve active window and workspace;
- increase available window area;
- adapt Dock placement and panel density;
- do not reset layout or change visual identity.

## Accessibility

- Use **WCAG 2.2** luminance and alpha-compositing helpers (`0.04045` transfer, `resolve_foreground*`, `SurfaceRemediation`) to guard contrast for text and essential controls (without claiming full WCAG 2.2 conformance before physical-device live-wallpaper validation).
- Support scalable text (`scale_120`), keyboard navigation, two-colour focus ring (`FocusRingColours::V1`), and screen-reader labels via `fn semantics()` returning `A11yNode` on interactive `DLKit` components (bridged to AT-SPI2 on Linux via `dl-platform-linux`).
- Never communicate status by color alone.
- Make touch targets large enough for phone use (`ScrollContainerComponent::child_measure_constraints` retains natural touch heights).
- Provide visible focus and pressed states, and ensure blur/transparency do not impair legibility.

## Performance & visual verification

- Prefer cached/backdrop reuse over repeated expensive blur passes.
- Scale effects down based on `GpuBackendKind`, memory pressure, and thermal state via centralized `FallbackMode`.
- Keep animations interruptible and avoid long blocking transitions; provide a reduced-effects mode (`SolidFallback`).
- For UI, theme, or `Painter` changes, regenerate `cargo run --manifest-path sdk/examples/dl-gallery/Cargo.toml` and visually inspect the relevant `target/gallery-baselines/*.png` outputs.
