// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable native DL Touch text interaction layer:
//! - [`SelectionToolbarAction`], [`SelectionToolbarContext`], [`SelectionToolbarState`]
//!   with context-sensitive enablement, masked/read-only clipboard guards,
//!   viewport/screen-edge collision clamping, single-instance semantics,
//!   touch-friendly targets (`>= 44 logical px`), HLG rendering, and `A11yNode` output.
//! - [`TextInteractionController`] unifying [`GestureArbiter`], [`TextTouchSelection`],
//!   [`SelectionToolbarState`], and [`ScrollMomentum`] so `TextFieldComponent`,
//!   `TextAreaComponent`, `dl-edit`, and `dl-terminal` share one gesture engine.

use dl_core::{GestureArbiter, GestureKind, Point, Rect, ScrollMomentum, TouchGestureConfig};
use dl_design::{ElevationToken, MaterialRole, RadiusScale};
use dl_ui::{FontAtlas, FontFace};

use crate::a11y::{A11yNode, A11yRole};
use crate::gestures::{TextTouchSelection, TARGET_MIN_PX};
use crate::runtime::painter::Painter;

/// Contextual actions supported by the shared text-selection toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionToolbarAction {
    SelectAll,
    Copy,
    Cut,
    Paste,
    Share,
}

impl SelectionToolbarAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::SelectAll => "Select All",
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Share => "Share",
        }
    }

    pub const fn command_id(self) -> &'static str {
        match self {
            Self::SelectAll => "text.select_all",
            Self::Copy => "text.copy",
            Self::Cut => "text.cut",
            Self::Paste => "text.paste",
            Self::Share => "text.share",
        }
    }
}

/// Runtime permissions and document state governing toolbar item visibility & enablement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionToolbarContext {
    pub has_selection: bool,
    pub all_selected: bool,
    pub read_only: bool,
    pub masked: bool,
    pub clipboard_has_text: bool,
    pub share_supported: bool,
}

/// Single rendered item inside the contextual text-selection toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionToolbarItem {
    pub action: SelectionToolbarAction,
    pub rect: Rect,
    pub enabled: bool,
}

/// Single-instance contextual text-selection toolbar state, layout, hit-testing,
/// HLG painting, and accessibility semantics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionToolbarState {
    pub visible: bool,
    pub bounds: Rect,
    pub items: Vec<SelectionToolbarItem>,
    pub anchor_selection: Option<Rect>,
    pub generation: u64,
}

impl SelectionToolbarState {
    pub const fn new() -> Self {
        Self {
            visible: false,
            bounds: Rect::new(0, 0, 0, 0),
            items: Vec::new(),
            anchor_selection: None,
            generation: 0,
        }
    }

