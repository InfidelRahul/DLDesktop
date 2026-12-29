// SPDX-License-Identifier: MIT OR Apache-2.0
//! Centralized touch-first gesture arbitration shared by compositor, shell, and DLKit.
//!
//! Ensures compositor edge gestures, shell window drags, and application scroll views
//! never compete for the same active pointer sequence.

use std::collections::HashMap;

use crate::geometry::Point;

/// Default touch slop radius in logical pixels before a tap becomes a pan/drag.
pub const DEFAULT_TOUCH_SLOP_PX: f32 = 8.0;
/// Width of logical edge zones reserved for system swipe gestures.
pub const DEFAULT_EDGE_ZONE_PX: i32 = 24;
/// Minimum horizontal travel to trigger a two-finger workspace switch.
pub const DEFAULT_SWIPE_THRESHOLD_PX: f32 = 72.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GestureOwner {
    Unclaimed,
    CompositorEdge,
    ShellChrome,
    Application,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GestureKind {
    Tap {
        pos: Point,
    },
    LongPress {
        pos: Point,
    },
    Pan {
        start: Point,
        current: Point,
        dx: f32,
        dy: f32,
        vx: f32,
        vy: f32,
    },
    EdgeSwipe {
        edge: ScreenEdge,
        delta: f32,
    },
    TwoFingerSwipe {
        dx: f32,
        dy: f32,
    },
    Pinch {
        scale: f32,
        center: Point,
    },
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenEdge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug)]
struct TouchPoint {
    start: Point,
    current: Point,
    start_ms: u32,
    last_ms: u32,
    moved_past_slop: bool,
}

#[derive(Clone, Debug)]
pub struct GestureArbiter {
    slop_px: f32,
    edge_zone_px: i32,
    viewport_w: i32,
    viewport_h: i32,
    owner: GestureOwner,
    touches: HashMap<i32, TouchPoint>,
    initial_pinch_dist: Option<f32>,
}

impl Default for GestureArbiter {
    fn default() -> Self {
        Self::new(1280, 720)
    }
}

impl GestureArbiter {
    pub fn new(viewport_w: u32, viewport_h: u32) -> Self {
        Self {
            slop_px: DEFAULT_TOUCH_SLOP_PX,
            edge_zone_px: DEFAULT_EDGE_ZONE_PX,
            viewport_w: viewport_w.max(1) as i32,
            viewport_h: viewport_h.max(1) as i32,
            owner: GestureOwner::Unclaimed,
            touches: HashMap::new(),
            initial_pinch_dist: None,
        }
    }

    pub fn set_viewport(&mut self, width: u32, height: u32) {
        self.viewport_w = width.max(1) as i32;
        self.viewport_h = height.max(1) as i32;
    }

    pub fn owner(&self) -> GestureOwner {
        self.owner
    }

    pub fn active_touch_count(&self) -> usize {
        self.touches.len()
    }

    /// Explicitly assigns ownership of the active sequence (e.g., when Shell hits a titlebar).
    pub fn claim(&mut self, owner: GestureOwner) {
        if self.owner == GestureOwner::Unclaimed {
            self.owner = owner;
        }
    }

    pub fn touch_down(&mut self, slot: i32, pos: Point, time_ms: u32) -> Option<GestureKind> {
        let pt = TouchPoint {
            start: pos,
            current: pos,
            start_ms: time_ms,
            last_ms: time_ms,
            moved_past_slop: false,
        };
        self.touches.insert(slot, pt);
        if self.touches.len() == 2 {
            self.initial_pinch_dist = self.two_finger_distance();
        }
        None
    }

    pub fn touch_motion(&mut self, slot: i32, pos: Point, time_ms: u32) -> Option<GestureKind> {
        let (start, prev, prev_ms, mut moved) = {
            let tp = self.touches.get(&slot)?;
            (tp.start, tp.current, tp.last_ms, tp.moved_past_slop)
        };
        let dt_s = ((time_ms.saturating_sub(prev_ms)).max(1) as f32) / 1000.0;
        let dx_total = (pos.x - start.x) as f32;
        let dy_total = (pos.y - start.y) as f32;
        if !moved && (dx_total * dx_total + dy_total * dy_total).sqrt() >= self.slop_px {
            moved = true;
        }
        if let Some(tp) = self.touches.get_mut(&slot) {
            tp.current = pos;
            tp.last_ms = time_ms;
            tp.moved_past_slop = moved;
        }
        if !moved {
            return None;
        }

        // Two-finger gesture recognition (pinch or workspace swipe).
        if self.touches.len() == 2 {
            let dist = self.two_finger_distance()?;
            if let Some(init) = self.initial_pinch_dist.filter(|d| *d > 10.0) {
                let scale = (dist / init).clamp(0.25, 4.0);
                if (scale - 1.0).abs() > 0.08 {
                    let center = self.two_finger_center()?;
                    return Some(GestureKind::Pinch { scale, center });
                }
            }
            let (avg_dx, avg_dy) = self.two_finger_delta()?;
            if avg_dx.abs() >= DEFAULT_SWIPE_THRESHOLD_PX
                || avg_dy.abs() >= DEFAULT_SWIPE_THRESHOLD_PX
            {
                return Some(GestureKind::TwoFingerSwipe {
                    dx: avg_dx,
                    dy: avg_dy,
                });
            }
            return None;
        }

        // Single-finger edge swipe detection when sequence is not already claimed by chrome/app.
        if self.owner == GestureOwner::Unclaimed {
            if let Some(edge) = self.detect_edge(start) {
                let delta = match edge {
                    ScreenEdge::Left => dx_total,
                    ScreenEdge::Right => -dx_total,
                    ScreenEdge::Top => dy_total,
                    ScreenEdge::Bottom => -dy_total,
                };
                if delta > self.slop_px * 1.5 {
                    self.owner = GestureOwner::CompositorEdge;
                    return Some(GestureKind::EdgeSwipe { edge, delta });
                }
            }
        }
        if self.owner == GestureOwner::CompositorEdge {
            if let Some(edge) = self.detect_edge(start) {
                let delta = match edge {
                    ScreenEdge::Left => dx_total,
                    ScreenEdge::Right => -dx_total,
                    ScreenEdge::Top => dy_total,
                    ScreenEdge::Bottom => -dy_total,
                };
                return Some(GestureKind::EdgeSwipe { edge, delta });
            }
        }

        let vx = (pos.x - prev.x) as f32 / dt_s;
        let vy = (pos.y - prev.y) as f32 / dt_s;
        Some(GestureKind::Pan {
            start,
            current: pos,
            dx: dx_total,
            dy: dy_total,
            vx,
            vy,
        })
    }

