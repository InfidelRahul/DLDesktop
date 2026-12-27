//! Shared CPU SDF rasterizer for contiguous `dl-shell` chrome spans
//! using real pre-baked anti-aliased TrueType glyph atlases.

use dl_core::{ColorRgba, Rect};
use dl_shell::{IconGlyph, SceneCommand};
use dl_ui::{Canvas, FontAtlas, FontFace, PixelFormat, ShellIcon};

pub(crate) struct RasterizedSpan {
    pub logical_pos: (i32, i32),
    pub logical_size: (i32, i32),
    pub canvas: Canvas,
}

fn cmd_rect(cmd: &SceneCommand) -> Option<Rect> {
    match cmd {
        SceneCommand::Wallpaper { rect, .. }
        | SceneCommand::Icon { rect, .. }
        | SceneCommand::ClockWidget { rect, .. }
        | SceneCommand::RoundedRect { rect, .. }
        | SceneCommand::Text { rect, .. } => Some(*rect),
        SceneCommand::GlassBackdrop { .. } | SceneCommand::WindowSurfaceSlot { .. } => None,
    }
}

fn map_icon(g: IconGlyph) -> ShellIcon {
    match g {
        IconGlyph::Launcher => ShellIcon::Launcher,
        IconGlyph::Overview => ShellIcon::Overview,
        IconGlyph::Files => ShellIcon::Files,
        IconGlyph::Terminal => ShellIcon::Terminal,
        IconGlyph::Settings => ShellIcon::Settings,
        IconGlyph::Monitor => ShellIcon::Monitor,
        IconGlyph::AppBadge(ch) => ShellIcon::AppBadge(ch),
    }
}

pub(crate) fn rasterize_span_to_canvas(
    cmds: &[&SceneCommand],
    buf_scale: i32,
) -> Option<RasterizedSpan> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for cmd in cmds {
        if let Some(r) = cmd_rect(cmd) {
            if r.width == 0 || r.height == 0 {
                continue;
            }
            min_x = min_x.min(r.x);
            min_y = min_y.min(r.y);
            max_x = max_x.max(r.right());
            max_y = max_y.max(r.bottom());
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let lw = (max_x - min_x).max(1) as usize;
    let lh = (max_y - min_y).max(1) as usize;
    let bs = buf_scale.max(1) as usize;
    let mut canvas = Canvas::new(lw * bs, lh * bs, PixelFormat::RgbaPremul);

    for cmd in cmds {
        match cmd {
            SceneCommand::Wallpaper { rect, dark } => {
                canvas.draw_wallpaper(
                    Rect::new(
                        (rect.x - min_x) * bs as i32,
                        (rect.y - min_y) * bs as i32,
                        rect.width * bs as u32,
                        rect.height * bs as u32,
                    ),
                    *dark,
                );
            }
            SceneCommand::Icon { rect, glyph, color } => {
                canvas.draw_icon(
                    Rect::new(
                        (rect.x - min_x) * bs as i32,
                        (rect.y - min_y) * bs as i32,
                        rect.width * bs as u32,
                        rect.height * bs as u32,
                    ),
                    map_icon(*glyph),
                    *color,
                );
            }
            SceneCommand::ClockWidget { rect, time, date, dark } => {
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                let bg = if *dark {
                    ColorRgba::rgba(16, 22, 36, 132)
                } else {
                    ColorRgba::rgba(248, 250, 255, 148)
                };
                let border = if *dark {
                    ColorRgba::rgba(255, 255, 255, 58)
                } else {
                    ColorRgba::rgba(255, 255, 255, 185)
                };
                let fg = if *dark {
                    ColorRgba::rgb(250, 252, 255)
                } else {
                    ColorRgba::rgb(16, 22, 34)
                };
                let sub = if *dark {
                    ColorRgba::rgba(222, 230, 244, 235)
                } else {
                    ColorRgba::rgba(44, 54, 72, 230)
                };
                canvas.fill_rounded_rect(Rect::new(rx, ry, rw, rh), 18.0 * bs as f32, bg, Some(border));
                if date.is_empty() {
                    canvas.draw_text_ttf_centered(
                        Rect::new(rx, ry, rw, rh),
                        time,
                        fg,
                        FontFace::Clock,
                        (30.0 * bs as f32).min(rh as f32 * 0.62),
                        *dark,
                    );
                } else {
                    let top_h = (rh * 58) / 100;
                    canvas.draw_text_ttf_centered(
                        Rect::new(rx, ry + (3 * bs as i32), rw, top_h),
                        time,
                        fg,
                        FontFace::Clock,
                        (26.0 * bs as f32).min(top_h as f32 * 0.85),
                        *dark,
                    );
                    canvas.draw_text_ttf_centered(
                        Rect::new(rx, ry + top_h as i32 - (2 * bs as i32), rw, rh.saturating_sub(top_h)),
                        date,
                        sub,
                        FontFace::Sans,
                        12.0 * bs as f32,
                        *dark,
                    );
                }
            }
            SceneCommand::RoundedRect { rect, color, border, radius, .. } => {
                canvas.fill_rounded_rect(
                    Rect::new(
                        (rect.x - min_x) * bs as i32,
                        (rect.y - min_y) * bs as i32,
                        rect.width * bs as u32,
                        rect.height * bs as u32,
                    ),
                    (*radius as f32) * bs as f32,
                    *color,
                    *border,
                );
            }
            SceneCommand::Text { rect, text, color, centered, dimmed } => {
                let mut col = *color;
                if *dimmed {
                    col.a = col.a.saturating_mul(3) / 4;
                }
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                let face = if *centered { FontFace::SansBold } else { FontFace::Sans };
                let avail_w = if *centered {
                    rw.saturating_sub(2 * bs as u32)
                } else {
                    rw.saturating_sub(8 * bs as u32)
                };
                let mut px = (13.0 * bs as f32).min(rh as f32 * 0.65);
                let atlas = FontAtlas::for_face(face);
                let w = atlas.measure_width(text, px);
                if w > avail_w as f32 && w > 1.0 {
                    px = (px * (avail_w as f32 / w)).max(9.0 * bs as f32);
                }
                if *centered {
                    canvas.draw_text_ttf_centered(Rect::new(rx, ry, rw, rh), text, col, face, px, true);
                } else {
                    let th = (atlas.ascent as f32) * (px / atlas.pixel_h.max(1) as f32);
                    let ty = ry + ((rh as f32 - th * 1.15) * 0.5).round() as i32;
                    canvas.draw_text_ttf_shadow(
                        rx + (4 * bs as i32),
                        ty,
                        text,
                        col,
                        face,
                        px,
                        Some(avail_w),
                    );
                }
            }
            SceneCommand::GlassBackdrop { .. } | SceneCommand::WindowSurfaceSlot { .. } => {}
        }
    }

    Some(RasterizedSpan {
        logical_pos: (min_x, min_y),
        logical_size: (lw as i32, lh as i32),
        canvas,
    })
}
