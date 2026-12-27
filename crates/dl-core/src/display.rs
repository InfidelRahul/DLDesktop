//! Standardized display resolution presets and `640`-baseline UI scaling math.
//!
//! `Compact (540p)` keeps its original `540` short-edge style (`ui_scale = 1.0`).
//! All standard/high-density presets (`640p`, `720p`, `900p`, `1080p`, `1.5K`, `2K`,
//! `2.5K`, `3K`, `4K`) preserve the comfortable `640` visual proportion by scaling
//! fonts, icons, and chrome proportionally (`target_short_edge / 640.0`).
//! `Native (1:1)` disables scaling for raw physical pixel space.

use crate::geometry::Size;

pub const BASE_FONT_PX: f32 = 14.0;
pub const BASE_TOPBAR_WIDE_PX: f32 = 30.0;
pub const BASE_TOPBAR_COMPACT_PX: f32 = 34.0;
pub const BASE_TITLEBAR_PX: f32 = 40.0;
pub const BASE_DOCK_ICON_COMPACT_PX: f32 = 46.0;
pub const BASE_DOCK_ICON_WIDE_PX: f32 = 56.0;
pub const BASE_TERM_FONT_PX: f32 = 13.0;
pub const BASE_DESKTOP_ICON_PX: f32 = 50.0;

/// Calculated pixel metrics for a given preset's logical resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayMetrics {
    pub ui_scale: f32,
    pub font_px: u16,
    pub topbar_wide_px: u16,
    pub topbar_compact_px: u16,
    pub titlebar_px: u16,
    pub dock_icon_compact_px: u16,
    pub dock_icon_wide_px: u16,
    pub term_font_px: u16,
    pub desktop_icon_px: u16,
}

/// Persisted display preset IDs stored in `appearance.toml` (`resolution_preset`).
///
/// ID `0` remains the default (`Standard 1080p` using the calculated `640` look),
/// ID `1` keeps `540p` as-is, and IDs `2..=10` cover `720p` through `4K` plus `Native`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DisplayPreset {
    Compact540,
    Baseline640,
    Hd720,
    HdPlus900,
    #[default]
    Standard1080,
    Res15K,
    Res2K,
    Res25K,
    Res3K,
    Res4K,
    Native,
}

impl DisplayPreset {
    pub const MAX_ID: u8 = 10;

    /// Ordered display list for the Settings `Display` page.
    pub const ALL: [Self; 11] = [
        Self::Compact540,
        Self::Baseline640,
        Self::Hd720,
        Self::HdPlus900,
        Self::Standard1080,
        Self::Res15K,
        Self::Res2K,
        Self::Res25K,
        Self::Res3K,
        Self::Res4K,
        Self::Native,
    ];

    pub const fn id(self) -> u8 {
        match self {
            Self::Standard1080 => 0,
            Self::Compact540 => 1,
            Self::Hd720 => 2,
            Self::HdPlus900 => 3,
            Self::Native => 4,
            Self::Baseline640 => 5,
            Self::Res15K => 6,
            Self::Res2K => 7,
            Self::Res25K => 8,
            Self::Res3K => 9,
            Self::Res4K => 10,
        }
    }

    pub const fn from_id(id: u8) -> Self {
        match id {
            1 => Self::Compact540,
            2 => Self::Hd720,
            3 => Self::HdPlus900,
            4 => Self::Native,
            5 => Self::Baseline640,
            6 => Self::Res15K,
            7 => Self::Res2K,
            8 => Self::Res25K,
            9 => Self::Res3K,
            10 => Self::Res4K,
            _ => Self::Standard1080,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact540 => "Compact (540p)",
            Self::Baseline640 => "640p (Baseline)",
            Self::Hd720 => "HD (720p)",
            Self::HdPlus900 => "HD+ (900p)",
            Self::Standard1080 => "Standard (1080p)",
            Self::Res15K => "1.5K (1200p)",
            Self::Res2K => "2K / QHD (1440p)",
            Self::Res25K => "2.5K (1600p)",
            Self::Res3K => "3K (1800p)",
            Self::Res4K => "4K / UHD (2160p)",
            Self::Native => "Native (1:1)",
        }
    }

    /// Target short-edge pixel class (`0` = unscaled physical display).
    pub const fn target_short_edge(self) -> u32 {
        match self {
            Self::Compact540 => 540,
            Self::Baseline640 => 640,
            Self::Hd720 => 720,
            Self::HdPlus900 => 900,
            Self::Standard1080 => 1080,
            Self::Res15K => 1200,
            Self::Res2K => 1440,
            Self::Res25K => 1600,
            Self::Res3K => 1800,
            Self::Res4K => 2160,
            Self::Native => 0,
        }
    }

    /// Visual logical short edge presented to `dl-shell` and Wayland clients.
    ///
    /// - `Compact540` stays at `540` (exact original style).
    /// - `Baseline640` through `Res4K` standardize on `640` so a `1080p`, `1.5K`,
    ///   `2K`, `2.5K`, `3K`, or `4K` display renders at the crisp `640` proportion.
    /// - `Native` returns `0` (raw physical `1:1`).
    pub const fn logical_short_edge(self) -> u32 {
        match self {
            Self::Compact540 => 540,
            Self::Native => 0,
            Self::Baseline640
            | Self::Hd720
            | Self::HdPlus900
            | Self::Standard1080
            | Self::Res15K
            | Self::Res2K
            | Self::Res25K
            | Self::Res3K
            | Self::Res4K => 640,
        }
    }

