// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical responsive display classification, centralized logical breakpoints,
//! content-width policies, dynamic grid helpers, and validation display matrix.
//!
//! All dimensions in this module are strictly **logical coordinates**.
//! Rendering density (`scale_120`) is kept independent from layout geometry so
//! higher physical resolutions preserve crispness and visual proportions without
//! distorting component sizes or intensifying Horizon Luminous Glass materials.

use dl_core::{normalize_scale_120, Size, CANONICAL_DESIGN_REFERENCE};

use crate::density::DensityMode;

/// Centralized logical-coordinate breakpoints governing every DLKit component,
/// shell surface, and first-party application.
pub struct ResponsiveBreakpoints;

impl ResponsiveBreakpoints {
    /// Below this width, sidebars collapse into drawers/overlays and layouts stack single-column.
    pub const COMPACT_PORTRAIT_MAX: u32 = 599;
    /// Logical width threshold at which persistent sidebars collapse into a drawer.
    pub const SIDEBAR_DRAWER_MAX: u32 = 600;
    /// Minimum width allowing side-by-side split views (editor + preview, etc.).
    pub const SPLIT_MIN: u32 = 600;
    /// Minimum width showing compact status bar chips/metadata.
    pub const STATUS_CHIPS_MIN: u32 = 480;
    /// Minimum width displaying text labels alongside toolbar icons.
    pub const TOOLBAR_LABELS_MIN: u32 = 680;
    /// Upper bound of compact width tier (`dl-kit::ResponsiveClass::Compact`).
    pub const KIT_COMPACT_MAX: u32 = 520;
    /// Upper bound of medium / compact-landscape tier.
    pub const KIT_MEDIUM_MAX: u32 = 820;
    /// Standard desktop expanded threshold (`dl-kit::ResponsiveClass::Expanded`).
    pub const EXPANDED_MIN: u32 = 1024;
    /// Wide desktop threshold (`dl-kit::ResponsiveClass::Wide`).
    pub const WIDE_MIN: u32 = 1280;
    /// Logical width where sidebars expand comfortably (`248px`).
    pub const LARGE_SIDEBAR_MIN: u32 = 1400;
    /// Ultrawide logical aspect-ratio threshold (`width / height >= 1.95`, e.g. `3168×1440` = `2.2:1`).
    pub const ULTRAWIDE_ASPECT_PCT: u32 = 195;
    /// 16:10 threshold band (`1.52..=1.68` logical aspect ratio, e.g. `2560×1600` = `1.60:1`).
    pub const RATIO_16X10_MIN_PCT: u32 = 152;
    pub const RATIO_16X10_MAX_PCT: u32 = 168;
    /// High-resolution 4K+ logical-or-physical threshold.
    pub const HIGH_RES_4K_PHYS_W: u32 = CANONICAL_DESIGN_REFERENCE.width;
    /// Maximum readable content width inside standard wide/4K workspaces.
    pub const MAX_READABLE_CONTENT_W: u32 = 1360;
    /// Maximum readable content width inside ultrawide (`>= 1.95:1`) workspaces.
    pub const ULTRAWIDE_MAX_CONTENT_W: u32 = 1560;
}

/// Behavioral display category (one unified design system — never separate UIs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisplayClass {
    /// Narrow portrait phone/split-screen (`w < h` and `w < 600`).
    CompactPortrait,
    /// Large portrait tablet/phone (`w < h` and `w >= 600`).
    LargePortrait,
    /// Smaller landscape viewport or cramped floating window (`w >= h` and `w < 960`).
    CompactLandscape,
    /// Standard 16:9 (and nearby) landscape desktop workspace.
    Standard16x9,
    /// 16:10 landscape desktop workspace (e.g. `2560×1600`).
    Standard16x10,
    /// Ultrawide (`w / h >= 1.95`, e.g. `3168×1440` 2.2:1).
    Ultrawide,
    /// High-resolution 4K+ workspace (`physical_w >= 3840` or `logical_w >= 1920` standard).
    HighRes4K,
}

