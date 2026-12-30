// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable desktop system surface renderers & models: OSD volume/brightness
//! overlay, clipboard history model, session/power actions, and global status bar.

use std::collections::VecDeque;

use dl_core::Rect;
use dl_ui::{BootstrapIcon, Canvas, FontFace};

use crate::theme::KitTheme;
#[allow(deprecated)]
use crate::widgets::{draw_popover, sr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdKind {
    Volume,
    Brightness,
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ToastHostComponent / Shell OSD instead."
)]
pub fn draw_osd_overlay(
    canvas: &mut Canvas,
    viewport: Rect,
    kind: OsdKind,
    fraction: f32,
    theme: &KitTheme,
) {
    let w = 220u32.min(viewport.width.saturating_sub(32));
    let h = 48u32;
    let r = Rect::new(
        viewport.x + (viewport.width.saturating_sub(w) / 2) as i32,
        viewport.bottom() - 120,
        w,
        h,
    );
    draw_popover(canvas, r, theme);
    let icon = match kind {
        OsdKind::Volume => BootstrapIcon::VolumeUp,
        OsdKind::Brightness => BootstrapIcon::BrightnessHigh,
    };
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(Rect::new(r.x + 14, r.y + 15, 18, 18), theme.scale()),
        icon,
        theme.resolved().colors.text.primary,
    );
    crate::feedback::draw_progress_bar(
        canvas,
        Rect::new(r.x + 42, r.y + 20, w.saturating_sub(58), 8),
        fraction,
        theme.resolved().colors.accent.primary,
        theme,
    );
}

#[derive(Clone, Debug, Default)]
pub struct ClipboardHistory {
    entries: VecDeque<String>,
    max_entries: usize,
}

impl ClipboardHistory {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn push(&mut self, text: impl Into<String>) {
        let t = text.into();
        if t.is_empty() || t.len() > 64 * 1024 {
            return;
        }
        self.entries.retain(|existing| existing != &t);
        self.entries.push_front(t);
        while self.entries.len() > self.max_entries {
            self.entries.pop_back();
        }
    }

    pub fn remove(&mut self, index: usize) -> Option<String> {
        self.entries.remove(index)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn search(&self, query: &str) -> Vec<(usize, &str)> {
        let q = query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, s)| q.is_empty() || s.to_ascii_lowercase().contains(&q))
            .map(|(i, s)| (i, s.as_str()))
            .collect()
    }

    pub fn entries(&self) -> &VecDeque<String> {
        &self.entries
    }
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::BannerComponent / Shell lock view instead."
)]
pub fn draw_lock_banner(
    canvas: &mut Canvas,
    viewport: Rect,
    clock_text: &str,
    date_text: &str,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let w = 260u32.min(viewport.width.saturating_sub(32));
    let r = Rect::new(
        viewport.x + (viewport.width.saturating_sub(w) / 2) as i32,
        viewport.y + 48,
        w,
        92,
    );
    draw_popover(canvas, r, theme);
    canvas.draw_text_ttf_centered(
        sr(Rect::new(r.x, r.y + 12, w, 44), s),
        clock_text,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        32.0 * sf,
        false,
    );
    canvas.draw_text_ttf_centered(
        sr(Rect::new(r.x, r.y + 58, w, 22), s),
        date_text,
        theme.resolved().colors.text.secondary,
        FontFace::Sans,
        13.0 * sf,
        false,
    );
}
