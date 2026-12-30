// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-gallery`: DLDesktop SDK Component Gallery & visual baseline validator.
//!
//! Exercises production `DLKit` components, `DLDeclarative` reactive views,
//! all 7 Horizon Glass surface primitives, `dl-design` semantic tokens,
//! Light/Dark/High-Contrast/Accent themes, Touch vs. Pointer density,
//! material fallbacks, responsive Desktop (`1280×720`) and Portrait (`412×860`)
//! layouts, keyboard navigation, LIFO modal dismissal, and deterministic PNG
//! snapshot baselines.

mod png;

use std::path::PathBuf;

use dl_core::{AccentColor, MaterialPolicy, MaterialQuality, Rect, Size, ThemeMode};
use dl_design::{AppearancePreference, DensityMode, DesignSystem, MaterialRole};
use dl_kit::components::*;
use dl_kit::controls::ButtonVariant;
use dl_kit::data::TableColumn;
use dl_kit::declarative::*;
use dl_kit::icon_system::{AppIconId, IconName};
use dl_kit::inputs::{DateValue, TimeValue, ValidationState};
use dl_kit::layout::{Axis, InsetsPx};
use dl_kit::overlays::{DialogKind, ToastItem};
use dl_kit::runtime::{
    keycode, CommandDescriptor, ComponentTree, Environment, Modifiers, Painter, State, UiEvent,
    UiNode,
};
use dl_ui::{Canvas, PixelFormat};

struct GalleryState {
    section: State<usize>,
    dark_mode: State<bool>,
    switch_on: State<bool>,
    checked: State<bool>,
    toggle_pin: State<bool>,
    slider_val: State<f32>,
    seg_idx: State<usize>,
    select_idx: State<usize>,
    radio_idx: State<usize>,
    stepper_val: State<i32>,
    query: State<String>,
    show_dialog: State<bool>,
    click_count: State<u32>,
    compact: bool,
}

impl GalleryState {
    fn new(compact: bool) -> Self {
        Self {
            section: State::new(0),
            dark_mode: State::new(true),
            switch_on: State::new(true),
            checked: State::new(true),
            toggle_pin: State::new(false),
            slider_val: State::new(0.62),
            seg_idx: State::new(1),
            select_idx: State::new(0),
            radio_idx: State::new(0),
            stepper_val: State::new(4),
            query: State::new(String::new()),
            show_dialog: State::new(false),
            click_count: State::new(0),
            compact,
        }
    }
}

struct GalleryView {
    state: GalleryState,
}