impl DisplayClass {
    pub const fn label(self) -> &'static str {
        match self {
            Self::CompactPortrait => "Compact Portrait",
            Self::LargePortrait => "Large Portrait",
            Self::CompactLandscape => "Compact Landscape",
            Self::Standard16x9 => "Standard 16:9",
            Self::Standard16x10 => "Adaptive 16:10",
            Self::Ultrawide => "Ultrawide",
            Self::HighRes4K => "High-Resolution 4K+",
        }
    }

    pub const fn is_portrait(self) -> bool {
        matches!(self, Self::CompactPortrait | Self::LargePortrait)
    }

    pub const fn is_ultrawide(self) -> bool {
        matches!(self, Self::Ultrawide)
    }

    /// Classifies an output/window using **logical** layout dimensions and
    /// independent `scale_120` density (used only to recognize true 4K+ physical outputs).
    pub fn classify(logical_size: Size, scale_120: u32) -> Self {
        let lw = logical_size.width.max(1);
        let lh = logical_size.height.max(1);
        if lw < lh {
            return if lw < ResponsiveBreakpoints::SIDEBAR_DRAWER_MAX {
                Self::CompactPortrait
            } else {
                Self::LargePortrait
            };
        }
        let sc = normalize_scale_120(scale_120, 1);
        let phys_w = ((lw as u64 * sc as u64) + 60) / 120;
        let ratio_pct = ((lw as u64 * 100) / lh as u64) as u32;
        if lw < 960 {
            Self::CompactLandscape
        } else if ratio_pct >= ResponsiveBreakpoints::ULTRAWIDE_ASPECT_PCT {
            Self::Ultrawide
        } else if (ResponsiveBreakpoints::RATIO_16X10_MIN_PCT
            ..=ResponsiveBreakpoints::RATIO_16X10_MAX_PCT)
            .contains(&ratio_pct)
        {
            if phys_w >= ResponsiveBreakpoints::HIGH_RES_4K_PHYS_W as u64 {
                Self::HighRes4K
            } else {
                Self::Standard16x10
            }
        } else if phys_w >= ResponsiveBreakpoints::HIGH_RES_4K_PHYS_W as u64 {
            Self::HighRes4K
        } else {
            Self::Standard16x9
        }
    }
}

/// Authoritative responsive layout policy derived from logical dimensions,
/// independent rendering `scale_120`, and input `DensityMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResponsivePolicy {
    pub display_class: DisplayClass,
    pub logical_size: Size,
    pub scale_120: u32,
    pub use_sidebar_drawer: bool,
    pub sidebar_width_px: u32,
    pub max_content_width_px: u32,
    pub page_padding_px: u32,
    pub gutter_gap_px: u32,
    pub toolbar_show_labels: bool,
    pub status_show_chips: bool,
    pub split_side_by_side: bool,
    pub preview_max_width_px: u32,
    pub preview_max_height_px: u32,
    pub dialog_max_width_px: u32,
    pub dialog_max_height_px: u32,
    pub card_min_width_px: u32,
    pub min_touch_target_px: u32,
}

