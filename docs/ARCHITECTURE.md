# DLDesktop Architecture & Migration Inventory

**Primary Linux Baseline:** Debian 13 (Trixie), ARM64 & x86_64  
**License:** `MIT OR Apache-2.0`  
**Strict Ownership:** See [ADR-0001](ADR/0001-platform-ownership-separation.md). Zero Android code in `DLDesktop`; all Android host code resides in `DroidLinux` (`../DL`).

## Dependency Direction (Acyclic)

```text
dl-core  (geometry, window, workspace, display, gesture, capabilities, tokens)
  ├── dl-graphics  (MaterialClass, RenderGraph, DamageTracker, RenderMetrics, PresenterCaps, GLSL)
  ├── dl-ipc       (DLIP v4 binary framing)
  ├── dl-ui        (Canvas, FontAtlas, IconAtlas, WaylandApp runner)
  │     └── dl-kit (Widgets, Layout, Theme, A11yNode)
  ├── dl-platform-linux (LinuxHostProbe, LinuxDisplayService)
  ├── dl-shell     (Dock, MenuBar, Overview, Launcher, ControlCenter, Notifications)
  ├── dl-session   (XDG desktop scanner, app supervisor, dl-launcher.sock)
  └── dl-compositor (Smithay 0.7 Wayland server, PresenterBackend trait, default feature linux-egl)
        ▲
        └── External Host Adapters (e.g. DroidLinux `crates/dl-platform-android` implements PresenterBackend)
```

## KEEP / REFACTOR / REPLACE / VERIFY Inventory

| Component | Decision | Reason & Status |
|---|---|---|
| `crates/dl-core` | **KEEP & ENHANCE** | Added `GestureArbiter` & `PresetTransaction`; cleaned design naming. **Tested.** |
| `crates/dl-graphics` | **NEW (EXTRACTED)** | Real platform-neutral materials, render graph, damage tracker, metrics, shaders. **Tested.** |
| `crates/dl-kit` | **NEW (EXTRACTED)** | Independent Rust UI toolkit (`layout`, `theme`, `widgets`, `a11y`). **Tested.** |
| `crates/dl-ui` | **KEEP** | Zero-dep Canvas + Inter/JetBrains Mono/Bootstrap Icons atlases + Wayland client runner. **Tested.** |
| `crates/dl-ipc` | **KEEP** | Bounded length-framed `DLIP` v4 typed RPC. **Tested.** |
| `crates/dl-shell` | **KEEP & REFACTOR** | Replaced traffic-light clone dots with original Horizon Glass pill controls; touch/mouse/keyboard. **Tested.** |
| `crates/dl-compositor` | **REFACTOR** | Stripped Android files; added `PresenterBackend` + `AuxLoopSetup`; wired `GestureArbiter`; default `linux-egl`. **Tested (protocol + E2E).** |
| `crates/dl-platform-linux` | **KEEP & ENHANCE** | Added Polkit/portal/seat discovery and `LinuxDisplayService` rollback. **Tested.** |
| `crates/dl-session` | **REFACTOR** | Removed hardcoded `/run/android-bridge` default; uses `$XDG_RUNTIME_DIR/dl`. **Tested.** |
| `apps/dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor` | **KEEP & REFACTOR** | `dl-settings` uses `$DL_DISPLAY_BRIDGE_DIR` & Horizon Glass `760px`/`200px` rail; hardware modes only. **Tested.** |
| `apps/dl-about` | **NEW** | Real `/proc` + `/etc/os-release` + license summary app built on `dl-kit`. **Tested.** |
| `dmabuf_android.rs`, `renderer_android.rs`, Android scripts | **MIGRATED → `DroidLinux`** | Moved into `../DL/crates/dl-platform-android` & `../DL/scripts/`. **Live Adreno 830 verified.** |
| DRM/KMS + libinput + seatd + XWayland native loop | **VERIFY** | Requires bare-metal Linux TTY/DRM hardware (`IMPLEMENTED — HARDWARE VALIDATION PENDING`). |
| Ubuntu / Fedora / Arch / openSUSE / Flatpak packaging | **VERIFY** | Baseline definitions added under `packaging/`; dedicated distro CI validation pending. |
