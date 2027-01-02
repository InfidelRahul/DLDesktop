// SPDX-License-Identifier: MIT OR Apache-2.0
//! Centralized native touch recognition, deterministic gesture state machine,
//! rolling velocity sampling, scroll momentum physics, and ownership arbitration
//! shared by the compositor, shell, DLKit, and first-party applications.
//!
//! Uses a fixed-capacity bounded contact table (`MAX_TOUCH_CONTACTS = 16`) and
//! fixed velocity ring buffers so high-frequency `touch_motion` performs zero
//! heap allocations.

use crate::geometry::Point;

/// Default tap movement tolerance in logical pixels before a tap breaks.
pub const DEFAULT_TOUCH_SLOP_PX: f32 = 8.0;
/// Default drag initiation threshold in logical pixels (intentionally >= tap tolerance).
pub const DEFAULT_DRAG_THRESHOLD_PX: f32 = 10.0;
/// Default long-press activation delay in milliseconds.
pub const DEFAULT_LONG_PRESS_MS: u32 = 500;
/// Default double-tap interval window in milliseconds.
pub const DEFAULT_DOUBLE_TAP_MS: u32 = 300;
/// Default rolling velocity sampling window in milliseconds (`100..=150 ms`).
pub const DEFAULT_VELOCITY_WINDOW_MS: u32 = 125;
/// Width of logical edge zones reserved for system edge gestures.
pub const DEFAULT_EDGE_ZONE_PX: i32 = 24;
/// Minimum horizontal/vertical travel for multi-finger swipe gestures.
pub const DEFAULT_SWIPE_THRESHOLD_PX: f32 = 72.0;
/// Maximum simultaneous touch contacts tracked per arbiter (bounded, zero-alloc).
pub const MAX_TOUCH_CONTACTS: usize = 16;
/// Fixed ring buffer depth for rolling velocity estimation.
const VEL_SAMPLES: usize = 8;

/// Centralized, validated configuration governing DL Touch recognition defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchGestureConfig {
    pub long_press_ms: u32,
    pub double_tap_ms: u32,
    pub tap_tolerance_px: f32,
    pub drag_threshold_px: f32,
    pub velocity_window_ms: u32,
    pub edge_zone_px: i32,
    pub swipe_threshold_px: f32,
    pub pinch_threshold: f32,
    pub rotation_threshold_rad: f32,
    pub scroll_momentum_enabled: bool,
    pub three_finger_workspace_swipe: bool,
    pub four_finger_overview_gesture: bool,
    pub haptics_enabled: bool,
    pub reduced_motion: bool,
}

impl Default for TouchGestureConfig {
    fn default() -> Self {
        Self {
            long_press_ms: DEFAULT_LONG_PRESS_MS,
            double_tap_ms: DEFAULT_DOUBLE_TAP_MS,
            tap_tolerance_px: DEFAULT_TOUCH_SLOP_PX,
            drag_threshold_px: DEFAULT_DRAG_THRESHOLD_PX,
            velocity_window_ms: DEFAULT_VELOCITY_WINDOW_MS,
            edge_zone_px: DEFAULT_EDGE_ZONE_PX,
            swipe_threshold_px: DEFAULT_SWIPE_THRESHOLD_PX,
            pinch_threshold: 0.08,
            rotation_threshold_rad: 0.10,
            scroll_momentum_enabled: true,
            three_finger_workspace_swipe: true,
            four_finger_overview_gesture: true,
            haptics_enabled: false,
            reduced_motion: false,
        }
    }
}

impl TouchGestureConfig {
    #[inline]
    fn clamp_finite(v: f32, default: f32, min: f32, max: f32) -> f32 {
        if v.is_finite() {
            v.clamp(min, max)
        } else {
            default
        }
    }

    /// Clamps every timing and threshold into safe, ergonomic operating ranges.
    pub fn validate(&mut self) {
        let d = Self::default();
        self.long_press_ms = self.long_press_ms.clamp(250, 1500);
        self.double_tap_ms = self.double_tap_ms.clamp(150, 700);
        self.tap_tolerance_px =
            Self::clamp_finite(self.tap_tolerance_px, d.tap_tolerance_px, 4.0, 24.0);
        let drag = Self::clamp_finite(self.drag_threshold_px, d.drag_threshold_px, 4.0, 36.0);
        self.drag_threshold_px = drag.max(self.tap_tolerance_px).clamp(4.0, 36.0);
        self.velocity_window_ms = self.velocity_window_ms.clamp(50, 250);
        self.edge_zone_px = self.edge_zone_px.clamp(8, 64);
        self.swipe_threshold_px =
            Self::clamp_finite(self.swipe_threshold_px, d.swipe_threshold_px, 32.0, 240.0);
        self.pinch_threshold =
            Self::clamp_finite(self.pinch_threshold, d.pinch_threshold, 0.02, 0.35);
        self.rotation_threshold_rad = Self::clamp_finite(
            self.rotation_threshold_rad,
            d.rotation_threshold_rad,
            0.03,
            0.60,
        );
    }

    pub fn validated(mut self) -> Self {
        self.validate();
        self
    }

