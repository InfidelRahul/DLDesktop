// SPDX-License-Identifier: MIT OR Apache-2.0
//! Feedback and progress indicators: progress bar, circular arc approximation,
//! inline message, alert banner, busy/transfer status, and connection pill.

use dl_core::{ColorRgba, Rect};
use dl_ui::{Canvas, FontAtlas, FontFace};

use crate::icons::Severity;
use crate::theme::KitTheme;
use crate::widgets::sr;

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ProgressBarComponent instead."
)]
pub fn draw_progress_bar(
    canvas: &mut Canvas,
    rect: Rect,
    fraction: f32,
    color: ColorRgba,
    theme: &KitTheme,
) {
    canvas.draw_progress_bar(
        sr(rect, theme.scale()),
        fraction.clamp(0.0, 1.0),
        theme.track_off(),
        color,
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::BannerComponent instead."
)]
pub fn draw_alert_banner(
    canvas: &mut Canvas,
    rect: Rect,
    severity: Severity,
    title: &str,
    body: &str,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let c = severity.color();
    canvas.fill_rounded_rect(
        sr(rect, s),
        10.0 * sf,
        ColorRgba::rgba(c.r, c.g, c.b, 38),
        Some(ColorRgba::rgba(c.r, c.g, c.b, 140)),
    );
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(Rect::new(rect.x + 12, rect.y + 12, 16, 16), s),
        severity.icon(),
        c,
    );
    canvas.draw_text_ttf(
        (rect.x + 36) * s,
        (rect.y + 10) * s,
        title,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        12.0 * sf,
        Some(rect.width.saturating_sub(48) * s as u32),
    );
    canvas.draw_text_ttf(
        (rect.x + 36) * s,
        (rect.y + 28) * s,
        body,
        theme.resolved().colors.text.secondary,
        FontFace::Sans,
        11.0 * sf,
        Some(rect.width.saturating_sub(48) * s as u32),
    );
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_inline_message(
    canvas: &mut Canvas,
    rect: Rect,
    severity: Severity,
    text: &str,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let c = severity.color();
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(
            Rect::new(rect.x, rect.y + (rect.height as i32 - 14) / 2, 14, 14),
            s,
        ),
        severity.icon(),
        c,
    );
    let sans = FontAtlas::for_face(FontFace::Sans);
    let ty = sans.centered_text_y(rect.y * s, rect.height * s as u32, 11.5 * sf);
    canvas.draw_text_ttf(
        (rect.x + 20) * s,
        ty,
        text,
        c,
        FontFace::Sans,
        11.5 * sf,
        Some(rect.width.saturating_sub(24) * s as u32),
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferProgress {
    pub label: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

impl TransferProgress {
    pub fn fraction(&self) -> f32 {
        if self.bytes_total == 0 {
            0.0
        } else {
            (self.bytes_done as f64 / self.bytes_total as f64).clamp(0.0, 1.0) as f32
        }
    }

    pub fn is_complete(&self) -> bool {
        self.bytes_total > 0 && self.bytes_done >= self.bytes_total
    }
}
