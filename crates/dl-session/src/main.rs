//! Pure-Rust guest session daemon for DroidLinux Desktop.
//!
//! Binds `<run-dir>/dl-launcher.sock`, serves `dl-ipc` v1 with same-UID
//! verification, optionally supervises `dbus-daemon`, `pipewire`/`wireplumber`,
//! and `dl-shell`, and shuts down cleanly on `SIGTERM`, `SIGINT`, or `RequestPower`.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use dl_session::desktop_entry::default_app_dirs;
use dl_session::server::SessionServer;
use dl_session::supervisor::SupervisorConfig;

static SIGNAL_STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_sig: libc::c_int) {
    SIGNAL_STOP.store(true, Ordering::Release);
}

fn install_signal_handlers() {
    // SAFETY: `on_signal` only performs an atomic store (async-signal-safe).
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

fn parse_args() -> Result<(PathBuf, SupervisorConfig), String> {
    let mut run_dir = env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(|v| PathBuf::from(v).join("dl"))
        .unwrap_or_else(|| PathBuf::from("/tmp/dl-runtime"));
    let mut socket_path: Option<PathBuf> = None;
    let mut power_file: Option<PathBuf> = None;
    let mut start_daemons = true;
    let mut start_shell = true;
    let mut shell_bin: Option<PathBuf> = None;
    let mut app_dirs = Vec::new();

    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--run-dir" => run_dir = PathBuf::from(args.next().ok_or("missing --run-dir value")?),
            "--socket" => {
                socket_path = Some(PathBuf::from(args.next().ok_or("missing --socket value")?))
            }
            "--power-file" => {
                power_file = Some(PathBuf::from(
                    args.next().ok_or("missing --power-file value")?,
                ))
            }
            "--shell-bin" => {
                shell_bin = Some(PathBuf::from(
                    args.next().ok_or("missing --shell-bin value")?,
                ))
            }
            "--app-dir" => {
                app_dirs.push(PathBuf::from(args.next().ok_or("missing --app-dir value")?))
            }
            "--no-daemons" => start_daemons = false,
            "--no-shell" => start_shell = false,
            "--help" | "-h" => {
                return Err("usage: dl-session [--run-dir DIR] [--socket PATH] [--power-file PATH] [--app-dir DIR]... [--shell-bin PATH] [--no-daemons] [--no-shell]".into());
            }
            other => return Err(format!("unknown flag: {other}")),
        }
    }

    let socket = socket_path.unwrap_or_else(|| run_dir.join("dl-launcher.sock"));
    let power = power_file.unwrap_or_else(|| run_dir.join("power_action"));
    if app_dirs.is_empty() {
        app_dirs = default_app_dirs();
    }
    Ok((
        socket,
        SupervisorConfig {
            run_dir,
            power_file: power,
            start_daemons,
            start_shell,
            shell_bin,
            app_dirs,
        },
    ))
}

fn main() -> ExitCode {
    let (socket_path, cfg) = match parse_args() {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("[session] {msg}");
            return ExitCode::from(2);
        }
    };
    install_signal_handlers();

    let stop = Arc::new(AtomicBool::new(false));
    let server = match SessionServer::bind_with_stop(socket_path.clone(), cfg, Arc::clone(&stop)) {
        Ok(s) => s,
        Err(err) => {
            eprintln!(
                "[session] ERROR: failed to bind {}: {err}",
                socket_path.display()
            );
            return ExitCode::FAILURE;
        }
    };

    let watch_stop = Arc::clone(&stop);
    let watcher = std::thread::spawn(move || {
        while !watch_stop.load(Ordering::Acquire) {
            if SIGNAL_STOP.load(Ordering::Acquire) {
                watch_stop.store(true, Ordering::Release);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });

    eprintln!("[session] dl-session ready at {}", socket_path.display());
    let res = server.run();
    stop.store(true, Ordering::Release);
    let _ = watcher.join();

    if let Err(err) = res {
        eprintln!("[session] ERROR: server loop failed: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
