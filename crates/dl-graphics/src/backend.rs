// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral GPU backend selection, capability profiling, scoped driver
//! workarounds, and persistent shader/pipeline cache key derivation.
//!
//! Shared desktop crates select backends strictly from live probed capabilities
//! rather than GPU vendor names, host OS branding, or hardcoded device lists.

/// Supported GPU execution backends across native Linux and external hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuBackendKind {
    /// Direct Linux DRM/KMS + GBM + EGL/GLES + Vulkan + DMA-BUF.
    NativeLinux,
    /// Direct host-adapter hardware acceleration (e.g. external buffer interop + native sync).
    HostDirectGpu,
    /// Direct guest Vulkan/OpenGL over vendor kernel node (e.g. Turnip + Zink).
    DirectKernelVulkan,
    /// Virtualized Vulkan transport via Mesa Venus (`virglrenderer`).
    VirtualizedVenus,
    /// Virtualized Vulkan/GLES transport via gfxstream.
    VirtualizedGfxstream,
    /// CPU Vulkan software fallback (Lavapipe).
    SoftwareLavapipe,
    /// CPU OpenGL software fallback (llvmpipe / softpipe).
    SoftwareLlvmpipe,
    /// Pure CPU raster fallback when neither Vulkan nor GL software ICDs exist.
    SoftwareCpu,
}

impl GpuBackendKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativeLinux => "native-linux",
            Self::HostDirectGpu => "host-direct-gpu",
            Self::DirectKernelVulkan => "direct-kernel-vulkan",
            Self::VirtualizedVenus => "virtualized-venus",
            Self::VirtualizedGfxstream => "virtualized-gfxstream",
            Self::SoftwareLavapipe => "software-lavapipe",
            Self::SoftwareLlvmpipe => "software-llvmpipe",
            Self::SoftwareCpu => "software-cpu",
        }
    }

    pub const fn is_hardware_accelerated(self) -> bool {
        matches!(
            self,
            Self::NativeLinux
                | Self::HostDirectGpu
                | Self::DirectKernelVulkan
                | Self::VirtualizedVenus
                | Self::VirtualizedGfxstream
        )
    }

    pub const fn is_software(self) -> bool {
        !self.is_hardware_accelerated()
    }
}

/// PCI/Khronos vendor classification for diagnostics and scoped workarounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuVendor {
    Qualcomm,
    Arm,
    Amd,
    Intel,
    Nvidia,
    Apple,
    ImgTec,
    Samsung,
    MesaSoftware,
    Unknown(u32),
}

impl GpuVendor {
    pub const fn from_vendor_id(vendor_id: u32) -> Self {
        match vendor_id {
            0x5143 => Self::Qualcomm,
            0x13B5 => Self::Arm,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            0x10DE => Self::Nvidia,
            0x106B => Self::Apple,
            0x1010 => Self::ImgTec,
            0x144D => Self::Samsung,
            0x10005 => Self::MesaSoftware,
            other => Self::Unknown(other),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Qualcomm => "qualcomm",
            Self::Arm => "arm",
            Self::Amd => "amd",
            Self::Intel => "intel",
            Self::Nvidia => "nvidia",
            Self::Apple => "apple",
            Self::ImgTec => "imgtec",
            Self::Samsung => "samsung",
            Self::MesaSoftware => "mesa-software",
            Self::Unknown(_) => "unknown",
        }
    }
}

/// Detects whether a GL/Vulkan renderer string represents a CPU software rasterizer.
pub fn is_software_renderer_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("llvmpipe")
        || lower.contains("softpipe")
        || lower.contains("swiftshader")
        || lower.contains("lavapipe")
        || lower.contains("swrast")
        || lower.contains("software rasterizer")
}

