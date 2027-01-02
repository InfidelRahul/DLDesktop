//! Smithay compositor state wired directly to `dl_core::WindowManager` and `LayoutEngine`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::io::OwnedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dl_core::{
    DisplayPreset, DisplayScaleOverride, GestureArbiter, GestureKind, GestureOwner, LayoutEngine,
    LayoutInputs, OutputInfo, PlatformCapabilities, Point as DlPoint, Rect, Rotation, ScreenEdge,
    WindowId, WindowManager, WindowRole,
};
use dl_shell::{SceneBuilder, SceneCommand, ShellAction, ShellState};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::Format as DmabufFormat;
use smithay::backend::input::ButtonState;
use smithay::desktop::{
    layer_map_for_output, LayerSurface as DesktopLayerSurface, PopupKind, PopupManager, Space,
    Window, WindowSurfaceType,
};
use smithay::input::keyboard::{FilterResult, XkbConfig};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::input::touch::{DownEvent, MotionEvent as TouchMotionEvent, UpEvent};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Point, Serial, Size as SmSize, Transform, SERIAL_COUNTER};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    with_states, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier,
};
use smithay::wayland::fractional_scale::{
    with_fractional_scale, FractionalScaleHandler, FractionalScaleManagerState,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface as WlrLayerSurface, LayerSurfaceConfigure, WlrLayerShellHandler,
    WlrLayerShellState,
};
use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
    XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::text_input::TextInputManagerState;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use smithay::{
    delegate_compositor, delegate_data_device, delegate_dmabuf, delegate_fractional_scale,
    delegate_layer_shell, delegate_output, delegate_seat, delegate_session_lock, delegate_shm,
    delegate_text_input_manager, delegate_viewporter, delegate_xdg_activation,
    delegate_xdg_decoration, delegate_xdg_shell,
};

use crate::events::{HostCommand, HostEvent, WindowSnapshot};

pub type EventCallback = Arc<dyn Fn(HostEvent) + Send + Sync>;

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

pub struct DlCompositorState {
    pub display_handle: DisplayHandle,
    pub compositor_state: CompositorState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub dmabuf_global: Option<DmabufGlobal>,
    pub xdg_shell_state: XdgShellState,
    pub layer_shell_state: WlrLayerShellState,
    pub seat_state: SeatState<Self>,
    pub output_manager_state: OutputManagerState,
    pub data_device_state: DataDeviceState,
    pub viewporter_state: ViewporterState,
    pub fractional_scale_state: FractionalScaleManagerState,
    pub xdg_decoration_state: XdgDecorationState,
    pub xdg_activation_state: XdgActivationState,
    pub text_input_state: TextInputManagerState,
    pub session_lock_state: SessionLockManagerState,

    pub space: Space<Window>,
    pub popups: PopupManager,
    pub output: Output,
    pub seat: Seat<Self>,

    pub capabilities: PlatformCapabilities,
    pub output_info: OutputInfo,
    /// Multi-display topology tracking independent output geometry and `scale_120`.
    pub output_topology: dl_core::DisplayTopology,
    pub top_bar_height: u32,
    pub dock_reserved_height: u32,
    /// Target logical short-edge resolution (`0` = native 1:1 physical pixels).
    pub target_short_edge: u32,
    pub display_preset: DisplayPreset,
    pub scale_override: DisplayScaleOverride,
    pub wm: WindowManager,
    pub shell: ShellState,

    window_map: HashMap<WindowId, Window>,
    sized_windows: HashSet<WindowId>,
    session_locked: bool,
    pre_lock_focused_window: Option<WindowId>,
    lock_surfaces: HashMap<String, LockSurface>,
    surface_to_window: HashMap<smithay::reexports::wayland_server::backend::ObjectId, WindowId>,
    destroyed_buffers: Vec<smithay::reexports::wayland_server::backend::ObjectId>,
    cascade_index: usize,
    pointer_pos: Point<f64, Logical>,
    grabbed_touch_slot: Option<i32>,
    mod_alt: bool,
    mod_meta: bool,
    meta_chord_used: bool,
    gesture_arbiter: GestureArbiter,
    last_resize_configure: HashMap<WindowId, Instant>,
    pending_resize_configures: HashMap<WindowId, Rect>,
    pending_configure_serials: HashMap<WindowId, VecDeque<(Serial, u32)>>,
    pub clients_connected: u64,
    pub frames_committed: u64,
    pub surface_revision: u64,
    pub surface_revisions: HashMap<smithay::reexports::wayland_server::backend::ObjectId, u64>,
    pub wallpaper_revision: u64,
    pub wallpaper_dark: Option<(u32, u32, Vec<u8>)>,
    pub wallpaper_light: Option<(u32, u32, Vec<u8>)>,
    pub shared_a11y: Arc<std::sync::Mutex<Vec<dl_shell::kit_view::ShellA11yNode>>>,
    pub shared_a11y_gen: Arc<std::sync::atomic::AtomicU64>,
    pub should_stop: bool,
    on_event: Option<EventCallback>,
}

fn to_transform(rot: Rotation) -> Transform {
    match rot {
        Rotation::Normal => Transform::Normal,
        Rotation::Rotate90 => Transform::_90,
        Rotation::Rotate180 => Transform::_180,
        Rotation::Rotate270 => Transform::_270,
    }
}

