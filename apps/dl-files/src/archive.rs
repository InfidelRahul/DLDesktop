// SPDX-License-Identifier: MIT OR Apache-2.0
//! Capability-detected archive subsystem for `dl-files`.
//!
//! Backends:
//! - In-process pure Rust (always available): `ZIP` (Store/Deflate), `TAR`,
//!   `TAR.GZ`/`TGZ`, `GZIP` (`.gz`).
//! - Runtime-detected host utilities via `Command::arg` (ZERO shell
//!   interpolation): `tar` + `bzip2`/`xz`/`zstd`/`lzma`, `7z`/`7zz`/`7za`,
//!   `bsdtar`, `unrar`, `rar`, `unzip`, `isoinfo`.
//!
//! Unsupported formats or settings (e.g., RAR creation without `rar`, or ZIP
//! password encryption without `7z`/`7zz`) are honestly reported as unavailable
//! and hidden/disabled in the UI.
//!
//! Security:
//! - Rejects path traversal (`..`), absolute paths, backslashes, NUL bytes,
//!   symlinks, and hardlinks.
//! - Canonicalizes extraction destination and verifies every target path stays
//!   strictly inside it.
//! - Enforces entry-count, per-file byte, total extracted byte, and
//!   decompression-ratio limits to defeat archive bombs.
//! - Never executes extracted files.

use std::collections::BTreeSet;
use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::model::SecretString;
use crate::safe_fs::DirFd;

static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct StagingGuard(PathBuf);

impl Drop for StagingGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    TarLzma,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Lzma,
    SevenZip,
    Rar,
    Iso,
}

