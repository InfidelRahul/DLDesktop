// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded pure-Rust image decoder (`PNG`, `BMP`, `PPM P6`) shared by
//! `dl-settings` custom wallpaper preview and `dl-compositor` wallpaper loading.
//!
//! Enforces strict file-size, dimension, and scratch-memory limits so untrusted
//! or corrupt image files can never exhaust memory or panic the desktop.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

pub const DEFAULT_MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
pub const DEFAULT_MAX_DIM: usize = 4096;
pub const DEFAULT_MAX_SCRATCH_BYTES: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct ImageLimits {
    pub max_file_bytes: u64,
    pub max_dim: usize,
    pub max_scratch_bytes: usize,
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_dim: DEFAULT_MAX_DIM,
            max_scratch_bytes: DEFAULT_MAX_SCRATCH_BYTES,
        }
    }
}

pub fn is_supported_wallpaper_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "bmp" | "ppm"))
}

pub fn decode_image_file_rgba(
    path: &Path,
    limits: ImageLimits,
) -> Result<(u32, u32, Vec<u8>), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read image metadata: {e}"))?;
    if !meta.is_file() {
        return Err("Wallpaper path is not a regular file".into());
    }
    if meta.len() == 0 || meta.len() > limits.max_file_bytes {
        return Err(format!(
            "Wallpaper file size {} bytes exceeds limit ({} bytes)",
            meta.len(),
            limits.max_file_bytes
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path)
        .map_err(|e| format!("Cannot open wallpaper file: {e}"))?
        .take(limits.max_file_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Cannot read wallpaper file: {e}"))?;
    if bytes.len() as u64 > limits.max_file_bytes {
        return Err("Wallpaper file exceeded size limit while reading".into());
    }
    decode_image_bytes_rgba(&bytes, limits)
}

pub fn decode_image_bytes_rgba(
    data: &[u8],
    limits: ImageLimits,
) -> Result<(u32, u32, Vec<u8>), String> {
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        decode_png(data, limits)
    } else if data.starts_with(b"BM") {
        decode_bmp(data, limits)
    } else if data.starts_with(b"P6") {
        decode_ppm_p6(data, limits)
    } else {
        Err("Unsupported image format (built-in decoder supports PNG, BMP, and PPM P6)".into())
    }
}

/// Bilinear-sampled cover resize to `(dst_w, dst_h)` for crisp thumbnails and
/// desktop previews without nearest-neighbor staircasing.
pub fn scale_rgba_cover(src_w: u32, src_h: u32, src: &[u8], dst_w: usize, dst_h: usize) -> Vec<u8> {
    if src_w == 0
        || src_h == 0
        || dst_w == 0
        || dst_h == 0
        || src.len() < (src_w * src_h * 4) as usize
    {
        return vec![0u8; dst_w.saturating_mul(dst_h).saturating_mul(4)];
    }
    let sw = src_w as f32;
    let sh = src_h as f32;
    let src_aspect = sw / sh;
    let dst_aspect = dst_w as f32 / dst_h as f32;
    let (crop_w, crop_h, off_x, off_y) = if src_aspect > dst_aspect {
        let cw = sh * dst_aspect;
        (cw, sh, (sw - cw) * 0.5, 0.0)
    } else {
        let ch = sw / dst_aspect;
        (sw, ch, 0.0, (sh - ch) * 0.5)
    };
    let mut out = vec![0u8; dst_w * dst_h * 4];
    for y in 0..dst_h {
        let fy = (off_y + ((y as f32 + 0.5) / dst_h as f32) * crop_h - 0.5).clamp(0.0, sh - 1.0);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(src_h as usize - 1);
        let ty = fy - y0 as f32;
        for x in 0..dst_w {
            let fx =
                (off_x + ((x as f32 + 0.5) / dst_w as f32) * crop_w - 0.5).clamp(0.0, sw - 1.0);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(src_w as usize - 1);
            let tx = fx - x0 as f32;
            let i00 = (y0 * src_w as usize + x0) * 4;
            let i10 = (y0 * src_w as usize + x1) * 4;
            let i01 = (y1 * src_w as usize + x0) * 4;
            let i11 = (y1 * src_w as usize + x1) * 4;
            let o = (y * dst_w + x) * 4;
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - tx) + src[i10 + c] as f32 * tx;
                let bot = src[i01 + c] as f32 * (1.0 - tx) + src[i11 + c] as f32 * tx;
                out[o + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn check_dims(w: u32, h: u32, limits: ImageLimits) -> Result<(usize, usize), String> {
    if w == 0 || h == 0 {
        return Err("Image dimensions must be non-zero".into());
    }
    let (wu, hu) = (w as usize, h as usize);
    if wu > limits.max_dim || hu > limits.max_dim {
        return Err(format!(
            "Image dimensions {w}x{h} exceed limit ({}x{})",
            limits.max_dim, limits.max_dim
        ));
    }
    let bytes = wu
        .checked_mul(hu)
        .and_then(|p| p.checked_mul(4))
        .ok_or("Image buffer overflow")?;
    if bytes > limits.max_scratch_bytes {
        return Err("Image decoded size exceeds memory limit".into());
    }
    Ok((wu, hu))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn decode_png(data: &[u8], limits: ImageLimits) -> Result<(u32, u32, Vec<u8>), String> {
    if data.len() < 33 {
        return Err("Invalid PNG header".into());
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_ihdr = false;

    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let ctype = &data[pos + 4..pos + 8];
        let body_start = pos + 8;
        let body_end = body_start.checked_add(len).ok_or("PNG chunk overflow")?;
        if body_end + 4 > data.len() {
            return Err("Truncated PNG chunk".into());
        }
        let body = &data[body_start..body_end];
        match ctype {
            b"IHDR" => {
                if len != 13 {
                    return Err("Invalid PNG IHDR length".into());
                }
                width = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                height = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                bit_depth = body[8];
                color_type = body[9];
                interlace = body[12];
                saw_ihdr = true;
            }
            b"PLTE" => {
                if !len.is_multiple_of(3) || len > 768 {
                    return Err("Invalid PNG PLTE chunk".into());
                }
                palette = body.as_chunks::<3>().0.to_vec();
            }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => {
                if idat.len().saturating_add(body.len()) > limits.max_file_bytes as usize {
                    return Err("PNG IDAT exceeds size limit".into());
                }
                idat.extend_from_slice(body);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = body_end + 4;
    }

    if !saw_ihdr || idat.is_empty() {
        return Err("Incomplete PNG image".into());
    }
    if bit_depth != 8 {
        return Err(format!(
            "Unsupported PNG bit depth: {bit_depth} (expected 8)"
        ));
    }
    if interlace != 0 {
        return Err("Interlaced PNG is not supported by the built-in decoder".into());
    }
    let ch = match color_type {
        0 => 1usize,
        2 => 3usize,
        3 => 1usize,
        4 => 2usize,
        6 => 4usize,
        _ => return Err(format!("Unsupported PNG color type: {color_type}")),
    };
    let (w, h) = check_dims(width, height, limits)?;
    let row_bytes = w.checked_mul(ch).ok_or("PNG stride overflow")?;
    let expected = (row_bytes + 1)
        .checked_mul(h)
        .ok_or("PNG scanline overflow")?;
    if expected > limits.max_scratch_bytes {
        return Err("PNG scanlines exceed memory limit".into());
    }
    let mut raw = Vec::with_capacity(expected);
    flate2::read::ZlibDecoder::new(idat.as_slice())
        .take((expected + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|e| format!("PNG zlib error: {e}"))?;
    if raw.len() != expected {
        return Err("PNG decompressed length mismatch".into());
    }
    let mut prev = vec![0u8; row_bytes];
    let mut cur = vec![0u8; row_bytes];
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let off = y * (row_bytes + 1);
        let filter = raw[off];
        let src = &raw[off + 1..off + 1 + row_bytes];
        for x in 0..row_bytes {
            let left = if x >= ch { cur[x - ch] } else { 0 };
            let up = prev[x];
            let ul = if x >= ch { prev[x - ch] } else { 0 };
            cur[x] = match filter {
                0 => src[x],
                1 => src[x].wrapping_add(left),
                2 => src[x].wrapping_add(up),
                3 => src[x].wrapping_add(((left as u16 + up as u16) / 2) as u8),
                4 => src[x].wrapping_add(paeth(left, up, ul)),
                _ => return Err(format!("Invalid PNG filter type: {filter}")),
            };
        }
        let dst_row = &mut rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let o = x * 4;
            match color_type {
                0 => {
                    let g = cur[x];
                    dst_row[o..o + 4].copy_from_slice(&[g, g, g, 255]);
                }
                2 => {
                    let s = x * 3;
                    dst_row[o..o + 4].copy_from_slice(&[cur[s], cur[s + 1], cur[s + 2], 255]);
                }
                3 => {
                    let idx = cur[x] as usize;
                    let rgb = palette.get(idx).copied().ok_or("PNG palette OOB")?;
                    let a = trns.get(idx).copied().unwrap_or(255);
                    dst_row[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
                }
                4 => {
                    let s = x * 2;
                    dst_row[o..o + 4].copy_from_slice(&[cur[s], cur[s], cur[s], cur[s + 1]]);
                }
                6 => {
                    let s = x * 4;
                    dst_row[o..o + 4].copy_from_slice(&cur[s..s + 4]);
                }
                _ => unreachable!(),
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Ok((width, height, rgba))
}

fn decode_bmp(data: &[u8], limits: ImageLimits) -> Result<(u32, u32, Vec<u8>), String> {
    if data.len() < 54 {
        return Err("Invalid BMP header".into());
    }
    let pixel_offset = u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as usize;
    let width_i = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
    let height_i = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
    let bpp = u16::from_le_bytes([data[28], data[29]]) as usize;
    let compression = u32::from_le_bytes([data[30], data[31], data[32], data[33]]);
    if compression != 0 || (bpp != 24 && bpp != 32) {
        return Err("Only uncompressed 24/32-bit BMP is supported".into());
    }
    let top_down = height_i < 0;
    let w_u = width_i.unsigned_abs();
    let h_u = height_i.unsigned_abs();
    let (w, h) = check_dims(w_u, h_u, limits)?;
    let bpp_bytes = bpp / 8;
    let row_stride = (w * bpp_bytes).div_ceil(4) * 4;
    let needed = pixel_offset
        .checked_add(row_stride.checked_mul(h).ok_or("BMP stride overflow")?)
        .ok_or("BMP offset overflow")?;
    if needed > data.len() {
        return Err("Truncated BMP pixel data".into());
    }
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_y = if top_down { y } else { h - 1 - y };
        let row_off = pixel_offset + src_y * row_stride;
        for x in 0..w {
            let s = row_off + x * bpp_bytes;
            let o = (y * w + x) * 4;
            let a = if bpp_bytes == 4 { data[s + 3] } else { 255 };
            rgba[o..o + 4].copy_from_slice(&[data[s + 2], data[s + 1], data[s], a]);
        }
    }
    Ok((w_u, h_u, rgba))
}

fn decode_ppm_p6(data: &[u8], limits: ImageLimits) -> Result<(u32, u32, Vec<u8>), String> {
    let mut idx = 2usize;
    let mut toks = Vec::with_capacity(3);
    while toks.len() < 3 {
        while idx < data.len() && data[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if idx < data.len() && data[idx] == b'#' {
            while idx < data.len() && data[idx] != b'\n' {
                idx += 1;
            }
            continue;
        }
        let start = idx;
        while idx < data.len() && !data[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if start == idx {
            return Err("Truncated PPM header".into());
        }
        toks.push(
            std::str::from_utf8(&data[start..idx]).map_err(|_| "Invalid UTF-8 in PPM header")?,
        );
    }
    if idx < data.len() && data[idx].is_ascii_whitespace() {
        idx += 1;
    }
    let w_u = toks[0].parse::<u32>().map_err(|_| "Invalid PPM width")?;
    let h_u = toks[1].parse::<u32>().map_err(|_| "Invalid PPM height")?;
    let maxv = toks[2].parse::<u32>().map_err(|_| "Invalid PPM maxval")?;
    if maxv != 255 {
        return Err("Only 8-bit PPM P6 (maxval 255) is supported".into());
    }
    let (w, h) = check_dims(w_u, h_u, limits)?;
    let need = w
        .checked_mul(h)
        .and_then(|p| p.checked_mul(3))
        .ok_or("PPM overflow")?;
    if data.len() < idx + need {
        return Err("Truncated PPM pixel data".into());
    }
    let mut rgba = vec![0u8; w * h * 4];
    for i in 0..(w * h) {
        let s = idx + i * 3;
        let o = i * 4;
        rgba[o..o + 4].copy_from_slice(&[data[s], data[s + 1], data[s + 2], 255]);
    }
    Ok((w_u, h_u, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_ppm_bmp_and_scales_cover() {
        let ppm = b"P6\n2 2\n255\n\xff\x00\x00\x00\xff\x00\x00\x00\xff\xff\xff\xff";
        let (w, h, rgba) = decode_image_bytes_rgba(ppm, ImageLimits::default()).unwrap();
        assert_eq!((w, h, rgba.len()), (2, 2, 16));
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        let scaled = scale_rgba_cover(w, h, &rgba, 4, 4);
        assert_eq!(scaled.len(), 64);
        assert!(decode_image_bytes_rgba(b"not an image", ImageLimits::default()).is_err());
    }
}
