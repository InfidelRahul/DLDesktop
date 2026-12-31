// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure logical layout and structural primitives: rows, columns, stacks, grids,
//! flex layouts, split views, safe areas, virtualized lists, Z-layers, and clips.

use core::ops::Range;
use dl_core::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Ordered shell/toolkit z-layers matching Horizon Glass depth hierarchy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u16)]
pub enum ZLayer {
    Wallpaper = 0,
    DesktopObjects = 5,
    Content = 100,
    Floating = 250,
    Dock = 500,
    MenuBar = 600,
    Panel = 700,
    Overlay = 800,
    Toast = 900,
    ContextMenu = 950,
    Modal = 1000,
    Lock = 1100,
}

/// Responsive layout breakpoint derived strictly from logical width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponsiveClass {
    Compact,
    Medium,
    Expanded,
    Wide,
}

impl ResponsiveClass {
    pub fn from_logical_width(width: u32) -> Self {
        use dl_design::ResponsiveBreakpoints as B;
        if width < B::KIT_COMPACT_MAX {
            Self::Compact
        } else if width < B::KIT_MEDIUM_MAX {
            Self::Medium
        } else if width < B::WIDE_MIN {
            Self::Expanded
        } else {
            Self::Wide
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsetsPx {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

impl InsetsPx {
    pub const ZERO: Self = Self {
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
    };

    pub const fn all(v: u32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    pub const fn sym(horiz: u32, vert: u32) -> Self {
        Self {
            top: vert,
            right: horiz,
            bottom: vert,
            left: horiz,
        }
    }

    pub fn apply(self, r: Rect) -> Rect {
        Rect::new(
            r.x + self.left as i32,
            r.y + self.top as i32,
            r.width.saturating_sub(self.left.saturating_add(self.right)),
            r.height
                .saturating_sub(self.top.saturating_add(self.bottom)),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeConstraint {
    pub min_w: u32,
    pub max_w: u32,
    pub min_h: u32,
    pub max_h: u32,
}

impl SizeConstraint {
    pub fn clamp(self, w: u32, h: u32) -> (u32, u32) {
        (
            w.clamp(self.min_w, self.max_w),
            h.clamp(self.min_h, self.max_h),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub tx: f32,
    pub ty: f32,
    pub scale: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            tx: 0.0,
            ty: 0.0,
            scale: 1.0,
        }
    }
}

impl Transform2D {
    pub fn apply(self, r: Rect) -> Rect {
        Rect::new(
            (r.x as f32 + self.tx).round() as i32,
            (r.y as f32 + self.ty).round() as i32,
            ((r.width as f32 * self.scale).round().max(0.0)) as u32,
            ((r.height as f32 * self.scale).round().max(0.0)) as u32,
        )
    }
}

/// Flex layout child specification (`Fixed` pixels or proportional `Grow` weight).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexSpec {
    Fixed(u32),
    Grow(u32),
    Spacer,
}

pub fn flex_rects(area: Rect, axis: Axis, items: &[FlexSpec], gap: u32) -> Vec<Rect> {
    if items.is_empty() {
        return Vec::new();
    }
    let total_gap = gap.saturating_mul(items.len().saturating_sub(1) as u32);
    let main_len = match axis {
        Axis::Horizontal => area.width,
        Axis::Vertical => area.height,
    };
    let fixed_sum: u32 = items
        .iter()
        .map(|s| match *s {
            FlexSpec::Fixed(v) => v,
            _ => 0,
        })
        .sum();
    let grow_sum: u32 = items
        .iter()
        .map(|s| match *s {
            FlexSpec::Grow(w) => w,
            FlexSpec::Spacer => 1,
            FlexSpec::Fixed(_) => 0,
        })
        .sum();
    let remaining = main_len.saturating_sub(total_gap.saturating_add(fixed_sum));

    let last_flex_idx = items
        .iter()
        .rposition(|s| matches!(s, FlexSpec::Grow(_) | FlexSpec::Spacer));
    let mut alloc_flex = 0u32;
    let mut out = Vec::with_capacity(items.len());
    let mut cursor = match axis {
        Axis::Horizontal => area.x,
        Axis::Vertical => area.y,
    };
    for (idx, &item) in items.iter().enumerate() {
        let seg = match item {
            FlexSpec::Fixed(v) => v,
            FlexSpec::Grow(w) if grow_sum > 0 => {
                if Some(idx) == last_flex_idx {
                    remaining.saturating_sub(alloc_flex)
                } else {
                    let s = ((remaining as u64 * w as u64) / grow_sum as u64) as u32;
                    alloc_flex = alloc_flex.saturating_add(s);
                    s
                }
            }
            FlexSpec::Spacer if grow_sum > 0 => {
                if Some(idx) == last_flex_idx {
                    remaining.saturating_sub(alloc_flex)
                } else {
                    let s = (remaining as u64 / grow_sum as u64) as u32;
                    alloc_flex = alloc_flex.saturating_add(s);
                    s
                }
            }
            _ => 0,
        };
        let r = match axis {
            Axis::Horizontal => Rect::new(cursor, area.y, seg, area.height),
            Axis::Vertical => Rect::new(area.x, cursor, area.width, seg),
        };
        out.push(r);
        cursor = cursor.saturating_add((seg + gap) as i32);
    }
    out
}

/// Splits `area` vertically into stacked rows with explicit heights and gap.
pub fn column_rects(area: Rect, heights: &[u32], gap: u32) -> Vec<Rect> {
    let mut out = Vec::with_capacity(heights.len());
    let mut y = area.y;
    for &h in heights {
        out.push(Rect::new(area.x, y, area.width, h));
        y = y.saturating_add((h + gap) as i32);
    }
    out
}

/// Splits `area` horizontally into equal-width columns separated by `gap`.
pub fn row_rects(area: Rect, count: usize, gap: u32) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let total_gap = gap.saturating_mul(count.saturating_sub(1) as u32);
    let cell_w = area.width.saturating_sub(total_gap) / count as u32;
    let mut out = Vec::with_capacity(count);
    let mut x = area.x;
    for _ in 0..count {
        out.push(Rect::new(x, area.y, cell_w, area.height));
        x = x.saturating_add((cell_w + gap) as i32);
    }
    out
}

/// Lays out `count` cards into a uniform responsive grid inside `area`.
pub fn grid_rects(area: Rect, cols: usize, item_h: u32, gap: u32, count: usize) -> Vec<Rect> {
    if cols == 0 || count == 0 {
        return Vec::new();
    }
    let total_gap = gap.saturating_mul(cols.saturating_sub(1) as u32);
    let cell_w = area.width.saturating_sub(total_gap) / cols as u32;
    let mut out = Vec::with_capacity(count);
    for idx in 0..count {
        let c = (idx % cols) as u32;
        let r = (idx / cols) as u32;
        let x = area.x + (c * (cell_w + gap)) as i32;
        let y = area.y + (r * (item_h + gap)) as i32;
        out.push(Rect::new(x, y, cell_w, item_h));
    }
    out
}

/// Splits `area` into `(primary, secondary)` panes with a clamped divider.
pub fn split_view(area: Rect, axis: Axis, primary_px: u32, divider_px: u32) -> (Rect, Rect) {
    match axis {
        Axis::Horizontal => {
            let p = primary_px.min(area.width.saturating_sub(divider_px));
            let s_x = area.x + (p + divider_px) as i32;
            let s_w = area.width.saturating_sub(p + divider_px);
            (
                Rect::new(area.x, area.y, p, area.height),
                Rect::new(s_x, area.y, s_w, area.height),
            )
        }
        Axis::Vertical => {
            let p = primary_px.min(area.height.saturating_sub(divider_px));
            let s_y = area.y + (p + divider_px) as i32;
            let s_h = area.height.saturating_sub(p + divider_px);
            (
                Rect::new(area.x, area.y, area.width, p),
                Rect::new(area.x, s_y, area.width, s_h),
            )
        }
    }
}

/// Fits a `ratio_w:ratio_h` box centered inside `bounds`.
pub fn aspect_ratio_fit(bounds: Rect, ratio_w: u32, ratio_h: u32) -> Rect {
    if ratio_w == 0 || ratio_h == 0 || bounds.width == 0 || bounds.height == 0 {
        return bounds;
    }
    let target = ratio_w as f32 / ratio_h as f32;
    let cur = bounds.width as f32 / bounds.height as f32;
    let (w, h) = if cur > target {
        (
            ((bounds.height as f32 * target).round() as u32).min(bounds.width),
            bounds.height,
        )
    } else {
        (
            bounds.width,
            ((bounds.width as f32 / target).round() as u32).min(bounds.height),
        )
    };
    center_in(bounds, w, h)
}

pub fn center_in(bounds: Rect, w: u32, h: u32) -> Rect {
    Rect::new(
        bounds.x + ((bounds.width.saturating_sub(w)) / 2) as i32,
        bounds.y + ((bounds.height.saturating_sub(h)) / 2) as i32,
        w,
        h,
    )
}

pub fn clip_rect(child: Rect, clip: Rect) -> Option<Rect> {
    let x0 = child.x.max(clip.x);
    let y0 = child.y.max(clip.y);
    let x1 = child.right().min(clip.right());
    let y1 = child.bottom().min(clip.bottom());
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// Scroll state & virtualization math for large lists/tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollState {
    pub offset_px: u32,
    pub content_len_px: u32,
    pub viewport_len_px: u32,
}

impl ScrollState {
    pub fn max_offset(&self) -> u32 {
        self.content_len_px.saturating_sub(self.viewport_len_px)
    }

    pub fn scroll_by(&mut self, delta: i32) {
        let next = (self.offset_px as i64 + delta as i64).clamp(0, self.max_offset() as i64);
        self.offset_px = next as u32;
    }

    pub fn visible_range(&self, item_count: usize, item_h: u32, overscan: usize) -> Range<usize> {
        if item_count == 0 || item_h == 0 {
            return 0..0;
        }
        let first = (self.offset_px / item_h) as usize;
        let vis = self.viewport_len_px.div_ceil(item_h) as usize + 1;
        let start = first.saturating_sub(overscan);
        let end = (first + vis + overscan).min(item_count);
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flex_split_aspect_clip_and_virtualization_work() {
        let area = Rect::new(0, 0, 500, 300);
        let flex = flex_rects(
            area,
            Axis::Horizontal,
            &[FlexSpec::Fixed(100), FlexSpec::Grow(1), FlexSpec::Grow(2)],
            10,
        );
        assert_eq!(flex[0].width, 100);
        assert_eq!(flex[1].width + flex[2].width, 380);
        assert!(flex[2].width > flex[1].width);

        let (left, right) = split_view(area, Axis::Horizontal, 180, 1);
        assert_eq!(left.width, 180);
        assert_eq!(right.x, 181);
        assert_eq!(right.width, 319);

        let fit = aspect_ratio_fit(Rect::new(0, 0, 400, 400), 16, 9);
        assert_eq!(fit.width, 400);
        assert_eq!(fit.height, 225);
        assert_eq!(fit.y, 87);

        assert_eq!(
            clip_rect(Rect::new(-10, 5, 50, 50), Rect::new(0, 0, 30, 30)),
            Some(Rect::new(0, 5, 30, 25))
        );
        assert_eq!(
            clip_rect(Rect::new(100, 100, 20, 20), Rect::new(0, 0, 30, 30)),
            None
        );

        let mut sc = ScrollState {
            offset_px: 400,
            content_len_px: 40_000,
            viewport_len_px: 400,
        };
        let range = sc.visible_range(1000, 40, 2);
        assert_eq!(range, 8..23);
        sc.scroll_by(-1000);
        assert_eq!(sc.offset_px, 0);
        assert_eq!(
            ResponsiveClass::from_logical_width(400),
            ResponsiveClass::Compact
        );
        assert_eq!(
            ResponsiveClass::from_logical_width(1440),
            ResponsiveClass::Wide
        );
        assert!(ZLayer::Modal > ZLayer::Overlay && ZLayer::Overlay > ZLayer::Dock);
    }
}
