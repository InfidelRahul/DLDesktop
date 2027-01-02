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
    AppLauncher, AppearancePreference, AudioService, AudioStatus, AutostartEntry, AutostartService,
    BluetoothService, BluetoothStatus, ClipboardService, FileDialogOptions, FileDialogService,
    NetworkService, NetworkStatus, NotificationRequest, NotificationService, PowerService,
    PowerStatus, PrintService, RecentDocEntry, RecentDocsService, ServiceCapabilities,
    ServiceError, ServiceRegistry, ServiceResult, SettingsService, SystemInfoService,
    SystemInfoSnapshot, UrlOpener,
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
            return Err(ServiceError::Unsupported(
                "notify-send not installed".into(),
            ));
        };
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return Err(ServiceError::Unsupported(
                "DBUS_SESSION_BUS_ADDRESS unset".into(),
            ));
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
        Self {
            path: xdg_config_dir().join("appearance.toml"),
        }
    }
}

impl SettingsService for LinuxSettingsService {
    fn load_appearance(&self) -> ServiceResult<AppearancePreference> {
        let text = fs::read_to_string(&self.path).map_err(|e| ServiceError::Io(e.to_string()))?;
        let mut pref = AppearancePreference::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let val = v.trim().trim_matches('"');
            match k.trim() {
                "theme" => {
                    pref.theme = if val.eq_ignore_ascii_case("light") {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    }
                }
                "accent" => pref.accent = AccentColor::from_name(val),
                "reduced_motion" | "reduce_motion" => pref.reduce_motion = val == "true",
                "high_contrast" => pref.high_contrast = val == "true",
                "text_scale_pct" => {
                    if let Ok(pct) = val.parse::<u16>() {
                        pref.text_scale_pct = pct.clamp(50, 200);
                    }
                }
                _ => {}
            }
        }
        Ok(pref)
    }

    fn save_appearance(&mut self, pref: &AppearancePreference) -> ServiceResult<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| ServiceError::Io(e.to_string()))?;
        }
        let mode_s = if pref.theme == ThemeMode::Light {
            "light"
        } else {
            "dark"
        };
        let body = format!(
            "theme = \"{mode_s}\"\naccent = \"{}\"\nreduce_motion = {}\nreduced_motion = {}\nhigh_contrast = {}\ntext_scale_pct = {}\n",
            pref.accent.as_str(),
            pref.reduce_motion,
            pref.reduce_motion,
            pref.high_contrast,
            pref.text_scale_pct
        );
        let tmp = self.path.with_extension("toml.tmp");
        fs::write(&tmp, body)
            .and_then(|_| fs::rename(&tmp, &self.path))
            .map_err(|e| ServiceError::Io(e.to_string()))
    }
}

pub struct LinuxAppLauncher;

fn has_desktop_entry(desktop_id: &str) -> bool {
    let file_name = if desktop_id.ends_with(".desktop") {
        desktop_id.to_owned()
    } else {
        format!("{desktop_id}.desktop")
    };
    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
    ];
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.insert(0, PathBuf::from(data_home).join("applications"));
    } else if let Some(home) = std::env::var_os("HOME") {
        dirs.insert(0, PathBuf::from(home).join(".local/share/applications"));
    }
    dirs.into_iter().any(|d| d.join(&file_name).is_file())
}

fn candidate_binary_name(desktop_id: &str) -> String {
    let stem = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    if let Some(tail) = stem.strip_prefix("org.dl.") {
        format!("dl-{tail}")
    } else {
        stem.to_owned()
    }
}

impl AppLauncher for LinuxAppLauncher {
    fn launch_app(&self, desktop_id: &str, args: &[String]) -> ServiceResult<()> {
        if has_desktop_entry(desktop_id) {
            if let Some(bin) = find_in_path("gtk-launch") {
                let mut cmd = Command::new(bin);
                cmd.arg(desktop_id).args(args);
                return cmd
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| ServiceError::Io(e.to_string()));
            }
        }
        let fallback_bin = candidate_binary_name(desktop_id);
        if let Some(bin) = find_in_path(&fallback_bin).or_else(|| find_in_path(desktop_id)) {
            return Command::new(bin)
                .args(args)
                .spawn()
                .map(|_| ())
                .map_err(|e| ServiceError::Io(e.to_string()));
        }
        if let Some(bin) = find_in_path("gtk-launch") {
            let mut cmd = Command::new(bin);
            cmd.arg(desktop_id).args(args);
            return cmd
                .spawn()
                .map(|_| ())
                .map_err(|e| ServiceError::Io(e.to_string()));
        }
        Err(ServiceError::Unsupported(
            "gtk-launch not installed and target binary not on PATH".into(),
        ))
    }
}

