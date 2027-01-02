// SPDX-License-Identifier: MIT OR Apache-2.0
//! Linux-native authentication adapters (`greetd` Unix-socket JSON IPC client,
//! PAM service configuration & retry tracker, `/etc/passwd` account enumeration,
//! and `wayland-sessions` discovery).
//!
//! Security rules:
//! - Never invents a custom password database or reads `/etc/shadow`.
//! - Never leaks account existence in authentication errors.
//! - Zeroizes credential buffers immediately after sending over IPC.
//! - Returns `AuthError::BackendUnavailable` honestly when `greetd` / `libpam`
//!   are absent on the host (never simulates authentication success).

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::security::{
    is_valid_username, AccountSummary, AccountsBackend, AuthBackend, AuthError, AuthOutcome,
    BackendAvailability, SecretBytes, WaylandSessionEntry,
};

const MAX_GREETD_FRAME_BYTES: usize = 64 * 1024;

/// Validated PAM service configuration (zero password storage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PamServiceConfig {
    pub service_name: String,
    pub max_retries: u32,
    pub lockout_cooldown_secs: u64,
}

impl Default for PamServiceConfig {
    fn default() -> Self {
        Self {
            service_name: String::from("dl-desktop"),
            max_retries: 3,
            lockout_cooldown_secs: 30,
        }
    }
}

impl PamServiceConfig {
    pub fn validate(&self) -> Result<(), AuthError> {
        let ok = !self.service_name.is_empty()
            && self.service_name.len() <= 32
            && self
                .service_name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !ok {
            return Err(AuthError::MissingPamService(self.service_name.clone()));
        }
        Ok(())
    }

    pub fn pam_config_exists(&self) -> bool {
        Path::new("/etc/pam.d").join(&self.service_name).is_file()
    }
}

/// Probes whether `libpam.so.0` and a PAM service file exist on this Linux host.
pub fn probe_pam_availability(cfg: &PamServiceConfig) -> BackendAvailability {
    let libpam_paths = [
        "/lib/aarch64-linux-gnu/libpam.so.0",
        "/lib/x86_64-linux-gnu/libpam.so.0",
        "/usr/lib/libpam.so.0",
        "/usr/lib64/libpam.so.0",
    ];
    let has_libpam = libpam_paths.iter().any(|p| Path::new(p).exists());
    let has_service = cfg.pam_config_exists();
    if has_libpam && has_service {
        BackendAvailability::Available(format!("PAM service '{}' configured", cfg.service_name))
    } else if !has_libpam {
        BackendAvailability::Unavailable("libpam.so.0 not installed on host".into())
    } else {
        BackendAvailability::Unavailable(format!(
            "/etc/pam.d/{} not installed; configure PAM service",
            cfg.service_name
        ))
    }
}

/// Tracks retry count and temporary lockout backoff aligned with PAM failures.
#[derive(Clone, Debug)]
pub struct AuthAttemptTracker {
    max_retries: u32,
    cooldown: Duration,
    failed_attempts: u32,
    locked_until: Option<Instant>,
}

impl AuthAttemptTracker {
    pub fn new(max_retries: u32, cooldown: Duration) -> Self {
        Self {
            max_retries: max_retries.max(1),
            cooldown,
            failed_attempts: 0,
            locked_until: None,
        }
    }

    pub fn can_attempt(&mut self, now: Instant) -> Result<(), AuthError> {
        if let Some(until) = self.locked_until {
            if now < until {
                return Err(AuthError::TooManyAttempts);
            }
            self.locked_until = None;
            self.failed_attempts = 0;
        }
        Ok(())
    }

    pub fn record_failure(&mut self, now: Instant) -> AuthError {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= self.max_retries {
            self.locked_until = Some(now + self.cooldown);
            AuthError::TooManyAttempts
        } else {
            AuthError::AuthenticationFailed
        }
    }

