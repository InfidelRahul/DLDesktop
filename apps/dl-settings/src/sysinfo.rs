// SPDX-License-Identifier: MIT OR Apache-2.0
//! Modular, bounded, non-blocking, fixture-testable runtime system, hardware,
//! graphics, display, storage, and desktop-session information provider.
//!
//! Security rules:
//! - Never executes as root or uses shell interpolation.
//! - Uses native Linux files (`/etc/os-release`, `/proc/*`, `/sys/*`) and
//!   bounded `df -Pk` (fixed args only) for mount space discovery.
//! - Never fabricates missing hardware values: unavailable fields report
//!   `"Unavailable"` honestly.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use dl_kit::sdk::services::SystemInfoSnapshot;

pub const PROJECT_NAME: &str = "DLDesktop";
pub const APP_NAME: &str = "DL Settings";
pub const PRODUCT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/InfidelRahul/DLDesktop";
pub const MAINTAINER: &str = "InfidelRahul";
pub const LICENSE_EXPR: &str = "MIT OR Apache-2.0";
pub const PRODUCT_DESCRIPTION: &str = "DLDesktop is an original, Rust-based Linux desktop environment built around a Wayland architecture, a touch-friendly desktop workspace, and the Horizon Luminous Glass design language.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CpuInfo {
    pub model: String,
    pub vendor: String,
    pub arch: String,
    pub physical_cores: Option<usize>,
    pub logical_processors: usize,
    pub freq_mhz: Option<u32>,
    pub features_summary: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryInfo {
    pub total_mib: u64,
    pub available_mib: Option<u64>,
    pub used_mib: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphicsInfo {
    pub installed_devices: Vec<String>,
    pub active_renderer: String,
    pub active_driver: String,
    pub active_api: String,
    pub hw_accel: String,
    pub backend: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageEntry {
    pub mount_point: String,
    pub filesystem: String,
    pub total_gib_tenths: u64,
    pub available_gib_tenths: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionInfo {
    pub desktop_env: String,
    pub session_type: String,
    pub wayland_display: String,
    pub compositor: String,
    pub protocol: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullSystemReport {
    pub os_name: String,
    pub kernel: String,
    pub cpu: CpuInfo,
    pub memory: MemoryInfo,
    pub graphics: GraphicsInfo,
    pub storage: Vec<StorageEntry>,
    pub session: SessionInfo,
    pub display_summary: String,
    pub scale_summary: String,
}

impl FullSystemReport {
    /// Collects live runtime machine information safely without blocking on
    /// unreachable daemons or exposing sensitive device serial numbers.
    pub fn collect(
        base: &SystemInfoSnapshot,
        display_summary: String,
        scale_summary: String,
    ) -> Self {
        let os_name = if !base.os_name.is_empty() && base.os_name != "Linux" {
            base.os_name.clone()
        } else {
            read_bounded("/etc/os-release")
                .and_then(|s| parse_os_pretty_name(&s))
                .unwrap_or_else(|| "Linux".into())
        };
        let kernel = if !base.kernel.is_empty() && base.kernel != "unknown" {
            base.kernel.clone()
        } else {
            read_bounded("/proc/sys/kernel/osrelease")
                .map(|s| s.trim().to_owned())
                .unwrap_or_else(|| "Unavailable".into())
        };
        let cpu = read_bounded("/proc/cpuinfo")
            .map(|s| {
                let mut info = parse_cpuinfo(&s, std::env::consts::ARCH);
                if info.freq_mhz.is_none() {
                    info.freq_mhz =
                        read_bounded("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
                            .and_then(|k| k.trim().parse::<u64>().ok())
                            .map(|khz| (khz / 1000) as u32);
                }
                info
            })
            .unwrap_or_else(|| CpuInfo {
                model: if base.cpu_model.is_empty() {
                    "Unavailable".into()
                } else {
                    base.cpu_model.clone()
                },
                vendor: "Unavailable".into(),
                arch: std::env::consts::ARCH.into(),
                physical_cores: None,
                logical_processors: std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(0),
                freq_mhz: None,
                features_summary: String::new(),
            });
        let memory = read_bounded("/proc/meminfo")
            .map(|s| parse_meminfo(&s))
            .unwrap_or_else(|| MemoryInfo {
                total_mib: base.mem_total_mib,
                available_mib: None,
                used_mib: None,
            });
        let graphics = collect_graphics_info();
        let storage = collect_storage_entries();
        let session = collect_session_info(&graphics);
        Self {
            os_name,
            kernel,
            cpu,
            memory,
            graphics,
            storage,
            session,
            display_summary,
            scale_summary,
        }
    }

    pub fn hardware_summary_lines(&self) -> String {
        let cores = match self.cpu.physical_cores {
            Some(pc) => format!("{pc} cores / {} logical", self.cpu.logical_processors),
            None if self.cpu.logical_processors > 0 => {
                format!(
                    "{} logical (physical count unavailable)",
                    self.cpu.logical_processors
                )
            }
            None => "Unavailable".into(),
        };
        let freq = self
            .cpu
            .freq_mhz
            .map(|m| format!(" · {m} MHz"))
            .unwrap_or_default();
        let mem = match (self.memory.used_mib, self.memory.available_mib) {
            (Some(u), Some(a)) if self.memory.total_mib > 0 => format!(
                "{} / {} MiB used ({} MiB available)",
                u, self.memory.total_mib, a
            ),
            _ if self.memory.total_mib > 0 => format!("{} MiB total", self.memory.total_mib),
            _ => "Unavailable".into(),
        };
        let storage = if let Some(root) = self.storage.first() {
            format!(
                "{} ({} free of {} GiB)",
                root.mount_point,
                format_tenths_gib(root.available_gib_tenths),
                format_tenths_gib(root.total_gib_tenths)
            )
        } else {
            "Unavailable".into()
        };
        format!(
            "OS: {} (Kernel {})\nProcessor: {} ({})\nTopology: {}{}\nMemory: {}\nDisplay: {} · {}\nStorage: {}",
            self.os_name,
            self.kernel,
            self.cpu.model,
            self.cpu.arch,
            cores,
            freq,
            mem,
            self.display_summary,
            self.scale_summary,
            storage
        )
    }

    pub fn graphics_session_lines(&self) -> String {
        let installed = if self.graphics.installed_devices.is_empty() {
            "Unavailable".into()
        } else {
            self.graphics.installed_devices.join(", ")
        };
        format!(
            "Session: {} ({} · {})\nCompositor: {}\nActive Renderer: {}\nDriver / API: {} · {}\nHW Acceleration: {}\nBackend: {}\nInstalled GPU(s): {}",
            self.session.desktop_env,
            self.session.session_type,
            self.session.wayland_display,
            self.session.compositor,
            self.graphics.active_renderer,
            self.graphics.active_driver,
            self.graphics.active_api,
            self.graphics.hw_accel,
            self.graphics.backend,
            installed
        )
    }

    pub fn advanced_details_lines(&self) -> String {
        let mut lines = vec![
            format!("Product: {PROJECT_NAME} / {APP_NAME} v{PRODUCT_VERSION}"),
            format!("Repository: {REPO_URL}"),
            format!("Maintainer: {MAINTAINER} · License: {LICENSE_EXPR}"),
            format!("CPU Vendor: {}", self.cpu.vendor),
            format!("Protocol: {}", self.session.protocol),
        ];
        if !self.cpu.features_summary.is_empty() {
            lines.push(format!("CPU Features: {}", self.cpu.features_summary));
        }
        for s in &self.storage {
            lines.push(format!(
                "Mount {} ({}): {} free / {} GiB",
                s.mount_point,
                s.filesystem,
                format_tenths_gib(s.available_gib_tenths),
                format_tenths_gib(s.total_gib_tenths)
            ));
        }
        lines.join("\n")
    }

    pub fn to_copyable_text(&self) -> String {
        format!(
            "{PROJECT_NAME} v{PRODUCT_VERSION} ({})\nRepository: {REPO_URL}\nLicense: {LICENSE_EXPR}\n\n{}\n\n{}\n\n{}",
            self.cpu.arch,
            self.hardware_summary_lines(),
            self.graphics_session_lines(),
            self.advanced_details_lines()
        )
    }
}

fn format_tenths_gib(t: u64) -> String {
    format!("{}.{}", t / 10, t % 10)
}

fn read_bounded(path: impl AsRef<Path>) -> Option<String> {
    let data = fs::read(path).ok()?;
    let slice = &data[..data.len().min(256 * 1024)];
    Some(String::from_utf8_lossy(slice).into_owned())
}

pub fn parse_os_pretty_name(text: &str) -> Option<String> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
            let v = rest.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_owned());
            }
        }
    }
    None
}

