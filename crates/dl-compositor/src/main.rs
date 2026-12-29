// SPDX-License-Identifier: MIT OR Apache-2.0
//! Standalone Linux Wayland compositor entrypoint (`dl-compositor`).
//!
//! Probes standard non-privileged Linux facilities via `dl-platform-linux`,
//! binds a `SO_PEERCRED`-verified Wayland socket under `$XDG_RUNTIME_DIR/dl`,
//! and runs `DlCompositorServer` with clean `SIGINT`/`SIGTERM` shutdown.
//!
//! Note: bare-metal DRM/KMS page-flipping, GBM scanout, and `libinput`/`seatd`
//! exclusive device acquisition require physical Linux DRM hardware validation.

use std::env;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicI32, Ordering};
use std::thread;

use dl_compositor::{DlCompositorServer, HostEvent};
use dl_core::{DisplayPreset, DisplayScaleOverride, Insets, Rotation};
use dl_platform_linux::LinuxHostProbe;

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
static SIG_PIPE_WR: AtomicI32 = AtomicI32::new(-1);

extern "C" {
    fn pipe(fds: *mut i32) -> i32;
    fn read(fd: i32, buf: *mut core::ffi::c_void, count: usize) -> isize;
    fn write(fd: i32, buf: *const core::ffi::c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    fn geteuid() -> u32;
}

extern "C" fn handle_termination_signal(_signum: i32) {
    let fd = SIG_PIPE_WR.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte: u8 = 1;
        unsafe {
            let _ = write(fd, (&byte as *const u8).cast(), 1);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CliConfig {
    run_dir: PathBuf,
    socket: String,
    width: u32,
    height: u32,
    refresh_hz: u32,
    native_tty: bool,
    print_caps: bool,
    show_help: bool,
}

fn default_run_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dl");
        }
    }
    let uid = unsafe { geteuid() };
    PathBuf::from(format!("/tmp/dl-{uid}"))
}

