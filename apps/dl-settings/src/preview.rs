// SPDX-License-Identifier: MIT OR Apache-2.0
//! Procedural RGBA wallpaper artwork matching DLDesktop's 4 original Horizon
//! and Prism wallpapers (`0..=3`), plus independent box-blur & optical-glass
//! tint compositing for the live Transparency & Blur sample and miniature
//! Desktop Preview.
//!
//! Uses zero external JPEG crates, zero copyrighted imagery, and zero
//! `ColorRgba::rgb/rgba` palette literals (preserves `dl-design` ownership).

use dl_kit::sdk::HLG_EDGE_TINT_INTENSITY;

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [
        lerp_u8(a[0], b[0], t),
        lerp_u8(a[1], b[1], t),
        lerp_u8(a[2], b[2], t),
    ]
}

/// Renders an original RGBA miniature artwork matching `wallpaper_id` (`0..=3`).
pub fn render_wallpaper_rgba(variant: u8, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let rgb = match variant.min(3) {
                // 0: Horizon Day — crisp alpine sky & calm lake reflection
                0 => {
                    let horizon = 0.56 + 0.05 * ((fx * 6.2).sin());
                    if fy < horizon {
                        let sky =
                            mix_rgb([46, 118, 206], [186, 222, 250], (fy / horizon).powf(0.8));
                        let ridge = horizon
                            - 0.14 * (0.5 + 0.5 * ((fx * 5.0 + 0.6).cos()))
                            - 0.04 * ((fx * 13.0).sin().abs());
                        if fy > ridge {
                            mix_rgb([56, 86, 128], [116, 152, 194], (fy - ridge) * 4.5)
                        } else {
                            let sun =
                                1.0 - ((fx - 0.72).powi(2) + (fy - 0.25).powi(2)).sqrt() * 2.2;
                            mix_rgb(sky, [252, 240, 222], sun.clamp(0.0, 0.55))
                        }
                    } else {
                        let wt = (fy - horizon) / (1.0 - horizon).max(0.01);
                        let ripple = 0.08 * ((fy * 48.0 + fx * 6.0).sin());
                        mix_rgb(
                            [104, 158, 212],
                            [24, 58, 108],
                            (wt + ripple).clamp(0.0, 1.0),
                        )
                    }
                }
                // 1: Horizon Dusk — warm twilight horizon & deep indigo water
                1 => {
                    let horizon = 0.55 + 0.04 * ((fx * 5.5 + 0.4).sin());
                    if fy < horizon {
                        let top = mix_rgb([30, 42, 92], [188, 106, 132], fy / horizon);
                        let glow = mix_rgb(top, [246, 168, 114], (fy / horizon).powi(2) * 0.8);
                        let ridge = horizon - 0.12 * (0.5 + 0.5 * ((fx * 6.0 + 1.2).sin()));
                        if fy > ridge {
                            mix_rgb([32, 34, 62], [74, 56, 92], (fy - ridge) * 5.0)
                        } else {
                            glow
                        }
                    } else {
                        let wt = (fy - horizon) / (1.0 - horizon).max(0.01);
                        let sheen =
                            (1.0 - (fx - 0.5).abs() * 2.2).clamp(0.0, 1.0) * (1.0 - wt) * 0.45;
                        let base = mix_rgb([96, 68, 106], [18, 24, 52], wt);
                        mix_rgb(base, [242, 162, 122], sheen)
                    }
                }
                // 2: Prism Dark — deep twilight ribbons
                2 => {
                    let band1 = ((fx * 2.6 + fy * 1.4).sin() * 0.5 + 0.5).powf(2.0);
                    let band2 = ((fx * 1.8 - fy * 2.2 + 1.1).cos() * 0.5 + 0.5).powf(3.0);
                    let base = mix_rgb([16, 20, 42], [68, 42, 126], band1);
                    mix_rgb(base, [56, 146, 224], band2 * 0.65)
                }
                // 3: Prism Light — airy neutral pearl & ice ribbons
                _ => {
                    let band1 = ((fx * 2.4 + fy * 1.3).sin() * 0.5 + 0.5).powf(1.5);
                    let band2 = ((fx * 1.9 - fy * 2.0 + 0.8).cos() * 0.5 + 0.5).powf(2.2);
                    let base = mix_rgb([224, 232, 246], [148, 198, 246], band1 * 0.72);
                    mix_rgb(base, [202, 184, 242], band2 * 0.45)
                }
            };
            let o = (y * w + x) * 4;
            out[o] = rgb[0];
            out[o + 1] = rgb[1];
            out[o + 2] = rgb[2];
            out[o + 3] = 255;
        }
    }
    out
}

