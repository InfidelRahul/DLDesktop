// SPDX-License-Identifier: MIT OR Apache-2.0
//! Domain model, navigation location types, sorting/grouping policies, MIME
//! classification, pure-Rust image-header dimension probing, and formatting
//! helpers for `dl-files`.

use std::env;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{compiler_fence, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// In-memory secret wrapper that redacts `Debug` output and zeroes its backing
/// buffer on `Drop` or explicit `clear()` (zero external dependencies).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(raw: String) -> Self {
        Self(raw)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        let bytes = unsafe { self.0.as_bytes_mut() };
        for b in bytes.iter_mut() {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.0.clear();
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            f.write_str("Secret(\"\")")
        } else {
            f.write_str("Secret([redacted])")
        }
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Directory(PathBuf),
    Archive {
        archive_path: PathBuf,
        /// Normalized forward-slash internal folder path (`""` for archive root).
        inner_path: String,
    },
    Recent,
    Starred,
    Trash,
    Network,
}

impl Location {
    pub fn display_title(&self) -> String {
        match self {
            Self::Directory(p) => p
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let s = p.to_string_lossy();
                    if s.is_empty() {
                        "/".into()
                    } else {
                        s.into_owned()
                    }
                }),
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                let arch_name = archive_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Archive");
                if inner_path.is_empty() {
                    format!("{arch_name} [Archive]")
                } else {
                    let seg = inner_path
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(inner_path);
                    format!("{seg} — {arch_name}")
                }
            }
            Self::Recent => "Recent".into(),
            Self::Starred => "Starred".into(),
            Self::Trash => "Trash".into(),
            Self::Network => "Network".into(),
        }
    }

    pub fn breadcrumbs(&self) -> Vec<String> {
        match self {
            Self::Directory(p) => {
                let mut out: Vec<String> = p
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                if out.is_empty() {
                    out.push("/".into());
                }
                out
            }
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                let mut out = vec![archive_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Archive")
                    .to_owned()];
                for seg in inner_path
                    .trim_matches('/')
                    .split('/')
                    .filter(|s| !s.is_empty())
                {
                    out.push(seg.to_owned());
                }
                out
            }
            Self::Recent => vec!["Recent".into()],
            Self::Starred => vec!["Starred".into()],
            Self::Trash => vec!["Trash".into()],
            Self::Network => vec!["Network".into()],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    List,
    Grid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Type,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Size => "Size",
            Self::Modified => "Modified",
            Self::Type => "Type",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Size,
            Self::Size => Self::Modified,
            Self::Modified => Self::Type,
            Self::Type => Self::Name,
        }
    }

    pub fn as_key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Modified => "modified",
            Self::Type => "type",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "size" => Self::Size,
            "modified" => Self::Modified,
            "type" => Self::Type,
            _ => Self::Name,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupBy {
    #[default]
    None,
    Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardOp {
    Copy,
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder,
    Document,
    Image,
    Audio,
    Video,
    Archive,
    DiskImage,
    Symlink,
    Other,
}

impl EntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Document => "Document",
            Self::Image => "Image",
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Archive => "Archive",
            Self::DiskImage => "Disk Image",
            Self::Symlink => "Link",
            Self::Other => "File",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryItem {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_archive_entry: bool,
    pub is_trashed: bool,
    pub size_bytes: u64,
    pub modified_epoch_s: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub kind: EntryKind,
    pub trash_original: Option<PathBuf>,
    pub symlink_target: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMetadata {
    pub path: PathBuf,
    pub name: String,
    pub mime: &'static str,
    pub kind: EntryKind,
    pub size_bytes: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub owner_name: String,
    pub group_name: String,
    pub modified_epoch_s: u64,
    pub is_symlink: bool,
    pub symlink_target: Option<PathBuf>,
    pub image_dimensions: Option<(u32, u32)>,
    pub preview: Option<String>,
    pub trash_original: Option<PathBuf>,
}

pub fn classify_entry(path: &Path, is_dir: bool, is_symlink: bool) -> EntryKind {
    if is_symlink && !is_dir {
        return EntryKind::Symlink;
    }
    if is_dir {
        return EntryKind::Folder;
    }
    if is_disk_image_name(path) {
        return EntryKind::DiskImage;
    }
    if is_archive_name(path) {
        return EntryKind::Archive;
    }
    let m = mime_type_for(path);
    if m.starts_with("image/") {
        EntryKind::Image
    } else if m.starts_with("audio/") {
        EntryKind::Audio
    } else if m.starts_with("video/") {
        EntryKind::Video
    } else if is_text_editable(path) || m == "application/pdf" {
        EntryKind::Document
    } else {
        EntryKind::Other
    }
}

pub fn is_archive_name(path: &Path) -> bool {
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    [
        ".zip",
        ".tar",
        ".tar.gz",
        ".tgz",
        ".tar.bz2",
        ".tbz2",
        ".tar.xz",
        ".txz",
        ".tar.zst",
        ".tzst",
        ".tar.lzma",
        ".tlz",
        ".7z",
        ".rar",
        ".gz",
        ".bz2",
        ".xz",
        ".zst",
        ".lzma",
        ".cpio",
        ".7z.001",
        ".zip.001",
        ".part1.rar",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

pub fn is_disk_image_name(path: &Path) -> bool {
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    [".iso", ".img", ".raw", ".dmg", ".squashfs", ".sqfs"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        if bytes.is_multiple_of(1024) {
            format!("{} KB", bytes / 1024)
        } else {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        }
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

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

pub fn system_time_epoch_s(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Formats a Unix epoch timestamp as `YYYY-MM-DD HH:MM` (UTC) with zero external crates.
pub fn format_timestamp(epoch_s: u64) -> String {
    if epoch_s == 0 {
        return "—".into();
    }
    let days = (epoch_s / 86_400) as i64;
    let sod = epoch_s % 86_400;
    let hh = sod / 3_600;
    let mm = (sod % 3_600) / 60;
    // Howard Hinnant civil-from-days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
}

pub fn mime_type_for(path: &Path) -> &'static str {
    if path.is_dir() {
        return "inode/directory";
    }
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    for (suffix, mime) in [
        (".tar.gz", "application/x-compressed-tar"),
        (".tgz", "application/x-compressed-tar"),
        (".tar.bz2", "application/x-bzip-compressed-tar"),
        (".tbz2", "application/x-bzip-compressed-tar"),
        (".tar.xz", "application/x-xz-compressed-tar"),
        (".txz", "application/x-xz-compressed-tar"),
        (".tar.zst", "application/x-zstd-compressed-tar"),
        (".tzst", "application/x-zstd-compressed-tar"),
        (".tar.lzma", "application/x-lzma-compressed-tar"),
        (".tlz", "application/x-lzma-compressed-tar"),
    ] {
        if name.ends_with(suffix) {
            return mime;
        }
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("tar") => "application/x-tar",
        Some("zip") => "application/zip",
        Some("7z") => "application/x-7z-compressed",
        Some("rar") => "application/vnd.rar",
        Some("gz") => "application/gzip",
        Some("bz2") => "application/x-bzip2",
        Some("xz") => "application/x-xz",
        Some("zst") => "application/zstd",
        Some("lzma") => "application/x-lzma",
        Some("iso") => "application/x-iso9660-image",
        Some("img" | "raw") => "application/x-raw-disk-image",
        Some(
            "txt" | "md" | "rs" | "toml" | "json" | "yml" | "yaml" | "sh" | "c" | "cc" | "cpp"
            | "h" | "hpp" | "py" | "js" | "ts" | "css" | "html" | "xml" | "sql" | "ini" | "cfg"
            | "conf" | "log",
        ) => "text/plain",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a" | "opus") => "audio/mpeg",
        Some("mp4" | "mkv" | "webm" | "avi" | "mov") => "video/mp4",
        Some("deb") => "application/vnd.debian.binary-package",
        _ => "application/octet-stream",
    }
}

pub fn is_text_editable(path: &Path) -> bool {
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
}

/// Reads PNG, GIF, BMP, or JPEG pixel dimensions directly from file headers
/// without decoding full images or adding dependencies.
pub fn probe_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = fs::File::open(path).ok()?;
    let mut buf = [0u8; 64 * 1024];
    let n = file.read(&mut buf).ok()?;
    let data = &buf[..n];
    // PNG: 8-byte signature + IHDR chunk (width u32 BE at 16, height u32 BE at 20).
    if data.len() >= 24 && data[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // GIF: GIF87a / GIF89a (width u16 LE at 6, height u16 LE at 8).
    if data.len() >= 10 && (&data[..6] == b"GIF87a" || &data[..6] == b"GIF89a") {
        let w = u16::from_le_bytes([data[6], data[7]]) as u32;
        let h = u16::from_le_bytes([data[8], data[9]]) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }
    // BMP: "BM" header (width i32 LE at 18, height i32 LE at 22).
    if data.len() >= 26 && &data[..2] == b"BM" {
        let w = i32::from_le_bytes([data[18], data[19], data[20], data[21]]).unsigned_abs();
        let h = i32::from_le_bytes([data[22], data[23], data[24], data[25]]).unsigned_abs();
        return (w > 0 && h > 0).then_some((w, h));
    }
    // JPEG: scan SOF0..SOF3 markers for frame dimensions.
    if data.len() >= 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut i = 2usize;
        while i + 9 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = data[i + 1];
            if marker == 0xFF {
                i += 1;
                continue;
            }
            if (0xC0..=0xC3).contains(&marker) {
                let h = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                let w = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if i + 3 >= data.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            if seg_len < 2 {
                break;
            }
            i += 2 + seg_len;
        }
    }
    None
}

pub fn lookup_username(uid: u32) -> String {
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        let target = uid.to_string();
        for line in passwd.lines() {
            let cols: Vec<&str> = line.split(':').collect();
            if cols.len() >= 3 && cols[2] == target {
                return cols[0].to_owned();
            }
        }
    }
    uid.to_string()
}

pub fn lookup_groupname(gid: u32) -> String {
    if let Ok(group) = fs::read_to_string("/etc/group") {
        let target = gid.to_string();
        for line in group.lines() {
            let cols: Vec<&str> = line.split(':').collect();
            if cols.len() >= 3 && cols[2] == target {
                return cols[0].to_owned();
            }
        }
    }
    gid.to_string()
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Resolves standard XDG user folders (`Documents`, `Downloads`, `Pictures`, etc.),
/// honoring `$XDG_CONFIG_HOME/user-dirs.dirs` when configured.
pub fn xdg_user_dir(label: &str) -> PathBuf {
    let home = home_dir();
    let cfg_path = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
        .join("user-dirs.dirs");
    let key = match label {
        "Desktop" => "XDG_DESKTOP_DIR",
        "Documents" => "XDG_DOCUMENTS_DIR",
        "Downloads" => "XDG_DOWNLOAD_DIR",
        "Music" => "XDG_MUSIC_DIR",
        "Pictures" => "XDG_PICTURES_DIR",
        "Videos" => "XDG_VIDEOS_DIR",
        _ => "",
    };
    if !key.is_empty() {
        if let Ok(raw) = fs::read_to_string(&cfg_path) {
            for line in raw.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix(key).and_then(|s| s.strip_prefix('=')) {
                    let val = rest.trim().trim_matches('"');
                    let expanded = if let Some(sub) = val.strip_prefix("$HOME/") {
                        home.join(sub)
                    } else if val == "$HOME" {
                        home.clone()
                    } else {
                        PathBuf::from(val)
                    };
                    if expanded.is_dir() {
                        return expanded;
                    }
                }
            }
        }
    }
    home.join(label)
}

pub fn sort_entries(entries: &mut [DirEntryItem], key: SortKey, order: SortOrder, group: GroupBy) {
    entries.sort_by(|a, b| {
        let dir_cmp = b.is_dir.cmp(&a.is_dir);
        if dir_cmp != std::cmp::Ordering::Equal {
            return dir_cmp;
        }
        if group == GroupBy::Kind {
            let kind_cmp = a.kind.label().cmp(b.kind.label());
            if kind_cmp != std::cmp::Ordering::Equal {
                return kind_cmp;
            }
        }
        let ord = match key {
            SortKey::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
            SortKey::Size => a.size_bytes.cmp(&b.size_bytes).then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            }),
            SortKey::Modified => a.modified_epoch_s.cmp(&b.modified_epoch_s).then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            }),
            SortKey::Type => a.kind.label().cmp(b.kind.label()).then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            }),
        };
        match order {
            SortOrder::Asc => ord,
            SortOrder::Desc => ord.reverse(),
        }
    });
}
