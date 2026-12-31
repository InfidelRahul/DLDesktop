# DLDesktop — Responsive Display Architecture & Retina Scaling

This document describes the single unified display, coordinate, scaling, and responsive layout architecture implemented across `dl-core`, `dl-design`, `dl-ui`, `dl-kit`, `dl-shell`, `dl-compositor`, and all first-party DLDesktop applications.

## 1. Canonical Design Reference

- **Reference:** `3840 × 2160` (4K UHD, `16:9`) — defined as `dl_core::CANONICAL_DESIGN_REFERENCE` (re-exported via `dl_design` and `dl_kit::sdk::layout`).
- **Role:** Design specification, visual proportions, reference screenshots, and regression baselines **only**.
- **Invariant:** `3840 × 2160` is never hardcoded as a runtime output size, universal logical coordinate space, or window size. All applications adapt to the actual logical bounds supplied by the compositor/window configure event.

## 2. Three Separated Concepts

| Concept | Type / Field | Purpose |
|---|---|---|
| **Logical layout coordinates** | `Size`, `Rect`, `Point`, `OutputInfo.logical_size` | Window dimensions, widget placement, spacing, typography, grid math, responsive breakpoints, touch targets. |
| **Physical display resolution** | `OutputInfo.physical_size`, Smithay `Mode.size` | Hardware modes, refresh rate, `glViewport`, Wayland SHM buffer dimensions, physical pixel seams. |
| **Rendering scale** | `scale_120: u32` (`1/120th` units, `60..=480`) | HiDPI/Retina text & icon sharpness, fractional scaling (`120=1.0×`, `150=1.25×`, `180=1.5×`, `210=1.75×`, `240=2.0×`, `300=2.5×`, `360=3.0×`, `420=3.5×`, `480=4.0×`). |

Single conversion helpers live in `crates/dl-core/src/geometry.rs`:
- `normalize_scale_120(scale_120, fallback_int_scale)`
- `scale_120_to_phys_u32` / `scale_120_to_phys_i32` / `scale_120_to_phys_f32`
- `scale_120_rect` (edge-rounded so adjacent surfaces share exact seams)
- `scale_120_damage_rect` (outward floor/ceil so damage never clips fractional edges)
- `phys_to_logical_f64`

## 3. Scale & Coordinate Ownership

```mermaid
flowchart LR
    Host["Platform Adapter (Linux DRM / Android Host)"] -->|"physical_size + refresh + safe_area"| Comp["dl-compositor (OutputInfo + DisplayTopology)"]
    Comp -->|"wp_fractional_scale_v1 (scale_120) + xdg_toplevel logical size"| Client["dl-ui::multi_window"]
    Client -->|"AppEvent logical coords + on_window_scale_120"| Kit["dl-kit (Environment + Painter)"]
    Comp -->|"OutputInfo.scale_120 (no ceil rounding)"| Shell["dl-shell (kit_view + SceneBuilder)"]
    Kit -->|"scale_120_rect + sf text/blur"| Canvas["Physical SHM Buffer + wp_viewport"]
    Shell -->|"scale_120_to_phys_u32"| ShellLayers["TopBar / Dock / Overlay Buffers"]
```

- **Compositor (`dl-compositor`)**: owns `OutputInfo`, `DisplayTopology`, `Mode.size` (strictly physical pixels), `Scale::Fractional`, and `wp_fractional_scale_v1` emission per surface owning output (`output_scale_120_for_surface`).
- **Client Wayland Host (`dl-ui::multi_window`)**: receives exact `PreferredScale` (`scale_120`, no `.ceil()` rounding when `wp_viewporter` is available), allocates exact `scale_120_to_phys_u32` SHM buffers, sets `wp_viewport.set_destination(logical_w, logical_h)` + `buffer_scale(1)`. When `wp_viewporter` is absent, falls back honestly to integer `buffer_scale` and passes that matching integer `scale_120` to the app so buffer pixels and toolkit scale never disagree.
- **Input Coordinates**: Wayland `wl_pointer` and `wl_touch` deliver surface-local logical coordinates; `multi_window.rs` forwards them unmodified to `AppEvent` / `UiEvent` (zero double-scaling).
- **Toolkit & Painter (`dl-design` / `dl-kit`)**: `DesignSystem`, `ResolvedTheme`, `KitTheme`, `Environment`, `WindowContent`, and `Painter` propagate exact `scale_120` alongside backward-compatible integer `scale`.

