//! Responsive, portrait-first floating layout engine.
//!
//! Operates purely on logical coordinates, safe-area insets, input availability,
//! and window counts — never on a simple portrait/landscape boolean.

use crate::geometry::{OutputInfo, Rect, Size};
use crate::tokens::DesignTokens;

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
        let height = safe
            .height
            .saturating_sub(self.top_bar_height.saturating_add(self.dock_reserved_height));
        Rect::new(safe.x, top, safe.width, height)
    }

    pub fn is_compact_width(&self) -> bool {
        self.work_area().width < 600
    }

    pub fn recommended_titlebar_height(&self, tokens: &DesignTokens) -> u32 {
        if self.has_touch {
            tokens.titlebar_height_touch as u32
        } else {
            tokens.titlebar_height_pointer as u32
        }
    }
}

pub struct LayoutEngine;

impl LayoutEngine {
    /// Computes initial floating placement for a newly opened window while keeping
    /// desktop background visible around windows on phones, tablets, and laptops.
    pub fn initial_floating_rect(inputs: &LayoutInputs, min_size: Size, cascade_index: usize) -> Rect {
        let area = inputs.work_area();
        if area.width == 0 || area.height == 0 {
            return Rect::new(0, 0, min_size.width, min_size.height);
        }

        let (width_pct, height_pct, margin) = if inputs.is_compact_width() {
            // Portrait phone desktop: generous floating window with visible wallpaper margin.
            (94u32, 78u32, 10i32)
        } else if area.width < 1100 {
            // Landscape phone or compact tablet: roomy height while keeping wallpaper margins.
            (84u32, 90u32, 10i32)
        } else {
            // Tablet landscape, laptop, or external display.
            (72u32, 82u32, 20i32)
        };

        let target_w = ((area.width * width_pct) / 100).max(min_size.width).min(area.width);
        let target_h = ((area.height * height_pct) / 100).max(min_size.height).min(area.height);

        let step = if inputs.is_compact_width() { 20i32 } else { 28i32 };
        let offset = (cascade_index as i32 % 5) * step;

        let base_x = area.x + ((area.width - target_w) as i32) / 2;
        let base_y = area.y + margin;
        Self::clamp_into(Rect::new(base_x + offset, base_y + offset, target_w, target_h), area, min_size)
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

    /// Computes two-window split geometry: top/bottom on compact portrait widths,
    /// side-by-side on wider workspaces.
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
