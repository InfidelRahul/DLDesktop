// SPDX-License-Identifier: MIT OR Apache-2.0
//! Incremental, non-blocking, per-user single-instance IPC for `dl-edit` over a
//! `0600` Unix-domain socket verified with Linux `SO_PEERCRED` peer-UID checks.
//!
//! Protocol (`DLEDIT_IPC_V1`, strictly allowlisted — zero command execution):
//! - Request: `DLEDIT_IPC_V1\n` followed by `key=value\n` lines and `END\n`,
//!   optionally followed by raw stdin bytes of exact declared `stdin_len`.
//! - Response: `OK <wait_id_csv>\n` or `ERR <reason>\n`.
//! - If `wait=true`, the server keeps the duplex stream open until all tabs
//!   opened by that request are closed (or the app exits), then writes
//!   `CLOSED\n` non-blockingly.
//!
//! Responsiveness architecture:
//! - Every accepted socket is placed in non-blocking mode immediately.
//! - Zero blocking reads, writes, or `read_exact` calls execute on the UI loop.
//! - Each connection owns independent incremental state (`ConnState`) with
//!   strict monotonic idle and absolute total-request deadlines (`Instant`).
//! - Fair round-robin polling enforces per-tick accept, request, read-chunk,
//!   and wall-clock work budgets so slow clients never starve valid clients.
//! - Queued responses (`OK`, `ERR`, `CLOSED`) flush incrementally; waiters live
//!   in a separate bounded list so pending connection floods cannot drop close
//!   notifications.
//! - Stdin buffers reserve at most `initial_payload_reserve` upfront and grow
//!   only as validated bytes arrive, preventing upfront multi-MiB allocation
//!   attacks.

use std::collections::VecDeque;
use std::env;
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dl_kit::sdk::editor::TextEncoding;

const IPC_MAGIC: &str = "DLEDIT_IPC_V1";
const SCRATCH_BYTES: usize = 8 * 1024;
const CLOSED_MSG: &[u8] = b"CLOSED\n";
const BUSY_MSG: &[u8] = b"ERR server busy: too many pending IPC connections\n";
const MAX_WAITERS_MSG: &str = "too many waiting IPC clients";

/// Centralized resource limits and monotonic deadlines for `IpcServer`.
///
/// Defaults are sized generously for legitimate local CLI launches while
/// bounding memory, file descriptors, and per-tick latency under slow or
/// adversarial local traffic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcLimits {
    /// Maximum concurrent in-flight connections being parsed or flushed.
    pub max_pending_connections: usize,
    /// Maximum concurrent `--wait` clients waiting for document closure.
    pub max_wait_watchers: usize,
    /// Maximum `accept()` calls performed during a single polling tick.
    pub max_accepts_per_tick: usize,
    /// Maximum validated requests delivered to the editor per tick.
    pub max_requests_per_tick: usize,
    /// Monotonic wall-clock processing budget per polling tick.
    pub max_tick_budget: Duration,
    /// Maximum bytes read from a single connection per polling turn.
    pub max_read_chunk_bytes: usize,
    /// Maximum byte length of a single header line (including terminator).
    pub max_line_bytes: usize,
    /// Maximum header field lines allowed before `END`.
    pub max_header_lines: usize,
    /// Maximum cumulative header bytes (magic + fields + `END\n`).
    pub max_header_bytes: usize,
    /// Maximum `file=` paths allowed in a single request.
    pub max_files_per_request: usize,
    /// Maximum `stdin_len` payload allowed in a single request.
    pub max_stdin_bytes: usize,
    /// Maximum cumulative bytes read for an entire request (headers + stdin).
    pub max_total_request_bytes: usize,
    /// Maximum time allowed between forward-progress reads/writes.
    pub max_idle_time: Duration,
    /// Absolute deadline from `accept()` until request parsing completes.
    pub max_request_time: Duration,
    /// Maximum time allowed to finish flushing a queued response.
    pub max_response_write_time: Duration,
    /// Maximum initial allocation reserved when entering payload reading.
    pub initial_payload_reserve: usize,
}

impl Default for IpcLimits {
    fn default() -> Self {
        let max_header_bytes = 64 * 1024;
        let max_stdin_bytes = 16 * 1024 * 1024;
        Self {
            max_pending_connections: 32,
            max_wait_watchers: 64,
            max_accepts_per_tick: 16,
            max_requests_per_tick: 8,
            max_tick_budget: Duration::from_millis(8),
            max_read_chunk_bytes: 64 * 1024,
            max_line_bytes: 8 * 1024,
            max_header_lines: 512,
            max_header_bytes,
            max_files_per_request: 64,
            max_stdin_bytes,
            max_total_request_bytes: max_header_bytes + max_stdin_bytes,
            max_idle_time: Duration::from_secs(2),
            max_request_time: Duration::from_secs(10),
            max_response_write_time: Duration::from_secs(2),
            initial_payload_reserve: 64 * 1024,
        }
    }
}

/// Lightweight counters tracking IPC lifecycle outcomes without per-client log spam.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IpcStats {
    pub accepted: u64,
    pub completed: u64,
    pub rejected: u64,
    pub expired: u64,
    pub dropped_over_limit: u64,
    pub disconnected: u64,
}

/// Opaque identifier for a pending IPC connection owned by `IpcServer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionId(u64);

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

/// A fully validated request ready for the editor to apply without blocking.
pub struct ReadyRequest {
    pub id: ConnectionId,
    pub request: OpenRequest,
}

#[derive(Clone, Debug)]
enum AfterWrite {
    Close,
    Wait { tab_ids: Vec<u64> },
}

#[derive(Debug)]
enum ConnState {
    ReadingHeader,
    ReadingStdin {
        expected: usize,
        received: usize,
        buf: Vec<u8>,
    },
    AwaitingDelivery,
    WritingResponse {
        buf: Vec<u8>,
        offset: usize,
        next: AfterWrite,
    },
    Closed,
}

