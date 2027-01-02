// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bare-metal native Linux TTY backend for `dl-compositor` (`--features native-linux`).
//!
//! Uses genuine Smithay 0.7 backends directly (no stubs):
//! - `LibSeatSession` for seat acquisition and VT switch pause/resume
//! - `UdevBackend` for GPU discovery and DRM hotplug events
//! - `DrmDevice` + `DrmCompositor` (atomic modesetting when driver supports it)
//! - `GbmDevice` + `GbmAllocator` + `GbmFramebufferExporter` + `EGLDisplay` + `GlesRenderer`
//! - `HorizonBlurPipeline` (two-pass separable half-res Gaussian backdrop blur)
//! - `LibinputInputBackend` for real keyboard, pointer, axis, touch, and device hotplug
//! - Rootless `XWayland` process supervision with bounded `RestartBackoff`
//!
//! Note: compiles and links against real Debian Trixie `libdrm`, `libgbm`,
//! `libinput`, `libseat`, `libudev`, `libEGL`, `libGLESv2`, and `libxkbcommon`;
//! runtime execution requires physical Linux DRM hardware.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Instant;

use dl_core::{DisplayPreset, DisplayScaleOverride, Insets, PlatformCapabilities, Rect, Rotation};
use dl_graphics::{is_software_renderer_name, GpuBackendKind, GpuDiagnosticsReport, PresenterCaps};
use dl_platform_linux::{find_xwayland, LinuxHostProbe, RestartBackoff};
use dl_shell::SceneCommand;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent};
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, DeviceCapability, InputEvent, KeyState,
    KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent, TouchEvent,
};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{UdevBackend, UdevEvent};
use smithay::output::{Mode as OutputMode, OutputModeSource};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    EventLoop, Interest, LoopHandle, Mode, PostAction, RegistrationToken,
};
use smithay::reexports::drm::control::{connector, crtc, Device as ControlDevice, ModeTypeFlags};
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{DeviceFd, Physical, Point, Scale, Size as SmSize};
use smithay::xwayland::{XWayland, XWaylandEvent};

use crate::events::HostCommand;
use crate::keymap::ensure_xkb_config_root;
use crate::renderer::{
    rasterize_span, to_color32f, CachedLayer, HorizonBlurPipeline, ShellRenderElement,
};
use crate::server::verify_peer_same_uid;
use crate::state::{ClientState, DlCompositorState};

type DrmComp =
    DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

struct OutputSurface {
    crtc: crtc::Handle,
    compositor: DrmComp,
    pending_flip: bool,
    needs_render: bool,
}

struct GpuDevice {
    path: PathBuf,
    drm: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    egl_display: EGLDisplay,
    renderer: GlesRenderer,
    blur_pipeline: Option<HorizonBlurPipeline>,
    drm_token: RegistrationToken,
    outputs: HashMap<connector::Handle, OutputSurface>,
}

struct NativeLoopState {
    compositor_state: DlCompositorState,
    display: Display<DlCompositorState>,
    display_handle: DisplayHandle,
    session: LibSeatSession,
    libinput: Libinput,
    gpus: HashMap<u64, GpuDevice>,
    loop_handle: LoopHandle<'static, NativeLoopState>,
    xwayland_display: Option<u32>,
    xwayland_active: Option<XWayland>,
    xwayland_backoff: RestartBackoff,
    pointer_pos: (f64, f64),
    start_time: Instant,
    should_stop: bool,
    last_scene: Vec<SceneCommand>,
    last_buf_scale: i32,
    cached_layers: Vec<CachedLayer>,
    cached_kit_gen: u64,
    cached_kit_layers: Vec<(
        Rect,
        smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    )>,
}

impl NativeLoopState {
    fn now_ms(&self) -> u32 {
        self.start_time.elapsed().as_millis() as u32
    }

    fn connected_output_count(&self) -> usize {
        self.gpus.values().map(|g| g.outputs.len()).sum()
    }

    fn refresh_output_caps(&mut self) {
        let count = self.connected_output_count();
        self.compositor_state.capabilities.display.multiple_outputs = count >= 2;
        self.compositor_state
            .shell
            .capabilities
            .display
            .multiple_outputs = count >= 2;
    }

