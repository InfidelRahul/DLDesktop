//! Backend-agnostic declarative scene description produced by `dl-shell`.
//!
//! Compositor renderers (`dl-compositor` GLES, Linux DRM/KMS, or software fallback)
//! translate these primitives using `MaterialPolicy` without duplicating shell layout logic.

use dl_core::{ColorRgba, MaterialQuality, Rect, ThemeMode, UiStyle, WindowId, WindowRecord, Workspace, WorkspaceId};

use crate::state::{QuickToggle, ShellMode, ShellState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconGlyph {
    Launcher,
    Overview,
    Files,
    Terminal,
    Settings,
    Monitor,
    Wifi,
    Bluetooth,
    Volume,
    Battery,
    Bell,
    Sliders,
    Moon,
    Sun,
    Lock,
    Eye,
    Palette,
    Power,
    Search,
    Close,
    Dash,
    Plus,
    Layers,
    Display,
    Phone,
    Globe,
    TextDoc,
    Image,
    Music,
    Video,
    AppBadge(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassSurface {
    TopBar,
    Dock,
    ClockPill,
    Panel,
    Window,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneCommand {
    /// Original coastal suspension bridge or built-in scenic wallpaper variant (`0..=3`).
    Wallpaper {
        rect: Rect,
        dark: bool,
        variant: u8,
    },
    /// Crisp Bootstrap Icons vector glyph drawn inside `rect`.
    Icon {
        rect: Rect,
        glyph: IconGlyph,
        color: ColorRgba,
    },
    /// Translucent Liquid Glass Clock Widget displayed on the desktop workspace.
    ClockWidget {
        rect: Rect,
        time: String,
        date: String,
        dark: bool,
    },
    /// Backdrop blur hint region clipped to a rounded rect in GPU shaders.
    GlassBackdrop {
        rect: Rect,
        radius: u16,
        surface: GlassSurface,
    },
    /// Multi-stop vertical gradient rounded rectangle with optional drop shadow and specular top rim.
    GradientRect {
        rect: Rect,
        top: ColorRgba,
        bottom: ColorRgba,
        border: Option<ColorRgba>,
        top_highlight: Option<ColorRgba>,
        radius: u16,
        shadow_spread: u16,
        shadow_offset_y: i16,
        shadow_alpha: u8,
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
        let dark = shell.theme_mode == ThemeMode::Dark;
        let blur = policy.quality != MaterialQuality::Solid;

        let (panel_top, panel_bot) = match policy.quality {
            MaterialQuality::GlassBlur | MaterialQuality::TranslucentFlat => {
                // Specular highlight sheen only — GLES2 GlassBackdrop controls real tint & blur.
                if dark {
                    (ColorRgba::rgba(255, 255, 255, 14), ColorRgba::rgba(200, 218, 248, 4))
                } else {
                    (ColorRgba::rgba(255, 255, 255, 36), ColorRgba::rgba(232, 240, 252, 16))
                }
            }
            MaterialQuality::Solid => (tokens.surface, tokens.surface),
        };
        let border = Some(if dark {
            ColorRgba::rgba(255, 255, 255, 84)
        } else {
            ColorRgba::rgba(255, 255, 255, 200)
        });
        let top_hl = Some(ColorRgba::rgba(255, 255, 255, if dark { 78 } else { 216 }));
        let full = Rect::new(0, 0, shell.output.logical_size.width, shell.output.logical_size.height);
        let regions = shell.compute_regions(workspaces, all_windows, active_workspace);
        let layout_class = shell.layout_inputs(all_windows.len()).layout_class();
        let compact = matches!(layout_class, dl_core::LayoutClass::Compact);
        let narrow = matches!(layout_class, dl_core::LayoutClass::Compact | dl_core::LayoutClass::Portrait);

        let mut cmds = Vec::new();
        cmds.push(SceneCommand::Wallpaper { rect: full, dark, variant: shell.wallpaper_id });

        // 0. Clock Widget (clean macOS-style desktop in Desktop mode;
        //    scrollable iPad-style all-apps grid in Mobile mode).
        if shell.mode == ShellMode::Desktop {
            let work = shell.layout_inputs(all_windows.len()).work_area();
            if shell.ui_style == UiStyle::Mobile {
                let (_, _, _, _, _, _, max_scroll) = shell.mobile_grid_metrics(work);
                let scroll_y = shell.mobile_scroll_y.clamp(0, max_scroll);
                let scrim = if dark {
                    ColorRgba::rgba(10, 14, 24, 96)
                } else {
                    ColorRgba::rgba(238, 243, 252, 92)
                };
                if blur {
                    cmds.push(SceneCommand::GlassBackdrop { rect: work, radius: 0, surface: GlassSurface::Panel });
                }
                cmds.push(SceneCommand::RoundedRect {
                    rect: work,
                    color: scrim,
                    border: None,
                    radius: 0,
                    blur_hint: blur,
                });

                let cw = 216u32.min(work.width.saturating_sub(28));
                let ch = 62u32;
                let cx = work.x + (work.width as i32 - cw as i32) / 2;
                let cy = work.y + 12 - scroll_y;
                if cy + ch as i32 > work.y {
                    let clock_rect = Rect::new(cx, cy, cw, ch);
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: clock_rect, radius: 18, surface: GlassSurface::ClockPill });
                    }
                    cmds.push(SceneCommand::ClockWidget {
                        rect: clock_rect,
                        time: shell.clock_label.clone(),
                        date: shell.date_label.clone(),
                        dark,
                    });
                }

                for (tile, desktop_id) in regions.desktop_icons {
                    let app = shell.apps.iter().find(|a| a.desktop_id == desktop_id);
                    let name = app.map(|a| a.name.as_str()).unwrap_or(desktop_id.as_str());
                    let icon_name = app.map(|a| a.icon.as_str()).unwrap_or("");
                    let (top_c, bot_c, fg, glyph) = app_icon_style(&desktop_id, icon_name, name);
                    let icon_sz = 56u32.min(tile.width.saturating_sub(10));
                    let icon_box = Rect::new(
                        tile.x + (tile.width as i32 - icon_sz as i32) / 2,
                        tile.y + 4,
                        icon_sz,
                        icon_sz,
                    );
                    cmds.push(SceneCommand::GradientRect {
                        rect: icon_box,
                        top: top_c,
                        bottom: bot_c,
                        border: Some(ColorRgba::rgba(255, 255, 255, 92)),
                        top_highlight: Some(ColorRgba::rgba(255, 255, 255, 118)),
                        radius: 15,
                        shadow_spread: 8,
                        shadow_offset_y: 4,
                        shadow_alpha: 96,
                    });
                    let ip = (icon_sz / 5) as i32;
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(
                            icon_box.x + ip,
                            icon_box.y + ip,
                            icon_sz.saturating_sub((ip * 2) as u32),
                            icon_sz.saturating_sub((ip * 2) as u32),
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
                        color: if dark {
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
                        color: ColorRgba::rgba(255, 255, 255, 148),
                        border: None,
                        radius: 2,
                        blur_hint: false,
                    });
                }
            } else {
                // Show the frosted single-line Clock Pill on the empty desktop only so it
                // never peeks out awkwardly behind open floating windows.
                let has_visible_win = all_windows
                    .iter()
                    .any(|w| w.workspace == active_workspace && w.state.is_visible());
                if !has_visible_win {
                    let clock_rect = if narrow {
                        let cw = 200u32.min(work.width.saturating_sub(36));
                        let ch = 36u32;
                        let cx = work.x + (work.width as i32 - cw as i32) / 2;
                        Rect::new(cx, work.y + 72, cw, ch)
                    } else {
                        let cw = 200u32.min(work.width.saturating_sub(36));
                        let ch = 36u32;
                        let cx = work.x + (work.width as i32 - cw as i32) / 2;
                        Rect::new(cx, work.y + 24, cw, ch)
                    };
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: clock_rect, radius: 18, surface: GlassSurface::ClockPill });
                    }
                    cmds.push(SceneCommand::ClockWidget {
                        rect: clock_rect,
                        time: shell.clock_label.clone(),
                        date: shell.date_label.clone(),
                        dark,
                    });
                }
            }
        }

        // 1. Floating real windows on Desktop (bottom-to-top) with soft drop shadows & glossy dots.
        if shell.mode == ShellMode::Desktop {
            for &wid in z_order_bottom_first {
                let Some(win) = all_windows
                    .iter()
                    .find(|w| w.id == wid && w.workspace == active_workspace && w.state.is_visible())
                else {
                    continue;
                };
                let chrome = shell.window_chrome_rects(win);
                let (win_top, win_bot) = if blur {
                    if dark {
                        (ColorRgba::rgba(255, 255, 255, 10), ColorRgba::rgba(16, 20, 32, 16))
                    } else {
                        (ColorRgba::rgba(255, 255, 255, 26), ColorRgba::rgba(242, 240, 248, 32))
                    }
                } else {
                    (tokens.surface, tokens.surface)
                };
                let tb_a = ((shell.glass_opacity_pct.clamp(10, 100) as u16 * 130) / 100).clamp(18, 180) as u8;
                let (tb_top, tb_bot) = if win.focused {
                    if dark {
                        (
                            ColorRgba::rgba(46, 54, 72, if blur { tb_a } else { 248 }),
                            ColorRgba::rgba(32, 38, 54, if blur { tb_a.saturating_sub(12) } else { 246 }),
                        )
                    } else {
                        (
                            ColorRgba::rgba(255, 255, 255, if blur { tb_a.saturating_add(24) } else { 250 }),
                            ColorRgba::rgba(236, 240, 248, if blur { tb_a.saturating_add(10) } else { 248 }),
                        )
                    }
                } else if dark {
                    (
                        ColorRgba::rgba(34, 40, 54, if blur { tb_a.saturating_sub(10) } else { 232 }),
                        ColorRgba::rgba(26, 31, 44, if blur { tb_a.saturating_sub(18) } else { 228 }),
                    )
                } else {
                    (
                        ColorRgba::rgba(244, 246, 250, if blur { tb_a } else { 236 }),
                        ColorRgba::rgba(232, 236, 242, if blur { tb_a.saturating_sub(10) } else { 234 }),
                    )
                };
                let win_border = if win.focused {
                    Some(if dark {
                        ColorRgba::rgba(255, 255, 255, 78)
                    } else {
                        ColorRgba::rgba(15, 23, 42, 46)
                    })
                } else {
                    Some(tokens.border_subtle)
                };
                if blur {
                    cmds.push(SceneCommand::GlassBackdrop {
                        rect: chrome.frame,
                        radius: tokens.radius_window,
                        surface: GlassSurface::Window,
                    });
                }
                cmds.push(SceneCommand::GradientRect {
                    rect: chrome.frame,
                    top: win_top,
                    bottom: win_bot,
                    border: win_border,
                    top_highlight: Some(ColorRgba::rgba(255, 255, 255, if dark { 54 } else { 180 })),
                    radius: tokens.radius_window,
                    shadow_spread: if win.focused { 22 } else { 12 },
                    shadow_offset_y: if win.focused { 8 } else { 4 },
                    shadow_alpha: if win.focused { 132 } else { 82 },
                });
                cmds.push(SceneCommand::GradientRect {
                    rect: chrome.titlebar,
                    top: tb_top,
                    bottom: tb_bot,
                    border: None,
                    top_highlight: Some(ColorRgba::rgba(255, 255, 255, if dark { 42 } else { 180 })),
                    radius: tokens.radius_window,
                    shadow_spread: 0,
                    shadow_offset_y: 0,
                    shadow_alpha: 0,
                });
                // Crisp 1px divider separating title bar from client surface.
                cmds.push(SceneCommand::RoundedRect {
                    rect: Rect::new(
                        chrome.titlebar.x + 1,
                        chrome.titlebar.bottom().saturating_sub(1),
                        chrome.titlebar.width.saturating_sub(2),
                        1,
                    ),
                    color: if dark {
                        ColorRgba::rgba(255, 255, 255, 28)
                    } else {
                        ColorRgba::rgba(15, 23, 42, 22)
                    },
                    border: None,
                    radius: 0,
                    blur_hint: false,
                });

                let title_str = if win.title.is_empty() {
                    if win.app_id.is_empty() { "Window".into() } else { win.app_id.clone() }
                } else {
                    win.title.clone()
                };
                let left_end = chrome.max_btn.right() + 10;
                let title_w = chrome.titlebar.right().saturating_sub(left_end + 12).max(0) as u32;
                cmds.push(SceneCommand::Text {
                    rect: Rect::new(
                        chrome.titlebar.x + 78,
                        chrome.titlebar.y,
                        chrome.titlebar.width.saturating_sub(156).max(title_w.min(60)),
                        chrome.titlebar.height,
                    ),
                    text: title_str,
                    color: if win.focused { tokens.text_primary } else { tokens.text_secondary },
                    centered: true,
                    dimmed: !win.focused,
                });

                // Refined 14px left-aligned traffic-light dots inside generous touch hit rects (23px pitch).
                let controls = [
                    (
                        chrome.close_btn,
                        ColorRgba::rgb(255, 99, 91),
                        ColorRgba::rgb(232, 66, 58),
                        ColorRgba::rgba(116, 18, 16, 200),
                        IconGlyph::Close,
                    ),
                    (
                        chrome.min_btn,
                        ColorRgba::rgb(255, 196, 54),
                        ColorRgba::rgb(232, 162, 22),
                        ColorRgba::rgba(118, 72, 0, 200),
                        IconGlyph::Dash,
                    ),
                    (
                        chrome.max_btn,
                        ColorRgba::rgb(46, 210, 78),
                        ColorRgba::rgb(30, 172, 54),
                        ColorRgba::rgba(10, 92, 26, 200),
                        IconGlyph::Plus,
                    ),
                ];
                let dot_d = 14u32;
                for (btn, top_c, bot_c, glyph_c, glyph) in controls {
                    let dim_top = if win.focused { top_c } else { ColorRgba::rgba(128, 134, 148, 180) };
                    let dim_bot = if win.focused { bot_c } else { ColorRgba::rgba(110, 116, 128, 180) };
                    let dot = Rect::new(
                        btn.x + ((btn.width.saturating_sub(dot_d)) / 2) as i32,
                        btn.y + ((btn.height.saturating_sub(dot_d)) / 2) as i32,
                        dot_d,
                        dot_d,
                    );
                    cmds.push(SceneCommand::GradientRect {
                        rect: dot,
                        top: dim_top,
                        bottom: dim_bot,
                        border: Some(ColorRgba::rgba(0, 0, 0, 52)),
                        top_highlight: Some(ColorRgba::rgba(255, 255, 255, 92)),
                        radius: (dot_d / 2) as u16,
                        shadow_spread: 0,
                        shadow_offset_y: 0,
                        shadow_alpha: 0,
                    });
                    if win.focused {
                        cmds.push(SceneCommand::Icon {
                            rect: Rect::new(dot.x + 2, dot.y + 2, dot_d.saturating_sub(4), dot_d.saturating_sub(4)),
                            glyph,
                            color: glyph_c,
                        });
                    }
                }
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
                color: ColorRgba::rgba(8, 12, 22, 132),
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
                    cmds.push(SceneCommand::GradientRect {
                        rect,
                        top: if active { ColorRgba::rgb(96, 168, 255) } else { panel_top },
                        bottom: if active { tokens.accent } else { panel_bot },
                        border,
                        top_highlight: top_hl,
                        radius: 14,
                        shadow_spread: 6,
                        shadow_offset_y: 2,
                        shadow_alpha: 72,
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
                    cmds.push(SceneCommand::GradientRect {
                        rect: add_btn,
                        top: panel_top,
                        bottom: panel_bot,
                        border,
                        top_highlight: top_hl,
                        radius: 14,
                        shadow_spread: 0,
                        shadow_offset_y: 0,
                        shadow_alpha: 0,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(add_btn.x + 8, add_btn.y + 7, 20, 20),
                        glyph: IconGlyph::Plus,
                        color: tokens.text_primary,
                    });
                }
                for (card, close_btn, wid) in regions.overview_cards {
                    let focused = all_windows.iter().any(|w| w.id == wid && w.focused);
                    cmds.push(SceneCommand::GradientRect {
                        rect: card,
                        top: tokens.surface_elevated,
                        bottom: tokens.surface,
                        border: Some(if focused { tokens.accent } else { tokens.border_subtle }),
                        top_highlight: top_hl,
                        radius: tokens.radius_window,
                        shadow_spread: 12,
                        shadow_offset_y: 5,
                        shadow_alpha: 110,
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
                    cmds.push(SceneCommand::GradientRect {
                        rect: close_btn,
                        top: ColorRgba::rgb(255, 102, 94),
                        bottom: ColorRgba::rgb(228, 66, 58),
                        border: Some(ColorRgba::rgba(0, 0, 0, 48)),
                        top_highlight: Some(ColorRgba::rgba(255, 255, 255, 86)),
                        radius: 14,
                        shadow_spread: 0,
                        shadow_offset_y: 0,
                        shadow_alpha: 0,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(close_btn.x + 6, close_btn.y + 6, 16, 16),
                        glyph: IconGlyph::Close,
                        color: ColorRgba::rgb(255, 255, 255),
                    });
                }
            }
            ShellMode::Launcher => {
                if let Some(panel) = regions.overlay_panel {
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: panel, radius: 22, surface: GlassSurface::Panel });
                    }
                    cmds.push(SceneCommand::GradientRect {
                        rect: panel,
                        top: panel_top,
                        bottom: panel_bot,
                        border,
                        top_highlight: top_hl,
                        radius: 22,
                        shadow_spread: 18,
                        shadow_offset_y: 8,
                        shadow_alpha: 128,
                    });
                    let search_rect = Rect::new(panel.x + 14, panel.y + 12, panel.width.saturating_sub(28), 38);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: search_rect,
                        color: if dark {
                            ColorRgba::rgba(14, 18, 28, 172)
                        } else {
                            ColorRgba::rgba(255, 255, 255, 204)
                        },
                        border,
                        radius: 12,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(search_rect.x + 10, search_rect.y + 11, 16, 16),
                        glyph: IconGlyph::Search,
                        color: tokens.text_secondary,
                    });
                    let search_label = if shell.search_query.is_empty() {
                        String::from("Search apps & windows")
                    } else {
                        shell.search_query.clone()
                    };
                    cmds.push(SceneCommand::Text {
                        rect: Rect::new(search_rect.x + 30, search_rect.y, search_rect.width.saturating_sub(38), search_rect.height),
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
                    let (top_c, bot_c, fg, glyph) = app_icon_style(&desktop_id, icon_name, &name);
                    let icon_box = Rect::new(rect.x + (rect.width as i32 - 44) / 2, rect.y + 6, 44, 44);
                    cmds.push(SceneCommand::GradientRect {
                        rect: icon_box,
                        top: top_c,
                        bottom: bot_c,
                        border: Some(ColorRgba::rgba(255, 255, 255, 84)),
                        top_highlight: Some(ColorRgba::rgba(255, 255, 255, 110)),
                        radius: 13,
                        shadow_spread: 6,
                        shadow_offset_y: 3,
                        shadow_alpha: 84,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(icon_box.x + 9, icon_box.y + 9, 26, 26),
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
                        cmds.push(SceneCommand::GlassBackdrop { rect: panel, radius: 22, surface: GlassSurface::Panel });
                    }
                    cmds.push(SceneCommand::GradientRect {
                        rect: panel,
                        top: panel_top,
                        bottom: panel_bot,
                        border,
                        top_highlight: top_hl,
                        radius: 22,
                        shadow_spread: 18,
                        shadow_offset_y: 8,
                        shadow_alpha: 128,
                    });
                }
                for (rect, kind) in regions.quick_toggles {
                    let (label, glyph, available, active) = match kind {
                        QuickToggle::Wifi => (
                            "Wi-Fi",
                            IconGlyph::Wifi,
                            shell.capabilities.system.networking && shell.quick_settings.wifi_enabled.is_some(),
                            shell.quick_settings.wifi_enabled.unwrap_or(false),
                        ),
                        QuickToggle::Bluetooth => (
                            "Bluetooth",
                            IconGlyph::Bluetooth,
                            shell.quick_settings.bluetooth_enabled.is_some(),
                            shell.quick_settings.bluetooth_enabled.unwrap_or(false),
                        ),
                        QuickToggle::DoNotDisturb => ("DND", IconGlyph::Moon, true, shell.quick_settings.do_not_disturb),
                        QuickToggle::RotationLock => (
                            "Lock Rot",
                            IconGlyph::Lock,
                            shell.capabilities.display.rotation,
                            shell.quick_settings.rotation_locked,
                        ),
                        QuickToggle::ThemeMode => (
                            if dark { "Dark" } else { "Light" },
                            if dark { IconGlyph::Moon } else { IconGlyph::Sun },
                            true,
                            true,
                        ),
                        QuickToggle::ReducedMotion => ("Calm", IconGlyph::Eye, true, shell.reduced_motion),
                        QuickToggle::HighContrast => ("Contrast", IconGlyph::Palette, true, shell.high_contrast),
                        QuickToggle::PowerLogout => ("Log Out", IconGlyph::Power, true, false),
                    };
                    let tile_top = if available && active {
                        ColorRgba::rgba(58, 138, 255, 224)
                    } else if dark {
                        ColorRgba::rgba(56, 66, 86, 178)
                    } else {
                        ColorRgba::rgba(255, 255, 255, 210)
                    };
                    let tile_bot = if available && active {
                        ColorRgba::rgba(28, 102, 232, 228)
                    } else if dark {
                        ColorRgba::rgba(40, 48, 64, 170)
                    } else {
                        ColorRgba::rgba(234, 240, 248, 200)
                    };
                    cmds.push(SceneCommand::GradientRect {
                        rect,
                        top: tile_top,
                        bottom: tile_bot,
                        border,
                        top_highlight: top_hl,
                        radius: 14,
                        shadow_spread: 0,
                        shadow_offset_y: 0,
                        shadow_alpha: 0,
                    });
                    // Crisp circular icon badge on the left of each Control Center tile.
                    let badge = Rect::new(rect.x + 10, rect.y + (rect.height as i32 - 30) / 2, 30, 30);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: badge,
                        color: if available && active {
                            ColorRgba::rgba(255, 255, 255, 58)
                        } else {
                            ColorRgba::rgba(255, 255, 255, if dark { 28 } else { 150 })
                        },
                        border: None,
                        radius: 15,
                        blur_hint: false,
                    });
                    let fg = if !available {
                        tokens.text_secondary
                    } else if active {
                        ColorRgba::rgb(255, 255, 255)
                    } else {
                        tokens.text_primary
                    };
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(badge.x + 7, badge.y + 7, 16, 16),
                        glyph,
                        color: fg,
                    });
                    cmds.push(SceneCommand::Text {
                        rect: Rect::new(badge.right() + 6, rect.y, rect.width.saturating_sub(50), rect.height),
                        text: label.into(),
                        color: fg,
                        centered: false,
                        dimmed: !available,
                    });
                }
            }
            ShellMode::Notifications => {
                if let Some(panel) = regions.overlay_panel {
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop { rect: panel, radius: 22, surface: GlassSurface::Panel });
                    }
                    cmds.push(SceneCommand::GradientRect {
                        rect: panel,
                        top: panel_top,
                        bottom: panel_bot,
                        border,
                        top_highlight: top_hl,
                        radius: 22,
                        shadow_spread: 18,
                        shadow_offset_y: 8,
                        shadow_alpha: 128,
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
                        radius: 10,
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
                    let row_rect = Rect::new(close.x.saturating_sub(256), close.y - 10, 290, 48);
                    cmds.push(SceneCommand::RoundedRect {
                        rect: row_rect,
                        color: if dark {
                            ColorRgba::rgba(46, 54, 72, 185)
                        } else {
                            ColorRgba::rgba(255, 255, 255, 210)
                        },
                        border,
                        radius: 12,
                        blur_hint: false,
                    });
                    if let Some(notif) = shell.notifications().iter().find(|n| n.id == id) {
                        cmds.push(SceneCommand::Icon {
                            rect: Rect::new(row_rect.x + 10, row_rect.y + 14, 20, 20),
                            glyph: IconGlyph::Bell,
                            color: tokens.accent,
                        });
                        cmds.push(SceneCommand::Text {
                            rect: Rect::new(row_rect.x + 36, row_rect.y + 4, row_rect.width.saturating_sub(72), 40),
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
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(close.x + 5, close.y + 5, 16, 16),
                        glyph: IconGlyph::Close,
                        color: tokens.text_secondary,
                    });
                }
            }
        }

        // 3. Global Top Bar (full-width ultra-clear Liquid Glass strip, interactive chrome safe-area aware).
        let (tb_top, tb_bot) = if dark {
            (
                ColorRgba::rgba(12, 18, 42, if blur { 6 } else { 196 }),
                ColorRgba::rgba(12, 18, 42, if blur { 10 } else { 182 }),
            )
        } else {
            (
                ColorRgba::rgba(255, 255, 255, if blur { 18 } else { 228 }),
                ColorRgba::rgba(244, 247, 255, if blur { 10 } else { 214 }),
            )
        };
        let top_fg = if dark {
            ColorRgba::rgb(250, 252, 255)
        } else {
            ColorRgba::rgb(18, 24, 38)
        };
        let top_bar_bg = Rect::new(0, 0, full.width, regions.top_bar.bottom().max(0) as u32);
        if blur {
            cmds.push(SceneCommand::GlassBackdrop { rect: top_bar_bg, radius: 0, surface: GlassSurface::TopBar });
        }
        cmds.push(SceneCommand::GradientRect {
            rect: top_bar_bg,
            top: tb_top,
            bottom: tb_bot,
            border: None,
            top_highlight: None,
            radius: 0,
            shadow_spread: 0,
            shadow_offset_y: 0,
            shadow_alpha: 0,
        });
        // Crisp 1px bottom hairline under Top Bar.
        cmds.push(SceneCommand::RoundedRect {
            rect: Rect::new(0, top_bar_bg.bottom().saturating_sub(1), top_bar_bg.width, 1),
            color: if dark {
                ColorRgba::rgba(255, 255, 255, 56)
            } else {
                ColorRgba::rgba(15, 23, 42, 32)
            },
            border: None,
            radius: 0,
            blur_hint: false,
        });

        let active_title = all_windows
            .iter()
            .find(|w| w.focused)
            .map(|w| if w.title.is_empty() { w.app_id.as_str() } else { w.title.as_str() })
            .filter(|s| !s.is_empty())
            .unwrap_or("DroidLinux");
        let ty = regions.top_bar.y + ((regions.top_bar.height.saturating_sub(15)) / 2) as i32;
        cmds.push(SceneCommand::Icon {
            rect: Rect::new(regions.btn_overview_top.x + 2, ty, 15, 15),
            glyph: IconGlyph::Layers,
            color: top_fg,
        });
        cmds.push(SceneCommand::Text {
            rect: Rect::new(
                regions.btn_overview_top.x + 22,
                regions.top_bar.y,
                regions.btn_overview_top.width.saturating_sub(22),
                regions.top_bar.height,
            ),
            text: active_title.to_owned(),
            color: top_fg,
            centered: false,
            dimmed: false,
        });

        // Right status icons cluster: Bell (+ badge), Wifi, Bluetooth, Volume, Sliders, Clock, Avatar.
        let notif_count = shell.notifications().len();
        let bell_x = regions.btn_notifications.x + ((regions.btn_notifications.width.saturating_sub(14)) / 2) as i32;
        cmds.push(SceneCommand::Icon {
            rect: Rect::new(bell_x, ty, 14, 14),
            glyph: IconGlyph::Bell,
            color: if notif_count > 0 { tokens.accent } else { top_fg },
        });
        if notif_count > 0 {
            cmds.push(SceneCommand::RoundedRect {
                rect: Rect::new(bell_x + 9, ty - 2, 7, 7),
                color: ColorRgba::rgb(255, 86, 78),
                border: None,
                radius: 4,
                blur_hint: false,
            });
        }
        let show_avatar = matches!(layout_class, dl_core::LayoutClass::WideDesktop);
        let avatar_space = if show_avatar { 38i32 } else { 4i32 };
        let clock_w = if !compact && !shell.date_label.is_empty() { 132 } else { 52 };
        let clock_text = if !compact && !shell.date_label.is_empty() {
            format!("{}  {}", shell.date_label, shell.clock_label)
        } else {
            shell.clock_label.clone()
        };
        let mut sx = regions.btn_quick_settings.x + 4;
        for g in [IconGlyph::Wifi, IconGlyph::Bluetooth, IconGlyph::Volume, IconGlyph::Sliders] {
            if sx + 18 < regions.btn_quick_settings.right() - (clock_w as i32 + avatar_space + 6) {
                cmds.push(SceneCommand::Icon {
                    rect: Rect::new(sx, ty + 1, 14, 14),
                    glyph: g,
                    color: top_fg,
                });
                sx += 21;
            }
        }
        cmds.push(SceneCommand::Text {
            rect: Rect::new(
                regions.btn_quick_settings.right().saturating_sub(clock_w as i32 + avatar_space),
                regions.top_bar.y,
                clock_w,
                regions.top_bar.height,
            ),
            text: clock_text,
            color: top_fg,
            centered: true,
            dimmed: false,
        });
        if show_avatar {
            let av_d = 20u32;
            let av_y = regions.top_bar.y + ((regions.top_bar.height.saturating_sub(av_d)) / 2) as i32;
            let av_x = regions.btn_quick_settings.right().saturating_sub(av_d as i32 + 12);
            cmds.push(SceneCommand::GradientRect {
                rect: Rect::new(av_x, av_y, av_d, av_d),
                top: tokens.accent,
                bottom: ColorRgba::rgb(
                    tokens.accent.r.saturating_sub(28),
                    tokens.accent.g.saturating_sub(28),
                    tokens.accent.b.saturating_sub(18),
                ),
                border: Some(ColorRgba::rgba(255, 255, 255, 118)),
                top_highlight: None,
                radius: 10,
                shadow_spread: 0,
                shadow_offset_y: 0,
                shadow_alpha: 0,
            });
            cmds.push(SceneCommand::Text {
                rect: Rect::new(av_x, av_y, av_d, av_d),
                text: "A".into(),
                color: ColorRgba::rgb(255, 255, 255),
                centered: true,
                dimmed: false,
            });
        }

        // 4. Floating Liquid Glass Dock (radius 19, exterior shadow only, clear prism backdrop).
        let dock_rad = tokens.radius_panel;
        if blur {
            cmds.push(SceneCommand::GlassBackdrop { rect: regions.dock, radius: dock_rad, surface: GlassSurface::Dock });
        }
        cmds.push(SceneCommand::GradientRect {
            rect: regions.dock,
            top: panel_top,
            bottom: panel_bot,
            border,
            top_highlight: top_hl,
            radius: dock_rad,
            shadow_spread: 14,
            shadow_offset_y: 6,
            shadow_alpha: 96,
        });

        // Launcher squircle.
        cmds.push(SceneCommand::GradientRect {
            rect: regions.dock_launcher_btn,
            top: if shell.mode == ShellMode::Launcher {
                ColorRgba::rgb(104, 174, 255)
            } else {
                ColorRgba::rgb(96, 132, 232)
            },
            bottom: if shell.mode == ShellMode::Launcher {
                ColorRgba::rgb(42, 118, 245)
            } else {
                ColorRgba::rgb(62, 82, 196)
            },
            border: Some(ColorRgba::rgba(255, 255, 255, 86)),
            top_highlight: Some(ColorRgba::rgba(255, 255, 255, 118)),
            radius: 11,
            shadow_spread: 4,
            shadow_offset_y: 2,
            shadow_alpha: 64,
        });
        cmds.push(SceneCommand::Icon {
            rect: dock_glyph_rect(regions.dock_launcher_btn),
            glyph: IconGlyph::Launcher,
            color: ColorRgba::rgb(255, 255, 255),
        });

        // Overview squircle.
        cmds.push(SceneCommand::GradientRect {
            rect: regions.dock_overview_btn,
            top: if shell.mode == ShellMode::Overview {
                ColorRgba::rgb(104, 174, 255)
            } else {
                ColorRgba::rgb(82, 102, 138)
            },
            bottom: if shell.mode == ShellMode::Overview {
                ColorRgba::rgb(42, 118, 245)
            } else {
                ColorRgba::rgb(46, 58, 86)
            },
            border: Some(ColorRgba::rgba(255, 255, 255, 76)),
            top_highlight: Some(ColorRgba::rgba(255, 255, 255, 108)),
            radius: 11,
            shadow_spread: 4,
            shadow_offset_y: 2,
            shadow_alpha: 64,
        });
        cmds.push(SceneCommand::Icon {
            rect: dock_glyph_rect(regions.dock_overview_btn),
            glyph: IconGlyph::Overview,
            color: ColorRgba::rgb(255, 255, 255),
        });

        // Subtle vertical glass divider separating system buttons from apps.
        let div_x = regions
            .dock_slots
            .first()
            .map(|(r, _)| (regions.dock_overview_btn.right() + r.x) / 2)
            .unwrap_or(regions.dock_overview_btn.right() + 9);
        cmds.push(SceneCommand::RoundedRect {
            rect: Rect::new(div_x, regions.dock.y + 13, 1, regions.dock.height.saturating_sub(26)),
            color: if dark {
                ColorRgba::rgba(255, 255, 255, 72)
            } else {
                ColorRgba::rgba(15, 23, 42, 36)
            },
            border: None,
            radius: 0,
            blur_hint: false,
        });

        for (rect, item) in regions.dock_slots {
            let (top_c, bot_c, fg, glyph) = app_icon_style(&item.id, &item.icon, &item.label);
            cmds.push(SceneCommand::GradientRect {
                rect,
                top: top_c,
                bottom: bot_c,
                border: Some(if item.active {
                    ColorRgba::rgba(255, 255, 255, 220)
                } else {
                    ColorRgba::rgba(255, 255, 255, 96)
                }),
                top_highlight: Some(ColorRgba::rgba(255, 255, 255, 132)),
                radius: 11,
                shadow_spread: 4,
                shadow_offset_y: 2,
                shadow_alpha: 68,
            });
            cmds.push(SceneCommand::Icon {
                rect: dock_glyph_rect(rect),
                glyph,
                color: fg,
            });
            if !item.running_windows.is_empty() {
                let dw = if item.active { 12 } else { 4 };
                cmds.push(SceneCommand::RoundedRect {
                    rect: Rect::new(
                        rect.x + ((rect.width as i32 - dw) / 2),
                        rect.bottom() + 3,
                        dw as u32,
                        3,
                    ),
                    color: if item.active {
                        ColorRgba::rgb(255, 255, 255)
                    } else {
                        ColorRgba::rgba(220, 228, 244, 180)
                    },
                    border: None,
                    radius: 2,
                    blur_hint: false,
                });
            }
        }

        cmds
    }
}

