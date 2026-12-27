# `dl-desktop` (`dl`) — Portable Custom Linux Desktop Environment

`dl` is the standalone, Rust-first, Wayland-native, portrait-first, Golden Gate-inspired desktop environment built for both compatible Android hosts (`../DL/`) and conventional Linux desktops (`DRM/KMS` + `libinput` + rootless `XWayland`).

## Workspace Layout

- `crates/dl-core/` — Pure-Rust capabilities, geometry, `WindowManager`, portrait-first floating `LayoutEngine`, and `DesignTokens` / `MaterialPolicy`.
- `crates/dl-ipc/` — Versioned, length-framed, bounded typed RPC codec (`DLIP` v4) for `dl-launcher.sock` (zero arbitrary shell execution on ordinary launch).
- `crates/dl-ui/` — Zero-dep premultiplied SDF rounded-rect canvas, pre-baked **Inter** / **Inter Display** / **JetBrains Mono** glyph atlases (runtime `/usr/share/dl/fonts/` with embedded fallback), Bootstrap Icons `1.13.2` atlas, and `wayland` app runner binding `wp_fractional_scale_manager_v1` + `wp_viewporter` (`wayland-client 0.31`).
- `crates/dl-shell/` — Portable pure-Rust shell state machine (Top Bar, Dock, floating window chrome with top-bar drag and left/right/bottom edge resize, Overview, Launcher, capability-gated Quick Settings, grouped Notifications), declarative `SceneBuilder`, and `SessionClient`.
- `crates/dl-compositor/` — Authoritative Smithay `0.7.1` Wayland server with physical `Mode.size`, `OutputInfo::differs_from()` (handles same-aspect `3168×1440 ↔ 2376×1080` live reconfiguration), `wp_fractional_scale_v1`, `wp_viewporter`, Smithay `DmabufState`/`DmabufHandler` (v4 feedback gated on live EGL probing), `dmabuf_android.rs` (`EGLImageKHR`, `AhbProducer` + `DLAH` v1 `ahb-bridge.sock` zero-copy `AHardwareBuffer` import, `EGL_ANDROID_native_fence_sync`), `SO_PEERCRED`, static `libxkbcommon.a` Android support, and native-resolution EGL/GLES2 presenter.
- `crates/dl-session/` — Guest session daemon (`dbus-daemon`, `pipewire`/`wireplumber`, XDG `.desktop` scanner, tracked app supervisor, atomic `power_action`, `0600` `SO_PEERCRED` `dl-launcher.sock` server).
- `crates/dl-platform-linux/` — Conventional Linux non-privileged host capability discovery (`DRM/KMS`, `libinput`, `XWayland`, `PipeWire`, `NetworkManager`, `BlueZ`, XDG config dirs).
- `apps/dl-files/` — Real Linux filesystem manager Wayland client (`org.dl.files`).
- `apps/dl-terminal/` — Real PTY (`posix_openpt`/`fork`/`exec`) Wayland terminal client (`org.dl.terminal`).
- `apps/dl-settings/` — Versioned atomic `~/.config/dl/appearance.toml` Wayland client (`org.dl.settings`).
- `apps/dl-monitor/` — Real `/proc` CPU/RAM/load/process Wayland monitor client (`org.dl.monitor`).
- `packaging/linux/` — Wayland session entry (`dl.desktop`), XDG `.desktop` manifests, and system fontconfig aliases (`60-dl-fonts.conf`).
- `packaging/debian/` — Modular `.deb` packaging (`dl-fonts`, `dl-session`, `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`) plus the `dl-desktop` metapackage with hard `Depends` on all core components.
- `scripts/bake-fonts.sh` — Reproducible FreeType2 baker (`scripts/bake-fonts.c`) producing the `Inter` and `JetBrains Mono` `.dlfa` atlases.
- `scripts/build-libxkbcommon-android.sh` — Reproducible static PIC `libxkbcommon.a` build for Android.
- `scripts/build-dl-session-linux.sh` — Full `glibc` (`aarch64-unknown-linux-gnu`) build script for guest `dl-session`.

## Implementation & Validation Status

| Component | Status | Evidence in this Termux `aarch64-linux-android` environment |
|---|---|---|
| `dl-core`, `dl-ipc`, `dl-ui`, `dl-shell`, `dl-platform-linux` | Implemented & host-tested | Unit tests + `clippy --all-targets` pass (0 warnings) |
| `dl-compositor` | Implemented & device-tested | Multi-client Wayland vertical slice, `ahb-bridge.sock` (`0600`, `SO_PEERCRED`) lifecycle test, and live Adreno 830 `AHardwareBuffer` zero-copy + `EGL_ANDROID_native_fence_sync` E2E (`rgba=(34,204,255,255)`, `release_fence=Some(true)`) pass; pure `glibc` guest 2D apps stay on `wl_shm` since they cannot link Bionic `libandroid.so` directly |
| `dl-session` | Implemented & socket-tested | Unit tests + live `0600` Unix-socket integration test pass; full `aarch64-unknown-linux-gnu` build requires a Linux/CI host with `rust-std` |
| `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor` | Implemented & E2E-tested | Unit tests (including live PTY shell capture in `dl-terminal`), `clippy` (0 warnings), `0x4000`-aligned release builds, and multi-process `apps_e2e` against `DlCompositorServer` pass |
| Interactive APK install, `DRM/KMS` + `XWayland` backend, guest Bionic Turnip/Zink `ahb-bridge.sock` producer, & 2nd distro | Pending CI / device | `../DL/android` `app-debug.apk` packages cleanly via Gradle 9.7.1; interactive device install, sustained GPU producer traffic & conventional Linux host validation remain |

## Building (Android ARM64 in Termux)

```bash
./scripts/build-libxkbcommon-android.sh
export DL_XKBCOMMON_LIB_DIR="$PWD/target/android-deps/lib"
cargo test --workspace --target aarch64-linux-android
cargo clippy --workspace --all-targets --target aarch64-linux-android
RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" cargo build --release --workspace --target aarch64-linux-android
```

## Building Guest `dl-session` (Full `glibc`, Linux/CI Host)

```bash
./scripts/build-dl-session-linux.sh
```