    fn ensure_layers(&mut self) -> Vec<SceneCommand> {
        let scale = self
            .compositor_state
            .output
            .current_scale()
            .fractional_scale();
        let buf_scale = if scale >= 1.75 { 2 } else { 1 };
        let scene = self.compositor_state.build_backdrop_and_windows_scene();
        if scene != self.last_scene || buf_scale != self.last_buf_scale {
            let mut layers = Vec::new();
            let mut pending: Vec<&SceneCommand> = Vec::new();
            for cmd in &scene {
                match cmd {
                    SceneCommand::WindowSurfaceSlot {
                        window_id,
                        dest,
                        in_overview,
                        ..
                    } => {
                        if !pending.is_empty() {
                            if let Some(l) = rasterize_span(&pending, buf_scale) {
                                layers.push(l);
                            }
                            pending.clear();
                        }
                        layers.push(CachedLayer::WindowSlot {
                            window_id: *window_id,
                            dest: *dest,
                            in_overview: *in_overview,
                        });
                    }
                    _ => pending.push(cmd),
                }
            }
            if !pending.is_empty() {
                if let Some(l) = rasterize_span(&pending, buf_scale) {
                    layers.push(l);
                }
            }
            self.cached_layers = layers;
            self.last_scene = scene.clone();
            self.last_buf_scale = buf_scale;
        }
        scene
    }

    fn render_gpu_outputs(&mut self, dev_id: u64) {
        let scale = self
            .compositor_state
            .output
            .current_scale()
            .fractional_scale();
        // Fail-closed ext-session-lock-v1 rendering: NEVER composite normal client
        // windows or shell chrome while the session is locked.
        if self.compositor_state.is_session_locked() {
            let lock_clear = smithay::backend::renderer::Color32F::new(0.03, 0.04, 0.06, 1.0);
            let output_name = self.compositor_state.output.name();
            let Some(gpu) = self.gpus.get_mut(&dev_id) else {
                return;
            };
            for out_surf in gpu.outputs.values_mut() {
                if out_surf.pending_flip || !out_surf.needs_render {
                    continue;
                }
                let mut lock_elements: Vec<ShellRenderElement> = Vec::new();
                if let Some(lock_surf) =
                    self.compositor_state.lock_surface_for_output(&output_name)
                {
                    let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
                        smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
                            &mut gpu.renderer,
                            lock_surf.wl_surface(),
                            Point::<i32, Physical>::from((0, 0)),
                            Scale::from(scale),
                            1.0,
                            Kind::Unspecified,
                        );
                    for elem in elems {
                        lock_elements.push(ShellRenderElement::Surface(elem));
                    }
                }
                match out_surf.compositor.render_frame(
                    &mut gpu.renderer,
                    &lock_elements,
                    lock_clear,
                    FrameFlags::DEFAULT,
                ) {
                    Ok(res) => {
                        if !res.is_empty {
                            if let Err(err) = out_surf.compositor.queue_frame(()) {
                                eprintln!(
                                    "dl-compositor(native): queue_frame (locked) error: {err}"
                                );
                            } else {
                                out_surf.pending_flip = true;
                                out_surf.needs_render = false;
                                self.compositor_state.frames_committed += 1;
                            }
                        } else {
                            out_surf.needs_render = false;
                        }
                    }
                    Err(err) => {
                        eprintln!("dl-compositor(native): render_frame (locked) error: {err}");
                    }
                }
            }
            return;
        }
        let _ = self.ensure_layers();
        let clear = to_color32f(
            self.compositor_state
                .shell
                .resolved_theme()
                .colors
                .surface
                .canvas,
        );

