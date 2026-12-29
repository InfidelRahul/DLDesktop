// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure-Rust complex-script text shaping, UAX #9 BiDi reordering, UAX #29
//! grapheme segmentation, system font fallback discovery, and anti-aliased
//! glyph rasterization built on `rustybuzz`, `fontdue`, `unicode-bidi`, and
//! `unicode-segmentation`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dl_core::ColorRgba;
use rustybuzz::{Direction, Face, Feature, UnicodeBuffer};
use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

use crate::canvas::Canvas;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScriptDirection {
    #[default]
    Ltr,
    Rtl,
}

impl ScriptDirection {
    pub fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }
}

/// Detects paragraph base direction using UAX #9 (`unicode-bidi`).
pub fn detect_paragraph_direction(text: &str) -> ScriptDirection {
    let info = BidiInfo::new(text, None);
    if info.paragraphs.first().is_some_and(|p| p.level.is_rtl()) {
        ScriptDirection::Rtl
    } else {
        ScriptDirection::Ltr
    }
}

/// Reorders a single paragraph into visual display order using UAX #9 (`unicode-bidi`).
pub fn reorder_bidi_runs(text: &str, base: ScriptDirection) -> String {
    if text.is_empty() {
        return String::new();
    }
    let level = Some(if base.is_rtl() {
        Level::rtl()
    } else {
        Level::ltr()
    });
    let info = BidiInfo::new(text, level);
    let mut out = String::with_capacity(text.len());
    for para in &info.paragraphs {
        let line = para.range.clone();
        out.push_str(&info.reorder_line(para, line));
    }
    out
}

/// Returns UTF-8 byte offsets of UAX #29 extended grapheme clusters plus `text.len()`.
pub fn grapheme_boundaries(text: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    offsets.push(text.len());
    offsets
}

/// Splits text into UAX #29 extended grapheme clusters.
pub fn grapheme_clusters(text: &str) -> Vec<&str> {
    text.graphemes(true).collect()
}

/// Single shaped glyph emitted by `rustybuzz`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u16,
    pub cluster: u32,
    pub x_advance: f32,
    pub y_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    pub is_rtl: bool,
}

/// Shaped run sharing a single resolved font index and BiDi direction.
#[derive(Clone, Debug)]
pub struct ShapedRun {
    pub font_index: usize,
    pub text: String,
    pub is_rtl: bool,
    pub glyphs: Vec<ShapedGlyph>,
    pub advance_px: f32,
}

/// Shaped single line ready for layout measurement or rasterization.
#[derive(Clone, Debug, Default)]
pub struct ShapedLine {
    pub runs: Vec<ShapedRun>,
    pub total_advance_px: f32,
    pub base_direction: ScriptDirection,
}

struct LoadedFont {
    label: String,
    data: Arc<Vec<u8>>,
    face_index: u32,
    raster: fontdue::Font,
    units_per_em: f32,
}

impl LoadedFont {
    fn from_bytes(label: impl Into<String>, data: Vec<u8>, face_index: u32) -> Option<Self> {
        let face = Face::from_slice(&data, face_index)?;
        let upem = face.units_per_em().max(1) as f32;
        let settings = fontdue::FontSettings {
            collection_index: face_index,
            scale: 40.0,
            ..fontdue::FontSettings::default()
        };
        let raster = fontdue::Font::from_bytes(data.as_slice(), settings).ok()?;
        Some(Self {
            label: label.into(),
            data: Arc::new(data),
            face_index,
            raster,
            units_per_em: upem,
        })
    }

    fn covers_char(&self, ch: char) -> bool {
        Face::from_slice(&self.data, self.face_index)
            .and_then(|f| f.glyph_index(ch))
            .is_some_and(|gid| gid.0 != 0)
    }
}

/// Pure-Rust shaping, BiDi, fallback, and rasterization engine backed by
/// `rustybuzz` + `fontdue` + `unicode-bidi` + `unicode-segmentation`.
pub struct TextShaper {
    fonts: Vec<LoadedFont>,
    glyph_cache: HashMap<(usize, u16, u32), (fontdue::Metrics, Vec<u8>)>,
}

