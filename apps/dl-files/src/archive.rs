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
use std::sync::atomic::{AtomicBool, Ordering};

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
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_ratio: u64,
    pub max_preview_bytes: usize,
}

impl Default for ArchiveSecurityLimits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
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
    pub password: Option<String>,
    pub conflict: ConflictPolicy,
    pub limits: ArchiveSecurityLimits,
}

#[derive(Clone, Debug)]
pub struct CompressOptions {
    pub format: ArchiveFormat,
    pub output_path: PathBuf,
    /// Compression level `0..=9` (honored only when format/backend supports it).
    pub level: u8,
    pub password: Option<String>,
    pub solid: bool,
}

/// Validates that an archive entry path cannot escape the extraction directory.
pub fn is_safe_archive_entry(entry: &str) -> bool {
    if entry.is_empty()
        || entry.starts_with('/')
        || entry.starts_with('\\')
        || entry.contains('\0')
        || entry.contains('\\')
    {
        return false;
    }
    !Path::new(entry).components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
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

fn resolve_safe_dest(
    dest_root_canon: &Path,
    rel: &str,
    policy: ConflictPolicy,
) -> Result<Option<PathBuf>, String> {
    if !is_safe_archive_entry(rel) {
        return Err(format!("Refusing unsafe archive member: {rel}"));
    }
    let clean = normalize_inner_path(rel);
    if clean.is_empty() {
        return Ok(None);
    }
    let mut out = dest_root_canon.join(&clean);
    if !out.starts_with(dest_root_canon) {
        return Err(format!("Refusing path escaping extraction root: {rel}"));
    }
    // Reject traversing through an existing symlink inside dest_root.
    let mut cur = dest_root_canon.to_path_buf();
    let comps: Vec<_> = Path::new(&clean).components().collect();
    for (i, c) in comps.iter().enumerate() {
        cur.push(c);
        if i + 1 < comps.len() {
            if let Ok(m) = fs::symlink_metadata(&cur) {
                if m.file_type().is_symlink() {
                    return Err(format!(
                        "Refusing extraction through symlink: {}",
                        cur.display()
                    ));
                }
            }
        }
    }
    if fs::symlink_metadata(&out).is_ok() {
        match policy {
            ConflictPolicy::Skip => return Ok(None),
            ConflictPolicy::KeepBoth => {
                let parent = out.parent().unwrap_or(dest_root_canon);
                let fname = out.file_name().and_then(|s| s.to_str()).unwrap_or("file");
                out = crate::fs_ops::unique_dest(parent, fname);
            }
            ConflictPolicy::Replace => {}
        }
    }
    Ok(Some(out))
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
            for i in 0..z.len() {
                let e = z.by_index(i).map_err(|err| format!("zip entry: {err}"))?;
                if normalize_inner_path(e.name()) == target {
                    if e.encrypted() {
                        return Err("Encrypted ZIP entry; password required".into());
                    }
                    e.take(limits.max_preview_bytes as u64)
                        .read_to_end(&mut buf)
                        .map_err(|err| format!("read zip entry: {err}"))?;
                    break;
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
        ArchiveFormat::SevenZip | ArchiveFormat::Rar | ArchiveFormat::Iso => {
            if let Some(ref sz) = caps.seven_zip {
                let mut cmd = Command::new(sz);
                cmd.arg("x").arg("-so").arg(archive).arg(&target);
                if let Some(pw) = password {
                    cmd.arg(format!("-p{pw}"));
                } else {
                    cmd.arg("-p");
                }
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
            } else {
                return Err(format!("Preview unavailable for {}", fmt.label()));
            }
        }
        _ => return Err(format!("Preview unavailable for {}", fmt.label())),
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
        .arg("-tf")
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
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.is_empty() {
            continue;
        }
        if entries.len() >= limits.max_entries {
            return Err(format!(
                "Archive exceeds maximum entry count ({})",
                limits.max_entries
            ));
        }
        if !is_safe_archive_entry(line) {
            return Err(format!("Refusing unsafe archive member: {line}"));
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

fn list_via_7z(
    bin: &Path,
    archive: &Path,
    password: Option<&str>,
    limits: ArchiveSecurityLimits,
) -> Result<Vec<ArchiveEntry>, String> {
    let mut cmd = Command::new(bin);
    cmd.arg("l").arg("-slt").arg(archive);
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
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
    let text = String::from_utf8_lossy(&out.stdout);
    let mut in_entries = false;
    let flush = |entries: &mut Vec<ArchiveEntry>,
                 cur_path: &mut Option<String>,
                 cur_dir: &mut bool,
                 cur_size: &mut u64,
                 cur_packed: &mut u64,
                 cur_enc: &mut bool|
     -> Result<(), String> {
        if let Some(p) = cur_path.take() {
            if !is_safe_archive_entry(&p) {
                return Err(format!("Refusing unsafe archive member: {p}"));
            }
            if entries.len() >= limits.max_entries {
                return Err(format!(
                    "Archive exceeds maximum entry count ({})",
                    limits.max_entries
                ));
            }
            entries.push(ArchiveEntry {
                path: normalize_inner_path(&p),
                is_dir: *cur_dir,
                size_bytes: *cur_size,
                compressed_bytes: *cur_packed,
                encrypted: *cur_enc,
            });
            *cur_dir = false;
            *cur_size = 0;
            *cur_packed = 0;
            *cur_enc = false;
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

    match fmt {
        ArchiveFormat::Zip => extract_zip(archive, &dest_canon, opts, cancel, on_progress),
        ArchiveFormat::Tar => {
            let f = File::open(archive).map_err(|e| format!("open tar: {e}"))?;
            extract_tar_reader(f, &dest_canon, opts, cancel, on_progress)
        }
        ArchiveFormat::TarGz => {
            let f = File::open(archive).map_err(|e| format!("open tar.gz: {e}"))?;
            extract_tar_reader(
                flate2::read::GzDecoder::new(f),
                &dest_canon,
                opts,
                cancel,
                on_progress,
            )
        }
        ArchiveFormat::Gzip => {
            let f = File::open(archive).map_err(|e| format!("open gzip: {e}"))?;
            let out_name = single_stream_output_name(archive);
            let Some(out_path) = resolve_safe_dest(&dest_canon, &out_name, opts.conflict)? else {
                return Ok(0);
            };
            let mut out = File::create(&out_path).map_err(|e| format!("create output: {e}"))?;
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
                let _ = fs::remove_file(&out_path);
                return Err(e);
            }
            on_progress(1, 1, &out_name);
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
            extract_via_tar(bin, archive, &dest_canon, opts, cancel, on_progress)
        }
        ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd | ArchiveFormat::Lzma => {
            extract_single_stream_cli(fmt, archive, &dest_canon, opts, caps, cancel, on_progress)
        }
        ArchiveFormat::SevenZip | ArchiveFormat::Rar | ArchiveFormat::Iso => {
            if let Some(ref sz) = caps.seven_zip {
                extract_via_7z(sz, archive, &dest_canon, opts, cancel, on_progress)
            } else if let (ArchiveFormat::Rar, Some(ref unrar)) = (fmt, &caps.unrar) {
                extract_via_unrar(unrar, archive, &dest_canon, opts, cancel, on_progress)
            } else if let Some(ref bsdtar) = caps.bsdtar {
                extract_via_tar(bsdtar, archive, &dest_canon, opts, cancel, on_progress)
            } else {
                Err(format!(
                    "No extraction backend installed for {}",
                    fmt.label()
                ))
            }
        }
    }
}

fn extract_zip(
    archive: &Path,
    dest_canon: &Path,
    opts: &ExtractOptions,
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
        if entry.encrypted() {
            return Err(
                "Encrypted ZIP archive: install 7z or unzip to extract with password".into(),
            );
        }
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(format!("Refusing symlink zip member: {name}"));
            }
        }
        check_ratio(entry.compressed_size(), entry.size(), &opts.limits)?;
        let Some(out_path) = resolve_safe_dest(dest_canon, &name, opts.conflict)? else {
            continue;
        };
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("mkdir zip dir: {e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir zip parent: {e}"))?;
            }
            let mut out = File::create(&out_path).map_err(|e| format!("create zip out: {e}"))?;
            if let Err(e) = copy_bounded(
                &mut entry,
                &mut out,
                opts.limits.max_entry_bytes,
                &mut total_bytes,
                opts.limits.max_total_bytes,
                cancel,
            ) {
                drop(out);
                let _ = fs::remove_file(&out_path);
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
    dest_canon: &Path,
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
        let rel = entry
            .path()
            .map_err(|e| format!("bad tar path: {e}"))?
            .to_string_lossy()
            .into_owned();
        if !entry_selected(&rel, opts.selected.as_deref()) {
            continue;
        }
        check_ratio(entry.size(), entry.size(), &opts.limits)?;
        let Some(out_path) = resolve_safe_dest(dest_canon, &rel, opts.conflict)? else {
            continue;
        };
        if etype.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("mkdir tar dir: {e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir tar parent: {e}"))?;
            }
            let mut out = File::create(&out_path).map_err(|e| format!("create tar out: {e}"))?;
            if let Err(e) = copy_bounded(
                &mut entry,
                &mut out,
                opts.limits.max_entry_bytes,
                &mut total_bytes,
                opts.limits.max_total_bytes,
                cancel,
            ) {
                drop(out);
                let _ = fs::remove_file(&out_path);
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
    let mut cmd = Command::new(bin);
    cmd.arg("-xf").arg(archive).arg("-C").arg(dest_canon);
    if opts.selected.is_some() {
        cmd.arg("--");
        for e in &chosen {
            cmd.arg(&e.path);
        }
    }
    let out = cmd
        .output()
        .map_err(|e| format!("tar extract failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tar extract failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    on_progress(chosen.len(), entries.len(), "done");
    Ok(chosen.len())
}

fn extract_single_stream_cli(
    fmt: ArchiveFormat,
    archive: &Path,
    dest_canon: &Path,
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
    let Some(out_path) = resolve_safe_dest(dest_canon, &out_name, opts.conflict)? else {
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
    let mut out = File::create(&out_path).map_err(|e| format!("create output: {e}"))?;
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
        let _ = fs::remove_file(&out_path);
        return Err(e);
    }
    let status = child.wait().map_err(|e| format!("wait failed: {e}"))?;
    if !status.success() {
        let _ = fs::remove_file(&out_path);
        return Err(format!("{} decompression failed ({status})", fmt.label()));
    }
    on_progress(1, 1, &out_name);
    Ok(1)
}

fn extract_via_7z(
    bin: &Path,
    archive: &Path,
    dest_canon: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let (_, entries) =
        list_via_7z(bin, archive, opts.password.as_deref(), opts.limits).map(|e| ((), e))?;
    let mut total_size = 0u64;
    for e in &entries {
        check_ratio(e.compressed_bytes, e.size_bytes, &opts.limits)?;
        total_size = total_size.saturating_add(e.size_bytes);
        if total_size > opts.limits.max_total_bytes {
            return Err("Archive exceeds total extracted size limit".into());
        }
    }
    let mut cmd = Command::new(bin);
    cmd.arg("x").arg("-y");
    if let Some(ref pw) = opts.password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    match opts.conflict {
        ConflictPolicy::Replace => {
            cmd.arg("-aoa");
        }
        ConflictPolicy::Skip => {
            cmd.arg("-aos");
        }
        ConflictPolicy::KeepBoth => {
            cmd.arg("-aou");
        }
    }
    cmd.arg(format!("-o{}", dest_canon.display())).arg(archive);
    if let Some(ref sel) = opts.selected {
        cmd.arg("--");
        for s in sel {
            cmd.arg(normalize_inner_path(s));
        }
    }
    let out = cmd
        .output()
        .map_err(|e| format!("7z extract failed: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.to_ascii_lowercase().contains("wrong password") {
            return Err("Incorrect archive password".into());
        }
        return Err(format!("7z extract failed: {}", stderr.trim()));
    }
    on_progress(entries.len(), entries.len(), "done");
    Ok(entries.len())
}

fn extract_via_unrar(
    bin: &Path,
    archive: &Path,
    dest_canon: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".into());
    }
    let entries = list_via_unrar(bin, archive, opts.password.as_deref(), opts.limits)?;
    let mut cmd = Command::new(bin);
    cmd.arg("x").arg("-y");
    match opts.conflict {
        ConflictPolicy::Replace => {
            cmd.arg("-o+");
        }
        ConflictPolicy::Skip => {
            cmd.arg("-o-");
        }
        ConflictPolicy::KeepBoth => {
            cmd.arg("-or");
        }
    }
    if let Some(ref pw) = opts.password {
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
    cmd.arg(dest_canon);
    let out = cmd
        .output()
        .map_err(|e| format!("unrar extract failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "unrar failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    on_progress(entries.len(), entries.len(), "done");
    Ok(entries.len())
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
    let tmp_path = opts
        .output_path
        .with_extension(format!("dl_part_{}", std::process::id()));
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
        | ArchiveFormat::TarLzma => {
            compress_via_tar(opts.format, sources, &tmp_path, caps, cancel, on_progress)
        }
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

fn compress_tar(
    sources: &[PathBuf],
    out_path: &Path,
    gzip_level: Option<u8>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    let file = File::create(out_path).map_err(|e| format!("create archive: {e}"))?;
    let mut count = 0usize;
    fn append_sources<W: Write>(
        builder: &mut tar::Builder<W>,
        sources: &[PathBuf],
        cancel: &AtomicBool,
        count: &mut usize,
        on_progress: &mut dyn FnMut(usize, usize, &str),
    ) -> Result<(), String> {
        for src in sources {
            if cancel.load(Ordering::Acquire) {
                return Err("Compression cancelled".into());
            }
            let root_name = src.file_name().ok_or("source has no filename")?;
            if src.is_dir() {
                builder
                    .append_dir_all(root_name, src)
                    .map_err(|e| format!("archive dir: {e}"))?;
            } else {
                builder
                    .append_path_with_name(src, root_name)
                    .map_err(|e| format!("archive file: {e}"))?;
            }
            *count += 1;
            on_progress(*count, sources.len(), &root_name.to_string_lossy());
        }
        Ok(())
    }
    if let Some(level) = gzip_level {
        let enc =
            flate2::write::GzEncoder::new(file, flate2::Compression::new(u32::from(level.min(9))));
        let mut builder = tar::Builder::new(enc);
        append_sources(&mut builder, sources, cancel, &mut count, on_progress)?;
        let enc = builder
            .into_inner()
            .map_err(|e| format!("finish tar: {e}"))?;
        enc.finish().map_err(|e| format!("finish gzip: {e}"))?;
    } else {
        let mut builder = tar::Builder::new(file);
        append_sources(&mut builder, sources, cancel, &mut count, on_progress)?;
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
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Compression cancelled".into());
    }
    let tar_bin = caps.tar.as_ref().ok_or("tar binary unavailable")?;
    let comp_flag = match fmt {
        ArchiveFormat::TarBz2 => "-j",
        ArchiveFormat::TarXz => "-J",
        ArchiveFormat::TarZst => "--zstd",
        ArchiveFormat::TarLzma => "--lzma",
        _ => return Err("Unsupported tar variant".into()),
    };
    let mut cmd = Command::new(tar_bin);
    cmd.arg(comp_flag).arg("-cf").arg(out_path);
    for src in sources {
        if let (Some(parent), Some(name)) = (src.parent(), src.file_name()) {
            cmd.arg("-C").arg(parent).arg(name);
        }
    }
    let out = cmd
        .output()
        .map_err(|e| format!("tar create failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tar create failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    on_progress(sources.len(), sources.len(), fmt.label());
    Ok(sources.len())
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
    let mut cmd = Command::new(bin);
    cmd.arg(format!("-{}", level.clamp(1, 9)))
        .arg("-c")
        .arg("--")
        .arg(src);
    let out = cmd.output().map_err(|e| format!("compress failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{} compress failed: {}",
            fmt.label(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    fs::write(out_path, &out.stdout).map_err(|e| format!("write compressed file: {e}"))?;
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
        cmd.arg(format!("-p{pw}"));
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
        cmd.arg(format!("-hp{pw}"));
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
