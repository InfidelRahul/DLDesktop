//! `dl-files`: HiDPI Wayland filesystem manager operating on real Linux paths.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

const HEADER_H: u32 = 46;
const FOOTER_H: u32 = 26;
const ROW_H: u32 = 42;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryItem {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub mode: u32,
}

pub fn read_directory(dir: &Path) -> Result<Vec<DirEntryItem>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        out.push(DirEntryItem {
            name,
            path,
            is_dir: meta.is_dir(),
            size_bytes: if meta.is_dir() { 0 } else { meta.len() },
            mode: meta.permissions().mode() & 0o777,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    Ok(out)
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{} MB", bytes / (1024 * 1024))
    } else {
        format!("{} GB", bytes / (1024 * 1024 * 1024))
    }
}

#[inline]
fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

pub struct FilesApp {
    pub current_dir: PathBuf,
    pub entries: Vec<DirEntryItem>,
    pub scroll: usize,
    pub status: String,
    pub tokens: DesignTokens,
    scale: i32,
    logical_w: u32,
    logical_h: u32,
    touch_last_y: Option<i32>,
    touch_moved: bool,
}

impl FilesApp {
    pub fn new(start: PathBuf) -> Self {
        let mut app = Self {
            current_dir: start,
            entries: Vec::new(),
            scroll: 0,
            status: String::new(),
            tokens: DesignTokens::for_mode(ThemeMode::Dark),
            scale: 1,
            logical_w: 420,
            logical_h: 560,
            touch_last_y: None,
            touch_moved: false,
        };
        app.reload();
        app
    }

    pub fn reload(&mut self) {
        match read_directory(&self.current_dir) {
            Ok(list) => {
                self.status = format!("{} items", list.len());
                self.entries = list;
                self.scroll = self.scroll.min(self.entries.len().saturating_sub(1));
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    pub fn go_parent(&mut self) {
        if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
            self.current_dir = parent;
            self.scroll = 0;
            self.reload();
        }
    }

    fn max_scroll(&self) -> usize {
        let vis = (self.logical_h.saturating_sub(HEADER_H + FOOTER_H) / ROW_H) as usize;
        self.entries.len().saturating_sub(vis.max(1))
    }

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        if y < HEADER_H as i32 {
            if x < 68 {
                self.go_parent();
                return true;
            }
            return false;
        }
        if y >= self.logical_h.saturating_sub(FOOTER_H) as i32 {
            return false;
        }
        let row = ((y - HEADER_H as i32) as u32 / ROW_H) as usize + self.scroll;
        if let Some(item) = self.entries.get(row).cloned() {
            if item.is_dir {
                self.current_dir = item.path;
                self.scroll = 0;
                self.reload();
            } else {
                self.status = format!("{} ({:03o}, {})", item.name, item.mode, format_size(item.size_bytes));
            }
            return true;
        }
        false
    }
}

impl WaylandApp for FilesApp {
    fn app_id(&self) -> &str {
        "org.dl.files"
    }

