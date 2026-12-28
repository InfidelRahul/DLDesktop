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

/// Honest runtime capability flags reported by the active presenter backend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresenterCaps {
    pub dmabuf_import: bool,
    pub dmabuf_modifiers: bool,
    pub external_gpu_buffer_interop: bool,
    pub explicit_sync: bool,
    pub format_count: usize,
}
