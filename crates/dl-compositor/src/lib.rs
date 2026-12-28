// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-compositor`: portable Smithay-based multi-client Wayland compositor driven by
//! `dl-core` and `dl-graphics`. Zero platform-specific host runtime dependencies.

pub mod chrome;
pub mod events;
pub mod keymap;
#[cfg(feature = "native-linux")]
pub mod native_linux;
pub mod presenter;
#[cfg(feature = "linux-egl")]
pub mod renderer;
pub mod server;
pub mod state;

pub use events::{HostCommand, HostEvent, WindowSnapshot};
pub use presenter::{AuxLoopSetup, PresenterBackend, PresenterFactory};
#[cfg(feature = "linux-egl")]
pub use renderer::EglPresenter;
pub use server::{CompositorHandle, DlCompositorServer};
pub use state::{ClientState, DlCompositorState, EventCallback};
