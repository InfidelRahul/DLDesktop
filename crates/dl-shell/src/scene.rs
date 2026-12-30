//! Backend-agnostic declarative scene description produced by `dl-shell`.
//!
//! Compositor renderers (`dl-compositor` GLES, Linux DRM/KMS, or software fallback)
//! translate these primitives using `MaterialPolicy` without duplicating shell layout logic.

use dl_core::{
    ColorRgba, LayoutClass, MaterialQuality, Rect, ThemeMode, UiStyle, WindowId, WindowRecord,
    Workspace, WorkspaceId,
};
use dl_design::{IconTilePalette, NeutralPalette, StatusPalette};

use crate::state::{QuickToggle, ShellMode, ShellState, SystemMenuItem};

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
    BatteryCharging,
    Brightness,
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
    Check,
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

impl GlassSurface {
    /// Maps legacy scene glass slot names onto the canonical `dl-design` role.
    pub const fn material_role(self) -> dl_design::MaterialRole {
        match self {
            Self::TopBar => dl_design::MaterialRole::TopBar,
            Self::Dock => dl_design::MaterialRole::Dock,
            Self::ClockPill => dl_design::MaterialRole::Frosted,
            Self::Panel => dl_design::MaterialRole::Panel,
            Self::Window => dl_design::MaterialRole::Floating,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneCommand {
    /// Original coastal suspension bridge or built-in scenic wallpaper variant (`0..=3`).
    Wallpaper { rect: Rect, dark: bool, variant: u8 },
    /// Crisp Bootstrap Icons vector glyph drawn inside `rect`.
    Icon {
        rect: Rect,
        glyph: IconGlyph,
        color: ColorRgba,
    },
    /// Dark frosted Clock Widget card displayed bottom-left above Dock (or top of Mobile grid).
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
        bold: bool,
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
        Self::build_internal(
            shell,
            workspaces,
            all_windows,
            active_workspace,
            z_order_bottom_first,
            true,
        )
    }

    /// Emits only wallpaper, desktop clock/mobile grid, window frames/shadows,
    /// `GlassBackdrop` hints, and `WindowSurfaceSlot` cutouts so `dl_shell::kit_view`
    /// owns Top Bar, Dock, Launcher, Quick Settings, Notifications, and System Menu
    /// without duplicating any shell chrome command.
    pub fn build_backdrop_and_windows(
        shell: &ShellState,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
        z_order_bottom_first: &[WindowId],
    ) -> Vec<SceneCommand> {
        Self::build_internal(
            shell,
            workspaces,
            all_windows,
            active_workspace,
            z_order_bottom_first,
            false,
        )
    }

    fn build_internal(
        shell: &ShellState,
        workspaces: &[Workspace],
        all_windows: &[WindowRecord],
        active_workspace: WorkspaceId,
        z_order_bottom_first: &[WindowId],
        include_shell_chrome: bool,
    ) -> Vec<SceneCommand> {
        let policy = shell.material_policy();
        let dark = shell.theme_mode == ThemeMode::Dark;
        let blur = policy.quality != MaterialQuality::Solid;
        let resolved_sys = shell.resolved_theme();
        let colors = resolved_sys.colors;
        let panel_mat = resolved_sys.material(dl_design::MaterialRole::Panel);
        let (panel_top, panel_bot) = match policy.quality {
            MaterialQuality::GlassBlur | MaterialQuality::TranslucentFlat => (
                panel_mat
                    .params
                    .tint
                    .scale_brightness(if dark { 1.48 } else { 1.04 })
                    .with_alpha(if dark { 18 } else { 44 }),
                panel_mat.params.tint.with_alpha(if dark { 6 } else { 16 }),
            ),
            MaterialQuality::Solid => (
                resolved_sys.colors.surface.elevated,
                resolved_sys.colors.surface.card,
            ),
        };
        let border = Some(resolved_sys.colors.border.strong);
        let rim_a = (panel_mat.params.specular_top_highlight * 255.0)
            .round()
            .clamp(
                if dark { 24.0 } else { 115.0 },
                if dark { 72.0 } else { 205.0 },
            ) as u8;
        let top_hl = Some(dl_design::NeutralPalette::WHITE.with_alpha(rim_a));
        let full = Rect::new(
            0,
            0,
            shell.output.logical_size.width,
            shell.output.logical_size.height,
        );
        let safe = shell.output.usable_bounds();
        let regions = shell.compute_regions(workspaces, all_windows, active_workspace);
        let layout_class = shell.layout_inputs(all_windows.len()).layout_class();
        let small_720 = safe.width < 720;
        let work = shell.layout_inputs(all_windows.len()).work_area();

        let mut cmds = Vec::new();
        cmds.push(SceneCommand::Wallpaper {
            rect: full,
            dark,
            variant: shell.wallpaper_id,
        });

        // Brightness + Power Saver dim overlay (Z-order 2, strictly above wallpaper).
        let bri_dim = (100u8
            .saturating_sub(shell.quick_settings.screen_brightness_pct.clamp(25, 100))
            as u32)
            * 180
            / 100;
        let ps_dim = if shell.quick_settings.power_saver {
            28u32
        } else {
            0u32
        };
        let dim_a = (bri_dim + ps_dim).min(185) as u8;
        if dim_a > 0 {
            cmds.push(SceneCommand::RoundedRect {
                rect: full,
                color: NeutralPalette::BLACK.with_alpha(dim_a),
                border: None,
                radius: 0,
                blur_hint: false,
            });
        }

        // 0. Desktop Clock Widget (§7 bottom-left dark frosted card) or Mobile scrollable app grid.
        if shell.mode == ShellMode::Desktop {
            if shell.ui_style == UiStyle::Mobile {
                let (_, _, _, _, _, _, max_scroll) = shell.mobile_grid_metrics(work);
                let scroll_y = shell.mobile_scroll_y.clamp(0, max_scroll);
                if blur {
                    cmds.push(SceneCommand::GlassBackdrop {
                        rect: work,
                        radius: 0,
                        surface: GlassSurface::Panel,
                    });
                }
                cmds.push(SceneCommand::RoundedRect {
                    rect: work,
                    color: if dark {
                        NeutralPalette::OBSIDIAN_950.with_alpha(96)
                    } else {
                        NeutralPalette::CLOUD_150.with_alpha(92)
                    },
                    border: None,
                    radius: 0,
                    blur_hint: blur,
                });

                let cw = 216u32.min(work.width.saturating_sub(28));
                let ch = 66u32;
                let cx = work.x + (work.width as i32 - cw as i32) / 2;
                let cy = work.y + 12 - scroll_y;
                if cy + ch as i32 > work.y {
                    let clock_rect = Rect::new(cx, cy, cw, ch);
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop {
                            rect: clock_rect,
                            radius: 18,
                            surface: GlassSurface::ClockPill,
                        });
                    }
                    cmds.push(SceneCommand::ClockWidget {
                        rect: clock_rect,
                        time: shell.clock_label.clone(),
                        date: shell.date_label.clone(),
                        dark: true,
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
                        border: Some(NeutralPalette::WHITE.with_alpha(92)),
                        top_highlight: Some(NeutralPalette::WHITE.with_alpha(118)),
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
                            NeutralPalette::WHITE
                        } else {
                            NeutralPalette::INK_900
                        },
                        centered: true,
                        bold: true,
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
                        color: NeutralPalette::WHITE.with_alpha(148),
                        border: None,
                        radius: 2,
                        blur_hint: false,
                    });
                }
            } else if shell.show_clock_widget {
                // §7: always-dark frosted glass card bottom-left above Dock (Z-order 5-6).
                let (cw, ch, mx, my) = if small_720
                    || matches!(layout_class, LayoutClass::Portrait | LayoutClass::Compact)
                {
                    (
                        144u32.min(safe.width.saturating_sub(28)),
                        58u32,
                        14i32,
                        14i32,
                    )
                } else {
                    (192u32, 80u32, 18i32, 16i32)
                };
                let cx = safe.x + mx;
                let cy = regions.dock.y - ch as i32 - my;
                if cy > regions.top_bar.bottom() + 8 {
                    let clock_rect = Rect::new(cx, cy, cw, ch);
                    if blur {
                        cmds.push(SceneCommand::GlassBackdrop {
                            rect: clock_rect,
                            radius: 18,
                            surface: GlassSurface::ClockPill,
                        });
                    }
                    cmds.push(SceneCommand::ClockWidget {
                        rect: clock_rect,
                        time: shell.clock_label.clone(),
                        date: shell.date_label.clone(),
                        dark: true,
                    });
                }
            }
        }

