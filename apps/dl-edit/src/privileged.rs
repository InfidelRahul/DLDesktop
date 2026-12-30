// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safe `sudoedit`-style privileged file editing workflow.
//!
//! Security guarantees:
//! - Never runs the graphical editor process as root (`geteuid() == 0`).
//! - Validates invoking user (`SUDO_UID` / `SUDO_GID`, non-zero) against
//!   `/etc/passwd` and verifies `0700` ownership/mode of `XDG_RUNTIME_DIR`.
//! - Uses `dir_fd` (`O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`) + `openat` +
//!   `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC` + `fstatat` + `renameat` + advisory
//!   `flock` to resist symlink, FIFO, hardlink, and directory-swap races.
//! - Rejects unsafe non-sticky world-writable parent directories (and group-
//!   writable non-root parent dirs when running as root).
//! - Preserves target `uid:gid`, mode (`0o7777`), `user.*`, `security.selinux`,
//!   and POSIX ACL xattrs on open fds; explicitly refuses overwrite if target
//!   carries `security.capability`.
//! - Residual POSIX limit: without a kernel atomic replace-if-inode-matches
//!   primitive, an uncooperative root writer bypassing `flock` could still race
//!   between the final `fstatat` verification and `renameat`.
//! - Preserves the edited temp copy on conflict or failure so edits are never
//!   silently lost, and validates `temp_dir` `(dev, ino)` before Drop cleanup.

use std::env;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use crate::cli::LaunchOptions;

static PRIV_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvokingUser {
    pub uid: u32,
    pub gid: u32,
    pub user: String,
    pub home: PathBuf,
    pub runtime_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetSnapshot {
    pub dev: u64,
    pub ino: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    pub mtime_sec: i64,
    pub mtime_nsec: i64,
    pub hash: u64,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub fn is_running_as_root() -> bool {
    // SAFETY: `geteuid()` is always safe on POSIX.
    unsafe { libc::geteuid() == 0 }
}

/// Parses and validates `SUDO_UID`, `SUDO_GID`, and optional `SUDO_USER`
/// against `/etc/passwd` and runtime-directory permissions (`0700` owned by user).
pub fn parse_invoking_user_from(
    sudo_uid: Option<&str>,
    sudo_gid: Option<&str>,
    sudo_user: Option<&str>,
    fallback_home: Option<&str>,
    runtime_dir: Option<&str>,
) -> Result<InvokingUser, String> {
    let passwd = fs::read_to_string("/etc/passwd").ok();
    parse_invoking_user_with_passwd(
        sudo_uid,
        sudo_gid,
        sudo_user,
        fallback_home,
        runtime_dir,
        passwd.as_deref(),
    )
}

pub fn parse_invoking_user_with_passwd(
    sudo_uid: Option<&str>,
    sudo_gid: Option<&str>,
    sudo_user: Option<&str>,
    fallback_home: Option<&str>,
    runtime_dir: Option<&str>,
    passwd_contents: Option<&str>,
) -> Result<InvokingUser, String> {
    let uid_raw = sudo_uid
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| {
            "refusing to run graphical DL-Edit as root without validated SUDO_UID; use: EDITOR=\"dl-edit --wait\" sudoedit <file>"
                .to_owned()
        })?;
    let uid = uid_raw
        .parse::<u32>()
        .map_err(|_| "SUDO_UID out of range".to_owned())?;
    if uid == 0 {
        return Err(
            "refusing to run graphical DL-Edit as UID 0; invoke via a non-root user with sudo or sudoedit"
                .into(),
        );
    }
    let gid_raw = sudo_gid
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| "missing or invalid SUDO_GID".to_owned())?;
    let gid = gid_raw
        .parse::<u32>()
        .map_err(|_| "SUDO_GID out of range".to_owned())?;

    let pw = passwd_contents.and_then(|contents| lookup_passwd_entry(contents, uid));
    if passwd_contents.is_some() && pw.is_none() {
        return Err(format!(
            "SUDO_UID={uid} does not exist in /etc/passwd; refusing handoff"
        ));
    }
    let (user, home) = if let Some((pw_user, pw_gid, pw_home)) = pw {
        if let Some(su) = sudo_user.filter(|s| !s.is_empty()) {
            if su != pw_user {
                return Err(format!(
                    "SUDO_USER ({su}) does not match /etc/passwd entry ({pw_user}) for UID {uid}"
                ));
            }
        }
        if gid == 0 && pw_gid != 0 {
            return Err(format!(
                "refusing spoofed SUDO_GID=0 for user {pw_user} (expected primary GID {pw_gid})"
            ));
        }
        (pw_user, pw_home)
    } else {
        let user = sudo_user
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("unable to resolve username for SUDO_UID={uid}"))?;
        let home = fallback_home
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                format!("unable to resolve invoking user's home directory for {user}")
            })?;
        (user, home)
    };

    let validated_rt = runtime_dir
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| {
            p.is_absolute()
                && fs::symlink_metadata(p).ok().is_some_and(|m| {
                    m.is_dir()
                        && !m.file_type().is_symlink()
                        && m.uid() == uid
                        && (m.mode() & 0o077) == 0
                })
        });

    Ok(InvokingUser {
        uid,
        gid,
        user,
        home,
        runtime_dir: validated_rt,
    })
}

fn lookup_passwd_entry(passwd: &str, uid: u32) -> Option<(String, u32, PathBuf)> {
    let uid_s = uid.to_string();
    for line in passwd.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() >= 6 && cols[2] == uid_s {
            let pw_gid = cols[3].parse::<u32>().ok()?;
            return Some((cols[0].to_owned(), pw_gid, PathBuf::from(cols[5])));
        }
    }
    None
}

