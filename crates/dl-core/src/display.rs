//! Real, distinct display resolution presets across phones, tablets, and 4K monitors.
//!
//! Each preset changes the actual logical short-edge canvas size (not a constant view),
//! letting users trade UI size against multi-window workspace room cleanly at any ratio.

use crate::geometry::Size;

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

    /// Computes `(logical_size, scale_120)` for a physical display `(phys_w, phys_h)`.
    ///
    /// Allows `scale_f` down to `0.5` (`scale_120 >= 60`) and up to `4.0` (`scale_120 <= 480`)
    /// so every preset produces a genuinely distinct logical canvas while preserving aspect ratio.
    pub fn output_geometry(self, phys_w: u32, phys_h: u32) -> (Size, u32) {
        let w = phys_w.max(320);
        let h = phys_h.max(240);
        let target = self.target_short_edge();
        let scale_f = if target == 0 {
            1.0
        } else {
            let short_px = w.min(h).max(320) as f32;
            (short_px / target as f32).clamp(0.5, 4.0)
        };
        let scale_120 = (scale_f * 120.0).round().max(60.0) as u32;
        let exact_scale = scale_120 as f32 / 120.0;
        let lw = ((w as f32) / exact_scale).round().max(320.0) as u32;
        let lh = ((h as f32) / exact_scale).round().max(240.0) as u32;
        (Size::new(lw, lh), scale_120)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(DisplayPreset::Compact540.output_geometry(1440, 3168).0, Size::new(540, 1188));
        assert_eq!(DisplayPreset::Standard720.output_geometry(1440, 3168).0, Size::new(720, 1584));
        assert_eq!(DisplayPreset::Fhd1080.output_geometry(1440, 3168).0, Size::new(1080, 2376));
        assert_eq!(DisplayPreset::Res15K.output_geometry(1440, 3168).0, Size::new(1200, 2640));
        assert_eq!(DisplayPreset::Res2K.output_geometry(1440, 3168).0, Size::new(1440, 3168));
        assert_eq!(DisplayPreset::Res25K.output_geometry(1440, 3168).0, Size::new(1600, 3520));
        assert_eq!(DisplayPreset::Res3K.output_geometry(1440, 3168).0, Size::new(1800, 3960));
        assert_eq!(DisplayPreset::Res4K.output_geometry(1440, 3168).0, Size::new(2160, 4752));
        assert_eq!(DisplayPreset::Native.output_geometry(1440, 3168), (Size::new(1440, 3168), 120));
    }
}
