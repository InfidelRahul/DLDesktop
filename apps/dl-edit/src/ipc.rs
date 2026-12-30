// SPDX-License-Identifier: MIT OR Apache-2.0
//! Secure per-user single-instance IPC for `dl-edit` over a `0600` Unix-domain
//! socket verified with Linux `SO_PEERCRED` peer-UID checks.
//!
//! Protocol (`DLEDIT_IPC_V1`, strictly allowlisted — zero command execution):
//! - Request: `DLEDIT_IPC_V1\n` followed by `key=value\n` lines and `END\n`,
//!   optionally followed by raw stdin bytes of exact declared `stdin_len`.
//! - Response: `OK <wait_id_csv>\n` or `ERR <reason>\n`.
//! - If `wait=true`, the server keeps the stream open until all tabs opened by
//!   that request are closed (or the app exits), then sends `CLOSED\n`.

use std::env;
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dl_kit::sdk::editor::TextEncoding;

const IPC_MAGIC: &str = "DLEDIT_IPC_V1";
const MAX_FIELD_LINES: usize = 512;
const MAX_LINE_BYTES: usize = 8 * 1024;
const MAX_FILES_PER_REQUEST: usize = 64;
const MAX_STDIN_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ACCEPTS_PER_TICK: usize = 16;
pub const MAX_WAIT_WATCHERS: usize = 64;

#[derive(Debug)]
pub enum IpcBindError {
    AlreadyRunning { path: PathBuf },
    StaleSocket { path: PathBuf, reason: String },
    PermissionDenied { path: PathBuf, source: io::Error },
    RuntimeDirUnavailable { path: PathBuf, reason: String },
    Unexpected { path: PathBuf, source: io::Error },
}

impl fmt::Display for IpcBindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRunning { path } => {
                write!(
                    f,
                    "another DL-Edit instance is already running at {}",
                    path.display()
                )
            }
            Self::StaleSocket { path, reason } => {
                write!(
                    f,
                    "stale or invalid IPC socket at {}: {reason}",
                    path.display()
                )
            }
            Self::PermissionDenied { path, source } => {
                write!(f, "IPC permission failure at {}: {source}", path.display())
            }
            Self::RuntimeDirUnavailable { path, reason } => {
                write!(
                    f,
                    "IPC runtime directory unavailable at {}: {reason}",
                    path.display()
                )
            }
            Self::Unexpected { path, source } => {
                write!(f, "IPC bind failure at {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for IpcBindError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenRequest {
    pub files: Vec<PathBuf>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub read_only: bool,
    pub encoding: Option<TextEncoding>,
    pub wait: bool,
    pub stdin_bytes: Option<Vec<u8>>,
}

pub struct IncomingRequest {
    pub request: OpenRequest,
    pub stream: UnixStream,
}

/// Resolves the per-user IPC socket path, validating `XDG_RUNTIME_DIR` when set.
pub fn resolve_socket_path() -> Result<PathBuf, IpcBindError> {
    let uid = current_euid();
    if let Some(rt) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_path = PathBuf::from(rt);
        if !rt_path.is_absolute() {
            return Err(IpcBindError::RuntimeDirUnavailable {
                path: rt_path,
                reason: "XDG_RUNTIME_DIR must be an absolute path".into(),
            });
        }
        let meta = fs::symlink_metadata(&rt_path).map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                IpcBindError::PermissionDenied {
                    path: rt_path.clone(),
                    source: e,
                }
            } else {
                IpcBindError::RuntimeDirUnavailable {
                    path: rt_path.clone(),
                    reason: e.to_string(),
                }
            }
        })?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(IpcBindError::RuntimeDirUnavailable {
                path: rt_path,
                reason: "XDG_RUNTIME_DIR is not a real directory".into(),
            });
        }
        if meta.uid() != uid {
            return Err(IpcBindError::PermissionDenied {
                path: rt_path,
                source: io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("owned by UID {}, expected {uid}", meta.uid()),
                ),
            });
        }
        Ok(rt_path.join("dl").join("dl-edit.sock"))
    } else {
        Ok(env::temp_dir()
            .join(format!("dl-edit-{uid}"))
            .join("dl-edit.sock"))
    }
}

pub fn current_euid() -> u32 {
    // SAFETY: `geteuid()` has no preconditions and always succeeds on POSIX.
    unsafe { libc::geteuid() }
}

