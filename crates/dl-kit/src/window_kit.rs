// SPDX-License-Identifier: MIT OR Apache-2.0
//! Window-management UI primitives using original Horizon Glass rounded-square
//! pill controls (never circular traffic lights).

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::sr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapZone {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    Maximize,
}

impl SnapZone {
    pub fn rect_in(self, work_area: Rect) -> Rect {
        let hw = work_area.width / 2;
        let hh = work_area.height / 2;
        match self {
            Self::LeftHalf => Rect::new(work_area.x, work_area.y, hw, work_area.height),
            Self::RightHalf => Rect::new(
                work_area.x + hw as i32,
                work_area.y,
                work_area.width - hw,
                work_area.height,
            ),
            Self::TopHalf => Rect::new(work_area.x, work_area.y, work_area.width, hh),
            Self::BottomHalf => Rect::new(
                work_area.x,
                work_area.y + hh as i32,
                work_area.width,
                work_area.height - hh,
            ),
            Self::Maximize => work_area,
        }
    }
}

/// Draws the original Horizon Glass rounded-square pill window controls
/// (`Close`, `Dash`/minimize, `Plus`/zoom). Returns `(close_rect, min_rect, max_rect)`.
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::TitleBarComponent instead."
)]
pub fn draw_window_pill_controls(
    canvas: &mut Canvas,
    origin: (i32, i32),
    focused: bool,
    theme: &KitTheme,
) -> (Rect, Rect, Rect) {
    let s = theme.scale();
    let sf = s as f32;
    let w = 22u32;
    let h = 18u32;
    let gap = 6i32;
    let defs = [
        (
            BootstrapIcon::Close,
            if focused {
                dl_design::StatusPalette::ERROR.with_alpha(220)
            } else {
                theme.control_bg()
            },
        ),
        (
            BootstrapIcon::Dash,
            if focused {
                ColorRgba::rgba(255, 255, 255, 36)
            } else {
                theme.control_bg()
            },
        ),
        (
            BootstrapIcon::Plus,
            if focused {
                ColorRgba::rgba(255, 255, 255, 36)
            } else {
                theme.control_bg()
            },
        ),
    ];
    let mut rects = [Rect::new(0, 0, 0, 0); 3];
    for (i, (icon, bg)) in defs.into_iter().enumerate() {
        let r = Rect::new(origin.0 + i as i32 * (w as i32 + gap), origin.1, w, h);
        canvas.fill_rounded_rect(sr(r, s), 6.0 * sf, bg, Some(theme.divider()));
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(r.x + 5, r.y + 3, 12, 12), s),
            icon,
            if i == 0 && focused {
                theme.resolved().colors.status.on_error
            } else {
                theme.resolved().colors.text.primary
            },
        );
        rects[i] = r;
    }
    (rects[0], rects[1], rects[2])
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::glass::DockSurface instead."
)]
pub fn draw_dock_capsule(canvas: &mut Canvas, rect: Rect, theme: &KitTheme) {
    crate::surfaces::draw_panel(canvas, rect, 22.0, theme);
}

#[deprecated(
    since = "0.2.0",
    note = "Use compositor/shell snap preview rendering instead."
)]
pub fn draw_snap_preview(canvas: &mut Canvas, zone_rect: Rect, theme: &KitTheme) {
    let ac = theme.resolved().colors.accent.primary;
    canvas.fill_rounded_rect(
        sr(zone_rect, theme.scale()),
        12.0 * theme.scale() as f32,
        ColorRgba::rgba(ac.r, ac.g, ac.b, 56),
        Some(ac),
    );
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::TitleBarComponent instead."
)]
pub fn draw_titlebar(
    canvas: &mut Canvas,
    rect: Rect,
    title: &str,
    focused: bool,
    theme: &KitTheme,
) -> (Rect, Rect, Rect) {
    let s = theme.scale();
    let sf = s as f32;
    let controls = draw_window_pill_controls(
        canvas,
        (rect.x + 12, rect.y + (rect.height as i32 - 18) / 2),
        focused,
        theme,
    );
    canvas.draw_text_ttf_centered(
        sr(
            Rect::new(
                rect.x + 96,
                rect.y,
                rect.width.saturating_sub(192),
                rect.height,
            ),
            s,
        ),
        title,
        if focused {
            theme.resolved().colors.text.primary
        } else {
            theme.resolved().colors.text.secondary
        },
        FontFace::SansBold,
        13.0 * sf,
        false,
    );
    canvas.fill_rect(
        sr(Rect::new(rect.x, rect.bottom() - 1, rect.width, 1), s),
        theme.divider(),
    );
    controls
}
