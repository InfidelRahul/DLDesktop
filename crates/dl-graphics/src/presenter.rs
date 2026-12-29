// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral buffer, fence, and presenter capability contracts.
//!
//! Concrete Linux (`DRM/KMS` + `linux-dmabuf`) and external host adapters
//! implement these abstractions outside `dl-core` and `dl-graphics`.

use std::os::unix::io::OwnedFd;

/// Pixel format descriptor independent of DRM/EGL/host enums.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BufferFormat {
    Rgba8888,
    Rgbx8888,
    Bgra8888,
    Bgrx8888,
    Nv12,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalBufferDesc {
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub format: BufferFormat,
    pub modifier: Option<u64>,
    pub planes: u8,
}

impl ExternalBufferDesc {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.width == 0 || self.height == 0 || self.width > 16384 || self.height > 16384 {
            return Err("invalid buffer dimensions");
        }
        if self.planes == 0 || self.planes > 4 {
            return Err("invalid plane count");
        }
        let min_stride = self.width.saturating_mul(match self.format {
            BufferFormat::Nv12 => 1,
            _ => 4,
        });
        if self.stride_bytes < min_stride {
            return Err("buffer stride smaller than row bytes");
        }
        Ok(())
    }
}

/// Owned explicit synchronization fence FD (Linux `sync_file` / platform-neutral wrapper).
pub struct SyncFence {
    fd: OwnedFd,
}

impl SyncFence {
    pub fn from_owned_fd(fd: OwnedFd) -> Self {
        Self { fd }
    }

    pub fn as_owned_fd(&self) -> &OwnedFd {
        &self.fd
    }

    pub fn into_owned_fd(self) -> OwnedFd {
        self.fd
    }
}

/// Honest classification of the active buffer presentation path (never report zero-copy blindly).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZeroCopyPathClass {
    DirectZeroCopy,
    GpuImportNoCpuCopy,
    GpuBlitCopy,
    CpuCopy,
    Unsupported,
}

impl ZeroCopyPathClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DirectZeroCopy => "direct-zero-copy",
            Self::GpuImportNoCpuCopy => "gpu-import-no-cpu-copy",
            Self::GpuBlitCopy => "gpu-blit-copy",
            Self::CpuCopy => "cpu-copy",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Honest runtime capability flags reported by the active presenter backend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresenterCaps {
    pub dmabuf_import: bool,
    pub dmabuf_modifiers: bool,
    pub external_gpu_buffer_interop: bool,
    pub explicit_sync: bool,
    pub format_count: usize,
}

impl PresenterCaps {
    /// Honestly classifies the active presentation path for the current frame/client.
    ///
    /// Never reports zero-copy merely because an import extension exists: the client
    /// must actually supply a GPU buffer, and `DirectZeroCopy` additionally requires
    /// direct scanout without composition.
    pub fn classify_buffer_path(
        &self,
        has_client_gpu_buffer: bool,
        direct_scanout: bool,
    ) -> ZeroCopyPathClass {
        let can_import = self.dmabuf_import || self.external_gpu_buffer_interop;
        if direct_scanout && has_client_gpu_buffer && can_import {
            ZeroCopyPathClass::DirectZeroCopy
        } else if has_client_gpu_buffer && can_import {
            ZeroCopyPathClass::GpuImportNoCpuCopy
        } else if has_client_gpu_buffer {
            ZeroCopyPathClass::Unsupported
        } else {
            ZeroCopyPathClass::CpuCopy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_zero_copy_paths_honestly() {
        let gpu_caps = PresenterCaps {
            dmabuf_import: true,
            dmabuf_modifiers: true,
            external_gpu_buffer_interop: false,
            explicit_sync: true,
            format_count: 2,
        };
        assert_eq!(
            gpu_caps.classify_buffer_path(true, true),
            ZeroCopyPathClass::DirectZeroCopy
        );
        assert_eq!(
            gpu_caps.classify_buffer_path(true, false),
            ZeroCopyPathClass::GpuImportNoCpuCopy
        );
        // Host supports import, yet client submitted wl_shm CPU pixels -> CpuCopy, never zero-copy.
        assert_eq!(
            gpu_caps.classify_buffer_path(false, false),
            ZeroCopyPathClass::CpuCopy
        );
        assert_eq!(
            gpu_caps.classify_buffer_path(false, true),
            ZeroCopyPathClass::CpuCopy
        );

        let ext_caps = PresenterCaps {
            external_gpu_buffer_interop: true,
            explicit_sync: true,
            ..Default::default()
        };
        assert_eq!(
            ext_caps.classify_buffer_path(true, false),
            ZeroCopyPathClass::GpuImportNoCpuCopy
        );
        assert_eq!(
            ext_caps.classify_buffer_path(false, false),
            ZeroCopyPathClass::CpuCopy
        );

        let shm_only = PresenterCaps::default();
        assert_eq!(
            shm_only.classify_buffer_path(false, false),
            ZeroCopyPathClass::CpuCopy
        );
        assert_eq!(
            shm_only.classify_buffer_path(true, false),
            ZeroCopyPathClass::Unsupported
        );
        assert_eq!(
            shm_only.classify_buffer_path(true, true),
            ZeroCopyPathClass::Unsupported
        );
    }
}
