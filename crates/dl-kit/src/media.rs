// SPDX-License-Identifier: MIT OR Apache-2.0
//! Media & content components: media controls, waveform, avatar/group, color
//! swatch, attachment chip, and drop target rendering.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::sr;

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ColorWellComponent instead."
)]
pub fn draw_color_swatch(
    canvas: &mut Canvas,
    rect: Rect,
    color: ColorRgba,
    selected: bool,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let r = (rect.width.min(rect.height) as f32 * 0.5) * sf;
    let border = if selected {
        Some(ColorRgba::rgb(255, 255, 255))
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(sr(rect, s), r, color, border);
    if selected {
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(
                Rect::new(
                    rect.x + (rect.width as i32 - 12) / 2,
                    rect.y + (rect.height as i32 - 12) / 2,
                    12,
                    12,
                ),
                s,
            ),
            BootstrapIcon::Check,
            dl_design::adaptive_ink(color),
        );
    }
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::AvatarComponent instead."
)]
pub fn draw_avatar(
    canvas: &mut Canvas,
    rect: Rect,
    initials: &str,
    bg: ColorRgba,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let r = (rect.width.min(rect.height) as f32 * 0.5) * sf;
    canvas.fill_rounded_rect(sr(rect, s), r, bg, Some(ColorRgba::rgba(255, 255, 255, 48)));
    let short: String = initials.chars().take(2).collect();
    canvas.draw_text_ttf_centered(
        sr(rect, s),
        &short,
        dl_design::adaptive_ink(bg),
        FontFace::SansBold,
        (rect.height as f32 * 0.42) * sf,
        false,
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SparklineComponent instead."
)]
pub fn draw_waveform(
    canvas: &mut Canvas,
    rect: Rect,
    samples: &[f32],
    color: ColorRgba,
    scale: i32,
) {
    if samples.is_empty() || rect.width < 8 {
        return;
    }
    let bar_w = (rect.width as usize / samples.len().max(1)).max(2) as i32;
    let mid_y = rect.y + rect.height as i32 / 2;
    for (i, &amp) in samples.iter().enumerate() {
        let h = ((rect.height as f32 * amp.clamp(0.05, 1.0)).round() as u32).max(2);
        let x = rect.x + i as i32 * bar_w;
        if x >= rect.right() {
            break;
        }
        canvas.fill_rounded_rect(
            sr(
                Rect::new(x, mid_y - (h / 2) as i32, (bar_w - 1).max(1) as u32, h),
                scale,
            ),
            scale as f32,
            color,
            None,
        );
    }
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_media_controls(
    canvas: &mut Canvas,
    rect: Rect,
    playing: bool,
    theme: &KitTheme,
) -> (Rect, Rect, Rect) {
    let bw = 36u32.min(rect.width / 3);
    let mid = rect.x + (rect.width as i32 - bw as i32) / 2;
    let prev = Rect::new(mid - bw as i32 - 8, rect.y, bw, rect.height);
    let play = Rect::new(mid, rect.y, bw, rect.height);
    let next = Rect::new(mid + bw as i32 + 8, rect.y, bw, rect.height);
    let s = theme.scale();
    let sf = s as f32;
    let items = [
        (prev, crate::icon_system::IconName::PreviousTrack, false),
        (
            play,
            if playing {
                crate::icon_system::IconName::Pause
            } else {
                crate::icon_system::IconName::Play
            },
            true,
        ),
        (next, crate::icon_system::IconName::NextTrack, false),
    ];
    for (r, icon, active) in items {
        let bg = if active {
            theme.resolved().colors.accent.primary
        } else {
            theme.control_bg()
        };
        let fg = if active {
            theme.resolved().colors.accent.foreground
        } else {
            theme.resolved().colors.text.primary
        };
        canvas.fill_rounded_rect(sr(r, s), 9.0 * sf, bg, Some(theme.divider()));
        let id = (r.width.min(r.height) * 54 / 100).clamp(12, 22);
        let ir = Rect::new(
            r.x + ((r.width.saturating_sub(id)) / 2) as i32,
            r.y + ((r.height.saturating_sub(id)) / 2) as i32,
            id,
            id,
        );
        crate::icon_system::draw_glyph_cached(
            canvas,
            sr(ir, s),
            icon,
            crate::icon_system::IconVariant::Filled,
            fg,
            fg,
        );
    }
    (prev, play, next)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentChip {
    pub name: String,
    pub size_label: String,
}