impl ArchiveFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::TarXz => "TAR.XZ",
            Self::TarZst => "TAR.ZST",
            Self::TarLzma => "TAR.LZMA",
            Self::Gzip => "GZIP",
            Self::Bzip2 => "BZIP2",
            Self::Xz => "XZ",
            Self::Zstd => "ZSTD",
            Self::Lzma => "LZMA",
            Self::SevenZip => "7z",
            Self::Rar => "RAR",
            Self::Iso => "ISO",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::Tar => ".tar",
            Self::TarGz => ".tar.gz",
            Self::TarBz2 => ".tar.bz2",
            Self::TarXz => ".tar.xz",
            Self::TarZst => ".tar.zst",
            Self::TarLzma => ".tar.lzma",
            Self::Gzip => ".gz",
            Self::Bzip2 => ".bz2",
            Self::Xz => ".xz",
            Self::Zstd => ".zst",
            Self::Lzma => ".lzma",
            Self::SevenZip => ".7z",
            Self::Rar => ".rar",
            Self::Iso => ".iso",
        }
    }

    pub fn detect(path: &Path) -> Option<Self> {
        let lower = path
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        for (suffix, fmt) in [
            (".tar.gz", Self::TarGz),
            (".tgz", Self::TarGz),
            (".tar.bz2", Self::TarBz2),
            (".tbz2", Self::TarBz2),
            (".tar.xz", Self::TarXz),
            (".txz", Self::TarXz),
            (".tar.zst", Self::TarZst),
            (".tzst", Self::TarZst),
            (".tar.lzma", Self::TarLzma),
            (".tlz", Self::TarLzma),
            (".7z.001", Self::SevenZip),
            (".zip.001", Self::Zip),
            (".part1.rar", Self::Rar),
        ] {
            if lower.ends_with(suffix) {
                return Some(fmt);
            }
        }
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("zip") => Some(Self::Zip),
            Some("tar") => Some(Self::Tar),
            Some("gz") => Some(Self::Gzip),
            Some("bz2") => Some(Self::Bzip2),
            Some("xz") => Some(Self::Xz),
            Some("zst") => Some(Self::Zstd),
            Some("lzma") => Some(Self::Lzma),
            Some("7z") => Some(Self::SevenZip),
            Some("rar") => Some(Self::Rar),
            Some("iso") => Some(Self::Iso),
            _ => None,
        }
    }

    pub fn creatable_formats() -> &'static [Self] {
        &[
            Self::Zip,
            Self::Tar,
            Self::TarGz,
            Self::TarBz2,
            Self::TarXz,
            Self::TarZst,
            Self::TarLzma,
            Self::SevenZip,
            Self::Gzip,
            Self::Bzip2,
            Self::Xz,
            Self::Zstd,
            Self::Rar,
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatCapabilities {
    pub can_browse: bool,
    pub can_preview: bool,
    pub can_extract: bool,
    pub can_create: bool,
    pub supports_level: bool,
    pub supports_password_read: bool,
    pub supports_password_write: bool,
    pub supports_solid: bool,
    pub supports_multipart: bool,
    pub backend: &'static str,
}

#[derive(Clone, Debug)]
pub struct BackendCapabilities {
    pub tar: Option<PathBuf>,
    pub bzip2: Option<PathBuf>,
    pub xz: Option<PathBuf>,
    pub zstd: Option<PathBuf>,
    pub lzma: Option<PathBuf>,
    pub seven_zip: Option<PathBuf>,
    pub bsdtar: Option<PathBuf>,
    pub unrar: Option<PathBuf>,
    pub rar: Option<PathBuf>,
    pub unzip: Option<PathBuf>,
    pub isoinfo: Option<PathBuf>,
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

impl BackendCapabilities {
    pub fn detect() -> Self {
        let seven_zip = find_in_path("7z")
            .or_else(|| find_in_path("7zz"))
            .or_else(|| find_in_path("7za"));
        Self {
            tar: find_in_path("tar"),
            bzip2: find_in_path("bzip2"),
            xz: find_in_path("xz"),
            zstd: find_in_path("zstd"),
            lzma: find_in_path("lzma"),
            seven_zip,
            bsdtar: find_in_path("bsdtar"),
            unrar: find_in_path("unrar"),
            rar: find_in_path("rar"),
            unzip: find_in_path("unzip"),
            isoinfo: find_in_path("isoinfo"),
        }
    }

    pub fn for_format(&self, fmt: ArchiveFormat) -> FormatCapabilities {
        let has_7z = self.seven_zip.is_some();
        let has_bsdtar = self.bsdtar.is_some();
        let has_tar = self.tar.is_some();
        match fmt {
            ArchiveFormat::Zip => FormatCapabilities {
                can_browse: true,
                can_preview: true,
                can_extract: true,
                can_create: true,
                supports_level: true,
                supports_password_read: has_7z || self.unzip.is_some(),
                supports_password_write: has_7z,
                supports_solid: false,
                supports_multipart: has_7z,
                backend: if has_7z {
                    "pure-rust + 7z"
                } else {
                    "pure-rust"
                },
            },
            ArchiveFormat::Tar => FormatCapabilities {
                can_browse: true,
                can_preview: true,
                can_extract: true,
                can_create: true,
                supports_level: false,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: "pure-rust",
            },
            ArchiveFormat::TarGz => FormatCapabilities {
                can_browse: true,
                can_preview: true,
                can_extract: true,
                can_create: true,
                supports_level: true,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: "pure-rust",
            },
            ArchiveFormat::Gzip => FormatCapabilities {
                can_browse: true,
                can_preview: true,
                can_extract: true,
                can_create: true,
                supports_level: true,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: "pure-rust",
            },
            ArchiveFormat::TarBz2 => FormatCapabilities {
                can_browse: has_tar && self.bzip2.is_some() || has_bsdtar,
                can_preview: has_tar && self.bzip2.is_some(),
                can_extract: has_tar && self.bzip2.is_some() || has_bsdtar,
                can_create: has_tar && self.bzip2.is_some(),
                supports_level: false,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if has_tar && self.bzip2.is_some() {
                    "tar + bzip2"
                } else if has_bsdtar {
                    "bsdtar"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::TarXz => FormatCapabilities {
                can_browse: has_tar && self.xz.is_some() || has_bsdtar,
                can_preview: has_tar && self.xz.is_some(),
                can_extract: has_tar && self.xz.is_some() || has_bsdtar,
                can_create: has_tar && self.xz.is_some(),
                supports_level: false,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if has_tar && self.xz.is_some() {
                    "tar + xz"
                } else if has_bsdtar {
                    "bsdtar"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::TarZst => FormatCapabilities {
                can_browse: has_tar && self.zstd.is_some() || has_bsdtar,
                can_preview: has_tar && self.zstd.is_some(),
                can_extract: has_tar && self.zstd.is_some() || has_bsdtar,
                can_create: has_tar && self.zstd.is_some(),
                supports_level: false,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if has_tar && self.zstd.is_some() {
                    "tar + zstd"
                } else if has_bsdtar {
                    "bsdtar"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::TarLzma => FormatCapabilities {
                can_browse: has_tar && self.lzma.is_some() || has_bsdtar,
                can_preview: has_tar && self.lzma.is_some(),
                can_extract: has_tar && self.lzma.is_some() || has_bsdtar,
                can_create: has_tar && self.lzma.is_some(),
                supports_level: false,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if has_tar && self.lzma.is_some() {
                    "tar + lzma"
                } else if has_bsdtar {
                    "bsdtar"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::Bzip2 => FormatCapabilities {
                can_browse: self.bzip2.is_some(),
                can_preview: self.bzip2.is_some(),
                can_extract: self.bzip2.is_some(),
                can_create: self.bzip2.is_some(),
                supports_level: true,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if self.bzip2.is_some() {
                    "bzip2"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::Xz => FormatCapabilities {
                can_browse: self.xz.is_some(),
                can_preview: self.xz.is_some(),
                can_extract: self.xz.is_some(),
                can_create: self.xz.is_some(),
                supports_level: true,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if self.xz.is_some() {
                    "xz"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::Zstd => FormatCapabilities {
                can_browse: self.zstd.is_some(),
                can_preview: self.zstd.is_some(),
                can_extract: self.zstd.is_some(),
                can_create: self.zstd.is_some(),
                supports_level: true,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if self.zstd.is_some() {
                    "zstd"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::Lzma => FormatCapabilities {
                can_browse: self.lzma.is_some(),
                can_preview: self.lzma.is_some(),
                can_extract: self.lzma.is_some(),
                can_create: self.lzma.is_some(),
                supports_level: true,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if self.lzma.is_some() {
                    "lzma"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::SevenZip => FormatCapabilities {
                can_browse: has_7z || has_bsdtar,
                can_preview: has_7z,
                can_extract: has_7z || has_bsdtar,
                can_create: has_7z,
                supports_level: has_7z,
                supports_password_read: has_7z,
                supports_password_write: has_7z,
                supports_solid: has_7z,
                supports_multipart: has_7z,
                backend: if has_7z {
                    "7z"
                } else if has_bsdtar {
                    "bsdtar"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::Rar => FormatCapabilities {
                can_browse: self.unrar.is_some() || has_7z || has_bsdtar,
                can_preview: self.unrar.is_some() || has_7z,
                can_extract: self.unrar.is_some() || has_7z || has_bsdtar,
                can_create: self.rar.is_some(),
                supports_level: self.rar.is_some(),
                supports_password_read: self.unrar.is_some() || has_7z,
                supports_password_write: self.rar.is_some(),
                supports_solid: self.rar.is_some(),
                supports_multipart: self.unrar.is_some() || has_7z,
                backend: if self.rar.is_some() {
                    "rar"
                } else if self.unrar.is_some() {
                    "unrar (extract-only)"
                } else if has_7z {
                    "7z (extract-only)"
                } else if has_bsdtar {
                    "bsdtar (extract-only)"
                } else {
                    "unavailable"
                },
            },
            ArchiveFormat::Iso => FormatCapabilities {
                can_browse: has_7z || has_bsdtar || self.isoinfo.is_some(),
                can_preview: has_7z,
                can_extract: has_7z || has_bsdtar,
                can_create: false,
                supports_level: false,
                supports_password_read: false,
                supports_password_write: false,
                supports_solid: false,
                supports_multipart: false,
                backend: if has_7z {
                    "7z (archive browse)"
                } else if has_bsdtar {
                    "bsdtar (archive browse)"
                } else if self.isoinfo.is_some() {
                    "isoinfo (list-only)"
                } else {
                    "unavailable"
                },
            },
        }
    }

    pub fn summary_line(&self) -> String {
        let mut list = vec!["ZIP", "TAR", "TAR.GZ", "GZIP"];
        if self.tar.is_some() && self.bzip2.is_some() {
            list.push("TAR.BZ2");
        }
        if self.tar.is_some() && self.xz.is_some() {
            list.push("TAR.XZ");
        }
        if self.tar.is_some() && self.zstd.is_some() {
            list.push("TAR.ZST");
        }
        if self.seven_zip.is_some() {
            list.push("7z");
        }
        if self.unrar.is_some() || self.rar.is_some() || self.seven_zip.is_some() {
            list.push("RAR(ro)");
        }
        list.join(", ")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ArchiveSecurityLimits {
    pub max_entries: usize,
    pub max_depth: usize,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_ratio: u64,
    pub max_preview_bytes: usize,
}

impl Default for ArchiveSecurityLimits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            max_depth: 32,
            max_entry_bytes: 512 * 1024 * 1024,
            max_total_bytes: 2 * 1024 * 1024 * 1024,
            max_ratio: 100,
            max_preview_bytes: 64 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// Clean normalized forward-slash relative path inside the archive.
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub compressed_bytes: u64,
    pub encrypted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveInfo {
    pub format: ArchiveFormat,
    pub file_size: u64,
    pub entry_count: usize,
    pub total_uncompressed: u64,
    pub encrypted: bool,
    pub backend: &'static str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ConflictPolicy {
    #[default]
    KeepBoth,
    Replace,
    Skip,
}

#[derive(Clone, Debug)]
pub struct ExtractOptions {
    pub dest_dir: PathBuf,
    /// If `Some`, extracts only entries matching these archive paths (or folder prefixes).
    pub selected: Option<Vec<String>>,
    pub password: Option<SecretString>,
    pub conflict: ConflictPolicy,
    pub limits: ArchiveSecurityLimits,
}

#[derive(Clone, Debug)]
pub struct CompressOptions {
    pub format: ArchiveFormat,
    pub output_path: PathBuf,
    /// Compression level `0..=9` (honored only when format/backend supports it).
    pub level: u8,
    pub password: Option<SecretString>,
    pub solid: bool,
}

/// Validates that an archive entry path cannot escape the extraction directory.
pub fn is_safe_archive_entry(entry: &str) -> bool {
    if entry.is_empty()
        || entry.starts_with('/')
        || entry.starts_with('\\')
        || entry.contains('\0')
        || entry.contains('\\')
        || entry.chars().any(char::is_control)
    {
        return false;
    }
    let bytes = entry.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    !Path::new(entry).components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

fn check_depth(clean: &str, limits: &ArchiveSecurityLimits) -> Result<(), String> {
    let depth = clean.split('/').filter(|s| !s.is_empty()).count();
    if depth > limits.max_depth {
        return Err(format!(
            "Refusing archive member exceeding maximum nesting depth ({})",
            limits.max_depth
        ));
    }
    Ok(())
}

fn normalize_inner_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    parts.join("/")
}

fn check_ratio(
    compressed: u64,
    uncompressed: u64,
    limits: &ArchiveSecurityLimits,
) -> Result<(), String> {
    if uncompressed > limits.max_entry_bytes {
        return Err(format!(
            "Archive member exceeds maximum allowed file size ({} bytes)",
            limits.max_entry_bytes
        ));
    }
    if compressed > 0 && uncompressed > 1024 * 1024 && uncompressed / compressed > limits.max_ratio
    {
        return Err(format!(
            "Refusing potential archive bomb (compression ratio exceeds {}:1)",
            limits.max_ratio
        ));
    }
    Ok(())
}

fn unique_name_in_dir(dir_fd: &DirFd, fname: &str) -> String {
    if !dir_fd.exists_nofollow(fname) {
        return fname.to_owned();
    }
    let p = Path::new(fname);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(fname);
    let ext = p.extension().and_then(|s| s.to_str());
    for n in 2..=9999 {
        let cand = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
            _ => format!("{stem} ({n})"),
        };
        if !dir_fd.exists_nofollow(&cand) {
            return cand;
        }
    }
    format!("{fname}_{}", NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed))
}

/// Resolves and opens the parent directory FD relative to `dest_fd` without
/// following any symlink component at any depth (defeats TOCTOU races).
fn open_safe_target(
    dest_fd: &DirFd,
    rel: &str,
    is_dir: bool,
    policy: ConflictPolicy,
    limits: &ArchiveSecurityLimits,
) -> Result<Option<(DirFd, String)>, String> {
    if !is_safe_archive_entry(rel) {
        return Err(format!("Refusing unsafe archive member: {rel}"));
    }
    let clean = normalize_inner_path(rel);
    if clean.is_empty() {
        return Ok(None);
    }
    check_depth(&clean, limits)?;
    if is_dir {
        let mut cur = dest_fd
            .open_or_create_subdir(clean.split('/').next().unwrap_or(&clean))
            .map_err(|e| format!("mkdir {clean}: {e}"))?;
        for seg in clean.split('/').skip(1).filter(|s| !s.is_empty()) {
            cur = cur
                .open_or_create_subdir(seg)
                .map_err(|e| format!("mkdir {seg}: {e}"))?;
        }
        return Ok(Some((cur, String::new())));
    }
    let (parent_fd, fname) = dest_fd
        .open_parent_nofollow_create(Path::new(&clean))
        .map_err(|e| format!("Refusing unsafe archive path ({rel}): {e}"))?;
    let final_name = if parent_fd.exists_nofollow(&fname) {
        match policy {
            ConflictPolicy::Skip => return Ok(None),
            ConflictPolicy::KeepBoth => unique_name_in_dir(&parent_fd, &fname),
            ConflictPolicy::Replace => fname,
        }
    } else {
        fname
    };
    Ok(Some((parent_fd, final_name)))
}

fn create_staging_dir(dest_canon: &Path) -> Result<StagingGuard, String> {
    use std::os::unix::fs::DirBuilderExt;
    let parent = dest_canon.parent().unwrap_or(dest_canon);
    let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!(".dl_extract_stage_{}_{seq}", std::process::id());
    let path = parent.join(&name);
    let mut b = fs::DirBuilder::new();
    b.mode(0o700);
    if b.create(&path).is_err() {
        // Fall back inside dest_canon when parent directory is read-only.
        let inner = dest_canon.join(&name);
        let mut b2 = fs::DirBuilder::new();
        b2.mode(0o700);
        b2.create(&inner)
            .map_err(|e| format!("create extraction staging dir: {e}"))?;
        return Ok(StagingGuard(inner));
    }
    Ok(StagingGuard(path))
}

fn wait_child_cancellable(
    child: &mut std::process::Child,
    cancel: &AtomicBool,
    label: &str,
) -> Result<std::process::ExitStatus, String> {
    loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Extraction cancelled".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("{label} wait failed: {e}")),
        }
    }
}

/// Validates a staged extraction tree contains zero symlinks, special files,
/// excessive depth/entry-count/bytes, then safely moves regular files into
/// `dest_fd` using `openat`/`O_NOFOLLOW`.
fn commit_staged_tree(
    stage_root: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut stack = vec![(stage_root.to_path_buf(), 0usize)];
    let mut total_bytes = 0u64;
    while let Some((dir, depth)) = stack.pop() {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".into());
        }
        if depth > opts.limits.max_depth {
            return Err(format!(
                "Refusing staged archive exceeding maximum depth ({})",
                opts.limits.max_depth
            ));
        }
        let rd = fs::read_dir(&dir).map_err(|e| format!("read staging dir: {e}"))?;
        for entry in rd {
            let e = entry.map_err(|err| format!("staging entry: {err}"))?;
            let p = e.path();
            let meta = fs::symlink_metadata(&p).map_err(|err| format!("stat staged: {err}"))?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                return Err("Refusing symlink created during archive extraction".into());
            }
            if ft.is_dir() {
                dirs.push(p.clone());
                stack.push((p, depth + 1));
            } else if ft.is_file() {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() > 1 {
                    return Err("Refusing hardlink created during archive extraction".into());
                }
                if meta.len() > opts.limits.max_entry_bytes {
                    return Err("Extracted member exceeds maximum file size".into());
                }
                total_bytes = total_bytes
                    .checked_add(meta.len())
                    .ok_or("Total extracted size overflow")?;
                if total_bytes > opts.limits.max_total_bytes {
                    return Err("Archive exceeds total extracted size limit".into());
                }
                files.push(p);
            } else {
                return Err("Refusing special device/FIFO created during extraction".into());
            }
            if files.len() + dirs.len() > opts.limits.max_entries {
                return Err(format!(
                    "Archive exceeds maximum entry count ({})",
                    opts.limits.max_entries
                ));
            }
        }
    }
    let total = files.len() + dirs.len();
    let mut moved = 0usize;
    for d in &dirs {
        let rel = d
            .strip_prefix(stage_root)
            .map_err(|_| "invalid staged dir")?
            .to_string_lossy()
            .replace('\\', "/");
        if open_safe_target(dest_fd, &rel, true, opts.conflict, &opts.limits)?.is_some() {
            moved += 1;
        }
    }
    for f in &files {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".into());
        }
        let rel = f
            .strip_prefix(stage_root)
            .map_err(|_| "invalid staged file")?
            .to_string_lossy()
            .replace('\\', "/");
        let Some((parent_fd, fname)) =
            open_safe_target(dest_fd, &rel, false, opts.conflict, &opts.limits)?
        else {
            continue;
        };
        let mut src_f = File::open(f).map_err(|e| format!("open staged file: {e}"))?;
        let mut dst_f = parent_fd
            .create_file_nofollow(&fname, opts.conflict == ConflictPolicy::Replace, 0o644)
            .map_err(|e| format!("create output {rel}: {e}"))?;
        if let Err(e) = io::copy(&mut src_f, &mut dst_f) {
            drop(dst_f);
            let _ = parent_fd.unlink_nofollow(&fname);
            return Err(format!("commit staged file {rel}: {e}"));
        }
        moved += 1;
        on_progress(moved, total, &rel);
    }
    Ok(moved)
}

fn entry_selected(entry_path: &str, selected: Option<&[String]>) -> bool {
    let Some(sel) = selected else {
        return true;
    };
    let clean = normalize_inner_path(entry_path);
    sel.iter().any(|s| {
        let sc = normalize_inner_path(s);
        clean == sc || clean.starts_with(&format!("{sc}/"))
    })
}

fn single_stream_output_name(archive: &Path) -> String {
    archive
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("extracted")
        .to_owned()
}

/// Lists archive entries **without extracting the archive**.
pub fn list_archive_entries(
    archive: &Path,
    caps: &BackendCapabilities,
    password: Option<&str>,
    limits: ArchiveSecurityLimits,
) -> Result<(ArchiveInfo, Vec<ArchiveEntry>), String> {
    let fmt = ArchiveFormat::detect(archive)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive.display()))?;
    let fcap = caps.for_format(fmt);
    if !fcap.can_browse {
        return Err(format!(
            "{} browsing requires an unavailable system backend ({})",
            fmt.label(),
            fcap.backend
        ));
    }
    let file_size = fs::metadata(archive)
        .map_err(|e| format!("stat archive {}: {e}", archive.display()))?
        .len();

    let entries = match fmt {
        ArchiveFormat::Zip => list_zip(archive, limits)?,
        ArchiveFormat::Tar => list_tar_plain(archive, limits)?,
        ArchiveFormat::TarGz => list_tar_gz(archive, limits)?,
        ArchiveFormat::Gzip
        | ArchiveFormat::Bzip2
        | ArchiveFormat::Xz
        | ArchiveFormat::Zstd
        | ArchiveFormat::Lzma => {
            vec![ArchiveEntry {
                path: single_stream_output_name(archive),
                is_dir: false,
                size_bytes: 0,
                compressed_bytes: file_size,
                encrypted: false,
            }]
        }
        ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst
        | ArchiveFormat::TarLzma => {
            if let Some(ref tar_bin) = caps.tar {
                list_via_tar(tar_bin, archive, limits)?
            } else if let Some(ref bsdtar) = caps.bsdtar {
                list_via_tar(bsdtar, archive, limits)?
            } else {
                return Err(format!("No backend available to list {}", fmt.label()));
            }
        }
        ArchiveFormat::SevenZip | ArchiveFormat::Rar | ArchiveFormat::Iso => {
            if let Some(ref sz) = caps.seven_zip {
                list_via_7z(sz, archive, password, limits)?
            } else if let (ArchiveFormat::Rar, Some(ref unrar)) = (fmt, &caps.unrar) {
                list_via_unrar(unrar, archive, password, limits)?
            } else if let Some(ref bsdtar) = caps.bsdtar {
                list_via_tar(bsdtar, archive, limits)?
            } else if let (ArchiveFormat::Iso, Some(ref isoinfo)) = (fmt, &caps.isoinfo) {
                list_via_isoinfo(isoinfo, archive, limits)?
            } else {
                return Err(format!("No backend installed to browse {}", fmt.label()));
            }
        }
    };

    let encrypted = entries.iter().any(|e| e.encrypted);
    let total_uncompressed = entries
        .iter()
        .map(|e| e.size_bytes)
        .fold(0u64, u64::saturating_add);
    Ok((
        ArchiveInfo {
            format: fmt,
            file_size,
            entry_count: entries.len(),
            total_uncompressed,
            encrypted,
            backend: fcap.backend,
        },
        entries,
    ))
}

/// Projects flat `ArchiveEntry` paths into direct children of `inner_path`
/// so users can browse nested folders inside any archive like ordinary dirs.
pub fn list_virtual_folder(entries: &[ArchiveEntry], inner_path: &str) -> Vec<ArchiveEntry> {
    let prefix = normalize_inner_path(inner_path);
    let prefix_slash = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}/")
    };
    let mut seen_dirs = BTreeSet::new();
    let mut out = Vec::new();
    for e in entries {
        let norm = normalize_inner_path(&e.path);
        if norm.is_empty() {
            continue;
        }
        let Some(rest) = norm.strip_prefix(&prefix_slash) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if let Some((head, _tail)) = rest.split_once('/') {
            if seen_dirs.insert(head.to_owned()) {
                let dir_path = if prefix_slash.is_empty() {
                    head.to_owned()
                } else {
                    format!("{prefix_slash}{head}")
                };
                out.push(ArchiveEntry {
                    path: dir_path,
                    is_dir: true,
                    size_bytes: 0,
                    compressed_bytes: 0,
                    encrypted: false,
                });
            }
        } else if e.is_dir {
            if seen_dirs.insert(rest.to_owned()) {
                out.push(ArchiveEntry {
                    path: norm,
                    is_dir: true,
                    size_bytes: 0,
                    compressed_bytes: 0,
                    encrypted: e.encrypted,
                });
            }
        } else {
            out.push(ArchiveEntry {
                path: norm,
                is_dir: false,
                size_bytes: e.size_bytes,
                compressed_bytes: e.compressed_bytes,
                encrypted: e.encrypted,
            });
        }
    }
    out.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            a.path
                .to_ascii_lowercase()
                .cmp(&b.path.to_ascii_lowercase())
        })
    });
    out
}

/// Previews a single UTF-8 text entry inside an archive without extracting the
/// full archive (capped at `limits.max_preview_bytes`).
pub fn preview_archive_entry(
    archive: &Path,
    entry_path: &str,
    caps: &BackendCapabilities,
    password: Option<&str>,
    limits: ArchiveSecurityLimits,
) -> Result<String, String> {
    if !is_safe_archive_entry(entry_path) {
        return Err("Refusing unsafe archive entry path".into());
    }
    let fmt = ArchiveFormat::detect(archive).ok_or("Unsupported archive format")?;
    let target = normalize_inner_path(entry_path);
    let mut buf = Vec::new();
    match fmt {
        ArchiveFormat::Zip => {
            let f = File::open(archive).map_err(|e| format!("open zip: {e}"))?;
            let mut z = zip::ZipArchive::new(f).map_err(|e| format!("invalid zip: {e}"))?;
            let mut is_enc = false;
            for i in 0..z.len() {
                let e = z
                    .by_index_raw(i)
                    .map_err(|err| format!("zip entry: {err}"))?;
                if normalize_inner_path(e.name()) == target {
                    is_enc = e.encrypted();
                    break;
                }
            }
            if is_enc {
                let Some(pw) = password.filter(|s| !s.is_empty()) else {
                    return Err("Encrypted ZIP entry; password required".into());
                };
                if let Some(ref sz) = caps.seven_zip {
                    let mut cmd = Command::new(sz);
                    cmd.arg("x")
                        .arg("-so")
                        .arg(format!("-p{pw}"))
                        .arg("--")
                        .arg(archive)
                        .arg(&target);
                    let out = cmd
                        .output()
                        .map_err(|e| format!("7z preview failed: {e}"))?;
                    if !out.status.success() {
                        return Err("Incorrect password or 7z preview failed".into());
                    }
                    buf = out.stdout;
                    buf.truncate(limits.max_preview_bytes);
                } else if let Some(ref unzip) = caps.unzip {
                    let out = Command::new(unzip)
                        .arg("-p")
                        .arg("-P")
                        .arg(pw)
                        .arg("--")
                        .arg(archive)
                        .arg(&target)
                        .output()
                        .map_err(|e| format!("unzip preview failed: {e}"))?;
                    if !out.status.success() {
                        return Err("Incorrect password or unzip preview failed".into());
                    }
                    buf = out.stdout;
                    buf.truncate(limits.max_preview_bytes);
                } else {
                    return Err("Encrypted ZIP preview requires 7z or unzip".into());
                }
            } else {
                for i in 0..z.len() {
                    let e = z.by_index(i).map_err(|err| format!("zip entry: {err}"))?;
                    if normalize_inner_path(e.name()) == target {
                        e.take(limits.max_preview_bytes as u64)
                            .read_to_end(&mut buf)
                            .map_err(|err| format!("read zip entry: {err}"))?;
                        break;
                    }
                }
            }
        }
        ArchiveFormat::Tar => {
            let f = File::open(archive).map_err(|e| format!("open tar: {e}"))?;
            let mut ar = tar::Archive::new(f);
            for item in ar.entries().map_err(|e| format!("read tar: {e}"))? {
                let e = item.map_err(|err| format!("tar entry: {err}"))?;
                let p = e.path().map_err(|err| format!("tar path: {err}"))?;
                if normalize_inner_path(&p.to_string_lossy()) == target {
                    e.take(limits.max_preview_bytes as u64)
                        .read_to_end(&mut buf)
                        .map_err(|err| format!("read tar entry: {err}"))?;
                    break;
                }
            }
        }
        ArchiveFormat::TarGz => {
            let f = File::open(archive).map_err(|e| format!("open tar.gz: {e}"))?;
            let dec = flate2::read::GzDecoder::new(f);
            let mut ar = tar::Archive::new(dec);
            for item in ar.entries().map_err(|e| format!("read tar.gz: {e}"))? {
                let e = item.map_err(|err| format!("tar entry: {err}"))?;
                let p = e.path().map_err(|err| format!("tar path: {err}"))?;
                if normalize_inner_path(&p.to_string_lossy()) == target {
                    e.take(limits.max_preview_bytes as u64)
                        .read_to_end(&mut buf)
                        .map_err(|err| format!("read tar entry: {err}"))?;
                    break;
                }
            }
        }
        ArchiveFormat::Gzip => {
            let f = File::open(archive).map_err(|e| format!("open gzip: {e}"))?;
            flate2::read::GzDecoder::new(f)
                .take(limits.max_preview_bytes as u64)
                .read_to_end(&mut buf)
                .map_err(|e| format!("read gzip: {e}"))?;
        }
        ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd | ArchiveFormat::Lzma => {
            let bin = match fmt {
                ArchiveFormat::Bzip2 => caps.bzip2.as_ref(),
                ArchiveFormat::Xz => caps.xz.as_ref(),
                ArchiveFormat::Zstd => caps.zstd.as_ref(),
                ArchiveFormat::Lzma => caps.lzma.as_ref(),
                _ => None,
            }
            .ok_or_else(|| format!("Preview unavailable for {}", fmt.label()))?;
            let mut child = Command::new(bin)
                .arg("-dc")
                .arg("--")
                .arg(archive)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("preview spawn failed: {e}"))?;
            if let Some(stdout) = child.stdout.take() {
                let _ = stdout
                    .take(limits.max_preview_bytes as u64)
                    .read_to_end(&mut buf);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst
        | ArchiveFormat::TarLzma => {
            let tar_bin = caps
                .tar
                .as_ref()
                .ok_or_else(|| format!("Preview unavailable for {}", fmt.label()))?;
            let entries = list_via_tar(tar_bin, archive, limits)?;
            let found = entries
                .iter()
                .find(|e| normalize_inner_path(&e.path) == target)
                .ok_or("Archive entry not found")?;
            if found.is_dir {
                return Err("Cannot preview a directory".into());
            }
            let mut child = Command::new(tar_bin)
                .arg("-xOf")
                .arg(archive)
                .arg("--")
                .arg(&target)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("tar preview spawn failed: {e}"))?;
            if let Some(stdout) = child.stdout.take() {
                let _ = stdout
                    .take(limits.max_preview_bytes as u64)
                    .read_to_end(&mut buf);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        ArchiveFormat::SevenZip | ArchiveFormat::Rar | ArchiveFormat::Iso => {
            if let Some(ref sz) = caps.seven_zip {
                let mut cmd = Command::new(sz);
                cmd.arg("x").arg("-so");
                if let Some(pw) = password {
                    cmd.arg(format!("-p{pw}"));
                } else {
                    cmd.arg("-p");
                }
                cmd.arg("--").arg(archive).arg(&target);
                let out = cmd
                    .output()
                    .map_err(|e| format!("7z preview failed: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "7z preview failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                buf = out.stdout;
                buf.truncate(limits.max_preview_bytes);
            } else if let (ArchiveFormat::Rar, Some(ref unrar)) = (fmt, &caps.unrar) {
                let mut cmd = Command::new(unrar);
                cmd.arg("p").arg("-inul");
                if let Some(pw) = password {
                    cmd.arg(format!("-p{pw}"));
                } else {
                    cmd.arg("-p-");
                }
                cmd.arg("--").arg(archive).arg(&target);
                let out = cmd
                    .output()
                    .map_err(|e| format!("unrar preview failed: {e}"))?;
                if !out.status.success() {
                    return Err("unrar preview failed or password required".into());
                }
                buf = out.stdout;
                buf.truncate(limits.max_preview_bytes);
            } else {
                return Err(format!("Preview unavailable for {}", fmt.label()));
            }
        }
    }
    if buf.is_empty() || buf.contains(&0) {
        return Err("Binary or empty archive member (no text preview)".into());
    }
    Ok(String::from_utf8_lossy(&buf)
        .lines()
        .take(12)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn list_zip(archive: &Path, limits: ArchiveSecurityLimits) -> Result<Vec<ArchiveEntry>, String> {
    let f = File::open(archive).map_err(|e| format!("open zip: {e}"))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Invalid or corrupt ZIP: {e}"))?;
    if z.len() > limits.max_entries {
        return Err(format!(
            "Archive exceeds maximum entry count ({})",
            limits.max_entries
        ));
    }
    let mut out = Vec::with_capacity(z.len().min(256));
    for i in 0..z.len() {
        let e = z
            .by_index_raw(i)
            .map_err(|err| format!("zip entry: {err}"))?;
        let raw_name = e.name().to_owned();
        if !is_safe_archive_entry(&raw_name) {
            return Err(format!("Refusing unsafe zip member: {raw_name}"));
        }
        out.push(ArchiveEntry {
            path: normalize_inner_path(&raw_name),
            is_dir: e.is_dir(),
            size_bytes: e.size(),
            compressed_bytes: e.compressed_size(),
            encrypted: e.encrypted(),
        });
    }
    Ok(out)
}

fn list_tar_plain(
    archive: &Path,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let f = File::open(archive).map_err(|e| format!("open tar: {e}"))?;
    list_tar_reader(f, limits)
}

fn list_tar_gz(archive: &Path, limits: ArchiveSecurityLimits) -> Result<Vec<ArchiveEntry>, String> {
    let f = File::open(archive).map_err(|e| format!("open tar.gz: {e}"))?;
    list_tar_reader(flate2::read::GzDecoder::new(f), limits)
}

fn list_tar_reader<R: Read>(
    reader: R,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let mut ar = tar::Archive::new(reader);
    let mut out = Vec::new();
    for item in ar
        .entries()
        .map_err(|e| format!("Invalid or corrupt TAR: {e}"))?
    {
        if out.len() >= limits.max_entries {
            return Err(format!(
                "Archive exceeds maximum entry count ({})",
                limits.max_entries
            ));
        }
        let e = item.map_err(|err| format!("bad tar entry: {err}"))?;
        let etype = e.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            continue;
        }
        let rel = e
            .path()
            .map_err(|err| format!("bad tar path: {err}"))?
            .to_string_lossy()
            .into_owned();
        if !is_safe_archive_entry(&rel) {
            return Err(format!("Refusing unsafe tar member: {rel}"));
        }
        out.push(ArchiveEntry {
            path: normalize_inner_path(&rel),
            is_dir: etype.is_dir(),
            size_bytes: e.size(),
            compressed_bytes: e.size(),
            encrypted: false,
        });
    }
    Ok(out)
}

fn list_via_tar(
    bin: &Path,
    archive: &Path,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let out = Command::new(bin)
        .arg("-tvf")
        .arg(archive)
        .output()
        .map_err(|e| format!("tar list failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Invalid archive: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let mut entries = Vec::new();
    let mut total_size = 0u64;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.trim().is_empty() {
            continue;
        }
        if entries.len() >= limits.max_entries {
            return Err(format!(
                "Archive exceeds maximum entry count ({})",
                limits.max_entries
            ));
        }
        let type_ch = line.chars().next().unwrap_or('-');
        if matches!(type_ch, 'l' | 'h' | 'b' | 'c' | 'p' | 's') {
            return Err(
                "Refusing symlink, hardlink, or special device member in tar archive".into(),
            );
        }
        let cols: Vec<&str> = line.split_whitespace().take(6).collect();
        let (size_bytes, raw_name) = if cols.len() >= 6 {
            let sz = cols[2].parse::<u64>().unwrap_or(0);
            let name_part = line
                .split_once(cols[4])
                .map(|(_, rest)| rest.trim_start())
                .unwrap_or(cols[5]);
            (sz, name_part)
        } else {
            (0, line.trim())
        };
        let path_part = raw_name.split(" -> ").next().unwrap_or(raw_name).trim();
        let path_part = path_part
            .split(" link to ")
            .next()
            .unwrap_or(path_part)
            .trim();
        if path_part.is_empty() {
            continue;
        }
        if !is_safe_archive_entry(path_part) {
            return Err(format!("Refusing unsafe archive member: {path_part}"));
        }
        let clean = normalize_inner_path(path_part);
        check_depth(&clean, &limits)?;
        if size_bytes > limits.max_entry_bytes {
            return Err(format!(
                "Archive member exceeds maximum allowed file size ({} bytes)",
                limits.max_entry_bytes
            ));
        }
        total_size = total_size
            .checked_add(size_bytes)
            .ok_or("Total archive size overflow")?;
        if total_size > limits.max_total_bytes {
            return Err("Archive exceeds total extracted size limit".into());
        }
        entries.push(ArchiveEntry {
            path: clean,
            is_dir: type_ch == 'd' || path_part.ends_with('/'),
            size_bytes,
            compressed_bytes: 0,
            encrypted: false,
        });
    }
    Ok(entries)
}

fn list_via_7z(
    bin: &Path,
    archive: &Path,
    password: Option<&str>,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let mut cmd = Command::new(bin);
    cmd.arg("l").arg("-slt");
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    cmd.arg("--").arg(archive);
    let out = cmd.output().map_err(|e| format!("7z list failed: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.to_ascii_lowercase().contains("password") {
            return Err("Password required or incorrect password".into());
        }
        return Err(format!("7z list failed: {}", stderr.trim()));
    }
    let mut entries = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_dir = false;
    let mut cur_size = 0u64;
    let mut cur_packed = 0u64;
    let mut cur_enc = false;
    let mut cur_link = false;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut in_entries = false;
    let flush = |entries: &mut Vec<ArchiveEntry>,
                 cur_path: &mut Option<String>,
                 cur_dir: &mut bool,
                 cur_size: &mut u64,
                 cur_packed: &mut u64,
                 cur_enc: &mut bool,
                 cur_link: &mut bool|
     -> Result<(), String> {
        if let Some(p) = cur_path.take() {
            if *cur_link {
                return Err(format!("Refusing symlink archive member: {p}"));
            }
            if !is_safe_archive_entry(&p) {
                return Err(format!("Refusing unsafe archive member: {p}"));
            }
            let clean = normalize_inner_path(&p);
            check_depth(&clean, &limits)?;
            if entries.len() >= limits.max_entries {
                return Err(format!(
                    "Archive exceeds maximum entry count ({})",
                    limits.max_entries
                ));
            }
            entries.push(ArchiveEntry {
                path: clean,
                is_dir: *cur_dir,
                size_bytes: *cur_size,
                compressed_bytes: *cur_packed,
                encrypted: *cur_enc,
            });
            *cur_dir = false;
            *cur_size = 0;
            *cur_packed = 0;
            *cur_enc = false;
            *cur_link = false;
        }
        Ok(())
    };
    for line in text.lines() {
        if line.starts_with("----------") {
            in_entries = true;
            continue;
        }
        if !in_entries {
            continue;
        }
        if line.trim().is_empty() {
            flush(
                &mut entries,
                &mut cur_path,
                &mut cur_dir,
                &mut cur_size,
                &mut cur_packed,
                &mut cur_enc,
                &mut cur_link,
            )?;
            continue;
        }
        if let Some(v) = line.strip_prefix("Path = ") {
            cur_path = Some(v.to_owned());
        } else if let Some(v) = line.strip_prefix("Folder = ") {
            cur_dir = v.trim() == "+";
        } else if let Some(v) = line.strip_prefix("Attributes = ") {
            if v.starts_with('D') {
                cur_dir = true;
            }
            if v.contains('l') {
                cur_link = true;
            }
        } else if let Some(v) = line.strip_prefix("Mode = ") {
            if v.trim_start().starts_with('l') {
                cur_link = true;
            }
        } else if let Some(v) = line.strip_prefix("Symbolic Link = ") {
            if !v.trim().is_empty() {
                cur_link = true;
            }
        } else if let Some(v) = line.strip_prefix("Size = ") {
            cur_size = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("Packed Size = ") {
            cur_packed = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("Encrypted = ") {
            cur_enc = v.trim() == "+";
        }
    }
    flush(
        &mut entries,
        &mut cur_path,
        &mut cur_dir,
        &mut cur_size,
        &mut cur_packed,
        &mut cur_enc,
        &mut cur_link,
    )?;
    Ok(entries)
}

fn list_via_unrar(
    bin: &Path,
    archive: &Path,
    password: Option<&str>,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let mut cmd = Command::new(bin);
    cmd.arg("lb");
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p-");
    }
    cmd.arg("--").arg(archive);
    let out = cmd
        .output()
        .map_err(|e| format!("unrar list failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "unrar failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let mut entries = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.is_empty() {
            continue;
        }
        if entries.len() >= limits.max_entries {
            return Err("Archive exceeds maximum entry count".into());
        }
        if !is_safe_archive_entry(line) {
            return Err(format!("Refusing unsafe rar member: {line}"));
        }
        entries.push(ArchiveEntry {
            path: normalize_inner_path(line),
            is_dir: line.ends_with('/'),
            size_bytes: 0,
            compressed_bytes: 0,
            encrypted: false,
        });
    }
    Ok(entries)
}

fn list_via_isoinfo(
    bin: &Path,
    archive: &Path,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let out = Command::new(bin)
        .arg("-f")
        .arg("-i")
        .arg(archive)
        .output()
        .map_err(|e| format!("isoinfo failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "isoinfo failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let mut entries = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let trimmed = line.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if entries.len() >= limits.max_entries {
            return Err("ISO exceeds maximum entry count".into());
        }
        if !is_safe_archive_entry(trimmed) {
            continue;
        }
        entries.push(ArchiveEntry {
            path: normalize_inner_path(trimmed),
            is_dir: false,
            size_bytes: 0,
            compressed_bytes: 0,
            encrypted: false,
        });
    }
    Ok(entries)
}

fn copy_bounded<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    max_entry_bytes: u64,
    total_written: &mut u64,
    max_total_bytes: u64,
    cancel: &AtomicBool,
) -> Result<u64, String> {
    let mut entry_written = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".into());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("read member: {e}"))?;
        if n == 0 {
            break;
        }
        entry_written = entry_written
            .checked_add(n as u64)
            .ok_or("Extracted file size overflow")?;
        if entry_written > max_entry_bytes {
            return Err(format!(
                "Archive member exceeds maximum allowed size ({max_entry_bytes} bytes)"
            ));
        }
        *total_written = total_written
            .checked_add(n as u64)
            .ok_or("Total extracted size overflow")?;
        if *total_written > max_total_bytes {
            return Err(format!(
                "Archive exceeds total extracted size limit ({max_total_bytes} bytes)"
            ));
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("write extracted file: {e}"))?;
    }
    Ok(entry_written)
}

/// Extracts all or selected entries from `archive` safely into `opts.dest_dir`.
pub fn extract_archive(
    archive: &Path,
    opts: &ExtractOptions,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    let fmt = ArchiveFormat::detect(archive)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive.display()))?;
    let fcap = caps.for_format(fmt);
    if !fcap.can_extract {
        return Err(format!(
            "{} extraction requires an unavailable backend ({})",
            fmt.label(),
            fcap.backend
        ));
    }
    fs::create_dir_all(&opts.dest_dir).map_err(|e| {
        format!(
            "Create extraction directory {}: {e}",
            opts.dest_dir.display()
        )
    })?;
    let dest_canon = opts
        .dest_dir
        .canonicalize()
        .map_err(|e| format!("Canonicalize extraction directory: {e}"))?;

    let dest_fd =
        DirFd::open_root(&dest_canon).map_err(|e| format!("Open extraction root fd: {e}"))?;

    match fmt {
        ArchiveFormat::Zip => extract_zip(
            archive,
            &dest_canon,
            &dest_fd,
            opts,
            caps,
            cancel,
            on_progress,
        ),
        ArchiveFormat::Tar => {
            let f = File::open(archive).map_err(|e| format!("open tar: {e}"))?;
            extract_tar_reader(f, &dest_fd, opts, cancel, on_progress)
        }
        ArchiveFormat::TarGz => {
            let f = File::open(archive).map_err(|e| format!("open tar.gz: {e}"))?;
            extract_tar_reader(
                flate2::read::GzDecoder::new(f),
                &dest_fd,
                opts,
                cancel,
                on_progress,
            )
        }
        ArchiveFormat::Gzip => {
            let f = File::open(archive).map_err(|e| format!("open gzip: {e}"))?;
            let out_name = single_stream_output_name(archive);
            let Some((parent_fd, fname)) =
                open_safe_target(&dest_fd, &out_name, false, opts.conflict, &opts.limits)?
            else {
                return Ok(0);
            };
            let mut out = parent_fd
                .create_file_nofollow(&fname, opts.conflict == ConflictPolicy::Replace, 0o644)
                .map_err(|e| format!("create output: {e}"))?;
            let mut total = 0u64;
            if let Err(e) = copy_bounded(
                flate2::read::GzDecoder::new(f),
                &mut out,
                opts.limits.max_entry_bytes,
                &mut total,
                opts.limits.max_total_bytes,
                cancel,
            ) {
                drop(out);
                let _ = parent_fd.unlink_nofollow(&fname);
                return Err(e);
            }
            on_progress(1, 1, &fname);
            Ok(1)
        }
        ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst
        | ArchiveFormat::TarLzma => {
            let bin = caps
                .tar
                .as_ref()
                .or(caps.bsdtar.as_ref())
                .ok_or("tar backend missing")?;
            extract_via_tar(
                bin,
                archive,
                &dest_canon,
                &dest_fd,
                opts,
                cancel,
                on_progress,
            )
        }
        ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd | ArchiveFormat::Lzma => {
            extract_single_stream_cli(fmt, archive, &dest_fd, opts, caps, cancel, on_progress)
        }
        ArchiveFormat::SevenZip | ArchiveFormat::Rar | ArchiveFormat::Iso => {
            if let Some(ref sz) = caps.seven_zip {
                extract_via_7z(
                    sz,
                    archive,
                    &dest_canon,
                    &dest_fd,
                    opts,
                    cancel,
                    on_progress,
                )
            } else if let (ArchiveFormat::Rar, Some(ref unrar)) = (fmt, &caps.unrar) {
                extract_via_unrar(
                    unrar,
                    archive,
                    &dest_canon,
                    &dest_fd,
                    opts,
                    cancel,
                    on_progress,
                )
            } else if let Some(ref bsdtar) = caps.bsdtar {
                extract_via_tar(
                    bsdtar,
                    archive,
                    &dest_canon,
                    &dest_fd,
                    opts,
                    cancel,
                    on_progress,
                )
            } else {
                Err(format!(
                    "No extraction backend installed for {}",
                    fmt.label()
                ))
            }
        }
    }
}

fn extract_via_unzip(
    bin: &Path,
    archive: &Path,
    dest_canon: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let stage = create_staging_dir(dest_canon)?;
    let mut cmd = Command::new(bin);
    cmd.arg("-o");
    if let Some(ref pw) = opts.password {
        cmd.arg("-P").arg(pw.as_str());
    }
    cmd.arg("--").arg(archive);
    if let Some(ref sel) = opts.selected {
        for s in sel {
            cmd.arg(normalize_inner_path(s));
        }
    }
    cmd.arg("-d").arg(&stage.0);
    let mut child = cmd
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("unzip extract failed: {e}"))?;
    let status = wait_child_cancellable(&mut child, cancel, "unzip")?;
    if !status.success() {
        let mut err_s = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut err_s);
        }
        if err_s.to_ascii_lowercase().contains("password") {
            return Err("Incorrect archive password".into());
        }
        return Err(format!("unzip extract failed: {}", err_s.trim()));
    }
    commit_staged_tree(&stage.0, dest_fd, opts, cancel, on_progress)
}

fn extract_zip(
    archive: &Path,
    dest_canon: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    let f = File::open(archive).map_err(|e| format!("open zip: {e}"))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Invalid or corrupt ZIP: {e}"))?;
    if z.len() > opts.limits.max_entries {
        return Err(format!(
            "Archive exceeds maximum entry count ({})",
            opts.limits.max_entries
        ));
    }
    let mut has_encrypted = false;
    for i in 0..z.len() {
        let raw = z.by_index_raw(i).map_err(|e| format!("zip entry: {e}"))?;
        if !entry_selected(raw.name(), opts.selected.as_deref()) {
            continue;
        }
        if raw.encrypted() {
            has_encrypted = true;
            break;
        }
    }
    if has_encrypted {
        if opts.password.as_ref().is_none_or(SecretString::is_empty) {
            return Err("Password required to extract encrypted ZIP archive".into());
        }
        if let Some(ref sz) = caps.seven_zip {
            return extract_via_7z(sz, archive, dest_canon, dest_fd, opts, cancel, on_progress);
        }
        if let Some(ref unzip) = caps.unzip {
            return extract_via_unzip(
                unzip,
                archive,
                dest_canon,
                dest_fd,
                opts,
                cancel,
                on_progress,
            );
        }
        return Err("Encrypted ZIP archive: install 7z or unzip to extract with password".into());
    }

    let total_entries = z.len();
    let mut total_bytes = 0u64;
    let mut extracted = 0usize;
    for i in 0..total_entries {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".into());
        }
        let mut entry = z.by_index(i).map_err(|e| format!("zip entry: {e}"))?;
        let name = entry.name().to_owned();
        if !entry_selected(&name, opts.selected.as_deref()) {
            continue;
        }
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(format!("Refusing symlink zip member: {name}"));
            }
        }
        let compressed_sz = entry.compressed_size();
        check_ratio(compressed_sz, entry.size(), &opts.limits)?;
        let Some((parent_fd, fname)) =
            open_safe_target(dest_fd, &name, entry.is_dir(), opts.conflict, &opts.limits)?
        else {
            continue;
        };
        if !entry.is_dir() {
            let mut out = parent_fd
                .create_file_nofollow(&fname, opts.conflict == ConflictPolicy::Replace, 0o644)
                .map_err(|e| format!("create zip out: {e}"))?;
            let written = match copy_bounded(
                &mut entry,
                &mut out,
                opts.limits.max_entry_bytes,
                &mut total_bytes,
                opts.limits.max_total_bytes,
                cancel,
            ) {
                Ok(w) => w,
                Err(e) => {
                    drop(out);
                    let _ = parent_fd.unlink_nofollow(&fname);
                    return Err(e);
                }
            };
            if let Err(e) = check_ratio(compressed_sz, written, &opts.limits) {
                drop(out);
                let _ = parent_fd.unlink_nofollow(&fname);
                return Err(e);
            }
        }
        extracted += 1;
        on_progress(extracted, total_entries, &name);
    }
    Ok(extracted)
}

fn extract_tar_reader<R: Read>(
    reader: R,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    let mut ar = tar::Archive::new(reader);
    let mut extracted = 0usize;
    let mut seen = 0usize;
    let mut total_bytes = 0u64;
    for item in ar
        .entries()
        .map_err(|e| format!("Invalid or corrupt TAR: {e}"))?
    {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".into());
        }
        seen += 1;
        if seen > opts.limits.max_entries {
            return Err(format!(
                "Archive exceeds maximum entry count ({})",
                opts.limits.max_entries
            ));
        }
        let mut entry = item.map_err(|e| format!("bad tar entry: {e}"))?;
        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            return Err("Refusing symlink or hardlink archive member".into());
        }
        if !etype.is_dir() && !etype.is_file() {
            return Err("Refusing special device or FIFO archive member".into());
        }
        let rel = entry
            .path()
            .map_err(|e| format!("bad tar path: {e}"))?
            .to_string_lossy()
            .into_owned();
        if !entry_selected(&rel, opts.selected.as_deref()) {
            continue;
        }
        check_ratio(entry.size(), entry.size(), &opts.limits)?;
        let Some((parent_fd, fname)) =
            open_safe_target(dest_fd, &rel, etype.is_dir(), opts.conflict, &opts.limits)?
        else {
            continue;
        };
        if !etype.is_dir() {
            let mut out = parent_fd
                .create_file_nofollow(&fname, opts.conflict == ConflictPolicy::Replace, 0o644)
                .map_err(|e| format!("create tar out: {e}"))?;
            if let Err(e) = copy_bounded(
                &mut entry,
                &mut out,
                opts.limits.max_entry_bytes,
                &mut total_bytes,
                opts.limits.max_total_bytes,
                cancel,
            ) {
                drop(out);
                let _ = parent_fd.unlink_nofollow(&fname);
                return Err(e);
            }
        }
        extracted += 1;
        on_progress(extracted, 0, &rel);
    }
    Ok(extracted)
}

fn extract_via_tar(
    bin: &Path,
    archive: &Path,
    dest_canon: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let entries = list_via_tar(bin, archive, opts.limits)?;
    let chosen: Vec<&ArchiveEntry> = entries
        .iter()
        .filter(|e| entry_selected(&e.path, opts.selected.as_deref()))
        .collect();
    if chosen.is_empty() {
        return Ok(0);
    }
    let stage = create_staging_dir(dest_canon)?;
    let mut cmd = Command::new(bin);
    cmd.arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(&stage.0)
        .arg("--no-same-owner")
        .arg("--no-same-permissions");
    if opts.selected.is_some() {
        cmd.arg("--");
        for e in &chosen {
            cmd.arg(&e.path);
        }
    }
    let mut child = cmd
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("tar extract failed: {e}"))?;
    let status = wait_child_cancellable(&mut child, cancel, "tar")?;
    if !status.success() {
        let mut err_s = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut err_s);
        }
        return Err(format!("tar extract failed: {}", err_s.trim()));
    }
    commit_staged_tree(&stage.0, dest_fd, opts, cancel, on_progress)
}

fn extract_single_stream_cli(
    fmt: ArchiveFormat,
    archive: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let bin = match fmt {
        ArchiveFormat::Bzip2 => caps.bzip2.as_ref(),
        ArchiveFormat::Xz => caps.xz.as_ref(),
        ArchiveFormat::Zstd => caps.zstd.as_ref(),
        ArchiveFormat::Lzma => caps.lzma.as_ref(),
        _ => None,
    }
    .ok_or_else(|| format!("Backend missing for {}", fmt.label()))?;
    let out_name = single_stream_output_name(archive);
    let Some((parent_fd, fname)) =
        open_safe_target(dest_fd, &out_name, false, opts.conflict, &opts.limits)?
    else {
        return Ok(0);
    };
    let mut child = Command::new(bin)
        .arg("-dc")
        .arg("--")
        .arg(archive)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} decompress failed: {e}", fmt.label()))?;
    let stdout = child.stdout.take().ok_or("missing stdout pipe")?;
    let mut out = parent_fd
        .create_file_nofollow(&fname, opts.conflict == ConflictPolicy::Replace, 0o644)
        .map_err(|e| format!("create output: {e}"))?;
    let mut total = 0u64;
    let res = copy_bounded(
        stdout,
        &mut out,
        opts.limits.max_entry_bytes,
        &mut total,
        opts.limits.max_total_bytes,
        cancel,
    );
    if let Err(e) = res {
        let _ = child.kill();
        let _ = child.wait();
        drop(out);
        let _ = parent_fd.unlink_nofollow(&fname);
        return Err(e);
    }
    let status = child.wait().map_err(|e| format!("wait failed: {e}"))?;
    if !status.success() {
        let _ = parent_fd.unlink_nofollow(&fname);
        return Err(format!("{} decompression failed ({status})", fmt.label()));
    }
    on_progress(1, 1, &fname);
    Ok(1)
}

