// SPDX-License-Identifier: MIT OR Apache-2.0
//! Touch-first gesture helpers wrapping `dl_core::GestureArbiter`, touch target
//! enforcement, drag-and-drop state, stylus pressure/hover, and haptic hooks.

pub use dl_core::{GestureArbiter, GestureKind, GestureOwner, ScreenEdge};
use dl_core::Rect;

pub const MIN_TOUCH_TARGET_PX: u32 = 48;

/// Expands a small visual control rect symmetrically to meet touch target rules.
pub fn ensure_touch_target(visual: Rect, min_px: u32) -> Rect {
    let min_d = min_px.max(28);
    let extra_w = min_d.saturating_sub(visual.width);
    let extra_h = min_d.saturating_sub(visual.height);
    Rect::new(
        visual.x - (extra_w / 2) as i32,
        visual.y - (extra_h / 2) as i32,
        visual.width + extra_w,
        visual.height + extra_h,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HapticKind {
    LightTap,
    Selection,
    LongPress,
    Warning,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StylusSample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub hovering: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragDropSession {
    pub payload_id: String,
    pub origin: (i32, i32),
    pub current: (i32, i32),
    pub accepted_drop_zone: Option<u64>,
}

/// Pull-to-refresh threshold state machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PullToRefresh {
    pub pull_px: u32,
    pub threshold_px: u32,
    pub refreshing: bool,
}

impl PullToRefresh {
    pub const fn new(threshold_px: u32) -> Self {
        Self { pull_px: 0, threshold_px: if threshold_px == 0 { 64 } else { threshold_px }, refreshing: false }
    }

    pub fn update(&mut self, drag_down_px: u32) -> bool {
        self.pull_px = drag_down_px;
        drag_down_px >= self.threshold_px
    }

    pub fn release(&mut self) -> bool {
        let trigger = !self.refreshing && self.pull_px >= self.threshold_px;
        self.pull_px = 0;
        if trigger {
            self.refreshing = true;
        }
        trigger
    }
}
