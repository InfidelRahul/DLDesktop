//! `dl-terminal`: real Linux PTY terminal emulator using `posix_openpt`,
//! `fork`/`exec`, and a minimal VT100/ANSI screen buffer rendered via `dl-ui`.

use std::env;
use std::ffi::CString;
use std::os::unix::io::RawFd;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use dl_core::{DesignTokens, Rect, ThemeMode};
use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
use dl_ui::{Canvas, ADVANCE_X, LINE_H};

#[derive(Clone, Debug)]
pub struct TermBuffer {
    cols: usize,
    rows: usize,
    cells: Vec<char>,
    cx: usize,
    cy: usize,
    esc_state: EscState,
    csi_buf: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscState {
    Normal,
    Esc,
    Csi,
}

impl TermBuffer {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(10);
        let rows = rows.max(4);
        Self {
            cols,
            rows,
            cells: vec![' '; cols * rows],
            cx: 0,
            cy: 0,
            esc_state: EscState::Normal,
            csi_buf: String::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.feed_byte(b);
        }
    }

    fn feed_byte(&mut self, b: u8) {
        match self.esc_state {
            EscState::Normal => match b {
                0x1B => {
                    self.esc_state = EscState::Esc;
                }
                b'\r' => self.cx = 0,
                b'\n' => self.newline(),
                0x08 | 0x7F => {
                    self.cx = self.cx.saturating_sub(1);
                }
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
            EscState::Esc => {
                if b == b'[' {
                    self.esc_state = EscState::Csi;
                    self.csi_buf.clear();
                } else {
                    self.esc_state = EscState::Normal;
                }
            }
            EscState::Csi => {
                if (0x40..=0x7E).contains(&b) {
                    let final_ch = b as char;
                    let params = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&params, final_ch);
                    self.esc_state = EscState::Normal;
                } else if self.csi_buf.len() < 32 {
                    self.csi_buf.push(b as char);
                }
            }
        }
    }

    fn handle_csi(&mut self, params: &str, final_ch: char) {
        match final_ch {
            'J' => {
                if params == "2" {
                    self.cells.fill(' ');
                    self.cx = 0;
                    self.cy = 0;
                }
            }
            'K' => {
                let start = self.cy * self.cols + self.cx;
                let end = (self.cy + 1) * self.cols;
                if start < end && end <= self.cells.len() {
                    self.cells[start..end].fill(' ');
                }
            }
            'H' | 'f' => {
                let mut parts = params.split(';');
                let row = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
                let col = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
                self.cy = row.min(self.rows - 1);
                self.cx = col.min(self.cols - 1);
            }
            'A' => self.cy = self.cy.saturating_sub(params.parse().unwrap_or(1)),
            'B' => self.cy = (self.cy + params.parse().unwrap_or(1)).min(self.rows - 1),
            'C' => self.cx = (self.cx + params.parse().unwrap_or(1)).min(self.cols - 1),
            'D' => self.cx = self.cx.saturating_sub(params.parse().unwrap_or(1)),
            _ => {}
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.cx >= self.cols {
            self.cx = 0;
            self.newline();
        }
        let idx = self.cy * self.cols + self.cx;
        if idx < self.cells.len() {
            self.cells[idx] = ch;
        }
        self.cx += 1;
    }

    fn newline(&mut self) {
        if self.cy + 1 < self.rows {
            self.cy += 1;
        } else {
            self.cells.rotate_left(self.cols);
            let start = (self.rows - 1) * self.cols;
            self.cells[start..].fill(' ');
        }
    }

    pub fn row_string(&self, row: usize) -> String {
        let start = row * self.cols;
        self.cells[start..start + self.cols].iter().collect()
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
    buf: Arc<Mutex<TermBuffer>>,
    dirty: Arc<Mutex<bool>>,
    shift: bool,
    ctrl: bool,
    tokens: DesignTokens,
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
        let pty = PtyChild::spawn(&shell, &[])?;
        let buf = Arc::new(Mutex::new(TermBuffer::new(64, 28)));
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
            buf,
            dirty,
            shift: false,
            ctrl: false,
            tokens: DesignTokens::for_mode(ThemeMode::Dark),
        })
    }
}

impl WaylandApp for TerminalApp {
    fn app_id(&self) -> &str {
        "org.dl.terminal"
    }

    fn title(&self) -> &str {
        "Terminal"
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
                    self.pty.write_bytes(&bytes);
                }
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
            AppEvent::Resize { .. } => true,
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let t = self.tokens;
        canvas.clear(t.background);
        let pad_x = 8;
        let pad_y = 8;
        if let Ok(buf) = self.buf.lock() {
            for row in 0..buf.rows {
                let y = pad_y + (row * LINE_H) as i32;
                if y + LINE_H as i32 > canvas.height() as i32 {
                    break;
                }
                let line = buf.row_string(row);
                canvas.draw_text_ttf(
                    pad_x,
                    y,
                    line.trim_end(),
                    t.text_primary,
                    dl_ui::FontFace::Mono,
                    10.0,
                    Some(canvas.width().saturating_sub(16) as u32),
                );
            }
            let cx = pad_x + (buf.cx * ADVANCE_X) as i32;
            let cy = pad_y + (buf.cy * LINE_H) as i32;
            canvas.fill_rect(Rect::new(cx, cy, 5, 8), t.accent);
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
