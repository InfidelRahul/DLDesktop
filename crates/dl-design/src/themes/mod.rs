// SPDX-License-Identifier: MIT OR Apache-2.0
//! Built-in theme implementations.
//!
//! **Horizon Luminous Glass (HLG)** is intentionally the sole implemented,
//! registered, and shipped built-in theme. Do not add alternative themes,
//! sample themes, or placeholder presets here.

pub mod hlg;

pub use hlg::HlgTheme;
