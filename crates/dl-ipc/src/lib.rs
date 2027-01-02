//! Versioned, length-framed, bounded typed RPC codec for `dl-launcher.sock`.
//!
//! Frame layout (little-endian, 12-byte header):
//! - `[0..4]`:  magic `b"DLIP"`
//! - `[4..6]`:  protocol version (`PROTOCOL_VERSION = 4`)
//! - `[6..8]`:  message kind (`u16`)
//! - `[8..12]`: payload length (`u32`, capped at `MAX_PAYLOAD_BYTES`)
//!
//! Ordinary launcher calls launch apps by XDG `desktop_id` or open a file via
//! MIME resolution; command execution is isolated behind the explicit
//! `RunInTerminal` message so search never runs arbitrary shell commands.

use std::fmt;
use std::io::{self, Read, Write};

pub const MAGIC: [u8; 4] = *b"DLIP";
pub const PROTOCOL_VERSION: u16 = 4;
pub const HEADER_BYTES: usize = 12;
pub const MAX_PAYLOAD_BYTES: usize = 1024 * 1024;
pub const MAX_LIST_ITEMS: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcError {
    Io(io::ErrorKind),
    BadMagic([u8; 4]),
    UnsupportedVersion(u16),
    UnknownKind(u16),
    PayloadTooLarge(usize),
    Truncated,
    InvalidUtf8,
    InvalidValue,
    TrailingBytes(usize),
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(k) => write!(f, "IPC I/O error: {k:?}"),
            Self::BadMagic(m) => write!(f, "invalid DLIP magic: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported DLIP version: {v}"),
            Self::UnknownKind(k) => write!(f, "unknown DLIP message kind: {k}"),
            Self::PayloadTooLarge(n) => write!(f, "DLIP payload {n} exceeds {MAX_PAYLOAD_BYTES}"),
            Self::Truncated => write!(f, "truncated DLIP frame"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 in DLIP payload"),
            Self::InvalidValue => write!(f, "invalid enum/bool value in DLIP payload"),
            Self::TrailingBytes(n) => write!(f, "DLIP payload has {n} trailing bytes"),
        }
    }
}

impl std::error::Error for IpcError {}

