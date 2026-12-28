# Native Linux Backend Status

## What Exists Today (`IMPLEMENTED, VALIDATION PENDING` on physical hardware)

- `crates/dl-compositor/src/native_linux.rs` (`--features native-linux`, launched via `dl-compositor --native-tty` or `packaging/linux/session/dl-tty-session`) implements the genuine Smithay 0.7.1 bare-metal backend:
  - `LibSeatSession` + `LibSeatSessionNotifier` for seat acquisition and VT switch `PauseSession`/`ActivateSession`.
  - `UdevBackend` for initial DRM GPU enumeration and live `Added`/`Changed` (connector hotplug)/`Removed` handling.
  - `DrmDevice` + `DrmCompositor` (atomic modesetting auto-detected via `drm.is_atomic()`), `GbmDevice` + `GbmAllocator` (`RENDERING | SCANOUT`) + `GbmFramebufferExporter`, preferred EDID mode selection, free CRTC matching, and VBlank page-flip loop.
  - `EGLDisplay::new(gbm)` + `EGLContext` + `GlesRenderer` + `HorizonBlurPipeline` (two-pass separable half-resolution Gaussian blur + dual-texture refraction).
  - `LibinputInputBackend` + `LibinputSessionInterface` routing real keyboard, pointer motion/button/axis, touch, and live device capability events into `DlCompositorState`.
  - Rootless `XWayland::spawn` process supervision (when `Xwayland` is on `$PATH`) with bounded `RestartBackoff` and `DISPLAY=:<n>` propagation.
- `crates/dl-platform-linux` provides non-privileged `LinuxHostProbe::detect()` (DRM `sysfs` connector discovery + `evdev` capability bitmask checks without fabricating GPU/touch flags) and `LinuxDisplayService` atomic persist/rollback.
- `crates/dl-compositor/src/renderer.rs` (`linux-egl`) compiles `HorizonBlurPipeline` using `dl_graphics::shaders` and queries real `EGL_EXT_image_dma_buf_import` / `EGL_EXT_image_dma_buf_import_modifiers` / `EGL_KHR_fence_sync` extensions.
- Compiled and linked cleanly in Debian 13 (Trixie) ARM64 (`glibc` `libc.so.6`) against real `libdrm-dev`, `libgbm-dev`, `libinput-dev`, `libseat-dev`, `libudev-dev`, `libegl-dev`, `libgles-dev`, and `libxkbcommon-dev`.

## Remaining Physical Hardware Validation

- Booting `dl-compositor --native-tty` on a bare-metal Linux laptop/tablet/desktop TTY with a real DRM/KMS GPU driver.
- Verifying live atomic page flips, connector hotplug, multi-monitor layout, VT switching (`PauseSession`/`ActivateSession`), `libinput` touchscreen/stylus/trackpad events, `HorizonBlurPipeline` visual output, and `Xwayland` X11 clients.
- Note on Debian Trixie's apt-packaged Rust 1.85: `encoding_rs 0.8.44` (pulled by `smithay/xwayland`) requires Rust 1.88; use `rustup` stable 1.88+ or `cargo update -p encoding_rs --precise 0.8.35`.
