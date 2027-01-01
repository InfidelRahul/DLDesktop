// SPDX-License-Identifier: MIT OR Apache-2.0
//! `FilesRuntimeApp`: connects `FilesState`, `TransferManager`, async search,
//! async thumbnail decoding, safe Open Terminal Here, capability-detected
//! archive engine, disk-image mount manager, and real interactive Horizon
//! Luminous Glass DLKit dialogs inside `AppRuntime`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dl_kit::sdk::app::{
    mount_root, AppContext, Application, CommandDescriptor, CommandId, DirtyFlags, MenuBarModel,
    MenuModel, MenuNode, NodeId, Shortcut, UiNode, WindowId, WindowOptions,
};
use dl_kit::sdk::components::*;
use dl_kit::sdk::events::keycode;
use dl_kit::sdk::icons::IconName;
use dl_kit::sdk::layout::{InsetsPx, LayoutStyle, LengthSpec};
use dl_kit::sdk::Size;
use dl_kit::sdk::ValidationState;

use crate::archive::{
    ArchiveFormat, CompressOptions, ConflictPolicy as ArchiveConflict, ExtractOptions,
};
use crate::fs_ops::{self, ConflictPolicy};
use crate::model::{
    format_size, format_timestamp, ClipboardOp, EntryKind, GroupBy, Location, SecretString,
    SortOrder, ViewMode,
};
use crate::state::*;
use crate::tasks::TransferSpec;
use crate::terminal::open_terminal_here;
use crate::views::{
    FilesInspectorComponent, FilesModalBackdropComponent, FilesOverlayComponent,
    FilesPreviewImageComponent, FilesSecondaryPaneComponent, FilesSidebarComponent,
    FilesTransfersPanelComponent, FilesWorkspaceComponent,
};

struct UiNodes {
    tabs: NodeId,
    breadcrumb: NodeId,
    location_input: NodeId,
    search: NodeId,
    sidebar: NodeId,
    workspace: NodeId,
    secondary_pane: NodeId,
    inspector: NodeId,
    overlay: NodeId,
    modal_backdrop: NodeId,
    dlg_title: NodeId,
    dlg_body: NodeId,
    dlg_preview_img: NodeId,
    dlg_input: NodeId,
    dlg_pw_row: NodeId,
    dlg_pw_input: NodeId,
    dlg_pw_toggle: NodeId,
    dlg_compress_row: NodeId,
    dlg_fmt_btn: NodeId,
    dlg_lvl_down: NodeId,
    dlg_lvl_lbl: NodeId,
    dlg_lvl_up: NodeId,
    dlg_solid_btn: NodeId,
    dlg_transfers: NodeId,
    dlg_error: NodeId,
    dlg_alt_btn: NodeId,
    dlg_replace_btn: NodeId,
    dlg_cancel_btn: NodeId,
    dlg_ok_btn: NodeId,
    status: NodeId,
    transfer_btn_label: NodeId,
}

fn dialog_kind_tag(dlg: Option<&ActiveDialog>) -> u8 {
    match dlg {
        None => 0,
        Some(ActiveDialog::NewFolder { .. }) => 1,
        Some(ActiveDialog::NewFile { .. }) => 2,
        Some(ActiveDialog::Rename { .. }) => 3,
        Some(ActiveDialog::Compress { .. }) => 4,
        Some(ActiveDialog::Password { .. }) => 5,
        Some(ActiveDialog::ConfirmPermanentDelete { .. }) => 6,
        Some(ActiveDialog::Properties { .. }) => 7,
        Some(ActiveDialog::Preview { .. }) => 8,
        Some(ActiveDialog::ExtractConflict { .. }) => 9,
        Some(ActiveDialog::ConfirmUnmount { .. }) => 10,
        Some(ActiveDialog::Transfers) => 11,
        Some(ActiveDialog::ErrorNotice { .. }) => 12,
    }
}

pub struct FilesRuntimeApp {
    pub shared: Rc<RefCell<FilesState>>,
    window_id: Option<WindowId>,
    nodes: Option<UiNodes>,
    last_dialog_tag: u8,
    last_loc_mode: bool,
}

impl FilesRuntimeApp {
    pub fn new(start_dir: PathBuf) -> Self {
        Self {
            shared: Rc::new(RefCell::new(FilesState::default_start(start_dir))),
            window_id: None,
            nodes: None,
            last_dialog_tag: 0,
            last_loc_mode: false,
        }
    }

    #[cfg(test)]
    pub fn with_state(state: FilesState) -> Self {
        Self {
            shared: Rc::new(RefCell::new(state)),
            window_id: None,
            nodes: None,
            last_dialog_tag: 0,
            last_loc_mode: false,
        }
    }

    fn sync_dialog_ui(&mut self, ctx: &mut AppContext) {
        let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) else {
            return;
        };
        let (tag, dlg_snap, caps) = {
            let st = self.shared.borrow();
            (
                dialog_kind_tag(st.dialog.as_ref()),
                st.dialog.clone(),
                st.caps.clone(),
            )
        };
        let opened_new = tag != self.last_dialog_tag && tag != 0;
        let closed_old = tag == 0 && self.last_dialog_tag != 0;
        self.last_dialog_tag = tag;

        let Some(win) = ctx.window_mut(wid) else {
            return;
        };

        let Some(dlg) = dlg_snap else {
            // Clear password field immediately when modal closes.
            let _ = win.tree.update::<TextFieldComponent, _>(
                nodes.dlg_pw_input,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tf| {
                    tf.set_text("");
                    tf.masked = true;
                    tf.validation = ValidationState::Valid;
                },
            );
            let _ = win.tree.update::<TextFieldComponent, _>(
                nodes.dlg_input,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tf| {
                    tf.set_text("");
                    tf.validation = ValidationState::Valid;
                },
            );
            win.tree.set_visible(nodes.modal_backdrop, false);
            if closed_old {
                win.tree.set_focus(nodes.workspace);
            }
            return;
        };

        let title: String;
        let body: String;
        let mut error_msg: Option<String> = None;
        let mut show_preview_img = false;
        let mut show_input = false;
        let mut input_init: Option<(String, &str)> = None;
        let mut show_pw = false;
        let mut pw_masked = true;
        let mut show_compress = false;
        let mut fmt_label = String::new();
        let mut lvl_label = String::new();
        let mut show_lvl = false;
        let mut show_solid = false;
        let mut solid_label = String::new();
        let mut show_transfers = false;
        let ok_label: &str;
        let mut show_cancel = true;
        let mut alt_label: Option<&str> = None;
        let mut show_replace = false;
        let mut focus_target = nodes.dlg_ok_btn;

        match dlg {
            ActiveDialog::NewFolder { name, error } => {
                title = "New Folder".into();
                body = "Enter a name for the new folder:".into();
                show_input = true;
                input_init = Some((name, "Folder name"));
                error_msg = error;
                ok_label = "Create";
                focus_target = nodes.dlg_input;
            }
            ActiveDialog::NewFile { name, error } => {
                title = "New File".into();
                body = "Enter a filename (including extension if desired):".into();
                show_input = true;
                input_init = Some((name, "Filename (e.g. notes.txt)"));
                error_msg = error;
                ok_label = "Create";
                focus_target = nodes.dlg_input;
            }
            ActiveDialog::Rename { name, error, .. } => {
                title = "Rename Item".into();
                body = "Enter a new name:".into();
                show_input = true;
                input_init = Some((name, "New name"));
                error_msg = error;
                ok_label = "Rename";
                focus_target = nodes.dlg_input;
            }
            ActiveDialog::ConfirmPermanentDelete { targets } => {
                title = "Delete Permanently?".into();
                body = format!(
                    "{} item(s) will be permanently removed without moving to Trash.",
                    targets.len()
                );
                ok_label = "Delete";
            }
            ActiveDialog::Properties { meta } => {
                title = "Properties".into();
                let mut lines = vec![
                    format!("Name: {}", meta.name),
                    format!("Type: {} ({})", meta.kind.label(), meta.mime),
                    format!("Size: {}", format_size(meta.size_bytes)),
                    format!("Modified: {}", format_timestamp(meta.modified_epoch_s)),
                ];
                if meta.mode != 0 {
                    lines.push(format!(
                        "Permissions: {} ({:03o})",
                        crate::model::format_permissions(meta.mode),
                        meta.mode
                    ));
                    lines.push(format!("Owner: {}:{}", meta.owner_name, meta.group_name));
                }
                if let Some((w, h)) = meta.image_dimensions {
                    lines.push(format!("Dimensions: {w} × {h} px"));
                }
                if let Some(ref target) = meta.symlink_target {
                    lines.push(format!("Symlink Target: {}", target.display()));
                }
                if let Some(ref orig) = meta.trash_original {
                    lines.push(format!("Original Location: {}", orig.display()));
                }
                lines.push(format!("Path: {}", meta.path.display()));
                body = lines.join("\n");
                ok_label = "Close";
                show_cancel = false;
            }
            ActiveDialog::Preview {
                meta,
                text_body,
                rich_meta,
            } => {
                title = format!("Preview — {}", meta.name);
                if let Some(t) = text_body {
                    body = t;
                } else if let Some(rm) = rich_meta {
                    body = rm;
                    show_preview_img = meta.mime == "application/pdf";
                } else if meta.kind == EntryKind::Image {
                    let dims = meta
                        .image_dimensions
                        .map(|(w, h)| format!("{w} × {h} px · "))
                        .unwrap_or_default();
                    body = format!("{dims}{} · {}", format_size(meta.size_bytes), meta.mime);
                    show_preview_img = true;
                } else {
                    body = format!(
                        "{} · {} (no inline preview available for this format)",
                        meta.mime,
                        format_size(meta.size_bytes)
                    );
                }
                ok_label = "Close";
                show_cancel = false;
            }
            ActiveDialog::Compress {
                format,
                level,
                solid,
                show_password,
                output_name,
                error,
                ..
            } => {
                let fcap = caps.for_format(format);
                title = "Compress Archive".into();
                body = format!(
                    "Backend: {} · Output name below{}",
                    fcap.backend,
                    if fcap.can_create {
                        ""
                    } else {
                        " (creation unavailable)"
                    }
                );
                show_input = true;
                input_init = Some((output_name, "Archive filename"));
                show_compress = true;
                fmt_label = format!("Format: {}", format.label());
                show_lvl = fcap.supports_level;
                lvl_label = format!("Level {level}");
                show_solid = fcap.supports_solid;
                solid_label = format!("Solid: {}", if solid { "On" } else { "Off" });
                show_pw = fcap.supports_password_write;
                pw_masked = !show_password;
                error_msg = error;
                ok_label = if fcap.can_create { "Compress" } else { "Close" };
                focus_target = nodes.dlg_input;
            }
            ActiveDialog::Password {
                archive,
                show_password,
                error,
                ..
            } => {
                title = "Archive Password".into();
                body = format!(
                    "Enter password for {} (never logged or saved):",
                    archive.file_name().unwrap_or_default().to_string_lossy()
                );
                show_pw = true;
                pw_masked = !show_password;
                error_msg = error;
                ok_label = "Extract";
                focus_target = nodes.dlg_pw_input;
            }
            ActiveDialog::ExtractConflict { detail, .. } => {
                title = "Extraction Conflict".into();
                body = detail;
                ok_label = "Keep Both";
                alt_label = Some("Skip");
                show_replace = true;
            }
            ActiveDialog::ConfirmUnmount { volume } => {
                title = "Eject Volume?".into();
                body = format!(
                    "Unmount {} ({})?",
                    volume.mount_point.display(),
                    volume.device
                );
                ok_label = "Eject";
            }
            ActiveDialog::Transfers => {
                title = "Transfers".into();
                body = "Active and recent background jobs:".into();
                show_transfers = true;
                ok_label = "Close";
                show_cancel = false;
            }
            ActiveDialog::ErrorNotice {
                title: t,
                message: m,
            } => {
                title = t;
                body = m;
                ok_label = "OK";
                show_cancel = false;
            }
        }

