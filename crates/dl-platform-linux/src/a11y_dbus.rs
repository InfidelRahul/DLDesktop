// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real Linux AT-SPI2 DBus accessibility bridge (`org.a11y.Bus`,
//! `org.a11y.atspi.{Accessible,Component,Action,Value,Text}`) and DBus-first
//! `org.freedesktop.Notifications` adapter built on pure-Rust `zbus 5`.
//!
//! Degrades honestly with `ServiceError::Unsupported` whenever no live DBus
//! daemon accepts connections.

use std::collections::{HashMap, HashSet};
use std::env;
use std::path::Path;
use std::sync::{Arc, Mutex};

use dl_core::Rect;
use dl_kit::a11y::{A11yNode, A11yRole, A11yTree};
use dl_kit::runtime::services::{
    A11yBridge, NotificationRequest, NotificationService, ServiceError, ServiceResult,
};
use zbus::blocking::Connection;
use zbus::interface;
use zbus::zvariant::ObjectPath;
use zbus::Address;

fn obj_path(path: &str) -> ObjectPath<'static> {
    ObjectPath::try_from(path.to_owned()).unwrap_or_else(|_| {
        ObjectPath::from_static_str("/org/a11y/atspi/null").expect("valid static path")
    })
}

/// Maps every DLKit `A11yRole` to canonical AT-SPI2 `AtspiRole` numeric codes.
pub const fn map_a11y_role(role: A11yRole) -> u32 {
    match role {
        A11yRole::Window => 68,      // ATSPI_ROLE_WINDOW
        A11yRole::Button => 43,      // ATSPI_ROLE_PUSH_BUTTON
        A11yRole::Switch => 61,      // ATSPI_ROLE_TOGGLE_BUTTON
        A11yRole::Checkbox => 7,     // ATSPI_ROLE_CHECK_BOX
        A11yRole::Radio => 44,       // ATSPI_ROLE_RADIO_BUTTON
        A11yRole::Tab => 36,         // ATSPI_ROLE_PAGE_TAB
        A11yRole::TabList => 37,     // ATSPI_ROLE_PAGE_TAB_LIST
        A11yRole::Slider => 51,      // ATSPI_ROLE_SLIDER
        A11yRole::Stepper => 52,     // ATSPI_ROLE_SPIN_BUTTON
        A11yRole::Select => 11,      // ATSPI_ROLE_COMBO_BOX
        A11yRole::List => 30,        // ATSPI_ROLE_LIST
        A11yRole::ListItem => 31,    // ATSPI_ROLE_LIST_ITEM
        A11yRole::Table => 55,       // ATSPI_ROLE_TABLE
        A11yRole::Row => 89,         // ATSPI_ROLE_TABLE_ROW
        A11yRole::Cell => 56,        // ATSPI_ROLE_TABLE_CELL
        A11yRole::TextInput => 77,   // ATSPI_ROLE_ENTRY
        A11yRole::TextArea => 60,    // ATSPI_ROLE_TEXT
        A11yRole::Dialog => 16,      // ATSPI_ROLE_DIALOG
        A11yRole::Popover => 104,    // ATSPI_ROLE_PANEL / popover
        A11yRole::Menu => 32,        // ATSPI_ROLE_MENU
        A11yRole::MenuItem => 33,    // ATSPI_ROLE_MENU_ITEM
        A11yRole::Tooltip => 62,     // ATSPI_ROLE_TOOL_TIP
        A11yRole::ProgressBar => 42, // ATSPI_ROLE_PROGRESS_BAR
        A11yRole::Status => 53,      // ATSPI_ROLE_STATUS_BAR
        A11yRole::Alert => 2,        // ATSPI_ROLE_ALERT
        A11yRole::Heading => 82,     // ATSPI_ROLE_HEADING
        A11yRole::Label => 29,       // ATSPI_ROLE_LABEL
        A11yRole::Card => 38,        // ATSPI_ROLE_PANEL
        A11yRole::Navigation => 106, // ATSPI_ROLE_LANDMARK
        A11yRole::Toolbar => 63,     // ATSPI_ROLE_TOOL_BAR
    }
}

/// AT-SPI2 state bitmask (`[low_word, high_word]`) matching `AtspiStateType`.
pub fn encode_state_bits(node: &A11yNode) -> Vec<u32> {
    let mut low = 0u32;
    // ENABLED (7), SENSITIVE (22), SHOWING (25), VISIBLE (29)
    if !node.disabled {
        low |= (1 << 7) | (1 << 22);
    }
    low |= (1 << 25) | (1 << 29);
    if node.focused {
        low |= 1 << 11; // FOCUSED
    }
    if node.checked == Some(true) {
        low |= 1 << 3; // CHECKED
    }
    vec![low, 0]
}

/// Compact serializable snapshot row exported to AT-SPI2 / screen readers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtspiNodeRecord {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub child_ids: Vec<u64>,
    pub index_in_parent: u32,
    pub role_code: u32,
    pub name: String,
    pub description: String,
    pub value_text: String,
    pub bounds: Rect,
    pub focused: bool,
    pub disabled: bool,
    pub editable: bool,
    pub state_bits: Vec<u32>,
    pub caret_offset: i32,
    pub selection: Option<(i32, i32)>,
    pub has_action: bool,
    pub is_text: bool,
    pub is_value: bool,
}

