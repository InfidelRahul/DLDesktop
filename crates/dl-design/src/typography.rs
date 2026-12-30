// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical typography ramp and semantic text style definitions.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontFamilyRole {
    Sans,
    Mono,
    Display,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontWeight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub family: FontFamilyRole,
    pub weight: FontWeight,
    pub size_px: f32,
    pub line_height_ratio: f32,
}

/// Scalable typographic ramp (Inter / JetBrains Mono).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    pub small_caption: f32,
    pub caption: f32,
    pub footnote: f32,
    pub label: f32,
    pub button_label: f32,
    pub body: f32,
    pub body_emphasized: f32,
    pub monospaced: f32,
    pub code: f32,
    pub heading: f32,
    pub subtitle: f32,
    pub title3: f32,
    pub title2: f32,
    pub title1: f32,
    pub title: f32,
    pub large_title: f32,
    pub display: f32,
}

impl TypeScale {
    pub fn scaled(base_px: f32) -> Self {
        let b = base_px.clamp(11.0, 20.0);
        Self {
            small_caption: (b - 4.0).max(8.5),
            caption: (b - 3.0).max(9.0),
            footnote: (b - 2.0).max(10.0),
            label: (b - 1.0).max(10.5),
            button_label: b,
            body: b,
            body_emphasized: b,
            monospaced: (b - 0.5).max(10.0),
            code: (b - 1.0).max(9.5),
            heading: b + 2.0,
            subtitle: b + 1.5,
            title3: b + 1.5,
            title2: b + 4.0,
            title1: b + 8.0,
            title: b + 6.0,
            large_title: b + 12.0,
            display: b + 20.0,
        }
    }

    pub const fn body_style(self) -> TextStyle {
        TextStyle {
            family: FontFamilyRole::Sans,
            weight: FontWeight::Regular,
            size_px: self.body,
            line_height_ratio: 1.4,
        }
    }

    pub const fn heading_style(self) -> TextStyle {
        TextStyle {
            family: FontFamilyRole::Sans,
            weight: FontWeight::Bold,
            size_px: self.heading,
            line_height_ratio: 1.25,
        }
    }

    pub const fn button_style(self) -> TextStyle {
        TextStyle {
            family: FontFamilyRole::Sans,
            weight: FontWeight::Bold,
            size_px: self.button_label,
            line_height_ratio: 1.2,
        }
    }

    pub const fn code_style(self) -> TextStyle {
        TextStyle {
            family: FontFamilyRole::Mono,
            weight: FontWeight::Regular,
            size_px: self.code,
            line_height_ratio: 1.45,
        }
    }
}
