// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real Linux filesystem operations for `dl-files`: directory reading,
//! Trash with freedesktop `.trashinfo` encoding and Restore, metadata/preview
//! inspection, create/rename/copy/move/duplicate, safe conflict handling,
//! permanent deletion, and reversible undo stack.

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{
    classify_entry, lookup_groupname, lookup_username, mime_type_for, probe_image_dimensions,
    sort_entries, system_time_epoch_s, DirEntryItem, EntryKind, FileMetadata, GroupBy, SortKey,
    SortOrder,
};

const MAX_PREVIEW_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ConflictPolicy {
    Replace,
    KeepBoth,
    Skip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoAction {
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    CreateFolder {
        path: PathBuf,
    },
    CreateFile {
        path: PathBuf,
    },
    Trash {
        trashed_file: PathBuf,
        info_file: PathBuf,
        original: PathBuf,
    },
}

pub fn default_trash_root() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("Trash"))
        .or_else(|| {
            env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share/Trash"))
        })
        .unwrap_or_else(|| env::temp_dir().join("dl-trash"))
}

fn entry_from_path(path: PathBuf) -> Option<DirEntryItem> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let sym_meta = fs::symlink_metadata(&path).ok()?;
    let is_symlink = sym_meta.file_type().is_symlink();
    let target_meta = if is_symlink {
        fs::metadata(&path).ok()
    } else {
        None
    };
    let is_dir = target_meta
        .as_ref()
        .map(|m| m.is_dir())
        .unwrap_or_else(|| sym_meta.is_dir());
    let size_bytes = if is_dir {
        0
    } else {
        target_meta
            .as_ref()
            .map(|m| m.len())
            .unwrap_or_else(|| sym_meta.len())
    };
    let modified_epoch_s = sym_meta.modified().map(system_time_epoch_s).unwrap_or(0);
    let mode = sym_meta.mode() & 0o7777;
    let symlink_target = if is_symlink {
        fs::read_link(&path).ok()
    } else {
        None
    };
    let kind = classify_entry(&path, is_dir, is_symlink);
    Some(DirEntryItem {
        name,
        path,
        is_dir,
        is_symlink,
        is_archive_entry: false,
        is_trashed: false,
        size_bytes,
        modified_epoch_s,
        mode,
        uid: sym_meta.uid(),
        gid: sym_meta.gid(),
        kind,
        trash_original: None,
        symlink_target,
    })
}

pub fn read_directory(
    dir: &Path,
    show_hidden: bool,
    sort_key: SortKey,
    sort_order: SortOrder,
    group_by: GroupBy,
) -> Result<Vec<DirEntryItem>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for item in rd.flatten() {
        let fname = item.file_name();
        let name_s = fname.to_string_lossy();
        if !show_hidden && name_s.starts_with('.') {
            continue;
        }
        if let Some(entry) = entry_from_path(item.path()) {
            out.push(entry);
        }
    }
    sort_entries(&mut out, sort_key, sort_order, group_by);
    Ok(out)
}

pub fn list_paths_as_entries(
    paths: &[PathBuf],
    sort_key: SortKey,
    sort_order: SortOrder,
    group_by: GroupBy,
) -> Vec<DirEntryItem> {
    let mut out: Vec<DirEntryItem> = paths
        .iter()
        .filter_map(|p| entry_from_path(p.clone()))
        .collect();
    sort_entries(&mut out, sort_key, sort_order, group_by);
    out
}

pub fn read_text_preview(path: &Path) -> Option<String> {
    read_text_preview_bounded(path, MAX_PREVIEW_BYTES, 6)
}

pub fn read_full_text_preview(path: &Path, max_bytes: usize, max_lines: usize) -> Option<String> {
    read_text_preview_bounded(path, max_bytes.min(64 * 1024), max_lines.min(400))
}

fn read_text_preview_bounded(path: &Path, max_bytes: usize, max_lines: usize) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() == 0 {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; max_bytes];
    let n = file.read(&mut buf).ok()?;
    let slice = &buf[..n];
    if slice.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(slice);
    let compact: String = text
        .lines()
        .take(max_lines)
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    (!compact.trim().is_empty()).then_some(compact)
}

