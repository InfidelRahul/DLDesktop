//! `dl-monitor`: HiDPI Wayland system monitor reading real `/proc` files
//! (`/proc/stat`, `/proc/meminfo`, `/proc/net/dev`, `/proc/uptime`, `/proc/loadavg`,
//! `/proc/<pid>/comm`) and `statvfs("/")`.
//! Degrades gracefully to `N/A` if SELinux blocks a node.

use std::collections::VecDeque;
use std::ffi::CString;
use std::fs;
use std::mem::MaybeUninit;
use std::time::Duration;

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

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
        ProcSort::Rss => procs.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb).then_with(|| a.pid.cmp(&b.pid))),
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
    let vals: Vec<u64> = line.split_whitespace().skip(1).filter_map(|s| s.parse().ok()).collect();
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
    found.then_some(NetStats { rx_bytes: rx_total, tx_bytes: tx_total })
}

pub fn read_disk_stats(path: &str) -> Option<DiskStats> {
    let c_path = CString::new(path).ok()?;
    let mut buf = MaybeUninit::<libc::statvfs>::zeroed();
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    let st = unsafe { buf.assume_init() };
    let block = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
    let total_bytes = (st.f_blocks as u64).saturating_mul(block);
    let free_bytes = (st.f_bavail as u64).saturating_mul(block);
    (total_bytes > 0).then_some(DiskStats { total_bytes, free_bytes })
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
    let curr_cpu = fs::read_to_string("/proc/stat").ok().and_then(|s| parse_cpu_stat(&s));
    let cpu_pct = match (*prev_cpu, curr_cpu) {
        (Some(p), Some(c)) => Some(cpu_percent(p, c)),
        _ => None,
    };
    *prev_cpu = curr_cpu;

    let mem = fs::read_to_string("/proc/meminfo").ok().and_then(|s| parse_meminfo(&s));
    let net = fs::read_to_string("/proc/net/dev").ok().and_then(|s| parse_net_dev(&s));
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

    SystemSnapshot { cpu_pct, mem, net, disk, loadavg, uptime_secs, top_procs: procs }
}

#[inline]
fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

const HISTORY_LEN: usize = 40;

fn push_history(buf: &mut VecDeque<u8>, pct: u8) {
    if buf.len() >= HISTORY_LEN {
        buf.pop_front();
    }
    buf.push_back(pct.min(100));
}

fn draw_sparkline(canvas: &mut Canvas, rect: Rect, samples: &VecDeque<u8>, color: ColorRgba, s: i32) {
    if samples.is_empty() || rect.width < 20 || rect.height < 8 {
        return;
    }
    let slots = HISTORY_LEN.max(1) as f32;
    let bw = ((rect.width as f32 / slots).floor() as u32).max(1);
    let start_x = rect.right() - (samples.len() as u32 * bw) as i32;
    for (i, &pct) in samples.iter().enumerate() {
        let bh = ((rect.height as f32 * (pct as f32 / 100.0)).round() as u32).max(1);
        let x = start_x + (i as u32 * bw) as i32;
        let y = rect.bottom() - bh as i32;
        let bar_w = bw.saturating_sub(1).max(1);
        canvas.fill_rect(sr(Rect::new(x, y, bar_w, bh), s), color);
    }
}

struct MonitorApp {
    prev_cpu: Option<CpuSample>,
    snap: SystemSnapshot,
    cpu_history: VecDeque<u8>,
    mem_history: VecDeque<u8>,
    sort: ProcSort,
    sort_btn_rect: Rect,
    tokens: DesignTokens,
    scale: i32,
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
                let pct = ((m.total_kb.saturating_sub(m.available_kb) as f64 / m.total_kb as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8;
                push_history(&mut mem_history, pct);
            }
        }
        Self {
            prev_cpu,
            snap,
            cpu_history,
            mem_history,
            sort,
            sort_btn_rect: Rect::new(0, 0, 0, 0),
            tokens: DesignTokens::for_mode(ThemeMode::Dark),
            scale: 1,
        }
    }
}

impl WaylandApp for MonitorApp {
    fn app_id(&self) -> &str {
        "org.dl.monitor"
    }