    /// Shows or replaces the single active selection toolbar positioned near
    /// `sel_rect` and clamped cleanly inside `viewport` (preferring above,
    /// flipping below on top-edge collision). Never produces duplicate toolbars.
    pub fn open_near(&mut self, sel_rect: Rect, viewport: Rect, ctx: SelectionToolbarContext) {
        self.items.clear();
        self.generation = self.generation.wrapping_add(1);
        self.anchor_selection = Some(sel_rect);

        let mut specs: Vec<(SelectionToolbarAction, bool)> = Vec::with_capacity(5);
        // Respect password/masked fields: never offer Copy/Cut/Share of secrets.
        specs.push((
            SelectionToolbarAction::Copy,
            ctx.has_selection && !ctx.masked,
        ));
        specs.push((
            SelectionToolbarAction::Cut,
            ctx.has_selection && !ctx.read_only && !ctx.masked,
        ));
        specs.push((
            SelectionToolbarAction::Paste,
            !ctx.read_only && ctx.clipboard_has_text,
        ));
        specs.push((SelectionToolbarAction::SelectAll, !ctx.all_selected));
        if ctx.share_supported {
            specs.push((
                SelectionToolbarAction::Share,
                ctx.has_selection && !ctx.masked,
            ));
        }

        let atlas = FontAtlas::for_face(FontFace::Sans);
        let pad_x = 6i32;
        let pad_y = 4i32;
        let gap = 4i32;
        let item_h = TARGET_MIN_PX;
        let mut widths: Vec<u32> = Vec::with_capacity(specs.len());
        let mut total_w = (pad_x * 2) as u32;
        for (i, (act, _)) in specs.iter().enumerate() {
            let tw = atlas.measure_width(act.label(), 12.5).ceil() as u32;
            let w = (tw + 20).max(52);
            widths.push(w);
            total_w += w;
            if i + 1 < specs.len() {
                total_w += gap as u32;
            }
        }
        let bar_h = item_h + (pad_y * 2) as u32;
        let margin = 6i32;
        let max_w = viewport.width.saturating_sub((margin * 2) as u32).max(120);
        let clamped_w = total_w.min(max_w);

        // Horizontal centering over selection, clamped inside viewport.
        let center_x = sel_rect.x + sel_rect.width as i32 / 2;
        let mut x = center_x - clamped_w as i32 / 2;
        let min_x = viewport.x + margin;
        let max_x = viewport.right() - margin - clamped_w as i32;
        if max_x >= min_x {
            x = x.clamp(min_x, max_x);
        } else {
            x = viewport.x;
        }

        // Prefer above selection; flip below if top would clip.
        let prefer_y = sel_rect.y - bar_h as i32 - 8;
        let y = if prefer_y >= viewport.y + margin {
            prefer_y
        } else {
            let below = sel_rect.bottom() + 8;
            let max_y = viewport.bottom() - margin - bar_h as i32;
            if below <= max_y {
                below
            } else {
                max_y.max(viewport.y + margin)
            }
        };

        self.bounds = Rect::new(x, y, clamped_w, bar_h);
        let scale = if clamped_w < total_w {
            (clamped_w.saturating_sub((pad_x * 2) as u32) as f32)
                / (total_w.saturating_sub((pad_x * 2) as u32).max(1) as f32)
        } else {
            1.0
        };
        let mut cx = x + pad_x;
        for ((act, enabled), raw_w) in specs.into_iter().zip(widths) {
            let w = ((raw_w as f32 * scale).floor() as u32).max(32);
            self.items.push(SelectionToolbarItem {
                action: act,
                rect: Rect::new(cx, y + pad_y, w, item_h),
                enabled,
            });
            cx += w as i32 + gap;
        }
        self.visible = true;
    }

    pub fn dismiss(&mut self) {
        self.visible = false;
        self.items.clear();
        self.anchor_selection = None;
    }

    /// Returns the enabled action hit at `pos`. Does not consume disabled items.
    pub fn hit_test(&self, pos: Point) -> Option<SelectionToolbarAction> {
        if !self.visible {
            return None;
        }
        self.items
            .iter()
            .find(|item| item.enabled && item.rect.contains(pos))
            .map(|item| item.action)
    }

    /// Dismisses toolbar if user interacts outside its bounds. Returns `true` if dismissed.
    pub fn on_outside_interaction(&mut self, pos: Point) -> bool {
        if self.visible && !self.bounds.contains(pos) {
            self.dismiss();
            true
        } else {
            false
        }
    }

    pub fn on_scroll(&mut self) {
        self.dismiss();
    }

    pub fn on_window_change(&mut self) {
        self.dismiss();
    }

    /// Renders the contextual toolbar using Horizon Luminous Glass `Popover` material.
    pub fn paint(&self, painter: &mut Painter<'_>) {
        if !self.visible || self.items.is_empty() {
            return;
        }
        let theme = *painter.theme();
        painter.draw_material_role(
            self.bounds,
            RadiusScale::DEFAULT.menu,
            MaterialRole::Popover,
            ElevationToken::HIGH,
        );
        for item in &self.items {
            let ink = if item.enabled {
                theme.resolved().colors.text.primary
            } else {
                theme.resolved().colors.text.tertiary.with_alpha(120)
            };
            painter.fill_rounded_rect(
                item.rect,
                RadiusScale::DEFAULT.control.min(10.0),
                if item.enabled {
                    theme.control_bg().with_alpha(96)
                } else {
                    theme.control_bg().with_alpha(28)
                },
                None,
            );
            painter.draw_text_centered(item.rect, item.action.label(), ink, FontFace::Sans, 12.0);
        }
    }

    /// Exposes accessibility button semantics for active toolbar actions.
    pub fn a11y_nodes(&self, base_id: u64) -> Vec<A11yNode> {
        if !self.visible {
            return Vec::new();
        }
        let mut nodes = Vec::with_capacity(self.items.len() + 1);
        nodes.push(A11yNode::new(
            base_id,
            A11yRole::Toolbar,
            "Text selection actions",
            self.bounds,
        ));
        for (idx, item) in self.items.iter().enumerate() {
            let mut n = A11yNode::button(
                base_id + 1 + idx as u64,
                item.action.label(),
                item.rect,
                false,
            );
            n.disabled = !item.enabled;
            nodes.push(n);
        }
        nodes
    }
}

