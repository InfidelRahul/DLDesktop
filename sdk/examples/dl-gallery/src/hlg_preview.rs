// SPDX-License-Identifier: MIT OR Apache-2.0
//! Renders real Horizon Luminous Glass (HLG) desktop screenshots directly via
//! `dl-kit` components (`SystemBar`, `DesktopIcon`, `GlassWindow`, `ControlCenter`,
//! `GlassNotification`, `GlassDock`, `GlassDockItem`), `dl-design` tokens, and
//! `dl-ui::Canvas` / `Painter` for side-by-side visual comparison against the
//! approved desktop prototype.

use std::path::Path;

use dl_core::{
    ColorRgba, DockPosition, MaterialPolicy, PlatformCapabilities, Rect, Size, ThemeMode,
};
use dl_design::{
    AppearancePreference, DensityMode, DesignSystem, ElevationToken, HlgOpticalTokens,
    MaterialRole, NeutralPalette, RadiusScale, StatusPalette,
};
use dl_kit::components::*;
use dl_kit::controls::{ButtonSize, ButtonVariant, CheckState};
use dl_kit::icon_system::{AppIconId, IconName, IconVariant};
use dl_kit::runtime::{CommandId, Component, Environment, NodeId, NodeInteraction, Painter};
use dl_kit::KitTheme;
use dl_ui::{Canvas, FontFace, PixelFormat};

use crate::png;

fn hlg_env(
    blur_pct: u8,
    opacity_pct: u8,
    dock_pos: DockPosition,
    touch_first: bool,
) -> Environment {
    let mut caps = PlatformCapabilities::minimal();
    caps.graphics.hardware_acceleration = true;
    caps.graphics.blur_supported = true;
    Environment {
        theme_mode: ThemeMode::Light,
        material_policy: MaterialPolicy::resolve(caps, false, false),
        scale: 1,
        text_base_px: 13.0,
        touch_first,
        glass_blur_pct: blur_pct,
        glass_opacity_pct: opacity_pct,
        glass_tint: None,
        dock_position: dock_pos,
        ..Environment::default()
    }
}

fn make_theme(env: &Environment) -> KitTheme {
    let sys = DesignSystem {
        appearance: AppearancePreference::Light,
        system_mode: ThemeMode::Light,
        density: if env.touch_first {
            DensityMode::TouchFirst
        } else {
            DensityMode::PointerFirst
        },
        glass_blur_pct: env.glass_blur_pct,
        glass_opacity_pct: env.glass_opacity_pct,
        glass_tint: env.glass_tint,
        dock_position: env.dock_position,
        blur_enabled: true,
        hardware_accelerated: true,
        ..DesignSystem::default()
    };
    KitTheme::from_system(sys)
}

/// Draws an original luminous translucent blue DLDesign folder icon (clean-room artwork).
fn draw_luminous_folder(painter: &mut Painter<'_>, rect: Rect, glyph: IconName) {
    let tab = Rect::new(rect.x + 2, rect.y + 4, (rect.width * 42) / 100, 14);
    painter.fill_rounded_gradient_glass(
        tab,
        5.0,
        ColorRgba::rgba(148, 206, 255, 220),
        ColorRgba::rgba(92, 162, 248, 220),
        Some(HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(180)),
        Some(NeutralPalette::WHITE.with_alpha(200)),
    );
    let body = Rect::new(
        rect.x,
        rect.y + 12,
        rect.width,
        rect.height.saturating_sub(14),
    );
    painter.draw_elevation_shadow(body, 9.0, ElevationToken::LOW);
    painter.fill_rounded_gradient_glass(
        body,
        9.0,
        ColorRgba::rgba(164, 214, 255, 238),
        ColorRgba::rgba(96, 158, 248, 242),
        Some(HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(200)),
        Some(NeutralPalette::WHITE.with_alpha(225)),
    );
    let ic_sz = (body.width * 40 / 100).clamp(16, 26);
    painter.draw_icon(
        Rect::new(
            body.x + (body.width as i32 - ic_sz as i32) / 2,
            body.y + (body.height as i32 - ic_sz as i32) / 2,
            ic_sz,
            ic_sz,
        ),
        glyph,
        IconVariant::Outline,
        NeutralPalette::WHITE.with_alpha(235),
    );
}