impl AtspiNodeRecord {
    pub fn from_node(n: &A11yNode) -> Self {
        let has_action = n.action_command.is_some()
            || matches!(
                n.role,
                A11yRole::Button
                    | A11yRole::Switch
                    | A11yRole::Checkbox
                    | A11yRole::Radio
                    | A11yRole::Tab
                    | A11yRole::MenuItem
            );
        let is_text = n.editable
            || matches!(
                n.role,
                A11yRole::TextInput | A11yRole::TextArea | A11yRole::Label | A11yRole::Heading
            );
        let is_value = matches!(
            n.role,
            A11yRole::Slider | A11yRole::Stepper | A11yRole::ProgressBar
        );
        let mut state_bits = encode_state_bits(n);
        if n.editable {
            state_bits[0] |= 1 << 6; // ATSPI_STATE_EDITABLE
        }
        Self {
            id: n.id,
            parent_id: n.parent_id,
            child_ids: n.child_ids.clone(),
            index_in_parent: n.index_in_parent,
            role_code: map_a11y_role(n.role),
            name: n.label.clone(),
            description: n.description.clone().unwrap_or_default(),
            value_text: n.value_text.clone().unwrap_or_default(),
            bounds: n.bounds,
            focused: n.focused,
            disabled: n.disabled,
            editable: n.editable,
            state_bits,
            caret_offset: n.caret_offset.unwrap_or(0) as i32,
            selection: n.selection.map(|(a, b)| (a as i32, b as i32)),
            has_action,
            is_text,
            is_value,
        }
    }

    pub fn interfaces(&self) -> Vec<String> {
        let mut out = vec![
            "org.a11y.atspi.Accessible".to_owned(),
            "org.a11y.atspi.Component".to_owned(),
        ];
        if self.has_action {
            out.push("org.a11y.atspi.Action".to_owned());
        }
        if self.is_text {
            out.push("org.a11y.atspi.Text".to_owned());
        }
        if self.is_value {
            out.push("org.a11y.atspi.Value".to_owned());
        }
        out
    }
}

/// Queued text edit originating from an AT-SPI2 client (`org.a11y.atspi.Text`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtspiTextEdit {
    SetText { node_id: u64, text: String },
    SetCaret { node_id: u64, offset: i32 },
    SetSelection { node_id: u64, start: i32, end: i32 },
}

/// Semantic delta between two published `A11yTree` snapshots used to emit
/// genuine AT-SPI2 `ChildrenChanged`, `StateChanged`, and `TextChanged` signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtspiDiffEvent {
    ChildAdded {
        parent_path: String,
        index: i32,
        child_path: String,
    },
    ChildRemoved {
        parent_path: String,
        index: i32,
        child_path: String,
    },
    StateChanged {
        path: String,
        state: &'static str,
        value: i32,
    },
    TextChanged {
        path: String,
        text: String,
    },
}

/// Computes AT-SPI2 lifecycle and state deltas between `prev` and `next`.
pub fn diff_atspi_snapshots(
    window_id: u64,
    prev: &HashMap<u64, AtspiNodeRecord>,
    next: &[AtspiNodeRecord],
) -> Vec<AtspiDiffEvent> {
    let mut events = Vec::new();
    let win_path = format!("/org/a11y/atspi/accessible/w{window_id}");
    let next_map: HashMap<u64, &AtspiNodeRecord> = next.iter().map(|r| (r.id, r)).collect();

    for (id, old) in prev {
        if !next_map.contains_key(id) {
            let parent_path = old
                .parent_id
                .map(|pid| format!("{win_path}/n{pid}"))
                .unwrap_or_else(|| win_path.clone());
            events.push(AtspiDiffEvent::ChildRemoved {
                parent_path,
                index: old.index_in_parent as i32,
                child_path: format!("{win_path}/n{id}"),
            });
        }
    }
    for rec in next {
        let path = format!("{win_path}/n{}", rec.id);
        match prev.get(&rec.id) {
            None => {
                let parent_path = rec
                    .parent_id
                    .map(|pid| format!("{win_path}/n{pid}"))
                    .unwrap_or_else(|| win_path.clone());
                events.push(AtspiDiffEvent::ChildAdded {
                    parent_path,
                    index: rec.index_in_parent as i32,
                    child_path: path,
                });
            }
            Some(old) => {
                if old.focused != rec.focused {
                    events.push(AtspiDiffEvent::StateChanged {
                        path: path.clone(),
                        state: "focused",
                        value: i32::from(rec.focused),
                    });
                }
                if old.disabled != rec.disabled {
                    events.push(AtspiDiffEvent::StateChanged {
                        path: path.clone(),
                        state: "enabled",
                        value: i32::from(!rec.disabled),
                    });
                }
                let old_checked = (old.state_bits[0] & (1 << 3)) != 0;
                let new_checked = (rec.state_bits[0] & (1 << 3)) != 0;
                if old_checked != new_checked {
                    events.push(AtspiDiffEvent::StateChanged {
                        path: path.clone(),
                        state: "checked",
                        value: i32::from(new_checked),
                    });
                }
                if rec.is_text && (old.value_text != rec.value_text || old.name != rec.name) {
                    let txt = if rec.value_text.is_empty() {
                        rec.name.clone()
                    } else {
                        rec.value_text.clone()
                    };
                    events.push(AtspiDiffEvent::TextChanged { path, text: txt });
                }
            }
        }
    }
    events
}

