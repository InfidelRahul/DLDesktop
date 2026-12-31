//! Display geometry primitives separating physical output pixels from logical coordinates.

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
        Self {
            x,
            y,
            width,
            height,
        }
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
        let w = self
            .width
            .saturating_sub(insets.left.saturating_add(insets.right));
        let h = self
            .height
            .saturating_sub(insets.top.saturating_add(insets.bottom));
        Self {
            x,
            y,
            width: w,
            height: h,
        }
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
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    pub const fn zero() -> Self {
        Self::new(0, 0, 0, 0)
    }

    /// Converts physical-pixel insets into logical coordinates using integer `scale_120`.
    pub fn to_logical(self, scale_120: u32) -> Self {
        let inv = 120.0 / scale_120.max(60) as f32;
        Self {
            top: (self.top as f32 * inv).round() as u32,
            right: (self.right as f32 * inv).round() as u32,
            bottom: (self.bottom as f32 * inv).round() as u32,
            left: (self.left as f32 * inv).round() as u32,
        }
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
    /// Native physical display/surface pixels (authoritative for Smithay `Mode.size` and `glViewport`).
    pub physical_size: Size,
    /// Logical desktop coordinate dimensions (`physical_size / (scale_120 / 120.0)`).
    pub logical_size: Size,
    /// Scale encoded in 1/120th units (matches `wp-fractional-scale-v1`: 120 = 1.0x, 180 = 1.5x, 240 = 2.0x).
    pub scale_120: u32,
    pub refresh_mhz: u32,
    pub rotation: Rotation,
    pub safe_area: Insets,
}

impl OutputInfo {
    /// Constructs an `OutputInfo` from authoritative physical pixel dimensions and `scale_120`.
    pub fn from_physical(
        id: u32,
        physical_size: Size,
        scale_120: u32,
        refresh_mhz: u32,
        rotation: Rotation,
        safe_area_phys: Insets,
    ) -> Self {
        let pw = physical_size.width.max(320);
        let ph = physical_size.height.max(240);
        let sc = scale_120.clamp(60, 480);
        let exact_scale = sc as f64 / 120.0;
        let lw = ((pw as f64) / exact_scale).round().max(320.0) as u32;
        let lh = ((ph as f64) / exact_scale).round().max(240.0) as u32;
        Self {
            id,
            physical_size: Size::new(pw, ph),
            logical_size: Size::new(lw, lh),
            scale_120: sc,
            refresh_mhz: refresh_mhz.max(30_000),
            rotation,
            safe_area: safe_area_phys.to_logical(sc),
        }
    }

    /// Convenience helper when only logical dimensions and `scale_120` are specified in unit tests.
    pub fn from_logical(
        id: u32,
        logical_size: Size,
        scale_120: u32,
        refresh_mhz: u32,
        rotation: Rotation,
        safe_area: Insets,
    ) -> Self {
        let sc = scale_120.clamp(60, 480);
        let exact_scale = sc as f64 / 120.0;
        let pw = ((logical_size.width as f64) * exact_scale).round().max(1.0) as u32;
        let ph = ((logical_size.height as f64) * exact_scale)
            .round()
            .max(1.0) as u32;
        Self {
            id,
            physical_size: Size::new(pw, ph),
            logical_size,
            scale_120: sc,
            refresh_mhz,
            rotation,
            safe_area,
        }
    }

    pub const fn scale_f32(self) -> f32 {
        self.scale_120 as f32 / 120.0
    }

    pub const fn scale_f64(self) -> f64 {
        self.scale_120 as f64 / 120.0
    }

    /// Authoritative physical pixel size (falls back to scaled logical only if `physical_size` is empty).
    pub fn effective_physical_size(self) -> Size {
        if !self.physical_size.is_empty() {
            self.physical_size
        } else {
            let s = self.scale_f64().max(0.5);
            Size::new(
                (self.logical_size.width as f64 * s).round().max(1.0) as u32,
                (self.logical_size.height as f64 * s).round().max(1.0) as u32,
            )
        }
    }

    pub const fn usable_bounds(self) -> Rect {
        Rect::new(0, 0, self.logical_size.width, self.logical_size.height).inset(self.safe_area)
    }

