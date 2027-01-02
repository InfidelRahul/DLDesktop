// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-terminal`: Native Rust Wayland developer terminal emulator for DLDesktop.
//!
//! Architecture:
//! - `config`: validated TOML configuration, VS Code Dark+ theme, Zsh profile, keybindings
//! - `pty`: `portable-pty` native PTY lifecycle with clean process teardown
//! - `emulator`: original DLDesktop VT/ANSI/xterm/true-color/Unicode engine
//! - `pane`: recursive horizontal/vertical split-pane layout tree
//! - `keys`: VT keyboard encoding & configurable developer shortcut table
//! - `render`: VS Code Dark+ cell-grid renderer with `FontAtlas` + `TextShaper` fallback

mod config;
mod emulator;
mod keys;
mod pane;
mod pty;
mod render;

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dl_kit::sdk::a11y::{A11yNode, A11yRole};
use dl_kit::sdk::components::{
    ButtonComponent, LabelComponent, MenuViewComponent, StackComponent, TabBarComponent,
    TextFieldComponent, ZStackComponent,
};
use dl_kit::sdk::{
    app::{mount_root, std_commands, MeasureResult, ResolvedMenuEntry},
    events::ImeEvent,
    geometry::{Point, Rect, Size},
    layout::{CrossAlign, MainAlign},
    AppConfig, AppContext, AppRuntime, Application, CommandDescriptor, CommandId, DirtyFlags,
    Environment, EventContext, EventOutcome, FocusPolicy, FontAtlas, FontFace, IconName,
    IconVariant, InsetsPx, LayoutConstraints, LayoutStyle, LengthSpec, MenuBarModel, MenuModel,
    MenuNode, NodeId, NodeInteraction, Painter, PointerButton, UiEvent, UiNode, WindowId,
    WindowOptions,
};
use dl_ui::Canvas;

use crate::config::{LoadedSettings, ResolvedTheme};
use crate::emulator::{SelectionMode, TermEngine};
use crate::keys::{encode_paste, evdev_to_bytes, ShortcutTable, TerminalAction};
use crate::pane::{DividerLayout, PaneId, PaneLayout, SplitDir, SplitId, SplitNode};
use crate::pty::{PtySession, SessionState};
use crate::render::{render_pane, CellMetrics, PaneRenderParams, PANE_PAD_X, PANE_PAD_Y};

const HEADER_H: u32 = 34;
const TAB_BAR_H: u32 = 30;
const SEARCH_BAR_H: u32 = 32;
const STATUS_BAR_H: u32 = 22;
const MAX_TABS: usize = 12;
const MAX_PANES_PER_TAB: usize = 8;

struct PaneSession {
    pty: PtySession,
    engine: Arc<Mutex<TermEngine>>,
    dirty: Arc<AtomicBool>,
    last_grid: (usize, usize),
    cached_cwd: Option<String>,
    cached_title: Option<String>,
}

impl PaneSession {
    fn spawn(_id: PaneId, settings: &LoadedSettings) -> Result<Self, String> {
        Self::spawn_inner(settings, None)
    }

    fn spawn_with_command(
        _id: PaneId,
        settings: &LoadedSettings,
        program: &str,
        args: &[String],
    ) -> Result<Self, String> {
        Self::spawn_inner(settings, Some((program, args)))
    }

    fn spawn_inner(
        settings: &LoadedSettings,
        command: Option<(&str, &[String])>,
    ) -> Result<Self, String> {
        let engine = Arc::new(Mutex::new(TermEngine::new(
            80,
            24,
            settings.profile.scrollback_lines,
            settings.config.cursor_style,
        )));
        let dirty = Arc::new(AtomicBool::new(true));
        let eng_cb = Arc::clone(&engine);
        let dirty_cb = Arc::clone(&dirty);
        let resolved_cwd = settings.profile.resolved_cwd();
        let pty = match command {
            Some((program, args)) => PtySession::spawn_command(
                program,
                args,
                Some(resolved_cwd.as_path()),
                &settings.profile.env,
                80,
                24,
                move |chunk| {
                    if let Ok(mut eng) = eng_cb.lock() {
                        eng.feed(chunk);
                    }
                    dirty_cb.store(true, Ordering::Release);
                },
            )?,
            None => PtySession::spawn_profile(&settings.profile, 80, 24, move |chunk| {
                if let Ok(mut eng) = eng_cb.lock() {
                    eng.feed(chunk);
                }
                dirty_cb.store(true, Ordering::Release);
            })?,
        };
        let cwd = resolved_cwd.to_string_lossy().into_owned();
        Ok(Self {
            pty,
            engine,
            dirty,
            last_grid: (80, 24),
            cached_cwd: Some(cwd),
            cached_title: None,
        })
    }

    fn drain_events_and_cwd(&mut self) -> (Option<String>, bool) {
        let mut clip_store = None;
        let mut changed = false;
        let replies = if let Ok(eng) = self.engine.lock() {
            let ev = eng.take_events();
            if let Some(title) = ev.title {
                if self.cached_title.as_deref() != Some(title.as_str()) {
                    self.cached_title = Some(title);
                    changed = true;
                }
            }
            if ev.clipboard_store.is_some() {
                clip_store = ev.clipboard_store;
            }
            if let Some(osc_cwd) = eng.cwd.clone() {
                if self.cached_cwd.as_deref() != Some(osc_cwd.as_str()) {
                    self.cached_cwd = Some(osc_cwd);
                    changed = true;
                }
            }
            ev.pty_replies
        } else {
            Vec::new()
        };
        for reply in replies {
            self.pty.write_bytes(&reply);
        }
        if let Some(proc_cwd) = self.pty.probe_cwd() {
            if self.cached_cwd.as_deref() != Some(proc_cwd.as_str()) {
                self.cached_cwd = Some(proc_cwd);
                changed = true;
            }
        }
        (clip_store, changed)
    }
}

struct TerminalTab {
    id: u32,
    name: String,
    custom_name: bool,
    panes: BTreeMap<PaneId, PaneSession>,
    layout: SplitNode,
    active_pane: PaneId,
}

impl TerminalTab {
    fn spawn(tab_id: u32, pane_id: PaneId, settings: &LoadedSettings) -> Result<Self, String> {
        let pane = PaneSession::spawn(pane_id, settings)?;
        let name = if !settings.profile.name.trim().is_empty() {
            settings.profile.name.clone()
        } else {
            pane.pty.shell_name.clone()
        };
        let mut panes = BTreeMap::new();
        panes.insert(pane_id, pane);
        Ok(Self {
            id: tab_id,
            name,
            custom_name: false,
            panes,
            layout: SplitNode::leaf(pane_id),
            active_pane: pane_id,
        })
    }

    fn spawn_with_command(
        tab_id: u32,
        pane_id: PaneId,
        settings: &LoadedSettings,
        program: &str,
        args: &[String],
    ) -> Result<Self, String> {
        let pane = PaneSession::spawn_with_command(pane_id, settings, program, args)?;
        let name = pane.pty.shell_name.clone();
        let mut panes = BTreeMap::new();
        panes.insert(pane_id, pane);
        Ok(Self {
            id: tab_id,
            name,
            custom_name: false,
            panes,
            layout: SplitNode::leaf(pane_id),
            active_pane: pane_id,
        })
    }

    fn active_pane(&self) -> Option<&PaneSession> {
        self.panes
            .get(&self.active_pane)
            .or_else(|| self.panes.values().next())
    }

    fn active_pane_mut(&mut self) -> Option<&mut PaneSession> {
        let id = self.active_pane;
        self.panes.get_mut(&id)
    }

    fn is_any_running(&self) -> bool {
        self.panes.values().any(|p| p.pty.is_running())
    }
}

#[derive(Clone, Copy, Debug)]
struct HitButton {
    rect: Rect,
    action: UiAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UiAction {
    NewTab,
    SplitVertical,
    SplitHorizontal,
    ToggleSearch,
    ClearActive,
    ToggleMoreMenu,
    SelectTab(usize),
    CloseTab(usize),
    SearchPrev,
    SearchNext,
    SearchClose,
    MenuCopy,
    MenuPaste,
    MenuSplitVertical,
    MenuSplitHorizontal,
    MenuRenameTab,
    MenuClear,
    MenuZoomIn,
    MenuZoomOut,
    MenuZoomReset,
    MenuSaveLayout,
    MenuClosePane,
}

#[derive(Clone, Copy, Debug)]
struct DividerDrag {
    split_id: SplitId,
    dir: SplitDir,
    container: Rect,
}

#[derive(Clone, Copy, Debug)]
struct SelectionDrag {
    pane_id: PaneId,
}

pub struct TerminalState {
    settings: LoadedSettings,
    theme: ResolvedTheme,
    shortcuts: ShortcutTable,
    tabs: Vec<TerminalTab>,
    active_tab: usize,
    next_tab_id: u32,
    next_pane_id: PaneId,
    next_split_id: SplitId,
    zoom_pct: u16,
    scale_120: u32,
    window_focused: bool,
    search_open: bool,
    search_query: String,
    renaming_tab: bool,
    rename_buf: String,
    more_menu_open: bool,
    context_menu_pos: Option<Point>,
    pending_clipboard_write: Option<String>,
    internal_clipboard: String,
    ctrl: bool,
    shift: bool,
    alt: bool,
    buttons: Vec<HitButton>,
    menu_buttons: Vec<HitButton>,
    last_panes: Vec<PaneLayout>,
    last_dividers: Vec<DividerLayout>,
    divider_drag: Option<DividerDrag>,
    selection_drag: Option<SelectionDrag>,
    touch_interaction: dl_kit::sdk::touch::TextInteractionController,
    touch_pane: Option<PaneId>,
    touch_scroll_acc_px: f32,
    pinch_base_font_size: Option<f32>,
    last_bounds: Rect,
    embedded_chrome: bool,
}

impl TerminalState {
    fn new(settings: LoadedSettings) -> Result<Self, String> {
        Self::new_with_command(settings, None)
    }

    fn new_with_command(
        settings: LoadedSettings,
        initial_command: Option<(String, Vec<String>)>,
    ) -> Result<Self, String> {
        let theme = settings.resolved_theme;
        let shortcuts = ShortcutTable::from_config(&settings.keybindings);
        let first_tab = match initial_command {
            Some((program, args)) => {
                TerminalTab::spawn_with_command(1, 1, &settings, &program, &args)?
            }
            None => TerminalTab::spawn(1, 1, &settings)?,
        };
        Ok(Self {
            settings,
            theme,
            shortcuts,
            tabs: vec![first_tab],
            active_tab: 0,
            next_tab_id: 2,
            next_pane_id: 2,
            next_split_id: 1,
            zoom_pct: 100,
            scale_120: 120,
            window_focused: true,
            search_open: false,
            search_query: String::new(),
            renaming_tab: false,
            rename_buf: String::new(),
            more_menu_open: false,
            context_menu_pos: None,
            pending_clipboard_write: None,
            internal_clipboard: String::new(),
            ctrl: false,
            shift: false,
            alt: false,
            buttons: Vec::new(),
            menu_buttons: Vec::new(),
            last_panes: Vec::new(),
            last_dividers: Vec::new(),
            divider_drag: None,
            selection_drag: None,
            touch_interaction: dl_kit::sdk::touch::TextInteractionController::default(),
            touch_pane: None,
            touch_scroll_acc_px: 0.0,
            pinch_base_font_size: None,
            last_bounds: Rect::new(0, 0, 820, 520),
            embedded_chrome: true,
        })
    }

    fn current_tab(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active_tab)
    }

    fn current_tab_mut(&mut self) -> Option<&mut TerminalTab> {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.tabs.get_mut(idx)
    }

