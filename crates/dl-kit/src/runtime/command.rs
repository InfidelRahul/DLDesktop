// SPDX-License-Identifier: MIT OR Apache-2.0
//! Command architecture: stable command IDs, keyboard equivalents, context-aware
//! targets, enablement predicates, discovery, and unified invocation across
//! menus, shortcuts, toolbars, context menus, command palettes, and a11y.

use std::collections::BTreeMap;
use std::fmt;

use crate::runtime::event::Modifiers;

/// Stable string-backed identifier for a command (e.g. `"file.save"`, `"edit.undo"`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub String);

impl CommandId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for CommandId {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

/// Standard reusable command IDs shared across DLDesktop applications and menus.
pub mod std_commands {
    use super::CommandId;
    pub fn file_new() -> CommandId {
        CommandId::new("file.new")
    }
    pub fn file_open() -> CommandId {
        CommandId::new("file.open")
    }
    pub fn file_save() -> CommandId {
        CommandId::new("file.save")
    }
    pub fn file_save_as() -> CommandId {
        CommandId::new("file.save_as")
    }
    pub fn file_revert() -> CommandId {
        CommandId::new("file.revert")
    }
    pub fn file_close_window() -> CommandId {
        CommandId::new("window.close")
    }
    pub fn edit_undo() -> CommandId {
        CommandId::new("edit.undo")
    }
    pub fn edit_redo() -> CommandId {
        CommandId::new("edit.redo")
    }
    pub fn edit_cut() -> CommandId {
        CommandId::new("edit.cut")
    }
    pub fn edit_copy() -> CommandId {
        CommandId::new("edit.copy")
    }
    pub fn edit_paste() -> CommandId {
        CommandId::new("edit.paste")
    }
    pub fn edit_select_all() -> CommandId {
        CommandId::new("edit.select_all")
    }
    pub fn view_refresh() -> CommandId {
        CommandId::new("view.refresh")
    }
    pub fn view_toggle_theme() -> CommandId {
        CommandId::new("view.toggle_theme")
    }
    pub fn app_quit() -> CommandId {
        CommandId::new("app.quit")
    }
    pub fn app_settings() -> CommandId {
        CommandId::new("app.settings")
    }
    pub fn app_about() -> CommandId {
        CommandId::new("app.about")
    }
}

/// Keyboard equivalent attached to a command or menu item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub keycode: u32,
    pub modifiers: Modifiers,
    pub display: String,
}

impl Shortcut {
    pub fn ctrl(keycode: u32, key_label: &str) -> Self {
        Self {
            keycode,
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            },
            display: format!("Ctrl+{key_label}"),
        }
    }

    pub fn ctrl_shift(keycode: u32, key_label: &str) -> Self {
        Self {
            keycode,
            modifiers: Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::NONE
            },
            display: format!("Ctrl+Shift+{key_label}"),
        }
    }

    pub fn matches(&self, keycode: u32, modifiers: Modifiers) -> bool {
        self.keycode == keycode && self.modifiers.matches_shortcut_mods(modifiers)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandScope {
    Component,
    Window,
    Application,
}

/// Optional typed argument passed when invoking a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandArg {
    None,
    Text(String),
    Int(i64),
    Bool(bool),
}

#[derive(Clone, Debug)]
pub struct CommandDescriptor {
    pub id: CommandId,
    pub title: String,
    pub category: String,
    pub shortcut: Option<Shortcut>,
    pub scope: CommandScope,
    pub checkable: bool,
    pub checked: bool,
    pub enabled: bool,
}