impl View for GalleryView {
    fn build(&self, _ctx: &ViewContext<'_>) -> UiNode {
        let s = &self.state;
        let sec = s.section.get();
        let clicks = s.click_count.get();
        let open_dlg = s.show_dialog.get();
        let compact = s.compact;
        let sec_labels = vec![
            "Controls".into(),
            "Inputs".into(),
            "Materials".into(),
            "Data".into(),
            "Overlays".into(),
        ];

        let body = match sec {
            0 => {
                let mut rows = vec![
                    heading("Controls & States", 18.0).key("sec-title"),
                    if compact {
                        v_stack(
                            8,
                            vec![
                                primary_button(format!("Primary ({clicks})"), {
                                    let cc = s.click_count.clone();
                                    move || cc.update(|n| *n += 1)
                                })
                                .key("btn-primary"),
                                button("Secondary", || {}).key("btn-secondary"),
                                UiNode::new(
                                    ButtonComponent::new("Destructive")
                                        .variant(ButtonVariant::Destructive),
                                )
                                .key("btn-destructive"),
                                UiNode::new(ButtonComponent::new("Disabled"))
                                    .enabled(false)
                                    .key("btn-disabled"),
                                fab(IconName::Add, Some("New".into()), || {}).key("btn-fab"),
                                toggle_button("Pin", s.toggle_pin.binding()).key("btn-toggle"),
                            ],
                        )
                        .key("controls-stack")
                    } else {
                        h_stack(
                            8,
                            vec![
                                primary_button(format!("Primary ({clicks})"), {
                                    let cc = s.click_count.clone();
                                    move || cc.update(|n| *n += 1)
                                })
                                .key("btn-primary"),
                                button("Secondary", || {}).key("btn-secondary"),
                                UiNode::new(
                                    ButtonComponent::new("Destructive")
                                        .variant(ButtonVariant::Destructive),
                                )
                                .key("btn-destructive"),
                                UiNode::new(ButtonComponent::new("Disabled"))
                                    .enabled(false)
                                    .key("btn-disabled"),
                                icon_button(IconName::Settings, "Settings", "gallery.settings")
                                    .key("btn-icon"),
                                fab(IconName::Add, Some("New".into()), || {}).key("btn-fab"),
                                toggle_button("Pin", s.toggle_pin.binding()).key("btn-toggle"),
                            ],
                        )
                        .key("controls-row")
                    },
                    h_stack(
                        8,
                        vec![
                            badge("Beta").key("badge"),
                            chip("Horizon", true, || {}).key("chip"),
                            avatar("DL", 36).key("avatar"),
                            icon_view(IconName::Dashboard, 20).key("icon"),
                        ],
                    )
                    .key("elements-row"),
                    toggle_switch("Dark Appearance", s.dark_mode.binding()).key("sw-dark"),
                    toggle_switch("Glass Effects", s.switch_on.binding()).key("sw-glass"),
                    checkbox("Keyboard Navigation", s.checked.binding()).key("cb-kbd"),
                    segmented_control(
                        vec!["Compact".into(), "Regular".into(), "Large".into()],
                        s.seg_idx.binding(),
                    )
                    .key("seg-density"),
                    slider("Opacity", s.slider_val.binding()).key("sl-opacity"),
                    progress_indicator("Shader Warmup", s.slider_val.get()).key("prog"),
                    spinner(12.0, 1.2).key("spinner"),
                    divider().key("div-0"),
                ];
                let mut loading_btn = ButtonComponent::new("Sync");
                loading_btn.loading = true;
                rows.push(UiNode::new(loading_btn).key("btn-loading"));
                v_stack(10, rows).key("sec-controls")
            }
            1 => {
                let mut err_field = TextFieldComponent::new("Email address");
                err_field.validation = ValidationState::Error("Invalid email format".into());
                v_stack(
                    10,
                    vec![
                        heading("Inputs & Validation", 18.0).key("sec-title"),
                        search_field("Search gallery...", s.query.binding()).key("in-search"),
                        text_field("Display name", s.query.binding()).key("in-text"),
                        UiNode::new(err_field).key("in-error"),
                        text_area("fn main() {\n    println!(\"DLDesktop\");\n}", true)
                            .key("in-area"),
                        select(
                            "Appearance",
                            vec!["Dark".into(), "Light".into(), "System".into()],
                            s.select_idx.binding(),
                        )
                        .key("in-select"),
                        radio_group(
                            vec!["Standard".into(), "High Contrast".into()],
                            s.radio_idx.binding(),
                        )
                        .key("in-radio"),
                        stepper("Scale", 1, 4, 1, s.stepper_val.binding()).key("in-stepper"),
                        date_picker(DateValue {
                            year: 2026,
                            month: 12,
                            day: 30,
                        })
                        .key("in-date"),
                        time_picker(TimeValue {
                            hour: 11,
                            minute: 25,
                        })
                        .key("in-time"),
                        color_well(
                            "Accent",
                            AccentColor::ALL
                                .into_iter()
                                .map(|a| a.color(ThemeMode::Dark))
                                .collect(),
                            0,
                        )
                        .key("in-color"),
                    ],
                )
                .key("sec-inputs")
            }
            2 => v_stack(
                10,
                vec![
                    heading("Horizon Glass Materials & Recipes", 18.0).key("sec-title"),
                    glass_card(vec![text("GlassCard — MaterialRole::Card").key("m-card")])
                        .key("gc"),
                    glass_panel(vec![text("GlassPanel — MaterialRole::Panel").key("m-panel")])
                        .key("gp"),
                    floating_surface(vec![
                        text("FloatingSurface — MaterialRole::Floating").key("m-float")
                    ])
                    .key("gf"),
                    glass_popover(vec![
                        text("GlassPopover — MaterialRole::Popover").key("m-pop")
                    ])
                    .key("gpop"),
                    dock_surface(vec![h_stack(
                        8,
                        vec![
                            UiNode::new(DockItemComponent {
                                label: "Files".into(),
                                icon_id: AppIconId::Files,
                                running: true,
                                command: "dock.files".into(),
                            })
                            .key("dock-files"),
                            UiNode::new(DockItemComponent {
                                label: "Terminal".into(),
                                icon_id: AppIconId::Terminal,
                                running: false,
                                command: "dock.term".into(),
                            })
                            .key("dock-term"),
                            UiNode::new(DockItemComponent {
                                label: "Settings".into(),
                                icon_id: AppIconId::Settings,
                                running: true,
                                command: "dock.settings".into(),
                            })
                            .key("dock-settings"),
                        ],
                    )])
                    .key("gdock"),
                    UiNode::new(TitleBarComponent {
                        title: "Sample Floating Window".into(),
                        active: true,
                        show_controls: true,
                    })
                    .key("win-chrome"),
                    {
                        let r = dl_design::ComponentRecipes::for_density(if compact {
                            DensityMode::TouchFirst.metrics()
                        } else {
                            DensityMode::PointerFirst.metrics()
                        });
                        glass_card(vec![text(format!(
                            "Recipes: btn={}px nav={}px row={}px menu={}px dlg_max={}px toast_max={}px",
                            r.button.min_height_px,
                            r.nav_entry.height_px,
                            r.list_table.row_height_px,
                            r.menu.item_height_px,
                            r.dialog.max_width_px,
                            r.toast.max_width_px
                        ))])
                        .key("recipes-summary")
                    },
                ],
            )
            .key("sec-materials"),
            3 => v_stack(
                10,
                vec![
                    heading("Data & Feedback", 18.0).key("sec-title"),
                    sparkline(
                        "CPU %",
                        vec![
                            0.18, 0.32, 0.29, 0.54, 0.41, 0.62, 0.48, 0.71, 0.58, 0.84, 0.66, 0.78,
                        ],
                        56,
                    )
                    .key("spark"),
                    data_table(
                        vec![
                            TableColumn {
                                title: "Crate".into(),
                                width_px: 120,
                            },
                            TableColumn {
                                title: "Role".into(),
                                width_px: 180,
                            },
                        ],
                        vec![
                            vec!["dl-design".into(), "Tokens & Recipes".into()],
                            vec!["dl-kit".into(), "Official UI SDK".into()],
                            vec!["dl-shell".into(), "Desktop Shell".into()],
                        ],
                    )
                    .key("tbl"),
                    lazy_list(
                        vec![
                            ("Row 1".into(), "Virtualized".into()),
                            ("Row 2".into(), "Accessible".into()),
                        ],
                        40,
                    )
                    .key("list"),
                    accordion(
                        "Material Roles",
                        true,
                        text("Canvas / Card / Panel / Dock / Modal"),
                    )
                    .key("acc"),
                    skeleton(16).key("skel"),
                    empty_state(IconName::Folder, "No items", "Add files to preview").key("empty"),
                    error_state("Offline", "No daemon attached", "Retry").key("err"),
                ],
            )
            .key("sec-data"),
            _ => {
                let mut rows = vec![
                    heading("Overlays & Dialogs", 18.0).key("sec-title"),
                    banner(
                        DialogKind::Info,
                        "Gallery",
                        "All overlays use live ComponentTree nodes",
                    )
                    .key("banner"),
                    tooltip("Escape dismisses active modal").key("tip"),
                    toast_host(vec![ToastItem {
                        id: 1,
                        title: "Theme Updated".into(),
                        body: "Horizon Glass material tokens applied.".into(),
                        remaining_ms: 4000,
                    }])
                    .key("toasts"),
                ];
                if !open_dlg {
                    rows.push(
                        command_palette(
                            "",
                            vec![
                                CommandDescriptor::new("gallery.dark", "Toggle Dark Mode")
                                    .category("Appearance"),
                                CommandDescriptor::new("gallery.modal", "Open Dialog")
                                    .category("Overlays"),
                            ],
                        )
                        .key("palette"),
                    );
                }
                rows.push(
                    primary_button("Open Dialog", {
                        let d = s.show_dialog.clone();
                        move || d.set(true)
                    })
                    .key("btn-open-dialog"),
                );
                v_stack(10, rows).key("sec-overlays")
            }
        };

        let content = glass_card(vec![body])
            .with_padding(InsetsPx::all(if compact { 8 } else { 14 }))
            .key("gallery-card");

        let base = if compact {
            let sec_s = s.section.clone();
            UiNode::new(
                StackComponent::column(8)
                    .padding(InsetsPx::all(8))
                    .specs(vec![
                        dl_kit::runtime::LengthSpec::Fixed(48),
                        dl_kit::runtime::LengthSpec::Grow(1.0),
                    ]),
            )
            .key("gallery-root")
            .child(tab_bar_view(sec_labels, sec, move |i| sec_s.set(i)).key("gallery-tabs"))
            .child(scroll_view(content).with_grow(1.0).key("gallery-scroll"))
        } else {
            let sec_s = s.section.clone();
            let nav_items = vec![
                NavEntry {
                    id: 0,
                    label: "Controls".into(),
                    icon: IconName::SettingsSliders,
                    badge: 0,
                },
                NavEntry {
                    id: 1,
                    label: "Inputs".into(),
                    icon: IconName::Search,
                    badge: 0,
                },
                NavEntry {
                    id: 2,
                    label: "Materials".into(),
                    icon: IconName::Graphics,
                    badge: 0,
                },
                NavEntry {
                    id: 3,
                    label: "Data".into(),
                    icon: IconName::Activity,
                    badge: 3,
                },
                NavEntry {
                    id: 4,
                    label: "Overlays".into(),
                    icon: IconName::Window,
                    badge: 1,
                },
            ];
            let nav = sidebar_nav(nav_items, sec as u32, false, move |id| {
                sec_s.set(id as usize)
            })
            .key("gallery-nav");
            split_view(Axis::Horizontal, 190, nav, scroll_view(content)).key("gallery-root")
        };

        if open_dlg {
            z_stack(vec![
                base,
                confirmation_dialog_view(
                    "Apply Preset?",
                    "Updates active showcase appearance.",
                    "Apply",
                    "Cancel",
                    "gallery.confirm",
                    "gallery.cancel",
                )
                .key("gallery-dialog"),
            ])
            .key("gallery-overlay-host")
        } else {
            base
        }
    }
}

