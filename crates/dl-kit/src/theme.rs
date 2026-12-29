// SPDX-License-Identifier: MIT OR Apache-2.0
//! Horizon Glass theme resolver for DLKit widgets.

use dl_core::{AccentColor, ColorRgba, DesignTokens, MaterialPolicy, ThemeMode};
use dl_graphics::{MaterialClass, MaterialParams};

#[derive(Clone, Copy, Debug)]
pub struct KitTheme {
    pub mode: ThemeMode,
    pub tokens: DesignTokens,
    pub surface_card: MaterialParams,
    pub surface_elevated: MaterialParams,
    pub control_bg: ColorRgba,
    pub control_hover: ColorRgba,
    pub divider: ColorRgba,
    pub track_off: ColorRgba,
    pub scale: i32,
}

impl KitTheme {
    pub fn new(mode: ThemeMode, accent: AccentColor, policy: MaterialPolicy, scale: i32) -> Self {
        let dark = mode == ThemeMode::Dark;
        let tokens = DesignTokens::for_mode(mode).with_accent(accent);
        let surface_card = MaterialClass::Elevated.resolve(mode, 78, policy);
        let surface_elevated = MaterialClass::Floating.resolve(mode, 82, policy);
        Self {
            mode,
            tokens,
            surface_card,
            surface_elevated,
            control_bg: if dark {
                ColorRgba::rgba(255, 255, 255, 22)
            } else {
                ColorRgba::rgba(18, 22, 40, 16)
            },
            control_hover: if dark {
                ColorRgba::rgba(255, 255, 255, 36)
            } else {
                ColorRgba::rgba(18, 22, 40, 28)
            },
            divider: if dark {
                ColorRgba::rgba(255, 255, 255, 24)
            } else {
                ColorRgba::rgba(18, 22, 40, 22)
            },
            track_off: if dark {
                ColorRgba::rgb(68, 76, 94)
            } else {
                ColorRgba::rgb(202, 210, 226)
            },
            scale: scale.clamp(1, 4),
        }
    }
}