pub struct LinuxFileDialogService;

impl FileDialogService for LinuxFileDialogService {
    fn open(&self, opts: &FileDialogOptions) -> ServiceResult<Vec<String>> {
        if let Some(bin) = find_in_path("zenity") {
            let mut cmd = Command::new(bin);
            cmd.arg("--file-selection");
            if !opts.title.is_empty() {
                cmd.args(["--title", &opts.title]);
            }
            if opts.allow_multiple {
                cmd.args(["--multiple", "--separator=\n"]);
            }
            if opts.pick_directory {
                cmd.arg("--directory");
            }
            let out = cmd.output().map_err(|e| ServiceError::Io(e.to_string()))?;
            if !out.status.success() {
                return Err(ServiceError::Cancelled);
            }
            let txt = String::from_utf8_lossy(&out.stdout);
            return Ok(txt
                .lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect());
        }
        if let Some(bin) = find_in_path("kdialog") {
            let flag = if opts.pick_directory {
                "--getexistingdirectory"
            } else {
                "--getopenfilename"
            };
            let out = Command::new(bin)
                .arg(flag)
                .output()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if !out.status.success() {
                return Err(ServiceError::Cancelled);
            }
            let txt = String::from_utf8_lossy(&out.stdout);
            return Ok(txt
                .lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect());
        }
        Err(ServiceError::Unsupported(
            "neither zenity nor kdialog is installed".into(),
        ))
    }

    fn save(&self, opts: &FileDialogOptions) -> ServiceResult<Option<String>> {
        if let Some(bin) = find_in_path("zenity") {
            let mut cmd = Command::new(bin);
            cmd.args(["--file-selection", "--save", "--confirm-overwrite"]);
            if !opts.title.is_empty() {
                cmd.args(["--title", &opts.title]);
            }
            if let Some(name) = &opts.default_name {
                cmd.args(["--filename", name]);
            }
            let out = cmd.output().map_err(|e| ServiceError::Io(e.to_string()))?;
            if !out.status.success() {
                return Err(ServiceError::Cancelled);
            }
            let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!s.is_empty()).then_some(s));
        }
        Err(ServiceError::Unsupported(
            "zenity not installed for save dialog".into(),
        ))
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
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| ServiceError::Io(e.to_string()))?;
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
        if let Ok(out) = Command::new(bin)
            .args(["query", "filetype"])
            .arg(path)
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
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
/// Live DBus export and registry embedding are provided by `crate::a11y_dbus`
/// when compiled with `--features a11y-dbus`.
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

pub struct LinuxClipboardService;

impl ClipboardService for LinuxClipboardService {
    fn read_text(&self) -> ServiceResult<Option<String>> {
        let Some(bin) = find_in_path("wl-paste") else {
            return Err(ServiceError::Unsupported("wl-paste not installed".into()));
        };
        let out = Command::new(bin)
            .arg("--no-newline")
            .output()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
    }

    fn write_text(&mut self, text: &str) -> ServiceResult<()> {
        use std::io::Write;
        use std::process::Stdio;
        let Some(bin) = find_in_path("wl-copy") else {
            return Err(ServiceError::Unsupported("wl-copy not installed".into()));
        };
        let mut child = Command::new(bin)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| ServiceError::Io(e.to_string()))?;
        }
        let status = child.wait().map_err(|e| ServiceError::Io(e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(ServiceError::Io(format!("wl-copy exited {status}")))
        }
    }
}

pub struct LinuxNetworkService;

impl NetworkService for LinuxNetworkService {
    fn status(&self) -> ServiceResult<NetworkStatus> {
        let Some(bin) = find_in_path("nmcli") else {
            return Err(ServiceError::Unsupported("nmcli not installed".into()));
        };
        let radio = Command::new(&bin)
            .args(["radio", "wifi"])
            .output()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        let dev = Command::new(&bin)
            .args(["-t", "-f", "TYPE,STATE,CONNECTION", "device"])
            .output()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if !dev.status.success() {
            return Err(ServiceError::Io(
                String::from_utf8_lossy(&dev.stderr).trim().to_owned(),
            ));
        }
        Ok(parse_nmcli_status(
            &String::from_utf8_lossy(&radio.stdout),
            &String::from_utf8_lossy(&dev.stdout),
        ))
    }

