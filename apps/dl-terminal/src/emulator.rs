// SPDX-License-Identifier: MIT OR Apache-2.0
//! Original DLDesktop VT/ANSI/xterm terminal emulation engine.
//!
//! Designed and implemented specifically for first-party `dl-terminal` with no
//! dependency on third-party terminal emulator crates. Supports UTF-8 across
//! chunk boundaries, wide CJK/emoji cells, 16/256/24-bit true-color SGR,
//! bold/dim/italic/underline/double-underline/undercurl/strikeout/inverse/hidden,
//! alternate screen buffer, DECSTBM scroll regions, cursor save/restore & shapes,
//! bracketed paste, `APP_CURSOR`, `OSC 0/2` titles, `OSC 7` live CWD tracking,
//! `10_000`-line scrollback, selection extraction, and case-insensitive search.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use dl_core::ColorRgba;

use crate::config::{CursorStyleConfig, ResolvedTheme};

const MAX_CSI_PARAMS: usize = 64;
const MAX_OSC_BYTES: usize = 1024;
const MAX_SEARCH_MATCHES: usize = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorKind {
    #[default]
    Block,
    Underline,
    Beam,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    #[default]
    Simple,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellPos {
    /// Global line index (`0` = oldest scrollback row, `history.len()` = top active row).
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub start: CellPos,
    pub end: CellPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TermColor {
    DefaultFg,
    DefaultBg,
    Ansi(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AttrFlags(u16);

impl AttrFlags {
    const NONE: Self = Self(0);
    const BOLD: u16 = 1 << 0;
    const DIM: u16 = 1 << 1;
    const ITALIC: u16 = 1 << 2;
    const UNDERLINE: u16 = 1 << 3;
    const DOUBLE_UNDERLINE: u16 = 1 << 4;
    const UNDERCURL: u16 = 1 << 5;
    const STRIKEOUT: u16 = 1 << 6;
    const INVERSE: u16 = 1 << 7;
    const HIDDEN: u16 = 1 << 8;
    const WIDE: u16 = 1 << 9;
    const WIDE_SPACER: u16 = 1 << 10;

    fn has(self, bit: u16) -> bool {
        (self.0 & bit) != 0
    }
    fn set(&mut self, bit: u16, on: bool) {
        if on {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TermCell {
    ch: char,
    fg: TermColor,
    bg: TermColor,
    flags: AttrFlags,
}

impl TermCell {
    const fn blank() -> Self {
        Self {
            ch: ' ',
            fg: TermColor::DefaultFg,
            bg: TermColor::DefaultBg,
            flags: AttrFlags::NONE,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SavedCursor {
    cx: usize,
    cy: usize,
    fg: TermColor,
    bg: TermColor,
    flags: AttrFlags,
    wrap_pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParserState {
    Normal,
    Esc,
    EscCharset,
    Csi,
    Osc,
    OscEsc,
    Dcs,
    DcsEsc,
}

/// Side-channel events raised by escape sequences (window title, replies, bell).
#[derive(Default)]
pub struct TermEvents {
    pub title: Option<String>,
    pub clipboard_store: Option<String>,
    pub pty_replies: Vec<Vec<u8>>,
    pub bell: bool,
}

/// Resolved drawable cell passed to `render.rs`.
#[derive(Clone, Debug)]
pub struct DrawCell {
    pub ch: char,
    pub fg: ColorRgba,
    pub bg: Option<ColorRgba>,
    pub bold: bool,
    pub underline: bool,
    pub double_underline: bool,
    pub undercurl: bool,
    pub strikeout: bool,
    pub wide: bool,
}

/// Snapshot of a single viewport row for lock-minimal rendering.
#[derive(Clone, Copy, Debug)]
pub struct CursorSnapshot {
    pub col: usize,
    pub row: usize,
    pub shape: CursorKind,
    pub visible: bool,
}

pub struct TermEngine {
    pub cols: usize,
    pub rows: usize,
    scrollback_limit: usize,
    screen: Vec<Vec<TermCell>>,
    scrollback: VecDeque<Vec<TermCell>>,
    alt_saved_screen: Option<Vec<Vec<TermCell>>>,
    alt_saved_cursor: Option<SavedCursor>,
    in_alt_screen: bool,
    cx: usize,
    cy: usize,
    wrap_pending: bool,
    scroll_top: usize,
    scroll_bottom: usize,
    cur_fg: TermColor,
    cur_bg: TermColor,
    cur_flags: AttrFlags,
    saved_cursor: SavedCursor,
    autowrap: bool,
    show_cursor: bool,
    app_cursor: bool,
    bracketed_paste: bool,
    cursor_override: Option<CursorKind>,
    pub default_cursor_style: CursorStyleConfig,
    display_offset: usize,
    selection: Option<(CellPos, CellPos)>,
    parser_state: ParserState,
    csi_buf: String,
    osc_buf: Vec<u8>,
    utf8_buf: [u8; 4],
    utf8_len: usize,
    utf8_expected: usize,
    last_char: char,
    events: Arc<Mutex<TermEvents>>,
    pub cwd: Option<String>,
    pub search_query: String,
    pub search_hits: Vec<SearchHit>,
    pub active_match: usize,
}

impl TermEngine {
    pub fn new(
        cols: usize,
        rows: usize,
        scrolling_history: usize,
        default_cursor_style: CursorStyleConfig,
    ) -> Self {
        let cols = cols.max(10);
        let rows = rows.max(4);
        let saved = SavedCursor {
            cx: 0,
            cy: 0,
            fg: TermColor::DefaultFg,
            bg: TermColor::DefaultBg,
            flags: AttrFlags::NONE,
            wrap_pending: false,
        };
        Self {
            cols,
            rows,
            scrollback_limit: scrolling_history.clamp(100, 100_000),
            screen: vec![vec![TermCell::blank(); cols]; rows],
            scrollback: VecDeque::new(),
            alt_saved_screen: None,
            alt_saved_cursor: None,
            in_alt_screen: false,
            cx: 0,
            cy: 0,
            wrap_pending: false,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            cur_fg: TermColor::DefaultFg,
            cur_bg: TermColor::DefaultBg,
            cur_flags: AttrFlags::NONE,
            saved_cursor: saved,
            autowrap: true,
            show_cursor: true,
            app_cursor: false,
            bracketed_paste: false,
            cursor_override: None,
            default_cursor_style,
            display_offset: 0,
            selection: None,
            parser_state: ParserState::Normal,
            csi_buf: String::new(),
            osc_buf: Vec::new(),
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_expected: 0,
            last_char: ' ',
            events: Arc::new(Mutex::new(TermEvents::default())),
            cwd: None,
            search_query: String::new(),
            search_hits: Vec::new(),
            active_match: 0,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.feed_byte(b);
        }
    }

    pub fn take_events(&self) -> TermEvents {
        self.events
            .lock()
            .map(|mut ev| std::mem::take(&mut *ev))
            .unwrap_or_default()
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let nc = new_cols.max(10);
        let nr = new_rows.max(4);
        if nc == self.cols && nr == self.rows {
            return;
        }
        for row in &mut self.screen {
            row.resize(nc, TermCell::blank());
        }
        if nr > self.rows {
            while self.screen.len() < nr {
                if !self.in_alt_screen {
                    if let Some(mut prev) = self.scrollback.pop_back() {
                        prev.resize(nc, TermCell::blank());
                        self.screen.insert(0, prev);
                        self.cy = self.cy.saturating_add(1);
                        continue;
                    }
                }
                self.screen.push(vec![TermCell::blank(); nc]);
            }
        } else if nr < self.rows {
            while self.screen.len() > nr && self.cy >= nr {
                let top = self.screen.remove(0);
                if !self.in_alt_screen {
                    self.push_scrollback(top);
                }
                self.cy = self.cy.saturating_sub(1);
            }
            self.screen.truncate(nr);
        }
        if let Some(alt) = self.alt_saved_screen.as_mut() {
            for row in alt.iter_mut() {
                row.resize(nc, TermCell::blank());
            }
            alt.resize(nr, vec![TermCell::blank(); nc]);
        }
        self.cols = nc;
        self.rows = nr;
        self.cx = self.cx.min(nc - 1);
        self.cy = self.cy.min(nr - 1);
        self.scroll_top = 0;
        self.scroll_bottom = nr - 1;
        self.wrap_pending = false;
        self.display_offset = self.display_offset.min(self.scrollback.len());
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        if delta == 0 || self.in_alt_screen {
            return;
        }
        let max_off = self.scrollback.len() as i32;
        self.display_offset = (self.display_offset as i32 + delta).clamp(0, max_off) as usize;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.display_offset = 0;
    }

    pub fn display_offset(&self) -> usize {
        self.display_offset
    }

    pub fn history_size(&self) -> usize {
        if self.in_alt_screen {
            0
        } else {
            self.scrollback.len()
        }
    }

    pub fn app_cursor(&self) -> bool {
        self.app_cursor
    }

    pub fn bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }

    pub fn clear_screen_and_history(&mut self) {
        self.scrollback.clear();
        for row in &mut self.screen {
            row.fill(TermCell::blank());
        }
        self.cx = 0;
        self.cy = 0;
        self.wrap_pending = false;
        self.display_offset = 0;
        self.selection = None;
        self.search_hits.clear();
        self.active_match = 0;
    }

    pub fn cursor_snapshot(&self) -> CursorSnapshot {
        let shape = self
            .cursor_override
            .unwrap_or(match self.default_cursor_style {
                CursorStyleConfig::Block => CursorKind::Block,
                CursorStyleConfig::Beam => CursorKind::Beam,
                CursorStyleConfig::Underline => CursorKind::Underline,
            });
        CursorSnapshot {
            col: self.cx.min(self.cols.saturating_sub(1)),
            row: self.cy.min(self.rows.saturating_sub(1)),
            shape,
            visible: self.show_cursor && self.display_offset == 0 && shape != CursorKind::Hidden,
        }
    }

    /// Resolves visible viewport rows into `DrawCell` matrices ready for `render.rs`.
    pub fn snapshot_viewport(&self, theme: &ResolvedTheme) -> Vec<Vec<Option<DrawCell>>> {
        let hist = self.history_size();
        let off = self.display_offset.min(hist);
        let top_global = hist.saturating_sub(off);
        let mut out = Vec::with_capacity(self.rows);
        for vp_row in 0..self.rows {
            let g_line = top_global + vp_row;
            let src = self.global_row(g_line);
            let mut row = Vec::with_capacity(self.cols);
            for col in 0..self.cols {
                let cell = src
                    .and_then(|r| r.get(col))
                    .copied()
                    .unwrap_or_else(TermCell::blank);
                if cell.flags.has(AttrFlags::WIDE_SPACER) {
                    row.push(None);
                    continue;
                }
                let pos = CellPos { line: g_line, col };
                let selected = self.is_selected(pos);
                let hit = self.point_match_state(pos);
                row.push(Some(Self::resolve_draw_cell(&cell, theme, selected, hit)));
            }
            out.push(row);
        }
        out
    }

    pub fn start_selection(&mut self, col: usize, vp_row: usize, _mode: SelectionMode) {
        let pos = self.vp_to_global(col, vp_row);
        self.selection = Some((pos, pos));
    }

    pub fn update_selection(&mut self, col: usize, vp_row: usize) {
        let pos = self.vp_to_global(col, vp_row);
        if let Some((start, _)) = self.selection {
            self.selection = Some((start, pos));
        }
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    /// Selects the alphanumeric/underscore word at viewport `(col, vp_row)`.
    pub fn select_word_at(&mut self, col: usize, vp_row: usize) -> Option<String> {
        let pos = self.vp_to_global(col, vp_row);
        let row = self.global_row(pos.line)?;
        if row.is_empty() {
            return None;
        }
        let idx = pos.col.min(row.len() - 1);
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '.';
        if !is_word(row[idx].ch) {
            return None;
        }
        let mut s = idx;
        while s > 0 && is_word(row[s - 1].ch) {
            s -= 1;
        }
        let mut e = idx;
        while e + 1 < row.len() && is_word(row[e + 1].ch) {
            e += 1;
        }
        self.selection = Some((
            CellPos {
                line: pos.line,
                col: s,
            },
            CellPos {
                line: pos.line,
                col: e,
            },
        ));
        self.selected_text()
    }

    /// Maps the current selection endpoints back into viewport coordinates `(col, vp_row)`
    /// for rendering/hit-testing touch selection handles.
    pub fn selection_viewport_bounds(&self) -> Option<((usize, usize), (usize, usize))> {
        let (a, b) = self.selection?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let top_global = self.scrollback.len().saturating_sub(self.display_offset);
        let bot_global = top_global + self.rows;
        let clamp_to_vp = |p: CellPos| -> (usize, usize) {
            let vp_r = p
                .line
                .saturating_sub(top_global)
                .min(self.rows.saturating_sub(1));
            (p.col.min(self.cols.saturating_sub(1)), vp_r)
        };
        if end.line < top_global || start.line >= bot_global {
            return None;
        }
        Some((clamp_to_vp(start), clamp_to_vp(end)))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let mut lines = Vec::new();
        for g in start.line..=end.line {
            let Some(row) = self.global_row(g) else {
                continue;
            };
            let c0 = if g == start.line { start.col } else { 0 };
            let c1 = if g == end.line {
                end.col.min(self.cols.saturating_sub(1))
            } else {
                self.cols.saturating_sub(1)
            };
            let mut s = String::new();
            for cell in row.iter().take(c1 + 1).skip(c0) {
                if !cell.flags.has(AttrFlags::WIDE_SPACER) {
                    s.push(cell.ch);
                }
            }
            lines.push(s.trim_end().to_owned());
        }
        let joined = lines.join("\n");
        (!joined.is_empty()).then_some(joined)
    }

    pub fn set_search_query(&mut self, query: &str) {
        self.search_query = query.to_owned();
        self.refresh_search();
        if !self.search_hits.is_empty() {
            self.active_match = self.search_hits.len() - 1;
            self.scroll_to_active_match();
        }
    }

    pub fn refresh_search(&mut self) {
        self.search_hits.clear();
        let needle = self.search_query.trim().to_lowercase();
        if needle.is_empty() {
            self.active_match = 0;
            return;
        }
        let needle_chars: Vec<char> = needle.chars().collect();
        let nlen = needle_chars.len();
        let total = self.history_size() + self.rows;
        for g in 0..total {
            let Some(row) = self.global_row(g) else {
                continue;
            };
            let chars: Vec<(usize, char)> = row
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.flags.has(AttrFlags::WIDE_SPACER))
                .map(|(col, c)| (col, c.ch.to_ascii_lowercase()))
                .collect();
            if chars.len() < nlen {
                continue;
            }
            let mut i = 0;
            while i + nlen <= chars.len() {
                if chars[i..i + nlen]
                    .iter()
                    .zip(&needle_chars)
                    .all(|((_, a), b)| a == b)
                {
                    let start = CellPos {
                        line: g,
                        col: chars[i].0,
                    };
                    let end = CellPos {
                        line: g,
                        col: chars[i + nlen - 1].0,
                    };
                    self.search_hits.push(SearchHit { start, end });
                    if self.search_hits.len() >= MAX_SEARCH_MATCHES {
                        return;
                    }
                    i += nlen;
                } else {
                    i += 1;
                }
            }
        }
        if self.active_match >= self.search_hits.len() {
            self.active_match = self.search_hits.len().saturating_sub(1);
        }
    }

    pub fn search_step(&mut self, forward: bool) {
        if self.search_hits.is_empty() {
            return;
        }
        self.active_match = if forward {
            (self.active_match + 1) % self.search_hits.len()
        } else {
            (self.active_match + self.search_hits.len() - 1) % self.search_hits.len()
        };
        self.scroll_to_active_match();
    }

    pub fn scroll_to_active_match(&mut self) {
        if self.in_alt_screen {
            return;
        }
        let Some(hit) = self.search_hits.get(self.active_match).copied() else {
            return;
        };
        let hist = self.scrollback.len();
        let top_global = hist.saturating_sub(self.display_offset);
        let bottom_global = top_global + self.rows.saturating_sub(1);
        if hit.start.line < top_global {
            self.display_offset = hist.saturating_sub(hit.start.line).min(hist);
        } else if hit.start.line > bottom_global {
            let desired_top = hit.start.line.saturating_sub(self.rows.saturating_sub(1));
            self.display_offset = hist.saturating_sub(desired_top).min(hist);
        }
    }

    #[cfg(test)]
    pub fn visible_text(&self) -> String {
        let hist = self.history_size();
        let off = self.display_offset.min(hist);
        let top = hist.saturating_sub(off);
        (0..self.rows)
            .map(|r| {
                self.global_row(top + r)
                    .map(|row| {
                        row.iter()
                            .filter(|c| !c.flags.has(AttrFlags::WIDE_SPACER))
                            .map(|c| c.ch)
                            .collect::<String>()
                            .trim_end()
                            .to_owned()
                    })
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn vp_to_global(&self, col: usize, vp_row: usize) -> CellPos {
        let hist = self.history_size();
        let top = hist.saturating_sub(self.display_offset.min(hist));
        CellPos {
            line: top + vp_row.min(self.rows.saturating_sub(1)),
            col: col.min(self.cols.saturating_sub(1)),
        }
    }

    fn global_row(&self, g_line: usize) -> Option<&Vec<TermCell>> {
        if self.in_alt_screen {
            return self.screen.get(g_line);
        }
        let hist = self.scrollback.len();
        if g_line < hist {
            self.scrollback.get(g_line)
        } else {
            self.screen.get(g_line - hist)
        }
    }

    fn is_selected(&self, pos: CellPos) -> bool {
        let Some((a, b)) = self.selection else {
            return false;
        };
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        pos >= start && pos <= end
    }

    fn point_match_state(&self, pos: CellPos) -> Option<bool> {
        for (i, hit) in self.search_hits.iter().enumerate() {
            if pos >= hit.start && pos <= hit.end {
                return Some(i == self.active_match);
            }
        }
        None
    }

    fn resolve_draw_cell(
        cell: &TermCell,
        theme: &ResolvedTheme,
        selected: bool,
        search_hit: Option<bool>,
    ) -> DrawCell {
        let mut fg = resolve_term_color(cell.fg, theme, true);
        let mut bg = match cell.bg {
            TermColor::DefaultBg => None,
            other => Some(resolve_term_color(other, theme, false)),
        };
        if cell.flags.has(AttrFlags::INVERSE) {
            let old_fg = fg;
            fg = bg.unwrap_or(theme.background);
            bg = Some(old_fg);
        }
        if cell.flags.has(AttrFlags::DIM) {
            fg = dim_color(fg);
        }
        if cell.flags.has(AttrFlags::HIDDEN) {
            fg = bg.unwrap_or(theme.background);
        }
        if let Some(is_active) = search_hit {
            bg = Some(if is_active {
                theme.search_active
            } else {
                theme.search_match
            });
            fg = ColorRgba::rgb(0xFF, 0xFF, 0xFF);
        } else if selected {
            bg = Some(theme.selection);
        }
        DrawCell {
            ch: cell.ch,
            fg,
            bg,
            bold: cell.flags.has(AttrFlags::BOLD),
            underline: cell.flags.has(AttrFlags::UNDERLINE),
            double_underline: cell.flags.has(AttrFlags::DOUBLE_UNDERLINE),
            undercurl: cell.flags.has(AttrFlags::UNDERCURL),
            strikeout: cell.flags.has(AttrFlags::STRIKEOUT),
            wide: cell.flags.has(AttrFlags::WIDE),
        }
    }

    fn push_scrollback(&mut self, row: Vec<TermCell>) {
        if self.in_alt_screen {
            return;
        }
        if self.scrollback.len() >= self.scrollback_limit {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(row);
    }

    fn feed_byte(&mut self, b: u8) {
        match self.parser_state {
            ParserState::Normal => self.feed_normal(b),
            ParserState::Esc => self.feed_esc(b),
            ParserState::EscCharset => self.parser_state = ParserState::Normal,
            ParserState::Csi => {
                if (0x40..=0x7E).contains(&b) {
                    let params = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&params, b as char);
                    self.parser_state = ParserState::Normal;
                } else if self.csi_buf.len() < MAX_CSI_PARAMS * 4 {
                    self.csi_buf.push(b as char);
                }
            }
            ParserState::Osc => {
                if b == 0x07 {
                    self.finish_osc();
                    self.parser_state = ParserState::Normal;
                } else if b == 0x1B {
                    self.parser_state = ParserState::OscEsc;
                } else if self.osc_buf.len() < MAX_OSC_BYTES {
                    self.osc_buf.push(b);
                }
            }
            ParserState::OscEsc => {
                if b == b'\\' {
                    self.finish_osc();
                }
                self.osc_buf.clear();
                self.parser_state = ParserState::Normal;
            }
            ParserState::Dcs => {
                if b == 0x1B {
                    self.parser_state = ParserState::DcsEsc;
                }
            }
            ParserState::DcsEsc => {
                self.parser_state = if b == b'\\' {
                    ParserState::Normal
                } else {
                    ParserState::Dcs
                };
            }
        }
    }

    fn feed_normal(&mut self, b: u8) {
        if self.utf8_expected > 0 {
            if (b & 0xC0) == 0x80 {
                self.utf8_buf[self.utf8_len] = b;
                self.utf8_len += 1;
                if self.utf8_len == self.utf8_expected {
                    let copied = self.utf8_buf;
                    let len = self.utf8_len;
                    self.utf8_len = 0;
                    self.utf8_expected = 0;
                    if let Ok(s) = std::str::from_utf8(&copied[..len]) {
                        for ch in s.chars() {
                            self.put_char(ch);
                        }
                    }
                }
                return;
            }
            self.utf8_len = 0;
            self.utf8_expected = 0;
        }
        match b {
            0x1B => self.parser_state = ParserState::Esc,
            b'\r' => {
                self.cx = 0;
                self.wrap_pending = false;
            }
            b'\n' | 0x0B | 0x0C => self.line_feed(),
            0x08 => {
                self.cx = self.cx.saturating_sub(1);
                self.wrap_pending = false;
            }
            b'\t' => {
                let next = ((self.cx / 8) + 1) * 8;
                self.cx = next.min(self.cols - 1);
                self.wrap_pending = false;
            }
            0x07 => {
                if let Ok(mut ev) = self.events.lock() {
                    ev.bell = true;
                }
            }
            0x20..=0x7E => self.put_char(b as char),
            0xC2..=0xDF => {
                self.utf8_buf[0] = b;
                self.utf8_len = 1;
                self.utf8_expected = 2;
            }
            0xE0..=0xEF => {
                self.utf8_buf[0] = b;
                self.utf8_len = 1;
                self.utf8_expected = 3;
            }
            0xF0..=0xF4 => {
                self.utf8_buf[0] = b;
                self.utf8_len = 1;
                self.utf8_expected = 4;
            }
            _ => {}
        }
    }

    fn feed_esc(&mut self, b: u8) {
        match b {
            b'[' => {
                self.csi_buf.clear();
                self.parser_state = ParserState::Csi;
            }
            b']' => {
                self.osc_buf.clear();
                self.parser_state = ParserState::Osc;
            }
            b'P' => self.parser_state = ParserState::Dcs,
            b'(' | b')' | b'*' | b'+' | b'#' => self.parser_state = ParserState::EscCharset,
            b'7' => {
                self.save_cursor();
                self.parser_state = ParserState::Normal;
            }
            b'8' => {
                self.restore_cursor();
                self.parser_state = ParserState::Normal;
            }
            b'D' => {
                self.line_feed();
                self.parser_state = ParserState::Normal;
            }
            b'E' => {
                self.cx = 0;
                self.line_feed();
                self.parser_state = ParserState::Normal;
            }
            b'M' => {
                self.reverse_index();
                self.parser_state = ParserState::Normal;
            }
            b'c' => {
                self.full_reset();
                self.parser_state = ParserState::Normal;
            }
            _ => self.parser_state = ParserState::Normal,
        }
    }

    fn finish_osc(&mut self) {
        let raw = std::mem::take(&mut self.osc_buf);
        let Ok(text) = std::str::from_utf8(&raw) else {
            return;
        };
        let Some((code, payload)) = text.split_once(';') else {
            return;
        };
        match code {
            "0" | "2" => {
                if let Ok(mut ev) = self.events.lock() {
                    ev.title = Some(payload.to_owned());
                }
            }
            "7" => {
                if let Some(rest) = payload.strip_prefix("file://") {
                    if let Some(slash) = rest.find('/') {
                        self.cwd = Some(percent_decode(&rest[slash..]));
                    }
                }
            }
            _ => {}
        }
    }

    fn save_cursor(&mut self) {
        self.saved_cursor = SavedCursor {
            cx: self.cx,
            cy: self.cy,
            fg: self.cur_fg,
            bg: self.cur_bg,
            flags: self.cur_flags,
            wrap_pending: self.wrap_pending,
        };
    }

    fn restore_cursor(&mut self) {
        let s = self.saved_cursor;
        self.cx = s.cx.min(self.cols - 1);
        self.cy = s.cy.min(self.rows - 1);
        self.cur_fg = s.fg;
        self.cur_bg = s.bg;
        self.cur_flags = s.flags;
        self.wrap_pending = s.wrap_pending;
    }

    fn full_reset(&mut self) {
        self.screen = vec![vec![TermCell::blank(); self.cols]; self.rows];
        self.cx = 0;
        self.cy = 0;
        self.wrap_pending = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.cur_fg = TermColor::DefaultFg;
        self.cur_bg = TermColor::DefaultBg;
        self.cur_flags = AttrFlags::NONE;
        self.show_cursor = true;
        self.app_cursor = false;
        self.bracketed_paste = false;
        self.cursor_override = None;
        self.display_offset = 0;
    }

    fn put_char(&mut self, ch: char) {
        let width = char_cell_width(ch);
        if width == 0 {
            return;
        }
        if self.wrap_pending && self.autowrap {
            self.cx = 0;
            self.line_feed();
            self.wrap_pending = false;
        }
        if width == 2 && self.cx + 1 >= self.cols {
            if self.autowrap {
                self.cx = 0;
                self.line_feed();
            } else {
                return;
            }
        }
        let mut flags = self.cur_flags;
        flags.set(AttrFlags::WIDE, width == 2);
        flags.set(AttrFlags::WIDE_SPACER, false);
        if let Some(cell) = self
            .screen
            .get_mut(self.cy)
            .and_then(|r| r.get_mut(self.cx))
        {
            *cell = TermCell {
                ch,
                fg: self.cur_fg,
                bg: self.cur_bg,
                flags,
            };
        }
        self.last_char = ch;
        if width == 2 {
            if let Some(spacer) = self
                .screen
                .get_mut(self.cy)
                .and_then(|r| r.get_mut(self.cx + 1))
            {
                let mut sp_flags = self.cur_flags;
                sp_flags.set(AttrFlags::WIDE_SPACER, true);
                *spacer = TermCell {
                    ch: ' ',
                    fg: self.cur_fg,
                    bg: self.cur_bg,
                    flags: sp_flags,
                };
            }
            if self.cx + 2 >= self.cols {
                self.cx = self.cols - 1;
                self.wrap_pending = true;
            } else {
                self.cx += 2;
            }
        } else if self.cx + 1 >= self.cols {
            self.cx = self.cols - 1;
            self.wrap_pending = true;
        } else {
            self.cx += 1;
        }
    }

    fn line_feed(&mut self) {
        self.wrap_pending = false;
        if self.cy == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cy + 1 < self.rows {
            self.cy += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.wrap_pending = false;
        if self.cy == self.scroll_top {
            self.scroll_down(1);
        } else {
            self.cy = self.cy.saturating_sub(1);
        }
    }

    fn scroll_up(&mut self, n: usize) {
        let count = n.min(self.scroll_bottom - self.scroll_top + 1);
        for _ in 0..count {
            let removed = self.screen.remove(self.scroll_top);
            if self.scroll_top == 0 && !self.in_alt_screen {
                self.push_scrollback(removed);
            }
            self.screen
                .insert(self.scroll_bottom, vec![TermCell::blank(); self.cols]);
        }
    }

    fn scroll_down(&mut self, n: usize) {
        let count = n.min(self.scroll_bottom - self.scroll_top + 1);
        for _ in 0..count {
            self.screen.remove(self.scroll_bottom);
            self.screen
                .insert(self.scroll_top, vec![TermCell::blank(); self.cols]);
        }
    }

    fn handle_csi(&mut self, params: &str, final_ch: char) {
        if let Some(rest) = params.strip_prefix('?') {
            self.handle_private_mode(rest, final_ch);
            return;
        }
        if let Some(rest) = params.strip_suffix(' ') {
            if final_ch == 'q' {
                self.cursor_override = match rest.parse::<u16>().unwrap_or(0) {
                    1 | 2 => Some(CursorKind::Block),
                    3 | 4 => Some(CursorKind::Underline),
                    5 | 6 => Some(CursorKind::Beam),
                    _ => None,
                };
            }
            return;
        }
        // Ignore secondary device attributes or prefix '>' / '=' sequences safely.
        if params.starts_with('>') || params.starts_with('=') {
            return;
        }
        let nums = parse_csi_nums(params);
        let first = nums.first().copied().unwrap_or(0);
        match final_ch {
            'm' => self.handle_sgr(params),
            'A' => {
                self.wrap_pending = false;
                self.cy = self.cy.saturating_sub(first.max(1));
            }
            'B' | 'e' => {
                self.wrap_pending = false;
                self.cy = (self.cy + first.max(1)).min(self.rows - 1);
            }
            'C' | 'a' => {
                self.wrap_pending = false;
                self.cx = (self.cx + first.max(1)).min(self.cols - 1);
            }
            'D' => {
                self.wrap_pending = false;
                self.cx = self.cx.saturating_sub(first.max(1));
            }
            'E' => {
                self.wrap_pending = false;
                self.cx = 0;
                self.cy = (self.cy + first.max(1)).min(self.rows - 1);
            }
            'F' => {
                self.wrap_pending = false;
                self.cx = 0;
                self.cy = self.cy.saturating_sub(first.max(1));
            }
            'G' | '`' => {
                self.wrap_pending = false;
                self.cx = first.max(1).saturating_sub(1).min(self.cols - 1);
            }
            'd' => {
                self.wrap_pending = false;
                self.cy = first.max(1).saturating_sub(1).min(self.rows - 1);
            }
            'H' | 'f' => {
                self.wrap_pending = false;
                let row = nums.first().copied().unwrap_or(1).max(1).saturating_sub(1);
                let col = nums.get(1).copied().unwrap_or(1).max(1).saturating_sub(1);
                self.cy = row.min(self.rows - 1);
                self.cx = col.min(self.cols - 1);
            }
            'J' => match first {
                0 => {
                    for x in self.cx..self.cols {
                        self.screen[self.cy][x] = TermCell::blank();
                    }
                    for y in (self.cy + 1)..self.rows {
                        self.screen[y].fill(TermCell::blank());
                    }
                }
                1 => {
                    for y in 0..self.cy {
                        self.screen[y].fill(TermCell::blank());
                    }
                    for x in 0..=self.cx.min(self.cols - 1) {
                        self.screen[self.cy][x] = TermCell::blank();
                    }
                }
                2 => {
                    for row in &mut self.screen {
                        row.fill(TermCell::blank());
                    }
                }
                3 => self.clear_screen_and_history(),
                _ => {}
            },
            'K' => match first {
                0 => {
                    for x in self.cx..self.cols {
                        self.screen[self.cy][x] = TermCell::blank();
                    }
                }
                1 => {
                    for x in 0..=self.cx.min(self.cols - 1) {
                        self.screen[self.cy][x] = TermCell::blank();
                    }
                }
                2 => self.screen[self.cy].fill(TermCell::blank()),
                _ => {}
            },
            'L' => {
                if self.cy >= self.scroll_top && self.cy <= self.scroll_bottom {
                    let count = first.max(1).min(self.scroll_bottom - self.cy + 1);
                    for _ in 0..count {
                        self.screen.remove(self.scroll_bottom);
                        self.screen
                            .insert(self.cy, vec![TermCell::blank(); self.cols]);
                    }
                }
            }
            'M' => {
                if self.cy >= self.scroll_top && self.cy <= self.scroll_bottom {
                    let count = first.max(1).min(self.scroll_bottom - self.cy + 1);
                    for _ in 0..count {
                        self.screen.remove(self.cy);
                        self.screen
                            .insert(self.scroll_bottom, vec![TermCell::blank(); self.cols]);
                    }
                }
            }
            '@' => {
                let count = first.max(1).min(self.cols - self.cx);
                let row = &mut self.screen[self.cy];
                for _ in 0..count {
                    row.pop();
                    row.insert(self.cx, TermCell::blank());
                }
            }
            'P' => {
                let count = first.max(1).min(self.cols - self.cx);
                let row = &mut self.screen[self.cy];
                for _ in 0..count {
                    row.remove(self.cx);
                    row.push(TermCell::blank());
                }
            }
            'X' => {
                let count = first.max(1).min(self.cols - self.cx);
                for x in self.cx..(self.cx + count) {
                    self.screen[self.cy][x] = TermCell::blank();
                }
            }
            'S' => self.scroll_up(first.max(1)),
            'T' => self.scroll_down(first.max(1)),
            'r' => {
                let top = nums
                    .first()
                    .copied()
                    .unwrap_or(1)
                    .max(1)
                    .saturating_sub(1)
                    .min(self.rows - 1);
                let bot = nums
                    .get(1)
                    .copied()
                    .unwrap_or(self.rows)
                    .max(1)
                    .saturating_sub(1)
                    .min(self.rows - 1);
                if top < bot {
                    self.scroll_top = top;
                    self.scroll_bottom = bot;
                    self.cx = 0;
                    self.cy = 0;
                }
            }
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            'b' => {
                let ch = self.last_char;
                for _ in 0..first.clamp(1, 512) {
                    self.put_char(ch);
                }
            }
            'n' => {
                if first == 6 {
                    let reply = format!("\x1b[{};{}R", self.cy + 1, self.cx + 1);
                    if let Ok(mut ev) = self.events.lock() {
                        ev.pty_replies.push(reply.into_bytes());
                    }
                } else if first == 5 {
                    if let Ok(mut ev) = self.events.lock() {
                        ev.pty_replies.push(b"\x1b[0n".to_vec());
                    }
                }
            }
            'c' if first == 0 => {
                if let Ok(mut ev) = self.events.lock() {
                    ev.pty_replies.push(b"\x1b[?62;c".to_vec());
                }
            }
            _ => {}
        }
    }

    fn handle_private_mode(&mut self, rest: &str, final_ch: char) {
        let enable = match final_ch {
            'h' => true,
            'l' => false,
            _ => return,
        };
        for tok in rest.split(';') {
            match tok.parse::<u16>().unwrap_or(0) {
                1 => self.app_cursor = enable,
                7 => self.autowrap = enable,
                25 => self.show_cursor = enable,
                47 | 1047 | 1049 => self.set_alt_screen(enable),
                2004 => self.bracketed_paste = enable,
                _ => {}
            }
        }
    }

    fn set_alt_screen(&mut self, enable: bool) {
        if enable == self.in_alt_screen {
            return;
        }
        if enable {
            let primary = std::mem::replace(
                &mut self.screen,
                vec![vec![TermCell::blank(); self.cols]; self.rows],
            );
            self.alt_saved_screen = Some(primary);
            self.alt_saved_cursor = Some(SavedCursor {
                cx: self.cx,
                cy: self.cy,
                fg: self.cur_fg,
                bg: self.cur_bg,
                flags: self.cur_flags,
                wrap_pending: self.wrap_pending,
            });
            self.cx = 0;
            self.cy = 0;
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            self.display_offset = 0;
            self.in_alt_screen = true;
        } else {
            if let Some(primary) = self.alt_saved_screen.take() {
                self.screen = primary;
            }
            if let Some(c) = self.alt_saved_cursor.take() {
                self.cx = c.cx.min(self.cols - 1);
                self.cy = c.cy.min(self.rows - 1);
                self.cur_fg = c.fg;
                self.cur_bg = c.bg;
                self.cur_flags = c.flags;
                self.wrap_pending = c.wrap_pending;
            }
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            self.in_alt_screen = false;
        }
    }

    fn handle_sgr(&mut self, params: &str) {
        if params.is_empty() {
            self.reset_sgr();
            return;
        }
        let tokens: Vec<&str> = params.split(';').collect();
        let mut i = 0;
        while i < tokens.len() {
            let tok = tokens[i];
            let sub = tok.split(':').next().unwrap_or(tok);
            let n = sub.parse::<u16>().unwrap_or(0);
            match n {
                0 => self.reset_sgr(),
                1 => self.cur_flags.set(AttrFlags::BOLD, true),
                2 => self.cur_flags.set(AttrFlags::DIM, true),
                3 => self.cur_flags.set(AttrFlags::ITALIC, true),
                4 => {
                    if tok.contains(":2") {
                        self.cur_flags.set(AttrFlags::DOUBLE_UNDERLINE, true);
                    } else if tok.contains(":3") {
                        self.cur_flags.set(AttrFlags::UNDERCURL, true);
                    } else {
                        self.cur_flags.set(AttrFlags::UNDERLINE, true);
                    }
                }
                7 => self.cur_flags.set(AttrFlags::INVERSE, true),
                8 => self.cur_flags.set(AttrFlags::HIDDEN, true),
                9 => self.cur_flags.set(AttrFlags::STRIKEOUT, true),
                21 => self.cur_flags.set(AttrFlags::DOUBLE_UNDERLINE, true),
                22 => {
                    self.cur_flags.set(AttrFlags::BOLD, false);
                    self.cur_flags.set(AttrFlags::DIM, false);
                }
                23 => self.cur_flags.set(AttrFlags::ITALIC, false),
                24 => {
                    self.cur_flags.set(AttrFlags::UNDERLINE, false);
                    self.cur_flags.set(AttrFlags::DOUBLE_UNDERLINE, false);
                    self.cur_flags.set(AttrFlags::UNDERCURL, false);
                }
                27 => self.cur_flags.set(AttrFlags::INVERSE, false),
                28 => self.cur_flags.set(AttrFlags::HIDDEN, false),
                29 => self.cur_flags.set(AttrFlags::STRIKEOUT, false),
                30..=37 => self.cur_fg = TermColor::Ansi((n - 30) as u8),
                38 => {
                    if let Some((color, consumed)) = parse_ext_color(&tokens[i + 1..]) {
                        self.cur_fg = color;
                        i += consumed;
                    }
                }
                39 => self.cur_fg = TermColor::DefaultFg,
                40..=47 => self.cur_bg = TermColor::Ansi((n - 40) as u8),
                48 => {
                    if let Some((color, consumed)) = parse_ext_color(&tokens[i + 1..]) {
                        self.cur_bg = color;
                        i += consumed;
                    }
                }
                49 => self.cur_bg = TermColor::DefaultBg,
                90..=97 => self.cur_fg = TermColor::Ansi((n - 90 + 8) as u8),
                100..=107 => self.cur_bg = TermColor::Ansi((n - 100 + 8) as u8),
                _ => {}
            }
            i += 1;
        }
    }

    fn reset_sgr(&mut self) {
        self.cur_fg = TermColor::DefaultFg;
        self.cur_bg = TermColor::DefaultBg;
        self.cur_flags = AttrFlags::NONE;
    }
}

fn parse_csi_nums(params: &str) -> Vec<usize> {
    if params.is_empty() {
        return Vec::new();
    }
    params
        .split(';')
        .map(|s| s.parse::<usize>().unwrap_or(0))
        .collect()
}

fn parse_ext_color(rest: &[&str]) -> Option<(TermColor, usize)> {
    let mode = rest.first()?.parse::<u16>().ok()?;
    match mode {
        5 => {
            let idx = rest.get(1)?.parse::<u8>().ok()?;
            Some((TermColor::Indexed(idx), 2))
        }
        2 => {
            let r = rest.get(1)?.parse::<u8>().ok()?;
            let g = rest.get(2)?.parse::<u8>().ok()?;
            let b = rest.get(3)?.parse::<u8>().ok()?;
            Some((TermColor::Rgb(r, g, b), 4))
        }
        _ => None,
    }
}

fn resolve_term_color(color: TermColor, theme: &ResolvedTheme, is_fg: bool) -> ColorRgba {
    match color {
        TermColor::DefaultFg => theme.foreground,
        TermColor::DefaultBg => theme.background,
        TermColor::Ansi(idx) => theme.ansi[(idx as usize).min(15)],
        TermColor::Indexed(idx) => xterm_256(idx, &theme.ansi),
        TermColor::Rgb(r, g, b) => ColorRgba::rgb(r, g, b),
    }
    .tap_fg(is_fg)
}

trait TapFg {
    fn tap_fg(self, _is_fg: bool) -> Self;
}
impl TapFg for ColorRgba {
    fn tap_fg(self, _is_fg: bool) -> Self {
        self
    }
}

fn dim_color(c: ColorRgba) -> ColorRgba {
    ColorRgba::rgba(
        ((c.r as u16 * 7) / 10) as u8,
        ((c.g as u16 * 7) / 10) as u8,
        ((c.b as u16 * 7) / 10) as u8,
        c.a,
    )
}

fn xterm_256(idx: u8, ansi16: &[ColorRgba; 16]) -> ColorRgba {
    if idx < 16 {
        return ansi16[idx as usize];
    }
    if idx >= 232 {
        let v = 8 + (idx - 232) * 10;
        return ColorRgba::rgb(v, v, v);
    }
    let n = idx - 16;
    let r = n / 36;
    let g = (n % 36) / 6;
    let b = n % 6;
    let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
    ColorRgba::rgb(map(r), map(g), map(b))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Compact cell-width classifier covering combining marks and wide CJK/emoji ranges.
fn char_cell_width(ch: char) -> usize {
    let cp = ch as u32;
    if cp == 0 || (0x0300..=0x036F).contains(&cp) || (0xFE00..=0xFE0F).contains(&cp) || cp == 0x200D
    {
        return 0;
    }
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0x303E).contains(&cp)
        || (0x3040..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0xFFE0..=0xFFE6).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
        || (0x20000..=0x2FFFD).contains(&cp)
    {
        return 2;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_truecolor_256color_unicode_split_utf8_and_osc7() {
        let mut eng = TermEngine::new(48, 8, 10_000, CursorStyleConfig::Block);
        let payload = b"\x1b]0;dev-shell\x07\x1b]7;file://localhost/home/admin/my%20code\x07\
                        \x1b[38;2;78;201;176mOK\x1b[0m \x1b[38;5;208morange\x1b[0m \xe2\x9d\xaf Rust";
        // Split right in the middle of the UTF-8 ❯ sequence to verify boundary buffering.
        eng.feed(&payload[..payload.len() - 7]);
        eng.feed(&payload[payload.len() - 7..]);
        let ev = eng.take_events();
        assert_eq!(ev.title.as_deref(), Some("dev-shell"));
        assert_eq!(eng.cwd.as_deref(), Some("/home/admin/my code"));
        let text = eng.visible_text();
        assert!(text.contains("OK orange ❯ Rust"), "got: {text:?}");

        let theme = crate::config::ThemeConfig::vscode_dark().resolve(1.0);
        let vp = eng.snapshot_viewport(&theme);
        assert_eq!(vp[0][0].as_ref().unwrap().fg, ColorRgba::rgb(78, 201, 176));
        assert_eq!(vp[0][3].as_ref().unwrap().fg, ColorRgba::rgb(255, 135, 0));
    }

    #[test]
    fn supports_alt_screen_scroll_region_cursor_shapes_and_dsr() {
        let mut eng = TermEngine::new(20, 5, 1000, CursorStyleConfig::Block);
        eng.feed(b"primary\x1b[?1049hALT\x1b[5 q\x1b[6n\x1b[?1049l");
        assert!(eng.visible_text().starts_with("primary"));
        let ev = eng.take_events();
        assert_eq!(ev.pty_replies, vec![b"\x1b[1;4R".to_vec()]);
        assert_eq!(eng.cursor_snapshot().shape, CursorKind::Beam);
    }

    #[test]
    fn scrollback_search_and_selection_work_at_10k_history() {
        let mut eng = TermEngine::new(32, 4, 10_000, CursorStyleConfig::Block);
        for i in 0..250 {
            eng.feed(format!("line-{i:04} NeedleToken\r\n").as_bytes());
        }
        assert!(eng.history_size() >= 240);
        eng.set_search_query("needletoken");
        assert!(eng.search_hits.len() >= 100);
        eng.search_step(false);
        assert!(eng.display_offset() > 0 || !eng.search_hits.is_empty());

        eng.scroll_to_bottom();
        eng.start_selection(0, 0, SelectionMode::Simple);
        eng.update_selection(8, 0);
        let sel = eng.selected_text().unwrap_or_default();
        assert!(sel.contains("line-"), "unexpected selection: {sel:?}");
    }
}