fn extract_via_7z(
    bin: &Path,
    archive: &Path,
    dest_canon: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let pw_str = opts.password.as_ref().map(SecretString::as_str);
    let entries = list_via_7z(bin, archive, pw_str, opts.limits)?;
    let mut total_size = 0u64;
    for e in &entries {
        check_ratio(e.compressed_bytes, e.size_bytes, &opts.limits)?;
        total_size = total_size.saturating_add(e.size_bytes);
        if total_size > opts.limits.max_total_bytes {
            return Err("Archive exceeds total extracted size limit".into());
        }
    }
    let stage = create_staging_dir(dest_canon)?;
    let mut cmd = Command::new(bin);
    cmd.arg("x").arg("-y");
    if let Some(pw) = pw_str {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    cmd.arg(format!("-o{}", stage.0.display()))
        .arg("--")
        .arg(archive);
    if let Some(ref sel) = opts.selected {
        for s in sel {
            cmd.arg(normalize_inner_path(s));
        }
    }
    let mut child = cmd
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("7z extract failed: {e}"))?;
    let status = wait_child_cancellable(&mut child, cancel, "7z")?;
    if !status.success() {
        let mut err_s = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut err_s);
        }
        if err_s.to_ascii_lowercase().contains("wrong password") {
            return Err("Incorrect archive password".into());
        }
        return Err(format!("7z extract failed: {}", err_s.trim()));
    }
    commit_staged_tree(&stage.0, dest_fd, opts, cancel, on_progress)
}