        // 1. Floating real windows (§9: r=14, 40px titlebar, 12px traffic lights gap 8, app icon, resize grip).
        if shell.mode == ShellMode::Desktop {
            for &wid in z_order_bottom_first {
                let Some(win) = all_windows.iter().find(|w| {
                    w.id == wid && w.workspace == active_workspace && w.state.is_visible()
                }) else {
                    continue;
                };
                let chrome = shell.window_chrome_rects(win);
                let (win_top, win_bot) = if blur {
                    if dark {
                        (
                            NeutralPalette::WHITE.with_alpha(10),
                            NeutralPalette::OBSIDIAN_900.with_alpha(16),
                        )
                    } else {
                        (
                            NeutralPalette::WHITE.with_alpha(28),
                            NeutralPalette::CLOUD_150.with_alpha(30),
                        )
                    }
                } else {
                    (colors.surface.canvas, colors.surface.canvas)
                };
                let tb_a = ((shell.glass_opacity_pct.clamp(10, 100) as u16 * 145) / 100)
                    .clamp(24, 210) as u8;
                let (tb_top, tb_bot) = if win.focused {
                    if dark {
                        (
                            NeutralPalette::OBSIDIAN_900.with_alpha(if blur { tb_a } else { 248 }),
                            NeutralPalette::OBSIDIAN_950.with_alpha(if blur {
                                tb_a.saturating_sub(10)
                            } else {
                                246
                            }),
                        )
                    } else {
                        (
                            NeutralPalette::WHITE.with_alpha(if blur {
                                tb_a.saturating_add(24)
                            } else {
                                250
                            }),
                            NeutralPalette::CLOUD_100.with_alpha(if blur {
                                tb_a.saturating_add(10)
                            } else {
                                248
                            }),
                        )
                    }
                } else if dark {
                    (
                        NeutralPalette::OBSIDIAN_900.with_alpha(if blur {
                            tb_a.saturating_sub(12)
                        } else {
                            232
                        }),
                        NeutralPalette::OBSIDIAN_950.with_alpha(if blur {
                            tb_a.saturating_sub(20)
                        } else {
                            228
                        }),
                    )
                } else {
                    (
                        NeutralPalette::CLOUD_100.with_alpha(if blur { tb_a } else { 236 }),
                        NeutralPalette::CLOUD_150.with_alpha(if blur {
                            tb_a.saturating_sub(10)
                        } else {
                            234
                        }),
                    )
                };
                let win_border = if win.focused {
                    Some(colors.border.strong)
                } else {
                    Some(colors.border.subtle)
                };
                if blur {
                    cmds.push(SceneCommand::GlassBackdrop {
                        rect: chrome.frame,
                        radius: (resolved_sys.radii.window as u16),
                        surface: GlassSurface::Window,
                    });
                }
                cmds.push(SceneCommand::GradientRect {
                    rect: chrome.frame,
                    top: win_top,
                    bottom: win_bot,
                    border: win_border,
                    top_highlight: Some(NeutralPalette::WHITE.with_alpha(if dark {
                        20
                    } else {
                        130
                    })),
                    radius: (resolved_sys.radii.window as u16),
                    shadow_spread: if win.focused { 26 } else { 14 },
                    shadow_offset_y: if win.focused { 10 } else { 5 },
                    shadow_alpha: if win.focused { 108 } else { 72 },
                });
                cmds.push(SceneCommand::GradientRect {
                    rect: chrome.titlebar,
                    top: tb_top,
                    bottom: tb_bot,
                    border: None,
                    top_highlight: Some(NeutralPalette::WHITE.with_alpha(if dark {
                        18
                    } else {
                        128
                    })),
                    radius: (resolved_sys.radii.window as u16),
                    shadow_spread: 0,
                    shadow_offset_y: 0,
                    shadow_alpha: 0,
                });
                cmds.push(SceneCommand::RoundedRect {
                    rect: Rect::new(
                        chrome.titlebar.x + 1,
                        chrome.titlebar.bottom().saturating_sub(1),
                        chrome.titlebar.width.saturating_sub(2),
                        1,
                    ),
                    color: colors.border.subtle,
                    border: None,
                    radius: 0,
                    blur_hint: false,
                });

                let title_str = if win.title.is_empty() {
                    if win.app_id.is_empty() {
                        "Window".into()
                    } else {
                        win.app_id.clone()
                    }
                } else {
                    win.title.clone()
                };
                let (_, _, _, app_glyph) = app_icon_style(&win.app_id, "", &title_str);
                let left_end = chrome.max_btn.right() + 14;
                let title_avail =
                    chrome.titlebar.right().saturating_sub(left_end + 12).max(0) as u32;
                let icon_d = 17u32;
                let icon_x = chrome.titlebar.x + 86;
                if icon_x + icon_d as i32 + 24 < chrome.titlebar.right() {
                    let iy = chrome.titlebar.y
                        + ((chrome.titlebar.height.saturating_sub(icon_d)) / 2) as i32;
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(icon_x, iy, icon_d, icon_d),
                        glyph: app_glyph,
                        color: if win.focused {
                            colors.text.primary
                        } else {
                            colors.text.secondary
                        },
                    });
                }
                cmds.push(SceneCommand::Text {
                    rect: Rect::new(
                        icon_x + 23,
                        chrome.titlebar.y,
                        chrome
                            .titlebar
                            .right()
                            .saturating_sub(icon_x + 31)
                            .max(0)
                            .min(title_avail as i32) as u32,
                        chrome.titlebar.height,
                    ),
                    text: title_str,
                    color: if win.focused {
                        colors.text.primary
                    } else {
                        colors.text.secondary
                    },
                    centered: false,
                    bold: true,
                    dimmed: !win.focused,
                });

