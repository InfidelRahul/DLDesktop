// SPDX-License-Identifier: MIT OR Apache-2.0
//! Lists, grids, sortable data tables, tree views, Kanban columns, timeline items,
//! property lists, and multi-select models.

use std::collections::BTreeSet;

use dl_core::{ColorRgba, Rect};
use dl_ui::{Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
#[allow(deprecated)]
use crate::widgets::{draw_card, sr, HitEntry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableColumn {
    pub title: String,
    pub width_px: u32,
}

/// Multi-select collection model reusable across file lists, grids, and tables.
#[derive(Clone, Debug, Default)]
pub struct SelectionModel {
    selected: BTreeSet<usize>,
}

impl SelectionModel {
    pub fn select_single(&mut self, idx: usize) {
        self.selected.clear();
        self.selected.insert(idx);
    }

    pub fn toggle(&mut self, idx: usize) {
        if !self.selected.remove(&idx) {
            self.selected.insert(idx);
        }
    }

    pub fn clear(&mut self) {
        self.selected.clear();
    }

    pub fn contains(&self, idx: usize) -> bool {
        self.selected.contains(&idx)
    }

    pub fn len(&self) -> usize {
        self.selected.len()
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::DataTableComponent instead."
)]
pub fn draw_data_table(
    canvas: &mut Canvas,
    rect: Rect,
    columns: &[TableColumn],
    rows: &[Vec<String>],
    sort_col: Option<(usize, SortOrder)>,
    selection: &SelectionModel,
    theme: &KitTheme,
) -> Vec<HitEntry<usize>> {
    let s = theme.scale();
    let sf = s as f32;
    draw_card(canvas, rect, 11.0, theme);
    let hdr_h = 30u32;
    let row_h = 34u32;
    let mut hx = rect.x + 10;
    let mut hdr_hits = Vec::with_capacity(columns.len());
    for (ci, col) in columns.iter().enumerate() {
        let cr = Rect::new(hx, rect.y, col.width_px, hdr_h);
        let arrow = match sort_col {
            Some((sc, SortOrder::Ascending)) if sc == ci => " ^",
            Some((sc, SortOrder::Descending)) if sc == ci => " v",
            _ => "",
        };
        let bold = FontAtlas::for_face(FontFace::SansBold);
        let hy = bold.centered_text_y(rect.y * s, hdr_h * s as u32, 11.0 * sf);
        canvas.draw_text_ttf(
            hx * s,
            hy,
            &format!("{}{arrow}", col.title),
            theme.resolved().colors.text.secondary,
            FontFace::SansBold,
            11.0 * sf,
            Some(col.width_px * s as u32),
        );
        hdr_hits.push(HitEntry {
            rect: cr,
            action: ci,
        });
        hx += col.width_px as i32;
    }
    canvas.fill_rect(
        sr(
            Rect::new(
                rect.x + 8,
                rect.y + hdr_h as i32,
                rect.width.saturating_sub(16),
                1,
            ),
            s,
        ),
        theme.divider(),
    );

    let sans = FontAtlas::for_face(FontFace::Sans);
    let mut y = rect.y + hdr_h as i32 + 2;
    for (ri, row) in rows.iter().enumerate() {
        if y + row_h as i32 > rect.bottom() {
            break;
        }
        if selection.contains(ri) {
            let ac = theme.resolved().colors.accent.primary;
            canvas.fill_rounded_rect(
                sr(
                    Rect::new(
                        rect.x + 6,
                        y,
                        rect.width.saturating_sub(12),
                        row_h.saturating_sub(2),
                    ),
                    s,
                ),
                7.0 * sf,
                ColorRgba::rgba(ac.r, ac.g, ac.b, 50),
                None,
            );
        }
        let mut cx = rect.x + 10;
        let cy = sans.centered_text_y(y * s, row_h * s as u32, 11.5 * sf);
        for (ci, col) in columns.iter().enumerate() {
            if let Some(cell) = row.get(ci) {
                canvas.draw_text_ttf(
                    cx * s,
                    cy,
                    cell,
                    theme.resolved().colors.text.primary,
                    FontFace::Sans,
                    11.5 * sf,
                    Some(col.width_px.saturating_sub(6) * s as u32),
                );
            }
            cx += col.width_px as i32;
        }
        y += row_h as i32;
    }
    hdr_hits
}

/// Flattened tree-view item with indentation depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub id: u64,
    pub label: String,
    pub depth: u16,
    pub expanded: bool,
    pub has_children: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineItem {
    pub title: String,
    pub timestamp: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KanbanColumn {
    pub title: String,
    pub cards: Vec<String>,
}
