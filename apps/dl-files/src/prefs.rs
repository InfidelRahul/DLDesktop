// SPDX-License-Identifier: MIT OR Apache-2.0
//! Atomic user preferences, starred folders, and recent locations for `dl-files`.

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{GroupBy, SortKey, SortOrder, ViewMode};

static PREF_SEQ: AtomicU64 = AtomicU64::new(0);
const MAX_STARRED: usize = 32;
const MAX_RECENT: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct FilesPrefs {
    pub view_mode: ViewMode,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_order: SortOrder,
    pub group_by: GroupBy,
    pub sidebar_width: u32,
    pub show_inspector: bool,
    pub starred: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
}

impl Default for FilesPrefs {
    fn default() -> Self {
        Self {
            view_mode: ViewMode::List,
            show_hidden: false,
            sort_key: SortKey::Name,
            sort_order: SortOrder::Asc,
            group_by: GroupBy::None,
            sidebar_width: 196,
            show_inspector: true,
            starred: Vec::new(),
            recent: Vec::new(),
        }
    }
}

pub fn default_prefs_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })
        .unwrap_or_else(env::temp_dir);
    base.join("dl").join("dl-files.conf")
}

fn encode_path(p: &Path) -> String {
    let mut out = String::new();
    for ch in p.to_string_lossy().chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_path(s: &str) -> Option<PathBuf> {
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
    String::from_utf8(out).ok().map(PathBuf::from)
}

impl FilesPrefs {
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut p = Self::default();
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "view" => {
                    p.view_mode = if v.trim() == "grid" {
                        ViewMode::Grid
                    } else {
                        ViewMode::List
                    };
                }
                "hidden" => p.show_hidden = v.trim() == "1",
                "sort_key" => p.sort_key = SortKey::from_key(v),
                "sort_order" => {
                    p.sort_order = if v.trim() == "desc" {
                        SortOrder::Desc
                    } else {
                        SortOrder::Asc
                    };
                }
                "group" => {
                    p.group_by = if v.trim() == "kind" {
                        GroupBy::Kind
                    } else {
                        GroupBy::None
                    };
                }
                "sidebar_width" => {
                    if let Ok(w) = v.trim().parse::<u32>() {
                        p.sidebar_width = w.clamp(140, 320);
                    }
                }
                "inspector" => p.show_inspector = v.trim() == "1",
                "starred" if p.starred.len() < MAX_STARRED => {
                    if let Some(sp) = decode_path(v) {
                        if !p.starred.contains(&sp) {
                            p.starred.push(sp);
                        }
                    }
                }
                "recent" if p.recent.len() < MAX_RECENT => {
                    if let Some(rp) = decode_path(v) {
                        if !p.recent.contains(&rp) {
                            p.recent.push(rp);
                        }
                    }
                }
                _ => {}
            }
        }
        p
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| format!("create prefs dir: {e}"))?;
        }
        let mut out = String::new();
        out.push_str(&format!(
            "view={}\n",
            if self.view_mode == ViewMode::Grid {
                "grid"
            } else {
                "list"
            }
        ));
        out.push_str(&format!("hidden={}\n", u8::from(self.show_hidden)));
        out.push_str(&format!("sort_key={}\n", self.sort_key.as_key()));
        out.push_str(&format!(
            "sort_order={}\n",
            if self.sort_order == SortOrder::Desc {
                "desc"
            } else {
                "asc"
            }
        ));
        out.push_str(&format!(
            "group={}\n",
            if self.group_by == GroupBy::Kind {
                "kind"
            } else {
                "none"
            }
        ));
        out.push_str(&format!(
            "sidebar_width={}\n",
            self.sidebar_width.clamp(140, 320)
        ));
        out.push_str(&format!("inspector={}\n", u8::from(self.show_inspector)));
        for s in self.starred.iter().take(MAX_STARRED) {
            out.push_str(&format!("starred={}\n", encode_path(s)));
        }
        for r in self.recent.iter().take(MAX_RECENT) {
            out.push_str(&format!("recent={}\n", encode_path(r)));
        }

        let seq = PREF_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("tmp_{}_{seq}", std::process::id()));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("create prefs temp: {e}"))?;
        if let Err(e) = f.write_all(out.as_bytes()).and_then(|()| f.sync_all()) {
            drop(f);
            let _ = fs::remove_file(&tmp);
            return Err(format!("write prefs: {e}"));
        }
        drop(f);
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("rename prefs: {e}")
        })?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Ok(d) = File::open(parent) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    }

    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(MAX_RECENT);
    }

    pub fn toggle_starred(&mut self, path: PathBuf) -> bool {
        if let Some(idx) = self.starred.iter().position(|p| p == &path) {
            self.starred.remove(idx);
            false
        } else {
            self.starred.insert(0, path);
            self.starred.truncate(MAX_STARRED);
            true
        }
    }
}
