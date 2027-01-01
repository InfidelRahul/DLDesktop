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

    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.cursor
    }

    pub fn select_all(&mut self, text: &str) {
        self.anchor = 0;
        self.cursor = text.len();
        self.active_handle = None;
        self.toolbar_visible = !text.is_empty();
    }

    /// Selects the Unicode grapheme-safe word surrounding `byte_offset`
    /// (preserving combining marks such as accents and Indic vowel signs).
    pub fn select_word(&mut self, text: &str, byte_offset: usize) -> (usize, usize) {
        let clamped = snap_to_grapheme_floor(text, byte_offset.min(text.len()));
        let is_word_cluster = |g: &str| {
            g.chars()
                .any(|c| c.is_alphanumeric() || c == '_' || is_combining_mark(c))
        };
        let bounds = grapheme_offsets(text);
        if bounds.len() < 2 {
            self.place_caret(0);
            return (0, 0);
        }
        // Locate cluster index containing `clamped` (or preceding cluster when at EOF).
        let mut idx = bounds
            .windows(2)
            .position(|w| clamped >= w[0] && clamped < w[1])
            .unwrap_or(bounds.len() - 2);
        // If user tapped whitespace immediately after a word, leave caret collapsed unless adjacent word?
        // Only expand when the tapped cluster is itself word-like.
        let cluster_at = |i: usize| &text[bounds[i]..bounds[i + 1]];
        if !is_word_cluster(cluster_at(idx)) {
            if idx > 0 && clamped == bounds[idx] && is_word_cluster(cluster_at(idx - 1)) {
                idx -= 1;
            } else {
                self.place_caret(bounds[idx]);
                return (bounds[idx], bounds[idx]);
            }
        }
        let mut start_i = idx;
        while start_i > 0 && is_word_cluster(cluster_at(start_i - 1)) {
            start_i -= 1;
        }
        let mut end_i = idx + 1;
        while end_i < bounds.len() - 1 && is_word_cluster(cluster_at(end_i)) {
            end_i += 1;
        }
        let start = bounds[start_i];
        let end = bounds[end_i];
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

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F // Combining Diacritical Marks
            | 0x0591..=0x05C7 // Hebrew marks
            | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 // Arabic marks
            | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963 // Devanagari marks
            | 0x1AB0..=0x1AFF // Combining Extended
            | 0x1DC0..=0x1DFF // Combining Supplement
            | 0x20D0..=0x20FF // Combining for Symbols
            | 0xFE20..=0xFE2F // Combining Half Marks
    )
}

#[cfg(feature = "shaping")]
pub fn grapheme_offsets(text: &str) -> Vec<usize> {
    dl_ui::text_engine::grapheme_boundaries(text)
}

#[cfg(not(feature = "shaping"))]
pub fn grapheme_offsets(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for (idx, ch) in text.char_indices() {
        if out.is_empty() || !is_combining_mark(ch) {
            out.push(idx);
        }
    }
    out.push(text.len());
    out
}

pub fn snap_to_grapheme_floor(text: &str, byte_offset: usize) -> usize {
    let clamped = floor_char_boundary(text, byte_offset);
    let bounds = grapheme_offsets(text);
    let mut best = 0;
    for b in bounds {
        if b <= clamped {
            best = b;
        } else {
            break;
        }
    }
    best
}
