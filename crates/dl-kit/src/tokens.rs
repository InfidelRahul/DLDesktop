// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unified Horizon Glass design tokens: spacing, radii, typography, elevation,
//! motion curves, and WCAG contrast helpers.

use dl_core::ColorRgba;

/// 4px baseline spacing grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpacingScale {
    pub xxs: u32,
    pub xs: u32,
    pub sm: u32,
    pub md: u32,
    pub lg: u32,
    pub xl: u32,
    pub xxl: u32,
}

impl SpacingScale {
    pub const DEFAULT: Self = Self {
        xxs: 2,
        xs: 4,
        sm: 8,
        md: 12,
        lg: 16,
        xl: 24,
        xxl: 32,
    };
}

/// Standardized Horizon Glass corner radii (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiusScale {
    pub xs: f32,
    pub control: f32,
    pub menu: f32,
    pub card: f32,
    pub window: f32,
    pub panel: f32,
    pub dock: f32,
    pub pill: f32,
}

impl RadiusScale {
    pub const DEFAULT: Self = Self {
        xs: 5.0,
        control: 9.0,
        menu: 11.0,
        card: 13.0,
        window: 14.0,
        panel: 19.0,
        dock: 22.0,
        pill: 999.0,
    };
}

/// Scalable typographic ramp (Inter / JetBrains Mono).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    pub caption: f32,
    pub footnote: f32,
    pub body: f32,
    pub title3: f32,
    pub title2: f32,
    pub title1: f32,
    pub display: f32,
}

impl TypeScale {
    pub fn scaled(base_px: f32) -> Self {
        let b = base_px.clamp(11.0, 20.0);
        Self {
            caption: (b - 3.0).max(9.0),
            footnote: (b - 2.0).max(10.0),
            body: b,
            title3: b + 1.5,
            title2: b + 4.0,
            title1: b + 8.0,
            display: b + 20.0,
        }
    }
}

/// Layered elevation shadow tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElevationToken {
    pub blur_px: f32,
    pub offset_y: i32,
    pub alpha: u8,
}

impl ElevationToken {
    pub const NONE: Self = Self {
        blur_px: 0.0,
        offset_y: 0,
        alpha: 0,
    };
    pub const LOW: Self = Self {
        blur_px: 6.0,
        offset_y: 2,
        alpha: 52,
    };
    pub const MEDIUM: Self = Self {
        blur_px: 14.0,
        offset_y: 5,
        alpha: 84,
    };
    pub const HIGH: Self = Self {
        blur_px: 26.0,
        offset_y: 10,
        alpha: 116,
    };
    pub const MODAL: Self = Self {
        blur_px: 38.0,
        offset_y: 14,
        alpha: 148,
    };
}

/// Buoyant, quiet-until-touched motion grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionCurve {
    Linear,
    EaseOut,
    EaseIn,
    SpringSettle,
    ToggleSnap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionSpec {
    pub duration_ms: u32,
    pub curve: MotionCurve,
}

impl MotionSpec {
    pub const WINDOW_OPEN: Self = Self {
        duration_ms: 240,
        curve: MotionCurve::SpringSettle,
    };
    pub const WINDOW_CLOSE: Self = Self {
        duration_ms: 170,
        curve: MotionCurve::EaseIn,
    };
    pub const PANEL_SHOW: Self = Self {
        duration_ms: 220,
        curve: MotionCurve::SpringSettle,
    };
    pub const TOGGLE: Self = Self {
        duration_ms: 200,
        curve: MotionCurve::ToggleSnap,
    };
    pub const HOVER: Self = Self {
        duration_ms: 130,
        curve: MotionCurve::EaseOut,
    };
    pub const TOAST_IN: Self = Self {
        duration_ms: 280,
        curve: MotionCurve::SpringSettle,
    };

    /// Collapses duration to `<= 40ms` when reduced-motion accessibility is enabled.
    pub const fn effective_duration_ms(self, reduce_motion: bool) -> u32 {
        if reduce_motion {
            if self.duration_ms > 40 {
                40
            } else {
                self.duration_ms
            }
        } else {
            self.duration_ms
        }
    }
}

/// WCAG 2.x relative luminance (`0.0..=1.0`).
pub fn relative_luminance(c: ColorRgba) -> f32 {
    fn lin(ch: u8) -> f32 {
        let s = ch as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG 2.x contrast ratio (`1.0..=21.0`).
pub fn wcag_contrast_ratio(fg: ColorRgba, bg: ColorRgba) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn meets_wcag_aa(fg: ColorRgba, bg: ColorRgba, large_text: bool) -> bool {
    let min = if large_text { 3.0 } else { 4.5 };
    wcag_contrast_ratio(fg, bg) >= min
}

/// Ensures glass foreground text remains legible by choosing light/dark ink.
pub fn adaptive_ink(bg: ColorRgba) -> ColorRgba {
    let dark_ink = ColorRgba::rgb(24, 26, 32);
    let light_ink = ColorRgba::rgb(246, 248, 252);
    if wcag_contrast_ratio(light_ink, bg) >= wcag_contrast_ratio(dark_ink, bg) {
        light_ink
    } else {
        dark_ink
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_and_motion_helpers_behave_accurately() {
        let black = ColorRgba::rgb(0, 0, 0);
        let white = ColorRgba::rgb(255, 255, 255);
        assert!(wcag_contrast_ratio(black, white) > 20.9);
        assert!(meets_wcag_aa(black, white, false));
        assert_eq!(
            adaptive_ink(ColorRgba::rgb(240, 242, 246)),
            ColorRgba::rgb(24, 26, 32)
        );
        assert_eq!(
            adaptive_ink(ColorRgba::rgb(20, 22, 30)),
            ColorRgba::rgb(246, 248, 252)
        );
        assert_eq!(MotionSpec::WINDOW_OPEN.effective_duration_ms(false), 240);
        assert_eq!(MotionSpec::WINDOW_OPEN.effective_duration_ms(true), 40);
        assert_eq!(TypeScale::scaled(14.0).body, 14.0);
    }
}