/// Draws a high-detail procedural alpine mountain lake + dawn glow + pine shoreline
/// + mirror water reflection matching the lighting/depth mood of the approved HLG
/// prototype (zero external JPEG dependencies inside headless `dl-ui` tests).
fn draw_alpine_reflection_wallpaper(canvas: &mut Canvas) {
    let w = canvas.width();
    let h = canvas.height();
    let fw = w.max(1) as f32;
    let fh = h.max(1) as f32;
    let horizon = 0.56f32;
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let ridge_h = |u: f32| -> f32 {
        let m1 = (-(u - 0.14).powi(2) * 38.0).exp() * 0.14;
        let m2 = (-(u - 0.30).powi(2) * 52.0).exp() * 0.19;
        let m3 = (-(u - 0.56).powi(2) * 44.0).exp() * 0.21;
        let m4 = (-(u - 0.72).powi(2) * 60.0).exp() * 0.17;
        let m5 = (-(u - 0.90).powi(2) * 36.0).exp() * 0.14;
        let crags =
            0.016 * (u * 39.0).sin().abs() + 0.010 * (u * 83.0).cos() + 0.005 * (u * 151.0).sin();
        (horizon - 0.03 - (m1 + m2 + m3 + m4 + m5) + crags).clamp(0.18, horizon - 0.01)
    };
    let sample_sky = |u: f32, v: f32| -> (f32, f32, f32) {
        let vt = (v / horizon).clamp(0.0, 1.0);
        let mut r = lerp(52.0, 166.0, vt.powf(1.2));
        let mut g = lerp(86.0, 196.0, vt.powf(1.1));
        let mut b = lerp(146.0, 232.0, vt);
        let sun = (-(u - 0.67).powi(2) * 14.0 - (v - 0.44).powi(2) * 26.0).exp();
        r = lerp(r, 255.0, sun * 0.78);
        g = lerp(g, 212.0, sun * 0.66);
        b = lerp(b, 178.0, sun * 0.46);
        let ray = (-(u * 0.85 + v * 0.55 - 0.58).powi(2) * 90.0).exp() * (1.0 - vt * 0.65);
        r += ray * 26.0;
        g += ray * 30.0;
        b += ray * 38.0;
        (r, g, b)
    };
    let sample_scene = |u: f32, v: f32| -> (f32, f32, f32) {
        let (mut r, mut g, mut b) = sample_sky(u, v);
        let rh = ridge_h(u);
        if v >= rh {
            let depth = ((v - rh) / (horizon - rh).max(0.02)).clamp(0.0, 1.0);
            let slope = (ridge_h((u + 0.004).min(1.0)) - rh) * 220.0;
            let sunlit = if slope > 0.0 { slope.min(1.0) } else { 0.0 };
            let snow = if depth < 0.36 + 0.14 * (u * 53.0).sin().abs() {
                (1.0 - depth * 1.8).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mr = lerp(42.0, 118.0, sunlit) + snow * lerp(108.0, 142.0, sunlit);
            let mg = lerp(56.0, 126.0, sunlit) + snow * lerp(118.0, 134.0, sunlit);
            let mb = lerp(84.0, 152.0, sunlit) + snow * lerp(128.0, 116.0, sunlit);
            let tree_line =
                horizon - 0.036 - 0.012 * (u * 67.0).sin().abs() - 0.006 * (u * 131.0).cos().abs();
            if v >= tree_line {
                r = lerp(18.0, 32.0, (u * 29.0).sin().abs());
                g = lerp(34.0, 52.0, (u * 41.0).sin().abs());
                b = lerp(56.0, 74.0, (u * 17.0).sin().abs());
            } else {
                r = lerp(r * 0.25 + mr * 0.75, mr, depth.clamp(0.15, 1.0));
                g = lerp(g * 0.25 + mg * 0.75, mg, depth.clamp(0.15, 1.0));
                b = lerp(b * 0.25 + mb * 0.75, mb, depth.clamp(0.15, 1.0));
            }
        }
        (
            r.clamp(0.0, 255.0),
            g.clamp(0.0, 255.0),
            b.clamp(0.0, 255.0),
        )
    };
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let v = y as f32 / fh;
        for x in 0..w {
            let u = x as f32 / fw;
            let (r, g, b) = if v <= horizon {
                sample_scene(u, v)
            } else {
                let wt = ((v - horizon) / (1.0 - horizon)).clamp(0.0, 1.0);
                let ripple = (v * 210.0 + u * 22.0).sin() * 0.0028 * (0.4 + wt);
                let rv = (horizon - (v - horizon) * 0.88).clamp(0.0, horizon);
                let (rr, rg, rb) = sample_scene((u + ripple).clamp(0.0, 1.0), rv);
                let shimmer = (v * 340.0 + (u * 31.0).sin() * 2.0).sin() * 5.0 * (1.0 - wt * 0.5);
                (
                    (lerp(rr * 0.78, 28.0, wt * 0.42) + shimmer).clamp(0.0, 255.0),
                    (lerp(rg * 0.84, 58.0, wt * 0.36) + shimmer).clamp(0.0, 255.0),
                    (lerp(rb * 0.94, 114.0, wt * 0.30) + shimmer * 1.1).clamp(0.0, 255.0),
                )
            };
            let dither = (((x * 73 + y * 151) & 7) as f32 / 7.0 - 0.5) * 1.2;
            let i = (y * w + x) * 4;
            rgba[i] = (r + dither).round().clamp(0.0, 255.0) as u8;
            rgba[i + 1] = (g + dither).round().clamp(0.0, 255.0) as u8;
            rgba[i + 2] = (b + dither).round().clamp(0.0, 255.0) as u8;
            rgba[i + 3] = 255;
        }
    }
    canvas.blit_image_cover(Rect::new(0, 0, w as u32, h as u32), w, h, &rgba);
}

