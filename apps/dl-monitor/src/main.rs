//! `dl-monitor`: HiDPI Wayland system monitor reading real `/proc` files
//! (`/proc/stat`, `/proc/meminfo`, `/proc/net/dev`, `/proc/uptime`, `/proc/loadavg`,
//! `/proc/<pid>/comm`) and `statvfs("/")`.
//! Degrades gracefully to `N/A` if SELinux blocks a node.

use std::collections::VecDeque;
use std::ffi::CString;
use std::fs;
use std::mem::MaybeUninit;
use std::time::Duration;

use dl_graphics::GpuDiagnosticsReport;
use dl_kit::components::*;
use dl_kit::data::{SortOrder, TableColumn};
use dl_kit::layout::InsetsPx;
use dl_kit::runtime::*;
use dl_kit::sdk::Size;
use dl_platform_linux::services::linux_service_registry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuSample {
    pub total: u64,
    pub idle: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemInfo {
    pub total_kb: u64,
    pub available_kb: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetStats {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskStats {
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcSort {
    Pid,
    Rss,
    Name,
}

impl ProcSort {
    pub fn next(self) -> Self {
        match self {
            Self::Pid => Self::Rss,
            Self::Rss => Self::Name,
            Self::Name => Self::Pid,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Pid => "Sort: PID",
            Self::Rss => "Sort: RAM",
            Self::Name => "Sort: Name",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcEntry {
    pub pid: u32,
    pub comm: String,
    pub rss_kb: u64,
}

#[derive(Clone, Debug, Default)]
pub struct SystemSnapshot {
    pub cpu_pct: Option<u8>,
    pub mem: Option<MemInfo>,
    pub net: Option<NetStats>,
    pub disk: Option<DiskStats>,
    pub loadavg: Option<String>,
    pub uptime_secs: Option<u64>,
    pub top_procs: Vec<ProcEntry>,
}

pub fn parse_vm_rss_kb(status_text: &str) -> u64 {
    for line in status_text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

pub fn sort_procs(procs: &mut [ProcEntry], sort: ProcSort) {
    match sort {
        ProcSort::Pid => procs.sort_by_key(|p| p.pid),
        ProcSort::Rss => {
            procs.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb).then_with(|| a.pid.cmp(&b.pid)))
        }
        ProcSort::Name => procs.sort_by(|a, b| {
            a.comm
                .to_ascii_lowercase()
                .cmp(&b.comm.to_ascii_lowercase())
                .then_with(|| a.pid.cmp(&b.pid))
        }),
    }
}

pub fn parse_cpu_stat(text: &str) -> Option<CpuSample> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse().ok())
        .collect();
    if vals.len() < 4 {
        return None;
    }
    let total: u64 = vals.iter().sum();
    let idle = vals[3].saturating_add(vals.get(4).copied().unwrap_or(0));
    Some(CpuSample { total, idle })
}

pub fn cpu_percent(prev: CpuSample, curr: CpuSample) -> u8 {
    let dt = curr.total.saturating_sub(prev.total);
    let di = curr.idle.saturating_sub(prev.idle);
    if dt == 0 {
        return 0;
    }
    (((dt.saturating_sub(di)) as f64 / dt as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8
}

pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let mut total_kb = None;
    let mut available_kb = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|s| s.parse().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available_kb = rest.split_whitespace().next().and_then(|s| s.parse().ok());
        }
    }
    Some(MemInfo {
        total_kb: total_kb?,
        available_kb: available_kb?,
    })
}

pub fn parse_net_dev(text: &str) -> Option<NetStats> {
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    let mut found = false;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface.is_empty() || iface == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        if cols.len() >= 9 {
            rx_total = rx_total.saturating_add(cols[0]);
            tx_total = tx_total.saturating_add(cols[8]);
            found = true;
        }
    }
    found.then_some(NetStats {
        rx_bytes: rx_total,
        tx_bytes: tx_total,
    })
}

pub fn read_disk_stats(path: &str) -> Option<DiskStats> {
    let c_path = CString::new(path).ok()?;
    let mut buf = MaybeUninit::<libc::statvfs>::zeroed();
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    let st = unsafe { buf.assume_init() };
    let block = if st.f_frsize > 0 {
        st.f_frsize
    } else {
        st.f_bsize
    };
    let total_bytes = st.f_blocks.saturating_mul(block);
    let free_bytes = st.f_bavail.saturating_mul(block);
    (total_bytes > 0).then_some(DiskStats {
        total_bytes,
        free_bytes,
    })
}

pub fn format_bytes_short(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1}G", b / GB)
    } else if b >= MB {
        format!("{:.1}M", b / MB)
    } else if b >= KB {
        format!("{:.0}K", b / KB)
    } else {
        format!("{bytes}B")
    }
}

