//! Headless protocol vertical-slice integration test for `dl-compositor`.
//!
//! Spawns the real Smithay `calloop` Wayland server over a Unix socket and connects
//! two real `wayland-client` connections verifying:
//! - advertised core/desktop globals
//! - portrait-first floating geometry respecting safe areas (not hardcoded fullscreen)
//! - `xdg_toplevel.configure` / `ack_configure` + `wl_shm` commit
//! - native `wl_touch` delivery (`down`, `motion`, `up`)
//! - rotation/output resize clamping without losing focus
//! - multi-client focus restoration on close + clean shutdown

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dl_compositor::{DlCompositorServer, HostCommand, HostEvent};
use dl_core::{
    DisplayCapabilities, GraphicsCapabilities, InputCapabilities, Insets, IntegrationCapabilities,
    OutputInfo, PlatformCapabilities, Rotation, Size, SystemCapabilities,
};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
    wl_touch,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

#[derive(Default)]
struct ClientData {
    globals: HashSet<String>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    touch: Option<wl_touch::WlTouch>,
    configures: Vec<(i32, i32, u32)>,
    touch_events: Vec<&'static str>,
    close_requested: bool,
    seat_caps: u32,
}

impl Dispatch<wl_registry::WlRegistry, ()> for ClientData {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            state.globals.insert(interface.clone());
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor = Some(registry.bind(name, version.min(5), qh, ()));
                }
                "wl_shm" => {
                    state.shm = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "xdg_wm_base" => {
                    state.wm_base = Some(registry.bind(name, version.min(3), qh, ()));
                }
                "wl_seat" => {
                    state.seat = Some(registry.bind(name, version.min(7), qh, ()));
                }
                "wl_output" => {
                    let _: wl_output::WlOutput = registry.bind(name, version.min(4), qh, ());
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_surface::WlSurface, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_shm::WlShm, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_shm_pool::WlShmPool, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_buffer::WlBuffer, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_output::WlOutput, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &wl_output::WlOutput,
        _: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ClientData {
    fn event(
        _: &mut Self,
        wm: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for ClientData {
    fn event(
        state: &mut Self,
        xs: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            if let Some(last) = state.configures.last_mut() {
                last.2 = serial;
            }
            xs.ack_configure(serial);
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                state.configures.push((width, height, 0));
            }
            xdg_toplevel::Event::Close => {
                state.close_requested = true;
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for ClientData {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            state.seat_caps = caps.bits();
            if caps.contains(wl_seat::Capability::Touch) && state.touch.is_none() {
                state.touch = Some(seat.get_touch(qh, ()));
            }
        }
    }
}
impl Dispatch<wl_touch::WlTouch, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_touch::Event::Down { .. } => state.touch_events.push("down"),
            wl_touch::Event::Motion { .. } => state.touch_events.push("motion"),
            wl_touch::Event::Up { .. } => state.touch_events.push("up"),
            wl_touch::Event::Cancel => state.touch_events.push("cancel"),
            _ => {}
        }
    }
}

fn temp_shm_file(bytes: usize) -> File {
    let path = std::env::temp_dir().join(format!(
        "dl_comp_test_shm_{}_{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    let _ = std::fs::remove_file(&path);
    f.set_len(bytes as u64).unwrap();
    f
}

struct TestClient {
    _conn: Connection,
    queue: wayland_client::EventQueue<ClientData>,
    data: ClientData,
    _surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    _shm_pool: wl_shm_pool::WlShmPool,
    _buffer: wl_buffer::WlBuffer,
}

impl TestClient {
    fn connect_and_map(sock_path: &std::path::Path, app_id: &str, title: &str) -> Self {
        let stream = UnixStream::connect(sock_path).unwrap();
        let conn = Connection::from_socket(stream).unwrap();
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        let mut data = ClientData::default();
        let _registry = conn.display().get_registry(&qh, ());
        queue.roundtrip(&mut data).unwrap();
        queue.roundtrip(&mut data).unwrap();

        let comp = data.compositor.as_ref().unwrap().clone();
        let wm_base = data.wm_base.as_ref().unwrap().clone();
        let shm = data.shm.as_ref().unwrap().clone();
        let surface = comp.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id(app_id.into());
        toplevel.set_title(title.into());
        surface.commit();
        queue.roundtrip(&mut data).unwrap();

        let (w, h) = data
            .configures
            .last()
            .map(|&(w, h, _)| (w.max(64), h.max(64)))
            .unwrap_or((200, 140));
        let stride = w * 4;
        let f = temp_shm_file((stride * h) as usize);
        let pool = shm.create_pool(f.as_fd(), stride * h, &qh, ());
        let buf = pool.create_buffer(0, w, h, stride, wl_shm::Format::Argb8888, &qh, ());
        surface.attach(Some(&buf), 0, 0);
        surface.commit();
        queue.roundtrip(&mut data).unwrap();

        Self {
            _conn: conn,
            queue,
            data,
            _surface: surface,
            _xdg_surface: xdg_surface,
            toplevel,
            _shm_pool: pool,
            _buffer: buf,
        }
    }
}

fn wait_for<F>(rx: &mpsc::Receiver<HostEvent>, mut pred: F) -> HostEvent
where
    F: FnMut(&HostEvent) -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        let ev = rx
            .recv_timeout(rem)
            .expect("timed out waiting for HostEvent");
        if pred(&ev) {
            return ev;
        }
    }
}

#[test]
fn vertical_slice_multi_client_touch_and_rotation() {
    let run_dir = std::env::temp_dir().join(format!("dl_comp_vs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&run_dir);
    std::fs::create_dir_all(&run_dir).unwrap();

    let (ev_tx, ev_rx) = mpsc::channel();
    let ev_tx_cb = Arc::new(Mutex::new(ev_tx));
    let on_event = Arc::new(move |ev: HostEvent| {
        let _ = ev_tx_cb.lock().unwrap().send(ev);
    });

    let portrait = OutputInfo::from_logical(
        1,
        Size::new(412, 915),
        300, // 2.5x
        120_000,
        Rotation::Normal,
        Insets::new(42, 0, 24, 0),
    );
    let caps = PlatformCapabilities {
        graphics: GraphicsCapabilities {
            hardware_acceleration: false,
            dmabuf_import: false,
            explicit_sync: false,
            blur_supported: false,
        },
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
    };

    let server =
        DlCompositorServer::new(&run_dir, "wayland-0", portrait, caps, Some(on_event)).unwrap();
    let handle = server.handle();
    let sock_path = handle.socket_path.clone();
    let server_thread = thread::spawn(move || server.run().unwrap());

    // 1. Connect Client 1 and check globals + portrait floating geometry.
    let mut c1 = TestClient::connect_and_map(&sock_path, "org.dl.terminal", "Terminal");
    for required in [
        "wl_compositor",
        "wl_subcompositor",
        "wl_shm",
        "xdg_wm_base",
        "zwlr_layer_shell_v1",
        "wl_seat",
        "wl_output",
        "wl_data_device_manager",
        "wp_viewporter",
        "wp_fractional_scale_manager_v1",
        "zxdg_decoration_manager_v1",
        "zwp_text_input_manager_v3",
    ] {
        assert!(
            c1.data.globals.contains(required),
            "missing Wayland global: {required}"
        );
    }
    let mapped1 = match wait_for(&ev_rx, |e| matches!(e, HostEvent::WindowMapped(_))) {
        HostEvent::WindowMapped(w) => w,
        _ => unreachable!(),
    };
    assert!(
        mapped1.geometry.width < 412,
        "portrait window must float, not fill width"
    );
    assert!(
        mapped1.geometry.y >= 42 + 32,
        "must respect safe-area top + top bar"
    );
    assert!(mapped1.focused);
    assert!(
        c1.data.touch.is_some(),
        "wl_seat must expose native wl_touch"
    );

    // 2. Native wl_touch delivery into Client 1 content body (wait for metadata & commit first).
    let _ = wait_for(
        &ev_rx,
        |e| matches!(e, HostEvent::WindowUpdated(w) if w.id == mapped1.id && w.app_id == "org.dl.terminal" && w.title == "Terminal"),
    );
    let _ = wait_for(&ev_rx, |e| matches!(e, HostEvent::FrameCommitted { .. }));
    let cx = mapped1.geometry.x as f64 + mapped1.geometry.width as f64 / 2.0;
    let cy = mapped1.geometry.y as f64 + 44.0 + (mapped1.geometry.height as f64 - 44.0) / 2.0;
    handle
        .send(HostCommand::TouchDown {
            slot: 0,
            x: cx,
            y: cy,
            time_ms: 10,
        })
        .unwrap();
    handle
        .send(HostCommand::TouchMotion {
            slot: 0,
            x: cx + 4.0,
            y: cy + 4.0,
            time_ms: 20,
        })
        .unwrap();
    handle
        .send(HostCommand::TouchUp {
            slot: 0,
            time_ms: 30,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while c1.data.touch_events.len() < 3 && Instant::now() < deadline {
        c1.queue.roundtrip(&mut c1.data).unwrap();
        if c1.data.touch_events.len() < 3 {
            thread::sleep(Duration::from_millis(5));
        }
    }
    assert!(
        c1.data.touch_events.contains(&"down"),
        "expected wl_touch.down, got {:?}",
        c1.data.touch_events
    );
    assert!(
        c1.data.touch_events.contains(&"motion"),
        "expected wl_touch.motion, got {:?}",
        c1.data.touch_events
    );
    assert!(
        c1.data.touch_events.contains(&"up"),
        "expected wl_touch.up, got {:?}",
        c1.data.touch_events
    );

    // 3. Rotate to landscape -> window stays mapped & clamped inside new work area.
    handle
        .send(HostCommand::UpdateOutput {
            physical_size: Size::new(2288, 1030),
            size: Size::new(915, 412),
            scale_120: 300,
            refresh_mhz: 120_000,
            rotation: Rotation::Rotate90,
            safe_area: Insets::new(0, 42, 16, 42),
        })
        .unwrap();
    let updated = match wait_for(
        &ev_rx,
        |e| matches!(e, HostEvent::WindowUpdated(w) if w.id == mapped1.id && w.geometry.bottom() <= 412 - 16 - 72),
    ) {
        HostEvent::WindowUpdated(w) => w,
        _ => unreachable!(),
    };
    assert!(updated.geometry.right() <= 915 - 42);
    assert!(updated.geometry.bottom() <= 412 - 16 - 72);
    assert!(updated.focused);

    // 3b. Tap left-side shell titlebar Close traffic light on Client 1 -> client receives xdg_toplevel.close.
    let close_x = updated.geometry.x as f64 + 22.0;
    let close_y = updated.geometry.y as f64 + 20.0;
    handle
        .send(HostCommand::TouchDown {
            slot: 0,
            x: close_x,
            y: close_y,
            time_ms: 40,
        })
        .unwrap();
    handle
        .send(HostCommand::TouchUp {
            slot: 0,
            time_ms: 50,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !c1.data.close_requested && Instant::now() < deadline {
        c1.queue.roundtrip(&mut c1.data).unwrap();
        if !c1.data.close_requested {
            thread::sleep(Duration::from_millis(5));
        }
    }
    assert!(
        c1.data.close_requested,
        "shell close button must emit xdg_toplevel.close"
    );

    // 4. Connect Client 2 -> close Client 2 -> focus restores to Client 1.
    let c2 = TestClient::connect_and_map(&sock_path, "org.dl.files", "Files");
    let mapped2 = match wait_for(
        &ev_rx,
        |e| matches!(e, HostEvent::WindowMapped(w) if w.id != mapped1.id),
    ) {
        HostEvent::WindowMapped(w) => w,
        _ => unreachable!(),
    };
    assert!(mapped2.focused);
    c2.toplevel.destroy();
    drop(c2);
    let _ = wait_for(
        &ev_rx,
        |e| matches!(e, HostEvent::WindowClosed(id) if *id == mapped2.id),
    );
    let _ = wait_for(
        &ev_rx,
        |e| matches!(e, HostEvent::WindowUpdated(w) if w.id == mapped1.id && w.focused),
    );

    // 5. Clean shutdown removes socket.
    handle.shutdown();
    server_thread.join().unwrap();
    assert!(
        !sock_path.exists(),
        "wayland socket should be removed on shutdown"
    );
    let _ = std::fs::remove_dir_all(&run_dir);
}