    pub fn touch_up(&mut self, slot: i32, time_ms: u32) -> Option<GestureKind> {
        let tp = self.touches.remove(&slot)?;
        if self.touches.len() < 2 {
            self.initial_pinch_dist = None;
        }
        let gesture = if !tp.moved_past_slop {
            if time_ms.saturating_sub(tp.start_ms) >= 500 {
                Some(GestureKind::LongPress { pos: tp.current })
            } else {
                Some(GestureKind::Tap { pos: tp.current })
            }
        } else {
            None
        };
        if self.touches.is_empty() {
            self.owner = GestureOwner::Unclaimed;
        }
        gesture
    }

    pub fn cancel_all(&mut self) -> GestureKind {
        self.touches.clear();
        self.initial_pinch_dist = None;
        self.owner = GestureOwner::Unclaimed;
        GestureKind::Cancelled
    }

    fn detect_edge(&self, p: Point) -> Option<ScreenEdge> {
        if p.x <= self.edge_zone_px {
            Some(ScreenEdge::Left)
        } else if p.x >= self.viewport_w - self.edge_zone_px {
            Some(ScreenEdge::Right)
        } else if p.y <= self.edge_zone_px {
            Some(ScreenEdge::Top)
        } else if p.y >= self.viewport_h - self.edge_zone_px {
            Some(ScreenEdge::Bottom)
        } else {
            None
        }
    }

    fn two_finger_distance(&self) -> Option<f32> {
        let mut it = self.touches.values();
        let a = it.next()?.current;
        let b = it.next()?.current;
        let dx = (a.x - b.x) as f32;
        let dy = (a.y - b.y) as f32;
        Some((dx * dx + dy * dy).sqrt())
    }

    fn two_finger_center(&self) -> Option<Point> {
        let mut it = self.touches.values();
        let a = it.next()?.current;
        let b = it.next()?.current;
        Some(Point {
            x: (a.x + b.x) / 2,
            y: (a.y + b.y) / 2,
        })
    }

    fn two_finger_delta(&self) -> Option<(f32, f32)> {
        let mut it = self.touches.values();
        let a = it.next()?;
        let b = it.next()?;
        let dx = ((a.current.x - a.start.x) + (b.current.x - b.start.x)) as f32 * 0.5;
        let dy = ((a.current.y - a.start.y) + (b.current.y - b.start.y)) as f32 * 0.5;
        Some((dx, dy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrates_tap_long_press_edge_swipe_pinch_and_cancel() {
        let mut ga = GestureArbiter::new(1000, 600);
        ga.touch_down(0, Point { x: 200, y: 200 }, 0);
        assert_eq!(
            ga.touch_up(0, 120),
            Some(GestureKind::Tap {
                pos: Point { x: 200, y: 200 }
            })
        );
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);

        ga.touch_down(0, Point { x: 200, y: 200 }, 0);
        assert_eq!(
            ga.touch_up(0, 620),
            Some(GestureKind::LongPress {
                pos: Point { x: 200, y: 200 }
            })
        );

        ga.touch_down(0, Point { x: 990, y: 300 }, 0);
        let g = ga.touch_motion(0, Point { x: 950, y: 300 }, 20);
        assert!(matches!(
            g,
            Some(GestureKind::EdgeSwipe {
                edge: ScreenEdge::Right,
                ..
            })
        ));
        assert_eq!(ga.owner(), GestureOwner::CompositorEdge);
        assert_eq!(ga.cancel_all(), GestureKind::Cancelled);
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);
        assert_eq!(ga.active_touch_count(), 0);

        ga.touch_down(0, Point { x: 300, y: 300 }, 0);
        ga.touch_down(1, Point { x: 400, y: 300 }, 0);
        let pinch = ga.touch_motion(1, Point { x: 450, y: 300 }, 16);
        assert!(matches!(pinch, Some(GestureKind::Pinch { scale, .. }) if scale > 1.4));
    }
}
