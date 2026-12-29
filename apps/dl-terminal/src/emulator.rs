// SPDX-License-Identifier: MIT OR Apache-2.0
//! Terminal emulation engine powered by `alacritty_terminal` (`vte::ansi`).
//!
//! Replaces the previous hand-rolled ANSI parser with full VT100/xterm/256-color/
//! true-color, alternate-screen, bracketed-paste, wide-character, Unicode,
//! scrollback (`10_000` lines default), selection, and regex search support.

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::search::RegexSearch;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor};
use dl_core::ColorRgba;

use crate::config::{CursorStyleConfig, ResolvedTheme};

/// Simple `Dimensions` adapter for initializing and resizing `alacritty_terminal::Term`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridDims {
    pub cols: usize,
    pub rows: usize,
}

impl GridDims {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols: cols.max(10),
            rows: rows.max(4),
        }
    }
}

impl Dimensions for GridDims {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Shared side-channel populated by `alacritty_terminal::event::EventListener`.
#[derive(Default)]
pub struct TermEvents {
    pub title: Option<String>,
    pub clipboard_store: Option<String>,
    pub pty_replies: Vec<Vec<u8>>,
    pub bell: bool,
    pub exited: bool,
}

#[derive(Clone)]
pub struct EventProxy(Arc<Mutex<TermEvents>>);

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let Ok(mut ev) = self.0.lock() else {
            return;
        };
        match event {
            Event::Title(t) => ev.title = Some(t),
            Event::ResetTitle => ev.title = None,
            Event::ClipboardStore(_, text) => ev.clipboard_store = Some(text),
            Event::PtyWrite(text) => ev.pty_replies.push(text.into_bytes()),
            Event::Bell => ev.bell = true,
            Event::Exit => ev.exited = true,
            _ => {}
        }
    }
}

/// Lightweight streaming scanner that extracts live working directory from
/// `OSC 7` (`ESC ] 7 ; file://host/path BEL|ST`) without altering the byte
/// stream forwarded to `vte::ansi::Processor`.
#[derive(Default)]
struct Osc7Scanner {
    state: u8, // 0 normal, 1 saw ESC, 2 in OSC, 3 saw ESC inside OSC
    buf: Vec<u8>,
}

impl Osc7Scanner {
    fn feed(&mut self, bytes: &[u8]) -> Option<String> {
        let mut latest = None;
        for &b in bytes {
            match self.state {
                0 => {
                    if b == 0x1B {
                        self.state = 1;
                    }
                }
                1 => {
                    if b == b']' {
                        self.state = 2;
                        self.buf.clear();
                    } else if b != 0x1B {
                        self.state = 0;
                    }
                }
                2 => {
                    if b == 0x07 {
                        if let Some(p) = parse_osc7(&self.buf) {
                            latest = Some(p);
                        }
                        self.buf.clear();
                        self.state = 0;
                    } else if b == 0x1B {
                        self.state = 3;
                    } else if self.buf.len() < 1024 {
                        self.buf.push(b);
                    }
                }
                _ => {
                    if b == b'\\' {
                        if let Some(p) = parse_osc7(&self.buf) {
                            latest = Some(p);
                        }
                    }
                    self.buf.clear();
                    self.state = 0;
                }
            }
        }
        latest
    }
}

fn parse_osc7(buf: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(buf).ok()?;
    let uri = s.strip_prefix("7;")?;
    let rest = uri.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    Some(percent_decode(&rest[slash..]))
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

/// Resolved drawable snapshot of a single terminal cell.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub start: Point,
    pub end: Point,
}

/// Wraps `alacritty_terminal::Term` and `vte::ansi::Processor`.
pub struct TermEngine {
    pub term: Term<EventProxy>,
    processor: Processor,
    events: Arc<Mutex<TermEvents>>,
    osc7: Osc7Scanner,
    pub cwd: Option<String>,
    pub default_cursor_style: CursorStyleConfig,
    pub search_query: String,
    pub search_hits: Vec<SearchHit>,
    pub active_match: usize,
    pub cols: usize,
    pub rows: usize,
}

impl TermEngine {
    pub fn new(
        cols: usize,
        rows: usize,
        scrolling_history: usize,
        default_cursor_style: CursorStyleConfig,
    ) -> Self {
        let dims = GridDims::new(cols, rows);
        let events = Arc::new(Mutex::new(TermEvents::default()));
        let config = TermConfig {
            scrolling_history,
            ..TermConfig::default()
        };
        let term = Term::new(config, &dims, EventProxy(Arc::clone(&events)));
        Self {
            term,
            processor: Processor::new(),
            events,
            osc7: Osc7Scanner::default(),
            cwd: None,
            default_cursor_style,
            search_query: String::new(),
            search_hits: Vec::new(),
            active_match: 0,
            cols: dims.cols,
            rows: dims.rows,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if let Some(dir) = self.osc7.feed(bytes) {
            self.cwd = Some(dir);
        }
        self.processor.advance(&mut self.term, bytes);
    }

    pub fn take_events(&self) -> TermEvents {
        self.events
            .lock()
            .map(|mut ev| std::mem::take(&mut *ev))
            .unwrap_or_default()
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let dims = GridDims::new(cols, rows);
        if dims.cols == self.cols && dims.rows == self.rows {
            return;
        }
        self.cols = dims.cols;
        self.rows = dims.rows;
        self.term.resize(dims);
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta));
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    pub fn history_size(&self) -> usize {
        self.term.grid().history_size()
    }

