//! Responsive, portrait-first floating layout engine.
//!
//! Operates purely on logical coordinates, safe-area insets, input availability,
//! and window counts — never on a simple portrait/landscape boolean.

use crate::geometry::{OutputInfo, Rect, Size};

/// Dock placement edge on the desktop workspace.
/// Visual appearance, material, opacity, blur, edge treatment, radius, and
/// upright icon artwork remain identical across all three positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DockPosition {
    #[default]
    Bottom,
    Left,
    Right,
}

impl DockPosition {
    pub const ALL: [Self; 3] = [Self::Bottom, Self::Left, Self::Right];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Bottom,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Bottom => 0,
            Self::Left => 1,
            Self::Right => 2,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Left,
            2 => Self::Right,
            _ => Self::Bottom,
        }
    }

    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutClass {
    /// Wide landscape desktop (`uw >= uh && uw >= 1180`, e.g. `1584x720`, `1280x720`, ultrawide).
    WideDesktop,
    /// Tablet, 4:3, 16:10, or square foldable (`uw >= 680 && uw >= uh * 0.9`).
    Tablet,
    /// Portrait desktop (`uw < uh && uw >= 600`, e.g. `720x1584`).
    Portrait,
    /// Narrow split-screen or compact window (`uw < 600`).
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutPolicy {
    Floating,
    Split,
    Tiled,
    Fullscreen,
    Overview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutInputs {
    pub output: OutputInfo,
    pub top_bar_height: u32,
    pub dock_reserved_height: u32,
    pub dock_position: DockPosition,
    pub dock_reserved_width: u32,
    pub has_touch: bool,
    pub has_pointer: bool,
    pub has_keyboard: bool,
    pub window_count: usize,
}

impl LayoutInputs {
    /// Area remaining after hardware safe-area insets, Top Bar, and reserved Dock space.
    pub fn work_area(&self) -> Rect {
        let safe = self.output.usable_bounds();
        let top = safe.y.saturating_add(self.top_bar_height as i32);
        let avail_h = safe.height.saturating_sub(self.top_bar_height);
        match self.dock_position {
            DockPosition::Bottom => Rect::new(
                safe.x,
                top,
                safe.width,
                avail_h.saturating_sub(self.dock_reserved_height),
            ),
            DockPosition::Left => {
                let left_w = self.dock_reserved_width.min(safe.width);
                Rect::new(
                    safe.x.saturating_add(left_w as i32),
                    top,
                    safe.width.saturating_sub(left_w),
                    avail_h,
                )
            }
            DockPosition::Right => {
                let right_w = self.dock_reserved_width.min(safe.width);
                Rect::new(safe.x, top, safe.width.saturating_sub(right_w), avail_h)
            }
        }
    }

    /// Classifies the usable safe-area bounds into one of four aspect-aware desktop classes.
    pub fn layout_class(&self) -> LayoutClass {
        let safe = self.output.usable_bounds();
        let uw = safe.width as u64;
        let uh = safe.height as u64;
        if uw >= uh && uw >= 1180 {
            LayoutClass::WideDesktop
        } else if uw >= 680 && uw.saturating_mul(10) >= uh.saturating_mul(9) {
            LayoutClass::Tablet
        } else if uw < uh && uw >= 600 {
            LayoutClass::Portrait
        } else {
            LayoutClass::Compact
        }
    }

    pub fn is_compact_width(&self) -> bool {
        matches!(
            self.layout_class(),
            LayoutClass::Compact | LayoutClass::Portrait
        )
    }

    pub fn recommended_titlebar_height_for_density(&self, touch_px: u32, pointer_px: u32) -> u32 {
        if self.has_touch {
            touch_px
        } else {
            pointer_px
        }
    }

    #[deprecated(
        since = "0.2.0",
        note = "Use recommended_titlebar_height_for_density with dl_design::ResolvedTheme.density instead."
    )]
    #[allow(deprecated)]
    pub fn recommended_titlebar_height(&self, tokens: &crate::tokens::DesignTokens) -> u32 {
        self.recommended_titlebar_height_for_density(
            tokens.titlebar_height_touch as u32,
            tokens.titlebar_height_pointer as u32,
        )
    }
}

pub struct LayoutEngine;

impl LayoutEngine {
    /// Computes initial floating placement for a newly opened window while keeping
    /// desktop background visible around windows on phones, tablets, and laptops.
    pub fn initial_floating_rect(
        inputs: &LayoutInputs,
        min_size: Size,
        cascade_index: usize,
    ) -> Rect {
        Self::initial_floating_rect_for_app(inputs, "", min_size, cascade_index)
    }

