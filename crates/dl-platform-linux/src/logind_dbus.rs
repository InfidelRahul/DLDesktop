// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native DBus `org.freedesktop.login1` session & power adapter compatible with
//! both `systemd-logind` and `elogind` (using `zbus 5` + Polkit interactive auth).
//!
//! Zero `sudo`, zero arbitrary shell commands, zero root UI requirements.

use std::path::Path;

use zbus::blocking::Connection;
use zbus::zvariant::OwnedObjectPath;

use crate::security::{AuthorizationBackend, BackendAvailability};
use crate::session_lifecycle::{
    InhibitorEntry, PowerError, SessionInfo, SessionPowerBackend, SystemPowerCapabilities,
};

fn system_bus() -> Option<Connection> {
    Connection::system().ok()
}

/// Identifies whether `org.freedesktop.login1` is backed by `systemd-logind` or `elogind`.
pub fn detect_logind_kind() -> &'static str {
    if Path::new("/run/systemd/system").exists() {
        "systemd-logind"
    } else if Path::new("/run/elogind.pid").exists() {
        "elogind"
    } else {
        "logind"
    }
}

/// DBus adapter for `org.freedesktop.login1.Manager` / `Session`.
pub struct LinuxLogindBackend;

impl LinuxLogindBackend {
    fn has_login1(conn: &Connection) -> bool {
        conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &("org.freedesktop.login1",),
        )
        .ok()
        .and_then(|r| r.body().deserialize::<bool>().ok())
        .unwrap_or(false)
    }

    fn can_call(conn: &Connection, method: &str) -> bool {
        conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            method,
            &(),
        )
        .ok()
        .and_then(|r| r.body().deserialize::<String>().ok())
        .is_some_and(|s| s == "yes" || s == "challenge")
    }

    fn call_power(method: &str, interactive: bool) -> Result<(), PowerError> {
        let conn = system_bus()
            .ok_or_else(|| PowerError::BackendUnavailable("system DBus unavailable".into()))?;
        if !Self::has_login1(&conn) {
            return Err(PowerError::BackendUnavailable(
                "org.freedesktop.login1 not running".into(),
            ));
        }
        conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            method,
            &(interactive,),
        )
        .map(|_| ())
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("AccessDenied") || msg.contains("InteractiveAuthorizationRequired") {
                PowerError::AuthorizationDenied(msg)
            } else {
                PowerError::Failed(msg)
            }
        })
    }
}

impl SessionPowerBackend for LinuxLogindBackend {
    fn capabilities(&self) -> SystemPowerCapabilities {
        let Some(conn) = system_bus() else {
            return SystemPowerCapabilities::unavailable("system DBus unavailable");
        };
        if !Self::has_login1(&conn) {
            return SystemPowerCapabilities::unavailable("org.freedesktop.login1 not running");
        }
        let kind = detect_logind_kind();
        let can_suspend = Self::can_call(&conn, "CanSuspend");
        let can_reboot = Self::can_call(&conn, "CanReboot");
        let can_power_off = Self::can_call(&conn, "CanPowerOff");
        SystemPowerCapabilities {
            backend_kind: kind,
            availability: BackendAvailability::Available(format!("{kind} active on system bus")),
            can_suspend,
            can_reboot,
            can_power_off,
            can_switch_user: true,
        }
    }

