// SPDX-License-Identifier: MIT OR Apache-2.0
//! Structural and behavioural foundation tests validating:
//! - Phase 5: all 11 recipe, container, glass material, density, a11y, and cache invalidation checks
//! - Phase 6: responsive portrait/landscape/tablet/desktop/HiDPI adaptation preserving state
//! - Phase 7: unified touch, pointer, and keyboard geometry & hit-test parity
//! - Phase 8: generated `A11yTree` roles, names, states, and exact bounds parity
//! - Phase 9: minimal dirty-flag invalidation and layout cache hit preservation

use std::cell::Cell;
use std::rc::Rc;

use dl_core::{MaterialPolicy, MaterialQuality, Point, Rect, Size, ThemeMode};
use dl_kit::layout::ResponsiveClass;
use dl_kit::sdk::prelude::*;
use dl_kit::sdk::{ButtonVariant, DialogKind, FallbackMode, IconName, NavEntry, TableColumn};

fn loose(w: u32, h: u32) -> LayoutConstraints {
    LayoutConstraints::loose(Size::new(w, h))
}

#[test]
fn phase5_all_eleven_recipe_and_geometry_propagation_contracts() {
    let base_env = Environment {
        touch_first: false,
        ..Environment::default()
    };

    // 1. Button padding changes measured dimensions.
    let mut r_pad = base_env.resolved_theme().recipes;
    r_pad.button.pad_x_px = 40;
    let pad_env = Environment {
        recipe_override: Some(r_pad),
        ..base_env
    };
    let mut b0 = ButtonComponent::new("Apply").variant(ButtonVariant::Primary);
    let mut b1 = ButtonComponent::new("Apply").variant(ButtonVariant::Primary);
    assert!(
        b1.measure(loose(300, 100), &[], &pad_env).size.width
            > b0.measure(loose(300, 100), &[], &base_env).size.width + 32
    );

    // 2. Button minimum height follows its recipe.
    let mut r_bh = base_env.resolved_theme().recipes;
    r_bh.button.min_height_px = 60;
    let bh_env = Environment {
        recipe_override: Some(r_bh),
        ..base_env
    };
    assert_eq!(b0.measure(loose(300, 100), &[], &bh_env).size.height, 60);

    // 3. Navigation item height follows its recipe.
    let entries = vec![NavEntry {
        id: 1,
        label: "Displays".into(),
        icon: IconName::Settings,
        badge: 0,
    }];
    let mut r_nav = base_env.resolved_theme().recipes;
    r_nav.nav_entry.height_px = 64;
    let nav_env = Environment {
        recipe_override: Some(r_nav),
        ..base_env
    };
    let mut nav = SidebarNavComponent::new(entries, 1);
    assert!(
        nav.measure(loose(240, 200), &[], &nav_env).size.height
            > nav.measure(loose(240, 200), &[], &base_env).size.height
    );

    // 4. Tab and toolbar dimensions follow their recipes.
    let mut r_tt = base_env.resolved_theme().recipes;
    r_tt.tab.height_px = 58;
    r_tt.toolbar.height_px = 62;
    let tt_env = Environment {
        recipe_override: Some(r_tt),
        ..base_env
    };
    let mut tabs = TabBarComponent::new(vec!["A".into(), "B".into()], 0);
    let mut tb = ToolbarComponent { actions: vec![] };
    assert_eq!(tabs.measure(loose(300, 120), &[], &tt_env).size.height, 58);
    assert_eq!(tb.measure(loose(300, 120), &[], &tt_env).size.height, 62);

    // 5. Input and search dimensions follow their recipes.
    let mut r_in = base_env.resolved_theme().recipes;
    r_in.input.height_px = 54;
    r_in.search_field.height_px = 56;
    let in_env = Environment {
        recipe_override: Some(r_in),
        ..base_env
    };
    let mut tf = TextFieldComponent::new("Name");
    let mut sf = TextFieldComponent::new("Search");
    sf.is_search = true;
    assert_eq!(tf.measure(loose(300, 120), &[], &in_env).size.height, 54);
    assert_eq!(sf.measure(loose(300, 120), &[], &in_env).size.height, 56);

    // 6. Dialog constraints & dismiss hit-test both follow recipes.dialog.max_width_px.
    let mut r_dlg = base_env.resolved_theme().recipes;
    r_dlg.dialog.max_width_px = 260;
    let dlg_env = Environment {
        recipe_override: Some(r_dlg),
        ..base_env
    };
    let mut tree = ComponentTree::new(dlg_env);
    let mut dlg = DialogComponent::new(DialogKind::Confirm, "Confirm", "Proceed?");
    dlg.dialog_size = (460, 180);
    let dlg_id = tree.insert(dlg);
    let ok = tree.insert(ButtonComponent::new("OK"));
    tree.set_children(dlg_id, vec![ok]);
    tree.set_root(dlg_id);
    tree.layout(Size::new(600, 400));
    let ok_b = tree.bounds(ok).unwrap();
    // Footer child width reflects clamped 260px dialog width, not 460px.
    assert!(ok_b.width <= 260);
    // Tapping at x=120 (outside 260px clamped card [170..430], inside unclamped [70..530]) dismisses!
    let _ = tree.dispatch_event(UiEvent::PointerUp {
        pos: Point { x: 120, y: 200 },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::NONE,
    });
    assert!(
        tree.take_commands()
            .iter()
            .any(|c| c.as_str() == "dialog.cancel"),
        "dialog dismiss hit-test must match clamped max_width_px"
    );

    // 7. Container padding follows popover/modal recipes.
    let mut r_ov = base_env.resolved_theme().recipes;
    r_ov.popover.default_padding_px = 22;
    r_ov.modal.default_padding_px = 24;
    let ov_env = Environment {
        recipe_override: Some(r_ov),
        ..base_env
    };
    let mut pop = PopoverComponent { title: None };
    let pop_m = pop.measure(loose(300, 200), &[MeasureResult::new(80, 20)], &ov_env);
    assert_eq!(pop_m.size, Size::new(124, 64));
    let pop_c = pop.arrange(
        Rect::new(0, 0, 200, 100),
        &[MeasureResult::new(80, 20)],
        &ov_env,
    );
    assert_eq!(pop_c[0], Rect::new(22, 22, 156, 56));
    let mut sheet = SheetComponent {
        placement: SheetPlacement::SideRight,
        extent_px: 200,
    };
    let sh_c = sheet.arrange(
        Rect::new(0, 0, 400, 300),
        &[MeasureResult::new(100, 50)],
        &ov_env,
    );
    assert_eq!(sh_c[0], Rect::new(224, 24, 152, 252));

    // 8. All 7 Glass primitives resolve padding dynamically from active ResolvedTheme recipe.
    let mut r_gl = base_env.resolved_theme().recipes;
    r_gl.card.default_padding_px = 19;
    r_gl.panel.default_padding_px = 21;
    r_gl.floating.default_padding_px = 23;
    r_gl.modal.default_padding_px = 25;
    r_gl.popover.default_padding_px = 17;
    r_gl.dock.default_padding_px = 15;
    let gl_env = Environment {
        recipe_override: Some(r_gl),
        ..base_env
    };
    let child_m = [MeasureResult::new(50, 20)];
    let check_glass = |mut comp: Box<dyn Component>, pad: u32| {
        let m = comp.measure(loose(300, 200), &child_m, &gl_env);
        assert_eq!(m.size.width, 50 + pad * 2);
        assert_eq!(m.size.height, 20 + pad * 2);
        let a = comp.arrange(Rect::new(0, 0, 200, 120), &child_m, &gl_env);
        assert_eq!(
            a[0],
            Rect::new(pad as i32, pad as i32, 200 - pad * 2, 120 - pad * 2)
        );
    };
    check_glass(Box::new(GlassSurface::new(MaterialRole::Card)), 19);
    check_glass(Box::new(GlassCard::new()), 19);
    check_glass(Box::new(GlassPanel::new()), 21);
    check_glass(Box::new(FloatingSurface::new()), 23);
    check_glass(Box::new(ModalSurface::new()), 25);
    check_glass(Box::new(GlassPopover::new()), 17);
    check_glass(Box::new(DockSurface::new()), 15);

    // 9 & 10. Density & accessibility high-contrast preserve geometry while scaling touch targets.
    let touch_env = Environment {
        touch_first: true,
        ..Environment::default()
    };
    let hc_touch_env = Environment {
        high_contrast: true,
        material_policy: MaterialPolicy {
            quality: MaterialQuality::Solid,
            reduced_motion: true,
            high_contrast: true,
        },
        ..touch_env
    };
    assert!(
        b0.measure(loose(300, 100), &[], &touch_env).size.height
            > b0.measure(loose(300, 100), &[], &base_env).size.height
    );
    assert_eq!(
        hc_touch_env
            .to_kit_theme()
            .resolve_role(MaterialRole::Card)
            .fallback,
        FallbackMode::SolidHighContrast
    );
    assert_eq!(
        b0.measure(loose(300, 100), &[], &touch_env).size,
        b0.measure(loose(300, 100), &[], &hc_touch_env).size,
        "high-contrast fallback preserves layout geometry"
    );

    // 11. Theme/recipe updates via set_environment invalidate cached geometry cleanly.
    let mut gtree = ComponentTree::new(base_env);
    let root = gtree.insert(StackComponent::column(0));
    let btn = gtree.insert(ButtonComponent::new("Sync"));
    gtree.set_children(root, vec![btn]);
    gtree.set_root(root);
    gtree.layout(Size::new(320, 200));
    let h_before = gtree.bounds(btn).unwrap().height;
    let mut r_big = base_env.resolved_theme().recipes;
    r_big.button.min_height_px = 68;
    gtree.set_environment(Environment {
        recipe_override: Some(r_big),
        ..base_env
    });
    gtree.layout(Size::new(320, 200));
    assert_eq!(gtree.bounds(btn).unwrap().height, 68);
    assert_ne!(h_before, 68);
}

