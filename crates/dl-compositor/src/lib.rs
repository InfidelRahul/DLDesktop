//! `dl-compositor`: portable Smithay-based multi-client Wayland compositor driven by `dl-core`.

pub mod events;
pub mod keymap;
pub mod renderer;
pub mod server;
pub mod state;

pub use events::{HostCommand, HostEvent, WindowSnapshot};
pub use renderer::EglPresenter;
pub use server::{CompositorHandle, DlCompositorServer};
pub use state::{ClientState, DlCompositorState, EventCallback};
