# ADR-0003: Smithay Wayland Compositor with Pluggable FramePresenter

- **Status:** Accepted
- **Date:** 2026-12-28

## Context

`dl-compositor` already runs Smithay `0.7` with working multi-client Wayland support, `xdg-shell`, `wlr-layer-shell`, `wp_fractional_scale_v1`, `wp_viewporter`, `zwp_linux_dmabuf_v1`, and `SO_PEERCRED`. However, `renderer_android.rs` and `ahb-bridge.sock` lived inside `dl-compositor`.

## Decision

1. Retain Smithay `0.7` in `dl-compositor` (KEEP & REFACTOR).
2. Extract a platform-neutral `PresenterBackend` / `dl_graphics::FramePresenter` contract plus `CompositorHooks` (`register_aux_sources` for host-owned Unix sockets on the compositor event loop).
3. Gate Smithay's native Linux `backend_egl` / `renderer_gl` behind the default Cargo feature `linux-egl = [...]` so Linux/Debian builds get full native DRM/GBM/EGL/DMA-BUF out of the box, while external host adapters (such as `DroidLinux`'s `dl-platform-android`) compile `dl-compositor` with `default-features = false` and inject their own `FramePresenter` without adding any Android code to `DLDesktop`.

## Consequences

- Zero Android code inside `dl-compositor`.
- Single authoritative compositor codebase shared identically by native Linux and Android-hosted sessions.