/// Platform-neutral snapshot of live probed GPU driver capabilities.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuCapabilitiesProfile {
    pub device_name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_id: u32,
    pub driver_name: String,
    pub driver_info: String,
    pub vulkan_version: (u32, u32, u32),
    pub gl_version: String,
    pub gl_renderer: String,
    pub gl_vendor: String,
    pub max_image_dim_2d: u32,
    pub queue_family_count: u32,
    pub device_local_heap_mib: u64,
    pub host_visible_heap_mib: u64,
    pub timeline_semaphore: bool,
    pub synchronization2: bool,
    pub dynamic_rendering: bool,
    pub buffer_device_address: bool,
    pub descriptor_indexing: bool,
    pub graphics_pipeline_library: bool,
    pub extended_dynamic_state3: bool,
    pub pipeline_creation_cache_control: bool,
    pub ext_memory_fd: bool,
    pub ext_memory_dma_buf: bool,
    pub ext_image_drm_format_modifier: bool,
    pub ext_queue_family_foreign: bool,
    pub ext_memory_dma_buf_import_export: bool,
    pub ext_memory_opaque_fd: bool,
    pub ext_memory_host_native_buffer: bool,
    pub ext_semaphore_sync_fd: bool,
    pub ext_semaphore_opaque_fd: bool,
    pub ext_fence_sync_fd: bool,
    pub ext_fence_opaque_fd: bool,
    pub egl_dmabuf_import: bool,
    pub egl_dmabuf_modifiers: bool,
    pub egl_host_native_buffer: bool,
    pub egl_native_fence_sync: bool,
    pub egl_swap_with_damage: bool,
    pub egl_buffer_age: bool,
    pub egl_presentation_time: bool,
    pub direct_drm_available: bool,
    pub direct_kernel_vulkan_available: bool,
    pub venus_server_available: bool,
    pub gfxstream_host_available: bool,
    pub software_vulkan_available: bool,
    pub software_gl_available: bool,
    pub is_software_device: bool,
}

impl GpuCapabilitiesProfile {
    pub fn vendor(&self) -> GpuVendor {
        GpuVendor::from_vendor_id(self.vendor_id)
    }

    /// True iff the host Vulkan driver satisfies all prerequisites verified
    /// for stable Mesa Venus (`virglrenderer`) command-ring execution and
    /// zero-copy DMA-BUF sharing (missing these caused live `SIGABRT` on
    /// stock mobile Vulkan drivers lacking `dma_buf` + `drm_format_modifier`).
    pub fn supports_venus_full(&self) -> bool {
        !self.is_software_device
            && self.vulkan_version.0 >= 1
            && self.vulkan_version.1 >= 2
            && self.ext_memory_fd
            && self.ext_memory_dma_buf
            && self.ext_image_drm_format_modifier
            && self.ext_queue_family_foreign
    }

    /// True iff the host driver exposes zero-copy external memory + native sync FD interop
    /// without relying on Linux `dma_buf` EGL import.
    pub fn supports_host_native_zero_copy(&self) -> bool {
        !self.is_software_device
            && (self.egl_host_native_buffer || self.ext_memory_host_native_buffer)
            && (self.egl_native_fence_sync || self.ext_fence_sync_fd || self.ext_semaphore_sync_fd)
    }

    pub fn supports_linux_dmabuf_zero_copy(&self) -> bool {
        !self.is_software_device
            && (self.egl_dmabuf_import || self.ext_memory_dma_buf_import_export)
    }

    pub fn vulkan_version_string(&self) -> String {
        let (maj, min, pat) = self.vulkan_version;
        if maj == 0 {
            "unavailable".to_string()
        } else {
            format!("{maj}.{min}.{pat}")
        }
    }
}

/// Output of capability-based GPU backend selection (always includes an honest reason).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendSelection {
    pub backend: GpuBackendKind,
    pub reason: String,
    pub fallback_reason: Option<String>,
    pub workarounds: Vec<DriverWorkaround>,
}

