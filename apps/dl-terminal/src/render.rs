// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure-Rust VS Code Dark+ terminal cell-grid renderer for `dl-terminal`.
//!
//! Uses `FontAtlas::for_face(FontFace::Mono)` as the zero-allocation fast path
//! for ASCII glyphs and falls back to `dl-ui::TextShaper` (`rustybuzz` +
//! `fontdue`) for Unicode symbols, Nerd Font icons, box drawing, Indic/CJK,
//! and emoji/complex runs.

use std::sync::{Mutex, OnceLock};

use dl_core::{ColorRgba, Rect};
use dl_ui::text_engine::TextShaper;
use dl_ui::{Canvas, FontAtlas, FontFace};

use crate::config::ResolvedTheme;
use crate::emulator::{CursorKind, DrawCell, TermEngine};

pub const PANE_PAD_X: i32 = 10;
pub const PANE_PAD_Y: i32 = 8;

static FALLBACK_SHAPER: OnceLock<Mutex<Option<TextShaper>>> = OnceLock::new();

fn with_shaper<R>(f: impl FnOnce(&mut TextShaper) -> R) -> Option<R> {
    let lock = FALLBACK_SHAPER.get_or_init(|| {
        let mut shaper = TextShaper::with_system_fallbacks();
        // Prefer monospace/Nerd fonts ahead of general UI fallbacks when installed.
        for path in [
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/local/share/fonts/JetBrainsMonoNerdFont-Regular.ttf",
            "/usr/share/fonts/truetype/nerd-fonts/JetBrainsMonoNerdFont-Regular.ttf",
        ] {
            let p = std::path::Path::new(path);
            if p.is_file() {
                let _ = shaper.add_font_file(p);
            }
        }
        Mutex::new((shaper.font_count() > 0).then_some(shaper))
    });
    let mut guard = lock.lock().ok()?;
    let shaper = guard.as_mut()?;
    Some(f(shaper))
}

#[derive(Clone, Copy, Debug)]
pub struct CellMetrics {
    pub font_px: f32,
    pub cell_w: f32,
    pub cell_h: f32,
}

impl CellMetrics {
    pub fn compute_120(
        base_font_px: f32,
        zoom_pct: u16,
        line_spacing: f32,
        scale_120: u32,
    ) -> Self {
        let sf = scale_120.clamp(60, 480) as f32 / 120.0;
        let scaled_base = base_font_px * (zoom_pct as f32 / 100.0);
        let font_px = (scaled_base * sf).round().max(8.0);
        let mono = FontAtlas::for_face(FontFace::Mono);
        let cell_w = mono.measure_width("M", font_px).round().max(6.0);
        let cell_h = (font_px * line_spacing.clamp(1.0, 2.2))
            .round()
            .max(font_px + 2.0);
        Self {
            font_px,
            cell_w,
            cell_h,
        }
    }

    pub fn grid_for_rect_120(self, phys_rect: Rect, scale_120: u32) -> (usize, usize) {
        let pad_x = dl_core::scale_120_to_phys_i32(PANE_PAD_X, scale_120);
        let pad_y = dl_core::scale_120_to_phys_i32(PANE_PAD_Y, scale_120);
        let avail_w = (phys_rect.width as i32 - pad_x * 2).max(40) as f32;
        let avail_h = (phys_rect.height as i32 - pad_y * 2).max(20) as f32;
        let cols = (avail_w / self.cell_w).floor().max(10.0) as usize;
        let rows = (avail_h / self.cell_h).floor().max(4.0) as usize;
        (cols, rows)
    }
}

/// Layout and focus flags passed to `render_pane`.
#[derive(Clone, Copy, Debug)]
pub struct PaneRenderParams<'a> {
    pub phys_rect: Rect,
    pub metrics: CellMetrics,
    pub theme: &'a ResolvedTheme,
    pub scale_120: u32,
    pub focused: bool,
    pub multi_pane: bool,
}

