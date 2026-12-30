// SPDX-License-Identifier: MIT OR Apache-2.0
//! Semantic material roles and recipes bridging `dl-design` onto `dl-graphics`.

use dl_core::{MaterialPolicy, ThemeMode};
use dl_graphics::{MaterialClass, MaterialStyle};

use crate::geometry::{ElevationToken, RadiusScale};

/// Semantic desktop and application surface roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialRole {
    /// Primary opaque/near-opaque workspace canvas backing.
    Canvas,
    /// Card sitting on top of a canvas surface.
    Card,
    /// Raised panel, inspector, or sheet surface.
    Panel,
    /// Floating interactive window or toolbar container.
    Floating,
    /// Modal dialog or command palette sheet with deep scrim.
    Modal,
    /// Context menu, dropdown, or anchored popover surface.
    Popover,
    /// Desktop Dock capsule surface.
    Dock,
    /// Navigation sidebar / rail surface.
    Sidebar,
    /// Notification banner and toast card surface.
    Notification,
    /// Top system bar / ultra-clear overlay surface.
    TopBar,
    /// Frosted general-purpose glass surface.
    Frosted,
    /// Translucent un-blurred light container surface.
    Translucent,
}

impl MaterialRole {
    pub const ALL: [Self; 12] = [
        Self::Canvas,
        Self::Card,
        Self::Panel,
        Self::Floating,
        Self::Modal,
        Self::Popover,
        Self::Dock,
        Self::Sidebar,
        Self::Notification,
        Self::TopBar,
        Self::Frosted,
        Self::Translucent,
    ];

    pub const fn graphics_class(self) -> MaterialClass {
        match self {
            Self::Canvas => MaterialClass::Base,
            Self::Card => MaterialClass::Elevated,
            Self::Panel => MaterialClass::Floating,
            Self::Floating => MaterialClass::Floating,
            Self::Modal => MaterialClass::Modal,
            Self::Popover => MaterialClass::Popover,
            Self::Dock => MaterialClass::Dock,
            Self::Sidebar => MaterialClass::Sidebar,
            Self::Notification => MaterialClass::Notification,
            Self::TopBar => MaterialClass::Clear,
            Self::Frosted => MaterialClass::Frosted,
            Self::Translucent => MaterialClass::Translucent,
        }
    }

    pub const fn default_radius(self) -> f32 {
        match self {
            Self::Canvas => 0.0,
            Self::Card => RadiusScale::DEFAULT.card,
            Self::Panel => RadiusScale::DEFAULT.panel,
            Self::Floating => RadiusScale::DEFAULT.window,
            Self::Modal => RadiusScale::DEFAULT.panel,
            Self::Popover => RadiusScale::DEFAULT.menu,
            Self::Dock => RadiusScale::DEFAULT.dock,
            Self::Sidebar => 0.0,
            Self::Notification => RadiusScale::DEFAULT.card,
            Self::TopBar => 0.0,
            Self::Frosted => RadiusScale::DEFAULT.panel,
            Self::Translucent => RadiusScale::DEFAULT.card,
        }
    }

    pub const fn default_elevation(self) -> ElevationToken {
        match self {
            Self::Canvas | Self::TopBar | Self::Sidebar => ElevationToken::NONE,
            Self::Card | Self::Translucent => ElevationToken::LOW,
            Self::Panel | Self::Frosted => ElevationToken::MEDIUM,
            Self::Floating | Self::Popover | Self::Dock | Self::Notification => {
                ElevationToken::HIGH
            }
            Self::Modal => ElevationToken::MODAL,
        }
    }

    /// Minimum WCAG contrast ratio required for foreground text placed on this role.
    pub const fn min_contrast_ratio(self, high_contrast: bool) -> f32 {
        if high_contrast {
            7.0
        } else {
            match self {
                Self::TopBar | Self::Dock | Self::Frosted => 4.5,
                Self::Canvas
                | Self::Card
                | Self::Panel
                | Self::Floating
                | Self::Modal
                | Self::Popover
                | Self::Sidebar
                | Self::Notification
                | Self::Translucent => 4.5,
            }
        }
    }

    /// Minimum opaque alpha floor (`0.0..=1.0`) enforced when transparency is reduced
    /// or blur is unavailable so text remains legible over busy wallpapers.
    pub const fn fallback_alpha_floor(self, high_contrast: bool) -> f32 {
        if high_contrast {
            0.98
        } else {
            match self {
                Self::Canvas => 0.94,
                Self::Modal | Self::Notification => 0.88,
                Self::Sidebar | Self::Popover | Self::Floating | Self::Panel => 0.82,
                Self::Card | Self::Translucent | Self::Frosted => 0.72,
                Self::Dock | Self::TopBar => 0.68,
            }
        }
    }

    pub fn resolve_style(
        self,
        mode: ThemeMode,
        opacity_pct: u8,
        policy: MaterialPolicy,
    ) -> MaterialStyle {
        MaterialStyle::resolve(self.graphics_class(), mode, opacity_pct, policy)
    }
}

/// Complete visual recipe for a reusable surface container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialRecipe {
    pub role: MaterialRole,
    pub radius_px: f32,
    pub elevation: ElevationToken,
    pub default_padding_px: u32,
}

impl MaterialRecipe {
    pub const fn for_role(role: MaterialRole) -> Self {
        let padding = match role {
            MaterialRole::Canvas | MaterialRole::TopBar | MaterialRole::Sidebar => 0,
            MaterialRole::Dock => 8,
            MaterialRole::Popover => 8,
            MaterialRole::Card | MaterialRole::Notification | MaterialRole::Translucent => 14,
            MaterialRole::Panel | MaterialRole::Floating | MaterialRole::Frosted => 16,
            MaterialRole::Modal => 20,
        };
        Self {
            role,
            radius_px: role.default_radius(),
            elevation: role.default_elevation(),
            default_padding_px: padding,
        }
    }
}