impl From<io::Error> for IpcError {
    fn from(err: io::Error) -> Self {
        Self::Io(err.kind())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    PowerOff,
    Reboot,
    Logout,
    Suspend,
    Lock,
    SwitchUser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub desktop_id: String,
    pub name: String,
    pub comment: String,
    pub icon: String,
    pub categories: Vec<String>,
    pub terminal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppInstance {
    pub instance_id: u64,
    pub pid: u32,
    pub desktop_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Ping,
    Pong,
    Ok,
    Error {
        code: u16,
        message: String,
    },
    ListApps,
    AppsList {
        apps: Vec<AppEntry>,
    },
    LaunchApp {
        desktop_id: String,
        args: Vec<String>,
    },
    LaunchResult {
        instance_id: u64,
        pid: u32,
    },
    OpenPath {
        path: String,
    },
    RunInTerminal {
        command: String,
    },
    ListInstances,
    InstancesList {
        instances: Vec<AppInstance>,
    },
    TerminateInstance {
        instance_id: u64,
    },
    RequestPower {
        action: PowerAction,
    },
    GetAppearance,
    AppearanceState {
        theme_dark: bool,
        ui_style_mobile: bool,
        reduced_motion: bool,
        high_contrast: bool,
        dock_auto_hide: bool,
        blur_enabled: bool,
        accent: u8,
        glass_opacity_pct: u8,
        glass_blur_pct: u8,
        dock_position: u8,
        wallpaper_id: u8,
        resolution_preset: u8,
        scale_override: u8,
    },
    GetAppearanceExt,
    AppearanceExtState {
        window_animations: bool,
        dock_animations: bool,
        blur_behind_panels: bool,
        dock_magnification: bool,
        dock_running_indicators: bool,
        focus_follows_pointer: bool,
        dnd_enabled: bool,
        font_family: u8,
        text_size_px: u8,
        ui_density: u8,
        dock_size_px: u8,
        workspace_count: u8,
        titlebar_buttons_side: u8,
        custom_wallpaper_path: String,
    },
    EventInstanceStarted(AppInstance),
    EventInstanceExited {
        instance_id: u64,
        exit_code: i32,
    },
    EventAppsChanged,
}

impl Message {
    pub const fn kind_id(&self) -> u16 {
        match self {
            Self::Ping => 1,
            Self::Pong => 2,
            Self::Ok => 3,
            Self::Error { .. } => 4,
            Self::ListApps => 10,
            Self::AppsList { .. } => 11,
            Self::LaunchApp { .. } => 12,
            Self::LaunchResult { .. } => 13,
            Self::OpenPath { .. } => 14,
            Self::RunInTerminal { .. } => 15,
            Self::ListInstances => 16,
            Self::InstancesList { .. } => 17,
            Self::TerminateInstance { .. } => 18,
            Self::RequestPower { .. } => 20,
            Self::GetAppearance => 21,
            Self::AppearanceState { .. } => 22,
            Self::GetAppearanceExt => 23,
            Self::AppearanceExtState { .. } => 24,
            Self::EventInstanceStarted(_) => 100,
            Self::EventInstanceExited { .. } => 101,
            Self::EventAppsChanged => 102,
        }
    }
}

struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn string(&mut self, s: &str) -> Result<(), IpcError> {
        let len = u32::try_from(s.len()).map_err(|_| IpcError::PayloadTooLarge(s.len()))?;
        self.u32(len);
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }

    fn string_list(&mut self, list: &[String]) -> Result<(), IpcError> {
        if list.len() > MAX_LIST_ITEMS {
            return Err(IpcError::PayloadTooLarge(list.len()));
        }
        self.u32(list.len() as u32);
        for item in list {
            self.string(item)?;
        }
        Ok(())
    }
}

struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], IpcError> {
        let end = self.pos.checked_add(n).ok_or(IpcError::Truncated)?;
        let slice = self.data.get(self.pos..end).ok_or(IpcError::Truncated)?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, IpcError> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, IpcError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(IpcError::InvalidValue),
        }
    }

    fn u16(&mut self) -> Result<u16, IpcError> {
        let b: [u8; 2] = self.take(2)?.try_into().unwrap();
        Ok(u16::from_le_bytes(b))
    }

    fn u32(&mut self) -> Result<u32, IpcError> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(u32::from_le_bytes(b))
    }

    fn i32(&mut self) -> Result<i32, IpcError> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(i32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Result<u64, IpcError> {
        let b: [u8; 8] = self.take(8)?.try_into().unwrap();
        Ok(u64::from_le_bytes(b))
    }

    fn string(&mut self) -> Result<String, IpcError> {
        let len = self.u32()? as usize;
        if len > MAX_PAYLOAD_BYTES {
            return Err(IpcError::PayloadTooLarge(len));
        }
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| IpcError::InvalidUtf8)
    }

    fn string_list(&mut self) -> Result<Vec<String>, IpcError> {
        let count = self.u32()? as usize;
        if count > MAX_LIST_ITEMS {
            return Err(IpcError::PayloadTooLarge(count));
        }
        let mut out = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            out.push(self.string()?);
        }
        Ok(out)
    }

    fn finish(self) -> Result<(), IpcError> {
        let rem = self.data.len() - self.pos;
        if rem == 0 {
            Ok(())
        } else {
            Err(IpcError::TrailingBytes(rem))
        }
    }
}