    pub fn record_success(&mut self) {
        self.failed_attempts = 0;
        self.locked_until = None;
    }

    pub fn failed_attempts(&self) -> u32 {
        self.failed_attempts
    }
}

/// `greetd` Unix-domain socket IPC client speaking the official length-prefixed
/// JSON protocol (`4`-byte LE length + bounded UTF-8 JSON object).
pub struct GreetdClient {
    socket_path: PathBuf,
    stream: Option<UnixStream>,
}

impl GreetdClient {
    pub fn new(socket_path: PathBuf) -> Self {
        Self {
            socket_path,
            stream: None,
        }
    }

    /// Reads `$GREETD_SOCK` when running inside a `greetd`-managed greeter session.
    pub fn from_env() -> Option<Self> {
        let p = env::var_os("GREETD_SOCK").filter(|v| !v.is_empty())?;
        Some(Self::new(PathBuf::from(p)))
    }

    fn connect(&mut self) -> Result<&mut UnixStream, AuthError> {
        if self.stream.is_none() {
            let s = UnixStream::connect(&self.socket_path)
                .map_err(|e| AuthError::BackendUnavailable(format!("greetd socket: {e}")))?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
            self.stream = Some(s);
        }
        Ok(self.stream.as_mut().expect("stream initialized"))
    }

    fn round_trip(&mut self, payload: &[u8]) -> Result<String, AuthError> {
        let stream = self.connect()?;
        write_greetd_frame(stream, payload)?;
        read_greetd_frame(stream)
    }
}

impl AuthBackend for GreetdClient {
    fn availability(&self) -> BackendAvailability {
        if self.socket_path.exists() {
            BackendAvailability::Available("greetd IPC socket ready".into())
        } else {
            BackendAvailability::Unavailable("GREETD_SOCK not present".into())
        }
    }

    fn start_session_auth(&mut self, username: &str) -> Result<AuthOutcome, AuthError> {
        if !is_valid_username(username) {
            return Err(AuthError::InvalidInput("invalid username".into()));
        }
        let msg = format!(
            "{{\"type\":\"create_session\",\"username\":\"{}\"}}",
            json_escape(username)
        );
        let resp = self.round_trip(msg.as_bytes())?;
        parse_greetd_response(&resp)
    }

    fn submit_secret(&mut self, mut secret: SecretBytes) -> Result<AuthOutcome, AuthError> {
        let Some(text) = secret.expose_str() else {
            secret.zeroize();
            return Err(AuthError::InvalidInput("non-utf8 secret".into()));
        };
        const PREFIX: &str = "{\"type\":\"post_auth_message_response\",\"response\":\"";
        const SUFFIX: &str = "\"}";
        // Pre-size exactly so no intermediate password String or realloc copy is left on the heap.
        let mut msg = String::with_capacity(PREFIX.len() + json_escaped_len(text) + SUFFIX.len());
        msg.push_str(PREFIX);
        json_escape_into(text, &mut msg);
        msg.push_str(SUFFIX);
        let mut frame = SecretBytes::from_string(msg);
        secret.zeroize();
        let res = self.round_trip(frame.expose_secret());
        // Volatile-zeroize the serialized credential frame immediately after IPC write (and on Drop).
        frame.zeroize();
        parse_greetd_response(&res?)
    }

    fn launch_session(&mut self, cmd: &[String], env: &[String]) -> Result<(), AuthError> {
        if cmd.is_empty() || cmd.iter().any(|s| s.is_empty() || s.contains('\0')) {
            return Err(AuthError::InvalidInput("invalid session command".into()));
        }
        let cmd_json = json_string_array(cmd);
        let env_json = json_string_array(env);
        let msg = format!("{{\"type\":\"start_session\",\"cmd\":{cmd_json},\"env\":{env_json}}}");
        let resp = self.round_trip(msg.as_bytes())?;
        match parse_greetd_response(&resp)? {
            AuthOutcome::Authenticated { .. } => Ok(()),
            _ => Err(AuthError::ProtocolError(
                "unexpected start_session reply".into(),
            )),
        }
    }