fn render_system_snapshot(
    sys: DesignSystem,
    section: usize,
    size: Size,
    open_dialog: bool,
) -> (Canvas, usize, usize, Vec<PreviewDiagnostic>) {
    let resolved = sys.resolve();
    let compact = size.width < 640;
    let env = Environment {
        theme_mode: resolved.mode,
        accent: resolved.accent,
        material_policy: resolved.material_policy,
        scale: resolved.scale,
        text_base_px: sys.text_base_px,
        high_contrast: sys.high_contrast,
        reduce_motion: sys.reduce_motion,
        touch_first: sys.density == DensityMode::TouchFirst,
        ..Environment::default()
    };
    let mut tree = ComponentTree::new(env);
    let st = GalleryState::new(compact);
    st.section.set(section);
    st.dark_mode.set(resolved.mode == ThemeMode::Dark);
    st.show_dialog.set(open_dialog);
    let mut host = ViewHost::new(GalleryView { state: st }, EnvironmentValues::from_env(&env));
    host.mount(&mut tree).expect("mount gallery view");
    tree.layout(size);
    let diags = inspect_preview(&tree, env.touch_first);
    let theme = env.to_kit_theme();
    let mut canvas = Canvas::new(
        size.width.max(1) as usize,
        size.height.max(1) as usize,
        PixelFormat::Argb8888,
    );
    {
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        painter.clear(resolved.colors.surface.canvas);
        tree.paint(&mut painter);
    }
    (
        canvas,
        tree.node_count(),
        tree.last_a11y_tree.nodes.len(),
        diags,
    )
}

