// SPDX-License-Identifier: MIT OR Apache-2.0
//! Frame pacing, copy/readback counters, and rendering instrumentation.

/// Honest runtime counters distinguishing zero-copy GPU imports from CPU uploads/readbacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderMetrics {
    pub frames_submitted: u64,
    pub frames_skipped_idle: u64,
    pub zero_copy_imports: u64,
    pub gpu_to_gpu_copies: u64,
    pub cpu_shm_uploads: u64,
    pub cpu_readbacks: u64,
    pub format_conversions: u64,
    pub buffer_allocations: u64,
    pub sync_stalls: u64,
    pub fallback_frames: u64,
    pub last_frame_time_us: u64,
}

impl RenderMetrics {
    pub fn record_frame(&mut self, elapsed_us: u64) {
        self.frames_submitted = self.frames_submitted.saturating_add(1);
        self.last_frame_time_us = elapsed_us;
    }

    pub fn record_idle_skip(&mut self) {
        self.frames_skipped_idle = self.frames_skipped_idle.saturating_add(1);
    }

    pub fn record_zero_copy_import(&mut self) {
        self.zero_copy_imports = self.zero_copy_imports.saturating_add(1);
    }

    pub fn record_shm_upload(&mut self) {
        self.cpu_shm_uploads = self.cpu_shm_uploads.saturating_add(1);
    }

    pub fn zero_copy_ratio(&self) -> f32 {
        let total = self.zero_copy_imports.saturating_add(self.cpu_shm_uploads);
        if total == 0 {
            0.0
        } else {
            self.zero_copy_imports as f32 / total as f32
        }
    }
}
