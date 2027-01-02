//! `dl-launcher.sock` Unix-domain socket server speaking `dl-ipc` v4 with
//! `0600` socket permissions and `SO_PEERCRED` same-UID verification.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use dl_ipc::{read_frame, write_frame, IpcError, Message};

use crate::supervisor::{Supervisor, SupervisorConfig};

const MAX_CONCURRENT_CLIENTS: usize = 16;

pub struct SessionServer {
    socket_path: PathBuf,
    listener: UnixListener,
    supervisor: Arc<Mutex<Supervisor>>,
    stop: Arc<AtomicBool>,
    active_clients: Arc<AtomicUsize>,
}

impl SessionServer {
    pub fn bind(socket_path: PathBuf, cfg: SupervisorConfig) -> io::Result<Self> {
        Self::bind_with_stop(socket_path, cfg, Arc::new(AtomicBool::new(false)))
    }

    pub fn bind_with_stop(
        socket_path: PathBuf,
        cfg: SupervisorConfig,
        stop: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        if let Some(parent) = socket_path.parent() {
            if !parent.exists() {
                fs::create_dir_all(parent)?;
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
            }
        }
        if socket_path.exists() {
            let _ = fs::remove_file(&socket_path);
        }
        let listener = UnixListener::bind(&socket_path)?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
        let mut sup = Supervisor::new(cfg);
        sup.start_session_daemons();
        Ok(Self {
            socket_path,
            listener,
            supervisor: Arc::new(Mutex::new(sup)),
            stop,
            active_clients: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    pub fn socket_path(&self) -> &PathBuf {
        &self.socket_path
    }

    pub fn run(&self) -> io::Result<()> {
        let fd = self.listener.as_raw_fd();
        let mut workers = Vec::new();
        while !self.stop.load(Ordering::Acquire) {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: valid listener fd and single stack-allocated `pollfd`.
            let rc = unsafe { libc::poll(&mut pfd, 1, 200) };
            if rc < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if rc == 0 {
                if let Ok(mut sup) = self.supervisor.lock() {
                    sup.reap_exited();
                    if sup.power_requested().is_some() {
                        self.stop.store(true, Ordering::Release);
                    }
                }
                workers.retain(|h: &thread::JoinHandle<()>| !h.is_finished());
                continue;
            }
            if (pfd.revents & libc::POLLIN) != 0 {
                let (stream, _) = match self.listener.accept() {
                    Ok(pair) => pair,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                if self.active_clients.load(Ordering::Acquire) >= MAX_CONCURRENT_CLIENTS {
                    let _ = write_frame(
                        &mut &stream,
                        &Message::Error {
                            code: 503,
                            message: "too many concurrent clients".into(),
                        },
                    );
                    continue;
                }
                let sup = Arc::clone(&self.supervisor);
                let stop = Arc::clone(&self.stop);
                let active = Arc::clone(&self.active_clients);
                active.fetch_add(1, Ordering::AcqRel);
                workers.push(thread::spawn(move || {
                    handle_client(stream, &sup, &stop);
                    active.fetch_sub(1, Ordering::AcqRel);
                }));
            }
        }
        for w in workers {
            let _ = w.join();
        }
        if let Ok(mut sup) = self.supervisor.lock() {
            sup.shutdown_all();
        }
        let _ = fs::remove_file(&self.socket_path);
        Ok(())
    }
}

impl Drop for SessionServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn verify_peer_same_uid(stream: &UnixStream) -> io::Result<bool> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` match `SO_PEERCRED`'s `struct ucred` output contract on Linux.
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
    // SAFETY: `geteuid()` and `getuid()` are always safe POSIX queries.
    let euid = unsafe { libc::geteuid() };
    let uid = unsafe { libc::getuid() };
    Ok(cred.uid == euid || cred.uid == uid)
}

fn handle_client(
    mut stream: UnixStream,
    supervisor: &Arc<Mutex<Supervisor>>,
    stop: &Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    match verify_peer_same_uid(&stream) {
        Ok(true) => {}
        Ok(false) => {
            let _ = write_frame(
                &mut stream,
                &Message::Error {
                    code: 403,
                    message: "peer uid mismatch".into(),
                },
            );
            return;
        }
        Err(err) => {
            let _ = write_frame(
                &mut stream,
                &Message::Error {
                    code: 403,
                    message: format!("peer credential check failed: {err}"),
                },
            );
            return;
        }
    }

    while !stop.load(Ordering::Acquire) {
        let req = match read_frame(&mut stream) {
            Ok(m) => m,
            Err(IpcError::Io(
                io::ErrorKind::UnexpectedEof
                | io::ErrorKind::TimedOut
                | io::ErrorKind::WouldBlock
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::BrokenPipe,
            )) => {
                break;
            }
            Err(err) => {
                let _ = write_frame(
                    &mut stream,
                    &Message::Error {
                        code: 400,
                        message: format!("protocol error: {err:?}"),
                    },
                );
                break;
            }
        };

        let resp = dispatch_request(req, supervisor, stop);
        if write_frame(&mut stream, &resp).is_err() {
            break;
        }
    }
}

fn dispatch_request(
    req: Message,
    supervisor: &Arc<Mutex<Supervisor>>,
    stop: &Arc<AtomicBool>,
) -> Message {
    match req {
        Message::Ping => Message::Pong,
        Message::ListApps => match supervisor.lock() {
            Ok(mut sup) => Message::AppsList {
                apps: sup.list_apps(),
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::LaunchApp { desktop_id, args } => match supervisor.lock() {
            Ok(mut sup) => match sup.launch_app(&desktop_id, &args) {
                Ok(inst) => Message::LaunchResult {
                    instance_id: inst.instance_id,
                    pid: inst.pid,
                },
                Err((code, message)) => Message::Error { code, message },
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::OpenPath { path } => match supervisor.lock() {
            Ok(mut sup) => match sup.open_path(&path) {
                Ok(()) => Message::Ok,
                Err((code, message)) => Message::Error { code, message },
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::RunInTerminal { command } => match supervisor.lock() {
            Ok(mut sup) => match sup.run_in_terminal(&command) {
                Ok(inst) => Message::LaunchResult {
                    instance_id: inst.instance_id,
                    pid: inst.pid,
                },
                Err((code, message)) => Message::Error { code, message },
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::ListInstances => match supervisor.lock() {
            Ok(mut sup) => Message::InstancesList {
                instances: sup.list_instances(),
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::TerminateInstance { instance_id } => match supervisor.lock() {
            Ok(mut sup) => match sup.terminate_instance(instance_id) {
                Ok(()) => Message::Ok,
                Err((code, message)) => Message::Error { code, message },
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::RequestPower { action } => match supervisor.lock() {
            Ok(mut sup) => match sup.request_power(action) {
                Ok(()) => {
                    stop.store(true, Ordering::Release);
                    Message::Ok
                }
                Err((code, message)) => Message::Error { code, message },
            },
            Err(_) => Message::Error {
                code: 500,
                message: "supervisor lock poisoned".into(),
            },
        },
        Message::GetAppearance => read_appearance_config(),
        Message::GetAppearanceExt => read_appearance_ext_config(),
        _ => Message::Error {
            code: 405,
            message: "unsupported request".into(),
        },
    }
}

fn auto_is_dark_local() -> bool {
    // SAFETY: `time` and `localtime_r` operate on stack storage.
    unsafe {
        let now = libc::time(core::ptr::null_mut());
        let mut tm = core::mem::zeroed::<libc::tm>();
        if !libc::localtime_r(&now, &mut tm).is_null() {
            let h = tm.tm_hour;
            return !(6..19).contains(&h);
        }
    }
    true
}

fn read_appearance_config() -> Message {
    let mut theme_dark = true;
    let mut ui_style_mobile = false;
    let mut reduced_motion = false;
    let mut high_contrast = false;
    let mut dock_auto_hide = false;
    let mut blur_enabled = true;
    let mut accent: u8 = 0;
    let mut glass_opacity_pct: u8 = 20;
    let mut glass_blur_pct: u8 = 30;
    let mut dock_position: u8 = 0;
    let mut wallpaper_id: u8 = 0;
    let mut resolution_preset: u8 = 0;
    let mut scale_override: u8 = 0;

    let path = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("dl/appearance.toml"))
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config/dl/appearance.toml"))
        });

    if let Some(p) = path {
        if let Ok(text) = fs::read_to_string(p) {
            for raw in text.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                let key = k.trim();
                let val = v.trim().trim_matches('"');
                match key {
                    "theme" => {
                        theme_dark = if val.eq_ignore_ascii_case("light") {
                            false
                        } else if val.eq_ignore_ascii_case("auto") {
                            auto_is_dark_local()
                        } else {
                            true
                        };
                    }
                    "ui_style" => ui_style_mobile = val.eq_ignore_ascii_case("mobile"),
                    "reduced_motion" => reduced_motion = val.eq_ignore_ascii_case("true"),
                    "high_contrast" => high_contrast = val.eq_ignore_ascii_case("true"),
                    "dock_auto_hide" => dock_auto_hide = val.eq_ignore_ascii_case("true"),
                    "blur_enabled" => blur_enabled = !val.eq_ignore_ascii_case("false"),
                    "glass_opacity_pct" => {
                        if let Ok(v) = val.parse::<u8>() {
                            glass_opacity_pct = v.min(100);
                        }
                    }
                    "glass_blur_pct" => {
                        if let Ok(v) = val.parse::<u8>() {
                            glass_blur_pct = v.min(100);
                        }
                    }
                    "dock_position" => {
                        dock_position = match val.to_ascii_lowercase().as_str() {
                            "left" => 1,
                            "right" => 2,
                            _ => 0,
                        };
                    }
                    "wallpaper_id" => {
                        if let Ok(v) = val.parse::<u8>() {
                            wallpaper_id = v.min(3);
                        }
                    }
                    "resolution_preset" => {
                        if let Ok(v) = val.parse::<u8>() {
                            // Matches `dl_core::DisplayPreset::MAX_ID` (0..=9).
                            resolution_preset = v.min(9);
                        }
                    }
                    "scale_override" => {
                        if let Ok(v) = val.parse::<u8>() {
                            // Matches `dl_core::DisplayScaleOverride::MAX_ID` (0..=7).
                            scale_override = v.min(7);
                        }
                    }
                    "accent" => {
                        accent = match val.to_ascii_lowercase().as_str() {
                            "purple" => 1,
                            "pink" => 2,
                            "coral" | "red" => 3,
                            "orange" => 4,
                            "amber" | "yellow" => 5,
                            "green" => 6,
                            "teal" | "cyan" => 7,
                            _ => 0,
                        };
                    }
                    _ => {}
                }
            }
        }
    }

    Message::AppearanceState {
        theme_dark,
        ui_style_mobile,
        reduced_motion,
        high_contrast,
        dock_auto_hide,
        blur_enabled,
        accent,
        glass_opacity_pct,
        glass_blur_pct,
        dock_position,
        wallpaper_id,
        resolution_preset,
        scale_override,
    }
}

fn read_appearance_ext_config() -> Message {
    let mut window_animations = true;
    let mut dock_animations = true;
    let mut blur_behind_panels = true;
    let mut dock_magnification = false;
    let mut dock_running_indicators = true;
    let mut focus_follows_pointer = false;
    let mut dnd_enabled = false;
    let mut font_family: u8 = 0;
    let mut text_size_px: u8 = 14;
    let mut ui_density: u8 = 1;
    let mut dock_size_px: u8 = 52;
    let mut workspace_count: u8 = 4;
    let mut titlebar_buttons_side: u8 = 0;
    let mut custom_wallpaper_path = String::new();

    let path = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("dl/appearance.toml"))
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config/dl/appearance.toml"))
        });

    if let Some(p) = path {
        if let Ok(text) = fs::read_to_string(p) {
            for raw in text.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                let key = k.trim();
                let val = v.trim().trim_matches('"');
                match key {
                    "window_animations" => window_animations = !val.eq_ignore_ascii_case("false"),
                    "dock_animations" => dock_animations = !val.eq_ignore_ascii_case("false"),
                    "blur_behind_panels" => blur_behind_panels = !val.eq_ignore_ascii_case("false"),
                    "dock_magnification" => dock_magnification = val.eq_ignore_ascii_case("true"),
                    "dock_running_indicators" => {
                        dock_running_indicators = !val.eq_ignore_ascii_case("false")
                    }
                    "focus_follows_pointer" => {
                        focus_follows_pointer = val.eq_ignore_ascii_case("true")
                    }
                    "dnd_enabled" => dnd_enabled = val.eq_ignore_ascii_case("true"),
                    "font_family" => {
                        font_family = match val.to_ascii_lowercase().as_str() {
                            "jetbrains-mono" | "jetbrains mono" => 1,
                            "system-sans" | "system sans" => 2,
                            _ => 0,
                        };
                    }
                    "text_size_px" => {
                        if let Ok(v) = val.parse::<u8>() {
                            text_size_px = v.clamp(11, 18);
                        }
                    }
                    "ui_density" => {
                        ui_density = match val.to_ascii_lowercase().as_str() {
                            "compact" => 0,
                            "spacious" => 2,
                            _ => 1,
                        };
                    }
                    "dock_size_px" => {
                        if let Ok(v) = val.parse::<u8>() {
                            dock_size_px = v.clamp(36, 72);
                        }
                    }
                    "workspace_count" => {
                        if let Ok(v) = val.parse::<u8>() {
                            workspace_count = v.clamp(1, 8);
                        }
                    }
                    "titlebar_buttons_side" => {
                        titlebar_buttons_side = u8::from(val.eq_ignore_ascii_case("right"));
                    }
                    "custom_wallpaper_path" if val.len() <= 1024 => {
                        custom_wallpaper_path = val.to_owned();
                    }
                    _ => {}
                }
            }
        }
    }

    Message::AppearanceExtState {
        window_animations,
        dock_animations,
        blur_behind_panels,
        dock_magnification,
        dock_running_indicators,
        focus_follows_pointer,
        dnd_enabled,
        font_family,
        text_size_px,
        ui_density,
        dock_size_px,
        workspace_count,
        titlebar_buttons_side,
        custom_wallpaper_path,
    }
}
