// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical semantic color tokens resolved for appearance, accent, and
//! accessibility contrast preferences.

use dl_core::{AccentColor, ColorRgba, ThemeMode};

use crate::colour_system::{DlPaletteV1, FocusRingColours};
use crate::palette::{accent_swatch, NeutralPalette, StatusPalette};
use crate::system::adaptive_ink;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextColors {
    pub primary: ColorRgba,
    pub secondary: ColorRgba,
    pub tertiary: ColorRgba,
    /// Foreground ink for icons placed over standard HLG surfaces.
    pub icon: ColorRgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceColors {
    pub canvas: ColorRgba,
    pub card: ColorRgba,
    pub elevated: ColorRgba,
    pub sidebar: ColorRgba,
    pub dock: ColorRgba,
    pub control: ColorRgba,
    pub track_off: ColorRgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorderColors {
    pub subtle: ColorRgba,
    pub strong: ColorRgba,
    pub separator: ColorRgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentColors {
    pub primary: ColorRgba,
    pub soft: ColorRgba,
    pub ink: ColorRgba,
    pub foreground: ColorRgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusColors {
    pub success: ColorRgba,
    pub warning: ColorRgba,
    pub error: ColorRgba,
    pub info: ColorRgba,
    pub on_success: ColorRgba,
    pub on_warning: ColorRgba,
    pub on_error: ColorRgba,
    pub on_info: ColorRgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractionColors {
    pub hover: ColorRgba,
    pub pressed: ColorRgba,
    pub focus: ColorRgba,
    /// High-contrast two-colour focus indicator outer ring (`DL Black`).
    pub focus_outer: ColorRgba,
    /// High-contrast two-colour focus indicator inner ring (`DL White`).
    pub focus_inner: ColorRgba,
    pub selection: ColorRgba,
    pub disabled: ColorRgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayColors {
    pub scrim: ColorRgba,
    pub panel: ColorRgba,
}

/// Complete authoritative set of semantic UI colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticColors {
    pub text: TextColors,
    pub surface: SurfaceColors,
    pub border: BorderColors,
    pub accent: AccentColors,
    pub status: StatusColors,
    pub interaction: InteractionColors,
    pub overlay: OverlayColors,
}

impl SemanticColors {
    pub fn resolve(mode: ThemeMode, accent: AccentColor, high_contrast: bool) -> Self {
        let base_accent = accent_swatch(accent, mode);
        // Link/emphasis ink guarantees AA/AAA normal-text contrast over real HLG
        // translucent surfaces using strictly DL Black (Light) or DL White (Dark).
        let accent_ink = match mode {
            ThemeMode::Light => DlPaletteV1::BLACK,
            ThemeMode::Dark => DlPaletteV1::WHITE,
        };
        let accent_tokens = AccentColors {
            primary: base_accent,
            soft: base_accent.with_alpha(41),
            ink: accent_ink,
            foreground: adaptive_ink(base_accent),
        };
        let status = StatusColors {
            success: StatusPalette::SUCCESS,
            warning: StatusPalette::WARNING,
            error: StatusPalette::ERROR,
            info: StatusPalette::INFO,
            on_success: adaptive_ink(StatusPalette::SUCCESS),
            on_warning: adaptive_ink(StatusPalette::WARNING),
            on_error: adaptive_ink(StatusPalette::ERROR),
            on_info: adaptive_ink(StatusPalette::INFO),
        };
        let interaction = match mode {
            ThemeMode::Dark => InteractionColors {
                hover: DlPaletteV1::WHITE.with_alpha(26),
                pressed: DlPaletteV1::WHITE.with_alpha(42),
                focus: FocusRingColours::V1.inner,
                focus_outer: FocusRingColours::V1.outer,
                focus_inner: FocusRingColours::V1.inner,
                selection: base_accent.with_alpha(64),
                disabled: DlPaletteV1::WHITE.with_alpha(108),
            },
            ThemeMode::Light => InteractionColors {
                hover: ColorRgba::rgba(18, 22, 40, 18),
                pressed: ColorRgba::rgba(18, 22, 40, 32),
                focus: FocusRingColours::V1.outer,
                focus_outer: FocusRingColours::V1.outer,
                focus_inner: FocusRingColours::V1.inner,
                selection: base_accent.with_alpha(64),
                disabled: DlPaletteV1::BLACK.with_alpha(108),
            },
        };

        match (mode, high_contrast) {
            (ThemeMode::Dark, false) => Self {
                text: TextColors {
                    primary: DlPaletteV1::WHITE,
                    secondary: DlPaletteV1::WHITE.with_alpha(204),
                    tertiary: DlPaletteV1::WHITE.with_alpha(178),
                    icon: DlPaletteV1::WHITE,
                },
                surface: SurfaceColors {
                    canvas: NeutralPalette::OBSIDIAN_900,
                    card: NeutralPalette::WHITE.with_alpha(18),
                    elevated: NeutralPalette::SLATE_850.with_alpha(236),
                    sidebar: NeutralPalette::OBSIDIAN_900.with_alpha(214),
                    dock: ColorRgba::rgba(30, 32, 44, 133),
                    control: NeutralPalette::WHITE.with_alpha(22),
                    track_off: NeutralPalette::SLATE_700,
                },
                border: BorderColors {
                    subtle: NeutralPalette::WHITE.with_alpha(28),
                    strong: NeutralPalette::WHITE.with_alpha(51),
                    separator: NeutralPalette::WHITE.with_alpha(22),
                },
                accent: accent_tokens,
                status,
                interaction,
                overlay: OverlayColors {
                    scrim: NeutralPalette::SCRIM_DARK,
                    panel: ColorRgba::rgba(16, 18, 26, 204),
                },
            },
            (ThemeMode::Dark, true) => Self {
                text: TextColors {
                    primary: DlPaletteV1::WHITE,
                    secondary: DlPaletteV1::WHITE.with_alpha(230),
                    tertiary: DlPaletteV1::WHITE.with_alpha(196),
                    icon: DlPaletteV1::WHITE,
                },
                surface: SurfaceColors {
                    canvas: NeutralPalette::OBSIDIAN_950,
                    card: NeutralPalette::SLATE_800,
                    elevated: ColorRgba::rgb(28, 30, 40),
                    sidebar: ColorRgba::rgb(16, 18, 24),
                    dock: ColorRgba::rgb(22, 24, 34),
                    control: NeutralPalette::SLATE_800,
                    track_off: NeutralPalette::SLATE_700,
                },
                border: BorderColors {
                    subtle: NeutralPalette::WHITE.with_alpha(118),
                    strong: NeutralPalette::WHITE.with_alpha(190),
                    separator: NeutralPalette::WHITE.with_alpha(118),
                },
                accent: accent_tokens,
                status,
                interaction,
                overlay: OverlayColors {
                    scrim: NeutralPalette::SCRIM_DARK,
                    panel: ColorRgba::rgb(20, 22, 30),
                },
            },
            (ThemeMode::Light, false) => Self {
                text: TextColors {
                    primary: DlPaletteV1::BLACK,
                    secondary: DlPaletteV1::BLACK.with_alpha(196),
                    tertiary: DlPaletteV1::BLACK.with_alpha(166),
                    icon: DlPaletteV1::BLACK,
                },
                surface: SurfaceColors {
                    canvas: NeutralPalette::CLOUD_150,
                    card: NeutralPalette::WHITE.with_alpha(153),
                    elevated: NeutralPalette::CLOUD_50.with_alpha(236),
                    sidebar: NeutralPalette::CLOUD_150.with_alpha(209),
                    dock: ColorRgba::rgba(242, 244, 250, 128),
                    control: ColorRgba::rgba(18, 22, 40, 16),
                    track_off: NeutralPalette::SLATE_200,
                },
                border: BorderColors {
                    subtle: ColorRgba::rgba(18, 22, 40, 28),
                    strong: ColorRgba::rgba(18, 22, 40, 46),
                    separator: ColorRgba::rgba(18, 22, 40, 22),
                },
                accent: accent_tokens,
                status,
                interaction,
                overlay: OverlayColors {
                    scrim: NeutralPalette::SCRIM_LIGHT,
                    panel: ColorRgba::rgba(252, 252, 255, 224),
                },
            },
            (ThemeMode::Light, true) => Self {
                text: TextColors {
                    primary: DlPaletteV1::BLACK,
                    secondary: DlPaletteV1::BLACK.with_alpha(230),
                    tertiary: DlPaletteV1::BLACK.with_alpha(196),
                    icon: DlPaletteV1::BLACK,
                },
                surface: SurfaceColors {
                    canvas: ColorRgba::rgb(250, 251, 254),
                    card: ColorRgba::rgb(244, 246, 252),
                    elevated: NeutralPalette::WHITE,
                    sidebar: ColorRgba::rgb(240, 242, 248),
                    dock: ColorRgba::rgb(242, 244, 250),
                    control: ColorRgba::rgb(244, 246, 252),
                    track_off: NeutralPalette::SLATE_200,
                },
                border: BorderColors {
                    subtle: ColorRgba::rgba(14, 18, 32, 118),
                    strong: ColorRgba::rgba(14, 18, 32, 192),
                    separator: ColorRgba::rgba(14, 18, 32, 118),
                },
                accent: accent_tokens,
                status,
                interaction,
                overlay: OverlayColors {
                    scrim: NeutralPalette::SCRIM_LIGHT,
                    panel: NeutralPalette::WHITE,
                },
            },
        }
    }

    /// Resolves canonical dotted semantic token names (e.g. `"text.primary"`,
    /// `"surface.card"`, `"status.error"`) for inspectors, galleries, and tests.
    pub fn by_name(&self, name: &str) -> Option<ColorRgba> {
        match name {
            "text.primary" => Some(self.text.primary),
            "text.secondary" => Some(self.text.secondary),
            "text.tertiary" => Some(self.text.tertiary),
            "text.icon" => Some(self.text.icon),
            "palette.red" => Some(DlPaletteV1::RED),
            "palette.blue" => Some(DlPaletteV1::BLUE),
            "palette.green" => Some(DlPaletteV1::GREEN),
            "palette.yellow" => Some(DlPaletteV1::YELLOW),
            "palette.cyan" => Some(DlPaletteV1::CYAN),
            "palette.purple" => Some(DlPaletteV1::PURPLE),
            "palette.white" => Some(DlPaletteV1::WHITE),
            "palette.black" => Some(DlPaletteV1::BLACK),
            "surface.canvas" => Some(self.surface.canvas),
            "surface.card" => Some(self.surface.card),
            "surface.elevated" => Some(self.surface.elevated),
            "surface.sidebar" => Some(self.surface.sidebar),
            "surface.dock" => Some(self.surface.dock),
            "surface.control" => Some(self.surface.control),
            "surface.track_off" => Some(self.surface.track_off),
            "border.subtle" => Some(self.border.subtle),
            "border.strong" => Some(self.border.strong),
            "border.separator" => Some(self.border.separator),
            "accent.primary" => Some(self.accent.primary),
            "accent.soft" => Some(self.accent.soft),
            "accent.ink" => Some(self.accent.ink),
            "accent.foreground" => Some(self.accent.foreground),
            "status.success" => Some(self.status.success),
            "status.warning" => Some(self.status.warning),
            "status.error" => Some(self.status.error),
            "status.info" => Some(self.status.info),
            "status.on_success" => Some(self.status.on_success),
            "status.on_warning" => Some(self.status.on_warning),
            "status.on_error" => Some(self.status.on_error),
            "status.on_info" => Some(self.status.on_info),
            "interaction.hover" => Some(self.interaction.hover),
            "interaction.pressed" => Some(self.interaction.pressed),
            "interaction.focus" => Some(self.interaction.focus),
            "interaction.focus_outer" => Some(self.interaction.focus_outer),
            "interaction.focus_inner" => Some(self.interaction.focus_inner),
            "interaction.selection" => Some(self.interaction.selection),
            "interaction.disabled" => Some(self.interaction.disabled),
            "overlay.scrim" => Some(self.overlay.scrim),
            "overlay.panel" => Some(self.overlay.panel),
            _ => None,
        }
    }
}