pub fn encode_payload(msg: &Message) -> Result<Vec<u8>, IpcError> {
    let mut enc = Encoder::new();
    match msg {
        Message::Ping
        | Message::Pong
        | Message::Ok
        | Message::ListApps
        | Message::ListInstances
        | Message::GetAppearance
        | Message::GetAppearanceExt
        | Message::EventAppsChanged => {}
        Message::Error { code, message } => {
            enc.u16(*code);
            enc.string(message)?;
        }
        Message::AppsList { apps } => {
            if apps.len() > MAX_LIST_ITEMS {
                return Err(IpcError::PayloadTooLarge(apps.len()));
            }
            enc.u32(apps.len() as u32);
            for app in apps {
                enc.string(&app.desktop_id)?;
                enc.string(&app.name)?;
                enc.string(&app.comment)?;
                enc.string(&app.icon)?;
                enc.string_list(&app.categories)?;
                enc.bool(app.terminal);
            }
        }
        Message::LaunchApp { desktop_id, args } => {
            enc.string(desktop_id)?;
            enc.string_list(args)?;
        }
        Message::LaunchResult { instance_id, pid } => {
            enc.u64(*instance_id);
            enc.u32(*pid);
        }
        Message::OpenPath { path } => enc.string(path)?,
        Message::RunInTerminal { command } => enc.string(command)?,
        Message::InstancesList { instances } => {
            if instances.len() > MAX_LIST_ITEMS {
                return Err(IpcError::PayloadTooLarge(instances.len()));
            }
            enc.u32(instances.len() as u32);
            for inst in instances {
                enc.u64(inst.instance_id);
                enc.u32(inst.pid);
                enc.string(&inst.desktop_id)?;
            }
        }
        Message::TerminateInstance { instance_id } => enc.u64(*instance_id),
        Message::RequestPower { action } => {
            enc.u8(match action {
                PowerAction::PowerOff => 1,
                PowerAction::Reboot => 2,
                PowerAction::Logout => 3,
                PowerAction::Suspend => 4,
                PowerAction::Lock => 5,
                PowerAction::SwitchUser => 6,
            });
        }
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
        } => {
            enc.bool(*theme_dark);
            enc.bool(*ui_style_mobile);
            enc.bool(*reduced_motion);
            enc.bool(*high_contrast);
            enc.bool(*dock_auto_hide);
            enc.bool(*blur_enabled);
            enc.u8(*accent);
            enc.u8(*glass_opacity_pct);
            enc.u8(*glass_blur_pct);
            enc.u8(*dock_position);
            enc.u8(*wallpaper_id);
            enc.u8(*resolution_preset);
            enc.u8(*scale_override);
        }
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
        } => {
            enc.bool(*window_animations);
            enc.bool(*dock_animations);
            enc.bool(*blur_behind_panels);
            enc.bool(*dock_magnification);
            enc.bool(*dock_running_indicators);
            enc.bool(*focus_follows_pointer);
            enc.bool(*dnd_enabled);
            enc.u8(*font_family);
            enc.u8(*text_size_px);
            enc.u8(*ui_density);
            enc.u8(*dock_size_px);
            enc.u8(*workspace_count);
            enc.u8(*titlebar_buttons_side);
            enc.string(custom_wallpaper_path)?;
        }
        Message::EventInstanceStarted(inst) => {
            enc.u64(inst.instance_id);
            enc.u32(inst.pid);
            enc.string(&inst.desktop_id)?;
        }
        Message::EventInstanceExited {
            instance_id,
            exit_code,
        } => {
            enc.u64(*instance_id);
            enc.i32(*exit_code);
        }
    }
    if enc.buf.len() > MAX_PAYLOAD_BYTES {
        return Err(IpcError::PayloadTooLarge(enc.buf.len()));
    }
    Ok(enc.buf)
}