impl Default for TextShaper {
    fn default() -> Self {
        Self::new()
    }
}

impl TextShaper {
    pub fn new() -> Self {
        Self {
            fonts: Vec::new(),
            glyph_cache: HashMap::new(),
        }
    }

    /// Discovers and loads real system Latin, Devanagari, Arabic, Hebrew, CJK,
    /// and monospace font files on conventional Linux and Android hosts.
    pub fn with_system_fallbacks() -> Self {
        let mut shaper = Self::new();
        let candidates = [
            // Conventional Linux (Debian/Ubuntu/Fedora/Arch)
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoNaskhArabic-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            // Android system fonts (accessible in Termux and host Linux checks)
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/NotoSansDevanagari-VF.ttf",
            "/system/fonts/NotoNaskhArabic-Regular.ttf",
            "/system/fonts/NotoSansHebrew-Regular.ttf",
            "/system/fonts/NotoSansCJK-Regular.ttc",
            "/system/fonts/DroidSansMono.ttf",
        ];
        for path in candidates {
            let p = Path::new(path);
            if p.is_file() {
                let _ = shaper.add_font_file(p);
            }
        }
        shaper
    }

    pub fn font_count(&self) -> usize {
        self.fonts.len()
    }

    pub fn font_labels(&self) -> Vec<&str> {
        self.fonts.iter().map(|f| f.label.as_str()).collect()
    }

    pub fn add_font_bytes(&mut self, label: impl Into<String>, bytes: Vec<u8>) -> Option<usize> {
        let font = LoadedFont::from_bytes(label, bytes, 0)?;
        let idx = self.fonts.len();
        self.fonts.push(font);
        Some(idx)
    }

    pub fn add_font_file(&mut self, path: &Path) -> Option<usize> {
        let bytes = fs::read(path).ok()?;
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        self.add_font_bytes(label, bytes)
    }

    /// Selects the first loaded font that has a non-zero glyph for `ch`.
    pub fn pick_font_for(&self, ch: char) -> Option<usize> {
        self.fonts
            .iter()
            .position(|f| f.covers_char(ch))
            .or_else(|| (!self.fonts.is_empty()).then_some(0))
    }

    /// Shapes `text` at `font_px` using UAX #9 BiDi run splitting, automatic
    /// font fallback per character, and `rustybuzz` OpenType shaping.
    pub fn shape_line(
        &self,
        text: &str,
        font_px: f32,
        base_override: Option<ScriptDirection>,
        features: &[Feature],
    ) -> ShapedLine {
        let base_dir = base_override.unwrap_or_else(|| detect_paragraph_direction(text));
        if text.is_empty() || self.fonts.is_empty() {
            return ShapedLine {
                runs: Vec::new(),
                total_advance_px: 0.0,
                base_direction: base_dir,
            };
        }
        let base_level = Some(if base_dir.is_rtl() {
            Level::rtl()
        } else {
            Level::ltr()
        });
        let info = BidiInfo::new(text, base_level);
        let mut runs = Vec::new();
        let mut total_advance_px = 0.0f32;

        for para in &info.paragraphs {
            let (levels, visual_ranges) = info.visual_runs(para, para.range.clone());
            for range in visual_ranges {
                let slice = &text[range.clone()];
                if slice.is_empty() {
                    continue;
                }
                let is_rtl = levels[range.start].is_rtl();
                // Sub-split each BiDi visual run by UAX #29 extended grapheme cluster
                // so combining marks, halants, and diacritics stay in their base glyph's font.
                let mut clusters = slice.graphemes(true);
                let first_cluster = clusters.next().unwrap_or(" ");
                let mut seg_font = first_cluster
                    .chars()
                    .find(|c| !c.is_whitespace())
                    .and_then(|c| self.pick_font_for(c))
                    .unwrap_or(0);
                let mut seg_buf = String::from(first_cluster);
                let mut flush_list: Vec<(usize, String)> = Vec::new();
                for cluster in clusters {
                    let fidx = cluster
                        .chars()
                        .find(|c| !c.is_whitespace())
                        .and_then(|c| self.pick_font_for(c))
                        .unwrap_or(seg_font);
                    if fidx != seg_font && !seg_buf.is_empty() {
                        flush_list.push((seg_font, std::mem::take(&mut seg_buf)));
                        seg_font = fidx;
                    }
                    seg_buf.push_str(cluster);
                }
                if !seg_buf.is_empty() {
                    flush_list.push((seg_font, seg_buf));
                }
                if is_rtl {
                    flush_list.reverse();
                }

                for (font_idx, seg_text) in flush_list {
                    let font = &self.fonts[font_idx];
                    let Some(face) = Face::from_slice(&font.data, font.face_index) else {
                        continue;
                    };
                    let mut buf = UnicodeBuffer::new();
                    buf.push_str(&seg_text);
                    buf.set_direction(if is_rtl {
                        Direction::RightToLeft
                    } else {
                        Direction::LeftToRight
                    });
                    let output = rustybuzz::shape(&face, features, buf);
                    let scale = font_px / font.units_per_em;
                    let mut glyphs = Vec::with_capacity(output.len());
                    let mut run_adv = 0.0f32;
                    for (info_g, pos_g) in output
                        .glyph_infos()
                        .iter()
                        .zip(output.glyph_positions().iter())
                    {
                        let x_adv = pos_g.x_advance as f32 * scale;
                        run_adv += x_adv;
                        glyphs.push(ShapedGlyph {
                            glyph_id: info_g.glyph_id as u16,
                            cluster: info_g.cluster,
                            x_advance: x_adv,
                            y_advance: pos_g.y_advance as f32 * scale,
                            x_offset: pos_g.x_offset as f32 * scale,
                            y_offset: pos_g.y_offset as f32 * scale,
                            is_rtl,
                        });
                    }
                    total_advance_px += run_adv;
                    runs.push(ShapedRun {
                        font_index: font_idx,
                        text: seg_text,
                        is_rtl,
                        glyphs,
                        advance_px: run_adv,
                    });
                }
            }
        }

        ShapedLine {
            runs,
            total_advance_px,
            base_direction: base_dir,
        }
    }