fn dock_glyph_rect(slot: Rect) -> Rect {
    let g = ((slot.width.min(slot.height) * 29) / 46).max(18);
    Rect::new(
        slot.x + ((slot.width.saturating_sub(g)) / 2) as i32,
        slot.y + ((slot.height.saturating_sub(g)) / 2) as i32,
        g,
        g,
    )
}

fn app_icon_style(
    desktop_id: &str,
    icon_name: &str,
    label: &str,
) -> (ColorRgba, ColorRgba, ColorRgba, IconGlyph) {
    let key = format!("{} {} {}", desktop_id.to_ascii_lowercase(), icon_name.to_ascii_lowercase(), label.to_ascii_lowercase());
    if key.contains("files") || key.contains("file-manager") || key.contains("nautilus") {
        (ColorRgba::rgb(86, 178, 255), ColorRgba::rgb(24, 108, 232), ColorRgba::rgb(255, 255, 255), IconGlyph::Files)
    } else if key.contains("terminal") || key.contains("shell") || key.contains("konsole") {
        (ColorRgba::rgb(46, 56, 76), ColorRgba::rgb(18, 24, 36), ColorRgba::rgb(98, 236, 168), IconGlyph::Terminal)
    } else if key.contains("settings") || key.contains("preferences") {
        (ColorRgba::rgb(138, 152, 174), ColorRgba::rgb(72, 82, 102), ColorRgba::rgb(255, 255, 255), IconGlyph::Settings)
    } else if key.contains("monitor") || key.contains("system") {
        (ColorRgba::rgb(44, 212, 184), ColorRgba::rgb(12, 146, 134), ColorRgba::rgb(255, 255, 255), IconGlyph::Monitor)
    } else if key.contains("browser") || key.contains("web") || key.contains("firefox") || key.contains("chrom") {
        (ColorRgba::rgb(64, 196, 255), ColorRgba::rgb(38, 110, 240), ColorRgba::rgb(255, 255, 255), IconGlyph::Globe)
    } else if key.contains("editor") || key.contains("text") || key.contains("note") || key.contains("vim") {
        (ColorRgba::rgb(255, 204, 72), ColorRgba::rgb(232, 148, 22), ColorRgba::rgb(255, 255, 255), IconGlyph::TextDoc)
    } else if key.contains("image") || key.contains("photo") || key.contains("gallery") {
        (ColorRgba::rgb(255, 118, 148), ColorRgba::rgb(212, 62, 128), ColorRgba::rgb(255, 255, 255), IconGlyph::Image)
    } else if key.contains("music") || key.contains("audio") {
        (ColorRgba::rgb(255, 92, 112), ColorRgba::rgb(220, 42, 76), ColorRgba::rgb(255, 255, 255), IconGlyph::Music)
    } else if key.contains("video") || key.contains("media") || key.contains("mpv") || key.contains("vlc") {
        (ColorRgba::rgb(164, 108, 255), ColorRgba::rgb(104, 52, 224), ColorRgba::rgb(255, 255, 255), IconGlyph::Video)
    } else {
        let ch = label.chars().find(|c| c.is_ascii_alphanumeric()).unwrap_or('A');
        (ColorRgba::rgb(138, 112, 232), ColorRgba::rgb(82, 58, 192), ColorRgba::rgb(255, 255, 255), IconGlyph::AppBadge(ch))
    }
}
