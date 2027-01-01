//! Platform-agnostic EGL/GLES2 presenter for `dl-compositor`.
//!
//! Initializes an EGL display/context against `EGL_DEFAULT_DISPLAY` using
//! Smithay's `ffi::egl` loader (zero link-time `libEGL` dependency).
//! Rasterizes contiguous `dl-shell` chrome spans (anti-aliased SDF rounded
//! rectangles, borders, and crisp scaled bitmap text) into cached
//! `MemoryRenderBuffer` layers interleaved in exact z-order with real Wayland
//! client surface textures using `OutputDamageTracker`.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::sync::Arc;
use std::time::Instant;

use dl_core::{ColorRgba, Rect, ThemeMode};
use dl_design::{AppearancePreference, DesignSystem};
use dl_graphics::{
    is_software_renderer_name, BufferFlowStage, ExtendedRenderMetrics, FramePacer, GpuBackendKind,
    GpuDiagnosticsReport, HORIZON_FRAG_GLES2, HORIZON_VERT_GLES2,
};
use dl_shell::SceneCommand;
use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::display::EGLDisplayHandle;
use smithay::backend::egl::ffi;
use smithay::backend::egl::native::EGLNativeSurface;
use smithay::backend::egl::{EGLContext, EGLDisplay, EGLError, EGLSurface};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::backend::renderer::gles::ffi as gles_ffi;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Bind, Color32F};
use smithay::output::Output;
use smithay::utils::{Physical, Point, Scale, Size as SmSize, Transform};

use crate::chrome::rasterize_span_to_canvas;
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

pub(crate) enum CachedLayer {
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

pub(crate) fn to_color32f(c: ColorRgba) -> Color32F {
    let a = c.a as f32 / 255.0;
    Color32F::new(
        (c.r as f32 / 255.0) * a,
        (c.g as f32 / 255.0) * a,
        (c.b as f32 / 255.0) * a,
        a,
    )
}

/// Wrapper for an opaque host native window handle (`EGLNativeWindowType`, etc.).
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
        let surf = ffi::egl::CreateWindowSurface(
            ***display,
            config_id,
            self.ptr as *const _,
            std::ptr::null(),
        );
        if surf == ffi::egl::NO_SURFACE {
            Err(EGLError::BadSurface)
        } else {
            Ok(surf)
        }
    }
}

/// Compiled Horizon Glass GLES2 program backing two-pass separable Gaussian
/// backdrop blur and dual-texture refraction on Smithay's `GlesRenderer`.
pub(crate) struct HorizonBlurPipeline {
    program: c_uint,
    a_pos: c_int,
    u_rect: c_int,
    u_viewport: c_int,
    u_uv_rect: c_int,
    u_tex: c_int,
    u_sharp_tex: c_int,
    u_swizzle: c_int,
    u_rect_size: c_int,
    u_radius: c_int,
    u_blur_dir: c_int,
    u_tint: c_int,
    u_adaptive_tint: c_int,
    u_sharp_uv: c_int,
    u_blur_mix: c_int,
    u_top_hl: c_int,
    u_lighting: c_int,
}

impl HorizonBlurPipeline {
    unsafe fn compile_shader(
        gl: &gles_ffi::Gles2,
        ty: c_uint,
        src: &[u8],
    ) -> Result<c_uint, String> {
        let sh = gl.CreateShader(ty);
        let ptr = src.as_ptr() as *const c_char;
        let len = (src.len().saturating_sub(1)) as c_int;
        gl.ShaderSource(sh, 1, &ptr, &len);
        gl.CompileShader(sh);
        let mut ok: c_int = 0;
        gl.GetShaderiv(sh, gles_ffi::COMPILE_STATUS, &mut ok);
        if ok == 0 {
            let mut log = vec![0u8; 512];
            let mut out_len: c_int = 0;
            gl.GetShaderInfoLog(
                sh,
                log.len() as c_int,
                &mut out_len,
                log.as_mut_ptr() as *mut c_char,
            );
            gl.DeleteShader(sh);
            let msg = String::from_utf8_lossy(&log[..out_len.max(0) as usize]).into_owned();
            return Err(format!("shader compile failed: {msg}"));
        }
        Ok(sh)
    }