/// Selects the strongest supported GPU backend from live capabilities only.
pub fn select_gpu_backend(profile: &GpuCapabilitiesProfile) -> BackendSelection {
    let workarounds = resolve_workarounds(profile);
    let has_vk_hw = !profile.is_software_device && profile.vulkan_version.0 >= 1;

    if profile.direct_drm_available && !profile.is_software_device {
        return BackendSelection {
            backend: GpuBackendKind::NativeLinux,
            reason: "direct DRM/KMS + GBM + EGL/Vulkan hardware node available".to_string(),
            fallback_reason: None,
            workarounds,
        };
    }

    if profile.direct_kernel_vulkan_available && has_vk_hw {
        return BackendSelection {
            backend: GpuBackendKind::DirectKernelVulkan,
            reason: format!(
                "direct kernel Vulkan driver ready (dmabuf={}, modifiers={}, sync_fd={})",
                profile.ext_memory_dma_buf,
                profile.ext_image_drm_format_modifier,
                profile.ext_semaphore_sync_fd
            ),
            fallback_reason: None,
            workarounds,
        };
    }

    if profile.supports_host_native_zero_copy() && !profile.venus_server_available {
        return BackendSelection {
            backend: GpuBackendKind::HostDirectGpu,
            reason: "host native external-buffer + native fence sync interop verified".to_string(),
            fallback_reason: Some(
                "direct guest kernel Vulkan node unavailable; host presenter uses native buffer interop"
                    .to_string(),
            ),
            workarounds,
        };
    }

    if profile.venus_server_available && profile.supports_venus_full() {
        return BackendSelection {
            backend: GpuBackendKind::VirtualizedVenus,
            reason:
                "Venus host requirements verified (dma_buf + drm_format_modifier + foreign queue)"
                    .to_string(),
            fallback_reason: None,
            workarounds,
        };
    }

    let venus_reject = if !profile.supports_venus_full() {
        Some(format!(
            "Venus rejected: missing required host extensions (dma_buf={}, modifier={}, foreign_queue={}, mem_fd={})",
            profile.ext_memory_dma_buf,
            profile.ext_image_drm_format_modifier,
            profile.ext_queue_family_foreign,
            profile.ext_memory_fd
        ))
    } else {
        None
    };

    if profile.gfxstream_host_available && has_vk_hw {
        return BackendSelection {
            backend: GpuBackendKind::VirtualizedGfxstream,
            reason: "gfxstream host backend available with hardware Vulkan".to_string(),
            fallback_reason: venus_reject,
            workarounds,
        };
    }

    if profile.supports_host_native_zero_copy() {
        return BackendSelection {
            backend: GpuBackendKind::HostDirectGpu,
            reason: "host native external-buffer + sync_fd interop verified".to_string(),
            fallback_reason: venus_reject,
            workarounds,
        };
    }

    if profile.software_vulkan_available {
        return BackendSelection {
            backend: GpuBackendKind::SoftwareLavapipe,
            reason: "software Vulkan (Lavapipe) fallback active".to_string(),
            fallback_reason: venus_reject
                .or_else(|| Some("no hardware GPU backend available".to_string())),
            workarounds,
        };
    }

    if profile.software_gl_available {
        return BackendSelection {
            backend: GpuBackendKind::SoftwareLlvmpipe,
            reason: "software OpenGL (llvmpipe) fallback active".to_string(),
            fallback_reason: venus_reject.or_else(|| {
                Some("no hardware GPU or software Vulkan backend available".to_string())
            }),
            workarounds,
        };
    }

    BackendSelection {
        backend: GpuBackendKind::SoftwareCpu,
        reason: "CPU raster fallback active (no GPU or Mesa software ICD available)".to_string(),
        fallback_reason: venus_reject
            .or_else(|| Some("no Vulkan or OpenGL driver available".to_string())),
        workarounds,
    }
}

/// Scoped, documented driver workaround identifier applied only when matched by capabilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DriverWorkaround {
    /// Disable `EGL_EXT_buffer_age` incremental age assumptions; use full or explicit tracked damage.
    DisableBufferAge,
    /// Skip `EGL_EXT_image_dma_buf_import` calls when driver does not advertise the extension.
    NoEglDmabufImport,
    /// Use `SYNC_FD` only for external semaphores/fences when `OPAQUE_FD` reports zero features.
    SyncFdOnlyExternalSync,
    /// Avoid Venus `vtest` against host drivers missing `dma_buf` + `drm_format_modifier`.
    RejectVenusMissingDmabuf,
    /// Prefer `glTexSubImage2D` or `GL_UNPACK_ROW_LENGTH` only on GLES3+ contexts.
    ForceTightRowUnpackOnGles2,
    /// Force Cairo/CPU client toolkit presentation over `wl_shm` when Zink `wl_shm` swaps black.
    SafeShmToolkitFallback,
    /// Disable `VK_EXT_graphics_pipeline_library` assumptions when absent on driver.
    NoGraphicsPipelineLibrary,
}