/// Parses `/proc/cpuinfo` strictly distinguishing distinct `(physical id, core id)`
/// physical cores from logical processor entries.
pub fn parse_cpuinfo(text: &str, arch: &str) -> CpuInfo {
    let mut model = String::new();
    let mut vendor = String::new();
    let mut freq_mhz: Option<u32> = None;
    let mut features = String::new();
    let mut logical = 0usize;
    let mut cur_phys: Option<u32> = None;
    let mut cur_core: Option<u32> = None;
    let mut phys_pairs: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut saw_any_core_id = false;

    for raw in text.lines().chain(std::iter::once("")) {
        let line = raw.trim();
        if line.is_empty() {
            if let (Some(p), Some(c)) = (cur_phys, cur_core) {
                phys_pairs.insert((p, c));
                saw_any_core_id = true;
            }
            cur_phys = None;
            cur_core = None;
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "processor" => logical += 1,
            "model name" | "Model Name" | "Hardware" | "Processor" if model.is_empty() => {
                if !val.is_empty() {
                    model = val.to_owned();
                }
            }
            "vendor_id" | "CPU implementer" if vendor.is_empty() => {
                if !val.is_empty() {
                    vendor = val.to_owned();
                }
            }
            "physical id" => cur_phys = val.parse::<u32>().ok(),
            "core id" => cur_core = val.parse::<u32>().ok(),
            "cpu MHz" if freq_mhz.is_none() => {
                freq_mhz = val.parse::<f64>().ok().map(|f| f.round() as u32);
            }
            "flags" | "Features" if features.is_empty() => {
                features = val
                    .split_whitespace()
                    .take(12)
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            _ => {}
        }
    }

    if model.is_empty() {
        model = arch.to_owned();
    }
    if vendor.is_empty() {
        vendor = "Unavailable".into();
    }
    CpuInfo {
        model,
        vendor,
        arch: arch.to_owned(),
        physical_cores: (saw_any_core_id && !phys_pairs.is_empty()).then_some(phys_pairs.len()),
        logical_processors: logical,
        freq_mhz,
        features_summary: features,
    }
}

pub fn parse_meminfo(text: &str) -> MemoryInfo {
    let mut total_kib = 0u64;
    let mut avail_kib: Option<u64> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kib = rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kib = rest.split_whitespace().next().and_then(|n| n.parse().ok());
        }
    }
    let total_mib = total_kib / 1024;
    let available_mib = avail_kib.map(|a| a / 1024);
    let used_mib = available_mib.map(|a| total_mib.saturating_sub(a));
    MemoryInfo {
        total_mib,
        available_mib,
        used_mib,
    }
}