    fn cancel(&mut self) -> Result<(), AuthError> {
        let resp = self.round_trip(b"{\"type\":\"cancel_session\"}")?;
        let _ = parse_greetd_response(&resp)?;
        self.stream = None;
        Ok(())
    }
}

pub(crate) fn write_greetd_frame<W: Write>(w: &mut W, payload: &[u8]) -> Result<(), AuthError> {
    if payload.len() > MAX_GREETD_FRAME_BYTES {
        return Err(AuthError::ProtocolError("frame too large".into()));
    }
    let len = (payload.len() as u32).to_le_bytes();
    w.write_all(&len)
        .and_then(|_| w.write_all(payload))
        .map_err(|e| AuthError::ProtocolError(format!("greetd write: {e}")))
}

pub(crate) fn read_greetd_frame<R: Read>(r: &mut R) -> Result<String, AuthError> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf)
        .map_err(|e| AuthError::ProtocolError(format!("greetd header read: {e}")))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_GREETD_FRAME_BYTES {
        return Err(AuthError::ProtocolError("invalid greetd frame size".into()));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)
        .map_err(|e| AuthError::ProtocolError(format!("greetd body read: {e}")))?;
    String::from_utf8(buf).map_err(|_| AuthError::ProtocolError("invalid utf8 reply".into()))
}

fn json_escaped_len(s: &str) -> usize {
    let mut len = 0usize;
    for ch in s.chars() {
        len += match ch {
            '"' | '\\' | '\n' | '\r' | '\t' => 2,
            c if c.is_control() => 0,
            c => c.len_utf8(),
        };
    }
    len
}

fn json_escape_into(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(json_escaped_len(s));
    json_escape_into(s, &mut out);
    out
}

fn json_string_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(&json_escape(item));
        out.push('"');
    }
    out.push(']');
    out
}

fn json_get_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut offset = 0usize;
    while let Some(rel) = json[offset..].find(&needle) {
        let start = offset + rel;
        let after_key = &json[start + needle.len()..];
        let trimmed = after_key.trim_start();
        if let Some(rest) = trimmed.strip_prefix(':') {
            let after = rest.trim_start().strip_prefix('"')?;
            let mut out = String::new();
            let mut chars = after.chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => return Some(out),
                    '\\' => match chars.next()? {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        other => out.push(other),
                    },
                    other => out.push(other),
                }
            }
            return None;
        }
        offset = start + needle.len();
    }
    None
}

/// Parses a `greetd` JSON response while mapping auth failures generically so
/// account existence is never leaked.
pub fn parse_greetd_response(json: &str) -> Result<AuthOutcome, AuthError> {
    let kind = json_get_string(json, "type")
        .ok_or_else(|| AuthError::ProtocolError("missing type field".into()))?;
    match kind.as_str() {
        "success" => Ok(AuthOutcome::Authenticated {
            username: String::new(),
        }),
        "auth_message" => {
            let msg_type = json_get_string(json, "auth_message_type").unwrap_or_default();
            let prompt = json_get_string(json, "auth_message").unwrap_or_default();
            match msg_type.as_str() {
                "secret" => Ok(AuthOutcome::Challenge {
                    prompt,
                    secret: true,
                }),
                "visible" => Ok(AuthOutcome::Challenge {
                    prompt,
                    secret: false,
                }),
                "info" => Ok(AuthOutcome::Info { message: prompt }),
                "error" => Err(AuthError::AuthenticationFailed),
                _ => Err(AuthError::ProtocolError("unknown auth_message_type".into())),
            }
        }
        "error" => {
            let err_type = json_get_string(json, "error_type").unwrap_or_default();
            match err_type.as_str() {
                // Always map auth_error generically to prevent account enumeration.
                "auth_error" => Err(AuthError::AuthenticationFailed),
                _ => Err(AuthError::ProtocolError("greetd returned error".into())),
            }
        }
        _ => Err(AuthError::ProtocolError("unknown response type".into())),
    }
}

