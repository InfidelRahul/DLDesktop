use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dl_ipc::{read_frame, write_frame, Message, PowerAction};
use dl_session::server::SessionServer;
use dl_session::supervisor::SupervisorConfig;

fn unique_tmp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = env::temp_dir().join(format!("dl-session-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn serves_list_launch_terminate_and_power_over_unix_socket() {
    let root = unique_tmp_dir("integ");
    let run_dir = root.join("run");
    let app_dir = root.join("applications");
    fs::create_dir_all(&app_dir).unwrap();

    let sleep_bin = if std::path::Path::new("/system/bin/sleep").exists() {
        "/system/bin/sleep"
    } else if std::path::Path::new("/bin/sleep").exists() {
        "/bin/sleep"
    } else {
        "/usr/bin/sleep"
    };
    fs::write(
        app_dir.join("org.dl.sleeper.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Sleeper\nComment=Test app\nExec={sleep_bin} 30\nCategories=Utility;\n"
        ),
    )
    .unwrap();

    let sock_path = run_dir.join("dl-launcher.sock");
    let power_file = run_dir.join("power_action");
    let server = SessionServer::bind(
        sock_path.clone(),
        SupervisorConfig {
            run_dir: run_dir.clone(),
            power_file: power_file.clone(),
            start_daemons: false,
            start_shell: false,
            shell_bin: None,
            app_dirs: vec![app_dir],
        },
    )
    .unwrap();
    let mode = fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "dl-launcher.sock must be 0600");

    let stop = server.stop_flag();
    let handle = thread::spawn(move || server.run().unwrap());

    let mut client = UnixStream::connect(&sock_path).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();

    write_frame(&mut client, &Message::Ping).unwrap();
    assert_eq!(read_frame(&mut client).unwrap(), Message::Pong);

    write_frame(&mut client, &Message::ListApps).unwrap();
    match read_frame(&mut client).unwrap() {
        Message::AppsList { apps } => {
            assert_eq!(apps.len(), 1);
            assert_eq!(apps[0].desktop_id, "org.dl.sleeper.desktop");
            assert_eq!(apps[0].name, "Sleeper");
        }
        other => panic!("unexpected response: {other:?}"),
    }

    // Traversal must be rejected cleanly.
    write_frame(
        &mut client,
        &Message::LaunchApp {
            desktop_id: "../evil.desktop".into(),
            args: vec![],
        },
    )
    .unwrap();
    assert!(matches!(
        read_frame(&mut client).unwrap(),
        Message::Error { code: 400, .. }
    ));

    write_frame(
        &mut client,
        &Message::LaunchApp {
            desktop_id: "org.dl.sleeper.desktop".into(),
            args: vec![],
        },
    )
    .unwrap();
    let instance_id = match read_frame(&mut client).unwrap() {
        Message::LaunchResult { instance_id, pid } => {
            assert!(pid > 0);
            instance_id
        }
        other => panic!("unexpected launch response: {other:?}"),
    };

    write_frame(&mut client, &Message::ListInstances).unwrap();
    match read_frame(&mut client).unwrap() {
        Message::InstancesList { instances } => {
            assert_eq!(instances.len(), 1);
            assert_eq!(instances[0].instance_id, instance_id);
        }
        other => panic!("unexpected instances response: {other:?}"),
    }

    write_frame(&mut client, &Message::TerminateInstance { instance_id }).unwrap();
    assert_eq!(read_frame(&mut client).unwrap(), Message::Ok);

    write_frame(&mut client, &Message::ListInstances).unwrap();
    assert_eq!(
        read_frame(&mut client).unwrap(),
        Message::InstancesList { instances: vec![] }
    );

    write_frame(
        &mut client,
        &Message::RequestPower {
            action: PowerAction::Logout,
        },
    )
    .unwrap();
    assert_eq!(read_frame(&mut client).unwrap(), Message::Ok);
    drop(client);

    stop.store(true, Ordering::Release);
    handle.join().unwrap();
    assert_eq!(fs::read_to_string(&power_file).unwrap(), "logout\n");
    assert!(
        !sock_path.exists(),
        "socket must be unlinked on clean shutdown"
    );

    let _ = fs::remove_dir_all(&root);
}