/// Parses `gpu-diag.json` written atomically by `dl-compositor` to discover the
/// **active** renderer/driver/API instead of assuming the first GPU renders the desktop.
pub fn parse_gpu_diag_json(json: &str) -> GraphicsInfo {
    fn grab_str(json: &str, key: &str) -> Option<String> {
        let needle = format!("\"{key}\":\"");
        let start = json.find(&needle)? + needle.len();
        let rest = &json[start..];
        let end = rest.find('"')?;
        let val = rest[..end].trim();
        (!val.is_empty()).then(|| val.to_owned())
    }
    fn grab_bool(json: &str, key: &str) -> Option<bool> {
        let needle = format!("\"{key}\":");
        let start = json.find(&needle)? + needle.len();
        let rest = json[start..].trim_start();
        if rest.starts_with("true") {
            Some(true)
        } else if rest.starts_with("false") {
            Some(false)
        } else {
            None
        }
    }
    GraphicsInfo {
        installed_devices: Vec::new(),
        active_renderer: grab_str(json, "renderer").unwrap_or_else(|| "Unavailable".into()),
        active_driver: grab_str(json, "vendor").unwrap_or_else(|| "Unavailable".into()),
        active_api: grab_str(json, "api")
            .or_else(|| grab_str(json, "version"))
            .unwrap_or_else(|| "Unavailable".into()),
        hw_accel: match grab_bool(json, "hardware_acceleration") {
            Some(true) => "Enabled".into(),
            Some(false) => "Software fallback".into(),
            None => "Unavailable".into(),
        },
        backend: grab_str(json, "backend").unwrap_or_else(|| "Unavailable".into()),
    }
}