    /// Returns `true` when any physical, logical, scale, refresh, rotation, or inset field changed
    /// (including same-aspect-ratio transitions such as `3168x1440 -> 2376x1080`).
    pub const fn differs_from(self, other: Self) -> bool {
        self.physical_size.width != other.physical_size.width
            || self.physical_size.height != other.physical_size.height
            || self.logical_size.width != other.logical_size.width
            || self.logical_size.height != other.logical_size.height
            || self.scale_120 != other.scale_120
            || self.refresh_mhz != other.refresh_mhz
            || !matches!(
                (self.rotation, other.rotation),
                (Rotation::Normal, Rotation::Normal)
                    | (Rotation::Rotate90, Rotation::Rotate90)
                    | (Rotation::Rotate180, Rotation::Rotate180)
                    | (Rotation::Rotate270, Rotation::Rotate270)
            )
            || self.safe_area.top != other.safe_area.top
            || self.safe_area.right != other.safe_area.right
            || self.safe_area.bottom != other.safe_area.bottom
            || self.safe_area.left != other.safe_area.left
    }
}

/// Normalizes fractional `scale_120` (`60..=480`), falling back to `fallback_int_scale * 120`
/// when `scale_120 == 0`.
#[inline]
pub const fn normalize_scale_120(scale_120: u32, fallback_int_scale: i32) -> u32 {
    if scale_120 > 0 {
        if scale_120 < 60 {
            60
        } else if scale_120 > 480 {
            480
        } else {
            scale_120
        }
    } else {
        let s = if fallback_int_scale < 1 {
            1
        } else if fallback_int_scale > 4 {
            4
        } else {
            fallback_int_scale
        };
        (s as u32) * 120
    }
}

/// Converts a logical scalar (`f32`) to physical pixels using exact `scale_120`.
#[inline]
pub const fn scale_120_to_phys_f32(logical: f32, scale_120: u32) -> f32 {
    let sc = if scale_120 < 60 {
        60
    } else if scale_120 > 480 {
        480
    } else {
        scale_120
    };
    logical * (sc as f32 / 120.0)
}

/// Converts a logical unsigned pixel length to physical pixels (rounded nearest, min 0).
#[inline]
pub fn scale_120_to_phys_u32(logical: u32, scale_120: u32) -> u32 {
    let sc = scale_120.clamp(60, 480) as u64;
    ((logical as u64 * sc + 60) / 120) as u32
}

/// Converts a logical signed coordinate to physical pixels (rounded nearest).
#[inline]
pub fn scale_120_to_phys_i32(logical: i32, scale_120: u32) -> i32 {
    let sc = scale_120.clamp(60, 480) as f64 / 120.0;
    (logical as f64 * sc).round() as i32
}

/// Converts a logical `Rect` to physical pixels by rounding opposing edges independently
/// so adjacent panels/borders share exact seams without 1px gaps or double-painted overlaps.
#[inline]
pub fn scale_120_rect(logical: Rect, scale_120: u32) -> Rect {
    let sc = scale_120.clamp(60, 480) as f64 / 120.0;
    let x0 = (logical.x as f64 * sc).round() as i32;
    let y0 = (logical.y as f64 * sc).round() as i32;
    let x1 = (logical.right() as f64 * sc).round() as i32;
    let y1 = (logical.bottom() as f64 * sc).round() as i32;
    Rect::new(x0, y0, (x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32)
}

/// Converts a logical damage `Rect` outward (`floor` origin, `ceil` extent) so fractional
/// edge pixels are never omitted from Wayland `damage_buffer`.
#[inline]
pub fn scale_120_damage_rect(logical: Rect, scale_120: u32, max_w: u32, max_h: u32) -> Rect {
    let sc = scale_120.clamp(60, 480) as f64 / 120.0;
    let x0 = (logical.x as f64 * sc).floor().max(0.0) as i32;
    let y0 = (logical.y as f64 * sc).floor().max(0.0) as i32;
    let x1 = (logical.right() as f64 * sc).ceil().min(max_w as f64) as i32;
    let y1 = (logical.bottom() as f64 * sc).ceil().min(max_h as f64) as i32;
    Rect::new(
        x0.min(max_w as i32),
        y0.min(max_h as i32),
        (x1 - x0).max(0) as u32,
        (y1 - y0).max(0) as u32,
    )
}

/// Converts physical pixels back into logical coordinates using exact `scale_120`.
#[inline]
pub fn phys_to_logical_f64(phys: f64, scale_120: u32) -> f64 {
    phys * 120.0 / scale_120.clamp(60, 480) as f64
}