fn draw_file_manager_window(painter: &mut Painter<'_>, bounds: Rect, env: &Environment) {
    let win = GlassWindow::new("Home").icon(IconName::Home);
    win.paint(painter, bounds, NodeInteraction::default(), env);

    // Nav & search toolbar below titlebar.
    let tb_y = bounds.y + 44;
    let tb_h = 34u32;
    let nav_x = bounds.x + 14;
    for (i, ic) in [IconName::ChevronLeft, IconName::ChevronRight]
        .into_iter()
        .enumerate()
    {
        let r = Rect::new(nav_x + i as i32 * 34, tb_y + 2, 30, 30);
        painter.draw_material_role(r, 15.0, MaterialRole::Translucent, ElevationToken::NONE);
        painter.draw_icon(
            Rect::new(r.x + 7, r.y + 7, 16, 16),
            ic,
            IconVariant::Outline,
            NeutralPalette::WHITE,
        );
    }
    let search_x = if bounds.width < 520 {
        bounds.x + 88
    } else {
        bounds.x + 150
    };
    let search_w = (bounds.right() - 134 - search_x).max(60) as u32;
    let search_r = Rect::new(search_x, tb_y + 2, search_w, tb_h - 4);
    painter.draw_material_role(
        search_r,
        15.0,
        MaterialRole::Translucent,
        ElevationToken::NONE,
    );
    painter.draw_icon(
        Rect::new(search_r.x + 10, search_r.y + 7, 16, 16),
        IconName::Search,
        IconVariant::Outline,
        NeutralPalette::WHITE.with_alpha(215),
    );
    painter.draw_text_vcentered(
        Rect::new(
            search_r.x + 32,
            search_r.y,
            search_r.width.saturating_sub(42),
            search_r.height,
        ),
        "Search...",
        NeutralPalette::WHITE.with_alpha(210),
        FontFace::Sans,
        12.5,
    );
    for (idx, ic) in [
        IconName::GridView,
        IconName::ListView,
        IconName::MoreHorizontal,
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::new(bounds.right() - 122 + idx as i32 * 36, tb_y + 2, 30, 30);
        painter.draw_material_role(r, 15.0, MaterialRole::Translucent, ElevationToken::NONE);
        painter.draw_icon(
            Rect::new(r.x + 7, r.y + 7, 16, 16),
            ic,
            IconVariant::Outline,
            NeutralPalette::WHITE,
        );
    }

    // Translucent Sidebar + main folder grid.
    let content_y = tb_y + tb_h as i32 + 12;
    let footer_h = 34u32;
    let content_h = (bounds.bottom() - content_y - footer_h as i32).max(100) as u32;
    let sidebar_w = if bounds.width >= 600 { 142u32 } else { 112u32 };
    let sb_rect = Rect::new(bounds.x + 10, content_y, sidebar_w, content_h);
    painter.draw_material_role(sb_rect, 14.0, MaterialRole::Sidebar, ElevationToken::NONE);

    let places = [
        (IconName::Home, "Home", true),
        (IconName::Desktop, "Desktop", false),
        (IconName::File, "Documents", false),
        (IconName::Download, "Downloads", false),
        (IconName::Music, "Music", false),
        (IconName::ImageFile, "Pictures", false),
        (IconName::Video, "Videos", false),
        (IconName::Trash, "Trash", false),
    ];
    for (i, (ic, name, active)) in places.into_iter().enumerate() {
        let ry = sb_rect.y + 6 + i as i32 * 24;
        if ry + 22 > sb_rect.bottom() - 40 {
            break;
        }
        let rr = Rect::new(sb_rect.x + 6, ry, sb_rect.width.saturating_sub(12), 23);
        if active {
            painter.fill_rounded_rect(
                rr,
                8.0,
                painter
                    .theme()
                    .resolved()
                    .colors
                    .accent
                    .primary
                    .with_alpha(150),
                Some(HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(140)),
            );
        }
        painter.draw_icon(
            Rect::new(rr.x + 8, rr.y + 4, 15, 15),
            ic,
            IconVariant::Outline,
            NeutralPalette::WHITE,
        );
        painter.draw_text_vcentered(
            Rect::new(rr.x + 29, rr.y, rr.width.saturating_sub(33), rr.height),
            name,
            NeutralPalette::WHITE,
            if active {
                FontFace::SansBold
            } else {
                FontFace::Sans
            },
            11.5,
        );
    }
    if sb_rect.height >= 245 {
        let dev_y = sb_rect.bottom() - 42;
        painter.draw_text(
            sb_rect.x + 12,
            dev_y,
            "Devices",
            NeutralPalette::WHITE.with_alpha(190),
            FontFace::SansBold,
            10.5,
            None,
        );
        painter.draw_icon(
            Rect::new(sb_rect.x + 14, dev_y + 18, 16, 16),
            IconName::Disk,
            IconVariant::Outline,
            NeutralPalette::WHITE,
        );
        painter.draw_text_vcentered(
            Rect::new(
                sb_rect.x + 36,
                dev_y + 14,
                sb_rect.width.saturating_sub(42),
                22,
            ),
            "Local Disk",
            NeutralPalette::WHITE,
            FontFace::Sans,
            11.5,
        );
    }

    // Folder grid.
    let grid_x = sb_rect.right() + 18;
    let grid_w = (bounds.right() - grid_x - 16).max(160) as u32;
    let cols = if grid_w >= 460 { 4usize } else { 2usize };
    let cell_w = grid_w / cols as u32;
    let cell_h = 110u32;
    let folders = [
        (IconName::Desktop, "Desktop"),
        (IconName::File, "Documents"),
        (IconName::Download, "Downloads"),
        (IconName::Music, "Music"),
        (IconName::ImageFile, "Pictures"),
        (IconName::Video, "Videos"),
        (IconName::Users, "Public"),
        (IconName::GridView, "Templates"),
    ];
    for (i, (ic, name)) in folders.into_iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let cx = grid_x + (col as u32 * cell_w) as i32;
        let cy = content_y + 18 + (row as u32 * cell_h) as i32;
        if cy + 88 > bounds.bottom() - footer_h as i32 {
            break;
        }
        let fr = Rect::new(cx + (cell_w as i32 - 64) / 2, cy, 64, 56);
        draw_luminous_folder(painter, fr, ic);
        painter.draw_text_centered(
            Rect::new(cx + 2, fr.bottom() + 6, cell_w.saturating_sub(4), 18),
            name,
            NeutralPalette::WHITE,
            FontFace::Sans,
            12.0,
        );
    }

    // Bottom status area.
    let fy = bounds.bottom() - footer_h as i32;
    painter.fill_rect(
        Rect::new(
            sb_rect.right() + 12,
            fy,
            (bounds.right() - sb_rect.right() - 24).max(10) as u32,
            1,
        ),
        HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(52),
    );
    painter.draw_text_vcentered(
        Rect::new(sb_rect.right() + 18, fy + 4, 100, footer_h - 8),
        "8 items",
        NeutralPalette::WHITE.with_alpha(225),
        FontFace::Sans,
        11.5,
    );
    let sl_x = bounds.right() - 126;
    let sl_y = fy + 15;
    painter.fill_rounded_rect(
        Rect::new(sl_x, sl_y, 76, 4),
        2.0,
        NeutralPalette::WHITE.with_alpha(96),
        None,
    );
    painter.fill_rounded_rect(
        Rect::new(sl_x + 28, sl_y - 5, 14, 14),
        7.0,
        NeutralPalette::WHITE,
        None,
    );
    painter.draw_icon(
        Rect::new(bounds.right() - 36, fy + 9, 16, 16),
        IconName::GridView,
        IconVariant::Outline,
        NeutralPalette::WHITE,
    );
}

