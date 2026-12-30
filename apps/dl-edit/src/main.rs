// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-edit`: production-grade first-party DLDesktop text and code editor
//! built on `dl_kit::sdk` and Horizon Luminous Glass (`HLG`).

mod chrome;
mod prefs;
mod state;
mod viewport;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::env;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dl_kit::sdk::editor::*;
use dl_kit::sdk::prelude::*;
use dl_platform_linux::services::linux_service_registry;

use crate::chrome::{
    CompactActionStrip, ConfirmChangesOverlay, ConflictNotice, DocumentStrip, EditorPrefsOverlay,
    FindActionRow, FloatingMenuOverlay, RecentDocsOverlay, StatusStrip,
};
use crate::prefs::PreviewMode;
use crate::state::*;
use crate::viewport::EditorViewportComponent;

struct EditNodes {
    main_stack: NodeId,
    toolbar: NodeId,
    editor: NodeId,
    conflict_banner: NodeId,
    find_bar: NodeId,
    replace_input: NodeId,
    find_input: NodeId,
    prefs_overlay: NodeId,
    recent_overlay: NodeId,
    confirm_dialog: NodeId,
    context_menu: NodeId,
    tabs: NodeId,
    status: NodeId,
}

pub struct DlEditApp {
    pub shared: Rc<RefCell<EditorSharedState>>,
    initial_path: Option<PathBuf>,
    window_id: Option<WindowId>,
    nodes: Option<EditNodes>,
    autosave_accum_ms: f32,
}

impl DlEditApp {
    pub fn new(initial_path: Option<PathBuf>) -> Self {
        Self {
            shared: Rc::new(RefCell::new(EditorSharedState::default())),
            initial_path,
            window_id: None,
            nodes: None,
            autosave_accum_ms: 0.0,
        }
    }

    #[cfg(test)]
    pub fn with_state(shared: EditorSharedState) -> Self {
        Self {
            shared: Rc::new(RefCell::new(shared)),
            initial_path: None,
            window_id: None,
            nodes: None,
            autosave_accum_ms: 0.0,
        }
    }