/// Converts a DLKit `A11yTree` into AT-SPI2 node records preserving hierarchy.
pub fn encode_atspi_tree(tree: &A11yTree) -> Vec<AtspiNodeRecord> {
    let mut normalized = tree.clone();
    normalized.normalize_hierarchy();
    normalized
        .nodes
        .iter()
        .map(AtspiNodeRecord::from_node)
        .collect()
}

/// DBus `org.a11y.atspi.Accessible` interface exported per node with real
/// parent/child hierarchy navigation and interface discovery.
pub struct AtspiAccessibleIface {
    bus_name: String,
    parent_path: String,
    child_paths: Vec<String>,
    rec: AtspiNodeRecord,
}

#[interface(name = "org.a11y.atspi.Accessible")]
impl AtspiAccessibleIface {
    #[zbus(property)]
    fn name(&self) -> &str {
        &self.rec.name
    }

    #[zbus(property)]
    fn description(&self) -> &str {
        &self.rec.description
    }

    #[zbus(property)]
    fn parent(&self) -> (String, ObjectPath<'static>) {
        (self.bus_name.clone(), obj_path(&self.parent_path))
    }

    #[zbus(property)]
    fn child_count(&self) -> i32 {
        self.child_paths.len() as i32
    }

    fn get_index_in_parent(&self) -> i32 {
        self.rec.index_in_parent as i32
    }

    fn get_child_at_index(&self, index: i32) -> (String, ObjectPath<'static>) {
        if index >= 0 {
            if let Some(p) = self.child_paths.get(index as usize) {
                return (self.bus_name.clone(), obj_path(p));
            }
        }
        (
            String::new(),
            ObjectPath::from_static_str("/org/a11y/atspi/null").expect("valid static path"),
        )
    }

    fn get_children(&self) -> Vec<(String, ObjectPath<'static>)> {
        self.child_paths
            .iter()
            .map(|p| (self.bus_name.clone(), obj_path(p)))
            .collect()
    }

    fn get_interfaces(&self) -> Vec<String> {
        self.rec.interfaces()
    }

    fn get_role(&self) -> u32 {
        self.rec.role_code
    }

    fn get_state(&self) -> Vec<u32> {
        self.rec.state_bits.clone()
    }
}

/// DBus `org.a11y.atspi.Component` interface exposing node geometry.
pub struct AtspiComponentIface {
    bounds: Rect,
}

#[interface(name = "org.a11y.atspi.Component")]
impl AtspiComponentIface {
    fn get_extents(&self, _coord_type: u32) -> (i32, i32, i32, i32) {
        (
            self.bounds.x,
            self.bounds.y,
            self.bounds.width as i32,
            self.bounds.height as i32,
        )
    }

    fn contains(&self, x: i32, y: i32, _coord_type: u32) -> bool {
        self.bounds.contains(dl_core::Point { x, y })
    }
}

/// DBus `org.a11y.atspi.Action` interface forwarding real invocations to
/// `LinuxA11yBridge`'s pending action queue (never silently returning `true`).
pub struct AtspiActionIface {
    node_id: u64,
    action_name: String,
    enabled: bool,
    queue: Arc<Mutex<Vec<u64>>>,
}

#[interface(name = "org.a11y.atspi.Action")]
impl AtspiActionIface {
    #[zbus(property)]
    fn n_actions(&self) -> i32 {
        1
    }

    fn get_name(&self, index: i32) -> &str {
        if index == 0 {
            &self.action_name
        } else {
            ""
        }
    }

    fn get_description(&self, index: i32) -> &str {
        if index == 0 {
            "Activate control"
        } else {
            ""
        }
    }

    fn do_action(&self, index: i32) -> bool {
        if index != 0 || !self.enabled {
            return false;
        }
        if let Ok(mut q) = self.queue.lock() {
            q.push(self.node_id);
            true
        } else {
            false
        }
    }
}

/// DBus `org.a11y.atspi.Text` interface supporting reading, caret navigation,
/// selection, and queued text-editing operations for screen readers / Braille.
pub struct AtspiTextIface {
    node_id: u64,
    text: String,
    editable: bool,
    caret_offset: i32,
    selection: Option<(i32, i32)>,
    edits: Arc<Mutex<Vec<AtspiTextEdit>>>,
}

#[interface(name = "org.a11y.atspi.Text")]
impl AtspiTextIface {
    #[zbus(property)]
    fn character_count(&self) -> i32 {
        self.text.chars().count() as i32
    }

    #[zbus(property)]
    fn caret_offset(&self) -> i32 {
        self.caret_offset
    }

    fn get_text(&self, start_offset: i32, end_offset: i32) -> String {
        let chars: Vec<char> = self.text.chars().collect();
        let start = start_offset.max(0) as usize;
        let end = if end_offset < 0 {
            chars.len()
        } else {
            (end_offset as usize).min(chars.len())
        };
        if start >= end {
            return String::new();
        }
        chars[start..end].iter().collect()
    }

    fn set_caret_offset(&mut self, offset: i32) -> bool {
        let max_len = self.text.chars().count() as i32;
        if offset < 0 || offset > max_len {
            return false;
        }
        self.caret_offset = offset;
        if let Ok(mut q) = self.edits.lock() {
            q.push(AtspiTextEdit::SetCaret {
                node_id: self.node_id,
                offset,
            });
            true
        } else {
            false
        }
    }

