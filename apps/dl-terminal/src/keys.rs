// SPDX-License-Identifier: MIT OR Apache-2.0
//! Keyboard encoding (evdev + modifiers -> ANSI/VT bytes) and configurable
//! shortcut matching for `dl-terminal`.

use crate::config::KeybindingsConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalAction {
    NewTab,
    CloseTab,
    SplitTerminal,
    SplitHorizontal,
    SplitVertical,
    Search,
    Copy,
    Paste,
    NextTab,
    PrevTab,
    Clear,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FocusNextPane,
    ClosePane,
    RenameTab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub keycode: u32,
}

impl Shortcut {
    pub fn parse(spec: &str) -> Option<Self> {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut key_tok = None;
        for part in spec.split('+') {
            let t = part.trim().to_ascii_lowercase();
            match t.as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "meta" => alt = true,
                "" => {}
                other => key_tok = Some(other.to_owned()),
            }
        }
        let keycode = key_name_to_evdev(key_tok.as_deref()?)?;
        Some(Self {
            ctrl,
            shift,
            alt,
            keycode,
        })
    }

    pub fn matches(&self, keycode: u32, ctrl: bool, shift: bool, alt: bool) -> bool {
        self.keycode == keycode && self.ctrl == ctrl && self.shift == shift && self.alt == alt
    }
}

#[derive(Clone, Debug)]
pub struct ShortcutTable {
    entries: Vec<(Shortcut, TerminalAction)>,
}

impl ShortcutTable {
    pub fn from_config(cfg: &KeybindingsConfig) -> Self {
        let raw = [
            (&cfg.new_tab, TerminalAction::NewTab),
            (&cfg.close_tab, TerminalAction::CloseTab),
            (&cfg.split_terminal, TerminalAction::SplitTerminal),
            (&cfg.split_horizontal, TerminalAction::SplitHorizontal),
            (&cfg.split_vertical, TerminalAction::SplitVertical),
            (&cfg.search, TerminalAction::Search),
            (&cfg.copy, TerminalAction::Copy),
            (&cfg.paste, TerminalAction::Paste),
            (&cfg.next_tab, TerminalAction::NextTab),
            (&cfg.prev_tab, TerminalAction::PrevTab),
            (&cfg.clear, TerminalAction::Clear),
            (&cfg.zoom_in, TerminalAction::ZoomIn),
            (&cfg.zoom_out, TerminalAction::ZoomOut),
            (&cfg.zoom_reset, TerminalAction::ZoomReset),
            (&cfg.focus_next_pane, TerminalAction::FocusNextPane),
            (&cfg.close_pane, TerminalAction::ClosePane),
            (&cfg.rename_tab, TerminalAction::RenameTab),
        ];
        let mut entries = Vec::new();
        for (spec, action) in raw {
            if let Some(sc) = Shortcut::parse(spec) {
                entries.push((sc, action));
            }
        }
        Self { entries }
    }