fn cstr_from_bytes(bytes: &[u8], label: &str) -> Result<CString, String> {
    if bytes.is_empty() {
        return Err(format!("empty {label}"));
    }
    CString::new(bytes).map_err(|_| format!("{label} contains NUL byte"))
}

fn split_parent_and_name(path: &Path) -> Result<(&Path, &std::ffi::OsStr), String> {
    if path.as_os_str().is_empty() || path.to_string_lossy().contains('\0') {
        return Err("invalid privileged target path".into());
    }
    let name = path
        .file_name()
        .filter(|n| !n.is_empty() && *n != "." && *n != "..")
        .ok_or_else(|| format!("invalid target file name: {}", path.display()))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok((parent, name))
}

fn open_dir_nofollow(dir: &Path, check_safe_parent: bool) -> Result<File, String> {
    let c = cstr_from_bytes(dir.as_os_str().as_bytes(), "directory path")?;
    // SAFETY: `c` is a valid NUL-terminated path; `O_DIRECTORY | O_NOFOLLOW` prevents symlink traversal.
    let fd = unsafe {
        libc::open(
            c.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let e = io::Error::last_os_error();
        return Err(if e.raw_os_error() == Some(libc::ELOOP) {
            format!("refusing to traverse symlink directory: {}", dir.display())
        } else {
            format!("open directory {}: {e}", dir.display())
        });
    }
    // SAFETY: `fd` is a newly opened owned descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    if check_safe_parent {
        let meta = file
            .metadata()
            .map_err(|e| format!("stat directory {}: {e}", dir.display()))?;
        let mode = meta.mode() & 0o7777;
        let sticky = mode & 0o1000 != 0;
        if (mode & 0o002) != 0 && !sticky {
            return Err(format!(
                "refusing write-back in world-writable non-sticky directory: {}",
                dir.display()
            ));
        }
        if is_running_as_root()
            && (mode & 0o020) != 0
            && !sticky
            && (meta.uid() != 0 || meta.gid() != 0)
        {
            return Err(format!(
                "refusing write-back in group-writable non-root directory: {}",
                dir.display()
            ));
        }
    }
    Ok(file)
}

