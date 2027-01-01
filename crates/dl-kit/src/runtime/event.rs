// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unified normalized UI events, keyboard modifiers, capture/target/bubble
//! dispatch phases, and explicit consumption/cancellation outcomes.

use dl_core::{Point, Size};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };

    pub fn is_empty(self) -> bool {
        !self.ctrl && !self.alt && !self.shift && !self.meta
    }

    pub fn matches_shortcut_mods(self, other: Self) -> bool {
        self.ctrl == other.ctrl
            && self.alt == other.alt
            && self.shift == other.shift
            && self.meta == other.meta
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
    Other(u32),
}

impl PointerButton {
    pub fn from_linux_button(code: u32) -> Self {
        match code {
            0x110 | 1 => Self::Primary,
            0x111 | 2 => Self::Secondary,
            0x112 | 3 => Self::Middle,
            other => Self::Other(other),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touch,
    Trackpad,
    Stylus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventPhase {
    Capture,
    Target,
    Bubble,
}

/// Result returned by a component event handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventOutcome {
    /// Event was not handled; propagation continues.
    Ignored,
    /// Event was handled and default fallback actions should not run.
    Handled,
    /// Event was handled and propagation stops immediately.
    StopPropagation,
    /// Event cancelled (e.g., gesture aborted or modal blocked input).
    Cancelled,
}

impl EventOutcome {
    pub fn is_consumed(self) -> bool {
        !matches!(self, Self::Ignored)
    }

    pub fn stops_propagation(self) -> bool {
        matches!(self, Self::StopPropagation | Self::Cancelled)
    }
}

/// Accessibility-invoked action dispatched straight to the target node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum A11yAction {
    Activate,
    Increment,
    Decrement,
    Focus,
    Expand,
    Collapse,
    SetValue(String),
    ScrollToVisible,
}

/// Input-method composition event payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    Preedit {
        text: String,
        cursor_start: usize,
        cursor_end: usize,
    },
    Commit(String),
    DeleteSurrounding {
        before_chars: usize,
        after_chars: usize,
    },
    Cancel,
}

/// Drag-and-drop payload event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragEvent {
    Enter {
        pos: Point,
        mime_type: String,
    },
    Motion {
        pos: Point,
    },
    Drop {
        pos: Point,
        mime_type: String,
        payload: String,
    },
    Leave,
}

/// Trackpad / multi-touch gesture event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GesturePayload {
    Pinch { scale_delta: f32, center: Point },
    Pan { dx: f32, dy: f32 },
    Swipe { dx: f32, dy: f32 },
    Rotate { angle_delta_rad: f32, center: Point },
}

/// Normalized UI event shared by headless tests, Wayland hosting, and components.
#[derive(Clone, Debug, PartialEq)]
pub enum UiEvent {
    PointerMove {
        pos: Point,
        kind: PointerKind,
        modifiers: Modifiers,
    },
    PointerDown {
        pos: Point,
        button: PointerButton,
        kind: PointerKind,
        modifiers: Modifiers,
        click_count: u8,
    },
    PointerUp {
        pos: Point,
        button: PointerButton,
        kind: PointerKind,
        modifiers: Modifiers,
    },
    PointerEnter {
        pos: Point,
    },
    PointerLeave,
    PointerCancel,
    TouchDown {
        slot: i32,
        pos: Point,
    },
    TouchMotion {
        slot: i32,
        pos: Point,
    },
    TouchUp {
        slot: i32,
        pos: Point,
    },
    TouchCancel {
        slot: i32,
    },
    StylusInput {
        pos: Point,
        pressure: f32,
        hovering: bool,
    },
    Scroll {
        pos: Point,
        dx: f32,
        dy: f32,
        modifiers: Modifiers,
    },
    Gesture(GesturePayload),
    KeyDown {
        keycode: u32,
        text: Option<String>,
        modifiers: Modifiers,
        repeat: bool,
    },
    KeyUp {
        keycode: u32,
        modifiers: Modifiers,
    },
    Ime(ImeEvent),
    Drag(DragEvent),
    FocusGained,
    FocusLost,
    WindowResized(Size),
    WindowScaleChanged(i32),
    /// Exact fractional rendering scale update in 1/120th units (`180 = 1.5x`, `240 = 2.0x`).
    WindowScale120Changed(u32),
    /// Compositor-negotiated decoration ownership (`true` = server-side decorations).
    WindowDecorationChanged(bool),
    WindowCloseRequested,
    Accessibility(A11yAction),
}

