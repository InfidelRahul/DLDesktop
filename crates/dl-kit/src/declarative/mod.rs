// SPDX-License-Identifier: MIT OR Apache-2.0
//! `DLDeclarative`: Rust-native declarative, reactive UI layer built directly
//! atop `dl_kit::runtime` (`ComponentTree`, `UiNode`, `reconcile_children`,
//! `Observable`/`State`/`Binding`, `track_reads`, `NavigationStackState`) and
//! `dl_kit::components::*`.
//!
//! Zero duplicate component tree, zero duplicate layout engine, zero duplicate
//! state container, zero duplicate renderer.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use dl_core::{AccentColor, Size, ThemeMode};
use dl_ui::Canvas;

use crate::components::*;
use crate::controls::ButtonVariant;
use crate::icon_system::IconName;
use crate::layout::InsetsPx;
use crate::runtime::{
    mount_root, reconcile_children, track_reads, AnimationScheduler, Binding, CommandId, Component,
    ComponentTree, Environment, LengthSpec, NavigationStackState, NodeId, Painter,
    SubscriptionGuard, TreeError, UiNode,
};

/// Inherited appearance settings and typed dependency-injection map propagated
/// through `ViewContext` during declarative rendering.
#[derive(Clone)]
pub struct EnvironmentValues {
    pub theme_mode: ThemeMode,
    pub accent: AccentColor,
    pub scale: i32,
    pub touch_first: bool,
    pub reduce_motion: bool,
    pub high_contrast: bool,
    pub font_base_px: f32,
    pub glass_blur_pct: u8,
    pub glass_opacity_pct: u8,
    pub glass_tint: Option<dl_core::ColorRgba>,
    pub dock_position: dl_core::DockPosition,
    pub blur_enabled: bool,
    pub hardware_accelerated: bool,
    pub density: dl_design::DensityMode,
    injected: BTreeMap<TypeId, Rc<dyn Any>>,
}

impl Default for EnvironmentValues {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            accent: AccentColor::Blue,
            scale: 1,
            touch_first: false,
            reduce_motion: false,
            high_contrast: false,
            font_base_px: 13.0,
            glass_blur_pct: dl_design::HLG_DEFAULT_BLUR_PCT,
            glass_opacity_pct: dl_design::HLG_DEFAULT_OPACITY_PCT,
            glass_tint: None,
            dock_position: dl_core::DockPosition::Bottom,
            blur_enabled: true,
            hardware_accelerated: true,
            density: dl_design::DensityMode::PointerFirst,
            injected: BTreeMap::new(),
        }
    }
}

impl EnvironmentValues {
    pub fn from_env(env: &Environment) -> Self {
        Self {
            theme_mode: env.theme_mode,
            accent: env.accent,
            scale: env.scale,
            touch_first: env.touch_first,
            reduce_motion: env.reduce_motion,
            high_contrast: env.high_contrast,
            font_base_px: env.text_base_px,
            glass_blur_pct: env.glass_blur_pct,
            glass_opacity_pct: env.glass_opacity_pct,
            glass_tint: env.glass_tint,
            dock_position: env.dock_position,
            blur_enabled: env.material_policy.quality == dl_core::MaterialQuality::GlassBlur,
            hardware_accelerated: env.material_policy.quality != dl_core::MaterialQuality::Solid,
            density: if env.touch_first {
                dl_design::DensityMode::TouchFirst
            } else {
                dl_design::DensityMode::PointerFirst
            },
            injected: BTreeMap::new(),
        }
    }

    /// Resolves the canonical `dl_design::DesignSystem` for this view subtree.
    pub fn design_system(&self) -> dl_design::DesignSystem {
        dl_design::DesignSystem {
            theme_id: dl_design::ThemeId::HLG,
            appearance: match self.theme_mode {
                ThemeMode::Light => dl_design::AppearancePreference::Light,
                ThemeMode::Dark => dl_design::AppearancePreference::Dark,
            },
            system_mode: self.theme_mode,
            accent: self.accent,
            high_contrast: self.high_contrast,
            reduce_motion: self.reduce_motion,
            density: self.density,
            scale: self.scale,
            scale_120: 0,
            text_base_px: self.font_base_px,
            glass_blur_pct: self.glass_blur_pct,
            glass_opacity_pct: self.glass_opacity_pct,
            glass_tint: self.glass_tint,
            dock_position: self.dock_position,
            blur_enabled: self.blur_enabled,
            hardware_accelerated: self.hardware_accelerated,
        }
    }

    /// Resolves the canonical `dl_design::ResolvedTheme` for this view subtree.
    pub fn resolved_theme(&self) -> dl_design::ResolvedTheme {
        self.design_system().resolve()
    }

    pub fn inject<T: 'static>(&mut self, value: T) {
        self.injected.insert(TypeId::of::<T>(), Rc::new(value));
    }

    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.injected
            .get(&TypeId::of::<T>())
            .and_then(|v| v.downcast_ref::<T>())
    }
}

/// Read/write context supplied to every `View::build` evaluation.
pub struct ViewContext<'a> {
    pub env: &'a EnvironmentValues,
    pub nav: &'a NavigationStackState,
}

