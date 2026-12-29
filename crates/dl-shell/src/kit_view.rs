// SPDX-License-Identifier: MIT OR Apache-2.0
//! DLKit-backed Shell composition layer translating `ShellState`, workspaces,
//! and windows into a retained `dl_kit::runtime::ComponentTree` via declarative
//! `UiNode` composition (preserving `dl-shell` state policy and `dl-compositor`
//! surface ownership).

use dl_core::{Rect, Size, WindowId, Workspace};
use dl_kit::components::*;
use dl_kit::icon_system::{AppIconId, IconName};
use dl_kit::layout::InsetsPx;
use dl_kit::overlays::ToastItem;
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
    let env = Environment {
        theme_mode: shell.theme_mode,
        accent: shell.accent_color,
        material_policy: shell.material_policy(),
        scale: (shell.output.scale_120 as f32 / 120.0)
            .ceil()
            .clamp(1.0, 4.0) as i32,
        reduce_motion: shell.quick_settings.power_saver,
        touch_first: shell.capabilities.input.touch,
        ..Environment::default()
    };
    let mut tree = ComponentTree::new(env);

    // Top bar: app/system label, workspace switcher, status clock.
    let status_bar = UiNode::new(
        StackComponent::row(12)
            .padding(InsetsPx::sym(14, 4))
            .align(MainAlign::SpaceBetween, CrossAlign::Center)
            .specs(vec![LengthSpec::Hug, LengthSpec::Hug, LengthSpec::Hug])
            .a11y(dl_kit::a11y::A11yRole::Toolbar, "Top Bar"),
    )
    .key("shell-top-bar")
    .child(UiNode::new(LabelComponent::heading("DLDesktop", 13.0)).key("shell-brand"))
    .child(
        UiNode::new(
            WorkspaceSelectorComponent::new(
                workspaces.len().max(1),
                active_workspace_idx.min(workspaces.len().saturating_sub(1)),
            )
            .command_prefix("shell.workspace."),
        )
        .key("shell-workspaces"),
    )
    .child(
        UiNode::new(LabelComponent::new(format!(
            "{}  {}",
            shell.date_label, shell.clock_label
        )))
        .key("shell-clock"),
    );

    // Dock items from pinned apps + running state.
    let mut dock = UiNode::new(
        StackComponent::row(8)
            .padding(InsetsPx::sym(12, 6))
            .align(MainAlign::Center, CrossAlign::Center)
            .a11y(dl_kit::a11y::A11yRole::Toolbar, "Dock"),
    )
    .key("shell-dock");
    for app_id in &shell.dock_pinned {
        let running = running_windows.iter().any(|(_, aid)| aid == app_id);
        let label = shell
            .apps
            .iter()
            .find(|a| &a.desktop_id == app_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| app_id.clone());
        dock = dock.child(
            UiNode::new(DockItemComponent {
                label,
                icon_id: shell_app_icon(app_id),
                running,
                command: CommandId::new(format!("shell.launch.{app_id}")),
            })
            .key(format!("dock-{app_id}")),
        );
    }

    // Center overlay layer driven by `ShellMode`.
    let overlay = match shell.mode {
        ShellMode::Launcher => {
            let cmds: Vec<CommandDescriptor> = shell
                .filtered_apps()
                .into_iter()
                .map(|a| {
                    let id = format!("shell.launch.{}", a.desktop_id);
                    CommandDescriptor::new(id.as_str(), a.name.clone()).category("Apps")
                })
                .collect();
            Some(
                UiNode::new(CommandPaletteComponent {
                    query: shell.search_query.clone(),
                    commands: cmds,
                    selected: 0,
                })
                .key("shell-launcher"),
            )
        }
        ShellMode::QuickSettings => Some(
            UiNode::new(
                SurfaceComponent::panel().a11y(dl_kit::a11y::A11yRole::Popover, "Quick Settings"),
            )
            .key("shell-quick-settings")
            .child(
                UiNode::new(StackComponent::column(10).padding(InsetsPx::all(12)))
                    .child(UiNode::new(LabelComponent::heading("Quick Settings", 15.0)))
                    .child(UiNode::new(
                        SwitchComponent::new("Do Not Disturb", shell.quick_settings.do_not_disturb)
                            .command("shell.toggle_dnd"),
                    ))
                    .child(UiNode::new(
                        SwitchComponent::new("Power Saver", shell.quick_settings.power_saver)
                            .command("shell.toggle_power_saver"),
                    ))
                    .child(UiNode::new(
                        SliderComponent::new(
                            "Brightness",
                            shell.quick_settings.screen_brightness_pct as f32 / 100.0,
                        )
                        .command_prefix("shell.brightness."),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Notifications")
                            .icon(IconName::NotificationBell)
                            .command("shell.open_notifications"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Overview")
                            .icon(IconName::Window)
                            .command("shell.open_overview"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Settings")
                            .icon(IconName::Settings)
                            .command("shell.launch.org.dl.settings.desktop"),
                    )),
            ),
        ),
        ShellMode::Overview => {
            let mut row = UiNode::new(StackComponent::row(12).padding(InsetsPx::all(12)))
                .key("shell-overview-grid");
            for (idx, ws) in workspaces.iter().enumerate() {
                let win_count = running_windows.len();
                row = row.child(
                    UiNode::new(SurfaceComponent::card())
                        .key(format!("ws-card-{}", ws.id.0))
                        .child(
                            UiNode::new(StackComponent::column(6).padding(InsetsPx::all(10)))
                                .child(UiNode::new(LabelComponent::heading(ws.name.clone(), 14.0)))
                                .child(UiNode::new(LabelComponent::muted(format!(
                                    "{win_count} windows"
                                ))))
                                .child(UiNode::new(
                                    ButtonComponent::new(if idx == active_workspace_idx {
                                        "Active"
                                    } else {
                                        "Switch"
                                    })
                                    .command(format!("shell.workspace.{idx}").as_str()),
                                )),
                        ),
                );
            }
            Some(
                UiNode::new(
                    SurfaceComponent::panel()
                        .a11y(dl_kit::a11y::A11yRole::Dialog, "Workspaces Overview"),
                )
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
                UiNode::new(
                    SurfaceComponent::panel()
                        .a11y(dl_kit::a11y::A11yRole::Popover, "Notifications"),
                )
                .key("shell-notifications")
                .child(col),
            )
        }
        ShellMode::SystemMenu => Some(
            UiNode::new(
                SurfaceComponent::panel().a11y(dl_kit::a11y::A11yRole::Menu, "System Menu"),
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
                        ButtonComponent::new("Log Out").command("shell.power.logout"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Restart").command("shell.power.reboot"),
                    ))
                    .child(UiNode::new(
                        ButtonComponent::new("Shut Down").command("shell.power.poweroff"),
                    )),
            ),
        ),
        _ => None,
    };

    // Toast stack mapped from real Shell notifications.
    let toast_items: Vec<ToastItem> = shell
        .notifications()
        .iter()
        .take(4)
        .map(|n| ToastItem {
            id: n.id,
            title: n.title.clone(),
            body: n.body.clone(),
            remaining_ms: 4000,
        })
        .collect();
    let mut column = UiNode::new(StackComponent::column(8))
        .key("shell-column")
        .child(status_bar);
    if let Some(ov) = overlay {
        column = column.child(ov.style(LayoutStyle {
            height: LengthSpec::Grow(1.0),
            ..LayoutStyle::default()
        }));
    } else {
        column = column.child(UiNode::new(OverlayContainerComponent).style(LayoutStyle {
            height: LengthSpec::Grow(1.0),
            ..LayoutStyle::default()
        }));
    }
    if !toast_items.is_empty() {
        column = column
            .child(UiNode::new(ToastHostComponent { items: toast_items }).key("shell-toasts"));
    }
    column = column.child(dock);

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
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(&shell.mode).hash(&mut h);
    (shell.theme_mode == dl_core::ThemeMode::Dark).hash(&mut h);
    shell.accent_color.as_str().hash(&mut h);
    shell.output.logical_size.width.hash(&mut h);
    shell.output.logical_size.height.hash(&mut h);
    shell.output.scale_120.hash(&mut h);
    shell.clock_label.hash(&mut h);
    shell.date_label.hash(&mut h);
    shell.search_query.hash(&mut h);
    shell.quick_settings.do_not_disturb.hash(&mut h);
    shell.quick_settings.power_saver.hash(&mut h);
    shell.quick_settings.screen_brightness_pct.hash(&mut h);
    workspaces.len().hash(&mut h);
    active_workspace_idx.hash(&mut h);
    shell.dock_pinned.hash(&mut h);
    running_windows.len().hash(&mut h);
    for (wid, aid) in running_windows {
        wid.0.hash(&mut h);
        aid.hash(&mut h);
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
    let logical = shell.output.logical_size;
    let (mut tree, _) = build_shell_tree(shell, workspaces, running_windows, active_workspace_idx);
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
        "Do Not Disturb" => Some("shell.toggle_dnd".into()),
        "Power Saver" => Some("shell.toggle_power_saver".into()),
        "Notifications" => Some("shell.open_notifications".into()),
        "Overview" => Some("shell.open_overview".into()),
        "Launcher" => Some("shell.open_launcher".into()),
        "Quick Settings" => Some("shell.open_quick_settings".into()),
        "Dismiss All" => Some("shell.dismiss_toasts".into()),
        "New Workspace" => Some("shell.add_workspace".into()),
        "Settings" => Some("shell.launch.org.dl.settings.desktop".into()),
        "About" => Some("shell.launch.org.dl.about.desktop".into()),
        "Log Out" => Some("shell.power.logout".into()),
        "Restart" => Some("shell.power.reboot".into()),
        "Shut Down" => Some("shell.power.poweroff".into()),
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
    let logical = shell.output.logical_size;
    let (mut tree, _) = build_shell_tree(shell, workspaces, running_windows, active_workspace_idx);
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
    let mut canvas = Canvas::new(
        bounds.width as usize,
        bounds.height as usize,
        PixelFormat::Argb8888,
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
    let logical = shell.output.logical_size;
    let w = logical.width.max(1);
    let h = logical.height.max(1);
    let (mut tree, _root) =
        build_shell_tree(shell, workspaces, running_windows, active_workspace_idx);
    tree.layout(Size::new(w, h));
    let theme = tree.environment().to_kit_theme();
    let top_bar = render_subtree_layer(&mut tree, &theme, "shell-top-bar").unwrap_or_else(|| {
        (
            Rect::new(0, 0, w, 30),
            Canvas::new(w as usize, 30, PixelFormat::Argb8888),
        )
    });
    let dock = render_subtree_layer(&mut tree, &theme, "shell-dock").unwrap_or_else(|| {
        (
            Rect::new(0, h as i32 - 64, w, 64),
            Canvas::new(w as usize, 64, PixelFormat::Argb8888),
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
        shell_chrome_signature(shell, workspaces, running_windows, active_workspace_idx);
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
    match id {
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
        "shell.power.logout" => {
            shell.mode = ShellMode::Desktop;
            vec![ShellAction::RequestPower(dl_ipc::PowerAction::Logout)]
        }
        "shell.power.reboot" => {
            shell.mode = ShellMode::Desktop;
            vec![ShellAction::RequestPower(dl_ipc::PowerAction::Reboot)]
        }
        "shell.power.poweroff" => {
            shell.mode = ShellMode::Desktop;
            vec![ShellAction::RequestPower(dl_ipc::PowerAction::PowerOff)]
        }
        _ => Vec::new(),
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
            .any(|n| n.label == "Do Not Disturb"));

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
        let pwr = dispatch_shell_kit_command(&CommandId::new("shell.power.logout"), &mut shell);
        assert_eq!(
            pwr,
            vec![ShellAction::RequestPower(dl_ipc::PowerAction::Logout)]
        );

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
        let dnd_node = snap
            .iter()
            .find(|n| n.label == "Do Not Disturb")
            .expect("DND a11y node");
        assert_eq!(dnd_node.command.as_deref(), Some("shell.toggle_dnd"));
        assert!(
            dnd_node.parent_id.is_some(),
            "QuickSettings switch must preserve semantic parent"
        );
        let edit_dock = snap
            .iter()
            .find(|n| n.label == "Edit")
            .expect("Dock Edit a11y node");
        assert_eq!(
            edit_dock.command.as_deref(),
            Some("shell.launch.org.dl.edit.desktop")
        );
        let cx = dnd_node.bounds.x + (dnd_node.bounds.width as i32 / 2);
        let cy = dnd_node.bounds.y + (dnd_node.bounds.height as i32 / 2);
        let hit_cmds = hit_test_shell_kit_commands(
            &shell,
            wm.workspaces(),
            &[],
            0,
            dl_core::Point { x: cx, y: cy },
        );
        assert_eq!(hit_cmds, vec![CommandId::new("shell.toggle_dnd")]);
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
}
