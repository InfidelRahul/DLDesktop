// SPDX-License-Identifier: MIT OR Apache-2.0
//! Wayland host bridge running any `dl_kit::runtime::Application` with genuine
//! multi-window hosting via `dl_ui::multi_window::run_windows` (as well as
//! clipboard/IME sync for single-window flows via `dl_ui::wayland_app`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use dl_core::{Point, Rect, Size};
use dl_ui::multi_window::{run_windows, DragDropEvent, MultiWindowApp, WindowDescriptor};
use dl_ui::wayland_app::AppEvent;
use dl_ui::Canvas;

use crate::runtime::app::{AppRuntime, Application};
use crate::runtime::event::{
    keycode, DragEvent, ImeEvent, Modifiers, PointerButton, PointerKind, UiEvent,
};
use crate::runtime::window::WindowId;

struct RuntimeMultiHost<A: Application> {
    runtime: AppRuntime<A>,
    modifiers: Modifiers,
    pointer_pos: Point,
    /// Per-slot touch coordinates kept strictly isolated from mouse `pointer_pos`.
    touch_positions: HashMap<i32, Point>,
    last_tick: Instant,
    last_seen_clip: Option<String>,
    last_ime_state: Option<(u64, bool, Option<Rect>)>,
}

impl<A: Application> RuntimeMultiHost<A> {
    fn update_modifier(&mut self, code: u32, pressed: bool) {
        match code {
            keycode::LEFT_SHIFT | keycode::RIGHT_SHIFT => self.modifiers.shift = pressed,
            keycode::LEFT_CTRL | keycode::RIGHT_CTRL => self.modifiers.ctrl = pressed,
            keycode::LEFT_ALT | keycode::RIGHT_ALT => self.modifiers.alt = pressed,
            keycode::LEFT_META | keycode::RIGHT_META => self.modifiers.meta = pressed,
            _ => {}
        }
    }
}

impl<A: Application> MultiWindowApp for RuntimeMultiHost<A> {
    fn sync_windows(&mut self) -> Vec<WindowDescriptor> {
        self.runtime
            .ctx
            .window_ids()
            .into_iter()
            .filter_map(|wid| {
                let w = self.runtime.ctx.window(wid)?;
                Some(WindowDescriptor {
                    id: wid.0,
                    app_id: w.options.app_id.clone(),
                    title: w.options.title.clone(),
                    initial_size: (w.size.width, w.size.height),
                })
            })
            .collect()
    }