        let _ = win.tree.update::<LabelComponent, _>(
            nodes.dlg_title,
            DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
            |l| l.text = title,
        );
        let _ = win.tree.update::<LabelComponent, _>(
            nodes.dlg_body,
            DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
            |l| l.text = body,
        );
        win.tree
            .set_visible(nodes.dlg_preview_img, show_preview_img);
        win.tree.set_visible(nodes.dlg_input, show_input);
        if let Some((init_val, placeholder)) = input_init {
            let err_clone = error_msg.clone();
            let _ = win.tree.update::<TextFieldComponent, _>(
                nodes.dlg_input,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tf| {
                    tf.placeholder = placeholder.into();
                    if opened_new {
                        tf.set_text(&init_val);
                    }
                    tf.validation = match err_clone {
                        Some(ref e) => ValidationState::Error(e.clone()),
                        None => ValidationState::Valid,
                    };
                },
            );
        }
        win.tree.set_visible(nodes.dlg_pw_row, show_pw);
        if show_pw {
            let err_clone = error_msg.clone();
            let _ = win.tree.update::<TextFieldComponent, _>(
                nodes.dlg_pw_input,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tf| {
                    if opened_new {
                        tf.set_text("");
                    }
                    tf.masked = pw_masked;
                    tf.validation = match err_clone {
                        Some(ref e) => ValidationState::Error(e.clone()),
                        None => ValidationState::Valid,
                    };
                },
            );
            let _ = win.tree.update::<ButtonComponent, _>(
                nodes.dlg_pw_toggle,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.label = if pw_masked { "Show" } else { "Hide" }.into(),
            );
        }
        win.tree.set_visible(nodes.dlg_compress_row, show_compress);
        if show_compress {
            let _ = win.tree.update::<ButtonComponent, _>(
                nodes.dlg_fmt_btn,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.label = fmt_label,
            );
            win.tree.set_visible(nodes.dlg_lvl_down, show_lvl);
            win.tree.set_visible(nodes.dlg_lvl_lbl, show_lvl);
            win.tree.set_visible(nodes.dlg_lvl_up, show_lvl);
            if show_lvl {
                let _ = win.tree.update::<LabelComponent, _>(
                    nodes.dlg_lvl_lbl,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |l| l.text = lvl_label,
                );
            }
            win.tree.set_visible(nodes.dlg_solid_btn, show_solid);
            if show_solid {
                let _ = win.tree.update::<ButtonComponent, _>(
                    nodes.dlg_solid_btn,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |b| b.label = solid_label,
                );
            }
        }
        win.tree.set_visible(nodes.dlg_transfers, show_transfers);
        let has_err = error_msg.is_some();
        win.tree.set_visible(nodes.dlg_error, has_err);
        if let Some(err) = error_msg {
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.dlg_error,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| l.text = err,
            );
        }
        win.tree.set_visible(nodes.dlg_alt_btn, alt_label.is_some());
        if let Some(al) = alt_label {
            let _ = win.tree.update::<ButtonComponent, _>(
                nodes.dlg_alt_btn,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |b| b.label = al.into(),
            );
        }
        win.tree.set_visible(nodes.dlg_replace_btn, show_replace);
        win.tree.set_visible(nodes.dlg_cancel_btn, show_cancel);
        let _ = win.tree.update::<ButtonComponent, _>(
            nodes.dlg_ok_btn,
            DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
            |b| b.label = ok_label.into(),
        );

        win.tree.set_visible(nodes.modal_backdrop, true);
        if opened_new {
            win.tree.set_focus(focus_target);
        }
    }

    pub fn sync_ui(&mut self, ctx: &mut AppContext) {
        let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) else {
            return;
        };
        let (
            title,
            tab_labels,
            active_tab,
            crumbs,
            status,
            show_insp,
            split_on,
            loc_mode,
            loc_text,
            has_menu,
            jobs_s,
        ) = {
            let st = self.shared.borrow();
            let title = format!("Files — {}", st.current_location().display_title());
            let labels: Vec<String> = st.tabs.iter().map(|t| t.location.display_title()).collect();
            let active = st.active_tab.min(st.tabs.len().saturating_sub(1));
            let crumbs = st.current_location().breadcrumbs();
            let active_n = st.transfers.active_count();
            let jobs_s = if active_n > 0 {
                format!("Transfers ({active_n})")
            } else {
                "Transfers".into()
            };
            let loc_t = st
                .current_dir_opt()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            (
                title,
                labels,
                active,
                crumbs,
                st.status.clone(),
                st.show_inspector,
                st.split_enabled,
                st.location_input_mode,
                loc_t,
                st.context_menu.is_some(),
                jobs_s,
            )
        };
        let entered_loc = loc_mode && !self.last_loc_mode;
        self.last_loc_mode = loc_mode;
        if let Some(win) = ctx.window_mut(wid) {
            win.set_title(title);
            let _ = win.tree.update::<TabBarComponent, _>(
                nodes.tabs,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |tb| {
                    tb.tabs = tab_labels;
                    tb.active = active_tab;
                },
            );
            win.tree.set_visible(nodes.breadcrumb, !loc_mode);
            win.tree.set_visible(nodes.location_input, loc_mode);
            if entered_loc {
                let _ = win.tree.update::<TextFieldComponent, _>(
                    nodes.location_input,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |tf| tf.set_text(&loc_text),
                );
                win.tree.set_focus(nodes.location_input);
            }
            let _ = win.tree.update::<BreadcrumbComponent, _>(
                nodes.breadcrumb,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |bc| {
                    bc.segments = crumbs;
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.status,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| {
                    l.text = status;
                },
            );
            let _ = win.tree.update::<LabelComponent, _>(
                nodes.transfer_btn_label,
                DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                |l| {
                    l.text = jobs_s;
                },
            );
            win.tree.set_visible(nodes.inspector, show_insp);
            win.tree.set_visible(nodes.secondary_pane, split_on);
            win.tree.set_visible(nodes.overlay, has_menu);
            win.tree.mark_dirty(nodes.sidebar, DirtyFlags::PAINT);
            win.tree.mark_dirty(nodes.workspace, DirtyFlags::PAINT);
            win.tree.mark_dirty(nodes.secondary_pane, DirtyFlags::PAINT);
            win.tree.mark_dirty(nodes.inspector, DirtyFlags::PAINT);
            win.tree.mark_dirty(nodes.overlay, DirtyFlags::PAINT);
        }
        self.sync_dialog_ui(ctx);
    }

    fn handle_open_selection(&mut self, ctx: &mut AppContext) {
        let loc_and_sel = {
            let st = self.shared.borrow();
            if let Location::Archive {
                ref archive_path, ..
            } = st.current_location()
            {
                let inner = st.selected_archive_paths.iter().next().cloned();
                (Some(archive_path.clone()), inner, None)
            } else {
                let first = st.selected.iter().next().cloned();
                (None, None, first)
            }
        };
        if let (Some(arch), Some(inner), _) = loc_and_sel {
            let is_dir = self
                .shared
                .borrow()
                .entries
                .iter()
                .find(|e| e.path == Path::new(&inner))
                .is_some_and(|e| e.is_dir);
            if is_dir {
                self.shared.borrow_mut().navigate_to(Location::Archive {
                    archive_path: arch,
                    inner_path: inner,
                });
            } else {
                self.shared.borrow_mut().update_inspector();
            }
            return;
        }
        let Some(target) = loc_and_sel.2 else { return };
        if target.is_dir() {
            self.shared
                .borrow_mut()
                .navigate_to(Location::Directory(target));
            return;
        }
        let kind = crate::model::classify_entry(&target, false, false);
        if kind == EntryKind::DiskImage {
            self.handle_mount_image(&target);
            return;
        }
        if kind == EntryKind::Archive {
            self.shared.borrow_mut().navigate_to(Location::Archive {
                archive_path: target,
                inner_path: String::new(),
            });
            return;
        }
        if crate::model::is_text_editable(&target) {
            let res = ctx.services.app_launcher.launch_app(
                "org.dl.edit.desktop",
                &[target.to_string_lossy().into_owned()],
            );
            self.shared.borrow_mut().status = match res {
                Ok(()) => format!(
                    "Opened {} in DL-Edit",
                    target.file_name().unwrap_or_default().to_string_lossy()
                ),
                Err(e) => format!("DL-Edit unavailable: {e}"),
            };
        } else {
            let res = ctx.services.url_opener.open_url(&target.to_string_lossy());
            self.shared.borrow_mut().status = match res {
                Ok(()) => format!(
                    "Opened {}",
                    target.file_name().unwrap_or_default().to_string_lossy()
                ),
                Err(e) => format!("Cannot open file: {e}"),
            };
        }
    }

    fn handle_mount_image(&mut self, img: &Path) {
        let mut st = self.shared.borrow_mut();
        if let Some(existing) = crate::mounts::find_existing_mount(img, &st.volumes) {
            let mp = existing.mount_point;
            st.navigate_to(Location::Directory(mp));
            st.status = "Opened already-mounted image".into();
            return;
        }
        if crate::mounts::has_udisksctl() {
            let managed = st.managed_mounts.clone();
            st.transfers.enqueue(TransferSpec::MountImage {
                image_path: img.to_path_buf(),
                existing_managed: managed,
            });
            st.status = "Mounting disk image...".into();
        } else if st.caps.for_format(ArchiveFormat::Iso).can_browse
            && img
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("iso"))
        {
            st.navigate_to(Location::Archive {
                archive_path: img.to_path_buf(),
                inner_path: String::new(),
            });
            st.status = "udisksctl unavailable — browsing ISO in read-only archive mode".into();
        } else {
            let kind = crate::mounts::detect_disk_image(img)
                .map(|k| k.label())
                .unwrap_or("Disk Image");
            st.dialog = Some(ActiveDialog::ErrorNotice {
                title: "Mount Unavailable".into(),
                message: format!(
                    "Cannot mount {kind}: udisksctl (UDisks2/PolicyKit) is not installed on this system."
                ),
            });
            st.status = "Mount unavailable: udisksctl not installed".into();
        }
    }

    fn resolve_terminal_dir(&self, sidebar_only: bool) -> Option<PathBuf> {
        let st = self.shared.borrow();
        if sidebar_only {
            return st.context_menu.as_ref().and_then(|m| m.target_path.clone());
        }
        if let Some(ref m) = st.context_menu {
            if let Some(ref p) = m.target_path {
                if p.is_dir() {
                    return Some(p.clone());
                }
            }
        }
        if let Some(sel) = st.selected.iter().next() {
            if sel.is_dir() {
                return Some(sel.clone());
            }
        }
        st.current_dir_opt()
    }

    fn enqueue_extract_with_conflict(
        &mut self,
        archive: PathBuf,
        dest_dir: PathBuf,
        selected: Option<Vec<String>>,
        conflict: ArchiveConflict,
    ) {
        self.shared
            .borrow_mut()
            .transfers
            .enqueue(TransferSpec::Extract {
                archive,
                options: ExtractOptions {
                    dest_dir,
                    selected,
                    password: None,
                    conflict,
                    limits: Default::default(),
                },
            });
    }
}

