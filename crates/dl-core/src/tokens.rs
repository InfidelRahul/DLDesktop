//! Low-level color/theme primitives retained for `dl-graphics` and host
//! adapter compatibility (including `DroidLinux`).
//!
//! Canonical application-facing design tokens, semantic colors, typography,
//! spacing, motion, density, material roles, and component recipes are owned
//! by the `dl-design` crate (`crates/dl-design/`). New UI code must consume
//! `dl_design` / `dl_kit::sdk` rather than adding visual styling here.

use crate::capabilities::PlatformCapabilities;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    pub const fn with_alpha(self, a: u8) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    /// Relative perceived luminance (0.0–1.0) using Rec. 709 coefficients.
    pub fn luminance(self) -> f32 {
        (0.2126 * self.r as f32 + 0.7152 * self.g as f32 + 0.0722 * self.b as f32) / 255.0
    }

    /// High-contrast foreground (`#1D1D1F` on bright accents > 0.62 luminance, else white).
    pub fn on_color(self) -> Self {
        if self.luminance() > 0.62 {
            Self::rgb(0x1D, 0x1D, 0x1F)
        } else {
            Self::rgb(255, 255, 255)
        }
    }

    /// Adjust brightness proportionally (−18% light / +25% dark for `accent_ink`).
    pub fn scale_brightness(self, factor: f32) -> Self {
        let ch = |v: u8| ((v as f32 * factor).round().clamp(0.0, 255.0)) as u8;
        Self::rgba(ch(self.r), ch(self.g), ch(self.b), self.a)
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

    /// Exact spec system palette (`#0A84FF` default + 7 alternates).
    pub const fn color(self, _mode: ThemeMode) -> ColorRgba {
        match self {
            Self::Blue => ColorRgba::rgb(0x0A, 0x84, 0xFF),
            Self::Purple => ColorRgba::rgb(0xAF, 0x52, 0xDE),
            Self::Pink => ColorRgba::rgb(0xFF, 0x2D, 0x92),
            Self::Coral => ColorRgba::rgb(0xFF, 0x45, 0x3A),
            Self::Orange => ColorRgba::rgb(0xFF, 0x9F, 0x0A),
            Self::Amber => ColorRgba::rgb(0xFF, 0xD6, 0x0A),
            Self::Green => ColorRgba::rgb(0x30, 0xD1, 0x58),
            Self::Teal => ColorRgba::rgb(0x40, 0xC8, 0xE0),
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
        Self {
            quality,
            reduced_motion,
            high_contrast,
        }
    }
}

#[deprecated(
    since = "0.2.0",
    note = "Use dl_design::ResolvedTheme (via dl_kit::sdk) instead. Retained solely for sibling DroidLinux compatibility."
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignTokens {
    pub mode: ThemeMode,
    pub background: ColorRgba,
    pub surface: ColorRgba,
    pub sidebar: ColorRgba,
    pub surface_translucent: ColorRgba,
    pub surface_elevated: ColorRgba,
    pub card: ColorRgba,
    pub dock: ColorRgba,
    pub text_primary: ColorRgba,
    pub text_secondary: ColorRgba,
    pub text_tertiary: ColorRgba,
    pub accent: ColorRgba,
    pub accent_soft: ColorRgba,
    pub accent_ink: ColorRgba,
    pub on_accent: ColorRgba,
    pub success: ColorRgba,
    pub warning: ColorRgba,
    pub danger: ColorRgba,
    pub info: ColorRgba,
    pub border_subtle: ColorRgba,
    pub border_strong: ColorRgba,
    pub hover: ColorRgba,
    pub scrim: ColorRgba,
    pub radius_window: u16,
    pub radius_panel: u16,
    pub radius_dock: u16,
    pub radius_menu: u16,
    pub radius_card: u16,
    pub radius_button: u16,
    pub radius_pill: u16,
    pub radius_input: u16,
    pub spacing_base: u16,
    pub titlebar_height_pointer: u16,
    pub titlebar_height_touch: u16,
    pub resize_handle_touch: u16,
    pub motion_standard_ms: u16,
}

#[allow(deprecated)]
impl DesignTokens {
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                mode,
                background: ColorRgba::rgb(19, 21, 29),
                surface: ColorRgba::rgba(27, 29, 38, 224),
                sidebar: ColorRgba::rgba(19, 21, 29, 214),
                surface_translucent: ColorRgba::rgba(26, 28, 37, 229),
                surface_elevated: ColorRgba::rgba(26, 28, 37, 236),
                card: ColorRgba::rgba(255, 255, 255, 18),
                dock: ColorRgba::rgba(30, 32, 44, 133),
                text_primary: ColorRgba::rgb(0xF2, 0xF3, 0xF7),
                text_secondary: ColorRgba::rgb(0xB7, 0xBB, 0xC6),
                text_tertiary: ColorRgba::rgb(0x7D, 0x82, 0x8E),
                accent: ColorRgba::rgb(0x0A, 0x84, 0xFF),
                accent_soft: ColorRgba::rgba(0x0A, 0x84, 0xFF, 41),
                accent_ink: ColorRgba::rgb(0x45, 0xA4, 0xFF),
                on_accent: ColorRgba::rgb(255, 255, 255),
                success: ColorRgba::rgb(0x30, 0xD1, 0x58),
                warning: ColorRgba::rgb(0xFF, 0xD6, 0x0A),
                danger: ColorRgba::rgb(0xFF, 0x45, 0x3A),
                info: ColorRgba::rgb(0x64, 0xD2, 0xFF),
                border_subtle: ColorRgba::rgba(255, 255, 255, 28),
                border_strong: ColorRgba::rgba(255, 255, 255, 51),
                hover: ColorRgba::rgba(255, 255, 255, 20),
                scrim: ColorRgba::rgba(0, 0, 0, 140),
                radius_window: 14,
                radius_panel: 19,
                radius_dock: 22,
                radius_menu: 11,
                radius_card: 13,
                radius_button: 9,
                radius_pill: 20,
                radius_input: 9,
                spacing_base: 4,
                titlebar_height_pointer: 40,
                titlebar_height_touch: 40,
                resize_handle_touch: 24,
                motion_standard_ms: 220,
            },
            ThemeMode::Light => Self {
                mode,
                background: ColorRgba::rgb(238, 240, 247),
                surface: ColorRgba::rgba(245, 246, 251, 224),
                sidebar: ColorRgba::rgba(238, 240, 247, 209),
                surface_translucent: ColorRgba::rgba(250, 250, 253, 219),
                surface_elevated: ColorRgba::rgba(250, 250, 253, 236),
                card: ColorRgba::rgba(255, 255, 255, 153),
                dock: ColorRgba::rgba(242, 244, 250, 128),
                text_primary: ColorRgba::rgb(0x1D, 0x1D, 0x1F),
                text_secondary: ColorRgba::rgb(0x5C, 0x60, 0x66),
                text_tertiary: ColorRgba::rgb(0x9A, 0xA0, 0xA8),
                accent: ColorRgba::rgb(0x0A, 0x84, 0xFF),
                accent_soft: ColorRgba::rgba(0x0A, 0x84, 0xFF, 41),
                accent_ink: ColorRgba::rgb(0x08, 0x6C, 0xD1),
                on_accent: ColorRgba::rgb(255, 255, 255),
                success: ColorRgba::rgb(0x30, 0xD1, 0x58),
                warning: ColorRgba::rgb(0xFF, 0xD6, 0x0A),
                danger: ColorRgba::rgb(0xFF, 0x45, 0x3A),
                info: ColorRgba::rgb(0x64, 0xD2, 0xFF),
                border_subtle: ColorRgba::rgba(18, 22, 40, 28),
                border_strong: ColorRgba::rgba(18, 22, 40, 46),
                hover: ColorRgba::rgba(18, 22, 40, 15),
                scrim: ColorRgba::rgba(12, 14, 26, 97),
                radius_window: 14,
                radius_panel: 19,
                radius_dock: 22,
                radius_menu: 11,
                radius_card: 13,
                radius_button: 9,
                radius_pill: 20,
                radius_input: 9,
                spacing_base: 4,
                titlebar_height_pointer: 40,
                titlebar_height_touch: 40,
                resize_handle_touch: 24,
                motion_standard_ms: 220,
            },
        }
    }

    pub fn with_accent(mut self, accent: AccentColor) -> Self {
        let base = accent.color(self.mode);
        self.accent = base;
        self.accent_soft = base.with_alpha(41);
        self.accent_ink = match self.mode {
            ThemeMode::Light => base.scale_brightness(0.82),
            ThemeMode::Dark => base.scale_brightness(1.25),
        };
        self.on_accent = base.on_color();
        self
    }

    pub const fn motion_duration_ms(self, policy: MaterialPolicy) -> u16 {
        if policy.reduced_motion {
            60
        } else {
            self.motion_standard_ms
        }
    }

    // Semantic color accessors complementing the core token fields without
    // breaking struct layout compatibility.

    /// Primary interactive tint (alias of `accent`).
    pub const fn primary(self) -> ColorRgba {
        self.accent
    }

    /// Secondary neutral interactive surface tint.
    pub const fn secondary(self) -> ColorRgba {
        match self.mode {
            ThemeMode::Dark => ColorRgba::rgba(255, 255, 255, 28),
            ThemeMode::Light => ColorRgba::rgba(18, 22, 40, 20),
        }
    }

    /// Grouped container background (cards, grouped rows, tool strips).
    pub const fn container(self) -> ColorRgba {
        self.card
    }

    /// Standard component border stroke.
    pub const fn border(self) -> ColorRgba {
        self.border_subtle
    }

    /// Hairline divider / separator stroke.
    pub const fn separator(self) -> ColorRgba {
        match self.mode {
            ThemeMode::Dark => ColorRgba::rgba(255, 255, 255, 22),
            ThemeMode::Light => ColorRgba::rgba(18, 22, 40, 22),
        }
    }

    /// Muted foreground/label tint for disabled controls.
    pub const fn disabled(self) -> ColorRgba {
        match self.mode {
            ThemeMode::Dark => ColorRgba::rgba(0xB7, 0xBB, 0xC6, 108),
            ThemeMode::Light => ColorRgba::rgba(0x5C, 0x60, 0x66, 108),
        }
    }

    /// Focus ring and keyboard-navigation highlight color.
    pub const fn focus(self) -> ColorRgba {
        self.accent.with_alpha(220)
    }

    /// Selected row, text selection, or active range fill.
    pub const fn selection(self) -> ColorRgba {
        self.accent.with_alpha(64)
    }

    /// Destructive/error semantic color (alias of `danger`).
    pub const fn error(self) -> ColorRgba {
        self.danger
    }

    /// Informational semantic color (alias of `info`).
    pub const fn information(self) -> ColorRgba {
        self.info
    }

    /// Translucent overlay surface tint used above main workspace content.
    pub const fn overlay(self) -> ColorRgba {
        match self.mode {
            ThemeMode::Dark => ColorRgba::rgba(16, 18, 26, 204),
            ThemeMode::Light => ColorRgba::rgba(252, 252, 255, 224),
        }
    }

    /// Returns a high-contrast variant with crisper borders, stronger text
    /// separation, and opaque surfaces for accessibility compliance.
    pub const fn high_contrast(mut self) -> Self {
        match self.mode {
            ThemeMode::Dark => {
                self.background = ColorRgba::rgb(12, 13, 18);
                self.surface = ColorRgba::rgb(20, 22, 30);
                self.sidebar = ColorRgba::rgb(16, 18, 24);
                self.surface_translucent = ColorRgba::rgb(20, 22, 30);
                self.surface_elevated = ColorRgba::rgb(28, 30, 40);
                self.card = ColorRgba::rgb(30, 33, 44);
                self.dock = ColorRgba::rgb(22, 24, 34);
                self.text_primary = ColorRgba::rgb(255, 255, 255);
                self.text_secondary = ColorRgba::rgb(224, 228, 238);
                self.text_tertiary = ColorRgba::rgb(184, 190, 206);
                self.border_subtle = ColorRgba::rgba(255, 255, 255, 118);
                self.border_strong = ColorRgba::rgba(255, 255, 255, 190);
            }
            ThemeMode::Light => {
                self.background = ColorRgba::rgb(250, 251, 254);
                self.surface = ColorRgba::rgb(255, 255, 255);
                self.sidebar = ColorRgba::rgb(240, 242, 248);
                self.surface_translucent = ColorRgba::rgb(255, 255, 255);
                self.surface_elevated = ColorRgba::rgb(255, 255, 255);
                self.card = ColorRgba::rgb(244, 246, 252);
                self.dock = ColorRgba::rgb(242, 244, 250);
                self.text_primary = ColorRgba::rgb(10, 12, 16);
                self.text_secondary = ColorRgba::rgb(42, 46, 56);
                self.text_tertiary = ColorRgba::rgb(78, 84, 98);
                self.border_subtle = ColorRgba::rgba(14, 18, 32, 118);
                self.border_strong = ColorRgba::rgba(14, 18, 32, 192);
            }
        }
        self
    }
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[allow(deprecated)]
    #[test]
    fn semantic_accessors_and_high_contrast_work_in_both_modes() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let t = DesignTokens::for_mode(mode).with_accent(AccentColor::Purple);
            assert_eq!(t.primary(), t.accent);
            assert_eq!(t.error(), t.danger);
            assert_eq!(t.information(), t.info);
            assert_eq!(t.container(), t.card);
            assert_eq!(t.border(), t.border_subtle);
            assert_eq!(t.focus().r, AccentColor::Purple.color(mode).r);
            assert_eq!(t.selection().a, 64);
            assert!(t.disabled().a < t.text_primary.a);
            assert!(t.overlay().a > 0 && t.separator().a > 0 && t.secondary().a > 0);
            let hc = t.high_contrast();
            assert_eq!(hc.surface.a, 255);
            assert!(hc.border_strong.a > t.border_strong.a);
        }
    }
}
