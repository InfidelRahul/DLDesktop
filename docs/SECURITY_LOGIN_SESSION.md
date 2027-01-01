# DLDesktop — Linux Login, Session, Security & Power Management

**Architectural Rule:** DLDesktop is a standalone **Linux desktop**. Android is strictly an optional host/boot environment outside shared Linux desktop packages.

---

## 1. Ownership Boundaries

| Layer | Owns | Must NOT Own |
|---|---|---|
| **DLDesktop (Linux)** | User accounts (`/etc/passwd`/NSS), PAM/`greetd` authentication, automatic login (`initial_session`), 9-state session lifecycle, `ext-session-lock-v1` secure locking, logout & user switching, `systemd-logind`/`elogind` power management, Polkit authorization, security audit events, Wayland compositor & shell | Android SDK/NDK/JNI code, root-running desktop UI, custom password database, `sudo` subprocesses |
| **Android Host (`DroidLinux`, optional)** | Boot/host environment, launching Linux runtime, hardware bridge interfaces | Desktop authentication, session lock UI, user accounts, or desktop power policy |

---

## 2. Authentication, Accounts & Greeter

- **Module:** `crates/dl-platform-linux/src/security.rs` & `auth.rs`
- **No custom password DB:** Delegates to standard Linux PAM (`packaging/linux/pam/dl-desktop`) and `greetd` (`GreetdClient` speaking the official 4-byte LE length-prefixed JSON IPC protocol over `$GREETD_SOCK`, bounded at `64 KiB`).
- **Secret handling:** `SecretBytes` wipes credential memory via volatile writes + compiler fence on drop, redacts `Debug`, and uses constant-time comparison (`ct_eq`). Serialized IPC frames are wrapped and zeroized immediately after write.
- **Anti-enumeration:** Unknown user and wrong password errors both map to generic `AuthError::AuthenticationFailed`.
- **Retry/lockout:** `AuthAttemptTracker` enforces PAM-aligned cooldown backoff without storing passwords.
- **Accounts & sessions:** `LinuxAccountsBackend` parses `/etc/passwd` (`uid` `1000..65534`, valid login shells, never `/etc/shadow`). `discover_wayland_sessions` scans `/usr/share/wayland-sessions` and `/usr/local/share/wayland-sessions`.
- **Honest unavailability:** Returns `AuthError::BackendUnavailable` when `libpam.so.0` / `/etc/pam.d/dl-desktop` / `$GREETD_SOCK` are absent (zero fake authentication success).
- **UI:** `crates/dl-kit/src/components/session_ui.rs::LoginScreenComponent` renders wallpaper-backed HLG chrome, clock/date, multi-user avatar/selector, masked password + show/hide toggle (`take_password()` clears buffer immediately), progress & generic error banner (status dot + pure opaque text), keyboard layout selector, a11y toggles, graceful network badge, session selector, and power menu trigger.

---

## 3. Automatic Login (`greetd` `initial_session`)

- **Module:** `crates/dl-platform-linux/src/autologin.rs`
- **Zero password storage:** Uses `greetd`'s `[initial_session]` section only; `[default_session]` **always** points to `dl-greeter` so logout returns to normal authentication.
- **Boot-only semantics:** `AutoLoginStateTracker` allows initial auto-login once per boot; `on_logout()` disables re-auto-login until `on_reboot()`, and lock-screen authentication stays mandatory.
- **Atomic privileged writes:** `apply_autologin_atomic` rejects symlinks (`symlink_metadata` + `O_NOFOLLOW`), enforces owner UID match, writes unique temp file + `fsync` + restrictive mode (`<= 0644`) + atomic `rename` + directory `fsync`. Never restarts `greetd` from an active user session (`ApplyTiming::NextBoot`).
- **Polkit allowlist:** `AutoLoginHelperRequest` allows only `GetStatus` and `SetAutoLogin`. Policy defined in `packaging/linux/polkit/org.dl.desktop.policy` (`org.dl.desktop.autologin.configure`, `auth_admin_keep`).

---

## 4. Session Lifecycle (9 States)

```mermaid
stateDiagram-v2
    [*] --> NoActiveSession
    NoActiveSession --> Authenticating
    Authenticating --> Starting
    Authenticating --> NoActiveSession
    Authenticating --> Failed
    Starting --> Active
    Starting --> Failed
    Active --> Locked
    Active --> Suspended
    Active --> Terminating
    Active --> Failed
    Locked --> Active
    Locked --> Suspended
    Locked --> Terminating
    Locked --> Failed
    Suspended --> Locked
    Suspended --> Active
    Suspended --> Failed
    Terminating --> Terminated
    Terminating --> Failed
    Terminated --> NoActiveSession
    Terminated --> Authenticating
    Failed --> NoActiveSession
    Failed --> Authenticating
```

Implemented in `crates/dl-platform-linux/src/session_lifecycle.rs::SessionLifecycleMachine`: rejects invalid transitions and duplicate concurrent operations (`DuplicateOperation`), emits credential-free `SecurityAuditEvent` entries, and enforces `SessionPolicy::require_auth_after_sleep` across `on_prepare_for_sleep`.

