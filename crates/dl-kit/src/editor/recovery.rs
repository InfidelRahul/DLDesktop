// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safe atomic file saving, autosave recovery snapshots, external modification
//! conflict detection, and recent-documents tracking.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Writes `bytes` atomically via temp file + rename in the destination directory.
pub fn save_file_atomic(path: &Path, bytes: &[u8]) -> Result<Option<SystemTime>, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
        }
    }
    let tmp = path.with_extension(format!("dl_tmp_{}", std::process::id()));
    fs::write(&tmp, bytes).map_err(|e| format!("write temp: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("atomic rename: {e}")
    })?;
    Ok(fs::metadata(path).ok().and_then(|m| m.modified().ok()))
}

/// Returns `true` when the file on disk has been modified since `known_mtime`.
pub fn file_modified_externally(path: &Path, known_mtime: Option<SystemTime>) -> bool {
    let Some(expected) = known_mtime else { return false };
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .is_some_and(|actual| actual != expected)
}

/// Writes an autosave crash-recovery copy under `recovery_dir`.
pub fn write_recovery_snapshot(recovery_dir: &Path, doc_key: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let safe_key: String = doc_key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let target = recovery_dir.join(format!("{safe_key}.recovery"));
    save_file_atomic(&target, bytes)?;
    Ok(target)
}

pub fn load_recovery_snapshot(recovery_dir: &Path, doc_key: &str) -> Option<Vec<u8>> {
    let safe_key: String = doc_key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    fs::read(recovery_dir.join(format!("{safe_key}.recovery"))).ok()
}

pub fn clear_recovery_snapshot(recovery_dir: &Path, doc_key: &str) {
    let safe_key: String = doc_key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let _ = fs::remove_file(recovery_dir.join(format!("{safe_key}.recovery")));
}

/// Bounded deduplicated MRU recent-documents tracker.
#[derive(Clone, Debug, Default)]
pub struct RecentDocuments {
    paths: Vec<PathBuf>,
    limit: usize,
}

impl RecentDocuments {
    pub fn new(limit: usize) -> Self {
        Self { paths: Vec::new(), limit: limit.max(1) }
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
        assert_eq!(load_recovery_snapshot(&dir.join("recovery"), "note_1").as_deref(), Some(b"draft".as_slice()));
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
