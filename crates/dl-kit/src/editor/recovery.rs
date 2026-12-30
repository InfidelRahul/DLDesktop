// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safe atomic file saving, checksummed crash-recovery snapshots with corrupt
//! draft quarantine, external modification conflict detection, and persisted
//! recent-documents tracking.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
const RECOVERY_MAGIC: &[u8; 8] = b"DLRCV01\n";

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Decoded autosave crash-recovery snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoverySnapshot {
    pub key: String,
    pub original_path: Option<PathBuf>,
    pub bytes: Vec<u8>,
}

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
    let existing_perms = fs::metadata(path).ok().map(|m| m.permissions());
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
    if let Some(perms) = existing_perms {
        let _ = f.set_permissions(perms);
    }
    drop(f);
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("atomic rename: {e}"));
    }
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

/// Encodes a checksummed snapshot envelope:
/// `DLRCV01\n` + `hash:16hex\n` + `path_len:decimal\n` + `path_bytes` + `\n` + `payload`.
fn encode_snapshot(original_path: Option<&Path>, bytes: &[u8]) -> Vec<u8> {
    let path_str = original_path
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let hash = fnv1a_64(bytes);
    let header = format!("DLRCV01\n{hash:016x}\n{}\n{path_str}\n", path_str.len());
    let mut out = Vec::with_capacity(header.len() + bytes.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Decodes a snapshot envelope, returning `Err` if a versioned snapshot header
/// or checksum is corrupted. Legacy raw `.recovery` files without `DLRCV01\n`
/// remain supported for backward compatibility.
fn decode_snapshot(raw: &[u8]) -> Result<(Option<PathBuf>, Vec<u8>), String> {
    if !raw.starts_with(RECOVERY_MAGIC) {
        if raw.contains(&0u8) && std::str::from_utf8(raw).is_err() {
            return Err("corrupt binary legacy recovery draft".into());
        }
        return Ok((None, raw.to_vec()));
    }
    let after_magic = &raw[RECOVERY_MAGIC.len()..];
    let Some(nl1) = after_magic.iter().position(|&b| b == b'\n') else {
        return Err("truncated recovery checksum header".into());
    };
    let hash_str = std::str::from_utf8(&after_magic[..nl1])
        .map_err(|_| "invalid recovery checksum encoding")?;
    let expected_hash =
        u64::from_str_radix(hash_str, 16).map_err(|_| "invalid recovery checksum hex")?;

    let after_hash = &after_magic[nl1 + 1..];
    let Some(nl2) = after_hash.iter().position(|&b| b == b'\n') else {
        return Err("truncated recovery path length".into());
    };
    let len_str = std::str::from_utf8(&after_hash[..nl2])
        .map_err(|_| "invalid recovery path length encoding")?;
    let path_len: usize = len_str
        .parse()
        .map_err(|_| "invalid recovery path length integer")?;

    let after_len = &after_hash[nl2 + 1..];
    if after_len.len() < path_len + 1 || after_len[path_len] != b'\n' {
        return Err("truncated recovery path payload".into());
    }
    let original_path = if path_len == 0 {
        None
    } else {
        let p = std::str::from_utf8(&after_len[..path_len])
            .map_err(|_| "invalid recovery path UTF-8")?;
        Some(PathBuf::from(p))
    };
    let payload = &after_len[path_len + 1..];
    let actual_hash = fnv1a_64(payload);
    if actual_hash != expected_hash {
        return Err(format!(
            "recovery checksum mismatch (expected {expected_hash:016x}, got {actual_hash:016x})"
        ));
    }
    Ok((original_path, payload.to_vec()))
}

/// Writes an autosave crash-recovery copy under `recovery_dir` with checksum envelope.
pub fn write_recovery_snapshot(
    recovery_dir: &Path,
    doc_key: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    write_recovery_snapshot_with_path(recovery_dir, doc_key, None, bytes)
}

/// Writes a checksummed recovery draft preserving optional original file path.
pub fn write_recovery_snapshot_with_path(
    recovery_dir: &Path,
    doc_key: &str,
    original_path: Option<&Path>,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let target = recovery_dir.join(format!("{}.recovery", sanitize_doc_key(doc_key)));
    let encoded = encode_snapshot(original_path, bytes);
    save_file_atomic(&target, &encoded)?;
    Ok(target)
}

pub fn load_recovery_snapshot(recovery_dir: &Path, doc_key: &str) -> Option<Vec<u8>> {
    let raw =
        fs::read(recovery_dir.join(format!("{}.recovery", sanitize_doc_key(doc_key)))).ok()?;
    decode_snapshot(&raw).ok().map(|(_, bytes)| bytes)
}

pub fn clear_recovery_snapshot(recovery_dir: &Path, doc_key: &str) {
    let _ = fs::remove_file(recovery_dir.join(format!("{}.recovery", sanitize_doc_key(doc_key))));
}

/// Lists all valid crash-recovery drafts `(doc_key, bytes)` sorted by key.
/// Corrupted snapshots are skipped safely without crashing.
pub fn list_recovery_snapshots(recovery_dir: &Path) -> Vec<(String, Vec<u8>)> {
    list_recovery_snapshots_detailed(recovery_dir)
        .0
        .into_iter()
        .map(|s| (s.key, s.bytes))
        .collect()
}

/// Lists all valid recovery snapshots along with a count of skipped corrupt files.
pub fn list_recovery_snapshots_detailed(recovery_dir: &Path) -> (Vec<RecoverySnapshot>, usize) {
    let Ok(rd) = fs::read_dir(recovery_dir) else {
        return (Vec::new(), 0);
    };
    let mut out = Vec::new();
    let mut corrupt_count = 0usize;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("recovery") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(raw) = fs::read(&p) else {
            corrupt_count += 1;
            continue;
        };
        match decode_snapshot(&raw) {
            Ok((original_path, bytes)) => out.push(RecoverySnapshot {
                key: stem.to_owned(),
                original_path,
                bytes,
            }),
            Err(_) => {
                // Quarantine corrupt snapshot with `.corrupt` extension so it is
                // neither silently discarded nor reloaded repeatedly.
                let quarantined = p.with_extension("recovery.corrupt");
                let _ = fs::rename(&p, quarantined);
                corrupt_count += 1;
            }
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    (out, corrupt_count)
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

    pub fn remove(&mut self, path: &Path) {
        self.paths.retain(|p| p != path);
    }

    pub fn clear(&mut self) {
        self.paths.clear();
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn save_to_file(&self, file: &Path) -> Result<(), String> {
        let body: String = self
            .paths
            .iter()
            .map(|p| format!("{}\n", p.to_string_lossy()))
            .collect();
        save_file_atomic(file, body.as_bytes()).map(|_| ())
    }

    pub fn load_from_file(file: &Path, limit: usize) -> Self {
        let mut rec = Self::new(limit);
        if let Ok(txt) = fs::read_to_string(file) {
            for line in txt.lines().rev() {
                let t = line.trim();
                if !t.is_empty() {
                    rec.push(PathBuf::from(t));
                }
            }
        }
        rec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_save_recovery_conflict_corrupt_quarantine_and_recent_docs_work() {
        let dir = std::env::temp_dir().join(format!("dl_edit_rec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("note.md");
        let mtime = save_file_atomic(&file, b"hello").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"hello");
        assert!(!file_modified_externally(&file, mtime));

        // Verify atomic save preserves executable/restrictive permissions.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
            let _ = save_file_atomic(&file, b"hello2").unwrap();
            let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o640);
        }

        let rec_dir = dir.join("recovery");
        let snap = write_recovery_snapshot_with_path(
            &rec_dir,
            "note_1",
            Some(Path::new("/tmp/note.md")),
            b"draft",
        )
        .unwrap();
        assert!(snap.is_file());
        assert_eq!(
            load_recovery_snapshot(&rec_dir, "note_1").as_deref(),
            Some(b"draft".as_slice())
        );
        // Write a corrupted versioned snapshot and ensure it is quarantined safely.
        fs::write(
            rec_dir.join("bad.recovery"),
            b"DLRCV01\ndeadbeef\n0\n\ntampered",
        )
        .unwrap();
        let (detailed, corrupt) = list_recovery_snapshots_detailed(&rec_dir);
        assert_eq!(corrupt, 1);
        assert_eq!(detailed.len(), 1);
        assert_eq!(detailed[0].key, "note_1");
        assert_eq!(
            detailed[0].original_path,
            Some(PathBuf::from("/tmp/note.md"))
        );
        assert!(rec_dir.join("bad.recovery.corrupt").exists());

        clear_recovery_snapshot(&rec_dir, "note_1");
        assert!(load_recovery_snapshot(&rec_dir, "note_1").is_none());

        let mru_path = dir.join("recent.txt");
        let mut mru = RecentDocuments::new(2);
        mru.push(PathBuf::from("/a"));
        mru.push(PathBuf::from("/b"));
        mru.push(PathBuf::from("/c"));
        assert_eq!(mru.items(), &[PathBuf::from("/c"), PathBuf::from("/b")]);
        mru.save_to_file(&mru_path).unwrap();
        let reloaded = RecentDocuments::load_from_file(&mru_path, 2);
        assert_eq!(
            reloaded.items(),
            &[PathBuf::from("/c"), PathBuf::from("/b")]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