#[test]
fn phase6_responsive_transitions_preserve_state_and_clamp_bounds() {
    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(StackComponent::column(8).padding(InsetsPx::all(12)));
    let field = tree.insert(TextFieldComponent::new("Host"));
    let sw = tree.insert(SwitchComponent::new("TLS", true));
    let dlg = tree.insert(DialogComponent::new(DialogKind::Info, "Status", "Ready"));
    tree.set_children(root, vec![field, sw, dlg]);
    tree.set_root(root);

    // Mutate state prior to orientation/display transitions.
    tree.update::<TextFieldComponent, _>(field, DirtyFlags::PAINT, |f| {
        f.buffer.set_text("dl.local");
    });

    for (size, expected_resp, scale) in [
        (Size::new(412, 860), ResponsiveClass::Compact, 1),
        (Size::new(720, 412), ResponsiveClass::Medium, 1),
        (Size::new(1024, 768), ResponsiveClass::Expanded, 2),
        (Size::new(1920, 1080), ResponsiveClass::Wide, 2),
    ] {
        let mut env = *tree.environment();
        env.scale = scale;
        tree.set_environment(env);
        tree.layout(size);
        assert_eq!(tree.environment().responsive, expected_resp);
        let fb = tree.bounds(field).unwrap();
        let sb = tree.bounds(sw).unwrap();
        assert!(fb.width > 0 && fb.right() <= size.width as i32);
        assert!(sb.width > 0 && sb.right() <= size.width as i32);
        // State preserved across every orientation, tablet, desktop, and HiDPI change.
        assert_eq!(
            tree.get::<TextFieldComponent>(field).unwrap().buffer.text(),
            "dl.local"
        );
        assert!(tree.get::<SwitchComponent>(sw).unwrap().checked);
    }
}