---

## 5. Secure Wayland Session Lock (`ext-session-lock-v1`)

- Implemented in `crates/dl-compositor/src/{state,renderer}.rs` using Smithay `0.7.1`'s `SessionLockManagerState`, `SessionLockHandler`, `SessionLocker`, `LockSurface`, and `delegate_session_lock!`.
- **Multi-output:** `lock_surfaces: HashMap<String, LockSurface>` tracks one lock surface per output.
- **Input & focus isolation:** While `session_locked == true`, normal client focus cannot be stolen, active grabs/gestures are cancelled, and pointer/touch/keyboard/IME input routes strictly to the alive `LockSurface` (or drops safely).
- **Render isolation:** `EglPresenter::render_scene` skips all normal `Chrome`, `WindowSlot`, and `kit_layers` while locked, rendering only the lock surface over an opaque obsidian security curtain.
- **Fail-closed:** If a lock client disconnects/crashes while locked, `session_locked` stays `true` until verified recovery. Unlock restores the exact existing session and pre-lock focused window without terminating apps.

---

## 6. Logout, User Switching & Power Management

- **IPC:** `dl_ipc::PowerAction` additively supports `PowerOff (1)`, `Reboot (2)`, `Logout (3)`, `Suspend (4)`, `Lock (5)`, `SwitchUser (6)`.
- **Supervisor:** `dl-session::Supervisor::request_power` rejects duplicate terminating power requests (`409`) and preserves the active session for `Lock`, `Suspend`, and `SwitchUser`.
- **Coordinator:** `PowerCoordinator` checks `SystemPowerCapabilities`, blocks `Suspend`/`Reboot`/`PowerOff` on active `"block"` inhibitors, prevents duplicate in-flight actions, separates `switch_to_session` from `terminate_session`, and emits credential-free audit events.
- **DBus Adapter:** `crates/dl-platform-linux/src/logind_dbus.rs` (`#[cfg(feature = "a11y-dbus")]`) integrates `org.freedesktop.login1` (`systemd-logind` & `elogind`) and `org.freedesktop.PolicyKit1.Authority` via `zbus 5` with `interactive = true`. Zero `sudo` or arbitrary shell commands.
- **Shell & DLKit UI:** `PowerMenuComponent` and `dl-shell` `SystemMenuItem` expose `Lock Screen`, `Switch User`, `Suspend`, `Restart…`, `Shut Down…` (2-step destructive confirmation), and `Log Out`.

---

## 7. Settings Integration & Packaging

- **Settings (`apps/dl-settings`, `CONFIG_VERSION = 10`):**
  - `UsersSecurity` (`Accounts & Sign-in & Security`): UID/socket summary, live PAM/`greetd`/logind backend probes, read-only automatic login status with security warning & `NextBoot` notice, `Require Password After Sleep`, and `Require Password After Locking` toggles.
  - `Power`: real power supply readout + `logind`/`elogind` availability + resume-lock status.
- **Packaging templates:**
  - `packaging/linux/pam/dl-desktop`
  - `packaging/linux/greetd/config.toml.example`
  - `packaging/linux/polkit/org.dl.desktop.policy`
  - `packaging/linux/session/dl-greeter.desktop`

---

## 8. Security Threat Model & Verification Status

| Threat | Mitigation | Verification |
|---|---|---|
| Plaintext password persistence / logging | `SecretBytes` volatile zeroize + redacted `Debug`, zero password field in `AutoLoginConfig`, credential-free `SecurityAuditLog` | Automated unit tests |
| Account enumeration | Generic `AuthError::AuthenticationFailed` for unknown user and bad password | Automated unit tests |
| Automatic login loop after logout | `[default_session]` = `dl-greeter` + boot-only `AutoLoginStateTracker` | Automated unit tests |
| Symlink / ownership attack on `greetd` config | `symlink_metadata` + `O_NOFOLLOW` + owner UID check + atomic `fsync`/`rename` | Automated unit tests |
| Lock bypass via client focus / crash | Smithay `ext-session-lock-v1`, input/render isolation, fail-closed retention | Compositor unit test (`dl-compositor`) |
| Accidental reboot / shutdown | 2-step destructive confirmation in `PowerMenuComponent` & `dl-shell` | Unit tests |
| Root UI / `sudo` abuse | Polkit interactive auth + `logind`/`elogind` DBus + strict helper allowlist | Code audit + architecture checks |

**Pending Real-Linux Hardware Validation (unavailable in Termux):**
- Live PAM authentication against `/etc/pam.d/dl-desktop` and `libpam.so.0`.
- Live `greetd` boot-only `[initial_session]`, logout-to-greeter, and standalone `dl-greeter` binary packaging.
- Real `systemd-logind` / `elogind` `Suspend`, `PrepareForSleep` resume, `Reboot`, `PowerOff`, `ActivateSession`, and Polkit prompt flow.
- Privileged helper daemon binary (`org.dl.desktop.autologin.configure`) installed root-owned with DBus activation.
- Multi-output physical DRM/KMS `ext-session-lock-v1` E2E test and live wallpaper contrast testing.