fn extract_via_unrar(
    bin: &Path,
    archive: &Path,
    dest_canon: &Path,
    dest_fd: &DirFd,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let pw_str = opts.password.as_ref().map(SecretString::as_str);
    let _ = list_via_unrar(bin, archive, pw_str, opts.limits)?;
    let stage = create_staging_dir(dest_canon)?;
    let mut cmd = Command::new(bin);
    cmd.arg("x").arg("-y");
    if let Some(pw) = pw_str {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p-");
    }
    cmd.arg("--").arg(archive);
    if let Some(ref sel) = opts.selected {
        for s in sel {
            cmd.arg(normalize_inner_path(s));
        }
    }
    cmd.arg(&stage.0);
    let mut child = cmd
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("unrar extract failed: {e}"))?;
    let status = wait_child_cancellable(&mut child, cancel, "unrar")?;
    if !status.success() {
        let mut err_s = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut err_s);
        }
        return Err(format!("unrar failed: {}", err_s.trim()));
    }
    commit_staged_tree(&stage.0, dest_fd, opts, cancel, on_progress)
}

/// Compresses one or more real filesystem paths into `opts.output_path`.
pub fn compress_to_archive(
    sources: &[PathBuf],
    opts: &CompressOptions,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if sources.is_empty() {
        return Err("No items selected to compress".into());
    }
    let fcap = caps.for_format(opts.format);
    if !fcap.can_create {
        return Err(format!(
            "{} archive creation is not available ({})",
            opts.format.label(),
            fcap.backend
        ));
    }
    if opts.password.is_some() && !fcap.supports_password_write {
        return Err(format!(
            "Password-protected {} creation is not supported by {}",
            opts.format.label(),
            fcap.backend
        ));
    }
    if let Some(parent) = opts
        .output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|e| format!("create output dir: {e}"))?;
    }
    let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.dl_part_{}_{seq}",
        opts.output_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("archive"),
        std::process::id()
    );
    let tmp_path = opts
        .output_path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));
    let res = match opts.format {
        ArchiveFormat::Zip if opts.password.is_some() => {
            let sz = caps
                .seven_zip
                .as_ref()
                .ok_or("7z required for encrypted ZIP")?;
            compress_via_7z(sz, sources, &tmp_path, opts, cancel, on_progress)
        }
        ArchiveFormat::Zip => compress_zip(sources, &tmp_path, opts.level, cancel, on_progress),
        ArchiveFormat::Tar => compress_tar(sources, &tmp_path, None, cancel, on_progress),
        ArchiveFormat::TarGz => {
            compress_tar(sources, &tmp_path, Some(opts.level), cancel, on_progress)
        }
        ArchiveFormat::Gzip => {
            compress_gzip_single(&sources[0], &tmp_path, opts.level, cancel, on_progress)
        }
        ArchiveFormat::SevenZip => {
            let sz = caps.seven_zip.as_ref().ok_or("7z backend unavailable")?;
            compress_via_7z(sz, sources, &tmp_path, opts, cancel, on_progress)
        }
        ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst
        | ArchiveFormat::TarLzma => compress_via_tar(
            opts.format,
            sources,
            &tmp_path,
            opts.level,
            caps,
            cancel,
            on_progress,
        ),
        ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd | ArchiveFormat::Lzma => {
            compress_single_cli(
                opts.format,
                &sources[0],
                &tmp_path,
                opts.level,
                caps,
                cancel,
                on_progress,
            )
        }
        ArchiveFormat::Rar => {
            let rar = caps.rar.as_ref().ok_or("rar binary unavailable")?;
            compress_via_rar(rar, sources, &tmp_path, opts, cancel, on_progress)
        }
        ArchiveFormat::Iso => Err("ISO image creation is not supported".into()),
    };
    match res {
        Ok(n) => {
            if let Err(e) = fs::rename(&tmp_path, &opts.output_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Finalize archive: {e}"));
            }
            Ok(n)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

fn compress_zip(
    sources: &[PathBuf],
    out_path: &Path,
    level: u8,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    use zip::write::SimpleFileOptions;
    let file = File::create(out_path).map_err(|e| format!("create zip: {e}"))?;
    let mut writer = zip::ZipWriter::new(file);
    let method = if level == 0 {
        zip::CompressionMethod::Stored
    } else {
        zip::CompressionMethod::Deflated
    };
    let opts = SimpleFileOptions::default()
        .compression_method(method)
        .compression_level(Some(i64::from(level.min(9))));
    let mut count = 0usize;

    fn add_rec(
        writer: &mut zip::ZipWriter<File>,
        base: &Path,
        cur: &Path,
        opts: SimpleFileOptions,
        cancel: &AtomicBool,
        count: &mut usize,
        on_progress: &mut dyn FnMut(usize, usize, &str),
    ) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Compression cancelled".into());
        }
        let rel = cur.strip_prefix(base).unwrap_or(cur);
        let rel_name = rel.to_string_lossy().replace('\\', "/");
        let meta = fs::symlink_metadata(cur).map_err(|e| format!("stat {}: {e}", cur.display()))?;
        if meta.file_type().is_symlink() {
            return Ok(());
        }
        if meta.is_dir() {
            if !rel_name.is_empty() {
                writer
                    .add_directory(format!("{rel_name}/"), opts)
                    .map_err(|e| format!("zip dir: {e}"))?;
                *count += 1;
            }
            for e in fs::read_dir(cur)
                .map_err(|e| format!("readdir: {e}"))?
                .flatten()
            {
                add_rec(writer, base, &e.path(), opts, cancel, count, on_progress)?;
            }
        } else if meta.is_file() {
            writer
                .start_file(&rel_name, opts)
                .map_err(|e| format!("zip start: {e}"))?;
            let mut f = File::open(cur).map_err(|e| format!("open file: {e}"))?;
            io::copy(&mut f, writer).map_err(|e| format!("zip write: {e}"))?;
            *count += 1;
            on_progress(*count, 0, &rel_name);
        }
        Ok(())
    }

    for src in sources {
        let base = src.parent().unwrap_or(src);
        add_rec(
            &mut writer,
            base,
            src,
            opts,
            cancel,
            &mut count,
            on_progress,
        )?;
    }
    writer.finish().map_err(|e| format!("zip finish: {e}"))?;
    Ok(count)
}