impl Application for FilesRuntimeApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        for (id, title, cat, sc) in [
            (CMD_BACK, "Back", "Go", None),
            (CMD_FORWARD, "Forward", "Go", None),
            (CMD_PARENT, "Parent Folder", "Go", None),
            (CMD_OPEN, "Open", "File", None),
            (CMD_PREVIEW, "Quick Preview", "File", None),
            (CMD_OPEN_EDIT, "Open in DL-Edit", "File", None),
            (CMD_OPEN_TERMINAL, "Open Terminal Here", "File", None),
            (
                CMD_OPEN_TERMINAL_SIDEBAR,
                "Open Terminal Here",
                "File",
                None,
            ),
            (
                CMD_NEW_TAB,
                "New Tab",
                "File",
                Some(Shortcut::ctrl(20, "T")),
            ),
            (
                CMD_NEW_FOLDER,
                "New Folder…",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_N, "N")),
            ),
            (CMD_NEW_FILE, "New File…", "File", None),
            (CMD_RENAME, "Rename…", "File", None),
            (CMD_PROPERTIES, "Properties", "File", None),
            (CMD_STAR_TOGGLE, "Toggle Star", "File", None),
            (CMD_COMPRESS_DIALOG, "Compress…", "Archive", None),
            (CMD_COMPRESS_TAR_GZ, "Compress (.tar.gz)", "Archive", None),
            (CMD_COMPRESS_ZIP, "Compress (.zip)", "Archive", None),
            (CMD_EXTRACT_HERE, "Extract Here", "Archive", None),
            (CMD_EXTRACT_FOLDER, "Extract to New Folder", "Archive", None),
            (CMD_EXTRACT_SELECTED, "Extract Selected", "Archive", None),
            (CMD_BROWSE_ARCHIVE, "Browse Archive", "Archive", None),
            (CMD_MOUNT_IMAGE, "Mount Image", "Storage", None),
            (CMD_EJECT_VOLUME, "Eject Volume", "Storage", None),
            (
                CMD_COPY,
                "Copy",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_C, "C")),
            ),
            (
                CMD_CUT,
                "Cut",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_X, "X")),
            ),
            (
                CMD_PASTE,
                "Paste",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_V, "V")),
            ),
            (CMD_DUPLICATE, "Duplicate", "Edit", None),
            (
                CMD_SELECT_ALL,
                "Select All",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_A, "A")),
            ),
            (
                CMD_UNDO,
                "Undo",
                "Edit",
                Some(Shortcut::ctrl(keycode::KEY_Z, "Z")),
            ),
            (CMD_MOVE_OTHER_PANE, "Move to Other Pane", "Edit", None),
            (CMD_TRASH, "Move to Trash", "Edit", None),
            (CMD_RESTORE, "Restore from Trash", "Edit", None),
            (CMD_DELETE_PERMANENT, "Delete Permanently", "Edit", None),
            (CMD_TOGGLE_VIEW, "Grid / List", "View", None),
            (CMD_TOGGLE_HIDDEN, "Hidden Files", "View", None),
            (CMD_SORT_CYCLE, "Cycle Sort", "View", None),
            (CMD_SORT_ORDER, "Reverse Sort", "View", None),
            (CMD_GROUP_TOGGLE, "Group by Kind", "View", None),
            (CMD_TOGGLE_SPLIT, "Split View", "View", None),
            (CMD_TOGGLE_INSPECTOR, "Inspector", "View", None),
            (CMD_TOGGLE_TRANSFERS, "Transfers", "View", None),
            (CMD_TOGGLE_RECURSIVE, "Recursive Search", "View", None),
            (
                CMD_REFRESH,
                "Refresh",
                "View",
                Some(Shortcut::ctrl(keycode::KEY_R, "R")),
            ),
            (
                CMD_SEARCH_FOCUS,
                "Search",
                "View",
                Some(Shortcut::ctrl(keycode::KEY_F, "F")),
            ),
            (
                CMD_LOCATION_FOCUS,
                "Go to Location",
                "Go",
                Some(Shortcut::ctrl(keycode::KEY_L, "L")),
            ),
        ] {
            let mut d = CommandDescriptor::new(id, title).category(cat);
            if let Some(s) = sc {
                d = d.shortcut(s);
            }
            ctx.commands.register_descriptor(d);
        }

        ctx.menu_bar = MenuBarModel::new()
            .add_menu(
                MenuModel::new("File")
                    .push(MenuNode::action(CMD_NEW_TAB))
                    .push(MenuNode::action(CMD_NEW_FOLDER))
                    .push(MenuNode::action(CMD_NEW_FILE))
                    .separator()
                    .push(MenuNode::action(CMD_PREVIEW))
                    .push(MenuNode::action(CMD_OPEN_EDIT))
                    .push(MenuNode::action(CMD_OPEN_TERMINAL))
                    .push(MenuNode::action(CMD_PROPERTIES)),
            )
            .add_menu(
                MenuModel::new("Edit")
                    .push(MenuNode::action(CMD_UNDO))
                    .separator()
                    .push(MenuNode::action(CMD_COPY))
                    .push(MenuNode::action(CMD_CUT))
                    .push(MenuNode::action(CMD_PASTE))
                    .push(MenuNode::action(CMD_DUPLICATE))
                    .push(MenuNode::action(CMD_RENAME))
                    .separator()
                    .push(MenuNode::action(CMD_TRASH))
                    .push(MenuNode::action(CMD_RESTORE))
                    .push(MenuNode::action(CMD_DELETE_PERMANENT)),
            )
            .add_menu(
                MenuModel::new("Archive")
                    .push(MenuNode::action(CMD_COMPRESS_DIALOG))
                    .push(MenuNode::action(CMD_COMPRESS_ZIP))
                    .push(MenuNode::action(CMD_COMPRESS_TAR_GZ))
                    .separator()
                    .push(MenuNode::action(CMD_BROWSE_ARCHIVE))
                    .push(MenuNode::action(CMD_EXTRACT_HERE))
                    .push(MenuNode::action(CMD_EXTRACT_FOLDER)),
            )
            .add_menu(
                MenuModel::new("View")
                    .push(MenuNode::action(CMD_TOGGLE_VIEW))
                    .push(MenuNode::action(CMD_TOGGLE_HIDDEN))
                    .push(MenuNode::action(CMD_SORT_CYCLE))
                    .push(MenuNode::action(CMD_GROUP_TOGGLE))
                    .push(MenuNode::action(CMD_TOGGLE_SPLIT))
                    .push(MenuNode::action(CMD_TOGGLE_INSPECTOR))
                    .push(MenuNode::action(CMD_TOGGLE_TRANSFERS))
                    .push(MenuNode::action(CMD_REFRESH)),
            );

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.files".into(),
            title: "Files".into(),
            initial_size: Size::new(1040, 660),
            min_size: Size::new(420, 320),
            restore_key: Some("files-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);

        let toolbar = ToolbarComponent {
            actions: vec![
                ToolbarAction {
                    command: CommandId::new(CMD_BACK),
                    label: "Back".into(),
                    icon: IconName::ArrowLeft,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_FORWARD),
                    label: "Fwd".into(),
                    icon: IconName::ArrowRight,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_PARENT),
                    label: "Up".into(),
                    icon: IconName::ArrowUp,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_NEW_FOLDER),
                    label: "Folder".into(),
                    icon: IconName::Plus,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_TOGGLE_VIEW),
                    label: "View".into(),
                    icon: IconName::GridView,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_SORT_CYCLE),
                    label: "Sort".into(),
                    icon: IconName::Sort,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_OPEN_TERMINAL),
                    label: "Term".into(),
                    icon: IconName::Terminal,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_COMPRESS_DIALOG),
                    label: "Archive".into(),
                    icon: IconName::Archive,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_EXTRACT_HERE),
                    label: "Extract".into(),
                    icon: IconName::Download,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_TOGGLE_INSPECTOR),
                    label: "Info".into(),
                    icon: IconName::FileInformation,
                },
                ToolbarAction {
                    command: CommandId::new(CMD_TOGGLE_TRANSFERS),
                    label: "Jobs".into(),
                    icon: IconName::Refresh,
                },
            ],
        };

        let mut tab_bar = TabBarComponent::new(Vec::new(), 0);
        let sh_tab = Rc::clone(&self.shared);
        tab_bar.on_select = Some(Box::new(move |idx| {
            let mut st = sh_tab.borrow_mut();
            if idx < st.tabs.len() {
                st.active_tab = idx;
                st.reload();
            }
        }));

        let mut breadcrumb = BreadcrumbComponent {
            segments: Vec::new(),
            on_click: None,
        };
        let sh_bc = Rc::clone(&self.shared);
        breadcrumb.on_click = Some(Box::new(move |idx| {
            let mut st = sh_bc.borrow_mut();
            match st.current_location().clone() {
                Location::Directory(p) => {
                    let comps: Vec<PathBuf> = p
                        .components()
                        .map(|c| PathBuf::from(c.as_os_str()))
                        .collect();
                    if idx < comps.len() {
                        let mut rebuilt = PathBuf::new();
                        for c in &comps[..=idx] {
                            rebuilt.push(c);
                        }
                        st.navigate_to(Location::Directory(rebuilt));
                    }
                }
                Location::Archive {
                    archive_path,
                    inner_path,
                } => {
                    if idx == 0 {
                        st.navigate_to(Location::Archive {
                            archive_path,
                            inner_path: String::new(),
                        });
                    } else {
                        let segs: Vec<&str> = inner_path
                            .trim_matches('/')
                            .split('/')
                            .filter(|s| !s.is_empty())
                            .collect();
                        let inner = segs.into_iter().take(idx).collect::<Vec<_>>().join("/");
                        st.navigate_to(Location::Archive {
                            archive_path,
                            inner_path: inner,
                        });
                    }
                }
                _ => {}
            }
        }));

        let mut location_input = TextFieldComponent::new("Enter path...");
        let sh_loc_change = Rc::clone(&self.shared);
        location_input.on_change = Some(Box::new(move |t| {
            sh_loc_change.borrow_mut().location_input_text = t.to_owned();
        }));
        let sh_loc_submit = Rc::clone(&self.shared);
        location_input.on_submit = Some(Box::new(move |t| {
            let mut st = sh_loc_submit.borrow_mut();
            let trimmed = t.trim();
            let p = PathBuf::from(trimmed);
            st.location_input_mode = false;
            if p.is_dir() {
                st.navigate_to(Location::Directory(p));
            } else {
                st.status = format!("Directory not found: {trimmed}");
            }
            st.pending_command = Some("ui.sync".into());
        }));

        let mut search = TextFieldComponent::search("Search files...");
        let sh_search = Rc::clone(&self.shared);
        search.on_change = Some(Box::new(move |q| {
            let mut st = sh_search.borrow_mut();
            st.search_query = q.to_owned();
            st.search_pending_ms = 220.0;
            if st.search_query.trim().is_empty() {
                st.search.cancel_active();
                st.search_active_results = None;
                st.reload();
            }
        }));

        let mut dlg_input = TextFieldComponent::new("Name");
        let sh_din_chg = Rc::clone(&self.shared);
        dlg_input.on_change = Some(Box::new(move |text| {
            let mut st = sh_din_chg.borrow_mut();
            let cur_dir = st.current_dir_opt();
            if let Some(ref mut dlg) = st.dialog {
                match dlg {
                    ActiveDialog::NewFolder { name, error }
                    | ActiveDialog::NewFile { name, error } => {
                        *name = text.to_owned();
                        *error = cur_dir
                            .as_deref()
                            .and_then(|d| fs_ops::validate_new_entry_name(d, text).err());
                    }
                    ActiveDialog::Rename {
                        target,
                        name,
                        error,
                    } => {
                        *name = text.to_owned();
                        *error = fs_ops::validate_rename_target(target, text).err();
                    }
                    ActiveDialog::Compress {
                        output_name, error, ..
                    } => {
                        *output_name = text.to_owned();
                        *error = fs_ops::validate_entry_name(text).err();
                    }
                    _ => {}
                }
            }
        }));
        let sh_din_sub = Rc::clone(&self.shared);
        dlg_input.on_submit = Some(Box::new(move |text| {
            let mut st = sh_din_sub.borrow_mut();
            if let Some(ref mut dlg) = st.dialog {
                match dlg {
                    ActiveDialog::NewFolder { name, .. }
                    | ActiveDialog::NewFile { name, .. }
                    | ActiveDialog::Rename { name, .. } => *name = text.to_owned(),
                    ActiveDialog::Compress { output_name, .. } => *output_name = text.to_owned(),
                    _ => {}
                }
            }
            st.pending_command = Some(CMD_DIALOG_CONFIRM.into());
        }));

        let mut dlg_pw_input = TextFieldComponent::password("Password");
        let sh_pw_chg = Rc::clone(&self.shared);
        dlg_pw_input.on_change = Some(Box::new(move |text| {
            let mut st = sh_pw_chg.borrow_mut();
            if let Some(ref mut dlg) = st.dialog {
                match dlg {
                    ActiveDialog::Password {
                        password, error, ..
                    } => {
                        *password = SecretString::new(text.to_owned());
                        *error = None;
                    }
                    ActiveDialog::Compress { password, .. } => {
                        *password = SecretString::new(text.to_owned());
                    }
                    _ => {}
                }
            }
        }));
        let sh_pw_sub = Rc::clone(&self.shared);
        dlg_pw_input.on_submit = Some(Box::new(move |text| {
            let mut st = sh_pw_sub.borrow_mut();
            if let Some(ref mut dlg) = st.dialog {
                match dlg {
                    ActiveDialog::Password {
                        password, error, ..
                    } => {
                        *password = SecretString::new(text.to_owned());
                        *error = None;
                    }
                    ActiveDialog::Compress { password, .. } => {
                        *password = SecretString::new(text.to_owned());
                    }
                    _ => {}
                }
            }
            st.pending_command = Some(CMD_DIALOG_CONFIRM.into());
        }));

        if let Some(win) = ctx.window_mut(wid) {
            let modal_card = UiNode::new(ModalSurface::new()).key("modal_card").child(
                UiNode::new(StackComponent::column(8).padding(InsetsPx::all(16)))
                    .child(UiNode::new(LabelComponent::new("Dialog")).key("dlg_title"))
                    .child(UiNode::new(LabelComponent::muted("")).key("dlg_body"))
                    .child(
                        UiNode::new(FilesPreviewImageComponent {
                            shared: Rc::clone(&self.shared),
                        })
                        .key("dlg_preview_img")
                        .visible(false),
                    )
                    .child(UiNode::new(dlg_input).key("dlg_input").visible(false))
                    .child(
                        UiNode::new(StackComponent::row(6))
                            .key("dlg_pw_row")
                            .visible(false)
                            .child(UiNode::new(dlg_pw_input).key("dlg_pw_input").style(
                                LayoutStyle {
                                    width: LengthSpec::Grow(1.0),
                                    ..LayoutStyle::default()
                                },
                            ))
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Show").command(CMD_DIALOG_TOGGLE_PW),
                                )
                                .key("dlg_pw_toggle"),
                            ),
                    )
                    .child(
                        UiNode::new(StackComponent::row(6))
                            .key("dlg_compress_row")
                            .visible(false)
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Format: ZIP")
                                        .command(CMD_DIALOG_CYCLE_FORMAT),
                                )
                                .key("dlg_fmt_btn"),
                            )
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("-").command(CMD_DIALOG_LEVEL_DOWN),
                                )
                                .key("dlg_lvl_down"),
                            )
                            .child(UiNode::new(LabelComponent::muted("Level 6")).key("dlg_lvl_lbl"))
                            .child(
                                UiNode::new(ButtonComponent::new("+").command(CMD_DIALOG_LEVEL_UP))
                                    .key("dlg_lvl_up"),
                            )
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Solid: Off")
                                        .command(CMD_DIALOG_TOGGLE_SOLID),
                                )
                                .key("dlg_solid_btn"),
                            ),
                    )
                    .child(
                        UiNode::new(FilesTransfersPanelComponent {
                            shared: Rc::clone(&self.shared),
                        })
                        .key("dlg_transfers")
                        .visible(false),
                    )
                    .child(
                        UiNode::new(LabelComponent::muted(""))
                            .key("dlg_error")
                            .visible(false),
                    )
                    .child(
                        UiNode::new(StackComponent::row(8))
                            .key("dlg_buttons")
                            .child(
                                UiNode::new(ButtonComponent::new("Skip").command(CMD_DIALOG_ALT))
                                    .key("dlg_alt_btn")
                                    .visible(false),
                            )
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Replace").command(CMD_DIALOG_REPLACE),
                                )
                                .key("dlg_replace_btn")
                                .visible(false),
                            )
                            .child(
                                UiNode::new(
                                    ButtonComponent::new("Cancel").command(CMD_DIALOG_CANCEL),
                                )
                                .key("dlg_cancel_btn"),
                            )
                            .child(
                                UiNode::new(
                                    ButtonComponent::primary("OK").command(CMD_DIALOG_CONFIRM),
                                )
                                .key("dlg_ok_btn"),
                            ),
                    ),
            );

            let _ =
                mount_root(
                    &mut win.tree,
                    UiNode::new(ZStackComponent::default())
                        .key("files-zroot")
                        .child(
                            UiNode::new(GlassWindow::new("DL Files").icon(IconName::Folder)).child(
                                UiNode::new(StackComponent::column(6).padding(InsetsPx::all(8)))
                                    .child(UiNode::new(tab_bar).key("tabs"))
                                    .child(UiNode::new(toolbar).key("toolbar"))
                                    .child(
                                        UiNode::new(StackComponent::row(8))
                                            .child(UiNode::new(breadcrumb).key("breadcrumb").style(
                                                LayoutStyle {
                                                    width: LengthSpec::Grow(1.0),
                                                    ..LayoutStyle::default()
                                                },
                                            ))
                                            .child(
                                                UiNode::new(location_input)
                                                    .key("location_input")
                                                    .visible(false)
                                                    .style(LayoutStyle {
                                                        width: LengthSpec::Grow(1.0),
                                                        ..LayoutStyle::default()
                                                    }),
                                            )
                                            .child(UiNode::new(search).key("search").style(
                                                LayoutStyle {
                                                    width: LengthSpec::Fixed(220),
                                                    ..LayoutStyle::default()
                                                },
                                            )),
                                    )
                                    .child(
                                        UiNode::new(StackComponent::row(8))
                                            .style(LayoutStyle {
                                                height: LengthSpec::Grow(1.0),
                                                ..LayoutStyle::default()
                                            })
                                            .child(
                                                UiNode::new(FilesSidebarComponent {
                                                    shared: Rc::clone(&self.shared),
                                                })
                                                .key("sidebar"),
                                            )
                                            .child(
                                                UiNode::new(FilesWorkspaceComponent {
                                                    shared: Rc::clone(&self.shared),
                                                })
                                                .key("workspace")
                                                .style(LayoutStyle {
                                                    width: LengthSpec::Grow(1.0),
                                                    height: LengthSpec::Grow(1.0),
                                                    ..LayoutStyle::default()
                                                }),
                                            )
                                            .child(
                                                UiNode::new(FilesSecondaryPaneComponent {
                                                    shared: Rc::clone(&self.shared),
                                                })
                                                .key("secondary_pane")
                                                .visible(false),
                                            )
                                            .child(
                                                UiNode::new(FilesInspectorComponent {
                                                    shared: Rc::clone(&self.shared),
                                                })
                                                .key("inspector"),
                                            ),
                                    )
                                    .child(UiNode::new(DividerComponent::horizontal()))
                                    .child(
                                        UiNode::new(StackComponent::row(8))
                                            .child(
                                                UiNode::new(LabelComponent::muted("Ready"))
                                                    .key("status")
                                                    .style(LayoutStyle {
                                                        width: LengthSpec::Grow(1.0),
                                                        ..LayoutStyle::default()
                                                    }),
                                            )
                                            .child(
                                                UiNode::new(LabelComponent::muted("Transfers"))
                                                    .key("transfer_label"),
                                            ),
                                    ),
                            ),
                        )
                        .child(
                            UiNode::new(FilesOverlayComponent {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("overlay")
                            .visible(false),
                        )
                        .child(
                            UiNode::new(FilesModalBackdropComponent {
                                shared: Rc::clone(&self.shared),
                            })
                            .key("modal_backdrop")
                            .visible(false)
                            .child(modal_card),
                        ),
                );
            self.nodes = Some(UiNodes {
                tabs: win.tree.find_by_key("tabs").unwrap(),
                breadcrumb: win.tree.find_by_key("breadcrumb").unwrap(),
                location_input: win.tree.find_by_key("location_input").unwrap(),
                search: win.tree.find_by_key("search").unwrap(),
                sidebar: win.tree.find_by_key("sidebar").unwrap(),
                workspace: win.tree.find_by_key("workspace").unwrap(),
                secondary_pane: win.tree.find_by_key("secondary_pane").unwrap(),
                inspector: win.tree.find_by_key("inspector").unwrap(),
                overlay: win.tree.find_by_key("overlay").unwrap(),
                modal_backdrop: win.tree.find_by_key("modal_backdrop").unwrap(),
                dlg_title: win.tree.find_by_key("dlg_title").unwrap(),
                dlg_body: win.tree.find_by_key("dlg_body").unwrap(),
                dlg_preview_img: win.tree.find_by_key("dlg_preview_img").unwrap(),
                dlg_input: win.tree.find_by_key("dlg_input").unwrap(),
                dlg_pw_row: win.tree.find_by_key("dlg_pw_row").unwrap(),
                dlg_pw_input: win.tree.find_by_key("dlg_pw_input").unwrap(),
                dlg_pw_toggle: win.tree.find_by_key("dlg_pw_toggle").unwrap(),
                dlg_compress_row: win.tree.find_by_key("dlg_compress_row").unwrap(),
                dlg_fmt_btn: win.tree.find_by_key("dlg_fmt_btn").unwrap(),
                dlg_lvl_down: win.tree.find_by_key("dlg_lvl_down").unwrap(),
                dlg_lvl_lbl: win.tree.find_by_key("dlg_lvl_lbl").unwrap(),
                dlg_lvl_up: win.tree.find_by_key("dlg_lvl_up").unwrap(),
                dlg_solid_btn: win.tree.find_by_key("dlg_solid_btn").unwrap(),
                dlg_transfers: win.tree.find_by_key("dlg_transfers").unwrap(),
                dlg_error: win.tree.find_by_key("dlg_error").unwrap(),
                dlg_alt_btn: win.tree.find_by_key("dlg_alt_btn").unwrap(),
                dlg_replace_btn: win.tree.find_by_key("dlg_replace_btn").unwrap(),
                dlg_cancel_btn: win.tree.find_by_key("dlg_cancel_btn").unwrap(),
                dlg_ok_btn: win.tree.find_by_key("dlg_ok_btn").unwrap(),
                status: win.tree.find_by_key("status").unwrap(),
                transfer_btn_label: win.tree.find_by_key("transfer_label").unwrap(),
            });
            if let Some(ws) = win.tree.find_by_key("workspace") {
                win.tree.set_focus(ws);
            }
        }
        self.sync_ui(ctx);
    }

    fn on_tick(&mut self, ctx: &mut AppContext, dt_ms: f32) -> bool {
        let mut changed = false;
        let mut mount_to_open: Option<PathBuf> = None;

        // 1. Drain bounded background transfers & mount/unmount completions.
        {
            let mut st = self.shared.borrow_mut();
            let report = st.transfers.drain();
            if let Some(vol) = report.new_mount {
                // Only claim ownership for mounts actually created by DL Files.
                if vol.managed_by_us {
                    let exists = st
                        .managed_mounts
                        .iter()
                        .any(|m| m.loop_device == vol.device);
                    if !exists {
                        st.managed_mounts.push(crate::mounts::ManagedMount {
                            image_path: vol.backing_image.clone().unwrap_or_default(),
                            loop_device: vol.device.clone(),
                            mount_point: vol.mount_point.clone(),
                        });
                    }
                }
                st.refresh_sidebar();
                mount_to_open = Some(vol.mount_point);
            }
            if let Some(vol) = report.removed_mount {
                st.managed_mounts
                    .retain(|m| m.mount_point != vol.mount_point);
                st.refresh_sidebar();
            }
            for u in report.undo_actions {
                st.push_undo(u);
            }
            if let Some(msg) = report.message {
                if msg.to_ascii_lowercase().contains("password") {
                    let pw_dialog = st
                        .transfers
                        .records
                        .iter()
                        .find(|r| r.status == crate::tasks::JobStatus::Failed)
                        .and_then(|rec| match &rec.spec {
                            TransferSpec::Extract { archive, options } => {
                                Some(ActiveDialog::Password {
                                    archive: archive.clone(),
                                    dest_dir: options.dest_dir.clone(),
                                    selected: options.selected.clone(),
                                    password: SecretString::default(),
                                    show_password: false,
                                    error: Some(msg.clone()),
                                })
                            }
                            _ => None,
                        });
                    if let Some(dlg) = pw_dialog {
                        st.dialog = Some(dlg);
                    }
                }
                st.status = msg;
                changed = true;
            }
            if report.reload_needed {
                st.reload();
                changed = true;
            }
            if st.thumbs.drain() {
                changed = true;
            }
        }
        if let Some(mp) = mount_to_open {
            self.shared
                .borrow_mut()
                .navigate_to(Location::Directory(mp));
            changed = true;
        }

        // 2. Debounced async search & stale-result rejection.
        {
            let mut st = self.shared.borrow_mut();
            if st.search_pending_ms > 0.0 {
                st.search_pending_ms -= dt_ms;
                if st.search_pending_ms <= 0.0 {
                    st.search_pending_ms = 0.0;
                    if let Some(root) = st.current_dir_opt() {
                        let q = st.search_query.clone();
                        let hidden = st.show_hidden;
                        let rec = st.search.recursive;
                        let fk = st.search.filter_kind;
                        st.search.start(root, q, hidden, rec, fk);
                        st.status = "Searching...".into();
                        changed = true;
                    }
                }
            }
            if let Some(results) = st.search.poll() {
                st.search_active_results = Some(results);
                st.reload();
                changed = true;
            }
        }

        // 3. Touch long-press context menu trigger via shared DL Touch GestureArbiter.
        {
            let mut st = self.shared.borrow_mut();
            st.gesture_clock_ms = st
                .gesture_clock_ms
                .saturating_add(dt_ms.max(0.0).round() as u32);
            let now = st.gesture_clock_ms;
            if let Some(dl_kit::sdk::touch::GestureKind::LongPress { pos }) =
                st.gesture_arbiter.tick(now)
            {
                if let Some((idx, _)) = st.long_press_target.take() {
                    let path = st.entries.get(idx).map(|e| e.path.clone());
                    st.context_menu = Some(ContextMenuState {
                        pos,
                        items: vec![
                            (CMD_OPEN.into(), "Open".into()),
                            (CMD_PREVIEW.into(), "Quick Preview".into()),
                            (CMD_OPEN_TERMINAL.into(), "Open Terminal Here".into()),
                            (CMD_COMPRESS_DIALOG.into(), "Compress…".into()),
                            (CMD_PROPERTIES.into(), "Properties".into()),
                        ],
                        target_path: path,
                        target_volume: None,
                    });
                    changed = true;
                }
            }
        }

        let pending = self.shared.borrow_mut().pending_command.take();
        if let (Some(cmd), Some(wid)) = (pending, self.window_id) {
            self.on_command(ctx, wid, &CommandId::new(cmd));
            changed = true;
        }

        if changed {
            self.sync_ui(ctx);
        }
        changed
    }

    fn on_shutdown(&mut self, _ctx: &mut AppContext) {
        let mut st = self.shared.borrow_mut();
        let active = st.current_dir_opt();
        let _ = crate::mounts::cleanup_managed_mounts(&mut st.managed_mounts, active.as_deref());
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, command: &CommandId) -> bool {
        let cmd = command.as_str();
        if cmd == "ui.sync" {
            self.sync_ui(ctx);
            return true;
        }
        let mut handled = true;
        match cmd {
            CMD_BACK => {
                let mut st = self.shared.borrow_mut();
                if st.current_tab_mut().go_back() {
                    st.reload();
                }
            }
            CMD_FORWARD => {
                let mut st = self.shared.borrow_mut();
                if st.current_tab_mut().go_forward() {
                    st.reload();
                }
            }
            CMD_PARENT => {
                let mut st = self.shared.borrow_mut();
                match st.current_location().clone() {
                    Location::Directory(p) => {
                        if let Some(parent) = p.parent().map(Path::to_path_buf) {
                            st.navigate_to(Location::Directory(parent));
                        }
                    }
                    Location::Archive {
                        archive_path,
                        inner_path,
                    } => {
                        if inner_path.is_empty() {
                            if let Some(parent) = archive_path.parent().map(Path::to_path_buf) {
                                st.navigate_to(Location::Directory(parent));
                            }
                        } else {
                            let parent_inner = inner_path
                                .trim_end_matches('/')
                                .rsplit_once('/')
                                .map(|(p, _)| p.to_owned())
                                .unwrap_or_default();
                            st.navigate_to(Location::Archive {
                                archive_path,
                                inner_path: parent_inner,
                            });
                        }
                    }
                    _ => {}
                }
            }
            CMD_SPLIT_PARENT => {
                let mut st = self.shared.borrow_mut();
                if let Some(p) = st.secondary_dir.parent().map(Path::to_path_buf) {
                    st.secondary_dir = p;
                    st.secondary_selected = None;
                    st.reload();
                }
            }
            CMD_OPEN => self.handle_open_selection(ctx),
            CMD_PREVIEW => {
                let mut st = self.shared.borrow_mut();
                if let Some(sel) = st.selected.iter().next().cloned() {
                    if let Ok(meta) = fs_ops::inspect_metadata(&sel, None) {
                        let text_body = if meta.kind != EntryKind::Image
                            && meta.kind != EntryKind::DiskImage
                            && meta.mime != "application/pdf"
                        {
                            fs_ops::read_full_text_preview(&sel, 64 * 1024, 16)
                        } else {
                            None
                        };
                        let rich_meta = crate::thumbs::probe_rich_metadata(&sel, st.thumbs.caps());
                        st.dialog = Some(ActiveDialog::Preview {
                            meta,
                            text_body,
                            rich_meta,
                        });
                    }
                }
            }
            CMD_OPEN_EDIT => {
                let sel = self.shared.borrow().selected.iter().next().cloned();
                if let Some(p) = sel {
                    if p.is_file() && crate::model::is_text_editable(&p) {
                        let res = ctx
                            .services
                            .app_launcher
                            .launch_app("org.dl.edit.desktop", &[p.to_string_lossy().into_owned()]);
                        self.shared.borrow_mut().status = match res {
                            Ok(()) => format!(
                                "Opened {} in DL-Edit",
                                p.file_name().unwrap_or_default().to_string_lossy()
                            ),
                            Err(e) => format!("DL-Edit unavailable: {e}"),
                        };
                    }
                }
            }
            CMD_OPEN_TERMINAL | CMD_OPEN_TERMINAL_SIDEBAR => {
                let target = self.resolve_terminal_dir(cmd == CMD_OPEN_TERMINAL_SIDEBAR);
                self.shared.borrow_mut().context_menu = None;
                if let Some(dir) = target {
                    match open_terminal_here(&dir, &ctx.services) {
                        Ok(canon) => {
                            self.shared.borrow_mut().status =
                                format!("Launched DL Terminal in {}", canon.display());
                        }
                        Err(err) => {
                            let mut st = self.shared.borrow_mut();
                            st.status = err.clone();
                            st.dialog = Some(ActiveDialog::ErrorNotice {
                                title: "Terminal Unavailable".into(),
                                message: err,
                            });
                        }
                    }
                }
            }
            CMD_NEW_TAB => {
                let mut st = self.shared.borrow_mut();
                let loc = st.current_location().clone();
                st.tabs.push(TabState::new(loc));
                st.active_tab = st.tabs.len() - 1;
                st.reload();
            }
            CMD_NEW_FOLDER => {
                let mut st = self.shared.borrow_mut();
                if let Some(dir) = st.current_dir_opt() {
                    let suggested = fs_ops::unique_dest(&dir, "New Folder")
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    st.dialog = Some(ActiveDialog::NewFolder {
                        name: suggested,
                        error: None,
                    });
                }
            }
            CMD_NEW_FILE => {
                let mut st = self.shared.borrow_mut();
                if let Some(dir) = st.current_dir_opt() {
                    let suggested = fs_ops::unique_dest(&dir, "Untitled.txt")
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    st.dialog = Some(ActiveDialog::NewFile {
                        name: suggested,
                        error: None,
                    });
                }
            }
            CMD_RENAME => {
                let mut st = self.shared.borrow_mut();
                if let Some(target) = st.selected.iter().next().cloned() {
                    let name = target
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    st.dialog = Some(ActiveDialog::Rename {
                        target,
                        name,
                        error: None,
                    });
                }
            }
            CMD_COPY => {
                let mut st = self.shared.borrow_mut();
                if let Location::Archive { archive_path, .. } = st.current_location().clone() {
                    if !st.selected_archive_paths.is_empty() {
                        let sel: Vec<String> = st.selected_archive_paths.iter().cloned().collect();
                        let dest = archive_path
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| PathBuf::from("."));
                        st.transfers.enqueue(TransferSpec::Extract {
                            archive: archive_path,
                            options: ExtractOptions {
                                dest_dir: dest,
                                selected: Some(sel),
                                password: None,
                                conflict: ArchiveConflict::KeepBoth,
                                limits: Default::default(),
                            },
                        });
                        st.status = "Extracting selected archive items...".into();
                    }
                } else {
                    let srcs = st.selected_sources();
                    if !srcs.is_empty() {
                        st.status = format!("Copied {} item(s)", srcs.len());
                        st.clipboard = Some((ClipboardOp::Copy, srcs));
                    }
                }
            }
            CMD_CUT => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                if !srcs.is_empty() {
                    st.status = format!("Cut {} item(s)", srcs.len());
                    st.clipboard = Some((ClipboardOp::Cut, srcs));
                }
            }
            CMD_PASTE => {
                let mut st = self.shared.borrow_mut();
                if let (Some((op, srcs)), Some(dest)) = (st.clipboard.clone(), st.current_dir_opt())
                {
                    let spec = match op {
                        ClipboardOp::Copy => TransferSpec::Copy {
                            sources: srcs,
                            dest_dir: dest,
                            policy: ConflictPolicy::KeepBoth,
                        },
                        ClipboardOp::Cut => {
                            st.clipboard = None;
                            TransferSpec::Move {
                                sources: srcs,
                                dest_dir: dest,
                                policy: ConflictPolicy::KeepBoth,
                            }
                        }
                    };
                    st.transfers.enqueue(spec);
                    st.status = "Transfer started...".into();
                }
            }
            CMD_DUPLICATE => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                let mut ok = 0;
                for s in srcs {
                    if fs_ops::duplicate_entry(&s).is_ok() {
                        ok += 1;
                    }
                }
                st.reload();
                st.status = format!("Duplicated {ok} item(s)");
            }
            CMD_SELECT_ALL => {
                let mut st = self.shared.borrow_mut();
                st.selected.clear();
                st.selected_archive_paths.clear();
                let entries = st.entries.clone();
                for e in entries {
                    if e.is_archive_entry {
                        st.selected_archive_paths
                            .insert(e.path.to_string_lossy().into_owned());
                    } else {
                        st.selected.insert(e.path);
                    }
                }
                st.update_inspector();
            }
            CMD_UNDO => {
                let mut st = self.shared.borrow_mut();
                if let Some(action) = st.undo_stack.pop() {
                    match fs_ops::apply_undo(action) {
                        Ok(msg) => {
                            st.selected.clear();
                            st.reload();
                            st.status = msg;
                        }
                        Err(e) => st.status = e,
                    }
                } else {
                    st.status = "Nothing to undo".into();
                }
            }
            CMD_TRASH => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                let trash = st.trash_root.clone();
                let mut moved = 0;
                for s in srcs {
                    match fs_ops::trash_entry(&s, &trash) {
                        Ok((_, undo)) => {
                            st.push_undo(undo);
                            moved += 1;
                        }
                        Err(e) => st.status = e,
                    }
                }
                if moved > 0 {
                    st.selected.clear();
                    st.reload();
                    st.status = format!("Moved {moved} item(s) to Trash");
                }
            }
            CMD_RESTORE => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                let trash = st.trash_root.clone();
                let mut restored = 0;
                for s in srcs {
                    match fs_ops::restore_from_trash(&s, &trash) {
                        Ok(_) => restored += 1,
                        Err(e) => st.status = e,
                    }
                }
                if restored > 0 {
                    st.selected.clear();
                    st.reload();
                    st.status = format!("Restored {restored} item(s)");
                }
            }
            CMD_DELETE_PERMANENT => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                if !srcs.is_empty() {
                    st.dialog = Some(ActiveDialog::ConfirmPermanentDelete { targets: srcs });
                }
            }
            CMD_PROPERTIES => {
                let mut st = self.shared.borrow_mut();
                st.update_inspector();
                if let Some(meta) = st.inspector_meta.clone() {
                    st.dialog = Some(ActiveDialog::Properties { meta });
                }
            }
            CMD_STAR_TOGGLE => {
                let mut st = self.shared.borrow_mut();
                if let Some(sel) = st
                    .selected
                    .iter()
                    .next()
                    .cloned()
                    .or_else(|| st.current_dir_opt())
                {
                    let on = st.prefs.toggle_starred(sel);
                    st.persist_prefs();
                    st.status = if on {
                        "Added to Starred"
                    } else {
                        "Removed from Starred"
                    }
                    .into();
                }
            }
            CMD_COMPRESS_DIALOG => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                if !srcs.is_empty() {
                    let base = srcs[0]
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("archive")
                        .to_owned();
                    st.dialog = Some(ActiveDialog::Compress {
                        sources: srcs,
                        format: ArchiveFormat::Zip,
                        level: 6,
                        solid: false,
                        password: SecretString::default(),
                        show_password: false,
                        output_name: format!("{base}.zip"),
                        error: None,
                    });
                }
            }
            CMD_COMPRESS_ZIP | CMD_COMPRESS_TAR_GZ => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                if let (Some(dir), false) = (st.current_dir_opt(), srcs.is_empty()) {
                    let fmt = if cmd == CMD_COMPRESS_ZIP {
                        ArchiveFormat::Zip
                    } else {
                        ArchiveFormat::TarGz
                    };
                    let base = srcs[0]
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("archive");
                    let output_path = dir.join(format!("{base}{}", fmt.extension()));
                    st.transfers.enqueue(TransferSpec::Compress {
                        sources: srcs,
                        options: CompressOptions {
                            format: fmt,
                            output_path,
                            level: 6,
                            password: None,
                            solid: false,
                        },
                    });
                    st.status = format!("Compressing {}...", fmt.label());
                }
            }
            CMD_BROWSE_ARCHIVE => {
                let sel = self.shared.borrow().selected.iter().next().cloned();
                if let Some(p) = sel {
                    self.shared.borrow_mut().navigate_to(Location::Archive {
                        archive_path: p,
                        inner_path: String::new(),
                    });
                }
            }
            CMD_EXTRACT_HERE | CMD_EXTRACT_FOLDER | CMD_EXTRACT_SELECTED => {
                let mut st = self.shared.borrow_mut();
                let (arch, selected, dest_dir) = match st.current_location().clone() {
                    Location::Archive { archive_path, .. } => {
                        let parent = archive_path
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| PathBuf::from("."));
                        let sel = if cmd == CMD_EXTRACT_SELECTED
                            && !st.selected_archive_paths.is_empty()
                        {
                            Some(st.selected_archive_paths.iter().cloned().collect())
                        } else {
                            None
                        };
                        let dest = if cmd == CMD_EXTRACT_FOLDER {
                            let stem = archive_path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("extracted");
                            parent.join(stem)
                        } else {
                            parent
                        };
                        (Some(archive_path), sel, dest)
                    }
                    Location::Directory(dir) => {
                        let sel = st.selected.iter().next().cloned();
                        let dest = if let (CMD_EXTRACT_FOLDER, Some(ref a)) = (cmd, &sel) {
                            let stem = a
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("extracted");
                            dir.join(stem)
                        } else {
                            dir
                        };
                        (sel, None, dest)
                    }
                    _ => (None, None, PathBuf::new()),
                };
                if let Some(archive) = arch {
                    let listing = crate::archive::list_archive_entries(
                        &archive,
                        &st.caps,
                        None,
                        Default::default(),
                    );
                    let conflict_detail = listing.ok().and_then(|(_, entries)| {
                        entries.into_iter().find_map(|e| {
                            let top = e.path.split('/').next()?;
                            if top.is_empty() {
                                return None;
                            }
                            let existing_p = dest_dir.join(top);
                            let ex_meta = std::fs::symlink_metadata(&existing_p).ok()?;
                            Some(format!(
                                "'{top}' already exists ({} in destination vs {} in archive). Choose Keep Both, Replace, or Skip.",
                                format_size(ex_meta.len()),
                                format_size(e.size_bytes)
                            ))
                        })
                    });
                    if let Some(detail) = conflict_detail {
                        st.dialog = Some(ActiveDialog::ExtractConflict {
                            archive,
                            dest_dir,
                            selected,
                            detail,
                        });
                        st.status = "Extraction conflict detected".into();
                    } else {
                        st.transfers.enqueue(TransferSpec::Extract {
                            archive,
                            options: ExtractOptions {
                                dest_dir,
                                selected,
                                password: None,
                                conflict: ArchiveConflict::KeepBoth,
                                limits: Default::default(),
                            },
                        });
                        st.status = "Extracting archive...".into();
                    }
                }
            }
            CMD_MOUNT_IMAGE => {
                let sel = self.shared.borrow().selected.iter().next().cloned();
                if let Some(img) = sel {
                    self.handle_mount_image(&img);
                }
            }
            CMD_EJECT_VOLUME => {
                let mut st = self.shared.borrow_mut();
                let vol = st.context_menu.take().and_then(|m| m.target_volume);
                if let Some(v) = vol {
                    st.dialog = Some(ActiveDialog::ConfirmUnmount { volume: v });
                }
            }
            CMD_TOGGLE_VIEW => {
                let mut st = self.shared.borrow_mut();
                st.view_mode = if st.view_mode == ViewMode::List {
                    ViewMode::Grid
                } else {
                    ViewMode::List
                };
                st.persist_prefs();
            }
            CMD_TOGGLE_HIDDEN => {
                let mut st = self.shared.borrow_mut();
                st.show_hidden = !st.show_hidden;
                st.persist_prefs();
                st.reload();
            }
            CMD_SORT_CYCLE => {
                let mut st = self.shared.borrow_mut();
                st.sort_key = st.sort_key.next();
                st.persist_prefs();
                st.reload();
            }
            CMD_SORT_ORDER => {
                let mut st = self.shared.borrow_mut();
                st.sort_order = if st.sort_order == SortOrder::Asc {
                    SortOrder::Desc
                } else {
                    SortOrder::Asc
                };
                st.persist_prefs();
                st.reload();
            }
            CMD_GROUP_TOGGLE => {
                let mut st = self.shared.borrow_mut();
                st.group_by = if st.group_by == GroupBy::None {
                    GroupBy::Kind
                } else {
                    GroupBy::None
                };
                st.persist_prefs();
                st.reload();
            }
            CMD_TOGGLE_SPLIT => {
                let mut st = self.shared.borrow_mut();
                st.split_enabled = !st.split_enabled;
                if let Some(d) = st.current_dir_opt() {
                    st.secondary_dir = d;
                }
                st.reload();
            }
            CMD_TOGGLE_INSPECTOR => {
                let mut st = self.shared.borrow_mut();
                st.show_inspector = !st.show_inspector;
                st.persist_prefs();
                st.update_inspector();
            }
            CMD_TOGGLE_TRANSFERS => {
                let mut st = self.shared.borrow_mut();
                st.dialog = match st.dialog {
                    Some(ActiveDialog::Transfers) => None,
                    _ => Some(ActiveDialog::Transfers),
                };
            }
            CMD_TOGGLE_RECURSIVE => {
                let mut st = self.shared.borrow_mut();
                st.search.recursive = !st.search.recursive;
                st.status = format!(
                    "Recursive search: {}",
                    if st.search.recursive { "On" } else { "Off" }
                );
            }
            CMD_MOVE_OTHER_PANE => {
                let mut st = self.shared.borrow_mut();
                if st.split_enabled {
                    let srcs = st.selected_sources();
                    let dest = st.secondary_dir.clone();
                    st.transfers.enqueue(TransferSpec::Move {
                        sources: srcs,
                        dest_dir: dest,
                        policy: ConflictPolicy::KeepBoth,
                    });
                }
            }
            CMD_SEARCH_FOCUS => {
                if let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) {
                    if let Some(win) = ctx.window_mut(wid) {
                        win.tree.set_focus(nodes.search);
                    }
                }
            }
            CMD_LOCATION_FOCUS => {
                self.shared.borrow_mut().location_input_mode = true;
            }
            CMD_LOCATION_CANCEL => {
                self.shared.borrow_mut().location_input_mode = false;
            }
            CMD_DIALOG_TOGGLE_PW => {
                let mut st = self.shared.borrow_mut();
                if let Some(
                    ActiveDialog::Password { show_password, .. }
                    | ActiveDialog::Compress { show_password, .. },
                ) = st.dialog.as_mut()
                {
                    *show_password = !*show_password;
                }
            }
            CMD_DIALOG_CYCLE_FORMAT => {
                let mut st = self.shared.borrow_mut();
                if let Some(ActiveDialog::Compress {
                    format,
                    output_name,
                    sources,
                    password,
                    ..
                }) = st.dialog.as_mut()
                {
                    let list = ArchiveFormat::creatable_formats();
                    let pos = list.iter().position(|f| f == format).unwrap_or(0);
                    *format = list[(pos + 1) % list.len()];
                    let base = sources
                        .first()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("archive");
                    *output_name = format!("{base}{}", format.extension());
                    password.clear();
                    self.last_dialog_tag = 0; // refresh input widget text cleanly
                }
            }
            CMD_DIALOG_LEVEL_DOWN => {
                let mut st = self.shared.borrow_mut();
                if let Some(ActiveDialog::Compress { level, .. }) = st.dialog.as_mut() {
                    *level = level.saturating_sub(1);
                }
            }
            CMD_DIALOG_LEVEL_UP => {
                let mut st = self.shared.borrow_mut();
                if let Some(ActiveDialog::Compress { level, .. }) = st.dialog.as_mut() {
                    *level = (*level + 1).min(9);
                }
            }
            CMD_DIALOG_TOGGLE_SOLID => {
                let mut st = self.shared.borrow_mut();
                if let Some(ActiveDialog::Compress { solid, .. }) = st.dialog.as_mut() {
                    *solid = !*solid;
                }
            }
            CMD_REFRESH => {
                let mut st = self.shared.borrow_mut();
                st.refresh_sidebar();
                st.reload();
            }
            CMD_DISMISS_OVERLAY | CMD_DIALOG_CANCEL => {
                let mut st = self.shared.borrow_mut();
                st.context_menu = None;
                st.dialog = None;
            }
            CMD_DIALOG_CONFIRM => {
                let dlg = self.shared.borrow_mut().dialog.take();
                match dlg {
                    Some(ActiveDialog::ConfirmPermanentDelete { targets }) => {
                        let mut st = self.shared.borrow_mut();
                        let mut removed = 0;
                        for t in targets {
                            match fs_ops::remove_entry_permanent(&t) {
                                Ok(()) => removed += 1,
                                Err(e) => st.status = e,
                            }
                        }
                        st.selected.clear();
                        st.reload();
                        st.status = format!("Permanently deleted {removed} item(s)");
                    }
                    Some(ActiveDialog::Compress {
                        sources,
                        format,
                        level,
                        solid,
                        mut password,
                        output_name,
                        ..
                    }) => {
                        let mut st = self.shared.borrow_mut();
                        let fcap = st.caps.for_format(format);
                        if !fcap.can_create {
                            password.clear();
                            st.status = format!("{} creation unavailable", format.label());
                        } else if let Err(err) = fs_ops::validate_entry_name(&output_name) {
                            st.dialog = Some(ActiveDialog::Compress {
                                sources,
                                format,
                                level,
                                solid,
                                password,
                                show_password: false,
                                output_name,
                                error: Some(err),
                            });
                        } else if let Some(dir) = st.current_dir_opt() {
                            let pw = if fcap.supports_password_write && !password.is_empty() {
                                let owned = password.as_str().to_owned();
                                password.clear();
                                Some(SecretString::new(owned))
                            } else {
                                password.clear();
                                None
                            };
                            st.transfers.enqueue(TransferSpec::Compress {
                                sources,
                                options: CompressOptions {
                                    format,
                                    output_path: dir.join(output_name.trim()),
                                    level,
                                    password: pw,
                                    solid,
                                },
                            });
                            st.status = format!("Compressing {}...", format.label());
                        }
                    }
                    Some(ActiveDialog::ConfirmUnmount { volume }) => {
                        let mut st = self.shared.borrow_mut();
                        let cur = st.current_dir_opt();
                        let managed = st.managed_mounts.clone();
                        st.transfers.enqueue(TransferSpec::UnmountVolume {
                            volume,
                            active_dir: cur,
                            existing_managed: managed,
                        });
                    }
                    Some(ActiveDialog::NewFolder { name, .. }) => {
                        let mut st = self.shared.borrow_mut();
                        if let Some(dir) = st.current_dir_opt() {
                            match fs_ops::validate_new_entry_name(&dir, &name) {
                                Ok(valid) => match fs_ops::create_folder(&dir, &valid) {
                                    Ok((created, undo)) => {
                                        st.push_undo(undo);
                                        st.selected.clear();
                                        st.selected.insert(created);
                                        st.reload();
                                        st.status = format!("Created folder '{valid}'");
                                    }
                                    Err(e) => {
                                        st.dialog = Some(ActiveDialog::NewFolder {
                                            name,
                                            error: Some(e),
                                        });
                                    }
                                },
                                Err(e) => {
                                    st.dialog = Some(ActiveDialog::NewFolder {
                                        name,
                                        error: Some(e),
                                    });
                                }
                            }
                        }
                    }
                    Some(ActiveDialog::NewFile { name, .. }) => {
                        let mut st = self.shared.borrow_mut();
                        if let Some(dir) = st.current_dir_opt() {
                            match fs_ops::validate_new_entry_name(&dir, &name) {
                                Ok(valid) => match fs_ops::create_file(&dir, &valid) {
                                    Ok((created, undo)) => {
                                        st.push_undo(undo);
                                        st.selected.clear();
                                        st.selected.insert(created);
                                        st.reload();
                                        st.status = format!("Created file '{valid}'");
                                    }
                                    Err(e) => {
                                        st.dialog = Some(ActiveDialog::NewFile {
                                            name,
                                            error: Some(e),
                                        });
                                    }
                                },
                                Err(e) => {
                                    st.dialog = Some(ActiveDialog::NewFile {
                                        name,
                                        error: Some(e),
                                    });
                                }
                            }
                        }
                    }
                    Some(ActiveDialog::Password {
                        archive,
                        dest_dir,
                        selected,
                        mut password,
                        ..
                    }) => {
                        if password.is_empty() {
                            self.shared.borrow_mut().dialog = Some(ActiveDialog::Password {
                                archive,
                                dest_dir,
                                selected,
                                password,
                                show_password: false,
                                error: Some("Password cannot be empty".into()),
                            });
                        } else {
                            let pw = SecretString::new(password.as_str().to_owned());
                            password.clear();
                            self.shared
                                .borrow_mut()
                                .transfers
                                .enqueue(TransferSpec::Extract {
                                    archive,
                                    options: ExtractOptions {
                                        dest_dir,
                                        selected,
                                        password: Some(pw),
                                        conflict: ArchiveConflict::KeepBoth,
                                        limits: Default::default(),
                                    },
                                });
                        }
                    }
                    Some(ActiveDialog::ExtractConflict {
                        archive,
                        dest_dir,
                        selected,
                        ..
                    }) => {
                        self.enqueue_extract_with_conflict(
                            archive,
                            dest_dir,
                            selected,
                            ArchiveConflict::KeepBoth,
                        );
                    }
                    Some(ActiveDialog::Rename { target, name, .. }) => {
                        let mut st = self.shared.borrow_mut();
                        match fs_ops::validate_rename_target(&target, &name) {
                            Ok(valid) => match fs_ops::rename_entry(&target, &valid) {
                                Ok((new_p, undo)) => {
                                    st.push_undo(undo);
                                    st.selected.clear();
                                    st.selected.insert(new_p);
                                    st.reload();
                                    st.status = format!("Renamed to '{valid}'");
                                }
                                Err(e) => {
                                    st.dialog = Some(ActiveDialog::Rename {
                                        target,
                                        name,
                                        error: Some(e),
                                    });
                                }
                            },
                            Err(e) => {
                                st.dialog = Some(ActiveDialog::Rename {
                                    target,
                                    name,
                                    error: Some(e),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            CMD_DIALOG_ALT => {
                let dlg = self.shared.borrow_mut().dialog.take();
                if let Some(ActiveDialog::ExtractConflict {
                    archive,
                    dest_dir,
                    selected,
                    ..
                }) = dlg
                {
                    self.enqueue_extract_with_conflict(
                        archive,
                        dest_dir,
                        selected,
                        ArchiveConflict::Skip,
                    );
                }
            }
            CMD_DIALOG_REPLACE => {
                let dlg = self.shared.borrow_mut().dialog.take();
                if let Some(ActiveDialog::ExtractConflict {
                    archive,
                    dest_dir,
                    selected,
                    ..
                }) = dlg
                {
                    self.enqueue_extract_with_conflict(
                        archive,
                        dest_dir,
                        selected,
                        ArchiveConflict::Replace,
                    );
                }
            }
            _ => handled = false,
        }
        if handled {
            self.sync_ui(ctx);
        }
        handled
    }
}
