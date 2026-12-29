//! Event-driven window lifecycle, stacking, focus history, and workspace model.
//!
//! Pure state machine with zero Wayland/Android/Smithay imports so every state
//! transition and disconnect edge case can be tested directly on the host.

use std::collections::BTreeMap;

use crate::geometry::{Rect, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkspaceId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRole {
    Toplevel,
    Popup { parent: WindowId },
    Layer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowState {
    Created,
    Mapped,
    Minimized,
    Maximized,
    Fullscreen,
    Closed,
}

impl WindowState {
    pub const fn is_visible(self) -> bool {
        matches!(self, Self::Mapped | Self::Maximized | Self::Fullscreen)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRecord {
    pub id: WindowId,
    pub role: WindowRole,
    pub title: String,
    pub app_id: String,
    pub workspace: WorkspaceId,
    pub state: WindowState,
    pub geometry: Rect,
    /// Saved floating geometry restored when leaving Maximized or Fullscreen.
    pub restore_geometry: Option<Rect>,
    pub min_size: Size,
    pub max_size: Option<Size>,
    pub always_on_top: bool,
    pub focused: bool,
    pub pending_configure_serial: Option<u32>,
    pub last_acked_serial: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WmError {
    UnknownWindow(WindowId),
    UnknownWorkspace(WorkspaceId),
    InvalidTransition {
        id: WindowId,
        from: WindowState,
        action: &'static str,
    },
    CannotRemoveLastWorkspace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
}

pub struct WindowManager {
    next_window_id: u64,
    next_workspace_id: u32,
    next_serial: u32,
    active_workspace: WorkspaceId,
    workspaces: Vec<Workspace>,
    windows: BTreeMap<WindowId, WindowRecord>,
    /// Stacking order per desktop: index 0 = bottom, last = top.
    z_order: Vec<WindowId>,
    /// Most-recently-focused history: last = current/most recent.
    focus_history: Vec<WindowId>,
}

impl Default for WindowManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowManager {
    pub fn new() -> Self {
        let initial_ws = WorkspaceId(1);
        Self {
            next_window_id: 1,
            next_workspace_id: 2,
            next_serial: 1,
            active_workspace: initial_ws,
            workspaces: vec![Workspace {
                id: initial_ws,
                name: String::from("Workspace 1"),
            }],
            windows: BTreeMap::new(),
            z_order: Vec::new(),
            focus_history: Vec::new(),
        }
    }

    pub fn active_workspace(&self) -> WorkspaceId {
        self.active_workspace
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub fn add_workspace(&mut self, name: impl Into<String>) -> WorkspaceId {
        let id = WorkspaceId(self.next_workspace_id);
        self.next_workspace_id += 1;
        self.workspaces.push(Workspace {
            id,
            name: name.into(),
        });
        id
    }

    pub fn switch_workspace(&mut self, id: WorkspaceId) -> Result<(), WmError> {
        if !self.workspaces.iter().any(|w| w.id == id) {
            return Err(WmError::UnknownWorkspace(id));
        }
        if self.active_workspace == id {
            return Ok(());
        }
        self.active_workspace = id;
        self.recompute_focus();
        Ok(())
    }

    pub fn remove_workspace(&mut self, id: WorkspaceId) -> Result<(), WmError> {
        if self.workspaces.len() <= 1 {
            return Err(WmError::CannotRemoveLastWorkspace);
        }
        let Some(pos) = self.workspaces.iter().position(|w| w.id == id) else {
            return Err(WmError::UnknownWorkspace(id));
        };
        let fallback = self.workspaces[if pos == 0 { 1 } else { pos - 1 }].id;
        for w in self.windows.values_mut() {
            if w.workspace == id {
                w.workspace = fallback;
            }
        }
        self.workspaces.remove(pos);
        if self.active_workspace == id {
            self.active_workspace = fallback;
        }
        self.recompute_focus();
        Ok(())
    }

    pub fn create_window(
        &mut self,
        role: WindowRole,
        app_id: impl Into<String>,
        title: impl Into<String>,
        geometry: Rect,
    ) -> WindowId {
        let id = WindowId(self.next_window_id);
        self.next_window_id += 1;
        let record = WindowRecord {
            id,
            role,
            title: title.into(),
            app_id: app_id.into(),
            workspace: self.active_workspace,
            state: WindowState::Created,
            geometry,
            restore_geometry: None,
            min_size: Size::new(200, 140),
            max_size: None,
            always_on_top: false,
            focused: false,
            pending_configure_serial: None,
            last_acked_serial: 0,
        };
        self.windows.insert(id, record);
        id
    }

    pub fn window(&self, id: WindowId) -> Option<&WindowRecord> {
        self.windows.get(&id)
    }

    pub fn all_windows(&self) -> Vec<WindowRecord> {
        self.windows.values().cloned().collect()
    }

    /// Stacking order bottom-to-top (index 0 = bottom, last = top).
    pub fn z_order(&self) -> &[WindowId] {
        &self.z_order
    }

    pub fn windows_on_active_workspace(&self) -> Vec<&WindowRecord> {
        self.z_order
            .iter()
            .filter_map(|id| self.windows.get(id))
            .filter(|w| w.workspace == self.active_workspace && w.state.is_visible())
            .collect()
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.focus_history
            .last()
            .copied()
            .filter(|id| self.windows.get(id).is_some_and(|w| w.focused))
    }

    pub fn issue_configure(&mut self, id: WindowId, geometry: Rect) -> Result<u32, WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1).max(1);
        w.geometry = geometry;
        w.pending_configure_serial = Some(serial);
        Ok(serial)
    }

    pub fn ack_configure(&mut self, id: WindowId, serial: u32) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        w.last_acked_serial = serial;
        if w.pending_configure_serial == Some(serial) {
            w.pending_configure_serial = None;
        }
        Ok(())
    }

    pub fn set_metadata(
        &mut self,
        id: WindowId,
        title: Option<String>,
        app_id: Option<String>,
    ) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if let Some(t) = title {
            w.title = t;
        }
        if let Some(a) = app_id {
            w.app_id = a;
        }
        Ok(())
    }

    pub fn map_window(&mut self, id: WindowId) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "map",
            });
        }
        w.state = WindowState::Mapped;
        if !self.z_order.contains(&id) {
            self.z_order.push(id);
        }
        self.raise_internal(id);
        self.focus_window(id)
    }

    pub fn focus_window(&mut self, id: WindowId) -> Result<(), WmError> {
        let (ws, state) = {
            let w = self.windows.get(&id).ok_or(WmError::UnknownWindow(id))?;
            (w.workspace, w.state)
        };
        if state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: state,
                action: "focus",
            });
        }
        if state == WindowState::Minimized {
            self.restore_window(id)?;
        }
        if ws != self.active_workspace {
            self.active_workspace = ws;
        }
        self.raise_internal(id);
        self.focus_history.retain(|&x| x != id);
        self.focus_history.push(id);
        for (&wid, rec) in self.windows.iter_mut() {
            rec.focused = wid == id;
        }
        Ok(())
    }

    pub fn minimize_window(&mut self, id: WindowId) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "minimize",
            });
        }
        if matches!(w.state, WindowState::Mapped) {
            w.restore_geometry = Some(w.geometry);
        }
        w.state = WindowState::Minimized;
        w.focused = false;
        self.recompute_focus();
        Ok(())
    }

    pub fn maximize_window(&mut self, id: WindowId, target_bounds: Rect) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "maximize",
            });
        }
        if w.restore_geometry.is_none() {
            w.restore_geometry = Some(w.geometry);
        }
        w.geometry = target_bounds;
        w.state = WindowState::Maximized;
        self.focus_window(id)
    }

    pub fn set_fullscreen(&mut self, id: WindowId, output_bounds: Rect) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "fullscreen",
            });
        }
        if w.restore_geometry.is_none() {
            w.restore_geometry = Some(w.geometry);
        }
        w.geometry = output_bounds;
        w.state = WindowState::Fullscreen;
        self.focus_window(id)
    }

    pub fn restore_window(&mut self, id: WindowId) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "restore",
            });
        }
        if let Some(prev) = w.restore_geometry.take() {
            w.geometry = prev;
        }
        w.state = WindowState::Mapped;
        if !self.z_order.contains(&id) {
            self.z_order.push(id);
        }
        self.focus_window(id)
    }

    pub fn move_resize(&mut self, id: WindowId, rect: Rect) -> Result<Rect, WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "move_resize",
            });
        }
        let mut width = rect.width.max(w.min_size.width);
        let mut height = rect.height.max(w.min_size.height);
        if let Some(max) = w.max_size {
            if max.width > 0 {
                width = width.min(max.width);
            }
            if max.height > 0 {
                height = height.min(max.height);
            }
        }
        let clamped = Rect::new(rect.x, rect.y, width, height);
        w.geometry = clamped;
        if w.state != WindowState::Mapped {
            w.state = WindowState::Mapped;
            w.restore_geometry = None;
        }
        Ok(clamped)
    }

    pub fn move_to_workspace(&mut self, id: WindowId, ws: WorkspaceId) -> Result<(), WmError> {
        if !self.workspaces.iter().any(|w| w.id == ws) {
            return Err(WmError::UnknownWorkspace(ws));
        }
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        if w.state == WindowState::Closed {
            return Err(WmError::InvalidTransition {
                id,
                from: w.state,
                action: "move_workspace",
            });
        }
        w.workspace = ws;
        w.focused = ws == self.active_workspace && w.focused;
        self.recompute_focus();
        Ok(())
    }

    pub fn set_always_on_top(&mut self, id: WindowId, pinned: bool) -> Result<(), WmError> {
        let w = self
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))?;
        w.always_on_top = pinned;
        self.recompute_z_layers();
        Ok(())
    }

    /// Removes a closed or disconnected window (and any attached popups) cleanly.
    pub fn close_window(&mut self, id: WindowId) -> Vec<WindowId> {
        let mut doomed = vec![id];
        for (&wid, rec) in &self.windows {
            if let WindowRole::Popup { parent } = rec.role {
                if parent == id {
                    doomed.push(wid);
                }
            }
        }
        for wid in &doomed {
            self.windows.remove(wid);
            self.z_order.retain(|x| x != wid);
            self.focus_history.retain(|x| x != wid);
        }
        self.recompute_focus();
        doomed
    }

    fn raise_internal(&mut self, id: WindowId) {
        self.z_order.retain(|&x| x != id);
        self.z_order.push(id);
        self.recompute_z_layers();
    }

    fn recompute_z_layers(&mut self) {
        let mut normal = Vec::with_capacity(self.z_order.len());
        let mut top = Vec::new();
        for &id in &self.z_order {
            if self.windows.get(&id).is_some_and(|w| w.always_on_top) {
                top.push(id);
            } else {
                normal.push(id);
            }
        }
        normal.extend(top);
        self.z_order = normal;
    }

    fn recompute_focus(&mut self) {
        let target = self
            .focus_history
            .iter()
            .rev()
            .copied()
            .find(|id| {
                self.windows
                    .get(id)
                    .is_some_and(|w| w.workspace == self.active_workspace && w.state.is_visible())
            })
            .or_else(|| {
                self.z_order.iter().rev().copied().find(|id| {
                    self.windows.get(id).is_some_and(|w| {
                        w.workspace == self.active_workspace && w.state.is_visible()
                    })
                })
            });
        for (&wid, rec) in self.windows.iter_mut() {
            rec.focused = Some(wid) == target;
        }
        if let Some(tid) = target {
            self.focus_history.retain(|&x| x != tid);
            self.focus_history.push(tid);
        }
    }
}
