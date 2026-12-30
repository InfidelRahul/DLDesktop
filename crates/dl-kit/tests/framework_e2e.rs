// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comprehensive display-free tests for the DLKit retained application framework.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dl_core::{AccentColor, Point, Rect, Size, ThemeMode};
use dl_kit::components::*;
use dl_kit::controls::{ButtonVariant, CheckState};
use dl_kit::layout::InsetsPx;
use dl_kit::overlays::DialogKind;
use dl_kit::runtime::*;
use dl_ui::{Canvas, PixelFormat};

struct LifecycleTracker {
    mounts: Rc<Cell<usize>>,
    updates: Rc<Cell<usize>>,
    unmounts: Rc<Cell<usize>>,
    env_changes: Rc<Cell<usize>>,
    events: Rc<RefCell<Vec<EventPhase>>>,
    stop_at_capture: bool,
}

impl Component for LifecycleTracker {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w.min(120), constraints.max_h.min(48))
    }

    fn arrange(&mut self, bounds: Rect, children: &[MeasureResult], _: &Environment) -> Vec<Rect> {
        vec![bounds; children.len()]
    }

    fn on_mount(&mut self, _: NodeId, _: &Environment) {
        self.mounts.set(self.mounts.get() + 1);
    }

    fn on_update(&mut self, _: NodeId, _: &Environment) {
        self.updates.set(self.updates.get() + 1);
    }

    fn on_unmount(&mut self, _: NodeId) {
        self.unmounts.set(self.unmounts.get() + 1);
    }

    fn on_environment_changed(&mut self, _: &Environment) {
        self.env_changes.set(self.env_changes.get() + 1);
    }

    fn handle_event(&mut self, _: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        self.events.borrow_mut().push(ctx.phase);
        if self.stop_at_capture && ctx.phase == EventPhase::Capture {
            EventOutcome::StopPropagation
        } else {
            EventOutcome::Ignored
        }
    }
}

struct DemoApp {
    started: bool,
    activated: usize,
    suspended: usize,
    resumed: usize,
    shut_down: bool,
    saved_count: Rc<Cell<usize>>,
    win_a: Option<WindowId>,
    win_b: Option<WindowId>,
}

impl Application for DemoApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        self.started = true;
        let saved_ref = Rc::clone(&self.saved_count);
        ctx.commands.register(
            CommandDescriptor::new(std_commands::file_save(), "Save")
                .shortcut(Shortcut::ctrl(keycode::KEY_S, "S")),
            move |_| saved_ref.set(saved_ref.get() + 1),
        );
        ctx.menu_bar = MenuBarModel::new().add_menu(
            MenuModel::new("File")
                .push(MenuNode::action(std_commands::file_save()))
                .separator()
                .push(MenuNode::action(std_commands::app_quit())),
        );
        let a = ctx.create_window(WindowOptions {
            title: "Main".into(),
            restore_key: Some("main".into()),
            initial_size: Size::new(640, 480),
            ..WindowOptions::default()
        });
        let b = ctx.create_window(WindowOptions {
            title: "Inspector".into(),
            restore_key: Some("inspector".into()),
            initial_size: Size::new(320, 480),
            ..WindowOptions::default()
        });
        self.win_a = Some(a);
        self.win_b = Some(b);

        if let Some(win) = ctx.window_mut(a) {
            let root = win
                .tree
                .insert(StackComponent::column(12).padding(InsetsPx::all(16)));
            let title = win.tree.insert(LabelComponent::heading("Workspace", 18.0));
            let btn = win
                .tree
                .insert(ButtonComponent::primary("Save").command(std_commands::file_save()));
            let sw = win.tree.insert(SwitchComponent::new("Dark Mode", true));
            let tf = win.tree.insert(TextFieldComponent::new("Name"));
            win.tree.add_child(root, title);
            win.tree.add_child(root, btn);
            win.tree.add_child(root, sw);
            win.tree.add_child(root, tf);
            win.set_root(root);
        }
    }

    fn on_activate(&mut self, _: &mut AppContext) {
        self.activated += 1;
    }
    fn on_suspend(&mut self, _: &mut AppContext) {
        self.suspended += 1;
    }
    fn on_resume(&mut self, _: &mut AppContext) {
        self.resumed += 1;
    }
    fn on_shutdown(&mut self, _: &mut AppContext) {
        self.shut_down = true;
    }
}

