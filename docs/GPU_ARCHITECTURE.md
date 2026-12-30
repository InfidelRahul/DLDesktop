# DLDesktop — Multi-Backend GPU Architecture

**Status:** Active (platform-neutral `dl-graphics` + Smithay `dl-compositor` + `dl-monitor` diagnostics)  
**Compliance:** Zero external mobile-OS APIs or proprietary graphics dependencies live inside `DLDesktop`.

---

## 1. Ownership & Layer Boundaries

`DLDesktop` owns:
- `crates/dl-graphics`:
  - `backend`: `GpuBackendKind`, `GpuVendor`, `GpuCapabilitiesProfile`, `BackendSelection`, capability-driven `select_gpu_backend()`, scoped `DriverWorkaround` registry, and `ShaderCacheKey`.
  - `trace`: `BufferFlowStage`, `BufferFlowTrace`, `ExtendedRenderMetrics`, and adaptive `FramePacer` (60/90/120/144+ Hz).
  - `diagnostics`: `GpuDiagnosticsReport` with deterministic pure-Rust JSON export/import.
  - `presenter`, `materials`, `render_graph`, `damage`, `shaders`, `metrics`.
- `crates/dl-compositor`:
  - `PresenterBackend` contract (`hardware_acceleration()`, `blur_supported()`, `set_refresh_rate_mhz()`, `set_presentation_time_ns()`, `frame_metrics()`, `diagnostics()`).
  - `renderer.rs` (`EglPresenter`): generic EGL/GLES2 presenter with `GL_RENDERER` software detection, `OutputDamageTracker`, `HorizonBlurPipeline`, and frame/copy counters.
  - `native_linux.rs`: DRM/KMS + GBM + EGL + libinput + libseat + udev + Xwayland backend with `GL_RENDERER` software detection and `gpu-diag.json` output.
  - `server.rs`: forwards live probed `hardware_acceleration` / `blur_supported` (no hardcoded assumptions), handles `HostCommand::VsyncNanos`, and atomically writes `gpu-diag.json` (`0644`) into `run_dir`.
- `apps/dl-monitor`:
  - Live **GPU & Rendering** card reading `$DL_GPU_DIAG_PATH`, `$XDG_RUNTIME_DIR/gpu-diag.json`, or `<wayland-dir>/gpu-diag.json` (reports `N/A` when absent).

