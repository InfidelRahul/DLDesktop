// SPDX-License-Identifier: MIT OR Apache-2.0
//! End-to-end buffer-flow copy tracing, dynamic refresh-rate frame pacing, and
//! extended CPU/GPU frame timing metrics.
//!
//! Zero-copy is tracked honestly per stage instead of assuming external buffer
//! API support implies zero copies across ordinary CPU-backed clients.

/// Distinct stage in the guest-application-to-display presentation pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BufferFlowStage {
    AppToCompositor,
    CompositorToPresenter,
    GpuBlit,
    CpuCopy,
    HostCompositor,
    DirectScanout,
}

impl BufferFlowStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppToCompositor => "app-to-compositor",
            Self::CompositorToPresenter => "compositor-to-presenter",
            Self::GpuBlit => "gpu-blit",
            Self::CpuCopy => "cpu-copy",
            Self::HostCompositor => "host-compositor",
            Self::DirectScanout => "direct-scanout",
        }
    }
}

/// Cumulative per-stage counters recording every copy, import, blit, and scanout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BufferFlowTrace {
    pub app_to_compositor_zero_copy: u64,
    pub app_to_compositor_cpu_copies: u64,
    pub compositor_to_presenter_zero_copy: u64,
    pub compositor_to_presenter_copies: u64,
    pub gpu_blits: u64,
    pub cpu_bytes_copied: u64,
    pub host_compositor_presents: u64,
    pub direct_scanout_presents: u64,
}

impl BufferFlowTrace {
    pub fn record(&mut self, stage: BufferFlowStage, zero_copy: bool, bytes: u64) {
        match stage {
            BufferFlowStage::AppToCompositor => {
                if zero_copy {
                    self.app_to_compositor_zero_copy =
                        self.app_to_compositor_zero_copy.saturating_add(1);
                } else {
                    self.app_to_compositor_cpu_copies =
                        self.app_to_compositor_cpu_copies.saturating_add(1);
                    self.cpu_bytes_copied = self.cpu_bytes_copied.saturating_add(bytes);
                }
            }
            BufferFlowStage::CompositorToPresenter => {
                if zero_copy {
                    self.compositor_to_presenter_zero_copy =
                        self.compositor_to_presenter_zero_copy.saturating_add(1);
                } else {
                    self.compositor_to_presenter_copies =
                        self.compositor_to_presenter_copies.saturating_add(1);
                    self.cpu_bytes_copied = self.cpu_bytes_copied.saturating_add(bytes);
                }
            }
            BufferFlowStage::GpuBlit => {
                self.gpu_blits = self.gpu_blits.saturating_add(1);
            }
            BufferFlowStage::CpuCopy => {
                self.cpu_bytes_copied = self.cpu_bytes_copied.saturating_add(bytes);
            }
            BufferFlowStage::HostCompositor => {
                self.host_compositor_presents = self.host_compositor_presents.saturating_add(1);
            }
            BufferFlowStage::DirectScanout => {
                self.direct_scanout_presents = self.direct_scanout_presents.saturating_add(1);
            }
        }
    }

    pub fn is_end_to_end_zero_copy(&self) -> bool {
        self.app_to_compositor_zero_copy > 0
            && self.app_to_compositor_cpu_copies == 0
            && self.compositor_to_presenter_copies == 0
            && self.cpu_bytes_copied == 0
    }
}

/// Extended runtime performance counters (extends `RenderMetrics` without breaking it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExtendedRenderMetrics {
    pub frames_submitted: u64,
    pub frames_skipped_idle: u64,
    pub missed_frames: u64,
    pub dropped_frames: u64,
    pub zero_copy_imports: u64,
    pub gpu_to_gpu_copies: u64,
    pub cpu_shm_uploads: u64,
    pub cpu_readbacks: u64,
    pub format_conversions: u64,
    pub buffer_allocations: u64,
    pub sync_stalls: u64,
    pub context_losses: u64,
    pub fallback_frames: u64,
    pub last_cpu_frame_us: u64,
    pub last_submit_us: u64,
    pub last_sync_wait_us: u64,
    pub last_shader_compile_us: u64,
    pub max_frame_us: u64,
    pub estimated_gpu_mem_bytes: u64,
    pub flow: BufferFlowTrace,
}

impl ExtendedRenderMetrics {
    pub fn record_submitted_frame(&mut self, cpu_us: u64, submit_us: u64, budget_us: u64) {
        self.frames_submitted = self.frames_submitted.saturating_add(1);
        self.last_cpu_frame_us = cpu_us;
        self.last_submit_us = submit_us;
        let total = cpu_us.saturating_add(submit_us);
        if total > self.max_frame_us {
            self.max_frame_us = total;
        }
        if budget_us > 0 && total > budget_us {
            self.missed_frames = self.missed_frames.saturating_add(1);
        }
    }