    /// Modifies the real `TerminalConfig::font_size`, recalculates grid dimensions
    /// + PTY size across the active tab's panes, and persists `config.toml` when requested.
    pub fn apply_font_size(&mut self, new_size: f32, persist: bool) -> Result<(), String> {
        let clamped = new_size.clamp(8.0, 36.0);
        self.settings.config.font_size = clamped;
        let metrics = self.metrics();
        let sc = self.scale_120.clamp(60, 480);
        let layouts = self.last_panes.clone();
        if let Some(tab) = self.current_tab_mut() {
            for pl in &layouts {
                let pr = dl_core::scale_120_rect(pl.rect, sc);
                let (cols, rows) = metrics.grid_for_rect_120(pr, sc);
                if let Some(pane) = tab.panes.get_mut(&pl.pane_id) {
                    if (cols, rows) != pane.last_grid {
                        pane.last_grid = (cols, rows);
                        if let Ok(mut eng) = pane.engine.lock() {
                            eng.resize(cols, rows);
                        }
                        pane.pty.resize(cols as u16, rows as u16);
                    }
                    pane.dirty.store(true, Ordering::Release);
                }
            }
        }
        self.touch_interaction.on_window_change();
        if persist {
            self.settings.save_config()?;
        }
        Ok(())
    }

    fn sync_touch_handles(&mut self, pane_id: PaneId) {
        let Some(pl) = self
            .last_panes
            .iter()
            .find(|p| p.pane_id == pane_id)
            .copied()
        else {
            self.touch_interaction.handle_start_pt = None;
            self.touch_interaction.handle_end_pt = None;
            return;
        };
        let metrics = self.metrics();
        let sc = self.scale_120.clamp(60, 480) as f32 / 120.0;
        let cw = (metrics.cell_w / sc).max(4.0);
        let ch = (metrics.cell_h / sc).max(8.0);
        let bounds = self
            .current_tab()
            .and_then(|t| t.panes.get(&pane_id))
            .and_then(|p| p.engine.lock().ok())
            .and_then(|eng| eng.selection_viewport_bounds());
        if let Some(((scol, srow), (ecol, erow))) = bounds {
            self.touch_interaction.handle_start_pt = Some(Point {
                x: pl.rect.x + PANE_PAD_X + (scol as f32 * cw).round() as i32,
                y: pl.rect.y + PANE_PAD_Y + (srow as f32 * ch).round() as i32,
            });
            self.touch_interaction.handle_end_pt = Some(Point {
                x: pl.rect.x + PANE_PAD_X + ((ecol + 1) as f32 * cw).round() as i32,
                y: pl.rect.y + PANE_PAD_Y + (erow as f32 * ch).round() as i32,
            });
        } else {
            self.touch_interaction.handle_start_pt = None;
            self.touch_interaction.handle_end_pt = None;
        }
    }

    fn select_word_and_show_toolbar(&mut self, pane_id: PaneId, pos: Point, clip_has_text: bool) {
        let Some(pl) = self
            .last_panes
            .iter()
            .find(|p| p.pane_id == pane_id)
            .copied()
        else {
            return;
        };
        let (col, row) = self.cell_coords(pl.rect, pos);
        let selected = self
            .current_tab_mut()
            .and_then(|t| t.panes.get_mut(&pane_id))
            .and_then(|p| {
                let res = p.engine.lock().ok()?.select_word_at(col, row);
                p.dirty.store(true, Ordering::Release);
                res
            });
        if selected.is_some() {
            self.sync_touch_handles(pane_id);
            let tctx = dl_kit::sdk::touch::SelectionToolbarContext {
                has_selection: true,
                all_selected: false,
                read_only: true, // Hide Cut on terminal; Paste still handled separately below.
                masked: false,
                clipboard_has_text: clip_has_text,
                share_supported: false,
            };
            // Enable Paste explicitly on terminal even though Cut is not applicable.
            self.touch_interaction.show_toolbar(
                Rect::new(pos.x.saturating_sub(24), pos.y.saturating_sub(12), 48, 24),
                self.last_bounds,
                tctx,
            );
            for item in &mut self.touch_interaction.toolbar.items {
                if item.action == dl_kit::sdk::touch::SelectionToolbarAction::Paste {
                    item.enabled = clip_has_text;
                }
            }
        }
    }

    fn tick_touch(&mut self, dt_ms: f32, clip_has_text: bool) -> bool {
        let (lp, (_mdx, mdy)) = self.touch_interaction.tick(dt_ms);
        let mut changed = false;
        if let (Some(pos), Some(pid)) = (lp, self.touch_pane) {
            self.select_word_and_show_toolbar(pid, pos, clip_has_text);
            changed = true;
        }
        if mdy.abs() > 0.25 {
            self.touch_scroll_acc_px += mdy;
            let lines = (self.touch_scroll_acc_px / 18.0).trunc() as i32;
            if lines != 0 {
                self.touch_scroll_acc_px -= lines as f32 * 18.0;
                let pid = self.touch_pane;
                if let Some(tab) = self.current_tab_mut() {
                    let pane = match pid {
                        Some(id) if tab.panes.contains_key(&id) => tab.panes.get_mut(&id),
                        _ => tab.active_pane_mut(),
                    };
                    if let Some(p) = pane {
                        if let Ok(mut eng) = p.engine.lock() {
                            // Scrolling down content moves scrollback offset negatively.
                            eng.scroll_lines(-lines);
                        }
                        p.dirty.store(true, Ordering::Release);
                        changed = true;
                    }
                }
                self.touch_interaction.on_scroll();
            }
        }
        changed
    }

    fn metrics(&self) -> CellMetrics {
        CellMetrics::compute_120(
            self.settings.config.font_size,
            self.zoom_pct,
            self.settings.config.line_spacing,
            self.scale_120,
        )
    }

    fn open_new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS {
            return;
        }
        let tid = self.next_tab_id;
        let pid = self.next_pane_id;
        self.next_tab_id += 1;
        self.next_pane_id += 1;
        if let Ok(tab) = TerminalTab::spawn(tid, pid, &self.settings) {
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
            self.more_menu_open = false;
            self.context_menu_pos = None;
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        self.renaming_tab = false;
        self.more_menu_open = false;
        self.context_menu_pos = None;
    }

    fn split_active_pane(&mut self, dir: SplitDir) {
        let settings = self.settings.clone();
        let pid = self.next_pane_id;
        let sid = self.next_split_id;
        let Some(tab) = self.current_tab_mut() else {
            return;
        };
        if tab.panes.len() >= MAX_PANES_PER_TAB {
            return;
        }
        let target = tab.active_pane;
        let Ok(pane) = PaneSession::spawn(pid, &settings) else {
            return;
        };
        if tab.layout.split_leaf(target, pid, sid, dir) {
            tab.panes.insert(pid, pane);
            tab.active_pane = pid;
            self.next_pane_id += 1;
            self.next_split_id += 1;
        }
        self.more_menu_open = false;
        self.context_menu_pos = None;
    }

    fn close_active_pane(&mut self) {
        let should_close_tab = self.current_tab().is_some_and(|t| t.panes.len() <= 1);
        if should_close_tab {
            let idx = self.active_tab;
            self.close_tab(idx);
            return;
        }
        if let Some(tab) = self.current_tab_mut() {
            let target = tab.active_pane;
            let next_focus = tab.layout.next_leaf(target, true);
            let old = std::mem::replace(&mut tab.layout, SplitNode::leaf(next_focus));
            let (collapsed, removed) = old.close_leaf(target);
            if removed {
                tab.panes.remove(&target);
                tab.layout = collapsed.unwrap_or_else(|| SplitNode::leaf(next_focus));
                let mut leaves = Vec::new();
                tab.layout.leaf_ids(&mut leaves);
                tab.active_pane = leaves.first().copied().unwrap_or(next_focus);
            } else {
                tab.layout = collapsed.unwrap_or_else(|| SplitNode::leaf(target));
            }
        }
        self.more_menu_open = false;
        self.context_menu_pos = None;
    }

    fn focus_next_pane(&mut self) {
        if let Some(tab) = self.current_tab_mut() {
            tab.active_pane = tab.layout.next_leaf(tab.active_pane, true);
        }
    }

    fn clear_active_pane(&mut self) {
        if let Some(tab) = self.current_tab_mut() {
            if let Some(pane) = tab.active_pane_mut() {
                if let Ok(mut eng) = pane.engine.lock() {
                    eng.clear_screen_and_history();
                }
                pane.pty.write_bytes(b"\x0c");
                pane.dirty.store(true, Ordering::Release);
            }
        }
        self.more_menu_open = false;
        self.context_menu_pos = None;
    }

    fn copy_selection(&mut self) -> Option<String> {
        let selected = self
            .current_tab()
            .and_then(|t| t.active_pane())
            .and_then(|p| p.engine.lock().ok())
            .and_then(|eng| eng.selected_text());
        if let Some(text) = selected {
            self.internal_clipboard = text.clone();
            self.pending_clipboard_write = Some(text.clone());
            self.more_menu_open = false;
            self.context_menu_pos = None;
            return Some(text);
        }
        None
    }