#[test]
fn app_lifecycle_multi_window_commands_menus_and_restore() {
    let saved = Rc::new(Cell::new(0));
    let app = DemoApp {
        started: false,
        activated: 0,
        suspended: 0,
        resumed: 0,
        shut_down: false,
        saved_count: Rc::clone(&saved),
        win_a: None,
        win_b: None,
    };
    let mut harness = TestHarness::new(app, Size::new(640, 480));
    assert!(harness.runtime.app.started);
    assert_eq!(harness.runtime.ctx.phase, AppPhase::Active);
    assert_eq!(harness.runtime.ctx.window_ids().len(), 2);

    // Shortcut command routing.
    harness.send(UiEvent::KeyDown {
        keycode: keycode::KEY_S,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
        repeat: false,
    });
    assert_eq!(saved.get(), 1);

    // Dynamic menu resolves against live command registry.
    let file_menu = harness.runtime.ctx.menu_bar.find_menu("File").unwrap();
    let entries = file_menu.resolve(&harness.runtime.ctx.commands);
    assert_eq!(entries.len(), 3);
    assert!(
        matches!(&entries[0], ResolvedMenuEntry::Action { label, shortcut: Some(sc), enabled: true, .. } if label == "Save" && sc == "Ctrl+S")
    );

    // Suspend/resume/active window switch.
    let wb = harness.runtime.app.win_b.unwrap();
    harness.runtime.ctx.set_active_window(wb);
    assert_eq!(harness.runtime.ctx.active_window(), Some(wb));
    harness.runtime.suspend();
    assert_eq!(harness.runtime.ctx.phase, AppPhase::Suspended);
    harness.runtime.resume();
    assert_eq!(harness.runtime.ctx.phase, AppPhase::Active);
    assert_eq!(harness.runtime.app.suspended, 1);
    assert_eq!(harness.runtime.app.resumed, 1);

    // Theme + scale propagation.
    harness
        .runtime
        .ctx
        .set_theme(ThemeMode::Light, AccentColor::Purple);
    harness
        .runtime
        .ctx
        .window_mut(harness.runtime.app.win_a.unwrap())
        .unwrap()
        .set_scale(2);
    let env = *harness
        .runtime
        .ctx
        .window(harness.runtime.app.win_a.unwrap())
        .unwrap()
        .tree
        .environment();
    assert_eq!(env.theme_mode, ThemeMode::Light);
    assert_eq!(env.accent, AccentColor::Purple);
    assert_eq!(env.scale, 2);

    // Graceful shutdown captures session restore metadata.
    harness.runtime.shutdown();
    assert!(harness.runtime.app.shut_down);
    assert_eq!(harness.runtime.ctx.phase, AppPhase::Terminated);
    assert_eq!(harness.runtime.ctx.restored_windows.len(), 2);
}