fn openat_regular_nofollow(
    dir_fd: &File,
    name: &std::ffi::OsStr,
    label: &str,
) -> Result<(File, TargetSnapshot), String> {
    let c_name = cstr_from_bytes(name.as_bytes(), "file name")?;
    // SAFETY: `dir_fd` is valid open dir fd; `O_NOFOLLOW | O_NONBLOCK` prevents symlink/FIFO hangs.
    let fd = unsafe {
        libc::openat(
            dir_fd.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let e = io::Error::last_os_error();
        return Err(if e.raw_os_error() == Some(libc::ELOOP) {
            format!("refusing to follow symlink: {label}")
        } else {
            format!("open {label}: {e}")
        });
    }
    // SAFETY: `fd` is a newly opened owned descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    let meta = file.metadata().map_err(|e| format!("stat {label}: {e}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("target is not a regular file: {label}"));
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    let snap = TargetSnapshot {
        dev: meta.dev(),
        ino: meta.ino(),
        mode: meta.mode() & 0o7777,
        uid: meta.uid(),
        gid: meta.gid(),
        size: meta.len(),
        mtime_sec: mtime.as_secs() as i64,
        mtime_nsec: mtime.subsec_nanos() as i64,
        hash: 0,
    };
    Ok((file, snap))
}

fn snapshot_matches_stat(expected: &TargetSnapshot, current: &TargetSnapshot) -> bool {
    current.dev == expected.dev
        && current.ino == expected.ino
        && current.mode == expected.mode
        && current.uid == expected.uid
        && current.gid == expected.gid
        && current.size == expected.size
        && current.mtime_sec == expected.mtime_sec
        && current.mtime_nsec == expected.mtime_nsec
}

fn openat_create_exclusive_nofollow(
    dir_fd: &File,
    name: &std::ffi::OsStr,
    mode: u32,
) -> Result<File, String> {
    let c_name = cstr_from_bytes(name.as_bytes(), "staging file name")?;
    // SAFETY: `dir_fd` is valid; `O_CREAT | O_EXCL | O_NOFOLLOW` guarantees fresh non-symlink file.
    let fd = unsafe {
        libc::openat(
            dir_fd.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(format!(
            "create staging file {}: {}",
            name.to_string_lossy(),
            io::Error::last_os_error()
        ));
    }
    // SAFETY: `fd` is a newly opened owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn fstatat_nofollow(dir_fd: &File, name: &std::ffi::OsStr) -> io::Result<TargetSnapshot> {
    let c_name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in file name"))?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `dir_fd` is valid and `st` is properly initialized memory.
    let rc = unsafe {
        libc::fstatat(
            dir_fd.as_raw_fd(),
            c_name.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target is no longer a regular file",
        ));
    }
    Ok(TargetSnapshot {
        dev: st.st_dev as u64,
        ino: st.st_ino as u64,
        mode: (st.st_mode as u32) & 0o7777,
        uid: st.st_uid,
        gid: st.st_gid,
        size: st.st_size as u64,
        mtime_sec: st.st_mtime as i64,
        mtime_nsec: st.st_mtime_nsec as i64,
        hash: 0,
    })
}

fn renameat_fd(
    dir_fd: &File,
    old_name: &std::ffi::OsStr,
    new_name: &std::ffi::OsStr,
) -> io::Result<()> {
    let c_old = CString::new(old_name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in old name"))?;
    let c_new = CString::new(new_name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in new name"))?;
    // SAFETY: both names are valid NUL-terminated C strings inside `dir_fd`.
    let rc = unsafe {
        libc::renameat(
            dir_fd.as_raw_fd(),
            c_old.as_ptr(),
            dir_fd.as_raw_fd(),
            c_new.as_ptr(),
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn unlinkat_fd(dir_fd: &File, name: &std::ffi::OsStr) {
    if let Ok(c_name) = CString::new(name.as_bytes()) {
        // SAFETY: `dir_fd` and `c_name` are valid.
        unsafe {
            libc::unlinkat(dir_fd.as_raw_fd(), c_name.as_ptr(), 0);
        }
    }
}

fn fchmod_fd(file: &File, mode: u32) -> io::Result<()> {
    // SAFETY: `file.as_raw_fd()` is open and valid.
    let rc = unsafe { libc::fchmod(file.as_raw_fd(), (mode & 0o7777) as libc::mode_t) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn flock_exclusive_nb(file: &File) -> io::Result<()> {
    // SAFETY: `file.as_raw_fd()` is open and valid.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn is_xattr_unsupported(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::ENOSYS))
}

fn read_fd_xattr(fd: &File, c_name: &CString) -> io::Result<Vec<u8>> {
    // SAFETY: query value length with null buffer.
    let val_len =
        unsafe { libc::fgetxattr(fd.as_raw_fd(), c_name.as_ptr(), std::ptr::null_mut(), 0) };
    if val_len < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut val = vec![0u8; val_len as usize];
    if val_len == 0 {
        return Ok(val);
    }
    // SAFETY: buffer matches reported length.
    let vgot = unsafe {
        libc::fgetxattr(
            fd.as_raw_fd(),
            c_name.as_ptr(),
            val.as_mut_ptr().cast(),
            val.len(),
        )
    };
    if vgot < 0 {
        return Err(io::Error::last_os_error());
    }
    val.truncate(vgot as usize);
    Ok(val)
}

/// Copies safe extended attributes (`user.*`, `security.selinux`, POSIX ACLs)
/// from `src_fd` to `dst_fd`. Explicitly refuses overwrite if `src_fd` carries
/// Linux file capabilities (`security.capability`). Skips `fsetxattr` when
/// `dst_fd` already carries the exact matching attribute value (avoids SELinux
/// `EACCES` when newly staged files already inherit the same label).
fn preserve_supported_xattrs(src: &File, dst: &File) -> Result<(), String> {
    // SAFETY: querying required buffer size with null pointer and 0 len is valid.
    let list_len = unsafe { libc::flistxattr(src.as_raw_fd(), std::ptr::null_mut(), 0) };
    if list_len < 0 {
        let e = io::Error::last_os_error();
        return if is_xattr_unsupported(&e) {
            Ok(())
        } else {
            Err(format!("list extended attributes: {e}"))
        };
    }
    if list_len == 0 {
        return Ok(());
    }
    let mut names_buf = vec![0u8; list_len as usize];
    // SAFETY: buffer matches reported size.
    let got = unsafe {
        libc::flistxattr(
            src.as_raw_fd(),
            names_buf.as_mut_ptr().cast(),
            names_buf.len(),
        )
    };
    if got < 0 {
        let e = io::Error::last_os_error();
        return if is_xattr_unsupported(&e) {
            Ok(())
        } else {
            Err(format!("read extended attribute list: {e}"))
        };
    }
    names_buf.truncate(got as usize);

    for raw_name in names_buf.split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let Ok(name_str) = std::str::from_utf8(raw_name) else {
            continue;
        };
        if name_str == "security.capability" {
            return Err(
                "refusing privileged write-back on file with security.capability xattr".into(),
            );
        }
        let is_security_critical = matches!(
            name_str,
            "security.selinux" | "system.posix_acl_access" | "system.posix_acl_default"
        );
        let should_copy = is_security_critical || name_str.starts_with("user.");
        if !should_copy {
            continue;
        }
        let Ok(c_name) = CString::new(raw_name) else {
            continue;
        };
        let val = match read_fd_xattr(src, &c_name) {
            Ok(v) => v,
            Err(e) if is_xattr_unsupported(&e) => continue,
            Err(e) if is_security_critical => {
                return Err(format!("read xattr {name_str}: {e}"));
            }
            Err(_) => continue,
        };
        // Skip relabeling when destination already matches source (common for SELinux).
        if let Ok(dst_val) = read_fd_xattr(dst, &c_name) {
            if dst_val == val {
                continue;
            }
        }
        // SAFETY: setting exact attribute bytes onto newly created staging fd.
        let rc = unsafe {
            libc::fsetxattr(
                dst.as_raw_fd(),
                c_name.as_ptr(),
                val.as_ptr().cast(),
                val.len(),
                0,
            )
        };
        if rc != 0 {
            let e = io::Error::last_os_error();
            if is_xattr_unsupported(&e) {
                continue;
            }
            return Err(format!("restore xattr {name_str}: {e}"));
        }
    }
    Ok(())
}

fn open_regular_nofollow(path: &Path) -> Result<(File, TargetSnapshot, Vec<u8>), String> {
    let (parent, name) = split_parent_and_name(path)?;
    let dir_fd = open_dir_nofollow(parent, false)?;
    let (mut f, mut snap) = openat_regular_nofollow(&dir_fd, name, &path.display().to_string())?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    snap.hash = fnv1a_64(&bytes);
    Ok((f, snap, bytes))
}

fn fchown_fd(file: &File, uid: u32, gid: u32) -> io::Result<()> {
    // SAFETY: `file.as_raw_fd()` is open and valid for the call.
    let rc = unsafe { libc::fchown(file.as_raw_fd(), uid, gid) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn chown_path(path: &Path, uid: u32, gid: u32) -> io::Result<()> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    // SAFETY: `c` is a valid NUL-terminated path string; `lchown` avoids following symlinks.
    let rc = unsafe { libc::lchown(c.as_ptr(), uid, gid) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Manages one protected temporary working copy and ensures cleanup unless
/// explicitly disarmed (e.g. on concurrent modification conflict).
pub struct PrivilegedWorkingCopy {
    pub target_path: PathBuf,
    pub temp_dir: PathBuf,
    pub temp_file: PathBuf,
    pub snapshot: TargetSnapshot,
    owner_uid: u32,
    temp_dir_dev: u64,
    temp_dir_ino: u64,
    keep_on_drop: bool,
}

impl PrivilegedWorkingCopy {
    pub fn prepare(
        target_path: &Path,
        owner_uid: u32,
        owner_gid: u32,
        chown_to_owner: bool,
    ) -> Result<Self, String> {
        let (_, snapshot, bytes) = open_regular_nofollow(target_path)?;
        let seq = PRIV_SEQ.fetch_add(1, Ordering::Relaxed);
        let base_name = target_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\0'))
            .unwrap_or("config");
        let temp_dir = env::temp_dir().join(format!("dl-edit-priv-{}-{seq}", std::process::id()));
        fs::create_dir(&temp_dir).map_err(|e| format!("create private temp dir: {e}"))?;
        let td_fd = open_dir_nofollow(&temp_dir, false).inspect_err(|_| {
            let _ = fs::remove_dir_all(&temp_dir);
        })?;
        fchmod_fd(&td_fd, 0o700).map_err(|e| {
            let _ = fs::remove_dir_all(&temp_dir);
            format!("chmod private temp dir: {e}")
        })?;
        if chown_to_owner {
            chown_path(&temp_dir, owner_uid, owner_gid).map_err(|e| {
                let _ = fs::remove_dir_all(&temp_dir);
                format!("chown private temp dir: {e}")
            })?;
        }
        let td_meta = td_fd.metadata().map_err(|e| {
            let _ = fs::remove_dir_all(&temp_dir);
            format!("stat private temp dir: {e}")
        })?;
        let temp_file = temp_dir.join(base_name);
        let mut f =
            openat_create_exclusive_nofollow(&td_fd, std::ffi::OsStr::new(base_name), 0o600)
                .inspect_err(|_| {
                    let _ = fs::remove_dir_all(&temp_dir);
                })?;
        if let Err(e) = f.write_all(&bytes).and_then(|()| f.sync_all()) {
            drop(f);
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(format!("populate private working copy: {e}"));
        }
        if chown_to_owner {
            if let Err(e) = fchown_fd(&f, owner_uid, owner_gid) {
                drop(f);
                let _ = fs::remove_dir_all(&temp_dir);
                return Err(format!("chown private working copy: {e}"));
            }
        }
        Ok(Self {
            target_path: target_path.to_path_buf(),
            temp_dir,
            temp_file,
            snapshot,
            owner_uid,
            temp_dir_dev: td_meta.dev(),
            temp_dir_ino: td_meta.ino(),
            keep_on_drop: false,
        })
    }

    pub fn preserve_temp_copy(&mut self) {
        self.keep_on_drop = true;
    }

    /// Commits changes back to `target_path` atomically using `dir_fd`, `openat`,
    /// `O_NOFOLLOW`, advisory `flock`, metadata/xattr preservation, `fstatat`
    /// re-verification, `renameat`, and `fsync(dir_fd)`.
    pub fn write_back(&mut self, preserve_owner: bool) -> Result<bool, String> {
        // Verify temp directory identity and working copy ownership/link count.
        let td_fd = open_dir_nofollow(&self.temp_dir, false)?;
        let td_meta = td_fd
            .metadata()
            .map_err(|e| format!("stat private temp dir: {e}"))?;
        if td_meta.dev() != self.temp_dir_dev || td_meta.ino() != self.temp_dir_ino {
            return Err("private temp directory was substituted; refusing write-back".into());
        }
        let temp_name = self
            .temp_file
            .file_name()
            .ok_or_else(|| "invalid temp working copy name".to_owned())?;
        let (mut tmp_f, _) = openat_regular_nofollow(&td_fd, temp_name, "private working copy")?;
        let tmp_meta = tmp_f
            .metadata()
            .map_err(|e| format!("stat private working copy: {e}"))?;
        if tmp_meta.nlink() != 1 {
            return Err(
                "private working copy has unexpected hardlinks; refusing write-back".into(),
            );
        }
        if tmp_meta.uid() != self.owner_uid {
            return Err(format!(
                "private working copy owned by unexpected UID {} (expected {})",
                tmp_meta.uid(),
                self.owner_uid
            ));
        }
        let mut updated = Vec::new();
        tmp_f
            .read_to_end(&mut updated)
            .map_err(|e| format!("read edited working copy: {e}"))?;
        drop(tmp_f);

        if fnv1a_64(&updated) == self.snapshot.hash && updated.len() as u64 == self.snapshot.size {
            return Ok(false);
        }

        let target_path = self.target_path.clone();
        let (parent, name) = split_parent_and_name(&target_path)?;
        let dir_fd = open_dir_nofollow(parent, true).inspect_err(|_| self.preserve_temp_copy())?;

        // Open and lock the existing target via dir_fd without following symlinks.
        let (mut target_fd, mut current_snap) =
            openat_regular_nofollow(&dir_fd, name, &target_path.display().to_string())
                .inspect_err(|_| self.preserve_temp_copy())?;
        if let Err(e) = flock_exclusive_nb(&target_fd) {
            self.preserve_temp_copy();
            return Err(format!(
                "conflict: {} is locked by another writer ({e}); draft preserved at {}",
                target_path.display(),
                self.temp_file.display()
            ));
        }
        let mut current_bytes = Vec::new();
        if let Err(e) = target_fd.read_to_end(&mut current_bytes) {
            self.preserve_temp_copy();
            return Err(format!(
                "read target {} for conflict check ({e}); draft preserved at {}",
                target_path.display(),
                self.temp_file.display()
            ));
        }
        current_snap.hash = fnv1a_64(&current_bytes);
        if !snapshot_matches_stat(&self.snapshot, &current_snap)
            || current_snap.hash != self.snapshot.hash
        {
            self.preserve_temp_copy();
            return Err(format!(
                "conflict: {} changed externally while editing; refusing to overwrite. Your draft was preserved at {}",
                target_path.display(),
                self.temp_file.display()
            ));
        }

        let name_lossy = name.to_string_lossy();
        let seq = PRIV_SEQ.fetch_add(1, Ordering::Relaxed);
        let stage_name = std::ffi::OsString::from(format!(
            ".{name_lossy}.dl_priv_{}_{seq}",
            std::process::id()
        ));
        let mut out = openat_create_exclusive_nofollow(&dir_fd, &stage_name, 0o600)
            .inspect_err(|_| self.preserve_temp_copy())?;
        if let Err(e) = out.write_all(&updated).and_then(|()| out.sync_all()) {
            drop(out);
            unlinkat_fd(&dir_fd, &stage_name);
            self.preserve_temp_copy();
            return Err(format!(
                "write temp file ({e}); draft preserved at {}",
                self.temp_file.display()
            ));
        }
        if preserve_owner {
            if let Err(e) = fchown_fd(&out, self.snapshot.uid, self.snapshot.gid) {
                drop(out);
                unlinkat_fd(&dir_fd, &stage_name);
                self.preserve_temp_copy();
                return Err(format!(
                    "restore file ownership ({e}); draft preserved at {}",
                    self.temp_file.display()
                ));
            }
        }
        // Apply mode after fchown because Linux clears setuid/setgid bits on chown.
        if let Err(e) = fchmod_fd(&out, self.snapshot.mode) {
            drop(out);
            unlinkat_fd(&dir_fd, &stage_name);
            self.preserve_temp_copy();
            return Err(format!(
                "restore file permissions ({e}); draft preserved at {}",
                self.temp_file.display()
            ));
        }
        if let Err(e) = preserve_supported_xattrs(&target_fd, &out) {
            drop(out);
            unlinkat_fd(&dir_fd, &stage_name);
            self.preserve_temp_copy();
            return Err(format!(
                "{e}; draft preserved at {}",
                self.temp_file.display()
            ));
        }
        if let Err(e) = out.sync_all() {
            drop(out);
            unlinkat_fd(&dir_fd, &stage_name);
            self.preserve_temp_copy();
            return Err(format!(
                "sync staging file ({e}); draft preserved at {}",
                self.temp_file.display()
            ));
        }
        drop(out);

        // Final directory-entry check right before renameat.
        match fstatat_nofollow(&dir_fd, name) {
            Ok(latest) if snapshot_matches_stat(&self.snapshot, &latest) => {}
            Ok(_) => {
                unlinkat_fd(&dir_fd, &stage_name);
                self.preserve_temp_copy();
                return Err(format!(
                    "conflict: {} was replaced or modified right before commit; draft preserved at {}",
                    self.target_path.display(),
                    self.temp_file.display()
                ));
            }
            Err(e) => {
                unlinkat_fd(&dir_fd, &stage_name);
                self.preserve_temp_copy();
                return Err(format!(
                    "conflict: target verification failed before commit ({e}); draft preserved at {}",
                    self.temp_file.display()
                ));
            }
        }

        if let Err(e) = renameat_fd(&dir_fd, &stage_name, name) {
            unlinkat_fd(&dir_fd, &stage_name);
            self.preserve_temp_copy();
            return Err(format!(
                "atomic rename failed ({e}); draft preserved at {}",
                self.temp_file.display()
            ));
        }
        let _ = dir_fd.sync_all();
        Ok(true)
    }
}

impl Drop for PrivilegedWorkingCopy {
    fn drop(&mut self) {
        if !self.keep_on_drop {
            if let Ok(meta) = fs::symlink_metadata(&self.temp_dir) {
                if !meta.file_type().is_symlink()
                    && meta.is_dir()
                    && meta.dev() == self.temp_dir_dev
                    && meta.ino() == self.temp_dir_ino
                {
                    let _ = fs::remove_dir_all(&self.temp_dir);
                }
            }
        }
    }
}

/// Runs the safe `sudoedit`-style handoff when invoked as `sudo dl-edit <files>`.
/// Always returns an exit code and never starts the GUI as root.
pub fn run_sudo_handoff(opts: &LaunchOptions) -> i32 {
    if opts.stdin {
        eprintln!("dl-edit: --stdin is not supported in privileged sudo mode");
        return 2;
    }
    if opts.files.is_empty() {
        eprintln!(
            "dl-edit: refusing to run graphical editor as root with no file.\n\
             For system files, run: sudo dl-edit /etc/example.conf\n\
             or: EDITOR=\"dl-edit --wait\" sudoedit /etc/example.conf"
        );
        return 2;
    }
    let user = match parse_invoking_user_from(
        env::var("SUDO_UID").ok().as_deref(),
        env::var("SUDO_GID").ok().as_deref(),
        env::var("SUDO_USER").ok().as_deref(),
        None,
        env::var("XDG_RUNTIME_DIR").ok().as_deref(),
    ) {
        Ok(u) => u,
        Err(e) => {
            eprintln!("dl-edit: {e}");
            return 1;
        }
    };

    let has_gui = env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_gui || user.runtime_dir.is_none() {
        eprintln!(
            "dl-edit: safe graphical handoff unavailable (missing validated user XDG_RUNTIME_DIR or display).\n\
             Refusing to run GUI as root. Use: EDITOR=\"dl-edit --wait\" sudoedit <file>"
        );
        return 1;
    }

    let mut copies = Vec::with_capacity(opts.files.len());
    for target in &opts.files {
        match PrivilegedWorkingCopy::prepare(target, user.uid, user.gid, true) {
            Ok(wc) => copies.push(wc),
            Err(e) => {
                eprintln!("dl-edit: {e}");
                return 1;
            }
        }
    }

    let exe = match env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("dl-edit: locate executable: {e}");
            return 1;
        }
    };
    let mut cmd = Command::new(exe);
    cmd.env_clear();
    cmd.env("USER", &user.user);
    cmd.env("LOGNAME", &user.user);
    cmd.env("HOME", &user.home);
    if let Some(ref rt) = user.runtime_dir {
        cmd.env("XDG_RUNTIME_DIR", rt);
    }
    for key in [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "LANG",
        "LC_ALL",
        "PATH",
    ] {
        if let Some(val) = env::var_os(key) {
            cmd.env(key, val);
        }
    }
    cmd.arg("--wait");
    if let Some(l) = opts.line {
        cmd.arg("--line").arg(l.to_string());
    }
    if let Some(c) = opts.column {
        cmd.arg("--column").arg(c.to_string());
    }
    if opts.read_only {
        cmd.arg("--readonly");
    }
    for wc in &copies {
        cmd.arg(&wc.temp_file);
    }

    let uid = user.uid;
    let gid = user.gid;
    // SAFETY: `setgroups`/`setgid`/`setuid` run inside `pre_exec` right before `exec`.
    unsafe {
        cmd.pre_exec(move || {
            let empty: [libc::gid_t; 1] = [gid];
            if libc::setgroups(1, empty.as_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::setgid(gid) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::setuid(uid) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let status = match cmd.status() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("dl-edit: failed to launch unprivileged editor: {e}");
            return 1;
        }
    };
    if !status.success() {
        eprintln!("dl-edit: editing cancelled or exited with {status}; target files untouched");
        return status.code().unwrap_or(1);
    }
    if opts.read_only {
        return 0;
    }

    let mut exit_code = 0;
    for wc in &mut copies {
        match wc.write_back(true) {
            Ok(true) => eprintln!("dl-edit: updated {}", wc.target_path.display()),
            Ok(false) => {}
            Err(e) => {
                eprintln!("dl-edit: {e}");
                exit_code = 1;
            }
        }
    }
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sudo_uid_rejects_root_and_bad_values() {
        assert!(
            parse_invoking_user_from(None, Some("1000"), Some("u"), Some("/tmp"), None).is_err()
        );
        assert!(
            parse_invoking_user_from(Some("0"), Some("0"), Some("root"), Some("/root"), None)
                .is_err()
        );
        assert!(
            parse_invoking_user_from(Some("abc"), Some("1000"), Some("u"), Some("/tmp"), None)
                .is_err()
        );
        assert!(
            parse_invoking_user_from(Some("1000"), Some("bad"), Some("u"), Some("/tmp"), None)
                .is_err()
        );
    }

    #[test]
    fn validates_passwd_identity_and_runtime_dir_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = env::temp_dir().join(format!("dl_edit_priv_id_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rt_good = dir.join("rt_good");
        fs::create_dir(&rt_good).unwrap();
        fs::set_permissions(&rt_good, std::fs::Permissions::from_mode(0o700)).unwrap();
        let rt_wide = dir.join("rt_wide");
        fs::create_dir(&rt_wide).unwrap();
        fs::set_permissions(&rt_wide, std::fs::Permissions::from_mode(0o755)).unwrap();
        let rt_link = dir.join("rt_link");
        std::os::unix::fs::symlink(&rt_good, &rt_link).unwrap();

        let uid = unsafe { libc::geteuid() };
        let gid = unsafe { libc::getegid() }.max(1);
        let uid_s = uid.to_string();
        let gid_s = gid.to_string();
        let passwd = format!("alice:x:{uid}:{gid}:Alice:/home/alice:/bin/zsh\n");

        if uid != 0 {
            // Matching entry + 0700 runtime dir succeeds and uses passwd home.
            let u = parse_invoking_user_with_passwd(
                Some(&uid_s),
                Some(&gid_s),
                Some("alice"),
                Some("/ignored"),
                rt_good.to_str(),
                Some(&passwd),
            )
            .unwrap();
            assert_eq!(u.user, "alice");
            assert_eq!(u.home, PathBuf::from("/home/alice"));
            assert_eq!(u.runtime_dir, Some(rt_good.clone()));

            // Wrong SUDO_USER rejected.
            assert!(parse_invoking_user_with_passwd(
                Some(&uid_s),
                Some(&gid_s),
                Some("bob"),
                None,
                None,
                Some(&passwd),
            )
            .is_err());

            // Spoofed SUDO_GID=0 rejected.
            assert!(parse_invoking_user_with_passwd(
                Some(&uid_s),
                Some("0"),
                Some("alice"),
                None,
                None,
                Some(&passwd),
            )
            .is_err());

            // Unknown UID missing from /etc/passwd rejected.
            assert!(parse_invoking_user_with_passwd(
                Some("99999"),
                Some("99999"),
                None,
                None,
                None,
                Some(&passwd),
            )
            .is_err());

            // Overly permissive (0755) or symlinked runtime dir is NOT accepted.
            let u_wide = parse_invoking_user_with_passwd(
                Some(&uid_s),
                Some(&gid_s),
                Some("alice"),
                None,
                rt_wide.to_str(),
                Some(&passwd),
            )
            .unwrap();
            assert!(u_wide.runtime_dir.is_none());

            let u_link = parse_invoking_user_with_passwd(
                Some(&uid_s),
                Some(&gid_s),
                Some("alice"),
                None,
                rt_link.to_str(),
                Some(&passwd),
            )
            .unwrap();
            assert!(u_link.runtime_dir.is_none());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hardens_missing_readonly_replace_parent_perms_flock_hardlink_symlink_xattr_and_cleanup() {
        use std::os::unix::fs::PermissionsExt;

        let dir = env::temp_dir().join(format!("dl_edit_priv_hard_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let uid = unsafe { libc::geteuid() };
        let gid = unsafe { libc::getegid() };

        // 1. Missing target rejected.
        assert!(
            PrivilegedWorkingCopy::prepare(&dir.join("missing.conf"), uid, gid, false).is_err()
        );

        // 2. Read-only (0444) target edits atomically and preserves 0444 mode.
        let ro_file = dir.join("ro.conf");
        fs::write(&ro_file, "ro=1\n").unwrap();
        fs::set_permissions(&ro_file, fs::Permissions::from_mode(0o444)).unwrap();
        {
            let mut wc = PrivilegedWorkingCopy::prepare(&ro_file, uid, gid, false).unwrap();
            fs::write(&wc.temp_file, "ro=2\n").unwrap();
            assert!(wc.write_back(false).unwrap());
            assert_eq!(fs::read_to_string(&ro_file).unwrap(), "ro=2\n");
            assert_eq!(
                fs::metadata(&ro_file).unwrap().permissions().mode() & 0o777,
                0o444
            );
        }

        // 3. Target replacement (unlink + recreate new inode) triggers conflict & preserves draft.
        let rep = dir.join("replace.conf");
        fs::write(&rep, "a=1\n").unwrap();
        let mut wc_rep = PrivilegedWorkingCopy::prepare(&rep, uid, gid, false).unwrap();
        fs::write(&wc_rep.temp_file, "a=mine\n").unwrap();
        fs::remove_file(&rep).unwrap();
        fs::write(&rep, "a=1\n").unwrap(); // Same content, new inode!
        let err_rep = wc_rep.write_back(false).unwrap_err();
        assert!(err_rep.contains("conflict"), "got {err_rep}");
        assert!(wc_rep.temp_file.exists());
        let saved_rep = wc_rep.temp_dir.clone();
        drop(wc_rep);
        assert!(saved_rep.exists());
        let _ = fs::remove_dir_all(&saved_rep);

        // 4. Temp-file hardlink substitution refused (skipped only if OS policy blocks hard_link, e.g. Android SELinux).
        let hl_target = dir.join("hl.conf");
        fs::write(&hl_target, "h=1\n").unwrap();
        let mut wc_hl = PrivilegedWorkingCopy::prepare(&hl_target, uid, gid, false).unwrap();
        let decoy = dir.join("decoy_hardlink");
        if fs::hard_link(&wc_hl.temp_file, &decoy).is_ok() {
            fs::write(&wc_hl.temp_file, "h=evil\n").unwrap();
            let err_hl = wc_hl.write_back(false).unwrap_err();
            assert!(err_hl.contains("hardlinks"), "got {err_hl}");
            assert_eq!(fs::read_to_string(&hl_target).unwrap(), "h=1\n");
            let _ = fs::remove_file(&decoy);
        }
        drop(wc_hl);

        // 5. Temp-file symlink substitution refused.
        let sl_target = dir.join("sl.conf");
        fs::write(&sl_target, "s=1\n").unwrap();
        let mut wc_sl = PrivilegedWorkingCopy::prepare(&sl_target, uid, gid, false).unwrap();
        let other = dir.join("other.txt");
        fs::write(&other, "s=evil\n").unwrap();
        fs::remove_file(&wc_sl.temp_file).unwrap();
        std::os::unix::fs::symlink(&other, &wc_sl.temp_file).unwrap();
        assert!(wc_sl.write_back(false).is_err());
        assert_eq!(fs::read_to_string(&sl_target).unwrap(), "s=1\n");
        drop(wc_sl);

        // 6. Unsafe world-writable non-sticky (0777) parent dir refused.
        let unsafe_dir = dir.join("unsafe_dir");
        fs::create_dir(&unsafe_dir).unwrap();
        fs::set_permissions(&unsafe_dir, fs::Permissions::from_mode(0o777)).unwrap();
        let unsafe_mode = fs::metadata(&unsafe_dir).unwrap().permissions().mode() & 0o777;
        if unsafe_mode & 0o002 != 0 && unsafe_mode & 0o1000 == 0 {
            let u_file = unsafe_dir.join("f.conf");
            fs::write(&u_file, "u=1\n").unwrap();
            let mut wc_u = PrivilegedWorkingCopy::prepare(&u_file, uid, gid, false).unwrap();
            fs::write(&wc_u.temp_file, "u=2\n").unwrap();
            let err_u = wc_u.write_back(false).unwrap_err();
            assert!(err_u.contains("world-writable"), "got {err_u}");
            assert_eq!(fs::read_to_string(&u_file).unwrap(), "u=1\n");
            let saved_u = wc_u.temp_dir.clone();
            drop(wc_u);
            let _ = fs::remove_dir_all(&saved_u);
        }

        // 7. Write-back failure in read-only parent dir (0555) preserves target and draft.
        let ro_dir = dir.join("ro_dir");
        fs::create_dir(&ro_dir).unwrap();
        let ro_parent_file = ro_dir.join("locked.conf");
        fs::write(&ro_parent_file, "p=1\n").unwrap();
        let mut wc_p = PrivilegedWorkingCopy::prepare(&ro_parent_file, uid, gid, false).unwrap();
        fs::write(&wc_p.temp_file, "p=2\n").unwrap();
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).unwrap();
        if uid != 0 {
            assert!(wc_p.write_back(false).is_err());
            assert_eq!(fs::read_to_string(&ro_parent_file).unwrap(), "p=1\n");
            assert!(wc_p.temp_file.exists());
            let saved_p = wc_p.temp_dir.clone();
            drop(wc_p);
            let _ = fs::remove_dir_all(&saved_p);
        } else {
            drop(wc_p);
        }
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755)).unwrap();

        // 8. Advisory flock contention detected cleanly.
        let lk_file = dir.join("flock.conf");
        fs::write(&lk_file, "l=1\n").unwrap();
        let mut wc_lk = PrivilegedWorkingCopy::prepare(&lk_file, uid, gid, false).unwrap();
        fs::write(&wc_lk.temp_file, "l=2\n").unwrap();
        let holder = File::open(&lk_file).unwrap();
        flock_exclusive_nb(&holder).unwrap();
        let err_lk = wc_lk.write_back(false).unwrap_err();
        assert!(err_lk.contains("locked"), "got {err_lk}");
        drop(holder);
        let saved_lk = wc_lk.temp_dir.clone();
        drop(wc_lk);
        let _ = fs::remove_dir_all(&saved_lk);

        // 9. Cancellation leaves target untouched and removes temp workspace.
        let cancel_file = dir.join("cancel.conf");
        fs::write(&cancel_file, "c=1\n").unwrap();
        let (ctd, ctf) = {
            let wc_c = PrivilegedWorkingCopy::prepare(&cancel_file, uid, gid, false).unwrap();
            fs::write(&wc_c.temp_file, "c=aborted\n").unwrap();
            (wc_c.temp_dir.clone(), wc_c.temp_file.clone())
        };
        assert!(!ctd.exists());
        assert!(!ctf.exists());
        assert_eq!(fs::read_to_string(&cancel_file).unwrap(), "c=1\n");

        // 10. Optional xattr preservation check (`user.dl_test`) if FS supports xattrs.
        let xa_file = dir.join("xattr.conf");
        fs::write(&xa_file, "x=1\n").unwrap();
        let xa_name = CString::new("user.dl_test").unwrap();
        let xa_val = b"retained-attr";
        let f_xa = File::open(&xa_file).unwrap();
        // SAFETY: valid fd, NUL-terminated name, and value buffer.
        let set_rc = unsafe {
            libc::fsetxattr(
                f_xa.as_raw_fd(),
                xa_name.as_ptr(),
                xa_val.as_ptr().cast(),
                xa_val.len(),
                0,
            )
        };
        drop(f_xa);
        if set_rc == 0 {
            let mut wc_xa = PrivilegedWorkingCopy::prepare(&xa_file, uid, gid, false).unwrap();
            fs::write(&wc_xa.temp_file, "x=2\n").unwrap();
            assert!(wc_xa.write_back(false).unwrap());
            let f_after = File::open(&xa_file).unwrap();
            let mut buf = [0u8; 64];
            // SAFETY: valid fd, name, and buffer.
            let got = unsafe {
                libc::fgetxattr(
                    f_after.as_raw_fd(),
                    xa_name.as_ptr(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                )
            };
            assert!(got > 0);
            assert_eq!(&buf[..got as usize], xa_val);
        }

        // 11. Drop does not delete a substituted temp_dir with a different inode.
        let sw_file = dir.join("swap.conf");
        fs::write(&sw_file, "w=1\n").unwrap();
        let wc_sw = PrivilegedWorkingCopy::prepare(&sw_file, uid, gid, false).unwrap();
        let orig_td = wc_sw.temp_dir.clone();
        let moved_td = dir.join("moved_orig_td");
        fs::rename(&orig_td, &moved_td).unwrap();
        fs::create_dir(&orig_td).unwrap();
        let sentinel = orig_td.join("keep_me");
        fs::write(&sentinel, "do not delete").unwrap();
        drop(wc_sw);
        assert!(sentinel.exists());
        let _ = fs::remove_dir_all(&moved_td);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn working_copy_write_back_preserves_mode_detects_conflict_and_rejects_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = env::temp_dir().join(format!("dl_edit_priv_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("example.conf");
        fs::write(&target, "k=v1\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();

        let uid = unsafe { libc::geteuid() };
        let gid = unsafe { libc::getegid() };

        // Symlink rejection.
        let link = dir.join("link.conf");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(PrivilegedWorkingCopy::prepare(&link, uid, gid, false).is_err());

        // Normal unchanged cancel does not touch target and cleans up temp dir.
        let (tmp_dir_clean, tmp_file_clean) = {
            let mut wc = PrivilegedWorkingCopy::prepare(&target, uid, gid, false).unwrap();
            assert_eq!(
                fs::metadata(&wc.temp_file).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert!(!wc.write_back(false).unwrap());
            (wc.temp_dir.clone(), wc.temp_file.clone())
        };
        assert!(!tmp_dir_clean.exists());
        assert!(!tmp_file_clean.exists());

        // Normal edit writes back atomically and preserves 0640 mode.
        let mut wc2 = PrivilegedWorkingCopy::prepare(&target, uid, gid, false).unwrap();
        fs::write(&wc2.temp_file, "k=v2\n").unwrap();
        assert!(wc2.write_back(false).unwrap());
        assert_eq!(fs::read_to_string(&target).unwrap(), "k=v2\n");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let td2 = wc2.temp_dir.clone();
        drop(wc2);
        assert!(!td2.exists());

        // Concurrent modification conflict refuses overwrite and preserves draft.
        let mut wc3 = PrivilegedWorkingCopy::prepare(&target, uid, gid, false).unwrap();
        fs::write(&wc3.temp_file, "k=mine\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&target, "k=other\n").unwrap();
        let err = wc3.write_back(false).unwrap_err();
        assert!(err.contains("conflict"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "k=other\n");
        assert!(wc3.temp_file.exists());
        let saved_draft = wc3.temp_dir.clone();
        drop(wc3);
        assert!(saved_draft.exists());
        let _ = fs::remove_dir_all(&saved_draft);
        let _ = fs::remove_dir_all(&dir);
    }
}