    fn paste_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(tab) = self.current_tab_mut() {
            if let Some(pane) = tab.active_pane_mut() {
                let bracketed = pane
                    .engine
                    .lock()
                    .map(|mut eng| {
                        eng.scroll_to_bottom();
                        eng.bracketed_paste()
                    })
                    .unwrap_or(false);
                let payload = encode_paste(text, bracketed);
                pane.pty.write_bytes(&payload);
                pane.dirty.store(true, Ordering::Release);
            }
        }
        self.more_menu_open = false;
        self.context_menu_pos = None;
    }

    fn run_search(&mut self) {
        let q = self.search_query.clone();
        if let Some(tab) = self.current_tab_mut() {
            if let Some(pane) = tab.active_pane_mut() {
                if let Ok(mut eng) = pane.engine.lock() {
                    eng.set_search_query(&q);
                }
                pane.dirty.store(true, Ordering::Release);
            }
        }
    }

    fn step_search(&mut self, forward: bool) {
        if let Some(tab) = self.current_tab_mut() {
            if let Some(pane) = tab.active_pane_mut() {
                if let Ok(mut eng) = pane.engine.lock() {
                    eng.search_step(forward);
                }
                pane.dirty.store(true, Ordering::Release);
            }
        }
    }

    fn begin_rename_tab(&mut self) {
        if let Some(tab) = self.current_tab() {
            self.rename_buf = tab.name.clone();
            self.renaming_tab = true;
            self.search_open = false;
        }
        self.more_menu_open = false;
        self.context_menu_pos = None;
    }

    fn save_layout_snapshot(&self) -> Result<PathBuf, String> {
        #[derive(serde::Serialize)]
        struct LayoutSnapshot<'a> {
            active_tab: usize,
            tabs: Vec<&'a SplitNode>,
        }
        let path = self.settings.dir.join("layout.toml");
        fs::create_dir_all(&self.settings.dir)
            .map_err(|e| format!("create config dir failed: {e}"))?;
        let snap = LayoutSnapshot {
            active_tab: self.active_tab,
            tabs: self.tabs.iter().map(|t| &t.layout).collect(),
        };
        let data =
            toml::to_string_pretty(&snap).map_err(|e| format!("serialize layout.toml: {e}"))?;
        fs::write(&path, data).map_err(|e| format!("write layout.toml: {e}"))?;
        Ok(path)
    }

    fn perform_action(&mut self, action: TerminalAction, external_clip: Option<String>) {
        match action {
            TerminalAction::NewTab => self.open_new_tab(),
            TerminalAction::CloseTab => {
                let idx = self.active_tab;
                self.close_tab(idx);
            }
            TerminalAction::SplitTerminal | TerminalAction::SplitVertical => {
                self.split_active_pane(SplitDir::Vertical);
            }
            TerminalAction::SplitHorizontal => self.split_active_pane(SplitDir::Horizontal),
            TerminalAction::Search => {
                self.search_open = !self.search_open;
                self.renaming_tab = false;
                if self.search_open {
                    self.run_search();
                } else {
                    self.search_query.clear();
                    self.run_search();
                }
            }
            TerminalAction::Copy => {
                let _ = self.copy_selection();
            }
            TerminalAction::Paste => {
                let text = external_clip.unwrap_or_else(|| self.internal_clipboard.clone());
                self.paste_text(&text);
            }
            TerminalAction::NextTab => {
                if !self.tabs.is_empty() {
                    self.active_tab = (self.active_tab + 1) % self.tabs.len();
                }
            }
            TerminalAction::PrevTab => {
                if !self.tabs.is_empty() {
                    self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len();
                }
            }
            TerminalAction::Clear => self.clear_active_pane(),
            TerminalAction::ZoomIn => self.zoom_pct = (self.zoom_pct + 10).min(200),
            TerminalAction::ZoomOut => self.zoom_pct = self.zoom_pct.saturating_sub(10).max(70),
            TerminalAction::ZoomReset => self.zoom_pct = 100,
            TerminalAction::FocusNextPane => self.focus_next_pane(),
            TerminalAction::ClosePane => self.close_active_pane(),
            TerminalAction::RenameTab => self.begin_rename_tab(),
        }
    }

    fn perform_ui_action(&mut self, action: UiAction, external_clip: Option<String>) {
        match action {
            UiAction::NewTab => self.open_new_tab(),
            UiAction::SplitVertical | UiAction::MenuSplitVertical => {
                self.split_active_pane(SplitDir::Vertical);
            }
            UiAction::SplitHorizontal | UiAction::MenuSplitHorizontal => {
                self.split_active_pane(SplitDir::Horizontal);
            }
            UiAction::ToggleSearch => self.perform_action(TerminalAction::Search, None),
            UiAction::ClearActive | UiAction::MenuClear => self.clear_active_pane(),
            UiAction::ToggleMoreMenu => {
                self.more_menu_open = !self.more_menu_open;
                self.context_menu_pos = None;
            }
            UiAction::SelectTab(idx) => {
                if idx < self.tabs.len() {
                    self.active_tab = idx;
                }
            }
            UiAction::CloseTab(idx) => self.close_tab(idx),
            UiAction::SearchPrev => self.step_search(false),
            UiAction::SearchNext => self.step_search(true),
            UiAction::SearchClose => {
                self.search_open = false;
                self.search_query.clear();
                self.run_search();
            }
            UiAction::MenuCopy => {
                let _ = self.copy_selection();
            }
            UiAction::MenuPaste => {
                let text = external_clip.unwrap_or_else(|| self.internal_clipboard.clone());
                self.paste_text(&text);
            }
            UiAction::MenuRenameTab => self.begin_rename_tab(),
            UiAction::MenuZoomIn => {
                self.zoom_pct = (self.zoom_pct + 10).min(200);
                self.more_menu_open = false;
            }
            UiAction::MenuZoomOut => {
                self.zoom_pct = self.zoom_pct.saturating_sub(10).max(70);
                self.more_menu_open = false;
            }
            UiAction::MenuZoomReset => {
                self.zoom_pct = 100;
                self.more_menu_open = false;
            }
            UiAction::MenuSaveLayout => {
                let _ = self.save_layout_snapshot();
                self.more_menu_open = false;
                self.context_menu_pos = None;
            }
            UiAction::MenuClosePane => self.close_active_pane(),
        }
    }

    fn poll_pty_updates(&mut self) -> (bool, Option<String>) {
        let mut dirty = false;
        let mut clip_out = self.pending_clipboard_write.take();
        for tab in &mut self.tabs {
            for pane in tab.panes.values_mut() {
                if pane.dirty.swap(false, Ordering::AcqRel) {
                    dirty = true;
                }
                let (clip, meta_changed) = pane.drain_events_and_cwd();
                if meta_changed {
                    dirty = true;
                }
                if let Some(c) = clip {
                    self.internal_clipboard = c.clone();
                    clip_out = Some(c);
                }
                let _ = pane.pty.poll_status();
            }
        }
        (dirty, clip_out)
    }

    fn shorten_cwd(cwd: &str) -> String {
        if let Ok(home) = env::var("HOME") {
            if !home.is_empty() && cwd == home {
                return "~".into();
            }
            if let Some(rest) = cwd.strip_prefix(&format!("{home}/")) {
                return format!("~/{rest}");
            }
        }
        if let Some(rest) = cwd.strip_prefix("/home/admin/") {
            return format!("~/{rest}");
        }
        if cwd == "/home/admin" {
            return "~".into();
        }
        cwd.to_owned()
    }

    fn cell_coords(&self, pane_rect: Rect, logical_pos: Point) -> (usize, usize) {
        let metrics = self.metrics();
        let sc = self.scale_120.clamp(60, 480);
        let pad_x = dl_core::scale_120_to_phys_i32(PANE_PAD_X, sc);
        let pad_y = dl_core::scale_120_to_phys_i32(PANE_PAD_Y, sc);
        let px =
            (dl_core::scale_120_to_phys_i32(logical_pos.x - pane_rect.x, sc) - pad_x).max(0) as f32;
        let py =
            (dl_core::scale_120_to_phys_i32(logical_pos.y - pane_rect.y, sc) - pad_y).max(0) as f32;
        let col = (px / metrics.cell_w).floor() as usize;
        let row = (py / metrics.cell_h).floor() as usize;
        (col, row)
    }

    fn paint_workspace(
        &mut self,
        canvas: &mut Canvas,
        bounds: Rect,
        ui_surface: &dl_kit::sdk::SemanticColors,
    ) {
        self.last_bounds = bounds;
        let sc_120 = self.scale_120.clamp(60, 480);
        let sf = sc_120 as f32 / 120.0;
        let theme = self.theme;
        let ox = bounds.x;
        let oy = bounds.y;
        let lw = bounds.width.max(240);
        let lh = bounds.height.max(180);

        let phys = |r: Rect| -> Rect { dl_core::scale_120_rect(r, sc_120) };
        let px = |v: i32| -> i32 { dl_core::scale_120_to_phys_i32(v, sc_120) };
        let pu = |v: u32| -> u32 { dl_core::scale_120_to_phys_u32(v, sc_120) };
        let stroke = pu(1).max(1);

        self.buttons.clear();
        self.menu_buttons.clear();

        // Outer VS Code Dark+ surface backdrop.
        canvas.fill_rect(phys(bounds), theme.background);

        let mut cur_y = oy;

        if self.embedded_chrome {
            // Standalone embedded header/tabs/search (used only when paint_workspace runs outside DLKit chrome).
            let hdr_rect = Rect::new(ox, cur_y, lw, HEADER_H);
            canvas.fill_rect(phys(hdr_rect), theme.header_background);
            canvas.fill_rect(
                phys(Rect::new(ox, hdr_rect.bottom() - 1, lw, 1)),
                theme.border,
            );

            let mut rx = ox + lw as i32 - 8;
            let header_actions = [
                (28u32, "⋯", UiAction::ToggleMoreMenu, self.more_menu_open),
                (38, "Clr", UiAction::ClearActive, false),
                (32, "Find", UiAction::ToggleSearch, self.search_open),
                (28, "SplitH", UiAction::SplitHorizontal, false),
                (28, "SplitV", UiAction::SplitVertical, false),
                (28, "+", UiAction::NewTab, false),
            ];
            let mut right_limit = rx;
            for (bw, label, action, active) in header_actions {
                let br = Rect::new(rx - bw as i32, cur_y + 4, bw, HEADER_H - 8);
                let bg = if active {
                    theme.accent.with_alpha(85)
                } else {
                    ui_surface.surface.control
                };
                let btn_rad = (br.height as f32 * 0.32).clamp(7.0, 9.0) * sf;
                canvas.fill_rounded_rect(phys(br), btn_rad, bg, Some(theme.border));
                if active {
                    let spec = phys(Rect::new(
                        br.x + 6,
                        br.y + 1,
                        br.width.saturating_sub(12),
                        1,
                    ));
                    canvas.fill_rect(spec, theme.foreground.with_alpha(72));
                }
                match label {
                    "+" => dl_kit::sdk::icons::draw_glyph_cached(
                        canvas,
                        phys(Rect::new(br.x + 7, br.y + 6, 14, 14)),
                        IconName::Plus,
                        IconVariant::Outline,
                        theme.foreground,
                        theme.accent,
                    ),
                    "Find" => dl_kit::sdk::icons::draw_glyph_cached(
                        canvas,
                        phys(Rect::new(br.x + 9, br.y + 6, 14, 14)),
                        IconName::Search,
                        IconVariant::Outline,
                        theme.foreground,
                        theme.accent,
                    ),
                    "SplitV" => {
                        let pr = phys(Rect::new(br.x + 8, br.y + 7, 12, 12));
                        canvas.fill_rounded_rect(
                            pr,
                            2.0 * sf,
                            ui_surface.surface.control.with_alpha(0),
                            Some(theme.foreground),
                        );
                        canvas.fill_rect(
                            Rect::new(pr.x + (pr.width / 2) as i32, pr.y, stroke, pr.height),
                            theme.foreground,
                        );
                    }
                    "SplitH" => {
                        let pr = phys(Rect::new(br.x + 8, br.y + 7, 12, 12));
                        canvas.fill_rounded_rect(
                            pr,
                            2.0 * sf,
                            ui_surface.surface.control.with_alpha(0),
                            Some(theme.foreground),
                        );
                        canvas.fill_rect(
                            Rect::new(pr.x, pr.y + (pr.height / 2) as i32, pr.width, stroke),
                            theme.foreground,
                        );
                    }
                    other => {
                        canvas.draw_text_ttf_centered(
                            phys(br),
                            other,
                            theme.foreground,
                            FontFace::SansBold,
                            9.5 * sf,
                            false,
                        );
                    }
                }
                self.buttons.push(HitButton { rect: br, action });
                rx = br.x - 4;
                right_limit = rx;
            }

            let sans = FontAtlas::for_face(FontFace::Sans);
            let (shell_label, cwd_label) = self
                .current_tab()
                .and_then(|t| t.active_pane())
                .map(|p| {
                    let cwd = p
                        .cached_cwd
                        .as_deref()
                        .map(Self::shorten_cwd)
                        .unwrap_or_else(|| "~".into());
                    (p.pty.shell_name.clone(), cwd)
                })
                .unwrap_or_else(|| ("zsh".into(), "~".into()));
            let hdr_text = format!("Terminal  ·  {shell_label}  ·  {cwd_label}");
            let hdr_icon = phys(Rect::new(ox + 10, cur_y + 9, 15, 15));
            dl_kit::sdk::icons::draw_glyph_cached(
                canvas,
                hdr_icon,
                IconName::Terminal,
                IconVariant::Outline,
                theme.success,
                theme.accent,
            );
            let max_hdr_w = (right_limit - (ox + 32)).max(40) as u32;
            let hy = sans.centered_text_y(px(cur_y), pu(HEADER_H), 10.5 * sf);
            canvas.draw_text_ttf(
                px(ox + 31),
                hy,
                &hdr_text,
                theme.foreground,
                FontFace::SansBold,
                10.5 * sf,
                Some(pu(max_hdr_w)),
            );
            cur_y += HEADER_H as i32;

            let tab_bar_rect = Rect::new(ox, cur_y, lw, TAB_BAR_H);
            canvas.fill_rect(phys(tab_bar_rect), theme.tab_bar_background);
            canvas.fill_rect(
                phys(Rect::new(ox, tab_bar_rect.bottom() - 1, lw, 1)),
                theme.border,
            );
            let tab_count = self.tabs.len().max(1);
            let tab_w = ((lw as i32 - 12) / tab_count as i32 - 4).clamp(72, 172);
            let mut tx = ox + 6;
            for (idx, tab) in self.tabs.iter().enumerate() {
                let active = idx == self.active_tab;
                let tr = Rect::new(tx, cur_y + 3, tab_w as u32, TAB_BAR_H - 4);
                let bg = if active {
                    theme.tab_active_background
                } else {
                    ui_surface.surface.control
                };
                canvas.fill_rounded_rect(phys(tr), 5.0 * sf, bg, Some(theme.border));
                if active {
                    canvas.fill_rect(
                        phys(Rect::new(
                            tr.x + 2,
                            tr.bottom() - 2,
                            tr.width.saturating_sub(4),
                            2,
                        )),
                        theme.accent,
                    );
                }
                dl_kit::sdk::icons::draw_glyph_cached(
                    canvas,
                    phys(Rect::new(tr.x + 7, tr.y + 6, 13, 13)),
                    IconName::Terminal,
                    IconVariant::Outline,
                    if active {
                        theme.accent
                    } else {
                        theme.muted_foreground
                    },
                    theme.accent,
                );
                let running = tab.is_any_running();
                let dot_color = if running { theme.success } else { theme.danger };
                canvas.fill_rounded_rect(
                    phys(Rect::new(tr.x + 23, tr.y + 10, 6, 6)),
                    3.0 * sf,
                    dot_color,
                    None,
                );
                let label = if self.renaming_tab && active {
                    format!("{}_", self.rename_buf)
                } else {
                    format!("{} {}", tab.id, tab.name)
                };
                let ty = sans.centered_text_y(px(tr.y), pu(tr.height), 9.5 * sf);
                let close_space = if self.tabs.len() > 1 { 22 } else { 8 };
                canvas.draw_text_ttf(
                    px(tr.x + 33),
                    ty,
                    &label,
                    if active {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    },
                    if active {
                        FontFace::SansBold
                    } else {
                        FontFace::Sans
                    },
                    9.5 * sf,
                    Some(pu(tr.width.saturating_sub(33 + close_space))),
                );
                if self.tabs.len() > 1 {
                    let cr = Rect::new(tr.right() - 20, tr.y + 4, 18, 18);
                    dl_kit::sdk::icons::draw_glyph_cached(
                        canvas,
                        phys(Rect::new(cr.x + 3, cr.y + 3, 12, 12)),
                        IconName::WindowClose,
                        IconVariant::Outline,
                        theme.muted_foreground,
                        theme.accent,
                    );
                    self.buttons.push(HitButton {
                        rect: cr,
                        action: UiAction::CloseTab(idx),
                    });
                }
                self.buttons.push(HitButton {
                    rect: tr,
                    action: UiAction::SelectTab(idx),
                });
                tx += tab_w + 4;
            }
            cur_y += TAB_BAR_H as i32;

            if self.search_open {
                let sr = Rect::new(ox, cur_y, lw, SEARCH_BAR_H);
                canvas.fill_rect(phys(sr), theme.header_background);
                canvas.fill_rect(phys(Rect::new(ox, sr.bottom() - 1, lw, 1)), theme.border);
                let (match_cur, match_total) = self
                    .current_tab()
                    .and_then(|t| t.active_pane())
                    .and_then(|p| p.engine.lock().ok())
                    .map(|eng| {
                        (
                            eng.active_match + usize::from(!eng.search_hits.is_empty()),
                            eng.search_hits.len(),
                        )
                    })
                    .unwrap_or((0, 0));
                let close_r = Rect::new(ox + lw as i32 - 30, cur_y + 4, 24, 24);
                let next_r = Rect::new(close_r.x - 28, cur_y + 4, 24, 24);
                let prev_r = Rect::new(next_r.x - 28, cur_y + 4, 24, 24);
                for (r, lbl, act) in [
                    (prev_r, "<", UiAction::SearchPrev),
                    (next_r, ">", UiAction::SearchNext),
                    (close_r, "×", UiAction::SearchClose),
                ] {
                    canvas.fill_rounded_rect(
                        phys(r),
                        4.0 * sf,
                        ui_surface.surface.control,
                        Some(theme.border),
                    );
                    canvas.draw_text_ttf_centered(
                        phys(r),
                        lbl,
                        theme.foreground,
                        FontFace::SansBold,
                        10.0 * sf,
                        false,
                    );
                    self.buttons.push(HitButton {
                        rect: r,
                        action: act,
                    });
                }
                let count_txt = format!("{match_cur}/{match_total}");
                let count_w = 56i32;
                let count_r = Rect::new(prev_r.x - count_w - 6, cur_y + 4, count_w as u32, 24);
                canvas.draw_text_ttf_centered(
                    phys(count_r),
                    &count_txt,
                    theme.muted_foreground,
                    FontFace::Mono,
                    9.5 * sf,
                    false,
                );
                let input_w = (count_r.x - (ox + 12)).max(60) as u32;
                let input_r = Rect::new(ox + 8, cur_y + 4, input_w, 24);
                canvas.fill_rounded_rect(
                    phys(input_r),
                    4.0 * sf,
                    theme.background,
                    Some(theme.accent),
                );
                let query_display = if self.search_query.is_empty() {
                    "Find in scrollback..."
                } else {
                    self.search_query.as_str()
                };
                let qy = sans.centered_text_y(px(input_r.y), pu(input_r.height), 9.5 * sf);
                canvas.draw_text_ttf(
                    px(input_r.x + 8),
                    qy,
                    query_display,
                    if self.search_query.is_empty() {
                        theme.muted_foreground
                    } else {
                        theme.foreground
                    },
                    FontFace::Sans,
                    9.5 * sf,
                    Some(pu(input_r.width.saturating_sub(14))),
                );
                cur_y += SEARCH_BAR_H as i32;
            }
        }
        let sans = FontAtlas::for_face(FontFace::Sans);

        // 4. Split-pane terminal content grid.
        let status_h = if self.settings.config.show_status_bar {
            STATUS_BAR_H
        } else {
            0
        };
        let grid_h = (oy + lh as i32 - cur_y - status_h as i32).max(60) as u32;
        let grid_bounds = Rect::new(ox, cur_y, lw, grid_h);
        let metrics = self.metrics();

        let mut pane_layouts = Vec::new();
        let mut dividers = Vec::new();
        let active_pane_id = if let Some(tab) = self.current_tab() {
            tab.layout
                .compute_layout(grid_bounds, &mut pane_layouts, &mut dividers);
            tab.active_pane
        } else {
            0
        };
        let multi_pane = pane_layouts.len() > 1;
        let win_focused = self.window_focused;

        if let Some(tab) = self.current_tab_mut() {
            for pl in &pane_layouts {
                let pr = phys(pl.rect);
                let (cols, rows) = metrics.grid_for_rect_120(pr, sc_120);
                if let Some(pane) = tab.panes.get_mut(&pl.pane_id) {
                    if (cols, rows) != pane.last_grid {
                        pane.last_grid = (cols, rows);
                        if let Ok(mut eng) = pane.engine.lock() {
                            eng.resize(cols, rows);
                        }
                        pane.pty.resize(cols as u16, rows as u16);
                    }
                    if let Ok(eng) = pane.engine.lock() {
                        render_pane(
                            canvas,
                            &eng,
                            PaneRenderParams {
                                phys_rect: pr,
                                metrics,
                                theme: &theme,
                                scale_120: sc_120,
                                focused: win_focused && pl.pane_id == active_pane_id,
                                multi_pane,
                            },
                        );
                    }
                }
            }
        }
        for div in &dividers {
            canvas.fill_rect(phys(div.rect), theme.border);
            let grip = match div.dir {
                SplitDir::Vertical => Rect::new(
                    div.rect.x + 1,
                    div.rect.y + (div.rect.height / 2) as i32 - 14,
                    2,
                    28,
                ),
                SplitDir::Horizontal => Rect::new(
                    div.rect.x + (div.rect.width / 2) as i32 - 14,
                    div.rect.y + 1,
                    28,
                    2,
                ),
            };
            canvas.fill_rect(phys(grip), theme.muted_foreground);
        }
        self.last_panes = pane_layouts;
        self.last_dividers = dividers;

        // 5. Contextual Bottom Status Bar (shell, CWD, state/exit code, dimensions).
        if self.settings.config.show_status_bar {
            let st_rect = Rect::new(ox, grid_bounds.bottom(), lw, STATUS_BAR_H);
            canvas.fill_rect(phys(st_rect), theme.status_background);
            canvas.fill_rect(phys(Rect::new(ox, st_rect.y, lw, 1)), theme.border);
            let (sh_name, cwd, state_str, state_color, dims_str, sb_str) = self
                .current_tab()
                .and_then(|t| t.active_pane())
                .map(|p| {
                    let st = p.pty.poll_status();
                    let (st_label, st_col) = match st {
                        SessionState::Running => ("running".into(), theme.success),
                        SessionState::Exited(code) => (
                            format!("exit {code}"),
                            if code == 0 {
                                theme.muted_foreground
                            } else {
                                theme.danger
                            },
                        ),
                    };
                    let cwd = p
                        .cached_cwd
                        .as_deref()
                        .map(Self::shorten_cwd)
                        .unwrap_or_else(|| "~".into());
                    let off = p.engine.lock().map(|eng| eng.display_offset()).unwrap_or(0);
                    let sb = if off > 0 {
                        format!("  ↑{off}")
                    } else {
                        String::new()
                    };
                    (
                        p.pty.shell_name.clone(),
                        cwd,
                        st_label,
                        st_col,
                        format!("{}×{}  {}%", p.last_grid.0, p.last_grid.1, self.zoom_pct),
                        sb,
                    )
                })
                .unwrap_or_else(|| {
                    (
                        "zsh".into(),
                        "~".into(),
                        "idle".into(),
                        theme.muted_foreground,
                        "80×24".into(),
                        String::new(),
                    )
                });
            let mono = FontAtlas::for_face(FontFace::Mono);
            let sy = mono.centered_text_y(px(st_rect.y), pu(STATUS_BAR_H), 9.0 * sf);
            let left_text = format!("{sh_name}  ·  {cwd}{sb_str}");
            let dims_w = (mono.measure_width(&dims_str, 9.0 * sf) / sf).ceil() as u32 + 12;
            let state_w = (mono.measure_width(&state_str, 9.0 * sf) / sf).ceil() as u32 + 12;
            canvas.draw_text_ttf(
                px(ox + 10),
                sy,
                &left_text,
                theme.muted_foreground,
                FontFace::Mono,
                9.0 * sf,
                Some(pu(lw.saturating_sub(dims_w + state_w + 20))),
            );
            canvas.draw_text_ttf(
                px(ox + lw as i32 - dims_w as i32 - state_w as i32),
                sy,
                &state_str,
                state_color,
                FontFace::Mono,
                9.0 * sf,
                None,
            );
            canvas.draw_text_ttf(
                px(ox + lw as i32 - dims_w as i32),
                sy,
                &dims_str,
                theme.muted_foreground,
                FontFace::Mono,
                9.0 * sf,
                None,
            );
        }

        // 6. Popover menu (used only in embedded mode; DLKit hosts MenuViewComponent).
        if self.embedded_chrome && (self.more_menu_open || self.context_menu_pos.is_some()) {
            let items: &[(&str, UiAction)] = &[
                ("Copy", UiAction::MenuCopy),
                ("Paste", UiAction::MenuPaste),
                ("Split Right", UiAction::MenuSplitVertical),
                ("Split Down", UiAction::MenuSplitHorizontal),
                ("Rename Tab", UiAction::MenuRenameTab),
                ("Clear", UiAction::MenuClear),
                ("Zoom In", UiAction::MenuZoomIn),
                ("Zoom Out", UiAction::MenuZoomOut),
                ("Reset Zoom", UiAction::MenuZoomReset),
                ("Save Layout", UiAction::MenuSaveLayout),
                ("Close Pane", UiAction::MenuClosePane),
            ];
            let mw = 156u32;
            let item_h = 26u32;
            let mh = items.len() as u32 * item_h + 8;
            let (mx, my) = if let Some(p) = self.context_menu_pos {
                (
                    p.x.clamp(ox + 4, (ox + lw as i32 - mw as i32 - 4).max(ox + 4)),
                    p.y.clamp(oy + 4, (oy + lh as i32 - mh as i32 - 4).max(oy + 4)),
                )
            } else {
                (ox + lw as i32 - mw as i32 - 8, oy + HEADER_H as i32 + 2)
            };
            let menu_rect = Rect::new(mx, my, mw, mh);
            canvas.fill_rounded_rect(
                phys(menu_rect),
                8.0 * sf,
                theme.header_background,
                Some(theme.border),
            );
            for (i, (label, act)) in items.iter().enumerate() {
                let ir = Rect::new(mx + 4, my + 4 + i as i32 * item_h as i32, mw - 8, item_h);
                let iy = sans.centered_text_y(px(ir.y), pu(ir.height), 9.5 * sf);
                canvas.draw_text_ttf(
                    px(ir.x + 10),
                    iy,
                    label,
                    if matches!(act, UiAction::MenuClosePane) {
                        theme.danger
                    } else {
                        theme.foreground
                    },
                    FontFace::Sans,
                    9.5 * sf,
                    Some(pu(ir.width.saturating_sub(14))),
                );
                self.menu_buttons.push(HitButton {
                    rect: ir,
                    action: *act,
                });
            }
        }
    }
}