    /// Rasterizes a shaped line onto `canvas` using cached `fontdue` bitmaps.
    pub fn draw_shaped_line(
        &mut self,
        canvas: &mut Canvas,
        start_x: i32,
        baseline_y: i32,
        line: &ShapedLine,
        font_px: f32,
        color: ColorRgba,
    ) {
        let px_key = (font_px.max(6.0) * 10.0).round() as u32;
        let mut pen_x = start_x as f32;
        for run in &line.runs {
            for g in &run.glyphs {
                let cache_key = (run.font_index, g.glyph_id, px_key);
                let (metrics, bitmap) = self.glyph_cache.entry(cache_key).or_insert_with(|| {
                    self.fonts[run.font_index]
                        .raster
                        .rasterize_indexed(g.glyph_id, font_px.max(6.0))
                });
                let gx = (pen_x + g.x_offset + metrics.xmin as f32).round() as i32;
                let gy =
                    (baseline_y as f32 - g.y_offset - metrics.height as f32 - metrics.ymin as f32)
                        .round() as i32;
                for row in 0..metrics.height {
                    for col in 0..metrics.width {
                        let cov = bitmap[row * metrics.width + col];
                        if cov > 0 {
                            canvas.blend_pixel(
                                gx + col as i32,
                                gy + row as i32,
                                color,
                                cov as f32 / 255.0,
                            );
                        }
                    }
                }
                pen_x += g.x_advance;
            }
        }
    }