#[test]
fn component_lifecycle_capture_bubble_and_generational_removal() {
    let mounts = Rc::new(Cell::new(0));
    let updates = Rc::new(Cell::new(0));
    let unmounts = Rc::new(Cell::new(0));
    let envs = Rc::new(Cell::new(0));
    let phases = Rc::new(RefCell::new(Vec::new()));

    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(LifecycleTracker {
        mounts: Rc::clone(&mounts),
        updates: Rc::clone(&updates),
        unmounts: Rc::clone(&unmounts),
        env_changes: Rc::clone(&envs),
        events: Rc::clone(&phases),
        stop_at_capture: false,
    });
    let child = tree.insert(LifecycleTracker {
        mounts: Rc::clone(&mounts),
        updates: Rc::clone(&updates),
        unmounts: Rc::clone(&unmounts),
        env_changes: Rc::clone(&envs),
        events: Rc::clone(&phases),
        stop_at_capture: false,
    });
    tree.add_child(root, child);
    tree.set_root(root);
    tree.layout(Size::new(200, 100));
    assert_eq!(mounts.get(), 2);
    // Viewport width 200 transitions default Expanded -> Compact responsive class.
    assert_eq!(envs.get(), 2);

    // Verify Capture -> Target -> Bubble order.
    tree.dispatch_event(UiEvent::PointerDown {
        pos: Point { x: 10, y: 10 },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::NONE,
        click_count: 1,
    });
    assert_eq!(
        *phases.borrow(),
        vec![EventPhase::Capture, EventPhase::Target, EventPhase::Bubble]
    );

    // Clean layout pass skipped when nothing changed.
    let before = tree.layout_passes();
    tree.layout(Size::new(200, 100));
    assert_eq!(tree.layout_passes(), before);

    // Environment propagation notifies every node.
    let mut env = *tree.environment();
    env.high_contrast = true;
    env.reduce_motion = true;
    tree.set_environment(env);
    assert_eq!(envs.get(), 4);

    // Update triggers `on_update`.
    tree.update::<LifecycleTracker, _>(child, DirtyFlags::PAINT, |_| {});
    assert_eq!(updates.get(), 1);

    // Capture StopPropagation halts before Target/Bubble.
    phases.borrow_mut().clear();
    tree.update::<LifecycleTracker, _>(root, DirtyFlags::NONE, |t| t.stop_at_capture = true);
    tree.dispatch_event(UiEvent::PointerDown {
        pos: Point { x: 10, y: 10 },
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        modifiers: Modifiers::NONE,
        click_count: 1,
    });
    assert_eq!(*phases.borrow(), vec![EventPhase::Capture]);

    // Removal invokes `on_unmount` and invalidates stale generational handle.
    tree.remove(child);
    assert_eq!(unmounts.get(), 1);
    assert!(!tree.is_alive(child));
}

#[test]
fn modal_dialog_traps_keyboard_pointer_and_accessibility_focus() {
    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(OverlayContainerComponent);
    let bg_btn = tree.insert(ButtonComponent::new("Background"));
    let modal = tree.insert(DialogComponent::new(
        DialogKind::Confirm,
        "Delete?",
        "Cannot undo",
    ));
    let cancel_btn = tree.insert(ButtonComponent::new("Cancel"));
    let ok_btn = tree.insert(ButtonComponent::new("Delete").variant(ButtonVariant::Destructive));

    tree.add_child(root, bg_btn);
    tree.add_child(modal, cancel_btn);
    tree.add_child(modal, ok_btn);
    tree.add_child(root, modal);
    tree.set_root(root);
    tree.layout(Size::new(640, 480));

    assert!(tree.is_modal_active());
    // Tab traversal cycles strictly inside modal (never escapes to `bg_btn`).
    let f1 = tree.focus_next();
    let f2 = tree.focus_next();
    let f3 = tree.focus_next();
    assert_ne!(f1, Some(bg_btn));
    assert_ne!(f2, Some(bg_btn));
    assert_eq!(f1, f3);

    // Accessibility tree excludes background button behind active modal.
    let labels: Vec<String> = tree
        .last_a11y_tree
        .nodes
        .iter()
        .map(|n| n.label.clone())
        .collect();
    assert!(labels.contains(&"Delete?".to_owned()));
    assert!(labels.contains(&"Cancel".to_owned()));
    assert!(!labels.contains(&"Background".to_owned()));

    // Hiding modal restores focusable background + semantics.
    tree.set_visible(modal, false);
    assert!(!tree.is_modal_active());
    tree.rebuild_semantics();
    assert!(tree
        .last_a11y_tree
        .nodes
        .iter()
        .any(|n| n.label == "Background"));
}