pub fn decode_payload(kind: u16, payload: &[u8]) -> Result<Message, IpcError> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(IpcError::PayloadTooLarge(payload.len()));
    }
    let mut dec = Decoder::new(payload);
    let msg = match kind {
        1 => Message::Ping,
        2 => Message::Pong,
        3 => Message::Ok,
        4 => Message::Error {
            code: dec.u16()?,
            message: dec.string()?,
        },
        10 => Message::ListApps,
        11 => {
            let count = dec.u32()? as usize;
            if count > MAX_LIST_ITEMS {
                return Err(IpcError::PayloadTooLarge(count));
            }
            let mut apps = Vec::with_capacity(count.min(64));
            for _ in 0..count {
                apps.push(AppEntry {
                    desktop_id: dec.string()?,
                    name: dec.string()?,
                    comment: dec.string()?,
                    icon: dec.string()?,
                    categories: dec.string_list()?,
                    terminal: dec.bool()?,
                });
            }
            Message::AppsList { apps }
        }
        12 => Message::LaunchApp {
            desktop_id: dec.string()?,
            args: dec.string_list()?,
        },
        13 => Message::LaunchResult {
            instance_id: dec.u64()?,
            pid: dec.u32()?,
        },
        14 => Message::OpenPath {
            path: dec.string()?,
        },
        15 => Message::RunInTerminal {
            command: dec.string()?,
        },
        16 => Message::ListInstances,
        17 => {
            let count = dec.u32()? as usize;
            if count > MAX_LIST_ITEMS {
                return Err(IpcError::PayloadTooLarge(count));
            }
            let mut instances = Vec::with_capacity(count.min(64));
            for _ in 0..count {
                instances.push(AppInstance {
                    instance_id: dec.u64()?,
                    pid: dec.u32()?,
                    desktop_id: dec.string()?,
                });
            }
            Message::InstancesList { instances }
        }
        18 => Message::TerminateInstance {
            instance_id: dec.u64()?,
        },
        20 => {
            let action = match dec.u8()? {
                1 => PowerAction::PowerOff,
                2 => PowerAction::Reboot,
                3 => PowerAction::Logout,
                4 => PowerAction::Suspend,
                5 => PowerAction::Lock,
                6 => PowerAction::SwitchUser,
                _ => return Err(IpcError::InvalidValue),
            };
            Message::RequestPower { action }
        }
        21 => Message::GetAppearance,
        22 => Message::AppearanceState {
            theme_dark: dec.bool()?,
            ui_style_mobile: dec.bool()?,
            reduced_motion: dec.bool()?,
            high_contrast: dec.bool()?,
            dock_auto_hide: dec.bool()?,
            blur_enabled: dec.bool()?,
            accent: dec.u8()?,
            glass_opacity_pct: dec.u8()?,
            glass_blur_pct: dec.u8()?,
            dock_position: dec.u8()?,
            wallpaper_id: dec.u8()?,
            resolution_preset: dec.u8()?,
            scale_override: dec.u8()?,
        },
        23 => Message::GetAppearanceExt,
        24 => Message::AppearanceExtState {
            window_animations: dec.bool()?,
            dock_animations: dec.bool()?,
            blur_behind_panels: dec.bool()?,
            dock_magnification: dec.bool()?,
            dock_running_indicators: dec.bool()?,
            focus_follows_pointer: dec.bool()?,
            dnd_enabled: dec.bool()?,
            font_family: dec.u8()?,
            text_size_px: dec.u8()?,
            ui_density: dec.u8()?,
            dock_size_px: dec.u8()?,
            workspace_count: dec.u8()?,
            titlebar_buttons_side: dec.u8()?,
            custom_wallpaper_path: dec.string()?,
        },
        100 => Message::EventInstanceStarted(AppInstance {
            instance_id: dec.u64()?,
            pid: dec.u32()?,
            desktop_id: dec.string()?,
        }),
        101 => Message::EventInstanceExited {
            instance_id: dec.u64()?,
            exit_code: dec.i32()?,
        },
        102 => Message::EventAppsChanged,
        other => return Err(IpcError::UnknownKind(other)),
    };
    dec.finish()?;
    Ok(msg)
}

