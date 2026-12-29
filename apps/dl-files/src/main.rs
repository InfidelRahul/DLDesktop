// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-files`: HiDPI Wayland filesystem manager operating on real Linux paths.
//!
//! Supports directory navigation, dotfile toggle, name/size sorting, live search,
//! inline rename (never overwriting existing entries), copy/cut/paste (files and
//! directories), freedesktop Trash (with `.trashinfo`), two-tap safe removal,
//! and UTF-8 text preview.

use std::env;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use dl_core::{ColorRgba, DesignTokens, Point, Rect, ThemeMode};
use dl_ui::wayland_app::{AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

const HEADER_H: u32 = 44;
const TOOLBAR_H: u32 = 36;
const ACTIONS_H: u32 = 34;
const FOOTER_H: u32 = 26;
const PREVIEW_H: u32 = 52;
const ROW_H: u32 = 42;
const SELECT_COL_W: i32 = 42;
const MAX_PREVIEW_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardOp {
    Copy,
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    None,
    Search,
    Rename,
}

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
                b.size_bytes.cmp(&a.size_bytes).then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
            } else {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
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

pub fn mime_type_for(path: &Path) -> &'static str {
    if path.is_dir() {
        return "inode/directory";
    }
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return "application/x-compressed-tar";
    }
    if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        return "application/x-xz-compressed-tar";
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("tar") => "application/x-tar",
        Some("zip") => "application/zip",
        Some(
            "txt" | "md" | "rs" | "toml" | "json" | "yml" | "yaml" | "sh" | "c" | "h" | "py"
            | "log",
        ) => "text/plain",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("mp3" | "wav" | "flac" | "ogg") => "audio/mpeg",
        Some("mp4" | "mkv" | "webm") => "video/mp4",
        Some("deb") => "application/vnd.debian.binary-package",
        _ => "application/octet-stream",
    }
}

/// Validates that an archive entry path cannot escape the extraction directory.
pub fn is_safe_archive_entry(entry: &str) -> bool {
    if entry.is_empty() || entry.starts_with('/') || entry.contains('\0') {
        return false;
    }
    !Path::new(entry).components().any(|c| {
        matches!(
            c,
            std::path::Component::ParentDir | std::path::Component::RootDir
        )
    })
}

/// Formats POSIX permission bits (`0o755`) as `rwxr-xr-x`.
pub fn format_permissions(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// Creates a `.tar.gz` archive from a single file or directory in pure Rust
/// (zero shell interpolation). Returns number of archived entries.
pub fn create_tar_gz(src: &Path, archive_path: &Path) -> Result<usize, String> {
    let file = fs::File::create(archive_path).map_err(|e| format!("create archive: {e}"))?;
    let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut builder = tar::Builder::new(enc);
    let root_name = src.file_name().ok_or("source has no filename")?;
    let mut count = 0usize;
    if src.is_dir() {
        builder
            .append_dir_all(root_name, src)
            .map_err(|e| format!("archive dir: {e}"))?;
        count += 1;
    } else {
        builder
            .append_path_with_name(src, root_name)
            .map_err(|e| format!("archive file: {e}"))?;
        count += 1;
    }
    let enc = builder
        .into_inner()
        .map_err(|e| format!("finish tar: {e}"))?;
    enc.finish().map_err(|e| format!("finish gzip: {e}"))?;
    Ok(count)
}

/// Safely extracts a `.tar.gz`/`.tgz` archive in pure Rust, validating every
/// member path against traversal and rejecting symlink/hardlink entries.
pub fn extract_tar_gz_safely(archive: &Path, dest_dir: &Path) -> Result<usize, String> {
    let file = fs::File::open(archive).map_err(|e| format!("open archive: {e}"))?;
    let dec = flate2::read::GzDecoder::new(file);
    let mut ar = tar::Archive::new(dec);
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir dest: {e}"))?;
    let mut count = 0usize;
    for item in ar.entries().map_err(|e| format!("read archive: {e}"))? {
        let mut entry = item.map_err(|e| format!("bad entry: {e}"))?;
        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            return Err("refusing symlink or hardlink archive member".into());
        }
        let rel = entry
            .path()
            .map_err(|e| format!("bad entry path: {e}"))?
            .into_owned();
        let rel_str = rel.to_string_lossy();
        if !is_safe_archive_entry(&rel_str) {
            return Err(format!("refusing unsafe archive member: {rel_str}"));
        }
        let out_path = dest_dir.join(&rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir parent: {e}"))?;
        }
        entry
            .unpack(&out_path)
            .map_err(|e| format!("unpack {}: {e}", rel_str))?;
        count += 1;
    }
    Ok(count)
}

/// Creates a pure-Rust `.zip` archive (deflate) from a file or directory.
pub fn create_zip(src: &Path, zip_path: &Path) -> Result<usize, String> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let file = fs::File::create(zip_path).map_err(|e| format!("create zip: {e}"))?;
    let mut writer = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut count = 0usize;
    fn add_recursive(
        writer: &mut zip::ZipWriter<fs::File>,
        base: &Path,
        cur: &Path,
        opts: SimpleFileOptions,
        count: &mut usize,
    ) -> Result<(), String> {
        let rel = cur.strip_prefix(base).unwrap_or(cur);
        let rel_name = rel.to_string_lossy().replace('\\', "/");
        if cur.is_dir() {
            if !rel_name.is_empty() {
                writer
                    .add_directory(format!("{rel_name}/"), opts)
                    .map_err(|e| format!("zip dir: {e}"))?;
                *count += 1;
            }
            for entry in fs::read_dir(cur)
                .map_err(|e| format!("readdir: {e}"))?
                .flatten()
            {
                add_recursive(writer, base, &entry.path(), opts, count)?;
            }
        } else if cur.is_file() {
            let name = if rel_name.is_empty() {
                cur.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                rel_name
            };
            writer
                .start_file(name, opts)
                .map_err(|e| format!("zip start: {e}"))?;
            let bytes = fs::read(cur).map_err(|e| format!("read file: {e}"))?;
            writer
                .write_all(&bytes)
                .map_err(|e| format!("zip write: {e}"))?;
            *count += 1;
        }
        Ok(())
    }
    let base = if src.is_dir() {
        src.parent().unwrap_or(src)
    } else {
        src
    };
    add_recursive(&mut writer, base, src, opts, &mut count)?;
    writer.finish().map_err(|e| format!("zip finish: {e}"))?;
    Ok(count)
}

/// Safely extracts a `.zip` archive in pure Rust, rejecting path traversal and
/// Unix symlink entries.
pub fn extract_zip_safely(archive: &Path, dest_dir: &Path) -> Result<usize, String> {
    let file = fs::File::open(archive).map_err(|e| format!("open zip: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("bad zip: {e}"))?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir dest: {e}"))?;
    let mut count = 0usize;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("zip entry: {e}"))?;
        let name = entry.name().to_owned();
        if !is_safe_archive_entry(&name) {
            return Err(format!("refusing unsafe zip member: {name}"));
        }
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(format!("refusing symlink zip member: {name}"));
            }
        }
        let out_path = dest_dir.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("mkdir zip dir: {e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir zip parent: {e}"))?;
            }
            let mut out =
                fs::File::create(&out_path).map_err(|e| format!("create zip out: {e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("extract zip out: {e}"))?;
        }
        count += 1;
    }
    Ok(count)
}

