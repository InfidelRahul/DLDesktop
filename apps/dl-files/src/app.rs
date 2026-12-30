// SPDX-License-Identifier: MIT OR Apache-2.0
//! `FilesRuntimeApp`: connects `FilesState`, `TransferManager`, async search,
//! Open Terminal Here, archive management, ISO/IMG mounting, and Horizon
//! Luminous Glass DLKit chrome inside `AppRuntime`.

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

use crate::archive::{
    ArchiveFormat, CompressOptions, ConflictPolicy as ArchiveConflict, ExtractOptions,
};
use crate::fs_ops::{self, ConflictPolicy};
use crate::model::{ClipboardOp, EntryKind, GroupBy, Location, SortOrder, ViewMode};
use crate::state::*;
use crate::tasks::TransferSpec;
use crate::terminal::open_terminal_here;
use crate::views::{
    FilesInspectorComponent, FilesOverlayComponent, FilesSidebarComponent, FilesWorkspaceComponent,
};

struct UiNodes {
    tabs: NodeId,
    breadcrumb: NodeId,
    search: NodeId,
    sidebar: NodeId,
    workspace: NodeId,
    inspector: NodeId,
    overlay: NodeId,
    status: NodeId,
    transfer_btn_label: NodeId,
}

pub struct FilesRuntimeApp {
    pub shared: Rc<RefCell<FilesState>>,
    window_id: Option<WindowId>,
    nodes: Option<UiNodes>,
}

impl FilesRuntimeApp {
    pub fn new(start_dir: PathBuf) -> Self {
        Self {
            shared: Rc::new(RefCell::new(FilesState::default_start(start_dir))),
            window_id: None,
            nodes: None,
        }
    }

    #[cfg(test)]
    pub fn with_state(state: FilesState) -> Self {
        Self {
            shared: Rc::new(RefCell::new(state)),
            window_id: None,
            nodes: None,
        }
    }

