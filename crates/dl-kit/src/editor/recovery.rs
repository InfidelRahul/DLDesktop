// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safe atomic file saving, autosave recovery snapshots, external modification
//! conflict detection, and recent-documents tracking.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` durably and atomically via a unique temp file, `File::sync_all()`,
/// atomic `fs::rename()`, and parent-directory `sync_all()`.
pub fn save_file_atomic(path: &Path, bytes: &[u8]) -> Result<Option<SystemTime>, String> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => {
            fs::create_dir_all(p).map_err(|e| format!("create dir: {e}"))?;
            p
        }
        _ => Path::new("."),
    };
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dl_doc");
    let tmp = parent.join(format!(
        ".{file_name}.dl_tmp_{}_{}",
        std::process::id(),
        seq
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("create temp: {e}"))?;
    if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(&tmp);
        return Err(format!("write/sync temp: {e}"));
    }
    drop(f);
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("atomic rename: {e}"));
    }
    // Sync parent directory entry so the rename itself survives sudden power loss.
    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(fs::metadata(path).ok().and_then(|m| m.modified().ok()))
}

/// Returns `true` when the file on disk has been modified since `known_mtime`.
pub fn file_modified_externally(path: &Path, known_mtime: Option<SystemTime>) -> bool {
    let Some(expected) = known_mtime else {
        return false;
    };
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .is_some_and(|actual| actual != expected)
}

fn sanitize_doc_key(doc_key: &str) -> String {
    doc_key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Writes an autosave crash-recovery copy under `recovery_dir`.
pub fn write_recovery_snapshot(
    recovery_dir: &Path,
    doc_key: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let target = recovery_dir.join(format!("{}.recovery", sanitize_doc_key(doc_key)));
    save_file_atomic(&target, bytes)?;
    Ok(target)
}

pub fn load_recovery_snapshot(recovery_dir: &Path, doc_key: &str) -> Option<Vec<u8>> {
    fs::read(recovery_dir.join(format!("{}.recovery", sanitize_doc_key(doc_key)))).ok()
}

pub fn clear_recovery_snapshot(recovery_dir: &Path, doc_key: &str) {
    let _ = fs::remove_file(recovery_dir.join(format!("{}.recovery", sanitize_doc_key(doc_key))));
}

/// Lists all pending crash-recovery drafts `(doc_key, bytes)` sorted by key.
pub fn list_recovery_snapshots(recovery_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let Ok(rd) = fs::read_dir(recovery_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("recovery") {
            continue;
        }
        if let (Some(stem), Ok(bytes)) = (p.file_stem().and_then(|s| s.to_str()), fs::read(&p)) {
            out.push((stem.to_owned(), bytes));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Bounded deduplicated MRU recent-documents tracker.
#[derive(Clone, Debug, Default)]
pub struct RecentDocuments {
    paths: Vec<PathBuf>,
    limit: usize,
}

impl RecentDocuments {
    pub fn new(limit: usize) -> Self {
        Self {
            paths: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn push(&mut self, path: PathBuf) {
        self.paths.retain(|p| p != &path);
        self.paths.insert(0, path);
        self.paths.truncate(self.limit);
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_save_recovery_conflict_and_recent_docs_work() {
        let dir = std::env::temp_dir().join(format!("dl_edit_rec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("note.md");
        let mtime = save_file_atomic(&file, b"hello").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"hello");
        assert!(!file_modified_externally(&file, mtime));

        let snap = write_recovery_snapshot(&dir.join("recovery"), "note_1", b"draft").unwrap();
        assert!(snap.is_file());
        assert_eq!(
            load_recovery_snapshot(&dir.join("recovery"), "note_1").as_deref(),
            Some(b"draft".as_slice())
        );
        let all = list_recovery_snapshots(&dir.join("recovery"));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, "note_1");
        clear_recovery_snapshot(&dir.join("recovery"), "note_1");
        assert!(load_recovery_snapshot(&dir.join("recovery"), "note_1").is_none());

        let mut mru = RecentDocuments::new(2);
        mru.push(PathBuf::from("/a"));
        mru.push(PathBuf::from("/b"));
        mru.push(PathBuf::from("/c"));
        assert_eq!(mru.items(), &[PathBuf::from("/c"), PathBuf::from("/b")]);
        let _ = fs::remove_dir_all(&dir);
    }
}
