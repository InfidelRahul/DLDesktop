//! `dl-ui`: zero-dep portable software canvas, SDF rounded rects, pre-baked
//! Inter / JetBrains Mono glyph atlases (runtime `/usr/share/dl/fonts/` with
//! embedded fallback), and optional Wayland SHM window loop shared by
//! `dl-compositor` and built-in apps.

pub mod canvas;
pub mod font;
pub mod font_atlas;
pub mod icon_atlas;
pub mod image;
#[cfg(feature = "wayland")]
pub mod multi_window;
#[cfg(feature = "shaping")]
pub mod text_engine;
#[cfg(feature = "wayland")]
pub mod wayland_app;

pub use canvas::{Canvas, PixelFormat, ShellIcon};
pub use font::{measure_text_width, ADVANCE_X, GLYPH_H, GLYPH_W, LINE_H};
pub use font_atlas::{FontAtlas, FontFace};
pub use icon_atlas::{BootstrapIcon, IconAtlas};