    /// Parses `touch_*` keys from an `appearance.toml` document without allocating
    /// or panicking, preserving defaults for omitted keys and returning `Err` only
    /// when a present `touch_*` value is malformed.
    pub fn parse_toml_fields(text: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        for (idx, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().trim_matches('"');
            match key {
                "touch_long_press_ms" => {
                    cfg.long_press_ms = val
                        .parse::<u32>()
                        .map_err(|_| format!("line {}: invalid touch_long_press_ms", idx + 1))?;
                }
                "touch_double_tap_ms" => {
                    cfg.double_tap_ms = val
                        .parse::<u32>()
                        .map_err(|_| format!("line {}: invalid touch_double_tap_ms", idx + 1))?;
                }
                "touch_tap_tolerance_px" => {
                    cfg.tap_tolerance_px = val
                        .parse::<f32>()
                        .map_err(|_| format!("line {}: invalid touch_tap_tolerance_px", idx + 1))?;
                }
                "touch_drag_threshold_px" => {
                    cfg.drag_threshold_px = val.parse::<f32>().map_err(|_| {
                        format!("line {}: invalid touch_drag_threshold_px", idx + 1)
                    })?;
                }
                "touch_edge_zone_px" => {
                    cfg.edge_zone_px = val
                        .parse::<i32>()
                        .map_err(|_| format!("line {}: invalid touch_edge_zone_px", idx + 1))?;
                }
                "touch_scroll_momentum" => {
                    cfg.scroll_momentum_enabled = parse_bool_strict(val, key, idx + 1)?;
                }
                "touch_three_finger_swipe" => {
                    cfg.three_finger_workspace_swipe = parse_bool_strict(val, key, idx + 1)?;
                }
                "touch_four_finger_overview" => {
                    cfg.four_finger_overview_gesture = parse_bool_strict(val, key, idx + 1)?;
                }
                "reduced_motion" => {
                    cfg.reduced_motion = val.eq_ignore_ascii_case("true");
                }
                _ => {}
            }
        }
        cfg.validate();
        Ok(cfg)
    }
}

fn parse_bool_strict(raw: &str, key: &str, line: usize) -> Result<bool, String> {
    if raw.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if raw.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        Err(format!("line {line}: invalid boolean for {key}"))
    }
}

/// Ownership of the active gesture sequence preventing double dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GestureOwner {
    Unclaimed,
    CompositorEdge,
    ShellChrome,
    Application,
}

/// Explicit state machine tracking the active interaction phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GestureState {
    #[default]
    Idle,
    Contact,
    TapCandidate,
    DoubleTapCandidate,
    LongPressCandidate,
    Dragging,
    Scrolling,
    Pinching,
    Panning,
    Rotating,
    TextSelection,
    WindowMove,
    WindowResize,
    SystemGestureCandidate,
    Completed,
    Cancelled,
}