fn parse_args<I>(args: I) -> Result<CliConfig, String>
where
    I: IntoIterator<Item = String>,
{
    let mut cfg = CliConfig {
        run_dir: default_run_dir(),
        socket: String::from("wayland-0"),
        width: 1280,
        height: 720,
        refresh_hz: 60,
        native_tty: false,
        print_caps: false,
        show_help: false,
    };

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--help" | "-h" => cfg.show_help = true,
            "--print-caps" => cfg.print_caps = true,
            "--native-tty" => cfg.native_tty = true,
            "--run-dir" => {
                let val = iter.next().ok_or("missing value for --run-dir")?;
                cfg.run_dir = PathBuf::from(val);
            }
            "--socket" => {
                let val = iter.next().ok_or("missing value for --socket")?;
                if val.is_empty() || val.contains('/') {
                    return Err(format!("invalid socket name: {val}"));
                }
                cfg.socket = val;
            }
            "--width" => {
                let val = iter.next().ok_or("missing value for --width")?;
                cfg.width = val.parse().map_err(|_| format!("invalid --width: {val}"))?;
            }
            "--height" => {
                let val = iter.next().ok_or("missing value for --height")?;
                cfg.height = val
                    .parse()
                    .map_err(|_| format!("invalid --height: {val}"))?;
            }
            "--refresh-hz" => {
                let val = iter.next().ok_or("missing value for --refresh-hz")?;
                cfg.refresh_hz = val
                    .parse()
                    .map_err(|_| format!("invalid --refresh-hz: {val}"))?;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    if !cfg.show_help && !cfg.print_caps {
        if cfg.width < 320 || cfg.height < 240 || cfg.width > 16384 || cfg.height > 16384 {
            return Err(format!(
                "unsupported dimensions: {}x{}",
                cfg.width, cfg.height
            ));
        }
        if cfg.refresh_hz == 0 || cfg.refresh_hz > 1000 {
            return Err(format!("unsupported refresh rate: {} Hz", cfg.refresh_hz));
        }
    }
    Ok(cfg)
}

fn print_usage() {
    println!(
        "dl-compositor — DLDesktop standalone Wayland compositor\n\
         \n\
         Usage:\n\
         \x20 dl-compositor [OPTIONS]\n\
         \n\
         Options:\n\
         \x20 --run-dir <path>     Runtime socket directory (default: $XDG_RUNTIME_DIR/dl)\n\
         \x20 --socket <name>      Wayland socket name (default: wayland-0)\n\
         \x20 --width <px>         Initial physical width (default: 1280)\n\
         \x20 --height <px>        Initial physical height (default: 720)\n\
         \x20 --refresh-hz <hz>    Initial refresh rate in Hz (default: 60)\n\
         \x20 --native-tty         Run bare-metal libseat/udev/DRM/GBM/libinput/Xwayland backend\n\
         \x20 --print-caps         Print probed Linux host capabilities and exit\n\
         \x20 -h, --help           Show this help message"
    );
}

fn print_probe_summary(probe: &LinuxHostProbe) {
    let caps = probe.to_capabilities();
    let backend = if cfg!(feature = "native-linux") {
        "native-linux (libseat/udev/DRM/GBM/libinput/Xwayland + HorizonBlurPipeline)"
    } else if cfg!(feature = "linux-egl") {
        "linux-egl (Smithay GLES + HorizonBlurPipeline)"
    } else {
        "headless-no-egl"
    };
    println!("dl-compositor backend={backend}");
    println!(
        "probe drm_cards={} input_devices={} seat_mgr={} xwayland={} pipewire={} network_manager={} bluez={} battery={} xdg_portal={} polkit={}",
        probe.drm_cards.len(),
        probe.has_input_devices,
        probe.has_seat_mgr,
        probe.has_xwayland,
        probe.has_pipewire,
        probe.has_network_manager,
        probe.has_bluez,
        probe.has_battery,
        probe.has_xdg_portal,
        probe.has_polkit,
    );
    println!(
        "caps hw_accel={} dmabuf_import={} explicit_sync={} blur_supported={} multi_output={} touch={} audio={}",
        caps.graphics.hardware_acceleration,
        caps.graphics.dmabuf_import,
        caps.graphics.explicit_sync,
        caps.graphics.blur_supported,
        caps.display.multiple_outputs,
        caps.input.touch,
        caps.system.audio,
    );
    println!(
        "note: bare-metal DRM/KMS page-flipping, GBM scanout, and libinput/seatd device acquisition require hardware validation"
    );
}

fn install_signal_watcher(handle: dl_compositor::CompositorHandle) -> Result<(), String> {
    let mut fds = [0i32; 2];
    if unsafe { pipe(fds.as_mut_ptr()) } != 0 {
        return Err("failed to create signal self-pipe".into());
    }
    let read_fd = fds[0];
    let write_fd = fds[1];
    SIG_PIPE_WR.store(write_fd, Ordering::Release);
    unsafe {
        signal(SIGINT, handle_termination_signal);
        signal(SIGTERM, handle_termination_signal);
    }
    thread::Builder::new()
        .name("dl-sigwatch".into())
        .spawn(move || {
            let mut byte = [0u8; 1];
            let n = unsafe { read(read_fd, byte.as_mut_ptr().cast(), 1) };
            if n > 0 {
                handle.shutdown();
            }
            SIG_PIPE_WR.store(-1, Ordering::Release);
            unsafe {
                close(read_fd);
                close(write_fd);
            }
        })
        .map(|_| ())
        .map_err(|e| format!("failed to spawn signal watcher: {e}"))
}

fn main() {
    let cfg = match parse_args(env::args().skip(1)) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("dl-compositor: {err}");
            process::exit(2);
        }
    };
    if cfg.show_help {
        print_usage();
        return;
    }

    let probe = LinuxHostProbe::detect();
    print_probe_summary(&probe);
    if cfg.print_caps {
        return;
    }

    if cfg.native_tty {
        #[cfg(feature = "native-linux")]
        {
            if let Err(err) = dl_compositor::native_linux::run_native_tty(&cfg.run_dir, &cfg.socket)
            {
                eprintln!("dl-compositor(native): {err}");
                process::exit(1);
            }
            return;
        }
        #[cfg(not(feature = "native-linux"))]
        {
            eprintln!(
                "dl-compositor: --native-tty requires compiling with --features native-linux"
            );
            process::exit(2);
        }
    }

    let caps = probe.to_capabilities();
    let output_info = DisplayPreset::Standard720.output_info(
        1,
        cfg.width,
        cfg.height,
        DisplayScaleOverride::Auto,
        cfg.refresh_hz.saturating_mul(1000),
        Rotation::Normal,
        Insets::zero(),
    );

    let server = match DlCompositorServer::new(
        &cfg.run_dir,
        &cfg.socket,
        output_info,
        caps,
        Some(std::sync::Arc::new(|ev: HostEvent| match ev {
            HostEvent::ClientConnected { total } => {
                eprintln!("dl-compositor: client connected (total={total})");
            }
            HostEvent::GpuCapsReported {
                dmabuf_import,
                dmabuf_modifiers,
                external_gpu_interop,
                explicit_sync,
                format_count,
            } => {
                eprintln!(
                    "dl-compositor: gpu dmabuf_import={dmabuf_import} modifiers={dmabuf_modifiers} external_interop={external_gpu_interop} explicit_sync={explicit_sync} formats={format_count}"
                );
            }
            HostEvent::Error(msg) => eprintln!("dl-compositor: error: {msg}"),
            HostEvent::Stopped => eprintln!("dl-compositor: stopped cleanly"),
            _ => {}
        })),
    ) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("dl-compositor: startup failed: {err}");
            process::exit(1);
        }
    };

    let handle = server.handle();
    if let Err(err) = install_signal_watcher(handle.clone()) {
        eprintln!("dl-compositor: warning: {err}");
    }
    eprintln!(
        "dl-compositor: listening at {} ({}x{}@{}Hz, logical {}x{} scale_120={})",
        handle.socket_path.display(),
        output_info.physical_size.width,
        output_info.physical_size.height,
        cfg.refresh_hz,
        output_info.logical_size.width,
        output_info.logical_size.height,
        output_info.scale_120,
    );

    if let Err(err) = server.run() {
        eprintln!("dl-compositor: exited with error: {err}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_invalid_cli_args() {
        let cfg = parse_args(
            [
                "--run-dir",
                "/tmp/test-dl",
                "--socket",
                "wl-1",
                "--width",
                "2376",
                "--height",
                "1080",
                "--refresh-hz",
                "120",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert_eq!(cfg.run_dir, PathBuf::from("/tmp/test-dl"));
        assert_eq!(cfg.socket, "wl-1");
        assert_eq!((cfg.width, cfg.height, cfg.refresh_hz), (2376, 1080, 120));

        assert!(parse_args(["--socket", "bad/name"].into_iter().map(String::from)).is_err());
        assert!(parse_args(["--width", "100"].into_iter().map(String::from)).is_err());
        assert!(parse_args(["--unknown"].into_iter().map(String::from)).is_err());
    }
}
