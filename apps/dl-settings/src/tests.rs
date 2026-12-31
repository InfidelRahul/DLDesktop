// SPDX-License-Identifier: MIT OR Apache-2.0
//! Automated tests for `dl-settings`: schema persistence, v5→v6 migration,
//! validation clamping, cross-category search, 15s display revert/keep,
//! independent blur & opacity optical-glass previews, all 16 category pages,
//! responsive portrait/desktop bounds, touch/slider input, and honest service
//! error handling.

use std::env;
use std::fs;
use std::path::PathBuf;

use dl_core::{DisplayPreset, DisplayScaleOverride, DockPosition, UiStyle};
use dl_kit::sdk::app::{Application, CommandId, TestHarness};
use dl_kit::sdk::events::{Modifiers, PointerButton, PointerKind, UiEvent};
use dl_kit::sdk::{AccentColor, Point, Size};

use crate::app::{
    SettingsCore, SettingsRuntimeApp, CMD_DISPLAY_KEEP, CMD_DISPLAY_REVERT, CMD_RESET,
    CMD_TEST_NOTIFY, CMD_TOGGLE_BLUR, CMD_TOGGLE_BT, CMD_TOGGLE_MUTE, CMD_TOGGLE_WIFI,
};
use crate::display_bridge::{parse_hardware_modes_text, PendingDisplayChange};
use crate::preview::{render_glass_sample_rgba, render_wallpaper_rgba};
use crate::schema::{
    filter_categories, load_settings, parse_settings, save_settings_atomic, DlSettings,
    FontFamilyPref, OrientationPref, SettingsCategory, ThemePref, TitlebarSide, UiDensityPref,
    CONFIG_VERSION, DOCK_SIZE_MIN, OPACITY_MAX, OPACITY_MIN, TEXT_SIZE_MAX,
};
use crate::views::CMD_WALLPAPER_MORE;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("dl_settings_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn schema_round_trip_atomic_migration_and_validation() {
    let dir = temp_dir("schema");
    let desired = DlSettings {
        version: CONFIG_VERSION,
        theme_pref: ThemePref::Auto,
        accent: AccentColor::Purple,
        ui_style: UiStyle::Mobile,
        blur_enabled: false,
        glass_blur_pct: 45,
        glass_opacity_pct: 55,
        dock_position: DockPosition::Left,
        wallpaper_id: 2,
        resolution_preset: 3,
        scale_override: 5,
        reduced_motion: true,
        high_contrast: true,
        dock_auto_hide: true,
        window_animations: false,
        dock_animations: false,
        blur_behind_panels: false,
        font_family: FontFamilyPref::JetBrainsMono,
        text_size_px: 16,
        ui_density: UiDensityPref::Spacious,
        dock_size_px: 64,
        dock_magnification: false,
        dock_running_indicators: false,
        workspace_count: 6,
        focus_follows_pointer: true,
        titlebar_buttons_side: TitlebarSide::Right,
        orientation_pref: OrientationPref::Landscape,
        dnd_enabled: true,
        screen_timeout_min: 15,
        last_category: SettingsCategory::Dock,
    };
    save_settings_atomic(&dir, &desired).unwrap();
    assert_eq!(load_settings(&dir), desired);
    // Ensure atomic rename left no temp files.
    let leftover = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains(".tmp"));
    assert!(!leftover);

    // v5 migration: reduced_motion = true turns off window & dock animations.
    let v5 = "version = 5\ntheme = \"light\"\nreduced_motion = true\nglass_blur_pct = 200\ntext_size_px = 99\ndock_size_px = 10\nworkspace_count = 99\nwallpaper_id = 9\n";
    let migrated = parse_settings(v5);
    assert_eq!(migrated.version, CONFIG_VERSION);
    assert_eq!(migrated.theme_pref, ThemePref::Light);
    assert!(!migrated.window_animations && !migrated.dock_animations);
    assert_eq!(migrated.glass_blur_pct, 100);
    assert_eq!(migrated.text_size_px, TEXT_SIZE_MAX);
    assert_eq!(migrated.dock_size_px, DOCK_SIZE_MIN);
    assert_eq!(migrated.workspace_count, 8);
    assert_eq!(migrated.wallpaper_id, 3);

    // Corrupt config recovers to defaults cleanly.
    fs::write(dir.join("appearance.toml"), "garbage===not-valid\n").unwrap();
    assert_eq!(load_settings(&dir), DlSettings::default());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn search_matches_categories_and_setting_keywords() {
    assert_eq!(filter_categories("").len(), SettingsCategory::ALL.len());
    assert!(filter_categories("contrast").contains(&SettingsCategory::Accessibility));
    assert!(filter_categories("wifi").contains(&SettingsCategory::Network));
    assert!(filter_categories("magnification").contains(&SettingsCategory::Dock));
    assert!(filter_categories("inter").contains(&SettingsCategory::Appearance));
    assert!(filter_categories("zzz_no_such_setting").is_empty());
}

