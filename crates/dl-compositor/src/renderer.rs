//! Platform-agnostic EGL/GLES2 presenter for `dl-compositor`.
//!
//! Initializes an EGL display/context against `EGL_DEFAULT_DISPLAY` using
//! Smithay's `ffi::egl` loader (zero link-time `libEGL` dependency).
//! Rasterizes contiguous `dl-shell` chrome spans (anti-aliased SDF rounded
//! rectangles, borders, and crisp scaled bitmap text) into cached
//! `MemoryRenderBuffer` layers interleaved in exact z-order with real Wayland
//! client surface textures using `OutputDamageTracker`.

use std::ffi::c_void;
use std::sync::Arc;

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode};
use dl_shell::SceneCommand;
use dl_ui::{Canvas, PixelFormat};
use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::display::EGLDisplayHandle;
use smithay::backend::egl::ffi;
use smithay::backend::egl::native::EGLNativeSurface;
use smithay::backend::egl::{EGLContext, EGLDisplay, EGLError, EGLSurface};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Bind, Color32F};
use smithay::output::Output;
use smithay::utils::{Physical, Point, Scale, Size as SmSize, Transform};

use crate::state::DlCompositorState;

const EGL_RED_SIZE: i32 = 0x3024;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_ALPHA_SIZE: i32 = 0x3021;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_WINDOW_BIT: i32 = 0x0004;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
const EGL_NONE: i32 = 0x3038;

smithay::backend::renderer::element::render_elements! {
    pub(crate) ShellRenderElement<=GlesRenderer>;
    Layer=MemoryRenderBufferRenderElement<GlesRenderer>,
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
}

enum CachedLayer {
    Chrome {
        logical_pos: (i32, i32),
        logical_size: (i32, i32),
        buffer: MemoryRenderBuffer,
    },
    WindowSlot {
        window_id: dl_core::WindowId,
        dest: Rect,
        in_overview: bool,
    },
}

fn to_color32f(c: ColorRgba) -> Color32F {
    let a = c.a as f32 / 255.0;
    Color32F::new(
        (c.r as f32 / 255.0) * a,
        (c.g as f32 / 255.0) * a,
        (c.b as f32 / 255.0) * a,
        a,
    )
}

/// Wrapper for an opaque host native window (`ANativeWindow*` on Android).
struct RawNativeWindow {
    ptr: *mut c_void,
}

// SAFETY: ownership/lifetime of `ptr` is coordinated exclusively with the host
// adapter before sending `DetachNativeWindow` (which drops `EGLSurface` synchronously
// on the compositor loop before returning or before the host releases the window).
unsafe impl Send for RawNativeWindow {}

unsafe impl EGLNativeSurface for RawNativeWindow {
    unsafe fn create(
        &self,
        display: &Arc<EGLDisplayHandle>,
        config_id: ffi::egl::types::EGLConfig,
    ) -> Result<*const c_void, EGLError> {
        let surf = ffi::egl::CreateWindowSurface(***display, config_id, self.ptr as *const _, std::ptr::null());
        if surf == ffi::egl::NO_SURFACE {
            Err(EGLError::BadSurface)
        } else {
            Ok(surf)
        }
    }
}

pub struct EglPresenter {
    egl_display_raw: ffi::egl::types::EGLDisplay,
    egl_config_raw: ffi::egl::types::EGLConfig,
    egl_context_raw: ffi::egl::types::EGLContext,
    display: EGLDisplay,
    surface: Option<EGLSurface>,
    renderer: GlesRenderer,
    damage_tracker: OutputDamageTracker,
    clear_color: Color32F,
    last_scene: Vec<SceneCommand>,
    last_buf_scale: i32,
    cached_layers: Vec<CachedLayer>,
}

