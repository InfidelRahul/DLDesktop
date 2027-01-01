// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical component visual recipes derived solely from `dl-design` tokens.

use crate::density::DensityMetrics;
use crate::geometry::{
    BorderWidthScale, ControlHeightScale, ElevationToken, IconSizeScale, RadiusScale, SpacingScale,
};
use crate::materials::{MaterialRecipe, MaterialRole};

/// Canonical button sizing tier shared across DLKit buttons, icon buttons,
/// split buttons, and toggle buttons (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonSize {
    Compact,
    #[default]
    Default,
    Large,
    Touch,
}

/// Resolved optical dimensions for a [`ButtonSize`] tier derived from [`ButtonRecipe`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonMetrics {
    pub height_px: u32,
    pub pad_x_px: u32,
    pub radius_px: f32,
    pub icon_size_px: u32,
    pub icon_gap_px: u32,
    pub font_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonRecipe {
    pub radius_px: f32,
    pub min_height_px: u32,
    pub pad_x_px: u32,
    pub icon_gap_px: u32,
    pub border_width_px: f32,
    pub icon_size_px: u32,
    pub spinner_size_px: u32,
    pub focus_ring_px: f32,
    pub pressed_inset_px: u32,
    pub hover_interaction_pct: u8,
    pub pressed_interaction_pct: u8,
    pub selected_interaction_pct: u8,
    pub segmented_inset_px: u32,
    pub segmented_radius_px: f32,
}

impl ButtonRecipe {
    /// Resolves balanced optical geometry for a button size tier without hardcoding physical px.
    pub const fn resolve_size(&self, size: ButtonSize, text_base_px: f32) -> ButtonMetrics {
        let base_font = if text_base_px > 6.0 {
            text_base_px
        } else {
            13.0
        };
        match size {
            ButtonSize::Compact => ButtonMetrics {
                height_px: ControlHeightScale::DEFAULT.compact,
                pad_x_px: SpacingScale::DEFAULT.md,
                radius_px: self.radius_px - 2.0,
                icon_size_px: 14,
                icon_gap_px: 6,
                font_px: if base_font > 12.5 {
                    base_font - 1.0
                } else {
                    11.5
                },
            },
            ButtonSize::Default => ButtonMetrics {
                height_px: if self.min_height_px > 34 {
                    self.min_height_px
                } else {
                    34
                },
                pad_x_px: self.pad_x_px,
                radius_px: self.radius_px,
                icon_size_px: self.icon_size_px,
                icon_gap_px: self.icon_gap_px,
                font_px: base_font,
            },
            ButtonSize::Large => ButtonMetrics {
                height_px: ControlHeightScale::DEFAULT.large - 2,
                pad_x_px: 22,
                radius_px: self.radius_px + 2.0,
                icon_size_px: 18,
                icon_gap_px: 9,
                font_px: base_font + 1.0,
            },
            ButtonSize::Touch => ButtonMetrics {
                height_px: if self.min_height_px > ControlHeightScale::DEFAULT.touch_min {
                    self.min_height_px
                } else {
                    ControlHeightScale::DEFAULT.touch_min
                },
                pad_x_px: 18,
                radius_px: self.radius_px + 1.0,
                icon_size_px: 18,
                icon_gap_px: 9,
                font_px: if base_font > 13.5 { base_font } else { 13.5 },
            },
        }
    }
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
                icon_size_px: IconSizeScale::DEFAULT.sm,
                spinner_size_px: 14,
                focus_ring_px: BorderWidthScale::DEFAULT.focus_ring,
                pressed_inset_px: 1,
                hover_interaction_pct: 38,
                pressed_interaction_pct: 72,
                selected_interaction_pct: 58,
                segmented_inset_px: 3,
                segmented_radius_px: RadiusScale::DEFAULT.control + 1.0,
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
