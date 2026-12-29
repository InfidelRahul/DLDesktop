// SPDX-License-Identifier: MIT OR Apache-2.0
//! Touch-first gesture helpers wrapping `dl_core::GestureArbiter`, touch target
//! enforcement, drag-and-drop state, stylus pressure/hover, and haptic hooks.

use dl_core::Rect;
pub use dl_core::{GestureArbiter, GestureKind, GestureOwner, ScreenEdge};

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
    pub mime_type: String,
    pub origin: (i32, i32),
    pub current: (i32, i32),
    pub accepted_drop_zone: Option<u64>,
    pub touch_driven: bool,
    pub cancelled: bool,
}

impl DragDropSession {
    pub fn begin(
        payload_id: impl Into<String>,
        mime_type: impl Into<String>,
        origin: (i32, i32),
        touch_driven: bool,
    ) -> Self {
        Self {
            payload_id: payload_id.into(),
            mime_type: mime_type.into(),
            origin,
            current: origin,
            accepted_drop_zone: None,
            touch_driven,
            cancelled: false,
        }
    }

    pub fn update_position(&mut self, pos: (i32, i32)) {
        if !self.cancelled {
            self.current = pos;
        }
    }

    pub fn accepts_mime(&self, accepted_mimes: &[&str]) -> bool {
        !self.cancelled
            && accepted_mimes
                .iter()
                .any(|m| *m == self.mime_type || *m == "*/*")
    }

    pub fn offer_target(&mut self, target_id: u64, accepted_mimes: &[&str]) -> bool {
        if self.accepts_mime(accepted_mimes) {
            self.accepted_drop_zone = Some(target_id);
            true
        } else {
            self.accepted_drop_zone = None;
            false
        }
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.accepted_drop_zone = None;
    }

    pub fn finish(self) -> Option<(u64, String, String)> {
        if self.cancelled {
            return None;
        }
        self.accepted_drop_zone
            .map(|id| (id, self.mime_type, self.payload_id))
    }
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
        Self {
            pull_px: 0,
            threshold_px: if threshold_px == 0 { 64 } else { threshold_px },
            refreshing: false,
        }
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
