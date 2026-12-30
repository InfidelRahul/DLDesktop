// SPDX-License-Identifier: MIT OR Apache-2.0
//! Standardized iconography & status indicators (Bootstrap Icons 1.13.2).

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::sr;

/// Standardized optical icon sizes (logical px).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum IconSize {
    Xs = 12,
    Sm = 14,
    Md = 16,
    Lg = 20,
    Xl = 28,
    App = 48,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

impl Severity {
    pub fn color(self) -> ColorRgba {
        match self {
            Self::Info => ColorRgba::rgb(100, 210, 255),
            Self::Success => ColorRgba::rgb(48, 209, 88),
            Self::Warning => ColorRgba::rgb(255, 214, 10),
            Self::Error => ColorRgba::rgb(255, 69, 58),
        }
    }

    pub fn icon(self) -> BootstrapIcon {
        match self {
            Self::Info => BootstrapIcon::ShieldCheck,
            Self::Success => BootstrapIcon::Check,
            Self::Warning => BootstrapIcon::Activity,
            Self::Error => BootstrapIcon::Close,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceStatus {
    Online,
    Away,
    Busy,
    Offline,
}

impl PresenceStatus {
    pub fn color(self) -> ColorRgba {
        match self {
            Self::Online => ColorRgba::rgb(48, 209, 88),
            Self::Away => ColorRgba::rgb(255, 195, 10),
            Self::Busy => ColorRgba::rgb(255, 69, 58),
            Self::Offline => ColorRgba::rgb(132, 138, 152),
        }
    }
}

pub fn draw_icon(
    canvas: &mut Canvas,
    pos: (i32, i32),
    size: IconSize,
    icon: BootstrapIcon,
    color: ColorRgba,
    scale: i32,
) {
    let d = size as u32;
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(Rect::new(pos.0, pos.1, d, d), scale),
        icon,
        color,
    );
}

pub fn draw_dot_indicator(
    canvas: &mut Canvas,
    center: (i32, i32),
    diameter: u32,
    color: ColorRgba,
    scale: i32,
) {
    let r = Rect::new(
        center.0 - (diameter / 2) as i32,
        center.1 - (diameter / 2) as i32,
        diameter,
        diameter,
    );
    canvas.fill_rounded_rect(
        sr(r, scale),
        diameter as f32 * 0.5 * scale as f32,
        color,
        None,
    );
}

pub fn draw_counter_badge(canvas: &mut Canvas, top_left: (i32, i32), count: u32, theme: &KitTheme) {
    if count == 0 {
        return;
    }
    let label = if count > 99 {
        String::from("99+")
    } else {
        count.to_string()
    };
    let w = (16 + label.len().saturating_sub(1) * 5) as u32;
    let r = Rect::new(top_left.0, top_left.1, w, 16);
    canvas.fill_rounded_rect(
        sr(r, theme.scale()),
        8.0 * theme.scale() as f32,
        ColorRgba::rgb(255, 69, 58),
        None,
    );
    canvas.draw_text_ttf_centered(
        sr(r, theme.scale()),
        &label,
        ColorRgba::rgb(255, 255, 255),
        FontFace::SansBold,
        9.5 * theme.scale() as f32,
        false,
    );
}

pub fn draw_shortcut_chip(canvas: &mut Canvas, rect: Rect, shortcut: &str, theme: &KitTheme) {
    canvas.fill_rounded_rect(
        sr(rect, theme.scale()),
        5.0 * theme.scale() as f32,
        theme.control_bg(),
        Some(theme.divider()),
    );
    canvas.draw_text_ttf_centered(
        sr(rect, theme.scale()),
        shortcut,
        theme.resolved().colors.text.secondary,
        FontFace::Mono,
        9.5 * theme.scale() as f32,
        false,
    );
}

pub fn icon_for_extension(ext: &str) -> BootstrapIcon {
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "svg" => BootstrapIcon::Image,
        "mp3" | "wav" | "flac" | "ogg" => BootstrapIcon::Music,
        "mp4" | "mkv" | "webm" => BootstrapIcon::PlayBtn,
        "sh" | "py" | "rs" | "c" | "h" => BootstrapIcon::Terminal,
        _ => BootstrapIcon::FileText,
    }
}
