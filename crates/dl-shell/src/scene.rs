//! Backend-agnostic declarative scene description produced by `dl-shell`.
//!
//! Compositor renderers (`dl-compositor` GLES, Linux DRM/KMS, or software fallback)
//! translate these primitives using `MaterialPolicy` without duplicating shell layout logic.

use dl_core::{ColorRgba, MaterialQuality, Rect, WindowId, WindowRecord, Workspace, WorkspaceId};

use crate::state::{QuickToggle, ShellMode, ShellState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneCommand {
    /// Solid or translucent rounded rectangle; `blur_hint` is true only under `GlassBlur`.
    RoundedRect {
        rect: Rect,
        color: ColorRgba,
        border: Option<ColorRgba>,
        radius: u16,
        blur_hint: bool,
    },
    Text {
        rect: Rect,
        text: String,
        color: ColorRgba,
        centered: bool,
        dimmed: bool,
    },
    /// Slot where the compositor renders the actual Wayland client surface texture.
    WindowSurfaceSlot {
        window_id: WindowId,
        dest: Rect,
        focused: bool,
        in_overview: bool,
    },
}

pub struct SceneBuilder;

impl SceneBuilder {
    pub fn build(
        shell: &ShellState,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
        z_order_bottom_first: &[WindowId],
    ) -> Vec<SceneCommand> {
        let tokens = shell.tokens();
        let policy = shell.material_policy();
        let blur = policy.quality == MaterialQuality::GlassBlur;
        let panel_bg = match policy.quality {
            MaterialQuality::GlassBlur => tokens.surface_translucent,
            MaterialQuality::TranslucentFlat => ColorRgba::rgba(
                tokens.surface.r,
                tokens.surface.g,
                tokens.surface.b,
                228,
            ),
            MaterialQuality::Solid => tokens.surface,
        };
        let border = Some(tokens.border_subtle);
        let full = Rect::new(0, 0, shell.output.logical_size.width, shell.output.logical_size.height);
        let regions = shell.compute_regions(workspaces, all_windows, active_workspace);

        let mut cmds = Vec::new();
        cmds.push(SceneCommand::RoundedRect {
            rect: full,
            color: tokens.background,
            border: None,
            radius: 0,
            blur_hint: false,
        });

        // 1. Floating real windows on Desktop (bottom-to-top).
        if shell.mode == ShellMode::Desktop {
            for &wid in z_order_bottom_first {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == wid && w.workspace == active_workspace && w.state.is_visible())
                else {
                    continue;
                };
                let chrome = shell.window_chrome_rects(win);
                let title_bg = if win.focused {
                    tokens.surface_elevated
                } else {
                    tokens.surface
                };
                cmds.push(SceneCommand::RoundedRect {
                    rect: chrome.frame,
                    color: tokens.surface,
                    border: Some(if win.focused { tokens.accent } else { tokens.border_subtle }),
                    radius: tokens.radius_window,
                    blur_hint: false,
                });
                cmds.push(SceneCommand::RoundedRect {
                    rect: chrome.titlebar,
                    color: title_bg,
                    border: None,
                    radius: tokens.radius_window,
                    blur_hint: blur,
                });
                cmds.push(SceneCommand::Text {
                    rect: Rect::new(
                        chrome.titlebar.x + 12,
                        chrome.titlebar.y,
                        chrome.min_btn.x.saturating_sub(chrome.titlebar.x + 16).max(0) as u32,
                        chrome.titlebar.height,
                    ),
                    text: if win.title.is_empty() {
                        if win.app_id.is_empty() { "Window".into() } else { win.app_id.clone() }
                    } else {
                        win.title.clone()
                    },
                    color: if win.focused { tokens.text_primary } else { tokens.text_secondary },
                    centered: false,
                    dimmed: !win.focused,
                });
                cmds.push(SceneCommand::RoundedRect {
                    rect: chrome.min_btn,
                    color: ColorRgba::rgb(235, 190, 68),
                    border: None,
                    radius: 8,
                    blur_hint: false,
                });
                cmds.push(SceneCommand::RoundedRect {
                    rect: chrome.max_btn,
                    color: ColorRgba::rgb(78, 196, 108),
                    border: None,
                    radius: 8,
                    blur_hint: false,
                });
                cmds.push(SceneCommand::RoundedRect {
                    rect: chrome.close_btn,
                    color: ColorRgba::rgb(232, 92, 86),
                    border: None,
                    radius: 8,
                    blur_hint: false,
                });
                cmds.push(SceneCommand::WindowSurfaceSlot {
                    window_id: win.id,
                    dest: chrome.content,
                    focused: win.focused,
                    in_overview: false,
                });
            }
        }

        // 2. Active modal overlay (Overview / Launcher / Quick Settings / Notifications).
        if shell.mode != ShellMode::Desktop {
            cmds.push(SceneCommand::RoundedRect {
                rect: full,
                color: ColorRgba::rgba(10, 14, 22, 140),
                border: None,
                radius: 0,
                blur_hint: blur,
            });
        }
        match shell.mode {
            ShellMode::Desktop => {}
            ShellMode::Overview => {
                for (rect, ws_id) in regions.workspace_pills {
                    let active = ws_id == active_workspace;
                    let label = workspaces
                        .iter()
                        .find(|w| w.id == ws_id)
                        .map(|w| w.name.clone())
                        .unwrap_or_else(|| format!("WS {}", ws_id.0));
                    cmds.push(SceneCommand::RoundedRect {
                        rect,
                        color: if active { tokens.accent } else { panel_bg },
                        border,
                        radius: 12,
                        blur_hint: blur && !active,
                    });
                    cmds.push(SceneCommand::Text {
                        rect,
                        text: label,
                        color: if active { ColorRgba::rgb(255, 255, 255) } else { tokens.text_primary },
                        centered: true,
                        dimmed: false,
                    });
                }
                if let Some(add_btn) = regions.workspace_add_btn {
                    cmds.push(SceneCommand::RoundedRect {
                        rect: add_btn,
                        color: panel_bg,
                        border,
                        radius: 12,
                        blur_hint: blur,
                    });
                    cmds.push(SceneCommand::Text {
                        rect: add_btn,
                        text: "+".into(),
                        color: tokens.text_primary,
                        centered: true,
                        dimmed: false,
                    });
                }
                for (card, close_btn, wid) in regions.overview_cards {
                    let focused = all_windows.iter().any(|w| w.id == wid && w.focused);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: card,
                        color: tokens.surface,
                        border: Some(if focused { tokens.accent } else { tokens.border_subtle }),
                        radius: tokens.radius_window,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::WindowSurfaceSlot {
                        window_id: wid,
                        dest: Rect::new(
                            card.x + 6,
                            card.y + 34,
                            card.width.saturating_sub(12),
                            card.height.saturating_sub(40),
                        ),
                        focused,
                        in_overview: true,
                    });
                    cmds.push(SceneCommand::RoundedRect {
                        rect: close_btn,
                        color: ColorRgba::rgb(232, 92, 86),
                        border: None,
                        radius: 8,
                        blur_hint: false,
                    });
                }
            }
            ShellMode::Launcher => {
                if let Some(panel) = regions.overlay_panel {
                    cmds.push(SceneCommand::RoundedRect {
                        rect: panel,
                        color: panel_bg,
                        border,
                        radius: tokens.radius_panel,
                        blur_hint: blur,
                    });
                    let search_rect = Rect::new(panel.x + 14, panel.y + 12, panel.width.saturating_sub(28), 36);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: search_rect,
                        color: tokens.surface,
                        border,
                        radius: 10,
                        blur_hint: false,
                    });
                    let search_label = if shell.search_query.is_empty() {
                        String::from("Search apps & windows")
                    } else {
                        shell.search_query.clone()
                    };
                    cmds.push(SceneCommand::Text {
                        rect: search_rect,
                        text: search_label,
                        color: if shell.search_query.is_empty() { tokens.text_secondary } else { tokens.text_primary },
                        centered: false,
                        dimmed: shell.search_query.is_empty(),
                    });
                }
                for (rect, desktop_id) in regions.launcher_slots {
                    let name = shell
                        .apps
                        .iter()
                        .find(|a| a.desktop_id == desktop_id)
                        .map(|a| a.name.clone())
                        .unwrap_or(desktop_id);
                    cmds.push(SceneCommand::RoundedRect {
                        rect,
                        color: tokens.surface_elevated,
                        border,
                        radius: 12,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Text {
                        rect,
                        text: name,
                        color: tokens.text_primary,
                        centered: true,
                        dimmed: false,
                    });
                }
            }
            ShellMode::QuickSettings => {
                if let Some(panel) = regions.overlay_panel {
                    cmds.push(SceneCommand::RoundedRect {
                        rect: panel,
                        color: panel_bg,
                        border,
                        radius: tokens.radius_panel,
                        blur_hint: blur,
                    });
                }
                for (rect, kind) in regions.quick_toggles {
                    let (label, available, active) = match kind {
                        QuickToggle::Wifi => (
                            "Wi-Fi",
                            shell.capabilities.system.networking && shell.quick_settings.wifi_enabled.is_some(),
                            shell.quick_settings.wifi_enabled.unwrap_or(false),
                        ),
                        QuickToggle::Bluetooth => (
                            "Bluetooth",
                            shell.quick_settings.bluetooth_enabled.is_some(),
                            shell.quick_settings.bluetooth_enabled.unwrap_or(false),
                        ),
                        QuickToggle::DoNotDisturb => ("DND", true, shell.quick_settings.do_not_disturb),
                        QuickToggle::RotationLock => (
                            "Lock Rot",
                            shell.capabilities.display.rotation,
                            shell.quick_settings.rotation_locked,
                        ),
                        QuickToggle::ThemeMode => (
                            match shell.theme_mode {
                                dl_core::ThemeMode::Dark => "Dark",
                                dl_core::ThemeMode::Light => "Light",
                            },
                            true,
                            true,
                        ),
                        QuickToggle::ReducedMotion => ("Calm Motion", true, shell.reduced_motion),
                        QuickToggle::HighContrast => ("Contrast", true, shell.high_contrast),
                        QuickToggle::PowerLogout => ("Log Out", true, false),
                    };
                    cmds.push(SceneCommand::RoundedRect {
                        rect,
                        color: if available && active { tokens.accent } else { tokens.surface_elevated },
                        border,
                        radius: 12,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Text {
                        rect,
                        text: label.into(),
                        color: if !available {
                            tokens.text_secondary
                        } else if active {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            tokens.text_primary
                        },
                        centered: true,
                        dimmed: !available,
                    });
                }
            }
            ShellMode::Notifications => {
                if let Some(panel) = regions.overlay_panel {
                    cmds.push(SceneCommand::RoundedRect {
                        rect: panel,
                        color: panel_bg,
                        border,
                        radius: tokens.radius_panel,
                        blur_hint: blur,
                    });
                    cmds.push(SceneCommand::Text {
                        rect: Rect::new(panel.x + 14, panel.y + 10, 180, 28),
                        text: format!("Notifications ({})", shell.notifications().len()),
                        color: tokens.text_primary,
                        centered: false,
                        dimmed: false,
                    });
                }
                if let Some(clear) = regions.notif_dismiss_all {
                    cmds.push(SceneCommand::RoundedRect {
                        rect: clear,
                        color: tokens.surface_elevated,
                        border,
                        radius: 8,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Text {
                        rect: clear,
                        text: "Clear".into(),
                        color: tokens.text_primary,
                        centered: true,
                        dimmed: false,
                    });
                }
                for (close, id) in regions.notif_dismiss_items {
                    if let Some(notif) = shell.notifications().iter().find(|n| n.id == id) {
                        cmds.push(SceneCommand::Text {
                            rect: Rect::new(
                                close.x.saturating_sub(240),
                                close.y - 6,
                                236,
                                38,
                            ),
                            text: if notif.group_count > 1 {
                                format!("{} ({})", notif.title, notif.group_count)
                            } else {
                                notif.title.clone()
                            },
                            color: tokens.text_primary,
                            centered: false,
                            dimmed: false,
                        });
                    }
                    cmds.push(SceneCommand::RoundedRect {
                        rect: close,
                        color: tokens.surface_elevated,
                        border,
                        radius: 6,
                        blur_hint: false,
                    });
                }
            }
        }

        // 3. Global Top Bar & Floating Dock always visible.
        cmds.push(SceneCommand::RoundedRect {
            rect: regions.top_bar,
            color: panel_bg,
            border: Some(tokens.border_subtle),
            radius: 0,
            blur_hint: blur,
        });
        let active_title = all_windows
            .iter()
            .find(|w| w.focused)
            .map(|w| if w.title.is_empty() { w.app_id.as_str() } else { w.title.as_str() })
            .filter(|s| !s.is_empty())
            .unwrap_or("dl");
        cmds.push(SceneCommand::Text {
            rect: regions.btn_overview_top,
            text: "dl".into(),
            color: tokens.text_primary,
            centered: true,
            dimmed: false,
        });
        cmds.push(SceneCommand::Text {
            rect: Rect::new(
                regions.btn_overview_top.right() + 4,
                regions.top_bar.y,
                regions.btn_notifications.x.saturating_sub(regions.btn_overview_top.right() + 8).max(0) as u32,
                regions.top_bar.height,
            ),
            text: active_title.to_owned(),
            color: tokens.text_secondary,
            centered: false,
            dimmed: false,
        });
        cmds.push(SceneCommand::Text {
            rect: regions.btn_notifications,
            text: format!("{}", shell.notifications().len()),
            color: tokens.text_primary,
            centered: true,
            dimmed: shell.notifications().is_empty(),
        });
        cmds.push(SceneCommand::Text {
            rect: regions.btn_quick_settings,
            text: shell.clock_label.clone(),
            color: tokens.text_primary,
            centered: true,
            dimmed: false,
        });

        cmds.push(SceneCommand::RoundedRect {
            rect: regions.dock,
            color: panel_bg,
            border,
            radius: tokens.radius_panel,
            blur_hint: blur,
        });
        cmds.push(SceneCommand::RoundedRect {
            rect: regions.dock_launcher_btn,
            color: if shell.mode == ShellMode::Launcher { tokens.accent } else { tokens.surface_elevated },
            border,
            radius: 12,
            blur_hint: false,
        });
        cmds.push(SceneCommand::RoundedRect {
            rect: regions.dock_overview_btn,
            color: if shell.mode == ShellMode::Overview { tokens.accent } else { tokens.surface_elevated },
            border,
            radius: 12,
            blur_hint: false,
        });
        for (rect, item) in regions.dock_slots {
            cmds.push(SceneCommand::RoundedRect {
                rect,
                color: if item.active { tokens.accent } else { tokens.surface_elevated },
                border,
                radius: 12,
                blur_hint: false,
            });
            if !item.running_windows.is_empty() {
                cmds.push(SceneCommand::RoundedRect {
                    rect: Rect::new(rect.x + (rect.width / 2) as i32 - 3, rect.bottom() + 2, 6, 3),
                    color: if item.active { tokens.text_primary } else { tokens.text_secondary },
                    border: None,
                    radius: 2,
                    blur_hint: false,
                });
            }
        }

        cmds
    }
}
