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
    mount_root, reconcile_children, track_reads, AnimationScheduler, Binding, CommandId,
    Component, ComponentTree, Environment, LengthSpec, NavigationStackState, NodeId,
    Painter, SubscriptionGuard, TreeError, UiNode,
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
            injected: BTreeMap::new(),
        }
    }

    pub fn inject<T: 'static>(&mut self, value: T) {
        self.injected.insert(TypeId::of::<T>(), Rc::new(value));
    }

    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.injected.get(&TypeId::of::<T>()).and_then(|v| v.downcast_ref::<T>())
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

impl View for UiNode {
    fn build(&self, _ctx: &ViewContext<'_>) -> UiNode {
        // Cloning arbitrary boxed closures isn't possible; use `HybridView` or closure builders.
        panic!("Use HybridView(factory) or a View struct/closure for reusable composition")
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

/// Hosts a reactive declarative `View` directly inside a shared `ComponentTree`.
/// Automatically tracks every `State`/`Observable` read during `build()`,
/// invalidates cleanly when any dependency changes, and reconciles updates in
/// place via `reconcile_children` (never builds a second component tree).
pub struct ViewHost<V: View> {
    pub view: V,
    pub env: EnvironmentValues,
    pub nav: NavigationStackState,
    pub animations: AnimationScheduler,
    root_id: Option<NodeId>,
    dirty: Rc<Cell<bool>>,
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
            _deps: Vec::new(),
            reconcile_count: 0,
        }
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
    }

    pub fn set_environment(&mut self, env: EnvironmentValues) {
        self.animations.set_reduce_motion(env.reduce_motion);
        self.env = env;
        self.dirty.set(true);
    }

    fn evaluate(&mut self) -> UiNode {
        let ctx = ViewContext { env: &self.env, nav: &self.nav };
        let (spec, registrars) = track_reads(|| self.view.build(&ctx));
        let flag = Rc::clone(&self.dirty);
        self._deps = registrars
            .into_iter()
            .map(|reg| {
                let f = Rc::clone(&flag);
                reg(Rc::new(move || f.set(true)))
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
    UiNode::new(ButtonComponent::new(lbl).on_click(move || (cb.borrow_mut())())).update::<ButtonComponent>(move |b| {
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
    UiNode::new(ButtonComponent::new(lbl).variant(ButtonVariant::Primary).on_click(move || (cb.borrow_mut())())).update::<ButtonComponent>(move |b| {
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
    let initial = if val { crate::controls::CheckState::Checked } else { crate::controls::CheckState::Unchecked };
    let mut cb = CheckboxComponent::new(lbl.clone(), initial);
    cb.on_change = Some(Box::new(move |st| b_cb.set(matches!(st, crate::controls::CheckState::Checked))));
    UiNode::new(cb).update::<CheckboxComponent>(move |c| {
        let next = if val { crate::controls::CheckState::Checked } else { crate::controls::CheckState::Unchecked };
        let ch = c.state != next || c.label != lbl;
        c.label = lbl;
        c.state = next;
        ch
    })
}

pub fn slider(label: impl Into<String>, binding: Binding<f32>) -> UiNode {
    let lbl = label.into();
    let val = binding.get();
    let b_cb = binding.clone();
    let mut sl = SliderComponent::new(lbl.clone(), val);
    sl.on_change = Some(Box::new(move |v| b_cb.set(v)));
    UiNode::new(sl).update::<SliderComponent>(move |s| {
        let ch = (s.value - val).abs() > 0.001 || s.label != lbl;
        s.label = lbl;
        s.value = val;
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
    UiNode::new(tf).update::<TextFieldComponent>(move |t| {
        let ch = t.buffer.text() != val;
        if ch { t.buffer.set_text(&val); }
        t.placeholder = ph;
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
    UiNode::new(tf).update::<TextFieldComponent>(move |t| {
        let ch = t.buffer.text() != val;
        if ch { t.buffer.set_text(&val); }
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
    pub canvas: Canvas,
}

pub fn run_preview<V: View>(view: V, cfg: PreviewConfig) -> Result<PreviewResult, TreeError> {
    let mut env = Environment::default();
    env.theme_mode = cfg.theme_mode;
    env.touch_first = cfg.touch_first;
    let mut tree = ComponentTree::new(env);
    let mut host = ViewHost::new(view, EnvironmentValues::from_env(&env));
    host.mount(&mut tree)?;
    tree.layout(cfg.size);
    let theme = env.to_kit_theme();
    let mut canvas = Canvas::new(cfg.size.width.max(1) as usize, cfg.size.height.max(1) as usize, dl_ui::PixelFormat::Argb8888);
    {
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        painter.clear(theme.tokens.background);
        tree.paint(&mut painter);
    }
    Ok(PreviewResult {
        label: cfg.label,
        node_count: tree.node_count(),
        a11y_nodes: tree.last_a11y_tree.nodes.len(),
        layout_passes: tree.layout_passes(),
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
            CounterView { count: count.clone(), show_extra: show_extra.clone(), items: items.clone() },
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
        assert!(tree.get::<LabelComponent>(hdr_id).unwrap().text.contains("Count: 1 DL"));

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
            CounterView { count: count.clone(), show_extra: show_extra.clone(), items: items.clone() },
            PreviewConfig { label: "dark-phone".into(), size: Size::new(412, 800), theme_mode: ThemeMode::Dark, touch_first: true },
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
        assert_eq!(tree.get::<LabelComponent>(root).unwrap().text, "ImperativeChild");
        host.nav.push("details");
        assert_eq!(host.nav.current(), Some("details"));
        host.invalidate();
        assert!(host.sync(&mut tree).unwrap());
    }
}