pub fn sample_system(prev_cpu: &mut Option<CpuSample>) -> SystemSnapshot {
    let curr_cpu = fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| parse_cpu_stat(&s));
    let cpu_pct = match (*prev_cpu, curr_cpu) {
        (Some(p), Some(c)) => Some(cpu_percent(p, c)),
        _ => None,
    };
    *prev_cpu = curr_cpu;

    let mem = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| parse_meminfo(&s));
    let net = fs::read_to_string("/proc/net/dev")
        .ok()
        .and_then(|s| parse_net_dev(&s));
    let disk = read_disk_stats("/");
    let loadavg = fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "));
    let uptime_secs = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.split('.').next()?.parse().ok());

    let mut procs = Vec::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            if let Ok(comm) = fs::read_to_string(entry.path().join("comm")) {
                let rss_kb = fs::read_to_string(entry.path().join("status"))
                    .map(|s| parse_vm_rss_kb(&s))
                    .unwrap_or(0);
                procs.push(ProcEntry {
                    pid,
                    comm: comm.trim().to_owned(),
                    rss_kb,
                });
            }
            if procs.len() >= 128 {
                break;
            }
        }
    }
    sort_procs(&mut procs, ProcSort::Pid);

    SystemSnapshot {
        cpu_pct,
        mem,
        net,
        disk,
        loadavg,
        uptime_secs,
        top_procs: procs,
    }
}

const CMD_CYCLE_SORT: &str = "monitor.cycle_sort";
const CMD_CYCLE_INTERVAL: &str = "monitor.cycle_interval";
const CMD_REFRESH: &str = "view.refresh";
const HISTORY_LEN: usize = 40;
const INTERVAL_CHOICES_MS: [u32; 5] = [500, 1000, 2000, 5000, 0];

fn interval_label(ms: u32) -> &'static str {
    match ms {
        500 => "500ms",
        1000 => "1s",
        2000 => "2s",
        5000 => "5s",
        _ => "Paused",
    }
}

/// Probes read-only GPU descriptor from DRM/KGSL sysfs if accessible.
pub fn probe_gpu_label() -> String {
    if let Ok(rd) = fs::read_dir("/sys/class/drm") {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            if let Ok(vendor) = fs::read_to_string(dev.join("vendor")) {
                let device = fs::read_to_string(dev.join("device")).unwrap_or_default();
                let v = vendor.trim();
                let d = device.trim();
                if !v.is_empty() {
                    return format!("{name} ({v}:{d})");
                }
            }
        }
    }
    if let Ok(model) = fs::read_to_string("/sys/class/kgsl/kgsl-3d0/gpu_model") {
        let m = model.trim();
        if !m.is_empty() {
            return m.to_owned();
        }
    }
    "N/A (restricted)".into()
}

/// Reads the live compositor/host `gpu-diag.json` snapshot using standard runtime env vars.
pub fn read_gpu_diagnostics() -> Option<GpuDiagnosticsReport> {
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("DL_GPU_DIAG_PATH") {
        candidates.push(std::path::PathBuf::from(p));
    }
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR") {
        candidates.push(std::path::PathBuf::from(xdg).join("gpu-diag.json"));
    }
    if let Some(wd) = std::env::var_os("WAYLAND_DISPLAY") {
        let p = std::path::PathBuf::from(wd);
        if p.is_absolute() {
            if let Some(parent) = p.parent() {
                candidates.push(parent.join("gpu-diag.json"));
            }
        }
    }
    for path in candidates {
        if let Ok(text) = fs::read_to_string(&path) {
            let parsed = GpuDiagnosticsReport::from_json_fields(&text);
            if !parsed.active_backend.is_empty() || !parsed.gpu_device.is_empty() {
                return Some(parsed);
            }
        }
    }
    None
}

