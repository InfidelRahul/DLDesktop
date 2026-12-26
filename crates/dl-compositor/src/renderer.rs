//! Platform-agnostic EGL/GLES2 presenter for `dl-compositor`.
//!
//! Initializes an EGL display/context against `EGL_DEFAULT_DISPLAY` using
//! Smithay's `ffi::egl` loader (which loads system `libEGL.so` dynamically —
//! zero link-time `libEGL` dependency). Host adapters attach and detach an
//! opaque native window handle (`ANativeWindow*` on Android) without tearing
//! down the `GlesRenderer`, `EGLContext`, or connected Wayland clients.

use std::ffi::c_void;
use std::sync::Arc;

use dl_core::{DesignTokens, ThemeMode};
use smithay::backend::egl::display::EGLDisplayHandle;
use smithay::backend::egl::ffi;
use smithay::backend::egl::native::EGLNativeSurface;
use smithay::backend::egl::{EGLContext, EGLDisplay, EGLError, EGLSurface};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Bind, Color32F};
use smithay::desktop::space::render_output;
use smithay::desktop::{Space, Window};
use smithay::output::Output;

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

/// Wrapper for an opaque host native window (`ANativeWindow*` on Android).
struct RawNativeWindow {
    ptr: *mut c_void,
}

// Safety: ownership/lifetime of `ptr` is coordinated exclusively with the host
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
}

impl EglPresenter {
    /// Initializes an EGL display, GLES context, and Smithay `GlesRenderer`.
    /// Does not require a native window surface yet; call `attach_native_window`
    /// once the host window becomes available.
    pub fn new(output: &Output, mode: ThemeMode) -> Result<Self, String> {
        // Safety: Smithay loads libEGL.so via libloading and initializes function pointers.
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
            let clear_color = Color32F::new(
                bg.r as f32 / 255.0,
                bg.g as f32 / 255.0,
                bg.b as f32 / 255.0,
                1.0,
            );
            Ok(Self {
                egl_display_raw: dpy,
                egl_config_raw: config,
                egl_context_raw: ctx,
                display,
                surface: None,
                renderer,
                damage_tracker: OutputDamageTracker::from_output(output),
                clear_color,
            })
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        let bg = DesignTokens::for_mode(mode).background;
        self.clear_color = Color32F::new(
            bg.r as f32 / 255.0,
            bg.g as f32 / 255.0,
            bg.b as f32 / 255.0,
            1.0,
        );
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
        Ok(())
    }

    /// Drops the current `EGLSurface` without destroying the GLES context or clients.
    pub fn detach_surface(&mut self) {
        self.surface = None;
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// Composites the desktop `Space<Window>` onto the attached `EGLSurface` using
    /// damage tracking and swaps buffers. Returns `Ok(true)` if a frame was swapped.
    pub fn render_frame(&mut self, output: &Output, space: &Space<Window>) -> Result<bool, String> {
        let Some(ref mut egl_surface) = self.surface else {
            return Ok(false);
        };
        let age = egl_surface.buffer_age().unwrap_or(0).max(0) as usize;
        let mut fb = self
            .renderer
            .bind(egl_surface)
            .map_err(|e| format!("renderer.bind failed: {e}"))?;
        let result = render_output(
            output,
            &mut self.renderer,
            &mut fb,
            1.0,
            age,
            [space],
            &[] as &[WaylandSurfaceRenderElement<GlesRenderer>],
            &mut self.damage_tracker,
            self.clear_color,
        )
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

impl Drop for EglPresenter {
    fn drop(&mut self) {
        self.surface = None;
        // EGLDisplay::from_raw does not call eglTerminate; clean up manually after surface/renderer drop.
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
