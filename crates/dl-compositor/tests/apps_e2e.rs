//! Live multi-process Wayland E2E test launching real built-in `dl` app binaries
//! (`dl-files`, `dl-monitor`, `dl-settings`, `dl-terminal`) against `DlCompositorServer`.

use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dl_compositor::{DlCompositorServer, HostCommand, HostEvent};
use dl_core::{
    DisplayCapabilities, GraphicsCapabilities, InputCapabilities, Insets, IntegrationCapabilities,
    OutputInfo, PlatformCapabilities, Rotation, Size, SystemCapabilities,
};

fn find_app_bin(name: &str) -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    // Cargo places integration test binaries in `<target>/<profile>/deps/` or `build/.../out/`.
    let mut dir = exe.parent()?.to_path_buf();
    for _ in 0..6 {
        let release = dir.join("release").join(name);
        if release.is_file() {
            return Some(release);
        }
        let debug = dir.join("debug").join(name);
        if debug.is_file() {
            return Some(debug);
        }
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        dir = dir.parent()?.to_path_buf();
    }
    None
}

fn wait_for<F>(rx: &mpsc::Receiver<HostEvent>, mut pred: F, label: &str) -> HostEvent
where
    F: FnMut(&HostEvent) -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        let ev = rx
            .recv_timeout(rem)
            .unwrap_or_else(|_| panic!("timed out waiting for {label}"));
        if pred(&ev) {
            return ev;
        }
    }
}

#[test]
fn real_builtin_apps_map_commit_and_close_via_shell_button() {
    let bins = [
        ("dl-files", "org.dl.files", "Files"),
        ("dl-settings", "org.dl.settings", "Settings"),
        ("dl-monitor", "org.dl.monitor", "System Monitor"),
        ("dl-terminal", "org.dl.terminal", "Terminal"),
    ];
    let resolved: Vec<_> = bins
        .iter()
        .filter_map(|&(bin, app_id, title)| find_app_bin(bin).map(|p| (bin, p, app_id, title)))
        .collect();
    if resolved.len() != bins.len() {
        eprintln!(
            "skipping apps_e2e: built-in release/debug binaries not present ({}/{})",
            resolved.len(),
            bins.len()
        );
        return;
    }

    let run_dir = env::temp_dir().join(format!("dl_apps_e2e_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&run_dir);
    std::fs::create_dir_all(&run_dir).unwrap();
    let cfg_home = run_dir.join("cfg");
    std::fs::create_dir_all(&cfg_home).unwrap();

    let (ev_tx, ev_rx) = mpsc::channel();
    let ev_tx_cb = Arc::new(Mutex::new(ev_tx));
    let on_event = Arc::new(move |ev: HostEvent| {
        let _ = ev_tx_cb.lock().unwrap().send(ev);
    });

    let portrait = OutputInfo::from_logical(
        1,
        Size::new(412, 915),
        240,
        120_000,
        Rotation::Normal,
        Insets::new(42, 0, 24, 0),
    );
    let caps = PlatformCapabilities {
        graphics: GraphicsCapabilities::default(),
        display: DisplayCapabilities {
            rotation: true,
            multiple_outputs: true,
            refresh_rate_control: true,
            safe_area_insets: true,
        },
        input: InputCapabilities {
            touch: true,
            pointer: true,
            keyboard: true,
            stylus: false,
        },
        system: SystemCapabilities::default(),
        integration: IntegrationCapabilities {
            clipboard: true,
            ime: true,
            file_portal: false,
        },
    };

    let server =
        DlCompositorServer::new(&run_dir, "wayland-0", portrait, caps, Some(on_event)).unwrap();
    let handle = server.handle();
    let sock_path = handle.socket_path.clone();
    let server_thread = thread::spawn(move || server.run().unwrap());

    for (bin, path, expected_app_id, expected_title) in resolved {
        let mut child = Command::new(&path)
            .env("WAYLAND_DISPLAY", &sock_path)
            .env("XDG_CONFIG_HOME", &cfg_home)
            .env("HOME", &run_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("failed to spawn {bin}: {e}"));

        let mapped = match wait_for(
            &ev_rx,
            |e| matches!(e, HostEvent::WindowMapped(_)),
            &format!("{bin} map"),
        ) {
            HostEvent::WindowMapped(w) => w,
            _ => unreachable!(),
        };
        let updated = if mapped.app_id == expected_app_id
            && mapped.title.starts_with(expected_title)
        {
            mapped.clone()
        } else {
            match wait_for(
                &ev_rx,
                |e| matches!(e, HostEvent::WindowUpdated(w) if w.id == mapped.id && w.app_id == expected_app_id && w.title.starts_with(expected_title)),
                &format!("{bin} metadata ({expected_app_id}/{expected_title})"),
            ) {
                HostEvent::WindowUpdated(w) => w,
                _ => unreachable!(),
            }
        };
        let _ = wait_for(
            &ev_rx,
            |e| matches!(e, HostEvent::FrameCommitted { .. }),
            &format!("{bin} wl_shm commit"),
        );

        // Tap real shell titlebar Close button -> app exits cleanly.
        let close_x = updated.geometry.x as f64 + 22.0;
        let close_y = updated.geometry.y as f64 + 20.0;
        handle
            .send(HostCommand::TouchDown {
                slot: 0,
                x: close_x,
                y: close_y,
                time_ms: 100,
            })
            .unwrap();
        handle
            .send(HostCommand::TouchUp {
                slot: 0,
                time_ms: 110,
            })
            .unwrap();

        let _ = wait_for(
            &ev_rx,
            |e| matches!(e, HostEvent::WindowClosed(id) if *id == mapped.id),
            &format!("{bin} WindowClosed"),
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                panic!("{bin} did not exit after xdg_toplevel.close");
            }
            thread::sleep(Duration::from_millis(15));
        };
        assert!(
            status.success(),
            "{bin} exited with non-zero status: {status}"
        );
    }

    handle.shutdown();
    server_thread.join().unwrap();
    let _ = std::fs::remove_dir_all(&run_dir);
}
