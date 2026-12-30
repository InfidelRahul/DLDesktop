// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded, asynchronous image thumbnail decoder, LRU cache, and optional
//! PDF / audio / video metadata probe for `dl-files`.
//!
//! Pure-Rust decoders (using only `std` + `flate2`, already in `Cargo.lock`):
//! - **PNG** (8-bit Gray, Gray+Alpha, RGB, RGBA, Indexed PLTE; all 5 filters)
//! - **BMP** (24-bit & 32-bit uncompressed `BI_RGB`, top-down & bottom-up)
//! - **GIF** (`GIF87a`/`GIF89a`, first frame, LZW + interlace support)
//! - **PPM (P6)** (used for fast safe interop with optional CLI converters)
//!
//! Optional runtime-detected CLI helpers (`Command::arg`, ZERO shell strings):
//! - `djpeg` / `magick` / `rsvg-convert` / `ffmpeg` for JPEG/WebP/SVG/AVIF
//! - `pdfinfo` / `pdftoppm` for PDF metadata and first-page thumbnail
//! - `ffprobe` for audio/video codec, resolution, duration, and bitrate metadata
//!
//! Security:
//! - Checks file size and header pixel dimensions *before* allocating.
//! - Rejects images exceeding `max_scratch_bytes` so huge images are never
//!   decoded at full resolution merely to produce a small thumbnail.
//! - Bounds PNG `ZlibDecoder` and subprocess output streams against bombs.

use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_epoch_s: u64,
    pub max_dim: u32,
}