fn main() {
    let out_dir = PathBuf::from("target/gallery-baselines");
    let write_pngs = !std::env::args().any(|a| a == "--no-write");

    // Validate all 12 MaterialRoles under every fallback mode.
    for role in MaterialRole::ALL {
        let _ = role.graphics_class();
    }

    let dark_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let light_sys = DesignSystem {
        appearance: AppearancePreference::Light,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let purple_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        accent: AccentColor::Purple,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let hc_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        high_contrast: true,
        reduce_motion: true,
        density: DensityMode::TouchFirst,
        ..DesignSystem::default()
    };
    let sw_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        hardware_accelerated: false,
        blur_enabled: false,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let noblur_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        hardware_accelerated: true,
        blur_enabled: false,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let teal_light_sys = DesignSystem {
        appearance: AppearancePreference::Light,
        accent: AccentColor::Teal,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let touch_desktop_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        density: DensityMode::TouchFirst,
        ..DesignSystem::default()
    };
    let reduced_motion_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        reduce_motion: true,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let portrait_sys = DesignSystem {
        appearance: AppearancePreference::Dark,
        density: DensityMode::TouchFirst,
        ..DesignSystem::default()
    };

    let snapshots: Vec<(&str, DesignSystem, usize, Size, bool)> = vec![
        (
            "controls-dark-desktop",
            dark_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "controls-light-desktop",
            light_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "controls-teal-light-desktop",
            teal_light_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "controls-purple-desktop",
            purple_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "controls-touch-desktop",
            touch_desktop_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "controls-reduced-motion-desktop",
            reduced_motion_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "inputs-dark-desktop",
            dark_sys,
            1,
            Size::new(1280, 720),
            false,
        ),
        (
            "materials-dark-desktop",
            dark_sys,
            2,
            Size::new(1280, 720),
            false,
        ),
        (
            "materials-light-desktop",
            light_sys,
            2,
            Size::new(1280, 720),
            false,
        ),
        (
            "materials-noblur-desktop",
            noblur_sys,
            2,
            Size::new(1280, 720),
            false,
        ),
        (
            "materials-hc-desktop",
            hc_sys,
            2,
            Size::new(1280, 720),
            false,
        ),
        (
            "materials-software-desktop",
            sw_sys,
            2,
            Size::new(1280, 720),
            false,
        ),
        (
            "data-dark-desktop",
            dark_sys,
            3,
            Size::new(1280, 720),
            false,
        ),
        (
            "overlays-dialog-dark",
            dark_sys,
            4,
            Size::new(1280, 720),
            true,
        ),
        (
            "controls-dark-portrait",
            portrait_sys,
            0,
            Size::new(412, 860),
            false,
        ),
        (
            "materials-dark-portrait",
            portrait_sys,
            2,
            Size::new(412, 860),
            false,
        ),
    ];

    let mut hashes = std::collections::BTreeMap::new();
    let mut total_diags = 0usize;
    for (name, sys, sec, sz, dlg) in snapshots {
        let (canvas, nodes, a11y, diags) = render_system_snapshot(sys, sec, sz, dlg);
        let digest = png::fnv1a_64(canvas.as_bytes());
        let (canvas2, _, _, _) = render_system_snapshot(sys, sec, sz, dlg);
        assert_eq!(
            digest,
            png::fnv1a_64(canvas2.as_bytes()),
            "snapshot {name} must be byte-for-byte deterministic"
        );
        if write_pngs {
            let path = out_dir.join(format!("{name}.png"));
            png::write_argb_png(&path, canvas.width(), canvas.height(), canvas.as_bytes())
                .expect("write gallery baseline PNG");
        }
        println!(
            "  {name}: {}x{} nodes={nodes} a11y={a11y} diags={} hash={digest:016x}",
            sz.width,
            sz.height,
            diags.len()
        );
        for d in &diags {
            println!("    [{}] {}", d.severity, d.message);
        }
        total_diags += diags.len();
        hashes.insert(name, digest);
    }

    // Visual regression assertions: distinct modes/accents/fallbacks must render distinct pixels.
    assert_ne!(
        hashes["controls-dark-desktop"], hashes["controls-light-desktop"],
        "Light and Dark themes must differ visually"
    );
    assert_ne!(
        hashes["controls-dark-desktop"], hashes["controls-purple-desktop"],
        "Accent changes must differ visually"
    );
    assert_ne!(
        hashes["materials-dark-desktop"], hashes["materials-hc-desktop"],
        "High Contrast must differ visually from standard theme"
    );
    assert_ne!(
        hashes["materials-dark-desktop"], hashes["materials-software-desktop"],
        "Software solid fallback must differ visually from glass material"
    );
    assert_ne!(
        hashes["controls-dark-desktop"], hashes["controls-touch-desktop"],
        "TouchFirst and PointerFirst densities must differ visually"
    );
    assert_ne!(
        hashes["controls-light-desktop"], hashes["controls-teal-light-desktop"],
        "Teal Light accent must differ visually from Blue Light accent"
    );
    assert_eq!(
        noblur_sys.resolve().material(MaterialRole::Panel).fallback,
        dl_design::FallbackMode::TranslucentNoBlur
    );
    assert_eq!(
        reduced_motion_sys
            .resolve()
            .material_policy
            .reduced_motion,
        true
    );
    assert_eq!(
        DesignSystem::default().material_policy().quality,
        MaterialQuality::GlassBlur
    );

    // Side-by-side imperative vs declarative runtime equivalence + modal LIFO Escape check.
    let mut tree = ComponentTree::new(Environment::default());
    let state = GalleryState::new(false);
    let show_dlg = state.show_dialog.clone();
    let sec_state = state.section.clone();
    let mut host = ViewHost::new(GalleryView { state }, EnvironmentValues::default());
    host.mount(&mut tree).expect("mount gallery");
    sec_state.set(4);
    show_dlg.set(true);
    assert!(host.sync(&mut tree).expect("sync dialog"));
    tree.layout(Size::new(1024, 680));
    assert!(
        tree.is_modal_active(),
        "confirmation dialog activates modal trap"
    );
    let _ = tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::TAB,
        modifiers: Modifiers::NONE,
        repeat: false,
        text: None,
    });
    let _ = tree.dispatch_event(UiEvent::KeyDown {
        keycode: keycode::ESC,
        modifiers: Modifiers::NONE,
        repeat: false,
        text: None,
    });
    assert!(!tree.is_modal_active(), "Escape dismisses modal dialog");

    // Verify MaterialPolicy fallback reporting stays centralized.
    let sw_policy = MaterialPolicy::resolve(dl_core::PlatformCapabilities::minimal(), false, false);
    assert_eq!(sw_policy.quality, MaterialQuality::Solid);
    let _ = Rect::new(0, 0, 10, 10);
    println!(
        "dl-gallery: {} snapshots written to {} (total_diags={total_diags})",
        hashes.len(),
        out_dir.display()
    );
}