impl DlCompositorState {
    pub fn new(
        dh: &DisplayHandle,
        output_info: OutputInfo,
        capabilities: PlatformCapabilities,
        on_event: Option<EventCallback>,
    ) -> Result<Self, String> {
        let compositor_state = CompositorState::new::<Self>(dh);
        let shm_state = ShmState::new::<Self>(dh, vec![]);
        let dmabuf_state = DmabufState::new();
        let xdg_shell_state = XdgShellState::new::<Self>(dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(dh);
        let mut seat_state = SeatState::new();
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(dh);
        let data_device_state = DataDeviceState::new::<Self>(dh);
        let viewporter_state = ViewporterState::new::<Self>(dh);
        let fractional_scale_state = FractionalScaleManagerState::new::<Self>(dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(dh);
        let xdg_activation_state = XdgActivationState::new::<Self>(dh);
        let text_input_state = TextInputManagerState::new::<Self>(dh);
        let session_lock_state = SessionLockManagerState::new::<Self, _>(dh, |_| true);

        let output = Output::new(
            "dl-output-0".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "DroidLinux".into(),
                model: "Virtual Output".into(),
            },
        );
        // Smithay Mode.size represents authoritative physical output pixels, never logical size.
        let phys = output_info.effective_physical_size();
        let mode = Mode {
            size: (phys.width as i32, phys.height as i32).into(),
            refresh: output_info.refresh_mhz as i32,
        };
        output.change_current_state(
            Some(mode),
            Some(to_transform(output_info.rotation)),
            Some(smithay::output::Scale::Fractional(output_info.scale_f64())),
            Some((0, 0).into()),
        );
        output.set_preferred(mode);
        output.create_global::<Self>(dh);

        let mut space = Space::default();
        space.map_output(&output, (0, 0));

        let mut seat = seat_state.new_wl_seat(dh, "seat0");
        if capabilities.input.pointer {
            seat.add_pointer();
        }
        if capabilities.input.keyboard {
            seat.add_keyboard(XkbConfig::default(), 200, 25)
                .map_err(|_| {
                    String::from("failed to initialize XKB keyboard (set XKB_CONFIG_ROOT)")
                })?;
        }
        if capabilities.input.touch {
            seat.add_touch();
        }

        let shell = ShellState::new(output_info, capabilities);
        let init_inputs = shell.layout_inputs(0);

        Ok(Self {
            display_handle: dh.clone(),
            compositor_state,
            shm_state,
            dmabuf_state,
            dmabuf_global: None,
            xdg_shell_state,
            layer_shell_state,
            seat_state,
            output_manager_state,
            data_device_state,
            viewporter_state,
            fractional_scale_state,
            xdg_decoration_state,
            xdg_activation_state,
            text_input_state,
            session_lock_state,
            space,
            popups: PopupManager::default(),
            output,
            seat,
            capabilities,
            output_info,
            output_topology: dl_core::DisplayTopology::single(output_info),
            top_bar_height: init_inputs.top_bar_height,
            dock_reserved_height: init_inputs.dock_reserved_height,
            target_short_edge: DisplayPreset::Standard720.target_short_edge(),
            display_preset: DisplayPreset::Standard720,
            scale_override: DisplayScaleOverride::Auto,
            wm: WindowManager::new(),
            shell,
            window_map: HashMap::new(),
            sized_windows: HashSet::new(),
            session_locked: false,
            pre_lock_focused_window: None,
            lock_surfaces: HashMap::new(),
            surface_to_window: HashMap::new(),
            destroyed_buffers: Vec::new(),
            cascade_index: 0,
            pointer_pos: (0.0, 0.0).into(),
            grabbed_touch_slot: None,
            mod_alt: false,
            mod_meta: false,
            meta_chord_used: false,
            gesture_arbiter: GestureArbiter::new(
                output_info.logical_size.width,
                output_info.logical_size.height,
            ),
            last_resize_configure: HashMap::new(),
            pending_resize_configures: HashMap::new(),
            pending_configure_serials: HashMap::new(),
            clients_connected: 0,
            frames_committed: 0,
            surface_revision: 0,
            surface_revisions: HashMap::new(),
            wallpaper_revision: 0,
            wallpaper_dark: None,
            wallpaper_light: None,
            shared_a11y: Arc::new(std::sync::Mutex::new(Vec::new())),
            shared_a11y_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            should_stop: false,
            on_event,
        })
    }

    pub fn emit(&self, ev: HostEvent) {
        if let Some(cb) = &self.on_event {
            cb(ev);
        }
    }

    pub fn layout_inputs(&self) -> LayoutInputs {
        self.shell.layout_inputs(self.window_map.len())
    }

    pub fn window_element(&self, id: WindowId) -> Option<&Window> {
        self.window_map.get(&id)
    }

    pub fn build_shell_scene(&self) -> Vec<SceneCommand> {
        let all = self.wm.all_windows();
        SceneBuilder::build(
            &self.shell,
            self.wm.workspaces(),
            &all,
            self.wm.active_workspace(),
            self.wm.z_order(),
        )
    }

    /// Emits wallpaper, blur hints, window frames/shadows, and `WindowSurfaceSlot`
    /// cutouts only — shell chrome (Top Bar, Dock, overlays) comes from `build_shell_kit_layers`.
    pub fn build_backdrop_and_windows_scene(&self) -> Vec<SceneCommand> {
        let all = self.wm.all_windows();
        SceneBuilder::build_backdrop_and_windows(
            &self.shell,
            self.wm.workspaces(),
            &all,
            self.wm.active_workspace(),
            self.wm.z_order(),
        )
    }

    /// Returns the O(1) structural generation counter for live DLKit shell chrome
    /// (zero pixel-buffer hashing).
    pub fn shell_chrome_generation(&self) -> u64 {
        let running: Vec<(WindowId, String, String, dl_core::WorkspaceId)> = self
            .wm
            .all_windows()
            .into_iter()
            .map(|w| (w.id, w.app_id.clone(), w.title.clone(), w.workspace))
            .collect();
        let active_ws_idx = self
            .wm
            .workspaces()
            .iter()
            .position(|ws| ws.id == self.wm.active_workspace())
            .unwrap_or(0);
        dl_shell::kit_view::shell_chrome_signature_with_windows(
            &self.shell,
            self.wm.workspaces(),
            &running,
            active_ws_idx,
        )
    }

    /// Renders Top Bar, Dock, and active overlay layers directly from `dl_shell::kit_view`
    /// and publishes the matching `ShellA11yNode` snapshot whenever generation changes.
    pub fn build_shell_kit_layers(&self) -> dl_shell::kit_view::ShellKitLayers {
        let running: Vec<(WindowId, String, String, dl_core::WorkspaceId)> = self
            .wm
            .all_windows()
            .into_iter()
            .map(|w| (w.id, w.app_id.clone(), w.title.clone(), w.workspace))
            .collect();
        let active_ws_idx = self
            .wm
            .workspaces()
            .iter()
            .position(|ws| ws.id == self.wm.active_workspace())
            .unwrap_or(0);
        let layers = dl_shell::kit_view::render_shell_kit_layers_with_windows(
            &self.shell,
            self.wm.workspaces(),
            &running,
            active_ws_idx,
        );
        let prev = self
            .shared_a11y_gen
            .load(std::sync::atomic::Ordering::Relaxed);
        if layers.generation != prev {
            let snap = dl_shell::kit_view::build_shell_a11y_snapshot_with_windows(
                &self.shell,
                self.wm.workspaces(),
                &running,
                active_ws_idx,
            );
            if let Ok(mut guard) = self.shared_a11y.lock() {
                *guard = snap;
            }
            self.shared_a11y_gen
                .store(layers.generation, std::sync::atomic::Ordering::Relaxed);
        }
        layers
    }

    /// Hit-tests pointer/touch taps directly against live DLKit shell chrome
    /// (Top Bar, Dock, and overlays: `QuickSettings`, `Launcher`, `Overview`,
    /// `Notifications`, `SystemMenu`).
    pub fn dispatch_shell_kit_tap(&mut self, pos: DlPoint) -> bool {
        let running: Vec<(WindowId, String, String, dl_core::WorkspaceId)> = self
            .wm
            .all_windows()
            .into_iter()
            .map(|w| (w.id, w.app_id.clone(), w.title.clone(), w.workspace))
            .collect();
        let active_ws_idx = self
            .wm
            .workspaces()
            .iter()
            .position(|ws| ws.id == self.wm.active_workspace())
            .unwrap_or(0);
        let cmds = dl_shell::kit_view::hit_test_shell_kit_commands_with_windows(
            &self.shell,
            self.wm.workspaces(),
            &running,
            active_ws_idx,
            pos,
        );
        if cmds.is_empty() {
            return false;
        }
        for cmd in cmds {
            let _ = self.dispatch_shell_kit_command(&cmd);
        }
        true
    }

    /// Executes the real DLKit shell accessibility action associated with `node_id`.
    /// Action codes match Android `AccessibilityNodeInfo.ACTION_*`:
    /// `16`=CLICK, `32`=LONG_CLICK, `4096`=SCROLL_FORWARD, `8192`=SCROLL_BACKWARD, `2097152`=SET_TEXT.
    pub fn perform_shell_a11y_action(
        &mut self,
        node_id: u64,
        action: i32,
        text: Option<String>,
    ) -> bool {
        let node = self
            .shared_a11y
            .lock()
            .ok()
            .and_then(|nodes| nodes.iter().find(|n| n.id == node_id).cloned());
        let Some(node) = node else {
            self.emit(HostEvent::Error(format!(
                "a11y action ignored: stale node_id={node_id}"
            )));
            return false;
        };
        if node.disabled {
            return false;
        }
        match action {
            2097152 => {
                if !node.editable {
                    return false;
                }
                self.shell.search_query = text.unwrap_or_default();
                true
            }
            4096 | 8192 => {
                let delta = if action == 4096 { 96.0 } else { -96.0 };
                let all = self.wm.all_windows();
                let top_first: Vec<WindowId> = self.wm.z_order().iter().rev().copied().collect();
                let center = DlPoint {
                    x: node.bounds.x + (node.bounds.width as i32 / 2),
                    y: node.bounds.y + (node.bounds.height as i32 / 2),
                };
                let actions = self.shell.on_scroll(
                    center,
                    delta,
                    &all,
                    self.wm.active_workspace(),
                    &top_first,
                );
                let _ = self.apply_shell_actions(actions);
                true
            }
            32 => {
                if let Some(cmd_str) = node.command {
                    let cmd_id = dl_kit::runtime::CommandId::new(cmd_str);
                    if self.dispatch_shell_kit_command(&cmd_id) {
                        return true;
                    }
                }
                self.shell.toggle_mode(dl_shell::ShellMode::QuickSettings);
                true
            }
            _ => {
                let Some(cmd_str) = node.command else {
                    self.emit(HostEvent::Error(format!(
                        "a11y node {node_id} ({}) has no command",
                        node.label
                    )));
                    return false;
                };
                let cmd_id = dl_kit::runtime::CommandId::new(cmd_str);
                self.dispatch_shell_kit_command(&cmd_id)
            }
        }
    }

    /// Renders active DLKit-backed shell overlays (`QuickSettings`, `Launcher`,
    /// or `Toasts`) directly from `dl_shell::kit_view` for live composition.
    pub fn build_shell_kit_overlay(&self) -> Option<(dl_core::Rect, dl_ui::Canvas)> {
        let running: Vec<(WindowId, String)> = self
            .wm
            .all_windows()
            .into_iter()
            .map(|w| (w.id, w.app_id.clone()))
            .collect();
        let active_ws_idx = self
            .wm
            .workspaces()
            .iter()
            .position(|ws| ws.id == self.wm.active_workspace())
            .unwrap_or(0);
        dl_shell::kit_view::render_shell_kit_overlay(
            &self.shell,
            self.wm.workspaces(),
            &running,
            active_ws_idx,
        )
    }

    /// Routes DLKit Shell `CommandId` emissions directly to real compositor actions.
    pub fn dispatch_shell_kit_command(&mut self, command: &dl_kit::runtime::CommandId) -> bool {
        let actions = dl_shell::kit_view::dispatch_shell_kit_command_in_workspaces(
            command,
            &mut self.shell,
            self.wm.workspaces(),
        );
        if actions.is_empty() {
            return false;
        }
        self.apply_shell_actions(actions)
    }

    fn sync_toplevel_metadata(&mut self, id: WindowId, surface: &WlSurface) {
        let (title, app_id) = with_states(surface, |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|m| m.lock().ok())
                .map(|attrs| (attrs.title.clone(), attrs.app_id.clone()))
                .unwrap_or((None, None))
        });
        let changed = self.wm.window(id).is_some_and(|w| {
            title.as_deref().is_some_and(|t| t != w.title)
                || app_id.as_deref().is_some_and(|a| a != w.app_id)
        });
        if changed {
            let _ = self.wm.set_metadata(id, title, app_id.clone());
            // Apply balanced Horizon Glass initial geometry once `org.dl.settings` identifies itself.
            if !self.sized_windows.contains(&id) {
                if let Some(aid) = app_id.as_deref().filter(|a| !a.is_empty()) {
                    self.sized_windows.insert(id);
                    if aid.to_ascii_lowercase().contains("settings") {
                        let inputs = self.layout_inputs();
                        if matches!(
                            inputs.layout_class(),
                            dl_core::LayoutClass::WideDesktop | dl_core::LayoutClass::Tablet
                        ) {
                            let min = self
                                .wm
                                .window(id)
                                .map(|w| w.min_size)
                                .unwrap_or(dl_core::Size::new(200, 140));
                            let target =
                                LayoutEngine::initial_floating_rect_for_app(&inputs, aid, min, 0);
                            if self.wm.move_resize(id, target).is_ok() {
                                self.configure_toplevel(id, target);
                            }
                        }
                    }
                }
            }
            if let Some(snap) = self.snapshot(id) {
                self.emit(HostEvent::WindowUpdated(snap));
            }
        }
    }

    fn apply_shell_actions(&mut self, actions: Vec<ShellAction>) -> bool {
        let mut forward = false;
        for action in actions {
            match action {
                ShellAction::FocusWindow(id) => self.focus_window(id),
                ShellAction::MoveResizeWindow { id, rect } => {
                    self.handle_command(HostCommand::MoveResizeWindow { id, rect });
                }
                ShellAction::MinimizeWindow(id) => {
                    self.handle_command(HostCommand::MinimizeWindow(id));
                }
                ShellAction::MaximizeWindow(id) => {
                    self.handle_command(HostCommand::MaximizeWindow(id));
                }
                ShellAction::RestoreWindow(id) => {
                    self.handle_command(HostCommand::RestoreWindow(id));
                }
                ShellAction::CloseWindow(id) => {
                    self.handle_command(HostCommand::CloseWindow(id));
                }
                ShellAction::SwitchWorkspace(ws) => {
                    if self.wm.switch_workspace(ws).is_ok() {
                        if let Some(next_focus) = self.wm.focused_window() {
                            self.focus_window(next_focus);
                        }
                    }
                }
                ShellAction::AddWorkspace { name } => {
                    let ws = self.wm.add_workspace(name);
                    let _ = self.wm.switch_workspace(ws);
                }
                ShellAction::MoveWindowToWorkspace { id, workspace } => {
                    let _ = self.wm.move_to_workspace(id, workspace);
                }
                ShellAction::SaveDockOrder { pinned } => {
                    let path = dl_shell::ShellState::default_dock_order_path();
                    if let Err(err) = dl_shell::ShellState::save_dock_order_to(&path, &pinned) {
                        eprintln!("dl-compositor: failed to persist dock order: {err}");
                    }
                }
                ShellAction::LaunchApp { desktop_id } => {
                    self.emit(HostEvent::LaunchAppRequested { desktop_id });
                }
                ShellAction::RequestPower(act) => {
                    if matches!(act, dl_ipc::PowerAction::Lock) {
                        self.begin_session_lock();
                    } else {
                        self.emit(HostEvent::PowerRequested(act));
                    }
                }
                ShellAction::LockSession => {
                    self.begin_session_lock();
                }
                ShellAction::SwitchUser => {
                    self.emit(HostEvent::PowerRequested(dl_ipc::PowerAction::SwitchUser));
                }
                ShellAction::SetThemeMode(mode) => {
                    self.shell.theme_mode = mode;
                }
                ShellAction::SetUiStyle(style) => {
                    self.shell.set_ui_style(style);
                }
                ShellAction::SetReducedMotion(v) => {
                    self.shell.reduced_motion = v;
                }
                ShellAction::SetHighContrast(v) => {
                    self.shell.high_contrast = v;
                }
                ShellAction::ForwardToCompositor => forward = true,
                ShellAction::OpenPath { .. }
                | ShellAction::RunInTerminal { .. }
                | ShellAction::Redraw => {}
            }
        }
        forward
    }

    fn client_content_rect(&self, id: WindowId, frame: Rect) -> Rect {
        if let Some(rec) = self.wm.window(id) {
            if rec.state == dl_core::WindowState::Fullscreen {
                return frame;
            }
            return self.shell.window_chrome_rects(rec).content;
        }
        frame
    }

    fn snapshot(&self, id: WindowId) -> Option<WindowSnapshot> {
        let rec = self.wm.window(id)?;
        Some(WindowSnapshot {
            id: rec.id,
            app_id: rec.app_id.clone(),
            title: rec.title.clone(),
            geometry: rec.geometry,
            focused: rec.focused,
        })
    }

    fn flush_pending_resizes(&mut self, force: bool) {
        if self.pending_resize_configures.is_empty() {
            return;
        }
        let now = Instant::now();
        let ready: Vec<(WindowId, Rect)> = self
            .pending_resize_configures
            .iter()
            .filter(|(id, _)| {
                force
                    || self
                        .last_resize_configure
                        .get(id)
                        .is_none_or(|t| now.duration_since(*t) >= Duration::from_millis(16))
            })
            .map(|(id, rect)| (*id, *rect))
            .collect();
        for (id, rect) in ready {
            self.pending_resize_configures.remove(&id);
            if self.window_map.contains_key(&id) {
                self.configure_toplevel(id, rect);
                self.last_resize_configure.insert(id, now);
            }
        }
    }

    fn configure_toplevel(&mut self, id: WindowId, rect: Rect) {
        let content = self.client_content_rect(id, rect);
        if let Some(window) = self.window_map.get(&id) {
            if let Some(tl) = window.toplevel() {
                let state = self.wm.window(id).map(|w| w.state);
                tl.with_pending_state(|s| {
                    s.size = Some(SmSize::from((content.width as i32, content.height as i32)));
                    match state {
                        Some(dl_core::WindowState::Maximized) => {
                            s.states.set(xdg_toplevel::State::Maximized);
                            s.states.unset(xdg_toplevel::State::Fullscreen);
                        }
                        Some(dl_core::WindowState::Fullscreen) => {
                            s.states.set(xdg_toplevel::State::Fullscreen);
                            s.states.unset(xdg_toplevel::State::Maximized);
                        }
                        _ => {
                            s.states.unset(xdg_toplevel::State::Maximized);
                            s.states.unset(xdg_toplevel::State::Fullscreen);
                        }
                    }
                    if self.wm.focused_window() == Some(id) {
                        s.states.set(xdg_toplevel::State::Activated);
                    } else {
                        s.states.unset(xdg_toplevel::State::Activated);
                    }
                });
                let serial = tl.send_configure();
                if let Ok(wm_serial) = self.wm.issue_configure(id, rect) {
                    let queue = self.pending_configure_serials.entry(id).or_default();
                    if queue.len() >= 64 {
                        queue.pop_front();
                    }
                    queue.push_back((serial, wm_serial));
                }
            }
            self.space
                .map_element(window.clone(), (content.x, content.y), false);
        }
    }

    /// Matches a client-acknowledged XDG configure `serial` to the corresponding
    /// `dl_core::WindowManager` configure serial and clears `pending_configure_serial`.
    pub fn acknowledge_configure(&mut self, surface: &WlSurface, serial: Serial) {
        let Some(&id) = self.surface_to_window.get(&surface.id()) else {
            return;
        };
        let matched_wm_serial = self
            .pending_configure_serials
            .get_mut(&id)
            .and_then(|queue| {
                let pos = queue.iter().position(|(s, _)| *s == serial)?;
                let (_, wm_serial) = queue.remove(pos)?;
                // Older unacked configures are superseded once a newer serial is acked.
                queue.drain(..pos);
                Some(wm_serial)
            });
        if let Some(wm_serial) = matched_wm_serial {
            let _ = self.wm.ack_configure(id, wm_serial);
        }
    }

    fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.space.element_under(pos).and_then(|(window, loc)| {
            window
                .surface_under(pos - loc.to_f64(), WindowSurfaceType::ALL)
                .map(|(s, off)| (s, (off + loc).to_f64()))
        })
    }

    fn ensure_keyboard_focus(&mut self) {
        let needs_focus = self
            .seat
            .get_keyboard()
            .is_some_and(|kbd| kbd.current_focus().is_none());
        if needs_focus {
            if let Some(id) = self.wm.focused_window() {
                let target_surface = self
                    .window_map
                    .get(&id)
                    .and_then(|w| w.toplevel().map(|t| t.wl_surface().clone()));
                if let Some(kbd) = self.seat.get_keyboard() {
                    let serial = SERIAL_COUNTER.next_serial();
                    kbd.set_focus(self, target_surface, serial);
                }
            }
        }
    }

    /// Returns `true` when `ext-session-lock-v1` (or compositor lock) is active.
    pub fn is_session_locked(&self) -> bool {
        self.session_locked
    }

    /// Returns the active lock surface bound to `output_name`, if still alive.
    pub fn lock_surface_for_output(&self, output_name: &str) -> Option<&LockSurface> {
        self.lock_surfaces.get(output_name).filter(|s| s.alive())
    }

    /// Number of currently alive output lock surfaces.
    pub fn lock_surface_count(&self) -> usize {
        self.lock_surfaces.values().filter(|s| s.alive()).count()
    }

    /// Activates fail-closed session locking: hides client content, clears client
    /// input focus, cancels grabs/gestures, and preserves all open user windows.
    pub fn begin_session_lock(&mut self) {
        if !self.session_locked {
            self.pre_lock_focused_window = self.wm.focused_window();
        }
        self.session_locked = true;
        self.grabbed_touch_slot = None;
        let _ = self.gesture_arbiter.cancel_all();
        self.shell.mode = dl_shell::ShellMode::Desktop;
        if let Some(kbd) = self.seat.get_keyboard() {
            let serial = SERIAL_COUNTER.next_serial();
            kbd.set_focus(self, None, serial);
        }
        if let Some(touch) = self.seat.get_touch() {
            touch.cancel(self);
        }
        if let Some(ptr) = self.seat.get_pointer() {
            let serial = SERIAL_COUNTER.next_serial();
            ptr.motion(
                self,
                None,
                &MotionEvent {
                    location: self.pointer_pos,
                    serial,
                    time: 0,
                },
            );
            ptr.frame(self);
        }
    }

    /// Releases the session lock after authenticated unlock and restores the
    /// exact pre-lock window focus without terminating the session.
    pub fn finish_session_unlock(&mut self) {
        self.session_locked = false;
        self.lock_surfaces.clear();
        if let Some(wid) = self.pre_lock_focused_window.take() {
            if self.wm.window(wid).is_some() {
                self.focus_window(wid);
            }
        }
    }

    /// Explicit compositor recovery hook for a crashed lock client (never exposed
    /// to ordinary Wayland clients).
    pub fn recover_session_lock_after_crash(&mut self) {
        if self.session_locked && self.lock_surface_count() == 0 {
            // Keep locked unless explicitly recovered after re-spawning greeter/auth;
            // caller invokes `finish_session_unlock` only after verified re-auth.
            self.lock_surfaces.clear();
        }
    }

    fn focus_window(&mut self, id: WindowId) {
        if self.session_locked {
            return;
        }
        if self.wm.focus_window(id).is_err() {
            return;
        }
        let target_surface = self
            .window_map
            .get(&id)
            .and_then(|w| w.toplevel().map(|t| t.wl_surface().clone()));
        if let Some(window) = self.window_map.get(&id).cloned() {
            self.space.raise_element(&window, true);
        }
        if let Some(kbd) = self.seat.get_keyboard() {
            let serial = SERIAL_COUNTER.next_serial();
            kbd.set_focus(self, target_surface, serial);
        }
        let all_ids: Vec<WindowId> = self.window_map.keys().copied().collect();
        for wid in all_ids {
            if let Some(rect) = self.wm.window(wid).map(|w| w.geometry) {
                self.configure_toplevel(wid, rect);
            }
        }
        if let Some(snap) = self.snapshot(id) {
            self.emit(HostEvent::WindowUpdated(snap));
        }
    }

    /// Advertises `zwp_linux_dmabuf_v1` (v4 feedback) only after the live GPU renderer
    /// verifies `EGL_EXT_image_dma_buf_import` support and queries real driver formats.
    pub fn configure_backend_graphics_caps(
        &mut self,
        hardware_acceleration: bool,
        blur_supported: bool,
        dmabuf_import: bool,
        explicit_sync: bool,
        formats: Vec<DmabufFormat>,
    ) {
        self.capabilities.graphics.hardware_acceleration = hardware_acceleration;
        self.capabilities.graphics.blur_supported = blur_supported;
        self.shell.capabilities.graphics.hardware_acceleration = hardware_acceleration;
        self.shell.capabilities.graphics.blur_supported = blur_supported;
        self.configure_zero_copy_caps(dmabuf_import, explicit_sync, formats);
    }

    pub fn configure_zero_copy_caps(
        &mut self,
        dmabuf_import: bool,
        explicit_sync: bool,
        formats: Vec<DmabufFormat>,
    ) {
        self.capabilities.graphics.dmabuf_import = dmabuf_import;
        self.capabilities.graphics.explicit_sync = explicit_sync;
        self.shell.capabilities.graphics.dmabuf_import = dmabuf_import;
        self.shell.capabilities.graphics.explicit_sync = explicit_sync;

        if dmabuf_import && !formats.is_empty() && self.dmabuf_global.is_none() {
            let global = match DmabufFeedbackBuilder::new(0, formats.clone()).build() {
                Ok(feedback) => self
                    .dmabuf_state
                    .create_global_with_default_feedback::<Self>(&self.display_handle, &feedback),
                Err(_) => self
                    .dmabuf_state
                    .create_global::<Self>(&self.display_handle, formats),
            };
            self.dmabuf_global = Some(global);
        }
    }

    pub fn take_destroyed_buffers(
        &mut self,
    ) -> Vec<smithay::reexports::wayland_server::backend::ObjectId> {
        core::mem::take(&mut self.destroyed_buffers)
    }

    fn apply_output_reconfig(&mut self, next: OutputInfo) {
        if !self.output_info.differs_from(next) {
            return;
        }
        let prev = self.output_info;
        let prev_landscape = prev.logical_size.width >= prev.logical_size.height;
        let new_landscape = next.logical_size.width >= next.logical_size.height;
        let orientation_flipped = prev_landscape != new_landscape;
        let logical_changed = prev.logical_size != next.logical_size
            || prev.scale_120 != next.scale_120
            || prev.safe_area != next.safe_area;

        self.output_info = next;
        let origin = self
            .output_topology
            .output_by_id(next.id)
            .map(|o| o.origin)
            .unwrap_or(DlPoint { x: 0, y: 0 });
        self.output_topology.upsert(next, origin, true);
        self.gesture_arbiter
            .set_viewport(next.logical_size.width, next.logical_size.height);
        self.shell.on_output_changed(self.output_info);
        let inputs = self.layout_inputs();
        self.top_bar_height = inputs.top_bar_height;
        self.dock_reserved_height = inputs.dock_reserved_height;

        // Smithay Mode.size is strictly physical output pixels (never logical size).
        let phys = next.effective_physical_size();
        let mode = Mode {
            size: (phys.width as i32, phys.height as i32).into(),
            refresh: next.refresh_mhz as i32,
        };
        self.output.change_current_state(
            Some(mode),
            Some(to_transform(next.rotation)),
            Some(smithay::output::Scale::Fractional(next.scale_f64())),
            Some((0, 0).into()),
        );
        self.output.set_preferred(mode);

        // Push updated fractional scale immediately to every mapped client surface.
        let surfaces: Vec<WlSurface> = self
            .window_map
            .values()
            .filter_map(|w| w.toplevel().map(|t| t.wl_surface().clone()))
            .collect();
        for surf in surfaces {
            self.sync_output_scale(&surf);
        }

        if logical_changed || orientation_flipped {
            let work = inputs.work_area();
            let ids: Vec<WindowId> = self.window_map.keys().copied().collect();
            for (idx, id) in ids.into_iter().enumerate() {
                let Some(rec) = self.wm.window(id).cloned() else {
                    continue;
                };
                let next_rect = match rec.state {
                    dl_core::WindowState::Maximized => work,
                    dl_core::WindowState::Fullscreen => {
                        Rect::new(0, 0, next.logical_size.width, next.logical_size.height)
                    }
                    dl_core::WindowState::Mapped if orientation_flipped => {
                        LayoutEngine::initial_floating_rect(&inputs, rec.min_size, idx)
                    }
                    _ => LayoutEngine::clamp_into(rec.geometry, work, rec.min_size),
                };
                let _ = self.wm.move_resize(id, next_rect);
                self.configure_toplevel(id, next_rect);
                if let Some(snap) = self.snapshot(id) {
                    self.emit(HostEvent::WindowUpdated(snap));
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn touch_config(&self) -> dl_core::TouchGestureConfig {
        self.gesture_arbiter.config()
    }

    pub fn handle_command(&mut self, cmd: HostCommand) {
        match cmd {
            HostCommand::UpdateOutput {
                physical_size,
                size,
                scale_120,
                refresh_mhz,
                rotation,
                safe_area,
            } => {
                let next = OutputInfo {
                    id: self.output_info.id,
                    physical_size: if physical_size.is_empty() {
                        OutputInfo::from_logical(
                            self.output_info.id,
                            size,
                            scale_120,
                            refresh_mhz,
                            rotation,
                            safe_area,
                        )
                        .physical_size
                    } else {
                        physical_size
                    },
                    logical_size: size,
                    scale_120,
                    refresh_mhz,
                    rotation,
                    safe_area,
                };
                self.apply_output_reconfig(next);
            }
            HostCommand::PointerMotion { x, y, time_ms } => {
                self.pointer_pos = (x, y).into();
                if self.session_locked {
                    let lock_under = self
                        .lock_surface_for_output(&self.output.name())
                        .map(|s| (s.wl_surface().clone(), (0.0, 0.0).into()));
                    if let Some(ptr) = self.seat.get_pointer() {
                        let serial = SERIAL_COUNTER.next_serial();
                        ptr.motion(
                            self,
                            lock_under,
                            &MotionEvent {
                                location: self.pointer_pos,
                                serial,
                                time: time_ms,
                            },
                        );
                        ptr.frame(self);
                    }
                    return;
                }
                let all = self.wm.all_windows();
                let actions = self.shell.on_pointer_move(
                    DlPoint {
                        x: x as i32,
                        y: y as i32,
                    },
                    &all,
                );
                if !self.apply_shell_actions(actions) {
                    return;
                }
                let under = self.surface_under(self.pointer_pos);
                if let Some(ptr) = self.seat.get_pointer() {
                    let serial = SERIAL_COUNTER.next_serial();
                    ptr.motion(
                        self,
                        under,
                        &MotionEvent {
                            location: self.pointer_pos,
                            serial,
                            time: time_ms,
                        },
                    );
                    ptr.frame(self);
                }
            }
            HostCommand::PointerButton {
                button,
                pressed,
                time_ms,
            } => {
                let serial = SERIAL_COUNTER.next_serial();
                if self.session_locked {
                    if self.lock_surface_for_output(&self.output.name()).is_some() {
                        if let Some(ptr) = self.seat.get_pointer() {
                            ptr.button(
                                self,
                                &ButtonEvent {
                                    serial,
                                    time: time_ms,
                                    button,
                                    state: if pressed {
                                        ButtonState::Pressed
                                    } else {
                                        ButtonState::Released
                                    },
                                },
                            );
                            ptr.frame(self);
                        }
                    }
                    return;
                }
                if pressed {
                    let dl_pt = DlPoint {
                        x: self.pointer_pos.x as i32,
                        y: self.pointer_pos.y as i32,
                    };
                    if self.dispatch_shell_kit_tap(dl_pt) {
                        return;
                    }
                    let all = self.wm.all_windows();
                    let top_first: Vec<WindowId> =
                        self.wm.z_order().iter().rev().copied().collect();
                    let actions = self.shell.on_pointer_down(
                        dl_pt,
                        self.wm.workspaces(),
                        &all,
                        self.wm.active_workspace(),
                        &top_first,
                    );
                    if !self.apply_shell_actions(actions) {
                        return;
                    }
                    if let Some((surf, _)) = self.surface_under(self.pointer_pos) {
                        if let Some(&wid) = self.surface_to_window.get(&surf.id()) {
                            self.focus_window(wid);
                        }
                    }
                } else {
                    let actions = self.shell.on_pointer_up();
                    self.flush_pending_resizes(true);
                    if !self.apply_shell_actions(actions) {
                        return;
                    }
                }
                if let Some(ptr) = self.seat.get_pointer() {
                    ptr.button(
                        self,
                        &ButtonEvent {
                            serial,
                            time: time_ms,
                            button,
                            state: if pressed {
                                ButtonState::Pressed
                            } else {
                                ButtonState::Released
                            },
                        },
                    );
                    ptr.frame(self);
                }
            }
            HostCommand::PointerAxis {
                horizontal,
                vertical,
                discrete_h,
                discrete_v,
                time_ms,
            } => {
                if self.session_locked {
                    return;
                }
                let all = self.wm.all_windows();
                let top_first: Vec<WindowId> = self.wm.z_order().iter().rev().copied().collect();
                let scroll_delta = if vertical.abs() > 0.01 {
                    vertical
                } else {
                    (discrete_v * 36) as f64
                };
                let actions = self.shell.on_scroll(
                    DlPoint {
                        x: self.pointer_pos.x as i32,
                        y: self.pointer_pos.y as i32,
                    },
                    scroll_delta,
                    &all,
                    self.wm.active_workspace(),
                    &top_first,
                );
                if !self.apply_shell_actions(actions) {
                    return;
                }
                if let Some(ptr) = self.seat.get_pointer() {
                    let mut frame = AxisFrame::new(time_ms)
                        .value(smithay::backend::input::Axis::Horizontal, horizontal)
                        .value(smithay::backend::input::Axis::Vertical, vertical);
                    if discrete_h != 0 {
                        frame =
                            frame.v120(smithay::backend::input::Axis::Horizontal, discrete_h * 120);
                    }
                    if discrete_v != 0 {
                        frame =
                            frame.v120(smithay::backend::input::Axis::Vertical, discrete_v * 120);
                    }
                    ptr.axis(self, frame);
                    ptr.frame(self);
                }
            }
            HostCommand::PointerAxisStop {
                horizontal,
                vertical,
                time_ms,
            } => {
                if self.session_locked {
                    return;
                }
                if let Some(ptr) = self.seat.get_pointer() {
                    let mut frame = AxisFrame::new(time_ms);
                    if horizontal {
                        frame = frame.stop(smithay::backend::input::Axis::Horizontal);
                    }
                    if vertical {
                        frame = frame.stop(smithay::backend::input::Axis::Vertical);
                    }
                    ptr.axis(self, frame);
                    ptr.frame(self);
                }
            }
            HostCommand::TouchDown {
                slot,
                x,
                y,
                time_ms,
            } => {
                if self.session_locked {
                    return;
                }
                let loc: Point<f64, Logical> = (x, y).into();
                let dl_pt = DlPoint {
                    x: x as i32,
                    y: y as i32,
                };
                let _ = self.gesture_arbiter.touch_down(slot, dl_pt, time_ms);
                if self.grabbed_touch_slot.is_none() {
                    if self.dispatch_shell_kit_tap(dl_pt) {
                        if let Some(touch) = self.seat.get_touch() {
                            touch.cancel(self);
                        }
                        self.gesture_arbiter.claim(GestureOwner::ShellChrome);
                        self.grabbed_touch_slot = Some(slot);
                        return;
                    }
                    let all = self.wm.all_windows();
                    let top_first: Vec<WindowId> =
                        self.wm.z_order().iter().rev().copied().collect();
                    let actions = self.shell.on_pointer_down(
                        dl_pt,
                        self.wm.workspaces(),
                        &all,
                        self.wm.active_workspace(),
                        &top_first,
                    );
                    if !self.apply_shell_actions(actions) {
                        if let Some(touch) = self.seat.get_touch() {
                            touch.cancel(self);
                        }
                        self.gesture_arbiter.claim(GestureOwner::ShellChrome);
                        self.grabbed_touch_slot = Some(slot);
                        return;
                    }
                    self.gesture_arbiter.claim(GestureOwner::Application);
                } else if self.grabbed_touch_slot != Some(slot) {
                    return;
                }
                let focus = self.surface_under(loc);
                if let Some((ref surf, _)) = focus {
                    if let Some(&wid) = self.surface_to_window.get(&surf.id()) {
                        self.focus_window(wid);
                    }
                }
                if let Some(touch) = self.seat.get_touch() {
                    let serial = SERIAL_COUNTER.next_serial();
                    touch.down(
                        self,
                        focus,
                        &DownEvent {
                            slot: smithay::backend::input::TouchSlot::from(Some(slot as u32)),
                            location: loc,
                            serial,
                            time: time_ms,
                        },
                    );
                    touch.frame(self);
                }
            }
            HostCommand::TouchMotion {
                slot,
                x,
                y,
                time_ms,
            } => {
                if self.session_locked {
                    return;
                }
                let gesture = self.gesture_arbiter.touch_motion(
                    slot,
                    DlPoint {
                        x: x as i32,
                        y: y as i32,
                    },
                    time_ms,
                );
                match gesture {
                    Some(GestureKind::EdgeSwipe {
                        edge: ScreenEdge::Right,
                        delta,
                    }) => {
                        let trigger = self.gesture_arbiter.config().swipe_threshold_px.min(64.0);
                        if delta > trigger && self.grabbed_touch_slot.is_none() {
                            // Cancel active client touch sequence so the app never gets stuck down.
                            if let Some(touch) = self.seat.get_touch() {
                                touch.cancel(self);
                            }
                            self.grabbed_touch_slot = Some(slot);
                            self.shell.mode = dl_shell::ShellMode::QuickSettings;
                            return;
                        }
                    }
                    Some(GestureKind::ThreeFingerSwipe { dx, .. }) => {
                        if self.grabbed_touch_slot.is_none() {
                            let actions = self.shell.on_workspace_swipe(
                                dx,
                                self.wm.workspaces(),
                                self.wm.active_workspace(),
                            );
                            if !actions.is_empty() {
                                if let Some(touch) = self.seat.get_touch() {
                                    touch.cancel(self);
                                }
                                self.grabbed_touch_slot = Some(slot);
                                let _ = self.apply_shell_actions(actions);
                                return;
                            }
                        }
                    }
                    Some(GestureKind::FourFingerGesture { dy, .. })
                        if self.grabbed_touch_slot.is_none()
                            && self.shell.touch_config.four_finger_overview_gesture
                            && dy.abs() >= self.shell.touch_config.swipe_threshold_px =>
                    {
                        if let Some(touch) = self.seat.get_touch() {
                            touch.cancel(self);
                        }
                        self.grabbed_touch_slot = Some(slot);
                        self.shell.toggle_mode(dl_shell::ShellMode::Overview);
                        return;
                    }
                    _ => {}
                }
                if self.grabbed_touch_slot == Some(slot) {
                    let all = self.wm.all_windows();
                    let actions = self.shell.on_pointer_move(
                        DlPoint {
                            x: x as i32,
                            y: y as i32,
                        },
                        &all,
                    );
                    let _ = self.apply_shell_actions(actions);
                    return;
                }
                if self.grabbed_touch_slot.is_some() {
                    return;
                }
                let loc: Point<f64, Logical> = (x, y).into();
                let focus = self.surface_under(loc);
                if let Some(touch) = self.seat.get_touch() {
                    touch.motion(
                        self,
                        focus,
                        &TouchMotionEvent {
                            slot: smithay::backend::input::TouchSlot::from(Some(slot as u32)),
                            location: loc,
                            time: time_ms,
                        },
                    );
                    touch.frame(self);
                }
            }
            HostCommand::TouchUp { slot, time_ms } => {
                if self.session_locked {
                    return;
                }
                let g = self.gesture_arbiter.touch_up(slot, time_ms);
                if let Some(GestureKind::DoubleTap { pos }) = g {
                    let all = self.wm.all_windows();
                    let top_first: Vec<WindowId> =
                        self.wm.z_order().iter().rev().copied().collect();
                    let acts = self.shell.on_titlebar_double_tap(
                        pos,
                        &all,
                        self.wm.active_workspace(),
                        &top_first,
                    );
                    if !acts.is_empty() {
                        let _ = self.apply_shell_actions(acts);
                    }
                }
                if self.grabbed_touch_slot == Some(slot) {
                    self.grabbed_touch_slot = None;
                    let actions = self.shell.on_pointer_up();
                    let _ = self.apply_shell_actions(actions);
                    self.flush_pending_resizes(true);
                    return;
                }
                if let Some(touch) = self.seat.get_touch() {
                    let serial = SERIAL_COUNTER.next_serial();
                    touch.up(
                        self,
                        &UpEvent {
                            slot: smithay::backend::input::TouchSlot::from(Some(slot as u32)),
                            serial,
                            time: time_ms,
                        },
                    );
                    touch.frame(self);
                }
            }
            HostCommand::TouchCancel => {
                let _ = self.gesture_arbiter.cancel_all();
                self.grabbed_touch_slot = None;
                self.shell.cancel_interaction();
                self.flush_pending_resizes(true);
                if let Some(touch) = self.seat.get_touch() {
                    touch.cancel(self);
                }
            }
            HostCommand::Key {
                evdev_keycode,
                pressed,
                time_ms,
            } => {
                if self.session_locked {
                    if let Some(lock_surf) = self
                        .lock_surface_for_output(&self.output.name())
                        .map(|s| s.wl_surface().clone())
                    {
                        if let Some(kbd) = self.seat.get_keyboard() {
                            let s = SERIAL_COUNTER.next_serial();
                            kbd.set_focus(self, Some(lock_surf), s);
                            let key_state = if pressed {
                                smithay::backend::input::KeyState::Pressed
                            } else {
                                smithay::backend::input::KeyState::Released
                            };
                            kbd.input::<(), _>(
                                self,
                                (evdev_keycode + 8).into(),
                                key_state,
                                s,
                                time_ms,
                                |_, _, _| FilterResult::Forward,
                            );
                        }
                    }
                    return;
                }
                match evdev_keycode {
                    56 | 100 => self.mod_alt = pressed,
                    125 | 126 => {
                        if pressed {
                            self.mod_meta = true;
                            self.meta_chord_used = false;
                        } else {
                            let toggle = self.mod_meta && !self.meta_chord_used;
                            self.mod_meta = false;
                            self.meta_chord_used = false;
                            if toggle {
                                self.shell.toggle_mode(dl_shell::ShellMode::Launcher);
                                return;
                            }
                        }
                    }
                    _ => {
                        if pressed && self.mod_meta {
                            self.meta_chord_used = true;
                        }
                    }
                }
                if pressed && evdev_keycode == 1 && self.shell.mode != dl_shell::ShellMode::Desktop
                {
                    // Escape dismisses any active shell overlay before forwarding to clients.
                    self.shell.mode = dl_shell::ShellMode::Desktop;
                    return;
                }
                if pressed && evdev_keycode == 15 && self.mod_alt {
                    self.shell.toggle_mode(dl_shell::ShellMode::Overview);
                    return;
                }
                self.ensure_keyboard_focus();
                if let Some(kbd) = self.seat.get_keyboard() {
                    let serial = SERIAL_COUNTER.next_serial();
                    // XKB keycodes are evdev + 8.
                    let key_state = if pressed {
                        smithay::backend::input::KeyState::Pressed
                    } else {
                        smithay::backend::input::KeyState::Released
                    };
                    kbd.input::<(), _>(
                        self,
                        (evdev_keycode + 8).into(),
                        key_state,
                        serial,
                        time_ms,
                        |_, _, _| FilterResult::Forward,
                    );
                }
            }
            HostCommand::TextCommit { text } => {
                if self.session_locked
                    && self.lock_surface_for_output(&self.output.name()).is_none()
                {
                    return;
                }
                // Bridge Android IME committed text straight through the active wl_keyboard
                // seat so dl-terminal, dl-settings search, and GTK/Qt Wayland apps all work.
                if !self.session_locked {
                    self.ensure_keyboard_focus();
                }
                if let Some(kbd) = self.seat.get_keyboard() {
                    let mut t = 0u32;
                    for ch in text.chars() {
                        let Some((evdev, shift)) = char_to_evdev(ch) else {
                            continue;
                        };
                        if shift {
                            let s = SERIAL_COUNTER.next_serial();
                            kbd.input::<(), _>(
                                self,
                                (42u32 + 8).into(),
                                smithay::backend::input::KeyState::Pressed,
                                s,
                                t,
                                |_, _, _| FilterResult::Forward,
                            );
                        }
                        let s_dn = SERIAL_COUNTER.next_serial();
                        kbd.input::<(), _>(
                            self,
                            (evdev + 8).into(),
                            smithay::backend::input::KeyState::Pressed,
                            s_dn,
                            t,
                            |_, _, _| FilterResult::Forward,
                        );
                        let s_up = SERIAL_COUNTER.next_serial();
                        kbd.input::<(), _>(
                            self,
                            (evdev + 8).into(),
                            smithay::backend::input::KeyState::Released,
                            s_up,
                            t.wrapping_add(1),
                            |_, _, _| FilterResult::Forward,
                        );
                        if shift {
                            let s = SERIAL_COUNTER.next_serial();
                            kbd.input::<(), _>(
                                self,
                                (42u32 + 8).into(),
                                smithay::backend::input::KeyState::Released,
                                s,
                                t.wrapping_add(1),
                                |_, _, _| FilterResult::Forward,
                            );
                        }
                        t = t.wrapping_add(2);
                    }
                }
            }
            HostCommand::SetClipboard { text } => {
                self.emit(HostEvent::ClipboardUpdated(text));
            }
            HostCommand::SetThemeMode(mode) => {
                self.shell.theme_mode = mode;
            }
            HostCommand::SetAccentColor(accent) => {
                self.shell.accent_color = accent;
            }
            HostCommand::SetUiStyle(style) => {
                self.shell.set_ui_style(style);
            }
            HostCommand::SetBlurEnabled(v) => {
                self.shell.blur_enabled = v;
            }
            HostCommand::SetGlassOpacity(pct) => {
                self.shell.glass_opacity_pct = pct.min(100);
            }
            HostCommand::SetGlassBlur(pct) => {
                self.shell.glass_blur_pct = pct.min(100);
            }
            HostCommand::SetDockPosition(pos) => {
                self.shell.dock_position = pos;
            }
            HostCommand::SetWallpaperVariant(variant) => {
                let v = variant.min(3);
                if self.shell.wallpaper_id != v {
                    self.shell.wallpaper_id = v;
                    self.wallpaper_revision = self.wallpaper_revision.wrapping_add(1);
                }
            }
            HostCommand::SetReducedMotion(v) => {
                self.shell.reduced_motion = v;
            }
            HostCommand::SetHighContrast(v) => {
                self.shell.high_contrast = v;
            }
            HostCommand::SetApps(apps) => {
                self.shell.set_apps(apps);
            }
            HostCommand::SetClock(clock) => {
                self.shell.clock_label = clock;
            }
            HostCommand::SetDate(date) => {
                self.shell.date_label = date;
            }
            HostCommand::SetNotchRect(notch) => {
                if self.shell.top_notch != notch {
                    self.shell.top_notch = notch;
                    self.top_bar_height = self.shell.top_bar_height();
                }
            }
            HostCommand::SetTargetShortEdge(edge) => {
                self.target_short_edge = edge;
            }
            HostCommand::SetDisplayProfile {
                preset,
                scale_override,
            } => {
                self.display_preset = DisplayPreset::from_id(preset);
                self.scale_override = DisplayScaleOverride::from_id(scale_override);
                self.target_short_edge = self.display_preset.target_short_edge();
                let phys = self.output_info.effective_physical_size();
                let safe_phys = dl_core::Insets::new(
                    (self.output_info.safe_area.top as f32 * self.output_info.scale_f32()).round()
                        as u32,
                    (self.output_info.safe_area.right as f32 * self.output_info.scale_f32()).round()
                        as u32,
                    (self.output_info.safe_area.bottom as f32 * self.output_info.scale_f32())
                        .round() as u32,
                    (self.output_info.safe_area.left as f32 * self.output_info.scale_f32()).round()
                        as u32,
                );
                let next = self.display_preset.output_info(
                    self.output_info.id,
                    phys.width,
                    phys.height,
                    self.scale_override,
                    self.output_info.refresh_mhz,
                    self.output_info.rotation,
                    safe_phys,
                );
                self.apply_output_reconfig(next);
            }
            HostCommand::SetWallpaper {
                dark,
                width,
                height,
                rgba,
            } => {
                let expected = (width as usize)
                    .checked_mul(height as usize)
                    .and_then(|p| p.checked_mul(4));
                if width > 0 && height > 0 && expected == Some(rgba.len()) {
                    if dark {
                        self.wallpaper_dark = Some((width, height, rgba));
                    } else {
                        self.wallpaper_light = Some((width, height, rgba));
                    }
                    self.wallpaper_revision = self.wallpaper_revision.wrapping_add(1);
                }
            }
            HostCommand::ApplyAppearanceExt(ext) => {
                self.shell.window_animations = ext.window_animations;
                self.shell.dock_animations = ext.dock_animations;
                self.shell.blur_behind_panels = ext.blur_behind_panels;
                self.shell.dock_magnification = ext.dock_magnification;
                self.shell.dock_running_indicators = ext.dock_running_indicators;
                self.shell.dock_size_px = ext.dock_size_px.clamp(36, 72);
                self.shell.focus_follows_pointer = ext.focus_follows_pointer;
                self.shell.titlebar_buttons_right = ext.titlebar_buttons_side == 1;
                self.shell.workspace_count = ext.workspace_count.clamp(1, 8);
                self.shell.font_family = ext.font_family.min(2);
                self.shell.text_size_px = ext.text_size_px.clamp(11, 18);
                self.shell.ui_density = ext.ui_density.min(2);
                self.shell.quick_settings.do_not_disturb = ext.dnd_enabled;
                if ext.custom_wallpaper_path != self.shell.custom_wallpaper_path {
                    if ext.custom_wallpaper_path.is_empty() {
                        self.shell.custom_wallpaper_path.clear();
                        self.wallpaper_dark = None;
                        self.wallpaper_light = None;
                        self.wallpaper_revision = self.wallpaper_revision.wrapping_add(1);
                    } else {
                        let p = std::path::Path::new(&ext.custom_wallpaper_path);
                        if let Ok((w, h, rgba)) = dl_ui::image::decode_image_file_rgba(
                            p,
                            dl_ui::image::ImageLimits::default(),
                        ) {
                            self.wallpaper_dark = Some((w, h, rgba.clone()));
                            self.wallpaper_light = Some((w, h, rgba));
                            self.shell.custom_wallpaper_path = ext.custom_wallpaper_path;
                            self.wallpaper_revision = self.wallpaper_revision.wrapping_add(1);
                        }
                        // On missing/corrupt/unsupported file, keep the previous wallpaper intact.
                    }
                }
            }
            HostCommand::FocusWindow(id) => self.focus_window(id),
            HostCommand::PerformShellA11yAction {
                node_id,
                action,
                text,
            } => {
                let _ = self.perform_shell_a11y_action(node_id, action, text);
            }
            HostCommand::MoveResizeWindow { id, rect } => {
                let work = self.layout_inputs().work_area();
                let min = self
                    .wm
                    .window(id)
                    .map(|w| w.min_size)
                    .unwrap_or(dl_core::Size::new(200, 140));
                let clamped = LayoutEngine::clamp_into(rect, work, min);
                let size_changed = self.wm.window(id).is_some_and(|w| {
                    w.geometry.width != clamped.width || w.geometry.height != clamped.height
                });
                if self.wm.move_resize(id, clamped).is_ok() {
                    if let Some(window) = self.window_map.get(&id).cloned() {
                        // Keep the frame element positioned immediately on both moves and edge resizes.
                        let content = self.client_content_rect(id, clamped);
                        self.space
                            .map_element(window, (content.x, content.y), false);
                    }
                    if size_changed {
                        // Coalesce resize configures to ~60Hz so guest SHM apps track smoothly without backlog.
                        let now = Instant::now();
                        let send_now = self
                            .last_resize_configure
                            .get(&id)
                            .is_none_or(|t| now.duration_since(*t) >= Duration::from_millis(16));
                        if send_now {
                            self.pending_resize_configures.remove(&id);
                            self.configure_toplevel(id, clamped);
                            self.last_resize_configure.insert(id, now);
                        } else {
                            self.pending_resize_configures.insert(id, clamped);
                        }
                    }
                    if let Some(snap) = self.snapshot(id) {
                        self.emit(HostEvent::WindowUpdated(snap));
                    }
                }
            }
            HostCommand::MinimizeWindow(id) => {
                self.pending_resize_configures.remove(&id);
                self.last_resize_configure.remove(&id);
                if self.wm.minimize_window(id).is_ok() {
                    if let Some(w) = self.window_map.get(&id) {
                        self.space.unmap_elem(w);
                    }
                    if let Some(next_focus) = self.wm.focused_window() {
                        self.focus_window(next_focus);
                    }
                }
            }
            HostCommand::MaximizeWindow(id) => {
                self.pending_resize_configures.remove(&id);
                let work = self.layout_inputs().work_area();
                if self.wm.maximize_window(id, work).is_ok() {
                    self.configure_toplevel(id, work);
                    self.focus_window(id);
                }
            }
            HostCommand::RestoreWindow(id) => {
                self.pending_resize_configures.remove(&id);
                if self.wm.restore_window(id).is_ok() {
                    if let Some(rect) = self.wm.window(id).map(|w| w.geometry) {
                        self.configure_toplevel(id, rect);
                        self.focus_window(id);
                    }
                }
            }
            HostCommand::CloseWindow(id) => {
                self.pending_resize_configures.remove(&id);
                self.last_resize_configure.remove(&id);
                if let Some(window) = self.window_map.get(&id) {
                    if let Some(tl) = window.toplevel() {
                        tl.send_close();
                    }
                }
            }
            HostCommand::ApplyTouchConfig(cfg) => {
                let valid = cfg.validated();
                self.gesture_arbiter.set_config(valid);
                self.shell.touch_config = valid;
            }
            HostCommand::Vsync { timestamp_ms } => {
                let _ = self.gesture_arbiter.tick(timestamp_ms);
                self.flush_pending_resizes(false);
                let time = Duration::from_millis(timestamp_ms as u64);
                let out = self.output.clone();
                for window in self.space.elements() {
                    window.send_frame(&out, time, Some(Duration::ZERO), |_, _| Some(out.clone()));
                }
            }
            HostCommand::VsyncNanos { timestamp_ns } => {
                let timestamp_ms = (timestamp_ns.max(0) / 1_000_000) as u32;
                self.handle_command(HostCommand::Vsync { timestamp_ms });
            }
            HostCommand::AttachNativeWindow { .. } | HostCommand::DetachNativeWindow { .. } => {
                // Handled directly by the compositor loop thread owning the thread-local EGL context.
            }
            HostCommand::Shutdown => {
                self.should_stop = true;
            }
        }
    }

    /// Registers or updates an output in the multi-display topology without
    /// altering other connected outputs' independent scale factors.
    pub fn register_output(&mut self, info: OutputInfo, origin: DlPoint, primary: bool) {
        self.output_topology.upsert(info, origin, primary);
        if primary {
            self.apply_output_reconfig(info);
        }
    }

    /// Removes a disconnected output from the topology safely.
    pub fn remove_output(&mut self, output_id: u32) -> Option<dl_core::OutputPlacement> {
        let removed = self.output_topology.remove(output_id)?;
        if removed.primary {
            if let Some(next_primary) = self.output_topology.primary().map(|o| o.info) {
                self.apply_output_reconfig(next_primary);
            }
        }
        Some(removed)
    }

    /// Resolves the authoritative `scale_120` of the output currently owning `surface`.
    pub fn output_scale_120_for_surface(&self, surface: &WlSurface) -> u32 {
        if let Some(&wid) = self.surface_to_window.get(&surface.id()) {
            if let Some(rec) = self.wm.window(wid) {
                return self.output_topology.scale_120_for_rect(rec.geometry);
            }
        }
        self.output_info.scale_120
    }

    pub fn sync_output_scale(&self, surface: &WlSurface) {
        let sc = self.output_scale_120_for_surface(surface) as f64 / 120.0;
        with_states(surface, |states| {
            with_fractional_scale(states, |fs| {
                fs.set_preferred_scale(sc);
            });
        });
    }
}

impl CompositorHandler for DlCompositorState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(
        &self,
        client: &'a smithay::reexports::wayland_server::Client,
    ) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        smithay::backend::renderer::utils::on_commit_buffer_handler::<Self>(surface);
        self.popups.commit(surface);
        self.sync_output_scale(surface);
        self.surface_revision = self.surface_revision.wrapping_add(1);
        self.surface_revisions
            .insert(surface.id(), self.surface_revision);
        if let Some(&wid) = self.surface_to_window.get(&surface.id()) {
            self.sync_toplevel_metadata(wid, surface);
            if let Some(window) = self.window_map.get(&wid).cloned() {
                window.on_commit();
                self.space.refresh();
                self.frames_committed += 1;
                self.emit(HostEvent::FrameCommitted {
                    count: self.frames_committed,
                });
            }
        }
    }
}

impl BufferHandler for DlCompositorState {
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        self.destroyed_buffers.push(buffer.id());
    }
}