    pub(crate) unsafe fn init(gl: &gles_ffi::Gles2) -> Result<Self, String> {
        let vs = Self::compile_shader(gl, gles_ffi::VERTEX_SHADER, HORIZON_VERT_GLES2)?;
        let fs = match Self::compile_shader(gl, gles_ffi::FRAGMENT_SHADER, HORIZON_FRAG_GLES2) {
            Ok(s) => s,
            Err(e) => {
                gl.DeleteShader(vs);
                return Err(e);
            }
        };
        let prog = gl.CreateProgram();
        gl.AttachShader(prog, vs);
        gl.AttachShader(prog, fs);
        gl.LinkProgram(prog);
        gl.DeleteShader(vs);
        gl.DeleteShader(fs);
        let mut linked: c_int = 0;
        gl.GetProgramiv(prog, gles_ffi::LINK_STATUS, &mut linked);
        if linked == 0 {
            gl.DeleteProgram(prog);
            return Err(String::from("HorizonBlurPipeline link failed"));
        }
        Ok(Self {
            program: prog,
            a_pos: gl.GetAttribLocation(prog, c"a_pos".as_ptr() as *const c_char),
            u_rect: gl.GetUniformLocation(prog, c"u_rect".as_ptr() as *const c_char),
            u_viewport: gl.GetUniformLocation(prog, c"u_viewport".as_ptr() as *const c_char),
            u_uv_rect: gl.GetUniformLocation(prog, c"u_uv_rect".as_ptr() as *const c_char),
            u_tex: gl.GetUniformLocation(prog, c"u_tex".as_ptr() as *const c_char),
            u_sharp_tex: gl.GetUniformLocation(prog, c"u_sharp_tex".as_ptr() as *const c_char),
            u_swizzle: gl.GetUniformLocation(prog, c"u_swizzle".as_ptr() as *const c_char),
            u_rect_size: gl.GetUniformLocation(prog, c"u_rect_size".as_ptr() as *const c_char),
            u_radius: gl.GetUniformLocation(prog, c"u_radius".as_ptr() as *const c_char),
            u_blur_dir: gl.GetUniformLocation(prog, c"u_blur_dir".as_ptr() as *const c_char),
            u_tint: gl.GetUniformLocation(prog, c"u_tint".as_ptr() as *const c_char),
            u_adaptive_tint: gl
                .GetUniformLocation(prog, c"u_adaptive_tint".as_ptr() as *const c_char),
            u_sharp_uv: gl.GetUniformLocation(prog, c"u_sharp_uv".as_ptr() as *const c_char),
            u_blur_mix: gl.GetUniformLocation(prog, c"u_blur_mix".as_ptr() as *const c_char),
            u_top_hl: gl.GetUniformLocation(prog, c"u_top_hl".as_ptr() as *const c_char),
            u_lighting: gl.GetUniformLocation(prog, c"u_lighting".as_ptr() as *const c_char),
        })
    }

    unsafe fn make_linear_texture(
        gl: &gles_ffi::Gles2,
        w: c_int,
        h: c_int,
        data: *const c_void,
    ) -> c_uint {
        let mut tex: c_uint = 0;
        gl.GenTextures(1, &mut tex);
        gl.BindTexture(gles_ffi::TEXTURE_2D, tex);
        gl.TexParameteri(
            gles_ffi::TEXTURE_2D,
            gles_ffi::TEXTURE_MIN_FILTER,
            gles_ffi::LINEAR as c_int,
        );
        gl.TexParameteri(
            gles_ffi::TEXTURE_2D,
            gles_ffi::TEXTURE_MAG_FILTER,
            gles_ffi::LINEAR as c_int,
        );
        gl.TexParameteri(
            gles_ffi::TEXTURE_2D,
            gles_ffi::TEXTURE_WRAP_S,
            gles_ffi::CLAMP_TO_EDGE as c_int,
        );
        gl.TexParameteri(
            gles_ffi::TEXTURE_2D,
            gles_ffi::TEXTURE_WRAP_T,
            gles_ffi::CLAMP_TO_EDGE as c_int,
        );
        gl.TexImage2D(
            gles_ffi::TEXTURE_2D,
            0,
            gles_ffi::RGBA as c_int,
            w,
            h,
            0,
            gles_ffi::RGBA,
            gles_ffi::UNSIGNED_BYTE,
            data,
        );
        tex
    }