    fn get_n_selections(&self) -> i32 {
        i32::from(self.selection.is_some())
    }

    fn get_selection(&self, selection_num: i32) -> (i32, i32) {
        if selection_num == 0 {
            self.selection.unwrap_or((0, 0))
        } else {
            (0, 0)
        }
    }

    fn set_selection(&mut self, selection_num: i32, start: i32, end: i32) -> bool {
        if selection_num != 0 {
            return false;
        }
        let max_len = self.text.chars().count() as i32;
        if start < 0 || end < 0 || start > max_len || end > max_len {
            return false;
        }
        self.selection = Some((start.min(end), start.max(end)));
        if let Ok(mut q) = self.edits.lock() {
            q.push(AtspiTextEdit::SetSelection {
                node_id: self.node_id,
                start: start.min(end),
                end: start.max(end),
            });
            true
        } else {
            false
        }
    }

    fn set_text_contents(&mut self, new_contents: &str) -> bool {
        if !self.editable {
            return false;
        }
        self.text = new_contents.to_owned();
        self.caret_offset = self.text.chars().count() as i32;
        if let Ok(mut q) = self.edits.lock() {
            q.push(AtspiTextEdit::SetText {
                node_id: self.node_id,
                text: new_contents.to_owned(),
            });
            true
        } else {
            false
        }
    }
}

/// DBus `org.a11y.atspi.Value` interface for sliders, steppers, and progress bars.
pub struct AtspiValueIface {
    node_id: u64,
    current: f64,
    edits: Arc<Mutex<Vec<(u64, f64)>>>,
}

#[interface(name = "org.a11y.atspi.Value")]
impl AtspiValueIface {
    #[zbus(property)]
    fn current_value(&self) -> f64 {
        self.current
    }

    #[zbus(property)]
    fn set_current_value(&mut self, value: f64) {
        let clamped = value.clamp(0.0, 100.0);
        self.current = clamped;
        if let Ok(mut q) = self.edits.lock() {
            q.push((self.node_id, clamped));
        }
    }

    #[zbus(property)]
    fn minimum_value(&self) -> f64 {
        0.0
    }

    #[zbus(property)]
    fn maximum_value(&self) -> f64 {
        100.0
    }
}

fn parse_numeric_value(value_text: &str) -> f64 {
    let cleaned: String = value_text
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    cleaned.parse::<f64>().unwrap_or(0.0)
}

/// Discovers the live AT-SPI2 DBus bus address via `AT_SPI_BUS_ADDRESS`,
/// `$XDG_RUNTIME_DIR/at-spi/bus`, or `org.a11y.Bus.GetAddress()` on the session bus.
pub fn resolve_at_spi_bus_address() -> Option<String> {
    if let Ok(addr) = env::var("AT_SPI_BUS_ADDRESS") {
        let trimmed = addr.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if let Some(rt) = env::var_os("XDG_RUNTIME_DIR") {
        let sock = Path::new(&rt).join("at-spi/bus");
        if sock.exists() {
            return Some(format!("unix:path={}", sock.display()));
        }
    }
    if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty()) {
        if let Ok(session) = Connection::session() {
            if let Ok(reply) = session.call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some("org.a11y.Bus"),
                "GetAddress",
                &(),
            ) {
                if let Ok(addr) = reply.body().deserialize::<String>() {
                    if !addr.trim().is_empty() {
                        return Some(addr);
                    }
                }
            }
        }
    }
    None
}

/// Production `zbus`-backed AT-SPI2 accessibility bridge exporting hierarchical
/// `Accessible`, `Component`, `Action`, `Text`, and `Value` interfaces per node
/// with `org.a11y.atspi.Registry` embedding, dynamic signal diffing, explicit
/// error reporting, and stale-object cleanup on every update / window close.
pub struct LinuxA11yBridge {
    conn: Option<Connection>,
    last_snapshot: Vec<AtspiNodeRecord>,
    prev_by_window: HashMap<u64, HashMap<u64, AtspiNodeRecord>>,
    exported_paths: HashMap<u64, HashSet<String>>,
    pending_actions: Arc<Mutex<Vec<u64>>>,
    pending_text_edits: Arc<Mutex<Vec<AtspiTextEdit>>>,
    pending_value_edits: Arc<Mutex<Vec<(u64, f64)>>>,
    registry_embedded: bool,
    pub last_registry_error: Option<String>,
    last_window_id: Option<u64>,
}

impl Default for LinuxA11yBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxA11yBridge {
    pub fn new() -> Self {
        Self {
            conn: None,
            last_snapshot: Vec::new(),
            prev_by_window: HashMap::new(),
            exported_paths: HashMap::new(),
            pending_actions: Arc::new(Mutex::new(Vec::new())),
            pending_text_edits: Arc::new(Mutex::new(Vec::new())),
            pending_value_edits: Arc::new(Mutex::new(Vec::new())),
            registry_embedded: false,
            last_registry_error: None,
            last_window_id: None,
        }
    }

    pub fn last_snapshot(&self) -> &[AtspiNodeRecord] {
        &self.last_snapshot
    }

    pub fn exported_path_count(&self) -> usize {
        self.exported_paths.values().map(HashSet::len).sum()
    }

    pub fn action_queue(&self) -> Arc<Mutex<Vec<u64>>> {
        Arc::clone(&self.pending_actions)
    }

