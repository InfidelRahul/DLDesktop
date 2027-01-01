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
use dl_kit::sdk::geometry::{Point, Rect, Size};
use dl_kit::sdk::icons::{FontFace, IconName, IconVariant};
use dl_kit::sdk::layout::LayoutConstraints;

const KEY_F2: u32 = 60;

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

fn supports_thumb(entry_kind: EntryKind, path: &std::path::Path) -> bool {
    entry_kind == EntryKind::Image
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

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
        env: &Environment,
    ) -> MeasureResult {
        let pref = self.shared.borrow().sidebar_width.clamp(140, 320);
        let policy = env.responsive_policy(Size::new(c.max_w, c.max_h.max(120)));
        let w = if policy.use_sidebar_drawer {
            pref.min((c.max_w * 34 / 100).max(116))
        } else {
            pref.min(policy.sidebar_width_px.max(196))
        };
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
        dl_kit::sdk::ResponsivePolicy::compute(
            Size::new(bounds.width, bounds.height.max(1)),
            120,
            dl_kit::sdk::DensityMode::TouchFirst,
        )
        .file_grid_cols(bounds.width, GRID_CELL_W as u32, 8)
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
                    if matches!(
                        entry.kind,
                        EntryKind::Image
                            | EntryKind::Document
                            | EntryKind::Audio
                            | EntryKind::Video
                    ) {
                        items.push((CMD_PREVIEW.into(), "Quick Preview".into()));
                    }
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
        let mut st = self.shared.borrow_mut();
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
                let vis_entries: Vec<_> = st
                    .entries
                    .iter()
                    .skip(first_vis)
                    .take(max_vis)
                    .cloned()
                    .collect();
                for (offset, entry) in vis_entries.iter().enumerate() {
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
                    let is_drop = st.drop_target_path.as_ref() == Some(&entry.path);
                    if is_drop {
                        painter.fill_rounded_rect(
                            row,
                            8.0,
                            c.accent.primary.with_alpha(64),
                            Some(c.accent.primary),
                        );
                    } else if is_sel {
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
                    let icon_r = Rect::new(row.x + 6, row.y + 7, 22, 22);
                    if !entry.is_archive_entry && supports_thumb(entry.kind, &entry.path) {
                        if let Some(thumb) = st.thumbs.get_or_request(
                            &entry.path,
                            entry.size_bytes,
                            entry.modified_epoch_s,
                            96,
                        ) {
                            painter.draw_image_rgba(icon_r, thumb.width, thumb.height, &thumb.rgba);
                        } else {
                            painter.draw_icon(
                                Rect::new(row.x + 8, row.y + 9, 18, 18),
                                icon_for_kind(entry.kind),
                                IconVariant::Outline,
                                icon_col,
                            );
                        }
                    } else {
                        painter.draw_icon(
                            Rect::new(row.x + 8, row.y + 9, 18, 18),
                            icon_for_kind(entry.kind),
                            IconVariant::Outline,
                            icon_col,
                        );
                    }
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
                let vis_entries: Vec<_> = st
                    .entries
                    .iter()
                    .skip(start)
                    .take(take_n)
                    .cloned()
                    .collect();
                for (offset, entry) in vis_entries.iter().enumerate() {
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
                    let thumb_r =
                        Rect::new(cell.x + 18, cell.y + 10, (GRID_CELL_W - 36) as u32, 46);
                    if !entry.is_archive_entry && supports_thumb(entry.kind, &entry.path) {
                        if let Some(thumb) = st.thumbs.get_or_request(
                            &entry.path,
                            entry.size_bytes,
                            entry.modified_epoch_s,
                            96,
                        ) {
                            painter.draw_image_rgba(
                                thumb_r,
                                thumb.width,
                                thumb.height,
                                &thumb.rgba,
                            );
                        } else {
                            painter.draw_icon(
                                Rect::new(cell.x + (GRID_CELL_W - 36) / 2, cell.y + 16, 36, 36),
                                icon_for_kind(entry.kind),
                                IconVariant::Outline,
                                icon_col,
                            );
                        }
                    } else {
                        painter.draw_icon(
                            Rect::new(cell.x + (GRID_CELL_W - 36) / 2, cell.y + 16, 36, 36),
                            icon_for_kind(entry.kind),
                            IconVariant::Outline,
                            icon_col,
                        );
                    }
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
            UiEvent::TouchDown { slot, pos, .. } => {
                ctx.request_focus = Some(ctx.node);
                let mut st = self.shared.borrow_mut();
                st.last_workspace_rect = ctx.bounds;
                st.context_menu = None;
                st.scroll_momentum.cancel();
                st.touch_scrolling = false;
                st.touch_last_y = pos.y;
                st.touch_last_vy = 0.0;
                let now = st.gesture_clock_ms;
                let _ = st.gesture_arbiter.touch_down(*slot, *pos, now);
                let hit = Self::hit_entry(&st, ctx.bounds, *pos);
                st.touch_tap_idx = hit;
                if let Some(idx) = hit {
                    st.long_press_target = Some((idx, *pos));
                    st.focus_idx = idx;
                } else {
                    st.long_press_target = None;
                }
                EventOutcome::StopPropagation
            }
            UiEvent::TouchMotion { slot, pos } => {
                let mut st = self.shared.borrow_mut();
                st.last_workspace_rect = ctx.bounds;
                let now = st.gesture_clock_ms;
                let dy = st.touch_last_y - pos.y;
                st.touch_last_y = pos.y;
                let g = st.gesture_arbiter.touch_motion(*slot, *pos, now);
                match g {
                    Some(dl_kit::sdk::touch::GestureKind::DragStart { start, current }) => {
                        st.long_press_target = None;
                        st.touch_tap_idx = None;
                        // Horizontal drag from an already-selected item in selection mode starts DnD.
                        let dx = (current.x - start.x).abs();
                        let ady = (current.y - start.y).abs();
                        if st.touch_selection_mode && !st.selected.is_empty() && dx > ady {
                            let srcs = st.selected_sources();
                            let payload = srcs
                                .iter()
                                .map(|p| format!("file://{}", p.to_string_lossy()))
                                .collect::<Vec<_>>()
                                .join("\r\n");
                            st.pending_outgoing_drag =
                                Some(dl_kit::sdk::app::OutgoingDragRequest {
                                    mime_types: vec!["text/uri-list".into()],
                                    payload: payload.as_bytes().to_vec(),
                                    operation: dl_kit::sdk::touch::DragDropOperation::Copy,
                                });
                            st.active_drag =
                                Some(dl_kit::sdk::touch::DragDropSession::begin_with_op(
                                    payload,
                                    "text/uri-list",
                                    (start.x, start.y),
                                    dl_kit::sdk::touch::DragDropOperation::Move,
                                    true,
                                ));
                        } else {
                            st.touch_scrolling = true;
                        }
                    }
                    Some(dl_kit::sdk::touch::GestureKind::Pan { vy, .. }) => {
                        st.long_press_target = None;
                        st.touch_tap_idx = None;
                        if st.active_drag.is_some() {
                            if let Some(ref mut dnd) = st.active_drag {
                                dnd.update_position((pos.x, pos.y));
                            }
                            let hit = Self::hit_entry(&st, ctx.bounds, *pos);
                            let srcs = st.selected_sources();
                            st.drop_target_path = hit
                                .and_then(|i| st.entries.get(i))
                                .filter(|e| e.is_dir && st.validate_drop_dest(&srcs, &e.path))
                                .map(|e| e.path.clone());
                            st.drop_target_secondary =
                                st.split_enabled && pos.x > ctx.bounds.right() - 24;
                            ctx.request_repaint();
                        } else {
                            st.touch_scrolling = true;
                            st.touch_last_vy = -vy;
                            let max_s = st.max_scroll_px(ctx.bounds.height as i32) as f32;
                            let (next, _) = dl_kit::sdk::touch::ScrollMomentum::chain_axis(
                                st.scroll_px as f32,
                                max_s,
                                dy as f32,
                            );
                            st.scroll_px = next.round() as i32;
                            ctx.request_repaint();
                        }
                    }
                    _ => {}
                }
                EventOutcome::Handled
            }
            UiEvent::TouchUp { slot, .. } => {
                let mut open_cmd = false;
                {
                    let mut st = self.shared.borrow_mut();
                    let now = st.gesture_clock_ms;
                    let g = st.gesture_arbiter.touch_up(*slot, now);
                    st.long_press_target = None;
                    if st.active_drag.take().is_some() {
                        if let Some(dest) = st.drop_target_path.take() {
                            match st.complete_drop_to(
                                &dest,
                                dl_kit::sdk::touch::DragDropOperation::Move,
                            ) {
                                Ok(msg) => st.status = msg,
                                Err(err) => st.status = err,
                            }
                        } else if st.drop_target_secondary && st.split_enabled {
                            let dest = st.secondary_dir.clone();
                            match st.complete_drop_to(
                                &dest,
                                dl_kit::sdk::touch::DragDropOperation::Move,
                            ) {
                                Ok(msg) => st.status = msg,
                                Err(err) => st.status = err,
                            }
                        }
                        st.drop_target_secondary = false;
                    } else if st.touch_scrolling {
                        st.touch_scrolling = false;
                        let cfg = st.gesture_arbiter.config();
                        let vy = st.touch_last_vy;
                        st.scroll_momentum.fling(0.0, vy, &cfg);
                        st.touch_last_vy = 0.0;
                    } else if matches!(g, Some(dl_kit::sdk::touch::GestureKind::Tap { .. })) {
                        if let Some(idx) = st.touch_tap_idx.take() {
                            if let Some(entry) = st.entries.get(idx).cloned() {
                                if st.touch_selection_mode {
                                    // Multi-select toggle without accidentally opening file.
                                    if entry.is_archive_entry {
                                        let key = entry.path.to_string_lossy().into_owned();
                                        if !st.selected_archive_paths.remove(&key) {
                                            st.selected_archive_paths.insert(key);
                                        }
                                    } else if !st.selected.remove(&entry.path) {
                                        st.selected.insert(entry.path);
                                    }
                                    if st.selected.is_empty()
                                        && st.selected_archive_paths.is_empty()
                                    {
                                        st.touch_selection_mode = false;
                                    }
                                    st.update_inspector();
                                } else {
                                    st.selected.clear();
                                    st.selected_archive_paths.clear();
                                    if entry.is_archive_entry {
                                        st.selected_archive_paths
                                            .insert(entry.path.to_string_lossy().into_owned());
                                    } else {
                                        st.selected.insert(entry.path);
                                    }
                                    st.focus_idx = idx;
                                    st.update_inspector();
                                    open_cmd = true;
                                }
                            }
                        }
                    }
                    st.touch_tap_idx = None;
                }
                if open_cmd {
                    ctx.emit_command(CommandId::new(CMD_OPEN));
                } else {
                    ctx.emit_command(CommandId::new("ui.sync"));
                }
                EventOutcome::StopPropagation
            }
            UiEvent::TouchCancel { .. } | UiEvent::PointerCancel => {
                self.shared.borrow_mut().cancel_touch_and_drag();
                ctx.request_repaint();
                EventOutcome::Cancelled
            }
            UiEvent::Scroll { dy, .. } => {
                let mut st = self.shared.borrow_mut();
                st.last_workspace_rect = ctx.bounds;
                let max_s = st.max_scroll_px(ctx.bounds.height as i32) as f32;
                let prev = st.scroll_px;
                let (next, rem) =
                    dl_kit::sdk::touch::ScrollMomentum::chain_axis(prev as f32, max_s, *dy);
                st.scroll_px = next.round() as i32;
                ctx.request_repaint();
                if rem.abs() > 0.0 && st.scroll_px == prev {
                    EventOutcome::Ignored
                } else {
                    EventOutcome::StopPropagation
                }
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
        let mut st = self.shared.borrow_mut();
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

        let Some(meta) = st.inspector_meta.clone() else {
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

        if supports_thumb(meta.kind, &meta.path) {
            let preview_r = Rect::new(
                bounds.x + 12,
                y,
                bounds.width.saturating_sub(24).min(196),
                112,
            );
            if let Some(thumb) =
                st.thumbs
                    .get_or_request(&meta.path, meta.size_bytes, meta.modified_epoch_s, 256)
            {
                painter.fill_rounded_rect(preview_r, 8.0, c.surface.canvas, Some(c.border.subtle));
                painter.draw_image_rgba(preview_r, thumb.width, thumb.height, &thumb.rgba);
                y += 120;
            }
        }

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
        let Some(ref menu) = st.context_menu else {
            return;
        };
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
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if self.shared.borrow().context_menu.is_none() {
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
        }
        EventOutcome::StopPropagation
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Menu,
            "Context Menu",
            bounds,
        ))
    }
}

/// Interactive secondary dual-pane view rendered when Split View is enabled.
pub struct FilesSecondaryPaneComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl Component for FilesSecondaryPaneComponent {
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
        let w = (c.max_w / 3).clamp(180, 320).min(c.max_w);
        MeasureResult::new(w, c.max_h.max(120))
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        let border = if st.drop_target_secondary {
            c.accent.primary
        } else {
            c.border.subtle
        };
        painter.fill_rounded_rect(bounds, 10.0, c.surface.canvas, Some(border));
        painter.push_clip(bounds);

        let hdr = Rect::new(
            bounds.x + 1,
            bounds.y + 1,
            bounds.width.saturating_sub(2),
            30,
        );
        painter.fill_rect(hdr, c.surface.sidebar);
        let dir_name = st
            .secondary_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("/");
        painter.draw_text(
            hdr.x + 10,
            hdr.y + 8,
            &format!("Pane 2: {dir_name}"),
            c.text.primary,
            FontFace::SansBold,
            11.5,
            Some(hdr.width.saturating_sub(48)),
        );
        painter.draw_text(
            hdr.right() - 32,
            hdr.y + 8,
            "Up",
            c.accent.ink,
            FontFace::SansBold,
            11.0,
            Some(28),
        );

        let mut y = hdr.bottom() + 4;
        for entry in &st.secondary_entries {
            if y + 26 > bounds.bottom() {
                break;
            }
            let row = Rect::new(bounds.x + 4, y, bounds.width.saturating_sub(8), 24);
            if st.secondary_selected.as_ref() == Some(&entry.path) {
                painter.fill_rounded_rect(row, 6.0, c.accent.soft, Some(c.accent.primary));
            }
            painter.draw_icon(
                Rect::new(row.x + 6, row.y + 4, 16, 16),
                icon_for_kind(entry.kind),
                IconVariant::Outline,
                if entry.is_dir {
                    c.accent.primary
                } else {
                    c.text.secondary
                },
            );
            painter.draw_text(
                row.x + 26,
                row.y + 5,
                &entry.name,
                c.text.primary,
                FontFace::Sans,
                11.5,
                Some(row.width.saturating_sub(32)),
            );
            y += 26;
        }
        painter.restore();
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::Drag(DragEvent::Enter { mime_type, .. }) => {
                let mut st = self.shared.borrow_mut();
                st.drop_target_secondary = mime_type == "text/uri-list";
                ctx.request_repaint();
                return EventOutcome::StopPropagation;
            }
            UiEvent::Drag(DragEvent::Leave) => {
                self.shared.borrow_mut().drop_target_secondary = false;
                ctx.request_repaint();
                return EventOutcome::StopPropagation;
            }
            UiEvent::Drag(DragEvent::Drop {
                mime_type, payload, ..
            }) if mime_type == "text/uri-list" => {
                let mut st = self.shared.borrow_mut();
                st.drop_target_secondary = false;
                let srcs: Vec<PathBuf> = payload
                    .lines()
                    .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
                    .map(|l| PathBuf::from(l.trim().strip_prefix("file://").unwrap_or(l.trim())))
                    .collect();
                let dest = st.secondary_dir.clone();
                if st.validate_drop_dest(&srcs, &dest) {
                    st.transfers.enqueue(crate::tasks::TransferSpec::Copy {
                        sources: srcs,
                        dest_dir: dest,
                        policy: crate::fs_ops::ConflictPolicy::KeepBoth,
                    });
                    st.status = "Copying dropped item(s) to Pane 2".into();
                } else {
                    st.status = "Invalid drop destination".into();
                }
                ctx.emit_command(CommandId::new("ui.sync"));
                return EventOutcome::StopPropagation;
            }
            UiEvent::TouchCancel { .. } | UiEvent::PointerCancel => {
                self.shared.borrow_mut().drop_target_secondary = false;
                ctx.request_repaint();
                return EventOutcome::Cancelled;
            }
            UiEvent::TouchDown { pos, .. } => {
                if pos.y <= ctx.bounds.y + 31 && pos.x >= ctx.bounds.right() - 40 {
                    ctx.emit_command(CommandId::new(CMD_SPLIT_PARENT));
                    return EventOutcome::StopPropagation;
                }
                let rel_y = pos.y - (ctx.bounds.y + 35);
                if rel_y >= 0 {
                    let idx = (rel_y / 26) as usize;
                    let mut st = self.shared.borrow_mut();
                    if let Some(entry) = st.secondary_entries.get(idx).cloned() {
                        if entry.is_dir {
                            st.secondary_dir = entry.path;
                            st.secondary_selected = None;
                            st.reload();
                        } else {
                            st.secondary_selected = Some(entry.path);
                        }
                        ctx.emit_command(CommandId::new("ui.sync"));
                        return EventOutcome::StopPropagation;
                    }
                }
            }
            _ => {}
        }
        if let UiEvent::PointerDown {
            pos,
            click_count,
            button: PointerButton::Primary,
            ..
        } = event
        {
            if pos.y <= ctx.bounds.y + 31 && pos.x >= ctx.bounds.right() - 40 {
                ctx.emit_command(CommandId::new(CMD_SPLIT_PARENT));
                return EventOutcome::StopPropagation;
            }
            let rel_y = pos.y - (ctx.bounds.y + 35);
            if rel_y >= 0 {
                let idx = (rel_y / 26) as usize;
                let mut st = self.shared.borrow_mut();
                if let Some(entry) = st.secondary_entries.get(idx).cloned() {
                    if *click_count >= 2 && entry.is_dir {
                        st.secondary_dir = entry.path;
                        st.secondary_selected = None;
                        st.reload();
                    } else {
                        st.secondary_selected = Some(entry.path);
                    }
                    ctx.emit_command(CommandId::new("ui.sync"));
                    return EventOutcome::StopPropagation;
                }
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::List,
            "Secondary Pane",
            bounds,
        ))
    }
}

