// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accessibility tree primitives emitted alongside DLKit widgets.

use dl_core::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A11yRole {
    Window,
    Button,
    Switch,
    Checkbox,
    Radio,
    Tab,
    Slider,
    ListItem,
    TextInput,
    Dialog,
    Popover,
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

    pub fn checkbox(id: u64, label: impl Into<String>, bounds: Rect, checked: bool) -> Self {
        Self {
            id,
            role: A11yRole::Checkbox,
            label: label.into(),
            bounds,
            focused: false,
            disabled: false,
            checked: Some(checked),
        }
    }

    pub fn radio(id: u64, label: impl Into<String>, bounds: Rect, selected: bool) -> Self {
        Self {
            id,
            role: A11yRole::Radio,
            label: label.into(),
            bounds,
            focused: false,
            disabled: false,
            checked: Some(selected),
        }
    }

    pub fn tab(id: u64, label: impl Into<String>, bounds: Rect, active: bool) -> Self {
        Self {
            id,
            role: A11yRole::Tab,
            label: label.into(),
            bounds,
            focused: active,
            disabled: false,
            checked: Some(active),
        }
    }

    pub fn text_input(id: u64, label: impl Into<String>, bounds: Rect, focused: bool) -> Self {
        Self {
            id,
            role: A11yRole::TextInput,
            label: label.into(),
            bounds,
            focused,
            disabled: false,
            checked: None,
        }
    }
}
