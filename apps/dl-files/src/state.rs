// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared UI state, navigation history, command IDs, overlay models, and
//! sidebar/context-menu definitions for `dl-files`.

use crate::fs_ops::ConflictPolicy;
use crate::tasks::TransferSpec;
use dl_kit::sdk::geometry::Rect;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use dl_kit::sdk::geometry::Point;

use crate::archive::{ArchiveEntry, ArchiveFormat, ArchiveInfo, BackendCapabilities};
use crate::fs_ops::UndoAction;
use crate::model::{
    ClipboardOp, DirEntryItem, FileMetadata, GroupBy, Location, SecretString, SortKey, SortOrder,
    ViewMode,
};
use crate::mounts::{ManagedMount, MountedVolume};
use crate::prefs::{default_prefs_path, FilesPrefs};
use crate::tasks::{SearchCoordinator, TransferManager};
use crate::thumbs::{ThumbCapabilities, ThumbnailManager};

pub const CMD_BACK: &str = "files.back";
pub const CMD_FORWARD: &str = "files.forward";
pub const CMD_PARENT: &str = "files.parent";
pub const CMD_OPEN: &str = "files.open";
pub const CMD_OPEN_EDIT: &str = "files.open_edit";
pub const CMD_OPEN_TERMINAL: &str = "files.open_terminal";
pub const CMD_OPEN_TERMINAL_SIDEBAR: &str = "files.open_terminal_sidebar";
pub const CMD_NEW_TAB: &str = "files.new_tab";
pub const CMD_NEW_FOLDER: &str = "files.new_folder";
pub const CMD_NEW_FILE: &str = "files.new_file";
pub const CMD_RENAME: &str = "files.rename";
pub const CMD_COPY: &str = "files.copy";
pub const CMD_CUT: &str = "files.cut";
pub const CMD_PASTE: &str = "files.paste";
pub const CMD_DUPLICATE: &str = "files.duplicate";
pub const CMD_SELECT_ALL: &str = "files.select_all";
pub const CMD_UNDO: &str = "files.undo";
pub const CMD_TRASH: &str = "files.trash";
pub const CMD_RESTORE: &str = "files.restore";
pub const CMD_DELETE_PERMANENT: &str = "files.delete_permanent";
pub const CMD_PROPERTIES: &str = "files.properties";
pub const CMD_STAR_TOGGLE: &str = "files.star_toggle";
pub const CMD_COMPRESS_DIALOG: &str = "files.compress_dialog";
pub const CMD_COMPRESS_TAR_GZ: &str = "files.archive";
pub const CMD_COMPRESS_ZIP: &str = "files.archive_zip";
pub const CMD_EXTRACT_HERE: &str = "files.extract";
pub const CMD_EXTRACT_FOLDER: &str = "files.extract_folder";
pub const CMD_EXTRACT_SELECTED: &str = "files.extract_selected";
pub const CMD_BROWSE_ARCHIVE: &str = "files.browse_archive";
pub const CMD_MOUNT_IMAGE: &str = "files.mount_image";
pub const CMD_EJECT_VOLUME: &str = "files.eject_volume";
pub const CMD_TOGGLE_VIEW: &str = "files.toggle_view";
pub const CMD_TOGGLE_HIDDEN: &str = "files.toggle_hidden";
pub const CMD_SORT_CYCLE: &str = "files.sort_cycle";
pub const CMD_SORT_ORDER: &str = "files.sort_order";
pub const CMD_GROUP_TOGGLE: &str = "files.group_toggle";
pub const CMD_TOGGLE_SPLIT: &str = "files.toggle_split";
pub const CMD_TOGGLE_INSPECTOR: &str = "files.toggle_inspector";
pub const CMD_TOGGLE_TRANSFERS: &str = "files.toggle_transfers";
pub const CMD_TOGGLE_RECURSIVE: &str = "files.toggle_recursive";
pub const CMD_LOCATION_FOCUS: &str = "files.location_focus";
pub const CMD_SEARCH_FOCUS: &str = "files.search_focus";
pub const CMD_MOVE_OTHER_PANE: &str = "files.move_other_pane";
pub const CMD_REFRESH: &str = "files.refresh";
pub const CMD_DISMISS_OVERLAY: &str = "files.dismiss_overlay";
pub const CMD_DIALOG_CONFIRM: &str = "files.dialog_confirm";
pub const CMD_DIALOG_CANCEL: &str = "files.dialog_cancel";
pub const CMD_DIALOG_ALT: &str = "files.dialog_alt";
pub const CMD_DIALOG_REPLACE: &str = "files.dialog_replace";
pub const CMD_DIALOG_CYCLE_FORMAT: &str = "files.dialog_cycle_format";
pub const CMD_DIALOG_LEVEL_DOWN: &str = "files.dialog_level_down";
pub const CMD_DIALOG_LEVEL_UP: &str = "files.dialog_level_up";
pub const CMD_DIALOG_TOGGLE_SOLID: &str = "files.dialog_toggle_solid";
pub const CMD_DIALOG_TOGGLE_PW: &str = "files.dialog_toggle_pw";
pub const CMD_PREVIEW: &str = "files.preview";
pub const CMD_LOCATION_CANCEL: &str = "files.location_cancel";
pub const CMD_SPLIT_PARENT: &str = "files.split_parent";