/// Renders one terminal pane onto `canvas`. `params.phys_rect` is in physical pixels.
pub fn render_pane(canvas: &mut Canvas, engine: &TermEngine, params: PaneRenderParams<'_>) {
    let phys_rect = params.phys_rect;
    let metrics = params.metrics;
    let theme = params.theme;
    let sc_120 = params.scale_120.clamp(60, 480);
    let focused = params.focused;
    let multi_pane = params.multi_pane;
    let sf = sc_120 as f32 / 120.0;
    canvas.fill_rect(phys_rect, theme.background);

    let px0 = phys_rect.x + dl_core::scale_120_to_phys_i32(PANE_PAD_X, sc_120);
    let py0 = phys_rect.y + dl_core::scale_120_to_phys_i32(PANE_PAD_Y, sc_120);
    let cols = engine.cols;
    let rows = engine.rows;
    let mono = FontAtlas::for_face(FontFace::Mono);

    let cursor = engine.cursor_snapshot();
    let grid = engine.snapshot_viewport(theme);
    let disp_off = engine.display_offset();
    let show_cursor = cursor.visible;
    let cursor_shape = cursor.shape;
    let cursor_vp = (cursor.row, cursor.col);

    for (r, row_cells) in grid.iter().enumerate() {
        let y = py0 + (r as f32 * metrics.cell_h).round() as i32;
        if y + metrics.cell_h as i32 > phys_rect.bottom() {
            break;
        }

        // Pass 1: cell backgrounds.
        for (c, cell_opt) in row_cells.iter().enumerate() {
            let Some(cell) = cell_opt else { continue };
            if let Some(bg) = cell.bg {
                let x = px0 + (c as f32 * metrics.cell_w).round() as i32;
                let cw = if cell.wide {
                    metrics.cell_w * 2.0
                } else {
                    metrics.cell_w
                };
                canvas.fill_rect(
                    Rect::new(x, y, cw.ceil() as u32, metrics.cell_h.ceil() as u32),
                    bg,
                );
            }
        }

        // Pass 2: text runs (ASCII fast path via FontAtlas, Unicode via TextShaper).
        let mut c = 0usize;
        while c < cols {
            let Some(cell) = row_cells[c].as_ref() else {
                c += 1;
                continue;
            };
            if cell.ch == ' '
                && !cell.underline
                && !cell.double_underline
                && !cell.undercurl
                && !cell.strikeout
            {
                c += 1;
                continue;
            }
            let x = px0 + (c as f32 * metrics.cell_w).round() as i32;
            let is_cursor_cell =
                show_cursor && focused && cursor_shape == CursorKind::Block && cursor_vp == (r, c);
            let fg = if is_cursor_cell {
                theme.cursor_text
            } else if cell.bold {
                ColorRgba::rgba(
                    cell.fg.r.saturating_add(18),
                    cell.fg.g.saturating_add(18),
                    cell.fg.b.saturating_add(18),
                    cell.fg.a,
                )
            } else {
                cell.fg
            };
            let cell_span_w = if cell.wide {
                metrics.cell_w * 2.0
            } else {
                metrics.cell_w
            };

            if is_cursor_cell {
                canvas.fill_rect(
                    Rect::new(
                        x,
                        y,
                        cell_span_w.ceil() as u32,
                        metrics.cell_h.ceil() as u32,
                    ),
                    theme.cursor,
                );
            }

            if cell.ch.is_ascii() && !cell.ch.is_control() && !cell.wide && !is_cursor_cell {
                // Batch contiguous ASCII cells with identical fg & decorations.
                let mut end = c + 1;
                while end < cols {
                    let Some(next) = row_cells[end].as_ref() else {
                        break;
                    };
                    let next_cursor = show_cursor
                        && focused
                        && cursor_shape == CursorKind::Block
                        && cursor_vp == (r, end);
                    if next_cursor
                        || next.wide
                        || !next.ch.is_ascii()
                        || next.ch.is_control()
                        || next.fg != fg
                        || next.underline != cell.underline
                        || next.double_underline != cell.double_underline
                        || next.undercurl != cell.undercurl
                        || next.strikeout != cell.strikeout
                    {
                        break;
                    }
                    end += 1;
                }
                let mut run = String::with_capacity(end - c);
                for cl in row_cells[c..end].iter().flatten() {
                    run.push(cl.ch);
                }
                let trimmed = run.trim_end();
                if !trimmed.is_empty() {
                    let by =
                        mono.centered_text_y(y, metrics.cell_h.round() as u32, metrics.font_px);
                    canvas.draw_text_ttf(x, by, trimmed, fg, FontFace::Mono, metrics.font_px, None);
                }
                draw_decorations(
                    canvas,
                    x,
                    y,
                    ((end - c) as f32 * metrics.cell_w).ceil() as u32,
                    metrics.cell_h,
                    sf,
                    fg,
                    cell,
                );
                c = end;
            } else {
                draw_single_glyph(canvas, &mono, x, y, metrics, cell.ch, fg);
                draw_decorations(
                    canvas,
                    x,
                    y,
                    cell_span_w.ceil() as u32,
                    metrics.cell_h,
                    sf,
                    fg,
                    cell,
                );
                c += if cell.wide { 2 } else { 1 };
            }
        }
    }

    // Draw cursor when on blank cell, unfocused (hollow outline), or beam/underline mode.
    if show_cursor && cursor_vp.0 < rows && cursor_vp.1 < cols {
        let cx = px0 + (cursor_vp.1 as f32 * metrics.cell_w).round() as i32;
        let cy = py0 + (cursor_vp.0 as f32 * metrics.cell_h).round() as i32;
        let cw = metrics.cell_w.ceil() as u32;
        let ch = metrics.cell_h.ceil() as u32;
        if !focused {
            // Hollow cursor outline when pane/window is unfocused.
            let t = (1.0 * sf).round().max(1.0) as u32;
            canvas.fill_rect(Rect::new(cx, cy, cw, t), theme.cursor);
            canvas.fill_rect(
                Rect::new(cx, cy + ch as i32 - t as i32, cw, t),
                theme.cursor,
            );
            canvas.fill_rect(Rect::new(cx, cy, t, ch), theme.cursor);
            canvas.fill_rect(
                Rect::new(cx + cw as i32 - t as i32, cy, t, ch),
                theme.cursor,
            );
        } else {
            let inset = dl_core::scale_120_to_phys_i32(1, sc_120).max(1);
            match cursor_shape {
                CursorKind::Beam => {
                    let bw = (2.0 * sf).round().max(2.0) as u32;
                    canvas.fill_rect(
                        Rect::new(cx, cy + inset, bw, ch.saturating_sub((2 * inset) as u32)),
                        theme.accent,
                    );
                }
                CursorKind::Underline => {
                    let uh = (2.0 * sf).round().max(2.0) as u32;
                    canvas.fill_rect(
                        Rect::new(cx, cy + ch as i32 - uh as i32 - inset, cw, uh),
                        theme.cursor,
                    );
                }
                CursorKind::Block => {
                    let occupied = grid[cursor_vp.0][cursor_vp.1]
                        .as_ref()
                        .is_some_and(|cl| cl.ch != ' ');
                    if !occupied {
                        canvas.fill_rect(
                            Rect::new(cx, cy + inset, cw, ch.saturating_sub((2 * inset) as u32)),
                            theme.cursor,
                        );
                    }
                }
                CursorKind::Hidden => {}
            }
        }
    }

    // Subtle scrollback thumb when scrolled into history.
    let hist = engine.history_size();
    if hist > 0 && disp_off > 0 {
        let track_pad = dl_core::scale_120_to_phys_u32(12, sc_120);
        let thumb_margin = dl_core::scale_120_to_phys_i32(6, sc_120);
        let thumb_w = dl_core::scale_120_to_phys_u32(3, sc_120).max(2);
        let track_h = phys_rect.height.saturating_sub(track_pad);
        let total = (hist + rows).max(1) as f32;
        let thumb_h = ((track_h as f32 * rows as f32) / total)
            .max(24.0 * sf)
            .min(track_h as f32) as u32;
        let max_travel = track_h.saturating_sub(thumb_h) as f32;
        let frac = 1.0 - (disp_off.min(hist) as f32 / hist.max(1) as f32);
        let ty = phys_rect.y + thumb_margin + (frac * max_travel).round() as i32;
        canvas.fill_rounded_rect(
            Rect::new(phys_rect.right() - thumb_margin, ty, thumb_w, thumb_h),
            1.5 * sf,
            ColorRgba::rgba(0xFF, 0xFF, 0xFF, 96),
            None,
        );
    }

    // Subtle accent focus frame when multiple split panes are open.
    if multi_pane && focused {
        let t = (1.5 * sf).round().max(1.0) as u32;
        let c = ColorRgba::rgba(theme.accent.r, theme.accent.g, theme.accent.b, 150);
        canvas.fill_rect(Rect::new(phys_rect.x, phys_rect.y, phys_rect.width, t), c);
        canvas.fill_rect(
            Rect::new(
                phys_rect.x,
                phys_rect.bottom() - t as i32,
                phys_rect.width,
                t,
            ),
            c,
        );
        canvas.fill_rect(Rect::new(phys_rect.x, phys_rect.y, t, phys_rect.height), c);
        canvas.fill_rect(
            Rect::new(
                phys_rect.right() - t as i32,
                phys_rect.y,
                t,
                phys_rect.height,
            ),
            c,
        );
    }
}

