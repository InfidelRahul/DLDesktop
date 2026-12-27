//! `dl-compositor`: portable Smithay-based multi-client Wayland compositor driven by `dl-core`.

pub(crate) mod chrome;
#[cfg(target_os = "android")]
pub mod dmabuf_android;
pub mod events;
pub mod keymap;
#[cfg(not(target_os = "android"))]
pub mod renderer;
#[cfg(target_os = "android")]
#[path = "renderer_android.rs"]
pub mod renderer;
pub mod server;
pub mod state;

pub use events::{HostCommand, HostEvent, WindowSnapshot};
pub use renderer::EglPresenter;
pub use server::{CompositorHandle, DlCompositorServer};
pub use state::{ClientState, DlCompositorState, EventCallback};
