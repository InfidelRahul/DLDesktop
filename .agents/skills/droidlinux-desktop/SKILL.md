---
name: droidlinux-desktop
description: Product and engineering skill for DLDesktop — the portable Rust-first Linux desktop environment built on Horizon Glass, DLKit, and Smithay 0.7 Wayland composition, with strict two-repo separation from DroidLinux.
---

# DLDesktop

## Product definition

Build a genuine, portable Linux desktop environment named **DLDesktop** (formerly sketched as "DroidLinux Desktop"). It pursues refined visual clarity, depth, and spatial hierarchy with its own original **Horizon Glass** / **Horizon Luminous Glass (HLG)** identity and interaction design — free of proprietary third-party trademarks, icons, or copied UI layouts.

It is not:
- a mobile launcher;
- a phone home-screen skin;
- a screenshot or remote-desktop mockup;
- a fake window manager that draws rectangles around one guest desktop image;
- a theme on top of an existing desktop pretending to be a new environment.

It is:
- a real desktop workspace;
- a manager of genuine Wayland client windows;
- a touch-first, portrait-first smartphone desktop;
- usable with keyboard, mouse, trackpad, stylus and touch;
- portable across conventional Linux computers (native host via `dl-platform-linux`) and compatible Android-hosted Linux environments (via the sibling `DroidLinux` host repository);
- built in Rust with a shared, platform-independent desktop core.

## Non-negotiable UX identity

- The desktop workspace remains the product in both orientations.
- Portrait is the primary smartphone layout, not a temporary narrow version of a landscape PC desktop.
- Landscape expands the same workspace and preserves windows, workspaces, selection, dock state and user context.
- Rotation changes layout and available space, not the desktop's identity or state.
- Use **Horizon Glass** / **Horizon Luminous Glass (HLG)** surfaces selectively: translucency, depth, layered materials and restrained blur. Prioritize legibility, contrast and performance.
- Provide adaptive light and dark appearance.
- Use genuine floating windows with move, resize, focus, minimize, maximize/restore, close, snap/tiling and stacking semantics, featuring original rounded-square pill window controls (`Minimize`, `Maximize`, `Close`).
- Provide a floating Dock (`Bottom`/`Left`/`Right` with identical styling), Overview, workspaces and window switcher as coherent parts of the desktop model.
- Touch targets, gestures and edge handling must be designed for phone ergonomics.
- Desktop semantics must remain available when keyboard/mouse are connected.

## Two-repository platform ownership & workspace layout

Per `docs/ADR/0001-platform-ownership-separation.md`, dependency direction is strictly one-way (`DroidLinux -> DLDesktop`):