    /// Computes initial floating placement with balanced app-specific proportions where appropriate
    /// (e.g. `760px` wide landscape Settings panel using DLDesktop's Horizon Glass layout).
    pub fn initial_floating_rect_for_app(
        inputs: &LayoutInputs,
        app_id: &str,
        min_size: Size,
        cascade_index: usize,
    ) -> Rect {
        let area = inputs.work_area();
        if area.width == 0 || area.height == 0 {
            return Rect::new(0, 0, min_size.width, min_size.height);
        }
        let eff_min = Size::new(
            min_size.width.min(area.width),
            min_size.height.min(area.height),
        );

        let is_settings = app_id.to_ascii_lowercase().contains("settings");
        if is_settings
            && matches!(
                inputs.layout_class(),
                LayoutClass::WideDesktop | LayoutClass::Tablet
            )
        {
            let target_w = ((area.width * 76) / 100)
                .clamp(840, 1360)
                .min(area.width.saturating_sub(24))
                .max(eff_min.width)
                .min(area.width);
            let target_h = ((area.height * 88) / 100)
                .min(area.height.saturating_sub(24))
                .min(920)
                .max(eff_min.height)
                .min(area.height);
            let offset = (cascade_index as i32 % 4) * 20;
            let base_x = area.x + ((area.width - target_w) as i32) / 2;
            let base_y = area.y + ((area.height - target_h) as i32) / 2;
            return Self::clamp_into(
                Rect::new(base_x + offset, base_y + (offset / 2), target_w, target_h),
                area,
                eff_min,
            );
        }

        let is_ultrawide = area.width.saturating_mul(100) >= area.height.saturating_mul(195);
        let (raw_w, raw_h, margin, step) = match inputs.layout_class() {
            LayoutClass::WideDesktop if is_ultrawide => (
                ((area.width * 68) / 100).min(1360),
                ((area.height * 88) / 100).min(860),
                16i32,
                28i32,
            ),
            LayoutClass::WideDesktop => (
                ((area.width * 76) / 100).min(1320),
                ((area.height * 86) / 100).min(860),
                16i32,
                28i32,
            ),
            LayoutClass::Tablet => (
                (area.width * 84) / 100,
                (area.height * 84) / 100,
                14i32,
                24i32,
            ),
            LayoutClass::Portrait => (
                (area.width * 92) / 100,
                (area.height * 68) / 100,
                20i32,
                22i32,
            ),
            LayoutClass::Compact => (
                (area.width * 96) / 100,
                (area.height * 78) / 100,
                10i32,
                18i32,
            ),
        };

        let target_w = raw_w.max(eff_min.width).min(area.width);
        let target_h = raw_h.max(eff_min.height).min(area.height);
        let offset = (cascade_index as i32 % 5) * step;

        let base_x = area.x + ((area.width - target_w) as i32) / 2;
        let base_y = area.y
            + margin
                .min(((area.height.saturating_sub(target_h)) as i32) / 2)
                .max(0);
        Self::clamp_into(
            Rect::new(base_x + offset, base_y + offset, target_w, target_h),
            area,
            eff_min,
        )
    }

    /// Re-clamps an existing floating window after rotation, resize, or safe-area change
    /// so its titlebar and content remain reachable without discarding user intent.
    pub fn clamp_into(rect: Rect, work_area: Rect, min_size: Size) -> Rect {
        if work_area.width == 0 || work_area.height == 0 {
            return rect;
        }
        let width = rect.width.max(min_size.width).min(work_area.width);
        let height = rect.height.max(min_size.height).min(work_area.height);
        let max_x = work_area.x + (work_area.width - width) as i32;
        let max_y = work_area.y + (work_area.height - height) as i32;
        let x = rect.x.clamp(work_area.x, max_x.max(work_area.x));
        let y = rect.y.clamp(work_area.y, max_y.max(work_area.y));
        Rect::new(x, y, width, height)
    }

    /// Computes two-window split geometry: top/bottom on compact/portrait widths,
    /// side-by-side on tablet/wide desktop workspaces.
    pub fn split_rects(inputs: &LayoutInputs, gap: u32) -> (Rect, Rect) {
        let area = inputs.work_area();
        if inputs.is_compact_width() {
            let h1 = area.height.saturating_sub(gap) / 2;
            let h2 = area.height.saturating_sub(gap).saturating_sub(h1);
            (
                Rect::new(area.x, area.y, area.width, h1),
                Rect::new(area.x, area.y + (h1 + gap) as i32, area.width, h2),
            )
        } else {
            let w1 = area.width.saturating_sub(gap) / 2;
            let w2 = area.width.saturating_sub(gap).saturating_sub(w1);
            (
                Rect::new(area.x, area.y, w1, area.height),
                Rect::new(area.x + (w1 + gap) as i32, area.y, w2, area.height),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Insets, Rotation};

    #[test]
    fn settings_window_uses_balanced_horizon_proportions_on_wide_desktop() {
        let out = OutputInfo::from_logical(
            1,
            Size::new(1584, 720),
            240,
            144_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let inputs = LayoutInputs {
            output: out,
            top_bar_height: 30,
            dock_reserved_height: 76,
            dock_position: DockPosition::Bottom,
            dock_reserved_width: 0,
            has_touch: true,
            has_pointer: true,
            has_keyboard: true,
            window_count: 1,
        };
        let r = LayoutEngine::initial_floating_rect_for_app(
            &inputs,
            "org.dl.settings",
            Size::new(200, 140),
            0,
        );
        assert!(
            (960..=1360).contains(&r.width),
            "expected balanced ultrawide Settings width, got {}",
            r.width
        );
        assert!(r.height >= 500 && r.height <= inputs.work_area().height);
    }

    #[test]
    fn dock_position_recalculates_work_area_accurately() {
        let out = OutputInfo::from_logical(
            1,
            Size::new(1280, 720),
            120,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let base = LayoutInputs {
            output: out,
            top_bar_height: 32,
            dock_reserved_height: 82,
            dock_position: DockPosition::Bottom,
            dock_reserved_width: 78,
            has_touch: false,
            has_pointer: true,
            has_keyboard: true,
            window_count: 1,
        };
        assert_eq!(base.work_area(), Rect::new(0, 32, 1280, 606));
        let left = LayoutInputs {
            dock_position: DockPosition::Left,
            ..base
        };
        assert_eq!(left.work_area(), Rect::new(78, 32, 1202, 688));
        let right = LayoutInputs {
            dock_position: DockPosition::Right,
            ..base
        };
        assert_eq!(right.work_area(), Rect::new(0, 32, 1202, 688));
    }
}