struct IpcConnection {
    id: ConnectionId,
    stream: UnixStream,
    state: ConnState,
    accepted_at: Instant,
    last_progress_at: Instant,
    header_line_buf: Vec<u8>,
    magic_seen: bool,
    header_lines: usize,
    header_bytes: usize,
    total_bytes_read: usize,
    seen_line: bool,
    seen_column: bool,
    seen_readonly: bool,
    seen_wait: bool,
    seen_encoding: bool,
    stdin_len: Option<usize>,
    request: OpenRequest,
    /// Tracks whether the connection exited due to expiration/rejection/disconnect.
    rejected_counted: bool,
    expired_counted: bool,
    disconnected_counted: bool,
}

impl IpcConnection {
    fn new(id: ConnectionId, stream: UnixStream, now: Instant) -> Self {
        Self {
            id,
            stream,
            state: ConnState::ReadingHeader,
            accepted_at: now,
            last_progress_at: now,
            header_line_buf: Vec::new(),
            magic_seen: false,
            header_lines: 0,
            header_bytes: 0,
            total_bytes_read: 0,
            seen_line: false,
            seen_column: false,
            seen_readonly: false,
            seen_wait: false,
            seen_encoding: false,
            stdin_len: None,
            request: OpenRequest::default(),
            rejected_counted: false,
            expired_counted: false,
            disconnected_counted: false,
        }
    }

    fn queue_error(&mut self, msg: &str, now: Instant) {
        if !self.expired_counted {
            self.rejected_counted = true;
        }
        let clean = msg.replace(['\r', '\n'], " ");
        let mut buf = Vec::with_capacity(clean.len() + 5);
        buf.extend_from_slice(b"ERR ");
        buf.extend_from_slice(clean.as_bytes());
        buf.push(b'\n');
        self.header_line_buf.clear();
        self.header_line_buf.shrink_to(0);
        self.state = ConnState::WritingResponse {
            buf,
            offset: 0,
            next: AfterWrite::Close,
        };
        self.last_progress_at = now;
    }

    fn queue_expired(&mut self, msg: &str, now: Instant) {
        self.expired_counted = true;
        self.queue_error(msg, now);
    }

    fn queue_ok(&mut self, tab_ids: &[u64], wait: bool, now: Instant) {
        let mut buf = Vec::with_capacity(4 + tab_ids.len() * 8);
        buf.extend_from_slice(b"OK ");
        for (i, id) in tab_ids.iter().enumerate() {
            if i > 0 {
                buf.push(b',');
            }
            buf.extend_from_slice(id.to_string().as_bytes());
        }
        buf.push(b'\n');
        let next = if wait && !tab_ids.is_empty() {
            AfterWrite::Wait {
                tab_ids: tab_ids.to_vec(),
            }
        } else {
            AfterWrite::Close
        };
        self.state = ConnState::WritingResponse {
            buf,
            offset: 0,
            next,
        };
        self.last_progress_at = now;
    }

    fn mark_disconnected(&mut self) {
        self.disconnected_counted = true;
        self.state = ConnState::Closed;
    }