#[test]
fn controls_text_clipboard_virtualized_list_and_command_palette() {
    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(StackComponent::column(8));
    let tf = tree.insert(TextFieldComponent::new("Email"));
    let cb = tree.insert(CheckboxComponent::new("Agree", CheckState::Indeterminate));
    let list_data: Vec<(String, String)> = (0..10_000)
        .map(|i| (format!("Row {i}"), "payload".into()))
        .collect();
    let lv = tree.insert(ListViewComponent::new(list_data, 40));
    let sp = tree.insert(SpinnerComponent::default());

    tree.add_child(root, tf);
    tree.add_child(root, cb);
    tree.add_child(root, lv);
    tree.add_child(root, sp);
    tree.set_root(root);
    tree.layout(Size::new(500, 480));

    // Focus TextField, type, select all, copy, paste.
    tree.set_focus(tf);
    tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::KEY_A,
        text: Some("hi".into()),
        modifiers: Modifiers::NONE,
        repeat: false,
    });
    tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::KEY_A,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
        repeat: false,
    });
    tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::KEY_C,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
        repeat: false,
    });
    assert_eq!(tree.take_clipboard_mirror().as_deref(), Some("hi"));
    tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::END,
        text: None,
        modifiers: Modifiers::NONE,
        repeat: false,
    });
    tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::KEY_V,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
        repeat: false,
    });
    assert_eq!(
        tree.get::<TextFieldComponent>(tf).unwrap().buffer.text(),
        "hihi"
    );

    // IME preedit/commit inside TextField.
    tree.dispatch_event(UiEvent::Ime(ImeEvent::Commit("!".into())));
    assert_eq!(
        tree.get::<TextFieldComponent>(tf).unwrap().buffer.text(),
        "hihi!"
    );

    // Indeterminate checkbox toggles cleanly to Checked.
    tree.set_focus(cb);
    tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::SPACE,
        text: None,
        modifiers: Modifiers::NONE,
        repeat: false,
    });
    assert_eq!(
        tree.get::<CheckboxComponent>(cb).unwrap().state,
        CheckState::Checked
    );

    // Virtualized 10,000-item list paints strictly the visible viewport window.
    let mut canvas = Canvas::new(500, 480, PixelFormat::Argb8888);
    let theme = tree.environment().to_kit_theme();
    {
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        tree.paint(&mut painter);
    }
    let rendered = tree
        .get::<ListViewComponent>(lv)
        .unwrap()
        .last_rendered_count
        .get();
    assert!(
        rendered > 0 && rendered < 25,
        "expected O(visible) rows, got {rendered}"
    );

    // Touch target check honors >=48px on touch-first environment.
    assert!(tree.environment().min_hit_target() >= 48);

    // Command palette matches registered descriptors fuzzily.
    let pal = CommandPaletteComponent {
        query: "sv".into(),
        commands: vec![
            CommandDescriptor::new(std_commands::file_save(), "Save Document"),
            CommandDescriptor::new(std_commands::app_quit(), "Quit App"),
        ],
        selected: 0,
    };
    assert_eq!(pal.matches()[0].title, "Save Document");
}

#[test]
fn performance_baseline_layout_and_virtual_scroll_benchmark() {
    let items: Vec<(String, String)> = (0..10_000)
        .map(|i| (format!("Item {i}"), format!("Value {i}")))
        .collect();
    let mut tree = ComponentTree::new(Environment::default());
    let lv = tree.insert(ListViewComponent::new(items, 40));
    tree.set_root(lv);

    let t0 = std::time::Instant::now();
    tree.layout(Size::new(720, 600));
    let layout_us = t0.elapsed().as_micros();

    let mut canvas = Canvas::new(720, 600, PixelFormat::Argb8888);
    let theme = tree.environment().to_kit_theme();
    let t1 = std::time::Instant::now();
    {
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        tree.paint(&mut painter);
    }
    let paint_us = t1.elapsed().as_micros();
    let rendered = tree
        .get::<ListViewComponent>(lv)
        .unwrap()
        .last_rendered_count
        .get();
    println!("bench: 10k virtualized list layout={layout_us}us paint={paint_us}us rendered_rows={rendered}");
    assert!(rendered <= 20);
}

