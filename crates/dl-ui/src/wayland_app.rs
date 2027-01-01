//! Minimal Wayland SHM application runner shared by built-in `dl` apps.
//!
//! Connects to `$WAYLAND_DISPLAY` using `wayland-client 0.31`, honors
//! `xdg_surface.configure` / `ack_configure`, renders `dl-ui::Canvas`
//! (`PixelFormat::Argb8888`) into an anonymous SHM pool, and forwards
//! pointer, touch, keyboard, resize, and close events cleanly to the app.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::io::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface, wl_touch,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::canvas::{Canvas, PixelFormat};

#[derive(Clone, Debug)]
pub enum AppEvent {
    Resize { width: u32, height: u32 },
    PointerDown { x: i32, y: i32, button: u32 },
    PointerUp { x: i32, y: i32, button: u32 },
    PointerMove { x: i32, y: i32 },
    Scroll { dy: f64 },
    TouchDown { slot: i32, x: i32, y: i32 },
    TouchMotion { slot: i32, x: i32, y: i32 },
    TouchUp { slot: i32 },
    TouchCancel { slot: Option<i32> },
    Key { keycode: u32, pressed: bool },
    Tick,
    CloseRequested,
}

pub trait WaylandApp {
    fn app_id(&self) -> &str;
    fn title(&self) -> &str;
    fn on_event(&mut self, ev: AppEvent) -> bool;
    fn render(&mut self, canvas: &mut Canvas);
    /// Opt into native HiDPI `wl_buffer` rendering (`wl_output.scale`).
    fn wants_hidpi(&self) -> bool {
        false
    }
    fn on_scale_changed(&mut self, _scale: i32) {}
    /// Called when the compositor reports the active physical display mode via `wl_output.mode`.
    fn on_output_mode(&mut self, _width: u32, _height: u32, _refresh_hz: u32) {}
    /// Optional updated window title forwarded to `xdg_toplevel.set_title`.
    fn dynamic_title(&self) -> Option<&str> {
        None
    }
    /// Optional compositor-reported modifier state (`wl_keyboard.modifiers`).
    fn on_modifiers(&mut self, _shift: bool, _ctrl: bool, _alt: bool, _meta: bool) {}
    /// Optional partial buffer damage rects in logical coordinates (scaled automatically).
    fn take_damage_rects(&mut self) -> Option<Vec<dl_core::Rect>> {
        None
    }
    /// Optional UTF-8 text to publish to the Wayland system clipboard (`wl_data_device`).
    fn take_clipboard_write(&mut self) -> Option<String> {
        None
    }
    /// Delivered when the Wayland compositor updates the system clipboard selection.
    fn on_clipboard_text(&mut self, _text: String) {}
    /// Delivered when `zwp_text_input_v3` finishes a double-buffered preedit update.
    fn on_ime_preedit(&mut self, _text: String, _cursor_begin: i32, _cursor_end: i32) {}
    /// Delivered when `zwp_text_input_v3` commits UTF-8 text.
    fn on_ime_commit(&mut self, _text: String) {}
    /// Delivered when `zwp_text_input_v3` requests surrounding deletion.
    fn on_ime_delete_surrounding(&mut self, _before: u32, _after: u32) {}
    /// Returns `Some((enabled, cursor_rect))` to sync `zwp_text_input_v3` focus/caret state.
    fn ime_request(&mut self) -> Option<(bool, Option<dl_core::Rect>)> {
        None
    }
}

struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    output: Option<wl_output::WlOutput>,
    output_scale: i32,
    output_mode: (u32, u32, u32),
    fractional_mgr: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    preferred_scale_120: Option<u32>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    touch: Option<wl_touch::WlTouch>,
    configured: bool,
    pending_size: (u32, u32),
    close_requested: bool,
    pointer_pos: (i32, i32),
    pending_events: Vec<AppEvent>,
    pending_modifiers: Option<(bool, bool, bool, bool)>,
    frame_pending: bool,
    frame_sent_at: Option<Instant>,
    released_buffers: Vec<wl_buffer::WlBuffer>,
    data_device_mgr: Option<wl_data_device_manager::WlDataDeviceManager>,
    data_device: Option<wl_data_device::WlDataDevice>,
    active_data_source: Option<(wl_data_source::WlDataSource, String)>,
    offer_mimes: HashMap<u32, Vec<String>>,
    clipboard_inbox: Arc<Mutex<Option<String>>>,
    last_seat_serial: u32,
    text_input_mgr: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
    text_input: Option<zwp_text_input_v3::ZwpTextInputV3>,
    ime_pending_preedit: Option<(String, i32, i32)>,
    ime_pending_commit: Option<String>,
    ime_pending_delete: Option<(u32, u32)>,
    ime_events: Vec<PendingIme>,
}

