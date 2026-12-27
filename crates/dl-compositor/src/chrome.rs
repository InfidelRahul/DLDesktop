//! Shared CPU SDF rasterizer for contiguous `dl-shell` chrome spans.

use dl_core::Rect;
use dl_shell::{IconGlyph, SceneCommand};
use dl_ui::{Canvas, PixelFormat, ShellIcon};

pub(crate) struct RasterizedSpan {
    pub logical_pos: (i32, i32),
    pub logical_size: (i32, i32),
    pub canvas: Canvas,
}

fn cmd_rect(cmd: &SceneCommand) -> Option<Rect> {
    match cmd {
        SceneCommand::Wallpaper { rect, .. }
        | SceneCommand::Icon { rect, .. }
        | SceneCommand::RoundedRect { rect, .. }
        | SceneCommand::Text { rect, .. } => Some(*rect),
        SceneCommand::WindowSurfaceSlot { .. } => None,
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
                    col.a = col.a.saturating_mul(2) / 3;
                }
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                // Render shell labels 50% larger when they fit cleanly, for sharp readability on high-DPI phones.
                let preferred = (bs * 3 / 2).max(bs);
                let avail_w = if *centered { rw } else { rw.saturating_sub(8 * bs as u32) };
                let text_scale = if dl_ui::measure_text_width(text, preferred) as u32 <= avail_w
                    && (dl_ui::GLYPH_H * preferred) as u32 <= rh
                {
                    preferred
                } else {
                    bs
                };
                if *centered {
                    canvas.draw_text_centered_with_shadow(Rect::new(rx, ry, rw, rh), text, col, text_scale);
                } else {
                    let ty = ry + (rh.saturating_sub((dl_ui::GLYPH_H * text_scale) as u32) as i32) / 2;
                    canvas.draw_text_with_shadow(
                        rx + (4 * bs as i32),
                        ty,
                        text,
                        col,
                        text_scale,
                        Some(avail_w),
                    );
                }
            }
            SceneCommand::WindowSurfaceSlot { .. } => {}
        }
    }

    Some(RasterizedSpan {
        logical_pos: (min_x, min_y),
        logical_size: (lw as i32, lh as i32),
        canvas,
    })
}
