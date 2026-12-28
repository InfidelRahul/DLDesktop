// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-kit`: independent, touch-first Rust application toolkit for DLDesktop.
//!
//! Built strictly on public abstractions (`dl-core`, `dl-graphics`, `dl-ui`)
//! with zero dependency on `dl-shell` or `dl-compositor` internals.

pub mod a11y;
pub mod layout;
pub mod theme;
pub mod widgets;

pub use a11y::{A11yNode, A11yRole};
pub use layout::{column_rects, grid_rects, row_rects, Align, InsetsPx, SizeConstraint};
pub use theme::KitTheme;
pub use widgets::{
    draw_badge, draw_button, draw_card, draw_checkbox, draw_dialog, draw_list_row, draw_popover,
    draw_radio, draw_slider, draw_switch, draw_tabs, HitEntry, TextField, WidgetState,
    RECOMMENDED_TOUCH_TARGET_PX,
};
#[cfg(feature = "wayland")]
pub use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};
