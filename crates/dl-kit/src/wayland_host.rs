// SPDX-License-Identifier: MIT OR Apache-2.0
//! Wayland host bridge running any `dl_kit::runtime::Application` through the
//! existing `dl_ui::wayland_app` SHM/XDG/fractional-scale runner.

use std::time::{Duration, Instant};

use dl_core::{Point, Size};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::Canvas;

use crate::runtime::app::{AppRuntime, Application};
use crate::runtime::event::{keycode, ImeEvent, Modifiers, PointerButton, PointerKind, UiEvent};
use crate::runtime::window::WindowId;

struct RuntimeHostAdapter<A: Application> {
    runtime: AppRuntime<A>,
    window_id: WindowId,
    modifiers: Modifiers,
    pointer_pos: Point,
    last_tick: Instant,
    last_damage: Option<Vec<dl_core::Rect>>,
    pending_clip_write: Option<String>,
    last_seen_clip: Option<String>,
    last_ime_state: Option<(bool, Option<dl_core::Rect>)>,
}

impl<A: Application> WaylandApp for RuntimeHostAdapter<A> {
    fn app_id(&self) -> &str {
        self.runtime
            .ctx
            .window(self.window_id)
            .map(|w| w.options.app_id.as_str())
            .unwrap_or(&self.runtime.ctx.config.app_id)
    }

    fn title(&self) -> &str {
        self.runtime
            .ctx
            .window(self.window_id)
            .map(|w| w.options.title.as_str())
            .unwrap_or(&self.runtime.ctx.config.name)
    }

    fn dynamic_title(&self) -> Option<&str> {
        self.runtime.ctx.window(self.window_id).map(|w| w.options.title.as_str())
    }

    fn on_modifiers(&mut self, shift: bool, ctrl: bool, alt: bool, meta: bool) {
        self.modifiers = Modifiers { shift, ctrl, alt, meta };
    }

    fn take_damage_rects(&mut self) -> Option<Vec<dl_core::Rect>> {
        self.last_damage.take()
    }

    fn take_clipboard_write(&mut self) -> Option<String> {
        let cur = self.runtime.ctx.services.clipboard.read_text().ok().flatten();
        if cur != self.last_seen_clip {
            self.last_seen_clip = cur.clone();
            if cur.is_some() {
                return cur;
            }
        }
        self.pending_clip_write.take()
    }

    fn on_clipboard_text(&mut self, text: String) {
        self.last_seen_clip = Some(text.clone());
        let _ = self.runtime.ctx.services.clipboard.write_text(&text);
        if let Some(win) = self.runtime.ctx.window_mut(self.window_id) {
            win.tree.set_clipboard_mirror(Some(text));
        }
    }

    fn on_ime_preedit(&mut self, text: String, cursor_begin: i32, cursor_end: i32) {
        self.runtime.dispatch_event(
            self.window_id,
            UiEvent::Ime(ImeEvent::Preedit {
                text,
                cursor_start: cursor_begin.max(0) as usize,
                cursor_end: cursor_end.max(0) as usize,
            }),
        );
    }

    fn on_ime_commit(&mut self, text: String) {
        self.runtime.dispatch_event(self.window_id, UiEvent::Ime(ImeEvent::Commit(text)));
    }

    fn on_ime_delete_surrounding(&mut self, before: u32, after: u32) {
        self.runtime.dispatch_event(
            self.window_id,
            UiEvent::Ime(ImeEvent::DeleteSurrounding {
                before_chars: before as usize,
                after_chars: after as usize,
            }),
        );
    }

    fn ime_request(&mut self) -> Option<(bool, Option<dl_core::Rect>)> {
        let cur_rect = self
            .runtime
            .ctx
            .window(self.window_id)
            .and_then(|w| w.tree.focused_text_input_rect());
        let state = (cur_rect.is_some(), cur_rect);
        if self.last_ime_state != Some(state) {
            self.last_ime_state = Some(state);
            Some(state)
        } else {
            None
        }
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.runtime.dispatch_event(self.window_id, UiEvent::WindowScaleChanged(scale));
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        let ui_ev = match ev {
            AppEvent::Resize { width, height } => UiEvent::WindowResized(Size::new(width, height)),
            AppEvent::PointerMove { x, y } => {
                self.pointer_pos = Point { x, y };
                UiEvent::PointerMove { pos: self.pointer_pos, kind: PointerKind::Mouse, modifiers: self.modifiers }
            }
            AppEvent::PointerDown { x, y, button } => {
                self.pointer_pos = Point { x, y };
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
                self.pointer_pos = Point { x, y };
                UiEvent::TouchDown { slot, pos: self.pointer_pos }
            }
            AppEvent::TouchMotion { slot, x, y } => {
                self.pointer_pos = Point { x, y };
                UiEvent::TouchMotion { slot, pos: self.pointer_pos }
            }
            AppEvent::TouchUp { slot } => UiEvent::TouchUp { slot, pos: self.pointer_pos },
            AppEvent::Key { keycode: code, pressed } => {
                self.update_modifier(code, pressed);
                if pressed {
                    let text = if !self.modifiers.ctrl && !self.modifiers.alt {
                        keycode::evdev_to_char(code, self.modifiers.shift).map(|c| c.to_string())
                    } else {
                        None
                    };
                    UiEvent::KeyDown { keycode: code, text, modifiers: self.modifiers, repeat: false }
                } else {
                    UiEvent::KeyUp { keycode: code, modifiers: self.modifiers }
                }
            }
            AppEvent::Tick => {
                let dt_ms = self.last_tick.elapsed().as_secs_f32() * 1000.0;
                self.last_tick = Instant::now();
                return self.runtime.tick(dt_ms);
            }
            AppEvent::CloseRequested => UiEvent::WindowCloseRequested,
        };
        self.runtime.dispatch_event(self.window_id, ui_ev);
        self.runtime
            .ctx
            .window(self.window_id)
            .is_some_and(|w| w.is_dirty())
    }

    fn render(&mut self, canvas: &mut Canvas) {
        if let Some(dmg) = self.runtime.render_window(self.window_id, canvas) {
            self.last_damage = Some(dmg.into_iter().map(|d| d.rect).collect());
        }
    }
}

impl<A: Application> RuntimeHostAdapter<A> {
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

/// Boots `runtime`, mounts its primary window on Wayland, runs cooperatively
/// until close, and invokes graceful `shutdown()`.
pub fn run_application<A: Application>(
    mut runtime: AppRuntime<A>,
    tick_interval: Option<Duration>,
) -> Result<(), String> {
    runtime.startup();
    let window_id = runtime
        .ctx
        .active_window()
        .ok_or_else(|| "application did not register an active window in on_startup".to_owned())?;
    let mut adapter = RuntimeHostAdapter {
        runtime,
        window_id,
        modifiers: Modifiers::NONE,
        pointer_pos: Point { x: 0, y: 0 },
        last_tick: Instant::now(),
        last_damage: None,
        pending_clip_write: None,
        last_seen_clip: None,
        last_ime_state: None,
    };
    let result = run_app(&mut adapter, tick_interval);
    adapter.runtime.shutdown();
    result
}