pub fn inspect_metadata(
    path: &Path,
    trash_original: Option<PathBuf>,
) -> Result<FileMetadata, String> {
    let sym_meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot inspect {}: {e}", path.display()))?;
    let is_symlink = sym_meta.file_type().is_symlink();
    let symlink_target = if is_symlink {
        fs::read_link(path).ok()
    } else {
        None
    };
    let is_dir = if is_symlink {
        fs::metadata(path).ok().is_some_and(|m| m.is_dir())
    } else {
        sym_meta.is_dir()
    };
    let kind = classify_entry(path, is_dir, is_symlink);
    let mime = mime_type_for(path);
    let image_dimensions = if !is_dir && mime.starts_with("image/") {
        probe_image_dimensions(path)
    } else {
        None
    };
    let preview = if !is_dir && kind != EntryKind::DiskImage {
        read_text_preview(path)
    } else {
        None
    };
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    Ok(FileMetadata {
        path: path.to_path_buf(),
        name,
        mime,
        kind,
        size_bytes: if is_dir { 0 } else { sym_meta.len() },
        mode: sym_meta.mode() & 0o7777,
        uid: sym_meta.uid(),
        gid: sym_meta.gid(),
        owner_name: lookup_username(sym_meta.uid()),
        group_name: lookup_groupname(sym_meta.gid()),
        modified_epoch_s: sym_meta.modified().map(system_time_epoch_s).unwrap_or(0),
        is_symlink,
        symlink_target,
        image_dimensions,
        preview,
        trash_original,
    })
}

pub fn unique_dest(dir: &Path, name: &str) -> PathBuf {
    let direct = dir.join(name);
    if fs::symlink_metadata(&direct).is_err() {
        return direct;
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|s| s.to_str());
    for n in 2..=9999 {
        let candidate = match ext {
            Some(e) if !e.is_empty() => dir.join(format!("{stem} ({n}).{e}")),
            _ => dir.join(format!("{stem} ({n})")),
        };
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    direct
}

pub fn validate_entry_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty".into());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("Name cannot be '.' or '..'".into());
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err("Name cannot contain path separators ('/' or '\\')".into());
    }
    if trimmed.contains('\0') || trimmed.chars().any(char::is_control) {
        return Err("Name cannot contain control characters".into());
    }
    if trimmed.len() > 255 {
        return Err("Name cannot exceed 255 bytes".into());
    }
    Ok(trimmed)
}

pub fn validate_new_entry_name(parent: &Path, name: &str) -> Result<String, String> {
    let valid = validate_entry_name(name)?;
    if fs::symlink_metadata(parent.join(valid)).is_ok() {
        return Err(format!("'{valid}' already exists in this folder"));
    }
    Ok(valid.to_owned())
}

pub fn validate_rename_target(target: &Path, new_name: &str) -> Result<String, String> {
    let valid = validate_entry_name(new_name)?;
    let parent = target.parent().ok_or("Item has no parent directory")?;
    let dst = parent.join(valid);
    if dst != target && fs::symlink_metadata(&dst).is_ok() {
        return Err(format!("'{valid}' already exists in this folder"));
    }
    Ok(valid.to_owned())
}

pub fn create_folder(parent: &Path, name: &str) -> Result<(PathBuf, UndoAction), String> {
    let target = if name.trim().is_empty() {
        unique_dest(parent, "New Folder")
    } else {
        let valid = validate_entry_name(name)?;
        let p = parent.join(valid);
        if fs::symlink_metadata(&p).is_ok() {
            return Err(format!("Already exists: {valid}"));
        }
        p
    };
    fs::create_dir(&target).map_err(|e| format!("Create folder failed: {e}"))?;
    Ok((target.clone(), UndoAction::CreateFolder { path: target }))
}

pub fn create_file(parent: &Path, name: &str) -> Result<(PathBuf, UndoAction), String> {
    let target = if name.trim().is_empty() {
        unique_dest(parent, "Untitled.txt")
    } else {
        let valid = validate_entry_name(name)?;
        let p = parent.join(valid);
        if fs::symlink_metadata(&p).is_ok() {
            return Err(format!("Already exists: {valid}"));
        }
        p
    };
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| format!("Create file failed: {e}"))?;
    Ok((target.clone(), UndoAction::CreateFile { path: target }))
}

