// SPDX-License-Identifier: MIT OR Apache-2.0
//! Retained component tree with generational `NodeId` handles, dirty-subtree
//! tracking, environment propagation, lifecycle hooks, two-pass layout,
//! clipped/transformed painting via `Painter`, deterministic capture→target→bubble
//! event dispatch, integrated focus traversal + modal traps, and live
//! accessibility tree generation from component semantics.

use std::any::Any;
use std::collections::{BTreeMap, HashSet};

use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, Point, Rect, Size, ThemeMode};
use dl_graphics::DamageTracker;

use crate::a11y::{A11yNode, A11yRole, A11yTree};
use crate::focus::FocusManager;
use crate::layout::{InsetsPx, ResponsiveClass};
use crate::runtime::command::CommandId;
use crate::runtime::event::{
    keycode, A11yAction, EventOutcome, EventPhase, PointerButton, UiEvent,
};
use crate::runtime::layout_engine::{LayoutConstraints, LayoutStyle, MeasureResult};
use crate::runtime::painter::Painter;
use crate::runtime::text_input::TextDirection;
use crate::theme::KitTheme;
use crate::tokens::TypeScale;

/// Structural integrity error returned by `ComponentTree` mutation operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeError {
    NodeNotFound(NodeId),
    SelfCycle(NodeId),
    CycleDetected { parent: NodeId, child: NodeId },
    DuplicateChild(NodeId),
    DuplicateKey(String),
    IncompatibleType { node: NodeId, key: Option<String> },
    RootCannotHaveParent(NodeId),
    RootMustBeDetached(NodeId),
}

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NodeNotFound(id) => write!(f, "node {id:?} not found or stale"),
            Self::SelfCycle(id) => write!(f, "cannot attach node {id:?} as its own child"),
            Self::CycleDetected { parent, child } => {
                write!(
                    f,
                    "attaching {child:?} under {parent:?} would create a cycle"
                )
            }
            Self::DuplicateChild(id) => write!(f, "duplicate child {id:?} rejected"),
            Self::DuplicateKey(k) => write!(f, "duplicate sibling key {k:?} rejected"),
            Self::IncompatibleType { node, key } => {
                write!(
                    f,
                    "incompatible component type during reconciliation of {node:?} (key={key:?})"
                )
            }
            Self::RootCannotHaveParent(id) => {
                write!(f, "root node {id:?} cannot be attached as a child")
            }
            Self::RootMustBeDetached(id) => write!(f, "root node {id:?} already has a parent"),
        }
    }
}

impl std::error::Error for TreeError {}

/// Stable generational handle identifying a node inside a `ComponentTree`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    pub index: u32,
    pub generation: u32,
}

impl NodeId {
    pub fn raw(self) -> u64 {
        ((self.generation as u64) << 32) | (self.index as u64)
    }

    pub fn from_raw(raw: u64) -> Self {
        Self {
            index: raw as u32,
            generation: (raw >> 32) as u32,
        }
    }
}

/// Optional stable developer key used for keyed reconciliation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeKey(pub String);

/// Bitflags tracking per-node invalidation so unrelated subtrees skip work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyFlags(u8);

impl DirtyFlags {
    pub const NONE: Self = Self(0);
    pub const LAYOUT: Self = Self(1 << 0);
    pub const PAINT: Self = Self(1 << 1);
    pub const SEMANTICS: Self = Self(1 << 2);
    pub const ENV: Self = Self(1 << 3);
    pub const ALL: Self = Self(0b0000_1111);

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl core::ops::BitOr for DirtyFlags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitOrAssign for DirtyFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Inherited display, appearance, and accessibility context propagated down the tree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// Active theme contract identifier (default and sole built-in theme: `ThemeId::HLG`).
    pub theme_id: dl_design::ThemeId,
    pub theme_mode: ThemeMode,
    pub accent: AccentColor,
    pub material_policy: MaterialPolicy,
    pub scale: i32,
    /// Exact fractional rendering scale in 1/120th units (`0` derives from `scale * 120`).
    pub scale_120: u32,
    pub text_base_px: f32,
    pub high_contrast: bool,
    pub reduce_motion: bool,
    pub direction: TextDirection,
    pub safe_area: InsetsPx,
    pub responsive: ResponsiveClass,
    pub touch_first: bool,
    /// Independent HLG background blur percentage (`0..=100`, default `30`).
    pub glass_blur_pct: u8,
    /// Independent HLG optical tint opacity percentage (`0..=100`, default `20`).
    pub glass_opacity_pct: u8,
    /// Optional custom optical glass tint color (default: nearly colourless ice-blue).
    pub glass_tint: Option<dl_core::ColorRgba>,
    /// Single configurable Dock position (`Bottom`, `Left`, `Right`).
    pub dock_position: dl_core::DockPosition,
    /// When `false` (default), window controls render on the **left** side.
    pub titlebar_buttons_right: bool,
    /// When `true`, the Wayland compositor owns titlebar decorations (SSD) so
    /// client `GlassWindow` containers omit duplicate titlebars and buttons.
    pub server_side_decorations: bool,
    /// Shared validated touch gesture recognition and momentum configuration.
    pub touch_config: dl_core::TouchGestureConfig,
    /// Optional subtree-scoped canonical `ComponentRecipes` override applied on
    /// top of `DesignSystem`'s density-derived recipes during theme resolution.
    pub recipe_override: Option<dl_design::ComponentRecipes>,
}

impl Default for Environment {
    fn default() -> Self {
        let mut caps = PlatformCapabilities::minimal();
        caps.graphics.hardware_acceleration = true;
        Self {
            theme_id: dl_design::ThemeId::HLG,
            theme_mode: ThemeMode::Dark,
            accent: AccentColor::Blue,
            material_policy: MaterialPolicy::resolve(caps, false, false),
            scale: 1,
            scale_120: 120,
            text_base_px: 13.0,
            high_contrast: false,
            reduce_motion: false,
            direction: TextDirection::Ltr,
            safe_area: InsetsPx::ZERO,
            responsive: ResponsiveClass::Expanded,
            touch_first: true,
            glass_blur_pct: dl_design::HLG_DEFAULT_BLUR_PCT,
            glass_opacity_pct: dl_design::HLG_DEFAULT_OPACITY_PCT,
            glass_tint: None,
            dock_position: dl_core::DockPosition::Bottom,
            titlebar_buttons_right: false,
            server_side_decorations: false,
            touch_config: dl_core::TouchGestureConfig::default(),
            recipe_override: None,
        }
    }
}

impl Environment {
    /// Converts this runtime environment into the canonical `dl_design::DesignSystem`.
    pub fn design_system(&self) -> dl_design::DesignSystem {
        let reduced = self.reduce_motion || self.material_policy.reduced_motion;
        let hc = self.high_contrast || self.material_policy.high_contrast;
        dl_design::DesignSystem {
            theme_id: self.theme_id,
            appearance: match self.theme_mode {
                ThemeMode::Light => dl_design::AppearancePreference::Light,
                ThemeMode::Dark => dl_design::AppearancePreference::Dark,
            },
            system_mode: self.theme_mode,
            accent: self.accent,
            high_contrast: hc,
            reduce_motion: reduced,
            density: if self.touch_first {
                dl_design::DensityMode::TouchFirst
            } else {
                dl_design::DensityMode::PointerFirst
            },
            scale: self.scale,
            scale_120: self.effective_scale_120(),
            text_base_px: self.text_base_px,
            glass_blur_pct: self.glass_blur_pct.min(100),
            glass_opacity_pct: self.glass_opacity_pct.min(100),
            glass_tint: self.glass_tint,
            dock_position: self.dock_position,
            blur_enabled: self.material_policy.quality == dl_core::MaterialQuality::GlassBlur,
            hardware_accelerated: self.material_policy.quality != dl_core::MaterialQuality::Solid,
        }
    }

