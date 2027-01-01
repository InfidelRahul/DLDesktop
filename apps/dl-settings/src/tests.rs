// SPDX-License-Identifier: MIT OR Apache-2.0
//! Automated tests for `dl-settings`: schema persistence, v6→v7 migration,
//! validation clamping, live ranked setting-level search + direct target focus,
//! inline clear icon (`×`), per-category reset, contextual Apply/Cancel staged
//! dirty-state model, real 30s Display transaction discovery & rollback,
//! custom wallpaper decoding/fallback, independent blur/opacity optical-glass
//! previews, all 16 categories, 4K 16:10 / landscape / portrait collapsible
//! drawer bounds, scaling, touch/slider input, and honest service degradation.

use std::env;
use std::fs;
use std::path::PathBuf;

use dl_core::{DisplayScaleOverride, DockPosition, UiStyle};
use dl_kit::sdk::app::{Application, CommandId, TestHarness};
use dl_kit::sdk::events::{Modifiers, PointerButton, PointerKind, UiEvent};
use dl_kit::sdk::{AccentColor, Point, Size, ThemeMode};

use crate::app::{
    SettingsCore, SettingsRuntimeApp, CMD_APPLY, CMD_CANCEL_STAGED, CMD_DISPLAY_KEEP,
    CMD_DISPLAY_REVERT, CMD_RESET_ALL_CONFIRM, CMD_RESET_ALL_REQUEST, CMD_RESET_SECTION,
    CMD_TEST_NOTIFY, CMD_TOGGLE_BLUR, CMD_TOGGLE_BT, CMD_TOGGLE_MUTE, CMD_TOGGLE_SIDEBAR,
    CMD_TOGGLE_WIFI,
};
use crate::display_bridge::{
    discover_active_mode, parse_hardware_modes_text, HardwareMode, PendingDisplayChange,
    DISPLAY_REVERT_SECONDS,
};
use crate::preview::{render_glass_sample_rgba, render_wallpaper_rgba};
use crate::schema::{
    filter_categories, load_settings, parse_settings, save_settings_atomic, search_settings,
    DlSettings, FontFamilyPref, OrientationPref, SettingsCategory, ThemePref, TitlebarSide,
    UiDensityPref, CONFIG_VERSION, DOCK_SIZE_MIN, OPACITY_MAX, OPACITY_MIN, TEXT_SIZE_MAX,
};
use crate::views::CMD_WALLPAPER_MORE;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("dl_settings_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn schema_round_trip_migration_validation_and_custom_wallpaper() {
    let dir = temp_dir("schema");
    let desired = DlSettings {
        version: CONFIG_VERSION,
        theme_id: dl_kit::sdk::theme::ThemeId::HLG.as_str().to_owned(),
        theme_pref: ThemePref::Auto,
        accent: AccentColor::Purple,
        ui_style: UiStyle::Mobile,
        blur_enabled: false,
        glass_blur_pct: 45,
        glass_opacity_pct: 55,
        dock_position: DockPosition::Left,
        wallpaper_id: 2,
        custom_wallpaper_path: "/tmp/my_wall.ppm".into(),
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
        touch_long_press_ms: 650,
        touch_double_tap_ms: 350,
        touch_tap_tolerance_px: 10,
        touch_drag_threshold_px: 14,
        touch_edge_zone_px: 32,
        touch_scroll_momentum: false,
        touch_three_finger_swipe: false,
        touch_four_finger_overview: true,
        require_auth_after_sleep: true,
        require_auth_after_lock: true,
        auto_lock_enabled: true,
        last_category: SettingsCategory::Display,
    };
    save_settings_atomic(&dir, &desired).unwrap();
    assert_eq!(load_settings(&dir), desired);

    // v5 migration turns off animations when reduced_motion was true.
    let v5 = "version = 5\ntheme = \"light\"\nreduced_motion = true\nglass_blur_pct = 250\nglass_opacity_pct = 250\ntext_size_px = 99\ndock_size_px = 4\nworkspace_count = 99\n";
    let migrated = parse_settings(v5);
    assert_eq!(migrated.version, CONFIG_VERSION);
    assert_eq!(migrated.theme_pref, ThemePref::Light);
    assert!(!migrated.window_animations);
    assert!(!migrated.dock_animations);
    assert_eq!(migrated.glass_blur_pct, 100);
    assert_eq!(migrated.glass_opacity_pct, OPACITY_MAX);
    assert_eq!(migrated.text_size_px, TEXT_SIZE_MAX);
    assert_eq!(migrated.dock_size_px, DOCK_SIZE_MIN);
    assert_eq!(migrated.workspace_count, 8);
    assert_eq!(migrated.theme_id, dl_kit::sdk::theme::ThemeId::HLG.as_str());

    // v7 -> v8 migration & corrupt/unknown theme_id safe fallback to HLG.
    let v7_bad = "version = 7\ntheme_id = \"../corrupt!\"\ntheme = \"dark\"\n";
    let fb1 = parse_settings(v7_bad);
    assert_eq!(fb1.version, CONFIG_VERSION);
    assert_eq!(fb1.theme_id, dl_kit::sdk::theme::ThemeId::HLG.as_str());
    let v8_unknown = "version = 8\ntheme_id = \"org.example.theme.missing\"\ntheme = \"light\"\n";
    let fb2 = parse_settings(v8_unknown);
    assert_eq!(fb2.theme_id, dl_kit::sdk::theme::ThemeId::HLG.as_str());
    assert_eq!(fb2.version, CONFIG_VERSION);
    assert_eq!(fb2.touch_long_press_ms, dl_core::DEFAULT_LONG_PRESS_MS);
    assert_eq!(fb2.touch_double_tap_ms, dl_core::DEFAULT_DOUBLE_TAP_MS);
    assert_eq!(fb2.touch_edge_zone_px, dl_core::DEFAULT_EDGE_ZONE_PX as u8);

    // Out-of-range touch gesture values clamp safely and reset cleanly.
    let mut bad_touch = parse_settings(
        "version = 9\ntouch_long_press_ms = 50\ntouch_double_tap_ms = 9999\ntouch_tap_tolerance_px = 18\ntouch_drag_threshold_px = 6\ntouch_edge_zone_px = 200\n",
    );
    assert_eq!(bad_touch.touch_long_press_ms, 250);
    assert_eq!(bad_touch.touch_double_tap_ms, 700);
    assert_eq!(bad_touch.touch_tap_tolerance_px, 18);
    assert!(bad_touch.touch_drag_threshold_px >= bad_touch.touch_tap_tolerance_px);
    assert_eq!(bad_touch.touch_edge_zone_px, 64);
    bad_touch.reset_category(SettingsCategory::Gestures);
    assert_eq!(
        bad_touch.touch_long_press_ms,
        dl_core::DEFAULT_LONG_PRESS_MS
    );
    assert_eq!(
        bad_touch.touch_edge_zone_px,
        dl_core::DEFAULT_EDGE_ZONE_PX as u8
    );

    // Corrupt input safely recovers to defaults.
    let corrupt = parse_settings(":::invalid\nwallpaper_id = abc\n");
    assert_eq!(corrupt, DlSettings::default());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_setting_search_ranks_matches_navigates_and_clears() {
    let s = DlSettings::default();
    assert!(search_settings("", &s).is_empty());

    let wall = search_settings("wall", &s);
    assert!(!wall.is_empty());
    assert_eq!(wall[0].id, "wallpaper");
    assert_eq!(wall[0].category, SettingsCategory::Appearance);

    let blu = search_settings("blu", &s);
    assert!(blu.iter().any(|r| r.id == "bluetooth"));
    assert!(blu.iter().any(|r| r.id == "glass_blur"));

    let scal = search_settings("scal", &s);
    assert!(scal.iter().any(|r| r.id == "display_scale"));
    assert!(scal.iter().any(|r| r.id == "text_size"));

    assert!(search_settings("zzzz_nonexistent", &s).is_empty());
    assert_eq!(filter_categories("dock"), vec![SettingsCategory::Dock]);

    // Selecting a search result switches category AND focuses target widget.
    let dir = temp_dir("search_nav");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(1180, 760));
    let wid = h.runtime.ctx.active_window().unwrap();
    let res = search_settings("dock pos", &h.runtime.app.core.borrow().settings)[0].clone();
    let mut cb = h
        .runtime
        .app
        .model
        .borrow_mut()
        .on_select_search_result
        .take()
        .unwrap();
    cb(res);
    h.runtime.app.model.borrow_mut().on_select_search_result = Some(cb);
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    assert_eq!(
        h.runtime.app.core.borrow().settings.last_category,
        SettingsCategory::Dock
    );
    let win = h.runtime.ctx.window(wid).unwrap();
    assert_eq!(
        win.tree.focused(),
        win.tree.find_by_key("dock_position_seg")
    );
    assert!(h.runtime.app.model.borrow().search_query.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn section_reset_keeps_unrelated_categories_and_apply_is_contextual() {
    let dir = temp_dir("reset_apply");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(1180, 760));
    let wid = h.runtime.ctx.active_window().unwrap();

    // Initially no staged changes -> Apply & Cancel are hidden!
    {
        let win = h.runtime.ctx.window(wid).unwrap();
        assert!(!win
            .tree
            .is_visible(win.tree.find_by_key("apply_btn").unwrap()));
        assert!(!win
            .tree
            .is_visible(win.tree.find_by_key("cancel_staged_btn").unwrap()));
    }

    // Mutate both Appearance and Dock, then reset ONLY Dock.
    {
        let mut c = h.runtime.app.core.borrow_mut();
        c.settings.accent = AccentColor::Purple;
        c.settings.dock_position = DockPosition::Left;
        c.settings.dock_size_px = 68;
        c.settings.last_category = SettingsCategory::Dock;
        c.save("setup");
    }
    h.runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_RESET_SECTION));
    {
        let c = h.runtime.app.core.borrow();
        assert_eq!(c.settings.dock_position, DockPosition::Bottom);
        assert_eq!(c.settings.dock_size_px, 52);
        assert_eq!(c.settings.accent, AccentColor::Purple);
    }

    // Stage a Display scale change -> Apply Changes & Cancel become visible!
    h.runtime
        .app
        .core
        .borrow_mut()
        .stage_scale(DisplayScaleOverride::Scale150.id());
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    {
        let win = h.runtime.ctx.window(wid).unwrap();
        assert!(win
            .tree
            .is_visible(win.tree.find_by_key("apply_btn").unwrap()));
        assert!(win
            .tree
            .is_visible(win.tree.find_by_key("cancel_staged_btn").unwrap()));
    }
    // Cancel discards staged change cleanly.
    h.runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_CANCEL_STAGED));
    assert_eq!(
        h.runtime.app.core.borrow().settings.scale_override,
        DisplayScaleOverride::Auto.id()
    );
    assert!(!h.runtime.ctx.window(wid).unwrap().tree.is_visible(
        h.runtime
            .ctx
            .window(wid)
            .unwrap()
            .tree
            .find_by_key("apply_btn")
            .unwrap()
    ));

    // Stage + Apply commits cleanly.
    h.runtime
        .app
        .core
        .borrow_mut()
        .stage_scale(DisplayScaleOverride::Scale200.id());
    h.runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_APPLY));
    assert_eq!(
        load_settings(&dir).scale_override,
        DisplayScaleOverride::Scale200.id()
    );

    // Global Reset All requires confirmation step.
    h.runtime.app.on_command(
        &mut h.runtime.ctx,
        wid,
        &CommandId::new(CMD_RESET_ALL_REQUEST),
    );
    assert!(h.runtime.app.core.borrow().reset_all_confirm);
    h.runtime.app.on_command(
        &mut h.runtime.ctx,
        wid,
        &CommandId::new(CMD_RESET_ALL_CONFIRM),
    );
    assert_eq!(load_settings(&dir).accent, AccentColor::Blue);
    assert_eq!(
        load_settings(&dir).scale_override,
        DisplayScaleOverride::Auto.id()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn display_mode_30s_revert_discovery_and_overlap_guard() {
    assert_eq!(DISPLAY_REVERT_SECONDS, 30.0);
    let bridge = temp_dir("bridge");
    fs::write(
        bridge.join("display-modes.txt"),
        "3840x2400@60*\n2560x1600@120\n1920x1200@60\n",
    )
    .unwrap();
    env::set_var("DL_DISPLAY_BRIDGE_DIR", &bridge);

    let active = discover_active_mode();
    assert_eq!(
        active,
        HardwareMode {
            width: 3840,
            height: 2400,
            refresh_hz: 60
        }
    );
    let parsed = parse_hardware_modes_text("1920x1200@60\n3840x2400@120\n3840x2400@60\nbad\n");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].width, 3840);
    assert_eq!(parsed[0].refresh_hz, 120);

    let dir = temp_dir("display_tx");
    let mut core = SettingsCore::new(dir.clone());
    assert_eq!(core.active_hw_mode, active);

    // Unsupported mode rejected honestly.
    core.request_mode(HardwareMode {
        width: 1111,
        height: 777,
        refresh_hz: 60,
    });
    assert!(core.pending_display.is_none());

    // Valid mode starts 30s transaction WITHOUT committing to disk yet!
    let target = HardwareMode {
        width: 2560,
        height: 1600,
        refresh_hz: 120,
    };
    core.settings.scale_override = DisplayScaleOverride::Scale150.id();
    core.save("seed scale");
    core.request_mode(target);
    assert!(core.pending_display.is_some());
    assert_eq!(
        fs::read_to_string(bridge.join("display-mode.req")).unwrap(),
        "2560x1600@120\n"
    );
    // Committed config on disk still keeps previous scale until Keep Changes.
    assert_eq!(
        load_settings(&dir).scale_override,
        DisplayScaleOverride::Scale150.id()
    );

    // Overlapping switch is blocked.
    core.request_mode(HardwareMode {
        width: 1920,
        height: 1200,
        refresh_hz: 60,
    });
    assert_eq!(core.active_hw_mode, target);

    // Timeout < 30s keeps waiting; >= 30s reverts cleanly to actual previous mode.
    let mut p = PendingDisplayChange::start(active, 0, 2, 0, target, 0, 0);
    assert!(!p.tick(15.0));
    assert!(!p.tick(14.5));
    assert!(p.tick(1.0));
    core.revert_pending_display("Auto-reverted");
    assert_eq!(core.active_hw_mode, active);
    assert_eq!(
        fs::read_to_string(bridge.join("display-mode.req")).unwrap(),
        "3840x2400@60\n"
    );
    assert!(core.pending_display.is_none());

    // Keep Changes commits mode and resets manual scale to Auto.
    core.request_mode(target);
    core.keep_pending_display();
    assert_eq!(core.active_hw_mode, target);
    assert_eq!(
        load_settings(&dir).scale_override,
        DisplayScaleOverride::Auto.id()
    );
    env::remove_var("DL_DISPLAY_BRIDGE_DIR");
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bridge);
}

