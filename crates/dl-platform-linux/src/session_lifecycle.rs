// SPDX-License-Identifier: MIT OR Apache-2.0
//! Explicit 9-state Linux user session lifecycle machine, user-switching
//! controller, and centralized power-management coordinator (inhibitors,
//! duplicate-request guards, resume-lock policy, credential-free audit log).
//!
//! Init-system independent: backends may be `systemd-logind`, `elogind`, or
//! platform adapters — zero hardcoded `sudo` or arbitrary shell commands.

use crate::security::{
    BackendAvailability, SecurityAuditEvent, SecurityAuditKind, SecurityAuditLog,
};

/// Explicit validated session lifecycle states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionLifecycleState {
    NoActiveSession,
    Authenticating,
    Starting,
    Active,
    Locked,
    Suspended,
    Terminating,
    Terminated,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LifecycleError {
    InvalidTransition {
        from: SessionLifecycleState,
        to: SessionLifecycleState,
    },
    DuplicateOperation(&'static str),
}

/// Checks whether transitioning from `from` to `to` is valid.
pub const fn can_transition(from: SessionLifecycleState, to: SessionLifecycleState) -> bool {
    use SessionLifecycleState::*;
    matches!(
        (from, to),
        (NoActiveSession, Authenticating)
            | (Authenticating, Starting)
            | (Authenticating, NoActiveSession)
            | (Authenticating, Failed)
            | (Starting, Active)
            | (Starting, Failed)
            | (Active, Locked)
            | (Active, Suspended)
            | (Active, Terminating)
            | (Active, Failed)
            | (Locked, Active)
            | (Locked, Suspended)
            | (Locked, Terminating)
            | (Locked, Failed)
            | (Suspended, Locked)
            | (Suspended, Active)
            | (Suspended, Failed)
            | (Terminating, Terminated)
            | (Terminating, Failed)
            | (Terminated, NoActiveSession)
            | (Terminated, Authenticating)
            | (Failed, NoActiveSession)
            | (Failed, Authenticating)
    )
}

/// Policy controlling session locking on sleep/resume and manual lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionPolicy {
    pub require_auth_after_sleep: bool,
    pub require_auth_after_lock: bool,
    pub idle_lock_timeout_secs: u32,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            require_auth_after_sleep: true,
            require_auth_after_lock: true,
            idle_lock_timeout_secs: 300,
        }
    }
}

/// Active Linux session descriptor returned by `systemd-logind` / `elogind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub session_id: String,
    pub uid: u32,
    pub username: String,
    pub seat: String,
    pub class: String,
    pub vt: u32,
    pub active: bool,
    pub locked_hint: bool,
}

/// Validated session lifecycle state machine preventing invalid transitions and duplicates.
#[derive(Clone, Debug)]
pub struct SessionLifecycleMachine {
    state: SessionLifecycleState,
    session_id: Option<String>,
    uid: Option<u32>,
    pre_sleep_locked: bool,
}

impl Default for SessionLifecycleMachine {
    fn default() -> Self {
        Self {
            state: SessionLifecycleState::NoActiveSession,
            session_id: None,
            uid: None,
            pre_sleep_locked: false,
        }
    }
}

