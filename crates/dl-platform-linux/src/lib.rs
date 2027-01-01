//! Conventional Linux platform adapter for DroidLinux Desktop.
//!
//! Discovers host capabilities dynamically at runtime without requiring root,
//! Ubuntu-specific paths, or mandatory host daemons. Integrates with standard
//! Linux interfaces (`DRM/KMS`, `libinput`, `XWayland`, `PipeWire`,
//! `NetworkManager`, `BlueZ`, and XDG Base Directories).

#[cfg(feature = "a11y-dbus")]
pub mod a11y_dbus;
pub mod auth;
pub mod autologin;
#[cfg(feature = "a11y-dbus")]
pub mod dbus_services;
#[cfg(feature = "a11y-dbus")]
pub mod logind_dbus;
pub mod native;
pub mod security;
#[cfg(feature = "services")]
pub mod services;
pub mod session_lifecycle;
pub use auth::{
    discover_wayland_sessions, discover_wayland_sessions_in, parse_greetd_response,
    parse_passwd_interactive_accounts, probe_pam_availability, AuthAttemptTracker, GreetdClient,
    LinuxAccountsBackend, PamServiceConfig,
};
pub use autologin::{
    apply_autologin_atomic, parse_greetd_autologin, render_greetd_config, validate_autologin,
    ApplyTiming, AutoLoginConfig, AutoLoginError, AutoLoginHelperRequest, AutoLoginStateTracker,
};
pub use native::{
    enumerate_drm_connectors, find_xwayland, probe_input_caps, xwayland_launch_args,
    DrmConnectorInfo, InputCapsSummary, RestartBackoff,
};
pub use security::{
    is_valid_username, AccountSummary, AccountsBackend, AuthBackend, AuthError, AuthOutcome,
    AuthorizationBackend, BackendAvailability, SecretBytes, SecurityAuditEvent, SecurityAuditKind,
    SecurityAuditLog, WaylandSessionEntry,
};
pub use session_lifecycle::{
    can_transition, InhibitorEntry, LifecycleError, PowerCoordinator, PowerError, PowerRequest,
    SessionInfo, SessionLifecycleMachine, SessionLifecycleState, SessionPolicy,
    SessionPowerBackend, SystemPowerAction, SystemPowerCapabilities,
};

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{
    DisplayCapabilities, DisplayPreset, DisplayScaleOverride, GraphicsCapabilities,
    InputCapabilities, Insets, IntegrationCapabilities, OutputInfo, PlatformCapabilities,
    PresetTransaction, Rotation, SystemCapabilities,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxHostProbe {
    pub drm_cards: Vec<PathBuf>,
    pub render_nodes: Vec<PathBuf>,
    pub connected_connectors: Vec<DrmConnectorInfo>,
    pub input_caps: InputCapsSummary,
    pub has_input_devices: bool,
    pub has_xwayland: bool,
    pub has_pipewire: bool,
    pub has_network_manager: bool,
    pub has_bluez: bool,
    pub has_battery: bool,
    pub has_polkit: bool,
    pub has_xdg_portal: bool,
    pub has_seat_mgr: bool,
    pub config_dir: PathBuf,
    pub runtime_dir: Option<PathBuf>,
    pub session_bus: Option<String>,
}

impl LinuxHostProbe {
    /// Probes the running Linux host using standard non-privileged interfaces.
    pub fn detect() -> Self {
        let drm_cards = list_matching("/dev/dri", "card");
        let render_nodes = list_matching("/dev/dri", "renderD");
        let connected_connectors: Vec<DrmConnectorInfo> =
            enumerate_drm_connectors(Path::new("/sys/class/drm"))
                .into_iter()
                .filter(|c| c.connected)
                .collect();
        let input_caps = probe_input_caps(Path::new("/sys/class/input"));
        let has_input_devices = !list_matching("/dev/input", "event").is_empty();
        let has_xwayland = find_in_path("Xwayland").is_some();
        let has_pipewire = find_in_path("pipewire").is_some();
        let has_network_manager =
            find_in_path("NetworkManager").is_some() || Path::new("/run/NetworkManager").exists();
        let has_bluez =
            find_in_path("bluetoothd").is_some() || Path::new("/sys/class/bluetooth").exists();
        let has_battery = has_battery_supply("/sys/class/power_supply");
        let has_polkit =
            find_in_path("pkexec").is_some() || Path::new("/usr/lib/polkit-1").exists();
        let has_xdg_portal = Path::new("/usr/libexec/xdg-desktop-portal").exists()
            || Path::new("/usr/lib/xdg-desktop-portal").exists();
        let has_seat_mgr =
            Path::new("/run/seatd.sock").exists() || Path::new("/run/systemd/seats").exists();
        let config_dir = xdg_config_dir();
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let session_bus = env::var("DBUS_SESSION_BUS_ADDRESS")
            .ok()
            .filter(|s| !s.is_empty());

        Self {
            drm_cards,
            render_nodes,
            connected_connectors,
            input_caps,
            has_input_devices,
            has_xwayland,
            has_pipewire,
            has_network_manager,
            has_bluez,
            has_battery,
            has_polkit,
            has_xdg_portal,
            has_seat_mgr,
            config_dir,
            runtime_dir,
            session_bus,
        }
    }

    /// Converts probed Linux host facilities into the shared capability model.
    ///
    /// Never promotes `hardware_acceleration`, `dmabuf_import`, `explicit_sync`, or
    /// `blur_supported` solely from `/dev/dri/card*` file existence; the active GPU
    /// backend must confirm those after EGL/DRM negotiation succeeds.
    pub fn to_capabilities(&self) -> PlatformCapabilities {
        let connected_count = self.connected_connectors.len();
        let has_modes = self
            .connected_connectors
            .iter()
            .any(|c| !c.modes.is_empty());
        PlatformCapabilities {
            graphics: GraphicsCapabilities {
                hardware_acceleration: false,
                dmabuf_import: false,
                explicit_sync: false,
                blur_supported: false,
            },
            display: DisplayCapabilities {
                rotation: true,
                multiple_outputs: connected_count >= 2,
                refresh_rate_control: connected_count >= 1 && has_modes,
                safe_area_insets: false,
            },
            input: InputCapabilities {
                touch: self.input_caps.has_touchscreen,
                pointer: self.input_caps.has_pointer,
                keyboard: self.input_caps.has_keyboard,
                stylus: self.input_caps.has_stylus,
            },
            system: SystemCapabilities {
                audio: self.has_pipewire,
                networking: self.has_network_manager,
                battery: self.has_battery,
                notifications: self.session_bus.is_some(),
            },
            integration: IntegrationCapabilities {
                clipboard: true,
                ime: true,
                file_portal: self.has_xdg_portal || find_in_path("xdg-open").is_some(),
            },
        }
    }
}

/// Validates and atomically persists runtime display preset changes with rollback support.
pub struct LinuxDisplayService {
    current: OutputInfo,
    config_path: PathBuf,
}

impl LinuxDisplayService {
    pub fn new(initial: OutputInfo, config_dir: PathBuf) -> Self {
        Self {
            current: initial,
            config_path: config_dir.join("display.toml"),
        }
    }

    pub fn current(&self) -> OutputInfo {
        self.current
    }

    pub fn apply_preset<F>(
        &mut self,
        preset: DisplayPreset,
        scale_override: DisplayScaleOverride,
        apply_output: F,
    ) -> Result<OutputInfo, String>
    where
        F: FnOnce(OutputInfo) -> Result<(), String>,
    {
        let phys = self.current.effective_physical_size();
        let candidate = preset.output_info(
            self.current.id,
            phys.width,
            phys.height,
            scale_override,
            self.current.refresh_mhz,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut tx = PresetTransaction::begin(self.current, candidate).map_err(|e| e.to_owned())?;
        if let Err(err) = apply_output(candidate) {
            self.current = tx.rollback();
            return Err(format!("rolled back display preset: {err}"));
        }
        let body = format!(
            "preset = {}\nscale_override = {}\n",
            preset.id(),
            scale_override.id()
        );
        if let Some(parent) = self.config_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = self.config_path.with_extension("toml.tmp");
        if let Err(err) = fs::write(&tmp, body).and_then(|_| fs::rename(&tmp, &self.config_path)) {
            self.current = tx.rollback();
            return Err(format!(
                "rolled back display preset after persist error: {err}"
            ));
        }
        self.current = tx.commit();
        Ok(self.current)
    }
}

pub fn xdg_config_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dl");
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config/dl");
        }
    }
    PathBuf::from(".config/dl")
}

