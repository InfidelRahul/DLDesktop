//! Android zero-copy DMA-BUF, `AHardwareBuffer`, and native fence explicit-sync loader.
//!
//! Dynamically probes `libEGL.so`, `libGLESv2.so`, and `libandroid.so` for:
//! - `EGL_KHR_image_base` + `GL_OES_EGL_image`
//! - `EGL_EXT_image_dma_buf_import` (+ `EGL_EXT_image_dma_buf_import_modifiers`)
//! - `EGL_ANDROID_image_native_buffer` + `EGL_ANDROID_get_native_client_buffer`
//! - `EGL_KHR_fence_sync` + `EGL_ANDROID_native_fence_sync`
//!
//! Capabilities are reported honestly from the live driver extension strings;
//! unsupported devices automatically stay on the `wl_shm` path without panicking.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer, Format, Fourcc, Modifier};

const RTLD_LAZY: c_int = 1;
const GL_TEXTURE_2D: c_uint = 0x0DE1;
const GL_EXTENSIONS: c_uint = 0x1F03;
const EGL_EXTENSIONS: c_int = 0x3055;
const EGL_NO_CONTEXT: *mut c_void = core::ptr::null_mut();
const EGL_NO_IMAGE_KHR: *mut c_void = core::ptr::null_mut();
const EGL_NO_SYNC_KHR: *mut c_void = core::ptr::null_mut();
const EGL_NONE: c_int = 0x3038;
const EGL_TRUE: c_uint = 1;

const EGL_LINUX_DMA_BUF_EXT: c_uint = 0x3270;
const EGL_NATIVE_BUFFER_ANDROID: c_uint = 0x3140;
const EGL_WIDTH: c_int = 0x3057;
const EGL_HEIGHT: c_int = 0x3056;
const EGL_LINUX_DRM_FOURCC_EXT: c_int = 0x3271;
const EGL_IMAGE_PRESERVED_KHR: c_int = 0x30D2;

const EGL_DMA_BUF_PLANE0_FD_EXT: c_int = 0x3272;
const EGL_DMA_BUF_PLANE0_OFFSET_EXT: c_int = 0x3273;
const EGL_DMA_BUF_PLANE0_PITCH_EXT: c_int = 0x3274;
const EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT: c_int = 0x3443;
const EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT: c_int = 0x3444;

const EGL_DMA_BUF_PLANE1_FD_EXT: c_int = 0x3275;
const EGL_DMA_BUF_PLANE1_OFFSET_EXT: c_int = 0x3276;
const EGL_DMA_BUF_PLANE1_PITCH_EXT: c_int = 0x3277;
const EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT: c_int = 0x3445;
const EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT: c_int = 0x3446;

const EGL_DMA_BUF_PLANE2_FD_EXT: c_int = 0x3278;
const EGL_DMA_BUF_PLANE2_OFFSET_EXT: c_int = 0x3279;
const EGL_DMA_BUF_PLANE2_PITCH_EXT: c_int = 0x327A;
const EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT: c_int = 0x3447;
const EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT: c_int = 0x3448;

const EGL_DMA_BUF_PLANE3_FD_EXT: c_int = 0x3440;
const EGL_DMA_BUF_PLANE3_OFFSET_EXT: c_int = 0x3441;
const EGL_DMA_BUF_PLANE3_PITCH_EXT: c_int = 0x3442;
const EGL_DMA_BUF_PLANE3_MODIFIER_LO_EXT: c_int = 0x3449;
const EGL_DMA_BUF_PLANE3_MODIFIER_HI_EXT: c_int = 0x344A;

const EGL_SYNC_NATIVE_FENCE_ANDROID: c_uint = 0x3144;
const EGL_SYNC_NATIVE_FENCE_FD_ANDROID: c_int = 0x3145;
const EGL_NO_NATIVE_FENCE_FD_ANDROID: c_int = -1;