fn append_tar_sources_nofollow<W: Write>(
    builder: &mut tar::Builder<W>,
    sources: &[PathBuf],
    cancel: &AtomicBool,
    count: &mut usize,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<(), String> {
    builder.follow_symlinks(false);
    fn add_rec<W: Write>(
        builder: &mut tar::Builder<W>,
        base: &Path,
        cur: &Path,
        cancel: &AtomicBool,
        count: &mut usize,
        on_progress: &mut dyn FnMut(usize, usize, &str),
    ) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Compression cancelled".into());
        }
        let meta = fs::symlink_metadata(cur).map_err(|e| format!("stat: {e}"))?;
        if meta.file_type().is_symlink() {
            return Ok(());
        }
        let rel = cur.strip_prefix(base).unwrap_or(cur);
        if meta.is_dir() {
            builder
                .append_dir(rel, cur)
                .map_err(|e| format!("archive dir: {e}"))?;
            *count += 1;
            for e in fs::read_dir(cur)
                .map_err(|e| format!("readdir: {e}"))?
                .flatten()
            {
                add_rec(builder, base, &e.path(), cancel, count, on_progress)?;
            }
        } else if meta.is_file() {
            builder
                .append_path_with_name(cur, rel)
                .map_err(|e| format!("archive file: {e}"))?;
            *count += 1;
            on_progress(*count, 0, &rel.to_string_lossy());
        }
        Ok(())
    }
    for src in sources {
        let base = src.parent().unwrap_or(src);
        add_rec(builder, base, src, cancel, count, on_progress)?;
    }
    Ok(())
}