        let Some(gpu) = self.gpus.get_mut(&dev_id) else {
            return;
        };
        for out_surf in gpu.outputs.values_mut() {
            if out_surf.pending_flip || !out_surf.needs_render {
                continue;
            }
            let mut elements: Vec<ShellRenderElement> =
                Vec::with_capacity(self.cached_layers.len());
            for layer in &self.cached_layers {
                match layer {
                    CachedLayer::Chrome {
                        logical_pos,
                        logical_size,
                        buffer,
                    } => {
                        let loc = Point::<f64, Physical>::from((
                            logical_pos.0 as f64 * scale,
                            logical_pos.1 as f64 * scale,
                        ));
                        if let Ok(elem) = MemoryRenderBufferRenderElement::from_buffer(
                            &mut gpu.renderer,
                            loc,
                            buffer,
                            None,
                            None,
                            Some(SmSize::from(*logical_size)),
                            Kind::Unspecified,
                        ) {
                            elements.push(ShellRenderElement::Layer(elem));
                        }
                    }
                    CachedLayer::WindowSlot {
                        window_id,
                        dest,
                        in_overview,
                    } => {
                        if let Some(win) = self.compositor_state.window_element(*window_id) {
                            let win_scale = if *in_overview {
                                let base_w = self
                                    .compositor_state
                                    .wm
                                    .window(*window_id)
                                    .map(|w| w.geometry.width)
                                    .unwrap_or(dest.width)
                                    .max(1) as f64;
                                let base_h = self
                                    .compositor_state
                                    .wm
                                    .window(*window_id)
                                    .map(|w| w.geometry.height)
                                    .unwrap_or(dest.height)
                                    .max(1) as f64;
                                let fit = (dest.width as f64 / base_w)
                                    .min(dest.height as f64 / base_h)
                                    .clamp(0.1, 1.0);
                                scale * fit
                            } else {
                                scale
                            };
                            let loc = Point::<i32, Physical>::from((
                                (dest.x as f64 * scale).round() as i32,
                                (dest.y as f64 * scale).round() as i32,
                            ));
                            let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = win
                                .render_elements(
                                    &mut gpu.renderer,
                                    loc,
                                    Scale::from(win_scale),
                                    1.0,
                                );
                            for e in elems.into_iter().rev() {
                                elements.push(ShellRenderElement::Surface(e));
                            }
                        }
                    }
                }
            }
            let kit_gen = self.compositor_state.shell_chrome_generation();
            if kit_gen != self.cached_kit_gen || self.cached_kit_layers.is_empty() {
                let kit_layers = self.compositor_state.build_shell_kit_layers();
                let mut next_kit = Vec::with_capacity(3);
                for (layer_rect, layer_canvas) in [
                    Some(kit_layers.top_bar),
                    Some(kit_layers.dock),
                    kit_layers.overlay,
                ]
                .into_iter()
                .flatten()
                {
                    let buf =
                        smithay::backend::renderer::element::memory::MemoryRenderBuffer::from_slice(
                            layer_canvas.as_bytes(),
                            smithay::backend::allocator::Fourcc::Abgr8888,
                            (layer_canvas.width() as i32, layer_canvas.height() as i32),
                            1,
                            smithay::utils::Transform::Normal,
                            None,
                        );
                    next_kit.push((layer_rect, buf));
                }
                self.cached_kit_gen = kit_layers.generation;
                self.cached_kit_layers = next_kit;
            }
            for (layer_rect, buf) in &self.cached_kit_layers {
                if let Ok(elem) = MemoryRenderBufferRenderElement::from_buffer(
                    &mut gpu.renderer,
                    Point::<f64, Physical>::from((
                        layer_rect.x as f64 * scale,
                        layer_rect.y as f64 * scale,
                    )),
                    buf,
                    None,
                    None,
                    Some(SmSize::from((
                        layer_rect.width as i32,
                        layer_rect.height as i32,
                    ))),
                    Kind::Unspecified,
                ) {
                    elements.push(ShellRenderElement::Layer(elem));
                }
            }
            elements.reverse();

            match out_surf.compositor.render_frame(
                &mut gpu.renderer,
                &elements,
                clear,
                FrameFlags::DEFAULT,
            ) {
                Ok(res) => {
                    if !res.is_empty {
                        if let Err(err) = out_surf.compositor.queue_frame(()) {
                            eprintln!("dl-compositor(native): queue_frame error: {err}");
                        } else {
                            out_surf.pending_flip = true;
                            out_surf.needs_render = false;
                            self.compositor_state.frames_committed += 1;
                        }
                    } else {
                        out_surf.needs_render = false;
                    }
                }
                Err(err) => {
                    eprintln!("dl-compositor(native): render_frame error: {err}");
                }
            }
        }
    }

    fn mark_all_dirty(&mut self) {
        for gpu in self.gpus.values_mut() {
            for out in gpu.outputs.values_mut() {
                out.needs_render = true;
            }
        }
    }

    fn add_gpu(&mut self, dev_id: u64, path: PathBuf) {
        if self.gpus.contains_key(&dev_id) {
            return;
        }
        let fd = match self.session.open(
            &path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        ) {
            Ok(fd) => fd,
            Err(err) => {
                eprintln!(
                    "dl-compositor(native): failed to open {}: {err}",
                    path.display()
                );
                return;
            }
        };
        let drm_fd = DrmDeviceFd::new(DeviceFd::from(fd));
        let (drm, notifier) = match DrmDevice::new(drm_fd.clone(), true) {
            Ok(pair) => pair,
            Err(err) => {
                eprintln!(
                    "dl-compositor(native): DrmDevice init failed on {}: {err}",
                    path.display()
                );
                return;
            }
        };
        let gbm = match GbmDevice::new(drm_fd.clone()) {
            Ok(g) => g,
            Err(err) => {
                eprintln!(
                    "dl-compositor(native): GbmDevice init failed on {}: {err}",
                    path.display()
                );
                return;
            }
        };
        let egl_display = match unsafe { EGLDisplay::new(gbm.clone()) } {
            Ok(d) => d,
            Err(err) => {
                eprintln!(
                    "dl-compositor(native): EGLDisplay init failed on {}: {err}",
                    path.display()
                );
                return;
            }
        };
        let egl_ctx = match EGLContext::new(&egl_display) {
            Ok(c) => c,
            Err(err) => {
                eprintln!(
                    "dl-compositor(native): EGLContext init failed on {}: {err}",
                    path.display()
                );
                return;
            }
        };
        let mut renderer = match unsafe { GlesRenderer::new(egl_ctx) } {
            Ok(r) => r,
            Err(err) => {
                eprintln!(
                    "dl-compositor(native): GlesRenderer init failed on {}: {err}",
                    path.display()
                );
                return;
            }
        };
        let (gl_vendor, gl_renderer, gl_version, blur_pipeline) = renderer
            .with_context(|gl| unsafe {
                let qstr = |name: u32| -> String {
                    let p = gl.GetString(name);
                    if p.is_null() {
                        String::new()
                    } else {
                        std::ffi::CStr::from_ptr(p as *const std::ffi::c_char)
                            .to_string_lossy()
                            .into_owned()
                    }
                };
                let v = qstr(smithay::backend::renderer::gles::ffi::VENDOR);
                let r = qstr(smithay::backend::renderer::gles::ffi::RENDERER);
                let ver = qstr(smithay::backend::renderer::gles::ffi::VERSION);
                let pipe = HorizonBlurPipeline::init(gl).ok();
                (v, r, ver, pipe)
            })
            .unwrap_or_else(|_| (String::new(), String::new(), String::new(), None));
        let is_software = is_software_renderer_name(&gl_renderer);
        let hw_accel = !is_software;

        let exts = egl_display.extensions();
        let dmabuf_import = exts.iter().any(|e| e == "EGL_EXT_image_dma_buf_import");
        let dmabuf_modifiers = exts
            .iter()
            .any(|e| e == "EGL_EXT_image_dma_buf_import_modifiers");
        let explicit_sync = exts.iter().any(|e| e == "EGL_KHR_fence_sync");
        let formats: Vec<_> = egl_display
            .dmabuf_texture_formats()
            .iter()
            .copied()
            .collect();
        let blur_ok = hw_accel && blur_pipeline.is_some();
        eprintln!(
            "dl-compositor(native): opened {} atomic={} hw={} renderer='{}' dmabuf_import={} explicit_sync={} blur={} formats={}",
            path.display(),
            drm.is_atomic(),
            hw_accel,
            gl_renderer,
            dmabuf_import,
            explicit_sync,
            blur_ok,
            formats.len()
        );
        self.compositor_state.configure_backend_graphics_caps(
            hw_accel,
            blur_ok,
            dmabuf_import,
            explicit_sync,
            formats.clone(),
        );
        if let Some(run_dir) = env::var_os("XDG_RUNTIME_DIR") {
            let presenter_caps = PresenterCaps {
                dmabuf_import,
                dmabuf_modifiers,
                external_gpu_buffer_interop: false,
                explicit_sync,
                format_count: formats.len(),
            };
            let report = GpuDiagnosticsReport {
                active_backend: if is_software {
                    GpuBackendKind::SoftwareLlvmpipe
                } else {
                    GpuBackendKind::NativeLinux
                }
                .as_str()
                .to_string(),
                gpu_device: gl_renderer,
                driver_name: gl_vendor,
                driver_info: gl_version.clone(),
                vulkan_version: "external-probe".to_string(),
                gl_version,
                hardware_accelerated: hw_accel,
                blur_supported: blur_ok,
                dmabuf_import,
                dmabuf_modifiers,
                external_buffer_interop: false,
                explicit_sync,
                swap_with_damage: exts.iter().any(|e| e == "EGL_KHR_swap_buffers_with_damage"),
                presentation_mode: if drm.is_atomic() {
                    "drm-atomic-kms"
                } else {
                    "drm-legacy-kms"
                }
                .to_string(),
                zero_copy_path: presenter_caps
                    .classify_buffer_path(false, false)
                    .as_str()
                    .to_string(),
                refresh_mhz: self.compositor_state.output_info.refresh_mhz,
                format_count: formats.len(),
                fallback_reason: is_software
                    .then(|| "DRM EGL renderer reported software rasterizer".to_string()),
                ..Default::default()
            };
            crate::server::write_gpu_diagnostics(Path::new(&run_dir), &report.to_json());
        }

        let drm_token = match self
            .loop_handle
            .insert_source(notifier, move |ev, _, st| match ev {
                DrmEvent::VBlank(crtc_h) => {
                    if let Some(gpu) = st.gpus.get_mut(&dev_id) {
                        for out in gpu.outputs.values_mut() {
                            if out.crtc == crtc_h {
                                let _ = out.compositor.frame_submitted();
                                out.pending_flip = false;
                            }
                        }
                    }
                    st.render_gpu_outputs(dev_id);
                }
                DrmEvent::Error(err) => {
                    eprintln!("dl-compositor(native): DRM error on dev {dev_id}: {err}");
                }
            }) {
            Ok(tok) => tok,
            Err(err) => {
                eprintln!("dl-compositor(native): failed to insert DRM notifier: {err}");
                return;
            }
        };

        self.gpus.insert(
            dev_id,
            GpuDevice {
                path,
                drm,
                gbm,
                egl_display,
                renderer,
                blur_pipeline,
                drm_token,
                outputs: HashMap::new(),
            },
        );
        self.scan_gpu_connectors(dev_id);
        self.render_gpu_outputs(dev_id);
    }

    fn scan_gpu_connectors(&mut self, dev_id: u64) {
        let Some(gpu) = self.gpus.get_mut(&dev_id) else {
            return;
        };
        let Ok(res_handles) = gpu.drm.resource_handles() else {
            return;
        };

        let mut live_connected = Vec::new();
        let mut used_crtcs: Vec<crtc::Handle> = gpu.outputs.values().map(|o| o.crtc).collect();

        for &conn_h in res_handles.connectors() {
            let Ok(info) = gpu.drm.get_connector(conn_h, true) else {
                continue;
            };
            if info.state() != connector::State::Connected {
                continue;
            }
            live_connected.push(conn_h);
            if gpu.outputs.contains_key(&conn_h) {
                continue;
            }
            let Some(&mode) = info
                .modes()
                .iter()
                .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
                .or_else(|| info.modes().first())
            else {
                continue;
            };
            let mut chosen_crtc = None;
            for &enc_h in info.encoders() {
                if let Ok(enc) = gpu.drm.get_encoder(enc_h) {
                    for crtc_h in res_handles.filter_crtcs(enc.possible_crtcs()) {
                        if !used_crtcs.contains(&crtc_h) {
                            chosen_crtc = Some(crtc_h);
                            break;
                        }
                    }
                }
                if chosen_crtc.is_some() {
                    break;
                }
            }
            let Some(crtc_h) = chosen_crtc else {
                continue;
            };

            let drm_surface = match gpu.drm.create_surface(crtc_h, mode, &[conn_h]) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("dl-compositor(native): create_surface failed: {err}");
                    continue;
                }
            };
            let planes = drm_surface.planes().clone();
            let allocator = GbmAllocator::new(
                gpu.gbm.clone(),
                GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
            );
            let exporter = GbmFramebufferExporter::new(gpu.gbm.clone(), None);
            let render_formats = gpu.egl_display.dmabuf_render_formats().clone();
            let (mw, mh) = mode.size();
            let out_mode = OutputMode {
                size: (mw as i32, mh as i32).into(),
                refresh: mode.vrefresh() as i32 * 1000,
            };
            let next_out = DisplayPreset::Standard720.output_info(
                self.compositor_state.output_info.id,
                mw as u32,
                mh as u32,
                DisplayScaleOverride::Auto,
                (mode.vrefresh() as u32).max(30) * 1000,
                Rotation::Normal,
                Insets::zero(),
            );
            self.compositor_state
                .handle_command(HostCommand::UpdateOutput {
                    physical_size: next_out.physical_size,
                    size: next_out.logical_size,
                    scale_120: next_out.scale_120,
                    refresh_mhz: next_out.refresh_mhz,
                    rotation: next_out.rotation,
                    safe_area: next_out.safe_area,
                });
            self.compositor_state
                .output
                .change_current_state(Some(out_mode), None, None, None);

            let comp = match DrmCompositor::new(
                OutputModeSource::Auto(self.compositor_state.output.clone()),
                drm_surface,
                Some(planes),
                allocator,
                exporter,
                [Fourcc::Argb8888, Fourcc::Xrgb8888],
                render_formats,
                gpu.drm.cursor_size(),
                Some(gpu.gbm.clone()),
            ) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("dl-compositor(native): DrmCompositor init failed: {err}");
                    continue;
                }
            };
            used_crtcs.push(crtc_h);
            eprintln!(
                "dl-compositor(native): attached connector={:?}-{} crtc={:?} mode={}x{}@{}Hz",
                info.interface(),
                info.interface_id(),
                crtc_h,
                mw,
                mh,
                mode.vrefresh()
            );
            gpu.outputs.insert(
                conn_h,
                OutputSurface {
                    crtc: crtc_h,
                    compositor: comp,
                    pending_flip: false,
                    needs_render: true,
                },
            );
        }

        // Remove disconnected connectors cleanly on hotplug.
        let before = gpu.outputs.len();
        gpu.outputs
            .retain(|conn_h, _| live_connected.contains(conn_h));
        if gpu.outputs.len() < before {
            eprintln!(
                "dl-compositor(native): removed {} disconnected connector(s) on {}",
                before - gpu.outputs.len(),
                gpu.path.display()
            );
        }
        self.refresh_output_caps();
    }

    fn remove_gpu(&mut self, dev_id: u64) {
        if let Some(mut gpu) = self.gpus.remove(&dev_id) {
            if let Some(pipe) = gpu.blur_pipeline.take() {
                let _ = gpu.renderer.with_context(|gl| unsafe { pipe.destroy(gl) });
            }
            self.loop_handle.remove(gpu.drm_token);
            eprintln!("dl-compositor(native): removed GPU {}", gpu.path.display());
            self.refresh_output_caps();
        }
    }

    fn spawn_xwayland_if_available(&mut self) {
        if find_xwayland(env::var_os("PATH").as_deref()).is_none() {
            eprintln!(
                "dl-compositor(native): Xwayland binary not installed; skipping X11 compatibility"
            );
            return;
        }
        match XWayland::spawn(
            &self.display_handle,
            None,
            std::iter::empty::<(&str, &str)>(),
            true,
            Stdio::null(),
            Stdio::null(),
            |_| {},
        ) {
            Ok((xw, _client)) => {
                let _ = self.loop_handle.insert_source(xw, |ev, _, st| match ev {
                    XWaylandEvent::Ready {
                        display_number,
                        x11_socket: _,
                    } => {
                        st.xwayland_display = Some(display_number);
                        st.xwayland_backoff.record_success();
                        env::set_var("DISPLAY", format!(":{display_number}"));
                        eprintln!(
                            "dl-compositor(native): Xwayland ready on DISPLAY=:{display_number}"
                        );
                    }
                    XWaylandEvent::Error => {
                        st.xwayland_display = None;
                        st.xwayland_active = None;
                        if let Some(delay) = st.xwayland_backoff.record_failure() {
                            eprintln!(
                                "dl-compositor(native): Xwayland exited; retrying in {:?}",
                                delay
                            );
                            let _ = st.loop_handle.insert_source(
                                Timer::from_duration(delay),
                                |_, _, s| {
                                    s.spawn_xwayland_if_available();
                                    TimeoutAction::Drop
                                },
                            );
                        } else {
                            eprintln!("dl-compositor(native): Xwayland exceeded restart budget");
                        }
                    }
                });
            }
            Err(err) => {
                eprintln!("dl-compositor(native): failed to spawn Xwayland: {err}");
            }
        }
    }

    fn handle_libinput_event(&mut self, event: InputEvent<LibinputInputBackend>) {
        let t = self.now_ms();
        let lw = self.compositor_state.output_info.logical_size.width.max(1) as f64;
        let lh = self.compositor_state.output_info.logical_size.height.max(1) as f64;
        match event {
            InputEvent::DeviceAdded { device } => {
                if device.has_capability(DeviceCapability::Touch.into()) {
                    self.compositor_state.capabilities.input.touch = true;
                }
                if device.has_capability(DeviceCapability::Pointer.into()) {
                    self.compositor_state.capabilities.input.pointer = true;
                }
                if device.has_capability(DeviceCapability::Keyboard.into()) {
                    self.compositor_state.capabilities.input.keyboard = true;
                }
                if device.has_capability(DeviceCapability::TabletTool.into()) {
                    self.compositor_state.capabilities.input.stylus = true;
                }
                self.compositor_state.shell.capabilities.input =
                    self.compositor_state.capabilities.input;
            }
            InputEvent::Keyboard { event } => {
                let evdev_code = event.key_code().raw().saturating_sub(8);
                let pressed = event.state() == KeyState::Pressed;
                self.compositor_state.handle_command(HostCommand::Key {
                    evdev_keycode: evdev_code,
                    pressed,
                    time_ms: t,
                });
            }
            InputEvent::PointerMotion { event } => {
                let d = event.delta();
                self.pointer_pos.0 = (self.pointer_pos.0 + d.x).clamp(0.0, lw);
                self.pointer_pos.1 = (self.pointer_pos.1 + d.y).clamp(0.0, lh);
                self.compositor_state
                    .handle_command(HostCommand::PointerMotion {
                        x: self.pointer_pos.0,
                        y: self.pointer_pos.1,
                        time_ms: t,
                    });
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let p = event.position_transformed(SmSize::from((lw as i32, lh as i32)));
                self.pointer_pos = (p.x, p.y);
                self.compositor_state
                    .handle_command(HostCommand::PointerMotion {
                        x: p.x,
                        y: p.y,
                        time_ms: t,
                    });
            }
            InputEvent::PointerButton { event } => {
                self.compositor_state
                    .handle_command(HostCommand::PointerButton {
                        button: event.button_code(),
                        pressed: event.state() == ButtonState::Pressed,
                        time_ms: t,
                    });
            }
            InputEvent::PointerAxis { event } => {
                let h = event
                    .amount(Axis::Horizontal)
                    .or_else(|| {
                        event
                            .amount_v120(Axis::Horizontal)
                            .map(|v| v / 120.0 * 15.0)
                    })
                    .unwrap_or(0.0);
                let v = event
                    .amount(Axis::Vertical)
                    .or_else(|| event.amount_v120(Axis::Vertical).map(|v| v / 120.0 * 15.0))
                    .unwrap_or(0.0);
                let dh = if event.source() == AxisSource::Wheel {
                    event.amount_v120(Axis::Horizontal).unwrap_or(0.0).round() as i32
                } else {
                    0
                };
                let dv = if event.source() == AxisSource::Wheel {
                    event.amount_v120(Axis::Vertical).unwrap_or(0.0).round() as i32
                } else {
                    0
                };
                self.compositor_state
                    .handle_command(HostCommand::PointerAxis {
                        horizontal: h,
                        vertical: v,
                        discrete_h: dh,
                        discrete_v: dv,
                        time_ms: t,
                    });
            }
            InputEvent::TouchDown { event } => {
                let p = event.position_transformed(SmSize::from((lw as i32, lh as i32)));
                self.compositor_state
                    .handle_command(HostCommand::TouchDown {
                        slot: i32::from(event.slot()),
                        x: p.x,
                        y: p.y,
                        time_ms: t,
                    });
            }
            InputEvent::TouchMotion { event } => {
                let p = event.position_transformed(SmSize::from((lw as i32, lh as i32)));
                self.compositor_state
                    .handle_command(HostCommand::TouchMotion {
                        slot: i32::from(event.slot()),
                        x: p.x,
                        y: p.y,
                        time_ms: t,
                    });
            }
            InputEvent::TouchUp { event } => {
                self.compositor_state.handle_command(HostCommand::TouchUp {
                    slot: i32::from(event.slot()),
                    time_ms: t,
                });
            }
            InputEvent::TouchCancel { .. } => {
                self.compositor_state
                    .handle_command(HostCommand::TouchCancel);
            }
            _ => {}
        }
        self.mark_all_dirty();
    }
}