const PLANE_ATTRS: [[c_int; 5]; 4] = [
    [
        EGL_DMA_BUF_PLANE0_FD_EXT,
        EGL_DMA_BUF_PLANE0_OFFSET_EXT,
        EGL_DMA_BUF_PLANE0_PITCH_EXT,
        EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT,
        EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT,
    ],
    [
        EGL_DMA_BUF_PLANE1_FD_EXT,
        EGL_DMA_BUF_PLANE1_OFFSET_EXT,
        EGL_DMA_BUF_PLANE1_PITCH_EXT,
        EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT,
        EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT,
    ],
    [
        EGL_DMA_BUF_PLANE2_FD_EXT,
        EGL_DMA_BUF_PLANE2_OFFSET_EXT,
        EGL_DMA_BUF_PLANE2_PITCH_EXT,
        EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT,
        EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT,
    ],
    [
        EGL_DMA_BUF_PLANE3_FD_EXT,
        EGL_DMA_BUF_PLANE3_OFFSET_EXT,
        EGL_DMA_BUF_PLANE3_PITCH_EXT,
        EGL_DMA_BUF_PLANE3_MODIFIER_LO_EXT,
        EGL_DMA_BUF_PLANE3_MODIFIER_HI_EXT,
    ],
];

const FALLBACK_DRM_FOURCCS: [u32; 5] = [
    Fourcc::Argb8888 as u32,
    Fourcc::Xrgb8888 as u32,
    Fourcc::Abgr8888 as u32,
    Fourcc::Xbgr8888 as u32,
    Fourcc::Nv12 as u32,
];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AHardwareBufferDesc {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub format: u32,
    pub usage: u64,
    pub stride: u32,
    pub rfu0: u32,
    pub rfu1: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AndroidZeroCopyCaps {
    pub dmabuf_import: bool,
    pub dmabuf_modifiers: bool,
    pub ahb_interop: bool,
    pub explicit_sync: bool,
}

type EglGetProcAddressFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type EglQueryStringFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type GlGetStringFn = unsafe extern "C" fn(c_uint) -> *const c_char;
type EglCreateImageKhrFn =
    unsafe extern "C" fn(*mut c_void, *mut c_void, c_uint, *mut c_void, *const c_int) -> *mut c_void;
type EglDestroyImageKhrFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_uint;
type GlEglImageTargetTex2DFn = unsafe extern "C" fn(c_uint, *mut c_void);
type EglQueryDmaBufFormatsFn =
    unsafe extern "C" fn(*mut c_void, c_int, *mut c_int, *mut c_int) -> c_uint;
type EglQueryDmaBufModifiersFn =
    unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut u64, *mut c_uint, *mut c_int) -> c_uint;
type EglCreateSyncKhrFn = unsafe extern "C" fn(*mut c_void, c_uint, *const c_int) -> *mut c_void;
type EglDestroySyncKhrFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_uint;
type EglWaitSyncKhrFn = unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int;
type EglDupNativeFenceFdFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
type EglGetNativeClientBufferFn = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type AhbRecvFn = unsafe extern "C" fn(c_int, *mut *mut c_void) -> c_int;
type AhbReleaseFn = unsafe extern "C" fn(*mut c_void);
type AhbDescribeFn = unsafe extern "C" fn(*mut c_void, *mut AHardwareBufferDesc);

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn close(fd: c_int) -> c_int;
}

unsafe fn load_ext<T>(
    egl_lib: *mut c_void,
    gl_lib: *mut c_void,
    get_proc: Option<EglGetProcAddressFn>,
    name: &[u8],
) -> Option<T> {
    let p = get_proc
        .and_then(|gp| {
            let addr = gp(name.as_ptr() as *const c_char);
            (!addr.is_null()).then_some(addr)
        })
        .or_else(|| {
            let addr = dlsym(egl_lib, name.as_ptr() as *const c_char);
            (!addr.is_null()).then_some(addr)
        })
        .or_else(|| {
            if gl_lib.is_null() {
                None
            } else {
                let addr = dlsym(gl_lib, name.as_ptr() as *const c_char);
                (!addr.is_null()).then_some(addr)
            }
        })?;
    Some(core::mem::transmute_copy(&p))
}

fn has_extension(exts: &str, needle: &str) -> bool {
    exts.split_whitespace().any(|e| e == needle)
}

pub struct DmabufAndroidApi {
    pub caps: AndroidZeroCopyCaps,
    pub create_image_khr: Option<EglCreateImageKhrFn>,
    pub destroy_image_khr: Option<EglDestroyImageKhrFn>,
    pub image_target_tex_2d: Option<GlEglImageTargetTex2DFn>,
    query_formats: Option<EglQueryDmaBufFormatsFn>,
    query_modifiers: Option<EglQueryDmaBufModifiersFn>,
    create_sync_khr: Option<EglCreateSyncKhrFn>,
    destroy_sync_khr: Option<EglDestroySyncKhrFn>,
    wait_sync_khr: Option<EglWaitSyncKhrFn>,
    dup_native_fence_fd: Option<EglDupNativeFenceFdFn>,
    get_native_client_buffer: Option<EglGetNativeClientBufferFn>,
    ahb_recv: Option<AhbRecvFn>,
    ahb_release: Option<AhbReleaseFn>,
    ahb_describe: Option<AhbDescribeFn>,
}

