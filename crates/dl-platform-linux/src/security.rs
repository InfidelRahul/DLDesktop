// SPDX-License-Identifier: MIT OR Apache-2.0
//! Core Linux security primitives, credential-zeroizing buffers, credential-free
//! audit logging, and platform-adapter traits for authentication, accounts,
//! sessions, authorization, and power management.
//!
//! Strict ownership rule: DLDesktop is Linux-owned. Zero Android dependencies.

use std::fmt;
use std::sync::atomic::{compiler_fence, Ordering};

/// Fixed-purpose credential buffer that wipes memory via volatile writes on drop,
/// redacts `Debug`, and never derives `Clone` accidentally to minimize secret copies.
pub struct SecretBytes {
    buf: Vec<u8>,
}

impl SecretBytes {
    /// Creates a new secret buffer owning `bytes`.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { buf: bytes }
    }

    /// Creates a new secret buffer from UTF-8 text, consuming the owned `String`
    /// so the caller retains no unzeroed copy.
    pub fn from_string(s: String) -> Self {
        Self {
            buf: s.into_bytes(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Borrows raw bytes strictly for immediate handoff to PAM or `greetd` IPC.
    /// Callers must never log, persist, or format the returned slice.
    #[inline]
    pub fn expose_secret(&self) -> &[u8] {
        &self.buf
    }

    /// Borrows UTF-8 text if valid, strictly for immediate auth handoff.
    #[inline]
    pub fn expose_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.buf).ok()
    }

    /// Constant-time comparison reducing timing side channels.
    pub fn ct_eq(&self, other: &[u8]) -> bool {
        if self.buf.len() != other.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&a, &b) in self.buf.iter().zip(other.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }

    /// Explicitly overwrites buffer contents with zeroes using volatile writes.
    pub fn zeroize(&mut self) {
        let len = self.buf.len();
        let ptr = self.buf.as_mut_ptr();
        for i in 0..len {
            // SAFETY: `i < self.buf.len()`, so `ptr.add(i)` is valid, aligned, and uniquely owned.
            unsafe {
                core::ptr::write_volatile(ptr.add(i), 0u8);
            }
        }
        compiler_fence(Ordering::SeqCst);
        self.buf.clear();
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBytes(<redacted>)")
    }
}

/// Honest runtime availability status reported to Settings and shell UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendAvailability {
    Available(String),
    Unavailable(String),
    Unsupported(String),
    Failed(String),
}

impl BackendAvailability {
    #[inline]
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available(_))
    }

    pub fn summary(&self) -> &str {
        match self {
            Self::Available(s) | Self::Unavailable(s) | Self::Unsupported(s) | Self::Failed(s) => s,
        }
    }
}

/// Structured security audit event category. Never carries passwords or tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecurityAuditKind {
    AuthAttempt,
    AuthSucceeded,
    AuthFailed,
    AuthLockedOut,
    AuthCancelled,
    SessionStateChanged,
    SessionLockRequested,
    SessionUnlocked,
    SessionSwitchRequested,
    AutoLoginConfigured,
    AutoLoginDenied,
    PowerActionRequested,
    PowerActionDenied,
    PowerActionCompleted,
    AuthorizationDenied,
    DuplicateOperationRejected,
}

/// Structured credential-free security audit entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityAuditEvent {
    pub timestamp_ms: u64,
    pub kind: SecurityAuditKind,
    /// Optional UID of the requesting user.
    pub uid: Option<u32>,
    /// Optional session identifier.
    pub session_id: Option<String>,
    /// Short non-secret machine-readable outcome or reason code.
    pub reason: String,
}

impl SecurityAuditEvent {
    pub fn new(
        timestamp_ms: u64,
        kind: SecurityAuditKind,
        uid: Option<u32>,
        session_id: Option<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            timestamp_ms,
            kind,
            uid,
            session_id,
            reason: sanitize_audit_reason(reason.into()),
        }
    }
}

