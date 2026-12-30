// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comprehensive automated tests for `dl-files` using real temporary files,
//! archives, disk-image signatures, mountinfo fixtures, background workers,
//! and the DLKit `TestHarness`.

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use dl_kit::sdk::app::{Application, CommandId, TestHarness};
use dl_kit::sdk::Size;

use crate::app::FilesRuntimeApp;
use crate::archive::{
    compress_to_archive, extract_archive, is_safe_archive_entry, list_archive_entries,
    list_virtual_folder, preview_archive_entry, ArchiveFormat, ArchiveSecurityLimits,
    BackendCapabilities, CompressOptions, ConflictPolicy as ArchiveConflict, ExtractOptions,
};
use crate::fs_ops::{
    apply_undo, copy_to_dir, create_file, create_folder, duplicate_entry, inspect_metadata,
    list_trash, move_to_dir, read_directory, rename_entry, restore_from_trash, trash_entry,
    ConflictPolicy,
};
use crate::model::{
    format_permissions, format_size, format_timestamp, probe_image_dimensions, EntryKind, GroupBy,
    Location, SortKey, SortOrder,
};
use crate::mounts::{
    detect_disk_image, find_existing_mount, parse_mountinfo, unmount_volume, DiskImageKind,
    ManagedMount,
};
use crate::prefs::FilesPrefs;
use crate::state::*;
use crate::tasks::{JobStatus, SearchCoordinator, TransferManager, TransferSpec};
use crate::terminal::open_terminal_here_with;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("dl_files_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn fs_ops_navigation_sorting_trash_restore_undo_symlinks_and_image_dims() {
    let dir = temp_dir("fs_ops");
    let trash = dir.join(".trash");

    let (sub, _) = create_folder(&dir, "docs").unwrap();
    let (file_a, u_create) = create_file(&dir, "alpha.txt").unwrap();
    fs::write(&file_a, b"hello world\nsecond line\n").unwrap();
    assert!(apply_undo(u_create).is_err()); // Non-empty file undo refused cleanly.
    let (file_b, _) = create_file(&dir, "beta.txt").unwrap();
    fs::write(&file_b, vec![b'x'; 2048]).unwrap();
    fs::write(dir.join(".secret"), b"dot").unwrap();

    // Symlink handling.
    let link = dir.join("alpha_link");
    std::os::unix::fs::symlink(&file_a, &link).unwrap();

    // Minimal valid PNG header (32x16).
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&32u32.to_be_bytes());
    png.extend_from_slice(&16u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    let png_path = dir.join("sample.png");
    fs::write(&png_path, &png).unwrap();
    assert_eq!(probe_image_dimensions(&png_path), Some((32, 16)));

    // Listing, hidden toggle, sorting, grouping.
    let list_no_hidden =
        read_directory(&dir, false, SortKey::Name, SortOrder::Asc, GroupBy::None).unwrap();
    assert!(list_no_hidden.iter().all(|e| !e.name.starts_with('.')));
    assert!(list_no_hidden[0].is_dir);
    let list_size_desc =
        read_directory(&dir, true, SortKey::Size, SortOrder::Desc, GroupBy::None).unwrap();
    assert_eq!(list_size_desc[1].name, "beta.txt");
    let _ = read_directory(&dir, true, SortKey::Type, SortOrder::Asc, GroupBy::Kind).unwrap();

    // Rename refuses overwrite and undoes cleanly.
    assert!(rename_entry(&file_a, "beta.txt").is_err());
    let (renamed, u_ren) = rename_entry(&file_a, "alpha_renamed.txt").unwrap();
    assert!(renamed.exists());
    assert!(apply_undo(u_ren).is_ok());
    assert!(file_a.exists());

    // Duplicate + copy + move + conflict policies.
    let dup = duplicate_entry(&file_a).unwrap();
    assert!(dup.exists() && dup != file_a);
    let cancel = AtomicBool::new(false);
    let mut done = 0;
    assert!(copy_to_dir(
        &file_a,
        &sub,
        ConflictPolicy::KeepBoth,
        &cancel,
        &mut done,
        &mut |_, _| {}
    )
    .unwrap()
    .is_some());
    assert!(copy_to_dir(
        &file_a,
        &sub,
        ConflictPolicy::Skip,
        &cancel,
        &mut done,
        &mut |_, _| {}
    )
    .unwrap()
    .is_none());
    assert!(copy_to_dir(
        &file_a,
        &sub,
        ConflictPolicy::Replace,
        &cancel,
        &mut done,
        &mut |_, _| {}
    )
    .unwrap()
    .is_some());
    let (_, u_move) = move_to_dir(
        &dup,
        &sub,
        ConflictPolicy::KeepBoth,
        &cancel,
        &mut done,
        &mut |_, _| {},
    )
    .unwrap()
    .expect("moved dup");
    assert!(apply_undo(u_move).is_ok());
    assert!(dup.exists());

    // Metadata inspection.
    let meta = inspect_metadata(&png_path, None).unwrap();
    assert_eq!(meta.image_dimensions, Some((32, 16)));
    assert_eq!(meta.kind, EntryKind::Image);
    assert_eq!(format_permissions(0o750), "rwxr-x---");
    assert_eq!(format_size(1536), "1.5 KB");
    assert!(format_timestamp(1_700_000_000).starts_with("2023-"));

    // Trash with special-character filename + real Restore.
    let special = dir.join("note with spaces नमस्ते.txt");
    fs::write(&special, b"restore me").unwrap();
    let (trashed, _) = trash_entry(&special, &trash).unwrap();
    assert!(!special.exists() && trashed.exists());
    let trashed_list = list_trash(&trash, SortKey::Name, SortOrder::Asc);
    assert_eq!(trashed_list.len(), 1);
    assert_eq!(
        trashed_list[0].trash_original.as_deref(),
        Some(special.as_path())
    );
    let restored = restore_from_trash(&trashed, &trash).unwrap();
    assert_eq!(restored, special);
    assert_eq!(fs::read_to_string(&special).unwrap(), "restore me");

    // Prefs atomic save/load.
    let pref_path = dir.join("dl-files.conf");
    let mut prefs = FilesPrefs::default();
    prefs.toggle_starred(sub.clone());
    prefs.push_recent(dir.clone());
    prefs.sidebar_width = 240;
    prefs.save(&pref_path).unwrap();
    let loaded = FilesPrefs::load(&pref_path);
    assert_eq!(loaded.sidebar_width, 240);
    assert!(loaded.starred.contains(&sub));
    assert!(loaded.recent.contains(&dir));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn open_terminal_here_preserves_exact_cwd_and_rejects_bad_paths() {
    let dir = temp_dir("terminal_here");
    let special = dir.join("dir with spaces & $(echo evil) नमस्ते");
    fs::create_dir_all(&special).unwrap();

    // Valid directory passes structured `["--cwd", <canon>]` — zero shell string.
    let mut captured: Option<(String, Vec<String>)> = None;
    let canon = open_terminal_here_with(&special, |id, args| {
        captured = Some((id.to_owned(), args.to_vec()));
        Ok(())
    })
    .unwrap();
    let (id, args) = captured.expect("launcher invoked");
    assert_eq!(id, "org.dl.terminal.desktop");
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], "--cwd");
    assert_eq!(PathBuf::from(&args[1]), canon);

    // Symlink resolves to real canonical target directory.
    let link = dir.join("sym_dir");
    std::os::unix::fs::symlink(&special, &link).unwrap();
    let resolved = open_terminal_here_with(&link, |_, _| Ok(())).unwrap();
    assert_eq!(resolved, canon);

    // Nonexistent path, regular file, and launch error all fail cleanly.
    assert!(open_terminal_here_with(&dir.join("missing"), |_, _| Ok(())).is_err());
    let file = dir.join("file.txt");
    fs::write(&file, b"hi").unwrap();
    assert!(open_terminal_here_with(&file, |_, _| Ok(())).is_err());
    assert!(open_terminal_here_with(&special, |_, _| Err("spawn failed".into())).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn archive_browse_preview_selective_extract_compress_security_and_limits() {
    let dir = temp_dir("archives");
    let src_dir = dir.join("project");
    fs::create_dir_all(src_dir.join("sub")).unwrap();
    fs::write(src_dir.join("README.md"), b"# Hello Archive\nline two\n").unwrap();
    fs::write(src_dir.join("sub/data.txt"), b"nested payload").unwrap();

    let caps = BackendCapabilities::detect();
    let cancel = AtomicBool::new(false);
    let limits = ArchiveSecurityLimits::default();

    // Pure-Rust ZIP, TAR, TAR.GZ round-trip, virtual browse, preview, and selective extract.
    for (fmt, name) in [
        (ArchiveFormat::Zip, "bundle.zip"),
        (ArchiveFormat::Tar, "bundle.tar"),
        (ArchiveFormat::TarGz, "bundle.tar.gz"),
    ] {
        let out = dir.join(name);
        compress_to_archive(
            std::slice::from_ref(&src_dir),
            &CompressOptions {
                format: fmt,
                output_path: out.clone(),
                level: 6,
                password: None,
                solid: false,
            },
            &caps,
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap();

        let (info, all) = list_archive_entries(&out, &caps, None, limits).unwrap();
        assert_eq!(info.format, fmt);
        assert!(info.entry_count >= 2);
        let root_view = list_virtual_folder(&all, "");
        assert_eq!(root_view.len(), 1);
        assert!(root_view[0].is_dir && root_view[0].path == "project");
        let sub_view = list_virtual_folder(&all, "project");
        assert!(sub_view.iter().any(|e| e.is_dir && e.path == "project/sub"));

        // Preview without full extraction.
        let prev = preview_archive_entry(&out, "project/README.md", &caps, None, limits).unwrap();
        assert!(prev.contains("Hello Archive"));

        // Selective extraction extracts ONLY `project/sub/data.txt`.
        let sel_out = dir.join(format!("sel_{}", fmt.label()));
        let n = extract_archive(
            &out,
            &ExtractOptions {
                dest_dir: sel_out.clone(),
                selected: Some(vec!["project/sub/data.txt".into()]),
                password: None,
                conflict: ArchiveConflict::KeepBoth,
                limits,
            },
            &caps,
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert_eq!(n, 1);
        assert!(sel_out.join("project/sub/data.txt").is_file());
        assert!(!sel_out.join("project/README.md").exists());
    }

    // GZIP single-file round-trip.
    let gz_out = dir.join("single.txt.gz");
    compress_to_archive(
        &[src_dir.join("README.md")],
        &CompressOptions {
            format: ArchiveFormat::Gzip,
            output_path: gz_out.clone(),
            level: 6,
            password: None,
            solid: false,
        },
        &caps,
        &cancel,
        &mut |_, _, _| {},
    )
    .unwrap();
    let gz_dest = dir.join("gz_out");
    assert_eq!(
        extract_archive(
            &gz_out,
            &ExtractOptions {
                dest_dir: gz_dest.clone(),
                selected: None,
                password: None,
                conflict: ArchiveConflict::Replace,
                limits,
            },
            &caps,
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap(),
        1
    );
    assert!(gz_dest.join("single.txt").is_file());

    // ConflictPolicy::Skip preserves existing contents without overwriting.
    let existing_gz = gz_dest.join("single.txt");
    fs::write(&existing_gz, b"keep original").unwrap();
    assert_eq!(
        extract_archive(
            &gz_out,
            &ExtractOptions {
                dest_dir: gz_dest.clone(),
                selected: None,
                password: None,
                conflict: ArchiveConflict::Skip,
                limits,
            },
            &caps,
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap(),
        0
    );
    assert_eq!(fs::read_to_string(&existing_gz).unwrap(), "keep original");

    // Security: Zip Slip, absolute paths, backslash traversal, and symlinks rejected.
    assert!(!is_safe_archive_entry("../evil.txt"));
    assert!(!is_safe_archive_entry("/etc/passwd"));
    assert!(!is_safe_archive_entry("dir\\..\\evil.txt"));
    let evil_zip = dir.join("evil.zip");
    {
        let f = fs::File::create(&evil_zip).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"boom").unwrap();
        zw.finish().unwrap();
    }
    let bad_dest = dir.join("bad_out");
    assert!(extract_archive(
        &evil_zip,
        &ExtractOptions {
            dest_dir: bad_dest.clone(),
            selected: None,
            password: None,
            conflict: ArchiveConflict::KeepBoth,
            limits,
        },
        &caps,
        &cancel,
        &mut |_, _, _| {},
    )
    .is_err());

    // Security: entry-count / size bomb limits enforced.
    let small_lim = ArchiveSecurityLimits {
        max_entry_bytes: 4,
        ..limits
    };
    assert!(extract_archive(
        &dir.join("bundle.zip"),
        &ExtractOptions {
            dest_dir: bad_dest.clone(),
            selected: None,
            password: None,
            conflict: ArchiveConflict::KeepBoth,
            limits: small_lim,
        },
        &caps,
        &cancel,
        &mut |_, _, _| {},
    )
    .is_err());

    // Corrupt archive rejected cleanly.
    let corrupt = dir.join("corrupt.zip");
    fs::write(&corrupt, b"not a zip at all").unwrap();
    assert!(list_archive_entries(&corrupt, &caps, None, limits).is_err());

    // Honest capability check: RAR creation requires `rar` binary.
    if caps.rar.is_none() {
        assert!(!caps.for_format(ArchiveFormat::Rar).can_create);
    }

    // Cancellation respected.
    let cancelled = AtomicBool::new(true);
    assert!(extract_archive(
        &dir.join("bundle.zip"),
        &ExtractOptions {
            dest_dir: bad_dest,
            selected: None,
            password: None,
            conflict: ArchiveConflict::KeepBoth,
            limits,
        },
        &caps,
        &cancelled,
        &mut |_, _, _| {},
    )
    .is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn disk_image_detection_mountinfo_duplicate_prevention_and_unmount_guard() {
    let dir = temp_dir("mounts");

    // ISO 9660 signature at offset 0x8001.
    let iso = dir.join("test.iso");
    let mut iso_bytes = vec![0u8; 0x8010];
    iso_bytes[0x8001..0x8006].copy_from_slice(b"CD001");
    fs::write(&iso, &iso_bytes).unwrap();
    assert_eq!(detect_disk_image(&iso), Some(DiskImageKind::Iso9660));

    // SquashFS signature.
    let sq = dir.join("root.sqfs");
    fs::write(&sq, b"hsqs\x00\x00\x00\x00").unwrap();
    assert_eq!(detect_disk_image(&sq), Some(DiskImageKind::SquashFs));

    // GPT signature.
    let gpt = dir.join("disk.img");
    let mut gpt_bytes = vec![0u8; 0x400];
    gpt_bytes[0x200..0x208].copy_from_slice(b"EFI PART");
    fs::write(&gpt, &gpt_bytes).unwrap();
    assert_eq!(detect_disk_image(&gpt), Some(DiskImageKind::GptImage));

    // Mountinfo parsing & duplicate-mount detection.
    let fake_mountinfo = "24 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n\
         99 24 7:3 / /media/user/TEST_ISO ro,nosuid,nodev - iso9660 /dev/loop3 ro\n";
    let managed = vec![ManagedMount {
        image_path: iso.canonicalize().unwrap(),
        loop_device: "/dev/loop3".into(),
        mount_point: PathBuf::from("/media/user/TEST_ISO"),
    }];
    let vols = parse_mountinfo(fake_mountinfo, &managed);
    assert_eq!(vols.len(), 2);
    let iso_vol = vols
        .iter()
        .find(|v| v.device == "/dev/loop3")
        .expect("found loop mount");
    assert!(iso_vol.managed_by_us && iso_vol.read_only);
    assert!(find_existing_mount(&iso, &vols).is_some());

    // Refuse ejecting while user is actively browsing inside the mount point.
    let mut m_copy = managed;
    assert!(unmount_volume(
        iso_vol,
        Some(&PathBuf::from("/media/user/TEST_ISO/sub")),
        &mut m_copy
    )
    .is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn transfer_manager_and_async_search_with_cancellation_work() {
    let dir = temp_dir("tasks");
    let src = dir.join("src_data.txt");
    let dst = dir.join("dst");
    fs::create_dir_all(&dst).unwrap();
    fs::write(&src, b"transfer payload").unwrap();

    let mut tm = TransferManager::new(BackendCapabilities::detect());
    let jid = tm.enqueue(TransferSpec::Copy {
        sources: vec![src.clone()],
        dest_dir: dst.clone(),
        policy: ConflictPolicy::KeepBoth,
    });
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        let _ = tm.drain();
        if tm.active_count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(dst.join("src_data.txt").is_file());
    assert_eq!(
        tm.records.iter().find(|r| r.id == jid).unwrap().status,
        JobStatus::Completed
    );

    // Async search + generation staleness protection.
    fs::write(dir.join("needle_one.txt"), b"a").unwrap();
    fs::write(dir.join("haystack.txt"), b"b").unwrap();
    let mut sc = SearchCoordinator::default();
    sc.start(dir.clone(), "haystack".into(), false, false, None);
    sc.start(dir.clone(), "needle".into(), false, false, None);
    let mut found = None;
    let s0 = Instant::now();
    while s0.elapsed() < Duration::from_secs(3) {
        if let Some(res) = sc.poll() {
            found = Some(res);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let items = found.expect("search returned latest generation");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "needle_one.txt");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dl_files_runtime_mounts_renders_and_executes_commands() {
    let dir = temp_dir("runtime");
    let doc = dir.join("notes.md");
    fs::write(&doc, b"# DL Files\nready\n").unwrap();

    let st = FilesState::new(dir.clone(), dir.join("prefs.conf"), dir.join(".trash"));
    let mut h = TestHarness::new(FilesRuntimeApp::with_state(st), Size::new(1040, 660));
    let wid = h.runtime.ctx.active_window().unwrap();

    {
        let win = h.runtime.ctx.window(wid).unwrap();
        assert!(
            win.options.title.starts_with("Files"),
            "window title must keep `Files` prefix for compositor E2E contract, got: {}",
            win.options.title
        );
        assert!(win.tree.find_by_key("sidebar").is_some());
        assert!(win.tree.find_by_key("workspace").is_some());
        assert!(win.tree.find_by_key("inspector").is_some());
        assert!(win.tree.find_by_key("overlay").is_some());
        assert!(win.tree.find_by_key("toolbar").is_some());
        assert!(win.tree.find_by_key("breadcrumb").is_some());
    }

    // Create folder, toggle grid/list, toggle inspector, new tab, undo.
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_NEW_FOLDER)));
    assert!(dir.join("New Folder").is_dir());
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_TOGGLE_VIEW)));
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_NEW_TAB)));
    assert_eq!(h.runtime.app.shared.borrow().tabs.len(), 2);
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_UNDO)));
    assert!(!dir.join("New Folder").exists());

    // NewFolder / NewFile / ExtractConflict dialogs confirm cleanly.
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::NewFolder {
        name: "NamedDir".into(),
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CONFIRM)));
    assert!(dir.join("NamedDir").is_dir());
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::NewFile {
        name: "created.txt".into(),
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CONFIRM)));
    assert!(dir.join("created.txt").is_file());
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::ExtractConflict {
        archive: dir.join("missing.zip"),
        dest_dir: dir.clone(),
        selected: None,
        detail: "conflict".into(),
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_ALT)));

    // Archive compress + browse virtually via commands.
    h.runtime.app.shared.borrow_mut().selected.clear();
    h.runtime
        .app
        .shared
        .borrow_mut()
        .selected
        .insert(doc.clone());
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_COMPRESS_ZIP)));
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = h.runtime.tick(80.0);
        if dir.join("notes.md.zip").is_file() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        dir.join("notes.md.zip").is_file(),
        "status was: {}",
        h.runtime.app.shared.borrow().status
    );
    h.runtime.app.shared.borrow_mut().selected.clear();
    h.runtime
        .app
        .shared
        .borrow_mut()
        .selected
        .insert(dir.join("notes.md.zip"));
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_BROWSE_ARCHIVE)));
    assert!(matches!(
        h.runtime.app.shared.borrow().current_location(),
        Location::Archive { .. }
    ));

    // Render passes cleanly in both List/Archive and Grid views.
    assert!(!h.render().is_empty());
    let _ = fs::remove_dir_all(&dir);
}