fn compress_tar(
    sources: &[PathBuf],
    out_path: &Path,
    gzip_level: Option<u8>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    let file = File::create(out_path).map_err(|e| format!("create archive: {e}"))?;
    let mut count = 0usize;
    if let Some(level) = gzip_level {
        let enc =
            flate2::write::GzEncoder::new(file, flate2::Compression::new(u32::from(level.min(9))));
        let mut builder = tar::Builder::new(enc);
        append_tar_sources_nofollow(&mut builder, sources, cancel, &mut count, on_progress)?;
        let enc = builder
            .into_inner()
            .map_err(|e| format!("finish tar: {e}"))?;
        enc.finish().map_err(|e| format!("finish gzip: {e}"))?;
    } else {
        let mut builder = tar::Builder::new(file);
        append_tar_sources_nofollow(&mut builder, sources, cancel, &mut count, on_progress)?;
        builder.finish().map_err(|e| format!("finish tar: {e}"))?;
    }
    Ok(count)
}

fn compress_gzip_single(
    src: &Path,
    out_path: &Path,
    level: u8,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Compression cancelled".into());
    }
    if src.is_dir() {
        return Err("GZIP supports compressing a single file (use TAR.GZ for folders)".into());
    }
    let mut input = File::open(src).map_err(|e| format!("open source: {e}"))?;
    let out = File::create(out_path).map_err(|e| format!("create gzip: {e}"))?;
    let mut enc =
        flate2::write::GzEncoder::new(out, flate2::Compression::new(u32::from(level.min(9))));
    io::copy(&mut input, &mut enc).map_err(|e| format!("gzip write: {e}"))?;
    enc.finish().map_err(|e| format!("gzip finish: {e}"))?;
    on_progress(1, 1, &src.file_name().unwrap_or_default().to_string_lossy());
    Ok(1)
}

