// SPDX-License-Identifier: MIT OR Apache-2.0
//! Non-privileged native Linux DRM sysfs discovery, XWayland command planning,
//! and crash-recovery backoff state machine.
//!
//! Note: actual KMS atomic page-flipping and `libinput`/`seatd` device capture
//! require Linux DRM development libraries and physical hardware validation.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrmConnectorInfo {
    pub name: String,
    pub connected: bool,
    pub enabled: bool,
    pub preferred_mode: Option<String>,
    pub modes: Vec<String>,
}

/// Enumerates DRM connectors exposed via `/sys/class/drm/card*-*` without
/// opening DRM master or requiring elevated privileges.
pub fn enumerate_drm_connectors(sysfs_drm_root: &Path) -> Vec<DrmConnectorInfo> {
    let Ok(rd) = fs::read_dir(sysfs_drm_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || !name.contains('-') {
            continue;
        }
        let path = entry.path();
        let connected = fs::read_to_string(path.join("status"))
            .map(|s| s.trim().eq_ignore_ascii_case("connected"))
            .unwrap_or(false);
        let enabled = fs::read_to_string(path.join("enabled"))
            .map(|s| s.trim().eq_ignore_ascii_case("enabled"))
            .unwrap_or(false);
        let modes: Vec<String> = fs::read_to_string(path.join("modes"))
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let preferred_mode = modes.first().cloned();
        out.push(DrmConnectorInfo {
            name,
            connected,
            enabled,
            preferred_mode,
            modes,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Builds rootless XWayland invocation arguments without hardcoding display `:0`.
pub fn xwayland_launch_args(display_num: u16, auth_file: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        format!(":{display_num}"),
        String::from("-rootless"),
        String::from("-terminate"),
        String::from("-nolisten"),
        String::from("tcp"),
    ];
    if let Some(auth) = auth_file {
        args.push(String::from("-auth"));
        args.push(auth.to_string_lossy().into_owned());
    }
    args
}

/// Bounded exponential-backoff supervisor policy for compositor/session recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestartBackoff {
    pub failures: u32,
    pub max_failures: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl RestartBackoff {
    pub fn new(max_failures: u32, base_delay_ms: u64, max_delay_ms: u64) -> Self {
        Self {
            failures: 0,
            max_failures,
            base_delay_ms: base_delay_ms.max(50),
            max_delay_ms: max_delay_ms.max(base_delay_ms.max(50)),
        }
    }

    pub fn record_failure(&mut self) -> Option<Duration> {
        self.failures = self.failures.saturating_add(1);
        if self.failures > self.max_failures {
            return None;
        }
        let shift = (self.failures - 1).min(10);
        let delay = self
            .base_delay_ms
            .saturating_mul(1u64 << shift)
            .min(self.max_delay_ms);
        Some(Duration::from_millis(delay))
    }

    pub fn record_success(&mut self) {
        self.failures = 0;
    }
}

/// Parsed Linux `/sys/class/input/event*/device/capabilities/*` summary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputCapsSummary {
    pub has_touchscreen: bool,
    pub has_stylus: bool,
    pub has_pointer: bool,
    pub has_keyboard: bool,
}

fn bit_set_hex_words(hex_line: &str, bit: usize) -> bool {
    let words: Vec<u64> = hex_line
        .split_whitespace()
        .filter_map(|w| u64::from_str_radix(w, 16).ok())
        .collect();
    // Linux sysfs exports capability bitmasks most-significant word first.
    let word_bits = usize::BITS as usize;
    let idx_from_lsb = bit / word_bits;
    let bit_in_word = bit % word_bits;
    if idx_from_lsb >= words.len() {
        return false;
    }
    let word = words[words.len() - 1 - idx_from_lsb];
    (word & (1u64 << bit_in_word)) != 0
}

/// Discovers real input capabilities from Linux sysfs without assuming that any
/// `/dev/input/event*` node implies a touchscreen.
pub fn probe_input_caps(sysfs_input_root: &Path) -> InputCapsSummary {
    const ABS_MT_POSITION_X: usize = 0x35;
    const BTN_LEFT: usize = 0x110;
    const BTN_TOOL_PEN: usize = 0x140;
    const BTN_TOUCH: usize = 0x14a;
    const KEY_A: usize = 30;

    let mut summary = InputCapsSummary::default();
    let Ok(rd) = fs::read_dir(sysfs_input_root) else {
        return summary;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("event") {
            continue;
        }
        let caps_dir = entry.path().join("device/capabilities");
        if let Ok(abs) = fs::read_to_string(caps_dir.join("abs")) {
            if bit_set_hex_words(&abs, ABS_MT_POSITION_X) {
                summary.has_touchscreen = true;
            }
        }
        if let Ok(key) = fs::read_to_string(caps_dir.join("key")) {
            if bit_set_hex_words(&key, BTN_TOUCH) && !bit_set_hex_words(&key, BTN_TOOL_PEN) {
                summary.has_touchscreen = true;
            }
            if bit_set_hex_words(&key, BTN_TOOL_PEN) {
                summary.has_stylus = true;
            }
            if bit_set_hex_words(&key, BTN_LEFT) {
                summary.has_pointer = true;
            }
            if bit_set_hex_words(&key, KEY_A) {
                summary.has_keyboard = true;
            }
        }
    }
    summary
}

/// Finds an installed `Xwayland` executable on `$PATH`.
pub fn find_xwayland(path_env: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let pv = path_env?;
    for dir in std::env::split_paths(pv) {
        let cand = dir.join("Xwayland");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_drm_connectors_from_sysfs_tree() {
        let root = std::env::temp_dir().join(format!("dl_drm_sysfs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("card0")).unwrap();
        fs::create_dir_all(root.join("card0-eDP-1")).unwrap();
        fs::write(root.join("card0-eDP-1/status"), "connected\n").unwrap();
        fs::write(root.join("card0-eDP-1/enabled"), "enabled\n").unwrap();
        fs::write(root.join("card0-eDP-1/modes"), "2560x1600\n1920x1200\n").unwrap();
        fs::create_dir_all(root.join("card0-HDMI-A-1")).unwrap();
        fs::write(root.join("card0-HDMI-A-1/status"), "disconnected\n").unwrap();

        let conns = enumerate_drm_connectors(&root);
        assert_eq!(conns.len(), 2);
        assert_eq!(conns[0].name, "card0-HDMI-A-1");
        assert!(!conns[0].connected);
        assert_eq!(conns[1].name, "card0-eDP-1");
        assert!(conns[1].connected && conns[1].enabled);
        assert_eq!(conns[1].preferred_mode.as_deref(), Some("2560x1600"));
        assert_eq!(conns[1].modes.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn builds_rootless_xwayland_args_and_bounded_backoff() {
        let args = xwayland_launch_args(2, Some(Path::new("/run/user/1000/Xauth")));
        assert_eq!(
            args,
            vec![
                ":2",
                "-rootless",
                "-terminate",
                "-nolisten",
                "tcp",
                "-auth",
                "/run/user/1000/Xauth"
            ]
        );

        let mut b = RestartBackoff::new(3, 200, 600);
        assert_eq!(b.record_failure(), Some(Duration::from_millis(200)));
        assert_eq!(b.record_failure(), Some(Duration::from_millis(400)));
        assert_eq!(b.record_failure(), Some(Duration::from_millis(600)));
        assert_eq!(b.record_failure(), None);
        b.record_success();
        assert_eq!(b.failures, 0);
        assert_eq!(b.record_failure(), Some(Duration::from_millis(200)));
    }

    #[test]
    fn probes_real_input_capability_bitmasks_without_faking_touch() {
        let root = std::env::temp_dir().join(format!("dl_input_caps_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // event0: keyboard only (KEY_A = bit 30 => 0x40000000)
        let kbd = root.join("event0/device/capabilities");
        fs::create_dir_all(&kbd).unwrap();
        fs::write(kbd.join("key"), "40000000\n").unwrap();
        let c1 = probe_input_caps(&root);
        assert!(c1.has_keyboard && !c1.has_touchscreen && !c1.has_stylus && !c1.has_pointer);

        // event1: multitouch screen (ABS_MT_POSITION_X = bit 0x35 = 53 => 1 << 53 = 0x20000000000000)
        let ts = root.join("event1/device/capabilities");
        fs::create_dir_all(&ts).unwrap();
        fs::write(ts.join("abs"), "20000000000000\n").unwrap();
        // event2: stylus pen (BTN_TOOL_PEN = bit 0x140 = 320 => word 5 LSB = 1 => "1 0 0 0 0 0")
        let pen = root.join("event2/device/capabilities");
        fs::create_dir_all(&pen).unwrap();
        fs::write(pen.join("key"), "1 0 0 0 0 0\n").unwrap();
        let c2 = probe_input_caps(&root);
        assert!(c2.has_keyboard && c2.has_touchscreen && c2.has_stylus && !c2.has_pointer);
        let _ = fs::remove_dir_all(&root);
    }
}
