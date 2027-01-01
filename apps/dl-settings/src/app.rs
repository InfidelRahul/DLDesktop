// SPDX-License-Identifier: MIT OR Apache-2.0
//! `SettingsRuntimeApp`: complete 16-category Horizon Luminous Glass DLKit
//! System Settings application backed by `~/.config/dl/appearance.toml`,
//! `$DL_DISPLAY_BRIDGE_DIR` (with 30s auto-revert), and real `ServiceRegistry`
//! Linux integrations.

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use dl_core::{DisplayPreset, DisplayScaleOverride, DockPosition, UiStyle};
use dl_kit::sdk::app::{
    mount_root, AppContext, Application, CommandDescriptor, CommandId, DirtyFlags, MenuBarModel,
    MenuModel, MenuNode, NodeId, Shortcut, UiNode, WindowId, WindowOptions,
};
use dl_kit::sdk::components::*;
use dl_kit::sdk::events::keycode;
use dl_kit::sdk::icons::IconName;
use dl_kit::sdk::layout::{InsetsPx, LayoutStyle, LengthSpec};
use dl_kit::sdk::media::{decode_image_file_rgba, scale_rgba_cover, ImageLimits};
use dl_kit::sdk::services::{FileDialogOptions, NotificationRequest};
use dl_kit::sdk::{AccentColor, Size};

use crate::display_bridge::{
    discover_active_mode, load_hardware_modes, request_hardware_mode_switch, HardwareMode,
    PendingDisplayChange, DISPLAY_REVERT_SECONDS,
};
use crate::schema::{
    load_settings, save_settings_atomic, search_settings, DlSettings, FontFamilyPref,
    OrientationPref, SearchResult, SettingsCategory, TitlebarSide, UiDensityPref, DOCK_SIZE_MAX,
    DOCK_SIZE_MIN, OPACITY_MAX, OPACITY_MIN, TEXT_SIZE_MAX, TEXT_SIZE_MIN,
};
use crate::views::{
    AccentSwatchesComponent, DesktopPreviewComponent, GlassPreviewTileComponent,
    SearchResultsOverlayComponent, SettingsSidebarComponent, SettingsUiModel,
    ThemeModePillsComponent, WallpaperPickerComponent, CMD_SYNC_UI, CMD_WALLPAPER_MORE,
};

pub const CMD_APPLY: &str = "settings.apply";
pub const CMD_CANCEL_STAGED: &str = "settings.cancel_staged";
pub const CMD_RESET_SECTION: &str = "settings.reset_section";
pub const CMD_RESET_ALL_REQUEST: &str = "settings.reset_all_request";
pub const CMD_RESET_ALL_CONFIRM: &str = "settings.reset_all_confirm";
pub const CMD_RESET_ALL_CANCEL: &str = "settings.reset_all_cancel";
pub const CMD_TOGGLE_SIDEBAR: &str = "settings.toggle_sidebar";
pub const CMD_TOGGLE_BLUR: &str = "settings.toggle_blur";
pub const CMD_REFRESH_CAPS: &str = "settings.refresh_capabilities";
pub const CMD_TOGGLE_WIFI: &str = "settings.toggle_wifi";
pub const CMD_TOGGLE_BT: &str = "settings.toggle_bluetooth";
pub const CMD_TOGGLE_MUTE: &str = "settings.toggle_mute";
pub const CMD_TEST_NOTIFY: &str = "settings.test_notification";
pub const CMD_DISPLAY_KEEP: &str = "settings.display_keep";
pub const CMD_DISPLAY_REVERT: &str = "settings.display_revert";
pub const CMD_FOCUS_SEARCH: &str = "settings.focus_search";
pub const CMD_CLEAR_SEARCH: &str = "settings.clear_search";
pub const CMD_OPEN_GITHUB: &str = "settings.open_github";
pub const CMD_COPY_SYSINFO: &str = "settings.copy_sysinfo";
pub const CMD_TOGGLE_SYS_DETAILS: &str = "settings.toggle_sys_details";

const TIMEOUT_OPTIONS: [u16; 7] = [0, 2, 5, 10, 15, 30, 60];

/// Explicitly staged display changes awaiting `Apply Changes` / `Cancel`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StagedDisplay {
    pub scale_override: Option<u8>,
    pub orientation_pref: Option<OrientationPref>,
    pub mode: Option<HardwareMode>,
}

impl StagedDisplay {
    pub fn is_empty(&self) -> bool {
        self.scale_override.is_none() && self.orientation_pref.is_none() && self.mode.is_none()
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(m) = self.mode {
            parts.push(format!("Mode {}", m.label()));
        }
        if let Some(sc) = self.scale_override {
            parts.push(format!(
                "Scale {}",
                DisplayScaleOverride::from_id(sc).label()
            ));
        }
        if let Some(o) = self.orientation_pref {
            parts.push(format!("Orientation {}", o.as_str()));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("Pending: {}", parts.join(" · "))
        }
    }
}

pub struct SettingsCore {
    pub config_dir: PathBuf,
    pub settings: DlSettings,
    pub committed_settings: DlSettings,
    pub staged: StagedDisplay,
    pub status: String,
    pub active_hw_mode: HardwareMode,
    pub pending_display: Option<PendingDisplayChange>,
    pub hw_modes: Vec<HardwareMode>,
    pub reset_all_confirm: bool,
    pub pending_cmd: Option<String>,
    pub pending_focus_key: Option<&'static str>,
}

impl SettingsCore {
    pub fn new(config_dir: PathBuf) -> Self {
        let settings = load_settings(&config_dir);
        let active_hw_mode = discover_active_mode();
        let hw_modes = load_hardware_modes(active_hw_mode);
        Self {
            config_dir,
            committed_settings: settings.clone(),
            settings,
            staged: StagedDisplay::default(),
            status: String::new(),
            active_hw_mode,
            pending_display: None,
            hw_modes,
            reset_all_confirm: false,
            pending_cmd: None,
            pending_focus_key: None,
        }
    }

    pub fn has_staged(&self) -> bool {
        !self.staged.is_empty()
    }

    pub fn effective_scale(&self) -> u8 {
        self.staged
            .scale_override
            .unwrap_or(self.settings.scale_override)
    }

    pub fn effective_orientation(&self) -> OrientationPref {
        self.staged
            .orientation_pref
            .unwrap_or(self.settings.orientation_pref)
    }

    /// Persists immediate settings cleanly, skipping duplicate disk writes when
    /// nothing actually changed.
    pub fn save_if_changed(&mut self, msg: &str) {
        self.settings.validate();
        if self.settings == self.committed_settings {
            return;
        }
        self.save(msg);
    }

    pub fn save(&mut self, msg: &str) {
        self.settings.validate();
        match save_settings_atomic(&self.config_dir, &self.settings) {
            Ok(()) => {
                self.committed_settings = self.settings.clone();
                self.status = msg.into();
            }
            Err(err) => {
                self.status = format!("Save failed: {err}");
            }
        }
    }

    pub fn stage_scale(&mut self, scale_id: u8) {
        let clamped = scale_id.min(DisplayScaleOverride::MAX_ID);
        self.staged.scale_override = if clamped == self.settings.scale_override {
            None
        } else {
            Some(clamped)
        };
        self.status = if self.has_staged() {
            self.staged.summary()
        } else {
            String::new()
        };
    }

    pub fn stage_orientation(&mut self, pref: OrientationPref) {
        self.staged.orientation_pref = if pref == self.settings.orientation_pref {
            None
        } else {
            Some(pref)
        };
        self.status = if self.has_staged() {
            self.staged.summary()
        } else {
            String::new()
        };
    }

    pub fn stage_mode(&mut self, mode: HardwareMode) {
        if self.pending_display.is_some() {
            self.status = "Confirm or revert the active display change first".into();
            return;
        }
        if !self.hw_modes.contains(&mode) {
            self.status = format!("Unsupported display mode: {}", mode.label());
            return;
        }
        self.staged.mode = if mode == self.active_hw_mode {
            None
        } else {
            Some(mode)
        };
        self.status = if self.has_staged() {
            self.staged.summary()
        } else {
            String::new()
        };
    }

    pub fn cancel_staged(&mut self) {
        self.staged = StagedDisplay::default();
        self.status = "Pending display changes discarded".into();
    }

    pub fn apply_staged(&mut self) {
        if self.staged.is_empty() {
            return;
        }
        let next_scale = self.staged.scale_override;
        let next_ori = self.staged.orientation_pref;
        let next_mode = self.staged.mode;
        self.staged = StagedDisplay::default();

        if let Some(mode) = next_mode {
            self.request_mode(mode);
        }
        if next_mode.is_none() {
            let mut changed = false;
            if let Some(sc) = next_scale {
                self.settings.resolution_preset = DisplayPreset::Standard720.id();
                self.settings.scale_override = sc;
                changed = true;
            }
            if let Some(o) = next_ori {
                self.settings.orientation_pref = o;
                changed = true;
            }
            if changed {
                self.save("Display settings applied");
            }
        }
    }

    /// Requests a hardware mode change through `$DL_DISPLAY_BRIDGE_DIR` with a
    /// strict 30-second confirmation/rollback transaction. Does **not** persist
    /// the new mode as committed until `Keep Changes` succeeds.
    pub fn request_mode(&mut self, mode: HardwareMode) {
        if self.pending_display.is_some() {
            self.status = "A display mode confirmation is already active".into();
            return;
        }
        if !mode.is_valid() || (!self.hw_modes.is_empty() && !self.hw_modes.contains(&mode)) {
            self.status = format!("Unsupported display mode: {}", mode.label());
            return;
        }
        let prev_mode = self.active_hw_mode;
        let prev_preset = self.settings.resolution_preset;
        let prev_scale = self.settings.scale_override;
        let prev_ori = self.settings.orientation_pref.idx() as u8;
        if let Err(err) = request_hardware_mode_switch(mode) {
            self.status = err;
            return;
        }
        self.active_hw_mode = mode;
        // Hardware mode switch resets Retina scale override to Auto for the trial.
        let req_scale = DisplayScaleOverride::Auto.id();
        self.pending_display = Some(PendingDisplayChange::start(
            prev_mode,
            prev_preset,
            prev_scale,
            prev_ori,
            mode,
            req_scale,
            prev_ori,
        ));
        self.status = format!(
            "Switched to {} — Keep Changes or reverting in {:.0}s",
            mode.label(),
            DISPLAY_REVERT_SECONDS
        );
    }

    pub fn keep_pending_display(&mut self) {
        if let Some(p) = self.pending_display.take() {
            self.active_hw_mode = p.requested_mode;
            self.settings.resolution_preset = DisplayPreset::Standard720.id();
            self.settings.scale_override = p.requested_scale;
            self.settings.orientation_pref =
                OrientationPref::from_idx(p.requested_orientation as usize);
            self.save(&format!("Kept display mode {}", p.requested_mode.label()));
        }
    }

    pub fn revert_pending_display(&mut self, reason: &str) {
        if let Some(p) = self.pending_display.take() {
            self.active_hw_mode = p.previous_mode;
            self.settings.resolution_preset = p.previous_preset;
            self.settings.scale_override = p.previous_scale;
            self.settings.orientation_pref =
                OrientationPref::from_idx(p.previous_orientation as usize);
            if p.previous_mode.is_valid() {
                if let Err(e) = request_hardware_mode_switch(p.previous_mode) {
                    self.status = format!("{reason} (restore bridge error: {e})");
                    return;
                }
            }
            self.status = reason.into();
        }
    }

    /// Resets **only** the active category without discarding unrelated staged edits.
    pub fn reset_current_category(&mut self) {
        let cat = self.settings.last_category;
        if cat == SettingsCategory::Display {
            self.staged = StagedDisplay::default();
            if self.pending_display.is_some() {
                self.revert_pending_display("Display mode reverted");
            }
        }
        self.settings.reset_category(cat);
        self.save(&format!("Reset {} to defaults", cat.label()));
    }
}

struct PageNodes {
    appearance: NodeId,
    desktop: NodeId,
    dock: NodeId,
    topbar: NodeId,
    windows: NodeId,
    display: NodeId,
    input: NodeId,
    gestures: NodeId,
    notifications: NodeId,
    sound: NodeId,
    network: NodeId,
    power: NodeId,
    applications: NodeId,
    users: NodeId,
    accessibility: NodeId,
    system: NodeId,
}