fn draw_single_glyph(
    canvas: &mut Canvas,
    mono: &FontAtlas,
    x: i32,
    y: i32,
    metrics: CellMetrics,
    ch: char,
    fg: ColorRgba,
) {
    if ch == ' ' || ch == '\0' {
        return;
    }
    if ch.is_ascii() && !ch.is_control() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let by = mono.centered_text_y(y, metrics.cell_h.round() as u32, metrics.font_px);
        canvas.draw_text_ttf(x, by, s, fg, FontFace::Mono, metrics.font_px, None);
        return;
    }
    // Draw common box-drawing characters crisply on pixel boundaries, and delegate
    // Unicode / Nerd Font / Indic / CJK glyphs to DLUI's `TextShaper`.
    if draw_box_drawing_char(canvas, x, y, metrics.cell_w, metrics.cell_h, ch, fg) {
        return;
    }
    let mut buf = [0u8; 4];
    let text = ch.encode_utf8(&mut buf);
    let baseline = y + (metrics.cell_h * 0.78).round() as i32;
    let drawn = with_shaper(|shaper| {
        let line = shaper.shape_line(text, metrics.font_px, None, &[]);
        if line.runs.is_empty() {
            return false;
        }
        shaper.draw_shaped_line(canvas, x, baseline, &line, metrics.font_px, fg);
        true
    })
    .unwrap_or(false);
    if !drawn {
        let by = mono.centered_text_y(y, metrics.cell_h.round() as u32, metrics.font_px);
        canvas.draw_text_ttf(x, by, text, fg, FontFace::Mono, metrics.font_px, None);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_decorations(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    width: u32,
    cell_h: f32,
    sf: f32,
    fg: ColorRgba,
    cell: &DrawCell,
) {
    let t = (1.0 * sf).round().max(1.0) as u32;
    if cell.underline || cell.undercurl {
        let uy = y + (cell_h - 2.0 * sf).round() as i32;
        canvas.fill_rect(Rect::new(x, uy, width, t), fg);
    }
    if cell.double_underline {
        let uy = y + (cell_h - 3.0 * sf).round() as i32;
        canvas.fill_rect(Rect::new(x, uy, width, t), fg);
        canvas.fill_rect(Rect::new(x, uy + (2.0 * sf).round() as i32, width, t), fg);
    }
    if cell.strikeout {
        let sy = y + (cell_h * 0.52).round() as i32;
        canvas.fill_rect(Rect::new(x, sy, width, t), fg);
    }
}

fn draw_box_drawing_char(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    cw: f32,
    ch: f32,
    glyph: char,
    color: ColorRgba,
) -> bool {
    let w = cw.ceil() as u32;
    let h = ch.ceil() as u32;
    let mx = x + (w / 2) as i32;
    let my = y + (h / 2) as i32;
    let t = 1u32.max((cw / 8.0).round() as u32);
    match glyph {
        '─' | '━' => canvas.fill_rect(Rect::new(x, my, w, t), color),
        '│' | '┃' => canvas.fill_rect(Rect::new(mx, y, t, h), color),
        '┌' | '╭' => {
            canvas.fill_rect(Rect::new(mx, my, (w / 2) + 1, t), color);
            canvas.fill_rect(Rect::new(mx, my, t, (h / 2) + 1), color);
        }
        '┐' | '╮' => {
            canvas.fill_rect(Rect::new(x, my, (w / 2) + t, t), color);
            canvas.fill_rect(Rect::new(mx, my, t, (h / 2) + 1), color);
        }
        '└' | '╰' => {
            canvas.fill_rect(Rect::new(mx, my, (w / 2) + 1, t), color);
            canvas.fill_rect(Rect::new(mx, y, t, (h / 2) + t), color);
        }
        '┘' | '╯' => {
            canvas.fill_rect(Rect::new(x, my, (w / 2) + t, t), color);
            canvas.fill_rect(Rect::new(mx, y, t, (h / 2) + t), color);
        }
        '├' => {
            canvas.fill_rect(Rect::new(mx, y, t, h), color);
            canvas.fill_rect(Rect::new(mx, my, (w / 2) + 1, t), color);
        }
        '┤' => {
            canvas.fill_rect(Rect::new(mx, y, t, h), color);
            canvas.fill_rect(Rect::new(x, my, (w / 2) + t, t), color);
        }
        '┬' => {
            canvas.fill_rect(Rect::new(x, my, w, t), color);
            canvas.fill_rect(Rect::new(mx, my, t, (h / 2) + 1), color);
        }
        '┴' => {
            canvas.fill_rect(Rect::new(x, my, w, t), color);
            canvas.fill_rect(Rect::new(mx, y, t, (h / 2) + t), color);
        }
        '┼' => {
            canvas.fill_rect(Rect::new(x, my, w, t), color);
            canvas.fill_rect(Rect::new(mx, y, t, h), color);
        }
        _ => return false,
    }
    true
}