/// Event emitted by [`TextInteractionController::end_touch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTouchResult {
    None,
    ToolbarAction(SelectionToolbarAction),
    PlaceCaret { pos: Point },
    SelectWord { pos: Point },
    HandleReleased,
    Scrolled,
}

/// Unified controller combining [`GestureArbiter`], [`TextTouchSelection`],
/// [`SelectionToolbarState`], and [`ScrollMomentum`] for all text widgets and apps.
#[derive(Clone, Debug)]
pub struct TextInteractionController {
    pub arbiter: GestureArbiter,
    pub selection: TextTouchSelection,
    pub toolbar: SelectionToolbarState,
    pub momentum: ScrollMomentum,
    clock_ms: u32,
    active_slot: Option<i32>,
    touch_scrolled: bool,
    last_pos: Point,
    last_vy: f32,
    last_vx: f32,
    pub handle_start_pt: Option<Point>,
    pub handle_end_pt: Option<Point>,
}

impl Default for TextInteractionController {
    fn default() -> Self {
        Self::new(TouchGestureConfig::default())
    }
}

impl TextInteractionController {
    pub fn new(config: TouchGestureConfig) -> Self {
        let valid = config.validated();
        let mut arbiter = GestureArbiter::new(1920, 1080);
        arbiter.set_config(valid);
        Self {
            arbiter,
            selection: TextTouchSelection::new(),
            toolbar: SelectionToolbarState::new(),
            momentum: ScrollMomentum::default(),
            clock_ms: 0,
            active_slot: None,
            touch_scrolled: false,
            last_pos: Point { x: 0, y: 0 },
            last_vy: 0.0,
            last_vx: 0.0,
            handle_start_pt: None,
            handle_end_pt: None,
        }
    }

    pub fn set_config(&mut self, config: TouchGestureConfig) {
        let valid = config.validated();
        self.arbiter.set_config(valid);
        if !valid.scroll_momentum_enabled || valid.reduced_motion {
            self.momentum.cancel();
        }
    }

    pub fn clock_ms(&self) -> u32 {
        self.clock_ms
    }

    pub fn is_dragging_handle(&self) -> bool {
        self.selection.active_handle.is_some()
    }

    pub fn is_scrolling(&self) -> bool {
        self.touch_scrolled
    }

    /// Advances internal monotonic clock (for live long-press recognition) and
    /// steps scroll momentum physics, returning `(long_press_pos, momentum_delta_xy)`.
    pub fn tick(&mut self, dt_ms: f32) -> (Option<Point>, (f32, f32)) {
        self.clock_ms = self.clock_ms.saturating_add(dt_ms.max(0.0).round() as u32);
        let lp = match self.arbiter.tick(self.clock_ms) {
            Some(GestureKind::LongPress { pos }) => Some(pos),
            _ => None,
        };
        let scroll = if self.active_slot.is_none() && self.arbiter.config().scroll_momentum_enabled
        {
            self.momentum.step(dt_ms)
        } else {
            (0.0, 0.0)
        };
        (lp, scroll)
    }

    /// Processes touch-down: checks toolbar action hit, handle grab, or begins
    /// gesture recognition (stopping active scroll momentum immediately).
    /// Returns `Some(action)` when the user taps an enabled toolbar button.
    pub fn touch_down(
        &mut self,
        slot: i32,
        pos: Point,
        time_ms: Option<u32>,
    ) -> Option<SelectionToolbarAction> {
        let t = time_ms.unwrap_or(self.clock_ms);
        self.clock_ms = self.clock_ms.max(t);
        self.momentum.cancel();
        if let Some(act) = self.toolbar.hit_test(pos) {
            return Some(act);
        }
        let _ = self.toolbar.on_outside_interaction(pos);
        self.active_slot = Some(slot);
        self.touch_scrolled = false;
        self.last_pos = pos;

        if let (Some(sp), Some(ep)) = (self.handle_start_pt, self.handle_end_pt) {
            if let Some(handle) = self.selection.hit_test_handle(pos, sp, ep) {
                self.selection.active_handle = Some(handle);
                return None;
            }
        }
        let _ = self.arbiter.touch_down(slot, pos, t);
        None
    }

