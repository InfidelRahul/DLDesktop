// SPDX-License-Identifier: MIT OR Apache-2.0
//! Versioned per-document navigation and viewport state persistence
//! (`DLDOCSTATE01`), keyed by canonical path and Unix `(dev, ino)` file
//! identity so switching tabs, saving, reopening, restarting, or renaming files
//! restores cursor, selection, vertical/horizontal scroll, and Markdown preview
//! position safely.
//!
//! Temporary and privileged working-copy paths are never persisted.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use dl_kit::sdk::editor::save_file_atomic;

use crate::prefs::{default_state_dir, PreviewMode};

const STATE_MAGIC: &str = "DLDOCSTATE01";
const MAX_ENTRIES: usize = 256;
const MAX_STATE_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PARSE_LINES: usize = 2048;

#[derive(Clone, Debug, PartialEq)]
pub struct SavedDocumentState {
    pub path: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub vertical_scroll: usize,
    pub horizontal_scroll: i32,
    pub preview_scroll_y: i32,
    pub cursor_byte: usize,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub selection_anchor: Option<usize>,
    pub active_pane: PreviewMode,
    pub split_ratio: f32,
    pub read_only: bool,
    pub content_hash: u64,
    pub updated_epoch_s: u64,
}

pub fn content_fingerprint(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub fn default_doc_state_path() -> PathBuf {
    default_state_dir().join("dl-edit-docstate.v1")
}

/// Returns `true` for temporary or privileged working-copy paths whose
/// navigation state must not be persisted permanently.
pub fn is_ephemeral_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.contains("dl-edit-priv-")
        || s.contains(".recovery")
        || s.contains("sudoedit")
        || s.contains("/var/tmp/")
}

pub fn canonical_identity(path: &Path) -> Option<(PathBuf, u64, u64)> {
    if is_ephemeral_path(path) {
        return None;
    }
    let canon = path.canonicalize().ok()?;
    if is_ephemeral_path(&canon) {
        return None;
    }
    let meta = fs::metadata(&canon).ok()?;
    Some((canon, meta.dev(), meta.ino()))
}

fn now_epoch_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn encode_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\t' => out.push_str("%09"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_str(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            let byte = u8::from_str_radix(hex, 16).ok()?;
            out.push(byte);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[derive(Clone, Debug, Default)]
pub struct DocumentStateStore {
    by_path: BTreeMap<PathBuf, SavedDocumentState>,
}

fn sanitize_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.25, 0.75)
    } else {
        0.5
    }
}

impl DocumentStateStore {
    pub fn load(path: &Path) -> Self {
        Self::load_checked(path).unwrap_or_default()
    }