fn list_matching(dir: &str, prefix: &str) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(prefix) {
            out.push(entry.path());
        }
    }
    out.sort();
    out
}

fn has_battery_supply(root: &str) -> bool {
    let Ok(rd) = fs::read_dir(root) else {
        return false;
    };
    for entry in rd.flatten() {
        if let Ok(kind) = fs::read_to_string(entry.path().join("type")) {
            if kind.trim().eq_ignore_ascii_case("Battery") {
                return true;
            }
        }
    }
    false
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_probe_to_capabilities_without_faking_missing_services() {
        let minimal = LinuxHostProbe {
            drm_cards: Vec::new(),
            render_nodes: Vec::new(),
            connected_connectors: Vec::new(),
            input_caps: InputCapsSummary::default(),
            has_input_devices: false,
            has_xwayland: false,
            has_pipewire: false,
            has_network_manager: false,
            has_bluez: false,
            has_battery: false,
            has_polkit: false,
            has_xdg_portal: false,
            has_seat_mgr: false,
            config_dir: PathBuf::from("/tmp/dl"),
            runtime_dir: None,
            session_bus: None,
        };
        let caps = minimal.to_capabilities();
        assert!(!caps.graphics.hardware_acceleration);
        assert!(!caps.graphics.dmabuf_import);
        assert!(!caps.graphics.explicit_sync);
        assert!(!caps.display.multiple_outputs);
        assert!(!caps.input.touch && !caps.input.pointer && !caps.input.keyboard);
        assert!(!caps.system.audio);
        assert!(!caps.system.networking);
        assert!(!caps.system.battery);
        assert!(!caps.system.notifications);

        // Even with /dev/dri/card0 and /dev/input/event0 present, static probe MUST NOT
        // fabricate GPU acceleration, DMA-BUF, explicit sync, blur, or touchscreen flags.
        let card_only = LinuxHostProbe {
            drm_cards: vec![PathBuf::from("/dev/dri/card0")],
            render_nodes: vec![PathBuf::from("/dev/dri/renderD128")],
            connected_connectors: vec![DrmConnectorInfo {
                name: "card0-eDP-1".into(),
                connected: true,
                enabled: true,
                preferred_mode: Some("1920x1080".into()),
                modes: vec!["1920x1080".into()],
            }],
            input_caps: InputCapsSummary {
                has_touchscreen: false,
                has_stylus: false,
                has_pointer: false,
                has_keyboard: true,
            },
            has_input_devices: true,
            has_xwayland: true,
            has_pipewire: true,
            has_network_manager: true,
            has_bluez: true,
            has_battery: true,
            has_polkit: true,
            has_xdg_portal: true,
            has_seat_mgr: true,
            config_dir: PathBuf::from("/tmp/dl"),
            runtime_dir: Some(PathBuf::from("/run/user/1000")),
            session_bus: Some(String::from("unix:path=/run/user/1000/bus")),
        };
        let cc = card_only.to_capabilities();
        assert!(
            !cc.graphics.hardware_acceleration,
            "must wait for backend negotiation"
        );
        assert!(
            !cc.graphics.dmabuf_import && !cc.graphics.explicit_sync && !cc.graphics.blur_supported
        );
        assert!(
            !cc.display.multiple_outputs,
            "1 connected connector is single output"
        );
        assert!(cc.display.refresh_rate_control);
        assert!(!cc.input.touch && cc.input.keyboard);
        assert!(
            cc.system.audio && cc.system.networking && cc.system.battery && cc.system.notifications
        );

        // Two connected connectors genuinely advertise multiple_outputs.
        let mut dual = card_only;
        dual.connected_connectors.push(DrmConnectorInfo {
            name: "card0-HDMI-A-1".into(),
            connected: true,
            enabled: false,
            preferred_mode: Some("2560x1440".into()),
            modes: vec!["2560x1440".into()],
        });
        assert!(dual.to_capabilities().display.multiple_outputs);
    }

    #[test]
    fn display_service_rolls_back_on_error_and_persists_on_success() {
        let dir = env::temp_dir().join(format!("dl_linux_disp_svc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let init = DisplayPreset::Standard720.output_info(
            1,
            2560,
            1440,
            DisplayScaleOverride::Auto,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut svc = LinuxDisplayService::new(init, dir.clone());
        let err = svc.apply_preset(
            DisplayPreset::Standard720,
            DisplayScaleOverride::Scale200,
            |_| Err("simulated compositor rejection".into()),
        );
        assert!(err.is_err());
        assert_eq!(svc.current(), init, "failed apply must roll back cleanly");

        let ok = svc
            .apply_preset(
                DisplayPreset::Standard720,
                DisplayScaleOverride::Scale150,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(ok.scale_120, 180);
        assert!(dir.join("display.toml").is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