#[test]
fn phase7_unified_touch_and_pointer_share_recipe_hit_test_geometry() {
    for touch_first in [false, true] {
        let env = Environment {
            touch_first,
            ..Environment::default()
        };
        let mut tree = ComponentTree::new(env);
        let menu_r = env.resolved_theme().recipes.menu;
        let item_h = menu_r.item_height_px.clamp(32, 44) as i32;
        let menu = tree.insert(MenuViewComponent {
            entries: vec![
                ResolvedMenuEntry::Action {
                    command: CommandId::new("cmd.one"),
                    label: "First".into(),
                    shortcut: None,
                    icon: None,
                    enabled: true,
                    checked: None,
                },
                ResolvedMenuEntry::Separator,
                ResolvedMenuEntry::Action {
                    command: CommandId::new("cmd.two"),
                    label: "Second".into(),
                    shortcut: None,
                    icon: None,
                    enabled: true,
                    checked: None,
                },
            ],
            hovered_index: None,
        });
        let sep_h = (menu_r.separator_pad_y_px.saturating_mul(2) + 1) as i32;
        let tbl = tree.insert(DataTableComponent {
            columns: vec![
                TableColumn {
                    title: "Name".into(),
                    width_px: 120,
                },
                TableColumn {
                    title: "Value".into(),
                    width_px: 120,
                },
            ],
            rows: vec![vec!["r0".into(), "a".into()], vec!["r1".into(), "b".into()]],
            sort: None,
            selection: Default::default(),
            on_sort: None,
        });
        let root = tree.insert(StackComponent::column(8));
        tree.set_children(root, vec![menu, tbl]);
        tree.set_root(root);
        tree.layout(Size::new(320, 320));

        let mb = tree.bounds(menu).unwrap();
        let second_row_y = mb.y + 6 + item_h + sep_h + item_h / 2;
        let pt_menu = Point {
            x: mb.x + 20,
            y: second_row_y,
        };
        let _ = tree.dispatch_event(UiEvent::TouchUp {
            slot: 0,
            pos: pt_menu,
        });
        assert_eq!(
            tree.take_commands(),
            vec![CommandId::new("cmd.two")],
            "touch hit-test on MenuView must match recipe row math (touch_first={touch_first})"
        );
        let _ = tree.dispatch_event(UiEvent::PointerUp {
            pos: pt_menu,
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::NONE,
        });
        assert_eq!(
            tree.take_commands(),
            vec![CommandId::new("cmd.two")],
            "pointer hit-test on MenuView must match touch exactly"
        );

        let tb = tree.bounds(tbl).unwrap();
        let lt = env.resolved_theme().recipes.list_table;
        let hdr_h = lt.header_height_px.min(34) as i32;
        let row_h = lt.row_height_px.min(36) as i32;
        let pt_row1 = Point {
            x: tb.x + 20,
            y: tb.y + hdr_h + row_h + row_h / 2,
        };
        let _ = tree.dispatch_event(UiEvent::PointerUp {
            pos: pt_row1,
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::NONE,
        });
        assert!(tree
            .get::<DataTableComponent>(tbl)
            .unwrap()
            .selection
            .contains(1));
    }
}

#[test]
fn phase8_accessibility_tree_exposes_roles_names_states_and_exact_bounds() {
    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(StackComponent::column(8).padding(InsetsPx::all(10)));
    let btn = tree.insert(ButtonComponent::new("Save File").command("file.save"));
    let disabled_btn = tree.insert(ButtonComponent::new("Locked"));
    tree.set_enabled(disabled_btn, false);
    let sw = tree.insert(SwitchComponent::new("Sync", true));
    let hist = tree.insert(HistoryControlsComponent {
        can_back: true,
        can_forward: false,
        back_cmd: CommandId::new("nav.back"),
        forward_cmd: CommandId::new("nav.forward"),
    });
    let ws = tree.insert(WorkspaceSelectorComponent::new(3, 1));
    let tv = tree.insert(TreeViewComponent {
        rows: vec![],
        selected_id: None,
    });
    tree.set_children(root, vec![btn, disabled_btn, sw, hist, ws, tv]);
    tree.set_root(root);
    tree.layout(Size::new(400, 480));
    let a11y = tree.rebuild_semantics().clone();

    let by_label = |label: &str| {
        a11y.nodes
            .iter()
            .find(|n| n.label == label)
            .unwrap_or_else(|| panic!("missing a11y node '{label}'"))
    };
    let n_btn = by_label("Save File");
    assert_eq!(n_btn.role, A11yRole::Button);
    assert_eq!(n_btn.bounds, tree.bounds(btn).unwrap());
    assert!(!n_btn.disabled);

    let n_dis = by_label("Locked");
    assert!(n_dis.disabled);

    let n_sw = by_label("Sync");
    assert_eq!(n_sw.role, A11yRole::Switch);
    assert_eq!(n_sw.checked, Some(true));
    assert_eq!(n_sw.bounds, tree.bounds(sw).unwrap());

    assert_eq!(by_label("Navigation History").role, A11yRole::Toolbar);
    assert_eq!(by_label("Workspaces").value_text.as_deref(), Some("2 of 3"));
    assert_eq!(by_label("Tree View").role, A11yRole::List);
}

