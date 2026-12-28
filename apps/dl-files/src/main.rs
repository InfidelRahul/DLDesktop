//! `dl-files`: HiDPI Wayland filesystem manager operating on real Linux paths.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

const HEADER_H: u32 = 44;
const TOOLBAR_H: u32 = 38;
const FOOTER_H: u32 = 26;
const ROW_H: u32 = 42;
const SELECT_COL_W: i32 = 42;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryItem {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub mode: u32,
}

pub fn read_directory(dir: &Path) -> Result<Vec<DirEntryItem>, String> {
    read_directory_filtered(dir, true, false)
}

pub fn read_directory_filtered(
    dir: &Path,
    show_hidden: bool,
    sort_by_size: bool,
) -> Result<Vec<DirEntryItem>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        out.push(DirEntryItem {
            name,
            path,
            is_dir: meta.is_dir(),
            size_bytes: if meta.is_dir() { 0 } else { meta.len() },
            mode: meta.permissions().mode() & 0o777,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            if sort_by_size && !a.is_dir && !b.is_dir {
                b.size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            } else {
                a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())
            }
        })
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
    pub show_hidden: bool,
    pub sort_by_size: bool,
    pub selected: Option<PathBuf>,
    pub pending_delete: Option<PathBuf>,
    pub status: String,
    pub tokens: DesignTokens,
    scale: i32,
    logical_w: u32,
    logical_h: u32,
    touch_last_y: Option<i32>,
    touch_moved: bool,
}

fn toolbar_btn_rect(w: u32, idx: usize) -> Rect {
    let pad = 10i32;
    let gap = 6i32;
    let avail = (w as i32 - pad * 2 - gap * 3).max(160);
    let bw = (avail / 4) as u32;
    let x = pad + idx as i32 * (bw as i32 + gap);
    Rect::new(x, HEADER_H as i32 + 5, bw, TOOLBAR_H.saturating_sub(10))
}

