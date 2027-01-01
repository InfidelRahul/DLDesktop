// SPDX-License-Identifier: MIT OR Apache-2.0
//! Primitive color palette — raw swatch values kept strictly separate from
//! semantic design tokens. Application and component code should consume
//! `SemanticColors` (via `ResolvedTheme`), never primitive palette constants.

use dl_core::{AccentColor, ColorRgba, ThemeMode};

use crate::colour_system::DlPaletteV1;

/// HLG material/surface neutrals (owned by **Horizon Luminous Glass**, NOT part
/// of the frozen eight-colour DL Palette v1.0 identities).
pub struct NeutralPalette;

impl NeutralPalette {
    pub const OBSIDIAN_950: ColorRgba = ColorRgba::rgb(12, 13, 18);
    pub const OBSIDIAN_900: ColorRgba = ColorRgba::rgb(19, 21, 29);
    pub const SLATE_850: ColorRgba = ColorRgba::rgb(26, 28, 37);
    pub const SLATE_800: ColorRgba = ColorRgba::rgb(30, 33, 44);
    pub const SLATE_700: ColorRgba = ColorRgba::rgb(68, 76, 94);
    pub const SLATE_500: ColorRgba = ColorRgba::rgb(125, 130, 142);
    pub const SLATE_400: ColorRgba = ColorRgba::rgb(154, 160, 168);
    pub const SLATE_300: ColorRgba = ColorRgba::rgb(183, 187, 198);
    pub const SLATE_200: ColorRgba = ColorRgba::rgb(202, 210, 226);
    pub const CLOUD_150: ColorRgba = ColorRgba::rgb(238, 240, 247);
    pub const CLOUD_100: ColorRgba = ColorRgba::rgb(245, 246, 251);
    pub const CLOUD_50: ColorRgba = ColorRgba::rgb(250, 250, 253);
    pub const WHITE: ColorRgba = ColorRgba::rgb(255, 255, 255);
    pub const BLACK: ColorRgba = ColorRgba::rgb(0, 0, 0);
    pub const INK_950: ColorRgba = ColorRgba::rgb(10, 12, 16);
    pub const INK_900: ColorRgba = ColorRgba::rgb(29, 29, 31);
    pub const INK_700: ColorRgba = ColorRgba::rgb(42, 46, 56);
    pub const INK_600: ColorRgba = ColorRgba::rgb(78, 84, 98);
    pub const INK_500: ColorRgba = ColorRgba::rgb(92, 96, 102);
    pub const SCRIM_DARK: ColorRgba = ColorRgba::rgba(0, 0, 0, 140);
    pub const SCRIM_LIGHT: ColorRgba = ColorRgba::rgba(12, 14, 26, 97);
}

/// Canonical `(top, bottom, foreground)` gradient swatches for shell icon tiles.
pub struct IconTilePalette;

impl IconTilePalette {
    pub const SYSTEM_BADGE: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(0x3B, 0x9E, 0xFF),
        ColorRgba::rgb(0x0A, 0x84, 0xFF),
        NeutralPalette::WHITE,
    );
    pub const LAUNCHER_ACTIVE: ColorRgba = ColorRgba::rgb(0x40, 0x9C, 0xFF);
    pub const LAUNCHER: (ColorRgba, ColorRgba) = (
        ColorRgba::rgb(0x52, 0x7A, 0xE8),
        ColorRgba::rgb(0x36, 0x4E, 0xC2),
    );
    pub const OVERVIEW: (ColorRgba, ColorRgba) = (
        ColorRgba::rgb(0x50, 0x62, 0x82),
        ColorRgba::rgb(0x2E, 0x3A, 0x54),
    );
    pub const FILES: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(86, 178, 255),
        ColorRgba::rgb(24, 108, 232),
        NeutralPalette::WHITE,
    );
    pub const TERMINAL: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(46, 56, 76),
        ColorRgba::rgb(18, 24, 36),
        ColorRgba::rgb(98, 236, 168),
    );
    pub const SETTINGS: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(138, 152, 174),
        ColorRgba::rgb(72, 82, 102),
        NeutralPalette::WHITE,
    );
    pub const MONITOR: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(44, 212, 184),
        ColorRgba::rgb(12, 146, 134),
        NeutralPalette::WHITE,
    );
    pub const BROWSER: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(64, 196, 255),
        ColorRgba::rgb(38, 110, 240),
        NeutralPalette::WHITE,
    );
    pub const EDITOR: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(255, 204, 72),
        ColorRgba::rgb(232, 148, 22),
        NeutralPalette::WHITE,
    );
    pub const IMAGES: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(255, 118, 148),
        ColorRgba::rgb(212, 62, 128),
        NeutralPalette::WHITE,
    );
    pub const AUDIO: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(255, 92, 112),
        ColorRgba::rgb(220, 42, 76),
        NeutralPalette::WHITE,
    );
    pub const VIDEO: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(164, 108, 255),
        ColorRgba::rgb(104, 52, 224),
        NeutralPalette::WHITE,
    );
    pub const DEFAULT_APP: (ColorRgba, ColorRgba, ColorRgba) = (
        ColorRgba::rgb(138, 112, 232),
        ColorRgba::rgb(82, 58, 192),
        NeutralPalette::WHITE,
    );
}

/// Core semantic status hues derived strictly from DLDesign Colour System v1.0.
pub struct StatusPalette;

impl StatusPalette {
    pub const SUCCESS: ColorRgba = DlPaletteV1::GREEN;
    pub const WARNING: ColorRgba = DlPaletteV1::YELLOW;
    pub const ERROR: ColorRgba = DlPaletteV1::RED;
    pub const INFO: ColorRgba = DlPaletteV1::CYAN;
}

/// Canonical optical glass tokens for Horizon Luminous Glass (HLG).
pub struct HlgOpticalTokens;

impl HlgOpticalTokens {
    pub const DEFAULT_BLUR_PCT: u8 = dl_graphics::HLG_DEFAULT_BLUR_PCT;
    pub const DEFAULT_OPACITY_PCT: u8 = dl_graphics::HLG_DEFAULT_OPACITY_PCT;
    pub const EDGE_TINT_INTENSITY: f32 = dl_graphics::HLG_EDGE_TINT_INTENSITY;
    /// Nearly colourless optical glass with whisper-cool ice-blue lens tint.
    pub const OPTICAL_ICE_TINT: ColorRgba = ColorRgba::rgb(232, 241, 250);
    /// Soft luminous outer halo tint for polished crystal edges.
    pub const LUMINOUS_HALO: ColorRgba = ColorRgba::rgb(238, 245, 254);
    /// Neutral-white permanent crystal hairline base color.
    pub const CRYSTAL_EDGE_WHITE: ColorRgba = ColorRgba::rgb(252, 254, 255);
}

/// Maps legacy `dl_core::AccentColor` choices strictly onto the frozen eight-colour
/// DLDesign Colour System v1.0 palette identities (same hex in Light and Dark modes).
pub const fn accent_swatch(accent: AccentColor, _mode: ThemeMode) -> ColorRgba {
    match accent {
        AccentColor::Blue => DlPaletteV1::BLUE,
        AccentColor::Purple => DlPaletteV1::PURPLE,
        AccentColor::Pink | AccentColor::Coral => DlPaletteV1::RED,
        AccentColor::Orange | AccentColor::Amber => DlPaletteV1::YELLOW,
        AccentColor::Green => DlPaletteV1::GREEN,
        AccentColor::Teal => DlPaletteV1::CYAN,
    }
}