fn draw_desktop_dock(
    painter: &mut Painter<'_>,
    vp: Size,
    pos: DockPosition,
    env: &Environment,
) -> Rect {
    let icons = [
        ("Files", AppIconId::Files, true),
        ("Browser", AppIconId::Browser, false),
        ("Terminal", AppIconId::Terminal, true),
        ("Code", AppIconId::CodeEditor, false),
        ("Photos", AppIconId::Photos, false),
        ("Editor", AppIconId::TextEditor, false),
        ("Settings", AppIconId::Settings, false),
    ];
    let (slot, gap, pad, div_extra) = if vp.width < 480 {
        (34u32, 6u32, 10u32, 10u32)
    } else {
        (48u32, 8u32, 12u32, 12u32)
    };
    let total_items = icons.len() + 1; // + Apps launcher
    let span = total_items as u32 * slot + (total_items as u32 - 1) * gap + div_extra + pad * 2;
    let thick = slot + pad * 2;
    let dock_rect = match pos {
        DockPosition::Bottom => {
            let w = span.min(vp.width.saturating_sub(16));
            Rect::new(
                (vp.width as i32 - w as i32) / 2,
                vp.height as i32 - thick as i32 - 14,
                w,
                thick,
            )
        }
        DockPosition::Left => {
            let h = span.min(vp.height.saturating_sub(56));
            Rect::new(14, 30 + (vp.height as i32 - 30 - h as i32) / 2, thick, h)
        }
        DockPosition::Right => {
            let h = span.min(vp.height.saturating_sub(56));
            Rect::new(
                vp.width as i32 - thick as i32 - 14,
                30 + (vp.height as i32 - 30 - h as i32) / 2,
                thick,
                h,
            )
        }
    };
    let dock_surface = GlassDock::new(pos);
    dock_surface.paint(painter, dock_rect, NodeInteraction::default(), env);

    // Draw upright original DLDesign icons across Bottom, Left, and Right (0 deg rotation).
    let mut cursor = match pos {
        DockPosition::Bottom => dock_rect.x + pad as i32,
        DockPosition::Left | DockPosition::Right => dock_rect.y + pad as i32,
    };
    for (idx, (label, id, running)) in icons.into_iter().enumerate() {
        let ir = match pos {
            DockPosition::Bottom => Rect::new(cursor, dock_rect.y + pad as i32, slot, slot),
            DockPosition::Left | DockPosition::Right => {
                Rect::new(dock_rect.x + pad as i32, cursor, slot, slot)
            }
        };
        if ir.right() <= dock_rect.right() - 2 && ir.bottom() <= dock_rect.bottom() - 2 {
            let item =
                GlassDockItem::new(label, id, running, CommandId::new(format!("dock.{idx}")));
            item.paint(painter, ir, NodeInteraction::default(), env);
        }
        cursor += (slot + gap) as i32;
    }
    // Hairline separator.
    match pos {
        DockPosition::Bottom => {
            painter.fill_rect(
                Rect::new(
                    cursor + 1,
                    dock_rect.y + 14,
                    1,
                    dock_rect.height.saturating_sub(28),
                ),
                HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(96),
            );
            let lr = Rect::new(
                cursor + div_extra as i32,
                dock_rect.y + pad as i32,
                slot,
                slot,
            );
            if lr.right() <= dock_rect.right() {
                GlassDockItem::new("Apps", AppIconId::AppLauncher, false, "shell.open_launcher")
                    .paint(painter, lr, NodeInteraction::default(), env);
            }
        }
        DockPosition::Left | DockPosition::Right => {
            painter.fill_rect(
                Rect::new(
                    dock_rect.x + 14,
                    cursor + 1,
                    dock_rect.width.saturating_sub(28),
                    1,
                ),
                HlgOpticalTokens::CRYSTAL_EDGE_WHITE.with_alpha(96),
            );
            let lr = Rect::new(
                dock_rect.x + pad as i32,
                cursor + div_extra as i32,
                slot,
                slot,
            );
            if lr.bottom() <= dock_rect.bottom() {
                GlassDockItem::new("Apps", AppIconId::AppLauncher, false, "shell.open_launcher")
                    .paint(painter, lr, NodeInteraction::default(), env);
            }
        }
    }
    let _ = RadiusScale::DEFAULT.dock;
    dock_rect
}

fn draw_workspace_pill(painter: &mut Painter<'_>, x: i32, y: i32, env: &Environment) {
    let r = Rect::new(x, y, 166, 36);
    painter.draw_material_role(r, 18.0, MaterialRole::Floating, ElevationToken::MEDIUM);
    painter.fill_rounded_rect(
        Rect::new(r.x + 12, r.y + 13, 10, 10),
        5.0,
        NeutralPalette::WHITE,
        None,
    );
    for i in 1..=4 {
        let px = r.x + 34 + (i - 1) * 30;
        let pr = Rect::new(px, r.y + 6, 24, 24);
        if i == 1 {
            painter.fill_rounded_rect(
                pr,
                12.0,
                painter
                    .theme()
                    .resolved()
                    .colors
                    .accent
                    .primary
                    .with_alpha(200),
                None,
            );
        }
        painter.draw_text_centered(
            pr,
            &i.to_string(),
            NeutralPalette::WHITE,
            if i == 1 {
                FontFace::SansBold
            } else {
                FontFace::Sans
            },
            12.0,
        );
    }
    let _ = env;
}

fn render_desktop(vp: Size, dock_pos: DockPosition, blur_pct: u8, opacity_pct: u8) -> Canvas {
    let touch_first = vp.width < 520;
    let env = hlg_env(blur_pct, opacity_pct, dock_pos, touch_first);
    let theme = make_theme(&env);
    let mut canvas = Canvas::new(vp.width as usize, vp.height as usize, PixelFormat::Argb8888);
    // Original Alpine Lake wallpaper (matches daylight blue/snow reflection mood of prototype).
    draw_alpine_reflection_wallpaper(&mut canvas);
    let mut painter = Painter::new(&mut canvas, &theme, None, None);

    // 1. Top System Bar.
    let bar_h = if touch_first { 34 } else { 30 };
    let bar = SystemBar::new("DLDesktop", "Mon, Dec 29  16:24");
    bar.paint(
        &mut painter,
        Rect::new(0, 0, vp.width, bar_h),
        NodeInteraction::default(),
        &env,
    );

    // 2. Left Desktop Icons (shifted cleanly if Dock is Left).
    if vp.width >= 900 {
        let left_x = if dock_pos == DockPosition::Left {
            102
        } else {
            18
        };
        let desktop_entries = [
            ("This PC", AppIconId::DisplayManager),
            ("Home", AppIconId::Files),
            ("Recycle Bin", AppIconId::DiskUtility),
            ("Browser", AppIconId::Browser),
            ("Music", AppIconId::MusicPlayer),
            ("Videos", AppIconId::VideoPlayer),
            ("Settings", AppIconId::Settings),
        ];
        for (i, (label, id)) in desktop_entries.into_iter().enumerate() {
            let y = bar_h as i32 + 18 + i as i32 * 82;
            if y + 74 > vp.height as i32 - 64 {
                break;
            }
            DesktopIcon::new(label, id, CommandId::new(format!("desktop.{i}"))).paint(
                &mut painter,
                Rect::new(left_x, y, 76, 72),
                NodeInteraction::default(),
                &env,
            );
        }
    }

    // 3. Translucent Floating File Manager Window.
    let right_dock_pad = if dock_pos == DockPosition::Right {
        92
    } else {
        0
    };
    let left_offset = if vp.width >= 900 {
        if dock_pos == DockPosition::Left {
            196
        } else {
            148
        }
    } else {
        14
    };
    let fm_rect = if vp.width >= 900 {
        Rect::new(
            left_offset,
            82,
            (vp.width as i32 - left_offset - 360 - right_dock_pad).max(460) as u32,
            396,
        )
    } else {
        Rect::new(14, bar_h as i32 + 16, vp.width.saturating_sub(28), 332)
    };
    draw_file_manager_window(&mut painter, fm_rect, &env);

    // 4. Right Floating Control Center.
    let cc = ControlCenter::default();
    let cc_rect = if vp.width >= 900 {
        Rect::new(vp.width as i32 - 328 - right_dock_pad, 74, 296, 354)
    } else {
        Rect::new(14, fm_rect.bottom() + 12, vp.width.saturating_sub(28), 354)
    };
    cc.paint(&mut painter, cc_rect, NodeInteraction::default(), &env);

    // 5. Floating Notification Toast (bottom-right).
    if vp.width >= 900 {
        let notif = GlassNotification::new(
            1,
            "Welcome to DLDesktop!",
            "Enjoy your new desktop experience.",
        );
        notif.paint(
            &mut painter,
            Rect::new(vp.width as i32 - 328 - right_dock_pad, 526, 296, 74),
            NodeInteraction::default(),
            &env,
        );
    }

    // 6. Bottom-Left Workspace Switcher Pill (`●  1  2  3  4`).
    if vp.width >= 900 {
        let ws_x = if dock_pos == DockPosition::Left {
            104
        } else {
            24
        };
        draw_workspace_pill(&mut painter, ws_x, vp.height as i32 - 58, &env);
    }

    // 7. Single Configurable Dock (`Bottom` / `Left` / `Right`).
    let _ = draw_desktop_dock(&mut painter, vp, dock_pos, &env);
    let _ = (StatusPalette::SUCCESS, NodeId::from_raw(1));
    canvas
}