    /// UI scale factor needed so `target_short_edge` displays at the `640` visual size.
    /// `Compact540` and `Native` remain `1.0`.
    pub fn ui_scale(self) -> f32 {
        match self {
            Self::Compact540 | Self::Native => 1.0,
            _ => self.target_short_edge() as f32 / 640.0,
        }
    }

    /// Calculated font, icon, and chrome pixel sizes at `target_short_edge`.
    pub fn metrics(self) -> DisplayMetrics {
        let s = self.ui_scale();
        DisplayMetrics {
            ui_scale: s,
            font_px: (BASE_FONT_PX * s).round() as u16,
            topbar_wide_px: (BASE_TOPBAR_WIDE_PX * s).round() as u16,
            topbar_compact_px: (BASE_TOPBAR_COMPACT_PX * s).round() as u16,
            titlebar_px: (BASE_TITLEBAR_PX * s).round() as u16,
            dock_icon_compact_px: (BASE_DOCK_ICON_COMPACT_PX * s).round() as u16,
            dock_icon_wide_px: (BASE_DOCK_ICON_WIDE_PX * s).round() as u16,
            term_font_px: (BASE_TERM_FONT_PX * s).round() as u16,
            desktop_icon_px: (BASE_DESKTOP_ICON_PX * s).round() as u16,
        }
    }

    /// Concise subtitle for the Settings `Display` page showing exact calculated metrics.
    pub fn summary(self) -> String {
        if self == Self::Native {
            return "Physical 1:1 pixels · Maximum workspace room".into();
        }
        let m = self.metrics();
        let pct = (m.ui_scale * 100.0).round() as u32;
        if self == Self::Compact540 {
            format!("540p · {pct}% · Font {}px · Icon {}px (original style)", m.font_px, m.dock_icon_compact_px)
        } else if self == Self::Baseline640 {
            format!("640p · {pct}% · Font {}px · Icon {}px (reference)", m.font_px, m.dock_icon_compact_px)
        } else {
            format!(
                "{}p · {pct}% (640 look) · Font {}px · Icon {}px",
                self.target_short_edge(),
                m.font_px,
                m.dock_icon_compact_px
            )
        }
    }

    /// Computes `(logical_size, scale_120)` for a physical display of `(phys_w, phys_h)`.
    ///
    /// Preserves exact aspect ratio across portrait, landscape, `16:9`, `20:9`, `4:3`, etc.
    pub fn output_geometry(self, phys_w: u32, phys_h: u32) -> (Size, u32) {
        let w = phys_w.max(320);
        let h = phys_h.max(240);
        let target = self.logical_short_edge();
        let scale_f = if target == 0 {
            1.0
        } else {
            let short_px = w.min(h).max(320) as f32;
            (short_px / target as f32).clamp(0.75, 4.0)
        };
        let scale_120 = (scale_f * 120.0).round().max(90.0) as u32;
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
    fn standard_1080p_matches_640_look_with_scaled_metrics() {
        let p540 = DisplayPreset::Compact540;
        assert_eq!(p540.logical_short_edge(), 540);
        assert_eq!(p540.ui_scale(), 1.0);
        assert_eq!(p540.metrics().font_px, 14);
        assert_eq!(p540.metrics().dock_icon_compact_px, 46);

        let p1080 = DisplayPreset::Standard1080;
        assert_eq!(p1080.id(), 0);
        assert!((p1080.ui_scale() - 1.6875).abs() < 0.0001);
        let m = p1080.metrics();
        assert_eq!(m.font_px, 24);
        assert_eq!(m.topbar_compact_px, 57);
        assert_eq!(m.titlebar_px, 68);
        assert_eq!(m.dock_icon_compact_px, 78);
        assert_eq!(m.term_font_px, 22);

        let (sz, sc120) = p1080.output_geometry(1080, 2376);
        assert_eq!(sz.width, 638); // 1080 / (203 / 120) = 638.42
        assert!((sc120 as f32 / 120.0 - 1.6875).abs() < 0.01);
    }

    #[test]
    fn high_density_presets_round_trip_and_preserve_640_proportion() {
        for preset in DisplayPreset::ALL {
            assert_eq!(DisplayPreset::from_id(preset.id()), preset);
        }
        assert_eq!(DisplayPreset::Res15K.target_short_edge(), 1200);
        assert_eq!(DisplayPreset::Res2K.target_short_edge(), 1440);
        assert_eq!(DisplayPreset::Res25K.target_short_edge(), 1600);
        assert_eq!(DisplayPreset::Res3K.target_short_edge(), 1800);
        assert_eq!(DisplayPreset::Res4K.target_short_edge(), 2160);

        let (sz4k, sc4k) = DisplayPreset::Res4K.output_geometry(3840, 2160);
        assert_eq!(sz4k.height, 640);
        assert_eq!(sc4k, 405); // 3.375x = 2160 / 640
        assert_eq!(DisplayPreset::Res4K.metrics().font_px, 47);

        let (sz_nat, sc_nat) = DisplayPreset::Native.output_geometry(1440, 3168);
        assert_eq!(sz_nat, Size::new(1440, 3168));
        assert_eq!(sc_nat, 120);
    }
}
