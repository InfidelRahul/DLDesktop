//! `dl-files`: genuine Wayland filesystem manager operating on real Linux paths.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Rect, ThemeMode};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::Canvas;

const HEADER_H: u32 = 44;
const ROW_H: u32 = 36;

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

pub struct FilesApp {
    pub current_dir: PathBuf,
    pub entries: Vec<DirEntryItem>,
    pub scroll: usize,
    pub status: String,
    pub tokens: DesignTokens,
    last_w: u32,
    last_h: u32,
}

impl FilesApp {
    pub fn new(start: PathBuf) -> Self {
        let mut app = Self {
            current_dir: start,
            entries: Vec::new(),
            scroll: 0,
            status: String::new(),
            tokens: DesignTokens::for_mode(ThemeMode::Dark),
            last_w: 420,
            last_h: 560,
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

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        if y < HEADER_H as i32 {
            if x < 64 {
                self.go_parent();
                return true;
            }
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

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::Resize { width, height } => {
                self.last_w = width;
                self.last_h = height;
                true
            }
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => self.handle_tap(x, y),
            AppEvent::Scroll { dy } => {
                if dy > 0.0 {
                    self.scroll = self.scroll.saturating_add(1).min(self.entries.len().saturating_sub(1));
                } else if dy < 0.0 {
                    self.scroll = self.scroll.saturating_sub(1);
                }
                true
            }
            AppEvent::Key { keycode: 14, pressed: true } => {
                // Backspace -> parent directory.
                self.go_parent();
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let t = self.tokens;
        let w = canvas.width() as u32;
        let h = canvas.height() as u32;
        canvas.clear(t.surface);
        canvas.fill_rect(Rect::new(0, 0, w, HEADER_H), t.surface_elevated);
        canvas.fill_rounded_rect(Rect::new(8, 8, 48, 28), 8.0, t.accent, None);
        canvas.draw_text_centered(Rect::new(8, 8, 48, 28), "Up", ColorRgba::rgb(255, 255, 255), 1);
        canvas.draw_text(
            66,
            15,
            &self.current_dir.to_string_lossy(),
            t.text_primary,
            1,
            Some(w.saturating_sub(74)),
        );

        let mut y = HEADER_H as i32;
        for item in self.entries.iter().skip(self.scroll) {
            if y + ROW_H as i32 > h as i32 - 22 {
                break;
            }
            let badge_col = if item.is_dir { t.accent } else { t.text_secondary };
            canvas.fill_rounded_rect(Rect::new(10, y + 7, 22, 22), 5.0, badge_col, None);
            canvas.draw_text_centered(
                Rect::new(10, y + 7, 22, 22),
                if item.is_dir { "D" } else { "F" },
                ColorRgba::rgb(255, 255, 255),
                1,
            );
            canvas.draw_text(40, y + 14, &item.name, t.text_primary, 1, Some(w.saturating_sub(148)));
            let meta = if item.is_dir {
                format!("{:03o}", item.mode)
            } else {
                format!("{} {:03o}", format_size(item.size_bytes), item.mode)
            };
            canvas.draw_text(w.saturating_sub(100) as i32, y + 14, &meta, t.text_secondary, 1, Some(92));
            y += ROW_H as i32;
        }
        canvas.fill_rect(Rect::new(0, h as i32 - 22, w, 22), t.background);
        canvas.draw_text(10, h as i32 - 14, &self.status, t.text_secondary, 1, Some(w.saturating_sub(20)));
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
