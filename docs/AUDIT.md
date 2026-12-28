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
| Independent Rust UI toolkit & standalone sample | `crates/dl-kit`, `sdk/examples/dlkit-hello` | `PARTIALLY IMPLEMENTED` | 18 modular subsystems (`tokens`, `layout`, `focus`, `a11y`, `controls`, `inputs`, `surfaces`, `overlays`, `navigation`, `icons`, `data`, `feedback`, `gestures`, `media`, `settings`, `window_kit`, `system_ui`, `widgets`), `6/6` unit+integration tests & `dl-about` passing; full spec in [DLKIT_COMPONENTS.md](DLKIT_COMPONENTS.md) | IME (`zwp_text_input_v3`), AT-SPI2 bridge, Wayland clipboard/DnD, rich-text/PDF/video engines, dedicated skip/pause & battery-charging glyphs |
| Smithay 0.7 multi-client Wayland compositor, `PresenterBackend`, `AuxLoopSetup`, `GestureArbiter`, `wl_output` v4, `wp_fractional_scale_v1`, `wp_viewporter` | `crates/dl-compositor` (lib) | `COMPLETE AND VERIFIED` | Protocol & E2E tests (window mapping, focus, resize, fractional scaling, `SO_PEERCRED`) | `wp_linux_drm_syncobj_manager_v1` for native DRM render nodes |
| Standalone `dl-compositor` CLI binary & TTY wrapper | `crates/dl-compositor/src/main.rs`, `packaging/linux/session/dl-tty-session` | `COMPLETE AND VERIFIED` | CLI arg unit tests; `--print-caps`, `--native-tty`, `SIGINT`/`SIGTERM` self-pipe shutdown; Debian ARM64 `glibc` build verified with both `--no-default-features` and `--features native-linux` | Physical DRM/KMS TTY boot verification |
| Conventional Linux host probe, DRM `sysfs` connector discovery, `evdev` capability bitmask probing, XWayland planner, `RestartBackoff` & `LinuxDisplayService` atomic rollback | `crates/dl-platform-linux` | `COMPLETE AND VERIFIED` | Unit tests verify static probe never fabricates `hw_accel`/`dmabuf_import`/`explicit_sync`/`blur`/`touch` from bare `/dev/dri/card*` or `/dev/input/event*`; checks `connected_connectors >= 2` and `ABS_MT_POSITION_X`/`BTN_TOUCH`/`BTN_TOOL_PEN` bitmasks | Runtime DBus bindings for NetworkManager/BlueZ/UPower |
| Native bare-metal DRM/KMS + GBM + `libinput` + `libseat` + `udev` + rootless `XWayland` backend (`--features native-linux`) | `crates/dl-compositor/src/native_linux.rs` | `IMPLEMENTED, VALIDATION PENDING` | Full release compile & link verified on real Debian 13 (Trixie) ARM64 against `libdrm-dev`, `libgbm-dev`, `libinput-dev`, `libseat-dev`, `libudev-dev`, `libegl-dev`, `libgles-dev`, `libxkbcommon-dev` (Smithay 0.7.1 `LibSeatSession`, `UdevBackend`, `DrmDevice`/`DrmCompositor`, `GbmAllocator`, `GbmFramebufferExporter`, `LibinputInputBackend`, `XWayland`) | Physical DRM/KMS hardware boot, atomic modeset flip, hotplug, VT switch, and `Xwayland` runtime validation |
| Desktop shell (Dock, MenuBar, Overview, Launcher, Control Center, Notification Center, Horizon Glass pill controls) | `crates/dl-shell` | `COMPLETE AND VERIFIED` | Shell state/render unit tests; responsive portrait & landscape layout | Interactive live-device polish over new Horizon/Prism wallpapers |
| Session daemon & `.desktop` scanner (`$XDG_RUNTIME_DIR/dl`) | `crates/dl-session` | `COMPLETE AND VERIFIED` | Unit tests + Debian ARM64 `glibc` build; `list_apps()` rescans on every call | Optional push event notification to clients |
| Files (`org.dl.files`) | `apps/dl-files` | `PARTIALLY IMPLEMENTED` | Directory listing, modes, MIME typing, hidden toggle, name/size sort, live search, unique `New Folder`, inline rename (no overwrite), copy/cut/paste (files & dirs), freedesktop Trash (`.trashinfo`), two-tap safe `Delete`, UTF-8 text preview, traversal-safe `extract_tar_safely` helper + unit tests | UI button wired to `extract_tar_safely`, `.zip` support, external storage auto-mount, image thumbnails |
| Terminal (`org.dl.terminal`) | `apps/dl-terminal` | `PARTIALLY IMPLEMENTED` | Real PTY shell sessions, multi-tab (`+`/switch/`×`, up to 6 tabs), ANSI SGR 16-color, scrollback, resize, keyboard input, in-app `Sel`/`Copy`/`Paste` buffer + unit tests | Wayland system clipboard (`wl_data_device`) bridge in `dl-ui` |
| Settings (`org.dl.settings`) | `apps/dl-settings` | `COMPLETE AND VERIFIED` | Horizon Glass `760px`/`200px` rail, `$DL_DISPLAY_BRIDGE_DIR`, hardware mode requests, scale reset on mode switch | Network/Bluetooth/Power live controls on conventional Linux |
| System Monitor (`org.dl.monitor`) | `apps/dl-monitor` | `COMPLETE AND VERIFIED` | Real `/proc/stat`, `/proc/meminfo`, `/proc/net/dev` (non-loopback RX/TX), `statvfs("/")`, loadavg, uptime, 40-sample CPU/RAM sparkline history, per-process `VmRSS` (`/proc/<pid>/status`) with `PID`/`RAM`/`Name` sort + unit tests | Per-process CPU% delta graphs |
| About & Licensing (`org.dl.about`) | `apps/dl-about` | `COMPLETE AND VERIFIED` | Real `/etc/os-release`, `/proc/cpuinfo`, `/proc/meminfo`, license toggle built on `dl-kit` | None for baseline |
| Original Horizon & Prism wallpapers | `assets/wallpapers` | `IMPLEMENTED, VALIDATION PENDING` | 4 original `1344×756` wallpapers committed with SHA-256 checksums in `legal/ASSET_PROVENANCE.md` | Verify image-generator commercial terms before public release |
| Debian `.deb` packaging (`arm64` `glibc`) | `packaging/debian` | `COMPLETE AND VERIFIED` | 9 `.deb`s built cleanly; `readelf` rejects Bionic `libc.so` | x86_64 `.deb` CI matrix & `dl-compositor` package entry |
| Secondary distros (Ubuntu, Fedora, Arch, openSUSE, Flatpak) | `packaging/{ubuntu,fedora,arch,opensuse,flatpak}` | `DOCUMENTATION ONLY` | Spec/manifest baselines present | Native build & test in distro containers |
| Compliance & SBOM automation | `scripts/compliance-check.sh`, `.github/workflows/ci.yml` | `COMPLETE AND VERIFIED` | Verifies zero Android leakage, clean-room branding, legal files, CycloneDX 1.5 SBOM | Run hosted GitHub Actions runner on Linux x86_64 |
| Hardware validation on DRM/KMS Linux & x86_64 | External hardware | `IMPLEMENTED, VALIDATION PENDING` | Only ARM64 Android Termux + Debian Trixie `proot` available locally | Boot on bare-metal Debian ARM64 & x86_64 laptops/tablets |
