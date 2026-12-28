# Testing DLDesktop

## Automated Unit & Protocol Tests

Full Linux build (with `linux-egl` feature):

```sh
cargo test --workspace
```

Protocol-only / non-EGL host verification (e.g. headless CI or constrained hosts):

```sh
cargo test --workspace --no-default-features
```

Android-hosted integration tests live in the sibling `DroidLinux` repository (`../DL`) and are intentionally excluded from `DLDesktop`.

## Key Verified Test Areas

- `dl-core`: `3168×1440 → 1584×720` (`scale_120=240`), `2376×1080 → 1584×720` (`scale_120=180`), same-aspect-ratio output reconfiguration, `PresetTransaction` rollback, `GestureArbiter` ownership.
- `dl-graphics`: `ZeroCopyPathClass` (`DirectZeroCopy`, `GpuImportNoCpuCopy`, `CpuCopy`, `Unsupported`), `MaterialClass` interpolation, `RenderGraph` pass order, `DamageTracker`.
- `dl-compositor`: `cli` arg validation (`dl-compositor` binary), Wayland output announcements, window preservation across mode changes, `SO_PEERCRED` check.
- `dl-platform-linux`: honest capability mapping (minimal vs full host probe), `LinuxDisplayService` atomic persist & rollback.
- `dl-files`: sorted directory reading, dotfile filter, size sort, unique `New Folder` creation, two-tap safe delete, non-empty dir refusal.
- `dl-monitor`: `/proc/stat`, `/proc/meminfo`, `/proc/net/dev` (loopback skipped), byte formatting, `statvfs("/")`.
- `dl-about`: `/etc/os-release`, `/proc/cpuinfo`, `/proc/meminfo` parsing.

## Remaining Hardware Validation

The following require physical bare-metal Linux hardware and are **not** claimed as verified:

- DRM/KMS mode setting, page flipping, and hotplug across multiple monitors.
- `libinput` / `seatd` touchscreen, stylus, trackpad, and keyboard capture on TTY.
- `Xwayland` legacy X11 client presentation.
- x86_64 native `.deb` build and install verification.