    fn list_inhibitors(&self) -> Result<Vec<InhibitorEntry>, PowerError> {
        let conn = system_bus()
            .ok_or_else(|| PowerError::BackendUnavailable("system DBus unavailable".into()))?;
        let reply = conn
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "ListInhibitors",
                &(),
            )
            .map_err(|e| PowerError::Failed(e.to_string()))?;
        let rows: Vec<(String, String, String, String, u32, u32)> = reply
            .body()
            .deserialize()
            .map_err(|e| PowerError::Failed(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|(what, who, why, mode, _, _)| InhibitorEntry {
                what,
                who,
                why,
                mode,
            })
            .collect())
    }

    fn list_sessions(&self) -> Result<Vec<SessionInfo>, PowerError> {
        let conn = system_bus()
            .ok_or_else(|| PowerError::BackendUnavailable("system DBus unavailable".into()))?;
        let reply = conn
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "ListSessions",
                &(),
            )
            .map_err(|e| PowerError::Failed(e.to_string()))?;
        let rows: Vec<(String, u32, String, String, OwnedObjectPath)> = reply
            .body()
            .deserialize()
            .map_err(|e| PowerError::Failed(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|(session_id, uid, username, seat, _)| SessionInfo {
                session_id,
                uid,
                username,
                seat,
                class: String::from("user"),
                vt: 0,
                active: false,
                locked_hint: false,
            })
            .collect())
    }

    fn lock_session(&self, session_id: &str) -> Result<(), PowerError> {
        let conn = system_bus()
            .ok_or_else(|| PowerError::BackendUnavailable("system DBus unavailable".into()))?;
        conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "LockSession",
            &(session_id,),
        )
        .map(|_| ())
        .map_err(|e| PowerError::Failed(e.to_string()))
    }

    fn activate_session(&self, session_id: &str) -> Result<(), PowerError> {
        let conn = system_bus()
            .ok_or_else(|| PowerError::BackendUnavailable("system DBus unavailable".into()))?;
        conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "ActivateSession",
            &(session_id,),
        )
        .map(|_| ())
        .map_err(|e| PowerError::Failed(e.to_string()))
    }

    fn terminate_session(&self, session_id: &str) -> Result<(), PowerError> {
        let conn = system_bus()
            .ok_or_else(|| PowerError::BackendUnavailable("system DBus unavailable".into()))?;
        conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "TerminateSession",
            &(session_id,),
        )
        .map(|_| ())
        .map_err(|e| PowerError::Failed(e.to_string()))
    }

    fn suspend(&self, interactive: bool) -> Result<(), PowerError> {
        Self::call_power("Suspend", interactive)
    }

    fn reboot(&self, interactive: bool) -> Result<(), PowerError> {
        Self::call_power("Reboot", interactive)
    }

    fn power_off(&self, interactive: bool) -> Result<(), PowerError> {
        Self::call_power("PowerOff", interactive)
    }
}

fn parse_proc_stat_start_time(stat: &str) -> Result<u64, String> {
    let rparen = stat
        .rfind(')')
        .ok_or_else(|| "malformed /proc stat: missing ')'".to_owned())?;
    let field_22 = stat[rparen + 1..]
        .split_whitespace()
        .nth(19)
        .ok_or_else(|| "malformed /proc stat: missing start-time field 22".to_owned())?;
    field_22
        .parse::<u64>()
        .map_err(|e| format!("malformed /proc stat start-time: {e}"))
}

fn read_process_start_time(pid: u32) -> Result<u64, String> {
    let path = format!("/proc/{pid}/stat");
    let stat = std::fs::read_to_string(&path)
        .map_err(|e| format!("failed to read {path} for polkit start-time: {e}"))?;
    parse_proc_stat_start_time(&stat)
}

/// DBus `org.freedesktop.PolicyKit1.Authority` authorization backend.
pub struct LinuxPolkitAuthorizationBackend;

impl AuthorizationBackend for LinuxPolkitAuthorizationBackend {
    fn availability(&self) -> BackendAvailability {
        match crate::dbus_services::check_polkit_authority() {
            Ok(true) => BackendAvailability::Available("PolicyKit1 authority active".into()),
            Ok(false) => BackendAvailability::Unavailable("PolicyKit1 not registered".into()),
            Err(e) => BackendAvailability::Unavailable(e.to_string()),
        }
    }

    fn check_action(&self, action_id: &str, interactive: bool) -> Result<bool, String> {
        if action_id.is_empty() || action_id.contains('\0') {
            return Err("invalid polkit action id".into());
        }
        let conn = system_bus().ok_or_else(|| "system DBus unavailable".to_owned())?;
        let pid = std::process::id();
        let start_time = read_process_start_time(pid)?;
        let mut subject_details = std::collections::HashMap::new();
        subject_details.insert("pid", zbus::zvariant::Value::from(pid));
        subject_details.insert("start-time", zbus::zvariant::Value::from(start_time));
        let subject = ("unix-process", subject_details);
        let details: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        let flags: u32 = u32::from(interactive);
        let reply = conn
            .call_method(
                Some("org.freedesktop.PolicyKit1"),
                "/org/freedesktop/PolicyKit1/Authority",
                Some("org.freedesktop.PolicyKit1.Authority"),
                "CheckAuthorization",
                &(subject, action_id, details, flags, ""),
            )
            .map_err(|e| e.to_string())?;
        let (is_authorized, _is_challenge, _details): (
            bool,
            bool,
            std::collections::HashMap<String, String>,
        ) = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(is_authorized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_start_time_with_spaces_and_parens() {
        let stat = "20188 (my (weird) proc) R 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 6362130 6410240";
        assert_eq!(parse_proc_stat_start_time(stat).unwrap(), 6362130);
        assert!(parse_proc_stat_start_time("20188 no_parens R").is_err());
        assert!(parse_proc_stat_start_time("20188 (short) R 1 2").is_err());
        let bad_num = "20188 (bad) R 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 notanint 0";
        assert!(parse_proc_stat_start_time(bad_num).is_err());
    }
}