/// Core declarative view trait lowering directly to a `dl_kit::runtime::UiNode`
/// subtree owned by the single authoritative `ComponentTree`.
pub trait View {
    fn build(&self, ctx: &ViewContext<'_>) -> UiNode;
}

impl<F> View for F
where
    F: Fn(&ViewContext<'_>) -> UiNode,
{
    fn build(&self, ctx: &ViewContext<'_>) -> UiNode {
        self(ctx)
    }
}

/// Type-erased reusable declarative view.
pub struct AnyView(Box<dyn Fn(&ViewContext<'_>) -> UiNode>);

impl AnyView {
    pub fn new<V: View + 'static>(view: V) -> Self {
        Self(Box::new(move |ctx| view.build(ctx)))
    }
}

impl View for AnyView {
    fn build(&self, ctx: &ViewContext<'_>) -> UiNode {
        (self.0)(ctx)
    }
}

/// Embeds any custom imperative `dl_kit::runtime::Component` seamlessly inside
/// a declarative `View` (supporting hybrid applications).
pub struct HybridView<F: Fn() -> C, C: Component>(pub F);

impl<F: Fn() -> C, C: Component> View for HybridView<F, C> {
    fn build(&self, _ctx: &ViewContext<'_>) -> UiNode {
        UiNode::new((self.0)())
    }
}

/// Explicit animation transaction wrapping state mutations with an optional
/// duration/easing/spring spec (collapsed immediately when `reduce_motion` is true).
#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    pub tag: String,
    pub duration_ms: u32,
    pub spring: Option<crate::runtime::SpringSpec>,
    pub curve: crate::tokens::MotionCurve,
}

impl Transaction {
    pub fn tween(
        tag: impl Into<String>,
        duration_ms: u32,
        curve: crate::tokens::MotionCurve,
    ) -> Self {
        Self {
            tag: tag.into(),
            duration_ms,
            spring: None,
            curve,
        }
    }

    pub fn spring(tag: impl Into<String>, spec: crate::runtime::SpringSpec) -> Self {
        Self {
            tag: tag.into(),
            duration_ms: 240,
            spring: Some(spec),
            curve: crate::tokens::MotionCurve::SpringSettle,
        }
    }

    /// Runs `mutate` and enqueues the transition on `scheduler`.
    pub fn apply<R>(
        self,
        scheduler: &mut AnimationScheduler,
        from: f32,
        to: f32,
        mutate: impl FnOnce() -> R,
    ) -> (R, crate::runtime::AnimationId) {
        let out = mutate();
        let id = match self.spring {
            Some(spec) => scheduler.animate_spring(None, self.tag, from, to, spec),
            None => scheduler.start_tween(self.tag, from, to, self.duration_ms, self.curve),
        };
        (out, id)
    }
}

/// Declarative insertion/removal transition descriptor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransitionSpec {
    None,
    Fade { duration_ms: u32 },
    Slide { dx: f32, dy: f32, duration_ms: u32 },
    Scale { from: f32, duration_ms: u32 },
}

impl TransitionSpec {
    pub fn duration_ms(self, reduce_motion: bool) -> u32 {
        if reduce_motion {
            return 0;
        }
        match self {
            Self::None => 0,
            Self::Fade { duration_ms }
            | Self::Slide { duration_ms, .. }
            | Self::Scale { duration_ms, .. } => duration_ms,
        }
    }
}

/// Diagnostic finding produced by the developer preview inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewDiagnostic {
    pub severity: &'static str,
    pub node_id: u64,
    pub message: String,
}

/// Hosts a reactive declarative `View` directly inside a shared `ComponentTree`.
/// Automatically tracks every `State`/`Observable` read during `build()`,
/// invalidates cleanly (and invokes any registered `on_invalidate` runtime
/// scheduler callback) when any dependency changes, and reconciles updates in
/// place via `reconcile_children` (never builds a second component tree).
pub struct ViewHost<V: View> {
    pub view: V,
    pub env: EnvironmentValues,
    pub nav: NavigationStackState,
    pub animations: AnimationScheduler,
    root_id: Option<NodeId>,
    dirty: Rc<Cell<bool>>,
    on_invalidate: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    _deps: Vec<SubscriptionGuard>,
    reconcile_count: u64,
}

impl<V: View> ViewHost<V> {
    pub fn new(view: V, env: EnvironmentValues) -> Self {
        let reduce = env.reduce_motion;
        Self {
            view,
            env,
            nav: NavigationStackState::new("root"),
            animations: AnimationScheduler::new(reduce),
            root_id: None,
            dirty: Rc::new(Cell::new(true)),
            on_invalidate: Rc::new(RefCell::new(None)),
            _deps: Vec::new(),
            reconcile_count: 0,
        }
    }

    /// Connects `ViewHost` invalidations to an external app/compositor frame
    /// scheduler so reactive state mutations actively trigger re-renders.
    pub fn set_on_invalidate(&self, cb: Rc<dyn Fn()>) {
        *self.on_invalidate.borrow_mut() = Some(cb);
    }

    pub fn clear_on_invalidate(&self) {
        *self.on_invalidate.borrow_mut() = None;
    }

    pub fn root_id(&self) -> Option<NodeId> {
        self.root_id
    }

    pub fn reconcile_count(&self) -> u64 {
        self.reconcile_count
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty.get()
    }

    pub fn invalidate(&self) {
        self.dirty.set(true);
        if let Some(cb) = self.on_invalidate.borrow().as_ref() {
            cb();
        }
    }

    pub fn set_environment(&mut self, env: EnvironmentValues) {
        self.animations.set_reduce_motion(env.reduce_motion);
        self.env = env;
        self.invalidate();
    }

    /// Advances the shared declarative animation scheduler by `dt_ms`.
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        let updated = self.animations.tick(dt_ms) > 0;
        self.animations.prune_completed();
        updated
    }

    /// Evaluates `mutate` inside an explicit animation transaction scheduled on `self.animations`.
    pub fn with_animation<R>(
        &mut self,
        tx: Transaction,
        from: f32,
        to: f32,
        mutate: impl FnOnce() -> R,
    ) -> (R, crate::runtime::AnimationId) {
        let res = tx.apply(&mut self.animations, from, to, mutate);
        self.invalidate();
        res
    }

    fn evaluate(&mut self) -> UiNode {
        let ctx = ViewContext {
            env: &self.env,
            nav: &self.nav,
        };
        let (spec, registrars) = track_reads(|| self.view.build(&ctx));
        let flag = Rc::clone(&self.dirty);
        let hook = Rc::clone(&self.on_invalidate);
        self._deps = registrars
            .into_iter()
            .map(|reg| {
                let f = Rc::clone(&flag);
                let h = Rc::clone(&hook);
                reg(Rc::new(move || {
                    f.set(true);
                    if let Some(cb) = h.borrow().as_ref() {
                        cb();
                    }
                }))
            })
            .collect();
        self.dirty.set(false);
        spec
    }

    /// Initial mount onto `tree`.
    pub fn mount(&mut self, tree: &mut ComponentTree) -> Result<NodeId, TreeError> {
        let spec = self.evaluate();
        let id = mount_root(tree, spec)?;
        self.root_id = Some(id);
        self.reconcile_count += 1;
        Ok(id)
    }

    /// Reconciles `tree` only when at least one tracked dependency invalidated the view.
    pub fn sync(&mut self, tree: &mut ComponentTree) -> Result<bool, TreeError> {
        if !self.dirty.get() && self.root_id.is_some() {
            return Ok(false);
        }
        let spec = self.evaluate();
        if let Some(root) = self.root_id {
            if tree.is_alive(root) && tree.component_type_id(root) == Some(spec.type_id) {
                tree.set_style(root, spec.style);
                tree.set_node_enabled_visible(root, spec.enabled, spec.visible);
                reconcile_children(tree, root, spec.children)?;
                self.reconcile_count += 1;
                return Ok(true);
            }
        }
        let id = mount_root(tree, spec)?;
        self.root_id = Some(id);
        self.reconcile_count += 1;
        Ok(true)
    }
}

/// Fluent view modifiers returning an updated `UiNode`.
pub trait ViewNodeExt {
    fn with_padding(self, pad: InsetsPx) -> UiNode;
    fn with_grow(self, weight: f32) -> UiNode;
    fn with_fixed_size(self, w: u32, h: u32) -> UiNode;
    fn with_key(self, key: impl Into<String>) -> UiNode;
    fn with_visible(self, visible: bool) -> UiNode;
    fn with_enabled(self, enabled: bool) -> UiNode;
}

