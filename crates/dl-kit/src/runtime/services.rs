// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral application service contracts and registry.
//!
//! Missing host capabilities explicitly return `ServiceError::Unsupported`
//! rather than silently pretending operations succeeded.

use std::collections::BTreeMap;
use std::fmt;

use dl_core::{AccentColor, ThemeMode};

use crate::a11y::A11yTree;
use crate::runtime::event::ImeEvent;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    Unsupported(String),
    Io(String),
    Cancelled,
    Denied(String),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(msg) => write!(f, "unsupported: {msg}"),
            Self::Io(msg) => write!(f, "io error: {msg}"),
            Self::Cancelled => write!(f, "cancelled"),
            Self::Denied(msg) => write!(f, "denied: {msg}"),
        }
    }
}

pub type ServiceResult<T> = Result<T, ServiceError>;

pub trait ClipboardService {
    fn read_text(&self) -> ServiceResult<Option<String>>;
    fn write_text(&mut self, text: &str) -> ServiceResult<()>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDialogOptions {
    pub title: String,
    pub initial_dir: Option<String>,
    pub default_name: Option<String>,
    pub filter_extensions: Vec<String>,
    pub allow_multiple: bool,
    pub pick_directory: bool,
}

pub trait FileDialogService {
    fn open(&self, opts: &FileDialogOptions) -> ServiceResult<Vec<String>>;
    fn save(&self, opts: &FileDialogOptions) -> ServiceResult<Option<String>>;
}

pub trait DragDropService {
    fn start_drag(&mut self, mime_type: &str, payload: &str) -> ServiceResult<()>;
    fn cancel_drag(&mut self);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRequest {
    pub app_id: String,
    pub title: String,
    pub body: String,
    pub urgency: u8,
}

pub trait NotificationService {
    fn send(&self, req: &NotificationRequest) -> ServiceResult<u64>;
}

pub trait PrintService {
    fn print_text(&self, job_title: &str, text: &str) -> ServiceResult<()>;
}

pub trait UrlOpener {
    fn open_url(&self, url: &str) -> ServiceResult<()>;
}

pub trait AppLauncher {
    fn launch_app(&self, desktop_id: &str, args: &[String]) -> ServiceResult<()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppearancePreference {
    pub theme: ThemeMode,
    pub accent: AccentColor,
    pub reduce_motion: bool,
    pub high_contrast: bool,
    pub text_scale_pct: u16,
}

impl Default for AppearancePreference {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            accent: AccentColor::Blue,
            reduce_motion: false,
            high_contrast: false,
            text_scale_pct: 100,
        }
    }
}

pub trait SettingsService {
    fn load_appearance(&self) -> ServiceResult<AppearancePreference>;
    fn save_appearance(&mut self, pref: &AppearancePreference) -> ServiceResult<()>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemInfoSnapshot {
    pub os_name: String,
    pub kernel: String,
    pub arch: String,
    pub cpu_model: String,
    pub mem_total_mib: u64,
    pub extra: BTreeMap<String, String>,
}

pub trait SystemInfoService {
    fn snapshot(&self) -> ServiceResult<SystemInfoSnapshot>;
}

pub trait A11yBridge {
    fn publish_tree(&mut self, window_id: u64, tree: &A11yTree) -> ServiceResult<()>;
    fn announce(&mut self, text: &str, assertive: bool) -> ServiceResult<()>;
}

pub trait TextInputBridge {
    fn activate(&mut self, multiline: bool) -> ServiceResult<()>;
    fn deactivate(&mut self);
    fn set_cursor_rect(&mut self, x: i32, y: i32, w: u32, h: u32);
    fn poll_events(&mut self) -> Vec<ImeEvent>;
}

/// Default in-memory clipboard for headless testing or single-app fallback.
#[derive(Clone, Debug, Default)]
pub struct InMemoryClipboard {
    content: Option<String>,
}

impl ClipboardService for InMemoryClipboard {
    fn read_text(&self) -> ServiceResult<Option<String>> {
        Ok(self.content.clone())
    }

