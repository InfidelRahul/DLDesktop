//! Pre-baked anti-aliased TrueType glyph atlases (DejaVuSans / DejaVuSans-Bold / DejaVuSansMono).
//!
//! Zero runtime font-library dependency; works identically on Android, Linux, and offline builds.
//! Binary format `"DLFA"`:
//!   - header: magic(4), pixel_h(u16), ascent(u16), line_h(u16), count(u16)
//!   - table[count]: w(u8), h(u8), left(i8), top(i8), adv(u8), _pad(u8), off(u32) (LE)
//!   - grayscale alpha bitmap blob (1 byte per pixel)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontFace {
    Sans,
    SansBold,
    Mono,
    Clock,
}

static SANS_24: &[u8] = include_bytes!("../assets/fonts/sans_24.dlfa");
static SANS_BOLD_24: &[u8] = include_bytes!("../assets/fonts/sans_bold_24.dlfa");
static MONO_20: &[u8] = include_bytes!("../assets/fonts/mono_20.dlfa");
static CLOCK_56: &[u8] = include_bytes!("../assets/fonts/clock_56.dlfa");

#[derive(Clone, Copy, Debug)]
pub struct GlyphMetric {
    pub w: usize,
    pub h: usize,
    pub left: i32,
    pub top: i32,
    pub adv: i32,
    pub off: usize,
}

pub struct FontAtlas {
    bytes: &'static [u8],
    pub pixel_h: usize,
    pub ascent: usize,
    pub line_h: usize,
    pub count: usize,
    blob_start: usize,
}

impl FontAtlas {
    pub const fn for_face(face: FontFace) -> Self {
        let bytes = match face {
            FontFace::Sans => SANS_24,
            FontFace::SansBold => SANS_BOLD_24,
            FontFace::Mono => MONO_20,
            FontFace::Clock => CLOCK_56,
        };
        let pixel_h = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let ascent = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let line_h = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        let count = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
        Self {
            bytes,
            pixel_h,
            ascent,
            line_h,
            count,
            blob_start: 12 + count * 10,
        }
    }

    pub fn glyph(&self, ch: char) -> Option<(GlyphMetric, &'static [u8])> {
        let code = ch as u32;
        let idx = if (0x20..=0x7E).contains(&code) {
            (code - 0x20) as usize
        } else {
            (b'?' - 0x20) as usize
        };
        if idx >= self.count {
            return None;
        }
        let e = 12 + idx * 10;
        let w = self.bytes[e] as usize;
        let h = self.bytes[e + 1] as usize;
        let left = self.bytes[e + 2] as i8 as i32;
        let top = self.bytes[e + 3] as i8 as i32;
        let adv = self.bytes[e + 4] as i32;
        let off = u32::from_le_bytes([
            self.bytes[e + 6],
            self.bytes[e + 7],
            self.bytes[e + 8],
            self.bytes[e + 9],
        ]) as usize;
        let len = w.checked_mul(h)?;
        let start = self.blob_start.checked_add(off)?;
        let end = start.checked_add(len)?;
        if end > self.bytes.len() {
            return None;
        }
        Some((
            GlyphMetric { w, h, left, top, adv, off },
            &self.bytes[start..end],
        ))
    }

    /// Samples glyph alpha with bilinear filtering in atlas space for smooth scaling.
    #[inline]
    pub fn sample_alpha(w: usize, h: usize, data: &[u8], fx: f32, fy: f32) -> f32 {
        if w == 0 || h == 0 || fx < -0.5 || fy < -0.5 || fx > w as f32 - 0.5 || fy > h as f32 - 0.5 {
            return 0.0;
        }
        let sx = fx.clamp(0.0, (w - 1) as f32);
        let sy = fy.clamp(0.0, (h - 1) as f32);
        let x0 = sx.floor() as usize;
        let y0 = sy.floor() as usize;
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(h - 1);
        let tx = sx - x0 as f32;
        let ty = sy - y0 as f32;
        let p00 = data[y0 * w + x0] as f32;
        let p10 = data[y0 * w + x1] as f32;
        let p01 = data[y1 * w + x0] as f32;
        let p11 = data[y1 * w + x1] as f32;
        let top = p00 + (p10 - p00) * tx;
        let bot = p01 + (p11 - p01) * tx;
        (top + (bot - top) * ty) / 255.0
    }

    pub fn measure_width(&self, text: &str, target_px: f32) -> f32 {
        let s = target_px / self.pixel_h.max(1) as f32;
        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some((m, _)) = self.glyph(ch) {
                width += (m.adv as f32) * s;
            }
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_four_atlases_and_measures_text() {
        for face in [FontFace::Sans, FontFace::SansBold, FontFace::Mono, FontFace::Clock] {
            let atlas = FontAtlas::for_face(face);
            assert!(atlas.count == 95, "expected 95 ASCII glyphs");
            let (m, data) = atlas.glyph('0').expect("glyph 0");
            assert!(m.w > 0 && m.h > 0 && data.iter().any(|&v| v > 200));
            assert!(atlas.measure_width("05:50", 24.0) > 40.0);
        }
    }
}