/// Safely extracts a `.tar`, `.tar.gz`/`.tgz`, or `.tar.xz`/`.txz` archive using
/// in-process Rust for `.tar.gz`/`.tgz` and `.zip`, and verified host `tar` otherwise.
pub fn extract_tar_safely(archive: &Path, dest_dir: &Path) -> Result<usize, String> {
    let lower = archive
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if lower.ends_with(".zip") {
        return extract_zip_safely(archive, dest_dir);
    }
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        return extract_tar_gz_safely(archive, dest_dir);
    }
    let listing = std::process::Command::new("tar")
        .arg("-tf")
        .arg(archive)
        .output()
        .map_err(|e| format!("tar list failed: {e}"))?;
    if !listing.status.success() {
        return Err(format!(
            "invalid archive: {}",
            String::from_utf8_lossy(&listing.stderr).trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&listing.stdout);
    let mut count = 0usize;
    for line in stdout.lines().filter(|l| !l.is_empty()) {
        if !is_safe_archive_entry(line) {
            return Err(format!("refusing unsafe archive member: {line}"));
        }
        count += 1;
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir dest: {e}"))?;
    let extract = std::process::Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dest_dir)
        .output()
        .map_err(|e| format!("tar extract failed: {e}"))?;
    if !extract.status.success() {
        return Err(format!(
            "tar extract failed: {}",
            String::from_utf8_lossy(&extract.stderr).trim()
        ));
    }
    Ok(count)
}

pub fn read_text_preview(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; MAX_PREVIEW_BYTES];
    let n = file.read(&mut buf).ok()?;
    let slice = &buf[..n];
    if slice.contains(&0) {
        return None;
    }
    let text = String::from_utf8(slice.to_vec()).ok()?;
    let compact: String = text
        .lines()
        .take(2)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("  |  ");
    (!compact.is_empty()).then_some(compact)
}