pub fn format_gpu_diagnostics_summary(
    diag: Option<&GpuDiagnosticsReport>,
    fallback_label: &str,
) -> String {
    let Some(d) = diag else {
        return format!("GPU {fallback_label} · Backend N/A (gpu-diag.json unavailable)");
    };
    let accel = if d.hardware_accelerated { "HW" } else { "SW" };
    let hz = if d.refresh_mhz > 0 {
        format!("{:.0}Hz", d.refresh_mhz as f32 / 1000.0)
    } else {
        "N/A".into()
    };
    let sync = if d.explicit_sync {
        "explicit-sync"
    } else {
        "implicit-sync"
    };
    let fb = d
        .fallback_reason
        .as_deref()
        .map(|s| format!(" · Fallback: {s}"))
        .unwrap_or_default();
    format!(
        "GPU {} ({accel}) · Backend {} · {} · {} · {} · {} · Frames {} (idle {}, drop {}){fb}",
        if d.gpu_device.is_empty() {
            fallback_label
        } else {
            &d.gpu_device
        },
        d.active_backend,
        d.zero_copy_path,
        sync,
        d.presentation_mode,
        hz,
        d.frames_submitted,
        d.frames_skipped_idle,
        d.dropped_frames,
    )
}

fn push_history(buf: &mut VecDeque<u8>, pct: u8) {
    if buf.len() >= HISTORY_LEN {
        buf.pop_front();
    }
    buf.push_back(pct.min(100));
}

struct MonitorNodes {
    cpu_label: NodeId,
    cpu_bar: NodeId,
    cpu_spark: NodeId,
    mem_label: NodeId,
    mem_bar: NodeId,
    mem_spark: NodeId,
    meta_label: NodeId,
    detail_label: NodeId,
    gpu_diag_label: NodeId,
    interval_btn: NodeId,
    sort_btn: NodeId,
    proc_table: NodeId,
}

struct MonitorApp {
    prev_cpu: Option<CpuSample>,
    snap: SystemSnapshot,
    cpu_history: VecDeque<u8>,
    mem_history: VecDeque<u8>,
    gpu_label: String,
    gpu_diag: Option<GpuDiagnosticsReport>,
    interval_idx: usize,
    selected_proc_pid: Option<u32>,
    sort: ProcSort,
    window_id: Option<WindowId>,
    nodes: Option<MonitorNodes>,
    tick_accum_ms: f32,
}