External host adapters (such as `DroidLinux`'s `dl-platform-android` and `gpu-host`) implement `PresenterBackend` outside `DLDesktop`.

---

## 2. Backend Selection Rules (Capability-Driven)

`dl_graphics::select_gpu_backend(&GpuCapabilitiesProfile)` selects strictly by live capabilities, never vendor branding alone:

1. **`native-linux`** — DRM/KMS + GBM + non-software EGL/Vulkan node available.
2. **`direct-kernel-vulkan`** — Direct guest kernel Vulkan ICD (e.g., Turnip KGSL + Zink) with live verified device.
3. **`host-direct-gpu`** — External host native buffer + native sync FD interop (zero-copy for compatible producers; honest `cpu-copy` for `wl_shm` clients).
4. **`virtualized-venus`** — Allowed **only** when the host Vulkan driver passes all mandatory checks (`vulkan >= 1.2`, `VK_KHR_external_memory_fd`, `VK_EXT_external_memory_dma_buf`, `VK_EXT_image_drm_format_modifier`, `VK_EXT_queue_family_foreign`).
5. **`virtualized-gfxstream`** — Optional future backend when a standalone `gfxstream` host transport is present.
6. **`software-lavapipe`** → **`software-llvmpipe`** → **`software-cpu`** — Always flagged `hardware_accelerated: false` with explicit `fallback_reason`.

---

## 3. Technology Comparison & Empirical Feasibility Summary

Empirical measurements on Qualcomm Adreno (TM) 830 (`0x5143:0x44050001`), Debian 13 `trixie` `aarch64` guest, `virglrenderer 1.3.0-3`, Mesa `25.0.7` (`virtio_icd` / `lvp_icd`) and Mesa `27.0.0-devel` (`libvulkan_freedreno_kgsl.so`):

| Backend / Technology | License | Linux Native | Stock Mobile Vulkan | `DMA_BUF` / `DRM_MOD` | `SEM_FD` | 1 MiB `vkCmdFillBuffer` Result | Status |
|---|---|---|---|---|---|---|---|
| Native Linux (DRM/GBM/EGL/VK) | MIT/Apache-2.0 | Yes | N/A | Driver-dependent | Driver-dependent | Hardware-pending (Linux DRM) | Active |
| Direct Turnip KGSL + Zink | MIT/BSL/SGI | N/A (MSM on Linux) | Direct kernel node | YES (`0x6`) / YES | `SYNC_FD=0x3` | **PASS** (`bad=0`, `55.7 ms` total, `194` exts) | Primary hosted path |
| Venus (`virglrenderer 1.3.0`) → Turnip | MIT | Yes (virtio-gpu) | Over Turnip only | YES (`0x2`) / YES | NO (`0x0`) | **PASS** (`bad=0`, `84.3 ms` total, `109` exts) | Inferior to direct Turnip |
| Venus (`virglrenderer 1.3.0`) → Stock Mobile Vulkan | MIT | N/A | **NO** | NO (`0x0`) / NO | NO (`0x0`) | **SIGABRT** (exit 134, ring seqno wait 4096) | **Rejected** |
| Google `gfxstream` | Apache-2.0 | Needs virtio-gpu / Rutabaga | Needs C++20 `aemu-base` host | N/A (guest-only in Debian) | N/A | Not built (heavy emulator deps) | Deferred |
| Mesa Zink (GL → VK) | MIT | Yes | Via Turnip Vulkan | Inherited | Inherited | Used on Path A | Active |
| PanVK | MIT | Supported Mali | Experimental | Driver-dependent | Driver-dependent | Not hardware-validated | Capability-gated |
| Lavapipe / llvmpipe | MIT | Yes | Yes | `0x4` (import) / NO | NO (`0x0`) | **PASS** (`bad=0`, `428.3 ms` total, `153` exts) | Active SW fallback |

---

## 4. Scoped Driver Workarounds

Every workaround is matched strictly by live capability flags in `dl_graphics::resolve_workarounds()`:

- `disable-buffer-age`: Driver omits `EGL_EXT_buffer_age`; rely on explicit tracked damage instead of buffer age.
- `no-egl-dmabuf-import`: Driver omits `EGL_EXT_image_dma_buf_import`; avoid `DMA_BUF` EGL imports and use host native buffers or `wl_shm`.
- `sync-fd-only-external-sync`: Driver supports `SYNC_FD` external semaphores/fences while reporting `OPAQUE_FD` features = `0x0`.
- `reject-venus-missing-dmabuf`: Blocks Venus `vtest` against host Vulkan drivers lacking `dma_buf` + `drm_format_modifier`.
- `force-tight-row-unpack-gles2`: Packs strided rows only when context is OpenGL ES 2.x (GLES 3+ uses `GL_UNPACK_ROW_LENGTH`).
- `safe-shm-toolkit-fallback`: Keeps 2D client toolkit rendering on safe CPU paths when `zwp_linux_dmabuf_v1` is not advertised.
- `no-graphics-pipeline-library`: Compiles monolithic pipelines when `VK_EXT_graphics_pipeline_library` is absent.

---

## 5. Buffer Flow, Zero-Copy Honesty & Synchronization

`dl_graphics::BufferFlowTrace` tracks copies per stage independently:
- `AppToCompositor` (zero-copy import vs. `wl_shm` CPU upload)
- `CompositorToPresenter` (zero-copy vs. staging copy)
- `GpuBlit` (GPU-side format/scaling pass)
- `CpuCopy` (cumulative bytes copied on CPU)
- `HostCompositor` / `DirectScanout`

`is_end_to_end_zero_copy()` returns `true` **only** when zero-copy imports are active and **both** `app_to_compositor_cpu_copies == 0` and `cpu_bytes_copied == 0`.

---

## 6. Third-Party Provenance & Licensing

| Component | Upstream | License | Usage |
|---|---|---|---|
| Smithay `0.7` | `Smithay/smithay` | MIT | Wayland compositor & DRM/GBM/EGL/libinput backends |
| Mesa / Turnip / Zink / Lavapipe | `gitlab.freedesktop.org/mesa/mesa` | MIT / BSL / SGI | Guest Vulkan/GL drivers (runtime packages / external assets) |
| `virglrenderer` (Venus evaluation) | `gitlab.freedesktop.org/virgl/virglrenderer` | MIT | Evaluated for feasibility only; not bundled in `DLDesktop` |
| `gfxstream` (evaluation) | `google/gfxstream` | Apache-2.0 | Evaluated for feasibility only; not bundled in `DLDesktop` |

---

## 7. Known Limitations & Pending Hardware Validation

- Bare-metal Linux DRM/KMS + GBM + libinput + atomic modesetting (`--features native-linux`) compiles in CI on Linux hosts and still requires physical Linux DRM hardware validation.
- Virtualized Vulkan (`gfxstream`) is deferred until a standalone host library without full emulator dependencies is warranted by non-Adreno hardware lacking direct kernel Vulkan nodes.
- Mali/PanVK, PowerVR, and Xclipse devices are capability-gated and have not yet been physically validated.
