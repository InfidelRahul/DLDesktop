// SPDX-License-Identifier: MIT OR Apache-2.0
//! Display hardware mode discovery, atomic `$DL_DISPLAY_BRIDGE_DIR` requests,
//! and safe 30-second confirmation/auto-revert transaction for disruptive
//! display changes.

use std::env;
use std::fs;
use std::path::PathBuf;

pub const DISPLAY_REVERT_SECONDS: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

impl HardwareMode {
    pub const fn is_valid(self) -> bool {
        self.width >= 320 && self.height >= 240 && self.refresh_hz >= 30 && self.refresh_hz <= 360
    }

    pub fn label(self) -> String {
        if self.width == 0 || self.height == 0 {
            "Host Default".into()
        } else {
            format!("{}×{} @ {}Hz", self.width, self.height, self.refresh_hz)
        }
    }
}

/// Safe rollback state guarding disruptive display resolution or scale changes.
///
/// The previous mode is always the **actual active hardware mode** discovered
/// before switching. Committed configuration is not persisted until
/// `Keep Changes` succeeds.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingDisplayChange {
    pub previous_mode: HardwareMode,
    pub previous_preset: u8,
    pub previous_scale: u8,
    pub previous_orientation: u8,
    pub requested_mode: HardwareMode,
    pub requested_scale: u8,
    pub requested_orientation: u8,
    pub remaining_secs: f32,
}

impl PendingDisplayChange {
    pub fn start(
        previous_mode: HardwareMode,
        previous_preset: u8,
        previous_scale: u8,
        previous_orientation: u8,
        requested_mode: HardwareMode,
        requested_scale: u8,
        requested_orientation: u8,
    ) -> Self {
        Self {
            previous_mode,
            previous_preset,
            previous_scale,
            previous_orientation,
            requested_mode,
            requested_scale,
            requested_orientation,
            remaining_secs: DISPLAY_REVERT_SECONDS,
        }
    }

    /// Advances countdown by `dt_secs`; returns `true` when it expires and must revert.
    pub fn tick(&mut self, dt_secs: f32) -> bool {
        if dt_secs <= 0.0 || !dt_secs.is_finite() {
            return false;
        }
        self.remaining_secs = (self.remaining_secs - dt_secs).max(0.0);
        self.remaining_secs <= 0.0
    }
}

pub fn display_bridge_dir() -> PathBuf {
    if let Ok(dir) = env::var("DL_DISPLAY_BRIDGE_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(xdg) = env::var("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dl");
        }
    }
    PathBuf::from("/tmp/dl-runtime")
}

/// Parses a single mode token such as `1920x1200@60`, `2560x1600@120*`, or `1280x720`.
pub fn parse_mode_token(line: &str) -> Option<(HardwareMode, bool)> {
    let active = line.contains('*');
    let token = line
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches('*');
    let (res_part, hz_part) = token.split_once('@').unwrap_or((token, "60"));
    let (ws, hs) = res_part.split_once('x')?;
    let (w, h) = (ws.parse::<u32>().ok()?, hs.parse::<u32>().ok()?);
    if w < 320 || h < 240 {
        return None;
    }
    let hz = hz_part.parse::<u32>().unwrap_or(60).clamp(30, 360);
    Some((
        HardwareMode {
            width: w,
            height: h,
            refresh_hz: hz,
        },
        active,
    ))
}

/// Parses `display-modes.txt`, keeping distinct `(width, height, refresh_hz)` modes
/// sorted from highest resolution and refresh rate downward.
pub fn parse_hardware_modes_text(text: &str) -> Vec<HardwareMode> {
    let mut modes: Vec<HardwareMode> = Vec::new();
    for raw in text.lines() {
        let Some((mode, _)) = parse_mode_token(raw.trim()) else {
            continue;
        };
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    modes.sort_by(|a, b| {
        (b.width as u64 * b.height as u64)
            .cmp(&(a.width as u64 * a.height as u64))
            .then_with(|| b.refresh_hz.cmp(&a.refresh_hz))
    });
    modes
}

/// Discovers the actual active hardware mode from `$DL_DISPLAY_BRIDGE_DIR`.
///
/// Checks `display-active.txt` first, then a `*`-marked line in `display-modes.txt`,
/// and finally falls back honestly to `0×0` ("Host Default") when no bridge exists.
pub fn discover_active_mode() -> HardwareMode {
    let bridge = display_bridge_dir();
    if let Ok(raw) = fs::read_to_string(bridge.join("display-active.txt")) {
        if let Some((mode, _)) = raw.lines().find_map(|l| parse_mode_token(l.trim())) {
            return mode;
        }
    }
    if let Ok(raw) = fs::read_to_string(bridge.join("display-modes.txt")) {
        for line in raw.lines() {
            if let Some((mode, true)) = parse_mode_token(line.trim()) {
                return mode;
            }
        }
    }
    HardwareMode {
        width: 0,
        height: 0,
        refresh_hz: 60,
    }
}

pub fn load_hardware_modes(active: HardwareMode) -> Vec<HardwareMode> {
    let modes_path = display_bridge_dir().join("display-modes.txt");
    let mut modes = fs::read_to_string(modes_path)
        .map(|s| parse_hardware_modes_text(&s))
        .unwrap_or_default();
    if active.is_valid() {
        let portrait = active.height >= active.width;
        for m in &mut modes {
            if (m.height >= m.width) != portrait {
                core::mem::swap(&mut m.width, &mut m.height);
            }
        }
        if !modes.contains(&active) {
            modes.push(active);
        }
        modes.sort_by(|a, b| {
            (b.width as u64 * b.height as u64)
                .cmp(&(a.width as u64 * a.height as u64))
                .then_with(|| b.refresh_hz.cmp(&a.refresh_hz))
        });
        modes.dedup();
    }
    modes
}

/// Validates and atomically requests a hardware mode switch preserving width,
/// height, and refresh rate. Returns a descriptive error when no active display
/// bridge is present or the write fails.
pub fn request_hardware_mode_switch(mode: HardwareMode) -> Result<(), String> {
    if !mode.is_valid() {
        return Err(format!("Unsupported display mode: {}", mode.label()));
    }
    let bridge = display_bridge_dir();
    if !bridge.is_dir() {
        return Err(format!(
            "No active display bridge at {} (connect compositor/display daemon)",
            bridge.display()
        ));
    }
    let tmp = bridge.join("display-mode.req.tmp");
    let dst = bridge.join("display-mode.req");
    let body = format!("{}x{}@{}\n", mode.width, mode.height, mode.refresh_hz);
    fs::write(&tmp, body).map_err(|e| format!("Failed writing display request: {e}"))?;
    fs::rename(&tmp, &dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed committing display request: {e}")
    })
}