fn compress_via_tar(
    fmt: ArchiveFormat,
    sources: &[PathBuf],
    out_path: &Path,
    level: u8,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Compression cancelled".into());
    }
    let comp_bin = match fmt {
        ArchiveFormat::TarBz2 => caps.bzip2.as_ref(),
        ArchiveFormat::TarXz => caps.xz.as_ref(),
        ArchiveFormat::TarZst => caps.zstd.as_ref(),
        ArchiveFormat::TarLzma => caps.lzma.as_ref(),
        _ => None,
    }
    .ok_or_else(|| format!("Backend missing for {}", fmt.label()))?;
    let out_file = File::create(out_path).map_err(|e| format!("create archive: {e}"))?;
    let mut child = Command::new(comp_bin)
        .arg(format!("-{}", level.clamp(1, 9)))
        .arg("-c")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::from(out_file))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} create failed: {e}", fmt.label()))?;
    let mut count = 0usize;
    let tar_res = {
        let stdin = child.stdin.take().ok_or("missing compressor stdin")?;
        let mut builder = tar::Builder::new(stdin);
        let r = append_tar_sources_nofollow(&mut builder, sources, cancel, &mut count, on_progress);
        let f = builder.finish().map_err(|e| format!("finish tar: {e}"));
        r.and(f)
    };
    if let Err(e) = tar_res {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    let status = wait_child_cancellable(&mut child, cancel, fmt.label())?;
    if !status.success() {
        let mut err_s = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut err_s);
        }
        return Err(format!("{} create failed: {}", fmt.label(), err_s.trim()));
    }
    Ok(count)
}

