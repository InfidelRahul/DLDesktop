// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native PTY lifecycle management built on `portable-pty`.

use std::collections::BTreeMap;
use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};

use crate::config::{dedup_path_prepend, ProfileConfig};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    Running,
    Exited(i32),
}

pub struct PtySession {
    master: Box<dyn MasterPty + Send>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    child: Mutex<Option<Box<dyn Child + Send + Sync>>>,
    reader_thread: Option<JoinHandle<()>>,
    pub child_pid: Option<u32>,
    pub shell_name: String,
    pub state: Arc<Mutex<SessionState>>,
}

impl PtySession {
    pub fn spawn_profile<F>(
        profile: &ProfileConfig,
        cols: u16,
        rows: u16,
        on_bytes: F,
    ) -> Result<Self, String>
    where
        F: FnMut(&[u8]) + Send + 'static,
    {
        let shell_path = profile.resolved_shell();
        let args = profile.resolved_args(&shell_path);
        let cwd = profile.resolved_cwd();
        Self::spawn_command(
            &shell_path,
            &args,
            Some(&cwd),
            &profile.env,
            cols,
            rows,
            on_bytes,
        )
    }

    pub fn spawn_command<F>(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
        extra_env: &BTreeMap<String, String>,
        cols: u16,
        rows: u16,
        mut on_bytes: F,
    ) -> Result<Self, String>
    where
        F: FnMut(&[u8]) + Send + 'static,
    {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(4),
                cols: cols.max(10),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("openpty failed: {e}"))?;

        let mut cmd = CommandBuilder::new(program);
        for arg in args {
            cmd.arg(arg);
        }
        if let Some(dir) = cwd.filter(|d| d.is_dir()) {
            cmd.cwd(dir);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "dl-terminal");

        let mut path_val = env::var("PATH").unwrap_or_else(|_| {
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into()
        });
        if let Ok(home) = env::var("HOME") {
            let cargo_bin = PathBuf::from(home).join(".cargo/bin");
            if cargo_bin.is_dir() {
                path_val = dedup_path_prepend(&path_val, &cargo_bin.to_string_lossy());
            }
        }
        cmd.env("PATH", path_val);

        for (k, v) in extra_env {
            cmd.env(k, v);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("spawn {program} failed: {e}"))?;
        let child_pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("clone pty reader failed: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("take pty writer failed: {e}"))?;
        drop(pair.slave);

        let shell_name = Path::new(program)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sh")
            .to_owned();

        let state = Arc::new(Mutex::new(SessionState::Running));
        let reader_thread = thread::Builder::new()
            .name(format!("dl-pty-{}", child_pid.unwrap_or(0)))
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => on_bytes(&buf[..n]),
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| format!("spawn pty reader failed: {e}"))?;

        Ok(Self {
            master: pair.master,
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
            child: Mutex::new(Some(child)),
            reader_thread: Some(reader_thread),
            child_pid,
            shell_name,
            state,
        })
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.resize(PtySize {
            rows: rows.max(4),
            cols: cols.max(10),
            pixel_width: 0,
            pixel_height: 0,
        });
    }

    pub fn write_bytes(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_all(data);
            let _ = w.flush();
        }
    }

    pub fn poll_status(&self) -> SessionState {
        if let Ok(mut child_guard) = self.child.lock() {
            if let Some(child) = child_guard.as_mut() {
                if let Ok(Some(exit)) = child.try_wait() {
                    let code = exit.exit_code() as i32;
                    if let Ok(mut st) = self.state.lock() {
                        *st = SessionState::Exited(code);
                    }
                    *child_guard = None;
                }
            }
        }
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or(SessionState::Running)
    }

    pub fn is_running(&self) -> bool {
        matches!(self.poll_status(), SessionState::Running)
    }

    /// Reads `/proc/<pid>/cwd` on Linux hosts as a fallback when shells do not emit OSC 7.
    pub fn probe_cwd(&self) -> Option<String> {
        let pid = self.child_pid?;
        let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
        Some(path.to_string_lossy().into_owned())
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        if let Ok(mut killer) = self.killer.lock() {
            let _ = killer.kill();
        }
        let deadline = Instant::now() + Duration::from_millis(200);
        if let Ok(mut child_guard) = self.child.lock() {
            if let Some(mut child) = child_guard.take() {
                while Instant::now() < deadline {
                    if let Ok(Some(_)) = child.try_wait() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                let _ = child.wait();
            }
        }
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
    }
}
