// SPDX-License-Identifier: MIT OR Apache-2.0
//! Navigation components: sidebar rail, navigation bar, breadcrumb, pagination,
//! back/forward group, workspace switcher pills, status bar, and touch bottom nav.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::{sr, HitEntry};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavItem {
    pub id: u32,
    pub label: String,
    pub icon: BootstrapIcon,
    pub badge_count: u32,
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SidebarNavComponent instead."
)]
pub fn draw_sidebar_nav(
    canvas: &mut Canvas,
    rect: Rect,
    items: &[NavItem],
    active_id: u32,
    theme: &KitTheme,
) -> Vec<HitEntry<u32>> {
    let s = theme.scale();
    let sf = s as f32;
    let row_h = 36u32;
    let mut y = rect.y + 8;
    let mut hits = Vec::with_capacity(items.len());
    let sans = FontAtlas::for_face(FontFace::Sans);
    for item in items {
        let r = Rect::new(rect.x + 8, y, rect.width.saturating_sub(16), row_h);
        if r.bottom() > rect.bottom() {
            break;
        }
        let active = item.id == active_id;
        if active {
            canvas.fill_rounded_rect(
                sr(r, s),
                9.0 * sf,
                theme.resolved().colors.accent.primary,
                None,
            );
        }
        let fg = if active {
            theme.resolved().colors.accent.primary.on_color()
        } else {
            theme.resolved().colors.text.primary
        };
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(r.x + 10, r.y + 10, 16, 16), s),
            item.icon,
            fg,
        );
        let ly = sans.centered_text_y(r.y * s, r.height * s as u32, 12.5 * sf);
        canvas.draw_text_ttf(
            (r.x + 34) * s,
            ly,
            &item.label,
            fg,
            if active {
                FontFace::SansBold
            } else {
                FontFace::Sans
            },
            12.5 * sf,
            Some(r.width.saturating_sub(62) * s as u32),
        );
        if item.badge_count > 0 {
            crate::icons::draw_counter_badge(
                canvas,
                (r.right() - 18, r.y + 10),
                item.badge_count,
                theme,
            );
        }
        hits.push(HitEntry {
            rect: r,
            action: item.id,
        });
        y += row_h as i32 + 4;
    }
    hits
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::BreadcrumbComponent instead."
)]
pub fn draw_breadcrumb(
    canvas: &mut Canvas,
    rect: Rect,
    segments: &[&str],
    theme: &KitTheme,
) -> Vec<HitEntry<usize>> {
    let s = theme.scale();
    let sf = s as f32;
    let sans = FontAtlas::for_face(FontFace::Sans);
    let mut x = rect.x + 4;
    let mut hits = Vec::with_capacity(segments.len());
    for (idx, seg) in segments.iter().enumerate() {
        let is_last = idx + 1 == segments.len();
        let face = if is_last {
            FontFace::SansBold
        } else {
            FontFace::Sans
        };
        let tw = (sans.measure_width(seg, 12.0 * sf).ceil() as i32 / s).max(16) as u32;
        let r = Rect::new(x, rect.y, tw + 10, rect.height);
        let fg = if is_last {
            theme.resolved().colors.text.primary
        } else {
            theme.resolved().colors.text.secondary
        };
        let ty = sans.centered_text_y(rect.y * s, rect.height * s as u32, 12.0 * sf);
        canvas.draw_text_ttf(
            (x + 4) * s,
            ty,
            seg,
            fg,
            face,
            12.0 * sf,
            Some(tw * s as u32 + 8),
        );
        hits.push(HitEntry {
            rect: r,
            action: idx,
        });
        x += tw as i32 + 10;
        if !is_last {
            crate::icon_system::draw_bootstrap_compat(
                canvas,
                sr(
                    Rect::new(x, rect.y + (rect.height as i32 - 10) / 2, 10, 10),
                    s,
                ),
                BootstrapIcon::ChevronRight,
                theme.resolved().colors.text.tertiary,
            );
            x += 14;
        }
        if x >= rect.right() {
            break;
        }
    }
    hits
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_pagination(
    canvas: &mut Canvas,
    rect: Rect,
    page: usize,
    total_pages: usize,
    theme: &KitTheme,
) -> (Rect, Rect) {
    let s = theme.scale();
    let sf = s as f32;
    let bw = 30u32;
    let prev = Rect::new(rect.x, rect.y, bw, rect.height);
    let next = Rect::new(rect.right() - bw as i32, rect.y, bw, rect.height);
    let label = format!(
        "{} / {}",
        page.saturating_add(1).min(total_pages.max(1)),
        total_pages.max(1)
    );
    canvas.fill_rounded_rect(
        sr(prev, s),
        7.0 * sf,
        theme.control_bg(),
        Some(theme.divider()),
    );
    canvas.fill_rounded_rect(
        sr(next, s),
        7.0 * sf,
        theme.control_bg(),
        Some(theme.divider()),
    );
    canvas.draw_text_ttf_centered(
        sr(prev, s),
        "<",
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        12.0 * sf,
        false,
    );
    canvas.draw_text_ttf_centered(
        sr(next, s),
        ">",
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        12.0 * sf,
        false,
    );
    let mid = Rect::new(
        prev.right(),
        rect.y,
        rect.width.saturating_sub(bw * 2),
        rect.height,
    );
    canvas.draw_text_ttf_centered(
        sr(mid, s),
        &label,
        theme.resolved().colors.text.secondary,
        FontFace::Mono,
        11.5 * sf,
        false,
    );
    (prev, next)
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_bottom_nav(
    canvas: &mut Canvas,
    rect: Rect,
    items: &[NavItem],
    active_id: u32,
    theme: &KitTheme,
) -> Vec<HitEntry<u32>> {
    if items.is_empty() {
        return Vec::new();
    }
    let s = theme.scale();
    let sf = s as f32;
    canvas.fill_rect(sr(rect, s), ColorRgba::rgba(26, 28, 38, 224));
    canvas.fill_rect(
        sr(Rect::new(rect.x, rect.y, rect.width, 1), s),
        theme.divider(),
    );
    let seg_w = rect.width / items.len() as u32;
    let mut hits = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let r = Rect::new(
            rect.x + idx as i32 * seg_w as i32,
            rect.y,
            seg_w,
            rect.height,
        );
        let active = item.id == active_id;
        let fg = if active {
            theme.resolved().colors.accent.primary
        } else {
            theme.resolved().colors.text.secondary
        };
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(
                Rect::new(r.x + (r.width as i32 - 18) / 2, r.y + 7, 18, 18),
                s,
            ),
            item.icon,
            fg,
        );
        canvas.draw_text_ttf_centered(
            sr(Rect::new(r.x, r.y + 27, r.width, 16), s),
            &item.label,
            fg,
            if active {
                FontFace::SansBold
            } else {
                FontFace::Sans
            },
            10.0 * sf,
            false,
        );
        hits.push(HitEntry {
            rect: r,
            action: item.id,
        });
    }
    hits
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_workspace_pills(
    canvas: &mut Canvas,
    rect: Rect,
    count: usize,
    active: usize,
    theme: &KitTheme,
) -> Vec<HitEntry<usize>> {
    let mut hits = Vec::with_capacity(count);
    let gap = 6i32;
    let pw = 28u32;
    let mut x = rect.x;
    for i in 0..count {
        let r = Rect::new(x, rect.y, pw, rect.height.min(26));
        let is_cur = i == active;
        let bg = if is_cur {
            theme.resolved().colors.accent.primary
        } else {
            theme.control_bg()
        };
        let fg = if is_cur {
            theme.resolved().colors.accent.primary.on_color()
        } else {
            theme.resolved().colors.text.secondary
        };
        canvas.fill_rounded_rect(
            sr(r, theme.scale()),
            10.0 * theme.scale() as f32,
            bg,
            if is_cur { None } else { Some(theme.divider()) },
        );
        canvas.draw_text_ttf_centered(
            sr(r, theme.scale()),
            &(i + 1).to_string(),
            fg,
            FontFace::SansBold,
            11.0 * theme.scale() as f32,
            false,
        );
        hits.push(HitEntry { rect: r, action: i });
        x += pw as i32 + gap;
    }
    hits
}
