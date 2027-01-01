// SPDX-License-Identifier: MIT OR Apache-2.0
//! Multi-window Wayland SHM client host managing N independent `xdg_toplevel`
//! surfaces simultaneously over a single compositor connection.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::io::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dl_core::{scale_120_damage_rect, scale_120_to_phys_u32, Rect};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface, wl_touch,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::canvas::{Canvas, PixelFormat};
use crate::wayland_app::AppEvent;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DndAction {
    #[default]
    Copy,
    Move,
    Link,
    None,
}

impl DndAction {
    pub fn to_wl(self) -> wl_data_device_manager::DndAction {
        match self {
            Self::Copy => wl_data_device_manager::DndAction::Copy,
            Self::Move => wl_data_device_manager::DndAction::Move,
            Self::Link => wl_data_device_manager::DndAction::Ask,
            Self::None => wl_data_device_manager::DndAction::None,
        }
    }

    pub fn from_wl(mask: wl_data_device_manager::DndAction) -> Self {
        if mask.contains(wl_data_device_manager::DndAction::Move) {
            Self::Move
        } else if mask.contains(wl_data_device_manager::DndAction::Copy) {
            Self::Copy
        } else if mask.contains(wl_data_device_manager::DndAction::Ask) {
            Self::Link
        } else {
            Self::None
        }
    }
}

/// Selects the highest-priority offered MIME type accepted by the target.
pub fn choose_preferred_mime(offered: &[String], accepted: &[&str]) -> Option<String> {
    for want in accepted {
        if let Some(m) = offered.iter().find(|o| o.as_str() == *want) {
            return Some(m.clone());
        }
    }
    None
}

pub struct OutgoingDrag {
    pub mime_types: Vec<String>,
    pub payload: Vec<u8>,
    pub action: DndAction,
}

impl OutgoingDrag {
    pub fn new(mime_type: impl Into<String>, payload: Vec<u8>, action: DndAction) -> Self {
        Self {
            mime_types: vec![mime_type.into()],
            payload,
            action,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragDropEvent {
    Enter {
        x: i32,
        y: i32,
        mime_types: Vec<String>,
    },
    Motion {
        x: i32,
        y: i32,
    },
    Leave,
    Drop {
        x: i32,
        y: i32,
        mime_type: String,
        payload: Vec<u8>,
    },
}

pub struct WindowDescriptor {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub initial_size: (u32, u32),
}

pub trait MultiWindowApp {
    fn sync_windows(&mut self) -> Vec<WindowDescriptor>;
    fn on_window_event(&mut self, window_id: u64, event: AppEvent) -> bool;
    fn on_window_scale(&mut self, window_id: u64, scale: i32);
    /// Delivered when compositor reports exact fractional scale in 1/120th units
    /// (`120 = 1.0x`, `150 = 1.25x`, `180 = 1.5x`, `240 = 2.0x`, etc.).
    /// Defaults to rounded integer `on_window_scale` for legacy hosts.
    fn on_window_scale_120(&mut self, window_id: u64, scale_120: u32) {
        let rounded = ((scale_120.clamp(60, 480) as f32 / 120.0)
            .round()
            .clamp(1.0, 4.0)) as i32;
        self.on_window_scale(window_id, rounded);
    }
    /// Delivered when compositor negotiates server-side (`true`) vs client-side (`false`)
    /// window decorations via `xdg-decoration-unstable-v1`.
    fn on_window_decoration_mode(&mut self, _window_id: u64, _server_side: bool) {}
    fn on_modifiers(&mut self, shift: bool, ctrl: bool, alt: bool, meta: bool);
    fn window_title(&self, window_id: u64) -> Option<String>;
    fn render_window(&mut self, window_id: u64, canvas: &mut Canvas) -> Vec<Rect>;
    fn is_window_dirty(&self, window_id: u64) -> bool;
    fn should_quit(&self) -> bool;
    /// Optional UTF-8 text to publish to the Wayland clipboard (`wl_data_device`).
    fn take_clipboard_write(&mut self) -> Option<String> {
        None
    }
    /// Delivered when the Wayland compositor publishes a new clipboard selection.
    fn on_clipboard_text(&mut self, _text: String) {}
    /// Delivered when `zwp_text_input_v3` finishes a preedit update for `window_id`.
    fn on_ime_preedit(
        &mut self,
        _window_id: u64,
        _text: String,
        _cursor_begin: i32,
        _cursor_end: i32,
    ) {
    }
    /// Delivered when `zwp_text_input_v3` commits UTF-8 text for `window_id`.
    fn on_ime_commit(&mut self, _window_id: u64, _text: String) {}
    /// Delivered when `zwp_text_input_v3` deletes surrounding text for `window_id`.
    fn on_ime_delete_surrounding(&mut self, _window_id: u64, _before: u32, _after: u32) {}
    /// Returns `Some((enabled, cursor_rect))` for the focused window to sync `zwp_text_input_v3`.
    fn ime_request(&mut self, _window_id: u64) -> Option<(bool, Option<Rect>)> {
        None
    }
    /// Optional outgoing cross-app drag-and-drop initiation via `wl_data_device.start_drag`.
    fn take_drag_start(&mut self) -> Option<OutgoingDrag> {
        None
    }
    /// Delivered for incoming Wayland drag-and-drop offers targeting `window_id`.
    fn on_drag_drop(&mut self, _window_id: u64, _event: DragDropEvent) {}
}

enum PendingIme {
    Preedit(String, i32, i32),
    Commit(String),
    DeleteSurrounding(u32, u32),
}

struct NativePool {
    file: std::fs::File,
    pool: wl_shm_pool::WlShmPool,
    capacity: usize,
    toggle: bool,
}

impl NativePool {
    fn ensure<'a>(
        slot: &'a mut Option<Self>,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<MultiState>,
        frame_bytes: usize,
    ) -> Result<&'a mut Self, String> {
        let needed = frame_bytes.checked_mul(2).ok_or("shm overflow")?;
        if slot.as_ref().is_none_or(|p| p.capacity < needed) {
            if let Some(old) = slot.take() {
                old.pool.destroy();
            }
            let half = ((frame_bytes + frame_bytes / 4 + 4095) & !4095).max(512 * 1024);
            let cap = half * 2;
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("dl_mw_shm_{}_{nanos}", std::process::id()));
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&path);
            file.set_len(cap as u64).map_err(|e| e.to_string())?;
            let pool = shm.create_pool(file.as_fd(), cap as i32, qh, ());
            *slot = Some(Self {
                file,
                pool,
                capacity: cap,
                toggle: false,
            });
        }
        Ok(slot.as_mut().unwrap())
    }

    fn write_buffer(
        &mut self,
        bytes: &[u8],
        w: i32,
        h: i32,
        qh: &QueueHandle<MultiState>,
    ) -> Result<wl_buffer::WlBuffer, String> {
        let off = if self.toggle { self.capacity / 2 } else { 0 };
        self.toggle = !self.toggle;
        self.file
            .seek(SeekFrom::Start(off as u64))
            .map_err(|e| e.to_string())?;
        self.file.write_all(bytes).map_err(|e| e.to_string())?;
        Ok(self
            .pool
            .create_buffer(off as i32, w, h, w * 4, wl_shm::Format::Argb8888, qh, ()))
    }
}

