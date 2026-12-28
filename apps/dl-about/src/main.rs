// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-about`: real Wayland system-information and licensing app built on `dl-kit`.

use std::fs;

use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, Rect, ThemeMode};
use dl_kit::layout::{column_rects, InsetsPx};
use dl_kit::{
    draw_badge, draw_button, draw_list_row, run_app, AppEvent, KitTheme, WaylandApp, WidgetState,
};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

#[derive(Clone, Debug, PartialEq, Eq)]
struct SystemInfo {
    os_name: String,
    kernel: String,
    cpu_model: String,
    mem_total_mib: u64,
    arch: String,
}

fn parse_os_release(text: &str) -> String {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
            return rest.trim().trim_matches('"').to_owned();
        }
    }
    "Linux".into()
}

fn parse_cpu_model(text: &str) -> String {
    for line in text.lines() {
        if let Some((_, v)) = line.split_once(':') {
            let k = line.split(':').next().unwrap_or("").trim();
            if k == "model name" || k == "Hardware" || k == "CPU implementer" {
                let val = v.trim();
                if !val.is_empty() {
                    return val.to_owned();
                }
            }
        }
    }
    std::env::consts::ARCH.to_owned()
}

fn parse_mem_total_mib(text: &str) -> u64 {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kib = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            return kib / 1024;
        }
    }
    0
}

fn collect_system_info() -> SystemInfo {
    let os_name = fs::read_to_string("/etc/os-release")
        .map(|s| parse_os_release(&s))
        .unwrap_or_else(|_| "Linux".into());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| "unknown".into());
    let cpu_model = fs::read_to_string("/proc/cpuinfo")
        .map(|s| parse_cpu_model(&s))
        .unwrap_or_else(|_| std::env::consts::ARCH.to_owned());
    let mem_total_mib = fs::read_to_string("/proc/meminfo")
        .map(|s| parse_mem_total_mib(&s))
        .unwrap_or(0);
    SystemInfo {
        os_name,
        kernel,
        cpu_model,
        mem_total_mib,
        arch: std::env::consts::ARCH.to_owned(),
    }
}

struct AboutApp {
    info: SystemInfo,
    scale: i32,
    scroll_y: i32,
    show_licenses: bool,
    toggle_rect: Rect,
}

impl AboutApp {
    fn new() -> Self {
        Self {
            info: collect_system_info(),
            scale: 1,
            scroll_y: 0,
            show_licenses: false,
            toggle_rect: Rect::new(0, 0, 0, 0),
        }
    }
}

impl WaylandApp for AboutApp {
    fn app_id(&self) -> &str {
        "org.dl.about"
    }

    fn title(&self) -> &str {
        "About DLDesktop"
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4);
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                if self.toggle_rect.contains(dl_core::Point { x, y }) {
                    self.show_licenses = !self.show_licenses;
                    self.scroll_y = 0;
                    return true;
                }
                false
            }
            AppEvent::Scroll { dy } => {
                self.scroll_y = (self.scroll_y + dy.round() as i32).clamp(0, 240);
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let w = (canvas.width() as i32 / s).max(1) as u32;
        let h = (canvas.height() as i32 / s).max(1) as u32;
        let mut caps = PlatformCapabilities::minimal();
        caps.graphics.hardware_acceleration = true;
        let policy = MaterialPolicy::resolve(caps, false, false);
        let theme = KitTheme::new(ThemeMode::Dark, AccentColor::Blue, policy, s);

        canvas.clear(theme.tokens.background);
        let inner = InsetsPx::sym(22, 20).apply(Rect::new(0, 0, w, h));

        // Header badge + original DLDesktop title.
        draw_badge(canvas, Rect::new(inner.x, inner.y - self.scroll_y, 44, 44), BootstrapIcon::Layers, theme.tokens.accent, &theme);
        let bold = FontAtlas::for_face(FontFace::SansBold);
        let sans = FontAtlas::for_face(FontFace::Sans);
        let ty = bold.centered_text_y((inner.y - self.scroll_y) * s, 26 * s as u32, 18.0 * sf);
        canvas.draw_text_ttf(
            (inner.x + 56) * s,
            ty,
            "DLDesktop",
            theme.tokens.text_primary,
            FontFace::SansBold,
            18.0 * sf,
            Some(inner.width.saturating_sub(190) * s as u32),
        );
        let sy = sans.centered_text_y((inner.y + 24 - self.scroll_y) * s, 18 * s as u32, 11.5 * sf);
        canvas.draw_text_ttf(
            (inner.x + 56) * s,
            sy,
            "Version 0.2.0 · Horizon Glass",
            theme.tokens.text_secondary,
            FontFace::Sans,
            11.5 * sf,
            Some(inner.width.saturating_sub(190) * s as u32),
        );

        let btn_w = 112u32.min(inner.width / 3);
        let btn = Rect::new(inner.right() - btn_w as i32, inner.y + 4 - self.scroll_y, btn_w, 36);
        self.toggle_rect = btn;
        draw_button(
            canvas,
            btn,
            if self.show_licenses { "System" } else { "Licenses" },
            None,
            false,
            WidgetState::default(),
            &theme,
        );

        let rows_area = Rect::new(inner.x, inner.y + 62 - self.scroll_y, inner.width, inner.height.saturating_sub(62));
        let mem_str = if self.info.mem_total_mib > 0 {
            format!("{} MiB", self.info.mem_total_mib)
        } else {
            "unavailable".into()
        };
        let pairs: Vec<(&str, &str)> = if self.show_licenses {
            vec![
                ("DLDesktop", "MIT OR Apache-2.0 (Clean-room)"),
                ("DLKit / DLGraphics", "MIT OR Apache-2.0"),
                ("Horizon Glass Icons", "MIT OR Apache-2.0 (532 glyphs, 40 apps)"),
                ("Inter Fonts", "SIL OFL-1.1 / Apache-2.0"),
                ("JetBrains Mono", "Apache-2.0"),
                ("Legacy Icon Atlas", "Bootstrap Icons 1.13.2 (MIT)"),
                ("Smithay / Wayland", "MIT"),
            ]
        } else {
            vec![
                ("Operating System", self.info.os_name.as_str()),
                ("Kernel", self.info.kernel.as_str()),
                ("Architecture", self.info.arch.as_str()),
                ("Processor", self.info.cpu_model.as_str()),
                ("Memory", mem_str.as_str()),
                ("Toolkit", "DLKit v0.2 (20 modular subsystems)"),
                ("Icons", "Horizon Glass (532 glyphs, 40 app icons)"),
                ("Browser", "Chromium 156 (Debian arm64)"),
            ]
        };
        let heights = vec![42u32; pairs.len()];
        let rects = column_rects(rows_area, &heights, 8);
        for ((k, v), r) in pairs.into_iter().zip(rects) {
            if r.bottom() > 0 && r.y < h as i32 {
                draw_list_row(canvas, r, k, v, &theme);
            }
        }
    }
}

fn main() {
    let mut app = AboutApp::new();
    if let Err(err) = run_app(&mut app, None) {
        eprintln!("dl-about: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_proc_and_os_release_cleanly() {
        assert_eq!(parse_os_release("NAME=Debian\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n"), "Debian GNU/Linux 13 (trixie)");
        assert_eq!(parse_cpu_model("processor\t: 0\nmodel name\t: ARMv9 Cortex\n"), "ARMv9 Cortex");
        assert_eq!(parse_mem_total_mib("MemTotal:       16384000 kB\n"), 16000);
    }
}
