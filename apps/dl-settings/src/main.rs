// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-settings`: native first-party System Settings application for DLDesktop
//! built on `dl_kit::sdk`, `dl-design`, and Horizon Luminous Glass (`HLG`).

mod app;
mod display_bridge;
mod preview;
mod schema;
mod sysinfo;
mod views;

#[cfg(test)]
mod tests;

use std::time::Duration;

use dl_kit::sdk::app::{AppConfig, AppRuntime, Environment};

fn main() {
    let runtime = AppRuntime::new(
        app::SettingsRuntimeApp::new(schema::default_config_dir()),
        AppConfig {
            app_id: "org.dl.settings".into(),
            name: "Settings".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        dl_platform_linux::services::linux_service_registry(),
    );
    if let Err(err) = dl_kit::sdk::run_application(runtime, Some(Duration::from_millis(100))) {
        eprintln!("dl-settings: {err}");
        std::process::exit(1);
    }
}