#[test]
fn dirty_subtree_paint_skipping_text_cache_image_and_ime_rect() {
    let mut tree = ComponentTree::new(Environment::default());
    let root = tree.insert(StackComponent::column(8));
    let top_btn = tree.insert(ButtonComponent::new("Top"));
    let tf = tree.insert(TextFieldComponent::new("Search"));
    tree.add_child(root, top_btn);
    tree.add_child(root, tf);
    tree.set_root(root);
    tree.layout(Size::new(320, 200));

    let mut canvas = Canvas::new(320, 200, PixelFormat::Argb8888);
    let theme = tree.environment().to_kit_theme();
    {
        let mut p = Painter::new(&mut canvas, &theme, None, None);
        tree.paint(&mut p);
    }
    let skips_before = tree.dirty_paint_skips();
    // Mark only `top_btn` dirty and supply a damage rect disjoint from `tf`.
    tree.mark_dirty(top_btn, DirtyFlags::PAINT);
    let top_b = tree.bounds(top_btn).unwrap();
    {
        let mut p = Painter::new(&mut canvas, &theme, None, None);
        p.draw_image_rgba(Rect::new(0, 0, 2, 2), 1, 1, &[255, 0, 0, 255]);
        tree.paint_dirty(&mut p, &[top_b]);
    }
    assert!(
        tree.dirty_paint_skips() > skips_before,
        "clean disjoint node should be skipped"
    );

    // Focused text input reports its logical caret rect for Wayland IME.
    tree.set_focus(tf);
    assert_eq!(tree.focused_text_input_rect(), tree.bounds(tf));

    // TextLayoutCache memoizes repeated width queries.
    let mut cache = TextLayoutCache::default();
    let w1 = cache.measure_width("Horizon Glass", dl_ui::FontFace::Sans, 14.0);
    let w2 = cache.measure_width("Horizon Glass", dl_ui::FontFace::Sans, 14.0);
    assert_eq!(w1, w2);
    assert_eq!(cache.len(), 1);
}

#[test]
fn component_tree_enforces_structural_integrity_and_atomic_updates() {
    let mut tree = ComponentTree::new(Environment::default());
    let a = tree.insert(StackComponent::column(4));
    let b = tree.insert(StackComponent::column(4));
    let c = tree.insert(StackComponent::column(4));
    let d = tree.insert(LabelComponent::new("D"));
    let other_parent = tree.insert(StackComponent::column(4));

    assert_eq!(tree.try_set_root(a), Ok(()));
    assert_eq!(tree.try_add_child(a, b), Ok(()));
    assert_eq!(tree.try_add_child(b, c), Ok(()));

    // Direct self-cycle rejected.
    assert_eq!(tree.try_add_child(c, c), Err(TreeError::SelfCycle(c)));

    // Indirect cycle A -> B -> C -> A rejected (both RootCannotHaveParent and CycleDetected).
    assert_eq!(
        tree.try_add_child(c, a),
        Err(TreeError::RootCannotHaveParent(a))
    );
    assert_eq!(
        tree.try_add_child(c, b),
        Err(TreeError::CycleDetected {
            parent: c,
            child: b
        })
    );

    // Duplicate child rejected.
    assert_eq!(tree.try_add_child(a, b), Err(TreeError::DuplicateChild(b)));

    // Invalid root ownership (node already has a parent).
    assert_eq!(tree.try_set_root(b), Err(TreeError::RootMustBeDetached(b)));

    // Valid reparenting moves single-parent ownership cleanly (no duplicate parents).
    assert_eq!(tree.try_add_child(other_parent, d), Ok(()));
    assert_eq!(tree.try_add_child(c, d), Ok(()));
    assert_eq!(tree.parent(d), Some(c));
    assert!(tree.children(other_parent).is_empty());

    // Atomic `try_set_children` leaves original children untouched on any failure.
    let before = tree.children(a);
    assert_eq!(
        tree.try_set_children(a, vec![d, d]),
        Err(TreeError::DuplicateChild(d))
    );
    assert_eq!(tree.children(a), before);
    assert_eq!(tree.parent(d), Some(c));

    // Stale generational NodeId rejected after removal.
    tree.remove(d);
    assert_eq!(tree.try_add_child(c, d), Err(TreeError::NodeNotFound(d)));

    // Deep valid tree (100 levels) lays out cleanly without stack overflow or cycles.
    let mut deep = ComponentTree::new(Environment::default());
    let root = deep.insert(StackComponent::column(0));
    deep.try_set_root(root).unwrap();
    let mut cur = root;
    for _ in 0..100 {
        let next = deep.insert(StackComponent::column(0));
        deep.try_add_child(cur, next).unwrap();
        cur = next;
    }
    deep.layout(Size::new(300, 300));
    assert_eq!(deep.node_count(), 101);
}

