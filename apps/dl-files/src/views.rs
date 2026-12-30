// SPDX-License-Identifier: MIT OR Apache-2.0
//! Horizon Luminous Glass (`HLG`) DLKit components for `dl-files`:
//! - `FilesSidebarComponent` (places, XDG folders, volumes, Eject, right-click/long-press)
//! - `FilesWorkspaceComponent` (virtualized Grid & List views, multi-select, DnD, shortcuts)
//! - `FilesInspectorComponent` (metadata, permissions, ownership, image dims, preview)
//! - `FilesOverlayComponent` (context menus & modal dialogs)

use std::any::Any;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use dl_kit::sdk::a11y::{A11yNode, A11yRole};
use dl_kit::sdk::app::{
    CommandId, Component, DirtyFlags, Environment, MeasureResult, NodeId, NodeInteraction, Painter,
};
use dl_kit::sdk::events::{
    keycode, DragEvent, EventContext, EventOutcome, EventPhase, FocusPolicy, PointerButton, UiEvent,
};
use dl_kit::sdk::geometry::{Point, Rect};
use dl_kit::sdk::icons::{FontFace, IconName, IconVariant};
use dl_kit::sdk::layout::LayoutConstraints;

const KEY_F2: u32 = 60;

use crate::archive::ArchiveFormat;
use crate::model::{
    format_permissions, format_size, format_timestamp, EntryKind, Location, ViewMode,
};
use crate::state::*;
use crate::tasks::JobStatus;

const LIST_HEADER_H: i32 = 28;
const LIST_ROW_H: i32 = 38;
const GRID_CELL_W: i32 = 112;
const GRID_CELL_H: i32 = 96;
const SIDEBAR_ROW_H: i32 = 30;
const CTX_ROW_H: i32 = 30;

fn icon_for_kind(kind: EntryKind) -> IconName {
    match kind {
        EntryKind::Folder => IconName::Folder,
        EntryKind::Document => IconName::Document,
        EntryKind::Image => IconName::ImageFile,
        EntryKind::Audio => IconName::AudioFile,
        EntryKind::Video => IconName::VideoFile,
        EntryKind::Archive => IconName::Archive,
        EntryKind::DiskImage => IconName::Disk,
        EntryKind::Symlink => IconName::SymbolicLink,
        EntryKind::Other => IconName::Document,
    }
}

fn sidebar_icon(section: &str, label: &str) -> IconName {
    match label {
        "Home" => IconName::HomeFolder,
        "Recent" => IconName::RecentFolder,
        "Starred" => IconName::FavoriteFolder,
        "Trash" => IconName::Trash,
        "Network" => IconName::Network,
        "Documents" => IconName::DocumentsFolder,
        "Downloads" => IconName::DownloadsFolder,
        "Pictures" => IconName::PicturesFolder,
        "Music" => IconName::MusicFolder,
        "Videos" => IconName::VideosFolder,
        "Desktop" => IconName::DesktopFolder,
        _ if section == "Volumes" => IconName::Disk,
        _ => IconName::Folder,
    }
}

pub struct FilesSidebarComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl FilesSidebarComponent {
    fn hit_row(st: &FilesState, bounds: Rect, pos: Point) -> Option<usize> {
        let mut y = bounds.y + 8;
        let mut last_sec = "";
        for (i, item) in st.sidebar_items.iter().enumerate() {
            if item.section != last_sec {
                if !last_sec.is_empty() {
                    y += 8;
                }
                y += 20;
                last_sec = item.section;
            }
            let row = Rect::new(
                bounds.x + 6,
                y,
                bounds.width.saturating_sub(12),
                SIDEBAR_ROW_H as u32,
            );
            if row.contains(pos) {
                return Some(i);
            }
            y += SIDEBAR_ROW_H + 2;
        }
        None
    }
}