#[derive(Clone, Debug)]
pub struct SidebarItem {
    pub section: &'static str,
    pub label: String,
    pub location: Location,
    pub volume: Option<MountedVolume>,
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub pos: Point,
    pub items: Vec<(String, String)>, // (command_id, label)
    pub target_path: Option<PathBuf>,
    pub target_volume: Option<MountedVolume>,
}

#[derive(Clone, Debug)]
pub enum ActiveDialog {
    NewFolder {
        name: String,
        error: Option<String>,
    },
    NewFile {
        name: String,
        error: Option<String>,
    },
    Rename {
        target: PathBuf,
        name: String,
        error: Option<String>,
    },
    ConfirmPermanentDelete {
        targets: Vec<PathBuf>,
    },
    Properties {
        meta: FileMetadata,
    },
    Preview {
        meta: FileMetadata,
        text_body: Option<String>,
        rich_meta: Option<String>,
    },
    Compress {
        sources: Vec<PathBuf>,
        format: ArchiveFormat,
        level: u8,
        solid: bool,
        password: SecretString,
        show_password: bool,
        output_name: String,
        error: Option<String>,
    },
    Password {
        archive: PathBuf,
        dest_dir: PathBuf,
        selected: Option<Vec<String>>,
        password: SecretString,
        show_password: bool,
        error: Option<String>,
    },
    ExtractConflict {
        archive: PathBuf,
        dest_dir: PathBuf,
        selected: Option<Vec<String>>,
        detail: String,
    },
    ConfirmUnmount {
        volume: MountedVolume,
    },
    Transfers,
    ErrorNotice {
        title: String,
        message: String,
    },
}

pub struct TabState {
    pub location: Location,
    pub back: Vec<Location>,
    pub forward: Vec<Location>,
}

impl TabState {
    pub fn new(location: Location) -> Self {
        Self {
            location,
            back: Vec::new(),
            forward: Vec::new(),
        }
    }

    pub fn navigate(&mut self, next: Location) {
        if self.location != next {
            self.back.push(self.location.clone());
            if self.back.len() > 64 {
                self.back.remove(0);
            }
            self.forward.clear();
            self.location = next;
        }
    }

    pub fn go_back(&mut self) -> bool {
        if let Some(prev) = self.back.pop() {
            self.forward.push(self.location.clone());
            self.location = prev;
            true
        } else {
            false
        }
    }

    pub fn go_forward(&mut self) -> bool {
        if let Some(next) = self.forward.pop() {
            self.back.push(self.location.clone());
            self.location = next;
            true
        } else {
            false
        }
    }
}