#[derive(Clone, Debug)]
enum PendingIme {
    Preedit(String, i32, i32),
    Commit(String),
    DeleteSurrounding(u32, u32),
}

impl Default for State {
    fn default() -> Self {
        Self {
            compositor: None,
            shm: None,
            wm_base: None,
            seat: None,
            output: None,
            output_scale: 1,
            output_mode: (0, 0, 60),
            fractional_mgr: None,
            viewporter: None,
            preferred_scale_120: None,
            pointer: None,
            keyboard: None,
            touch: None,
            configured: false,
            pending_size: (420, 560),
            close_requested: false,
            pointer_pos: (0, 0),
            pending_events: Vec::new(),
            pending_modifiers: None,
            frame_pending: false,
            frame_sent_at: None,
            released_buffers: Vec::new(),
            data_device_mgr: None,
            data_device: None,
            active_data_source: None,
            offer_mimes: HashMap::new(),
            clipboard_inbox: Arc::new(Mutex::new(None)),
            last_seat_serial: 0,
            text_input_mgr: None,
            text_input: None,
            ime_pending_preedit: None,
            ime_pending_commit: None,
            ime_pending_delete: None,
            ime_events: Vec::new(),
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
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
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor = Some(registry.bind(name, version.min(5), qh, ()))
                }
                "wl_shm" => state.shm = Some(registry.bind(name, version.min(1), qh, ())),
                "xdg_wm_base" => state.wm_base = Some(registry.bind(name, version.min(3), qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
                "wl_output" if state.output.is_none() => {
                    state.output = Some(registry.bind(name, version.min(4), qh, ()));
                }
                "wp_fractional_scale_manager_v1" => {
                    state.fractional_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "wp_viewporter" => {
                    state.viewporter = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "wl_data_device_manager" => {
                    state.data_device_mgr = Some(registry.bind(name, version.min(3), qh, ()));
                }
                "zwp_text_input_manager_v3" => {
                    state.text_input_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Scale { factor } => {
                state.output_scale = factor.clamp(1, 4);
            }
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                refresh,
            } if flags.contains(wl_output::Mode::Current) && width > 0 && height > 0 => {
                let hz = (refresh.max(0) / 1000) as u32;
                state.output_mode = (width as u32, height as u32, hz.max(30));
            }
            _ => {}
        }
    }
}
impl Dispatch<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        _: wp_fractional_scale_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.preferred_scale_120 = Some(scale.clamp(60, 480));
        }
    }
}
impl Dispatch<wp_viewporter::WpViewporter, ()> for State {
    fn event(
        _: &mut Self,
        _: &wp_viewporter::WpViewporter,
        _: wp_viewporter::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wp_viewport::WpViewport, ()> for State {
    fn event(
        _: &mut Self,
        _: &wp_viewport::WpViewport,
        _: wp_viewport::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for State {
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
impl Dispatch<wl_surface::WlSurface, ()> for State {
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
impl Dispatch<wl_shm::WlShm, ()> for State {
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
impl Dispatch<wl_shm_pool::WlShmPool, ()> for State {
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
impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(
        state: &mut Self,
        buf: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released_buffers.push(buf.clone());
        }
    }
}
impl Dispatch<wayland_client::protocol::wl_callback::WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &wayland_client::protocol::wl_callback::WlCallback,
        event: wayland_client::protocol::wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(
            event,
            wayland_client::protocol::wl_callback::Event::Done { .. }
        ) {
            state.frame_pending = false;
            state.frame_sent_at = None;
        }
    }
}
impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_data_device_manager::WlDataDeviceManager,
        _: wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_data_source::WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                if let Some((ref cur, ref text)) = state.active_data_source {
                    if cur == source {
                        use std::io::Write;
                        let mut file = std::fs::File::from(fd);
                        let _ = file.write_all(text.as_bytes());
                    }
                }
            }
            wl_data_source::Event::Cancelled => {
                source.destroy();
                if state
                    .active_data_source
                    .as_ref()
                    .is_some_and(|(s, _)| s == source)
                {
                    state.active_data_source = None;
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            use wayland_client::Proxy;
            state
                .offer_mimes
                .entry(offer.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}
impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        conn: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
            let Some(offer) = id else {
                state.offer_mimes.clear();
                return;
            };
            use wayland_client::Proxy;
            let oid = offer.id().protocol_id();
            let chosen = state.offer_mimes.remove(&oid).and_then(|mimes| {
                mimes
                    .iter()
                    .find(|m| m.as_str() == "text/plain;charset=utf-8")
                    .or_else(|| mimes.iter().find(|m| m.as_str() == "text/plain"))
                    .cloned()
            });
            state.offer_mimes.clear();
            let Some(mime) = chosen else {
                offer.destroy();
                return;
            };
            if let Ok((reader, writer)) = UnixStream::pair() {
                offer.receive(mime, writer.as_fd());
                let _ = conn.flush();
                drop(writer);
                let inbox = Arc::clone(&state.clipboard_inbox);
                let _ = std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let _ = reader.take(1024 * 1024).read_to_end(&mut buf);
                    if let Ok(text) = String::from_utf8(buf) {
                        if let Ok(mut slot) = inbox.lock() {
                            *slot = Some(text);
                        }
                    }
                });
            }
            offer.destroy();
        }
    }
}
impl Dispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for State {
    fn event(
        _: &mut Self,
        _: &zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        _: zwp_text_input_manager_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for State {
    fn event(
        state: &mut Self,
        _: &zwp_text_input_v3::ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_text_input_v3::Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                state.ime_pending_preedit =
                    Some((text.unwrap_or_default(), cursor_begin, cursor_end));
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                state.ime_pending_commit = text;
            }
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                state.ime_pending_delete = Some((before_length, after_length));
            }
            zwp_text_input_v3::Event::Done { .. } => {
                if let Some((b, a)) = state.ime_pending_delete.take() {
                    state.ime_events.push(PendingIme::DeleteSurrounding(b, a));
                }
                if let Some(txt) = state.ime_pending_commit.take() {
                    state.ime_events.push(PendingIme::Commit(txt));
                }
                if let Some((txt, cb, ce)) = state.ime_pending_preedit.take() {
                    state.ime_events.push(PendingIme::Preedit(txt, cb, ce));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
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
impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xs: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xs.ack_configure(serial);
            state.configured = true;
            let (w, h) = state.pending_size;
            state.pending_events.push(AppEvent::Resize {
                width: w,
                height: h,
            });
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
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
                if width > 0 && height > 0 {
                    state.pending_size = (width as u32, height as u32);
                }
            }
            xdg_toplevel::Event::Close => {
                state.close_requested = true;
                state.pending_events.push(AppEvent::CloseRequested);
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for State {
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
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Touch) && state.touch.is_none() {
                state.touch = Some(seat.get_touch(qh, ()));
            }
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer_pos = (surface_x as i32, surface_y as i32);
                state.pending_events.push(AppEvent::PointerMove {
                    x: surface_x as i32,
                    y: surface_y as i32,
                });
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(bs),
                ..
            } => {
                state.last_seat_serial = serial;
                let (x, y) = state.pointer_pos;
                if bs == wl_pointer::ButtonState::Pressed {
                    state
                        .pending_events
                        .push(AppEvent::PointerDown { x, y, button });
                } else {
                    state
                        .pending_events
                        .push(AppEvent::PointerUp { x, y, button });
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                state.pending_events.push(AppEvent::Scroll { dy: value });
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Key {
                serial,
                key,
                state: WEnum::Value(ks),
                ..
            } => {
                state.last_seat_serial = serial;
                state.pending_events.push(AppEvent::Key {
                    keycode: key,
                    pressed: ks == wl_keyboard::KeyState::Pressed,
                });
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                ..
            } => {
                let m = mods_depressed | mods_latched;
                state.pending_modifiers = Some((
                    (m & 0x01) != 0, // Shift
                    (m & 0x04) != 0, // Control
                    (m & 0x08) != 0, // Mod1/Alt
                    (m & 0x40) != 0, // Mod4/Meta
                ));
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_touch::WlTouch, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_touch::Event::Down {
                serial, id, x, y, ..
            } => {
                state.last_seat_serial = serial;
                state.pending_events.push(AppEvent::TouchDown {
                    slot: id,
                    x: x as i32,
                    y: y as i32,
                });
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                state.pending_events.push(AppEvent::TouchMotion {
                    slot: id,
                    x: x as i32,
                    y: y as i32,
                });
            }
            wl_touch::Event::Up { id, .. } => {
                state.pending_events.push(AppEvent::TouchUp { slot: id });
            }
            wl_touch::Event::Cancel => {
                state
                    .pending_events
                    .push(AppEvent::TouchCancel { slot: None });
            }
            wl_touch::Event::Frame
            | wl_touch::Event::Shape { .. }
            | wl_touch::Event::Orientation { .. } => {}
            _ => {}
        }
    }
}

fn connect_wayland() -> Result<Connection, String> {
    if let Ok(disp) = std::env::var("WAYLAND_DISPLAY") {
        if disp.starts_with('/') {
            let stream = UnixStream::connect(&disp).map_err(|e| format!("connect {disp}: {e}"))?;
            return Connection::from_socket(stream).map_err(|e| format!("wayland init: {e}"));
        }
    }
    Connection::connect_to_env().map_err(|e| format!("connect WAYLAND_DISPLAY: {e}"))
}

fn create_shm_file(size: usize) -> Result<std::fs::File, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("dl_ui_shm_{}_{nanos}", std::process::id()));
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("create shm temp: {e}"))?;
    let _ = std::fs::remove_file(&path);
    f.set_len(size as u64)
        .map_err(|e| format!("resize shm temp: {e}"))?;
    Ok(f)
}

