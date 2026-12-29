// SPDX-License-Identifier: MIT OR Apache-2.0
//! Declarative Rust composition API with keyed reconciliation built directly
//! atop `ComponentTree` (zero macros required).

use std::collections::{BTreeMap, HashSet};
use std::any::TypeId;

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
    let UiNode { key, style, visible, enabled, factory, children, .. } = spec;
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
    if let Some(old_root) = tree.root() {
        tree.remove(old_root);
    }
    let id = mount_node(tree, spec);
    tree.try_set_root(id)?;
    Ok(id)
}

/// Reconciles `parent`'s children against `specs` using stable `NodeKey` matching:
/// - matching key + compatible updater preserves existing `NodeId` and local state;
/// - unmatched existing children are cleanly unmounted (preventing leaks);
/// - children are reordered atomically via `try_set_children`.
pub fn reconcile_children(
    tree: &mut ComponentTree,
    parent: NodeId,
    specs: Vec<UiNode>,
) -> Result<Vec<NodeId>, TreeError> {
    if !tree.is_alive(parent) {
        return Err(TreeError::NodeNotFound(parent));
    }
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
        let matched = if let Some(ref k) = spec.key {
            by_key.remove(&k.0)
        } else {
            unkeyed_iter.next()
        };

        let id = if let Some(existing_id) = matched {
            reused.insert(existing_id);
            let UiNode { key, style, visible, enabled, factory, updater, children, .. } = spec;
            if let Some(upd) = updater {
                let mut changed = false;
                let _ = tree.mutate_raw(existing_id, DirtyFlags::NONE, |c| {
                    changed = upd(c);
                });
                if changed {
                    tree.mark_dirty(existing_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                }
            } else {
                tree.replace_component_boxed(existing_id, factory(), style, key)?;
            }
            tree.set_style(existing_id, style);
            tree.set_node_enabled_visible(existing_id, enabled, visible);
            reconcile_children(tree, existing_id, children)?;
            existing_id
        } else {
            mount_node(tree, spec)
        };
        desired_ids.push(id);
    }

    tree.try_set_children(parent, desired_ids.clone())?;
    for old_id in existing {
        if !reused.contains(&old_id) {
            tree.remove(old_id);
        }
    }
    Ok(desired_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{ButtonComponent, LabelComponent, StackComponent};
    use crate::runtime::Environment;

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

        // Reorder b before a, update label text in place, drop nothing, add c.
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

        // Remove `a` -> cleanly unmounted and stale ID rejected.
        reconcile_children(&mut tree, root, vec![UiNode::new(LabelComponent::new("C")).key("c").update::<LabelComponent>(|_| false)]).unwrap();
        assert!(!tree.is_alive(orig_a));
        assert!(!tree.is_alive(orig_b));
        assert_eq!(tree.children(root).len(), 1);
    }
}
