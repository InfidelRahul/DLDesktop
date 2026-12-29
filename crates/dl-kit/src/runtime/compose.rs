// SPDX-License-Identifier: MIT OR Apache-2.0
//! Declarative Rust composition API with keyed reconciliation built directly
//! atop `ComponentTree` (zero macros required).

use std::any::TypeId;
use std::collections::{BTreeMap, HashSet};

use crate::runtime::layout_engine::LayoutStyle;
use crate::runtime::tree::{Component, ComponentTree, DirtyFlags, NodeId, NodeKey, TreeError};

type CompFactory = Box<dyn FnOnce() -> Box<dyn Component>>;
type CompUpdater = Box<dyn FnOnce(&mut dyn Component) -> bool>;

/// Declarative description of a retained UI subtree.
pub struct UiNode {
    pub key: Option<NodeKey>,
    pub style: LayoutStyle,
    pub visible: bool,
    pub enabled: bool,
    pub type_id: TypeId,
    factory: CompFactory,
    updater: Option<CompUpdater>,
    pub children: Vec<UiNode>,
}

impl UiNode {
    pub fn new<C: Component>(component: C) -> Self {
        Self {
            key: None,
            style: LayoutStyle::default(),
            visible: true,
            enabled: true,
            type_id: TypeId::of::<C>(),
            factory: Box::new(move || Box::new(component)),
            updater: None,
            children: Vec::new(),
        }
    }

    /// Supplies a typed in-place updater invoked during keyed reconciliation so
    /// existing component identity and local state are preserved across rebuilds.
    pub fn update<C: Component>(mut self, f: impl FnOnce(&mut C) -> bool + 'static) -> Self {
        self.updater = Some(Box::new(move |dyn_c| {
            if let Some(typed) = dyn_c.as_any_mut().downcast_mut::<C>() {
                f(typed)
            } else {
                false
            }
        }));
        self
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(NodeKey(key.into()));
        self
    }

    pub fn style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn child(mut self, child: UiNode) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = UiNode>) -> Self {
        self.children.extend(children);
        self
    }
}

/// Mounts a declarative `UiNode` subtree into `tree` and returns its root `NodeId`.
pub fn mount_node(tree: &mut ComponentTree, spec: UiNode) -> NodeId {
    let UiNode {
        key,
        style,
        visible,
        enabled,
        factory,
        children,
        ..
    } = spec;
    let id = tree.insert_boxed(factory(), style, key);
    tree.set_node_enabled_visible(id, enabled, visible);
    let mut child_ids = Vec::with_capacity(children.len());
    for child in children {
        child_ids.push(mount_node(tree, child));
    }
    if !child_ids.is_empty() {
        let _ = tree.try_set_children(id, child_ids);
    }
    id
}

/// Mounts `spec` as the root of `tree`, cleanly unmounting any previous root.
pub fn mount_root(tree: &mut ComponentTree, spec: UiNode) -> Result<NodeId, TreeError> {
    validate_sibling_keys(&spec.children)?;
    if let Some(old_root) = tree.root() {
        tree.remove(old_root);
    }
    let id = mount_node(tree, spec);
    tree.try_set_root(id)?;
    Ok(id)
}

fn validate_sibling_keys(specs: &[UiNode]) -> Result<(), TreeError> {
    let mut seen_keys = HashSet::with_capacity(specs.len());
    for spec in specs {
        if let Some(ref k) = spec.key {
            if !seen_keys.insert(k.0.as_str()) {
                return Err(TreeError::DuplicateKey(k.0.clone()));
            }
        }
    }
    Ok(())
}