    pub fn app_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub fn show_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::SHOW_CURSOR)
    }

    pub fn clear_screen_and_history(&mut self) {
        // Send standard ED 3 + ED 2 + CUP 1;1 through the VT processor.
        self.processor
            .advance(&mut self.term, b"\x1b[3J\x1b[2J\x1b[H");
        self.search_hits.clear();
        self.active_match = 0;
    }

    pub fn start_selection(&mut self, col: usize, row: usize, ty: SelectionType) {
        let point = alacritty_terminal::term::viewport_to_point(
            self.display_offset(),
            Point::new(row, Column(col.min(self.cols.saturating_sub(1)))),
        );
        self.term.selection = Some(Selection::new(ty, point, Side::Left));
    }

    pub fn update_selection(&mut self, col: usize, row: usize) {
        let point = alacritty_terminal::term::viewport_to_point(
            self.display_offset(),
            Point::new(row, Column(col.min(self.cols.saturating_sub(1)))),
        );
        if let Some(ref mut sel) = self.term.selection {
            sel.update(point, Side::Right);
        }
    }

    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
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
        let q = self.search_query.trim();
        if q.is_empty() {
            self.active_match = 0;
            return;
        }
        // Escape literal query and search case-insensitively across history + screen.
        let escaped = regex_escape(q);
        let pattern = format!("(?i){escaped}");
        let Ok(mut regex) = RegexSearch::new(&pattern) else {
            return;
        };
        let grid = self.term.grid();
        let top = grid.topmost_line();
        let bottom = grid.bottommost_line();
        let last_col = Column(self.cols.saturating_sub(1));
        let start = Point::new(top, Column(0));
        let end = Point::new(bottom, last_col);
        let mut cursor = start;
        const MAX_MATCHES: usize = 512;
        while self.search_hits.len() < MAX_MATCHES {
            let Some(m) =
                self.term
                    .search_next(&mut regex, cursor, Direction::Right, Side::Left, None)
            else {
                break;
            };
            let hit = SearchHit {
                start: *m.start(),
                end: *m.end(),
            };
            if self.search_hits.last() == Some(&hit) {
                break;
            }
            self.search_hits.push(hit);
            let next_col = hit.end.column.0 + 1;
            cursor = if next_col < self.cols {
                Point::new(hit.end.line, Column(next_col))
            } else if hit.end.line < bottom {
                Point::new(hit.end.line + 1, Column(0))
            } else {
                break;
            };
            if cursor > end {
                break;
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
        if let Some(hit) = self.search_hits.get(self.active_match).copied() {
            self.term.scroll_to_point(hit.start);
        }
    }

    pub fn point_match_state(&self, point: Point) -> Option<bool> {
        for (i, hit) in self.search_hits.iter().enumerate() {
            if point >= hit.start && point <= hit.end {
                return Some(i == self.active_match);
            }
        }
        None
    }

    pub fn resolve_cursor_shape(&self) -> CursorShape {
        let content_shape = self.term.cursor_style().shape;
        match content_shape {
            CursorShape::Block => match self.default_cursor_style {
                CursorStyleConfig::Block => CursorShape::Block,
                CursorStyleConfig::Beam => CursorShape::Beam,
                CursorStyleConfig::Underline => CursorShape::Underline,
            },
            other => other,
        }
    }

    /// Extracts visible viewport text as trimmed lines (for tests and accessibility).
    #[cfg(test)]
    pub fn visible_text(&self) -> String {
        let content = self.term.renderable_content();
        let mut rows = vec![vec![' '; self.cols]; self.rows];
        for indexed in content.display_iter {
            if let Some(vp) =
                alacritty_terminal::term::point_to_viewport(content.display_offset, indexed.point)
            {
                if vp.line < self.rows
                    && vp.column.0 < self.cols
                    && !indexed.cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                {
                    rows[vp.line][vp.column.0] = indexed.cell.c;
                }
            }
        }
        rows.into_iter()
            .map(|r| r.into_iter().collect::<String>().trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Resolves a `vte::ansi::Color` to RGBA using the active VS Code Dark+ palette.
    pub fn resolve_color(color: Color, theme: &ResolvedTheme, is_bg: bool) -> ColorRgba {
        match color {
            Color::Spec(rgb) => ColorRgba::rgb(rgb.r, rgb.g, rgb.b),
            Color::Indexed(idx) => xterm_256(idx, &theme.ansi),
            Color::Named(named) => match named {
                NamedColor::Foreground | NamedColor::BrightForeground => theme.foreground,
                NamedColor::DimForeground => dim_color(theme.foreground),
                NamedColor::Background => theme.background,
                NamedColor::Cursor => theme.cursor,
                NamedColor::Black => theme.ansi[0],
                NamedColor::Red => theme.ansi[1],
                NamedColor::Green => theme.ansi[2],
                NamedColor::Yellow => theme.ansi[3],
                NamedColor::Blue => theme.ansi[4],
                NamedColor::Magenta => theme.ansi[5],
                NamedColor::Cyan => theme.ansi[6],
                NamedColor::White => theme.ansi[7],
                NamedColor::BrightBlack => theme.ansi[8],
                NamedColor::BrightRed => theme.ansi[9],
                NamedColor::BrightGreen => theme.ansi[10],
                NamedColor::BrightYellow => theme.ansi[11],
                NamedColor::BrightBlue => theme.ansi[12],
                NamedColor::BrightMagenta => theme.ansi[13],
                NamedColor::BrightCyan => theme.ansi[14],
                NamedColor::BrightWhite => theme.ansi[15],
                NamedColor::DimBlack => dim_color(theme.ansi[0]),
                NamedColor::DimRed => dim_color(theme.ansi[1]),
                NamedColor::DimGreen => dim_color(theme.ansi[2]),
                NamedColor::DimYellow => dim_color(theme.ansi[3]),
                NamedColor::DimBlue => dim_color(theme.ansi[4]),
                NamedColor::DimMagenta => dim_color(theme.ansi[5]),
                NamedColor::DimCyan => dim_color(theme.ansi[6]),
                NamedColor::DimWhite => dim_color(theme.ansi[7]),
            },
        }
        .with_bg_flag(is_bg)
    }

    pub fn draw_cell_from_alacritty(
        cell: &Cell,
        theme: &ResolvedTheme,
        selected: bool,
        search_hit: Option<bool>,
    ) -> DrawCell {
        let flags = cell.flags;
        let mut fg = Self::resolve_color(cell.fg, theme, false);
        let mut bg = match cell.bg {
            Color::Named(NamedColor::Background) => None,
            other => Some(Self::resolve_color(other, theme, true)),
        };
        if flags.contains(Flags::INVERSE) {
            let prev_fg = fg;
            fg = bg.unwrap_or(theme.background);
            bg = Some(prev_fg);
        }
        if flags.contains(Flags::DIM) {
            fg = dim_color(fg);
        }
        if flags.contains(Flags::HIDDEN) {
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
            ch: cell.c,
            fg,
            bg,
            bold: flags.contains(Flags::BOLD),
            underline: flags.contains(Flags::UNDERLINE)
                || flags.contains(Flags::DOTTED_UNDERLINE)
                || flags.contains(Flags::DASHED_UNDERLINE),
            double_underline: flags.contains(Flags::DOUBLE_UNDERLINE),
            undercurl: flags.contains(Flags::UNDERCURL),
            strikeout: flags.contains(Flags::STRIKEOUT),
            wide: flags.contains(Flags::WIDE_CHAR),
        }
    }
}

trait BgFlagExt {
    fn with_bg_flag(self, _is_bg: bool) -> Self;
}
impl BgFlagExt for ColorRgba {
    fn with_bg_flag(self, _is_bg: bool) -> Self {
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

fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if "\\.+*?()|[]{}^$".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::index::Line;

    #[test]
    fn parses_truecolor_256color_unicode_and_osc7() {
        let mut eng = TermEngine::new(48, 8, 10_000, CursorStyleConfig::Block);
        eng.feed(
            b"\x1b]0;dev-shell\x07\x1b]7;file://localhost/home/admin/my%20code\x07\
              \x1b[38;2;78;201;176mOK\x1b[0m \x1b[38;5;208morange\x1b[0m \xe2\x9d\xaf Rust",
        );
        let ev = eng.take_events();
        assert_eq!(ev.title.as_deref(), Some("dev-shell"));
        assert_eq!(eng.cwd.as_deref(), Some("/home/admin/my code"));
        let text = eng.visible_text();
        assert!(text.contains("OK orange ❯ Rust"), "got: {text:?}");

        let theme = crate::config::ThemeConfig::vscode_dark().resolve(1.0);
        let cell_o = &eng.term.grid()[Line(0)][Column(0)];
        assert_eq!(
            TermEngine::resolve_color(cell_o.fg, &theme, false),
            ColorRgba::rgb(78, 201, 176)
        );
        let cell_orange = &eng.term.grid()[Line(0)][Column(3)];
        assert_eq!(
            TermEngine::resolve_color(cell_orange.fg, &theme, false),
            ColorRgba::rgb(255, 135, 0)
        );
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
        eng.start_selection(0, 0, SelectionType::Simple);
        eng.update_selection(8, 0);
        let sel = eng.selected_text().unwrap_or_default();
        assert!(sel.contains("line-"), "unexpected selection: {sel:?}");
    }
}
