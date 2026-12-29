// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accessibility tree primitives emitted alongside DLKit components.

use dl_core::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A11yRole {
    Window,
    Button,
    Switch,
    Checkbox,
    Radio,
    Tab,
    TabList,
    Slider,
    Stepper,
    Select,
    List,
    ListItem,
    Table,
    Row,
    Cell,
    TextInput,
    TextArea,
    Dialog,
    Popover,
    Menu,
    MenuItem,
    Tooltip,
    ProgressBar,
    Status,
    Alert,
    Heading,
    Label,
    Card,
    Navigation,
    Toolbar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveRegion {
    Off,
    Polite,
    Assertive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A11yNode {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub child_ids: Vec<u64>,
    pub index_in_parent: u32,
    pub role: A11yRole,
    pub label: String,
    pub description: Option<String>,
    pub value_text: Option<String>,
    pub shortcut_hint: Option<String>,
    pub action_command: Option<String>,
    pub bounds: Rect,
    pub focused: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
    pub editable: bool,
    pub scrollable: bool,
    pub caret_offset: Option<usize>,
    pub selection: Option<(usize, usize)>,
    pub live: LiveRegion,
}

impl A11yNode {
    pub fn new(id: u64, role: A11yRole, label: impl Into<String>, bounds: Rect) -> Self {
        let editable = matches!(role, A11yRole::TextInput | A11yRole::TextArea);
        Self {
            id,
            parent_id: None,
            child_ids: Vec::new(),
            index_in_parent: 0,
            role,
            label: label.into(),
            description: None,
            value_text: None,
            shortcut_hint: None,
            action_command: None,
            bounds,
            focused: false,
            disabled: false,
            checked: None,
            editable,
            scrollable: false,
            caret_offset: None,
            selection: None,
            live: LiveRegion::Off,
        }
    }

    pub fn with_command(mut self, cmd: impl Into<String>) -> Self {
        self.action_command = Some(cmd.into());
        self
    }

    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn with_shortcut(mut self, hint: impl Into<String>) -> Self {
        self.shortcut_hint = Some(hint.into());
        self
    }

    pub fn button(id: u64, label: impl Into<String>, bounds: Rect, focused: bool) -> Self {
        let mut n = Self::new(id, A11yRole::Button, label, bounds);
        n.focused = focused;
        n
    }

    pub fn switch(id: u64, label: impl Into<String>, bounds: Rect, on: bool) -> Self {
        let mut n = Self::new(id, A11yRole::Switch, label, bounds);
        n.checked = Some(on);
        n
    }

    pub fn checkbox(id: u64, label: impl Into<String>, bounds: Rect, checked: bool) -> Self {
        let mut n = Self::new(id, A11yRole::Checkbox, label, bounds);
        n.checked = Some(checked);
        n
    }

    pub fn radio(id: u64, label: impl Into<String>, bounds: Rect, selected: bool) -> Self {
        let mut n = Self::new(id, A11yRole::Radio, label, bounds);
        n.checked = Some(selected);
        n
    }

    pub fn tab(id: u64, label: impl Into<String>, bounds: Rect, active: bool) -> Self {
        let mut n = Self::new(id, A11yRole::Tab, label, bounds);
        n.focused = active;
        n.checked = Some(active);
        n
    }

    pub fn text_input(id: u64, label: impl Into<String>, bounds: Rect, focused: bool) -> Self {
        let mut n = Self::new(id, A11yRole::TextInput, label, bounds);
        n.focused = focused;
        n
    }

    pub fn alert(id: u64, message: impl Into<String>, bounds: Rect) -> Self {
        let mut n = Self::new(id, A11yRole::Alert, message, bounds);
        n.live = LiveRegion::Assertive;
        n
    }
}

/// Hierarchical switch-access / screen-reader navigation snapshot for a rendered view.
#[derive(Clone, Debug, Default)]
pub struct A11yTree {
    pub nodes: Vec<A11yNode>,
}

impl A11yTree {
    pub fn push(&mut self, node: A11yNode) {
        self.nodes.push(node);
    }

    pub fn node(&self, id: u64) -> Option<&A11yNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: u64) -> Option<&mut A11yNode> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn root_ids(&self) -> Vec<u64> {
        self.nodes
            .iter()
            .filter(|n| n.parent_id.is_none())
            .map(|n| n.id)
            .collect()
    }

    pub fn children_of(&self, parent_id: u64) -> Vec<u64> {
        self.node(parent_id)
            .map(|n| n.child_ids.clone())
            .unwrap_or_default()
    }

    /// Recomputes `index_in_parent` and `child_ids` consistently from `parent_id` links.
    pub fn normalize_hierarchy(&mut self) {
        let len = self.nodes.len();
        for n in &mut self.nodes {
            n.child_ids.clear();
            n.index_in_parent = 0;
        }
        let ids_parents: Vec<(u64, Option<u64>)> =
            self.nodes.iter().map(|n| (n.id, n.parent_id)).collect();
        let mut root_idx = 0u32;
        for i in 0..len {
            let (id, parent_opt) = ids_parents[i];
            if let Some(pid) = parent_opt {
                if let Some(pos) = self.nodes.iter().position(|n| n.id == pid) {
                    let idx = self.nodes[pos].child_ids.len() as u32;
                    self.nodes[pos].child_ids.push(id);
                    self.nodes[i].index_in_parent = idx;
                } else {
                    self.nodes[i].parent_id = None;
                    self.nodes[i].index_in_parent = root_idx;
                    root_idx += 1;
                }
            } else {
                self.nodes[i].index_in_parent = root_idx;
                root_idx += 1;
            }
        }
    }

    pub fn interactive_ids(&self) -> Vec<u64> {
        self.nodes
            .iter()
            .filter(|n| {
                !n.disabled
                    && matches!(
                        n.role,
                        A11yRole::Button
                            | A11yRole::Switch
                            | A11yRole::Checkbox
                            | A11yRole::Radio
                            | A11yRole::Tab
                            | A11yRole::Slider
                            | A11yRole::Stepper
                            | A11yRole::Select
                            | A11yRole::TextInput
                            | A11yRole::TextArea
                            | A11yRole::MenuItem
                            | A11yRole::ListItem
                    )
            })
            .map(|n| n.id)
            .collect()
    }
}
