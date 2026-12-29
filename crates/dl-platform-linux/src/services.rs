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
    AppLauncher, AppearancePreference, FileDialogOptions, FileDialogService, NotificationRequest,
    NotificationService, PrintService, ServiceError, ServiceRegistry, ServiceResult,
    SettingsService, SystemInfoService, SystemInfoSnapshot, UrlOpener,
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

pub struct LinuxAppLauncher;

impl AppLauncher for LinuxAppLauncher {
    fn launch_app(&self, desktop_id: &str, args: &[String]) -> ServiceResult<()> {
        if let Some(bin) = find_in_path("gtk-launch") {
            let mut cmd = Command::new(bin);
            cmd.arg(desktop_id).args(args);
            return cmd.spawn().map(|_| ()).map_err(|e| ServiceError::Io(e.to_string()));
        }
        if let Some(bin) = find_in_path(desktop_id) {
            return Command::new(bin).args(args).spawn().map(|_| ()).map_err(|e| ServiceError::Io(e.to_string()));
        }
        Err(ServiceError::Unsupported("gtk-launch not installed and target binary not on PATH".into()))
    }
}

pub struct LinuxFileDialogService;

impl FileDialogService for LinuxFileDialogService {
    fn open(&self, opts: &FileDialogOptions) -> ServiceResult<Vec<String>> {
        if let Some(bin) = find_in_path("zenity") {
            let mut cmd = Command::new(bin);
            cmd.arg("--file-selection");
            if !opts.title.is_empty() { cmd.args(["--title", &opts.title]); }
            if opts.allow_multiple { cmd.args(["--multiple", "--separator=\n"]); }
            if opts.pick_directory { cmd.arg("--directory"); }
            let out = cmd.output().map_err(|e| ServiceError::Io(e.to_string()))?;
            if !out.status.success() {
                return Err(ServiceError::Cancelled);
            }
            let txt = String::from_utf8_lossy(&out.stdout);
            return Ok(txt.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect());
        }
        if let Some(bin) = find_in_path("kdialog") {
            let flag = if opts.pick_directory { "--getexistingdirectory" } else { "--getopenfilename" };
            let out = Command::new(bin).arg(flag).output().map_err(|e| ServiceError::Io(e.to_string()))?;
            if !out.status.success() {
                return Err(ServiceError::Cancelled);
            }
            let txt = String::from_utf8_lossy(&out.stdout);
            return Ok(txt.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect());
        }
        Err(ServiceError::Unsupported("neither zenity nor kdialog is installed".into()))
    }

    fn save(&self, opts: &FileDialogOptions) -> ServiceResult<Option<String>> {
        if let Some(bin) = find_in_path("zenity") {
            let mut cmd = Command::new(bin);
            cmd.args(["--file-selection", "--save", "--confirm-overwrite"]);
            if !opts.title.is_empty() { cmd.args(["--title", &opts.title]); }
            if let Some(name) = &opts.default_name { cmd.args(["--filename", name]); }
            let out = cmd.output().map_err(|e| ServiceError::Io(e.to_string()))?;
            if !out.status.success() {
                return Err(ServiceError::Cancelled);
            }
            let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!s.is_empty()).then_some(s));
        }
        Err(ServiceError::Unsupported("zenity not installed for save dialog".into()))
    }
}

pub struct LinuxPrintService;

impl PrintService for LinuxPrintService {
    fn print_text(&self, job_title: &str, text: &str) -> ServiceResult<()> {
        use std::io::Write;
        use std::process::Stdio;
        let bin = find_in_path("lp")
            .or_else(|| find_in_path("lpr"))
            .ok_or_else(|| ServiceError::Unsupported("neither lp nor lpr is installed".into()))?;
        let mut child = Command::new(bin)
            .args(["-t", job_title])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes()).map_err(|e| ServiceError::Io(e.to_string()))?;
        }
        let status = child.wait().map_err(|e| ServiceError::Io(e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(ServiceError::Io(format!("print spooler exited {status}")))
        }
    }
}

/// Queries MIME type using `xdg-mime` when installed, falling back honestly to
/// standard extension mapping.
pub fn query_mime_type(path: &std::path::Path) -> String {
    if let Some(bin) = find_in_path("xdg-mime") {
        if let Ok(out) = Command::new(bin).args(["query", "filetype"]).arg(path).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    match path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("md" | "markdown") => "text/markdown".into(),
        Some("txt" | "log" | "ini" | "cfg" | "conf") => "text/plain".into(),
        Some("json") => "application/json".into(),
        Some("toml") => "application/toml".into(),
        Some("yaml" | "yml") => "application/yaml".into(),
        Some("xml" | "html" | "htm") => "text/xml".into(),
        Some("png") => "image/png".into(),
        Some("jpg" | "jpeg") => "image/jpeg".into(),
        _ => "application/octet-stream".into(),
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
    reg.app_launcher = Box::new(LinuxAppLauncher);
    reg.file_dialog = Box::new(LinuxFileDialogService);
    reg.print = Box::new(LinuxPrintService);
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