impl ViewNodeExt for UiNode {
    fn with_padding(mut self, pad: InsetsPx) -> UiNode {
        self.style.padding = pad;
        self
    }

    fn with_grow(mut self, weight: f32) -> UiNode {
        self.style.width = LengthSpec::Grow(weight);
        self.style.height = LengthSpec::Grow(weight);
        self
    }

    fn with_fixed_size(mut self, w: u32, h: u32) -> UiNode {
        self.style.width = LengthSpec::Fixed(w);
        self.style.height = LengthSpec::Fixed(h);
        self
    }

    fn with_key(self, key: impl Into<String>) -> UiNode {
        self.key(key)
    }

    fn with_visible(self, visible: bool) -> UiNode {
        self.visible(visible)
    }

    fn with_enabled(self, enabled: bool) -> UiNode {
        self.enabled(enabled)
    }
}

// ---------------------------------------------------------------------------
// Declarative view constructors lowering directly to `dl_kit::components::*`
// ---------------------------------------------------------------------------

pub fn text(content: impl Into<String>) -> UiNode {
    let s = content.into();
    let s_upd = s.clone();
    UiNode::new(LabelComponent::new(s)).update::<LabelComponent>(move |l| {
        let ch = l.text != s_upd;
        l.text = s_upd;
        ch
    })
}

pub fn heading(content: impl Into<String>, px: f32) -> UiNode {
    let s = content.into();
    let s_upd = s.clone();
    UiNode::new(LabelComponent::heading(s, px)).update::<LabelComponent>(move |l| {
        let ch = l.text != s_upd || (l.font_size_px - px).abs() > 0.01;
        l.text = s_upd;
        l.font_size_px = px;
        ch
    })
}

pub fn button(label: impl Into<String>, on_click: impl FnMut() + 'static) -> UiNode {
    let lbl = label.into();
    let lbl_upd = lbl.clone();
    let cb = Rc::new(RefCell::new(on_click));
    let cb_u = Rc::clone(&cb);
    UiNode::new(ButtonComponent::new(lbl).on_click(move || (cb.borrow_mut())()))
        .update::<ButtonComponent>(move |b| {
            let ch = b.label != lbl_upd;
            b.label = lbl_upd;
            b.on_click = Some(Box::new(move || (cb_u.borrow_mut())()));
            ch
        })
}

pub fn primary_button(label: impl Into<String>, on_click: impl FnMut() + 'static) -> UiNode {
    let lbl = label.into();
    let lbl_upd = lbl.clone();
    let cb = Rc::new(RefCell::new(on_click));
    let cb_u = Rc::clone(&cb);
    UiNode::new(
        ButtonComponent::new(lbl)
            .variant(ButtonVariant::Primary)
            .on_click(move || (cb.borrow_mut())()),
    )
    .update::<ButtonComponent>(move |b| {
        let ch = b.label != lbl_upd;
        b.label = lbl_upd;
        b.variant = ButtonVariant::Primary;
        b.on_click = Some(Box::new(move || (cb_u.borrow_mut())()));
        ch
    })
}

pub fn icon_button(icon: IconName, label: impl Into<String>, cmd: impl Into<CommandId>) -> UiNode {
    UiNode::new(ButtonComponent::new(label).icon(icon).command(cmd))
}

pub fn toggle_switch(label: impl Into<String>, binding: Binding<bool>) -> UiNode {
    let lbl = label.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let mut sw = SwitchComponent::new(lbl.clone(), val);
    sw.on_change = Some(Box::new(move |next| b_cb.set(next)));
    let b_u = binding;
    UiNode::new(sw).update::<SwitchComponent>(move |s| {
        let ch = s.checked != val || s.label != lbl;
        s.label = lbl;
        s.checked = val;
        let b2 = b_u.clone();
        s.on_change = Some(Box::new(move |next| b2.set(next)));
        ch
    })
}

pub fn checkbox(label: impl Into<String>, binding: Binding<bool>) -> UiNode {
    let lbl = label.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let initial = if val {
        crate::controls::CheckState::Checked
    } else {
        crate::controls::CheckState::Unchecked
    };
    let mut cb = CheckboxComponent::new(lbl.clone(), initial);
    cb.on_change = Some(Box::new(move |st| {
        b_cb.set(matches!(st, crate::controls::CheckState::Checked))
    }));
    let b_u = binding;
    UiNode::new(cb).update::<CheckboxComponent>(move |c| {
        let next = if val {
            crate::controls::CheckState::Checked
        } else {
            crate::controls::CheckState::Unchecked
        };
        let ch = c.state != next || c.label != lbl;
        c.label = lbl;
        c.state = next;
        let b2 = b_u.clone();
        c.on_change = Some(Box::new(move |st| {
            b2.set(matches!(st, crate::controls::CheckState::Checked))
        }));
        ch
    })
}

pub fn slider(label: impl Into<String>, binding: Binding<f32>) -> UiNode {
    let lbl = label.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let mut sl = SliderComponent::new(lbl.clone(), val);
    sl.on_change = Some(Box::new(move |v| b_cb.set(v)));
    let b_u = binding;
    UiNode::new(sl).update::<SliderComponent>(move |s| {
        let ch = (s.value - val).abs() > 0.001 || s.label != lbl;
        s.label = lbl;
        s.value = val;
        let b2 = b_u.clone();
        s.on_change = Some(Box::new(move |v| b2.set(v)));
        ch
    })
}

pub fn text_field(placeholder: impl Into<String>, binding: Binding<String>) -> UiNode {
    let ph = placeholder.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let mut tf = TextFieldComponent::new(ph.clone());
    tf.buffer.set_text(&val);
    tf.on_change = Some(Box::new(move |s| b_cb.set(s.to_owned())));
    let b_u = binding;
    UiNode::new(tf).update::<TextFieldComponent>(move |t| {
        let ch = t.buffer.text() != val || t.placeholder != ph;
        if t.buffer.text() != val {
            t.buffer.set_text(&val);
        }
        t.placeholder = ph;
        let b2 = b_u.clone();
        t.on_change = Some(Box::new(move |s| b2.set(s.to_owned())));
        ch
    })
}

pub fn search_field(placeholder: impl Into<String>, binding: Binding<String>) -> UiNode {
    let ph = placeholder.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let mut tf = TextFieldComponent::search(ph.clone());
    tf.buffer.set_text(&val);
    tf.on_change = Some(Box::new(move |s| b_cb.set(s.to_owned())));
    let b_u = binding;
    UiNode::new(tf).update::<TextFieldComponent>(move |t| {
        let ch = t.buffer.text() != val || t.placeholder != ph;
        if t.buffer.text() != val {
            t.buffer.set_text(&val);
        }
        t.placeholder = ph;
        let b2 = b_u.clone();
        t.on_change = Some(Box::new(move |s| b2.set(s.to_owned())));
        ch
    })
}

