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
use dl_graphics::PresenterCaps;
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
