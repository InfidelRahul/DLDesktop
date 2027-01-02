//! Session process supervisor for optional desktop daemons and launched apps.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use dl_ipc::{AppEntry, AppInstance, PowerAction};

use crate::desktop_entry::{build_exec_argv, find_executable, scan_applications, DesktopApp};

const MAX_DAEMON_RESTARTS: u32 = 5;
const INITIAL_RESTART_BACKOFF_SECS: u64 = 1;
const MAX_RESTART_BACKOFF_SECS: u64 = 16;

struct TrackedInstance {
    instance_id: u64,
    desktop_id: String,
    child: Child,
}

#[derive(Clone, Debug)]
struct DaemonRestartSpec {
    bin: PathBuf,
    args: Vec<OsString>,
    silence_output: bool,
    remove_socket: Option<PathBuf>,
}

struct TrackedDaemon {
    name: &'static str,
    child: Option<Child>,
    restart: Option<DaemonRestartSpec>,
    restarts: u32,
    next_restart_at: Option<Instant>,
}

impl TrackedDaemon {
    fn restartable(name: &'static str, child: Child, spec: DaemonRestartSpec) -> Self {
        Self {
            name,
            child: Some(child),
            restart: Some(spec),
            restarts: 0,
            next_restart_at: None,
        }
    }