## 4. Centralized Responsive Layout Policy (`crates/dl-design/src/responsive.rs`)

One unified design system serves every aspect ratio via `DisplayClass` and `ResponsivePolicy`:

- **Display classes:** `CompactPortrait`, `LargePortrait`, `CompactLandscape`, `Standard16x9`, `Standard16x10`, `Ultrawide` (`>= 1.95:1`, e.g. `3168×1440`), `HighRes4K`.
- **Centralized breakpoints (`ResponsiveBreakpoints`):**
  - `SIDEBAR_DRAWER_MAX = 600` (collapsible sidebar drawer below `600px`)
  - `SPLIT_MIN = 600` (side-by-side split views)
  - `STATUS_CHIPS_MIN = 480`, `TOOLBAR_LABELS_MIN = 680`
  - `KIT_COMPACT_MAX = 520`, `KIT_MEDIUM_MAX = 820`, `EXPANDED_MIN = 1024`, `WIDE_MIN = 1280`
  - `LARGE_SIDEBAR_MIN = 1400` (`248px` sidebar)
  - `MAX_READABLE_CONTENT_W = 1360`, `ULTRAWIDE_MAX_CONTENT_W = 1560`
- **Ultrawide (`3168 × 1440`, `2.2:1`):** classified as `DisplayClass::Ultrawide`; caps readable content width and floating window width so cards/text do not stretch edge-to-edge, maintains proportional sidebars, and allows balanced multi-column grids.
- **HLG Scale Invariance:** blur radius, opacity, tint intensity, corner radii, and border widths remain defined in logical units inside `MaterialStyle` and multiply linearly by `scale_f32()` only at rasterization time, so visual glass weight never intensifies on higher-DPI displays.

## 5. Multi-Display Architecture

`dl_core::DisplayTopology` tracks positioned `OutputPlacement` entries with independent `OutputInfo` (`physical_size`, `logical_size`, `scale_120`, `safe_area`). `DlCompositorState` stores `output_topology` with `register_output`, `remove_output`, `output_scale_120_for_surface`, and `clamp_rect_to_output` preserving logical window size when relocating across displays.

## 6. Display Validation Matrix

Defined as `dl_design::VALIDATION_DISPLAY_MATRIX`:

| Target | Physical | Scale | Logical | Class |
|---|---|---|---|---|
| Canonical 4K 16:9 | `3840 × 2160` | `2.0×` (`240`) | `1920 × 1080` | `HighRes4K` |
| Ultrawide Device (2.2:1) | `3168 × 1440` | `2.0×` (`240`) | `1584 × 720` | `Ultrawide` |
| Adaptive 16:10 | `2560 × 1600` | `1.5×` (`180`) | `1707 × 1067` | `Standard16x10` |
| Standard Desktop FHD | `1920 × 1080` | `1.0×` (`120`) | `1920 × 1080` | `Standard16x9` |
| Smaller Landscape | `1600 × 900` | `1.0×` (`120`) | `1600 × 900` | `Standard16x9` |
| Large Portrait | `1440 × 2560` | `2.0×` (`240`) | `720 × 1280` | `LargePortrait` |
| Narrow Portrait | `1080 × 2400` | `2.0×` (`240`) | `540 × 1200` | `CompactPortrait` |

*(Plus `2376 × 1080` @ `1.5×` (`180`) → `1584 × 720` logical verified in `dl-core` and `dl-settings` unit tests.)*

## 7. Known Limitations & Live Validation Pending

- `dl-compositor` maintains a single active Smithay `Output` for single-display hosts; multi-output KMS/DRM connector creation and live multi-monitor UI configuration require physical multi-display hardware.
- Android-side host scaling, `ANativeWindow` surface density, and zero-copy interop remain owned strictly by the sibling `DroidLinux` repository (`ADR-0001`).
- Offline `TestHarness` matrix renders verify logical layout and true fractional physical-pixel rasterization via software `Canvas`; live GPU dual-pass frosted backdrop blur and compositor-to-client fractional `wp_fractional_scale_v1` presentation require live Wayland/hardware validation.
