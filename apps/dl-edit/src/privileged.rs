// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safe `sudoedit`-style privileged file editing workflow.
//!
//! Security guarantees:
//! - Never runs the graphical editor process as root (`geteuid() == 0`).
//! - Validates invoking user (`SUDO_UID` / `SUDO_GID`, non-zero) and session
//!   runtime directory ownership before dropping privileges.
//! - Rejects symlinks (`O_NOFOLLOW`) and non-regular files on both read and
//!   write-back.
//! - Detects concurrent external changes (`dev`, `ino`, `mtime`, `size`, FNV-1a
//!   content fingerprint) before atomic write-back and preserves the temp copy
//!   on conflict so edits are never silently lost.
//! - Preserves target `uid:gid` and permission mode (`0o7777`) during atomic
//!   write-back and cleans up temp workspace reliably via Drop guard.

use std::env;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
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

/// Parses and validates `SUDO_UID` and `SUDO_GID` from environment strings.
/// Explicitly rejects missing, non-numeric, or root (`0`) UIDs.
pub fn parse_invoking_user_from(
    sudo_uid: Option<&str>,
    sudo_gid: Option<&str>,
    sudo_user: Option<&str>,
    fallback_home: Option<&str>,
    runtime_dir: Option<&str>,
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

    let (pw_user, pw_home) = lookup_passwd_entry(uid);
    let user = sudo_user
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(pw_user)
        .ok_or_else(|| format!("unable to resolve username for SUDO_UID={uid}"))?;
    let home = pw_home
        .or_else(|| fallback_home.filter(|s| !s.is_empty()).map(PathBuf::from))
        .ok_or_else(|| format!("unable to resolve invoking user's home directory for {user}"))?;

    let validated_rt = runtime_dir
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| {
            fs::symlink_metadata(p)
                .ok()
                .is_some_and(|m| m.is_dir() && !m.file_type().is_symlink() && m.uid() == uid)
        });

    Ok(InvokingUser {
        uid,
        gid,
        user,
        home,
        runtime_dir: validated_rt,
    })
}

fn lookup_passwd_entry(uid: u32) -> (Option<String>, Option<PathBuf>) {
    let Ok(passwd) = fs::read_to_string("/etc/passwd") else {
        return (None, None);
    };
    let uid_s = uid.to_string();
    for line in passwd.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() >= 6 && cols[2] == uid_s {
            return (Some(cols[0].to_owned()), Some(PathBuf::from(cols[5])));
        }
    }
    (None, None)
}

fn open_regular_nofollow(path: &Path) -> Result<(File, TargetSnapshot, Vec<u8>), String> {
    if path.as_os_str().is_empty() || path.to_string_lossy().contains('\0') {
        return Err("invalid privileged target path".into());
    }
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(libc::ELOOP) {
                format!("refusing to edit symlink directly: {}", path.display())
            } else {
                format!("open {}: {e}", path.display())
            }
        })?;
    let meta = f
        .metadata()
        .map_err(|e| format!("stat {}: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("target is not a regular file: {}", path.display()));
    }
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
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
        hash: fnv1a_64(&bytes),
    };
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
        fs::set_permissions(&temp_dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("chmod private temp dir: {e}"))?;
        if chown_to_owner {
            chown_path(&temp_dir, owner_uid, owner_gid)
                .map_err(|e| format!("chown private temp dir: {e}"))?;
        }
        let temp_file = temp_dir.join(base_name);
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&temp_file)
            .map_err(|e| {
                let _ = fs::remove_dir_all(&temp_dir);
                format!("create private working copy: {e}")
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
            keep_on_drop: false,
        })
    }

    pub fn preserve_temp_copy(&mut self) {
        self.keep_on_drop = true;
    }

    /// Commits changes back to `target_path` atomically if and only if the
    /// working copy changed AND `target_path` has not been modified concurrently.
    pub fn write_back(&mut self, preserve_owner: bool) -> Result<bool, String> {
        let updated = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.temp_file)
            .and_then(|mut f| {
                let mut b = Vec::new();
                f.read_to_end(&mut b)?;
                Ok(b)
            })
            .map_err(|e| format!("read edited working copy: {e}"))?;

        if fnv1a_64(&updated) == self.snapshot.hash && updated.len() as u64 == self.snapshot.size {
            return Ok(false);
        }

        // Re-verify target file has not changed or turned into a symlink.
        let (_, current_snap, _) = open_regular_nofollow(&self.target_path)?;
        if current_snap.dev != self.snapshot.dev
            || current_snap.ino != self.snapshot.ino
            || current_snap.hash != self.snapshot.hash
            || current_snap.mtime_sec != self.snapshot.mtime_sec
            || current_snap.mtime_nsec != self.snapshot.mtime_nsec
        {
            self.preserve_temp_copy();
            return Err(format!(
                "conflict: {} changed externally while editing; refusing to overwrite. Your draft was preserved at {}",
                self.target_path.display(),
                self.temp_file.display()
            ));
        }

        let parent = self
            .target_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = self
            .target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dl_priv");
        let seq = PRIV_SEQ.fetch_add(1, Ordering::Relaxed);
        let stage = parent.join(format!(".{name}.dl_priv_{}_{seq}", std::process::id()));
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&stage)
            .map_err(|e| format!("create write-back temp file: {e}"))?;
        if let Err(e) = out.write_all(&updated).and_then(|()| out.sync_all()) {
            drop(out);
            let _ = fs::remove_file(&stage);
            return Err(format!("write temp file: {e}"));
        }
        if preserve_owner {
            if let Err(e) = fchown_fd(&out, self.snapshot.uid, self.snapshot.gid) {
                drop(out);
                let _ = fs::remove_file(&stage);
                return Err(format!("restore file ownership: {e}"));
            }
        }
        if let Err(e) = out.set_permissions(fs::Permissions::from_mode(self.snapshot.mode)) {
            drop(out);
            let _ = fs::remove_file(&stage);
            return Err(format!("restore file permissions: {e}"));
        }
        drop(out);
        if let Err(e) = fs::rename(&stage, &self.target_path) {
            let _ = fs::remove_file(&stage);
            self.preserve_temp_copy();
            return Err(format!(
                "atomic rename failed ({e}); draft preserved at {}",
                self.temp_file.display()
            ));
        }
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(true)
    }
}

impl Drop for PrivilegedWorkingCopy {
    fn drop(&mut self) {
        if !self.keep_on_drop {
            let _ = fs::remove_dir_all(&self.temp_dir);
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
    fn working_copy_write_back_preserves_mode_detects_conflict_and_rejects_symlinks() {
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
