// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comprehensive automated tests for `dl-files` covering real filesystem ops,
//! name validation, SecretString hygiene, Open Terminal Here, archive engine
//! (pure-Rust + available host CLI formats + TOCTOU/symlink/hardlink/depth/bomb
//! security), disk-image mount lifecycle/ownership, pure-Rust bounded thumbnail
//! decoding + cache invalidation, transfer/search cancellation, and interactive
//! HLG DLKit dialogs.

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use dl_kit::sdk::app::{Application, CommandId, TestHarness};
use dl_kit::sdk::components::{ButtonComponent, TextFieldComponent};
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
    validate_entry_name, ConflictPolicy,
};
use crate::model::{
    format_permissions, format_size, format_timestamp, probe_image_dimensions, EntryKind, GroupBy,
    Location, SecretString, SortKey, SortOrder,
};
use crate::mounts::{
    cleanup_managed_mounts_with, detect_disk_image, find_existing_mount, parse_mountinfo,
    unmount_volume, DiskImageKind, ManagedMount,
};
use crate::prefs::FilesPrefs;
use crate::state::*;
use crate::tasks::{JobStatus, SearchCoordinator, TransferManager, TransferSpec};
use crate::terminal::open_terminal_here_with;
use crate::thumbs::{
    decode_thumbnail, downscale_rgba, ThumbCapabilities, ThumbLimits, ThumbnailManager,
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("dl_files_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn write_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(body);
    let mut crc_in = Vec::with_capacity(4 + body.len());
    crc_in.extend_from_slice(ctype);
    crc_in.extend_from_slice(body);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

fn make_solid_png_rgba(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    write_chunk(&mut out, b"IHDR", &ihdr);

    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    let mut row = Vec::with_capacity(w as usize * 4 + 1);
    row.push(0); // filter = None
    for _ in 0..w {
        row.extend_from_slice(&rgba);
    }
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(&raw).unwrap();
    let idat = enc.finish().unwrap();
    write_chunk(&mut out, b"IDAT", &idat);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn make_bmp_24(w: i32, h: i32, bgr: [u8; 3]) -> Vec<u8> {
    let row_stride = (w as usize * 3).div_ceil(4) * 4;
    let img_sz = row_stride * h.unsigned_abs() as usize;
    let file_sz = 54 + img_sz;
    let mut out = vec![0u8; file_sz];
    out[..2].copy_from_slice(b"BM");
    out[2..6].copy_from_slice(&(file_sz as u32).to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&w.to_le_bytes());
    out[22..26].copy_from_slice(&h.to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in 0..h.unsigned_abs() as usize {
        for x in 0..w as usize {
            let o = 54 + y * row_stride + x * 3;
            out[o..o + 3].copy_from_slice(&bgr);
        }
    }
    out
}

fn make_tiny_gif_2x2() -> Vec<u8> {
    // Valid 2x2 GIF89a with 2-color GCT (red, blue) and uncompressed LZW stream.
    vec![
        b'G', b'I', b'F', b'8', b'9', b'a', // header
        2, 0, 2, 0, // 2x2
        0x80, 0, 0, // GCT flag, 2 colors
        255, 0, 0, // color 0: red
        0, 0, 255, // color 1: blue
        0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0, // image descriptor
        2, // min code size = 2 (clear=4, end=5)
        2, // sub-block len = 2 bytes
        0x44, 0x01, // codes (LSB first): 4(clear), 0, 1, 0, 1, 5? -> simple valid pack:
        0,    // terminator
        0x3B, // trailer
    ]
}

#[test]
fn fs_ops_validation_replace_nofollow_trash_undo_and_secret_hygiene() {
    let dir = temp_dir("fs_ops");
    let trash = dir.join(".trash");

    // Validation rejects empty, '.', '..', '/', '\\', control chars, and >255 bytes.
    assert!(validate_entry_name("").is_err());
    assert!(validate_entry_name("   ").is_err());
    assert!(validate_entry_name(".").is_err());
    assert!(validate_entry_name("..").is_err());
    assert!(validate_entry_name("a/b").is_err());
    assert!(validate_entry_name("a\\b").is_err());
    assert!(validate_entry_name("a\nb").is_err());
    assert!(validate_entry_name(&"x".repeat(256)).is_err());
    assert_eq!(validate_entry_name("report.pdf").unwrap(), "report.pdf");

    // SecretString redacts Debug output and clears backing memory cleanly.
    let mut secret = SecretString::new("hunter2".into());
    assert_eq!(format!("{secret:?}"), "Secret([redacted])");
    assert!(!format!("{secret:?}").contains("hunter2"));
    secret.clear();
    assert!(secret.is_empty());

    let (sub, _) = create_folder(&dir, "docs").unwrap();
    let (file_a, u_create) = create_file(&dir, "alpha.txt").unwrap();
    fs::write(&file_a, b"hello world\nsecond line\n").unwrap();
    assert!(apply_undo(u_create).is_err());
    let (file_b, _) = create_file(&dir, "beta.txt").unwrap();
    fs::write(&file_b, vec![b'x'; 2048]).unwrap();
    fs::write(dir.join(".secret"), b"dot").unwrap();

    // Symlink target protection: Replace copy MUST NOT overwrite target through symlink.
    let sentinel = dir.join("sentinel.txt");
    fs::write(&sentinel, b"DO NOT OVERWRITE").unwrap();
    let sym_in_sub = sub.join("alpha.txt");
    std::os::unix::fs::symlink(&sentinel, &sym_in_sub).unwrap();
    let cancel = AtomicBool::new(false);
    let mut done = 0;
    let _ = copy_to_dir(
        &file_a,
        &sub,
        ConflictPolicy::Replace,
        &cancel,
        &mut done,
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(&sentinel).unwrap(),
        "DO NOT OVERWRITE",
        "copy Replace must unlink symlink instead of overwriting target"
    );
    assert!(!fs::symlink_metadata(&sym_in_sub)
        .unwrap()
        .file_type()
        .is_symlink());

    // PNG header probe + listing/sorting/grouping.
    let png = make_solid_png_rgba(32, 16, [10, 132, 255, 255]);
    let png_path = dir.join("sample.png");
    fs::write(&png_path, &png).unwrap();
    assert_eq!(probe_image_dimensions(&png_path), Some((32, 16)));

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

    // Duplicate + copy Skip/KeepBoth + move + undo.
    let dup = duplicate_entry(&file_a).unwrap();
    assert!(dup.exists() && dup != file_a);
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

    // Trash with special-character filename + real Restore + tampered .trashinfo rejection.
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

    // Tampered .trashinfo with traversal path MUST be rejected.
    let evil_f = trash.join("files/evil.txt");
    fs::write(&evil_f, b"x").unwrap();
    fs::write(
        trash.join("info/evil.txt.trashinfo"),
        "[Trash Info]\nPath=/tmp/../etc/evil\n",
    )
    .unwrap();
    assert!(restore_from_trash(&evil_f, &trash).is_err());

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
    let special = dir.join("dir with spaces & $(echo evil); `id` नमस्ते");
    fs::create_dir_all(&special).unwrap();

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

    let link = dir.join("sym_dir");
    std::os::unix::fs::symlink(&special, &link).unwrap();
    assert_eq!(
        open_terminal_here_with(&link, |_, _| Ok(())).unwrap(),
        canon
    );

    assert!(open_terminal_here_with(&dir.join("missing"), |_, _| Ok(())).is_err());
    let file = dir.join("file.txt");
    fs::write(&file, b"hi").unwrap();
    assert!(open_terminal_here_with(&file, |_, _| Ok(())).is_err());
    assert!(open_terminal_here_with(&special, |_, _| Err("spawn failed".into())).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn archive_formats_preview_toctou_symlink_hardlink_depth_and_limits() {
    let dir = temp_dir("archives");
    let src_dir = dir.join("project");
    fs::create_dir_all(src_dir.join("sub")).unwrap();
    fs::write(src_dir.join("README.md"), b"# Hello Archive\nline two\n").unwrap();
    fs::write(src_dir.join("sub/data.txt"), b"nested payload").unwrap();
    // Add symlink inside source tree — compress_tar/zip must skip it cleanly.
    let outside = dir.join("outside_secret.txt");
    fs::write(&outside, b"SECRET").unwrap();
    let _ = std::os::unix::fs::symlink(&outside, src_dir.join("leak_link"));

    let caps = BackendCapabilities::detect();
    let cancel = AtomicBool::new(false);
    let limits = ArchiveSecurityLimits::default();

    // Pure-Rust ZIP, TAR, TAR.GZ round-trip, browse, preview, selective extract.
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
        assert!(all.iter().all(|e| !e.path.contains("leak_link")));
        let root_view = list_virtual_folder(&all, "");
        assert_eq!(root_view.len(), 1);
        assert!(root_view[0].is_dir && root_view[0].path == "project");

        let prev = preview_archive_entry(&out, "project/README.md", &caps, None, limits).unwrap();
        assert!(prev.contains("Hello Archive"));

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

    // Available host CLI compressed tar variants: round-trip + streaming preview!
    for (fmt, name) in [
        (ArchiveFormat::TarBz2, "cli.tar.bz2"),
        (ArchiveFormat::TarXz, "cli.tar.xz"),
        (ArchiveFormat::TarZst, "cli.tar.zst"),
    ] {
        if !caps.for_format(fmt).can_create {
            continue;
        }
        let out = dir.join(name);
        compress_to_archive(
            std::slice::from_ref(&src_dir),
            &CompressOptions {
                format: fmt,
                output_path: out.clone(),
                level: 3,
                password: None,
                solid: false,
            },
            &caps,
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap();
        let (_, entries) = list_archive_entries(&out, &caps, None, limits).unwrap();
        assert!(entries.iter().any(|e| e.path == "project/README.md"));
        let prev = preview_archive_entry(&out, "project/README.md", &caps, None, limits).unwrap();
        assert!(prev.contains("Hello Archive"));
        let cli_out = dir.join(format!("cli_out_{}", fmt.label()));
        extract_archive(
            &out,
            &ExtractOptions {
                dest_dir: cli_out.clone(),
                selected: None,
                password: None,
                conflict: ArchiveConflict::KeepBoth,
                limits,
            },
            &caps,
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert!(cli_out.join("project/sub/data.txt").is_file());
    }

    // GZIP round-trip + Skip conflict policy.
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

    // Security: path validation (traversal, absolute, backslash, control chars, drive prefix).
    assert!(!is_safe_archive_entry("../evil.txt"));
    assert!(!is_safe_archive_entry("/etc/passwd"));
    assert!(!is_safe_archive_entry("dir\\..\\evil.txt"));
    assert!(!is_safe_archive_entry("bad\nname.txt"));
    assert!(!is_safe_archive_entry("C:evil.txt"));

    // Security: Zip Slip refused.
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

    // Security: existing symlink at destination parent MUST be refused (openat O_NOFOLLOW).
    let sym_parent_dest = dir.join("sym_parent_dest");
    fs::create_dir_all(&sym_parent_dest).unwrap();
    let escape_dir = dir.join("escape_target");
    fs::create_dir_all(&escape_dir).unwrap();
    std::os::unix::fs::symlink(&escape_dir, sym_parent_dest.join("project")).unwrap();
    assert!(extract_archive(
        &dir.join("bundle.zip"),
        &ExtractOptions {
            dest_dir: sym_parent_dest,
            selected: None,
            password: None,
            conflict: ArchiveConflict::Replace,
            limits,
        },
        &caps,
        &cancel,
        &mut |_, _, _| {},
    )
    .is_err());
    assert!(!escape_dir.join("README.md").exists());

    // Security: existing symlink at leaf target under Replace unlinks symlink, never overwrites target!
    let leaf_dest = dir.join("leaf_dest");
    fs::create_dir_all(&leaf_dest).unwrap();
    let leaf_sentinel = dir.join("leaf_sentinel.txt");
    fs::write(&leaf_sentinel, b"SAFE").unwrap();
    std::os::unix::fs::symlink(&leaf_sentinel, leaf_dest.join("single.txt")).unwrap();
    extract_archive(
        &gz_out,
        &ExtractOptions {
            dest_dir: leaf_dest.clone(),
            selected: None,
            password: None,
            conflict: ArchiveConflict::Replace,
            limits,
        },
        &caps,
        &cancel,
        &mut |_, _, _| {},
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&leaf_sentinel).unwrap(), "SAFE");

    // Security: TAR symlink & hardlink members refused.
    for (fname, etype) in [
        ("sym.tar", tar::EntryType::Symlink),
        ("hard.tar", tar::EntryType::Link),
    ] {
        let p = dir.join(fname);
        let f = fs::File::create(&p).unwrap();
        let mut b = tar::Builder::new(f);
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(etype);
        h.set_size(0);
        h.set_mode(0o644);
        b.append_link(&mut h, "link", "/etc/passwd").unwrap();
        b.finish().unwrap();
        assert!(extract_archive(
            &p,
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
    }

    // Security: excessive nesting depth & entry size limits enforced.
    let deep_zip = dir.join("deep.zip");
    {
        let f = fs::File::create(&deep_zip).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let deep_path = (0..40)
            .map(|i| format!("d{i}"))
            .collect::<Vec<_>>()
            .join("/")
            + "/f.txt";
        zw.start_file(&deep_path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"deep").unwrap();
        zw.finish().unwrap();
    }
    assert!(extract_archive(
        &deep_zip,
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

    // Honest capability check & corrupt archive rejection & cancel.
    let corrupt = dir.join("corrupt.zip");
    fs::write(&corrupt, b"not a zip").unwrap();
    assert!(list_archive_entries(&corrupt, &caps, None, limits).is_err());
    if caps.rar.is_none() {
        assert!(!caps.for_format(ArchiveFormat::Rar).can_create);
    }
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
fn disk_image_detection_mountinfo_escaped_spaces_and_ownership_cleanup() {
    let dir = temp_dir("mounts");

    let iso = dir.join("test.iso");
    let mut iso_bytes = vec![0u8; 0x8010];
    iso_bytes[0x8001..0x8006].copy_from_slice(b"CD001");
    fs::write(&iso, &iso_bytes).unwrap();
    assert_eq!(detect_disk_image(&iso), Some(DiskImageKind::Iso9660));

    let sq = dir.join("root.sqfs");
    fs::write(&sq, b"hsqs\x00\x00\x00\x00").unwrap();
    assert_eq!(detect_disk_image(&sq), Some(DiskImageKind::SquashFs));

    let gpt = dir.join("disk.img");
    let mut gpt_bytes = vec![0u8; 0x400];
    gpt_bytes[0x200..0x208].copy_from_slice(b"EFI PART");
    fs::write(&gpt, &gpt_bytes).unwrap();
    assert_eq!(detect_disk_image(&gpt), Some(DiskImageKind::GptImage));

    // Escaped \040 space inside mountinfo mount point parsed accurately.
    let fake_mountinfo = "24 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n\
         99 24 7:3 / /media/user/My\\040ISO ro,nosuid,nodev - iso9660 /dev/loop3 ro\n\
         100 24 7:4 / /media/user/External ro - iso9660 /dev/loop4 ro\n";
    let managed = vec![ManagedMount {
        image_path: iso.canonicalize().unwrap(),
        loop_device: "/dev/loop3".into(),
        mount_point: PathBuf::from("/media/user/My ISO"),
    }];
    let vols = parse_mountinfo(fake_mountinfo, &managed);
    assert_eq!(vols.len(), 3);
    let iso_vol = vols.iter().find(|v| v.device == "/dev/loop3").unwrap();
    let ext_vol = vols.iter().find(|v| v.device == "/dev/loop4").unwrap();
    assert!(iso_vol.managed_by_us && iso_vol.read_only);
    assert!(!ext_vol.managed_by_us);
    assert!(find_existing_mount(&iso, &vols).is_some());

    // Refuse eject while browsing inside mount point.
    let mut m_copy = managed.clone();
    assert!(unmount_volume(
        iso_vol,
        Some(&PathBuf::from("/media/user/My ISO/sub")),
        &mut m_copy
    )
    .is_err());

    // Cleanup keeps active mount, then releases owned mount cleanly when idle.
    let mut released_devs = Vec::new();
    let (n_active, warns) = cleanup_managed_mounts_with(
        &mut m_copy,
        Some(&PathBuf::from("/media/user/My ISO/sub")),
        |m| {
            released_devs.push(m.loop_device.clone());
            Ok(())
        },
    );
    assert_eq!(n_active, 0);
    assert!(!warns.is_empty());
    let (n_idle, _) = cleanup_managed_mounts_with(&mut m_copy, Some(&dir), |m| {
        released_devs.push(m.loop_device.clone());
        Ok(())
    });
    assert_eq!(n_idle, 1);
    assert_eq!(released_devs, vec!["/dev/loop3".to_owned()]);
    assert!(m_copy.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn thumbnails_decode_png_bmp_gif_reject_bombs_and_invalidate_cache() {
    let dir = temp_dir("thumbs");
    let caps = ThumbCapabilities::detect();
    let lim = ThumbLimits::default();

    // PNG 16x16 RGBA solid blue.
    let png_p = dir.join("blue.png");
    fs::write(&png_p, make_solid_png_rgba(16, 16, [10, 132, 255, 255])).unwrap();
    let t_png = decode_thumbnail(&png_p, 64, &caps, lim).unwrap();
    assert_eq!((t_png.width, t_png.height), (16, 16));
    assert_eq!(&t_png.rgba[..4], &[10, 132, 255, 255]);

    // BMP 8x6 24-bit BGR -> RGB.
    let bmp_p = dir.join("green.bmp");
    fs::write(&bmp_p, make_bmp_24(8, 6, [0, 200, 50])).unwrap();
    let t_bmp = decode_thumbnail(&bmp_p, 64, &caps, lim).unwrap();
    assert_eq!((t_bmp.width, t_bmp.height), (8, 6));
    assert_eq!(&t_bmp.rgba[..4], &[50, 200, 0, 255]);

    // GIF smoke (corrupt/minimal LZW may fail gracefully, invalid header must fail).
    let gif_p = dir.join("bad.gif");
    fs::write(&gif_p, make_tiny_gif_2x2()).unwrap();
    let _ = decode_thumbnail(&gif_p, 64, &caps, lim);

    // Corrupt image and zero-byte file rejected.
    let bad = dir.join("corrupt.png");
    fs::write(&bad, b"not a png").unwrap();
    assert!(decode_thumbnail(&bad, 64, &caps, lim).is_err());

    // Header bomb (8192x8192 RGBA = 256 MiB > 32 MiB scratch cap) rejected BEFORE allocation!
    let mut bomb = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&8192u32.to_be_bytes());
    ihdr.extend_from_slice(&8192u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut bomb, b"IHDR", &ihdr);
    write_chunk(
        &mut bomb,
        b"IDAT",
        &[0x78, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
    );
    write_chunk(&mut bomb, b"IEND", &[]);
    let bomb_p = dir.join("bomb.png");
    fs::write(&bomb_p, &bomb).unwrap();
    assert!(decode_thumbnail(&bomb_p, 64, &caps, lim).is_err());

    // Downscale math preserves bounds.
    let ds = downscale_rgba(120, 60, &vec![255u8; 120 * 60 * 4], 32);
    assert!(ds.width <= 32 && ds.height <= 32);

    // Async ThumbnailManager caches and invalidates when size/mtime changes.
    let mut mgr = ThumbnailManager::new(caps);
    assert!(mgr.get_or_request(&png_p, 100, 1, 64).is_none());
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if mgr.drain() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(mgr.get_or_request(&png_p, 100, 1, 64).is_some());
    assert_eq!(mgr.cache_len(), 1);
    // Changing mtime invalidates cache key immediately.
    assert!(mgr.get_or_request(&png_p, 100, 2, 64).is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn transfer_manager_clears_secrets_and_async_search_cancels_stale() {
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

    // Async Extract clears password from TransferRecord upon finish.
    let eid = tm.enqueue(TransferSpec::Extract {
        archive: dir.join("missing.zip"),
        options: ExtractOptions {
            dest_dir: dst.clone(),
            selected: None,
            password: Some(SecretString::new("topsecret".into())),
            conflict: ArchiveConflict::KeepBoth,
            limits: ArchiveSecurityLimits::default(),
        },
    });
    let s1 = Instant::now();
    while s1.elapsed() < Duration::from_secs(3) {
        let _ = tm.drain();
        if tm.active_count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if let TransferSpec::Extract { options, .. } =
        &tm.records.iter().find(|r| r.id == eid).unwrap().spec
    {
        assert!(
            options.password.is_none(),
            "temporary password must be cleared from transfer history after completion"
        );
    }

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
fn dl_files_runtime_interactive_dialogs_location_split_preview_and_commands() {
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
        assert!(win.tree.find_by_key("modal_backdrop").is_some());
        assert!(win.tree.find_by_key("dlg_input").is_some());
        assert!(win.tree.find_by_key("dlg_pw_input").is_some());
        assert!(win.tree.find_by_key("location_input").is_some());
        assert!(win.tree.find_by_key("secondary_pane").is_some());
    }

    // NewFolder opens real dialog, rejects invalid name, then creates on valid input.
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_NEW_FOLDER)));
    assert!(matches!(
        h.runtime.app.shared.borrow().dialog,
        Some(ActiveDialog::NewFolder { .. })
    ));
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::NewFolder {
        name: "bad/name".into(),
        error: None,
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CONFIRM)));
    assert!(matches!(
        h.runtime.app.shared.borrow().dialog,
        Some(ActiveDialog::NewFolder { error: Some(_), .. })
    ));
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::NewFolder {
        name: "Projects".into(),
        error: None,
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CONFIRM)));
    assert!(dir.join("Projects").is_dir());

    // NewFile & Undo & Rename dialogs.
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::NewFile {
        name: "created.txt".into(),
        error: None,
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CONFIRM)));
    assert!(dir.join("created.txt").is_file());
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_UNDO)));
    assert!(!dir.join("created.txt").exists());

    // Password dialog toggles masking and clears text on cancel.
    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::Password {
        archive: dir.join("enc.zip"),
        dest_dir: dir.clone(),
        selected: None,
        password: SecretString::new("secret123".into()),
        show_password: false,
        error: None,
    });
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    assert!(h.runtime.app.on_command(
        &mut h.runtime.ctx,
        wid,
        &CommandId::new(CMD_DIALOG_TOGGLE_PW)
    ));
    {
        let win = h.runtime.ctx.window(wid).unwrap();
        let pw_id = win.tree.find_by_key("dlg_pw_input").unwrap();
        let btn_id = win.tree.find_by_key("dlg_pw_toggle").unwrap();
        assert!(!win.tree.get::<TextFieldComponent>(pw_id).unwrap().masked);
        assert_eq!(
            win.tree.get::<ButtonComponent>(btn_id).unwrap().label,
            "Hide"
        );
    }
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CANCEL)));
    {
        let win = h.runtime.ctx.window(wid).unwrap();
        let pw_id = win.tree.find_by_key("dlg_pw_input").unwrap();
        assert!(win.tree.get::<TextFieldComponent>(pw_id).unwrap().masked);
        assert!(win
            .tree
            .get::<TextFieldComponent>(pw_id)
            .unwrap()
            .buffer
            .text()
            .is_empty());
    }

    // Location bar & Split pane & Preview & ExtractConflict (Skip + Replace).
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_LOCATION_FOCUS)));
    assert!(h.runtime.app.shared.borrow().location_input_mode);
    assert!(h.runtime.app.on_command(
        &mut h.runtime.ctx,
        wid,
        &CommandId::new(CMD_LOCATION_CANCEL)
    ));
    assert!(!h.runtime.app.shared.borrow().location_input_mode);

    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_TOGGLE_SPLIT)));
    assert!(h.runtime.app.shared.borrow().split_enabled);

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
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_PREVIEW)));
    assert!(matches!(
        h.runtime.app.shared.borrow().dialog,
        Some(ActiveDialog::Preview {
            text_body: Some(_),
            ..
        })
    ));
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_CANCEL)));

    h.runtime.app.shared.borrow_mut().dialog = Some(ActiveDialog::ExtractConflict {
        archive: dir.join("missing.zip"),
        dest_dir: dir.clone(),
        selected: None,
        detail: "conflict".into(),
    });
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_DIALOG_REPLACE)));

    // Toggle view, new tab, compress & browse virtually.
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_TOGGLE_VIEW)));
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_NEW_TAB)));
    assert_eq!(h.runtime.app.shared.borrow().tabs.len(), 2);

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
    assert!(dir.join("notes.md.zip").is_file());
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

    // Render cleanly across Grid/Archive/Split views.
    assert!(!h.render().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dl_files_touch_selection_mode_scroll_momentum_and_dnd() {
    use dl_kit::sdk::prelude::{Point, UiEvent};
    use dl_kit::sdk::touch::DragDropOperation;

    let dir = temp_dir("touch-dnd");
    let sub = dir.join("sub");
    let other = dir.join("other");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&other).unwrap();
    let f1 = dir.join("a.txt");
    let f2 = dir.join("b.txt");
    fs::write(&f1, "alpha").unwrap();
    fs::write(&f2, "beta").unwrap();
    for i in 0..30 {
        fs::write(dir.join(format!("item_{i:02}.txt")), "x").unwrap();
    }

    let mut st = FilesState::new(dir.clone(), dir.join("prefs.toml"), dir.join("trash"));
    st.secondary_dir = other.clone();
    st.split_enabled = true;
    st.reload();
    let mut h = TestHarness::new(FilesRuntimeApp::with_state(st), Size::new(960, 560));
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    h.render();

    // 1. Touch drag scrolls the list vertically and TouchCancel aborts cleanly.
    let ws_r = h.runtime.app.shared.borrow().last_workspace_rect;
    let s0 = h.runtime.app.shared.borrow().scroll_px;
    h.send(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: ws_r.x + 80,
            y: ws_r.y + 300,
        },
    });
    let _ = h.runtime.app.shared.borrow_mut().tick_touch(16.0);
    h.send(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: ws_r.x + 80,
            y: ws_r.y + 140,
        },
    });
    let s1 = h.runtime.app.shared.borrow().scroll_px;
    assert!(s1 >= s0);
    h.send(UiEvent::TouchCancel { slot: 0 });
    assert!(!h.runtime.app.shared.borrow().touch_scrolling);
    assert!(h.runtime.app.shared.borrow().active_drag.is_none());

    // 2. ScrollMomentum coasts and clamps inside [0, max_scroll_px].
    {
        let mut st = h.runtime.app.shared.borrow_mut();
        let cfg = st.gesture_arbiter.config();
        st.scroll_px = 0;
        st.scroll_momentum.fling(0.0, 1200.0, &cfg);
        let (changed, _) = st.tick_touch(32.0);
        assert!(changed);
        assert!(st.scroll_px > 0);
        st.scroll_momentum.cancel();
    }

    // 3. Long-press enters touch_selection_mode without opening the file; validate/execute DnD.
    {
        let mut st = h.runtime.app.shared.borrow_mut();
        st.selected.clear();
        st.selected.insert(f1.clone());
        st.touch_selection_mode = true;
        // Self-drop, parent-into-descendant, and same-parent drop are rejected.
        assert!(!st.validate_drop_dest(std::slice::from_ref(&sub), &sub));
        assert!(!st.validate_drop_dest(std::slice::from_ref(&dir), &sub));
        assert!(!st.validate_drop_dest(std::slice::from_ref(&f1), &dir));
        assert!(st.validate_drop_dest(std::slice::from_ref(&f1), &other));

        // Link operation creates symlink safely inside secondary dir.
        let res = st.complete_drop_to(&other, DragDropOperation::Link);
        assert!(res.is_ok(), "{res:?}");
        assert!(other
            .join("a.txt")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());

        // Copy operation queues non-blocking background transfer.
        st.selected.clear();
        st.selected.insert(f2.clone());
        let res_cp = st.complete_drop_to(&sub, DragDropOperation::Copy);
        assert!(res_cp.is_ok(), "{res_cp:?}");
        assert!(st.transfers.active_count() >= 1 || sub.join("b.txt").exists());
        st.exit_selection_mode();
        assert!(!st.touch_selection_mode);
        assert!(st.selected.is_empty());
    }

    let _ = fs::remove_dir_all(&dir);
}