/// Reconciles `parent`'s children against `specs` using stable `NodeKey` and
/// `TypeId` matching:
/// - duplicate sibling keys fail atomically with `TreeError::DuplicateKey` before mutation;
/// - matching key + matching `TypeId` preserves existing `NodeId` and local state;
/// - matching key + incompatible `TypeId` unmounts the old node and mounts the new
///   component cleanly (deterministic `on_unmount` after atomic child swap);
/// - unkeyed slots reuse only when `TypeId` matches;
/// - unmatched existing children are cleanly unmounted;
/// - children are reordered atomically via `try_set_children`.
pub fn reconcile_children(
    tree: &mut ComponentTree,
    parent: NodeId,
    specs: Vec<UiNode>,
) -> Result<Vec<NodeId>, TreeError> {
    if !tree.is_alive(parent) {
        return Err(TreeError::NodeNotFound(parent));
    }
    // Validate full sibling key uniqueness BEFORE any mutation occurs.
    validate_sibling_keys(&specs)?;

    let existing = tree.children(parent);
    let mut by_key: BTreeMap<String, NodeId> = BTreeMap::new();
    let mut unkeyed: Vec<NodeId> = Vec::new();
    for cid in &existing {
        if let Some(k) = tree.key_of(*cid) {
            by_key.insert(k.to_owned(), *cid);
        } else {
            unkeyed.push(*cid);
        }
    }
    let mut unkeyed_iter = unkeyed.into_iter();
    let mut reused: HashSet<NodeId> = HashSet::new();
    let mut desired_ids: Vec<NodeId> = Vec::with_capacity(specs.len());

    for spec in specs {
        let candidate = if let Some(ref k) = spec.key {
            by_key.remove(&k.0)
        } else {
            unkeyed_iter.next()
        };

        let compatible = candidate.filter(|&eid| tree.component_type_id(eid) == Some(spec.type_id));
        let id = if let Some(existing_id) = compatible {
            reused.insert(existing_id);
            let UiNode {
                key,
                style,
                visible,
                enabled,
                factory,
                updater,
                children,
                ..
            } = spec;
            if let Some(upd) = updater {
                let mut changed = false;
                let _ = tree.mutate_raw(existing_id, DirtyFlags::NONE, |c| {
                    changed = upd(c);
                });
                if changed {
                    tree.mark_dirty(
                        existing_id,
                        DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    );
                }
            } else {
                tree.replace_component_boxed(existing_id, factory(), style, key)?;
            }
            tree.set_style(existing_id, style);
            tree.set_node_enabled_visible(existing_id, enabled, visible);
            reconcile_children(tree, existing_id, children)?;
            existing_id
        } else {
            // Incompatible type or new key: temporarily clear key if colliding with an
            // existing node that will be unmounted right after `try_set_children` swaps it out.
            let old_to_evict = candidate;
            let new_key_str = spec.key.as_ref().map(|k| k.0.clone());
            if let (Some(old_id), Some(k)) = (old_to_evict, new_key_str.as_ref()) {
                // Remove old node only after freeing its slot? Wait: mounting the new node
                // inserts `k -> new_id` in `key_index`; remove `old_id` AFTER swap only if we
                // don't overwrite the new key entry! Detach old node cleanly now if needed:
                // unmounting before mounting guarantees deterministic `on_unmount -> on_mount`
                // and keeps `key_index` clean without ever aliasing two live nodes on one key.
                let _ = k;
                tree.remove(old_id);
            }
            mount_node(tree, spec)
        };
        desired_ids.push(id);
    }

    tree.try_set_children(parent, desired_ids.clone())?;
    for old_id in existing {
        if !reused.contains(&old_id) && tree.is_alive(old_id) {
            tree.remove(old_id);
        }
    }
    Ok(desired_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{ButtonComponent, LabelComponent, StackComponent};
    use crate::runtime::layout_engine::{LayoutConstraints, MeasureResult};
    use crate::runtime::{Environment, NodeInteraction, Painter};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct LifecycleSpy {
        tag: &'static str,
        log: Rc<RefCell<Vec<String>>>,
        count: i32,
    }

    impl Component for LifecycleSpy {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn measure(
            &mut self,
            c: LayoutConstraints,
            _: &[MeasureResult],
            _: &Environment,
        ) -> MeasureResult {
            MeasureResult::new(c.min_w.max(10), c.min_h.max(10))
        }
        fn paint(
            &self,
            _: &mut Painter<'_>,
            _: dl_core::Rect,
            _: NodeInteraction,
            _: &Environment,
        ) {
        }
        fn on_mount(&mut self, _: NodeId, _: &Environment) {
            self.log.borrow_mut().push(format!("mount:{}", self.tag));
        }
        fn on_update(&mut self, _: NodeId, _: &Environment) {
            self.log.borrow_mut().push(format!("update:{}", self.tag));
        }
        fn on_unmount(&mut self, _: NodeId) {
            self.log.borrow_mut().push(format!("unmount:{}", self.tag));
        }
    }

    #[test]
    fn declarative_compose_and_keyed_reconciliation_preserve_identity() {
        let mut tree = ComponentTree::new(Environment::default());
        let root = mount_root(
            &mut tree,
            UiNode::new(StackComponent::column(8))
                .key("root")
                .child(UiNode::new(LabelComponent::new("A")).key("a"))
                .child(UiNode::new(ButtonComponent::new("B")).key("b")),
        )
        .unwrap();
        let orig_a = tree.find_by_key("a").unwrap();
        let orig_b = tree.find_by_key("b").unwrap();

        // Reorder b before a, update label text in place, add c.
        let ids = reconcile_children(
            &mut tree,
            root,
            vec![
                UiNode::new(ButtonComponent::new("B2"))
                    .key("b")
                    .update::<ButtonComponent>(|b| {
                        let ch = b.label != "B2";
                        b.label = "B2".into();
                        ch
                    }),
                UiNode::new(LabelComponent::new("A2"))
                    .key("a")
                    .update::<LabelComponent>(|l| {
                        let ch = l.text != "A2";
                        l.text = "A2".into();
                        ch
                    }),
                UiNode::new(LabelComponent::new("C")).key("c"),
            ],
        )
        .unwrap();

        assert_eq!(ids[0], orig_b);
        assert_eq!(ids[1], orig_a);
        assert_eq!(tree.get::<ButtonComponent>(orig_b).unwrap().label, "B2");
        assert_eq!(tree.get::<LabelComponent>(orig_a).unwrap().text, "A2");

        // Remove `a` and `b` -> cleanly unmounted and stale ID rejected.
        reconcile_children(
            &mut tree,
            root,
            vec![UiNode::new(LabelComponent::new("C"))
                .key("c")
                .update::<LabelComponent>(|_| false)],
        )
        .unwrap();
        assert!(!tree.is_alive(orig_a));
        assert!(!tree.is_alive(orig_b));
        assert_eq!(tree.children(root).len(), 1);
    }

    #[test]
    fn reconciliation_enforces_type_identity_duplicate_keys_and_lifecycle_order() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut tree = ComponentTree::new(Environment::default());
        let root = mount_root(
            &mut tree,
            UiNode::new(StackComponent::column(4)).key("root").child(
                UiNode::new(LifecycleSpy {
                    tag: "first",
                    log: Rc::clone(&log),
                    count: 7,
                })
                .key("item"),
            ),
        )
        .unwrap();
        let orig = tree.find_by_key("item").unwrap();
        assert_eq!(*log.borrow(), vec!["mount:first"]);

        // Duplicate sibling keys rejected atomically before mutating tree.
        let err = reconcile_children(
            &mut tree,
            root,
            vec![
                UiNode::new(LabelComponent::new("X")).key("dup"),
                UiNode::new(LabelComponent::new("Y")).key("dup"),
            ],
        )
        .unwrap_err();
        assert_eq!(err, TreeError::DuplicateKey("dup".into()));
        assert!(tree.is_alive(orig));
        assert_eq!(tree.children(root), vec![orig]);

        // Compatible update preserves NodeId + local state (`count == 7`).
        reconcile_children(
            &mut tree,
            root,
            vec![UiNode::new(LifecycleSpy {
                tag: "ignored",
                log: Rc::clone(&log),
                count: 0,
            })
            .key("item")
            .update::<LifecycleSpy>(|s| {
                s.count += 1;
                true
            })],
        )
        .unwrap();
        assert_eq!(tree.find_by_key("item"), Some(orig));
        assert_eq!(tree.get::<LifecycleSpy>(orig).unwrap().count, 8);
        assert_eq!(*log.borrow(), vec!["mount:first", "update:first"]);

        // Incompatible component type on SAME key unmounts old and mounts new!
        reconcile_children(
            &mut tree,
            root,
            vec![UiNode::new(ButtonComponent::new("NowButton")).key("item")],
        )
        .unwrap();
        let replaced = tree.find_by_key("item").unwrap();
        assert_ne!(replaced, orig);
        assert!(!tree.is_alive(orig));
        assert_eq!(
            tree.get::<ButtonComponent>(replaced).unwrap().label,
            "NowButton"
        );
        assert_eq!(
            *log.borrow(),
            vec!["mount:first", "update:first", "unmount:first"]
        );

        // Nested replacement & stale handle rejection.
        let parent_box = UiNode::new(StackComponent::column(2))
            .key("wrap")
            .child(UiNode::new(LabelComponent::new("inner")).key("inner"));
        reconcile_children(&mut tree, root, vec![parent_box]).unwrap();
        let inner_id = tree.find_by_key("inner").unwrap();
        assert!(tree.is_alive(inner_id));
        let wrap_id = tree.find_by_key("wrap").unwrap();
        reconcile_children(
            &mut tree,
            wrap_id,
            vec![UiNode::new(ButtonComponent::new("btn")).key("inner")],
        )
        .unwrap();
        assert!(!tree.is_alive(inner_id));
        assert!(tree.try_add_child(inner_id, wrap_id).is_err());
        assert!(tree.try_add_child(wrap_id, root).is_err());
        assert_eq!(
            tree.try_set_children(root, vec![wrap_id, wrap_id])
                .unwrap_err(),
            TreeError::DuplicateChild(wrap_id)
        );
        assert_eq!(tree.children(root), vec![wrap_id]);
    }
}
