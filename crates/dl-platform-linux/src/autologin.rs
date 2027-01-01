// SPDX-License-Identifier: MIT OR Apache-2.0
//! Secure automatic login configuration backed by `greetd`'s `[initial_session]`.
//!
//! Security rules enforced:
//! - Never stores a user password or bypasses PAM with invented tokens.
//! - `[default_session]` ALWAYS points to the normal DLDesktop greeter so
//!   logout returns to the greeter and NEVER auto-logs in again.
//! - Boot-only tracker guarantees automatic login executes at most once per boot.
//! - Atomic symlink-safe file writes with restrictive ownership/mode checks.
//! - Never restarts `greetd` from an active user session (`ApplyTiming::NextBoot`).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::security::{is_valid_username, AccountsBackend};

/// When an automatic-login change takes effect (never restarts active login manager).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyTiming {
    Immediate,
    NextBoot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutoLoginError {
    InvalidUsername(String),
    UnknownAccount(String),
    InvalidSessionCommand,
    MalformedConfig(String),
    SymlinkRejected,
    OwnershipMismatch { expected: u32, actual: u32 },
    Io(String),
}

/// Password-free automatic login configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoLoginConfig {
    pub enabled: bool,
    pub username: Option<String>,
    pub session_command: Vec<String>,
}

impl Default for AutoLoginConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            username: None,
            session_command: vec![String::from("dl-tty-session")],
        }
    }
}

/// Strict allowlisted request accepted by the Polkit-authorized privileged helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutoLoginHelperRequest {
    GetStatus,
    SetAutoLogin {
        enabled: bool,
        username: Option<String>,
        session_command: Vec<String>,
    },
}

/// Enforces boot-only semantics so logout returns to the greeter and lock
/// screen authentication remains mandatory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoLoginStateTracker {
    initial_boot: bool,
    consumed_this_boot: bool,
}

impl AutoLoginStateTracker {
    pub const fn new_boot() -> Self {
        Self {
            initial_boot: true,
            consumed_this_boot: false,
        }
    }

    /// Returns `true` only on initial boot before the first session/logout.
    pub fn should_auto_login(&self, cfg: &AutoLoginConfig) -> bool {
        cfg.enabled && cfg.username.is_some() && self.initial_boot && !self.consumed_this_boot
    }

    /// Marks automatic login as consumed after launching the initial session.
    pub fn mark_initial_session_started(&mut self) {
        self.consumed_this_boot = true;
    }

    /// After user logout, automatic login MUST NOT trigger again until reboot.
    pub fn on_logout(&mut self) {
        self.consumed_this_boot = true;
        self.initial_boot = false;
    }

    /// On genuine reboot, boot-only automatic login may run once again.
    pub fn on_reboot(&mut self) {
        self.initial_boot = true;
        self.consumed_this_boot = false;
    }
}

/// Validates automatic login config against the real Linux accounts backend.
pub fn validate_autologin(
    cfg: &AutoLoginConfig,
    accounts: &dyn AccountsBackend,
) -> Result<(), AutoLoginError> {
    if !cfg.enabled {
        return Ok(());
    }
    let Some(ref user) = cfg.username else {
        return Err(AutoLoginError::InvalidUsername(String::new()));
    };
    if !is_valid_username(user) {
        return Err(AutoLoginError::InvalidUsername(user.clone()));
    }
    if accounts.lookup_account(user).is_none() {
        return Err(AutoLoginError::UnknownAccount(user.clone()));
    }
    if cfg.session_command.is_empty()
        || cfg
            .session_command
            .iter()
            .any(|a| a.is_empty() || a.contains('\0') || a.contains('\n') || a.contains('\r'))
    {
        return Err(AutoLoginError::InvalidSessionCommand);
    }
    Ok(())
}

