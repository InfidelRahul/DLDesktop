//! Pure-Rust premultiplied RGBA / Wayland ARGB8888 software pixel canvas.
//!
//! Renders anti-aliased rounded rectangles (SDF), borders, crisp scaled ASCII
//! text, and progress bars without requiring GPU shaders or external font libs.

use dl_core::{ColorRgba, Rect};

use crate::font_atlas::{FontAtlas, FontFace};
use crate::icon_atlas::{BootstrapIcon, IconAtlas};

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
    clip: Option<Rect>,
}

impl Canvas {
    pub fn new(width: usize, height: usize, format: PixelFormat) -> Self {
        let len = width.saturating_mul(height).saturating_mul(4);
        Self {
            width,
            height,
            format,
            pixels: vec![0; len],
            clip: None,
        }
    }

    pub fn set_clip(&mut self, clip: Option<Rect>) {
        self.clip = clip;
    }

    #[inline]
    fn clip_bounds(&self) -> (i32, i32, i32, i32) {
        let w = self.width as i32;
        let h = self.height as i32;
        match self.clip {
            Some(c) => (c.x.max(0), c.y.max(0), c.right().min(w), c.bottom().min(h)),
            None => (0, 0, w, h),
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
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        if x < cx0 || y < cy0 || x >= cx1 || y >= cy1 || coverage <= 0.0 {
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
        dst[0] = (src[0] as f32 + dst[0] as f32 * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[1] = (src[1] as f32 + dst[1] as f32 * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[2] = (src[2] as f32 + dst[2] as f32 * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[3] = (src[3] as f32 + dst[3] as f32 * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;
    }

    pub fn fill_rect(&mut self, rect: Rect, color: ColorRgba) {
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let x0 = rect.x.max(cx0);
        let y0 = rect.y.max(cy0);
        let x1 = rect.right().min(cx1);
        let y1 = rect.bottom().min(cy1);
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
        let r = radius
            .max(0.0)
            .min((rect.width.min(rect.height) as f32) * 0.5);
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
        let margin = if has_border {
            r.ceil() as i32 + 2
        } else {
            r.ceil() as i32
        };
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
            self.fill_rect(
                Rect::new(ix0, iy0, (ix1 - ix0) as u32, (iy1 - iy0) as u32),
                fill,
            );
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

    #[allow(clippy::too_many_arguments)]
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
        let baseline_y = (y as f32 + (atlas.ascent as f32) * ratio).round();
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
                let gx0 = (pen_x + (m.left as f32) * ratio).round();
                let gy0 = (baseline_y - (m.top as f32) * ratio).round();
                if (ratio - 1.0).abs() < 0.02 {
                    // Exact 1:1 atlas-to-pixel blit: zero bilinear softening.
                    let ix0 = gx0 as i32;
                    let iy0 = gy0 as i32;
                    for dy in 0..m.h {
                        let row = dy * m.w;
                        for dx in 0..m.w {
                            let cov = data[row + dx] as f32 / 255.0;
                            if cov > 0.01 {
                                self.blend_pixel(ix0 + dx as i32, iy0 + dy as i32, color, cov);
                            }
                        }
                    }
                } else {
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
                            let raw = FontAtlas::sample_alpha(m.w, m.h, data, fx, fy);
                            // Tighter stem-contrast curve eliminates grey bilinear halos around strokes.
                            let cov = ((raw - 0.08) / 0.80).clamp(0.0, 1.0);
                            if cov > 0.01 {
                                self.blend_pixel(px, py, color, cov);
                            }
                        }
                    }
                }
            }
            pen_x += adv;
        }
    }

    #[allow(clippy::too_many_arguments)]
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
        let tx = rect.x + ((rect.width as f32 - tw) * 0.5).round() as i32;
        // Visually center cap-height inside rect across any font family.
        let ty = atlas.centered_text_y(rect.y, rect.height, target_px);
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
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let x0 = rect.x.max(cx0);
        let y0 = rect.y.max(cy0);
        let x1 = rect.right().min(cx1);
        let y1 = rect.bottom().min(cy1);
        if x0 >= x1 || y0 >= y1 || rect.width == 0 || rect.height == 0 {
            return;
        }
        let dw = rect.width as f32;
        let dh = rect.height as f32;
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
            let sy = (off_y + ((py - rect.y) as f32 + 0.5) / dh * crop_h)
                .clamp(0.0, (src_h - 1) as f32) as usize;
            for px in x0..x1 {
                let sx = (off_x + ((px - rect.x) as f32 + 0.5) / dw * crop_w)
                    .clamp(0.0, (src_w - 1) as f32) as usize;
                let si = (sy * src_w + sx) * 4;
                let di = (py as usize * self.width + px as usize) * 4;
                let (r, g, b, a) = (
                    src_rgba[si],
                    src_rgba[si + 1],
                    src_rgba[si + 2],
                    src_rgba[si + 3],
                );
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

    /// Draws one of the built-in original DroidLinux wallpapers (`0` = Coastal Bridge twilight/day,
    /// `1` = Alpine Lake, `2` = Violet Nebula, `3` = Ocean Azure) so Settings thumbnails and the
    /// compositor share identical artwork.
    pub fn draw_wallpaper_variant(&mut self, rect: Rect, dark: bool, variant: u8) {
        if variant == 0 {
            self.draw_wallpaper(rect, dark);
            return;
        }
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let w = (x1 - x0).max(1) as f32;
        let h = (y1 - y0).max(1) as f32;

        for py in y0..y1 {
            let v = (py - y0) as f32 / h;
            for px in x0..x1 {
                let u = (px - x0) as f32 / w;
                let (mut r, mut g, mut b) = match variant {
                    1 => {
                        // Alpine Lake: crisp sky, sunlit peaks, reflective basin.
                        let sky = if dark {
                            (
                                lerp(14.0, 56.0, v),
                                lerp(28.0, 96.0, v),
                                lerp(68.0, 148.0, v),
                            )
                        } else {
                            (
                                lerp(72.0, 184.0, v),
                                lerp(146.0, 222.0, v),
                                lerp(228.0, 248.0, v),
                            )
                        };
                        let peak =
                            0.56 - 0.14 * ((u * 4.0 - 0.5).sin().abs()) - 0.05 * (u * 13.0).cos();
                        if v > 0.64 {
                            let wt = ((v - 0.64) / 0.36).clamp(0.0, 1.0);
                            let sh = 0.5 + 0.5 * (u * 18.0 + v * 46.0).sin();
                            let wr =
                                lerp(sky.0 * 0.62, if dark { 14.0 } else { 38.0 }, wt) + sh * 8.0;
                            let wg =
                                lerp(sky.1 * 0.72, if dark { 38.0 } else { 98.0 }, wt) + sh * 10.0;
                            let wb =
                                lerp(sky.2 * 0.86, if dark { 64.0 } else { 142.0 }, wt) + sh * 12.0;
                            (wr, wg, wb)
                        } else if v > peak {
                            let mt = ((v - peak) * 8.0).clamp(0.0, 1.0);
                            let snow = if v < peak + 0.045 {
                                if dark {
                                    0.42
                                } else {
                                    0.72
                                }
                            } else {
                                0.0
                            };
                            let mr = lerp(if dark { 28.0 } else { 78.0 }, 236.0, snow);
                            let mg = lerp(if dark { 42.0 } else { 108.0 }, 242.0, snow);
                            let mb = lerp(if dark { 74.0 } else { 152.0 }, 252.0, snow);
                            (
                                lerp(sky.0, mr, mt),
                                lerp(sky.1, mg, mt),
                                lerp(sky.2, mb, mt),
                            )
                        } else {
                            sky
                        }
                    }
                    2 => {
                        // Violet Nebula: deep indigo base with luminous magenta/violet ribbon.
                        let base_r = if dark {
                            lerp(18.0, 42.0, v)
                        } else {
                            lerp(102.0, 178.0, v)
                        };
                        let base_g = if dark {
                            lerp(12.0, 20.0, v)
                        } else {
                            lerp(78.0, 118.0, v)
                        };
                        let base_b = if dark {
                            lerp(54.0, 108.0, v)
                        } else {
                            lerp(196.0, 238.0, v)
                        };
                        let wave = 0.48 + 0.16 * (u * 5.2 + 0.6).sin() + 0.06 * (u * 10.4).cos();
                        let band = (-(v - wave).powi(2) * 18.0).exp();
                        let ribbon = (-(v - (wave - 0.12)).powi(2) * 42.0).exp();
                        (
                            base_r + band * 126.0 + ribbon * 52.0,
                            base_g + band * 24.0 + ribbon * 78.0,
                            base_b + band * 112.0 + ribbon * 98.0,
                        )
                    }
                    _ => {
                        // Ocean Azure: layered cobalt-to-cyan fluid waves.
                        let base_r = if dark {
                            lerp(8.0, 14.0, v)
                        } else {
                            lerp(32.0, 88.0, v)
                        };
                        let base_g = if dark {
                            lerp(42.0, 108.0, v)
                        } else {
                            lerp(126.0, 204.0, v)
                        };
                        let base_b = if dark {
                            lerp(112.0, 198.0, v)
                        } else {
                            lerp(224.0, 250.0, v)
                        };
                        let w1 = 0.44 + 0.09 * (u * 4.5 + 0.2).sin();
                        let w2 = 0.68 + 0.08 * (u * 3.8 + 1.8).cos();
                        let crest1 = (-(v - w1).powi(2) * 55.0).exp();
                        let crest2 = (-(v - w2).powi(2) * 40.0).exp();
                        let mut cr = base_r + crest1 * 48.0 + crest2 * 22.0;
                        let mut cg = base_g + crest1 * 88.0 + crest2 * 52.0;
                        let mut cb = base_b + crest1 * 72.0 + crest2 * 48.0;
                        if v > w2 {
                            cr *= 0.72;
                            cg *= 0.80;
                            cb *= 0.90;
                        }
                        (cr, cg, cb)
                    }
                };
                let dither = (((px * 73 + py * 151) & 15) as f32 / 15.0 - 0.5) * 1.4;
                r = (r + dither).round().clamp(0.0, 255.0);
                g = (g + dither).round().clamp(0.0, 255.0);
                b = (b + dither).round().clamp(0.0, 255.0);
                let idx = (py as usize * self.width + px as usize) * 4;
                let px_out = [r as u8, g as u8, b as u8, 255];
                let dst = &mut self.pixels[idx..idx + 4];
                match self.format {
                    PixelFormat::RgbaPremul => dst.copy_from_slice(&px_out),
                    PixelFormat::Argb8888 => {
                        dst.copy_from_slice(&[px_out[2], px_out[1], px_out[0], 255])
                    }
                }
            }
        }
    }

    /// Draws an original atmospheric Horizon twilight or daylight gradient wallpaper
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
                    let (cr, cg, cb) = if dark {
                        (28.0, 34.0, 58.0)
                    } else {
                        (112.0, 148.0, 192.0)
                    };
                    r = lerp(r, cr, t * 0.78);
                    g = lerp(g, cg, t * 0.78);
                    b = lerp(b, cb, t * 0.78);
                }
                if v > r2 {
                    let t = ((v - r2) * 16.0).clamp(0.0, 1.0);
                    let (cr, cg, cb) = if dark {
                        (17.0, 24.0, 44.0)
                    } else {
                        (78.0, 114.0, 160.0)
                    };
                    r = lerp(r, cr, t * 0.88);
                    g = lerp(g, cg, t * 0.88);
                    b = lerp(b, cb, t * 0.88);
                }
                if v > r3 {
                    let t = ((v - r3) * 18.0).clamp(0.0, 1.0);
                    let (cr, cg, cb) = if dark {
                        (10.0, 15.0, 29.0)
                    } else {
                        (52.0, 82.0, 126.0)
                    };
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
                    PixelFormat::Argb8888 => {
                        dst.copy_from_slice(&[px_out[2], px_out[1], px_out[0], 255])
                    }
                }
            }
        }
    }

    /// Draws a smooth SDF ambient drop shadow strictly outside `rect` (`dist > 0.0`)
    /// so translucent glass interiors remain completely clear and un-darkened.
    pub fn fill_rounded_rect_shadow(
        &mut self,
        rect: Rect,
        radius: f32,
        spread: f32,
        offset_y: i32,
        max_alpha: u8,
    ) {
        if rect.width == 0 || rect.height == 0 || max_alpha == 0 || spread <= 0.5 {
            return;
        }
        let s = spread.ceil() as i32;
        let x0 = (rect.x - s).min(rect.x).max(0);
        let y0 = (rect.y + offset_y - s).min(rect.y - s).max(0);
        let x1 = (rect.right() + s).max(rect.right()).min(self.width as i32);
        let y1 = (rect.bottom() + offset_y + s)
            .max(rect.bottom() + s)
            .min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let hw = rect.width as f32 * 0.5;
        let hh = rect.height as f32 * 0.5;
        let cx = rect.x as f32 + hw;
        let cy_rect = rect.y as f32 + hh;
        let cy_shadow = (rect.y + offset_y) as f32 + hh;
        let r = radius.clamp(0.0, hw.min(hh));
        let shadow_rgb = ColorRgba::rgba(4, 8, 18, max_alpha);

        for py in y0..y1 {
            let py_f = py as f32 + 0.5;
            let dy_rect = (py_f - cy_rect).abs() - (hh - r);
            let dy_shadow = (py_f - cy_shadow).abs() - (hh - r);
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - (hw - r);
                let qx = dx.max(0.0);
                let qy_rect = dy_rect.max(0.0);
                let dist_rect = (qx * qx + qy_rect * qy_rect).sqrt() + dx.max(dy_rect).min(0.0) - r;
                if dist_rect <= 0.0 {
                    continue;
                }
                let qy_shadow = dy_shadow.max(0.0);
                let dist_shadow =
                    (qx * qx + qy_shadow * qy_shadow).sqrt() + dx.max(dy_shadow).min(0.0) - r;
                if dist_shadow >= spread {
                    continue;
                }
                let t = 1.0 - (dist_shadow.max(0.0) / spread);
                let falloff = t * t;
                self.blend_pixel(px, py, shadow_rgb, falloff);
            }
        }
    }

    /// Anti-aliased SDF vertical-gradient rounded rectangle with optional border and top specular rim.
    pub fn fill_rounded_rect_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        top: ColorRgba,
        bottom: ColorRgba,
        border: Option<ColorRgba>,
        top_highlight: Option<ColorRgba>,
    ) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let hw = rect.width as f32 * 0.5;
        let hh = rect.height as f32 * 0.5;
        let cx = rect.x as f32 + hw;
        let cy = rect.y as f32 + hh;
        let r = radius.clamp(0.0, hw.min(hh));
        let h_denom = rect.height.max(1) as f32;

        for py in y0..y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - (hh - r);
            let t = ((py - rect.y) as f32 / h_denom).clamp(0.0, 1.0);
            let row_col = ColorRgba::rgba(
                lerp(top.r as f32, bottom.r as f32, t).round() as u8,
                lerp(top.g as f32, bottom.g as f32, t).round() as u8,
                lerp(top.b as f32, bottom.b as f32, t).round() as u8,
                lerp(top.a as f32, bottom.a as f32, t).round() as u8,
            );
            let is_top_band = py < rect.y + 3;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - (hw - r);
                let qx = dx.max(0.0);
                let qy = dy.max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - r;
                if dist >= 0.5 {
                    continue;
                }
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                self.blend_pixel(px, py, row_col, cov);
                if let Some(bc) = border {
                    if dist > -1.35 {
                        let ring = (1.0 - ((dist + 0.45).abs() / 0.9)).clamp(0.0, 1.0);
                        self.blend_pixel(px, py, bc, ring * cov);
                    }
                }
                if is_top_band && py <= rect.y + 1 {
                    if let Some(hl) = top_highlight {
                        if dist < -0.5 && dist > -2.0 {
                            self.blend_pixel(px, py, hl, 0.85 * cov);
                        }
                    }
                }
            }
        }
    }

    /// Renders a Horizon Luminous Glass (HLG) surface directly onto the canvas:
    /// - Optional **independent** separable backdrop blur (`blur_radius_px == 0.0` leaves
    ///   the background razor-sharp; never coupled to `tint_alpha`).
    /// - Optional **independent** optical tint fill (`tint_alpha == 0.0` leaves pure glass).
    /// - Three-layer **Crystal Edge**:
    ///   1. Permanent razor-thin neutral-white hairline (`permanent_edge_alpha`, always visible).
    ///   2. Environmental upper-left ambient sheen (`env_reflection`, never cancels permanent edge).
    ///   3. Corner refraction boost + context-sensitive `interaction_highlight`.
    /// - Subtle luminous exterior shadow strictly outside the rounded box.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_rounded_rect_crystal_glass(
        &mut self,
        rect: Rect,
        radius: f32,
        tint: ColorRgba,
        tint_alpha: f32,
        blur_radius_px: f32,
        permanent_edge_alpha: f32,
        env_reflection: f32,
        interaction_highlight: f32,
        corner_refraction: f32,
        luminous_shadow_alpha: f32,
        edge_tint_intensity: f32,
    ) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let rw = (x1 - x0) as usize;
        let rh = (y1 - y0) as usize;
        let hw = rect.width as f32 * 0.5;
        let hh = rect.height as f32 * 0.5;
        let cx = rect.x as f32 + hw;
        let cy = rect.y as f32 + hh;
        let r = radius.clamp(0.0, hw.min(hh));

        // Single luminous exterior depth shadow is drawn by `Painter::draw_elevation_shadow`
        // matching the exact panel radius so no double-offset shadow step appears.
        let _ = luminous_shadow_alpha;

        // 2. Real independent separable backdrop blur (only when blur_radius_px > 0.25).
        let blurred_buf: Option<Vec<u8>> = if blur_radius_px > 0.25 {
            let rad = (blur_radius_px.round() as usize).clamp(1, 28);
            let pad = rad.min(16);
            let bx0 = (x0 as usize).saturating_sub(pad);
            let by0 = (y0 as usize).saturating_sub(pad);
            let bx1 = (x1 as usize + pad).min(self.width);
            let by1 = (y1 as usize + pad).min(self.height);
            let bw = bx1 - bx0;
            let bh = by1 - by0;
            let mut tmp = vec![0u8; bw * bh * 4];
            for row in 0..bh {
                let src_off = ((by0 + row) * self.width + bx0) * 4;
                let dst_off = row * bw * 4;
                tmp[dst_off..dst_off + bw * 4]
                    .copy_from_slice(&self.pixels[src_off..src_off + bw * 4]);
            }
            // Two separable box-blur passes yield a smooth Gaussian-like diffusion.
            let mut scratch = vec![0u8; bw * bh * 4];
            let pass_rad = ((rad as f32 * 0.65).round() as usize).max(1);
            for _ in 0..2 {
                // Horizontal pass.
                for y in 0..bh {
                    let row_off = y * bw * 4;
                    let mut acc = [0u32; 4];
                    let mut cnt = 0u32;
                    let hi0 = pass_rad.min(bw - 1);
                    for kx in 0..=hi0 {
                        let si = row_off + kx * 4;
                        for c in 0..4 {
                            acc[c] += tmp[si + c] as u32;
                        }
                        cnt += 1;
                    }
                    for x in 0..bw {
                        let di = row_off + x * 4;
                        for c in 0..4 {
                            scratch[di + c] = (acc[c] / cnt) as u8;
                        }
                        let rem_x = x as isize - pass_rad as isize;
                        if rem_x >= 0 {
                            let ri = row_off + rem_x as usize * 4;
                            for c in 0..4 {
                                acc[c] -= tmp[ri + c] as u32;
                            }
                            cnt -= 1;
                        }
                        let add_x = x + pass_rad + 1;
                        if add_x < bw {
                            let ai = row_off + add_x * 4;
                            for c in 0..4 {
                                acc[c] += tmp[ai + c] as u32;
                            }
                            cnt += 1;
                        }
                    }
                }
                // Vertical pass.
                for x in 0..bw {
                    let mut acc = [0u32; 4];
                    let mut cnt = 0u32;
                    let hi0 = pass_rad.min(bh - 1);
                    for ky in 0..=hi0 {
                        let si = (ky * bw + x) * 4;
                        for c in 0..4 {
                            acc[c] += scratch[si + c] as u32;
                        }
                        cnt += 1;
                    }
                    for y in 0..bh {
                        let di = (y * bw + x) * 4;
                        for c in 0..4 {
                            tmp[di + c] = (acc[c] / cnt) as u8;
                        }
                        let rem_y = y as isize - pass_rad as isize;
                        if rem_y >= 0 {
                            let ri = (rem_y as usize * bw + x) * 4;
                            for c in 0..4 {
                                acc[c] -= scratch[ri + c] as u32;
                            }
                            cnt -= 1;
                        }
                        let add_y = y + pass_rad + 1;
                        if add_y < bh {
                            let ai = (add_y * bw + x) * 4;
                            for c in 0..4 {
                                acc[c] += scratch[ai + c] as u32;
                            }
                            cnt += 1;
                        }
                    }
                }
            }
            // Extract cropped rect region matching (x0..x1, y0..y1).
            let mut crop = vec![0u8; rw * rh * 4];
            let ox = x0 as usize - bx0;
            let oy = y0 as usize - by0;
            for row in 0..rh {
                let si = ((oy + row) * bw + ox) * 4;
                let di = row * rw * 4;
                crop[di..di + rw * 4].copy_from_slice(&tmp[si..si + rw * 4]);
            }
            Some(crop)
        } else {
            None
        };

        // 3. Composite blur (if any) + independent optical tint + 3-layer crystal edge.
        let k = edge_tint_intensity.clamp(0.0, 0.25);
        let edge_rgb = ColorRgba::rgb(
            (255.0 * (1.0 - k) + tint.r as f32 * k).round() as u8,
            (255.0 * (1.0 - k) + tint.g as f32 * k).round() as u8,
            (255.0 * (1.0 - k) + tint.b as f32 * k).round() as u8,
        );
        let ta = tint_alpha.clamp(0.0, 1.0);
        let tint_col = tint.with_alpha((ta * 255.0).round() as u8);
        let perm = permanent_edge_alpha.clamp(0.0, 1.0);
        let env_r = env_reflection.clamp(0.0, 0.6);
        let inter = interaction_highlight.clamp(0.0, 0.6);
        let corner_r = corner_refraction.clamp(0.0, 0.8);
        let inv_w = 1.0 / rect.width.max(1) as f32;
        let inv_h = 1.0 / rect.height.max(1) as f32;

        for py in y0..y1 {
            let ly = (py - rect.y) as f32 * inv_h;
            let dy = (py as f32 + 0.5 - cy).abs() - (hh - r);
            let row_local = (py - y0) as usize;
            let top_catch = (1.0 - ((py - rect.y) as f32 / 2.2).clamp(0.0, 1.0)) * (perm * 0.44);
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - (hw - r);
                let qx = dx.max(0.0);
                let qy = dy.max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - r;
                if dist >= 0.6 {
                    continue;
                }
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.001 {
                    continue;
                }
                // Copy blurred backdrop sample inside mask.
                if let Some(ref bbuf) = blurred_buf {
                    let si = (row_local * rw + (px - x0) as usize) * 4;
                    let di = (py as usize * self.width + px as usize) * 4;
                    if cov >= 0.99 {
                        self.pixels[di..di + 4].copy_from_slice(&bbuf[si..si + 4]);
                    } else {
                        let inv_c = 1.0 - cov;
                        for c in 0..4 {
                            self.pixels[di + c] =
                                (bbuf[si + c] as f32 * cov + self.pixels[di + c] as f32 * inv_c)
                                    .round()
                                    .clamp(0.0, 255.0) as u8;
                        }
                    }
                }
                // Independent tint layer (strictly skipped when opacity == 0%).
                if tint_col.a > 0 {
                    self.blend_pixel(px, py, tint_col, cov);
                }
                // Environmental upper-left reflection sheen + interaction wash (never cancels edge).
                let lx = (px - rect.x) as f32 * inv_w;
                let diag = (1.0 - (lx * 0.52 + ly * 0.85)).clamp(0.0, 1.0);
                let sheen = (diag * diag * env_r + inter * 0.24).clamp(0.0, 0.55);
                if sheen > 0.004 {
                    self.blend_pixel(
                        px,
                        py,
                        edge_rgb.with_alpha((sheen * 255.0).round() as u8),
                        cov,
                    );
                }
                // Razor-thin permanent crystal edge hairline + corner refraction.
                let corner_fac = ((qx * qx + qy * qy).sqrt() / r.max(1.0)).clamp(0.0, 1.0);
                if dist > -1.7 {
                    let hairline = (1.0 - ((dist + 0.45).abs() / 0.95)).clamp(0.0, 1.0);
                    let edge_a =
                        (perm + corner_fac * corner_r * 0.38 + inter * 0.30).clamp(0.0, 1.0);
                    if hairline * edge_a > 0.004 {
                        self.blend_pixel(
                            px,
                            py,
                            edge_rgb.with_alpha((edge_a * 255.0).round() as u8),
                            hairline * cov,
                        );
                    }
                }
                if top_catch > 0.005 && dist < -0.5 && dist > -2.2 && corner_fac < 0.15 {
                    self.blend_pixel(
                        px,
                        py,
                        edge_rgb.with_alpha((top_catch * 255.0).round() as u8),
                        cov,
                    );
                }
            }
        }
    }

    /// Draws an anti-aliased supersampled Bootstrap Icon tinted to `color`.
    pub fn draw_bootstrap_icon(&mut self, rect: Rect, icon: BootstrapIcon, color: ColorRgba) {
        if rect.width == 0 || rect.height == 0 || color.a == 0 {
            return;
        }
        let atlas = IconAtlas::bootstrap();
        let Some(data) = atlas.icon_bytes(icon) else {
            return;
        };
        let s = rect.width.min(rect.height) as f32;
        let ox = rect.x as f32 + (rect.width as f32 - s) * 0.5;
        let oy = rect.y as f32 + (rect.height as f32 - s) * 0.5;
        let x0 = ox.floor() as i32;
        let y0 = oy.floor() as i32;
        let x1 = (ox + s).ceil() as i32;
        let y1 = (oy + s).ceil() as i32;
        let inv = atlas.size as f32 / s.max(1.0);
        for py in y0..y1 {
            let fy = (py as f32 + 0.5 - oy) * inv - 0.5;
            for px in x0..x1 {
                let fx = (px as f32 + 0.5 - ox) * inv - 0.5;
                let a = atlas.sample_alpha(data, fx, fy);
                if a > 0.01 {
                    self.blend_pixel(px, py, color, a);
                }
            }
        }
    }

    /// Draws a glossy Horizon Glass pill toggle switch with white knob and soft drop shadow.
    pub fn draw_toggle_switch(
        &mut self,
        rect: Rect,
        on: bool,
        accent: ColorRgba,
        off_bg: ColorRgba,
    ) {
        let r = rect.height as f32 * 0.5;
        let track_top = if on {
            ColorRgba::rgba(
                accent.r.saturating_add(16),
                accent.g.saturating_add(16),
                accent.b.saturating_add(12),
                255,
            )
        } else {
            off_bg
        };
        let track_bot = if on { accent } else { off_bg };
        self.fill_rounded_rect_gradient(
            rect,
            r,
            track_top,
            track_bot,
            Some(ColorRgba::rgba(255, 255, 255, if on { 52 } else { 28 })),
            Some(ColorRgba::rgba(255, 255, 255, 42)),
        );
        let pad = (rect.height / 10).max(2) as i32;
        let knob_d = rect.height.saturating_sub((pad * 2) as u32).max(8);
        let knob_x = if on {
            rect.right() - pad - knob_d as i32
        } else {
            rect.x + pad
        };
        let knob = Rect::new(knob_x, rect.y + pad, knob_d, knob_d);
        self.fill_rounded_rect_shadow(knob, knob_d as f32 * 0.5, 4.0, 1, 90);
        self.fill_rounded_rect_gradient(
            knob,
            knob_d as f32 * 0.5,
            ColorRgba::rgb(255, 255, 255),
            ColorRgba::rgb(236, 240, 248),
            Some(ColorRgba::rgba(0, 0, 0, 24)),
            None,
        );
    }

    /// Draws a crisp Bootstrap Icon shell glyph inside `rect`.
    pub fn draw_icon(&mut self, rect: Rect, icon: ShellIcon, fg: ColorRgba) {
        let bi = match icon {
            ShellIcon::Launcher => BootstrapIcon::GridApps,
            ShellIcon::Overview => BootstrapIcon::WindowStack,
            ShellIcon::Files => BootstrapIcon::Folder,
            ShellIcon::Terminal => BootstrapIcon::Terminal,
            ShellIcon::Settings => BootstrapIcon::Gear,
            ShellIcon::Monitor => BootstrapIcon::Activity,
            ShellIcon::AppBadge(ch) => {
                let s = rect.width.min(rect.height).max(8) as f32;
                let txt = ch.to_ascii_uppercase().to_string();
                self.draw_text_ttf_centered(
                    rect,
                    &txt,
                    fg,
                    FontFace::SansBold,
                    (s * 0.62).max(12.0),
                    true,
                );
                return;
            }
        };
        // Subtle soft shadow behind icon glyph for extra depth over gradient squircles.
        let shadow_rect = Rect::new(
            rect.x,
            rect.y + (rect.height as i32 / 24).max(1),
            rect.width,
            rect.height,
        );
        self.draw_bootstrap_icon(shadow_rect, bi, ColorRgba::rgba(0, 0, 0, 72));
        self.draw_bootstrap_icon(rect, bi, fg);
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
        (
            lerp(11.0, 24.0, t),
            lerp(18.0, 38.0, t),
            lerp(42.0, 78.0, t),
        )
    } else if v < 0.64 {
        let t = (v - 0.36) / 0.28;
        (
            lerp(24.0, 78.0, t),
            lerp(38.0, 56.0, t),
            lerp(78.0, 96.0, t),
        )
    } else {
        let t = ((v - 0.64) / 0.36).clamp(0.0, 1.0);
        (
            lerp(78.0, 18.0, t),
            lerp(56.0, 22.0, t),
            lerp(96.0, 42.0, t),
        )
    }
}