    #[inline]
    pub const fn effective_scale_120(&self) -> u32 {
        dl_core::normalize_scale_120(self.scale_120, self.scale)
    }

    #[inline]
    pub const fn effective_scale_f32(&self) -> f32 {
        self.effective_scale_120() as f32 / 120.0
    }

    /// Computes the canonical `dl_design::ResponsivePolicy` for `logical_size`.
    pub fn responsive_policy(&self, logical_size: Size) -> dl_design::ResponsivePolicy {
        dl_design::ResponsivePolicy::compute(
            logical_size,
            self.effective_scale_120(),
            if self.touch_first {
                dl_design::DensityMode::TouchFirst
            } else {
                dl_design::DensityMode::PointerFirst
            },
        )
    }

    /// Resolves the authoritative `dl_design::ResolvedTheme` for this subtree.
    pub fn resolved_theme(&self) -> dl_design::ResolvedTheme {
        let mut r = self.design_system().resolve();
        if let Some(custom) = self.recipe_override {
            r.recipes = custom;
        }
        r.material_policy = MaterialPolicy {
            reduced_motion: self.reduce_motion || self.material_policy.reduced_motion,
            high_contrast: self.high_contrast || self.material_policy.high_contrast,
            ..self.material_policy
        };
        r
    }

    pub fn to_kit_theme(&self) -> KitTheme {
        KitTheme::from_resolved(self.resolved_theme())
    }

    pub fn type_scale(&self) -> TypeScale {
        TypeScale::scaled(self.text_base_px)
    }

    pub fn min_hit_target(&self) -> u32 {
        if self.touch_first {
            dl_design::DensityMode::TouchFirst
                .metrics()
                .min_hit_target_px
        } else {
            dl_design::DensityMode::PointerFirst
                .metrics()
                .min_hit_target_px
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusPolicy {
    #[default]
    None,
    Keyboard,
    PointerAndKeyboard,
}

/// Interactive flags passed to a component during painting and hit testing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeInteraction {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    pub enabled: bool,
    pub visible: bool,
}

/// Context passed into `Component::handle_event` and lifecycle callbacks.
pub struct EventContext<'a> {
    pub node: NodeId,
    pub phase: EventPhase,
    pub env: &'a Environment,
    pub bounds: Rect,
    pub interaction: NodeInteraction,
    pub pending_commands: &'a mut Vec<CommandId>,
    pub request_focus: Option<NodeId>,
    pub release_focus: bool,
    pub capture_pointer: bool,
    pub release_pointer: bool,
    pub dirty: DirtyFlags,
    pub announcements: &'a mut Vec<(String, bool)>,
    pub clipboard_write: Option<String>,
    pub clipboard_read: Option<String>,
}

impl<'a> EventContext<'a> {
    pub fn emit_command(&mut self, cmd: impl Into<CommandId>) {
        self.pending_commands.push(cmd.into());
    }

    pub fn request_repaint(&mut self) {
        self.dirty.insert(DirtyFlags::PAINT);
    }

    pub fn request_relayout(&mut self) {
        self.dirty
            .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
    }

    pub fn announce(&mut self, text: impl Into<String>, assertive: bool) {
        self.announcements.push((text.into(), assertive));
    }
}

/// Trait implemented by every retained UI component (controls, containers, custom views).
pub trait Component: 'static {
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;

    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::None
    }

    /// Declares supported touch, gesture, pointer, keyboard, and accessibility modalities.
    fn touch_capabilities(&self) -> crate::gestures::TouchCapabilities {
        crate::gestures::TouchCapabilities::NONE
    }

    fn is_modal_scope(&self) -> bool {
        false
    }

    /// Whether an unhandled Escape key dismisses this node when it is the active modal.
    fn is_dismissible(&self) -> bool {
        true
    }

    /// Constraints passed to children during measurement (overridden by scroll containers
    /// to avoid clamping scrollable content to the viewport height).
    fn child_measure_constraints(&self, inner: LayoutConstraints) -> LayoutConstraints {
        inner
    }

    /// Computes intrinsic size for `constraints` without mutating layout positions.
    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        children: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let _ = (children, env);
        MeasureResult::new(constraints.min_w, constraints.min_h)
    }

    /// Returns child rects inside `bounds` (in parent coordinates matching `bounds`).
    fn arrange(
        &mut self,
        bounds: Rect,
        children: &[MeasureResult],
        env: &Environment,
    ) -> Vec<Rect> {
        let _ = env;
        vec![bounds; children.len()]
    }

    /// Whether children should be clipped to this component's `bounds`.
    fn clips_children(&self) -> bool {
        false
    }

    /// Child translation offset applied when painting/hit-testing descendants (e.g. scroll).
    fn child_offset(&self) -> Point {
        Point { x: 0, y: 0 }
    }

    /// Optional local opacity (`0.0..=1.0`).
    fn opacity(&self) -> f32 {
        1.0
    }

    /// Paints this node's own background/chrome before children.
    fn paint(
        &self,
        _painter: &mut Painter<'_>,
        _bounds: Rect,
        _state: NodeInteraction,
        _env: &Environment,
    ) {
    }

    /// Paints foreground overlays/borders/scrollbars after children.
    fn paint_after_children(
        &self,
        _painter: &mut Painter<'_>,
        _bounds: Rect,
        _state: NodeInteraction,
        _env: &Environment,
    ) {
    }

    /// Handles normalized events across Capture → Target → Bubble phases.
    fn handle_event(&mut self, _event: &UiEvent, _ctx: &mut EventContext<'_>) -> EventOutcome {
        EventOutcome::Ignored
    }

    /// Emits live accessibility metadata derived directly from component state.
    fn semantics(&self, _id: NodeId, _bounds: Rect, _state: NodeInteraction) -> Option<A11yNode> {
        None
    }

    fn on_mount(&mut self, _id: NodeId, _env: &Environment) {}
    fn on_update(&mut self, _id: NodeId, _env: &Environment) {}
    fn on_unmount(&mut self, _id: NodeId) {}
    fn on_environment_changed(&mut self, _env: &Environment) {}
}

struct NodeSlot {
    generation: u32,
    alive: bool,
    key: Option<NodeKey>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    style: LayoutStyle,
    visible: bool,
    enabled: bool,
    dirty: DirtyFlags,
    bounds: Rect,
    measured: MeasureResult,
    cached_constraints: Option<LayoutConstraints>,
    component: Option<Box<dyn Component>>,
    /// Subtree dirty rollup so clean subtrees are skipped in O(1).
    subtree_dirty: bool,
    is_focus_scope: bool,
}

/// Arena-backed retained component tree with focus, modal traps, event routing,
/// incremental layout, partial damage painting, and automatic accessibility export.
pub struct ComponentTree {
    slots: Vec<NodeSlot>,
    free_list: Vec<u32>,
    root: Option<NodeId>,
    env: Environment,
    focus: FocusManager,
    hovered: Option<NodeId>,
    pressed: Option<NodeId>,
    pointer_capture: Option<NodeId>,
    /// Stack of `(modal_node_id, focus_ids)` preventing input/a11y leaks.
    modal_stack: Vec<NodeId>,
    pub damage: DamageTracker,
    pub pending_commands: Vec<CommandId>,
    pub pending_announcements: Vec<(String, bool)>,
    pub last_a11y_tree: A11yTree,
    layout_passes: u64,
    layout_cache_hits: u64,
    layout_cache_misses: u64,
    paint_visits: u64,
    dirty_paint_skips: u64,
    clipboard_mirror: Option<String>,
    key_index: BTreeMap<String, NodeId>,
}