/// Renders a valid `greetd` `config.toml` keeping `[default_session]` pointed
/// at the DLDesktop greeter so logout never re-triggers automatic login.
pub fn render_greetd_config(
    cfg: &AutoLoginConfig,
    greeter_command: &str,
    greeter_user: &str,
    vt: u32,
) -> Result<String, AutoLoginError> {
    if !is_valid_username(greeter_user) {
        return Err(AutoLoginError::InvalidUsername(greeter_user.to_owned()));
    }
    if greeter_command.is_empty()
        || greeter_command.contains('\n')
        || greeter_command.contains('\0')
    {
        return Err(AutoLoginError::InvalidSessionCommand);
    }
    let mut out = format!("[terminal]\nvt = {}\n\n", vt.max(1));
    if cfg.enabled {
        let user = cfg
            .username
            .as_deref()
            .ok_or_else(|| AutoLoginError::InvalidUsername(String::new()))?;
        if !is_valid_username(user) {
            return Err(AutoLoginError::InvalidUsername(user.to_owned()));
        }
        if cfg.session_command.is_empty() {
            return Err(AutoLoginError::InvalidSessionCommand);
        }
        let joined = cfg.session_command.join(" ");
        if joined.contains('\n') || joined.contains('\0') || joined.contains('"') {
            return Err(AutoLoginError::InvalidSessionCommand);
        }
        out.push_str(&format!(
            "[initial_session]\ncommand = \"{joined}\"\nuser = \"{user}\"\n\n"
        ));
    }
    let g_esc = greeter_command.replace('"', "");
    out.push_str(&format!(
        "[default_session]\ncommand = \"{g_esc}\"\nuser = \"{greeter_user}\"\n"
    ));
    Ok(out)
}

/// Parses `[initial_session]` status from an existing `greetd` `config.toml`.
pub fn parse_greetd_autologin(content: &str) -> Result<AutoLoginConfig, AutoLoginError> {
    let mut section = String::new();
    let mut user = None;
    let mut command = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
            continue;
        }
        if section == "initial_session" {
            let Some((k, v)) = line.split_once('=') else {
                return Err(AutoLoginError::MalformedConfig(line.to_owned()));
            };
            let val = v.trim().trim_matches('"');
            match k.trim() {
                "user" => user = Some(val.to_owned()),
                "command" => command = Some(val.to_owned()),
                _ => {}
            }
        }
    }
    if let Some(u) = user {
        if !is_valid_username(&u) {
            return Err(AutoLoginError::InvalidUsername(u));
        }
        let cmd_parts: Vec<String> = command
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if cmd_parts.is_empty() {
            return Err(AutoLoginError::InvalidSessionCommand);
        }
        Ok(AutoLoginConfig {
            enabled: true,
            username: Some(u),
            session_command: cmd_parts,
        })
    } else {
        Ok(AutoLoginConfig::default())
    }
}

/// Atomically writes `greetd` configuration without following symlinks, enforcing
/// restrictive ownership checks (`expected_owner_uid`), `fsync`, and atomic rename.
/// Never restarts the login manager (`ApplyTiming::NextBoot`).
pub fn apply_autologin_atomic(
    path: &Path,
    rendered_toml: &str,
    expected_owner_uid: u32,
    mode: u32,
) -> Result<ApplyTiming, AutoLoginError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(AutoLoginError::SymlinkRejected);
        }
        if meta.uid() != expected_owner_uid {
            return Err(AutoLoginError::OwnershipMismatch {
                expected: expected_owner_uid,
                actual: meta.uid(),
            });
        }
    }
    let parent = path
        .parent()
        .ok_or_else(|| AutoLoginError::Io("config path has no parent".into()))?;
    fs::create_dir_all(parent).map_err(|e| AutoLoginError::Io(e.to_string()))?;

    let tmp = path.with_extension("toml.tmp");
    if let Ok(meta) = fs::symlink_metadata(&tmp) {
        if meta.file_type().is_symlink() {
            return Err(AutoLoginError::SymlinkRejected);
        }
        let _ = fs::remove_file(&tmp);
    }

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode & 0o644)
        .custom_flags(libc_o_nofollow())
        .open(&tmp)
        .map_err(|e| AutoLoginError::Io(e.to_string()))?;
    file.write_all(rendered_toml.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            AutoLoginError::Io(e.to_string())
        })?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode & 0o644))
        .map_err(|e| AutoLoginError::Io(e.to_string()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AutoLoginError::Io(e.to_string())
    })?;
    if let Ok(dir_f) = File::open(parent) {
        let _ = dir_f.sync_all();
    }
    Ok(ApplyTiming::NextBoot)
}