impl DmabufHandler for DlCompositorState {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        _dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        if self.capabilities.graphics.dmabuf_import {
            let _ = notifier.successful::<Self>();
        } else {
            notifier.failed();
        }
    }
}

impl ShmHandler for DlCompositorState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl XdgShellHandler for DlCompositorState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let wl_surface = surface.wl_surface().clone();
        let rect = LayoutEngine::initial_floating_rect(
            &self.layout_inputs(),
            dl_core::Size::new(200, 140),
            self.cascade_index,
        );
        self.cascade_index = self.cascade_index.wrapping_add(1);

        let id = self.wm.create_window(WindowRole::Toplevel, "", "", rect);
        let _ = self.wm.map_window(id);
        let window = Window::new_wayland_window(surface.clone());
        self.space
            .map_element(window.clone(), (rect.x, rect.y), true);
        self.window_map.insert(id, window);
        self.surface_to_window.insert(wl_surface.id(), id);
        self.sync_toplevel_metadata(id, &wl_surface);

        self.configure_toplevel(id, rect);
        self.focus_window(id);

        if let Some(snap) = self.snapshot(id) {
            self.emit(HostEvent::WindowMapped(snap));
        }
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        let _ = self.popups.track_popup(PopupKind::Xdg(surface.clone()));
        let _ = surface.send_configure();
    }

    fn grab(&mut self, _surface: PopupSurface, _seat: WlSeat, _serial: Serial) {}

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(&id) = self.surface_to_window.get(&surface.wl_surface().id()) {
            self.handle_command(HostCommand::MaximizeWindow(id));
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(&id) = self.surface_to_window.get(&surface.wl_surface().id()) {
            self.handle_command(HostCommand::RestoreWindow(id));
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _output: Option<WlOutput>) {
        if let Some(&id) = self.surface_to_window.get(&surface.wl_surface().id()) {
            let full = Rect::new(
                0,
                0,
                self.output_info.logical_size.width,
                self.output_info.logical_size.height,
            );
            if self.wm.set_fullscreen(id, full).is_ok() {
                self.configure_toplevel(id, full);
                self.focus_window(id);
            }
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(&id) = self.surface_to_window.get(&surface.wl_surface().id()) {
            self.handle_command(HostCommand::RestoreWindow(id));
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(&id) = self.surface_to_window.get(&surface.wl_surface().id()) {
            self.handle_command(HostCommand::MinimizeWindow(id));
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let oid = surface.wl_surface().id();
        if let Some(id) = self.surface_to_window.remove(&oid) {
            self.sized_windows.remove(&id);
            self.pending_resize_configures.remove(&id);
            self.last_resize_configure.remove(&id);
            self.pending_configure_serials.remove(&id);
            if let Some(window) = self.window_map.remove(&id) {
                self.space.unmap_elem(&window);
            }
            self.wm.close_window(id);
            self.emit(HostEvent::WindowClosed(id));
            if let Some(next_focus) = self.wm.focused_window() {
                self.focus_window(next_focus);
            }
        }
    }
    // Note: Smithay 0.7 tracks `xdg_surface.ack_configure` internally (exposed via
    // `with_committed_state` rather than an `XdgShellHandler::ack_configure` trait method);
    // wire `self.acknowledge_configure(&surface, serial)` from commit handling when verifying with cargo.
}

impl WlrLayerShellHandler for DlCompositorState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let out = output
            .as_ref()
            .and_then(Output::from_resource)
            .unwrap_or_else(|| self.output.clone());
        let mut map = layer_map_for_output(&out);
        let _ = map.map_layer(&DesktopLayerSurface::new(surface.clone(), namespace));
        let size = self.output_info.logical_size;
        surface.with_pending_state(|s| {
            s.size = Some((size.width as i32, size.height as i32).into());
        });
        surface.send_configure();
    }

    fn ack_configure(&mut self, _surface: WlSurface, _configure: LayerSurfaceConfigure) {}

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let mut map = layer_map_for_output(&self.output);
        let found = map
            .layers()
            .find(|l| l.wl_surface() == surface.wl_surface())
            .cloned();
        if let Some(layer) = found {
            map.unmap_layer(&layer);
        }
    }
}