    fn set_wifi_enabled(&mut self, enabled: bool) -> ServiceResult<()> {
        let Some(bin) = find_in_path("nmcli") else {
            return Err(ServiceError::Unsupported("nmcli not installed".into()));
        };
        let arg = if enabled { "on" } else { "off" };
        let status = Command::new(bin)
            .args(["radio", "wifi", arg])
            .status()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(ServiceError::Io(format!("nmcli exited {status}")))
        }
    }
}

pub fn parse_nmcli_status(radio_out: &str, device_out: &str) -> NetworkStatus {
    let wifi_enabled = radio_out.trim().eq_ignore_ascii_case("enabled");
    let mut connected = false;
    let mut active_connection = None;
    let mut device_count = 0usize;
    for line in device_out.lines().filter(|l| !l.trim().is_empty()) {
        device_count += 1;
        let parts: Vec<&str> = line.splitn(3, ':').collect();
        if parts.len() == 3 && parts[1].starts_with("connected") {
            connected = true;
            if active_connection.is_none() && !parts[2].is_empty() && parts[2] != "--" {
                active_connection = Some(parts[2].to_owned());
            }
        }
    }
    NetworkStatus {
        connected,
        wifi_enabled,
        active_connection,
        device_count,
    }
}

pub struct LinuxBluetoothService;

impl BluetoothService for LinuxBluetoothService {
    fn status(&self) -> ServiceResult<BluetoothStatus> {
        let Some(bin) = find_in_path("bluetoothctl") else {
            return Err(ServiceError::Unsupported(
                "bluetoothctl not installed".into(),
            ));
        };
        let show = Command::new(&bin)
            .arg("show")
            .output()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if !show.status.success() {
            return Err(ServiceError::Io(
                String::from_utf8_lossy(&show.stderr).trim().to_owned(),
            ));
        }
        let paired = Command::new(&bin)
            .args(["devices", "Paired"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        Ok(parse_bluetoothctl_status(
            &String::from_utf8_lossy(&show.stdout),
            &paired,
        ))
    }

    fn set_powered(&mut self, powered: bool) -> ServiceResult<()> {
        let Some(bin) = find_in_path("bluetoothctl") else {
            return Err(ServiceError::Unsupported(
                "bluetoothctl not installed".into(),
            ));
        };
        let arg = if powered { "on" } else { "off" };
        let status = Command::new(bin)
            .args(["power", arg])
            .status()
            .map_err(|e| ServiceError::Io(e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(ServiceError::Io(format!("bluetoothctl exited {status}")))
        }
    }
}

pub fn parse_bluetoothctl_status(show_out: &str, paired_out: &str) -> BluetoothStatus {
    let powered = show_out
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case("Powered: yes"));
    let discovering = show_out
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case("Discovering: yes"));
    let paired_devices = paired_out
        .lines()
        .filter_map(|l| {
            l.strip_prefix("Device ")
                .and_then(|r| r.split_once(' '))
                .map(|(_, name)| name.trim().to_owned())
        })
        .collect();
    BluetoothStatus {
        powered,
        discovering,
        paired_devices,
    }
}

pub struct LinuxPowerService;

impl PowerService for LinuxPowerService {
    fn status(&self) -> ServiceResult<PowerStatus> {
        let base = std::path::Path::new("/sys/class/power_supply");
        if let Ok(rd) = fs::read_dir(base) {
            for entry in rd.flatten() {
                let p = entry.path();
                let kind = fs::read_to_string(p.join("type")).unwrap_or_default();
                if kind.trim().eq_ignore_ascii_case("Battery") {
                    let cap = fs::read_to_string(p.join("capacity"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u8>().ok())
                        .map(|v| v.min(100));
                    let st = fs::read_to_string(p.join("status")).unwrap_or_default();
                    let status = st.trim();
                    let charging = status.eq_ignore_ascii_case("Charging");
                    let on_battery = status.eq_ignore_ascii_case("Discharging");
                    return Ok(PowerStatus {
                        on_battery,
                        percent: cap,
                        charging,
                        supply_name: entry.file_name().to_string_lossy().into_owned(),
                    });
                }
            }
        }
        if let Some(bin) = find_in_path("upower") {
            let out = Command::new(bin)
                .args(["-e"])
                .output()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if out.status.success() {
                if let Some(dev) = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .find(|l| l.contains("battery"))
                {
                    return Ok(PowerStatus {
                        on_battery: true,
                        percent: None,
                        charging: false,
                        supply_name: dev.trim().to_owned(),
                    });
                }
            }
        }
        Err(ServiceError::Unsupported(
            "no accessible battery sysfs or upower device".into(),
        ))
    }
}

pub struct LinuxAudioService;

impl AudioService for LinuxAudioService {
    fn status(&self) -> ServiceResult<AudioStatus> {
        if let Some(bin) = find_in_path("wpctl") {
            let out = Command::new(bin)
                .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
                .output()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if out.status.success() {
                if let Some(st) = parse_wpctl_volume(&String::from_utf8_lossy(&out.stdout)) {
                    return Ok(st);
                }
            }
        }
        if let Some(bin) = find_in_path("pactl") {
            let vol = Command::new(&bin)
                .args(["get-sink-volume", "@DEFAULT_SINK@"])
                .output()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if vol.status.success() {
                let mute = Command::new(&bin)
                    .args(["get-sink-mute", "@DEFAULT_SINK@"])
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                if let Some(st) = parse_pactl_volume(&String::from_utf8_lossy(&vol.stdout), &mute) {
                    return Ok(st);
                }
            }
        }
        Err(ServiceError::Unsupported(
            "no live PipeWire/PulseAudio sink reachable".into(),
        ))
    }