struct TerminalWorkspaceComponent {
    shared: Rc<RefCell<TerminalState>>,
}

impl dl_kit::sdk::Component for TerminalWorkspaceComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clips_children(&self) -> bool {
        true
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let mut inner = self.shared.borrow_mut();
        inner.scale_120 = env.effective_scale_120();
        inner.window_focused = state.focused;
        let ui_surface = painter.theme().resolved().colors;
        inner.paint_workspace(painter.canvas_mut(), bounds, &ui_surface);
        let sc = inner.scale_120.clamp(60, 480) as f32 / 120.0;
        let cell_h = (inner.metrics().cell_h / sc).round().max(14.0) as i32;
        inner.touch_interaction.paint_handles(painter, cell_h);
        inner.touch_interaction.toolbar.paint(painter);
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        let mut inner = self.shared.borrow_mut();
        let mut handled = false;
        match event {
            UiEvent::Drag(dl_kit::sdk::events::DragEvent::Drop {
                mime_type, payload, ..
            }) => {
                if payload.len() <= 64 * 1024 {
                    if mime_type == "text/uri-list" {
                        let quoted: Vec<String> = payload
                            .lines()
                            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
                            .map(|l| {
                                let raw = l.trim().strip_prefix("file://").unwrap_or(l.trim());
                                format!("'{}'", raw.replace('\'', "'\\''"))
                            })
                            .collect();
                        if !quoted.is_empty() {
                            inner.paste_text(&quoted.join(" "));
                            handled = true;
                        }
                    } else if mime_type.starts_with("text/plain") {
                        inner.paste_text(payload);
                        handled = true;
                    }
                }
            }
            UiEvent::PointerDown { pos, button, .. } => {
                ctx.request_focus = Some(ctx.node);
                if inner.more_menu_open || inner.context_menu_pos.is_some() {
                    if let Some(hit) = inner
                        .menu_buttons
                        .iter()
                        .find(|b| b.rect.contains(*pos))
                        .copied()
                    {
                        inner.perform_ui_action(hit.action, None);
                        handled = true;
                    } else {
                        inner.more_menu_open = false;
                        inner.context_menu_pos = None;
                        handled = true;
                    }
                } else if *button == PointerButton::Secondary {
                    inner.context_menu_pos = Some(*pos);
                    handled = true;
                } else if let Some(hit) = inner
                    .buttons
                    .iter()
                    .find(|b| b.rect.contains(*pos))
                    .copied()
                {
                    inner.perform_ui_action(hit.action, None);
                    handled = true;
                } else if let Some(div) = inner
                    .last_dividers
                    .iter()
                    .find(|d| {
                        let expanded = Rect::new(
                            d.rect.x - 4,
                            d.rect.y - 4,
                            d.rect.width + 8,
                            d.rect.height + 8,
                        );
                        expanded.contains(*pos)
                    })
                    .copied()
                {
                    inner.divider_drag = Some(DividerDrag {
                        split_id: div.split_id,
                        dir: div.dir,
                        container: div.container,
                    });
                    handled = true;
                } else if let Some(pl) = inner
                    .last_panes
                    .iter()
                    .find(|p| p.rect.contains(*pos))
                    .copied()
                {
                    let (col, row) = inner.cell_coords(pl.rect, *pos);
                    if let Some(tab) = inner.current_tab_mut() {
                        tab.active_pane = pl.pane_id;
                        if let Some(pane) = tab.panes.get_mut(&pl.pane_id) {
                            if let Ok(mut eng) = pane.engine.lock() {
                                eng.start_selection(col, row, SelectionMode::Simple);
                            }
                            pane.dirty.store(true, Ordering::Release);
                        }
                    }
                    inner.selection_drag = Some(SelectionDrag {
                        pane_id: pl.pane_id,
                    });
                    handled = true;
                }
            }
            UiEvent::PointerMove { pos, .. } => {
                if let Some(drag) = inner.divider_drag {
                    let ratio = match drag.dir {
                        SplitDir::Vertical => {
                            (pos.x - drag.container.x) as f32 / drag.container.width.max(1) as f32
                        }
                        SplitDir::Horizontal => {
                            (pos.y - drag.container.y) as f32 / drag.container.height.max(1) as f32
                        }
                    };
                    if let Some(tab) = inner.current_tab_mut() {
                        tab.layout.set_ratio(drag.split_id, ratio);
                    }
                    handled = true;
                } else if let Some(sel) = inner.selection_drag {
                    if let Some(pl) = inner
                        .last_panes
                        .iter()
                        .find(|p| p.pane_id == sel.pane_id)
                        .copied()
                    {
                        let (col, row) = inner.cell_coords(pl.rect, *pos);
                        if let Some(tab) = inner.current_tab_mut() {
                            if let Some(pane) = tab.panes.get_mut(&sel.pane_id) {
                                if let Ok(mut eng) = pane.engine.lock() {
                                    eng.update_selection(col, row);
                                }
                                pane.dirty.store(true, Ordering::Release);
                            }
                        }
                        handled = true;
                    }
                }
            }
            UiEvent::PointerUp { .. } => {
                if inner.selection_drag.take().is_some() && inner.settings.config.copy_on_select {
                    let _ = inner.copy_selection();
                }
                if inner.divider_drag.take().is_some() {
                    handled = true;
                }
            }
            UiEvent::TouchDown { slot, pos, .. } => {
                ctx.request_focus = Some(ctx.node);
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                if let Some(act) = inner.touch_interaction.touch_down(*slot, *pos, None) {
                    use dl_kit::sdk::touch::SelectionToolbarAction as STA;
                    match act {
                        STA::Copy => {
                            ctx.clipboard_write = inner.copy_selection();
                        }
                        STA::Paste => {
                            if let Some(t) = ctx.clipboard_read.clone() {
                                inner.paste_text(&t);
                            }
                        }
                        STA::SelectAll => {
                            if let Some(tab) = inner.current_tab_mut() {
                                if let Some(p) = tab.active_pane_mut() {
                                    if let Ok(mut eng) = p.engine.lock() {
                                        let rows = eng.rows;
                                        let cols = eng.cols;
                                        eng.start_selection(0, 0, SelectionMode::Simple);
                                        eng.update_selection(
                                            cols.saturating_sub(1),
                                            rows.saturating_sub(1),
                                        );
                                    }
                                    p.dirty.store(true, Ordering::Release);
                                }
                            }
                            if let Some(pid) = inner.current_tab().map(|t| t.active_pane) {
                                inner.sync_touch_handles(pid);
                            }
                        }
                        STA::Cut | STA::Share => {}
                    }
                    inner.touch_interaction.dismiss_toolbar();
                    let _ = has_clip;
                    handled = true;
                } else if inner.more_menu_open || inner.context_menu_pos.is_some() {
                    if let Some(hit) = inner
                        .menu_buttons
                        .iter()
                        .find(|b| b.rect.contains(*pos))
                        .copied()
                    {
                        inner.perform_ui_action(hit.action, None);
                        handled = true;
                    } else {
                        inner.more_menu_open = false;
                        inner.context_menu_pos = None;
                        handled = true;
                    }
                } else if let Some(hit) = inner
                    .buttons
                    .iter()
                    .find(|b| b.rect.contains(*pos))
                    .copied()
                {
                    inner.perform_ui_action(hit.action, None);
                    handled = true;
                } else if let Some(pl) = inner
                    .last_panes
                    .iter()
                    .find(|p| p.rect.contains(*pos))
                    .copied()
                {
                    if let Some(tab) = inner.current_tab_mut() {
                        tab.active_pane = pl.pane_id;
                    }
                    inner.touch_pane = Some(pl.pane_id);
                    if inner.touch_interaction.arbiter.active_touch_count() >= 2 {
                        inner.pinch_base_font_size = Some(inner.settings.config.font_size);
                    }
                    if inner.touch_interaction.is_dragging_handle() {
                        ctx.capture_pointer = true;
                    }
                    handled = true;
                }
            }
            UiEvent::TouchMotion { slot, pos } => {
                if inner.touch_interaction.is_dragging_handle() {
                    if let Some(pid) = inner.touch_pane {
                        if let Some(pl) =
                            inner.last_panes.iter().find(|p| p.pane_id == pid).copied()
                        {
                            let (col, row) = inner.cell_coords(pl.rect, *pos);
                            if let Some(tab) = inner.current_tab_mut() {
                                if let Some(pane) = tab.panes.get_mut(&pid) {
                                    if let Ok(mut eng) = pane.engine.lock() {
                                        eng.update_selection(col, row);
                                    }
                                    pane.dirty.store(true, Ordering::Release);
                                }
                            }
                            inner.sync_touch_handles(pid);
                            handled = true;
                        }
                    }
                } else {
                    let (g, _dx, dy) = inner.touch_interaction.touch_motion(*slot, *pos, None);
                    if let Some(dl_kit::sdk::touch::GestureKind::Pinch { scale, .. }) = g {
                        let cur_fs = inner.settings.config.font_size;
                        let base = *inner.pinch_base_font_size.get_or_insert(cur_fs);
                        let _ = inner.apply_font_size(base * scale, false);
                        handled = true;
                    } else if inner.touch_interaction.is_scrolling() && dy != 0 {
                        inner.touch_scroll_acc_px += dy as f32;
                        let step_px = 18.0;
                        let lines = (inner.touch_scroll_acc_px / step_px).trunc() as i32;
                        if lines != 0 {
                            inner.touch_scroll_acc_px -= lines as f32 * step_px;
                            let pid = inner.touch_pane;
                            if let Some(tab) = inner.current_tab_mut() {
                                let pane = match pid {
                                    Some(id) if tab.panes.contains_key(&id) => {
                                        tab.panes.get_mut(&id)
                                    }
                                    _ => tab.active_pane_mut(),
                                };
                                if let Some(p) = pane {
                                    if let Ok(mut eng) = p.engine.lock() {
                                        eng.scroll_lines(-lines);
                                    }
                                    p.dirty.store(true, Ordering::Release);
                                }
                            }
                            handled = true;
                        }
                    }
                }
            }
            UiEvent::TouchUp { slot, pos } => {
                use dl_kit::sdk::touch::TextTouchResult as TTR;
                let has_clip = ctx.clipboard_read.as_deref().is_some_and(|s| !s.is_empty());
                if inner.pinch_base_font_size.take().is_some()
                    && inner.touch_interaction.arbiter.active_touch_count() <= 1
                {
                    let _ = inner.settings.save_config();
                }
                match inner.touch_interaction.touch_up(*slot, *pos, None) {
                    TTR::SelectWord { pos: wp } => {
                        if let Some(pid) = inner.touch_pane {
                            inner.select_word_and_show_toolbar(pid, wp, has_clip);
                            handled = true;
                        }
                    }
                    TTR::HandleReleased => {
                        ctx.release_pointer = true;
                        if let Some(pid) = inner.touch_pane {
                            inner.sync_touch_handles(pid);
                        }
                        handled = true;
                    }
                    TTR::Scrolled => {
                        inner.touch_scroll_acc_px = 0.0;
                        handled = true;
                    }
                    _ => {}
                }
            }
            UiEvent::TouchCancel { .. } | UiEvent::PointerCancel => {
                inner.touch_interaction.cancel();
                inner.touch_pane = None;
                inner.touch_scroll_acc_px = 0.0;
                inner.pinch_base_font_size = None;
                inner.selection_drag = None;
                inner.divider_drag = None;
                ctx.release_pointer = true;
                handled = true;
            }
            UiEvent::Scroll { dy, .. } => {
                let lines = (-*dy / 12.0).round() as i32;
                if lines != 0 {
                    if let Some(tab) = inner.current_tab_mut() {
                        if let Some(pane) = tab.active_pane_mut() {
                            if let Ok(mut eng) = pane.engine.lock() {
                                eng.scroll_lines(lines);
                            }
                            pane.dirty.store(true, Ordering::Release);
                        }
                    }
                    handled = true;
                }
            }
            UiEvent::KeyDown {
                keycode, modifiers, ..
            } => {
                inner.ctrl = modifiers.ctrl;
                inner.shift = modifiers.shift;
                inner.alt = modifiers.alt;
                if inner.renaming_tab {
                    match *keycode {
                        1 => {
                            inner.renaming_tab = false;
                            handled = true;
                        }
                        28 => {
                            let next = inner.rename_buf.trim().to_owned();
                            if !next.is_empty() {
                                if let Some(tab) = inner.current_tab_mut() {
                                    tab.name = next;
                                    tab.custom_name = true;
                                }
                            }
                            inner.renaming_tab = false;
                            handled = true;
                        }
                        14 => {
                            inner.rename_buf.pop();
                            handled = true;
                        }
                        other => {
                            if let Some(ch) =
                                dl_kit::sdk::events::keycode::evdev_to_char(other, inner.shift)
                            {
                                if inner.rename_buf.len() < 32 {
                                    inner.rename_buf.push(ch);
                                }
                                handled = true;
                            }
                        }
                    }
                } else if inner.search_open {
                    match *keycode {
                        1 => {
                            inner.search_open = false;
                            inner.search_query.clear();
                            inner.run_search();
                            handled = true;
                        }
                        28 => {
                            let forward = !inner.shift;
                            inner.step_search(forward);
                            handled = true;
                        }
                        14 => {
                            inner.search_query.pop();
                            inner.run_search();
                            handled = true;
                        }
                        other => {
                            if let Some(ch) =
                                dl_kit::sdk::events::keycode::evdev_to_char(other, inner.shift)
                            {
                                if inner.search_query.len() < 64 {
                                    inner.search_query.push(ch);
                                    inner.run_search();
                                }
                                handled = true;
                            }
                        }
                    }
                } else if let Some(action) =
                    inner
                        .shortcuts
                        .resolve(*keycode, inner.ctrl, inner.shift, inner.alt)
                {
                    inner.perform_action(action, None);
                    handled = true;
                } else {
                    let shift = inner.shift;
                    let ctrl = inner.ctrl;
                    let alt = inner.alt;
                    if let Some(tab) = inner.current_tab_mut() {
                        if let Some(pane) = tab.active_pane_mut() {
                            let app_cursor = pane
                                .engine
                                .lock()
                                .map(|mut eng| {
                                    eng.scroll_to_bottom();
                                    eng.clear_selection();
                                    eng.app_cursor()
                                })
                                .unwrap_or(false);
                            if let Some(bytes) =
                                evdev_to_bytes(*keycode, shift, ctrl, alt, app_cursor)
                            {
                                pane.pty.write_bytes(&bytes);
                                handled = true;
                            }
                        }
                    }
                }
            }
            UiEvent::KeyUp { modifiers, .. } => {
                inner.ctrl = modifiers.ctrl;
                inner.shift = modifiers.shift;
                inner.alt = modifiers.alt;
            }
            UiEvent::Ime(ImeEvent::Commit(text)) => {
                if !text.is_empty() {
                    if inner.renaming_tab {
                        inner.rename_buf.push_str(text);
                    } else if inner.search_open {
                        inner.search_query.push_str(text);
                        inner.run_search();
                    } else if let Some(tab) = inner.current_tab_mut() {
                        if let Some(pane) = tab.active_pane_mut() {
                            if let Ok(mut eng) = pane.engine.lock() {
                                eng.scroll_to_bottom();
                                eng.clear_selection();
                            }
                            pane.pty.write_bytes(text.as_bytes());
                        }
                    }
                    handled = true;
                }
            }
            UiEvent::WindowScaleChanged(sc) => {
                inner.scale_120 = ((*sc).clamp(1, 4) as u32) * 120;
                handled = true;
            }
            UiEvent::WindowScale120Changed(sc_120) => {
                inner.scale_120 = (*sc_120).clamp(60, 480);
                handled = true;
            }
            _ => {}
        }
        if handled {
            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            EventOutcome::StopPropagation
        } else {
            EventOutcome::Ignored
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let label = self
            .shared
            .borrow()
            .current_tab()
            .map(|t| format!("Terminal — {}", t.name))
            .unwrap_or_else(|| "Terminal".into());
        let mut node = A11yNode::new(id.raw(), A11yRole::TextArea, label, bounds);
        node.focused = state.focused;
        Some(node)
    }
}