impl PageNodes {
    fn id_for(&self, cat: SettingsCategory) -> NodeId {
        match cat {
            SettingsCategory::Appearance => self.appearance,
            SettingsCategory::Desktop => self.desktop,
            SettingsCategory::Dock => self.dock,
            SettingsCategory::TopBar => self.topbar,
            SettingsCategory::Windows => self.windows,
            SettingsCategory::Display => self.display,
            SettingsCategory::Input => self.input,
            SettingsCategory::Gestures => self.gestures,
            SettingsCategory::Notifications => self.notifications,
            SettingsCategory::Sound => self.sound,
            SettingsCategory::Network => self.network,
            SettingsCategory::Power => self.power,
            SettingsCategory::Applications => self.applications,
            SettingsCategory::UsersSecurity => self.users,
            SettingsCategory::Accessibility => self.accessibility,
            SettingsCategory::System => self.system,
        }
    }
}

struct UiNodes {
    search: NodeId,
    search_overlay: NodeId,
    sidebar_toggle: NodeId,
    sidebar: NodeId,
    heading: NodeId,
    heading_portrait: NodeId,
    subtitle: NodeId,
    section_reset_btn: NodeId,
    revert_banner: NodeId,
    revert_label: NodeId,
    reset_all_banner: NodeId,
    pages: PageNodes,
    // Appearance controls
    blur_switch: NodeId,
    blur_slider: NodeId,
    blur_label: NodeId,
    opacity_slider: NodeId,
    opacity_label: NodeId,
    win_anim_sw: NodeId,
    dock_anim_sw: NodeId,
    panel_blur_sw: NodeId,
    panel_blur_sw_topbar: NodeId,
    win_anim_sw_windows: NodeId,
    font_sel: NodeId,
    text_size_slider: NodeId,
    text_size_label: NodeId,
    font_preview: NodeId,
    density_seg: NodeId,
    // Desktop / Dock / Windows
    ui_style_seg: NodeId,
    ws_count_slider: NodeId,
    ws_count_label: NodeId,
    dock_pos_seg: NodeId,
    dock_hide_sw: NodeId,
    dock_size_slider: NodeId,
    dock_size_label: NodeId,
    dock_mag_sw: NodeId,
    dock_ind_sw: NodeId,
    focus_ptr_sw: NodeId,
    tb_side_seg: NodeId,
    // Display
    scale_sel: NodeId,
    orient_seg: NodeId,
    display_info: NodeId,
    // Touch & Gestures
    touch_lp_slider: NodeId,
    touch_lp_label: NodeId,
    touch_dt_slider: NodeId,
    touch_dt_label: NodeId,
    touch_tap_slider: NodeId,
    touch_tap_label: NodeId,
    touch_drag_slider: NodeId,
    touch_drag_label: NodeId,
    touch_edge_slider: NodeId,
    touch_edge_label: NodeId,
    touch_momentum_sw: NodeId,
    touch_3f_sw: NodeId,
    touch_4f_sw: NodeId,
    // Notifications / Sound / Network / Power / Apps / Users / A11y / System
    dnd_sw: NodeId,
    sound_status: NodeId,
    sound_mute_sw: NodeId,
    sound_vol_slider: NodeId,
    network_status: NodeId,
    power_status: NodeId,
    timeout_sel: NodeId,
    apps_status: NodeId,
    users_status: NodeId,
    autologin_status: NodeId,
    auth_after_sleep_sw: NodeId,
    auth_after_lock_sw: NodeId,
    motion_sw: NodeId,
    contrast_sw: NodeId,
    a11y_status: NodeId,
    system_hw_info: NodeId,
    system_gfx_info: NodeId,
    system_details_label: NodeId,
    system_details_btn: NodeId,
    // Contextual footer (hidden unless staged changes or an actual error exist)
    footer_divider: NodeId,
    footer_row: NodeId,
    status: NodeId,
    cancel_staged_btn: NodeId,
    apply_btn: NodeId,
}

pub struct SettingsRuntimeApp {
    pub core: Rc<RefCell<SettingsCore>>,
    pub model: Rc<RefCell<SettingsUiModel>>,
    window_id: Option<WindowId>,
    nodes: Option<UiNodes>,
    sidebar_drawer_open: bool,
    last_narrow: Option<bool>,
    cached_sys_report: Option<crate::sysinfo::FullSystemReport>,
    show_sys_details: bool,
}

impl SettingsRuntimeApp {
    pub fn new(config_dir: PathBuf) -> Self {
        let mut core = SettingsCore::new(config_dir);
        let (custom_prev, custom_tile) = Self::load_custom_wallpaper_buffers(&mut core);
        let model = SettingsUiModel {
            theme_pref: core.settings.theme_pref,
            accent: core.settings.accent,
            wallpaper_id: core.settings.wallpaper_id,
            custom_wallpaper_preview: custom_prev,
            custom_wallpaper_tile: custom_tile,
            blur_enabled: core.settings.blur_enabled,
            glass_blur_pct: core.settings.glass_blur_pct,
            glass_opacity_pct: core.settings.glass_opacity_pct,
            dock_position: core.settings.dock_position,
            dock_auto_hide: core.settings.dock_auto_hide,
            titlebar_buttons_right: core.settings.titlebar_buttons_side == TitlebarSide::Right,
            selected_category: core.settings.last_category,
            ..SettingsUiModel::default()
        };
        Self {
            core: Rc::new(RefCell::new(core)),
            model: Rc::new(RefCell::new(model)),
            window_id: None,
            nodes: None,
            sidebar_drawer_open: false,
            last_narrow: None,
            cached_sys_report: None,
            show_sys_details: false,
        }
    }