impl XdgDecorationHandler for DlCompositorState {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|s| {
            s.decoration_mode = Some(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        });
    }

    fn request_mode(
        &mut self,
        toplevel: ToplevelSurface,
        _mode: zxdg_toplevel_decoration_v1::Mode,
    ) {
        // DLDesktop compositor is the single authoritative owner of window decorations
        // (left/right controls configured via AppearanceExtState.titlebar_buttons_side).
        toplevel.with_pending_state(|s| {
            s.decoration_mode = Some(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        });
        toplevel.send_configure();
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|s| {
            s.decoration_mode = Some(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        });
        toplevel.send_configure();
    }
}

impl SeatHandler for DlCompositorState {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }
}

impl OutputHandler for DlCompositorState {}

impl SelectionHandler for DlCompositorState {
    type SelectionUserData = ();

    fn new_selection(
        &mut self,
        _ty: SelectionTarget,
        _source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
    }

    fn send_selection(
        &mut self,
        _ty: SelectionTarget,
        _mime_type: String,
        _fd: OwnedFd,
        _seat: Seat<Self>,
        _user_data: &Self::SelectionUserData,
    ) {
    }
}

impl DataDeviceHandler for DlCompositorState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for DlCompositorState {}
impl ServerDndGrabHandler for DlCompositorState {}