impl UiEvent {
    pub fn pointer_position(&self) -> Option<Point> {
        match self {
            Self::PointerMove { pos, .. }
            | Self::PointerDown { pos, .. }
            | Self::PointerUp { pos, .. }
            | Self::PointerEnter { pos }
            | Self::TouchDown { pos, .. }
            | Self::TouchMotion { pos, .. }
            | Self::TouchUp { pos, .. }
            | Self::StylusInput { pos, .. }
            | Self::Scroll { pos, .. } => Some(*pos),
            Self::Drag(
                DragEvent::Enter { pos, .. }
                | DragEvent::Motion { pos }
                | DragEvent::Drop { pos, .. },
            ) => Some(*pos),
            Self::Gesture(
                GesturePayload::Pinch { center, .. } | GesturePayload::Rotate { center, .. },
            ) => Some(*center),
            _ => None,
        }
    }

    pub fn is_keyboard(&self) -> bool {
        matches!(
            self,
            Self::KeyDown { .. } | Self::KeyUp { .. } | Self::Ime(_)
        )
    }

    pub fn is_pointer_or_touch(&self) -> bool {
        matches!(
            self,
            Self::PointerMove { .. }
                | Self::PointerDown { .. }
                | Self::PointerUp { .. }
                | Self::PointerEnter { .. }
                | Self::PointerLeave
                | Self::PointerCancel
                | Self::TouchDown { .. }
                | Self::TouchMotion { .. }
                | Self::TouchUp { .. }
                | Self::TouchCancel { .. }
                | Self::StylusInput { .. }
                | Self::Scroll { .. }
                | Self::Gesture(_)
        )
    }
}

/// Well-known Linux evdev keycodes used consistently across Wayland and tests.
pub mod keycode {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const TAB: u32 = 15;
    pub const ENTER: u32 = 28;
    pub const SPACE: u32 = 57;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const UP: u32 = 103;
    pub const DOWN: u32 = 108;
    pub const HOME: u32 = 102;
    pub const END: u32 = 107;
    pub const PAGE_UP: u32 = 104;
    pub const PAGE_DOWN: u32 = 109;
    pub const DELETE: u32 = 111;
    pub const KEY_0: u32 = 11;
    pub const KEY_MINUS: u32 = 12;
    pub const KEY_EQUAL: u32 = 13;
    pub const KEY_A: u32 = 30;
    pub const KEY_B: u32 = 48;
    pub const KEY_C: u32 = 46;
    pub const KEY_D: u32 = 32;
    pub const KEY_E: u32 = 18;
    pub const KEY_F: u32 = 33;
    pub const KEY_G: u32 = 34;
    pub const KEY_H: u32 = 35;
    pub const KEY_L: u32 = 38;
    pub const KEY_N: u32 = 49;
    pub const KEY_O: u32 = 24;
    pub const KEY_P: u32 = 25;
    pub const KEY_Q: u32 = 16;
    pub const KEY_R: u32 = 19;
    pub const KEY_S: u32 = 31;
    pub const KEY_V: u32 = 47;
    pub const KEY_W: u32 = 17;
    pub const KEY_X: u32 = 45;
    pub const KEY_Y: u32 = 21;
    pub const KEY_Z: u32 = 44;
    pub const LEFT_SHIFT: u32 = 42;
    pub const RIGHT_SHIFT: u32 = 54;
    pub const LEFT_CTRL: u32 = 29;
    pub const RIGHT_CTRL: u32 = 97;
    pub const LEFT_ALT: u32 = 56;
    pub const RIGHT_ALT: u32 = 100;
    pub const LEFT_META: u32 = 125;
    pub const RIGHT_META: u32 = 126;

