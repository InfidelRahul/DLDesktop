// SPDX-License-Identifier: MIT OR Apache-2.0
//! Directory-relative, no-follow (`openat`/`mkdirat`/`unlinkat`) filesystem
//! primitives defeating TOCTOU symlink races during archive extraction and
//! file replacement.

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::path::{Component, Path};

/// Holds a verified directory file descriptor (`O_DIRECTORY | O_CLOEXEC`).
pub struct DirFd(File);

impl DirFd {
    /// Opens an existing directory strictly without following the final symlink
    /// (use `open_root` for an already-canonicalized destination root).
    pub fn open_root(dir: &Path) -> io::Result<Self> {
        let c = path_to_cstr(dir)?;
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { File::from_raw_fd(fd) }))
    }

    pub fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    /// Creates (if absent) and opens a single child directory component relative
    /// to `self` without following symlinks at any step.
    pub fn open_or_create_subdir(&self, name: &str) -> io::Result<Self> {
        let cname = component_cstr(name)?;
        let mk = unsafe { libc::mkdirat(self.as_raw_fd(), cname.as_ptr(), 0o755) };
        if mk < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EEXIST) {
                return Err(err);
            }
        }
        let fd = unsafe {
            libc::openat(
                self.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ELOOP) || err.raw_os_error() == Some(libc::ENOTDIR)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("Refusing symlink or non-directory component: {name}"),
                ));
            }
            return Err(err);
        }
        Ok(Self(unsafe { File::from_raw_fd(fd) }))
    }

    /// Walks/creates parent directory components relative to `self` and returns
    /// the parent `DirFd` plus final leaf filename.
    pub fn open_parent_nofollow_create(&self, rel: &Path) -> io::Result<(Self, String)> {
        let comps: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                Component::CurDir => None,
                _ => None,
            })
            .collect();
        if comps.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Empty relative path",
            ));
        }
        let dup_fd = unsafe { libc::fcntl(self.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut cur = Self(unsafe { File::from_raw_fd(dup_fd) });
        for seg in &comps[..comps.len() - 1] {
            cur = cur.open_or_create_subdir(seg)?;
        }
        Ok((cur, comps[comps.len() - 1].clone()))
    }

    /// Checks whether a direct child exists (without following symlinks).
    pub fn exists_nofollow(&self, name: &str) -> bool {
        let Ok(cname) = component_cstr(name) else {
            return false;
        };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            libc::fstatat(
                self.as_raw_fd(),
                cname.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        rc == 0
    }

    /// Unlinks a direct non-directory child without following symlinks.
    pub fn unlink_nofollow(&self, name: &str) -> io::Result<()> {
        let cname = component_cstr(name)?;
        let rc = unsafe { libc::unlinkat(self.as_raw_fd(), cname.as_ptr(), 0) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ENOENT) {
                return Err(err);
            }
        }
        Ok(())
    }

    /// Atomically creates a brand-new regular file relative to `self` with
    /// `O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC`. When `replace` is true,
    /// unlinks any existing non-directory entry first so symlinks are NEVER
    /// followed or overwritten through their target.
    pub fn create_file_nofollow(&self, name: &str, replace: bool, mode: u32) -> io::Result<File> {
        let cname = component_cstr(name)?;
        if replace {
            let rc = unsafe { libc::unlinkat(self.as_raw_fd(), cname.as_ptr(), 0) };
            if rc < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::ENOENT) {
                    return Err(err);
                }
            }
        }
        let fd = unsafe {
            libc::openat(
                self.as_raw_fd(),
                cname.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode & 0o666,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn path_to_cstr(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Path contains NUL byte"))
}

fn component_cstr(name: &str) -> io::Result<CString> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Unsafe path component: {name}"),
        ));
    }
    CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Component contains NUL byte"))
}

/// Creates a regular file at `dst` without following symlinks at the final
/// component (and unlinking any existing symlink/file first when `replace` is true).
pub fn create_file_nofollow_abs(dst: &Path, replace: bool, mode: u32) -> io::Result<File> {
    let parent = dst
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Destination has no parent"))?;
    let name = dst
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid filename"))?;
    let p_canon = parent.canonicalize()?;
    let dir_fd = DirFd::open_root(&p_canon)?;
    dir_fd.create_file_nofollow(name, replace, mode)
}