#[test]
fn preview_blur_opacity_and_custom_wallpaper_decode_safely() {
    let w0 = render_wallpaper_rgba(0, 48, 32);
    let w1 = render_wallpaper_rgba(1, 48, 32);
    assert_ne!(w0, w1);

    let blur0 = render_glass_sample_rgba(0, true, 0, 0, true, 48, 32);
    let blur100 = render_glass_sample_rgba(0, true, 100, 0, true, 48, 32);
    assert_ne!(blur0, blur100);

    let op0 = render_glass_sample_rgba(0, true, 30, 0, true, 48, 32);
    let op100 = render_glass_sample_rgba(0, true, 30, 100, true, 48, 32);
    assert_ne!(op0, op100);

    // Missing custom wallpaper falls back cleanly without panicking.
    let dir = temp_dir("missing_wp");
    let s = DlSettings {
        custom_wallpaper_path: dir.join("deleted.ppm").to_string_lossy().into_owned(),
        ..Default::default()
    };
    save_settings_atomic(&dir, &s).unwrap();
    let app = SettingsRuntimeApp::new(dir.clone());
    assert!(app.model.borrow().custom_wallpaper_preview.is_none());
    assert!(app.core.borrow().status.contains("unavailable"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn all_16_categories_commands_and_responsive_4k_portrait_bounds() {
    let dir = temp_dir("cats");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(1080, 680));
    let wid = h.runtime.ctx.active_window().unwrap();

    for cat in SettingsCategory::ALL {
        h.runtime.app.core.borrow_mut().settings.last_category = cat;
        h.runtime.app.sync_ui(&mut h.runtime.ctx);
        let win = h.runtime.ctx.window(wid).unwrap();
        let expected_key = match cat {
            SettingsCategory::Appearance => "page_appearance",
            SettingsCategory::Desktop => "page_desktop",
            SettingsCategory::Dock => "page_dock",
            SettingsCategory::TopBar => "page_topbar",
            SettingsCategory::Windows => "page_windows",
            SettingsCategory::Display => "page_display",
            SettingsCategory::Input => "page_input",
            SettingsCategory::Gestures => "page_gestures",
            SettingsCategory::Notifications => "page_notifications",
            SettingsCategory::Sound => "page_sound",
            SettingsCategory::Network => "page_network",
            SettingsCategory::Power => "page_power",
            SettingsCategory::Applications => "page_applications",
            SettingsCategory::UsersSecurity => "page_users",
            SettingsCategory::Accessibility => "page_accessibility",
            SettingsCategory::System => "page_system",
        };
        assert!(win
            .tree
            .is_visible(win.tree.find_by_key(expected_key).unwrap()));
        let _ = h.render();
    }

    for cmd in [
        CMD_TOGGLE_BLUR,
        CMD_WALLPAPER_MORE,
        CMD_DISPLAY_KEEP,
        CMD_DISPLAY_REVERT,
        CMD_TOGGLE_WIFI,
        CMD_TOGGLE_BT,
        CMD_TOGGLE_MUTE,
        CMD_TEST_NOTIFY,
    ] {
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new(cmd)));
    }
    let _ = fs::remove_dir_all(&dir);

    // 4K 16:10 logical (1920x1200 @ 2x), standard (1180x760), narrow (900x520), portrait (420x700)
    for (w, hgt, expect_toggle_visible) in [
        (1920u32, 1200u32, false),
        (1180, 760, false),
        (900, 520, false),
        (420, 700, true),
    ] {
        let d = temp_dir(&format!("bounds_{w}"));
        let mut h = TestHarness::new(SettingsRuntimeApp::new(d.clone()), Size::new(w, hgt));
        h.runtime.app.on_tick(&mut h.runtime.ctx, 100.0);
        let wid = h.runtime.ctx.active_window().unwrap();
        let win = h.runtime.ctx.window(wid).unwrap();
        assert_eq!(
            win.tree
                .is_visible(win.tree.find_by_key("sidebar_toggle").unwrap()),
            expect_toggle_visible,
            "sidebar_toggle visibility mismatch at {w}x{hgt}"
        );
        if expect_toggle_visible {
            // Drawer starts collapsed on portrait and opens on tap/command.
            assert!(!win
                .tree
                .is_visible(win.tree.find_by_key("sidebar").unwrap()));
            h.runtime
                .app
                .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_TOGGLE_SIDEBAR));
            assert!(h.runtime.ctx.window(wid).unwrap().tree.is_visible(
                h.runtime
                    .ctx
                    .window(wid)
                    .unwrap()
                    .tree
                    .find_by_key("sidebar")
                    .unwrap()
            ));
        } else {
            let sb = win
                .tree
                .bounds(win.tree.find_by_key("sidebar").unwrap())
                .unwrap();
            assert!(sb.x >= 0 && sb.width >= 180 && sb.right() <= w as i32);
        }
        let _ = fs::remove_dir_all(&d);
    }

    // Independent Opacity slider drag + touch tap on blur switch.
    let dir = temp_dir("sliders_touch");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(dir.clone()), Size::new(1180, 820));
    let wid = h.runtime.ctx.active_window().unwrap();
    let op_r = h
        .runtime
        .ctx
        .window(wid)
        .unwrap()
        .tree
        .bounds(
            h.runtime
                .ctx
                .window(wid)
                .unwrap()
                .tree
                .find_by_key("opacity_slider")
                .unwrap(),
        )
        .unwrap();
    assert!(op_r.width >= 100);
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
    assert_eq!(load_settings(&dir).glass_opacity_pct, OPACITY_MAX);
    assert_eq!(load_settings(&dir).glass_blur_pct, 30);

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

    let bl_r = h
        .runtime
        .ctx
        .window(wid)
        .unwrap()
        .tree
        .bounds(
            h.runtime
                .ctx
                .window(wid)
                .unwrap()
                .tree
                .find_by_key("blur_switch")
                .unwrap(),
        )
        .unwrap();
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

    // 1. 4K 16:10 logical (1920x1200 @ 2x) Light mode
    let d1 = temp_dir("snap_4k_light");
    let mut h1 = TestHarness::new(SettingsRuntimeApp::new(d1.clone()), Size::new(1920, 1200));
    h1.runtime.app.core.borrow_mut().settings.theme_pref = ThemePref::Light;
    h1.runtime.app.sync_ui(&mut h1.runtime.ctx);
    h1.render();
    save_ppm("settings_4k_light_1920x1200.ppm", &h1, 0);
    let _ = fs::remove_dir_all(&d1);

    // 2. Standard desktop Dark (1180x760)
    let d2 = temp_dir("snap_dark");
    let mut h2 = TestHarness::new(SettingsRuntimeApp::new(d2.clone()), Size::new(1180, 760));
    h2.render();
    save_ppm("settings_dark_1180x760.ppm", &h2, 0);
    let _ = fs::remove_dir_all(&d2);

    // 3. Live search dropdown ("blu") Light (1180x760)
    let d3 = temp_dir("snap_search");
    let mut h3 = TestHarness::new(SettingsRuntimeApp::new(d3.clone()), Size::new(1180, 760));
    {
        h3.runtime.app.core.borrow_mut().settings.theme_pref = ThemePref::Light;
        let mut m = h3.runtime.app.model.borrow_mut();
        m.search_query = "blu".into();
        m.search_open = true;
    }
    let wid3 = h3.runtime.ctx.active_window().unwrap();
    if let Some(win) = h3.runtime.ctx.window_mut(wid3) {
        let _ = win
            .tree
            .update::<dl_kit::sdk::components::TextFieldComponent, _>(
                win.tree.find_by_key("search").unwrap(),
                dl_kit::sdk::app::DirtyFlags::PAINT,
                |tf| tf.set_text("blu"),
            );
    }
    h3.runtime.app.sync_ui(&mut h3.runtime.ctx);
    h3.render();
    save_ppm("settings_search_1180x760.ppm", &h3, 0);
    let _ = fs::remove_dir_all(&d3);

    // 4. Display page with staged change (contextual Apply/Cancel) + 30s Keep/Revert banner
    let d4 = temp_dir("snap_display");
    let mut h4 = TestHarness::new(SettingsRuntimeApp::new(d4.clone()), Size::new(1180, 760));
    {
        let mut c = h4.runtime.app.core.borrow_mut();
        c.settings.theme_pref = ThemePref::Light;
        c.settings.last_category = SettingsCategory::Display;
        c.stage_scale(DisplayScaleOverride::Scale150.id());
        c.pending_display = Some(PendingDisplayChange::start(
            HardwareMode {
                width: 3840,
                height: 2400,
                refresh_hz: 60,
            },
            0,
            0,
            0,
            HardwareMode {
                width: 2560,
                height: 1600,
                refresh_hz: 120,
            },
            0,
            0,
        ));
    }
    h4.runtime.app.sync_ui(&mut h4.runtime.ctx);
    h4.render();
    save_ppm("settings_display_staged_1180x760.ppm", &h4, 1);
    let _ = fs::remove_dir_all(&d4);

    // 5. Portrait (420x700) with collapsible Categories toggle
    let d5 = temp_dir("snap_port");
    let mut h5 = TestHarness::new(SettingsRuntimeApp::new(d5.clone()), Size::new(420, 700));
    let wid5 = h5.runtime.ctx.active_window().unwrap();
    if let Some(win) = h5.runtime.ctx.window_mut(wid5) {
        let mut env = *win.tree.environment();
        env.theme_mode = ThemeMode::Dark;
        win.tree.set_environment(env);
    }
    h5.runtime.app.sync_ui(&mut h5.runtime.ctx);
    h5.render();
    save_ppm("settings_portrait_420x700.ppm", &h5, 0);
    let _ = fs::remove_dir_all(&d5);
}

