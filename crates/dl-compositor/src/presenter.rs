// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral host presenter contract and compositor loop extension hook.
//!
//! Native Linux (`renderer.rs`, behind default feature `linux-egl`) and external
//! platform adapters (such as DroidLinux's `dl-platform-android`) implement this
//! trait outside `dl-core` and `dl-graphics`.

use std::any::Any;
use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::path::Path;
use std::rc::Rc;

use dl_core::{Size, ThemeMode};
use dl_graphics::{ExtendedRenderMetrics, GpuDiagnosticsReport, PresenterCaps};
use smithay::backend::allocator::Format as DmabufFormat;
use smithay::output::Output;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::wayland_server::backend::ObjectId;

use crate::state::DlCompositorState;

/// Thread-local presenter owned strictly by the `calloop` compositor event loop thread.
pub trait PresenterBackend: Any {
    fn set_theme_mode(&mut self, mode: ThemeMode);

    /// Attaches an opaque native host window handle (`EGLNativeWindowType`, etc.).
    ///
    /// # Safety
    ///
    /// `native_window` must stay valid until `detach_surface()` returns.
    unsafe fn attach_native_window(
        &mut self,
        output: &Output,
        native_window: *mut c_void,
    ) -> Result<(), String>;

    fn detach_surface(&mut self);
    fn has_surface(&self) -> bool;
    fn query_surface_size(&self) -> Option<Size>;
    fn caps(&self) -> PresenterCaps;
    /// Reports honestly whether the active renderer executes on GPU hardware.
    fn hardware_acceleration(&self) -> bool {
        self.has_surface()
    }
    /// Reports honestly whether backdrop blur shaders compiled and run efficiently.
    fn blur_supported(&self) -> bool {
        self.hardware_acceleration()
    }
    /// Updates active output refresh rate for dynamic frame-pacing budgets.
    fn set_refresh_rate_mhz(&mut self, _refresh_mhz: u32) {}
    /// Supplies target presentation timestamp (ns, `CLOCK_MONOTONIC`) for the next swap.
    fn set_presentation_time_ns(&mut self, _presentation_ns: Option<i64>) {}
    /// Snapshot of honest frame/copy/sync counters recorded by the presenter.
    fn frame_metrics(&self) -> ExtendedRenderMetrics {
        ExtendedRenderMetrics::default()
    }
    /// Structured diagnostics report describing backend, driver, sync, and copy counts.
    fn diagnostics(&self) -> GpuDiagnosticsReport {
        let caps = self.caps();
        let hw = self.hardware_acceleration();
        let mut report = GpuDiagnosticsReport {
            active_backend: if hw { "host-egl" } else { "software-cpu" }.to_string(),
            hardware_accelerated: hw,
            blur_supported: self.blur_supported(),
            dmabuf_import: caps.dmabuf_import,
            dmabuf_modifiers: caps.dmabuf_modifiers,
            external_buffer_interop: caps.external_gpu_buffer_interop,
            explicit_sync: caps.explicit_sync,
            format_count: caps.format_count,
            presentation_mode: "egl-swap".to_string(),
            zero_copy_path: caps.classify_buffer_path(false, false).as_str().to_string(),
            ..Default::default()
        };
        report.apply_metrics(&self.frame_metrics());
        report
    }
    fn query_dmabuf_formats(&self) -> Vec<DmabufFormat>;
    fn destroy_buffers(&mut self, destroyed_ids: Vec<ObjectId>);
    fn render_scene(&mut self, state: &DlCompositorState) -> Result<bool, String>;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Factory invoked lazily on the compositor thread when the first native surface attaches.
pub type PresenterFactory =
    Box<dyn FnOnce(&Output, ThemeMode) -> Result<Box<dyn PresenterBackend>, String> + Send>;

/// Optional event-loop hook allowing external host adapters to register private
/// Unix-socket IPC bridges directly on the compositor's single-threaded `calloop` loop
/// (with cleanup invoked automatically on shutdown).
pub type AuxLoopSetup = Box<
    dyn FnOnce(
            &Path,
            LoopHandle<'static, DlCompositorState>,
            Rc<RefCell<Option<Box<dyn PresenterBackend>>>>,
        ) -> io::Result<Box<dyn FnOnce()>>
        + Send,
>;