pub fn rename_entry(src: &Path, new_name: &str) -> Result<(PathBuf, UndoAction), String> {
    let valid = validate_entry_name(new_name)?;
    let parent = src.parent().ok_or("Item has no parent directory")?;
    let dst = parent.join(valid);
    if dst == src {
        return Ok((
            dst.clone(),
            UndoAction::Rename {
                from: src.to_path_buf(),
                to: dst,
            },
        ));
    }
    if fs::symlink_metadata(&dst).is_ok() {
        return Err(format!("Target already exists: {valid}"));
    }
    fs::rename(src, &dst).map_err(|e| format!("Rename failed: {e}"))?;
    Ok((
        dst.clone(),
        UndoAction::Rename {
            from: src.to_path_buf(),
            to: dst,
        },
    ))
}

pub fn count_tree_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        let mut total = 0u64;
        if let Ok(rd) = fs::read_dir(path) {
            for e in rd.flatten() {
                total = total.saturating_add(count_tree_bytes(&e.path()));
            }
        }
        total
    } else {
        meta.len()
    }
}

pub fn copy_entry_progress(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    bytes_done: &mut u64,
    on_progress: &mut dyn FnMut(u64, &str),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Operation cancelled".into());
    }
    let meta = fs::symlink_metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    let label = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src).map_err(|e| format!("readlink {}: {e}", src.display()))?;
        std::os::unix::fs::symlink(&target, dst)
            .map_err(|e| format!("symlink {}: {e}", dst.display()))?;
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
        let rd = fs::read_dir(src).map_err(|e| format!("readdir {}: {e}", src.display()))?;
        for entry in rd.flatten() {
            copy_entry_progress(
                &entry.path(),
                &dst.join(entry.file_name()),
                cancel,
                bytes_done,
                on_progress,
            )?;
        }
        return Ok(());
    }
    if !meta.is_file() {
        return Err(format!("Unsupported special file: {}", src.display()));
    }
    let mut reader = fs::File::open(src).map_err(|e| format!("open {}: {e}", src.display()))?;
    // Unlink any existing symlink/file at dst and open with O_CREAT|O_EXCL|O_NOFOLLOW
    // so Replace never follows an existing symlink target.
    let mut writer = crate::safe_fs::create_file_nofollow_abs(dst, true, 0o644)
        .map_err(|e| format!("create {}: {e}", dst.display()))?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            drop(writer);
            let _ = fs::remove_file(dst);
            return Err("Operation cancelled".into());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", src.display()))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("write {}: {e}", dst.display()))?;
        *bytes_done = bytes_done.saturating_add(n as u64);
        on_progress(*bytes_done, &label);
    }
    let _ = fs::set_permissions(dst, meta.permissions());
    Ok(())
}

pub fn copy_to_dir(
    src: &Path,
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &AtomicBool,
    bytes_done: &mut u64,
    on_progress: &mut dyn FnMut(u64, &str),
) -> Result<Option<PathBuf>, String> {
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("Source has no filename")?;
    if src.is_dir() {
        let src_c = src.canonicalize().unwrap_or_else(|_| src.to_path_buf());
        let dst_c = dest_dir
            .canonicalize()
            .unwrap_or_else(|_| dest_dir.to_path_buf());
        if dst_c.starts_with(&src_c) {
            return Err("Cannot copy a folder into itself".into());
        }
    }
    let direct = dest_dir.join(&name);
    let dst = if fs::symlink_metadata(&direct).is_ok() {
        match policy {
            ConflictPolicy::Skip => return Ok(None),
            ConflictPolicy::KeepBoth => unique_dest(dest_dir, &name),
            ConflictPolicy::Replace => {
                if direct == src {
                    unique_dest(dest_dir, &name)
                } else {
                    direct
                }
            }
        }
    } else {
        direct
    };
    copy_entry_progress(src, &dst, cancel, bytes_done, on_progress)?;
    Ok(Some(dst))
}