    fn write_text(&mut self, text: &str) -> ServiceResult<()> {
        self.content = Some(text.to_owned());
        Ok(())
    }
}

/// Explicit no-op fallback reporting `ServiceError::Unsupported`.
#[derive(Default)]
pub struct UnsupportedServices;

impl ClipboardService for UnsupportedServices {
    fn read_text(&self) -> ServiceResult<Option<String>> { Err(ServiceError::Unsupported("clipboard".into())) }
    fn write_text(&mut self, _: &str) -> ServiceResult<()> { Err(ServiceError::Unsupported("clipboard".into())) }
}
impl FileDialogService for UnsupportedServices {
    fn open(&self, _: &FileDialogOptions) -> ServiceResult<Vec<String>> { Err(ServiceError::Unsupported("file dialog".into())) }
    fn save(&self, _: &FileDialogOptions) -> ServiceResult<Option<String>> { Err(ServiceError::Unsupported("file dialog".into())) }
}
impl DragDropService for UnsupportedServices {
    fn start_drag(&mut self, _: &str, _: &str) -> ServiceResult<()> { Err(ServiceError::Unsupported("drag-and-drop".into())) }
    fn cancel_drag(&mut self) {}
}
impl NotificationService for UnsupportedServices {
    fn send(&self, _: &NotificationRequest) -> ServiceResult<u64> { Err(ServiceError::Unsupported("notifications".into())) }
}
impl PrintService for UnsupportedServices {
    fn print_text(&self, _: &str, _: &str) -> ServiceResult<()> { Err(ServiceError::Unsupported("printing".into())) }
}
impl UrlOpener for UnsupportedServices {
    fn open_url(&self, _: &str) -> ServiceResult<()> { Err(ServiceError::Unsupported("url opener".into())) }
}
impl AppLauncher for UnsupportedServices {
    fn launch_app(&self, _: &str, _: &[String]) -> ServiceResult<()> { Err(ServiceError::Unsupported("app launcher".into())) }
}
impl SettingsService for UnsupportedServices {
    fn load_appearance(&self) -> ServiceResult<AppearancePreference> { Err(ServiceError::Unsupported("settings".into())) }
    fn save_appearance(&mut self, _: &AppearancePreference) -> ServiceResult<()> { Err(ServiceError::Unsupported("settings".into())) }
}
impl SystemInfoService for UnsupportedServices {
    fn snapshot(&self) -> ServiceResult<SystemInfoSnapshot> { Err(ServiceError::Unsupported("system info".into())) }
}
impl A11yBridge for UnsupportedServices {
    fn publish_tree(&mut self, _: u64, _: &A11yTree) -> ServiceResult<()> { Err(ServiceError::Unsupported("a11y bridge".into())) }
    fn announce(&mut self, _: &str, _: bool) -> ServiceResult<()> { Err(ServiceError::Unsupported("a11y bridge".into())) }
}
impl TextInputBridge for UnsupportedServices {
    fn activate(&mut self, _: bool) -> ServiceResult<()> { Err(ServiceError::Unsupported("text input bridge".into())) }
    fn deactivate(&mut self) {}
    fn set_cursor_rect(&mut self, _: i32, _: i32, _: u32, _: u32) {}
    fn poll_events(&mut self) -> Vec<ImeEvent> { Vec::new() }
}

/// Service locator owned by `AppContext`, populated by platform adapters or tests.
pub struct ServiceRegistry {
    pub clipboard: Box<dyn ClipboardService>,
    pub file_dialog: Box<dyn FileDialogService>,
    pub drag_drop: Box<dyn DragDropService>,
    pub notifications: Box<dyn NotificationService>,
    pub print: Box<dyn PrintService>,
    pub url_opener: Box<dyn UrlOpener>,
    pub app_launcher: Box<dyn AppLauncher>,
    pub settings: Box<dyn SettingsService>,
    pub system_info: Box<dyn SystemInfoService>,
    pub a11y: Box<dyn A11yBridge>,
    pub text_input: Box<dyn TextInputBridge>,
}

impl Default for ServiceRegistry {
    fn default() -> Self {
        Self::unsupported()
    }
}

impl ServiceRegistry {
    pub fn unsupported() -> Self {
        Self {
            clipboard: Box::new(UnsupportedServices),
            file_dialog: Box::new(UnsupportedServices),
            drag_drop: Box::new(UnsupportedServices),
            notifications: Box::new(UnsupportedServices),
            print: Box::new(UnsupportedServices),
            url_opener: Box::new(UnsupportedServices),
            app_launcher: Box::new(UnsupportedServices),
            settings: Box::new(UnsupportedServices),
            system_info: Box::new(UnsupportedServices),
            a11y: Box::new(UnsupportedServices),
            text_input: Box::new(UnsupportedServices),
        }
    }

    pub fn with_in_memory_clipboard(mut self) -> Self {
        self.clipboard = Box::new(InMemoryClipboard::default());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_report_unsupported_honestly_and_clipboard_works() {
        let mut reg = ServiceRegistry::unsupported();
        assert!(matches!(reg.print.print_text("Doc", "hi"), Err(ServiceError::Unsupported(_))));
        assert!(matches!(reg.clipboard.read_text(), Err(ServiceError::Unsupported(_))));
        reg.clipboard = Box::new(InMemoryClipboard::default());
        reg.clipboard.write_text("hello").unwrap();
        assert_eq!(reg.clipboard.read_text().unwrap().as_deref(), Some("hello"));
    }
}