- **`DLDesktop` (this repository — 16 Cargo workspace members: 10 library crates + 6 apps):**
  - Platform-independent desktop crates: `dl-core`, `dl-graphics`, `dl-design`, `dl-ipc`, `dl-ui`, `dl-kit`, `dl-shell`.
  - Native Linux compositor, session daemon, and host adapter: `dl-compositor`, `dl-session`, `dl-platform-linux`.
  - First-party Wayland applications: `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `dl-edit`.
- **Sibling `DroidLinux` repository (all host-specific mobile integration):**
  - Android/Kotlin/JNI/NDK host adapters (`dl-platform-android`, `android-jni`, `android/`), lifecycle, platform surface/input/clipboard/SAF/permission wiring, and APK packaging.
  - Zero Android SDK, NDK, JNI, or runtime API symbols belong anywhere in `DLDesktop`.

Maintain the strict acyclic dependency graph:
`dl-core -> dl-graphics -> dl-design -> dl-kit -> dl-shell -> dl-compositor / apps/*`.
Keep `dl-core` and `dl-graphics` independent of `dl-design`, and preserve `dl-core::tokens` compatibility re-exports only until sibling `DroidLinux` migrates.

## Rust-first implementation

Rust owns the shared desktop core and desktop behavior across hosts:
- desktop state, workspace model, and window-management policy;
- focus, stacking rules, layout, geometry, and `scale_120` HiDPI helpers;
- gesture recognition/arbitration (`GestureArbiter`) and state;
- animation, transition model, and shell component state;
- Wayland compositor logic in `dl-compositor` (Smithay `0.7`) and platform-neutral capability contracts (`PresenterBackend`, `GpuBackendKind`, `LinuxDisplayService`).

Host adapters (native Linux in `dl-platform-linux`; Android/Kotlin/JNI in sibling `DroidLinux`) own only framework lifecycle, host surface, native input delivery, clipboard, file access, audio, notifications, and permission APIs. Do not duplicate desktop behavior in Kotlin and Rust.

## Architecture principles

1. Separate desktop shell, window manager, compositor and host adapter responsibilities.
2. Share the Rust desktop core across native Linux and sibling `DroidLinux` hosts with one-way dependency (`DroidLinux -> DLDesktop`).
3. Keep guest distribution independent (Debian ARM64/x86_64 is the primary dev/packaging baseline, not a hardcoded runtime assumption).
4. Use actual Wayland client surfaces and protocol semantics.
5. Keep host platform APIs outside `DLDesktop` and outside the shared desktop core.
6. Keep Smithay `0.7` in `crates/dl-compositor` behind `PresenterBackend` and `AuxLoopSetup` (realizing ADR-0003's `CompositorHooks` design) instead of writing a compositor from scratch without a documented gap analysis.
7. Prefer existing stable Wayland protocols and libraries (`xdg-shell`, `wlr-layer-shell`, `wp_fractional_scale_v1`, `wp_viewporter`, `zwp_linux_dmabuf_v1`, `wl_data_device`) when they satisfy product needs.
8. Do not couple the entire desktop to GNOME, Ubuntu, Android or one device.
9. Keep rendering backends replaceable behind `PresenterBackend` and `GpuBackendKind` (default `linux-egl` feature vs `default-features = false` for external host adapters).
10. Preserve session state across orientation changes and surface recreation.

## Layer model & reference guides

- **Desktop model/core (`dl-core`):** windows, workspaces, focus, geometry, policy, commands, `GestureArbiter`, settings and state transitions.
- **Graphics & design (`dl-graphics`, `dl-design`):** `MaterialClass` (6 core concepts, 12 presets), `FallbackMode`, `RenderGraph`, `DamageTracker`, `GpuBackendKind`, **DLDesign Colour System v1.0**, and canonical `ComponentRecipes`.
- **UI toolkit & shell (`dl-ui`, `dl-kit`, `dl-shell`):** canvas/glyph/icon atlases, Wayland client loops, `dl_kit::sdk` public facade, retained components with `fn semantics()`, Top Bar, Dock, Overview, Launcher, Quick Settings, Notifications, and System Menu.
- **Compositor & session (`dl-compositor`, `dl-session`):** Smithay `0.7` multi-client Wayland server (`PresenterBackend`, `AuxLoopSetup`), `SO_PEERCRED`, configure/ack, buffer lifecycle, output/seat/input, and `.desktop` launcher daemon.
- **Host adapters:** `dl-platform-linux` (`LinuxDisplayService`, `LinuxHostProbe`, auth/power/DBus adapters) in `DLDesktop`; `dl-platform-android`, `android-jni`, and `android/` strictly in sibling `DroidLinux`.
- **Guest apps (`apps/dl-*`):** 6 genuine Wayland applications (`dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `dl-edit`) consuming `dl_kit::sdk`.

Read the focused reference guides as needed:
- [references/desktop-architecture.md](./references/desktop-architecture.md) — ownership boundaries, 16-member workspace graph, Smithay `0.7` strategy, actual contracts, persistence, and recovery.
- [references/compositor-rendering.md](./references/compositor-rendering.md) — real Wayland surfaces, `PresenterBackend`, `GpuBackendKind`, honest `wl_shm` CPU-copy semantics, frame pacing, and HLG effects.
- [references/window-management-input.md](./references/window-management-input.md) — window model, geometry, `GestureArbiter`, touch/pointer/keyboard, `DLKit` layout rules (`StackComponent::specs`, `ScrollContainerComponent::child_measure_constraints`), and focus/stacking.
- [references/visual-system.md](./references/visual-system.md) — Horizon Glass / HLG language, **DLDesign Colour System v1.0**, `ComponentRecipes`, `MaterialClass`, accessibility (`fn semantics()`), and `dl-gallery` PNG verification.
- [references/portability.md](./references/portability.md) — native Linux vs sibling `DroidLinux` separation, capability probing, guest independence, and explicit fallbacks.
- [references/desktop-validation.md](./references/desktop-validation.md) — acceptance matrices, automated boundary/compliance checks, `dl-gallery` baselines, `wl_shm` caveats, and status labels matching `docs/IMPLEMENTATION_STATUS.md`.

## Window management requirements

- Every window has stable identity, app/title metadata, surface role, geometry, state, workspace, z-order and focus state.
- Window lifecycle is event-driven and robust to client disconnect.
- Configure/ack semantics must be honored.
- Focus changes must be deterministic and accessible (`fn semantics()` on interactive `DLKit` components).
- Window movement/resizing must support touch and pointer without breaking client input.
- Multi-touch gestures must not steal events from text fields, scroll views or guest apps unexpectedly.
- Workspaces must preserve their own window sets and state.
- Overview is a real interaction mode over actual windows, not a static thumbnail-only feature.
- Minimize, maximize, close and restore must map to real window state and protocol behavior.

## Visual system & DLKit layout rules

- Centralize all palettes in `crates/dl-design/src/palette.rs` and consume **DLDesign Colour System v1.0** + `ComponentRecipes` via `dl_kit::sdk`. Never hardcode `ColorRgba::rgb(` or direct `fill_rounded_rect_gradient`/`fill_rounded_rect_shadow` calls in shell or migrated app UI code.
- Respect `DLKit` layout invariants: size `StackComponent` children via `.specs(...)` (`LengthSpec`), preserve natural touch heights in `ScrollContainerComponent` via `Component::child_measure_constraints`, and mount `DialogComponent` overlays in a viewport-level `z_stack` rather than inside a scroll container.
- Keep blur/translucency selective so text contrast, legibility, and frame pacing never regress; design empty, loading, error, disconnected, low-memory and reduced-effects states.
- Ship exclusively original identity and open-source bundled assets (`Inter 4.1`, `JetBrains Mono 2.304`, `Bootstrap Icons 1.13.2`).

## Performance and rendering

- Measure frame pacing, input-to-photon latency, memory and power on real devices.
- Avoid unnecessary CPU/GPU copies and full-scene redraws; keep `wl_shm` CPU-copy reporting honest (`ZeroCopyPathClass::CpuCopy`) even when a host supports GPU buffer import.
- Keep blur, shadows and live thumbnails adaptive to GPU capability and thermal state.
- Maintain responsive input when rendering is busy, and handle output resize, rotation, DPI/scale and external displays without stale buffers.
- Hardware acceleration must be demonstrated on target hardware, not inferred from a GPU crate or DMA-BUF protocol.

## Delivery process

1. Audit the current implementation against `docs/IMPLEMENTATION_STATUS.md` and identify what is real versus pending validation.
2. Define a vertical slice: one genuine client window, focus, move/resize, close and resize/rotation behavior.
3. Add protocol-level and model-level tests before adding visual complexity.
4. Build shell components incrementally on `dl_kit::sdk` and `ComponentRecipes` over the same window model.
5. Run `./scripts/check-architecture-boundaries.sh`, `./scripts/compliance-check.sh`, and regenerate/inspect `dl-gallery` `target/gallery-baselines/*.png` for UI/theme/`Painter` changes.
6. Validate portrait and landscape on real target hardware.
7. Validate conventional Linux separately via `dl-platform-linux` / `native-linux`.
8. Profile before adding expensive effects, and update `docs/IMPLEMENTATION_STATUS.md` with honest separate validation and hardware-validation statuses.

A visually convincing mockup is not a completed desktop. A real desktop must manage actual clients, surfaces, input, focus, lifecycle and output changes.