#[test]
fn display_matrix_and_fractional_scale_invariance() {
    use dl_kit::sdk::{
        scale_120_to_phys_u32, DesignSystem, MaterialRole, ResponsivePolicy,
        CANONICAL_DESIGN_REFERENCE, VALIDATION_DISPLAY_MATRIX,
    };

    assert_eq!(CANONICAL_DESIGN_REFERENCE.width, 3840);
    assert_eq!(CANONICAL_DESIGN_REFERENCE.height, 2160);

    // HLG material properties remain identical in logical space across scales.
    let base_mat = DesignSystem::default()
        .with_scale_120(120)
        .resolve()
        .material(MaterialRole::Panel);
    for sc in [120u32, 150, 180, 210, 240, 300, 360, 420, 480] {
        let m = DesignSystem::default()
            .with_scale_120(sc)
            .resolve()
            .material(MaterialRole::Panel);
        assert_eq!(m.params.blur_radius_px, base_mat.params.blur_radius_px);
        assert_eq!(m.params.tint_alpha, base_mat.params.tint_alpha);
    }

    // All 7 canonical display validation targets preserve bounds & feature access.
    for target in VALIDATION_DISPLAY_MATRIX {
        let logical = target.logical_size();
        let d = temp_dir(&format!(
            "matrix_{}x{}",
            target.physical_width, target.physical_height
        ));
        let mut h = TestHarness::new(SettingsRuntimeApp::new(d.clone()), logical);
        let wid = h.runtime.ctx.active_window().unwrap();
        if let Some(win) = h.runtime.ctx.window_mut(wid) {
            win.set_scale_120(target.test_scale_120);
        }
        h.runtime.app.on_tick(&mut h.runtime.ctx, 16.0);
        let policy = ResponsivePolicy::compute(
            logical,
            target.test_scale_120,
            dl_kit::sdk::DensityMode::TouchFirst,
        );
        assert_eq!(policy.display_class, target.expected_class);
        let win = h.runtime.ctx.window(wid).unwrap();
        assert_eq!(
            win.tree
                .is_visible(win.tree.find_by_key("sidebar_toggle").unwrap()),
            policy.use_sidebar_drawer,
            "drawer mismatch on {}",
            target.name
        );
        assert_eq!(
            win.tree.environment().effective_scale_120(),
            target.test_scale_120
        );
        let _ = fs::remove_dir_all(&d);
    }

    // Fractional 1.5x (2376x1080 -> 1584x720 logical) allocates exact physical buffer pixels.
    assert_eq!(scale_120_to_phys_u32(1584, 180), 2376);
    assert_eq!(scale_120_to_phys_u32(720, 180), 1080);
    assert_eq!(scale_120_to_phys_u32(1584, 240), 3168);
    assert_eq!(scale_120_to_phys_u32(720, 240), 1440);
}