                // Original Horizon Glass rounded-square pill window controls (close/min/max)
                // with crisp monochrome surfaces and restrained semantic close accent on focus.
                let controls = [
                    (
                        chrome.close_btn,
                        IconGlyph::Close,
                        StatusPalette::ERROR.with_alpha(210),
                    ),
                    (
                        chrome.min_btn,
                        IconGlyph::Dash,
                        NeutralPalette::WHITE.with_alpha(if dark { 38 } else { 200 }),
                    ),
                    (
                        chrome.max_btn,
                        IconGlyph::Plus,
                        NeutralPalette::WHITE.with_alpha(if dark { 38 } else { 200 }),
                    ),
                ];
                let btn_d = 16u32;
                for (btn, glyph, active_c) in controls {
                    let fill = if win.focused {
                        active_c
                    } else {
                        NeutralPalette::SLATE_400.with_alpha(72)
                    };
                    let pill = Rect::new(
                        btn.x + ((btn.width.saturating_sub(btn_d)) / 2) as i32,
                        btn.y + ((btn.height.saturating_sub(btn_d)) / 2) as i32,
                        btn_d,
                        btn_d,
                    );
                    cmds.push(SceneCommand::RoundedRect {
                        rect: pill,
                        color: fill,
                        border: Some(if win.focused {
                            colors.border.strong
                        } else {
                            colors.border.subtle
                        }),
                        radius: 5,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(pill.x + 3, pill.y + 3, btn_d - 6, btn_d - 6),
                        glyph,
                        color: if win.focused && matches!(glyph, IconGlyph::Close) {
                            NeutralPalette::WHITE
                        } else if win.focused {
                            colors.text.primary
                        } else {
                            colors.text.tertiary
                        },
                    });
                }
                cmds.push(SceneCommand::WindowSurfaceSlot {
                    window_id: win.id,
                    dest: chrome.content,
                    focused: win.focused,
                    in_overview: false,
                });
                // Subtle bottom-left, bottom-right, and bottom edge resize cues on focused floating windows.
                if win.state == dl_core::WindowState::Mapped {
                    let cue = if win.focused {
                        colors.text.tertiary
                    } else {
                        colors.border.subtle
                    };
                    if shell.capabilities.input.pointer || win.focused {
                        let gx = chrome.frame.right() - 16;
                        let gy = chrome.frame.bottom() - 16;
                        cmds.push(SceneCommand::RoundedRect {
                            rect: Rect::new(gx + 5, gy + 11, 7, 1),
                            color: cue,
                            border: None,
                            radius: 0,
                            blur_hint: false,
                        });
                        cmds.push(SceneCommand::RoundedRect {
                            rect: Rect::new(gx + 11, gy + 5, 1, 7),
                            color: cue,
                            border: None,
                            radius: 0,
                            blur_hint: false,
                        });
                        let lx = chrome.frame.x + 4;
                        cmds.push(SceneCommand::RoundedRect {
                            rect: Rect::new(lx, gy + 11, 7, 1),
                            color: cue,
                            border: None,
                            radius: 0,
                            blur_hint: false,
                        });
                        cmds.push(SceneCommand::RoundedRect {
                            rect: Rect::new(lx, gy + 5, 1, 7),
                            color: cue,
                            border: None,
                            radius: 0,
                            blur_hint: false,
                        });
                    }
                    if win.focused && chrome.frame.width >= 120 {
                        let pw = 36u32;
                        cmds.push(SceneCommand::RoundedRect {
                            rect: Rect::new(
                                chrome.frame.x + (chrome.frame.width as i32 - pw as i32) / 2,
                                chrome.frame.bottom() - 4,
                                pw,
                                2,
                            ),
                            color: colors.border.strong,
                            border: None,
                            radius: 1,
                            blur_hint: false,
                        });
                    }
                }
            }
        }

        // 2. Active modal overlay (Overview / Launcher / Quick Settings / Notifications / System Menu).
        if shell.mode != ShellMode::Desktop && shell.mode != ShellMode::SystemMenu {
            if shell.mode == ShellMode::Launcher && blur {
                cmds.push(SceneCommand::GlassBackdrop {
                    rect: full,
                    radius: 0,
                    surface: GlassSurface::Panel,
                });
            }
            cmds.push(SceneCommand::RoundedRect {
                rect: full,
                color: if shell.mode == ShellMode::Launcher {
                    colors
                        .overlay
                        .scrim
                        .with_alpha(if dark { 150 } else { 112 })
                } else {
                    colors.overlay.scrim
                },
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
                        top: if active {
                            colors.accent.primary
                        } else {
                            panel_top
                        },
                        bottom: if active { colors.accent.ink } else { panel_bot },
                        border,
                        top_highlight: top_hl,
                        radius: 20u16,
                        shadow_spread: 6,
                        shadow_offset_y: 2,
                        shadow_alpha: 64,
                    });
                    cmds.push(SceneCommand::Text {
                        rect,
                        text: label,
                        color: if active {
                            colors.accent.foreground
                        } else {
                            colors.text.primary
                        },
                        centered: true,
                        bold: active,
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
                        radius: 20u16,
                        shadow_spread: 0,
                        shadow_offset_y: 0,
                        shadow_alpha: 0,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(add_btn.x + 8, add_btn.y + 7, 20, 20),
                        glyph: IconGlyph::Plus,
                        color: colors.text.primary,
                    });
                }
                for (card, close_btn, wid) in regions.overview_cards {
                    let focused = all_windows.iter().any(|w| w.id == wid && w.focused);
                    cmds.push(SceneCommand::GradientRect {
                        rect: card,
                        top: colors.surface.elevated,
                        bottom: colors.surface.canvas,
                        border: Some(if focused {
                            colors.accent.primary
                        } else {
                            colors.border.subtle
                        }),
                        top_highlight: top_hl,
                        radius: (resolved_sys.radii.window as u16),
                        shadow_spread: 12,
                        shadow_offset_y: 5,
                        shadow_alpha: 100,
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
                        color: colors.status.error,
                        border: Some(NeutralPalette::BLACK.with_alpha(48)),
                        radius: 14,
                        blur_hint: false,
                    });
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(close_btn.x + 6, close_btn.y + 6, 16, 16),
                        glyph: IconGlyph::Close,
                        color: NeutralPalette::WHITE,
                    });
                }
            }
            _ => {}
        }
        if include_shell_chrome {
            match shell.mode {
                ShellMode::Desktop | ShellMode::Overview => {}
                ShellMode::Launcher => {
                    if let Some(panel) = regions.overlay_panel {
                        if let Some(search_rect) = regions.launcher_search {
                            if blur {
                                cmds.push(SceneCommand::GlassBackdrop {
                                    rect: search_rect,
                                    radius: 20u16,
                                    surface: GlassSurface::Panel,
                                });
                            }
                            cmds.push(SceneCommand::RoundedRect {
                                rect: search_rect,
                                color: if dark {
                                    NeutralPalette::WHITE.with_alpha(26)
                                } else {
                                    NeutralPalette::WHITE.with_alpha(196)
                                },
                                border: Some(NeutralPalette::WHITE.with_alpha(64)),
                                radius: 20u16,
                                blur_hint: false,
                            });
                            cmds.push(SceneCommand::Icon {
                                rect: Rect::new(search_rect.x + 12, search_rect.y + 11, 16, 16),
                                glyph: IconGlyph::Search,
                                color: NeutralPalette::WHITE.with_alpha(200),
                            });
                            let search_label = if shell.search_query.is_empty() {
                                String::from("Search applications...")
                            } else {
                                shell.search_query.clone()
                            };
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(
                                    search_rect.x + 34,
                                    search_rect.y,
                                    search_rect.width.saturating_sub(42),
                                    search_rect.height,
                                ),
                                text: search_label,
                                color: NeutralPalette::WHITE,
                                centered: false,
                                bold: false,
                                dimmed: shell.search_query.is_empty(),
                            });
                        }

                        let icon_sz = if work.width >= 900 { 62u32 } else { 50u32 };
                        for (rect, desktop_id) in regions.launcher_slots {
                            let app = shell.apps.iter().find(|a| a.desktop_id == desktop_id);
                            let name = app
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| desktop_id.clone());
                            let icon_name = app.map(|a| a.icon.as_str()).unwrap_or("");
                            let (top_c, bot_c, fg, glyph) =
                                app_icon_style(&desktop_id, icon_name, &name);
                            let icon_box = Rect::new(
                                rect.x + (rect.width as i32 - icon_sz as i32) / 2,
                                rect.y + 2,
                                icon_sz,
                                icon_sz,
                            );
                            cmds.push(SceneCommand::GradientRect {
                                rect: icon_box,
                                top: top_c,
                                bottom: bot_c,
                                border: Some(NeutralPalette::WHITE.with_alpha(84)),
                                top_highlight: Some(NeutralPalette::WHITE.with_alpha(110)),
                                radius: (icon_sz / 4) as u16,
                                shadow_spread: 8,
                                shadow_offset_y: 4,
                                shadow_alpha: 96,
                            });
                            let pad_i = (icon_sz / 5) as i32;
                            cmds.push(SceneCommand::Icon {
                                rect: Rect::new(
                                    icon_box.x + pad_i,
                                    icon_box.y + pad_i,
                                    icon_sz.saturating_sub((pad_i * 2) as u32),
                                    icon_sz.saturating_sub((pad_i * 2) as u32),
                                ),
                                glyph,
                                color: fg,
                            });
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(
                                    rect.x + 2,
                                    icon_box.bottom() + 4,
                                    rect.width.saturating_sub(4),
                                    20,
                                ),
                                text: name,
                                color: NeutralPalette::WHITE,
                                centered: true,
                                bold: true,
                                dimmed: false,
                            });
                        }

                        // Right Workspaces live preview column (>= 900px, §12).
                        if !regions.launcher_ws_cards.is_empty() {
                            let first = regions.launcher_ws_cards[0].0;
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(first.x, panel.y + 14, first.width, 22),
                                text: "Workspaces".into(),
                                color: NeutralPalette::WHITE.with_alpha(232),
                                centered: false,
                                bold: true,
                                dimmed: false,
                            });
                            let fw = full.width.max(1) as f32;
                            let fh = full.height.max(1) as f32;
                            for (card, ws_id) in regions.launcher_ws_cards {
                                let active = ws_id == active_workspace;
                                cmds.push(SceneCommand::RoundedRect {
                                    rect: card,
                                    color: if dark {
                                        NeutralPalette::SLATE_800.with_alpha(196)
                                    } else {
                                        NeutralPalette::SLATE_700.with_alpha(178)
                                    },
                                    border: Some(if active {
                                        colors.accent.primary
                                    } else {
                                        NeutralPalette::WHITE.with_alpha(58)
                                    }),
                                    radius: (resolved_sys.radii.card as u16),
                                    blur_hint: false,
                                });
                                // Scaled live window rects with accent title strips.
                                for win in all_windows
                                    .iter()
                                    .filter(|w| w.workspace == ws_id && w.state.is_visible())
                                {
                                    let mx = card.x
                                        + 6
                                        + ((win.geometry.x.max(0) as f32 / fw)
                                            * (card.width - 12) as f32)
                                            as i32;
                                    let my = card.y
                                        + 6
                                        + ((win.geometry.y.max(0) as f32 / fh)
                                            * (card.height - 12) as f32)
                                            as i32;
                                    let mw = (((win.geometry.width as f32 / fw)
                                        * (card.width - 12) as f32)
                                        as u32)
                                        .clamp(12, card.width.saturating_sub(12));
                                    let mh = (((win.geometry.height as f32 / fh)
                                        * (card.height - 12) as f32)
                                        as u32)
                                        .clamp(10, card.height.saturating_sub(12));
                                    let rx = mx.clamp(card.x + 4, card.right() - mw as i32 - 4);
                                    let ry = my.clamp(card.y + 4, card.bottom() - mh as i32 - 4);
                                    cmds.push(SceneCommand::RoundedRect {
                                        rect: Rect::new(rx, ry, mw, mh),
                                        color: NeutralPalette::CLOUD_100.with_alpha(210),
                                        border: None,
                                        radius: 3,
                                        blur_hint: false,
                                    });
                                    cmds.push(SceneCommand::RoundedRect {
                                        rect: Rect::new(rx, ry, mw, 4),
                                        color: if win.focused {
                                            colors.accent.primary
                                        } else {
                                            colors.text.tertiary
                                        },
                                        border: None,
                                        radius: 2,
                                        blur_hint: false,
                                    });
                                }
                                let label = workspaces
                                    .iter()
                                    .find(|w| w.id == ws_id)
                                    .map(|w| w.name.clone())
                                    .unwrap_or_else(|| format!("Workspace {}", ws_id.0));
                                cmds.push(SceneCommand::Text {
                                    rect: Rect::new(
                                        card.x + 8,
                                        card.bottom() - 22,
                                        card.width.saturating_sub(16),
                                        18,
                                    ),
                                    text: label,
                                    color: NeutralPalette::WHITE,
                                    centered: false,
                                    bold: active,
                                    dimmed: !active,
                                });
                            }
                            if let Some(add) = regions.launcher_ws_add {
                                cmds.push(SceneCommand::RoundedRect {
                                    rect: add,
                                    color: NeutralPalette::WHITE.with_alpha(24),
                                    border: Some(NeutralPalette::WHITE.with_alpha(86)),
                                    radius: (resolved_sys.radii.control as u16),
                                    blur_hint: false,
                                });
                                cmds.push(SceneCommand::Text {
                                    rect: add,
                                    text: "+ New Workspace".into(),
                                    color: NeutralPalette::WHITE,
                                    centered: true,
                                    bold: false,
                                    dimmed: false,
                                });
                            }
                        }
                    }
                }
                ShellMode::QuickSettings => {
                    if let Some(panel) = regions.overlay_panel {
                        if blur {
                            cmds.push(SceneCommand::GlassBackdrop {
                                rect: panel,
                                radius: (resolved_sys.radii.panel as u16),
                                surface: GlassSurface::Panel,
                            });
                        }
                        cmds.push(SceneCommand::GradientRect {
                            rect: panel,
                            top: panel_top,
                            bottom: panel_bot,
                            border: Some(colors.border.subtle),
                            top_highlight: top_hl,
                            radius: (resolved_sys.radii.panel as u16),
                            shadow_spread: 22,
                            shadow_offset_y: 8,
                            shadow_alpha: 112,
                        });
                    }

                    for (rect, kind) in regions.quick_toggles {
                        let is_pill = matches!(
                            kind,
                            QuickToggle::ThemeMode
                                | QuickToggle::DoNotDisturb
                                | QuickToggle::PowerSaver
                        );
                        if is_pill {
                            let (label, glyph, active) = match kind {
                                QuickToggle::ThemeMode => (
                                    if dark { "Dark" } else { "Light" },
                                    if dark {
                                        IconGlyph::Moon
                                    } else {
                                        IconGlyph::Sun
                                    },
                                    dark,
                                ),
                                QuickToggle::DoNotDisturb => {
                                    ("DND", IconGlyph::Bell, shell.quick_settings.do_not_disturb)
                                }
                                QuickToggle::PowerSaver => (
                                    "Saver",
                                    IconGlyph::Brightness,
                                    shell.quick_settings.power_saver,
                                ),
                                _ => unreachable!(),
                            };
                            cmds.push(SceneCommand::RoundedRect {
                                rect,
                                color: if active {
                                    colors.accent.primary
                                } else {
                                    colors.surface.card
                                },
                                border: Some(colors.border.subtle),
                                radius: 20u16,
                                blur_hint: false,
                            });
                            let fg = if active {
                                colors.accent.foreground
                            } else {
                                colors.text.primary
                            };
                            cmds.push(SceneCommand::Icon {
                                rect: Rect::new(
                                    rect.x + 10,
                                    rect.y + (rect.height as i32 - 14) / 2,
                                    14,
                                    14,
                                ),
                                glyph,
                                color: fg,
                            });
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(
                                    rect.x + 26,
                                    rect.y,
                                    rect.width.saturating_sub(32),
                                    rect.height,
                                ),
                                text: label.into(),
                                color: fg,
                                centered: false,
                                bold: active,
                                dimmed: false,
                            });
                            continue;
                        }

                        let (label, glyph, available, active) = match kind {
                            QuickToggle::Wifi => (
                                "Wi-Fi",
                                IconGlyph::Wifi,
                                !shell.quick_settings.airplane_mode
                                    && shell.capabilities.system.networking
                                    && shell.quick_settings.wifi_enabled.is_some(),
                                shell.quick_settings.wifi_enabled.unwrap_or(false),
                            ),
                            QuickToggle::Bluetooth => (
                                "Bluetooth",
                                IconGlyph::Bluetooth,
                                !shell.quick_settings.airplane_mode
                                    && shell.quick_settings.bluetooth_enabled.is_some(),
                                shell.quick_settings.bluetooth_enabled.unwrap_or(false),
                            ),
                            QuickToggle::Airplane => (
                                "Airplane",
                                IconGlyph::Power,
                                true,
                                shell.quick_settings.airplane_mode,
                            ),
                            QuickToggle::Cast => (
                                if shell.quick_settings.cast_searching {
                                    "Searching"
                                } else {
                                    "Cast"
                                },
                                IconGlyph::Display,
                                true,
                                shell.quick_settings.cast_searching,
                            ),
                            _ => unreachable!(),
                        };
                        cmds.push(SceneCommand::RoundedRect {
                            rect,
                            color: colors.surface.card,
                            border: Some(colors.border.subtle),
                            radius: (resolved_sys.radii.card as u16),
                            blur_hint: false,
                        });
                        let badge =
                            Rect::new(rect.x + 9, rect.y + (rect.height as i32 - 34) / 2, 34, 34);
                        cmds.push(SceneCommand::RoundedRect {
                            rect: badge,
                            color: if available && active {
                                colors.accent.primary
                            } else if dark {
                                NeutralPalette::WHITE.with_alpha(28)
                            } else {
                                NeutralPalette::OBSIDIAN_900.with_alpha(22)
                            },
                            border: None,
                            radius: 17,
                            blur_hint: false,
                        });
                        let icon_fg = if available && active {
                            colors.accent.foreground
                        } else if available {
                            colors.text.primary
                        } else {
                            colors.text.tertiary
                        };
                        cmds.push(SceneCommand::Icon {
                            rect: Rect::new(badge.x + 9, badge.y + 9, 16, 16),
                            glyph,
                            color: icon_fg,
                        });
                        cmds.push(SceneCommand::Text {
                            rect: Rect::new(
                                badge.right() + 8,
                                rect.y,
                                rect.width.saturating_sub(54),
                                rect.height,
                            ),
                            text: label.into(),
                            color: if available {
                                colors.text.primary
                            } else {
                                colors.text.tertiary
                            },
                            centered: false,
                            bold: true,
                            dimmed: !available,
                        });
                    }

                    // Brightness (software dim overlay) & Volume sliders.
                    if let Some(track) = regions.qs_brightness_slider {
                        draw_slider_row(
                            &mut cmds,
                            track,
                            IconGlyph::Sun,
                            IconGlyph::Brightness,
                            (shell.quick_settings.screen_brightness_pct.clamp(25, 100) - 25) as f32
                                / 75.0,
                            true,
                            &resolved_sys,
                        );
                    }
                    if let Some(track) = regions.qs_volume_slider {
                        let avail = shell.quick_settings.volume_pct.is_some();
                        let frac = if shell.quick_settings.muted {
                            0.0
                        } else {
                            shell.quick_settings.volume_pct.unwrap_or(0) as f32 / 100.0
                        };
                        draw_slider_row(
                            &mut cmds,
                            track,
                            IconGlyph::Volume,
                            IconGlyph::Volume,
                            frac,
                            avail,
                            &resolved_sys,
                        );
                    }

                    // Inset Notifications card (§10).
                    if let Some(card) = regions.qs_notif_card {
                        cmds.push(SceneCommand::RoundedRect {
                            rect: card,
                            color: colors.surface.card,
                            border: Some(colors.border.subtle),
                            radius: (resolved_sys.radii.card as u16),
                            blur_hint: false,
                        });
                        cmds.push(SceneCommand::Text {
                            rect: Rect::new(card.x + 10, card.y + 6, 160, 22),
                            text: "Notifications".into(),
                            color: colors.text.primary,
                            centered: false,
                            bold: true,
                            dimmed: false,
                        });
                        if let Some(clear) = regions.notif_dismiss_all {
                            cmds.push(SceneCommand::Text {
                                rect: clear,
                                text: "Clear All".into(),
                                color: colors.accent.ink,
                                centered: true,
                                bold: false,
                                dimmed: shell.notifications().is_empty(),
                            });
                        }
                        if shell.notifications().is_empty() {
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(
                                    card.x + 12,
                                    card.y + 34,
                                    card.width.saturating_sub(24),
                                    card.height.saturating_sub(42),
                                ),
                                text: "You're all caught up".into(),
                                color: colors.text.secondary,
                                centered: true,
                                bold: false,
                                dimmed: true,
                            });
                        } else {
                            for (close, id) in regions.notif_dismiss_items {
                                let row_rect = Rect::new(
                                    card.x + 8,
                                    close.y - 10,
                                    card.width.saturating_sub(16),
                                    44,
                                );
                                cmds.push(SceneCommand::RoundedRect {
                                    rect: row_rect,
                                    color: colors.interaction.hover,
                                    border: Some(colors.border.subtle),
                                    radius: 9,
                                    blur_hint: false,
                                });
                                if let Some(notif) =
                                    shell.notifications().iter().find(|n| n.id == id)
                                {
                                    cmds.push(SceneCommand::Icon {
                                        rect: Rect::new(row_rect.x + 8, row_rect.y + 13, 18, 18),
                                        glyph: IconGlyph::Bell,
                                        color: colors.accent.primary,
                                    });
                                    cmds.push(SceneCommand::Text {
                                        rect: Rect::new(
                                            row_rect.x + 30,
                                            row_rect.y + 2,
                                            row_rect.width.saturating_sub(62),
                                            40,
                                        ),
                                        text: if notif.group_count > 1 {
                                            format!("{} ({})", notif.title, notif.group_count)
                                        } else {
                                            notif.title.clone()
                                        },
                                        color: colors.text.primary,
                                        centered: false,
                                        bold: false,
                                        dimmed: false,
                                    });
                                }
                                cmds.push(SceneCommand::Icon {
                                    rect: Rect::new(close.x + 4, close.y + 4, 14, 14),
                                    glyph: IconGlyph::Close,
                                    color: colors.text.secondary,
                                });
                            }
                        }
                    }
                }
                ShellMode::Notifications => {
                    if let Some(panel) = regions.overlay_panel {
                        if blur {
                            cmds.push(SceneCommand::GlassBackdrop {
                                rect: panel,
                                radius: (resolved_sys.radii.panel as u16),
                                surface: GlassSurface::Panel,
                            });
                        }
                        cmds.push(SceneCommand::GradientRect {
                            rect: panel,
                            top: panel_top,
                            bottom: panel_bot,
                            border: Some(colors.border.subtle),
                            top_highlight: top_hl,
                            radius: (resolved_sys.radii.panel as u16),
                            shadow_spread: 18,
                            shadow_offset_y: 8,
                            shadow_alpha: 112,
                        });
                        cmds.push(SceneCommand::Text {
                            rect: Rect::new(panel.x + 14, panel.y + 10, 180, 28),
                            text: format!("Notifications ({})", shell.notifications().len()),
                            color: colors.text.primary,
                            centered: false,
                            bold: true,
                            dimmed: false,
                        });
                    }
                    if let Some(clear) = regions.notif_dismiss_all {
                        cmds.push(SceneCommand::RoundedRect {
                            rect: clear,
                            color: colors.surface.card,
                            border: Some(colors.border.subtle),
                            radius: (resolved_sys.radii.control as u16),
                            blur_hint: false,
                        });
                        cmds.push(SceneCommand::Text {
                            rect: clear,
                            text: "Clear".into(),
                            color: colors.text.primary,
                            centered: true,
                            bold: false,
                            dimmed: false,
                        });
                    }
                    for (close, id) in regions.notif_dismiss_items {
                        let row_rect =
                            Rect::new(close.x.saturating_sub(256), close.y - 10, 290, 48);
                        cmds.push(SceneCommand::RoundedRect {
                            rect: row_rect,
                            color: colors.surface.card,
                            border: Some(colors.border.subtle),
                            radius: 12,
                            blur_hint: false,
                        });
                        if let Some(notif) = shell.notifications().iter().find(|n| n.id == id) {
                            cmds.push(SceneCommand::Icon {
                                rect: Rect::new(row_rect.x + 10, row_rect.y + 14, 20, 20),
                                glyph: IconGlyph::Bell,
                                color: colors.accent.primary,
                            });
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(
                                    row_rect.x + 36,
                                    row_rect.y + 4,
                                    row_rect.width.saturating_sub(72),
                                    40,
                                ),
                                text: if notif.group_count > 1 {
                                    format!("{} ({})", notif.title, notif.group_count)
                                } else {
                                    notif.title.clone()
                                },
                                color: colors.text.primary,
                                centered: false,
                                bold: false,
                                dimmed: false,
                            });
                        }
                        cmds.push(SceneCommand::Icon {
                            rect: Rect::new(close.x + 5, close.y + 5, 16, 16),
                            glyph: IconGlyph::Close,
                            color: colors.text.secondary,
                        });
                    }
                }
                ShellMode::SystemMenu => {
                    if let Some(panel) = regions.overlay_panel {
                        if blur {
                            cmds.push(SceneCommand::GlassBackdrop {
                                rect: panel,
                                radius: (resolved_sys.radii.menu as u16),
                                surface: GlassSurface::Panel,
                            });
                        }
                        cmds.push(SceneCommand::GradientRect {
                            rect: panel,
                            top: panel_top,
                            bottom: panel_bot,
                            border: Some(colors.border.strong),
                            top_highlight: top_hl,
                            radius: (resolved_sys.radii.menu as u16),
                            shadow_spread: 18,
                            shadow_offset_y: 8,
                            shadow_alpha: 112,
                        });
                        for (rect, item) in regions.system_menu_items {
                            let (label, checked, sep_after) = match item {
                                SystemMenuItem::Launcher => ("Applications Launcher", false, false),
                                SystemMenuItem::Overview => ("Overview & Workspaces", false, false),
                                SystemMenuItem::Settings => ("Settings...", false, true),
                                SystemMenuItem::ToggleClockWidget => {
                                    ("Show Clock Widget", shell.show_clock_widget, false)
                                }
                                SystemMenuItem::ToggleDarkMode => ("Dark Mode", dark, false),
                                SystemMenuItem::TogglePowerSaver => {
                                    ("Power Saver", shell.quick_settings.power_saver, false)
                                }
                                SystemMenuItem::ToggleReducedMotion => {
                                    ("Reduce Motion", shell.reduced_motion, false)
                                }
                                SystemMenuItem::ToggleHighContrast => {
                                    ("Increase Contrast", shell.high_contrast, true)
                                }
                                SystemMenuItem::LogOut => ("Log Out", false, false),
                            };
                            if checked {
                                cmds.push(SceneCommand::Icon {
                                    rect: Rect::new(
                                        rect.x + 6,
                                        rect.y + (rect.height as i32 - 14) / 2,
                                        14,
                                        14,
                                    ),
                                    glyph: IconGlyph::Check,
                                    color: colors.accent.primary,
                                });
                            }
                            cmds.push(SceneCommand::Text {
                                rect: Rect::new(
                                    rect.x + 24,
                                    rect.y,
                                    rect.width.saturating_sub(30),
                                    rect.height,
                                ),
                                text: label.into(),
                                color: if item == SystemMenuItem::LogOut {
                                    colors.status.error
                                } else {
                                    colors.text.primary
                                },
                                centered: false,
                                bold: false,
                                dimmed: false,
                            });
                            if sep_after {
                                cmds.push(SceneCommand::RoundedRect {
                                    rect: Rect::new(
                                        panel.x + 10,
                                        rect.bottom() + 3,
                                        panel.width.saturating_sub(20),
                                        1,
                                    ),
                                    color: colors.border.subtle,
                                    border: None,
                                    radius: 0,
                                    blur_hint: false,
                                });
                            }
                        }
                    }
                }
            }

            // 3. Global Top Menu Bar (§5: 30px desktop / 34px <720px, 22px electric-blue logo, bold app name, exact right cluster).
            let (tb_top, tb_bot) = if dark {
                (
                    NeutralPalette::OBSIDIAN_950.with_alpha(if blur { 4 } else { 226 }),
                    NeutralPalette::OBSIDIAN_950.with_alpha(if blur { 8 } else { 216 }),
                )
            } else {
                (
                    NeutralPalette::WHITE.with_alpha(if blur { 16 } else { 232 }),
                    NeutralPalette::CLOUD_50.with_alpha(if blur { 8 } else { 224 }),
                )
            };
            let top_fg = colors.text.primary;
            let top_bar_bg = Rect::new(0, 0, full.width, regions.top_bar.bottom().max(0) as u32);
            if blur {
                cmds.push(SceneCommand::GlassBackdrop {
                    rect: top_bar_bg,
                    radius: 0,
                    surface: GlassSurface::TopBar,
                });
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
            cmds.push(SceneCommand::RoundedRect {
                rect: Rect::new(
                    0,
                    top_bar_bg.bottom().saturating_sub(1),
                    top_bar_bg.width,
                    1,
                ),
                color: colors.border.subtle,
                border: None,
                radius: 0,
                blur_hint: false,
            });

            let active_title = all_windows
                .iter()
                .find(|w| w.focused)
                .map(|w| {
                    if w.title.is_empty() {
                        w.app_id.as_str()
                    } else {
                        w.title.as_str()
                    }
                })
                .filter(|s| !s.is_empty())
                .unwrap_or("DroidLinux");
            let logo_d = 22u32.min(regions.top_bar.height.saturating_sub(6));
            let logo_y =
                regions.top_bar.y + ((regions.top_bar.height.saturating_sub(logo_d)) / 2) as i32;
            cmds.push(SceneCommand::GradientRect {
                rect: Rect::new(regions.btn_system_menu.x, logo_y, logo_d, logo_d),
                top: IconTilePalette::SYSTEM_BADGE.0,
                bottom: IconTilePalette::SYSTEM_BADGE.1,
                border: Some(NeutralPalette::WHITE.with_alpha(84)),
                top_highlight: Some(NeutralPalette::WHITE.with_alpha(110)),
                radius: (logo_d / 2) as u16,
                shadow_spread: 0,
                shadow_offset_y: 0,
                shadow_alpha: 0,
            });
            cmds.push(SceneCommand::Icon {
                rect: Rect::new(
                    regions.btn_system_menu.x + 4,
                    logo_y + 4,
                    logo_d.saturating_sub(8),
                    logo_d.saturating_sub(8),
                ),
                glyph: IconGlyph::Layers,
                color: IconTilePalette::SYSTEM_BADGE.2,
            });
            cmds.push(SceneCommand::Text {
                rect: Rect::new(
                    regions.btn_system_menu.x + logo_d as i32 + 6,
                    regions.top_bar.y,
                    regions.btn_system_menu.width.saturating_sub(logo_d + 6),
                    regions.top_bar.height,
                ),
                text: active_title.to_owned(),
                color: top_fg,
                centered: false,
                bold: true,
                dimmed: false,
            });

            let ty = regions.top_bar.y + ((regions.top_bar.height.saturating_sub(14)) / 2) as i32;
            // Right cluster order (§5): Launcher dots -> Wi-Fi -> BT -> Speaker -> Battery -> Clock -> Bell -> Avatar.
            if let Some(lr) = regions.btn_launcher_top {
                let lx = lr.x + ((lr.width.saturating_sub(14)) / 2) as i32;
                cmds.push(SceneCommand::Icon {
                    rect: Rect::new(lx, ty, 14, 14),
                    glyph: IconGlyph::Launcher,
                    color: if shell.mode == ShellMode::Launcher {
                        colors.accent.primary
                    } else {
                        top_fg
                    },
                });
            }
            if let Some(sr) = regions.btn_speaker {
                let sx = sr.x + ((sr.width.saturating_sub(14)) / 2) as i32;
                cmds.push(SceneCommand::Icon {
                    rect: Rect::new(sx, ty, 14, 14),
                    glyph: IconGlyph::Volume,
                    color: if shell.quick_settings.muted {
                        colors.text.tertiary
                    } else {
                        top_fg
                    },
                });
            }

            // Quick Settings area: Wi-Fi, BT (when airplane off), Battery (if host reports it), Clock.
            let mut qx = regions.btn_quick_settings.x + 4;
            let show_full_date = !small_720
                && !shell.date_label.is_empty()
                && regions.btn_quick_settings.width >= 136;
            let clock_w = if show_full_date {
                136u32
            } else {
                50u32.min(regions.btn_quick_settings.width)
            };
            let battery_w = if !small_720
                && shell.quick_settings.battery_pct.is_some()
                && regions.btn_quick_settings.width >= clock_w + 46
            {
                46u32
            } else {
                0u32
            };
            let clock_x = regions
                .btn_quick_settings
                .right()
                .saturating_sub(clock_w as i32);
            let bat_x = clock_x - battery_w as i32;
            if shell.quick_settings.airplane_mode {
                if qx + 18 <= bat_x {
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(qx, ty, 14, 14),
                        glyph: IconGlyph::Power,
                        color: colors.status.warning,
                    });
                }
            } else {
                let wifi_on = shell.quick_settings.wifi_enabled.unwrap_or(false);
                if qx + 18 <= bat_x {
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(qx, ty, 14, 14),
                        glyph: IconGlyph::Wifi,
                        color: if wifi_on {
                            top_fg
                        } else {
                            colors.text.tertiary
                        },
                    });
                    qx += 21;
                }
                let bt_on = shell.quick_settings.bluetooth_enabled.unwrap_or(false);
                if qx + 18 <= bat_x {
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(qx, ty, 14, 14),
                        glyph: IconGlyph::Bluetooth,
                        color: if bt_on { top_fg } else { colors.text.tertiary },
                    });
                }
            }
            if let Some(pct) = shell.quick_settings.battery_pct {
                if battery_w > 0 {
                    let bat_color = if pct <= 20 {
                        colors.status.error
                    } else if shell.quick_settings.power_saver {
                        colors.status.success
                    } else {
                        top_fg
                    };
                    cmds.push(SceneCommand::Icon {
                        rect: Rect::new(bat_x, ty, 14, 14),
                        glyph: if shell.quick_settings.charging {
                            IconGlyph::BatteryCharging
                        } else {
                            IconGlyph::Battery
                        },
                        color: bat_color,
                    });
                    cmds.push(SceneCommand::Text {
                        rect: Rect::new(bat_x + 14, regions.top_bar.y, 32, regions.top_bar.height),
                        text: format!("{pct}%"),
                        color: top_fg,
                        centered: false,
                        bold: false,
                        dimmed: false,
                    });
                }
            }
            let clock_text = if show_full_date {
                format!("{}  {}", shell.date_label, shell.clock_label)
            } else {
                shell.clock_label.clone()
            };
            cmds.push(SceneCommand::Text {
                rect: Rect::new(clock_x, regions.top_bar.y, clock_w, regions.top_bar.height),
                text: clock_text,
                color: top_fg,
                centered: true,
                bold: false,
                dimmed: false,
            });

            let bell_x = regions.btn_notifications.x
                + ((regions.btn_notifications.width.saturating_sub(14)) / 2) as i32;
            let show_badge = shell.unread_notifications && !shell.quick_settings.do_not_disturb;
            cmds.push(SceneCommand::Icon {
                rect: Rect::new(bell_x, ty, 14, 14),
                glyph: if shell.quick_settings.do_not_disturb {
                    IconGlyph::Moon
                } else {
                    IconGlyph::Bell
                },
                color: top_fg,
            });
            if show_badge {
                cmds.push(SceneCommand::RoundedRect {
                    rect: Rect::new(bell_x + 9, ty - 2, 7, 7),
                    color: colors.status.error,
                    border: None,
                    radius: 4,
                    blur_hint: false,
                });
            }

            if let Some(av) = regions.btn_avatar {
                let av_d = 23u32;
                let av_y =
                    regions.top_bar.y + ((regions.top_bar.height.saturating_sub(av_d)) / 2) as i32;
                let av_x = av.x + ((av.width.saturating_sub(av_d)) / 2) as i32;
                cmds.push(SceneCommand::GradientRect {
                    rect: Rect::new(av_x, av_y, av_d, av_d),
                    top: colors.accent.primary,
                    bottom: colors.accent.ink,
                    border: Some(NeutralPalette::WHITE.with_alpha(96)),
                    top_highlight: None,
                    radius: 12,
                    shadow_spread: 0,
                    shadow_offset_y: 0,
                    shadow_alpha: 0,
                });
                let init = shell
                    .user_label
                    .chars()
                    .find(|c| c.is_ascii_alphanumeric())
                    .unwrap_or('U')
                    .to_ascii_uppercase()
                    .to_string();
                cmds.push(SceneCommand::Text {
                    rect: Rect::new(av_x, av_y, av_d, av_d),
                    text: init,
                    color: colors.accent.foreground,
                    centered: true,
                    bold: true,
                    dimmed: false,
                });
            }

            // 4. Floating Liquid Glass Dock (§8: radius 22, hairline separator, 4px running indicator).
            let dock_rad = resolved_sys.radii.dock as u16;
            if blur {
                cmds.push(SceneCommand::GlassBackdrop {
                    rect: regions.dock,
                    radius: dock_rad,
                    surface: GlassSurface::Dock,
                });
            }
            cmds.push(SceneCommand::GradientRect {
                rect: regions.dock,
                top: panel_top,
                bottom: panel_bot,
                border: Some(colors.border.strong),
                top_highlight: top_hl,
                radius: dock_rad,
                shadow_spread: 18,
                shadow_offset_y: 6,
                shadow_alpha: 98,
            });

            cmds.push(SceneCommand::GradientRect {
                rect: regions.dock_launcher_btn,
                top: if shell.mode == ShellMode::Launcher {
                    IconTilePalette::LAUNCHER_ACTIVE
                } else {
                    IconTilePalette::LAUNCHER.0
                },
                bottom: if shell.mode == ShellMode::Launcher {
                    colors.accent.primary
                } else {
                    IconTilePalette::LAUNCHER.1
                },
                border: Some(NeutralPalette::WHITE.with_alpha(86)),
                top_highlight: Some(NeutralPalette::WHITE.with_alpha(118)),
                radius: 12,
                shadow_spread: 4,
                shadow_offset_y: 2,
                shadow_alpha: 64,
            });
            cmds.push(SceneCommand::Icon {
                rect: dock_glyph_rect(regions.dock_launcher_btn),
                glyph: IconGlyph::Launcher,
                color: NeutralPalette::WHITE,
            });

            cmds.push(SceneCommand::GradientRect {
                rect: regions.dock_overview_btn,
                top: if shell.mode == ShellMode::Overview {
                    IconTilePalette::LAUNCHER_ACTIVE
                } else {
                    IconTilePalette::OVERVIEW.0
                },
                bottom: if shell.mode == ShellMode::Overview {
                    colors.accent.primary
                } else {
                    IconTilePalette::OVERVIEW.1
                },
                border: Some(NeutralPalette::WHITE.with_alpha(76)),
                top_highlight: Some(NeutralPalette::WHITE.with_alpha(108)),
                radius: 12,
                shadow_spread: 4,
                shadow_offset_y: 2,
                shadow_alpha: 64,
            });
            cmds.push(SceneCommand::Icon {
                rect: dock_glyph_rect(regions.dock_overview_btn),
                glyph: IconGlyph::Overview,
                color: NeutralPalette::WHITE,
            });

            let div_x = regions
                .dock_slots
                .first()
                .map(|(r, _)| (regions.dock_overview_btn.right() + r.x) / 2)
                .unwrap_or(regions.dock_overview_btn.right() + 5);
            cmds.push(SceneCommand::RoundedRect {
                rect: Rect::new(
                    div_x,
                    regions.dock.y + 12,
                    1,
                    regions.dock.height.saturating_sub(24),
                ),
                color: colors.border.strong,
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
                        NeutralPalette::WHITE.with_alpha(220)
                    } else {
                        NeutralPalette::WHITE.with_alpha(96)
                    }),
                    top_highlight: Some(NeutralPalette::WHITE.with_alpha(132)),
                    radius: 12,
                    shadow_spread: 4,
                    shadow_offset_y: 2,
                    shadow_alpha: 68,
                });
                cmds.push(SceneCommand::Icon {
                    rect: dock_glyph_rect(rect),
                    glyph,
                    color: fg,
                });
                // §8: 4px running dot below icon at 75% ink opacity.
                if !item.running_windows.is_empty() {
                    cmds.push(SceneCommand::RoundedRect {
                        rect: Rect::new(
                            rect.x + ((rect.width as i32 - 4) / 2),
                            rect.bottom() + 2,
                            4,
                            4,
                        ),
                        color: colors
                            .text
                            .primary
                            .with_alpha(if item.active { 235 } else { 191 }),
                        border: None,
                        radius: 2,
                        blur_hint: false,
                    });
                }
            }
        }

        cmds
    }
}