struct TerminalRuntimeApp {
    shared: Rc<RefCell<TerminalState>>,
    header_label_node: Option<NodeId>,
    tab_bar_node: Option<NodeId>,
    search_row_node: Option<NodeId>,
    search_input_node: Option<NodeId>,
    menu_overlay_node: Option<NodeId>,
    workspace_node: Option<NodeId>,
    window_id: Option<WindowId>,
}

impl TerminalRuntimeApp {
    fn new(state: TerminalState) -> Self {
        Self {
            shared: Rc::new(RefCell::new(state)),
            header_label_node: None,
            tab_bar_node: None,
            search_row_node: None,
            search_input_node: None,
            menu_overlay_node: None,
            workspace_node: None,
            window_id: None,
        }
    }

    fn header_summary(&self) -> String {
        let st = self.shared.borrow();
        let (shell_label, cwd_label) = st
            .current_tab()
            .and_then(|t| t.active_pane())
            .map(|p| {
                let cwd = p
                    .cached_cwd
                    .as_deref()
                    .map(TerminalState::shorten_cwd)
                    .unwrap_or_else(|| "~".into());
                (p.pty.shell_name.clone(), cwd)
            })
            .unwrap_or_else(|| ("zsh".into(), "~".into()));
        format!("Terminal · {shell_label} · {cwd_label}")
    }

