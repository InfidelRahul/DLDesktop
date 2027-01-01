//! Host-to-compositor commands and compositor-to-host events.

use dl_core::{AccentColor, Insets, Rect, Rotation, Size, ThemeMode, UiStyle, WindowId};
use dl_ipc::{AppEntry, PowerAction};

#[derive(Clone, Debug)]
pub enum HostCommand {
    UpdateOutput {
        physical_size: Size,
        size: Size,
        scale_120: u32,
        refresh_mhz: u32,
        rotation: Rotation,
        safe_area: Insets,
    },
    PointerMotion {
        x: f64,
        y: f64,
        time_ms: u32,
    },
    PointerButton {
        button: u32,
        pressed: bool,
        time_ms: u32,
    },
    PointerAxis {
        horizontal: f64,
        vertical: f64,
        discrete_h: i32,
        discrete_v: i32,
        time_ms: u32,
    },
    PointerAxisStop {
        horizontal: bool,
        vertical: bool,
        time_ms: u32,
    },
    TouchDown {
        slot: i32,
        x: f64,
        y: f64,
        time_ms: u32,
    },
    TouchMotion {
        slot: i32,
        x: f64,
        y: f64,
        time_ms: u32,
    },
    TouchUp {
        slot: i32,
        time_ms: u32,
    },
    TouchCancel,
    Key {
        evdev_keycode: u32,
        pressed: bool,
        time_ms: u32,
    },
    TextCommit {
        text: String,
    },
    SetClipboard {
        text: String,
    },
    SetThemeMode(ThemeMode),
    SetAccentColor(AccentColor),
    SetUiStyle(UiStyle),
    SetBlurEnabled(bool),
    SetGlassOpacity(u8),
    SetGlassBlur(u8),
    SetDockPosition(dl_core::DockPosition),
    SetWallpaperVariant(u8),
    SetReducedMotion(bool),
    SetHighContrast(bool),
    SetApps(Vec<AppEntry>),
    SetClock(String),
    SetDate(String),
    SetNotchRect(Option<Rect>),
    SetTargetShortEdge(u32),
    SetDisplayProfile {
        preset: u8,
        scale_override: u8,
    },
    SetWallpaper {
        dark: bool,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    ApplyAppearanceExt(dl_shell::AppearanceExtSnapshot),
    ApplyTouchConfig(dl_core::TouchGestureConfig),
    FocusWindow(WindowId),
    MoveResizeWindow {
        id: WindowId,
        rect: Rect,
    },
    MinimizeWindow(WindowId),
    MaximizeWindow(WindowId),
    RestoreWindow(WindowId),
    CloseWindow(WindowId),
    /// Triggers the live DLKit shell accessibility action matching `node_id`
    /// (`16`=click, `32`=long-click, `64`=focus, `4096`/`8192`=scroll, `2097152`=set text).
    PerformShellA11yAction {
        node_id: u64,
        action: i32,
        text: Option<String>,
    },
    /// Signaled by host VSync (`AChoreographer` on external hosts, vblank on DRM).
    Vsync {
        timestamp_ms: u32,
    },
    /// Nanosecond-precision VSync tick used for dynamic frame pacing and presentation timestamps.
    VsyncNanos {
        timestamp_ns: i64,
    },
    /// Attach an opaque host native window handle (`EGLNativeWindowType`, etc.).
    /// Safety: caller must keep the handle alive until `DetachNativeWindow` is acknowledged.
    AttachNativeWindow {
        native_window_ptr: usize,
    },
    /// Detach and drop the `EGLSurface` synchronously without tearing down clients.
    DetachNativeWindow {
        ack: std::sync::mpsc::SyncSender<()>,
    },
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSnapshot {
    pub id: WindowId,
    pub app_id: String,
    pub title: String,
    pub geometry: Rect,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    ClientConnected {
        total: u64,
    },
    WindowMapped(WindowSnapshot),
    WindowUpdated(WindowSnapshot),
    WindowClosed(WindowId),
    ClipboardUpdated(String),
    LaunchAppRequested {
        desktop_id: String,
    },
    PowerRequested(PowerAction),
    FrameCommitted {
        count: u64,
    },
    GpuCapsReported {
        dmabuf_import: bool,
        dmabuf_modifiers: bool,
        external_gpu_interop: bool,
        explicit_sync: bool,
        format_count: usize,
    },
    /// Structured JSON snapshot from `dl-graphics::GpuDiagnosticsReport`.
    GpuDiagnosticsUpdated(String),
    Error(String),
    Stopped,
}