    /// Fallback US-layout evdev-to-printable-char decoder when no XKB keymap is bound.
    pub fn evdev_to_char(code: u32, shift: bool) -> Option<char> {
        let ch = match (code, shift) {
            (2, false) => '1',
            (2, true) => '!',
            (3, false) => '2',
            (3, true) => '@',
            (4, false) => '3',
            (4, true) => '#',
            (5, false) => '4',
            (5, true) => '$',
            (6, false) => '5',
            (6, true) => '%',
            (7, false) => '6',
            (7, true) => '^',
            (8, false) => '7',
            (8, true) => '&',
            (9, false) => '8',
            (9, true) => '*',
            (10, false) => '9',
            (10, true) => '(',
            (11, false) => '0',
            (11, true) => ')',
            (12, false) => '-',
            (12, true) => '_',
            (13, false) => '=',
            (13, true) => '+',
            (16, s) => {
                if s {
                    'Q'
                } else {
                    'q'
                }
            }
            (17, s) => {
                if s {
                    'W'
                } else {
                    'w'
                }
            }
            (18, s) => {
                if s {
                    'E'
                } else {
                    'e'
                }
            }
            (19, s) => {
                if s {
                    'R'
                } else {
                    'r'
                }
            }
            (20, s) => {
                if s {
                    'T'
                } else {
                    't'
                }
            }
            (21, s) => {
                if s {
                    'Y'
                } else {
                    'y'
                }
            }
            (22, s) => {
                if s {
                    'U'
                } else {
                    'u'
                }
            }
            (23, s) => {
                if s {
                    'I'
                } else {
                    'i'
                }
            }
            (24, s) => {
                if s {
                    'O'
                } else {
                    'o'
                }
            }
            (25, s) => {
                if s {
                    'P'
                } else {
                    'p'
                }
            }
            (26, false) => '[',
            (26, true) => '{',
            (27, false) => ']',
            (27, true) => '}',
            (30, s) => {
                if s {
                    'A'
                } else {
                    'a'
                }
            }
            (31, s) => {
                if s {
                    'S'
                } else {
                    's'
                }
            }
            (32, s) => {
                if s {
                    'D'
                } else {
                    'd'
                }
            }
            (33, s) => {
                if s {
                    'F'
                } else {
                    'f'
                }
            }
            (34, s) => {
                if s {
                    'G'
                } else {
                    'g'
                }
            }
            (35, s) => {
                if s {
                    'H'
                } else {
                    'h'
                }
            }
            (36, s) => {
                if s {
                    'J'
                } else {
                    'j'
                }
            }
            (37, s) => {
                if s {
                    'K'
                } else {
                    'k'
                }
            }
            (38, s) => {
                if s {
                    'L'
                } else {
                    'l'
                }
            }
            (39, false) => ';',
            (39, true) => ':',
            (40, false) => '\'',
            (40, true) => '"',
            (41, false) => '`',
            (41, true) => '~',
            (43, false) => '\\',
            (43, true) => '|',
            (44, s) => {
                if s {
                    'Z'
                } else {
                    'z'
                }
            }
            (45, s) => {
                if s {
                    'X'
                } else {
                    'x'
                }
            }
            (46, s) => {
                if s {
                    'C'
                } else {
                    'c'
                }
            }
            (47, s) => {
                if s {
                    'V'
                } else {
                    'v'
                }
            }
            (48, s) => {
                if s {
                    'B'
                } else {
                    'b'
                }
            }
            (49, s) => {
                if s {
                    'N'
                } else {
                    'n'
                }
            }
            (50, s) => {
                if s {
                    'M'
                } else {
                    'm'
                }
            }
            (51, false) => ',',
            (51, true) => '<',
            (52, false) => '.',
            (52, true) => '>',
            (53, false) => '/',
            (53, true) => '?',
            (57, _) => ' ',
            _ => return None,
        };
        Some(ch)
    }
}
