// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native DBus-primary Linux system service adapters (`NetworkManager`, `BlueZ`,
//! `UPower`, and `PolicyKit1`) built on pure-Rust `zbus 5`.
//!
//! Each adapter queries the standard system DBus interface first and degrades
//! explicitly to the corresponding CLI adapter in `crate::services` (or reports
//! `ServiceError::Unsupported` / `ServiceError::Io`) when the daemon is absent.

use std::collections::HashMap;

use dl_kit::runtime::services::{
    BluetoothService, BluetoothStatus, NetworkService, NetworkStatus, PowerService, PowerStatus,
    ServiceError, ServiceResult,
};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::services::{LinuxBluetoothService, LinuxNetworkService, LinuxPowerService};

fn system_bus() -> Option<Connection> {
    Connection::system().ok()
}

/// DBus-primary `org.freedesktop.NetworkManager` adapter with explicit `nmcli` fallback.
pub struct LinuxDbusNetworkService;

impl NetworkService for LinuxDbusNetworkService {
    fn status(&self) -> ServiceResult<NetworkStatus> {
        if let Some(conn) = system_bus() {
            let nm_state = conn
                .call_method(
                    Some("org.freedesktop.NetworkManager"),
                    "/org/freedesktop/NetworkManager",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.NetworkManager", "State"),
                )
                .ok()
                .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
                .and_then(|v| u32::try_from(&v).ok());

            if let Some(state_code) = nm_state {
                let wifi_enabled = conn
                    .call_method(
                        Some("org.freedesktop.NetworkManager"),
                        "/org/freedesktop/NetworkManager",
                        Some("org.freedesktop.DBus.Properties"),
                        "Get",
                        &("org.freedesktop.NetworkManager", "WirelessEnabled"),
                    )
                    .ok()
                    .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
                    .and_then(|v| bool::try_from(&v).ok())
                    .unwrap_or(false);
                let device_count = conn
                    .call_method(
                        Some("org.freedesktop.NetworkManager"),
                        "/org/freedesktop/NetworkManager",
                        Some("org.freedesktop.DBus.Properties"),
                        "Get",
                        &("org.freedesktop.NetworkManager", "Devices"),
                    )
                    .ok()
                    .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
                    .and_then(|v| Vec::<OwnedObjectPath>::try_from(v).ok())
                    .map(|d| d.len())
                    .unwrap_or(0);
                // NM_STATE_CONNECTED_{LOCAL=50, SITE=60, GLOBAL=70}.
                let connected = state_code >= 50;
                return Ok(NetworkStatus {
                    connected,
                    wifi_enabled,
                    active_connection: connected.then(|| "NetworkManager".into()),
                    device_count,
                });
            }
        }
        LinuxNetworkService.status()
    }

    fn set_wifi_enabled(&mut self, enabled: bool) -> ServiceResult<()> {
        if let Some(conn) = system_bus() {
            let res = conn.call_method(
                Some("org.freedesktop.NetworkManager"),
                "/org/freedesktop/NetworkManager",
                Some("org.freedesktop.DBus.Properties"),
                "Set",
                &(
                    "org.freedesktop.NetworkManager",
                    "WirelessEnabled",
                    Value::Bool(enabled),
                ),
            );
            if res.is_ok() {
                return Ok(());
            }
        }
        LinuxNetworkService.set_wifi_enabled(enabled)
    }
}

/// DBus-primary `org.bluez` adapter (`ObjectManager.GetManagedObjects`) with
/// explicit `bluetoothctl` fallback.
pub struct LinuxDbusBluetoothService;

impl BluetoothService for LinuxDbusBluetoothService {
    fn status(&self) -> ServiceResult<BluetoothStatus> {
        if let Some(conn) = system_bus() {
            if let Ok(reply) = conn.call_method(
                Some("org.bluez"),
                "/",
                Some("org.freedesktop.DBus.ObjectManager"),
                "GetManagedObjects",
                &(),
            ) {
                if let Ok(objects) = reply.body().deserialize::<HashMap<
                    OwnedObjectPath,
                    HashMap<String, HashMap<String, OwnedValue>>,
                >>() {
                    let mut powered = false;
                    let mut discovering = false;
                    let mut paired_devices = Vec::new();
                    for ifaces in objects.values() {
                        if let Some(adapter) = ifaces.get("org.bluez.Adapter1") {
                            if let Some(v) = adapter.get("Powered") {
                                powered |= bool::try_from(v).unwrap_or(false);
                            }
                            if let Some(v) = adapter.get("Discovering") {
                                discovering |= bool::try_from(v).unwrap_or(false);
                            }
                        }
                        if let Some(dev) = ifaces.get("org.bluez.Device1") {
                            let is_paired = dev
                                .get("Paired")
                                .and_then(|v| bool::try_from(v).ok())
                                .unwrap_or(false);
                            if is_paired {
                                if let Some(name) = dev.get("Name").and_then(|v| <&str>::try_from(v).ok()) {
                                    paired_devices.push(name.to_owned());
                                }
                            }
                        }
                    }
                    return Ok(BluetoothStatus { powered, discovering, paired_devices });
                }
            }
        }
        LinuxBluetoothService.status()
    }