    fn unsupervised(name: &'static str, child: Child) -> Self {
        Self {
            name,
            child: Some(child),
            restart: None,
            restarts: 0,
            next_restart_at: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    pub run_dir: PathBuf,
    pub power_file: PathBuf,
    pub start_daemons: bool,
    pub start_shell: bool,
    pub shell_bin: Option<PathBuf>,
    pub app_dirs: Vec<PathBuf>,
}

pub struct Supervisor {
    cfg: SupervisorConfig,
    apps: BTreeMap<String, DesktopApp>,
    instances: BTreeMap<u64, TrackedInstance>,
    daemons: Vec<TrackedDaemon>,
    next_instance_id: u64,
    power_requested: Option<PowerAction>,
    shutting_down: bool,
}

const DBUS_SYSTEM_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>system</type>
  <listen>unix:path=__SOCK__</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow user="*"/>
    <allow own="*"/>
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
  </policy>
</busconfig>
"#;

impl Supervisor {
    pub fn new(cfg: SupervisorConfig) -> Self {
        let mut sup = Self {
            cfg,
            apps: BTreeMap::new(),
            instances: BTreeMap::new(),
            daemons: Vec::new(),
            next_instance_id: 1,
            power_requested: None,
            shutting_down: false,
        };
        sup.refresh_apps();
        sup
    }

    pub fn start_session_daemons(&mut self) {
        if self.shutting_down {
            return;
        }
        if self.cfg.start_daemons {
            self.start_dbus();
            self.start_pipewire();
        }
        if self.cfg.start_shell {
            self.start_shell();
        }
    }

    fn start_dbus(&mut self) {
        let Some(dbus_bin) = find_executable("dbus-daemon") else {
            return;
        };
        let sys_sock = self.cfg.run_dir.join("system_bus_socket");
        let sys_conf = self.cfg.run_dir.join("system-bus.conf");
        let escaped_sock = escape_xml(&sys_sock.to_string_lossy());
        let conf_text = DBUS_SYSTEM_CONFIG.replace("__SOCK__", &escaped_sock);
        if fs::write(&sys_conf, conf_text).is_ok() {
            let spec = DaemonRestartSpec {
                bin: dbus_bin.clone(),
                args: vec![
                    OsString::from("--nofork"),
                    OsString::from("--nopidfile"),
                    OsString::from("--config-file"),
                    sys_conf.into_os_string(),
                ],
                silence_output: false,
                remove_socket: Some(sys_sock.clone()),
            };
            if let Ok(child) = spawn_daemon(&spec) {
                let pid = child.id();
                self.daemons
                    .push(TrackedDaemon::restartable("dbus-system", child, spec));
                wait_for_socket(&sys_sock, Duration::from_secs(2));
                // Best-effort standard symlink for unmodified Linux clients.
                if sys_sock.exists() {
                    let _ = fs::create_dir_all("/run/dbus");
                    let link = Path::new("/run/dbus/system_bus_socket");
                    if link != sys_sock {
                        let _ = fs::remove_file(link);
                        let _ = std::os::unix::fs::symlink(&sys_sock, link);
                    }
                }
                eprintln!("[session] system dbus ready (pid={pid})");
            }
        }

        if let Ok(runtime_dir) = env::var("XDG_RUNTIME_DIR") {
            let rt = PathBuf::from(&runtime_dir);
            if fs::create_dir_all(&rt).is_ok() {
                let _ = fs::set_permissions(&rt, fs::Permissions::from_mode(0o700));
                let ses_sock = rt.join("bus");
                let addr = format!("unix:path={}", ses_sock.display());
                let spec = DaemonRestartSpec {
                    bin: dbus_bin,
                    args: vec![
                        OsString::from("--session"),
                        OsString::from("--nofork"),
                        OsString::from("--nopidfile"),
                        OsString::from("--address"),
                        OsString::from(addr),
                    ],
                    silence_output: false,
                    remove_socket: Some(ses_sock.clone()),
                };
                if let Ok(child) = spawn_daemon(&spec) {
                    let pid = child.id();
                    self.daemons
                        .push(TrackedDaemon::restartable("dbus-session", child, spec));
                    wait_for_socket(&ses_sock, Duration::from_secs(2));
                    eprintln!("[session] session dbus ready (pid={pid})");
                }
            }
        }
    }

    fn start_pipewire(&mut self) {
        let Some(pw_bin) = find_executable("pipewire") else {
            return;
        };
        let pw_spec = DaemonRestartSpec {
            bin: pw_bin,
            args: Vec::new(),
            silence_output: true,
            remove_socket: None,
        };
        if let Ok(child) = spawn_daemon(&pw_spec) {
            self.daemons
                .push(TrackedDaemon::restartable("pipewire", child, pw_spec));
            if let Ok(rt) = env::var("XDG_RUNTIME_DIR") {
                wait_for_socket(
                    &PathBuf::from(rt).join("pipewire-0"),
                    Duration::from_secs(1),
                );
            }
            if let Some(wp_bin) = find_executable("wireplumber") {
                let wp_spec = DaemonRestartSpec {
                    bin: wp_bin,
                    args: Vec::new(),
                    silence_output: true,
                    remove_socket: None,
                };
                if let Ok(wp) = spawn_daemon(&wp_spec) {
                    self.daemons
                        .push(TrackedDaemon::restartable("wireplumber", wp, wp_spec));
                }
            }
        }
    }

    fn start_shell(&mut self) {
        let shell_path = self
            .cfg
            .shell_bin
            .clone()
            .filter(|p| p.is_file())
            .or_else(|| find_executable("dl-shell"));
        let Some(bin) = shell_path else {
            return;
        };
        if let Ok(child) = Command::new(&bin).stdin(Stdio::null()).spawn() {
            eprintln!(
                "[session] started dl-shell ({}, pid={})",
                bin.display(),
                child.id()
            );
            self.daemons
                .push(TrackedDaemon::unsupervised("dl-shell", child));
        }
    }

    pub fn refresh_apps(&mut self) {
        let scanned = scan_applications(&self.cfg.app_dirs);
        self.apps.clear();
        for app in scanned {
            self.apps.insert(app.entry.desktop_id.clone(), app);
        }
    }

    pub fn list_apps(&mut self) -> Vec<AppEntry> {
        self.refresh_apps();
        self.apps.values().map(|a| a.entry.clone()).collect()
    }

    pub fn launch_app(
        &mut self,
        desktop_id: &str,
        args: &[String],
    ) -> Result<AppInstance, (u16, String)> {
        if !crate::desktop_entry::is_valid_desktop_id(desktop_id) {
            return Err((400, "invalid desktop_id".into()));
        }
        let app = self
            .apps
            .get(desktop_id)
            .cloned()
            .or_else(|| {
                self.refresh_apps();
                self.apps.get(desktop_id).cloned()
            })
            .ok_or_else(|| (404, format!("unknown application: {desktop_id}")))?;

        let (raw_prog, argv) = build_exec_argv(&app, args)
            .ok_or_else(|| (422, format!("invalid Exec in {desktop_id}")))?;
        let prog = resolve_override_bin(&raw_prog)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(raw_prog);
        let mut cmd = if app.entry.terminal {
            let term = find_terminal().ok_or_else(|| {
                (
                    404,
                    "no terminal emulator found for Terminal=true app".into(),
                )
            })?;
            let mut c = Command::new(term.bin);
            c.args(term.exec_flag).arg(&prog).args(&argv);
            c
        } else {
            let mut c = Command::new(&prog);
            c.args(&argv);
            c
        };
        cmd.stdin(Stdio::null());
        if let Some(ref wd) = app.working_dir {
            if Path::new(wd).is_dir() {
                cmd.current_dir(wd);
            }
        } else if let Ok(home) = env::var("HOME") {
            if !home.is_empty() && Path::new(&home).is_dir() {
                cmd.current_dir(home);
            }
        }
        let child = cmd
            .spawn()
            .map_err(|e| (500, format!("failed to spawn {prog}: {e}")))?;
        Ok(self.track_instance(desktop_id.to_owned(), child))
    }

    pub fn open_path(&mut self, path: &str) -> Result<(), (u16, String)> {
        if path.is_empty() || path.contains('\0') {
            return Err((400, "invalid path".into()));
        }
        let opener =
            find_executable("xdg-open").ok_or_else(|| (404, "xdg-open not available".into()))?;
        let child = Command::new(opener)
            .arg(path)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| (500, format!("failed to invoke xdg-open: {e}")))?;
        let _ = self.track_instance("xdg-open".into(), child);
        Ok(())
    }

    /// Explicit user action only: launches a terminal emulator running `command`.
    pub fn run_in_terminal(&mut self, command: &str) -> Result<AppInstance, (u16, String)> {
        if command.is_empty() || command.contains('\0') {
            return Err((400, "invalid command".into()));
        }
        let term = find_terminal().ok_or_else(|| (404, "no terminal emulator found".into()))?;
        let child = Command::new(&term.bin)
            .args(term.exec_flag)
            .args(["/bin/sh", "-lc", command])
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| (500, format!("failed to start terminal: {e}")))?;
        Ok(self.track_instance(term.desktop_id.into(), child))
    }

