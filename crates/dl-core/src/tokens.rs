//! Shared Golden Gate-inspired original design tokens and material policy.
//!
//! All shell surfaces and built-in `dl` apps share these tokens so light/dark,
//! high-contrast, reduced-motion, and blur-fallback states behave consistently.

use crate::capabilities::PlatformCapabilities;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AccentColor {
    #[default]
    Blue,
    Purple,
    Pink,
    Coral,
    Orange,
    Amber,
    Green,
    Teal,
}

impl AccentColor {
    pub const ALL: [Self; 8] = [
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Coral,
        Self::Orange,
        Self::Amber,
        Self::Green,
        Self::Teal,
    ];

    pub const fn id(self) -> u8 {
        match self {
            Self::Blue => 0,
            Self::Purple => 1,
            Self::Pink => 2,
            Self::Coral => 3,
            Self::Orange => 4,
            Self::Amber => 5,
            Self::Green => 6,
            Self::Teal => 7,
        }
    }

    pub const fn from_id(id: u8) -> Self {
        match id {
            1 => Self::Purple,
            2 => Self::Pink,
            3 => Self::Coral,
            4 => Self::Orange,
            5 => Self::Amber,
            6 => Self::Green,
            7 => Self::Teal,
            _ => Self::Blue,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Coral => "coral",
            Self::Orange => "orange",
            Self::Amber => "amber",
            Self::Green => "green",
            Self::Teal => "teal",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "purple" => Self::Purple,
            "pink" => Self::Pink,
            "coral" | "red" => Self::Coral,
            "orange" => Self::Orange,
            "amber" | "yellow" => Self::Amber,
            "green" => Self::Green,
            "teal" | "cyan" => Self::Teal,
            _ => Self::Blue,
        }
    }

    pub const fn color(self, mode: ThemeMode) -> ColorRgba {
        match (self, mode) {
            (Self::Blue, ThemeMode::Dark) => ColorRgba::rgb(68, 148, 255),
            (Self::Blue, ThemeMode::Light) => ColorRgba::rgb(24, 114, 240),
            (Self::Purple, _) => ColorRgba::rgb(148, 92, 242),
            (Self::Pink, _) => ColorRgba::rgb(236, 86, 148),
            (Self::Coral, _) => ColorRgba::rgb(244, 92, 84),
            (Self::Orange, _) => ColorRgba::rgb(248, 142, 48),
            (Self::Amber, _) => ColorRgba::rgb(238, 184, 38),
            (Self::Green, _) => ColorRgba::rgb(52, 198, 108),
            (Self::Teal, _) => ColorRgba::rgb(26, 182, 188),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UiStyle {
    /// Clean desktop surface without wallpaper shortcut icons.
    #[default]
    Desktop,
    /// Tablet-style scrollable grid of all installed apps over the workspace.
    Mobile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialQuality {
    /// Full translucent blur when GPU capability and thermal budget allow.
    GlassBlur,
    /// Semi-opaque tinted surface when blur is unavailable or disabled.
    TranslucentFlat,
    /// High-contrast solid surface for software renderers or accessibility.
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialPolicy {
    pub quality: MaterialQuality,
    pub reduced_motion: bool,
    pub high_contrast: bool,
}

impl MaterialPolicy {
    pub fn resolve(caps: PlatformCapabilities, reduced_motion: bool, high_contrast: bool) -> Self {
        let quality = if high_contrast || !caps.graphics.hardware_acceleration {
            MaterialQuality::Solid
        } else if caps.supports_translucent_blur() {
            MaterialQuality::GlassBlur
        } else {
            MaterialQuality::TranslucentFlat
        };
        Self { quality, reduced_motion, high_contrast }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignTokens {
    pub mode: ThemeMode,
    pub background: ColorRgba,
    pub surface: ColorRgba,
    pub surface_translucent: ColorRgba,
    pub surface_elevated: ColorRgba,
    pub text_primary: ColorRgba,
    pub text_secondary: ColorRgba,
    pub accent: ColorRgba,
    pub border_subtle: ColorRgba,
    pub radius_window: u16,
    pub radius_panel: u16,
    pub spacing_base: u16,
    pub titlebar_height_pointer: u16,
    pub titlebar_height_touch: u16,
    pub resize_handle_touch: u16,
    pub motion_standard_ms: u16,
}

impl DesignTokens {
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                mode,
                background: ColorRgba::rgb(18, 22, 30),
                surface: ColorRgba::rgb(30, 34, 42),
                surface_translucent: ColorRgba::rgba(32, 36, 46, 204),
                surface_elevated: ColorRgba::rgba(42, 47, 58, 232),
                text_primary: ColorRgba::rgb(242, 244, 248),
                text_secondary: ColorRgba::rgb(174, 182, 196),
                accent: ColorRgba::rgb(82, 156, 255),
                border_subtle: ColorRgba::rgba(255, 255, 255, 28),
                radius_window: 14,
                radius_panel: 18,
                spacing_base: 8,
                titlebar_height_pointer: 32,
                titlebar_height_touch: 44,
                resize_handle_touch: 24,
                motion_standard_ms: 180,
            },
            ThemeMode::Light => Self {
                mode,
                background: ColorRgba::rgb(232, 237, 245),
                surface: ColorRgba::rgb(250, 251, 253),
                surface_translucent: ColorRgba::rgba(248, 250, 253, 212),
                surface_elevated: ColorRgba::rgba(255, 255, 255, 240),
                text_primary: ColorRgba::rgb(20, 24, 32),
                text_secondary: ColorRgba::rgb(90, 99, 114),
                accent: ColorRgba::rgb(24, 114, 235),
                border_subtle: ColorRgba::rgba(15, 23, 42, 24),
                radius_window: 14,
                radius_panel: 18,
                spacing_base: 8,
                titlebar_height_pointer: 32,
                titlebar_height_touch: 44,
                resize_handle_touch: 24,
                motion_standard_ms: 180,
            },
        }
    }

    pub const fn with_accent(mut self, accent: AccentColor) -> Self {
        self.accent = accent.color(self.mode);
        self
    }

    pub const fn motion_duration_ms(self, policy: MaterialPolicy) -> u16 {
        if policy.reduced_motion {
            0
        } else {
            self.motion_standard_ms
        }
    }
}
