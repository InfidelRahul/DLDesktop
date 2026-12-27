//! `dl-monitor`: HiDPI Wayland system monitor reading real `/proc` files
//! (`/proc/stat`, `/proc/meminfo`, `/proc/uptime`, `/proc/loadavg`, `/proc/<pid>/comm`).
//! Degrades gracefully to `N/A` if SELinux blocks a `/proc` node on Android.

use std::fs;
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

#[derive(Clone, Debug, Default)]
pub struct SystemSnapshot {
    pub cpu_pct: Option<u8>,
    pub mem: Option<MemInfo>,
    pub loadavg: Option<String>,
    pub uptime_secs: Option<u64>,
    pub top_procs: Vec<(u32, String)>,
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

pub fn sample_system(prev_cpu: &mut Option<CpuSample>) -> SystemSnapshot {
    let curr_cpu = fs::read_to_string("/proc/stat").ok().and_then(|s| parse_cpu_stat(&s));
    let cpu_pct = match (*prev_cpu, curr_cpu) {
        (Some(p), Some(c)) => Some(cpu_percent(p, c)),
        _ => None,
    };
    *prev_cpu = curr_cpu;

    let mem = fs::read_to_string("/proc/meminfo").ok().and_then(|s| parse_meminfo(&s));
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
                procs.push((pid, comm.trim().to_owned()));
            }
            if procs.len() >= 20 {
                break;
            }
        }
    }
    procs.sort_by_key(|p| p.0);

    SystemSnapshot { cpu_pct, mem, loadavg, uptime_secs, top_procs: procs }
}

#[inline]
fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

struct MonitorApp {
    prev_cpu: Option<CpuSample>,
    snap: SystemSnapshot,
    tokens: DesignTokens,
    scale: i32,
}

impl MonitorApp {
    fn new() -> Self {
        let mut prev_cpu = None;
        let snap = sample_system(&mut prev_cpu);
        Self { prev_cpu, snap, tokens: DesignTokens::for_mode(ThemeMode::Dark), scale: 1 }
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
                true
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
        canvas.draw_bootstrap_icon(sr(Rect::new(14, 14, 16, 16), s), BootstrapIcon::Activity, t.accent);
        let hy = bold.centered_text_y(0, 44 * s as u32, 13.5 * sf);
        canvas.draw_text_ttf(38 * s, hy, "System Monitor", t.text_primary, FontFace::SansBold, 13.5 * sf, Some(w.saturating_sub(52) * s as u32));

        let pad = 14i32;
        let cw = w.saturating_sub(28);

        // CPU card
        let cpu_card = Rect::new(pad, 56, cw, 58);
        canvas.fill_rounded_rect(sr(cpu_card, s), 11.0 * sf, card_bg, card_border);
        canvas.draw_bootstrap_icon(sr(Rect::new(pad + 12, 68, 16, 16), s), BootstrapIcon::Cpu, t.accent);
        let cpu_label = self
            .snap
            .cpu_pct
            .map(|p| format!("CPU Usage   {p}%"))
            .unwrap_or_else(|| "CPU Usage   N/A (restricted)".into());
        canvas.draw_text_ttf((pad + 34) * s, 68 * s, &cpu_label, t.text_primary, FontFace::SansBold, 12.0 * sf, Some(cw.saturating_sub(48) * s as u32));
        canvas.draw_progress_bar(
            sr(Rect::new(pad + 12, 92, cw.saturating_sub(24), 10), s),
            self.snap.cpu_pct.unwrap_or(0) as f32 / 100.0,
            ColorRgba::rgba(255, 255, 255, 24),
            t.accent,
        );

        // Memory card
        let mem_card = Rect::new(pad, 124, cw, 58);
        canvas.fill_rounded_rect(sr(mem_card, s), 11.0 * sf, card_bg, card_border);
        canvas.draw_bootstrap_icon(sr(Rect::new(pad + 12, 136, 16, 16), s), BootstrapIcon::Hdd, ColorRgba::rgb(48, 209, 88));
        let (mem_label, mem_frac) = match &self.snap.mem {
            Some(m) => {
                let used = m.total_kb.saturating_sub(m.available_kb);
                let frac = if m.total_kb == 0 { 0.0 } else { used as f32 / m.total_kb as f32 };
                (format!("Memory   {} / {} MB", used / 1024, m.total_kb / 1024), frac)
            }
            None => ("Memory   N/A".into(), 0.0),
        };
        canvas.draw_text_ttf((pad + 34) * s, 136 * s, &mem_label, t.text_primary, FontFace::SansBold, 12.0 * sf, Some(cw.saturating_sub(48) * s as u32));
        canvas.draw_progress_bar(
            sr(Rect::new(pad + 12, 160, cw.saturating_sub(24), 10), s),
            mem_frac,
            ColorRgba::rgba(255, 255, 255, 24),
            ColorRgba::rgb(48, 209, 88),
        );

        // Load & uptime row
        let load = self.snap.loadavg.as_deref().unwrap_or("N/A");
        let up = self.snap.uptime_secs.map(|u| format!("{u}s")).unwrap_or_else(|| "N/A".into());
        let meta_y = 192;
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
        let py_head = 220;
        let card_h = h.saturating_sub(py_head as u32 + 12);
        if card_h >= 48 {
            canvas.fill_rounded_rect(sr(Rect::new(pad, py_head, cw, card_h), s), 11.0 * sf, card_bg, card_border);
            canvas.draw_text_ttf((pad + 12) * s, (py_head + 10) * s, "Processes", t.text_primary, FontFace::SansBold, 12.0 * sf, Some(cw.saturating_sub(24) * s as u32));
            canvas.fill_rect(sr(Rect::new(pad + 12, py_head + 30, cw.saturating_sub(24), 1), s), t.border_subtle);
            let mut y = py_head + 38;
            for (pid, comm) in &self.snap.top_procs {
                if y + 20 > py_head + card_h as i32 - 6 {
                    break;
                }
                canvas.draw_text_ttf(
                    (pad + 12) * s,
                    y * s,
                    &format!("{pid:>6}  {comm}"),
                    t.text_secondary,
                    FontFace::Mono,
                    11.0 * sf,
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
}