impl SessionLifecycleMachine {
    #[inline]
    pub const fn state(&self) -> SessionLifecycleState {
        self.state
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn uid(&self) -> Option<u32> {
        self.uid
    }

    pub fn transition(
        &mut self,
        next: SessionLifecycleState,
        ts_ms: u64,
        audit: &mut SecurityAuditLog,
        reason: &str,
    ) -> Result<(), LifecycleError> {
        if self.state == next {
            audit.record(SecurityAuditEvent::new(
                ts_ms,
                SecurityAuditKind::DuplicateOperationRejected,
                self.uid,
                self.session_id.clone(),
                format!("duplicate transition {next:?}"),
            ));
            return Err(LifecycleError::DuplicateOperation(
                "already in target state",
            ));
        }
        if !can_transition(self.state, next) {
            return Err(LifecycleError::InvalidTransition {
                from: self.state,
                to: next,
            });
        }
        self.state = next;
        audit.record(SecurityAuditEvent::new(
            ts_ms,
            SecurityAuditKind::SessionStateChanged,
            self.uid,
            self.session_id.clone(),
            format!("{next:?}: {reason}"),
        ));
        Ok(())
    }

    pub fn attach_session(&mut self, session_id: String, uid: u32) {
        self.session_id = Some(session_id);
        self.uid = Some(uid);
    }

    pub fn clear_session(&mut self) {
        self.session_id = None;
        self.uid = None;
        self.pre_sleep_locked = false;
    }

    /// Handles `PrepareForSleep(starting)` preserving the session and enforcing
    /// `require_auth_after_sleep` on resume.
    pub fn on_prepare_for_sleep(
        &mut self,
        starting: bool,
        policy: SessionPolicy,
        ts_ms: u64,
        audit: &mut SecurityAuditLog,
    ) -> Result<(), LifecycleError> {
        if starting {
            self.pre_sleep_locked = self.state == SessionLifecycleState::Locked;
            self.transition(
                SessionLifecycleState::Suspended,
                ts_ms,
                audit,
                "prepare for sleep",
            )
        } else {
            let resume_target = if self.pre_sleep_locked || policy.require_auth_after_sleep {
                SessionLifecycleState::Locked
            } else {
                SessionLifecycleState::Active
            };
            self.transition(resume_target, ts_ms, audit, "resumed from sleep")
        }
    }
}

/// Supported power-management actions coordinated via `logind`/`elogind` + Polkit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemPowerAction {
    Lock,
    Suspend,
    Reboot,
    PowerOff,
    Logout,
    SwitchUser,
}

/// Active inhibitor returned by `ListInhibitors`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InhibitorEntry {
    /// Colon-separated capabilities (`sleep`, `shutdown`, `handle-power-key`).
    pub what: String,
    pub who: String,
    pub why: String,
    /// `"block"` or `"delay"`.
    pub mode: String,
}

/// Capability report from the active power backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemPowerCapabilities {
    pub backend_kind: &'static str,
    pub availability: BackendAvailability,
    pub can_suspend: bool,
    pub can_reboot: bool,
    pub can_power_off: bool,
    pub can_switch_user: bool,
}

impl SystemPowerCapabilities {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            backend_kind: "none",
            availability: BackendAvailability::Unavailable(reason.into()),
            can_suspend: false,
            can_reboot: false,
            can_power_off: false,
            can_switch_user: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PowerError {
    DuplicateRequest(SystemPowerAction),
    BlockedByInhibitor(Vec<InhibitorEntry>),
    AuthorizationDenied(String),
    Unsupported(String),
    BackendUnavailable(String),
    Failed(String),
}

/// Platform-neutral session + power backend contract (`systemd-logind`, `elogind`, etc.).
pub trait SessionPowerBackend {
    fn capabilities(&self) -> SystemPowerCapabilities;
    fn list_inhibitors(&self) -> Result<Vec<InhibitorEntry>, PowerError>;
    fn list_sessions(&self) -> Result<Vec<SessionInfo>, PowerError>;
    fn lock_session(&self, session_id: &str) -> Result<(), PowerError>;
    fn activate_session(&self, session_id: &str) -> Result<(), PowerError>;
    fn terminate_session(&self, session_id: &str) -> Result<(), PowerError>;
    fn suspend(&self, interactive: bool) -> Result<(), PowerError>;
    fn reboot(&self, interactive: bool) -> Result<(), PowerError>;
    fn power_off(&self, interactive: bool) -> Result<(), PowerError>;
}

/// Centralized coordinator enforcing inhibitor checks, duplicate guards, user
/// switching vs logout separation, and credential-free audit events.
#[derive(Clone, Debug, Default)]
pub struct PowerCoordinator {
    in_flight: Option<SystemPowerAction>,
}

/// Typed request payload for [`PowerCoordinator::request`].
#[derive(Clone, Copy, Debug)]
pub struct PowerRequest<'a> {
    pub action: SystemPowerAction,
    pub session_id: Option<&'a str>,
    pub uid: Option<u32>,
    pub ignore_inhibitors: bool,
    pub ts_ms: u64,
}

impl PowerCoordinator {
    pub fn in_flight(&self) -> Option<SystemPowerAction> {
        self.in_flight
    }

    pub fn clear_in_flight(&mut self) {
        self.in_flight = None;
    }

