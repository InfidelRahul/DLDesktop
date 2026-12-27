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
        IconGlyph::BatteryCharging => BootstrapIcon::BatteryCharging,
        IconGlyph::Brightness => BootstrapIcon::BrightnessHigh,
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
        IconGlyph::Check => BootstrapIcon::Check,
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
            SceneCommand::ClockWidget { rect, time, date, dark: _ } => {
                // §7: always-dark frosted glass card (r=18, rgba(20,22,36,0.34), white 18% border).
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                let rad = 18.0 * bs as f32;
                let top_c = ColorRgba::rgba(255, 255, 255, 18);
                let bot_c = ColorRgba::rgba(10, 12, 20, 46);
                let border = ColorRgba::rgba(255, 255, 255, 68);
                let fg = ColorRgba::rgb(255, 255, 255);
                let sub = ColorRgba::rgba(255, 255, 255, 235);
                canvas.fill_rounded_rect_shadow(Rect::new(rx, ry, rw, rh), rad, 8.0 * bs as f32, 3 * bs as i32, 54);
                canvas.fill_rounded_rect_gradient(
                    Rect::new(rx, ry, rw, rh),
                    rad,
                    top_c,
                    bot_c,
                    Some(border),
                    Some(ColorRgba::rgba(255, 255, 255, 42)),
                );
                let is_large = rect.height >= 72;
                let time_px = (if is_large { 34.0 } else { 22.0 }) * bs as f32;
                let date_px = (if is_large { 13.0 } else { 10.5 }) * bs as f32;
                if date.is_empty() {
                    canvas.draw_text_ttf_centered(Rect::new(rx, ry, rw, rh), time, fg, FontFace::Clock, time_px, true);
                } else {
                    let clock_atlas = FontAtlas::for_face(FontFace::Clock);
                    let date_atlas = FontAtlas::for_face(FontFace::SansBold);
                    let gap = (if is_large { 4.0 } else { 2.0 }) * bs as f32;
                    let total_h = time_px + gap + date_px;
                    let start_y = ry as f32 + (rh as f32 - total_h) * 0.5;
                    let time_rect = Rect::new(rx, start_y.round() as i32, rw, time_px.round() as u32);
                    let date_rect = Rect::new(
                        rx,
                        (start_y + time_px + gap).round() as i32,
                        rw,
                        (date_px + 4.0 * bs as f32).round() as u32,
                    );
                    let pad_x = (if is_large { 18.0 } else { 12.0 }) * bs as f32;
                    let tw = clock_atlas.measure_width(time, time_px);
                    let dw = date_atlas.measure_width(date, date_px);
                    let max_w = (rw as f32 - pad_x * 2.0).max(16.0);
                    let eff_t = if tw > max_w { time_px * (max_w / tw) } else { time_px };
                    let eff_d = if dw > max_w { date_px * (max_w / dw) } else { date_px };
                    canvas.draw_text_ttf_centered(time_rect, time, fg, FontFace::Clock, eff_t, true);
                    canvas.draw_text_ttf_centered(date_rect, date, sub, FontFace::SansBold, eff_d, true);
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
            SceneCommand::Text { rect, text, color, centered, bold, dimmed } => {
                let mut col = *color;
                if *dimmed {
                    col.a = col.a.saturating_mul(3) / 4;
                }
                let rx = (rect.x - min_x) * bs as i32;
                let ry = (rect.y - min_y) * bs as i32;
                let rw = rect.width * bs as u32;
                let rh = rect.height * bs as u32;
                let face = if *bold { FontFace::SansBold } else { FontFace::Sans };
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