pub fn progress_indicator(label: impl Into<String>, fraction: f32) -> UiNode {
    let lbl = label.into();
    let lbl_u = lbl.clone();
    UiNode::new(ProgressBarComponent::new(lbl, fraction)).update::<ProgressBarComponent>(move |p| {
        let ch = (p.fraction - fraction).abs() > 0.001 || p.label != lbl_u;
        p.label = lbl_u;
        p.fraction = fraction;
        ch
    })
}

pub fn activity_indicator(message: impl Into<String>, phase_rad: f32) -> UiNode {
    let msg = message.into();
    let mut ls = LoadingStateComponent::new(msg.clone());
    ls.phase_rad = phase_rad;
    UiNode::new(ls).update::<LoadingStateComponent>(move |l| {
        let ch = (l.phase_rad - phase_rad).abs() > 0.001 || l.message != msg;
        l.phase_rad = phase_rad;
        l.message = msg;
        ch
    })
}

pub fn divider() -> UiNode {
    UiNode::new(DividerComponent::horizontal())
}

pub fn fab(icon: IconName, label: Option<String>, on_click: impl FnMut() + 'static) -> UiNode {
    let mut f = match label {
        Some(lbl) => FabComponent::extended(icon, lbl),
        None => FabComponent::new(icon),
    };
    f.on_click = Some(Box::new(on_click));
    UiNode::new(f)
}

pub fn toggle_button(label: impl Into<String>, binding: Binding<bool>) -> UiNode {
    let lbl = label.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let b_u = binding;
    UiNode::new(ToggleButtonComponent::new(lbl.clone(), val).on_toggle(move |v| b_cb.set(v)))
        .update::<ToggleButtonComponent>(move |t| {
        let ch = t.selected != val || t.label != lbl;
        t.label = lbl;
        t.selected = val;
        let b2 = b_u.clone();
        t.on_toggle = Some(Box::new(move |v| b2.set(v)));
        ch
    })
}

pub fn badge(text: impl Into<String>) -> UiNode {
    let t = text.into();
    let t_u = t.clone();
    UiNode::new(BadgeComponent::new(t)).update::<BadgeComponent>(move |b| {
        let ch = b.text != t_u;
        b.text = t_u;
        ch
    })
}

pub fn chip(label: impl Into<String>, selected: bool, on_click: impl FnMut() + 'static) -> UiNode {
    let mut c = ChipComponent::new(label).selected(selected);
    c.on_click = Some(Box::new(on_click));
    UiNode::new(c)
}

pub fn avatar(initials: impl Into<String>, size_px: u32) -> UiNode {
    UiNode::new(AvatarComponent::new(initials, size_px))
}

pub fn icon_view(name: IconName, size_px: u32) -> UiNode {
    UiNode::new(IconComponent::new(name, size_px))
}

pub fn image_view(alt: impl Into<String>, radius: f32) -> UiNode {
    UiNode::new(ImageContainerComponent::new(alt, radius))
}

pub fn segmented_control(segments: Vec<String>, binding: Binding<usize>) -> UiNode {
    let active = binding.get();
    let b_cb = binding.clone();
    let b_u = binding;
    let seg_u = segments.clone();
    UiNode::new(SegmentedControlComponent::new(segments, active).on_change(move |i| b_cb.set(i)))
        .update::<SegmentedControlComponent>(move |s| {
        let ch = s.active != active || s.segments != seg_u;
        s.segments = seg_u;
        s.active = active;
        let b2 = b_u.clone();
        s.on_change = Some(Box::new(move |i| b2.set(i)));
        ch
    })
}

pub fn select(label: impl Into<String>, options: Vec<String>, binding: Binding<usize>) -> UiNode {
    let lbl = label.into();
    let sel = binding.get();
    let b_cb = binding.clone();
    let b_u = binding;
    let opts_u = options.clone();
    let mut c = SelectComponent::new(lbl.clone(), options, sel);
    c.on_change = Some(Box::new(move |i| b_cb.set(i)));
    UiNode::new(c).update::<SelectComponent>(move |s| {
        let ch = s.selected != sel || s.label != lbl || s.options != opts_u;
        s.label = lbl;
        s.options = opts_u;
        s.selected = sel;
        let b2 = b_u.clone();
        s.on_change = Some(Box::new(move |i| b2.set(i)));
        ch
    })
}

pub fn radio_group(options: Vec<String>, binding: Binding<usize>) -> UiNode {
    let sel = binding.get();
    let b_cb = binding.clone();
    let b_u = binding;
    let opts_u = options.clone();
    let mut c = RadioGroupComponent {
        options,
        selected: sel,
        on_change: Some(Box::new(move |i| b_cb.set(i))),
    };
    let _ = &mut c;
    UiNode::new(c).update::<RadioGroupComponent>(move |r| {
        let ch = r.selected != sel || r.options != opts_u;
        r.options = opts_u;
        r.selected = sel;
        let b2 = b_u.clone();
        r.on_change = Some(Box::new(move |i| b2.set(i)));
        ch
    })
}

pub fn stepper(
    label: impl Into<String>,
    min: i32,
    max: i32,
    step: i32,
    binding: Binding<i32>,
) -> UiNode {
    let lbl = label.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let b_u = binding;
    let c = StepperComponent {
        label: lbl.clone(),
        value: val,
        min,
        max,
        step,
        on_change: Some(Box::new(move |v| b_cb.set(v))),
    };
    UiNode::new(c).update::<StepperComponent>(move |s| {
        let ch = s.value != val || s.label != lbl;
        s.label = lbl;
        s.value = val;
        s.min = min;
        s.max = max;
        s.step = step;
        let b2 = b_u.clone();
        s.on_change = Some(Box::new(move |v| b2.set(v)));
        ch
    })
}

pub fn date_picker(value: crate::inputs::DateValue) -> UiNode {
    UiNode::new(DatePickerComponent { value })
}

pub fn time_picker(value: crate::inputs::TimeValue) -> UiNode {
    UiNode::new(TimePickerComponent { value })
}

pub fn color_well(
    label: impl Into<String>,
    palette: Vec<dl_core::ColorRgba>,
    selected: usize,
) -> UiNode {
    let mut cw = ColorWellComponent::new(label, palette);
    cw.selected = selected.min(cw.palette.len().saturating_sub(1));
    UiNode::new(cw)
}

