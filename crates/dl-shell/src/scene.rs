//! Backend-agnostic declarative scene description produced by `dl-shell`.
//!
//! Compositor renderers (`dl-compositor` GLES, Linux DRM/KMS, or software fallback)
//! translate these primitives using `MaterialPolicy` without duplicating shell layout logic.

use dl_core::{ColorRgba, MaterialQuality, Rect, WindowId, WindowRecord, Workspace, WorkspaceId};

use crate::state::{QuickToggle, ShellMode, ShellState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconGlyph {
    Launcher,
    Overview,
    Files,
    Terminal,
    Settings,
    Monitor,
    AppBadge(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneCommand {
    /// Original Golden Gate-inspired atmospheric wallpaper background.
    Wallpaper {
        rect: Rect,
        dark: bool,
    },
    /// Crisp geometric icon primitive drawn inside `rect`.
    Icon {
        rect: Rect,
        glyph: IconGlyph,
        color: ColorRgba,
    },
    /// Translucent Liquid Glass Clock Widget displayed on the empty desktop workspace.
    ClockWidget {
        rect: Rect,
        time: String,
        date: String,
        dark: bool,
    },
    /// Backdrop blur hint region clipped to a rounded rect in GPU shaders (drawn underneath glass chrome).
    GlassBackdrop {
        rect: Rect,
        radius: u16,
    },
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
            MaterialQuality::GlassBlur => match shell.theme_mode {
                dl_core::ThemeMode::Dark => ColorRgba::rgba(20, 26, 40, 152),
                dl_core::ThemeMode::Light => ColorRgba::rgba(246, 249, 255, 168),
            },
            MaterialQuality::TranslucentFlat => ColorRgba::rgba(
                tokens.surface.r,
                tokens.surface.g,
                tokens.surface.b,
                228,
            ),
            MaterialQuality::Solid => tokens.surface,
        };
        let border = Some(match shell.theme_mode {
            dl_core::ThemeMode::Dark => ColorRgba::rgba(255, 255, 255, 48),
            dl_core::ThemeMode::Light => ColorRgba::rgba(255, 255, 255, 165),
        });
        let full = Rect::new(0, 0, shell.output.logical_size.width, shell.output.logical_size.height);
        let regions = shell.compute_regions(workspaces, all_windows, active_workspace);
        let compact = shell.layout_inputs(all_windows.len()).is_compact_width();

        let mut cmds = Vec::new();
        cmds.push(SceneCommand::Wallpaper {
            rect: full,
            dark: shell.theme_mode == dl_core::ThemeMode::Dark,
        });

        // 0. Translucent Liquid Glass Clock Widget (clean desktop in Desktop mode;
        //    scrollable iPad-style all-apps grid in Mobile mode).
        if shell.mode == ShellMode::Desktop {
            let work = shell.layout_inputs(all_windows.len()).work_area();
            if shell.ui_style == dl_core::UiStyle::Mobile {
                let (_, _, _, _, _, _, max_scroll) = shell.mobile_grid_metrics(work);
                let scroll_y = shell.mobile_scroll_y.clamp(0, max_scroll);
                // Soft backdrop scrim keeps squircle icons and labels crisp over any wallpaper.
                let scrim = if shell.theme_mode == dl_core::ThemeMode::Dark {
                    ColorRgba::rgba(10, 14, 24, 88)
                } else {
                    ColorRgba::rgba(238, 243, 252, 84)
                };
                if blur {
                    cmds.push(SceneCommand::GlassBackdrop { rect: work, radius: 0 });
                }
                cmds.push(SceneCommand::RoundedRect {
                    rect: work,
                    color: scrim,
                    border: None,
                    radius: 0,
                    blur_hint: blur,
                });

                let cw = 216u32.min(work.width.saturating_sub(28));
                let ch = 60u32;
                let cx = work.x + (work.width as i32 - cw as i32) / 2;
                let cy = work.y + 12 - scroll_y;
                if cy + ch as i32 > work.y {
                    let clock_rect = Rect::new(cx, cy, cw, ch);
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: clock_rect, radius: 18 });
                    }
                    cmds.push(SceneCommand::ClockWidget {
                        rect: clock_rect,
                        time: shell.clock_label.clone(),
                        date: shell.date_label.clone(),
                        dark: shell.theme_mode == dl_core::ThemeMode::Dark,
                    });
                }

                for (tile, desktop_id) in regions.desktop_icons {
                    let app = shell.apps.iter().find(|a| a.desktop_id == desktop_id);
                    let name = app.map(|a| a.name.as_str()).unwrap_or(desktop_id.as_str());
                    let icon_name = app.map(|a| a.icon.as_str()).unwrap_or("");
                    let (bg, fg, glyph) = app_icon_style(&desktop_id, icon_name, name);
                    let icon_sz = 54u32.min(tile.width.saturating_sub(10));
                    let icon_box = Rect::new(
                        tile.x + (tile.width as i32 - icon_sz as i32) / 2,
                        tile.y + 4,
                        icon_sz,
                        icon_sz,
                    );
                    cmds.push(SceneCommand::RoundedRect {
                        rect: icon_box,
                        color: bg,
                        border: Some(ColorRgba::rgba(255, 255, 255, 90)),
                        radius: 14,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(
                            icon_box.x + 6,
                            icon_box.y + 6,
                            icon_sz.saturating_sub(12),
                            icon_sz.saturating_sub(12),
                        ),
                        glyph,
                        color: fg,
                    });
                    let short_label = if name.chars().count() > 11 {
                        name.chars().take(10).collect::<String>()
                    } else {
                        name.to_owned()
                    };
                    cmds.push(SceneCommand::Text {
                        rect: Rect::new(tile.x, icon_box.bottom() + 4, tile.width, 22),
                        text: short_label,
                        color: if shell.theme_mode == dl_core::ThemeMode::Dark {
                            ColorRgba::rgb(255, 255, 255)
                        } else {
                            ColorRgba::rgb(18, 24, 38)
                        },
                        centered: true,
                        dimmed: false,
                    });
                }

                if max_scroll > 0 {
                    let track_h = work.height.saturating_sub(24);
                    let total_h = (work.height as i32 + max_scroll) as u32;
                    let thumb_h = ((track_h as u64 * work.height as u64) / total_h.max(1) as u64)
                        .max(28)
                        .min(track_h as u64) as u32;
                    let travel = track_h.saturating_sub(thumb_h) as i32;
                    let thumb_y = work.y + 12 + (scroll_y * travel) / max_scroll.max(1);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: Rect::new(work.right().saturating_sub(8), thumb_y, 4, thumb_h),
                        color: ColorRgba::rgba(255, 255, 255, 130),
                        border: None,
                        radius: 2,
                        blur_hint: false,
                    });
                }
            } else {
                let clock_rect = if compact {
                    let cw = 216u32.min(work.width.saturating_sub(28));
                    let ch = 64u32;
                    let cx = work.x + (work.width as i32 - cw as i32) / 2;
                    Rect::new(cx, work.y + 18, cw, ch)
                } else {
                    Rect::new(work.x + 18, work.bottom().saturating_sub(92), 186, 74)
                };
                if blur {
                    cmds.push(SceneCommand::GlassBackdrop { rect: clock_rect, radius: 18 });
                }
                cmds.push(SceneCommand::ClockWidget {
                    rect: clock_rect,
                    time: shell.clock_label.clone(),
                    date: shell.date_label.clone(),
                    dark: shell.theme_mode == dl_core::ThemeMode::Dark,
                });
            }
        }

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
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: panel, radius: tokens.radius_panel });
                    }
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
                    let app = shell.apps.iter().find(|a| a.desktop_id == desktop_id);
                    let name = app.map(|a| a.name.clone()).unwrap_or_else(|| desktop_id.clone());
                    let icon_name = app.map(|a| a.icon.as_str()).unwrap_or("");
                    let (bg, fg, glyph) = app_icon_style(&desktop_id, icon_name, &name);
                    cmds.push(SceneCommand::RoundedRect {
                        rect,
                        color: tokens.surface_elevated,
                        border,
                        radius: 12,
                        blur_hint: false,
                    });
                    let icon_box = Rect::new(rect.x + (rect.width as i32 - 38) / 2, rect.y + 8, 38, 38);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: icon_box,
                        color: bg,
                        border: Some(ColorRgba::rgba(255, 255, 255, 50)),
                        radius: 11,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(icon_box.x + 4, icon_box.y + 4, 30, 30),
                        glyph,
                        color: fg,
                    });
                    cmds.push(SceneCommand::Text {
                        rect: Rect::new(rect.x + 2, icon_box.bottom() + 4, rect.width.saturating_sub(4), 20),
                        text: name,
                        color: tokens.text_primary,
                        centered: true,
                        dimmed: false,
                    });
                }
            }
            ShellMode::QuickSettings => {
                if let Some(panel) = regions.overlay_panel {
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: panel, radius: tokens.radius_panel });
                    }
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
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: panel, radius: tokens.radius_panel });
                    }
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
        let top_bar_bg = match shell.theme_mode {
            dl_core::ThemeMode::Dark => ColorRgba::rgba(14, 20, 34, if blur { 156 } else { 224 }),
            dl_core::ThemeMode::Light => ColorRgba::rgba(244, 247, 252, if blur { 166 } else { 228 }),
        };
        let top_fg = match shell.theme_mode {
            dl_core::ThemeMode::Dark => ColorRgba::rgb(255, 255, 255),
            dl_core::ThemeMode::Light => ColorRgba::rgb(16, 22, 34),
        };
        if blur {
            cmds.push(SceneCommand::GlassBackdrop { rect: regions.top_bar, radius: 0 });
        }
        cmds.push(SceneCommand::RoundedRect {
            rect: regions.top_bar,
            color: top_bar_bg,
            border: Some(ColorRgba::rgba(255, 255, 255, 36)),
            radius: 0,
            blur_hint: blur,
        });
        let active_title = all_windows
            .iter()
            .find(|w| w.focused)
            .map(|w| if w.title.is_empty() { w.app_id.as_str() } else { w.title.as_str() })
            .filter(|s| !s.is_empty())
            .unwrap_or("DroidLinux");
        cmds.push(SceneCommand::Text {
            rect: regions.btn_overview_top,
            text: "DL".into(),
            color: top_fg,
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
            color: top_fg,
            centered: false,
            dimmed: false,
        });
        cmds.push(SceneCommand::Text {
            rect: regions.btn_notifications,
            text: format!("{}", shell.notifications().len()),
            color: top_fg,
            centered: true,
            dimmed: false,
        });
        cmds.push(SceneCommand::Text {
            rect: regions.btn_quick_settings,
            text: shell.clock_label.clone(),
            color: top_fg,
            centered: true,
            dimmed: false,
        });

        if blur {
            cmds.push(SceneCommand::GlassBackdrop { rect: regions.dock, radius: tokens.radius_panel });
        }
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
            border: Some(ColorRgba::rgba(255, 255, 255, 48)),
            radius: 12,
            blur_hint: false,
        });
        cmds.push(SceneCommand::Icon {
            rect: Rect::new(
                regions.dock_launcher_btn.x + 4,
                regions.dock_launcher_btn.y + 4,
                regions.dock_launcher_btn.width.saturating_sub(8),
                regions.dock_launcher_btn.height.saturating_sub(8),
            ),
            glyph: IconGlyph::Launcher,
            color: ColorRgba::rgb(240, 245, 255),
        });
        cmds.push(SceneCommand::RoundedRect {
            rect: regions.dock_overview_btn,
            color: if shell.mode == ShellMode::Overview { tokens.accent } else { tokens.surface_elevated },
            border: Some(ColorRgba::rgba(255, 255, 255, 48)),
            radius: 12,
            blur_hint: false,
        });
        cmds.push(SceneCommand::Icon {
            rect: Rect::new(
                regions.dock_overview_btn.x + 4,
                regions.dock_overview_btn.y + 4,
                regions.dock_overview_btn.width.saturating_sub(8),
                regions.dock_overview_btn.height.saturating_sub(8),
            ),
            glyph: IconGlyph::Overview,
            color: ColorRgba::rgb(240, 245, 255),
        });
        for (rect, item) in regions.dock_slots {
            let (bg, fg, glyph) = app_icon_style(&item.id, &item.icon, &item.label);
            cmds.push(SceneCommand::RoundedRect {
                rect,
                color: bg,
                border: Some(if item.active {
                    ColorRgba::rgb(255, 255, 255)
                } else {
                    ColorRgba::rgba(255, 255, 255, 56)
                }),
                radius: 12,
                blur_hint: false,
            });
            cmds.push(SceneCommand::Icon {
                rect: Rect::new(
                    rect.x + 5,
                    rect.y + 5,
                    rect.width.saturating_sub(10),
                    rect.height.saturating_sub(10),
                ),
                glyph,
                color: fg,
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

fn app_icon_style(desktop_id: &str, icon_name: &str, label: &str) -> (ColorRgba, ColorRgba, IconGlyph) {
    let key = format!("{} {}", desktop_id.to_ascii_lowercase(), icon_name.to_ascii_lowercase());
    if key.contains("files") || key.contains("file-manager") {
        (ColorRgba::rgb(47, 129, 247), ColorRgba::rgb(242, 248, 255), IconGlyph::Files)
    } else if key.contains("terminal") {
        (ColorRgba::rgb(26, 34, 52), ColorRgba::rgb(96, 228, 168), IconGlyph::Terminal)
    } else if key.contains("settings") || key.contains("preferences") {
        (ColorRgba::rgb(78, 96, 124), ColorRgba::rgb(238, 244, 255), IconGlyph::Settings)
    } else if key.contains("monitor") {
        (ColorRgba::rgb(18, 152, 118), ColorRgba::rgb(236, 255, 248), IconGlyph::Monitor)
    } else {
        let ch = label.chars().find(|c| c.is_ascii_alphanumeric()).unwrap_or('A');
        (ColorRgba::rgb(110, 86, 207), ColorRgba::rgb(246, 244, 255), IconGlyph::AppBadge(ch))
    }
}
