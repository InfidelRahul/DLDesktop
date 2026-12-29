// SPDX-License-Identifier: MIT OR Apache-2.0
//! Containers and Horizon Glass surfaces: panel, group box, section, glass
//! container, accordion/collapsible group, inset/elevated surfaces, empty state,
//! and skeleton placeholder.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::{draw_card, sr};

pub fn draw_panel(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale;
    let sf = s as f32;
    canvas.fill_rounded_rect_shadow(sr(rect, s), radius * sf, 12.0 * sf, s, 84);
    draw_card(canvas, rect, radius, theme);
}

pub fn draw_inset_surface(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale;
    let sf = s as f32;
    let bg = if theme.mode == dl_core::ThemeMode::Dark {
        ColorRgba::rgba(0, 0, 0, 62)
    } else {
        ColorRgba::rgba(18, 22, 40, 12)
    };
    canvas.fill_rounded_rect(sr(rect, s), radius * sf, bg, Some(theme.divider));
}

pub fn draw_section_header(
    canvas: &mut Canvas,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    theme: &KitTheme,
) {
    let s = theme.scale;
    let sf = s as f32;
    canvas.draw_text_ttf(
        rect.x * s,
        rect.y * s,
        title,
        theme.tokens.text_primary,
        FontFace::SansBold,
        14.0 * sf,
        Some(rect.width * s as u32),
    );
    if let Some(sub) = subtitle {
        canvas.draw_text_ttf(
            rect.x * s,
            (rect.y + 20) * s,
            sub,
            theme.tokens.text_secondary,
            FontFace::Sans,
            11.5 * sf,
            Some(rect.width * s as u32),
        );
    }
}

pub fn draw_group_box(canvas: &mut Canvas, rect: Rect, title: &str, theme: &KitTheme) -> Rect {
    let s = theme.scale;
    let sf = s as f32;
    canvas.draw_text_ttf(
        rect.x * s,
        rect.y * s,
        title,
        theme.tokens.text_secondary,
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

pub fn draw_accordion_header(
    canvas: &mut Canvas,
    rect: Rect,
    title: &str,
    expanded: bool,
    theme: &KitTheme,
) {
    let s = theme.scale;
    let sf = s as f32;
    draw_card(canvas, rect, 10.0, theme);
    let bold = FontAtlas::for_face(FontFace::SansBold);
    let ty = bold.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
    canvas.draw_text_ttf(
        (rect.x + 14) * s,
        ty,
        title,
        theme.tokens.text_primary,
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
        theme.tokens.text_secondary,
    );
}

pub fn draw_empty_state(
    canvas: &mut Canvas,
    rect: Rect,
    icon: BootstrapIcon,
    title: &str,
    hint: &str,
    theme: &KitTheme,
) {
    let s = theme.scale;
    let sf = s as f32;
    let cx = rect.x + (rect.width as i32 / 2);
    let cy = rect.y + (rect.height as i32 / 2);
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(Rect::new(cx - 18, cy - 38, 36, 36), s),
        icon,
        theme.tokens.text_tertiary,
    );
    canvas.draw_text_ttf_centered(
        sr(
            Rect::new(rect.x + 12, cy + 4, rect.width.saturating_sub(24), 22),
            s,
        ),
        title,
        theme.tokens.text_primary,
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
        theme.tokens.text_secondary,
        FontFace::Sans,
        12.0 * sf,
        false,
    );
}

pub fn draw_skeleton_placeholder(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale;
    let sf = s as f32;
    let c = if theme.mode == dl_core::ThemeMode::Dark {
        ColorRgba::rgba(255, 255, 255, 20)
    } else {
        ColorRgba::rgba(18, 22, 40, 18)
    };
    canvas.fill_rounded_rect(sr(rect, s), radius * sf, c, None);
}