impl DriverWorkaround {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DisableBufferAge => "disable-buffer-age",
            Self::NoEglDmabufImport => "no-egl-dmabuf-import",
            Self::SyncFdOnlyExternalSync => "sync-fd-only-external-sync",
            Self::RejectVenusMissingDmabuf => "reject-venus-missing-dmabuf",
            Self::ForceTightRowUnpackOnGles2 => "force-tight-row-unpack-gles2",
            Self::SafeShmToolkitFallback => "safe-shm-toolkit-fallback",
            Self::NoGraphicsPipelineLibrary => "no-graphics-pipeline-library",
        }
    }

    pub const fn summary(self) -> &'static str {
        match self {
            Self::DisableBufferAge => "Driver omits EGL_EXT_buffer_age; track damage explicitly",
            Self::NoEglDmabufImport => {
                "Driver omits EGL_EXT_image_dma_buf_import; use host native buffers or wl_shm"
            }
            Self::SyncFdOnlyExternalSync => {
                "Driver lacks OPAQUE_FD semaphore/fence export; use SYNC_FD handles only"
            }
            Self::RejectVenusMissingDmabuf => {
                "Host Vulkan omits dma_buf/drm_format_modifier required by Venus"
            }
            Self::ForceTightRowUnpackOnGles2 => {
                "GLES2 context lacks GL_UNPACK_ROW_LENGTH; pack strided rows before upload"
            }
            Self::SafeShmToolkitFallback => {
                "Use safe 2D wl_shm toolkit rendering when zwp_linux_dmabuf_v1 is inactive"
            }
            Self::NoGraphicsPipelineLibrary => {
                "Driver omits VK_EXT_graphics_pipeline_library; compile monolithic pipelines"
            }
        }
    }
}

/// Evaluates all scoped driver workarounds strictly from live capability flags.
pub fn resolve_workarounds(profile: &GpuCapabilitiesProfile) -> Vec<DriverWorkaround> {
    let mut out = Vec::new();
    if !profile.egl_buffer_age {
        out.push(DriverWorkaround::DisableBufferAge);
    }
    if !profile.egl_dmabuf_import {
        out.push(DriverWorkaround::NoEglDmabufImport);
        out.push(DriverWorkaround::SafeShmToolkitFallback);
    }
    if (profile.ext_semaphore_sync_fd || profile.ext_fence_sync_fd)
        && !profile.ext_semaphore_opaque_fd
        && !profile.ext_fence_opaque_fd
    {
        out.push(DriverWorkaround::SyncFdOnlyExternalSync);
    }
    if profile.vulkan_version.0 >= 1 && !profile.supports_venus_full() {
        out.push(DriverWorkaround::RejectVenusMissingDmabuf);
    }
    if profile.gl_version.contains("OpenGL ES 2.") {
        out.push(DriverWorkaround::ForceTightRowUnpackOnGles2);
    }
    if profile.vulkan_version.0 >= 1 && !profile.graphics_pipeline_library {
        out.push(DriverWorkaround::NoGraphicsPipelineLibrary);
    }
    out
}

/// Persistent shader/pipeline cache key invalidated whenever GPU, driver, or shader source changes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShaderCacheKey {
    pub backend: GpuBackendKind,
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_version: u32,
    pub shader_revision: u32,
    pub shader_hash: u64,
}