    fn title(&self) -> &str {
        "Files"
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4);
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::Resize { width, height } => {
                self.logical_w = width;
                self.logical_h = height;
                self.scroll = self.scroll.min(self.max_scroll());
                true
            }
            AppEvent::PointerDown { x, y, .. } => self.handle_tap(x, y),
            AppEvent::TouchDown { y, .. } => {
                self.touch_last_y = Some(y);
                self.touch_moved = false;
                false
            }
            AppEvent::TouchMotion { y, .. } => {
                if let Some(last) = self.touch_last_y {
                    let dy = y - last;
                    if dy.abs() >= 18 {
                        let steps = dy / 18;
                        self.touch_last_y = Some(last + steps * 18);
                        self.touch_moved = true;
                        let max_s = self.max_scroll();
                        self.scroll = (self.scroll as isize - steps as isize)
                            .clamp(0, max_s as isize) as usize;
                        return true;
                    }
                }
                false
            }
            AppEvent::TouchUp { .. } => {
                self.touch_last_y = None;
                false
            }
            AppEvent::Scroll { dy } => {
                let max_s = self.max_scroll();
                if dy > 0.0 {
                    self.scroll = self.scroll.saturating_add(1).min(max_s);
                } else if dy < 0.0 {
                    self.scroll = self.scroll.saturating_sub(1);
                }
                true
            }
            AppEvent::Key { keycode: 14, pressed: true } => {
                self.go_parent();
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let t = self.tokens;
        let w = (canvas.width() as i32 / s).max(1) as u32;
        let h = (canvas.height() as i32 / s).max(1) as u32;
        self.logical_w = w;
        self.logical_h = h;

        let sans = FontAtlas::for_face(FontFace::Sans);
        let bold = FontAtlas::for_face(FontFace::SansBold);
        let mono = FontAtlas::for_face(FontFace::Mono);

        // Crisp obsidian-tinted content pane matching Settings & Terminal.
        canvas.clear(ColorRgba::rgb(22, 24, 32));
        canvas.fill_rect(sr(Rect::new(0, 0, w, HEADER_H), s), ColorRgba::rgb(30, 32, 42));
        canvas.fill_rect(sr(Rect::new(0, HEADER_H as i32 - 1, w, 1), s), t.border_subtle);

        let up_btn = Rect::new(10, 9, 52, 28);
        canvas.fill_rounded_rect(sr(up_btn, s), 8.0 * sf, t.accent, None);
        canvas.draw_text_ttf_centered(
            sr(up_btn, s),
            "Up",
            ColorRgba::rgb(255, 255, 255),
            FontFace::SansBold,
            12.0 * sf,
            false,
        );

        let home_ic = Rect::new(72, 15, 16, 16);
        canvas.draw_bootstrap_icon(sr(home_ic, s), BootstrapIcon::House, t.text_secondary);
        let path_str = self.current_dir.to_string_lossy();
        let py = bold.centered_text_y(0, HEADER_H * s as u32, 12.5 * sf);
        canvas.draw_text_ttf(
            94 * s,
            py,
            &path_str,
            t.text_primary,
            FontFace::SansBold,
            12.5 * sf,
            Some(w.saturating_sub(106) * s as u32),
        );

        let list_bot = h.saturating_sub(FOOTER_H) as i32;
        let mut y = HEADER_H as i32 + 4;
        for (idx, item) in self.entries.iter().skip(self.scroll).enumerate() {
            if y + ROW_H as i32 > list_bot {
                break;
            }
            if idx % 2 == 1 {
                canvas.fill_rounded_rect(
                    sr(Rect::new(8, y, w.saturating_sub(16), ROW_H.saturating_sub(2)), s),
                    8.0 * sf,
                    ColorRgba::rgba(255, 255, 255, 8),
                    None,
                );
            }
            let badge = Rect::new(14, y + 7, 26, 26);
            let badge_c = if item.is_dir {
                t.accent
            } else {
                ColorRgba::rgb(78, 84, 102)
            };
            canvas.fill_rounded_rect(sr(badge, s), 7.0 * sf, badge_c, None);
            let icon = if item.is_dir {
                BootstrapIcon::Folder
            } else {
                BootstrapIcon::FileText
            };
            canvas.draw_bootstrap_icon(
                sr(Rect::new(badge.x + 5, badge.y + 5, 16, 16), s),
                icon,
                ColorRgba::rgb(255, 255, 255),
            );
            let ny = sans.centered_text_y(y * s, ROW_H * s as u32, 12.5 * sf);
            canvas.draw_text_ttf(
                48 * s,
                ny,
                &item.name,
                t.text_primary,
                if item.is_dir { FontFace::SansBold } else { FontFace::Sans },
                12.5 * sf,
                Some(w.saturating_sub(170) * s as u32),
            );
            let meta = if item.is_dir {
                format!("{:03o}", item.mode)
            } else {
                format!("{}  {:03o}", format_size(item.size_bytes), item.mode)
            };
            let my = mono.centered_text_y(y * s, ROW_H * s as u32, 10.5 * sf);
            let mw = mono.measure_width(&meta, 10.5 * sf).ceil() as i32;
            canvas.draw_text_ttf(
                (w as i32 - 16) * s - mw,
                my,
                &meta,
                t.text_secondary,
                FontFace::Mono,
                10.5 * sf,
                Some(110 * s as u32),
            );
            y += ROW_H as i32;
        }

        // Scrollbar thumb when list exceeds viewport.
        let max_s = self.max_scroll();
        if max_s > 0 {
            let track_h = (list_bot - HEADER_H as i32).max(1) as f32;
            let thumb_h = (track_h * (self.entries.len().saturating_sub(max_s) as f32 / self.entries.len().max(1) as f32))
                .max(24.0)
                .min(track_h);
            let frac = self.scroll as f32 / max_s as f32;
            let ty = HEADER_H as f32 + frac * (track_h - thumb_h);
            canvas.fill_rounded_rect(
                Rect::new((w as i32 - 6) * s, (ty * sf).round() as i32, (3 * s) as u32, (thumb_h * sf).round() as u32),
                2.0 * sf,
                ColorRgba::rgba(255, 255, 255, 72),
                None,
            );
        }

        canvas.fill_rect(sr(Rect::new(0, list_bot, w, FOOTER_H), s), ColorRgba::rgb(28, 30, 39));
        canvas.fill_rect(sr(Rect::new(0, list_bot, w, 1), s), t.border_subtle);
        let sy = sans.centered_text_y(list_bot * s, FOOTER_H * s as u32, 11.0 * sf);
        canvas.draw_text_ttf(
            12 * s,
            sy,
            &self.status,
            t.text_secondary,
            FontFace::Sans,
            11.0 * sf,
            Some(w.saturating_sub(24) * s as u32),
        );
    }
}

fn main() {
    let start = env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"));
    let mut app = FilesApp::new(start);
    if let Err(err) = run_app(&mut app, None) {
        eprintln!("dl-files: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_real_directories_sorted_with_modes() {
        let root = env::temp_dir().join(format!("dl_files_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("beta_dir")).unwrap();
        fs::write(root.join("alpha.txt"), b"hello world").unwrap();
        let items = read_directory(&root).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0].is_dir && items[0].name == "beta_dir");
        assert!(!items[1].is_dir && items[1].name == "alpha.txt" && items[1].size_bytes == 11);
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(4096), "4 KB");
        let _ = fs::remove_dir_all(&root);
    }
}
