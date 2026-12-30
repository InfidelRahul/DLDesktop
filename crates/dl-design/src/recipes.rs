// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical component visual recipes derived solely from `dl-design` tokens.

use crate::density::DensityMetrics;
use crate::geometry::{
    BorderWidthScale, ControlHeightScale, ElevationToken, IconSizeScale, RadiusScale, SpacingScale,
};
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
pub struct SearchFieldRecipe {
    pub radius_px: f32,
    pub height_px: u32,
    pub pad_x_px: u32,
    pub icon_size_px: u32,
    pub clear_hit_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleRecipe {
    pub checkbox_size_px: u32,
    pub checkbox_radius_px: f32,
    pub radio_size_px: u32,
    pub switch_width_px: u32,
    pub switch_height_px: u32,
    pub slider_track_h_px: u32,
    pub slider_thumb_px: u32,
    pub min_hit_target_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipRecipe {
    pub radius_px: f32,
    pub height_px: u32,
    pub pad_x_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialogRecipe {
    pub surface: MaterialRecipe,
    pub max_width_px: u32,
    pub action_gap_px: u32,
    pub body_gap_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuRecipe {
    pub surface: MaterialRecipe,
    pub item_height_px: u32,
    pub pad_x_px: u32,
    pub icon_size_px: u32,
    pub separator_pad_y_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavEntryRecipe {
    pub radius_px: f32,
    pub height_px: u32,
    pub pad_x_px: u32,
    pub icon_size_px: u32,
    pub icon_gap_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabRecipe {
    pub radius_px: f32,
    pub height_px: u32,
    pub pad_x_px: u32,
    pub indicator_h_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListTableRecipe {
    pub row_height_px: u32,
    pub header_height_px: u32,
    pub cell_pad_x_px: u32,
    pub separator_width_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarRecipe {
    pub height_px: u32,
    pub pad_x_px: u32,
    pub item_gap_px: u32,
    pub surface: MaterialRecipe,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BannerRecipe {
    pub radius_px: f32,
    pub pad_x_px: u32,
    pub pad_y_px: u32,
    pub icon_size_px: u32,
    pub accent_bar_w_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastRecipe {
    pub surface: MaterialRecipe,
    pub max_width_px: u32,
    pub gap_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorRecipe {
    pub surface: MaterialRecipe,
    pub width_px: u32,
    pub section_gap_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickerRecipe {
    pub row_height_px: u32,
    pub item_radius_px: f32,
    pub grid_gap_px: u32,
    pub min_hit_target_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateViewRecipe {
    pub icon_size_px: u32,
    pub content_gap_px: u32,
    pub padding_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockItemRecipe {
    pub tile_size_px: u32,
    pub icon_size_px: u32,
    pub radius_px: f32,
    pub indicator_size_px: u32,
    pub gap_px: u32,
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
    pub search_field: SearchFieldRecipe,
    pub toggle: ToggleRecipe,
    pub chip: ChipRecipe,
    pub card: MaterialRecipe,
    pub panel: MaterialRecipe,
    pub floating: MaterialRecipe,
    pub modal: MaterialRecipe,
    pub popover: MaterialRecipe,
    pub dock: MaterialRecipe,
    pub sidebar: MaterialRecipe,
    pub notification: MaterialRecipe,
    pub dialog: DialogRecipe,
    pub menu: MenuRecipe,
    pub nav_entry: NavEntryRecipe,
    pub tab: TabRecipe,
    pub list_table: ListTableRecipe,
    pub toolbar: ToolbarRecipe,
    pub banner: BannerRecipe,
    pub toast: ToastRecipe,
    pub inspector: InspectorRecipe,
    pub picker: PickerRecipe,
    pub state_view: StateViewRecipe,
    pub dock_item: DockItemRecipe,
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
            search_field: SearchFieldRecipe {
                radius_px: RadiusScale::DEFAULT.pill,
                height_px: density.control_height_px,
                pad_x_px: SpacingScale::DEFAULT.md,
                icon_size_px: IconSizeScale::DEFAULT.sm,
                clear_hit_px: density.min_hit_target_px,
            },
            toggle: ToggleRecipe {
                checkbox_size_px: 20,
                checkbox_radius_px: RadiusScale::DEFAULT.xs,
                radio_size_px: 20,
                switch_width_px: 44,
                switch_height_px: 26,
                slider_track_h_px: 6,
                slider_thumb_px: 20,
                min_hit_target_px: density.min_hit_target_px,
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
            dialog: DialogRecipe {
                surface: MaterialRecipe::for_role(MaterialRole::Modal),
                max_width_px: 460,
                action_gap_px: SpacingScale::DEFAULT.sm,
                body_gap_px: SpacingScale::DEFAULT.md,
            },
            menu: MenuRecipe {
                surface: MaterialRecipe::for_role(MaterialRole::Popover),
                item_height_px: density.control_height_px,
                pad_x_px: SpacingScale::DEFAULT.md,
                icon_size_px: IconSizeScale::DEFAULT.sm,
                separator_pad_y_px: SpacingScale::DEFAULT.xs,
            },
            nav_entry: NavEntryRecipe {
                radius_px: RadiusScale::DEFAULT.control,
                height_px: density.row_height_px,
                pad_x_px: SpacingScale::DEFAULT.md,
                icon_size_px: IconSizeScale::DEFAULT.md,
                icon_gap_px: SpacingScale::DEFAULT.sm,
            },
            tab: TabRecipe {
                radius_px: RadiusScale::DEFAULT.control,
                height_px: density.control_height_px,
                pad_x_px: SpacingScale::DEFAULT.md,
                indicator_h_px: 3,
            },
            list_table: ListTableRecipe {
                row_height_px: density.row_height_px,
                header_height_px: ControlHeightScale::DEFAULT.regular,
                cell_pad_x_px: SpacingScale::DEFAULT.md,
                separator_width_px: BorderWidthScale::DEFAULT.hairline,
            },
            toolbar: ToolbarRecipe {
                height_px: density.control_height_px + SpacingScale::DEFAULT.sm,
                pad_x_px: SpacingScale::DEFAULT.md,
                item_gap_px: density.item_gap_px,
                surface: MaterialRecipe::for_role(MaterialRole::Floating),
            },
            banner: BannerRecipe {
                radius_px: RadiusScale::DEFAULT.card,
                pad_x_px: SpacingScale::DEFAULT.md,
                pad_y_px: SpacingScale::DEFAULT.sm,
                icon_size_px: IconSizeScale::DEFAULT.md,
                accent_bar_w_px: 4,
            },
            toast: ToastRecipe {
                surface: MaterialRecipe::for_role(MaterialRole::Notification),
                max_width_px: 360,
                gap_px: SpacingScale::DEFAULT.sm,
            },
            inspector: InspectorRecipe {
                surface: MaterialRecipe::for_role(MaterialRole::Panel),
                width_px: 260,
                section_gap_px: density.section_padding_px,
            },
            picker: PickerRecipe {
                row_height_px: density.row_height_px,
                item_radius_px: RadiusScale::DEFAULT.control,
                grid_gap_px: SpacingScale::DEFAULT.sm,
                min_hit_target_px: density.min_hit_target_px,
            },
            state_view: StateViewRecipe {
                icon_size_px: IconSizeScale::DEFAULT.xl,
                content_gap_px: SpacingScale::DEFAULT.sm,
                padding_px: SpacingScale::DEFAULT.xl,
            },
            dock_item: DockItemRecipe {
                tile_size_px: IconSizeScale::DEFAULT.app_dock + 4,
                icon_size_px: IconSizeScale::DEFAULT.app_dock,
                radius_px: RadiusScale::DEFAULT.card,
                indicator_size_px: 4,
                gap_px: SpacingScale::DEFAULT.sm,
            },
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
