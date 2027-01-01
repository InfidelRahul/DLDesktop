// SPDX-License-Identifier: MIT OR Apache-2.0
//! Core DLKit retained UI application framework subsystems.

pub mod animation;
pub mod app;
pub mod command;
pub mod compose;
pub mod document;
pub mod event;
pub mod history;
pub mod layout_engine;
pub mod menu;
pub mod navigation;
pub mod painter;
pub mod services;
pub mod session;
pub mod state;
pub mod text_input;
pub mod tree;
pub mod window;

pub use animation::{eval_curve, AnimationId, AnimationScheduler, SpringSpec};
pub use app::{
    AppConfig, AppContext, AppPhase, AppRuntime, Application, OutgoingDragRequest, TestHarness,
};
pub use command::{
    std_commands, CommandArg, CommandDescriptor, CommandDispatchResult, CommandHub, CommandId,
    CommandProvider, CommandRegistry, CommandScope, Shortcut,
};
pub use compose::{mount_node, mount_root, reconcile_children, UiNode};
pub use document::{Document, DocumentController, DocumentId, DocumentMetadata, DocumentType};
pub use event::{
    keycode, A11yAction, DragEvent, EventOutcome, EventPhase, GesturePayload, ImeEvent, Modifiers,
    PointerButton, PointerKind, UiEvent,
};
pub use history::{EditOperation, HistoryStack, TextReplaceOp};
pub use layout_engine::{
    diagnose_style, responsive_columns, solve_grid, solve_stack, solve_stack_diagnosed, CrossAlign,
    LayoutConstraints, LayoutDiagnostic, LayoutDiagnosticKind, LayoutPriority, LayoutStyle,
    LengthSpec, MainAlign, MeasureResult, StackChildSpec,
};
pub use menu::{MenuBarModel, MenuModel, MenuNode, ResolvedMenuEntry};
pub use navigation::{parse_deep_link, DeepLink, NavigationStackState};
pub use painter::{Painter, TextLayoutCache};
pub use services::{
    A11yBridge, AppLauncher, AppearancePreference, AudioService, AudioStatus, AutostartEntry,
    AutostartService, BluetoothService, BluetoothStatus, ClipboardService, DragDropService,
    FileDialogOptions, FileDialogService, InMemoryClipboard, NetworkService, NetworkStatus,
    NotificationRequest, NotificationService, PowerService, PowerStatus, PrintService,
    RecentDocEntry, RecentDocsService, ServiceCapabilities, ServiceError, ServiceRegistry,
    ServiceResult, SettingsService, SystemInfoService, SystemInfoSnapshot, TextInputBridge,
    UnsupportedServices, UrlOpener,
};
pub use session::{
    default_session_path, load_session, save_session_atomic, SessionSnapshot,
    SESSION_SCHEMA_VERSION,
};
pub use state::{
    batch, track_reads, BatchGuard, Binding, Computed, DepRegistrar, Observable, ReadOnlyState,
    State, StateScope, SubscriptionGuard, SubscriptionId, UiDispatcher,
};
pub use text_input::{
    detect_paragraph_direction, is_rtl_char, is_strong_ltr_char, reorder_bidi_runs, PreeditState,
    TextBuffer, TextDirection,
};
pub use tree::{
    Component, ComponentTree, DirtyFlags, Environment, EventContext, FocusPolicy, NodeId,
    NodeInteraction, NodeKey, TreeError,
};
pub use window::{WindowContent, WindowId, WindowOptions, WindowPresentation, WindowRestoration};
