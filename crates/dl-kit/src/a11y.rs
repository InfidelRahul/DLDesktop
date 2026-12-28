// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accessibility tree primitives emitted alongside DLKit widgets.

use dl_core::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A11yRole {
    Window,
    Button,
    Switch,
    Slider,
    ListItem,
    TextInput,
    Heading,
    Label,
    Card,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A11yNode {
    pub id: u64,
    pub role: A11yRole,
    pub label: String,
    pub bounds: Rect,
    pub focused: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
}

impl A11yNode {
    pub fn button(id: u64, label: impl Into<String>, bounds: Rect, focused: bool) -> Self {
        Self {
            id,
            role: A11yRole::Button,
            label: label.into(),
            bounds,
            focused,
            disabled: false,
            checked: None,
        }
    }

    pub fn switch(id: u64, label: impl Into<String>, bounds: Rect, on: bool) -> Self {
        Self {
            id,
            role: A11yRole::Switch,
            label: label.into(),
            bounds,
            focused: false,
            disabled: false,
            checked: Some(on),
        }
    }
}