    fn track_instance(&mut self, desktop_id: String, child: Child) -> AppInstance {
        let id = self.next_instance_id;
        self.next_instance_id += 1;
        let pid = child.id();
        self.instances.insert(
            id,
            TrackedInstance {
                instance_id: id,
                desktop_id: desktop_id.clone(),
                child,
            },
        );
        AppInstance {
            instance_id: id,
            pid,
            desktop_id,
        }
    }

    pub fn list_instances(&mut self) -> Vec<AppInstance> {
        self.reap_exited();
        self.instances
            .values()
            .map(|inst| AppInstance {
                instance_id: inst.instance_id,
                pid: inst.child.id(),
                desktop_id: inst.desktop_id.clone(),
            })
            .collect()
    }

    pub fn terminate_instance(&mut self, instance_id: u64) -> Result<(), (u16, String)> {
        let Some(inst) = self.instances.get_mut(&instance_id) else {
            return Err((404, format!("unknown instance: {instance_id}")));
        };
        let pid = inst.child.id() as libc::pid_t;
        if pid > 1 {
            // SAFETY: sending SIGTERM to a direct tracked child PID owned by this supervisor.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
        }
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = inst.child.try_wait() {
                self.instances.remove(&instance_id);
                return Ok(());
            }
            thread::sleep(Duration::from_millis(15));
        }
        let _ = inst.child.kill();
        let _ = inst.child.wait();
        self.instances.remove(&instance_id);
        Ok(())
    }

    pub fn reap_exited(&mut self) -> Vec<(u64, i32)> {
        let mut exited = Vec::new();
        let ids: Vec<u64> = self.instances.keys().copied().collect();
        for id in ids {
            let done = if let Some(inst) = self.instances.get_mut(&id) {
                match inst.child.try_wait() {
                    Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
                    Ok(None) => None,
                    Err(_) => Some(-1),
                }
            } else {
                None
            };
            if let Some(code) = done {
                self.instances.remove(&id);
                exited.push((id, code));
            }
        }
        if !self.shutting_down {
            self.supervise_daemons();
        }
        exited
    }

    fn supervise_daemons(&mut self) {
        if self.shutting_down {
            return;
        }
        let now = Instant::now();
        for daemon in &mut self.daemons {
            if daemon.restart.is_none() {
                continue;
            }
            if let Some(ref mut child) = daemon.child {
                let exited = match child.try_wait() {
                    Ok(Some(status)) => Some(Some(status)),
                    Ok(None) => None,
                    Err(_) => Some(None),
                };
                if let Some(status) = exited {
                    daemon.child = None;
                    if daemon.restarts < MAX_DAEMON_RESTARTS {
                        let delay = restart_backoff(daemon.restarts);
                        daemon.next_restart_at = Some(now + delay);
                        eprintln!(
                            "[session] daemon {} exited ({status:?}); scheduling restart {}/{} in {}s",
                            daemon.name,
                            daemon.restarts + 1,
                            MAX_DAEMON_RESTARTS,
                            delay.as_secs()
                        );
                    } else {
                        daemon.next_restart_at = None;
                        eprintln!(
                            "[session] daemon {} exited ({status:?}); max restarts ({MAX_DAEMON_RESTARTS}) reached",
                            daemon.name
                        );
                    }
                }
                continue;
            }

            let Some(due) = daemon.next_restart_at else {
                continue;
            };
            if now < due {
                continue;
            }
            if daemon.restarts >= MAX_DAEMON_RESTARTS {
                daemon.next_restart_at = None;
                continue;
            }
            let Some(ref spec) = daemon.restart else {
                daemon.next_restart_at = None;
                continue;
            };
            daemon.restarts += 1;
            match spawn_daemon(spec) {
                Ok(child) => {
                    let pid = child.id();
                    daemon.child = Some(child);
                    daemon.next_restart_at = None;
                    eprintln!(
                        "[session] restarted daemon {} (pid={}, attempt={}/{})",
                        daemon.name, pid, daemon.restarts, MAX_DAEMON_RESTARTS
                    );
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    daemon.restarts = MAX_DAEMON_RESTARTS;
                    daemon.next_restart_at = None;
                    eprintln!(
                        "[session] daemon {} binary missing ({}); disabling restarts",
                        daemon.name,
                        spec.bin.display()
                    );
                }
                Err(err) => {
                    if daemon.restarts < MAX_DAEMON_RESTARTS {
                        let delay = restart_backoff(daemon.restarts);
                        daemon.next_restart_at = Some(now + delay);
                        eprintln!(
                            "[session] failed to restart daemon {} ({err}); retry {}/{} in {}s",
                            daemon.name,
                            daemon.restarts + 1,
                            MAX_DAEMON_RESTARTS,
                            delay.as_secs()
                        );
                    } else {
                        daemon.next_restart_at = None;
                        eprintln!(
                            "[session] failed to restart daemon {} ({err}); max restarts ({MAX_DAEMON_RESTARTS}) reached",
                            daemon.name
                        );
                    }
                }
            }
        }
    }

    pub fn request_power(&mut self, action: PowerAction) -> Result<(), (u16, String)> {
        // Guard against duplicate in-flight power/logout transitions.
        if self.power_requested.is_some()
            && matches!(
                action,
                PowerAction::PowerOff | PowerAction::Reboot | PowerAction::Logout
            )
        {
            return Err((409, "power action already in progress".into()));
        }
        let text = match action {
            PowerAction::PowerOff => "poweroff\n",
            PowerAction::Reboot => "reboot\n",
            PowerAction::Logout => "logout\n",
            PowerAction::Suspend => "suspend\n",
            PowerAction::Lock => "lock\n",
            PowerAction::SwitchUser => "switch-user\n",
        };
        let tmp = self.cfg.power_file.with_extension("tmp");
        if let Some(parent) = self.cfg.power_file.parent() {
            fs::create_dir_all(parent).map_err(|e| (500, format!("create power dir: {e}")))?;
        }
        fs::write(&tmp, text).map_err(|e| (500, format!("write power_action: {e}")))?;
        fs::rename(&tmp, &self.cfg.power_file)
            .map_err(|e| (500, format!("commit power_action: {e}")))?;
        // Lock, Suspend, and SwitchUser MUST NOT terminate the active user session.
        if matches!(
            action,
            PowerAction::PowerOff | PowerAction::Reboot | PowerAction::Logout
        ) {
            self.power_requested = Some(action);
        }
        Ok(())
    }

    pub fn power_requested(&self) -> Option<PowerAction> {
        self.power_requested
    }

    pub fn shutdown_all(&mut self) {
        self.shutting_down = true;
        let ids: Vec<u64> = self.instances.keys().copied().collect();
        for id in ids {
            if let Some(inst) = self.instances.get(&id) {
                let pid = inst.child.id() as libc::pid_t;
                if pid > 1 {
                    // SAFETY: signaling a tracked child PID still held in `self.instances`.
                    unsafe {
                        libc::kill(pid, libc::SIGTERM);
                    }
                }
            }
        }
        for daemon in self.daemons.iter_mut().rev() {
            daemon.next_restart_at = None;
            if let Some(ref child) = daemon.child {
                let pid = child.id() as libc::pid_t;
                if pid > 1 {
                    // SAFETY: signaling a tracked daemon PID still held in `self.daemons`.
                    unsafe {
                        libc::kill(pid, libc::SIGTERM);
                    }
                }
            }
        }
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            self.reap_exited();
            let any_daemon = self
                .daemons
                .iter_mut()
                .any(|d| matches!(d.child.as_mut().map(|c| c.try_wait()), Some(Ok(None))));
            if self.instances.is_empty() && !any_daemon {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        for (_, mut inst) in std::mem::take(&mut self.instances) {
            if matches!(inst.child.try_wait(), Ok(None)) {
                let _ = inst.child.kill();
                let _ = inst.child.wait();
            }
        }
        for daemon in std::mem::take(&mut self.daemons).into_iter().rev() {
            if let Some(mut child) = daemon.child {
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

struct TerminalSpec {
    desktop_id: &'static str,
    bin: PathBuf,
    exec_flag: &'static [&'static str],
}

fn resolve_override_bin(prog: &str) -> Option<PathBuf> {
    let dir_os = env::var_os("DL_OVERRIDE_BIN_DIR")?;
    resolve_override_bin_in(Path::new(&dir_os), prog)
}

fn resolve_override_bin_in(dir: &Path, prog: &str) -> Option<PathBuf> {
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        return None;
    }
    let dir_meta = fs::symlink_metadata(dir).ok()?;
    if !dir_meta.is_dir() || (dir_meta.permissions().mode() & 0o002) != 0 {
        return None;
    }
    let base = Path::new(prog).file_name()?.to_str()?;
    if base.is_empty() || base == "." || base == ".." || base.contains('/') || base.contains('\0') {
        return None;
    }
    let candidate = dir.join(base);
    let meta = fs::symlink_metadata(&candidate).ok()?;
    let mode = meta.permissions().mode();
    if !meta.is_file() || (mode & 0o111) == 0 || (mode & 0o002) != 0 {
        return None;
    }
    Some(candidate)
}

fn find_terminal() -> Option<TerminalSpec> {
    let candidates: &[(&str, &str, &[&str])] = &[
        ("dl-terminal", "org.dl.terminal.desktop", &["-e"]),
        ("foot", "foot.desktop", &["-e"]),
        ("kitty", "kitty.desktop", &["--"]),
        ("alacritty", "Alacritty.desktop", &["-e"]),
        ("gnome-terminal", "org.gnome.Terminal.desktop", &["--"]),
        ("xterm", "xterm.desktop", &["-e"]),
    ];
    for &(bin_name, desktop_id, exec_flag) in candidates {
        if let Some(bin) = resolve_override_bin(bin_name).or_else(|| find_executable(bin_name)) {
            return Some(TerminalSpec {
                desktop_id,
                bin,
                exec_flag,
            });
        }
    }
    None
}

fn restart_backoff(attempt: u32) -> Duration {
    let shift = attempt.min(4);
    let secs = INITIAL_RESTART_BACKOFF_SECS
        .saturating_mul(1u64 << shift)
        .min(MAX_RESTART_BACKOFF_SECS);
    Duration::from_secs(secs)
}

fn spawn_daemon(spec: &DaemonRestartSpec) -> io::Result<Child> {
    if let Some(ref sock) = spec.remove_socket {
        let _ = fs::remove_file(sock);
    }
    let mut cmd = Command::new(&spec.bin);
    cmd.args(&spec.args).stdin(Stdio::null());
    if spec.silence_output {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    cmd.spawn()
}

fn wait_for_socket(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_bin_resolves_safe_executables_and_rejects_unsafe() {
        let dir = env::temp_dir().join(format!("dl_override_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

        let bin = dir.join("dl-settings");
        fs::write(&bin, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            resolve_override_bin_in(&dir, "/usr/bin/dl-settings"),
            Some(bin.clone())
        );
        assert_eq!(
            resolve_override_bin_in(&dir, "dl-settings"),
            Some(bin.clone())
        );
        assert_eq!(resolve_override_bin_in(&dir, "/usr/bin/missing"), None);

        // Non-executable rejected.
        let noexec = dir.join("dl-files");
        fs::write(&noexec, b"nope").unwrap();
        fs::set_permissions(&noexec, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(resolve_override_bin_in(&dir, "/usr/bin/dl-files"), None);

        // World-writable file rejected.
        let ww = dir.join("dl-monitor");
        fs::write(&ww, b"nope").unwrap();
        fs::set_permissions(&ww, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(resolve_override_bin_in(&dir, "/usr/bin/dl-monitor"), None);

        // Symlink rejected.
        let link = dir.join("dl-terminal");
        std::os::unix::fs::symlink(&bin, &link).unwrap();
        assert_eq!(resolve_override_bin_in(&dir, "/usr/bin/dl-terminal"), None);

        // World-writable dir rejected.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(resolve_override_bin_in(&dir, "/usr/bin/dl-settings"), None);

        // Relative dir rejected.
        assert_eq!(
            resolve_override_bin_in(Path::new("relative/dir"), "dl-settings"),
            None
        );

        let _ = fs::remove_dir_all(&dir);
    }

    fn test_supervisor(run_dir: &Path) -> Supervisor {
        Supervisor::new(SupervisorConfig {
            run_dir: run_dir.to_path_buf(),
            power_file: run_dir.join("power_action"),
            start_daemons: false,
            start_shell: false,
            shell_bin: None,
            app_dirs: Vec::new(),
        })
    }

    fn wait_for_child_exit(child: &mut Child) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("child did not exit before deadline");
    }

    #[test]
    fn restart_backoff_is_bounded_exponential() {
        assert_eq!(restart_backoff(0), Duration::from_secs(1));
        assert_eq!(restart_backoff(1), Duration::from_secs(2));
        assert_eq!(restart_backoff(2), Duration::from_secs(4));
        assert_eq!(restart_backoff(3), Duration::from_secs(8));
        assert_eq!(restart_backoff(4), Duration::from_secs(16));
        assert_eq!(restart_backoff(5), Duration::from_secs(16));
        assert_eq!(restart_backoff(u32::MAX), Duration::from_secs(16));
    }

    #[test]
    fn daemon_restart_enforces_backoff_and_max_restarts() {
        let dir = env::temp_dir().join(format!("dl_sup_restart_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("crash.sh");
        let log = dir.join("starts.log");
        fs::write(
            &script,
            format!("#!/bin/sh\necho x >> '{}'\nexit 1\n", log.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let spec = DaemonRestartSpec {
            bin: script,
            args: Vec::new(),
            silence_output: true,
            remove_socket: None,
        };
        let mut sup = test_supervisor(&dir);
        let child = spawn_daemon(&spec).unwrap();
        sup.daemons
            .push(TrackedDaemon::restartable("pipewire", child, spec));

        for attempt in 0..MAX_DAEMON_RESTARTS {
            wait_for_child_exit(sup.daemons[0].child.as_mut().unwrap());
            let before = Instant::now();
            sup.reap_exited();
            assert!(sup.daemons[0].child.is_none());
            assert_eq!(sup.daemons[0].restarts, attempt);
            let due = sup.daemons[0]
                .next_restart_at
                .expect("restart must be scheduled");
            let expected = restart_backoff(attempt);
            assert!(due >= before + expected);
            assert!(due <= before + expected + Duration::from_millis(500));

            // Non-blocking: calling reap_exited before due time does not respawn.
            sup.reap_exited();
            assert!(sup.daemons[0].child.is_none());
            assert_eq!(sup.daemons[0].restarts, attempt);

            // Simulate elapsed backoff and trigger restart.
            sup.daemons[0].next_restart_at = Some(Instant::now() - Duration::from_millis(1));
            sup.reap_exited();
            assert!(sup.daemons[0].child.is_some());
            assert_eq!(sup.daemons[0].restarts, attempt + 1);
            assert!(sup.daemons[0].next_restart_at.is_none());
        }

        // Next crash exceeds MAX_DAEMON_RESTARTS and disables restarts.
        wait_for_child_exit(sup.daemons[0].child.as_mut().unwrap());
        sup.reap_exited();
        assert!(sup.daemons[0].child.is_none());
        assert_eq!(sup.daemons[0].restarts, MAX_DAEMON_RESTARTS);
        assert!(sup.daemons[0].next_restart_at.is_none());

        let starts = fs::read_to_string(&log).unwrap().lines().count();
        assert_eq!(starts, (MAX_DAEMON_RESTARTS + 1) as usize);

        sup.shutdown_all();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn daemon_restart_stops_on_missing_binary() {
        let dir = env::temp_dir().join(format!("dl_sup_missing_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("gone.sh");
        fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let spec = DaemonRestartSpec {
            bin: script.clone(),
            args: Vec::new(),
            silence_output: true,
            remove_socket: None,
        };
        let mut sup = test_supervisor(&dir);
        let child = spawn_daemon(&spec).unwrap();
        sup.daemons
            .push(TrackedDaemon::restartable("wireplumber", child, spec));

        wait_for_child_exit(sup.daemons[0].child.as_mut().unwrap());
        fs::remove_file(&script).unwrap();

        sup.reap_exited();
        sup.daemons[0].next_restart_at = Some(Instant::now() - Duration::from_millis(1));
        sup.reap_exited();
        assert!(sup.daemons[0].child.is_none());
        assert_eq!(sup.daemons[0].restarts, MAX_DAEMON_RESTARTS);
        assert!(sup.daemons[0].next_restart_at.is_none());

        // Subsequent ticks do not re-arm restarts.
        sup.reap_exited();
        assert!(sup.daemons[0].child.is_none());
        assert!(sup.daemons[0].next_restart_at.is_none());

        sup.shutdown_all();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsupervised_daemon_is_not_restarted() {
        let dir = env::temp_dir().join(format!("dl_sup_unsup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut sup = test_supervisor(&dir);
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        sup.daemons
            .push(TrackedDaemon::unsupervised("dl-shell", child));

        wait_for_child_exit(sup.daemons[0].child.as_mut().unwrap());
        sup.reap_exited();
        assert_eq!(sup.daemons[0].restarts, 0);
        assert!(sup.daemons[0].next_restart_at.is_none());

        sup.shutdown_all();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_all_stops_restarts_and_reaps_daemon() {
        let dir = env::temp_dir().join(format!("dl_sup_shutdown_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let spec = DaemonRestartSpec {
            bin: PathBuf::from("/bin/sh"),
            args: vec![OsString::from("-c"), OsString::from("sleep 30")],
            silence_output: true,
            remove_socket: None,
        };
        let mut sup = test_supervisor(&dir);
        let child = spawn_daemon(&spec).unwrap();
        sup.daemons
            .push(TrackedDaemon::restartable("dbus-session", child, spec));

        sup.shutdown_all();
        assert!(sup.shutting_down);
        assert!(sup.daemons.is_empty());

        sup.reap_exited();
        assert!(sup.daemons.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
