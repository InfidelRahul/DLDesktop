// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical semantic color tokens resolved for appearance, accent, and
//! accessibility contrast preferences.

use dl_core::{AccentColor, ColorRgba, ThemeMode};

use crate::palette::{accent_swatch, NeutralPalette, StatusPalette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextColors {
    pub primary: ColorRgba,
    pub secondary: ColorRgba,
    pub tertiary: ColorRgba,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractionColors {
    pub hover: ColorRgba,
    pub pressed: ColorRgba,
    pub focus: ColorRgba,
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
        let accent_ink = match mode {
            ThemeMode::Light => base_accent.scale_brightness(0.82),
            ThemeMode::Dark => base_accent.scale_brightness(1.25),
        };
        let accent_tokens = AccentColors {
            primary: base_accent,
            soft: base_accent.with_alpha(41),
            ink: accent_ink,
            foreground: base_accent.on_color(),
        };
        let status = StatusColors {
            success: StatusPalette::SUCCESS,
            warning: StatusPalette::WARNING,
            error: StatusPalette::ERROR,
            info: StatusPalette::INFO,
        };
        let interaction = match mode {
            ThemeMode::Dark => InteractionColors {
                hover: NeutralPalette::WHITE.with_alpha(26),
                pressed: NeutralPalette::WHITE.with_alpha(42),
                focus: base_accent.with_alpha(220),
                selection: base_accent.with_alpha(64),
                disabled: NeutralPalette::SLATE_300.with_alpha(108),
            },
            ThemeMode::Light => InteractionColors {
                hover: ColorRgba::rgba(18, 22, 40, 18),
                pressed: ColorRgba::rgba(18, 22, 40, 32),
                focus: base_accent.with_alpha(220),
                selection: base_accent.with_alpha(64),
                disabled: NeutralPalette::INK_500.with_alpha(108),
            },
        };

        match (mode, high_contrast) {
            (ThemeMode::Dark, false) => Self {
                text: TextColors {
                    primary: ColorRgba::rgb(0xF2, 0xF3, 0xF7),
                    secondary: NeutralPalette::SLATE_300,
                    tertiary: NeutralPalette::SLATE_500,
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
                    primary: NeutralPalette::WHITE,
                    secondary: ColorRgba::rgb(224, 228, 238),
                    tertiary: ColorRgba::rgb(184, 190, 206),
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
                    primary: NeutralPalette::INK_900,
                    secondary: NeutralPalette::INK_500,
                    tertiary: NeutralPalette::SLATE_400,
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
                    primary: NeutralPalette::INK_950,
                    secondary: NeutralPalette::INK_700,
                    tertiary: NeutralPalette::INK_600,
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
            "interaction.hover" => Some(self.interaction.hover),
            "interaction.pressed" => Some(self.interaction.pressed),
            "interaction.focus" => Some(self.interaction.focus),
            "interaction.selection" => Some(self.interaction.selection),
            "interaction.disabled" => Some(self.interaction.disabled),
            "overlay.scrim" => Some(self.overlay.scrim),
            "overlay.panel" => Some(self.overlay.panel),
            _ => None,
        }
    }
}
