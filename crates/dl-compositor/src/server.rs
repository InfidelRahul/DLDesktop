// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single-threaded `calloop` Wayland server with `SO_PEERCRED` verification,
//! pluggable `PresenterBackend`, and optional auxiliary loop hooks.

use std::cell::RefCell;
use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use dl_core::{OutputInfo, PlatformCapabilities};
use smithay::reexports::calloop::channel::{self, Channel, Event as ChannelEvent, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_server::Display;
use std::time::{Duration, SystemTime};

use crate::events::{HostCommand, HostEvent};
use crate::keymap::ensure_xkb_config_root;
use crate::presenter::{AuxLoopSetup, PresenterBackend, PresenterFactory};
use crate::state::{ClientState, DlCompositorState, EventCallback};

const SOL_SOCKET: i32 = 1;
const SO_PEERCRED: i32 = 17;

#[repr(C)]
struct UCred {
    pid: i32,
    uid: u32,
    gid: u32,
}

extern "C" {
    fn getsockopt(fd: i32, level: i32, optname: i32, optval: *mut u8, optlen: *mut u32) -> i32;
    fn geteuid() -> u32;
}

/// Verifies that a connected Unix-domain peer runs under the same effective UID.
pub fn verify_peer_same_uid(stream: &UnixStream) -> bool {
    let mut cred = UCred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<UCred>() as u32;
    let rc = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_SOCKET,
            SO_PEERCRED,
            &mut cred as *mut UCred as *mut u8,
            &mut len,
        )
    };
    rc == 0 && len as usize == std::mem::size_of::<UCred>() && cred.uid == unsafe { geteuid() }
}

/// Cloneable handle used by Linux or external host adapters to push input,
/// output changes, VSync ticks, and window commands into the compositor loop.
#[derive(Clone)]
pub struct CompositorHandle {
    tx: Sender<HostCommand>,
    pub socket_path: PathBuf,
}

impl CompositorHandle {
    pub fn send(&self, cmd: HostCommand) -> Result<(), String> {
        self.tx
            .send(cmd)
            .map_err(|e| format!("compositor channel closed: {e}"))
    }

    /// Attaches an opaque native window pointer (`EGLNativeWindowType`, etc.).
    ///
    /// # Safety
    ///
    /// `native_window` must stay valid until `detach_native_window()` returns.
    pub unsafe fn attach_native_window(
        &self,
        native_window: *mut core::ffi::c_void,
    ) -> Result<(), String> {
        self.send(HostCommand::AttachNativeWindow {
            native_window_ptr: native_window as usize,
        })
    }

    /// Synchronously detaches the active native window so the host may safely release it.
    pub fn detach_native_window(&self) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if self
            .tx
            .send(HostCommand::DetachNativeWindow { ack: tx })
            .is_ok()
        {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
        }
    }

    pub fn notify_vsync(&self, timestamp_ms: u32) {
        let _ = self.tx.send(HostCommand::Vsync { timestamp_ms });
    }

    pub fn notify_vsync_ns(&self, timestamp_ns: i64) {
        let _ = self.tx.send(HostCommand::VsyncNanos { timestamp_ns });
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(HostCommand::Shutdown);
    }
}

pub struct DlCompositorServer {
    run_dir: PathBuf,
    socket_path: PathBuf,
    listener: UnixListener,
    display: Display<DlCompositorState>,
    state: DlCompositorState,
    cmd_rx: Channel<HostCommand>,
    handle: CompositorHandle,
    presenter_factory: Option<PresenterFactory>,
    aux_hook: Option<AuxLoopSetup>,
}