impl CommandDescriptor {
    pub fn new(id: impl Into<CommandId>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            category: "General".into(),
            shortcut: None,
            scope: CommandScope::Application,
            checkable: false,
            checked: false,
            enabled: true,
        }
    }

    pub fn category(mut self, cat: impl Into<String>) -> Self {
        self.category = cat.into();
        self
    }

    pub fn shortcut(mut self, sc: Shortcut) -> Self {
        self.shortcut = Some(sc);
        self
    }

    pub fn scope(mut self, scope: CommandScope) -> Self {
        self.scope = scope;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn checkable(mut self, checked: bool) -> Self {
        self.checkable = true;
        self.checked = checked;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandDispatchResult {
    Executed,
    Disabled,
    NotFound,
}

struct RegisteredCommand {
    descriptor: CommandDescriptor,
    enabled_fn: Option<Box<dyn Fn() -> bool>>,
    handler: Option<Box<dyn FnMut(&CommandArg)>>,
}

/// Stores commands, dynamic enablement predicates, shortcut bindings, and
/// handlers for a single scope (component, window, or application).
#[derive(Default)]
pub struct CommandRegistry {
    entries: BTreeMap<CommandId, RegisteredCommand>,
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        descriptor: CommandDescriptor,
        handler: impl FnMut(&CommandArg) + 'static,
    ) {
        let id = descriptor.id.clone();
        self.entries.insert(
            id,
            RegisteredCommand {
                descriptor,
                enabled_fn: None,
                handler: Some(Box::new(handler)),
            },
        );
    }

    pub fn register_descriptor(&mut self, descriptor: CommandDescriptor) {
        let id = descriptor.id.clone();
        self.entries.insert(
            id,
            RegisteredCommand {
                descriptor,
                enabled_fn: None,
                handler: None,
            },
        );
    }

    pub fn set_enabled_predicate(&mut self, id: &CommandId, pred: impl Fn() -> bool + 'static) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.enabled_fn = Some(Box::new(pred));
        }
    }

    pub fn set_enabled(&mut self, id: &CommandId, enabled: bool) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.descriptor.enabled = enabled;
        }
    }

    pub fn set_checked(&mut self, id: &CommandId, checked: bool) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.descriptor.checked = checked;
        }
    }

    pub fn is_enabled(&self, id: &CommandId) -> bool {
        self.entries
            .get(id)
            .is_some_and(|e| e.descriptor.enabled && e.enabled_fn.as_ref().is_none_or(|p| p()))
    }

    pub fn descriptor(&self, id: &CommandId) -> Option<CommandDescriptor> {
        self.entries.get(id).map(|e| {
            let mut d = e.descriptor.clone();
            d.enabled = d.enabled && e.enabled_fn.as_ref().is_none_or(|p| p());
            d
        })
    }

    pub fn list(&self) -> Vec<CommandDescriptor> {
        self.entries
            .values()
            .map(|e| {
                let mut d = e.descriptor.clone();
                d.enabled = d.enabled && e.enabled_fn.as_ref().is_none_or(|p| p());
                d
            })
            .collect()
    }

    pub fn match_shortcut(&self, keycode: u32, modifiers: Modifiers) -> Option<CommandId> {
        for (id, entry) in &self.entries {
            if let Some(sc) = &entry.descriptor.shortcut {
                if sc.matches(keycode, modifiers) {
                    return Some(id.clone());
                }
            }
        }
        None
    }

    pub fn execute(&mut self, id: &CommandId, arg: &CommandArg) -> CommandDispatchResult {
        let Some(entry) = self.entries.get_mut(id) else {
            return CommandDispatchResult::NotFound;
        };
        let enabled = entry.descriptor.enabled && entry.enabled_fn.as_ref().is_none_or(|p| p());
        if !enabled {
            return CommandDispatchResult::Disabled;
        }
        if let Some(mut handler) = entry.handler.take() {
            handler(arg);
            entry.handler = Some(handler);
            CommandDispatchResult::Executed
        } else {
            CommandDispatchResult::NotFound
        }
    }
}

/// Source of searchable actions in the Universal Command Palette (apps, files,
/// settings, windows, workspace actions, or application commands).
pub trait CommandProvider {
    fn provider_name(&self) -> &str;
    fn query(&self, query: &str) -> Vec<CommandDescriptor>;
    fn invoke(&mut self, id: &CommandId, arg: &CommandArg) -> CommandDispatchResult;
}

/// Aggregates registered `CommandProvider`s and ranks matches via shared fuzzy scoring.
#[derive(Default)]
pub struct CommandHub {
    providers: Vec<Box<dyn CommandProvider>>,
}

impl CommandHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_provider(&mut self, provider: impl CommandProvider + 'static) {
        self.providers.push(Box::new(provider));
    }

    pub fn search(&self, query: &str) -> Vec<(String, CommandDescriptor, i32)> {
        let q = query.trim();
        let mut results = Vec::new();
        for p in &self.providers {
            let pname = p.provider_name().to_owned();
            for desc in p.query(q) {
                let score = if q.is_empty() {
                    1
                } else {
                    let s1 = crate::overlays::fuzzy_score(q, &desc.title).unwrap_or(0);
                    let s2 = crate::overlays::fuzzy_score(q, &desc.category).unwrap_or(0);
                    s1.max(s2)
                };
                if q.is_empty() || score > 0 {
                    results.push((pname.clone(), desc, score));
                }
            }
        }
        results.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.title.cmp(&b.1.title)));
        results
    }

    pub fn invoke(&mut self, id: &CommandId, arg: &CommandArg) -> CommandDispatchResult {
        for p in &mut self.providers {
            let res = p.invoke(id, arg);
            if res != CommandDispatchResult::NotFound {
                return res;
            }
        }
        CommandDispatchResult::NotFound
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::event::keycode;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn command_registry_executes_checks_enablement_and_matches_shortcuts() {
        let mut reg = CommandRegistry::new();
        let count = Rc::new(Cell::new(0i32));
        let c_ref = Rc::clone(&count);
        let save = std_commands::file_save();
        reg.register(
            CommandDescriptor::new(save.clone(), "Save")
                .category("File")
                .shortcut(Shortcut::ctrl(keycode::KEY_S, "S")),
            move |_| c_ref.set(c_ref.get() + 1),
        );
        assert_eq!(
            reg.match_shortcut(
                keycode::KEY_S,
                Modifiers {
                    ctrl: true,
                    ..Modifiers::NONE
                }
            ),
            Some(save.clone())
        );
        assert_eq!(
            reg.execute(&save, &CommandArg::None),
            CommandDispatchResult::Executed
        );
        assert_eq!(count.get(), 1);
        reg.set_enabled(&save, false);
        assert_eq!(
            reg.execute(&save, &CommandArg::None),
            CommandDispatchResult::Disabled
        );
        assert_eq!(count.get(), 1);
    }
}
