//! Pre-baked anti-aliased glyph atlases (`Inter`, `Inter Display`, and `JetBrains Mono`).
//!
//! Runtime lookup order (cached once per process, zero steady-state allocations):
//!   1. `$DL_FONT_DIR/<file>.dlfa` (when `DL_FONT_DIR` is set)
//!   2. `/usr/share/dl/fonts/<file>.dlfa` (installed by the `dl-fonts` package)
//!   3. Embedded fallback atlas compiled into `dl-ui`
//!
//! Binary format `"DLFA"` (little-endian):
//!   - header (12 bytes): magic(4), pixel_h(u16), ascent(u16), line_h(u16), count(u16)
//!   - table[count] (10 bytes): w(u8), h(u8), left(i8), top(i8), adv(u8), _pad(u8), off(u32)
//!   - grayscale alpha bitmap blob (1 byte per pixel)

use std::path::Path;
use std::sync::OnceLock;

/// Default shared runtime directory populated by the `dl-fonts` package.
pub const SYSTEM_FONT_DIR: &str = "/usr/share/dl/fonts";
const MAX_ATLAS_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontFace {
    Sans,
    SansBold,
    Mono,
    Clock,
}

impl FontFace {
    pub const fn file_name(self) -> &'static str {
        match self {
            FontFace::Sans => "sans_24.dlfa",
            FontFace::SansBold => "sans_bold_24.dlfa",
            FontFace::Mono => "mono_20.dlfa",
            FontFace::Clock => "clock_56.dlfa",
        }
    }

    const fn embedded_bytes(self) -> &'static [u8] {
        match self {
            FontFace::Sans => SANS_24,
            FontFace::SansBold => SANS_BOLD_24,
            FontFace::Mono => MONO_20,
            FontFace::Clock => CLOCK_56,
        }
    }
}

static SANS_24: &[u8] = include_bytes!("../assets/fonts/sans_24.dlfa");
static SANS_BOLD_24: &[u8] = include_bytes!("../assets/fonts/sans_bold_24.dlfa");
static MONO_20: &[u8] = include_bytes!("../assets/fonts/mono_20.dlfa");
static CLOCK_56: &[u8] = include_bytes!("../assets/fonts/clock_56.dlfa");

static SANS_OVERRIDE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static SANS_BOLD_OVERRIDE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static MONO_OVERRIDE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static CLOCK_OVERRIDE: OnceLock<Option<Vec<u8>>> = OnceLock::new();

fn validate_dlfa(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || bytes.len() > MAX_ATLAS_BYTES || &bytes[0..4] != b"DLFA" {
        return false;
    }
    let pixel_h = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let count = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
    if !(6..=255).contains(&pixel_h) || count == 0 || count > 512 {
        return false;
    }
    let Some(table_bytes) = count.checked_mul(10) else {
        return false;
    };
    let Some(blob_start) = 12usize.checked_add(table_bytes) else {
        return false;
    };
    if blob_start > bytes.len() {
        return false;
    }
    let blob_len = bytes.len() - blob_start;
    for idx in 0..count {
        let e = 12 + idx * 10;
        let w = bytes[e] as usize;
        let h = bytes[e + 1] as usize;
        let off =
            u32::from_le_bytes([bytes[e + 6], bytes[e + 7], bytes[e + 8], bytes[e + 9]]) as usize;
        let Some(len) = w.checked_mul(h) else {
            return false;
        };
        let Some(end) = off.checked_add(len) else {
            return false;
        };
        if end > blob_len {
            return false;
        }
    }
    true
}

fn load_atlas_file(dir: &Path, face: FontFace) -> Option<Vec<u8>> {
    let path = dir.join(face.file_name());
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() as usize > MAX_ATLAS_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    validate_dlfa(&bytes).then_some(bytes)
}

fn load_runtime_override(face: FontFace) -> Option<Vec<u8>> {
    if let Some(dir) = std::env::var_os("DL_FONT_DIR") {
        if !dir.is_empty() {
            if let Some(bytes) = load_atlas_file(Path::new(&dir), face) {
                return Some(bytes);
            }
        }
    }
    load_atlas_file(Path::new(SYSTEM_FONT_DIR), face)
}