impl MonitorApp {
    fn new() -> Self {
        let mut prev_cpu = None;
        let mut snap = sample_system(&mut prev_cpu);
        let sort = ProcSort::Rss;
        sort_procs(&mut snap.top_procs, sort);
        let mut cpu_history = VecDeque::with_capacity(HISTORY_LEN);
        let mut mem_history = VecDeque::with_capacity(HISTORY_LEN);
        if let Some(c) = snap.cpu_pct {
            push_history(&mut cpu_history, c);
        }
        if let Some(m) = &snap.mem {
            if m.total_kb > 0 {
                let pct = ((m.total_kb.saturating_sub(m.available_kb) as f64 / m.total_kb as f64)
                    * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8;
                push_history(&mut mem_history, pct);
            }
        }
        let selected_proc_pid = snap.top_procs.first().map(|p| p.pid);
        Self {
            prev_cpu,
            snap,
            cpu_history,
            mem_history,
            gpu_label: probe_gpu_label(),
            gpu_diag: read_gpu_diagnostics(),
            interval_idx: 1, // 1s default
            selected_proc_pid,
            sort,
            window_id: None,
            nodes: None,
            tick_accum_ms: 0.0,
        }
    }

    fn refresh_interval_ms(&self) -> u32 {
        INTERVAL_CHOICES_MS[self.interval_idx % INTERVAL_CHOICES_MS.len()]
    }

    fn selected_proc_detail(&self) -> String {
        let found = self
            .selected_proc_pid
            .and_then(|pid| self.snap.top_procs.iter().find(|p| p.pid == pid))
            .or_else(|| self.snap.top_procs.first());
        match found {
            Some(p) => format!(
                "Selected PID {} · {} · RSS {}",
                p.pid,
                p.comm,
                format_bytes_short(p.rss_kb.saturating_mul(1024))
            ),
            None => "No accessible processes".into(),
        }
    }

    fn history_samples(buf: &VecDeque<u8>) -> Vec<f32> {
        buf.iter().map(|&v| v as f32 / 100.0).collect()
    }

    fn cpu_text(&self) -> String {
        self.snap
            .cpu_pct
            .map(|p| format!("CPU Usage   {p}%"))
            .unwrap_or_else(|| "CPU Usage   N/A (restricted)".into())
    }

    fn mem_text_and_frac(&self) -> (String, f32) {
        match &self.snap.mem {
            Some(m) => {
                let used = m.total_kb.saturating_sub(m.available_kb);
                let frac = if m.total_kb == 0 {
                    0.0
                } else {
                    used as f32 / m.total_kb as f32
                };
                (
                    format!("Memory   {} / {} MB", used / 1024, m.total_kb / 1024),
                    frac,
                )
            }
            None => ("Memory   N/A".into(), 0.0),
        }
    }

    fn meta_text(&self) -> String {
        let disk = match self.snap.disk {
            Some(d) => format!(
                "Storage {} / {}",
                format_bytes_short(d.total_bytes.saturating_sub(d.free_bytes)),
                format_bytes_short(d.total_bytes)
            ),
            None => "Storage N/A".into(),
        };
        let net = match self.snap.net {
            Some(n) => format!(
                "RX {} TX {}",
                format_bytes_short(n.rx_bytes),
                format_bytes_short(n.tx_bytes)
            ),
            None => "Net N/A".into(),
        };
        let load = self.snap.loadavg.as_deref().unwrap_or("N/A");
        let up = self
            .snap
            .uptime_secs
            .map(|u| format!("{u}s"))
            .unwrap_or_else(|| "N/A".into());
        format!(
            "{disk}  ·  {net}  ·  GPU {}  ·  Load {load}  ·  Up {up}",
            self.gpu_label
        )
    }

    fn proc_rows(&self) -> Vec<Vec<String>> {
        self.snap
            .top_procs
            .iter()
            .map(|p| {
                vec![
                    p.pid.to_string(),
                    format_bytes_short(p.rss_kb.saturating_mul(1024)),
                    p.comm.clone(),
                ]
            })
            .collect()
    }

    fn refresh(&mut self) {
        self.snap = sample_system(&mut self.prev_cpu);
        self.gpu_diag = read_gpu_diagnostics();
        sort_procs(&mut self.snap.top_procs, self.sort);
        if let Some(c) = self.snap.cpu_pct {
            push_history(&mut self.cpu_history, c);
        }
        if let Some(m) = &self.snap.mem {
            if m.total_kb > 0 {
                let pct = ((m.total_kb.saturating_sub(m.available_kb) as f64 / m.total_kb as f64)
                    * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8;
                push_history(&mut self.mem_history, pct);
            }
        }
    }

    fn sync_ui(&mut self, ctx: &mut AppContext) {
        let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) else {
            return;
        };
        let cpu_t = self.cpu_text();
        let cpu_f = self.snap.cpu_pct.unwrap_or(0) as f32 / 100.0;
        let cpu_hist = Self::history_samples(&self.cpu_history);
        let (mem_t, mem_f) = self.mem_text_and_frac();
        let mem_hist = Self::history_samples(&self.mem_history);
        let meta_t = self.meta_text();
        let gpu_diag_t = format_gpu_diagnostics_summary(self.gpu_diag.as_ref(), &self.gpu_label);
        let detail_t = self.selected_proc_detail();
        let int_l = format!("Refresh: {}", interval_label(self.refresh_interval_ms()));
        let sort_l = self.sort.label().to_owned();
        let rows = self.proc_rows();
        let sort_col = match self.sort {
            ProcSort::Pid => Some((0, SortOrder::Ascending)),
            ProcSort::Rss => Some((1, SortOrder::Descending)),
            ProcSort::Name => Some((2, SortOrder::Ascending)),
        };
        if let Some(win) = ctx.window_mut(wid) {
            win.tree.update::<LabelComponent, _>(
                nodes.cpu_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = cpu_t,
            );
            win.tree.update::<ProgressBarComponent, _>(
                nodes.cpu_bar,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.fraction = cpu_f,
            );
            win.tree.update::<SparklineComponent, _>(
                nodes.cpu_spark,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |s| s.samples = cpu_hist,
            );
            win.tree.update::<LabelComponent, _>(
                nodes.mem_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = mem_t,
            );
            win.tree.update::<ProgressBarComponent, _>(
                nodes.mem_bar,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.fraction = mem_f,
            );
            win.tree.update::<SparklineComponent, _>(
                nodes.mem_spark,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |s| s.samples = mem_hist,
            );
            win.tree.update::<LabelComponent, _>(
                nodes.meta_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = meta_t,
            );
            win.tree.update::<LabelComponent, _>(
                nodes.gpu_diag_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = gpu_diag_t,
            );
            win.tree.update::<LabelComponent, _>(
                nodes.detail_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = detail_t,
            );
            win.tree.update::<ButtonComponent, _>(
                nodes.interval_btn,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.label = int_l,
            );
            win.tree.update::<ButtonComponent, _>(
                nodes.sort_btn,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.label = sort_l,
            );
            win.tree.update::<DataTableComponent, _>(
                nodes.proc_table,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |dt| {
                    dt.rows = rows;
                    dt.sort = sort_col;
                },
            );
            win.mark_dirty();
        }
    }
}

impl Application for MonitorApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        ctx.commands.register_descriptor(
            CommandDescriptor::new(CMD_CYCLE_SORT, "Cycle Process Sort").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new(CMD_CYCLE_INTERVAL, "Cycle Refresh Interval").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new(CMD_REFRESH, "Refresh Metrics")
                .category("View")
                .shortcut(Shortcut::ctrl(keycode::KEY_R, "R")),
        );
        ctx.menu_bar = MenuBarModel::new().add_menu(
            MenuModel::new("View")
                .push(MenuNode::action(CMD_REFRESH))
                .push(MenuNode::action(CMD_CYCLE_INTERVAL))
                .push(MenuNode::action(CMD_CYCLE_SORT)),
        );

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.monitor".into(),
            title: "System Monitor".into(),
            initial_size: Size::new(620, 560),
            min_size: Size::new(360, 320),
            restore_key: Some("monitor-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);

        let cpu_t = self.cpu_text();
        let cpu_f = self.snap.cpu_pct.unwrap_or(0) as f32 / 100.0;
        let cpu_hist = Self::history_samples(&self.cpu_history);
        let (mem_t, mem_f) = self.mem_text_and_frac();
        let mem_hist = Self::history_samples(&self.mem_history);
        let meta_t = self.meta_text();
        let detail_t = self.selected_proc_detail();
        let int_label = format!("Refresh: {}", interval_label(self.refresh_interval_ms()));
        let rows = self.proc_rows();
        let sort_label = self.sort.label().to_owned();
        let success_color = ctx.environment.resolved_theme().colors.status.success;

        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(10).padding(InsetsPx::all(16)));
            let hdr = win.tree.insert(
                StackComponent::row(8)
                    .align(MainAlign::SpaceBetween, CrossAlign::Center)
                    .specs(vec![
                        LengthSpec::Grow(1.0),
                        LengthSpec::Hug,
                        LengthSpec::Hug,
                    ]),
            );
            let title = win
                .tree
                .insert(LabelComponent::heading("System Monitor", 18.0));
            let interval_btn = win
                .tree
                .insert(ButtonComponent::new(int_label).command(CMD_CYCLE_INTERVAL));
            let sort_btn = win
                .tree
                .insert(ButtonComponent::new(sort_label).command(CMD_CYCLE_SORT));
            win.tree.add_child(hdr, title);
            win.tree.add_child(hdr, interval_btn);
            win.tree.add_child(hdr, sort_btn);