    fn set_volume_pct(&mut self, pct: u8) -> ServiceResult<()> {
        let clamped = pct.min(100);
        if let Some(bin) = find_in_path("wpctl") {
            let val = format!("{:.2}", clamped as f32 / 100.0);
            let status = Command::new(bin)
                .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &val])
                .status()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if status.success() {
                return Ok(());
            }
        }
        if let Some(bin) = find_in_path("pactl") {
            let status = Command::new(bin)
                .args(["set-sink-volume", "@DEFAULT_SINK@", &format!("{clamped}%")])
                .status()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if status.success() {
                return Ok(());
            }
        }
        Err(ServiceError::Unsupported(
            "no audio control backend available".into(),
        ))
    }

    fn set_muted(&mut self, muted: bool) -> ServiceResult<()> {
        if let Some(bin) = find_in_path("wpctl") {
            let arg = if muted { "1" } else { "0" };
            let status = Command::new(bin)
                .args(["set-mute", "@DEFAULT_AUDIO_SINK@", arg])
                .status()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if status.success() {
                return Ok(());
            }
        }
        if let Some(bin) = find_in_path("pactl") {
            let arg = if muted { "1" } else { "0" };
            let status = Command::new(bin)
                .args(["set-sink-mute", "@DEFAULT_SINK@", arg])
                .status()
                .map_err(|e| ServiceError::Io(e.to_string()))?;
            if status.success() {
                return Ok(());
            }
        }
        Err(ServiceError::Unsupported(
            "no audio mute backend available".into(),
        ))
    }
}

pub fn parse_wpctl_volume(out: &str) -> Option<AudioStatus> {
    let muted = out.contains("[MUTED]");
    let val_str = out.split_whitespace().nth(1)?;
    let val = val_str.parse::<f32>().ok()?;
    Some(AudioStatus {
        volume_pct: (val * 100.0).round().clamp(0.0, 100.0) as u8,
        muted,
        default_sink: Some("@DEFAULT_AUDIO_SINK@".into()),
    })
}

pub fn parse_pactl_volume(vol_out: &str, mute_out: &str) -> Option<AudioStatus> {
    let pct_tok = vol_out.split_whitespace().find(|t| t.ends_with('%'))?;
    let pct = pct_tok.trim_end_matches('%').parse::<u16>().ok()?.min(100) as u8;
    let muted = mute_out.to_ascii_lowercase().contains("yes");
    Some(AudioStatus {
        volume_pct: pct,
        muted,
        default_sink: Some("@DEFAULT_SINK@".into()),
    })
}