impl Default for ComponentTree {
    fn default() -> Self {
        Self::new(Environment::default())
    }
}

impl ComponentTree {
    pub fn new(env: Environment) -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            root: None,
            env,
            focus: FocusManager::default(),
            hovered: None,
            pressed: None,
            pointer_capture: None,
            modal_stack: Vec::new(),
            damage: DamageTracker::default(),
            pending_commands: Vec::new(),
            pending_announcements: Vec::new(),
            last_a11y_tree: A11yTree::default(),
            layout_passes: 0,
            layout_cache_hits: 0,
            layout_cache_misses: 0,
            paint_visits: 0,
            dirty_paint_skips: 0,
            clipboard_mirror: None,
            key_index: BTreeMap::new(),
        }
    }

    pub fn environment(&self) -> &Environment {
        &self.env
    }

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    pub fn node_count(&self) -> usize {
        self.slots.iter().filter(|s| s.alive).count()
    }

    pub fn layout_passes(&self) -> u64 {
        self.layout_passes
    }

    pub fn layout_cache_hits(&self) -> u64 {
        self.layout_cache_hits
    }

    pub fn layout_cache_misses(&self) -> u64 {
        self.layout_cache_misses
    }

    pub fn paint_visits(&self) -> u64 {
        self.paint_visits
    }

    pub fn dirty_paint_skips(&self) -> u64 {
        self.dirty_paint_skips
    }

    pub fn hovered(&self) -> Option<NodeId> {
        self.hovered
    }

    pub fn pressed(&self) -> Option<NodeId> {
        self.pressed
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focus.current().map(NodeId::from_raw)
    }

    pub fn is_modal_active(&self) -> bool {
        !self.modal_stack.is_empty()
    }

    pub fn set_clipboard_mirror(&mut self, text: Option<String>) {
        self.clipboard_mirror = text;
    }

    pub fn take_commands(&mut self) -> Vec<CommandId> {
        std::mem::take(&mut self.pending_commands)
    }

    pub fn take_announcements(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.pending_announcements)
    }

    pub fn try_set_root(&mut self, id: NodeId) -> Result<(), TreeError> {
        if !self.is_alive(id) {
            return Err(TreeError::NodeNotFound(id));
        }
        if self.parent(id).is_some() {
            return Err(TreeError::RootMustBeDetached(id));
        }
        self.root = Some(id);
        self.mark_dirty(id, DirtyFlags::ALL);
        self.sync_modal_stack();
        self.rebuild_focus_order();
        Ok(())
    }

    pub fn set_root(&mut self, id: NodeId) {
        let _ = self.try_set_root(id);
    }

    pub fn insert(&mut self, component: impl Component) -> NodeId {
        self.insert_with_style(component, LayoutStyle::default(), None)
    }

    pub fn insert_boxed(
        &mut self,
        component: Box<dyn Component>,
        style: LayoutStyle,
        key: Option<NodeKey>,
    ) -> NodeId {
        let (index, generation) = if let Some(idx) = self.free_list.pop() {
            let gen = self.slots[idx as usize].generation.wrapping_add(1);
            (idx, gen)
        } else {
            (self.slots.len() as u32, 1)
        };
        let id = NodeId { index, generation };
        let mut comp = component;
        comp.on_mount(id, &self.env);
        let is_modal = comp.is_modal_scope();
        let slot = NodeSlot {
            generation,
            alive: true,
            key: key.clone(),
            parent: None,
            children: Vec::new(),
            style,
            visible: true,
            enabled: true,
            dirty: DirtyFlags::ALL,
            bounds: Rect::new(0, 0, 0, 0),
            measured: MeasureResult::default(),
            cached_constraints: None,
            component: Some(comp),
            subtree_dirty: true,
            is_focus_scope: is_modal,
        };
        if (index as usize) < self.slots.len() {
            self.slots[index as usize] = slot;
        } else {
            self.slots.push(slot);
        }
        if let Some(k) = key {
            self.key_index.insert(k.0, id);
        }
        id
    }

    pub fn insert_with_style(
        &mut self,
        component: impl Component,
        style: LayoutStyle,
        key: Option<NodeKey>,
    ) -> NodeId {
        self.insert_boxed(Box::new(component), style, key)
    }

    pub fn find_by_key(&self, key: &str) -> Option<NodeId> {
        let id = *self.key_index.get(key)?;
        self.is_alive(id).then_some(id)
    }

    pub fn is_alive(&self, id: NodeId) -> bool {
        self.slots
            .get(id.index as usize)
            .is_some_and(|s| s.alive && s.generation == id.generation)
    }

    /// Returns `true` when `ancestor` appears on the parent chain above `node`.
    pub fn is_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        if !self.is_alive(ancestor) || !self.is_alive(node) {
            return false;
        }
        let mut cur = self.parent(node);
        let mut seen = HashSet::new();
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            if !seen.insert(id) {
                break;
            }
            cur = self.parent(id);
        }
        false
    }

    pub fn key_of(&self, id: NodeId) -> Option<&str> {
        self.slot(id)
            .and_then(|s| s.key.as_ref())
            .map(|k| k.0.as_str())
    }

    pub fn set_node_enabled_visible(&mut self, id: NodeId, enabled: bool, visible: bool) {
        self.set_enabled(id, enabled);
        self.set_visible(id, visible);
    }

    /// Safely detaches `child` from its current parent without removing it.
    pub fn detach(&mut self, child: NodeId) -> Result<(), TreeError> {
        if !self.is_alive(child) {
            return Err(TreeError::NodeNotFound(child));
        }
        let old_parent = self.parent(child);
        self.detach_from_parent(child);
        if let Some(op) = old_parent {
            self.mark_dirty(
                op,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
            );
        }
        self.sync_modal_stack();
        self.rebuild_focus_order();
        Ok(())
    }

    /// Atomically validates and attaches `child` under `parent`, rejecting cycles,
    /// self-edges, duplicates, stale IDs, and attaching the root as a child.
    pub fn try_add_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), TreeError> {
        if !self.is_alive(parent) {
            return Err(TreeError::NodeNotFound(parent));
        }
        if !self.is_alive(child) {
            return Err(TreeError::NodeNotFound(child));
        }
        if parent == child {
            return Err(TreeError::SelfCycle(parent));
        }
        if self.root == Some(child) {
            return Err(TreeError::RootCannotHaveParent(child));
        }
        if self.is_ancestor(child, parent) {
            return Err(TreeError::CycleDetected { parent, child });
        }
        if self
            .slot(parent)
            .is_some_and(|p| p.children.contains(&child))
        {
            return Err(TreeError::DuplicateChild(child));
        }
        let old_parent = self.parent(child);
        self.detach_from_parent(child);
        if let Some(s) = self.slot_mut(child) {
            s.parent = Some(parent);
        }
        if let Some(p) = self.slot_mut(parent) {
            p.children.push(child);
        }
        if let Some(op) = old_parent {
            if op != parent {
                self.mark_dirty(
                    op,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                );
            }
        }
        self.mark_dirty(
            parent,
            DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
        );
        self.sync_modal_stack();
        self.rebuild_focus_order();
        Ok(())
    }

    pub fn add_child(&mut self, parent: NodeId, child: NodeId) {
        let _ = self.try_add_child(parent, child);
    }

    /// Atomically validates the full proposed child list before mutating the tree.
    /// Any error leaves the existing tree structure completely unchanged.
    pub fn try_set_children(
        &mut self,
        parent: NodeId,
        children: Vec<NodeId>,
    ) -> Result<(), TreeError> {
        if !self.is_alive(parent) {
            return Err(TreeError::NodeNotFound(parent));
        }
        let mut seen = HashSet::with_capacity(children.len());
        for &child in &children {
            if !self.is_alive(child) {
                return Err(TreeError::NodeNotFound(child));
            }
            if child == parent {
                return Err(TreeError::SelfCycle(parent));
            }
            if self.root == Some(child) {
                return Err(TreeError::RootCannotHaveParent(child));
            }
            if !seen.insert(child) {
                return Err(TreeError::DuplicateChild(child));
            }
            if self.is_ancestor(child, parent) {
                return Err(TreeError::CycleDetected { parent, child });
            }
        }
        // Detach previous children no longer present and detach moved children from old parents.
        let old: Vec<NodeId> = self
            .slot(parent)
            .map(|s| s.children.clone())
            .unwrap_or_default();
        let mut dirty_parents = Vec::new();
        for c in old {
            if !seen.contains(&c) {
                if let Some(s) = self.slot_mut(c) {
                    if s.parent == Some(parent) {
                        s.parent = None;
                    }
                }
            }
        }
        for &child in &children {
            if let Some(op) = self.parent(child) {
                if op != parent {
                    self.detach_from_parent(child);
                    dirty_parents.push(op);
                }
            }
        }
        if let Some(p) = self.slot_mut(parent) {
            p.children = children.clone();
        }
        for child in children {
            if let Some(s) = self.slot_mut(child) {
                s.parent = Some(parent);
            }
        }
        for op in dirty_parents {
            self.mark_dirty(
                op,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
            );
        }
        self.mark_dirty(
            parent,
            DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
        );
        self.sync_modal_stack();
        self.rebuild_focus_order();
        Ok(())
    }

    pub fn set_children(&mut self, parent: NodeId, children: Vec<NodeId>) {
        let _ = self.try_set_children(parent, children);
    }

    /// Replaces the component implementation stored inside an existing node in place,
    /// preserving its `NodeId`, parent/child links, and key while marking dirty.
    pub fn replace_component_boxed(
        &mut self,
        id: NodeId,
        mut next: Box<dyn Component>,
        style: LayoutStyle,
        key: Option<NodeKey>,
    ) -> Result<(), TreeError> {
        if !self.is_alive(id) {
            return Err(TreeError::NodeNotFound(id));
        }
        let env = self.env;
        next.on_mount(id, &env);
        let is_modal = next.is_modal_scope();
        let old_key = self.slot_mut(id).and_then(|s| s.key.take());
        if let Some(ok) = old_key {
            self.key_index.remove(&ok.0);
        }
        if let Some(slot) = self.slot_mut(id) {
            if let Some(mut old_comp) = slot.component.take() {
                old_comp.on_unmount(id);
            }
            slot.component = Some(next);
            slot.style = style;
            slot.is_focus_scope = is_modal;
            slot.key = key.clone();
        }
        if let Some(k) = key {
            self.key_index.insert(k.0, id);
        }
        self.mark_dirty(id, DirtyFlags::ALL);
        self.sync_modal_stack();
        self.rebuild_focus_order();
        Ok(())
    }

    /// Applies an in-place updater closure to a retained component node's erased instance.
    pub fn mutate_raw(
        &mut self,
        id: NodeId,
        flags: DirtyFlags,
        f: impl FnOnce(&mut dyn Component),
    ) -> Result<(), TreeError> {
        if !self.is_alive(id) {
            return Err(TreeError::NodeNotFound(id));
        }
        let env = self.env;
        let mut comp = self
            .slot_mut(id)
            .and_then(|s| s.component.take())
            .ok_or(TreeError::NodeNotFound(id))?;
        f(comp.as_mut());
        comp.on_update(id, &env);
        if let Some(slot) = self.slot_mut(id) {
            slot.component = Some(comp);
        }
        if !flags.is_empty() {
            self.mark_dirty(id, flags);
        }
        Ok(())
    }

    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        self.slot(id)
            .map(|s| s.children.clone())
            .unwrap_or_default()
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id).and_then(|s| s.parent)
    }

    pub fn bounds(&self, id: NodeId) -> Option<Rect> {
        self.slot(id).map(|s| s.bounds)
    }

    pub fn set_style(&mut self, id: NodeId, style: LayoutStyle) {
        if let Some(s) = self.slot_mut(id) {
            if s.style != style {
                s.style = style;
                self.mark_dirty(
                    id,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                );
            }
        }
    }

    pub fn is_visible(&self, id: NodeId) -> bool {
        self.slot(id).is_some_and(|s| s.visible)
    }

    pub fn set_visible(&mut self, id: NodeId, visible: bool) {
        let changed = if let Some(s) = self.slot_mut(id) {
            if s.visible != visible {
                s.visible = visible;
                true
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            if !visible {
                if self.hovered == Some(id) {
                    self.hovered = None;
                }
                if self.pressed == Some(id) {
                    self.pressed = None;
                }
                if self.pointer_capture == Some(id) {
                    self.pointer_capture = None;
                }
            }
            self.mark_dirty(id, DirtyFlags::ALL);
            if let Some(p) = self.parent(id) {
                self.mark_dirty(
                    p,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                );
            }
            self.sync_modal_stack();
            self.rebuild_focus_order();
        }
    }

    pub fn set_enabled(&mut self, id: NodeId, enabled: bool) {
        if let Some(s) = self.slot_mut(id) {
            if s.enabled != enabled {
                s.enabled = enabled;
                self.mark_dirty(id, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                self.rebuild_focus_order();
            }
        }
    }

    /// Recursively removes `id` and its descendants, calling `on_unmount` for cleanup.
    pub fn remove(&mut self, id: NodeId) {
        if !self.is_alive(id) {
            return;
        }
        let parent = self.parent(id);
        self.detach_from_parent(id);
        self.remove_subtree(id);
        if self.root == Some(id) {
            self.root = None;
        }
        if let Some(p) = parent {
            self.mark_dirty(
                p,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
            );
        }
        self.sync_modal_stack();
        self.rebuild_focus_order();
    }

    fn remove_subtree(&mut self, id: NodeId) {
        let Some(children) = self.slot(id).map(|s| s.children.clone()) else {
            return;
        };
        for c in children {
            self.remove_subtree(c);
        }
        if let Some(slot) = self.slots.get_mut(id.index as usize) {
            if slot.alive && slot.generation == id.generation {
                if let Some(mut comp) = slot.component.take() {
                    comp.on_unmount(id);
                }
                if let Some(k) = slot.key.take() {
                    self.key_index.remove(&k.0);
                }
                slot.alive = false;
                slot.children.clear();
                slot.parent = None;
                self.free_list.push(id.index);
            }
        }
        if self.hovered == Some(id) {
            self.hovered = None;
        }
        if self.pressed == Some(id) {
            self.pressed = None;
        }
        if self.pointer_capture == Some(id) {
            self.pointer_capture = None;
        }
        self.modal_stack.retain(|&m| m != id);
    }

    /// Returns the concrete `TypeId` of the component stored at `id`.
    pub fn component_type_id(&self, id: NodeId) -> Option<std::any::TypeId> {
        self.slot(id)
            .and_then(|s| s.component.as_ref())
            .map(|c| c.as_any().type_id())
    }

    /// Returns all live accessibility nodes matching `role` from the last rebuilt tree.
    pub fn find_all_by_role(&self, role: A11yRole) -> Vec<NodeId> {
        self.last_a11y_tree
            .nodes
            .iter()
            .filter(|n| n.role == role)
            .map(|n| NodeId::from_raw(n.id))
            .collect()
    }

    /// Borrow a concrete component immutably by type.
    pub fn get<T: Component>(&self, id: NodeId) -> Option<&T> {
        self.slot(id)
            .and_then(|s| s.component.as_ref())
            .and_then(|c| c.as_any().downcast_ref::<T>())
    }

    /// Mutates a concrete component and marks `flags` dirty (plus propagates up).
    pub fn update<T: Component, R>(
        &mut self,
        id: NodeId,
        flags: DirtyFlags,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        let env = self.env;
        let mut comp = self.slot_mut(id)?.component.take()?;
        let res = comp.as_any_mut().downcast_mut::<T>().map(|typed| {
            let r = f(typed);
            typed.on_update(id, &env);
            r
        });
        if let Some(slot) = self.slot_mut(id) {
            slot.component = Some(comp);
        }
        if res.is_some() && !flags.is_empty() {
            self.mark_dirty(id, flags);
        }
        res
    }

    /// Marks `id` dirty and rolls up `subtree_dirty` flags to ancestors.
    pub fn mark_dirty(&mut self, id: NodeId, flags: DirtyFlags) {
        if !self.is_alive(id) {
            return;
        }
        let bounds = self.slot(id).map(|s| s.bounds);
        if let Some(s) = self.slot_mut(id) {
            s.dirty.insert(flags);
            s.subtree_dirty = true;
            if flags.contains(DirtyFlags::LAYOUT) {
                s.cached_constraints = None;
            }
        }
        if flags.contains(DirtyFlags::PAINT) {
            if let Some(b) = bounds {
                if b.width > 0 && b.height > 0 {
                    self.damage.add_rect(b);
                }
            }
        }
        let mut cur = self.parent(id);
        while let Some(anc) = cur {
            if let Some(s) = self.slot_mut(anc) {
                if s.subtree_dirty
                    && (!flags.contains(DirtyFlags::LAYOUT) || s.dirty.contains(DirtyFlags::LAYOUT))
                {
                    break;
                }
                s.subtree_dirty = true;
                if flags.contains(DirtyFlags::LAYOUT) {
                    s.dirty.insert(DirtyFlags::LAYOUT);
                    s.cached_constraints = None;
                }
                if flags.contains(DirtyFlags::SEMANTICS) {
                    s.dirty.insert(DirtyFlags::SEMANTICS);
                }
                cur = s.parent;
            } else {
                break;
            }
        }
    }

    /// Updates environment settings and propagates only when changed.
    pub fn set_environment(&mut self, env: Environment) {
        if self.env == env {
            return;
        }
        self.env = env;
        if let Some(root) = self.root {
            self.propagate_env(root);
        }
        self.damage.mark_full();
    }

    fn propagate_env(&mut self, id: NodeId) {
        let Some(children) = self.slot(id).map(|s| s.children.clone()) else {
            return;
        };
        if let Some(mut comp) = self.slot_mut(id).and_then(|s| s.component.take()) {
            comp.on_environment_changed(&self.env);
            if let Some(slot) = self.slot_mut(id) {
                slot.component = Some(comp);
                slot.dirty.insert(DirtyFlags::ALL);
                slot.cached_constraints = None;
                slot.subtree_dirty = true;
            }
        }
        for c in children {
            self.propagate_env(c);
        }
    }

    /// Runs incremental two-pass measure & arrange starting at `root` only when dirty.
    pub fn layout(&mut self, viewport: Size) {
        let vp_rect = Rect::new(0, 0, viewport.width, viewport.height);
        let next_resp = ResponsiveClass::from_logical_width(viewport.width);
        if self.env.responsive != next_resp {
            let mut env = self.env;
            env.responsive = next_resp;
            self.set_environment(env);
        }
        self.damage.set_viewport(vp_rect);
        let Some(root) = self.root else {
            return;
        };
        let needs_layout = self.slot(root).is_some_and(|s| {
            s.dirty.contains(DirtyFlags::LAYOUT)
                || s.bounds.width != viewport.width
                || s.bounds.height != viewport.height
        });
        if !needs_layout {
            return;
        }
        self.layout_passes += 1;
        let constraints = LayoutConstraints::tight(viewport);
        self.measure_node(root, constraints);
        self.arrange_node(root, vp_rect);
        self.rebuild_semantics();
        self.rebuild_focus_order();
    }

    fn measure_node(&mut self, id: NodeId, incoming: LayoutConstraints) -> MeasureResult {
        let Some((visible, style, dirty_layout, cached, cached_meas, children)) =
            self.slot(id).map(|s| {
                (
                    s.visible,
                    s.style,
                    s.dirty.contains(DirtyFlags::LAYOUT),
                    s.cached_constraints,
                    s.measured,
                    s.children.clone(),
                )
            })
        else {
            return MeasureResult::default();
        };
        if !visible {
            if let Some(s) = self.slot_mut(id) {
                s.measured = MeasureResult::default();
                s.cached_constraints = Some(incoming);
            }
            return MeasureResult::default();
        }
        let eff = style.apply_constraints(incoming);
        if !dirty_layout && cached == Some(eff) {
            self.layout_cache_hits += 1;
            return cached_meas;
        }
        self.layout_cache_misses += 1;
        let inner_constraints = eff.shrink(style.padding);
        let child_constraints = self
            .slot(id)
            .and_then(|s| s.component.as_ref())
            .map(|c| c.child_measure_constraints(inner_constraints))
            .unwrap_or(inner_constraints);
        let mut child_measures = Vec::with_capacity(children.len());
        for c in children {
            child_measures.push(self.measure_node(
                c,
                LayoutConstraints::loose(Size::new(
                    child_constraints.max_w,
                    child_constraints.max_h,
                )),
            ));
        }
        let env = self.env;
        let mut measured = MeasureResult::default();
        if let Some(mut comp) = self.slot_mut(id).and_then(|s| s.component.take()) {
            measured = comp.measure(eff, &child_measures, &env);
            if let Some(s) = self.slot_mut(id) {
                s.component = Some(comp);
            }
        }
        if let Some(ratio) = style.aspect_ratio {
            if ratio > 0.0 && measured.size.width > 0 {
                measured.size.height = ((measured.size.width as f32) / ratio).round() as u32;
            }
        }
        measured.size = eff.clamp(measured.size.width, measured.size.height);
        if let Some(s) = self.slot_mut(id) {
            s.measured = measured;
            s.cached_constraints = Some(eff);
        }
        measured
    }

    fn arrange_node(&mut self, id: NodeId, bounds: Rect) {
        let Some((visible, old_bounds, children)) = self
            .slot(id)
            .map(|s| (s.visible, s.bounds, s.children.clone()))
        else {
            return;
        };
        if let Some(s) = self.slot_mut(id) {
            s.bounds = bounds;
            s.dirty.remove(DirtyFlags::LAYOUT);
        }
        if old_bounds != bounds {
            if old_bounds.width > 0 && old_bounds.height > 0 {
                self.damage.add_rect(old_bounds);
            }
            if bounds.width > 0 && bounds.height > 0 {
                self.damage.add_rect(bounds);
            }
        }
        if !visible {
            return;
        }
        let child_measures: Vec<MeasureResult> = children
            .iter()
            .map(|&c| self.slot(c).map(|s| s.measured).unwrap_or_default())
            .collect();
        let env = self.env;
        let mut child_rects = Vec::new();
        if let Some(mut comp) = self.slot_mut(id).and_then(|s| s.component.take()) {
            child_rects = comp.arrange(bounds, &child_measures, &env);
            if let Some(s) = self.slot_mut(id) {
                s.component = Some(comp);
            }
        }
        for (idx, c) in children.into_iter().enumerate() {
            let r = child_rects.get(idx).copied().unwrap_or(bounds);
            let needs_remeasure = self.slot(c).is_some_and(|s| {
                s.visible
                    && r.width > 0
                    && s.cached_constraints.is_some_and(|cc| r.width < cc.max_w)
            });
            if needs_remeasure {
                let re_h = self
                    .slot(c)
                    .and_then(|s| s.cached_constraints.map(|cc| cc.max_h))
                    .unwrap_or(r.height)
                    .max(r.height);
                self.measure_node(c, LayoutConstraints::loose(Size::new(r.width, re_h)));
            }
            self.arrange_node(c, r);
        }
    }

    /// Paints the retained tree through `Painter`, clearing paint dirty flags.
    pub fn paint(&mut self, painter: &mut Painter<'_>) {
        let Some(root) = self.root else {
            return;
        };
        self.paint_node(root, painter, None);
    }

    /// Incrementally paints only nodes that are dirty or intersect `damage`.
    /// Clean subtrees outside `damage` are skipped in O(1).
    pub fn paint_dirty(&mut self, painter: &mut Painter<'_>, damage: &[Rect]) {
        let Some(root) = self.root else {
            return;
        };
        if damage.is_empty() {
            return;
        }
        self.paint_node(root, painter, Some(damage));
    }

    /// Returns the logical rect of the currently focused text input/area, if any,
    /// so Wayland hosts can sync `zwp_text_input_v3` enablement & caret position.
    pub fn focused_text_input_rect(&self) -> Option<Rect> {
        let id = self.focused()?;
        let slot = self.slot(id)?;
        let sem = slot.component.as_ref()?.semantics(
            id,
            slot.bounds,
            NodeInteraction {
                hovered: self.hovered == Some(id),
                pressed: self.pressed == Some(id),
                focused: true,
                enabled: slot.enabled,
                visible: slot.visible,
            },
        )?;
        matches!(sem.role, A11yRole::TextInput | A11yRole::TextArea).then_some(slot.bounds)
    }

    fn paint_node(&mut self, id: NodeId, painter: &mut Painter<'_>, damage: Option<&[Rect]>) {
        let Some((visible, enabled, bounds, children, subtree_dirty, node_dirty)) =
            self.slot(id).map(|s| {
                (
                    s.visible,
                    s.enabled,
                    s.bounds,
                    s.children.clone(),
                    s.subtree_dirty,
                    s.dirty.contains(DirtyFlags::PAINT),
                )
            })
        else {
            return;
        };
        if !visible || bounds.width == 0 || bounds.height == 0 {
            if let Some(s) = self.slot_mut(id) {
                s.dirty.remove(DirtyFlags::PAINT);
                s.subtree_dirty = false;
            }
            return;
        }
        if let Some(dmg) = damage {
            let hits = dmg.iter().any(|d| rects_overlap(*d, bounds));
            if !subtree_dirty && !node_dirty && !hits {
                self.dirty_paint_skips += 1;
                return;
            }
        }
        self.paint_visits += 1;
        let interaction = NodeInteraction {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused() == Some(id),
            enabled,
            visible,
        };
        let env = self.env;
        let (clips, offset, opacity) = {
            let Some(comp) = self.slot(id).and_then(|s| s.component.as_ref()) else {
                return;
            };
            (comp.clips_children(), comp.child_offset(), comp.opacity())
        };

        let pushed_op = opacity < 0.999;
        if pushed_op {
            painter.push_opacity(opacity);
        }
        if let Some(comp) = self.slot(id).and_then(|s| s.component.as_ref()) {
            comp.paint(painter, bounds, interaction, &env);
        }
        if clips || offset.x != 0 || offset.y != 0 {
            if clips {
                painter.push_clip(bounds);
            } else {
                painter.save();
            }
            if offset.x != 0 || offset.y != 0 {
                painter.translate(offset.x, offset.y);
            }
            for c in children {
                self.paint_node(c, painter, damage);
            }
            painter.restore();
        } else {
            for c in children {
                self.paint_node(c, painter, damage);
            }
        }
        if let Some(comp) = self.slot(id).and_then(|s| s.component.as_ref()) {
            comp.paint_after_children(painter, bounds, interaction, &env);
        }
        if interaction.focused {
            painter.draw_focus_ring(bounds, 8.0);
        }
        if pushed_op {
            painter.restore();
        }
        if let Some(s) = self.slot_mut(id) {
            s.dirty.remove(DirtyFlags::PAINT);
            s.subtree_dirty = false;
        }
    }

    /// Rebuilds the live accessibility tree from component semantics.
    /// When a modal scope is active, background nodes are excluded so screen
    /// readers and switch access cannot leak behind the modal.
    pub fn rebuild_semantics(&mut self) -> &A11yTree {
        let mut tree = A11yTree::default();
        let start = self.modal_stack.last().copied().or(self.root);
        if let Some(root) = start {
            self.collect_semantics(root, None, &mut tree);
            tree.normalize_hierarchy();
        }
        self.last_a11y_tree = tree;
        &self.last_a11y_tree
    }

    fn collect_semantics(&mut self, id: NodeId, parent_a11y_id: Option<u64>, out: &mut A11yTree) {
        let Some((visible, enabled, bounds, children)) = self
            .slot(id)
            .map(|s| (s.visible, s.enabled, s.bounds, s.children.clone()))
        else {
            return;
        };
        if !visible {
            return;
        }
        let interaction = NodeInteraction {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused() == Some(id),
            enabled,
            visible,
        };
        let mut next_parent = parent_a11y_id;
        if let Some(comp) = self.slot(id).and_then(|s| s.component.as_ref()) {
            if let Some(mut node) = comp.semantics(id, bounds, interaction) {
                if !enabled {
                    node.disabled = true;
                }
                if interaction.focused {
                    node.focused = true;
                }
                node.parent_id = parent_a11y_id;
                let this_id = node.id;
                out.push(node);
                next_parent = Some(this_id);
            }
        }
        if let Some(s) = self.slot_mut(id) {
            s.dirty.remove(DirtyFlags::SEMANTICS);
        }
        for c in children {
            self.collect_semantics(c, next_parent, out);
        }
    }

    /// Deterministic event dispatch: hit-test → Capture → Target → Bubble → defaults.
    pub fn dispatch_event(&mut self, event: UiEvent) -> EventOutcome {
        // Tab / Shift+Tab / directional focus navigation & Escape modal cancel.
        if let UiEvent::KeyDown {
            keycode: code,
            modifiers,
            ..
        } = &event
        {
            if *code == keycode::TAB {
                if modifiers.shift {
                    self.focus_prev();
                } else {
                    self.focus_next();
                }
                return EventOutcome::Handled;
            }
        }

        // Determine target node honoring modal trap and pointer capture.
        let target = if matches!(event, UiEvent::Accessibility(_)) || event.is_keyboard() {
            let focused = self.focused();
            if let Some(modal) = self.modal_stack.last().copied() {
                match focused {
                    Some(f) if self.is_descendant_or_self(f, modal) => Some(f),
                    _ => Some(modal),
                }
            } else {
                focused.or(self.root)
            }
        } else if let Some(cap) = self.pointer_capture {
            Some(cap)
        } else if matches!(event, UiEvent::TouchCancel { .. } | UiEvent::PointerCancel) {
            self.pressed.or_else(|| self.focused()).or(self.root)
        } else if let Some(pos) = event.pointer_position() {
            self.hit_test(pos)
        } else {
            self.root
        };

        let Some(target_id) = target else {
            return EventOutcome::Ignored;
        };

        // Block pointer events from leaking behind an active modal.
        if event.is_pointer_or_touch() {
            if let Some(modal) = self.modal_stack.last().copied() {
                if !self.is_descendant_or_self(target_id, modal) {
                    return EventOutcome::Cancelled;
                }
            }
        }

        // Track hover & press states cleanly.
        match &event {
            UiEvent::PointerMove { .. } => {
                if self.hovered != Some(target_id) {
                    if let Some(old) = self.hovered {
                        self.mark_dirty(old, DirtyFlags::PAINT);
                    }
                    self.hovered = Some(target_id);
                    self.mark_dirty(target_id, DirtyFlags::PAINT);
                }
            }
            UiEvent::PointerDown {
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { .. } => {
                if self.pressed != Some(target_id) {
                    self.pressed = Some(target_id);
                    self.mark_dirty(target_id, DirtyFlags::PAINT);
                }
                if self.can_focus_node(target_id) {
                    self.set_focus(target_id);
                }
            }
            UiEvent::PointerUp { .. }
            | UiEvent::TouchUp { .. }
            | UiEvent::PointerCancel
            | UiEvent::TouchCancel { .. } => {
                if let Some(old) = self.pressed.take() {
                    self.mark_dirty(old, DirtyFlags::PAINT);
                }
            }
            UiEvent::PointerLeave => {
                if let Some(old) = self.hovered.take() {
                    self.mark_dirty(old, DirtyFlags::PAINT);
                }
            }
            _ => {}
        }

        // Build ancestor path root → ... → target.
        let mut path = Vec::new();
        let mut cur = Some(target_id);
        while let Some(id) = cur {
            path.push(id);
            cur = self.parent(id);
        }
        path.reverse();

        let mut outcome = EventOutcome::Ignored;

        // 1. Capture phase (root → parent of target).
        for &node_id in path.iter().take(path.len().saturating_sub(1)) {
            let r = self.invoke_node_event(node_id, EventPhase::Capture, &event);
            if r.is_consumed() {
                outcome = r;
            }
            if r.stops_propagation() {
                self.release_pointer_on_up(&event);
                return r;
            }
        }

        // 2. Target phase.
        let target_res = self.invoke_node_event(target_id, EventPhase::Target, &event);
        if target_res.is_consumed() {
            outcome = target_res;
        }
        if target_res.stops_propagation() {
            self.release_pointer_on_up(&event);
            return target_res;
        }

        // 3. Bubble phase (parent of target → root).
        if path.len() > 1 {
            for &node_id in path[..path.len() - 1].iter().rev() {
                let r = self.invoke_node_event(node_id, EventPhase::Bubble, &event);
                if r.is_consumed() {
                    outcome = r;
                }
                if r.stops_propagation() {
                    self.release_pointer_on_up(&event);
                    return r;
                }
            }
        }

        // 4. Default Escape modal dismissal and directional focus navigation if unhandled.
        if !outcome.is_consumed() {
            if let UiEvent::KeyDown { keycode: code, .. } = event {
                if code == keycode::ESC {
                    if let Some(modal) = self.modal_stack.last().copied() {
                        let dismissible = self
                            .slot(modal)
                            .and_then(|s| s.component.as_ref())
                            .is_some_and(|c| c.is_dismissible());
                        if dismissible {
                            self.set_visible(modal, false);
                            self.pending_commands
                                .push(CommandId::new("dialog.dismissed"));
                            self.rebuild_semantics();
                            outcome = EventOutcome::StopPropagation;
                        }
                    }
                } else if matches!(code, keycode::RIGHT | keycode::DOWN) {
                    if self.move_focus_directional(code).is_some() {
                        outcome = EventOutcome::Handled;
                    }
                } else if matches!(code, keycode::LEFT | keycode::UP)
                    && self.move_focus_directional(code).is_some()
                {
                    outcome = EventOutcome::Handled;
                }
            } else if matches!(event, UiEvent::Accessibility(A11yAction::Focus))
                && self.can_focus_node(target_id)
            {
                self.set_focus(target_id);
                outcome = EventOutcome::Handled;
            }
        }

        self.release_pointer_on_up(&event);
        outcome
    }

    fn release_pointer_on_up(&mut self, event: &UiEvent) {
        if matches!(
            event,
            UiEvent::PointerUp { .. }
                | UiEvent::TouchUp { .. }
                | UiEvent::PointerCancel
                | UiEvent::TouchCancel { .. }
        ) {
            self.pointer_capture = None;
        }
    }

    fn invoke_node_event(
        &mut self,
        id: NodeId,
        phase: EventPhase,
        event: &UiEvent,
    ) -> EventOutcome {
        let Some((visible, enabled, bounds)) =
            self.slot(id).map(|s| (s.visible, s.enabled, s.bounds))
        else {
            return EventOutcome::Ignored;
        };
        if !visible
            || (!enabled
                && !matches!(
                    event,
                    UiEvent::WindowResized(_)
                        | UiEvent::WindowScaleChanged(_)
                        | UiEvent::WindowScale120Changed(_)
                        | UiEvent::WindowDecorationChanged(_)
                ))
        {
            return EventOutcome::Ignored;
        }
        let interaction = NodeInteraction {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused() == Some(id),
            enabled,
            visible,
        };
        let env = self.env;
        let Some(mut comp) = self.slot_mut(id).and_then(|s| s.component.take()) else {
            return EventOutcome::Ignored;
        };
        let mut cmds = std::mem::take(&mut self.pending_commands);
        let mut anns = std::mem::take(&mut self.pending_announcements);
        let mut ctx = EventContext {
            node: id,
            phase,
            env: &env,
            bounds,
            interaction,
            pending_commands: &mut cmds,
            request_focus: None,
            release_focus: false,
            capture_pointer: false,
            release_pointer: false,
            dirty: DirtyFlags::NONE,
            announcements: &mut anns,
            clipboard_write: None,
            clipboard_read: self.clipboard_mirror.clone(),
        };
        let out = comp.handle_event(event, &mut ctx);
        let dirty = ctx.dirty;
        let req_focus = ctx.request_focus;
        let rel_focus = ctx.release_focus;
        let cap_ptr = ctx.capture_pointer;
        let rel_ptr = ctx.release_pointer;
        let clip_w = ctx.clipboard_write.take();
        self.pending_commands = cmds;
        self.pending_announcements = anns;
        if let Some(s) = self.slot_mut(id) {
            s.component = Some(comp);
        }
        if !dirty.is_empty() {
            self.mark_dirty(id, dirty);
        }
        if let Some(text) = clip_w {
            self.clipboard_mirror = Some(text);
        }
        if cap_ptr {
            self.pointer_capture = Some(id);
        } else if rel_ptr && self.pointer_capture == Some(id) {
            self.pointer_capture = None;
        }
        if let Some(f) = req_focus {
            self.set_focus(f);
        } else if rel_focus && self.focused() == Some(id) {
            self.focus.clear_focus();
            self.mark_dirty(id, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        out
    }

    /// Deepest visible node containing `pos`, respecting scroll offsets and clipping.
    pub fn hit_test(&self, pos: Point) -> Option<NodeId> {
        let root = self.root?;
        self.hit_test_node(root, pos)
    }

    fn hit_test_node(&self, id: NodeId, pos: Point) -> Option<NodeId> {
        let slot = self.slot(id)?;
        if !slot.visible || !slot.bounds.contains(pos) {
            return None;
        }
        let comp = slot.component.as_ref()?;
        let off = comp.child_offset();
        let child_pos = Point {
            x: pos.x - off.x,
            y: pos.y - off.y,
        };
        // Reverse paint order so front-most siblings win hit testing.
        for &c in slot.children.iter().rev() {
            if let Some(hit) = self.hit_test_node(c, child_pos) {
                return Some(hit);
            }
        }
        Some(id)
    }

    pub fn focus_next(&mut self) -> Option<NodeId> {
        let old = self.focused();
        let next = self.focus.focus_next().map(NodeId::from_raw);
        if let Some(o) = old {
            self.mark_dirty(o, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        if let Some(n) = next {
            self.mark_dirty(n, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        next
    }

    pub fn focus_prev(&mut self) -> Option<NodeId> {
        let old = self.focused();
        let prev = self.focus.focus_prev().map(NodeId::from_raw);
        if let Some(o) = old {
            self.mark_dirty(o, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        if let Some(p) = prev {
            self.mark_dirty(p, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        prev
    }

    pub fn set_focus(&mut self, id: NodeId) -> bool {
        if !self.can_focus_node(id) {
            return false;
        }
        let old = self.focused();
        let ok = self.focus.set_focus(id.raw());
        if ok {
            if let Some(o) = old {
                self.mark_dirty(o, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            }
            self.mark_dirty(id, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
        }
        ok
    }

    /// Spatial focus traversal using arrow keys inside the active scope.
    pub fn move_focus_directional(&mut self, code: u32) -> Option<NodeId> {
        let cur = self.focused()?;
        let cur_b = self.bounds(cur)?;
        let cx = cur_b.x + (cur_b.width as i32) / 2;
        let cy = cur_b.y + (cur_b.height as i32) / 2;
        let mut order = Vec::new();
        let start = self.modal_stack.last().copied().or(self.root)?;
        self.collect_focusable(start, &mut order);
        let mut best: Option<(i64, NodeId)> = None;
        for raw in order {
            let cand = NodeId::from_raw(raw);
            if cand == cur {
                continue;
            }
            let Some(b) = self.bounds(cand) else { continue };
            let px = b.x + (b.width as i32) / 2;
            let py = b.y + (b.height as i32) / 2;
            let dx = px - cx;
            let dy = py - cy;
            let valid = match code {
                keycode::RIGHT => dx > 4,
                keycode::LEFT => dx < -4,
                keycode::DOWN => dy > 4,
                keycode::UP => dy < -4,
                _ => false,
            };
            if !valid {
                continue;
            }
            let dist = (dx as i64) * (dx as i64) + (dy as i64) * (dy as i64);
            if best.is_none_or(|(bd, _)| dist < bd) {
                best = Some((dist, cand));
            }
        }
        if let Some((_, target)) = best {
            self.set_focus(target);
            Some(target)
        } else {
            None
        }
    }

    pub fn take_clipboard_mirror(&mut self) -> Option<String> {
        self.clipboard_mirror.clone()
    }

    fn can_focus_node(&self, id: NodeId) -> bool {
        let Some(s) = self.slot(id) else { return false };
        if !s.visible || !s.enabled {
            return false;
        }
        s.component
            .as_ref()
            .is_some_and(|c| !matches!(c.focus_policy(), FocusPolicy::None))
    }

    fn is_descendant_or_self(&self, candidate: NodeId, ancestor: NodeId) -> bool {
        let mut cur = Some(candidate);
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            cur = self.parent(id);
        }
        false
    }

    fn sync_modal_stack(&mut self) {
        let mut modals = Vec::new();
        if let Some(root) = self.root {
            self.find_visible_modals(root, &mut modals);
        }
        if modals != self.modal_stack {
            while self.focus.is_trapped() {
                self.focus.pop_trap();
            }
            self.modal_stack = modals;
            let stack_copy = self.modal_stack.clone();
            for modal in stack_copy {
                let mut ids = Vec::new();
                self.collect_focusable(modal, &mut ids);
                self.focus.push_trap(ids);
            }
        }
    }

    fn find_visible_modals(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let Some(s) = self.slot(id) else { return };
        if !s.visible {
            return;
        }
        if s.is_focus_scope {
            out.push(id);
        }
        for &c in &s.children {
            self.find_visible_modals(c, out);
        }
    }

    fn rebuild_focus_order(&mut self) {
        let Some(root) = self.root else {
            self.focus.set_order(Vec::new());
            return;
        };
        let mut ids = Vec::new();
        self.collect_focusable(root, &mut ids);
        self.focus.set_order(ids);
        if let Some(modal) = self.modal_stack.last().copied() {
            let mut m_ids = Vec::new();
            self.collect_focusable(modal, &mut m_ids);
            while self.focus.is_trapped() {
                self.focus.pop_trap();
            }
            self.focus.push_trap(m_ids);
        }
    }

    fn collect_focusable(&self, id: NodeId, out: &mut Vec<u64>) {
        let Some(s) = self.slot(id) else { return };
        if !s.visible || !s.enabled {
            return;
        }
        if let Some(comp) = s.component.as_ref() {
            if !matches!(comp.focus_policy(), FocusPolicy::None) {
                out.push(id.raw());
            }
        }
        for &c in &s.children {
            self.collect_focusable(c, out);
        }
    }

    fn detach_from_parent(&mut self, child: NodeId) {
        if let Some(p) = self.parent(child) {
            if let Some(ps) = self.slot_mut(p) {
                ps.children.retain(|&c| c != child);
            }
        }
        if let Some(cs) = self.slot_mut(child) {
            cs.parent = None;
        }
    }

    fn slot(&self, id: NodeId) -> Option<&NodeSlot> {
        let s = self.slots.get(id.index as usize)?;
        (s.alive && s.generation == id.generation).then_some(s)
    }

    fn slot_mut(&mut self, id: NodeId) -> Option<&mut NodeSlot> {
        let s = self.slots.get_mut(id.index as usize)?;
        (s.alive && s.generation == id.generation).then_some(s)
    }

    /// Convenience helper exposing `A11yRole` check for tests.
    pub fn a11y_roles(&self) -> Vec<A11yRole> {
        self.last_a11y_tree.nodes.iter().map(|n| n.role).collect()
    }

    /// Walks live nodes and reports contradictory `LayoutStyle` constraints and
    /// visible nodes that collapsed to zero width or height after layout.
    pub fn inspect_tree_diagnostics(
        &self,
    ) -> Vec<(NodeId, crate::runtime::layout_engine::LayoutDiagnostic)> {
        use crate::runtime::layout_engine::{
            diagnose_style, LayoutDiagnostic, LayoutDiagnosticKind,
        };
        let mut out = Vec::new();
        let Some(root) = self.root else { return out };
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(slot) = self.slot(id) else { continue };
            for d in diagnose_style(&slot.style) {
                out.push((id, d));
            }
            if slot.visible && (slot.bounds.width == 0 || slot.bounds.height == 0) {
                out.push((
                    id,
                    LayoutDiagnostic {
                        kind: LayoutDiagnosticKind::ZeroSizeVisible,
                        message: format!(
                            "visible node {id:?} laid out with bounds {:?}",
                            slot.bounds
                        ),
                    },
                ));
            }
            for &c in slot.children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}
