// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical spacing, radius, stroke width, icon size, control height,
//! elevation shadow, and Z-layer stacking scales.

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
        control: 10.0,
        menu: 11.0,
        card: 13.0,
        window: 14.0,
        panel: 19.0,
        dock: 22.0,
        pill: 999.0,
    };
}

/// Standardized stroke / border widths (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderWidthScale {
    pub none: f32,
    pub hairline: f32,
    pub thin: f32,
    pub medium: f32,
    pub focus_ring: f32,
}

impl BorderWidthScale {
    pub const DEFAULT: Self = Self {
        none: 0.0,
        hairline: 0.75,
        thin: 1.0,
        medium: 1.5,
        focus_ring: 2.0,
    };
}

/// Optical icon size ladder (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconSizeScale {
    pub xs: u32,
    pub sm: u32,
    pub md: u32,
    pub lg: u32,
    pub xl: u32,
    pub app_dock: u32,
    pub app_launcher: u32,
}

impl IconSizeScale {
    pub const DEFAULT: Self = Self {
        xs: 12,
        sm: 16,
        md: 20,
        lg: 24,
        xl: 32,
        app_dock: 44,
        app_launcher: 56,
    };
}

/// Standardized control heights and touch target minima (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlHeightScale {
    pub compact: u32,
    pub regular: u32,
    pub comfortable: u32,
    pub large: u32,
    pub touch_min: u32,
    pub touch_recommended: u32,
}

impl ControlHeightScale {
    pub const DEFAULT: Self = Self {
        compact: 28,
        regular: 36,
        comfortable: 42,
        large: 48,
        touch_min: 44,
        touch_recommended: 48,
    };
}

/// Standardized Z-layer stacking order for desktop & app overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZLayerTokens;

impl ZLayerTokens {
    pub const WALLPAPER: i32 = 0;
    pub const DESKTOP_CONTENT: i32 = 10;
    pub const WINDOW: i32 = 20;
    pub const WINDOW_ACTIVE: i32 = 30;
    pub const TOP_BAR: i32 = 40;
    pub const DOCK: i32 = 50;
    pub const POPOVER: i32 = 60;
    pub const MENU: i32 = 70;
    pub const MODAL: i32 = 80;
    pub const NOTIFICATION: i32 = 90;
    pub const TOOLTIP: i32 = 100;
    pub const OSD: i32 = 110;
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