pub fn text_area(initial_text: &str, show_line_numbers: bool) -> UiNode {
    let mut ta = TextAreaComponent::new(initial_text, show_line_numbers);
    ta.show_line_numbers = show_line_numbers;
    UiNode::new(ta)
}

pub fn split_view(
    axis: crate::layout::Axis,
    primary_px: u32,
    first: UiNode,
    second: UiNode,
) -> UiNode {
    UiNode::new(SplitContainerComponent::new(axis, primary_px))
        .child(first)
        .child(second)
}

pub fn scroll_view(child: UiNode) -> UiNode {
    UiNode::new(ScrollContainerComponent::new()).child(child)
}

pub fn grid(cols: usize, min_cell_w: u32, item_h: u32, gap: u32, children: Vec<UiNode>) -> UiNode {
    UiNode::new(GridContainerComponent {
        cols,
        min_cell_w,
        item_h,
        gap,
        padding: InsetsPx::ZERO,
    })
    .children(children)
}

pub fn data_table(columns: Vec<crate::data::TableColumn>, rows: Vec<Vec<String>>) -> UiNode {
    UiNode::new(DataTableComponent {
        columns,
        rows,
        sort: None,
        selection: crate::data::SelectionModel::default(),
        on_sort: None,
    })
}

pub fn accordion(title: impl Into<String>, expanded: bool, child: UiNode) -> UiNode {
    UiNode::new(AccordionComponent {
        title: title.into(),
        expanded,
    })
    .child(child)
}

pub fn disclosure(title: impl Into<String>, expanded: bool, child: UiNode) -> UiNode {
    UiNode::new(DisclosureComponent {
        title: title.into(),
        expanded,
    })
    .child(child)
}

pub fn tooltip(text: impl Into<String>) -> UiNode {
    UiNode::new(TooltipComponent { text: text.into() })
}

pub fn popover(title: Option<String>, child: UiNode) -> UiNode {
    UiNode::new(PopoverComponent { title }).child(child)
}

pub fn banner(
    kind: crate::overlays::DialogKind,
    title: impl Into<String>,
    body: impl Into<String>,
) -> UiNode {
    UiNode::new(BannerComponent::new(kind, title, body))
}

pub fn empty_state(
    icon: IconName,
    title: impl Into<String>,
    subtitle: impl Into<String>,
) -> UiNode {
    UiNode::new(EmptyStateComponent {
        icon,
        title: title.into(),
        subtitle: subtitle.into(),
    })
}

pub fn error_state(
    title: impl Into<String>,
    detail: impl Into<String>,
    retry_label: impl Into<String>,
) -> UiNode {
    let mut e = ErrorStateComponent::new(title, detail);
    e.retry_label = retry_label.into();
    UiNode::new(e)
}

pub fn skeleton(height_px: u32) -> UiNode {
    UiNode::new(SkeletonComponent { height_px })
}

pub fn spinner(radius_px: f32, phase_rad: f32) -> UiNode {
    UiNode::new(SpinnerComponent {
        phase_rad,
        radius_px,
    })
}

pub fn sparkline(label: impl Into<String>, samples: Vec<f32>, height_px: u32) -> UiNode {
    UiNode::new(SparklineComponent {
        label: label.into(),
        samples,
        color: None,
        height_px,
    })
}

pub fn sidebar_nav(
    items: Vec<NavEntry>,
    active_id: u32,
    rail_mode: bool,
    on_select: impl FnMut(u32) + 'static,
) -> UiNode {
    let mut sb = SidebarNavComponent::new(items, active_id);
    sb.rail_mode = rail_mode;
    sb.on_select = Some(Box::new(on_select));
    UiNode::new(sb)
}

pub fn toolbar(actions: Vec<ToolbarAction>) -> UiNode {
    UiNode::new(ToolbarComponent { actions })
}

pub fn command_palette(
    query: impl Into<String>,
    commands: Vec<crate::runtime::CommandDescriptor>,
) -> UiNode {
    UiNode::new(CommandPaletteComponent {
        query: query.into(),
        commands,
        selected: 0,
    })
}

pub fn toast_host(items: Vec<crate::overlays::ToastItem>) -> UiNode {
    UiNode::new(ToastHostComponent { items })
}

pub fn v_stack(gap: u32, children: Vec<UiNode>) -> UiNode {
    UiNode::new(StackComponent::column(gap))
        .update::<StackComponent>(move |s| {
            let ch = s.gap != gap;
            s.gap = gap;
            ch
        })
        .children(children)
}

pub fn h_stack(gap: u32, children: Vec<UiNode>) -> UiNode {
    UiNode::new(StackComponent::row(gap))
        .update::<StackComponent>(move |s| {
            let ch = s.gap != gap;
            s.gap = gap;
            ch
        })
        .children(children)
}

pub fn z_stack(children: Vec<UiNode>) -> UiNode {
    UiNode::new(ZStackComponent::default()).children(children)
}

pub fn card(children: Vec<UiNode>) -> UiNode {
    UiNode::new(SurfaceComponent::card()).children(children)
}

pub fn panel(children: Vec<UiNode>) -> UiNode {
    UiNode::new(SurfaceComponent::panel()).children(children)
}

pub fn group_box(title: impl Into<String>, children: Vec<UiNode>) -> UiNode {
    UiNode::new(SurfaceComponent::group(title)).children(children)
}

pub fn glass_surface(role: dl_design::MaterialRole, children: Vec<UiNode>) -> UiNode {
    UiNode::new(GlassSurface::new(role)).children(children)
}

pub fn glass_card(children: Vec<UiNode>) -> UiNode {
    UiNode::new(GlassCard::new()).children(children)
}

pub fn glass_panel(children: Vec<UiNode>) -> UiNode {
    UiNode::new(GlassPanel::new()).children(children)
}

pub fn floating_surface(children: Vec<UiNode>) -> UiNode {
    UiNode::new(FloatingSurface::new()).children(children)
}

pub fn modal_surface(children: Vec<UiNode>) -> UiNode {
    UiNode::new(ModalSurface::new()).children(children)
}

pub fn glass_popover(children: Vec<UiNode>) -> UiNode {
    UiNode::new(GlassPopover::new()).children(children)
}

pub fn dock_surface(children: Vec<UiNode>) -> UiNode {
    UiNode::new(DockSurface::new()).children(children)
}

pub fn lazy_list(items: Vec<(String, String)>, row_height: u32) -> UiNode {
    let items_u = items.clone();
    UiNode::new(ListViewComponent::new(items, row_height)).update::<ListViewComponent>(move |lv| {
        let ch = lv.items != items_u || lv.row_height != row_height;
        if ch {
            lv.items = items_u;
            lv.row_height = row_height;
        }
        ch
    })
}

