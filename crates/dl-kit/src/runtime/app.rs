// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable non-owning application runtime coordinating lifecycle, multiple
//! windows, active scene tracking, command routing, menus, services,
//! documents, animation scheduling, appearance changes, and session restore.

use std::collections::BTreeMap;

use dl_core::{AccentColor, Size, ThemeMode};
use dl_graphics::DamageRect;
use dl_ui::Canvas;

use crate::runtime::animation::AnimationScheduler;
use crate::runtime::command::{CommandArg, CommandDispatchResult, CommandId, CommandRegistry};
use crate::runtime::document::DocumentController;
use crate::runtime::event::UiEvent;
use crate::runtime::menu::MenuBarModel;
use crate::runtime::services::{NotificationRequest, ServiceRegistry};
use crate::runtime::tree::Environment;
use crate::runtime::window::{WindowContent, WindowId, WindowOptions, WindowRestoration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConfig {
    pub app_id: String,
    pub name: String,
    pub version: String,
    pub restore_session: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            app_id: "org.dl.app".into(),
            name: "DLDesktop App".into(),
            version: "0.2.0".into(),
            restore_session: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPhase {
    Initializing,
    Active,
    Inactive,
    Suspended,
    ShuttingDown,
    Terminated,
}

/// Shared application-level context passed into lifecycle hooks and event handlers.
/// Outgoing cross-application drag-and-drop payload queued by an application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingDragRequest {
    pub mime_types: Vec<String>,
    pub payload: Vec<u8>,
    pub operation: dl_core::DragDropOperation,
}

pub struct AppContext {
    pub config: AppConfig,
    pub phase: AppPhase,
    pub environment: Environment,
    pub commands: CommandRegistry,
    pub menu_bar: MenuBarModel,
    pub services: ServiceRegistry,
    pub documents: DocumentController,
    pub animations: AnimationScheduler,
    next_window_id: u64,
    windows: BTreeMap<WindowId, WindowContent>,
    active_window: Option<WindowId>,
    quit_requested: bool,
    pending_drag_start: Option<OutgoingDragRequest>,
    pub last_a11y_error: Option<String>,
    pub restored_windows: Vec<WindowRestoration>,
}

impl AppContext {
    pub fn new(config: AppConfig, environment: Environment, services: ServiceRegistry) -> Self {
        let reduce = environment.reduce_motion;
        Self {
            config,
            phase: AppPhase::Initializing,
            environment,
            commands: CommandRegistry::new(),
            menu_bar: MenuBarModel::new(),
            services,
            documents: DocumentController::new(),
            animations: AnimationScheduler::new(reduce),
            next_window_id: 1,
            windows: BTreeMap::new(),
            active_window: None,
            quit_requested: false,
            pending_drag_start: None,
            last_a11y_error: None,
            restored_windows: Vec::new(),
        }
    }

    pub fn create_window(&mut self, options: WindowOptions) -> WindowId {
        let id = WindowId(self.next_window_id);
        self.next_window_id += 1;
        let mut win = WindowContent::new(id, options, self.environment);
        if self.active_window.is_none() {
            win.active = true;
            self.active_window = Some(id);
        }
        self.windows.insert(id, win);
        id
    }

    pub fn close_window(&mut self, id: WindowId) -> bool {
        let removed = self.windows.remove(&id).is_some();
        if self.active_window == Some(id) {
            self.active_window = self.windows.keys().next().copied();
            if let Some(new_active) = self.active_window {
                if let Some(w) = self.windows.get_mut(&new_active) {
                    w.active = true;
                }
            }
        }
        removed
    }

    pub fn window(&self, id: WindowId) -> Option<&WindowContent> {
        self.windows.get(&id)
    }

    pub fn window_mut(&mut self, id: WindowId) -> Option<&mut WindowContent> {
        self.windows.get_mut(&id)
    }

    pub fn window_ids(&self) -> Vec<WindowId> {
        self.windows.keys().copied().collect()
    }

    pub fn active_window(&self) -> Option<WindowId> {
        self.active_window
    }

    pub fn set_active_window(&mut self, id: WindowId) {
        if !self.windows.contains_key(&id) {
            return;
        }
        for (&wid, win) in &mut self.windows {
            win.active = wid == id;
        }
        self.active_window = Some(id);
    }

    pub fn set_theme(&mut self, mode: ThemeMode, accent: AccentColor) {
        self.environment.theme_mode = mode;
        self.environment.accent = accent;
        self.propagate_environment();
    }

    pub fn set_environment(&mut self, env: Environment) {
        self.environment = env;
        self.animations.set_reduce_motion(env.reduce_motion);
        self.propagate_environment();
    }

    fn propagate_environment(&mut self) {
        for win in self.windows.values_mut() {
            win.set_environment(self.environment);
        }
    }

    pub fn request_quit(&mut self) {
        self.quit_requested = true;
    }

    pub fn quit_requested(&self) -> bool {
        self.quit_requested
    }

    /// Routes a command through window-level registry first, then app-level registry.
    pub fn execute_command(
        &mut self,
        window_id: Option<WindowId>,
        id: &CommandId,
        arg: &CommandArg,
    ) -> CommandDispatchResult {
        if let Some(wid) = window_id.or(self.active_window) {
            if let Some(win) = self.windows.get_mut(&wid) {
                let res = win.dispatch_command(id, arg);
                if res != CommandDispatchResult::NotFound {
                    return res;
                }
            }
        }
        self.commands.execute(id, arg)
    }

    pub fn session_snapshot(&self) -> Vec<WindowRestoration> {
        self.windows
            .values()
            .map(WindowContent::restoration_metadata)
            .collect()
    }

    pub fn send_notification(
        &self,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Result<u64, crate::runtime::services::ServiceError> {
        self.services.notifications.send(&NotificationRequest {
            app_id: self.config.app_id.clone(),
            title: title.into(),
            body: body.into(),
            urgency: 1,
        })
    }

    pub fn request_drag_start(&mut self, req: OutgoingDragRequest) {
        if !req.mime_types.is_empty() && req.payload.len() <= 2 * 1024 * 1024 {
            self.pending_drag_start = Some(req);
        }
    }

    pub fn take_drag_start(&mut self) -> Option<OutgoingDragRequest> {
        self.pending_drag_start.take()
    }
}

/// Trait implemented by DLKit applications to plug into `AppRuntime` without
/// writing a custom event loop.
pub trait Application: 'static {
    fn on_startup(&mut self, _ctx: &mut AppContext) {}
    fn on_activate(&mut self, _ctx: &mut AppContext) {}
    fn on_deactivate(&mut self, _ctx: &mut AppContext) {}
    fn on_suspend(&mut self, _ctx: &mut AppContext) {}
    fn on_resume(&mut self, _ctx: &mut AppContext) {}
    fn on_tick(&mut self, _ctx: &mut AppContext, _dt_ms: f32) -> bool {
        false
    }
    fn on_command(
        &mut self,
        _ctx: &mut AppContext,
        _window: WindowId,
        _command: &CommandId,
    ) -> bool {
        false
    }
    fn on_window_close_requested(&mut self, _ctx: &mut AppContext, _window: WindowId) -> bool {
        true
    }
    fn take_drag_start(&mut self) -> Option<OutgoingDragRequest> {
        None
    }
    fn on_shutdown(&mut self, _ctx: &mut AppContext) {}
}

/// Drives an `Application` and its windows cooperatively inside any host loop
/// (Wayland client runner, compositor integration, or headless test harness).
pub struct AppRuntime<A: Application> {
    pub app: A,
    pub ctx: AppContext,
}

impl<A: Application> AppRuntime<A> {
    pub fn new(app: A, config: AppConfig, env: Environment, services: ServiceRegistry) -> Self {
        Self {
            app,
            ctx: AppContext::new(config, env, services),
        }
    }

    pub fn startup(&mut self) {
        self.ctx.phase = AppPhase::Initializing;
        if self.ctx.config.restore_session {
            let path = crate::runtime::session::default_session_path(&self.ctx.config.app_id);
            if let Some(snap) = crate::runtime::session::load_session(&path) {
                self.ctx.restored_windows = snap.windows;
            }
        }
        self.app.on_startup(&mut self.ctx);
        self.ctx.phase = AppPhase::Active;
        self.app.on_activate(&mut self.ctx);
    }

    pub fn suspend(&mut self) {
        if self.ctx.phase == AppPhase::Active {
            self.ctx.phase = AppPhase::Inactive;
            self.app.on_deactivate(&mut self.ctx);
        }
        self.ctx.phase = AppPhase::Suspended;
        self.app.on_suspend(&mut self.ctx);
    }

    pub fn resume(&mut self) {
        if self.ctx.phase == AppPhase::Suspended {
            self.app.on_resume(&mut self.ctx);
        }
        self.ctx.phase = AppPhase::Active;
        self.app.on_activate(&mut self.ctx);
    }

    pub fn shutdown(&mut self) {
        if self.ctx.phase == AppPhase::Terminated {
            return;
        }
        self.ctx.phase = AppPhase::ShuttingDown;
        self.ctx.restored_windows = self.ctx.session_snapshot();
        if self.ctx.config.restore_session {
            let snap = crate::runtime::session::SessionSnapshot {
                version: crate::runtime::session::SESSION_SCHEMA_VERSION,
                app_id: self.ctx.config.app_id.clone(),
                windows: self.ctx.restored_windows.clone(),
                documents: self.ctx.documents.restore_snapshot(),
            };
            let path = crate::runtime::session::default_session_path(&self.ctx.config.app_id);
            let _ = crate::runtime::session::save_session_atomic(&path, &snap);
        }
        self.app.on_shutdown(&mut self.ctx);
        self.ctx.windows.clear();
        self.ctx.active_window = None;
        self.ctx.phase = AppPhase::Terminated;
    }

    pub fn dispatch_event(&mut self, window_id: WindowId, event: UiEvent) {
        if let UiEvent::WindowCloseRequested = event {
            if self.app.on_window_close_requested(&mut self.ctx, window_id) {
                if let Err(err) = self.ctx.services.a11y.remove_window(window_id.0) {
                    self.ctx.last_a11y_error = Some(err.to_string());
                }
                self.ctx.close_window(window_id);
                if self.ctx.windows.is_empty() {
                    self.ctx.request_quit();
                }
            }
            return;
        }
        // Check app-level keyboard shortcuts before forwarding into the window tree.
        if let UiEvent::KeyDown {
            keycode, modifiers, ..
        } = &event
        {
            if let Some(cmd) = self.ctx.commands.match_shortcut(*keycode, *modifiers) {
                match self
                    .ctx
                    .execute_command(Some(window_id), &cmd, &CommandArg::None)
                {
                    CommandDispatchResult::Executed | CommandDispatchResult::Disabled => {
                        return;
                    }
                    CommandDispatchResult::NotFound => {
                        if self.app.on_command(&mut self.ctx, window_id, &cmd) {
                            return;
                        }
                    }
                }
            }
        }
        // Sync clipboard mirror into window tree before dispatch.
        let clip = self.ctx.services.clipboard.read_text().ok().flatten();
        let (emitted, anns, new_clip) = if let Some(win) = self.ctx.windows.get_mut(&window_id) {
            win.tree.set_clipboard_mirror(clip.clone());
            win.dispatch_event(event);
            let emitted = win.tree.take_commands();
            let anns = win.tree.take_announcements();
            let updated_clip = win.tree.take_clipboard_mirror();
            (emitted, anns, updated_clip)
        } else {
            return;
        };
        if new_clip != clip {
            if let Some(text) = new_clip {
                let _ = self.ctx.services.clipboard.write_text(&text);
            }
        }
        for (msg, assertive) in anns {
            if let Err(err) = self.ctx.services.a11y.announce(&msg, assertive) {
                self.ctx.last_a11y_error = Some(err.to_string());
            } else {
                self.ctx.last_a11y_error = None;
            }
        }
        for cmd in emitted {
            if self
                .ctx
                .execute_command(Some(window_id), &cmd, &CommandArg::None)
                == CommandDispatchResult::NotFound
                && !self.app.on_command(&mut self.ctx, window_id, &cmd)
                && cmd.as_str() == "window.close"
                && self.app.on_window_close_requested(&mut self.ctx, window_id)
            {
                if let Err(err) = self.ctx.services.a11y.remove_window(window_id.0) {
                    self.ctx.last_a11y_error = Some(err.to_string());
                }
                self.ctx.close_window(window_id);
                if self.ctx.windows.is_empty() {
                    self.ctx.request_quit();
                }
            }
        }
    }

    pub fn tick(&mut self, dt_ms: f32) -> bool {
        let anim_updated = self.ctx.animations.tick(dt_ms) > 0;
        self.ctx.animations.prune_completed();
        let app_dirty = self.app.on_tick(&mut self.ctx, dt_ms);
        anim_updated || app_dirty
    }

    pub fn render_window(
        &mut self,
        window_id: WindowId,
        canvas: &mut Canvas,
    ) -> Option<Vec<DamageRect>> {
        let win = self.ctx.windows.get_mut(&window_id)?;
        let dmg = win.render(canvas);
        if let Err(err) = self
            .ctx
            .services
            .a11y
            .publish_tree(window_id.0, &win.tree.last_a11y_tree)
        {
            self.ctx.last_a11y_error = Some(err.to_string());
        } else {
            self.ctx.last_a11y_error = None;
        }
        Some(dmg)
    }

    pub fn resize_window(&mut self, window_id: WindowId, size: Size) {
        if let Some(win) = self.ctx.windows.get_mut(&window_id) {
            win.resize(size);
        }
    }
}

/// Display-free test harness for unit, integration, and end-to-end UI tests.
pub struct TestHarness<A: Application> {
    pub runtime: AppRuntime<A>,
    pub canvas: Canvas,
}

impl<A: Application> TestHarness<A> {
    pub fn new(app: A, size: Size) -> Self {
        let mut runtime = AppRuntime::new(
            app,
            AppConfig::default(),
            Environment::default(),
            ServiceRegistry::unsupported().with_in_memory_clipboard(),
        );
        runtime.startup();
        let canvas = Canvas::new(
            size.width.max(1) as usize,
            size.height.max(1) as usize,
            dl_ui::PixelFormat::Argb8888,
        );
        let mut h = Self { runtime, canvas };
        if let Some(wid) = h.runtime.ctx.active_window() {
            h.runtime.resize_window(wid, size);
            let _ = h.runtime.render_window(wid, &mut h.canvas);
        }
        h
    }

    pub fn send(&mut self, event: UiEvent) {
        if let Some(wid) = self.runtime.ctx.active_window() {
            self.runtime.dispatch_event(wid, event);
        }
    }

    pub fn render(&mut self) -> Vec<DamageRect> {
        if let Some(wid) = self.runtime.ctx.active_window() {
            self.runtime
                .render_window(wid, &mut self.canvas)
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    /// Renders the active window at exact fractional `scale_120` into a freshly
    /// sized physical-pixel canvas without altering logical window geometry.
    pub fn render_at_scale_120(&mut self, scale_120: u32) -> Vec<DamageRect> {
        let Some(wid) = self.runtime.ctx.active_window() else {
            return Vec::new();
        };
        let sc = scale_120.clamp(60, 480);
        let logical = if let Some(win) = self.runtime.ctx.window_mut(wid) {
            win.set_scale_120(sc);
            win.size
        } else {
            return Vec::new();
        };
        let pw = dl_core::scale_120_to_phys_u32(logical.width, sc).max(1) as usize;
        let ph = dl_core::scale_120_to_phys_u32(logical.height, sc).max(1) as usize;
        if self.canvas.width() != pw || self.canvas.height() != ph {
            self.canvas = Canvas::new(pw, ph, dl_ui::PixelFormat::Argb8888);
        }
        self.runtime
            .render_window(wid, &mut self.canvas)
            .unwrap_or_default()
    }
}
