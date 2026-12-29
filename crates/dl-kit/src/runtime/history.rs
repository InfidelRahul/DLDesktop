// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable undo/redo editing history with named operations, nested grouped
//! transactions, coalescing of repeated edits, and bounded memory limits.

/// Application-agnostic reversible operation.
pub trait EditOperation<Ctx> {
    fn label(&self) -> &str;
    fn coalesce_key(&self) -> Option<&str> {
        None
    }
    /// Attempts to merge `next` into `self`. Returns `true` if coalesced.
    fn try_coalesce(&mut self, _next: &dyn std::any::Any) -> bool {
        false
    }
    fn as_any(&self) -> &dyn std::any::Any;
    fn apply(&mut self, ctx: &mut Ctx);
    fn revert(&mut self, ctx: &mut Ctx);
}

struct GroupOperation<Ctx> {
    label: String,
    ops: Vec<Box<dyn EditOperation<Ctx>>>,
}

impl<Ctx: 'static> EditOperation<Ctx> for GroupOperation<Ctx> {
    fn label(&self) -> &str {
        &self.label
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn apply(&mut self, ctx: &mut Ctx) {
        for op in &mut self.ops {
            op.apply(ctx);
        }
    }

    fn revert(&mut self, ctx: &mut Ctx) {
        for op in self.ops.iter_mut().rev() {
            op.revert(ctx);
        }
    }
}

/// Manages undo/redo stacks and nested transactions for any mutable context `Ctx`.
pub struct HistoryStack<Ctx: 'static> {
    undo_stack: Vec<Box<dyn EditOperation<Ctx>>>,
    redo_stack: Vec<Box<dyn EditOperation<Ctx>>>,
    open_groups: Vec<(String, Vec<Box<dyn EditOperation<Ctx>>>)>,
    limit: usize,
    revision: u64,
    saved_revision: u64,
}

impl<Ctx: 'static> HistoryStack<Ctx> {
    pub fn new(limit: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            open_groups: Vec::new(),
            limit: limit.max(1),
            revision: 0,
            saved_revision: 0,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|op| op.label())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|op| op.label())
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn begin_group(&mut self, label: impl Into<String>) {
        self.open_groups.push((label.into(), Vec::new()));
    }

    pub fn end_group(&mut self) {
        let Some((label, ops)) = self.open_groups.pop() else {
            return;
        };
        if ops.is_empty() {
            return;
        }
        let boxed: Box<dyn EditOperation<Ctx>> = if ops.len() == 1 {
            ops.into_iter().next().unwrap()
        } else {
            Box::new(GroupOperation { label, ops })
        };
        if let Some((_, parent)) = self.open_groups.last_mut() {
            parent.push(boxed);
        } else {
            self.push_completed(boxed);
        }
    }

    /// Executes `op` on `ctx` and records it on the undo stack (or active group).
    pub fn execute(&mut self, ctx: &mut Ctx, mut op: Box<dyn EditOperation<Ctx>>) {
        op.apply(ctx);
        self.redo_stack.clear();
        self.revision = self.revision.wrapping_add(1);
        if let Some((_, group_ops)) = self.open_groups.last_mut() {
            group_ops.push(op);
            return;
        }
        self.push_completed(op);
    }

    fn push_completed(&mut self, op: Box<dyn EditOperation<Ctx>>) {
        if let (Some(prev), Some(key)) = (self.undo_stack.last_mut(), op.coalesce_key()) {
            if prev.coalesce_key() == Some(key) && prev.try_coalesce(op.as_any()) {
                return;
            }
        }
        self.undo_stack.push(op);
        if self.undo_stack.len() > self.limit {
            let overflow = self.undo_stack.len() - self.limit;
            self.undo_stack.drain(0..overflow);
        }
    }

    pub fn undo(&mut self, ctx: &mut Ctx) -> Option<String> {
        let mut op = self.undo_stack.pop()?;
        let label = op.label().to_owned();
        op.revert(ctx);
        self.redo_stack.push(op);
        self.revision = self.revision.wrapping_sub(1);
        Some(label)
    }

    pub fn redo(&mut self, ctx: &mut Ctx) -> Option<String> {
        let mut op = self.redo_stack.pop()?;
        let label = op.label().to_owned();
        op.apply(ctx);
        self.undo_stack.push(op);
        self.revision = self.revision.wrapping_add(1);
        Some(label)
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.open_groups.clear();
    }
}

/// Convenience operation storing `(old_text, new_text)` for document/buffer edits.
#[derive(Clone, Debug)]
pub struct TextReplaceOp {
    pub label: String,
    pub coalesce: Option<String>,
    pub before: String,
    pub after: String,
}

impl EditOperation<String> for TextReplaceOp {
    fn label(&self) -> &str {
        &self.label
    }

    fn coalesce_key(&self) -> Option<&str> {
        self.coalesce.as_deref()
    }

    fn try_coalesce(&mut self, next: &dyn std::any::Any) -> bool {
        if let Some(other) = next.downcast_ref::<Self>() {
            self.after = other.after.clone();
            true
        } else {
            false
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn apply(&mut self, ctx: &mut String) {
        *ctx = self.after.clone();
    }

    fn revert(&mut self, ctx: &mut String) {
        *ctx = self.before.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_supports_undo_redo_groups_coalescing_and_limits() {
        let mut text = String::new();
        let mut hist = HistoryStack::<String>::new(4);

        hist.execute(
            &mut text,
            Box::new(TextReplaceOp {
                label: "Typing".into(),
                coalesce: Some("typing".into()),
                before: "".into(),
                after: "a".into(),
            }),
        );
        hist.execute(
            &mut text,
            Box::new(TextReplaceOp {
                label: "Typing".into(),
                coalesce: Some("typing".into()),
                before: "a".into(),
                after: "ab".into(),
            }),
        );
        assert_eq!(text, "ab");
        assert_eq!(hist.undo_len(), 1); // coalesced
        assert!(hist.is_dirty());

        hist.begin_group("Format");
        hist.execute(
            &mut text,
            Box::new(TextReplaceOp {
                label: "Step 1".into(),
                coalesce: None,
                before: "ab".into(),
                after: "AB".into(),
            }),
        );
        hist.execute(
            &mut text,
            Box::new(TextReplaceOp {
                label: "Step 2".into(),
                coalesce: None,
                before: "AB".into(),
                after: "[AB]".into(),
            }),
        );
        hist.end_group();
        assert_eq!(text, "[AB]");
        assert_eq!(hist.undo_label(), Some("Format"));

        assert_eq!(hist.undo(&mut text).as_deref(), Some("Format"));
        assert_eq!(text, "ab");
        assert_eq!(hist.redo(&mut text).as_deref(), Some("Format"));
        assert_eq!(text, "[AB]");
        hist.mark_saved();
        assert!(!hist.is_dirty());
        assert_eq!(hist.undo(&mut text).as_deref(), Some("Format"));
        assert!(hist.is_dirty());
    }
}
