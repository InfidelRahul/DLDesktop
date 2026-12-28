# Native Linux Backend Status

## What Exists Today

- `crates/dl-platform-linux` implements `LinuxHostProbe::detect()` over non-privileged Linux paths: `/dev/dri/card*`, `/dev/input/event*`, `/run/seatd.sock`, `/run/systemd/seats`, `Xwayland`, `pipewire`, `NetworkManager`, `BlueZ`, `/sys/class/power_supply`, `polkit`, `xdg-desktop-portal`, and XDG Base Directories.
- `LinuxDisplayService` applies `DisplayPreset` changes inside a `PresetTransaction`, persists to `$XDG_CONFIG_HOME/dl/display.toml` atomically (write temp + rename), and rolls back state if the compositor or filesystem rejects the change.
- `crates/dl-compositor/src/main.rs` (`dl-compositor`) probes the host, reports truthful capabilities (never claiming acceleration without `/dev/dri/card*`), binds a `SO_PEERCRED`-verified Wayland socket under `$XDG_RUNTIME_DIR/dl`, and handles `SIGINT`/`SIGTERM` cleanly via an async-signal-safe self-pipe.
- Default Cargo feature `linux-egl` compiles Smithay's `renderer_gl` + `backend_egl` (`EglPresenter`).

## What Is Still Missing (`MISSING` / Hardware Pending)

- **DRM/KMS + GBM backend:** Discover connectors/modes, allocate GBM scanout buffers, and perform atomic page flips via Smithay `backend_drm` / `backend_gbm`.
- **Input & Seat acquisition:** Exclusive VT/DRM master via `libseat` (`seatd` or `systemd-logind`) and `libinput` event loop for touchscreen, stylus, trackpad, mouse, and keyboard with hotplug.
- **XWayland launcher:** Spawn and supervise rootless `Xwayland` when installed.
- **TTY session startup:** Wrapper script and crash recovery policy for bare-metal `tty` login.

Until these land and pass physical hardware testing, `dl-compositor` supports Wayland protocol/EGL presenter operation and headless testing, **not** standalone bare-metal DRM/KMS TTY boot.