#[test]
#[ignore = "exports PNG/PPM matrix screenshots to DL_SNAP_DIR for visual review"]
fn export_display_matrix_snapshots() {
    use dl_kit::sdk::VALIDATION_DISPLAY_MATRIX;

    let out_dir = std::env::var_os("DL_SNAP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/display-matrix"));
    let _ = fs::create_dir_all(&out_dir);

    for (idx, target) in VALIDATION_DISPLAY_MATRIX.iter().enumerate() {
        let logical = target.logical_size();
        let d = temp_dir(&format!("msnap_{idx}"));
        let mut h = TestHarness::new(SettingsRuntimeApp::new(d.clone()), logical);
        h.runtime.app.core.borrow_mut().settings.theme_pref = if idx % 2 == 0 {
            ThemePref::Light
        } else {
            ThemePref::Dark
        };
        let wid = h.runtime.ctx.active_window().unwrap();
        if let Some(win) = h.runtime.ctx.window_mut(wid) {
            win.set_scale_120(target.test_scale_120);
        }
        h.runtime.app.sync_ui(&mut h.runtime.ctx);
        h.runtime.app.on_tick(&mut h.runtime.ctx, 16.0);

        // Render at true physical resolution (including fractional 1.5x).
        let _ = h.render_at_scale_120(target.test_scale_120);
        let pw = h.canvas.width();
        let ph = h.canvas.height();
        let bytes = h.canvas.as_bytes();
        let mut ppm = Vec::with_capacity(32 + pw * ph * 3);
        ppm.extend_from_slice(format!("P6\n{pw} {ph}\n255\n").as_bytes());
        for px in bytes.as_chunks::<4>().0 {
            // ARGB8888 little-endian: B, G, R, A
            ppm.push(px[2]);
            ppm.push(px[1]);
            ppm.push(px[0]);
        }
        let fname = format!(
            "matrix_{idx}_{}x{}_s{}.ppm",
            target.physical_width, target.physical_height, target.test_scale_120
        );
        fs::write(out_dir.join(fname), ppm).unwrap();
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn sysinfo_parsers_and_live_collection_distinguish_cores_and_active_gpu() {
    use crate::sysinfo::{
        parse_cpuinfo, parse_df_pk, parse_gpu_diag_json, parse_meminfo, parse_os_pretty_name,
        FullSystemReport,
    };

    assert_eq!(
        parse_os_pretty_name("NAME=\"Debian\"\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n"),
        Some("Debian GNU/Linux 13 (trixie)".into())
    );
    let x86 = parse_cpuinfo(
        "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: Test CPU\nphysical id\t: 0\ncore id\t\t: 0\ncpu MHz\t\t: 3200.4\nflags\t\t: fpu sse avx2\n\n\
         processor\t: 1\nvendor_id\t: AuthenticAMD\nmodel name\t: Test CPU\nphysical id\t: 0\ncore id\t\t: 0\n\n\
         processor\t: 2\nvendor_id\t: AuthenticAMD\nmodel name\t: Test CPU\nphysical id\t: 0\ncore id\t\t: 1\n",
        "x86_64",
    );
    assert_eq!(x86.physical_cores, Some(2));
    assert_eq!(x86.logical_processors, 3);
    assert_eq!(x86.freq_mhz, Some(3200));
    assert_eq!(x86.vendor, "AuthenticAMD");

    let arm = parse_cpuinfo(
        "processor\t: 0\nCPU implementer\t: 0x41\nFeatures\t: fp asimd\n\nprocessor\t: 1\n",
        "aarch64",
    );
    assert_eq!(arm.physical_cores, None);
    assert_eq!(arm.logical_processors, 2);

    let mem = parse_meminfo("MemTotal:       16384000 kB\nMemAvailable:    6144000 kB\n");
    assert_eq!(mem.total_mib, 16000);
    assert_eq!(mem.available_mib, Some(6000));
    assert_eq!(mem.used_mib, Some(10000));

    let gfx = parse_gpu_diag_json(
        r#"{"backend":"egl-gles2","renderer":"Adreno 830","vendor":"Qualcomm","version":"OpenGL ES 3.2","hardware_acceleration":true}"#,
    );
    assert_eq!(gfx.active_renderer, "Adreno 830");
    assert_eq!(gfx.hw_accel, "Enabled");
    assert_eq!(gfx.backend, "egl-gles2");

    let mounts = parse_df_pk(
        "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
         /dev/sda1 104857600 41943040 62914560 40% /\n\
         tmpfs 1024 0 1024 0% /tmp\n",
    );
    assert_eq!(mounts.len(), 1);
    assert_eq!(mounts[0].mount_point, "/");
    assert_eq!(mounts[0].total_gib_tenths, 1000);
    assert_eq!(mounts[0].available_gib_tenths, 600);

    // Live collection never panics and populates honest product metadata.
    let rep = FullSystemReport::collect(
        &Default::default(),
        "Host Native (1080×680)".into(),
        "2.00× (Auto)".into(),
    );
    let copied = rep.to_copyable_text();
    assert!(copied.contains("DLDesktop v"));
    assert!(copied.contains("https://github.com/InfidelRahul/DLDesktop"));
    assert!(copied.contains("MIT OR Apache-2.0"));
}

#[test]
fn window_decorations_single_owner_and_left_right_preference() {
    let d = temp_dir("decorations_owner");
    let mut h = TestHarness::new(SettingsRuntimeApp::new(d.clone()), Size::new(1080, 680));
    let wid = h.runtime.ctx.active_window().unwrap();
    let win = h.runtime.ctx.window(wid).unwrap();

    // Default: Left side controls, no duplicate debug text, footer hidden when clean.
    assert!(!win.tree.environment().titlebar_buttons_right);
    assert!(!h.runtime.app.model.borrow().titlebar_buttons_right);
    assert!(!win
        .tree
        .is_visible(win.tree.find_by_key("footer_row").unwrap()));
    assert!(!win
        .tree
        .is_visible(win.tree.find_by_key("footer_divider").unwrap()));
    assert!(win.tree.find_by_key("sync_note").is_none());

    // Switch to Right side: updates environment & DesktopPreview model immediately.
    {
        let mut c = h.runtime.app.core.borrow_mut();
        c.settings.titlebar_buttons_side = TitlebarSide::Right;
        c.save("Window controls side updated");
    }
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    assert!(
        h.runtime
            .ctx
            .window(wid)
            .unwrap()
            .tree
            .environment()
            .titlebar_buttons_right
    );
    assert!(h.runtime.app.model.borrow().titlebar_buttons_right);

    // Server-side decoration mode (compositor owns titlebar): client body starts at y=0.
    let body_node = h
        .runtime
        .ctx
        .window(wid)
        .unwrap()
        .tree
        .find_by_key("sidebar")
        .unwrap();
    let csd_y = h
        .runtime
        .ctx
        .window(wid)
        .unwrap()
        .tree
        .bounds(body_node)
        .unwrap()
        .y;
    assert!(csd_y >= 34, "expected CSD titlebar offset, got {csd_y}");
    h.runtime
        .dispatch_event(wid, UiEvent::WindowDecorationChanged(true));
    h.render();
    let ssd_y = h
        .runtime
        .ctx
        .window(wid)
        .unwrap()
        .tree
        .bounds(body_node)
        .unwrap()
        .y;
    assert!(
        ssd_y < csd_y,
        "SSD mode must eliminate duplicate client titlebar (csd={csd_y}, ssd={ssd_y})"
    );

    // CSD close pill emits "window.close" and closes the standalone window cleanly.
    h.runtime
        .dispatch_event(wid, UiEvent::WindowDecorationChanged(false));
    h.runtime
        .app
        .core
        .borrow_mut()
        .settings
        .titlebar_buttons_side = TitlebarSide::Left;
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    h.render();
    let close_pt = Point { x: 21, y: 18 };
    h.send(UiEvent::PointerDown {
        pos: close_pt,
        button: dl_kit::sdk::events::PointerButton::Primary,
        kind: PointerKind::Mouse,
        click_count: 1,
        modifiers: Modifiers::default(),
    });
    h.send(UiEvent::PointerUp {
        pos: close_pt,
        button: dl_kit::sdk::events::PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
    });
    assert!(
        h.runtime.ctx.quit_requested(),
        "clicking GlassWindow close pill must close standalone window"
    );
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn settings_persist_securely_across_restart_and_system_copy_details_work() {
    use std::os::unix::fs::PermissionsExt;

    let d = temp_dir("persist_restart");
    {
        let mut h = TestHarness::new(SettingsRuntimeApp::new(d.clone()), Size::new(1080, 680));
        {
            let mut c = h.runtime.app.core.borrow_mut();
            c.settings.titlebar_buttons_side = TitlebarSide::Right;
            c.settings.accent = AccentColor::Purple;
            c.settings.glass_blur_pct = 46;
            c.settings.glass_opacity_pct = 31;
            c.settings.scale_override = DisplayScaleOverride::Auto.id();
            c.save("Saved");
        }
        let wid = h.runtime.ctx.active_window().unwrap();
        // Verify System page Copy System Info & Technical Details toggle.
        h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &CommandId::new(crate::app::CMD_COPY_SYSINFO),
        );
        let clip = h
            .runtime
            .ctx
            .services
            .clipboard
            .read_text()
            .unwrap()
            .unwrap_or_default();
        assert!(clip.contains("DLDesktop v"));
        assert!(clip.contains("InfidelRahul/DLDesktop"));
        h.runtime.app.on_command(
            &mut h.runtime.ctx,
            wid,
            &CommandId::new(crate::app::CMD_TOGGLE_SYS_DETAILS),
        );
        assert!(h.runtime.ctx.window(wid).unwrap().tree.is_visible(
            h.runtime
                .ctx
                .window(wid)
                .unwrap()
                .tree
                .find_by_key("system_details_label")
                .unwrap()
        ));
    }

    // Verify 0600 file permissions and full restart survival.
    let cfg_path = d.join("appearance.toml");
    let mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "appearance.toml must be user-only 0600");

    let h2 = TestHarness::new(SettingsRuntimeApp::new(d.clone()), Size::new(1080, 680));
    let s2 = &h2.runtime.app.core.borrow().settings;
    assert_eq!(s2.titlebar_buttons_side, TitlebarSide::Right);
    assert_eq!(s2.accent, AccentColor::Purple);
    assert_eq!(s2.glass_blur_pct, 46);
    assert_eq!(s2.glass_opacity_pct, 31);
    assert_eq!(s2.scale_override, DisplayScaleOverride::Auto.id());
    let _ = fs::remove_dir_all(&d);
}