    fn on_modifiers(&mut self, shift: bool, ctrl: bool, alt: bool, meta: bool) {
        self.modifiers = Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        };
    }

    fn on_window_scale(&mut self, window_id: u64, scale: i32) {
        self.runtime
            .dispatch_event(WindowId(window_id), UiEvent::WindowScaleChanged(scale));
    }

    fn on_window_scale_120(&mut self, window_id: u64, scale_120: u32) {
        self.runtime.dispatch_event(
            WindowId(window_id),
            UiEvent::WindowScale120Changed(scale_120),
        );
    }

    fn on_window_decoration_mode(&mut self, window_id: u64, server_side: bool) {
        self.runtime.dispatch_event(
            WindowId(window_id),
            UiEvent::WindowDecorationChanged(server_side),
        );
    }

    fn window_title(&self, window_id: u64) -> Option<String> {
        self.runtime
            .ctx
            .window(WindowId(window_id))
            .map(|w| w.options.title.clone())
    }

    fn is_window_dirty(&self, window_id: u64) -> bool {
        self.runtime
            .ctx
            .window(WindowId(window_id))
            .is_some_and(|w| w.is_dirty())
    }

    fn should_quit(&self) -> bool {
        self.runtime.ctx.quit_requested() || self.runtime.ctx.window_ids().is_empty()
    }

    fn take_clipboard_write(&mut self) -> Option<String> {
        let cur = self
            .runtime
            .ctx
            .services
            .clipboard
            .read_text()
            .ok()
            .flatten();
        if cur != self.last_seen_clip {
            self.last_seen_clip = cur.clone();
            if cur.is_some() {
                return cur;
            }
        }
        None
    }

    fn on_clipboard_text(&mut self, text: String) {
        self.last_seen_clip = Some(text.clone());
        let _ = self.runtime.ctx.services.clipboard.write_text(&text);
        for wid in self.runtime.ctx.window_ids() {
            if let Some(win) = self.runtime.ctx.window_mut(wid) {
                win.tree.set_clipboard_mirror(Some(text.clone()));
            }
        }
    }

    fn on_ime_preedit(&mut self, window_id: u64, text: String, cursor_begin: i32, cursor_end: i32) {
        self.runtime.dispatch_event(
            WindowId(window_id),
            UiEvent::Ime(ImeEvent::Preedit {
                text,
                cursor_start: cursor_begin.max(0) as usize,
                cursor_end: cursor_end.max(0) as usize,
            }),
        );
    }

    fn on_ime_commit(&mut self, window_id: u64, text: String) {
        self.runtime
            .dispatch_event(WindowId(window_id), UiEvent::Ime(ImeEvent::Commit(text)));
    }

    fn on_ime_delete_surrounding(&mut self, window_id: u64, before: u32, after: u32) {
        self.runtime.dispatch_event(
            WindowId(window_id),
            UiEvent::Ime(ImeEvent::DeleteSurrounding {
                before_chars: before as usize,
                after_chars: after as usize,
            }),
        );
    }

    fn take_drag_start(&mut self) -> Option<dl_ui::multi_window::OutgoingDrag> {
        let req = self
            .runtime
            .ctx
            .take_drag_start()
            .or_else(|| self.runtime.app.take_drag_start())?;
        let action = match req.operation {
            dl_core::DragDropOperation::Copy => dl_ui::multi_window::DndAction::Copy,
            dl_core::DragDropOperation::Move => dl_ui::multi_window::DndAction::Move,
            dl_core::DragDropOperation::Link => dl_ui::multi_window::DndAction::Link,
        };
        Some(dl_ui::multi_window::OutgoingDrag {
            mime_types: req.mime_types,
            payload: req.payload,
            action,
        })
    }

    fn on_drag_drop(&mut self, window_id: u64, event: DragDropEvent) {
        let drag_ev = match event {
            DragDropEvent::Enter { x, y, mime_types } => DragEvent::Enter {
                pos: Point { x, y },
                mime_type: mime_types.into_iter().next().unwrap_or_default(),
            },
            DragDropEvent::Motion { x, y } => DragEvent::Motion {
                pos: Point { x, y },
            },
            DragDropEvent::Leave => DragEvent::Leave,
            DragDropEvent::Drop {
                x,
                y,
                mime_type,
                payload,
            } => DragEvent::Drop {
                pos: Point { x, y },
                mime_type,
                payload: String::from_utf8_lossy(&payload).into_owned(),
            },
        };
        self.runtime
            .dispatch_event(WindowId(window_id), UiEvent::Drag(drag_ev));
    }

    fn ime_request(&mut self, window_id: u64) -> Option<(bool, Option<Rect>)> {
        let cur_rect = self
            .runtime
            .ctx
            .window(WindowId(window_id))
            .and_then(|w| w.tree.focused_text_input_rect());
        let state = (window_id, cur_rect.is_some(), cur_rect);
        if self.last_ime_state != Some(state) {
            self.last_ime_state = Some(state);
            Some((state.1, state.2))
        } else {
            None
        }
    }

    fn on_window_event(&mut self, window_id: u64, ev: AppEvent) -> bool {
        let wid = WindowId(window_id);
        let ui_ev = match ev {
            AppEvent::Resize { width, height } => UiEvent::WindowResized(Size::new(width, height)),
            AppEvent::PointerMove { x, y } => {
                self.pointer_pos = Point { x, y };
                UiEvent::PointerMove {
                    pos: self.pointer_pos,
                    kind: PointerKind::Mouse,
                    modifiers: self.modifiers,
                }
            }
            AppEvent::PointerDown { x, y, button } => {
                self.pointer_pos = Point { x, y };
                self.runtime.ctx.set_active_window(wid);
                UiEvent::PointerDown {
                    pos: self.pointer_pos,
                    button: PointerButton::from_linux_button(button),
                    kind: PointerKind::Mouse,
                    modifiers: self.modifiers,
                    click_count: 1,
                }
            }
            AppEvent::PointerUp { x, y, button } => {
                self.pointer_pos = Point { x, y };
                UiEvent::PointerUp {
                    pos: self.pointer_pos,
                    button: PointerButton::from_linux_button(button),
                    kind: PointerKind::Mouse,
                    modifiers: self.modifiers,
                }
            }
            AppEvent::Scroll { dy } => UiEvent::Scroll {
                pos: self.pointer_pos,
                dx: 0.0,
                dy: dy as f32,
                modifiers: self.modifiers,
            },
            AppEvent::TouchDown { slot, x, y } => {
                let pos = Point { x, y };
                self.touch_positions.insert(slot, pos);
                self.runtime.ctx.set_active_window(wid);
                UiEvent::TouchDown { slot, pos }
            }
            AppEvent::TouchMotion { slot, x, y } => {
                let pos = Point { x, y };
                self.touch_positions.insert(slot, pos);
                UiEvent::TouchMotion { slot, pos }
            }
            AppEvent::TouchUp { slot } => {
                let pos = self
                    .touch_positions
                    .remove(&slot)
                    .unwrap_or(self.pointer_pos);
                UiEvent::TouchUp { slot, pos }
            }
            AppEvent::TouchCancel { slot } => {
                let cancel_slot = match slot {
                    Some(s) => {
                        self.touch_positions.remove(&s);
                        s
                    }
                    None => {
                        self.touch_positions.clear();
                        -1
                    }
                };
                UiEvent::TouchCancel { slot: cancel_slot }
            }
            AppEvent::Key {
                keycode: code,
                pressed,
            } => {
                self.update_modifier(code, pressed);
                if pressed {
                    let text = if !self.modifiers.ctrl && !self.modifiers.alt {
                        keycode::evdev_to_char(code, self.modifiers.shift).map(|c| c.to_string())
                    } else {
                        None
                    };
                    UiEvent::KeyDown {
                        keycode: code,
                        text,
                        modifiers: self.modifiers,
                        repeat: false,
                    }
                } else {
                    UiEvent::KeyUp {
                        keycode: code,
                        modifiers: self.modifiers,
                    }
                }
            }
            AppEvent::Tick => {
                let dt_ms = self.last_tick.elapsed().as_secs_f32() * 1000.0;
                self.last_tick = Instant::now();
                return self.runtime.tick(dt_ms);
            }
            AppEvent::CloseRequested => UiEvent::WindowCloseRequested,
        };
        self.runtime.dispatch_event(wid, ui_ev);
        self.runtime.ctx.window(wid).is_some_and(|w| w.is_dirty())
    }

    fn render_window(&mut self, window_id: u64, canvas: &mut Canvas) -> Vec<Rect> {
        self.runtime
            .render_window(WindowId(window_id), canvas)
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.rect)
            .collect()
    }
}

/// Boots `runtime`, mounts all open windows as live `xdg_toplevel` surfaces,
/// drives events/commands/animations cooperatively, and persists session state
/// on graceful shutdown.
pub fn run_application<A: Application>(
    mut runtime: AppRuntime<A>,
    tick_interval: Option<Duration>,
) -> Result<(), String> {
    runtime.startup();
    if runtime.ctx.window_ids().is_empty() {
        return Err("application did not register any window in on_startup".to_owned());
    }
    let mut host = RuntimeMultiHost {
        runtime,
        modifiers: Modifiers::NONE,
        pointer_pos: Point { x: 0, y: 0 },
        touch_positions: HashMap::new(),
        last_tick: Instant::now(),
        last_seen_clip: None,
        last_ime_state: None,
    };
    let result = run_windows(&mut host, tick_interval);
    host.runtime.shutdown();
    result
}