impl DlCompositorServer {
    pub fn new(
        run_dir: impl AsRef<Path>,
        socket_name: &str,
        output_info: OutputInfo,
        capabilities: PlatformCapabilities,
        on_event: Option<EventCallback>,
    ) -> io::Result<Self> {
        let run_dir = run_dir.as_ref().to_path_buf();
        fs::create_dir_all(&run_dir)?;
        let _ = fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o700));

        // Ensure libxkbcommon finds a valid US keymap even on minimal rootfs installs.
        if let Some(xkb_root) = ensure_xkb_config_root(&run_dir)? {
            if env::var_os("XKB_CONFIG_ROOT").is_none() {
                env::set_var("XKB_CONFIG_ROOT", &xkb_root);
            }
        }

        let socket_path = run_dir.join(socket_name);
        if socket_path.exists() {
            fs::remove_file(&socket_path)?;
        }
        let listener = UnixListener::bind(&socket_path)?;
        listener.set_nonblocking(true)?;
        let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600));

        let display: Display<DlCompositorState> =
            Display::new().map_err(|e| io::Error::other(format!("display init: {e}")))?;
        let dh = display.handle();
        let state = DlCompositorState::new(&dh, output_info, capabilities, on_event)
            .map_err(io::Error::other)?;

        let (tx, cmd_rx) = channel::channel::<HostCommand>();
        let handle = CompositorHandle {
            tx,
            socket_path: socket_path.clone(),
        };

        #[cfg(feature = "linux-egl")]
        let default_factory: Option<PresenterFactory> = Some(Box::new(|output, mode| {
            crate::renderer::EglPresenter::new(output, mode)
                .map(|p| Box::new(p) as Box<dyn PresenterBackend>)
        }));
        #[cfg(not(feature = "linux-egl"))]
        let default_factory: Option<PresenterFactory> = None;

        Ok(Self {
            run_dir,
            socket_path,
            listener,
            display,
            state,
            cmd_rx,
            handle,
            presenter_factory: default_factory,
            aux_hook: None,
        })
    }

    /// Overrides the default presenter backend (used by external host adapters).
    pub fn with_presenter_factory(mut self, factory: PresenterFactory) -> Self {
        self.presenter_factory = Some(factory);
        self
    }

    /// Registers an optional auxiliary event-loop extension (e.g. host buffer IPC socket).
    pub fn with_aux_hook(mut self, hook: AuxLoopSetup) -> Self {
        self.aux_hook = Some(hook);
        self
    }

    /// Returns a thread-safe handle to the latest live DLKit shell accessibility snapshot
    /// for host screen readers (Android TalkBack virtual nodes, AT-SPI2).
    pub fn shell_a11y_handle(
        &self,
    ) -> Arc<std::sync::Mutex<Vec<dl_shell::kit_view::ShellA11yNode>>> {
        Arc::clone(&self.state.shared_a11y)
    }

    /// Returns an O(1) atomic generation counter updated whenever the shell
    /// accessibility snapshot changes.
    pub fn shell_a11y_gen_handle(&self) -> Arc<std::sync::atomic::AtomicU64> {
        Arc::clone(&self.state.shared_a11y_gen)
    }

    pub fn handle(&self) -> CompositorHandle {
        self.handle.clone()
    }

    pub fn run(mut self) -> io::Result<()> {
        let mut event_loop: EventLoop<'static, DlCompositorState> =
            EventLoop::try_new().map_err(|e| io::Error::other(format!("calloop init: {e}")))?;
        let loop_handle = event_loop.handle();
        let signal = event_loop.get_signal();

        let mut dh = self.display.handle();
        let display_fd: OwnedFd = unsafe {
            let raw = self.display.backend().poll_fd().as_raw_fd();
            let dup = dup_cloexec(raw)?;
            OwnedFd::from_raw_fd(dup)
        };

        // 1. Accept SO_PEERCRED-verified Wayland clients (zero polling).
        let listener = self.listener;
        let mut dh_accept = dh.clone();
        loop_handle
            .insert_source(
                Generic::new(listener, Interest::READ, Mode::Level),
                move |_, sock, st| {
                    loop {
                        match sock.accept() {
                            Ok((stream, _)) => {
                                if !verify_peer_same_uid(&stream) {
                                    continue;
                                }
                                let _ = stream.set_nonblocking(true);
                                if dh_accept
                                    .insert_client(stream, Arc::new(ClientState::default()))
                                    .is_ok()
                                {
                                    st.clients_connected += 1;
                                    st.emit(HostEvent::ClientConnected {
                                        total: st.clients_connected,
                                    });
                                }
                            }
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(_) => break,
                        }
                    }
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| io::Error::other(format!("insert listener: {e}")))?;

        // 2. Dispatch Wayland client requests when display poll fd becomes readable.
        let mut display = self.display;
        loop_handle
            .insert_source(
                Generic::new(
                    unsafe { BorrowedFd::borrow_raw(display_fd.as_raw_fd()) },
                    Interest::READ,
                    Mode::Level,
                ),
                move |_, _, st| {
                    let _ = display.dispatch_clients(st);
                    let _ = display.flush_clients();
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| io::Error::other(format!("insert display: {e}")))?;

        // 3. Host commands share a thread-local presenter backend inside this single loop thread.
        let presenter: Rc<RefCell<Option<Box<dyn PresenterBackend>>>> = Rc::new(RefCell::new(None));
        let mut presenter_factory = self.presenter_factory.take();
        let presenter_cmd = Rc::clone(&presenter);
        let sig_cmd = signal.clone();
        let diag_dir = self.run_dir.clone();
        loop_handle
            .insert_source(self.cmd_rx, move |event, _, st| match event {
                ChannelEvent::Msg(cmd) => match cmd {
                    HostCommand::AttachNativeWindow { native_window_ptr } => {
                        let mut slot = presenter_cmd.borrow_mut();
                        if slot.is_none() {
                            if let Some(factory) = presenter_factory.take() {
                                match factory(&st.output, dl_core::ThemeMode::Dark) {
                                    Ok(p) => *slot = Some(p),
                                    Err(err) => {
                                        st.emit(HostEvent::Error(err));
                                        return;
                                    }
                                }
                            } else {
                                st.emit(HostEvent::Error("no presenter backend configured".into()));
                                return;
                            }
                        }
                        if let Some(ref mut p) = *slot {
                            match unsafe {
                                p.attach_native_window(
                                    &st.output,
                                    native_window_ptr as *mut core::ffi::c_void,
                                )
                            } {
                                Ok(()) => {
                                    p.set_refresh_rate_mhz(st.output_info.refresh_mhz);
                                    let zc = p.caps();
                                    let fmts = p.query_dmabuf_formats();
                                    let fmt_count = fmts.len();
                                    let hw_accel = p.hardware_acceleration();
                                    let blur_ok = p.blur_supported();
                                    // Promote strictly the live probed GPU capabilities.
                                    st.configure_backend_graphics_caps(
                                        hw_accel,
                                        blur_ok,
                                        zc.dmabuf_import,
                                        zc.explicit_sync,
                                        fmts,
                                    );
                                    st.emit(HostEvent::GpuCapsReported {
                                        dmabuf_import: zc.dmabuf_import,
                                        dmabuf_modifiers: zc.dmabuf_modifiers,
                                        external_gpu_interop: zc.external_gpu_buffer_interop,
                                        explicit_sync: zc.explicit_sync,
                                        format_count: fmt_count,
                                    });
                                    sync_output_to_surface(p.as_ref(), st);
                                    p.destroy_buffers(st.take_destroyed_buffers());
                                    match p.render_scene(st) {
                                        Ok(true) => {
                                            st.frames_committed += 1;
                                            st.emit(HostEvent::FrameCommitted {
                                                count: st.frames_committed,
                                            });
                                        }
                                        Ok(false) => {}
                                        Err(err) => st.emit(HostEvent::Error(err)),
                                    }
                                    let diag_json = p.diagnostics().to_json();
                                    write_gpu_diagnostics(&diag_dir, &diag_json);
                                    st.emit(HostEvent::GpuDiagnosticsUpdated(diag_json));
                                }
                                Err(err) => st.emit(HostEvent::Error(err)),
                            }
                        }
                    }
                    HostCommand::DetachNativeWindow { ack } => {
                        if let Some(ref mut p) = *presenter_cmd.borrow_mut() {
                            p.detach_surface();
                        }
                        let _ = ack.send(());
                    }
                    HostCommand::Vsync { timestamp_ms } => {
                        if let Some(ref mut p) = *presenter_cmd.borrow_mut() {
                            sync_output_to_surface(p.as_ref(), st);
                            p.destroy_buffers(st.take_destroyed_buffers());
                            match p.render_scene(st) {
                                Ok(true) => {
                                    st.frames_committed += 1;
                                    st.emit(HostEvent::FrameCommitted {
                                        count: st.frames_committed,
                                    });
                                    if st.frames_committed % 30 == 0 {
                                        let diag_json = p.diagnostics().to_json();
                                        write_gpu_diagnostics(&diag_dir, &diag_json);
                                        st.emit(HostEvent::GpuDiagnosticsUpdated(diag_json));
                                    }
                                }
                                Err(err) => st.emit(HostEvent::Error(err)),
                                Ok(false) => {}
                            }
                        }
                        st.handle_command(HostCommand::Vsync { timestamp_ms });
                    }
                    HostCommand::VsyncNanos { timestamp_ns } => {
                        let timestamp_ms = (timestamp_ns.max(0) / 1_000_000) as u32;
                        if let Some(ref mut p) = *presenter_cmd.borrow_mut() {
                            p.set_presentation_time_ns(Some(timestamp_ns));
                            sync_output_to_surface(p.as_ref(), st);
                            p.destroy_buffers(st.take_destroyed_buffers());
                            match p.render_scene(st) {
                                Ok(true) => {
                                    st.frames_committed += 1;
                                    st.emit(HostEvent::FrameCommitted {
                                        count: st.frames_committed,
                                    });
                                    if st.frames_committed % 30 == 0 {
                                        let diag_json = p.diagnostics().to_json();
                                        write_gpu_diagnostics(&diag_dir, &diag_json);
                                        st.emit(HostEvent::GpuDiagnosticsUpdated(diag_json));
                                    }
                                }
                                Err(err) => st.emit(HostEvent::Error(err)),
                                Ok(false) => {}
                            }
                        }
                        st.handle_command(HostCommand::Vsync { timestamp_ms });
                    }
                    HostCommand::Shutdown => {
                        {
                            let mut slot = presenter_cmd.borrow_mut();
                            if let Some(ref mut p) = *slot {
                                let diag_json = p.diagnostics().to_json();
                                write_gpu_diagnostics(&diag_dir, &diag_json);
                                p.detach_surface();
                            }
                            *slot = None;
                        }
                        st.handle_command(HostCommand::Shutdown);
                        sig_cmd.stop();
                    }
                    other => {
                        if let HostCommand::UpdateOutput { refresh_mhz, .. } = other {
                            if let Some(ref mut p) = *presenter_cmd.borrow_mut() {
                                p.set_refresh_rate_mhz(refresh_mhz);
                            }
                        }
                        st.handle_command(other);
                    }
                },
                ChannelEvent::Closed => sig_cmd.stop(),
            })
            .map_err(|e| io::Error::other(format!("insert cmd channel: {e}")))?;

        // 4. Optional host-provided auxiliary event sources (e.g. external buffer bridge sockets).
        let aux_cleanup = if let Some(setup) = self.aux_hook.take() {
            Some(setup(
                &self.run_dir,
                loop_handle.clone(),
                Rc::clone(&presenter),
            )?)
        } else {
            None
        };

        // 5. Sync persisted appearance extensions (left/right window controls, dock size,
        //    panel blur, custom wallpaper) on startup and whenever appearance.toml changes.
        let appearance_path = appearance_config_path();
        let session_sock = self.run_dir.join("dl-launcher.sock");
        let mut last_mtime: Option<SystemTime> = None;
        let mut last_ext: Option<dl_shell::AppearanceExtSnapshot> = None;
        let mut last_touch_mtime: Option<SystemTime> = None;
        let mut last_touch_cfg: Option<dl_core::TouchGestureConfig> = None;
        sync_appearance_ext(
            &mut self.state,
            &session_sock,
            &appearance_path,
            &mut last_mtime,
            &mut last_ext,
        );
        sync_touch_config_from_toml(
            &mut self.state,
            &appearance_path,
            &mut last_touch_mtime,
            &mut last_touch_cfg,
        );
        let _ = loop_handle.insert_source(
            Timer::from_duration(Duration::from_millis(500)),
            move |_, _, st| {
                sync_appearance_ext(
                    st,
                    &session_sock,
                    &appearance_path,
                    &mut last_mtime,
                    &mut last_ext,
                );
                sync_touch_config_from_toml(
                    st,
                    &appearance_path,
                    &mut last_touch_mtime,
                    &mut last_touch_cfg,
                );
                TimeoutAction::ToDuration(Duration::from_millis(500))
            },
        );

        while !self.state.should_stop {
            event_loop
                .dispatch(None, &mut self.state)
                .map_err(|e| io::Error::other(format!("event loop: {e}")))?;
            let _ = dh.flush_clients();
        }
        drop(display_fd);

        if let Some(cleanup) = aux_cleanup {
            cleanup();
        }
        let _ = fs::remove_file(&self.socket_path);
        self.state.emit(HostEvent::Stopped);
        Ok(())
    }
}

fn sync_appearance_ext(
    st: &mut DlCompositorState,
    session_sock: &Path,
    appearance_path: &Path,
    mtime_slot: &mut Option<SystemTime>,
    ext_slot: &mut Option<dl_shell::AppearanceExtSnapshot>,
) {
    if !session_sock.exists() {
        return;
    }
    let cur_mtime = fs::metadata(appearance_path)
        .and_then(|m| m.modified())
        .ok();
    if ext_slot.is_some() && cur_mtime == *mtime_slot {
        return;
    }
    let client =
        dl_shell::SessionClient::new(session_sock).with_timeout(Duration::from_millis(150));
    if let Ok(ext) = client.get_appearance_ext() {
        *mtime_slot = cur_mtime;
        if ext_slot.as_ref() != Some(&ext) {
            *ext_slot = Some(ext.clone());
            st.handle_command(HostCommand::ApplyAppearanceExt(ext));
        }
    }
}

/// Synchronizes persisted `TouchGestureConfig` directly from `appearance.toml`
/// without altering `DLIP v4` wire messages (preserving full compatibility with
/// older `DroidLinux` hosts). Rejects malformed files safely while retaining
/// the last valid active configuration.
fn sync_touch_config_from_toml(
    st: &mut DlCompositorState,
    appearance_path: &Path,
    mtime_slot: &mut Option<SystemTime>,
    cfg_slot: &mut Option<dl_core::TouchGestureConfig>,
) {
    let cur_mtime = match fs::metadata(appearance_path).and_then(|m| m.modified()) {
        Ok(m) => m,
        Err(_) => return,
    };
    if cfg_slot.is_some() && mtime_slot.is_some_and(|prev| cur_mtime <= prev) {
        return;
    }
    let Ok(text) = fs::read_to_string(appearance_path) else {
        return;
    };
    match dl_core::TouchGestureConfig::parse_toml_fields(&text) {
        Ok(cfg) => {
            *mtime_slot = Some(cur_mtime);
            if cfg_slot.as_ref() != Some(&cfg) {
                *cfg_slot = Some(cfg);
                st.handle_command(HostCommand::ApplyTouchConfig(cfg));
            }
        }
        Err(err) => {
            // Keep last valid active configuration untouched and record diagnostic once per mtime.
            *mtime_slot = Some(cur_mtime);
            eprintln!(
                "dl-compositor: ignoring invalid touch config in {}: {err}",
                appearance_path.display()
            );
        }
    }
}

fn appearance_config_path() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dl").join("appearance.toml");
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("dl")
                .join("appearance.toml");
        }
    }
    PathBuf::from(".config/dl/appearance.toml")
}

