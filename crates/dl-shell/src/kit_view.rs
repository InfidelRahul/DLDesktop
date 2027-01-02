// SPDX-License-Identifier: MIT OR Apache-2.0
//! DLKit-backed Shell composition layer translating `ShellState`, workspaces,
//! and windows into a retained `dl_kit::runtime::ComponentTree` via declarative
//! `UiNode` composition (preserving `dl-shell` state policy and `dl-compositor`
//! surface ownership).

use dl_core::{Rect, Size, ThemeMode, WindowId, Workspace, WorkspaceId};
use dl_kit::components::*;
use dl_kit::icon_system::{AppIconId, IconName};
use dl_kit::layout::InsetsPx;
use dl_kit::runtime::{
    mount_root, CommandDescriptor, CommandId, ComponentTree, CrossAlign, Environment, LayoutStyle,
    LengthSpec, MainAlign, NodeId, Painter, UiNode,
};
use dl_ui::{Canvas, PixelFormat};

use crate::state::{ShellAction, ShellMode, ShellState};

/// Maps a desktop ID to an original Horizon Glass `AppIconId`.
pub fn shell_app_icon(desktop_id: &str) -> AppIconId {
    let id = desktop_id.to_ascii_lowercase();
    if id.contains("files") {
        AppIconId::Files
    } else if id.contains("terminal") {
        AppIconId::Terminal
    } else if id.contains("settings") {
        AppIconId::Settings
    } else if id.contains("monitor") {
        AppIconId::SystemMonitor
    } else if id.contains("edit") {
        AppIconId::TextEditor
    } else if id.contains("chrom") || id.contains("browser") {
        AppIconId::Browser
    } else if id.contains("vscode") || id == "code.desktop" || id == "code" {
        AppIconId::CodeEditor
    } else {
        AppIconId::Dldesktop
    }
}

/// Composes the active shell chrome (Top Bar, active overlay mode, and floating Dock)
/// into `tree` using standard DLKit components.
pub fn build_shell_tree(
    shell: &ShellState,
    workspaces: &[Workspace],
    running_windows: &[(WindowId, String)],
    active_workspace_idx: usize,
) -> (ComponentTree, NodeId) {
    let active_ws = workspaces
        .get(active_workspace_idx)
        .map(|w| w.id)
        .unwrap_or(WorkspaceId(1));
    let synth: Vec<(WindowId, String, String, WorkspaceId)> = running_windows
        .iter()
        .map(|(wid, aid)| (*wid, aid.clone(), aid.clone(), active_ws))
        .collect();
    build_shell_tree_with_windows(shell, workspaces, &synth, active_workspace_idx)
}

