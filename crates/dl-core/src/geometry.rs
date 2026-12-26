//! Logical geometry primitives shared by window management, layout, and shell.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self { x, y, width, height }
    }

    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.width as i32)
    }

    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height as i32)
    }

    pub const fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    /// Shrinks this rectangle by `insets`, saturating width/height at zero.
    pub const fn inset(self, insets: Insets) -> Self {
        let x = self.x.saturating_add(insets.left as i32);
        let y = self.y.saturating_add(insets.top as i32);
        let w = self.width.saturating_sub(insets.left.saturating_add(insets.right));
        let h = self.height.saturating_sub(insets.top.saturating_add(insets.bottom));
        Self { x, y, width: w, height: h }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Insets {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

impl Insets {
    pub const fn new(top: u32, right: u32, bottom: u32, left: u32) -> Self {
        Self { top, right, bottom, left }
    }

    pub const fn zero() -> Self {
        Self::new(0, 0, 0, 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    Normal,
    Rotate90,
    Rotate180,
    Rotate270,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputInfo {
    pub id: u32,
    pub logical_size: Size,
    /// Scale encoded in 1/120th units (matches `wp-fractional-scale-v1`: 120 = 1.0x).
    pub scale_120: u32,
    pub refresh_mhz: u32,
    pub rotation: Rotation,
    pub safe_area: Insets,
}

impl OutputInfo {
    pub const fn scale_f32(self) -> f32 {
        self.scale_120 as f32 / 120.0
    }

    pub const fn usable_bounds(self) -> Rect {
        Rect::new(0, 0, self.logical_size.width, self.logical_size.height).inset(self.safe_area)
    }
}