#[test]
fn component_recipes_drive_density_theme_contrast_and_rendered_output() {
    use dl_kit::sdk::prelude::*;
    use dl_kit::sdk::{ButtonVariant, FallbackMode, IconName, NavEntry, ToastItem};

    let render_btn_and_nav = |env: Environment| -> (Rect, Rect, Vec<u8>) {
        let mut tree = ComponentTree::new(env);
        let root = tree.insert(StackComponent::column(8).padding(dl_kit::sdk::InsetsPx::all(8)));
        let btn = tree.insert(
            ButtonComponent::new("Apply")
                .variant(ButtonVariant::Primary)
                .icon(IconName::Check),
        );
        let nav = tree.insert(SidebarNavComponent::new(
            vec![NavEntry {
                id: 1,
                label: "General".into(),
                icon: IconName::Settings,
                badge: 0,
            }],
            1,
        ));
        let toast = tree.insert(ToastHostComponent {
            items: vec![ToastItem {
                id: 1,
                title: "Saved".into(),
                body: "Recipe applied".into(),
                remaining_ms: 2000,
            }],
        });
        tree.try_set_children(root, vec![btn, nav, toast]).unwrap();
        tree.try_set_root(root).unwrap();
        tree.layout(Size::new(360, 260));
        let btn_b = tree.bounds(btn).unwrap();
        let nav_b = tree.bounds(nav).unwrap();
        let theme = env.to_kit_theme();
        let mut canvas = dl_ui::Canvas::new(360, 260, dl_ui::PixelFormat::Argb8888);
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        painter.clear(theme.resolved().colors.surface.canvas);
        tree.paint(&mut painter);
        (btn_b, nav_b, canvas.as_bytes().to_vec())
    };

    let ptr_env = Environment {
        touch_first: false,
        ..Environment::default()
    };
    let touch_env = Environment {
        touch_first: true,
        ..Environment::default()
    };
    let light_env = Environment {
        theme_mode: ThemeMode::Light,
        accent: AccentColor::Teal,
        touch_first: false,
        ..Environment::default()
    };
    let hc_env = Environment {
        high_contrast: true,
        material_policy: dl_core::MaterialPolicy {
            quality: dl_core::MaterialQuality::Solid,
            reduced_motion: true,
            high_contrast: true,
        },
        touch_first: false,
        ..Environment::default()
    };

    let (btn_ptr, nav_ptr, px_ptr) = render_btn_and_nav(ptr_env);
    let (btn_touch, nav_touch, px_touch) = render_btn_and_nav(touch_env);
    let (_, _, px_light) = render_btn_and_nav(light_env);
    let (_, _, px_hc) = render_btn_and_nav(hc_env);

    // Density recipes must change actual component dimensions.
    assert!(
        btn_touch.height > btn_ptr.height,
        "TouchFirst button ({}) must be taller than PointerFirst ({})",
        btn_touch.height,
        btn_ptr.height
    );
    assert!(
        nav_touch.height > nav_ptr.height,
        "TouchFirst sidebar nav ({}) must be taller than PointerFirst ({})",
        nav_touch.height,
        nav_ptr.height
    );
    assert_eq!(
        btn_ptr.height,
        ptr_env.resolved_theme().recipes.button.min_height_px
    );
    assert_eq!(
        hc_env
            .resolved_theme()
            .material(MaterialRole::Modal)
            .fallback,
        FallbackMode::SolidHighContrast
    );
    // Light/accent, density, and high-contrast must produce distinct rendered frames.
    assert_ne!(px_ptr, px_touch);
    assert_ne!(px_ptr, px_light);
    assert_ne!(px_ptr, px_hc);
}