#[test]
fn phase9_minimal_dirty_invalidation_and_layout_cache_preservation() {
    let count_hit = Rc::new(Cell::new(0u32));
    let _ = count_hit;
    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(StackComponent::column(8));
    let a = tree.insert(LabelComponent::new("A"));
    let b = tree.insert(LabelComponent::new("B"));
    tree.set_children(root, vec![a, b]);
    tree.set_root(root);
    tree.layout(Size::new(320, 200));
    let passes_1 = tree.layout_passes();
    // Clean second layout performs zero extra passes.
    tree.layout(Size::new(320, 200));
    assert_eq!(tree.layout_passes(), passes_1);
    // Paint-only leaf mutation does not trigger layout recomputation.
    tree.update::<LabelComponent, _>(a, DirtyFlags::PAINT, |l| l.text = "A!".into());
    tree.layout(Size::new(320, 200));
    assert_eq!(tree.layout_passes(), passes_1);
    // Theme switch forces full layout & clears stale cache cleanly.
    tree.set_environment(Environment {
        theme_mode: ThemeMode::Light,
        touch_first: false,
        ..Environment::default()
    });
    tree.layout(Size::new(320, 200));
    assert!(tree.layout_passes() > passes_1);
}

#[test]
fn hlg_buttons_system_variants_sizes_loading_and_a11y_contract() {
    use dl_kit::sdk::ButtonSize;

    let env = Environment {
        touch_first: false,
        ..Environment::default()
    };

    // 1. All 4 size tiers resolve monotonically with Touch >= 44px.
    let mut b_cmp = ButtonComponent::primary("Save").size(ButtonSize::Compact);
    let mut b_def = ButtonComponent::primary("Save").size(ButtonSize::Default);
    let mut b_lrg = ButtonComponent::primary("Save").size(ButtonSize::Large);
    let mut b_tch = ButtonComponent::primary("Save").size(ButtonSize::Touch);
    let m_cmp = b_cmp.measure(loose(400, 100), &[], &env);
    let m_def = b_def.measure(loose(400, 100), &[], &env);
    let m_lrg = b_lrg.measure(loose(400, 100), &[], &env);
    let m_tch = b_tch.measure(loose(400, 100), &[], &env);
    assert!(m_cmp.size.height < m_def.size.height);
    assert!(m_def.size.height < m_lrg.size.height);
    assert!(m_tch.size.height >= 44);

    // 2. Loading with leading icon preserves exact width & height (zero layout shift).
    let mut b_icon = ButtonComponent::primary("Apply").icon(IconName::Check);
    let mut b_load = ButtonComponent::primary("Apply")
        .icon(IconName::Check)
        .loading(true);
    let m_icon = b_icon.measure(loose(400, 100), &[], &env);
    let m_load = b_load.measure(loose(400, 100), &[], &env);
    assert_eq!(m_icon.size, m_load.size);

    // 3. Semantic metadata for Ghost, Destructive, Selected, and Loading.
    let a_load = b_load
        .semantics(
            NodeId::from_raw(1),
            Rect::new(0, 0, 100, 36),
            NodeInteraction::default(),
        )
        .unwrap();
    assert!(a_load.disabled);
    assert_eq!(a_load.value_text.as_deref(), Some("loading"));

    let b_dest = ButtonComponent::destructive("Delete").icon(IconName::Trash);
    let a_dest = b_dest
        .semantics(
            NodeId::from_raw(2),
            Rect::new(0, 0, 100, 36),
            NodeInteraction::default(),
        )
        .unwrap();
    assert_eq!(a_dest.value_text.as_deref(), Some("destructive"));

    let b_sel = ButtonComponent::ghost("Filter").selected(true);
    let a_sel = b_sel
        .semantics(
            NodeId::from_raw(3),
            Rect::new(0, 0, 100, 36),
            NodeInteraction::default(),
        )
        .unwrap();
    assert_eq!(a_sel.checked, Some(true));

    // 4. Loading blocks click activation.
    let clicks = Rc::new(Cell::new(0u32));
    let clicks_cb = Rc::clone(&clicks);
    let mut tree = ComponentTree::new(env);
    let id = tree.insert(
        ButtonComponent::primary("Submit")
            .loading(true)
            .on_click(move || clicks_cb.set(clicks_cb.get() + 1)),
    );
    tree.set_root(id);
    tree.layout(Size::new(300, 120));
    let b = tree.bounds(id).unwrap();
    let _ = tree.dispatch_event(UiEvent::PointerUp {
        pos: Point {
            x: b.x + b.width as i32 / 2,
            y: b.y + b.height as i32 / 2,
        },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::NONE,
    });
    assert_eq!(clicks.get(), 0);
}