/// Reusable double-buffered anonymous SHM pool eliminating per-frame `open`/`ftruncate`/`unlink` churn.
struct ShmPoolCache {
    file: std::fs::File,
    pool: wl_shm_pool::WlShmPool,
    capacity: usize,
    slot_toggle: bool,
}

impl ShmPoolCache {
    fn ensure<'a>(
        slot: &'a mut Option<Self>,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<State>,
        frame_bytes: usize,
    ) -> Result<&'a mut Self, String> {
        let needed = frame_bytes
            .checked_mul(2)
            .ok_or("shm buffer size overflow")?;
        let grow = slot.as_ref().is_none_or(|p| p.capacity < needed);
        if grow {
            if let Some(old) = slot.take() {
                old.pool.destroy();
            }
            let padded = frame_bytes
                .checked_add(frame_bytes / 4)
                .and_then(|v| v.checked_add(4095))
                .ok_or("shm buffer size overflow")?;
            let half = (padded & !4095).max(512 * 1024);
            let cap = half.checked_mul(2).ok_or("shm buffer size overflow")?;
            let file = create_shm_file(cap)?;
            let pool = shm.create_pool(file.as_fd(), cap as i32, qh, ());
            *slot = Some(Self {
                file,
                pool,
                capacity: cap,
                slot_toggle: false,
            });
        }
        Ok(slot.as_mut().unwrap())
    }

    fn write_and_create_buffer(
        &mut self,
        bytes: &[u8],
        w: i32,
        h: i32,
        qh: &QueueHandle<State>,
    ) -> Result<wl_buffer::WlBuffer, String> {
        use std::io::{Seek, SeekFrom, Write};
        let half = self.capacity / 2;
        let offset = if self.slot_toggle { half } else { 0 };
        self.slot_toggle = !self.slot_toggle;
        self.file
            .seek(SeekFrom::Start(offset as u64))
            .map_err(|e| format!("seek shm: {e}"))?;
        self.file
            .write_all(bytes)
            .map_err(|e| format!("write shm: {e}"))?;
        Ok(self
            .pool
            .create_buffer(offset as i32, w, h, w * 4, wl_shm::Format::Argb8888, qh, ()))
    }
}

