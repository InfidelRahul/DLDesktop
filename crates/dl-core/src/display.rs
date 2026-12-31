//! Real, distinct display resolution presets, canonical 4K 16:9 design reference,
//! multi-display topology primitives, and automatic HiDPI scale profiles.
//!
//! - The canonical design reference (`3840x2160`, 4K UHD 16:9) is a **design
//!   specification** only — never a hardcoded runtime window or canvas size.
//! - Every `DisplayPreset` defines a real target logical short-edge canvas (`0` = physical 1:1).
//! - Automatic scaling derives `scale_120` directly from `(physical_size, target_short_edge)`
//!   so `3168x1440 -> 1584x720 @ 240 (2.0x)` and `2376x1080 -> 1584x720 @ 180 (1.5x)` hold identically.
//! - Users may optionally override scale explicitly via `DisplayScaleOverride`
//!   (`1.0x`, `1.25x`, `1.5x`, `1.75x`, `2.0x`, `2.5x`, `3.0x`, `3.5x`, `4.0x`).

use crate::geometry::{Insets, OutputInfo, Point, Rect, Rotation, Size};

/// Single canonical design reference (4K UHD, 16:9).
///
/// Used solely for design documentation, visual proportions, reference
/// screenshots, and regression baselines — never hardcoded as runtime output or
/// window dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanonicalDesignReference {
    pub width: u32,
    pub height: u32,
    pub aspect_num: u32,
    pub aspect_den: u32,
    pub label: &'static str,
}

pub const CANONICAL_DESIGN_REFERENCE: CanonicalDesignReference = CanonicalDesignReference {
    width: 3840,
    height: 2160,
    aspect_num: 16,
    aspect_den: 9,
    label: "3840×2160 (4K UHD, 16:9)",
};

impl CanonicalDesignReference {
    pub const fn physical_size(self) -> Size {
        Size::new(self.width, self.height)
    }

    pub const fn logical_size_at_scale_120(self, scale_120: u32) -> Size {
        let sc = if scale_120 < 60 {
            60
        } else if scale_120 > 480 {
            480
        } else {
            scale_120
        };
        let lw = (self.width as u64 * 120 + (sc as u64 / 2)) / sc as u64;
        let lh = (self.height as u64 * 120 + (sc as u64 / 2)) / sc as u64;
        Size::new(lw as u32, lh as u32)
    }
}

/// Standard Wayland `scale_120` ladder for explicit HiDPI profiles (`1.0x` .. `4.0x`).
pub const SUPPORTED_SCALE_120_LADDER: [u32; 9] = [120, 150, 180, 210, 240, 300, 360, 420, 480];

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
    Scale350,
    Scale400,
}

impl DisplayScaleOverride {
    pub const MAX_ID: u8 = 9;

    pub const ALL: [Self; 10] = [
        Self::Auto,
        Self::Scale100,
        Self::Scale125,
        Self::Scale150,
        Self::Scale175,
        Self::Scale200,
        Self::Scale250,
        Self::Scale300,
        Self::Scale350,
        Self::Scale400,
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
            Self::Scale350 => 8,
            Self::Scale400 => 9,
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
            8 => Self::Scale350,
            9 => Self::Scale400,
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
            Self::Scale350 => Some(420),
            Self::Scale400 => Some(480),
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
            Self::Scale350 => "3.5x",
            Self::Scale400 => "4.0x",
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

/// Output placement inside a multi-display logical desktop coordinate space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputPlacement {
    pub info: OutputInfo,
    /// Top-left logical desktop origin of this output.
    pub origin: Point,
    pub primary: bool,
}

impl OutputPlacement {
    pub const fn logical_bounds(self) -> Rect {
        Rect::new(
            self.origin.x,
            self.origin.y,
            self.info.logical_size.width,
            self.info.logical_size.height,
        )
    }
}

/// Platform-independent multi-display topology storing per-output physical
/// resolution, logical geometry, and independent rendering `scale_120`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayTopology {
    outputs: Vec<OutputPlacement>,
}

impl DisplayTopology {
    pub fn single(info: OutputInfo) -> Self {
        Self {
            outputs: vec![OutputPlacement {
                info,
                origin: Point { x: 0, y: 0 },
                primary: true,
            }],
        }
    }

    pub fn outputs(&self) -> &[OutputPlacement] {
        &self.outputs
    }

    pub fn primary(&self) -> Option<&OutputPlacement> {
        self.outputs
            .iter()
            .find(|o| o.primary)
            .or_else(|| self.outputs.first())
    }

    pub fn output_by_id(&self, id: u32) -> Option<&OutputPlacement> {
        self.outputs.iter().find(|o| o.info.id == id)
    }