pub struct LinuxAutostartService;

impl AutostartService for LinuxAutostartService {
    fn list(&self) -> ServiceResult<Vec<AutostartEntry>> {
        let mut dirs = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".config/autostart"));
        }
        dirs.push(PathBuf::from("/etc/xdg/autostart"));
        let mut entries = Vec::new();
        for dir in dirs {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(&p) {
                    if let Some(parsed) = parse_autostart_desktop(&p.to_string_lossy(), &content) {
                        entries.push(parsed);
                    }
                }
            }
        }
        Ok(entries)
    }
}

pub fn parse_autostart_desktop(file: &str, content: &str) -> Option<AutostartEntry> {
    let mut name = None;
    let mut exec = None;
    let mut enabled = true;
    for line in content.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Name=") {
            if name.is_none() {
                name = Some(v.to_owned());
            }
        } else if let Some(v) = t.strip_prefix("Exec=") {
            exec = Some(v.to_owned());
        } else if let Some(v) = t.strip_prefix("Hidden=") {
            if v.eq_ignore_ascii_case("true") {
                enabled = false;
            }
        } else if let Some(v) = t.strip_prefix("X-GNOME-Autostart-enabled=") {
            if v.eq_ignore_ascii_case("false") {
                enabled = false;
            }
        }
    }
    Some(AutostartEntry {
        name: name?,
        exec: exec?,
        desktop_file: file.to_owned(),
        enabled,
    })
}

pub struct LinuxRecentDocsService;

impl RecentDocsService for LinuxRecentDocsService {
    fn list(&self, limit: usize) -> ServiceResult<Vec<RecentDocEntry>> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .ok_or_else(|| ServiceError::Unsupported("XDG_DATA_HOME/HOME unset".into()))?;
        let path = base.join("recently-used.xbel");
        let content = fs::read_to_string(&path).map_err(|e| ServiceError::Io(e.to_string()))?;
        Ok(parse_xbel_recent(&content, limit))
    }
}

pub fn parse_xbel_recent(xml: &str, limit: usize) -> Vec<RecentDocEntry> {
    let mut out = Vec::new();
    for chunk in xml.split("<bookmark ").skip(1) {
        if out.len() >= limit {
            break;
        }
        let Some(href_start) = chunk.find("href=\"") else {
            continue;
        };
        let rest = &chunk[href_start + 6..];
        let Some(href_end) = rest.find('"') else {
            continue;
        };
        let uri = rest[..href_end].to_owned();
        let mime_type = chunk.find("mime:mime-type type=\"").and_then(|pos| {
            let r = &chunk[pos + 21..];
            r.find('"').map(|e| r[..e].to_owned())
        });
        out.push(RecentDocEntry { uri, mime_type });
    }
    out
}

/// Probes live host service availability honestly (no simulated flags).
pub fn probe_service_capabilities() -> ServiceCapabilities {
    let has_dbus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty());
    let has_battery = std::path::Path::new("/sys/class/power_supply")
        .read_dir()
        .ok()
        .is_some_and(|mut rd| {
            rd.any(|e| {
                e.ok()
                    .and_then(|de| fs::read_to_string(de.path().join("type")).ok())
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("Battery"))
            })
        });
    ServiceCapabilities {
        clipboard: find_in_path("wl-copy").is_some() && find_in_path("wl-paste").is_some(),
        file_dialog: find_in_path("zenity").is_some() || find_in_path("kdialog").is_some(),
        notifications: has_dbus && find_in_path("notify-send").is_some(),
        print: find_in_path("lp").is_some() || find_in_path("lpr").is_some(),
        url_opener: find_in_path("xdg-open").is_some(),
        app_launcher: find_in_path("gtk-launch").is_some(),
        network: find_in_path("nmcli").is_some(),
        bluetooth: find_in_path("bluetoothctl").is_some(),
        power: has_battery || find_in_path("upower").is_some(),
        audio: find_in_path("wpctl").is_some() || find_in_path("pactl").is_some(),
        autostart: std::env::var_os("HOME")
            .is_some_and(|h| std::path::Path::new(&h).join(".config/autostart").is_dir())
            || std::path::Path::new("/etc/xdg/autostart").is_dir(),
        recent_docs: std::env::var_os("XDG_DATA_HOME").is_some()
            || std::env::var_os("HOME").is_some(),
        at_spi_bus: at_spi_bus_available(),
    }
}