    pub fn sync_ui(&mut self, ctx: &mut AppContext) {
        let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) else {
            return;
        };
        let (
            title,
            conflict,
            show_find,
            show_replace,
            show_prefs,
            show_recent,
            confirm_open,
            ctx_open,
            find_q,
            rep_q,
        ) = {
            let st = self.shared.borrow();
            (
                format!("{} — DL-Edit", st.current().tab_label()),
                st.current().external_conflict,
                st.show_find,
                st.show_replace,
                st.show_prefs,
                st.show_recent,
                st.confirm_action.is_some(),
                st.context_menu.is_some(),
                st.find_query.clone(),
                st.replace_query.clone(),
            )
        };
        if let Some(win) = ctx.window_mut(wid) {
            win.set_title(title);
            win.tree.set_visible(nodes.conflict_banner, conflict);
            win.tree.set_visible(nodes.find_bar, show_find);
            win.tree
                .set_visible(nodes.replace_input, show_find && show_replace);
            win.tree.set_visible(nodes.prefs_overlay, show_prefs);
            win.tree.set_visible(nodes.recent_overlay, show_recent);
            win.tree.set_visible(nodes.confirm_dialog, confirm_open);
            win.tree.set_visible(nodes.context_menu, ctx_open);
            let _ = win.tree.update::<TextFieldComponent, _>(
                nodes.find_input,
                DirtyFlags::PAINT,
                |tf| {
                    if tf.buffer.text() != find_q {
                        tf.set_text(&find_q);
                    }
                },
            );
            let _ = win.tree.update::<TextFieldComponent, _>(
                nodes.replace_input,
                DirtyFlags::PAINT,
                |tf| {
                    if tf.buffer.text() != rep_q {
                        tf.set_text(&rep_q);
                    }
                },
            );
            win.tree
                .mark_dirty(nodes.main_stack, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            win.tree
                .mark_dirty(nodes.toolbar, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.tree
                .mark_dirty(nodes.tabs, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.tree
                .mark_dirty(nodes.editor, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.tree
                .mark_dirty(nodes.status, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.mark_dirty();
        }
    }

    fn save_active_with_dialog(&mut self, ctx: &mut AppContext) {
        let cur_path = self.shared.borrow().current().path.clone();
        if let Some(p) = cur_path {
            let mut st = self.shared.borrow_mut();
            match st.current_mut().save_to(&p) {
                Ok(()) => {
                    let key = format!("tab_{}", st.current().id);
                    clear_recovery_snapshot(&st.recovery_dir, &key);
                    st.recent.push(p);
                    let _ = st.persist_recent();
                    st.status = "Saved".into();
                }
                Err(e) => st.status = e,
            }
        } else {
            self.save_as_with_dialog(ctx);
        }
    }

    fn save_as_with_dialog(&mut self, ctx: &mut AppContext) {
        let default_name = self.shared.borrow().current().title.clone();
        match ctx.services.file_dialog.save(&FileDialogOptions {
            title: "Save Document".into(),
            default_name: Some(default_name),
            ..Default::default()
        }) {
            Ok(Some(p)) => {
                let mut st = self.shared.borrow_mut();
                match st.current_mut().save_to(Path::new(&p)) {
                    Ok(()) => {
                        let key = format!("tab_{}", st.current().id);
                        clear_recovery_snapshot(&st.recovery_dir, &key);
                        st.recent.push(PathBuf::from(p));
                        let _ = st.persist_recent();
                        st.status = "Saved".into();
                    }
                    Err(e) => st.status = e,
                }
            }
            Ok(None) | Err(ServiceError::Cancelled) => {}
            Err(e) => self.shared.borrow_mut().status = format!("Save unavailable: {e}"),
        }
    }
}

impl Application for DlEditApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        if let Some(path) = self.initial_path.take() {
            if let Err(e) = self.shared.borrow_mut().open_path(path) {
                self.shared.borrow_mut().status = e;
            }
        } else if self.shared.borrow().prefs.autosave_enabled {
            let _ = self.shared.borrow_mut().restore_recovery_drafts();
        }

        let specs = [
            (
                CMD_NEW,
                "New",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_N, "N")),
            ),
            (
                CMD_NEW_WINDOW,
                "New Document Tab",
                "File",
                Some(Shortcut::ctrl_shift(keycode::KEY_N, "N")),
            ),
            (
                CMD_OPEN,
                "Open...",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_O, "O")),
            ),
            (
                CMD_SAVE,
                "Save",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_S, "S")),
            ),
            (
                CMD_SAVE_AS,
                "Save As...",
                "File",
                Some(Shortcut::ctrl_shift(keycode::KEY_S, "S")),
            ),
            (CMD_SAVE_ALL, "Save All", "File", None),
            (
                CMD_CLOSE_TAB,
                "Close Tab",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_W, "W")),
            ),
            (CMD_CLOSE_OTHER_TABS, "Close Other Tabs", "File", None),
            (CMD_CLOSE_ALL_TABS, "Close All Tabs", "File", None),
            (CMD_RECENT_TOGGLE, "Recent Documents...", "File", None),
            (
                CMD_UNDO,
                "Undo",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_Z, "Z")),
            ),
            (
                CMD_REDO,
                "Redo",
                "Edit",
                Some(Shortcut::ctrl_shift(keycode::KEY_Z, "Z")),
            ),
            (CMD_CUT, "Cut", "Edit", None),
            (CMD_COPY, "Copy", "Edit", None),
            (CMD_PASTE, "Paste", "Edit", None),
            (CMD_SELECT_ALL, "Select All", "Edit", None),
            (
                CMD_FIND,
                "Find",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_F, "F")),
            ),
            (
                CMD_FIND_REPLACE,
                "Find & Replace",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_H, "H")),
            ),
            (CMD_FIND_NEXT, "Find Next", "Edit", None),
            (CMD_FIND_PREV, "Find Previous", "Edit", None),
            (CMD_REPLACE_ONE, "Replace", "Edit", None),
            (CMD_REPLACE_ALL, "Replace All", "Edit", None),
            (CMD_TOGGLE_WRAP, "Word Wrap", "View", None),
            (CMD_TOGGLE_NUMBERS, "Line Numbers", "View", None),
            (CMD_TOGGLE_SYNTAX, "Syntax Highlighting", "View", None),
            (CMD_PREVIEW_MODE, "Cycle Preview", "View", None),
            (
                CMD_ZOOM_IN,
                "Zoom In",
                "View",
                Some(Shortcut::ctrl(keycode::KEY_EQUAL, "=")),
            ),
            (
                CMD_ZOOM_OUT,
                "Zoom Out",
                "View",
                Some(Shortcut::ctrl(keycode::KEY_MINUS, "-")),
            ),
            (
                CMD_ZOOM_RESET,
                "Reset Zoom",
                "View",
                Some(Shortcut::ctrl(keycode::KEY_0, "0")),
            ),
            (CMD_TOGGLE_LE, "Toggle LF/CRLF", "Format", None),
            (CMD_CYCLE_ENCODING, "Cycle Encoding", "Format", None),
            (CMD_CYCLE_LANGUAGE, "Cycle Language", "Format", None),
            (CMD_PREFS_TOGGLE, "Preferences...", "Edit", None),
            (
                CMD_OVERLAY_DISMISS,
                "Dismiss Overlay",
                "View",
                Some(Shortcut {
                    keycode: keycode::ESC,
                    modifiers: Modifiers::NONE,
                    display: "Esc".into(),
                }),
            ),
        ];
        for (id, title, cat, sc) in specs {
            let mut d = CommandDescriptor::new(id, title).category(cat);
            if let Some(s) = sc {
                d = d.shortcut(s);
            }
            ctx.commands.register_descriptor(d);
        }
        // Secondary alias Ctrl+Y for Redo (checked via menu or key fallback).
        ctx.commands.register_descriptor(
            CommandDescriptor::new("edit.redo_y", "Redo (Alt)")
                .category("Edit")
                .shortcut(Shortcut::ctrl(keycode::KEY_Y, "Y")),
        );

        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("File")
                    .push(MenuNode::action(CMD_NEW))
                    .push(MenuNode::action(CMD_OPEN))
                    .push(MenuNode::action(CMD_RECENT_TOGGLE))
                    .separator()
                    .push(MenuNode::action(CMD_SAVE))
                    .push(MenuNode::action(CMD_SAVE_AS))
                    .push(MenuNode::action(CMD_SAVE_ALL))
                    .separator()
                    .push(MenuNode::action(CMD_CLOSE_TAB))
                    .push(MenuNode::action(CMD_CLOSE_OTHER_TABS))
                    .push(MenuNode::action(CMD_CLOSE_ALL_TABS)),
            )
            .add_menu(
                MenuModel::new("Edit")
                    .push(MenuNode::action(CMD_UNDO))
                    .push(MenuNode::action(CMD_REDO))
                    .separator()
                    .push(MenuNode::action(CMD_CUT))
                    .push(MenuNode::action(CMD_COPY))
                    .push(MenuNode::action(CMD_PASTE))
                    .push(MenuNode::action(CMD_SELECT_ALL))
                    .separator()
                    .push(MenuNode::action(CMD_FIND))
                    .push(MenuNode::action(CMD_FIND_REPLACE))
                    .separator()
                    .push(MenuNode::action(CMD_PREFS_TOGGLE)),
            )
            .add_menu(
                MenuModel::new("View")
                    .push(MenuNode::action(CMD_TOGGLE_WRAP))
                    .push(MenuNode::action(CMD_TOGGLE_NUMBERS))
                    .push(MenuNode::action(CMD_TOGGLE_SYNTAX))
                    .push(MenuNode::action(CMD_PREVIEW_MODE))
                    .separator()
                    .push(MenuNode::action(CMD_ZOOM_IN))
                    .push(MenuNode::action(CMD_ZOOM_OUT))
                    .push(MenuNode::action(CMD_ZOOM_RESET)),
            )
            .add_menu(
                MenuModel::new("Format")
                    .push(MenuNode::action(CMD_CYCLE_LANGUAGE))
                    .push(MenuNode::action(CMD_CYCLE_ENCODING))
                    .push(MenuNode::action(CMD_TOGGLE_LE)),
            )
            .add_menu(MenuModel::new("Help").push(MenuNode::action(std_commands::app_about())));

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.edit".into(),
            title: "DL-Edit".into(),
            initial_size: Size::new(1024, 680),
            min_size: Size::new(340, 320),
            restore_key: Some("edit-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);

        let shared_find = Rc::clone(&self.shared);
        let shared_rep = Rc::clone(&self.shared);

        if let Some(win) = ctx.window_mut(wid) {
            let mut find_input = TextFieldComponent::search("Find...");
            find_input.on_change = Some(Box::new(move |q| {
                let mut s = shared_find.borrow_mut();
                s.find_query = q.to_owned();
                s.update_find_stats();
            }));
            let mut rep_input = TextFieldComponent::new("Replace...");
            rep_input.on_change = Some(Box::new(move |r| {
                shared_rep.borrow_mut().replace_query = r.to_owned();
            }));

            let _ = mount_root(
                &mut win.tree,
                UiNode::new(OverlayContainerComponent)
                    .child(
                        UiNode::new(StackComponent::column(6).padding(InsetsPx::all(8)).specs(
                            vec![
                                LengthSpec::Fixed(42),
                                LengthSpec::Fixed(36),
                                LengthSpec::Hug,
                                LengthSpec::Hug,
                                LengthSpec::Grow(1.0),
                                LengthSpec::Fixed(28),
                            ],
                        ))
                        .key("main_stack")
                        .child(
                            UiNode::new(CompactActionStrip {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("toolbar"),
                        )
                        .child(
                            UiNode::new(DocumentStrip {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("tabs"),
                        )
                        .child(
                            UiNode::new(ConflictNotice {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("conflict_banner")
                            .visible(false),
                        )
                        .child(
                            UiNode::new(StackComponent::row(6).specs(vec![
                                LengthSpec::Grow(1.0),
                                LengthSpec::Grow(1.0),
                                LengthSpec::Hug,
                            ]))
                            .key("find_bar")
                            .visible(false)
                            .child(UiNode::new(find_input).key("find_input"))
                            .child(UiNode::new(rep_input).key("replace_input").visible(false))
                            .child(
                                UiNode::new(FindActionRow {
                                    shared: Rc::clone(&self.shared),
                                })
                                .key("find_actions"),
                            ),
                        )
                        .child(
                            UiNode::new(EditorViewportComponent {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("editor"),
                        )
                        .child(
                            UiNode::new(StatusStrip {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("status"),
                        ),
                    )
                    .child(
                        UiNode::new(EditorPrefsOverlay {
                            shared: Rc::clone(&self.shared),
                        })
                        .key("prefs_overlay")
                        .visible(false),
                    )
                    .child(
                        UiNode::new(RecentDocsOverlay {
                            shared: Rc::clone(&self.shared),
                        })
                        .key("recent_overlay")
                        .visible(false),
                    )
                    .child(
                        UiNode::new(ConfirmChangesOverlay {
                            shared: Rc::clone(&self.shared),
                        })
                        .key("confirm_dialog")
                        .visible(false),
                    )
                    .child(
                        UiNode::new(FloatingMenuOverlay::new(Rc::clone(&self.shared)))
                            .key("context_menu")
                            .visible(false),
                    ),
            )
            .expect("mount dl-edit tree");

            self.nodes = Some(EditNodes {
                main_stack: win.tree.find_by_key("main_stack").unwrap(),
                toolbar: win.tree.find_by_key("toolbar").unwrap(),
                editor: win.tree.find_by_key("editor").unwrap(),
                conflict_banner: win.tree.find_by_key("conflict_banner").unwrap(),
                find_bar: win.tree.find_by_key("find_bar").unwrap(),
                replace_input: win.tree.find_by_key("replace_input").unwrap(),
                find_input: win.tree.find_by_key("find_input").unwrap(),
                prefs_overlay: win.tree.find_by_key("prefs_overlay").unwrap(),
                recent_overlay: win.tree.find_by_key("recent_overlay").unwrap(),
                confirm_dialog: win.tree.find_by_key("confirm_dialog").unwrap(),
                context_menu: win.tree.find_by_key("context_menu").unwrap(),
                tabs: win.tree.find_by_key("tabs").unwrap(),
                status: win.tree.find_by_key("status").unwrap(),
            });
            if let Some(ed) = win.tree.find_by_key("editor") {
                win.tree.set_focus(ed);
            }
        }
        self.sync_ui(ctx);
    }

    fn on_tick(&mut self, ctx: &mut AppContext, dt_ms: f32) -> bool {
        self.autosave_accum_ms += dt_ms;
        if self.autosave_accum_ms >= 30_000.0 {
            self.autosave_accum_ms = 0.0;
            let mut st = self.shared.borrow_mut();
            let saved = st.autosave_all();
            let conflict = st.current_mut().check_external_modification();
            if saved > 0 || conflict {
                st.status = if conflict {
                    "File changed externally".into()
                } else {
                    format!("Autosaved {saved} draft(s)")
                };
                drop(st);
                self.sync_ui(ctx);
                return true;
            }
        }
        false
    }

    fn on_window_close_requested(&mut self, _: &mut AppContext, _: WindowId) -> bool {
        let mut st = self.shared.borrow_mut();
        if st.prefs.autosave_enabled {
            let _ = st.autosave_all();
        }
        true
    }

    fn on_shutdown(&mut self, _: &mut AppContext) {
        let mut st = self.shared.borrow_mut();
        if st.prefs.autosave_enabled {
            let _ = st.autosave_all();
        }
        let _ = st.persist_prefs();
        let _ = st.persist_recent();
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, command: &CommandId) -> bool {
        let cmd = command.as_str();
        if cmd == "ui.sync" {
            self.sync_ui(ctx);
            return true;
        }
        if let Some(idx_s) = cmd.strip_prefix(CMD_OPEN_RECENT_PREFIX) {
            if let Ok(idx) = idx_s.parse::<usize>() {
                let target = self.shared.borrow().recent.items().get(idx).cloned();
                if let Some(p) = target {
                    let mut st = self.shared.borrow_mut();
                    if let Err(e) = st.open_path(p) {
                        st.status = e;
                    }
                    st.show_recent = false;
                }
                self.sync_ui(ctx);
                return true;
            }
        }

        let mut handled = true;
        match cmd {
            CMD_NEW | CMD_NEW_WINDOW => {
                self.shared.borrow_mut().new_tab();
            }
            CMD_OPEN => match ctx.services.file_dialog.open(&FileDialogOptions {
                title: "Open Document".into(),
                ..Default::default()
            }) {
                Ok(paths) => {
                    let mut st = self.shared.borrow_mut();
                    for p in paths {
                        if let Err(e) = st.open_path(PathBuf::from(p)) {
                            st.status = e;
                        }
                    }
                }
                Err(ServiceError::Cancelled) => {}
                Err(e) => self.shared.borrow_mut().status = format!("Open unavailable: {e}"),
            },
            CMD_SAVE => self.save_active_with_dialog(ctx),
            CMD_SAVE_AS => self.save_as_with_dialog(ctx),
            CMD_SAVE_ALL => {
                let _ = self.shared.borrow_mut().save_all();
            }
            CMD_CLOSE_TAB => {
                let mut st = self.shared.borrow_mut();
                let target = match st.context_menu {
                    Some((ContextMenuKind::Tab(i), _)) => i,
                    _ => st.active,
                };
                st.request_close_tab(target);
            }
            CMD_CLOSE_OTHER_TABS => {
                let mut st = self.shared.borrow_mut();
                let keep = match st.context_menu {
                    Some((ContextMenuKind::Tab(i), _)) => i,
                    _ => st.active,
                };
                st.request_close_others(keep);
            }
            CMD_CLOSE_ALL_TABS => {
                self.shared.borrow_mut().request_close_all();
            }
            CMD_TAB_COPY_PATH => {
                let path_s = {
                    let st = self.shared.borrow();
                    let idx = match st.context_menu {
                        Some((ContextMenuKind::Tab(i), _)) => i,
                        _ => st.active,
                    };
                    st.tabs
                        .get(idx)
                        .and_then(|t| t.path.as_ref())
                        .map(|p| p.to_string_lossy().into_owned())
                };
                if let Some(ps) = path_s {
                    let _ = ctx.services.clipboard.write_text(&ps);
                    self.shared.borrow_mut().status = "Copied file path".into();
                } else {
                    self.shared.borrow_mut().status = "Document is unsaved".into();
                }
            }
            CMD_RECENT_TOGGLE => {
                let mut st = self.shared.borrow_mut();
                st.show_recent = !st.show_recent;
                st.show_prefs = false;
            }
            CMD_RECENT_CLOSE => self.shared.borrow_mut().show_recent = false,
            CMD_RECENT_CLEAR => {
                let mut st = self.shared.borrow_mut();
                st.recent.clear();
                let _ = st.persist_recent();
                st.status = "Cleared recent documents".into();
            }
            CMD_CONFIRM_SAVE => {
                let action = self.shared.borrow_mut().confirm_action.take();
                match action {
                    Some(ConfirmAction::Tab(idx)) => {
                        let has_path = self
                            .shared
                            .borrow()
                            .tabs
                            .get(idx)
                            .is_some_and(|t| t.path.is_some());
                        if has_path {
                            let ok = self.shared.borrow_mut().save_tab_at(idx).is_ok();
                            if ok {
                                self.shared.borrow_mut().force_close_tab(idx);
                            }
                        } else {
                            self.shared.borrow_mut().active = idx;
                            self.save_as_with_dialog(ctx);
                            let still_dirty = self
                                .shared
                                .borrow()
                                .tabs
                                .get(idx)
                                .is_some_and(|t| t.buffer.is_dirty());
                            if !still_dirty {
                                self.shared.borrow_mut().force_close_tab(idx);
                            }
                        }
                    }
                    Some(ConfirmAction::Others(keep)) => {
                        let (_, untitled) = self.shared.borrow_mut().save_all();
                        if untitled == 0 {
                            self.shared.borrow_mut().force_close_others(keep);
                        }
                    }
                    Some(ConfirmAction::All) => {
                        let (_, untitled) = self.shared.borrow_mut().save_all();
                        if untitled == 0 {
                            self.shared.borrow_mut().force_close_all();
                        }
                    }
                    None => {}
                }
            }
            CMD_CONFIRM_DISCARD => {
                let action = self.shared.borrow_mut().confirm_action.take();
                let mut st = self.shared.borrow_mut();
                match action {
                    Some(ConfirmAction::Tab(idx)) => st.force_close_tab(idx),
                    Some(ConfirmAction::Others(keep)) => st.force_close_others(keep),
                    Some(ConfirmAction::All) => st.force_close_all(),
                    None => {}
                }
            }
            CMD_CONFIRM_CANCEL => {
                self.shared.borrow_mut().confirm_action = None;
            }
            CMD_CONFLICT_RELOAD => {
                let mut st = self.shared.borrow_mut();
                match st.current_mut().reload_from_disk() {
                    Ok(()) => st.status = "Reloaded from disk".into(),
                    Err(e) => st.status = e,
                }
            }
            CMD_CONFLICT_OVERWRITE => {
                let mut st = self.shared.borrow_mut();
                match st.current_mut().overwrite_to_disk() {
                    Ok(()) => st.status = "Overwrote file on disk".into(),
                    Err(e) => st.status = e,
                }
            }
            CMD_CONFLICT_DISMISS => {
                self.shared.borrow_mut().current_mut().external_conflict = false;
            }
            CMD_UNDO => {
                let mut st = self.shared.borrow_mut();
                let ok = st.current_mut().buffer.undo();
                st.current_mut().cursor_byte =
                    st.current().cursor_byte.min(st.current().buffer.byte_len());
                st.status = if ok { "Undone" } else { "Nothing to undo" }.into();
            }
            CMD_REDO | "edit.redo_y" => {
                let mut st = self.shared.borrow_mut();
                let ok = st.current_mut().buffer.redo();
                st.current_mut().cursor_byte =
                    st.current().cursor_byte.min(st.current().buffer.byte_len());
                st.status = if ok { "Redone" } else { "Nothing to redo" }.into();
            }
            CMD_CUT => {
                let mut st = self.shared.borrow_mut();
                if let Some((s, e)) = st.current().selection_range() {
                    if let Some(txt) = st.current().selected_text() {
                        let _ = ctx.services.clipboard.write_text(&txt);
                    }
                    let tab = st.current_mut();
                    tab.buffer.delete(s, e);
                    tab.cursor_byte = s;
                    tab.anchor_byte = None;
                    st.status = "Cut selection".into();
                } else {
                    st.status = "Nothing selected".into();
                }
            }
            CMD_COPY => {
                let mut st = self.shared.borrow_mut();
                if let Some(txt) = st.current().selected_text() {
                    match ctx.services.clipboard.write_text(&txt) {
                        Ok(()) => st.status = "Copied selection".into(),
                        Err(e) => st.status = format!("Copy failed: {e}"),
                    }
                } else {
                    st.status = "Nothing selected".into();
                }
            }
            CMD_PASTE => {
                let mut st = self.shared.borrow_mut();
                match ctx.services.clipboard.read_text() {
                    Ok(Some(txt)) => {
                        st.current_mut().insert_text(&txt);
                        st.status = "Pasted".into();
                    }
                    Ok(None) => st.status = "Clipboard empty".into(),
                    Err(e) => st.status = format!("Paste failed: {e}"),
                }
            }
            CMD_SELECT_ALL => {
                let mut st = self.shared.borrow_mut();
                let tab = st.current_mut();
                tab.anchor_byte = Some(0);
                tab.cursor_byte = tab.buffer.byte_len();
                st.status = "Selected all".into();
            }
            CMD_FIND => {
                let mut st = self.shared.borrow_mut();
                if st.show_find && !st.show_replace {
                    st.show_find = false;
                } else {
                    st.show_find = true;
                    st.show_replace = false;
                    st.update_find_stats();
                }
            }
            CMD_FIND_REPLACE => {
                let mut st = self.shared.borrow_mut();
                st.show_find = true;
                st.show_replace = true;
                st.update_find_stats();
            }
            CMD_FIND_CLOSE => {
                let mut st = self.shared.borrow_mut();
                st.show_find = false;
                st.show_replace = false;
            }
            CMD_FIND_CASE => {
                let mut st = self.shared.borrow_mut();
                st.find_case_sensitive = !st.find_case_sensitive;
                st.update_find_stats();
            }
            CMD_FIND_NEXT => {
                let _ = self.shared.borrow_mut().find_next();
            }
            CMD_FIND_PREV => {
                let _ = self.shared.borrow_mut().find_prev();
            }
            CMD_REPLACE_ONE => {
                let _ = self.shared.borrow_mut().replace_current();
            }
            CMD_REPLACE_ALL => {
                let _ = self.shared.borrow_mut().replace_all();
            }
            CMD_TOGGLE_WRAP | CMD_PREF_WRAP => {
                let mut st = self.shared.borrow_mut();
                st.prefs.word_wrap = !st.prefs.word_wrap;
                let _ = st.persist_prefs();
                st.status = format!(
                    "Word wrap: {}",
                    if st.prefs.word_wrap { "On" } else { "Off" }
                );
            }
            CMD_TOGGLE_NUMBERS | CMD_PREF_NUMBERS => {
                let mut st = self.shared.borrow_mut();
                st.prefs.show_line_numbers = !st.prefs.show_line_numbers;
                let _ = st.persist_prefs();
            }
            CMD_TOGGLE_SYNTAX | CMD_PREF_SYNTAX => {
                let mut st = self.shared.borrow_mut();
                st.prefs.syntax_highlighting = !st.prefs.syntax_highlighting;
                let _ = st.persist_prefs();
            }
            CMD_PREVIEW_MODE => {
                let mut st = self.shared.borrow_mut();
                st.preview_mode = st.preview_mode.next();
                st.status = format!("View: {}", st.preview_mode.label());
            }
            CMD_PREF_PREVIEW => {
                let mut st = self.shared.borrow_mut();
                st.prefs.default_preview_mode = st.prefs.default_preview_mode.next();
                st.preview_mode = st.prefs.default_preview_mode;
                let _ = st.persist_prefs();
            }
            CMD_ZOOM_IN | CMD_PREF_FONT_INC => {
                let mut st = self.shared.borrow_mut();
                st.prefs.font_px = (st.prefs.font_px + 1.0).min(24.0);
                let _ = st.persist_prefs();
                st.status = format!("Font {:.1}px", st.prefs.font_px);
            }
            CMD_ZOOM_OUT | CMD_PREF_FONT_DEC => {
                let mut st = self.shared.borrow_mut();
                st.prefs.font_px = (st.prefs.font_px - 1.0).max(9.0);
                let _ = st.persist_prefs();
                st.status = format!("Font {:.1}px", st.prefs.font_px);
            }
            CMD_ZOOM_RESET => {
                let mut st = self.shared.borrow_mut();
                st.prefs.font_px = 13.5;
                let _ = st.persist_prefs();
                st.status = "Font reset (13.5px)".into();
            }
            CMD_PREFS_TOGGLE => {
                let mut st = self.shared.borrow_mut();
                st.show_prefs = !st.show_prefs;
                st.show_recent = false;
            }
            CMD_PREFS_CLOSE => self.shared.borrow_mut().show_prefs = false,
            CMD_PREF_FONT_FAMILY => {
                let mut st = self.shared.borrow_mut();
                st.prefs.font_family = st.prefs.font_family.next();
                let _ = st.persist_prefs();
            }
            CMD_PREF_LINE_SPACING => {
                let mut st = self.shared.borrow_mut();
                st.prefs.cycle_line_spacing();
                let _ = st.persist_prefs();
            }
            CMD_PREF_TAB_WIDTH => {
                let mut st = self.shared.borrow_mut();
                st.prefs.cycle_tab_width();
                let _ = st.persist_prefs();
            }
            CMD_PREF_INDENT_MODE => {
                let mut st = self.shared.borrow_mut();
                st.prefs.indent_mode = st.prefs.indent_mode.toggle();
                let _ = st.persist_prefs();
            }
            CMD_PREF_ENCODING => {
                let mut st = self.shared.borrow_mut();
                st.prefs.default_encoding = st.prefs.default_encoding.next();
                let _ = st.persist_prefs();
            }
            CMD_PREF_LE => {
                let mut st = self.shared.borrow_mut();
                st.prefs.default_line_ending = if st.prefs.default_line_ending == LineEnding::Lf {
                    LineEnding::CrLf
                } else {
                    LineEnding::Lf
                };
                let _ = st.persist_prefs();
            }
            CMD_PREF_AUTOSAVE => {
                let mut st = self.shared.borrow_mut();
                st.prefs.autosave_enabled = !st.prefs.autosave_enabled;
                let _ = st.persist_prefs();
            }
            CMD_TOGGLE_LE => {
                let mut st = self.shared.borrow_mut();
                let next = if st.current().buffer.line_ending == LineEnding::Lf {
                    LineEnding::CrLf
                } else {
                    LineEnding::Lf
                };
                st.current_mut().buffer.line_ending = next;
                st.status = format!("Line ending: {}", next.label());
            }
            CMD_CYCLE_ENCODING => {
                let mut st = self.shared.borrow_mut();
                let next = st.current().buffer.encoding.next();
                st.current_mut().buffer.encoding = next;
                st.status = format!("Encoding: {}", next.label());
            }
            CMD_CYCLE_LANGUAGE => {
                let mut st = self.shared.borrow_mut();
                let next = st.current().language.next();
                st.current_mut().language = next;
                st.status = format!("Language: {}", next.label());
            }
            CMD_OVERLAY_DISMISS => {
                let mut st = self.shared.borrow_mut();
                if st.context_menu.is_some() {
                    st.context_menu = None;
                } else if st.confirm_action.is_some() {
                    st.confirm_action = None;
                } else if st.show_prefs {
                    st.show_prefs = false;
                } else if st.show_recent {
                    st.show_recent = false;
                } else if st.show_find {
                    st.show_find = false;
                    st.show_replace = false;
                } else {
                    handled = false;
                }
            }
            _ => {
                // Keep PreviewMode imported cleanly when only referenced indirectly.
                let _ = PreviewMode::EditorOnly;
                handled = false;
            }
        }
        if handled {
            self.shared.borrow_mut().context_menu = None;
            self.sync_ui(ctx);
        }
        handled
    }
}

fn main() {
    let initial = env::args().nth(1).map(PathBuf::from);
    let runtime = AppRuntime::new(
        DlEditApp::new(initial),
        AppConfig {
            app_id: "org.dl.edit".into(),
            name: "DL-Edit".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        linux_service_registry(),
    );
    if let Err(err) = dl_kit::sdk::run_application(runtime, Some(Duration::from_secs(1))) {
        eprintln!("dl-edit: {err}");
        std::process::exit(1);
    }
}
