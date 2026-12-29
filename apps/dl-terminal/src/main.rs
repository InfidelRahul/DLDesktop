//! `dl-terminal`: Horizon Glass HiDPI Linux PTY terminal emulator using
//! `posix_openpt`, `TIOCSWINSZ`, VT100/ANSI SGR 16-color parsing, scrollback,
//! and razor-sharp pixel-aligned `JetBrains Mono` typography.

use std::collections::VecDeque;
use std::env;
use std::ffi::CString;
use std::os::unix::io::RawFd;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use dl_core::{ColorRgba, Rect};
use dl_ui::wayland_app::{AppEvent, WaylandApp};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

const HEADER_H: u32 = 28;
const PAD_X: i32 = 12;
const PAD_Y: i32 = 8;
const MAX_SCROLLBACK: usize = 1000;
const BASE_FONT_PX: f32 = 13.0;

const TERM_BG: ColorRgba = ColorRgba::rgba(13, 15, 20, 238);
const HEADER_BG: ColorRgba = ColorRgba::rgba(22, 24, 32, 232);
const HAIRLINE: ColorRgba = ColorRgba::rgba(255, 255, 255, 24);
const DEFAULT_FG: ColorRgba = ColorRgba::rgb(0xE8, 0xEC, 0xF4);
const DIM_FG: ColorRgba = ColorRgba::rgb(0x8A, 0x92, 0xA2);
const CURSOR_COLOR: ColorRgba = ColorRgba::rgb(0x0A, 0x84, 0xFF);

/// Vibrant high-contrast ANSI 16-color dark palette.
const ANSI_PALETTE: [ColorRgba; 16] = [
    ColorRgba::rgb(0x2A, 0x2D, 0x38), // 0 black
    ColorRgba::rgb(0xFF, 0x45, 0x3A), // 1 red
    ColorRgba::rgb(0x30, 0xD1, 0x58), // 2 green
    ColorRgba::rgb(0xFF, 0xD6, 0x0A), // 3 yellow
    ColorRgba::rgb(0x4D, 0xA3, 0xFF), // 4 blue
    ColorRgba::rgb(0xBF, 0x5A, 0xF2), // 5 magenta
    ColorRgba::rgb(0x64, 0xD2, 0xFF), // 6 cyan
    ColorRgba::rgb(0xDC, 0xE0, 0xEA), // 7 white
    ColorRgba::rgb(0x6E, 0x74, 0x85), // 8 bright black
    ColorRgba::rgb(0xFF, 0x69, 0x61), // 9 bright red
    ColorRgba::rgb(0x4E, 0xDF, 0x72), // 10 bright green
    ColorRgba::rgb(0xFF, 0xE3, 0x4A), // 11 bright yellow
    ColorRgba::rgb(0x70, 0xBA, 0xFF), // 12 bright blue
    ColorRgba::rgb(0xD5, 0x82, 0xFF), // 13 bright magenta
    ColorRgba::rgb(0x8B, 0xE2, 0xFF), // 14 bright cyan
    ColorRgba::rgb(0xFF, 0xFF, 0xFF), // 15 bright white
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    ch: char,
    fg: ColorRgba,
    bg: Option<ColorRgba>,
    bold: bool,
}