impl FractionalScaleHandler for DlCompositorState {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        self.sync_output_scale(&surface);
    }
}

impl XdgActivationHandler for DlCompositorState {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, _data: XdgActivationTokenData) -> bool {
        true
    }

    fn request_activation(
        &mut self,
        _token: XdgActivationToken,
        _token_data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        if let Some(&id) = self.surface_to_window.get(&surface.id()) {
            self.focus_window(id);
        }
    }
}

impl SessionLockHandler for DlCompositorState {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        self.begin_session_lock();
        confirmation.lock();
    }

    fn unlock(&mut self) {
        self.finish_session_unlock();
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let out_name = Output::from_resource(&output)
            .map(|o| o.name())
            .unwrap_or_else(|| self.output.name());
        let logical = self.output_info.logical_size;
        surface.with_pending_state(|st| {
            st.size = Some((logical.width, logical.height).into());
        });
        surface.send_configure();
        if let Some(kbd) = self.seat.get_keyboard() {
            let serial = SERIAL_COUNTER.next_serial();
            kbd.set_focus(self, Some(surface.wl_surface().clone()), serial);
        }
        self.lock_surfaces.insert(out_name, surface);
    }
}

delegate_compositor!(DlCompositorState);
delegate_shm!(DlCompositorState);
delegate_dmabuf!(DlCompositorState);
delegate_xdg_shell!(DlCompositorState);
delegate_layer_shell!(DlCompositorState);
delegate_xdg_decoration!(DlCompositorState);
delegate_seat!(DlCompositorState);
delegate_output!(DlCompositorState);
delegate_data_device!(DlCompositorState);
delegate_viewporter!(DlCompositorState);
delegate_fractional_scale!(DlCompositorState);
delegate_xdg_activation!(DlCompositorState);
delegate_text_input_manager!(DlCompositorState);
delegate_session_lock!(DlCompositorState);

