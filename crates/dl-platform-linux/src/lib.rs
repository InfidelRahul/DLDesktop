//! Conventional Linux platform adapter for DroidLinux Desktop.
//!
//! Discovers host capabilities dynamically at runtime without requiring root,
//! Ubuntu-specific paths, or mandatory host daemons. Integrates with standard
//! Linux interfaces (`DRM/KMS`, `libinput`, `XWayland`, `PipeWire`,
//! `NetworkManager`, `BlueZ`, and XDG Base Directories).

pub mod native;
pub use native::{
    enumerate_drm_connectors, find_xwayland, xwayland_launch_args, DrmConnectorInfo,
    RestartBackoff,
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
        let has_input_devices = !list_matching("/dev/input", "event").is_empty();
        let has_xwayland = find_in_path("Xwayland").is_some();
        let has_pipewire = find_in_path("pipewire").is_some();
        let has_network_manager = find_in_path("NetworkManager").is_some()
            || Path::new("/run/NetworkManager").exists();
        let has_bluez = find_in_path("bluetoothd").is_some() || Path::new("/sys/class/bluetooth").exists();
        let has_battery = has_battery_supply("/sys/class/power_supply");
        let has_polkit = find_in_path("pkexec").is_some() || Path::new("/usr/lib/polkit-1").exists();
        let has_xdg_portal = Path::new("/usr/libexec/xdg-desktop-portal").exists()
            || Path::new("/usr/lib/xdg-desktop-portal").exists();
        let has_seat_mgr = Path::new("/run/seatd.sock").exists()
            || Path::new("/run/systemd/seats").exists();
        let config_dir = xdg_config_dir();
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let session_bus = env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|s| !s.is_empty());

        Self {
            drm_cards,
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
    pub fn to_capabilities(&self) -> PlatformCapabilities {
        let hw_accel = !self.drm_cards.is_empty();
        PlatformCapabilities {
            graphics: GraphicsCapabilities {
                hardware_acceleration: hw_accel,
                dmabuf_import: hw_accel,
                explicit_sync: hw_accel,
                blur_supported: hw_accel,
            },
            display: DisplayCapabilities {
                rotation: true,
                multiple_outputs: !self.drm_cards.is_empty(),
                refresh_rate_control: !self.drm_cards.is_empty(),
                safe_area_insets: false,
            },
            input: InputCapabilities {
                touch: self.has_input_devices,
                pointer: true,
                keyboard: true,
                stylus: false,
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
        Self { current: initial, config_path: config_dir.join("display.toml") }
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
        let mut tx = PresetTransaction::begin(self.current, candidate)
            .map_err(|e| e.to_owned())?;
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
            return Err(format!("rolled back display preset after persist error: {err}"));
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
        assert!(!caps.system.audio);
        assert!(!caps.system.networking);
        assert!(!caps.system.battery);
        assert!(!caps.system.notifications);

        let full = LinuxHostProbe {
            drm_cards: vec![PathBuf::from("/dev/dri/card0")],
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
        let fc = full.to_capabilities();
        assert!(fc.graphics.hardware_acceleration && fc.supports_translucent_blur());
        assert!(fc.system.audio && fc.system.networking && fc.system.battery && fc.system.notifications);
    }

    #[test]
    fn display_service_rolls_back_on_error_and_persists_on_success() {
        let dir = env::temp_dir().join(format!("dl_linux_disp_svc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let init = DisplayPreset::Standard720.output_info(
            1, 2560, 1440, DisplayScaleOverride::Auto, 60_000, Rotation::Normal, Insets::zero(),
        );
        let mut svc = LinuxDisplayService::new(init, dir.clone());
        let err = svc.apply_preset(DisplayPreset::Standard720, DisplayScaleOverride::Scale200, |_| {
            Err("simulated compositor rejection".into())
        });
        assert!(err.is_err());
        assert_eq!(svc.current(), init, "failed apply must roll back cleanly");

        let ok = svc.apply_preset(DisplayPreset::Standard720, DisplayScaleOverride::Scale150, |_| Ok(())).unwrap();
        assert_eq!(ok.scale_120, 180);
        assert!(dir.join("display.toml").is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
