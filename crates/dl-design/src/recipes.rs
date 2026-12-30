// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical component visual recipes derived solely from `dl-design` tokens.

use crate::density::DensityMetrics;
use crate::geometry::{BorderWidthScale, ElevationToken, RadiusScale, SpacingScale};
use crate::materials::{MaterialRecipe, MaterialRole};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonRecipe {
    pub radius_px: f32,
    pub min_height_px: u32,
    pub pad_x_px: u32,
    pub icon_gap_px: u32,
    pub border_width_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputRecipe {
    pub radius_px: f32,
    pub height_px: u32,
    pub pad_x_px: u32,
    pub border_width_px: f32,
    pub focus_ring_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipRecipe {
    pub radius_px: f32,
    pub height_px: u32,
    pub pad_x_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowChromeRecipe {
    pub radius_px: f32,
    pub titlebar_height_px: u32,
    pub control_size_px: u32,
    pub elevation: ElevationToken,
    pub surface: MaterialRecipe,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentRecipes {
    pub button: ButtonRecipe,
    pub input: InputRecipe,
    pub chip: ChipRecipe,
    pub card: MaterialRecipe,
    pub panel: MaterialRecipe,
    pub floating: MaterialRecipe,
    pub modal: MaterialRecipe,
    pub popover: MaterialRecipe,
    pub dock: MaterialRecipe,
    pub sidebar: MaterialRecipe,
    pub notification: MaterialRecipe,
    pub window_chrome: WindowChromeRecipe,
}

impl ComponentRecipes {
    pub const fn for_density(density: DensityMetrics) -> Self {
        Self {
            button: ButtonRecipe {
                radius_px: RadiusScale::DEFAULT.control,
                min_height_px: density.control_height_px,
                pad_x_px: SpacingScale::DEFAULT.lg,
                icon_gap_px: SpacingScale::DEFAULT.sm,
                border_width_px: BorderWidthScale::DEFAULT.thin,
            },
            input: InputRecipe {
                radius_px: RadiusScale::DEFAULT.control,
                height_px: density.control_height_px,
                pad_x_px: SpacingScale::DEFAULT.md,
                border_width_px: BorderWidthScale::DEFAULT.thin,
                focus_ring_px: BorderWidthScale::DEFAULT.focus_ring,
            },
            chip: ChipRecipe {
                radius_px: RadiusScale::DEFAULT.pill,
                height_px: 32,
                pad_x_px: SpacingScale::DEFAULT.md,
            },
            card: MaterialRecipe::for_role(MaterialRole::Card),
            panel: MaterialRecipe::for_role(MaterialRole::Panel),
            floating: MaterialRecipe::for_role(MaterialRole::Floating),
            modal: MaterialRecipe::for_role(MaterialRole::Modal),
            popover: MaterialRecipe::for_role(MaterialRole::Popover),
            dock: MaterialRecipe::for_role(MaterialRole::Dock),
            sidebar: MaterialRecipe::for_role(MaterialRole::Sidebar),
            notification: MaterialRecipe::for_role(MaterialRole::Notification),
            window_chrome: WindowChromeRecipe {
                radius_px: RadiusScale::DEFAULT.window,
                titlebar_height_px: density.titlebar_height_px,
                control_size_px: 22,
                elevation: ElevationToken::HIGH,
                surface: MaterialRecipe::for_role(MaterialRole::Floating),
            },
        }
    }
}