    /// Runs a two-pass separable half-resolution Gaussian blur (`u_swizzle == 4`)
    /// matching `dl-platform-android`'s Horizon Glass backdrop pipeline.
    pub(crate) unsafe fn build_blurred_backdrop(
        &self,
        gl: &gles_ffi::Gles2,
        src_tex: c_uint,
        src_uv: (f32, f32, f32, f32),
        logical_w: u32,
        logical_h: u32,
    ) -> Option<c_uint> {
        let bw = (logical_w / 2).max(128) as c_int;
        let bh = (logical_h / 2).max(128) as c_int;
        let mut prev_fbo: c_int = 0;
        gl.GetIntegerv(gles_ffi::FRAMEBUFFER_BINDING, &mut prev_fbo);
        let mut prev_vp = [0 as c_int; 4];
        gl.GetIntegerv(gles_ffi::VIEWPORT, prev_vp.as_mut_ptr());

        let mut fbo: c_uint = 0;
        gl.GenFramebuffers(1, &mut fbo);
        let tex_a = Self::make_linear_texture(gl, bw, bh, std::ptr::null());
        let tex_b = Self::make_linear_texture(gl, bw, bh, std::ptr::null());

        const QUAD: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        gl.UseProgram(self.program);
        gl.Disable(gles_ffi::BLEND);
        gl.Uniform1i(self.u_tex, 0);
        gl.Uniform2f(self.u_viewport, 1.0, 1.0);
        gl.Uniform4f(self.u_rect, 0.0, 0.0, 1.0, 1.0);
        gl.EnableVertexAttribArray(self.a_pos as c_uint);
        gl.VertexAttribPointer(
            self.a_pos as c_uint,
            2,
            gles_ffi::FLOAT,
            0,
            0,
            QUAD.as_ptr() as *const c_void,
        );
        gl.Viewport(0, 0, bw, bh);

        // Pass 1: horizontal Gaussian blur into tex_a.
        gl.BindFramebuffer(gles_ffi::FRAMEBUFFER, fbo);
        gl.FramebufferTexture2D(
            gles_ffi::FRAMEBUFFER,
            gles_ffi::COLOR_ATTACHMENT0,
            gles_ffi::TEXTURE_2D,
            tex_a,
            0,
        );
        if gl.CheckFramebufferStatus(gles_ffi::FRAMEBUFFER) != gles_ffi::FRAMEBUFFER_COMPLETE {
            gl.BindFramebuffer(gles_ffi::FRAMEBUFFER, prev_fbo as c_uint);
            gl.Viewport(prev_vp[0], prev_vp[1], prev_vp[2], prev_vp[3]);
            gl.DeleteFramebuffers(1, &fbo);
            gl.DeleteTextures(1, &tex_a);
            gl.DeleteTextures(1, &tex_b);
            gl.Enable(gles_ffi::BLEND);
            return None;
        }
        gl.ActiveTexture(gles_ffi::TEXTURE0);
        gl.BindTexture(gles_ffi::TEXTURE_2D, src_tex);
        gl.Uniform4f(self.u_uv_rect, src_uv.0, src_uv.1, src_uv.2, src_uv.3);
        gl.Uniform2f(self.u_blur_dir, 1.5 / bw as f32, 0.0);
        gl.Uniform1i(self.u_swizzle, 4);
        gl.DrawArrays(gles_ffi::TRIANGLE_STRIP, 0, 4);

        // Pass 2: vertical Gaussian blur from tex_a into tex_b.
        gl.FramebufferTexture2D(
            gles_ffi::FRAMEBUFFER,
            gles_ffi::COLOR_ATTACHMENT0,
            gles_ffi::TEXTURE_2D,
            tex_b,
            0,
        );
        gl.BindTexture(gles_ffi::TEXTURE_2D, tex_a);
        gl.Uniform4f(self.u_uv_rect, 0.0, 0.0, 1.0, 1.0);
        gl.Uniform2f(self.u_blur_dir, 0.0, 1.5 / bh as f32);
        gl.DrawArrays(gles_ffi::TRIANGLE_STRIP, 0, 4);

        gl.BindFramebuffer(gles_ffi::FRAMEBUFFER, prev_fbo as c_uint);
        gl.Viewport(prev_vp[0], prev_vp[1], prev_vp[2], prev_vp[3]);
        gl.DeleteFramebuffers(1, &fbo);
        gl.DeleteTextures(1, &tex_a);
        gl.Enable(gles_ffi::BLEND);
        Some(tex_b)
    }

