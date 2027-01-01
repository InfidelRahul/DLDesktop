//! `dl-shell`: portable pure-Rust desktop shell model, declarative scene builder,
//! and `dl-ipc` client for DroidLinux Desktop.

pub mod ipc_client;
pub mod kit_view;
pub mod scene;
pub mod state;

pub use ipc_client::{AppearanceExtSnapshot, AppearanceSnapshot, SessionClient};
pub use kit_view::{
    build_shell_tree, dispatch_shell_kit_command, render_shell_kit_layers,
    render_shell_kit_overlay, shell_app_icon, ShellKitLayers,
};
pub use scene::{GlassSurface, IconGlyph, SceneBuilder, SceneCommand};
pub use state::{
    DockItem, DragKind, Notification, QuickSettingsState, ShellAction, ShellMode, ShellState,
    WindowChrome, DOCK_RESERVED_COMPACT, DOCK_RESERVED_WIDE, MAX_NOTIFICATIONS, TOP_BAR_HEIGHT,
    TOP_BAR_HEIGHT_COMPACT,
};

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::{
        Insets, MaterialQuality, OutputInfo, PlatformCapabilities, Point, Rect, Rotation, Size,
        ThemeMode, WindowManager, WindowRole,
    };
    use dl_ipc::AppEntry;

    fn phone_output_portrait() -> OutputInfo {
        OutputInfo::from_logical(
            1,
            Size::new(412, 915),
            300,
            120_000,
            Rotation::Normal,
            Insets::new(42, 0, 24, 0),
        )
    }

    fn touch_caps() -> PlatformCapabilities {
        let mut caps = PlatformCapabilities::minimal();
        caps.graphics.hardware_acceleration = true;
        caps.graphics.blur_supported = true;
        caps.display.rotation = true;
        caps.input.touch = true;
        caps.input.pointer = false;
        caps
    }

    fn sample_apps() -> Vec<AppEntry> {
        vec![
            AppEntry {
                desktop_id: "org.dl.files.desktop".into(),
                name: "Files".into(),
                comment: "Manage files".into(),
                icon: "system-file-manager".into(),
                categories: vec!["System".into()],
                terminal: false,
            },
            AppEntry {
                desktop_id: "org.dl.terminal.desktop".into(),
                name: "Terminal".into(),
                comment: "Command shell".into(),
                icon: "utilities-terminal".into(),
                categories: vec!["System".into(), "TerminalEmulator".into()],
                terminal: false,
            },
        ]
    }

    #[test]
    fn touch_titlebar_drag_clamps_and_controls_work() {
        let mut wm = WindowManager::new();
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.terminal.desktop",
            "Terminal",
            Rect::new(20, 90, 360, 500),
        );
        wm.map_window(w1).unwrap();
        let mut shell = ShellState::new(phone_output_portrait(), touch_caps());
        let all: Vec<_> = vec![wm.window(w1).unwrap().clone()];
        let chrome = shell.window_chrome_rects(&all[0]);
        assert_eq!(
            chrome.titlebar.height,
            shell
                .resolved_theme()
                .recipes
                .window_chrome
                .titlebar_height_px
        );
        assert_eq!(chrome.titlebar.height, 42);

        // Dragging way off-screen from the center titlebar clamps into work area.
        let down = shell.on_pointer_down(
            Point {
                x: chrome.titlebar.x + 160,
                y: chrome.titlebar.y + 18,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(down.contains(&ShellAction::FocusWindow(w1)));
        let moved = shell.on_pointer_move(Point { x: -500, y: -500 }, &all);
        match moved[0] {
            ShellAction::MoveResizeWindow { id, rect } => {
                assert_eq!(id, w1);
                let work = shell.layout_inputs(1).work_area();
                assert_eq!(rect.x, work.x);
                assert_eq!(rect.y, work.y);
            }
            ref other => panic!("expected MoveResizeWindow, got {other:?}"),
        }
        assert!(shell.on_pointer_up().contains(&ShellAction::Redraw));

        // Close button emits CloseWindow.
        let close_hit = shell.on_pointer_down(
            Point {
                x: chrome.close_btn.x + 6,
                y: chrome.close_btn.y + 6,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(close_hit.contains(&ShellAction::CloseWindow(w1)));

        // Top bar strictly moves (never resizes).
        let orig = chrome.frame;
        let _ = shell.on_pointer_down(
            Point {
                x: chrome.titlebar.x + chrome.titlebar.width as i32 / 2,
                y: chrome.titlebar.y + 8,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        let moved = shell.on_pointer_move(
            Point {
                x: chrome.titlebar.x + chrome.titlebar.width as i32 / 2 + 20,
                y: chrome.titlebar.y + 18,
            },
            &all,
        );
        match moved[0] {
            ShellAction::MoveResizeWindow { rect, .. } => {
                assert_eq!(rect.width, orig.width, "top bar drag must not change width");
                assert_eq!(
                    rect.height, orig.height,
                    "top bar drag must not change height"
                );
            }
            ref other => panic!("expected move, got {other:?}"),
        }
        let _ = shell.on_pointer_up();
        // After pointer up, moving must NOT keep resizing or moving.
        let after_up = shell.on_pointer_move(Point { x: 10, y: 10 }, &all);
        assert_eq!(after_up, vec![ShellAction::ForwardToCompositor]);

        // Left edge resizes width while keeping right edge anchored.
        let _ = shell.on_pointer_down(
            Point {
                x: chrome.resize_left.x + 12,
                y: chrome.resize_left.y + 12,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        let left_resized = shell.on_pointer_move(
            Point {
                x: chrome.resize_left.x + 52,
                y: chrome.resize_left.y + 12,
            },
            &all,
        );
        match left_resized[0] {
            ShellAction::MoveResizeWindow { rect, .. } => {
                assert_eq!(
                    rect.right(),
                    orig.right(),
                    "left resize must anchor right edge"
                );
                assert!(rect.width <= orig.width);
            }
            ref other => panic!("expected left resize, got {other:?}"),
        }
        let _ = shell.on_pointer_up();

        // Bottom-right resize grip clamps to min_size (200x140).
        let _ = shell.on_pointer_down(
            Point {
                x: chrome.resize_br.x + 6,
                y: chrome.resize_br.y + 6,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        let resized = shell.on_pointer_move(
            Point {
                x: chrome.frame.x + 10,
                y: chrome.frame.y + 10,
            },
            &all,
        );
        match resized[0] {
            ShellAction::MoveResizeWindow { rect, .. } => {
                assert_eq!(rect.width, 200);
                assert_eq!(rect.height, 140);
                assert_eq!(rect.x, orig.x, "br resize must anchor left edge");
                assert_eq!(rect.y, orig.y, "br resize must anchor top edge");
            }
            ref other => panic!("expected clamped resize, got {other:?}"),
        }
        let _ = shell.on_pointer_up();
        assert_eq!(
            shell.on_pointer_move(
                Point {
                    x: chrome.frame.right() + 50,
                    y: chrome.frame.bottom() + 50
                },
                &all
            ),
            vec![ShellAction::ForwardToCompositor]
        );
    }

    #[test]
    fn dock_launches_pinned_or_restores_minimized_window() {
        let mut wm = WindowManager::new();
        let mut shell = ShellState::new(phone_output_portrait(), touch_caps());
        shell.set_apps(sample_apps());
        shell.pin_app("org.dl.files.desktop");
        shell.pin_app("org.dl.terminal.desktop");

        let regions = shell.compute_regions(wm.workspaces(), &[], wm.active_workspace());
        let (files_rect, _) = regions.dock_slots[0].clone();
        let launch = shell.on_pointer_down(
            Point {
                x: files_rect.x + 10,
                y: files_rect.y + 10,
            },
            wm.workspaces(),
            &[],
            wm.active_workspace(),
            &[],
        );
        assert!(launch.contains(&ShellAction::LaunchApp {
            desktop_id: "org.dl.files.desktop".into()
        }));

        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.files.desktop",
            "Files",
            Rect::new(16, 90, 360, 480),
        );
        wm.map_window(w1).unwrap();
        wm.minimize_window(w1).unwrap();
        let all = vec![wm.window(w1).unwrap().clone()];
        let regions2 = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let (files_rect2, item) = regions2.dock_slots[0].clone();
        assert_eq!(item.running_windows, vec![w1]);
        let restore = shell.on_pointer_down(
            Point {
                x: files_rect2.x + 10,
                y: files_rect2.y + 10,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[],
        );
        assert!(restore.contains(&ShellAction::RestoreWindow(w1)));
    }

    #[test]
    fn rotation_preserves_shell_mode_search_and_theme() {
        let mut shell = ShellState::new(phone_output_portrait(), touch_caps());
        shell.pin_app("org.dl.files.desktop");
        shell.set_apps(sample_apps());
        shell.mode = ShellMode::Launcher;
        shell.search_query = "term".into();
        shell.theme_mode = ThemeMode::Light;
        assert_eq!(shell.filtered_apps().len(), 1);
        assert_eq!(
            shell.filtered_apps()[0].desktop_id,
            "org.dl.terminal.desktop"
        );
        assert!(shell.submit_run_in_terminal("   ").is_none());
        assert_eq!(
            shell.submit_run_in_terminal("ls -la"),
            Some(ShellAction::RunInTerminal {
                command: "ls -la".into()
            })
        );

        let landscape = OutputInfo::from_logical(
            1,
            Size::new(915, 412),
            300,
            120_000,
            Rotation::Rotate90,
            Insets::new(0, 42, 16, 42),
        );
        shell.on_output_changed(landscape);
        assert_eq!(shell.mode, ShellMode::Launcher);
        assert_eq!(shell.search_query, "term");
        assert_eq!(shell.theme_mode, ThemeMode::Light);
        assert_eq!(shell.dock_pinned, vec!["org.dl.files.desktop"]);
    }

    #[test]
    fn overview_quick_settings_notifications_and_scene_slots() {
        let mut wm = WindowManager::new();
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.files.desktop",
            "Files",
            Rect::new(20, 90, 340, 400),
        );
        wm.map_window(w1).unwrap();
        let all = vec![wm.window(w1).unwrap().clone()];

        let mut shell = ShellState::new(phone_output_portrait(), PlatformCapabilities::minimal());
        assert_eq!(shell.material_policy().quality, MaterialQuality::Solid);

        // Quick settings does not fabricate Wi-Fi toggle when host lacks networking.
        shell.mode = ShellMode::QuickSettings;
        let qr = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let (wifi_rect, _) = qr.quick_toggles[0];
        let _ = shell.on_pointer_down(
            Point {
                x: wifi_rect.x + 10,
                y: wifi_rect.y + 10,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert_eq!(shell.quick_settings.wifi_enabled, None);

        // Notifications group by app_id, obey cap, and pause under DND.
        let n1 = shell.push_notification("app.a", "First", "hi").unwrap();
        let n2 = shell.push_notification("app.a", "Second", "again").unwrap();
        assert_eq!(n1, n2);
        assert_eq!(shell.notifications()[0].group_count, 2);
        for i in 0..80 {
            shell.push_notification(format!("app.{i}"), "T", "B");
        }
        assert_eq!(shell.notifications().len(), MAX_NOTIFICATIONS);
        shell.quick_settings.do_not_disturb = true;
        assert_eq!(shell.push_notification("app.new", "Hidden", "no"), None);

        // Overview emits real WindowSurfaceSlot and focuses tapped window.
        shell.mode = ShellMode::Overview;
        let scene =
            SceneBuilder::build(&shell, wm.workspaces(), &all, wm.active_workspace(), &[w1]);
        assert!(scene.iter().any(|c| matches!(c, SceneCommand::WindowSurfaceSlot { window_id, in_overview: true, .. } if *window_id == w1)));
        assert!(!scene.iter().any(|c| matches!(
            c,
            SceneCommand::RoundedRect {
                blur_hint: true,
                ..
            }
        )));

        let ov = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let (card, _, cid) = ov.overview_cards[0];
        assert_eq!(cid, w1);
        let focus = shell.on_pointer_down(
            Point {
                x: card.x + 10,
                y: card.y + 40,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(focus.contains(&ShellAction::FocusWindow(w1)));
        assert_eq!(shell.mode, ShellMode::Desktop);
    }

    #[test]
    fn desktop_is_clean_and_mobile_grid_scrolls_and_launches() {
        let wm = WindowManager::new();
        let all = Vec::new();
        let mut shell = ShellState::new(phone_output_portrait(), touch_caps());
        let mut apps = sample_apps();
        for i in 0..34 {
            apps.push(AppEntry {
                desktop_id: format!("org.test.app{i:02}.desktop"),
                name: format!("App {i:02}"),
                comment: String::new(),
                icon: String::new(),
                categories: vec![],
                terminal: false,
            });
        }
        shell.set_apps(apps);

        // Desktop mode (default): clean Horizon Glass wallpaper with zero icons.
        let desktop_regions = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        assert_eq!(shell.ui_style, dl_core::UiStyle::Desktop);
        assert!(desktop_regions.desktop_icons.is_empty());

        // Mobile mode: all non-helper apps rendered in scrollable grid.
        shell.set_ui_style(dl_core::UiStyle::Mobile);
        let r0 = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        assert!(!r0.desktop_icons.is_empty());
        let (first_rect, first_id) = r0.desktop_icons[0].clone();
        assert_eq!(first_id, "org.dl.files.desktop");

        // Dragging >= 10px scrolls without launching the touched app.
        let start = Point {
            x: first_rect.x + 12,
            y: first_rect.y + 12,
        };
        let _ = shell.on_pointer_down(start, wm.workspaces(), &all, wm.active_workspace(), &[]);
        let _ = shell.on_pointer_move(
            Point {
                x: start.x,
                y: start.y - 120,
            },
            &all,
        );
        let up = shell.on_pointer_up();
        assert!(!up
            .iter()
            .any(|a| matches!(a, ShellAction::LaunchApp { .. })));
        assert!(shell.mobile_scroll_y > 0);

        // Clean tap (< 10px) on a visible icon inside the work area launches the real app.
        let work = shell.layout_inputs(0).work_area();
        let r1 = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let (tap_rect, tap_id) = r1
            .desktop_icons
            .iter()
            .find(|(r, _)| {
                work.contains(Point {
                    x: r.x + 12,
                    y: r.y + (r.height / 2) as i32,
                })
            })
            .cloned()
            .expect("visible icon after scroll");
        let tp = Point {
            x: tap_rect.x + 12,
            y: tap_rect.y + (tap_rect.height / 2) as i32,
        };
        let _ = shell.on_pointer_down(tp, wm.workspaces(), &all, wm.active_workspace(), &[]);
        let tap_up = shell.on_pointer_up();
        assert!(tap_up.contains(&ShellAction::LaunchApp { desktop_id: tap_id }));

        // Wheel scroll adjusts mobile_scroll_y cleanly.
        let prev = shell.mobile_scroll_y;
        let _ = shell.on_scroll(
            Point { x: 100, y: 300 },
            80.0,
            &all,
            wm.active_workspace(),
            &[],
        );
        assert!(shell.mobile_scroll_y > prev);
    }

    #[test]
    fn responsive_regions_never_overflow_across_all_ratios() {
        let outputs = [
            (1584, 720, 240, Insets::new(0, 50, 0, 75)), // 3168x1440 @ 2.0x w/ cutout
            (1584, 720, 180, Insets::zero()),            // 2376x1080 @ 1.5x
            (1584, 720, 120, Insets::zero()),            // 1584x720 @ 1.0x
            (720, 1584, 240, Insets::new(48, 0, 24, 0)), // 1440x3168 @ 2.0x portrait
            (1280, 720, 180, Insets::zero()),            // 1920x1080 16:9
            (1152, 720, 267, Insets::zero()),            // 2560x1600 16:10
            (960, 720, 256, Insets::zero()),             // 2048x1536 4:3
            (720, 720, 300, Insets::zero()),             // 1800x1800 1:1
            (1720, 720, 240, Insets::zero()),            // 3440x1440 21.5:9
            (480, 800, 120, Insets::zero()),             // narrow compact split
        ];
        let mut apps = sample_apps();
        for i in 0..10 {
            apps.push(AppEntry {
                desktop_id: format!("org.dl.extra{i}.desktop"),
                name: format!("Extra {i}"),
                comment: String::new(),
                icon: String::new(),
                categories: vec![],
                terminal: false,
            });
        }
        for (lw, lh, sc, safe_insets) in outputs {
            let output = OutputInfo::from_logical(
                1,
                Size::new(lw, lh),
                sc,
                120_000,
                Rotation::Normal,
                safe_insets,
            );
            let wm = WindowManager::new();
            let mut shell = ShellState::new(output, touch_caps());
            shell.set_apps(apps.clone());
            for a in &apps {
                shell.pin_app(a.desktop_id.clone());
            }
            let safe = output.usable_bounds();
            let r = shell.compute_regions(wm.workspaces(), &[], wm.active_workspace());
            assert!(
                r.top_bar.x >= safe.x && r.top_bar.right() <= safe.right(),
                "{lw}x{lh} top_bar"
            );
            assert!(
                r.dock.x >= safe.x && r.dock.right() <= safe.right(),
                "{lw}x{lh} dock overflow"
            );
            assert!(r.dock.bottom() <= safe.bottom(), "{lw}x{lh} dock bottom");
            for (slot, _) in &r.dock_slots {
                assert!(
                    slot.x >= r.dock.x && slot.right() <= r.dock.right(),
                    "{lw}x{lh} slot overflow"
                );
            }
            assert!(
                r.btn_system_menu.right() <= r.btn_notifications.x,
                "{lw}x{lh} topbar overlap: {:?} vs {:?}",
                r.btn_system_menu,
                r.btn_notifications
            );
            if let Some(lr) = r.btn_launcher_top {
                assert!(
                    r.btn_system_menu.right() <= lr.x,
                    "{lw}x{lh} topbar launcher overlap: {:?} vs {:?}",
                    r.btn_system_menu,
                    lr
                );
            }
            if lw >= 720 && safe_insets.left + safe_insets.right == 0 {
                assert_eq!(r.top_bar.height, TOP_BAR_HEIGHT);
            } else if safe.width < 720 {
                assert_eq!(r.top_bar.height, TOP_BAR_HEIGHT_COMPACT);
            }
            let scene =
                SceneBuilder::build(&shell, wm.workspaces(), &[], wm.active_workspace(), &[]);
            assert!(
                !scene.iter().any(|c| matches!(
                    c,
                    SceneCommand::GlassBackdrop {
                        surface: GlassSurface::Dock,
                        ..
                    }
                )),
                "{lw}x{lh} legacy scene must NOT emit a duplicate Dock backdrop"
            );
            assert!(
                scene.iter().any(|c| matches!(
                    c,
                    SceneCommand::GlassBackdrop {
                        surface: GlassSurface::TopBar,
                        ..
                    }
                )),
                "{lw}x{lh} missing topbar glass backdrop"
            );
        }
    }

    #[test]
    fn spec_tokens_system_menu_focused_dock_minimize_power_saver_and_launcher_ws() {
        let wide = OutputInfo::from_logical(
            1,
            Size::new(1280, 720),
            180,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut wm = WindowManager::new();
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.files.desktop",
            "Files",
            Rect::new(60, 80, 500, 400),
        );
        wm.map_window(w1).unwrap();
        wm.focus_window(w1).unwrap();
        let all = vec![wm.window(w1).unwrap().clone()];

        let mut shell = ShellState::new(wide, touch_caps());
        shell.set_apps(sample_apps());
        shell.pin_app("org.dl.files.desktop");
        let resolved = shell.resolved_theme();
        assert_eq!(resolved.radii.window as u16, 14);
        assert_eq!(resolved.radii.dock as u16, 22);
        assert_eq!(resolved.radii.panel as u16, 19);
        assert_eq!(resolved.radii.menu as u16, 11);

        // Focused dock item click minimizes the window.
        let r = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let (files_rect, _) = r.dock_slots[0].clone();
        let act = shell.on_pointer_down(
            Point {
                x: files_rect.x + 10,
                y: files_rect.y + 10,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(act.contains(&ShellAction::MinimizeWindow(w1)));

        // Top-left logo opens System Menu; toggling clock widget updates state.
        let _ = shell.on_pointer_down(
            Point {
                x: r.btn_system_menu.x + 8,
                y: r.btn_system_menu.y + 10,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert_eq!(shell.mode, ShellMode::SystemMenu);
        assert!(!shell.system_menu_anchor_right);
        let sm = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let clock_row = sm.system_menu_items[3].0;
        let _ = shell.on_pointer_down(
            Point {
                x: clock_row.x + 16,
                y: clock_row.y + 10,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(!shell.show_clock_widget);
        assert_eq!(shell.mode, ShellMode::Desktop);

        // Power Saver reduces motion and degrades GlassBlur -> TranslucentFlat.
        shell.quick_settings.power_saver = true;
        let pol = shell.material_policy();
        assert!(pol.reduced_motion);
        assert_eq!(pol.quality, MaterialQuality::TranslucentFlat);

        // Quick Settings brightness slider updates dim overlay.
        shell.mode = ShellMode::QuickSettings;
        let qr = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        let slider = qr.qs_brightness_slider.expect("brightness slider");
        let _ = shell.on_pointer_down(
            Point {
                x: slider.x + 28,
                y: slider.y + 12,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(shell.quick_settings.screen_brightness_pct <= 35);
        let _ = shell.on_pointer_up();
        let dim_scene =
            SceneBuilder::build(&shell, wm.workspaces(), &all, wm.active_workspace(), &[w1]);
        assert!(dim_scene.iter().any(|c| matches!(c, SceneCommand::RoundedRect { color, .. } if color.r == 0 && color.g == 0 && color.b == 0 && color.a > 100)));

        // Launcher on wide desktop (>=900px) exposes live Workspaces column + New Workspace.
        shell.mode = ShellMode::Launcher;
        let lr = shell.compute_regions(wm.workspaces(), &all, wm.active_workspace());
        assert!(!lr.launcher_ws_cards.is_empty());
        assert!(lr.launcher_ws_add.is_some());
        let add_btn = lr.launcher_ws_add.unwrap();
        let add_act = shell.on_pointer_down(
            Point {
                x: add_btn.x + 12,
                y: add_btn.y + 12,
            },
            wm.workspaces(),
            &all,
            wm.active_workspace(),
            &[w1],
        );
        assert!(add_act
            .iter()
            .any(|a| matches!(a, ShellAction::AddWorkspace { .. })));

        // Unread notification badge clears upon opening Quick Settings without deleting history.
        shell.mode = ShellMode::Desktop;
        assert!(shell.push_notification("app.test", "Hi", "Body").is_some());
        assert!(shell.unread_notifications);
        shell.toggle_mode(ShellMode::QuickSettings);
        assert!(!shell.unread_notifications);
        assert_eq!(shell.notifications().len(), 1);
    }

    #[test]
    fn center_notch_splits_top_bar_and_font_weights_match_hierarchy() {
        let output = OutputInfo::from_logical(
            1,
            Size::new(1584, 720),
            240,
            120_000,
            Rotation::Normal,
            Insets::zero(),
        );
        let mut shell = ShellState::new(output, touch_caps());
        let notch = Rect::new(742, 0, 100, 32);
        shell.top_notch = Some(notch);
        shell.clock_label = "12:35".into();
        shell.date_label = "Sun, Dec 27".into();

        let wm = WindowManager::new();
        let w1 = {
            let mut m = WindowManager::new();
            let id = m.create_window(
                WindowRole::Toplevel,
                "org.dl.settings.desktop",
                "Settings",
                Rect::new(40, 60, 900, 500),
            );
            m.map_window(id).unwrap();
            m.focus_window(id).unwrap();
            m.window(id).unwrap().clone()
        };
        let r = shell.compute_regions(
            wm.workspaces(),
            std::slice::from_ref(&w1),
            wm.active_workspace(),
        );
        assert!(
            r.top_bar.height >= 38,
            "top bar must enclose notch height: {}",
            r.top_bar.height
        );
        assert!(
            r.btn_system_menu.right() <= notch.x,
            "left cluster must stay left of notch"
        );
        assert!(
            r.btn_quick_settings.x >= notch.right(),
            "right cluster must stay right of notch"
        );
        if let Some(lr) = r.btn_launcher_top {
            assert!(
                lr.x >= notch.right(),
                "launcher icon must stay right of notch"
            );
        }

        let scene = SceneBuilder::build(
            &shell,
            wm.workspaces(),
            std::slice::from_ref(&w1),
            wm.active_workspace(),
            &[w1.id],
        );
        // Focused app name in Top Bar and Window Titlebar must be bold; clock must be regular.
        let top_app_bold = scene.iter().find_map(|c| match c {
            SceneCommand::Text {
                text, bold, rect, ..
            } if text == "Settings" && rect.y == r.top_bar.y => Some(*bold),
            _ => None,
        });
        assert_eq!(
            top_app_bold,
            Some(true),
            "Top Bar active app name must be bold"
        );
        let win_title_bold = scene.iter().find_map(|c| match c {
            SceneCommand::Text {
                text, bold, rect, ..
            } if text == "Settings" && rect.y > r.top_bar.bottom() => Some(*bold),
            _ => None,
        });
        assert_eq!(
            win_title_bold,
            Some(true),
            "Window titlebar title must be bold"
        );
        let clock_bold = scene.iter().find_map(|c| match c {
            SceneCommand::Text { text, bold, .. } if text.contains("12:35") => Some(*bold),
            _ => None,
        });
        assert_eq!(
            clock_bold,
            Some(false),
            "Top Bar clock must be regular weight"
        );
    }

    #[test]
    fn titlebar_controls_left_and_right_keep_unclipped_title() {
        let mut wm = WindowManager::new();
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.settings",
            "Settings",
            Rect::new(40, 60, 640, 420),
        );
        wm.map_window(w1).unwrap();
        let all: Vec<_> = vec![wm.window(w1).unwrap().clone()];

        let overlaps = |a: Rect, b: Rect| -> bool {
            a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
        };
        for on_right in [false, true] {
            let mut shell = ShellState::new(phone_output_portrait(), touch_caps());
            shell.titlebar_buttons_right = on_right;
            let chrome = shell.window_chrome_rects(&all[0]);
            assert!(!overlaps(chrome.close_btn, chrome.min_btn));
            assert!(!overlaps(chrome.min_btn, chrome.max_btn));
            if on_right {
                assert!(chrome.min_btn.x > chrome.titlebar.x + chrome.titlebar.width as i32 / 2);
            } else {
                assert!(
                    chrome.max_btn.right() < chrome.titlebar.x + chrome.titlebar.width as i32 / 2
                );
            }
            let scene =
                SceneBuilder::build(&shell, wm.workspaces(), &all, wm.active_workspace(), &[w1]);
            let title_rect = scene
                .iter()
                .find_map(|c| match c {
                    SceneCommand::Text { rect, text, .. } if text == "Settings" => Some(*rect),
                    _ => None,
                })
                .expect("window title must be rendered");
            assert!(
                title_rect.width >= 120,
                "on_right={on_right}: title width collapsed to {}",
                title_rect.width
            );
            assert!(!overlaps(title_rect, chrome.close_btn));
            assert!(!overlaps(title_rect, chrome.min_btn));
            assert!(!overlaps(title_rect, chrome.max_btn));
        }
    }

    #[test]
    fn titlebar_double_tap_workspace_swipe_and_cancel_interaction() {
        let mut wm = WindowManager::new();
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.files",
            "Files",
            Rect::new(40, 60, 640, 420),
        );
        wm.map_window(w1).unwrap();
        let mut shell = ShellState::new(phone_output_portrait(), touch_caps());

        // 1. Double-tap inside titlebar maximizes floating window, then restores maximized window.
        let win_floating = wm.window(w1).unwrap().clone();
        let tb_pt = Point {
            x: win_floating.geometry.x + 180,
            y: win_floating.geometry.y + 12,
        };
        let acts = shell.on_titlebar_double_tap(
            tb_pt,
            std::slice::from_ref(&win_floating),
            wm.active_workspace(),
            &[w1],
        );
        assert_eq!(
            acts,
            vec![ShellAction::MaximizeWindow(w1), ShellAction::Redraw]
        );

        let mut win_max = win_floating.clone();
        win_max.state = dl_core::WindowState::Maximized;
        let acts_restore =
            shell.on_titlebar_double_tap(tb_pt, &[win_max], wm.active_workspace(), &[w1]);
        assert_eq!(
            acts_restore,
            vec![ShellAction::RestoreWindow(w1), ShellAction::Redraw]
        );

        // Double-tap in client body does not trigger maximize/restore.
        let body_pt = Point {
            x: win_floating.geometry.x + 180,
            y: win_floating.geometry.y + 180,
        };
        assert!(shell
            .on_titlebar_double_tap(body_pt, &[win_floating], wm.active_workspace(), &[w1])
            .is_empty());

        // 2. Three-finger workspace swipe respects enabled flag, threshold, and workspace bounds.
        let _ = wm.add_workspace("Work");
        let ws = wm.workspaces();
        assert!(ws.len() >= 2);
        let first_ws = ws[0].id;
        let second_ws = ws[1].id;
        assert!(shell.on_workspace_swipe(-20.0, ws, first_ws).is_empty());
        assert_eq!(
            shell.on_workspace_swipe(-120.0, ws, first_ws),
            vec![ShellAction::SwitchWorkspace(second_ws), ShellAction::Redraw]
        );
        assert!(shell.on_workspace_swipe(120.0, ws, first_ws).is_empty());
        assert_eq!(
            shell.on_workspace_swipe(120.0, ws, second_ws),
            vec![ShellAction::SwitchWorkspace(first_ws), ShellAction::Redraw]
        );
        shell.touch_config.three_finger_workspace_swipe = false;
        assert!(shell.on_workspace_swipe(-120.0, ws, first_ws).is_empty());

        // 3. cancel_interaction aborts mobile grid touch without emitting LaunchApp.
        shell.mode = ShellMode::Launcher;
        let _ = shell.on_pointer_down(Point { x: 100, y: 260 }, ws, &[], first_ws, &[]);
        shell.cancel_interaction();
        let after_cancel = shell.on_pointer_up();
        assert!(
            !after_cancel
                .iter()
                .any(|a| matches!(a, ShellAction::LaunchApp { .. })),
            "cancelled touch must never launch an app: {after_cancel:?}"
        );
    }

    #[test]
    fn dock_long_press_reorder_persistence_placements_and_overview_move() {
        use crate::state::DockIconAction;
        let mut wm = WindowManager::new();
        let ws1 = wm.active_workspace();
        let ws2 = wm.add_workspace("Work");
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "org.dl.files",
            "Files",
            Rect::new(60, 80, 720, 480),
        );
        wm.map_window(w1).unwrap();
        let all = vec![wm.window(w1).unwrap().clone()];

        let mut shell = ShellState::new(
            OutputInfo {
                id: 1,
                physical_size: Size::new(1920, 1080),
                logical_size: Size::new(1280, 720),
                scale_120: 180,
                refresh_mhz: 60_000,
                rotation: dl_core::Rotation::Normal,
                safe_area: dl_core::Insets::zero(),
            },
            touch_caps(),
        );
        shell.dock_pinned = vec![
            "org.dl.files.desktop".into(),
            "org.dl.edit.desktop".into(),
            "org.dl.terminal.desktop".into(),
        ];

        // 1. Long-press exposes real context actions without launching app.
        for pos_mode in [
            dl_core::DockPosition::Bottom,
            dl_core::DockPosition::Left,
            dl_core::DockPosition::Right,
        ] {
            shell.dock_position = pos_mode;
            let regs = shell.compute_regions(wm.workspaces(), &all, ws1);
            let first_slot = regs.dock_slots[0].0;
            let center = Point {
                x: first_slot.x + first_slot.width as i32 / 2,
                y: first_slot.y + first_slot.height as i32 / 2,
            };
            assert!(shell.on_dock_long_press(center, wm.workspaces(), &all, ws1));
            assert!(shell.dock_context_menu.is_some());
            let (_, _, acts) = shell.dock_context_menu.clone().unwrap();
            assert!(acts.contains(&DockIconAction::Unpin));
            // Running Files window offers Close + Focus/Minimize instead of Open.
            assert!(acts.contains(&DockIconAction::Close));
            shell.cancel_interaction();
            assert!(shell.dock_context_menu.is_none());
        }

        // 2. Drag-to-reorder changes order, persists atomically, never launches app, cancels cleanly.
        shell.dock_position = dl_core::DockPosition::Bottom;
        let regs = shell.compute_regions(wm.workspaces(), &all, ws1);
        let s0 = regs.dock_slots[0].0;
        let s2 = regs.dock_slots[2].0;
        let p0 = Point {
            x: s0.x + s0.width as i32 / 2,
            y: s0.y + s0.height as i32 / 2,
        };
        let p2 = Point {
            x: s2.right() - 2,
            y: s2.y + s2.height as i32 / 2,
        };
        assert!(shell.begin_dock_drag(p0, wm.workspaces(), &all, ws1));
        assert!(shell.update_dock_drag(p2, wm.workspaces(), &all, ws1));
        let acts = shell.finish_dock_drag();
        assert!(!acts
            .iter()
            .any(|a| matches!(a, ShellAction::LaunchApp { .. })));
        assert_eq!(shell.dock_pinned[2], "org.dl.files.desktop");
        assert!(acts
            .iter()
            .any(|a| matches!(a, ShellAction::SaveDockOrder { .. })));

        // Persistence round-trip.
        let tmp = std::env::temp_dir().join(format!("dl-dock-order-{}.toml", std::process::id()));
        ShellState::save_dock_order_to(&tmp, &shell.dock_pinned).unwrap();
        assert_eq!(ShellState::load_dock_order_from(&tmp), shell.dock_pinned);
        let _ = std::fs::remove_file(&tmp);

        // Cancel aborts Dock drag without reordering.
        let before = shell.dock_pinned.clone();
        assert!(shell.begin_dock_drag(p0, wm.workspaces(), &all, ws1));
        assert!(shell.update_dock_drag(p2, wm.workspaces(), &all, ws1));
        shell.cancel_interaction();
        assert_eq!(shell.dock_pinned, before);

        // 3. Overview window card drag onto workspace pill emits MoveWindowToWorkspace.
        shell.mode = ShellMode::Overview;
        let ov = shell.compute_regions(wm.workspaces(), &all, ws1);
        let (card_r, _, card_wid) = ov.overview_cards[0];
        let (ws2_pill, _) = ov
            .workspace_pills
            .iter()
            .copied()
            .find(|(_, id)| *id == ws2)
            .unwrap();
        let card_pt = Point {
            x: card_r.x + card_r.width as i32 / 2,
            y: card_r.y + card_r.height as i32 / 2,
        };
        let ws2_pt = Point {
            x: ws2_pill.x + ws2_pill.width as i32 / 2,
            y: ws2_pill.y + ws2_pill.height as i32 / 2,
        };
        assert!(shell.begin_overview_drag(card_pt, wm.workspaces(), &all, ws1));
        assert!(shell.update_overview_drag(ws2_pt, wm.workspaces(), &all, ws1));
        // Scene renders cleanly with drop-target highlight.
        let _ = SceneBuilder::build(&shell, wm.workspaces(), &all, ws1, &[w1]);
        let mv = shell.finish_overview_drag();
        assert_eq!(
            mv,
            vec![
                ShellAction::MoveWindowToWorkspace {
                    id: card_wid,
                    workspace: ws2
                },
                ShellAction::Redraw,
            ]
        );
        // Cancel Overview drag clears state without moving window.
        assert!(shell.begin_overview_drag(card_pt, wm.workspaces(), &all, ws1));
        assert!(shell.update_overview_drag(ws2_pt, wm.workspaces(), &all, ws1));
        shell.cancel_interaction();
        assert!(shell.overview_drag.is_none());
    }
}
