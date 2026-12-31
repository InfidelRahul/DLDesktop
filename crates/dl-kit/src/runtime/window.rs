// SPDX-License-Identifier: MIT OR Apache-2.0
//! Framework-level window content model owning a retained `ComponentTree`,
//! window-scoped commands, menu bar, environment propagation, resize/scale
//! handling, damage invalidation, and session restoration metadata.

use dl_core::{Rect, Size};
use dl_graphics::{DamageRect, RenderMetrics};
use dl_ui::Canvas;

use crate::runtime::command::{CommandArg, CommandDispatchResult, CommandId, CommandRegistry};
use crate::runtime::event::UiEvent;
use crate::runtime::menu::MenuBarModel;
use crate::runtime::painter::Painter;
use crate::runtime::tree::{ComponentTree, Environment, NodeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowPresentation {
    #[default]
    Normal,
    Maximized,
    Minimized,
    Fullscreen,
    Hidden,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowOptions {
    pub title: String,
    pub app_id: String,
    pub initial_size: Size,
    pub min_size: Size,
    pub resizable: bool,
    pub modal_parent: Option<WindowId>,
    pub restore_key: Option<String>,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: "DLDesktop Window".into(),
            app_id: "org.dl.app".into(),
            initial_size: Size::new(760, 520),
            min_size: Size::new(240, 180),
            resizable: true,
            modal_parent: None,
            restore_key: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRestoration {
    pub restore_key: Option<String>,
    pub last_size: Size,
    pub presentation: WindowPresentation,
    pub focused_node_raw: Option<u64>,
}

/// Content host owned by `AppRuntime` (never duplicates compositor surface ownership).
pub struct WindowContent {
    pub id: WindowId,
    pub options: WindowOptions,
    pub size: Size,
    pub presentation: WindowPresentation,
    pub active: bool,
    pub close_requested: bool,
    pub tree: ComponentTree,
    pub commands: CommandRegistry,
    pub menu_bar: MenuBarModel,
    pub metrics: RenderMetrics,
    dirty: bool,
}

impl WindowContent {
    pub fn new(id: WindowId, options: WindowOptions, env: Environment) -> Self {
        let size = options.initial_size;
        Self {
            id,
            options,
            size,
            presentation: WindowPresentation::Normal,
            active: false,
            close_requested: false,
            tree: ComponentTree::new(env),
            commands: CommandRegistry::new(),
            menu_bar: MenuBarModel::new(),
            metrics: RenderMetrics::default(),
            dirty: true,
        }
    }

    pub fn set_root(&mut self, root: NodeId) {
        self.tree.set_root(root);
        self.dirty = true;
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.options.title = title.into();
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty || self.tree.damage.is_dirty()
    }

    pub fn resize(&mut self, size: Size) {
        let clamped = Size::new(
            size.width
                .max(self.options.min_size.width.min(size.width.max(1))),
            size.height
                .max(self.options.min_size.height.min(size.height.max(1))),
        );
        if self.size != clamped {
            self.size = clamped;
            self.tree.damage.mark_full();
            if let Some(root) = self.tree.root() {
                self.tree.mark_dirty(
                    root,
                    crate::runtime::tree::DirtyFlags::LAYOUT
                        | crate::runtime::tree::DirtyFlags::PAINT,
                );
            }
            self.dirty = true;
        }
    }

    pub fn set_scale(&mut self, scale: i32) {
        self.set_scale_120((scale.clamp(1, 4) as u32) * 120);
    }

    pub fn set_scale_120(&mut self, scale_120: u32) {
        let mut env = *self.tree.environment();
        let sc = scale_120.clamp(60, 480);
        let rounded = ((sc + 60) / 120).clamp(1, 4) as i32;
        if env.scale_120 != sc || env.scale != rounded {
            env.scale_120 = sc;
            env.scale = rounded;
            self.tree.set_environment(env);
            self.dirty = true;
        }
    }

    pub fn set_server_side_decorations(&mut self, ssd: bool) {
        let mut env = *self.tree.environment();
        if env.server_side_decorations != ssd {
            env.server_side_decorations = ssd;
            self.tree.set_environment(env);
            self.dirty = true;
        }
    }

    pub fn set_environment(&mut self, env: Environment) {
        if *self.tree.environment() != env {
            self.tree.set_environment(env);
            self.dirty = true;
        }
    }

    pub fn dispatch_command(&mut self, id: &CommandId, arg: &CommandArg) -> CommandDispatchResult {
        let res = self.commands.execute(id, arg);
        if res == CommandDispatchResult::Executed {
            self.dirty = true;
        }
        res
    }

    pub fn dispatch_event(&mut self, event: UiEvent) {
        match &event {
            UiEvent::WindowResized(size) => {
                self.resize(*size);
                return;
            }
            UiEvent::WindowScaleChanged(scale) => {
                self.set_scale(*scale);
                return;
            }
            UiEvent::WindowScale120Changed(scale_120) => {
                self.set_scale_120(*scale_120);
                return;
            }
            UiEvent::WindowDecorationChanged(ssd) => {
                self.set_server_side_decorations(*ssd);
                return;
            }
            UiEvent::WindowCloseRequested => {
                self.close_requested = true;
                return;
            }
            UiEvent::KeyDown {
                keycode, modifiers, ..
            } => {
                if let Some(cmd) = self.commands.match_shortcut(*keycode, *modifiers) {
                    if self.commands.execute(&cmd, &CommandArg::None)
                        == CommandDispatchResult::Executed
                    {
                        self.dirty = true;
                        return;
                    }
                }
            }
            _ => {}
        }
        let outcome = self.tree.dispatch_event(event);
        if outcome.is_consumed() || self.tree.damage.is_dirty() {
            self.dirty = true;
        }
    }

    /// Runs incremental layout and renders into `canvas`, returning damage rects.
    pub fn render(&mut self, canvas: &mut Canvas) -> Vec<DamageRect> {
        let start = std::time::Instant::now();
        self.tree.layout(self.size);
        let theme = self.tree.environment().to_kit_theme();
        let bg = theme.resolved().colors.surface.canvas;
        {
            let mut painter = Painter::new(canvas, &theme, None, Some(&mut self.metrics));
            painter.clear(bg);
            self.tree.paint(&mut painter);
        }
        let elapsed_us = start.elapsed().as_micros() as u64;
        self.metrics.record_frame(elapsed_us);
        self.dirty = false;
        let dmg = self.tree.damage.take_damage();
        if dmg.is_empty() {
            vec![DamageRect {
                rect: Rect::new(0, 0, self.size.width, self.size.height),
            }]
        } else {
            dmg
        }
    }

    pub fn restoration_metadata(&self) -> WindowRestoration {
        WindowRestoration {
            restore_key: self.options.restore_key.clone(),
            last_size: self.size,
            presentation: self.presentation,
            focused_node_raw: self.tree.focused().map(|n| n.raw()),
        }
    }
}
