// SPDX-License-Identifier: MIT OR Apache-2.0
//! Display hardware mode discovery, atomic `$DL_DISPLAY_BRIDGE_DIR` requests,
//! and safe 15-second confirmation/auto-revert transaction for disruptive
//! display changes.

use std::env;
use std::fs;
use std::path::PathBuf;

pub const DISPLAY_REVERT_SECONDS: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

impl HardwareMode {
    pub fn label(self) -> String {
        if self.width == 0 || self.height == 0 {
            "Host Default".into()
        } else {
            format!("{}×{} @ {}Hz", self.width, self.height, self.refresh_hz)
        }
    }
}

/// Safe rollback state guarding disruptive display resolution or scale changes.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingDisplayChange {
    pub previous_mode: HardwareMode,
    pub previous_preset: u8,
    pub previous_scale: u8,
    pub requested_mode: HardwareMode,
    pub remaining_secs: f32,
}

impl PendingDisplayChange {
    pub fn start(
        previous_mode: HardwareMode,
        previous_preset: u8,
        previous_scale: u8,
        requested_mode: HardwareMode,
    ) -> Self {
        Self {
            previous_mode,
            previous_preset,
            previous_scale,
            requested_mode,
            remaining_secs: DISPLAY_REVERT_SECONDS,
        }
    }

    /// Advances countdown by `dt_secs`; returns `true` when it expires and must revert.
    pub fn tick(&mut self, dt_secs: f32) -> bool {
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

pub fn parse_hardware_modes_text(text: &str) -> Vec<HardwareMode> {
    let mut modes: Vec<HardwareMode> = Vec::new();
    for raw in text.lines() {
        let token = raw.split_whitespace().next().unwrap_or("");
        let (res_part, hz_part) = token.split_once('@').unwrap_or((token, "60"));
        let Some((ws, hs)) = res_part.split_once('x') else {
            continue;
        };
        let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs.parse::<u32>()) else {
            continue;
        };
        if w < 320 || h < 240 {
            continue;
        }
        let hz = hz_part.parse::<u32>().unwrap_or(60).clamp(30, 360);
        if let Some(existing) = modes.iter_mut().find(|m| m.width == w && m.height == h) {
            existing.refresh_hz = existing.refresh_hz.max(hz);
        } else {
            modes.push(HardwareMode {
                width: w,
                height: h,
                refresh_hz: hz,
            });
        }
    }
    modes.sort_by(|a, b| {
        (b.width as u64 * b.height as u64)
            .cmp(&(a.width as u64 * a.height as u64))
            .then_with(|| b.refresh_hz.cmp(&a.refresh_hz))
    });
    modes
}

pub fn load_hardware_modes(active: HardwareMode) -> Vec<HardwareMode> {
    let modes_path = display_bridge_dir().join("display-modes.txt");
    let mut modes = fs::read_to_string(modes_path)
        .map(|s| parse_hardware_modes_text(&s))
        .unwrap_or_default();
    if active.width >= 320 && active.height >= 240 {
        let portrait = active.height >= active.width;
        for m in &mut modes {
            if (m.height >= m.width) != portrait {
                core::mem::swap(&mut m.width, &mut m.height);
            }
        }
        if let Some(existing) = modes
            .iter_mut()
            .find(|m| m.width == active.width && m.height == active.height)
        {
            existing.refresh_hz = existing.refresh_hz.max(active.refresh_hz);
        } else {
            modes.push(active);
        }
        modes.sort_by(|a, b| {
            (b.width as u64 * b.height as u64)
                .cmp(&(a.width as u64 * a.height as u64))
                .then_with(|| b.refresh_hz.cmp(&a.refresh_hz))
        });
        modes.dedup_by(|a, b| a.width == b.width && a.height == b.height);
    }
    modes
}

pub fn request_hardware_mode_switch(mode: HardwareMode) -> bool {
    if mode.width < 320 || mode.height < 240 {
        return false;
    }
    let bridge = display_bridge_dir();
    if !bridge.is_dir() {
        return false;
    }
    let tmp = bridge.join("display-mode.req.tmp");
    let dst = bridge.join("display-mode.req");
    let body = format!("{}x{}\n", mode.width, mode.height);
    if fs::write(&tmp, body).is_ok() {
        return fs::rename(&tmp, &dst).is_ok();
    }
    false
}
