// SPDX-License-Identifier: MIT OR Apache-2.0
//! Versioned crash-safe session persistence wired to `AppConfig::restore_session`.

use std::fs;
use std::path::{Path, PathBuf};

use dl_core::Size;

use crate::runtime::window::{WindowPresentation, WindowRestoration};

pub const SESSION_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub version: u32,
    pub app_id: String,
    pub windows: Vec<WindowRestoration>,
    pub documents: Vec<(String, Option<String>)>,
}

impl SessionSnapshot {
    pub fn serialize_text(&self) -> String {
        let mut out = format!(
            "version={}\napp_id={}\n",
            self.version,
            sanitize(&self.app_id)
        );
        for w in &self.windows {
            let key = w.restore_key.as_deref().unwrap_or("");
            let pres = match w.presentation {
                WindowPresentation::Normal => "normal",
                WindowPresentation::Maximized => "maximized",
                WindowPresentation::Minimized => "minimized",
                WindowPresentation::Fullscreen => "fullscreen",
                WindowPresentation::Hidden => "hidden",
            };
            out.push_str(&format!(
                "window={}|{}|{}|{}\n",
                sanitize(key),
                w.last_size.width.clamp(120, 8192),
                w.last_size.height.clamp(120, 8192),
                pres
            ));
        }
        for (doc_type, uri) in &self.documents {
            out.push_str(&format!(
                "doc={}|{}\n",
                sanitize(doc_type),
                sanitize(uri.as_deref().unwrap_or(""))
            ));
        }
        out
    }

    /// Parses and validates a session file, returning `None` on corrupt, unsafe,
    /// or version-mismatched payloads so apps recover cleanly to defaults.
    pub fn parse_text(text: &str) -> Option<Self> {
        let mut version = None;
        let mut app_id = String::new();
        let mut windows = Vec::new();
        let mut documents = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let (k, v) = line.split_once('=')?;
            match k {
                "version" => version = v.parse::<u32>().ok(),
                "app_id" => app_id = v.to_owned(),
                "window" => {
                    let parts: Vec<&str> = v.split('|').collect();
                    if parts.len() != 4 {
                        return None;
                    }
                    let w = parts[1].parse::<u32>().ok()?.clamp(120, 8192);
                    let h = parts[2].parse::<u32>().ok()?.clamp(120, 8192);
                    let presentation = match parts[3] {
                        "maximized" => WindowPresentation::Maximized,
                        "minimized" => WindowPresentation::Minimized,
                        "fullscreen" => WindowPresentation::Fullscreen,
                        "hidden" => WindowPresentation::Hidden,
                        _ => WindowPresentation::Normal,
                    };
                    windows.push(WindowRestoration {
                        restore_key: (!parts[0].is_empty()).then(|| parts[0].to_owned()),
                        last_size: Size::new(w, h),
                        presentation,
                        focused_node_raw: None,
                    });
                }
                "doc" => {
                    let (dt, uri) = v.split_once('|')?;
                    if dt.is_empty() {
                        return None;
                    }
                    documents.push((dt.to_owned(), (!uri.is_empty()).then(|| uri.to_owned())));
                }
                _ => return None,
            }
        }
        if version != Some(SESSION_SCHEMA_VERSION) || app_id.is_empty() {
            return None;
        }
        Some(Self {
            version: SESSION_SCHEMA_VERSION,
            app_id,
            windows,
            documents,
        })
    }
}

fn sanitize(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c != '\n' && c != '\r' && c != '|')
        .collect()
}

pub fn default_session_path(app_id: &str) -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(std::env::temp_dir);
    let safe: String = app_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    base.join("dl/sessions").join(format!("{safe}.session"))
}

pub fn save_session_atomic(path: &Path, snapshot: &SessionSnapshot) -> Result<(), String> {
    crate::editor::recovery::save_file_atomic(path, snapshot.serialize_text().as_bytes())
        .map(|_| ())
}

pub fn load_session(path: &Path) -> Option<SessionSnapshot> {
    let text = fs::read_to_string(path).ok()?;
    SessionSnapshot::parse_text(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_persists_validates_clamps_and_rejects_corrupt_data() {
        let snap = SessionSnapshot {
            version: SESSION_SCHEMA_VERSION,
            app_id: "org.dl.edit".into(),
            windows: vec![WindowRestoration {
                restore_key: Some("main".into()),
                last_size: Size::new(800, 600),
                presentation: WindowPresentation::Maximized,
                focused_node_raw: None,
            }],
            documents: vec![("text/markdown".into(), Some("file:///tmp/a.md".into()))],
        };
        let encoded = snap.serialize_text();
        let parsed = SessionSnapshot::parse_text(&encoded).unwrap();
        assert_eq!(parsed.windows[0].last_size, Size::new(800, 600));
        assert_eq!(
            parsed.windows[0].presentation,
            WindowPresentation::Maximized
        );
        assert_eq!(parsed.documents.len(), 1);

        assert!(SessionSnapshot::parse_text("version=99\napp_id=x\n").is_none());
        assert!(SessionSnapshot::parse_text("corrupt garbage").is_none());
        let dir = std::env::temp_dir().join(format!("dl_sess_{}", std::process::id()));
        let path = dir.join("test.session");
        save_session_atomic(&path, &snap).unwrap();
        assert_eq!(load_session(&path).unwrap().app_id, "org.dl.edit");
        let _ = fs::remove_dir_all(&dir);
    }
}