    /// Helper searching common Linux/Android font roots for diagnostic reporting.
    pub fn discovered_font_paths() -> Vec<PathBuf> {
        let mut found = Vec::new();
        for dir in ["/usr/share/fonts", "/system/fonts"] {
            let p = Path::new(dir);
            if p.is_dir() {
                found.push(p.to_path_buf());
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::PixelFormat;

    #[test]
    fn uax9_bidi_and_uax29_graphemes_behave_accurately() {
        assert_eq!(
            detect_paragraph_direction("Hello world"),
            ScriptDirection::Ltr
        );
        assert_eq!(
            detect_paragraph_direction("नमस्ते दुनिया"),
            ScriptDirection::Ltr
        );
        assert_eq!(
            detect_paragraph_direction("مرحبا بالعالم"),
            ScriptDirection::Rtl
        );
        assert_eq!(
            detect_paragraph_direction("שלום עולם"),
            ScriptDirection::Rtl
        );
        assert_eq!(reorder_bidi_runs("Hello", ScriptDirection::Ltr), "Hello");
        let reordered = reorder_bidi_runs("مرحبا DLDesktop", ScriptDirection::Rtl);
        assert!(reordered.contains("DLDesktop"));
        assert_ne!(reordered, "مرحبا DLDesktop");

        // Extended grapheme clusters keep combining marks and ZWJ sequences intact.
        assert_eq!(grapheme_clusters("e\u{0301}x"), vec!["e\u{0301}", "x"]);
        assert_eq!(grapheme_clusters("👨‍👩‍👧‍👦!").len(), 2);
        let bounds = grapheme_boundaries("नमस्ते");
        assert_eq!(*bounds.first().unwrap(), 0);
        assert_eq!(*bounds.last().unwrap(), "नमस्ते".len());
    }

    #[test]
    fn shapes_and_rasterizes_multilingual_text_with_real_system_fonts() {
        let mut shaper = TextShaper::with_system_fallbacks();
        if shaper.font_count() == 0 {
            // No host font files present in minimal container; skip glyph assertions honestly.
            return;
        }
        let latin = shaper.shape_line("office DLDesktop", 18.0, None, &[]);
        assert!(latin.total_advance_px > 20.0);
        assert!(!latin.runs.is_empty());

        let mut canvas = Canvas::new(320, 64, PixelFormat::Argb8888);
        shaper.draw_shaped_line(
            &mut canvas,
            10,
            40,
            &latin,
            18.0,
            ColorRgba::rgb(255, 255, 255),
        );
        assert!(
            canvas.as_bytes().iter().any(|&b| b != 0),
            "rasterizer must emit pixels"
        );

        // Devanagari (Hindi) shaping produces non-empty glyphs when font is loaded.
        if shaper
            .font_labels()
            .iter()
            .any(|l| l.contains("Devanagari"))
        {
            let hi = shaper.shape_line("नमस्ते दुनिया", 18.0, None, &[]);
            assert!(!hi.runs.is_empty() && hi.total_advance_px > 10.0);
            assert!(hi
                .runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .all(|g| g.glyph_id != 0));
        }

        // Arabic shaping produces RTL shaped glyphs when font is loaded.
        if shaper.font_labels().iter().any(|l| l.contains("Arabic")) {
            let ar = shaper.shape_line("مرحبا بالعالم", 18.0, None, &[]);
            assert_eq!(ar.base_direction, ScriptDirection::Rtl);
            assert!(ar.runs.iter().any(|r| r.is_rtl));
            assert!(ar.total_advance_px > 10.0);
        }

        // Mixed RTL + LTR paragraph preserves both runs cleanly.
        let mixed = shaper.shape_line("مرحبا DLDesktop", 18.0, Some(ScriptDirection::Rtl), &[]);
        assert!(mixed.total_advance_px > 15.0);

        // Combining mark stays inside the same cluster/font run as its base letter.
        let comb = shaper.shape_line("cafe\u{0301} ok", 18.0, None, &[]);
        assert_eq!(
            comb.runs.len(),
            1,
            "combining mark must not split cluster across fallback fonts"
        );

        // Hebrew, CJK, and emoji sequences measure and shape without panicking or losing clusters.
        let he = shaper.shape_line("שלום עולם", 18.0, None, &[]);
        assert_eq!(he.base_direction, ScriptDirection::Rtl);
        assert!(he.runs.iter().any(|r| r.is_rtl));
        let cjk = shaper.shape_line("日本語 中文 한국어", 18.0, None, &[]);
        assert!(!cjk.runs.is_empty() && cjk.total_advance_px > 10.0);
        let emj = shaper.shape_line("Hello 🚀👨‍👩‍👧‍👦!", 18.0, None, &[]);
        assert!(!emj.runs.is_empty() && emj.total_advance_px > 10.0);
        assert_eq!(grapheme_clusters("café\u{0301} 🚀").len(), 6);
    }
}