    /// Processes touch-motion, returning `(recognized_gesture, drag_dx, drag_dy)`.
    pub fn touch_motion(
        &mut self,
        slot: i32,
        pos: Point,
        time_ms: Option<u32>,
    ) -> (Option<GestureKind>, i32, i32) {
        let t = time_ms.unwrap_or(self.clock_ms);
        self.clock_ms = self.clock_ms.max(t);
        let dx = self.last_pos.x - pos.x;
        let dy = self.last_pos.y - pos.y;
        self.last_pos = pos;
        if self.selection.active_handle.is_some() {
            return (None, dx, dy);
        }
        let g = self.arbiter.touch_motion(slot, pos, t);
        if let Some(GestureKind::Pan { vx, vy, .. }) = g {
            self.touch_scrolled = true;
            // Content scrolls opposite finger travel direction.
            self.last_vx = -vx;
            self.last_vy = -vy;
            self.toolbar.on_scroll();
        } else if matches!(g, Some(GestureKind::DragStart { .. })) {
            self.touch_scrolled = true;
            self.toolbar.on_scroll();
        }
        (g, dx, dy)
    }

    /// Finishes touch sequence cleanly and reports high-level text action.
    pub fn touch_up(&mut self, slot: i32, pos: Point, time_ms: Option<u32>) -> TextTouchResult {
        let t = time_ms.unwrap_or(self.clock_ms);
        self.clock_ms = self.clock_ms.max(t);
        if self.active_slot == Some(slot) {
            self.active_slot = None;
        }
        if self.selection.active_handle.is_some() {
            self.selection.active_handle = None;
            let _ = self.arbiter.touch_up(slot, t);
            return TextTouchResult::HandleReleased;
        }
        let g = self.arbiter.touch_up(slot, t);
        if self.touch_scrolled {
            self.touch_scrolled = false;
            let cfg = self.arbiter.config();
            self.momentum.fling(self.last_vx, self.last_vy, &cfg);
            self.last_vx = 0.0;
            self.last_vy = 0.0;
            return TextTouchResult::Scrolled;
        }
        match g {
            Some(GestureKind::DoubleTap { pos: dp }) => TextTouchResult::SelectWord { pos: dp },
            Some(GestureKind::Tap { pos: tp }) => TextTouchResult::PlaceCaret { pos: tp },
            Some(GestureKind::LongPress { pos: lp }) => TextTouchResult::SelectWord { pos: lp },
            _ => TextTouchResult::None,
        }
        .fallback_pos(pos)
    }

    /// Cancels active touch, handle drag, and momentum cleanly without firing taps.
    pub fn cancel(&mut self) {
        self.active_slot = None;
        self.touch_scrolled = false;
        self.last_vx = 0.0;
        self.last_vy = 0.0;
        self.selection.cancel_drag();
        self.momentum.cancel();
        let _ = self.arbiter.cancel_all();
    }

    pub fn on_scroll(&mut self) {
        self.toolbar.on_scroll();
    }

    pub fn on_window_change(&mut self) {
        self.toolbar.on_window_change();
        self.cancel();
    }

    pub fn show_toolbar(&mut self, sel_rect: Rect, viewport: Rect, ctx: SelectionToolbarContext) {
        self.toolbar.open_near(sel_rect, viewport, ctx);
    }

    pub fn dismiss_toolbar(&mut self) {
        self.toolbar.dismiss();
    }

    /// Paints crisp HLG selection handle pins anchored at `handle_start_pt` and `handle_end_pt`.
    pub fn paint_handles(&self, painter: &mut Painter<'_>, line_height_px: i32) {
        let accent = painter.theme().resolved().colors.accent.primary;
        let ring = painter.theme().resolved().colors.surface.elevated;
        let lh = line_height_px.max(14);
        let draw_handle = |painter: &mut Painter<'_>, anchor: Point, is_start: bool| {
            painter.fill_rect(Rect::new(anchor.x - 1, anchor.y, 2, lh as u32), accent);
            let cy = if is_start {
                anchor.y - 6
            } else {
                anchor.y + lh
            };
            painter.fill_rounded_rect(Rect::new(anchor.x - 6, cy, 12, 12), 6.0, accent, Some(ring));
        };
        if let Some(sp) = self.handle_start_pt {
            draw_handle(painter, sp, true);
        }
        if let Some(ep) = self.handle_end_pt {
            if self.handle_start_pt != Some(ep) {
                draw_handle(painter, ep, false);
            }
        }
    }
}

impl TextTouchResult {
    fn fallback_pos(self, _pos: Point) -> Self {
        self
    }
}