/// Conditional view composition mounting `then_fn` or `else_fn` cleanly on branch flip.
pub fn when(
    condition: bool,
    then_fn: impl FnOnce() -> UiNode,
    else_fn: impl FnOnce() -> UiNode,
) -> UiNode {
    if condition {
        then_fn()
    } else {
        else_fn()
    }
}

/// Keyed dynamic collection preserving `NodeId` and state across reorder/insert/delete.
pub fn for_each<T>(
    items: &[T],
    key_fn: impl Fn(&T) -> String,
    row_fn: impl Fn(&T) -> UiNode,
) -> Vec<UiNode> {
    items
        .iter()
        .map(|item| row_fn(item).key(key_fn(item)))
        .collect()
}

/// Navigation stack container rendering breadcrumb trail + active destination body.
pub fn navigation_stack_view(nav: &NavigationStackState, body: UiNode) -> UiNode {
    let crumbs: Vec<String> = nav.path().to_vec();
    let bc = UiNode::new(BreadcrumbComponent {
        segments: crumbs,
        on_click: None,
    })
    .key("nav-breadcrumb");
    v_stack(8, vec![bc, body.with_grow(1.0)]).key("nav-stack")
}

/// Declarative tab bar view coupled to active index and change callback.
pub fn tab_bar_view(
    tabs: Vec<String>,
    active: usize,
    on_select: impl FnMut(usize) + 'static,
) -> UiNode {
    let mut tb = TabBarComponent::new(tabs, active);
    tb.on_select = Some(Box::new(on_select));
    UiNode::new(tb)
}

/// Declarative modal sheet wrapper anchored with placement policy.
pub fn sheet_view(placement: SheetPlacement, extent_px: u32, open: bool, child: UiNode) -> UiNode {
    UiNode::new(SheetComponent {
        placement,
        extent_px,
    })
    .visible(open)
    .child(child)
}

/// Declarative modal alert dialog with primary confirmation button child.
pub fn alert_view(
    kind: crate::overlays::DialogKind,
    title: impl Into<String>,
    body: impl Into<String>,
    confirm_label: impl Into<String>,
    confirm_command: impl Into<CommandId>,
) -> UiNode {
    let confirm = UiNode::new(
        ButtonComponent::new(confirm_label)
            .variant(ButtonVariant::Primary)
            .command(confirm_command),
    )
    .key("alert-confirm");
    UiNode::new(DialogComponent::new(kind, title, body)).child(confirm)
}

/// Declarative confirmation dialog exposing cancel and confirm button children.
pub fn confirmation_dialog_view(
    title: impl Into<String>,
    body: impl Into<String>,
    confirm_label: impl Into<String>,
    cancel_label: impl Into<String>,
    confirm_command: impl Into<CommandId>,
    cancel_command: impl Into<CommandId>,
) -> UiNode {
    let cancel = UiNode::new(ButtonComponent::new(cancel_label).command(cancel_command))
        .key("dialog-cancel");
    let confirm = UiNode::new(
        ButtonComponent::new(confirm_label)
            .variant(ButtonVariant::Primary)
            .command(confirm_command),
    )
    .key("dialog-confirm");
    UiNode::new(DialogComponent::new(
        crate::overlays::DialogKind::Confirm,
        title,
        body,
    ))
    .child(cancel)
    .child(confirm)
}

/// Audits a laid-out `ComponentTree` for preview diagnostics: missing a11y
/// labels, undersized touch targets (<44px when `touch_first`), and zero bounds.
pub fn inspect_preview(tree: &ComponentTree, touch_first: bool) -> Vec<PreviewDiagnostic> {
    let mut diags = Vec::new();
    for node in &tree.last_a11y_tree.nodes {
        if node.label.trim().is_empty() {
            diags.push(PreviewDiagnostic {
                severity: "warning",
                node_id: node.id,
                message: format!("accessible node {:?} has empty label", node.role),
            });
        }
        if node.bounds.width == 0 || node.bounds.height == 0 {
            diags.push(PreviewDiagnostic {
                severity: "error",
                node_id: node.id,
                message: format!(
                    "accessible node {:?} '{}' laid out with zero bounds",
                    node.role, node.label
                ),
            });
        }
        if touch_first
            && matches!(
                node.role,
                crate::a11y::A11yRole::Button
                    | crate::a11y::A11yRole::Switch
                    | crate::a11y::A11yRole::Checkbox
                    | crate::a11y::A11yRole::Radio
                    | crate::a11y::A11yRole::Tab
            )
            && (node.bounds.width < 44 || node.bounds.height < 44)
        {
            diags.push(PreviewDiagnostic {
                severity: "warning",
                node_id: node.id,
                message: format!(
                    "touch target '{}' is {}x{}px (<44px recommended)",
                    node.label, node.bounds.width, node.bounds.height
                ),
            });
        }
    }
    diags
}

/// Developer preview harness rendering a declarative `View` across themes and
/// viewport sizes for automated regression/snapshot testing.
pub struct PreviewConfig {
    pub label: String,
    pub size: Size,
    pub theme_mode: ThemeMode,
    pub touch_first: bool,
}

pub struct PreviewResult {
    pub label: String,
    pub node_count: usize,
    pub a11y_nodes: usize,
    pub layout_passes: u64,
    pub diagnostics: Vec<PreviewDiagnostic>,
    pub canvas: Canvas,
}