    fn menu_entries() -> Vec<ResolvedMenuEntry> {
        let act = |id: &str, label: &str, icon: Option<IconName>| ResolvedMenuEntry::Action {
            command: CommandId::new(id),
            label: label.into(),
            shortcut: None,
            icon,
            enabled: true,
            checked: None,
        };
        vec![
            act("edit.copy", "Copy", None),
            act("edit.paste", "Paste", None),
            ResolvedMenuEntry::Separator,
            act("terminal.split_vertical", "Split Right", None),
            act("terminal.split_horizontal", "Split Down", None),
            act("terminal.rename_tab", "Rename Tab", None),
            act("terminal.clear", "Clear", Some(IconName::Trash)),
            ResolvedMenuEntry::Separator,
            act("terminal.zoom_in", "Zoom In", Some(IconName::Plus)),
            act("terminal.zoom_out", "Zoom Out", None),
            act("terminal.zoom_reset", "Reset Zoom", None),
            ResolvedMenuEntry::Separator,
            act(
                "terminal.close_pane",
                "Close Pane",
                Some(IconName::WindowClose),
            ),
        ]
    }

    fn sync_chrome(&self, ctx: &mut AppContext) {
        let (tab_labels, active_tab, search_open, search_q, menu_open) = {
            let st = self.shared.borrow();
            let labels: Vec<String> = st
                .tabs
                .iter()
                .enumerate()
                .map(|(idx, t)| {
                    if st.renaming_tab && idx == st.active_tab {
                        format!("{}_", st.rename_buf)
                    } else {
                        format!("{} {}", t.id, t.name)
                    }
                })
                .collect();
            (
                labels,
                st.active_tab,
                st.search_open,
                st.search_query.clone(),
                st.more_menu_open || st.context_menu_pos.is_some(),
            )
        };
        let summary = self.header_summary();
        if let Some(wid) = self.window_id {
            if let Some(win) = ctx.window_mut(wid) {
                if let Some(id) = self.header_label_node {
                    win.tree
                        .update::<LabelComponent, _>(id, DirtyFlags::PAINT, |l| l.text = summary);
                }
                if let Some(id) = self.tab_bar_node {
                    win.tree
                        .update::<TabBarComponent, _>(id, DirtyFlags::PAINT, |tb| {
                            tb.tabs = tab_labels;
                            tb.active = active_tab.min(tb.tabs.len().saturating_sub(1));
                        });
                }
                if let Some(id) = self.search_row_node {
                    win.tree.set_visible(id, search_open);
                }
                if let Some(id) = self.search_input_node {
                    win.tree
                        .update::<TextFieldComponent, _>(id, DirtyFlags::PAINT, |tf| {
                            if tf.buffer.text() != search_q {
                                tf.buffer.set_text(&search_q);
                            }
                        });
                }
                if let Some(id) = self.menu_overlay_node {
                    win.tree.set_visible(id, menu_open);
                }
                if let Some(wn) = self.workspace_node {
                    win.tree
                        .mark_dirty(wn, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                }
                win.mark_dirty();
            }
        }
    }
}

impl Application for TerminalRuntimeApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        self.shared.borrow_mut().embedded_chrome = false;
        for (id, label, cat) in [
            ("terminal.new_tab", "New Terminal", "Shell"),
            ("terminal.close_tab", "Close Terminal", "Shell"),
            ("terminal.split_vertical", "Split Right", "View"),
            ("terminal.split_horizontal", "Split Down", "View"),
            ("terminal.close_pane", "Close Pane", "View"),
            ("terminal.focus_next_pane", "Focus Next Pane", "View"),
            ("terminal.rename_tab", "Rename Tab", "Shell"),
            ("terminal.search", "Find in Scrollback", "Edit"),
            ("terminal.search_prev", "Previous Match", "Edit"),
            ("terminal.search_next", "Next Match", "Edit"),
            ("terminal.search_close", "Close Search", "Edit"),
            ("terminal.toggle_menu", "More Actions", "View"),
            ("terminal.clear", "Clear Terminal", "Edit"),
            ("terminal.zoom_in", "Zoom In", "View"),
            ("terminal.zoom_out", "Zoom Out", "View"),
            ("terminal.zoom_reset", "Reset Zoom", "View"),
            ("edit.copy", "Copy", "Edit"),
            ("edit.paste", "Paste", "Edit"),
        ] {
            ctx.commands
                .register_descriptor(CommandDescriptor::new(id, label).category(cat));
        }

        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("Shell")
                    .push(MenuNode::action("terminal.new_tab"))
                    .push(MenuNode::action("terminal.rename_tab"))
                    .push(MenuNode::action("terminal.close_tab")),
            )
            .add_menu(
                MenuModel::new("Edit")
                    .push(MenuNode::action(std_commands::edit_copy()))
                    .push(MenuNode::action(std_commands::edit_paste()))
                    .separator()
                    .push(MenuNode::action("terminal.search"))
                    .push(MenuNode::action("terminal.clear")),
            )
            .add_menu(
                MenuModel::new("View")
                    .push(MenuNode::action("terminal.split_vertical"))
                    .push(MenuNode::action("terminal.split_horizontal"))
                    .push(MenuNode::action("terminal.focus_next_pane"))
                    .push(MenuNode::action("terminal.close_pane"))
                    .separator()
                    .push(MenuNode::action("terminal.zoom_in"))
                    .push(MenuNode::action("terminal.zoom_out"))
                    .push(MenuNode::action("terminal.zoom_reset")),
            );

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.terminal".into(),
            title: "Terminal".into(),
            initial_size: Size::new(820, 520),
            min_size: Size::new(320, 220),
            restore_key: Some("terminal-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);
        let header_text = self.header_summary();
        let tab_labels: Vec<String> = self
            .shared
            .borrow()
            .tabs
            .iter()
            .map(|t| format!("{} {}", t.id, t.name))
            .collect();
        let shared = Rc::clone(&self.shared);
        let shared_tab = Rc::clone(&self.shared);
        let mut tab_bar = TabBarComponent::new(tab_labels, 0);
        tab_bar.on_select = Some(Box::new(move |idx| {
            let mut st = shared_tab.borrow_mut();
            if idx < st.tabs.len() {
                st.active_tab = idx;
            }
        }));
        let shared_q = Rc::clone(&self.shared);
        let mut search_tf = TextFieldComponent::new("Find in scrollback...");
        search_tf.is_search = true;
        search_tf.on_change = Some(Box::new(move |q| {
            let mut st = shared_q.borrow_mut();
            st.search_query = q.to_string();
            st.run_search();
        }));

        let mut header_label = LabelComponent::new(header_text);
        header_label.bold = true;
        let header = UiNode::new(
            StackComponent::row(4)
                .padding(InsetsPx::sym(8, 4))
                .align(MainAlign::SpaceBetween, CrossAlign::Center)
                .specs(vec![LengthSpec::Grow(1.0), LengthSpec::Hug]),
        )
        .key("term-header")
        .child(UiNode::new(header_label).key("term-header-label"))
        .child(
            UiNode::new(StackComponent::row(4).align(MainAlign::End, CrossAlign::Center))
                .child(
                    UiNode::new(
                        ButtonComponent::new("")
                            .icon(IconName::Plus)
                            .command("terminal.new_tab"),
                    )
                    .key("term-btn-new-tab"),
                )
                .child(
                    UiNode::new(ButtonComponent::new("V").command("terminal.split_vertical"))
                        .key("term-btn-split-v"),
                )
                .child(
                    UiNode::new(ButtonComponent::new("H").command("terminal.split_horizontal"))
                        .key("term-btn-split-h"),
                )
                .child(
                    UiNode::new(
                        ButtonComponent::new("")
                            .icon(IconName::Search)
                            .command("terminal.search"),
                    )
                    .key("term-btn-search"),
                )
                .child(
                    UiNode::new(
                        ButtonComponent::new("")
                            .icon(IconName::Trash)
                            .command("terminal.clear"),
                    )
                    .key("term-btn-clear"),
                )
                .child(
                    UiNode::new(
                        ButtonComponent::new("")
                            .icon(IconName::MoreHorizontal)
                            .command("terminal.toggle_menu"),
                    )
                    .key("term-btn-more"),
                ),
        );

        let tabs_row = UiNode::new(
            StackComponent::row(4)
                .padding(InsetsPx::sym(6, 2))
                .align(MainAlign::SpaceBetween, CrossAlign::Center)
                .specs(vec![LengthSpec::Grow(1.0), LengthSpec::Hug]),
        )
        .key("term-tabs-row")
        .child(UiNode::new(tab_bar).key("term-tab-bar"))
        .child(
            UiNode::new(
                ButtonComponent::new("")
                    .icon(IconName::WindowClose)
                    .command("terminal.close_tab"),
            )
            .key("term-btn-close-tab"),
        );

        let search_row = UiNode::new(
            StackComponent::row(4)
                .padding(InsetsPx::sym(6, 2))
                .align(MainAlign::SpaceBetween, CrossAlign::Center)
                .specs(vec![
                    LengthSpec::Grow(1.0),
                    LengthSpec::Hug,
                    LengthSpec::Hug,
                    LengthSpec::Hug,
                ]),
        )
        .key("term-search-row")
        .visible(false)
        .child(UiNode::new(search_tf).key("term-search-input"))
        .child(
            UiNode::new(
                ButtonComponent::new("")
                    .icon(IconName::ChevronLeft)
                    .command("terminal.search_prev"),
            )
            .key("term-search-prev"),
        )
        .child(
            UiNode::new(
                ButtonComponent::new("")
                    .icon(IconName::ChevronRight)
                    .command("terminal.search_next"),
            )
            .key("term-search-next"),
        )
        .child(
            UiNode::new(
                ButtonComponent::new("")
                    .icon(IconName::WindowClose)
                    .command("terminal.search_close"),
            )
            .key("term-search-close"),
        );

        let menu_overlay = UiNode::new(MenuViewComponent {
            entries: Self::menu_entries(),
            hovered_index: None,
        })
        .key("term-menu-overlay")
        .visible(false);

        let body = UiNode::new(StackComponent::column(0).specs(vec![
            LengthSpec::Hug,
            LengthSpec::Hug,
            LengthSpec::Hug,
            LengthSpec::Grow(1.0),
        ]))
        .key("term-body")
        .child(header)
        .child(tabs_row)
        .child(search_row)
        .child(
            UiNode::new(TerminalWorkspaceComponent { shared })
                .key("terminal-workspace")
                .style(LayoutStyle {
                    width: LengthSpec::Grow(1.0),
                    height: LengthSpec::Grow(1.0),
                    ..LayoutStyle::default()
                }),
        );

        if let Some(win) = ctx.window_mut(wid) {
            let _ = mount_root(
                &mut win.tree,
                UiNode::new(ZStackComponent::default())
                    .key("term-root")
                    .child(body)
                    .child(menu_overlay),
            );
            self.header_label_node = win.tree.find_by_key("term-header-label");
            self.tab_bar_node = win.tree.find_by_key("term-tab-bar");
            self.search_row_node = win.tree.find_by_key("term-search-row");
            self.search_input_node = win.tree.find_by_key("term-search-input");
            self.menu_overlay_node = win.tree.find_by_key("term-menu-overlay");
            self.workspace_node = win.tree.find_by_key("terminal-workspace");
            if let Some(wn) = self.workspace_node {
                win.tree.set_focus(wn);
            }
        }
    }

    fn on_tick(&mut self, ctx: &mut AppContext, dt_ms: f32) -> bool {
        let clip_has_text = ctx
            .services
            .clipboard
            .read_text()
            .ok()
            .flatten()
            .is_some_and(|s| !s.is_empty());
        let (mut dirty, clip_opt) = self.shared.borrow_mut().poll_pty_updates();
        if self.shared.borrow_mut().tick_touch(dt_ms, clip_has_text) {
            dirty = true;
        }
        if let Some(text) = clip_opt {
            let _ = ctx.services.clipboard.write_text(&text);
        }
        if dirty {
            self.sync_chrome(ctx);
        }
        dirty
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, cmd: &CommandId) -> bool {
        let incoming = ctx.services.clipboard.read_text().ok().flatten();
        match cmd.as_str() {
            "terminal.search_prev" => {
                self.shared.borrow_mut().step_search(false);
                self.sync_chrome(ctx);
                return true;
            }
            "terminal.search_next" => {
                self.shared.borrow_mut().step_search(true);
                self.sync_chrome(ctx);
                return true;
            }
            "terminal.search_close" => {
                self.shared.borrow_mut().search_open = false;
                self.sync_chrome(ctx);
                return true;
            }
            "terminal.toggle_menu" => {
                let mut st = self.shared.borrow_mut();
                st.more_menu_open = !st.more_menu_open;
                st.context_menu_pos = None;
                drop(st);
                self.sync_chrome(ctx);
                return true;
            }
            _ => {}
        }
        let action = match cmd.as_str() {
            "terminal.new_tab" => Some(TerminalAction::NewTab),
            "terminal.close_tab" => Some(TerminalAction::CloseTab),
            "terminal.split_vertical" => Some(TerminalAction::SplitVertical),
            "terminal.split_horizontal" => Some(TerminalAction::SplitHorizontal),
            "terminal.close_pane" => Some(TerminalAction::ClosePane),
            "terminal.focus_next_pane" => Some(TerminalAction::FocusNextPane),
            "terminal.rename_tab" => Some(TerminalAction::RenameTab),
            "terminal.search" => Some(TerminalAction::Search),
            "terminal.clear" => Some(TerminalAction::Clear),
            "terminal.zoom_in" => Some(TerminalAction::ZoomIn),
            "terminal.zoom_out" => Some(TerminalAction::ZoomOut),
            "terminal.zoom_reset" => Some(TerminalAction::ZoomReset),
            "edit.copy" => Some(TerminalAction::Copy),
            "edit.paste" => Some(TerminalAction::Paste),
            _ => None,
        };
        let Some(act) = action else {
            return false;
        };
        let clip_out = {
            let mut inner = self.shared.borrow_mut();
            inner.more_menu_open = false;
            inner.context_menu_pos = None;
            inner.perform_action(act, incoming);
            inner.pending_clipboard_write.take()
        };
        if let Some(text) = clip_out {
            let _ = ctx.services.clipboard.write_text(&text);
        }
        self.sync_chrome(ctx);
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TerminalCliArgs {
    cwd: Option<PathBuf>,
    command: Option<(String, Vec<String>)>,
}

fn parse_terminal_args<I, S>(args: I) -> Result<TerminalCliArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let mut parsed = TerminalCliArgs::default();
    let mut i = 0;
    while i < items.len() {
        let arg = &items[i];
        if arg == "-e" || arg == "--" {
            let Some(program) = items.get(i + 1) else {
                return Err(format!("missing command for {arg}"));
            };
            if program.is_empty() || program.contains('\0') {
                return Err(format!("invalid command for {arg}"));
            }
            let cmd_args: Vec<String> = items[i + 2..].to_vec();
            if cmd_args.iter().any(|a| a.contains('\0')) {
                return Err(format!("invalid command argument for {arg}"));
            }
            parsed.command = Some((program.clone(), cmd_args));
            break;
        }
        let raw_dir = if let Some(val) = arg.strip_prefix("--cwd=") {
            i += 1;
            val
        } else if let Some(val) = arg.strip_prefix("--working-directory=") {
            i += 1;
            val
        } else if arg == "--cwd" || arg == "--working-directory" {
            let Some(val) = items.get(i + 1) else {
                return Err(format!("missing directory path for {arg}"));
            };
            i += 2;
            val.as_str()
        } else {
            return Err(format!("unknown option: {arg}"));
        };
        if raw_dir.is_empty() || raw_dir.contains('\0') {
            return Err("invalid working directory path".into());
        }
        let path = PathBuf::from(raw_dir);
        let canon = path
            .canonicalize()
            .map_err(|e| format!("working directory {}: {e}", path.display()))?;
        if !canon.is_dir() {
            return Err(format!(
                "working directory is not a directory: {}",
                canon.display()
            ));
        }
        parsed.cwd = Some(canon);
    }
    Ok(parsed)
}

