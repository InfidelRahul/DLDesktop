# Desktop Validation and Acceptance Criteria

## Automated repo gates (run before committing)

- `./scripts/check-architecture-boundaries.sh` — verifies all 12 rules (`rule-1` through `rule-12`: acyclic graph, design-system ownership, no global theme resolution, no hardcoded `ColorRgba::rgb/rgba`, no duplicated scales/`ComponentRecipes`, no recreated generic components, per-component `ComponentRecipes` consumption & `test-refs`, `dl_kit::sdk` facade usage, zero new legacy `draw_*`, no direct gradient/shadow calls outside shared `Painter`, zero Android API leakage in `DLDesktop`, and `fn semantics()` accessibility ownership).
- `./scripts/compliance-check.sh` (optionally `--sbom`) — verifies legal/licensing docs, zero Android leakage, and zero prohibited third-party brand terms.
- `cargo test --workspace` and `cargo check -p dl-compositor --features native-linux` (Linux/Debian baseline, zero Android SDK/NDK required).
- For UI, theme, or `Painter` changes: regenerate `cargo run --manifest-path sdk/examples/dl-gallery/Cargo.toml` and visually inspect the relevant `target/gallery-baselines/*.png` outputs.

## Functional acceptance

A desktop slice is not complete until:
- a real Wayland client can create and display a window;
- the shell can focus, move, resize, minimize/restore and close it;
- client configure/ack and buffer release semantics work;
- input reaches the correct client;
- focus and z-order remain deterministic;
- workspace switching preserves state;
- Overview represents actual windows (including drag-to-workspace);
- rotation/output resize preserves the session and adapts layout;
- client disconnect and compositor restart recover cleanly.

## Input matrix

Test:
- touch tap, drag, resize, long press, double-tap titlebar, workspace swipe, and cancellation (`TouchCancel` / `PointerCancel`);
- multi-touch gesture arbitration (`GestureArbiter`: partial pinch release, ownership lock, `on_device_removed`);
- mouse click, hover, drag, wheel, and buttons;
- keyboard modifiers, shortcuts, and IME composition (with handle/IME isolation);
- trackpad scroll/gesture where supported;
- stylus where supported;
- host OS system navigation edge conflicts;
- screen-reader semantics (`fn semantics()`, AT-SPI2 / Orca on Linux, host accessibility bridge in sibling `DroidLinux`).

## Display matrix

Test:
- portrait and landscape;
- multiple resolutions and `scale_120` density/scale values (`1.0×`–`4.0×`);
- refresh-rate changes and `30s` display rollback (`PresetTransaction`);
- external display attach/detach;
- surface recreation;
- output loss and restore;
- fractional scaling (`wp_fractional_scale_v1`) where supported.

## Performance acceptance & `wl_shm` honesty

Record:
- frame-time percentiles (`p50`/`p95`/`p99`) and dropped frames;
- input-to-photon latency;
- CPU and GPU utilization;
- memory footprint;
- startup and resume time;
- thermal behavior over sustained use;
- battery/power impact on mobile hosts.

Compare before and after changes on the same device, workload, and power/thermal state.

**Buffer-path honesty:** Record the actual `ZeroCopyPathClass` per client. Ordinary `glibc` Linux guest apps (`dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `dl-edit`) cannot directly `dlopen` a host platform's Bionic native graphics library, so they honestly run on **`wl_shm` (`ZeroCopyPathClass::CpuCopy`)** even when an external host adapter supports GPU buffer import for native producers. Do not count `wl_shm` frames as zero-copy or hardware-accelerated client paths.

## Platform matrix

Validate conventional Linux (`dl-platform-linux` / `native-linux` / Debian ARM64 & x86_64) and sibling `DroidLinux` independently. A desktop that works on only one host is not yet portable. A host unit test or `TestHarness` check is not proof of a live Wayland client session or physical-device hardware behavior.

## Status language (aligned with `docs/IMPLEMENTATION_STATUS.md`)

Use the exact status labels from `docs/IMPLEMENTATION_STATUS.md`:
- `COMPLETE AND VERIFIED` — implemented in source and integration-verified via local automated tests/checks (e.g., unit tests, integration tests, `TestHarness`, `dl-gallery`, CI).
- `IMPLEMENTED, VALIDATION PENDING` — implemented in source (and typically built/unit-tested), awaiting live runtime, daemon, protocol, or target-environment validation.
- `PARTIALLY IMPLEMENTED` — some planned scope exists in source; core portions remain incomplete.
- `DOCUMENTATION ONLY` — specified in docs/ADRs without implementation.
- `MISSING` — not yet implemented or specified.
- `BLOCKED` — cannot be executed in the current environment (e.g., no DRM display / TTY seat available).

Track **Source**, **Unit Test**, **Integration Test**, **App Execution**, and **`Hardware Validation`** in **separate columns**. Never mark a subsystem hardware-verified until it has actually been run on physical target hardware, and never collapse these dimensions into one "done" status.
