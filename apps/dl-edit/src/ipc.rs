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
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dl_kit::sdk::editor::TextEncoding;

const IPC_MAGIC: &str = "DLEDIT_IPC_V1";
const MAX_FIELD_LINES: usize = 512;
const MAX_STDIN_BYTES: usize = 16 * 1024 * 1024;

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

pub fn default_socket_path() -> PathBuf {
    let uid = current_euid();
    if let Some(rt) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        PathBuf::from(rt).join("dl").join("dl-edit.sock")
    } else {
        env::temp_dir()
            .join(format!("dl-edit-{uid}"))
            .join("dl-edit.sock")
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

fn ensure_private_dir(dir: &Path, expected_uid: u32) -> io::Result<()> {
    if !dir.exists() {
        fs::create_dir_all(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("IPC directory {} is not a real directory", dir.display()),
        ));
    }
    if meta.uid() != expected_uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "IPC directory {} is owned by UID {}, expected {expected_uid}",
                dir.display(),
                meta.uid()
            ),
        ));
    }
    let mode = meta.mode() & 0o777;
    if mode & 0o077 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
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

fn write_request(stream: &mut UnixStream, req: &OpenRequest) -> io::Result<()> {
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
    let mut magic = String::new();
    let n = reader
        .read_line(&mut magic)
        .map_err(|e| format!("read IPC magic: {e}"))?;
    if n == 0 || magic.trim_end() != IPC_MAGIC {
        return Err("invalid IPC protocol header".into());
    }
    let mut req = OpenRequest::default();
    let mut stdin_len: Option<usize> = None;
    for _ in 0..MAX_FIELD_LINES {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("read IPC field: {e}"))?;
        if read == 0 {
            return Err("truncated IPC request".into());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "END" {
            break;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!("malformed IPC field: {trimmed}"));
        };
        match k {
            "line" => {
                let n = v.parse::<usize>().map_err(|_| "invalid IPC line")?;
                req.line = Some(n.max(1));
            }
            "column" => {
                let n = v.parse::<usize>().map_err(|_| "invalid IPC column")?;
                req.column = Some(n.max(1));
            }
            "readonly" => req.read_only = v == "1",
            "wait" => req.wait = v == "1",
            "encoding" => req.encoding = Some(TextEncoding::from_label(v)),
            "file" => {
                let p = decode_field_value(v)?;
                if p.contains('\0') || p.is_empty() {
                    return Err("invalid file path in IPC request".into());
                }
                req.files.push(PathBuf::from(p));
            }
            "stdin_len" => {
                let len = v.parse::<usize>().map_err(|_| "invalid stdin_len")?;
                if len > MAX_STDIN_BYTES {
                    return Err("stdin payload exceeds 16 MiB IPC limit".into());
                }
                stdin_len = Some(len);
            }
            other => return Err(format!("unknown IPC field: {other}")),
        }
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
    let _ = stream.write_all(b"CLOSED\n");
    let _ = stream.flush();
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
}

impl IpcServer {
    pub fn bind(socket_path: PathBuf) -> io::Result<Self> {
        let uid = current_euid();
        if let Some(parent) = socket_path.parent() {
            ensure_private_dir(parent, uid)?;
        }
        if socket_path.exists() {
            // Check if live instance is already bound; otherwise clean stale socket owned by us.
            if UnixStream::connect(&socket_path).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "another DL-Edit instance is already running",
                ));
            }
            let meta = fs::symlink_metadata(&socket_path)?;
            if meta.uid() != uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "stale socket is not owned by current user",
                ));
            }
            if !meta.file_type().is_symlink() {
                let _ = fs::remove_file(&socket_path);
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "refusing to unlink symlink at IPC socket path",
                ));
            }
        }
        let listener = UnixListener::bind(&socket_path)?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            socket_path,
            listener,
            owner_uid: uid,
        })
    }

    pub fn poll_incoming(&self) -> Vec<IncomingRequest> {
        let mut out = Vec::new();
        loop {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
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
        let _ = fs::remove_file(&self.socket_path);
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
}
