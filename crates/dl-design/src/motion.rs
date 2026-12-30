// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical motion curves, timing specifications, and spring definitions.

/// Buoyant, quiet-until-touched motion grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionCurve {
    Linear,
    EaseOut,
    EaseIn,
    SpringSettle,
    ToggleSnap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionSpec {
    pub duration_ms: u32,
    pub curve: MotionCurve,
}

impl MotionSpec {
    pub const WINDOW_OPEN: Self = Self {
        duration_ms: 240,
        curve: MotionCurve::SpringSettle,
    };
    pub const WINDOW_CLOSE: Self = Self {
        duration_ms: 170,
        curve: MotionCurve::EaseIn,
    };
    pub const PANEL_SHOW: Self = Self {
        duration_ms: 220,
        curve: MotionCurve::SpringSettle,
    };
    pub const TOGGLE: Self = Self {
        duration_ms: 200,
        curve: MotionCurve::ToggleSnap,
    };
    pub const HOVER: Self = Self {
        duration_ms: 130,
        curve: MotionCurve::EaseOut,
    };
    pub const TOAST_IN: Self = Self {
        duration_ms: 280,
        curve: MotionCurve::SpringSettle,
    };

    /// Collapses duration to `<= 40ms` when reduced-motion accessibility is enabled.
    pub const fn effective_duration_ms(self, reduce_motion: bool) -> u32 {
        if reduce_motion {
            if self.duration_ms > 40 {
                40
            } else {
                self.duration_ms
            }
        } else {
            self.duration_ms
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringSpec {
    /// Buoyant settle (~8% overshoot, settles under 250ms).
    pub const BUOYANT: Self = Self {
        stiffness: 280.0,
        damping: 24.0,
    };
    pub const SNAPPY: Self = Self {
        stiffness: 420.0,
        damping: 32.0,
    };
    pub const GENTLE: Self = Self {
        stiffness: 180.0,
        damping: 22.0,
    };
}