    pub fn resolve(
        &self,
        keycode: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<TerminalAction> {
        self.entries
            .iter()
            .find(|(sc, _)| sc.matches(keycode, ctrl, shift, alt))
            .map(|(_, action)| *action)
    }
}

fn key_name_to_evdev(name: &str) -> Option<u32> {
    match name {
        "esc" | "escape" => Some(1),
        "1" => Some(2),
        "2" => Some(3),
        "3" => Some(4),
        "4" => Some(5),
        "5" => Some(6),
        "6" => Some(7),
        "7" => Some(8),
        "8" => Some(9),
        "9" => Some(10),
        "0" => Some(11),
        "-" | "minus" => Some(12),
        "=" | "equal" | "plus" => Some(13),
        "backspace" => Some(14),
        "tab" => Some(15),
        "q" => Some(16),
        "w" => Some(17),
        "e" => Some(18),
        "r" => Some(19),
        "t" => Some(20),
        "y" => Some(21),
        "u" => Some(22),
        "i" => Some(23),
        "o" => Some(24),
        "p" => Some(25),
        "[" | "bracketleft" => Some(26),
        "]" | "bracketright" => Some(27),
        "enter" | "return" => Some(28),
        "a" => Some(30),
        "s" => Some(31),
        "d" => Some(32),
        "f" => Some(33),
        "g" => Some(34),
        "h" => Some(35),
        "j" => Some(36),
        "k" => Some(37),
        "l" => Some(38),
        "z" => Some(44),
        "x" => Some(45),
        "c" => Some(46),
        "v" => Some(47),
        "b" => Some(48),
        "n" => Some(49),
        "m" => Some(50),
        "space" => Some(57),
        _ => None,
    }
}

/// Encodes an evdev keycode + modifiers into VT/xterm input bytes.
pub fn evdev_to_bytes(
    keycode: u32,
    shift: bool,
    ctrl: bool,
    alt: bool,
    app_cursor: bool,
) -> Option<Vec<u8>> {
    let mod_param = 1u8 + u8::from(shift) + (u8::from(alt) * 2) + (u8::from(ctrl) * 4);
    let arrow = |letter: char| -> Vec<u8> {
        if mod_param > 1 {
            format!("\x1b[1;{mod_param}{letter}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };
    let tilde = |num: u8| -> Vec<u8> {
        if mod_param > 1 {
            format!("\x1b[{num};{mod_param}~").into_bytes()
        } else {
            format!("\x1b[{num}~").into_bytes()
        }
    };

    match keycode {
        1 => return Some(vec![0x1B]),
        14 => return Some(if alt { vec![0x1B, 0x7F] } else { vec![0x7F] }),
        15 => {
            return Some(if shift {
                b"\x1b[Z".to_vec()
            } else {
                vec![b'\t']
            })
        }
        28 => return Some(if alt { vec![0x1B, b'\r'] } else { vec![b'\r'] }),
        103 => return Some(arrow('A')), // Up
        108 => return Some(arrow('B')), // Down
        106 => return Some(arrow('C')), // Right
        105 => return Some(arrow('D')), // Left
        102 => return Some(arrow('H')), // Home
        107 => return Some(arrow('F')), // End
        110 => return Some(tilde(2)),   // Insert
        111 => return Some(tilde(3)),   // Delete
        104 => return Some(tilde(5)),   // PageUp
        109 => return Some(tilde(6)),   // PageDown
        59 => return Some(b"\x1bOP".to_vec()),
        60 => return Some(b"\x1bOQ".to_vec()),
        61 => return Some(b"\x1bOR".to_vec()),
        62 => return Some(b"\x1bOS".to_vec()),
        63 => return Some(tilde(15)), // F5
        64 => return Some(tilde(17)), // F6
        65 => return Some(tilde(18)), // F7
        66 => return Some(tilde(19)), // F8
        67 => return Some(tilde(20)), // F9
        68 => return Some(tilde(21)), // F10
        87 => return Some(tilde(23)), // F11
        88 => return Some(tilde(24)), // F12
        _ => {}
    }

    let ch = evdev_printable(keycode, shift)?;
    if ctrl {
        let lower = ch.to_ascii_lowercase();
        let ctrl_byte = if lower.is_ascii_lowercase() {
            Some((lower as u8) - b'a' + 1)
        } else {
            match ch {
                ' ' | '@' => Some(0x00),
                '[' => Some(0x1B),
                '\\' => Some(0x1C),
                ']' => Some(0x1D),
                '^' | '_' => Some(0x1F),
                _ => None,
            }
        };
        if let Some(byte) = ctrl_byte {
            return Some(if alt { vec![0x1B, byte] } else { vec![byte] });
        }
    }

    let mut out = if alt { vec![0x1B] } else { Vec::new() };
    let mut buf = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    Some(out)
}

/// Frames pasted bytes with bracketed-paste markers when enabled by the shell.
pub fn encode_paste(text: &str, bracketed_paste: bool) -> Vec<u8> {
    if bracketed_paste {
        let mut out = Vec::with_capacity(text.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        text.as_bytes().to_vec()
    }
}

fn evdev_printable(keycode: u32, shift: bool) -> Option<char> {
    Some(match keycode {
        57 => ' ',
        2..=11 => {
            let unshift = b"1234567890";
            let shifted = b"!@#$%^&*()";
            let idx = (keycode - 2) as usize;
            (if shift { shifted[idx] } else { unshift[idx] }) as char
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_keys_modifiers_and_bracketed_paste() {
        assert_eq!(
            evdev_to_bytes(30, false, false, false, false),
            Some(b"a".to_vec())
        );
        assert_eq!(
            evdev_to_bytes(30, true, false, false, false),
            Some(b"A".to_vec())
        );
        assert_eq!(
            evdev_to_bytes(46, false, true, false, false),
            Some(vec![0x03])
        );
        assert_eq!(
            evdev_to_bytes(103, false, false, false, false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            evdev_to_bytes(103, false, false, false, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            evdev_to_bytes(103, false, true, false, false),
            Some(b"\x1b[1;5A".to_vec())
        );
        assert_eq!(
            evdev_to_bytes(15, true, false, false, false),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            evdev_to_bytes(104, false, false, false, false),
            Some(b"\x1b[5~".to_vec())
        );
        assert_eq!(
            encode_paste("echo hi", true),
            b"\x1b[200~echo hi\x1b[201~".to_vec()
        );
    }

    #[test]
    fn resolves_default_developer_shortcuts() {
        let table = ShortcutTable::from_config(&KeybindingsConfig::default());
        assert_eq!(
            table.resolve(20, true, true, false),
            Some(TerminalAction::NewTab)
        );
        assert_eq!(
            table.resolve(17, true, true, false),
            Some(TerminalAction::CloseTab)
        );
        assert_eq!(
            table.resolve(6, true, true, false),
            Some(TerminalAction::SplitTerminal)
        );
        assert_eq!(
            table.resolve(33, true, true, false),
            Some(TerminalAction::Search)
        );
        assert_eq!(
            table.resolve(46, true, true, false),
            Some(TerminalAction::Copy)
        );
        assert_eq!(
            table.resolve(47, true, true, false),
            Some(TerminalAction::Paste)
        );
        assert_eq!(
            table.resolve(15, true, false, false),
            Some(TerminalAction::NextTab)
        );
        assert_eq!(
            table.resolve(15, true, true, false),
            Some(TerminalAction::PrevTab)
        );
        // Plain Ctrl+C goes to the shell, NOT the copy action.
        assert_eq!(table.resolve(46, true, false, false), None);
    }
}