fn collect_graphics_info() -> GraphicsInfo {
    let mut info = GraphicsInfo {
        installed_devices: Vec::new(),
        active_renderer: "Unavailable".into(),
        active_driver: "Unavailable".into(),
        active_api: "Unavailable".into(),
        hw_accel: "Unavailable".into(),
        backend: "Unavailable".into(),
    };
    // 1. Live active compositor diagnostics (`$XDG_RUNTIME_DIR/gpu-diag.json`).
    let mut diag_paths: Vec<PathBuf> = Vec::new();
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
        diag_paths.push(PathBuf::from(rt).join("gpu-diag.json"));
    }
    if let Some(bd) = std::env::var_os("DL_DISPLAY_BRIDGE_DIR") {
        diag_paths.push(PathBuf::from(bd).join("gpu-diag.json"));
    }
    for p in diag_paths {
        if let Some(text) = read_bounded(&p) {
            info = parse_gpu_diag_json(&text);
            break;
        }
    }
    // 2. Installed GPUs discovered independently from DRM / KGSL sysfs.
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            let driver = fs::read_to_string(dev.join("uevent"))
                .ok()
                .and_then(|u| {
                    u.lines()
                        .find_map(|l| l.strip_prefix("DRIVER=").map(str::to_owned))
                })
                .unwrap_or_else(|| "drm".into());
            let vendor = fs::read_to_string(dev.join("vendor"))
                .ok()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default();
            let device = fs::read_to_string(dev.join("device"))
                .ok()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default();
            let label = if !vendor.is_empty() && !device.is_empty() {
                format!("{name} ({driver} {vendor}:{device})")
            } else {
                format!("{name} ({driver})")
            };
            info.installed_devices.push(label);
        }
    }
    if let Some(kgsl) = read_bounded("/sys/class/kgsl/kgsl-3d0/gpu_model") {
        let trimmed = kgsl.trim();
        if !trimmed.is_empty() {
            info.installed_devices.push(trimmed.to_owned());
        }
    }
    info
}

fn collect_storage_entries() -> Vec<StorageEntry> {
    // Fixed-arg `df -Pk` invocation (zero shell interpolation, bounded output).
    let Ok(out) = Command::new("df").args(["-Pk"]).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_df_pk(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_df_pk(text: &str) -> Vec<StorageEntry> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let fs_name = cols[0];
        let mount = cols[5];
        if mount.starts_with("/proc")
            || mount.starts_with("/sys")
            || mount.starts_with("/dev")
            || fs_name == "tmpfs"
            || fs_name == "devtmpfs"
        {
            continue;
        }
        let Ok(total_kib) = cols[1].parse::<u64>() else {
            continue;
        };
        let Ok(avail_kib) = cols[3].parse::<u64>() else {
            continue;
        };
        if total_kib == 0 {
            continue;
        }
        let to_tenths_gib = |kib: u64| (kib * 10) / (1024 * 1024);
        out.push(StorageEntry {
            mount_point: mount.to_owned(),
            filesystem: fs_name.to_owned(),
            total_gib_tenths: to_tenths_gib(total_kib),
            available_gib_tenths: to_tenths_gib(avail_kib),
        });
        if out.len() >= 6 {
            break;
        }
    }
    out
}

fn collect_session_info(gfx: &GraphicsInfo) -> SessionInfo {
    let desktop_env = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| PROJECT_NAME.into());
    let wayland_display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Unavailable".into());
    let session_type = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if wayland_display != "Unavailable" {
                "wayland".into()
            } else {
                "Unavailable".into()
            }
        });
    let compositor = if gfx.backend != "Unavailable" {
        format!("dl-compositor (Smithay · {})", gfx.backend)
    } else if wayland_display != "Unavailable" {
        "Wayland compositor (version unavailable)".into()
    } else {
        "Unavailable".into()
    };
    SessionInfo {
        desktop_env,
        session_type,
        wayland_display,
        compositor,
        protocol: "xdg-shell · xdg-decoration · wp-fractional-scale-v1".into(),
    }
}
