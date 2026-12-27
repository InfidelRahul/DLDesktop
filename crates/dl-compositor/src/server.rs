//! Single-threaded `calloop` Wayland server with `SO_PEERCRED` verification
//! and zero idle polling wakeups.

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
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_server::Display;

use crate::events::{HostCommand, HostEvent};
use crate::keymap::ensure_xkb_config_root;
use crate::renderer::EglPresenter;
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

fn verify_peer_same_uid(stream: &UnixStream) -> bool {
    let mut cred = UCred { pid: 0, uid: u32::MAX, gid: u32::MAX };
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

/// Cloneable handle used by Android or Linux host adapters to push input,
/// output changes, VSync ticks, and window commands into the compositor loop.
#[derive(Clone)]
pub struct CompositorHandle {
    tx: Sender<HostCommand>,
    pub socket_path: PathBuf,
}

impl CompositorHandle {
    pub fn send(&self, cmd: HostCommand) -> Result<(), String> {
        self.tx.send(cmd).map_err(|e| format!("compositor channel closed: {e}"))
    }

    /// Attaches an opaque native window pointer (`ANativeWindow*` on Android).
    ///
    /// # Safety
    ///
    /// `native_window` must stay valid until `detach_native_window()` returns.
    pub unsafe fn attach_native_window(&self, native_window: *mut core::ffi::c_void) -> Result<(), String> {
        self.send(HostCommand::AttachNativeWindow { native_window_ptr: native_window as usize })
    }

    /// Synchronously detaches the active native window so the host may safely release it.
    pub fn detach_native_window(&self) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if self.tx.send(HostCommand::DetachNativeWindow { ack: tx }).is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
        }
    }

    pub fn notify_vsync(&self, timestamp_ms: u32) {
        let _ = self.tx.send(HostCommand::Vsync { timestamp_ms });
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(HostCommand::Shutdown);
    }
}

pub struct DlCompositorServer {
    run_dir: PathBuf,
    socket_path: PathBuf,
    listener: UnixListener,
    #[cfg(target_os = "android")]
    ahb_socket_path: PathBuf,
    #[cfg(target_os = "android")]
    ahb_listener: UnixListener,
    display: Display<DlCompositorState>,
    state: DlCompositorState,
    cmd_rx: Channel<HostCommand>,
    handle: CompositorHandle,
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

        // Ensure libxkbcommon finds a valid US keymap even on Android without /usr/share/X11/xkb.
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

        #[cfg(target_os = "android")]
        let (ahb_socket_path, ahb_listener) = {
            let p = run_dir.join(crate::dmabuf_android::AHB_BRIDGE_SOCKET);
            if p.exists() {
                fs::remove_file(&p)?;
            }
            let l = UnixListener::bind(&p)?;
            l.set_nonblocking(true)?;
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
            (p, l)
        };

        let display: Display<DlCompositorState> = Display::new()
            .map_err(|e| io::Error::other(format!("display init: {e}")))?;
        let dh = display.handle();
        let state = DlCompositorState::new(&dh, output_info, capabilities, on_event)
            .map_err(io::Error::other)?;

        let (tx, cmd_rx) = channel::channel::<HostCommand>();
        let handle = CompositorHandle { tx, socket_path: socket_path.clone() };