#[test]
#[ignore = "exports refinement verification PNG/PPM screenshots to DL_SNAP_DIR"]
fn export_settings_refinement_snaps() {
    let out_dir = std::env::var_os("DL_SNAP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/settings-refinement"));
    let _ = fs::create_dir_all(&out_dir);

    let save_ppm = |name: &str, h: &TestHarness<SettingsRuntimeApp>| {
        let pw = h.canvas.width();
        let ph = h.canvas.height();
        let bytes = h.canvas.as_bytes();
        let mut ppm = Vec::with_capacity(32 + pw * ph * 3);
        ppm.extend_from_slice(format!("P6\n{pw} {ph}\n255\n").as_bytes());
        for px in bytes.as_chunks::<4>().0 {
            ppm.push(px[2]);
            ppm.push(px[1]);
            ppm.push(px[0]);
        }
        fs::write(out_dir.join(name), ppm).unwrap();
    };

    // 0. Default Light (1080x680, Left controls, single compact header, zero dead footer)
    let d0 = temp_dir("ref_0");
    let mut h0 = TestHarness::new(SettingsRuntimeApp::new(d0.clone()), Size::new(1080, 680));
    h0.runtime.app.core.borrow_mut().settings.theme_pref = ThemePref::Light;
    h0.runtime.app.sync_ui(&mut h0.runtime.ctx);
    h0.render();
    save_ppm("ref_0_default_light_1080x680.ppm", &h0);
    let _ = fs::remove_dir_all(&d0);

    // 1. Default Dark (1080x680, Left controls)
    let d1 = temp_dir("ref_1");
    let mut h1 = TestHarness::new(SettingsRuntimeApp::new(d1.clone()), Size::new(1080, 680));
    h1.runtime.app.sync_ui(&mut h1.runtime.ctx);
    h1.render();
    save_ppm("ref_1_default_dark_1080x680.ppm", &h1);
    let _ = fs::remove_dir_all(&d1);

    // 2. Right window controls (1080x680 Light)
    let d2 = temp_dir("ref_2");
    let mut h2 = TestHarness::new(SettingsRuntimeApp::new(d2.clone()), Size::new(1080, 680));
    {
        let mut c = h2.runtime.app.core.borrow_mut();
        c.settings.theme_pref = ThemePref::Light;
        c.settings.titlebar_buttons_side = TitlebarSide::Right;
    }
    h2.runtime.app.sync_ui(&mut h2.runtime.ctx);
    h2.render();
    save_ppm("ref_2_right_controls_1080x680.ppm", &h2);
    let _ = fs::remove_dir_all(&d2);

    // 3. SSD mode (compositor owns decorations -> zero duplicate titlebar/buttons)
    let d3 = temp_dir("ref_3");
    let mut h3 = TestHarness::new(SettingsRuntimeApp::new(d3.clone()), Size::new(1080, 680));
    let wid3 = h3.runtime.ctx.active_window().unwrap();
    h3.runtime
        .dispatch_event(wid3, UiEvent::WindowDecorationChanged(true));
    h3.runtime.app.sync_ui(&mut h3.runtime.ctx);
    h3.render();
    save_ppm("ref_3_ssd_no_dup_1080x680.ppm", &h3);
    let _ = fs::remove_dir_all(&d3);

    // 4. System -> About / Hardware / Graphics & Session / Expanded Details
    let d4 = temp_dir("ref_4");
    let mut h4 = TestHarness::new(SettingsRuntimeApp::new(d4.clone()), Size::new(1080, 680));
    let wid4 = h4.runtime.ctx.active_window().unwrap();
    {
        let mut c = h4.runtime.app.core.borrow_mut();
        c.settings.theme_pref = ThemePref::Light;
        c.settings.last_category = SettingsCategory::System;
    }
    h4.runtime.app.model.borrow_mut().selected_category = SettingsCategory::System;
    h4.runtime.app.on_command(
        &mut h4.runtime.ctx,
        wid4,
        &CommandId::new(crate::app::CMD_TOGGLE_SYS_DETAILS),
    );
    h4.runtime.app.sync_ui(&mut h4.runtime.ctx);
    h4.render();
    save_ppm("ref_4_system_about_1080x680.ppm", &h4);
    let _ = fs::remove_dir_all(&d4);

    // 5. Ultrawide 3168x1440 @ 2.0x (1584x720 logical)
    let d5 = temp_dir("ref_5");
    let mut h5 = TestHarness::new(SettingsRuntimeApp::new(d5.clone()), Size::new(1584, 720));
    h5.runtime.app.core.borrow_mut().settings.theme_pref = ThemePref::Light;
    h5.runtime.app.sync_ui(&mut h5.runtime.ctx);
    h5.runtime.app.on_tick(&mut h5.runtime.ctx, 16.0);
    let _ = h5.render_at_scale_120(240);
    save_ppm("ref_5_ultrawide_3168x1440.ppm", &h5);
    let _ = fs::remove_dir_all(&d5);

    // 6. Narrow portrait 1080x2400 @ 2.0x (540x1200 logical)
    let d6 = temp_dir("ref_6");
    let mut h6 = TestHarness::new(SettingsRuntimeApp::new(d6.clone()), Size::new(540, 1200));
    h6.runtime.app.core.borrow_mut().settings.theme_pref = ThemePref::Light;
    h6.runtime.app.sync_ui(&mut h6.runtime.ctx);
    h6.runtime.app.on_tick(&mut h6.runtime.ctx, 16.0);
    let _ = h6.render_at_scale_120(240);
    save_ppm("ref_6_portrait_540x1200.ppm", &h6);
    let _ = fs::remove_dir_all(&d6);
}