    pub fn record_idle_skip(&mut self) {
        self.frames_skipped_idle = self.frames_skipped_idle.saturating_add(1);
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

/// Adaptive frame-pacing controller supporting 60 / 90 / 120 / 144 Hz and variable rates.
#[derive(Clone, Copy, Debug)]
pub struct FramePacer {
    refresh_mhz: u32,
    last_vsync_ns: Option<i64>,
    last_present_ns: Option<i64>,
    max_in_flight: u32,
    in_flight: u32,
    dirty: bool,
    missed_deadlines: u64,
    dropped_frames: u64,
    idle_ticks: u64,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new(60_000)
    }
}

impl FramePacer {
    pub fn new(refresh_mhz: u32) -> Self {
        Self {
            refresh_mhz: refresh_mhz.clamp(24_000, 360_000),
            last_vsync_ns: None,
            last_present_ns: None,
            max_in_flight: 2,
            in_flight: 0,
            dirty: true,
            missed_deadlines: 0,
            dropped_frames: 0,
            idle_ticks: 0,
        }
    }

    pub fn set_refresh_rate_mhz(&mut self, refresh_mhz: u32) {
        self.refresh_mhz = refresh_mhz.clamp(24_000, 360_000);
    }

    pub fn refresh_mhz(&self) -> u32 {
        self.refresh_mhz
    }

    pub fn frame_interval_ns(&self) -> i64 {
        (1_000_000_000_000i64 / self.refresh_mhz.max(1) as i64).max(1)
    }

    pub fn frame_budget_us(&self) -> u64 {
        (self.frame_interval_ns() / 1_000) as u64
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn on_frame_completed(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }

    /// Evaluates whether a frame should be rendered for `vsync_ns`.
    /// Returns `Some(target_presentation_ns)` when work should be submitted, or `None`
    /// when idle or when the bounded frame queue is full.
    pub fn begin_vsync(&mut self, vsync_ns: i64, force_dirty: bool) -> Option<i64> {
        let interval = self.frame_interval_ns();
        if let Some(prev) = self.last_vsync_ns {
            let delta = vsync_ns.saturating_sub(prev);
            if delta > interval + interval / 2 {
                self.missed_deadlines = self.missed_deadlines.saturating_add(1);
            }
        }
        self.last_vsync_ns = Some(vsync_ns);

        if !self.dirty && !force_dirty {
            self.idle_ticks = self.idle_ticks.saturating_add(1);
            return None;
        }
        if self.in_flight >= self.max_in_flight {
            self.dropped_frames = self.dropped_frames.saturating_add(1);
            return None;
        }
        self.dirty = false;
        self.in_flight = self.in_flight.saturating_add(1);
        let target = vsync_ns.saturating_add(interval);
        self.last_present_ns = Some(target);
        Some(target)
    }

    pub fn last_present_ns(&self) -> Option<i64> {
        self.last_present_ns
    }

    pub fn missed_deadlines(&self) -> u64 {
        self.missed_deadlines
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    pub fn idle_ticks(&self) -> u64 {
        self.idle_ticks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_flow_trace_reports_zero_copy_honestly() {
        let mut t = BufferFlowTrace::default();
        t.record(BufferFlowStage::AppToCompositor, true, 0);
        t.record(BufferFlowStage::CompositorToPresenter, true, 0);
        t.record(BufferFlowStage::DirectScanout, true, 0);
        assert!(t.is_end_to_end_zero_copy());

        // One CPU-backed wl_shm upload disqualifies end-to-end zero-copy.
        t.record(BufferFlowStage::AppToCompositor, false, 4096);
        assert!(!t.is_end_to_end_zero_copy());
        assert_eq!(t.cpu_bytes_copied, 4096);
    }

    #[test]
    fn frame_pacer_adapts_refresh_rates_skips_idle_and_bounds_queue() {
        let mut fp = FramePacer::new(60_000);
        assert_eq!(fp.frame_budget_us(), 16_666);
        fp.set_refresh_rate_mhz(120_000);
        assert_eq!(fp.frame_budget_us(), 8_333);

        // First tick renders because dirty starts true.
        assert!(fp.begin_vsync(1_000_000_000, false).is_some());
        // Second tick without damage skips cleanly (idle power save).
        assert!(fp.begin_vsync(1_008_333_333, false).is_none());
        assert_eq!(fp.idle_ticks(), 1);

        // Bounding queue at max_in_flight=2 prevents unbounded backlog.
        assert!(fp.begin_vsync(1_016_666_666, true).is_some());
        assert!(fp.begin_vsync(1_025_000_000, true).is_none());
        assert_eq!(fp.dropped_frames(), 1);

        fp.on_frame_completed();
        assert!(fp.begin_vsync(1_033_333_333, true).is_some());
    }
}
