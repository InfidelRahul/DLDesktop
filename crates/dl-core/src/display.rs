//! Real, distinct display resolution presets and automatic HiDPI scale profiles.
//!
//! - Every `DisplayPreset` defines a real target logical short-edge canvas (`0` = physical 1:1).
//! - Automatic scaling derives `scale_120` directly from `(physical_size, target_short_edge)`
//!   so `3168x1440 -> 1584x720 @ 240 (2.0x)` and `2376x1080 -> 1584x720 @ 180 (1.5x)` hold identically.
//! - Users may optionally override scale explicitly via `DisplayScaleOverride`
//!   (`1.0x`, `1.25x`, `1.5x`, `1.75x`, `2.0x`, `2.5x`, `3.0x`).

use crate::geometry::{Insets, OutputInfo, Rotation, Size};

/// Standard Wayland `scale_120` ladder for explicit HiDPI profiles (`1.0x` .. `3.0x`).
pub const SUPPORTED_SCALE_120_LADDER: [u32; 7] = [120, 150, 180, 210, 240, 300, 360];

/// Explicit user scale override persisted in `appearance.toml` (`scale_override`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DisplayScaleOverride {
    #[default]
    Auto,
    Scale100,
    Scale125,
    Scale150,
    Scale175,
    Scale200,
    Scale250,
    Scale300,
}

impl DisplayScaleOverride {
    pub const MAX_ID: u8 = 7;

    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Scale100,
        Self::Scale125,
        Self::Scale150,
        Self::Scale175,
        Self::Scale200,
        Self::Scale250,
        Self::Scale300,
    ];

    pub const fn id(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::Scale100 => 1,
            Self::Scale125 => 2,
            Self::Scale150 => 3,
            Self::Scale175 => 4,
            Self::Scale200 => 5,
            Self::Scale250 => 6,
            Self::Scale300 => 7,
        }
    }

    /// Parses a persisted override ID, falling back safely to `Auto` on unsupported values.
    pub const fn from_id(id: u8) -> Self {
        match id {
            1 => Self::Scale100,
            2 => Self::Scale125,
            3 => Self::Scale150,
            4 => Self::Scale175,
            5 => Self::Scale200,
            6 => Self::Scale250,
            7 => Self::Scale300,
            _ => Self::Auto,
        }
    }

    pub const fn scale_120(self) -> Option<u32> {
        match self {
            Self::Auto => None,
            Self::Scale100 => Some(120),
            Self::Scale125 => Some(150),
            Self::Scale150 => Some(180),
            Self::Scale175 => Some(210),
            Self::Scale200 => Some(240),
            Self::Scale250 => Some(300),
            Self::Scale300 => Some(360),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Scale100 => "1.0x",
            Self::Scale125 => "1.25x",
            Self::Scale150 => "1.5x",
            Self::Scale175 => "1.75x",
            Self::Scale200 => "2.0x",
            Self::Scale250 => "2.5x",
            Self::Scale300 => "3.0x",
        }
    }
}

/// Validates raw scale-120 values (`60..=480`), rejecting zero or out-of-range inputs.
pub fn validate_scale_120(raw: u32) -> Option<u32> {
    (60..=480).contains(&raw).then_some(raw)
}

/// Snaps an ideal scale ratio to an exact ladder entry when within `0.005`, otherwise
/// encodes cleanly in 1/120th units clamped to `60..=480` (`0.5x..=4.0x`).
pub fn compute_auto_scale_120(phys_w: u32, phys_h: u32, target_short_edge: u32) -> u32 {
    if target_short_edge == 0 {
        return 120;
    }
    let short_px = phys_w.max(320).min(phys_h.max(240)).max(320) as f64;
    let raw = (short_px / target_short_edge as f64).clamp(0.5, 4.0);
    for &step in &SUPPORTED_SCALE_120_LADDER {
        let sf = step as f64 / 120.0;
        if (raw - sf).abs() < 0.005 {
            return step;
        }
    }
    (raw * 120.0).round().clamp(60.0, 480.0) as u32
}

/// Persisted display preset IDs stored in `appearance.toml` (`resolution_preset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DisplayPreset {
    Compact540,
    #[default]
    Standard720,
    Large900,
    Fhd1080,
    Res15K,
    Res2K,
    Res25K,
    Res3K,
    Res4K,
    Native,
}

impl DisplayPreset {
    pub const MAX_ID: u8 = 9;

    /// Ordered preset list for the Settings `Display` page.
    pub const ALL: [Self; 10] = [
        Self::Compact540,
        Self::Standard720,
        Self::Large900,
        Self::Fhd1080,
        Self::Res15K,
        Self::Res2K,
        Self::Res25K,
        Self::Res3K,
        Self::Res4K,
        Self::Native,
    ];

    pub const fn id(self) -> u8 {
        match self {
            Self::Standard720 => 0,
            Self::Compact540 => 1,
            Self::Large900 => 2,
            Self::Fhd1080 => 3,
            Self::Native => 4,
            Self::Res15K => 5,
            Self::Res2K => 6,
            Self::Res25K => 7,
            Self::Res3K => 8,
            Self::Res4K => 9,
        }
    }