/// Builds a `ServiceRegistry` wired to verified standard Linux interfaces.
/// Missing optional host tools cleanly report `ServiceError::Unsupported`.
pub fn linux_service_registry() -> ServiceRegistry {
    let mut reg = ServiceRegistry::unsupported();
    reg.clipboard = Box::new(LinuxClipboardService);
    reg.system_info = Box::new(LinuxSystemInfoService);
    reg.url_opener = Box::new(LinuxUrlOpener);
    reg.app_launcher = Box::new(LinuxAppLauncher);
    reg.file_dialog = Box::new(LinuxFileDialogService);
    reg.print = Box::new(LinuxPrintService);
    reg.notifications = Box::new(LinuxNotificationService);
    reg.settings = Box::new(LinuxSettingsService::default());
    reg.network = Box::new(LinuxNetworkService);
    reg.bluetooth = Box::new(LinuxBluetoothService);
    reg.power = Box::new(LinuxPowerService);
    reg.audio = Box::new(LinuxAudioService);
    reg.autostart = Box::new(LinuxAutostartService);
    reg.recent_docs = Box::new(LinuxRecentDocsService);
    #[cfg(feature = "a11y-dbus")]
    {
        reg.notifications = Box::new(crate::a11y_dbus::LinuxDbusNotificationService);
        reg.a11y = Box::new(crate::a11y_dbus::LinuxA11yBridge::new());
        reg.network = Box::new(crate::dbus_services::LinuxDbusNetworkService);
        reg.bluetooth = Box::new(crate::dbus_services::LinuxDbusBluetoothService);
        reg.power = Box::new(crate::dbus_services::LinuxDbusPowerService);
    }
    reg.capabilities = probe_service_capabilities();
    reg
}

pub fn parse_os_release(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        l.strip_prefix("PRETTY_NAME=")
            .map(|r| r.trim().trim_matches('"').to_owned())
    })
}

pub fn parse_cpu_model(text: &str) -> Option<String> {
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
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
        assert_eq!(
            parse_os_release("PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"").as_deref(),
            Some("Debian GNU/Linux 13 (trixie)")
        );
        assert_eq!(
            parse_cpu_model("model name\t: ARMv9").as_deref(),
            Some("ARMv9")
        );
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

    #[test]
    fn parses_network_bluetooth_audio_autostart_and_xbel_fixtures() {
        let net = parse_nmcli_status(
            "enabled\n",
            "wifi:connected:HomeNet\nethernet:unavailable:--\n",
        );
        assert!(net.wifi_enabled && net.connected);
        assert_eq!(net.active_connection.as_deref(), Some("HomeNet"));
        assert_eq!(net.device_count, 2);

        let bt = parse_bluetoothctl_status(
            "Controller XX\n\tPowered: yes\n\tDiscovering: no\n",
            "Device AA:BB Keyboard\nDevice CC:DD Headset\n",
        );
        assert!(bt.powered && !bt.discovering);
        assert_eq!(bt.paired_devices, vec!["Keyboard", "Headset"]);

        let wp = parse_wpctl_volume("Volume: 0.65 [MUTED]\n").unwrap();
        assert_eq!(wp.volume_pct, 65);
        assert!(wp.muted);

        let pa = parse_pactl_volume(
            "Volume: front-left: 42598 /  65% / -11.20 dB\n",
            "Mute: no\n",
        )
        .unwrap();
        assert_eq!(pa.volume_pct, 65);
        assert!(!pa.muted);

        let auto = parse_autostart_desktop(
            "/etc/xdg/autostart/foo.desktop",
            "[Desktop Entry]\nName=Foo\nExec=/usr/bin/foo\nHidden=false\n",
        )
        .unwrap();
        assert_eq!(auto.name, "Foo");
        assert!(auto.enabled);

        let xbel = "<xbel><bookmark href=\"file:///tmp/a.txt\"><info><metadata><mime:mime-type type=\"text/plain\"/></metadata></info></bookmark></xbel>";
        let docs = parse_xbel_recent(xbel, 5);
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].uri, "file:///tmp/a.txt");
        assert_eq!(docs[0].mime_type.as_deref(), Some("text/plain"));

        let _caps = probe_service_capabilities();
    }
}