    pub fn sync_ui(&mut self, ctx: &mut AppContext) {
        let (Some(wid), Some(nodes)) = (self.window_id, &self.nodes) else {
            return;
        };
        let (title, tab_labels, active_tab, crumbs, status, show_insp, has_overlay, jobs_s) = {
            let st = self.shared.borrow();
            let title = format!("{} — DL Files", st.current_location().display_title());
            let labels: Vec<String> = st.tabs.iter().map(|t| t.location.display_title()).collect();
            let active = st.active_tab.min(st.tabs.len().saturating_sub(1));
            let crumbs = st.current_location().breadcrumbs();
            let active_n = st.transfers.active_count();
            let jobs_s = if active_n > 0 {
                format!("Transfers ({active_n})")
            } else {
                "Transfers".into()
            };
            (
                title,
                labels,
                active,
                crumbs,
                st.status.clone(),
                st.show_inspector,
                st.context_menu.is_some() || st.dialog.is_some(),
                jobs_s,
            )
        };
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
                DirtyFlags::PAINT,
                |l| {
                    l.text = jobs_s;
                },
            );
            win.tree.set_visible(nodes.inspector, show_insp);
            win.tree.set_visible(nodes.overlay, has_overlay);
            win.tree
                .mark_dirty(nodes.sidebar, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            win.tree
                .mark_dirty(nodes.workspace, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.tree
                .mark_dirty(nodes.inspector, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.tree
                .mark_dirty(nodes.overlay, DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            win.mark_dirty();
        }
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
}

impl Application for FilesRuntimeApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        for (id, title, cat, sc) in [
            (CMD_BACK, "Back", "Go", None),
            (CMD_FORWARD, "Forward", "Go", None),
            (CMD_PARENT, "Parent Folder", "Go", None),
            (CMD_OPEN, "Open", "File", None),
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
                "New Folder",
                "File",
                Some(Shortcut::ctrl(keycode::KEY_N, "N")),
            ),
            (CMD_NEW_FILE, "New File", "File", None),
            (CMD_RENAME, "Rename", "File", None),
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
                    .push(MenuNode::action(CMD_TOGGLE_INSPECTOR))
                    .push(MenuNode::action(CMD_TOGGLE_TRANSFERS))
                    .push(MenuNode::action(CMD_REFRESH)),
            );

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.files".into(),
            title: "DL Files".into(),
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

        if let Some(win) = ctx.window_mut(wid) {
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
                        ),
                );
            self.nodes = Some(UiNodes {
                tabs: win.tree.find_by_key("tabs").unwrap(),
                breadcrumb: win.tree.find_by_key("breadcrumb").unwrap(),
                search: win.tree.find_by_key("search").unwrap(),
                sidebar: win.tree.find_by_key("sidebar").unwrap(),
                workspace: win.tree.find_by_key("workspace").unwrap(),
                inspector: win.tree.find_by_key("inspector").unwrap(),
                overlay: win.tree.find_by_key("overlay").unwrap(),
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
                st.managed_mounts.push(crate::mounts::ManagedMount {
                    image_path: vol.backing_image.clone().unwrap_or_default(),
                    loop_device: vol.device.clone(),
                    mount_point: vol.mount_point.clone(),
                });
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
                                    password: String::new(),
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

        // 3. Touch long-press context menu trigger (~500ms).
        {
            let mut st = self.shared.borrow_mut();
            if let Some((idx, pos)) = st.long_press_target {
                st.long_press_ms += dt_ms;
                if st.long_press_ms >= 500.0 {
                    st.long_press_target = None;
                    st.long_press_ms = 0.0;
                    let path = st.entries.get(idx).map(|e| e.path.clone());
                    st.context_menu = Some(ContextMenuState {
                        pos,
                        items: vec![
                            (CMD_OPEN.into(), "Open".into()),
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

        if changed {
            self.sync_ui(ctx);
        }
        changed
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
            CMD_OPEN => self.handle_open_selection(ctx),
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
                    match fs_ops::create_folder(&dir, "") {
                        Ok((created, undo)) => {
                            st.push_undo(undo);
                            st.selected.clear();
                            st.selected.insert(created);
                            st.reload();
                            st.status = "Created new folder".into();
                        }
                        Err(e) => st.status = e,
                    }
                }
            }
            CMD_NEW_FILE => {
                let mut st = self.shared.borrow_mut();
                if let Some(dir) = st.current_dir_opt() {
                    match fs_ops::create_file(&dir, "") {
                        Ok((created, undo)) => {
                            st.push_undo(undo);
                            st.selected.clear();
                            st.selected.insert(created);
                            st.reload();
                            st.status = "Created new file".into();
                        }
                        Err(e) => st.status = e,
                    }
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
                    st.dialog = Some(ActiveDialog::Rename { target, name });
                }
            }
            CMD_COPY => {
                let mut st = self.shared.borrow_mut();
                let srcs = st.selected_sources();
                if !srcs.is_empty() {
                    st.status = format!("Copied {} item(s)", srcs.len());
                    st.clipboard = Some((ClipboardOp::Copy, srcs));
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
                        password: String::new(),
                        output_name: format!("{base}.zip"),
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
                    let conflict_name = crate::archive::list_archive_entries(
                        &archive,
                        &st.caps,
                        None,
                        Default::default(),
                    )
                    .ok()
                    .and_then(|(_, entries)| {
                        entries.into_iter().find_map(|e| {
                            let top = e.path.split('/').next()?;
                            (!top.is_empty() && dest_dir.join(top).exists()).then(|| top.to_owned())
                        })
                    });
                    if let Some(existing) = conflict_name {
                        st.dialog = Some(ActiveDialog::ExtractConflict {
                            archive,
                            dest_dir,
                            selected,
                            detail: format!("'{existing}' already exists in destination. Keep both copies or skip existing?"),
                        });
                        st.status = format!("Conflict detected: {existing}");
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
                        password,
                        output_name,
                    }) => {
                        let mut st = self.shared.borrow_mut();
                        if st.caps.for_format(format).can_create {
                            if let Some(dir) = st.current_dir_opt() {
                                st.transfers.enqueue(TransferSpec::Compress {
                                    sources,
                                    options: CompressOptions {
                                        format,
                                        output_path: dir.join(output_name),
                                        level,
                                        password: (!password.is_empty()).then_some(password),
                                        solid,
                                    },
                                });
                                st.status = format!("Compressing {}...", format.label());
                            }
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
                    Some(ActiveDialog::NewFolder { name }) => {
                        let mut st = self.shared.borrow_mut();
                        if let Some(dir) = st.current_dir_opt() {
                            match fs_ops::create_folder(&dir, &name) {
                                Ok((created, undo)) => {
                                    st.push_undo(undo);
                                    st.selected.clear();
                                    st.selected.insert(created);
                                    st.reload();
                                }
                                Err(e) => st.status = e,
                            }
                        }
                    }
                    Some(ActiveDialog::NewFile { name }) => {
                        let mut st = self.shared.borrow_mut();
                        if let Some(dir) = st.current_dir_opt() {
                            match fs_ops::create_file(&dir, &name) {
                                Ok((created, undo)) => {
                                    st.push_undo(undo);
                                    st.selected.clear();
                                    st.selected.insert(created);
                                    st.reload();
                                }
                                Err(e) => st.status = e,
                            }
                        }
                    }
                    Some(ActiveDialog::Password {
                        archive,
                        dest_dir,
                        selected,
                        password,
                    }) => {
                        self.shared
                            .borrow_mut()
                            .transfers
                            .enqueue(TransferSpec::Extract {
                                archive,
                                options: ExtractOptions {
                                    dest_dir,
                                    selected,
                                    password: (!password.is_empty()).then_some(password),
                                    conflict: ArchiveConflict::KeepBoth,
                                    limits: Default::default(),
                                },
                            });
                    }
                    Some(ActiveDialog::ExtractConflict {
                        archive,
                        dest_dir,
                        selected,
                        ..
                    }) => {
                        self.shared
                            .borrow_mut()
                            .transfers
                            .enqueue(TransferSpec::Extract {
                                archive,
                                options: ExtractOptions {
                                    dest_dir,
                                    selected,
                                    password: None,
                                    conflict: ArchiveConflict::KeepBoth,
                                    limits: Default::default(),
                                },
                            });
                    }
                    Some(ActiveDialog::Rename { target, name }) => {
                        let mut st = self.shared.borrow_mut();
                        match fs_ops::rename_entry(&target, &name) {
                            Ok((new_p, undo)) => {
                                st.push_undo(undo);
                                st.selected.clear();
                                st.selected.insert(new_p);
                                st.reload();
                            }
                            Err(e) => st.status = e,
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
                    self.shared
                        .borrow_mut()
                        .transfers
                        .enqueue(TransferSpec::Extract {
                            archive,
                            options: ExtractOptions {
                                dest_dir,
                                selected,
                                password: None,
                                conflict: ArchiveConflict::Skip,
                                limits: Default::default(),
                            },
                        });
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