impl Drop for NativePool {
    fn drop(&mut self) {
        self.pool.destroy();
    }
}

struct NativeWindow {
    id: u64,
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    viewport: Option<wp_viewport::WpViewport>,
    _frac: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
    pool: Option<NativePool>,
    canvas: Canvas,
    size: (u32, u32),
    /// Authoritative effective scale in 1/120th units (`120 = 1.0x`, `180 = 1.5x`, `240 = 2.0x`).
    scale_120: u32,
    configured: bool,
    frame_pending: bool,
    frame_sent_at: Option<Instant>,
    last_title: String,
    dirty: bool,
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        if let Some(d) = self.decoration.take() {
            d.destroy();
        }
        if let Some(vp) = self.viewport.take() {
            vp.destroy();
        }
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }
}

type DragOfferState = (wl_data_offer::WlDataOffer, u64, (i32, i32), Vec<String>);
type DragDropPayload = (u64, i32, i32, String, Vec<u8>);

struct MultiState {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    fractional_mgr: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    decoration_mgr: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    touch: Option<wl_touch::WlTouch>,
    output_scale_120: u32,
    surface_to_win: HashMap<u32, u64>,
    windows: HashMap<u64, NativeWindow>,
    pointer_focus: Option<u64>,
    keyboard_focus: Option<u64>,
    touch_focus: Option<u64>,
    /// Per-slot active touch target window IDs so multitouch never cross-routes.
    touch_contacts: HashMap<i32, u64>,
    pointer_pos: (i32, i32),
    events: Vec<(u64, AppEvent)>,
    pending_mods: Option<(bool, bool, bool, bool)>,
    released_buffers: Vec<wl_buffer::WlBuffer>,
    pending_sizes: HashMap<u64, (u32, u32)>,
    pending_scales: HashMap<u64, u32>,
    pending_decorations: HashMap<u64, bool>,
    data_device_mgr: Option<wl_data_device_manager::WlDataDeviceManager>,
    data_device: Option<wl_data_device::WlDataDevice>,
    active_data_source: Option<(wl_data_source::WlDataSource, String)>,
    active_drag_source: Option<(wl_data_source::WlDataSource, Vec<u8>)>,
    drag_offer: Option<DragOfferState>,
    drag_events: Vec<(u64, DragDropEvent)>,
    drag_inbox: Arc<Mutex<Option<DragDropPayload>>>,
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

impl Default for MultiState {
    fn default() -> Self {
        Self {
            compositor: None,
            shm: None,
            wm_base: None,
            seat: None,
            fractional_mgr: None,
            viewporter: None,
            decoration_mgr: None,
            pointer: None,
            keyboard: None,
            touch: None,
            output_scale_120: 120,
            surface_to_win: HashMap::new(),
            windows: HashMap::new(),
            pointer_focus: None,
            keyboard_focus: None,
            touch_focus: None,
            touch_contacts: HashMap::new(),
            pointer_pos: (0, 0),
            events: Vec::new(),
            pending_mods: None,
            released_buffers: Vec::new(),
            pending_sizes: HashMap::new(),
            pending_scales: HashMap::new(),
            pending_decorations: HashMap::new(),
            data_device_mgr: None,
            data_device: None,
            active_data_source: None,
            active_drag_source: None,
            drag_offer: None,
            drag_events: Vec::new(),
            drag_inbox: Arc::new(Mutex::new(None)),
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

impl Dispatch<wl_registry::WlRegistry, ()> for MultiState {
    fn event(
        st: &mut Self,
        reg: &wl_registry::WlRegistry,
        ev: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = ev
        {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(reg.bind(name, version.min(5), qh, ())),
                "wl_shm" => st.shm = Some(reg.bind(name, version.min(1), qh, ())),
                "xdg_wm_base" => st.wm_base = Some(reg.bind(name, version.min(3), qh, ())),
                "wl_seat" => st.seat = Some(reg.bind(name, version.min(7), qh, ())),
                "wl_output" => {
                    let _: wl_output::WlOutput = reg.bind(name, version.min(4), qh, ());
                }
                "wp_fractional_scale_manager_v1" => {
                    st.fractional_mgr = Some(reg.bind(name, version.min(1), qh, ()))
                }
                "wp_viewporter" => st.viewporter = Some(reg.bind(name, version.min(1), qh, ())),
                "zxdg_decoration_manager_v1" => {
                    st.decoration_mgr = Some(reg.bind(name, version.min(1), qh, ()))
                }
                "wl_data_device_manager" => {
                    st.data_device_mgr = Some(reg.bind(name, version.min(3), qh, ()))
                }
                "zwp_text_input_manager_v3" => {
                    st.text_input_mgr = Some(reg.bind(name, version.min(1), qh, ()))
                }
                _ => {}
            }
        }
    }
}
impl Dispatch<wl_output::WlOutput, ()> for MultiState {
    fn event(
        st: &mut Self,
        _: &wl_output::WlOutput,
        ev: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Scale { factor } = ev {
            st.output_scale_120 = (factor.clamp(1, 4) as u32) * 120;
        }
    }
}
impl Dispatch<wl_compositor::WlCompositor, ()> for MultiState {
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
impl Dispatch<wl_surface::WlSurface, ()> for MultiState {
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
impl Dispatch<wl_shm::WlShm, ()> for MultiState {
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
impl Dispatch<wl_shm_pool::WlShmPool, ()> for MultiState {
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
impl Dispatch<wl_buffer::WlBuffer, ()> for MultiState {
    fn event(
        st: &mut Self,
        b: &wl_buffer::WlBuffer,
        ev: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(ev, wl_buffer::Event::Release) {
            st.released_buffers.push(b.clone());
        }
    }
}
impl Dispatch<wl_callback::WlCallback, u64> for MultiState {
    fn event(
        st: &mut Self,
        _: &wl_callback::WlCallback,
        ev: wl_callback::Event,
        wid: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(ev, wl_callback::Event::Done { .. }) {
            if let Some(w) = st.windows.get_mut(wid) {
                w.frame_pending = false;
                w.frame_sent_at = None;
            }
        }
    }
}
impl Dispatch<wp_viewporter::WpViewporter, ()> for MultiState {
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
impl Dispatch<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, ()> for MultiState {
    fn event(
        _: &mut Self,
        _: &zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
        _: zxdg_decoration_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, u64> for MultiState {
    fn event(
        st: &mut Self,
        _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        ev: zxdg_toplevel_decoration_v1::Event,
        wid: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = ev {
            let ssd = matches!(
                mode,
                WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide)
            );
            st.pending_decorations.insert(*wid, ssd);
        }
    }
}
impl Dispatch<wp_viewport::WpViewport, ()> for MultiState {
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
impl Dispatch<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, ()> for MultiState {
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
impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, u64> for MultiState {
    fn event(
        st: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        ev: wp_fractional_scale_v1::Event,
        wid: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = ev {
            st.pending_scales.insert(*wid, scale.clamp(60, 480));
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for MultiState {
    fn event(
        _: &mut Self,
        wm: &xdg_wm_base::XdgWmBase,
        ev: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = ev {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, u64> for MultiState {
    fn event(
        st: &mut Self,
        xs: &xdg_surface::XdgSurface,
        ev: xdg_surface::Event,
        wid: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = ev {
            xs.ack_configure(serial);
            if let Some(w) = st.windows.get_mut(wid) {
                w.configured = true;
                let sz = st.pending_sizes.remove(wid).unwrap_or(w.size);
                w.size = sz;
                w.dirty = true;
                st.events.push((
                    *wid,
                    AppEvent::Resize {
                        width: sz.0,
                        height: sz.1,
                    },
                ));
            }
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, u64> for MultiState {
    fn event(
        st: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        ev: xdg_toplevel::Event,
        wid: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                st.pending_sizes.insert(*wid, (width as u32, height as u32));
            }
            xdg_toplevel::Event::Close => {
                st.events.push((*wid, AppEvent::CloseRequested));
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for MultiState {
    fn event(
        st: &mut Self,
        seat: &wl_seat::WlSeat,
        ev: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = ev
        {
            if caps.contains(wl_seat::Capability::Pointer) && st.pointer.is_none() {
                st.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) && st.keyboard.is_none() {
                st.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Touch) && st.touch.is_none() {
                st.touch = Some(seat.get_touch(qh, ()));
            }
        }
    }
}
impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for MultiState {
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
impl Dispatch<wl_data_source::WlDataSource, ()> for MultiState {
    fn event(
        st: &mut Self,
        source: &wl_data_source::WlDataSource,
        ev: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_data_source::Event::Send { fd, .. } => {
                let mut file = std::fs::File::from(fd);
                if let Some((ref cur, ref text)) = st.active_data_source {
                    if cur == source {
                        let _ = file.write_all(text.as_bytes());
                        return;
                    }
                }
                if let Some((ref cur, ref bytes)) = st.active_drag_source {
                    if cur == source {
                        let _ = file.write_all(bytes);
                    }
                }
            }
            wl_data_source::Event::DndDropPerformed => {
                // Keep active_drag_source alive until DndFinished / Cancelled so the
                // receiver pipe finishes reading without racing against source destruction.
            }
            wl_data_source::Event::DndFinished | wl_data_source::Event::Cancelled => {
                if st
                    .active_data_source
                    .as_ref()
                    .is_some_and(|(s, _)| s == source)
                {
                    st.active_data_source = None;
                    source.destroy();
                } else if st
                    .active_drag_source
                    .as_ref()
                    .is_some_and(|(s, _)| s == source)
                {
                    st.active_drag_source = None;
                    source.destroy();
                }
            }
            wl_data_source::Event::Action { .. } => {}
            _ => {}
        }
    }
}
impl Dispatch<wl_data_offer::WlDataOffer, ()> for MultiState {
    fn event(
        st: &mut Self,
        offer: &wl_data_offer::WlDataOffer,
        ev: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = ev {
            st.offer_mimes
                .entry(offer.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}
impl Dispatch<wl_data_device::WlDataDevice, ()> for MultiState {
    fn event(
        st: &mut Self,
        _: &wl_data_device::WlDataDevice,
        ev: wl_data_device::Event,
        _: &(),
        conn: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_data_device::Event::Selection { id } => {
                let Some(offer) = id else {
                    st.offer_mimes.clear();
                    return;
                };
                let oid = offer.id().protocol_id();
                let chosen = st.offer_mimes.remove(&oid).and_then(|mimes| {
                    mimes
                        .iter()
                        .find(|m| m.as_str() == "text/plain;charset=utf-8")
                        .or_else(|| mimes.iter().find(|m| m.as_str() == "text/plain"))
                        .cloned()
                });
                st.offer_mimes.clear();
                let Some(mime) = chosen else {
                    offer.destroy();
                    return;
                };
                if let Ok((reader, writer)) = UnixStream::pair() {
                    offer.receive(mime, writer.as_fd());
                    let _ = conn.flush();
                    drop(writer);
                    let inbox = Arc::clone(&st.clipboard_inbox);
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
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                if let Some((old_offer, old_wid, _, _)) = st.drag_offer.take() {
                    st.drag_events.push((old_wid, DragDropEvent::Leave));
                    old_offer.destroy();
                }
                if let (Some(offer), Some(&wid)) =
                    (id, st.surface_to_win.get(&surface.id().protocol_id()))
                {
                    let oid = offer.id().protocol_id();
                    let mimes = st.offer_mimes.remove(&oid).unwrap_or_default();
                    let accepted = choose_preferred_mime(
                        &mimes,
                        &["text/uri-list", "text/plain;charset=utf-8", "text/plain"],
                    );
                    offer.accept(serial, accepted.clone());
                    if offer.version() >= 3 && accepted.is_some() {
                        let mask = wl_data_device_manager::DndAction::Copy
                            | wl_data_device_manager::DndAction::Move
                            | wl_data_device_manager::DndAction::Ask;
                        offer.set_actions(mask, wl_data_device_manager::DndAction::Copy);
                    }
                    let pos = (x as i32, y as i32);
                    st.drag_events.push((
                        wid,
                        DragDropEvent::Enter {
                            x: pos.0,
                            y: pos.1,
                            mime_types: mimes.clone(),
                        },
                    ));
                    st.drag_offer = Some((offer, wid, pos, mimes));
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some((_, wid, ref mut pos, _)) = st.drag_offer {
                    *pos = (x as i32, y as i32);
                    st.drag_events
                        .push((wid, DragDropEvent::Motion { x: pos.0, y: pos.1 }));
                }
            }
            wl_data_device::Event::Leave => {
                if let Some((offer, wid, _, _)) = st.drag_offer.take() {
                    st.drag_events.push((wid, DragDropEvent::Leave));
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                if let Some((offer, wid, (x, y), mimes)) = st.drag_offer.take() {
                    let mime = choose_preferred_mime(
                        &mimes,
                        &["text/uri-list", "text/plain;charset=utf-8", "text/plain"],
                    );
                    if let Some(m) = mime {
                        if let Ok((reader, writer)) = UnixStream::pair() {
                            offer.receive(m.clone(), writer.as_fd());
                            let _ = conn.flush();
                            drop(writer);
                            let inbox = Arc::clone(&st.drag_inbox);
                            let _ = std::thread::spawn(move || {
                                let mut buf = Vec::new();
                                let _ = reader.take(2 * 1024 * 1024).read_to_end(&mut buf);
                                if let Ok(mut slot) = inbox.lock() {
                                    *slot = Some((wid, x, y, m, buf));
                                }
                            });
                        }
                    }
                    offer.finish();
                    offer.destroy();
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for MultiState {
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
impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for MultiState {
    fn event(
        st: &mut Self,
        _: &zwp_text_input_v3::ZwpTextInputV3,
        ev: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwp_text_input_v3::Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                st.ime_pending_preedit = Some((text.unwrap_or_default(), cursor_begin, cursor_end));
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                st.ime_pending_commit = text;
            }
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                st.ime_pending_delete = Some((before_length, after_length));
            }
            zwp_text_input_v3::Event::Done { .. } => {
                if let Some((b, a)) = st.ime_pending_delete.take() {
                    st.ime_events.push(PendingIme::DeleteSurrounding(b, a));
                }
                if let Some(txt) = st.ime_pending_commit.take() {
                    st.ime_events.push(PendingIme::Commit(txt));
                }
                if let Some((txt, cb, ce)) = st.ime_pending_preedit.take() {
                    st.ime_events.push(PendingIme::Preedit(txt, cb, ce));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for MultiState {
    fn event(
        st: &mut Self,
        _: &wl_pointer::WlPointer,
        ev: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                st.pointer_focus = st.surface_to_win.get(&surface.id().protocol_id()).copied();
                st.pointer_pos = (surface_x as i32, surface_y as i32);
                if let Some(wid) = st.pointer_focus {
                    st.events.push((
                        wid,
                        AppEvent::PointerMove {
                            x: st.pointer_pos.0,
                            y: st.pointer_pos.1,
                        },
                    ));
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                st.pointer_pos = (surface_x as i32, surface_y as i32);
                if let Some(wid) = st.pointer_focus {
                    st.events.push((
                        wid,
                        AppEvent::PointerMove {
                            x: st.pointer_pos.0,
                            y: st.pointer_pos.1,
                        },
                    ));
                }
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(bs),
                ..
            } => {
                st.last_seat_serial = serial;
                if let Some(wid) = st.pointer_focus {
                    let (x, y) = st.pointer_pos;
                    st.events.push((
                        wid,
                        if bs == wl_pointer::ButtonState::Pressed {
                            AppEvent::PointerDown { x, y, button }
                        } else {
                            AppEvent::PointerUp { x, y, button }
                        },
                    ));
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                if let Some(wid) = st.pointer_focus {
                    st.events.push((wid, AppEvent::Scroll { dy: value }));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for MultiState {
    fn event(
        st: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        ev: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_keyboard::Event::Enter { surface, .. } => {
                st.keyboard_focus = st.surface_to_win.get(&surface.id().protocol_id()).copied();
            }
            wl_keyboard::Event::Key {
                serial,
                key,
                state: WEnum::Value(ks),
                ..
            } => {
                st.last_seat_serial = serial;
                if let Some(wid) = st.keyboard_focus {
                    st.events.push((
                        wid,
                        AppEvent::Key {
                            keycode: key,
                            pressed: ks == wl_keyboard::KeyState::Pressed,
                        },
                    ));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                ..
            } => {
                let m = mods_depressed | mods_latched;
                st.pending_mods = Some(((m & 1) != 0, (m & 4) != 0, (m & 8) != 0, (m & 64) != 0));
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_touch::WlTouch, ()> for MultiState {
    fn event(
        st: &mut Self,
        _: &wl_touch::WlTouch,
        ev: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_touch::Event::Down {
                serial,
                surface,
                id,
                x,
                y,
                ..
            } => {
                st.last_seat_serial = serial;
                if let Some(&wid) = st.surface_to_win.get(&surface.id().protocol_id()) {
                    st.touch_focus = Some(wid);
                    st.touch_contacts.insert(id, wid);
                    st.events.push((
                        wid,
                        AppEvent::TouchDown {
                            slot: id,
                            x: x as i32,
                            y: y as i32,
                        },
                    ));
                }
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                if let Some(&wid) = st.touch_contacts.get(&id).or(st.touch_focus.as_ref()) {
                    st.events.push((
                        wid,
                        AppEvent::TouchMotion {
                            slot: id,
                            x: x as i32,
                            y: y as i32,
                        },
                    ));
                }
            }
            wl_touch::Event::Up { id, .. } => {
                if let Some(wid) = st.touch_contacts.remove(&id).or(st.touch_focus) {
                    st.events.push((wid, AppEvent::TouchUp { slot: id }));
                }
                if st.touch_contacts.is_empty() {
                    st.touch_focus = None;
                }
            }
            wl_touch::Event::Cancel => {
                let active: Vec<(i32, u64)> = st.touch_contacts.drain().collect();
                if active.is_empty() {
                    if let Some(wid) = st.touch_focus.take() {
                        st.events.push((wid, AppEvent::TouchCancel { slot: None }));
                    }
                } else {
                    st.touch_focus = None;
                    for (slot, wid) in active {
                        st.events
                            .push((wid, AppEvent::TouchCancel { slot: Some(slot) }));
                    }
                }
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

/// Hosts one or more live `xdg_toplevel` windows cooperatively until `app.should_quit()`.
pub fn run_windows<A: MultiWindowApp>(
    app: &mut A,
    tick_interval: Option<Duration>,
) -> Result<(), String> {
    let conn = connect_wayland()?;
    let mut queue = conn.new_event_queue::<MultiState>();
    let qh = queue.handle();
    let mut st = MultiState::default();

    let _reg = conn.display().get_registry(&qh, ());
    queue
        .roundtrip(&mut st)
        .map_err(|e| format!("roundtrip 1: {e}"))?;
    queue
        .roundtrip(&mut st)
        .map_err(|e| format!("roundtrip 2: {e}"))?;
    let comp = st
        .compositor
        .as_ref()
        .ok_or("missing wl_compositor")?
        .clone();
    let wm_base = st.wm_base.as_ref().ok_or("missing xdg_wm_base")?.clone();
    let shm = st.shm.as_ref().ok_or("missing wl_shm")?.clone();
    if let (Some(seat), Some(ddm)) = (st.seat.as_ref(), st.data_device_mgr.as_ref()) {
        st.data_device = Some(ddm.get_data_device(seat, &qh, ()));
    }
    if let (Some(seat), Some(tim)) = (st.seat.as_ref(), st.text_input_mgr.as_ref()) {
        st.text_input = Some(tim.get_text_input(seat, &qh, ()));
    }
    let mut last_tick = Instant::now();

    while !app.should_quit() {
        for b in st.released_buffers.drain(..) {
            b.destroy();
        }

        // Synchronize native Wayland windows with live AppRuntime windows.
        let desired = app.sync_windows();
        let desired_ids: std::collections::HashSet<u64> = desired.iter().map(|d| d.id).collect();
        let to_remove: Vec<u64> = st
            .windows
            .keys()
            .copied()
            .filter(|id| !desired_ids.contains(id))
            .collect();
        for rid in to_remove {
            if let Some(nw) = st.windows.remove(&rid) {
                st.surface_to_win.remove(&nw.surface.id().protocol_id());
            }
        }
        for desc in desired {
            if !st.windows.contains_key(&desc.id) {
                let surface = comp.create_surface(&qh, ());
                let sid = surface.id().protocol_id();
                let frac = st
                    .fractional_mgr
                    .as_ref()
                    .map(|m| m.get_fractional_scale(&surface, &qh, desc.id));
                let viewport = st
                    .viewporter
                    .as_ref()
                    .map(|v| v.get_viewport(&surface, &qh, ()));
                let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, desc.id);
                let toplevel = xdg_surface.get_toplevel(&qh, desc.id);
                let decoration = st.decoration_mgr.as_ref().map(|dm| {
                    let dec = dm.get_toplevel_decoration(&toplevel, &qh, desc.id);
                    dec.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
                    dec
                });
                toplevel.set_app_id(desc.app_id);
                toplevel.set_title(desc.title.clone());
                surface.commit();
                let sz = (desc.initial_size.0.max(64), desc.initial_size.1.max(64));
                let has_viewport = viewport.is_some();
                let sc_120 = if has_viewport {
                    st.output_scale_120
                } else {
                    (((st.output_scale_120 as f32) / 120.0)
                        .ceil()
                        .clamp(1.0, 4.0) as u32)
                        * 120
                };
                let bw = scale_120_to_phys_u32(sz.0, sc_120) as usize;
                let bh = scale_120_to_phys_u32(sz.1, sc_120) as usize;
                st.surface_to_win.insert(sid, desc.id);
                st.windows.insert(
                    desc.id,
                    NativeWindow {
                        id: desc.id,
                        surface,
                        xdg_surface,
                        toplevel,
                        viewport,
                        _frac: frac,
                        decoration,
                        pool: None,
                        canvas: Canvas::new(bw, bh, PixelFormat::Argb8888),
                        size: sz,
                        scale_120: sc_120,
                        configured: false,
                        frame_pending: false,
                        frame_sent_at: None,
                        last_title: desc.title,
                        dirty: true,
                    },
                );
            }
        }

        // Propagate scale updates and render any dirty configured windows.
        let ids: Vec<u64> = st.windows.keys().copied().collect();
        for wid in ids {
            if let Some(ssd) = st.pending_decorations.remove(&wid) {
                app.on_window_decoration_mode(wid, ssd);
                if let Some(w) = st.windows.get_mut(&wid) {
                    w.dirty = true;
                }
            }
            if let Some(raw_sc_120) = st.pending_scales.remove(&wid) {
                if let Some(w) = st.windows.get_mut(&wid) {
                    // When wp_viewporter is unavailable, fall back honestly to integer buffer_scale
                    // so the client's canvas pixels and compositor buffer scale stay strictly equal.
                    let eff_sc_120 = if w.viewport.is_some() {
                        raw_sc_120.clamp(60, 480)
                    } else {
                        (((raw_sc_120.clamp(60, 480) as f32) / 120.0)
                            .ceil()
                            .clamp(1.0, 4.0) as u32)
                            * 120
                    };
                    if w.scale_120 != eff_sc_120 {
                        w.scale_120 = eff_sc_120;
                        w.dirty = true;
                        app.on_window_scale_120(wid, eff_sc_120);
                    }
                }
            }
            if let Some(title) = app.window_title(wid) {
                if let Some(w) = st.windows.get_mut(&wid) {
                    if w.last_title != title {
                        w.last_title = title.clone();
                        w.toplevel.set_title(title);
                    }
                }
            }
            let Some(w) = st.windows.get_mut(&wid) else {
                continue;
            };
            if w.frame_pending
                && w.frame_sent_at
                    .is_some_and(|t| t.elapsed() > Duration::from_millis(250))
            {
                w.frame_pending = false;
                w.frame_sent_at = None;
            }
            if w.configured && (w.dirty || app.is_window_dirty(wid)) && !w.frame_pending {
                let lw = w.size.0.max(64);
                let lh = w.size.1.max(64);
                let eff_sc_120 = if w.viewport.is_some() {
                    w.scale_120
                } else {
                    (((w.scale_120 as f32) / 120.0).ceil().clamp(1.0, 4.0) as u32) * 120
                };
                let bw = scale_120_to_phys_u32(lw, eff_sc_120).max(1) as usize;
                let bh = scale_120_to_phys_u32(lh, eff_sc_120).max(1) as usize;
                if let Some(ref vp) = w.viewport {
                    vp.set_destination(lw as i32, lh as i32);
                    w.surface.set_buffer_scale(1);
                } else {
                    let int_scale = ((eff_sc_120 + 60) / 120).clamp(1, 4) as i32;
                    w.surface.set_buffer_scale(int_scale);
                }
                if w.canvas.width() != bw || w.canvas.height() != bh {
                    w.canvas = Canvas::new(bw, bh, PixelFormat::Argb8888);
                }
                let dmg = app.render_window(wid, &mut w.canvas);
                let bytes = w.canvas.as_bytes();
                let pool = NativePool::ensure(&mut w.pool, &shm, &qh, bytes.len())?;
                let buf = pool.write_buffer(bytes, bw as i32, bh as i32, &qh)?;
                w.surface.attach(Some(&buf), 0, 0);
                if dmg.is_empty() {
                    w.surface.damage_buffer(0, 0, bw as i32, bh as i32);
                } else {
                    for r in dmg {
                        let d = scale_120_damage_rect(r, eff_sc_120, bw as u32, bh as u32);
                        if d.width > 0 && d.height > 0 {
                            w.surface
                                .damage_buffer(d.x, d.y, d.width as i32, d.height as i32);
                        }
                    }
                }
                let _cb = w.surface.frame(&qh, w.id);
                w.frame_pending = true;
                w.frame_sent_at = Some(Instant::now());
                w.surface.commit();
                w.dirty = false;
            }
        }
        // Flush outgoing clipboard selection writes to `wl_data_device`.
        if let Some(clip_text) = app.take_clipboard_write() {
            if let (Some(ddm), Some(dd)) = (st.data_device_mgr.as_ref(), st.data_device.as_ref()) {
                if let Some((old_src, _)) = st.active_data_source.take() {
                    old_src.destroy();
                }
                let src = ddm.create_data_source(&qh, ());
                src.offer("text/plain;charset=utf-8".into());
                src.offer("text/plain".into());
                dd.set_selection(Some(&src), st.last_seat_serial);
                st.active_data_source = Some((src, clip_text));
            }
        }

        // Flush outgoing drag-and-drop initiation via `wl_data_device.start_drag`.
        if let Some(drag) = app.take_drag_start() {
            if !drag.mime_types.is_empty() && drag.payload.len() <= 2 * 1024 * 1024 {
                if let (Some(ddm), Some(dd), Some(origin_wid)) = (
                    st.data_device_mgr.as_ref(),
                    st.data_device.as_ref(),
                    st.touch_focus.or(st.pointer_focus).or(st.keyboard_focus),
                ) {
                    if let Some(origin_win) = st.windows.get(&origin_wid) {
                        if let Some((old_src, _)) = st.active_drag_source.take() {
                            old_src.destroy();
                        }
                        let src = ddm.create_data_source(&qh, ());
                        for mt in &drag.mime_types {
                            src.offer(mt.clone());
                        }
                        if src.version() >= 3 && drag.action != DndAction::None {
                            src.set_actions(drag.action.to_wl());
                        }
                        dd.start_drag(Some(&src), &origin_win.surface, None, st.last_seat_serial);
                        st.active_drag_source = Some((src, drag.payload));
                    }
                }
            }
        }

        // Sync `zwp_text_input_v3` enable/disable and caret rect for focused window.
        if let Some(fwid) = st.keyboard_focus {
            if let Some((enabled, cursor_rect)) = app.ime_request(fwid) {
                if let Some(ti) = st.text_input.as_ref() {
                    if enabled {
                        ti.enable();
                        if let Some(r) = cursor_rect {
                            ti.set_cursor_rectangle(r.x, r.y, r.width as i32, r.height as i32);
                        }
                    } else {
                        ti.disable();
                    }
                    ti.commit();
                }
            }
        }

        let _ = conn.flush();

        // Deliver incoming Wayland clipboard text read on background pipe thread.
        if let Ok(mut slot) = st.clipboard_inbox.try_lock() {
            if let Some(text) = slot.take() {
                drop(slot);
                app.on_clipboard_text(text);
                for w in st.windows.values_mut() {
                    w.dirty = true;
                }
            }
        }

        // Deliver incoming Wayland drag-and-drop events and completed drops.
        for (wid, dev) in st.drag_events.drain(..) {
            app.on_drag_drop(wid, dev);
            if let Some(w) = st.windows.get_mut(&wid) {
                w.dirty = true;
            }
        }
        if let Ok(mut slot) = st.drag_inbox.try_lock() {
            if let Some((wid, x, y, mime_type, payload)) = slot.take() {
                drop(slot);
                app.on_drag_drop(
                    wid,
                    DragDropEvent::Drop {
                        x,
                        y,
                        mime_type,
                        payload,
                    },
                );
                if let Some(w) = st.windows.get_mut(&wid) {
                    w.dirty = true;
                }
            }
        }

        // Deliver buffered `zwp_text_input_v3` IME events to focused window.
        if let Some(fwid) = st.keyboard_focus {
            for ime in st.ime_events.drain(..) {
                match ime {
                    PendingIme::Preedit(t, cb, ce) => app.on_ime_preedit(fwid, t, cb, ce),
                    PendingIme::Commit(t) => app.on_ime_commit(fwid, t),
                    PendingIme::DeleteSurrounding(b, a) => {
                        app.on_ime_delete_surrounding(fwid, b, a)
                    }
                }
                if let Some(w) = st.windows.get_mut(&fwid) {
                    w.dirty = true;
                }
            }
        } else {
            st.ime_events.clear();
        }

        let _ = queue.dispatch_pending(&mut st);
        if let Some(guard) = conn.prepare_read() {
            let _ = guard.read();
            let _ = queue.dispatch_pending(&mut st);
        }
        if let Some((sh, ct, al, me)) = st.pending_mods.take() {
            app.on_modifiers(sh, ct, al, me);
        }
        for (wid, ev) in st.events.drain(..) {
            if app.on_window_event(wid, ev) {
                if let Some(w) = st.windows.get_mut(&wid) {
                    w.dirty = true;
                }
            }
        }
        if let Some(interval) = tick_interval {
            if last_tick.elapsed() >= interval {
                last_tick = Instant::now();
                let ids: Vec<u64> = st.windows.keys().copied().collect();
                for wid in ids {
                    if app.on_window_event(wid, AppEvent::Tick) {
                        if let Some(w) = st.windows.get_mut(&wid) {
                            w.dirty = true;
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

#[cfg(test)]
mod dnd_tests {
    use super::*;

    #[test]
    fn negotiates_mime_and_dnd_actions_accurately() {
        let offered = vec![
            "application/octet-stream".into(),
            "text/plain".into(),
            "text/uri-list".into(),
        ];
        assert_eq!(
            choose_preferred_mime(&offered, &["text/uri-list", "text/plain"]),
            Some("text/uri-list".into())
        );
        assert_eq!(choose_preferred_mime(&offered, &["image/png"]), None);
        assert_eq!(DndAction::from_wl(DndAction::Move.to_wl()), DndAction::Move);
        assert_eq!(DndAction::from_wl(DndAction::Copy.to_wl()), DndAction::Copy);
        assert_eq!(DndAction::from_wl(DndAction::Link.to_wl()), DndAction::Link);
        assert_eq!(DndAction::from_wl(DndAction::None.to_wl()), DndAction::None);
    }
}