impl FilesApp {
    pub fn new(start: PathBuf) -> Self {
        let mut app = Self {
            current_dir: start,
            entries: Vec::new(),
            scroll: 0,
            show_hidden: false,
            sort_by_size: false,
            selected: None,
            pending_delete: None,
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
        match read_directory_filtered(&self.current_dir, self.show_hidden, self.sort_by_size) {
            Ok(list) => {
                if let Some(sel) = &self.selected {
                    if !list.iter().any(|e| &e.path == sel) {
                        self.selected = None;
                        self.pending_delete = None;
                    }
                }
                let hidden_tag = if self.show_hidden { "all" } else { "no dotfiles" };
                let sort_tag = if self.sort_by_size { "size" } else { "name" };
                self.status = format!("{} items · {hidden_tag} · sort: {sort_tag}", list.len());
                self.entries = list;
                self.scroll = self.scroll.min(self.max_scroll());
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.scroll = 0;
        self.reload();
    }

    pub fn toggle_sort(&mut self) {
        self.sort_by_size = !self.sort_by_size;
        self.scroll = 0;
        self.reload();
    }

    pub fn create_new_folder(&mut self) -> Result<PathBuf, String> {
        let mut target = self.current_dir.join("New Folder");
        let mut n = 2u32;
        while target.exists() {
            target = self.current_dir.join(format!("New Folder {n}"));
            n += 1;
        }
        fs::create_dir(&target).map_err(|e| format!("mkdir failed: {e}"))?;
        let name = target
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.selected = Some(target.clone());
        self.pending_delete = None;
        self.reload();
        self.status = format!("Created folder: {name}");
        Ok(target)
    }

    /// Two-tap safety delete: first call arms confirmation, second call removes
    /// the selected file or empty directory (never recursively deletes non-empty trees).
    pub fn delete_selected(&mut self) -> Result<bool, String> {
        let Some(target) = self.selected.clone() else {
            self.status = "Select a file or folder first".into();
            return Ok(false);
        };
        let name = target
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| target.to_string_lossy().into_owned());
        if self.pending_delete.as_ref() != Some(&target) {
            self.pending_delete = Some(target);
            self.status = format!("Tap Delete again to remove {name}");
            return Ok(false);
        }
        let meta = fs::symlink_metadata(&target).map_err(|e| format!("stat failed: {e}"))?;
        let res = if meta.is_dir() {
            fs::remove_dir(&target)
        } else {
            fs::remove_file(&target)
        };
        self.pending_delete = None;
        match res {
            Ok(()) => {
                self.selected = None;
                self.reload();
                self.status = format!("Removed {name}");
                Ok(true)
            }
            Err(e) => {
                let msg = format!("delete {name} failed: {e}");
                self.status = msg.clone();
                Err(msg)
            }
        }
    }

    pub fn go_parent(&mut self) {
        if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
            self.current_dir = parent;
            self.scroll = 0;
            self.selected = None;
            self.pending_delete = None;
            self.reload();
        }
    }

    fn list_top(&self) -> u32 {
        HEADER_H + TOOLBAR_H
    }

    fn max_scroll(&self) -> usize {
        let vis = (self.logical_h.saturating_sub(self.list_top() + FOOTER_H) / ROW_H) as usize;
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
        if y < self.list_top() as i32 {
            let p = dl_core::Point { x, y };
            for idx in 0..4 {
                if toolbar_btn_rect(self.logical_w, idx).contains(p) {
                    match idx {
                        0 => self.toggle_hidden(),
                        1 => self.toggle_sort(),
                        2 => {
                            if let Err(err) = self.create_new_folder() {
                                self.status = err;
                            }
                        }
                        3 => {
                            let _ = self.delete_selected();
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            return false;
        }
        if y >= self.logical_h.saturating_sub(FOOTER_H) as i32 {
            return false;
        }
        let row = ((y - self.list_top() as i32) as u32 / ROW_H) as usize + self.scroll;
        if let Some(item) = self.entries.get(row).cloned() {
            if item.is_dir && x < (self.logical_w as i32 - SELECT_COL_W) {
                self.current_dir = item.path;
                self.scroll = 0;
                self.selected = None;
                self.pending_delete = None;
                self.reload();
            } else {
                if self.pending_delete.as_ref() != Some(&item.path) {
                    self.pending_delete = None;
                }
                self.selected = Some(item.path);
                self.status = if item.is_dir {
                    format!("Selected folder: {} ({:03o})", item.name, item.mode)
                } else {
                    format!("{} ({:03o}, {})", item.name, item.mode, format_size(item.size_bytes))
                };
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

        let list_top = self.list_top() as i32;
        canvas.fill_rect(sr(Rect::new(0, HEADER_H as i32, w, TOOLBAR_H), s), ColorRgba::rgb(26, 28, 37));
        canvas.fill_rect(sr(Rect::new(0, list_top - 1, w, 1), s), t.border_subtle);

        let delete_armed = self.pending_delete.is_some() && self.pending_delete == self.selected;
        let toolbar_defs = [
            (
                if self.show_hidden { "All" } else { "Hidden" },
                BootstrapIcon::Eye,
                self.show_hidden,
                false,
            ),
            (
                if self.sort_by_size { "Size" } else { "Name" },
                BootstrapIcon::Sliders,
                self.sort_by_size,
                false,
            ),
            ("New", BootstrapIcon::Plus, false, false),
            (
                if delete_armed { "Confirm" } else { "Delete" },
                BootstrapIcon::Close,
                false,
                delete_armed,
            ),
        ];
        for (idx, (label, icon, active, danger)) in toolbar_defs.into_iter().enumerate() {
            let r = toolbar_btn_rect(w, idx);
            let bg = if danger {
                ColorRgba::rgb(220, 62, 62)
            } else if active {
                t.accent
            } else {
                ColorRgba::rgba(255, 255, 255, 16)
            };
            let border = if danger || active {
                None
            } else {
                Some(t.border_subtle)
            };
            canvas.fill_rounded_rect(sr(r, s), 7.0 * sf, bg, border);
            let fg = if danger || active {
                ColorRgba::rgb(255, 255, 255)
            } else {
                t.text_primary
            };
            if r.width >= 68 {
                canvas.draw_bootstrap_icon(sr(Rect::new(r.x + 8, r.y + 7, 14, 14), s), icon, fg);
                let ly = sans.centered_text_y(r.y * s, r.height * s as u32, 10.5 * sf);
                canvas.draw_text_ttf(
                    (r.x + 26) * s,
                    ly,
                    label,
                    fg,
                    FontFace::SansBold,
                    10.5 * sf,
                    Some(r.width.saturating_sub(30) * s as u32),
                );
            } else {
                canvas.draw_bootstrap_icon(
                    sr(Rect::new(r.x + (r.width as i32 - 14) / 2, r.y + 7, 14, 14), s),
                    icon,
                    fg,
                );
            }
        }

        let list_bot = h.saturating_sub(FOOTER_H) as i32;
        let mut y = list_top + 4;
        for (idx, item) in self.entries.iter().skip(self.scroll).enumerate() {
            if y + ROW_H as i32 > list_bot {
                break;
            }
            let is_selected = self.selected.as_ref() == Some(&item.path);
            if is_selected {
                canvas.fill_rounded_rect(
                    sr(Rect::new(8, y, w.saturating_sub(16), ROW_H.saturating_sub(2)), s),
                    8.0 * sf,
                    ColorRgba::rgba(t.accent.r, t.accent.g, t.accent.b, 52),
                    Some(ColorRgba::rgba(t.accent.r, t.accent.g, t.accent.b, 140)),
                );
            } else if idx % 2 == 1 {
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
            let right_reserve = if item.is_dir { 140 } else { 170 };
            let ny = sans.centered_text_y(y * s, ROW_H * s as u32, 12.5 * sf);
            canvas.draw_text_ttf(
                48 * s,
                ny,
                &item.name,
                t.text_primary,
                if item.is_dir { FontFace::SansBold } else { FontFace::Sans },
                12.5 * sf,
                Some(w.saturating_sub(right_reserve) * s as u32),
            );
            let meta = if item.is_dir {
                format!("{:03o}", item.mode)
            } else {
                format!("{}  {:03o}", format_size(item.size_bytes), item.mode)
            };
            let my = mono.centered_text_y(y * s, ROW_H * s as u32, 10.5 * sf);
            let mw = mono.measure_width(&meta, 10.5 * sf).ceil() as i32;
            let meta_right = if item.is_dir { w as i32 - SELECT_COL_W } else { w as i32 - 16 };
            canvas.draw_text_ttf(
                meta_right * s - mw,
                my,
                &meta,
                t.text_secondary,
                FontFace::Mono,
                10.5 * sf,
                Some(110 * s as u32),
            );
            if item.is_dir {
                let sel_box = Rect::new(w as i32 - 34, y + 10, 20, 20);
                let sel_bg = if is_selected {
                    t.accent
                } else {
                    ColorRgba::rgba(255, 255, 255, 14)
                };
                canvas.fill_rounded_rect(
                    sr(sel_box, s),
                    6.0 * sf,
                    sel_bg,
                    if is_selected { None } else { Some(t.border_subtle) },
                );
                if is_selected {
                    canvas.draw_bootstrap_icon(
                        sr(Rect::new(sel_box.x + 3, sel_box.y + 3, 14, 14), s),
                        BootstrapIcon::Check,
                        ColorRgba::rgb(255, 255, 255),
                    );
                }
            }
            y += ROW_H as i32;
        }

        // Scrollbar thumb when list exceeds viewport.
        let max_s = self.max_scroll();
        if max_s > 0 {
            let track_h = (list_bot - list_top).max(1) as f32;
            let thumb_h = (track_h * (self.entries.len().saturating_sub(max_s) as f32 / self.entries.len().max(1) as f32))
                .max(24.0)
                .min(track_h);
            let frac = self.scroll as f32 / max_s as f32;
            let ty = list_top as f32 + frac * (track_h - thumb_h);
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

    #[test]
    fn filters_hidden_sorts_by_size_creates_and_deletes_safely() {
        let root = env::temp_dir().join(format!("dl_files_ops_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(".hidden"), b"x").unwrap();
        fs::write(root.join("small.txt"), b"ab").unwrap();
        fs::write(root.join("big.txt"), vec![0u8; 200]).unwrap();
        let mut app = FilesApp::new(root.clone());
        assert_eq!(app.entries.len(), 2, "hidden dotfiles suppressed by default");
        assert_eq!(app.entries[0].name, "big.txt"); // alphabetical: big < small

        app.toggle_hidden();
        assert_eq!(app.entries.len(), 3);
        app.toggle_sort();
        assert_eq!(app.entries[0].name, "big.txt");
        assert_eq!(app.entries[1].name, "small.txt");
        assert_eq!(app.entries[2].name, ".hidden");

        // Unique folder creation
        let f1 = app.create_new_folder().unwrap();
        let f2 = app.create_new_folder().unwrap();
        assert_eq!(f1.file_name().unwrap(), "New Folder");
        assert_eq!(f2.file_name().unwrap(), "New Folder 2");
        assert!(f1.is_dir() && f2.is_dir());

        // Two-tap delete arms first, then removes empty folder
        app.selected = Some(f2.clone());
        assert_eq!(app.delete_selected().unwrap(), false);
        assert!(f2.exists());
        assert_eq!(app.delete_selected().unwrap(), true);
        assert!(!f2.exists());

        // Refuses non-empty directory instead of recursively wiping data
        let nonempty = root.join("nonempty");
        fs::create_dir_all(&nonempty).unwrap();
        fs::write(nonempty.join("keep.txt"), b"keep").unwrap();
        app.reload();
        app.selected = Some(nonempty.clone());
        assert_eq!(app.delete_selected().unwrap(), false);
        assert!(app.delete_selected().is_err());
        assert!(nonempty.join("keep.txt").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