/// Keeps compositor physical mode and logical geometry synced to the live surface dimensions,
/// including same-aspect-ratio transitions.
pub fn sync_output_to_surface(presenter: &dyn PresenterBackend, st: &mut DlCompositorState) {
    let Some(sz) = presenter.query_surface_size() else {
        return;
    };
    if sz.width < 320 || sz.height < 240 {
        return;
    }
    let cur_phys = st.output_info.effective_physical_size();
    if cur_phys.width == sz.width && cur_phys.height == sz.height {
        return;
    }
    let safe_phys = dl_core::Insets::new(
        (st.output_info.safe_area.top as f32 * st.output_info.scale_f32()).round() as u32,
        (st.output_info.safe_area.right as f32 * st.output_info.scale_f32()).round() as u32,
        (st.output_info.safe_area.bottom as f32 * st.output_info.scale_f32()).round() as u32,
        (st.output_info.safe_area.left as f32 * st.output_info.scale_f32()).round() as u32,
    );
    let next = st.display_preset.output_info(
        st.output_info.id,
        sz.width,
        sz.height,
        st.scale_override,
        st.output_info.refresh_mhz,
        st.output_info.rotation,
        safe_phys,
    );
    st.handle_command(HostCommand::UpdateOutput {
        physical_size: next.physical_size,
        size: next.logical_size,
        scale_120: next.scale_120,
        refresh_mhz: next.refresh_mhz,
        rotation: next.rotation,
        safe_area: next.safe_area,
    });
}

