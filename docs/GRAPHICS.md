# Graphics & Horizon Glass Architecture

`crates/dl-graphics` defines the platform-neutral rendering and material contracts shared by Linux and external host adapters. It has zero dependency on Smithay, Android NDK, or shell widgets.

## Material Classes (`MaterialClass`)

Six semantic surface layers govern translucency, blur radius, border lighting, and shadow depth:

- `Chrome` — top menu bar and compact floating status chrome.
- `Panel` — Control Center, Notification Center, and popovers.
- `Dock` — floating application tray capsule.
- `Window` — application window frames and hairlines.
- `Card` — grouped settings/monitor interior cards.
- `Overlay` — launcher, overview scrim, and modal surfaces.

`MaterialTransition` interpolates smoothly between classes and respects `reduce_motion` and `high_contrast` accessibility flags.

## Render Graph, Damage, and Metrics

- `RenderGraph` / `RenderPass` orders wallpaper, ambient glow, backdrop blur, surface composition, window chrome, shell overlays, and damage debug passes.
- `DamageTracker` coalesces dirty rectangles to avoid full-screen redraws when idle.
- `RenderMetrics` tracks frame counts, timings, and redraw counts for diagnostics.

## Zero-Copy Buffer Classification (`ZeroCopyPathClass`)

`PresenterCaps::classify_buffer_path(has_client_gpu_buffer, direct_scanout)` refuses to report zero-copy merely because an import API exists:

| Class | Meaning |
|---|---|
| `DirectZeroCopy` | Client supplied a GPU buffer, presenter supports import, and direct scanout bypassed composition. |
| `GpuImportNoCpuCopy` | Client supplied a GPU buffer imported directly into GPU memory without CPU readback/copy. |
| `GpuBlitCopy` | GPU-to-GPU intermediate blit/copy was used. |
| `CpuCopy` | Client submitted CPU pixels (`wl_shm`), even if the host supports GPU buffer import. |
| `Unsupported` | Client supplied a GPU-only buffer that the active presenter cannot import. |

## Shaders

`HORIZON_VERT_GLES2` and `HORIZON_FRAG_GLES2` implement SDF rounded-rectangle clipping, hairline borders, specular rims, exterior drop shadows, two-pass separable half-resolution Gaussian blur (`u_swizzle == 4`), and dual-texture backdrop refraction (`u_swizzle == 3`) in GLES2-compatible GLSL.

Backend status:
- **Android host (`DroidLinux/crates/dl-platform-android/src/renderer_android.rs`):** actively runs both Gaussian blur passes (`build_blurred_backdrop`) and dual-texture Horizon Glass refraction on live EGL contexts.
- **Native Linux (`dl-compositor/src/renderer.rs`, `linux-egl` & `native-linux`):** implements `HorizonBlurPipeline` (`build_blurred_backdrop` + `draw_horizon_glass_quad` using `dl_graphics::shaders`) on Smithay's `GlesRenderer` context and queries real EGL DMA-BUF/fence extensions instead of hardcoding `true`. Runtime rendering validation on bare-metal Linux DRM hardware remains pending.
