//! Pure-Rust desktop shell state machine, hit-testing, and interaction policy.
//!
//! Zero Wayland, Smithay, EGL, or Android imports — shared identically across
//! Android-hosted and conventional Linux sessions. All visual output is emitted
//! via `scene::SceneBuilder` referencing real compositor `WindowId` surfaces.

use std::collections::VecDeque;

use dl_core::{
    AccentColor, LayoutClass, LayoutEngine, LayoutInputs, MaterialPolicy, MaterialQuality,
    OutputInfo, PlatformCapabilities, Point, Rect, Size, ThemeMode, UiStyle, WindowId,
    WindowRecord, WindowState, Workspace, WorkspaceId,
};
use dl_ipc::{AppEntry, PowerAction};

pub const TOP_BAR_HEIGHT: u32 = 30;
pub const TOP_BAR_HEIGHT_COMPACT: u32 = 34;
pub const DOCK_RESERVED_COMPACT: u32 = 78;
pub const DOCK_RESERVED_WIDE: u32 = 82;
pub const MAX_NOTIFICATIONS: usize = 64;
const CONTROL_HIT_SIZE: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellMode {
    Desktop,
    Overview,
    Launcher,
    QuickSettings,
    Notifications,
    SystemMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    Move {
        window: WindowId,
        start_pointer: Point,
        start_rect: Rect,
    },
    ResizeLeft {
        window: WindowId,
        start_pointer: Point,
        start_rect: Rect,
    },
    ResizeRight {
        window: WindowId,
        start_pointer: Point,
        start_rect: Rect,
    },
    ResizeBottom {
        window: WindowId,
        start_pointer: Point,
        start_rect: Rect,
    },
    ResizeBottomLeft {
        window: WindowId,
        start_pointer: Point,
        start_rect: Rect,
    },
    ResizeBottomRight {
        window: WindowId,
        start_pointer: Point,
        start_rect: Rect,
    },
    BrightnessSlider {
        track: Rect,
    },
    VolumeSlider {
        track: Rect,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub body: String,
    pub group_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickSettingsState {
    pub wifi_enabled: Option<bool>,
    pub bluetooth_enabled: Option<bool>,
    pub airplane_mode: bool,
    pub cast_searching: bool,
    pub volume_pct: Option<u8>,
    pub muted: bool,
    pub brightness_pct: Option<u8>,
    /// Software dim overlay control (`25..=100`) driven directly by the shell slider.
    pub screen_brightness_pct: u8,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub do_not_disturb: bool,
    pub power_saver: bool,
    pub rotation_locked: bool,
}

impl Default for QuickSettingsState {
    fn default() -> Self {
        Self {
            wifi_enabled: None,
            bluetooth_enabled: None,
            airplane_mode: false,
            cast_searching: false,
            volume_pct: None,
            muted: false,
            brightness_pct: None,
            screen_brightness_pct: 100,
            battery_pct: None,
            charging: false,
            do_not_disturb: false,
            power_saver: false,
            rotation_locked: false,
        }
    }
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
    MoveResizeWindow {
        id: WindowId,
        rect: Rect,
    },
    MinimizeWindow(WindowId),
    MaximizeWindow(WindowId),
    RestoreWindow(WindowId),
    CloseWindow(WindowId),
    SwitchWorkspace(WorkspaceId),
    AddWorkspace {
        name: String,
    },
    MoveWindowToWorkspace {
        id: WindowId,
        workspace: WorkspaceId,
    },
    SaveDockOrder {
        pinned: Vec<String>,
    },
    LaunchApp {
        desktop_id: String,
    },
    OpenPath {
        path: String,
    },
    RunInTerminal {
        command: String,
    },
    RequestPower(PowerAction),
    LockSession,
    SwitchUser,
    SetThemeMode(ThemeMode),
    SetUiStyle(UiStyle),
    SetReducedMotion(bool),
    SetHighContrast(bool),
    ForwardToCompositor,
    Redraw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SystemMenuItem {
    Launcher,
    Overview,
    Settings,
    ToggleClockWidget,
    ToggleDarkMode,
    TogglePowerSaver,
    ToggleReducedMotion,
    ToggleHighContrast,
    Lock,
    SwitchUser,
    Suspend,
    Restart,
    ShutDown,
    LogOut,
}

/// Interactive hit regions computed deterministically from the current layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShellRegions {
    pub top_bar: Rect,
    pub btn_system_menu: Rect,
    pub btn_launcher_top: Option<Rect>,
    pub btn_speaker: Option<Rect>,
    pub btn_quick_settings: Rect,
    pub btn_notifications: Rect,
    pub btn_avatar: Option<Rect>,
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
    pub launcher_search: Option<Rect>,
    pub launcher_ws_cards: Vec<(Rect, WorkspaceId)>,
    pub launcher_ws_add: Option<Rect>,
    pub quick_toggles: Vec<(Rect, QuickToggle)>,
    pub qs_brightness_slider: Option<Rect>,
    pub qs_volume_slider: Option<Rect>,
    pub qs_notif_card: Option<Rect>,
    pub notif_dismiss_all: Option<Rect>,
    pub notif_dismiss_items: Vec<(Rect, u64)>,
    pub system_menu_items: Vec<(Rect, SystemMenuItem)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickToggle {
    Wifi,
    Bluetooth,
    Airplane,
    Cast,
    ThemeMode,
    DoNotDisturb,
    PowerSaver,
}

pub struct ShellState {
    pub output: OutputInfo,
    pub capabilities: PlatformCapabilities,
    pub theme_mode: ThemeMode,
    pub accent_color: AccentColor,
    pub ui_style: UiStyle,
    pub blur_enabled: bool,
    /// Active theme ID resolved through `dl_design::ThemeRuntime` (built-in: HLG).
    pub theme_id: dl_design::ThemeId,
    /// Shared validated touch gesture configuration coordinated with compositor & DLKit.
    pub touch_config: dl_core::TouchGestureConfig,
    /// Independent HLG background blur percentage (`0..=100`, default `30%`).
    pub glass_blur_pct: u8,
    /// Independent HLG optical tint opacity percentage (`0..=100`, default `20%`).
    pub glass_opacity_pct: u8,
    /// Single configurable Dock edge (`Bottom` default, `Left`, `Right`).
    pub dock_position: dl_core::DockPosition,
    pub wallpaper_id: u8,
    pub custom_wallpaper_path: String,
    pub window_animations: bool,
    pub dock_animations: bool,
    pub blur_behind_panels: bool,
    pub dock_magnification: bool,
    pub dock_running_indicators: bool,
    pub dock_size_px: u8,
    pub focus_follows_pointer: bool,
    pub titlebar_buttons_right: bool,
    pub workspace_count: u8,
    pub font_family: u8,
    pub text_size_px: u8,
    pub ui_density: u8,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub show_clock_widget: bool,
    pub mode: ShellMode,
    pub system_menu_anchor_right: bool,
    pub clock_label: String,
    pub date_label: String,
    pub user_label: String,
    pub network_label: Option<String>,
    /// Logical bounding rect of a top-edge center punch-hole cutout when present.
    pub top_notch: Option<Rect>,
    pub apps: Vec<AppEntry>,
    pub dock_pinned: Vec<String>,
    pub search_query: String,
    pub quick_settings: QuickSettingsState,
    pub unread_notifications: bool,
    pub mobile_scroll_y: i32,
    notifications: VecDeque<Notification>,
    next_notif_id: u64,
    active_drag: Option<DragKind>,
    mobile_grid_drag: Option<(i32, i32, bool, Option<String>)>,
    /// Active Dock icon reorder drag `(desktop_id, start_pos, current_insert_index, moved)`.
    pub dock_drag: Option<(String, Point, usize, bool)>,
    /// Active long-press Dock icon action menu `(desktop_id, anchor_rect, actions)`.
    pub dock_context_menu: Option<(String, Rect, Vec<DockIconAction>)>,
    /// Active Overview window drag `(window_id, start_pos, target_workspace, moved)`.
    pub overview_drag: Option<(WindowId, Point, Option<WorkspaceId>, bool)>,
    /// True while compositor `ext-session-lock-v1` lock is active (suppresses shell overlays).
    pub session_locked: bool,
    /// Two-step confirmation guard for destructive `Restart` / `Shut Down` menu actions.
    pub pending_power_confirm: Option<PowerAction>,
}

/// Contextual actions exposed by long-pressing a Dock icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockIconAction {
    Open,
    Focus,
    Minimize,
    Restore,
    Close,
    Pin,
    Unpin,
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
            theme_id: dl_design::ThemeId::HLG,
            touch_config: dl_core::TouchGestureConfig::default(),
            glass_blur_pct: dl_design::HLG_DEFAULT_BLUR_PCT,
            glass_opacity_pct: dl_design::HLG_DEFAULT_OPACITY_PCT,
            dock_position: dl_core::DockPosition::Bottom,
            wallpaper_id: 0,
            custom_wallpaper_path: String::new(),
            window_animations: true,
            dock_animations: true,
            blur_behind_panels: true,
            dock_magnification: false,
            dock_running_indicators: true,
            dock_size_px: 52,
            focus_follows_pointer: false,
            titlebar_buttons_right: false,
            workspace_count: 4,
            font_family: 0,
            text_size_px: 14,
            ui_density: 1,
            reduced_motion: false,
            high_contrast: false,
            show_clock_widget: true,
            mode: ShellMode::Desktop,
            system_menu_anchor_right: false,
            clock_label: String::from("00:00"),
            date_label: String::new(),
            user_label: String::from("User"),
            network_label: None,
            top_notch: None,
            apps: Vec::new(),
            dock_pinned: Vec::new(),
            search_query: String::new(),
            quick_settings: QuickSettingsState::default(),
            unread_notifications: false,
            mobile_scroll_y: 0,
            notifications: VecDeque::new(),
            next_notif_id: 1,
            active_drag: None,
            mobile_grid_drag: None,
            dock_drag: None,
            dock_context_menu: None,
            overview_drag: None,
            session_locked: false,
            pending_power_confirm: None,
        }
    }

    pub fn top_bar_height(&self) -> u32 {
        let base = if self.output.usable_bounds().width < 720 {
            TOP_BAR_HEIGHT_COMPACT
        } else {
            TOP_BAR_HEIGHT
        };
        if let Some(n) = self.top_notch {
            if n.width > 0 && n.height > 0 {
                return (n.bottom().max(0) as u32 + 6).max(base).min(48);
            }
        }
        base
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
            a_dl.cmp(&b_dl).then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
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
            LayoutClass::Compact => (
                14u32,
                10u32,
                14u32,
                if work.width >= 420 { 4usize } else { 3usize },
            ),
        };
        let inner_w = work
            .width
            .saturating_sub(margin_x * 2 + gap_x * (cols.saturating_sub(1) as u32));
        let tile_w = (inner_w / cols as u32).clamp(64, 112);
        let tile_h = 88u32;
        let used_w = tile_w * cols as u32 + gap_x * (cols.saturating_sub(1) as u32);
        let start_x = work.x + (work.width.saturating_sub(used_w) as i32) / 2;
        let header_h = 88i32;
        let rows = self.mobile_apps().len().div_ceil(cols) as i32;
        let total_h = header_h + rows * (tile_h + gap_y) as i32 + 12;
        let max_scroll = (total_h - work.height as i32).max(0);
        (cols, tile_w, tile_h, gap_x, gap_y, start_x, max_scroll)
    }

    /// Applies a validated [`dl_core::TouchGestureConfig`] consistently to shell state.
    pub fn apply_touch_config(&mut self, cfg: dl_core::TouchGestureConfig) {
        self.touch_config = cfg.validated();
    }

    /// Resolves the canonical `dl_design::ResolvedTheme` for the shell.
    pub fn resolved_theme(&self) -> dl_design::ResolvedTheme {
        let policy = self.material_policy();
        dl_design::DesignSystem {
            theme_id: self.theme_id,
            appearance: match self.theme_mode {
                ThemeMode::Light => dl_design::AppearancePreference::Light,
                ThemeMode::Dark => dl_design::AppearancePreference::Dark,
            },
            system_mode: self.theme_mode,
            accent: self.accent_color,
            high_contrast: policy.high_contrast,
            reduce_motion: policy.reduced_motion,
            density: if self.capabilities.input.touch {
                dl_design::DensityMode::TouchFirst
            } else {
                dl_design::DensityMode::PointerFirst
            },
            scale: ((self.output.scale_120 + 60) / 120).clamp(1, 4) as i32,
            scale_120: self.output.scale_120,
            glass_blur_pct: self.glass_blur_pct.min(100),
            glass_opacity_pct: self.glass_opacity_pct.min(100),
            glass_tint: None,
            dock_position: self.dock_position,
            blur_enabled: self.blur_enabled && !self.quick_settings.power_saver,
            hardware_accelerated: policy.quality != MaterialQuality::Solid,
            ..dl_design::DesignSystem::default()
        }
        .resolve()
    }

    #[deprecated(
        since = "0.2.0",
        note = "Use ShellState::resolved_theme() instead. Retained for sibling DroidLinux compatibility."
    )]
    #[allow(deprecated)]
    pub fn tokens(&self) -> dl_core::DesignTokens {
        dl_core::DesignTokens::for_mode(self.theme_mode).with_accent(self.accent_color)
    }

    pub fn material_policy(&self) -> MaterialPolicy {
        let reduced = self.reduced_motion || self.quick_settings.power_saver;
        let mut policy = MaterialPolicy::resolve(self.capabilities, reduced, self.high_contrast);
        if (!self.blur_enabled || self.quick_settings.power_saver)
            && policy.quality == MaterialQuality::GlassBlur
        {
            policy.quality = MaterialQuality::TranslucentFlat;
        }
        policy
    }

    pub fn responsive_policy(&self) -> dl_design::ResponsivePolicy {
        let usable = self.output.usable_bounds();
        dl_design::ResponsivePolicy::compute(
            Size::new(usable.width, usable.height),
            self.output.scale_120,
            if self.capabilities.input.touch {
                dl_design::DensityMode::TouchFirst
            } else {
                dl_design::DensityMode::PointerFirst
            },
        )
    }

    pub fn layout_inputs(&self, window_count: usize) -> LayoutInputs {
        let compact = self.output.usable_bounds().width
            < dl_design::ResponsiveBreakpoints::SIDEBAR_DRAWER_MAX;
        let reserved = if compact {
            DOCK_RESERVED_COMPACT
        } else {
            DOCK_RESERVED_WIDE
        };
        LayoutInputs {
            output: self.output,
            top_bar_height: self.top_bar_height(),
            dock_reserved_height: if self.dock_position == dl_core::DockPosition::Bottom {
                reserved
            } else {
                0
            },
            dock_position: self.dock_position,
            dock_reserved_width: if self.dock_position.is_vertical() {
                reserved
            } else {
                0
            },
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
        let q = self.search_query.trim();
        if q.is_empty() {
            return self.apps.iter().collect();
        }
        let mut ranked: Vec<(i32, &AppEntry)> = self
            .apps
            .iter()
            .filter_map(|a| {
                let s_name = dl_kit::overlays::fuzzy_score(q, &a.name);
                let s_comment = dl_kit::overlays::fuzzy_score(q, &a.comment);
                let s_cat = a
                    .categories
                    .iter()
                    .filter_map(|c| dl_kit::overlays::fuzzy_score(q, c))
                    .max();
                [s_name, s_comment, s_cat]
                    .into_iter()
                    .flatten()
                    .max()
                    .map(|score| (score, a))
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        ranked.into_iter().map(|(_, a)| a).collect()
    }

    pub fn filtered_windows<'a>(&self, windows: &'a [&'a WindowRecord]) -> Vec<&'a WindowRecord> {
        let q = self.search_query.trim();
        if q.is_empty() {
            return windows.to_vec();
        }
        let mut ranked: Vec<(i32, &'a WindowRecord)> = windows
            .iter()
            .copied()
            .filter_map(|w| {
                let st = dl_kit::overlays::fuzzy_score(q, &w.title);
                let sa = dl_kit::overlays::fuzzy_score(q, &w.app_id);
                st.into_iter().chain(sa).max().map(|score| (score, w))
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        ranked.into_iter().map(|(_, w)| w).collect()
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

    /// Reorders a pinned Dock app into `target_index` (clamped safely to `0..len`).
    pub fn reorder_dock_pinned(&mut self, desktop_id: &str, target_index: usize) -> bool {
        let Some(from) = self.dock_pinned.iter().position(|id| id == desktop_id) else {
            return false;
        };
        let len = self.dock_pinned.len();
        if len < 2 {
            return false;
        }
        let clamped = target_index.min(len - 1);
        if clamped == from {
            return false;
        }
        let item = self.dock_pinned.remove(from);
        self.dock_pinned.insert(clamped, item);
        true
    }

    /// Default path for persisting pinned Dock order (`~/.config/dl/dock-order.toml`).
    pub fn default_dock_order_path() -> std::path::PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                return std::path::PathBuf::from(xdg).join("dl/dock-order.toml");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return std::path::PathBuf::from(home).join(".config/dl/dock-order.toml");
            }
        }
        std::path::PathBuf::from("/tmp/dl-dock-order.toml")
    }

    /// Atomically writes `pinned` desktop IDs to `path` without breaking `DLIP v4`.
    pub fn save_dock_order_to(path: &std::path::Path, pinned: &[String]) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let mut buf = String::from("# DLDesktop pinned Dock order\n");
        for id in pinned {
            if !id.is_empty() && !id.contains('\n') && !id.contains('\0') {
                buf.push_str(id);
                buf.push('\n');
            }
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, buf).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("rename {}: {e}", path.display())
        })
    }

    /// Loads pinned Dock order previously persisted via [`Self::save_dock_order_to`].
    pub fn load_dock_order_from(path: &std::path::Path) -> Vec<String> {
        std::fs::read_to_string(path)
            .ok()
            .map(|text| {
                text.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns the real context actions valid for a given Dock item.
    pub fn dock_icon_actions(
        &self,
        item: &DockItem,
        all_windows: &[WindowRecord],
    ) -> Vec<DockIconAction> {
        let mut acts = Vec::new();
        if let Some(&wid) = item.running_windows.first() {
            if let Some(w) = all_windows.iter().find(|w| w.id == wid) {
                if w.state == WindowState::Minimized {
                    acts.push(DockIconAction::Restore);
                } else if w.focused {
                    acts.push(DockIconAction::Minimize);
                } else {
                    acts.push(DockIconAction::Focus);
                }
                acts.push(DockIconAction::Close);
            }
        } else {
            acts.push(DockIconAction::Open);
        }
        if item.pinned {
            acts.push(DockIconAction::Unpin);
        } else {
            acts.push(DockIconAction::Pin);
        }
        acts
    }

    /// Executes a chosen long-press Dock icon action.
    pub fn apply_dock_icon_action(
        &mut self,
        desktop_id: &str,
        action: DockIconAction,
        all_windows: &[WindowRecord],
    ) -> Vec<ShellAction> {
        self.dock_context_menu = None;
        let running = self
            .dock_items(all_windows)
            .into_iter()
            .find(|i| i.id == desktop_id)
            .and_then(|i| i.running_windows.first().copied());
        match action {
            DockIconAction::Open => vec![
                ShellAction::LaunchApp {
                    desktop_id: desktop_id.to_owned(),
                },
                ShellAction::Redraw,
            ],
            DockIconAction::Focus => running
                .map(|w| vec![ShellAction::FocusWindow(w), ShellAction::Redraw])
                .unwrap_or_default(),
            DockIconAction::Minimize => running
                .map(|w| vec![ShellAction::MinimizeWindow(w), ShellAction::Redraw])
                .unwrap_or_default(),
            DockIconAction::Restore => running
                .map(|w| vec![ShellAction::RestoreWindow(w), ShellAction::Redraw])
                .unwrap_or_default(),
            DockIconAction::Close => running
                .map(|w| vec![ShellAction::CloseWindow(w), ShellAction::Redraw])
                .unwrap_or_default(),
            DockIconAction::Pin => {
                self.pin_app(desktop_id);
                vec![
                    ShellAction::SaveDockOrder {
                        pinned: self.dock_pinned.clone(),
                    },
                    ShellAction::Redraw,
                ]
            }
            DockIconAction::Unpin => {
                self.unpin_app(desktop_id);
                vec![
                    ShellAction::SaveDockOrder {
                        pinned: self.dock_pinned.clone(),
                    },
                    ShellAction::Redraw,
                ]
            }
        }
    }

    /// Long-pressing a Dock icon exposes real actions without launching the app.
    pub fn on_dock_long_press(
        &mut self,
        pos: Point,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
    ) -> bool {
        let regions = self.compute_regions(workspaces, all_windows, active_workspace);
        for (rect, item) in regions.dock_slots {
            if rect.contains(pos) {
                let acts = self.dock_icon_actions(&item, all_windows);
                self.dock_context_menu = Some((item.id, rect, acts));
                self.dock_drag = None;
                return true;
            }
        }
        false
    }

    /// Begins tracking a Dock icon drag for reordering pinned apps (works on Bottom/Left/Right).
    pub fn begin_dock_drag(
        &mut self,
        pos: Point,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
    ) -> bool {
        let regions = self.compute_regions(workspaces, all_windows, active_workspace);
        for (idx, (rect, item)) in regions.dock_slots.into_iter().enumerate() {
            if item.pinned && rect.contains(pos) {
                self.dock_context_menu = None;
                self.dock_drag = Some((item.id, pos, idx, false));
                return true;
            }
        }
        false
    }

    /// Updates Dock insertion index during drag along the Dock's active axis.
    pub fn update_dock_drag(
        &mut self,
        pos: Point,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
    ) -> bool {
        let Some((id, start, _cur, mut moved)) = self.dock_drag.clone() else {
            return false;
        };
        let dist = ((pos.x - start.x).abs() + (pos.y - start.y).abs()) as f32;
        if dist >= self.touch_config.drag_threshold_px {
            moved = true;
        }
        let regions = self.compute_regions(workspaces, all_windows, active_workspace);
        let vertical = self.dock_position.is_vertical();
        let pinned_slots: Vec<Rect> = regions
            .dock_slots
            .into_iter()
            .filter(|(_, it)| it.pinned)
            .map(|(r, _)| r)
            .collect();
        let mut insert_idx = pinned_slots.len().saturating_sub(1);
        for (i, r) in pinned_slots.iter().enumerate() {
            let center = if vertical {
                r.y + r.height as i32 / 2
            } else {
                r.x + r.width as i32 / 2
            };
            let coord = if vertical { pos.y } else { pos.x };
            if coord < center {
                insert_idx = i;
                break;
            }
        }
        self.dock_drag = Some((id, start, insert_idx, moved));
        moved
    }

    /// Finalizes Dock reorder without launching the dragged application.
    pub fn finish_dock_drag(&mut self) -> Vec<ShellAction> {
        let Some((id, _start, target_idx, moved)) = self.dock_drag.take() else {
            return Vec::new();
        };
        if moved && self.reorder_dock_pinned(&id, target_idx) {
            return vec![
                ShellAction::SaveDockOrder {
                    pinned: self.dock_pinned.clone(),
                },
                ShellAction::Redraw,
            ];
        }
        vec![ShellAction::Redraw]
    }

    /// Begins dragging a window card inside Overview to move it between workspaces.
    pub fn begin_overview_drag(
        &mut self,
        pos: Point,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
    ) -> bool {
        if self.mode != ShellMode::Overview {
            return false;
        }
        let regions = self.compute_regions(workspaces, all_windows, active_workspace);
        for (card, close_btn, wid) in regions.overview_cards {
            if card.contains(pos) && !close_btn.contains(pos) {
                self.overview_drag = Some((wid, pos, None, false));
                return true;
            }
        }
        false
    }

    /// Updates hovered workspace pill target during Overview window card drag.
    pub fn update_overview_drag(
        &mut self,
        pos: Point,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
    ) -> bool {
        let Some((wid, start, _old_target, mut moved)) = self.overview_drag else {
            return false;
        };
        let dist = ((pos.x - start.x).abs() + (pos.y - start.y).abs()) as f32;
        if dist >= self.touch_config.drag_threshold_px {
            moved = true;
        }
        let regions = self.compute_regions(workspaces, all_windows, active_workspace);
        let hovered_ws = regions
            .workspace_pills
            .into_iter()
            .find(|(r, _)| r.contains(pos))
            .map(|(_, ws)| ws);
        self.overview_drag = Some((wid, start, hovered_ws, moved));
        moved
    }

    /// Completes Overview window drag, moving window to target workspace if valid.
    pub fn finish_overview_drag(&mut self) -> Vec<ShellAction> {
        let Some((wid, _start, target_ws, moved)) = self.overview_drag.take() else {
            return Vec::new();
        };
        if moved {
            if let Some(ws) = target_ws {
                return vec![
                    ShellAction::MoveWindowToWorkspace {
                        id: wid,
                        workspace: ws,
                    },
                    ShellAction::Redraw,
                ];
            }
            return vec![ShellAction::Redraw];
        }
        self.mode = ShellMode::Desktop;
        vec![ShellAction::FocusWindow(wid), ShellAction::Redraw]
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
            self.unread_notifications = true;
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
        self.unread_notifications = true;
        Some(id)
    }

    pub fn dismiss_notification(&mut self, id: u64) {
        self.notifications.retain(|n| n.id != id);
        if self.notifications.is_empty() {
            self.unread_notifications = false;
        }
    }

    pub fn dismiss_all_notifications(&mut self) {
        self.notifications.clear();
        self.unread_notifications = false;
    }

    pub fn toggle_mode(&mut self, target: ShellMode) {
        self.active_drag = None;
        self.mode = if self.mode == target {
            ShellMode::Desktop
        } else {
            target
        };
        if self.mode == ShellMode::QuickSettings {
            self.unread_notifications = false;
        }
    }

    /// Builds Dock entries from pinned `desktop_id`s plus currently open windows
    /// (including minimized ones so users can always restore them).
    pub fn dock_items(&self, all_windows: &[WindowRecord]) -> Vec<DockItem> {
        let mut items: Vec<DockItem> = Vec::new();
        for pinned_id in &self.dock_pinned {
            let app = self.apps.iter().find(|a| &a.desktop_id == pinned_id);
            let label = app
                .map(|a| a.name.clone())
                .unwrap_or_else(|| pinned_id.clone());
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
                    label: if win.title.is_empty() {
                        win.app_id.clone()
                    } else {
                        win.title.clone()
                    },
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
        let small_720 = safe.width < 720;
        let narrow = matches!(layout_class, LayoutClass::Compact | LayoutClass::Portrait);
        let bar_h = self.top_bar_height().min(safe.height);
        let top_bar = Rect::new(safe.x, safe.y, safe.width, bar_h);
        // Detect a top-center camera punch-hole cutout so the Top Bar hugs both sides
        // symmetrically around the cutout instead of wasting an entire bar height above it.
        let center_notch = self.top_notch.filter(|n| {
            n.width > 0
                && n.height > 0
                && n.x > safe.x + 60
                && n.right() < safe.right() - 60
                && n.y < bar_h as i32
        });
        let ov_w = match layout_class {
            LayoutClass::WideDesktop => 180u32,
            LayoutClass::Tablet => 150u32,
            LayoutClass::Portrait => 140u32,
            LayoutClass::Compact => 118u32,
        };
        let left_limit = center_notch
            .map(|n| n.x.saturating_sub(10))
            .unwrap_or(top_bar.x + (top_bar.width / 2) as i32);
        let avail_left = left_limit.saturating_sub(top_bar.x + 12).max(40) as u32;
        let btn_system_menu = Rect::new(top_bar.x + 12, top_bar.y, ov_w.min(avail_left), bar_h);

        // Right cluster laid out right-to-left (§5 exact order):
        //   Launcher grid-dots -> Wi-Fi -> BT -> Speaker -> Battery -> Clock -> Bell -> Avatar
        let mut rx = top_bar.right().saturating_sub(12);
        let min_left = center_notch
            .map(|n| n.right().saturating_add(10))
            .unwrap_or(btn_system_menu.right() + 6);
        let btn_avatar = if !small_720 && rx - 30 >= min_left {
            rx -= 30;
            Some(Rect::new(rx, top_bar.y, 28, bar_h))
        } else {
            None
        };
        let bell_w = 28i32.min((rx - min_left).max(0));
        rx -= bell_w;
        let btn_notifications = Rect::new(rx, top_bar.y, bell_w.max(0) as u32, bar_h);

        let clock_w: u32 = if !small_720 && !self.date_label.is_empty() {
            if center_notch.is_some() && safe.width < 900 {
                52
            } else {
                136
            }
        } else {
            50
        };
        let battery_w: u32 =
            if !small_720 && self.quick_settings.battery_pct.is_some() && center_notch.is_none() {
                46
            } else {
                0
            };
        let status_icons_w: u32 = match layout_class {
            LayoutClass::WideDesktop | LayoutClass::Tablet => 46,
            LayoutClass::Portrait if !small_720 && center_notch.is_none() => 44,
            _ => 0,
        };
        let qs_desired = clock_w + battery_w + status_icons_w + 8;
        let qs_w = qs_desired.min((rx - min_left).max(0) as u32);
        rx -= qs_w as i32;
        let btn_quick_settings = Rect::new(rx, top_bar.y, qs_w, bar_h);

        let btn_speaker = if rx - 24 >= min_left {
            rx -= 24;
            Some(Rect::new(rx, top_bar.y, 24, bar_h))
        } else {
            None
        };
        let btn_launcher_top = if rx - 26 >= min_left {
            rx -= 26;
            Some(Rect::new(rx, top_bar.y, 26, bar_h))
        } else {
            None
        };

        // Single Dock geometry supporting Bottom (default), Left, and Right
        // with identical slot sizing, padding, and upright icon artwork.
        let dock_items = self.dock_items(all_windows);
        let (max_pct, base_slot, base_gap, min_gap, divider_extra, pad_x, pad_y) =
            match layout_class {
                LayoutClass::WideDesktop => (92u32, 50u32, 7u32, 5u32, 9u32, 10u32, 8u32),
                LayoutClass::Tablet => (94u32, 46u32, 7u32, 5u32, 9u32, 10u32, 8u32),
                LayoutClass::Portrait => (94u32, 46u32, 7u32, 5u32, 9u32, 10u32, 8u32),
                LayoutClass::Compact => (96u32, 42u32, 6u32, 4u32, 7u32, 8u32, 7u32),
            };
        let slot_size = if self.dock_size_px == 52 {
            base_slot
        } else {
            (self.dock_size_px as u32).clamp(36, 72)
        };
        let dock_edge_margin = 6u32;
        let total_buttons = dock_items.len() + 2; // Launcher + Overview
        let gap_count = total_buttons.saturating_sub(1) as u32;
        let (dock, dock_launcher_btn, dock_overview_btn, dock_slots) = match self.dock_position {
            dl_core::DockPosition::Bottom => {
                let dock_h = slot_size + pad_y * 2;
                let max_dock_w = ((safe.width * max_pct) / 100).max(slot_size * 2 + pad_x * 2);
                let fixed_w = (total_buttons as u32)
                    .saturating_mul(slot_size)
                    .saturating_add(divider_extra + pad_x * 2);
                let slot_gap = if gap_count == 0 || fixed_w >= max_dock_w {
                    min_gap
                } else {
                    ((max_dock_w - fixed_w) / gap_count).clamp(min_gap, base_gap)
                };
                let desired_dock_w = fixed_w.saturating_add(gap_count.saturating_mul(slot_gap));
                let dock_w = desired_dock_w
                    .min(max_dock_w)
                    .min(safe.width)
                    .max(slot_size * 2 + pad_x * 2);
                let dock_x = safe.x + (safe.width.saturating_sub(dock_w) as i32) / 2;
                let dock_y = safe
                    .bottom()
                    .saturating_sub((dock_h + dock_edge_margin) as i32);
                let dock = Rect::new(dock_x, dock_y, dock_w, dock_h);
                let inner_y = dock.y + ((dock.height.saturating_sub(slot_size)) as i32) / 2;
                let mut cx = dock.x + pad_x as i32;
                let step = (slot_size + slot_gap) as i32;
                let launcher = Rect::new(cx, inner_y, slot_size, slot_size);
                cx += step;
                let overview = Rect::new(cx, inner_y, slot_size, slot_size);
                cx += step + divider_extra as i32;
                let mut slots = Vec::new();
                for item in dock_items {
                    if cx + slot_size as i32 > dock.right() - pad_x as i32 + 2 {
                        break;
                    }
                    slots.push((Rect::new(cx, inner_y, slot_size, slot_size), item));
                    cx += step;
                }
                (dock, launcher, overview, slots)
            }
            dl_core::DockPosition::Left | dl_core::DockPosition::Right => {
                let dock_w = slot_size + pad_y * 2;
                let avail_h = safe.height.saturating_sub(self.top_bar_height());
                let max_dock_h = ((avail_h * max_pct) / 100).max(slot_size * 2 + pad_x * 2);
                let fixed_h = (total_buttons as u32)
                    .saturating_mul(slot_size)
                    .saturating_add(divider_extra + pad_x * 2);
                let slot_gap = if gap_count == 0 || fixed_h >= max_dock_h {
                    min_gap
                } else {
                    ((max_dock_h - fixed_h) / gap_count).clamp(min_gap, base_gap)
                };
                let desired_dock_h = fixed_h.saturating_add(gap_count.saturating_mul(slot_gap));
                let dock_h = desired_dock_h
                    .min(max_dock_h)
                    .min(avail_h)
                    .max(slot_size * 2 + pad_x * 2);
                let dock_x = if self.dock_position == dl_core::DockPosition::Left {
                    safe.x + dock_edge_margin as i32
                } else {
                    safe.right()
                        .saturating_sub((dock_w + dock_edge_margin) as i32)
                };
                let dock_y = safe.y
                    + self.top_bar_height() as i32
                    + (avail_h.saturating_sub(dock_h) as i32) / 2;
                let dock = Rect::new(dock_x, dock_y, dock_w, dock_h);
                let inner_x = dock.x + ((dock.width.saturating_sub(slot_size)) as i32) / 2;
                let mut cy = dock.y + pad_x as i32;
                let step = (slot_size + slot_gap) as i32;
                let launcher = Rect::new(inner_x, cy, slot_size, slot_size);
                cy += step;
                let overview = Rect::new(inner_x, cy, slot_size, slot_size);
                cy += step + divider_extra as i32;
                let mut slots = Vec::new();
                for item in dock_items {
                    if cy + slot_size as i32 > dock.bottom() - pad_x as i32 + 2 {
                        break;
                    }
                    slots.push((Rect::new(inner_x, cy, slot_size, slot_size), item));
                    cy += step;
                }
                (dock, launcher, overview, slots)
            }
        };

        let work = inputs.work_area();
        let mut desktop_icons = Vec::new();
        if self.mode == ShellMode::Desktop
            && self.ui_style == UiStyle::Mobile
            && !self.apps.is_empty()
        {
            let ordered = self.mobile_apps();
            let (cols, tile_w, tile_h, gap_x, gap_y, start_x, max_scroll) =
                self.mobile_grid_metrics(work);
            let scroll_y = self.mobile_scroll_y.clamp(0, max_scroll);
            let grid_top = work.y + 88 - scroll_y;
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
        let mut launcher_search = None;
        let mut launcher_ws_cards = Vec::new();
        let mut launcher_ws_add = None;
        let mut quick_toggles = Vec::new();
        let mut qs_brightness_slider = None;
        let mut qs_volume_slider = None;
        let mut qs_notif_card = None;
        let mut notif_dismiss_all = None;
        let mut notif_dismiss_items = Vec::new();
        let mut system_menu_items = Vec::new();

        match self.mode {
            ShellMode::Desktop => {}
            ShellMode::Overview => {
                let panel = work;
                overlay_panel = Some(panel);
                let pill_h = 34u32;
                let pill_w = 96u32;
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
                    let cols = if narrow { 2usize } else { 3usize }
                        .min(visible.len())
                        .max(1);
                    let rows = visible.len().div_ceil(cols);
                    let grid_top = py + pill_h as i32 + 12;
                    let grid_h = panel.bottom().saturating_sub(grid_top + 12).max(1) as u32;
                    let grid_w = panel.width.saturating_sub(24);
                    let gap = 12u32;
                    let cell_w = grid_w.saturating_sub(gap * (cols.saturating_sub(1) as u32))
                        / (cols as u32);
                    let cell_h = grid_h.saturating_sub(gap * (rows.saturating_sub(1) as u32))
                        / (rows as u32);
                    for (idx, w) in visible.iter().enumerate() {
                        let col = (idx % cols) as u32;
                        let row = (idx / cols) as u32;
                        let cx = panel.x + 12 + (col * (cell_w + gap)) as i32;
                        let cy = grid_top + (row * (cell_h + gap)) as i32;
                        let card = Rect::new(cx, cy, cell_w, cell_h);
                        let close_btn =
                            Rect::new(card.right().saturating_sub(32), card.y + 4, 28, 28);
                        overview_cards.push((card, close_btn, w.id));
                    }
                }
            }
            ShellMode::Launcher => {
                // §12 full-screen Launcher with centered 4-col grid and right Workspaces column >=900px.
                let wide_launcher = work.width >= 900;
                let pw = if wide_launcher {
                    760u32.min(work.width.saturating_sub(48))
                } else {
                    work.width.saturating_sub(24)
                };
                let ph = (work.height * 80 / 100)
                    .max(260)
                    .min(work.height.saturating_sub(16));
                let px = work.x + (work.width.saturating_sub(pw) as i32) / 2;
                let py = work.y + (work.height.saturating_sub(ph) as i32) / 2;
                let panel = Rect::new(px, py, pw, ph);
                overlay_panel = Some(panel);

                let ws_col_w = if wide_launcher { 216u32 } else { 0u32 };
                let col_gap = if wide_launcher { 20u32 } else { 0u32 };
                let grid_area_w = panel.width.saturating_sub(ws_col_w + col_gap + 28);
                let grid_x = panel.x + 14;
                let search_w = grid_area_w.min(420);
                let search_x = grid_x + (grid_area_w.saturating_sub(search_w) as i32) / 2;
                let search_rect = Rect::new(search_x, panel.y + 14, search_w, 38);
                launcher_search = Some(search_rect);

                let filtered = self.filtered_apps();
                let cols = if compact && grid_area_w < 340 {
                    3usize
                } else {
                    4usize
                };
                let gap = 10u32;
                let cell_w =
                    grid_area_w.saturating_sub(gap * (cols.saturating_sub(1) as u32)) / cols as u32;
                let icon_sz = if wide_launcher { 62u32 } else { 50u32 };
                let cell_h = icon_sz + 26;
                let grid_top = search_rect.bottom() + 18;
                for (idx, app) in filtered.iter().enumerate() {
                    let col = (idx % cols) as u32;
                    let row = (idx / cols) as u32;
                    let cy = grid_top + (row * (cell_h + gap)) as i32;
                    if cy + cell_h as i32 > panel.bottom() - 12 {
                        break;
                    }
                    let cx = grid_x + (col * (cell_w + gap)) as i32;
                    launcher_slots
                        .push((Rect::new(cx, cy, cell_w, cell_h), app.desktop_id.clone()));
                }

                if wide_launcher {
                    let wx = panel.right() - ws_col_w as i32 - 14;
                    let mut wy = panel.y + 42;
                    let card_h = 98u32;
                    for ws in workspaces {
                        if wy + card_h as i32 > panel.bottom() - 52 {
                            break;
                        }
                        launcher_ws_cards.push((Rect::new(wx, wy, ws_col_w, card_h), ws.id));
                        wy += (card_h + 10) as i32;
                    }
                    if wy + 34 <= panel.bottom() - 10 {
                        launcher_ws_add = Some(Rect::new(wx, wy, ws_col_w, 34));
                    }
                }
            }
            ShellMode::QuickSettings => {
                // §10 Quick Settings: 330px wide (viewport - 24 on <720px), r=19, pad 14.
                let pw = if small_720 {
                    work.width.saturating_sub(24)
                } else {
                    330u32.min(work.width.saturating_sub(24))
                };
                let ph = 416u32.min(work.height.saturating_sub(12));
                let px = safe.right().saturating_sub(pw as i32 + 12);
                let py = top_bar.bottom() + 6;
                let panel = Rect::new(px, py, pw, ph);
                overlay_panel = Some(panel);

                let pad = 14u32;
                let inner_w = panel.width.saturating_sub(pad * 2);
                let gap = 8u32;
                let tile_w = inner_w.saturating_sub(gap) / 2;
                let tile_h = 52u32;
                let tiles = [
                    QuickToggle::Wifi,
                    QuickToggle::Bluetooth,
                    QuickToggle::Airplane,
                    QuickToggle::Cast,
                ];
                for (idx, kind) in tiles.into_iter().enumerate() {
                    let col = (idx % 2) as u32;
                    let row = (idx / 2) as u32;
                    let bx = panel.x + pad as i32 + (col * (tile_w + gap)) as i32;
                    let by = panel.y + pad as i32 + (row * (tile_h + gap)) as i32;
                    if by + tile_h as i32 <= panel.bottom() - 8 {
                        quick_toggles.push((Rect::new(bx, by, tile_w, tile_h), kind));
                    }
                }

                let mut cy = panel.y + pad as i32 + (tile_h * 2 + gap) as i32 + 10;
                if cy + 30 <= panel.bottom() - 8 {
                    qs_brightness_slider = Some(Rect::new(panel.x + pad as i32, cy, inner_w, 30));
                    cy += 36;
                }
                if cy + 30 <= panel.bottom() - 8 {
                    qs_volume_slider = Some(Rect::new(panel.x + pad as i32, cy, inner_w, 30));
                    cy += 40;
                }
                let pill_gap = 8u32;
                let pill_w = inner_w.saturating_sub(pill_gap * 2) / 3;
                let pill_h = 34u32;
                if cy + pill_h as i32 <= panel.bottom() - 8 {
                    for (idx, kind) in [
                        QuickToggle::ThemeMode,
                        QuickToggle::DoNotDisturb,
                        QuickToggle::PowerSaver,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let bx = panel.x + pad as i32 + (idx as u32 * (pill_w + pill_gap)) as i32;
                        quick_toggles.push((Rect::new(bx, cy, pill_w, pill_h), kind));
                    }
                    cy += pill_h as i32 + 12;
                }

                let rem_h = panel.bottom() - pad as i32 - cy;
                if rem_h >= 68 {
                    let card = Rect::new(panel.x + pad as i32, cy, inner_w, rem_h as u32);
                    qs_notif_card = Some(card);
                    notif_dismiss_all = Some(Rect::new(
                        card.right().saturating_sub(68),
                        card.y + 6,
                        58,
                        22,
                    ));
                    let mut ny = card.y + 34;
                    for notif in self.notifications.iter().rev() {
                        let row_h = 44u32;
                        if ny + row_h as i32 > card.bottom() - 6 {
                            break;
                        }
                        let close = Rect::new(card.right().saturating_sub(30), ny + 10, 22, 22);
                        notif_dismiss_items.push((close, notif.id));
                        ny += (row_h + 6) as i32;
                    }
                }
            }
            ShellMode::Notifications => {
                let pw = if small_720 {
                    work.width.saturating_sub(24)
                } else {
                    330u32.min(work.width.saturating_sub(24))
                };
                let ph = (work.height * 65 / 100)
                    .max(160)
                    .min(work.height.saturating_sub(12));
                let px = safe.right().saturating_sub(pw as i32 + 12);
                let py = top_bar.bottom() + 6;
                let panel = Rect::new(px, py, pw, ph);
                overlay_panel = Some(panel);
                notif_dismiss_all = Some(Rect::new(
                    panel.right().saturating_sub(76),
                    panel.y + 10,
                    64,
                    28,
                ));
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
            ShellMode::SystemMenu => {
                // §15 glass dropdown menu: min-width 225, radius 11, padding 5.
                let mw = 228u32.min(work.width.saturating_sub(16));
                let row_h = if self.capabilities.input.touch {
                    34u32
                } else {
                    29u32
                };
                let items = [
                    (SystemMenuItem::Launcher, false),
                    (SystemMenuItem::Overview, false),
                    (SystemMenuItem::Settings, true),
                    (SystemMenuItem::ToggleClockWidget, false),
                    (SystemMenuItem::ToggleDarkMode, false),
                    (SystemMenuItem::TogglePowerSaver, false),
                    (SystemMenuItem::ToggleReducedMotion, false),
                    (SystemMenuItem::ToggleHighContrast, true),
                    (SystemMenuItem::Lock, false),
                    (SystemMenuItem::SwitchUser, false),
                    (SystemMenuItem::Suspend, false),
                    (SystemMenuItem::Restart, false),
                    (SystemMenuItem::ShutDown, false),
                    (SystemMenuItem::LogOut, false),
                ];
                let sep_count = items.iter().filter(|(_, sep)| *sep).count() as u32;
                let mh = (10 + items.len() as u32 * row_h + sep_count * 7)
                    .min(work.height.saturating_sub(12));
                let mx = if self.system_menu_anchor_right {
                    safe.right().saturating_sub(mw as i32 + 10)
                } else {
                    safe.x + 10
                };
                let my = top_bar.bottom() + 4;
                let panel = Rect::new(mx, my, mw, mh);
                overlay_panel = Some(panel);
                let mut iy = panel.y + 5;
                for (item, sep_after) in items {
                    if iy + row_h as i32 > panel.bottom() - 4 {
                        break;
                    }
                    system_menu_items.push((
                        Rect::new(panel.x + 5, iy, panel.width.saturating_sub(10), row_h),
                        item,
                    ));
                    iy += row_h as i32 + if sep_after { 7 } else { 0 };
                }
            }
        }

        ShellRegions {
            top_bar,
            btn_system_menu,
            btn_launcher_top,
            btn_speaker,
            btn_quick_settings,
            btn_notifications,
            btn_avatar,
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
            launcher_search,
            launcher_ws_cards,
            launcher_ws_add,
            quick_toggles,
            qs_brightness_slider,
            qs_volume_slider,
            qs_notif_card,
            notif_dismiss_all,
            notif_dismiss_items,
            system_menu_items,
        }
    }

    pub fn window_chrome_rects(&self, win: &WindowRecord) -> WindowChrome {
        let resolved = self.resolved_theme();
        let bar_h = resolved.recipes.window_chrome.titlebar_height_px;
        let frame = win.geometry;
        let titlebar = Rect::new(frame.x, frame.y, frame.width, bar_h.min(frame.height));
        let btn = CONTROL_HIT_SIZE;
        let btn_y = titlebar.y + ((titlebar.height.saturating_sub(btn)) as i32) / 2;
        // Horizon Glass rounded-square pill window control hit boxes.
        let (close_btn, min_btn, max_btn) = if self.titlebar_buttons_right {
            let close_r = Rect::new(
                titlebar.right().saturating_sub(12 + btn as i32),
                btn_y,
                btn,
                btn,
            );
            let max_r = Rect::new(close_r.x.saturating_sub(btn as i32), btn_y, btn, btn);
            let min_r = Rect::new(max_r.x.saturating_sub(btn as i32), btn_y, btn, btn);
            (close_r, min_r, max_r)
        } else {
            let close_l = Rect::new(titlebar.x + 12, btn_y, btn, btn);
            let min_l = Rect::new(close_l.right(), btn_y, btn, btn);
            let max_l = Rect::new(min_l.right(), btn_y, btn, btn);
            (close_l, min_l, max_l)
        };

        // Edge resize zones sit strictly below the titlebar so top-bar dragging never conflicts.
        let out = 12i32;
        let inn = 10i32;
        let corner_in = 24i32.min((frame.width / 3) as i32);
        let body_top = titlebar.bottom();
        let body_h = frame.bottom().saturating_sub(body_top).max(0) as u32;
        let corner_span_y = corner_in.min(body_h as i32);
        let edge_h = body_h.saturating_sub(corner_span_y as u32);
        let corner_y = frame.bottom().saturating_sub(corner_span_y);
        let bottom_w = frame.width.saturating_sub((corner_in * 2) as u32);

        let resize_left = Rect::new(frame.x - out, body_top, (out + inn) as u32, edge_h);
        let resize_right = Rect::new(frame.right() - inn, body_top, (out + inn) as u32, edge_h);
        let resize_bottom = Rect::new(
            frame.x + corner_in,
            frame.bottom() - inn,
            bottom_w,
            (out + inn) as u32,
        );
        let resize_bl = Rect::new(
            frame.x - out,
            corner_y,
            (out + corner_in) as u32,
            (corner_span_y + out) as u32,
        );
        let resize_br = Rect::new(
            frame.right() - corner_in,
            corner_y,
            (out + corner_in) as u32,
            (corner_span_y + out) as u32,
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
            resize_left,
            resize_right,
            resize_bottom,
            resize_bl,
            resize_br,
            content,
        }
    }

    fn apply_slider_pos(track: Rect, x: i32, min: u8, max: u8) -> u8 {
        let inner_x = track.x + 28;
        let inner_w = track.width.saturating_sub(56).max(1) as i32;
        let frac = ((x - inner_x) as f32 / inner_w as f32).clamp(0.0, 1.0);
        (min as f32 + frac * (max - min) as f32).round() as u8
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
            if regions.btn_system_menu.contains(pos) {
                if self.mode == ShellMode::SystemMenu && !self.system_menu_anchor_right {
                    self.mode = ShellMode::Desktop;
                } else {
                    self.system_menu_anchor_right = false;
                    self.mode = ShellMode::SystemMenu;
                }
                return vec![ShellAction::Redraw];
            }
            if regions.btn_avatar.is_some_and(|r| r.contains(pos)) {
                if self.mode == ShellMode::SystemMenu && self.system_menu_anchor_right {
                    self.mode = ShellMode::Desktop;
                } else {
                    self.system_menu_anchor_right = true;
                    self.mode = ShellMode::SystemMenu;
                }
                return vec![ShellAction::Redraw];
            }
            if regions.btn_launcher_top.is_some_and(|r| r.contains(pos)) {
                self.toggle_mode(ShellMode::Launcher);
                return vec![ShellAction::Redraw];
            }
            if regions.btn_speaker.is_some_and(|r| r.contains(pos)) {
                self.quick_settings.muted = !self.quick_settings.muted;
                return vec![ShellAction::Redraw];
            }
            if regions.btn_notifications.contains(pos) || regions.btn_quick_settings.contains(pos) {
                self.toggle_mode(ShellMode::QuickSettings);
                return vec![ShellAction::Redraw];
            }
            return vec![ShellAction::Redraw];
        }

        // 2. Dock always accessible (§8 click semantics: focused -> minimize, minimized -> restore, else focus/launch).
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
                        let win = all_windows.iter().find(|w| w.id == wid);
                        if let Some(w) = win {
                            if w.state == WindowState::Minimized {
                                return vec![ShellAction::RestoreWindow(wid), ShellAction::Redraw];
                            }
                            if w.focused {
                                return vec![ShellAction::MinimizeWindow(wid), ShellAction::Redraw];
                            }
                        }
                        return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
                    }
                    return vec![
                        ShellAction::LaunchApp {
                            desktop_id: item.id,
                        },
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
                    for (rect, ws_id) in regions.launcher_ws_cards {
                        if rect.contains(pos) {
                            self.mode = ShellMode::Desktop;
                            return vec![ShellAction::SwitchWorkspace(ws_id), ShellAction::Redraw];
                        }
                    }
                    if regions.launcher_ws_add.is_some_and(|r| r.contains(pos)) {
                        let name = format!("Workspace {}", workspaces.len() + 1);
                        return vec![ShellAction::AddWorkspace { name }, ShellAction::Redraw];
                    }
                    for (rect, desktop_id) in regions.launcher_slots {
                        if rect.contains(pos) {
                            self.mode = ShellMode::Desktop;
                            return vec![
                                ShellAction::LaunchApp { desktop_id },
                                ShellAction::Redraw,
                            ];
                        }
                    }
                    return vec![ShellAction::Redraw];
                }
                ShellMode::QuickSettings => {
                    if let Some(track) = regions.qs_brightness_slider {
                        if track.contains(pos) {
                            self.quick_settings.screen_brightness_pct =
                                Self::apply_slider_pos(track, pos.x, 25, 100);
                            self.active_drag = Some(DragKind::BrightnessSlider { track });
                            return vec![ShellAction::Redraw];
                        }
                    }
                    if let Some(track) = regions.qs_volume_slider {
                        if track.contains(pos) && self.quick_settings.volume_pct.is_some() {
                            self.quick_settings.volume_pct =
                                Some(Self::apply_slider_pos(track, pos.x, 0, 100));
                            self.quick_settings.muted = false;
                            self.active_drag = Some(DragKind::VolumeSlider { track });
                            return vec![ShellAction::Redraw];
                        }
                    }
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
                ShellMode::SystemMenu => {
                    for (rect, item) in regions.system_menu_items {
                        if rect.contains(pos) {
                            return self.apply_system_menu_item(item);
                        }
                    }
                    self.mode = ShellMode::Desktop;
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
            let mapped = win.state == WindowState::Mapped;
            let hit_resize = mapped
                && (chrome.resize_bl.contains(pos)
                    || chrome.resize_br.contains(pos)
                    || chrome.resize_left.contains(pos)
                    || chrome.resize_right.contains(pos)
                    || chrome.resize_bottom.contains(pos));
            if !chrome.frame.contains(pos) && !hit_resize {
                continue;
            }
            if chrome.close_btn.contains(pos) {
                self.active_drag = None;
                return vec![ShellAction::CloseWindow(wid), ShellAction::Redraw];
            }
            if chrome.min_btn.contains(pos) {
                self.active_drag = None;
                return vec![ShellAction::MinimizeWindow(wid), ShellAction::Redraw];
            }
            if chrome.max_btn.contains(pos) {
                self.active_drag = None;
                let act = if win.state == WindowState::Maximized {
                    ShellAction::RestoreWindow(wid)
                } else {
                    ShellAction::MaximizeWindow(wid)
                };
                return vec![act, ShellAction::Redraw];
            }
            // Top bar strictly moves (drag); never triggers resize.
            if chrome.titlebar.contains(pos) {
                if mapped {
                    self.active_drag = Some(DragKind::Move {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    });
                }
                return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
            }
            if mapped {
                let resize_kind = if chrome.resize_bl.contains(pos) {
                    Some(DragKind::ResizeBottomLeft {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    })
                } else if chrome.resize_br.contains(pos) {
                    Some(DragKind::ResizeBottomRight {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    })
                } else if chrome.resize_left.contains(pos) {
                    Some(DragKind::ResizeLeft {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    })
                } else if chrome.resize_right.contains(pos) {
                    Some(DragKind::ResizeRight {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    })
                } else if chrome.resize_bottom.contains(pos) {
                    Some(DragKind::ResizeBottom {
                        window: wid,
                        start_pointer: pos,
                        start_rect: win.geometry,
                    })
                } else {
                    None
                };
                if let Some(kind) = resize_kind {
                    self.active_drag = Some(kind);
                    return vec![ShellAction::FocusWindow(wid), ShellAction::Redraw];
                }
            }
            return vec![
                ShellAction::FocusWindow(wid),
                ShellAction::ForwardToCompositor,
            ];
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

    pub fn on_pointer_move(
        &mut self,
        pos: Point,
        all_windows: &[WindowRecord],
    ) -> Vec<ShellAction> {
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
            DragKind::BrightnessSlider { track } => {
                self.quick_settings.screen_brightness_pct =
                    Self::apply_slider_pos(track, pos.x, 25, 100);
                vec![ShellAction::Redraw]
            }
            DragKind::VolumeSlider { track } => {
                if self.quick_settings.volume_pct.is_some() {
                    self.quick_settings.volume_pct =
                        Some(Self::apply_slider_pos(track, pos.x, 0, 100));
                    self.quick_settings.muted = false;
                }
                vec![ShellAction::Redraw]
            }
            DragKind::Move {
                window,
                start_pointer,
                start_rect,
            } => {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == window && w.state == WindowState::Mapped)
                else {
                    self.active_drag = None;
                    return vec![ShellAction::Redraw];
                };
                let dx = pos.x - start_pointer.x;
                let dy = pos.y - start_pointer.y;
                let next = LayoutEngine::clamp_into(
                    Rect::new(
                        start_rect.x + dx,
                        start_rect.y + dy,
                        start_rect.width,
                        start_rect.height,
                    ),
                    work,
                    win.min_size,
                );
                vec![
                    ShellAction::MoveResizeWindow {
                        id: window,
                        rect: next,
                    },
                    ShellAction::Redraw,
                ]
            }
            DragKind::ResizeLeft {
                window,
                start_pointer,
                start_rect,
            } => {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == window && w.state == WindowState::Mapped)
                else {
                    self.active_drag = None;
                    return vec![ShellAction::Redraw];
                };
                let next = resize_rect_from_edges(
                    start_rect,
                    pos.x - start_pointer.x,
                    0,
                    true,
                    false,
                    work,
                    win.min_size,
                );
                vec![
                    ShellAction::MoveResizeWindow {
                        id: window,
                        rect: next,
                    },
                    ShellAction::Redraw,
                ]
            }
            DragKind::ResizeRight {
                window,
                start_pointer,
                start_rect,
            } => {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == window && w.state == WindowState::Mapped)
                else {
                    self.active_drag = None;
                    return vec![ShellAction::Redraw];
                };
                let next = resize_rect_from_edges(
                    start_rect,
                    pos.x - start_pointer.x,
                    0,
                    false,
                    false,
                    work,
                    win.min_size,
                );
                vec![
                    ShellAction::MoveResizeWindow {
                        id: window,
                        rect: next,
                    },
                    ShellAction::Redraw,
                ]
            }
            DragKind::ResizeBottom {
                window,
                start_pointer,
                start_rect,
            } => {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == window && w.state == WindowState::Mapped)
                else {
                    self.active_drag = None;
                    return vec![ShellAction::Redraw];
                };
                let next = resize_rect_from_edges(
                    start_rect,
                    0,
                    pos.y - start_pointer.y,
                    false,
                    true,
                    work,
                    win.min_size,
                );
                vec![
                    ShellAction::MoveResizeWindow {
                        id: window,
                        rect: next,
                    },
                    ShellAction::Redraw,
                ]
            }
            DragKind::ResizeBottomLeft {
                window,
                start_pointer,
                start_rect,
            } => {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == window && w.state == WindowState::Mapped)
                else {
                    self.active_drag = None;
                    return vec![ShellAction::Redraw];
                };
                let next = resize_rect_from_edges(
                    start_rect,
                    pos.x - start_pointer.x,
                    pos.y - start_pointer.y,
                    true,
                    true,
                    work,
                    win.min_size,
                );
                vec![
                    ShellAction::MoveResizeWindow {
                        id: window,
                        rect: next,
                    },
                    ShellAction::Redraw,
                ]
            }
            DragKind::ResizeBottomRight {
                window,
                start_pointer,
                start_rect,
            } => {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == window && w.state == WindowState::Mapped)
                else {
                    self.active_drag = None;
                    return vec![ShellAction::Redraw];
                };
                let next = resize_rect_from_edges(
                    start_rect,
                    pos.x - start_pointer.x,
                    pos.y - start_pointer.y,
                    false,
                    true,
                    work,
                    win.min_size,
                );
                vec![
                    ShellAction::MoveResizeWindow {
                        id: window,
                        rect: next,
                    },
                    ShellAction::Redraw,
                ]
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

    /// Aborts any active touch drag/grid/Dock/Overview interaction without triggering tap/launch actions.
    pub fn cancel_interaction(&mut self) {
        self.mobile_grid_drag = None;
        self.active_drag = None;
        self.dock_drag = None;
        self.dock_context_menu = None;
        self.overview_drag = None;
    }

    /// Handles double-tap on a floating window's titlebar (toggles maximize/restore).
    pub fn on_titlebar_double_tap(
        &mut self,
        pos: Point,
        windows: &[WindowRecord],
        active_workspace: WorkspaceId,
        top_first: &[WindowId],
    ) -> Vec<ShellAction> {
        let tb_h = self
            .resolved_theme()
            .recipes
            .window_chrome
            .titlebar_height_px as i32;
        for &wid in top_first {
            let Some(win) = windows.iter().find(|w| w.id == wid) else {
                continue;
            };
            if win.workspace != active_workspace || win.state == WindowState::Minimized {
                continue;
            }
            let r = win.geometry;
            let tb = Rect::new(r.x, r.y, r.width, tb_h.max(28) as u32);
            if tb.contains(pos) {
                let act = if win.state == WindowState::Maximized {
                    ShellAction::RestoreWindow(wid)
                } else {
                    ShellAction::MaximizeWindow(wid)
                };
                return vec![act, ShellAction::Redraw];
            }
        }
        Vec::new()
    }

    /// Navigates workspaces on a configured horizontal three-finger swipe.
    pub fn on_workspace_swipe(
        &mut self,
        dx: f32,
        workspaces: &[Workspace],
        active_workspace: WorkspaceId,
    ) -> Vec<ShellAction> {
        if !self.touch_config.three_finger_workspace_swipe
            || workspaces.len() < 2
            || dx.abs() < self.touch_config.swipe_threshold_px
        {
            return Vec::new();
        }
        let Some(cur) = workspaces.iter().position(|w| w.id == active_workspace) else {
            return Vec::new();
        };
        let next = if dx < 0.0 {
            (cur + 1).min(workspaces.len() - 1)
        } else {
            cur.saturating_sub(1)
        };
        if next == cur {
            return Vec::new();
        }
        vec![
            ShellAction::SwitchWorkspace(workspaces[next].id),
            ShellAction::Redraw,
        ]
    }

    fn apply_system_menu_item(&mut self, item: SystemMenuItem) -> Vec<ShellAction> {
        self.mode = ShellMode::Desktop;
        match item {
            SystemMenuItem::Launcher => {
                self.mode = ShellMode::Launcher;
                vec![ShellAction::Redraw]
            }
            SystemMenuItem::Overview => {
                self.mode = ShellMode::Overview;
                vec![ShellAction::Redraw]
            }
            SystemMenuItem::Settings => vec![
                ShellAction::LaunchApp {
                    desktop_id: "org.dl.settings.desktop".into(),
                },
                ShellAction::Redraw,
            ],
            SystemMenuItem::ToggleClockWidget => {
                self.show_clock_widget = !self.show_clock_widget;
                vec![ShellAction::Redraw]
            }
            SystemMenuItem::ToggleDarkMode => {
                self.theme_mode = match self.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                vec![
                    ShellAction::SetThemeMode(self.theme_mode),
                    ShellAction::Redraw,
                ]
            }
            SystemMenuItem::TogglePowerSaver => {
                self.quick_settings.power_saver = !self.quick_settings.power_saver;
                vec![ShellAction::Redraw]
            }
            SystemMenuItem::ToggleReducedMotion => {
                self.reduced_motion = !self.reduced_motion;
                vec![
                    ShellAction::SetReducedMotion(self.reduced_motion),
                    ShellAction::Redraw,
                ]
            }
            SystemMenuItem::ToggleHighContrast => {
                self.high_contrast = !self.high_contrast;
                vec![
                    ShellAction::SetHighContrast(self.high_contrast),
                    ShellAction::Redraw,
                ]
            }
            SystemMenuItem::Lock => {
                self.pending_power_confirm = None;
                self.session_locked = true;
                vec![ShellAction::LockSession, ShellAction::Redraw]
            }
            SystemMenuItem::SwitchUser => {
                self.pending_power_confirm = None;
                vec![ShellAction::SwitchUser, ShellAction::Redraw]
            }
            SystemMenuItem::Suspend => {
                self.pending_power_confirm = None;
                vec![
                    ShellAction::RequestPower(PowerAction::Suspend),
                    ShellAction::Redraw,
                ]
            }
            SystemMenuItem::Restart => {
                if self.pending_power_confirm == Some(PowerAction::Reboot) {
                    self.pending_power_confirm = None;
                    vec![
                        ShellAction::RequestPower(PowerAction::Reboot),
                        ShellAction::Redraw,
                    ]
                } else {
                    self.pending_power_confirm = Some(PowerAction::Reboot);
                    self.mode = ShellMode::SystemMenu;
                    vec![ShellAction::Redraw]
                }
            }
            SystemMenuItem::ShutDown => {
                if self.pending_power_confirm == Some(PowerAction::PowerOff) {
                    self.pending_power_confirm = None;
                    vec![
                        ShellAction::RequestPower(PowerAction::PowerOff),
                        ShellAction::Redraw,
                    ]
                } else {
                    self.pending_power_confirm = Some(PowerAction::PowerOff);
                    self.mode = ShellMode::SystemMenu;
                    vec![ShellAction::Redraw]
                }
            }
            SystemMenuItem::LogOut => {
                self.pending_power_confirm = None;
                vec![
                    ShellAction::RequestPower(PowerAction::Logout),
                    ShellAction::Redraw,
                ]
            }
        }
    }

    fn apply_quick_toggle(&mut self, kind: QuickToggle) -> Vec<ShellAction> {
        match kind {
            QuickToggle::Wifi => {
                if !self.quick_settings.airplane_mode && self.capabilities.system.networking {
                    if let Some(ref mut enabled) = self.quick_settings.wifi_enabled {
                        *enabled = !*enabled;
                    }
                }
                vec![ShellAction::Redraw]
            }
            QuickToggle::Bluetooth => {
                if !self.quick_settings.airplane_mode {
                    if let Some(ref mut enabled) = self.quick_settings.bluetooth_enabled {
                        *enabled = !*enabled;
                    }
                }
                vec![ShellAction::Redraw]
            }
            QuickToggle::Airplane => {
                self.quick_settings.airplane_mode = !self.quick_settings.airplane_mode;
                if self.quick_settings.airplane_mode {
                    if let Some(ref mut w) = self.quick_settings.wifi_enabled {
                        *w = false;
                    }
                    if let Some(ref mut b) = self.quick_settings.bluetooth_enabled {
                        *b = false;
                    }
                }
                vec![ShellAction::Redraw]
            }
            QuickToggle::Cast => {
                self.quick_settings.cast_searching = !self.quick_settings.cast_searching;
                vec![ShellAction::Redraw]
            }
            QuickToggle::ThemeMode => {
                self.theme_mode = match self.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                vec![
                    ShellAction::SetThemeMode(self.theme_mode),
                    ShellAction::Redraw,
                ]
            }
            QuickToggle::DoNotDisturb => {
                self.quick_settings.do_not_disturb = !self.quick_settings.do_not_disturb;
                vec![ShellAction::Redraw]
            }
            QuickToggle::PowerSaver => {
                self.quick_settings.power_saver = !self.quick_settings.power_saver;
                vec![ShellAction::Redraw]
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
    pub resize_left: Rect,
    pub resize_right: Rect,
    pub resize_bottom: Rect,
    pub resize_bl: Rect,
    pub resize_br: Rect,
    pub content: Rect,
}

/// Anchors the opposite edge while resizing so dragging past `min_size` or `work` never slides the window.
fn resize_rect_from_edges(
    start: Rect,
    dx: i32,
    dy: i32,
    move_left: bool,
    resize_bottom: bool,
    work: Rect,
    min_size: Size,
) -> Rect {
    let min_w = min_size.width.min(work.width).max(1) as i32;
    let min_h = min_size.height.min(work.height).max(1) as i32;

    let (x, w) = if move_left {
        let right = start.right();
        let max_w = (right - work.x).max(min_w);
        let new_w = (start.width as i32 - dx).clamp(min_w, max_w);
        (right - new_w, new_w as u32)
    } else if dx != 0 {
        let max_w = (work.right() - start.x).max(min_w);
        let new_w = (start.width as i32 + dx).clamp(min_w, max_w);
        (start.x, new_w as u32)
    } else {
        (start.x, start.width)
    };

    let h = if resize_bottom {
        let max_h = (work.bottom() - start.y).max(min_h);
        (start.height as i32 + dy).clamp(min_h, max_h) as u32
    } else {
        start.height
    };

    Rect::new(x, start.y, w, h)
}

fn matches_app(win_app_id: &str, desktop_id: &str) -> bool {
    let wa = win_app_id.trim_end_matches(".desktop");
    let da = desktop_id.trim_end_matches(".desktop");
    !wa.is_empty() && !da.is_empty() && wa.eq_ignore_ascii_case(da)
}