pub struct FilesState {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub entries: Vec<DirEntryItem>,
    pub archive_cache: Option<(PathBuf, ArchiveInfo, Vec<ArchiveEntry>)>,
    pub selected: BTreeSet<PathBuf>,
    pub selected_archive_paths: BTreeSet<String>,
    pub anchor_idx: Option<usize>,
    pub focus_idx: usize,
    pub scroll_px: i32,
    pub view_mode: ViewMode,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_order: SortOrder,
    pub group_by: GroupBy,
    pub sidebar_width: u32,
    pub show_inspector: bool,
    pub split_enabled: bool,
    pub secondary_dir: PathBuf,
    pub secondary_entries: Vec<DirEntryItem>,
    pub search_query: String,
    pub search_pending_ms: f32,
    pub search_active_results: Option<Vec<DirEntryItem>>,
    pub search: SearchCoordinator,
    pub location_input_mode: bool,
    pub location_input_text: String,
    pub clipboard: Option<(ClipboardOp, Vec<PathBuf>)>,
    pub undo_stack: Vec<UndoAction>,
    pub trash_root: PathBuf,
    pub prefs: FilesPrefs,
    pub prefs_path: PathBuf,
    pub caps: BackendCapabilities,
    pub thumbs: ThumbnailManager,
    pub managed_mounts: Vec<ManagedMount>,
    pub volumes: Vec<MountedVolume>,
    pub sidebar_items: Vec<SidebarItem>,
    pub inspector_meta: Option<FileMetadata>,
    pub context_menu: Option<ContextMenuState>,
    pub dialog: Option<ActiveDialog>,
    pub transfers: TransferManager,
    pub error_state: Option<String>,
    pub status: String,
    pub dragging_sidebar_resize: bool,
    /// Shared DL Touch recognizer replacing ad-hoc hardcoded long-press timing.
    pub gesture_arbiter: dl_kit::sdk::touch::GestureArbiter,
    pub gesture_clock_ms: u32,
    pub long_press_target: Option<(usize, Point)>,
    pub scroll_momentum: dl_kit::sdk::touch::ScrollMomentum,
    pub touch_scrolling: bool,
    pub touch_last_y: i32,
    pub touch_last_vy: f32,
    pub touch_tap_idx: Option<usize>,
    pub touch_selection_mode: bool,
    pub active_drag: Option<dl_kit::sdk::touch::DragDropSession>,
    pub pending_outgoing_drag: Option<dl_kit::sdk::app::OutgoingDragRequest>,
    pub drop_target_path: Option<PathBuf>,
    pub drop_target_secondary: bool,
    pub last_workspace_rect: Rect,
    pub secondary_selected: Option<PathBuf>,
    pub pending_command: Option<String>,
}

impl FilesState {
    pub fn new(start_dir: PathBuf, prefs_path: PathBuf, trash_root: PathBuf) -> Self {
        let prefs = FilesPrefs::load(&prefs_path);
        let caps = BackendCapabilities::detect();
        let thumbs = ThumbnailManager::new(ThumbCapabilities::detect());
        let transfers = TransferManager::new(caps.clone());
        let mut st = Self {
            tabs: vec![TabState::new(Location::Directory(start_dir.clone()))],
            active_tab: 0,
            entries: Vec::new(),
            archive_cache: None,
            selected: BTreeSet::new(),
            selected_archive_paths: BTreeSet::new(),
            anchor_idx: None,
            focus_idx: 0,
            scroll_px: 0,
            view_mode: prefs.view_mode,
            show_hidden: prefs.show_hidden,
            sort_key: prefs.sort_key,
            sort_order: prefs.sort_order,
            group_by: prefs.group_by,
            sidebar_width: prefs.sidebar_width,
            show_inspector: prefs.show_inspector,
            split_enabled: false,
            secondary_dir: start_dir,
            secondary_entries: Vec::new(),
            search_query: String::new(),
            search_pending_ms: 0.0,
            search_active_results: None,
            search: SearchCoordinator::default(),
            location_input_mode: false,
            location_input_text: String::new(),
            clipboard: None,
            undo_stack: Vec::new(),
            trash_root,
            prefs,
            prefs_path,
            caps,
            thumbs,
            managed_mounts: Vec::new(),
            volumes: Vec::new(),
            sidebar_items: Vec::new(),
            inspector_meta: None,
            context_menu: None,
            dialog: None,
            transfers,
            error_state: None,
            status: "Ready".into(),
            dragging_sidebar_resize: false,
            gesture_arbiter: dl_kit::sdk::touch::GestureArbiter::default(),
            gesture_clock_ms: 0,
            long_press_target: None,
            scroll_momentum: dl_kit::sdk::touch::ScrollMomentum::default(),
            touch_scrolling: false,
            touch_last_y: 0,
            touch_last_vy: 0.0,
            touch_tap_idx: None,
            touch_selection_mode: false,
            active_drag: None,
            pending_outgoing_drag: None,
            drop_target_path: None,
            drop_target_secondary: false,
            last_workspace_rect: Rect::new(0, 0, 800, 480),
            secondary_selected: None,
            pending_command: None,
        };
        st.refresh_sidebar();
        st.reload();
        st
    }