    pub const fn from_id(id: u8) -> Self {
        match id {
            1 => Self::Compact540,
            2 => Self::Large900,
            3 => Self::Fhd1080,
            4 => Self::Native,
            5 => Self::Res15K,
            6 => Self::Res2K,
            7 => Self::Res25K,
            8 => Self::Res3K,
            9 => Self::Res4K,
            _ => Self::Standard720,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact540 => "Compact (540p)",
            Self::Standard720 => "Standard (720p)",
            Self::Large900 => "Large (900p)",
            Self::Fhd1080 => "FHD (1080p)",
            Self::Res15K => "1.5K (1200p)",
            Self::Res2K => "2K / QHD (1440p)",
            Self::Res25K => "2.5K (1600p)",
            Self::Res3K => "3K (1800p)",
            Self::Res4K => "4K / UHD (2160p)",
            Self::Native => "Native (1:1)",
        }
    }

    /// Real logical short-edge resolution (`0` = unscaled physical display pixels).
    pub const fn target_short_edge(self) -> u32 {
        match self {
            Self::Compact540 => 540,
            Self::Standard720 => 720,
            Self::Large900 => 900,
            Self::Fhd1080 => 1080,
            Self::Res15K => 1200,
            Self::Res2K => 1440,
            Self::Res25K => 1600,
            Self::Res3K => 1800,
            Self::Res4K => 2160,
            Self::Native => 0,
        }
    }

    /// Concise description for the Settings `Display` page.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Compact540 => "540p canvas · Largest UI & touch targets",
            Self::Standard720 => "720p canvas · Balanced desktop default",
            Self::Large900 => "900p canvas · Extra workspace room",
            Self::Fhd1080 => "1080p canvas · Spacious multi-window view",
            Self::Res15K => "1200p canvas · High-density workspace",
            Self::Res2K => "1440p canvas · Desktop-grade QHD space",
            Self::Res25K => "1600p canvas · Ultra-spacious workspace",
            Self::Res3K => "1800p canvas · Expansive desktop canvas",
            Self::Res4K => "2160p canvas · Maximum UHD canvas",
            Self::Native => "Physical 1:1 pixels · Sharpest native map",
        }
    }

    /// Computes full authoritative `OutputInfo` separating physical pixels from logical geometry.
    #[allow(clippy::too_many_arguments)]
    pub fn output_info(
        self,
        id: u32,
        phys_w: u32,
        phys_h: u32,
        scale_override: DisplayScaleOverride,
        refresh_mhz: u32,
        rotation: Rotation,
        safe_area_phys: Insets,
    ) -> OutputInfo {
        let scale_120 = scale_override
            .scale_120()
            .unwrap_or_else(|| compute_auto_scale_120(phys_w, phys_h, self.target_short_edge()));
        OutputInfo::from_physical(
            id,
            Size::new(phys_w, phys_h),
            scale_120,
            refresh_mhz,
            rotation,
            safe_area_phys,
        )
    }

    /// Computes `(logical_size, scale_120)` for a physical display `(phys_w, phys_h)` in `Auto` mode.
    pub fn output_geometry(self, phys_w: u32, phys_h: u32) -> (Size, u32) {
        let info = self.output_info(
            1,
            phys_w,
            phys_h,
            DisplayScaleOverride::Auto,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        (info.logical_size, info.scale_120)
    }
}

/// Transaction wrapper allowing safe runtime display-preset apply with rollback on failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetTransaction {
    pub previous: OutputInfo,
    pub candidate: OutputInfo,
    pub committed: bool,
}