pub fn write_frame<W: Write>(writer: &mut W, msg: &Message) -> Result<(), IpcError> {
    let payload = encode_payload(msg)?;
    let mut header = [0u8; HEADER_BYTES];
    header[0..4].copy_from_slice(&MAGIC);
    header[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    header[6..8].copy_from_slice(&msg.kind_id().to_le_bytes());
    header[8..12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    writer.write_all(&header)?;
    writer.write_all(&payload)?;
    Ok(())
}

pub fn read_frame<R: Read>(reader: &mut R) -> Result<Message, IpcError> {
    let mut header = [0u8; HEADER_BYTES];
    reader.read_exact(&mut header)?;
    let magic: [u8; 4] = header[0..4].try_into().unwrap();
    if magic != MAGIC {
        return Err(IpcError::BadMagic(magic));
    }
    let version = u16::from_le_bytes(header[4..6].try_into().unwrap());
    if version != PROTOCOL_VERSION {
        return Err(IpcError::UnsupportedVersion(version));
    }
    let kind = u16::from_le_bytes(header[6..8].try_into().unwrap());
    let len = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
    if len > MAX_PAYLOAD_BYTES {
        return Err(IpcError::PayloadTooLarge(len));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    decode_payload(kind, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn round_trips_all_message_variants() {
        let samples = vec![
            Message::Ping,
            Message::Pong,
            Message::Ok,
            Message::Error {
                code: 403,
                message: "denied".into(),
            },
            Message::ListApps,
            Message::AppsList {
                apps: vec![AppEntry {
                    desktop_id: "org.dl.terminal.desktop".into(),
                    name: "Terminal".into(),
                    comment: "Shell".into(),
                    icon: "utilities-terminal".into(),
                    categories: vec!["System".into(), "TerminalEmulator".into()],
                    terminal: false,
                }],
            },
            Message::LaunchApp {
                desktop_id: "org.dl.files.desktop".into(),
                args: vec!["/home".into()],
            },
            Message::LaunchResult {
                instance_id: 7,
                pid: 1234,
            },
            Message::OpenPath {
                path: "/home/user/notes.txt".into(),
            },
            Message::RunInTerminal {
                command: "ls -la".into(),
            },
            Message::ListInstances,
            Message::InstancesList {
                instances: vec![AppInstance {
                    instance_id: 7,
                    pid: 1234,
                    desktop_id: "org.dl.files.desktop".into(),
                }],
            },
            Message::TerminateInstance { instance_id: 7 },
            Message::RequestPower {
                action: PowerAction::Reboot,
            },
            Message::RequestPower {
                action: PowerAction::Suspend,
            },
            Message::RequestPower {
                action: PowerAction::Lock,
            },
            Message::RequestPower {
                action: PowerAction::SwitchUser,
            },
            Message::GetAppearance,
            Message::AppearanceState {
                theme_dark: false,
                ui_style_mobile: true,
                reduced_motion: true,
                high_contrast: false,
                dock_auto_hide: true,
                blur_enabled: false,
                accent: 3,
                glass_opacity_pct: 65,
                glass_blur_pct: 30,
                dock_position: 1,
                wallpaper_id: 2,
                resolution_preset: 3,
                scale_override: 5,
            },
            Message::GetAppearanceExt,
            Message::AppearanceExtState {
                window_animations: true,
                dock_animations: true,
                blur_behind_panels: false,
                dock_magnification: true,
                dock_running_indicators: true,
                focus_follows_pointer: false,
                dnd_enabled: false,
                font_family: 1,
                text_size_px: 14,
                ui_density: 1,
                dock_size_px: 52,
                workspace_count: 4,
                titlebar_buttons_side: 1,
                custom_wallpaper_path: "/home/user/wall.png".into(),
            },
            Message::EventInstanceStarted(AppInstance {
                instance_id: 9,
                pid: 5678,
                desktop_id: "a.desktop".into(),
            }),
            Message::EventInstanceExited {
                instance_id: 9,
                exit_code: 0,
            },
            Message::EventAppsChanged,
        ];
        for msg in samples {
            let mut wire = Vec::new();
            write_frame(&mut wire, &msg).unwrap();
            let decoded = read_frame(&mut Cursor::new(wire)).unwrap();
            assert_eq!(decoded, msg);
        }
    }

    #[test]
    fn rejects_bad_magic_version_and_oversized_payload() {
        let mut bad_magic = [0u8; HEADER_BYTES];
        bad_magic[0..4].copy_from_slice(b"NOPE");
        assert!(matches!(
            read_frame(&mut Cursor::new(bad_magic)),
            Err(IpcError::BadMagic(_))
        ));

        let mut bad_ver = [0u8; HEADER_BYTES];
        bad_ver[0..4].copy_from_slice(&MAGIC);
        bad_ver[4..6].copy_from_slice(&99u16.to_le_bytes());
        assert_eq!(
            read_frame(&mut Cursor::new(bad_ver)),
            Err(IpcError::UnsupportedVersion(99))
        );

        let mut too_big = [0u8; HEADER_BYTES];
        too_big[0..4].copy_from_slice(&MAGIC);
        too_big[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        too_big[6..8].copy_from_slice(&1u16.to_le_bytes());
        too_big[8..12].copy_from_slice(&((MAX_PAYLOAD_BYTES as u32) + 1).to_le_bytes());
        assert!(matches!(
            read_frame(&mut Cursor::new(too_big)),
            Err(IpcError::PayloadTooLarge(_))
        ));
    }

    #[test]
    fn rejects_truncated_trailing_and_invalid_utf8() {
        assert_eq!(decode_payload(1, &[0u8]), Err(IpcError::TrailingBytes(1)));
        assert_eq!(
            decode_payload(14, &[5, 0, 0, 0, b'a']),
            Err(IpcError::Truncated)
        );
        assert_eq!(
            decode_payload(14, &[2, 0, 0, 0, 0xFF, 0xFE]),
            Err(IpcError::InvalidUtf8)
        );
        assert_eq!(decode_payload(20, &[9]), Err(IpcError::InvalidValue));
        assert_eq!(decode_payload(999, &[]), Err(IpcError::UnknownKind(999)));
    }
}
