// SPDX-License-Identifier: MIT OR Apache-2.0
//! Recursive horizontal/vertical split-pane layout tree for `dl-terminal`.

use dl_core::Rect;
use serde::{Deserialize, Serialize};

pub const DIVIDER_THICKNESS: i32 = 4;
const MIN_RATIO: f32 = 0.18;
const MAX_RATIO: f32 = 0.82;

pub type PaneId = u32;
pub type SplitId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitDir {
    /// Divides space left | right (vertical separator bar).
    Vertical,
    /// Divides space top / bottom (horizontal separator bar).
    Horizontal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SplitNode {
    Leaf(PaneId),
    Split {
        id: SplitId,
        dir: SplitDir,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneLayout {
    pub pane_id: PaneId,
    pub rect: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DividerLayout {
    pub split_id: SplitId,
    pub dir: SplitDir,
    pub container: Rect,
    pub rect: Rect,
}

impl SplitNode {
    pub fn leaf(id: PaneId) -> Self {
        Self::Leaf(id)
    }

    pub fn leaf_ids(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.leaf_ids(out);
                second.leaf_ids(out);
            }
        }
    }

    #[cfg(test)]
    pub fn count_leaves(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.count_leaves() + second.count_leaves(),
        }
    }

    /// Replaces `target` leaf with a `Split` holding `target` and `new_pane`.
    pub fn split_leaf(
        &mut self,
        target: PaneId,
        new_pane: PaneId,
        split_id: SplitId,
        dir: SplitDir,
    ) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                let first = Box::new(Self::Leaf(target));
                let second = Box::new(Self::Leaf(new_pane));
                *self = Self::Split {
                    id: split_id,
                    dir,
                    ratio: 0.5,
                    first,
                    second,
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(target, new_pane, split_id, dir)
                    || second.split_leaf(target, new_pane, split_id, dir)
            }
        }
    }

    /// Removes `target` leaf, collapsing its parent split to the surviving sibling.
    /// Returns `None` if `self` itself was the sole matching leaf.
    pub fn close_leaf(self, target: PaneId) -> (Option<Self>, bool) {
        match self {
            Self::Leaf(id) if id == target => (None, true),
            Self::Leaf(_) => (Some(self), false),
            Self::Split {
                id,
                dir,
                ratio,
                first,
                second,
            } => {
                let (next_first, removed_first) = first.close_leaf(target);
                if removed_first {
                    let node = match next_first {
                        Some(f) => Self::Split {
                            id,
                            dir,
                            ratio,
                            first: Box::new(f),
                            second,
                        },
                        None => *second,
                    };
                    return (Some(node), true);
                }
                let first = next_first.expect("unchanged first branch");
                let (next_second, removed_second) = second.close_leaf(target);
                if removed_second {
                    let node = match next_second {
                        Some(s) => Self::Split {
                            id,
                            dir,
                            ratio,
                            first: Box::new(first),
                            second: Box::new(s),
                        },
                        None => first,
                    };
                    return (Some(node), true);
                }
                (
                    Some(Self::Split {
                        id,
                        dir,
                        ratio,
                        first: Box::new(first),
                        second: Box::new(next_second.expect("unchanged second branch")),
                    }),
                    false,
                )
            }
        }
    }

    pub fn set_ratio(&mut self, split_id: SplitId, ratio: f32) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Split {
                id,
                ratio: cur,
                first,
                second,
                ..
            } => {
                if *id == split_id {
                    *cur = ratio.clamp(MIN_RATIO, MAX_RATIO);
                    return true;
                }
                first.set_ratio(split_id, ratio) || second.set_ratio(split_id, ratio)
            }
        }
    }

    pub fn compute_layout(
        &self,
        bounds: Rect,
        panes: &mut Vec<PaneLayout>,
        dividers: &mut Vec<DividerLayout>,
    ) {
        match self {
            Self::Leaf(pane_id) => {
                panes.push(PaneLayout {
                    pane_id: *pane_id,
                    rect: bounds,
                });
            }
            Self::Split {
                id,
                dir,
                ratio,
                first,
                second,
            } => {
                let r = ratio.clamp(MIN_RATIO, MAX_RATIO);
                let div = DIVIDER_THICKNESS;
                match dir {
                    SplitDir::Vertical => {
                        let usable = (bounds.width as i32 - div).max(20);
                        let w1 = ((usable as f32 * r).round() as i32).clamp(10, usable - 10);
                        let w2 = (usable - w1).max(10);
                        let r1 = Rect::new(bounds.x, bounds.y, w1 as u32, bounds.height);
                        let dr = Rect::new(bounds.x + w1, bounds.y, div as u32, bounds.height);
                        let r2 = Rect::new(bounds.x + w1 + div, bounds.y, w2 as u32, bounds.height);
                        dividers.push(DividerLayout {
                            split_id: *id,
                            dir: *dir,
                            container: bounds,
                            rect: dr,
                        });
                        first.compute_layout(r1, panes, dividers);
                        second.compute_layout(r2, panes, dividers);
                    }
                    SplitDir::Horizontal => {
                        let usable = (bounds.height as i32 - div).max(20);
                        let h1 = ((usable as f32 * r).round() as i32).clamp(10, usable - 10);
                        let h2 = (usable - h1).max(10);
                        let r1 = Rect::new(bounds.x, bounds.y, bounds.width, h1 as u32);
                        let dr = Rect::new(bounds.x, bounds.y + h1, bounds.width, div as u32);
                        let r2 = Rect::new(bounds.x, bounds.y + h1 + div, bounds.width, h2 as u32);
                        dividers.push(DividerLayout {
                            split_id: *id,
                            dir: *dir,
                            container: bounds,
                            rect: dr,
                        });
                        first.compute_layout(r1, panes, dividers);
                        second.compute_layout(r2, panes, dividers);
                    }
                }
            }
        }
    }

    pub fn next_leaf(&self, current: PaneId, forward: bool) -> PaneId {
        let mut ids = Vec::new();
        self.leaf_ids(&mut ids);
        if ids.is_empty() {
            return current;
        }
        let idx = ids.iter().position(|&id| id == current).unwrap_or(0);
        let next = if forward {
            (idx + 1) % ids.len()
        } else {
            (idx + ids.len() - 1) % ids.len()
        };
        ids[next]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_resizes_cycles_and_collapses_panes() {
        let mut root = SplitNode::leaf(1);
        assert!(root.split_leaf(1, 2, 100, SplitDir::Vertical));
        assert!(root.split_leaf(2, 3, 101, SplitDir::Horizontal));
        assert_eq!(root.count_leaves(), 3);
        assert!(root.set_ratio(100, 0.4));

        let mut panes = Vec::new();
        let mut divs = Vec::new();
        root.compute_layout(Rect::new(0, 0, 800, 600), &mut panes, &mut divs);
        assert_eq!(panes.len(), 3);
        assert_eq!(divs.len(), 2);
        assert!(panes[0].rect.width < panes[1].rect.width);
        assert_eq!(panes[1].rect.x, panes[2].rect.x);
        assert!(panes[2].rect.y > panes[1].rect.y);

        assert_eq!(root.next_leaf(1, true), 2);
        assert_eq!(root.next_leaf(3, true), 1);
        assert_eq!(root.next_leaf(1, false), 3);

        let (collapsed, removed) = root.close_leaf(2);
        assert!(removed);
        let tree = collapsed.expect("remaining tree");
        assert_eq!(tree.count_leaves(), 2);
        let mut ids = Vec::new();
        tree.leaf_ids(&mut ids);
        assert_eq!(ids, vec![1, 3]);

        let encoded = toml::to_string(&tree).expect("serialize split tree");
        let back: SplitNode = toml::from_str(&encoded).expect("deserialize split tree");
        assert_eq!(back, tree);
    }
}