            let cpu_card = win.tree.insert(GlassCard::new());
            let cpu_stack = win.tree.insert(StackComponent::column(6));
            let cpu_label = win.tree.insert(LabelComponent::new(cpu_t));
            let cpu_bar = win
                .tree
                .insert(ProgressBarComponent::new("CPU Usage", cpu_f));
            let cpu_spark = win
                .tree
                .insert(SparklineComponent::new("CPU History", cpu_hist));
            win.tree.add_child(cpu_stack, cpu_label);
            win.tree.add_child(cpu_stack, cpu_bar);
            win.tree.add_child(cpu_stack, cpu_spark);
            win.tree.add_child(cpu_card, cpu_stack);

            let mem_card = win.tree.insert(GlassCard::new());
            let mem_stack = win.tree.insert(StackComponent::column(6));
            let mem_label = win.tree.insert(LabelComponent::new(mem_t));
            let mut mem_bar_comp = ProgressBarComponent::new("Memory Usage", mem_f);
            mem_bar_comp.color = Some(success_color);
            let mem_bar = win.tree.insert(mem_bar_comp);
            let mut mem_spark_comp = SparklineComponent::new("Memory History", mem_hist);
            mem_spark_comp.color = Some(success_color);
            let mem_spark = win.tree.insert(mem_spark_comp);
            win.tree.add_child(mem_stack, mem_label);
            win.tree.add_child(mem_stack, mem_bar);
            win.tree.add_child(mem_stack, mem_spark);
            win.tree.add_child(mem_card, mem_stack);