fn resolve_bytes(face: FontFace) -> &'static [u8] {
    let slot = match face {
        FontFace::Sans => &SANS_OVERRIDE,
        FontFace::SansBold => &SANS_BOLD_OVERRIDE,
        FontFace::Mono => &MONO_OVERRIDE,
        FontFace::Clock => &CLOCK_OVERRIDE,
    };
    slot.get_or_init(|| load_runtime_override(face))
        .as_deref()
        .unwrap_or_else(|| face.embedded_bytes())
}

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
    fn from_validated(bytes: &'static [u8]) -> Self {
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

    pub fn for_face(face: FontFace) -> Self {
        Self::from_validated(resolve_bytes(face))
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
            GlyphMetric {
                w,
                h,
                left,
                top,
                adv,
                off,
            },
            &self.bytes[start..end],
        ))
    }

    /// Samples glyph alpha with bilinear filtering in atlas space for smooth scaling.
    #[inline]
    pub fn sample_alpha(w: usize, h: usize, data: &[u8], fx: f32, fy: f32) -> f32 {
        if w == 0 || h == 0 || fx < -0.5 || fy < -0.5 || fx > w as f32 - 0.5 || fy > h as f32 - 0.5
        {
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

    /// Cap-height in pixels at `target_px`, measured from `'H'` (fallback `0.75 * ascent`).
    pub fn cap_height(&self, target_px: f32) -> f32 {
        let ratio = target_px / self.pixel_h.max(1) as f32;
        let raw = self
            .glyph('H')
            .map(|(m, _)| m.top.max(1) as f32)
            .unwrap_or(self.ascent as f32 * 0.75);
        raw * ratio
    }

    /// Top `y` coordinate to pass to `draw_text_ttf` so capital letters center symmetrically.
    pub fn centered_text_y(&self, rect_y: i32, rect_h: u32, target_px: f32) -> i32 {
        let ratio = target_px / self.pixel_h.max(1) as f32;
        let asc = (self.ascent as f32) * ratio;
        let cap_h = self.cap_height(target_px);
        let baseline_y = rect_y as f32 + (rect_h as f32 + cap_h) * 0.5;
        (baseline_y - asc).round() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_four_atlases_and_measures_text() {
        for face in [
            FontFace::Sans,
            FontFace::SansBold,
            FontFace::Mono,
            FontFace::Clock,
        ] {
            assert!(
                validate_dlfa(face.embedded_bytes()),
                "invalid embedded {:?}",
                face
            );
            let atlas = FontAtlas::for_face(face);
            assert_eq!(atlas.count, 95, "expected 95 ASCII glyphs");
            let (m, data) = atlas.glyph('0').expect("glyph 0");
            assert!(m.w > 0 && m.h > 0 && data.iter().any(|&v| v > 200));
            assert!(atlas.measure_width("05:50", 24.0) > 40.0);
        }
        // JetBrains Mono keeps a 0.60em advance (e.g. 24px at 40px -> exactly 6.0px at 10.0px).
        let mono = FontAtlas::for_face(FontFace::Mono);
        let (m, _) = mono.glyph('M').expect("glyph M");
        let ratio = m.adv as f32 / mono.pixel_h as f32;
        assert!((ratio - 0.6).abs() < 0.02, "mono adv ratio={ratio}");
    }

    #[test]
    fn validates_and_loads_runtime_dlfa_override() {
        let dir = std::env::temp_dir().join(format!("dl_font_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let path = dir.join(FontFace::Sans.file_name());
        std::fs::write(&path, b"BAD!").unwrap();
        assert!(load_atlas_file(&dir, FontFace::Sans).is_none());

        std::fs::write(&path, SANS_24).unwrap();
        let loaded = load_atlas_file(&dir, FontFace::Sans).expect("valid override");
        assert_eq!(loaded.len(), SANS_24.len());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn centers_cap_height_symmetrically() {
        let atlas = FontAtlas::for_face(FontFace::Sans);
        let target_px = 14.0;
        let rect_y = 10;
        let rect_h = 30;
        let ty = atlas.centered_text_y(rect_y, rect_h, target_px);
        let ratio = target_px / atlas.pixel_h as f32;
        let baseline = ty as f32 + atlas.ascent as f32 * ratio;
        let cap_h = atlas.cap_height(target_px);
        let top_pad = (baseline - cap_h) - rect_y as f32;
        let bot_pad = (rect_y as f32 + rect_h as f32) - baseline;
        assert!(
            (top_pad - bot_pad).abs() <= 1.0,
            "top={top_pad} bot={bot_pad}"
        );
    }
}