/// Atomically writes `gpu-diag.json` (`0644`) into `run_dir` for monitors and CLI tools.
pub fn write_gpu_diagnostics(run_dir: &Path, json: &str) {
    let tmp = run_dir.join("gpu-diag.json.tmp");
    let dst = run_dir.join("gpu-diag.json");
    if fs::write(&tmp, json.as_bytes()).is_ok() {
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
        let _ = fs::rename(&tmp, &dst);
    }
}

extern "C" {
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

fn dup_cloexec(fd: i32) -> io::Result<i32> {
    const F_DUPFD_CLOEXEC: i32 = 1030;
    let dup = unsafe { fcntl(fd, F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(dup)
    }
}

#[cfg(test)]
mod touch_sync_tests {
    use super::*;
    use dl_core::{
        DisplayCapabilities, DisplayPreset, DisplayScaleOverride, GraphicsCapabilities,
        InputCapabilities, Insets, IntegrationCapabilities, Rotation, SystemCapabilities,
    };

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
    fn sync_touch_config_loads_updates_skips_unchanged_and_preserves_on_invalid() {
        static TEST_XKB_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        let xkb_root = TEST_XKB_DIR.get_or_init(|| {
            let dir = env::temp_dir().join(format!("dl-comp-xkb-sync-{}", std::process::id()));
            ensure_xkb_config_root(&dir)
                .expect("ensure xkb")
                .unwrap_or_default()
        });
        if !xkb_root.as_os_str().is_empty() {
            env::set_var("XKB_CONFIG_ROOT", xkb_root);
        }

        let display: Display<DlCompositorState> = Display::new().unwrap();
        let out = DisplayPreset::Standard720.output_info(
            1,
            2376,
            1080,
            DisplayScaleOverride::Auto,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut st = DlCompositorState::new(&display.handle(), out, test_caps(), None).unwrap();

        let dir = env::temp_dir().join(format!("dl-comp-touch-sync-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("appearance.toml");

        let mut last_mtime = None;
        let mut last_cfg = None;

        // 1. Initial load parses valid touch_* fields and updates both arbiter and shell.
        fs::write(
            &path,
            "touch_long_press_ms = 650\ntouch_double_tap_ms = 240\ntouch_tap_tolerance_px = 12\ntouch_drag_threshold_px = 16\ntouch_edge_zone_px = 36\ntouch_scroll_momentum = false\ntouch_three_finger_swipe = false\ntouch_four_finger_overview = false\n",
        )
        .unwrap();
        sync_touch_config_from_toml(&mut st, &path, &mut last_mtime, &mut last_cfg);
        assert_eq!(st.touch_config().long_press_ms, 650);
        assert_eq!(st.shell.touch_config.double_tap_ms, 240);
        assert_eq!(st.touch_config().edge_zone_px, 36);
        assert!(!st.shell.touch_config.scroll_momentum_enabled);
        assert!(!st.shell.touch_config.three_finger_workspace_swipe);
        assert!(!st.shell.touch_config.four_finger_overview_gesture);

        // 2. Unchanged mtime skips reload even if file contents changed within same tick.
        fs::write(&path, "touch_long_press_ms = 900\n").unwrap();
        let saved_mtime = last_mtime;
        // Force stored mtime strictly newer than file mtime to assert deterministic skip path.
        last_mtime = saved_mtime.map(|m| m + Duration::from_secs(10));
        sync_touch_config_from_toml(&mut st, &path, &mut last_mtime, &mut last_cfg);
        assert_eq!(st.touch_config().long_press_ms, 650);

        // 3. Invalid TOML preserves last valid active config cleanly.
        fs::write(&path, "touch_long_press_ms = invalid_value\n").unwrap();
        last_mtime = Some(SystemTime::UNIX_EPOCH);
        sync_touch_config_from_toml(&mut st, &path, &mut last_mtime, &mut last_cfg);
        assert_eq!(st.touch_config().long_press_ms, 650);
        assert!(!st.shell.touch_config.three_finger_workspace_swipe);

        // 4. Subsequent valid update reloads live into both arbiter and shell.
        fs::write(
            &path,
            "touch_long_press_ms = 750\ntouch_three_finger_swipe = true\n",
        )
        .unwrap();
        last_mtime = Some(SystemTime::UNIX_EPOCH);
        sync_touch_config_from_toml(&mut st, &path, &mut last_mtime, &mut last_cfg);
        assert_eq!(st.touch_config().long_press_ms, 750);
        assert!(st.shell.touch_config.three_finger_workspace_swipe);

        let _ = fs::remove_dir_all(&dir);
    }
}