fn unique_dest(dir: &Path, name: &str) -> PathBuf {
    let direct = dir.join(name);
    if !direct.exists() {
        return direct;
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|s| s.to_str());
    for n in 2..=999 {
        let candidate = match ext {
            Some(e) if !e.is_empty() => dir.join(format!("{stem} ({n}).{e}")),
            _ => dir.join(format!("{stem} ({n})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    direct
}

fn copy_entry_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    if meta.is_dir() {
        fs::create_dir(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
        let rd = fs::read_dir(src).map_err(|e| format!("readdir {}: {e}", src.display()))?;
        for entry in rd.flatten() {
            copy_entry_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else if meta.is_file() {
        fs::copy(src, dst)
            .map(|_| ())
            .map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))
    } else {
        Err(format!("unsupported special entry: {}", src.display()))
    }
}

pub fn default_trash_root() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("Trash"))
        .or_else(|| {
            env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share/Trash"))
        })
}

fn trash_move_into(src: &Path, trash_root: &Path) -> Result<PathBuf, String> {
    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    fs::create_dir_all(&files_dir).map_err(|e| format!("trash files dir: {e}"))?;
    fs::create_dir_all(&info_dir).map_err(|e| format!("trash info dir: {e}"))?;
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("entry has no filename")?;
    let dst = unique_dest(&files_dir, &name);
    let dst_name = dst
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("invalid trash name")?;
    let info_path = info_dir.join(format!("{dst_name}.trashinfo"));
    let info_body = format!(
        "[Trash Info]\nPath={}\nDeletionDate=1970-01-01T00:00:00\n",
        src.to_string_lossy()
    );
    fs::write(&info_path, info_body).map_err(|e| format!("write trashinfo: {e}"))?;
    if let Err(rename_err) = fs::rename(src, &dst) {
        if copy_entry_recursive(src, &dst).is_ok() {
            let meta = fs::symlink_metadata(src).map_err(|e| format!("stat src: {e}"))?;
            let rm_res = if meta.is_dir() {
                fs::remove_dir_all(src)
            } else {
                fs::remove_file(src)
            };
            if let Err(e) = rm_res {
                let _ = fs::remove_file(&info_path);
                return Err(format!("remove original after trash copy failed: {e}"));
            }
        } else {
            let _ = fs::remove_file(&info_path);
            return Err(format!("move to trash failed: {rename_err}"));
        }
    }
    Ok(dst)
}

#[inline]
fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

fn bar_btn_rect(w: u32, y: i32, h: u32, idx: usize) -> Rect {
    let pad = 10i32;
    let gap = 6i32;
    let avail = (w as i32 - pad * 2 - gap * 3).max(160);
    let bw = (avail / 4) as u32;
    let x = pad + idx as i32 * (bw as i32 + gap);
    Rect::new(x, y, bw, h)
}

pub struct FilesApp {
    pub current_dir: PathBuf,
    all_entries: Vec<DirEntryItem>,
    pub entries: Vec<DirEntryItem>,
    pub scroll: usize,
    pub show_hidden: bool,
    pub sort_by_size: bool,
    pub search_query: String,
    pub rename_buf: String,
    pub input_mode: InputMode,
    pub selected: Option<PathBuf>,
    pub pending_delete: Option<PathBuf>,
    pub clipboard: Option<(ClipboardOp, PathBuf)>,
    pub preview_text: Option<String>,
    pub status: String,
    pub tokens: DesignTokens,
    shift: bool,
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
            all_entries: Vec::new(),
            entries: Vec::new(),
            scroll: 0,
            show_hidden: false,
            sort_by_size: false,
            search_query: String::new(),
            rename_buf: String::new(),
            input_mode: InputMode::None,
            selected: None,
            pending_delete: None,
            clipboard: None,
            preview_text: None,
            status: String::new(),
            tokens: DesignTokens::for_mode(ThemeMode::Dark),
            shift: false,
            scale: 1,
            logical_w: 420,
            logical_h: 580,
            touch_last_y: None,
            touch_moved: false,
        };
        app.reload();
        app
    }

    fn apply_filter(&mut self) {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            self.entries = self.all_entries.clone();
        } else {
            self.entries = self
                .all_entries
                .iter()
                .filter(|e| e.name.to_ascii_lowercase().contains(&q))
                .cloned()
                .collect();
        }
        if let Some(sel) = &self.selected {
            if !self.entries.iter().any(|e| &e.path == sel) {
                self.selected = None;
                self.pending_delete = None;
                self.preview_text = None;
            }
        }
        self.scroll = self.scroll.min(self.max_scroll());
    }

    pub fn reload(&mut self) {
        match read_directory_filtered(&self.current_dir, self.show_hidden, self.sort_by_size) {
            Ok(list) => {
                self.all_entries = list;
                self.apply_filter();
                let hidden_tag = if self.show_hidden {
                    "all"
                } else {
                    "no dotfiles"
                };
                let sort_tag = if self.sort_by_size { "size" } else { "name" };
                self.status = format!(
                    "{} items · {hidden_tag} · sort: {sort_tag}",
                    self.entries.len()
                );
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_query = query.into();
        self.scroll = 0;
        self.apply_filter();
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
        self.preview_text = None;
        self.reload();
        self.status = format!("Created folder: {name}");
        Ok(target)
    }

    pub fn rename_selected(&mut self, new_name: &str) -> Result<PathBuf, String> {
        let Some(src) = self.selected.clone() else {
            return Err("Select a file or folder first".into());
        };
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains('/') {
            return Err("Invalid filename".into());
        }
        let dst = self.current_dir.join(trimmed);
        if dst.exists() {
            return Err(format!("Target already exists: {trimmed}"));
        }
        fs::rename(&src, &dst).map_err(|e| format!("rename failed: {e}"))?;
        self.selected = Some(dst.clone());
        self.pending_delete = None;
        self.preview_text = read_text_preview(&dst);
        self.reload();
        self.status = format!("Renamed to {trimmed}");
        Ok(dst)
    }

    pub fn set_clipboard(&mut self, op: ClipboardOp) -> bool {
        let Some(sel) = self.selected.clone() else {
            self.status = "Select an item first".into();
            return false;
        };
        let name = sel
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.clipboard = Some((op, sel));
        self.status = match op {
            ClipboardOp::Copy => format!("Copied {name} (tap Paste)"),
            ClipboardOp::Cut => format!("Cut {name} (tap Paste)"),
        };
        true
    }

    pub fn paste_clipboard(&mut self) -> Result<PathBuf, String> {
        let Some((op, src)) = self.clipboard.clone() else {
            return Err("Clipboard is empty".into());
        };
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or("source has no name")?;
        if op == ClipboardOp::Copy && self.current_dir.starts_with(&src) && src.is_dir() {
            return Err("Cannot copy a directory into itself".into());
        }
        let dst = match op {
            ClipboardOp::Copy => unique_dest(&self.current_dir, &name),
            ClipboardOp::Cut => {
                let target = self.current_dir.join(&name);
                if target == src {
                    self.clipboard = None;
                    self.status = "Item is already here".into();
                    return Ok(target);
                }
                if target.exists() {
                    return Err(format!("Target already exists: {name}"));
                }
                target
            }
        };
        match op {
            ClipboardOp::Copy => {
                copy_entry_recursive(&src, &dst)?;
                self.status = format!(
                    "Pasted copy: {}",
                    dst.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            ClipboardOp::Cut => {
                if fs::rename(&src, &dst).is_err() {
                    copy_entry_recursive(&src, &dst)?;
                    let meta = fs::symlink_metadata(&src).map_err(|e| format!("stat src: {e}"))?;
                    if meta.is_dir() {
                        fs::remove_dir_all(&src).map_err(|e| format!("cleanup src: {e}"))?;
                    } else {
                        fs::remove_file(&src).map_err(|e| format!("cleanup src: {e}"))?;
                    }
                }
                self.clipboard = None;
                self.status = format!("Moved {name}");
            }
        }
        self.selected = Some(dst.clone());
        self.preview_text = read_text_preview(&dst);
        self.reload();
        Ok(dst)
    }

    pub fn trash_selected_in(&mut self, trash_root: &Path) -> Result<bool, String> {
        let Some(target) = self.selected.clone() else {
            self.status = "Select a file or folder first".into();
            return Ok(false);
        };
        let name = target
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.pending_delete.as_ref() != Some(&target) {
            self.pending_delete = Some(target);
            self.status = format!("Tap Trash again to move {name} to Trash");
            return Ok(false);
        }
        self.pending_delete = None;
        trash_move_into(&target, trash_root)?;
        self.selected = None;
        self.preview_text = None;
        self.reload();
        self.status = format!("Moved {name} to Trash");
        Ok(true)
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
                self.preview_text = None;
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
            self.preview_text = None;
            self.input_mode = InputMode::None;
            self.search_query.clear();
            self.reload();
        }
    }

    fn list_top(&self) -> u32 {
        HEADER_H + TOOLBAR_H + ACTIONS_H
    }

    fn list_bottom(&self) -> i32 {
        let prev = if self.preview_text.is_some() {
            PREVIEW_H
        } else {
            0
        };
        self.logical_h.saturating_sub(FOOTER_H + prev) as i32
    }

    fn max_scroll(&self) -> usize {
        let vis_h = (self.list_bottom() - self.list_top() as i32).max(ROW_H as i32) as u32;
        let vis = (vis_h / ROW_H) as usize;
        self.entries.len().saturating_sub(vis.max(1))
    }

    fn handle_tap(&mut self, x: i32, y: i32) -> bool {
        if y < HEADER_H as i32 {
            if x < 68 {
                if self.input_mode != InputMode::None {
                    self.input_mode = InputMode::None;
                    self.search_query.clear();
                    self.apply_filter();
                } else {
                    self.go_parent();
                }
                return true;
            }
            return false;
        }
        let p = Point { x, y };
        if y < (HEADER_H + TOOLBAR_H) as i32 {
            for idx in 0..4 {
                if bar_btn_rect(self.logical_w, HEADER_H as i32 + 4, TOOLBAR_H - 8, idx).contains(p)
                {
                    match idx {
                        0 => self.toggle_hidden(),
                        1 => self.toggle_sort(),
                        2 => {
                            self.input_mode = if self.input_mode == InputMode::Search {
                                self.search_query.clear();
                                self.apply_filter();
                                InputMode::None
                            } else {
                                InputMode::Search
                            };
                        }
                        3 => {
                            if let Err(err) = self.create_new_folder() {
                                self.status = err;
                            }
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            return false;
        }
        if y < self.list_top() as i32 {
            for idx in 0..4 {
                if bar_btn_rect(
                    self.logical_w,
                    (HEADER_H + TOOLBAR_H) as i32 + 3,
                    ACTIONS_H - 6,
                    idx,
                )
                .contains(p)
                {
                    match idx {
                        0 => {
                            self.set_clipboard(ClipboardOp::Copy);
                        }
                        1 => {
                            if self.clipboard.is_some() {
                                if let Err(err) = self.paste_clipboard() {
                                    self.status = err;
                                }
                            } else {
                                self.set_clipboard(ClipboardOp::Cut);
                            }
                        }
                        2 => {
                            if let Some(sel) = &self.selected {
                                self.rename_buf = sel
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                self.input_mode = InputMode::Rename;
                                self.status =
                                    "Type new name and press Enter (Esc to cancel)".into();
                            } else {
                                self.status = "Select an item to rename".into();
                            }
                        }
                        3 => {
                            if let Some(trash_root) = default_trash_root() {
                                if let Err(err) = self.trash_selected_in(&trash_root) {
                                    self.status = err;
                                }
                            } else {
                                let _ = self.delete_selected();
                            }
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            return false;
        }
        if y >= self.list_bottom() {
            return false;
        }
        let row = ((y - self.list_top() as i32) as u32 / ROW_H) as usize + self.scroll;
        if let Some(item) = self.entries.get(row).cloned() {
            if item.is_dir && x < (self.logical_w as i32 - SELECT_COL_W) {
                self.current_dir = item.path;
                self.scroll = 0;
                self.selected = None;
                self.pending_delete = None;
                self.preview_text = None;
                self.search_query.clear();
                self.input_mode = InputMode::None;
                self.reload();
            } else {
                if self.pending_delete.as_ref() != Some(&item.path) {
                    self.pending_delete = None;
                }
                self.selected = Some(item.path.clone());
                self.preview_text = if item.is_dir {
                    None
                } else {
                    read_text_preview(&item.path)
                };
                self.status = if item.is_dir {
                    format!("Selected folder: {} ({:03o})", item.name, item.mode)
                } else {
                    format!(
                        "{} · {} ({:03o}, {})",
                        item.name,
                        mime_type_for(&item.path),
                        item.mode,
                        format_size(item.size_bytes)
                    )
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
                            .clamp(0, max_s as isize)
                            as usize;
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
            AppEvent::Key {
                keycode:
                    dl_kit::runtime::event::keycode::LEFT_SHIFT
                    | dl_kit::runtime::event::keycode::RIGHT_SHIFT,
                pressed,
            } => {
                self.shift = pressed;
                false
            }
            AppEvent::Key {
                keycode,
                pressed: true,
            } => match self.input_mode {
                InputMode::Search => {
                    if keycode == dl_kit::runtime::event::keycode::ESC {
                        self.input_mode = InputMode::None;
                        self.search_query.clear();
                        self.apply_filter();
                    } else if keycode == dl_kit::runtime::event::keycode::BACKSPACE {
                        self.search_query.pop();
                        self.apply_filter();
                    } else if keycode == dl_kit::runtime::event::keycode::ENTER {
                        self.input_mode = InputMode::None;
                    } else if let Some(ch) =
                        dl_kit::runtime::event::keycode::evdev_to_char(keycode, self.shift)
                    {
                        self.search_query.push(ch);
                        self.apply_filter();
                    }
                    true
                }
                InputMode::Rename => {
                    if keycode == dl_kit::runtime::event::keycode::ESC {
                        self.input_mode = InputMode::None;
                        self.status = "Rename cancelled".into();
                    } else if keycode == dl_kit::runtime::event::keycode::BACKSPACE {
                        self.rename_buf.pop();
                    } else if keycode == dl_kit::runtime::event::keycode::ENTER {
                        let name = self.rename_buf.clone();
                        self.input_mode = InputMode::None;
                        if let Err(err) = self.rename_selected(&name) {
                            self.status = err;
                        }
                    } else if let Some(ch) =
                        dl_kit::runtime::event::keycode::evdev_to_char(keycode, self.shift)
                    {
                        self.rename_buf.push(ch);
                    }
                    true
                }
                InputMode::None => {
                    if keycode == dl_kit::runtime::event::keycode::BACKSPACE {
                        self.go_parent();
                        true
                    } else {
                        false
                    }
                }
            },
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

        canvas.clear(ColorRgba::rgb(22, 24, 32));
        canvas.fill_rect(
            sr(Rect::new(0, 0, w, HEADER_H), s),
            ColorRgba::rgb(30, 32, 42),
        );
        canvas.fill_rect(
            sr(Rect::new(0, HEADER_H as i32 - 1, w, 1), s),
            t.border_subtle,
        );

        let left_btn = Rect::new(10, 8, 52, 28);
        canvas.fill_rounded_rect(sr(left_btn, s), 8.0 * sf, t.accent, None);
        canvas.draw_text_ttf_centered(
            sr(left_btn, s),
            if self.input_mode == InputMode::None {
                "Up"
            } else {
                "Back"
            },
            ColorRgba::rgb(255, 255, 255),
            FontFace::SansBold,
            11.5 * sf,
            false,
        );

        let (hdr_icon, hdr_text) = match self.input_mode {
            InputMode::Search => (
                BootstrapIcon::Search,
                format!("Search: {}_", self.search_query),
            ),
            InputMode::Rename => (
                BootstrapIcon::FileText,
                format!("Rename: {}_", self.rename_buf),
            ),
            InputMode::None => (
                BootstrapIcon::House,
                self.current_dir.to_string_lossy().into_owned(),
            ),
        };
        dl_kit::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(72, 14, 16, 16), s),
            hdr_icon,
            t.text_secondary,
        );
        let py = bold.centered_text_y(0, HEADER_H * s as u32, 12.5 * sf);
        canvas.draw_text_ttf(
            94 * s,
            py,
            &hdr_text,
            t.text_primary,
            FontFace::SansBold,
            12.5 * sf,
            Some(w.saturating_sub(106) * s as u32),
        );

        // Row 2: view/search/create toolbar
        canvas.fill_rect(
            sr(Rect::new(0, HEADER_H as i32, w, TOOLBAR_H), s),
            ColorRgba::rgb(26, 28, 37),
        );
        canvas.fill_rect(
            sr(Rect::new(0, (HEADER_H + TOOLBAR_H) as i32 - 1, w, 1), s),
            t.border_subtle,
        );
        let top_defs = [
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
            (
                "Search",
                BootstrapIcon::Search,
                self.input_mode == InputMode::Search || !self.search_query.is_empty(),
                false,
            ),
            ("New", BootstrapIcon::Plus, false, false),
        ];
        for (idx, (label, icon, active, danger)) in top_defs.into_iter().enumerate() {
            let r = bar_btn_rect(w, HEADER_H as i32 + 4, TOOLBAR_H - 8, idx);
            let bg = if danger {
                ColorRgba::rgb(220, 62, 62)
            } else if active {
                t.accent
            } else {
                ColorRgba::rgba(255, 255, 255, 16)
            };
            canvas.fill_rounded_rect(
                sr(r, s),
                7.0 * sf,
                bg,
                if danger || active {
                    None
                } else {
                    Some(t.border_subtle)
                },
            );
            let fg = if danger || active {
                ColorRgba::rgb(255, 255, 255)
            } else {
                t.text_primary
            };
            if r.width >= 68 {
                dl_kit::draw_bootstrap_compat(
                    canvas,
                    sr(Rect::new(r.x + 8, r.y + 7, 14, 14), s),
                    icon,
                    fg,
                );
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
                dl_kit::draw_bootstrap_compat(
                    canvas,
                    sr(
                        Rect::new(r.x + (r.width as i32 - 14) / 2, r.y + 7, 14, 14),
                        s,
                    ),
                    icon,
                    fg,
                );
            }
        }

        // Row 3: Copy / Cut-Paste / Rename / Trash actions
        let list_top = self.list_top() as i32;
        canvas.fill_rect(
            sr(Rect::new(0, (HEADER_H + TOOLBAR_H) as i32, w, ACTIONS_H), s),
            ColorRgba::rgb(24, 26, 35),
        );
        canvas.fill_rect(sr(Rect::new(0, list_top - 1, w, 1), s), t.border_subtle);
        let delete_armed = self.pending_delete.is_some() && self.pending_delete == self.selected;
        let act_defs = [
            (
                "Copy",
                BootstrapIcon::Layers,
                matches!(self.clipboard, Some((ClipboardOp::Copy, _))),
                false,
            ),
            (
                if self.clipboard.is_some() {
                    "Paste"
                } else {
                    "Cut"
                },
                BootstrapIcon::ChevronRight,
                self.clipboard.is_some(),
                false,
            ),
            (
                "Rename",
                BootstrapIcon::Sliders,
                self.input_mode == InputMode::Rename,
                false,
            ),
            (
                if delete_armed { "Confirm" } else { "Trash" },
                BootstrapIcon::Close,
                false,
                delete_armed,
            ),
        ];
        for (idx, (label, icon, active, danger)) in act_defs.into_iter().enumerate() {
            let r = bar_btn_rect(w, (HEADER_H + TOOLBAR_H) as i32 + 3, ACTIONS_H - 6, idx);
            let bg = if danger {
                ColorRgba::rgb(220, 62, 62)
            } else if active {
                ColorRgba::rgba(t.accent.r, t.accent.g, t.accent.b, 85)
            } else {
                ColorRgba::rgba(255, 255, 255, 12)
            };
            canvas.fill_rounded_rect(
                sr(r, s),
                7.0 * sf,
                bg,
                if danger { None } else { Some(t.border_subtle) },
            );
            let fg = if danger {
                ColorRgba::rgb(255, 255, 255)
            } else {
                t.text_primary
            };
            if r.width >= 68 {
                dl_kit::draw_bootstrap_compat(
                    canvas,
                    sr(Rect::new(r.x + 8, r.y + 7, 13, 13), s),
                    icon,
                    fg,
                );
                let ly = sans.centered_text_y(r.y * s, r.height * s as u32, 10.0 * sf);
                canvas.draw_text_ttf(
                    (r.x + 25) * s,
                    ly,
                    label,
                    fg,
                    FontFace::SansBold,
                    10.0 * sf,
                    Some(r.width.saturating_sub(28) * s as u32),
                );
            } else {
                dl_kit::draw_bootstrap_compat(
                    canvas,
                    sr(
                        Rect::new(r.x + (r.width as i32 - 13) / 2, r.y + 7, 13, 13),
                        s,
                    ),
                    icon,
                    fg,
                );
            }
        }

        let list_bot = self.list_bottom();
        let mut y = list_top + 4;
        for (idx, item) in self.entries.iter().skip(self.scroll).enumerate() {
            if y + ROW_H as i32 > list_bot {
                break;
            }
            let is_selected = self.selected.as_ref() == Some(&item.path);
            if is_selected {
                canvas.fill_rounded_rect(
                    sr(
                        Rect::new(8, y, w.saturating_sub(16), ROW_H.saturating_sub(2)),
                        s,
                    ),
                    8.0 * sf,
                    ColorRgba::rgba(t.accent.r, t.accent.g, t.accent.b, 52),
                    Some(ColorRgba::rgba(t.accent.r, t.accent.g, t.accent.b, 140)),
                );
            } else if idx % 2 == 1 {
                canvas.fill_rounded_rect(
                    sr(
                        Rect::new(8, y, w.saturating_sub(16), ROW_H.saturating_sub(2)),
                        s,
                    ),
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
            dl_kit::draw_bootstrap_compat(
                canvas,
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
                if item.is_dir {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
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
            let meta_right = if item.is_dir {
                w as i32 - SELECT_COL_W
            } else {
                w as i32 - 16
            };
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
                    if is_selected {
                        None
                    } else {
                        Some(t.border_subtle)
                    },
                );
                if is_selected {
                    dl_kit::draw_bootstrap_compat(
                        canvas,
                        sr(Rect::new(sel_box.x + 3, sel_box.y + 3, 14, 14), s),
                        BootstrapIcon::Check,
                        ColorRgba::rgb(255, 255, 255),
                    );
                }
            }
            y += ROW_H as i32;
        }

        let max_s = self.max_scroll();
        if max_s > 0 {
            let track_h = (list_bot - list_top).max(1) as f32;
            let thumb_h = (track_h
                * (self.entries.len().saturating_sub(max_s) as f32
                    / self.entries.len().max(1) as f32))
                .max(24.0)
                .min(track_h);
            let frac = self.scroll as f32 / max_s as f32;
            let ty = list_top as f32 + frac * (track_h - thumb_h);
            canvas.fill_rounded_rect(
                Rect::new(
                    (w as i32 - 6) * s,
                    (ty * sf).round() as i32,
                    (3 * s) as u32,
                    (thumb_h * sf).round() as u32,
                ),
                2.0 * sf,
                ColorRgba::rgba(255, 255, 255, 72),
                None,
            );
        }

        if let Some(preview) = &self.preview_text {
            canvas.fill_rect(
                sr(Rect::new(0, list_bot, w, PREVIEW_H), s),
                ColorRgba::rgb(18, 20, 28),
            );
            canvas.fill_rect(sr(Rect::new(0, list_bot, w, 1), s), t.border_subtle);
            canvas.draw_text_ttf(
                12 * s,
                (list_bot + 7) * s,
                "Preview",
                t.text_tertiary,
                FontFace::SansBold,
                9.5 * sf,
                Some(100 * s as u32),
            );
            canvas.draw_text_ttf(
                12 * s,
                (list_bot + 24) * s,
                preview,
                t.text_secondary,
                FontFace::Mono,
                10.0 * sf,
                Some(w.saturating_sub(24) * s as u32),
            );
        }

        let foot_y = h.saturating_sub(FOOTER_H) as i32;
        canvas.fill_rect(
            sr(Rect::new(0, foot_y, w, FOOTER_H), s),
            ColorRgba::rgb(28, 30, 39),
        );
        canvas.fill_rect(sr(Rect::new(0, foot_y, w, 1), s), t.border_subtle);
        let sy = sans.centered_text_y(foot_y * s, FOOTER_H * s as u32, 11.0 * sf);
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

fn is_text_editable(path: &Path) -> bool {
    let m = mime_type_for(path);
    m.starts_with("text/")
        || matches!(
            m,
            "application/json"
                | "application/xml"
                | "application/toml"
                | "application/x-yaml"
                | "application/x-shellscript"
        )
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "md" | "txt"
                        | "rs"
                        | "toml"
                        | "json"
                        | "yaml"
                        | "yml"
                        | "ini"
                        | "cfg"
                        | "conf"
                        | "log"
                        | "xml"
                        | "html"
                        | "sh"
                        | "py"
                        | "c"
                        | "h"
                )
            })
}

struct FilesRuntimeApp {
    shared: std::rc::Rc<std::cell::RefCell<FilesApp>>,
    tabs: Vec<PathBuf>,
    active_tab: usize,
    split_enabled: bool,
    secondary_dir: PathBuf,
    window_id: Option<dl_kit::runtime::WindowId>,
    tabs_node: Option<dl_kit::runtime::NodeId>,
    breadcrumb_node: Option<dl_kit::runtime::NodeId>,
    list_node: Option<dl_kit::runtime::NodeId>,
    secondary_list_node: Option<dl_kit::runtime::NodeId>,
    preview_card: Option<dl_kit::runtime::NodeId>,
    preview_label: Option<dl_kit::runtime::NodeId>,
    status_node: Option<dl_kit::runtime::NodeId>,
}

impl FilesRuntimeApp {
    fn new(start_dir: PathBuf) -> Self {
        Self {
            shared: std::rc::Rc::new(std::cell::RefCell::new(FilesApp::new(start_dir.clone()))),
            tabs: vec![start_dir.clone()],
            active_tab: 0,
            split_enabled: false,
            secondary_dir: start_dir,
            window_id: None,
            tabs_node: None,
            breadcrumb_node: None,
            list_node: None,
            secondary_list_node: None,
            preview_card: None,
            preview_label: None,
            status_node: None,
        }
    }

    fn sync_ui(&mut self, ctx: &mut dl_kit::runtime::AppContext) {
        use dl_kit::components::{
            BreadcrumbComponent, LabelComponent, ListViewComponent, TabBarComponent,
        };
        use dl_kit::runtime::DirtyFlags;
        let Some(wid) = self.window_id else { return };
        let (cur_dir, segments, rows, preview, status, title) = {
            let app = self.shared.borrow();
            let segments: Vec<String> = app
                .current_dir
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let rows: Vec<(String, String)> = app
                .entries
                .iter()
                .map(|e| {
                    let perm = format_permissions(e.mode);
                    let meta = if e.is_dir {
                        format!("Folder  {perm} ({:03o})", e.mode)
                    } else {
                        format!("{}  {perm} ({:03o})", format_size(e.size_bytes), e.mode)
                    };
                    (e.name.clone(), meta)
                })
                .collect();
            let title = format!(
                "Files — {}",
                app.current_dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("/")
            );
            (
                app.current_dir.clone(),
                segments,
                rows,
                app.preview_text.clone(),
                app.status.clone(),
                title,
            )
        };
        if let Some(slot) = self.tabs.get_mut(self.active_tab) {
            *slot = cur_dir;
        }
        let tab_labels: Vec<String> = self
            .tabs
            .iter()
            .map(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("/")
                    .to_owned()
            })
            .collect();
        let active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
        let sec_rows = if self.split_enabled {
            read_directory_filtered(&self.secondary_dir, false, false)
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.name, format_permissions(e.mode)))
                .collect()
        } else {
            Vec::new()
        };
        if let Some(win) = ctx.window_mut(wid) {
            win.set_title(title);
            if let Some(tn) = self.tabs_node {
                let _ = win.tree.update::<TabBarComponent, _>(
                    tn,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |tb| {
                        tb.tabs = tab_labels;
                        tb.active = active_tab;
                    },
                );
            }
            if let Some(bc) = self.breadcrumb_node {
                let _ = win.tree.update::<BreadcrumbComponent, _>(
                    bc,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.segments = segments;
                    },
                );
            }
            if let Some(lv) = self.list_node {
                let _ = win.tree.update::<ListViewComponent, _>(
                    lv,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.items = rows;
                    },
                );
            }
            if let Some(slv) = self.secondary_list_node {
                win.tree.set_visible(slv, self.split_enabled);
                let _ = win.tree.update::<ListViewComponent, _>(
                    slv,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |c| {
                        c.items = sec_rows;
                    },
                );
            }
            if let Some(pc) = self.preview_card {
                win.tree.set_visible(pc, preview.is_some());
            }
            if let Some(pl) = self.preview_label {
                let _ = win.tree.update::<LabelComponent, _>(
                    pl,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| {
                        l.text = preview.unwrap_or_default();
                    },
                );
            }
            if let Some(sn) = self.status_node {
                let _ = win.tree.update::<LabelComponent, _>(
                    sn,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| {
                        l.text = status;
                    },
                );
            }
            win.mark_dirty();
        }
    }
}

impl dl_kit::runtime::Application for FilesRuntimeApp {
    fn on_startup(&mut self, ctx: &mut dl_kit::runtime::AppContext) {
        use dl_kit::components::*;
        use dl_kit::icon_system::IconName;
        use dl_kit::layout::InsetsPx;
        use dl_kit::runtime::{
            keycode, mount_root, CommandDescriptor, CommandId, LayoutStyle, LengthSpec,
            MenuBarModel, MenuModel, MenuNode, Shortcut, UiNode, WindowOptions,
        };
        for (id, title, cat, sc) in [
            ("files.open_edit", "Open in DL-Edit", "File", None),
            (
                "files.new_tab",
                "New Tab",
                "File",
                Some(Shortcut::ctrl(20, "T")),
            ),
            (
                "files.new_folder",
                "New Folder",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_N, "N")),
            ),
            ("files.archive", "Compress (.tar.gz)", "File", None),
            ("files.archive_zip", "Compress (.zip)", "File", None),
            ("files.extract", "Extract Archive", "File", None),
            ("files.copy", "Copy", "Edit", None),
            ("files.cut", "Cut", "Edit", None),
            ("files.paste", "Paste", "Edit", None),
            ("files.move_other_pane", "Move to Other Pane", "Edit", None),
            ("files.trash", "Move to Trash", "Edit", None),
            ("files.delete", "Delete", "Edit", None),
            (
                "files.refresh",
                "Refresh",
                "View",
                Some(Shortcut::ctrl(keycode::KEY_R, "R")),
            ),
            ("files.toggle_split", "Toggle Split View", "View", None),
            ("files.toggle_hidden", "Toggle Hidden Files", "View", None),
            ("files.sort_size", "Toggle Sort by Size", "View", None),
            ("files.parent", "Parent Directory", "Go", None),
        ] {
            let mut d = CommandDescriptor::new(id, title).category(cat);
            if let Some(s) = sc {
                d = d.shortcut(s);
            }
            ctx.commands.register_descriptor(d);
        }
        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("File")
                    .push(MenuNode::action("files.new_tab"))
                    .push(MenuNode::action("files.open_edit"))
                    .push(MenuNode::action("files.new_folder"))
                    .separator()
                    .push(MenuNode::action("files.archive"))
                    .push(MenuNode::action("files.archive_zip"))
                    .push(MenuNode::action("files.extract")),
            )
            .add_menu(
                MenuModel::new("Edit")
                    .push(MenuNode::action("files.copy"))
                    .push(MenuNode::action("files.cut"))
                    .push(MenuNode::action("files.paste"))
                    .push(MenuNode::action("files.move_other_pane"))
                    .separator()
                    .push(MenuNode::action("files.trash"))
                    .push(MenuNode::action("files.delete")),
            )
            .add_menu(
                MenuModel::new("View")
                    .push(MenuNode::action("files.refresh"))
                    .push(MenuNode::action("files.toggle_split"))
                    .push(MenuNode::action("files.toggle_hidden"))
                    .push(MenuNode::action("files.sort_size")),
            );
        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.files".into(),
            title: "Files".into(),
            initial_size: dl_core::Size::new(760, 540),
            min_size: dl_core::Size::new(340, 280),
            restore_key: Some("files-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);

        let sh_bc = std::rc::Rc::clone(&self.shared);
        let sh_search = std::rc::Rc::clone(&self.shared);
        let sh_list = std::rc::Rc::clone(&self.shared);
        let toolbar = ToolbarComponent {
            actions: vec![
                ToolbarAction {
                    command: CommandId::new("files.parent"),
                    label: "Up".into(),
                    icon: IconName::ArrowUp,
                },
                ToolbarAction {
                    command: CommandId::new("files.new_folder"),
                    label: "New".into(),
                    icon: IconName::Plus,
                },
                ToolbarAction {
                    command: CommandId::new("files.toggle_hidden"),
                    label: "Hidden".into(),
                    icon: IconName::Preview,
                },
                ToolbarAction {
                    command: CommandId::new("files.sort_size"),
                    label: "Sort".into(),
                    icon: IconName::Sort,
                },
                ToolbarAction {
                    command: CommandId::new("files.copy"),
                    label: "Copy".into(),
                    icon: IconName::Copy,
                },
                ToolbarAction {
                    command: CommandId::new("files.cut"),
                    label: "Cut".into(),
                    icon: IconName::Cut,
                },
                ToolbarAction {
                    command: CommandId::new("files.paste"),
                    label: "Paste".into(),
                    icon: IconName::Paste,
                },
                ToolbarAction {
                    command: CommandId::new("files.trash"),
                    label: "Trash".into(),
                    icon: IconName::Trash,
                },
                ToolbarAction {
                    command: CommandId::new("files.open_edit"),
                    label: "Edit".into(),
                    icon: IconName::Edit,
                },
                ToolbarAction {
                    command: CommandId::new("files.archive_zip"),
                    label: "Zip".into(),
                    icon: IconName::Folder,
                },
                ToolbarAction {
                    command: CommandId::new("files.extract"),
                    label: "Extract".into(),
                    icon: IconName::Document,
                },
                ToolbarAction {
                    command: CommandId::new("files.refresh"),
                    label: "Reload".into(),
                    icon: IconName::Refresh,
                },
            ],
        };
        let mut breadcrumb = BreadcrumbComponent {
            segments: Vec::new(),
            on_click: None,
        };
        breadcrumb.on_click = Some(Box::new(move |idx| {
            let mut app = sh_bc.borrow_mut();
            let comps: Vec<PathBuf> = app
                .current_dir
                .components()
                .map(|c| PathBuf::from(c.as_os_str()))
                .collect();
            if idx < comps.len() {
                let mut rebuilt = PathBuf::new();
                for p in &comps[..=idx] {
                    rebuilt.push(p);
                }
                app.current_dir = rebuilt;
                app.reload();
            }
        }));
        let mut search = TextFieldComponent::search("Search files...");
        search.on_change = Some(Box::new(move |q| {
            sh_search.borrow_mut().set_search_query(q);
        }));
        let mut list = ListViewComponent::new(Vec::new(), 38);
        list.on_activate = Some(Box::new(move |idx| {
            let mut app = sh_list.borrow_mut();
            if let Some(entry) = app.entries.get(idx).cloned() {
                if app.selected.as_ref() == Some(&entry.path) && entry.is_dir {
                    app.current_dir = entry.path;
                    app.reload();
                } else {
                    app.selected = Some(entry.path.clone());
                    app.preview_text = if entry.is_dir {
                        None
                    } else {
                        read_text_preview(&entry.path)
                    };
                    app.status = entry.name;
                }
            }
        }));

        if let Some(win) = ctx.window_mut(wid) {
            let mut tab_bar = TabBarComponent::new(Vec::new(), 0);
            let sh_tab = std::rc::Rc::clone(&self.shared);
            let tabs_copy = self.tabs.clone();
            tab_bar.on_select = Some(Box::new(move |idx| {
                if let Some(dir) = tabs_copy.get(idx) {
                    let mut app = sh_tab.borrow_mut();
                    app.current_dir = dir.clone();
                    app.reload();
                }
            }));
            let _ =
                mount_root(
                    &mut win.tree,
                    UiNode::new(StackComponent::column(8).padding(InsetsPx::all(10)))
                        .key("files-root")
                        .child(UiNode::new(tab_bar).key("tabs"))
                        .child(UiNode::new(toolbar).key("toolbar"))
                        .child(
                            UiNode::new(StackComponent::row(8))
                                .child(UiNode::new(breadcrumb).key("breadcrumb").style(
                                    LayoutStyle {
                                        width: LengthSpec::Grow(1.0),
                                        ..LayoutStyle::default()
                                    },
                                ))
                                .child(UiNode::new(search).key("search").style(LayoutStyle {
                                    width: LengthSpec::Fixed(200),
                                    ..LayoutStyle::default()
                                })),
                        )
                        .child(
                            UiNode::new(StackComponent::row(8))
                                .style(LayoutStyle {
                                    height: LengthSpec::Grow(1.0),
                                    ..LayoutStyle::default()
                                })
                                .child(UiNode::new(list).key("file_list").style(LayoutStyle {
                                    width: LengthSpec::Grow(1.0),
                                    height: LengthSpec::Grow(1.0),
                                    ..LayoutStyle::default()
                                }))
                                .child(
                                    UiNode::new(ListViewComponent::new(Vec::new(), 38))
                                        .key("secondary_list")
                                        .visible(false)
                                        .style(LayoutStyle {
                                            width: LengthSpec::Grow(1.0),
                                            height: LengthSpec::Grow(1.0),
                                            ..LayoutStyle::default()
                                        }),
                                ),
                        )
                        .child(
                            UiNode::new(SurfaceComponent::card())
                                .key("preview_card")
                                .visible(false)
                                .child(UiNode::new(LabelComponent::muted("")).key("preview_label")),
                        )
                        .child(UiNode::new(DividerComponent::horizontal()))
                        .child(UiNode::new(LabelComponent::muted("Ready")).key("status")),
                );
            self.tabs_node = win.tree.find_by_key("tabs");
            self.breadcrumb_node = win.tree.find_by_key("breadcrumb");
            self.list_node = win.tree.find_by_key("file_list");
            self.secondary_list_node = win.tree.find_by_key("secondary_list");
            self.preview_card = win.tree.find_by_key("preview_card");
            self.preview_label = win.tree.find_by_key("preview_label");
            self.status_node = win.tree.find_by_key("status");
            if let Some(lv) = self.list_node {
                win.tree.set_focus(lv);
            }
        }
        self.sync_ui(ctx);
    }

    fn on_command(
        &mut self,
        ctx: &mut dl_kit::runtime::AppContext,
        _: dl_kit::runtime::WindowId,
        cmd: &dl_kit::runtime::CommandId,
    ) -> bool {
        let handled = match cmd.as_str() {
            "files.open_edit" => {
                let selected = self.shared.borrow().selected.clone();
                let Some(path) = selected else { return false };
                if path.is_file() && is_text_editable(&path) {
                    let res = ctx
                        .services
                        .app_launcher
                        .launch_app("dl-edit", &[path.to_string_lossy().into_owned()]);
                    self.shared.borrow_mut().status = match res {
                        Ok(()) => format!(
                            "Opened {} in DL-Edit",
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
                        ),
                        Err(e) => format!("DL-Edit unavailable: {e}"),
                    };
                    true
                } else {
                    false
                }
            }
            "files.new_tab" => {
                let dir = self.shared.borrow().current_dir.clone();
                self.tabs.push(dir);
                self.active_tab = self.tabs.len() - 1;
                true
            }
            "files.toggle_split" => {
                self.split_enabled = !self.split_enabled;
                if self.split_enabled {
                    self.secondary_dir = self.shared.borrow().current_dir.clone();
                }
                true
            }
            "files.move_other_pane" => {
                if !self.split_enabled {
                    self.shared.borrow_mut().status = "Enable Split View first".into();
                    return true;
                }
                let src = self.shared.borrow().selected.clone();
                if let Some(src_p) = src {
                    if let Some(name) = src_p.file_name() {
                        let dst = self.secondary_dir.join(name);
                        let res = fs::rename(&src_p, &dst).map_err(|e| format!("move failed: {e}"));
                        let mut app = self.shared.borrow_mut();
                        app.status = match res {
                            Ok(()) => {
                                app.selected = None;
                                app.reload();
                                format!("Moved to {}", self.secondary_dir.display())
                            }
                            Err(e) => e,
                        };
                    }
                }
                true
            }
            "files.archive" => {
                let sel = self.shared.borrow().selected.clone();
                if let Some(src) = sel {
                    let base = src
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "archive".into());
                    let out = self
                        .shared
                        .borrow()
                        .current_dir
                        .join(format!("{base}.tar.gz"));
                    let res = create_tar_gz(&src, &out);
                    let mut app = self.shared.borrow_mut();
                    app.reload();
                    app.status = match res {
                        Ok(_) => format!("Created {}.tar.gz", base),
                        Err(e) => e,
                    };
                }
                true
            }
            "files.archive_zip" => {
                let sel = self.shared.borrow().selected.clone();
                if let Some(src) = sel {
                    let base = src
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "archive".into());
                    let out = self.shared.borrow().current_dir.join(format!("{base}.zip"));
                    let res = create_zip(&src, &out);
                    let mut app = self.shared.borrow_mut();
                    app.reload();
                    app.status = match res {
                        Ok(n) => format!("Created {}.zip ({n} items)", base),
                        Err(e) => e,
                    };
                } else {
                    self.shared.borrow_mut().status = "Select a file or folder to zip".into();
                }
                true
            }
            "files.extract" => {
                let sel = self.shared.borrow().selected.clone();
                if let Some(arch) = sel {
                    let dest = self.shared.borrow().current_dir.clone();
                    let res = extract_tar_safely(&arch, &dest);
                    let mut app = self.shared.borrow_mut();
                    app.reload();
                    app.status = match res {
                        Ok(n) => format!("Extracted {n} item(s)"),
                        Err(e) => e,
                    };
                }
                true
            }
            "files.new_folder" => {
                let _ = self.shared.borrow_mut().create_new_folder();
                true
            }
            "files.refresh" => {
                self.shared.borrow_mut().reload();
                true
            }
            "files.toggle_hidden" => {
                self.shared.borrow_mut().toggle_hidden();
                true
            }
            "files.sort_size" => {
                self.shared.borrow_mut().toggle_sort();
                true
            }
            "files.parent" => {
                self.shared.borrow_mut().go_parent();
                true
            }
            "files.copy" => self.shared.borrow_mut().set_clipboard(ClipboardOp::Copy),
            "files.cut" => self.shared.borrow_mut().set_clipboard(ClipboardOp::Cut),
            "files.paste" => {
                let _ = self.shared.borrow_mut().paste_clipboard();
                true
            }
            "files.trash" => {
                let trash = env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(env::temp_dir)
                    .join(".local/share/Trash");
                let _ = self.shared.borrow_mut().trash_selected_in(&trash);
                true
            }
            "files.delete" => {
                let _ = self.shared.borrow_mut().delete_selected();
                true
            }
            _ => false,
        };
        if handled {
            self.sync_ui(ctx);
        }
        handled
    }
}

fn main() {
    let start = env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"));
    let runtime = dl_kit::runtime::AppRuntime::new(
        FilesRuntimeApp::new(start),
        dl_kit::runtime::AppConfig {
            app_id: "org.dl.files".into(),
            name: "Files".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        dl_kit::runtime::Environment::default(),
        dl_platform_linux::services::linux_service_registry(),
    );
    if let Err(err) = dl_kit::run_application(runtime, None) {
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
        assert_eq!(app.entries.len(), 2);
        app.toggle_hidden();
        assert_eq!(app.entries.len(), 3);
        app.toggle_sort();
        assert_eq!(app.entries[0].name, "big.txt");
        assert_eq!(app.entries[1].name, "small.txt");

        let f1 = app.create_new_folder().unwrap();
        let f2 = app.create_new_folder().unwrap();
        assert_eq!(f1.file_name().unwrap(), "New Folder");
        assert_eq!(f2.file_name().unwrap(), "New Folder 2");
        app.selected = Some(f2.clone());
        assert_eq!(app.delete_selected().unwrap(), false);
        assert_eq!(app.delete_selected().unwrap(), true);
        assert!(!f2.exists());

        let nonempty = root.join("nonempty");
        fs::create_dir_all(&nonempty).unwrap();
        fs::write(nonempty.join("keep.txt"), b"keep").unwrap();
        app.reload();
        app.selected = Some(nonempty.clone());
        assert_eq!(app.delete_selected().unwrap(), false);
        assert!(app.delete_selected().is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn search_rename_copy_cut_paste_trash_and_preview_work() {
        let root = env::temp_dir().join(format!("dl_files_full_{}", std::process::id()));
        let trash = root.join(".trash");
        let sub = root.join("dest");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&sub).unwrap();
        fs::write(root.join("notes.txt"), b"hello preview\nline two").unwrap();
        fs::write(root.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();

        let mut app = FilesApp::new(root.clone());
        assert_eq!(
            read_text_preview(&root.join("notes.txt")).as_deref(),
            Some("hello preview  |  line two")
        );
        assert_eq!(read_text_preview(&root.join("bin.dat")), None);

        app.set_search_query("NOTES");
        assert_eq!(app.entries.len(), 1);
        app.set_search_query("");
        assert_eq!(app.entries.len(), 3);

        // Rename refuses overwrite and succeeds on fresh name
        app.selected = Some(root.join("notes.txt"));
        assert!(app.rename_selected("bin.dat").is_err());
        let renamed = app.rename_selected("memo.txt").unwrap();
        assert!(renamed.exists() && !root.join("notes.txt").exists());

        // Copy + paste in same dir creates unique name
        assert!(app.set_clipboard(ClipboardOp::Copy));
        let pasted = app.paste_clipboard().unwrap();
        assert_eq!(pasted.file_name().unwrap(), "memo (2).txt");
        assert_eq!(
            fs::read_to_string(&pasted).unwrap(),
            "hello preview\nline two"
        );

        // Cut + paste moves into subdir
        app.selected = Some(pasted.clone());
        assert!(app.set_clipboard(ClipboardOp::Cut));
        app.current_dir = sub.clone();
        app.reload();
        let moved = app.paste_clipboard().unwrap();
        assert_eq!(moved, sub.join("memo (2).txt"));
        assert!(moved.exists() && !pasted.exists());

        // Trash requires two taps and writes .trashinfo
        assert_eq!(app.trash_selected_in(&trash).unwrap(), false);
        assert_eq!(app.trash_selected_in(&trash).unwrap(), true);
        assert!(!moved.exists());
        assert!(trash.join("files/memo (2).txt").exists());
        assert!(trash.join("info/memo (2).txt.trashinfo").exists());

        // MIME typing and safe archive path validation
        assert_eq!(
            mime_type_for(&PathBuf::from("bundle.tar.gz")),
            "application/x-compressed-tar"
        );
        assert_eq!(mime_type_for(&PathBuf::from("readme.md")), "text/plain");
        assert_eq!(mime_type_for(&PathBuf::from("photo.png")), "image/png");
        assert!(is_safe_archive_entry("dir/file.txt"));
        assert!(!is_safe_archive_entry("../escape.txt"));
        assert!(!is_safe_archive_entry("/etc/passwd"));
        assert!(!is_safe_archive_entry("dir/../../escape"));
        assert!(is_text_editable(&PathBuf::from("readme.md")));
        assert!(is_text_editable(&PathBuf::from("config.toml")));
        assert!(!is_text_editable(&PathBuf::from("photo.png")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn retained_files_runtime_executes_commands_and_renders() {
        use dl_kit::runtime::Application;
        let root = env::temp_dir().join(format!("dl_files_rt_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut h = dl_kit::runtime::TestHarness::new(
            FilesRuntimeApp::new(root.clone()),
            dl_core::Size::new(760, 540),
        );
        let wid = h.runtime.ctx.active_window().unwrap();
        {
            let win = h.runtime.ctx.window(wid).unwrap();
            assert!(win.tree.find_by_key("toolbar").is_some());
            assert!(win.tree.find_by_key("breadcrumb").is_some());
            assert!(win.tree.find_by_key("search").is_some());
            assert!(win.tree.find_by_key("file_list").is_some());
            assert!(win.tree.find_by_key("status").is_some());
        }
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &dl_kit::runtime::CommandId::new("files.new_folder")
        ));
        assert!(root.join("New Folder").is_dir());

        // Tabs, split view, pure-Rust .tar.gz create & safe extraction, permissions formatting.
        assert_eq!(format_permissions(0o755), "rwxr-xr-x");
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &dl_kit::runtime::CommandId::new("files.new_tab")
        ));
        assert_eq!(h.runtime.app.tabs.len(), 2);
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &dl_kit::runtime::CommandId::new("files.toggle_split")
        ));
        assert!(h.runtime.app.split_enabled);

        let src_file = root.join("hello.txt");
        fs::write(&src_file, b"archive payload").unwrap();
        let archive = root.join("hello.tar.gz");
        assert_eq!(create_tar_gz(&src_file, &archive).unwrap(), 1);
        let extract_dir = root.join("out");
        assert_eq!(extract_tar_safely(&archive, &extract_dir).unwrap(), 1);
        assert_eq!(
            fs::read_to_string(extract_dir.join("hello.txt")).unwrap(),
            "archive payload"
        );

        // Verify .zip creation and extraction work straight through UI commands.
        h.runtime.app.shared.borrow_mut().selected = Some(src_file.clone());
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &dl_kit::runtime::CommandId::new("files.archive_zip")
        ));
        assert!(root.join("hello.txt.zip").is_file());
        h.runtime.app.shared.borrow_mut().selected = Some(root.join("hello.txt.zip"));
        assert!(h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &dl_kit::runtime::CommandId::new("files.extract")
        ));

        // Pure-Rust .zip round-trip and traversal rejection.
        let zpath = root.join("hello.zip");
        assert_eq!(create_zip(&src_file, &zpath).unwrap(), 1);
        let zout = root.join("zout");
        assert_eq!(extract_tar_safely(&zpath, &zout).unwrap(), 1);
        assert_eq!(
            fs::read_to_string(zout.join("hello.txt")).unwrap(),
            "archive payload"
        );

        let bad_zip = root.join("bad.zip");
        {
            use std::io::Write;
            let f = fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_zip_safely(&bad_zip, &zout).is_err());

        assert!(!h.render().is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
