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
        assert_eq!(args, vec![":2", "-rootless", "-terminate", "-nolisten", "tcp", "-auth", "/run/user/1000/Xauth"]);

        let mut b = RestartBackoff::new(3, 200, 600);
        assert_eq!(b.record_failure(), Some(Duration::from_millis(200)));
        assert_eq!(b.record_failure(), Some(Duration::from_millis(400)));
        assert_eq!(b.record_failure(), Some(Duration::from_millis(600)));
        assert_eq!(b.record_failure(), None);
        b.record_success();
        assert_eq!(b.failures, 0);
        assert_eq!(b.record_failure(), Some(Duration::from_millis(200)));
    }
}
