# DLDesktop Subsystem Audit

**Repository:** `InfidelRahul/DLDesktop` (`main`)  
**Primary Baseline:** Debian 13 (Trixie), ARM64 (`aarch64-unknown-linux-gnu`)  
**License:** `MIT OR Apache-2.0`  
**Ownership Boundary:** Strict separation per [ADR-0001](ADR/0001-platform-ownership-separation.md) — zero Android SDK/NDK/Kotlin/`AHardwareBuffer` code in this repository.

## Status Key

- `COMPLETE AND VERIFIED` — implemented and exercised by passing automated tests and/or verified live build/execution in this environment.
- `IMPLEMENTED, VALIDATION PENDING` — implemented and compiled, awaiting physical hardware or interactive device verification.
- `PARTIALLY IMPLEMENTED` — core behavior works; specific documented sub-features remain incomplete.
- `DOCUMENTATION ONLY` — design/packaging specs exist without runtime code.
- `MISSING` — not yet implemented.
- `BROKEN` — known failing behavior.

## Subsystem Matrix

| Subsystem | Path | Status | Evidence | Remaining Work |
|---|---|---|---|---|
| Core geometry, windows, workspaces, HiDPI `scale_120`, `DisplayPreset`, `PresetTransaction`, `GestureArbiter`, Horizon Glass tokens | `crates/dl-core` | `COMPLETE AND VERIFIED` | Workspace unit tests (`3168×1440 → 1584×720 @ 240`, `2376×1080 → 1584×720 @ 180`, rollback, gesture arbitration) | Multi-monitor layout placement policies |
| Platform-neutral graphics contracts, 6 `MaterialClass` profiles, `RenderGraph`, `DamageTracker`, `RenderMetrics`, `ZeroCopyPathClass`, GLES2 shaders | `crates/dl-graphics` | `COMPLETE AND VERIFIED` | Unit tests covering `DirectZeroCopy`, `GpuImportNoCpuCopy`, `CpuCopy`, `Unsupported`, damage merging, shader validity | Multi-pass dual-kawase GPU blur shader binding on DRM backend |
| Typed `DLIP` v4 IPC framing | `crates/dl-ipc` | `COMPLETE AND VERIFIED` | Round-trip & bounds-check unit tests | None for v4 baseline |
| Zero-dep Canvas, Inter/JetBrains Mono/Bootstrap Icons 1.13.2 atlases, Wayland client runner | `crates/dl-ui` | `COMPLETE AND VERIFIED` | Unit tests + `dl-*` Debian ARM64 `glibc` builds; resize event coalescing | Full IME composition (`zwp_text_input_v3`) |
| Independent Rust UI toolkit & standalone sample | `crates/dl-kit`, `sdk/examples/dlkit-hello` | `PARTIALLY IMPLEMENTED` | Layout, theme, button/badge/list-row, `A11yNode`, and `dl-about` verified | Text fields/areas, grid layout, dialogs, popovers, clipboard, drag-and-drop |
| Smithay 0.7 multi-client Wayland compositor, `PresenterBackend`, `AuxLoopSetup`, `GestureArbiter`, `wl_output` v4, `wp_fractional_scale_v1`, `wp_viewporter` | `crates/dl-compositor` (lib) | `COMPLETE AND VERIFIED` | Protocol & E2E tests (window mapping, focus, resize, fractional scaling, `SO_PEERCRED`) | `wp_linux_drm_syncobj_manager_v1` for native DRM render nodes |
| Standalone `dl-compositor` CLI binary | `crates/dl-compositor/src/main.rs` | `COMPLETE AND VERIFIED` | CLI arg unit tests; `--print-caps` & `SIGINT`/`SIGTERM` self-pipe shutdown | Attach bare-metal DRM/KMS & libinput loop |
| Conventional Linux host probe & `LinuxDisplayService` atomic rollback | `crates/dl-platform-linux` | `COMPLETE AND VERIFIED` | Unit tests for minimal/full probes and persist/rollback | Runtime DBus bindings for NetworkManager/BlueZ/UPower |
| Native bare-metal DRM/KMS page-flipping, GBM scanout, `libinput`/`seatd` exclusive loop, XWayland launcher | `crates/dl-platform-linux`, `crates/dl-compositor` | `MISSING` | Discovery probes exist; no `DrmDevice` atomic commit or `libinput` dispatch loop | Implement Smithay `backend_drm`/`backend_gbm`/`backend_libinput` + TTY validation |
| Desktop shell (Dock, MenuBar, Overview, Launcher, Control Center, Notification Center, Horizon Glass pill controls) | `crates/dl-shell` | `COMPLETE AND VERIFIED` | Shell state/render unit tests; responsive portrait & landscape layout | Interactive live-device polish over new Horizon/Prism wallpapers |
| Session daemon & `.desktop` scanner (`$XDG_RUNTIME_DIR/dl`) | `crates/dl-session` | `COMPLETE AND VERIFIED` | Unit tests + Debian ARM64 `glibc` build | Live periodic rescan notification push |
| Files (`org.dl.files`) | `apps/dl-files` | `PARTIALLY IMPLEMENTED` | Directory listing, modes, hidden toggle, name/size sort, unique `New Folder`, two-tap safe `Delete` (file & empty dir) with unit tests | Copy, move, rename, search, previews, archives, trash, recursive delete |
| Terminal (`org.dl.terminal`) | `apps/dl-terminal` | `PARTIALLY IMPLEMENTED` | Real PTY shell session, scrollback, resize, keyboard input, `glibc` build | Tabs/multiple sessions, text selection, clipboard copy/paste |
| Settings (`org.dl.settings`) | `apps/dl-settings` | `COMPLETE AND VERIFIED` | Horizon Glass `760px`/`200px` rail, `$DL_DISPLAY_BRIDGE_DIR`, hardware mode requests, scale reset on mode switch | Network/Bluetooth/Power live controls on conventional Linux |
| System Monitor (`org.dl.monitor`) | `apps/dl-monitor` | `COMPLETE AND VERIFIED` | Real `/proc/stat`, `/proc/meminfo`, `/proc/net/dev` (non-loopback RX/TX), `statvfs("/")`, loadavg, uptime, process list + unit tests | Per-process CPU/RSS sorting & graphs |
| About & Licensing (`org.dl.about`) | `apps/dl-about` | `COMPLETE AND VERIFIED` | Real `/etc/os-release`, `/proc/cpuinfo`, `/proc/meminfo`, license toggle built on `dl-kit` | None for baseline |
| Original Horizon & Prism wallpapers | `assets/wallpapers` | `IMPLEMENTED, VALIDATION PENDING` | 4 original `1344×756` wallpapers committed with SHA-256 checksums in `legal/ASSET_PROVENANCE.md` | Verify image-generator commercial terms before public release |
| Debian `.deb` packaging (`arm64` `glibc`) | `packaging/debian` | `COMPLETE AND VERIFIED` | 9 `.deb`s built cleanly; `readelf` rejects Bionic `libc.so` | x86_64 `.deb` CI matrix & `dl-compositor` package entry |
| Secondary distros (Ubuntu, Fedora, Arch, openSUSE, Flatpak) | `packaging/{ubuntu,fedora,arch,opensuse,flatpak}` | `DOCUMENTATION ONLY` | Spec/manifest baselines present | Native build & test in distro containers |
| Compliance & SBOM automation | `scripts/compliance-check.sh`, `.github/workflows/ci.yml` | `COMPLETE AND VERIFIED` | Verifies zero Android leakage, clean-room branding, legal files, CycloneDX 1.5 SBOM | Run hosted GitHub Actions runner on Linux x86_64 |
| Hardware validation on DRM/KMS Linux & x86_64 | External hardware | `IMPLEMENTED, VALIDATION PENDING` | Only ARM64 Android Termux + Debian Trixie `proot` available locally | Boot on bare-metal Debian ARM64 & x86_64 laptops/tablets |