impl ShaderCacheKey {
    /// Derives a deterministic FNV-1a 64-bit cache key scoped to hardware + driver + shader bytes.
    pub fn compute(
        backend: GpuBackendKind,
        vendor_id: u32,
        device_id: u32,
        driver_version: u32,
        shader_revision: u32,
        shader_sources: &[&[u8]],
    ) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for src in shader_sources {
            for &b in *src {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Self {
            backend,
            vendor_id,
            device_id,
            driver_version,
            shader_revision,
            shader_hash: hash,
        }
    }

    pub fn filename(&self) -> String {
        format!(
            "dl-shader-{}-{:04x}-{:04x}-{:08x}-r{}-{:016x}.bin",
            self.backend.as_str(),
            self.vendor_id,
            self.device_id,
            self.driver_version,
            self.shader_revision,
            self.shader_hash
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adreno_830_stock_profile() -> GpuCapabilitiesProfile {
        GpuCapabilitiesProfile {
            device_name: "Adreno (TM) 830".into(),
            vendor_id: 0x5143,
            device_id: 0x44050001,
            driver_id: 8,
            driver_name: "Qualcomm Technologies Inc. Adreno Vulkan Driver".into(),
            vulkan_version: (1, 3, 284),
            gl_version: "OpenGL ES 3.2".into(),
            gl_renderer: "Adreno (TM) 830".into(),
            gl_vendor: "Qualcomm".into(),
            ext_memory_fd: true,
            ext_memory_opaque_fd: true,
            ext_queue_family_foreign: true,
            ext_memory_host_native_buffer: true,
            ext_semaphore_sync_fd: true,
            ext_fence_sync_fd: true,
            egl_host_native_buffer: true,
            egl_native_fence_sync: true,
            egl_swap_with_damage: true,
            egl_presentation_time: true,
            venus_server_available: true,
            ..Default::default()
        }
    }

    #[test]
    fn rejects_venus_on_stock_adreno_830_and_selects_host_direct_gpu() {
        let p = adreno_830_stock_profile();
        assert!(!p.supports_venus_full());
        assert!(p.supports_host_native_zero_copy());
        let sel = select_gpu_backend(&p);
        assert_eq!(sel.backend, GpuBackendKind::HostDirectGpu);
        assert!(sel
            .fallback_reason
            .as_deref()
            .unwrap_or("")
            .contains("Venus rejected"));
        assert!(sel
            .workarounds
            .contains(&DriverWorkaround::DisableBufferAge));
        assert!(sel
            .workarounds
            .contains(&DriverWorkaround::NoEglDmabufImport));
        assert!(sel
            .workarounds
            .contains(&DriverWorkaround::SyncFdOnlyExternalSync));
        assert!(sel
            .workarounds
            .contains(&DriverWorkaround::RejectVenusMissingDmabuf));
        assert!(sel
            .workarounds
            .contains(&DriverWorkaround::NoGraphicsPipelineLibrary));
    }

    #[test]
    fn selects_direct_kernel_vulkan_over_venus_when_available() {
        let mut p = adreno_830_stock_profile();
        p.direct_kernel_vulkan_available = true;
        p.ext_memory_dma_buf = true;
        p.ext_image_drm_format_modifier = true;
        p.ext_memory_dma_buf_import_export = true;
        p.graphics_pipeline_library = true;
        assert!(p.supports_venus_full());
        let sel = select_gpu_backend(&p);
        assert_eq!(sel.backend, GpuBackendKind::DirectKernelVulkan);
        assert!(!sel
            .workarounds
            .contains(&DriverWorkaround::RejectVenusMissingDmabuf));
    }

    #[test]
    fn selects_native_linux_and_software_fallbacks_honestly() {
        let mut linux = adreno_830_stock_profile();
        linux.vendor_id = 0x1002;
        linux.direct_drm_available = true;
        linux.egl_dmabuf_import = true;
        linux.egl_buffer_age = true;
        let sel = select_gpu_backend(&linux);
        assert_eq!(sel.backend, GpuBackendKind::NativeLinux);
        assert!(sel.backend.is_hardware_accelerated());
        assert!(!sel
            .workarounds
            .contains(&DriverWorkaround::DisableBufferAge));

        let sw = GpuCapabilitiesProfile {
            software_vulkan_available: true,
            is_software_device: true,
            ..Default::default()
        };
        let sel_sw = select_gpu_backend(&sw);
        assert_eq!(sel_sw.backend, GpuBackendKind::SoftwareLavapipe);
        assert!(sel_sw.backend.is_software());

        assert!(is_software_renderer_name("llvmpipe (LLVM 19.1.7)"));
        assert!(is_software_renderer_name("Google SwiftShader"));
        assert!(!is_software_renderer_name("Adreno (TM) 830"));
    }

    #[test]
    fn shader_cache_key_changes_with_driver_or_source() {
        let k1 = ShaderCacheKey::compute(
            GpuBackendKind::HostDirectGpu,
            0x5143,
            0x44050001,
            0x80320050,
            1,
            &[b"vert", b"frag"],
        );
        let k2 = ShaderCacheKey::compute(
            GpuBackendKind::HostDirectGpu,
            0x5143,
            0x44050001,
            0x80320051,
            1,
            &[b"vert", b"frag"],
        );
        let k3 = ShaderCacheKey::compute(
            GpuBackendKind::HostDirectGpu,
            0x5143,
            0x44050001,
            0x80320050,
            1,
            &[b"vert", b"frag2"],
        );
        assert_ne!(k1.filename(), k2.filename());
        assert_ne!(k1.filename(), k3.filename());
    }
}