pub fn run_preview<V: View>(view: V, cfg: PreviewConfig) -> Result<PreviewResult, TreeError> {
    let env = Environment {
        theme_mode: cfg.theme_mode,
        touch_first: cfg.touch_first,
        ..Environment::default()
    };
    let mut tree = ComponentTree::new(env);
    let mut host = ViewHost::new(view, EnvironmentValues::from_env(&env));
    host.mount(&mut tree)?;
    tree.layout(cfg.size);
    let diagnostics = inspect_preview(&tree, cfg.touch_first);
    let theme = env.to_kit_theme();
    let mut canvas = Canvas::new(
        cfg.size.width.max(1) as usize,
        cfg.size.height.max(1) as usize,
        dl_ui::PixelFormat::Argb8888,
    );
    {
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        painter.clear(theme.resolved().colors.surface.canvas);
        tree.paint(&mut painter);
    }
    Ok(PreviewResult {
        label: cfg.label,
        node_count: tree.node_count(),
        a11y_nodes: tree.last_a11y_tree.nodes.len(),
        layout_passes: tree.layout_passes(),
        diagnostics,
        canvas,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::State;

    struct CounterView {
        count: State<i32>,
        show_extra: State<bool>,
        items: State<Vec<String>>,
    }

    impl View for CounterView {
        fn build(&self, ctx: &ViewContext<'_>) -> UiNode {
            let n = self.count.get();
            let extra = self.show_extra.get();
            let list = self.items.get();
            let accent_tag = ctx.env.get::<String>().cloned().unwrap_or_default();
            let mut rows = vec![
                heading(format!("Count: {n} {accent_tag}"), 18.0).key("header"),
                primary_button("Increment", {
                    let c = self.count.clone();
                    move || c.update(|v| *v += 1)
                })
                .key("inc"),
                when(
                    extra,
                    || text("Extra visible").key("branch"),
                    || divider().key("branch"),
                ),
            ];
            rows.extend(for_each(&list, |s| format!("row-{s}"), |s| text(s.clone())));
            v_stack(8, rows).key("root")
        }
    }

    #[test]
    fn declarative_reactive_view_tracks_deps_reconciles_keys_and_switches_branches() {
        let count = State::new(0i32);
        let show_extra = State::new(false);
        let items = State::new(vec!["alpha".into(), "beta".into()]);
        let mut env_vals = EnvironmentValues::from_env(&Environment::default());
        env_vals.inject("DL".to_owned());

        let mut tree = ComponentTree::new(Environment::default());
        let mut host = ViewHost::new(
            CounterView {
                count: count.clone(),
                show_extra: show_extra.clone(),
                items: items.clone(),
            },
            env_vals,
        );
        host.mount(&mut tree).unwrap();
        let hdr_id = tree.find_by_key("header").unwrap();
        let alpha_id = tree.find_by_key("row-alpha").unwrap();
        let beta_id = tree.find_by_key("row-beta").unwrap();
        assert!(!host.is_dirty());

        // Mutating tracked state triggers reactive reconciliation while preserving NodeIds.
        count.set(1);
        assert!(host.is_dirty());
        assert!(host.sync(&mut tree).unwrap());
        assert_eq!(tree.find_by_key("header"), Some(hdr_id));
        assert!(tree
            .get::<LabelComponent>(hdr_id)
            .unwrap()
            .text
            .contains("Count: 1 DL"));

        // Reordering collection preserves item NodeIds and unmounts removed rows.
        items.set(vec!["beta".into(), "gamma".into()]);
        assert!(host.sync(&mut tree).unwrap());
        assert!(!tree.is_alive(alpha_id));
        assert_eq!(tree.find_by_key("row-beta"), Some(beta_id));
        assert!(tree.find_by_key("row-gamma").is_some());

        // Flipping conditional branch with incompatible TypeId cleanly replaces node.
        let old_branch = tree.find_by_key("branch").unwrap();
        show_extra.set(true);
        assert!(host.sync(&mut tree).unwrap());
        let new_branch = tree.find_by_key("branch").unwrap();
        assert_ne!(old_branch, new_branch);
        assert!(!tree.is_alive(old_branch));
        assert!(tree.get::<LabelComponent>(new_branch).is_some());

        // No-op sync skips reconciliation completely.
        let before = host.reconcile_count();
        assert!(!host.sync(&mut tree).unwrap());
        assert_eq!(host.reconcile_count(), before);

        // Preview harness renders dark and light touch configurations cleanly.
        let dark = run_preview(
            CounterView {
                count: count.clone(),
                show_extra: show_extra.clone(),
                items: items.clone(),
            },
            PreviewConfig {
                label: "dark-phone".into(),
                size: Size::new(412, 800),
                theme_mode: ThemeMode::Dark,
                touch_first: true,
            },
        )
        .unwrap();
        assert!(dark.node_count >= 5);
        assert!(dark.a11y_nodes >= 2);
    }

    #[test]
    fn hybrid_view_embeds_custom_imperative_component_and_navigation_works() {
        let mut host = ViewHost::new(
            HybridView(|| LabelComponent::new("ImperativeChild")),
            EnvironmentValues::default(),
        );
        let mut tree = ComponentTree::new(Environment::default());
        let root = host.mount(&mut tree).unwrap();
        assert_eq!(
            tree.get::<LabelComponent>(root).unwrap().text,
            "ImperativeChild"
        );
        host.nav.push("details");
        assert_eq!(host.nav.current(), Some("details"));
        host.invalidate();
        assert!(host.sync(&mut tree).unwrap());
    }

    #[test]
    fn view_host_scheduler_hook_transactions_navigation_and_preview_diagnostics() {
        let count = State::new(0i32);
        let fired = Rc::new(Cell::new(0u32));
        let host = ViewHost::new(
            {
                let c = count.clone();
                move |ctx: &ViewContext<'_>| {
                    let n = c.get();
                    navigation_stack_view(
                        ctx.nav,
                        v_stack(
                            6,
                            vec![
                                text(format!("v={n}")).key("val"),
                                sheet_view(
                                    SheetPlacement::Bottom,
                                    260,
                                    false,
                                    alert_view(
                                        crate::overlays::DialogKind::Info,
                                        "Heads up",
                                        "Saved",
                                        "OK",
                                        "app.ok",
                                    ),
                                )
                                .key("sheet"),
                                confirmation_dialog_view(
                                    "Delete?",
                                    "Undoable",
                                    "Delete",
                                    "Cancel",
                                    "app.del",
                                    "app.cancel",
                                )
                                .key("confirm")
                                .visible(false),
                                tab_bar_view(vec!["One".into(), "Two".into()], 0, |_| {})
                                    .key("tabs"),
                            ],
                        ),
                    )
                }
            },
            EnvironmentValues::default(),
        );
        let mut host = host;
        let f_clone = Rc::clone(&fired);
        host.set_on_invalidate(Rc::new(move || f_clone.set(f_clone.get() + 1)));
        let mut tree = ComponentTree::new(Environment::default());
        host.mount(&mut tree).unwrap();
        assert_eq!(fired.get(), 0);

        // Tracked mutation schedules the external render hook immediately.
        let (_, _anim_id) = host.with_animation(
            Transaction::tween("count", 180, crate::tokens::MotionCurve::EaseOut),
            0.0,
            1.0,
            || count.set(42),
        );
        assert!(fired.get() >= 1);
        assert!(host.animations.active_count() <= 1);
        assert_eq!(
            TransitionSpec::Fade { duration_ms: 200 }.duration_ms(true),
            0
        );
        assert_eq!(
            TransitionSpec::Fade { duration_ms: 200 }.duration_ms(false),
            200
        );
        assert!(host.sync(&mut tree).unwrap());

        // Constraint conflict & zero-size diagnostics run cleanly on real trees.
        tree.layout(Size::new(400, 600));
        let bad_style = crate::runtime::LayoutStyle {
            min_w: 200,
            max_w: 100,
            ..crate::runtime::LayoutStyle::default()
        };
        assert!(!crate::runtime::diagnose_style(&bad_style).is_empty());
        let (_rects, over_diags) = crate::runtime::solve_stack_diagnosed(
            dl_core::Rect::new(0, 0, 100, 40),
            crate::layout::Axis::Horizontal,
            8,
            crate::runtime::MainAlign::Start,
            crate::runtime::CrossAlign::Start,
            crate::runtime::TextDirection::Ltr,
            &[
                crate::runtime::StackChildSpec {
                    measured: crate::runtime::MeasureResult::new(80, 20),
                    main_spec: LengthSpec::Fixed(80),
                    cross_spec: LengthSpec::Hug,
                    min_main: 80,
                    max_main: 80,
                    margin: InsetsPx::ZERO,
                    compression_resistance: crate::runtime::LayoutPriority::REQUIRED,
                    hugging: crate::runtime::LayoutPriority::DEFAULT,
                },
                crate::runtime::StackChildSpec {
                    measured: crate::runtime::MeasureResult::new(60, 20),
                    main_spec: LengthSpec::Fixed(60),
                    cross_spec: LengthSpec::Hug,
                    min_main: 60,
                    max_main: 60,
                    margin: InsetsPx::ZERO,
                    compression_resistance: crate::runtime::LayoutPriority::REQUIRED,
                    hugging: crate::runtime::LayoutPriority::DEFAULT,
                },
            ],
        );
        assert!(matches!(
            over_diags.first().map(|d| &d.kind),
            Some(crate::runtime::LayoutDiagnosticKind::CompressionOverflow { deficit: 48, .. })
        ));
        let _ = inspect_preview(&tree, true);
        let _ = tree.inspect_tree_diagnostics();
    }

    #[test]
    fn phase3_4_bindings_elements_titlebar_and_modal_escape_work() {
        // 1. Keyed binding refresh avoids stale closures on checkbox/slider/text_field.
        let b1 = State::new(false);
        let b2 = State::new(false);
        let use_second = State::new(false);
        let mut tree = ComponentTree::new(Environment::default());
        let mut host = ViewHost::new(
            {
                let (b1, b2, sw) = (b1.clone(), b2.clone(), use_second.clone());
                move |_: &ViewContext<'_>| {
                    let active = if sw.get() { b2.binding() } else { b1.binding() };
                    v_stack(
                        8,
                        vec![
                            checkbox("Agree", active).key("agree"),
                            fab(IconName::Add, Some("New".into()), || {}).key("fab"),
                            toggle_button("Pin", b1.binding()).key("pin"),
                            badge("3").key("badge"),
                            chip("Rust", true, || {}).key("chip"),
                            avatar("DL", 36).key("avatar"),
                            icon_view(IconName::Settings, 20).key("icon"),
                            image_view("Preview", 10.0).key("img"),
                        ],
                    )
                }
            },
            EnvironmentValues::default(),
        );
        host.mount(&mut tree).unwrap();
        use_second.set(true);
        assert!(host.sync(&mut tree).unwrap());
        let cb_id = tree.find_by_key("agree").unwrap();
        tree.layout(Size::new(400, 500));
        let cb_b = tree.bounds(cb_id).unwrap();
        let tap = dl_core::Point {
            x: cb_b.x + 12,
            y: cb_b.y + 12,
        };
        let _ = tree.dispatch_event(crate::runtime::UiEvent::PointerUp {
            pos: tap,
            button: crate::runtime::PointerButton::Primary,
            kind: crate::runtime::PointerKind::Mouse,
            modifiers: crate::runtime::Modifiers::NONE,
        });
        assert!(b2.get(), "reconciled checkbox must update new binding b2");
        assert!(!b1.get(), "stale binding b1 must not be mutated");

        // 2. TitleBarComponent emits minimize, maximize, and close commands.
        let mut tb_tree = ComponentTree::new(Environment::default());
        let tb = tb_tree.insert(TitleBarComponent {
            title: "Win".into(),
            active: true,
            show_controls: true,
        });
        tb_tree.try_set_root(tb).unwrap();
        tb_tree.layout(Size::new(400, 40));
        let tb_b = tb_tree.bounds(tb).unwrap();
        for (offset, expected) in [
            (83, "window.minimize"),
            (53, "window.maximize"),
            (23, "window.close"),
        ] {
            let p = dl_core::Point {
                x: tb_b.right() - offset,
                y: tb_b.y + tb_b.height as i32 / 2,
            };
            let _ = tb_tree.dispatch_event(crate::runtime::UiEvent::PointerUp {
                pos: p,
                button: crate::runtime::PointerButton::Primary,
                kind: crate::runtime::PointerKind::Mouse,
                modifiers: crate::runtime::Modifiers::NONE,
            });
            let cmds = tb_tree.take_commands();
            assert_eq!(cmds, vec![CommandId::new(expected)]);
        }

        // 3. Modal Escape dismissal pops modal_stack and hides dialog.
        let mut mtree = ComponentTree::new(Environment::default());
        let root = mtree.insert(DialogComponent::new(
            crate::overlays::DialogKind::Confirm,
            "Delete?",
            "Permanent",
        ));
        mtree.try_set_root(root).unwrap();
        mtree.layout(Size::new(500, 400));
        assert!(mtree.is_modal_active());
        let _ = mtree.dispatch_event(crate::runtime::UiEvent::KeyDown {
            keycode: crate::runtime::keycode::ESC,
            modifiers: crate::runtime::Modifiers::NONE,
            repeat: false,
            text: None,
        });
        assert!(!mtree.is_modal_active());
        assert_eq!(
            mtree.take_commands(),
            vec![CommandId::new("dialog.dismissed")]
        );

        // 4. Overlay collision clamping flips above anchor when bottom overflows.
        let vp = dl_core::Rect::new(0, 0, 400, 300);
        let anchor = dl_core::Rect::new(350, 260, 40, 28);
        let clamped = clamp_overlay_rect(anchor, Size::new(160, 120), vp);
        assert!(clamped.right() <= vp.right() - 8);
        assert!(clamped.y < anchor.y, "overlay should flip above anchor");
        assert!(clamped.y >= vp.y + 8);

        // 5. Imperative DLKit and DLDeclarative construct identical GlassCard TypeIds
        //    and share Environment::resolved_theme().
        let mut gtree = ComponentTree::new(Environment::default());
        let imp_card = gtree.insert(GlassCard::new());
        let mut ghost = ViewHost::new(
            |_: &ViewContext<'_>| glass_card(vec![text("Shared").key("t")]).key("gc"),
            EnvironmentValues::default(),
        );
        let dec_card = ghost.mount(&mut gtree).unwrap();
        assert_eq!(
            gtree.component_type_id(imp_card),
            gtree.component_type_id(dec_card)
        );
        let resolved = gtree.environment().resolved_theme();
        assert_eq!(
            resolved.colors.accent.primary,
            gtree
                .environment()
                .to_kit_theme()
                .resolved()
                .colors
                .accent
                .primary
        );
    }
}