    fn title(&self) -> &str {
        "System Monitor"
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4);
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::Tick => {
                self.snap = sample_system(&mut self.prev_cpu);
                sort_procs(&mut self.snap.top_procs, self.sort);
                if let Some(c) = self.snap.cpu_pct {
                    push_history(&mut self.cpu_history, c);
                }
                if let Some(m) = &self.snap.mem {
                    if m.total_kb > 0 {
                        let pct = ((m.total_kb.saturating_sub(m.available_kb) as f64 / m.total_kb as f64) * 100.0)
                            .round()
                            .clamp(0.0, 100.0) as u8;
                        push_history(&mut self.mem_history, pct);
                    }
                }
                true
            }
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                if self.sort_btn_rect.contains(dl_core::Point { x, y }) {
                    self.sort = self.sort.next();
                    sort_procs(&mut self.snap.top_procs, self.sort);
                    return true;
                }
                false
            }
            AppEvent::Resize { .. } => true,
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let t = self.tokens;
        let w = (canvas.width() as i32 / s).max(1) as u32;
        let h = (canvas.height() as i32 / s).max(1) as u32;
        let sans = FontAtlas::for_face(FontFace::Sans);
        let bold = FontAtlas::for_face(FontFace::SansBold);
        let card_bg = ColorRgba::rgb(31, 34, 46);
        let card_border = Some(t.border_subtle);

        canvas.clear(ColorRgba::rgb(20, 22, 30));
        canvas.fill_rect(sr(Rect::new(0, 0, w, 44), s), ColorRgba::rgb(28, 30, 40));
        canvas.fill_rect(sr(Rect::new(0, 43, w, 1), s), t.border_subtle);
        dl_kit::draw_bootstrap_compat(canvas, sr(Rect::new(14, 14, 16, 16), s), BootstrapIcon::Activity, t.accent);
        let hy = bold.centered_text_y(0, 44 * s as u32, 13.5 * sf);
        canvas.draw_text_ttf(38 * s, hy, "System Monitor", t.text_primary, FontFace::SansBold, 13.5 * sf, Some(w.saturating_sub(52) * s as u32));

        let pad = 14i32;
        let cw = w.saturating_sub(28);

        // CPU card
        let cpu_card = Rect::new(pad, 56, cw, 58);
        canvas.fill_rounded_rect(sr(cpu_card, s), 11.0 * sf, card_bg, card_border);
        dl_kit::draw_bootstrap_compat(canvas, sr(Rect::new(pad + 12, 68, 16, 16), s), BootstrapIcon::Cpu, t.accent);
        let cpu_label = self
            .snap
            .cpu_pct
            .map(|p| format!("CPU Usage   {p}%"))
            .unwrap_or_else(|| "CPU Usage   N/A (restricted)".into());
        canvas.draw_text_ttf((pad + 34) * s, 68 * s, &cpu_label, t.text_primary, FontFace::SansBold, 12.0 * sf, Some(cw.saturating_sub(148) * s as u32));
        draw_sparkline(
            canvas,
            Rect::new(pad + cw as i32 - 110, 62, 98, 22),
            &self.cpu_history,
            ColorRgba::rgba(t.accent.r, t.accent.g, t.accent.b, 175),
            s,
        );
        canvas.draw_progress_bar(
            sr(Rect::new(pad + 12, 92, cw.saturating_sub(24), 10), s),
            self.snap.cpu_pct.unwrap_or(0) as f32 / 100.0,
            ColorRgba::rgba(255, 255, 255, 24),
            t.accent,
        );

        // Memory card
        let mem_card = Rect::new(pad, 124, cw, 58);
        canvas.fill_rounded_rect(sr(mem_card, s), 11.0 * sf, card_bg, card_border);
        dl_kit::draw_bootstrap_compat(canvas, sr(Rect::new(pad + 12, 136, 16, 16), s), BootstrapIcon::Hdd, ColorRgba::rgb(48, 209, 88));
        let (mem_label, mem_frac) = match &self.snap.mem {
            Some(m) => {
                let used = m.total_kb.saturating_sub(m.available_kb);
                let frac = if m.total_kb == 0 { 0.0 } else { used as f32 / m.total_kb as f32 };
                (format!("Memory   {} / {} MB", used / 1024, m.total_kb / 1024), frac)
            }
            None => ("Memory   N/A".into(), 0.0),
        };
        canvas.draw_text_ttf((pad + 34) * s, 136 * s, &mem_label, t.text_primary, FontFace::SansBold, 12.0 * sf, Some(cw.saturating_sub(148) * s as u32));
        draw_sparkline(
            canvas,
            Rect::new(pad + cw as i32 - 110, 130, 98, 22),
            &self.mem_history,
            ColorRgba::rgba(48, 209, 88, 175),
            s,
        );
        canvas.draw_progress_bar(
            sr(Rect::new(pad + 12, 160, cw.saturating_sub(24), 10), s),
            mem_frac,
            ColorRgba::rgba(255, 255, 255, 24),
            ColorRgba::rgb(48, 209, 88),
        );

        // Storage & Network compact cards
        let half_w = (cw.saturating_sub(10)) / 2;
        let disk_card = Rect::new(pad, 192, half_w, 54);
        let net_card = Rect::new(pad + half_w as i32 + 10, 192, cw.saturating_sub(half_w + 10), 54);
        canvas.fill_rounded_rect(sr(disk_card, s), 11.0 * sf, card_bg, card_border);
        dl_kit::draw_bootstrap_compat(canvas, sr(Rect::new(disk_card.x + 10, disk_card.y + 10, 14, 14), s), BootstrapIcon::Hdd, ColorRgba::rgb(255, 159, 10));
        canvas.draw_text_ttf((disk_card.x + 28) * s, (disk_card.y + 9) * s, "Storage (/)", t.text_primary, FontFace::SansBold, 11.0 * sf, Some(disk_card.width.saturating_sub(36) * s as u32));
        let disk_txt = match self.snap.disk {
            Some(d) => format!(
                "{} / {}",
                format_bytes_short(d.total_bytes.saturating_sub(d.free_bytes)),
                format_bytes_short(d.total_bytes)
            ),
            None => "N/A".into(),
        };
        canvas.draw_text_ttf((disk_card.x + 10) * s, (disk_card.y + 30) * s, &disk_txt, t.text_secondary, FontFace::Mono, 11.0 * sf, Some(disk_card.width.saturating_sub(18) * s as u32));

        canvas.fill_rounded_rect(sr(net_card, s), 11.0 * sf, card_bg, card_border);
        dl_kit::draw_bootstrap_compat(canvas, sr(Rect::new(net_card.x + 10, net_card.y + 10, 14, 14), s), BootstrapIcon::Globe, ColorRgba::rgb(100, 210, 255));
        canvas.draw_text_ttf((net_card.x + 28) * s, (net_card.y + 9) * s, "Network", t.text_primary, FontFace::SansBold, 11.0 * sf, Some(net_card.width.saturating_sub(36) * s as u32));
        let net_txt = match self.snap.net {
            Some(n) => format!("RX {} · TX {}", format_bytes_short(n.rx_bytes), format_bytes_short(n.tx_bytes)),
            None => "N/A".into(),
        };
        canvas.draw_text_ttf((net_card.x + 10) * s, (net_card.y + 30) * s, &net_txt, t.text_secondary, FontFace::Mono, 10.5 * sf, Some(net_card.width.saturating_sub(18) * s as u32));

        // Load & uptime row
        let load = self.snap.loadavg.as_deref().unwrap_or("N/A");
        let up = self.snap.uptime_secs.map(|u| format!("{u}s")).unwrap_or_else(|| "N/A".into());
        let meta_y = 254;
        canvas.draw_text_ttf(
            pad * s,
            sans.centered_text_y(meta_y * s, 20 * s as u32, 11.5 * sf),
            &format!("Load: {load}   ·   Uptime: {up}"),
            t.text_secondary,
            FontFace::Sans,
            11.5 * sf,
            Some(cw * s as u32),
        );

        // Processes card
        let py_head = 280;
        let card_h = h.saturating_sub(py_head as u32 + 12);
        if card_h >= 48 {
            canvas.fill_rounded_rect(sr(Rect::new(pad, py_head, cw, card_h), s), 11.0 * sf, card_bg, card_border);
            canvas.draw_text_ttf((pad + 12) * s, (py_head + 10) * s, "Processes", t.text_primary, FontFace::SansBold, 12.0 * sf, Some(cw.saturating_sub(120) * s as u32));
            let sort_rect = Rect::new(pad + cw as i32 - 96, py_head + 6, 86, 22);
            self.sort_btn_rect = sort_rect;
            canvas.fill_rounded_rect(sr(sort_rect, s), 6.0 * sf, ColorRgba::rgba(255, 255, 255, 18), Some(t.border_subtle));
            canvas.draw_text_ttf_centered(sr(sort_rect, s), self.sort.label(), t.text_primary, FontFace::SansBold, 10.0 * sf, false);
            canvas.fill_rect(sr(Rect::new(pad + 12, py_head + 32, cw.saturating_sub(24), 1), s), t.border_subtle);
            let mut y = py_head + 40;
            for proc_item in &self.snap.top_procs {
                if y + 20 > py_head + card_h as i32 - 6 {
                    break;
                }
                let rss = format_bytes_short(proc_item.rss_kb.saturating_mul(1024));
                canvas.draw_text_ttf(
                    (pad + 12) * s,
                    y * s,
                    &format!("{:>6}  {:>6}  {}", proc_item.pid, rss, proc_item.comm),
                    t.text_secondary,
                    FontFace::Mono,
                    10.5 * sf,
                    Some(cw.saturating_sub(24) * s as u32),
                );
                y += 20;
            }
        }
    }
}

fn main() {
    let mut app = MonitorApp::new();
    if let Err(err) = run_app(&mut app, Some(Duration::from_secs(1))) {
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
        assert!(read_disk_stats("/").map(|d| d.total_bytes > 0).unwrap_or(true));
    }

    #[test]
    fn parses_vm_rss_and_sorts_processes() {
        assert_eq!(parse_vm_rss_kb("Name:\tsh\nVmRSS:\t   12345 kB\n"), 12_345);
        assert_eq!(parse_vm_rss_kb("Name:\tkthread\n"), 0);
        let mut procs = vec![
            ProcEntry { pid: 20, comm: "zeta".into(), rss_kb: 100 },
            ProcEntry { pid: 5, comm: "alpha".into(), rss_kb: 4000 },
            ProcEntry { pid: 12, comm: "beta".into(), rss_kb: 800 },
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
    }
}