fn char_to_evdev(ch: char) -> Option<(u32, bool)> {
    let pair = match ch {
        '\n' | '\r' => (28, false),
        '\t' => (15, false),
        '\x08' | '\x7f' => (14, false),
        ' ' => (57, false),
        '1' => (2, false),
        '!' => (2, true),
        '2' => (3, false),
        '@' => (3, true),
        '3' => (4, false),
        '#' => (4, true),
        '4' => (5, false),
        '$' => (5, true),
        '5' => (6, false),
        '%' => (6, true),
        '6' => (7, false),
        '^' => (7, true),
        '7' => (8, false),
        '&' => (8, true),
        '8' => (9, false),
        '*' => (9, true),
        '9' => (10, false),
        '(' => (10, true),
        '0' => (11, false),
        ')' => (11, true),
        '-' => (12, false),
        '_' => (12, true),
        '=' => (13, false),
        '+' => (13, true),
        '[' => (26, false),
        '{' => (26, true),
        ']' => (27, false),
        '}' => (27, true),
        ';' => (39, false),
        ':' => (39, true),
        '\'' => (40, false),
        '"' => (40, true),
        '`' => (41, false),
        '~' => (41, true),
        '\\' => (43, false),
        '|' => (43, true),
        ',' => (51, false),
        '<' => (51, true),
        '.' => (52, false),
        '>' => (52, true),
        '/' => (53, false),
        '?' => (53, true),
        'q' => (16, false),
        'Q' => (16, true),
        'w' => (17, false),
        'W' => (17, true),
        'e' => (18, false),
        'E' => (18, true),
        'r' => (19, false),
        'R' => (19, true),
        't' => (20, false),
        'T' => (20, true),
        'y' => (21, false),
        'Y' => (21, true),
        'u' => (22, false),
        'U' => (22, true),
        'i' => (23, false),
        'I' => (23, true),
        'o' => (24, false),
        'O' => (24, true),
        'p' => (25, false),
        'P' => (25, true),
        'a' => (30, false),
        'A' => (30, true),
        's' => (31, false),
        'S' => (31, true),
        'd' => (32, false),
        'D' => (32, true),
        'f' => (33, false),
        'F' => (33, true),
        'g' => (34, false),
        'G' => (34, true),
        'h' => (35, false),
        'H' => (35, true),
        'j' => (36, false),
        'J' => (36, true),
        'k' => (37, false),
        'K' => (37, true),
        'l' => (38, false),
        'L' => (38, true),
        'z' => (44, false),
        'Z' => (44, true),
        'x' => (45, false),
        'X' => (45, true),
        'c' => (46, false),
        'C' => (46, true),
        'v' => (47, false),
        'V' => (47, true),
        'b' => (48, false),
        'B' => (48, true),
        'n' => (49, false),
        'N' => (49, true),
        'm' => (50, false),
        'M' => (50, true),
        _ => return None,
    };
    Some(pair)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::{
        DisplayCapabilities, GraphicsCapabilities, InputCapabilities, Insets,
        IntegrationCapabilities, Rotation, Size, SystemCapabilities,
    };
    use smithay::reexports::wayland_server::Display;

    fn test_caps() -> PlatformCapabilities {
        PlatformCapabilities {
            graphics: GraphicsCapabilities::default(),
            display: DisplayCapabilities {
                rotation: true,
                multiple_outputs: true,
                refresh_rate_control: true,
                safe_area_insets: true,
            },
            input: InputCapabilities {
                touch: true,
                pointer: true,
                keyboard: true,
                stylus: false,
            },
            system: SystemCapabilities::default(),
            integration: IntegrationCapabilities {
                clipboard: true,
                ime: true,
                file_portal: false,
            },
        }
    }

    #[test]
    fn maps_ime_text_chars_to_evdev_and_shift() {
        assert_eq!(char_to_evdev('a'), Some((30, false)));
        assert_eq!(char_to_evdev('A'), Some((30, true)));
        assert_eq!(char_to_evdev(' '), Some((57, false)));
        assert_eq!(char_to_evdev('\n'), Some((28, false)));
        assert_eq!(char_to_evdev('|'), Some((43, true)));
        assert_eq!(char_to_evdev('/'), Some((53, false)));
        assert_eq!(char_to_evdev('?'), Some((53, true)));
    }

    #[test]
    fn smithay_mode_is_physical_and_same_aspect_switch_preserves_windows() {
        static TEST_XKB_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        let xkb_root = TEST_XKB_DIR.get_or_init(|| {
            let dir =
                std::env::temp_dir().join(format!("dl-comp-xkb-shared-{}", std::process::id()));
            // Returns `None` on standard Linux installs where system `/usr/share/X11/xkb` exists.
            crate::keymap::ensure_xkb_config_root(&dir)
                .expect("ensure xkb")
                .unwrap_or_default()
        });
        if !xkb_root.as_os_str().is_empty() {
            std::env::set_var("XKB_CONFIG_ROOT", xkb_root);
        }
        let display: Display<DlCompositorState> = Display::new().unwrap();
        let qhd = DisplayPreset::Standard720.output_info(
            1,
            3168,
            1440,
            DisplayScaleOverride::Auto,
            144_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut st = DlCompositorState::new(&display.handle(), qhd, test_caps(), None).unwrap();

        // Physical Smithay Mode must be 3168x1440 (NOT logical 1584x720).
        let mode0 = st.output.current_mode().unwrap();
        assert_eq!((mode0.size.w, mode0.size.h), (3168, 1440));
        assert_eq!(st.output_info.logical_size, Size::new(1584, 720));
        assert_eq!(st.output_info.scale_120, 240);

        let w1 = st.wm.create_window(
            WindowRole::Toplevel,
            "org.dl.terminal",
            "Terminal",
            Rect::new(40, 60, 800, 500),
        );
        st.wm.map_window(w1).unwrap();
        st.wm.focus_window(w1).unwrap();

        // Same aspect ratio (2.2:1) transition: 3168x1440 -> 2376x1080 MUST update mode + scale_120 (240 -> 180)
        // while keeping 1584x720 logical geometry and preserving the open window & focus.
        let fhd = DisplayPreset::Standard720.output_info(
            1,
            2376,
            1080,
            DisplayScaleOverride::Auto,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        st.handle_command(HostCommand::UpdateOutput {
            physical_size: fhd.physical_size,
            size: fhd.logical_size,
            scale_120: fhd.scale_120,
            refresh_mhz: fhd.refresh_mhz,
            rotation: fhd.rotation,
            safe_area: fhd.safe_area,
        });
        let mode1 = st.output.current_mode().unwrap();
        assert_eq!((mode1.size.w, mode1.size.h), (2376, 1080));
        assert_eq!(st.output_info.logical_size, Size::new(1584, 720));
        assert_eq!(st.output_info.scale_120, 180);
        assert_eq!(st.wm.focused_window(), Some(w1));
        assert_eq!(
            st.wm.window(w1).unwrap().geometry,
            Rect::new(40, 60, 800, 500)
        );

        // Live display profile override updates compositor immediately without restart.
        st.handle_command(HostCommand::SetDisplayProfile {
            preset: DisplayPreset::Fhd1080.id(),
            scale_override: DisplayScaleOverride::Scale100.id(),
        });
        assert_eq!(st.output_info.scale_120, 120);
        assert_eq!(st.output_info.logical_size, Size::new(2376, 1080));
        assert_eq!(st.wm.focused_window(), Some(w1));
    }

    #[test]
    fn session_lock_isolates_input_keeps_windows_and_restores_on_unlock() {
        let mut display = smithay::reexports::wayland_server::Display::<DlCompositorState>::new()
            .expect("create wayland display");
        let info = DisplayPreset::Standard720.output_info(
            1,
            1920,
            1080,
            DisplayScaleOverride::Auto,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut st = DlCompositorState::new(
            &display.handle(),
            info,
            PlatformCapabilities::default(),
            None,
        )
        .expect("init compositor state");
        let w1 = st.wm.create_window(
            WindowRole::Toplevel,
            "org.dl.edit",
            "Editor",
            Rect::new(40, 40, 700, 500),
        );
        st.wm.map_window(w1).unwrap();
        st.wm.focus_window(w1).unwrap();
        let w2 = st.wm.create_window(
            WindowRole::Toplevel,
            "org.dl.files",
            "Files",
            Rect::new(100, 100, 600, 400),
        );
        st.wm.map_window(w2).unwrap();
        st.wm.focus_window(w1).unwrap();

        st.begin_session_lock();
        assert!(st.is_session_locked());
        // Fail-closed: recovery without re-auth keeps lock active when lock surface dies.
        st.recover_session_lock_after_crash();
        assert!(st.is_session_locked());

        // Clients cannot steal focus while locked, and windows are NOT terminated.
        st.focus_window(w2);
        assert_eq!(st.wm.focused_window(), Some(w1));
        assert!(st.wm.window(w1).is_some() && st.wm.window(w2).is_some());

        // Input events drop safely when no lock surface is attached.
        st.handle_command(HostCommand::Key {
            evdev_keycode: 125,
            pressed: true,
            time_ms: 10,
        });
        st.handle_command(HostCommand::Key {
            evdev_keycode: 125,
            pressed: false,
            time_ms: 20,
        });
        assert_eq!(st.shell.mode, dl_shell::ShellMode::Desktop);
        st.handle_command(HostCommand::TouchDown {
            slot: 0,
            x: 100.0,
            y: 100.0,
            time_ms: 30,
        });
        assert!(st.grabbed_touch_slot.is_none());

        // Authenticated unlock restores existing session and prior focused window.
        st.finish_session_unlock();
        assert!(!st.is_session_locked());
        assert_eq!(st.wm.focused_window(), Some(w1));
        assert!(st.wm.window(w1).is_some() && st.wm.window(w2).is_some());
        let _ = display.flush_clients();
    }
}
