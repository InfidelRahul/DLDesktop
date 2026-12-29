// SPDX-License-Identifier: MIT OR Apache-2.0
//! Region damage tracking to avoid full-screen blur and redundant GPU work.

use dl_core::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRect {
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct DamageTracker {
    regions: Vec<Rect>,
    viewport: Option<Rect>,
    full_damage: bool,
}

impl DamageTracker {
    pub fn new(viewport: Rect) -> Self {
        Self {
            regions: Vec::new(),
            viewport: Some(viewport),
            full_damage: true,
        }
    }

    pub fn set_viewport(&mut self, viewport: Rect) {
        if self.viewport != Some(viewport) {
            self.viewport = Some(viewport);
            self.mark_full();
        }
    }

    pub fn mark_full(&mut self) {
        self.full_damage = true;
        self.regions.clear();
    }

    pub fn add_rect(&mut self, rect: Rect) {
        if self.full_damage || rect.width == 0 || rect.height == 0 {
            return;
        }
        let clipped = match self.viewport {
            Some(vp) => intersect(rect, vp),
            None => Some(rect),
        };
        let Some(r) = clipped else { return };
        // Merge overlapping rects to keep region count bounded.
        for existing in &mut self.regions {
            if overlaps_or_touches(*existing, r) {
                *existing = union(*existing, r);
                return;
            }
        }
        if self.regions.len() >= 16 {
            self.mark_full();
        } else {
            self.regions.push(r);
        }
    }

    pub fn take_damage(&mut self) -> Vec<DamageRect> {
        if self.full_damage {
            self.full_damage = false;
            self.regions.clear();
            return self
                .viewport
                .map(|rect| vec![DamageRect { rect }])
                .unwrap_or_default();
        }
        self.regions
            .drain(..)
            .map(|rect| DamageRect { rect })
            .collect()
    }

    pub fn is_dirty(&self) -> bool {
        self.full_damage || !self.regions.is_empty()
    }
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

fn overlaps_or_touches(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

fn union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = a.right().max(b.right());
    let y1 = a.bottom().max(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32)
}
