// SPDX-License-Identifier: MIT OR Apache-2.0
//! Keyboard/accessibility focus management: tab order, focus traps, restoration,
//! and standardized Horizon Glass focus rings.

use dl_core::{ColorRgba, Rect};
use dl_ui::Canvas;

use crate::theme::KitTheme;

#[derive(Clone, Debug, Default)]
pub struct FocusManager {
    order: Vec<u64>,
    current: Option<u64>,
    trap_stack: Vec<(Vec<u64>, Option<u64>)>,
}

impl FocusManager {
    pub fn set_order(&mut self, ids: Vec<u64>) {
        self.order = ids;
        if let Some(cur) = self.current {
            if !self.active_order().contains(&cur) {
                self.current = self.active_order().first().copied();
            }
        }
    }

    pub fn current(&self) -> Option<u64> {
        self.current
    }

    pub fn set_focus(&mut self, id: u64) -> bool {
        if self.active_order().contains(&id) {
            self.current = Some(id);
            true
        } else {
            false
        }
    }

    pub fn clear_focus(&mut self) {
        self.current = None;
    }

    pub fn focus_next(&mut self) -> Option<u64> {
        let active = self.active_order().to_vec();
        if active.is_empty() {
            self.current = None;
            return None;
        }
        let next_idx = self
            .current
            .and_then(|c| active.iter().position(|&id| id == c))
            .map(|i| (i + 1) % active.len())
            .unwrap_or(0);
        self.current = Some(active[next_idx]);
        self.current
    }

    pub fn focus_prev(&mut self) -> Option<u64> {
        let active = self.active_order().to_vec();
        if active.is_empty() {
            self.current = None;
            return None;
        }
        let prev_idx = self
            .current
            .and_then(|c| active.iter().position(|&id| id == c))
            .map(|i| (i + active.len() - 1) % active.len())
            .unwrap_or(active.len() - 1);
        self.current = Some(active[prev_idx]);
        self.current
    }

    /// Pushes a modal focus trap remembering the previously focused control.
    pub fn push_trap(&mut self, modal_ids: Vec<u64>) {
        let prev = self.current;
        self.current = modal_ids.first().copied();
        self.trap_stack.push((modal_ids, prev));
    }

    /// Pops the top modal focus trap and restores prior focus.
    pub fn pop_trap(&mut self) -> Option<u64> {
        if let Some((_, prev)) = self.trap_stack.pop() {
            self.current = prev;
        }
        self.current
    }

    pub fn is_trapped(&self) -> bool {
        !self.trap_stack.is_empty()
    }

    fn active_order(&self) -> &[u64] {
        self.trap_stack
            .last()
            .map(|(ids, _)| ids.as_slice())
            .unwrap_or(&self.order)
    }
}

/// Draws the high-contrast two-colour DLDesign v1.0 keyboard focus indicator
/// strictly outside `rect` (hollow — never obscures interior content):
/// - **Black outer ring** (`interaction.focus_outer`, `#000000`)
/// - **White inner ring** (`interaction.focus_inner`, `#FFFFFF`)
pub fn draw_focus_ring(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let sc_120 = theme.scale_120();
    let sf = theme.scale_f32();
    let eff = theme.effects();
    let colors = theme.resolved().colors.interaction;
    let clear = ColorRgba::rgba(0, 0, 0, 0);
    // White inner ring strictly outside control bounds.
    let pad_inner = eff.focus_ring_offset_px.round().clamp(1.0, 4.0) as i32;
    let inner_ring = Rect::new(
        rect.x - pad_inner,
        rect.y - pad_inner,
        rect.width.saturating_add((pad_inner * 2) as u32),
        rect.height.saturating_add((pad_inner * 2) as u32),
    );
    canvas.fill_rounded_rect(
        dl_core::scale_120_rect(inner_ring, sc_120),
        (radius + pad_inner as f32) * sf,
        clear,
        Some(colors.focus_inner),
    );
    // Black outer ring strictly outside the white inner ring.
    let pad_outer = pad_inner + 1;
    let outer_ring = Rect::new(
        rect.x - pad_outer,
        rect.y - pad_outer,
        rect.width.saturating_add((pad_outer * 2) as u32),
        rect.height.saturating_add((pad_outer * 2) as u32),
    );
    canvas.fill_rounded_rect(
        dl_core::scale_120_rect(outer_ring, sc_120),
        (radius + pad_outer as f32) * sf,
        clear,
        Some(colors.focus_outer),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_manager_cycles_traps_and_restores() {
        let mut fm = FocusManager::default();
        fm.set_order(vec![1, 2, 3]);
        assert_eq!(fm.focus_next(), Some(1));
        assert_eq!(fm.focus_next(), Some(2));
        assert_eq!(fm.focus_prev(), Some(1));
        assert_eq!(fm.focus_prev(), Some(3));

        fm.push_trap(vec![10, 11]);
        assert!(fm.is_trapped());
        assert_eq!(fm.current(), Some(10));
        assert!(!fm.set_focus(1));
        assert_eq!(fm.focus_next(), Some(11));
        assert_eq!(fm.focus_next(), Some(10));

        assert_eq!(fm.pop_trap(), Some(3));
        assert!(!fm.is_trapped());
    }
}