        Ok(Self {
            run_dir,
            socket_path,
            listener,
            #[cfg(target_os = "android")]
            ahb_socket_path,
            #[cfg(target_os = "android")]
            ahb_listener,
            display,
            state,
            cmd_rx,
            handle,
        })
    }

    pub fn handle(&self) -> CompositorHandle {
        self.handle.clone()
    }

    pub fn run(mut self) -> io::Result<()> {
        let mut event_loop: EventLoop<'static, DlCompositorState> = EventLoop::try_new()
            .map_err(|e| io::Error::other(format!("calloop init: {e}")))?;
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
            .insert_source(Generic::new(listener, Interest::READ, Mode::Level), move |_, sock, st| {
                loop {
                    match sock.accept() {
                        Ok((stream, _)) => {
                            if !verify_peer_same_uid(&stream) {
                                continue;
                            }
                            let _ = stream.set_nonblocking(true);
                            if dh_accept.insert_client(stream, Arc::new(ClientState::default())).is_ok() {
                                st.clients_connected += 1;
                                st.emit(HostEvent::ClientConnected { total: st.clients_connected });
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => break,
                    }
                }
                Ok(PostAction::Continue)
            })
            .map_err(|e| io::Error::other(format!("insert listener: {e}")))?;

        // 2. Dispatch Wayland client requests when display poll fd becomes readable.
        let mut display = self.display;
        loop_handle
            .insert_source(
                Generic::new(unsafe { BorrowedFd::borrow_raw(display_fd.as_raw_fd()) }, Interest::READ, Mode::Level),
                move |_, _, st| {
                    let _ = display.dispatch_clients(st);
                    let _ = display.flush_clients();
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| io::Error::other(format!("insert display: {e}")))?;

        // 3. Receive host commands (input, VSync, output resize, native surface, shutdown) instantly.
        //    `EglPresenter` stays strictly local to this loop thread (thread-local GLES context).
        let presenter: Rc<RefCell<Option<EglPresenter>>> = Rc::new(RefCell::new(None));
        let presenter_cmd = Rc::clone(&presenter);
        let sig_cmd = signal.clone();
        loop_handle
            .insert_source(self.cmd_rx, move |event, _, st| match event {
                ChannelEvent::Msg(cmd) => match cmd {
                    HostCommand::AttachNativeWindow { native_window_ptr } => {
                        let mut slot = presenter_cmd.borrow_mut();
                        if slot.is_none() {
                            match EglPresenter::new(&st.output, dl_core::ThemeMode::Dark) {
                                Ok(p) => *slot = Some(p),
                                Err(err) => {
                                    st.emit(HostEvent::Error(err));
                                    return;
                                }
                            }
                        }
                        if let Some(ref mut p) = *slot {
                            // Safety: contract enforced by `CompositorHandle::attach_native_window`
                            // paired with synchronous `DetachNativeWindow`.
                            match unsafe {
                                p.attach_native_window(&st.output, native_window_ptr as *mut core::ffi::c_void)
                            } {
                                Ok(()) => {
                                    let zc = p.zero_copy_caps();
                                    let fmts = p.query_dmabuf_formats();
                                    let fmt_count = fmts.len();
                                    st.configure_zero_copy_caps(zc.dmabuf_import, zc.explicit_sync, fmts);
                                    st.emit(HostEvent::GpuCapsReported {
                                        dmabuf_import: zc.dmabuf_import,
                                        dmabuf_modifiers: zc.dmabuf_modifiers,
                                        ahb_interop: zc.ahb_interop,
                                        explicit_sync: zc.explicit_sync,
                                        format_count: fmt_count,
                                    });
                                    sync_output_to_surface(p, st);
                                    p.destroy_buffers(st.take_destroyed_buffers());
                                    match p.render_scene(st) {
                                        Ok(true) => {
                                            st.frames_committed += 1;
                                            st.emit(HostEvent::FrameCommitted { count: st.frames_committed });
                                        }
                                        Ok(false) => {}
                                        Err(err) => st.emit(HostEvent::Error(err)),
                                    }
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
                            sync_output_to_surface(p, st);
                            p.destroy_buffers(st.take_destroyed_buffers());
                            match p.render_scene(st) {
                                Ok(true) => {
                                    st.frames_committed += 1;
                                    st.emit(HostEvent::FrameCommitted { count: st.frames_committed });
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
                                p.detach_surface();
                            }
                            *slot = None;
                        }
                        st.handle_command(HostCommand::Shutdown);
                        sig_cmd.stop();
                    }
                    other => st.handle_command(other),
                },
                ChannelEvent::Closed => sig_cmd.stop(),
            })
            .map_err(|e| io::Error::other(format!("insert cmd channel: {e}")))?;

        // 4. Android zero-copy AHardwareBuffer + native fence bridge (`ahb-bridge.sock`, 0600, SO_PEERCRED).
        #[cfg(target_os = "android")]
        {
            let ahb_listener = self.ahb_listener;
            let lh_ahb = loop_handle.clone();
            let presenter_ahb = Rc::clone(&presenter);
            loop_handle
                .insert_source(
                    Generic::new(ahb_listener, Interest::READ, Mode::Level),
                    move |_, sock, _st| {
                        loop {
                            match sock.accept() {
                                Ok((stream, _)) => {
                                    if !verify_peer_same_uid(&stream) {
                                        continue;
                                    }
                                    let _ = stream.set_nonblocking(true);
                                    let pres_client = Rc::clone(&presenter_ahb);
                                    let _ = lh_ahb.insert_source(
                                        Generic::new(stream, Interest::READ, Mode::Level),
                                        move |_, client, st| Ok(handle_ahb_client_readable(client, &pres_client, st)),
                                    );
                                }
                                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                                Err(_) => break,
                            }
                        }
                        Ok(PostAction::Continue)
                    },
                )
                .map_err(|e| io::Error::other(format!("insert ahb listener: {e}")))?;
        }

        // Note: display_fd stays alive for the lifetime of this run() call.
        while !self.state.should_stop {
            event_loop
                .dispatch(None, &mut self.state)
                .map_err(|e| io::Error::other(format!("event loop: {e}")))?;
            let _ = dh.flush_clients();
        }
        drop(display_fd);

        let _ = fs::remove_file(&self.socket_path);
        #[cfg(target_os = "android")]
        let _ = fs::remove_file(&self.ahb_socket_path);
        let _ = &self.run_dir;
        self.state.emit(HostEvent::Stopped);
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn handle_ahb_client_readable(
    mut client: &UnixStream,
    presenter: &Rc<RefCell<Option<EglPresenter>>>,
    st: &mut DlCompositorState,
) -> PostAction {
    use std::io::{Read, Write};
    use dl_core::WindowId;
    use crate::dmabuf_android::{send_fd_with_tag, AhbFrameHeader, AHB_HEADER_BYTES};

    let _ = client.set_nonblocking(false);
    let timeout = Some(std::time::Duration::from_secs(1));
    let _ = client.set_read_timeout(timeout);
    let _ = client.set_write_timeout(timeout);

    let mut hdr_buf = [0u8; AHB_HEADER_BYTES];
    if let Err(e) = client.read_exact(&mut hdr_buf) {
        if e.kind() != io::ErrorKind::UnexpectedEof {
            st.emit(HostEvent::Error(format!("ahb read header: {e}")));
        }
        return PostAction::Remove;
    }
    let hdr = match AhbFrameHeader::decode(&hdr_buf) {
        Ok(h) => h,
        Err(err) => {
            let _ = client.write_all(&[0, 0, 0, 0]);
            st.emit(HostEvent::Error(format!("ahb header: {err}")));
            return PostAction::Remove;
        }
    };

    let mut slot = presenter.borrow_mut();
    let Some(ref mut p) = *slot else {
        let _ = client.write_all(&[0, 0, 0, 0]);
        return PostAction::Remove;
    };
    if !p.has_surface() {
        let _ = client.write_all(&[0, 0, 0, 0]);
        return PostAction::Remove;
    }
    if let Err(err) = p.import_ahb_frame_from_socket(
        WindowId(hdr.window_id),
        client.as_raw_fd(),
        hdr.has_acquire_fence,
    ) {
        let _ = client.write_all(&[0, 0, 0, 0]);
        st.emit(HostEvent::Error(format!("ahb import: {err}")));
        return PostAction::Remove;
    }
    sync_output_to_surface(p, st);
    p.destroy_buffers(st.take_destroyed_buffers());
    match p.render_scene(st) {
        Ok(true) => {
            st.frames_committed += 1;
            st.emit(HostEvent::FrameCommitted { count: st.frames_committed });
        }
        Ok(false) => {}
        Err(err) => {
            let _ = client.write_all(&[0, 0, 0, 0]);
            st.emit(HostEvent::Error(err));
            return PostAction::Remove;
        }
    }
    let rel_fence = p.export_release_fence();
    if client.write_all(&[1, rel_fence.is_some() as u8, 0, 0]).is_err() {
        return PostAction::Remove;
    }
    if let Some(ref rf) = rel_fence {
        if send_fd_with_tag(client.as_raw_fd(), 1, rf.as_raw_fd()).is_err() {
            return PostAction::Remove;
        }
    }
    PostAction::Continue
}

/// Keeps compositor physical mode and logical geometry strictly synced to the live EGL surface,
/// including same-aspect-ratio transitions such as `3168x1440 <-> 2376x1080`.
fn sync_output_to_surface(presenter: &EglPresenter, st: &mut DlCompositorState) {
    let Some((vw, vh)) = presenter.query_surface_size() else { return };
    if vw < 320 || vh < 240 {
        return;
    }
    let cur_phys = st.output_info.effective_physical_size();
    if cur_phys.width == vw && cur_phys.height == vh {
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
        vw,
        vh,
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

#[cfg(all(test, target_os = "android"))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use dl_core::{
        DisplayCapabilities, GraphicsCapabilities, InputCapabilities, Insets,
        IntegrationCapabilities, Rotation, Size, SystemCapabilities,
    };

    #[test]
    fn ahb_bridge_socket_lifecycle_and_peer_check() {
        let run_dir = std::env::temp_dir().join(format!("dl-ahb-srv-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&run_dir);
        let output_info = OutputInfo::from_physical(
            1,
            Size::new(720, 1280),
            120,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let caps = PlatformCapabilities {
            graphics: GraphicsCapabilities {
                hardware_acceleration: true,
                dmabuf_import: false,
                explicit_sync: true,
                blur_supported: true,
            },
            display: DisplayCapabilities {
                rotation: true,
                multiple_outputs: false,
                refresh_rate_control: false,
                safe_area_insets: true,
            },
            input: InputCapabilities { touch: true, pointer: true, keyboard: true, stylus: false },
            system: SystemCapabilities {
                audio: false,
                networking: false,
                battery: false,
                notifications: false,
            },
            integration: IntegrationCapabilities {
                clipboard: false,
                ime: false,
                file_portal: false,
            },
        };
        let srv = DlCompositorServer::new(&run_dir, "wayland-0", output_info, caps, None)
            .expect("create DlCompositorServer");
        let handle = srv.handle();
        let ahb_sock = run_dir.join(crate::dmabuf_android::AHB_BRIDGE_SOCKET);
        assert!(ahb_sock.exists(), "ahb-bridge.sock must be created");
        let mode = fs::metadata(&ahb_sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "ahb-bridge.sock must be mode 0600");

        let join = std::thread::spawn(move || srv.run().expect("server run"));
        let mut client = UnixStream::connect(&ahb_sock).expect("connect ahb-bridge.sock");
        client.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        let hdr = crate::dmabuf_android::AhbFrameHeader {
            window_id: 1,
            width: 64,
            height: 64,
            has_acquire_fence: false,
        };
        client.write_all(&hdr.encode()).expect("write header");
        let mut reply = [9u8; 4];
        client.read_exact(&mut reply).expect("read reply");
        assert_eq!(reply, [0, 0, 0, 0], "no active EGL surface must cleanly reject AHB frame");

        handle.shutdown();
        join.join().expect("server thread join");
        assert!(!ahb_sock.exists(), "ahb-bridge.sock must be removed on shutdown");
        let _ = fs::remove_dir_all(&run_dir);
    }
}
