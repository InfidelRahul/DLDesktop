//! `dl-terminal`: macOS-inspired HiDPI Linux PTY terminal emulator using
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
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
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

/// Vibrant macOS-inspired ANSI 16-color dark palette.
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
        Self { ch: ' ', fg: DEFAULT_FG, bg: None, bold: false }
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
                let row = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
                let col = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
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
            *cell = Cell { ch, fg, bg, bold: self.cur_bold };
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
                return Err(format!("posix_openpt failed: {}", std::io::Error::last_os_error()));
            }
            if libc::grantpt(master) != 0 || libc::unlockpt(master) != 0 {
                libc::close(master);
                return Err(format!("grantpt/unlockpt failed: {}", std::io::Error::last_os_error()));
            }
            let name_ptr = libc::ptsname(master);
            if name_ptr.is_null() {
                libc::close(master);
                return Err("ptsname returned null".into());
            }
            let slave_path = std::ffi::CStr::from_ptr(name_ptr).to_owned();
            let prog_c = CString::new(shell).map_err(|_| "invalid shell path")?;
            let mut argv_c = vec![prog_c.clone()];
            for a in args {
                argv_c.push(CString::new(*a).map_err(|_| "invalid arg")?);
            }
            let mut argv_ptrs: Vec<*const libc::c_char> = argv_c.iter().map(|s| s.as_ptr()).collect();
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
                libc::execv(prog_c.as_ptr(), argv_ptrs.as_ptr());
                libc::_exit(127);
            }
            Ok(Self { master_fd: master, pid })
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
        // SAFETY: terminates and reaps the direct PTY child owned by `self`.
        unsafe {
            if self.pid > 1 {
                libc::kill(self.pid, libc::SIGTERM);
                let mut status = 0;
                libc::waitpid(self.pid, &mut status, 0);
            }
            if self.master_fd >= 0 {
                libc::close(self.master_fd);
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
        103 => return Some(b"\x1b[A".to_vec()), // Up
        108 => return Some(b"\x1b[B".to_vec()), // Down
        106 => return Some(b"\x1b[C".to_vec()), // Right
        105 => return Some(b"\x1b[D".to_vec()), // Left
        102 => return Some(b"\x1b[H".to_vec()), // Home
        107 => return Some(b"\x1b[F".to_vec()), // End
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
        16 => if shift { 'Q' } else { 'q' },
        17 => if shift { 'W' } else { 'w' },
        18 => if shift { 'E' } else { 'e' },
        19 => if shift { 'R' } else { 'r' },
        20 => if shift { 'T' } else { 't' },
        21 => if shift { 'Y' } else { 'y' },
        22 => if shift { 'U' } else { 'u' },
        23 => if shift { 'I' } else { 'i' },
        24 => if shift { 'O' } else { 'o' },
        25 => if shift { 'P' } else { 'p' },
        26 => if shift { '{' } else { '[' },
        27 => if shift { '}' } else { ']' },
        30 => if shift { 'A' } else { 'a' },
        31 => if shift { 'S' } else { 's' },
        32 => if shift { 'D' } else { 'd' },
        33 => if shift { 'F' } else { 'f' },
        34 => if shift { 'G' } else { 'g' },
        35 => if shift { 'H' } else { 'h' },
        36 => if shift { 'J' } else { 'j' },
        37 => if shift { 'K' } else { 'k' },
        38 => if shift { 'L' } else { 'l' },
        39 => if shift { ':' } else { ';' },
        40 => if shift { '"' } else { '\'' },
        41 => if shift { '~' } else { '`' },
        43 => if shift { '|' } else { '\\' },
        44 => if shift { 'Z' } else { 'z' },
        45 => if shift { 'X' } else { 'x' },
        46 => if shift { 'C' } else { 'c' },
        47 => if shift { 'V' } else { 'v' },
        48 => if shift { 'B' } else { 'b' },
        49 => if shift { 'N' } else { 'n' },
        50 => if shift { 'M' } else { 'm' },
        12 => if shift { '_' } else { '-' },
        13 => if shift { '+' } else { '=' },
        51 => if shift { '<' } else { ',' },
        52 => if shift { '>' } else { '.' },
        53 => if shift { '?' } else { '/' },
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

struct TerminalApp {
    pty: PtyChild,
    shell_name: String,
    buf: Arc<Mutex<TermBuffer>>,
    dirty: Arc<Mutex<bool>>,
    shift: bool,
    ctrl: bool,
    scale: i32,
    logical_w: u32,
    logical_h: u32,
    last_grid: (usize, usize),
    scroll_offset: usize,
    touch_drag_y: Option<(i32, usize)>,
}

impl TerminalApp {
    fn new() -> Result<Self, String> {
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
            pty,
            shell_name,
            buf,
            dirty,
            shift: false,
            ctrl: false,
            scale: 1,
            logical_w: 640,
            logical_h: 400,
            last_grid: (80, 24),
            scroll_offset: 0,
            touch_drag_y: None,
        })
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
            AppEvent::Key { keycode: 42 | 54, pressed } => {
                self.shift = pressed;
                false
            }
            AppEvent::Key { keycode: 29 | 97, pressed } => {
                self.ctrl = pressed;
                false
            }
            AppEvent::Key { keycode, pressed: true } => {
                if let Some(bytes) = evdev_to_bytes(keycode, self.shift, self.ctrl) {
                    self.scroll_offset = 0;
                    self.pty.write_bytes(&bytes);
                }
                false
            }
            AppEvent::Scroll { dy } => {
                let max_sb = self.buf.lock().map(|b| b.scrollback.len()).unwrap_or(0);
                let step = (dy / 12.0).round() as i32;
                let next = (self.scroll_offset as i32 - step).clamp(0, max_sb as i32) as usize;
                if next != self.scroll_offset {
                    self.scroll_offset = next;
                    return true;
                }
                false
            }
            AppEvent::TouchDown { y, .. } => {
                self.touch_drag_y = Some((y, self.scroll_offset));
                false
            }
            AppEvent::TouchMotion { y, .. } => {
                if let Some((sy, start_off)) = self.touch_drag_y {
                    let max_sb = self.buf.lock().map(|b| b.scrollback.len()).unwrap_or(0);
                    let delta_rows = (y - sy) / 18;
                    let next = (start_off as i32 + delta_rows).clamp(0, max_sb as i32) as usize;
                    if next != self.scroll_offset {
                        self.scroll_offset = next;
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
        self.logical_w = w / s as u32;
        self.logical_h = h / s as u32;

        canvas.clear(TERM_BG);

        // macOS-inspired subtle single-tab info strip separated by a 1px hairline.
        let hdr_h = HEADER_H * s as u32;
        canvas.fill_rect(Rect::new(0, 0, w, hdr_h), HEADER_BG);
        canvas.fill_rect(Rect::new(0, hdr_h as i32 - 1, w, 1), HAIRLINE);

        let (font_px, cell_w, cell_h) = Self::cell_metrics(s);
        let px0 = PAD_X * s;
        let py0 = hdr_h as i32 + PAD_Y * s;
        let avail_w = (w as i32 - px0 * 2).max(40) as f32;
        let avail_h = (h as i32 - py0 - PAD_Y * s).max(20) as f32;
        let cols = (avail_w / cell_w).floor().max(10.0) as usize;
        let rows = (avail_h / cell_h).floor().max(4.0) as usize;

        if (cols, rows) != self.last_grid {
            self.last_grid = (cols, rows);
            if let Ok(mut b) = self.buf.lock() {
                b.resize(cols, rows);
            }
            self.pty.set_window_size(cols as u16, rows as u16);
        }

        let sans = FontAtlas::for_face(FontFace::Sans);
        let header_title = self
            .buf
            .lock()
            .ok()
            .and_then(|b| b.window_title.clone())
            .unwrap_or_else(|| format!("{}  —  {}×{}", self.shell_name, cols, rows));
        canvas.draw_bootstrap_icon(
            Rect::new(12 * s, 7 * s, 14 * s as u32, 14 * s as u32),
            BootstrapIcon::Terminal,
            DIM_FG,
        );
        let hy = sans.centered_text_y(0, hdr_h, 11.5 * sf);
        canvas.draw_text_ttf(
            32 * s,
            hy,
            &header_title,
            DEFAULT_FG,
            FontFace::SansBold,
            11.5 * sf,
            Some(w.saturating_sub(48 * s as u32)),
        );

        // Render visible lines (combining scrollback tail + active screen rows).
        if let Ok(buf) = self.buf.lock() {
            let sb_len = buf.scrollback.len();
            let off = self.scroll_offset.min(sb_len);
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

                // Draw non-default cell backgrounds + batch contiguous runs of the same foreground color.
                let mut c = 0usize;
                while c < line.len().min(cols) {
                    let cell = line[c];
                    let x = px0 + (c as f32 * cell_w).round() as i32;
                    let is_cursor = is_cursor_row && c == buf.cx;
                    if let Some(bg) = if is_cursor { Some(CURSOR_COLOR) } else { cell.bg } {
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
                            Rect::new(cx, y + s, cell_w.ceil() as u32, (cell_h - 2.0 * sf).max(4.0).ceil() as u32),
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

fn main() {
    let mut app = match TerminalApp::new() {
        Ok(a) => a,
        Err(err) => {
            eprintln!("dl-terminal: {err}");
            std::process::exit(1);
        }
    };
    if let Err(err) = run_app(&mut app, Some(Duration::from_millis(33))) {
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
        panic!("did not observe PTY_REAL_OK in PTY output: {:?}", buf.full_text());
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
}