fn draw_slider_row(
    cmds: &mut Vec<SceneCommand>,
    row: Rect,
    left_icon: IconGlyph,
    right_icon: IconGlyph,
    frac: f32,
    available: bool,
    resolved: &dl_design::ResolvedTheme,
) {
    let colors = resolved.colors;
    let f = frac.clamp(0.0, 1.0);
    let cy = row.y + (row.height as i32) / 2;
    let icon_color = if available {
        colors.text.secondary
    } else {
        colors.text.tertiary
    };
    cmds.push(SceneCommand::Icon {
        rect: Rect::new(row.x + 6, cy - 7, 14, 14),
        glyph: left_icon,
        color: icon_color,
    });
    cmds.push(SceneCommand::Icon {
        rect: Rect::new(row.right() - 20, cy - 7, 14, 14),
        glyph: right_icon,
        color: icon_color,
    });
    let track_x = row.x + 28;
    let track_w = row.width.saturating_sub(56).max(20);
    let track_y = cy - 3;
    cmds.push(SceneCommand::RoundedRect {
        rect: Rect::new(track_x, track_y, track_w, 6),
        color: colors.interaction.hover,
        border: Some(colors.border.subtle),
        radius: 3,
        blur_hint: false,
    });
    let fill_w = ((track_w as f32 * f).round() as u32).min(track_w);
    if available && fill_w > 0 {
        cmds.push(SceneCommand::RoundedRect {
            rect: Rect::new(track_x, track_y, fill_w.max(6), 6),
            color: colors.accent.primary,
            border: None,
            radius: 3,
            blur_hint: false,
        });
    }
    if available {
        let knob_x =
            (track_x + fill_w as i32 - 7).clamp(track_x - 2, track_x + track_w as i32 - 12);
        cmds.push(SceneCommand::RoundedRect {
            rect: Rect::new(knob_x, cy - 7, 14, 14),
            color: NeutralPalette::WHITE,
            border: Some(NeutralPalette::BLACK.with_alpha(40)),
            radius: 7,
            blur_hint: false,
        });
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
    let key = format!(
        "{} {} {}",
        desktop_id.to_ascii_lowercase(),
        icon_name.to_ascii_lowercase(),
        label.to_ascii_lowercase()
    );
    if key.contains("files") || key.contains("file-manager") || key.contains("nautilus") {
        let (t, b, fg) = IconTilePalette::FILES;
        (t, b, fg, IconGlyph::Files)
    } else if key.contains("terminal") || key.contains("shell") || key.contains("konsole") {
        let (t, b, fg) = IconTilePalette::TERMINAL;
        (t, b, fg, IconGlyph::Terminal)
    } else if key.contains("settings") || key.contains("preferences") {
        let (t, b, fg) = IconTilePalette::SETTINGS;
        (t, b, fg, IconGlyph::Settings)
    } else if key.contains("monitor") || key.contains("system") {
        let (t, b, fg) = IconTilePalette::MONITOR;
        (t, b, fg, IconGlyph::Monitor)
    } else if key.contains("browser")
        || key.contains("web")
        || key.contains("firefox")
        || key.contains("chrom")
    {
        let (t, b, fg) = IconTilePalette::BROWSER;
        (t, b, fg, IconGlyph::Globe)
    } else if key.contains("editor")
        || key.contains("text")
        || key.contains("note")
        || key.contains("vim")
    {
        let (t, b, fg) = IconTilePalette::EDITOR;
        (t, b, fg, IconGlyph::TextDoc)
    } else if key.contains("image") || key.contains("photo") || key.contains("gallery") {
        let (t, b, fg) = IconTilePalette::IMAGES;
        (t, b, fg, IconGlyph::Image)
    } else if key.contains("music") || key.contains("audio") {
        let (t, b, fg) = IconTilePalette::AUDIO;
        (t, b, fg, IconGlyph::Music)
    } else if key.contains("video")
        || key.contains("media")
        || key.contains("mpv")
        || key.contains("vlc")
    {
        let (t, b, fg) = IconTilePalette::VIDEO;
        (t, b, fg, IconGlyph::Video)
    } else {
        let ch = label
            .chars()
            .find(|c| c.is_ascii_alphanumeric())
            .unwrap_or('A');
        let (t, b, fg) = IconTilePalette::DEFAULT_APP;
        (t, b, fg, IconGlyph::AppBadge(ch))
    }
}