fn compress_single_cli(
    fmt: ArchiveFormat,
    src: &Path,
    out_path: &Path,
    level: u8,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Compression cancelled".into());
    }
    if src.is_dir() {
        return Err(format!(
            "{} compresses a single file (use TAR variant for folders)",
            fmt.label()
        ));
    }
    let bin = match fmt {
        ArchiveFormat::Bzip2 => caps.bzip2.as_ref(),
        ArchiveFormat::Xz => caps.xz.as_ref(),
        ArchiveFormat::Zstd => caps.zstd.as_ref(),
        ArchiveFormat::Lzma => caps.lzma.as_ref(),
        _ => None,
    }
    .ok_or_else(|| format!("Backend missing for {}", fmt.label()))?;
    let out_file = File::create(out_path).map_err(|e| format!("create compressed file: {e}"))?;
    let mut child = Command::new(bin)
        .arg(format!("-{}", level.clamp(1, 9)))
        .arg("-c")
        .arg("--")
        .arg(src)
        .stdout(std::process::Stdio::from(out_file))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("compress failed: {e}"))?;
    let status = wait_child_cancellable(&mut child, cancel, fmt.label())?;
    if !status.success() {
        let mut err_s = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut err_s);
        }
        return Err(format!("{} compress failed: {}", fmt.label(), err_s.trim()));
    }
    on_progress(1, 1, fmt.label());
    Ok(1)
}

fn compress_via_7z(
    bin: &Path,
    sources: &[PathBuf],
    out_path: &Path,
    opts: &CompressOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Compression cancelled".into());
    }
    let fmt_arg = if opts.format == ArchiveFormat::Zip {
        "-tzip"
    } else {
        "-t7z"
    };
    let mut cmd = Command::new(bin);
    cmd.arg("a")
        .arg(fmt_arg)
        .arg(format!("-mx={}", opts.level.min(9)));
    if opts.solid && opts.format == ArchiveFormat::SevenZip {
        cmd.arg("-ms=on");
    }
    if let Some(ref pw) = opts.password {
        cmd.arg(format!("-p{}", pw.as_str()));
        if opts.format == ArchiveFormat::SevenZip {
            cmd.arg("-mhe=on");
        }
    }
    cmd.arg("--").arg(out_path);
    for s in sources {
        cmd.arg(s);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("7z compress failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "7z compress failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    on_progress(sources.len(), sources.len(), opts.format.label());
    Ok(sources.len())
}

fn compress_via_rar(
    bin: &Path,
    sources: &[PathBuf],
    out_path: &Path,
    opts: &CompressOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Compression cancelled".into());
    }
    let mut cmd = Command::new(bin);
    cmd.arg("a").arg(format!("-m{}", opts.level.min(5)));
    if opts.solid {
        cmd.arg("-s");
    }
    if let Some(ref pw) = opts.password {
        cmd.arg(format!("-hp{}", pw.as_str()));
    }
    cmd.arg("--").arg(out_path);
    for s in sources {
        cmd.arg(s);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("rar compress failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "rar compress failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    on_progress(sources.len(), sources.len(), "RAR");
    Ok(sources.len())
}