impl Component for FilesSidebarComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }
    fn clips_children(&self) -> bool {
        true
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let w = self.shared.borrow().sidebar_width.clamp(140, 320);
        MeasureResult::new(w.min(c.max_w), c.max_h)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        painter.fill_rounded_rect(bounds, 10.0, c.surface.sidebar, Some(c.border.subtle));
        painter.push_clip(bounds);

        let mut y = bounds.y + 8;
        let mut last_sec = "";
        for item in &st.sidebar_items {
            if y + SIDEBAR_ROW_H > bounds.bottom() {
                break;
            }
            if item.section != last_sec {
                if !last_sec.is_empty() {
                    y += 8;
                }
                painter.draw_text(
                    bounds.x + 12,
                    y + 4,
                    item.section,
                    c.text.tertiary,
                    FontFace::SansBold,
                    11.0,
                    Some(bounds.width.saturating_sub(24)),
                );
                y += 20;
                last_sec = item.section;
            }
            let active = st.current_location() == &item.location;
            let row = Rect::new(
                bounds.x + 6,
                y,
                bounds.width.saturating_sub(12),
                SIDEBAR_ROW_H as u32,
            );
            if active {
                painter.fill_rounded_rect(row, 8.0, c.accent.soft, Some(c.accent.primary));
            }
            let fg = if active { c.accent.ink } else { c.text.primary };
            painter.draw_icon(
                Rect::new(row.x + 8, row.y + 7, 16, 16),
                sidebar_icon(item.section, &item.label),
                IconVariant::Outline,
                if active {
                    c.accent.primary
                } else {
                    c.text.secondary
                },
            );
            let show_eject = item
                .volume
                .as_ref()
                .is_some_and(|v| v.managed_by_us || v.backing_image.is_some());
            let label_max = row.width.saturating_sub(if show_eject { 56 } else { 36 });
            painter.draw_text(
                row.x + 30,
                row.y + 8,
                &item.label,
                fg,
                FontFace::Sans,
                12.5,
                Some(label_max),
            );
            if show_eject {
                painter.draw_icon(
                    Rect::new(row.right() - 22, row.y + 8, 14, 14),
                    IconName::CloseCircle,
                    IconVariant::Outline,
                    c.text.secondary,
                );
            }
            y += SIDEBAR_ROW_H + 2;
        }
        // Subtle resize grip along right edge.
        painter.fill_rect(
            Rect::new(
                bounds.right() - 3,
                bounds.y + 8,
                2,
                bounds.height.saturating_sub(16),
            ),
            if st.dragging_sidebar_resize {
                c.accent.primary
            } else {
                c.border.subtle
            },
        );
        painter.restore();
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            } => {
                if pos.x >= ctx.bounds.right() - 8 {
                    self.shared.borrow_mut().dragging_sidebar_resize = true;
                    ctx.capture_pointer = true;
                    return EventOutcome::StopPropagation;
                }
                let idx = {
                    let st = self.shared.borrow();
                    Self::hit_row(&st, ctx.bounds, *pos)
                };
                if let Some(i) = idx {
                    let mut st = self.shared.borrow_mut();
                    let item = st.sidebar_items[i].clone();
                    st.context_menu = None;
                    if let Some(vol) = item.volume {
                        if pos.x >= ctx.bounds.right() - 28
                            && (vol.managed_by_us || vol.backing_image.is_some())
                        {
                            st.dialog = Some(ActiveDialog::ConfirmUnmount { volume: vol });
                            ctx.emit_command(CommandId::new("ui.sync"));
                            return EventOutcome::StopPropagation;
                        }
                    }
                    st.navigate_to(item.location);
                    ctx.emit_command(CommandId::new("ui.sync"));
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerMove { pos, .. } => {
                let mut st = self.shared.borrow_mut();
                if st.dragging_sidebar_resize {
                    let new_w = (pos.x - ctx.bounds.x).clamp(140, 320) as u32;
                    st.sidebar_width = new_w;
                    st.persist_prefs();
                    ctx.dirty.insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerUp { .. } => {
                let mut st = self.shared.borrow_mut();
                if st.dragging_sidebar_resize {
                    st.dragging_sidebar_resize = false;
                    ctx.release_pointer = true;
                    ctx.request_repaint();
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Secondary,
                ..
            } => {
                let idx = {
                    let st = self.shared.borrow();
                    Self::hit_row(&st, ctx.bounds, *pos)
                };
                if let Some(i) = idx {
                    let mut st = self.shared.borrow_mut();
                    let item = st.sidebar_items[i].clone();
                    let mut menu_items = Vec::new();
                    let mut target_path = None;
                    if let Location::Directory(ref p) = item.location {
                        target_path = Some(p.clone());
                        menu_items.push((
                            CMD_OPEN_TERMINAL_SIDEBAR.into(),
                            "Open Terminal Here".into(),
                        ));
                    }
                    if let Some(ref vol) = item.volume {
                        if vol.backing_image.is_some() || vol.managed_by_us {
                            menu_items.push((CMD_EJECT_VOLUME.into(), "Eject Volume".into()));
                        }
                    }
                    if !menu_items.is_empty() {
                        st.context_menu = Some(ContextMenuState {
                            pos: *pos,
                            items: menu_items,
                            target_path,
                            target_volume: item.volume,
                        });
                        ctx.emit_command(CommandId::new("ui.sync"));
                    }
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Navigation,
            "Places and Volumes Sidebar",
            bounds,
        );
        n.focused = state.focused;
        Some(n)
    }
}

pub struct FilesWorkspaceComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl FilesWorkspaceComponent {
    fn grid_cols(bounds: Rect) -> usize {
        ((bounds.width as i32 - 16) / (GRID_CELL_W + 8)).max(1) as usize
    }

    fn hit_entry(st: &FilesState, bounds: Rect, pos: Point) -> Option<usize> {
        let archive_banner =
            i32::from(matches!(st.current_location(), Location::Archive { .. })) * 30;
        let top = bounds.y + archive_banner;
        match st.view_mode {
            ViewMode::List => {
                let rel_y = pos.y - (top + LIST_HEADER_H) + st.scroll_px;
                if rel_y < 0 {
                    return None;
                }
                let idx = (rel_y / LIST_ROW_H) as usize;
                (idx < st.entries.len()).then_some(idx)
            }
            ViewMode::Grid => {
                let cols = Self::grid_cols(bounds);
                let rel_x = pos.x - (bounds.x + 12);
                let rel_y = pos.y - (top + 12) + st.scroll_px;
                if rel_x < 0 || rel_y < 0 {
                    return None;
                }
                let col = (rel_x / (GRID_CELL_W + 8)) as usize;
                if col >= cols {
                    return None;
                }
                let row = (rel_y / (GRID_CELL_H + 8)) as usize;
                let idx = row * cols + col;
                (idx < st.entries.len()).then_some(idx)
            }
        }
    }

    fn open_context_menu(st: &mut FilesState, pos: Point, idx: Option<usize>) {
        let mut items: Vec<(String, String)> = Vec::new();
        let mut target_path = None;
        if let Some(i) = idx {
            if let Some(entry) = st.entries.get(i).cloned() {
                target_path = Some(entry.path.clone());
                if entry.is_archive_entry {
                    if entry.is_dir {
                        items.push((CMD_OPEN.into(), "Open Folder".into()));
                    }
                    items.push((CMD_EXTRACT_SELECTED.into(), "Extract Selected…".into()));
                    items.push((CMD_EXTRACT_HERE.into(), "Extract All Here".into()));
                } else if entry.is_trashed {
                    items.push((CMD_RESTORE.into(), "Restore from Trash".into()));
                    items.push((CMD_DELETE_PERMANENT.into(), "Delete Permanently…".into()));
                    items.push((CMD_PROPERTIES.into(), "Properties".into()));
                } else {
                    items.push((CMD_OPEN.into(), "Open".into()));
                    if entry.is_dir {
                        items.push((CMD_OPEN_TERMINAL.into(), "Open Terminal Here".into()));
                    } else if crate::model::is_text_editable(&entry.path) {
                        items.push((CMD_OPEN_EDIT.into(), "Open in DL-Edit".into()));
                    }
                    if entry.kind == EntryKind::DiskImage {
                        items.push((CMD_MOUNT_IMAGE.into(), "Mount Image".into()));
                        items.push((CMD_BROWSE_ARCHIVE.into(), "Browse as Archive".into()));
                    } else if entry.kind == EntryKind::Archive {
                        items.push((CMD_BROWSE_ARCHIVE.into(), "Browse Archive".into()));
                        items.push((CMD_EXTRACT_HERE.into(), "Extract Here".into()));
                        items.push((CMD_EXTRACT_FOLDER.into(), "Extract to New Folder".into()));
                    }
                    items.push((CMD_COMPRESS_DIALOG.into(), "Compress…".into()));
                    items.push((CMD_RENAME.into(), "Rename".into()));
                    items.push((CMD_COPY.into(), "Copy".into()));
                    items.push((CMD_CUT.into(), "Cut".into()));
                    items.push((CMD_DUPLICATE.into(), "Duplicate".into()));
                    items.push((CMD_STAR_TOGGLE.into(), "Toggle Star".into()));
                    items.push((CMD_TRASH.into(), "Move to Trash".into()));
                    items.push((CMD_DELETE_PERMANENT.into(), "Delete Permanently…".into()));
                    items.push((CMD_PROPERTIES.into(), "Properties".into()));
                }
            }
        } else if matches!(st.current_location(), Location::Directory(_)) {
            target_path = st.current_dir_opt();
            items.push((CMD_NEW_FOLDER.into(), "New Folder".into()));
            items.push((CMD_NEW_FILE.into(), "New File".into()));
            items.push((CMD_PASTE.into(), "Paste".into()));
            items.push((CMD_OPEN_TERMINAL.into(), "Open Terminal Here".into()));
            items.push((CMD_REFRESH.into(), "Refresh".into()));
            items.push((CMD_TOGGLE_VIEW.into(), "Switch Grid / List".into()));
        } else if matches!(st.current_location(), Location::Archive { .. }) {
            items.push((CMD_EXTRACT_HERE.into(), "Extract All Here".into()));
            items.push((CMD_EXTRACT_FOLDER.into(), "Extract to New Folder".into()));
        }
        if !items.is_empty() {
            st.context_menu = Some(ContextMenuState {
                pos,
                items,
                target_path,
                target_volume: None,
            });
        }
    }
}

impl Component for FilesWorkspaceComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }
    fn clips_children(&self) -> bool {
        true
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w, c.max_h.max(120))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        let border = if state.focused {
            c.accent.primary
        } else {
            c.border.subtle
        };
        painter.fill_rounded_rect(bounds, 10.0, c.surface.canvas, Some(border));
        painter.push_clip(bounds);

        let mut top = bounds.y;
        if let Location::Archive {
            ref archive_path, ..
        } = st.current_location()
        {
            let banner = Rect::new(bounds.x + 1, top + 1, bounds.width.saturating_sub(2), 28);
            painter.fill_rect(banner, c.accent.soft);
            let name = archive_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            painter.draw_text(
                banner.x + 12,
                banner.y + 7,
                &format!("Browsing archive without extracting: {name}  (read-only virtual view)"),
                c.accent.ink,
                FontFace::SansBold,
                11.5,
                Some(banner.width.saturating_sub(24)),
            );
            top += 30;
        }

        if let Some(ref err) = st.error_state {
            painter.draw_text(
                bounds.x + 20,
                top + 48,
                err,
                c.status.warning,
                FontFace::Sans,
                13.0,
                Some(bounds.width.saturating_sub(40)),
            );
            painter.restore();
            return;
        }

        if st.entries.is_empty() {
            let msg = if st.search.running {
                "Searching..."
            } else if !st.search_query.is_empty() {
                "No matching items"
            } else if matches!(st.current_location(), Location::Trash) {
                "Trash is empty"
            } else {
                "This folder is empty"
            };
            painter.draw_text(
                bounds.x + 20,
                top + 48,
                msg,
                c.text.tertiary,
                FontFace::Sans,
                13.5,
                Some(bounds.width.saturating_sub(40)),
            );
            painter.restore();
            return;
        }

        match st.view_mode {
            ViewMode::List => {
                let hdr = Rect::new(
                    bounds.x + 1,
                    top,
                    bounds.width.saturating_sub(2),
                    LIST_HEADER_H as u32,
                );
                painter.fill_rect(hdr, c.surface.sidebar);
                let name_w = (bounds.width as i32 - 300).max(120) as u32;
                painter.draw_text(
                    hdr.x + 36,
                    hdr.y + 7,
                    "Name",
                    c.text.secondary,
                    FontFace::SansBold,
                    11.5,
                    Some(name_w),
                );
                painter.draw_text(
                    hdr.x + 36 + name_w as i32,
                    hdr.y + 7,
                    "Type",
                    c.text.secondary,
                    FontFace::SansBold,
                    11.5,
                    Some(84),
                );
                painter.draw_text(
                    hdr.x + 124 + name_w as i32,
                    hdr.y + 7,
                    "Size",
                    c.text.secondary,
                    FontFace::SansBold,
                    11.5,
                    Some(72),
                );
                painter.draw_text(
                    hdr.x + 198 + name_w as i32,
                    hdr.y + 7,
                    "Modified",
                    c.text.secondary,
                    FontFace::SansBold,
                    11.5,
                    Some(100),
                );
                painter.fill_rect(
                    Rect::new(hdr.x, hdr.bottom() - 1, hdr.width, 1),
                    c.border.subtle,
                );

                let first_vis = (st.scroll_px / LIST_ROW_H).max(0) as usize;
                let max_vis =
                    ((bounds.bottom() - (top + LIST_HEADER_H)) / LIST_ROW_H + 2).max(1) as usize;
                for (offset, entry) in st.entries.iter().skip(first_vis).take(max_vis).enumerate() {
                    let idx = first_vis + offset;
                    let y = top + LIST_HEADER_H + idx as i32 * LIST_ROW_H - st.scroll_px;
                    if y + LIST_ROW_H < top + LIST_HEADER_H || y > bounds.bottom() {
                        continue;
                    }
                    let row = Rect::new(
                        bounds.x + 4,
                        y + 1,
                        bounds.width.saturating_sub(8),
                        (LIST_ROW_H - 2) as u32,
                    );
                    let is_sel = if entry.is_archive_entry {
                        st.selected_archive_paths
                            .contains(&entry.path.to_string_lossy().into_owned())
                    } else {
                        st.selected.contains(&entry.path)
                    };
                    if is_sel {
                        painter.fill_rounded_rect(row, 8.0, c.accent.soft, Some(c.accent.primary));
                    } else if idx % 2 == 1 {
                        painter.fill_rounded_rect(
                            row,
                            6.0,
                            c.interaction.hover.with_alpha(18),
                            None,
                        );
                    }
                    let icon_col = if entry.is_dir {
                        c.accent.primary
                    } else if entry.kind == EntryKind::Archive || entry.kind == EntryKind::DiskImage
                    {
                        c.status.info
                    } else {
                        c.text.secondary
                    };
                    painter.draw_icon(
                        Rect::new(row.x + 8, row.y + 9, 18, 18),
                        icon_for_kind(entry.kind),
                        IconVariant::Outline,
                        icon_col,
                    );
                    painter.draw_text(
                        row.x + 32,
                        row.y + 10,
                        &entry.name,
                        c.text.primary,
                        FontFace::Sans,
                        13.0,
                        Some(name_w),
                    );
                    painter.draw_text(
                        hdr.x + 36 + name_w as i32,
                        row.y + 11,
                        entry.kind.label(),
                        c.text.secondary,
                        FontFace::Sans,
                        11.5,
                        Some(84),
                    );
                    let sz_s = if entry.is_dir {
                        "—".into()
                    } else {
                        format_size(entry.size_bytes)
                    };
                    painter.draw_text(
                        hdr.x + 124 + name_w as i32,
                        row.y + 11,
                        &sz_s,
                        c.text.secondary,
                        FontFace::Mono,
                        11.0,
                        Some(72),
                    );
                    painter.draw_text(
                        hdr.x + 198 + name_w as i32,
                        row.y + 11,
                        &format_timestamp(entry.modified_epoch_s),
                        c.text.tertiary,
                        FontFace::Mono,
                        11.0,
                        Some(104),
                    );
                }
            }
            ViewMode::Grid => {
                let cols = Self::grid_cols(bounds);
                let first_row = (st.scroll_px / (GRID_CELL_H + 8)).max(0) as usize;
                let vis_rows = ((bounds.bottom() - top) / (GRID_CELL_H + 8) + 2).max(1) as usize;
                let start = first_row * cols;
                let take_n = vis_rows * cols;
                for (offset, entry) in st.entries.iter().skip(start).take(take_n).enumerate() {
                    let idx = start + offset;
                    let col = idx % cols;
                    let row = idx / cols;
                    let x = bounds.x + 12 + col as i32 * (GRID_CELL_W + 8);
                    let y = top + 12 + row as i32 * (GRID_CELL_H + 8) - st.scroll_px;
                    let cell = Rect::new(x, y, GRID_CELL_W as u32, GRID_CELL_H as u32);
                    let is_sel = if entry.is_archive_entry {
                        st.selected_archive_paths
                            .contains(&entry.path.to_string_lossy().into_owned())
                    } else {
                        st.selected.contains(&entry.path)
                    };
                    if is_sel {
                        painter.fill_rounded_rect(
                            cell,
                            10.0,
                            c.accent.soft,
                            Some(c.accent.primary),
                        );
                    } else {
                        painter.fill_rounded_rect(
                            cell,
                            10.0,
                            c.surface.card.with_alpha(90),
                            Some(c.border.subtle),
                        );
                    }
                    let icon_col = if entry.is_dir {
                        c.accent.primary
                    } else if entry.kind == EntryKind::Archive || entry.kind == EntryKind::DiskImage
                    {
                        c.status.info
                    } else {
                        c.text.secondary
                    };
                    painter.draw_icon(
                        Rect::new(cell.x + (GRID_CELL_W - 36) / 2, cell.y + 16, 36, 36),
                        icon_for_kind(entry.kind),
                        IconVariant::Outline,
                        icon_col,
                    );
                    painter.draw_text(
                        cell.x + 8,
                        cell.y + 62,
                        &entry.name,
                        c.text.primary,
                        FontFace::Sans,
                        11.5,
                        Some(cell.width.saturating_sub(16)),
                    );
                    painter.draw_text(
                        cell.x + 8,
                        cell.y + 78,
                        entry.kind.label(),
                        c.text.tertiary,
                        FontFace::Sans,
                        10.0,
                        Some(cell.width.saturating_sub(16)),
                    );
                }
            }
        }
        painter.restore();
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::Drag(DragEvent::Drop { pos, payload, .. }) => {
                let target_dir = {
                    let st = self.shared.borrow();
                    Self::hit_entry(&st, ctx.bounds, *pos)
                        .and_then(|i| st.entries.get(i))
                        .filter(|e| e.is_dir && !e.is_archive_entry)
                        .map(|e| e.path.clone())
                        .or_else(|| st.current_dir_opt())
                };
                if let Some(dest) = target_dir {
                    let sources: Vec<PathBuf> = payload
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .map(|l| l.strip_prefix("file://").unwrap_or(l))
                        .map(PathBuf::from)
                        .filter(|p| p.exists())
                        .collect();
                    if !sources.is_empty() {
                        self.shared.borrow_mut().transfers.enqueue(
                            crate::tasks::TransferSpec::Copy {
                                sources,
                                dest_dir: dest,
                                policy: crate::fs_ops::ConflictPolicy::KeepBoth,
                            },
                        );
                        ctx.emit_command(CommandId::new("ui.sync"));
                        return EventOutcome::StopPropagation;
                    }
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Secondary,
                ..
            } => {
                ctx.request_focus = Some(ctx.node);
                let mut st = self.shared.borrow_mut();
                let hit = Self::hit_entry(&st, ctx.bounds, *pos);
                if let Some(i) = hit {
                    if let Some(e) = st.entries.get(i).cloned() {
                        if e.is_archive_entry {
                            st.selected_archive_paths.clear();
                            st.selected_archive_paths
                                .insert(e.path.to_string_lossy().into_owned());
                        } else if !st.selected.contains(&e.path) {
                            st.selected.clear();
                            st.selected.insert(e.path);
                        }
                        st.focus_idx = i;
                    }
                }
                Self::open_context_menu(&mut st, *pos, hit);
                ctx.emit_command(CommandId::new("ui.sync"));
                EventOutcome::StopPropagation
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                click_count,
                modifiers,
                ..
            } => {
                ctx.request_focus = Some(ctx.node);
                let activate = {
                    let mut st = self.shared.borrow_mut();
                    st.context_menu = None;
                    if let Some(idx) = Self::hit_entry(&st, ctx.bounds, *pos) {
                        let entry = st.entries[idx].clone();
                        if entry.is_archive_entry {
                            if !modifiers.ctrl {
                                st.selected_archive_paths.clear();
                            }
                            st.selected_archive_paths
                                .insert(entry.path.to_string_lossy().into_owned());
                        } else if modifiers.shift {
                            let anchor = st.anchor_idx.unwrap_or(idx);
                            let (lo, hi) = (anchor.min(idx), anchor.max(idx));
                            st.selected.clear();
                            let paths: Vec<PathBuf> =
                                st.entries[lo..=hi].iter().map(|e| e.path.clone()).collect();
                            for p in paths {
                                st.selected.insert(p);
                            }
                        } else if modifiers.ctrl {
                            if !st.selected.remove(&entry.path) {
                                st.selected.insert(entry.path);
                            }
                            st.anchor_idx = Some(idx);
                        } else {
                            st.selected.clear();
                            st.selected.insert(entry.path);
                            st.anchor_idx = Some(idx);
                        }
                        st.focus_idx = idx;
                        st.update_inspector();
                        *click_count >= 2
                    } else {
                        st.selected.clear();
                        st.selected_archive_paths.clear();
                        st.update_inspector();
                        false
                    }
                };
                if activate {
                    ctx.emit_command(CommandId::new(CMD_OPEN));
                } else {
                    ctx.emit_command(CommandId::new("ui.sync"));
                }
                EventOutcome::StopPropagation
            }
            UiEvent::TouchDown { pos, .. } => {
                ctx.request_focus = Some(ctx.node);
                let mut st = self.shared.borrow_mut();
                st.context_menu = None;
                let hit = Self::hit_entry(&st, ctx.bounds, *pos);
                if let Some(idx) = hit {
                    st.long_press_target = Some((idx, *pos));
                    st.long_press_ms = 0.0;
                    let entry = st.entries[idx].clone();
                    if entry.is_archive_entry {
                        st.selected_archive_paths.clear();
                        st.selected_archive_paths
                            .insert(entry.path.to_string_lossy().into_owned());
                    } else {
                        st.selected.clear();
                        st.selected.insert(entry.path);
                    }
                    st.focus_idx = idx;
                    st.update_inspector();
                } else {
                    st.long_press_target = None;
                }
                ctx.emit_command(CommandId::new("ui.sync"));
                EventOutcome::StopPropagation
            }
            UiEvent::TouchUp { .. } => {
                let mut st = self.shared.borrow_mut();
                st.long_press_target = None;
                st.long_press_ms = 0.0;
                EventOutcome::StopPropagation
            }
            UiEvent::Scroll { dy, .. } => {
                let mut st = self.shared.borrow_mut();
                st.scroll_px = (st.scroll_px + (*dy).round() as i32).max(0);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown {
                keycode: code,
                modifiers,
                ..
            } => {
                let mut st = self.shared.borrow_mut();
                if modifiers.ctrl {
                    let cmd = match *code {
                        keycode::KEY_C => Some(CMD_COPY),
                        keycode::KEY_X => Some(CMD_CUT),
                        keycode::KEY_V => Some(CMD_PASTE),
                        keycode::KEY_A => Some(CMD_SELECT_ALL),
                        keycode::KEY_Z => Some(CMD_UNDO),
                        keycode::KEY_L => Some(CMD_LOCATION_FOCUS),
                        keycode::KEY_F => Some(CMD_SEARCH_FOCUS),
                        _ => None,
                    };
                    if let Some(c) = cmd {
                        ctx.emit_command(CommandId::new(c));
                        return EventOutcome::StopPropagation;
                    }
                }
                match *code {
                    keycode::ENTER => {
                        ctx.emit_command(CommandId::new(CMD_OPEN));
                        EventOutcome::StopPropagation
                    }
                    keycode::BACKSPACE => {
                        ctx.emit_command(CommandId::new(CMD_PARENT));
                        EventOutcome::StopPropagation
                    }
                    keycode::DELETE => {
                        ctx.emit_command(CommandId::new(CMD_TRASH));
                        EventOutcome::StopPropagation
                    }
                    KEY_F2 => {
                        ctx.emit_command(CommandId::new(CMD_RENAME));
                        EventOutcome::StopPropagation
                    }
                    keycode::ESC => {
                        ctx.emit_command(CommandId::new(CMD_DISMISS_OVERLAY));
                        EventOutcome::StopPropagation
                    }
                    keycode::DOWN | keycode::UP if !st.entries.is_empty() => {
                        let max_i = st.entries.len().saturating_sub(1);
                        let next = if *code == keycode::DOWN {
                            (st.focus_idx + 1).min(max_i)
                        } else {
                            st.focus_idx.saturating_sub(1)
                        };
                        st.focus_idx = next;
                        let entry = st.entries[next].clone();
                        st.selected.clear();
                        st.selected_archive_paths.clear();
                        if entry.is_archive_entry {
                            st.selected_archive_paths
                                .insert(entry.path.to_string_lossy().into_owned());
                        } else {
                            st.selected.insert(entry.path);
                        }
                        st.update_inspector();
                        ctx.emit_command(CommandId::new("ui.sync"));
                        EventOutcome::StopPropagation
                    }
                    _ => EventOutcome::Ignored,
                }
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let st = self.shared.borrow();
        let mut n = A11yNode::new(id.raw(), A11yRole::List, "Files Workspace", bounds);
        n.description = Some(format!(
            "{} items in {}",
            st.entries.len(),
            st.current_location().display_title()
        ));
        n.focused = state.focused;
        Some(n)
    }
}

pub struct FilesInspectorComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl Component for FilesInspectorComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(220u32.min(c.max_w), c.max_h)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        painter.fill_rounded_rect(bounds, 10.0, c.surface.sidebar, Some(c.border.subtle));
        painter.push_clip(bounds);

        let mut y = bounds.y + 12;
        painter.draw_text(
            bounds.x + 12,
            y,
            "Inspector",
            c.text.primary,
            FontFace::SansBold,
            13.0,
            Some(bounds.width.saturating_sub(24)),
        );
        y += 24;

        let Some(ref meta) = st.inspector_meta else {
            painter.draw_text(
                bounds.x + 12,
                y,
                "Select an item to view details, permissions, and preview.",
                c.text.tertiary,
                FontFace::Sans,
                11.5,
                Some(bounds.width.saturating_sub(24)),
            );
            y += 42;
            painter.draw_text(
                bounds.x + 12,
                y,
                &format!("Archives: {}", st.caps.summary_line()),
                c.text.secondary,
                FontFace::Sans,
                10.5,
                Some(bounds.width.saturating_sub(24)),
            );
            painter.restore();
            return;
        };

        painter.draw_icon(
            Rect::new(bounds.x + 12, y, 28, 28),
            icon_for_kind(meta.kind),
            IconVariant::Outline,
            c.accent.primary,
        );
        painter.draw_text(
            bounds.x + 48,
            y + 6,
            &meta.name,
            c.text.primary,
            FontFace::SansBold,
            12.5,
            Some(bounds.width.saturating_sub(60)),
        );
        y += 38;

        let mut rows: Vec<(String, String)> = vec![
            ("Type".into(), meta.kind.label().into()),
            ("MIME".into(), meta.mime.into()),
            ("Size".into(), format_size(meta.size_bytes)),
            ("Modified".into(), format_timestamp(meta.modified_epoch_s)),
        ];
        if meta.mode != 0 {
            rows.push((
                "Permissions".into(),
                format!("{} ({:03o})", format_permissions(meta.mode), meta.mode),
            ));
            rows.push((
                "Owner".into(),
                format!("{}:{}", meta.owner_name, meta.group_name),
            ));
        }
        if let Some((w, h)) = meta.image_dimensions {
            rows.push(("Dimensions".into(), format!("{w} × {h} px")));
        }
        if let Some(ref target) = meta.symlink_target {
            rows.push(("Target".into(), target.to_string_lossy().into_owned()));
        }
        if let Some(ref orig) = meta.trash_original {
            rows.push(("Original".into(), orig.to_string_lossy().into_owned()));
        }

        for (k, v) in rows {
            if y > bounds.bottom() - 30 {
                break;
            }
            painter.draw_text(
                bounds.x + 12,
                y,
                &k,
                c.text.tertiary,
                FontFace::SansBold,
                10.5,
                Some(72),
            );
            painter.draw_text(
                bounds.x + 12,
                y + 14,
                &v,
                c.text.primary,
                FontFace::Mono,
                10.5,
                Some(bounds.width.saturating_sub(24)),
            );
            y += 34;
        }
        if let Some(ref prev) = meta.preview {
            if y < bounds.bottom() - 40 {
                painter.draw_text(
                    bounds.x + 12,
                    y,
                    "Preview",
                    c.text.tertiary,
                    FontFace::SansBold,
                    10.5,
                    Some(80),
                );
                y += 16;
                for line in prev.lines().take(6) {
                    if y > bounds.bottom() - 16 {
                        break;
                    }
                    painter.draw_text(
                        bounds.x + 12,
                        y,
                        line,
                        c.text.secondary,
                        FontFace::Mono,
                        10.0,
                        Some(bounds.width.saturating_sub(24)),
                    );
                    y += 14;
                }
            }
        }
        painter.restore();
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Card,
            "File Inspector",
            bounds,
        ))
    }
}