    fn load_custom_wallpaper_buffers(
        core: &mut SettingsCore,
    ) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        let path_str = core.settings.custom_wallpaper_path.clone();
        if path_str.is_empty() {
            return (None, None);
        }
        let path = PathBuf::from(&path_str);
        match decode_image_file_rgba(&path, ImageLimits::default()) {
            Ok((w, h, rgba)) => (
                Some(scale_rgba_cover(w, h, &rgba, 384, 208)),
                Some(scale_rgba_cover(w, h, &rgba, 96, 96)),
            ),
            Err(err) => {
                core.status = format!("Custom wallpaper unavailable ({err}); showing built-in");
                (None, None)
            }
        }
    }

    fn read_uid_summary() -> String {
        let user = env::var("USER").unwrap_or_else(|_| "unknown".into());
        let home = env::var("HOME").unwrap_or_else(|_| "/".into());
        let uid = fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|raw| {
                raw.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "?".into());
        format!(
            "User: {user} (UID {uid})\nHome: {home}\nSession sockets: $XDG_RUNTIME_DIR/dl (0700 dir, 0600 sockets, SO_PEERCRED UID isolation)\nAccount changes: managed via host passwd / polkit (GUI never runs as root)."
        )
    }

    fn ensure_sys_report(
        &mut self,
        ctx: &AppContext,
        disp_summary: String,
        scale_summary: String,
    ) -> crate::sysinfo::FullSystemReport {
        if let Some(ref mut cached) = self.cached_sys_report {
            cached.display_summary = disp_summary;
            cached.scale_summary = scale_summary;
            return cached.clone();
        }
        let base = ctx.services.system_info.snapshot().unwrap_or_default();
        let report = crate::sysinfo::FullSystemReport::collect(&base, disp_summary, scale_summary);
        self.cached_sys_report = Some(report.clone());
        report
    }

    pub fn sync_ui(&mut self, ctx: &mut AppContext) {
        let Some(wid) = self.window_id else {
            return;
        };
        if self.nodes.is_none() {
            return;
        }
        let (
            s,
            status,
            active_mode,
            pending_disp,
            has_staged,
            staged_summary,
            reset_all_confirm,
            eff_scale,
            eff_ori,
            focus_key,
        ) = {
            let mut c = self.core.borrow_mut();
            let focus_key = c.pending_focus_key.take();
            (
                c.settings.clone(),
                c.status.clone(),
                c.active_hw_mode,
                c.pending_display.clone(),
                c.has_staged(),
                c.staged.summary(),
                c.reset_all_confirm,
                c.effective_scale(),
                c.effective_orientation(),
                focus_key,
            )
        };
        // Keep shared UI model synchronized for custom painted components.
        let show_overlay = {
            let mut m = self.model.borrow_mut();
            m.theme_pref = s.theme_pref;
            m.accent = s.accent;
            m.wallpaper_id = s.wallpaper_id;
            m.blur_enabled = s.blur_enabled;
            m.glass_blur_pct = s.glass_blur_pct;
            m.glass_opacity_pct = s.glass_opacity_pct;
            m.dock_position = s.dock_position;
            m.dock_auto_hide = s.dock_auto_hide;
            m.titlebar_buttons_right = s.titlebar_buttons_side == TitlebarSide::Right;
            m.selected_category = s.last_category;
            m.search_results = search_settings(&m.search_query, &s);
            if m.search_selected_idx >= m.search_results.len() {
                m.search_selected_idx = 0;
            }
            m.search_open && !m.search_query.trim().is_empty()
        };
        let cat = s.last_category;

        let sound_txt = match ctx.services.audio.status() {
            Ok(a) => format!(
                "Volume: {}%  ·  Muted: {}  ·  Output: {}",
                a.volume_pct,
                if a.muted { "Yes" } else { "No" },
                a.default_sink.as_deref().unwrap_or("default")
            ),
            Err(e) => format!("Audio service unavailable: {e}"),
        };
        let sound_vol_frac = ctx
            .services
            .audio
            .status()
            .map(|a| a.volume_pct as f32 / 100.0)
            .unwrap_or(0.0);
        let sound_muted = ctx
            .services
            .audio
            .status()
            .map(|a| a.muted)
            .unwrap_or(false);

        let net_txt = {
            let wifi = match ctx.services.network.status() {
                Ok(n) => format!(
                    "Wi-Fi: {}  ·  Connected: {} ({})  ·  Devices: {}",
                    if n.wifi_enabled { "On" } else { "Off" },
                    if n.connected { "Yes" } else { "No" },
                    n.active_connection.as_deref().unwrap_or("none"),
                    n.device_count
                ),
                Err(e) => format!("Wi-Fi / NetworkManager unavailable: {e}"),
            };
            let bt = match ctx.services.bluetooth.status() {
                Ok(b) => format!(
                    "Bluetooth: {}  ·  Paired: {}",
                    if b.powered { "On" } else { "Off" },
                    b.paired_devices.len()
                ),
                Err(e) => format!("Bluetooth / BlueZ unavailable: {e}"),
            };
            format!("{wifi}\n{bt}")
        };
        let power_txt = match ctx.services.power.status() {
            Ok(p) => format!(
                "Source: {} ({})  ·  Level: {}  ·  Charging: {}",
                p.supply_name,
                if p.on_battery { "Battery" } else { "AC" },
                p.percent
                    .map(|v| format!("{v}%"))
                    .unwrap_or_else(|| "n/a".into()),
                if p.charging { "Yes" } else { "No" }
            ),
            Err(e) => format!("Power / UPower unavailable: {e}"),
        };
        let apps_txt = match ctx.services.autostart.list() {
            Ok(list) if !list.is_empty() => {
                let mut rows = vec![format!("Startup entries ({}):", list.len())];
                for e in list.iter().take(8) {
                    rows.push(format!(
                        "• {} ({})",
                        e.name,
                        if e.enabled { "enabled" } else { "disabled" }
                    ));
                }
                rows.join("\n")
            }
            Ok(_) => "No XDG autostart entries found.\nDefault apps: DL Files (directories/archives), DL-Edit (text/code), DL Terminal (--cwd).".into(),
            Err(e) => format!("Autostart listing unavailable: {e}"),
        };
        let a11y_txt = format!(
            "AT-SPI2 DBus bridge: {}",
            if ctx.services.capabilities.at_spi_bus {
                "connected"
            } else {
                "not detected on this host"
            }
        );
        let disp_sc_120 = ctx
            .window(wid)
            .map(|w| w.tree.environment().effective_scale_120())
            .unwrap_or(120);
        let disp_size = ctx
            .window(wid)
            .map(|w| w.size)
            .unwrap_or(Size::new(1080, 680));
        let disp_class = dl_kit::sdk::DisplayClass::classify(disp_size, disp_sc_120);
        let eff_scale_str = format!(
            "{:.2}× ({})",
            disp_sc_120 as f32 / 120.0,
            DisplayScaleOverride::from_id(s.scale_override).label()
        );
        let disp_txt = format!(
            "Active mode: {} · {} ({}×{}) · Scale: {} · Preset: {}",
            active_mode.label(),
            disp_class.label(),
            disp_size.width,
            disp_size.height,
            eff_scale_str,
            DisplayPreset::from_id(s.resolution_preset).label()
        );
        let pam_avail = dl_platform_linux::probe_pam_availability(
            &dl_platform_linux::PamServiceConfig::default(),
        );
        let greetd_sock = std::env::var_os("GREETD_SOCK").is_some();
        let greetd_cfg = std::fs::read_to_string("/etc/greetd/config.toml")
            .ok()
            .and_then(|t| dl_platform_linux::parse_greetd_autologin(&t).ok());
        let autologin_txt = match greetd_cfg {
            Some(c) if c.enabled => format!(
                "Automatic login: Enabled for '{}' (next boot only; logout returns to greeter; zero password stored; requires Polkit admin auth to change)",
                c.username.as_deref().unwrap_or("unknown")
            ),
            Some(_) => "Automatic login: Disabled (greetd config found; requires Polkit admin auth to change; applies next boot)".into(),
            None => "Automatic login: Unavailable (no /etc/greetd/config.toml on host; never stores passwords)".into(),
        };
        let logind_present = std::path::Path::new("/run/systemd/system").exists()
            || std::path::Path::new("/run/elogind.pid").exists();
        let power_backend_summary = if logind_present {
            "logind/elogind active"
        } else {
            "logind/elogind unavailable on host"
        };
        let users_txt = format!(
            "{}\nPAM: {}  ·  greetd socket: {}  ·  Session backend: {}",
            Self::read_uid_summary(),
            pam_avail.summary(),
            if greetd_sock { "present" } else { "absent" },
            power_backend_summary
        );
        let power_txt = format!(
            "{}\nSession power backend: {}  ·  Lock after sleep: {}",
            power_txt,
            power_backend_summary,
            if s.require_auth_after_sleep {
                "Required"
            } else {
                "Off"
            }
        );
        let sys_report = if cat == SettingsCategory::System || self.cached_sys_report.is_none() {
            Some(self.ensure_sys_report(
                ctx,
                format!(
                    "{} ({}×{})",
                    active_mode.label(),
                    disp_size.width,
                    disp_size.height
                ),
                eff_scale_str,
            ))
        } else {
            None
        };
        let (hw_txt, gfx_txt, details_txt) = if let Some(ref rep) = sys_report {
            (
                rep.hardware_summary_lines(),
                rep.graphics_session_lines(),
                rep.advanced_details_lines(),
            )
        } else {
            (String::new(), String::new(), String::new())
        };
        let show_details = self.show_sys_details;
        let nodes = self.nodes.as_ref().unwrap();

        let timeout_idx = TIMEOUT_OPTIONS
            .iter()
            .position(|&m| m == s.screen_timeout_min)
            .unwrap_or(3);

        if let Some(win) = ctx.window_mut(wid) {
            let mut next_env = *win.tree.environment();
            next_env.theme_mode = s.theme_pref.resolved_mode();
            next_env.accent = s.accent;
            next_env.glass_blur_pct = s.glass_blur_pct;
            next_env.glass_opacity_pct = s.glass_opacity_pct;
            next_env.high_contrast = s.high_contrast;
            next_env.reduce_motion = s.reduced_motion;
            next_env.dock_position = s.dock_position;
            next_env.titlebar_buttons_right = s.titlebar_buttons_side == TitlebarSide::Right;
            next_env.text_base_px = s.text_size_px as f32;
            win.tree.set_environment(next_env);

            let narrow = next_env.responsive_policy(win.size).use_sidebar_drawer;
            self.last_narrow = Some(narrow);
            win.tree.set_visible(nodes.sidebar_toggle, narrow);
            win.tree.set_visible(nodes.heading, !narrow);
            win.tree.set_visible(nodes.heading_portrait, narrow);
            win.tree
                .set_visible(nodes.sidebar, !narrow || self.sidebar_drawer_open);
            win.tree.set_visible(nodes.search_overlay, show_overlay);
            let show_error = !status.is_empty()
                && (status.starts_with("Failed")
                    || status.starts_with("Could not")
                    || status.starts_with("Unsupported")
                    || status.contains("unavailable")
                    || status.contains("failed"));
            let show_footer = has_staged || show_error;
            win.tree.set_visible(nodes.footer_divider, show_footer);
            win.tree.set_visible(nodes.footer_row, show_footer);
            win.tree.set_visible(nodes.cancel_staged_btn, has_staged);
            win.tree.set_visible(nodes.apply_btn, has_staged);
            win.tree
                .set_visible(nodes.reset_all_banner, reset_all_confirm);
            let _ = win.tree.update::<ButtonComponent, _>(
                nodes.section_reset_btn,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.label = format!("Reset {}", cat.label()),
            );
            win.tree.set_visible(
                nodes.section_reset_btn,
                !matches!(
                    cat,
                    SettingsCategory::Input
                        | SettingsCategory::Sound
                        | SettingsCategory::Network
                        | SettingsCategory::Applications
                        | SettingsCategory::UsersSecurity
                        | SettingsCategory::System
                ),
            );

            for c in SettingsCategory::ALL {
                win.tree.set_visible(nodes.pages.id_for(c), c == cat);
            }
            if let Some(fk) = focus_key {
                if let Some(tid) = win.tree.find_by_key(fk) {
                    win.tree.set_focus(tid);
                }
            }
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.heading,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = cat.label().into(),
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.heading_portrait,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = cat.label().into(),
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.subtitle,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = cat.subtitle().into(),
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.font_preview,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| {
                    l.text = format!("Aa Bb · {} {}px", s.font_family.label(), s.text_size_px);
                },
            );
            win.tree
                .set_visible(nodes.revert_banner, pending_disp.is_some());
            if let Some(p) = pending_disp {
                let _ = win.tree.update::<LabelComponent, _>(
                    nodes.revert_label,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| {
                        l.text = format!(
                            "Keep display mode {}? Reverting in {:.0}s...",
                            p.requested_mode.label(),
                            p.remaining_secs.ceil()
                        );
                    },
                );
            }

            let _ = win.tree.update::<SwitchComponent, _>(
                nodes.blur_switch,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.checked = s.blur_enabled,
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.blur_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = s.glass_blur_pct as f32 / 100.0,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.blur_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Blur: {}%", s.glass_blur_pct),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.opacity_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| {
                    c.value = (s.glass_opacity_pct as f32 - OPACITY_MIN as f32)
                        / (OPACITY_MAX - OPACITY_MIN).max(1) as f32;
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.opacity_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Opacity: {}%", s.glass_opacity_pct),
            );
            for (nid, val) in [
                (nodes.win_anim_sw, s.window_animations),
                (nodes.win_anim_sw_windows, s.window_animations),
                (nodes.dock_anim_sw, s.dock_animations),
                (nodes.panel_blur_sw, s.blur_behind_panels),
                (nodes.panel_blur_sw_topbar, s.blur_behind_panels),
                (nodes.dock_hide_sw, s.dock_auto_hide),
                (nodes.dock_mag_sw, s.dock_magnification),
                (nodes.dock_ind_sw, s.dock_running_indicators),
                (nodes.focus_ptr_sw, s.focus_follows_pointer),
                (nodes.dnd_sw, s.dnd_enabled),
                (nodes.sound_mute_sw, sound_muted),
                (nodes.motion_sw, s.reduced_motion),
                (nodes.contrast_sw, s.high_contrast),
            ] {
                let _ = win.tree.update::<SwitchComponent, _>(
                    nid,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| c.checked = val,
                );
            }
            let _ = win.tree.update::<SelectComponent, _>(
                nodes.font_sel,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.selected = s.font_family.idx(),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.text_size_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| {
                    c.value = (s.text_size_px as f32 - TEXT_SIZE_MIN as f32)
                        / (TEXT_SIZE_MAX - TEXT_SIZE_MIN) as f32;
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.text_size_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Text Size: {}px", s.text_size_px),
            );
            let _ = win.tree.update::<SegmentedControlComponent, _>(
                nodes.density_seg,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.active = s.ui_density.idx(),
            );
            let _ = win.tree.update::<SegmentedControlComponent, _>(
                nodes.ui_style_seg,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.active = usize::from(s.ui_style == UiStyle::Mobile),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.ws_count_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = (s.workspace_count.saturating_sub(1) as f32 / 7.0).clamp(0.0, 1.0),
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.ws_count_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Workspaces: {}", s.workspace_count),
            );
            let _ = win.tree.update::<SegmentedControlComponent, _>(
                nodes.dock_pos_seg,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.active = s.dock_position.to_u8() as usize,
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.dock_size_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| {
                    c.value = (s.dock_size_px as f32 - DOCK_SIZE_MIN as f32)
                        / (DOCK_SIZE_MAX - DOCK_SIZE_MIN) as f32;
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.dock_size_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Icon Size: {}px", s.dock_size_px),
            );
            let _ = win.tree.update::<SegmentedControlComponent, _>(
                nodes.tb_side_seg,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.active = usize::from(s.titlebar_buttons_side == TitlebarSide::Right),
            );
            let _ = win.tree.update::<SelectComponent, _>(
                nodes.scale_sel,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.selected = eff_scale as usize,
            );
            let _ = win.tree.update::<SegmentedControlComponent, _>(
                nodes.orient_seg,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.active = eff_ori.idx(),
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.display_info,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = disp_txt,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.sound_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = sound_txt,
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.sound_vol_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = sound_vol_frac,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.network_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = net_txt,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.power_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = power_txt,
            );
            let _ = win.tree.update::<SelectComponent, _>(
                nodes.timeout_sel,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.selected = timeout_idx,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.apps_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = apps_txt,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.users_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = users_txt,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.autologin_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = autologin_txt,
            );
            let _ = win.tree.update::<SwitchComponent, _>(
                nodes.auth_after_sleep_sw,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.checked = s.require_auth_after_sleep,
            );
            let _ = win.tree.update::<SwitchComponent, _>(
                nodes.auth_after_lock_sw,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.checked = s.require_auth_after_lock,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.a11y_status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = a11y_txt,
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.touch_lp_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = (s.touch_long_press_ms.saturating_sub(250)) as f32 / 1250.0,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.touch_lp_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Long-Press Delay: {} ms", s.touch_long_press_ms),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.touch_dt_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = (s.touch_double_tap_ms.saturating_sub(150)) as f32 / 550.0,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.touch_dt_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Double-Tap Interval: {} ms", s.touch_double_tap_ms),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.touch_tap_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = (s.touch_tap_tolerance_px.saturating_sub(4)) as f32 / 20.0,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.touch_tap_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Tap Tolerance: {} logical px", s.touch_tap_tolerance_px),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.touch_drag_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = (s.touch_drag_threshold_px.saturating_sub(4)) as f32 / 32.0,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.touch_drag_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = format!("Drag Threshold: {} logical px", s.touch_drag_threshold_px),
            );
            let _ = win.tree.update::<SliderComponent, _>(
                nodes.touch_edge_slider,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |c| c.value = (s.touch_edge_zone_px.saturating_sub(8)) as f32 / 56.0,
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.touch_edge_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| {
                    l.text = format!(
                        "System Edge Gesture Region: {} logical px",
                        s.touch_edge_zone_px
                    )
                },
            );
            for (nid, val) in [
                (nodes.touch_momentum_sw, s.touch_scroll_momentum),
                (nodes.touch_3f_sw, s.touch_three_finger_swipe),
                (nodes.touch_4f_sw, s.touch_four_finger_overview),
            ] {
                let _ = win.tree.update::<SwitchComponent, _>(
                    nid,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| c.checked = val,
                );
            }
            if !hw_txt.is_empty() {
                let _ = win.tree.update::<LabelComponent, _>(
                    nodes.system_hw_info,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| l.text = hw_txt,
                );
                let _ = win.tree.update::<LabelComponent, _>(
                    nodes.system_gfx_info,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| l.text = gfx_txt,
                );
                let _ = win.tree.update::<LabelComponent, _>(
                    nodes.system_details_label,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| l.text = details_txt,
                );
            }
            win.tree
                .set_visible(nodes.system_details_label, show_details);
            let _ = win.tree.update::<ButtonComponent, _>(
                nodes.system_details_btn,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| {
                    b.label = if show_details {
                        "Hide Technical Details".into()
                    } else {
                        "Technical Details".into()
                    };
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| {
                    l.text = if has_staged { staged_summary } else { status };
                },
            );
            win.tree.mark_dirty(nodes.sidebar, DirtyFlags::PAINT);
            win.mark_dirty();
        }
    }
}