#[inline]
fn sky_gradient_light(v: f32) -> (f32, f32, f32) {
    if v < 0.50 {
        let t = v / 0.50;
        (
            lerp(66.0, 140.0, t),
            lerp(128.0, 188.0, t),
            lerp(214.0, 238.0, t),
        )
    } else {
        let t = ((v - 0.50) / 0.50).clamp(0.0, 1.0);
        (
            lerp(140.0, 240.0, t),
            lerp(188.0, 206.0, t),
            lerp(238.0, 178.0, t),
        )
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
        assert_eq!(
            &rgba.as_bytes()[((4 * 120) + 4) * 4..((4 * 120) + 4) * 4 + 4],
            &[0, 0, 0, 0]
        );
        // Interior center matches RGB order.
        let center = ((20 * 120) + 60) * 4;
        assert_eq!(&rgba.as_bytes()[center..center + 4], &[20, 100, 220, 255]);

        let mut argb = Canvas::new(120, 40, PixelFormat::Argb8888);
        argb.clear(ColorRgba::rgb(20, 100, 220));
        assert_eq!(&argb.as_bytes()[0..4], &[220, 100, 20, 255]);
        argb.draw_text_centered(
            Rect::new(0, 0, 120, 40),
            "dl",
            ColorRgba::rgb(255, 255, 255),
            2,
        );
        #[allow(clippy::chunks_exact_to_as_chunks, clippy::manual_contains)]
        let has_white = argb
            .as_bytes()
            .chunks_exact(4)
            .any(|p| p == [255, 255, 255, 255]);
        assert!(has_white);
    }

    #[test]
    fn drop_shadow_renders_strictly_outside_rounded_rect() {
        let mut canvas = Canvas::new(160, 100, PixelFormat::RgbaPremul);
        canvas.fill_rounded_rect_shadow(Rect::new(40, 20, 80, 50), 16.0, 14.0, 6, 140);
        // Center and interior pixels must stay completely transparent so glass blur is un-darkened.
        let center = ((45 * 160) + 80) * 4;
        assert_eq!(&canvas.as_bytes()[center..center + 4], &[0, 0, 0, 0]);
        let inner_top = ((25 * 160) + 80) * 4;
        assert_eq!(&canvas.as_bytes()[inner_top..inner_top + 4], &[0, 0, 0, 0]);
        // Exterior pixel directly below the rect must receive non-zero shadow alpha.
        let below = ((74 * 160) + 80) * 4;
        assert!(
            canvas.as_bytes()[below + 3] > 0,
            "expected exterior shadow below rect"
        );
    }
}
