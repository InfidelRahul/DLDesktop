//! Pure-Rust premultiplied RGBA / Wayland ARGB8888 software pixel canvas.
//!
//! Renders anti-aliased rounded rectangles (SDF), borders, crisp scaled ASCII
//! text, and progress bars without requiring GPU shaders or external font libs.

use dl_core::{ColorRgba, Rect};

use crate::font_atlas::{FontAtlas, FontFace};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellIcon {
    Launcher,
    Overview,
    Files,
    Terminal,
    Settings,
    Monitor,
    AppBadge(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// `[R, G, B, A]` premultiplied (matches DRM `Fourcc::Abgr8888` on LE).
    RgbaPremul,
    /// `[B, G, R, A]` premultiplied (matches Wayland `wl_shm::Format::Argb8888` on LE).
    Argb8888,
}

#[derive(Clone, Debug)]
pub struct Canvas {
    width: usize,
    height: usize,
    format: PixelFormat,
    pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: usize, height: usize, format: PixelFormat) -> Self {
        let len = width.saturating_mul(height).saturating_mul(4);
        Self {
            width,
            height,
            format,
            pixels: vec![0; len],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn stride(&self) -> usize {
        self.width * 4
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    pub fn clear(&mut self, color: ColorRgba) {
        let px = encode_premul(color, self.format, 1.0);
        #[allow(clippy::chunks_exact_to_as_chunks)]
        for chunk in self.pixels.chunks_exact_mut(4) {
            chunk.copy_from_slice(&px);
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: ColorRgba, coverage: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || coverage <= 0.0 {
            return;
        }
        let cov = coverage.min(1.0);
        let src_a = (color.a as f32 / 255.0) * cov;
        if src_a <= 0.001 {
            return;
        }
        let inv_a = 1.0 - src_a;
        let idx = (y as usize * self.width + x as usize) * 4;
        let dst = &mut self.pixels[idx..idx + 4];
        let src = encode_premul(color, self.format, cov);
        dst[0] = (src[0] as f32 + dst[0] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
        dst[1] = (src[1] as f32 + dst[1] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
        dst[2] = (src[2] as f32 + dst[2] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
        dst[3] = (src[3] as f32 + dst[3] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
    }

    pub fn fill_rect(&mut self, rect: Rect, color: ColorRgba) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 || color.a == 0 {
            return;
        }
        if color.a == 255 {
            let px = encode_premul(color, self.format, 1.0);
            for py in y0..y1 {
                let start = (py as usize * self.width + x0 as usize) * 4;
                let end = start + (x1 - x0) as usize * 4;
                #[allow(clippy::chunks_exact_to_as_chunks)]
                for chunk in self.pixels[start..end].chunks_exact_mut(4) {
                    chunk.copy_from_slice(&px);
                }
            }
            return;
        }
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px, py, color, 1.0);
            }
        }
    }

    /// Anti-aliased SDF rounded rectangle with optional 1px border ring.
    /// Fast-paths solid interior strips to avoid per-pixel `sqrt()` outside corners.
    pub fn fill_rounded_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: ColorRgba,
        border: Option<ColorRgba>,
    ) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let r = radius.max(0.0).min((rect.width.min(rect.height) as f32) * 0.5);
        if r <= 0.5 && border.is_none() {
            self.fill_rect(rect, fill);
            return;
        }
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let has_border = border.is_some_and(|b| b.a > 0);
        let margin = if has_border { r.ceil() as i32 + 2 } else { r.ceil() as i32 };
        let half_w = rect.width as f32 * 0.5;
        let half_h = rect.height as f32 * 0.5;
        let cx = rect.x as f32 + half_w;
        let cy = rect.y as f32 + half_h;

        // Interior fast path: skip SDF completely inside the safe central box.
        let iy0 = (rect.y + margin).max(y0);
        let iy1 = (rect.bottom() - margin).min(y1);
        let ix0 = (rect.x + margin).max(x0);
        let ix1 = (rect.right() - margin).min(x1);
        let use_fast = fill.a > 0 && ix0 < ix1 && iy0 < iy1;
        if use_fast {
            self.fill_rect(Rect::new(ix0, iy0, (ix1 - ix0) as u32, (iy1 - iy0) as u32), fill);
        }

        for py in y0..y1 {
            let in_y_mid = use_fast && py >= iy0 && py < iy1;
            let dy = (py as f32 + 0.5 - cy).abs() - (half_h - r);
            let mut px = x0;
            while px < x1 {
                if in_y_mid && px == ix0 {
                    px = ix1;
                    continue;
                }
                let dx = (px as f32 + 0.5 - cx).abs() - (half_w - r);
                let ox = dx.max(0.0);
                let oy = dy.max(0.0);
                let dist = (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r;
                let outer_cov = (0.5 - dist).clamp(0.0, 1.0);
                if outer_cov > 0.001 {
                    if fill.a > 0 {
                        self.blend_pixel(px, py, fill, outer_cov);
                    }
                    if let Some(bc) = border {
                        if bc.a > 0 && dist > -1.5 {
                            let inner_cov = (1.5 + dist).clamp(0.0, 1.0);
                            let ring_cov = outer_cov.min(inner_cov);
                            if ring_cov > 0.001 {
                                self.blend_pixel(px, py, bc, ring_cov);
                            }
                        }
                    }
                }
                px += 1;
            }
        }
    }

    /// Draws single-line clipped text using the pre-baked anti-aliased TrueType atlas.
    /// `scale` maps cleanly to target glyph height (`~11 * scale` px) for drop-in compatibility.
    pub fn draw_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: ColorRgba,
        scale: usize,
        max_width: Option<u32>,
    ) {
        let target_px = (12.0 * scale.max(1) as f32).clamp(10.0, 72.0);
        self.draw_text_ttf(x, y, text, color, FontFace::Sans, target_px, max_width);
    }

    pub fn draw_text_ttf(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: ColorRgba,
        face: FontFace,
        target_px: f32,
        max_width: Option<u32>,
    ) {
        let atlas = FontAtlas::for_face(face);
        let ratio = target_px.max(6.0) / atlas.pixel_h.max(1) as f32;
        let baseline_y = y as f32 + (atlas.ascent as f32) * ratio;
        let limit_x = max_width.map(|mw| x as f32 + mw as f32);
        let mut pen_x = x as f32;

        for ch in text.chars() {
            let Some((m, data)) = atlas.glyph(ch) else {
                continue;
            };
            let adv = (m.adv as f32) * ratio;
            if let Some(lim) = limit_x {
                if pen_x + (m.w as f32) * ratio > lim + 1.0 && ch != ' ' {
                    break;
                }
            }
            if m.w > 0 && m.h > 0 {
                let gx0 = pen_x + (m.left as f32) * ratio;
                let gy0 = baseline_y - (m.top as f32) * ratio;
                let gw = (m.w as f32) * ratio;
                let gh = (m.h as f32) * ratio;
                let ix0 = gx0.floor() as i32;
                let iy0 = gy0.floor() as i32;
                let ix1 = (gx0 + gw).ceil() as i32;
                let iy1 = (gy0 + gh).ceil() as i32;
                let inv_ratio = 1.0 / ratio;
                for py in iy0..iy1 {
                    let fy = (py as f32 + 0.5 - gy0) * inv_ratio - 0.5;
                    for px in ix0..ix1 {
                        let fx = (px as f32 + 0.5 - gx0) * inv_ratio - 0.5;
                        let cov = FontAtlas::sample_alpha(m.w, m.h, data, fx, fy);
                        if cov > 0.01 {
                            self.blend_pixel(px, py, color, cov);
                        }
                    }
                }
            }
            pen_x += adv;
        }
    }

    pub fn draw_text_ttf_shadow(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: ColorRgba,
        face: FontFace,
        target_px: f32,
        max_width: Option<u32>,
    ) {
        let off = (target_px / 18.0).round().max(1.0) as i32;
        self.draw_text_ttf(
            x + off,
            y + off,
            text,
            ColorRgba::rgba(0, 0, 0, color.a.saturating_mul(165) / 255),
            face,
            target_px,
            max_width,
        );
        self.draw_text_ttf(x, y, text, color, face, target_px, max_width);
    }

    pub fn draw_text_ttf_centered(
        &mut self,
        rect: Rect,
        text: &str,
        color: ColorRgba,
        face: FontFace,
        target_px: f32,
        shadow: bool,
    ) {
        let atlas = FontAtlas::for_face(face);
        let tw = atlas.measure_width(text, target_px);
        let th = (atlas.ascent as f32) * (target_px / atlas.pixel_h.max(1) as f32);
        let tx = rect.x + ((rect.width as f32 - tw) * 0.5).round() as i32;
        // Visually center cap-height inside rect.
        let ty = rect.y + ((rect.height as f32 - th * 1.15) * 0.5).round() as i32;
        if shadow {
            self.draw_text_ttf_shadow(tx, ty, text, color, face, target_px, Some(rect.width));
        } else {
            self.draw_text_ttf(tx, ty, text, color, face, target_px, Some(rect.width));
        }
    }

    pub fn draw_text_with_shadow(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: ColorRgba,
        scale: usize,
        max_width: Option<u32>,
    ) {
        let target_px = (12.0 * scale.max(1) as f32).clamp(10.0, 72.0);
        self.draw_text_ttf_shadow(x, y, text, color, FontFace::Sans, target_px, max_width);
    }

    pub fn draw_text_centered(&mut self, rect: Rect, text: &str, color: ColorRgba, scale: usize) {
        let target_px = (12.0 * scale.max(1) as f32).clamp(10.0, 72.0);
        self.draw_text_ttf_centered(rect, text, color, FontFace::Sans, target_px, false);
    }

    pub fn draw_text_centered_with_shadow(
        &mut self,
        rect: Rect,
        text: &str,
        color: ColorRgba,
        scale: usize,
    ) {
        let target_px = (12.0 * scale.max(1) as f32).clamp(10.0, 72.0);
        self.draw_text_ttf_centered(rect, text, color, FontFace::SansBold, target_px, true);
    }

    /// Blits an RGBA8 wallpaper image using aspect-fill center-crop so any photo stays sharp
    /// and never stretches across portrait or landscape displays.
    pub fn blit_image_cover(&mut self, rect: Rect, src_w: usize, src_h: usize, src_rgba: &[u8]) {
        if src_w == 0 || src_h == 0 || src_rgba.len() < src_w * src_h * 4 {
            return;
        }
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let dw = (x1 - x0) as f32;
        let dh = (y1 - y0) as f32;
        let dst_aspect = dw / dh;
        let src_aspect = src_w as f32 / src_h as f32;
        let (crop_w, crop_h, off_x, off_y) = if src_aspect > dst_aspect {
            let cw = src_h as f32 * dst_aspect;
            (cw, src_h as f32, (src_w as f32 - cw) * 0.5, 0.0)
        } else {
            let ch = src_w as f32 / dst_aspect;
            (src_w as f32, ch, 0.0, (src_h as f32 - ch) * 0.5)
        };
        for py in y0..y1 {
            let sy = (off_y + ((py - y0) as f32 + 0.5) / dh * crop_h).clamp(0.0, (src_h - 1) as f32) as usize;
            for px in x0..x1 {
                let sx = (off_x + ((px - x0) as f32 + 0.5) / dw * crop_w).clamp(0.0, (src_w - 1) as f32) as usize;
                let si = (sy * src_w + sx) * 4;
                let di = (py as usize * self.width + px as usize) * 4;
                let (r, g, b, a) = (src_rgba[si], src_rgba[si + 1], src_rgba[si + 2], src_rgba[si + 3]);
                let dst = &mut self.pixels[di..di + 4];
                match self.format {
                    PixelFormat::RgbaPremul => dst.copy_from_slice(&[r, g, b, a]),
                    PixelFormat::Argb8888 => dst.copy_from_slice(&[b, g, r, a]),
                }
            }
        }
    }

    pub fn draw_progress_bar(&mut self, rect: Rect, frac: f32, track: ColorRgba, fill: ColorRgba) {
        let r = rect.height as f32 * 0.5;
        self.fill_rounded_rect(rect, r, track, None);
        let fw = ((rect.width as f32) * frac.clamp(0.0, 1.0)).round() as u32;
        if fw > 0 {
            self.fill_rounded_rect(Rect::new(rect.x, rect.y, fw, rect.height), r, fill, None);
        }
    }

    /// Draws an original atmospheric Golden Gate-inspired coastal twilight or daylight wallpaper
    /// with smooth vertical gradient, horizon sun/glow, and layered coastal ridge silhouettes.
    pub fn draw_wallpaper(&mut self, rect: Rect, dark: bool) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let w = (x1 - x0).max(1) as f32;
        let h = (y1 - y0).max(1) as f32;
        let glow_cx = 0.62f32;
        let glow_cy = 0.60f32;

        for py in y0..y1 {
            let v = (py - y0) as f32 / h;
            let (br, bg, bb) = if dark {
                sky_gradient_dark(v)
            } else {
                sky_gradient_light(v)
            };
            for px in x0..x1 {
                let u = (px - x0) as f32 / w;
                let mut r = br;
                let mut g = bg;
                let mut b = bb;

                // Soft horizon glow orb.
                let dx = (u - glow_cx) * 1.15;
                let dy = (v - glow_cy) * (h / w).max(0.75) * 0.72;
                let d2 = dx * dx + dy * dy;
                let halo = (-d2 * 5.2).exp();
                let core = (-d2 * 24.0).exp();
                if dark {
                    r += halo * 96.0 + core * 115.0;
                    g += halo * 46.0 + core * 88.0;
                    b += halo * 52.0 + core * 54.0;
                } else {
                    r += halo * 48.0 + core * 60.0;
                    g += halo * 38.0 + core * 48.0;
                    b += halo * 16.0 + core * 28.0;
                }

                // Subtle layered coastal ridges for spatial depth.
                let r1 = 0.66 - 0.055 * (u * 5.1 + 0.4).sin() - 0.025 * (u * 11.3).cos();
                let r2 = 0.76 - 0.045 * (u * 4.2 + 2.2).sin() - 0.020 * (u * 9.7 + 1.1).cos();
                let r3 = 0.87 - 0.032 * (u * 3.4 + 4.0).sin() - 0.015 * (u * 8.1 + 0.5).cos();
                if v > r1 {
                    let t = ((v - r1) * 14.0).clamp(0.0, 1.0);
                    let (cr, cg, cb) = if dark { (28.0, 34.0, 58.0) } else { (112.0, 148.0, 192.0) };
                    r = lerp(r, cr, t * 0.78);
                    g = lerp(g, cg, t * 0.78);
                    b = lerp(b, cb, t * 0.78);
                }
                if v > r2 {
                    let t = ((v - r2) * 16.0).clamp(0.0, 1.0);
                    let (cr, cg, cb) = if dark { (17.0, 24.0, 44.0) } else { (78.0, 114.0, 160.0) };
                    r = lerp(r, cr, t * 0.88);
                    g = lerp(g, cg, t * 0.88);
                    b = lerp(b, cb, t * 0.88);
                }
                if v > r3 {
                    let t = ((v - r3) * 18.0).clamp(0.0, 1.0);
                    let (cr, cg, cb) = if dark { (10.0, 15.0, 29.0) } else { (52.0, 82.0, 126.0) };
                    r = lerp(r, cr, t * 0.94);
                    g = lerp(g, cg, t * 0.94);
                    b = lerp(b, cb, t * 0.94);
                }

                // Micro-dither to prevent 8-bit gradient banding.
                let dither = (((px * 73 + py * 151) & 15) as f32 / 15.0 - 0.5) * 1.4;
                let idx = (py as usize * self.width + px as usize) * 4;
                let px_out = [
                    (r + dither).round().clamp(0.0, 255.0) as u8,
                    (g + dither).round().clamp(0.0, 255.0) as u8,
                    (b + dither).round().clamp(0.0, 255.0) as u8,
                    255,
                ];
                let dst = &mut self.pixels[idx..idx + 4];
                match self.format {
                    PixelFormat::RgbaPremul => dst.copy_from_slice(&px_out),
                    PixelFormat::Argb8888 => dst.copy_from_slice(&[px_out[2], px_out[1], px_out[0], 255]),
                }
            }
        }
    }

    /// Draws a crisp original glossy vector-style geometric shell icon inside `rect`.
    pub fn draw_icon(&mut self, rect: Rect, icon: ShellIcon, fg: ColorRgba) {
        let s = rect.width.min(rect.height).max(8) as f32;
        let x0 = rect.x as f32 + (rect.width as f32 - s) * 0.5;
        let y0 = rect.y as f32 + (rect.height as f32 - s) * 0.5;
        let px = |f: f32| (x0 + s * f).round() as i32;
        let py = |f: f32| (y0 + s * f).round() as i32;
        let sz = |f: f32| (s * f).round().max(1.0) as u32;

        match icon {
            ShellIcon::Launcher => {
                // 3x3 glossy rounded app-grid tiles.
                let dot = sz(0.18);
                let rad = dot as f32 * 0.36;
                let shadow = ColorRgba::rgba(0, 0, 0, 64);
                for row in 0..3 {
                    for col in 0..3 {
                        let fx = 0.16 + col as f32 * 0.25;
                        let fy = 0.16 + row as f32 * 0.25;
                        self.fill_rounded_rect(Rect::new(px(fx), py(fy) + 1, dot, dot), rad, shadow, None);
                        self.fill_rounded_rect(Rect::new(px(fx), py(fy), dot, dot), rad, fg, None);
                    }
                }
            }
            ShellIcon::Overview => {
                // Two layered frosted floating window cards with top sheen.
                let back = Rect::new(px(0.14), py(0.18), sz(0.50), sz(0.40));
                let front = Rect::new(px(0.34), py(0.40), sz(0.52), sz(0.42));
                self.fill_rounded_rect(
                    back,
                    s * 0.09,
                    ColorRgba::rgba(fg.r, fg.g, fg.b, 52),
                    Some(ColorRgba::rgba(fg.r, fg.g, fg.b, 175)),
                );
                self.fill_rounded_rect(
                    front,
                    s * 0.09,
                    ColorRgba::rgba(fg.r, fg.g, fg.b, 145),
                    Some(fg),
                );
                self.fill_rounded_rect(
                    Rect::new(px(0.40), py(0.46), sz(0.40), sz(0.07)),
                    s * 0.03,
                    ColorRgba::rgba(255, 255, 255, 190),
                    None,
                );
            }
            ShellIcon::Files => {
                // Glossy layered folder with recessed shadow, crisp tab, and inner top highlight.
                let tab = Rect::new(px(0.12), py(0.22), sz(0.34), sz(0.20));
                let back = Rect::new(px(0.12), py(0.30), sz(0.76), sz(0.48));
                let front = Rect::new(px(0.12), py(0.38), sz(0.76), sz(0.42));
                let darker = ColorRgba::rgba(128, 196, 255, 235);
                let bright = ColorRgba::rgb(255, 255, 255);
                self.fill_rounded_rect(tab, s * 0.07, darker, None);
                self.fill_rounded_rect(back, s * 0.09, darker, None);
                self.fill_rounded_rect(
                    Rect::new(px(0.12), py(0.41), sz(0.76), sz(0.41)),
                    s * 0.09,
                    ColorRgba::rgba(0, 0, 0, 55),
                    None,
                );
                self.fill_rounded_rect(front, s * 0.09, bright, None);
                self.fill_rounded_rect(
                    Rect::new(px(0.16), py(0.43), sz(0.68), sz(0.07)),
                    s * 0.035,
                    ColorRgba::rgba(180, 224, 255, 160),
                    None,
                );
            }
            ShellIcon::Terminal => {
                // Crisp luminous `>_` prompt with rounded caps and subtle glow.
                let th = (s * 0.095).round().max(2.0);
                let glow = ColorRgba::rgba(fg.r, fg.g, fg.b, 80);
                for i in 0..11 {
                    let t = i as f32 / 10.0;
                    let cx = x0 + s * (0.20 + t * 0.22);
                    let cy1 = y0 + s * (0.29 + t * 0.21);
                    let cy2 = y0 + s * (0.71 - t * 0.21);
                    self.fill_rounded_rect(
                        Rect::new(cx.round() as i32 - 1, cy1.round() as i32 - 1, (th + 2.0) as u32, (th + 2.0) as u32),
                        th * 0.5,
                        glow,
                        None,
                    );
                    self.fill_rounded_rect(
                        Rect::new(cx.round() as i32, cy1.round() as i32, th as u32, th as u32),
                        th * 0.45,
                        fg,
                        None,
                    );
                    self.fill_rounded_rect(
                        Rect::new(cx.round() as i32, cy2.round() as i32, th as u32, th as u32),
                        th * 0.45,
                        fg,
                        None,
                    );
                }
                self.fill_rounded_rect(
                    Rect::new(px(0.50), py(0.62), sz(0.30), sz(0.10)),
                    th * 0.45,
                    fg,
                    None,
                );
            }
            ShellIcon::Settings => {
                // Precision brushed gear ring with inner hub.
                let cx = x0 + s * 0.5;
                let cy = y0 + s * 0.5;
                let outer_r = s * 0.31;
                let tooth_w = sz(0.15);
                let tooth_h = sz(0.15);
                for k in 0..8 {
                    let ang = (k as f32) * core::f32::consts::FRAC_PI_4;
                    let tx = (cx + ang.cos() * (s * 0.30) - tooth_w as f32 * 0.5).round() as i32;
                    let ty = (cy + ang.sin() * (s * 0.30) - tooth_h as f32 * 0.5).round() as i32;
                    self.fill_rounded_rect(Rect::new(tx, ty, tooth_w, tooth_h), s * 0.04, fg, None);
                }
                let ring_d = (outer_r * 2.0).round() as u32;
                self.fill_rounded_rect(
                    Rect::new((cx - outer_r).round() as i32, (cy - outer_r).round() as i32, ring_d, ring_d),
                    outer_r,
                    fg,
                    None,
                );
                let hole_r = s * 0.14;
                let hole_d = (hole_r * 2.0).round() as u32;
                self.fill_rounded_rect(
                    Rect::new((cx - hole_r).round() as i32, (cy - hole_r).round() as i32, hole_d, hole_d),
                    hole_r,
                    ColorRgba::rgba(46, 58, 78, 255),
                    Some(ColorRgba::rgba(255, 255, 255, 110)),
                );
            }
            ShellIcon::Monitor => {
                // Glowing ECG pulse line over subtle chart grid.
                let grid = ColorRgba::rgba(255, 255, 255, 42);
                self.fill_rect(Rect::new(px(0.14), py(0.50), sz(0.72), 1), grid);
                self.fill_rect(Rect::new(px(0.14), py(0.30), sz(0.72), 1), grid);
                self.fill_rect(Rect::new(px(0.14), py(0.70), sz(0.72), 1), grid);
                let pts = [
                    (0.12f32, 0.54f32),
                    (0.28, 0.54),
                    (0.38, 0.24),
                    (0.49, 0.76),
                    (0.61, 0.36),
                    (0.71, 0.54),
                    (0.88, 0.54),
                ];
                let th = (s * 0.085).round().max(2.0) as u32;
                let glow = ColorRgba::rgba(fg.r, fg.g, fg.b, 85);
                for seg in pts.windows(2) {
                    let (ax, ay) = seg[0];
                    let (bx, by) = seg[1];
                    let steps = 16;
                    for k in 0..=steps {
                        let t = k as f32 / steps as f32;
                        let fx = lerp(ax, bx, t);
                        let fy = lerp(ay, by, t);
                        self.fill_rounded_rect(
                            Rect::new(px(fx) - 1, py(fy) - (th / 2) as i32 - 1, th + 2, th + 2),
                            (th + 2) as f32 * 0.5,
                            glow,
                            None,
                        );
                        self.fill_rounded_rect(
                            Rect::new(px(fx), py(fy) - (th / 2) as i32, th, th),
                            th as f32 * 0.45,
                            fg,
                            None,
                        );
                    }
                }
            }
            ShellIcon::AppBadge(ch) => {
                let txt = ch.to_ascii_uppercase().to_string();
                self.draw_text_ttf_centered(rect, &txt, fg, FontFace::SansBold, (s * 0.62).max(12.0), true);
            }
        }
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn sky_gradient_dark(v: f32) -> (f32, f32, f32) {
    if v < 0.36 {
        let t = v / 0.36;
        (lerp(11.0, 24.0, t), lerp(18.0, 38.0, t), lerp(42.0, 78.0, t))
    } else if v < 0.64 {
        let t = (v - 0.36) / 0.28;
        (lerp(24.0, 78.0, t), lerp(38.0, 56.0, t), lerp(78.0, 96.0, t))
    } else {
        let t = ((v - 0.64) / 0.36).clamp(0.0, 1.0);
        (lerp(78.0, 18.0, t), lerp(56.0, 22.0, t), lerp(96.0, 42.0, t))
    }
}

#[inline]
fn sky_gradient_light(v: f32) -> (f32, f32, f32) {
    if v < 0.50 {
        let t = v / 0.50;
        (lerp(66.0, 140.0, t), lerp(128.0, 188.0, t), lerp(214.0, 238.0, t))
    } else {
        let t = ((v - 0.50) / 0.50).clamp(0.0, 1.0);
        (lerp(140.0, 240.0, t), lerp(188.0, 206.0, t), lerp(238.0, 178.0, t))
    }
}

#[inline]
fn encode_premul(color: ColorRgba, format: PixelFormat, coverage: f32) -> [u8; 4] {
    let a = (color.a as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    let r = (color.r as f32 * a).round().clamp(0.0, 255.0) as u8;
    let g = (color.g as f32 * a).round().clamp(0.0, 255.0) as u8;
    let b = (color.b as f32 * a).round().clamp(0.0, 255.0) as u8;
    let ab = (a * 255.0).round().clamp(0.0, 255.0) as u8;
    match format {
        PixelFormat::RgbaPremul => [r, g, b, ab],
        PixelFormat::Argb8888 => [b, g, r, ab],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_rounded_rect_text_and_respects_pixel_format() {
        let mut rgba = Canvas::new(120, 40, PixelFormat::RgbaPremul);
        rgba.fill_rounded_rect(
            Rect::new(4, 4, 112, 32),
            10.0,
            ColorRgba::rgb(20, 100, 220),
            Some(ColorRgba::rgba(255, 255, 255, 128)),
        );
        // Corner pixel outside radius stays transparent.
        assert_eq!(&rgba.as_bytes()[((4 * 120) + 4) * 4..((4 * 120) + 4) * 4 + 4], &[0, 0, 0, 0]);
        // Interior center matches RGB order.
        let center = ((20 * 120) + 60) * 4;
        assert_eq!(&rgba.as_bytes()[center..center + 4], &[20, 100, 220, 255]);

        let mut argb = Canvas::new(120, 40, PixelFormat::Argb8888);
        argb.clear(ColorRgba::rgb(20, 100, 220));
        assert_eq!(&argb.as_bytes()[0..4], &[220, 100, 20, 255]);
        argb.draw_text_centered(Rect::new(0, 0, 120, 40), "dl", ColorRgba::rgb(255, 255, 255), 2);
        #[allow(clippy::chunks_exact_to_as_chunks, clippy::manual_contains)]
        let has_white = argb.as_bytes().chunks_exact(4).any(|p| p == [255, 255, 255, 255]);
        assert!(has_white);
    }
}