    pub fn default_start(start_dir: PathBuf) -> Self {
        Self::new(
            start_dir,
            default_prefs_path(),
            crate::fs_ops::default_trash_root(),
        )
    }

    pub fn current_tab(&self) -> &TabState {
        &self.tabs[self.active_tab.min(self.tabs.len() - 1)]
    }

    pub fn current_tab_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }

    pub fn current_location(&self) -> &Location {
        &self.current_tab().location
    }

    pub fn current_dir_opt(&self) -> Option<PathBuf> {
        match self.current_location() {
            Location::Directory(p) => Some(p.clone()),
            _ => None,
        }
    }

    pub fn refresh_sidebar(&mut self) {
        let home = crate::model::home_dir();
        self.volumes = crate::mounts::list_mounted_volumes(&self.managed_mounts);
        let mut items = vec![
            SidebarItem {
                section: "Places",
                label: "Home".into(),
                location: Location::Directory(home.clone()),
                volume: None,
            },
            SidebarItem {
                section: "Places",
                label: "Recent".into(),
                location: Location::Recent,
                volume: None,
            },
            SidebarItem {
                section: "Places",
                label: "Starred".into(),
                location: Location::Starred,
                volume: None,
            },
        ];
        for name in [
            "Documents",
            "Downloads",
            "Pictures",
            "Music",
            "Videos",
            "Desktop",
        ] {
            items.push(SidebarItem {
                section: "Folders",
                label: name.into(),
                location: Location::Directory(crate::model::xdg_user_dir(name)),
                volume: None,
            });
        }
        items.push(SidebarItem {
            section: "Places",
            label: "Trash".into(),
            location: Location::Trash,
            volume: None,
        });
        items.push(SidebarItem {
            section: "Places",
            label: "Network".into(),
            location: Location::Network,
            volume: None,
        });
        for v in &self.volumes {
            let label = if v.mount_point == std::path::Path::new("/") {
                "Root (/)".into()
            } else {
                let n = v
                    .mount_point
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Volume");
                if v.backing_image.is_some() {
                    format!("{n} [Image]")
                } else {
                    n.to_owned()
                }
            };
            items.push(SidebarItem {
                section: "Volumes",
                label,
                location: Location::Directory(v.mount_point.clone()),
                volume: Some(v.clone()),
            });
        }
        self.sidebar_items = items;
    }

    pub fn persist_prefs(&self) {
        let mut p = self.prefs.clone();
        p.view_mode = self.view_mode;
        p.show_hidden = self.show_hidden;
        p.sort_key = self.sort_key;
        p.sort_order = self.sort_order;
        p.group_by = self.group_by;
        p.sidebar_width = self.sidebar_width;
        p.show_inspector = self.show_inspector;
        let _ = p.save(&self.prefs_path);
    }

    pub fn navigate_to(&mut self, loc: Location) {
        if let Location::Directory(ref p) = loc {
            if p.is_dir() {
                self.prefs.push_recent(p.clone());
                self.persist_prefs();
            }
        }
        self.current_tab_mut().navigate(loc);
        self.search.cancel_active();
        self.search_active_results = None;
        self.search_query.clear();
        self.selected.clear();
        self.selected_archive_paths.clear();
        self.scroll_px = 0;
        self.focus_idx = 0;
        self.reload();
    }

    pub fn reload(&mut self) {
        self.error_state = None;
        self.inspector_meta = None;
        let loc = self.current_location().clone();
        match loc {
            Location::Directory(ref dir) => {
                match crate::fs_ops::read_directory(
                    dir,
                    self.show_hidden,
                    self.sort_key,
                    self.sort_order,
                    self.group_by,
                ) {
                    Ok(list) => {
                        self.entries = if let Some(ref res) = self.search_active_results {
                            res.clone()
                        } else {
                            list
                        };
                        self.status = format!(
                            "{} item(s) · sort: {} ({})",
                            self.entries.len(),
                            self.sort_key.label(),
                            if self.sort_order == SortOrder::Asc {
                                "asc"
                            } else {
                                "desc"
                            }
                        );
                    }
                    Err(e) => {
                        let msg = if crate::fs_ops::is_permission_denied_err(&e) {
                            format!("Permission denied: {e}")
                        } else {
                            e
                        };
                        self.entries.clear();
                        self.error_state = Some(msg.clone());
                        self.status = msg;
                    }
                }
            }
            Location::Archive {
                ref archive_path,
                ref inner_path,
            } => {
                let need_load = self
                    .archive_cache
                    .as_ref()
                    .is_none_or(|(p, _, _)| p != archive_path);
                if need_load {
                    match crate::archive::list_archive_entries(
                        archive_path,
                        &self.caps,
                        None,
                        Default::default(),
                    ) {
                        Ok((info, all)) => {
                            self.archive_cache = Some((archive_path.clone(), info, all));
                        }
                        Err(e) => {
                            self.entries.clear();
                            self.error_state = Some(e.clone());
                            self.status = e;
                            return;
                        }
                    }
                }
                if let Some((_, ref info, ref all)) = self.archive_cache {
                    let virt = crate::archive::list_virtual_folder(all, inner_path);
                    self.entries = virt
                        .into_iter()
                        .map(|ae| {
                            let name = ae.path.rsplit('/').next().unwrap_or(&ae.path).to_owned();
                            let p = PathBuf::from(&ae.path);
                            DirEntryItem {
                                kind: crate::model::classify_entry(&p, ae.is_dir, false),
                                name,
                                path: p,
                                is_dir: ae.is_dir,
                                is_symlink: false,
                                is_archive_entry: true,
                                is_trashed: false,
                                size_bytes: ae.size_bytes,
                                modified_epoch_s: 0,
                                mode: 0,
                                uid: 0,
                                gid: 0,
                                trash_original: None,
                                symlink_target: None,
                            }
                        })
                        .collect();
                    self.status = format!(
                        "{} [{} · {}] · {} item(s)",
                        archive_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                        info.format.label(),
                        info.backend,
                        self.entries.len()
                    );
                }
            }
            Location::Recent => {
                self.entries = crate::fs_ops::list_paths_as_entries(
                    &self.prefs.recent,
                    self.sort_key,
                    self.sort_order,
                    self.group_by,
                );
                self.status = format!("{} recent location(s)", self.entries.len());
            }
            Location::Starred => {
                self.entries = crate::fs_ops::list_paths_as_entries(
                    &self.prefs.starred,
                    self.sort_key,
                    self.sort_order,
                    self.group_by,
                );
                self.status = format!("{} starred item(s)", self.entries.len());
            }
            Location::Trash => {
                self.entries =
                    crate::fs_ops::list_trash(&self.trash_root, self.sort_key, self.sort_order);
                self.status = format!("{} item(s) in Trash", self.entries.len());
            }
            Location::Network => {
                self.entries.clear();
                self.error_state = Some(
                    "No network mounts configured. Mount SMB/SFTP/NFS shares via system tools to browse them under Volumes."
                        .into(),
                );
                self.status = "Network locations: none mounted".into();
            }
        }
        if self.split_enabled {
            self.secondary_entries = crate::fs_ops::read_directory(
                &self.secondary_dir,
                self.show_hidden,
                self.sort_key,
                self.sort_order,
                self.group_by,
            )
            .unwrap_or_default();
        }
        self.update_inspector();
    }

    pub fn update_inspector(&mut self) {
        if !self.show_inspector {
            return;
        }
        if let Some(first) = self.selected.iter().next().cloned() {
            let trash_orig = self
                .entries
                .iter()
                .find(|e| e.path == first)
                .and_then(|e| e.trash_original.clone());
            self.inspector_meta = crate::fs_ops::inspect_metadata(&first, trash_orig).ok();
        } else if let Location::Archive {
            ref archive_path, ..
        } = self.current_location()
        {
            if let Some(sel_inner) = self.selected_archive_paths.iter().next().cloned() {
                if let Ok(prev) = crate::archive::preview_archive_entry(
                    archive_path,
                    &sel_inner,
                    &self.caps,
                    None,
                    Default::default(),
                ) {
                    self.inspector_meta = Some(FileMetadata {
                        path: PathBuf::from(&sel_inner),
                        name: sel_inner
                            .rsplit('/')
                            .next()
                            .unwrap_or(&sel_inner)
                            .to_owned(),
                        mime: crate::model::mime_type_for(std::path::Path::new(&sel_inner)),
                        kind: crate::model::EntryKind::Document,
                        size_bytes: self
                            .entries
                            .iter()
                            .find(|e| e.path == std::path::Path::new(&sel_inner))
                            .map(|e| e.size_bytes)
                            .unwrap_or(0),
                        mode: 0,
                        uid: 0,
                        gid: 0,
                        owner_name: "archive".into(),
                        group_name: "entry".into(),
                        modified_epoch_s: 0,
                        is_symlink: false,
                        symlink_target: None,
                        image_dimensions: None,
                        preview: Some(prev),
                        trash_original: None,
                    });
                }
            } else {
                self.inspector_meta = crate::fs_ops::inspect_metadata(archive_path, None).ok();
            }
        } else {
            self.inspector_meta = None;
        }
    }

    pub fn push_undo(&mut self, action: UndoAction) {
        self.undo_stack.push(action);
        if self.undo_stack.len() > 32 {
            self.undo_stack.remove(0);
        }
    }

    pub fn selected_sources(&self) -> Vec<PathBuf> {
        self.selected.iter().cloned().collect()
    }

    pub fn max_scroll_px(&self, viewport_h: i32) -> i32 {
        let content_h = match self.view_mode {
            ViewMode::List => 32 + self.entries.len() as i32 * 40,
            ViewMode::Grid => {
                let cols = ((self.last_workspace_rect.width as i32 - 24) / 140).max(1);
                let rows = (self.entries.len() as i32 + cols - 1) / cols;
                24 + rows * 124
            }
        };
        (content_h - viewport_h.max(1)).max(0)
    }

    #[cfg(test)]
    pub fn exit_selection_mode(&mut self) {
        self.touch_selection_mode = false;
        self.selected.clear();
        self.selected_archive_paths.clear();
        self.update_inspector();
    }

    pub fn cancel_touch_and_drag(&mut self) {
        let _ = self.gesture_arbiter.cancel_all();
        self.scroll_momentum.cancel();
        self.touch_scrolling = false;
        self.touch_last_vy = 0.0;
        self.touch_tap_idx = None;
        self.long_press_target = None;
        self.active_drag = None;
        self.pending_outgoing_drag = None;
        self.drop_target_path = None;
        self.drop_target_secondary = false;
    }

    /// Validates that dropping `sources` into `dest_dir` will not self-nest,
    /// target an archive/non-directory, or duplicate the same parent folder.
    pub fn validate_drop_dest(&self, sources: &[PathBuf], dest_dir: &Path) -> bool {
        if sources.is_empty() || !dest_dir.is_dir() {
            return false;
        }
        for src in sources {
            if src == dest_dir {
                return false;
            }
            if dest_dir.starts_with(src) {
                return false;
            }
            if src.parent() == Some(dest_dir) {
                return false;
            }
        }
        true
    }

    /// Executes an intra-app drop operation without blocking UI on Copy/Move.
    pub fn complete_drop_to(
        &mut self,
        dest_dir: &Path,
        op: dl_kit::sdk::touch::DragDropOperation,
    ) -> Result<String, String> {
        use dl_kit::sdk::touch::DragDropOperation as Op;
        let sources = self.selected_sources();
        if !self.validate_drop_dest(&sources, dest_dir) {
            return Err("Invalid drop destination".into());
        }
        match op {
            Op::Move => {
                self.transfers.enqueue(TransferSpec::Move {
                    sources: sources.clone(),
                    dest_dir: dest_dir.to_path_buf(),
                    policy: ConflictPolicy::KeepBoth,
                });
                Ok(format!("Moving {} item(s)", sources.len()))
            }
            Op::Copy => {
                self.transfers.enqueue(TransferSpec::Copy {
                    sources: sources.clone(),
                    dest_dir: dest_dir.to_path_buf(),
                    policy: ConflictPolicy::KeepBoth,
                });
                Ok(format!("Copying {} item(s)", sources.len()))
            }
            Op::Link => {
                let mut created = 0usize;
                for src in &sources {
                    let Some(name) = src.file_name() else {
                        continue;
                    };
                    let link_path = dest_dir.join(name);
                    if link_path.exists() || link_path.symlink_metadata().is_ok() {
                        continue;
                    }
                    std::os::unix::fs::symlink(src, &link_path)
                        .map_err(|e| format!("link failed: {e}"))?;
                    created += 1;
                }
                self.reload();
                Ok(format!("Linked {created} item(s)"))
            }
        }
    }

    /// Advances shared `GestureArbiter` (long-press selection mode + context menu)
    /// and `ScrollMomentum` inertia.
    pub fn tick_touch(&mut self, dt_ms: f32) -> (bool, Option<(usize, Point)>) {
        self.gesture_clock_ms = self
            .gesture_clock_ms
            .saturating_add(dt_ms.max(0.0).round() as u32);
        let now = self.gesture_clock_ms;
        let mut changed = false;
        let mut lp_event = None;
        if let Some(dl_kit::sdk::touch::GestureKind::LongPress { pos }) =
            self.gesture_arbiter.tick(now)
        {
            if let Some((idx, _)) = self.long_press_target.take() {
                self.touch_tap_idx = None;
                self.touch_selection_mode = true;
                if let Some(entry) = self.entries.get(idx).cloned() {
                    if entry.is_archive_entry {
                        self.selected_archive_paths
                            .insert(entry.path.to_string_lossy().into_owned());
                    } else {
                        self.selected.insert(entry.path);
                    }
                    self.focus_idx = idx;
                    self.update_inspector();
                }
                lp_event = Some((idx, pos));
                changed = true;
            }
        }
        if !self.touch_scrolling && self.scroll_momentum.is_active() {
            let (_dx, dy) = self.scroll_momentum.step(dt_ms);
            if dy.abs() > 0.25 {
                let max_s = self.max_scroll_px(self.last_workspace_rect.height as i32) as f32;
                let (next, _rem) = dl_kit::sdk::touch::ScrollMomentum::chain_axis(
                    self.scroll_px as f32,
                    max_s,
                    dy,
                );
                let next_i = next.round() as i32;
                if next_i != self.scroll_px {
                    self.scroll_px = next_i;
                    changed = true;
                }
            }
        }
        (changed, lp_event)
    }
}