#[test]
#[ignore = "exports PNG/PPM screenshots for remaining Settings categories to DL_SNAP_DIR"]
fn export_all_categories_snaps() {
    let out_dir = std::env::var_os("DL_SNAP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/settings-categories"));
    let _ = fs::create_dir_all(&out_dir);

    let save_ppm = |name: &str, h: &TestHarness<SettingsRuntimeApp>| {
        let pw = h.canvas.width();
        let ph = h.canvas.height();
        let bytes = h.canvas.as_bytes();
        let mut ppm = Vec::with_capacity(32 + pw * ph * 3);
        ppm.extend_from_slice(format!("P6\n{pw} {ph}\n255\n").as_bytes());
        for px in bytes.as_chunks::<4>().0 {
            ppm.push(px[2]);
            ppm.push(px[1]);
            ppm.push(px[0]);
        }
        fs::write(out_dir.join(name), ppm).unwrap();
    };

    for cat in [
        SettingsCategory::Desktop,
        SettingsCategory::Dock,
        SettingsCategory::TopBar,
        SettingsCategory::Windows,
        SettingsCategory::Display,
        SettingsCategory::Input,
        SettingsCategory::Gestures,
        SettingsCategory::Notifications,
        SettingsCategory::Sound,
        SettingsCategory::Network,
        SettingsCategory::Power,
        SettingsCategory::Applications,
        SettingsCategory::UsersSecurity,
        SettingsCategory::Accessibility,
    ] {
        let d = temp_dir(&format!("cat_{}", cat.as_key()));
        let mut h = TestHarness::new(SettingsRuntimeApp::new(d.clone()), Size::new(1080, 680));
        {
            let mut c = h.runtime.app.core.borrow_mut();
            c.settings.theme_pref = ThemePref::Light;
            c.settings.last_category = cat;
        }
        h.runtime.app.model.borrow_mut().selected_category = cat;
        h.runtime.app.sync_ui(&mut h.runtime.ctx);
        h.render();
        save_ppm(&format!("cat_{}.ppm", cat.as_key()), &h);
        let _ = fs::remove_dir_all(&d);
    }
}