    /// Loads persisted document state with strict size, format-version, and
    /// entry-count bounds. Missing files return an empty store (`Ok`).
    pub fn load_checked(path: &Path) -> Result<Self, String> {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(e) => return Err(format!("open document state {}: {e}", path.display())),
        };
        let mut buf = Vec::new();
        file.take(MAX_STATE_FILE_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("read document state {}: {e}", path.display()))?;
        if buf.len() as u64 > MAX_STATE_FILE_BYTES {
            return Err(format!(
                "document state {} exceeds {} byte limit",
                path.display(),
                MAX_STATE_FILE_BYTES
            ));
        }
        let raw = std::str::from_utf8(&buf)
            .map_err(|_| format!("document state {} is not valid UTF-8", path.display()))?;
        Ok(Self::parse(raw))
    }

    pub fn parse(raw: &str) -> Self {
        let mut lines = raw.lines();
        if lines.next().map(str::trim) != Some(STATE_MAGIC) {
            return Self::default();
        }
        let mut by_path = BTreeMap::new();
        for line in lines.take(MAX_PARSE_LINES) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 15 {
                continue;
            }
            let Some(p_str) = decode_str(cols[0]) else {
                continue;
            };
            let path = PathBuf::from(p_str);
            if is_ephemeral_path(&path) {
                continue;
            }
            let (Ok(dev), Ok(ino), Ok(vs), Ok(hs), Ok(ps), Ok(cb), Ok(cl), Ok(cc)) = (
                cols[1].parse::<u64>(),
                cols[2].parse::<u64>(),
                cols[3].parse::<usize>(),
                cols[4].parse::<i32>(),
                cols[5].parse::<i32>(),
                cols[6].parse::<usize>(),
                cols[7].parse::<usize>(),
                cols[8].parse::<usize>(),
            ) else {
                continue;
            };
            let anchor = if cols[9] == "-" {
                None
            } else {
                cols[9].parse::<usize>().ok()
            };
            let active_pane = PreviewMode::from_key(cols[10]);
            let Ok(split_ratio) = cols[11].parse::<f32>() else {
                continue;
            };
            if !split_ratio.is_finite() {
                continue;
            }
            let read_only = cols[12] == "1";
            let Ok(content_hash) = u64::from_str_radix(cols[13], 16) else {
                continue;
            };
            let Ok(updated_epoch_s) = cols[14].parse::<u64>() else {
                continue;
            };
            by_path.insert(
                path.clone(),
                SavedDocumentState {
                    path,
                    dev,
                    ino,
                    vertical_scroll: vs,
                    horizontal_scroll: hs.max(0),
                    preview_scroll_y: ps.max(0),
                    cursor_byte: cb,
                    cursor_line: cl,
                    cursor_col: cc,
                    selection_anchor: anchor,
                    active_pane,
                    split_ratio: sanitize_split_ratio(split_ratio),
                    read_only,
                    content_hash,
                    updated_epoch_s,
                },
            );
        }
        let mut store = Self { by_path };
        store.prune_to_limit();
        store
    }

    fn prune_to_limit(&mut self) {
        if self.by_path.len() > MAX_ENTRIES {
            let mut keys: Vec<(PathBuf, u64)> = self
                .by_path
                .iter()
                .map(|(k, v)| (k.clone(), v.updated_epoch_s))
                .collect();
            keys.sort_by_key(|(_, ts)| *ts);
            let remove_n = self.by_path.len() - MAX_ENTRIES;
            for (k, _) in keys.into_iter().take(remove_n) {
                self.by_path.remove(&k);
            }
        }
    }

    pub fn serialize(&self) -> String {
        let mut entries: Vec<&SavedDocumentState> = self.by_path.values().collect();
        entries.sort_by_key(|a| std::cmp::Reverse(a.updated_epoch_s));
        entries.truncate(MAX_ENTRIES);
        let mut out = format!("{STATE_MAGIC}\n");
        for e in entries {
            let anchor_s = e
                .selection_anchor
                .map_or_else(|| "-".to_owned(), |a| a.to_string());
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{}\t{:016x}\t{}\n",
                encode_str(&e.path.to_string_lossy()),
                e.dev,
                e.ino,
                e.vertical_scroll,
                e.horizontal_scroll.max(0),
                e.preview_scroll_y.max(0),
                e.cursor_byte,
                e.cursor_line,
                e.cursor_col,
                anchor_s,
                e.active_pane.key(),
                sanitize_split_ratio(e.split_ratio),
                u8::from(e.read_only),
                e.content_hash,
                e.updated_epoch_s,
            ));
        }
        out
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_file_atomic(path, self.serialize().as_bytes()).map(|_| ())
    }

    pub fn upsert(&mut self, mut entry: SavedDocumentState) {
        if is_ephemeral_path(&entry.path) {
            return;
        }
        entry.updated_epoch_s = now_epoch_s();
        entry.split_ratio = sanitize_split_ratio(entry.split_ratio);
        entry.horizontal_scroll = entry.horizontal_scroll.max(0);
        entry.preview_scroll_y = entry.preview_scroll_y.max(0);
        self.by_path.insert(entry.path.clone(), entry);
        self.prune_to_limit();
    }

    /// Looks up saved state by canonical path first, falling back to Unix
    /// `(dev, ino)` identity so renamed/moved documents preserve viewport state.
    pub fn lookup(&self, path: &Path) -> Option<&SavedDocumentState> {
        let (canon, dev, ino) = canonical_identity(path)?;
        if let Some(exact) = self.by_path.get(&canon) {
            return Some(exact);
        }
        if dev != 0 || ino != 0 {
            return self
                .by_path
                .values()
                .filter(|s| s.dev == dev && s.ino == ino)
                .max_by_key(|s| s.updated_epoch_s);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_doc_state_handles_rename_and_ignores_corrupt_or_ephemeral_lines() {
        let dir = std::env::temp_dir().join(format!("dl_edit_dstate_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.md");
        fs::write(&file, "line1\nline2\nline3\n").unwrap();
        let (canon, dev, ino) = canonical_identity(&file).unwrap();

        let mut store = DocumentStateStore::default();
        store.upsert(SavedDocumentState {
            path: canon.clone(),
            dev,
            ino,
            vertical_scroll: 12,
            horizontal_scroll: 40,
            preview_scroll_y: 85,
            cursor_byte: 10,
            cursor_line: 1,
            cursor_col: 4,
            selection_anchor: Some(6),
            active_pane: PreviewMode::Split,
            split_ratio: 0.62,
            read_only: true,
            content_hash: content_fingerprint(b"line1\nline2\nline3\n"),
            updated_epoch_s: 0,
        });
        // Ephemeral privileged working copy is ignored.
        store.upsert(SavedDocumentState {
            path: PathBuf::from("/tmp/dl-edit-priv-123/shadow"),
            dev: 1,
            ino: 2,
            vertical_scroll: 5,
            horizontal_scroll: 0,
            preview_scroll_y: 0,
            cursor_byte: 0,
            cursor_line: 0,
            cursor_col: 0,
            selection_anchor: None,
            active_pane: PreviewMode::EditorOnly,
            split_ratio: 0.5,
            read_only: false,
            content_hash: 0,
            updated_epoch_s: 0,
        });

        let state_file = dir.join("state.v1");
        store.save(&state_file).unwrap();

        // Corrupt line mixed with valid file is skipped cleanly.
        let mut raw = fs::read_to_string(&state_file).unwrap();
        raw.push_str("corrupt\tline\n");
        let parsed = DocumentStateStore::parse(&raw);
        let found = parsed.lookup(&file).expect("found by path");
        assert_eq!(found.vertical_scroll, 12);
        assert_eq!(found.horizontal_scroll, 40);
        assert_eq!(found.preview_scroll_y, 85);
        assert_eq!(found.active_pane, PreviewMode::Split);
        assert_eq!(found.selection_anchor, Some(6));
        assert!(found.read_only);

        // Renamed file preserves state via (dev, ino).
        let renamed = dir.join("renamed.md");
        fs::rename(&file, &renamed).unwrap();
        let found_renamed = parsed.lookup(&renamed).expect("found by dev+ino");
        assert_eq!(found_renamed.vertical_scroll, 12);

        // Wrong header version safely returns empty defaults.
        assert!(DocumentStateStore::parse("OLDMAGIC\n").by_path.is_empty());

        // Non-finite split_ratio (NaN/inf) is rejected cleanly.
        let nan_line = format!(
            "{STATE_MAGIC}\n/tmp/x.rs\t1\t2\t3\t0\t0\t0\t0\t0\t-\teditor\tNaN\t0\t0000000000000000\t10\n"
        );
        assert!(DocumentStateStore::parse(&nan_line).by_path.is_empty());

        // Invalid UTF-8 rejected cleanly by load_checked.
        let bad_utf8 = dir.join("bad_utf8.v1");
        fs::write(&bad_utf8, [0xffu8, 0xfe, 0xfd]).unwrap();
        assert!(DocumentStateStore::load_checked(&bad_utf8).is_err());

        // Oversized (> 4 MiB) state file rejected cleanly by load_checked.
        let huge = dir.join("huge.v1");
        let f = fs::File::create(&huge).unwrap();
        f.set_len(MAX_STATE_FILE_BYTES + 16).unwrap();
        assert!(DocumentStateStore::load_checked(&huge).is_err());

        // MAX_ENTRIES bound enforced cleanly.
        for i in 0..(MAX_ENTRIES + 20) {
            store.upsert(SavedDocumentState {
                path: PathBuf::from(format!("/tmp/doc_{i}.txt")),
                dev: 1,
                ino: i as u64 + 10,
                vertical_scroll: i,
                horizontal_scroll: 0,
                preview_scroll_y: 0,
                cursor_byte: 0,
                cursor_line: 0,
                cursor_col: 0,
                selection_anchor: None,
                active_pane: PreviewMode::EditorOnly,
                split_ratio: 0.5,
                read_only: false,
                content_hash: 0,
                updated_epoch_s: 0,
            });
        }
        assert!(store.by_path.len() <= MAX_ENTRIES);

        let _ = fs::remove_dir_all(&dir);
    }
}