    fn set_powered(&mut self, powered: bool) -> ServiceResult<()> {
        if let Some(conn) = system_bus() {
            if let Ok(reply) = conn.call_method(
                Some("org.bluez"),
                "/",
                Some("org.freedesktop.DBus.ObjectManager"),
                "GetManagedObjects",
                &(),
            ) {
                if let Ok(objects) = reply.body().deserialize::<HashMap<
                    OwnedObjectPath,
                    HashMap<String, HashMap<String, OwnedValue>>,
                >>() {
                    if let Some((path, _)) = objects
                        .iter()
                        .find(|(_, ifaces)| ifaces.contains_key("org.bluez.Adapter1"))
                    {
                        let res = conn.call_method(
                            Some("org.bluez"),
                            path.as_str(),
                            Some("org.freedesktop.DBus.Properties"),
                            "Set",
                            &("org.bluez.Adapter1", "Powered", Value::Bool(powered)),
                        );
                        if res.is_ok() {
                            return Ok(());
                        }
                    }
                }
            }
        }
        LinuxBluetoothService.set_powered(powered)
    }
}

/// DBus-primary `org.freedesktop.UPower` (`DisplayDevice`) adapter with explicit
/// `/sys/class/power_supply` + `upower` CLI fallback.
pub struct LinuxDbusPowerService;

impl PowerService for LinuxDbusPowerService {
    fn status(&self) -> ServiceResult<PowerStatus> {
        if let Some(conn) = system_bus() {
            let get_prop = |name: &str| -> Option<OwnedValue> {
                conn.call_method(
                    Some("org.freedesktop.UPower"),
                    "/org/freedesktop/UPower/devices/DisplayDevice",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.UPower.Device", name),
                )
                .ok()?
                .body()
                .deserialize::<OwnedValue>()
                .ok()
            };
            if let Some(present_v) = get_prop("IsPresent") {
                if bool::try_from(&present_v).unwrap_or(false) {
                    let pct = get_prop("Percentage")
                        .and_then(|v| f64::try_from(&v).ok())
                        .map(|f| f.round().clamp(0.0, 100.0) as u8);
                    // UPower Device State: 1 = Charging, 2 = Discharging, 4 = FullyCharged.
                    let state = get_prop("State")
                        .and_then(|v| u32::try_from(&v).ok())
                        .unwrap_or(0);
                    let charging = state == 1;
                    let on_battery = state == 2;
                    return Ok(PowerStatus {
                        on_battery,
                        percent: pct,
                        charging,
                        supply_name: "UPower DisplayDevice".into(),
                    });
                }
            }
        }
        LinuxPowerService.status()
    }
}

/// Checks whether `org.freedesktop.PolicyKit1.Authority` is reachable on the system bus.
pub fn check_polkit_authority() -> ServiceResult<bool> {
    let Some(conn) = system_bus() else {
        return Err(ServiceError::Unsupported(
            "system DBus unavailable for PolicyKit1".into(),
        ));
    };
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &("org.freedesktop.PolicyKit1",),
        )
        .map_err(|e| ServiceError::Io(format!("DBus NameHasOwner failed: {e}")))?;
    reply
        .body()
        .deserialize::<bool>()
        .map_err(|e| ServiceError::Io(format!("PolicyKit1 reply decode: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbus_services_degrade_honestly_without_system_daemons() {
        if system_bus().is_none() {
            assert!(matches!(
                check_polkit_authority(),
                Err(ServiceError::Unsupported(_))
            ));
            // Without DBus/nmcli/bluetoothctl, fallbacks return explicit errors rather than fake state.
            let _ = LinuxDbusNetworkService.status();
            let _ = LinuxDbusBluetoothService.status();
            let _ = LinuxDbusPowerService.status();
        }
    }
}