pub struct FilesOverlayComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl FilesOverlayComponent {
    fn menu_rect(menu: &ContextMenuState, bounds: Rect) -> Rect {
        let w = 220u32;
        let h =
            (menu.items.len() as u32 * CTX_ROW_H as u32 + 12).min(bounds.height.saturating_sub(16));
        let x = menu.pos.x.clamp(
            bounds.x + 4,
            (bounds.right() - w as i32 - 4).max(bounds.x + 4),
        );
        let y = menu.pos.y.clamp(
            bounds.y + 4,
            (bounds.bottom() - h as i32 - 4).max(bounds.y + 4),
        );
        Rect::new(x, y, w, h)
    }

    fn dialog_rect(bounds: Rect) -> Rect {
        let w = 420u32.min(bounds.width.saturating_sub(32));
        let h = 290u32.min(bounds.height.saturating_sub(32));
        Rect::new(
            bounds.x + (bounds.width as i32 - w as i32) / 2,
            bounds.y + (bounds.height as i32 - h as i32) / 2,
            w,
            h,
        )
    }
}

impl Component for FilesOverlayComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w, c.max_h)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        if let Some(ref menu) = st.context_menu {
            let mr = Self::menu_rect(menu, bounds);
            painter.fill_rounded_rect(mr, 10.0, c.surface.elevated, Some(c.border.strong));
            let mut y = mr.y + 6;
            for (_, label) in &menu.items {
                painter.draw_text(
                    mr.x + 12,
                    y + 7,
                    label,
                    c.text.primary,
                    FontFace::Sans,
                    12.5,
                    Some(mr.width.saturating_sub(24)),
                );
                y += CTX_ROW_H;
            }
            return;
        }
        let Some(ref dlg) = st.dialog else {
            return;
        };
        painter.fill_rect(bounds, c.surface.canvas.with_alpha(120));
        let dr = Self::dialog_rect(bounds);
        painter.fill_rounded_rect(dr, 14.0, c.surface.elevated, Some(c.border.strong));

        let (title, body, ok_label, alt_label) = match dlg {
            ActiveDialog::NewFolder { name } => {
                ("New Folder", format!("Name: {name}"), "Create", None)
            }
            ActiveDialog::NewFile { name } => ("New File", format!("Name: {name}"), "Create", None),
            ActiveDialog::Rename { name, .. } => {
                ("Rename Item", format!("New name: {name}"), "Rename", None)
            }
            ActiveDialog::ConfirmPermanentDelete { targets } => (
                "Delete Permanently?",
                format!(
                    "{} item(s) will be removed permanently without Trash.",
                    targets.len()
                ),
                "Delete",
                None,
            ),
            ActiveDialog::Properties { meta } => (
                "Properties",
                format!(
                    "{} · {} · {} · {} ({:03o}) · {}:{}",
                    meta.name,
                    meta.mime,
                    format_size(meta.size_bytes),
                    format_permissions(meta.mode),
                    meta.mode,
                    meta.owner_name,
                    meta.group_name
                ),
                "Close",
                None,
            ),
            ActiveDialog::Compress {
                format,
                level,
                solid,
                output_name,
                ..
            } => {
                let fcap = st.caps.for_format(*format);
                let mut detail = format!(
                    "Format: {} ({})  ·  Output: {output_name}",
                    format.label(),
                    fcap.backend
                );
                if fcap.supports_level {
                    detail.push_str(&format!("  ·  Level: {level}"));
                }
                if fcap.supports_solid {
                    detail.push_str(&format!(
                        "  ·  Solid: {}",
                        if *solid { "On" } else { "Off" }
                    ));
                }
                if !fcap.can_create {
                    detail.push_str("  ·  [Creation unavailable]");
                }
                (
                    "Compress Archive",
                    detail,
                    if fcap.can_create { "Compress" } else { "Close" },
                    Some("Format"),
                )
            }
            ActiveDialog::Password { archive, .. } => (
                "Archive Password",
                format!(
                    "Enter password for {}",
                    archive.file_name().unwrap_or_default().to_string_lossy()
                ),
                "Extract",
                None,
            ),
            ActiveDialog::ExtractConflict { detail, .. } => (
                "Extraction Conflict",
                detail.clone(),
                "Keep Both",
                Some("Skip"),
            ),
            ActiveDialog::ConfirmUnmount { volume } => (
                "Eject Volume?",
                format!(
                    "Unmount {} ({})?",
                    volume.mount_point.display(),
                    volume.device
                ),
                "Eject",
                None,
            ),
            ActiveDialog::Transfers => {
                painter.draw_text(
                    dr.x + 18,
                    dr.y + 16,
                    "Transfers",
                    c.text.primary,
                    FontFace::SansBold,
                    15.0,
                    Some(dr.width.saturating_sub(36)),
                );
                let mut y = dr.y + 46;
                if st.transfers.records.is_empty() {
                    painter.draw_text(
                        dr.x + 18,
                        y,
                        "No active or recent transfers.",
                        c.text.tertiary,
                        FontFace::Sans,
                        12.5,
                        Some(dr.width.saturating_sub(36)),
                    );
                } else {
                    for rec in st.transfers.records.iter().take(5) {
                        let tag = match rec.status {
                            JobStatus::Queued => "Queued",
                            JobStatus::Running => "Running",
                            JobStatus::Completed => "Done",
                            JobStatus::Cancelled => "Cancelled",
                            JobStatus::Failed => "Failed",
                        };
                        painter.draw_text(
                            dr.x + 18,
                            y,
                            &format!("{} — {} ({}%)", rec.title, tag, rec.progress_pct),
                            c.text.primary,
                            FontFace::SansBold,
                            12.0,
                            Some(dr.width.saturating_sub(36)),
                        );
                        painter.draw_text(
                            dr.x + 18,
                            y + 16,
                            &rec.detail,
                            c.text.secondary,
                            FontFace::Sans,
                            10.5,
                            Some(dr.width.saturating_sub(110)),
                        );
                        let action_lbl = match rec.status {
                            JobStatus::Queued | JobStatus::Running => Some("Cancel"),
                            JobStatus::Failed | JobStatus::Cancelled => Some("Retry"),
                            JobStatus::Completed => None,
                        };
                        if let Some(lbl) = action_lbl {
                            let btn_r = Rect::new(dr.right() - 78, y + 6, 60, 22);
                            painter.fill_rounded_rect(
                                btn_r,
                                6.0,
                                c.surface.control,
                                Some(c.border.subtle),
                            );
                            painter.draw_text(
                                btn_r.x + 12,
                                btn_r.y + 5,
                                lbl,
                                c.text.primary,
                                FontFace::Sans,
                                10.5,
                                Some(48),
                            );
                        }
                        y += 38;
                    }
                }
                let close_r = Rect::new(dr.right() - 96, dr.bottom() - 44, 80, 30);
                painter.fill_rounded_rect(close_r, 8.0, c.accent.primary, None);
                painter.draw_text(
                    close_r.x + 22,
                    close_r.y + 8,
                    "Close",
                    c.accent.foreground,
                    FontFace::SansBold,
                    12.0,
                    Some(60),
                );
                return;
            }
            ActiveDialog::ErrorNotice { title, message } => {
                (title.as_str(), message.clone(), "OK", None)
            }
        };

        painter.draw_text(
            dr.x + 18,
            dr.y + 18,
            title,
            c.text.primary,
            FontFace::SansBold,
            15.0,
            Some(dr.width.saturating_sub(36)),
        );
        painter.draw_text(
            dr.x + 18,
            dr.y + 58,
            &body,
            c.text.secondary,
            FontFace::Sans,
            12.5,
            Some(dr.width.saturating_sub(36)),
        );
        if let ActiveDialog::Compress { format, .. } = dlg {
            painter.draw_text(
                dr.x + 18,
                dr.y + 108,
                &format!(
                    "Available: {}  (click Format to cycle)",
                    st.caps.summary_line()
                ),
                c.text.tertiary,
                FontFace::Sans,
                11.0,
                Some(dr.width.saturating_sub(36)),
            );
            let _ = format;
        }
        let ok_r = Rect::new(dr.right() - 104, dr.bottom() - 44, 86, 30);
        let cancel_r = Rect::new(ok_r.x - 94, dr.bottom() - 44, 84, 30);
        painter.fill_rounded_rect(cancel_r, 8.0, c.surface.control, Some(c.border.subtle));
        painter.draw_text(
            cancel_r.x + 20,
            cancel_r.y + 8,
            "Cancel",
            c.text.primary,
            FontFace::Sans,
            12.0,
            Some(60),
        );
        painter.fill_rounded_rect(ok_r, 8.0, c.accent.primary, None);
        painter.draw_text(
            ok_r.x + 16,
            ok_r.y + 8,
            ok_label,
            c.accent.foreground,
            FontFace::SansBold,
            12.0,
            Some(64),
        );
        if let Some(alt) = alt_label {
            let alt_r = Rect::new(cancel_r.x - 94, dr.bottom() - 44, 84, 30);
            painter.fill_rounded_rect(alt_r, 8.0, c.surface.control, Some(c.border.strong));
            painter.draw_text(
                alt_r.x + 16,
                alt_r.y + 8,
                alt,
                c.text.primary,
                FontFace::Sans,
                12.0,
                Some(64),
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let (has_menu, has_dlg) = {
            let st = self.shared.borrow();
            (st.context_menu.is_some(), st.dialog.is_some())
        };
        if !has_menu && !has_dlg {
            return EventOutcome::Ignored;
        }
        if let UiEvent::KeyDown {
            keycode: keycode::ESC,
            ..
        } = event
        {
            ctx.emit_command(CommandId::new(CMD_DISMISS_OVERLAY));
            return EventOutcome::StopPropagation;
        }
        if let UiEvent::PointerDown { pos, .. } = event {
            let mut st = self.shared.borrow_mut();
            if let Some(menu) = st.context_menu.clone() {
                let mr = Self::menu_rect(&menu, ctx.bounds);
                if mr.contains(*pos) {
                    let idx = ((pos.y - (mr.y + 6)) / CTX_ROW_H).max(0) as usize;
                    if let Some((cmd_id, _)) = menu.items.get(idx) {
                        let cmd = cmd_id.clone();
                        if cmd != CMD_OPEN_TERMINAL_SIDEBAR && cmd != CMD_EJECT_VOLUME {
                            st.context_menu = None;
                        }
                        ctx.emit_command(CommandId::new(cmd));
                        return EventOutcome::StopPropagation;
                    }
                }
                st.context_menu = None;
                ctx.emit_command(CommandId::new("ui.sync"));
                return EventOutcome::StopPropagation;
            }
            if st.dialog.is_some() {
                let dr = Self::dialog_rect(ctx.bounds);
                if matches!(st.dialog, Some(ActiveDialog::Transfers)) {
                    let close_r = Rect::new(dr.right() - 96, dr.bottom() - 44, 80, 30);
                    if close_r.contains(*pos) {
                        ctx.emit_command(CommandId::new(CMD_DIALOG_CANCEL));
                        return EventOutcome::StopPropagation;
                    }
                    let mut y = dr.y + 46;
                    let ids: Vec<(u64, JobStatus)> = st
                        .transfers
                        .records
                        .iter()
                        .take(5)
                        .map(|r| (r.id, r.status))
                        .collect();
                    for (jid, status) in ids {
                        let btn_r = Rect::new(dr.right() - 78, y + 6, 60, 22);
                        if btn_r.contains(*pos) {
                            match status {
                                JobStatus::Queued | JobStatus::Running => {
                                    st.transfers.cancel(jid);
                                }
                                JobStatus::Failed | JobStatus::Cancelled => {
                                    st.transfers.retry(jid);
                                }
                                JobStatus::Completed => {}
                            }
                            ctx.request_repaint();
                            return EventOutcome::StopPropagation;
                        }
                        y += 38;
                    }
                    return EventOutcome::StopPropagation;
                }
                let ok_r = Rect::new(dr.right() - 104, dr.bottom() - 44, 86, 30);
                let cancel_r = Rect::new(ok_r.x - 94, dr.bottom() - 44, 84, 30);
                let alt_r = Rect::new(cancel_r.x - 94, dr.bottom() - 44, 84, 30);
                if ok_r.contains(*pos) {
                    ctx.emit_command(CommandId::new(CMD_DIALOG_CONFIRM));
                } else if cancel_r.contains(*pos) {
                    ctx.emit_command(CommandId::new(CMD_DIALOG_CANCEL));
                } else if alt_r.contains(*pos) {
                    if let Some(ActiveDialog::Compress {
                        format,
                        output_name,
                        sources,
                        ..
                    }) = st.dialog.as_mut()
                    {
                        let list = ArchiveFormat::creatable_formats();
                        let pos_i = list.iter().position(|f| f == format).unwrap_or(0);
                        *format = list[(pos_i + 1) % list.len()];
                        let base = sources
                            .first()
                            .and_then(|p| p.file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or("archive");
                        *output_name = format!("{base}{}", format.extension());
                        ctx.request_repaint();
                        return EventOutcome::StopPropagation;
                    }
                    ctx.emit_command(CommandId::new(CMD_DIALOG_ALT));
                } else if !dr.contains(*pos) {
                    ctx.emit_command(CommandId::new(CMD_DIALOG_CANCEL));
                }
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let st = self.shared.borrow();
        let role = if st.context_menu.is_some() {
            A11yRole::Menu
        } else {
            A11yRole::Dialog
        };
        Some(A11yNode::new(id.raw(), role, "Files Overlay", bounds))
    }
}
