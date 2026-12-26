//! Conventional Linux platform adapter for DroidLinux Desktop.
//!
//! Discovers host capabilities dynamically at runtime without requiring root,
//! Ubuntu-specific paths, or mandatory host daemons. Integrates with standard
//! Linux interfaces (`DRM/KMS`, `libinput`, `XWayland`, `PipeWire`,
//! `NetworkManager`, `BlueZ`, and XDG Base Directories).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_core::{
    DisplayCapabilities, GraphicsCapabilities, InputCapabilities, IntegrationCapabilities,
    PlatformCapabilities, SystemCapabilities,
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
                file_portal: find_in_path("xdg-open").is_some(),
            },
        }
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
            config_dir: PathBuf::from("/tmp/dl"),
            runtime_dir: Some(PathBuf::from("/run/user/1000")),
            session_bus: Some(String::from("unix:path=/run/user/1000/bus")),
        };
        let fc = full.to_capabilities();
        assert!(fc.graphics.hardware_acceleration && fc.supports_translucent_blur());
        assert!(fc.system.audio && fc.system.networking && fc.system.battery && fc.system.notifications);
    }
}
