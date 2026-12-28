// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-graphics`: platform-neutral GPU rendering engine, Horizon Glass material system,
//! render graph, damage tracking, buffer/fence contracts, and rendering instrumentation.
//!
//! Zero dependency on Smithay, host-specific buffer APIs, or shell widgets.

pub mod damage;
pub mod materials;
pub mod metrics;
pub mod presenter;
pub mod render_graph;
pub mod shaders;

pub use damage::{DamageRect, DamageTracker};
pub use materials::{MaterialClass, MaterialParams, MaterialTransition};
pub use metrics::RenderMetrics;
pub use presenter::{
    BufferFormat, ExternalBufferDesc, PresenterCaps, SyncFence, ZeroCopyPathClass,
};
pub use render_graph::{PassKind, RenderGraph, RenderPass};
pub use shaders::{HORIZON_FRAG_GLES2, HORIZON_VERT_GLES2};
