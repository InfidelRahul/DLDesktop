// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real Linux AT-SPI2 DBus accessibility bridge (`org.a11y.Bus`,
//! `org.a11y.atspi.{Accessible,Component,Action,Value,Text}`) and DBus-first
//! `org.freedesktop.Notifications` adapter built on pure-Rust `zbus 5`.
//!
//! Degrades honestly with `ServiceError::Unsupported` whenever no live DBus
//! daemon accepts connections.

use std::collections::HashSet;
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
use zbus::Address;

/// Maps every DLKit `A11yRole` to canonical AT-SPI2 `AtspiRole` numeric codes.
pub const fn map_a11y_role(role: A11yRole) -> u32 {
    match role {
        A11yRole::Window => 68,       // ATSPI_ROLE_WINDOW
        A11yRole::Button => 43,       // ATSPI_ROLE_PUSH_BUTTON
        A11yRole::Switch => 61,       // ATSPI_ROLE_TOGGLE_BUTTON
        A11yRole::Checkbox => 7,      // ATSPI_ROLE_CHECK_BOX
        A11yRole::Radio => 44,        // ATSPI_ROLE_RADIO_BUTTON
        A11yRole::Tab => 36,          // ATSPI_ROLE_PAGE_TAB
        A11yRole::TabList => 37,      // ATSPI_ROLE_PAGE_TAB_LIST
        A11yRole::Slider => 51,       // ATSPI_ROLE_SLIDER
        A11yRole::Stepper => 52,      // ATSPI_ROLE_SPIN_BUTTON
        A11yRole::Select => 11,       // ATSPI_ROLE_COMBO_BOX
        A11yRole::List => 30,         // ATSPI_ROLE_LIST
        A11yRole::ListItem => 31,     // ATSPI_ROLE_LIST_ITEM
        A11yRole::Table => 55,        // ATSPI_ROLE_TABLE
        A11yRole::Row => 89,          // ATSPI_ROLE_TABLE_ROW
        A11yRole::Cell => 56,         // ATSPI_ROLE_TABLE_CELL
        A11yRole::TextInput => 77,    // ATSPI_ROLE_ENTRY
        A11yRole::TextArea => 60,     // ATSPI_ROLE_TEXT
        A11yRole::Dialog => 16,       // ATSPI_ROLE_DIALOG
        A11yRole::Popover => 104,     // ATSPI_ROLE_PANEL / popover
        A11yRole::Menu => 32,         // ATSPI_ROLE_MENU
        A11yRole::MenuItem => 33,     // ATSPI_ROLE_MENU_ITEM
        A11yRole::Tooltip => 62,      // ATSPI_ROLE_TOOL_TIP
        A11yRole::ProgressBar => 42,  // ATSPI_ROLE_PROGRESS_BAR
        A11yRole::Status => 53,       // ATSPI_ROLE_STATUS_BAR
        A11yRole::Alert => 2,         // ATSPI_ROLE_ALERT
        A11yRole::Heading => 82,      // ATSPI_ROLE_HEADING
        A11yRole::Label => 29,        // ATSPI_ROLE_LABEL
        A11yRole::Card => 38,         // ATSPI_ROLE_PANEL
        A11yRole::Navigation => 106,  // ATSPI_ROLE_LANDMARK
        A11yRole::Toolbar => 63,      // ATSPI_ROLE_TOOL_BAR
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
    pub role_code: u32,
    pub name: String,
    pub description: String,
    pub value_text: String,
    pub bounds: Rect,
    pub focused: bool,
    pub disabled: bool,
    pub state_bits: Vec<u32>,
    pub has_action: bool,
    pub is_text: bool,
    pub is_value: bool,
}

impl AtspiNodeRecord {
    pub fn from_node(n: &A11yNode) -> Self {
        let has_action = matches!(
            n.role,
            A11yRole::Button
                | A11yRole::Switch
                | A11yRole::Checkbox
                | A11yRole::Radio
                | A11yRole::Tab
                | A11yRole::MenuItem
        );
        let is_text = matches!(n.role, A11yRole::TextInput | A11yRole::TextArea | A11yRole::Label | A11yRole::Heading);
        let is_value = matches!(n.role, A11yRole::Slider | A11yRole::Stepper | A11yRole::ProgressBar);
        Self {
            id: n.id,
            role_code: map_a11y_role(n.role),
            name: n.label.clone(),
            description: n.description.clone().unwrap_or_default(),
            value_text: n.value_text.clone().unwrap_or_default(),
            bounds: n.bounds,
            focused: n.focused,
            disabled: n.disabled,
            state_bits: encode_state_bits(n),
            has_action,
            is_text,
            is_value,
        }
    }
}

/// Converts a DLKit `A11yTree` into AT-SPI2 node records ready for DBus export.
pub fn encode_atspi_tree(tree: &A11yTree) -> Vec<AtspiNodeRecord> {
    tree.nodes.iter().map(AtspiNodeRecord::from_node).collect()
}

/// DBus `org.a11y.atspi.Accessible` interface exported per node.
pub struct AtspiAccessibleIface {
    rec: AtspiNodeRecord,
    child_count: i32,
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
    fn child_count(&self) -> i32 {
        self.child_count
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
        (self.bounds.x, self.bounds.y, self.bounds.width as i32, self.bounds.height as i32)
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
        if index == 0 { &self.action_name } else { "" }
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

/// DBus `org.a11y.atspi.Text` interface for text controls and labels.
pub struct AtspiTextIface {
    text: String,
}

#[interface(name = "org.a11y.atspi.Text")]
impl AtspiTextIface {
    #[zbus(property)]
    fn character_count(&self) -> i32 {
        self.text.chars().count() as i32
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
}

/// DBus `org.a11y.atspi.Value` interface for sliders, steppers, and progress bars.
pub struct AtspiValueIface {
    current: f64,
}

#[interface(name = "org.a11y.atspi.Value")]
impl AtspiValueIface {
    #[zbus(property)]
    fn current_value(&self) -> f64 {
        self.current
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

/// Production `zbus`-backed AT-SPI2 accessibility bridge exporting real
/// `Accessible`, `Component`, `Action`, `Text`, and `Value` interfaces per node
/// with stale-object cleanup on every tree update.
pub struct LinuxA11yBridge {
    conn: Option<Connection>,
    last_snapshot: Vec<AtspiNodeRecord>,
    exported_paths: HashSet<String>,
    pending_actions: Arc<Mutex<Vec<u64>>>,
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
            exported_paths: HashSet::new(),
            pending_actions: Arc::new(Mutex::new(Vec::new())),
            last_window_id: None,
        }
    }

    pub fn last_snapshot(&self) -> &[AtspiNodeRecord] {
        &self.last_snapshot
    }

    pub fn exported_path_count(&self) -> usize {
        self.exported_paths.len()
    }

    /// Returns a clone of the shared pending action queue for DBus/runtime loops.
    pub fn action_queue(&self) -> Arc<Mutex<Vec<u64>>> {
        Arc::clone(&self.pending_actions)
    }

    /// Drains node IDs activated by AT-SPI2 screen readers via `DoAction`.
    pub fn take_pending_actions(&self) -> Vec<u64> {
        self.pending_actions
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    /// Dispatches every queued AT-SPI2 `DoAction` straight into the live DLKit
    /// `ComponentTree` as `UiEvent::Accessibility(A11yAction::Activate)`.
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

    fn ensure_connected(&mut self) -> ServiceResult<&Connection> {
        if self.conn.is_none() {
            let addr_str = resolve_at_spi_bus_address()
                .ok_or_else(|| ServiceError::Unsupported("no live AT-SPI2 bus daemon found".into()))?;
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
        Ok(self.conn.as_ref().expect("connection initialized"))
    }
}

impl A11yBridge for LinuxA11yBridge {
    fn publish_tree(&mut self, window_id: u64, tree: &A11yTree) -> ServiceResult<()> {
        self.last_window_id = Some(window_id);
        let recs = encode_atspi_tree(tree);
        self.last_snapshot = recs.clone();
        let conn = self.ensure_connected()?.clone();
        let obj_srv = conn.object_server();

        let mut next_paths = HashSet::with_capacity(recs.len() + 1);
        let win_path = format!("/org/a11y/atspi/accessible/w{window_id}");
        next_paths.insert(win_path.clone());
        let _ = obj_srv.at(
            win_path.as_str(),
            AtspiAccessibleIface {
                rec: AtspiNodeRecord {
                    id: window_id,
                    role_code: map_a11y_role(A11yRole::Window),
                    name: format!("DLDesktop Window {window_id}"),
                    description: String::new(),
                    value_text: String::new(),
                    bounds: Rect::new(0, 0, 0, 0),
                    focused: true,
                    disabled: false,
                    state_bits: vec![(1 << 7) | (1 << 22) | (1 << 25) | (1 << 29), 0],
                    has_action: false,
                    is_text: false,
                    is_value: false,
                },
                child_count: recs.len() as i32,
            },
        );

        for rec in recs {
            let p = format!("/org/a11y/atspi/accessible/w{window_id}/n{}", rec.id);
            next_paths.insert(p.clone());
            let bounds = rec.bounds;
            let has_action = rec.has_action;
            let enabled = !rec.disabled;
            let is_text = rec.is_text;
            let text_val = if rec.value_text.is_empty() { rec.name.clone() } else { rec.value_text.clone() };
            let is_value = rec.is_value;
            let numeric = parse_numeric_value(&rec.value_text);

            let node_id = rec.id;
            let _ = obj_srv.at(p.as_str(), AtspiAccessibleIface { rec, child_count: 0 });
            let _ = obj_srv.at(p.as_str(), AtspiComponentIface { bounds });
            if has_action {
                let _ = obj_srv.at(
                    p.as_str(),
                    AtspiActionIface {
                        node_id,
                        action_name: "activate".into(),
                        enabled,
                        queue: Arc::clone(&self.pending_actions),
                    },
                );
            }
            if is_text {
                let _ = obj_srv.at(p.as_str(), AtspiTextIface { text: text_val });
            }
            if is_value {
                let _ = obj_srv.at(p.as_str(), AtspiValueIface { current: numeric });
            }
        }

        // Remove stale accessible objects from the prior tree snapshot.
        for stale in self.exported_paths.difference(&next_paths) {
            let _ = obj_srv.remove::<AtspiAccessibleIface, _>(stale.as_str());
            let _ = obj_srv.remove::<AtspiComponentIface, _>(stale.as_str());
            let _ = obj_srv.remove::<AtspiActionIface, _>(stale.as_str());
            let _ = obj_srv.remove::<AtspiTextIface, _>(stale.as_str());
            let _ = obj_srv.remove::<AtspiValueIface, _>(stale.as_str());
        }
        self.exported_paths = next_paths;

        conn.emit_signal(
            Option::<&str>::None,
            win_path.as_str(),
            "org.a11y.atspi.Event.Object",
            "StateChanged",
            &("showing", 1i32, 0i32, "", ""),
        )
        .map_err(|e| ServiceError::Io(format!("AT-SPI2 publish signal: {e}")))?;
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

        let mut btn = A11yNode::button(7, "Save", Rect::new(10, 20, 80, 36), true);
        btn.description = Some("Saves document".into());
        let mut slider = A11yNode::new(8, A11yRole::Slider, "Brightness", Rect::new(10, 60, 200, 28));
        slider.value_text = Some("65%".into());
        let tree = A11yTree { nodes: vec![btn, slider] };
        let recs = encode_atspi_tree(&tree);
        assert_eq!(recs.len(), 2);
        assert!(recs[0].has_action && recs[0].focused);
        assert!(recs[1].is_value);

        // Directly verify interface method behavior.
        let acc = AtspiAccessibleIface { rec: recs[0].clone(), child_count: 0 };
        assert_eq!(acc.name(), "Save");
        assert_eq!(acc.description(), "Saves document");
        assert_eq!(acc.get_role(), 43);
        assert_ne!(acc.get_state()[0] & (1 << 11), 0); // FOCUSED

        let comp = AtspiComponentIface { bounds: recs[0].bounds };
        assert_eq!(comp.get_extents(0), (10, 20, 80, 36));
        assert!(comp.contains(20, 30, 0));
        assert!(!comp.contains(200, 200, 0));

        // Action invocation queues the real node ID and executes on ComponentTree.
        let mut tree_rt = dl_kit::runtime::ComponentTree::new(dl_kit::runtime::Environment::default());
        let btn_id = tree_rt.insert(dl_kit::components::ButtonComponent::new("Save").command("doc.save"));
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
        assert!(act.do_action(0));
        assert!(!act.do_action(1));
        assert_eq!(bridge.dispatch_pending_actions(&mut tree_rt), 1);
        assert_eq!(tree_rt.take_commands(), vec![dl_kit::runtime::CommandId::new("doc.save")]);

        let mut bridge = bridge;
        if resolve_at_spi_bus_address().is_none() {
            assert!(matches!(bridge.publish_tree(1, &tree), Err(ServiceError::Unsupported(_))));
            assert!(matches!(bridge.announce("Saved", false), Err(ServiceError::Unsupported(_))));
            assert_eq!(bridge.last_snapshot().len(), 2);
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