/// Zero-copy imported `AHardwareBuffer` texture whose GPU resources release on `Drop`.
pub struct ImportedAhb<'a> {
    api: &'a DmabufAndroidApi,
    display: *mut c_void,
    pub desc: AHardwareBufferDesc,
    pub image: *mut c_void,
    pub tex_id: c_uint,
    ahb: *mut c_void,
    delete_tex: unsafe extern "C" fn(c_int, *const c_uint),
}

impl Drop for ImportedAhb<'_> {
    fn drop(&mut self) {
        unsafe {
            if self.tex_id != 0 {
                (self.delete_tex)(1, &self.tex_id);
            }
            if !self.image.is_null() {
                if let Some(destroy) = self.api.destroy_image_khr {
                    let _ = destroy(self.display, self.image);
                }
            }
            if !self.ahb.is_null() {
                if let Some(rel) = self.api.ahb_release {
                    rel(self.ahb);
                }
            }
        }
    }
}

impl DmabufAndroidApi {
    /// Probes live EGL/GLES/NDK symbols and extensions for the active display + current context.
    ///
    /// # Safety
    ///
    /// `display` must be an initialized `EGLDisplay` with a current GLES context so `glGetString`
    /// returns the real `GL_OES_EGL_image` capability.
    pub unsafe fn probe(display: *mut c_void) -> Self {
        let egl_lib = dlopen(b"libEGL.so\0".as_ptr() as *const c_char, RTLD_LAZY);
        let gl_lib = dlopen(b"libGLESv2.so\0".as_ptr() as *const c_char, RTLD_LAZY);
        let ndk_lib = dlopen(b"libandroid.so\0".as_ptr() as *const c_char, RTLD_LAZY);

        let get_proc: Option<EglGetProcAddressFn> = if egl_lib.is_null() {
            None
        } else {
            let p = dlsym(egl_lib, b"eglGetProcAddress\0".as_ptr() as *const c_char);
            (!p.is_null()).then(|| core::mem::transmute_copy(&p))
        };
        let query_string: Option<EglQueryStringFn> = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglQueryString\0")
        };
        let gl_get_string: Option<GlGetStringFn> = if gl_lib.is_null() {
            None
        } else {
            let p = dlsym(gl_lib, b"glGetString\0".as_ptr() as *const c_char);
            (!p.is_null()).then(|| core::mem::transmute_copy(&p))
        };

