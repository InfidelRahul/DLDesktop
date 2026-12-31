//! Timeout-bounded `dl-ipc` v1 Unix-socket client for `dl-launcher.sock`.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dl_ipc::{read_frame, write_frame, AppEntry, AppInstance, IpcError, Message, PowerAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppearanceSnapshot {
    pub theme_dark: bool,
    pub ui_style_mobile: bool,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub dock_auto_hide: bool,
    pub blur_enabled: bool,
    pub accent: u8,
    pub glass_opacity_pct: u8,
    pub glass_blur_pct: u8,
    pub dock_position: u8,
    pub wallpaper_id: u8,
    pub resolution_preset: u8,
    pub scale_override: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppearanceExtSnapshot {
    pub window_animations: bool,
    pub dock_animations: bool,
    pub blur_behind_panels: bool,
    pub dock_magnification: bool,
    pub dock_running_indicators: bool,
    pub focus_follows_pointer: bool,
    pub dnd_enabled: bool,
    pub font_family: u8,
    pub text_size_px: u8,
    pub ui_density: u8,
    pub dock_size_px: u8,
    pub workspace_count: u8,
    pub titlebar_buttons_side: u8,
    pub custom_wallpaper_path: String,
}

#[derive(Clone, Debug)]
pub struct SessionClient {
    socket_path: PathBuf,
    timeout: Duration,
}

impl SessionClient {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            timeout: Duration::from_secs(2),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    fn call(&self, msg: &Message) -> Result<Message, String> {
        let mut stream = UnixStream::connect(&self.socket_path)
            .map_err(|e| format!("connect {}: {e}", self.socket_path.display()))?;
        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));
        write_frame(&mut stream, msg).map_err(|e: IpcError| format!("write rpc: {e:?}"))?;
        let resp = read_frame(&mut stream).map_err(|e: IpcError| format!("read rpc: {e:?}"))?;
        if let Message::Error { code, message } = resp {
            return Err(format!("dl-session error {code}: {message}"));
        }
        Ok(resp)
    }

    pub fn ping(&self) -> Result<(), String> {
        match self.call(&Message::Ping)? {
            Message::Pong => Ok(()),
            other => Err(format!("unexpected ping reply: {other:?}")),
        }
    }

    pub fn list_apps(&self) -> Result<Vec<AppEntry>, String> {
        match self.call(&Message::ListApps)? {
            Message::AppsList { apps } => Ok(apps),
            other => Err(format!("unexpected list_apps reply: {other:?}")),
        }
    }

    pub fn launch_app(&self, desktop_id: &str, args: Vec<String>) -> Result<(u64, u32), String> {
        match self.call(&Message::LaunchApp {
            desktop_id: desktop_id.to_owned(),
            args,
        })? {
            Message::LaunchResult { instance_id, pid } => Ok((instance_id, pid)),
            other => Err(format!("unexpected launch reply: {other:?}")),
        }
    }

    pub fn open_path(&self, path: &str) -> Result<(), String> {
        match self.call(&Message::OpenPath {
            path: path.to_owned(),
        })? {
            Message::Ok => Ok(()),
            other => Err(format!("unexpected open_path reply: {other:?}")),
        }
    }

    pub fn run_in_terminal(&self, command: &str) -> Result<(u64, u32), String> {
        match self.call(&Message::RunInTerminal {
            command: command.to_owned(),
        })? {
            Message::LaunchResult { instance_id, pid } => Ok((instance_id, pid)),
            other => Err(format!("unexpected run_in_terminal reply: {other:?}")),
        }
    }

    pub fn list_instances(&self) -> Result<Vec<AppInstance>, String> {
        match self.call(&Message::ListInstances)? {
            Message::InstancesList { instances } => Ok(instances),
            other => Err(format!("unexpected list_instances reply: {other:?}")),
        }
    }

    pub fn terminate_instance(&self, instance_id: u64) -> Result<(), String> {
        match self.call(&Message::TerminateInstance { instance_id })? {
            Message::Ok => Ok(()),
            other => Err(format!("unexpected terminate reply: {other:?}")),
        }
    }

    pub fn request_power(&self, action: PowerAction) -> Result<(), String> {
        match self.call(&Message::RequestPower { action })? {
            Message::Ok => Ok(()),
            other => Err(format!("unexpected power reply: {other:?}")),
        }
    }

    pub fn get_appearance(&self) -> Result<AppearanceSnapshot, String> {
        match self.call(&Message::GetAppearance)? {
            Message::AppearanceState {
                theme_dark,
                ui_style_mobile,
                reduced_motion,
                high_contrast,
                dock_auto_hide,
                blur_enabled,
                accent,
                glass_opacity_pct,
                glass_blur_pct,
                dock_position,
                wallpaper_id,
                resolution_preset,
                scale_override,
            } => Ok(AppearanceSnapshot {
                theme_dark,
                ui_style_mobile,
                reduced_motion,
                high_contrast,
                dock_auto_hide,
                blur_enabled,
                accent,
                glass_opacity_pct,
                glass_blur_pct,
                dock_position,
                wallpaper_id,
                resolution_preset,
                scale_override,
            }),
            other => Err(format!("unexpected get_appearance reply: {other:?}")),
        }
    }

    pub fn get_appearance_ext(&self) -> Result<AppearanceExtSnapshot, String> {
        match self.call(&Message::GetAppearanceExt)? {
            Message::AppearanceExtState {
                window_animations,
                dock_animations,
                blur_behind_panels,
                dock_magnification,
                dock_running_indicators,
                focus_follows_pointer,
                dnd_enabled,
                font_family,
                text_size_px,
                ui_density,
                dock_size_px,
                workspace_count,
                titlebar_buttons_side,
                custom_wallpaper_path,
            } => Ok(AppearanceExtSnapshot {
                window_animations,
                dock_animations,
                blur_behind_panels,
                dock_magnification,
                dock_running_indicators,
                focus_follows_pointer,
                dnd_enabled,
                font_family,
                text_size_px,
                ui_density,
                dock_size_px,
                workspace_count,
                titlebar_buttons_side,
                custom_wallpaper_path,
            }),
            other => Err(format!("unexpected get_appearance_ext reply: {other:?}")),
        }
    }
}