/// Strips control characters and caps length so untrusted strings cannot forge audit lines.
fn sanitize_audit_reason(raw: String) -> String {
    raw.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// Bounded in-memory ring buffer for structured security audit events.
#[derive(Clone, Debug)]
pub struct SecurityAuditLog {
    events: Vec<SecurityAuditEvent>,
    max_entries: usize,
}

impl Default for SecurityAuditLog {
    fn default() -> Self {
        Self::new(256)
    }
}

impl SecurityAuditLog {
    pub fn new(max_entries: usize) -> Self {
        Self {
            events: Vec::new(),
            max_entries: max_entries.max(16),
        }
    }

    pub fn record(&mut self, event: SecurityAuditEvent) {
        if self.events.len() >= self.max_entries {
            self.events.remove(0);
        }
        self.events.push(event);
    }

    pub fn events(&self) -> &[SecurityAuditEvent] {
        &self.events
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// Minimal public account descriptor (never contains password hashes or shadow fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSummary {
    pub username: String,
    pub uid: u32,
    pub gid: u32,
    pub display_name: String,
    pub home_dir: String,
    pub shell: String,
}

/// Installed Wayland desktop session descriptor from `wayland-sessions/*.desktop`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaylandSessionEntry {
    pub id: String,
    pub name: String,
    pub exec: String,
}

/// Generic non-leaking authentication failure codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// Deliberately indistinguishable for unknown users vs wrong credentials.
    AuthenticationFailed,
    AccountLocked,
    TooManyAttempts,
    Cancelled,
    MissingPamService(String),
    BackendUnavailable(String),
    ProtocolError(String),
    InvalidInput(String),
}

impl AuthError {
    /// Safe message suitable for display on the login or lock screen without
    /// disclosing whether an account exists.
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::AuthenticationFailed => "Sign-in failed. Check your credentials and try again.",
            Self::AccountLocked => "This account is temporarily locked.",
            Self::TooManyAttempts => "Too many failed attempts. Please wait before trying again.",
            Self::Cancelled => "Authentication was cancelled.",
            Self::MissingPamService(_) => "System authentication service is not configured.",
            Self::BackendUnavailable(_) => "Linux authentication backend is unavailable.",
            Self::ProtocolError(_) => "Authentication service communication error.",
            Self::InvalidInput(_) => "Enter a valid username and password.",
        }
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.user_message())
    }
}

/// Result of an authentication step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthOutcome {
    Authenticated { username: String },
    Challenge { prompt: String, secret: bool },
    Info { message: String },
}

/// Platform-neutral authentication backend contract (PAM, `greetd`, or test double).
pub trait AuthBackend {
    fn availability(&self) -> BackendAvailability;
    fn start_session_auth(&mut self, username: &str) -> Result<AuthOutcome, AuthError>;
    fn submit_secret(&mut self, secret: SecretBytes) -> Result<AuthOutcome, AuthError>;
    fn launch_session(&mut self, cmd: &[String], env: &[String]) -> Result<(), AuthError>;
    fn cancel(&mut self) -> Result<(), AuthError>;
}

/// Platform-neutral Linux account enumeration backend (NSS / `/etc/passwd`).
pub trait AccountsBackend {
    fn list_interactive_accounts(&self) -> Result<Vec<AccountSummary>, String>;
    fn lookup_account(&self, username: &str) -> Option<AccountSummary> {
        self.list_interactive_accounts()
            .ok()?
            .into_iter()
            .find(|a| a.username == username)
    }
}

/// Platform-neutral authorization backend contract (`PolicyKit1` or test double).
pub trait AuthorizationBackend {
    fn availability(&self) -> BackendAvailability;
    fn check_action(&self, action_id: &str, interactive: bool) -> Result<bool, String>;
}

/// Validates a POSIX login username (`[a-z_][a-z0-9_-]{0,31}`).
pub fn is_valid_username(username: &str) -> bool {
    let bytes = username.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_bytes_redacts_debug_compares_ct_and_zeroizes() {
        let mut s = SecretBytes::from_string("s3cr3t-pass!".into());
        assert_eq!(format!("{s:?}"), "SecretBytes(<redacted>)");
        assert!(s.ct_eq(b"s3cr3t-pass!"));
        assert!(!s.ct_eq(b"s3cr3t-pass?"));
        assert!(!s.ct_eq(b"short"));
        s.zeroize();
        assert!(s.is_empty());
    }

    #[test]
    fn username_validation_and_audit_sanitization() {
        assert!(is_valid_username("alice"));
        assert!(is_valid_username("dl_user-1"));
        assert!(!is_valid_username(""));
        assert!(!is_valid_username("Root"));
        assert!(!is_valid_username("alice;rm"));
        assert!(!is_valid_username("../root"));
        assert!(!is_valid_username(&"a".repeat(33)));

        let mut log = SecurityAuditLog::new(16);
        log.record(SecurityAuditEvent::new(
            100,
            SecurityAuditKind::AuthFailed,
            None,
            None,
            "bad\nforged=line\r",
        ));
        assert_eq!(log.len(), 1);
        assert_eq!(log.events()[0].reason, "badforged=line");
        assert!(!AuthError::AuthenticationFailed
            .user_message()
            .contains("unknown"));
    }
}
