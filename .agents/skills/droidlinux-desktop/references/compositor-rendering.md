# Compositor, Rendering and GPU Integration

## Real surfaces

`crates/dl-compositor` runs **Smithay `0.7`** over a single-threaded `calloop` event loop with `SO_PEERCRED` peer checks. Operate strictly on real Wayland surfaces and maintain correct:
- surface roles and lifecycle (`xdg-shell`, `wlr-layer-shell`, `wp_viewporter`, `wp_fractional_scale_v1`, `zwp_linux_dmabuf_v1`);
- configure/ack flow;
- buffer attach, damage and release;
- subsurface relationships;
- output enter/leave and scale;
- seat focus and input delivery;
- presentation timing;
- synchronization and buffer ownership.

A shell preview or thumbnail is not a substitute for a live surface.

## Rendering abstraction & `PresenterBackend`

Keep a narrow backend boundary behind `dl_compositor::presenter::PresenterBackend` (with `PresenterFactory` for lazy creation on first surface attach and `AuxLoopSetup` for registering host-owned Unix-socket IPC bridges directly on the compositor's `calloop` loop, realizing ADR-0003's `CompositorHooks` design).

Separate:
- scene graph and damage tracking (`RenderGraph`, `DamageTracker` in `dl-graphics`);
- GPU device/context creation (`linux-egl` default feature for native Linux vs `default-features = false` for sibling `DroidLinux` host adapters);
- buffer import (`zwp_linux_dmabuf_v1` or external host buffer interop);
- shader/effect execution (`MaterialClass` / `MaterialConfig` / `MaterialStyle` in `dl-graphics`);
- presentation/swapchain (`PresenterBackend::render_scene`, `set_refresh_rate_mhz`, `set_presentation_time_ns`);
- synchronization/fences (`SyncFence`);
- CPU fallback (`FallbackMode`, `MaterialClass::SolidFallback`, `GpuBackendKind::Software*`).

Do not spread EGL, Vulkan, GLES, DRM, or host-platform-specific types through `dl-core` or `dl-design`. Keep `DLDesktop` free of Android graphics/window/JNI symbols.

## GPU capability truth & `wl_shm` CPU-copy caveat

- Select backends strictly from live probed capabilities via `dl_graphics::backend::GpuBackendKind` (`NativeLinux`, `HostDirectGpu`, `DirectKernelVulkan`, `VirtualizedVenus`, `VirtualizedGfxstream`, `SoftwareLavapipe`, `SoftwareLlvmpipe`, `SoftwareCpu`) — never from vendor names or OS branding.
- Probe actual formats, modifiers, extensions, synchronization, and import paths; expose them honestly through `PresenterCaps`, `ExtendedRenderMetrics`, and `GpuDiagnosticsReport`.
- Distinguish software rendering, GPU composition, hardware decode, and DMA-BUF import using `ZeroCopyPathClass`.
- DMA-BUF support alone does not prove direct scanout or zero-copy; verify zero-copy claims with instrumentation.
- Hardware video-decode handshakes alone do not prove hardware video decode.
- **Honest `wl_shm` guest caveat:** Even when an external host adapter supports GPU-native buffer import and zero-copy for compatible native producers, ordinary `glibc` Linux guest apps (including `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, and `dl-edit`) cannot directly `dlopen` a host platform's Bionic native graphics library; they honestly use the functional **`wl_shm` CPU-copy path** (`ZeroCopyPathClass::CpuCopy`). Never report CPU-uploaded `wl_shm` frames as zero-copy.
- Keep all fallbacks explicit and observable.

## Frame scheduling

- Use the output's actual refresh rate and presentation feedback (`set_refresh_rate_mhz`, `set_presentation_time_ns`) where available.
- Avoid busy loops.
- Keep input dispatch independent from expensive rendering.
- Use `DamageTracker` and partial updates when supported.
- Avoid unbounded queued frames; stale frames increase latency.
- Handle resize and rotation without using freed buffers (`destroy_buffers`).
- Measure frame-time distribution (`p50`/`p95`/`p99` and dropped frames), not only average FPS.

## Horizon Glass effects & priority

`dl-graphics` models 6 core **Horizon Glass** material concepts (`Clear`, `Frosted`, `Elevated`, `Floating`, `Modal`, `SolidFallback`) expanded into **12 `MaterialClass` presets** (`Base`, `Clear`, `Frosted`, `Translucent`, `Elevated`, `Floating`, `Modal`, `Dock`, `Sidebar`, `Popover`, `Notification`, `SolidFallback`) with independent blur and optical tint opacity.

Prioritize strictly in order:
1. correct surface composition;
2. responsive input;
3. stable frame pacing;
4. readable UI;
5. visual effects.

Degrade expensive blur, translucency, shadows, and live window previews under thermal or memory pressure (via centralized `FallbackMode`) rather than degrading interaction correctness.