    /// Draws a rounded Horizon Glass panel sampling both sharp and blurred backdrops (`u_swizzle == 3`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn draw_horizon_glass_quad(
        &self,
        gl: &gles_ffi::Gles2,
        viewport: (f32, f32),
        rect: (f32, f32, f32, f32),
        radius: f32,
        sharp_tex: c_uint,
        blur_tex: c_uint,
        sharp_uv: (f32, f32, f32, f32),
        tint: (f32, f32, f32, f32),
        adaptive_tint: (f32, f32, f32, f32),
        blur_mix: f32,
        top_hl: f32,
    ) {
        const QUAD: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        gl.UseProgram(self.program);
        gl.Enable(gles_ffi::BLEND);
        gl.BlendFunc(gles_ffi::ONE, gles_ffi::ONE_MINUS_SRC_ALPHA);
        gl.Uniform2f(self.u_viewport, viewport.0, viewport.1);
        gl.Uniform4f(self.u_rect, rect.0, rect.1, rect.2, rect.3);
        gl.Uniform2f(self.u_rect_size, rect.2, rect.3);
        gl.Uniform4f(self.u_uv_rect, 0.0, 0.0, 1.0, 1.0);
        gl.Uniform4f(
            self.u_sharp_uv,
            sharp_uv.0,
            sharp_uv.1,
            sharp_uv.2,
            sharp_uv.3,
        );
        gl.Uniform4f(self.u_tint, tint.0, tint.1, tint.2, tint.3);
        gl.Uniform4f(
            self.u_adaptive_tint,
            adaptive_tint.0,
            adaptive_tint.1,
            adaptive_tint.2,
            adaptive_tint.3,
        );
        gl.Uniform1f(self.u_radius, radius);
        gl.Uniform1f(self.u_blur_mix, blur_mix.clamp(0.0, 1.0));
        gl.Uniform1f(self.u_top_hl, top_hl);
        let l = dl_graphics::HlgLighting::default();
        gl.Uniform4f(
            self.u_lighting,
            l.permanent_edge_alpha,
            l.environmental_reflection,
            l.interaction_highlight,
            l.corner_refraction,
        );
        gl.Uniform1i(self.u_swizzle, 3);
        gl.ActiveTexture(gles_ffi::TEXTURE0);
        gl.BindTexture(gles_ffi::TEXTURE_2D, blur_tex);
        gl.Uniform1i(self.u_tex, 0);
        gl.ActiveTexture(gles_ffi::TEXTURE1);
        gl.BindTexture(gles_ffi::TEXTURE_2D, sharp_tex);
        gl.Uniform1i(self.u_sharp_tex, 1);
        gl.ActiveTexture(gles_ffi::TEXTURE0);
        gl.EnableVertexAttribArray(self.a_pos as c_uint);
        gl.VertexAttribPointer(
            self.a_pos as c_uint,
            2,
            gles_ffi::FLOAT,
            0,
            0,
            QUAD.as_ptr() as *const c_void,
        );
        gl.DrawArrays(gles_ffi::TRIANGLE_STRIP, 0, 4);
    }

    pub(crate) unsafe fn destroy(&self, gl: &gles_ffi::Gles2) {
        if self.program != 0 {
            gl.DeleteProgram(self.program);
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
    blur_pipeline: Option<HorizonBlurPipeline>,
    cached_wallpaper_tex: Option<(u64, c_uint, Option<c_uint>)>,
    damage_tracker: OutputDamageTracker,
    clear_color: Color32F,
    last_scene: Vec<SceneCommand>,
    last_buf_scale: i32,
    cached_layers: Vec<CachedLayer>,
    cached_kit_gen: u64,
    cached_kit_layers: Vec<(Rect, MemoryRenderBuffer)>,
    gl_vendor: String,
    gl_renderer: String,
    gl_version: String,
    is_software: bool,
    metrics: ExtendedRenderMetrics,
    frame_pacer: FramePacer,
}

impl EglPresenter {
    pub fn new(output: &Output, mode: ThemeMode) -> Result<Self, String> {
        // SAFETY: Smithay loads libEGL.so via libloading and initializes function pointers.
        unsafe {
            let _ = ffi::make_sure_egl_is_loaded()
                .map_err(|e| format!("failed to load libEGL.so: {e}"))?;

            let dpy = ffi::egl::GetDisplay(ffi::egl::DEFAULT_DISPLAY);
            if dpy == ffi::egl::NO_DISPLAY {
                return Err(String::from(
                    "eglGetDisplay(DEFAULT_DISPLAY) returned NO_DISPLAY",
                ));
            }
            let mut major = 0;
            let mut minor = 0;
            if ffi::egl::Initialize(dpy, &mut major, &mut minor) == 0 {
                return Err(String::from("eglInitialize failed"));
            }

            let attribs = [
                EGL_SURFACE_TYPE,
                EGL_WINDOW_BIT,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_ES2_BIT,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_ALPHA_SIZE,
                8,
                EGL_NONE,
            ];
            let mut config: ffi::egl::types::EGLConfig = std::ptr::null();
            let mut num_configs = 0;
            if ffi::egl::ChooseConfig(dpy, attribs.as_ptr(), &mut config, 1, &mut num_configs) == 0
                || num_configs < 1
                || config.is_null()
            {
                let _ = ffi::egl::Terminate(dpy);
                return Err(String::from(
                    "eglChooseConfig found no RGBA8 GLES2 window config",
                ));
            }

            let ctx_attrs_gles3 = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
            let ctx_attrs_gles2 = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
            let mut ctx = ffi::egl::CreateContext(
                dpy,
                config,
                ffi::egl::NO_CONTEXT,
                ctx_attrs_gles3.as_ptr(),
            );
            if ctx == ffi::egl::NO_CONTEXT {
                ctx = ffi::egl::CreateContext(
                    dpy,
                    config,
                    ffi::egl::NO_CONTEXT,
                    ctx_attrs_gles2.as_ptr(),
                );
            }
            if ctx == ffi::egl::NO_CONTEXT {
                let _ = ffi::egl::Terminate(dpy);
                return Err(String::from("eglCreateContext failed for GLES3 and GLES2"));
            }

            let display = EGLDisplay::from_raw(dpy, config)
                .map_err(|e| format!("EGLDisplay::from_raw failed: {e}"))?;
            let egl_ctx = EGLContext::from_raw(dpy, config, ctx)
                .map_err(|e| format!("EGLContext::from_raw failed: {e}"))?;
            let mut renderer =
                GlesRenderer::new(egl_ctx).map_err(|e| format!("GlesRenderer::new failed: {e}"))?;
            let (gl_vendor, gl_renderer, gl_version, blur_pipeline) = renderer
                .with_context(|gl| {
                    let qstr = |name: c_uint| -> String {
                        let p = gl.GetString(name);
                        if p.is_null() {
                            String::new()
                        } else {
                            CStr::from_ptr(p as *const c_char)
                                .to_string_lossy()
                                .into_owned()
                        }
                    };
                    let v = qstr(gles_ffi::VENDOR);
                    let r = qstr(gles_ffi::RENDERER);
                    let ver = qstr(gles_ffi::VERSION);
                    let pipe = HorizonBlurPipeline::init(gl).ok();
                    (v, r, ver, pipe)
                })
                .unwrap_or_else(|_| (String::new(), String::new(), String::new(), None));
            let is_software = is_software_renderer_name(&gl_renderer);

            let bg = DesignSystem {
                appearance: match mode {
                    ThemeMode::Light => AppearancePreference::Light,
                    ThemeMode::Dark => AppearancePreference::Dark,
                },
                system_mode: mode,
                ..DesignSystem::default()
            }
            .resolve()
            .colors
            .surface
            .canvas;
            Ok(Self {
                egl_display_raw: dpy,
                egl_config_raw: config,
                egl_context_raw: ctx,
                display,
                surface: None,
                renderer,
                blur_pipeline,
                cached_wallpaper_tex: None,
                damage_tracker: OutputDamageTracker::from_output(output),
                clear_color: to_color32f(bg),
                last_scene: Vec::new(),
                last_buf_scale: 0,
                cached_layers: Vec::new(),
                cached_kit_gen: u64::MAX,
                cached_kit_layers: Vec::new(),
                gl_vendor,
                gl_renderer,
                gl_version,
                is_software,
                metrics: ExtendedRenderMetrics::default(),
                frame_pacer: FramePacer::default(),
            })
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        let bg = DesignSystem {
            appearance: match mode {
                ThemeMode::Light => AppearancePreference::Light,
                ThemeMode::Dark => AppearancePreference::Dark,
            },
            system_mode: mode,
            ..DesignSystem::default()
        }
        .resolve()
        .colors
        .surface
        .canvas;
        self.clear_color = to_color32f(bg);
        self.last_scene.clear();
    }

    /// Attaches a native host window handle.
    ///
    /// # Safety
    ///
    /// `native_window` must be non-null and remain valid until `detach_surface()`
    /// completes or this `EglPresenter` is dropped.
    pub unsafe fn attach_native_window(
        &mut self,
        output: &Output,
        native_window: *mut c_void,
    ) -> Result<(), String> {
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

    pub fn has_blur_pipeline(&self) -> bool {
        self.blur_pipeline.is_some()
    }

    /// Uploads an RGBA wallpaper image and computes its two-pass separable
    /// half-resolution Gaussian blur texture for Horizon Glass refraction.
    pub fn build_blurred_backdrop_from_rgba(
        &mut self,
        revision: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<Option<c_uint>, String> {
        let expected = width.saturating_mul(height).saturating_mul(4) as usize;
        if rgba.len() < expected || width == 0 || height == 0 {
            return Err(String::from("invalid wallpaper RGBA buffer"));
        }
        if let Some((rev, _, blur_opt)) = self.cached_wallpaper_tex {
            if rev == revision {
                return Ok(blur_opt);
            }
        }
        let Some(ref pipe) = self.blur_pipeline else {
            return Ok(None);
        };
        let old = self.cached_wallpaper_tex.take();
        let res = self
            .renderer
            .with_context(|gl| unsafe {
                if let Some((_, sharp, blur_opt)) = old {
                    gl.DeleteTextures(1, &sharp);
                    if let Some(b) = blur_opt {
                        gl.DeleteTextures(1, &b);
                    }
                }
                let sharp = HorizonBlurPipeline::make_linear_texture(
                    gl,
                    width as c_int,
                    height as c_int,
                    rgba.as_ptr() as *const c_void,
                );
                let blur =
                    pipe.build_blurred_backdrop(gl, sharp, (0.0, 0.0, 1.0, 1.0), width, height);
                (sharp, blur)
            })
            .map_err(|e| format!("GL blur context error: {e}"))?;
        let blur_opt = res.1;
        self.cached_wallpaper_tex = Some((revision, res.0, blur_opt));
        Ok(blur_opt)
    }

    /// Renders a rounded Horizon Glass panel using the cached sharp + blurred backdrop textures.
    pub fn draw_cached_glass_panel(
        &mut self,
        viewport: (f32, f32),
        rect: Rect,
        radius: f32,
        tint: ColorRgba,
        blur_mix: f32,
    ) -> Result<bool, String> {
        let (Some(ref pipe), Some((_, sharp, Some(blur)))) =
            (&self.blur_pipeline, self.cached_wallpaper_tex)
        else {
            return Ok(false);
        };
        let t = (
            tint.r as f32 / 255.0,
            tint.g as f32 / 255.0,
            tint.b as f32 / 255.0,
            tint.a as f32 / 255.0,
        );
        self.renderer
            .with_context(|gl| unsafe {
                pipe.draw_horizon_glass_quad(
                    gl,
                    viewport,
                    (
                        rect.x as f32,
                        rect.y as f32,
                        rect.width as f32,
                        rect.height as f32,
                    ),
                    radius,
                    sharp,
                    blur,
                    (0.0, 0.0, 1.0, 1.0),
                    t,
                    (0.0, 0.0, 0.0, 0.0),
                    blur_mix,
                    0.12,
                );
            })
            .map_err(|e| format!("GL glass panel error: {e}"))?;
        Ok(true)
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
                SceneCommand::WindowSurfaceSlot {
                    window_id,
                    dest,
                    in_overview,
                    ..
                } => {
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
        // Fail-closed ext-session-lock-v1 rendering: NEVER composite normal client
        // windows or shell chrome while the session is locked.
        if state.is_session_locked() {
            let lock_clear = Color32F::new(0.03, 0.04, 0.06, 1.0);
            let mut lock_elements: Vec<ShellRenderElement> = Vec::new();
            if let Some(lock_surf) = state.lock_surface_for_output(&state.output.name()) {
                let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
                    smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
                        &mut self.renderer,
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
            let Some(ref mut egl_surface) = self.surface else {
                return Ok(false);
            };
            let age = egl_surface.buffer_age().unwrap_or(0).max(0) as usize;
            let mut fb = self
                .renderer
                .bind(egl_surface)
                .map_err(|e| format!("renderer.bind (locked) failed: {e}"))?;
            let result = self
                .damage_tracker
                .render_output(&mut self.renderer, &mut fb, age, &lock_elements, lock_clear)
                .map_err(|e| format!("render_output (locked) failed: {e}"))?;
            drop(fb);
            if result.damage.is_none() {
                self.metrics.record_idle_skip();
                return Ok(false);
            }
            let mut damage = result.damage.cloned();
            egl_surface
                .swap_buffers(damage.as_deref_mut())
                .map_err(|e| format!("swap_buffers (locked) failed: {e}"))?;
            return Ok(true);
        }
        let scene = state.build_backdrop_and_windows_scene();
        if scene != self.last_scene || buf_scale != self.last_buf_scale {
            self.rebuild_layers(&scene, buf_scale);
            self.last_scene = scene;
            self.last_buf_scale = buf_scale;
        }
        self.clear_color = to_color32f(state.shell.resolved_theme().colors.surface.canvas);

        let mut back_to_front: Vec<ShellRenderElement> =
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
                CachedLayer::WindowSlot {
                    window_id,
                    dest,
                    in_overview,
                } => {
                    if let Some(win) = state.window_element(*window_id) {
                        let win_scale = if *in_overview {
                            let base_w = state
                                .wm
                                .window(*window_id)
                                .map(|w| w.geometry.width)
                                .unwrap_or(dest.width)
                                .max(1) as f64;
                            let base_h = state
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
                            .render_elements(&mut self.renderer, loc, Scale::from(win_scale), 1.0);
                        for elem in elems.into_iter().rev() {
                            back_to_front.push(ShellRenderElement::Surface(elem));
                        }
                    }
                }
            }
        }
        // Composite unified DLKit-backed Shell chrome (Top Bar, Dock, active overlay)
        // using O(1) generation caching so unchanged frames avoid re-rasterizing.
        let kit_gen = state.shell_chrome_generation();
        if kit_gen != self.cached_kit_gen || self.cached_kit_layers.is_empty() {
            let kit_layers = state.build_shell_kit_layers();
            let mut next_kit = Vec::with_capacity(3);
            for (layer_rect, layer_canvas) in [
                Some(kit_layers.top_bar),
                Some(kit_layers.dock),
                kit_layers.overlay,
            ]
            .into_iter()
            .flatten()
            {
                let buf = MemoryRenderBuffer::from_slice(
                    layer_canvas.as_bytes(),
                    Fourcc::Abgr8888,
                    (layer_canvas.width() as i32, layer_canvas.height() as i32),
                    1,
                    Transform::Normal,
                    None,
                );
                next_kit.push((layer_rect, buf));
            }
            self.cached_kit_gen = kit_layers.generation;
            self.cached_kit_layers = next_kit;
        }
        for (layer_rect, buf) in &self.cached_kit_layers {
            if let Ok(elem) = MemoryRenderBufferRenderElement::from_buffer(
                &mut self.renderer,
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
                back_to_front.push(ShellRenderElement::Layer(elem));
            }
        }
        back_to_front.reverse();

        let frame_start = Instant::now();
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
            .render_output(
                &mut self.renderer,
                &mut fb,
                age,
                &back_to_front,
                self.clear_color,
            )
            .map_err(|e| format!("render_output failed: {e}"))?;
        drop(fb);
        if result.damage.is_none() {
            self.metrics.record_idle_skip();
            return Ok(false);
        }
        let cpu_us = frame_start.elapsed().as_micros() as u64;
        let swap_start = Instant::now();
        let mut damage = result.damage.cloned();
        egl_surface
            .swap_buffers(damage.as_deref_mut())
            .map_err(|e| format!("swap_buffers failed: {e}"))?;
        let submit_us = swap_start.elapsed().as_micros() as u64;
        self.metrics
            .record_submitted_frame(cpu_us, submit_us, self.frame_pacer.frame_budget_us());
        if self.is_software {
            self.metrics.fallback_frames = self.metrics.fallback_frames.saturating_add(1);
        }
        self.metrics
            .flow
            .record(BufferFlowStage::HostCompositor, !self.is_software, 0);
        Ok(true)
    }
}

impl crate::presenter::PresenterBackend for EglPresenter {
    fn set_theme_mode(&mut self, mode: ThemeMode) {
        Self::set_theme_mode(self, mode);
    }

    unsafe fn attach_native_window(
        &mut self,
        output: &Output,
        native_window: *mut c_void,
    ) -> Result<(), String> {
        Self::attach_native_window(self, output, native_window)
    }

    fn detach_surface(&mut self) {
        Self::detach_surface(self);
    }

    fn has_surface(&self) -> bool {
        Self::has_surface(self)
    }

    fn query_surface_size(&self) -> Option<dl_core::Size> {
        let s = self.surface.as_ref()?;
        let sz = s.get_size()?;
        (sz.w > 0 && sz.h > 0).then(|| dl_core::Size::new(sz.w as u32, sz.h as u32))
    }

    fn caps(&self) -> dl_graphics::PresenterCaps {
        let exts = self.display.extensions();
        let dmabuf_import = exts.iter().any(|e| e == "EGL_EXT_image_dma_buf_import");
        let dmabuf_modifiers = exts
            .iter()
            .any(|e| e == "EGL_EXT_image_dma_buf_import_modifiers");
        let explicit_sync = exts.iter().any(|e| e == "EGL_KHR_fence_sync");
        let format_count = self.display.dmabuf_texture_formats().iter().count();
        dl_graphics::PresenterCaps {
            dmabuf_import,
            dmabuf_modifiers,
            external_gpu_buffer_interop: false,
            explicit_sync,
            format_count,
        }
    }

    fn hardware_acceleration(&self) -> bool {
        !self.is_software
    }

    fn blur_supported(&self) -> bool {
        !self.is_software && self.blur_pipeline.is_some()
    }

    fn set_refresh_rate_mhz(&mut self, refresh_mhz: u32) {
        self.frame_pacer.set_refresh_rate_mhz(refresh_mhz);
    }

    fn frame_metrics(&self) -> ExtendedRenderMetrics {
        self.metrics
    }

    fn diagnostics(&self) -> GpuDiagnosticsReport {
        let caps = self.caps();
        let exts = self.display.extensions();
        let backend = if self.is_software {
            GpuBackendKind::SoftwareLlvmpipe
        } else {
            GpuBackendKind::NativeLinux
        };
        let mut r = GpuDiagnosticsReport {
            active_backend: backend.as_str().to_string(),
            gpu_device: if self.gl_renderer.is_empty() {
                "unknown".to_string()
            } else {
                self.gl_renderer.clone()
            },
            driver_name: self.gl_vendor.clone(),
            driver_info: self.gl_version.clone(),
            vulkan_version: "external-probe".to_string(),
            gl_version: self.gl_version.clone(),
            hardware_accelerated: !self.is_software,
            blur_supported: !self.is_software && self.blur_pipeline.is_some(),
            dmabuf_import: caps.dmabuf_import,
            dmabuf_modifiers: caps.dmabuf_modifiers,
            external_buffer_interop: false,
            explicit_sync: caps.explicit_sync,
            swap_with_damage: exts.iter().any(|e| e == "EGL_KHR_swap_buffers_with_damage"),
            presentation_time: false,
            presentation_mode: "egl-swap-damage".to_string(),
            zero_copy_path: caps.classify_buffer_path(false, false).as_str().to_string(),
            refresh_mhz: self.frame_pacer.refresh_mhz(),
            format_count: caps.format_count,
            fallback_reason: self
                .is_software
                .then(|| "EGL GL_RENDERER reported software rasterizer".to_string()),
            ..Default::default()
        };
        r.apply_metrics(&self.metrics);
        r
    }

    fn query_dmabuf_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.display
            .dmabuf_texture_formats()
            .iter()
            .copied()
            .collect()
    }

    fn destroy_buffers(
        &mut self,
        _destroyed_ids: Vec<smithay::reexports::wayland_server::backend::ObjectId>,
    ) {
    }

    fn render_scene(&mut self, state: &DlCompositorState) -> Result<bool, String> {
        Self::render_scene(self, state)
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub(crate) fn rasterize_span(cmds: &[&SceneCommand], buf_scale: i32) -> Option<CachedLayer> {
    let span = rasterize_span_to_canvas(cmds, buf_scale)?;
    let buffer = MemoryRenderBuffer::from_slice(
        span.canvas.as_bytes(),
        Fourcc::Abgr8888,
        (span.canvas.width() as i32, span.canvas.height() as i32),
        buf_scale.max(1),
        Transform::Normal,
        None,
    );
    Some(CachedLayer::Chrome {
        logical_pos: span.logical_pos,
        logical_size: span.logical_size,
        buffer,
    })
}

impl Drop for EglPresenter {
    fn drop(&mut self) {
        if let Some((_, sharp, blur_opt)) = self.cached_wallpaper_tex.take() {
            let _ = self.renderer.with_context(|gl| unsafe {
                gl.DeleteTextures(1, &sharp);
                if let Some(b) = blur_opt {
                    gl.DeleteTextures(1, &b);
                }
            });
        }
        if let Some(pipe) = self.blur_pipeline.take() {
            let _ = self.renderer.with_context(|gl| unsafe { pipe.destroy(gl) });
        }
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