#[test]
fn all_seven_recipe_and_policy_integration_contracts() {
    use dl_kit::sdk::prelude::*;
    use dl_kit::sdk::{ButtonVariant, FallbackMode, IconName, NavEntry};

    // 1. Changing button padding changes measured button dimensions.
    let base_env = Environment {
        touch_first: false,
        ..Environment::default()
    };
    let mut wide_recipes = base_env.resolved_theme().recipes;
    wide_recipes.button.pad_x_px = 42;
    let wide_env = Environment {
        recipe_override: Some(wide_recipes),
        ..base_env
    };
    let mut b_base = ButtonComponent::new("Save").variant(ButtonVariant::Primary);
    let mut b_wide = ButtonComponent::new("Save").variant(ButtonVariant::Primary);
    let m_base = b_base.measure(
        LayoutConstraints::loose(Size::new(300, 100)),
        &[],
        &base_env,
    );
    let m_wide = b_wide.measure(
        LayoutConstraints::loose(Size::new(300, 100)),
        &[],
        &wide_env,
    );
    assert!(
        m_wide.size.width > m_base.size.width + 40,
        "button pad_x_px must expand measured width ({} -> {})",
        m_base.size.width,
        m_wide.size.width
    );

    // 2. Changing radius changes actual rendered component pixels (and GlassCard radius).
    let mut round_recipes = base_env.resolved_theme().recipes;
    round_recipes.button.radius_px = 2.0;
    round_recipes.card.radius_px = 2.0;
    let sharp_env = Environment {
        recipe_override: Some(round_recipes),
        ..base_env
    };
    let render_button_and_card = |env: Environment| -> Vec<u8> {
        let mut tree = ComponentTree::new(env);
        let root = tree.insert(StackComponent::column(8).padding(InsetsPx::all(10)));
        let card = tree.insert(GlassCard::new().label("Card"));
        let btn = tree.insert(ButtonComponent::new("OK").variant(ButtonVariant::Primary));
        tree.try_set_children(card, vec![btn]).unwrap();
        tree.try_set_children(root, vec![card]).unwrap();
        tree.try_set_root(root).unwrap();
        tree.layout(Size::new(220, 120));
        let theme = env.to_kit_theme();
        let mut c = dl_ui::Canvas::new(220, 120, dl_ui::PixelFormat::Argb8888);
        let mut p = Painter::new(&mut c, &theme, None, None);
        p.clear(theme.resolved().colors.surface.canvas);
        tree.paint(&mut p);
        c.as_bytes().to_vec()
    };
    assert_ne!(
        render_button_and_card(base_env),
        render_button_and_card(sharp_env),
        "button/card recipe radius changes must alter rendered pixels"
    );

    // 3. Changing navigation recipes changes measured navigation geometry.
    let mut tall_nav_recipes = base_env.resolved_theme().recipes;
    tall_nav_recipes.nav_entry.height_px = 64;
    tall_nav_recipes.tab.height_px = 58;
    tall_nav_recipes.toolbar.height_px = 62;
    let tall_nav_env = Environment {
        recipe_override: Some(tall_nav_recipes),
        ..base_env
    };
    let items = vec![NavEntry {
        id: 1,
        label: "Home".into(),
        icon: IconName::Settings,
        badge: 0,
    }];
    let mut nav_a = SidebarNavComponent::new(items.clone(), 1);
    let mut nav_b = SidebarNavComponent::new(items, 1);
    let mut tab_a = TabBarComponent::new(vec!["One".into(), "Two".into()], 0);
    let mut tab_b = TabBarComponent::new(vec!["One".into(), "Two".into()], 0);
    let mut tb_a = ToolbarComponent { actions: vec![] };
    let mut tb_b = ToolbarComponent { actions: vec![] };
    let c = LayoutConstraints::loose(Size::new(320, 200));
    assert!(
        nav_b.measure(c, &[], &tall_nav_env).size.height
            > nav_a.measure(c, &[], &base_env).size.height
    );
    assert!(
        tab_b.measure(c, &[], &tall_nav_env).size.height
            > tab_a.measure(c, &[], &base_env).size.height
    );
    assert!(
        tb_b.measure(c, &[], &tall_nav_env).size.height
            > tb_a.measure(c, &[], &base_env).size.height
    );

    // 4. Changing density changes touch-control dimensions across controls.
    let touch_env = Environment {
        touch_first: true,
        ..Environment::default()
    };
    let mut radio_p = RadioGroupComponent::new(vec!["A".into(), "B".into()], 0);
    let mut radio_t = RadioGroupComponent::new(vec!["A".into(), "B".into()], 0);
    assert!(
        radio_t.measure(c, &[], &touch_env).size.height
            > radio_p.measure(c, &[], &base_env).size.height
    );

    // 5. Changing material policy changes rendering and FallbackMode selection.
    let glass_env = Environment {
        material_policy: dl_core::MaterialPolicy {
            quality: dl_core::MaterialQuality::GlassBlur,
            reduced_motion: false,
            high_contrast: false,
        },
        ..base_env
    };
    let sw_env = Environment {
        material_policy: dl_core::MaterialPolicy {
            quality: dl_core::MaterialQuality::Solid,
            reduced_motion: false,
            high_contrast: false,
        },
        ..base_env
    };
    let noblur_env = Environment {
        material_policy: dl_core::MaterialPolicy {
            quality: dl_core::MaterialQuality::TranslucentFlat,
            reduced_motion: false,
            high_contrast: false,
        },
        ..base_env
    };
    assert_eq!(
        glass_env
            .to_kit_theme()
            .resolve_role(MaterialRole::Panel)
            .fallback,
        FallbackMode::None
    );
    assert_eq!(
        noblur_env
            .to_kit_theme()
            .resolve_role(MaterialRole::Panel)
            .fallback,
        FallbackMode::TranslucentNoBlur
    );
    assert_eq!(
        sw_env
            .to_kit_theme()
            .resolve_role(MaterialRole::Panel)
            .fallback,
        FallbackMode::SolidSoftware
    );
    assert_ne!(
        render_button_and_card(glass_env),
        render_button_and_card(sw_env),
        "software material policy fallback must change rendered pixels"
    );

    // 6. Changing appearance changes semantic colors and rendered pixels.
    let light_env = Environment {
        theme_mode: ThemeMode::Light,
        ..base_env
    };
    assert_ne!(
        base_env.resolved_theme().colors.surface.canvas,
        light_env.resolved_theme().colors.surface.canvas
    );
    assert_ne!(
        render_button_and_card(base_env),
        render_button_and_card(light_env)
    );

    // 7. Reduced-motion policy collapses animated scheduler transitions immediately.
    let mut normal = dl_kit::runtime::AnimationScheduler::new(false);
    let mut reduced = dl_kit::runtime::AnimationScheduler::new(true);
    let id_n = normal.start_tween(
        "panel.fade",
        0.0,
        1.0,
        240,
        dl_kit::tokens::MotionCurve::EaseOut,
    );
    let id_r = reduced.start_tween(
        "panel.fade",
        0.0,
        1.0,
        240,
        dl_kit::tokens::MotionCurve::EaseOut,
    );
    let _ = normal.tick(16.0);
    let _ = reduced.tick(16.0);
    assert!(normal.value(id_n).unwrap() < 0.99);
    assert!((reduced.value(id_r).unwrap() - 1.0).abs() < 1e-4);
}