    fn parse_header_line(&mut self, raw_line: &[u8], limits: &IpcLimits) -> Result<bool, String> {
        let Ok(s) = std::str::from_utf8(raw_line) else {
            return Err("invalid UTF-8 in IPC header line".into());
        };
        let trimmed = s.strip_suffix('\r').unwrap_or(s);

        if !self.magic_seen {
            if trimmed != IPC_MAGIC {
                return Err("invalid IPC protocol header".into());
            }
            self.magic_seen = true;
            return Ok(false);
        }

        if trimmed == "END" {
            return Ok(true);
        }

        if self.header_lines >= limits.max_header_lines {
            return Err("IPC request exceeded maximum header lines".into());
        }
        self.header_lines += 1;

        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!("malformed IPC field: {trimmed}"));
        };
        match k {
            "line" => {
                if self.seen_line {
                    return Err("duplicate line field in IPC request".into());
                }
                let n = v.parse::<usize>().map_err(|_| "invalid IPC line")?;
                if n == 0 {
                    return Err("IPC line must be >= 1".into());
                }
                self.seen_line = true;
                self.request.line = Some(n);
            }
            "column" => {
                if self.seen_column {
                    return Err("duplicate column field in IPC request".into());
                }
                let n = v.parse::<usize>().map_err(|_| "invalid IPC column")?;
                if n == 0 {
                    return Err("IPC column must be >= 1".into());
                }
                self.seen_column = true;
                self.request.column = Some(n);
            }
            "readonly" => {
                if self.seen_readonly {
                    return Err("duplicate readonly field in IPC request".into());
                }
                match v {
                    "0" => self.request.read_only = false,
                    "1" => self.request.read_only = true,
                    _ => return Err("invalid IPC readonly flag".into()),
                }
                self.seen_readonly = true;
            }
            "wait" => {
                if self.seen_wait {
                    return Err("duplicate wait field in IPC request".into());
                }
                match v {
                    "0" => self.request.wait = false,
                    "1" => self.request.wait = true,
                    _ => return Err("invalid IPC wait flag".into()),
                }
                self.seen_wait = true;
            }
            "encoding" => {
                if self.seen_encoding {
                    return Err("duplicate encoding field in IPC request".into());
                }
                self.request.encoding = Some(parse_encoding_strict(v)?);
                self.seen_encoding = true;
            }
            "file" => {
                if self.request.files.len() >= limits.max_files_per_request {
                    return Err(format!(
                        "IPC request exceeds maximum file count ({})",
                        limits.max_files_per_request
                    ));
                }
                let p = decode_field_value(v)?;
                if p.contains('\0') || p.is_empty() {
                    return Err("invalid file path in IPC request".into());
                }
                self.request.files.push(PathBuf::from(p));
            }
            "stdin_len" => {
                if self.stdin_len.is_some() {
                    return Err("duplicate stdin_len field in IPC request".into());
                }
                let len = v.parse::<usize>().map_err(|_| "invalid stdin_len")?;
                if len > limits.max_stdin_bytes {
                    return Err(format!(
                        "stdin payload exceeds {} byte IPC limit",
                        limits.max_stdin_bytes
                    ));
                }
                let total_declared = self
                    .header_bytes
                    .checked_add(len)
                    .ok_or_else(|| "IPC request size overflow".to_owned())?;
                if total_declared > limits.max_total_request_bytes {
                    return Err("IPC request exceeds maximum cumulative byte limit".into());
                }
                self.stdin_len = Some(len);
            }
            other => return Err(format!("unknown IPC field: {other}")),
        }
        Ok(false)
    }

    fn consume_header_chunk(
        &mut self,
        chunk: &[u8],
        limits: &IpcLimits,
        now: Instant,
    ) -> Result<(), ()> {
        let mut idx = 0usize;
        while idx < chunk.len() {
            match self.state {
                ConnState::ReadingHeader => {
                    let rem = &chunk[idx..];
                    if let Some(nl_pos) = rem.iter().position(|&b| b == b'\n') {
                        let part = &rem[..nl_pos];
                        let added_with_nl = part.len().checked_add(1);
                        let new_line_len =
                            added_with_nl.and_then(|a| self.header_line_buf.len().checked_add(a));
                        if new_line_len.is_none_or(|n| n > limits.max_line_bytes) {
                            self.queue_error("IPC header line exceeds maximum allowed length", now);
                            return Ok(());
                        }
                        let new_header_bytes =
                            added_with_nl.and_then(|a| self.header_bytes.checked_add(a));
                        if new_header_bytes.is_none_or(|n| n > limits.max_header_bytes) {
                            self.queue_error("IPC header exceeds maximum allowed size", now);
                            return Ok(());
                        }
                        self.header_bytes = new_header_bytes.unwrap();
                        self.header_line_buf.extend_from_slice(part);
                        // Move line buffer out temporarily so `parse_header_line` borrows `self` cleanly.
                        let line = std::mem::take(&mut self.header_line_buf);
                        let res = self.parse_header_line(&line, limits);
                        let mut reused = line;
                        reused.clear();
                        self.header_line_buf = reused;

                        idx += nl_pos + 1;
                        match res {
                            Ok(true) => {
                                self.header_line_buf.clear();
                                self.header_line_buf.shrink_to(0);
                                match self.stdin_len {
                                    Some(0) => {
                                        if idx < chunk.len() {
                                            self.queue_error(
                                                "unexpected trailing bytes after END",
                                                now,
                                            );
                                            return Ok(());
                                        }
                                        self.request.stdin_bytes = Some(Vec::new());
                                        self.state = ConnState::AwaitingDelivery;
                                        return Ok(());
                                    }
                                    Some(len) => {
                                        let reserve = len.min(limits.initial_payload_reserve);
                                        self.state = ConnState::ReadingStdin {
                                            expected: len,
                                            received: 0,
                                            buf: Vec::with_capacity(reserve),
                                        };
                                    }
                                    None => {
                                        if idx < chunk.len() {
                                            self.queue_error(
                                                "unexpected trailing bytes after END",
                                                now,
                                            );
                                            return Ok(());
                                        }
                                        self.state = ConnState::AwaitingDelivery;
                                        return Ok(());
                                    }
                                }
                            }
                            Ok(false) => {}
                            Err(msg) => {
                                self.queue_error(&msg, now);
                                return Ok(());
                            }
                        }
                    } else {
                        let new_line_len = self.header_line_buf.len().checked_add(rem.len());
                        if new_line_len.is_none_or(|n| n > limits.max_line_bytes) {
                            self.queue_error("IPC header line exceeds maximum allowed length", now);
                            return Ok(());
                        }
                        let new_header_bytes = self.header_bytes.checked_add(rem.len());
                        if new_header_bytes.is_none_or(|n| n > limits.max_header_bytes) {
                            self.queue_error("IPC header exceeds maximum allowed size", now);
                            return Ok(());
                        }
                        self.header_bytes = new_header_bytes.unwrap();
                        self.header_line_buf.extend_from_slice(rem);
                        return Ok(());
                    }
                }
                ConnState::ReadingStdin {
                    expected,
                    ref mut received,
                    ref mut buf,
                } => {
                    let rem = &chunk[idx..];
                    let needed = expected.saturating_sub(*received);
                    let take = rem.len().min(needed);
                    if take > 0 {
                        buf.extend_from_slice(&rem[..take]);
                        *received += take;
                        idx += take;
                    }
                    if *received == expected {
                        let payload = match std::mem::replace(&mut self.state, ConnState::Closed) {
                            ConnState::ReadingStdin { buf, .. } => buf,
                            _ => unreachable!(),
                        };
                        if idx < chunk.len() {
                            self.queue_error("unexpected trailing bytes after stdin payload", now);
                            return Ok(());
                        }
                        self.request.stdin_bytes = Some(payload);
                        self.state = ConnState::AwaitingDelivery;
                        return Ok(());
                    }
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }
        Ok(())
    }

    fn advance_io(&mut self, scratch: &mut [u8], limits: &IpcLimits, now: Instant) {
        // Check monotonic deadlines before performing any socket I/O.
        match self.state {
            ConnState::ReadingHeader | ConnState::ReadingStdin { .. } => {
                if now.saturating_duration_since(self.accepted_at) >= limits.max_request_time {
                    self.queue_expired("IPC request deadline exceeded", now);
                } else if now.saturating_duration_since(self.last_progress_at)
                    >= limits.max_idle_time
                {
                    self.queue_expired("IPC request idle timeout", now);
                }
            }
            ConnState::WritingResponse { .. } => {
                if now.saturating_duration_since(self.last_progress_at)
                    >= limits.max_response_write_time
                {
                    self.expired_counted = true;
                    self.state = ConnState::Closed;
                    return;
                }
            }
            ConnState::AwaitingDelivery | ConnState::Closed => return,
        }

        // Bounded per-turn read loop (prevents one fast sender from starving siblings).
        let mut read_budget = limits.max_read_chunk_bytes;
        while read_budget > 0 {
            let want = match self.state {
                ConnState::ReadingHeader => {
                    let rem_total = limits
                        .max_total_request_bytes
                        .saturating_sub(self.total_bytes_read);
                    let rem_header = limits.max_header_bytes.saturating_sub(self.header_bytes);
                    // Read at most 1 byte beyond max_header_bytes so overflow is detected immediately.
                    read_budget
                        .min(scratch.len())
                        .min(rem_total.saturating_add(1))
                        .min(rem_header.saturating_add(1))
                }
                ConnState::ReadingStdin {
                    expected, received, ..
                } => {
                    let rem_needed = expected.saturating_sub(received);
                    read_budget.min(scratch.len()).min(rem_needed)
                }
                _ => break,
            };
            if want == 0 {
                break;
            }
            match self.stream.read(&mut scratch[..want]) {
                Ok(0) => {
                    self.mark_disconnected();
                    return;
                }
                Ok(n) => {
                    self.last_progress_at = now;
                    let Some(new_total) = self.total_bytes_read.checked_add(n) else {
                        self.queue_error("IPC request size overflow", now);
                        break;
                    };
                    if new_total > limits.max_total_request_bytes {
                        self.queue_error("IPC request exceeds maximum cumulative byte limit", now);
                        break;
                    }
                    self.total_bytes_read = new_total;
                    read_budget = read_budget.saturating_sub(n);
                    let _ = self.consume_header_chunk(&scratch[..n], limits, now);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.mark_disconnected();
                    return;
                }
            }
        }

        // Attempt incremental non-blocking write flush if a response is queued.
        self.flush_write(now);
    }

    fn flush_write(&mut self, now: Instant) {
        let ConnState::WritingResponse {
            ref buf,
            ref mut offset,
            ..
        } = self.state
        else {
            return;
        };
        while *offset < buf.len() {
            match self.stream.write(&buf[*offset..]) {
                Ok(0) => {
                    self.mark_disconnected();
                    return;
                }
                Ok(n) => {
                    *offset += n;
                    self.last_progress_at = now;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.mark_disconnected();
                    return;
                }
            }
        }
    }
}

struct WaiterEntry {
    tab_ids: Vec<u64>,
    stream: UnixStream,
    /// When `Some(offset)`, `CLOSED_MSG[offset..]` is being flushed non-blockingly.
    closing_offset: Option<usize>,
    closing_since: Option<Instant>,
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

fn write_request(stream: &mut UnixStream, req: &OpenRequest) -> io::Result<()> {
    let limits = IpcLimits::default();
    if req.files.len() > limits.max_files_per_request {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "too many files in IPC request (max {})",
                limits.max_files_per_request
            ),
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
        if bytes.len() > limits.max_stdin_bytes {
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

/// Returns `true` when the peer side of a `--wait` IPC stream has disconnected.
/// Note: clients must keep their duplex socket open until `CLOSED\n` is read.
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
        // Keep socket duplex open without timeout until editor sends `CLOSED\n`.
        let _ = stream.set_read_timeout(None);
        let mut wait_line = String::new();
        let _ = reader.read_line(&mut wait_line);
    }
    Ok(Some(()))
}

/// Incremental, non-blocking single-instance Unix-domain socket IPC server.
///
/// All accepted client sockets and `--wait` streams are owned here so the
/// editor event loop never performs blocking socket I/O.
pub struct IpcServer {
    socket_path: PathBuf,
    listener: UnixListener,
    owner_uid: u32,
    socket_dev: u64,
    socket_ino: u64,
    limits: IpcLimits,
    next_conn_id: u64,
    pending: Vec<IpcConnection>,
    ready_queue: VecDeque<ConnectionId>,
    rr_cursor: usize,
    waiters: Vec<WaiterEntry>,
    scratch: Vec<u8>,
    stats: IpcStats,
}

impl IpcServer {
    pub fn bind(socket_path: PathBuf) -> Result<Self, IpcBindError> {
        Self::bind_with_limits(socket_path, IpcLimits::default())
    }

    pub fn bind_with_limits(socket_path: PathBuf, limits: IpcLimits) -> Result<Self, IpcBindError> {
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
            limits,
            next_conn_id: 1,
            pending: Vec::new(),
            ready_queue: VecDeque::new(),
            rr_cursor: 0,
            waiters: Vec::new(),
            scratch: vec![0u8; SCRATCH_BYTES],
            stats: IpcStats::default(),
        })
    }

    pub fn limits(&self) -> IpcLimits {
        self.limits
    }

    pub fn stats(&self) -> IpcStats {
        self.stats
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn waiter_count(&self) -> usize {
        self.waiters.len()
    }

    pub fn can_accept_waiter(&self) -> bool {
        self.waiters.len() < self.limits.max_wait_watchers
    }

    /// Runs one bounded, non-blocking accept/read/write/expiration pass and
    /// returns up to `limits.max_requests_per_tick` fully validated requests.
    pub fn poll_tick(&mut self) -> Vec<ReadyRequest> {
        self.poll_tick_at(Instant::now())
    }

    fn poll_tick_at(&mut self, now: Instant) -> Vec<ReadyRequest> {
        let budget_deadline = now + self.limits.max_tick_budget;

        // 1. Accept new connections up to per-tick cap and pending limit.
        for _ in 0..self.limits.max_accepts_per_tick {
            if Instant::now() >= budget_deadline {
                break;
            }
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    if stream.set_nonblocking(true).is_err() {
                        self.stats.rejected += 1;
                        continue;
                    }
                    if self.pending.len() >= self.limits.max_pending_connections {
                        let _ = stream.write(BUSY_MSG);
                        self.stats.dropped_over_limit += 1;
                        continue;
                    }
                    let id = ConnectionId(self.next_conn_id);
                    self.next_conn_id = self.next_conn_id.wrapping_add(1).max(1);
                    let mut conn = IpcConnection::new(id, stream, now);
                    if verify_peer_uid(&conn.stream, self.owner_uid).is_err() {
                        conn.queue_error("peer UID rejected", now);
                        conn.flush_write(now);
                    }
                    self.stats.accepted += 1;
                    self.pending.push(conn);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // 2. Round-robin advance pending connections within the tick work budget.
        let count = self.pending.len();
        if count > 0 {
            let start = self.rr_cursor % count;
            let mut visited = 0usize;
            while visited < count {
                if visited > 0 && Instant::now() >= budget_deadline {
                    break;
                }
                let idx = (start + visited) % count;
                visited += 1;
                let was_ready = matches!(self.pending[idx].state, ConnState::AwaitingDelivery);
                self.pending[idx].advance_io(&mut self.scratch, &self.limits, now);
                if !was_ready && matches!(self.pending[idx].state, ConnState::AwaitingDelivery) {
                    let cid = self.pending[idx].id;
                    self.ready_queue.push_back(cid);
                }
            }
            self.rr_cursor = (start + visited) % count;
        }

        // 3. Reap completed, closed, or transitioned-to-waiter connections.
        self.reap_pending();

        // 4. Advance any queued non-blocking `CLOSED\n` waiter writes and prune dead peers.
        self.flush_waiters(now);

        // 5. Deliver up to `max_requests_per_tick` validated requests.
        let mut out = Vec::new();
        while out.len() < self.limits.max_requests_per_tick {
            let Some(cid) = self.ready_queue.pop_front() else {
                break;
            };
            if let Some(conn) = self.pending.iter_mut().find(|c| c.id == cid) {
                if matches!(conn.state, ConnState::AwaitingDelivery) {
                    let req = std::mem::take(&mut conn.request);
                    out.push(ReadyRequest {
                        id: cid,
                        request: req,
                    });
                }
            }
        }
        out
    }

    /// Queues `OK <tab_ids>\n` and attempts one immediate non-blocking write.
    pub fn respond_ok(&mut self, id: ConnectionId, tab_ids: &[u64], wait: bool) {
        if wait && !tab_ids.is_empty() && !self.can_accept_waiter() {
            self.respond_err(id, MAX_WAITERS_MSG);
            return;
        }
        let now = Instant::now();
        if let Some(conn) = self.pending.iter_mut().find(|c| c.id == id) {
            conn.queue_ok(tab_ids, wait, now);
            conn.flush_write(now);
            self.stats.completed += 1;
        }
        self.reap_pending();
    }

    /// Queues `ERR <reason>\n` and attempts one immediate non-blocking write.
    pub fn respond_err(&mut self, id: ConnectionId, msg: &str) {
        let now = Instant::now();
        if let Some(conn) = self.pending.iter_mut().find(|c| c.id == id) {
            conn.queue_error(msg, now);
            conn.flush_write(now);
        }
        self.reap_pending();
    }

    /// Queues `CLOSED\n` non-blockingly for every `--wait` client whose opened
    /// tabs are all closed, and prunes disconnected waiters.
    pub fn notify_closed_for_tabs(&mut self, open_tab_ids: &[u64]) {
        let now = Instant::now();
        for w in &mut self.waiters {
            if w.closing_offset.is_some() {
                continue;
            }
            if !w.tab_ids.iter().any(|id| open_tab_ids.contains(id)) {
                w.closing_offset = Some(0);
                w.closing_since = Some(now);
            }
        }
        self.flush_waiters(now);
    }

    /// Best-effort non-blocking shutdown: attempts to write `CLOSED\n` to every
    /// waiting client and drops all pending and waiting connections immediately.
    pub fn shutdown_all(&mut self) {
        for mut w in self.waiters.drain(..) {
            if w.closing_offset.is_none() {
                let _ = w.stream.write(CLOSED_MSG);
            } else if let Some(off) = w.closing_offset {
                let _ = w.stream.write(&CLOSED_MSG[off..]);
            }
        }
        self.pending.clear();
        self.ready_queue.clear();
        self.rr_cursor = 0;
    }

    fn reap_pending(&mut self) {
        let mut i = 0;
        while i < self.pending.len() {
            let remove = match self.pending[i].state {
                ConnState::Closed => true,
                ConnState::WritingResponse {
                    ref buf, offset, ..
                } => offset >= buf.len(),
                _ => false,
            };
            if remove {
                let conn = self.pending.swap_remove(i);
                if conn.expired_counted {
                    self.stats.expired += 1;
                } else if conn.rejected_counted {
                    self.stats.rejected += 1;
                } else if conn.disconnected_counted {
                    self.stats.disconnected += 1;
                }
                if let ConnState::WritingResponse {
                    buf,
                    offset,
                    next: AfterWrite::Wait { tab_ids },
                } = conn.state
                {
                    if offset >= buf.len() && self.waiters.len() < self.limits.max_wait_watchers {
                        self.waiters.push(WaiterEntry {
                            tab_ids,
                            stream: conn.stream,
                            closing_offset: None,
                            closing_since: None,
                        });
                    }
                }
                if i < self.rr_cursor && self.rr_cursor > 0 {
                    self.rr_cursor -= 1;
                }
            } else {
                i += 1;
            }
        }
        if self.pending.is_empty() {
            self.rr_cursor = 0;
        } else {
            self.rr_cursor %= self.pending.len();
        }
    }

    fn flush_waiters(&mut self, now: Instant) {
        let max_write = self.limits.max_response_write_time;
        let mut i = 0;
        while i < self.waiters.len() {
            let mut drop_waiter = false;
            if let Some(mut off) = self.waiters[i].closing_offset {
                if self.waiters[i]
                    .closing_since
                    .is_some_and(|t| now.saturating_duration_since(t) >= max_write)
                {
                    self.stats.expired += 1;
                    drop_waiter = true;
                } else {
                    while off < CLOSED_MSG.len() {
                        match self.waiters[i].stream.write(&CLOSED_MSG[off..]) {
                            Ok(0) => {
                                self.stats.disconnected += 1;
                                drop_waiter = true;
                                break;
                            }
                            Ok(n) => off += n,
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(_) => {
                                self.stats.disconnected += 1;
                                drop_waiter = true;
                                break;
                            }
                        }
                    }
                    self.waiters[i].closing_offset = Some(off);
                    if off >= CLOSED_MSG.len() {
                        drop_waiter = true;
                    }
                }
            } else if peer_disconnected(&self.waiters[i].stream) {
                self.stats.disconnected += 1;
                drop_waiter = true;
            }
            if drop_waiter {
                self.waiters.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.shutdown_all();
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

    fn wait_for_reply(stream: &mut UnixStream) -> String {
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    fn connect_raw(sock: &Path) -> UnixStream {
        let s = UnixStream::connect(sock).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
        s
    }

    #[test]
    fn ipc_roundtrips_requests_wait_and_enforces_0600_permissions() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let mut server = IpcServer::bind(sock.clone()).unwrap();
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
        for _ in 0..80 {
            let mut batch = server.poll_tick();
            if let Some(item) = batch.pop() {
                received = Some(item);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let item = received.expect("server received IPC request");
        assert_eq!(item.request, req);
        server.respond_ok(item.id, &[101], true);
        assert_eq!(server.waiter_count(), 1);
        server.notify_closed_for_tabs(&[]);
        assert_eq!(client.join().unwrap().unwrap(), Some(()));
        assert_eq!(server.waiter_count(), 0);
        assert_eq!(server.pending_count(), 0);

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

        let sock = dir.join("stale.sock");
        {
            let _dead = UnixListener::bind(&sock).unwrap();
        }
        assert!(sock.exists());
        let srv = IpcServer::bind(sock.clone()).expect("stale socket recovered");

        assert!(matches!(
            IpcServer::bind(sock.clone()),
            Err(IpcBindError::AlreadyRunning { .. })
        ));

        let reg = dir.join("regular.sock");
        fs::write(&reg, b"not a socket").unwrap();
        assert!(matches!(
            IpcServer::bind(reg.clone()),
            Err(IpcBindError::StaleSocket { .. })
        ));
        assert_eq!(fs::read(&reg).unwrap(), b"not a socket");

        let link = dir.join("link.sock");
        std::os::unix::fs::symlink(&sock, &link).unwrap();
        assert!(matches!(
            IpcServer::bind(link.clone()),
            Err(IpcBindError::PermissionDenied { .. })
        ));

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
    fn ipc_rejects_invalid_oversized_duplicate_and_truncated_messages() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_proto_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let limits = IpcLimits::default();
        let mut srv = IpcServer::bind_with_limits(sock.clone(), limits).unwrap();

        let err_cases: Vec<Vec<u8>> = vec![
            b"BADMAGIC\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nunknown=1\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nencoding=bogus\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nline=0\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nline=1\nline=2\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\ncolumn=1\ncolumn=2\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nreadonly=maybe\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nreadonly=1\nreadonly=0\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nwait=1\nwait=1\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nencoding=utf-8\nencoding=latin-1\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nstdin_len=999999999999999999999999\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nstdin_len=1\nstdin_len=2\nEND\na".to_vec(),
            b"DLEDIT_IPC_V1\nstdin_len=16777217\nEND\n".to_vec(),
            b"DLEDIT_IPC_V1\nEND\nextra".to_vec(),
            {
                let mut big = b"DLEDIT_IPC_V1\nfile=".to_vec();
                big.extend(std::iter::repeat_n(b'a', limits.max_line_bytes + 128));
                big.extend_from_slice(b"\nEND\n");
                big
            },
            {
                let mut hdr = b"DLEDIT_IPC_V1\n".to_vec();
                for i in 0..20 {
                    hdr.extend_from_slice(b"file=/");
                    hdr.extend(std::iter::repeat_n(b'x', 4000));
                    hdr.extend_from_slice(format!("{i}\n").as_bytes());
                }
                hdr.extend_from_slice(b"END\n");
                hdr
            },
            {
                let mut many = b"DLEDIT_IPC_V1\n".to_vec();
                for i in 0..=limits.max_files_per_request {
                    many.extend_from_slice(format!("file=/tmp/f{i}.txt\n").as_bytes());
                }
                many.extend_from_slice(b"END\n");
                many
            },
            {
                let mut lines = b"DLEDIT_IPC_V1\n".to_vec();
                for i in 0..=limits.max_header_lines {
                    lines.extend_from_slice(format!("file=/tmp/a{i}\n").as_bytes());
                }
                lines.extend_from_slice(b"END\n");
                lines
            },
        ];

        for payload in err_cases {
            let mut client = connect_raw(&sock);
            let _ = client.write_all(&payload);
            let _ = client.flush();
            let mut got_err = false;
            for _ in 0..40 {
                assert!(srv.poll_tick().is_empty());
                if srv.pending_count() == 0 {
                    got_err = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(got_err, "expected malformed request to be reaped");
            let reply = wait_for_reply(&mut client);
            assert!(
                reply.starts_with("ERR "),
                "expected ERR reply, got {reply:?}"
            );
        }

        // Truncated header (client EOF before END) cleans up without leaking.
        {
            let mut client = connect_raw(&sock);
            client.write_all(b"DLEDIT_IPC_V1\nfile=/tmp/a\n").unwrap();
            drop(client);
            for _ in 0..20 {
                assert!(srv.poll_tick().is_empty());
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(srv.pending_count(), 0);
        }

        // Cumulative bytes exceeding max_total_request_bytes (with tight limit).
        let tight = IpcLimits {
            max_header_bytes: 128,
            max_stdin_bytes: 64,
            max_total_request_bytes: 100,
            ..IpcLimits::default()
        };
        let sock2 = dir.join("tight.sock");
        let mut srv2 = IpcServer::bind_with_limits(sock2.clone(), tight).unwrap();
        let mut c2 = connect_raw(&sock2);
        let msg = b"DLEDIT_IPC_V1\nfile=/tmp/abcdefghij\nstdin_len=60\nEND\n";
        c2.write_all(msg).unwrap();
        for _ in 0..20 {
            assert!(srv2.poll_tick().is_empty());
            if srv2.pending_count() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(wait_for_reply(&mut c2).starts_with("ERR "));
        assert_eq!(srv2.pending_count(), 0);

        drop(srv2);
        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_handles_byte_by_byte_fragmentation_split_end_and_chunked_stdin() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_frag_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let mut srv = IpcServer::bind(sock.clone()).unwrap();

        let mut client = connect_raw(&sock);
        let payload =
            b"DLEDIT_IPC_V1\nline=3\ncolumn=5\nfile=/tmp/one.rs\nfile=/tmp/two.md\nstdin_len=11\nEND\nhello world";

        // Deliver strictly 1 byte at a time (splits magic, fields, `END`, and stdin!).
        let mut ready = None;
        for (i, b) in payload.iter().enumerate() {
            client.write_all(&[*b]).unwrap();
            client.flush().unwrap();
            let batch = srv.poll_tick();
            if i + 1 < payload.len() {
                assert!(batch.is_empty(), "premature completion at byte {i}");
            } else if let Some(item) = batch.into_iter().next() {
                ready = Some(item);
            }
        }
        if ready.is_none() {
            ready = srv.poll_tick().into_iter().next();
        }
        let item = ready.expect("fragmented request completed after final byte");
        assert_eq!(item.request.line, Some(3));
        assert_eq!(item.request.column, Some(5));
        assert_eq!(
            item.request.files,
            vec![PathBuf::from("/tmp/one.rs"), PathBuf::from("/tmp/two.md")]
        );
        assert_eq!(
            item.request.stdin_bytes.as_deref(),
            Some(b"hello world".as_slice())
        );
        srv.respond_ok(item.id, &[7, 8], false);
        assert!(wait_for_reply(&mut client).starts_with("OK 7,8"));
        assert_eq!(srv.pending_count(), 0);

        // Large stdin payload (> max_read_chunk_bytes = 64 KiB) split across multiple ticks.
        let big_payload: Vec<u8> = (0..160 * 1024).map(|i| (i % 251) as u8).collect();
        let mut big_client = connect_raw(&sock);
        let hdr = format!("DLEDIT_IPC_V1\nstdin_len={}\nEND\n", big_payload.len());
        big_client.write_all(hdr.as_bytes()).unwrap();
        let big_cl = big_payload.clone();
        let writer = std::thread::spawn(move || {
            for chunk in big_cl.chunks(16 * 1024) {
                big_client.write_all(chunk).unwrap();
                std::thread::sleep(Duration::from_millis(2));
            }
            wait_for_reply(&mut big_client)
        });
        let mut big_ready = None;
        let mut ticks = 0usize;
        for _ in 0..200 {
            ticks += 1;
            if let Some(item) = srv.poll_tick().into_iter().next() {
                big_ready = Some(item);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            ticks >= 3,
            "160 KiB payload should span multiple ticks (got {ticks})"
        );
        let big_item = big_ready.expect("160 KiB fragmented payload received");
        assert_eq!(
            big_item.request.stdin_bytes.as_deref(),
            Some(big_payload.as_slice())
        );
        srv.respond_ok(big_item.id, &[9], false);
        assert!(writer.join().unwrap().starts_with("OK 9"));
        assert_eq!(srv.pending_count(), 0);

        // Client disconnects halfway through stdin payload -> cleaned up cleanly.
        {
            let mut drop_c = connect_raw(&sock);
            drop_c
                .write_all(b"DLEDIT_IPC_V1\nstdin_len=100\nEND\npartial")
                .unwrap();
            assert!(srv.poll_tick().is_empty());
            assert_eq!(srv.pending_count(), 1);
            drop(drop_c);
            for _ in 0..20 {
                assert!(srv.poll_tick().is_empty());
                if srv.pending_count() == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(srv.pending_count(), 0);
            assert!(srv.stats().disconnected >= 1);
        }

        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_enforces_idle_and_total_deadlines_and_anti_prealloc_and_connection_cap() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_slow_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let limits = IpcLimits {
            max_pending_connections: 3,
            max_idle_time: Duration::from_millis(80),
            max_request_time: Duration::from_millis(180),
            initial_payload_reserve: 4096,
            ..IpcLimits::default()
        };
        let mut srv = IpcServer::bind_with_limits(sock.clone(), limits).unwrap();

        // 1. One byte then pause triggers idle expiration cleanly.
        let mut idle_c = connect_raw(&sock);
        idle_c.write_all(b"D").unwrap();
        assert!(srv.poll_tick().is_empty());
        assert_eq!(srv.pending_count(), 1);
        std::thread::sleep(Duration::from_millis(100));
        assert!(srv.poll_tick().is_empty());
        assert_eq!(srv.pending_count(), 0);
        assert!(wait_for_reply(&mut idle_c).contains("idle timeout"));
        assert!(srv.stats().expired >= 1);

        // 2. Periodic bytes never completing header still hit total request deadline.
        let mut drip_c = connect_raw(&sock);
        let start = Instant::now();
        let mut expired = false;
        for ch in b"DLEDIT_IPC_V1\nfile=/tmp/slow_drip" {
            let _ = drip_c.write_all(&[*ch]);
            let _ = srv.poll_tick();
            if srv.pending_count() == 0 && start.elapsed() >= limits.max_request_time {
                expired = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(expired, "drip client must expire on max_request_time");
        assert!(wait_for_reply(&mut drip_c).contains("deadline exceeded"));

        // 3. Declares large payload without sending it — does NOT preallocate 16 MiB and expires cleanly.
        let mut liar = connect_raw(&sock);
        liar.write_all(b"DLEDIT_IPC_V1\nstdin_len=16777216\nEND\n")
            .unwrap();
        assert!(srv.poll_tick().is_empty());
        assert_eq!(srv.pending_count(), 1);
        if let ConnState::ReadingStdin { ref buf, .. } = srv.pending[0].state {
            assert!(
                buf.capacity() <= limits.initial_payload_reserve,
                "must not preallocate declared 16 MiB upfront; got {}",
                buf.capacity()
            );
        } else {
            panic!("expected ReadingStdin state");
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(srv.poll_tick().is_empty());
        assert_eq!(srv.pending_count(), 0);
        assert!(wait_for_reply(&mut liar).starts_with("ERR "));

        // 4. Connection cap drops excess connections immediately with BUSY error.
        let mut held = Vec::new();
        for _ in 0..3 {
            let mut c = connect_raw(&sock);
            c.write_all(b"D").unwrap();
            held.push(c);
        }
        let mut overflow = connect_raw(&sock);
        overflow.write_all(b"D").unwrap();
        assert!(srv.poll_tick().is_empty());
        assert_eq!(srv.pending_count(), 3);
        assert_eq!(srv.stats().dropped_over_limit, 1);
        assert!(wait_for_reply(&mut overflow).contains("server busy"));
        drop(held);

        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_fairness_slow_clients_never_starve_valid_client_and_tick_is_fast() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_fair_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let limits = IpcLimits {
            max_pending_connections: 16,
            max_requests_per_tick: 2,
            max_tick_budget: Duration::from_millis(8),
            max_idle_time: Duration::from_secs(2),
            max_request_time: Duration::from_secs(5),
            ..IpcLimits::default()
        };
        let mut srv = IpcServer::bind_with_limits(sock.clone(), limits).unwrap();

        // Park 8 slow clients that send partial headers and stall.
        let mut slow = Vec::new();
        for _ in 0..8 {
            let mut s = connect_raw(&sock);
            s.write_all(b"DLEDIT_IPC_V1\nfile=/tmp/slow").unwrap();
            slow.push(s);
        }
        let t0 = Instant::now();
        assert!(srv.poll_tick().is_empty());
        let elapsed_slow = t0.elapsed();
        assert!(
            elapsed_slow < Duration::from_millis(50),
            "polling 8 stalled clients must never block; took {elapsed_slow:?}"
        );
        assert_eq!(srv.pending_count(), 8);

        // Now submit 4 valid requests alongside the 8 slow clients; bounded at 2 per tick.
        let mut valid_clients = Vec::new();
        for i in 0..4 {
            let mut v = connect_raw(&sock);
            v.write_all(format!("DLEDIT_IPC_V1\nfile=/tmp/ok_{i}.rs\nEND\n").as_bytes())
                .unwrap();
            valid_clients.push(v);
        }

        let t1 = Instant::now();
        let batch1 = srv.poll_tick();
        let tick1_dt = t1.elapsed();
        assert!(
            tick1_dt < Duration::from_millis(50),
            "tick took {tick1_dt:?}"
        );
        assert_eq!(batch1.len(), 2, "must honor max_requests_per_tick=2");
        for item in batch1 {
            srv.respond_ok(item.id, &[1], false);
        }

        let batch2 = srv.poll_tick();
        assert_eq!(batch2.len(), 2);
        for item in batch2 {
            srv.respond_ok(item.id, &[2], false);
        }

        for mut v in valid_clients {
            assert!(wait_for_reply(&mut v).starts_with("OK "));
        }
        // Slow clients still remain safely tracked without crashing or starving.
        assert_eq!(srv.pending_count(), 8);
        srv.shutdown_all();
        assert_eq!(srv.pending_count(), 0);
        drop(slow);

        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_waiter_disconnect_cleanup_and_replaced_socket_drop_safety() {
        let dir = env::temp_dir().join(format!("dl_edit_ipc_wait_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sock = dir.join("dl-edit.sock");
        let mut srv = IpcServer::bind(sock.clone()).unwrap();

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
        let mut got = None;
        for _ in 0..60 {
            if let Some(item) = srv.poll_tick().into_iter().next() {
                got = Some(item);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        disc_client.join().unwrap();
        let item = got.expect("received wait request");
        srv.respond_ok(item.id, &[42], true);

        for _ in 0..40 {
            let _ = srv.poll_tick();
            if srv.waiter_count() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(srv.waiter_count(), 0, "disconnected waiter must be pruned");

        // Drop does not unlink a socket file replaced by another inode.
        drop(srv);
        let replacement = UnixListener::bind(&sock).unwrap();
        drop(replacement);
        let _ = fs::remove_dir_all(&dir);
    }
}