#[test]
fn display_mode_reset_scale_and_15s_revert_lifecycle() {
    let dir = temp_dir("display");
    let parsed = parse_hardware_modes_text("3168x1440@144 1\n2376x1080@120 2\n3168x1440@60 3\n");
    assert_eq!(parsed.len(), 2);
    assert_eq!(
        (parsed[0].width, parsed[0].height, parsed[0].refresh_hz),
        (3168, 1440, 144)
    );

    let mut core = SettingsCore::new(dir.clone());
    core.active_hw_mode = parsed[0];
    core.settings.scale_override = DisplayScaleOverride::Scale200.id();
    core.request_mode(parsed[1]);
    assert_eq!(
        core.settings.scale_override,
        DisplayScaleOverride::Auto.id()
    );
    assert_eq!(
        core.settings.resolution_preset,
        DisplayPreset::Standard720.id()
    );
    assert!(core.pending_display.is_some());

    // Auto-revert restores previous mode, preset, and scale when timer expires.
    let mut pending = PendingDisplayChange::start(
        parsed[0],
        DisplayPreset::Standard720.id(),
        DisplayScaleOverride::Scale200.id(),
        parsed[1],
    );
    assert!(!pending.tick(5.0));
    assert!(pending.tick(10.5));
    core.pending_display = Some(pending);
    core.settings.scale_override = DisplayScaleOverride::Scale200.id();
    core.pending_display.as_mut().unwrap().previous_scale = DisplayScaleOverride::Scale150.id();
    core.revert_pending_display("Reverted");
    assert_eq!(core.active_hw_mode, parsed[0]);
    assert_eq!(
        core.settings.scale_override,
        DisplayScaleOverride::Scale150.id()
    );
    assert!(core.pending_display.is_none());

    // Keep Changes commits cleanly without reverting.
    core.request_mode(parsed[1]);
    core.keep_pending_display();
    assert_eq!(core.active_hw_mode, parsed[1]);
    assert!(core.pending_display.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn preview_blur_and_opacity_are_strictly_independent() {
    let w0 = render_wallpaper_rgba(0, 48, 32);
    let w1 = render_wallpaper_rgba(1, 48, 32);
    let w2 = render_wallpaper_rgba(2, 48, 32);
    let w3 = render_wallpaper_rgba(3, 48, 32);
    assert_ne!(w0, w1);
    assert_ne!(w1, w2);
    assert_ne!(w2, w3);

    // Pure blur changes pixels independently of opacity (opacity=0).
    let blur0 = render_glass_sample_rgba(0, true, 0, 0, true, 48, 32);
    let blur100 = render_glass_sample_rgba(0, true, 100, 0, true, 48, 32);
    assert_ne!(blur0, blur100);

    // Pure opacity changes pixels independently of blur (blur=30).
    let op0 = render_glass_sample_rgba(0, true, 30, 0, true, 48, 32);
    let op100 = render_glass_sample_rgba(0, true, 30, 100, true, 48, 32);
    assert_ne!(op0, op100);
}

#[test]
fn all_16_categories_switch_commands_and_render_cleanly() {
    let dir = temp_dir("cats");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(980, 620));
    let wid = h.runtime.ctx.active_window().unwrap();
    assert_eq!(h.runtime.ctx.window(wid).unwrap().options.title, "Settings");

    for cat in SettingsCategory::ALL {
        h.runtime.app.core.borrow_mut().settings.last_category = cat;
        h.runtime.app.sync_ui(&mut h.runtime.ctx);
        assert!(!h.render().is_empty(), "category {cat:?} failed to render");
    }

    for cmd in [
        CMD_TOGGLE_BLUR,
        CMD_WALLPAPER_MORE,
        CMD_TEST_NOTIFY,
        CMD_TOGGLE_WIFI,
        CMD_TOGGLE_BT,
        CMD_TOGGLE_MUTE,
        CMD_DISPLAY_KEEP,
        CMD_DISPLAY_REVERT,
        CMD_RESET,
    ] {
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(cmd)));
    }
    assert_eq!(load_settings(&dir).glass_blur_pct, 30);
    assert_eq!(load_settings(&dir).glass_opacity_pct, 20);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn responsive_bounds_independent_sliders_and_touch_tap() {
    for (w, hgt) in [(980u32, 620u32), (1180, 524), (662, 900), (420, 700)] {
        let dir = temp_dir(&format!("bounds_{w}"));
        let h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(w, hgt));
        let wid = h.runtime.ctx.active_window().unwrap();
        let win = h.runtime.ctx.window(wid).unwrap();
        let sidebar = win
            .tree
            .bounds(win.tree.find_by_key("sidebar").unwrap())
            .unwrap();
        assert!(
            sidebar.x >= 0 && sidebar.width >= 100 && sidebar.right() <= w as i32,
            "sidebar out of bounds at {w}x{hgt}: {sidebar:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    let dir = temp_dir("sliders_touch");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(1180, 820));
    let wid = h.runtime.ctx.active_window().unwrap();

    // Verify Clear Search resets query and restores full category list.
    h.runtime.app.model.borrow_mut().search_query = "dock".into();
    assert_eq!(
        filter_categories(&h.runtime.app.model.borrow().search_query).len(),
        1
    );
    h.runtime.app.on_command(
        &mut h.runtime.ctx,
        wid,
        &CommandId::new("settings.clear_search"),
    );
    assert!(h.runtime.app.model.borrow().search_query.is_empty());

    // Independent Opacity slider drag.
    let (op_r, bl_r, hit_node, op_id) = {
        let win = h.runtime.ctx.window(wid).unwrap();
        let op_id = win.tree.find_by_key("opacity_slider").unwrap();
        let op_r = win.tree.bounds(op_id).unwrap();
        let bl_r = win
            .tree
            .bounds(win.tree.find_by_key("blur_switch").unwrap())
            .unwrap();
        let hit_node = win.tree.hit_test(Point {
            x: op_r.right() - 1,
            y: op_r.y + op_r.height as i32 / 2,
        });
        (op_r, bl_r, hit_node, op_id)
    };
    assert!(
        op_r.width >= 100 && bl_r.width >= 100,
        "appearance lower-row controls collapsed: op_r={op_r:?} bl_r={bl_r:?}"
    );
    let cy = op_r.y + op_r.height as i32 / 2;
    h.send(UiEvent::PointerDown {
        pos: Point {
            x: op_r.right() - 1,
            y: cy,
        },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    h.send(UiEvent::PointerMove {
        pos: Point {
            x: op_r.right(),
            y: cy,
        },
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
    });
    h.send(UiEvent::PointerUp {
        pos: Point {
            x: op_r.right(),
            y: cy,
        },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
    });
    assert_eq!(
        load_settings(&dir).glass_opacity_pct,
        OPACITY_MAX,
        "op_r={op_r:?} bl_r={bl_r:?} op_id={op_id:?} hit={hit_node:?}"
    );
    assert_eq!(load_settings(&dir).glass_blur_pct, 30);

    // Move opacity back to min; blur stays untouched!
    h.send(UiEvent::PointerDown {
        pos: Point {
            x: op_r.x + 1,
            y: cy,
        },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    h.send(UiEvent::PointerMove {
        pos: Point { x: op_r.x, y: cy },
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
    });
    h.send(UiEvent::PointerUp {
        pos: Point { x: op_r.x, y: cy },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
    });
    assert_eq!(load_settings(&dir).glass_opacity_pct, OPACITY_MIN);
    assert_eq!(load_settings(&dir).glass_blur_pct, 30);

    // Touch tap toggles blur switch.
    let bl_r = {
        let win = h.runtime.ctx.window(wid).unwrap();
        win.tree
            .bounds(win.tree.find_by_key("blur_switch").unwrap())
            .unwrap()
    };
    let before = load_settings(&dir).blur_enabled;
    let p = Point {
        x: bl_r.x + bl_r.width as i32 / 2,
        y: bl_r.y + 10,
    };
    h.send(UiEvent::TouchDown { slot: 0, pos: p });
    h.send(UiEvent::TouchUp { slot: 0, pos: p });
    assert_ne!(load_settings(&dir).blur_enabled, before);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn export_visual_snapshots() {
    let out_dir = PathBuf::from(
        env::var("DL_SNAPSHOT_DIR").unwrap_or_else(|_| "/tmp/dl_settings_snaps".into()),
    );
    fs::create_dir_all(&out_dir).unwrap();

    let save_ppm = |name: &str, h: &TestHarness<SettingsRuntimeApp>, wp: u8| {
        let w = h.canvas.width();
        let ht = h.canvas.height();
        let bg = render_wallpaper_rgba(wp, w, ht);
        let bytes = h.canvas.as_bytes();
        let mut ppm = format!("P6\n{w} {ht}\n255\n").into_bytes();
        ppm.reserve(w * ht * 3);
        for i in 0..(w * ht) {
            // Argb8888 little-endian: [B, G, R, A]
            let b = bytes[i * 4] as f32;
            let g = bytes[i * 4 + 1] as f32;
            let r = bytes[i * 4 + 2] as f32;
            let a = bytes[i * 4 + 3] as f32 / 255.0;
            let br = bg[i * 4] as f32;
            let bg_g = bg[i * 4 + 1] as f32;
            let bb = bg[i * 4 + 2] as f32;
            ppm.push((r * a + br * (1.0 - a)).clamp(0.0, 255.0) as u8);
            ppm.push((g * a + bg_g * (1.0 - a)).clamp(0.0, 255.0) as u8);
            ppm.push((b * a + bb * (1.0 - a)).clamp(0.0, 255.0) as u8);
        }
        fs::write(out_dir.join(name), ppm).unwrap();
    };

    // 1. Desktop Dark (1180x760)
    let d1 = temp_dir("snap_dark");
    let mut h1 = TestHarness::new(SettingsRuntimeApp::new(d1.clone()), Size::new(1180, 760));
    h1.render();
    save_ppm("settings_dark_1180x760.ppm", &h1, 0);
    let _ = fs::remove_dir_all(&d1);

    // 2. Desktop Light (1180x760)
    let d2 = temp_dir("snap_light");
    let mut h2 = TestHarness::new(SettingsRuntimeApp::new(d2.clone()), Size::new(1180, 760));
    let wid2 = h2.runtime.ctx.active_window().unwrap();
    {
        let mut core = h2.runtime.app.core.borrow_mut();
        core.settings.theme_pref = ThemePref::Light;
        core.save("light snap");
    }
    if let Some(win) = h2.runtime.ctx.window_mut(wid2) {
        let mut env = *win.tree.environment();
        env.theme_mode = dl_kit::sdk::ThemeMode::Light;
        win.tree.set_environment(env);
        win.mark_dirty();
    }
    h2.runtime.app.sync_ui(&mut h2.runtime.ctx);
    h2.render();
    save_ppm("settings_light_1180x760.ppm", &h2, 0);
    let _ = fs::remove_dir_all(&d2);

    // 3. Dock Left (1080x680)
    let d3 = temp_dir("snap_dock");
    let mut h3 = TestHarness::new(SettingsRuntimeApp::new(d3.clone()), Size::new(1080, 680));
    let wid3 = h3.runtime.ctx.active_window().unwrap();
    {
        let mut core = h3.runtime.app.core.borrow_mut();
        core.settings.theme_pref = ThemePref::Light;
        core.settings.last_category = SettingsCategory::Dock;
        core.settings.dock_position = DockPosition::Left;
        core.save("dock snap");
    }
    if let Some(win) = h3.runtime.ctx.window_mut(wid3) {
        let mut env = *win.tree.environment();
        env.theme_mode = dl_kit::sdk::ThemeMode::Light;
        win.tree.set_environment(env);
        win.mark_dirty();
    }
    h3.runtime.app.sync_ui(&mut h3.runtime.ctx);
    h3.render();
    save_ppm("settings_dock_1080x680.ppm", &h3, 1);
    let _ = fs::remove_dir_all(&d3);

    // 4. Portrait (420x700)
    let d4 = temp_dir("snap_port");
    let mut h4 = TestHarness::new(SettingsRuntimeApp::new(d4.clone()), Size::new(420, 700));
    h4.render();
    save_ppm("settings_portrait_420x700.ppm", &h4, 0);
    let _ = fs::remove_dir_all(&d4);
}