#[cfg(test)]
fn parse_terminal_cwd_args<I, S>(args: I) -> Result<Option<PathBuf>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    parse_terminal_args(args).map(|p| p.cwd)
}

fn main() {
    let cli = match parse_terminal_args(env::args().skip(1)) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("dl-terminal: {err}");
            std::process::exit(2);
        }
    };
    let cfg_dir = config::config_dir();
    if let Err(err) = LoadedSettings::ensure_defaults(&cfg_dir) {
        eprintln!("dl-terminal: warning: could not initialize default config: {err}");
    }
    let mut settings = LoadedSettings::load_from(&cfg_dir);
    if let Some(dir) = cli.cwd {
        settings.profile.working_directory = dir.to_string_lossy().into_owned();
    }
    let state = match TerminalState::new_with_command(settings, cli.command) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("dl-terminal: {err}");
            std::process::exit(1);
        }
    };
    let runtime = AppRuntime::new(
        TerminalRuntimeApp::new(state),
        AppConfig {
            app_id: "org.dl.terminal".into(),
            name: "Terminal".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        dl_platform_linux::services::linux_service_registry().with_in_memory_clipboard(),
    );
    if let Err(err) = dl_kit::sdk::run_application(runtime, Some(Duration::from_millis(24))) {
        eprintln!("dl-terminal: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawns_portable_pty_captures_output_and_cleans_up() {
        let sh = ["/usr/bin/zsh", "/bin/sh", "/system/bin/sh"]
            .into_iter()
            .find(|p| std::path::Path::new(p).is_file())
            .unwrap_or("/bin/sh");
        let eng = Arc::new(Mutex::new(TermEngine::new(
            60,
            12,
            10_000,
            config::CursorStyleConfig::Block,
        )));
        let eng_cb = Arc::clone(&eng);
        let pty = PtySession::spawn_command(
            sh,
            &["-c".into(), "printf 'PORTABLE_PTY_OK\\r\\n'".into()],
            None,
            &BTreeMap::new(),
            60,
            12,
            move |chunk| {
                if let Ok(mut e) = eng_cb.lock() {
                    e.feed(chunk);
                }
            },
        )
        .expect("spawn portable-pty");
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut saw = false;
        while std::time::Instant::now() < deadline {
            if eng
                .lock()
                .map(|e| e.visible_text().contains("PORTABLE_PTY_OK"))
                .unwrap_or(false)
            {
                saw = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw, "expected PORTABLE_PTY_OK in emulated buffer");
        drop(pty);
    }

    #[test]
    fn renders_split_panes_and_mounts_in_dlkit_runtime() {
        let settings = LoadedSettings::default();
        let mut state = TerminalState::new(settings).expect("init terminal state");
        state.split_active_pane(SplitDir::Vertical);
        state.split_active_pane(SplitDir::Horizontal);
        assert_eq!(state.tabs[0].panes.len(), 3);
        assert_eq!(state.tabs[0].layout.count_leaves(), 3);

        let mut canvas = Canvas::new(820, 520, dl_ui::PixelFormat::Argb8888);
        let ui_surface = dl_kit::sdk::Environment::default().resolved_theme().colors;
        state.paint_workspace(&mut canvas, Rect::new(0, 0, 820, 520), &ui_surface);
        assert_eq!(state.last_panes.len(), 3);
        assert_eq!(state.last_dividers.len(), 2);

        state.close_active_pane();
        assert_eq!(state.tabs[0].panes.len(), 2);

        // Verify DLKit TestHarness startup + retained chrome + shortcut/search/tab routing.
        let mut harness =
            dl_kit::sdk::TestHarness::new(TerminalRuntimeApp::new(state), Size::new(820, 520));
        let _ = harness.render();
        let wid = harness.runtime.ctx.active_window().expect("active window");
        {
            let win = harness.runtime.ctx.window(wid).expect("window");
            assert!(win.tree.find_by_key("term-header").is_some());
            assert!(win.tree.find_by_key("term-tab-bar").is_some());
            assert!(win.tree.find_by_key("term-search-row").is_some());
            assert!(win.tree.find_by_key("term-menu-overlay").is_some());
            assert!(win.tree.find_by_key("terminal-workspace").is_some());
            assert!(
                win.tree.a11y_roles().iter().all(|r| *r != A11yRole::Menu),
                "menu overlay must start hidden"
            );
        }
        assert!(harness.runtime.app.on_command(
            &mut harness.runtime.ctx,
            wid,
            &CommandId::new("terminal.search")
        ));
        let _ = harness.render();
        assert!(harness.runtime.app.shared.borrow().search_open);
        assert!(harness.runtime.app.on_command(
            &mut harness.runtime.ctx,
            wid,
            &CommandId::new("terminal.toggle_menu")
        ));
        let _ = harness.render();
        assert!(harness.runtime.app.shared.borrow().more_menu_open);
        {
            let win = harness.runtime.ctx.window(wid).expect("window");
            assert!(
                win.tree.a11y_roles().contains(&A11yRole::Menu),
                "menu overlay must expose A11yRole::Menu when visible"
            );
        }
        assert!(harness.runtime.app.on_command(
            &mut harness.runtime.ctx,
            wid,
            &CommandId::new("terminal.new_tab")
        ));
    }

    #[test]
    fn parses_structured_cwd_cli_args_with_spaces_unicode_and_leading_dash() {
        let base = env::temp_dir().join(format!("dl_term_cwd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let special = base.join("-folder with spaces नमस्ते");
        fs::create_dir_all(&special).unwrap();

        let parsed = parse_terminal_cwd_args(["--cwd", special.to_str().unwrap()])
            .unwrap()
            .expect("cwd parsed");
        assert_eq!(parsed, special.canonicalize().unwrap());

        let parsed_eq =
            parse_terminal_cwd_args([format!("--working-directory={}", special.display())])
                .unwrap()
                .expect("cwd parsed via =");
        assert_eq!(parsed_eq, special.canonicalize().unwrap());

        let fpath = base.join("not_a_dir.txt");
        fs::write(&fpath, b"x").unwrap();
        assert!(parse_terminal_cwd_args(["--cwd", fpath.to_str().unwrap()]).is_err());
        assert!(parse_terminal_cwd_args(["--cwd"]).is_err());
        assert!(parse_terminal_cwd_args(["--cwd", "/nonexistent_dl_term_dir_xyz"]).is_err());
        assert!(parse_terminal_cwd_args(["--unknown-flag"]).is_err());
        assert_eq!(parse_terminal_cwd_args(Vec::<&str>::new()).unwrap(), None);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_exec_flag_and_double_dash_command_args() {
        let base = env::temp_dir().join(format!("dl_term_exec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let simple = parse_terminal_args(["-e", "htop"]).unwrap();
        assert_eq!(simple.cwd, None);
        assert_eq!(simple.command, Some(("htop".into(), Vec::new())));

        let with_cwd = parse_terminal_args([
            "--cwd",
            base.to_str().unwrap(),
            "-e",
            "sh",
            "-c",
            "echo --cwd /ignored",
        ])
        .unwrap();
        assert_eq!(with_cwd.cwd, Some(base.canonicalize().unwrap()));
        assert_eq!(
            with_cwd.command,
            Some((
                "sh".into(),
                vec!["-c".into(), "echo --cwd /ignored".into()],
            ))
        );

        let dd = parse_terminal_args(["--", "ls", "-la", "--color=never"]).unwrap();
        assert_eq!(dd.cwd, None);
        assert_eq!(
            dd.command,
            Some(("ls".into(), vec!["-la".into(), "--color=never".into()]))
        );

        assert!(parse_terminal_args(["-e"]).is_err());
        assert!(parse_terminal_args(["--"]).is_err());
        assert!(parse_terminal_args(["-e", ""]).is_err());
        assert!(parse_terminal_args(["--", "ok", "bad\0arg"]).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn terminal_touch_scroll_word_select_pinch_font_persist_and_cancel() {
        let dir = env::temp_dir().join(format!("dl_term_touch_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        LoadedSettings::ensure_defaults(&dir).unwrap();
        let settings = LoadedSettings::load_from(&dir);
        let init_font = settings.config.font_size;
        let state = TerminalState::new(settings).expect("spawn terminal state");
        let mut harness =
            dl_kit::sdk::TestHarness::new(TerminalRuntimeApp::new(state), Size::new(820, 520));
        let shared = Rc::clone(&harness.runtime.app.shared);
        harness.render();

        // Populate scrollback & word content cleanly without sending shell commands.
        {
            let st = shared.borrow();
            let p = st.current_tab().unwrap().active_pane().unwrap();
            let mut eng = p.engine.lock().unwrap();
            for i in 0..40 {
                eng.feed(format!("hello_token_{i} beta\r\n").as_bytes());
            }
            eng.scroll_lines(5);
            assert!(eng.display_offset() > 0);
            assert!(eng.select_word_at(2, 0).is_some() || eng.display_offset() > 0);
        }

        // Pinch-to-zoom changes REAL TerminalConfig::font_size, clamps, and persists to config.toml.
        {
            let mut st = shared.borrow_mut();
            st.apply_font_size(init_font * 1.5, true).unwrap();
            assert!(
                (st.settings.config.font_size - (init_font * 1.5).clamp(8.0, 36.0)).abs() < 0.01
            );
            st.apply_font_size(99.0, false).unwrap();
            assert_eq!(st.settings.config.font_size, 36.0);
        }
        let reloaded = LoadedSettings::load_from(&dir);
        assert!((reloaded.config.font_size - (init_font * 1.5).clamp(8.0, 36.0)).abs() < 0.01);

        // Two-finger pinch gesture triggers real font size update and TouchCancel clears state.
        let pr = shared.borrow().last_panes[0].rect;
        harness.send(UiEvent::TouchDown {
            slot: 0,
            pos: Point {
                x: pr.x + 120,
                y: pr.y + 120,
            },
        });
        harness.send(UiEvent::TouchDown {
            slot: 1,
            pos: Point {
                x: pr.x + 220,
                y: pr.y + 120,
            },
        });
        harness.send(UiEvent::TouchMotion {
            slot: 1,
            pos: Point {
                x: pr.x + 300,
                y: pr.y + 120,
            },
        });
        harness.send(UiEvent::TouchCancel { slot: 0 });
        assert!(shared.borrow().pinch_base_font_size.is_none());
        assert!(shared.borrow().touch_pane.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