/// Modal HLG scrim container that centers its single `ModalSurface` dialog
/// child, traps modal scope, dismisses on outside click or `Escape`, and
/// passes all interior pointer/key/IME events straight to real DLKit controls.
pub struct FilesModalBackdropComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl Component for FilesModalBackdropComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn is_modal_scope(&self) -> bool {
        true
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::None
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w, c.max_h)
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        children
            .iter()
            .map(|ch| {
                let w = ch
                    .size
                    .width
                    .clamp(280, 480)
                    .min(bounds.width.saturating_sub(24));
                let h = ch
                    .size
                    .height
                    .clamp(140, 480)
                    .min(bounds.height.saturating_sub(24));
                Rect::new(
                    bounds.x + (bounds.width as i32 - w as i32) / 2,
                    bounds.y + (bounds.height as i32 - h as i32) / 2,
                    w,
                    h,
                )
            })
            .collect()
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        painter.fill_rect(bounds, c.surface.canvas.with_alpha(132));
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase == EventPhase::Bubble {
            if let UiEvent::KeyDown {
                keycode: keycode::ESC,
                ..
            } = event
            {
                ctx.emit_command(CommandId::new(CMD_DIALOG_CANCEL));
                return EventOutcome::StopPropagation;
            }
            return EventOutcome::Ignored;
        }
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::KeyDown {
                keycode: keycode::ESC,
                ..
            } => {
                ctx.emit_command(CommandId::new(CMD_DIALOG_CANCEL));
                EventOutcome::StopPropagation
            }
            UiEvent::PointerDown { .. } => {
                ctx.emit_command(CommandId::new(CMD_DIALOG_CANCEL));
                EventOutcome::StopPropagation
            }
            _ => EventOutcome::StopPropagation,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let label = match self.shared.borrow().dialog.as_ref() {
            Some(ActiveDialog::NewFolder { .. }) => "New Folder Dialog",
            Some(ActiveDialog::NewFile { .. }) => "New File Dialog",
            Some(ActiveDialog::Rename { .. }) => "Rename Dialog",
            Some(ActiveDialog::Password { .. }) => "Archive Password Dialog",
            Some(ActiveDialog::Compress { .. }) => "Compress Archive Dialog",
            Some(ActiveDialog::ExtractConflict { .. }) => "Extraction Conflict Dialog",
            Some(ActiveDialog::ConfirmPermanentDelete { .. }) => "Delete Permanently Dialog",
            Some(ActiveDialog::ConfirmUnmount { .. }) => "Eject Volume Dialog",
            Some(ActiveDialog::Properties { .. }) => "Properties Dialog",
            Some(ActiveDialog::Preview { .. }) => "Preview Dialog",
            Some(ActiveDialog::Transfers) => "Transfers Dialog",
            Some(ActiveDialog::ErrorNotice { .. }) => "Error Dialog",
            None => "Dialog Backdrop",
        };
        Some(A11yNode::new(id.raw(), A11yRole::Dialog, label, bounds))
    }
}

