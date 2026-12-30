// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-graphics`: platform-neutral GPU rendering engine, Horizon Glass material system,
//! backend selection/capability profiles, render graph, damage tracking, buffer-flow
//! tracing, frame pacing, diagnostics, and rendering instrumentation.
//!
//! Zero dependency on Smithay, host-specific buffer APIs, or shell widgets.

pub mod backend;
pub mod damage;
pub mod diagnostics;
pub mod materials;
pub mod metrics;
pub mod presenter;
pub mod render_graph;
pub mod shaders;
pub mod trace;

pub use backend::{
    is_software_renderer_name, resolve_workarounds, select_gpu_backend, BackendSelection,
    DriverWorkaround, GpuBackendKind, GpuCapabilitiesProfile, GpuVendor, ShaderCacheKey,
};
pub use damage::{DamageRect, DamageTracker};
pub use diagnostics::GpuDiagnosticsReport;
pub use materials::{
    FallbackMode, HlgLighting, MaterialClass, MaterialConfig, MaterialParams, MaterialStyle,
    MaterialTransition, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT, HLG_DEFAULT_OPTICAL_TINT,
    HLG_EDGE_TINT_INTENSITY,
};
pub use metrics::RenderMetrics;
pub use presenter::{
    BufferFormat, ExternalBufferDesc, PresenterCaps, SyncFence, ZeroCopyPathClass,
};
pub use render_graph::{PassKind, RenderGraph, RenderPass};
pub use shaders::{HORIZON_FRAG_GLES2, HORIZON_VERT_GLES2};
pub use trace::{BufferFlowStage, BufferFlowTrace, ExtendedRenderMetrics, FramePacer};