    /// Inserts or updates an output without disturbing other outputs' independent scales.
    pub fn upsert(&mut self, info: OutputInfo, origin: Point, primary: bool) {
        if primary {
            for o in &mut self.outputs {
                o.primary = false;
            }
        }
        if let Some(existing) = self.outputs.iter_mut().find(|o| o.info.id == info.id) {
            existing.info = info;
            existing.origin = origin;
            if primary {
                existing.primary = true;
            }
        } else {
            let make_primary = primary || self.outputs.is_empty();
            self.outputs.push(OutputPlacement {
                info,
                origin,
                primary: make_primary,
            });
        }
    }

    /// Removes a disconnected output; promotes the first remaining output if primary left.
    pub fn remove(&mut self, id: u32) -> Option<OutputPlacement> {
        let idx = self.outputs.iter().position(|o| o.info.id == id)?;
        let removed = self.outputs.remove(idx);
        if removed.primary && !self.outputs.is_empty() && !self.outputs.iter().any(|o| o.primary) {
            self.outputs[0].primary = true;
        }
        Some(removed)
    }

    /// Returns the output containing `pt`, falling back to primary output.
    pub fn output_for_point(&self, pt: Point) -> Option<&OutputPlacement> {
        self.outputs
            .iter()
            .find(|o| o.logical_bounds().contains(pt))
            .or_else(|| self.primary())
    }

    /// Returns the output with the largest overlap area for `rect` (falling back to primary).
    pub fn output_for_rect(&self, rect: Rect) -> Option<&OutputPlacement> {
        let mut best: Option<(u64, &OutputPlacement)> = None;
        for o in &self.outputs {
            let b = o.logical_bounds();
            let x0 = rect.x.max(b.x);
            let y0 = rect.y.max(b.y);
            let x1 = rect.right().min(b.right());
            let y1 = rect.bottom().min(b.bottom());
            if x1 > x0 && y1 > y0 {
                let area = (x1 - x0) as u64 * (y1 - y0) as u64;
                if best.is_none_or(|(prev, _)| area > prev) {
                    best = Some((area, o));
                }
            }
        }
        best.map(|(_, o)| o).or_else(|| self.primary())
    }

    /// Returns the authoritative `scale_120` for a window rect's owning output.
    pub fn scale_120_for_rect(&self, rect: Rect) -> u32 {
        self.output_for_rect(rect)
            .map(|o| o.info.scale_120)
            .unwrap_or(120)
    }

    /// Relocates a window safely onto `target_output_id` preserving logical dimensions
    /// clamped into the target output's usable logical bounds.
    pub fn clamp_rect_to_output(&self, rect: Rect, target_output_id: u32, min_size: Size) -> Rect {
        let Some(out) = self
            .output_by_id(target_output_id)
            .or_else(|| self.primary())
        else {
            return rect;
        };
        let b = out.logical_bounds().inset(out.info.safe_area);
        let w = rect.width.max(min_size.width).min(b.width);
        let h = rect.height.max(min_size.height).min(b.height);
        let max_x = b.x + (b.width.saturating_sub(w)) as i32;
        let max_y = b.y + (b.height.saturating_sub(h)) as i32;
        Rect::new(
            rect.x.clamp(b.x, max_x.max(b.x)),
            rect.y.clamp(b.y, max_y.max(b.y)),
            w,
            h,
        )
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
            (DisplayScaleOverride::Scale350, 420),
            (DisplayScaleOverride::Scale400, 480),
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

    #[test]
    fn canonical_reference_and_multi_display_topology_stay_independent() {
        assert_eq!(
            CANONICAL_DESIGN_REFERENCE.physical_size(),
            Size::new(3840, 2160)
        );
        assert_eq!(
            CANONICAL_DESIGN_REFERENCE.logical_size_at_scale_120(240),
            Size::new(1920, 1080)
        );
        let primary = OutputInfo::from_physical(
            1,
            Size::new(3168, 1440),
            240,
            144_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let secondary = OutputInfo::from_physical(
            2,
            Size::new(2560, 1600),
            180,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut topo = DisplayTopology::single(primary);
        topo.upsert(secondary, Point { x: 1584, y: 0 }, false);
        assert_eq!(topo.outputs().len(), 2);
        assert_eq!(topo.scale_120_for_rect(Rect::new(100, 100, 800, 500)), 240);
        assert_eq!(topo.scale_120_for_rect(Rect::new(1800, 100, 800, 500)), 180);
        let moved =
            topo.clamp_rect_to_output(Rect::new(200, 100, 900, 600), 2, Size::new(240, 180));
        assert_eq!(moved.x, 1584);
        assert_eq!((moved.width, moved.height), (900, 600));
        assert!(topo.remove(1).is_some());
        assert_eq!(topo.primary().map(|o| o.info.id), Some(2));
    }
}
