// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure logical layout helpers (stacks, rows, grids, constraints, safe areas).

use dl_core::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsetsPx {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

impl InsetsPx {
    pub const fn all(v: u32) -> Self {
        Self { top: v, right: v, bottom: v, left: v }
    }

    pub const fn sym(horiz: u32, vert: u32) -> Self {
        Self { top: vert, right: horiz, bottom: vert, left: horiz }
    }

    pub fn apply(self, r: Rect) -> Rect {
        Rect::new(
            r.x + self.left as i32,
            r.y + self.top as i32,
            r.width.saturating_sub(self.left.saturating_add(self.right)),
            r.height.saturating_sub(self.top.saturating_add(self.bottom)),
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