/// Non-privileged Linux accounts enumerator reading standard `/etc/passwd` metadata.
pub struct LinuxAccountsBackend {
    passwd_path: PathBuf,
}

impl Default for LinuxAccountsBackend {
    fn default() -> Self {
        Self {
            passwd_path: PathBuf::from("/etc/passwd"),
        }
    }
}

impl LinuxAccountsBackend {
    pub fn with_path(passwd_path: PathBuf) -> Self {
        Self { passwd_path }
    }
}

impl AccountsBackend for LinuxAccountsBackend {
    fn list_interactive_accounts(&self) -> Result<Vec<AccountSummary>, String> {
        let content = fs::read_to_string(&self.passwd_path)
            .map_err(|e| format!("read {}: {e}", self.passwd_path.display()))?;
        Ok(parse_passwd_interactive_accounts(&content))
    }
}

/// Parses `/etc/passwd` lines keeping only interactive human accounts (`1000..65534`
/// with valid login shells). Never touches `/etc/shadow`.
pub fn parse_passwd_interactive_accounts(content: &str) -> Vec<AccountSummary> {
    let mut out = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() < 7 {
            continue;
        }
        let username = cols[0];
        if !is_valid_username(username) {
            continue;
        }
        let Ok(uid) = cols[2].parse::<u32>() else {
            continue;
        };
        let Ok(gid) = cols[3].parse::<u32>() else {
            continue;
        };
        if !(1000..65534).contains(&uid) {
            continue;
        }
        let shell = cols[6];
        if shell.is_empty()
            || shell.ends_with("/nologin")
            || shell.ends_with("/false")
            || shell == "/bin/sync"
        {
            continue;
        }
        let gecos = cols[4].split(',').next().unwrap_or("").trim();
        let display_name = if gecos.is_empty() { username } else { gecos };
        out.push(AccountSummary {
            username: username.to_owned(),
            uid,
            gid,
            display_name: display_name.to_owned(),
            home_dir: cols[5].to_owned(),
            shell: shell.to_owned(),
        });
    }
    out.sort_by(|a, b| a.username.cmp(&b.username));
    out
}

/// Discovers installed Wayland sessions from standard XDG session directories.
pub fn discover_wayland_sessions() -> Vec<WaylandSessionEntry> {
    let dirs = [
        Path::new("/usr/share/wayland-sessions"),
        Path::new("/usr/local/share/wayland-sessions"),
    ];
    discover_wayland_sessions_in(&dirs)
}