impl Cell {
    const fn blank() -> Self {
        Self {
            ch: ' ',
            fg: DEFAULT_FG,
            bg: None,
            bold: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscState {
    Normal,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

#[derive(Clone, Debug)]
pub struct TermBuffer {
    cols: usize,
    rows: usize,
    lines: Vec<Vec<Cell>>,
    scrollback: VecDeque<Vec<Cell>>,
    cx: usize,
    cy: usize,
    cur_fg: ColorRgba,
    cur_bg: Option<ColorRgba>,
    cur_bold: bool,
    cur_reverse: bool,
    cursor_visible: bool,
    esc_state: EscState,
    csi_buf: String,
    osc_buf: String,
    pub window_title: Option<String>,
}

impl TermBuffer {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(10);
        let rows = rows.max(4);
        Self {
            cols,
            rows,
            lines: vec![vec![Cell::blank(); cols]; rows],
            scrollback: VecDeque::new(),
            cx: 0,
            cy: 0,
            cur_fg: DEFAULT_FG,
            cur_bg: None,
            cur_bold: false,
            cur_reverse: false,
            cursor_visible: true,
            esc_state: EscState::Normal,
            csi_buf: String::new(),
            osc_buf: String::new(),
            window_title: None,
        }
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let nc = new_cols.max(10);
        let nr = new_rows.max(4);
        if nc == self.cols && nr == self.rows {
            return;
        }
        for line in &mut self.lines {
            line.resize(nc, Cell::blank());
        }
        if nr > self.rows {
            while self.lines.len() < nr {
                if let Some(mut prev) = self.scrollback.pop_back() {
                    prev.resize(nc, Cell::blank());
                    self.lines.insert(0, prev);
                    self.cy = self.cy.saturating_add(1);
                } else {
                    self.lines.push(vec![Cell::blank(); nc]);
                }
            }
        } else if nr < self.rows {
            let mut drop_top = self.lines.len().saturating_sub(nr);
            while drop_top > 0 && self.cy >= nr {
                let top = self.lines.remove(0);
                self.push_scrollback(top);
                self.cy = self.cy.saturating_sub(1);
                drop_top -= 1;
            }
            self.lines.truncate(nr);
        }
        self.cols = nc;
        self.rows = nr;
        self.cx = self.cx.min(nc - 1);
        self.cy = self.cy.min(nr - 1);
    }

    fn push_scrollback(&mut self, line: Vec<Cell>) {
        if self.scrollback.len() >= MAX_SCROLLBACK {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(line);
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.feed_byte(b);
        }
    }

    fn feed_byte(&mut self, b: u8) {
        match self.esc_state {
            EscState::Normal => match b {
                0x1B => self.esc_state = EscState::Esc,
                b'\r' => self.cx = 0,
                b'\n' => self.newline(),
                0x08 | 0x7F => self.cx = self.cx.saturating_sub(1),
                b'\t' => {
                    self.cx = ((self.cx / 8) + 1) * 8;
                    if self.cx >= self.cols {
                        self.cx = 0;
                        self.newline();
                    }
                }
                0x20..=0x7E => self.put_char(b as char),
                _ => {}
            },
            EscState::Esc => match b {
                b'[' => {
                    self.esc_state = EscState::Csi;
                    self.csi_buf.clear();
                }
                b']' => {
                    self.esc_state = EscState::Osc;
                    self.osc_buf.clear();
                }
                b'c' => {
                    self.lines = vec![vec![Cell::blank(); self.cols]; self.rows];
                    self.cx = 0;
                    self.cy = 0;
                    self.reset_sgr();
                    self.esc_state = EscState::Normal;
                }
                _ => self.esc_state = EscState::Normal,
            },
            EscState::Osc => {
                if b == 0x07 {
                    self.finish_osc();
                    self.esc_state = EscState::Normal;
                } else if b == 0x1B {
                    self.esc_state = EscState::OscEsc;
                } else if self.osc_buf.len() < 128 && (0x20..=0x7E).contains(&b) {
                    self.osc_buf.push(b as char);
                }
            }
            EscState::OscEsc => {
                if b == b'\\' {
                    self.finish_osc();
                }
                self.esc_state = EscState::Normal;
            }
            EscState::Csi => {
                if (0x40..=0x7E).contains(&b) {
                    let final_ch = b as char;
                    let params = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&params, final_ch);
                    self.esc_state = EscState::Normal;
                } else if self.csi_buf.len() < 64 {
                    self.csi_buf.push(b as char);
                }
            }
        }
    }

    fn finish_osc(&mut self) {
        if let Some((code, title)) = self.osc_buf.split_once(';') {
            if matches!(code, "0" | "2") && !title.trim().is_empty() {
                self.window_title = Some(title.trim().to_owned());
            }
        }
        self.osc_buf.clear();
    }

    fn reset_sgr(&mut self) {
        self.cur_fg = DEFAULT_FG;
        self.cur_bg = None;
        self.cur_bold = false;
        self.cur_reverse = false;
    }

    fn handle_sgr(&mut self, params: &str) {
        if params.is_empty() {
            self.reset_sgr();
            return;
        }
        for tok in params.split(';') {
            let n = tok.parse::<u16>().unwrap_or(0);
            match n {
                0 => self.reset_sgr(),
                1 => self.cur_bold = true,
                7 => self.cur_reverse = true,
                22 => self.cur_bold = false,
                27 => self.cur_reverse = false,
                30..=37 => {
                    let idx = (n - 30) as usize + if self.cur_bold { 8 } else { 0 };
                    self.cur_fg = ANSI_PALETTE[idx];
                }
                39 => self.cur_fg = DEFAULT_FG,
                40..=47 => self.cur_bg = Some(ANSI_PALETTE[(n - 40) as usize]),
                49 => self.cur_bg = None,
                90..=97 => self.cur_fg = ANSI_PALETTE[(n - 90 + 8) as usize],
                100..=107 => self.cur_bg = Some(ANSI_PALETTE[(n - 100 + 8) as usize]),
                _ => {}
            }
        }
    }

    fn handle_csi(&mut self, params: &str, final_ch: char) {
        if let Some(rest) = params.strip_prefix('?') {
            if rest == "25" && final_ch == 'l' {
                self.cursor_visible = false;
            } else if rest == "25" && final_ch == 'h' {
                self.cursor_visible = true;
            }
            return;
        }
        match final_ch {
            'm' => self.handle_sgr(params),
            'J' => match params {
                "" | "0" => {
                    for x in self.cx..self.cols {
                        self.lines[self.cy][x] = Cell::blank();
                    }
                    for y in (self.cy + 1)..self.rows {
                        self.lines[y].fill(Cell::blank());
                    }
                }
                "2" | "3" => {
                    for line in &mut self.lines {
                        line.fill(Cell::blank());
                    }
                    self.cx = 0;
                    self.cy = 0;
                }
                _ => {}
            },
            'K' => match params {
                "" | "0" => {
                    for x in self.cx..self.cols {
                        self.lines[self.cy][x] = Cell::blank();
                    }
                }
                "1" => {
                    for x in 0..=self.cx.min(self.cols - 1) {
                        self.lines[self.cy][x] = Cell::blank();
                    }
                }
                "2" => self.lines[self.cy].fill(Cell::blank()),
                _ => {}
            },
            'H' | 'f' => {
                let mut parts = params.split(';');
                let row = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(1)
                    .saturating_sub(1);
                let col = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(1)
                    .saturating_sub(1);
                self.cy = row.min(self.rows - 1);
                self.cx = col.min(self.cols - 1);
            }
            'G' => {
                let col = params.parse::<usize>().unwrap_or(1).saturating_sub(1);
                self.cx = col.min(self.cols - 1);
            }
            'd' => {
                let row = params.parse::<usize>().unwrap_or(1).saturating_sub(1);
                self.cy = row.min(self.rows - 1);
            }
            'A' => self.cy = self.cy.saturating_sub(params.parse().unwrap_or(1).max(1)),
            'B' => self.cy = (self.cy + params.parse().unwrap_or(1).max(1)).min(self.rows - 1),
            'C' => self.cx = (self.cx + params.parse().unwrap_or(1).max(1)).min(self.cols - 1),
            'D' => self.cx = self.cx.saturating_sub(params.parse().unwrap_or(1).max(1)),
            _ => {}
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.cx >= self.cols {
            self.cx = 0;
            self.newline();
        }
        let (fg, bg) = if self.cur_reverse {
            (self.cur_bg.unwrap_or(TERM_BG), Some(self.cur_fg))
        } else {
            (self.cur_fg, self.cur_bg)
        };
        if let Some(cell) = self.lines.get_mut(self.cy).and_then(|r| r.get_mut(self.cx)) {
            *cell = Cell {
                ch,
                fg,
                bg,
                bold: self.cur_bold,
            };
        }
        self.cx += 1;
    }

    fn newline(&mut self) {
        if self.cy + 1 < self.rows {
            self.cy += 1;
        } else {
            let top = self.lines.remove(0);
            self.push_scrollback(top);
            self.lines.push(vec![Cell::blank(); self.cols]);
        }
    }

    pub fn row_string(&self, row: usize) -> String {
        self.lines
            .get(row)
            .map(|r| r.iter().map(|c| c.ch).collect())
            .unwrap_or_default()
    }

    pub fn full_text(&self) -> String {
        (0..self.rows)
            .map(|r| self.row_string(r).trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Extracts trimmed text from a visible row (counted from bottom-most active row = 0)
    /// or a range of rows inside the combined scrollback + screen buffer.
    pub fn extract_visible_lines(
        &self,
        scroll_offset: usize,
        row_start: usize,
        row_end: usize,
    ) -> String {
        let sb_len = self.scrollback.len();
        let off = scroll_offset.min(sb_len);
        let total = sb_len + self.rows;
        let top = total.saturating_sub(self.rows + off);
        let mut out = Vec::new();
        for r in row_start..=row_end.min(self.rows.saturating_sub(1)) {
            let g = top + r;
            let line = if g < sb_len {
                self.scrollback.get(g)
            } else {
                self.lines.get(g - sb_len)
            };
            if let Some(l) = line {
                let s: String = l.iter().map(|c| c.ch).collect();
                out.push(s.trim_end().to_owned());
            }
        }
        out.join("\n")
    }

    pub fn last_non_empty_row(&self, scroll_offset: usize) -> Option<usize> {
        let sb_len = self.scrollback.len();
        let off = scroll_offset.min(sb_len);
        let total = sb_len + self.rows;
        let top = total.saturating_sub(self.rows + off);
        for r in (0..self.rows).rev() {
            let g = top + r;
            let line = if g < sb_len {
                self.scrollback.get(g)
            } else {
                self.lines.get(g - sb_len)
            };
            if let Some(l) = line {
                if l.iter().any(|c| c.ch != ' ') {
                    return Some(r);
                }
            }
        }
        None
    }

    /// Case-insensitive search across combined scrollback and active screen rows.
    /// Returns `(global_row_idx, char_col_start)` matches.
    pub fn find_matches(&self, query: &str) -> Vec<(usize, usize)> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for (row_idx, line) in self.scrollback.iter().chain(self.lines.iter()).enumerate() {
            let text: String = line.iter().map(|c| c.ch).collect();
            let lower = text.to_ascii_lowercase();
            let mut offset = 0usize;
            while let Some(pos) = lower[offset..].find(&q) {
                hits.push((row_idx, offset + pos));
                offset += pos + q.len().max(1);
            }
        }
        hits
    }
}

pub struct PtyChild {
    master_fd: RawFd,
    pid: libc::pid_t,
}

impl PtyChild {
    pub fn spawn(shell: &str, args: &[&str]) -> Result<Self, String> {
        // SAFETY: standard POSIX PTY creation sequence on Linux/Android.
        unsafe {
            let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            if master < 0 {
                return Err(format!(
                    "posix_openpt failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if libc::grantpt(master) != 0 || libc::unlockpt(master) != 0 {
                libc::close(master);
                return Err(format!(
                    "grantpt/unlockpt failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let name_ptr = libc::ptsname(master);
            if name_ptr.is_null() {
                libc::close(master);
                return Err("ptsname returned null".into());
            }
            let slave_path = std::ffi::CStr::from_ptr(name_ptr).to_owned();
            let prog_c = CString::new(shell).map_err(|_| "invalid shell path")?;
            let home_c = std::env::var("HOME")
                .ok()
                .filter(|h| !h.is_empty() && std::path::Path::new(h).is_dir())
                .or_else(|| {
                    std::env::var("USER")
                        .ok()
                        .map(|u| format!("/home/{u}"))
                        .filter(|h| std::path::Path::new(h).is_dir())
                })
                .and_then(|h| CString::new(h).ok());
            let mut argv_c = vec![prog_c.clone()];
            for a in args {
                argv_c.push(CString::new(*a).map_err(|_| "invalid arg")?);
            }
            let mut argv_ptrs: Vec<*const libc::c_char> =
                argv_c.iter().map(|s| s.as_ptr()).collect();
            argv_ptrs.push(std::ptr::null());

            let pid = libc::fork();
            if pid < 0 {
                libc::close(master);
                return Err(format!("fork failed: {}", std::io::Error::last_os_error()));
            }
            if pid == 0 {
                libc::close(master);
                libc::setsid();
                let slave = libc::open(slave_path.as_ptr(), libc::O_RDWR);
                if slave < 0 {
                    libc::_exit(127);
                }
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                if let Some(ref dir) = home_c {
                    let _ = libc::chdir(dir.as_ptr());
                }
                libc::execv(prog_c.as_ptr(), argv_ptrs.as_ptr());
                libc::_exit(127);
            }
            Ok(Self {
                master_fd: master,
                pid,
            })
        }
    }

    pub fn master_fd(&self) -> RawFd {
        self.master_fd
    }

    pub fn set_window_size(&self, cols: u16, rows: u16) {
        let ws = libc::winsize {
            ws_row: rows.max(4),
            ws_col: cols.max(10),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: valid open PTY master fd and initialized `winsize`.
        unsafe {
            let _ = libc::ioctl(self.master_fd, libc::TIOCSWINSZ as _, &ws);
        }
    }

    pub fn write_bytes(&self, data: &[u8]) {
        if !data.is_empty() {
            // SAFETY: valid open PTY master fd held by `self`.
            unsafe {
                let _ = libc::write(self.master_fd, data.as_ptr().cast(), data.len());
            }
        }
    }
}

impl Drop for PtyChild {
    fn drop(&mut self) {
        // SAFETY: closes the PTY master fd first (delivering SIGHUP/EOF to an
        // interactive shell that ignores SIGTERM by POSIX default), then reaps
        // the owned child with a bounded wait escalating to SIGKILL if needed.
        unsafe {
            if self.master_fd >= 0 {
                libc::close(self.master_fd);
                self.master_fd = -1;
            }
            if self.pid > 1 {
                libc::kill(self.pid, libc::SIGHUP);
                let mut status = 0;
                let mut reaped = false;
                for _ in 0..20 {
                    if libc::waitpid(self.pid, &mut status, libc::WNOHANG) == self.pid {
                        reaped = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                if !reaped {
                    libc::kill(self.pid, libc::SIGKILL);
                    libc::waitpid(self.pid, &mut status, 0);
                }
            }
        }
    }
}

fn evdev_to_bytes(keycode: u32, shift: bool, ctrl: bool) -> Option<Vec<u8>> {
    match keycode {
        1 => return Some(vec![0x1B]),
        14 => return Some(vec![0x7F]),
        15 => return Some(vec![b'\t']),
        28 => return Some(vec![b'\r']),
        103 => return Some(b"\x1b[A".to_vec()),  // Up
        108 => return Some(b"\x1b[B".to_vec()),  // Down
        106 => return Some(b"\x1b[C".to_vec()),  // Right
        105 => return Some(b"\x1b[D".to_vec()),  // Left
        102 => return Some(b"\x1b[H".to_vec()),  // Home
        107 => return Some(b"\x1b[F".to_vec()),  // End
        111 => return Some(b"\x1b[3~".to_vec()), // Delete
        _ => {}
    }
    let ch = match keycode {
        57 => ' ',
        2..=11 => {
            let unshift = b"1234567890";
            let shifted = b"!@#$%^&*()";
            let idx = (keycode - 2) as usize;
            (if shift { shifted[idx] } else { unshift[idx] }) as char
        }
        16 => {
            if shift {
                'Q'
            } else {
                'q'
            }
        }
        17 => {
            if shift {
                'W'
            } else {
                'w'
            }
        }
        18 => {
            if shift {
                'E'
            } else {
                'e'
            }
        }
        19 => {
            if shift {
                'R'
            } else {
                'r'
            }
        }
        20 => {
            if shift {
                'T'
            } else {
                't'
            }
        }
        21 => {
            if shift {
                'Y'
            } else {
                'y'
            }
        }
        22 => {
            if shift {
                'U'
            } else {
                'u'
            }
        }
        23 => {
            if shift {
                'I'
            } else {
                'i'
            }
        }
        24 => {
            if shift {
                'O'
            } else {
                'o'
            }
        }
        25 => {
            if shift {
                'P'
            } else {
                'p'
            }
        }
        26 => {
            if shift {
                '{'
            } else {
                '['
            }
        }
        27 => {
            if shift {
                '}'
            } else {
                ']'
            }
        }
        30 => {
            if shift {
                'A'
            } else {
                'a'
            }
        }
        31 => {
            if shift {
                'S'
            } else {
                's'
            }
        }
        32 => {
            if shift {
                'D'
            } else {
                'd'
            }
        }
        33 => {
            if shift {
                'F'
            } else {
                'f'
            }
        }
        34 => {
            if shift {
                'G'
            } else {
                'g'
            }
        }
        35 => {
            if shift {
                'H'
            } else {
                'h'
            }
        }
        36 => {
            if shift {
                'J'
            } else {
                'j'
            }
        }
        37 => {
            if shift {
                'K'
            } else {
                'k'
            }
        }
        38 => {
            if shift {
                'L'
            } else {
                'l'
            }
        }
        39 => {
            if shift {
                ':'
            } else {
                ';'
            }
        }
        40 => {
            if shift {
                '"'
            } else {
                '\''
            }
        }
        41 => {
            if shift {
                '~'
            } else {
                '`'
            }
        }
        43 => {
            if shift {
                '|'
            } else {
                '\\'
            }
        }
        44 => {
            if shift {
                'Z'
            } else {
                'z'
            }
        }
        45 => {
            if shift {
                'X'
            } else {
                'x'
            }
        }
        46 => {
            if shift {
                'C'
            } else {
                'c'
            }
        }
        47 => {
            if shift {
                'V'
            } else {
                'v'
            }
        }
        48 => {
            if shift {
                'B'
            } else {
                'b'
            }
        }
        49 => {
            if shift {
                'N'
            } else {
                'n'
            }
        }
        50 => {
            if shift {
                'M'
            } else {
                'm'
            }
        }
        12 => {
            if shift {
                '_'
            } else {
                '-'
            }
        }
        13 => {
            if shift {
                '+'
            } else {
                '='
            }
        }
        51 => {
            if shift {
                '<'
            } else {
                ','
            }
        }
        52 => {
            if shift {
                '>'
            } else {
                '.'
            }
        }
        53 => {
            if shift {
                '?'
            } else {
                '/'
            }
        }
        _ => return None,
    };
    if ctrl {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() {
            return Some(vec![(lower as u8) - b'a' + 1]);
        }
    }
    Some(vec![ch as u8])
}

const MAX_TABS: usize = 6;

struct TerminalTab {
    id: u32,
    pty: PtyChild,
    shell_name: String,
    buf: Arc<Mutex<TermBuffer>>,
    dirty: Arc<Mutex<bool>>,
    last_grid: (usize, usize),
    scroll_offset: usize,
    selected_row: Option<usize>,
}

impl TerminalTab {
    fn spawn_default(id: u32) -> Result<Self, String> {
        let shell = env::var("SHELL")
            .ok()
            .filter(|s| std::path::Path::new(s).is_file())
            .or_else(|| {
                ["/bin/bash", "/bin/sh", "/system/bin/sh"]
                    .into_iter()
                    .find(|p| std::path::Path::new(p).is_file())
                    .map(str::to_owned)
            })
            .ok_or("no shell found")?;
        let shell_name = std::path::Path::new(&shell)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sh")
            .to_owned();
        let pty = PtyChild::spawn(&shell, &[])?;
        let buf = Arc::new(Mutex::new(TermBuffer::new(80, 24)));
        pty.set_window_size(80, 24);
        let dirty = Arc::new(Mutex::new(true));

        let fd = pty.master_fd();
        let rb = Arc::clone(&buf);
        let rd = Arc::clone(&dirty);
        thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                // SAFETY: reading from live PTY master fd until EOF/error.
                let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
                if n <= 0 {
                    break;
                }
                if let Ok(mut b) = rb.lock() {
                    b.feed(&chunk[..n as usize]);
                }
                if let Ok(mut d) = rd.lock() {
                    *d = true;
                }
            }
        });

        Ok(Self {
            id,
            pty,
            shell_name,
            buf,
            dirty,
            last_grid: (80, 24),
            scroll_offset: 0,
            selected_row: None,
        })
    }
}

struct TerminalApp {
    tabs: Vec<TerminalTab>,
    active_tab: usize,
    next_tab_id: u32,
    internal_clipboard: String,
    search_query: String,
    font_scale_pct: u16,
    split_pane: bool,
    tab_rects: Vec<(Rect, Option<Rect>)>,
    new_tab_rect: Rect,
    sel_rect: Rect,
    copy_rect: Rect,
    paste_rect: Rect,
    shift: bool,
    ctrl: bool,
    scale: i32,
    logical_w: u32,
    logical_h: u32,
    touch_drag_y: Option<(i32, usize)>,
}

impl TerminalApp {
    fn new() -> Result<Self, String> {
        let first = TerminalTab::spawn_default(1)?;
        Ok(Self {
            tabs: vec![first],
            active_tab: 0,
            next_tab_id: 2,
            internal_clipboard: String::new(),
            search_query: String::new(),
            font_scale_pct: 100,
            split_pane: false,
            tab_rects: Vec::new(),
            new_tab_rect: Rect::new(0, 0, 0, 0),
            sel_rect: Rect::new(0, 0, 0, 0),
            copy_rect: Rect::new(0, 0, 0, 0),
            paste_rect: Rect::new(0, 0, 0, 0),
            shift: false,
            ctrl: false,
            scale: 1,
            logical_w: 640,
            logical_h: 400,
            touch_drag_y: None,
        })
    }

    fn current_mut(&mut self) -> &mut TerminalTab {
        let idx = self.active_tab.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }

    fn open_new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS {
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        if let Ok(tab) = TerminalTab::spawn_default(id) {
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
    }

    fn select_active_line(&mut self) {
        let tab = self.current_mut();
        if let Ok(buf) = tab.buf.lock() {
            tab.selected_row = match tab.selected_row {
                None => buf.last_non_empty_row(tab.scroll_offset),
                Some(r) if r > 0 => Some(r - 1),
                Some(_) => None,
            };
        }
    }

    fn copy_selected_line(&mut self) {
        let tab = self.current_mut();
        let text = tab.buf.lock().ok().and_then(|buf| {
            let row = tab
                .selected_row
                .or_else(|| buf.last_non_empty_row(tab.scroll_offset))?;
            Some(buf.extract_visible_lines(tab.scroll_offset, row, row))
        });
        if let Some(t) = text {
            self.internal_clipboard = t;
            self.current_mut().selected_row = None;
        }
    }

    fn paste_internal(&mut self) {
        if !self.internal_clipboard.is_empty() {
            let data = self.internal_clipboard.as_bytes().to_vec();
            let tab = self.current_mut();
            tab.scroll_offset = 0;
            tab.pty.write_bytes(&data);
        }
    }

    fn cell_metrics(scale: i32) -> (f32, f32, f32) {
        let sf = scale.max(1) as f32;
        let font_px = (BASE_FONT_PX * sf).round();
        let mono = FontAtlas::for_face(FontFace::Mono);
        let cell_w = mono.measure_width("M", font_px).round().max(6.0);
        let cell_h = (font_px * 1.42).round().max(12.0);
        (font_px, cell_w, cell_h)
    }
}

impl WaylandApp for TerminalApp {
    fn app_id(&self) -> &str {
        "org.dl.terminal"
    }

    fn title(&self) -> &str {
        "Terminal"
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4);
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::Key {
                keycode:
                    dl_kit::runtime::event::keycode::LEFT_SHIFT
                    | dl_kit::runtime::event::keycode::RIGHT_SHIFT,
                pressed,
            } => {
                self.shift = pressed;
                false
            }
            AppEvent::Key {
                keycode:
                    dl_kit::runtime::event::keycode::LEFT_CTRL
                    | dl_kit::runtime::event::keycode::RIGHT_CTRL,
                pressed,
            } => {
                self.ctrl = pressed;
                false
            }
            AppEvent::Key {
                keycode,
                pressed: true,
            } => {
                if let Some(bytes) = evdev_to_bytes(keycode, self.shift, self.ctrl) {
                    let tab = self.current_mut();
                    tab.scroll_offset = 0;
                    tab.selected_row = None;
                    tab.pty.write_bytes(&bytes);
                }
                false
            }
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                let p = dl_core::Point { x, y };
                if y < HEADER_H as i32 {
                    if self.new_tab_rect.contains(p) {
                        self.open_new_tab();
                        return true;
                    }
                    if self.sel_rect.contains(p) {
                        self.select_active_line();
                        return true;
                    }
                    if self.copy_rect.contains(p) {
                        self.copy_selected_line();
                        return true;
                    }
                    if self.paste_rect.contains(p) {
                        self.paste_internal();
                        return true;
                    }
                    for (idx, (tab_r, close_r)) in self.tab_rects.clone().into_iter().enumerate() {
                        if let Some(cr) = close_r {
                            if cr.contains(p) {
                                self.close_tab(idx);
                                return true;
                            }
                        }
                        if tab_r.contains(p) {
                            self.active_tab = idx;
                            return true;
                        }
                    }
                    return false;
                }
                if matches!(ev, AppEvent::TouchDown { .. }) {
                    let off = self.current_mut().scroll_offset;
                    self.touch_drag_y = Some((y, off));
                }
                false
            }
            AppEvent::Scroll { dy } => {
                let tab = self.current_mut();
                let max_sb = tab.buf.lock().map(|b| b.scrollback.len()).unwrap_or(0);
                let step = (dy / 12.0).round() as i32;
                let next = (tab.scroll_offset as i32 - step).clamp(0, max_sb as i32) as usize;
                if next != tab.scroll_offset {
                    tab.scroll_offset = next;
                    return true;
                }
                false
            }
            AppEvent::TouchMotion { y, .. } => {
                if let Some((sy, start_off)) = self.touch_drag_y {
                    let tab = self.current_mut();
                    let max_sb = tab.buf.lock().map(|b| b.scrollback.len()).unwrap_or(0);
                    let delta_rows = (y - sy) / 18;
                    let next = (start_off as i32 + delta_rows).clamp(0, max_sb as i32) as usize;
                    if next != tab.scroll_offset {
                        tab.scroll_offset = next;
                        return true;
                    }
                }
                false
            }
            AppEvent::TouchUp { .. } => {
                self.touch_drag_y = None;
                false
            }
            AppEvent::Tick => self
                .current_mut()
                .dirty
                .lock()
                .map(|mut d| {
                    let was = *d;
                    *d = false;
                    was
                })
                .unwrap_or(false),
            AppEvent::Resize { width, height } => {
                self.logical_w = width;
                self.logical_h = height;
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let w = canvas.width() as u32;
        let h = canvas.height() as u32;
        let lw = w / s as u32;
        self.logical_w = lw;
        self.logical_h = h / s as u32;

        canvas.clear(TERM_BG);

        // Multi-tab header bar + in-app Sel/Copy/Paste controls (separated by 1px hairline).
        let hdr_h = HEADER_H * s as u32;
        canvas.fill_rect(Rect::new(0, 0, w, hdr_h), HEADER_BG);
        canvas.fill_rect(Rect::new(0, hdr_h as i32 - 1, w, 1), HAIRLINE);

        let sans = FontAtlas::for_face(FontFace::Sans);
        let mut rx = lw as i32 - 6;
        let paste_r = Rect::new(rx - 40, 4, 40, 20);
        rx -= 44;
        let copy_r = Rect::new(rx - 36, 4, 36, 20);
        rx -= 40;
        let sel_r = Rect::new(rx - 30, 4, 30, 20);
        self.paste_rect = paste_r;
        self.copy_rect = copy_r;
        self.sel_rect = sel_r;

        for (r, lbl, active) in [
            (
                sel_r,
                "Sel",
                self.tabs[self.active_tab].selected_row.is_some(),
            ),
            (copy_r, "Copy", false),
            (paste_r, "Paste", !self.internal_clipboard.is_empty()),
        ] {
            let sr = Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32);
            let bg = if active {
                ColorRgba::rgba(10, 132, 255, 80)
            } else {
                ColorRgba::rgba(255, 255, 255, 16)
            };
            canvas.fill_rounded_rect(sr, 5.0 * sf, bg, Some(HAIRLINE));
            canvas.draw_text_ttf_centered(sr, lbl, DEFAULT_FG, FontFace::SansBold, 9.0 * sf, false);
        }

        let tabs_right = (sel_r.x - 30).max(80);
        let tab_count = self.tabs.len();
        let tab_w = ((tabs_right - 8) / tab_count as i32 - 4).clamp(44, 112);
        self.tab_rects.clear();
        let mut tx = 6i32;
        for (idx, t) in self.tabs.iter().enumerate() {
            let tr = Rect::new(tx, 4, tab_w as u32, 20);
            let tsr = Rect::new(
                tr.x * s,
                tr.y * s,
                tr.width * s as u32,
                tr.height * s as u32,
            );
            let active = idx == self.active_tab;
            let bg = if active {
                ColorRgba::rgba(255, 255, 255, 28)
            } else {
                ColorRgba::rgba(255, 255, 255, 8)
            };
            canvas.fill_rounded_rect(tsr, 5.0 * sf, bg, Some(HAIRLINE));
            let label = format!("{} {}", t.id, t.shell_name);
            let ly = sans.centered_text_y(4 * s, 20 * s as u32, 9.5 * sf);
            canvas.draw_text_ttf(
                (tx + 6) * s,
                ly,
                &label,
                if active { DEFAULT_FG } else { DIM_FG },
                if active {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                9.5 * sf,
                Some(tr.width.saturating_sub(if tab_count > 1 { 22 } else { 10 }) * s as u32),
            );
            let close_r = if tab_count > 1 {
                let cr = Rect::new(tr.right() - 18, 6, 16, 16);
                let csr = Rect::new(
                    cr.x * s,
                    cr.y * s,
                    cr.width * s as u32,
                    cr.height * s as u32,
                );
                dl_kit::draw_bootstrap_compat(canvas, csr, BootstrapIcon::Close, DIM_FG);
                Some(cr)
            } else {
                None
            };
            self.tab_rects.push((tr, close_r));
            tx += tab_w + 4;
        }
        let new_r = Rect::new(tx, 4, 22, 20);
        self.new_tab_rect = new_r;
        let nsr = Rect::new(
            new_r.x * s,
            new_r.y * s,
            new_r.width * s as u32,
            new_r.height * s as u32,
        );
        canvas.fill_rounded_rect(
            nsr,
            5.0 * sf,
            ColorRgba::rgba(255, 255, 255, 16),
            Some(HAIRLINE),
        );
        dl_kit::draw_bootstrap_compat(
            canvas,
            Rect::new(
                (new_r.x + 5) * s,
                (new_r.y + 4) * s,
                12 * s as u32,
                12 * s as u32,
            ),
            BootstrapIcon::Plus,
            DEFAULT_FG,
        );

        let (font_px, cell_w, cell_h) = Self::cell_metrics(s);
        let px0 = PAD_X * s;
        let py0 = hdr_h as i32 + PAD_Y * s;
        let avail_w = (w as i32 - px0 * 2).max(40) as f32;
        let avail_h = (h as i32 - py0 - PAD_Y * s).max(20) as f32;
        let cols = (avail_w / cell_w).floor().max(10.0) as usize;
        let rows = (avail_h / cell_h).floor().max(4.0) as usize;

        let active_tab = self.current_mut();
        if (cols, rows) != active_tab.last_grid {
            active_tab.last_grid = (cols, rows);
            if let Ok(mut b) = active_tab.buf.lock() {
                b.resize(cols, rows);
            }
            active_tab.pty.set_window_size(cols as u16, rows as u16);
        }

        // Render visible lines (combining scrollback tail + active screen rows).
        if let Ok(buf) = active_tab.buf.lock() {
            let sb_len = buf.scrollback.len();
            let off = active_tab.scroll_offset.min(sb_len);
            let total_lines = sb_len + buf.rows;
            let start_line = total_lines.saturating_sub(buf.rows + off);
            let mono = FontAtlas::for_face(FontFace::Mono);
            let text_y_pad = ((cell_h - font_px) * 0.5).round() as i32;

            for r in 0..buf.rows {
                let global_idx = start_line + r;
                let line = if global_idx < sb_len {
                    &buf.scrollback[global_idx]
                } else {
                    match buf.lines.get(global_idx - sb_len) {
                        Some(l) => l,
                        None => continue,
                    }
                };
                let y = py0 + (r as f32 * cell_h).round() as i32;
                let is_cursor_row = off == 0 && buf.cursor_visible && global_idx == sb_len + buf.cy;
                if active_tab.selected_row == Some(r) {
                    canvas.fill_rect(
                        Rect::new(
                            px0 - 2 * s,
                            y,
                            (cols as f32 * cell_w).ceil() as u32 + 4 * s as u32,
                            cell_h.ceil() as u32,
                        ),
                        ColorRgba::rgba(10, 132, 255, 62),
                    );
                }

                // Draw non-default cell backgrounds + batch contiguous runs of the same foreground color.
                let mut c = 0usize;
                while c < line.len().min(cols) {
                    let cell = line[c];
                    let x = px0 + (c as f32 * cell_w).round() as i32;
                    let is_cursor = is_cursor_row && c == buf.cx;
                    if let Some(bg) = if is_cursor {
                        Some(CURSOR_COLOR)
                    } else {
                        cell.bg
                    } {
                        canvas.fill_rect(
                            Rect::new(x, y, cell_w.ceil() as u32, cell_h.ceil() as u32),
                            bg,
                        );
                    }
                    c += 1;
                }

                let mut run_start = 0usize;
                let max_c = line.len().min(cols);
                while run_start < max_c {
                    if line[run_start].ch == ' ' {
                        run_start += 1;
                        continue;
                    }
                    let fg = line[run_start].fg;
                    let mut run_end = run_start + 1;
                    while run_end < max_c && line[run_end].fg == fg {
                        if is_cursor_row && (run_end == buf.cx || run_start == buf.cx) {
                            break;
                        }
                        run_end += 1;
                    }
                    let mut text = String::with_capacity(run_end - run_start);
                    for cell in &line[run_start..run_end] {
                        text.push(cell.ch);
                    }
                    let trimmed = text.trim_end();
                    if !trimmed.is_empty() {
                        let rx = px0 + (run_start as f32 * cell_w).round() as i32;
                        let draw_fg = if is_cursor_row && run_start == buf.cx {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            fg
                        };
                        let baseline_adj = mono.centered_text_y(y, cell_h.round() as u32, font_px);
                        let _ = text_y_pad;
                        canvas.draw_text_ttf(
                            rx,
                            baseline_adj,
                            trimmed,
                            draw_fg,
                            FontFace::Mono,
                            font_px,
                            None,
                        );
                    }
                    run_start = run_end;
                }

                // Draw crisp block cursor even when sitting on a blank cell.
                if is_cursor_row && buf.cx < cols {
                    let cx = px0 + (buf.cx as f32 * cell_w).round() as i32;
                    let ch_under = line.get(buf.cx).map(|cl| cl.ch).unwrap_or(' ');
                    if ch_under == ' ' {
                        canvas.fill_rect(
                            Rect::new(
                                cx,
                                y + s,
                                cell_w.ceil() as u32,
                                (cell_h - 2.0 * sf).max(4.0).ceil() as u32,
                            ),
                            CURSOR_COLOR,
                        );
                    }
                }
            }

            // Sleek scrollback thumb when scrolled or scrollback exists.
            if sb_len > 0 && off > 0 {
                let track_h = h.saturating_sub(hdr_h + 12 * s as u32);
                let thumb_h = ((track_h as f32 * buf.rows as f32) / total_lines.max(1) as f32)
                    .max(24.0 * sf)
                    .min(track_h as f32) as u32;
                let max_travel = track_h.saturating_sub(thumb_h) as f32;
                let frac = 1.0 - (off as f32 / sb_len.max(1) as f32);
                let ty = hdr_h as i32 + 6 * s + (frac * max_travel).round() as i32;
                canvas.fill_rounded_rect(
                    Rect::new(w as i32 - 7 * s, ty, 3 * s as u32, thumb_h),
                    1.5 * sf,
                    ColorRgba::rgba(255, 255, 255, 110),
                    None,
                );
            }
        }
    }
}

/// Domain-specific monospace ANSI SGR 16-color PTY cell-grid component.
/// Tab bar and toolbar chrome are composed separately via standard DLKit
/// `TabBarComponent` and `ToolbarComponent` widgets.
struct TerminalGridComponent {
    inner: std::rc::Rc<std::cell::RefCell<TerminalApp>>,
}

impl dl_kit::runtime::Component for TerminalGridComponent {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn clips_children(&self) -> bool {
        true
    }
    fn focus_policy(&self) -> dl_kit::runtime::FocusPolicy {
        dl_kit::runtime::FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: dl_kit::runtime::LayoutConstraints,
        _: &[dl_kit::runtime::MeasureResult],
        _: &dl_kit::runtime::Environment,
    ) -> dl_kit::runtime::MeasureResult {
        dl_kit::runtime::MeasureResult::new(constraints.max_w, constraints.max_h)
    }

    fn paint(
        &self,
        painter: &mut dl_kit::runtime::Painter<'_>,
        bounds: Rect,
        _: dl_kit::runtime::NodeInteraction,
        env: &dl_kit::runtime::Environment,
    ) {
        let mut inner = self.inner.borrow_mut();
        inner.on_scale_changed(env.scale);
        let s = inner.scale.max(1);
        let sf = s as f32;
        let canvas = painter.canvas_mut();
        let ox = bounds.x * s;
        let oy = bounds.y * s;
        let w = bounds.width.max(64) * s as u32;
        let h = bounds.height.max(64) * s as u32;
        canvas.fill_rect(Rect::new(ox, oy, w, h), TERM_BG);

        let (font_px, cell_w, cell_h) = TerminalApp::cell_metrics(s);
        let px0 = ox + PAD_X * s;
        let py0 = oy + PAD_Y * s;
        let avail_w = (w as i32 - PAD_X * s * 2).max(40) as f32;
        let avail_h = (h as i32 - PAD_Y * s * 2).max(20) as f32;
        let cols = (avail_w / cell_w).floor().max(10.0) as usize;
        let rows = (avail_h / cell_h).floor().max(4.0) as usize;

        let active_tab = inner.current_mut();
        if (cols, rows) != active_tab.last_grid {
            active_tab.last_grid = (cols, rows);
            if let Ok(mut b) = active_tab.buf.lock() {
                b.resize(cols, rows);
            }
            active_tab.pty.set_window_size(cols as u16, rows as u16);
        }

        if let Ok(buf) = active_tab.buf.lock() {
            let sb_len = buf.scrollback.len();
            let off = active_tab.scroll_offset.min(sb_len);
            let total_lines = sb_len + buf.rows;
            let start_line = total_lines.saturating_sub(buf.rows + off);
            let mono = FontAtlas::for_face(FontFace::Mono);
            for r in 0..buf.rows {
                let global_idx = start_line + r;
                let line = if global_idx < sb_len {
                    &buf.scrollback[global_idx]
                } else {
                    match buf.lines.get(global_idx - sb_len) {
                        Some(l) => l,
                        None => continue,
                    }
                };
                let y = py0 + (r as f32 * cell_h).round() as i32;
                let is_cursor_row = off == 0 && buf.cursor_visible && global_idx == sb_len + buf.cy;
                if active_tab.selected_row == Some(r) {
                    canvas.fill_rect(
                        Rect::new(
                            px0 - 2 * s,
                            y,
                            (cols as f32 * cell_w).ceil() as u32 + 4 * s as u32,
                            cell_h.ceil() as u32,
                        ),
                        ColorRgba::rgba(10, 132, 255, 62),
                    );
                }
                for (c, cell) in line.iter().take(cols).enumerate() {
                    let x = px0 + (c as f32 * cell_w).round() as i32;
                    let is_cursor = is_cursor_row && c == buf.cx;
                    if let Some(bg) = if is_cursor {
                        Some(CURSOR_COLOR)
                    } else {
                        cell.bg
                    } {
                        canvas.fill_rect(
                            Rect::new(x, y, cell_w.ceil() as u32, cell_h.ceil() as u32),
                            bg,
                        );
                    }
                }
                let mut run_start = 0usize;
                let max_c = line.len().min(cols);
                while run_start < max_c {
                    if line[run_start].ch == ' ' {
                        run_start += 1;
                        continue;
                    }
                    let fg = line[run_start].fg;
                    let mut run_end = run_start + 1;
                    while run_end < max_c && line[run_end].fg == fg {
                        if is_cursor_row && (run_end == buf.cx || run_start == buf.cx) {
                            break;
                        }
                        run_end += 1;
                    }
                    let text: String = line[run_start..run_end].iter().map(|cl| cl.ch).collect();
                    let trimmed = text.trim_end();
                    if !trimmed.is_empty() {
                        let rx = px0 + (run_start as f32 * cell_w).round() as i32;
                        let draw_fg = if is_cursor_row && run_start == buf.cx {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            fg
                        };
                        let by = mono.centered_text_y(y, cell_h.round() as u32, font_px);
                        canvas.draw_text_ttf(
                            rx,
                            by,
                            trimmed,
                            draw_fg,
                            FontFace::Mono,
                            font_px,
                            None,
                        );
                    }
                    run_start = run_end;
                }
                if is_cursor_row
                    && buf.cx < cols
                    && line.get(buf.cx).map(|cl| cl.ch).unwrap_or(' ') == ' '
                {
                    let cx = px0 + (buf.cx as f32 * cell_w).round() as i32;
                    canvas.fill_rect(
                        Rect::new(
                            cx,
                            y + s,
                            cell_w.ceil() as u32,
                            (cell_h - 2.0 * sf).max(4.0).ceil() as u32,
                        ),
                        CURSOR_COLOR,
                    );
                }
            }
        };
    }

    fn handle_event(
        &mut self,
        event: &dl_kit::runtime::UiEvent,
        ctx: &mut dl_kit::runtime::EventContext<'_>,
    ) -> dl_kit::runtime::EventOutcome {
        let mut inner = self.inner.borrow_mut();
        let dirty = match event {
            dl_kit::runtime::UiEvent::PointerDown { .. } => {
                ctx.request_focus = Some(ctx.node);
                false
            }
            dl_kit::runtime::UiEvent::TouchDown { slot, pos } => {
                ctx.request_focus = Some(ctx.node);
                inner.on_event(AppEvent::TouchDown {
                    slot: *slot,
                    x: pos.x,
                    y: pos.y,
                })
            }
            dl_kit::runtime::UiEvent::TouchMotion { slot, pos } => {
                inner.on_event(AppEvent::TouchMotion {
                    slot: *slot,
                    x: pos.x,
                    y: pos.y,
                })
            }
            dl_kit::runtime::UiEvent::TouchUp { slot, .. } => {
                inner.on_event(AppEvent::TouchUp { slot: *slot })
            }
            dl_kit::runtime::UiEvent::Scroll { dy, .. } => {
                inner.on_event(AppEvent::Scroll { dy: *dy as f64 })
            }
            dl_kit::runtime::UiEvent::KeyDown {
                keycode, modifiers, ..
            } => {
                inner.ctrl = modifiers.ctrl;
                inner.shift = modifiers.shift;
                inner.on_event(AppEvent::Key {
                    keycode: *keycode,
                    pressed: true,
                })
            }
            dl_kit::runtime::UiEvent::KeyUp {
                keycode, modifiers, ..
            } => {
                inner.ctrl = modifiers.ctrl;
                inner.shift = modifiers.shift;
                inner.on_event(AppEvent::Key {
                    keycode: *keycode,
                    pressed: false,
                })
            }
            dl_kit::runtime::UiEvent::Ime(dl_kit::runtime::ImeEvent::Commit(text)) => {
                if !text.is_empty() {
                    let tab = inner.current_mut();
                    tab.scroll_offset = 0;
                    tab.pty.write_bytes(text.as_bytes());
                    true
                } else {
                    false
                }
            }
            dl_kit::runtime::UiEvent::WindowScaleChanged(sc) => {
                inner.on_scale_changed(*sc);
                true
            }
            _ => false,
        };
        if dirty {
            ctx.dirty.insert(
                dl_kit::runtime::DirtyFlags::PAINT | dl_kit::runtime::DirtyFlags::SEMANTICS,
            );
            dl_kit::runtime::EventOutcome::StopPropagation
        } else {
            dl_kit::runtime::EventOutcome::Ignored
        }
    }

    fn semantics(
        &self,
        id: dl_kit::runtime::NodeId,
        bounds: Rect,
        state: dl_kit::runtime::NodeInteraction,
    ) -> Option<dl_kit::a11y::A11yNode> {
        let mut n = dl_kit::a11y::A11yNode::new(
            id.raw(),
            dl_kit::a11y::A11yRole::TextArea,
            "Terminal Grid",
            bounds,
        );
        n.focused = state.focused;
        Some(n)
    }
}

struct TerminalRuntimeApp {
    shared: std::rc::Rc<std::cell::RefCell<TerminalApp>>,
    tabs_node: Option<dl_kit::runtime::NodeId>,
    grid_node: Option<dl_kit::runtime::NodeId>,
    window_id: Option<dl_kit::runtime::WindowId>,
    last_synced_clip: String,
}

impl TerminalRuntimeApp {
    fn new(app: TerminalApp) -> Self {
        Self {
            shared: std::rc::Rc::new(std::cell::RefCell::new(app)),
            tabs_node: None,
            grid_node: None,
            window_id: None,
            last_synced_clip: String::new(),
        }
    }

    fn sync_tabs(&mut self, ctx: &mut dl_kit::runtime::AppContext) {
        use dl_kit::components::TabBarComponent;
        use dl_kit::runtime::DirtyFlags;
        let (Some(wid), Some(tn)) = (self.window_id, self.tabs_node) else {
            return;
        };
        let (labels, active) = {
            let app = self.shared.borrow();
            let labels: Vec<String> = app
                .tabs
                .iter()
                .map(|t| format!("{} {}", t.id, t.shell_name))
                .collect();
            (labels, app.active_tab.min(app.tabs.len().saturating_sub(1)))
        };
        if let Some(win) = ctx.window_mut(wid) {
            let _ = win.tree.update::<TabBarComponent, _>(
                tn,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tb| {
                    tb.tabs = labels;
                    tb.active = active;
                },
            );
            if let Some(gn) = self.grid_node {
                win.tree.mark_dirty(gn, DirtyFlags::PAINT);
            }
            win.mark_dirty();
        }
    }
}

impl dl_kit::runtime::Application for TerminalRuntimeApp {
    fn on_startup(&mut self, ctx: &mut dl_kit::runtime::AppContext) {
        use dl_kit::components::{
            StackComponent, TabBarComponent, ToolbarAction, ToolbarComponent,
        };
        use dl_kit::icon_system::IconName;
        use dl_kit::runtime::{
            mount_root, std_commands, CommandDescriptor, CommandId, LayoutStyle, LengthSpec,
            MenuBarModel, MenuModel, MenuNode, UiNode, WindowOptions,
        };
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.new_tab", "New Tab").category("Shell"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.close_tab", "Close Tab").category("Shell"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.toggle_split", "Toggle Split Pane").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.zoom_in", "Zoom In").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.zoom_out", "Zoom Out").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.zoom_reset", "Reset Zoom").category("View"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.find_next", "Find Next in Scrollback")
                .category("Edit"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new("terminal.select_line", "Select Active Line").category("Edit"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new(std_commands::edit_copy(), "Copy").category("Edit"),
        );
        ctx.commands.register_descriptor(
            CommandDescriptor::new(std_commands::edit_paste(), "Paste").category("Edit"),
        );
        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("Shell")
                    .push(MenuNode::action("terminal.new_tab"))
                    .push(MenuNode::action("terminal.close_tab")),
            )
            .add_menu(
                MenuModel::new("View")
                    .push(MenuNode::action("terminal.toggle_split"))
                    .separator()
                    .push(MenuNode::action("terminal.zoom_in"))
                    .push(MenuNode::action("terminal.zoom_out"))
                    .push(MenuNode::action("terminal.zoom_reset")),
            )
            .add_menu(
                MenuModel::new("Edit")
                    .push(MenuNode::action("terminal.select_line"))
                    .push(MenuNode::action(std_commands::edit_copy()))
                    .push(MenuNode::action(std_commands::edit_paste())),
            );
        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.terminal".into(),
            title: "Terminal".into(),
            initial_size: dl_core::Size::new(680, 440),
            min_size: dl_core::Size::new(300, 200),
            restore_key: Some("terminal-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);
        let sh_tab = std::rc::Rc::clone(&self.shared);
        let mut tab_bar = TabBarComponent::new(Vec::new(), 0);
        tab_bar.on_select = Some(Box::new(move |idx| {
            let mut app = sh_tab.borrow_mut();
            if idx < app.tabs.len() {
                app.active_tab = idx;
            }
        }));
        let toolbar = ToolbarComponent {
            actions: vec![
                ToolbarAction {
                    command: CommandId::new("terminal.new_tab"),
                    label: "+".into(),
                    icon: IconName::Plus,
                },
                ToolbarAction {
                    command: CommandId::new("terminal.select_line"),
                    label: "Sel".into(),
                    icon: IconName::Search,
                },
                ToolbarAction {
                    command: std_commands::edit_copy(),
                    label: "Copy".into(),
                    icon: IconName::Copy,
                },
                ToolbarAction {
                    command: std_commands::edit_paste(),
                    label: "Paste".into(),
                    icon: IconName::Paste,
                },
                ToolbarAction {
                    command: CommandId::new("terminal.close_tab"),
                    label: "Close".into(),
                    icon: IconName::WindowClose,
                },
            ],
        };
        let sh_grid = std::rc::Rc::clone(&self.shared);
        if let Some(win) = ctx.window_mut(wid) {
            let _ = mount_root(
                &mut win.tree,
                UiNode::new(StackComponent::column(2))
                    .key("terminal-root")
                    .child(
                        UiNode::new(StackComponent::row(6))
                            .child(UiNode::new(tab_bar).key("tabs").style(LayoutStyle {
                                width: LengthSpec::Grow(1.0),
                                ..LayoutStyle::default()
                            }))
                            .child(UiNode::new(toolbar).key("toolbar")),
                    )
                    .child(
                        UiNode::new(TerminalGridComponent { inner: sh_grid })
                            .key("term_grid")
                            .style(LayoutStyle {
                                height: LengthSpec::Grow(1.0),
                                ..LayoutStyle::default()
                            }),
                    ),
            );
            self.tabs_node = win.tree.find_by_key("tabs");
            self.grid_node = win.tree.find_by_key("term_grid");
            if let Some(gn) = self.grid_node {
                win.tree.set_focus(gn);
            }
        }
        self.sync_tabs(ctx);
    }

    fn on_tick(&mut self, ctx: &mut dl_kit::runtime::AppContext, _: f32) -> bool {
        let (Some(wid), Some(gn)) = (self.window_id, self.grid_node) else {
            return false;
        };
        let (dirty, clip_opt) = {
            let mut app = self.shared.borrow_mut();
            let d = app.on_event(AppEvent::Tick);
            let clip = if app.internal_clipboard != self.last_synced_clip
                && !app.internal_clipboard.is_empty()
            {
                self.last_synced_clip = app.internal_clipboard.clone();
                Some(app.internal_clipboard.clone())
            } else {
                None
            };
            (d, clip)
        };
        if let Some(c) = clip_opt {
            let _ = ctx.services.clipboard.write_text(&c);
        }
        if dirty {
            if let Some(win) = ctx.window_mut(wid) {
                win.tree.mark_dirty(gn, dl_kit::runtime::DirtyFlags::PAINT);
                win.mark_dirty();
            }
        }
        dirty
    }

    fn on_command(
        &mut self,
        ctx: &mut dl_kit::runtime::AppContext,
        _: dl_kit::runtime::WindowId,
        cmd: &dl_kit::runtime::CommandId,
    ) -> bool {
        let incoming = ctx.services.clipboard.read_text().ok().flatten();
        let (handled, write_clip) = {
            let mut app = self.shared.borrow_mut();
            match cmd.as_str() {
                "terminal.new_tab" => {
                    app.open_new_tab();
                    (true, None)
                }
                "terminal.close_tab" => {
                    let idx = app.active_tab;
                    if app.tabs.len() > 1 {
                        app.close_tab(idx);
                    }
                    (true, None)
                }
                "terminal.toggle_split" => {
                    app.split_pane = !app.split_pane;
                    (true, None)
                }
                "terminal.zoom_in" => {
                    app.font_scale_pct = (app.font_scale_pct + 10).min(200);
                    (true, None)
                }
                "terminal.zoom_out" => {
                    app.font_scale_pct = app.font_scale_pct.saturating_sub(10).max(70);
                    (true, None)
                }
                "terminal.zoom_reset" => {
                    app.font_scale_pct = 100;
                    (true, None)
                }
                "terminal.find_next" => {
                    let q = app.search_query.clone();
                    let next_off = app.current_mut().buf.lock().ok().and_then(|buf| {
                        let hits = buf.find_matches(&q);
                        let &(global_row, _) = hits.first()?;
                        let sb_len = buf.scrollback.len();
                        (global_row < sb_len).then_some(sb_len - global_row)
                    });
                    if let Some(off) = next_off {
                        app.current_mut().scroll_offset = off;
                    }
                    (true, None)
                }
                "terminal.select_line" => {
                    app.select_active_line();
                    (true, None)
                }
                "edit.copy" => {
                    app.copy_selected_line();
                    (
                        true,
                        (!app.internal_clipboard.is_empty())
                            .then(|| app.internal_clipboard.clone()),
                    )
                }
                "edit.paste" => {
                    if let Some(text) = incoming {
                        app.internal_clipboard = text;
                    }
                    app.paste_internal();
                    (true, None)
                }
                _ => (false, None),
            }
        };
        if let Some(text) = write_clip {
            self.last_synced_clip = text.clone();
            let _ = ctx.services.clipboard.write_text(&text);
        }
        if handled {
            self.sync_tabs(ctx);
        }
        handled
    }
}

fn main() {
    let app = match TerminalApp::new() {
        Ok(a) => a,
        Err(err) => {
            eprintln!("dl-terminal: {err}");
            std::process::exit(1);
        }
    };
    let runtime = dl_kit::runtime::AppRuntime::new(
        TerminalRuntimeApp::new(app),
        dl_kit::runtime::AppConfig {
            app_id: "org.dl.terminal".into(),
            name: "Terminal".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        dl_kit::runtime::Environment::default(),
        dl_platform_linux::services::linux_service_registry().with_in_memory_clipboard(),
    );
    if let Err(err) = dl_kit::run_application(runtime, Some(Duration::from_millis(33))) {
        eprintln!("dl-terminal: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_buffer_parses_cursor_clear_and_scroll() {
        let mut tb = TermBuffer::new(20, 3);
        tb.feed(b"hello\r\nworld\x1b[2J\x1b[1;1Hok");
        assert!(tb.row_string(0).starts_with("ok"));
        assert_eq!(tb.row_string(1).trim(), "");
    }

    #[test]
    fn parses_ansi_sgr_colors_and_osc_title() {
        let mut tb = TermBuffer::new(40, 6);
        tb.feed(b"\x1b]0;~/code\x07\x1b[32mOK\x1b[0m plain");
        assert_eq!(tb.window_title.as_deref(), Some("~/code"));
        assert_eq!(tb.lines[0][0].ch, 'O');
        assert_eq!(tb.lines[0][0].fg, ANSI_PALETTE[2]);
        assert_eq!(tb.lines[0][3].fg, DEFAULT_FG);
        assert!(tb.row_string(0).starts_with("OK plain"));
    }

    #[test]
    fn spawns_real_pty_and_captures_shell_output() {
        let sh = if std::path::Path::new("/system/bin/sh").is_file() {
            "/system/bin/sh"
        } else {
            "/bin/sh"
        };
        let pty = PtyChild::spawn(sh, &["-c", "printf 'PTY_REAL_OK\\n'"]).unwrap();
        let mut buf = TermBuffer::new(40, 8);
        let mut raw = [0u8; 512];
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let n = unsafe { libc::read(pty.master_fd(), raw.as_mut_ptr().cast(), raw.len()) };
            if n > 0 {
                buf.feed(&raw[..n as usize]);
                if buf.full_text().contains("PTY_REAL_OK") {
                    return;
                }
            } else {
                break;
            }
        }
        panic!(
            "did not observe PTY_REAL_OK in PTY output: {:?}",
            buf.full_text()
        );
    }

    #[test]
    fn maps_symbols_arrows_and_ctrl_sequences() {
        assert_eq!(evdev_to_bytes(30, false, false), Some(b"a".to_vec()));
        assert_eq!(evdev_to_bytes(30, true, false), Some(b"A".to_vec()));
        assert_eq!(evdev_to_bytes(46, false, true), Some(vec![0x03])); // Ctrl+C
        assert_eq!(evdev_to_bytes(26, false, false), Some(b"[".to_vec()));
        assert_eq!(evdev_to_bytes(43, true, false), Some(b"|".to_vec()));
        assert_eq!(evdev_to_bytes(103, false, false), Some(b"\x1b[A".to_vec()));
    }

    #[test]
    fn extracts_visible_lines_and_last_non_empty_row() {
        let mut tb = TermBuffer::new(32, 4);
        tb.feed(b"first\r\nsecond\r\nthird");
        assert_eq!(tb.last_non_empty_row(0), Some(2));
        assert_eq!(tb.extract_visible_lines(0, 1, 2), "second\nthird");
        tb.feed(b"\r\nfourth\r\nfifth");
        // "first" scrolled into scrollback[0]
        assert_eq!(tb.scrollback.len(), 1);
        assert_eq!(tb.extract_visible_lines(1, 0, 1), "first\nsecond");

        // Scrollback + active screen case-insensitive search.
        let hits = tb.find_matches("FIRST");
        assert_eq!(hits, vec![(0, 0)]);
        assert_eq!(tb.find_matches("fifth").len(), 1);
        assert!(tb.find_matches("absent").is_empty());
    }
}