    pub fn request(
        &mut self,
        req: PowerRequest<'_>,
        backend: &dyn SessionPowerBackend,
        audit: &mut SecurityAuditLog,
    ) -> Result<(), PowerError> {
        let PowerRequest {
            action,
            session_id,
            uid,
            ignore_inhibitors,
            ts_ms,
        } = req;
        if self.in_flight.is_some() {
            audit.record(SecurityAuditEvent::new(
                ts_ms,
                SecurityAuditKind::DuplicateOperationRejected,
                uid,
                session_id.map(str::to_owned),
                format!("duplicate power action {action:?}"),
            ));
            return Err(PowerError::DuplicateRequest(action));
        }

        let caps = backend.capabilities();
        if !caps.availability.is_available() && !matches!(action, SystemPowerAction::Logout) {
            let msg = caps.availability.summary().to_owned();
            audit.record(SecurityAuditEvent::new(
                ts_ms,
                SecurityAuditKind::PowerActionDenied,
                uid,
                session_id.map(str::to_owned),
                format!("{action:?} backend unavailable"),
            ));
            return Err(PowerError::BackendUnavailable(msg));
        }

        // Check active block inhibitors for sleep/shutdown/reboot.
        if !ignore_inhibitors
            && matches!(
                action,
                SystemPowerAction::Suspend
                    | SystemPowerAction::Reboot
                    | SystemPowerAction::PowerOff
            )
        {
            let target_what = if action == SystemPowerAction::Suspend {
                "sleep"
            } else {
                "shutdown"
            };
            if let Ok(inhibs) = backend.list_inhibitors() {
                let blockers: Vec<InhibitorEntry> = inhibs
                    .into_iter()
                    .filter(|i| {
                        i.mode == "block"
                            && i.what.split(':').any(|part| part.trim() == target_what)
                    })
                    .collect();
                if !blockers.is_empty() {
                    audit.record(SecurityAuditEvent::new(
                        ts_ms,
                        SecurityAuditKind::PowerActionDenied,
                        uid,
                        session_id.map(str::to_owned),
                        format!("{action:?} blocked by {} inhibitor(s)", blockers.len()),
                    ));
                    return Err(PowerError::BlockedByInhibitor(blockers));
                }
            }
        }

        self.in_flight = Some(action);
        audit.record(SecurityAuditEvent::new(
            ts_ms,
            SecurityAuditKind::PowerActionRequested,
            uid,
            session_id.map(str::to_owned),
            format!("{action:?}"),
        ));

        let res = match action {
            SystemPowerAction::Lock => {
                let sid = session_id.ok_or_else(|| PowerError::Unsupported("no session id".into()));
                sid.and_then(|id| backend.lock_session(id))
            }
            SystemPowerAction::Suspend => {
                if !caps.can_suspend {
                    Err(PowerError::Unsupported("suspend unsupported".into()))
                } else {
                    backend.suspend(true)
                }
            }
            SystemPowerAction::Reboot => {
                if !caps.can_reboot {
                    Err(PowerError::Unsupported("reboot unsupported".into()))
                } else {
                    backend.reboot(true)
                }
            }
            SystemPowerAction::PowerOff => {
                if !caps.can_power_off {
                    Err(PowerError::Unsupported("power-off unsupported".into()))
                } else {
                    backend.power_off(true)
                }
            }
            SystemPowerAction::Logout => {
                let sid = session_id.ok_or_else(|| PowerError::Unsupported("no session id".into()));
                sid.and_then(|id| backend.terminate_session(id))
            }
            SystemPowerAction::SwitchUser => {
                if !caps.can_switch_user {
                    Err(PowerError::Unsupported("user switching unsupported".into()))
                } else {
                    Ok(())
                }
            }
        };

        self.in_flight = None;
        match &res {
            Ok(()) => audit.record(SecurityAuditEvent::new(
                ts_ms,
                SecurityAuditKind::PowerActionCompleted,
                uid,
                session_id.map(str::to_owned),
                format!("{action:?}"),
            )),
            Err(PowerError::AuthorizationDenied(_)) => audit.record(SecurityAuditEvent::new(
                ts_ms,
                SecurityAuditKind::AuthorizationDenied,
                uid,
                session_id.map(str::to_owned),
                format!("{action:?}"),
            )),
            Err(err) => audit.record(SecurityAuditEvent::new(
                ts_ms,
                SecurityAuditKind::PowerActionDenied,
                uid,
                session_id.map(str::to_owned),
                format!("{action:?}: {err:?}"),
            )),
        }
        res
    }