            let meta_label = win.tree.insert(LabelComponent::muted(meta_t));
            let gpu_card = win.tree.insert(GlassCard::new());
            let gpu_diag_label =
                win.tree
                    .insert(LabelComponent::muted(format_gpu_diagnostics_summary(
                        self.gpu_diag.as_ref(),
                        &self.gpu_label,
                    )));
            win.tree.add_child(gpu_card, gpu_diag_label);
            let detail_label = win.tree.insert(LabelComponent::new(detail_t));

            let proc_card = win.tree.insert_with_style(
                GlassCard::new(),
                LayoutStyle {
                    height: LengthSpec::Grow(1.0),
                    ..LayoutStyle::default()
                },
                None,
            );
            let proc_table = win.tree.insert_with_style(
                DataTableComponent {
                    columns: vec![
                        TableColumn {
                            title: "PID".into(),
                            width_px: 72,
                        },
                        TableColumn {
                            title: "RAM".into(),
                            width_px: 92,
                        },
                        TableColumn {
                            title: "Process".into(),
                            width_px: 260,
                        },
                    ],
                    rows,
                    sort: Some((1, SortOrder::Descending)),
                    selection: Default::default(),
                    on_sort: None,
                },
                LayoutStyle {
                    height: LengthSpec::Grow(1.0),
                    ..LayoutStyle::default()
                },
                None,
            );
            win.tree.add_child(proc_card, proc_table);

            win.tree.add_child(root, hdr);
            win.tree.add_child(root, cpu_card);
            win.tree.add_child(root, mem_card);
            win.tree.add_child(root, meta_label);
            win.tree.add_child(root, gpu_card);
            win.tree.add_child(root, detail_label);
            win.tree.add_child(root, proc_card);
            win.set_root(root);

            self.nodes = Some(MonitorNodes {
                cpu_label,
                cpu_bar,
                cpu_spark,
                mem_label,
                mem_bar,
                mem_spark,
                meta_label,
                detail_label,
                gpu_diag_label,
                interval_btn,
                sort_btn,
                proc_table,
            });
        }
    }

    fn on_tick(&mut self, ctx: &mut AppContext, dt_ms: f32) -> bool {
        let interval = self.refresh_interval_ms();
        if interval == 0 {
            return false;
        }
        self.tick_accum_ms += dt_ms;
        if self.tick_accum_ms >= interval as f32 {
            self.tick_accum_ms = 0.0;
            self.refresh();
            self.sync_ui(ctx);
            return true;
        }
        false
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, command: &CommandId) -> bool {
        match command.as_str() {
            CMD_CYCLE_SORT => {
                self.sort = self.sort.next();
                sort_procs(&mut self.snap.top_procs, self.sort);
                self.selected_proc_pid = self.snap.top_procs.first().map(|p| p.pid);
                self.sync_ui(ctx);
                true
            }
            CMD_CYCLE_INTERVAL => {
                self.interval_idx = (self.interval_idx + 1) % INTERVAL_CHOICES_MS.len();
                self.tick_accum_ms = 0.0;
                self.sync_ui(ctx);
                true
            }
            CMD_REFRESH => {
                self.refresh();
                self.sync_ui(ctx);
                true
            }
            _ => false,
        }
    }
}