/// Runs the genuine bare-metal native Linux TTY Wayland compositor session.
pub fn run_native_tty(run_dir: &Path, socket_name: &str) -> io::Result<()> {
    fs::create_dir_all(run_dir)?;
    let _ = fs::set_permissions(run_dir, fs::Permissions::from_mode(0o700));
    if let Some(xkb_root) = ensure_xkb_config_root(run_dir)? {
        if env::var_os("XKB_CONFIG_ROOT").is_none() {
            env::set_var("XKB_CONFIG_ROOT", &xkb_root);
        }
    }

    let (session, notifier) = LibSeatSession::new()
        .map_err(|e| io::Error::other(format!("libseat session open failed: {e}")))?;
    let seat_name = session.seat();
    eprintln!("dl-compositor(native): acquired seat '{seat_name}' via libseat");

    let udev = UdevBackend::new(&seat_name)
        .map_err(|e| io::Error::other(format!("udev init failed: {e}")))?;
    let initial_gpus: Vec<(u64, PathBuf)> = udev
        .device_list()
        .map(|(id, p)| (id, p.to_path_buf()))
        .collect();

    let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
    libinput
        .udev_assign_seat(&seat_name)
        .map_err(|()| io::Error::other("libinput udev_assign_seat failed"))?;
    let libinput_backend = LibinputInputBackend::new(libinput.clone());

    let socket_path = run_dir.join(socket_name);
    if socket_path.exists() {
        fs::remove_file(&socket_path)?;
    }
    let listener = UnixListener::bind(&socket_path)?;
    listener.set_nonblocking(true)?;
    let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600));

    let mut display: Display<DlCompositorState> =
        Display::new().map_err(|e| io::Error::other(format!("display init: {e}")))?;
    let mut dh = display.handle();
    let probe = LinuxHostProbe::detect();
    let caps: PlatformCapabilities = probe.to_capabilities();
    let initial_output = DisplayPreset::Standard720.output_info(
        1,
        1280,
        720,
        DisplayScaleOverride::Auto,
        60_000,
        Rotation::Normal,
        Insets::zero(),
    );
    let comp_state =
        DlCompositorState::new(&dh, initial_output, caps, None).map_err(io::Error::other)?;

    let mut event_loop: EventLoop<'static, NativeLoopState> =
        EventLoop::try_new().map_err(|e| io::Error::other(format!("calloop init: {e}")))?;
    let loop_handle = event_loop.handle();

    let display_fd: OwnedFd = unsafe {
        let raw = display.backend().poll_fd().as_raw_fd();
        let dup = libc_dup_cloexec(raw)?;
        OwnedFd::from_raw_fd(dup)
    };

    let mut state = NativeLoopState {
        compositor_state: comp_state,
        display,
        display_handle: dh.clone(),
        session,
        libinput,
        gpus: HashMap::new(),
        loop_handle: loop_handle.clone(),
        xwayland_display: None,
        xwayland_active: None,
        xwayland_backoff: RestartBackoff::new(5, 500, 8000),
        pointer_pos: (640.0, 360.0),
        start_time: Instant::now(),
        should_stop: false,
        last_scene: Vec::new(),
        last_buf_scale: 0,
        cached_layers: Vec::new(),
        cached_kit_gen: u64::MAX,
        cached_kit_layers: Vec::new(),
    };

    // Wayland socket listener with SO_PEERCRED same-UID guard.
    let mut dh_accept = dh.clone();
    loop_handle
        .insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            move |_, sock, st| {
                loop {
                    match sock.accept() {
                        Ok((stream, _)) => {
                            if !verify_peer_same_uid(&stream) {
                                continue;
                            }
                            let _ = stream.set_nonblocking(true);
                            if dh_accept
                                .insert_client(stream, Arc::new(ClientState::default()))
                                .is_ok()
                            {
                                st.compositor_state.clients_connected += 1;
                                st.mark_all_dirty();
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => break,
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| io::Error::other(format!("insert listener: {e}")))?;

    // Wayland client request dispatch.
    loop_handle
        .insert_source(
            Generic::new(
                unsafe { BorrowedFd::borrow_raw(display_fd.as_raw_fd()) },
                Interest::READ,
                Mode::Level,
            ),
            |_, _, st| {
                let _ = st.display.dispatch_clients(&mut st.compositor_state);
                let _ = st.display.flush_clients();
                st.mark_all_dirty();
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| io::Error::other(format!("insert display: {e}")))?;

    // libseat VT pause / resume lifecycle.
    loop_handle
        .insert_source(notifier, |ev, _, st| match ev {
            SessionEvent::PauseSession => {
                st.libinput.suspend();
                for gpu in st.gpus.values_mut() {
                    gpu.drm.pause();
                }
                eprintln!("dl-compositor(native): session paused");
            }
            SessionEvent::ActivateSession => {
                let _ = st.libinput.resume();
                let ids: Vec<u64> = st.gpus.keys().copied().collect();
                for id in ids {
                    if let Some(gpu) = st.gpus.get_mut(&id) {
                        let _ = gpu.drm.activate(true);
                        for out in gpu.outputs.values_mut() {
                            let _ = out.compositor.reset_state();
                            out.pending_flip = false;
                            out.needs_render = true;
                        }
                    }
                    st.render_gpu_outputs(id);
                }
                eprintln!("dl-compositor(native): session activated");
            }
        })
        .map_err(|e| io::Error::other(format!("insert libseat notifier: {e}")))?;

    // libinput real device events.
    loop_handle
        .insert_source(libinput_backend, |ev, _, st| {
            st.handle_libinput_event(ev);
        })
        .map_err(|e| io::Error::other(format!("insert libinput: {e}")))?;

    // udev DRM GPU discovery & hotplug.
    loop_handle
        .insert_source(udev, |ev, _, st| match ev {
            UdevEvent::Added { device_id, path } => {
                st.add_gpu(device_id, path);
            }
            UdevEvent::Changed { device_id } => {
                st.scan_gpu_connectors(device_id);
                st.render_gpu_outputs(device_id);
            }
            UdevEvent::Removed { device_id } => {
                st.remove_gpu(device_id);
            }
        })
        .map_err(|e| io::Error::other(format!("insert udev: {e}")))?;

    // Attach initial GPUs + optional rootless Xwayland.
    for (id, path) in initial_gpus {
        state.add_gpu(id, path);
    }
    state.spawn_xwayland_if_available();

    eprintln!(
        "dl-compositor(native): listening at {} (outputs={})",
        socket_path.display(),
        state.connected_output_count()
    );

    while !state.should_stop && !state.compositor_state.should_stop {
        event_loop
            .dispatch(Some(std::time::Duration::from_millis(16)), &mut state)
            .map_err(|e| io::Error::other(format!("event loop: {e}")))?;
        let gpu_ids: Vec<u64> = state.gpus.keys().copied().collect();
        for id in gpu_ids {
            state.render_gpu_outputs(id);
        }
        let _ = dh.flush_clients();
    }

    let gpu_ids: Vec<u64> = state.gpus.keys().copied().collect();
    for id in gpu_ids {
        state.remove_gpu(id);
    }
    drop(display_fd);
    let _ = fs::remove_file(&socket_path);
    Ok(())
}

extern "C" {
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

fn libc_dup_cloexec(fd: i32) -> io::Result<i32> {
    const F_DUPFD_CLOEXEC: i32 = 1030;
    let dup = unsafe { fcntl(fd, F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(dup)
    }
}
