//! Pure-Rust premultiplied RGBA / Wayland ARGB8888 software pixel canvas.
//!
//! Renders anti-aliased rounded rectangles (SDF), borders, crisp scaled ASCII
//! text, and progress bars without requiring GPU shaders or external font libs.

use dl_core::{ColorRgba, Rect};

use crate::font::{glyph, measure_text_width, ADVANCE_X, GLYPH_H, GLYPH_W};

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
        let half_w = rect.width as f32 * 0.5;
        let half_h = rect.height as f32 * 0.5;
        let cx = rect.x as f32 + half_w;
        let cy = rect.y as f32 + half_h;
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);

        for py in y0..y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - (half_h - r);
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - (half_w - r);
                let ox = dx.max(0.0);
                let oy = dy.max(0.0);
                let dist = (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r;
                let outer_cov = (0.5 - dist).clamp(0.0, 1.0);
                if outer_cov <= 0.001 {
                    continue;
                }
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
        }
    }

    /// Draws single-line clipped text using the built-in 5×7 bitmap font.
    pub fn draw_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: ColorRgba,
        scale: usize,
        max_width: Option<u32>,
    ) {
        let s = scale.max(1);
        let mut cursor_x = x;
        let limit_x = max_width.map(|mw| x.saturating_add(mw as i32));
        for ch in text.chars() {
            let adv = (ADVANCE_X * s) as i32;
            if let Some(lim) = limit_x {
                if cursor_x + (GLYPH_W * s) as i32 > lim {
                    break;
                }
            }
            let bits = glyph(ch);
            for (row, &mask) in bits.iter().enumerate() {
                for col in 0..GLYPH_W {
                    if (mask & (1 << (GLYPH_W - 1 - col))) != 0 {
                        let px = cursor_x + (col * s) as i32;
                        let py = y + (row * s) as i32;
                        self.fill_rect(Rect::new(px, py, s as u32, s as u32), color);
                    }
                }
            }
            cursor_x += adv;
        }
    }

    pub fn draw_text_centered(&mut self, rect: Rect, text: &str, color: ColorRgba, scale: usize) {
        let s = scale.max(1);
        let tw = measure_text_width(text, s) as u32;
        let th = (GLYPH_H * s) as u32;
        let tx = rect.x + (rect.width.saturating_sub(tw) as i32) / 2;
        let ty = rect.y + (rect.height.saturating_sub(th) as i32) / 2;
        self.draw_text(tx, ty, text, color, s, Some(rect.width));
    }

    pub fn draw_progress_bar(&mut self, rect: Rect, frac: f32, track: ColorRgba, fill: ColorRgba) {
        let r = rect.height as f32 * 0.5;
        self.fill_rounded_rect(rect, r, track, None);
        let fw = ((rect.width as f32) * frac.clamp(0.0, 1.0)).round() as u32;
        if fw > 0 {
            self.fill_rounded_rect(Rect::new(rect.x, rect.y, fw, rect.height), r, fill, None);
        }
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