impl ResponsivePolicy {
    pub fn compute(logical_size: Size, scale_120: u32, density: DensityMode) -> Self {
        let sc = normalize_scale_120(scale_120, 1);
        let lw = logical_size.width.max(1);
        let lh = logical_size.height.max(1);
        let display_class = DisplayClass::classify(logical_size, sc);
        let use_sidebar_drawer = lw < ResponsiveBreakpoints::SIDEBAR_DRAWER_MAX;

        let sidebar_width_px = if use_sidebar_drawer {
            (lw.saturating_sub(48)).clamp(200, 260)
        } else if lw <= 760 {
            192
        } else if lw >= ResponsiveBreakpoints::LARGE_SIDEBAR_MIN {
            248
        } else {
            216
        };

        let max_content_width_px = match display_class {
            DisplayClass::Ultrawide => ResponsiveBreakpoints::ULTRAWIDE_MAX_CONTENT_W,
            DisplayClass::HighRes4K => ResponsiveBreakpoints::MAX_READABLE_CONTENT_W + 120,
            DisplayClass::CompactPortrait => lw,
            DisplayClass::LargePortrait => lw.min(920),
            DisplayClass::CompactLandscape
            | DisplayClass::Standard16x9
            | DisplayClass::Standard16x10 => ResponsiveBreakpoints::MAX_READABLE_CONTENT_W,
        };

        let (page_padding_px, gutter_gap_px) = if lw < 520 {
            (10, 8)
        } else if lw < 820 {
            (12, 10)
        } else if lw >= ResponsiveBreakpoints::LARGE_SIDEBAR_MIN {
            (18, 14)
        } else {
            (14, 12)
        };

        let card_min_width_px = if lw < 520 { 220 } else { 280 };
        let preview_max_width_px = match display_class {
            DisplayClass::Ultrawide => 520,
            DisplayClass::HighRes4K => 500,
            DisplayClass::CompactPortrait => lw.saturating_sub(page_padding_px * 2 + 16).max(200),
            _ => 440,
        };
        let preview_max_height_px = if lh < 560 { 148 } else { 196 };

        let dialog_max_width_px = lw.saturating_sub(page_padding_px * 2).clamp(260, 560);
        let dialog_max_height_px = lh.saturating_sub(page_padding_px * 2).clamp(200, 640);

        Self {
            display_class,
            logical_size,
            scale_120: sc,
            use_sidebar_drawer,
            sidebar_width_px,
            max_content_width_px,
            page_padding_px,
            gutter_gap_px,
            toolbar_show_labels: lw >= ResponsiveBreakpoints::TOOLBAR_LABELS_MIN,
            status_show_chips: lw >= ResponsiveBreakpoints::STATUS_CHIPS_MIN,
            split_side_by_side: lw >= ResponsiveBreakpoints::SPLIT_MIN,
            preview_max_width_px,
            preview_max_height_px,
            dialog_max_width_px,
            dialog_max_height_px,
            card_min_width_px,
            min_touch_target_px: density.metrics().min_hit_target_px,
        }
    }

    /// Computes dynamic card-grid column count bounded by `[1, max_cols]` and `min_card_w`.
    pub fn card_grid_cols(&self, avail_w: u32, min_card_w: u32, max_cols: usize) -> usize {
        let cell = min_card_w.max(120);
        let gap = self.gutter_gap_px;
        let raw = ((avail_w.saturating_add(gap)) / (cell.saturating_add(gap))).max(1) as usize;
        raw.min(max_cols.max(1))
    }

    /// Computes dynamic file-grid column count from available logical workspace width.
    pub fn file_grid_cols(&self, avail_w: u32, min_tile_w: u32, gap: u32) -> usize {
        let cell = min_tile_w.max(72);
        let usable = avail_w.saturating_sub(self.page_padding_px * 2);
        ((usable.saturating_add(gap)) / (cell.saturating_add(gap))).max(1) as usize
    }

    /// Computes effective inner content width capped at `max_content_width_px` so ultrawide
    /// layouts keep comfortable readable lines and balanced columns.
    pub fn readable_content_width(&self, avail_w: u32) -> u32 {
        avail_w.min(self.max_content_width_px).max(avail_w.min(320))
    }
}

/// One entry in DLDesktop's canonical project-wide display validation matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayValidationTarget {
    pub name: &'static str,
    pub physical_width: u32,
    pub physical_height: u32,
    pub test_scale_120: u32,
    pub expected_class: DisplayClass,
}

impl DisplayValidationTarget {
    pub fn logical_size(self) -> Size {
        let sc = self.test_scale_120 as f64 / 120.0;
        Size::new(
            (self.physical_width as f64 / sc).round() as u32,
            (self.physical_height as f64 / sc).round() as u32,
        )
    }
}

