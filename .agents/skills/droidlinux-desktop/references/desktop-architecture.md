# Desktop Architecture and Responsibility Boundaries

## Two-repository ownership & 16-member workspace

Per `docs/ADR/0001-platform-ownership-separation.md`, `DLDesktop` and sibling `DroidLinux` maintain strict **one-way** dependency direction (`DroidLinux -> DLDesktop`):

- **`DLDesktop` (16 Cargo workspace members: 10 library crates + 6 apps):**
  - Platform-independent shared crates: `dl-core`, `dl-graphics`, `dl-design`, `dl-ipc`, `dl-ui`, `dl-kit`, `dl-shell`.
  - Native Linux compositor, session daemon, and host adapter: `dl-compositor`, `dl-session`, `dl-platform-linux`.
  - First-party Wayland apps: `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `dl-edit`.
- **Sibling `DroidLinux` repository:**
  - Android/Kotlin/JNI/NDK host adapters (`dl-platform-android`, `android-jni`, `android/`), platform lifecycle, rootfs provisioning, and APK/AAB packaging.
  - Zero Android SDK, NDK, JNI, or runtime API symbols reside in `DLDesktop`.

## Acyclic dependency graph & enforced boundaries

Keep dependencies strictly acyclic:
`dl-core -> dl-graphics -> dl-design -> dl-kit -> dl-shell -> dl-compositor / apps/*`

Key ownership rules enforced by `scripts/check-architecture-boundaries.sh` (`rule-1` through `rule-12`):
- `dl-core` and `dl-graphics` remain independent of `dl-design`.
- Apps depend on the official `dl_kit::sdk` facade rather than internal `dl_design` or `dl_kit` modules (narrow documented exceptions apply only to `dl-terminal` ANSI/VT cell math and `dl-monitor` read-only GPU telemetry).
- Palettes live exclusively in `crates/dl-design/src/palette.rs`; canonical scales and `ComponentRecipes` live exclusively in `dl-design`.
- Preserve `dl-core::tokens` compatibility re-exports (`#[deprecated]`) until sibling `DroidLinux` migrates.
- Interactive non-container `Component` implementations in `dl-kit` own their accessibility via `fn semantics()`.

## Shared core

The shared Rust desktop core (`dl-core` plus platform-independent state in `dl-shell`) owns:
- stable window and workspace IDs;
- window lifecycle and state transitions;
- canonical geometry, `scale_120` HiDPI helpers, `DisplayTopology`, and constraints;
- focus, stacking and workspace policy;
- command/action model;
- dock and overview state;
- gesture interpretation/arbitration (`GestureArbiter`, `TouchGestureConfig`) after normalized input;
- layout adaptation based on available dimensions and capabilities;
- settings schema and persistence model.

It must never own:
- mobile Activity, View, or host-framework UI objects;
- JNI environment references;
- raw host touch/surface objects;
- distro-specific package-manager behavior;
- hard-coded guest filesystem paths;
- a specific Linux display manager.

## Shell versus compositor

The shell (`dl-shell`) is the desktop's visible control surface (Top Bar, Dock, Launcher, Overview, Quick Settings, Notifications, System Menu). The compositor/window manager (`dl-compositor`) is responsible for actual Wayland surfaces, stacking, input routing, output, and presentation. These may run in-process or over IPC, but the boundary must remain explicit.

Do not draw pretend windows over a single screenshot. A window in the desktop model must correspond to a real Wayland client surface or an explicitly documented shell-owned surface.

## Compositor strategy (Smithay `0.7` adopted)

`crates/dl-compositor` already adopts **Smithay `0.7`** with multi-client Wayland support (`xdg-shell`, `wlr-layer-shell`, `wp_fractional_scale_v1`, `wp_viewporter`, `zwp_linux_dmabuf_v1`, `SO_PEERCRED`, and `calloop` event loop).

When extending or evaluating compositor architecture:
1. Keep Smithay `0.7` as the single shared compositor codebase rather than writing a compositor from scratch without a documented gap analysis.
2. Keep native Linux `backend_egl` / `renderer_gl` behind the default Cargo feature `linux-egl` so Debian/Linux builds work out of the box, while external host adapters compile with `default-features = false` and inject their own presenter.
3. Verify real Wayland surface, protocol, and client compatibility semantics — never treat a thin display bridge or screenshot loop as a complete compositor.
4. Track any missing protocol/extension cost explicitly and prototype real client windows on both native Linux and external hosts before committing to structural changes.
5. Measure latency, rendering path, and maintenance cost continuously.

## Actual platform & capability contracts

Rather than inventing speculative traits everywhere, reuse `DLDesktop`'s real capability-oriented contracts (adding new traits only where multiple implementations or meaningful test doubles exist):

- **`dl_compositor::presenter::PresenterBackend`** (plus `PresenterFactory` and `AuxLoopSetup`, realizing ADR-0003's `CompositorHooks` design): thread-local presenter owned by the `calloop` compositor thread for attaching/detaching opaque native window handles, reporting `PresenterCaps`, `hardware_acceleration()`, `blur_supported()`, `ExtendedRenderMetrics`, `GpuDiagnosticsReport`, DMA-BUF formats, buffer destruction, and scene rendering.
- **`dl_graphics::backend::GpuBackendKind`**: explicit classification of active execution backends (`NativeLinux`, `HostDirectGpu`, `DirectKernelVulkan`, `VirtualizedVenus`, `VirtualizedGfxstream`, `SoftwareLavapipe`, `SoftwareLlvmpipe`, `SoftwareCpu`).
- **`dl_platform_linux::LinuxDisplayService`**: conventional Linux host display management with `OutputInfo`, display presets, and `PresetTransaction` rollback.
- **`dl_platform_linux::LinuxHostProbe`**: non-privileged runtime discovery of DRM/KMS, `libinput`, `XWayland`, `PipeWire`, `NetworkManager`, `BlueZ`, `Polkit`, XDG portals, and `seatd`/`logind`.
- **`dl-core` capability structs**: `PlatformCapabilities`, `DisplayCapabilities`, `GraphicsCapabilities`, `InputCapabilities`, `IntegrationCapabilities`, and `SystemCapabilities`.
- **`dl_platform_linux` security/session/service traits**: `AuthBackend`, `AccountsBackend`, `AuthorizationBackend`, and `SessionPowerBackend` for login, privilege, and power coordination.

Avoid turning every internal function into a trait.

## State and persistence

- Separate durable user preferences from transient session/window state.
- Version persisted data (e.g., `dl-settings` `CONFIG_VERSION`, `dl-edit` `DLDOCSTATE01`, atomic `dock-order.toml`).
- Make migrations transactional and reversible (`PresetTransaction` for display changes).
- Handle missing or corrupt state with a safe default and useful diagnostics.
- Do not persist native pointers, file descriptors, or compositor object IDs across process restart.
- Preserve window/workspace identity through orientation changes and surface recreation where possible.

## Failure and recovery

Model host disconnect, compositor crash, guest session exit, output loss, GPU reset, and app lifecycle as explicit states. Recovery must not leave stale windows, stale buffers, or phantom focus.
