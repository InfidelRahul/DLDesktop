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
    mount_root, CommandDescriptor, CommandId, ComponentTree, CrossAlign, Environment,
    LayoutStyle, LengthSpec, MainAlign, NodeId, Painter, UiNode,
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
        scale: (shell.output.scale_120 as f32 / 120.0).ceil().clamp(1.0, 4.0) as i32,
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
            .specs(vec![LengthSpec::Hug, LengthSpec::Hug, LengthSpec::Hug]),
    )
    .key("shell-top-bar")
    .child(UiNode::new(LabelComponent::heading("DLDesktop", 13.0)).key("shell-brand"))
    .child(
        UiNode::new(WorkspaceSelectorComponent {
            count: workspaces.len().max(1),
            active: active_workspace_idx.min(workspaces.len().saturating_sub(1)),
            on_select: None,
        })
        .key("shell-workspaces"),
    )
    .child(UiNode::new(LabelComponent::new(format!("{}  {}", shell.date_label, shell.clock_label))).key("shell-clock"));

    // Dock items from pinned apps + running state.
    let mut dock = UiNode::new(
        StackComponent::row(8)
            .padding(InsetsPx::sym(12, 6))
            .align(MainAlign::Center, CrossAlign::Center),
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
            UiNode::new(SurfaceComponent::panel())
                .key("shell-quick-settings")
                .child(
                    UiNode::new(StackComponent::column(10).padding(InsetsPx::all(12)))
                        .child(UiNode::new(LabelComponent::heading("Quick Settings", 15.0)))
                        .child(UiNode::new(SwitchComponent::new("Do Not Disturb", shell.quick_settings.do_not_disturb)))
                        .child(UiNode::new(SwitchComponent::new("Power Saver", shell.quick_settings.power_saver)))
                        .child(UiNode::new(SliderComponent::new(
                            "Brightness",
                            shell.quick_settings.screen_brightness_pct as f32 / 100.0,
                        )))
                        .child(UiNode::new(ButtonComponent::new("Settings").icon(IconName::Settings).command("shell.launch.org.dl.settings.desktop"))),
                ),
        ),
        _ => None,
    };

    // Toast stack mapped from real Shell notifications.
    let toast_items: Vec<ToastItem> = shell
        .notifications()
        .iter()
        .take(4)
        .map(|n| ToastItem { id: n.id, title: n.title.clone(), body: n.body.clone(), remaining_ms: 4000 })
        .collect();
    let mut column = UiNode::new(StackComponent::column(8))
        .key("shell-column")
        .child(status_bar);
    if let Some(ov) = overlay {
        column = column.child(ov.style(LayoutStyle { height: LengthSpec::Grow(1.0), ..LayoutStyle::default() }));
    } else {
        column = column.child(
            UiNode::new(OverlayContainerComponent)
                .style(LayoutStyle { height: LengthSpec::Grow(1.0), ..LayoutStyle::default() }),
        );
    }
    if !toast_items.is_empty() {
        column = column.child(UiNode::new(ToastHostComponent { items: toast_items }).key("shell-toasts"));
    }
    column = column.child(dock);

    let root = mount_root(&mut tree, column).expect("shell kit tree valid");
    (tree, root)
}

/// Tight RGBA canvases rendered by `dl_shell::kit_view` (`ComponentTree` + `Painter`)
/// for live compositor composition over `SceneBuilder::build_backdrop_and_windows`.
pub struct ShellKitLayers {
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
    let mut canvas = Canvas::new(bounds.width as usize, bounds.height as usize, PixelFormat::Argb8888);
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
    let (mut tree, _root) = build_shell_tree(shell, workspaces, running_windows, active_workspace_idx);
    tree.layout(Size::new(w, h));
    let theme = tree.environment().to_kit_theme();
    let top_bar = render_subtree_layer(&mut tree, &theme, "shell-top-bar")
        .unwrap_or_else(|| (Rect::new(0, 0, w, 30), Canvas::new(w as usize, 30, PixelFormat::Argb8888)));
    let dock = render_subtree_layer(&mut tree, &theme, "shell-dock")
        .unwrap_or_else(|| (Rect::new(0, h as i32 - 64, w, 64), Canvas::new(w as usize, 64, PixelFormat::Argb8888)));
    let overlay_key = match shell.mode {
        ShellMode::QuickSettings => Some("shell-quick-settings"),
        ShellMode::Launcher => Some("shell-launcher"),
        _ => (!shell.notifications().is_empty()).then_some("shell-toasts"),
    };
    let overlay = overlay_key.and_then(|k| render_subtree_layer(&mut tree, &theme, k));
    ShellKitLayers { top_bar, dock, overlay }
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
    let id = command.as_str();
    if let Some(desktop_id) = id.strip_prefix("shell.launch.") {
        shell.mode = ShellMode::Desktop;
        return vec![ShellAction::LaunchApp { desktop_id: desktop_id.to_owned() }];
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
        let out = OutputInfo::from_logical(1, Size::new(1280, 720), 180, 120_000, Rotation::Normal, Insets::zero());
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
        assert!(tree.last_a11y_tree.nodes.iter().any(|n| n.label == "Do Not Disturb"));

        // Tight ShellKitLayers render non-empty top bar, dock, and overlay canvases.
        let layers = render_shell_kit_layers(&shell, wm.workspaces(), &[], 0);
        assert!(layers.top_bar.0.height > 0 && layers.top_bar.1.as_bytes().iter().any(|&b| b != 0));
        assert!(layers.dock.0.height > 0 && layers.dock.1.as_bytes().iter().any(|&b| b != 0));
        let (rect, canvas) = layers.overlay.unwrap();
        assert!(rect.width > 0 && rect.height > 0);
        assert!(canvas.as_bytes().iter().any(|&b| b != 0));

        // Real command dispatch maps back to ShellAction / ShellState mutations.
        let actions = dispatch_shell_kit_command(&CommandId::new("shell.launch.org.dl.edit.desktop"), &mut shell);
        assert_eq!(actions, vec![ShellAction::LaunchApp { desktop_id: "org.dl.edit.desktop".into() }]);
        assert_eq!(shell.mode, ShellMode::Desktop);
        let _ = dispatch_shell_kit_command(&CommandId::new("shell.toggle_dnd"), &mut shell);
        assert!(shell.quick_settings.do_not_disturb);

        shell.mode = ShellMode::Launcher;
        let (mut ltree, _) = build_shell_tree(&shell, wm.workspaces(), &[], 0);
        ltree.layout(Size::new(1280, 720));
        assert!(ltree.find_by_key("shell-launcher").is_some());

        // `build_backdrop_and_windows` omits duplicated Top Bar / Dock / Launcher chrome.
        let full = crate::scene::SceneBuilder::build(&shell, wm.workspaces(), &[], wm.active_workspace(), &[]);
        let backdrop_only = crate::scene::SceneBuilder::build_backdrop_and_windows(&shell, wm.workspaces(), &[], wm.active_workspace(), &[]);
        assert!(backdrop_only.len() < full.len());
        assert!(backdrop_only.iter().any(|c| matches!(c, crate::scene::SceneCommand::Wallpaper { .. })));
        assert!(!backdrop_only.iter().any(|c| matches!(c, crate::scene::SceneCommand::GlassBackdrop { surface: crate::scene::GlassSurface::Dock | crate::scene::GlassSurface::TopBar, .. })));
    }
}
