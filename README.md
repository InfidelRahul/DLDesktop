# DLDesktop (`dl`) — Independent Touch-First Linux Desktop Environment

`DLDesktop` (`dl`) is an independent, Rust-first, Wayland-native, touch-first Linux desktop environment built on the original **Horizon Glass** design language and **DLKit** UI toolkit, with **Debian** (ARM64 & x86_64) as the primary Linux development and packaging baseline.

Zero Android application code, SDK/NDK dependencies, or proprietary third-party assets live in this repository. External host integrations (such as `DroidLinux` for Android-hosted Linux) plug in strictly through `dl-compositor`'s platform-neutral `PresenterBackend` contract ([ADR-0001](docs/ADR/0001-platform-ownership-separation.md)).

## Workspace Crates

- `crates/dl-core/` — Platform-independent geometry, window/workspace model, display presets & `PresetTransaction`, `GestureArbiter`, capabilities, and Horizon Glass design tokens.
- `crates/dl-graphics/` — Platform-neutral `MaterialClass` engine (`Clear`, `Frosted`, `Elevated`, `Floating`, `Modal`, `SolidFallback`), `RenderGraph`, `DamageTracker`, `RenderMetrics`, `PresenterCaps`, `SyncFence`, and original GLSL shaders.
- `crates/dl-ipc/` — Bounded length-framed typed RPC codec (`DLIP` v4).
- `crates/dl-ui/` — Low-level SDF canvas, pre-baked **Inter** / **JetBrains Mono** glyph atlases, **Bootstrap Icons 1.13.2** atlas, and optional `wayland` single-window & multi-window (`multi_window`) client loops.
- `crates/dl-kit/` — Independent touch-first Rust UI toolkit (`runtime`, `compose`, `session`, `editor`, `components`, `layout`, `tokens`, `a11y`).
- `crates/dl-compositor/` — Smithay `0.7` Wayland server with `PresenterBackend` + `AuxLoopSetup` hooks, `GestureArbiter`, fractional scaling, `wp_viewporter`, `zwp_linux_dmabuf_v1`, and default `linux-egl` feature.
- `crates/dl-platform-linux/` — Non-privileged Linux host probe (DRM/KMS, libinput, XWayland, PipeWire, NetworkManager, BlueZ, Polkit, XDG portals, seatd/logind) and `LinuxDisplayService` with rollback.
- `crates/dl-shell/` — Portable shell state machine & Horizon Glass scene builder (original rounded-square pill window controls, slim global bar, floating dock, overview, launcher, control center, notifications).
- `crates/dl-session/` — Guest session daemon (`dbus-daemon`, `pipewire`, XDG `.desktop` scanner, tracked launcher on `$XDG_RUNTIME_DIR/dl/dl-launcher.sock`).
- `apps/dl-files/`, `apps/dl-terminal/`, `apps/dl-settings/`, `apps/dl-monitor/`, `apps/dl-about/`, `apps/dl-edit/` — Real first-party Wayland applications.
- `sdk/examples/` — 9 standalone examples built exclusively on `dl-kit`.

## Licensing & Compliance

Dual-licensed under `MIT OR Apache-2.0`. See [legal/IP_POLICY.md](legal/IP_POLICY.md), [legal/ASSET_PROVENANCE.md](legal/ASSET_PROVENANCE.md), and [deny.toml](deny.toml).

```bash
./scripts/compliance-check.sh --sbom
```

## Build & Test

```bash
# Compliance & SBOM
./scripts/compliance-check.sh --sbom

# Full Linux workspace (Debian baseline — zero Android SDK/NDK required)
cargo test --workspace
cargo check -p dl-compositor --features native-linux
cargo build --release --workspace
./packaging/debian/build-deb.sh --arch arm64 --bin-dir target/release --with-compositor
./scripts/verify-deb-packages.sh target/deb
```

See [docs/ARCHITECTURE_BOUNDARIES.md](docs/ARCHITECTURE_BOUNDARIES.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and [docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) for ownership boundaries, Debian packaging, and honest validation status.
