//! Shared CPU SDF rasterizer for contiguous `dl-shell` chrome spans
//! using pre-baked Inter / Inter Display glyph atlases and Bootstrap Icons.

use dl_core::{ColorRgba, Rect};
use dl_shell::{IconGlyph, SceneCommand};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace, PixelFormat, ShellIcon};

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
        SceneCommand::ClockWidget { rect, .. } => {
            Some(Rect::new(rect.x - 8, rect.y - 6, rect.width + 16, rect.height + 16))
        }
        SceneCommand::GradientRect { rect, shadow_spread, shadow_offset_y, .. } => {
            let s = *shadow_spread as i32;
            let oy = *shadow_offset_y as i32;
            Some(Rect::new(
                rect.x - s,
                rect.y - s + oy.min(0),
                rect.width + (s * 2) as u32,
                rect.height + (s * 2 + oy.abs()) as u32,
            ))
        }
        SceneCommand::GlassBackdrop { .. } | SceneCommand::WindowSurfaceSlot { .. } => None,
    }
}

fn draw_scene_icon(canvas: &mut Canvas, rect: Rect, glyph: IconGlyph, color: ColorRgba) {
    let bi = match glyph {
        IconGlyph::Launcher => return canvas.draw_icon(rect, ShellIcon::Launcher, color),
        IconGlyph::Overview => return canvas.draw_icon(rect, ShellIcon::Overview, color),
        IconGlyph::Files => return canvas.draw_icon(rect, ShellIcon::Files, color),
        IconGlyph::Terminal => return canvas.draw_icon(rect, ShellIcon::Terminal, color),
        IconGlyph::Settings => return canvas.draw_icon(rect, ShellIcon::Settings, color),
        IconGlyph::Monitor => return canvas.draw_icon(rect, ShellIcon::Monitor, color),
        IconGlyph::AppBadge(ch) => return canvas.draw_icon(rect, ShellIcon::AppBadge(ch), color),
        IconGlyph::Wifi => BootstrapIcon::Wifi,
        IconGlyph::Bluetooth => BootstrapIcon::Bluetooth,
        IconGlyph::Volume => BootstrapIcon::VolumeUp,
        IconGlyph::Battery => BootstrapIcon::BatteryFull,
        IconGlyph::Bell => BootstrapIcon::Bell,
        IconGlyph::Sliders => BootstrapIcon::Sliders,
        IconGlyph::Moon => BootstrapIcon::MoonStars,
        IconGlyph::Sun => BootstrapIcon::Sun,
        IconGlyph::Lock => BootstrapIcon::Lock,
        IconGlyph::Eye => BootstrapIcon::Eye,
        IconGlyph::Palette => BootstrapIcon::Palette,
        IconGlyph::Power => BootstrapIcon::Power,
        IconGlyph::Search => BootstrapIcon::Search,
        IconGlyph::Close => BootstrapIcon::Close,
        IconGlyph::Dash => BootstrapIcon::Dash,
        IconGlyph::Plus => BootstrapIcon::Plus,
        IconGlyph::Layers => BootstrapIcon::Layers,
        IconGlyph::Display => BootstrapIcon::Display,
        IconGlyph::Phone => BootstrapIcon::Phone,
        IconGlyph::Globe => BootstrapIcon::Globe,
        IconGlyph::TextDoc => BootstrapIcon::FileText,
        IconGlyph::Image => BootstrapIcon::Image,
        IconGlyph::Music => BootstrapIcon::Music,
        IconGlyph::Video => BootstrapIcon::PlayBtn,
    };
    canvas.draw_bootstrap_icon(rect, bi, color);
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
            SceneCommand::Wallpaper { rect, dark, variant } => {
                canvas.draw_wallpaper_variant(
                    Rect::new(
                        (rect.x - min_x) * bs as i32,
                        (rect.y - min_y) * bs as i32,
                        rect.width * bs as u32,
                        rect.height * bs as u32,
                    ),
                    *dark,
                    *variant,
                );
            }
            SceneCommand::Icon { rect, glyph, color } => {
                draw_scene_icon(
                    &mut canvas,
                    Rect::new(
                        (rect.x - min_x) * bs as i32,
                        (rect.y - min_y) * bs as i32,
                        rect.width * bs as u32,
                        rect.height * bs as u32,
                    ),
                    *glyph,
                    *color,
                );
            }
            SceneCommand::ClockWidget { rect, time, date, dark } => {
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                let rad = (rh as f32) * 0.5;
                // Crystal-clear Liquid Glass pill over GlassSurface::ClockPill shader.
                let (top_c, bot_c, border, fg, sub) = if *dark {
                    (
                        ColorRgba::rgba(255, 255, 255, 16),
                        ColorRgba::rgba(200, 220, 255, 6),
                        ColorRgba::rgba(255, 255, 255, 128),
                        ColorRgba::rgb(252, 253, 255),
                        ColorRgba::rgba(230, 238, 252, 230),
                    )
                } else {
                    (
                        ColorRgba::rgba(255, 255, 255, 36),
                        ColorRgba::rgba(232, 240, 252, 16),
                        ColorRgba::rgba(255, 255, 255, 210),
                        ColorRgba::rgb(18, 24, 38),
                        ColorRgba::rgba(36, 44, 62, 232),
                    )
                };
                canvas.fill_rounded_rect_shadow(Rect::new(rx, ry, rw, rh), rad, 6.0 * bs as f32, 2 * bs as i32, 42);
                canvas.fill_rounded_rect_gradient(
                    Rect::new(rx, ry, rw, rh),
                    rad,
                    top_c,
                    bot_c,
                    Some(border),
                    Some(ColorRgba::rgba(255, 255, 255, if *dark { 108 } else { 220 })),
                );
                let px = (13.0 * bs as f32).min(rh as f32 * 0.42);
                if date.is_empty() {
                    canvas.draw_text_ttf_centered(Rect::new(rx, ry, rw, rh), time, fg, FontFace::SansBold, px, false);
                } else {
                    let bold = FontAtlas::for_face(FontFace::SansBold);
                    let sans = FontAtlas::for_face(FontFace::Sans);
                    let tw = bold.measure_width(time, px);
                    let dw = sans.measure_width(date, px);
                    let sep_gap = 18.0 * bs as f32;
                    let total_w = tw + sep_gap + dw;
                    let start_x = rx as f32 + (rw as f32 - total_w) * 0.5;
                    let ty_time = bold.centered_text_y(ry, rh, px);
                    let ty_date = sans.centered_text_y(ry, rh, px);
                    canvas.draw_text_ttf(start_x.round() as i32, ty_time, time, fg, FontFace::SansBold, px, None);
                    let dot_d = (3.0 * bs as f32).round().max(2.0) as u32;
                    let dot_x = (start_x + tw + sep_gap * 0.5 - dot_d as f32 * 0.5).round() as i32;
                    let dot_y = ry + ((rh.saturating_sub(dot_d)) / 2) as i32;
                    canvas.fill_rounded_rect(Rect::new(dot_x, dot_y, dot_d, dot_d), dot_d as f32 * 0.5, sub, None);
                    canvas.draw_text_ttf(
                        (start_x + tw + sep_gap).round() as i32,
                        ty_date,
                        date,
                        sub,
                        FontFace::Sans,
                        px,
                        None,
                    );
                }
            }
            SceneCommand::GradientRect {
                rect,
                top,
                bottom,
                border,
                top_highlight,
                radius,
                shadow_spread,
                shadow_offset_y,
                shadow_alpha,
            } => {
                let r = Rect::new(
                    (rect.x - min_x) * bs as i32,
                    (rect.y - min_y) * bs as i32,
                    rect.width * bs as u32,
                    rect.height * bs as u32,
                );
                let rad = (*radius as f32) * bs as f32;
                if *shadow_spread > 0 && *shadow_alpha > 0 {
                    canvas.fill_rounded_rect_shadow(
                        r,
                        rad,
                        (*shadow_spread as f32) * bs as f32,
                        (*shadow_offset_y as i32) * bs as i32,
                        *shadow_alpha,
                    );
                }
                canvas.fill_rounded_rect_gradient(r, rad, *top, *bottom, *border, *top_highlight);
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
                    let ty = atlas.centered_text_y(ry, rh, px);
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