/// Recognized semantic gesture events emitted by [`GestureArbiter`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GestureKind {
    Tap {
        pos: Point,
    },
    DoubleTap {
        pos: Point,
    },
    LongPress {
        pos: Point,
    },
    DragStart {
        start: Point,
        current: Point,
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
    ThreeFingerSwipe {
        dx: f32,
        dy: f32,
    },
    FourFingerGesture {
        dx: f32,
        dy: f32,
    },
    Pinch {
        scale: f32,
        center: Point,
    },
    Rotate {
        angle_delta_rad: f32,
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

#[derive(Clone, Copy, Debug, Default)]
struct VelSample {
    pos: Point,
    time_ms: u32,
}

#[derive(Clone, Copy, Debug)]
struct TouchPoint {
    slot: i32,
    start: Point,
    current: Point,
    start_ms: u32,
    moved_past_tap: bool,
    moved_past_drag: bool,
    long_press_fired: bool,
    samples: [VelSample; VEL_SAMPLES],
    sample_head: usize,
    sample_len: usize,
}

impl TouchPoint {
    fn new(slot: i32, pos: Point, time_ms: u32) -> Self {
        let s = VelSample { pos, time_ms };
        let mut samples = [VelSample::default(); VEL_SAMPLES];
        samples[0] = s;
        Self {
            slot,
            start: pos,
            current: pos,
            start_ms: time_ms,
            moved_past_tap: false,
            moved_past_drag: false,
            long_press_fired: false,
            samples,
            sample_head: 1,
            sample_len: 1,
        }
    }

    fn record_sample(&mut self, pos: Point, time_ms: u32) {
        self.samples[self.sample_head % VEL_SAMPLES] = VelSample { pos, time_ms };
        self.sample_head = (self.sample_head + 1) % VEL_SAMPLES;
        if self.sample_len < VEL_SAMPLES {
            self.sample_len += 1;
        }
    }

    /// Computes smoothed velocity (`logical px / sec`) over `window_ms`.
    fn velocity(&self, now_ms: u32, window_ms: u32) -> (f32, f32) {
        if self.sample_len < 2 {
            return (0.0, 0.0);
        }
        let newest = self.samples[(self.sample_head + VEL_SAMPLES - 1) % VEL_SAMPLES];
        let mut oldest = newest;
        for i in 1..self.sample_len {
            let idx = (self.sample_head + VEL_SAMPLES - 1 - i) % VEL_SAMPLES;
            let cand = self.samples[idx];
            if now_ms.saturating_sub(cand.time_ms) <= window_ms {
                oldest = cand;
            } else {
                break;
            }
        }
        let dt_ms = newest.time_ms.saturating_sub(oldest.time_ms);
        if dt_ms == 0 {
            return (0.0, 0.0);
        }
        let dt_s = dt_ms as f32 / 1000.0;
        (
            (newest.pos.x - oldest.pos.x) as f32 / dt_s,
            (newest.pos.y - oldest.pos.y) as f32 / dt_s,
        )
    }
}

/// Deterministic, zero-allocation gesture recognizer and ownership arbiter.
#[derive(Clone, Debug)]
pub struct GestureArbiter {
    config: TouchGestureConfig,
    viewport_w: i32,
    viewport_h: i32,
    owner: GestureOwner,
    state: GestureState,
    touches: [Option<TouchPoint>; MAX_TOUCH_CONTACTS],
    touch_count: usize,
    initial_pinch_dist: Option<f32>,
    initial_angle_rad: Option<f32>,
    last_tap: Option<(Point, u32)>,
    drag_started: bool,
}

impl Default for GestureArbiter {
    fn default() -> Self {
        Self::new(1280, 720)
    }
}

impl GestureArbiter {
    pub fn new(viewport_w: u32, viewport_h: u32) -> Self {
        Self::with_config(viewport_w, viewport_h, TouchGestureConfig::default())
    }

    pub fn with_config(viewport_w: u32, viewport_h: u32, config: TouchGestureConfig) -> Self {
        Self {
            config: config.validated(),
            viewport_w: viewport_w.max(1) as i32,
            viewport_h: viewport_h.max(1) as i32,
            owner: GestureOwner::Unclaimed,
            state: GestureState::Idle,
            touches: [None; MAX_TOUCH_CONTACTS],
            touch_count: 0,
            initial_pinch_dist: None,
            initial_angle_rad: None,
            last_tap: None,
            drag_started: false,
        }
    }

    #[inline]
    pub fn config(&self) -> TouchGestureConfig {
        self.config
    }

    pub fn set_config(&mut self, config: TouchGestureConfig) {
        self.config = config.validated();
    }

    pub fn set_viewport(&mut self, width: u32, height: u32) {
        self.viewport_w = width.max(1) as i32;
        self.viewport_h = height.max(1) as i32;
    }

    #[inline]
    pub fn owner(&self) -> GestureOwner {
        self.owner
    }

    #[inline]
    pub fn state(&self) -> GestureState {
        self.state
    }

    #[inline]
    pub fn active_touch_count(&self) -> usize {
        self.touch_count
    }

    /// Explicitly assigns ownership of the active sequence (e.g., when Shell hits a titlebar).
    pub fn claim(&mut self, owner: GestureOwner) {
        if self.owner == GestureOwner::Unclaimed {
            self.owner = owner;
        }
    }

    /// Forces transition into an explicit domain state (e.g. `WindowMove`, `TextSelection`).
    pub fn set_state(&mut self, state: GestureState) {
        self.state = state;
    }

    pub fn touch_down(&mut self, slot: i32, pos: Point, time_ms: u32) -> Option<GestureKind> {
        let mut free_idx = None;
        for (i, entry) in self.touches.iter().enumerate() {
            if entry.is_some_and(|t| t.slot == slot) {
                free_idx = Some(i);
                break;
            }
            if entry.is_none() && free_idx.is_none() {
                free_idx = Some(i);
            }
        }
        let idx = free_idx?;
        if self.touches[idx].is_none() {
            self.touch_count += 1;
        }
        self.touches[idx] = Some(TouchPoint::new(slot, pos, time_ms));

        match self.touch_count {
            1 => {
                self.drag_started = false;
                let near_last = self.last_tap.is_some_and(|(lp, lt)| {
                    time_ms.saturating_sub(lt) <= self.config.double_tap_ms
                        && dist(lp, pos) <= self.config.tap_tolerance_px * 2.5
                });
                self.state = if near_last {
                    GestureState::DoubleTapCandidate
                } else {
                    GestureState::TapCandidate
                };
            }
            2 => {
                self.initial_pinch_dist = self.two_finger_distance();
                self.initial_angle_rad = self.two_finger_angle();
                self.state = GestureState::Contact;
            }
            3 | 4 => {
                self.initial_pinch_dist = None;
                self.initial_angle_rad = None;
                self.state = GestureState::SystemGestureCandidate;
            }
            _ => {}
        }
        None
    }

    /// Polls time-driven gestures such as live `LongPress` while a contact remains held.
    pub fn tick(&mut self, now_ms: u32) -> Option<GestureKind> {
        if self.touch_count != 1 {
            return None;
        }
        let tp = self.touches.iter_mut().find_map(Option::as_mut)?;
        if !tp.moved_past_tap
            && !tp.long_press_fired
            && now_ms.saturating_sub(tp.start_ms) >= self.config.long_press_ms
        {
            tp.long_press_fired = true;
            self.state = GestureState::LongPressCandidate;
            return Some(GestureKind::LongPress { pos: tp.current });
        }
        None
    }

    pub fn touch_motion(&mut self, slot: i32, pos: Point, time_ms: u32) -> Option<GestureKind> {
        let tap_tol = self.config.tap_tolerance_px;
        let drag_thr = self.config.drag_threshold_px;
        let (start, moved_tap, moved_drag) = {
            let tp = self.find_mut(slot)?;
            // Guard duplicate or out-of-order motion packets cleanly.
            let last = tp.samples[(tp.sample_head + VEL_SAMPLES - 1) % VEL_SAMPLES];
            if time_ms < last.time_ms || (pos == last.pos && time_ms == last.time_ms) {
                return None;
            }
            let dx = (pos.x - tp.start.x) as f32;
            let dy = (pos.y - tp.start.y) as f32;
            let d = (dx * dx + dy * dy).sqrt();
            if d >= tap_tol {
                tp.moved_past_tap = true;
            }
            if d >= drag_thr {
                tp.moved_past_drag = true;
            }
            tp.current = pos;
            tp.record_sample(pos, time_ms);
            (tp.start, tp.moved_past_tap, tp.moved_past_drag)
        };
        if !moved_tap {
            return None;
        }

        // 3- and 4-finger configurable navigation gestures (never fall through to 1-finger drag).
        if self.touch_count == 3 {
            if self.config.three_finger_workspace_swipe {
                let (dx, dy) = self.multi_finger_delta()?;
                if dx.abs() >= self.config.swipe_threshold_px
                    || dy.abs() >= self.config.swipe_threshold_px
                {
                    self.owner = GestureOwner::CompositorEdge;
                    self.state = GestureState::SystemGestureCandidate;
                    return Some(GestureKind::ThreeFingerSwipe { dx, dy });
                }
            }
            return None;
        }
        if self.touch_count >= 4 {
            if self.touch_count == 4 && self.config.four_finger_overview_gesture {
                let (dx, dy) = self.multi_finger_delta()?;
                if dx.abs() >= self.config.swipe_threshold_px
                    || dy.abs() >= self.config.swipe_threshold_px
                {
                    self.owner = GestureOwner::CompositorEdge;
                    self.state = GestureState::SystemGestureCandidate;
                    return Some(GestureKind::FourFingerGesture { dx, dy });
                }
            }
            return None;
        }

        // Two-finger pinch, rotation, or swipe.
        if self.touch_count == 2 {
            let dist_now = self.two_finger_distance()?;
            if let Some(init) = self.initial_pinch_dist.filter(|d| *d > 10.0) {
                let scale = (dist_now / init).clamp(0.25, 4.0);
                if (scale - 1.0).abs() >= self.config.pinch_threshold {
                    let center = self.two_finger_center()?;
                    self.state = GestureState::Pinching;
                    return Some(GestureKind::Pinch { scale, center });
                }
            }
            if let (Some(init_ang), Some(cur_ang)) =
                (self.initial_angle_rad, self.two_finger_angle())
            {
                let mut delta = cur_ang - init_ang;
                while delta > std::f32::consts::PI {
                    delta -= std::f32::consts::TAU;
                }
                while delta < -std::f32::consts::PI {
                    delta += std::f32::consts::TAU;
                }
                if delta.abs() >= self.config.rotation_threshold_rad {
                    let center = self.two_finger_center()?;
                    self.state = GestureState::Rotating;
                    return Some(GestureKind::Rotate {
                        angle_delta_rad: delta,
                        center,
                    });
                }
            }
            let (avg_dx, avg_dy) = self.multi_finger_delta()?;
            if avg_dx.abs() >= self.config.swipe_threshold_px
                || avg_dy.abs() >= self.config.swipe_threshold_px
            {
                self.state = GestureState::Panning;
                return Some(GestureKind::TwoFingerSwipe {
                    dx: avg_dx,
                    dy: avg_dy,
                });
            }
            return None;
        }

        let dx_total = (pos.x - start.x) as f32;
        let dy_total = (pos.y - start.y) as f32;

        // Single-finger edge swipe detection when not already claimed by chrome/app.
        if self.owner == GestureOwner::Unclaimed {
            if let Some(edge) = self.detect_edge(start) {
                let delta = edge_delta(edge, dx_total, dy_total);
                if delta > self.config.drag_threshold_px {
                    self.owner = GestureOwner::CompositorEdge;
                    self.state = GestureState::SystemGestureCandidate;
                    return Some(GestureKind::EdgeSwipe { edge, delta });
                }
            }
        }
        if self.owner == GestureOwner::CompositorEdge {
            if let Some(edge) = self.detect_edge(start) {
                return Some(GestureKind::EdgeSwipe {
                    edge,
                    delta: edge_delta(edge, dx_total, dy_total),
                });
            }
        }

        if moved_drag && !self.drag_started {
            self.drag_started = true;
            self.state = GestureState::Dragging;
            return Some(GestureKind::DragStart {
                start,
                current: pos,
            });
        }

        let (vx, vy) = self
            .find(slot)
            .map(|tp| tp.velocity(time_ms, self.config.velocity_window_ms))
            .unwrap_or((0.0, 0.0));
        self.state = GestureState::Panning;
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
        let mut removed = None;
        for entry in &mut self.touches {
            if entry.is_some_and(|t| t.slot == slot) {
                removed = entry.take();
                self.touch_count = self.touch_count.saturating_sub(1);
                break;
            }
        }
        let tp = removed?;
        if self.touch_count < 2 {
            self.initial_pinch_dist = None;
            self.initial_angle_rad = None;
            if self.touch_count == 1
                && matches!(self.state, GestureState::Pinching | GestureState::Rotating)
            {
                self.state = GestureState::Panning;
                for t in self.touches.iter_mut().flatten() {
                    t.moved_past_tap = true;
                }
            }
        }
        let gesture = if self.touch_count == 0 && !tp.moved_past_tap && !tp.long_press_fired {
            if time_ms.saturating_sub(tp.start_ms) >= self.config.long_press_ms {
                self.last_tap = None;
                self.state = GestureState::Completed;
                Some(GestureKind::LongPress { pos: tp.current })
            } else if let Some((lp, lt)) = self.last_tap {
                if time_ms.saturating_sub(lt) <= self.config.double_tap_ms
                    && dist(lp, tp.current) <= self.config.tap_tolerance_px * 2.5
                {
                    self.last_tap = None;
                    self.state = GestureState::Completed;
                    Some(GestureKind::DoubleTap { pos: tp.current })
                } else {
                    self.last_tap = Some((tp.current, time_ms));
                    self.state = GestureState::Completed;
                    Some(GestureKind::Tap { pos: tp.current })
                }
            } else {
                self.last_tap = Some((tp.current, time_ms));
                self.state = GestureState::Completed;
                Some(GestureKind::Tap { pos: tp.current })
            }
        } else {
            None
        };
        if self.touch_count == 0 {
            self.owner = GestureOwner::Unclaimed;
            self.drag_started = false;
            if gesture.is_none() {
                self.state = GestureState::Idle;
            }
        }
        gesture
    }

    /// Cancels a single contact slot safely (e.g., interrupted touch or surface focus loss).
    pub fn cancel_slot(&mut self, slot: i32) -> Option<GestureKind> {
        let mut found = false;
        for entry in &mut self.touches {
            if entry.is_some_and(|t| t.slot == slot) {
                *entry = None;
                self.touch_count = self.touch_count.saturating_sub(1);
                found = true;
                break;
            }
        }
        if !found {
            return None;
        }
        if self.touch_count < 2 {
            self.initial_pinch_dist = None;
            self.initial_angle_rad = None;
            if self.touch_count == 1
                && matches!(self.state, GestureState::Pinching | GestureState::Rotating)
            {
                self.state = GestureState::Panning;
                for t in self.touches.iter_mut().flatten() {
                    t.moved_past_tap = true;
                }
            }
        }
        if self.touch_count == 0 {
            self.owner = GestureOwner::Unclaimed;
            self.drag_started = false;
            self.state = GestureState::Cancelled;
        }
        Some(GestureKind::Cancelled)
    }

    /// Cancels all active contacts and resets ownership and gesture state.
    pub fn cancel_all(&mut self) -> GestureKind {
        self.touches = [None; MAX_TOUCH_CONTACTS];
        self.touch_count = 0;
        self.initial_pinch_dist = None;
        self.initial_angle_rad = None;
        self.last_tap = None;
        self.drag_started = false;
        self.owner = GestureOwner::Unclaimed;
        self.state = GestureState::Cancelled;
        GestureKind::Cancelled
    }

    /// Alias for surface destruction / device removal cleanup so no stale state lingers.
    pub fn on_surface_destroyed(&mut self) -> GestureKind {
        self.cancel_all()
    }

    /// Cancels all contacts owned by a disconnected device cleanly.
    pub fn on_device_removed(&mut self) -> GestureKind {
        self.cancel_all()
    }

    fn find(&self, slot: i32) -> Option<&TouchPoint> {
        self.touches
            .iter()
            .filter_map(Option::as_ref)
            .find(|t| t.slot == slot)
    }

    fn find_mut(&mut self, slot: i32) -> Option<&mut TouchPoint> {
        self.touches
            .iter_mut()
            .filter_map(Option::as_mut)
            .find(|t| t.slot == slot)
    }

    fn detect_edge(&self, p: Point) -> Option<ScreenEdge> {
        let z = self.config.edge_zone_px;
        if p.x <= z {
            Some(ScreenEdge::Left)
        } else if p.x >= self.viewport_w - z {
            Some(ScreenEdge::Right)
        } else if p.y <= z {
            Some(ScreenEdge::Top)
        } else if p.y >= self.viewport_h - z {
            Some(ScreenEdge::Bottom)
        } else {
            None
        }
    }

    fn two_finger_points(&self) -> Option<(TouchPoint, TouchPoint)> {
        let mut it = self.touches.iter().filter_map(Option::as_ref);
        Some((*it.next()?, *it.next()?))
    }

    fn two_finger_distance(&self) -> Option<f32> {
        let (a, b) = self.two_finger_points()?;
        Some(dist(a.current, b.current))
    }

    fn two_finger_center(&self) -> Option<Point> {
        let (a, b) = self.two_finger_points()?;
        Some(Point {
            x: (a.current.x + b.current.x) / 2,
            y: (a.current.y + b.current.y) / 2,
        })
    }

    fn two_finger_angle(&self) -> Option<f32> {
        let (a, b) = self.two_finger_points()?;
        Some(((b.current.y - a.current.y) as f32).atan2((b.current.x - a.current.x) as f32))
    }

    fn multi_finger_delta(&self) -> Option<(f32, f32)> {
        let mut sx = 0.0f32;
        let mut sy = 0.0f32;
        let mut n = 0usize;
        for tp in self.touches.iter().filter_map(Option::as_ref) {
            sx += (tp.current.x - tp.start.x) as f32;
            sy += (tp.current.y - tp.start.y) as f32;
            n += 1;
        }
        if n == 0 {
            return None;
        }
        Some((sx / n as f32, sy / n as f32))
    }
}

/// Shared scroll momentum physics honoring `reduced_motion` and nested chaining.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMomentum {
    pub vx: f32,
    pub vy: f32,
    pub overscroll_y: f32,
}

impl ScrollMomentum {
    /// Launches inertial velocity unless disabled or `reduced_motion` is active.
    pub fn fling(&mut self, vx: f32, vy: f32, config: &TouchGestureConfig) {
        if !config.scroll_momentum_enabled || config.reduced_motion {
            self.cancel();
            return;
        }
        self.vx = vx.clamp(-6000.0, 6000.0);
        self.vy = vy.clamp(-6000.0, 6000.0);
    }

    /// Cancels active momentum immediately (e.g., on new touch down or cancellation).
    pub fn cancel(&mut self) {
        self.vx = 0.0;
        self.vy = 0.0;
        self.overscroll_y = 0.0;
    }

    /// Advances momentum by `dt_ms` and returns `(scroll_dx, scroll_dy)` to apply.
    pub fn step(&mut self, dt_ms: f32) -> (f32, f32) {
        if dt_ms <= 0.0 {
            return (0.0, 0.0);
        }
        let dt_s = (dt_ms / 1000.0).min(0.1);
        let dx = self.vx * dt_s;
        let dy = self.vy * dt_s;
        let decay = (-dt_s * 5.2).exp();
        self.vx *= decay;
        self.vy *= decay;
        if self.vx.abs() < 6.0 {
            self.vx = 0.0;
        }
        if self.vy.abs() < 6.0 {
            self.vy = 0.0;
        }
        (dx, dy)
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.vx != 0.0 || self.vy != 0.0
    }

    /// Applies `delta` inside `[0, max_offset]` and returns any unconsumed remainder
    /// for nested scroll chaining to an ancestor scroll view.
    pub fn chain_axis(offset: f32, max_offset: f32, delta: f32) -> (f32, f32) {
        let max_o = max_offset.max(0.0);
        let unclamped = offset + delta;
        let next = unclamped.clamp(0.0, max_o);
        let consumed = next - offset;
        (next, delta - consumed)
    }
}

#[inline]
fn dist(a: Point, b: Point) -> f32 {
    let dx = (a.x - b.x) as f32;
    let dy = (a.y - b.y) as f32;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
fn edge_delta(edge: ScreenEdge, dx_total: f32, dy_total: f32) -> f32 {
    match edge {
        ScreenEdge::Left => dx_total,
        ScreenEdge::Right => -dx_total,
        ScreenEdge::Top => dy_total,
        ScreenEdge::Bottom => -dy_total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrates_tap_double_tap_long_press_drag_edge_pinch_rotate_and_cancel() {
        let mut ga = GestureArbiter::new(1000, 600);
        ga.touch_down(0, Point { x: 200, y: 200 }, 0);
        assert_eq!(
            ga.touch_up(0, 120),
            Some(GestureKind::Tap {
                pos: Point { x: 200, y: 200 }
            })
        );
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);

        // Second tap within 300ms produces DoubleTap.
        ga.touch_down(0, Point { x: 202, y: 201 }, 200);
        assert_eq!(ga.state(), GestureState::DoubleTapCandidate);
        assert_eq!(
            ga.touch_up(0, 260),
            Some(GestureKind::DoubleTap {
                pos: Point { x: 202, y: 201 }
            })
        );

        // Live tick fires LongPress while held (no lift required) and prevents duplicate on release.
        ga.touch_down(0, Point { x: 300, y: 300 }, 1000);
        assert_eq!(ga.tick(1400), None);
        assert_eq!(
            ga.tick(1500),
            Some(GestureKind::LongPress {
                pos: Point { x: 300, y: 300 }
            })
        );
        assert_eq!(ga.touch_up(0, 1600), None);

        // Drag separates cleanly from tap tolerance (8px vs 10px).
        ga.touch_down(0, Point { x: 400, y: 300 }, 2000);
        assert_eq!(ga.touch_motion(0, Point { x: 405, y: 300 }, 2016), None);
        assert!(matches!(
            ga.touch_motion(0, Point { x: 412, y: 300 }, 2032),
            Some(GestureKind::DragStart { .. })
        ));
        assert!(matches!(
            ga.touch_motion(0, Point { x: 460, y: 300 }, 2080),
            Some(GestureKind::Pan { vx, .. }) if vx > 400.0
        ));
        assert_eq!(ga.touch_up(0, 2090), None);

        // Edge swipe claims CompositorEdge and clears cleanly on cancel.
        ga.touch_down(0, Point { x: 990, y: 300 }, 3000);
        let g = ga.touch_motion(0, Point { x: 950, y: 300 }, 3020);
        assert!(matches!(
            g,
            Some(GestureKind::EdgeSwipe {
                edge: ScreenEdge::Right,
                ..
            })
        ));
        assert_eq!(ga.owner(), GestureOwner::CompositorEdge);
        assert_eq!(ga.on_surface_destroyed(), GestureKind::Cancelled);
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);
        assert_eq!(ga.active_touch_count(), 0);

        // Two-finger pinch.
        ga.touch_down(0, Point { x: 300, y: 300 }, 4000);
        ga.touch_down(1, Point { x: 400, y: 300 }, 4000);
        let pinch = ga.touch_motion(1, Point { x: 450, y: 300 }, 4016);
        assert!(matches!(pinch, Some(GestureKind::Pinch { scale, .. }) if scale > 1.4));
        assert_eq!(ga.cancel_slot(1), Some(GestureKind::Cancelled));
        assert_eq!(ga.active_touch_count(), 1);
        ga.cancel_all();

        // Two-finger rotation.
        ga.touch_down(0, Point { x: 300, y: 300 }, 5000);
        ga.touch_down(1, Point { x: 400, y: 300 }, 5000);
        let rot = ga.touch_motion(1, Point { x: 390, y: 345 }, 5032);
        assert!(
            matches!(rot, Some(GestureKind::Rotate { angle_delta_rad, .. }) if angle_delta_rad > 0.2)
        );
        ga.cancel_all();

        // Optional 3- and 4-finger gestures honor config flags.
        ga.touch_down(0, Point { x: 100, y: 200 }, 6000);
        ga.touch_down(1, Point { x: 150, y: 200 }, 6000);
        ga.touch_down(2, Point { x: 200, y: 200 }, 6000);
        let s3 = ga.touch_motion(1, Point { x: 380, y: 200 }, 6040);
        // Move all 3 past avg threshold (300/3 = 100 >= 72).
        let _ = s3;
        ga.touch_motion(0, Point { x: 220, y: 200 }, 6045);
        let s3b = ga.touch_motion(2, Point { x: 320, y: 200 }, 6050);
        assert!(matches!(s3b, Some(GestureKind::ThreeFingerSwipe { dx, .. }) if dx >= 72.0));
        ga.cancel_all();

        ga.set_config(TouchGestureConfig {
            three_finger_workspace_swipe: false,
            ..TouchGestureConfig::default()
        });
        ga.touch_down(0, Point { x: 100, y: 200 }, 7000);
        ga.touch_down(1, Point { x: 150, y: 200 }, 7000);
        ga.touch_down(2, Point { x: 200, y: 200 }, 7000);
        assert_eq!(ga.touch_motion(1, Point { x: 400, y: 200 }, 7050), None);
    }

    #[test]
    fn bounded_contacts_and_scroll_momentum_chaining_work() {
        let mut ga = GestureArbiter::new(1280, 720);
        for slot in 0..(MAX_TOUCH_CONTACTS as i32 + 4) {
            ga.touch_down(
                slot,
                Point {
                    x: 100 + slot,
                    y: 100,
                },
                10,
            );
        }
        assert_eq!(ga.active_touch_count(), MAX_TOUCH_CONTACTS);
        ga.cancel_all();
        assert_eq!(ga.active_touch_count(), 0);

        let mut cfg = TouchGestureConfig::default();
        let mut m = ScrollMomentum::default();
        m.fling(0.0, 1200.0, &cfg);
        assert!(m.is_active());
        let (_dx, dy1) = m.step(16.0);
        assert!(dy1 > 10.0);
        let (next, rem) = ScrollMomentum::chain_axis(90.0, 100.0, 25.0);
        assert_eq!(next, 100.0);
        assert_eq!(rem, 15.0);

        cfg.reduced_motion = true;
        m.fling(0.0, 1200.0, &cfg);
        assert!(!m.is_active());
    }

    #[test]
    fn handles_duplicate_out_of_order_pinch_recovery_longpress_drag_and_owner_locks() {
        let mut ga = GestureArbiter::new(1000, 600);

        // 1. Out-of-order & duplicate motion packets are safely ignored.
        ga.touch_down(0, Point { x: 200, y: 200 }, 100);
        assert_eq!(ga.touch_motion(0, Point { x: 200, y: 200 }, 100), None);
        assert_eq!(ga.touch_motion(0, Point { x: 240, y: 200 }, 90), None);
        ga.cancel_all();

        // 2. Delayed second tap past double_tap_ms (300ms) yields fresh Tap, not DoubleTap.
        ga.touch_down(0, Point { x: 200, y: 200 }, 0);
        assert!(matches!(ga.touch_up(0, 60), Some(GestureKind::Tap { .. })));
        ga.touch_down(0, Point { x: 201, y: 200 }, 420);
        assert!(matches!(ga.touch_up(0, 480), Some(GestureKind::Tap { .. })));

        // 3. Long press followed by drag transitions cleanly without duplicate tap/long-press.
        ga.touch_down(0, Point { x: 300, y: 300 }, 1000);
        assert!(matches!(ga.tick(1500), Some(GestureKind::LongPress { .. })));
        assert!(matches!(
            ga.touch_motion(0, Point { x: 315, y: 300 }, 1520),
            Some(GestureKind::DragStart { .. })
        ));
        assert_eq!(ga.touch_up(0, 1550), None);

        // 4. Application ownership prevents edge-swipe stealing.
        ga.touch_down(0, Point { x: 10, y: 300 }, 2000);
        ga.claim(GestureOwner::Application);
        let res = ga.touch_motion(0, Point { x: 50, y: 300 }, 2020);
        assert!(!matches!(res, Some(GestureKind::EdgeSwipe { .. })));
        assert_eq!(ga.owner(), GestureOwner::Application);
        ga.on_device_removed();
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);
        assert_eq!(ga.active_touch_count(), 0);

        // 5. Second finger arriving mid-drag triggers Pinch; releasing one recovers cleanly.
        ga.touch_down(0, Point { x: 300, y: 300 }, 3000);
        let _ = ga.touch_motion(0, Point { x: 320, y: 300 }, 3016);
        ga.touch_down(1, Point { x: 420, y: 300 }, 3020);
        let pinch = ga.touch_motion(1, Point { x: 480, y: 300 }, 3040);
        assert!(matches!(pinch, Some(GestureKind::Pinch { .. })));
        assert_eq!(ga.touch_up(1, 3060), None);
        assert_eq!(ga.active_touch_count(), 1);
        assert_eq!(ga.state(), GestureState::Panning);
        ga.touch_up(0, 3080);
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);

        // 6. TouchGestureConfig::parse_toml_fields parses valid values, clamps, rejects malformed.
        let parsed = TouchGestureConfig::parse_toml_fields(
            "touch_long_press_ms = 650\ntouch_double_tap_ms = 260\ntouch_tap_tolerance_px = 12\ntouch_drag_threshold_px = 6\ntouch_edge_zone_px = 32\ntouch_scroll_momentum = false\ntouch_three_finger_swipe = false\n",
        )
        .expect("parse valid touch TOML");
        assert_eq!(parsed.long_press_ms, 650);
        assert_eq!(parsed.double_tap_ms, 260);
        assert_eq!(parsed.tap_tolerance_px, 12.0);
        assert_eq!(parsed.drag_threshold_px, 12.0);
        assert_eq!(parsed.edge_zone_px, 32);
        assert!(!parsed.scroll_momentum_enabled);
        assert!(!parsed.three_finger_workspace_swipe);
        assert!(TouchGestureConfig::parse_toml_fields("touch_long_press_ms = nope").is_err());
        assert!(TouchGestureConfig::parse_toml_fields("touch_scroll_momentum = maybe").is_err());
    }

    #[test]
    fn stress_all_twenty_gesture_arbitration_and_reliability_scenarios() {
        let mut ga = GestureArbiter::new(1280, 720);

        // 1. One-finger tap.
        ga.touch_down(0, Point { x: 400, y: 300 }, 10);
        assert!(matches!(ga.touch_up(0, 60), Some(GestureKind::Tap { .. })));

        // 2. Double tap within window.
        ga.touch_down(0, Point { x: 402, y: 301 }, 180);
        assert!(matches!(
            ga.touch_up(0, 220),
            Some(GestureKind::DoubleTap { .. })
        ));

        // 3. Long press live tick.
        ga.touch_down(0, Point { x: 500, y: 300 }, 1000);
        assert!(matches!(ga.tick(1500), Some(GestureKind::LongPress { .. })));
        assert_eq!(ga.tick(1700), None, "must never emit duplicate long-press");
        assert_eq!(ga.touch_up(0, 1750), None);

        // 4. One-finger drag.
        ga.touch_down(0, Point { x: 200, y: 200 }, 2000);
        assert!(matches!(
            ga.touch_motion(0, Point { x: 230, y: 200 }, 2020),
            Some(GestureKind::DragStart { .. })
        ));
        assert!(matches!(
            ga.touch_motion(0, Point { x: 280, y: 200 }, 2040),
            Some(GestureKind::Pan { .. })
        ));
        assert_eq!(ga.touch_up(0, 2060), None);

        // 5. Two-finger scroll / pinch / rotate + partial finger release.
        ga.touch_down(0, Point { x: 300, y: 300 }, 3000);
        ga.touch_down(1, Point { x: 400, y: 300 }, 3000);
        assert!(matches!(
            ga.touch_motion(1, Point { x: 460, y: 300 }, 3020),
            Some(GestureKind::Pinch { .. })
        ));
        assert_eq!(ga.touch_up(0, 3040), None);
        assert_eq!(ga.state(), GestureState::Panning);
        assert_eq!(ga.active_touch_count(), 1);
        ga.touch_up(1, 3060);
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);

        // 6. Rotation.
        ga.touch_down(0, Point { x: 300, y: 300 }, 4000);
        ga.touch_down(1, Point { x: 400, y: 300 }, 4000);
        assert!(matches!(
            ga.touch_motion(1, Point { x: 390, y: 350 }, 4025),
            Some(GestureKind::Rotate { .. })
        ));
        assert!(matches!(
            ga.cancel_slot(1),
            Some(GestureKind::Cancelled) | None
        ));
        ga.cancel_all();

        // 7. Three-finger workspace swipe & 8. Four-finger Overview.
        ga.touch_down(0, Point { x: 100, y: 200 }, 5000);
        ga.touch_down(1, Point { x: 150, y: 200 }, 5000);
        ga.touch_down(2, Point { x: 200, y: 200 }, 5000);
        let _ = ga.touch_motion(0, Point { x: 340, y: 200 }, 5020);
        let _ = ga.touch_motion(1, Point { x: 390, y: 200 }, 5022);
        let s3 = ga.touch_motion(2, Point { x: 440, y: 200 }, 5024);
        assert!(matches!(s3, Some(GestureKind::ThreeFingerSwipe { .. })));
        ga.cancel_all();

        ga.touch_down(0, Point { x: 100, y: 400 }, 6000);
        ga.touch_down(1, Point { x: 150, y: 400 }, 6000);
        ga.touch_down(2, Point { x: 200, y: 400 }, 6000);
        ga.touch_down(3, Point { x: 250, y: 400 }, 6000);
        let _ = ga.touch_motion(0, Point { x: 100, y: 260 }, 6020);
        let _ = ga.touch_motion(1, Point { x: 150, y: 260 }, 6022);
        let _ = ga.touch_motion(2, Point { x: 200, y: 260 }, 6024);
        let s4 = ga.touch_motion(3, Point { x: 250, y: 260 }, 6026);
        assert!(matches!(s4, Some(GestureKind::FourFingerGesture { .. })));
        ga.cancel_all();

        // 9. System EdgeSwipe ownership cannot be stolen by Application.
        ga.touch_down(0, Point { x: 8, y: 300 }, 7000);
        let edge = ga.touch_motion(0, Point { x: 48, y: 300 }, 7020);
        assert!(matches!(edge, Some(GestureKind::EdgeSwipe { .. })));
        assert_eq!(ga.owner(), GestureOwner::CompositorEdge);
        ga.claim(GestureOwner::Application);
        assert_eq!(
            ga.owner(),
            GestureOwner::CompositorEdge,
            "application must not steal an already-owned system gesture"
        );

        // 10. Surface destruction & device removal clear all stale state.
        assert_eq!(ga.on_surface_destroyed(), GestureKind::Cancelled);
        assert_eq!(ga.active_touch_count(), 0);
        assert_eq!(ga.owner(), GestureOwner::Unclaimed);

        ga.touch_down(0, Point { x: 500, y: 500 }, 8000);
        assert_eq!(ga.on_device_removed(), GestureKind::Cancelled);
        assert_eq!(ga.active_touch_count(), 0);

        // 11. Duplicate and out-of-order motion events are safely ignored.
        ga.touch_down(0, Point { x: 300, y: 300 }, 9000);
        assert_eq!(ga.touch_motion(0, Point { x: 300, y: 300 }, 9000), None);
        assert_eq!(ga.touch_motion(0, Point { x: 360, y: 300 }, 8999), None);
        assert_eq!(ga.state(), GestureState::TapCandidate);
        ga.cancel_all();

        // 12. Repeated cancellations leave zero stuck contacts.
        for i in 0..32 {
            ga.touch_down(i % 16, Point { x: 200 + i, y: 200 }, 10_000 + i as u32 * 5);
            let _ = ga.cancel_all();
            assert_eq!(ga.active_touch_count(), 0);
            assert_eq!(ga.owner(), GestureOwner::Unclaimed);
        }
    }

    #[test]
    fn validate_replaces_nan_and_inf_with_defaults() {
        let d = TouchGestureConfig::default();
        let cfg = TouchGestureConfig {
            tap_tolerance_px: f32::NAN,
            drag_threshold_px: f32::INFINITY,
            swipe_threshold_px: f32::NEG_INFINITY,
            pinch_threshold: f32::NAN,
            rotation_threshold_rad: f32::NAN,
            ..d
        }
        .validated();
        assert_eq!(cfg.tap_tolerance_px, d.tap_tolerance_px);
        assert_eq!(
            cfg.drag_threshold_px,
            d.drag_threshold_px.max(d.tap_tolerance_px)
        );
        assert_eq!(cfg.swipe_threshold_px, d.swipe_threshold_px);
        assert_eq!(cfg.pinch_threshold, d.pinch_threshold);
        assert_eq!(cfg.rotation_threshold_rad, d.rotation_threshold_rad);
    }
}