#[cfg(target_os = "linux")]
#[inline]
const fn libc_o_nofollow() -> i32 {
    0o400000
}

#[cfg(all(target_os = "android", not(target_os = "linux")))]
#[inline]
const fn libc_o_nofollow() -> i32 {
    0o400000
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
#[inline]
const fn libc_o_nofollow() -> i32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::AccountSummary;

    struct FakeAccounts(Vec<AccountSummary>);
    impl AccountsBackend for FakeAccounts {
        fn list_interactive_accounts(&self) -> Result<Vec<AccountSummary>, String> {
            Ok(self.0.clone())
        }
    }

    fn test_accounts() -> FakeAccounts {
        FakeAccounts(vec![AccountSummary {
            username: "alice".into(),
            uid: 1000,
            gid: 1000,
            display_name: "Alice".into(),
            home_dir: "/home/alice".into(),
            shell: "/bin/bash".into(),
        }])
    }

    #[test]
    fn validates_renders_parses_and_enforces_boot_only_logout() {
        let accts = test_accounts();
        let enabled = AutoLoginConfig {
            enabled: true,
            username: Some("alice".into()),
            session_command: vec!["dl-tty-session".into()],
        };
        assert!(validate_autologin(&enabled, &accts).is_ok());
        let rendered = render_greetd_config(&enabled, "dl-greeter", "greeter", 1).unwrap();
        assert!(rendered.contains("[initial_session]"));
        assert!(rendered.contains("[default_session]"));
        assert!(rendered.contains("command = \"dl-greeter\""));
        assert!(!rendered.to_lowercase().contains("password"));

        let parsed = parse_greetd_autologin(&rendered).unwrap();
        assert_eq!(parsed, enabled);

        let disabled = AutoLoginConfig::default();
        let rendered_off = render_greetd_config(&disabled, "dl-greeter", "greeter", 1).unwrap();
        assert!(!rendered_off.contains("[initial_session]"));
        assert!(!parse_greetd_autologin(&rendered_off).unwrap().enabled);

        // Invalid account rejected.
        let bad = AutoLoginConfig {
            enabled: true,
            username: Some("ghost".into()),
            session_command: vec!["dl-tty-session".into()],
        };
        assert_eq!(
            validate_autologin(&bad, &accts).unwrap_err(),
            AutoLoginError::UnknownAccount("ghost".into())
        );

        // Boot-only lifecycle: initial boot allows once, logout disables until reboot.
        let mut tracker = AutoLoginStateTracker::new_boot();
        assert!(tracker.should_auto_login(&enabled));
        tracker.mark_initial_session_started();
        assert!(!tracker.should_auto_login(&enabled));
        tracker.on_logout();
        assert!(!tracker.should_auto_login(&enabled));
        tracker.on_reboot();
        assert!(tracker.should_auto_login(&enabled));
    }

    #[test]
    fn atomic_write_rejects_symlinks_and_ownership_mismatch() {
        let dir = std::env::temp_dir().join(format!("dl_autologin_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("config.toml");
        let uid = fs::metadata(&dir).unwrap().uid();

        let timing = apply_autologin_atomic(&target, "[terminal]\nvt = 1\n", uid, 0o644).unwrap();
        assert_eq!(timing, ApplyTiming::NextBoot);
        assert!(target.is_file());

        // Ownership mismatch rejected.
        let bad_owner = apply_autologin_atomic(&target, "x", uid.wrapping_add(1), 0o644);
        assert!(matches!(
            bad_owner,
            Err(AutoLoginError::OwnershipMismatch { .. })
        ));

        // Symlink rejected.
        let link = dir.join("link.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            apply_autologin_atomic(&link, "x", uid, 0o644),
            Err(AutoLoginError::SymlinkRejected)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
