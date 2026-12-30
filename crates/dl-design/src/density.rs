// SPDX-License-Identifier: MIT OR Apache-2.0
//! Responsive density and touch-target sizing rules.

use crate::geometry::ControlHeightScale;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DensityMode {
    PointerFirst,
    #[default]
    TouchFirst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DensityMetrics {
    pub mode: DensityMode,
    pub min_hit_target_px: u32,
    pub control_height_px: u32,
    pub row_height_px: u32,
    pub titlebar_height_px: u32,
    pub item_gap_px: u32,
    pub section_padding_px: u32,
}

impl DensityMode {
    pub const fn metrics(self) -> DensityMetrics {
        match self {
            Self::TouchFirst => DensityMetrics {
                mode: self,
                min_hit_target_px: ControlHeightScale::DEFAULT.touch_recommended,
                control_height_px: ControlHeightScale::DEFAULT.touch_min,
                row_height_px: 52,
                titlebar_height_px: 42,
                item_gap_px: 10,
                section_padding_px: 16,
            },
            Self::PointerFirst => DensityMetrics {
                mode: self,
                min_hit_target_px: ControlHeightScale::DEFAULT.compact,
                control_height_px: ControlHeightScale::DEFAULT.regular,
                row_height_px: 40,
                titlebar_height_px: 38,
                item_gap_px: 8,
                section_padding_px: 12,
            },
        }
    }
}