impl PresetTransaction {
    pub fn begin(previous: OutputInfo, candidate: OutputInfo) -> Result<Self, &'static str> {
        if validate_scale_120(candidate.scale_120).is_none() {
            return Err("unsupported scale_120 value");
        }
        if candidate.logical_size.width < 320 || candidate.logical_size.height < 240 {
            return Err("logical workspace smaller than minimum 320x240");
        }
        Ok(Self {
            previous,
            candidate,
            committed: false,
        })
    }

    pub fn commit(&mut self) -> OutputInfo {
        self.committed = true;
        self.candidate
    }

    pub fn rollback(&mut self) -> OutputInfo {
        self.committed = false;
        self.previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_transaction_rolls_back_and_rejects_invalid() {
        let prev = DisplayPreset::Standard720.output_info(
            1,
            2560,
            1440,
            DisplayScaleOverride::Auto,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let next = DisplayPreset::Standard720.output_info(
            1,
            2560,
            1440,
            DisplayScaleOverride::Scale150,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut tx = PresetTransaction::begin(prev, next).unwrap();
        assert_eq!(tx.rollback(), prev);
        assert_eq!(tx.commit(), next);
        assert!(tx.committed);

        let mut bad = next;
        bad.scale_120 = 999;
        assert!(PresetTransaction::begin(prev, bad).is_err());
    }

    #[test]
    fn required_hidpi_3168x1440_and_2376x1080_share_1584x720_logical() {
        let p = DisplayPreset::Standard720;
        let qhd = p.output_info(
            1,
            3168,
            1440,
            DisplayScaleOverride::Auto,
            144_000,
            Rotation::Normal,
            Insets::zero(),
        );
        assert_eq!(qhd.physical_size, Size::new(3168, 1440));
        assert_eq!(qhd.logical_size, Size::new(1584, 720));
        assert_eq!(qhd.scale_120, 240); // 2.0x

        let fhd = p.output_info(
            1,
            2376,
            1080,
            DisplayScaleOverride::Auto,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        assert_eq!(fhd.physical_size, Size::new(2376, 1080));
        assert_eq!(fhd.logical_size, Size::new(1584, 720));
        assert_eq!(fhd.scale_120, 180); // 1.5x

        assert!(
            qhd.differs_from(fhd),
            "same-aspect transition must still trigger reconfiguration"
        );

        // Portrait equivalents
        let qhd_p = p.output_info(
            1,
            1440,
            3168,
            DisplayScaleOverride::Auto,
            144_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let fhd_p = p.output_info(
            1,
            1080,
            2376,
            DisplayScaleOverride::Auto,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        assert_eq!(
            (qhd_p.logical_size, qhd_p.scale_120),
            (Size::new(720, 1584), 240)
        );
        assert_eq!(
            (fhd_p.logical_size, fhd_p.scale_120),
            (Size::new(720, 1584), 180)
        );
    }

    #[test]
    fn explicit_scale_overrides_and_invalid_inputs_behave_safely() {
        for (ov, expected_120) in [
            (DisplayScaleOverride::Scale100, 120),
            (DisplayScaleOverride::Scale125, 150),
            (DisplayScaleOverride::Scale150, 180),
            (DisplayScaleOverride::Scale175, 210),
            (DisplayScaleOverride::Scale200, 240),
            (DisplayScaleOverride::Scale250, 300),
            (DisplayScaleOverride::Scale300, 360),
        ] {
            assert_eq!(DisplayScaleOverride::from_id(ov.id()), ov);
            let out = DisplayPreset::Standard720.output_info(
                1,
                3000,
                1500,
                ov,
                60_000,
                Rotation::Normal,
                Insets::zero(),
            );
            assert_eq!(out.scale_120, expected_120);
        }
        assert_eq!(
            DisplayScaleOverride::from_id(255),
            DisplayScaleOverride::Auto
        );
        assert_eq!(validate_scale_120(0), None);
        assert_eq!(validate_scale_120(999), None);
        assert_eq!(validate_scale_120(180), Some(180));

        // Zero/tiny dimensions clamp safely without panic or division by zero.
        let tiny = DisplayPreset::Standard720.output_info(
            1,
            0,
            0,
            DisplayScaleOverride::Auto,
            0,
            Rotation::Normal,
            Insets::zero(),
        );
        assert_eq!(tiny.physical_size, Size::new(320, 240));
        assert!(tiny.scale_120 >= 60);
        assert!(tiny.refresh_mhz >= 30_000);
    }

    #[test]
    fn presets_produce_distinct_logical_workspaces_on_1440p() {
        let mut seen = Vec::new();
        for preset in DisplayPreset::ALL {
            assert_eq!(DisplayPreset::from_id(preset.id()), preset);
            if preset == DisplayPreset::Native {
                continue;
            }
            let (sz, _) = preset.output_geometry(1440, 3168);
            assert!(
                !seen.contains(&sz),
                "preset {} collided on {sz:?}",
                preset.label()
            );
            seen.push(sz);
        }
        assert_eq!(DisplayPreset::Standard720.id(), 0);
        assert_eq!(
            DisplayPreset::Compact540.output_geometry(1440, 3168).0,
            Size::new(540, 1188)
        );
        assert_eq!(
            DisplayPreset::Standard720.output_geometry(1440, 3168).0,
            Size::new(720, 1584)
        );
        assert_eq!(
            DisplayPreset::Fhd1080.output_geometry(1440, 3168).0,
            Size::new(1080, 2376)
        );
        assert_eq!(
            DisplayPreset::Res15K.output_geometry(1440, 3168).0,
            Size::new(1200, 2640)
        );
        assert_eq!(
            DisplayPreset::Res2K.output_geometry(1440, 3168).0,
            Size::new(1440, 3168)
        );
        assert_eq!(
            DisplayPreset::Res25K.output_geometry(1440, 3168).0,
            Size::new(1600, 3520)
        );
        assert_eq!(
            DisplayPreset::Res3K.output_geometry(1440, 3168).0,
            Size::new(1800, 3960)
        );
        assert_eq!(
            DisplayPreset::Res4K.output_geometry(1440, 3168).0,
            Size::new(2160, 4752)
        );
        assert_eq!(
            DisplayPreset::Native.output_geometry(1440, 3168),
            (Size::new(1440, 3168), 120)
        );
    }
}
