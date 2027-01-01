// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable system-settings components (category row, preference toggle,
//! storage usage bar, battery meter, shortcut editor row, account profile card).

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
#[allow(deprecated)]
use crate::widgets::{draw_badge, draw_card, sr};

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ListItemComponent instead."
)]
pub fn draw_settings_row(
    canvas: &mut Canvas,
    rect: Rect,
    icon: BootstrapIcon,
    icon_color: ColorRgba,
    title: &str,
    subtitle: Option<&str>,
    value_right: Option<&str>,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    draw_card(canvas, rect, 11.0, theme);
    draw_badge(
        canvas,
        Rect::new(rect.x + 12, rect.y + (rect.height as i32 - 28) / 2, 28, 28),
        icon,
        icon_color,
        theme,
    );
    let tx = rect.x + 50;
    let text_w = rect.width.saturating_sub(148);
    if let Some(sub) = subtitle {
        canvas.draw_text_ttf(
            tx * s,
            (rect.y + 8) * s,
            title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            12.5 * sf,
            Some(text_w * s as u32),
        );
        canvas.draw_text_ttf(
            tx * s,
            (rect.y + 25) * s,
            sub,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            10.5 * sf,
            Some(text_w * s as u32),
        );
    } else {
        let bold = FontAtlas::for_face(FontFace::SansBold);
        let ty = bold.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
        canvas.draw_text_ttf(
            tx * s,
            ty,
            title,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            12.5 * sf,
            Some(text_w * s as u32),
        );
    }
    if let Some(val) = value_right {
        let sans = FontAtlas::for_face(FontFace::Sans);
        let vy = sans.centered_text_y(rect.y * s, rect.height * s as u32, 11.5 * sf);
        canvas.draw_text_ttf(
            (rect.right() - 92) * s,
            vy,
            val,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            11.5 * sf,
            Some(68 * s as u32),
        );
    }
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(
            Rect::new(
                rect.right() - 22,
                rect.y + (rect.height as i32 - 12) / 2,
                12,
                12,
            ),
            s,
        ),
        BootstrapIcon::ChevronRight,
        theme.resolved().colors.text.tertiary,
    );
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_battery_meter(
    canvas: &mut Canvas,
    rect: Rect,
    pct: u8,
    charging: bool,
    power_saver: bool,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let clamped = pct.min(100);
    let fill_c = if clamped <= 20 && !charging {
        dl_design::StatusPalette::ERROR
    } else if power_saver {
        dl_design::StatusPalette::SUCCESS
    } else {
        theme.resolved().colors.text.primary
    };
    let body_w = rect.width.saturating_sub(4);
    let body = Rect::new(rect.x, rect.y, body_w, rect.height);
    canvas.fill_rounded_rect(
        sr(body, s),
        3.0 * sf,
        ColorRgba::rgba(0, 0, 0, 0),
        Some(theme.resolved().colors.text.secondary),
    );
    let inner_w = ((body_w.saturating_sub(4) as f32) * (clamped as f32 / 100.0)).round() as u32;
    if inner_w > 0 {
        canvas.fill_rounded_rect(
            sr(
                Rect::new(
                    body.x + 2,
                    body.y + 2,
                    inner_w,
                    body.height.saturating_sub(4),
                ),
                s,
            ),
            2.0 * sf,
            fill_c,
            None,
        );
    }
    // Terminal nub
    canvas.fill_rect(
        sr(
            Rect::new(
                body.right() + 1,
                body.y + body.height as i32 / 3,
                2,
                (body.height / 3).max(2),
            ),
            s,
        ),
        theme.resolved().colors.text.secondary,
    );
    if charging {
        let sz = body.height.saturating_sub(2).max(10);
        let bolt = Rect::new(
            body.x + (body.width as i32 - sz as i32) / 2,
            body.y + (body.height as i32 - sz as i32) / 2,
            sz,
            sz,
        );
        crate::icon_system::draw_glyph_cached(
            canvas,
            sr(bolt, s),
            crate::icon_system::IconName::PerformanceMode,
            crate::icon_system::IconVariant::Filled,
            dl_design::StatusPalette::WARNING,
            dl_design::StatusPalette::WARNING,
        );
    }
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ProgressBarComponent instead."
)]
pub fn draw_storage_bar(canvas: &mut Canvas, rect: Rect, used_frac: f32, theme: &KitTheme) {
    crate::feedback::draw_progress_bar(
        canvas,
        rect,
        used_frac,
        theme.resolved().colors.accent.primary,
        theme,
    );
}
