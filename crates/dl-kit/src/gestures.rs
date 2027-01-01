// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared DL Touch interaction layer wrapping `dl_core::{GestureArbiter, input, ScrollMomentum}`,
//! touch capability declarations, target sizing (`44px` min / `48px` preferred),
//! drag-and-drop operation state, shared touch text-selection state machine,
//! stylus metadata, and haptic hooks.

pub use dl_core::{
    DragDropOperation, GestureArbiter, GestureKind, GestureOwner, GestureState,
    InputDeviceCapabilities, InputDeviceEvent, InputDeviceInfo, InputSource, ScreenEdge,
    ScrollMomentum, StylusData, StylusTool, TouchGestureConfig, DEFAULT_DOUBLE_TAP_MS,
    DEFAULT_DRAG_THRESHOLD_PX, DEFAULT_EDGE_ZONE_PX, DEFAULT_LONG_PRESS_MS, DEFAULT_TOUCH_SLOP_PX,
    MAX_TOUCH_CONTACTS,
};
use dl_core::{Point, Rect};

/// Minimum standard logical touch target size (`44 × 44` logical px).
pub const TARGET_MIN_PX: u32 = 44;
/// Preferred frequently used logical touch target size (`48 × 48` logical px).
pub const MIN_TOUCH_TARGET_PX: u32 = 48;

/// Expands a small visual control rect symmetrically to meet touch target rules
/// without distorting the rendered visual bounds.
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

/// Bitflag capability declaration exposing which input & gesture modalities a
/// `dl-kit` component supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TouchCapabilities(u16);

impl TouchCapabilities {
    pub const NONE: Self = Self(0);
    pub const TAP: Self = Self(1 << 0);
    pub const DOUBLE_TAP: Self = Self(1 << 1);
    pub const LONG_PRESS: Self = Self(1 << 2);
    pub const DRAG_SOURCE: Self = Self(1 << 3);
    pub const DROP_TARGET: Self = Self(1 << 4);
    pub const SCROLL: Self = Self(1 << 5);
    pub const PINCH: Self = Self(1 << 6);
    pub const PAN: Self = Self(1 << 7);
    pub const ROTATE: Self = Self(1 << 8);
    pub const TEXT_SELECTION: Self = Self(1 << 9);
    pub const KEYBOARD: Self = Self(1 << 10);
    pub const POINTER: Self = Self(1 << 11);
    pub const A11Y_ACTION: Self = Self(1 << 12);

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    #[inline]
    pub const fn bits(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HapticKind {
    LightTap,
    Selection,
    LongPress,
    DragComplete,
    SnapPoint,
    Rejected,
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
    pub operation: DragDropOperation,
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
        Self::begin_with_op(
            payload_id,
            mime_type,
            origin,
            DragDropOperation::Move,
            touch_driven,
        )
    }

    pub fn begin_with_op(
        payload_id: impl Into<String>,
        mime_type: impl Into<String>,
        origin: (i32, i32),
        operation: DragDropOperation,
        touch_driven: bool,
    ) -> Self {
        Self {
            payload_id: payload_id.into(),
            mime_type: mime_type.into(),
            origin,
            current: origin,
            accepted_drop_zone: None,
            operation,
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

/// Active touch selection handle being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionHandleKind {
    Insertion,
    Start,
    End,
}

/// Shared touch text-selection helper consumable by `TextFieldComponent`,
/// `TextAreaComponent`, `dl-edit`, and future text editors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextTouchSelection {
    pub anchor: usize,
    pub cursor: usize,
    pub active_handle: Option<SelectionHandleKind>,
    pub toolbar_visible: bool,
    pub handle_hit_px: u32,
}

impl TextTouchSelection {
    pub const fn new() -> Self {
        Self {
            anchor: 0,
            cursor: 0,
            active_handle: None,
            toolbar_visible: false,
            handle_hit_px: TARGET_MIN_PX,
        }
    }

    pub fn place_caret(&mut self, byte_offset: usize) {
        self.anchor = byte_offset;
        self.cursor = byte_offset;
        self.active_handle = None;
        self.toolbar_visible = false;
    }

    /// Selects the Unicode word surrounding `byte_offset` (double-tap / long-press).
    pub fn select_word(&mut self, text: &str, byte_offset: usize) -> (usize, usize) {
        let clamped = floor_char_boundary(text, byte_offset.min(text.len()));
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut start = clamped;
        for (idx, ch) in text[..clamped].char_indices().rev() {
            if is_word(ch) {
                start = idx;
            } else {
                break;
            }
        }
        let mut end = clamped;
        for (idx, ch) in text[clamped..].char_indices() {
            if is_word(ch) {
                end = clamped + idx + ch.len_utf8();
            } else {
                break;
            }
        }
        self.anchor = start;
        self.cursor = end;
        self.toolbar_visible = start < end;
        (start, end)
    }

    pub fn selection_range(&self) -> (usize, usize) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    pub fn hit_test_handle(
        &self,
        pos: Point,
        start_pt: Point,
        end_pt: Point,
    ) -> Option<SelectionHandleKind> {
        let half = (self.handle_hit_px.max(TARGET_MIN_PX) / 2) as i32;
        let hit = |hp: Point| (pos.x - hp.x).abs() <= half && (pos.y - hp.y).abs() <= half;
        if self.anchor == self.cursor {
            return hit(end_pt).then_some(SelectionHandleKind::Insertion);
        }
        if hit(start_pt) {
            Some(SelectionHandleKind::Start)
        } else if hit(end_pt) {
            Some(SelectionHandleKind::End)
        } else {
            None
        }
    }

    pub fn update_handle(&mut self, new_offset: usize) {
        match self.active_handle {
            Some(SelectionHandleKind::Insertion) | None => {
                self.anchor = new_offset;
                self.cursor = new_offset;
            }
            Some(SelectionHandleKind::Start) => self.anchor = new_offset,
            Some(SelectionHandleKind::End) => self.cursor = new_offset,
        }
        self.toolbar_visible = self.anchor != self.cursor;
    }

    pub fn cancel_drag(&mut self) {
        self.active_handle = None;
    }

    /// Computes automatic edge-scroll velocity (logical px/step) during handle drag.
    pub fn edge_autoscroll(
        pointer_y: i32,
        viewport_top: i32,
        viewport_bottom: i32,
        zone_px: i32,
    ) -> i32 {
        let z = zone_px.max(12);
        if pointer_y < viewport_top + z {
            -((viewport_top + z - pointer_y).clamp(2, 24))
        } else if pointer_y > viewport_bottom - z {
            (pointer_y - (viewport_bottom - z)).clamp(2, 24)
        } else {
            0
        }
    }
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}