        let egl_exts = query_string
            .filter(|_| !display.is_null())
            .and_then(|qs| {
                let p = qs(display, EGL_EXTENSIONS);
                (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        let gl_exts = gl_get_string
            .and_then(|gs| {
                let p = gs(GL_EXTENSIONS);
                (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
            })
            .unwrap_or_default();

        let create_image_khr = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglCreateImageKHR\0")
        };
        let destroy_image_khr = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglDestroyImageKHR\0")
        };
        let image_target_tex_2d = if egl_lib.is_null() && gl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"glEGLImageTargetTexture2DOES\0")
        };
        let query_formats = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglQueryDmaBufFormatsEXT\0")
        };
        let query_modifiers = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglQueryDmaBufModifiersEXT\0")
        };
        let create_sync_khr = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglCreateSyncKHR\0")
        };
        let destroy_sync_khr = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglDestroySyncKHR\0")
        };
        let wait_sync_khr = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglWaitSyncKHR\0")
        };
        let dup_native_fence_fd = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglDupNativeFenceFDANDROID\0")
        };
        let get_native_client_buffer = if egl_lib.is_null() {
            None
        } else {
            load_ext(egl_lib, gl_lib, get_proc, b"eglGetNativeClientBufferANDROID\0")
        };
        let (ahb_recv, ahb_release, ahb_describe) = if ndk_lib.is_null() {
            (None, None, None)
        } else {
            let r = dlsym(ndk_lib, b"AHardwareBuffer_recvHandleFromUnixSocket\0".as_ptr() as *const c_char);
            let rel = dlsym(ndk_lib, b"AHardwareBuffer_release\0".as_ptr() as *const c_char);
            let desc = dlsym(ndk_lib, b"AHardwareBuffer_describe\0".as_ptr() as *const c_char);
            (
                (!r.is_null()).then(|| core::mem::transmute_copy(&r)),
                (!rel.is_null()).then(|| core::mem::transmute_copy(&rel)),
                (!desc.is_null()).then(|| core::mem::transmute_copy(&desc)),
            )
        };

        let has_image = create_image_khr.is_some()
            && destroy_image_khr.is_some()
            && image_target_tex_2d.is_some()
            && has_extension(&egl_exts, "EGL_KHR_image_base")
            && has_extension(&gl_exts, "GL_OES_EGL_image");

        let dmabuf_import = has_image && has_extension(&egl_exts, "EGL_EXT_image_dma_buf_import");
        let dmabuf_modifiers = dmabuf_import
            && has_extension(&egl_exts, "EGL_EXT_image_dma_buf_import_modifiers")
            && query_formats.is_some()
            && query_modifiers.is_some();
        let ahb_interop = has_image
            && has_extension(&egl_exts, "EGL_ANDROID_image_native_buffer")
            && has_extension(&egl_exts, "EGL_ANDROID_get_native_client_buffer")
            && get_native_client_buffer.is_some()
            && ahb_recv.is_some()
            && ahb_release.is_some()
            && ahb_describe.is_some();
        let explicit_sync = has_extension(&egl_exts, "EGL_KHR_fence_sync")
            && has_extension(&egl_exts, "EGL_ANDROID_native_fence_sync")
            && create_sync_khr.is_some()
            && destroy_sync_khr.is_some()
            && wait_sync_khr.is_some()
            && dup_native_fence_fd.is_some();

        Self {
            caps: AndroidZeroCopyCaps {
                dmabuf_import,
                dmabuf_modifiers,
                ahb_interop,
                explicit_sync,
            },
            create_image_khr,
            destroy_image_khr,
            image_target_tex_2d,
            query_formats,
            query_modifiers,
            create_sync_khr,
            destroy_sync_khr,
            wait_sync_khr,
            dup_native_fence_fd,
            get_native_client_buffer,
            ahb_recv,
            ahb_release,
            ahb_describe,
        }
    }

    /// Queries real `(fourcc, modifier)` pairs advertised by the active EGL driver.
    /// Returns an empty vector when `dmabuf_import` is unsupported.
    pub unsafe fn query_dmabuf_formats(&self, display: *mut c_void) -> Vec<Format> {
        if !self.caps.dmabuf_import || display.is_null() {
            return Vec::new();
        }
        let mut raw_fourccs = Vec::new();
        if let Some(qf) = self.query_formats {
            let mut count: c_int = 0;
            if qf(display, 0, core::ptr::null_mut(), &mut count) == EGL_TRUE && count > 0 {
                raw_fourccs.resize(count as usize, 0);
                let mut written: c_int = 0;
                if qf(display, count, raw_fourccs.as_mut_ptr(), &mut written) == EGL_TRUE && written > 0 {
                    raw_fourccs.truncate(written as usize);
                } else {
                    raw_fourccs.clear();
                }
            }
        }
        if raw_fourccs.is_empty() {
            raw_fourccs.extend(FALLBACK_DRM_FOURCCS.iter().map(|&c| c as c_int));
        }

        let mut out = Vec::new();
        for code_i in raw_fourccs {
            let Ok(fourcc) = Fourcc::try_from(code_i as u32) else {
                continue;
            };
            if let Some(qm) = self.query_modifiers.filter(|_| self.caps.dmabuf_modifiers) {
                let mut mod_count: c_int = 0;
                if qm(display, code_i, 0, core::ptr::null_mut(), core::ptr::null_mut(), &mut mod_count) == EGL_TRUE
                    && mod_count > 0
                {
                    let mut mods = vec![0u64; mod_count as usize];
                    let mut ext_only = vec![0 as c_uint; mod_count as usize];
                    let mut written: c_int = 0;
                    if qm(
                        display,
                        code_i,
                        mod_count,
                        mods.as_mut_ptr(),
                        ext_only.as_mut_ptr(),
                        &mut written,
                    ) == EGL_TRUE
                        && written > 0
                    {
                        for i in 0..(written as usize) {
                            // Skip external-only formats incompatible with GL_TEXTURE_2D sampling.
                            if ext_only[i] == 0 {
                                out.push(Format { code: fourcc, modifier: Modifier::from(mods[i]) });
                            }
                        }
                        continue;
                    }
                }
            }
            out.push(Format { code: fourcc, modifier: Modifier::Linear });
        }
        out
    }

    /// Inserts a GPU-side acquire fence wait without stalling the CPU.
    /// Ownership of `fence_fd` is transferred to EGL on success, or closed on failure.
    pub unsafe fn wait_acquire_fence(&self, display: *mut c_void, fence_fd: RawFd) -> bool {
        if fence_fd < 0 {
            return true;
        }
        let (Some(create), Some(wait), Some(destroy)) = (
            self.create_sync_khr,
            self.wait_sync_khr,
            self.destroy_sync_khr,
        ) else {
            let _ = close(fence_fd);
            return false;
        };
        if !self.caps.explicit_sync {
            let _ = close(fence_fd);
            return false;
        }
        let attrs = [EGL_SYNC_NATIVE_FENCE_FD_ANDROID, fence_fd, EGL_NONE];
        let sync = create(display, EGL_SYNC_NATIVE_FENCE_ANDROID, attrs.as_ptr());
        if sync == EGL_NO_SYNC_KHR {
            let _ = close(fence_fd);
            return false;
        }
        let ok = wait(display, sync, 0) == EGL_TRUE as c_int;
        let _ = destroy(display, sync);
        ok
    }

    /// Exports a native release fence FD signaled when prior GL commands complete.
    pub unsafe fn export_release_fence(&self, display: *mut c_void) -> Option<OwnedFd> {
        if !self.caps.explicit_sync {
            return None;
        }
        let (Some(create), Some(dup_fd), Some(destroy)) = (
            self.create_sync_khr,
            self.dup_native_fence_fd,
            self.destroy_sync_khr,
        ) else {
            return None;
        };
        let attrs = [EGL_NONE];
        let sync = create(display, EGL_SYNC_NATIVE_FENCE_ANDROID, attrs.as_ptr());
        if sync == EGL_NO_SYNC_KHR {
            return None;
        }
        let fd = dup_fd(display, sync);
        let _ = destroy(display, sync);
        if fd != EGL_NO_NATIVE_FENCE_FD_ANDROID && fd >= 0 {
            Some(OwnedFd::from_raw_fd(fd))
        } else {
            None
        }
    }

    /// Imports a Wayland `Dmabuf` directly into an `EGLImageKHR` bound to `tex_id` (zero-copy).
    pub unsafe fn import_dmabuf_into_texture(
        &self,
        display: *mut c_void,
        dmabuf: &Dmabuf,
        tex_id: c_uint,
        bind_texture: unsafe extern "C" fn(c_uint, c_uint),
        acquire_fence_fd: Option<RawFd>,
    ) -> Result<*mut c_void, String> {
        if !self.caps.dmabuf_import {
            if let Some(fd) = acquire_fence_fd {
                let _ = close(fd);
            }
            return Err("EGL_EXT_image_dma_buf_import unavailable".into());
        }
        let (Some(create_img), Some(bind_img)) = (self.create_image_khr, self.image_target_tex_2d) else {
            if let Some(fd) = acquire_fence_fd {
                let _ = close(fd);
            }
            return Err("EGLImageKHR functions missing".into());
        };
        if let Some(fd) = acquire_fence_fd {
            let _ = self.wait_acquire_fence(display, fd);
        }

        let size = dmabuf.size();
        let format = dmabuf.format();
        let num_planes = dmabuf.num_planes();
        if size.w <= 0 || size.h <= 0 || num_planes == 0 || num_planes > 4 {
            return Err(format!("invalid dmabuf geometry {}x{} planes={num_planes}", size.w, size.h));
        }

        let offsets: Vec<u32> = dmabuf.offsets().collect();
        let strides: Vec<u32> = dmabuf.strides().collect();
        let fds: Vec<RawFd> = dmabuf.handles().map(|h| h.as_raw_fd()).collect();
        if fds.len() < num_planes || offsets.len() < num_planes || strides.len() < num_planes {
            return Err("incomplete dmabuf plane metadata".into());
        }

        let mod_raw = u64::from(format.modifier);
        let use_mod = self.caps.dmabuf_modifiers && format.modifier != Modifier::Invalid;

        let mut attrs = Vec::with_capacity(8 + num_planes * 10);
        attrs.extend_from_slice(&[
            EGL_WIDTH, size.w,
            EGL_HEIGHT, size.h,
            EGL_LINUX_DRM_FOURCC_EXT, format.code as c_int,
            EGL_IMAGE_PRESERVED_KHR, EGL_TRUE as c_int,
        ]);
        for i in 0..num_planes {
            attrs.extend_from_slice(&[
                PLANE_ATTRS[i][0], fds[i],
                PLANE_ATTRS[i][1], offsets[i] as c_int,
                PLANE_ATTRS[i][2], strides[i] as c_int,
            ]);
            if use_mod {
                attrs.extend_from_slice(&[
                    PLANE_ATTRS[i][3], (mod_raw & 0xFFFF_FFFF) as c_int,
                    PLANE_ATTRS[i][4], (mod_raw >> 32) as c_int,
                ]);
            }
        }
        attrs.push(EGL_NONE);

        let image = create_img(
            display,
            EGL_NO_CONTEXT,
            EGL_LINUX_DMA_BUF_EXT,
            core::ptr::null_mut(),
            attrs.as_ptr(),
        );
        if image == EGL_NO_IMAGE_KHR {
            return Err(format!("eglCreateImageKHR(DMA_BUF) failed for fourcc={:?}", format.code));
        }
        bind_texture(GL_TEXTURE_2D, tex_id);
        bind_img(GL_TEXTURE_2D, image);
        Ok(image)
    }

    /// Receives an `AHardwareBuffer` over a Unix socket and binds it zero-copy to a GL texture.
    pub unsafe fn import_ahb_from_socket<'a>(
        &'a self,
        display: *mut c_void,
        sock_fd: RawFd,
        acquire_fence_fd: Option<RawFd>,
        gen_textures: unsafe extern "C" fn(c_int, *mut c_uint),
        delete_textures: unsafe extern "C" fn(c_int, *const c_uint),
        bind_texture: unsafe extern "C" fn(c_uint, c_uint),
    ) -> Result<ImportedAhb<'a>, String> {
        if !self.caps.ahb_interop {
            if let Some(fd) = acquire_fence_fd {
                let _ = close(fd);
            }
            return Err("AHardwareBuffer EGL interop unavailable".into());
        }
        let (Some(recv), Some(rel), Some(desc_fn), Some(get_buf), Some(create_img), Some(bind_img)) = (
            self.ahb_recv,
            self.ahb_release,
            self.ahb_describe,
            self.get_native_client_buffer,
            self.create_image_khr,
            self.image_target_tex_2d,
        ) else {
            if let Some(fd) = acquire_fence_fd {
                let _ = close(fd);
            }
            return Err("AHardwareBuffer symbols missing".into());
        };
        if let Some(fd) = acquire_fence_fd {
            let _ = self.wait_acquire_fence(display, fd);
        }
        let mut ahb: *mut c_void = core::ptr::null_mut();
        let rc = recv(sock_fd, &mut ahb);
        if rc != 0 || ahb.is_null() {
            return Err(format!("AHardwareBuffer_recvHandleFromUnixSocket failed (rc={rc})"));
        }
        let mut desc = AHardwareBufferDesc::default();
        desc_fn(ahb, &mut desc);
        let client_buf = get_buf(ahb);
        if client_buf.is_null() {
            rel(ahb);
            return Err("eglGetNativeClientBufferANDROID returned null".into());
        }
        let attrs = [EGL_IMAGE_PRESERVED_KHR, EGL_TRUE as c_int, EGL_NONE];
        let image = create_img(
            display,
            EGL_NO_CONTEXT,
            EGL_NATIVE_BUFFER_ANDROID,
            client_buf,
            attrs.as_ptr(),
        );
        if image == EGL_NO_IMAGE_KHR {
            rel(ahb);
            return Err("eglCreateImageKHR(NATIVE_BUFFER_ANDROID) failed".into());
        }
        let mut tex_id: c_uint = 0;
        gen_textures(1, &mut tex_id);
        bind_texture(GL_TEXTURE_2D, tex_id);
        bind_img(GL_TEXTURE_2D, image);
        Ok(ImportedAhb {
            api: self,
            display,
            desc,
            image,
            tex_id,
            ahb,
            delete_tex: delete_textures,
        })
    }

    pub unsafe fn destroy_image(&self, display: *mut c_void, image: *mut c_void) {
        if !image.is_null() {
            if let Some(destroy) = self.destroy_image_khr {
                let _ = destroy(display, image);
            }
        }
    }
}
