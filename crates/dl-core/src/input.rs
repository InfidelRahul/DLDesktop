// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unified input-source identification, device capability metadata, hotplug
//! lifecycle events, hardware-backed stylus payloads, and drag-and-drop
//! operation semantics shared across compositor, shell, DLKit, and apps.

use crate::geometry::Point;

/// Identifies the physical input class generating an interaction event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputSource {
    #[default]
    Mouse,
    Touch,
    Trackpad,
    Keyboard,
    Stylus,
}

/// Hardware capabilities reported honestly by the host/compositor for an input device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputDeviceCapabilities {
    pub touch: bool,
    pub multitouch: bool,
    pub max_touch_points: u8,
    pub pointer: bool,
    pub trackpad_gestures: bool,
    pub keyboard: bool,
    pub stylus: bool,
    pub stylus_pressure: bool,
    pub stylus_tilt: bool,
    pub stylus_hover: bool,
    pub stylus_barrel_button: bool,
    pub stylus_eraser: bool,
    pub haptics: bool,
}

/// Compact metadata describing a connected input device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDeviceInfo {
    pub id: u32,
    pub name: String,
    pub source: InputSource,
    pub capabilities: InputDeviceCapabilities,
}

/// Lifecycle notification emitted when input devices attach or detach mid-session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDeviceEvent {
    Connected(InputDeviceInfo),
    Disconnected { id: u32, source: InputSource },
}

/// Physical stylus tool identity when supported by hardware.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StylusTool {
    #[default]
    Pen,
    Eraser,
    Brush,
    Pencil,
    Airbrush,
    Unknown(u16),
}

/// Hardware-provided stylus sample (unavailable fields stay `None`; never fabricated).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StylusData {
    pub pos: Point,
    pub pressure: Option<f32>,
    pub tilt_x_deg: Option<f32>,
    pub tilt_y_deg: Option<f32>,
    pub hovering: bool,
    pub barrel_button_mask: u8,
    pub tool: StylusTool,
    pub tool_id: Option<u64>,
}

impl StylusData {
    pub const fn basic(pos: Point, pressure: Option<f32>, hovering: bool) -> Self {
        Self {
            pos,
            pressure,
            tilt_x_deg: None,
            tilt_y_deg: None,
            hovering,
            barrel_button_mask: 0,
            tool: StylusTool::Pen,
            tool_id: None,
        }
    }

    pub const fn is_eraser(self) -> bool {
        matches!(self.tool, StylusTool::Eraser)
    }
}

/// Semantic transfer mode preserved across drag-and-drop gestures and Wayland DnD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DragDropOperation {
    #[default]
    Move,
    Copy,
    Link,
}