/// Renders decoded RGBA thumbnail preview inside `ActiveDialog::Preview`.
pub struct FilesPreviewImageComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl Component for FilesPreviewImageComponent {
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
        MeasureResult::new(c.max_w.min(400), 170)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let mut st = self.shared.borrow_mut();
        let meta = match st.dialog.as_ref() {
            Some(ActiveDialog::Preview { meta, .. }) => meta.clone(),
            _ => return,
        };
        painter.fill_rounded_rect(bounds, 8.0, c.surface.canvas, Some(c.border.subtle));
        if supports_thumb(meta.kind, &meta.path) {
            if let Some(thumb) =
                st.thumbs
                    .get_or_request(&meta.path, meta.size_bytes, meta.modified_epoch_s, 320)
            {
                let inner = Rect::new(
                    bounds.x + 4,
                    bounds.y + 4,
                    bounds.width.saturating_sub(8),
                    bounds.height.saturating_sub(8),
                );
                painter.draw_image_rgba(inner, thumb.width, thumb.height, &thumb.rgba);
                return;
            }
        }
        painter.draw_text(
            bounds.x + 16,
            bounds.y + 76,
            "Preview decoding or unavailable for this format — use Open to view externally.",
            c.text.tertiary,
            FontFace::Sans,
            11.5,
            Some(bounds.width.saturating_sub(32)),
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::Card,
            "File Preview Image",
            bounds,
        ))
    }
}

