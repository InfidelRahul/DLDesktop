// SPDX-License-Identifier: MIT OR Apache-2.0
//! Command-backed menu architecture supporting application menus, window menus,
//! context menus, nested submenus, separators, checkable items, disabled items,
//! shortcut hints, and dynamic content rebuild hooks.

use crate::icon_system::IconName;
use crate::runtime::command::{CommandId, CommandRegistry};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuNode {
    Action {
        command: CommandId,
        label_override: Option<String>,
        icon: Option<IconName>,
        checkable: bool,
    },
    Submenu {
        title: String,
        icon: Option<IconName>,
        menu: MenuModel,
    },
    Separator,
}

impl MenuNode {
    pub fn action(command: impl Into<CommandId>) -> Self {
        Self::Action {
            command: command.into(),
            label_override: None,
            icon: None,
            checkable: false,
        }
    }

    pub fn action_labeled(command: impl Into<CommandId>, label: impl Into<String>) -> Self {
        Self::Action {
            command: command.into(),
            label_override: Some(label.into()),
            icon: None,
            checkable: false,
        }
    }

    pub fn submenu(title: impl Into<String>, menu: MenuModel) -> Self {
        Self::Submenu {
            title: title.into(),
            icon: None,
            menu,
        }
    }
}

/// Logical menu resolved dynamically against a `CommandRegistry`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuModel {
    pub title: String,
    pub items: Vec<MenuNode>,
}

impl MenuModel {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            items: Vec::new(),
        }
    }

    pub fn push(mut self, node: MenuNode) -> Self {
        self.items.push(node);
        self
    }

    pub fn separator(self) -> Self {
        self.push(MenuNode::Separator)
    }

    /// Resolves this model into renderable entries synchronized with live command state.
    pub fn resolve(&self, commands: &CommandRegistry) -> Vec<ResolvedMenuEntry> {
        let mut out = Vec::with_capacity(self.items.len());
        for node in &self.items {
            match node {
                MenuNode::Separator => out.push(ResolvedMenuEntry::Separator),
                MenuNode::Submenu { title, icon, menu } => out.push(ResolvedMenuEntry::Submenu {
                    title: title.clone(),
                    icon: *icon,
                    entries: menu.resolve(commands),
                }),
                MenuNode::Action {
                    command,
                    label_override,
                    icon,
                    checkable,
                } => {
                    if let Some(desc) = commands.descriptor(command) {
                        out.push(ResolvedMenuEntry::Action {
                            command: command.clone(),
                            label: label_override.clone().unwrap_or(desc.title),
                            shortcut: desc.shortcut.map(|s| s.display),
                            icon: *icon,
                            enabled: desc.enabled,
                            checked: if *checkable || desc.checkable {
                                Some(desc.checked)
                            } else {
                                None
                            },
                        });
                    } else {
                        out.push(ResolvedMenuEntry::Action {
                            command: command.clone(),
                            label: label_override.clone().unwrap_or_else(|| command.0.clone()),
                            shortcut: None,
                            icon: *icon,
                            enabled: false,
                            checked: (*checkable).then_some(false),
                        });
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedMenuEntry {
    Action {
        command: CommandId,
        label: String,
        shortcut: Option<String>,
        icon: Option<IconName>,
        enabled: bool,
        checked: Option<bool>,
    },
    Submenu {
        title: String,
        icon: Option<IconName>,
        entries: Vec<ResolvedMenuEntry>,
    },
    Separator,
}

/// Top-level application/window menu bar composed of named `MenuModel`s.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuBarModel {
    pub menus: Vec<MenuModel>,
}

impl MenuBarModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_menu(mut self, menu: MenuModel) -> Self {
        self.menus.push(menu);
        self
    }

    pub fn find_menu(&self, title: &str) -> Option<&MenuModel> {
        self.menus.iter().find(|m| m.title == title)
    }
}