impl EglPresenter {
    pub fn new(output: &Output, mode: ThemeMode) -> Result<Self, String> {
        // SAFETY: Smithay loads libEGL.so via libloading and initializes function pointers.
        unsafe {
            let _ = ffi::make_sure_egl_is_loaded()
                .map_err(|e| format!("failed to load libEGL.so: {e}"))?;

            let dpy = ffi::egl::GetDisplay(ffi::egl::DEFAULT_DISPLAY);
            if dpy == ffi::egl::NO_DISPLAY {
                return Err(String::from("eglGetDisplay(DEFAULT_DISPLAY) returned NO_DISPLAY"));
            }
            let mut major = 0;
            let mut minor = 0;
            if ffi::egl::Initialize(dpy, &mut major, &mut minor) == 0 {
                return Err(String::from("eglInitialize failed"));
            }

            let attribs = [
                EGL_SURFACE_TYPE, EGL_WINDOW_BIT,
                EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
                EGL_RED_SIZE, 8,
                EGL_GREEN_SIZE, 8,
                EGL_BLUE_SIZE, 8,
                EGL_ALPHA_SIZE, 8,
                EGL_NONE,
            ];
            let mut config: ffi::egl::types::EGLConfig = std::ptr::null();
            let mut num_configs = 0;
            if ffi::egl::ChooseConfig(dpy, attribs.as_ptr(), &mut config, 1, &mut num_configs) == 0
                || num_configs < 1
                || config.is_null()
            {
                let _ = ffi::egl::Terminate(dpy);
                return Err(String::from("eglChooseConfig found no RGBA8 GLES2 window config"));
            }

            let ctx_attrs_gles3 = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
            let ctx_attrs_gles2 = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
            let mut ctx = ffi::egl::CreateContext(dpy, config, ffi::egl::NO_CONTEXT, ctx_attrs_gles3.as_ptr());
            if ctx == ffi::egl::NO_CONTEXT {
                ctx = ffi::egl::CreateContext(dpy, config, ffi::egl::NO_CONTEXT, ctx_attrs_gles2.as_ptr());
            }
            if ctx == ffi::egl::NO_CONTEXT {
                let _ = ffi::egl::Terminate(dpy);
                return Err(String::from("eglCreateContext failed for GLES3 and GLES2"));
            }

            let display = EGLDisplay::from_raw(dpy, config)
                .map_err(|e| format!("EGLDisplay::from_raw failed: {e}"))?;
            let egl_ctx = EGLContext::from_raw(dpy, config, ctx)
                .map_err(|e| format!("EGLContext::from_raw failed: {e}"))?;
            let renderer = GlesRenderer::new(egl_ctx)
                .map_err(|e| format!("GlesRenderer::new failed: {e}"))?;

            let bg = DesignTokens::for_mode(mode).background;
            Ok(Self {
                egl_display_raw: dpy,
                egl_config_raw: config,
                egl_context_raw: ctx,
                display,
                surface: None,
                renderer,
                damage_tracker: OutputDamageTracker::from_output(output),
                clear_color: to_color32f(bg),
                last_scene: Vec::new(),
                last_buf_scale: 0,
                cached_layers: Vec::new(),
            })
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.clear_color = to_color32f(DesignTokens::for_mode(mode).background);
        self.last_scene.clear();
    }

    /// Attaches a native host window (`ANativeWindow*` on Android).
    ///
    /// # Safety
    ///
    /// `native_window` must be non-null and remain valid until `detach_surface()`
    /// completes or this `EglPresenter` is dropped.
    pub unsafe fn attach_native_window(&mut self, output: &Output, native_window: *mut c_void) -> Result<(), String> {
        if native_window.is_null() {
            return Err(String::from("null native window"));
        }
        self.detach_surface();
        let pf = self
            .renderer
            .egl_context()
            .pixel_format()
            .ok_or_else(|| String::from("EGLContext has no pixel_format"))?;
        let surface = EGLSurface::new(
            &self.display,
            pf,
            self.egl_config_raw,
            RawNativeWindow { ptr: native_window },
        )
        .map_err(|e| format!("EGLSurface::new failed: {e}"))?;
        self.surface = Some(surface);
        self.damage_tracker = OutputDamageTracker::from_output(output);
        self.last_scene.clear();
        Ok(())
    }

    pub fn detach_surface(&mut self) {
        self.surface = None;
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    fn rebuild_layers(&mut self, scene: &[SceneCommand], buf_scale: i32) {
        let mut layers = Vec::new();
        let mut pending: Vec<&SceneCommand> = Vec::new();
        let flush_pending = |pending: &mut Vec<&SceneCommand>, layers: &mut Vec<CachedLayer>| {
            if pending.is_empty() {
                return;
            }
            if let Some(layer) = rasterize_span(pending, buf_scale) {
                layers.push(layer);
            }
            pending.clear();
        };

        for cmd in scene {
            match cmd {
                SceneCommand::WindowSurfaceSlot { window_id, dest, in_overview, .. } => {
                    flush_pending(&mut pending, &mut layers);
                    layers.push(CachedLayer::WindowSlot {
                        window_id: *window_id,
                        dest: *dest,
                        in_overview: *in_overview,
                    });
                }
                _ => pending.push(cmd),
            }
        }
        flush_pending(&mut pending, &mut layers);
        self.cached_layers = layers;
    }

    /// Composites `dl-shell` chrome and real Wayland client windows onto the
    /// attached `EGLSurface` with damage tracking.
    pub fn render_scene(&mut self, state: &DlCompositorState) -> Result<bool, String> {
        if self.surface.is_none() {
            return Ok(false);
        }
        let scale = state.output.current_scale().fractional_scale();
        let buf_scale = if scale >= 1.75 { 2 } else { 1 };
        let scene = state.build_shell_scene();
        if scene != self.last_scene || buf_scale != self.last_buf_scale {
            self.rebuild_layers(&scene, buf_scale);
            self.last_scene = scene;
            self.last_buf_scale = buf_scale;
        }
        self.clear_color = to_color32f(state.shell.tokens().background);

        let mut back_to_front: Vec<ShellRenderElement> = Vec::with_capacity(self.cached_layers.len());
        for layer in &self.cached_layers {
            match layer {
                CachedLayer::Chrome { logical_pos, logical_size, buffer } => {
                    let loc = Point::<f64, Physical>::from((
                        logical_pos.0 as f64 * scale,
                        logical_pos.1 as f64 * scale,
                    ));
                    let elem = MemoryRenderBufferRenderElement::from_buffer(
                        &mut self.renderer,
                        loc,
                        buffer,
                        None,
                        None,
                        Some(SmSize::from(*logical_size)),
                        Kind::Unspecified,
                    )
                    .map_err(|e| format!("upload shell chrome buffer: {e}"))?;
                    back_to_front.push(ShellRenderElement::Layer(elem));
                }
                CachedLayer::WindowSlot { window_id, dest, in_overview } => {
                    if let Some(win) = state.window_element(*window_id) {
                        let win_scale = if *in_overview {
                            let base_w = state.wm.window(*window_id).map(|w| w.geometry.width).unwrap_or(dest.width).max(1) as f64;
                            let base_h = state.wm.window(*window_id).map(|w| w.geometry.height).unwrap_or(dest.height).max(1) as f64;
                            let fit = (dest.width as f64 / base_w).min(dest.height as f64 / base_h).clamp(0.1, 1.0);
                            scale * fit
                        } else {
                            scale
                        };
                        let loc = Point::<i32, Physical>::from((
                            (dest.x as f64 * scale).round() as i32,
                            (dest.y as f64 * scale).round() as i32,
                        ));
                        let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
                            win.render_elements(&mut self.renderer, loc, Scale::from(win_scale), 1.0);
                        for elem in elems.into_iter().rev() {
                            back_to_front.push(ShellRenderElement::Surface(elem));
                        }
                    }
                }
            }
        }
        back_to_front.reverse();

        let Some(ref mut egl_surface) = self.surface else {
            return Ok(false);
        };
        let age = egl_surface.buffer_age().unwrap_or(0).max(0) as usize;
        let mut fb = self
            .renderer
            .bind(egl_surface)
            .map_err(|e| format!("renderer.bind failed: {e}"))?;
        let result = self
            .damage_tracker
            .render_output(&mut self.renderer, &mut fb, age, &back_to_front, self.clear_color)
            .map_err(|e| format!("render_output failed: {e}"))?;
        drop(fb);
        if result.damage.is_none() {
            return Ok(false);
        }
        let mut damage = result.damage.cloned();
        egl_surface
            .swap_buffers(damage.as_deref_mut())
            .map_err(|e| format!("swap_buffers failed: {e}"))?;
        Ok(true)
    }
}

fn cmd_rect(cmd: &SceneCommand) -> Option<Rect> {
    match cmd {
        SceneCommand::RoundedRect { rect, .. } | SceneCommand::Text { rect, .. } => Some(*rect),
        SceneCommand::WindowSurfaceSlot { .. } => None,
    }
}

fn rasterize_span(cmds: &[&SceneCommand], buf_scale: i32) -> Option<CachedLayer> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for cmd in cmds {
        if let Some(r) = cmd_rect(cmd) {
            if r.width == 0 || r.height == 0 {
                continue;
            }
            min_x = min_x.min(r.x);
            min_y = min_y.min(r.y);
            max_x = max_x.max(r.right());
            max_y = max_y.max(r.bottom());
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let lw = (max_x - min_x).max(1) as usize;
    let lh = (max_y - min_y).max(1) as usize;
    let bs = buf_scale.max(1) as usize;
    let mut canvas = Canvas::new(lw * bs, lh * bs, PixelFormat::RgbaPremul);

    for cmd in cmds {
        match cmd {
            SceneCommand::RoundedRect { rect, color, border, radius, .. } => {
                canvas.fill_rounded_rect(
                    Rect::new(
                        (rect.x - min_x) * bs as i32,
                        (rect.y - min_y) * bs as i32,
                        rect.width * bs as u32,
                        rect.height * bs as u32,
                    ),
                    (*radius as f32) * bs as f32,
                    *color,
                    *border,
                );
            }
            SceneCommand::Text { rect, text, color, centered, dimmed } => {
                let mut col = *color;
                if *dimmed {
                    col.a = col.a.saturating_mul(2) / 3;
                }
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                let text_scale = bs;
                if *centered {
                    canvas.draw_text_centered(Rect::new(rx, ry, rw, rh), text, col, text_scale);
                } else {
                    let ty = ry + (rh.saturating_sub(7 * text_scale as u32) as i32) / 2;
                    canvas.draw_text(rx + (4 * bs as i32), ty, text, col, text_scale, Some(rw.saturating_sub(8 * bs as u32)));
                }
            }
            SceneCommand::WindowSurfaceSlot { .. } => {}
        }
    }

    let buffer = MemoryRenderBuffer::from_slice(
        canvas.as_bytes(),
        Fourcc::Abgr8888,
        (canvas.width() as i32, canvas.height() as i32),
        buf_scale.max(1),
        Transform::Normal,
        None,
    );
    Some(CachedLayer::Chrome {
        logical_pos: (min_x, min_y),
        logical_size: (lw as i32, lh as i32),
        buffer,
    })
}

impl Drop for EglPresenter {
    fn drop(&mut self) {
        self.surface = None;
        // SAFETY: EGLDisplay::from_raw does not call eglTerminate; clean up after surface/renderer drop.
        unsafe {
            let _ = ffi::egl::MakeCurrent(
                self.egl_display_raw,
                ffi::egl::NO_SURFACE,
                ffi::egl::NO_SURFACE,
                ffi::egl::NO_CONTEXT,
            );
            let _ = ffi::egl::DestroyContext(self.egl_display_raw, self.egl_context_raw);
            let _ = ffi::egl::Terminate(self.egl_display_raw);
        }
    }
}
