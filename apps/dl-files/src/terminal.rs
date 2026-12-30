// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safe **Open Terminal Here** launcher delegating exclusively to DL Terminal
//! (`org.dl.terminal.desktop`) via structured argv (`--cwd`, `<canonical_path>`).
//!
//! Never interpolates directory paths into a shell command string and never
//! embeds a second terminal emulator.

use std::fs;
use std::path::{Path, PathBuf};

use dl_kit::sdk::services::ServiceRegistry;

pub const TERMINAL_DESKTOP_ID: &str = "org.dl.terminal.desktop";

/// Validates `dir` (canonicalizing symlinks and verifying directory readability)
/// and delegates launching to `launch` with exact structured argv.
pub fn open_terminal_here_with<F>(dir: &Path, launch: F) -> Result<PathBuf, String>
where
    F: FnOnce(&str, &[String]) -> Result<(), String>,
{
    if dir.as_os_str().is_empty() {
        return Err("Cannot open terminal: empty directory path".into());
    }
    let canon = dir
        .canonicalize()
        .map_err(|e| format!("Directory unavailable ({}): {e}", dir.display()))?;
    let meta = fs::metadata(&canon)
        .map_err(|e| format!("Cannot access directory ({}): {e}", canon.display()))?;
    if !meta.is_dir() {
        return Err(format!("Not a directory: {}", canon.display()));
    }
    fs::read_dir(&canon).map_err(|e| {
        format!(
            "Permission denied or inaccessible ({}): {e}",
            canon.display()
        )
    })?;

    let args = ["--cwd".to_owned(), canon.to_string_lossy().into_owned()];
    launch(TERMINAL_DESKTOP_ID, &args).map_err(|e| format!("Failed to launch DL Terminal: {e}"))?;
    Ok(canon)
}

pub fn open_terminal_here(dir: &Path, services: &ServiceRegistry) -> Result<PathBuf, String> {
    open_terminal_here_with(dir, |desktop_id, args| {
        services
            .app_launcher
            .launch_app(desktop_id, args)
            .map_err(|e| e.to_string())
    })
}
