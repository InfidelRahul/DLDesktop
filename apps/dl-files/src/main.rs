// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-files`: complete first-party DLDesktop native file manager built on
//! `dl_kit::sdk` and Horizon Luminous Glass (`HLG`).

mod app;
mod archive;
mod fs_ops;
mod model;
mod mounts;
mod prefs;
mod safe_fs;
mod state;
mod tasks;
mod terminal;
mod thumbs;
mod views;

#[cfg(test)]
mod tests;

use std::env;
use std::path::PathBuf;
use std::time::Duration;

use dl_kit::sdk::app::{AppConfig, AppRuntime, Environment};

fn main() {
    let start = env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"));
    let runtime = AppRuntime::new(
        app::FilesRuntimeApp::new(start),
        AppConfig {
            app_id: "org.dl.files".into(),
            name: "DL Files".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        dl_platform_linux::services::linux_service_registry(),
    );
    if let Err(err) = dl_kit::sdk::run_application(runtime, Some(Duration::from_millis(80))) {
        eprintln!("dl-files: {err}");
        std::process::exit(1);
    }
}
