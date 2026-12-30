// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deprecated immediate-mode container & surface helpers retained solely for
//! internal tests. Prefer `dl_kit::components::glass::*` (built on
//! `dl_design::MaterialRole`) for all new code.

use dl_core::Rect;
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
#[allow(deprecated)]
use crate::widgets::{draw_card, sr};

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::glass::GlassPanel instead."
)]
pub fn draw_panel(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    canvas.fill_rounded_rect_shadow(sr(rect, s), radius * sf, 12.0 * sf, s, 84);
    draw_card(canvas, rect, radius, theme);
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::glass::* instead."
)]
pub fn draw_inset_surface(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    let bg = theme.resolved().colors.interaction.hover;
    canvas.fill_rounded_rect(sr(rect, s), radius * sf, bg, Some(theme.divider()));
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::LabelComponent instead."
)]
pub fn draw_section_header(
    canvas: &mut Canvas,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    canvas.draw_text_ttf(
        rect.x * s,
        rect.y * s,
        title,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        14.0 * sf,
        Some(rect.width * s as u32),
    );
    if let Some(sub) = subtitle {
        canvas.draw_text_ttf(
            rect.x * s,
            (rect.y + 20) * s,
            sub,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            11.5 * sf,
            Some(rect.width * s as u32),
        );
    }
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::glass::GlassCard instead."
)]
pub fn draw_group_box(canvas: &mut Canvas, rect: Rect, title: &str, theme: &KitTheme) -> Rect {
    let s = theme.scale();
    let sf = s as f32;
    canvas.draw_text_ttf(
        rect.x * s,
        rect.y * s,
        title,
        theme.resolved().colors.text.secondary,
        FontFace::SansBold,
        11.0 * sf,
        Some(rect.width * s as u32),
    );
    let body = Rect::new(
        rect.x,
        rect.y + 18,
        rect.width,
        rect.height.saturating_sub(18),
    );
    draw_card(canvas, body, 12.0, theme);
    body
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::AccordionComponent instead."
)]
pub fn draw_accordion_header(
    canvas: &mut Canvas,
    rect: Rect,
    title: &str,
    expanded: bool,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    draw_card(canvas, rect, 10.0, theme);
    let bold = FontAtlas::for_face(FontFace::SansBold);
    let ty = bold.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
    canvas.draw_text_ttf(
        (rect.x + 14) * s,
        ty,
        title,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        12.5 * sf,
        Some(rect.width.saturating_sub(42) * s as u32),
    );
    let icon = if expanded {
        BootstrapIcon::Dash
    } else {
        BootstrapIcon::ChevronRight
    };
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(
            Rect::new(
                rect.right() - 26,
                rect.y + (rect.height as i32 - 14) / 2,
                14,
                14,
            ),
            s,
        ),
        icon,
        theme.resolved().colors.text.secondary,
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::EmptyStateComponent instead."
)]
pub fn draw_empty_state(
    canvas: &mut Canvas,
    rect: Rect,
    icon: BootstrapIcon,
    title: &str,
    hint: &str,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let cx = rect.x + (rect.width as i32 / 2);
    let cy = rect.y + (rect.height as i32 / 2);
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(Rect::new(cx - 18, cy - 38, 36, 36), s),
        icon,
        theme.resolved().colors.text.tertiary,
    );
    canvas.draw_text_ttf_centered(
        sr(
            Rect::new(rect.x + 12, cy + 4, rect.width.saturating_sub(24), 22),
            s,
        ),
        title,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        14.0 * sf,
        false,
    );
    canvas.draw_text_ttf_centered(
        sr(
            Rect::new(rect.x + 12, cy + 28, rect.width.saturating_sub(24), 20),
            s,
        ),
        hint,
        theme.resolved().colors.text.secondary,
        FontFace::Sans,
        12.0 * sf,
        false,
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SkeletonComponent instead."
)]
pub fn draw_skeleton_placeholder(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    let c = theme.resolved().colors.surface.control;
    canvas.fill_rounded_rect(sr(rect, s), radius * sf, c, None);
}