pub fn move_to_dir(
    src: &Path,
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &AtomicBool,
    bytes_done: &mut u64,
    on_progress: &mut dyn FnMut(u64, &str),
) -> Result<Option<(PathBuf, UndoAction)>, String> {
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("Source has no filename")?;
    if src.is_dir() {
        let src_c = src.canonicalize().unwrap_or_else(|_| src.to_path_buf());
        let dst_c = dest_dir
            .canonicalize()
            .unwrap_or_else(|_| dest_dir.to_path_buf());
        if dst_c.starts_with(&src_c) {
            return Err("Cannot move a folder into itself".into());
        }
    }
    let direct = dest_dir.join(&name);
    if direct == src {
        return Ok(None);
    }
    let dst = if fs::symlink_metadata(&direct).is_ok() {
        match policy {
            ConflictPolicy::Skip => return Ok(None),
            ConflictPolicy::KeepBoth => unique_dest(dest_dir, &name),
            ConflictPolicy::Replace => {
                remove_entry_permanent(&direct)?;
                direct
            }
        }
    } else {
        direct
    };
    if fs::rename(src, &dst).is_err() {
        copy_entry_progress(src, &dst, cancel, bytes_done, on_progress)?;
        remove_entry_permanent(src)?;
    }
    Ok(Some((
        dst.clone(),
        UndoAction::Move {
            from: src.to_path_buf(),
            to: dst,
        },
    )))
}

pub fn duplicate_entry(src: &Path) -> Result<PathBuf, String> {
    let parent = src.parent().ok_or("Item has no parent directory")?;
    let cancel = AtomicBool::new(false);
    let mut done = 0u64;
    copy_to_dir(
        src,
        parent,
        ConflictPolicy::KeepBoth,
        &cancel,
        &mut done,
        &mut |_, _| {},
    )?
    .ok_or_else(|| "Duplicate skipped".into())
}

fn encode_trash_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode_trash_path(encoded: &str) -> PathBuf {
    let b = encoded.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

pub fn trash_entry(src: &Path, trash_root: &Path) -> Result<(PathBuf, UndoAction), String> {
    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    fs::create_dir_all(&files_dir).map_err(|e| format!("Trash files dir: {e}"))?;
    fs::create_dir_all(&info_dir).map_err(|e| format!("Trash info dir: {e}"))?;
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("Item has no filename")?;
    let dst = unique_dest(&files_dir, &name);
    let dst_name = dst
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("Invalid trash destination")?;
    let info_path = info_dir.join(format!("{dst_name}.trashinfo"));
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ts = crate::model::format_timestamp(epoch).replace(' ', "T");
    let info_body = format!(
        "[Trash Info]\nPath={}\nDeletionDate={ts}:00\n",
        encode_trash_path(&src.to_string_lossy())
    );
    fs::write(&info_path, info_body).map_err(|e| format!("Write .trashinfo: {e}"))?;
    if let Err(rename_err) = fs::rename(src, &dst) {
        let cancel = AtomicBool::new(false);
        let mut done = 0u64;
        if copy_entry_progress(src, &dst, &cancel, &mut done, &mut |_, _| {}).is_ok() {
            if let Err(e) = remove_entry_permanent(src) {
                let _ = fs::remove_file(&info_path);
                return Err(format!("Cleanup after trash copy failed: {e}"));
            }
        } else {
            let _ = fs::remove_file(&info_path);
            return Err(format!("Move to Trash failed: {rename_err}"));
        }
    }
    Ok((
        dst.clone(),
        UndoAction::Trash {
            trashed_file: dst,
            info_file: info_path,
            original: src.to_path_buf(),
        },
    ))
}

pub fn list_trash(
    trash_root: &Path,
    sort_key: SortKey,
    sort_order: SortOrder,
) -> Vec<DirEntryItem> {
    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    let Ok(rd) = fs::read_dir(&files_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in rd.flatten() {
        let p = item.path();
        let Some(mut entry) = entry_from_path(p) else {
            continue;
        };
        entry.is_trashed = true;
        let info_path = info_dir.join(format!("{}.trashinfo", entry.name));
        if let Ok(info) = fs::read_to_string(&info_path) {
            for line in info.lines() {
                if let Some(raw_orig) = line.strip_prefix("Path=") {
                    entry.trash_original = Some(decode_trash_path(raw_orig.trim()));
                }
            }
        }
        out.push(entry);
    }
    sort_entries(&mut out, sort_key, sort_order, GroupBy::None);
    out
}

pub fn restore_from_trash(trashed_file: &Path, trash_root: &Path) -> Result<PathBuf, String> {
    let name = trashed_file
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or("Invalid trashed item")?;
    let info_path = trash_root.join("info").join(format!("{name}.trashinfo"));
    let info = fs::read_to_string(&info_path)
        .map_err(|e| format!("Missing trash metadata ({}): {e}", info_path.display()))?;
    let original = info
        .lines()
        .find_map(|l| l.strip_prefix("Path="))
        .map(|v| decode_trash_path(v.trim()))
        .ok_or("Trash metadata missing original Path")?;
    if !original.is_absolute()
        || original
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Refusing unsafe original path in Trash metadata".into());
    }
    let parent = original
        .parent()
        .ok_or("Original path has no parent directory")?;
    fs::create_dir_all(parent).map_err(|e| format!("Create restore parent dir: {e}"))?;
    let target = if fs::symlink_metadata(&original).is_ok() {
        unique_dest(
            parent,
            original
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&name),
        )
    } else {
        original
    };
    if fs::rename(trashed_file, &target).is_err() {
        let cancel = AtomicBool::new(false);
        let mut done = 0u64;
        copy_entry_progress(trashed_file, &target, &cancel, &mut done, &mut |_, _| {})?;
        remove_entry_permanent(trashed_file)?;
    }
    let _ = fs::remove_file(&info_path);
    Ok(target)
}