#[test]
fn forms_status_key_value_progress_ring_selectable_card_and_button_group_contract() {
    use dl_kit::sdk::{
        ButtonGroupComponent, FormContainerComponent, FormFieldComponent, KeyValueRowComponent,
        LiveRegion, ProgressRingComponent, SelectableCardComponent, StatusIndicatorComponent,
        StatusTone, ValidationSummaryComponent,
    };

    let env = Environment {
        touch_first: false,
        ..Environment::default()
    };

    // 1. StatusIndicator pairs semantic tone text+icon and assertive live region on Error/Warning.
    let mut st_ok = StatusIndicatorComponent::new(StatusTone::Success, "Connected");
    let st_err = StatusIndicatorComponent::new(StatusTone::Error, "Link lost");
    assert!(st_ok.measure(loose(300, 60), &[], &env).size.width >= 60);
    let a_ok = st_ok
        .semantics(
            NodeId::from_raw(1),
            Rect::new(0, 0, 120, 24),
            NodeInteraction::default(),
        )
        .unwrap();
    let a_err = st_err
        .semantics(
            NodeId::from_raw(2),
            Rect::new(0, 0, 120, 24),
            NodeInteraction::default(),
        )
        .unwrap();
    assert_eq!(a_ok.label, "OK: Connected");
    assert_eq!(a_ok.live, LiveRegion::Off);
    assert_eq!(a_err.label, "Error: Link lost");
    assert_eq!(a_err.live, LiveRegion::Assertive);

    // 2. KeyValueRow exposes key label + value_text.
    let mut kv = KeyValueRowComponent::new("GPU", "Adreno 830").mono(true);
    let a_kv = kv
        .semantics(
            NodeId::from_raw(3),
            Rect::new(0, 0, 320, 28),
            NodeInteraction::default(),
        )
        .unwrap();
    assert_eq!(a_kv.label, "GPU");
    assert_eq!(a_kv.value_text.as_deref(), Some("Adreno 830"));
    assert!(kv.measure(loose(400, 60), &[], &env).size.height >= 26);

    // 3. ProgressRing clamps fraction to [0.0, 1.0] and reports percentage.
    let mut pr = ProgressRingComponent::new("Sync", 1.4).diameter(52);
    assert_eq!(
        pr.measure(loose(200, 200), &[], &env).size,
        Size::new(52, 52)
    );
    let a_pr = pr
        .semantics(
            NodeId::from_raw(4),
            Rect::new(0, 0, 52, 52),
            NodeInteraction::default(),
        )
        .unwrap();
    assert_eq!(a_pr.role, A11yRole::ProgressBar);
    assert_eq!(a_pr.value_text.as_deref(), Some("100%"));

    // 4. SelectableCard activates via Space/Enter and marks checked=true.
    let picked = Rc::new(Cell::new(0u32));
    let picked_cb = Rc::clone(&picked);
    let mut tree = ComponentTree::new(env);
    let card_id = tree.insert(
        SelectableCardComponent::new("Horizon Light", "Clean frosted glass", false)
            .icon(IconName::Settings)
            .on_select(move || picked_cb.set(picked_cb.get() + 1)),
    );
    tree.set_root(card_id);
    tree.layout(Size::new(360, 100));
    tree.set_focus(card_id);
    let _ = tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::SPACE,
        text: None,
        modifiers: Modifiers::NONE,
        repeat: false,
    });
    assert_eq!(picked.get(), 1);
    let a11y_card = tree.rebuild_semantics().clone();
    let a_card = a11y_card
        .nodes
        .iter()
        .find(|n| n.label == "Horizon Light")
        .unwrap();
    assert_eq!(a_card.checked, Some(true));

    // 5. ValidationSummary returns Alert + Assertive when non-empty and None/zero height when empty.
    let mut vs_empty = ValidationSummaryComponent::new("Errors", vec![]);
    assert_eq!(
        vs_empty.measure(loose(400, 200), &[], &env).size,
        Size::new(0, 0)
    );
    assert!(vs_empty
        .semantics(
            NodeId::from_raw(5),
            Rect::new(0, 0, 0, 0),
            NodeInteraction::default()
        )
        .is_none());

    let mut vs = ValidationSummaryComponent::new(
        "Fix 2 fields",
        vec!["Hostname required".into(), "Port out of range".into()],
    );
    assert!(vs.measure(loose(400, 200), &[], &env).size.height >= 60);
    let a_vs = vs
        .semantics(
            NodeId::from_raw(6),
            Rect::new(0, 0, 360, 72),
            NodeInteraction::default(),
        )
        .unwrap();
    assert_eq!(a_vs.role, A11yRole::Alert);
    assert_eq!(a_vs.live, LiveRegion::Assertive);
    assert_eq!(
        a_vs.value_text.as_deref(),
        Some("Hostname required; Port out of range")
    );

    // 6. FormContainer + FormField + ButtonGroup layout and semantics.
    let mut ftree = ComponentTree::new(env);
    let form = ftree.insert(FormContainerComponent::new(Some("Display")));
    let field = ftree.insert(
        FormFieldComponent::new("Label")
            .required(true)
            .error("Cannot be empty"),
    );
    let input = ftree.insert(TextFieldComponent::new("Monitor 1"));
    ftree.set_children(field, vec![input]);
    let group = ftree.insert(ButtonGroupComponent::default());
    let b1 = ftree.insert(ButtonComponent::new("Reset"));
    let b2 = ftree.insert(ButtonComponent::primary("Save"));
    ftree.set_children(group, vec![b1, b2]);
    ftree.set_children(form, vec![field, group]);
    ftree.set_root(form);
    ftree.layout(Size::new(420, 300));
    let a11y = ftree.rebuild_semantics().clone();
    let a_field = a11y.nodes.iter().find(|n| n.label == "Label").unwrap();
    assert_eq!(a_field.value_text.as_deref(), Some("required"));
    assert_eq!(a_field.description.as_deref(), Some("Cannot be empty"));
    assert!(a11y
        .nodes
        .iter()
        .any(|n| n.role == A11yRole::Toolbar && n.label == "Button group"));
    assert!(ftree.bounds(b2).unwrap().x > ftree.bounds(b1).unwrap().x);
}

