// SPDX-License-Identifier: MIT OR Apache-2.0
//! Dialog/overlay model types (`DialogKind`, `ToastItem`, `fuzzy_score`) and
//! deprecated immediate-mode `draw_*` helpers. Prefer retained
//! `dl_kit::components::{MenuViewComponent, DialogComponent, TooltipComponent, SheetComponent}`.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

#[allow(deprecated)]
use crate::controls::{draw_button_variant, ButtonVariant};
use crate::theme::KitTheme;
#[allow(deprecated)]
use crate::widgets::{draw_popover, sr, HitEntry, WidgetState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Info,
    Warning,
    Error,
    Destructive,
    Form,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: u32,
    pub label: String,
    pub shortcut: Option<String>,
    pub icon: Option<BootstrapIcon>,
    pub separator_after: bool,
    pub disabled: bool,
    pub has_submenu: bool,
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::MenuViewComponent instead."
)]
pub fn draw_menu(
    canvas: &mut Canvas,
    origin: (i32, i32),
    width: u32,
    items: &[MenuItem],
    theme: &KitTheme,
) -> Vec<HitEntry<u32>> {
    let row_h = 32u32;
    let pad = 6u32;
    let height = pad * 2 + items.len() as u32 * row_h;
    let rect = Rect::new(origin.0, origin.1, width, height);
    draw_popover(canvas, rect, theme);
    let s = theme.scale();
    let sf = s as f32;
    let sans = FontAtlas::for_face(FontFace::Sans);
    let mut hits = Vec::with_capacity(items.len());
    let mut y = origin.1 + pad as i32;
    for item in items {
        let r = Rect::new(origin.0 + 6, y, width.saturating_sub(12), row_h);
        let fg = if item.disabled {
            theme.resolved().colors.text.tertiary
        } else {
            theme.resolved().colors.text.primary
        };
        let mut tx = r.x + 8;
        if let Some(ic) = item.icon {
            crate::icon_system::draw_bootstrap_compat(
                canvas,
                sr(Rect::new(tx, r.y + 9, 14, 14), s),
                ic,
                fg,
            );
            tx += 20;
        }
        let ly = sans.centered_text_y(r.y * s, r.height * s as u32, 12.0 * sf);
        canvas.draw_text_ttf(
            tx * s,
            ly,
            &item.label,
            fg,
            FontFace::Sans,
            12.0 * sf,
            Some(r.width.saturating_sub(72) * s as u32),
        );
        if let Some(sc) = &item.shortcut {
            canvas.draw_text_ttf(
                (r.right() - 46) * s,
                ly,
                sc,
                theme.resolved().colors.text.tertiary,
                FontFace::Mono,
                10.0 * sf,
                Some(40 * s as u32),
            );
        } else if item.has_submenu {
            crate::icon_system::draw_bootstrap_compat(
                canvas,
                sr(Rect::new(r.right() - 18, r.y + 10, 12, 12), s),
                BootstrapIcon::ChevronRight,
                theme.resolved().colors.text.secondary,
            );
        }
        if item.separator_after {
            canvas.fill_rect(
                sr(
                    Rect::new(r.x + 4, r.bottom() - 1, r.width.saturating_sub(8), 1),
                    s,
                ),
                theme.divider(),
            );
        }
        if !item.disabled {
            hits.push(HitEntry {
                rect: r,
                action: item.id,
            });
        }
        y += row_h as i32;
    }
    hits
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::TooltipComponent instead."
)]
pub fn draw_tooltip(
    canvas: &mut Canvas,
    anchor_top_center: (i32, i32),
    text: &str,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let sans = FontAtlas::for_face(FontFace::SansBold);
    let tw = (sans.measure_width(text, 11.0 * sf).ceil() as i32 / s).max(24) as u32 + 16;
    let th = 24u32;
    let r = Rect::new(
        anchor_top_center.0 - (tw / 2) as i32,
        anchor_top_center.1 - th as i32 - 6,
        tw,
        th,
    );
    draw_popover(canvas, r, theme);
    canvas.draw_text_ttf_centered(
        sr(r, s),
        text,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        11.0 * sf,
        false,
    );
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::DialogComponent instead."
)]
pub fn draw_typed_dialog(
    canvas: &mut Canvas,
    viewport: Rect,
    kind: DialogKind,
    title: &str,
    body: &str,
    secondary: &str,
    primary: &str,
    theme: &KitTheme,
) -> (Rect, Rect, Rect) {
    let (dlg, sec_r, pri_r) =
        crate::widgets::draw_dialog(canvas, viewport, title, body, secondary, primary, theme);
    if kind == DialogKind::Destructive {
        draw_button_variant(
            canvas,
            pri_r,
            primary,
            None,
            ButtonVariant::Destructive,
            false,
            WidgetState::default(),
            theme,
        );
    }
    (dlg, sec_r, pri_r)
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SheetComponent instead."
)]
pub fn draw_sheet(canvas: &mut Canvas, viewport: Rect, height: u32, theme: &KitTheme) -> Rect {
    let h = height.min(viewport.height.saturating_sub(24));
    let r = Rect::new(viewport.x, viewport.bottom() - h as i32, viewport.width, h);
    canvas.fill_rect(sr(viewport, theme.scale()), ColorRgba::rgba(6, 8, 16, 120));
    draw_popover(canvas, r, theme);
    // Grab handle pill at top center for touch drag dismiss.
    let handle = Rect::new(r.x + (r.width as i32 - 44) / 2, r.y + 8, 44, 4);
    canvas.fill_rounded_rect(
        sr(handle, theme.scale()),
        2.0 * theme.scale() as f32,
        theme.divider(),
        None,
    );
    r
}

/// Fuzzy subsequence scorer shared by Command Palette and global Search Overlay.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let cand = candidate.to_ascii_lowercase();
    if cand == q {
        return Some(1000);
    }
    if cand.starts_with(&q) {
        return Some(500 - cand.len() as i32);
    }
    let mut score = 0i32;
    let mut last_idx = None;
    let mut chars = cand.char_indices();
    for qc in q.chars() {
        let found = chars.find(|&(_, cc)| cc == qc)?;
        score += 10;
        if let Some(prev) = last_idx {
            if found.0 == prev + 1 {
                score += 12;
            }
        } else if found.0 == 0 {
            score += 15;
        }
        last_idx = Some(found.0);
    }
    Some(score - cand.len() as i32 / 4)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub remaining_ms: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ToastQueue {
    items: Vec<ToastItem>,
    next_id: u64,
}

impl ToastQueue {
    pub fn push(&mut self, title: impl Into<String>, body: impl Into<String>, ttl_ms: u32) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(ToastItem {
            id,
            title: title.into(),
            body: body.into(),
            remaining_ms: ttl_ms.max(500),
        });
        id
    }

    pub fn tick(&mut self, delta_ms: u32) {
        for t in &mut self.items {
            t.remaining_ms = t.remaining_ms.saturating_sub(delta_ms);
        }
        self.items.retain(|t| t.remaining_ms > 0);
    }

    pub fn dismiss(&mut self, id: u64) {
        self.items.retain(|t| t.id != id);
    }

    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }
}
