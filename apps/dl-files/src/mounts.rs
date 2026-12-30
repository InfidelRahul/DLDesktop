// SPDX-License-Identifier: MIT OR Apache-2.0
//! Disk-image detection (ISO 9660, MBR, GPT, ext2/3/4, SquashFS, raw IMG) and
//! safe unprivileged mount management via UDisks2 (`udisksctl` + PolicyKit).
//!
//! Security:
//! - Never runs `dl-files` as root and never calls `sudo` with shell strings.
//! - Uses `Command::arg()` strictly with canonical image paths.
//! - Prefers read-only loop mounts (`-r` / `-o ro`).
//! - Detects already-mounted images via `/proc/self/mountinfo` and
//!   `/sys/block/loop*/loop/backing_file` to prevent duplicate mounts.
//! - Tracks mounts created by this session and refuses to auto-unmount a volume
//!   while the user is actively browsing inside it.

use std::env;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskImageKind {
    Iso9660,
    GptImage,
    MbrImage,
    ExtFs,
    SquashFs,
    RawImage,
}

impl DiskImageKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Iso9660 => "ISO 9660 Disk Image",
            Self::GptImage => "GPT Disk Image",
            Self::MbrImage => "MBR Disk Image",
            Self::ExtFs => "ext2/3/4 Filesystem Image",
            Self::SquashFs => "SquashFS Image",
            Self::RawImage => "Raw Disk Image",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedVolume {
    pub device: String,
    pub mount_point: PathBuf,
    pub fs_type: String,
    pub read_only: bool,
    pub backing_image: Option<PathBuf>,
    pub managed_by_us: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedMount {
    pub image_path: PathBuf,
    pub loop_device: String,
    pub mount_point: PathBuf,
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let pv = env::var_os("PATH")?;
    for dir in env::split_paths(&pv) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn has_udisksctl() -> bool {
    find_in_path("udisksctl").is_some()
}

/// Detects disk image format from magic signatures (preferred) and extension.
pub fn detect_disk_image(path: &Path) -> Option<DiskImageKind> {
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    let head = &buf[..n];

    // SquashFS magic: "hsqs" (LE) or "sqsh" (BE).
    if head.len() >= 4 && (&head[..4] == b"hsqs" || &head[..4] == b"sqsh") {
        return Some(DiskImageKind::SquashFs);
    }
    // ext2/3/4 superblock magic 0xEF53 at offset 0x438.
    if head.len() >= 0x43A && head[0x438] == 0x53 && head[0x439] == 0xEF {
        return Some(DiskImageKind::ExtFs);
    }
    // ISO 9660 Primary Volume Descriptor magic "CD001" at 0x8001 / 0x8801 / 0x9001.
    for offset in [0x8001u64, 0x8801, 0x9001] {
        if f.seek(SeekFrom::Start(offset)).is_ok() {
            let mut iso = [0u8; 5];
            if f.read_exact(&mut iso).is_ok() && &iso == b"CD001" {
                return Some(DiskImageKind::Iso9660);
            }
        }
    }
    // GPT header magic "EFI PART" at sector 1 (offset 0x200).
    if head.len() >= 0x208 && &head[0x200..0x208] == b"EFI PART" {
        return Some(DiskImageKind::GptImage);
    }
    // MBR boot signature 0x55AA at offset 0x1FE (only if extension looks like disk image).
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "iso" | "img" | "raw" | "squashfs" | "sqfs") {
        if ext == "iso" {
            return Some(DiskImageKind::Iso9660);
        }
        if head.len() >= 0x200 && head[0x1FE] == 0x55 && head[0x1FF] == 0xAA {
            return Some(DiskImageKind::MbrImage);
        }
        return Some(DiskImageKind::RawImage);
    }
    None
}

fn unescape_mountinfo(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Ok(oct) = std::str::from_utf8(&bytes[i + 1..i + 4]) {
                if let Ok(v) = u8::from_str_radix(oct, 8) {
                    out.push(v as char);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

/// Parses Linux `/proc/self/mountinfo` text into user-relevant mounted volumes.
pub fn parse_mountinfo(raw: &str, managed: &[ManagedMount]) -> Vec<MountedVolume> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let lcols: Vec<&str> = left.split_whitespace().collect();
        let rcols: Vec<&str> = right.split_whitespace().collect();
        if lcols.len() < 6 || rcols.len() < 2 {
            continue;
        }
        let mount_point = PathBuf::from(unescape_mountinfo(lcols[4]));
        let mount_opts = lcols[5];
        let fs_type = rcols[0].to_owned();
        let source = unescape_mountinfo(rcols[1]);
        // Filter virtual kernel filesystems out of the user sidebar.
        if matches!(
            fs_type.as_str(),
            "proc"
                | "sysfs"
                | "devtmpfs"
                | "devpts"
                | "tmpfs"
                | "cgroup"
                | "cgroup2"
                | "pstore"
                | "securityfs"
                | "debugfs"
                | "tracefs"
                | "configfs"
                | "fusectl"
                | "mqueue"
                | "hugetlbfs"
                | "bpf"
                | "autofs"
                | "rpc_pipefs"
        ) && !mount_point.starts_with("/media")
            && !mount_point.starts_with("/run/media")
        {
            continue;
        }
        let managed_match = managed
            .iter()
            .find(|m| m.mount_point == mount_point || m.loop_device == source);
        let backing_image = managed_match
            .map(|m| m.image_path.clone())
            .or_else(|| lookup_loop_backing_file(&source));
        let is_real_volume = mount_point == Path::new("/")
            || mount_point.starts_with("/media")
            || mount_point.starts_with("/run/media")
            || mount_point.starts_with("/mnt")
            || source.starts_with("/dev/loop")
            || source.starts_with("/dev/sd")
            || source.starts_with("/dev/nvme")
            || source.starts_with("/dev/mmcblk")
            || managed_match.is_some();
        if !is_real_volume {
            continue;
        }
        out.push(MountedVolume {
            device: source,
            mount_point,
            fs_type,
            read_only: mount_opts.split(',').any(|o| o == "ro"),
            backing_image,
            managed_by_us: managed_match.is_some(),
        });
    }
    out
}

fn lookup_loop_backing_file(device: &str) -> Option<PathBuf> {
    let name = device.strip_prefix("/dev/")?;
    if !name.starts_with("loop") {
        return None;
    }
    let raw = fs::read_to_string(format!("/sys/block/{name}/loop/backing_file")).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

pub fn list_mounted_volumes(managed: &[ManagedMount]) -> Vec<MountedVolume> {
    let Ok(raw) = fs::read_to_string("/proc/self/mountinfo") else {
        return Vec::new();
    };
    parse_mountinfo(&raw, managed)
}

/// Checks if `image_path` is already mounted so repeated opens reuse it.
pub fn find_existing_mount(image_path: &Path, volumes: &[MountedVolume]) -> Option<MountedVolume> {
    let canon = image_path.canonicalize().ok()?;
    volumes
        .iter()
        .find(|v| {
            v.backing_image
                .as_ref()
                .and_then(|p| p.canonicalize().ok())
                .as_ref()
                == Some(&canon)
        })
        .cloned()
}

fn parse_loop_device_from_udisks(stdout: &str) -> Option<String> {
    for tok in stdout.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| matches!(c, '.' | ',' | ':' | ';' | ')'));
        if cleaned.starts_with("/dev/loop") {
            return Some(cleaned.to_owned());
        }
    }
    None
}

fn parse_mount_point_from_udisks(stdout: &str) -> Option<PathBuf> {
    let marker = " at ";
    let idx = stdout.rfind(marker)?;
    let tail = stdout[idx + marker.len()..].trim().trim_end_matches('.');
    (!tail.is_empty()).then(|| PathBuf::from(tail))
}

/// Mounts a disk image read-only via UDisks2 (`udisksctl loop-setup -r` + `mount -o ro`).
/// Refuses duplicate mounts and never escalates directly via `sudo` or shell strings.
pub fn mount_disk_image(
    image_path: &Path,
    managed: &mut Vec<ManagedMount>,
) -> Result<MountedVolume, String> {
    let canon = image_path
        .canonicalize()
        .map_err(|e| format!("Image unavailable ({}): {e}", image_path.display()))?;
    if !canon.is_file() {
        return Err(format!(
            "Not a regular disk image file: {}",
            canon.display()
        ));
    }
    let kind = detect_disk_image(&canon)
        .ok_or_else(|| format!("Unrecognized disk image format: {}", canon.display()))?;
    let existing = list_mounted_volumes(managed);
    if let Some(found) = find_existing_mount(&canon, &existing) {
        return Ok(found);
    }
    let Some(udisks) = find_in_path("udisksctl") else {
        return Err(format!(
            "Cannot mount {} ({}): udisksctl (UDisks2/PolicyKit) is not installed on this system. \
             Archive browsing fallback may still be available.",
            canon.file_name().unwrap_or_default().to_string_lossy(),
            kind.label()
        ));
    };

    // Step 1: Attach read-only loop device via UDisks2/PolicyKit.
    let setup = Command::new(&udisks)
        .args(["loop-setup", "-r", "-f"])
        .arg(&canon)
        .output()
        .map_err(|e| format!("udisksctl loop-setup failed: {e}"))?;
    if !setup.status.success() {
        let stderr = String::from_utf8_lossy(&setup.stderr).trim().to_owned();
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("not authorized") || lower.contains("polkit") || lower.contains("auth") {
            return Err(format!(
                "Mount authorization denied (check that a PolicyKit authentication agent is running): {stderr}"
            ));
        }
        return Err(format!("Loop setup failed: {stderr}"));
    }
    let loop_dev = parse_loop_device_from_udisks(&String::from_utf8_lossy(&setup.stdout))
        .ok_or("udisksctl did not report a loop device path")?;

    // Step 2: Mount read-only.
    let mount = Command::new(&udisks)
        .args(["mount", "-o", "ro", "-b", &loop_dev])
        .output()
        .map_err(|e| {
            let _ = Command::new(&udisks)
                .args(["loop-delete", "-b", &loop_dev])
                .output();
            format!("udisksctl mount failed: {e}")
        })?;
    if !mount.status.success() {
        let _ = Command::new(&udisks)
            .args(["loop-delete", "-b", &loop_dev])
            .output();
        return Err(format!(
            "Mount failed: {}",
            String::from_utf8_lossy(&mount.stderr).trim()
        ));
    }
    let mount_point = parse_mount_point_from_udisks(&String::from_utf8_lossy(&mount.stdout))
        .ok_or_else(|| {
            let _ = Command::new(&udisks)
                .args(["unmount", "-b", &loop_dev])
                .output();
            let _ = Command::new(&udisks)
                .args(["loop-delete", "-b", &loop_dev])
                .output();
            "udisksctl did not report a mount point".to_owned()
        })?;

    managed.push(ManagedMount {
        image_path: canon.clone(),
        loop_device: loop_dev.clone(),
        mount_point: mount_point.clone(),
    });
    Ok(MountedVolume {
        device: loop_dev,
        mount_point,
        fs_type: kind.label().to_owned(),
        read_only: true,
        backing_image: Some(canon),
        managed_by_us: true,
    })
}

/// Safely unmounts a volume/image, refusing when `active_dir` is inside it.
pub fn unmount_volume(
    vol: &MountedVolume,
    active_dir: Option<&Path>,
    managed: &mut Vec<ManagedMount>,
) -> Result<(), String> {
    if let Some(cur) = active_dir {
        if cur.starts_with(&vol.mount_point) {
            return Err(format!(
                "Cannot eject {}: leave this folder before unmounting",
                vol.mount_point.display()
            ));
        }
    }
    let Some(udisks) = find_in_path("udisksctl") else {
        return Err("udisksctl (UDisks2/PolicyKit) is not installed on this system".into());
    };
    let unm = Command::new(&udisks)
        .args(["unmount", "-b", &vol.device])
        .output()
        .map_err(|e| format!("udisksctl unmount failed: {e}"))?;
    if !unm.status.success() {
        return Err(format!(
            "Unmount failed: {}",
            String::from_utf8_lossy(&unm.stderr).trim()
        ));
    }
    if vol.device.starts_with("/dev/loop") {
        let _ = Command::new(&udisks)
            .args(["loop-delete", "-b", &vol.device])
            .output();
    }
    managed.retain(|m| m.mount_point != vol.mount_point && m.loop_device != vol.device);
    Ok(())
}

/// Attempts to release ONLY mounts recorded in `managed` (owned by this session)
/// that are not currently active. Skips external mounts and ignores busy errors
/// cleanly during application shutdown.
pub fn cleanup_managed_mounts_with<F>(
    managed: &mut Vec<ManagedMount>,
    active_dir: Option<&Path>,
    mut unmount_fn: F,
) -> (usize, Vec<String>)
where
    F: FnMut(&ManagedMount) -> Result<(), String>,
{
    let mut released = 0usize;
    let mut warnings = Vec::new();
    let snapshot = managed.clone();
    for m in &snapshot {
        if let Some(cur) = active_dir {
            if cur.starts_with(&m.mount_point) {
                warnings.push(format!(
                    "Kept {} mounted (in use by active view)",
                    m.mount_point.display()
                ));
                continue;
            }
        }
        match unmount_fn(m) {
            Ok(()) => {
                managed.retain(|x| x.loop_device != m.loop_device);
                released += 1;
            }
            Err(e) => warnings.push(format!(
                "Could not release {} on exit: {e}",
                m.mount_point.display()
            )),
        }
    }
    (released, warnings)
}

pub fn cleanup_managed_mounts(
    managed: &mut Vec<ManagedMount>,
    active_dir: Option<&Path>,
) -> (usize, Vec<String>) {
    let volumes = list_mounted_volumes(managed);
    cleanup_managed_mounts_with(managed, active_dir, |m| {
        let Some(vol) = volumes
            .iter()
            .find(|v| v.device == m.loop_device && v.mount_point == m.mount_point)
        else {
            // Already unmounted externally; safe to forget.
            return Ok(());
        };
        let mut scratch = Vec::new();
        unmount_volume(vol, None, &mut scratch)
    })
}