fn verify_peer_uid(stream: &UnixStream, expected_uid: u32) -> io::Result<()> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` match Linux `SO_PEERCRED` contract.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if cred.uid != expected_uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "peer UID {} does not match owner UID {expected_uid}",
                cred.uid
            ),
        ));
    }
    Ok(())
}

fn ensure_private_dir(dir: &Path, expected_uid: u32) -> Result<(), IpcBindError> {
    if fs::symlink_metadata(dir).is_err() {
        fs::create_dir_all(dir).map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                IpcBindError::PermissionDenied {
                    path: dir.to_path_buf(),
                    source: e,
                }
            } else {
                IpcBindError::RuntimeDirUnavailable {
                    path: dir.to_path_buf(),
                    reason: format!("create directory failed: {e}"),
                }
            }
        })?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| {
            IpcBindError::PermissionDenied {
                path: dir.to_path_buf(),
                source: e,
            }
        })?;
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| IpcBindError::RuntimeDirUnavailable {
        path: dir.to_path_buf(),
        reason: e.to_string(),
    })?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(IpcBindError::PermissionDenied {
            path: dir.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC directory is not a real directory",
            ),
        });
    }
    if meta.uid() != expected_uid {
        return Err(IpcBindError::PermissionDenied {
            path: dir.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "IPC directory owned by UID {}, expected {expected_uid}",
                    meta.uid()
                ),
            ),
        });
    }
    let mode = meta.mode() & 0o777;
    if mode & 0o077 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| {
            IpcBindError::PermissionDenied {
                path: dir.to_path_buf(),
                source: e,
            }
        })?;
    }
    Ok(())
}

fn encode_field_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            '\0' => out.push_str("%00"),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_field_value(encoded: &str) -> Result<String, String> {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| "invalid escape in IPC message")?;
            let b = u8::from_str_radix(hex, 16).map_err(|_| "invalid hex escape in IPC message")?;
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "invalid UTF-8 in IPC message".into())
}

fn parse_encoding_strict(raw: &str) -> Result<TextEncoding, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => Ok(TextEncoding::Utf8),
        "utf-8 bom" | "utf-8-bom" | "utf8-bom" | "utf8bom" => Ok(TextEncoding::Utf8Bom),
        "latin-1" | "iso-8859-1" | "iso8859-1" | "latin1" => Ok(TextEncoding::Latin1),
        "utf-16le" | "utf-16-le" | "utf16le" => Ok(TextEncoding::Utf16Le),
        "utf-16be" | "utf-16-be" | "utf16be" => Ok(TextEncoding::Utf16Be),
        _ => Err(format!("invalid IPC encoding: {raw}")),
    }
}

fn read_bounded_line(
    reader: &mut BufReader<UnixStream>,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| format!("read IPC line: {e}"))?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            if buf.len() + pos + 1 > max_bytes {
                return Err("IPC header line exceeds maximum allowed length".into());
            }
            buf.extend_from_slice(&avail[..=pos]);
            reader.consume(pos + 1);
            break;
        }
        if buf.len() + avail.len() > max_bytes {
            return Err("IPC header line exceeds maximum allowed length".into());
        }
        let n = avail.len();
        buf.extend_from_slice(avail);
        reader.consume(n);
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| "invalid UTF-8 in IPC header line".into())
}

fn write_request(stream: &mut UnixStream, req: &OpenRequest) -> io::Result<()> {
    if req.files.len() > MAX_FILES_PER_REQUEST {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("too many files in IPC request (max {MAX_FILES_PER_REQUEST})"),
        ));
    }
    let mut header = format!("{IPC_MAGIC}\n");
    if let Some(l) = req.line {
        header.push_str(&format!("line={l}\n"));
    }
    if let Some(c) = req.column {
        header.push_str(&format!("column={c}\n"));
    }
    if req.read_only {
        header.push_str("readonly=1\n");
    }
    if req.wait {
        header.push_str("wait=1\n");
    }
    if let Some(enc) = req.encoding {
        header.push_str(&format!("encoding={}\n", enc.label()));
    }
    for p in &req.files {
        header.push_str(&format!(
            "file={}\n",
            encode_field_value(&p.to_string_lossy())
        ));
    }
    if let Some(ref bytes) = req.stdin_bytes {
        if bytes.len() > MAX_STDIN_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "stdin payload exceeds 16 MiB IPC limit",
            ));
        }
        header.push_str(&format!("stdin_len={}\n", bytes.len()));
    }
    header.push_str("END\n");
    stream.write_all(header.as_bytes())?;
    if let Some(ref bytes) = req.stdin_bytes {
        stream.write_all(bytes)?;
    }
    stream.flush()
}

fn read_request(stream: &mut UnixStream) -> Result<OpenRequest, String> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let Some(magic) = read_bounded_line(&mut reader, MAX_LINE_BYTES)? else {
        return Err("empty IPC protocol header".into());
    };
    if magic.trim_end_matches(['\r', '\n']) != IPC_MAGIC {
        return Err("invalid IPC protocol header".into());
    }
    let mut req = OpenRequest::default();
    let mut stdin_len: Option<usize> = None;
    let mut saw_end = false;
    for _ in 0..MAX_FIELD_LINES {
        let Some(line) = read_bounded_line(&mut reader, MAX_LINE_BYTES)? else {
            return Err("truncated IPC request".into());
        };
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "END" {
            saw_end = true;
            break;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!("malformed IPC field: {trimmed}"));
        };
        match k {
            "line" => {
                let n = v.parse::<usize>().map_err(|_| "invalid IPC line")?;
                if n == 0 {
                    return Err("IPC line must be >= 1".into());
                }
                req.line = Some(n);
            }
            "column" => {
                let n = v.parse::<usize>().map_err(|_| "invalid IPC column")?;
                if n == 0 {
                    return Err("IPC column must be >= 1".into());
                }
                req.column = Some(n);
            }
            "readonly" => match v {
                "0" => req.read_only = false,
                "1" => req.read_only = true,
                _ => return Err("invalid IPC readonly flag".into()),
            },
            "wait" => match v {
                "0" => req.wait = false,
                "1" => req.wait = true,
                _ => return Err("invalid IPC wait flag".into()),
            },
            "encoding" => req.encoding = Some(parse_encoding_strict(v)?),
            "file" => {
                if req.files.len() >= MAX_FILES_PER_REQUEST {
                    return Err(format!(
                        "IPC request exceeds maximum file count ({MAX_FILES_PER_REQUEST})"
                    ));
                }
                let p = decode_field_value(v)?;
                if p.contains('\0') || p.is_empty() {
                    return Err("invalid file path in IPC request".into());
                }
                req.files.push(PathBuf::from(p));
            }
            "stdin_len" => {
                if stdin_len.is_some() {
                    return Err("duplicate stdin_len field in IPC request".into());
                }
                let len = v.parse::<usize>().map_err(|_| "invalid stdin_len")?;
                if len > MAX_STDIN_BYTES {
                    return Err("stdin payload exceeds 16 MiB IPC limit".into());
                }
                stdin_len = Some(len);
            }
            other => return Err(format!("unknown IPC field: {other}")),
        }
    }
    if !saw_end {
        return Err("IPC request missing END terminator".into());
    }
    if let Some(len) = stdin_len {
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .map_err(|e| format!("read stdin payload: {e}"))?;
        req.stdin_bytes = Some(buf);
    }
    Ok(req)
}

pub fn reply_ok(stream: &mut UnixStream, tab_ids: &[u64]) -> io::Result<()> {
    let csv: Vec<String> = tab_ids.iter().map(u64::to_string).collect();
    writeln!(stream, "OK {}", csv.join(","))?;
    stream.flush()
}

pub fn reply_err(stream: &mut UnixStream, msg: &str) -> io::Result<()> {
    let clean = msg.replace(['\r', '\n'], " ");
    writeln!(stream, "ERR {clean}")?;
    stream.flush()
}

pub fn notify_closed(stream: &mut UnixStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
    let _ = stream.write_all(b"CLOSED\n");
    let _ = stream.flush();
}

/// Returns `true` when the peer side of a `--wait` IPC stream has disconnected.
pub fn peer_disconnected(stream: &UnixStream) -> bool {
    let mut byte: u8 = 0;
    // SAFETY: valid open fd, 1-byte buffer, non-blocking peek.
    let rc = unsafe {
        libc::recv(
            stream.as_raw_fd(),
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    if rc == 0 {
        return true;
    }
    if rc < 0 {
        let err = io::Error::last_os_error();
        return !matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
        );
    }
    false
}

/// Attempts to forward `req` to a running single-instance server at `socket_path`.
/// Returns `Ok(None)` if no instance is listening; returns `Ok(Some(()))` when
/// forwarded (and blocks until `CLOSED` if `req.wait` is set).
pub fn try_forward(socket_path: &Path, req: &OpenRequest) -> Result<Option<()>, String> {
    let mut stream = match UnixStream::connect(socket_path) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(format!("connect {}: {e}", socket_path.display())),
    };
    let expected_uid = current_euid();
    verify_peer_uid(&stream, expected_uid)
        .map_err(|e| format!("IPC server verification failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    write_request(&mut stream, req).map_err(|e| format!("send IPC request: {e}"))?;

    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut resp = String::new();
    let n = reader
        .read_line(&mut resp)
        .map_err(|e| format!("read IPC response: {e}"))?;
    if n == 0 {
        return Err("existing DL-Edit instance closed connection unexpectedly".into());
    }
    let trimmed = resp.trim_end();
    if let Some(err) = trimmed.strip_prefix("ERR ") {
        return Err(err.to_owned());
    }
    if !trimmed.starts_with("OK") {
        return Err(format!("unexpected IPC reply: {trimmed}"));
    }

    if req.wait {
        // Remove read timeout so terminal waits cleanly until tab(s) close.
        let _ = stream.set_read_timeout(None);
        let mut wait_line = String::new();
        let _ = reader.read_line(&mut wait_line);
    }
    Ok(Some(()))
}

/// Non-blocking single-instance Unix-domain socket listener polled on `on_tick`.
pub struct IpcServer {
    socket_path: PathBuf,
    listener: UnixListener,
    owner_uid: u32,
    socket_dev: u64,
    socket_ino: u64,
}

impl IpcServer {
    pub fn bind(socket_path: PathBuf) -> Result<Self, IpcBindError> {
        let uid = current_euid();
        if let Some(parent) = socket_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            ensure_private_dir(parent, uid)?;
        }
        match fs::symlink_metadata(&socket_path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(IpcBindError::PermissionDenied {
                        path: socket_path,
                        source: io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "refusing to unlink symlink at IPC socket path",
                        ),
                    });
                }
                if !meta.file_type().is_socket() {
                    return Err(IpcBindError::StaleSocket {
                        path: socket_path,
                        reason: "existing entry is not a Unix domain socket".into(),
                    });
                }
                if meta.uid() != uid {
                    return Err(IpcBindError::PermissionDenied {
                        path: socket_path,
                        source: io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            format!("stale socket owned by UID {}, expected {uid}", meta.uid()),
                        ),
                    });
                }
                match UnixStream::connect(&socket_path) {
                    Ok(probe) => {
                        verify_peer_uid(&probe, uid).map_err(|e| {
                            IpcBindError::PermissionDenied {
                                path: socket_path.clone(),
                                source: e,
                            }
                        })?;
                        return Err(IpcBindError::AlreadyRunning { path: socket_path });
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                        ) =>
                    {
                        fs::remove_file(&socket_path).map_err(|rm_err| {
                            if rm_err.kind() == io::ErrorKind::PermissionDenied {
                                IpcBindError::PermissionDenied {
                                    path: socket_path.clone(),
                                    source: rm_err,
                                }
                            } else {
                                IpcBindError::StaleSocket {
                                    path: socket_path.clone(),
                                    reason: format!("failed to remove stale socket: {rm_err}"),
                                }
                            }
                        })?;
                    }
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                        return Err(IpcBindError::PermissionDenied {
                            path: socket_path,
                            source: e,
                        });
                    }
                    Err(e) => {
                        return Err(IpcBindError::Unexpected {
                            path: socket_path,
                            source: e,
                        });
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                return Err(IpcBindError::PermissionDenied {
                    path: socket_path,
                    source: e,
                });
            }
            Err(e) => {
                return Err(IpcBindError::Unexpected {
                    path: socket_path,
                    source: e,
                });
            }
        }

        let listener = UnixListener::bind(&socket_path).map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                IpcBindError::PermissionDenied {
                    path: socket_path.clone(),
                    source: e,
                }
            } else {
                IpcBindError::Unexpected {
                    path: socket_path.clone(),
                    source: e,
                }
            }
        })?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
            let _ = fs::remove_file(&socket_path);
            IpcBindError::PermissionDenied {
                path: socket_path.clone(),
                source: e,
            }
        })?;
        listener.set_nonblocking(true).map_err(|e| {
            let _ = fs::remove_file(&socket_path);
            IpcBindError::Unexpected {
                path: socket_path.clone(),
                source: e,
            }
        })?;
        let bound_meta = fs::symlink_metadata(&socket_path).map_err(|e| {
            let _ = fs::remove_file(&socket_path);
            IpcBindError::Unexpected {
                path: socket_path.clone(),
                source: e,
            }
        })?;
        Ok(Self {
            socket_path,
            listener,
            owner_uid: uid,
            socket_dev: bound_meta.dev(),
            socket_ino: bound_meta.ino(),
        })
    }

    pub fn poll_incoming(&self) -> Vec<IncomingRequest> {
        let mut out = Vec::new();
        for _ in 0..MAX_ACCEPTS_PER_TICK {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    if verify_peer_uid(&stream, self.owner_uid).is_err() {
                        let _ = reply_err(&mut stream, "peer UID rejected");
                        continue;
                    }
                    match read_request(&mut stream) {
                        Ok(req) => out.push(IncomingRequest {
                            request: req,
                            stream,
                        }),
                        Err(e) => {
                            let _ = reply_err(&mut stream, &e);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        out
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        if let Ok(meta) = fs::symlink_metadata(&self.socket_path) {
            if meta.dev() == self.socket_dev && meta.ino() == self.socket_ino {
                let _ = fs::remove_file(&self.socket_path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_roundtrips_requests_wait_and_enforces_0600_permissions() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let server = IpcServer::bind(sock.clone()).unwrap();
        assert_eq!(
            fs::metadata(&sock).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let req = OpenRequest {
            files: vec![PathBuf::from("/tmp/hello नमस्ते.rs")],
            line: Some(42),
            column: Some(7),
            read_only: true,
            encoding: Some(TextEncoding::Utf8Bom),
            wait: true,
            stdin_bytes: Some(b"piped line\n".to_vec()),
        };
        let sock_cl = sock.clone();
        let req_cl = req.clone();
        let client = std::thread::spawn(move || try_forward(&sock_cl, &req_cl));

        let mut received = None;
        for _ in 0..50 {
            let mut batch = server.poll_incoming();
            if let Some(item) = batch.pop() {
                received = Some(item);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut inc = received.expect("server received IPC request");
        assert_eq!(inc.request, req);
        reply_ok(&mut inc.stream, &[101]).unwrap();
        notify_closed(&mut inc.stream);
        assert_eq!(client.join().unwrap().unwrap(), Some(()));

        // After drop, stale-free path returns Ok(None).
        drop(server);
        assert_eq!(try_forward(&sock, &OpenRequest::default()).unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_recovers_stale_socket_rejects_bad_paths_and_detects_already_running() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_bind_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();

        // 1. Stale Unix socket is cleaned up and rebound.
        let sock = dir.join("stale.sock");
        {
            let _dead = UnixListener::bind(&sock).unwrap();
            // Dropping UnixListener leaves the socket file behind on disk.
        }
        assert!(sock.exists());
        let srv = IpcServer::bind(sock.clone()).expect("stale socket recovered");

        // 2. Second bind while live reports AlreadyRunning.
        assert!(matches!(
            IpcServer::bind(sock.clone()),
            Err(IpcBindError::AlreadyRunning { .. })
        ));

        // 3. Regular file at socket path is refused (StaleSocket).
        let reg = dir.join("regular.sock");
        fs::write(&reg, b"not a socket").unwrap();
        assert!(matches!(
            IpcServer::bind(reg.clone()),
            Err(IpcBindError::StaleSocket { .. })
        ));
        assert_eq!(fs::read(&reg).unwrap(), b"not a socket");

        // 4. Symlink at socket path is refused (PermissionDenied).
        let link = dir.join("link.sock");
        std::os::unix::fs::symlink(&sock, &link).unwrap();
        assert!(matches!(
            IpcServer::bind(link.clone()),
            Err(IpcBindError::PermissionDenied { .. })
        ));

        // 5. Permission failure in read-only parent dir reports PermissionDenied.
        let ro = dir.join("ro_dir");
        fs::create_dir(&ro).unwrap();
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o555)).unwrap();
        if current_euid() != 0 {
            let err = IpcServer::bind(ro.join("sub").join("dl-edit.sock"));
            assert!(matches!(err, Err(IpcBindError::PermissionDenied { .. })));
        }
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o700)).unwrap();

        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_rejects_invalid_oversized_and_truncated_messages_and_handles_multiple_clients() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_proto_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let srv = IpcServer::bind(sock.clone()).unwrap();

        let send_raw = |s_path: PathBuf, payload: Vec<u8>| -> String {
            let mut s = UnixStream::connect(&s_path).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let _ = s.write_all(&payload);
            let _ = s.flush();
            let _ = s.shutdown(std::net::Shutdown::Write);
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            out
        };

        let cases: Vec<Vec<u8>> = vec![
            b"BADMAGIC\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nfile=/tmp/a\n".to_vec(), // missing END
            b"DLEDIT_IPC_V1\nunknown=1\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nencoding=bogus\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nline=0\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nreadonly=maybe\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nstdin_len=1\nstdin_len=2\nEND\na".to_vec(),
            {
                let mut big = b"DLEDIT_IPC_V1\nfile=".to_vec();
                big.extend(std::iter::repeat_n(b'a', MAX_LINE_BYTES + 128));
                big.extend_from_slice(b"\nEND\n");
                big
            },
            {
                let mut many = b"DLEDIT_IPC_V1\n".to_vec();
                for i in 0..=MAX_FILES_PER_REQUEST {
                    many.extend_from_slice(format!("file=/tmp/f{i}.txt\n").as_bytes());
                }
                many.extend_from_slice(b"END\n");
                many
            },
        ];

        for payload in cases {
            let s_cl = sock.clone();
            let handle = std::thread::spawn(move || send_raw(s_cl, payload));
            let mut polled = 0;
            while !handle.is_finished() && polled < 50 {
                assert!(srv.poll_incoming().is_empty());
                std::thread::sleep(Duration::from_millis(5));
                polled += 1;
            }
            let reply = handle.join().unwrap();
            assert!(
                reply.starts_with("ERR "),
                "expected ERR reply, got {reply:?}"
            );
        }

        // Multiple simultaneous clients with multiple files in one request.
        let mut threads = Vec::new();
        for c in 0..4 {
            let s_cl = sock.clone();
            threads.push(std::thread::spawn(move || {
                let req = OpenRequest {
                    files: vec![
                        PathBuf::from(format!("/tmp/client_{c}_a.rs")),
                        PathBuf::from(format!("/tmp/client_{c}_b.md")),
                    ],
                    ..Default::default()
                };
                try_forward(&s_cl, &req)
            }));
        }
        let mut received = 0;
        for _ in 0..60 {
            for mut inc in srv.poll_incoming() {
                assert_eq!(inc.request.files.len(), 2);
                reply_ok(&mut inc.stream, &[1, 2]).unwrap();
                received += 1;
            }
            if received == 4 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(received, 4);
        for t in threads {
            assert_eq!(t.join().unwrap().unwrap(), Some(()));
        }

        // Abrupt client disconnect detected by `peer_disconnected`.
        let disc_sock = sock.clone();
        let disc_client = std::thread::spawn(move || {
            let mut s = UnixStream::connect(&disc_sock).unwrap();
            let req = OpenRequest {
                files: vec![PathBuf::from("/tmp/wait_disc.txt")],
                wait: true,
                ..Default::default()
            };
            write_request(&mut s, &req).unwrap();
            drop(s);
        });
        let mut got_disc = None;
        for _ in 0..50 {
            if let Some(item) = srv.poll_incoming().pop() {
                got_disc = Some(item);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        disc_client.join().unwrap();
        let mut item = got_disc.expect("received wait request");
        // Wait briefly for kernel FIN delivery.
        let mut dead = false;
        for _ in 0..20 {
            if peer_disconnected(&item.stream) {
                dead = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(dead, "expected peer_disconnected to detect dropped client");
        notify_closed(&mut item.stream); // Must never panic on broken pipe.

        // Drop does not unlink a socket file replaced by another inode.
        drop(srv);
        let replacement = UnixListener::bind(&sock).unwrap();
        drop(replacement);
        let _ = fs::remove_dir_all(&dir);
    }
}