pub fn remove_entry_permanent(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|e| format!("Delete folder failed: {e}"))
    } else {
        fs::remove_file(path).map_err(|e| format!("Delete file failed: {e}"))
    }
}

pub fn apply_undo(action: UndoAction) -> Result<String, String> {
    match action {
        UndoAction::Rename { from, to } | UndoAction::Move { from, to } => {
            if fs::symlink_metadata(&from).is_ok() {
                return Err(format!("Cannot undo: {} already exists", from.display()));
            }
            fs::rename(&to, &from).map_err(|e| format!("Undo failed: {e}"))?;
            Ok(format!(
                "Restored {}",
                from.file_name().unwrap_or_default().to_string_lossy()
            ))
        }
        UndoAction::CreateFolder { path } => {
            fs::remove_dir(&path).map_err(|e| format!("Undo create folder failed: {e}"))?;
            Ok("Removed created folder".into())
        }
        UndoAction::CreateFile { path } => {
            let meta = fs::symlink_metadata(&path).map_err(|e| format!("Undo stat failed: {e}"))?;
            if meta.len() > 0 {
                return Err("Cannot undo create file: file is no longer empty".into());
            }
            fs::remove_file(&path).map_err(|e| format!("Undo create file failed: {e}"))?;
            Ok("Removed created file".into())
        }
        UndoAction::Trash {
            trashed_file,
            info_file,
            original,
        } => {
            if fs::symlink_metadata(&original).is_ok() {
                return Err(format!(
                    "Cannot undo Trash: {} already exists",
                    original.display()
                ));
            }
            if let Some(p) = original.parent() {
                fs::create_dir_all(p).map_err(|e| format!("Undo mkdir failed: {e}"))?;
            }
            if fs::rename(&trashed_file, &original).is_err() {
                let cancel = AtomicBool::new(false);
                let mut done = 0u64;
                copy_entry_progress(&trashed_file, &original, &cancel, &mut done, &mut |_, _| {})?;
                remove_entry_permanent(&trashed_file)?;
            }
            let _ = fs::remove_file(&info_file);
            Ok(format!(
                "Restored {}",
                original.file_name().unwrap_or_default().to_string_lossy()
            ))
        }
    }
}

/// Checks whether `err` looks like `io::ErrorKind::PermissionDenied` message (for honest UI state).
pub fn is_permission_denied_err(msg: &str) -> bool {
    let l = msg.to_ascii_lowercase();
    l.contains("permission denied") || l.contains("os error 13")
}

#[allow(dead_code)]
fn _assert_io_send() {
    let _: fn() -> io::ErrorKind = || io::ErrorKind::Other;
}
