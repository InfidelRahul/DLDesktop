# Desktop Portability and Host Capability Model

## Product targets

- **Conventional Linux laptops and desktops** — `DLDesktop`'s native host target, powered by `crates/dl-platform-linux` (`LinuxDisplayService`, `LinuxHostProbe`, DRM/KMS, `libinput`, `libseat`/`logind`, `XWayland`, `PipeWire`, `NetworkManager`, `BlueZ`, `UPower`, `Polkit`, `AT-SPI2`, XDG portals). Debian ARM64 and x86_64 are the primary development and packaging baselines.
- **Compatible Android-hosted Linux environments** (including non-root operation where supported) — hosted strictly by the sibling **`DroidLinux`** repository (`dl-platform-android`, `android-jni`, `android/`).
- **ARM64** is a primary deployment target; architecture portability (including x86_64) is retained across the workspace.

## Strict two-repo host separation

Per `docs/ADR/0001-platform-ownership-separation.md`, dependency direction is strictly **one-way** (`DroidLinux -> DLDesktop`):

- **`DLDesktop`** contains zero Android SDK, NDK, JNI, or runtime API dependencies and builds cleanly on Linux without any mobile toolchain.
- **`DroidLinux`** owns host lifecycle, native surface/input wiring, clipboard, audio, file/SAF integration, sandbox permissions, APK/AAB packaging, and its `PresenterBackend` + `AuxLoopSetup` integration compiled against `dl-compositor` (`default-features = false`).
- Both hosts integrate through shared capability contracts (`dl_compositor::presenter::PresenterBackend`, `dl_graphics::backend::GpuBackendKind`, `dl_core` capability structs) rather than duplicating desktop logic.

Do not treat conventional Linux and Android-hosted Linux as the same host.

## Capability probing

Probe capabilities at runtime, not distro names or OS branding:
- output dimensions, scale (`scale_120`), topology, and refresh (`LinuxDisplayService`, `DisplayCapabilities`);
- GPU execution path, import/render formats, modifiers, and sync (`GpuBackendKind`, `PresenterCaps`, `GraphicsCapabilities`);
- input devices and gestures (`InputCapabilities`, `probe_input_caps`);
- clipboard transport (`wl_data_device` or host bridge);
- file portal or user-selected file access;
- audio backend (`PipeWire` or host adapter);
- session lifecycle, auth, power, and notifications (`LinuxHostProbe`, `AuthBackend`, `SessionPowerBackend`, `IntegrationCapabilities`).

Each capability should report supported, unsupported, degraded, or unavailable with a reason. Avoid optimistic defaults.

## Guest independence

- Do not assume Ubuntu, GNOME, systemd, `apt`, `/home/ubuntu`, or a particular display manager in shared runtime logic.
- Keep session startup configurable (`dl-session`, XDG `.desktop` scanner, `wayland-sessions`) and validate guest configuration.
- Support both `systemd-logind` and `elogind` / `seatd` paths on Linux where applicable.
- Test multiple distributions when feasible. Host desktop and guest distribution are separate dimensions.

## Fallbacks

Fallbacks must preserve core desktop usability:
- `GpuBackendKind::SoftwareLavapipe`, `SoftwareLlvmpipe`, or `SoftwareCpu` when hardware GPU is unavailable, where feasible;
- honest `wl_shm` CPU-copy path (`ZeroCopyPathClass::CpuCopy`) for `glibc` Linux guest apps even when an external host supports GPU buffer import;
- reduced blur/effects or `MaterialClass::SolidFallback` (`FallbackMode`) on weak GPUs or under thermal/memory pressure;
- pointer-only controls if advanced touch gestures are unavailable;
- explicit unavailable state when host denies clipboard integration;
- explicit file import/export if an XDG portal is unavailable.

Do not silently fake unavailable capabilities.