/// Interactive transfer manager rows (progress, cancel, retry) inside `ActiveDialog::Transfers`.
pub struct FilesTransfersPanelComponent {
    pub shared: Rc<RefCell<FilesState>>,
}

impl Component for FilesTransfersPanelComponent {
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
        let count = self.shared.borrow().transfers.records.len().clamp(1, 5) as u32;
        MeasureResult::new(c.max_w.min(420), count * 42 + 8)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let st = self.shared.borrow();
        if st.transfers.records.is_empty() {
            painter.draw_text(
                bounds.x + 4,
                bounds.y + 12,
                "No active or recent transfers.",
                c.text.tertiary,
                FontFace::Sans,
                12.0,
                Some(bounds.width.saturating_sub(8)),
            );
            return;
        }
        let mut y = bounds.y + 2;
        for rec in st.transfers.records.iter().take(5) {
            let tag = match rec.status {
                JobStatus::Queued => "Queued",
                JobStatus::Running => "Running",
                JobStatus::Completed => "Done",
                JobStatus::Cancelled => "Cancelled",
                JobStatus::Failed => "Failed",
            };
            painter.draw_text(
                bounds.x + 2,
                y,
                &format!("{} — {} ({}%)", rec.title, tag, rec.progress_pct),
                c.text.primary,
                FontFace::SansBold,
                11.5,
                Some(bounds.width.saturating_sub(76)),
            );
            painter.draw_text(
                bounds.x + 2,
                y + 16,
                &rec.detail,
                c.text.secondary,
                FontFace::Sans,
                10.5,
                Some(bounds.width.saturating_sub(76)),
            );
            let bar_bg = Rect::new(bounds.x + 2, y + 32, bounds.width.saturating_sub(80), 4);
            painter.fill_rounded_rect(bar_bg, 2.0, c.surface.control, None);
            let fill_w = bar_bg.width * u32::from(rec.progress_pct.min(100)) / 100;
            if fill_w > 0 {
                painter.fill_rounded_rect(
                    Rect::new(bar_bg.x, bar_bg.y, fill_w, 4),
                    2.0,
                    c.accent.primary,
                    None,
                );
            }
            let action_lbl = match rec.status {
                JobStatus::Queued | JobStatus::Running => Some("Cancel"),
                JobStatus::Failed | JobStatus::Cancelled => Some("Retry"),
                JobStatus::Completed => None,
            };
            if let Some(lbl) = action_lbl {
                let btn_r = Rect::new(bounds.right() - 66, y + 6, 62, 24);
                painter.fill_rounded_rect(btn_r, 6.0, c.surface.control, Some(c.border.subtle));
                painter.draw_text(
                    btn_r.x + 12,
                    btn_r.y + 6,
                    lbl,
                    c.text.primary,
                    FontFace::Sans,
                    10.5,
                    Some(48),
                );
            }
            y += 42;
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        if let UiEvent::PointerDown { pos, .. } = event {
            let mut st = self.shared.borrow_mut();
            let ids: Vec<(u64, JobStatus)> = st
                .transfers
                .records
                .iter()
                .take(5)
                .map(|r| (r.id, r.status))
                .collect();
            let mut y = ctx.bounds.y + 2;
            for (jid, status) in ids {
                let btn_r = Rect::new(ctx.bounds.right() - 66, y + 6, 62, 24);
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
                y += 42;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        Some(A11yNode::new(
            id.raw(),
            A11yRole::List,
            "Active Transfers",
            bounds,
        ))
    }
}