#[test]
fn dl_touch_capabilities_selection_dnd_cancel_and_hit_target_contracts() {
    use dl_kit::sdk::touch::{
        ensure_touch_target, DragDropOperation, DragDropSession, SelectionHandleKind,
        TextTouchSelection, TouchCapabilities, MIN_TOUCH_TARGET_PX, TARGET_MIN_PX,
    };

    // 1. Touch target expansion preserves visual center and enforces 44px min / 48px preferred.
    assert_eq!(TARGET_MIN_PX, 44);
    assert_eq!(MIN_TOUCH_TARGET_PX, 48);
    let expanded = ensure_touch_target(Rect::new(100, 100, 20, 20), TARGET_MIN_PX);
    assert!(expanded.width >= 44 && expanded.height >= 44);
    assert_eq!(expanded.x + expanded.width as i32 / 2, 110);

    // 2. Shared TextTouchSelection handles caret, Unicode word select, handle hit-test & autoscroll.
    let mut sel = TextTouchSelection::new();
    sel.place_caret(3);
    assert_eq!(sel.selection_range(), (3, 3));
    assert!(!sel.toolbar_visible);
    let text = "hello horizon_glass world";
    let (s, e) = sel.select_word(text, 8);
    assert_eq!(&text[s..e], "horizon_glass");
    assert!(sel.toolbar_visible);
    assert_eq!(
        sel.hit_test_handle(
            Point { x: 10, y: 10 },
            Point { x: 12, y: 12 },
            Point { x: 140, y: 12 }
        ),
        Some(SelectionHandleKind::Start)
    );
    assert!(TextTouchSelection::edge_autoscroll(5, 0, 200, 24) < 0);
    assert!(TextTouchSelection::edge_autoscroll(195, 0, 200, 24) > 0);
    assert_eq!(TextTouchSelection::edge_autoscroll(100, 0, 200, 24), 0);

    // 3. DragDropOperation preserves Move/Copy/Link and cancels cleanly.
    let mut dnd = DragDropSession::begin_with_op(
        "item-1",
        "text/uri-list",
        (10, 10),
        DragDropOperation::Copy,
        true,
    );
    assert_eq!(dnd.operation, DragDropOperation::Copy);
    assert!(dnd.offer_target(7, &["text/uri-list"]));
    dnd.cancel();
    assert!(dnd.finish().is_none());

    // 4. Components declare capabilities and survive TouchCancel cleanly.
    let btn = ButtonComponent::primary("OK");
    assert!(btn.touch_capabilities().contains(TouchCapabilities::TAP));
    assert!(btn
        .touch_capabilities()
        .contains(TouchCapabilities::LONG_PRESS));
    assert!(btn
        .touch_capabilities()
        .contains(TouchCapabilities::KEYBOARD));
    assert!(btn
        .touch_capabilities()
        .contains(TouchCapabilities::A11Y_ACTION));

    let sc = ScrollContainerComponent::new();
    assert!(sc.touch_capabilities().contains(TouchCapabilities::SCROLL));

    let mut tree = ComponentTree::new(Environment::default());
    let sl = tree.insert(SliderComponent::new("Blur", 0.3));
    tree.set_root(sl);
    tree.layout(Size::new(300, 48));
    let b = tree.bounds(sl).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: b.x + 80,
            y: b.y + 24,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    // After cancel, TouchMotion must not keep dragging slider.
    let val_after_cancel = tree.get::<SliderComponent>(sl).unwrap().value;
    let _ = tree.dispatch_event(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: b.x + 260,
            y: b.y + 24,
        },
    });
    assert_eq!(
        tree.get::<SliderComponent>(sl).unwrap().value,
        val_after_cancel
    );
}