    /// Switches to another authenticated session without terminating the current one.
    pub fn switch_to_session(
        &self,
        backend: &dyn SessionPowerBackend,
        target_session_id: &str,
        requester_uid: Option<u32>,
        ts_ms: u64,
        audit: &mut SecurityAuditLog,
    ) -> Result<(), PowerError> {
        let caps = backend.capabilities();
        if !caps.can_switch_user {
            return Err(PowerError::Unsupported("user switching unsupported".into()));
        }
        let sessions = backend.list_sessions()?;
        if !sessions.iter().any(|s| s.session_id == target_session_id) {
            return Err(PowerError::Failed("target session not found".into()));
        }
        audit.record(SecurityAuditEvent::new(
            ts_ms,
            SecurityAuditKind::SessionSwitchRequested,
            requester_uid,
            Some(target_session_id.to_owned()),
            "activate session",
        ));
        backend.activate_session(target_session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockBackend {
        caps: SystemPowerCapabilities,
        inhibitors: Vec<InhibitorEntry>,
        sessions: Vec<SessionInfo>,
        deny_auth: bool,
        calls: RefCell<Vec<String>>,
    }

    impl SessionPowerBackend for MockBackend {
        fn capabilities(&self) -> SystemPowerCapabilities {
            self.caps.clone()
        }
        fn list_inhibitors(&self) -> Result<Vec<InhibitorEntry>, PowerError> {
            Ok(self.inhibitors.clone())
        }
        fn list_sessions(&self) -> Result<Vec<SessionInfo>, PowerError> {
            Ok(self.sessions.clone())
        }
        fn lock_session(&self, id: &str) -> Result<(), PowerError> {
            self.calls.borrow_mut().push(format!("lock:{id}"));
            Ok(())
        }
        fn activate_session(&self, id: &str) -> Result<(), PowerError> {
            self.calls.borrow_mut().push(format!("activate:{id}"));
            Ok(())
        }
        fn terminate_session(&self, id: &str) -> Result<(), PowerError> {
            self.calls.borrow_mut().push(format!("terminate:{id}"));
            Ok(())
        }
        fn suspend(&self, _: bool) -> Result<(), PowerError> {
            if self.deny_auth {
                return Err(PowerError::AuthorizationDenied("polkit denied".into()));
            }
            self.calls.borrow_mut().push("suspend".into());
            Ok(())
        }
        fn reboot(&self, _: bool) -> Result<(), PowerError> {
            if self.deny_auth {
                return Err(PowerError::AuthorizationDenied("polkit denied".into()));
            }
            self.calls.borrow_mut().push("reboot".into());
            Ok(())
        }
        fn power_off(&self, _: bool) -> Result<(), PowerError> {
            self.calls.borrow_mut().push("poweroff".into());
            Ok(())
        }
    }

    fn available_caps() -> SystemPowerCapabilities {
        SystemPowerCapabilities {
            backend_kind: "mock-logind",
            availability: BackendAvailability::Available("ok".into()),
            can_suspend: true,
            can_reboot: true,
            can_power_off: true,
            can_switch_user: true,
        }
    }

    #[test]
    fn nine_state_lifecycle_enforces_transitions_duplicates_and_sleep_lock() {
        let mut sm = SessionLifecycleMachine::default();
        let mut audit = SecurityAuditLog::default();
        let policy = SessionPolicy::default();

        // Invalid direct jump rejected.
        assert!(sm
            .transition(SessionLifecycleState::Active, 1, &mut audit, "skip")
            .is_err());

        sm.transition(SessionLifecycleState::Authenticating, 2, &mut audit, "pam")
            .unwrap();
        // Duplicate rejected.
        assert!(matches!(
            sm.transition(SessionLifecycleState::Authenticating, 3, &mut audit, "dup"),
            Err(LifecycleError::DuplicateOperation(_))
        ));
        sm.transition(SessionLifecycleState::Starting, 4, &mut audit, "start")
            .unwrap();
        sm.attach_session("s1".into(), 1000);
        sm.transition(SessionLifecycleState::Active, 5, &mut audit, "ready")
            .unwrap();

        // Sleep + resume locks when require_auth_after_sleep = true.
        sm.on_prepare_for_sleep(true, policy, 6, &mut audit)
            .unwrap();
        assert_eq!(sm.state(), SessionLifecycleState::Suspended);
        sm.on_prepare_for_sleep(false, policy, 7, &mut audit)
            .unwrap();
        assert_eq!(sm.state(), SessionLifecycleState::Locked);

        // Unlock restores Active.
        sm.transition(SessionLifecycleState::Active, 8, &mut audit, "unlock")
            .unwrap();
        sm.transition(SessionLifecycleState::Terminating, 9, &mut audit, "logout")
            .unwrap();
        sm.transition(SessionLifecycleState::Terminated, 10, &mut audit, "done")
            .unwrap();
        sm.clear_session();
        sm.transition(
            SessionLifecycleState::NoActiveSession,
            11,
            &mut audit,
            "reset",
        )
        .unwrap();
    }

    #[test]
    fn power_coordinator_handles_inhibitors_denial_switch_and_unavailable() {
        let mut audit = SecurityAuditLog::default();
        let mut coord = PowerCoordinator::default();
        let mock = MockBackend {
            caps: available_caps(),
            inhibitors: vec![InhibitorEntry {
                what: "sleep:shutdown".into(),
                who: "dl-edit".into(),
                why: "Saving document".into(),
                mode: "block".into(),
            }],
            sessions: vec![
                SessionInfo {
                    session_id: "s1".into(),
                    uid: 1000,
                    username: "alice".into(),
                    seat: "seat0".into(),
                    class: "user".into(),
                    vt: 1,
                    active: true,
                    locked_hint: false,
                },
                SessionInfo {
                    session_id: "s2".into(),
                    uid: 1001,
                    username: "bob".into(),
                    seat: "seat0".into(),
                    class: "user".into(),
                    vt: 2,
                    active: false,
                    locked_hint: true,
                },
            ],
            deny_auth: false,
            calls: RefCell::new(Vec::new()),
        };

        assert!(matches!(
            coord.request(
                PowerRequest {
                    action: SystemPowerAction::Suspend,
                    session_id: Some("s1"),
                    uid: Some(1000),
                    ignore_inhibitors: false,
                    ts_ms: 1,
                },
                &mock,
                &mut audit
            ),
            Err(PowerError::BlockedByInhibitor(_))
        ));
        coord
            .request(
                PowerRequest {
                    action: SystemPowerAction::Lock,
                    session_id: Some("s1"),
                    uid: Some(1000),
                    ignore_inhibitors: false,
                    ts_ms: 2,
                },
                &mock,
                &mut audit,
            )
            .unwrap();
        coord
            .switch_to_session(&mock, "s2", Some(1000), 3, &mut audit)
            .unwrap();
        assert_eq!(*mock.calls.borrow(), vec!["lock:s1", "activate:s2"]);

        let denied = MockBackend {
            caps: available_caps(),
            inhibitors: vec![],
            sessions: vec![],
            deny_auth: true,
            calls: RefCell::new(Vec::new()),
        };
        assert!(matches!(
            coord.request(
                PowerRequest {
                    action: SystemPowerAction::Reboot,
                    session_id: Some("s1"),
                    uid: Some(1000),
                    ignore_inhibitors: false,
                    ts_ms: 4,
                },
                &denied,
                &mut audit
            ),
            Err(PowerError::AuthorizationDenied(_))
        ));

        let unavail = MockBackend {
            caps: SystemPowerCapabilities::unavailable("logind absent"),
            inhibitors: vec![],
            sessions: vec![],
            deny_auth: false,
            calls: RefCell::new(Vec::new()),
        };
        assert!(matches!(
            coord.request(
                PowerRequest {
                    action: SystemPowerAction::PowerOff,
                    session_id: None,
                    uid: Some(1000),
                    ignore_inhibitors: false,
                    ts_ms: 5,
                },
                &unavail,
                &mut audit
            ),
            Err(PowerError::BackendUnavailable(_))
        ));
    }
}