/// Applies separable box blur scaled cleanly by `blur_pct` (`0..=100`).
pub fn apply_box_blur(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 || src.len() < w * h * 4 {
        return src.to_vec();
    }
    let mut tmp = vec![0u8; w * h * 4];
    let mut dst = vec![0u8; w * h * 4];
    // Horizontal pass.
    for y in 0..h {
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for sx in x0..=x1 {
                let o = (y * w + sx) * 4;
                r += src[o] as u32;
                g += src[o + 1] as u32;
                b += src[o + 2] as u32;
                n += 1;
            }
            let o = (y * w + x) * 4;
            tmp[o] = (r / n) as u8;
            tmp[o + 1] = (g / n) as u8;
            tmp[o + 2] = (b / n) as u8;
            tmp[o + 3] = 255;
        }
    }
    // Vertical pass.
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        for x in 0..w {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for sy in y0..=y1 {
                let o = (sy * w + x) * 4;
                r += tmp[o] as u32;
                g += tmp[o + 1] as u32;
                b += tmp[o + 2] as u32;
                n += 1;
            }
            let o = (y * w + x) * 4;
            dst[o] = (r / n) as u8;
            dst[o + 1] = (g / n) as u8;
            dst[o + 2] = (b / n) as u8;
            dst[o + 3] = 255;
        }
    }
    dst
}

/// Renders the live HLG Transparency & Blur sample tile with strictly
/// **independent** `blur_pct` (`0..=100`) and `opacity_pct` (`0..=100`), plus
/// the whisper-cool `HLG_EDGE_TINT_INTENSITY` ice-blue lens tint.
pub fn render_glass_sample_from_rgba(
    base: &[u8],
    blur_enabled: bool,
    blur_pct: u8,
    opacity_pct: u8,
    dark_mode: bool,
    w: usize,
    h: usize,
) -> Vec<u8> {
    let radius = if blur_enabled {
        ((blur_pct.min(100) as f32 / 100.0) * 6.0).round() as usize
    } else {
        0
    };
    let mut px = apply_box_blur(base, w, h, radius);
    let tint_base = if dark_mode {
        [30u8, 34, 44]
    } else {
        [244u8, 248, 252]
    };
    let ice = [232u8, 241, 250];
    let glass_tint = mix_rgb(tint_base, ice, HLG_EDGE_TINT_INTENSITY.clamp(0.0, 1.0));
    let alpha = opacity_pct.min(100) as f32 / 100.0;
    for chunk in px.as_chunks_mut::<4>().0 {
        chunk[0] = lerp_u8(chunk[0], glass_tint[0], alpha);
        chunk[1] = lerp_u8(chunk[1], glass_tint[1], alpha);
        chunk[2] = lerp_u8(chunk[2], glass_tint[2], alpha);
        chunk[3] = 255;
    }
    px
}

pub fn render_glass_sample_rgba(
    wallpaper_id: u8,
    blur_enabled: bool,
    blur_pct: u8,
    opacity_pct: u8,
    dark_mode: bool,
    w: usize,
    h: usize,
) -> Vec<u8> {
    let base = render_wallpaper_rgba(wallpaper_id, w, h);
    render_glass_sample_from_rgba(&base, blur_enabled, blur_pct, opacity_pct, dark_mode, w, h)
}
