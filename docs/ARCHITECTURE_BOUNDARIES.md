# DLDesktop & DroidLinux — Architecture, Ownership & Packaging Boundaries

**Repositories:**
- `InfidelRahul/DLDesktop` (`main`) — independent, portable Linux desktop environment
- `InfidelRahul/DroidLinux` (`main`) — Android host application & rootless Linux runtime

DroidLinux consumes `InfidelRahul/DLDesktop` directly from branch **`main`** (zero immutable `DLDESKTOP_REF` SHA pins). Dependency direction is strictly **one-way**: `DroidLinux` depends on `DLDesktop`, never the reverse.

## 1. Platform Ownership Matrix

| Responsibility | Owner | Location |
|---|---|---|
| Domain types, HiDPI `scale_120`, workspaces, `GestureArbiter`, low-level color/theme compat primitives | `DLDesktop` | `crates/dl-core` |
| Platform-neutral graphics contracts, `MaterialClass`/`MaterialConfig`/`MaterialStyle`/`FallbackMode`, `RenderGraph`, `DamageTracker`, `ZeroCopyPathClass`, GLES2 shaders | `DLDesktop` | `crates/dl-graphics` |
| Canonical design system: primitive palette, `SemanticColors`, `DesignSystem`, `ThemeResolver`, `ResolvedTheme`, typography, geometry, motion, density, `MaterialRole`, `ComponentRecipes` | `DLDesktop` | `crates/dl-design` |
| `DLIP v4` IPC framing | `DLDesktop` | `crates/dl-ipc` |
| Canvas, font/icon atlases, Wayland client runner, `wl_data_device` DnD, `TextShaper` (UAX #9 + UAX #29) | `DLDesktop` | `crates/dl-ui` |
| Official UI SDK (`dl_kit::sdk`), shared glass primitives (`GlassSurface`, `GlassCard`, `GlassPanel`, `FloatingSurface`, `ModalSurface`, `GlassPopover`, `DockSurface`), retained runtime, `DLDeclarative`, editor engine | `DLDesktop` | `crates/dl-kit` |
| Smithay 0.7 multi-client Wayland compositor, `PresenterBackend`, native DRM/KMS/GBM/`libinput`/`libseat`/`XWayland` | `DLDesktop` | `crates/dl-compositor` |
| Desktop shell (Top Bar, Dock, Launcher, Overview, Quick Settings, Notifications, System Menu, `ShellA11yNode`) | `DLDesktop` | `crates/dl-shell` |
| Session daemon & `.desktop` scanner | `DLDesktop` | `crates/dl-session` |
| Linux adapters (DBus-primary `AT-SPI2`, `Notifications`, `NetworkManager`, `BlueZ`, `UPower`, `PolicyKit1` + CLI fallbacks) | `DLDesktop` | `crates/dl-platform-linux` |
| First-party Wayland apps (`dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `dl-edit`) | `DLDesktop` | `apps/dl-*` |
| Android Activity/Service lifecycle, Gradle/APK packaging, permissions | `DroidLinux` | `android/` |
| Android `AccessibilityNodeProvider` (`ShellA11yProvider`), collision-safe virtual view IDs | `DroidLinux` | `DesktopActivity.kt`, `NativeBridge.kt` |
| Android JNI bridge (`libdesktop_host.so`) plugging `AndroidEglPresenter` into `DlCompositorServer` | `DroidLinux` | `crates/android-jni` |
| Android `ANativeWindow`, `AHardwareBuffer`, `EGLImage`, native fences (`ahb-bridge.sock`) | `DroidLinux` | `crates/dl-platform-android` |
| Rootless Linux syscall shim (`liblinuxshim.so`), `fakeroot-shm`, `logind-shim`, `gpu-host`, `host-probe` | `DroidLinux` | `crates/{shim-core,fakeroot-shm,logind-shim,gpu-host,host-probe}` |
| Rootfs provisioning & `dpkg` installation of guest `dl-*.deb` packages | `DroidLinux` | `RootfsManager.kt`, `DesktopService.kt` |

## 2. Linux Package Architecture (`packaging/debian/`)

DLDesktop packages target standard Linux FHS locations (`/usr/bin`, `/usr/share/applications`, `/usr/share/wayland-sessions`, `/usr/share/dl`, `/usr/share/icons`, `/etc/fonts/conf.d`) without Android dependencies or hardcoded Ubuntu-only paths:

| Debian Package | Contents | Required on Standalone Linux | Required in Android Guest Rootfs |
|---|---|---|---|
| `dl-fonts` (`all`) | Font atlases, `NOTICE.txt`, fontconfig rule | Yes | Yes |
| `dl-icons` (`all`) | Bootstrap Icons 1.13.2 + Horizon Glass SVG library | Yes | Yes |
| `dl-session` (`arm64`/`amd64`) | `/usr/bin/dl-session`, `dl.desktop` | Yes | Yes |
| `dl-compositor` (`arm64`/`amd64`) | `/usr/bin/dl-compositor`, `/usr/bin/dl-tty-session`, `dl-standalone.desktop` | Yes (via `Recommends` or explicit install) | No (hosted via Android `libdesktop_host.so`) |
| `dl-files` (`arm64`/`amd64`) | `/usr/bin/dl-files`, `org.dl.files.desktop` | Yes | Yes |
| `dl-terminal` (`arm64`/`amd64`) | `/usr/bin/dl-terminal`, `org.dl.terminal.desktop` | Yes | Yes |
| `dl-settings` (`arm64`/`amd64`) | `/usr/bin/dl-settings`, `org.dl.settings.desktop` | Yes | Yes |
| `dl-monitor` (`arm64`/`amd64`) | `/usr/bin/dl-monitor`, `org.dl.monitor.desktop` | Yes | Yes |
| `dl-about` (`arm64`/`amd64`) | `/usr/bin/dl-about`, `org.dl.about.desktop` | Yes | Yes |
| `dl-edit` (`arm64`/`amd64`) | `/usr/bin/dl-edit`, `org.dl.edit.desktop` | Yes | Yes |
| `dl-desktop` (`all`) | Metapackage depending on session, fonts, icons & all 6 apps; recommends `dl-compositor` | Yes | Yes |

### Provisioning Justification (Android Guest Rootfs)
- Android APKs cannot `apt-get` private first-party `.deb` packages offline on first boot, so `DroidLinux` bundles the verified Debian `arm64` `glibc` `.deb` archive set under `android/app/src/main/assets/dl/debs/` and installs them inside the guest rootfs via `dpkg -i --force-confdef --force-confold` (preserving user-modified `/etc/` configs and only writing `/etc/dl/debs-stamp` on exit code `0`).
- Zero Android native `.so` libraries (`libandroid.so`, `libdesktop_host.so`, `liblinuxshim.so`) are packaged inside Linux `.deb`s; `scripts/verify-deb-packages.sh` enforces this invariant and rejects Bionic `[libc.so]` ELFs.

## 3. Build-System Separation

- **Linux target (`DLDesktop`):** Requires zero Android SDK, NDK, or JNI. Verified via `cargo test --workspace`, `cargo check -p dl-compositor --features native-linux`, `packaging/debian/build-deb.sh`, and `scripts/verify-deb-packages.sh`.
- **Android target (`DroidLinux`):** Built via `NDK 29` (`aarch64-linux-android`) for `libdesktop_host.so` + `liblinuxshim.so` and `android/gradlew assembleDebug` for the APK. Reuses `../dl-desktop` directly via Cargo path dependencies on branch `main`.

## 4. SDK Separation Enforcement & Narrow Exceptions

`scripts/check-architecture-boundaries.sh` enforces 12 genuinely distinct automated rules (`rule-1` through `rule-12`, self-tested by `scripts/test-architecture-boundaries.sh` with 18 negative violation fixtures + 3 positive domain-exception fixtures):
- `rule-1`: Acyclic crate direction (`dl-core → dl-graphics → dl-design → dl-kit → dl-shell → dl-compositor / apps/*`).
- `rule-2`: Zero direct `dl_design` internal module imports from `apps/*`.
- `rule-3`: Zero hardcoded `ColorRgba::rgb/rgba` in shell or app UI.
- `rule-4`: Zero active `DesignTokens` references outside deprecated compat shims.
- `rule-5`: Zero duplicate `TypeScale`/`SpacingScale`/`RadiusScale`/`DensityMetrics`/`SemanticColors` outside `dl-design`.
- `rule-6`: Zero direct `fill_rounded_rect_gradient/shadow` outside `Painter`/`dl-ui`.
- `rule-7`: Zero reimplemented generic component structs outside `dl-kit`.
- `rule-8`: Zero raw `dl_ui::Canvas` in non-exempt apps.
- `rule-9`: Zero global `DesignSystem::default().resolve()` / `ThemeResolver::resolve(` inside apps or `scene.rs`.
- `rule-10`: Apps consume `dl_kit::sdk` facade (no legacy `KitTheme.tokens.<field>`, `dl_core::tokens`, `BootstrapIcon`, or raw `dl_ui::FontFace` outside `dl-terminal/src/render.rs`).
- `rule-11`: `ComponentRecipes` canonical ownership & active consumption (`crates/dl-kit/src/components/` must reference `.recipes`).
- `rule-12`: Deprecated immediate-mode `draw_*` widget helpers and `draw_bootstrap_compat` stay unused outside `dl-kit`.
- Documented narrow exceptions:
  - `crates/dl-core/src/{tokens,layout}.rs`, `crates/dl-design/src/system.rs::legacy_tokens`, `crates/dl-shell/src/state.rs::tokens`: `#[deprecated]` adapters retained strictly for sibling `DroidLinux` compatibility.
  - `apps/dl-terminal/src/{config,emulator,render}.rs`: intentional VT/ANSI/xterm 16/256/truecolor terminal palette math and monospace cell glyph rasterization (`dl_ui::FontFace` in `render.rs`, NOT window/tab/search/menu chrome).
  - `apps/dl-terminal/src/main.rs`: domain terminal pane/workspace rendering over active `painter.theme().resolved.colors` (ordinary header/tabs/search/menu chrome uses retained `DLKit` components + Horizon Glass `IconName`).
  - `apps/dl-monitor/Cargo.toml`: read-only `dl-graphics` dependency solely for `GpuDiagnosticsReport` telemetry.

## 5. Graphics & Zero-Copy Constraints

- Native Android GPU producers can share buffers through `dl-platform-android`'s `AHardwareBuffer` / `EGLImage` / native fence bridge (`ahb-bridge.sock`, `DLAH` v1).
- Ordinary `glibc` Linux guest apps (including `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `dl-edit`) cannot directly `dlopen` Bionic `libandroid.so`; they honestly use the functional **`wl_shm` CPU-copy path** (`ZeroCopyPathClass::CpuCopy`).
- Mali GPU hardware support remains unverified/stubbed (`mali_rw=false`); Adreno hardware validation is required before declaring Android graphics production-ready.
