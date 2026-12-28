// SPDX-License-Identifier: MIT OR Apache-2.0
//! Touch-first reusable DLKit widgets with consistent focus, press, and accessibility states.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;

/// Minimum recommended touch hit target in logical pixels (Section 3 touch-first policy).
pub const RECOMMENDED_TOUCH_TARGET_PX: u32 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct WidgetState {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    pub disabled: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct HitEntry<A> {
    pub rect: Rect,
    pub action: A,
}

fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

pub fn draw_card(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale;
    let sf = s as f32;
    let dark = theme.mode == dl_core::ThemeMode::Dark;
    let top = if dark { ColorRgba::rgba(255, 255, 255, 16) } else { ColorRgba::rgba(255, 255, 255, 232) };
    let bot = if dark { ColorRgba::rgba(255, 255, 255, 10) } else { ColorRgba::rgba(248, 250, 255, 224) };
    let border = ColorRgba::rgba(
        if dark { 255 } else { 18 },
        if dark { 255 } else { 22 },
        if dark { 255 } else { 40 },
        (theme.surface_card.border_alpha * 255.0).round() as u8,
    );
    canvas.fill_rounded_rect_gradient(sr(rect, s), radius * sf, top, bot, Some(border), None);
}

pub fn draw_button(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    icon: Option<BootstrapIcon>,
    primary: bool,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale;
    let sf = s as f32;
    let bg = if state.disabled {
        theme.control_bg.with_alpha(theme.control_bg.a / 2)
    } else if primary {
        if state.pressed {
            theme.tokens.accent.scale_brightness(0.84)
        } else {
            theme.tokens.accent
        }
    } else if state.pressed || state.hovered {
        theme.control_hover
    } else {
        theme.control_bg
    };
    let border = if state.focused { Some(theme.tokens.accent) } else { Some(theme.divider) };
    canvas.fill_rounded_rect(sr(rect, s), 10.0 * sf, bg, border);
    let fg = if primary {
        theme.tokens.accent.on_color()
    } else if state.disabled {
        theme.tokens.text_tertiary
    } else {
        theme.tokens.text_primary
    };
    let face = if primary { FontFace::SansBold } else { FontFace::Sans };
    let atlas = FontAtlas::for_face(face);
    let px = 12.5 * sf;
    if let Some(ic) = icon {
        let icon_d = 14u32;
        let ix = rect.x + 12;
        let iy = rect.y + ((rect.height.saturating_sub(icon_d)) / 2) as i32;
        canvas.draw_bootstrap_icon(sr(Rect::new(ix, iy, icon_d, icon_d), s), ic, fg);
        let ty = atlas.centered_text_y(rect.y * s, rect.height * s as u32, px);
        canvas.draw_text_ttf(
            (ix + icon_d as i32 + 7) * s,
            ty,
            label,
            fg,
            face,
            px,
            Some(rect.width.saturating_sub(icon_d + 28) * s as u32),
        );
    } else {
        canvas.draw_text_ttf_centered(sr(rect, s), label, fg, face, px, false);
    }
}

pub fn draw_switch(canvas: &mut Canvas, rect: Rect, on: bool, theme: &KitTheme) {
    canvas.draw_toggle_switch(sr(rect, theme.scale), on, theme.tokens.accent, theme.track_off);
}

pub fn draw_slider(canvas: &mut Canvas, track_area: Rect, frac: f32, theme: &KitTheme) {
    let s = theme.scale;
    let sf = s as f32;
    let th = 4u32;
    let ty = track_area.y + ((track_area.height.saturating_sub(th)) / 2) as i32;
    let track = Rect::new(track_area.x, ty, track_area.width, th);
    canvas.fill_rounded_rect(sr(track, s), 2.0 * sf, theme.track_off, None);
    let fw = ((track_area.width as f32) * frac.clamp(0.0, 1.0)).round() as u32;
    if fw > 0 {
        canvas.fill_rounded_rect(sr(Rect::new(track.x, track.y, fw, th), s), 2.0 * sf, theme.tokens.accent, None);
    }
    let kd = 16u32;
    let kx = (track.x + fw as i32 - (kd / 2) as i32).clamp(track.x - 2, track.right() - kd as i32 + 2);
    let ky = track_area.y + ((track_area.height.saturating_sub(kd)) / 2) as i32;
    let knob = Rect::new(kx, ky, kd, kd);
    canvas.fill_rounded_rect_shadow(sr(knob, s), kd as f32 * 0.5 * sf, 4.0 * sf, s, 88);
    canvas.fill_rounded_rect(sr(knob, s), kd as f32 * 0.5 * sf, ColorRgba::rgb(255, 255, 255), Some(ColorRgba::rgba(0, 0, 0, 32)));
}

pub fn draw_badge(canvas: &mut Canvas, rect: Rect, icon: BootstrapIcon, color: ColorRgba, theme: &KitTheme) {
    let s = theme.scale;
    let sf = s as f32;
    canvas.fill_rounded_rect(sr(rect, s), 7.0 * sf, color, None);
    let id = (rect.width.min(rect.height) * 58 / 100).max(12);
    let ix = rect.x + ((rect.width.saturating_sub(id)) / 2) as i32;
    let iy = rect.y + ((rect.height.saturating_sub(id)) / 2) as i32;
    canvas.draw_bootstrap_icon(sr(Rect::new(ix, iy, id, id), s), icon, color.on_color());
}

pub fn draw_list_row(
    canvas: &mut Canvas,
    rect: Rect,
    key: &str,
    value: &str,
    theme: &KitTheme,
) {
    let s = theme.scale;
    let sf = s as f32;
    draw_card(canvas, rect, 10.0, theme);
    let bold = FontAtlas::for_face(FontFace::SansBold);
    let sans = FontAtlas::for_face(FontFace::Sans);
    let ky = bold.centered_text_y(rect.y * s, rect.height * s as u32, 12.0 * sf);
    let vy = sans.centered_text_y(rect.y * s, rect.height * s as u32, 12.0 * sf);
    let key_w = (rect.width * 34 / 100).clamp(88, 160);
    canvas.draw_text_ttf(
        (rect.x + 14) * s,
        ky,
        key,
        theme.tokens.text_secondary,
        FontFace::SansBold,
        12.0 * sf,
        Some(key_w * s as u32),
    );
    canvas.draw_text_ttf(
        (rect.x + 14 + key_w as i32 + 12) * s,
        vy,
        value,
        theme.tokens.text_primary,
        FontFace::Sans,
        12.0 * sf,
        Some(rect.width.saturating_sub(key_w + 38) * s as u32),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::a11y::{A11yNode, A11yRole};
    use crate::layout::{column_rects, grid_rects, row_rects, InsetsPx};
    use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, ThemeMode};
    use dl_ui::PixelFormat;

    #[test]
    fn layout_primitives_and_widgets_render_without_overflow() {
        let area = InsetsPx::all(12).apply(Rect::new(0, 0, 424, 324));
        assert_eq!(area, Rect::new(12, 12, 400, 300));
        let cols = row_rects(area, 2, 10);
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].width, 195);
        assert_eq!(cols[1].x, 217);
        let stacked = column_rects(area, &[48, 48], 8);
        assert_eq!(stacked[1].y, stacked[0].bottom() + 8);
        let grid = grid_rects(area, 2, 60, 8, 4);
        assert_eq!(grid.len(), 4);
        assert_eq!(grid[2].y, grid[0].bottom() + 8);

        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        let mut canvas = Canvas::new(424, 324, PixelFormat::Argb8888);
        draw_card(&mut canvas, stacked[0], 10.0, &theme);
        draw_button(&mut canvas, Rect::new(20, 20, 120, 40), "Open", Some(BootstrapIcon::Folder), true, WidgetState::default(), &theme);
        draw_list_row(&mut canvas, Rect::new(20, 80, 360, 44), "Version", "0.2.0", &theme);
        draw_slider(&mut canvas, Rect::new(20, 140, 200, 24), 0.65, &theme);
        draw_switch(&mut canvas, Rect::new(240, 140, 40, 22), true, &theme);
        draw_badge(&mut canvas, Rect::new(300, 140, 28, 28), BootstrapIcon::Cpu, theme.tokens.accent, &theme);
        let non_zero = canvas.as_bytes().chunks_exact(4).filter(|p| p[0] | p[1] | p[2] | p[3] != 0).count();
        assert!(non_zero > 2000);

        let a11y = A11yNode::switch(1, "Blur", Rect::new(240, 140, 40, 22), true);
        assert_eq!(a11y.role, A11yRole::Switch);
        assert_eq!(a11y.checked, Some(true));
    }
}