fn render_material_matrix() -> Canvas {
    let vp = Size::new(1280, 520);
    let mut canvas = Canvas::new(vp.width as usize, vp.height as usize, PixelFormat::Argb8888);
    draw_alpine_reflection_wallpaper(&mut canvas);
    let cases = [
        (0u8, 0u8, "0% Blur", "0% Opacity"),
        (30, 0, "30% Blur", "0% Opacity"),
        (30, 20, "30% Blur", "20% Opacity"),
        (100, 45, "100% Blur", "45% Opacity"),
        (100, 100, "100% Blur", "100% Opacity"),
    ];
    let pw = 228u32;
    let gap = 22i32;
    let start_x = 26i32;
    for (i, (blur, op, l1, l2)) in cases.into_iter().enumerate() {
        let env = hlg_env(blur, op, DockPosition::Bottom, false);
        let theme = make_theme(&env);
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        let r = Rect::new(start_x + i as i32 * (pw as i32 + gap), 96, pw, 316);
        painter.draw_material_role(r, 22.0, MaterialRole::Floating, ElevationToken::HIGH);
        let ink = if op >= 75 {
            NeutralPalette::INK_900
        } else {
            NeutralPalette::WHITE
        };
        painter.draw_text_centered(
            Rect::new(r.x + 8, r.y + 116, r.width - 16, 26),
            l1,
            ink,
            FontFace::SansBold,
            16.0,
        );
        painter.draw_text_centered(
            Rect::new(r.x + 8, r.y + 148, r.width - 16, 24),
            l2,
            ink,
            FontFace::Sans,
            14.0,
        );
        if blur == 30 && op == 20 {
            painter.draw_text_centered(
                Rect::new(r.x + 8, r.y + 190, r.width - 16, 22),
                "HLG Default",
                ink,
                FontFace::SansBold,
                12.5,
            );
        }
    }
    canvas
}

