//! Pure-Rust desktop shell state machine, hit-testing, and interaction policy.
//!
//! Zero Wayland, Smithay, EGL, or Android imports — shared identically across
//! Android-hosted and conventional Linux sessions. All visual output is emitted
//! via `scene::SceneBuilder` referencing real compositor `WindowId` surfaces.

use std::collections::VecDeque;

use dl_core::{
    AccentColor, DesignTokens, LayoutClass, LayoutEngine, LayoutInputs, MaterialPolicy,
    MaterialQuality, OutputInfo, PlatformCapabilities, Point, Rect, Size, ThemeMode, UiStyle,
    WindowId, WindowRecord, WindowState, Workspace, WorkspaceId,
};
use dl_ipc::{AppEntry, PowerAction};

pub const TOP_BAR_HEIGHT: u32 = 30;
pub const DOCK_RESERVED_COMPACT: u32 = 80;
pub const DOCK_RESERVED_WIDE: u32 = 80;
pub const MAX_NOTIFICATIONS: usize = 64;
const CONTROL_BTN_SIZE_TOUCH: u32 = 22;
const CONTROL_BTN_SIZE_POINTER: u32 = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellMode {
    Desktop,
    Overview,
    Launcher,
    QuickSettings,
    Notifications,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    Move { window: WindowId, start_pointer: Point, start_rect: Rect },
    ResizeBottomRight { window: WindowId, start_pointer: Point, start_rect: Rect },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub body: String,
    pub group_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickSettingsState {
    pub wifi_enabled: Option<bool>,
    pub bluetooth_enabled: Option<bool>,
    pub volume_pct: Option<u8>,
    pub brightness_pct: Option<u8>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub do_not_disturb: bool,
    pub rotation_locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockItem {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub pinned: bool,
    pub running_windows: Vec<WindowId>,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellAction {
    FocusWindow(WindowId),
    MoveResizeWindow { id: WindowId, rect: Rect },
    MinimizeWindow(WindowId),
    MaximizeWindow(WindowId),
    RestoreWindow(WindowId),
    CloseWindow(WindowId),
    SwitchWorkspace(WorkspaceId),
    AddWorkspace { name: String },
    MoveWindowToWorkspace { id: WindowId, workspace: WorkspaceId },
    LaunchApp { desktop_id: String },
    OpenPath { path: String },
    RunInTerminal { command: String },
    RequestPower(PowerAction),
    SetThemeMode(ThemeMode),
    SetUiStyle(UiStyle),
    SetReducedMotion(bool),
    SetHighContrast(bool),
    ForwardToCompositor,
    Redraw,
}

/// Interactive hit regions computed deterministically from the current layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShellRegions {
    pub top_bar: Rect,
    pub btn_overview_top: Rect,
    pub btn_quick_settings: Rect,
    pub btn_notifications: Rect,
    pub dock: Rect,
    pub dock_launcher_btn: Rect,
    pub dock_overview_btn: Rect,
    pub dock_slots: Vec<(Rect, DockItem)>,
    pub desktop_icons: Vec<(Rect, String)>, // (rect, desktop_id)
    pub overlay_panel: Option<Rect>,
    pub overview_cards: Vec<(Rect, Rect, WindowId)>, // (card_rect, close_btn, window_id)
    pub workspace_pills: Vec<(Rect, WorkspaceId)>,
    pub workspace_add_btn: Option<Rect>,
    pub launcher_slots: Vec<(Rect, String)>, // (rect, desktop_id)
    pub quick_toggles: Vec<(Rect, QuickToggle)>,
    pub notif_dismiss_all: Option<Rect>,
    pub notif_dismiss_items: Vec<(Rect, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickToggle {
    ThemeMode,
    ReducedMotion,
    HighContrast,
    DoNotDisturb,
    RotationLock,
    Wifi,
    Bluetooth,
    PowerLogout,
}

pub struct ShellState {
    pub output: OutputInfo,
    pub capabilities: PlatformCapabilities,
    pub theme_mode: ThemeMode,
    pub accent_color: AccentColor,
    pub ui_style: UiStyle,
    pub blur_enabled: bool,
    pub glass_opacity_pct: u8,
    pub wallpaper_id: u8,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub mode: ShellMode,
    pub clock_label: String,
    pub date_label: String,
    pub network_label: Option<String>,
    pub apps: Vec<AppEntry>,
    pub dock_pinned: Vec<String>,
    pub search_query: String,
    pub quick_settings: QuickSettingsState,
    pub mobile_scroll_y: i32,
    notifications: VecDeque<Notification>,
    next_notif_id: u64,
    active_drag: Option<DragKind>,
    mobile_grid_drag: Option<(i32, i32, bool, Option<String>)>,
}

impl ShellState {
    pub fn new(output: OutputInfo, capabilities: PlatformCapabilities) -> Self {
        Self {
            output,
            capabilities,
            theme_mode: ThemeMode::Dark,
            accent_color: AccentColor::Blue,
            ui_style: UiStyle::Desktop,
            blur_enabled: true,
            glass_opacity_pct: 30,
            wallpaper_id: 0,
            reduced_motion: false,
            high_contrast: false,
            mode: ShellMode::Desktop,
            clock_label: String::from("00:00"),
            date_label: String::new(),
            network_label: None,
            apps: Vec::new(),
            dock_pinned: Vec::new(),
            search_query: String::new(),
            quick_settings: QuickSettingsState::default(),
            mobile_scroll_y: 0,
            notifications: VecDeque::new(),
            next_notif_id: 1,
            active_drag: None,
            mobile_grid_drag: None,
        }
    }

    pub fn set_ui_style(&mut self, style: UiStyle) {
        if self.ui_style != style {
            self.ui_style = style;
            self.mobile_scroll_y = 0;
            self.mobile_grid_drag = None;
        }
    }

    pub(crate) fn mobile_apps(&self) -> Vec<&AppEntry> {
        let mut ordered: Vec<&AppEntry> = self
            .apps
            .iter()
            .filter(|a| {
                let id = a.desktop_id.to_ascii_lowercase();
                !id.contains("xwayland") && id != "zutty.desktop"
            })
            .collect();
        ordered.sort_by(|a, b| {
            let a_dl = !a.desktop_id.starts_with("org.dl.");
            let b_dl = !b.desktop_id.starts_with("org.dl.");
            a_dl.cmp(&b_dl).then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        ordered
    }

    pub(crate) fn mobile_grid_metrics(&self, work: Rect) -> (usize, u32, u32, u32, u32, i32, i32) {
        let layout_class = self.layout_inputs(0).layout_class();
        let (margin_x, gap_x, gap_y, cols) = match layout_class {
            LayoutClass::WideDesktop => (
                32u32,
                18u32,
                20u32,
                ((work.width.saturating_sub(64)) / 128).clamp(7, 8) as usize,
            ),
            LayoutClass::Tablet => (
                24u32,
                16u32,
                18u32,
                ((work.width.saturating_sub(48)) / 118).clamp(5, 6) as usize,
            ),
            LayoutClass::Portrait => (
                20u32,
                14u32,
                18u32,
                if work.width >= 680 { 5usize } else { 4usize },
            ),
            LayoutClass::Compact => (14u32, 10u32, 14u32, if work.width >= 420 { 4usize } else { 3usize }),
        };
        let inner_w = work.width.saturating_sub(margin_x * 2 + gap_x * (cols.saturating_sub(1) as u32));
        let tile_w = (inner_w / cols as u32).clamp(64, 112);
        let tile_h = 88u32;
        let used_w = tile_w * cols as u32 + gap_x * (cols.saturating_sub(1) as u32);
        let start_x = work.x + (work.width.saturating_sub(used_w) as i32) / 2;
        let header_h = 84i32;
        let rows = self.mobile_apps().len().div_ceil(cols) as i32;
        let total_h = header_h + rows * (tile_h + gap_y) as i32 + 12;
        let max_scroll = (total_h - work.height as i32).max(0);
        (cols, tile_w, tile_h, gap_x, gap_y, start_x, max_scroll)
    }

    pub fn tokens(&self) -> DesignTokens {
        DesignTokens::for_mode(self.theme_mode).with_accent(self.accent_color)
    }

    pub fn material_policy(&self) -> MaterialPolicy {
        let mut policy = MaterialPolicy::resolve(self.capabilities, self.reduced_motion, self.high_contrast);
        if !self.blur_enabled && policy.quality == MaterialQuality::GlassBlur {
            policy.quality = MaterialQuality::TranslucentFlat;
        }
        policy
    }

    pub fn layout_inputs(&self, window_count: usize) -> LayoutInputs {
        let compact = self.output.usable_bounds().width < 600;
        LayoutInputs {
            output: self.output,
            top_bar_height: TOP_BAR_HEIGHT,
            dock_reserved_height: if compact { DOCK_RESERVED_COMPACT } else { DOCK_RESERVED_WIDE },
            has_touch: self.capabilities.input.touch,
            has_pointer: self.capabilities.input.pointer,
            has_keyboard: self.capabilities.input.keyboard,
            window_count,
        }
    }

    /// Updates output geometry/rotation/safe-area without losing workspace, mode,
    /// pinned Dock apps, search text, theme, or notifications.
    pub fn on_output_changed(&mut self, output: OutputInfo) {
        self.output = output;
        self.active_drag = None;
        self.mobile_grid_drag = None;
        let work = self.layout_inputs(0).work_area();
        let (_, _, _, _, _, _, max_scroll) = self.mobile_grid_metrics(work);
        self.mobile_scroll_y = self.mobile_scroll_y.clamp(0, max_scroll);
    }

    pub fn set_apps(&mut self, apps: Vec<AppEntry>) {
        self.apps = apps;
        if self.dock_pinned.is_empty() && !self.apps.is_empty() {
            let preferred = [
                "org.dl.files",
                "org.dl.terminal",
                "org.dl.settings",
                "org.dl.monitor",
            ];
            for base in preferred {
                if let Some(app) = self
                    .apps
                    .iter()
                    .find(|a| a.desktop_id.trim_end_matches(".desktop") == base)
                {
                    if !self.dock_pinned.iter().any(|p| p == &app.desktop_id) {
                        self.dock_pinned.push(app.desktop_id.clone());
                    }
                }
            }
            if self.dock_pinned.is_empty() {
                for app in self.apps.iter().take(4) {
                    self.dock_pinned.push(app.desktop_id.clone());
                }
            }
        }
    }

    pub fn filtered_apps(&self) -> Vec<&AppEntry> {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.apps.iter().collect();
        }
        self.apps
            .iter()
            .filter(|a| {
                a.name.to_ascii_lowercase().contains(&q)
                    || a.comment.to_ascii_lowercase().contains(&q)
                    || a.categories.iter().any(|c| c.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }

    pub fn filtered_windows<'a>(&self, windows: &'a [&'a WindowRecord]) -> Vec<&'a WindowRecord> {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return windows.to_vec();
        }
        windows
            .iter()
            .copied()
            .filter(|w| {
                w.title.to_ascii_lowercase().contains(&q)
                    || w.app_id.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Explicit command trigger only — search text is never auto-executed.
    pub fn submit_run_in_terminal(&self, explicit_command: &str) -> Option<ShellAction> {
        let trimmed = explicit_command.trim();
        (!trimmed.is_empty() && !trimmed.contains('\0')).then(|| ShellAction::RunInTerminal {
            command: trimmed.to_owned(),
        })
    }

    pub fn pin_app(&mut self, desktop_id: impl Into<String>) {
        let id = desktop_id.into();
        if !self.dock_pinned.contains(&id) {
            self.dock_pinned.push(id);
        }
    }

    pub fn unpin_app(&mut self, desktop_id: &str) {
        self.dock_pinned.retain(|id| id != desktop_id);
    }

    pub fn notifications(&self) -> &VecDeque<Notification> {
        &self.notifications
    }

    /// Records a notification, grouping consecutive entries from the same `app_id`
    /// and capping retained history at `MAX_NOTIFICATIONS`.
    pub fn push_notification(
        &mut self,
        app_id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Option<u64> {
        if self.quick_settings.do_not_disturb {
            return None;
        }
        let app_id = app_id.into();
        let title = title.into();
        let body = body.into();
        if let Some(existing) = self.notifications.iter_mut().find(|n| n.app_id == app_id) {
            existing.title = title;
            existing.body = body;
            existing.group_count = existing.group_count.saturating_add(1);
            return Some(existing.id);
        }
        let id = self.next_notif_id;
        self.next_notif_id += 1;
        if self.notifications.len() >= MAX_NOTIFICATIONS {
            self.notifications.pop_front();
        }
        self.notifications.push_back(Notification {
            id,
            app_id,
            title,
            body,
            group_count: 1,
        });
        Some(id)
    }

    pub fn dismiss_notification(&mut self, id: u64) {
        self.notifications.retain(|n| n.id != id);
    }

    pub fn dismiss_all_notifications(&mut self) {
        self.notifications.clear();
    }

    pub fn toggle_mode(&mut self, target: ShellMode) {
        self.active_drag = None;
        self.mode = if self.mode == target { ShellMode::Desktop } else { target };
    }

    /// Builds Dock entries from pinned `desktop_id`s plus currently open windows
    /// (including minimized ones so users can always restore them).
    pub fn dock_items(&self, all_windows: &[WindowRecord]) -> Vec<DockItem> {
        let mut items: Vec<DockItem> = Vec::new();
        for pinned_id in &self.dock_pinned {
            let app = self.apps.iter().find(|a| &a.desktop_id == pinned_id);
            let label = app.map(|a| a.name.clone()).unwrap_or_else(|| pinned_id.clone());
            let icon = app.map(|a| a.icon.clone()).unwrap_or_default();
            let running_windows: Vec<WindowId> = all_windows
                .iter()
                .filter(|w| w.state != WindowState::Closed && matches_app(&w.app_id, pinned_id))
                .map(|w| w.id)
                .collect();
            let active = all_windows
                .iter()
                .any(|w| w.focused && running_windows.contains(&w.id));
            items.push(DockItem {
                id: pinned_id.clone(),
                label,
                icon,
                pinned: true,
                running_windows,
                active,
            });
        }
        for win in all_windows {
            if win.state == WindowState::Closed {
                continue;
            }
            let key = if win.app_id.is_empty() {
                format!("window:{}", win.id.0)
            } else {
                win.app_id.clone()
            };
            if let Some(existing) = items.iter_mut().find(|i| matches_app(&key, &i.id)) {
                if !existing.running_windows.contains(&win.id) {
                    existing.running_windows.push(win.id);
                }
                existing.active |= win.focused;
            } else {
                items.push(DockItem {
                    id: key,
                    label: if win.title.is_empty() { win.app_id.clone() } else { win.title.clone() },
                    icon: String::new(),
                    pinned: false,
                    running_windows: vec![win.id],
                    active: win.focused,
                });
            }
        }
        items
    }

    pub(crate) fn compute_regions(
        &self,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
    ) -> ShellRegions {
        let safe = self.output.usable_bounds();
        let inputs = self.layout_inputs(all_windows.len());
        let layout_class = inputs.layout_class();
        let compact = matches!(layout_class, LayoutClass::Compact);
        let narrow = matches!(layout_class, LayoutClass::Compact | LayoutClass::Portrait);

        let top_bar = Rect::new(safe.x, safe.y, safe.width, TOP_BAR_HEIGHT.min(safe.height));
        let top_btn_h = top_bar.height;
        let ov_w = match layout_class {
            LayoutClass::WideDesktop => 180u32,
            LayoutClass::Tablet => 150u32,
            LayoutClass::Portrait => 140u32,
            LayoutClass::Compact => 104u32,
        };
        let btn_overview_top = Rect::new(top_bar.x + 10, top_bar.y, ov_w.min(top_bar.width / 2), top_btn_h);
        let qs_w = match layout_class {
            LayoutClass::WideDesktop => 268u32,
            LayoutClass::Tablet => 224u32,
            LayoutClass::Portrait => 204u32,
            LayoutClass::Compact => 116u32,
        };
        let btn_quick_settings = Rect::new(
            top_bar.right().saturating_sub(qs_w.min(top_bar.width / 2) as i32),
            top_bar.y,
            qs_w.min(top_bar.width / 2),
            top_btn_h,
        );
        let btn_notifications = Rect::new(
            btn_quick_settings.x.saturating_sub(36),
            top_bar.y,
            34.min(top_bar.width / 5),
            top_btn_h,
        );

        let dock_h = if compact { 60u32 } else { 68u32 };
        let dock_margin_bottom = 6u32;
        let dock_items = self.dock_items(all_windows);
        let (max_pct, slot_size, base_gap, min_gap, divider_extra, pad_x) = match layout_class {
            LayoutClass::WideDesktop => (92u32, 46u32, 18u32, 6u32, 8u32, 12u32),
            LayoutClass::Tablet => (94u32, 44u32, 14u32, 6u32, 8u32, 12u32),
            LayoutClass::Portrait => (94u32, 46u32, 12u32, 6u32, 8u32, 10u32),
            LayoutClass::Compact => (96u32, 40u32, 6u32, 4u32, 6u32, 8u32),
        };
        let total_buttons = dock_items.len() + 2; // Launcher + Overview
        let max_dock_w = ((safe.width * max_pct) / 100).max(slot_size * 2 + pad_x * 2);
        let fixed_w = (total_buttons as u32)
            .saturating_mul(slot_size)
            .saturating_add(divider_extra + pad_x * 2);
        let gap_count = total_buttons.saturating_sub(1) as u32;
        let slot_gap = if gap_count == 0 || fixed_w >= max_dock_w {
            min_gap
        } else {
            ((max_dock_w - fixed_w) / gap_count).clamp(min_gap, base_gap)
        };
        let desired_dock_w = fixed_w.saturating_add(gap_count.saturating_mul(slot_gap));
        let dock_w = desired_dock_w.min(max_dock_w).min(safe.width).max(slot_size * 2 + pad_x * 2);
        let dock_x = safe.x + (safe.width.saturating_sub(dock_w) as i32) / 2;
        let dock_y = safe.bottom().saturating_sub((dock_h + dock_margin_bottom) as i32);
        let dock = Rect::new(dock_x, dock_y, dock_w, dock_h);

        let inner_y = dock.y + ((dock.height.saturating_sub(slot_size)) as i32) / 2;
        let mut cursor_x = dock.x + pad_x as i32;
        let step = (slot_size + slot_gap) as i32;
        let dock_launcher_btn = Rect::new(cursor_x, inner_y, slot_size, slot_size);
        cursor_x += step;
        let dock_overview_btn = Rect::new(cursor_x, inner_y, slot_size, slot_size);
        cursor_x += step + divider_extra as i32;

        let mut dock_slots = Vec::new();
        for item in dock_items {
            if cursor_x + slot_size as i32 > dock.right() - pad_x as i32 + 2 {
                break;
            }
            dock_slots.push((Rect::new(cursor_x, inner_y, slot_size, slot_size), item));
            cursor_x += step;
        }

        let work = inputs.work_area();
        let mut desktop_icons = Vec::new();
        // Clean macOS-style Desktop mode keeps the wallpaper uncluttered (zero desktop icons).
        // Tablet/Mobile mode displays all installed apps in a scrollable squircle grid.
        if self.mode == ShellMode::Desktop && self.ui_style == UiStyle::Mobile && !self.apps.is_empty() {
            let ordered = self.mobile_apps();
            let (cols, tile_w, tile_h, gap_x, gap_y, start_x, max_scroll) = self.mobile_grid_metrics(work);
            let scroll_y = self.mobile_scroll_y.clamp(0, max_scroll);
            let grid_top = work.y + 84 - scroll_y;
            for (idx, app) in ordered.into_iter().enumerate() {
                let col = (idx % cols) as i32;
                let row = (idx / cols) as i32;
                let ix = start_x + col * (tile_w + gap_x) as i32;
                let iy = grid_top + row * (tile_h + gap_y) as i32;
                if iy + tile_h as i32 <= work.y || iy >= work.bottom() {
                    continue;
                }
                desktop_icons.push((Rect::new(ix, iy, tile_w, tile_h), app.desktop_id.clone()));
            }
        }
        let mut overlay_panel = None;
        let mut overview_cards = Vec::new();
        let mut workspace_pills = Vec::new();
        let mut workspace_add_btn = None;
        let mut launcher_slots = Vec::new();
        let mut quick_toggles = Vec::new();
        let mut notif_dismiss_all = None;
        let mut notif_dismiss_items = Vec::new();

        match self.mode {
            ShellMode::Desktop => {}
            ShellMode::Overview => {
                let panel = work;
                overlay_panel = Some(panel);
                let pill_h = 34u32;
                let pill_w = 92u32;
                let mut px = panel.x + 12;
                let py = panel.y + 8;
                for ws in workspaces {
                    if px + pill_w as i32 > panel.right() - 52 {
                        break;
                    }
                    workspace_pills.push((Rect::new(px, py, pill_w, pill_h), ws.id));
                    px += (pill_w + 8) as i32;
                }
                workspace_add_btn = Some(Rect::new(px, py, 36, pill_h));

                let visible: Vec<&WindowRecord> = all_windows
                    .iter()
                    .filter(|w| w.workspace == active_workspace && w.state != WindowState::Closed)
                    .collect();
                if !visible.is_empty() {
                    let cols = if narrow { 2usize } else { 3usize }.min(visible.len()).max(1);
                    let rows = visible.len().div_ceil(cols);
                    let grid_top = py + pill_h as i32 + 12;
                    let grid_h = panel.bottom().saturating_sub(grid_top + 12).max(1) as u32;
                    let grid_w = panel.width.saturating_sub(24);
                    let gap = 12u32;
                    let cell_w = grid_w.saturating_sub(gap * (cols.saturating_sub(1) as u32)) / (cols as u32);
                    let cell_h = grid_h.saturating_sub(gap * (rows.saturating_sub(1) as u32)) / (rows as u32);
                    for (idx, w) in visible.iter().enumerate() {
                        let col = (idx % cols) as u32;
                        let row = (idx / cols) as u32;
                        let cx = panel.x + 12 + (col * (cell_w + gap)) as i32;
                        let cy = grid_top + (row * (cell_h + gap)) as i32;
                        let card = Rect::new(cx, cy, cell_w, cell_h);
                        let close_btn = Rect::new(card.right().saturating_sub(32), card.y + 4, 28, 28);
                        overview_cards.push((card, close_btn, w.id));
                    }
                }
            }
            ShellMode::Launcher => {
                let pw = if narrow { work.width.saturating_sub(24) } else { 520.min(work.width.saturating_sub(32)) };
                let ph = (work.height * 76 / 100).max(200).min(work.height.saturating_sub(16));
                let px = work.x + (work.width.saturating_sub(pw) as i32) / 2;
                let py = work.bottom().saturating_sub(ph as i32 + 8);
                let panel = Rect::new(px, py, pw, ph);
                overlay_panel = Some(panel);

                let filtered = self.filtered_apps();
                let cols = if compact { 3usize } else { 4usize };
                let pad = 14u32;
                let gap = 10u32;
                let cell_w = panel
                    .width
                    .saturating_sub(pad * 2 + gap * (cols.saturating_sub(1) as u32))
                    / cols as u32;
                let cell_h = 74u32;
                let grid_top = panel.y + 58;
                for (idx, app) in filtered.iter().enumerate() {
                    let col = (idx % cols) as u32;
                    let row = (idx / cols) as u32;
                    let cy = grid_top + (row * (cell_h + gap)) as i32;
                    if cy + cell_h as i32 > panel.bottom() - 10 {
                        break;
                    }
                    let cx = panel.x + pad as i32 + (col * (cell_w + gap)) as i32;
                    launcher_slots.push((Rect::new(cx, cy, cell_w, cell_h), app.desktop_id.clone()));
                }
            }
            ShellMode::QuickSettings => {
                let pw = if compact { work.width.saturating_sub(20) } else { 320.min(work.width.saturating_sub(24)) };
                let ph = 290u32.min(work.height.saturating_sub(12));
                let px = safe.right().saturating_sub(pw as i32 + 10);
                let py = top_bar.bottom() + 6;
                let panel = Rect::new(px, py, pw, ph);
                overlay_panel = Some(panel);

                let entries = [
                    QuickToggle::Wifi,
                    QuickToggle::Bluetooth,
                    QuickToggle::DoNotDisturb,
                    QuickToggle::RotationLock,
                    QuickToggle::ThemeMode,
                    QuickToggle::ReducedMotion,
                    QuickToggle::HighContrast,
                    QuickToggle::PowerLogout,
                ];
                let cols = 2usize;
                let pad = 12u32;
                let gap = 10u32;
                let btn_w = panel.width.saturating_sub(pad * 2 + gap) / cols as u32;
                let btn_h = 52u32;
                for (idx, kind) in entries.into_iter().enumerate() {
                    let col = (idx % cols) as u32;
                    let row = (idx / cols) as u32;
                    let bx = panel.x + pad as i32 + (col * (btn_w + gap)) as i32;
                    let by = panel.y + 18 + (row * (btn_h + gap)) as i32;
                    if by + btn_h as i32 <= panel.bottom() - 8 {
                        quick_toggles.push((Rect::new(bx, by, btn_w, btn_h), kind));
                    }
                }
            }
            ShellMode::Notifications => {
                let pw = if compact { work.width.saturating_sub(20) } else { 340.min(work.width.saturating_sub(24)) };
                let ph = (work.height * 65 / 100).max(160).min(work.height.saturating_sub(12));
                let px = safe.right().saturating_sub(pw as i32 + 10);
                let py = top_bar.bottom() + 6;
                let panel = Rect::new(px, py, pw, ph);
                overlay_panel = Some(panel);
                notif_dismiss_all = Some(Rect::new(panel.right().saturating_sub(76), panel.y + 10, 64, 28));
                let mut ny = panel.y + 46;
                for notif in self.notifications.iter().rev() {
                    let row_h = 54u32;
                    if ny + row_h as i32 > panel.bottom() - 8 {
                        break;
                    }
                    let close = Rect::new(panel.right().saturating_sub(36), ny + 12, 26, 26);
                    notif_dismiss_items.push((close, notif.id));
                    ny += (row_h + 6) as i32;
                }
            }
        }

        ShellRegions {
            top_bar,
            btn_overview_top,
            btn_quick_settings,
            btn_notifications,
            dock,
            dock_launcher_btn,
            dock_overview_btn,
            dock_slots,
            desktop_icons,
            overlay_panel,
            overview_cards,
            workspace_pills,
            workspace_add_btn,
            launcher_slots,
            quick_toggles,
            notif_dismiss_all,
            notif_dismiss_items,
        }
    }

    pub fn window_chrome_rects(&self, win: &WindowRecord) -> WindowChrome {
        let tokens = self.tokens();
        let bar_h = if self.capabilities.input.touch {
            tokens.titlebar_height_touch as u32
        } else {
            tokens.titlebar_height_pointer as u32
        };
        let frame = win.geometry;
        let titlebar = Rect::new(frame.x, frame.y, frame.width, bar_h.min(frame.height));
        let btn = if self.capabilities.input.touch {
            CONTROL_BTN_SIZE_TOUCH
        } else {
            CONTROL_BTN_SIZE_POINTER
        };
        let btn_y = titlebar.y + ((titlebar.height.saturating_sub(btn)) as i32) / 2;
        // 14px traffic-light dots at 23px pitch (16px left edge inset inside generous hit rects).
        let (start_x, gap) = if self.capabilities.input.touch { (12, 1) } else { (12, 5) };
        let close_btn = Rect::new(titlebar.x + start_x, btn_y, btn, btn);
        let min_btn = Rect::new(close_btn.right() + gap, btn_y, btn, btn);
        let max_btn = Rect::new(min_btn.right() + gap, btn_y, btn, btn);
        let grip = tokens.resize_handle_touch as u32;
        let resize_br = Rect::new(
            frame.right().saturating_sub(grip as i32),
            frame.bottom().saturating_sub(grip as i32),
            grip,
            grip,
        );
        let content = Rect::new(
            frame.x,
            frame.y + titlebar.height as i32,
            frame.width,
            frame.height.saturating_sub(titlebar.height),
        );
        WindowChrome {
            frame,
            titlebar,
            close_btn,
            max_btn,
            min_btn,
            resize_br,
            content,
        }
    }

    pub fn on_pointer_down(
        &mut self,
        pos: Point,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
        z_order_top_first: &[WindowId],
    ) -> Vec<ShellAction> {
        let regions = self.compute_regions(workspaces, all_windows, active_workspace);

        // 1. Top Bar always accessible.
        if regions.top_bar.contains(pos) {
            if regions.btn_overview_top.contains(pos) {
                self.toggle_mode(ShellMode::Overview);
                return vec![ShellAction::Redraw];
            }
            if regions.btn_quick_settings.contains(pos) {
                self.toggle_mode(ShellMode::QuickSettings);
                return vec![ShellAction::Redraw];
            }
            if regions.btn_notifications.contains(pos) {
                self.toggle_mode(ShellMode::Notifications);
                return vec![ShellAction::Redraw];
            }
            return vec![ShellAction::Redraw];
        }

        // 2. Dock always accessible.
        if regions.dock.contains(pos) {
            if regions.dock_launcher_btn.contains(pos) {
                self.toggle_mode(ShellMode::Launcher);
                return vec![ShellAction::Redraw];
            }
            if regions.dock_overview_btn.contains(pos) {
                self.toggle_mode(ShellMode::Overview);
                return vec![ShellAction::Redraw];
            }
            for (rect, item) in regions.dock_slots {
                if rect.contains(pos) {
                    self.mode = ShellMode::Desktop;
                    if let Some(&wid) = item.running_windows.first() {
                        let minimized = all_windows
                            .iter()
                            .any(|w| w.id == wid && w.state == WindowState::Minimized);
                        if minimized {
                            return vec![ShellAction::RestoreWindow(wid), ShellAction::Redraw];
                        }
                        return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
                    }
                    return vec![
                        ShellAction::LaunchApp { desktop_id: item.id },
                        ShellAction::Redraw,
                    ];
                }
            }
            return vec![ShellAction::Redraw];
        }

        // 3. Active modal overlay intercepts pointer events before windows.
        if self.mode != ShellMode::Desktop {
            if let Some(panel) = regions.overlay_panel {
                if !panel.contains(pos) {
                    self.mode = ShellMode::Desktop;
                    return vec![ShellAction::Redraw];
                }
            }
            match self.mode {
                ShellMode::Overview => {
                    for (rect, ws_id) in regions.workspace_pills {
                        if rect.contains(pos) {
                            return vec![ShellAction::SwitchWorkspace(ws_id), ShellAction::Redraw];
                        }
                    }
                    if regions.workspace_add_btn.is_some_and(|r| r.contains(pos)) {
                        let name = format!("Workspace {}", workspaces.len() + 1);
                        return vec![ShellAction::AddWorkspace { name }, ShellAction::Redraw];
                    }
                    for (card, close_btn, wid) in regions.overview_cards {
                        if close_btn.contains(pos) {
                            return vec![ShellAction::CloseWindow(wid), ShellAction::Redraw];
                        }
                        if card.contains(pos) {
                            self.mode = ShellMode::Desktop;
                            return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
                        }
                    }
                    self.mode = ShellMode::Desktop;
                    return vec![ShellAction::Redraw];
                }
                ShellMode::Launcher => {
                    for (rect, desktop_id) in regions.launcher_slots {
                        if rect.contains(pos) {
                            self.mode = ShellMode::Desktop;
                            return vec![ShellAction::LaunchApp { desktop_id }, ShellAction::Redraw];
                        }
                    }
                    return vec![ShellAction::Redraw];
                }
                ShellMode::QuickSettings => {
                    for (rect, kind) in regions.quick_toggles {
                        if rect.contains(pos) {
                            return self.apply_quick_toggle(kind);
                        }
                    }
                    return vec![ShellAction::Redraw];
                }
                ShellMode::Notifications => {
                    if regions.notif_dismiss_all.is_some_and(|r| r.contains(pos)) {
                        self.dismiss_all_notifications();
                        return vec![ShellAction::Redraw];
                    }
                    for (rect, id) in regions.notif_dismiss_items {
                        if rect.contains(pos) {
                            self.dismiss_notification(id);
                            return vec![ShellAction::Redraw];
                        }
                    }
                    return vec![ShellAction::Redraw];
                }
                ShellMode::Desktop => unreachable!(),
            }
        }

        // 4. Floating window chrome (top-most window first).
        for &wid in z_order_top_first {
            let Some(win) = all_windows
                .iter()
                .find(|w| w.id == wid && w.workspace == active_workspace && w.state.is_visible())
            else {
                continue;
            };
            let chrome = self.window_chrome_rects(win);
            if !chrome.frame.contains(pos) {
                continue;
            }
            if chrome.close_btn.contains(pos) {
                return vec![ShellAction::CloseWindow(wid), ShellAction::Redraw];
            }
            if chrome.min_btn.contains(pos) {
                return vec![ShellAction::MinimizeWindow(wid), ShellAction::Redraw];
            }
            if chrome.max_btn.contains(pos) {
                let act = if win.state == WindowState::Maximized {
                    ShellAction::RestoreWindow(wid)
                } else {
                    ShellAction::MaximizeWindow(wid)
                };
                return vec![act, ShellAction::Redraw];
            }
            if win.state == WindowState::Mapped && chrome.resize_br.contains(pos) {
                self.active_drag = Some(DragKind::ResizeBottomRight {
                    window: wid,
                    start_pointer: pos,
                    start_rect: win.geometry,
                });
                return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
            }
            if chrome.titlebar.contains(pos) {
                if win.state == WindowState::Mapped {
                    self.active_drag = Some(DragKind::Move {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    });
                }
                return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
            }
            return vec![ShellAction::FocusWindow(wid), ShellAction::ForwardToCompositor];
        }

        // 5. Tablet/Mobile app grid: drag to scroll, tap to launch.
        if self.ui_style == UiStyle::Mobile && !self.apps.is_empty() {
            let work = self.layout_inputs(all_windows.len()).work_area();
            if work.contains(pos) {
                let hit_id = regions
                    .desktop_icons
                    .into_iter()
                    .find(|(rect, _)| rect.contains(pos))
                    .map(|(_, id)| id);
                self.mobile_grid_drag = Some((pos.y, self.mobile_scroll_y, false, hit_id));
                return vec![ShellAction::Redraw];
            }
        }

        vec![ShellAction::ForwardToCompositor]
    }

    pub fn on_scroll(
        &mut self,
        pos: Point,
        delta_y: f64,
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
        z_order_top_first: &[WindowId],
    ) -> Vec<ShellAction> {
        if self.mode != ShellMode::Desktop || self.ui_style != UiStyle::Mobile {
            return vec![ShellAction::ForwardToCompositor];
        }
        // Let visible windows under pointer handle their own scrolling first.
        for &wid in z_order_top_first {
            if let Some(win) = all_windows
                .iter()
                .find(|w| w.id == wid && w.workspace == active_workspace && w.state.is_visible())
            {
                if win.geometry.contains(pos) {
                    return vec![ShellAction::ForwardToCompositor];
                }
            }
        }
        let work = self.layout_inputs(all_windows.len()).work_area();
        let (_, _, _, _, _, _, max_scroll) = self.mobile_grid_metrics(work);
        let next = (self.mobile_scroll_y + delta_y.round() as i32).clamp(0, max_scroll);
        if next != self.mobile_scroll_y {
            self.mobile_scroll_y = next;
            return vec![ShellAction::Redraw];
        }
        vec![ShellAction::Redraw]
    }

    pub fn on_pointer_move(&mut self, pos: Point, all_windows: &[WindowRecord]) -> Vec<ShellAction> {
        if let Some((start_y, start_scroll, ref mut moved, _)) = self.mobile_grid_drag {
            let dy = pos.y - start_y;
            if dy.abs() >= 10 {
                *moved = true;
            }
            if *moved {
                let work = self.layout_inputs(all_windows.len()).work_area();
                let (_, _, _, _, _, _, max_scroll) = self.mobile_grid_metrics(work);
                self.mobile_scroll_y = (start_scroll - dy).clamp(0, max_scroll);
            }
            return vec![ShellAction::Redraw];
        }
        let Some(drag) = self.active_drag else {
            return vec![ShellAction::ForwardToCompositor];
        };
        let work = self.layout_inputs(all_windows.len()).work_area();
        match drag {
            DragKind::Move { window, start_pointer, start_rect } => {
                let dx = pos.x - start_pointer.x;
                let dy = pos.y - start_pointer.y;
                let min_size = all_windows
                    .iter()
                    .find(|w| w.id == window)
                    .map(|w| w.min_size)
                    .unwrap_or(Size::new(200, 140));
                let next = LayoutEngine::clamp_into(
                    Rect::new(start_rect.x + dx, start_rect.y + dy, start_rect.width, start_rect.height),
                    work,
                    min_size,
                );
                vec![ShellAction::MoveResizeWindow { id: window, rect: next }, ShellAction::Redraw]
            }
            DragKind::ResizeBottomRight { window, start_pointer, start_rect } => {
                let dx = pos.x - start_pointer.x;
                let dy = pos.y - start_pointer.y;
                let min_size = all_windows
                    .iter()
                    .find(|w| w.id == window)
                    .map(|w| w.min_size)
                    .unwrap_or(Size::new(200, 140));
                let raw_w = (start_rect.width as i32 + dx).max(min_size.width as i32) as u32;
                let raw_h = (start_rect.height as i32 + dy).max(min_size.height as i32) as u32;
                let next = LayoutEngine::clamp_into(
                    Rect::new(start_rect.x, start_rect.y, raw_w, raw_h),
                    work,
                    min_size,
                );
                vec![ShellAction::MoveResizeWindow { id: window, rect: next }, ShellAction::Redraw]
            }
        }
    }

    pub fn on_pointer_up(&mut self) -> Vec<ShellAction> {
        if let Some((_, _, moved, pending_id)) = self.mobile_grid_drag.take() {
            if !moved {
                if let Some(desktop_id) = pending_id {
                    return vec![ShellAction::LaunchApp { desktop_id }, ShellAction::Redraw];
                }
            }
            return vec![ShellAction::Redraw];
        }
        if self.active_drag.take().is_some() {
            vec![ShellAction::Redraw]
        } else {
            vec![ShellAction::ForwardToCompositor]
        }
    }

    fn apply_quick_toggle(&mut self, kind: QuickToggle) -> Vec<ShellAction> {
        match kind {
            QuickToggle::ThemeMode => {
                self.theme_mode = match self.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                vec![ShellAction::SetThemeMode(self.theme_mode), ShellAction::Redraw]
            }
            QuickToggle::ReducedMotion => {
                self.reduced_motion = !self.reduced_motion;
                vec![ShellAction::SetReducedMotion(self.reduced_motion), ShellAction::Redraw]
            }
            QuickToggle::HighContrast => {
                self.high_contrast = !self.high_contrast;
                vec![ShellAction::SetHighContrast(self.high_contrast), ShellAction::Redraw]
            }
            QuickToggle::DoNotDisturb => {
                self.quick_settings.do_not_disturb = !self.quick_settings.do_not_disturb;
                vec![ShellAction::Redraw]
            }
            QuickToggle::RotationLock => {
                if self.capabilities.display.rotation {
                    self.quick_settings.rotation_locked = !self.quick_settings.rotation_locked;
                }
                vec![ShellAction::Redraw]
            }
            QuickToggle::Wifi => {
                // Only toggle when host actually exposes networking capability and state.
                if self.capabilities.system.networking {
                    if let Some(ref mut enabled) = self.quick_settings.wifi_enabled {
                        *enabled = !*enabled;
                    }
                }
                vec![ShellAction::Redraw]
            }
            QuickToggle::Bluetooth => {
                if let Some(ref mut enabled) = self.quick_settings.bluetooth_enabled {
                    *enabled = !*enabled;
                }
                vec![ShellAction::Redraw]
            }
            QuickToggle::PowerLogout => {
                self.mode = ShellMode::Desktop;
                vec![ShellAction::RequestPower(PowerAction::Logout), ShellAction::Redraw]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowChrome {
    pub frame: Rect,
    pub titlebar: Rect,
    pub close_btn: Rect,
    pub max_btn: Rect,
    pub min_btn: Rect,
    pub resize_br: Rect,
    pub content: Rect,
}

fn matches_app(win_app_id: &str, desktop_id: &str) -> bool {
    let wa = win_app_id.trim_end_matches(".desktop");
    let da = desktop_id.trim_end_matches(".desktop");
    !wa.is_empty() && !da.is_empty() && wa.eq_ignore_ascii_case(da)
}