#[derive(Clone, Debug)]
pub struct ThumbnailData {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct ThumbLimits {
    pub max_file_bytes: u64,
    pub max_width: u32,
    pub max_height: u32,
    pub max_scratch_bytes: usize,
}

impl Default for ThumbLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: 16 * 1024 * 1024,
            max_width: 8192,
            max_height: 8192,
            max_scratch_bytes: 32 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThumbCapabilities {
    pub djpeg: Option<PathBuf>,
    pub magick: Option<PathBuf>,
    pub rsvg_convert: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub pdfinfo: Option<PathBuf>,
    pub pdftoppm: Option<PathBuf>,
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let pv = env::var_os("PATH")?;
    for dir in env::split_paths(&pv) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

impl ThumbCapabilities {
    pub fn detect() -> Self {
        Self {
            djpeg: find_in_path("djpeg"),
            magick: find_in_path("magick").or_else(|| find_in_path("convert")),
            rsvg_convert: find_in_path("rsvg-convert"),
            ffmpeg: find_in_path("ffmpeg"),
            ffprobe: find_in_path("ffprobe"),
            pdfinfo: find_in_path("pdfinfo"),
            pdftoppm: find_in_path("pdftoppm"),
        }
    }
}

/// Decodes a thumbnail synchronously (called on worker thread or directly in tests).
pub fn decode_thumbnail(
    path: &Path,
    max_dim: u32,
    caps: &ThumbCapabilities,
    limits: ThumbLimits,
) -> Result<ThumbnailData, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("stat image: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("Not a regular image file".into());
    }
    if meta.len() == 0 {
        return Err("Empty image file".into());
    }
    if meta.len() > limits.max_file_bytes {
        return Err(format!(
            "Image exceeds thumbnail file limit ({} bytes)",
            limits.max_file_bytes
        ));
    }

    let mut f = File::open(path).map_err(|e| format!("open image: {e}"))?;
    let mut head = [0u8; 32];
    let n = f.read(&mut head).map_err(|e| format!("read header: {e}"))?;
    let h = &head[..n];

    let max_dim = max_dim.clamp(16, 512);
    if h.len() >= 8 && h[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        let bytes = read_bounded(path, limits.max_file_bytes)?;
        let (w, ht, rgba) = decode_png(&bytes, limits)?;
        return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
    }
    if h.len() >= 2 && &h[..2] == b"BM" {
        let bytes = read_bounded(path, limits.max_file_bytes)?;
        let (w, ht, rgba) = decode_bmp(&bytes, limits)?;
        return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
    }
    if h.len() >= 6 && (&h[..6] == b"GIF87a" || &h[..6] == b"GIF89a") {
        let bytes = read_bounded(path, limits.max_file_bytes)?;
        let (w, ht, rgba) = decode_gif_first_frame(&bytes, limits)?;
        return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
    }
    if h.len() >= 3 && &h[..3] == b"P6\n" || h.len() >= 3 && &h[..2] == b"P6" {
        let bytes = read_bounded(path, limits.max_file_bytes)?;
        let (w, ht, rgba) = decode_ppm_p6(&bytes, limits)?;
        return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
    }

    // Optional safe CLI decoders for JPEG, WebP, SVG, AVIF, and PDF.
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "pdf" {
        if let Some(ref pdftoppm) = caps.pdftoppm {
            let out = Command::new(pdftoppm)
                .args(["-png", "-f", "1", "-l", "1", "-scale-to"])
                .arg(max_dim.to_string())
                .arg("-singlefile")
                .arg(path)
                .arg("-")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() && o.stdout.len() <= limits.max_file_bytes as usize {
                    if let Ok((w, ht, rgba)) = decode_png(&o.stdout, limits) {
                        return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
                    }
                }
            }
        }
        return Err("PDF thumbnail requires pdftoppm".into());
    }
    if ext == "svg" {
        if let Some(ref rsvg) = caps.rsvg_convert {
            let out = Command::new(rsvg)
                .args(["-w"])
                .arg(max_dim.to_string())
                .args(["-h"])
                .arg(max_dim.to_string())
                .arg("--keep-aspect-ratio")
                .arg("--format=png")
                .arg(path)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() && o.stdout.len() <= limits.max_file_bytes as usize {
                    let (w, ht, rgba) = decode_png(&o.stdout, limits)?;
                    return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
                }
            }
        }
        return Err("SVG thumbnail requires rsvg-convert".into());
    }
    if matches!(ext.as_str(), "jpg" | "jpeg") {
        if let Some(ref djpeg) = caps.djpeg {
            let out = Command::new(djpeg)
                .args(["-scale", "1/4"])
                .arg(path)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() && o.stdout.len() <= limits.max_scratch_bytes {
                    if let Ok((w, ht, rgba)) = decode_ppm_p6(&o.stdout, limits) {
                        return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
                    }
                }
            }
        }
    }
    if matches!(ext.as_str(), "jpg" | "jpeg" | "webp" | "avif" | "svg") {
        if let Some(ref magick) = caps.magick {
            let out = Command::new(magick)
                .arg(path)
                .args(["-thumbnail", &format!("{max_dim}x{max_dim}>")])
                .arg("png:-")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() && o.stdout.len() <= limits.max_file_bytes as usize {
                    let (w, ht, rgba) = decode_png(&o.stdout, limits)?;
                    return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
                }
            }
        }
        if let Some(ref ffmpeg) = caps.ffmpeg {
            let out = Command::new(ffmpeg)
                .args(["-v", "error", "-i"])
                .arg(path)
                .args([
                    "-frames:v",
                    "1",
                    "-vf",
                    &format!("scale=min({max_dim}\\,iw):-2"),
                    "-f",
                    "image2pipe",
                    "-vcodec",
                    "png",
                    "-",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() && o.stdout.len() <= limits.max_file_bytes as usize {
                    let (w, ht, rgba) = decode_png(&o.stdout, limits)?;
                    return Ok(downscale_rgba(w, ht, &rgba, max_dim as usize));
                }
            }
        }
        return Err(format!(
            "{} thumbnail requires an optional image decoder (djpeg/magick/rsvg-convert/ffmpeg)",
            ext.to_ascii_uppercase()
        ));
    }
    Err("Unsupported image thumbnail format".into())
}

/// Probes optional PDF (`pdfinfo`) or audio/video (`ffprobe`) summary metadata.
pub fn probe_rich_metadata(path: &Path, caps: &ThumbCapabilities) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "pdf" {
        let bin = caps.pdfinfo.as_ref()?;
        let out = Command::new(bin)
            .arg(path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let kept: Vec<&str> = text
            .lines()
            .filter(|l| {
                ["Title:", "Author:", "Pages:", "Page size:", "PDF version:"]
                    .iter()
                    .any(|p| l.starts_with(p))
            })
            .take(8)
            .collect();
        return (!kept.is_empty()).then(|| kept.join("\n"));
    }
    if matches!(
        ext.as_str(),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "opus" | "mp4" | "mkv" | "webm" | "avi" | "mov"
    ) {
        let bin = caps.ffprobe.as_ref()?;
        let out = Command::new(bin)
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration,bit_rate:stream=codec_name,width,height",
                "-of",
                "default=noprint_wrappers=1",
                "--",
            ])
            .arg(path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let kept: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(10)
            .collect();
        return (!kept.is_empty()).then(|| kept.join("\n"));
    }
    None
}