impl Drop for ShmPoolCache {
    fn drop(&mut self) {
        self.pool.destroy();
    }
}

/// Runs `app` against `$WAYLAND_DISPLAY` until the compositor closes the window.
pub fn run_app<A: WaylandApp>(app: &mut A, tick_interval: Option<Duration>) -> Result<(), String> {
    let conn = connect_wayland()?;
    let mut queue = conn.new_event_queue::<State>();
    let qh = queue.handle();
    let mut state = State::default();

    let _registry = conn.display().get_registry(&qh, ());
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("roundtrip 1: {e}"))?;
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("roundtrip 2: {e}"))?;

    let comp = state
        .compositor
        .as_ref()
        .ok_or("missing wl_compositor")?
        .clone();
    let wm_base = state.wm_base.as_ref().ok_or("missing xdg_wm_base")?.clone();
    let shm = state.shm.as_ref().ok_or("missing wl_shm")?.clone();
    if let (Some(seat), Some(ddm)) = (state.seat.as_ref(), state.data_device_mgr.as_ref()) {
        state.data_device = Some(ddm.get_data_device(seat, &qh, ()));
    }
    if let (Some(seat), Some(tim)) = (state.seat.as_ref(), state.text_input_mgr.as_ref()) {
        state.text_input = Some(tim.get_text_input(seat, &qh, ()));
    }

    let surface = comp.create_surface(&qh, ());
    let _frac_obj = state
        .fractional_mgr
        .as_ref()
        .map(|mgr| mgr.get_fractional_scale(&surface, &qh, ()));
    let viewport = state
        .viewporter
        .as_ref()
        .map(|vp| vp.get_viewport(&surface, &qh, ()));
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_app_id(app.app_id().to_owned());
    toplevel.set_title(app.title().to_owned());
    surface.commit();

    while !state.configured && !state.close_requested {
        queue
            .blocking_dispatch(&mut state)
            .map_err(|e| format!("wait configure: {e}"))?;
    }

    let hidpi = app.wants_hidpi();
    let effective_scale = |st: &State| -> i32 {
        if !hidpi {
            return 1;
        }
        if let Some(s120) = st.preferred_scale_120 {
            ((s120 as f32) / 120.0).ceil().clamp(1.0, 4.0) as i32
        } else {
            st.output_scale.clamp(1, 4)
        }
    };
    let mut last_scale = effective_scale(&state);
    let mut last_output_mode = state.output_mode;
    if last_output_mode.0 > 0 && last_output_mode.1 > 0 {
        app.on_output_mode(last_output_mode.0, last_output_mode.1, last_output_mode.2);
    }
    if hidpi {
        app.on_scale_changed(last_scale);
        if viewport.is_none() {
            surface.set_buffer_scale(last_scale);
        }
    }
    let mut canvas = Canvas::new(
        (state.pending_size.0.max(64) * last_scale as u32) as usize,
        (state.pending_size.1.max(64) * last_scale as u32) as usize,
        PixelFormat::Argb8888,
    );
    let mut dirty = true;
    let mut last_rendered_size: (u32, u32) = (0, 0);
    let mut last_title = app.title().to_owned();
    let mut last_tick = std::time::Instant::now();
    let mut shm_pool: Option<ShmPoolCache> = None;

    while !state.close_requested {
        for released in state.released_buffers.drain(..) {
            released.destroy();
        }
        if let Some(new_title) = app.dynamic_title() {
            if new_title != last_title {
                last_title = new_title.to_owned();
                toplevel.set_title(last_title.clone());
            }
        }
        if state.output_mode != last_output_mode
            && state.output_mode.0 > 0
            && state.output_mode.1 > 0
        {
            last_output_mode = state.output_mode;
            app.on_output_mode(last_output_mode.0, last_output_mode.1, last_output_mode.2);
            dirty = true;
        }
        let cur_scale = effective_scale(&state);
        if cur_scale != last_scale {
            last_scale = cur_scale;
            app.on_scale_changed(last_scale);
            if viewport.is_none() {
                surface.set_buffer_scale(last_scale);
            }
            dirty = true;
        }
        if state.frame_pending {
            if let Some(sent) = state.frame_sent_at {
                if sent.elapsed() > Duration::from_millis(250) {
                    state.frame_pending = false;
                    state.frame_sent_at = None;
                }
            }
        }
        if dirty && !state.frame_pending {
            let lw = state.pending_size.0.max(64) as usize;
            let lh = state.pending_size.1.max(64) as usize;
            let bw = lw * last_scale as usize;
            let bh = lh * last_scale as usize;
            if let Some(ref vp) = viewport {
                vp.set_destination(lw as i32, lh as i32);
                surface.set_buffer_scale(1);
            }
            if canvas.width() != bw || canvas.height() != bh {
                canvas = Canvas::new(bw, bh, PixelFormat::Argb8888);
            }
            app.render(&mut canvas);
            let bytes = canvas.as_bytes();
            let pool = ShmPoolCache::ensure(&mut shm_pool, &shm, &qh, bytes.len())?;
            let buf = pool.write_and_create_buffer(bytes, bw as i32, bh as i32, &qh)?;
            surface.attach(Some(&buf), 0, 0);
            if let Some(rects) = app.take_damage_rects() {
                if rects.is_empty() {
                    surface.damage_buffer(0, 0, bw as i32, bh as i32);
                } else {
                    for r in rects {
                        let dx = (r.x * last_scale).clamp(0, bw as i32);
                        let dy = (r.y * last_scale).clamp(0, bh as i32);
                        let dw = (r.width as i32 * last_scale).min(bw as i32 - dx).max(0);
                        let dh = (r.height as i32 * last_scale).min(bh as i32 - dy).max(0);
                        if dw > 0 && dh > 0 {
                            surface.damage_buffer(dx, dy, dw, dh);
                        }
                    }
                }
            } else {
                surface.damage_buffer(0, 0, bw as i32, bh as i32);
            }
            let _cb = surface.frame(&qh, ());
            state.frame_pending = true;
            state.frame_sent_at = Some(Instant::now());
            surface.commit();
            let _ = conn.flush();
            last_rendered_size = (lw as u32, lh as u32);
            dirty = false;
        }

        // Flush outgoing clipboard selection writes to `wl_data_device`.
        if let Some(clip_text) = app.take_clipboard_write() {
            if let (Some(ddm), Some(dd)) =
                (state.data_device_mgr.as_ref(), state.data_device.as_ref())
            {
                if let Some((old_src, _)) = state.active_data_source.take() {
                    old_src.destroy();
                }
                let src = ddm.create_data_source(&qh, ());
                src.offer("text/plain;charset=utf-8".into());
                src.offer("text/plain".into());
                dd.set_selection(Some(&src), state.last_seat_serial);
                state.active_data_source = Some((src, clip_text));
                let _ = conn.flush();
            }
        }

        // Sync `zwp_text_input_v3` enable/disable and caret rect.
        if let Some((enabled, cursor_rect)) = app.ime_request() {
            if let Some(ti) = state.text_input.as_ref() {
                if enabled {
                    ti.enable();
                    if let Some(r) = cursor_rect {
                        ti.set_cursor_rectangle(r.x, r.y, r.width as i32, r.height as i32);
                    }
                } else {
                    ti.disable();
                }
                ti.commit();
                let _ = conn.flush();
            }
        }

        // Deliver incoming Wayland clipboard text read on background pipe thread.
        if let Ok(mut slot) = state.clipboard_inbox.try_lock() {
            if let Some(text) = slot.take() {
                drop(slot);
                app.on_clipboard_text(text);
                dirty = true;
            }
        }

        // Deliver buffered `zwp_text_input_v3` IME events.
        for ime in state.ime_events.drain(..) {
            match ime {
                PendingIme::Preedit(t, cb, ce) => app.on_ime_preedit(t, cb, ce),
                PendingIme::Commit(t) => app.on_ime_commit(t),
                PendingIme::DeleteSurrounding(b, a) => app.on_ime_delete_surrounding(b, a),
            }
            dirty = true;
        }

        let _ = queue.dispatch_pending(&mut state);
        if let Some(guard) = conn.prepare_read() {
            let _ = guard.read();
            let _ = queue.dispatch_pending(&mut state);
        }
        if let Some((sh, ct, al, me)) = state.pending_modifiers.take() {
            app.on_modifiers(sh, ct, al, me);
        }

        // Coalesce queued Resize events so rapid edge drags only re-render the latest size once.
        let mut latest_resize: Option<(u32, u32)> = None;
        for ev in state.pending_events.drain(..) {
            if matches!(ev, AppEvent::CloseRequested) {
                state.close_requested = true;
                break;
            }
            if let AppEvent::Resize { width, height } = ev {
                latest_resize = Some((width, height));
                continue;
            }
            if app.on_event(ev) {
                dirty = true;
            }
        }
        if let Some((width, height)) = latest_resize {
            if app.on_event(AppEvent::Resize { width, height })
                || (width.max(64), height.max(64)) != last_rendered_size
            {
                dirty = true;
            }
        }
        if let Some(interval) = tick_interval {
            if last_tick.elapsed() >= interval {
                last_tick = std::time::Instant::now();
                if app.on_event(AppEvent::Tick) {
                    dirty = true;
                }
            }
        }
        if !dirty && !state.close_requested {
            std::thread::sleep(Duration::from_millis(16));
        }
    }
    Ok(())
}