    pub fn text_edit_queue(&self) -> Arc<Mutex<Vec<AtspiTextEdit>>> {
        Arc::clone(&self.pending_text_edits)
    }

    pub fn value_edit_queue(&self) -> Arc<Mutex<Vec<(u64, f64)>>> {
        Arc::clone(&self.pending_value_edits)
    }

    pub fn take_pending_actions(&self) -> Vec<u64> {
        self.pending_actions
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    pub fn take_pending_text_edits(&self) -> Vec<AtspiTextEdit> {
        self.pending_text_edits
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    pub fn take_pending_value_edits(&self) -> Vec<(u64, f64)> {
        self.pending_value_edits
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    /// Dispatches queued AT-SPI2 `DoAction` invocations straight into the live
    /// DLKit `ComponentTree` as `UiEvent::Accessibility(A11yAction::Activate)`.
    pub fn dispatch_pending_actions(&self, tree: &mut dl_kit::runtime::ComponentTree) -> usize {
        let ids = self.take_pending_actions();
        let mut count = 0usize;
        for raw in ids {
            let nid = dl_kit::runtime::NodeId::from_raw(raw);
            if tree.is_alive(nid) {
                tree.set_focus(nid);
                let _ = tree.dispatch_event(dl_kit::runtime::UiEvent::Accessibility(
                    dl_kit::runtime::A11yAction::Activate,
                ));
                count += 1;
            }
        }
        count
    }

    /// Dispatches queued AT-SPI2 `SetText` events straight into focused editable nodes.
    pub fn dispatch_pending_text_edits(&self, tree: &mut dl_kit::runtime::ComponentTree) -> usize {
        let edits = self.take_pending_text_edits();
        let mut count = 0usize;
        for edit in edits {
            if let AtspiTextEdit::SetText { node_id, text } = edit {
                let nid = dl_kit::runtime::NodeId::from_raw(node_id);
                if tree.is_alive(nid) {
                    tree.set_focus(nid);
                    let _ = tree.dispatch_event(dl_kit::runtime::UiEvent::Accessibility(
                        dl_kit::runtime::A11yAction::SetValue(text),
                    ));
                    count += 1;
                }
            }
        }
        count
    }

    fn ensure_connected(&mut self) -> ServiceResult<Connection> {
        if self.conn.is_none() {
            let addr_str = resolve_at_spi_bus_address().ok_or_else(|| {
                ServiceError::Unsupported("no live AT-SPI2 bus daemon found".into())
            })?;
            let addr: Address = addr_str
                .as_str()
                .try_into()
                .map_err(|e| ServiceError::Io(format!("invalid AT-SPI2 address: {e}")))?;
            let conn = zbus::blocking::connection::Builder::address(addr)
                .map_err(|e| ServiceError::Io(format!("AT-SPI2 builder: {e}")))?
                .build()
                .map_err(|e| ServiceError::Unsupported(format!("AT-SPI2 connect failed: {e}")))?;
            self.conn = Some(conn);
        }
        let conn = self.conn.as_ref().expect("connection initialized").clone();
        if !self.registry_embedded {
            let bus_name = conn
                .unique_name()
                .map(|n| n.as_str().to_owned())
                .unwrap_or_default();
            let call = conn.call_method(
                Some("org.a11y.atspi.Registry"),
                "/org/a11y/atspi/accessible/root",
                Some("org.a11y.atspi.Socket"),
                "Embed",
                &((
                    bus_name.as_str(),
                    obj_path("/org/a11y/atspi/accessible/root"),
                ),),
            );
            match call {
                Ok(_) => {
                    self.registry_embedded = true;
                    self.last_registry_error = None;
                }
                Err(err) => {
                    self.last_registry_error =
                        Some(format!("AT-SPI2 Registry Embed failed: {err}"));
                }
            }
        }
        Ok(conn)
    }

    fn remove_path_interfaces(
        obj_srv: &zbus::blocking::ObjectServer,
        path: &str,
        errors: &mut Vec<String>,
    ) {
        macro_rules! try_rm {
            ($ty:ty) => {
                if let Err(err) = obj_srv.remove::<$ty, _>(path) {
                    let msg = err.to_string();
                    if !msg.contains("not found") && !msg.contains("UnknownObject") {
                        errors.push(format!("remove {} ({}): {msg}", stringify!($ty), path));
                    }
                }
            };
        }
        try_rm!(AtspiAccessibleIface);
        try_rm!(AtspiComponentIface);
        try_rm!(AtspiActionIface);
        try_rm!(AtspiTextIface);
        try_rm!(AtspiValueIface);
    }
}

impl A11yBridge for LinuxA11yBridge {
    fn publish_tree(&mut self, window_id: u64, tree: &A11yTree) -> ServiceResult<()> {
        self.last_window_id = Some(window_id);
        let recs = encode_atspi_tree(tree);
        self.last_snapshot = recs.clone();
        let conn = self.ensure_connected()?;
        let bus_name = conn
            .unique_name()
            .map(|n| n.as_str().to_owned())
            .unwrap_or_default();
        let obj_srv = conn.object_server();
        let mut errors = Vec::new();

        let win_path = format!("/org/a11y/atspi/accessible/w{window_id}");
        let root_children: Vec<String> = recs
            .iter()
            .filter(|r| r.parent_id.is_none())
            .map(|r| format!("{win_path}/n{}", r.id))
            .collect();

        let mut next_paths = HashSet::with_capacity(recs.len() + 1);
        next_paths.insert(win_path.clone());
        let win_rec = AtspiNodeRecord {
            id: window_id,
            parent_id: None,
            child_ids: recs
                .iter()
                .filter(|r| r.parent_id.is_none())
                .map(|r| r.id)
                .collect(),
            index_in_parent: 0,
            role_code: map_a11y_role(A11yRole::Window),
            name: format!("DLDesktop Window {window_id}"),
            description: String::new(),
            value_text: String::new(),
            bounds: Rect::new(0, 0, 0, 0),
            focused: true,
            disabled: false,
            editable: false,
            state_bits: vec![(1 << 7) | (1 << 22) | (1 << 25) | (1 << 29), 0],
            caret_offset: 0,
            selection: None,
            has_action: false,
            is_text: false,
            is_value: false,
        };
        if let Err(err) = obj_srv.at(
            win_path.as_str(),
            AtspiAccessibleIface {
                bus_name: bus_name.clone(),
                parent_path: "/org/a11y/atspi/accessible/root".into(),
                child_paths: root_children,
                rec: win_rec,
            },
        ) {
            errors.push(format!("export window {win_path}: {err}"));
        }

        for rec in &recs {
            let p = format!("{win_path}/n{}", rec.id);
            next_paths.insert(p.clone());
            let parent_path = rec
                .parent_id
                .map(|pid| format!("{win_path}/n{pid}"))
                .unwrap_or_else(|| win_path.clone());
            let child_paths: Vec<String> = rec
                .child_ids
                .iter()
                .map(|cid| format!("{win_path}/n{cid}"))
                .collect();
            let bounds = rec.bounds;
            let has_action = rec.has_action;
            let enabled = !rec.disabled;
            let is_text = rec.is_text;
            let editable = rec.editable;
            let caret_offset = rec.caret_offset;
            let selection = rec.selection;
            let text_val = if rec.value_text.is_empty() {
                rec.name.clone()
            } else {
                rec.value_text.clone()
            };
            let is_value = rec.is_value;
            let numeric = parse_numeric_value(&rec.value_text);
            let node_id = rec.id;

            if let Err(err) = obj_srv.at(
                p.as_str(),
                AtspiAccessibleIface {
                    bus_name: bus_name.clone(),
                    parent_path,
                    child_paths,
                    rec: rec.clone(),
                },
            ) {
                errors.push(format!("export Accessible {p}: {err}"));
            }
            if let Err(err) = obj_srv.at(p.as_str(), AtspiComponentIface { bounds }) {
                errors.push(format!("export Component {p}: {err}"));
            }
            if has_action {
                if let Err(err) = obj_srv.at(
                    p.as_str(),
                    AtspiActionIface {
                        node_id,
                        action_name: "activate".into(),
                        enabled,
                        queue: Arc::clone(&self.pending_actions),
                    },
                ) {
                    errors.push(format!("export Action {p}: {err}"));
                }
            }
            if is_text {
                if let Err(err) = obj_srv.at(
                    p.as_str(),
                    AtspiTextIface {
                        node_id,
                        text: text_val,
                        editable,
                        caret_offset,
                        selection,
                        edits: Arc::clone(&self.pending_text_edits),
                    },
                ) {
                    errors.push(format!("export Text {p}: {err}"));
                }
            }
            if is_value {
                if let Err(err) = obj_srv.at(
                    p.as_str(),
                    AtspiValueIface {
                        node_id,
                        current: numeric,
                        edits: Arc::clone(&self.pending_value_edits),
                    },
                ) {
                    errors.push(format!("export Value {p}: {err}"));
                }
            }
        }

        if let Some(old_paths) = self.exported_paths.get(&window_id) {
            for stale in old_paths.difference(&next_paths) {
                Self::remove_path_interfaces(&obj_srv, stale.as_str(), &mut errors);
            }
        }
        self.exported_paths.insert(window_id, next_paths);

        let prev_map = self.prev_by_window.entry(window_id).or_default();
        let deltas = diff_atspi_snapshots(window_id, prev_map, &recs);
        *prev_map = recs.iter().map(|r| (r.id, r.clone())).collect();

        for ev in deltas {
            let res = match ev {
                AtspiDiffEvent::ChildAdded {
                    parent_path,
                    index,
                    child_path,
                } => conn.emit_signal(
                    Option::<&str>::None,
                    parent_path.as_str(),
                    "org.a11y.atspi.Event.Object",
                    "ChildrenChanged",
                    &(
                        "add",
                        index,
                        0i32,
                        (bus_name.as_str(), obj_path(&child_path)),
                        "",
                    ),
                ),
                AtspiDiffEvent::ChildRemoved {
                    parent_path,
                    index,
                    child_path,
                } => conn.emit_signal(
                    Option::<&str>::None,
                    parent_path.as_str(),
                    "org.a11y.atspi.Event.Object",
                    "ChildrenChanged",
                    &(
                        "remove",
                        index,
                        0i32,
                        (bus_name.as_str(), obj_path(&child_path)),
                        "",
                    ),
                ),
                AtspiDiffEvent::StateChanged { path, state, value } => conn.emit_signal(
                    Option::<&str>::None,
                    path.as_str(),
                    "org.a11y.atspi.Event.Object",
                    "StateChanged",
                    &(state, value, 0i32, "", ""),
                ),
                AtspiDiffEvent::TextChanged { path, text } => conn.emit_signal(
                    Option::<&str>::None,
                    path.as_str(),
                    "org.a11y.atspi.Event.Object",
                    "TextChanged",
                    &(
                        "insert",
                        0i32,
                        text.chars().count() as i32,
                        text.as_str(),
                        "",
                    ),
                ),
            };
            if let Err(err) = res {
                errors.push(format!("emit AT-SPI2 signal: {err}"));
            }
        }

        if let Some(reg_err) = &self.last_registry_error {
            errors.push(reg_err.clone());
        }
        if !errors.is_empty() {
            return Err(ServiceError::Io(errors.join("; ")));
        }
        Ok(())
    }

    fn announce(&mut self, text: &str, assertive: bool) -> ServiceResult<()> {
        let conn = self.ensure_connected()?;
        let politeness: i32 = if assertive { 2 } else { 1 };
        conn.emit_signal(
            Option::<&str>::None,
            "/org/a11y/atspi/accessible/root",
            "org.a11y.atspi.Event.Object",
            "Announcement",
            &(text, politeness, 0i32, "", ""),
        )
        .map_err(|e| ServiceError::Io(format!("AT-SPI2 announce signal: {e}")))?;
        Ok(())
    }

    fn remove_window(&mut self, window_id: u64) -> ServiceResult<()> {
        let paths = self.exported_paths.remove(&window_id).unwrap_or_default();
        self.prev_by_window.remove(&window_id);
        let Some(conn) = self.conn.clone() else {
            return Ok(());
        };
        let obj_srv = conn.object_server();
        let mut errors = Vec::new();
        for p in paths {
            Self::remove_path_interfaces(&obj_srv, p.as_str(), &mut errors);
        }
        let bus_name = conn
            .unique_name()
            .map(|n| n.as_str().to_owned())
            .unwrap_or_default();
        let win_path = format!("/org/a11y/atspi/accessible/w{window_id}");
        if let Err(err) = conn.emit_signal(
            Option::<&str>::None,
            "/org/a11y/atspi/accessible/root",
            "org.a11y.atspi.Event.Object",
            "ChildrenChanged",
            &(
                "remove",
                0i32,
                0i32,
                (bus_name.as_str(), obj_path(&win_path)),
                "",
            ),
        ) {
            errors.push(format!("remove_window signal: {err}"));
        }
        if !errors.is_empty() {
            return Err(ServiceError::Io(errors.join("; ")));
        }
        Ok(())
    }
}

/// DBus-first `org.freedesktop.Notifications` service via `zbus`, falling back
/// cleanly to `notify-send` CLI when session DBus cannot deliver directly.
pub struct LinuxDbusNotificationService;

impl NotificationService for LinuxDbusNotificationService {
    fn send(&self, req: &NotificationRequest) -> ServiceResult<u64> {
        if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty()) {
            if let Ok(conn) = Connection::session() {
                let empty_actions: Vec<&str> = Vec::new();
                let empty_hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> =
                    std::collections::HashMap::new();
                let call = conn.call_method(
                    Some("org.freedesktop.Notifications"),
                    "/org/freedesktop/Notifications",
                    Some("org.freedesktop.Notifications"),
                    "Notify",
                    &(
                        req.app_id.as_str(),
                        0u32,
                        "",
                        req.title.as_str(),
                        req.body.as_str(),
                        empty_actions,
                        empty_hints,
                        -1i32,
                    ),
                );
                if let Ok(reply) = call {
                    if let Ok(id) = reply.body().deserialize::<u32>() {
                        return Ok(id as u64);
                    }
                }
            }
        }
        crate::services::LinuxNotificationService.send(req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_roles_interfaces_encodes_tree_and_reports_unsupported_when_no_bus() {
        assert_eq!(map_a11y_role(A11yRole::Button), 43);
        assert_eq!(map_a11y_role(A11yRole::Window), 68);
        assert_eq!(map_a11y_role(A11yRole::TextInput), 77);
        assert_eq!(map_a11y_role(A11yRole::Alert), 2);

        let mut card = A11yNode::new(6, A11yRole::Card, "Panel", Rect::new(0, 0, 240, 120));
        let mut btn = A11yNode::button(7, "Save", Rect::new(10, 20, 80, 36), true);
        btn.parent_id = Some(6);
        btn.description = Some("Saves document".into());
        let mut slider = A11yNode::new(
            8,
            A11yRole::Slider,
            "Brightness",
            Rect::new(10, 60, 200, 28),
        );
        slider.parent_id = Some(6);
        slider.value_text = Some("65%".into());
        let mut input = A11yNode::text_input(9, "Search", Rect::new(10, 92, 200, 24), false);
        input.parent_id = Some(6);
        input.value_text = Some("hello".into());
        card.id = 6;
        let tree = A11yTree {
            nodes: vec![card, btn, slider, input],
        };
        let recs = encode_atspi_tree(&tree);
        assert_eq!(recs.len(), 4);
        assert_eq!(recs[0].child_ids, vec![7, 8, 9]);
        assert_eq!(recs[1].parent_id, Some(6));
        assert_eq!(recs[1].index_in_parent, 0);
        assert_eq!(recs[2].index_in_parent, 1);
        assert!(recs[1].has_action && recs[1].focused);
        assert!(recs[2].is_value);
        assert!(recs[3].is_text && recs[3].editable);

        // Verify hierarchical Accessible & Component interface methods.
        let win_acc = AtspiAccessibleIface {
            bus_name: ":1.42".into(),
            parent_path: "/org/a11y/atspi/accessible/root".into(),
            child_paths: vec!["/org/a11y/atspi/accessible/w1/n6".into()],
            rec: recs[0].clone(),
        };
        assert_eq!(win_acc.child_count(), 1);
        assert_eq!(
            win_acc.parent().1.as_str(),
            "/org/a11y/atspi/accessible/root"
        );
        assert_eq!(
            win_acc.get_child_at_index(0).1.as_str(),
            "/org/a11y/atspi/accessible/w1/n6"
        );
        assert_eq!(win_acc.get_children().len(), 1);

        let acc = AtspiAccessibleIface {
            bus_name: ":1.42".into(),
            parent_path: "/org/a11y/atspi/accessible/w1/n6".into(),
            child_paths: Vec::new(),
            rec: recs[1].clone(),
        };
        assert_eq!(acc.name(), "Save");
        assert_eq!(acc.description(), "Saves document");
        assert_eq!(acc.get_role(), 43);
        assert_eq!(acc.get_index_in_parent(), 0);
        assert_ne!(acc.get_state()[0] & (1 << 11), 0); // FOCUSED
        assert!(recs[1]
            .interfaces()
            .contains(&"org.a11y.atspi.Action".to_owned()));

        let comp = AtspiComponentIface {
            bounds: recs[1].bounds,
        };
        assert_eq!(comp.get_extents(0), (10, 20, 80, 36));
        assert!(comp.contains(20, 30, 0));
        assert!(!comp.contains(200, 200, 0));

        // Dynamic diff emits ChildrenChanged / StateChanged / TextChanged accurately.
        let prev_map: HashMap<u64, AtspiNodeRecord> =
            recs.iter().map(|r| (r.id, r.clone())).collect();
        let mut updated = recs.clone();
        updated[1].focused = false;
        updated[3].value_text = "world".into();
        updated.remove(2);
        let deltas = diff_atspi_snapshots(1, &prev_map, &updated);
        assert!(deltas
            .iter()
            .any(|d| matches!(d, AtspiDiffEvent::ChildRemoved { .. })));
        assert!(deltas.iter().any(|d| matches!(
            d,
            AtspiDiffEvent::StateChanged {
                state: "focused",
                value: 0,
                ..
            }
        )));
        assert!(deltas
            .iter()
            .any(|d| matches!(d, AtspiDiffEvent::TextChanged { text, .. } if text == "world")));

        // Action, Text, and Value interfaces queue real operations into DLKit.
        let mut tree_rt =
            dl_kit::runtime::ComponentTree::new(dl_kit::runtime::Environment::default());
        let btn_id =
            tree_rt.insert(dl_kit::components::ButtonComponent::new("Save").command("doc.save"));
        tree_rt.set_root(btn_id);
        tree_rt.layout(dl_core::Size::new(200, 80));

        let bridge = LinuxA11yBridge::new();
        let act = AtspiActionIface {
            node_id: btn_id.raw(),
            action_name: "activate".into(),
            enabled: true,
            queue: bridge.action_queue(),
        };
        assert_eq!(act.n_actions(), 1);
        assert_eq!(act.get_name(0), "activate");
        assert_eq!(act.get_description(0), "Activate control");
        assert!(act.do_action(0));
        assert!(!act.do_action(1));
        assert_eq!(bridge.dispatch_pending_actions(&mut tree_rt), 1);
        assert_eq!(
            tree_rt.take_commands(),
            vec![dl_kit::runtime::CommandId::new("doc.save")]
        );

        let mut txt = AtspiTextIface {
            node_id: 9,
            text: "hello".into(),
            editable: true,
            caret_offset: 0,
            selection: None,
            edits: bridge.text_edit_queue(),
        };
        assert!(txt.set_caret_offset(2));
        assert!(txt.set_selection(0, 1, 4));
        assert_eq!(txt.get_n_selections(), 1);
        assert_eq!(txt.get_selection(0), (1, 4));
        assert!(txt.set_text_contents("updated"));
        assert_eq!(txt.get_text(0, -1), "updated");
        assert_eq!(bridge.take_pending_text_edits().len(), 3);

        let mut val = AtspiValueIface {
            node_id: 8,
            current: 65.0,
            edits: bridge.value_edit_queue(),
        };
        val.set_current_value(82.5);
        assert_eq!(val.current_value(), 82.5);
        assert_eq!(bridge.take_pending_value_edits(), vec![(8, 82.5)]);

        let mut bridge = bridge;
        if resolve_at_spi_bus_address().is_none() {
            assert!(matches!(
                bridge.publish_tree(1, &tree),
                Err(ServiceError::Unsupported(_))
            ));
            assert!(matches!(
                bridge.announce("Saved", false),
                Err(ServiceError::Unsupported(_))
            ));
            assert_eq!(bridge.last_snapshot().len(), 4);
        }

        let notif = LinuxDbusNotificationService;
        if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            let r = notif.send(&NotificationRequest {
                app_id: "org.dl.test".into(),
                title: "Hi".into(),
                body: "Body".into(),
                urgency: 1,
            });
            assert!(matches!(r, Err(ServiceError::Unsupported(_))));
        }
    }
}