pub fn discover_wayland_sessions_in(dirs: &[&Path]) -> Vec<WaylandSessionEntry> {
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some(s) = parse_wayland_session_desktop(&path, &text) {
                if !out
                    .iter()
                    .any(|existing: &WaylandSessionEntry| existing.id == s.id)
                {
                    out.push(s);
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn parse_wayland_session_desktop(path: &Path, text: &str) -> Option<WaylandSessionEntry> {
    let mut in_entry = false;
    let mut name = None;
    let mut exec = None;
    let mut hidden = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Name" => name = Some(v.trim().to_owned()),
                "Exec" => exec = Some(v.trim().to_owned()),
                "Hidden" | "NoDisplay" if v.trim().eq_ignore_ascii_case("true") => {
                    hidden = true;
                }
                _ => {}
            }
        }
    }
    if hidden {
        return None;
    }
    let id = path.file_stem()?.to_str()?.to_owned();
    Some(WaylandSessionEntry {
        id,
        name: name?,
        exec: exec.filter(|s| !s.is_empty() && !s.contains('\0'))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_passwd_and_filters_system_and_nologin_accounts() {
        let sample = "\
root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin
alice:x:1000:1000:Alice Smith,,,:/home/alice:/bin/zsh
svc:x:1001:1001:Service:/var/lib/svc:/usr/sbin/nologin
bob:x:1002:1002::/home/bob:/bin/bash
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin
";
        let accts = parse_passwd_interactive_accounts(sample);
        assert_eq!(accts.len(), 2);
        assert_eq!(accts[0].username, "alice");
        assert_eq!(accts[0].display_name, "Alice Smith");
        assert_eq!(accts[1].username, "bob");
        assert_eq!(accts[1].display_name, "bob");
    }

    #[test]
    fn greetd_protocol_round_trip_and_generic_error_mapping() {
        let mut buf = Vec::new();
        let raw =
            br#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#;
        write_greetd_frame(&mut buf, raw).unwrap();
        let decoded = read_greetd_frame(&mut Cursor::new(buf)).unwrap();
        assert_eq!(
            parse_greetd_response(&decoded).unwrap(),
            AuthOutcome::Challenge {
                prompt: "Password: ".into(),
                secret: true
            }
        );
        assert_eq!(
            parse_greetd_response(r#"{"type":"success"}"#).unwrap(),
            AuthOutcome::Authenticated {
                username: String::new()
            }
        );
        // Unknown user and bad password both return generic AuthenticationFailed.
        assert_eq!(
            parse_greetd_response(
                r#"{"type":"error","error_type":"auth_error","description":"no such user"}"#
            )
            .unwrap_err(),
            AuthError::AuthenticationFailed
        );
        assert_eq!(
            parse_greetd_response(
                r#"{"type":"auth_message","auth_message_type":"error","auth_message":"bad pw"}"#
            )
            .unwrap_err(),
            AuthError::AuthenticationFailed
        );
    }

    #[test]
    fn pam_config_validation_and_retry_lockout_backoff() {
        assert!(PamServiceConfig::default().validate().is_ok());
        assert!(PamServiceConfig {
            service_name: "../evil".into(),
            ..Default::default()
        }
        .validate()
        .is_err());

        let t0 = Instant::now();
        let mut tr = AuthAttemptTracker::new(3, Duration::from_secs(30));
        assert!(tr.can_attempt(t0).is_ok());
        assert_eq!(tr.record_failure(t0), AuthError::AuthenticationFailed);
        assert_eq!(tr.record_failure(t0), AuthError::AuthenticationFailed);
        assert_eq!(tr.record_failure(t0), AuthError::TooManyAttempts);
        assert_eq!(
            tr.can_attempt(t0 + Duration::from_secs(5)),
            Err(AuthError::TooManyAttempts)
        );
        assert!(tr.can_attempt(t0 + Duration::from_secs(31)).is_ok());
        assert_eq!(tr.failed_attempts(), 0);
    }

    #[test]
    fn json_escaped_len_matches_exact_output_length() {
        let sample = "p@ss\"\\w\n\r\t\x07é🦀";
        let escaped = json_escape(sample);
        assert_eq!(json_escaped_len(sample), escaped.len());
        assert_eq!(escaped, "p@ss\\\"\\\\w\\n\\r\\té🦀");
        assert_eq!(escaped.capacity(), escaped.len());
    }

    #[test]
    fn discovers_wayland_sessions_and_skips_hidden() {
        let dir = env::temp_dir().join(format!("dl_wsess_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("dl.desktop"),
            "[Desktop Entry]\nName=DLDesktop\nExec=dl-tty-session\nType=Application\n",
        )
        .unwrap();
        fs::write(
            dir.join("hidden.desktop"),
            "[Desktop Entry]\nName=Hidden\nExec=/bin/true\nHidden=true\n",
        )
        .unwrap();
        let sessions = discover_wayland_sessions_in(&[&dir]);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "dl");
        assert_eq!(sessions[0].name, "DLDesktop");
        let _ = fs::remove_dir_all(&dir);
    }
}
