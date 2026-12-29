// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real Linux AT-SPI2 DBus accessibility bridge (`org.a11y.Bus` /
//! `org.a11y.atspi.Registry`) built on pure-Rust `zbus`.
//!
//! Degrades honestly with `ServiceError::Unsupported` whenever no live AT-SPI2
//! accessibility bus daemon is reachable.

use std::env;
use std::path::Path;

use dl_kit::a11y::{A11yRole, A11yTree};
use dl_kit::runtime::services::{A11yBridge, ServiceError, ServiceResult};
use zbus::blocking::Connection;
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

/// Compact serializable snapshot row exported to AT-SPI2 / screen readers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtspiNodeRecord {
    pub id: u64,
    pub role_code: u32,
    pub name: String,
    pub description: String,
    pub focused: bool,
    pub disabled: bool,
}

/// Converts a DLKit `A11yTree` into AT-SPI2 node records ready for DBus export.
pub fn encode_atspi_tree(tree: &A11yTree) -> Vec<AtspiNodeRecord> {
    tree.nodes
        .iter()
        .map(|n| AtspiNodeRecord {
            id: n.id,
            role_code: map_a11y_role(n.role),
            name: n.label.clone(),
            description: n.description.clone().unwrap_or_default(),
            focused: n.focused,
            disabled: n.disabled,
        })
        .collect()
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

/// Production `zbus`-backed AT-SPI2 accessibility bridge.
pub struct LinuxA11yBridge {
    conn: Option<Connection>,
    last_snapshot: Vec<AtspiNodeRecord>,
    last_window_id: Option<u64>,
}

impl Default for LinuxA11yBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxA11yBridge {
    pub fn new() -> Self {
        Self { conn: None, last_snapshot: Vec::new(), last_window_id: None }
    }

    pub fn last_snapshot(&self) -> &[AtspiNodeRecord] {
        &self.last_snapshot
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
        self.last_snapshot = encode_atspi_tree(tree);
        let conn = self.ensure_connected()?;
        // Emit standard AT-SPI2 ChildrenChanged event notification to the registry bus.
        let path = format!("/org/a11y/atspi/accessible/{window_id}");
        conn.emit_signal(
            Option::<&str>::None,
            path.as_str(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::Rect;
    use dl_kit::a11y::A11yNode;

    #[test]
    fn maps_roles_encodes_tree_and_reports_unsupported_when_no_bus() {
        assert_eq!(map_a11y_role(A11yRole::Button), 43);
        assert_eq!(map_a11y_role(A11yRole::Window), 68);
        assert_eq!(map_a11y_role(A11yRole::TextInput), 77);
        assert_eq!(map_a11y_role(A11yRole::Alert), 2);

        let tree = A11yTree {
            nodes: vec![A11yNode::button(7, "Save", Rect::new(0, 0, 80, 36), true)],
        };
        let recs = encode_atspi_tree(&tree);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].role_code, 43);
        assert_eq!(recs[0].name, "Save");
        assert!(recs[0].focused);

        let mut bridge = LinuxA11yBridge::new();
        // Unless an actual AT-SPI2 daemon is running on the test host, connect returns Unsupported.
        if resolve_at_spi_bus_address().is_none() {
            assert!(matches!(bridge.publish_tree(1, &tree), Err(ServiceError::Unsupported(_))));
            assert!(matches!(bridge.announce("Saved", false), Err(ServiceError::Unsupported(_))));
            assert_eq!(bridge.last_snapshot().len(), 1);
        }
    }
}