/// Mandatory seven-target validation matrix spanning canonical 4K 16:9,
/// actual ultrawide `3168×1440` (`2.2:1`), 16:10, FHD, compact landscape,
/// large portrait, and narrow portrait.
pub const VALIDATION_DISPLAY_MATRIX: [DisplayValidationTarget; 7] = [
    DisplayValidationTarget {
        name: "Canonical 4K 16:9",
        physical_width: 3840,
        physical_height: 2160,
        test_scale_120: 240, // 2.0x -> 1920x1080 logical
        expected_class: DisplayClass::HighRes4K,
    },
    DisplayValidationTarget {
        name: "Ultrawide Device (2.2:1)",
        physical_width: 3168,
        physical_height: 1440,
        test_scale_120: 240, // 2.0x -> 1584x720 logical
        expected_class: DisplayClass::Ultrawide,
    },
    DisplayValidationTarget {
        name: "Adaptive 16:10",
        physical_width: 2560,
        physical_height: 1600,
        test_scale_120: 180, // 1.5x -> 1707x1067 logical
        expected_class: DisplayClass::Standard16x10,
    },
    DisplayValidationTarget {
        name: "Standard Desktop FHD",
        physical_width: 1920,
        physical_height: 1080,
        test_scale_120: 120, // 1.0x -> 1920x1080 logical
        expected_class: DisplayClass::Standard16x9,
    },
    DisplayValidationTarget {
        name: "Smaller Landscape",
        physical_width: 1600,
        physical_height: 900,
        test_scale_120: 120, // 1.0x -> 1600x900 logical
        expected_class: DisplayClass::Standard16x9,
    },
    DisplayValidationTarget {
        name: "Large Portrait",
        physical_width: 1440,
        physical_height: 2560,
        test_scale_120: 240, // 2.0x -> 720x1280 logical
        expected_class: DisplayClass::LargePortrait,
    },
    DisplayValidationTarget {
        name: "Narrow Portrait",
        physical_width: 1080,
        physical_height: 2400,
        test_scale_120: 240, // 2.0x -> 540x1200 logical
        expected_class: DisplayClass::CompactPortrait,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_matrix_classifies_all_seven_targets_correctly() {
        for t in VALIDATION_DISPLAY_MATRIX {
            let logical = t.logical_size();
            let got = DisplayClass::classify(logical, t.test_scale_120);
            assert_eq!(
                got,
                t.expected_class,
                "{}: physical {}x{} @ {} -> logical {}x{}",
                t.name,
                t.physical_width,
                t.physical_height,
                t.test_scale_120,
                logical.width,
                logical.height
            );
            let policy =
                ResponsivePolicy::compute(logical, t.test_scale_120, DensityMode::TouchFirst);
            assert!(policy.min_touch_target_px >= 48);
            assert!(policy.dialog_max_width_px <= logical.width);
            assert!(policy.dialog_max_height_px <= logical.height);
            assert!(policy.card_grid_cols(logical.width, 280, 4) >= 1);
            assert!(policy.file_grid_cols(logical.width, 108, 8) >= 1);
        }
    }

    #[test]
    fn ultrawide_3168x1440_caps_readable_width_and_uses_multi_column_policy() {
        let p2 = ResponsivePolicy::compute(Size::new(1584, 720), 240, DensityMode::PointerFirst);
        let p15 = ResponsivePolicy::compute(Size::new(1584, 720), 180, DensityMode::PointerFirst);
        assert_eq!(p2.display_class, DisplayClass::Ultrawide);
        assert_eq!(p15.display_class, DisplayClass::Ultrawide);
        assert!(!p2.use_sidebar_drawer);
        assert_eq!(p2.sidebar_width_px, p15.sidebar_width_px);
        assert_eq!(p2.max_content_width_px, p15.max_content_width_px);
        assert!(p2.card_grid_cols(1280, 280, 4) >= 3);
    }
}