fn render_button_showcase(logical: Size, scale_120: u32, mode: ThemeMode, title: &str) -> Canvas {
    let pw = dl_core::scale_120_to_phys_u32(logical.width, scale_120);
    let ph = dl_core::scale_120_to_phys_u32(logical.height, scale_120);
    let mut canvas = Canvas::new(pw as usize, ph as usize, PixelFormat::Argb8888);
    draw_alpine_reflection_wallpaper(&mut canvas);
    if mode == ThemeMode::Dark {
        // Subtle dusk veil over alpine wallpaper so Dark HLG buttons stand out naturally.
        canvas.fill_rect(Rect::new(0, 0, pw, ph), ColorRgba::rgba(10, 14, 26, 158));
    }

    let mut caps = PlatformCapabilities::minimal();
    caps.graphics.hardware_acceleration = true;
    caps.graphics.blur_supported = true;
    let env = Environment {
        theme_mode: mode,
        material_policy: MaterialPolicy::resolve(caps, false, false),
        scale: (scale_120 / 120).max(1) as i32,
        scale_120,
        text_base_px: 13.0,
        touch_first: false,
        glass_blur_pct: 30,
        glass_opacity_pct: 20,
        ..Environment::default()
    };
    let sys = DesignSystem {
        appearance: if mode == ThemeMode::Dark {
            AppearancePreference::Dark
        } else {
            AppearancePreference::Light
        },
        system_mode: mode,
        density: DensityMode::PointerFirst,
        glass_blur_pct: 45,
        glass_opacity_pct: if mode == ThemeMode::Dark { 68 } else { 62 },
        blur_enabled: true,
        hardware_accelerated: true,
        ..DesignSystem::default()
    };
    let theme = KitTheme::from_system(sys).with_scale_120(scale_120);
    let mut painter = Painter::new(&mut canvas, &theme, None, None);
    let colors = theme.resolved().colors;

    let pad = 28i32;
    let card_w = (logical.width as i32 - pad * 2).max(960) as u32;
    let card_h = (logical.height as i32 - pad * 2).max(600) as u32;
    let panel = Rect::new(pad, pad, card_w, card_h);
    painter.draw_material_role(panel, 20.0, MaterialRole::Panel, ElevationToken::HIGH);
    let on = NodeInteraction {
        enabled: true,
        ..NodeInteraction::default()
    };

    painter.draw_text(
        panel.x + 28,
        panel.y + 22,
        title,
        colors.text.primary,
        FontFace::SansBold,
        22.0,
        Some(card_w.saturating_sub(56)),
    );
    painter.draw_text(
        panel.x + 28,
        panel.y + 52,
        "Shared DLKit optical-glass button system · Blur 30% / Opacity 20% · Zero layout shift on press & load",
        colors.text.secondary,
        FontFace::Sans,
        13.0,
        Some(card_w.saturating_sub(56)),
    );

    // Section 1: 5 Variants x 7 Interaction States matrix
    let variants = [
        ("Primary", ButtonVariant::Primary, "Apply", IconName::Check),
        ("Secondary", ButtonVariant::Secondary, "Copy", IconName::Copy),
        ("Tertiary", ButtonVariant::Tertiary, "Details", IconName::Information),
        ("Ghost", ButtonVariant::Ghost, "Cancel", IconName::Cross),
        ("Destructive", ButtonVariant::Destructive, "Delete", IconName::Trash),
    ];
    let states = [
        ("Resting", on, false, false),
        (
            "Hover",
            NodeInteraction {
                hovered: true,
                ..on
            },
            false,
            false,
        ),
        (
            "Pressed",
            NodeInteraction {
                pressed: true,
                ..on
            },
            false,
            false,
        ),
        (
            "Focused",
            NodeInteraction {
                focused: true,
                ..on
            },
            false,
            false,
        ),
        ("Selected", on, true, false),
        (
            "Disabled",
            NodeInteraction {
                enabled: false,
                ..on
            },
            false,
            false,
        ),
        ("Loading", on, false, true),
    ];

    let label_col_w = 112i32;
    let grid_x = panel.x + 28 + label_col_w;
    let avail_grid_w = (panel.right() - 28 - grid_x).max(700);
    let col_step = avail_grid_w / states.len() as i32;
    let btn_w = (col_step - 14).clamp(112, 168) as u32;
    let row_y0 = panel.y + 114;
    let row_step = 52i32;

    for (ci, (st_lbl, _, _, _)) in states.iter().enumerate() {
        painter.draw_text_centered(
            Rect::new(grid_x + ci as i32 * col_step, panel.y + 84, btn_w, 22),
            st_lbl,
            colors.text.tertiary,
            FontFace::SansBold,
            11.5,
        );
    }

    for (ri, (vname, var, blabel, icon)) in variants.into_iter().enumerate() {
        let ry = row_y0 + ri as i32 * row_step;
        painter.draw_text_vcentered(
            Rect::new(panel.x + 28, ry, label_col_w as u32 - 8, 36),
            vname,
            colors.text.secondary,
            FontFace::SansBold,
            12.5,
        );
        for (ci, (_, st, selected, loading)) in states.iter().enumerate() {
            let btn = ButtonComponent::new(blabel)
                .variant(var)
                .icon(icon)
                .selected(*selected)
                .loading(*loading);
            btn.paint(
                &mut painter,
                Rect::new(grid_x + ci as i32 * col_step, ry, btn_w, 36),
                *st,
                &env,
            );
        }
    }

    // Section 2: Size Tiers (Compact / Default / Large / Touch)
    let sz_y = row_y0 + variants.len() as i32 * row_step + 26;
    painter.draw_text(
        panel.x + 28,
        sz_y,
        "Size Tiers",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    let mut sx = panel.x + 28;
    let sz_cases = [
        ("Compact · 28px", ButtonSize::Compact, 28u32, 136u32),
        ("Default · 36px", ButtonSize::Default, 36, 152),
        ("Large · 46px", ButtonSize::Large, 46, 168),
        ("Touch · 44px", ButtonSize::Touch, 44, 168),
    ];
    for (lbl, sz, h, w) in sz_cases {
        let y_off = (46 - h) as i32 / 2;
        let btn = ButtonComponent::primary(lbl)
            .icon(IconName::Check)
            .size(sz);
        btn.paint(
            &mut painter,
            Rect::new(sx, sz_y + 30 + y_off, w, h),
            on,
            &env,
        );
        sx += w as i32 + 18;
    }

    // Section 3: Composite Action Controls (Icon Buttons, Split, Toggle, FAB, Segmented)
    let comp_y = sz_y + 98;
    painter.draw_text(
        panel.x + 28,
        comp_y,
        "Icon Buttons · Split · Toggle · FAB · Segmented Control",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    let mut cx = panel.x + 28;
    let cy = comp_y + 34;

    let icon_cases = [
        (ButtonVariant::Secondary, IconName::Search, false, false, false, on),
        (ButtonVariant::Primary, IconName::Plus, true, false, false, on),
        (ButtonVariant::Ghost, IconName::Refresh, false, false, false, NodeInteraction { hovered: true, ..on }),
        (ButtonVariant::Destructive, IconName::Trash, false, false, false, NodeInteraction { focused: true, ..on }),
        (ButtonVariant::Secondary, IconName::Settings, true, true, false, on),
        (ButtonVariant::Secondary, IconName::Download, false, false, true, on),
    ];
    for (var, ic, circ, sel, load, st) in icon_cases {
        let ib = GlassIconButton::new(ic, ic.label(), "showcase.icon")
            .variant(var)
            .circular(circ)
            .selected(sel)
            .loading(load);
        ib.paint(&mut painter, Rect::new(cx, cy + 4, 38, 38), st, &env);
        cx += 50;
    }

    cx += 18;
    let sp1 = SplitButtonComponent {
        label: "Export".into(),
        variant: ButtonVariant::Primary,
        primary_command: None,
        dropdown_command: None,
        dropdown_open: false,
    };
    sp1.paint(&mut painter, Rect::new(cx, cy + 5, 134, 36), on, &env);
    cx += 150;
    let sp2 = SplitButtonComponent {
        label: "More".into(),
        variant: ButtonVariant::Secondary,
        primary_command: None,
        dropdown_command: None,
        dropdown_open: true,
    };
    sp2.paint(
        &mut painter,
        Rect::new(cx, cy + 5, 124, 36),
        NodeInteraction {
            focused: true,
            ..on
        },
        &env,
    );
    cx += 140;

    let tg_off = ToggleButtonComponent::new("Pin", false).icon(IconName::Check);
    tg_off.paint(&mut painter, Rect::new(cx, cy + 5, 86, 36), on, &env);
    cx += 98;
    let tg_on = ToggleButtonComponent::new("Pinned", true).icon(IconName::Check);
    tg_on.paint(&mut painter, Rect::new(cx, cy + 5, 102, 36), on, &env);
    cx += 118;

    let fab_ic = FabComponent::new(IconName::Plus);
    fab_ic.paint(&mut painter, Rect::new(cx, cy - 2, 50, 50), on, &env);
    cx += 66;
    let fab_ext = FabComponent::extended(IconName::Plus, "New");
    fab_ext.paint(&mut painter, Rect::new(cx, cy, 114, 46), on, &env);

    // Segmented controls directly below composite row
    let seg_y = cy + 68;
    let seg1 = SegmentedControlComponent::new(
        vec!["Light".into(), "Dark".into(), "Adaptive".into()],
        0,
    );
    seg1.paint(&mut painter, Rect::new(panel.x + 28, seg_y, 336, 38), on, &env);
    let seg2 = SegmentedControlComponent::new(
        vec!["Compact".into(), "Default".into(), "Spacious".into()],
        1,
    );
    seg2.paint(
        &mut painter,
        Rect::new(panel.x + 388, seg_y, 336, 38),
        NodeInteraction {
            focused: true,
            ..on
        },
        &env,
    );

    canvas
}

fn render_components_showcase(logical: Size, scale_120: u32, mode: ThemeMode, title: &str) -> Canvas {
    let pw = dl_core::scale_120_to_phys_u32(logical.width, scale_120);
    let ph = dl_core::scale_120_to_phys_u32(logical.height, scale_120);
    let mut canvas = Canvas::new(pw as usize, ph as usize, PixelFormat::Argb8888);
    draw_alpine_reflection_wallpaper(&mut canvas);
    if mode == ThemeMode::Dark {
        canvas.fill_rect(Rect::new(0, 0, pw, ph), ColorRgba::rgba(10, 14, 26, 158));
    }

    let mut caps = PlatformCapabilities::minimal();
    caps.graphics.hardware_acceleration = true;
    caps.graphics.blur_supported = true;
    let env = Environment {
        theme_mode: mode,
        material_policy: MaterialPolicy::resolve(caps, false, false),
        scale: (scale_120 / 120).max(1) as i32,
        scale_120,
        text_base_px: 13.0,
        touch_first: false,
        glass_blur_pct: 30,
        glass_opacity_pct: 20,
        ..Environment::default()
    };
    let sys = DesignSystem {
        appearance: if mode == ThemeMode::Dark {
            AppearancePreference::Dark
        } else {
            AppearancePreference::Light
        },
        system_mode: mode,
        density: DensityMode::PointerFirst,
        glass_blur_pct: 45,
        glass_opacity_pct: if mode == ThemeMode::Dark { 68 } else { 62 },
        blur_enabled: true,
        hardware_accelerated: true,
        ..DesignSystem::default()
    };
    let theme = KitTheme::from_system(sys).with_scale_120(scale_120);
    let mut painter = Painter::new(&mut canvas, &theme, None, None);
    let colors = theme.resolved().colors;
    let on = NodeInteraction {
        enabled: true,
        ..NodeInteraction::default()
    };
    let focused = NodeInteraction {
        focused: true,
        ..on
    };
    let disabled = NodeInteraction {
        enabled: false,
        ..on
    };

    let pad = 28i32;
    let card_w = (logical.width as i32 - pad * 2).max(1200) as u32;
    let card_h = (logical.height as i32 - pad * 2).max(800) as u32;
    let panel = Rect::new(pad, pad, card_w, card_h);
    painter.draw_material_role(panel, 20.0, MaterialRole::Panel, ElevationToken::HIGH);

    painter.draw_text(
        panel.x + 28,
        panel.y + 22,
        title,
        colors.text.primary,
        FontFace::SansBold,
        22.0,
        Some(card_w.saturating_sub(56)),
    );
    painter.draw_text(
        panel.x + 28,
        panel.y + 52,
        "Core HLG inputs, selection controls, progress indicators, status pills, key-value rows, selectable cards, and forms",
        colors.text.secondary,
        FontFace::Sans,
        13.0,
        Some(card_w.saturating_sub(56)),
    );

    let col_gap = 36i32;
    let col_w = ((card_w as i32 - 56 - col_gap) / 2) as u32;
    let lx = panel.x + 28;
    let rx = lx + col_w as i32 + col_gap;
    let top_y = panel.y + 92;

    // ── Left Column: Core Controls & Inputs ──
    let mut ly = top_y;
    painter.draw_text(
        lx,
        ly,
        "Text Fields & Select",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ly += 28;

    let mut tf_name = TextFieldComponent::new("Display profile name");
    tf_name.set_text("Studio 4K Reference");
    tf_name.paint(&mut painter, Rect::new(lx, ly, col_w, 38), on, &env);
    ly += 48;

    let mut tf_search = TextFieldComponent::search("Search settings...");
    tf_search.set_text("appearance");
    tf_search.paint(&mut painter, Rect::new(lx, ly, col_w, 38), focused, &env);
    ly += 48;

    let mut sel = SelectComponent::new(
        "Color profile",
        vec!["Display P3".into(), "sRGB IEC61966".into(), "Rec. 2020".into()],
        0,
    );
    sel.paint(&mut painter, Rect::new(lx, ly, col_w, 38), on, &env);
    ly += 58;

    painter.draw_text(
        lx,
        ly,
        "Switches, Checkboxes & Radio",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ly += 28;

    let sw1 = SwitchComponent::new("Adaptive Retina Scaling", true);
    sw1.paint(&mut painter, Rect::new(lx, ly, col_w, 34), on, &env);
    ly += 40;
    let sw2 = SwitchComponent::new("Reduce Transparency", false);
    sw2.paint(&mut painter, Rect::new(lx, ly, col_w, 34), focused, &env);
    ly += 40;
    let sw3 = SwitchComponent::new("Hardware HDR (unavailable)", false);
    sw3.paint(&mut painter, Rect::new(lx, ly, col_w, 34), disabled, &env);
    ly += 46;

    let chk_w = (col_w - 24) / 3;
    CheckboxComponent::new("Checked", CheckState::Checked).paint(
        &mut painter,
        Rect::new(lx, ly, chk_w, 32),
        on,
        &env,
    );
    CheckboxComponent::new("Mixed", CheckState::Indeterminate).paint(
        &mut painter,
        Rect::new(lx + chk_w as i32 + 12, ly, chk_w, 32),
        focused,
        &env,
    );
    CheckboxComponent::new("Off", CheckState::Unchecked).paint(
        &mut painter,
        Rect::new(lx + (chk_w as i32 + 12) * 2, ly, chk_w, 32),
        on,
        &env,
    );
    ly += 44;

    RadioGroupComponent::new(
        vec![
            "Left window controls (Default)".into(),
            "Right window controls".into(),
            "Match active compositor theme".into(),
        ],
        0,
    )
    .paint(&mut painter, Rect::new(lx, ly, col_w, 102), on, &env);
    ly += 116;

    painter.draw_text(
        lx,
        ly,
        "Sliders & Progress Bars",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ly += 28;
    SliderComponent::new("Glass Blur", 0.30).paint(
        &mut painter,
        Rect::new(lx, ly, col_w, 42),
        on,
        &env,
    );
    ly += 48;
    SliderComponent::new("Glass Opacity", 0.72).paint(
        &mut painter,
        Rect::new(lx, ly, col_w, 42),
        focused,
        &env,
    );
    ly += 54;
    ProgressBarComponent::new("System Index", 0.72).paint(
        &mut painter,
        Rect::new(lx, ly, col_w, 28),
        on,
        &env,
    );
    ly += 38;
    ProgressBarComponent::new("Shader Cache", 0.38).paint(
        &mut painter,
        Rect::new(lx, ly, col_w, 28),
        on,
        &env,
    );

    // ── Right Column: Status, Rings, Key-Value, Selectable Cards & Forms ──
    let mut ry = top_y;
    painter.draw_text(
        rx,
        ry,
        "Status Indicators & Progress Rings",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ry += 28;
    let tones = [
        (StatusTone::Success, "Online", 104u32),
        (StatusTone::Warning, "Degraded", 122),
        (StatusTone::Error, "Offline", 104),
        (StatusTone::Info, "Syncing", 110),
        (StatusTone::Offline, "Idle", 88),
    ];
    let mut tx = rx;
    for (tone, lbl, w) in tones {
        StatusIndicatorComponent::new(tone, lbl).paint(
            &mut painter,
            Rect::new(tx, ry, w, 26),
            on,
            &env,
        );
        tx += w as i32 + 10;
    }
    ry += 44;

    let mut ring_x = rx;
    for (lbl, frac) in [("CPU", 0.24f32), ("GPU", 0.68), ("Storage", 0.94)] {
        ProgressRingComponent::new(lbl, frac).diameter(58).paint(
            &mut painter,
            Rect::new(ring_x, ry, 58, 58),
            on,
            &env,
        );
        painter.draw_text_vcentered(
            Rect::new(ring_x + 70, ry, 100, 58),
            lbl,
            colors.text.secondary,
            FontFace::SansBold,
            13.0,
        );
        ring_x += 186;
    }
    ry += 78;

    painter.draw_text(
        rx,
        ry,
        "Key-Value Readouts",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ry += 26;
    let kv_box = Rect::new(rx, ry, col_w, 106);
    painter.draw_material_role(kv_box, 12.0, MaterialRole::Card, ElevationToken::LOW);
    let mut kvy = kv_box.y + 8;
    for (k, v, mono) in [
        ("Display", "3840 × 2160 @ 60Hz (2.0×)", true),
        ("Renderer", "HLG Optical Glass · DLGraphics", false),
        ("Window Controls", "Left · Single-owner SSD/CSD", false),
    ] {
        KeyValueRowComponent::new(k, v).mono(mono).paint(
            &mut painter,
            Rect::new(kv_box.x + 14, kvy, col_w - 28, 28),
            on,
            &env,
        );
        kvy += 30;
    }
    ry += 126;

    painter.draw_text(
        rx,
        ry,
        "Selectable Cards",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ry += 28;
    let card_half = (col_w - 14) / 2;
    SelectableCardComponent::new("Horizon Light", "Clean frosted daylight glass", true)
        .icon(IconName::Settings)
        .paint(&mut painter, Rect::new(rx, ry, card_half, 68), on, &env);
    SelectableCardComponent::new("Obsidian Dark", "Smoked neutral dark glass", false)
        .icon(IconName::Power)
        .paint(
            &mut painter,
            Rect::new(rx + card_half as i32 + 14, ry, card_half, 68),
            focused,
            &env,
        );
    ry += 88;

    painter.draw_text(
        rx,
        ry,
        "Form Field, Validation Summary & Button Group",
        colors.text.primary,
        FontFace::SansBold,
        15.0,
        None,
    );
    ry += 26;
    let ff = FormFieldComponent::new("Hostname")
        .required(true)
        .error("Use letters, digits, or hyphens only");
    let ff_rect = Rect::new(rx, ry, col_w, 82);
    ff.paint(&mut painter, ff_rect, on, &env);
    let mut tf_host = TextFieldComponent::new("workstation-01");
    tf_host.set_text("dl host!");
    tf_host.paint(&mut painter, Rect::new(rx, ry + 23, col_w, 36), focused, &env);
    ry += 92;

    ValidationSummaryComponent::new(
        "Please fix 2 errors before applying",
        vec![
            "Hostname contains whitespace or symbols".into(),
            "Custom scaling ratio must be between 1.0× and 3.0×".into(),
        ],
    )
    .paint(&mut painter, Rect::new(rx, ry, col_w, 72), on, &env);
    ry += 88;

    let bg_rect = Rect::new(rx, ry, 342, 42);
    ButtonGroupComponent::default().paint(&mut painter, bg_rect, on, &env);
    let mut gx = bg_rect.x + 3;
    for (lbl, var, bw) in [
        ("Cancel", ButtonVariant::Ghost, 98u32),
        ("Reset", ButtonVariant::Secondary, 108),
        ("Save Changes", ButtonVariant::Primary, 126),
    ] {
        ButtonComponent::new(lbl).variant(var).paint(
            &mut painter,
            Rect::new(gx, bg_rect.y + 3, bw, 36),
            on,
            &env,
        );
        gx += bw as i32 + 2;
    }

    let _ = &mut sel;
    canvas
}

pub fn render_all(out_dir: &Path) {
    let files = [
        (
            "hlg-desktop-bottom.png",
            render_desktop(Size::new(1280, 720), DockPosition::Bottom, 30, 20),
        ),
        (
            "hlg-dock-left.png",
            render_desktop(Size::new(1280, 720), DockPosition::Left, 30, 20),
        ),
        (
            "hlg-dock-right.png",
            render_desktop(Size::new(1280, 720), DockPosition::Right, 30, 20),
        ),
        ("hlg-material-matrix.png", render_material_matrix()),
        (
            "hlg-portrait.png",
            render_desktop(Size::new(412, 860), DockPosition::Bottom, 30, 20),
        ),
        (
            "hlg-buttons-light-4k.png",
            render_button_showcase(
                Size::new(1920, 1080),
                240,
                ThemeMode::Light,
                "DLKit HLG Button System — Light (3840×2160 @ 2.0×)",
            ),
        ),
        (
            "hlg-buttons-dark-4k.png",
            render_button_showcase(
                Size::new(1920, 1080),
                240,
                ThemeMode::Dark,
                "DLKit HLG Button System — Dark (3840×2160 @ 2.0×)",
            ),
        ),
        (
            "hlg-buttons-adaptive-3168x1440.png",
            render_button_showcase(
                Size::new(1584, 720),
                240,
                ThemeMode::Light,
                "DLKit HLG Button System — Adaptive 2.2:1 (3168×1440 @ 2.0×)",
            ),
        ),
        (
            "hlg-components-light-4k.png",
            render_components_showcase(
                Size::new(1920, 1080),
                240,
                ThemeMode::Light,
                "DLKit HLG Core Controls & Forms — Light (3840×2160 @ 2.0×)",
            ),
        ),
        (
            "hlg-components-dark-4k.png",
            render_components_showcase(
                Size::new(1920, 1080),
                240,
                ThemeMode::Dark,
                "DLKit HLG Core Controls & Forms — Dark (3840×2160 @ 2.0×)",
            ),
        ),
    ];
    for (name, c) in files {
        let path = out_dir.join(name);
        png::write_argb_png(&path, c.width(), c.height(), c.as_bytes())
            .expect("write HLG preview PNG");
        println!("  wrote {} ({}x{})", path.display(), c.width(), c.height());
    }
}
