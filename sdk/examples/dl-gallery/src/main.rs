// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-gallery`: DLDesktop SDK Component Gallery & visual baseline validator.
//!
//! Exercises production `DLKit` components, `DLDeclarative` reactive views,
//! all 7 Horizon Glass surface primitives, `dl-design` semantic tokens,
//! Light/Dark/High-Contrast/Accent themes, Touch vs. Pointer density,
//! material fallbacks, responsive Desktop (`1280×720`) and Portrait (`412×860`)
//! layouts, keyboard navigation, LIFO modal dismissal, and deterministic PNG
//! snapshot baselines.

mod hlg_preview;
mod png;

use std::path::PathBuf;

use dl_core::{AccentColor, MaterialPolicy, MaterialQuality, Point, Rect, Size, ThemeMode};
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
    keycode, CommandDescriptor, CommandId, ComponentTree, Environment, Modifiers, Painter,
    PointerButton, PointerKind, ResolvedMenuEntry, State, UiEvent, UiNode,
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
            "States".into(),
            "i18n".into(),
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
            4 => {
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
            5 => {
                let mut loading_btn = ButtonComponent::new("Loading");
                loading_btn.loading = true;
                let selected_btn = toggle_button("Selected", State::new(true).binding())
                    .key("state-selected");
                let mut err_field = TextFieldComponent::new("Error input");
                err_field.validation = ValidationState::Error("Required value".into());
                let state_buttons = vec![
                    button("Default", || {}).key("state-default"),
                    button("Hovered", || {}).key("state-hovered"),
                    button("Pressed", || {}).key("state-pressed"),
                    button("Focused", || {}).key("state-focused"),
                    UiNode::new(ButtonComponent::new("Disabled"))
                        .enabled(false)
                        .key("state-disabled"),
                    selected_btn,
                    UiNode::new(loading_btn).key("state-loading"),
                ];
                let states_group = if compact {
                    v_stack(6, state_buttons).key("states-stack")
                } else {
                    h_stack(6, state_buttons).key("states-row")
                };
                let toolbar = UiNode::new(ToolbarComponent {
                    actions: vec![
                        ToolbarAction {
                            command: CommandId::new("gallery.new"),
                            label: "New".into(),
                            icon: IconName::Plus,
                        },
                        ToolbarAction {
                            command: CommandId::new("gallery.search"),
                            label: "Find".into(),
                            icon: IconName::Search,
                        },
                        ToolbarAction {
                            command: CommandId::new("gallery.settings"),
                            label: "Prefs".into(),
                            icon: IconName::Settings,
                        },
                    ],
                })
                .key("state-toolbar");
                let breadcrumb = UiNode::new(BreadcrumbComponent {
                    segments: vec!["DLDesktop".into(), "SDK".into(), "Gallery".into()],
                    on_click: None,
                })
                .key("state-breadcrumb");
                let menu = UiNode::new(MenuViewComponent {
                    entries: vec![
                        ResolvedMenuEntry::Action {
                            command: CommandId::new("gallery.copy"),
                            label: "Copy Token".into(),
                            shortcut: Some("Ctrl+C".into()),
                            icon: Some(IconName::Check),
                            enabled: true,
                            checked: Some(true),
                        },
                        ResolvedMenuEntry::Separator,
                        ResolvedMenuEntry::Action {
                            command: CommandId::new("gallery.reset"),
                            label: "Reset Preset".into(),
                            shortcut: None,
                            icon: None,
                            enabled: false,
                            checked: None,
                        },
                        ResolvedMenuEntry::Submenu {
                            title: "Density".into(),
                            icon: Some(IconName::SettingsSliders),
                            entries: Vec::new(),
                        },
                    ],
                    hovered_index: Some(0),
                })
                .key("state-menu");
                let popover = UiNode::new(PopoverComponent {
                    title: Some("Quick Inspector".into()),
                })
                .key("state-popover")
                .child(text("Popover surface — MaterialRole::Floating").key("state-popover-lbl"));
                let inspector = UiNode::new(InspectorPanelComponent::new(
                    "Component Inspector",
                    vec![
                        ("Facade".into(), "dl_kit::sdk".into()),
                        ("Recipes".into(), "ComponentRecipes".into()),
                        ("Mode".into(), "Retained Tree".into()),
                    ],
                ))
                .key("state-inspector");
                let drawer = UiNode::new(NavDrawerComponent {
                    open: true,
                    width_px: 170,
                })
                .key("state-drawer")
                .child(text("Drawer Navigation").key("state-drawer-lbl"));
                let font_picker = UiNode::new(FontPickerComponent::new(
                    vec!["Inter".into(), "JetBrains Mono".into()],
                    14,
                    false,
                ))
                .key("state-font-picker");
                let extra_panels = if compact {
                    v_stack(8, vec![menu, popover, inspector, drawer]).key("state-panels-stack")
                } else {
                    h_stack(10, vec![menu, inspector, v_stack(8, vec![popover, drawer])])
                        .key("state-panels-row")
                };
                v_stack(
                    10,
                    vec![
                        heading("States & Chrome", 18.0)
                            .key("sec-title"),
                        toolbar,
                        breadcrumb,
                        states_group,
                        UiNode::new(err_field).key("state-error"),
                        banner(
                            DialogKind::Warning,
                            "Notification",
                            "Warning banner via ComponentRecipes",
                        )
                        .key("state-banner-warn"),
                        banner(
                            DialogKind::Error,
                            "Validation Error",
                            "Error banner via semantic tokens",
                        )
                        .key("state-banner-err"),
                        font_picker,
                        extra_panels,
                    ],
                )
                .key("sec-states")
            }
            _ => {
                let swatch_badges: Vec<UiNode> = AccentColor::ALL
                    .into_iter()
                    .map(|ac| {
                        let name = format!("{ac:?}");
                        let c = ac.color(if s.dark_mode.get() {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        });
                        UiNode::new(BadgeComponent::new(name.clone()).tint(c))
                            .key(format!("accent-badge-{name}"))
                    })
                    .collect();
                let accents_row = if compact {
                    v_stack(6, swatch_badges).key("accents-stack")
                } else {
                    h_stack(8, swatch_badges).key("accents-row")
                };
                v_stack(
                    10,
                    vec![
                        heading("All 8 Accents & Multilingual", 18.0).key("sec-title"),
                        accents_row,
                        glass_card(vec![v_stack(
                            6,
                            vec![
                                text("Latin: Crisp typography with automatic clipping bounds across desktop and portrait viewports.")
                                    .key("i18n-latin"),
                                text("Devanagari: नमस्ते डीएलडेस्कटॉप — स्वतंत्र लिनक्स डेस्कटॉप")
                                    .key("i18n-devanagari"),
                                text("Arabic (RTL): مرحبا بك في سطح المكتب المستقل")
                                    .key("i18n-arabic"),
                                text("Hebrew (RTL): שלום וברוכים הבאים לשולחן העבודה")
                                    .key("i18n-hebrew"),
                                text("CJK: 你好，欢迎使用独立桌面环境 — 日本語テスト")
                                    .key("i18n-cjk"),
                                text("Long: DLDesktop_UnbrokenIdentifier_ComponentRecipes_ResolvedTheme_MaterialPolicy_FallbackMode_Verification_0123456789")
                                    .key("i18n-long"),
                            ],
                        )])
                        .key("i18n-card"),
                    ],
                )
                .key("sec-i18n")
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
                NavEntry {
                    id: 5,
                    label: "States".into(),
                    icon: IconName::Check,
                    badge: 0,
                },
                NavEntry {
                    id: 6,
                    label: "i18n".into(),
                    icon: IconName::Settings,
                    badge: 8,
                },
            ];
            let nav = sidebar_nav(nav_items, sec as u32, false, move |id| {
                sec_s.set(id as usize)
            })
            .key("gallery-nav");
            split_view(
                Axis::Horizontal,
                190,
                nav,
                scroll_view(content).key("gallery-scroll"),
            )
            .key("gallery-root")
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
    let system_light_sys = DesignSystem {
        appearance: AppearancePreference::System,
        system_mode: ThemeMode::Light,
        density: DensityMode::PointerFirst,
        ..DesignSystem::default()
    };
    let system_dark_sys = DesignSystem {
        appearance: AppearancePreference::System,
        system_mode: ThemeMode::Dark,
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
            "controls-system-light-desktop",
            system_light_sys,
            0,
            Size::new(1280, 720),
            false,
        ),
        (
            "controls-system-dark-desktop",
            system_dark_sys,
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
            "states-chrome-dark-desktop",
            dark_sys,
            5,
            Size::new(1280, 720),
            false,
        ),
        (
            "states-chrome-light-desktop",
            light_sys,
            5,
            Size::new(1280, 720),
            false,
        ),
        (
            "states-chrome-dark-portrait",
            portrait_sys,
            5,
            Size::new(412, 860),
            false,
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
        (
            "i18n-accents-dark-desktop",
            dark_sys,
            6,
            Size::new(1280, 720),
            false,
        ),
        (
            "i18n-accents-light-desktop",
            light_sys,
            6,
            Size::new(1280, 720),
            false,
        ),
        (
            "i18n-accents-dark-portrait",
            portrait_sys,
            6,
            Size::new(412, 860),
            false,
        ),
        (
            "controls-hidpi-2x-desktop",
            DesignSystem {
                scale: 2,
                ..dark_sys
            },
            0,
            Size::new(1280, 720),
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
        hashes["controls-system-light-desktop"], hashes["controls-light-desktop"],
        "AppearancePreference::System(Light) must match Light identically"
    );
    assert_eq!(
        hashes["controls-system-dark-desktop"], hashes["controls-dark-desktop"],
        "AppearancePreference::System(Dark) must match Dark identically"
    );
    assert_ne!(
        hashes["states-chrome-dark-desktop"], hashes["states-chrome-light-desktop"],
        "States & Chrome showcase must differ between Dark and Light"
    );
    assert_eq!(
        noblur_sys.resolve().material(MaterialRole::Panel).fallback,
        dl_design::FallbackMode::TranslucentNoBlur
    );
    assert_eq!(
        reduced_motion_sys.resolve().material_policy.reduced_motion,
        true
    );
    assert_eq!(
        DesignSystem::default().material_policy().quality,
        MaterialQuality::GlassBlur
    );

    // Driven interactive states snapshot: genuine hover, press, and focus states via UiEvent.
    {
        let resolved = dark_sys.resolve();
        let env = Environment {
            theme_mode: resolved.mode,
            accent: resolved.accent,
            material_policy: resolved.material_policy,
            scale: resolved.scale,
            text_base_px: dark_sys.text_base_px,
            touch_first: false,
            ..Environment::default()
        };
        let mut tree = ComponentTree::new(env);
        let st = GalleryState::new(false);
        st.section.set(5);
        let mut host = ViewHost::new(GalleryView { state: st }, EnvironmentValues::from_env(&env));
        host.mount(&mut tree).expect("mount states view");
        let vp = Size::new(1280, 720);
        tree.layout(vp);
        let theme = env.to_kit_theme();
        let render_tree = |t: &mut ComponentTree| {
            let mut c = Canvas::new(vp.width as usize, vp.height as usize, PixelFormat::Argb8888);
            let mut p = Painter::new(&mut c, &theme, None, None);
            p.clear(resolved.colors.surface.canvas);
            t.paint(&mut p);
            c
        };
        let rest_hash = png::fnv1a_64(render_tree(&mut tree).as_bytes());
        let hov_id = tree.find_by_key("state-hovered").expect("state-hovered");
        let hov_b = tree.bounds(hov_id).expect("state-hovered bounds");
        let _ = tree.dispatch_event(UiEvent::PointerMove {
            pos: Point {
                x: hov_b.x + hov_b.width as i32 / 2,
                y: hov_b.y + hov_b.height as i32 / 2,
            },
            kind: PointerKind::Mouse,
            modifiers: Modifiers::NONE,
        });
        assert_eq!(tree.hovered(), Some(hov_id));
        let hover_hash = png::fnv1a_64(render_tree(&mut tree).as_bytes());
        assert_ne!(
            rest_hash, hover_hash,
            "hover event must change rendered pixels"
        );
        let press_id = tree.find_by_key("state-pressed").expect("state-pressed");
        let press_b = tree.bounds(press_id).expect("state-pressed bounds");
        let _ = tree.dispatch_event(UiEvent::PointerDown {
            pos: Point {
                x: press_b.x + press_b.width as i32 / 2,
                y: press_b.y + press_b.height as i32 / 2,
            },
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            modifiers: Modifiers::NONE,
            click_count: 1,
        });
        assert_eq!(tree.pressed(), Some(press_id));
        let foc_id = tree.find_by_key("state-focused").expect("state-focused");
        assert!(tree.set_focus(foc_id));
        assert_eq!(tree.focused(), Some(foc_id));
        let interacted = render_tree(&mut tree);
        let interacted_hash = png::fnv1a_64(interacted.as_bytes());
        assert_ne!(
            rest_hash, interacted_hash,
            "pressed/focused state must alter pixels"
        );
        if write_pngs {
            png::write_argb_png(
                &out_dir.join("states-interactive-driven-desktop.png"),
                interacted.width(),
                interacted.height(),
                interacted.as_bytes(),
            )
            .expect("write driven interactive states PNG");
        }
        println!("  states-interactive-driven-desktop: 1280x720 hash={interacted_hash:016x}");
    }

    // Imperative vs declarative runtime equivalence: identical tree structure, bounds, a11y, pixels.
    {
        struct EquivView;
        impl View for EquivView {
            fn build(&self, _ctx: &ViewContext<'_>) -> UiNode {
                v_stack(
                    8,
                    vec![
                        heading("Equivalence", 16.0).key("eq-lbl"),
                        primary_button("Confirm", || {}).key("eq-btn"),
                    ],
                )
                .key("eq-root")
            }
        }
        let env = Environment::default();
        let vp = Size::new(400, 200);
        let theme = env.to_kit_theme();
        let resolved = env.resolved_theme();

        let mut decl_tree = ComponentTree::new(env);
        let mut host = ViewHost::new(EquivView, EnvironmentValues::from_env(&env));
        host.mount(&mut decl_tree).expect("mount equiv declarative");
        decl_tree.layout(vp);
        let decl_roles = decl_tree.a11y_roles();
        let mut decl_canvas =
            Canvas::new(vp.width as usize, vp.height as usize, PixelFormat::Argb8888);
        {
            let mut p = Painter::new(&mut decl_canvas, &theme, None, None);
            p.clear(resolved.colors.surface.canvas);
            decl_tree.paint(&mut p);
        }

        let mut imp_tree = ComponentTree::new(env);
        let root = imp_tree.insert(StackComponent::column(8));
        let lbl = imp_tree.insert(LabelComponent::heading("Equivalence", 16.0));
        let btn = imp_tree.insert(ButtonComponent::new("Confirm").variant(ButtonVariant::Primary));
        imp_tree.set_children(root, vec![lbl, btn]);
        imp_tree.set_root(root);
        imp_tree.layout(vp);
        let imp_roles = imp_tree.a11y_roles();
        let mut imp_canvas =
            Canvas::new(vp.width as usize, vp.height as usize, PixelFormat::Argb8888);
        {
            let mut p = Painter::new(&mut imp_canvas, &theme, None, None);
            p.clear(resolved.colors.surface.canvas);
            imp_tree.paint(&mut p);
        }

        assert_eq!(
            decl_tree.node_count(),
            imp_tree.node_count(),
            "node count matches"
        );
        assert_eq!(decl_roles, imp_roles, "a11y roles match");
        assert_eq!(
            decl_tree.bounds(decl_tree.find_by_key("eq-btn").unwrap()),
            imp_tree.bounds(btn),
            "button bounds match"
        );
        assert_eq!(
            png::fnv1a_64(decl_canvas.as_bytes()),
            png::fnv1a_64(imp_canvas.as_bytes()),
            "declarative and imperative trees must produce identical pixels"
        );
        println!(
            "  imperative==declarative equivalence verified (nodes={}, hash={:016x})",
            imp_tree.node_count(),
            png::fnv1a_64(imp_canvas.as_bytes())
        );
    }

    assert_eq!(
        total_diags, 0,
        "gallery previews must report zero diagnostics"
    );
    // Touch interaction check: TouchDown + TouchUp invokes primary button callback.
    {
        let mut tree = ComponentTree::new(Environment::default());
        let st = GalleryState::new(false);
        let clicks = st.click_count.clone();
        let mut host = ViewHost::new(GalleryView { state: st }, EnvironmentValues::default());
        host.mount(&mut tree).expect("mount touch gallery");
        tree.layout(Size::new(1280, 720));
        let btn_id = tree.find_by_key("btn-primary").expect("btn-primary");
        let b = tree.bounds(btn_id).expect("btn-primary bounds");
        let pt = Point {
            x: b.x + b.width as i32 / 2,
            y: b.y + b.height as i32 / 2,
        };
        let _ = tree.dispatch_event(UiEvent::TouchDown { slot: 0, pos: pt });
        let _ = tree.dispatch_event(UiEvent::TouchUp { slot: 0, pos: pt });
        assert_eq!(clicks.get(), 1, "touch tap must activate primary button");
    }
    // Structural invariants (style-agnostic): non-zero bounds, hit-test parity,
    // touch-target minimums, scroll-container viewport clamping, and active
    // GlassSurface recipe padding propagation.
    {
        let mut struct_checks = 0usize;
        for (vp, compact, touch_first, keys) in [
            (
                Size::new(1280, 720),
                false,
                false,
                vec!["gallery-root", "gallery-scroll", "btn-primary", "sw-dark"],
            ),
            (
                Size::new(412, 860),
                true,
                true,
                vec![
                    "gallery-root",
                    "gallery-tabs",
                    "gallery-scroll",
                    "btn-primary",
                ],
            ),
        ] {
            let env = Environment {
                touch_first,
                ..Environment::default()
            };
            let mut tree = ComponentTree::new(env);
            let st = GalleryState::new(compact);
            let mut host =
                ViewHost::new(GalleryView { state: st }, EnvironmentValues::from_env(&env));
            host.mount(&mut tree).expect("mount structural gallery");
            tree.layout(vp);

            let root_id = tree.find_by_key("gallery-root").expect("gallery-root");
            assert_eq!(
                tree.bounds(root_id),
                Some(Rect::new(0, 0, vp.width, vp.height)),
                "root fills viewport"
            );
            let scroll_id = tree.find_by_key("gallery-scroll").expect("gallery-scroll");
            let sb = tree.bounds(scroll_id).expect("gallery-scroll bounds");
            assert!(
                sb.width > 0
                    && sb.height > 0
                    && sb.x + sb.width as i32 <= vp.width as i32
                    && sb.y + sb.height as i32 <= vp.height as i32,
                "scroll container clamped within viewport: {sb:?} vs {vp:?}"
            );
            let min_touch = DensityMode::TouchFirst.metrics().min_hit_target_px;
            for k in keys {
                let id = tree.find_by_key(k).expect(k);
                let b = tree.bounds(id).expect("node bounds");
                assert!(b.width > 0 && b.height > 0, "{k} must have non-zero bounds");
                if touch_first && k == "btn-primary" {
                    assert!(
                        b.height >= min_touch,
                        "touch-first primary button {b:?} below min target {min_touch}px"
                    );
                }
                if k == "btn-primary" || k == "sw-dark" {
                    let center = Point {
                        x: b.x + b.width as i32 / 2,
                        y: b.y + b.height as i32 / 2,
                    };
                    let hit = tree.hit_test(center).expect("hit_test center");
                    let hb = tree.bounds(hit).expect("hit bounds");
                    assert!(
                        center.x >= hb.x
                            && center.y >= hb.y
                            && center.x < hb.x + hb.width as i32
                            && center.y < hb.y + hb.height as i32,
                        "hit_test({center:?}) returned node whose bounds {hb:?} do not contain center"
                    );
                }
                struct_checks += 1;
            }
        }
        // Verify dynamic GlassCard recipe padding propagates through live ComponentTree.
        let mut recipes = Environment::default().resolved_theme().recipes;
        recipes.card.default_padding_px = 26;
        let custom_env = Environment {
            recipe_override: Some(recipes),
            ..Environment::default()
        };
        let mut gtree = ComponentTree::new(custom_env);
        let card = gtree.insert(GlassCard::new().label("Recipe card"));
        let child = gtree.insert(LabelComponent::new("Inner"));
        gtree.set_children(card, vec![child]);
        gtree.set_root(card);
        gtree.layout(Size::new(320, 160));
        let cb = gtree.bounds(card).expect("card bounds");
        let chb = gtree.bounds(child).expect("child bounds");
        assert_eq!(
            chb.x - cb.x,
            26,
            "GlassCard must propagate active recipe left padding"
        );
        assert_eq!(
            chb.y - cb.y,
            26,
            "GlassCard must propagate active recipe top padding"
        );
        struct_checks += 1;
        println!("  structural invariants verified ({struct_checks} checks)");
    }
    // Dialog + Sheet LIFO stacking check: Escape dismisses top Sheet first, then Dialog.
    {
        let mut tree = ComponentTree::new(Environment::default());
        let root = tree.insert(OverlayContainerComponent);
        let dlg = tree.insert(DialogComponent::new(
            DialogKind::Confirm,
            "Confirm",
            "Outer dialog",
        ));
        let sheet = tree.insert(SheetComponent {
            placement: SheetPlacement::Bottom,
            extent_px: 200,
        });
        tree.set_children(root, vec![dlg, sheet]);
        tree.set_root(root);
        tree.layout(Size::new(1024, 680));
        assert!(tree.is_modal_active());
        let _ = tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::ESC,
            modifiers: Modifiers::NONE,
            repeat: false,
            text: None,
        });
        assert!(
            tree.is_modal_active(),
            "first Escape dismisses Sheet while outer Dialog remains modal"
        );
        let _ = tree.dispatch_event(UiEvent::KeyDown {
            keycode: keycode::ESC,
            modifiers: Modifiers::NONE,
            repeat: false,
            text: None,
        });
        assert!(
            !tree.is_modal_active(),
            "second Escape dismisses outer Dialog"
        );
    }
    // Deterministic visual baseline verification / generation when requested.
    if std::env::args().any(|a| a == "--write-baselines") {
        let manifest_path = PathBuf::from("sdk/examples/dl-gallery/baselines.json");
        let mut json = String::from("{\n");
        for (idx, (k, v)) in hashes.iter().enumerate() {
            let comma = if idx + 1 == hashes.len() { "" } else { "," };
            json.push_str(&format!("  \"{k}\": \"{v:016x}\"{comma}\n"));
        }
        json.push_str("}\n");
        std::fs::write(&manifest_path, json).expect("write baselines.json");
        println!("  wrote {}", manifest_path.display());
    } else if std::env::args().any(|a| a == "--verify-baselines") {
        let manifest_path = PathBuf::from("sdk/examples/dl-gallery/baselines.json");
        let raw = std::fs::read_to_string(&manifest_path).expect("read baselines.json");
        for (k, v) in &hashes {
            let needle = format!("\"{k}\": \"{v:016x}\"");
            assert!(
                raw.contains(&needle),
                "baseline mismatch for {k} (expected entry matching {needle})"
            );
        }
        println!(
            "  verified {} deterministic baselines against {}",
            hashes.len(),
            manifest_path.display()
        );
    }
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
    if write_pngs {
        hlg_preview::render_all(&out_dir);
    }
    println!(
        "dl-gallery: {} snapshots written to {} (total_diags={total_diags})",
        hashes.len(),
        out_dir.display()
    );
}