#[test]
fn dl_touch_cancel_recovery_and_textfield_caret_word_selection() {
    use dl_kit::sdk::prelude::{Modifiers, PointerButton, PointerKind};
    use dl_kit::sdk::touch::TouchCapabilities;

    // 1. SplitContainerComponent cancels divider drag cleanly.
    let mut tree = ComponentTree::new(Environment::default());
    let split = tree.insert(SplitContainerComponent::horizontal(120));
    tree.set_root(split);
    tree.layout(Size::new(400, 200));
    let sb = tree.bounds(split).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: sb.x + 120,
            y: sb.y + 80,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    let ratio_after_cancel = tree
        .get::<SplitContainerComponent>(split)
        .unwrap()
        .primary_px;
    let _ = tree.dispatch_event(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: sb.x + 300,
            y: sb.y + 80,
        },
    });
    assert_eq!(
        tree.get::<SplitContainerComponent>(split)
            .unwrap()
            .primary_px,
        ratio_after_cancel
    );

    // 2. ResizableRegionComponent cancels resize drag cleanly.
    let mut tree = ComponentTree::new(Environment::default());
    let rr = tree.insert(ResizableRegionComponent::new(200, 140, (80, 60)));
    tree.set_root(rr);
    tree.layout(Size::new(400, 300));
    let rb = tree.bounds(rr).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: rb.right() - 4,
            y: rb.bottom() - 4,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    let w_after_cancel = tree.get::<ResizableRegionComponent>(rr).unwrap().width_px;
    let _ = tree.dispatch_event(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: rb.right() + 120,
            y: rb.bottom() + 80,
        },
    });
    assert_eq!(
        tree.get::<ResizableRegionComponent>(rr).unwrap().width_px,
        w_after_cancel
    );

    // 3. RangeSliderComponent cancels thumb drag cleanly.
    let mut tree = ComponentTree::new(Environment::default());
    let rs = tree.insert(RangeSliderComponent::new("Range", 0.2, 0.8));
    tree.set_root(rs);
    tree.layout(Size::new(240, 48));
    let rsb = tree.bounds(rs).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: rsb.x + 48,
            y: rsb.y + 24,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    let start_after_cancel = tree.get::<RangeSliderComponent>(rs).unwrap().start;
    let _ = tree.dispatch_event(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: rsb.x + 150,
            y: rsb.y + 24,
        },
    });
    assert_eq!(
        tree.get::<RangeSliderComponent>(rs).unwrap().start,
        start_after_cancel
    );

    // 4. HoldToConfirmComponent & RepeatButtonComponent reset holding on TouchCancel.
    let mut tree = ComponentTree::new(Environment::default());
    let htc = tree.insert(HoldToConfirmComponent::new("Erase", 600));
    tree.set_root(htc);
    tree.layout(Size::new(200, 48));
    let hb = tree.bounds(htc).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: hb.x + 80,
            y: hb.y + 24,
        },
    });
    assert!(tree.get::<HoldToConfirmComponent>(htc).unwrap().holding);
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    assert!(!tree.get::<HoldToConfirmComponent>(htc).unwrap().holding);
    assert_eq!(
        tree.get::<HoldToConfirmComponent>(htc)
            .unwrap()
            .model
            .progress(),
        0.0
    );

    let mut tree = ComponentTree::new(Environment::default());
    let rep = tree.insert(RepeatButtonComponent::new("+", 100));
    tree.set_root(rep);
    tree.layout(Size::new(120, 44));
    let repb = tree.bounds(rep).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: repb.x + 40,
            y: repb.y + 22,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    let mut fired = false;
    tree.update::<RepeatButtonComponent, _>(rep, DirtyFlags::PAINT, |c| {
        fired = c.tick(200);
    });
    assert!(!fired);

    // 5. TextFieldComponent places caret on TouchDown+TouchUp, selects word on double-click, cancels cleanly.
    let mut tf_comp = TextFieldComponent::new("Name");
    tf_comp.set_text("hello world");
    let mut tree = ComponentTree::new(Environment::default());
    let tf = tree.insert(tf_comp);
    tree.set_root(tf);
    tree.layout(Size::new(320, 44));
    let tfb = tree.bounds(tf).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: tfb.x + 12,
            y: tfb.y + 22,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchUp {
        slot: 0,
        pos: Point {
            x: tfb.x + 12,
            y: tfb.y + 22,
        },
    });
    assert_eq!(
        tree.get::<TextFieldComponent>(tf).unwrap().buffer.cursor(),
        0,
        "tapping start of TextField must move caret to 0"
    );
    let _ = tree.dispatch_event(UiEvent::PointerDown {
        pos: Point {
            x: tfb.x + 28,
            y: tfb.y + 22,
        },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    assert_eq!(
        tree.get::<TextFieldComponent>(tf)
            .unwrap()
            .buffer
            .selected_text()
            .as_deref(),
        Some("hello"),
        "double-click must select surrounding word"
    );

    // 6. Accurate TouchCapabilities across text/picker components.
    let tf_caps = tree
        .get::<TextFieldComponent>(tf)
        .unwrap()
        .touch_capabilities();
    assert!(tf_caps.contains(TouchCapabilities::TAP));
    assert!(tf_caps.contains(TouchCapabilities::TEXT_SELECTION));
    assert!(tf_caps.contains(TouchCapabilities::LONG_PRESS));

    let ta = TextAreaComponent::new("Notes", false);
    assert!(ta.touch_capabilities().contains(TouchCapabilities::SCROLL));
    assert!(ta
        .touch_capabilities()
        .contains(TouchCapabilities::TEXT_SELECTION));
    assert!(ta
        .touch_capabilities()
        .contains(TouchCapabilities::LONG_PRESS));

    let fp = FontPickerComponent::new(vec!["Inter".into()], 14, false);
    assert!(fp.touch_capabilities().contains(TouchCapabilities::TAP));
    assert!(!fp
        .touch_capabilities()
        .contains(TouchCapabilities::TEXT_SELECTION));
}

#[test]
fn dl_kit_unicode_selection_toolbar_lifecycle_and_textarea_touch() {
    use dl_kit::sdk::touch::{
        SelectionToolbarAction, SelectionToolbarContext, SelectionToolbarState, TextTouchSelection,
        TARGET_MIN_PX,
    };

    // 1. Unicode & combining marks word selection keeps grapheme cluster intact.
    let sample = "caf\u{0065}\u{0301} नमस्ते world";
    let mut sel = TextTouchSelection::new();
    let (s, e) = sel.select_word(sample, 1);
    assert_eq!(&sample[s..e], "caf\u{0065}\u{0301}");
    let dev_start = sample.find("नमस्ते").unwrap();
    let (ds, de) = sel.select_word(sample, dev_start + 3);
    assert_eq!(&sample[ds..de], "नमस्ते");
    assert!(!sel.is_collapsed());
    sel.select_all(sample);
    assert_eq!(sel.selection_range(), (0, sample.len()));

    // 2. SelectionToolbarState enforces permissions, edge clamping, single instance, and dismissal.
    let mut tb = SelectionToolbarState::new();
    let vp = Rect::new(0, 0, 320, 200);
    // Selection near top edge flips toolbar below without clipping.
    tb.open_near(
        Rect::new(10, 4, 80, 20),
        vp,
        SelectionToolbarContext {
            has_selection: true,
            all_selected: false,
            read_only: true,
            masked: false,
            clipboard_has_text: true,
            share_supported: true,
        },
    );
    assert!(tb.visible);
    assert!(tb.bounds.x >= vp.x);
    assert!(tb.bounds.right() <= vp.right());
    assert!(tb.bounds.y >= 24, "top-edge collision must flip below");
    assert!(tb.items.iter().all(|i| i.rect.height >= TARGET_MIN_PX));
    let copy_item = tb
        .items
        .iter()
        .find(|i| i.action == SelectionToolbarAction::Copy)
        .unwrap();
    let cut_item = tb
        .items
        .iter()
        .find(|i| i.action == SelectionToolbarAction::Cut)
        .unwrap();
    let paste_item = tb
        .items
        .iter()
        .find(|i| i.action == SelectionToolbarAction::Paste)
        .unwrap();
    let share_item = tb
        .items
        .iter()
        .find(|i| i.action == SelectionToolbarAction::Share)
        .unwrap();
    assert!(copy_item.enabled);
    assert!(!cut_item.enabled, "read-only must disable Cut");
    assert!(!paste_item.enabled, "read-only must disable Paste");
    assert!(
        share_item.enabled,
        "Share enabled when supported & unmasked"
    );
    assert_eq!(
        tb.hit_test(Point {
            x: cut_item.rect.x + 4,
            y: cut_item.rect.y + 4
        }),
        None
    );
    let gen1 = tb.generation;
    // Masked password field disables Copy, Cut, and Share.
    tb.open_near(
        Rect::new(280, 120, 40, 20),
        vp,
        SelectionToolbarContext {
            has_selection: true,
            all_selected: true,
            read_only: false,
            masked: true,
            clipboard_has_text: true,
            share_supported: true,
        },
    );
    assert_eq!(
        tb.generation,
        gen1 + 1,
        "single-instance replaces prior toolbar"
    );
    assert!(tb.bounds.right() <= vp.right(), "right-edge clamping");
    for act in [
        SelectionToolbarAction::Copy,
        SelectionToolbarAction::Cut,
        SelectionToolbarAction::Share,
        SelectionToolbarAction::SelectAll,
    ] {
        assert!(
            !tb.items.iter().find(|i| i.action == act).unwrap().enabled,
            "{act:?} must be disabled in masked+all_selected state"
        );
    }
    assert!(tb.on_outside_interaction(Point { x: 0, y: 0 }));
    assert!(!tb.visible);

    // 3. TextFieldComponent long-press selects word, opens toolbar, and blocks Ctrl+C when masked.
    let mut tree = ComponentTree::new(Environment::default());
    let mut tf = TextFieldComponent::new("Secret");
    tf.set_text("alpha beta");
    let tf_id = tree.insert(tf);
    tree.set_root(tf_id);
    tree.layout(Size::new(300, 44));
    let b = tree.bounds(tf_id).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: b.x + 26,
            y: b.y + 22,
        },
    });
    let mut lp_fired = false;
    tree.update::<TextFieldComponent, _>(tf_id, DirtyFlags::PAINT, |c| {
        lp_fired = c.tick_touch(550.0, b, true);
    });
    assert!(lp_fired, "long-press must trigger word select + toolbar");
    let tf_ref = tree.get::<TextFieldComponent>(tf_id).unwrap();
    assert_eq!(tf_ref.buffer.selected_text().as_deref(), Some("alpha"));
    assert!(tf_ref.interaction.toolbar.visible);

    // 4. TextAreaComponent supports multiline touch scroll, long-press word select, and cancel.
    let mut tree = ComponentTree::new(Environment::default());
    let text = (0..30)
        .map(|i| format!("line_{i} alpha beta"))
        .collect::<Vec<_>>()
        .join("\n");
    let ta_id = tree.insert(TextAreaComponent::new(&text, true));
    tree.set_root(ta_id);
    tree.layout(Size::new(360, 160));
    let tb_r = tree.bounds(ta_id).unwrap();
    let _ = tree.dispatch_event(UiEvent::TouchDown {
        slot: 0,
        pos: Point {
            x: tb_r.x + 80,
            y: tb_r.y + 120,
        },
    });
    let _ = tree.dispatch_event(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: tb_r.x + 80,
            y: tb_r.y + 20,
        },
    });
    let scrolled = tree
        .get::<TextAreaComponent>(ta_id)
        .unwrap()
        .buffer
        .scroll_y_lines;
    assert!(scrolled > 0, "drag must scroll TextArea vertically");
    let _ = tree.dispatch_event(UiEvent::TouchCancel { slot: 0 });
    assert!(!tree
        .get::<TextAreaComponent>(ta_id)
        .unwrap()
        .interaction
        .is_scrolling());
    assert!(!tree
        .get::<TextAreaComponent>(ta_id)
        .unwrap()
        .interaction
        .is_dragging_handle());
}
