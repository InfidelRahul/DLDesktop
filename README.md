# `dl` Desktop Environment

Portable, Rust-first, Wayland-native, portrait-first Linux desktop environment designed to run on both:
- compatible Android-hosted Hybrid Linux runtimes (`../DL/`), and
- conventional Linux computers (`DRM/KMS` + `libinput` + `XWayland`).

## Workspace Layout

- `crates/dl-core` — Pure Rust, zero-dependency core: `PlatformCapabilities`, logical geometry, Golden Gate-inspired `DesignTokens`, event-driven `WindowManager`, and portrait-first floating `LayoutEngine`.
- `crates/dl-ipc` — Versioned, length-framed, bounded typed RPC codec for `dl-launcher.sock` (zero arbitrary shell execution on launcher calls).

Planned next crates (added strictly as each vertical slice lands):
- `crates/dl-compositor` — Multi-client Wayland compositor (pending Smithay Android spike).
- `crates/dl-session` — Guest session daemon run from `/run/android-bridge/` with zero rootfs modifications.
- `crates/dl-shell` — Workspace, Top Bar, Dock, floating chrome, Overview, Launcher, Quick Settings, Notifications.
- `apps/` — `dl-terminal`, `dl-files`, `dl-settings`, `dl-monitor` (real Linux Wayland clients).

## Build & Test

```bash
cargo test --workspace
```