fn main() {
    let runtime = AppRuntime::new(
        MonitorApp::new(),
        AppConfig {
            app_id: "org.dl.monitor".into(),
            name: "System Monitor".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        linux_service_registry(),
    );
    if let Err(err) = dl_kit::run_application(runtime, Some(Duration::from_secs(1))) {
        eprintln!("dl-monitor: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_and_meminfo() {
        let s1 = parse_cpu_stat("cpu  100 0 50 850 0 0 0 0\n").unwrap();
        let s2 = parse_cpu_stat("cpu  150 0 100 950 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent(s1, s2), 50);

        let mem = parse_meminfo("MemTotal:       16000000 kB\nMemFree:        4000000 kB\nMemAvailable:   10000000 kB\n").unwrap();
        assert_eq!(mem.total_kb, 16_000_000);
        assert_eq!(mem.available_kb, 10_000_000);
    }

    #[test]
    fn parses_proc_net_dev_skipping_loopback_and_formats_bytes() {
        let sample = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 999999       10    0    0    0     0          0         0   888888       10    0    0    0     0       0          0
 wlan0:   2048       12    0    0    0     0          0         0     4096       18    0    0    0     0       0          0
  eth0:   1024        5    0    0    0     0          0         0      512        3    0    0    0     0       0          0
";
        let net = parse_net_dev(sample).unwrap();
        assert_eq!(net.rx_bytes, 3072);
        assert_eq!(net.tx_bytes, 4608);
        assert_eq!(format_bytes_short(512), "512B");
        assert_eq!(format_bytes_short(2048), "2K");
        assert_eq!(format_bytes_short(5 * 1024 * 1024), "5.0M");
        assert_eq!(format_bytes_short(3 * 1024 * 1024 * 1024), "3.0G");
        assert!(read_disk_stats("/")
            .map(|d| d.total_bytes > 0)
            .unwrap_or(true));
    }

    #[test]
    fn parses_vm_rss_and_sorts_processes() {
        assert_eq!(parse_vm_rss_kb("Name:\tsh\nVmRSS:\t   12345 kB\n"), 12_345);
        assert_eq!(parse_vm_rss_kb("Name:\tkthread\n"), 0);
        let mut procs = vec![
            ProcEntry {
                pid: 20,
                comm: "zeta".into(),
                rss_kb: 100,
            },
            ProcEntry {
                pid: 5,
                comm: "alpha".into(),
                rss_kb: 4000,
            },
            ProcEntry {
                pid: 12,
                comm: "beta".into(),
                rss_kb: 800,
            },
        ];
        sort_procs(&mut procs, ProcSort::Rss);
        assert_eq!(procs[0].pid, 5);
        sort_procs(&mut procs, ProcSort::Name);
        assert_eq!(procs[0].comm, "alpha");
        sort_procs(&mut procs, ProcSort::Pid);
        assert_eq!(procs[0].pid, 5);
        assert_eq!(procs[2].pid, 20);
    }

    #[test]
    fn history_ring_buffer_bounds_and_clamps_percentages() {
        let mut h = VecDeque::new();
        for i in 0..(HISTORY_LEN + 5) {
            push_history(&mut h, (i as u8).saturating_add(90));
        }
        assert_eq!(h.len(), HISTORY_LEN);
        assert_eq!(*h.back().unwrap(), 100);
        let mut h_test = TestHarness::new(MonitorApp::new(), Size::new(620, 560));
        let wid = h_test.runtime.ctx.active_window().unwrap();
        assert_eq!(h_test.runtime.app.refresh_interval_ms(), 1000);
        assert!(h_test.runtime.app.on_command(
            &mut h_test.runtime.ctx,
            wid,
            &CommandId::new(CMD_CYCLE_INTERVAL)
        ));
        assert_eq!(h_test.runtime.app.refresh_interval_ms(), 2000);
        assert!(!probe_gpu_label().is_empty());
        let missing = format_gpu_diagnostics_summary(None, "Adreno");
        assert!(missing.contains("N/A"));
        let rep = GpuDiagnosticsReport {
            active_backend: "native-linux".into(),
            gpu_device: "TestGPU".into(),
            hardware_accelerated: true,
            explicit_sync: true,
            presentation_mode: "drm-atomic-kms".into(),
            zero_copy_path: "gpu-import-no-cpu-copy".into(),
            refresh_mhz: 120_000,
            frames_submitted: 42,
            ..Default::default()
        };
        let summary = format_gpu_diagnostics_summary(Some(&rep), "fallback");
        assert!(summary.contains("TestGPU (HW)"));
        assert!(summary.contains("native-linux"));
        assert!(summary.contains("120Hz"));
        assert!(!h_test.render().is_empty());
    }
}