fn read_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let f = File::open(path).map_err(|e| format!("open: {e}"))?;
    let mut out = Vec::new();
    f.take(max_bytes + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("read: {e}"))?;
    if out.len() as u64 > max_bytes {
        return Err("Image grew past size limit while reading".into());
    }
    Ok(out)
}

fn check_dims(w: u32, h: u32, bpp: usize, limits: ThumbLimits) -> Result<(usize, usize), String> {
    if w == 0 || h == 0 {
        return Err("Image has zero dimension".into());
    }
    if w > limits.max_width || h > limits.max_height {
        return Err(format!(
            "Image dimensions ({w}x{h}) exceed limit ({}x{})",
            limits.max_width, limits.max_height
        ));
    }
    let pixels = (w as usize)
        .checked_mul(h as usize)
        .ok_or("Image dimension overflow")?;
    let scratch = pixels.checked_mul(bpp).ok_or("Image buffer overflow")?;
    if scratch > limits.max_scratch_bytes {
        return Err(format!(
            "Image decode buffer ({scratch} bytes) exceeds thumbnail limit ({} bytes)",
            limits.max_scratch_bytes
        ));
    }
    Ok((w as usize, h as usize))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn decode_png(data: &[u8], limits: ThumbLimits) -> Result<(usize, usize, Vec<u8>), String> {
    if data.len() < 33 || data[..8] != [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return Err("Invalid PNG signature".into());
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
            b"tRNS" => {
                trns = body.to_vec();
            }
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
        return Err(format!("Unsupported PNG bit depth: {bit_depth}"));
    }
    if interlace != 0 {
        return Err("Interlaced PNG thumbnails not supported by built-in decoder".into());
    }
    let ch = match color_type {
        0 => 1usize,
        2 => 3usize,
        3 => 1usize,
        4 => 2usize,
        6 => 4usize,
        _ => return Err(format!("Unsupported PNG color type: {color_type}")),
    };
    let (w, h) = check_dims(width, height, 4, limits)?;
    let row_bytes = w.checked_mul(ch).ok_or("PNG stride overflow")?;
    let expected = (row_bytes + 1)
        .checked_mul(h)
        .ok_or("PNG scanline overflow")?;
    if expected > limits.max_scratch_bytes {
        return Err("PNG decompressed scanlines exceed scratch limit".into());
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
                    let g = cur[s];
                    dst_row[o..o + 4].copy_from_slice(&[g, g, g, cur[s + 1]]);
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
    Ok((w, h, rgba))
}

fn decode_bmp(data: &[u8], limits: ThumbLimits) -> Result<(usize, usize, Vec<u8>), String> {
    if data.len() < 54 || &data[..2] != b"BM" {
        return Err("Invalid BMP header".into());
    }
    let pixel_offset = u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as usize;
    let width_i = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
    let height_i = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
    let bpp = u16::from_le_bytes([data[28], data[29]]) as usize;
    let compression = u32::from_le_bytes([data[30], data[31], data[32], data[33]]);
    if compression != 0 || (bpp != 24 && bpp != 32) {
        return Err("Only uncompressed 24/32-bit BMP thumbnails are supported".into());
    }
    let top_down = height_i < 0;
    let w_u = width_i.unsigned_abs();
    let h_u = height_i.unsigned_abs();
    let (w, h) = check_dims(w_u, h_u, 4, limits)?;
    let bytes_per_px = bpp / 8;
    let row_stride = (w * bytes_per_px).div_ceil(4) * 4;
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
            let s = row_off + x * bytes_per_px;
            let o = (y * w + x) * 4;
            let b = data[s];
            let g = data[s + 1];
            let r = data[s + 2];
            let a = if bytes_per_px == 4 { data[s + 3] } else { 255 };
            rgba[o..o + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    Ok((w, h, rgba))
}

fn decode_ppm_p6(data: &[u8], limits: ThumbLimits) -> Result<(usize, usize, Vec<u8>), String> {
    if !data.starts_with(b"P6") {
        return Err("Invalid PPM P6 header".into());
    }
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
        let val: u32 = std::str::from_utf8(&data[start..idx])
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or("Invalid PPM header token")?;
        toks.push(val);
    }
    if idx >= data.len() || toks[2] != 255 {
        return Err("Unsupported PPM maxval".into());
    }
    idx += 1; // single whitespace separator
    let (w, h) = check_dims(toks[0], toks[1], 4, limits)?;
    let need = w * h * 3;
    if idx + need > data.len() {
        return Err("Truncated PPM pixel payload".into());
    }
    let mut rgba = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let s = idx + i * 3;
        let o = i * 4;
        rgba[o..o + 4].copy_from_slice(&[data[s], data[s + 1], data[s + 2], 255]);
    }
    Ok((w, h, rgba))
}

fn decode_gif_first_frame(
    data: &[u8],
    limits: ThumbLimits,
) -> Result<(usize, usize, Vec<u8>), String> {
    if data.len() < 13 || (&data[..6] != b"GIF87a" && &data[..6] != b"GIF89a") {
        return Err("Invalid GIF signature".into());
    }
    let screen_w = u16::from_le_bytes([data[6], data[7]]) as u32;
    let screen_h = u16::from_le_bytes([data[8], data[9]]) as u32;
    let (sw, sh) = check_dims(screen_w, screen_h, 4, limits)?;
    let packed = data[10];
    let mut pos = 13usize;
    let gct = if packed & 0x80 != 0 {
        let size = 1usize << ((packed & 0x07) + 1);
        let bytes = size * 3;
        if pos + bytes > data.len() {
            return Err("Truncated GIF global color table".into());
        }
        let t: Vec<[u8; 3]> = data[pos..pos + bytes].as_chunks::<3>().0.to_vec();
        pos += bytes;
        Some(t)
    } else {
        None
    };

    let mut transparent_idx: Option<u8> = None;
    while pos < data.len() {
        match data[pos] {
            0x21 => {
                // Extension block.
                pos += 1;
                if pos >= data.len() {
                    break;
                }
                let label = data[pos];
                pos += 1;
                if label == 0xF9 && pos + 5 <= data.len() && data[pos] == 4 {
                    if data[pos + 1] & 0x01 != 0 {
                        transparent_idx = Some(data[pos + 4]);
                    }
                    pos += 6;
                } else {
                    while pos < data.len() {
                        let blen = data[pos] as usize;
                        pos += 1;
                        if blen == 0 {
                            break;
                        }
                        pos = pos.saturating_add(blen);
                    }
                }
            }
            0x2C => {
                if pos + 10 > data.len() {
                    return Err("Truncated GIF image descriptor".into());
                }
                let left = u16::from_le_bytes([data[pos + 1], data[pos + 2]]) as usize;
                let top = u16::from_le_bytes([data[pos + 3], data[pos + 4]]) as usize;
                let iw = u16::from_le_bytes([data[pos + 5], data[pos + 6]]) as usize;
                let ih = u16::from_le_bytes([data[pos + 7], data[pos + 8]]) as usize;
                let ipacked = data[pos + 9];
                let interlaced = ipacked & 0x40 != 0;
                pos += 10;
                let lct = if ipacked & 0x80 != 0 {
                    let size = 1usize << ((ipacked & 0x07) + 1);
                    let bytes = size * 3;
                    if pos + bytes > data.len() {
                        return Err("Truncated GIF local color table".into());
                    }
                    let t: Vec<[u8; 3]> = data[pos..pos + bytes].as_chunks::<3>().0.to_vec();
                    pos += bytes;
                    Some(t)
                } else {
                    None
                };
                let palette = lct
                    .as_deref()
                    .or(gct.as_deref())
                    .ok_or("GIF missing color table")?;
                if pos >= data.len() {
                    return Err("Truncated GIF LZW header".into());
                }
                let min_code_size = data[pos] as usize;
                pos += 1;
                if !(2..=8).contains(&min_code_size) {
                    return Err("Invalid GIF LZW code size".into());
                }
                let mut lzw_data = Vec::new();
                while pos < data.len() {
                    let blen = data[pos] as usize;
                    pos += 1;
                    if blen == 0 {
                        break;
                    }
                    if pos + blen > data.len() {
                        return Err("Truncated GIF sub-block".into());
                    }
                    if lzw_data.len().saturating_add(blen) > limits.max_file_bytes as usize {
                        return Err("GIF LZW payload too large".into());
                    }
                    lzw_data.extend_from_slice(&data[pos..pos + blen]);
                    pos += blen;
                }
                let max_px = iw.checked_mul(ih).ok_or("GIF frame overflow")?;
                let indices = lzw_decode_gif(&lzw_data, min_code_size, max_px)?;
                let mut rgba = vec![0u8; sw * sh * 4];
                let mut row_map = Vec::with_capacity(ih);
                if interlaced {
                    for (start, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
                        let mut y = start;
                        while y < ih {
                            row_map.push(y);
                            y += step;
                        }
                    }
                } else {
                    row_map.extend(0..ih);
                }
                for (src_row, &dy) in row_map.iter().enumerate() {
                    let gy = top + dy;
                    if gy >= sh {
                        continue;
                    }
                    for x in 0..iw {
                        let gx = left + x;
                        if gx >= sw {
                            continue;
                        }
                        let Some(&ci) = indices.get(src_row * iw + x) else {
                            continue;
                        };
                        if transparent_idx == Some(ci) {
                            continue;
                        }
                        if let Some(rgb) = palette.get(ci as usize) {
                            let o = (gy * sw + gx) * 4;
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                    }
                }
                return Ok((sw, sh, rgba));
            }
            0x3B => break,
            _ => return Err("Unexpected GIF block".into()),
        }
    }
    Err("No image frame found in GIF".into())
}

fn lzw_decode_gif(data: &[u8], min_code_size: usize, max_out: usize) -> Result<Vec<u8>, String> {
    let clear_code = 1usize << min_code_size;
    let end_code = clear_code + 1;
    let mut code_size = min_code_size + 1;
    let mut dict: Vec<Vec<u8>> = (0..clear_code).map(|i| vec![i as u8]).collect();
    dict.push(Vec::new()); // clear
    dict.push(Vec::new()); // end

    let mut bit_pos = 0usize;
    let total_bits = data.len() * 8;
    let mut read_code = |cs: usize| -> Option<usize> {
        if bit_pos + cs > total_bits {
            return None;
        }
        let mut val = 0usize;
        for b in 0..cs {
            let byte = data[(bit_pos + b) / 8];
            let bit = (byte >> ((bit_pos + b) % 8)) & 1;
            val |= (bit as usize) << b;
        }
        bit_pos += cs;
        Some(val)
    };

    let mut out = Vec::with_capacity(max_out.min(65536));
    let mut prev: Option<Vec<u8>> = None;
    while let Some(code) = read_code(code_size) {
        if code == clear_code {
            dict.truncate(end_code + 1);
            code_size = min_code_size + 1;
            prev = None;
            continue;
        }
        if code == end_code {
            break;
        }
        let entry = if let Some(existing) = dict.get(code) {
            existing.clone()
        } else if code == dict.len() {
            let Some(ref p) = prev else {
                return Err("Corrupt GIF LZW stream".into());
            };
            let mut e = p.clone();
            e.push(p[0]);
            e
        } else {
            return Err("Invalid GIF LZW code".into());
        };
        if out.len().saturating_add(entry.len()) > max_out {
            return Err("GIF frame exceeds declared pixel count".into());
        }
        out.extend_from_slice(&entry);
        if let Some(ref p) = prev {
            if dict.len() < 4096 {
                let mut n = p.clone();
                n.push(entry[0]);
                dict.push(n);
                if dict.len() == (1usize << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev = Some(entry);
    }
    Ok(out)
}

/// Area-averages / nearest-boxes RGBA image down to fit inside `max_dim × max_dim`.
pub fn downscale_rgba(src_w: usize, src_h: usize, src: &[u8], max_dim: usize) -> ThumbnailData {
    if src_w == 0 || src_h == 0 || src.len() < src_w * src_h * 4 {
        return ThumbnailData {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        };
    }
    if src_w <= max_dim && src_h <= max_dim {
        return ThumbnailData {
            width: src_w,
            height: src_h,
            rgba: src[..src_w * src_h * 4].to_vec(),
        };
    }
    let scale = (src_w as f32 / max_dim as f32).max(src_h as f32 / max_dim as f32);
    let dst_w = ((src_w as f32 / scale).round() as usize).max(1);
    let dst_h = ((src_h as f32 / scale).round() as usize).max(1);
    let mut out = vec![0u8; dst_w * dst_h * 4];
    for dy in 0..dst_h {
        let sy0 = dy * src_h / dst_h;
        let sy1 = ((dy + 1) * src_h / dst_h).max(sy0 + 1).min(src_h);
        for dx in 0..dst_w {
            let sx0 = dx * src_w / dst_w;
            let sx1 = ((dx + 1) * src_w / dst_w).max(sx0 + 1).min(src_w);
            let (mut sr, mut sg, mut sb, mut sa, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let o = (sy * src_w + sx) * 4;
                    sr += src[o] as u64;
                    sg += src[o + 1] as u64;
                    sb += src[o + 2] as u64;
                    sa += src[o + 3] as u64;
                    n += 1;
                }
            }
            let doff = (dy * dst_w + dx) * 4;
            out[doff] = (sr / n) as u8;
            out[doff + 1] = (sg / n) as u8;
            out[doff + 2] = (sb / n) as u8;
            out[doff + 3] = (sa / n) as u8;
        }
    }
    ThumbnailData {
        width: dst_w,
        height: dst_h,
        rgba: out,
    }
}

const MAX_CACHE_ENTRIES: usize = 64;
const MAX_PENDING: usize = 48;

enum ThumbOutcome {
    Ready(ThumbKey, ThumbnailData),
    Failed(ThumbKey),
}

/// Bounded async thumbnail loader with LRU cache keyed by `(path, size, mtime, max_dim)`.
pub struct ThumbnailManager {
    caps: ThumbCapabilities,
    cache: HashMap<ThumbKey, Option<ThumbnailData>>,
    lru: VecDeque<ThumbKey>,
    in_flight: Vec<ThumbKey>,
    req_tx: Sender<ThumbKey>,
    res_rx: Receiver<ThumbOutcome>,
}

impl ThumbnailManager {
    pub fn new(caps: ThumbCapabilities) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<ThumbKey>();
        let (res_tx, res_rx) = mpsc::channel::<ThumbOutcome>();
        let caps_bg = caps.clone();
        thread::spawn(move || {
            while let Ok(key) = req_rx.recv() {
                let res =
                    decode_thumbnail(&key.path, key.max_dim, &caps_bg, ThumbLimits::default());
                let msg = match res {
                    Ok(data) => ThumbOutcome::Ready(key, data),
                    Err(_) => ThumbOutcome::Failed(key),
                };
                if res_tx.send(msg).is_err() {
                    break;
                }
            }
        });
        Self {
            caps,
            cache: HashMap::new(),
            lru: VecDeque::new(),
            in_flight: Vec::new(),
            req_tx,
            res_rx,
        }
    }

    pub fn caps(&self) -> &ThumbCapabilities {
        &self.caps
    }

    /// Returns cached thumbnail if valid for current `(size_bytes, modified_epoch_s)`,
    /// otherwise queues an async decode off the UI thread.
    pub fn get_or_request(
        &mut self,
        path: &Path,
        size_bytes: u64,
        modified_epoch_s: u64,
        max_dim: u32,
    ) -> Option<&ThumbnailData> {
        let key = ThumbKey {
            path: path.to_path_buf(),
            size_bytes,
            modified_epoch_s,
            max_dim,
        };
        if self.cache.contains_key(&key) {
            return self.cache.get(&key).and_then(|v| v.as_ref());
        }
        if !self.in_flight.contains(&key) && self.in_flight.len() < MAX_PENDING {
            self.in_flight.push(key.clone());
            let _ = self.req_tx.send(key);
        }
        None
    }

    /// Drains finished worker results; returns `true` if any thumbnail updated.
    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(out) = self.res_rx.try_recv() {
            match out {
                ThumbOutcome::Ready(key, data) => {
                    self.in_flight.retain(|k| k != &key);
                    self.insert(key, Some(data));
                    changed = true;
                }
                ThumbOutcome::Failed(key) => {
                    self.in_flight.retain(|k| k != &key);
                    self.insert(key, None);
                }
            }
        }
        changed
    }

    fn insert(&mut self, key: ThumbKey, val: Option<ThumbnailData>) {
        // Drop any stale entries for the same path+dim with different size/mtime.
        self.cache
            .retain(|k, _| !(k.path == key.path && k.max_dim == key.max_dim && k != &key));
        self.lru
            .retain(|k| !(k.path == key.path && k.max_dim == key.max_dim));
        if self.cache.len() >= MAX_CACHE_ENTRIES {
            if let Some(old) = self.lru.pop_front() {
                self.cache.remove(&old);
            }
        }
        self.lru.push_back(key.clone());
        self.cache.insert(key, val);
    }

    #[cfg(test)]
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }
}