impl Application for SettingsRuntimeApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        for (id, title, cat, sc) in [
            (CMD_APPLY, "Apply Changes", "Settings", None),
            (CMD_CANCEL_STAGED, "Cancel Pending", "Settings", None),
            (CMD_RESET_SECTION, "Reset Category", "Settings", None),
            (CMD_RESET_ALL_REQUEST, "Reset All Settings", "System", None),
            (CMD_TOGGLE_SIDEBAR, "Toggle Categories", "Settings", None),
            (CMD_TOGGLE_BLUR, "Toggle Glass Blur", "Appearance", None),
            (
                CMD_REFRESH_CAPS,
                "Refresh Capabilities",
                "System",
                Some(Shortcut::ctrl(keycode::KEY_R, "R")),
            ),
            (CMD_TOGGLE_WIFI, "Toggle Wi-Fi", "Network", None),
            (CMD_TOGGLE_BT, "Toggle Bluetooth", "Network", None),
            (CMD_TOGGLE_MUTE, "Toggle Mute", "Sound", None),
            (CMD_TEST_NOTIFY, "Test Notification", "Notifications", None),
            (
                CMD_FOCUS_SEARCH,
                "Search Settings",
                "Settings",
                Some(Shortcut::ctrl(keycode::KEY_F, "F")),
            ),
            (CMD_CLEAR_SEARCH, "Clear Search", "Settings", None),
        ] {
            let mut d = CommandDescriptor::new(id, title).category(cat);
            if let Some(s) = sc {
                d = d.shortcut(s);
            }
            ctx.commands.register_descriptor(d);
        }

        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("Settings")
                    .push(MenuNode::action(CMD_APPLY))
                    .push(MenuNode::action(CMD_CANCEL_STAGED))
                    .push(MenuNode::action(CMD_TOGGLE_BLUR))
                    .push(MenuNode::action(CMD_REFRESH_CAPS))
                    .separator()
                    .push(MenuNode::action(CMD_RESET_SECTION))
                    .push(MenuNode::action(CMD_RESET_ALL_REQUEST)),
            )
            .add_menu(
                MenuModel::new("System")
                    .push(MenuNode::action(CMD_TOGGLE_WIFI))
                    .push(MenuNode::action(CMD_TOGGLE_BT))
                    .push(MenuNode::action(CMD_TOGGLE_MUTE))
                    .push(MenuNode::action(CMD_TEST_NOTIFY)),
            );

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.settings".into(),
            title: "Settings".into(),
            initial_size: Size::new(1080, 680),
            min_size: Size::new(360, 320),
            restore_key: Some("settings-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);

        // Wire callbacks for custom HLG visual components.
        {
            let mut m = self.model.borrow_mut();
            let c_cat = Rc::clone(&self.core);
            m.on_select_category = Some(Box::new(move |cat| {
                let mut core = c_cat.borrow_mut();
                core.settings.last_category = cat;
                core.save_if_changed("Category saved");
            }));
            let c_th = Rc::clone(&self.core);
            m.on_select_theme = Some(Box::new(move |pref| {
                let mut core = c_th.borrow_mut();
                core.settings.theme_pref = pref;
                core.save("Theme updated live");
            }));
            let c_ac = Rc::clone(&self.core);
            m.on_select_accent = Some(Box::new(move |ac: AccentColor| {
                let mut core = c_ac.borrow_mut();
                core.settings.accent = ac;
                core.save("Accent updated live");
            }));
            let c_wp = Rc::clone(&self.core);
            m.on_select_wallpaper = Some(Box::new(move |id| {
                let mut core = c_wp.borrow_mut();
                core.settings.wallpaper_id = id.min(3);
                core.settings.custom_wallpaper_path.clear();
                core.save_if_changed("Wallpaper updated live");
            }));
            let c_sr = Rc::clone(&self.core);
            let m_sr = Rc::clone(&self.model);
            m.on_select_search_result = Some(Box::new(move |res: SearchResult| {
                let mut core = c_sr.borrow_mut();
                core.settings.last_category = res.category;
                core.pending_focus_key = Some(res.target_key);
                core.save_if_changed(&format!("Opened {}", res.label));
                let mut mm = m_sr.borrow_mut();
                mm.search_open = false;
                mm.search_query.clear();
            }));
        }

        let mut search = TextFieldComponent::search("Search settings...");
        let m_srch = Rc::clone(&self.model);
        let c_srch = Rc::clone(&self.core);
        search.on_change = Some(Box::new(move |q| {
            let mut m = m_srch.borrow_mut();
            m.search_query = q.to_owned();
            m.search_open = !q.trim().is_empty();
            m.search_selected_idx = 0;
            c_srch.borrow_mut().pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let m_sub = Rc::clone(&self.model);
        let c_sub = Rc::clone(&self.core);
        search.on_submit = Some(Box::new(move |_| {
            let picked = {
                let m = m_sub.borrow();
                m.search_results.get(m.search_selected_idx).cloned()
            };
            if let Some(res) = picked {
                let mut core = c_sub.borrow_mut();
                core.settings.last_category = res.category;
                core.pending_focus_key = Some(res.target_key);
                core.save_if_changed(&format!("Opened {}", res.label));
                let mut m = m_sub.borrow_mut();
                m.search_open = false;
                m.search_query.clear();
                core.pending_cmd = Some(CMD_SYNC_UI.into());
            }
        }));

        let c_blur = Rc::clone(&self.core);
        let blur_sw = SwitchComponent::new("Enable Blur", self.core.borrow().settings.blur_enabled)
            .on_change(move |_| {
                let mut c = c_blur.borrow_mut();
                c.settings.blur_enabled = !c.settings.blur_enabled;
                c.save("Blur toggled live");
                c.pending_cmd = Some(CMD_SYNC_UI.into());
            });
        let c_bl_sl = Rc::clone(&self.core);
        let mut blur_sl = SliderComponent::new(
            "Background Blur",
            self.core.borrow().settings.glass_blur_pct as f32 / 100.0,
        );
        blur_sl.on_change = Some(Box::new(move |f| {
            let mut c = c_bl_sl.borrow_mut();
            c.settings.glass_blur_pct = (f.clamp(0.0, 1.0) * 100.0).round() as u8;
            c.save("Blur updated live");
            c.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_op_sl = Rc::clone(&self.core);
        let mut op_sl = SliderComponent::new(
            "Material Opacity",
            self.core.borrow().settings.glass_opacity_pct as f32 / 100.0,
        );
        op_sl.on_change = Some(Box::new(move |f| {
            let mut c = c_op_sl.borrow_mut();
            c.settings.glass_opacity_pct = (OPACITY_MIN as f32
                + f.clamp(0.0, 1.0) * (OPACITY_MAX - OPACITY_MIN) as f32)
                .round() as u8;
            c.save("Opacity updated live");
            c.pending_cmd = Some(CMD_SYNC_UI.into());
        }));

        let make_win_anim = || {
            let c = Rc::clone(&self.core);
            SwitchComponent::new(
                "Window Animations",
                self.core.borrow().settings.window_animations,
            )
            .on_change(move |_| {
                let mut core = c.borrow_mut();
                core.settings.window_animations = !core.settings.window_animations;
                core.save("Window animations updated");
                core.pending_cmd = Some(CMD_SYNC_UI.into());
            })
        };
        let make_panel_blur = || {
            let c = Rc::clone(&self.core);
            SwitchComponent::new(
                "Blur Behind Panels",
                self.core.borrow().settings.blur_behind_panels,
            )
            .on_change(move |_| {
                let mut core = c.borrow_mut();
                core.settings.blur_behind_panels = !core.settings.blur_behind_panels;
                core.save("Panel blur updated");
                core.pending_cmd = Some(CMD_SYNC_UI.into());
            })
        };
        let c_da = Rc::clone(&self.core);
        let dock_anim_sw = SwitchComponent::new(
            "Dock Animations",
            self.core.borrow().settings.dock_animations,
        )
        .on_change(move |_| {
            let mut core = c_da.borrow_mut();
            core.settings.dock_animations = !core.settings.dock_animations;
            core.save("Dock animations updated");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        let c_font = Rc::clone(&self.core);
        let mut font_sel = SelectComponent::new(
            "Font Family",
            FontFamilyPref::ALL
                .iter()
                .map(|f| f.label().into())
                .collect(),
            self.core.borrow().settings.font_family.idx(),
        );
        font_sel.on_change = Some(Box::new(move |idx| {
            let mut core = c_font.borrow_mut();
            core.settings.font_family = FontFamilyPref::from_idx(idx);
            core.save("Font family saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_ts = Rc::clone(&self.core);
        let mut text_sl = SliderComponent::new(
            "Text Size",
            (self.core.borrow().settings.text_size_px as f32 - TEXT_SIZE_MIN as f32)
                / (TEXT_SIZE_MAX - TEXT_SIZE_MIN) as f32,
        );
        text_sl.on_change = Some(Box::new(move |f| {
            let px = (TEXT_SIZE_MIN as f32
                + f.clamp(0.0, 1.0) * (TEXT_SIZE_MAX - TEXT_SIZE_MIN) as f32)
                .round() as u8;
            let mut core = c_ts.borrow_mut();
            core.settings.text_size_px = px;
            core.save("Text size saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_den = Rc::clone(&self.core);
        let density_seg = SegmentedControlComponent::new(
            vec!["Compact".into(), "Default".into(), "Spacious".into()],
            self.core.borrow().settings.ui_density.idx(),
        )
        .on_change(move |idx| {
            let mut core = c_den.borrow_mut();
            core.settings.ui_density = UiDensityPref::from_idx(idx);
            core.save("Density saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        let c_st = Rc::clone(&self.core);
        let ui_style_seg = SegmentedControlComponent::new(
            vec!["Desktop".into(), "Mobile".into()],
            usize::from(self.core.borrow().settings.ui_style == UiStyle::Mobile),
        )
        .on_change(move |idx| {
            let mut core = c_st.borrow_mut();
            core.settings.ui_style = if idx == 0 {
                UiStyle::Desktop
            } else {
                UiStyle::Mobile
            };
            core.save("UI style synced live");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_ws = Rc::clone(&self.core);
        let mut ws_sl = SliderComponent::new(
            "Workspace Count",
            (self
                .core
                .borrow()
                .settings
                .workspace_count
                .saturating_sub(1) as f32
                / 7.0)
                .clamp(0.0, 1.0),
        );
        ws_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_ws.borrow_mut();
            core.settings.workspace_count = (1.0 + f.clamp(0.0, 1.0) * 7.0).round() as u8;
            core.save("Workspace count saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));

        let c_dp = Rc::clone(&self.core);
        let dock_pos_seg = SegmentedControlComponent::new(
            vec!["Bottom".into(), "Left".into(), "Right".into()],
            self.core.borrow().settings.dock_position.to_u8() as usize,
        )
        .on_change(move |idx| {
            let mut core = c_dp.borrow_mut();
            core.settings.dock_position = DockPosition::from_u8(idx as u8);
            let msg = format!("Dock position: {}", core.settings.dock_position.as_str());
            core.save(&msg);
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_dh = Rc::clone(&self.core);
        let dock_hide_sw =
            SwitchComponent::new("Auto-Hide Dock", self.core.borrow().settings.dock_auto_hide)
                .on_change(move |_| {
                    let mut core = c_dh.borrow_mut();
                    core.settings.dock_auto_hide = !core.settings.dock_auto_hide;
                    core.save("Dock auto-hide updated");
                    core.pending_cmd = Some(CMD_SYNC_UI.into());
                });
        let c_dsz = Rc::clone(&self.core);
        let mut dock_size_sl = SliderComponent::new(
            "Dock Icon Size",
            (self.core.borrow().settings.dock_size_px as f32 - DOCK_SIZE_MIN as f32)
                / (DOCK_SIZE_MAX - DOCK_SIZE_MIN) as f32,
        );
        dock_size_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_dsz.borrow_mut();
            core.settings.dock_size_px = (DOCK_SIZE_MIN as f32
                + f.clamp(0.0, 1.0) * (DOCK_SIZE_MAX - DOCK_SIZE_MIN) as f32)
                .round() as u8;
            core.save("Dock size saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_dm = Rc::clone(&self.core);
        let dock_mag_sw = SwitchComponent::new(
            "Magnification",
            self.core.borrow().settings.dock_magnification,
        )
        .on_change(move |_| {
            let mut core = c_dm.borrow_mut();
            core.settings.dock_magnification = !core.settings.dock_magnification;
            core.save("Dock magnification saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_di = Rc::clone(&self.core);
        let dock_ind_sw = SwitchComponent::new(
            "Running Indicators",
            self.core.borrow().settings.dock_running_indicators,
        )
        .on_change(move |_| {
            let mut core = c_di.borrow_mut();
            core.settings.dock_running_indicators = !core.settings.dock_running_indicators;
            core.save("Running indicators saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        let c_fp = Rc::clone(&self.core);
        let focus_ptr_sw = SwitchComponent::new(
            "Focus Follows Pointer",
            self.core.borrow().settings.focus_follows_pointer,
        )
        .on_change(move |_| {
            let mut core = c_fp.borrow_mut();
            core.settings.focus_follows_pointer = !core.settings.focus_follows_pointer;
            core.save("Focus policy saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_tb = Rc::clone(&self.core);
        let tb_side_seg = SegmentedControlComponent::new(
            vec!["Left".into(), "Right".into()],
            usize::from(self.core.borrow().settings.titlebar_buttons_side == TitlebarSide::Right),
        )
        .on_change(move |idx| {
            let mut core = c_tb.borrow_mut();
            core.settings.titlebar_buttons_side = if idx == 1 {
                TitlebarSide::Right
            } else {
                TitlebarSide::Left
            };
            core.save("Titlebar side saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        let hw_modes = self.core.borrow().hw_modes.clone();
        let mode_labels: Vec<String> = if hw_modes.is_empty() {
            vec!["Host Native (no bridge list)".into()]
        } else {
            hw_modes.iter().map(|m| m.label()).collect()
        };
        let c_mode = Rc::clone(&self.core);
        let mut mode_sel = SelectComponent::new("Hardware Mode", mode_labels, 0);
        mode_sel.on_change = Some(Box::new(move |idx| {
            if let Some(&m) = hw_modes.get(idx) {
                let mut core = c_mode.borrow_mut();
                core.stage_mode(m);
                core.pending_cmd = Some(CMD_SYNC_UI.into());
            }
        }));
        let scale_labels: Vec<String> = (0..=DisplayScaleOverride::MAX_ID)
            .map(|id| DisplayScaleOverride::from_id(id).label().into())
            .collect();
        let c_sc = Rc::clone(&self.core);
        let mut scale_sel = SelectComponent::new(
            "Retina Scale Override",
            scale_labels,
            self.core.borrow().settings.scale_override as usize,
        );
        scale_sel.on_change = Some(Box::new(move |idx| {
            let mut core = c_sc.borrow_mut();
            core.stage_scale(idx as u8);
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_ori = Rc::clone(&self.core);
        let orient_seg = SegmentedControlComponent::new(
            vec!["Auto".into(), "Landscape".into(), "Portrait".into()],
            self.core.borrow().settings.orientation_pref.idx(),
        )
        .on_change(move |idx| {
            let mut core = c_ori.borrow_mut();
            core.stage_orientation(OrientationPref::from_idx(idx));
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        let c_dnd = Rc::clone(&self.core);
        let dnd_sw =
            SwitchComponent::new("Do Not Disturb", self.core.borrow().settings.dnd_enabled)
                .on_change(move |_| {
                    let mut core = c_dnd.borrow_mut();
                    core.settings.dnd_enabled = !core.settings.dnd_enabled;
                    core.save("Do Not Disturb saved");
                    core.pending_cmd = Some(CMD_SYNC_UI.into());
                });
        let c_vol = Rc::clone(&self.core);
        let mut sound_vol_sl = SliderComponent::new("Output Volume", 0.5);
        sound_vol_sl.on_change = Some(Box::new(move |f| {
            let pct = (f.clamp(0.0, 1.0) * 100.0).round() as u8;
            c_vol.borrow_mut().pending_cmd = Some(format!("settings.set_volume:{pct}"));
        }));
        let c_mute = Rc::clone(&self.core);
        let sound_mute_sw = SwitchComponent::new("Mute Output", false).on_change(move |_| {
            c_mute.borrow_mut().pending_cmd = Some(CMD_TOGGLE_MUTE.into());
        });
        let c_to = Rc::clone(&self.core);
        let mut timeout_sel = SelectComponent::new(
            "Screen Timeout",
            TIMEOUT_OPTIONS
                .iter()
                .map(|&m| {
                    if m == 0 {
                        "Never".into()
                    } else {
                        format!("{m} min")
                    }
                })
                .collect(),
            3,
        );
        timeout_sel.on_change = Some(Box::new(move |idx| {
            let mut core = c_to.borrow_mut();
            core.settings.screen_timeout_min = TIMEOUT_OPTIONS.get(idx).copied().unwrap_or(10);
            core.save("Screen timeout saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_mot = Rc::clone(&self.core);
        let motion_sw =
            SwitchComponent::new("Reduce Motion", self.core.borrow().settings.reduced_motion)
                .on_change(move |_| {
                    let mut core = c_mot.borrow_mut();
                    core.settings.reduced_motion = !core.settings.reduced_motion;
                    core.save("Motion preference synced live");
                    core.pending_cmd = Some(CMD_SYNC_UI.into());
                });
        let c_hc = Rc::clone(&self.core);
        let hc_sw =
            SwitchComponent::new("High Contrast", self.core.borrow().settings.high_contrast)
                .on_change(move |_| {
                    let mut core = c_hc.borrow_mut();
                    core.settings.high_contrast = !core.settings.high_contrast;
                    core.save("Contrast preference synced live");
                    core.pending_cmd = Some(CMD_SYNC_UI.into());
                });
        let c_sleep = Rc::clone(&self.core);
        let auth_after_sleep_sw = SwitchComponent::new(
            "Require Password After Sleep",
            self.core.borrow().settings.require_auth_after_sleep,
        )
        .on_change(move |_| {
            let mut core = c_sleep.borrow_mut();
            core.settings.require_auth_after_sleep = !core.settings.require_auth_after_sleep;
            core.save("Sleep lock policy saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_lock = Rc::clone(&self.core);
        let auth_after_lock_sw = SwitchComponent::new(
            "Require Password After Locking",
            self.core.borrow().settings.require_auth_after_lock,
        )
        .on_change(move |_| {
            let mut core = c_lock.borrow_mut();
            core.settings.require_auth_after_lock = !core.settings.require_auth_after_lock;
            core.save("Screen lock authentication policy saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        // Build the 16 dedicated category pages matching our HLG visual architecture.
        // Using `GridContainerComponent` ensures responsive column wrapping and
        // prevents horizontal stack overflow from ever collapsing a card to 0px.
        let page_appearance = UiNode::new(StackComponent::column(8))
            .key("page_appearance")
            .child(
                UiNode::new(GridContainerComponent {
                    cols: 0,
                    min_cell_w: 340,
                    item_h: 0,
                    gap: 10,
                    padding: InsetsPx::ZERO,
                })
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading(
                                {
                                    let reg = dl_kit::sdk::theme::ThemeRegistry::builtin();
                                    let meta = reg
                                        .get_or_default(&dl_kit::sdk::theme::ThemeId::HLG)
                                        .metadata();
                                    format!("Theme Mode · {} ({})", meta.name, meta.short_name)
                                },
                                12.5,
                            )))
                            .child(
                                UiNode::new(ThemeModePillsComponent {
                                    model: Rc::clone(&self.model),
                                })
                                .key("theme_pills"),
                            )
                            .child(UiNode::new(LabelComponent::heading("Accent Color", 12.5)))
                            .child(
                                UiNode::new(AccentSwatchesComponent {
                                    model: Rc::clone(&self.model),
                                })
                                .key("accent_swatches"),
                            )
                            .child(UiNode::new(LabelComponent::heading("Wallpaper", 12.5)))
                            .child(
                                UiNode::new(WallpaperPickerComponent::new(Rc::clone(&self.model)))
                                    .key("wallpaper_picker"),
                            ),
                    ),
                )
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading(
                                "Desktop Preview",
                                12.5,
                            )))
                            .child(
                                UiNode::new(DesktopPreviewComponent::new(Rc::clone(&self.model)))
                                    .key("desktop_preview"),
                            ),
                    ),
                ),
            )
            .child(
                UiNode::new(GridContainerComponent {
                    cols: 0,
                    min_cell_w: 256,
                    item_h: 0,
                    gap: 10,
                    padding: InsetsPx::ZERO,
                })
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading(
                                "Transparency & Blur",
                                12.5,
                            )))
                            .child(
                                UiNode::new(
                                    StackComponent::row(10)
                                        .specs(vec![LengthSpec::Fixed(86), LengthSpec::Grow(1.0)]),
                                )
                                .child(
                                    UiNode::new(GlassPreviewTileComponent {
                                        model: Rc::clone(&self.model),
                                    })
                                    .key("glass_preview_tile"),
                                )
                                .child(
                                    UiNode::new(StackComponent::column(2))
                                        .child(
                                            UiNode::new(LabelComponent::muted("Blur: 30%"))
                                                .key("blur_label"),
                                        )
                                        .child(UiNode::new(blur_sl).key("blur_slider"))
                                        .child(
                                            UiNode::new(LabelComponent::muted("Opacity: 20%"))
                                                .key("opacity_label"),
                                        )
                                        .child(UiNode::new(op_sl).key("opacity_slider")),
                                ),
                            )
                            .child(UiNode::new(blur_sw).key("blur_switch")),
                    ),
                )
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading("Visual Effects", 12.5)))
                            .child(UiNode::new(LabelComponent::muted(
                                "Smooth, restrained transitions",
                            )))
                            .child(UiNode::new(make_win_anim()).key("win_anim_sw"))
                            .child(UiNode::new(dock_anim_sw).key("dock_anim_sw"))
                            .child(UiNode::new(make_panel_blur()).key("panel_blur_sw")),
                    ),
                )
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading("Font & Text", 12.5)))
                            .child(UiNode::new(font_sel).key("font_sel"))
                            .child(
                                UiNode::new(LabelComponent::muted("Text Size: 14px"))
                                    .key("text_size_label"),
                            )
                            .child(UiNode::new(text_sl).key("text_size_slider"))
                            .child(
                                UiNode::new(LabelComponent::new("Aa Bb · Inter 14px"))
                                    .key("font_preview"),
                            )
                            .child(UiNode::new(density_seg).key("density_seg")),
                    ),
                ),
            );

        let page_desktop = UiNode::new(GlassCard::new())
            .key("page_desktop")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading("UI Style", 13.0)))
                    .child(UiNode::new(ui_style_seg).key("ui_style_seg"))
                    .child(
                        UiNode::new(LabelComponent::muted("Workspaces: 4")).key("ws_count_label"),
                    )
                    .child(UiNode::new(ws_sl).key("ws_count_slider"))
                    .child(UiNode::new(LabelComponent::muted(
                        "Overview displays live windows across workspaces without changing desktop identity on rotation.",
                    ))),
            );

        let page_dock = UiNode::new(GridContainerComponent {
            cols: 0,
            min_cell_w: 320,
            item_h: 0,
            gap: 10,
            padding: InsetsPx::ZERO,
        })
        .key("page_dock")
        .visible(false)
        .child(
            UiNode::new(GlassCard::new()).child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading(
                        "Dock Position (single dock, upright icons)",
                        13.0,
                    )))
                    .child(UiNode::new(dock_pos_seg).key("dock_position_seg"))
                    .child(UiNode::new(dock_hide_sw).key("dock_hide_sw"))
                    .child(
                        UiNode::new(LabelComponent::muted("Icon Size: 52px"))
                            .key("dock_size_label"),
                    )
                    .child(UiNode::new(dock_size_sl).key("dock_size_slider"))
                    .child(UiNode::new(dock_mag_sw).key("dock_mag_sw"))
                    .child(UiNode::new(dock_ind_sw).key("dock_ind_sw")),
            ),
        )
        .child(
            UiNode::new(GlassCard::new()).child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading(
                        "Live Dock Preview",
                        13.0,
                    )))
                    .child(UiNode::new(DesktopPreviewComponent::new(Rc::clone(
                        &self.model,
                    )))),
            ),
        );

        let page_topbar = UiNode::new(GlassCard::new())
            .key("page_topbar")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading("Top Bar Panel", 13.0)))
                    .child(UiNode::new(make_panel_blur()).key("panel_blur_sw_topbar"))
                    .child(UiNode::new(LabelComponent::muted(
                        "Status icons (Wi-Fi, Bluetooth, battery, clock, notifications) reflect live shell state.",
                    ))),
            );

        let page_windows = UiNode::new(GlassCard::new())
            .key("page_windows")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading(
                        "Window Behavior",
                        13.0,
                    )))
                    .child(UiNode::new(make_win_anim()).key("win_anim_sw_windows"))
                    .child(UiNode::new(focus_ptr_sw).key("focus_ptr_sw"))
                    .child(UiNode::new(LabelComponent::heading(
                        "Titlebar Controls Side",
                        12.5,
                    )))
                    .child(UiNode::new(tb_side_seg).key("tb_side_seg")),
            );

        let page_display = UiNode::new(GridContainerComponent {
            cols: 0,
            min_cell_w: 320,
            item_h: 0,
            gap: 10,
            padding: InsetsPx::ZERO,
        })
        .key("page_display")
        .visible(false)
        .child(
            UiNode::new(GlassCard::new()).child(
                UiNode::new(StackComponent::column(8))
                    .child(
                        UiNode::new(LabelComponent::muted("Display info...")).key("display_info"),
                    )
                    .child(UiNode::new(mode_sel).key("mode_select"))
                    .child(UiNode::new(scale_sel).key("scale_select"))
                    .child(UiNode::new(LabelComponent::heading("Orientation", 12.5)))
                    .child(UiNode::new(orient_seg).key("orient_seg"))
                    .child(UiNode::new(LabelComponent::muted(
                        "Scale & orientation apply on Apply Changes.",
                    ))),
            ),
        )
        .child(
            UiNode::new(GlassCard::new()).child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading("Output Preview", 13.0)))
                    .child(UiNode::new(DesktopPreviewComponent::new(Rc::clone(
                        &self.model,
                    )))),
            ),
        );

        let page_input = UiNode::new(GlassCard::new())
            .key("page_input")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(LabelComponent::heading("Input Subsystem", 13.0)))
                    .child(
                        UiNode::new(LabelComponent::muted(
                            "Keyboard, mouse, trackpad, and touch events route directly through libinput, XKB, and wl_seat in dl-compositor. Per-device pointer speed and key-repeat daemon controls are not yet exposed by the host backend.",
                        ))
                        .key("input_info"),
                    ),
            );

        let init_lp = (self
            .core
            .borrow()
            .settings
            .touch_long_press_ms
            .saturating_sub(250)) as f32
            / 1250.0;
        let c_lp = Rc::clone(&self.core);
        let mut touch_lp_sl = SliderComponent::new("Long-Press Delay", init_lp);
        touch_lp_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_lp.borrow_mut();
            core.settings.touch_long_press_ms = (250.0 + f.clamp(0.0, 1.0) * 1250.0).round() as u32;
            core.save("Long-press delay saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let init_dt = (self
            .core
            .borrow()
            .settings
            .touch_double_tap_ms
            .saturating_sub(150)) as f32
            / 550.0;
        let c_dt = Rc::clone(&self.core);
        let mut touch_dt_sl = SliderComponent::new("Double-Tap Interval", init_dt);
        touch_dt_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_dt.borrow_mut();
            core.settings.touch_double_tap_ms = (150.0 + f.clamp(0.0, 1.0) * 550.0).round() as u32;
            core.save("Double-tap interval saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let init_tap = (self
            .core
            .borrow()
            .settings
            .touch_tap_tolerance_px
            .saturating_sub(4)) as f32
            / 20.0;
        let c_tap = Rc::clone(&self.core);
        let mut touch_tap_sl = SliderComponent::new("Tap Tolerance", init_tap);
        touch_tap_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_tap.borrow_mut();
            core.settings.touch_tap_tolerance_px = (4.0 + f.clamp(0.0, 1.0) * 20.0).round() as u8;
            core.settings.validate();
            core.save("Tap tolerance saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let init_drag = (self
            .core
            .borrow()
            .settings
            .touch_drag_threshold_px
            .saturating_sub(4)) as f32
            / 32.0;
        let c_drag = Rc::clone(&self.core);
        let mut touch_drag_sl = SliderComponent::new("Drag Threshold", init_drag);
        touch_drag_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_drag.borrow_mut();
            core.settings.touch_drag_threshold_px = (4.0 + f.clamp(0.0, 1.0) * 32.0).round() as u8;
            core.settings.validate();
            core.save("Drag threshold saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let init_edge = (self
            .core
            .borrow()
            .settings
            .touch_edge_zone_px
            .saturating_sub(8)) as f32
            / 56.0;
        let c_edge = Rc::clone(&self.core);
        let mut touch_edge_sl = SliderComponent::new("System Edge Gesture Region", init_edge);
        touch_edge_sl.on_change = Some(Box::new(move |f| {
            let mut core = c_edge.borrow_mut();
            core.settings.touch_edge_zone_px = (8.0 + f.clamp(0.0, 1.0) * 56.0).round() as u8;
            core.save("Edge gesture region saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        }));
        let c_mom = Rc::clone(&self.core);
        let touch_momentum_sw = SwitchComponent::new(
            "Scroll Momentum",
            self.core.borrow().settings.touch_scroll_momentum,
        )
        .on_change(move |_| {
            let mut core = c_mom.borrow_mut();
            core.settings.touch_scroll_momentum = !core.settings.touch_scroll_momentum;
            core.save("Scroll momentum saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_3f = Rc::clone(&self.core);
        let touch_3f_sw = SwitchComponent::new(
            "3-Finger Workspace Swipe",
            self.core.borrow().settings.touch_three_finger_swipe,
        )
        .on_change(move |_| {
            let mut core = c_3f.borrow_mut();
            core.settings.touch_three_finger_swipe = !core.settings.touch_three_finger_swipe;
            core.save("3-finger gesture saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });
        let c_4f = Rc::clone(&self.core);
        let touch_4f_sw = SwitchComponent::new(
            "4-Finger Overview Gesture",
            self.core.borrow().settings.touch_four_finger_overview,
        )
        .on_change(move |_| {
            let mut core = c_4f.borrow_mut();
            core.settings.touch_four_finger_overview = !core.settings.touch_four_finger_overview;
            core.save("4-finger gesture saved");
            core.pending_cmd = Some(CMD_SYNC_UI.into());
        });

        let page_gestures = UiNode::new(StackComponent::column(10))
            .key("page_gestures")
            .visible(false)
            .child(
                UiNode::new(GlassCard::new()).child(
                    UiNode::new(StackComponent::column(8))
                        .child(UiNode::new(LabelComponent::heading(
                            "Tap & Long Press",
                            13.0,
                        )))
                        .child(
                            UiNode::new(LabelComponent::muted("Long-Press Delay: 500 ms"))
                                .key("touch_lp_label"),
                        )
                        .child(UiNode::new(touch_lp_sl).key("touch_lp_slider"))
                        .child(
                            UiNode::new(LabelComponent::muted("Double-Tap Interval: 300 ms"))
                                .key("touch_dt_label"),
                        )
                        .child(UiNode::new(touch_dt_sl).key("touch_dt_slider"))
                        .child(
                            UiNode::new(LabelComponent::muted("Tap Tolerance: 8 logical px"))
                                .key("touch_tap_label"),
                        )
                        .child(UiNode::new(touch_tap_sl).key("touch_tap_slider")),
                ),
            )
            .child(
                UiNode::new(GlassCard::new()).child(
                    UiNode::new(StackComponent::column(8))
                        .child(UiNode::new(LabelComponent::heading(
                            "Drag, Edges & Scrolling",
                            13.0,
                        )))
                        .child(
                            UiNode::new(LabelComponent::muted("Drag Threshold: 10 logical px"))
                                .key("touch_drag_label"),
                        )
                        .child(UiNode::new(touch_drag_sl).key("touch_drag_slider"))
                        .child(
                            UiNode::new(LabelComponent::muted(
                                "System Edge Gesture Region: 24 logical px",
                            ))
                            .key("touch_edge_label"),
                        )
                        .child(UiNode::new(touch_edge_sl).key("touch_edge_slider"))
                        .child(UiNode::new(touch_momentum_sw).key("touch_momentum_sw")),
                ),
            )
            .child(
                UiNode::new(GlassCard::new()).child(
                    UiNode::new(StackComponent::column(8))
                        .child(UiNode::new(LabelComponent::heading(
                            "Multitouch Navigation & Device Status",
                            13.0,
                        )))
                        .child(UiNode::new(touch_3f_sw).key("touch_3f_sw"))
                        .child(UiNode::new(touch_4f_sw).key("touch_4f_sw"))
                        .child(
                            UiNode::new(LabelComponent::muted(
                                "Connected Touch Devices: Managed live via wl_seat / libinput.\nHaptics: Unavailable (no haptic device detected on this host).\nAll essential gestures have visible UI and keyboard alternatives.",
                            ))
                            .key("gestures_info"),
                        ),
                ),
            );

        let page_notifications = UiNode::new(GlassCard::new())
            .key("page_notifications")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(10))
                    .child(UiNode::new(dnd_sw).key("dnd_sw"))
                    .child(UiNode::new(
                        ButtonComponent::new("Send Test Notification").command(CMD_TEST_NOTIFY),
                    )),
            );

        let page_sound = UiNode::new(GlassCard::new())
            .key("page_sound")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(10))
                    .child(
                        UiNode::new(LabelComponent::muted("Probing audio...")).key("sound_status"),
                    )
                    .child(UiNode::new(sound_vol_sl).key("sound_vol_slider"))
                    .child(UiNode::new(sound_mute_sw).key("sound_mute_sw")),
            );

        let page_network = UiNode::new(GlassCard::new())
            .key("page_network")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(10))
                    .child(
                        UiNode::new(LabelComponent::muted("Probing network..."))
                            .key("network_status"),
                    )
                    .child(
                        UiNode::new(StackComponent::row(8))
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Toggle Wi-Fi").command(CMD_TOGGLE_WIFI),
                                )
                                .key("wifi_toggle_btn"),
                            )
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Toggle Bluetooth").command(CMD_TOGGLE_BT),
                                )
                                .key("bt_toggle_btn"),
                            ),
                    ),
            );

        let page_power = UiNode::new(GlassCard::new())
            .key("page_power")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(8))
                    .child(
                        UiNode::new(LabelComponent::muted("Probing power...")).key("power_status"),
                    )
                    .child(UiNode::new(timeout_sel).key("timeout_sel"))
                    .child(UiNode::new(LabelComponent::muted(
                        "Suspend/hibernate actions require host logind/UPower authorization.",
                    ))),
            );

        let page_applications =
            UiNode::new(GlassCard::new())
                .key("page_applications")
                .visible(false)
                .child(UiNode::new(StackComponent::column(8)).child(
                    UiNode::new(LabelComponent::muted("Loading apps...")).key("apps_status"),
                ));

        let page_users = UiNode::new(GlassCard::new())
            .key("page_users")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(10))
                    .child(UiNode::new(LabelComponent::heading("Accounts & Sign-in & Security", 15.0)))
                    .child(UiNode::new(LabelComponent::muted("Loading user...")).key("users_status"))
                    .child(
                        UiNode::new(LabelComponent::muted("Checking automatic login..."))
                            .key("autologin_status"),
                    )
                    .child(UiNode::new(auth_after_sleep_sw).key("auth_after_sleep_sw"))
                    .child(UiNode::new(auth_after_lock_sw).key("auth_after_lock_sw"))
                    .child(UiNode::new(LabelComponent::muted(
                        "Security warning: Automatic login skips the initial boot password prompt only; logout always returns to the greeter and lock authentication stays enforced. Changing privileged login settings requires Polkit admin authentication (never stores passwords).",
                    ))),
            );

        let page_accessibility = UiNode::new(GlassCard::new())
            .key("page_accessibility")
            .visible(false)
            .child(
                UiNode::new(StackComponent::column(8))
                    .child(UiNode::new(motion_sw).key("motion_sw"))
                    .child(UiNode::new(hc_sw).key("contrast_sw"))
                    .child(UiNode::new(LabelComponent::muted("AT-SPI2 status")).key("a11y_status")),
            );

        let page_system = UiNode::new(StackComponent::column(10))
            .key("page_system")
            .visible(false)
            .child(
                UiNode::new(GlassCard::new()).child(
                    UiNode::new(StackComponent::column(6))
                        .child(UiNode::new(LabelComponent::heading(
                            format!(
                                "{} v{}",
                                crate::sysinfo::PROJECT_NAME,
                                crate::sysinfo::PRODUCT_VERSION
                            ),
                            16.0,
                        )))
                        .child(UiNode::new(LabelComponent::muted(
                            crate::sysinfo::PRODUCT_DESCRIPTION,
                        )))
                        .child(UiNode::new(LabelComponent::muted(format!(
                            "Maintainer: {} · License: {} · {}",
                            crate::sysinfo::MAINTAINER,
                            crate::sysinfo::LICENSE_EXPR,
                            crate::sysinfo::REPO_URL
                        ))))
                        .child(
                            UiNode::new(StackComponent::row(8))
                                .child(UiNode::new(
                                    ButtonComponent::primary("Open GitHub")
                                        .icon(IconName::Open)
                                        .command(CMD_OPEN_GITHUB),
                                ))
                                .child(UiNode::new(
                                    ButtonComponent::new("Copy System Info")
                                        .icon(IconName::Copy)
                                        .command(CMD_COPY_SYSINFO),
                                ))
                                .child(UiNode::new(
                                    ButtonComponent::new("Refresh")
                                        .icon(IconName::Refresh)
                                        .command(CMD_REFRESH_CAPS),
                                )),
                        ),
                ),
            )
            .child(
                UiNode::new(GridContainerComponent {
                    cols: 0,
                    min_cell_w: 300,
                    item_h: 0,
                    gap: 10,
                    padding: InsetsPx::ZERO,
                })
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading("Hardware", 13.0)))
                            .child(
                                UiNode::new(LabelComponent::muted("Collecting hardware info..."))
                                    .key("system_hw_info"),
                            ),
                    ),
                )
                .child(
                    UiNode::new(GlassCard::new()).child(
                        UiNode::new(StackComponent::column(6))
                            .child(UiNode::new(LabelComponent::heading(
                                "Graphics & Session",
                                13.0,
                            )))
                            .child(
                                UiNode::new(LabelComponent::muted("Collecting session info..."))
                                    .key("system_gfx_info"),
                            ),
                    ),
                ),
            )
            .child(
                UiNode::new(GlassCard::new()).child(
                    UiNode::new(StackComponent::column(6))
                        .child(
                            UiNode::new(StackComponent::row(8))
                                .child(
                                    UiNode::new(
                                        ButtonComponent::ghost("Technical Details")
                                            .command(CMD_TOGGLE_SYS_DETAILS),
                                    )
                                    .key("system_details_btn"),
                                )
                                .child(UiNode::new(
                                    ButtonComponent::destructive("Reset All Settings")
                                        .icon(IconName::Refresh)
                                        .command(CMD_RESET_ALL_REQUEST),
                                )),
                        )
                        .child(
                            UiNode::new(LabelComponent::muted(""))
                                .key("system_details_label")
                                .visible(false),
                        ),
                ),
            );

        let reset_all_banner = UiNode::new(GlassCard::new())
            .key("reset_all_banner")
            .visible(false)
            .child(
                UiNode::new(StackComponent::row(8).padding(InsetsPx::all(8)))
                    .child(
                        UiNode::new(LabelComponent::heading(
                            "Reset all DL Settings categories to defaults?",
                            12.0,
                        ))
                        .style(LayoutStyle {
                            width: LengthSpec::Grow(1.0),
                            ..LayoutStyle::default()
                        }),
                    )
                    .child(UiNode::new(
                        ButtonComponent::ghost("Cancel").command(CMD_RESET_ALL_CANCEL),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::destructive("Confirm Reset")
                            .icon(IconName::Trash)
                            .command(CMD_RESET_ALL_CONFIRM),
                    )),
            );

        let revert_banner = UiNode::new(GlassCard::new())
            .key("revert_banner")
            .visible(false)
            .child(
                UiNode::new(StackComponent::row(8).padding(InsetsPx::all(8)))
                    .child(
                        UiNode::new(LabelComponent::heading("Keep display mode?", 12.0))
                            .key("revert_label")
                            .style(LayoutStyle {
                                width: LengthSpec::Grow(1.0),
                                ..LayoutStyle::default()
                            }),
                    )
                    .child(UiNode::new(
                        ButtonComponent::new("Revert").command(CMD_DISPLAY_REVERT),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::primary("Keep Changes").command(CMD_DISPLAY_KEEP),
                    )),
            );

        if let Some(win) = ctx.window_mut(wid) {
            let _ = mount_root(
                &mut win.tree,
                UiNode::new(GlassWindow::new("Settings").icon(IconName::Settings)).child(
                    UiNode::new(
                        StackComponent::column(6)
                            .padding(InsetsPx::all(8))
                            .specs(vec![
                                LengthSpec::Hug,
                                LengthSpec::Grow(1.0),
                                LengthSpec::Hug,
                                LengthSpec::Hug,
                            ]),
                    )
                    .child(
                        UiNode::new(SearchResultsOverlayComponent {
                            model: Rc::clone(&self.model),
                        })
                        .key("search_overlay")
                        .visible(false),
                    )
                    // Main persistent Sidebar + compact category-switched Workspace
                    .child(
                        UiNode::new(
                            StackComponent::row(12)
                                .align(
                                    dl_kit::sdk::layout::MainAlign::Start,
                                    dl_kit::sdk::layout::CrossAlign::Stretch,
                                )
                                .specs(vec![LengthSpec::Hug, LengthSpec::Grow(1.0)]),
                        )
                        .style(LayoutStyle {
                            height: LengthSpec::Grow(1.0),
                            ..LayoutStyle::default()
                        })
                        .child(
                            UiNode::new(SettingsSidebarComponent::new(Rc::clone(&self.model)))
                                .key("sidebar"),
                        )
                        .child(
                            UiNode::new(ScrollContainerComponent::new()).child(
                                UiNode::new(StackComponent::column(6).padding(InsetsPx {
                                    top: 4,
                                    right: 14,
                                    bottom: 8,
                                    left: 4,
                                }))
                                // Single compact contextual header: optional Categories + Title + Search (inline ×) + Reset
                                .child(
                                    UiNode::new(StackComponent::row(8).specs(vec![
                                        LengthSpec::Hug,
                                        LengthSpec::Grow(1.0),
                                        LengthSpec::Fixed(210),
                                        LengthSpec::Hug,
                                    ]))
                                    .child(
                                        UiNode::new(
                                            ButtonComponent::new("Categories")
                                                .command(CMD_TOGGLE_SIDEBAR),
                                        )
                                        .key("sidebar_toggle")
                                        .visible(false),
                                    )
                                    .child(
                                        UiNode::new(LabelComponent::heading("Appearance", 18.0))
                                            .key("heading"),
                                    )
                                    .child(UiNode::new(search).key("search"))
                                    .child(
                                        UiNode::new(
                                            ButtonComponent::new("Reset Appearance")
                                                .command(CMD_RESET_SECTION),
                                        )
                                        .key("section_reset_btn"),
                                    ),
                                )
                                .child(
                                    UiNode::new(LabelComponent::heading("Appearance", 18.0))
                                        .key("heading_portrait")
                                        .visible(false),
                                )
                                .child(
                                    UiNode::new(LabelComponent::muted(
                                        "Themes, wallpaper and style",
                                    ))
                                    .key("subtitle"),
                                )
                                .child(revert_banner)
                                .child(reset_all_banner)
                                .child(
                                    UiNode::new(OverlayContainerComponent)
                                        .child(page_appearance)
                                        .child(page_desktop)
                                        .child(page_dock)
                                        .child(page_topbar)
                                        .child(page_windows)
                                        .child(page_display)
                                        .child(page_input)
                                        .child(page_gestures)
                                        .child(page_notifications)
                                        .child(page_sound)
                                        .child(page_network)
                                        .child(page_power)
                                        .child(page_applications)
                                        .child(page_users)
                                        .child(page_accessibility)
                                        .child(page_system),
                                ),
                            ),
                        ),
                    )
                    .child(
                        UiNode::new(DividerComponent::horizontal())
                            .key("footer_divider")
                            .visible(false),
                    )
                    // Contextual footer bar: hidden completely unless staged display changes or an actual error exist
                    .child(
                        UiNode::new(StackComponent::row(10).specs(vec![
                            LengthSpec::Grow(1.0),
                            LengthSpec::Hug,
                            LengthSpec::Hug,
                        ]))
                        .key("footer_row")
                        .visible(false)
                        .child(UiNode::new(LabelComponent::muted("")).key("status"))
                        .child(
                            UiNode::new(
                                ButtonComponent::ghost("Cancel").command(CMD_CANCEL_STAGED),
                            )
                            .key("cancel_staged_btn")
                            .visible(false),
                        )
                        .child(
                            UiNode::new(
                                ButtonComponent::primary("Apply Changes").command(CMD_APPLY),
                            )
                            .key("apply_btn")
                            .visible(false),
                        ),
                    ),
                ),
            );

            self.nodes = Some(UiNodes {
                search: win.tree.find_by_key("search").unwrap(),
                search_overlay: win.tree.find_by_key("search_overlay").unwrap(),
                sidebar_toggle: win.tree.find_by_key("sidebar_toggle").unwrap(),
                sidebar: win.tree.find_by_key("sidebar").unwrap(),
                heading: win.tree.find_by_key("heading").unwrap(),
                heading_portrait: win.tree.find_by_key("heading_portrait").unwrap(),
                subtitle: win.tree.find_by_key("subtitle").unwrap(),
                section_reset_btn: win.tree.find_by_key("section_reset_btn").unwrap(),
                revert_banner: win.tree.find_by_key("revert_banner").unwrap(),
                revert_label: win.tree.find_by_key("revert_label").unwrap(),
                reset_all_banner: win.tree.find_by_key("reset_all_banner").unwrap(),
                pages: PageNodes {
                    appearance: win.tree.find_by_key("page_appearance").unwrap(),
                    desktop: win.tree.find_by_key("page_desktop").unwrap(),
                    dock: win.tree.find_by_key("page_dock").unwrap(),
                    topbar: win.tree.find_by_key("page_topbar").unwrap(),
                    windows: win.tree.find_by_key("page_windows").unwrap(),
                    display: win.tree.find_by_key("page_display").unwrap(),
                    input: win.tree.find_by_key("page_input").unwrap(),
                    gestures: win.tree.find_by_key("page_gestures").unwrap(),
                    notifications: win.tree.find_by_key("page_notifications").unwrap(),
                    sound: win.tree.find_by_key("page_sound").unwrap(),
                    network: win.tree.find_by_key("page_network").unwrap(),
                    power: win.tree.find_by_key("page_power").unwrap(),
                    applications: win.tree.find_by_key("page_applications").unwrap(),
                    users: win.tree.find_by_key("page_users").unwrap(),
                    accessibility: win.tree.find_by_key("page_accessibility").unwrap(),
                    system: win.tree.find_by_key("page_system").unwrap(),
                },
                blur_switch: win.tree.find_by_key("blur_switch").unwrap(),
                blur_slider: win.tree.find_by_key("blur_slider").unwrap(),
                blur_label: win.tree.find_by_key("blur_label").unwrap(),
                opacity_slider: win.tree.find_by_key("opacity_slider").unwrap(),
                opacity_label: win.tree.find_by_key("opacity_label").unwrap(),
                win_anim_sw: win.tree.find_by_key("win_anim_sw").unwrap(),
                dock_anim_sw: win.tree.find_by_key("dock_anim_sw").unwrap(),
                panel_blur_sw: win.tree.find_by_key("panel_blur_sw").unwrap(),
                panel_blur_sw_topbar: win.tree.find_by_key("panel_blur_sw_topbar").unwrap(),
                win_anim_sw_windows: win.tree.find_by_key("win_anim_sw_windows").unwrap(),
                font_sel: win.tree.find_by_key("font_sel").unwrap(),
                text_size_slider: win.tree.find_by_key("text_size_slider").unwrap(),
                text_size_label: win.tree.find_by_key("text_size_label").unwrap(),
                font_preview: win.tree.find_by_key("font_preview").unwrap(),
                density_seg: win.tree.find_by_key("density_seg").unwrap(),
                ui_style_seg: win.tree.find_by_key("ui_style_seg").unwrap(),
                ws_count_slider: win.tree.find_by_key("ws_count_slider").unwrap(),
                ws_count_label: win.tree.find_by_key("ws_count_label").unwrap(),
                dock_pos_seg: win.tree.find_by_key("dock_position_seg").unwrap(),
                dock_hide_sw: win.tree.find_by_key("dock_hide_sw").unwrap(),
                dock_size_slider: win.tree.find_by_key("dock_size_slider").unwrap(),
                dock_size_label: win.tree.find_by_key("dock_size_label").unwrap(),
                dock_mag_sw: win.tree.find_by_key("dock_mag_sw").unwrap(),
                dock_ind_sw: win.tree.find_by_key("dock_ind_sw").unwrap(),
                focus_ptr_sw: win.tree.find_by_key("focus_ptr_sw").unwrap(),
                tb_side_seg: win.tree.find_by_key("tb_side_seg").unwrap(),
                scale_sel: win.tree.find_by_key("scale_select").unwrap(),
                orient_seg: win.tree.find_by_key("orient_seg").unwrap(),
                display_info: win.tree.find_by_key("display_info").unwrap(),
                touch_lp_slider: win.tree.find_by_key("touch_lp_slider").unwrap(),
                touch_lp_label: win.tree.find_by_key("touch_lp_label").unwrap(),
                touch_dt_slider: win.tree.find_by_key("touch_dt_slider").unwrap(),
                touch_dt_label: win.tree.find_by_key("touch_dt_label").unwrap(),
                touch_tap_slider: win.tree.find_by_key("touch_tap_slider").unwrap(),
                touch_tap_label: win.tree.find_by_key("touch_tap_label").unwrap(),
                touch_drag_slider: win.tree.find_by_key("touch_drag_slider").unwrap(),
                touch_drag_label: win.tree.find_by_key("touch_drag_label").unwrap(),
                touch_edge_slider: win.tree.find_by_key("touch_edge_slider").unwrap(),
                touch_edge_label: win.tree.find_by_key("touch_edge_label").unwrap(),
                touch_momentum_sw: win.tree.find_by_key("touch_momentum_sw").unwrap(),
                touch_3f_sw: win.tree.find_by_key("touch_3f_sw").unwrap(),
                touch_4f_sw: win.tree.find_by_key("touch_4f_sw").unwrap(),
                dnd_sw: win.tree.find_by_key("dnd_sw").unwrap(),
                sound_status: win.tree.find_by_key("sound_status").unwrap(),
                sound_mute_sw: win.tree.find_by_key("sound_mute_sw").unwrap(),
                sound_vol_slider: win.tree.find_by_key("sound_vol_slider").unwrap(),
                network_status: win.tree.find_by_key("network_status").unwrap(),
                power_status: win.tree.find_by_key("power_status").unwrap(),
                timeout_sel: win.tree.find_by_key("timeout_sel").unwrap(),
                apps_status: win.tree.find_by_key("apps_status").unwrap(),
                users_status: win.tree.find_by_key("users_status").unwrap(),
                autologin_status: win.tree.find_by_key("autologin_status").unwrap(),
                auth_after_sleep_sw: win.tree.find_by_key("auth_after_sleep_sw").unwrap(),
                auth_after_lock_sw: win.tree.find_by_key("auth_after_lock_sw").unwrap(),
                motion_sw: win.tree.find_by_key("motion_sw").unwrap(),
                contrast_sw: win.tree.find_by_key("contrast_sw").unwrap(),
                a11y_status: win.tree.find_by_key("a11y_status").unwrap(),
                system_hw_info: win.tree.find_by_key("system_hw_info").unwrap(),
                system_gfx_info: win.tree.find_by_key("system_gfx_info").unwrap(),
                system_details_label: win.tree.find_by_key("system_details_label").unwrap(),
                system_details_btn: win.tree.find_by_key("system_details_btn").unwrap(),
                footer_divider: win.tree.find_by_key("footer_divider").unwrap(),
                footer_row: win.tree.find_by_key("footer_row").unwrap(),
                status: win.tree.find_by_key("status").unwrap(),
                cancel_staged_btn: win.tree.find_by_key("cancel_staged_btn").unwrap(),
                apply_btn: win.tree.find_by_key("apply_btn").unwrap(),
            });
        }
        self.sync_ui(ctx);
    }

    fn on_tick(&mut self, ctx: &mut AppContext, dt_ms: f32) -> bool {
        let mut changed = false;
        // 1. Advance 15-second safe display revert countdown.
        let revert_expired = {
            let mut c = self.core.borrow_mut();
            if let Some(ref mut p) = c.pending_display {
                let expired = p.tick(dt_ms / 1000.0);
                changed = true;
                expired
            } else {
                false
            }
        };
        if revert_expired {
            self.core
                .borrow_mut()
                .revert_pending_display("Display mode reverted automatically after timeout");
            changed = true;
        }
        // 2. React to live window orientation / width breakpoint changes.
        if let Some(wid) = self.window_id {
            if let Some(win) = ctx.window(wid) {
                let narrow = win
                    .tree
                    .environment()
                    .responsive_policy(win.size)
                    .use_sidebar_drawer;
                if self.last_narrow != Some(narrow) {
                    changed = true;
                }
            }
        }
        // 3. Drain queued commands from widget callbacks.
        let pending = self.core.borrow_mut().pending_cmd.take();
        if let (Some(cmd), Some(wid)) = (pending, self.window_id) {
            self.on_command(ctx, wid, &CommandId::new(cmd));
            changed = true;
        }
        if changed {
            self.sync_ui(ctx);
        }
        changed
    }

    fn on_shutdown(&mut self, _ctx: &mut AppContext) {
        let mut core = self.core.borrow_mut();
        if core.pending_display.is_some() {
            core.revert_pending_display("Display mode reverted on exit");
        }
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, command: &CommandId) -> bool {
        let cmd = command.as_str();
        if let Some(vol_s) = cmd.strip_prefix("settings.set_volume:") {
            if let Ok(pct) = vol_s.parse::<u8>() {
                let res = ctx.services.audio.set_volume_pct(pct.min(100));
                self.core.borrow_mut().status = match res {
                    Ok(()) => format!("Volume set to {pct}%"),
                    Err(e) => format!("Audio unavailable: {e}"),
                };
                self.sync_ui(ctx);
                return true;
            }
        }
        let handled = match cmd {
            CMD_SYNC_UI => true,
            CMD_APPLY => {
                self.core.borrow_mut().apply_staged();
                true
            }
            CMD_CANCEL_STAGED => {
                self.core.borrow_mut().cancel_staged();
                true
            }
            CMD_RESET_SECTION => {
                let was_appearance =
                    self.core.borrow().settings.last_category == SettingsCategory::Appearance;
                self.core.borrow_mut().reset_current_category();
                if was_appearance {
                    let mut m = self.model.borrow_mut();
                    m.custom_wallpaper_preview = None;
                    m.custom_wallpaper_tile = None;
                }
                true
            }
            CMD_RESET_ALL_REQUEST => {
                self.core.borrow_mut().reset_all_confirm = true;
                true
            }
            CMD_RESET_ALL_CANCEL => {
                self.core.borrow_mut().reset_all_confirm = false;
                true
            }
            CMD_RESET_ALL_CONFIRM => {
                let mut c = self.core.borrow_mut();
                c.reset_all_confirm = false;
                c.staged = StagedDisplay::default();
                if c.pending_display.is_some() {
                    c.revert_pending_display("Display mode reverted");
                }
                let keep_cat = c.settings.last_category;
                c.settings = DlSettings::default();
                c.settings.last_category = keep_cat;
                c.save("All settings reset to defaults");
                let mut m = self.model.borrow_mut();
                m.custom_wallpaper_preview = None;
                m.custom_wallpaper_tile = None;
                true
            }
            CMD_TOGGLE_SIDEBAR => {
                self.sidebar_drawer_open = !self.sidebar_drawer_open;
                true
            }
            CMD_TOGGLE_BLUR => {
                let mut c = self.core.borrow_mut();
                c.settings.blur_enabled = !c.settings.blur_enabled;
                c.save_if_changed("Saved live");
                true
            }
            CMD_WALLPAPER_MORE => {
                let opts = FileDialogOptions {
                    title: "Choose Wallpaper (PNG, BMP, PPM)".into(),
                    initial_dir: env::var("HOME")
                        .ok()
                        .map(|h| format!("{h}/.local/share/wallpapers")),
                    default_name: None,
                    filter_extensions: vec!["png".into(), "bmp".into(), "ppm".into()],
                    allow_multiple: false,
                    pick_directory: false,
                };
                match ctx.services.file_dialog.open(&opts) {
                    Ok(paths) if !paths.is_empty() => {
                        let chosen = PathBuf::from(&paths[0]);
                        match decode_image_file_rgba(&chosen, ImageLimits::default()) {
                            Ok((w, h, rgba)) => {
                                let prev = scale_rgba_cover(w, h, &rgba, 384, 208);
                                let tile = scale_rgba_cover(w, h, &rgba, 96, 96);
                                {
                                    let mut m = self.model.borrow_mut();
                                    m.custom_wallpaper_preview = Some(prev);
                                    m.custom_wallpaper_tile = Some(tile);
                                }
                                let mut c = self.core.borrow_mut();
                                c.settings.custom_wallpaper_path = paths[0].clone();
                                c.save("Custom wallpaper applied and saved");
                            }
                            Err(err) => {
                                self.core.borrow_mut().status = format!(
                                    "Could not load wallpaper ({err}); kept previous wallpaper"
                                );
                            }
                        }
                    }
                    Ok(_) => {
                        self.core.borrow_mut().status = "Wallpaper selection cancelled".into();
                    }
                    Err(e) => {
                        self.core.borrow_mut().status = format!(
                            "Wallpaper picker unavailable ({e}); 4 Horizon/Prism wallpapers built in"
                        );
                    }
                }
                true
            }
            CMD_DISPLAY_KEEP => {
                self.core.borrow_mut().keep_pending_display();
                true
            }
            CMD_DISPLAY_REVERT => {
                self.core
                    .borrow_mut()
                    .revert_pending_display("Display mode reverted");
                true
            }
            CMD_OPEN_GITHUB => {
                if let Err(e) = ctx.services.url_opener.open_url(crate::sysinfo::REPO_URL) {
                    self.core.borrow_mut().status = format!("Could not open GitHub link: {e}");
                }
                true
            }
            CMD_COPY_SYSINFO => {
                let disp_sc_120 = self
                    .window_id
                    .and_then(|wid| ctx.window(wid))
                    .map(|w| w.tree.environment().effective_scale_120())
                    .unwrap_or(120);
                let disp_size = self
                    .window_id
                    .and_then(|wid| ctx.window(wid))
                    .map(|w| w.size)
                    .unwrap_or(Size::new(1080, 680));
                let active = self.core.borrow().active_hw_mode;
                let sc_ov =
                    DisplayScaleOverride::from_id(self.core.borrow().settings.scale_override);
                let rep = self.ensure_sys_report(
                    ctx,
                    format!(
                        "{} ({}×{})",
                        active.label(),
                        disp_size.width,
                        disp_size.height
                    ),
                    format!("{:.2}× ({})", disp_sc_120 as f32 / 120.0, sc_ov.label()),
                );
                if let Err(e) = ctx.services.clipboard.write_text(&rep.to_copyable_text()) {
                    self.core.borrow_mut().status = format!("Could not copy system info: {e}");
                }
                true
            }
            CMD_TOGGLE_SYS_DETAILS => {
                self.show_sys_details = !self.show_sys_details;
                true
            }
            CMD_REFRESH_CAPS => {
                ctx.services.capabilities =
                    dl_platform_linux::services::probe_service_capabilities();
                self.cached_sys_report = None;
                true
            }
            CMD_TOGGLE_WIFI => {
                let res = ctx
                    .services
                    .network
                    .status()
                    .and_then(|st| ctx.services.network.set_wifi_enabled(!st.wifi_enabled));
                self.core.borrow_mut().status = match res {
                    Ok(()) => "Wi-Fi toggled".into(),
                    Err(e) => format!("Wi-Fi unavailable: {e}"),
                };
                true
            }
            CMD_TOGGLE_BT => {
                let res = ctx
                    .services
                    .bluetooth
                    .status()
                    .and_then(|st| ctx.services.bluetooth.set_powered(!st.powered));
                self.core.borrow_mut().status = match res {
                    Ok(()) => "Bluetooth toggled".into(),
                    Err(e) => format!("Bluetooth unavailable: {e}"),
                };
                true
            }
            CMD_TOGGLE_MUTE => {
                let res = ctx
                    .services
                    .audio
                    .status()
                    .and_then(|st| ctx.services.audio.set_muted(!st.muted));
                self.core.borrow_mut().status = match res {
                    Ok(()) => "Audio mute toggled".into(),
                    Err(e) => format!("Audio unavailable: {e}"),
                };
                true
            }
            CMD_TEST_NOTIFY => {
                let res = ctx.services.notifications.send(&NotificationRequest {
                    app_id: "org.dl.settings".into(),
                    title: "DLDesktop Settings".into(),
                    body: "Notification service is connected.".into(),
                    urgency: 1,
                });
                self.core.borrow_mut().status = match res {
                    Ok(id) => format!("Sent test notification (#{id})"),
                    Err(e) => format!("Notifications unavailable: {e}"),
                };
                true
            }
            CMD_FOCUS_SEARCH => {
                if let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) {
                    if let Some(win) = ctx.window_mut(wid) {
                        win.tree.set_focus(nodes.search);
                    }
                }
                true
            }
            CMD_CLEAR_SEARCH => {
                let mut m = self.model.borrow_mut();
                m.search_query.clear();
                m.search_results.clear();
                m.search_open = false;
                m.search_selected_idx = 0;
                drop(m);
                if let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) {
                    if let Some(win) = ctx.window_mut(wid) {
                        let _ = win.tree.update::<TextFieldComponent, _>(
                            nodes.search,
                            DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                            |tf| tf.set_text(""),
                        );
                    }
                }
                true
            }
            _ => false,
        };
        if handled {
            self.sync_ui(ctx);
        }
        handled
    }
}