/// Composes the active shell chrome with full per-window metadata
/// `(window_id, app_id, title, workspace_id)` so Overview and Search operate on
/// real compositor window state across all workspaces.
pub fn build_shell_tree_with_windows(
    shell: &ShellState,
    workspaces: &[Workspace],
    windows: &[(WindowId, String, String, WorkspaceId)],
    active_workspace_idx: usize,
) -> (ComponentTree, NodeId) {
    let env = Environment {
        theme_mode: shell.theme_mode,
        accent: shell.accent_color,
        material_policy: shell.material_policy(),
        scale: ((shell.output.scale_120 + 60) / 120).clamp(1, 4) as i32,
        scale_120: shell.output.scale_120,
        reduce_motion: shell.reduced_motion || shell.quick_settings.power_saver,
        high_contrast: shell.high_contrast,
        touch_first: shell.capabilities.input.touch,
        glass_blur_pct: shell.glass_blur_pct.min(100),
        glass_opacity_pct: shell.glass_opacity_pct.min(100),
        glass_tint: None,
        dock_position: shell.dock_position,
        ..Environment::default()
    };
    let mut tree = ComponentTree::new(env);
    let running_windows: Vec<(WindowId, String)> =
        windows.iter().map(|(w, a, _, _)| (*w, a.clone())).collect();

    // Approved HLG Top System Bar: emblem + DLDesktop + menus on left; status & clock on right.
    let status_bar = UiNode::new(SystemBar {
        app_name: "DLDesktop".into(),
        menus: vec![
            "File".into(),
            "Edit".into(),
            "View".into(),
            "Go".into(),
            "Window".into(),
            "Help".into(),
        ],
        date_time: if shell.date_label.is_empty() {
            shell.clock_label.clone()
        } else {
            format!("{}  {}", shell.date_label, shell.clock_label)
        },
        wifi_on: !shell.quick_settings.airplane_mode
            && shell.quick_settings.wifi_enabled.unwrap_or(false),
        bluetooth_on: shell.quick_settings.bluetooth_enabled.unwrap_or(false),
        battery_pct: shell.quick_settings.battery_pct,
        unread_alerts: shell.unread_notifications || !shell.notifications().is_empty(),
    })
    .key("shell-top-bar");

    // Single authoritative HLG Dock (`Bottom` horizontal default, `Left`/`Right` vertical).
    // Visual styling, material, opacity, blur, tint, crystal edge, corner radius, and
    // upright icon artwork remain strictly identical regardless of position.
    let is_vert_dock = shell.dock_position.is_vertical();
    let mut dock_items_stack = if is_vert_dock {
        UiNode::new(
            StackComponent::column(8)
                .padding(InsetsPx::sym(4, 10))
                .align(MainAlign::Center, CrossAlign::Center)
                .a11y(dl_kit::a11y::A11yRole::Toolbar, "Dock"),
        )
    } else {
        UiNode::new(
            StackComponent::row(8)
                .padding(InsetsPx::sym(10, 4))
                .align(MainAlign::Center, CrossAlign::Center)
                .a11y(dl_kit::a11y::A11yRole::Toolbar, "Dock"),
        )
    };
    for app_id in &shell.dock_pinned {
        let running =
            shell.dock_running_indicators && running_windows.iter().any(|(_, aid)| aid == app_id);
        let label = shell
            .apps
            .iter()
            .find(|a| &a.desktop_id == app_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| app_id.clone());
        dock_items_stack = dock_items_stack.child(
            UiNode::new(GlassDockItem::new(
                label,
                shell_app_icon(app_id),
                running,
                CommandId::new(format!("shell.launch.{app_id}")),
            ))
            .key(format!("dock-{app_id}")),
        );
    }
    dock_items_stack = dock_items_stack
        .child(UiNode::new(if is_vert_dock {
            DividerComponent::horizontal()
        } else {
            DividerComponent::vertical()
        }))
        .child(
            UiNode::new(GlassDockItem::new(
                "Overview",
                AppIconId::DisplayManager,
                shell.mode == ShellMode::Overview,
                CommandId::new("shell.open_overview"),
            ))
            .key("dock-overview"),
        )
        .child(
            UiNode::new(GlassDockItem::new(
                "Apps",
                AppIconId::AppLauncher,
                shell.mode == ShellMode::Launcher,
                CommandId::new("shell.open_launcher"),
            ))
            .key("dock-launcher"),
        );
    let dock_container = if is_vert_dock {
        StackComponent::column(0)
            .padding(InsetsPx::sym(4, 0))
            .align(MainAlign::Center, CrossAlign::Center)
    } else {
        StackComponent::row(0)
            .padding(InsetsPx::sym(0, 4))
            .align(MainAlign::Center, CrossAlign::Center)
    };
    let dock = UiNode::new(dock_container)
        .key("shell-dock")
        .child(UiNode::new(GlassDock::new(shell.dock_position)).child(dock_items_stack));

    // Center overlay layer driven by `ShellMode`.
    let overlay = match shell.mode {
        ShellMode::Launcher => {
            let q = shell.search_query.trim().to_ascii_lowercase();
            let mut cmds: Vec<CommandDescriptor> = shell
                .filtered_apps()
                .into_iter()
                .map(|a| {
                    let id = format!("shell.launch.{}", a.desktop_id);
                    CommandDescriptor::new(id.as_str(), a.name.clone()).category("Apps")
                })
                .collect();
            for (wid, aid, title, _) in windows {
                let label = if title.is_empty() { aid } else { title };
                if q.is_empty()
                    || dl_kit::overlays::fuzzy_score(&q, label).is_some()
                    || dl_kit::overlays::fuzzy_score(&q, aid).is_some()
                {
                    let focus_cmd = format!("shell.focus.{}", wid.0);
                    cmds.push(
                        CommandDescriptor::new(focus_cmd.as_str(), format!("Focus: {label}"))
                            .category("Windows"),
                    );
                }
            }
            for (id, label) in [
                ("shell.toggle_theme", "Toggle Light / Dark Appearance"),
                ("shell.add_workspace", "Create New Workspace"),
                ("shell.open_overview", "Open Workspaces Overview"),
                (
                    "shell.launch.org.dl.settings.desktop",
                    "Open System Settings",
                ),
            ] {
                if q.is_empty() || dl_kit::overlays::fuzzy_score(&q, label).is_some() {
                    cmds.push(CommandDescriptor::new(id, label).category("Actions"));
                }
            }
            Some(
                UiNode::new(CommandPaletteComponent {
                    query: shell.search_query.clone(),
                    commands: cmds,
                    selected: 0,
                })
                .key("shell-launcher"),
            )
        }
        ShellMode::QuickSettings => {
            let status_text = if shell.quick_settings.airplane_mode {
                "Airplane"
            } else {
                match shell.quick_settings.wifi_enabled {
                    Some(true) => "Connected",
                    Some(false) => "Offline",
                    None => "Unavailable",
                }
            };
            Some(
                UiNode::new(ControlCenter {
                    user_name: if shell.user_label.is_empty() {
                        "Admin".into()
                    } else {
                        shell.user_label.clone()
                    },
                    status_text: status_text.into(),
                    wifi_on: shell.quick_settings.wifi_enabled.unwrap_or(false)
                        && !shell.quick_settings.airplane_mode,
                    bluetooth_on: shell.quick_settings.bluetooth_enabled.unwrap_or(false),
                    airplane_on: shell.quick_settings.airplane_mode,
                    brightness_pct: shell.quick_settings.screen_brightness_pct,
                    volume_pct: shell.quick_settings.volume_pct.unwrap_or(0),
                    dark_mode: shell.theme_mode == ThemeMode::Dark,
                    focus_mode: shell.quick_settings.do_not_disturb,
                })
                .key("shell-quick-settings"),
            )
        }
        ShellMode::Overview => {
            let mut row = UiNode::new(StackComponent::row(12).padding(InsetsPx::all(12)))
                .key("shell-overview-grid");
            let q = shell.search_query.trim().to_ascii_lowercase();
            let ws_count = workspaces.len().max(1);
            for (idx, ws) in workspaces.iter().enumerate() {
                let ws_wins: Vec<&(WindowId, String, String, WorkspaceId)> = windows
                    .iter()
                    .filter(|(_, aid, title, wid)| {
                        *wid == ws.id
                            && (q.is_empty()
                                || dl_kit::overlays::fuzzy_score(&q, title).is_some()
                                || dl_kit::overlays::fuzzy_score(&q, aid).is_some())
                    })
                    .collect();
                let mut card_col =
                    UiNode::new(StackComponent::column(6).padding(InsetsPx::all(10)))
                        .child(UiNode::new(LabelComponent::heading(ws.name.clone(), 14.0)))
                        .child(UiNode::new(LabelComponent::muted(format!(
                            "{} window{}",
                            ws_wins.len(),
                            if ws_wins.len() == 1 { "" } else { "s" }
                        ))));
                for (wid, aid, title, _) in ws_wins.iter().take(4) {
                    let display = if title.is_empty() { aid } else { title };
                    let next_ws = (idx + 1) % ws_count;
                    let mut win_row = UiNode::new(StackComponent::row(4))
                        .key(format!("ov-win-{}", wid.0))
                        .child(UiNode::new(
                            ButtonComponent::new(display.clone())
                                .command(format!("shell.focus.{}", wid.0).as_str()),
                        ))
                        .child(UiNode::new(
                            ButtonComponent::new("x")
                                .command(format!("shell.close.{}", wid.0).as_str()),
                        ));
                    if ws_count > 1 {
                        win_row = win_row.child(UiNode::new(
                            ButtonComponent::new(format!("->{}", next_ws + 1)).command(
                                format!("shell.move_window.{}.{}", wid.0, next_ws).as_str(),
                            ),
                        ));
                    }
                    card_col = card_col.child(win_row);
                }
                card_col = card_col.child(UiNode::new(
                    ButtonComponent::new(if idx == active_workspace_idx {
                        "Active"
                    } else {
                        "Switch"
                    })
                    .command(format!("shell.workspace.{idx}").as_str()),
                ));
                row = row.child(
                    UiNode::new(GlassCard::new())
                        .key(format!("ws-card-{}", ws.id.0))
                        .child(card_col),
                );
            }
            Some(
                UiNode::new(ModalSurface::new().label("Workspaces Overview"))
                    .key("shell-overview")
                    .child(
                        UiNode::new(StackComponent::column(10).padding(InsetsPx::all(12)))
                            .child(UiNode::new(LabelComponent::heading(
                                "Workspaces Overview",
                                15.0,
                            )))
                            .child(row)
                            .child(UiNode::new(
                                ButtonComponent::new("New Workspace")
                                    .icon(IconName::Add)
                                    .command("shell.add_workspace"),
                            )),
                    ),
            )
        }
        ShellMode::Notifications => {
            let mut col = UiNode::new(StackComponent::column(8).padding(InsetsPx::all(12)))
                .child(UiNode::new(LabelComponent::heading("Notifications", 15.0)));
            if shell.notifications().is_empty() {
                col = col.child(UiNode::new(EmptyStateComponent {
                    icon: IconName::NotificationBell,
                    title: "All caught up".into(),
                    subtitle: "No active notifications.".into(),
                }));
            } else {
                for n in shell.notifications().iter().take(6) {
                    col = col.child(UiNode::new(ListItemComponent::new(
                        n.title.clone(),
                        n.body.clone(),
                    )));
                }
                col = col.child(UiNode::new(
                    ButtonComponent::new("Dismiss All").command("shell.dismiss_toasts"),
                ));
            }
            Some(
                UiNode::new(GlassPopover::new().label("Notifications"))
                    .key("shell-notifications")
                    .child(col),
            )
        }
        ShellMode::SystemMenu => Some(
            UiNode::new(
                GlassSurface::new(dl_design::MaterialRole::Popover)
                    .a11y(dl_kit::a11y::A11yRole::Menu, "System Menu"),
            )
            .key("shell-system-menu")
            .child(
                UiNode::new(StackComponent::column(8).padding(InsetsPx::all(12)))
                    .child(UiNode::new(LabelComponent::heading("DLDesktop", 15.0)))
                    .child(UiNode::new(
                        ButtonComponent::new("Launcher").command("shell.open_launcher"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Quick Settings").command("shell.open_quick_settings"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Overview").command("shell.open_overview"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("About").command("shell.launch.org.dl.about.desktop"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Lock Screen")
                            .icon(IconName::Lock)
                            .command("shell.lock"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Switch User")
                            .icon(IconName::Users)
                            .command("shell.switch_user"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Suspend")
                            .icon(IconName::Sleep)
                            .command("shell.power.suspend"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::ghost(
                            if shell.pending_power_confirm == Some(dl_ipc::PowerAction::Logout) {
                                "Confirm Log Out"
                            } else {
                                "Log Out…"
                            },
                        )
                        .command("shell.power.logout"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new(
                            if shell.pending_power_confirm == Some(dl_ipc::PowerAction::Reboot) {
                                "Confirm Restart"
                            } else {
                                "Restart…"
                            },
                        )
                        .command("shell.power.reboot"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::destructive(
                            if shell.pending_power_confirm == Some(dl_ipc::PowerAction::PowerOff) {
                                "Confirm Shut Down"
                            } else {
                                "Shut Down…"
                            },
                        )
                        .icon(IconName::Power)
                        .command("shell.power.poweroff"),
                    )),
            ),
        ),
        _ => None,
    };

    // Toast stack mapped from real Shell notifications using floating HLG GlassNotification.
    let toast_nodes: Vec<UiNode> = shell
        .notifications()
        .iter()
        .take(3)
        .map(|n| {
            UiNode::new(GlassNotification::new(
                n.id,
                n.title.clone(),
                n.body.clone(),
            ))
            .key(format!("toast-{}", n.id))
        })
        .collect();
    let top_bar_h = if shell.capabilities.input.touch {
        34
    } else {
        30
    };
    let overlay_node = overlay.unwrap_or_else(|| {
        UiNode::new(OverlayContainerComponent).style(LayoutStyle {
            height: LengthSpec::Grow(1.0),
            ..LayoutStyle::default()
        })
    });
    let main_body = if !toast_nodes.is_empty() {
        let mut toast_col =
            UiNode::new(StackComponent::column(8).align(MainAlign::End, CrossAlign::End))
                .key("shell-toasts");
        for tn in toast_nodes {
            toast_col = toast_col.child(tn);
        }
        UiNode::new(StackComponent::column(8).specs(vec![LengthSpec::Grow(1.0), LengthSpec::Hug]))
            .child(overlay_node)
            .child(toast_col)
    } else {
        overlay_node
    };

    let column = match shell.dock_position {
        dl_core::DockPosition::Bottom => UiNode::new(StackComponent::column(6).specs(vec![
            LengthSpec::Fixed(top_bar_h),
            LengthSpec::Grow(1.0),
            LengthSpec::Fixed(86),
        ]))
        .key("shell-column")
        .child(status_bar)
        .child(main_body)
        .child(dock),
        dl_core::DockPosition::Left => {
            let middle = UiNode::new(
                StackComponent::row(6).specs(vec![LengthSpec::Fixed(86), LengthSpec::Grow(1.0)]),
            )
            .child(dock)
            .child(main_body);
            UiNode::new(
                StackComponent::column(6)
                    .specs(vec![LengthSpec::Fixed(top_bar_h), LengthSpec::Grow(1.0)]),
            )
            .key("shell-column")
            .child(status_bar)
            .child(middle)
        }
        dl_core::DockPosition::Right => {
            let middle = UiNode::new(
                StackComponent::row(6).specs(vec![LengthSpec::Grow(1.0), LengthSpec::Fixed(86)]),
            )
            .child(main_body)
            .child(dock);
            UiNode::new(
                StackComponent::column(6)
                    .specs(vec![LengthSpec::Fixed(top_bar_h), LengthSpec::Grow(1.0)]),
            )
            .key("shell-column")
            .child(status_bar)
            .child(middle)
        }
    };

    let root = mount_root(&mut tree, column).expect("shell kit tree valid");
    (tree, root)
}

/// Hierarchical, serializable accessibility snapshot entry for host screen
/// readers (Android TalkBack virtual nodes, Linux AT-SPI2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellA11yNode {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub child_ids: Vec<u64>,
    pub role: String,
    pub label: String,
    pub description: Option<String>,
    pub value_text: Option<String>,
    pub bounds: Rect,
    pub focused: bool,
    pub checked: Option<bool>,
    pub disabled: bool,
    pub editable: bool,
    pub scrollable: bool,
    pub command: Option<String>,
}

/// Computes an O(1) structural signature for shell chrome generation tracking
/// (zero pixel-buffer hashing).
pub fn shell_chrome_signature(
    shell: &ShellState,
    workspaces: &[Workspace],
    running_windows: &[(WindowId, String)],
    active_workspace_idx: usize,
) -> u64 {
    let active_ws = workspaces
        .get(active_workspace_idx)
        .map(|w| w.id)
        .unwrap_or(WorkspaceId(1));
    let synth: Vec<(WindowId, String, String, WorkspaceId)> = running_windows
        .iter()
        .map(|(wid, aid)| (*wid, aid.clone(), aid.clone(), active_ws))
        .collect();
    shell_chrome_signature_with_windows(shell, workspaces, &synth, active_workspace_idx)
}

/// Computes an O(1) structural signature including per-window title & workspace assignment.
pub fn shell_chrome_signature_with_windows(
    shell: &ShellState,
    workspaces: &[Workspace],
    windows: &[(WindowId, String, String, WorkspaceId)],
    active_workspace_idx: usize,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(&shell.mode).hash(&mut h);
    (shell.theme_mode == dl_core::ThemeMode::Dark).hash(&mut h);
    shell.accent_color.as_str().hash(&mut h);
    shell.output.logical_size.width.hash(&mut h);
    shell.output.logical_size.height.hash(&mut h);
    shell.output.scale_120.hash(&mut h);
    shell.reduced_motion.hash(&mut h);
    shell.high_contrast.hash(&mut h);
    shell.glass_blur_pct.hash(&mut h);
    shell.glass_opacity_pct.hash(&mut h);
    shell.dock_position.to_u8().hash(&mut h);
    shell.quick_settings.airplane_mode.hash(&mut h);
    shell.clock_label.hash(&mut h);
    shell.date_label.hash(&mut h);
    shell.search_query.hash(&mut h);
    shell.quick_settings.do_not_disturb.hash(&mut h);
    shell.quick_settings.power_saver.hash(&mut h);
    shell.quick_settings.screen_brightness_pct.hash(&mut h);
    shell.quick_settings.wifi_enabled.hash(&mut h);
    shell.quick_settings.bluetooth_enabled.hash(&mut h);
    shell.quick_settings.volume_pct.hash(&mut h);
    shell.quick_settings.muted.hash(&mut h);
    shell.quick_settings.battery_pct.hash(&mut h);
    shell.quick_settings.charging.hash(&mut h);
    shell
        .pending_power_confirm
        .as_ref()
        .map(std::mem::discriminant)
        .hash(&mut h);
    workspaces.len().hash(&mut h);
    active_workspace_idx.hash(&mut h);
    shell.apps.len().hash(&mut h);
    shell.dock_pinned.hash(&mut h);
    shell.wallpaper_id.hash(&mut h);
    windows.len().hash(&mut h);
    for (wid, aid, title, wsid) in windows {
        wid.0.hash(&mut h);
        aid.hash(&mut h);
        title.hash(&mut h);
        wsid.0.hash(&mut h);
    }
    shell.notifications().len().hash(&mut h);
    for n in shell.notifications().iter().take(6) {
        n.id.hash(&mut h);
        n.title.hash(&mut h);
    }
    h.finish()
}

/// Builds the live shell `ShellA11yNode` snapshot straight from the active
/// `ComponentTree` for TalkBack / host accessibility bridges.
pub fn build_shell_a11y_snapshot(
    shell: &ShellState,
    workspaces: &[Workspace],
    running_windows: &[(WindowId, String)],
    active_workspace_idx: usize,
) -> Vec<ShellA11yNode> {
    let active_ws = workspaces
        .get(active_workspace_idx)
        .map(|w| w.id)
        .unwrap_or(WorkspaceId(1));
    let synth: Vec<(WindowId, String, String, WorkspaceId)> = running_windows
        .iter()
        .map(|(wid, aid)| (*wid, aid.clone(), aid.clone(), active_ws))
        .collect();
    build_shell_a11y_snapshot_with_windows(shell, workspaces, &synth, active_workspace_idx)
}

/// Full-metadata accessibility snapshot preserving real per-workspace window nodes.
pub fn build_shell_a11y_snapshot_with_windows(
    shell: &ShellState,
    workspaces: &[Workspace],
    windows: &[(WindowId, String, String, WorkspaceId)],
    active_workspace_idx: usize,
) -> Vec<ShellA11yNode> {
    let logical = shell.output.logical_size;
    let (mut tree, _) =
        build_shell_tree_with_windows(shell, workspaces, windows, active_workspace_idx);
    tree.layout(Size::new(logical.width.max(1), logical.height.max(1)));
    tree.last_a11y_tree
        .nodes
        .iter()
        .map(|n| {
            let cmd = n
                .action_command
                .clone()
                .or_else(|| infer_shell_command_for_label(&n.label, shell));
            ShellA11yNode {
                id: n.id,
                parent_id: n.parent_id,
                child_ids: n.child_ids.clone(),
                role: format!("{:?}", n.role),
                label: n.label.clone(),
                description: n.description.clone(),
                value_text: n.value_text.clone(),
                bounds: n.bounds,
                focused: n.focused,
                checked: n.checked,
                disabled: n.disabled,
                editable: n.editable,
                scrollable: n.scrollable,
                command: cmd,
            }
        })
        .collect()
}

fn infer_shell_command_for_label(label: &str, shell: &ShellState) -> Option<String> {
    match label {
        "Wi-Fi" => Some("shell.toggle_wifi".into()),
        "Bluetooth" => Some("shell.toggle_bluetooth".into()),
        "Dark Appearance" => Some("shell.toggle_theme".into()),
        "Do Not Disturb" => Some("shell.toggle_dnd".into()),
        "Power Saver" => Some("shell.toggle_power_saver".into()),
        "Notifications" => Some("shell.open_notifications".into()),
        "Overview" => Some("shell.open_overview".into()),
        "Launcher" => Some("shell.open_launcher".into()),
        "Quick Settings" => Some("shell.open_quick_settings".into()),
        "Dismiss All" => Some("shell.dismiss_toasts".into()),
        "New Workspace" => Some("shell.add_workspace".into()),
        "Settings" | "Display & System Settings" => {
            Some("shell.launch.org.dl.settings.desktop".into())
        }
        "About" => Some("shell.launch.org.dl.about.desktop".into()),
        "Lock Screen" => Some("shell.lock".into()),
        "Switch User" => Some("shell.switch_user".into()),
        "Suspend" => Some("shell.power.suspend".into()),
        "Log Out" | "Log Out…" | "Confirm Log Out" => Some("shell.power.logout".into()),
        "Restart" | "Restart…" | "Confirm Restart" => Some("shell.power.reboot".into()),
        "Shut Down" | "Shut Down…" | "Confirm Shut Down" => Some("shell.power.poweroff".into()),
        other => shell
            .apps
            .iter()
            .find(|a| a.name == other)
            .map(|a| format!("shell.launch.{}", a.desktop_id)),
    }
}

/// Dispatches a pointer/touch tap at logical `(x, y)` directly into the active
/// DLKit shell `ComponentTree` and returns any emitted `CommandId`s.
pub fn hit_test_shell_kit_commands(
    shell: &ShellState,
    workspaces: &[Workspace],
    running_windows: &[(WindowId, String)],
    active_workspace_idx: usize,
    pos: dl_core::Point,
) -> Vec<CommandId> {
    let active_ws = workspaces
        .get(active_workspace_idx)
        .map(|w| w.id)
        .unwrap_or(WorkspaceId(1));
    let synth: Vec<(WindowId, String, String, WorkspaceId)> = running_windows
        .iter()
        .map(|(wid, aid)| (*wid, aid.clone(), aid.clone(), active_ws))
        .collect();
    hit_test_shell_kit_commands_with_windows(shell, workspaces, &synth, active_workspace_idx, pos)
}

/// Full-metadata tap hit-testing matching `render_shell_kit_layers_with_windows`.
pub fn hit_test_shell_kit_commands_with_windows(
    shell: &ShellState,
    workspaces: &[Workspace],
    windows: &[(WindowId, String, String, WorkspaceId)],
    active_workspace_idx: usize,
    pos: dl_core::Point,
) -> Vec<CommandId> {
    let logical = shell.output.logical_size;
    let (mut tree, _) =
        build_shell_tree_with_windows(shell, workspaces, windows, active_workspace_idx);
    tree.layout(Size::new(logical.width.max(1), logical.height.max(1)));
    let _ = tree.dispatch_event(dl_kit::runtime::UiEvent::PointerDown {
        pos,
        button: dl_kit::runtime::PointerButton::Primary,
        kind: dl_kit::runtime::PointerKind::Mouse,
        modifiers: dl_kit::runtime::Modifiers::NONE,
        click_count: 1,
    });
    let _ = tree.dispatch_event(dl_kit::runtime::UiEvent::PointerUp {
        pos,
        button: dl_kit::runtime::PointerButton::Primary,
        kind: dl_kit::runtime::PointerKind::Mouse,
        modifiers: dl_kit::runtime::Modifiers::NONE,
    });
    tree.take_commands()
}

/// Tight RGBA canvases rendered by `dl_shell::kit_view` (`ComponentTree` + `Painter`)
/// for live compositor composition over `SceneBuilder::build_backdrop_and_windows`.
pub struct ShellKitLayers {
    pub generation: u64,
    pub top_bar: (Rect, Canvas),
    pub dock: (Rect, Canvas),
    pub overlay: Option<(Rect, Canvas)>,
}

fn render_subtree_layer(
    tree: &mut ComponentTree,
    theme: &dl_kit::KitTheme,
    node_key: &str,
) -> Option<(Rect, Canvas)> {
    let bounds = tree.find_by_key(node_key).and_then(|id| tree.bounds(id))?;
    if bounds.width == 0 || bounds.height == 0 {
        return None;
    }
    let sc_120 = theme.scale_120();
    let mut canvas = Canvas::new(
        dl_core::scale_120_to_phys_u32(bounds.width, sc_120).max(1) as usize,
        dl_core::scale_120_to_phys_u32(bounds.height, sc_120).max(1) as usize,
        PixelFormat::RgbaPremul,
    );
    {
        let mut painter = Painter::new(&mut canvas, theme, None, None);
        painter.translate(-bounds.x, -bounds.y);
        painter.push_clip(bounds);
        tree.paint(&mut painter);
        painter.restore();
    }
    Some((bounds, canvas))
}

/// Renders Top Bar, floating Dock, and any active overlay (`QuickSettings`,
/// `Launcher`, `Notifications`, `SystemMenu`) as tight DLKit-backed RGBA layers.
pub fn render_shell_kit_layers(
    shell: &ShellState,
    workspaces: &[Workspace],
    running_windows: &[(WindowId, String)],
    active_workspace_idx: usize,
) -> ShellKitLayers {
    let active_ws = workspaces
        .get(active_workspace_idx)
        .map(|w| w.id)
        .unwrap_or(WorkspaceId(1));
    let synth: Vec<(WindowId, String, String, WorkspaceId)> = running_windows
        .iter()
        .map(|(wid, aid)| (*wid, aid.clone(), aid.clone(), active_ws))
        .collect();
    render_shell_kit_layers_with_windows(shell, workspaces, &synth, active_workspace_idx)
}

/// Full-metadata shell layer rendering exposing real per-workspace windows in Overview & Launcher.
pub fn render_shell_kit_layers_with_windows(
    shell: &ShellState,
    workspaces: &[Workspace],
    windows: &[(WindowId, String, String, WorkspaceId)],
    active_workspace_idx: usize,
) -> ShellKitLayers {
    let logical = shell.output.logical_size;
    let w = logical.width.max(1);
    let h = logical.height.max(1);
    let (mut tree, _root) =
        build_shell_tree_with_windows(shell, workspaces, windows, active_workspace_idx);
    tree.layout(Size::new(w, h));
    let theme = tree.environment().to_kit_theme();
    let top_bar = render_subtree_layer(&mut tree, &theme, "shell-top-bar").unwrap_or_else(|| {
        let sc = theme.scale_120();
        (
            Rect::new(0, 0, w, 30),
            Canvas::new(
                dl_core::scale_120_to_phys_u32(w, sc).max(1) as usize,
                dl_core::scale_120_to_phys_u32(30, sc).max(1) as usize,
                PixelFormat::RgbaPremul,
            ),
        )
    });
    let dock = render_subtree_layer(&mut tree, &theme, "shell-dock").unwrap_or_else(|| {
        let sc = theme.scale_120();
        (
            Rect::new(0, h as i32 - 64, w, 64),
            Canvas::new(
                dl_core::scale_120_to_phys_u32(w, sc).max(1) as usize,
                dl_core::scale_120_to_phys_u32(64, sc).max(1) as usize,
                PixelFormat::RgbaPremul,
            ),
        )
    });
    let overlay_key = match shell.mode {
        ShellMode::QuickSettings => Some("shell-quick-settings"),
        ShellMode::Launcher => Some("shell-launcher"),
        ShellMode::Overview => Some("shell-overview"),
        ShellMode::Notifications => Some("shell-notifications"),
        ShellMode::SystemMenu => Some("shell-system-menu"),
        _ => (!shell.notifications().is_empty()).then_some("shell-toasts"),
    };
    let overlay = overlay_key.and_then(|k| render_subtree_layer(&mut tree, &theme, k));
    let generation =
        shell_chrome_signature_with_windows(shell, workspaces, windows, active_workspace_idx);
    ShellKitLayers {
        generation,
        top_bar,
        dock,
        overlay,
    }
}

/// Renders active DLKit-backed Shell chrome overlay (`QuickSettings`, `Launcher`,
/// or `Notifications` toasts) directly onto a transparent RGBA `Canvas` so
/// `dl-compositor` composites live DLKit components without occluding client windows.
pub fn render_shell_kit_overlay(
    shell: &ShellState,
    workspaces: &[Workspace],
    running_windows: &[(WindowId, String)],
    active_workspace_idx: usize,
) -> Option<(Rect, Canvas)> {
    render_shell_kit_layers(shell, workspaces, running_windows, active_workspace_idx).overlay
}

/// Translates DLKit Shell component `CommandId` emissions directly into real
/// `ShellAction`s / `ShellState` mutations so controls are never visual-only.
pub fn dispatch_shell_kit_command(command: &CommandId, shell: &mut ShellState) -> Vec<ShellAction> {
    dispatch_shell_kit_command_in_workspaces(command, shell, &[])
}

/// Variant resolving `shell.workspace.<index>` directly against real `WorkspaceId`s.
pub fn dispatch_shell_kit_command_in_workspaces(
    command: &CommandId,
    shell: &mut ShellState,
    workspaces: &[Workspace],
) -> Vec<ShellAction> {
    let id = command.as_str();
    if let Some(desktop_id) = id.strip_prefix("shell.launch.") {
        shell.mode = ShellMode::Desktop;
        return vec![ShellAction::LaunchApp {
            desktop_id: desktop_id.to_owned(),
        }];
    }
    if let Some(ws_idx_s) = id.strip_prefix("shell.workspace.") {
        if let Ok(idx) = ws_idx_s.parse::<usize>() {
            shell.mode = ShellMode::Desktop;
            if let Some(ws) = workspaces.get(idx) {
                return vec![ShellAction::SwitchWorkspace(ws.id)];
            }
            return vec![ShellAction::SwitchWorkspace(dl_core::WorkspaceId(
                (idx + 1) as u32,
            ))];
        }
        return Vec::new();
    }
    if let Some(pct_s) = id.strip_prefix("shell.brightness.") {
        if let Ok(pct) = pct_s.parse::<u8>() {
            shell.quick_settings.screen_brightness_pct = pct.clamp(25, 100);
        }
        return Vec::new();
    }
    if let Some(pct_s) = id.strip_prefix("shell.volume.") {
        if let Ok(pct) = pct_s.parse::<u8>() {
            shell.quick_settings.volume_pct = Some(pct.min(100));
            shell.quick_settings.muted = pct == 0;
        }
        return Vec::new();
    }
    if let Some(wid_s) = id.strip_prefix("shell.focus.") {
        if let Ok(wid) = wid_s.parse::<u64>() {
            shell.mode = ShellMode::Desktop;
            return vec![ShellAction::FocusWindow(WindowId(wid))];
        }
        return Vec::new();
    }
    if let Some(wid_s) = id.strip_prefix("shell.close.") {
        if let Ok(wid) = wid_s.parse::<u64>() {
            return vec![ShellAction::CloseWindow(WindowId(wid))];
        }
        return Vec::new();
    }
    if let Some(rest) = id.strip_prefix("shell.move_window.") {
        if let Some((wid_s, ws_s)) = rest.split_once('.') {
            if let (Ok(wid), Ok(ws_idx)) = (wid_s.parse::<u64>(), ws_s.parse::<usize>()) {
                let target_ws = workspaces
                    .get(ws_idx)
                    .map(|w| w.id)
                    .unwrap_or(WorkspaceId((ws_idx + 1) as u32));
                return vec![ShellAction::MoveWindowToWorkspace {
                    id: WindowId(wid),
                    workspace: target_ws,
                }];
            }
        }
        return Vec::new();
    }
    if let Some(pos_s) = id.strip_prefix("shell.set_dock_position.") {
        shell.dock_position = dl_core::DockPosition::from_name(pos_s);
        return Vec::new();
    }
    if let Some(nid_s) = id.strip_prefix("shell.dismiss_notification.") {
        if let Ok(nid) = nid_s.parse::<u64>() {
            shell.dismiss_notification(nid);
        }
        return Vec::new();
    }
    match id {
        "shell.toggle_airplane" => {
            shell.quick_settings.airplane_mode = !shell.quick_settings.airplane_mode;
            Vec::new()
        }
        "shell.toggle_theme" => {
            let next = if shell.theme_mode == ThemeMode::Dark {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
            shell.theme_mode = next;
            vec![ShellAction::SetThemeMode(next)]
        }
        "shell.toggle_wifi" => {
            if let Some(v) = shell.quick_settings.wifi_enabled.as_mut() {
                *v = !*v;
            }
            Vec::new()
        }
        "shell.toggle_bluetooth" => {
            if let Some(v) = shell.quick_settings.bluetooth_enabled.as_mut() {
                *v = !*v;
            }
            Vec::new()
        }
        "shell.toggle_mute" => {
            shell.quick_settings.muted = !shell.quick_settings.muted;
            Vec::new()
        }
        "shell.toggle_dnd" => {
            shell.quick_settings.do_not_disturb = !shell.quick_settings.do_not_disturb;
            Vec::new()
        }
        "shell.toggle_power_saver" => {
            shell.quick_settings.power_saver = !shell.quick_settings.power_saver;
            Vec::new()
        }
        "shell.dismiss_toasts" => {
            shell.dismiss_all_notifications();
            shell.mode = ShellMode::Desktop;
            Vec::new()
        }
        "shell.add_workspace" => {
            let next = workspaces.len() + 1;
            vec![ShellAction::AddWorkspace {
                name: format!("Workspace {next}"),
            }]
        }
        "shell.open_system_menu" => {
            shell.toggle_mode(ShellMode::SystemMenu);
            Vec::new()
        }
        "shell.open_overview" => {
            shell.toggle_mode(ShellMode::Overview);
            Vec::new()
        }
        "shell.open_launcher" => {
            shell.toggle_mode(ShellMode::Launcher);
            Vec::new()
        }
        "shell.open_quick_settings" => {
            shell.toggle_mode(ShellMode::QuickSettings);
            Vec::new()
        }
        "shell.open_notifications" => {
            shell.toggle_mode(ShellMode::Notifications);
            Vec::new()
        }
        "shell.lock" => {
            shell.pending_power_confirm = None;
            shell.session_locked = true;
            shell.mode = ShellMode::Desktop;
            vec![ShellAction::LockSession, ShellAction::Redraw]
        }
        "shell.switch_user" => {
            shell.pending_power_confirm = None;
            shell.mode = ShellMode::Desktop;
            vec![ShellAction::SwitchUser, ShellAction::Redraw]
        }
        "shell.power.suspend" => {
            shell.pending_power_confirm = None;
            shell.mode = ShellMode::Desktop;
            vec![
                ShellAction::RequestPower(dl_ipc::PowerAction::Suspend),
                ShellAction::Redraw,
            ]
        }
        "shell.power.logout" => confirm_or_request_power(shell, dl_ipc::PowerAction::Logout),
        "shell.power.reboot" => confirm_or_request_power(shell, dl_ipc::PowerAction::Reboot),
        "shell.power.poweroff" => confirm_or_request_power(shell, dl_ipc::PowerAction::PowerOff),
        _ => Vec::new(),
    }
}

fn confirm_or_request_power(
    shell: &mut ShellState,
    action: dl_ipc::PowerAction,
) -> Vec<ShellAction> {
    if shell.pending_power_confirm == Some(action) {
        shell.pending_power_confirm = None;
        shell.mode = ShellMode::Desktop;
        vec![ShellAction::RequestPower(action), ShellAction::Redraw]
    } else {
        shell.pending_power_confirm = Some(action);
        shell.mode = ShellMode::SystemMenu;
        vec![ShellAction::Redraw]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::{Insets, OutputInfo, PlatformCapabilities, Rotation, Size, WindowManager};
    use dl_ipc::AppEntry;

    #[test]
    fn kit_shell_composes_topbar_dock_quick_settings_and_launcher() {
        let out = OutputInfo::from_logical(
            1,
            Size::new(1280, 720),
            180,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let wm = WindowManager::new();
        let mut shell = ShellState::new(out, PlatformCapabilities::minimal());
        shell.set_apps(vec![AppEntry {
            desktop_id: "org.dl.edit.desktop".into(),
            name: "Edit".into(),
            comment: "Editor".into(),
            icon: "text-editor".into(),
            categories: vec!["Utility".into()],
            terminal: false,
        }]);
        shell.pin_app("org.dl.edit.desktop");
        shell.mode = ShellMode::QuickSettings;

        let (mut tree, _root) = build_shell_tree(&shell, wm.workspaces(), &[], 0);
        tree.layout(Size::new(1280, 720));
        assert!(tree.find_by_key("shell-top-bar").is_some());
        assert!(tree.find_by_key("shell-dock").is_some());
        assert!(tree.find_by_key("shell-quick-settings").is_some());
        assert!(tree
            .last_a11y_tree
            .nodes
            .iter()
            .any(|n| n.label == "Control Center"));

        // Tight ShellKitLayers render non-empty top bar, dock, and overlay canvases.
        let layers = render_shell_kit_layers(&shell, wm.workspaces(), &[], 0);
        assert!(layers.top_bar.0.height > 0 && layers.top_bar.1.as_bytes().iter().any(|&b| b != 0));
        assert!(layers.dock.0.height > 0 && layers.dock.1.as_bytes().iter().any(|&b| b != 0));
        let (rect, canvas) = layers.overlay.unwrap();
        assert!(rect.width > 0 && rect.height > 0);
        assert!(canvas.as_bytes().iter().any(|&b| b != 0));

        // Real command dispatch maps back to ShellAction / ShellState mutations.
        let actions = dispatch_shell_kit_command(
            &CommandId::new("shell.launch.org.dl.edit.desktop"),
            &mut shell,
        );
        assert_eq!(
            actions,
            vec![ShellAction::LaunchApp {
                desktop_id: "org.dl.edit.desktop".into()
            }]
        );
        assert_eq!(shell.mode, ShellMode::Desktop);
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.toggle_dnd"), &mut shell);
        assert!(shell.quick_settings.do_not_disturb);

        shell.mode = ShellMode::Launcher;
        let (mut ltree, _) = build_shell_tree(&shell, wm.workspaces(), &[], 0);
        ltree.layout(Size::new(1280, 720));
        assert!(ltree.find_by_key("shell-launcher").is_some());

        // Exercise interactive callbacks directly on mounted DLKit shell components.
        let ws_actions = dispatch_shell_kit_command_in_workspaces(
            &CommandId::new("shell.workspace.0"),
            &mut shell,
            wm.workspaces(),
        );
        assert_eq!(
            ws_actions,
            vec![ShellAction::SwitchWorkspace(wm.workspaces()[0].id)]
        );
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.brightness.62"), &mut shell);
        assert_eq!(shell.quick_settings.screen_brightness_pct, 62);
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.toggle_power_saver"), &mut shell);
        assert!(shell.quick_settings.power_saver);
        let pwr_first =
            dispatch_shell_kit_command(&CommandId::new("shell.power.logout"), &mut shell);
        assert_eq!(pwr_first, vec![ShellAction::Redraw]);
        assert_eq!(
            shell.pending_power_confirm,
            Some(dl_ipc::PowerAction::Logout)
        );
        assert_eq!(shell.mode, ShellMode::SystemMenu);
        let pwr_confirm =
            dispatch_shell_kit_command(&CommandId::new("shell.power.logout"), &mut shell);
        assert_eq!(
            pwr_confirm,
            vec![
                ShellAction::RequestPower(dl_ipc::PowerAction::Logout),
                ShellAction::Redraw
            ]
        );
        assert_eq!(shell.pending_power_confirm, None);

        for mode in [
            ShellMode::Overview,
            ShellMode::Notifications,
            ShellMode::SystemMenu,
        ] {
            shell.mode = mode;
            let layers_m = render_shell_kit_layers(&shell, wm.workspaces(), &[], 0);
            assert!(
                layers_m.overlay.is_some(),
                "mode {mode:?} must render live overlay"
            );
            let sig = shell_chrome_signature(&shell, wm.workspaces(), &[], 0);
            assert_eq!(layers_m.generation, sig);
        }

        // Snapshot exposes hierarchical actionable virtual accessibility nodes and real hit-testing works.
        shell.mode = ShellMode::QuickSettings;
        let snap = build_shell_a11y_snapshot(&shell, wm.workspaces(), &[], 0);
        let cc_node = snap
            .iter()
            .find(|n| n.label == "Control Center")
            .expect("Control Center a11y node");
        assert!(cc_node.bounds.width >= 260 && cc_node.bounds.height >= 300);
        let edit_dock = snap
            .iter()
            .find(|n| n.label == "Edit")
            .expect("Dock Edit a11y node");
        assert_eq!(
            edit_dock.command.as_deref(),
            Some("shell.launch.org.dl.edit.desktop")
        );
        // Dock hit-test launches pinned app directly from rendered kit_view geometry.
        let dx = edit_dock.bounds.x + (edit_dock.bounds.width as i32 / 2);
        let dy = edit_dock.bounds.y + (edit_dock.bounds.height as i32 / 2);
        let dock_cmds = hit_test_shell_kit_commands(
            &shell,
            wm.workspaces(),
            &[],
            0,
            dl_core::Point { x: dx, y: dy },
        );
        assert_eq!(
            dock_cmds,
            vec![CommandId::new("shell.launch.org.dl.edit.desktop")]
        );
        // Verify DockPosition Left/Right/Bottom preserve upright square icons & single Dock.
        for pos in dl_core::DockPosition::ALL {
            shell.dock_position = pos;
            let (mut dtree, _) = build_shell_tree(&shell, wm.workspaces(), &[], 0);
            dtree.layout(Size::new(1280, 720));
            let dock_id = dtree.find_by_key("shell-dock").expect("shell-dock");
            let db = dtree.bounds(dock_id).expect("dock bounds");
            let item_id = dtree
                .find_by_key("dock-org.dl.edit.desktop")
                .expect("dock item");
            let ib = dtree.bounds(item_id).expect("dock item bounds");
            assert_eq!(
                ib.width, ib.height,
                "{pos:?} Dock icons must stay upright square"
            );
            if pos.is_vertical() {
                assert!(db.height > db.width, "{pos:?} Dock must orient vertically");
            } else {
                assert!(
                    db.width > db.height,
                    "{pos:?} Dock must orient horizontally"
                );
            }
        }
        shell.dock_position = dl_core::DockPosition::Bottom;
        // Rotation preserves active workspace ID and shell mode cleanly.
        let active_ws = wm.active_workspace();
        let rot = OutputInfo::from_logical(
            1,
            Size::new(720, 1280),
            180,
            120_000,
            Rotation::Rotate90,
            Insets::zero(),
        );
        shell.on_output_changed(rot);
        assert_eq!(shell.mode, ShellMode::QuickSettings);
        assert_eq!(wm.active_workspace(), active_ws);

        // `build_backdrop_and_windows` omits duplicated Top Bar / Dock / Launcher chrome.
        let full = crate::scene::SceneBuilder::build(
            &shell,
            wm.workspaces(),
            &[],
            wm.active_workspace(),
            &[],
        );
        let backdrop_only = crate::scene::SceneBuilder::build_backdrop_and_windows(
            &shell,
            wm.workspaces(),
            &[],
            wm.active_workspace(),
            &[],
        );
        assert!(backdrop_only.len() < full.len());
        assert!(backdrop_only
            .iter()
            .any(|c| matches!(c, crate::scene::SceneCommand::Wallpaper { .. })));
        assert!(!backdrop_only.iter().any(|c| matches!(
            c,
            crate::scene::SceneCommand::GlassBackdrop {
                surface: crate::scene::GlassSurface::Dock | crate::scene::GlassSurface::TopBar,
                ..
            }
        )));
    }

    #[test]
    fn hidpi_scale_2_renders_full_unclipped_topbar_dock_and_dispatches_desktop_taps() {
        let out = OutputInfo::from_logical(
            1,
            Size::new(1584, 720),
            180, // 1.5x fractional -> env.scale = ceil(1.5) = 2
            144_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let wm = WindowManager::new();
        let mut shell = ShellState::new(out, PlatformCapabilities::minimal());
        shell.mode = ShellMode::Desktop;
        shell.set_apps(vec![
            AppEntry {
                desktop_id: "org.dl.files.desktop".into(),
                name: "Files".into(),
                comment: "Files".into(),
                icon: "system-file-manager".into(),
                categories: vec!["System".into()],
                terminal: false,
            },
            AppEntry {
                desktop_id: "org.dl.terminal.desktop".into(),
                name: "Terminal".into(),
                comment: "Terminal".into(),
                icon: "utilities-terminal".into(),
                categories: vec!["System".into()],
                terminal: true,
            },
        ]);

        let layers = render_shell_kit_layers(&shell, wm.workspaces(), &[], 0);
        let (tb_rect, tb_canvas) = &layers.top_bar;
        let (dk_rect, dk_canvas) = &layers.dock;
        assert_eq!(
            tb_canvas.width() as u32,
            dl_core::scale_120_to_phys_u32(tb_rect.width, 180)
        );
        assert_eq!(
            tb_canvas.height() as u32,
            dl_core::scale_120_to_phys_u32(tb_rect.height, 180)
        );
        assert_eq!(
            dk_canvas.width() as u32,
            dl_core::scale_120_to_phys_u32(dk_rect.width, 180)
        );
        assert_eq!(
            dk_canvas.height() as u32,
            dl_core::scale_120_to_phys_u32(dk_rect.height, 180)
        );

        // Verify right half of top bar (Controls + clock) is NOT clipped away at scale=2.
        let right_has_px = (tb_canvas.height() / 2..tb_canvas.height()).any(|y| {
            let row_start = (y * tb_canvas.width() + tb_canvas.width() * 3 / 4) * 4;
            let row_end = (y * tb_canvas.width() + tb_canvas.width()) * 4;
            tb_canvas.as_bytes()[row_start..row_end]
                .iter()
                .any(|&b| b != 0)
        });
        assert!(
            right_has_px,
            "top bar right side was clipped at fractional HiDPI scale_120=180 (1.5x)"
        );

        // Verify center of dock has visible opaque/translucent pixels (glass pill + icons).
        let dock_center_has_px = (dk_canvas.height() / 2..dk_canvas.height()).any(|y| {
            let row_start = (y * dk_canvas.width() + dk_canvas.width() / 2 - 40) * 4;
            let row_end = (y * dk_canvas.width() + dk_canvas.width() / 2 + 40) * 4;
            dk_canvas.as_bytes()[row_start..row_end]
                .iter()
                .any(|&b| b != 0)
        });
        assert!(
            dock_center_has_px,
            "dock bottom center was clipped at fractional HiDPI scale_120=180 (1.5x)"
        );

        // Verify top-bar System Menu region dispatches cleanly even in Desktop mode.
        let (mut tree, _) = build_shell_tree(&shell, wm.workspaces(), &[], 0);
        tree.layout(Size::new(1584, 720));
        let bar_b = tree
            .find_by_key("shell-top-bar")
            .and_then(|id| tree.bounds(id))
            .expect("top bar bounds");
        let brand_cmds = hit_test_shell_kit_commands(
            &shell,
            wm.workspaces(),
            &[],
            0,
            dl_core::Point {
                x: bar_b.x + 48,
                y: bar_b.y + bar_b.height as i32 / 2,
            },
        );
        assert_eq!(brand_cmds, vec![CommandId::new("shell.open_system_menu")]);
        let _ = dispatch_shell_kit_command(&brand_cmds[0], &mut shell);
        assert_eq!(shell.mode, ShellMode::SystemMenu);

        let dock_l_b = tree
            .find_by_key("dock-launcher")
            .and_then(|id| tree.bounds(id))
            .expect("dock launcher bounds");
        let dock_l_cmds = hit_test_shell_kit_commands(
            &shell,
            wm.workspaces(),
            &[],
            0,
            dl_core::Point {
                x: dock_l_b.x + dock_l_b.width as i32 / 2,
                y: dock_l_b.y + dock_l_b.height as i32 / 2,
            },
        );
        assert_eq!(dock_l_cmds, vec![CommandId::new("shell.open_launcher")]);
    }

    #[test]
    fn overview_quick_settings_and_launcher_use_real_window_and_system_state() {
        let out = OutputInfo::from_logical(
            1,
            Size::new(1280, 720),
            120,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut wm = WindowManager::new();
        let ws1 = wm.active_workspace();
        let ws2 = wm.add_workspace("Code");
        let w1 = wm.create_window(
            dl_core::WindowRole::Toplevel,
            "org.dl.files.desktop",
            "Files",
            Rect::new(20, 40, 600, 400),
        );
        let w2 = wm.create_window(
            dl_core::WindowRole::Toplevel,
            "org.dl.terminal.desktop",
            "Terminal",
            Rect::new(40, 60, 600, 400),
        );
        wm.move_to_workspace(w2, ws2).unwrap();

        let mut shell = ShellState::new(out, PlatformCapabilities::minimal());
        shell.quick_settings.wifi_enabled = Some(true);
        shell.quick_settings.bluetooth_enabled = Some(false);
        shell.quick_settings.volume_pct = Some(60);
        shell.quick_settings.battery_pct = Some(84);
        shell.quick_settings.charging = true;
        shell.mode = ShellMode::Overview;

        let windows = vec![
            (w1, "org.dl.files.desktop".into(), "Files".into(), ws1),
            (w2, "org.dl.terminal.desktop".into(), "Terminal".into(), ws2),
        ];
        let (mut otree, _) = build_shell_tree_with_windows(&shell, wm.workspaces(), &windows, 0);
        otree.layout(Size::new(1280, 720));
        assert!(otree.find_by_key(&format!("ov-win-{}", w1.0)).is_some());
        assert!(otree.find_by_key(&format!("ov-win-{}", w2.0)).is_some());
        let labels: Vec<String> = otree
            .last_a11y_tree
            .nodes
            .iter()
            .map(|n| n.label.clone())
            .collect();
        assert!(
            labels.iter().any(|l| l == "1 window"),
            "each workspace shows its real window count"
        );

        // Move & close & focus commands resolve accurately.
        let mv = dispatch_shell_kit_command_in_workspaces(
            &CommandId::new(format!("shell.move_window.{}.1", w1.0)),
            &mut shell,
            wm.workspaces(),
        );
        assert_eq!(
            mv,
            vec![ShellAction::MoveWindowToWorkspace {
                id: w1,
                workspace: ws2
            }]
        );
        let focus = dispatch_shell_kit_command_in_workspaces(
            &CommandId::new(format!("shell.focus.{}", w2.0)),
            &mut shell,
            wm.workspaces(),
        );
        assert_eq!(focus, vec![ShellAction::FocusWindow(w2)]);

        // QuickSettings toggles mutate real state and emit theme action.
        shell.mode = ShellMode::QuickSettings;
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.toggle_wifi"), &mut shell);
        assert_eq!(shell.quick_settings.wifi_enabled, Some(false));
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.toggle_bluetooth"), &mut shell);
        assert_eq!(shell.quick_settings.bluetooth_enabled, Some(true));
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.toggle_mute"), &mut shell);
        assert!(shell.quick_settings.muted);
        let th = dispatch_shell_kit_command(&CommandId::new("shell.toggle_theme"), &mut shell);
        assert_eq!(th, vec![ShellAction::SetThemeMode(ThemeMode::Light)]);

        // Launcher exposes running windows & actions alongside apps.
        shell.mode = ShellMode::Launcher;
        let (mut ltree, _) = build_shell_tree_with_windows(&shell, wm.workspaces(), &windows, 0);
        ltree.layout(Size::new(1280, 720));
        let pal = ltree
            .get::<CommandPaletteComponent>(ltree.find_by_key("shell-launcher").unwrap())
            .unwrap();
        assert!(pal.commands.iter().any(|c| c.category == "Windows"));
        assert!(pal.commands.iter().any(|c| c.category == "Actions"));
    }

    #[test]
    fn system_menu_session_actions_two_step_power_and_honest_statuses() {
        let out = OutputInfo::from_logical(
            1,
            Size::new(1280, 720),
            120,
            60_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let wm = WindowManager::new();
        let mut shell = ShellState::new(out, PlatformCapabilities::minimal());
        shell.quick_settings.wifi_enabled = None;
        shell.quick_settings.bluetooth_enabled = None;
        shell.quick_settings.battery_pct = None;
        shell.quick_settings.volume_pct = None;
        shell.mode = ShellMode::QuickSettings;

        let (mut tree, _) = build_shell_tree(&shell, wm.workspaces(), &[], 0);
        tree.layout(Size::new(1280, 720));
        let bar = tree
            .get::<SystemBar>(tree.find_by_key("shell-top-bar").unwrap())
            .unwrap();
        assert!(!bar.wifi_on);
        assert!(!bar.bluetooth_on);
        assert_eq!(bar.battery_pct, None);
        let cc = tree
            .get::<ControlCenter>(tree.find_by_key("shell-quick-settings").unwrap())
            .unwrap();
        assert!(!cc.wifi_on);
        assert!(!cc.bluetooth_on);
        assert_eq!(cc.volume_pct, 0);
        assert_eq!(cc.status_text, "Unavailable");

        shell.mode = ShellMode::SystemMenu;
        let base_sig = shell_chrome_signature(&shell, wm.workspaces(), &[], 0);
        let snap = build_shell_a11y_snapshot(&shell, wm.workspaces(), &[], 0);
        for expected in [
            "Lock Screen",
            "Switch User",
            "Suspend",
            "Log Out…",
            "Restart…",
            "Shut Down…",
        ] {
            assert!(
                snap.iter().any(|n| n.label == expected),
                "missing SystemMenu item: {expected}"
            );
        }

        // Reboot requires two clicks; switching to PowerOff resets confirmation.
        assert_eq!(
            dispatch_shell_kit_command(&CommandId::new("shell.power.reboot"), &mut shell),
            vec![ShellAction::Redraw]
        );
        assert_eq!(
            shell.pending_power_confirm,
            Some(dl_ipc::PowerAction::Reboot)
        );
        assert_ne!(
            shell_chrome_signature(&shell, wm.workspaces(), &[], 0),
            base_sig
        );
        let confirm_snap = build_shell_a11y_snapshot(&shell, wm.workspaces(), &[], 0);
        assert!(confirm_snap.iter().any(|n| n.label == "Confirm Restart"));
        assert_eq!(
            dispatch_shell_kit_command(&CommandId::new("shell.power.poweroff"), &mut shell),
            vec![ShellAction::Redraw]
        );
        assert_eq!(
            shell.pending_power_confirm,
            Some(dl_ipc::PowerAction::PowerOff)
        );
        assert_eq!(
            dispatch_shell_kit_command(&CommandId::new("shell.power.poweroff"), &mut shell),
            vec![
                ShellAction::RequestPower(dl_ipc::PowerAction::PowerOff),
                ShellAction::Redraw
            ]
        );
        assert_eq!(shell.pending_power_confirm, None);

        // Suspend fires immediately matching state.rs.
        assert_eq!(
            dispatch_shell_kit_command(&CommandId::new("shell.power.suspend"), &mut shell),
            vec![
                ShellAction::RequestPower(dl_ipc::PowerAction::Suspend),
                ShellAction::Redraw
            ]
        );
        // Switch User & Lock Session match state.rs.
        assert_eq!(
            dispatch_shell_kit_command(&CommandId::new("shell.switch_user"), &mut shell),
            vec![ShellAction::SwitchUser, ShellAction::Redraw]
        );
        assert_eq!(
            dispatch_shell_kit_command(&CommandId::new("shell.lock"), &mut shell),
            vec![ShellAction::LockSession, ShellAction::Redraw]
        );
        assert!(shell.session_locked);
    }
}
