// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native Linux implementations of DLKit's platform-neutral service traits.
//!
//! Uses only standard Linux interfaces (`/etc/os-release`, `/proc`, XDG config
//! directories, `xdg-open`, `notify-send`). Reports `ServiceError::Unsupported`
//! honestly whenever a host tool or daemon is unavailable.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use dl_core::{AccentColor, ThemeMode};
use dl_kit::runtime::services::{
    AppearancePreference, NotificationRequest, NotificationService, ServiceError, ServiceRegistry,
    ServiceResult, SettingsService, SystemInfoService, SystemInfoSnapshot, UrlOpener,
};

use crate::{find_in_path, xdg_config_dir};

pub struct LinuxSystemInfoService;

impl SystemInfoService for LinuxSystemInfoService {
    fn snapshot(&self) -> ServiceResult<SystemInfoSnapshot> {
        let os_name = fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| parse_os_release(&s))
            .unwrap_or_else(|| "Linux".into());
        let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| "unknown".into());
        let cpu_model = fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| parse_cpu_model(&s))
            .unwrap_or_else(|| std::env::consts::ARCH.to_owned());
        let mem_total_mib = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| parse_mem_total_mib(&s))
            .unwrap_or(0);
        Ok(SystemInfoSnapshot {
            os_name,
            kernel,
            arch: std::env::consts::ARCH.to_owned(),
            cpu_model,
            mem_total_mib,
            extra: Default::default(),
        })
    }
}

pub struct LinuxUrlOpener;

impl UrlOpener for LinuxUrlOpener {
    fn open_url(&self, url: &str) -> ServiceResult<()> {
        let Some(bin) = find_in_path("xdg-open") else {
            return Err(ServiceError::Unsupported("xdg-open not installed".into()));
        };
        Command::new(bin)
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| ServiceError::Io(e.to_string()))
    }
}

pub struct LinuxNotificationService;

impl NotificationService for LinuxNotificationService {
    fn send(&self, req: &NotificationRequest) -> ServiceResult<u64> {
        let Some(bin) = find_in_path("notify-send") else {
            return Err(ServiceError::Unsupported("notify-send not installed".into()));
        };
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return Err(ServiceError::Unsupported("DBUS_SESSION_BUS_ADDRESS unset".into()));
        }
        let status = Command::new(bin)
            .args(["-a", &req.app_id, &req.title, &req.body])
            .status()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if status.success() {
            Ok(1)
        } else {
            Err(ServiceError::Io(format!("notify-send exited {status}")))
        }
    }
}

pub struct LinuxSettingsService {
    path: PathBuf,
}

impl Default for LinuxSettingsService {
    fn default() -> Self {
        Self { path: xdg_config_dir().join("appearance.toml") }
    }
}

impl SettingsService for LinuxSettingsService {
    fn load_appearance(&self) -> ServiceResult<AppearancePreference> {
        let text = fs::read_to_string(&self.path).map_err(|e| ServiceError::Io(e.to_string()))?;
        let mut pref = AppearancePreference::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let val = v.trim().trim_matches('"');
            match k.trim() {
                "theme" => pref.theme = if val.eq_ignore_ascii_case("light") { ThemeMode::Light } else { ThemeMode::Dark },
                "accent" => pref.accent = AccentColor::from_name(val),
                "reduce_motion" => pref.reduce_motion = val == "true",
                "high_contrast" => pref.high_contrast = val == "true",
                _ => {}
            }
        }
        Ok(pref)
    }

    fn save_appearance(&mut self, pref: &AppearancePreference) -> ServiceResult<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| ServiceError::Io(e.to_string()))?;
        }
        let mode_s = if pref.theme == ThemeMode::Light { "light" } else { "dark" };
        let body = format!(
            "theme = \"{mode_s}\"\naccent = \"{}\"\nreduce_motion = {}\nhigh_contrast = {}\n",
            pref.accent.as_str(),
            pref.reduce_motion,
            pref.high_contrast
        );
        let tmp = self.path.with_extension("toml.tmp");
        fs::write(&tmp, body)
            .and_then(|_| fs::rename(&tmp, &self.path))
            .map_err(|e| ServiceError::Io(e.to_string()))
    }
}

/// Returns `true` when an AT-SPI2 accessibility bus socket/address is detectable.
/// Note: DBus `org.a11y.Bus` client registration is not yet bundled in `dl-platform-linux`.
pub fn at_spi_bus_available() -> bool {
    if std::env::var_os("AT_SPI_BUS_ADDRESS").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
        if std::path::Path::new(&rt).join("at-spi/bus").exists() {
            return true;
        }
    }
    false
}

/// Builds a `ServiceRegistry` wired to verified standard Linux interfaces.
/// Services without a live desktop adapter (`print`, `file_dialog`, `a11y`,
/// `text_input`, `drag_drop`, `clipboard`) explicitly return `Unsupported`
/// until their Wayland/portal bridge is attached.
pub fn linux_service_registry() -> ServiceRegistry {
    let mut reg = ServiceRegistry::unsupported();
    reg.system_info = Box::new(LinuxSystemInfoService);
    reg.url_opener = Box::new(LinuxUrlOpener);
    reg.notifications = Box::new(LinuxNotificationService);
    reg.settings = Box::new(LinuxSettingsService::default());
    reg
}

pub fn parse_os_release(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|r| r.trim().trim_matches('"').to_owned()))
}

pub fn parse_cpu_model(text: &str) -> Option<String> {
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let key = k.trim();
        if key == "model name" || key == "Hardware" || key == "CPU implementer" {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

pub fn parse_mem_total_mib(text: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        l.strip_prefix("MemTotal:")
            .and_then(|r| r.split_whitespace().next())
            .and_then(|s| s.parse::<u64>().ok())
            .map(|kib| kib / 1024)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_system_info_and_roundtrips_settings() {
        assert_eq!(parse_os_release("PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"").as_deref(), Some("Debian GNU/Linux 13 (trixie)"));
        assert_eq!(parse_cpu_model("model name\t: ARMv9").as_deref(), Some("ARMv9"));
        assert_eq!(parse_mem_total_mib("MemTotal: 16384000 kB"), Some(16000));

        let path = std::env::temp_dir().join(format!("dl_svc_cfg_{}.toml", std::process::id()));
        let mut svc = LinuxSettingsService { path: path.clone() };
        let p = AppearancePreference {
            theme: ThemeMode::Light,
            accent: AccentColor::Teal,
            reduce_motion: true,
            high_contrast: false,
            text_scale_pct: 100,
        };
        svc.save_appearance(&p).unwrap();
        let loaded = svc.load_appearance().unwrap();
        assert_eq!(loaded.theme, ThemeMode::Light);
        assert_eq!(loaded.accent, AccentColor::Teal);
        assert!(loaded.reduce_motion);
        let _ = fs::remove_file(path);
    }
}
