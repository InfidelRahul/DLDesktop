# DLKit Official Component Specification (`v0.2`)

**Crate:** `crates/dl-kit` (`dl-kit` `v0.2.0`, `MIT OR Apache-2.0`)  
**Retained Framework Spec:** [DLKIT_FRAMEWORK.md](DLKIT_FRAMEWORK.md) ([ADR-0005](ADR/0005-dlkit-retained-framework.md)) — stateful `Component` implementations now live under `crates/dl-kit/src/components/` and run inside `crates/dl-kit/src/runtime/` (`AppRuntime`, `WindowContent`, `ComponentTree`, `Painter`).  
**Design Language:** Horizon Glass (original, independent, wallpaper-agnostic translucent material system)  
**Typography & Iconography:** `Inter`, `JetBrains Mono`, `Bootstrap Icons 1.13.2` (via `dl-ui`)  
**Platform Boundary:** Pure platform-independent Rust — zero Android SDK/NDK, zero distro coupling, zero dependency on `dl-shell` or `dl-compositor` internals (per [ADR-0001](ADR/0001-platform-ownership-separation.md)).

This document maps all **15 categories** of the DLDesktop UI component inventory to exact `dl-kit` modules, contracts, interaction rules, accessibility roles, responsive behavior, motion timings, priorities (`P0`/`P1`/`P2`), and **honest implementation status** using the audit status key:

- `COMPLETE AND VERIFIED` — rendered widget or helper implemented and exercised by passing automated tests in `crates/dl-kit`.
- `PARTIALLY IMPLEMENTED` — state model, layout primitive, or base renderer exists; full interactive/backend wiring (e.g., Wayland clipboard, IME, media decoder, live hardware backend) remains.
- `MISSING` — not yet implemented.

---

## Cross-Cutting Component Contract

Every interactive `dl-kit` component conforms to these shared rules:

| Concern | Contract |
|---|---|
| **Design tokens** | `dl_design` (`SpacingScale`, `RadiusScale`, `TypeScale`, `ElevationToken`, `MotionSpec`, `ComponentRecipes`, `SemanticColors`) via `dl_kit::sdk` and `theme::KitTheme::from_resolved(ResolvedTheme)` (zero legacy `DesignTokens` field). `4px` spacing grid; `200–280ms` buoyant spring transitions collapsed to `<= 40ms` when `reduce_motion` is active (`MotionSpec::effective_duration_ms`). |
| **Visual states** | `WidgetState` standardizes `hovered`, `pressed`, `focused`, `active`, `disabled`; `ValidationState` adds `Valid`, `Warning(String)`, `Error(String)`. Focus adds a double-ring accent border (`focus::draw_focus_ring`). |
| **Multi-modal input** | Mouse hover/click, keyboard focus traversal (`FocusManager::focus_next`/`focus_prev`, `push_trap`/`pop_trap`), and touch (`MIN_TOUCH_TARGET_PX = 48` via `gestures::ensure_touch_target`, wrapped around `dl_core::GestureArbiter`). |
| **Accessibility** | `a11y::{A11yRole, LiveRegion, A11yNode, A11yTree}` covers 30 semantic roles, descriptions, shortcut hints, `value_text`, `checked`, `disabled`, live regions (`Off`/`Polite`/`Assertive`), and `interactive_ids()` for switch-access scanning. WCAG 2.x luminance/contrast helpers (`tokens::{relative_luminance, wcag_contrast_ratio, meets_wcag_aa, adaptive_ink}`) enforce legible glass text (`>= 4.5:1` body, `>= 3.0:1` large). |
| **Responsive layout** | `layout::ResponsiveClass::from_logical_width` (`Compact < 520`, `Medium < 820`, `Expanded < 1280`, `Wide >= 1280`). No hardcoded display resolution or aspect ratio. |
| **Degradation** | `dl_core::MaterialPolicy` degrades cleanly across `GlassBlur` → `TranslucentFlat` → `Solid` (accessibility high contrast / reduced transparency / software rendering). |

---

## Category Inventory (1–15)

### 1. Basic Controls (`controls.rs`, `widgets.rs`) — `P0`

| Items | API | A11y Role | Motion / Interaction | Status |
|---|---|---|---|---|
| Primary, secondary, tertiary, destructive, text, icon-only, loading buttons | `ButtonVariant`, `draw_button`, `draw_button_variant`, `draw_icon_button` | `Button` | `HOVER` (`130ms`), press darken `0.84×`, `disabled` dims alpha/2 & blocks activation | `COMPLETE AND VERIFIED` |
| Split button | `draw_split_button` → `(primary_rect, dropdown_rect)` | `Button` | Independent primary & chevron hit targets | `COMPLETE AND VERIFIED` |
| Segmented control / button groups | `draw_segmented_control`, `draw_tabs` | `TabList` / `Tab` | Single active index, hit-entry list returned | `COMPLETE AND VERIFIED` |
| Checkbox (incl. indeterminate) | `CheckState::{Unchecked, Checked, Indeterminate}`, `draw_checkbox`, `draw_checkbox_tristate` | `Checkbox` | `Indeterminate.toggle() → Checked`, `Dash`/`Check` icon | `COMPLETE AND VERIFIED` |
| Radio groups | `draw_radio` | `Radio` | Mutually exclusive group selection in caller state | `COMPLETE AND VERIFIED` |
| Switch / toggle with label & description | `draw_switch`, `draw_switch_row` | `Switch` | `TOGGLE` (`200ms` `ToggleSnap`), right-aligned pill | `COMPLETE AND VERIFIED` |
| Single-value & range sliders | `draw_slider`, `draw_range_slider` | `Slider` | Clamped `0.0..=1.0` normalized values, dual knobs for range | `COMPLETE AND VERIFIED` |
| Number stepper | `StepperState::{increment, decrement, draw}` | `Stepper` | Clamped `[min, max]`, returns `(dec_rect, inc_rect)` | `COMPLETE AND VERIFIED` |
| Select / dropdown | `draw_select` + `overlays::draw_menu` | `Select` / `Menu` | Closed pill opens anchored menu popover | `COMPLETE AND VERIFIED` |
| Repeat button / hold-to-confirm | `HoldToConfirm::{new, advance, progress}` | `Button` | Time-accumulating destructive safety guard; resets on release | `PARTIALLY IMPLEMENTED` (state machine done; press-and-hold timer widget renderer + repeat-button interval helper pending) |

### 2. Text Input & Editing (`inputs.rs`, `widgets.rs`) — `P0` / `P1` / `P2`

| Items | API | Priority | A11y Role | Status |
|---|---|---|---|---|
| Text field, password field, search field, URL/path input, prefix/suffix, char counter, validation & error/warning states | `TextField`, `InputField::{plain, password, search, url_or_path}`, `ValidationState` | `P0` | `TextInput` | `COMPLETE AND VERIFIED` |
| Multiline text area & code editor line gutter, word/char counter | `TextArea::{from_text, char_count, word_count, insert_newline, draw}` | `P1` | `TextArea` | `PARTIALLY IMPLEMENTED` (line storage, newline split, gutter & rendering done; cursor navigation, selection, scrolling, syntax highlighting & IME `zwp_text_input_v3` pending) |
| Token / chip input | `TokenInput::{add, remove_at}` | `P1` | `TextInput` | `PARTIALLY IMPLEMENTED` (deduplicated chip state model done; interactive chip-pill draw helper pending) |
| Autocomplete & command input | `filter_autocomplete` + `InputField` | `P1` | `TextInput` + `List` | `PARTIALLY IMPLEMENTED` (ranking filter done; dropdown overlay binding pending) |
| Date picker, time picker, color picker | `DateValue::is_valid`, `TimeValue::is_valid`, `ColorPickerModel` | `P1` | `Select` | `PARTIALLY IMPLEMENTED` (leap-year/range validation & swatch model done; full calendar grid & clock-wheel popovers pending) |
| Rich-text editor, inline editable text, number input mask, date-time compound picker | — | `P2` | `TextArea` / `TextInput` | `MISSING` |

### 3. Containers & Surfaces (`surfaces.rs`, `widgets.rs`, `layout.rs`) — `P0`

| Items | API | A11y Role | Status |
|---|---|---|---|
| Card, panel, floating/elevated surface, glass container | `draw_card`, `draw_panel`, `KitTheme` | `Card` | `COMPLETE AND VERIFIED` |
| Group box, section header, inset surface | `draw_group_box`, `draw_section_header`, `draw_inset_surface` | `Heading` / `Card` | `COMPLETE AND VERIFIED` |
| Accordion / collapsible group header | `draw_accordion_header` | `Button` | `COMPLETE AND VERIFIED` (expand/collapse body animation caller-driven) |
| Empty-state container & loading skeleton placeholder | `draw_empty_state`, `draw_skeleton_placeholder` | `Status` | `COMPLETE AND VERIFIED` |
| Scroll container, split container, aspect-ratio container | `layout::{ScrollState, split_view, aspect_ratio_fit}` | — | `COMPLETE AND VERIFIED` (geometry & virtualization math; drag-resizable divider widget pending) |
| Resizable container interactive splitter handle | — | — | `PARTIALLY IMPLEMENTED` (`split_view` supports clamped dynamic `primary_px`; pointer/touch handle chrome pending) |

### 4. Dialogs & Overlays (`overlays.rs`, `widgets.rs`) — `P0`

| Items | API | A11y Role | Motion | Status |
|---|---|---|---|---|
| Alert, confirmation, info, warning, error, destructive confirmation, form dialog shells | `DialogKind`, `draw_dialog`, `draw_typed_dialog` | `Dialog` | `PANEL_SHOW` (`220ms`), focus trapped via `FocusManager::push_trap` | `COMPLETE AND VERIFIED` |
| Popover, context menu, dropdown menu, submenu indicator | `draw_popover`, `MenuItem`, `draw_menu` | `Popover` / `Menu` / `MenuItem` | Anchored popover with separator, shortcut & submenu chevron | `COMPLETE AND VERIFIED` |
| Tooltip | `draw_tooltip` | `Tooltip` | `HOVER` (`130ms`) | `COMPLETE AND VERIFIED` |
| Command palette / global search overlay scorer | `fuzzy_score` | `Dialog` + `TextInput` | Prefix/subsequence/consecutive-run scoring | `PARTIALLY IMPLEMENTED` (scorer implemented; full modal overlay composition lives in `dl-shell`) |
| Bottom sheet | `draw_sheet` | `Dialog` | Scrim + top touch grab-handle pill | `COMPLETE AND VERIFIED` |
| Toast / snackbar queue | `ToastItem`, `ToastQueue::{push, tick, dismiss, items}` | `Alert` (`Assertive`) | `TOAST_IN` (`280ms`), min `500ms` TTL | `COMPLETE AND VERIFIED` (state queue done; visual stack lives in `dl-shell`) |
| File/folder picker dialog, color picker dialog, hover card, onboarding overlay, side sheet, inspector panel | Built by composing `draw_dialog`/`draw_sheet`/`dl-files` | `Dialog` | — | `MISSING` (no standalone reusable `dl-kit` wrappers yet) |

### 5. Navigation Components (`navigation.rs`, `widgets.rs`) — `P0`

| Items | API | A11y Role | Status |
|---|---|---|---|
| Sidebar navigation rail (with counter badges) | `NavItem`, `draw_sidebar_nav` | `Navigation` | `COMPLETE AND VERIFIED` |
| Tab bar / segmented navigation | `draw_tabs` | `TabList` / `Tab` | `COMPLETE AND VERIFIED` |
| Breadcrumb navigation | `draw_breadcrumb` | `Navigation` | `COMPLETE AND VERIFIED` |
| Pagination (`< n / m >`) | `draw_pagination` | `Navigation` | `COMPLETE AND VERIFIED` |
| Bottom navigation bar (touch layouts) | `draw_bottom_nav` | `Navigation` | `COMPLETE AND VERIFIED` |
| Workspace switcher pills | `draw_workspace_pills` | `TabList` / `Tab` | `COMPLETE AND VERIFIED` |
| Navigation drawer, document tabs, toolbar wrapper, back/forward history group, tree nav | Partial equivalents in `dl-files`, `dl-terminal`, `dl-shell` | `Toolbar` / `Navigation` | `PARTIALLY IMPLEMENTED` (app-specific today; promote shared widgets in next pass) |

### 6. Icons & Visual Indicators (`icons.rs`, `icon_system.rs`, `icon_catalog.rs`) — `P0`

| Items | API | Status |
|---|---|---|
| Typed Horizon Glass vector icon library (`532` canonical `24×24` glyphs × 5 variants + `40` dimensional `1024×1024` app icons × 3 appearances = `3,312` SVGs) | `DLIcon`, `DLGlyph`, `DLAppIcon`, `DLIconTheme`, `DLIconRegistry`, `DLIconCache`, `DLIconAnimation`, `DLIconAccessibility`, `DLIconRenderer`, `IconName`, `AppIconId`, `IconVariant`, `IconColor`, `Appearance` | `COMPLETE AND VERIFIED` (analytical SDF rendering at arbitrary sizes/DPI; validated by `scripts/validate-icons.py` + 8 PNG contact sheets; see [ICON_SYSTEM.md](../assets/icons/documentation/ICON_SYSTEM.md)) |
| Standardized optical sizes (`Xs=12`, `Sm=14`, `Md=16`, `Lg=20`, `Xl=28`, `App=48`) | `IconSize`, `draw_icon` (Bootstrap Icons 1.13.2 legacy compat) | `COMPLETE AND VERIFIED` |
| Semantic severity (`Info`, `Success`, `Warning`, `Error`) & presence (`Online`, `Away`, `Busy`, `Offline`) | `Severity`, `PresenceStatus`, `draw_dot_indicator` | `COMPLETE AND VERIFIED` |
| Counter badge (`1..99`, `99+`) & keyboard shortcut chip | `draw_counter_badge`, `draw_shortcut_chip` | `COMPLETE AND VERIFIED` |
| File-type icon mapping | `icon_for_extension` | `COMPLETE AND VERIFIED` |
| Adopting Horizon Glass `IconName` across `dl-shell` & first-party apps (replacing remaining legacy `BootstrapIcon` call sites) | `IconName` | `COMPLETE AND VERIFIED` for all 6 first-party apps (zero `BootstrapIcon` / `draw_bootstrap_compat` in `apps/`, enforced by `rule-10`/`rule-12`); `52` legacy immediate-mode `draw_*` widget helpers marked `#[deprecated(since = "0.2.0")]` |

### 7. Lists, Grids & Data Presentation (`data.rs`, `widgets.rs`, `layout.rs`) — `P0` / `P1` / `P2`

| Items | API | Priority | A11y Role | Status |
|---|---|---|---|---|
| List row, selectable list, multi-select model | `draw_list_row`, `SelectionModel` | `P0` | `List` / `ListItem` | `COMPLETE AND VERIFIED` |
| Uniform grid layout & virtualized visible range math | `layout::grid_rects`, `layout::ScrollState::visible_range` | `P0` | `List` | `COMPLETE AND VERIFIED` |
| Sortable data table (headers, ascending/descending arrows, selected rows) | `SortOrder`, `TableColumn`, `draw_data_table` | `P1` | `Table` / `Row` / `Cell` | `COMPLETE AND VERIFIED` |
| Tree view, timeline, Kanban board | `TreeRow`, `TimelineItem`, `KanbanColumn` | `P2` | `List` | `PARTIALLY IMPLEMENTED` (data models defined; interactive renderers pending) |
| File thumbnail gallery, property list / key-value table, filter bar | `apps/dl-files` implements core file list & search | `P1` | `Table` / `List` | `PARTIALLY IMPLEMENTED` |

### 8. Window Management Components (`window_kit.rs`, plus `dl-shell` / `dl-compositor`) — `P0`

| Items | API | Status |
|---|---|---|
| Original rounded-square pill window controls (close/minimize/zoom — never circular traffic lights) | `draw_window_pill_controls`, `draw_titlebar` | `COMPLETE AND VERIFIED` |
| Snap zone geometry & preview overlay (`LeftHalf`, `RightHalf`, `TopHalf`, `BottomHalf`, `Maximize`) | `SnapZone::rect_in`, `draw_snap_preview` | `COMPLETE AND VERIFIED` |
| Floating Dock capsule | `draw_dock_capsule` (full interactive Dock in `dl-shell`) | `COMPLETE AND VERIFIED` |
| Window frame, shadows, resize handles, tiling/floating/fullscreen, overview, app switcher, launcher grid, desktop selection rect | Implemented across `dl-core::WindowManager`, `dl-compositor`, `dl-shell` | `COMPLETE AND VERIFIED` |
| Window tabbing / grouping | — | `MISSING` |

### 9. Touch & Gesture Components (`gestures.rs`, plus `dl-core::GestureArbiter`) — `P0`

| Items | API | Status |
|---|---|---|
| Minimum `48px` touch target expansion | `MIN_TOUCH_TARGET_PX`, `ensure_touch_target` | `COMPLETE AND VERIFIED` |
| Centralized gesture arbitration (tap, double-tap, long-press, swipe, edge swipe, pinch, two-finger scroll) | Re-exported `GestureArbiter`, `GestureKind`, `GestureOwner`, `ScreenEdge` | `COMPLETE AND VERIFIED` |
| Drag-and-drop session state, stylus pressure/hover sample, haptic hook enum | `DragDropSession`, `StylusSample`, `HapticKind` | `PARTIALLY IMPLEMENTED` (types defined; compositor/Wayland `wl_data_device` DnD & haptic IPC wiring pending) |
| Pull-to-refresh threshold state machine | `PullToRefresh::{new, update, release}` | `COMPLETE AND VERIFIED` |
| On-screen keyboard integration & touch selection handles | — | `MISSING` (`zwp_text_input_v3` / virtual keyboard pending) |

### 10. Feedback & Progress (`feedback.rs`, `overlays.rs`) — `P0`

| Items | API | A11y Role | Status |
|---|---|---|---|
| Linear progress bar | `draw_progress_bar` | `ProgressBar` | `COMPLETE AND VERIFIED` |
| Alert banner & inline validation/status message | `draw_alert_banner`, `draw_inline_message` | `Alert` / `Status` | `COMPLETE AND VERIFIED` |
| Transfer / download / install progress math | `TransferProgress::{fraction, is_complete}` | `ProgressBar` | `COMPLETE AND VERIFIED` |
| Toast / snackbar queue | `ToastQueue` | `Alert` | `COMPLETE AND VERIFIED` |
| Circular/indeterminate spinner | — | `ProgressBar` | `MISSING` |

### 11. Media & Content Components (`media.rs`) — `P1` / `P2`

| Items | API | Priority | Status |
|---|---|---|---|
| Color swatch (with active checkmark) | `draw_color_swatch` | `P1` | `COMPLETE AND VERIFIED` |
| Avatar (initials, circular pill, high-contrast ink) | `draw_avatar` | `P1` | `COMPLETE AND VERIFIED` |
| Audio waveform bars | `draw_waveform` | `P2` | `COMPLETE AND VERIFIED` |
| Media transport buttons (`prev`, `play`/`pause`, `next`) | `draw_media_controls` | `P1` | `PARTIALLY IMPLEMENTED` (uses temporary `BootstrapIcon::Dash` for prev/pause until dedicated skip/pause glyphs are added in `dl-ui`) |
| Attachment chip | `AttachmentChip` | `P1` | `PARTIALLY IMPLEMENTED` (model only) |
| Image viewer, video/audio playback engines, PDF viewer, document preview | — | `P2` | `MISSING` (requires media/PDF codec crates outside `dl-kit` core) |

### 12. System Settings Components (`settings.rs`, plus `apps/dl-settings`) — `P1`

| Items | API | Status |
|---|---|---|
| Settings row (icon badge, title, subtitle, trailing value, chevron) | `draw_settings_row` | `COMPLETE AND VERIFIED` |
| Battery meter (low-battery red `<= 20%`, power-saver green, terminal nub) | `draw_battery_meter` | `PARTIALLY IMPLEMENTED` (`charging` boolean accepted, bolt glyph not yet rendered) |
| Storage usage bar | `draw_storage_bar` | `COMPLETE AND VERIFIED` |
| Preference toggle, resolution/refresh/scaling/theme/wallpaper selectors | Live in `apps/dl-settings` using `dl-kit` tokens & controls | `COMPLETE AND VERIFIED` |
| Audio/network/Bluetooth device selectors, shortcut editor, account profile selector | Host DBus integrations pending on bare-metal Linux | `PARTIALLY IMPLEMENTED` |

### 13. Desktop System Surfaces (`system_ui.rs`, plus `dl-shell`) — `P0` / `P1`

| Items | API | Status |
|---|---|---|
| Volume & brightness OSD overlay | `OsdKind`, `draw_osd_overlay` | `COMPLETE AND VERIFIED` |
| Clipboard history ring buffer (deduplicated FIFO eviction) | `ClipboardHistory::{new, push, entries}` | `COMPLETE AND VERIFIED` (model; Wayland clipboard watcher pending) |
| Lock banner (clock + date glass card) | `draw_lock_banner` | `COMPLETE AND VERIFIED` |
| Global menu bar, Control Center, Notification Center, Quick Settings, launcher, overview, session/power menus | Implemented in `crates/dl-shell` | `COMPLETE AND VERIFIED` |
| Screenshot overlay & screen recording controls | — | `MISSING` |

### 14. Accessibility Components (`a11y.rs`, `focus.rs`, `tokens.rs`) — `P0` / `P1`

| Items | API | Status |
|---|---|---|
| Focus ring & keyboard indicator | `focus::draw_focus_ring` | `COMPLETE AND VERIFIED` |
| Keyboard tab traversal, modal focus trap & focus restoration | `FocusManager::{set_order, focus_next, focus_prev, push_trap, pop_trap}` | `COMPLETE AND VERIFIED` |
| Semantic wrapper (30 roles, label, description, `value_text`, `shortcut_hint`, `live`) | `A11yRole`, `LiveRegion`, `A11yNode` | `COMPLETE AND VERIFIED` |
| Switch-access interactive node snapshot | `A11yTree::interactive_ids` | `COMPLETE AND VERIFIED` |
| High-contrast / reduced-motion / dynamic text scaling / WCAG contrast math | `MaterialPolicy`, `MotionSpec::effective_duration_ms`, `TypeScale::scaled`, `wcag_contrast_ratio`, `meets_wcag_aa`, `adaptive_ink` | `COMPLETE AND VERIFIED` |
| AT-SPI2 / screen-reader DBus bridge & screen magnification | — | `MISSING` |

### 15. Layout & Structural Primitives (`layout.rs`) — `P0`

| Items | API | Status |
|---|---|---|
| Row, column, grid | `row_rects`, `column_rects`, `grid_rects` | `COMPLETE AND VERIFIED` |
| Flex layout (pixel-exact remainder distribution) | `FlexSpec::{Fixed, Grow, Spacer}`, `flex_rects` | `COMPLETE AND VERIFIED` |
| Split view, aspect-ratio box, center alignment | `split_view`, `aspect_ratio_fit`, `center_in` | `COMPLETE AND VERIFIED` |
| Safe area & insets, size constraints, 2D transform, clipping container | `InsetsPx`, `SizeConstraint`, `Transform2D`, `clip_rect` | `COMPLETE AND VERIFIED` |
| Responsive breakpoints & Z-order layer hierarchy | `ResponsiveClass`, `ZLayer` | `COMPLETE AND VERIFIED` |
| Scroll state & virtualized visible-item windowing | `ScrollState::{max_offset, scroll_by, visible_range}` | `COMPLETE AND VERIFIED` |

---

## Verification

- Unit + integration tests in `crates/dl-kit` (`6/6` passing):
  - `tokens::tests::wcag_and_motion_helpers_behave_accurately`
  - `layout::tests::flex_split_aspect_clip_and_virtualization_work`
  - `focus::tests::focus_manager_cycles_traps_and_restores`
  - `widgets::tests::layout_primitives_and_widgets_render_without_overflow`
  - `widgets::tests::checkbox_radio_tabs_textfield_popover_and_dialog_work`
  - `integration_tests::full_dlkit_inventory_renders_and_behaves_cohesively`
- First-party consumer `apps/dl-about` compiles and passes (`1/1`) against `dl-kit`.
- Workspace check `--no-default-features` and `scripts/compliance-check.sh --sbom` enforce zero Android leakage and clean-room Horizon Glass naming.

---

## v0.2 Retained Component Inventory & HLG Button System (Source-Backed)

> The earlier sections above retain historical mapping of legacy `#[deprecated]` immediate-mode helpers (`draw_*`). Active applications and `dl-shell` consume the retained `Component` framework re-exported via `dl_kit::sdk::*`.

### Shared HLG Button System (`dl-design` + `dl-kit`)

- **Size Tiers (`dl_design::ButtonSize` / `ButtonRecipe::resolve_size`):** `Compact` (`28px`), `Default` (`36px`), `Large` (`46px`), `Touch` (`44px+`).
- **Variants (`dl_kit::controls::ButtonVariant`):** `Primary`, `Secondary`, `Tertiary`, `Ghost`, `Destructive`.
- **Shared Surface Renderer (`components/controls.rs::paint_hlg_button_surface`):** unified optical-glass surface used by `ButtonComponent`, `GlassButton` (double-draw removed), `GlassIconButton` (Light-mode invisible-icon bug fixed), `SplitButtonComponent`, `ToggleButtonComponent`, and `FabComponent`.
- **7 Interaction States:** `Resting`, `Hover`, `Pressed` (restrained inset, zero layout shift), `Focused` (hollow exterior double-ring in `focus.rs::draw_focus_ring`), `Selected`, `Disabled` (high-legibility muted ink), `Loading` (integrated spinner preserving exact button width/height and blocking activation).
- **App Integration:** Semantic hierarchy adopted in `apps/dl-settings/src/app.rs`, `crates/dl-shell/src/kit_view.rs`, and rounded chrome buttons in `apps/dl-terminal/src/main.rs` (using semantic `theme.foreground.with_alpha(72)` edge highlight).

### Source-Backed Module Inventory (`crates/dl-kit/src/components/*.rs`)

| Module | Public Components / Types | Status | Validation Tier |
|---|---|---|---|
| `controls.rs` | `ButtonComponent`, `SplitButtonComponent`, `SwitchComponent`, `CheckboxComponent`, `RadioGroupComponent`, `SliderComponent`, `RangeSliderComponent`, `StepperComponent`, `SegmentedControlComponent`, `SelectComponent`, `HoldToConfirmComponent`, `RepeatButtonComponent`, `RatingControlComponent`, `ColorWellComponent`, `DatePickerComponent`, `TimePickerComponent`, `MediaControlsComponent` | Complete (optical glass + focus rings); `Date`/`Time`/`Color` pickers & `MediaControls` Partial on full OS codec/calendar integration | Unit + Integration + 4K Screenshot (`hlg-buttons-*`, `hlg-components-*`) |
| `forms.rs` *(new)* | `StatusTone`, `StatusIndicatorComponent`, `KeyValueRowComponent`, `ProgressRingComponent`, `SelectableCardComponent`, `ButtonGroupComponent`, `ValidationSummaryComponent`, `FormFieldComponent`, `FormContainerComponent` | Complete | Unit (`structural_foundations`) + 4K Screenshot (`hlg-components-*`) |
| `text.rs` | `LabelComponent`, `RichSpan`, `RichTextComponent`, `TextFieldComponent`, `TextAreaComponent`, `TokenInputComponent`, `AutocompleteComponent`, `ComboBoxComponent`, `FontPickerComponent` | Complete core; IME preedit & clipboard live Wayland verification pending | Unit + Integration + 4K Screenshot |
| `hlg.rs` & `glass.rs` | `GlassSurface`, `GlassWindow`, `GlassButton`, `GlassIconButton`, `GlassDialog`, `GlassMenu`, `GlassToolbar`, `GlassTooltip`, `GlassNotification`, `GlassSlider`, `GlassToggle`, `GlassInput`, `GlassSearch`, `GlassDock`, `GlassDockItem`, `DesktopIcon`, `SystemBar`, `ControlCenter` | Complete (`GlassButton` double-draw & `GlassIconButton` adaptive ink fixed) | Unit + Integration + 4K Screenshot |
| `elements.rs` | `FabComponent`, `ToggleButtonComponent`, `BadgeComponent`, `ChipComponent`, `AvatarComponent`, `IconComponent`, `ImageContainerComponent` | Complete (`Fab`/`ToggleButton` migrated to `paint_hlg_button_surface`) | Unit + 4K Screenshot |
| `data.rs` | `ListItemComponent`, `ListViewComponent`, `DataTableComponent`, `TreeViewComponent`, `TimelineComponent`, `EmptyStateComponent`, `SkeletonComponent`, `ProgressBarComponent`, `SpinnerComponent`, `LoadingStateComponent`, `ErrorStateComponent`, `CalendarGridComponent`, `SparklineComponent` | Complete (`ProgressBar` upgraded to recessed luminous track) | Unit + Integration + 4K Screenshot |
| `containers.rs` | `SurfaceComponent`, `StackComponent`, `OverlayContainerComponent`, `GridContainerComponent`, `ScrollContainerComponent`, `SplitContainerComponent`, `AccordionComponent`, `ResizableRegionComponent`, `AspectRatioComponent`, `DividerComponent`, `ZStackComponent`, `DisclosureComponent`, `InspectorPanelComponent` | Complete | Unit + Integration + `dl-gallery` |
| `navigation.rs` | `NavEntry`, `TabBarComponent`, `SidebarNavComponent`, `BreadcrumbComponent`, `ToolbarAction`, `ToolbarComponent`, `PaginationComponent`, `NavDrawerComponent`, `HistoryControlsComponent` | Complete | Unit + Integration + `dl-gallery` |
| `overlays.rs` | `MenuViewComponent`, `DialogComponent`, `PopoverComponent`, `TooltipComponent`, `SheetPlacement`, `SheetComponent`, `ToastHostComponent`, `CommandPaletteComponent`, `InlineErrorComponent`, `BannerComponent`, `PrintPanelComponent`, `ColorPanelComponent`, `RadialMenuItem`, `RadialMenuComponent` | Complete; `PrintPanel` backend CUPS integration pending | Unit + Integration + `dl-gallery` |
| `window_chrome.rs` | `TitleBarComponent`, `SnapPreviewComponent`, `WorkspaceSelectorComponent`, `DockItemComponent` | Complete | Unit + Integration + `dl-gallery` |

### Visual-Inspection Fixes Caught in This Pass

1. **Dark-mode optical neutral (`crates/dl-graphics/src/materials.rs`):** `neutral` in `MaterialClass::resolve_config` was `228.0` (bright silver-white) in Dark mode, washing out all 10 dark material classes even after tint tables were darkened. Fixed to `20.0` smoked obsidian with a regression test asserting luminance bounds across all classes.
2. **Alpha-inverted `surface.control` / `control_bg()` overlays:** Replaced multiplied fills in `TextFieldComponent`, `SelectComponent`, `CheckboxComponent`, `RadioGroupComponent`, `ButtonComponent` (`Ghost` & `Tertiary`), and `dl-settings` Desktop Preview (`c.surface.elevated`) so Light stays luminous white glass and Dark stays smoked obsidian glass.
3. **Hollow focus ring (`crates/dl-kit/src/focus.rs`):** Eliminated interior wash fill that dulled focused Ghost/Tertiary buttons.
4. **Disabled `Primary`/`Destructive` button contrast & spinner sweep (`components/controls.rs`):** Raised disabled label legibility and tightened spinner arc.
5. **Status indicator contrast (`components/forms.rs`):** Scaled icon/border ink cleanly per theme mode (`1.24×` Dark, `0.74×` Light).

### Remaining Limitations & Hardware Validation Pending

- **Theme architecture:** All active `DLKit` components resolve through the versioned `dl_design::contract::ThemeDefinition` contract ([THEME_ARCHITECTURE.md](THEME_ARCHITECTURE.md)), with **Horizon Luminous Glass (HLG)** as the default and sole built-in theme (`focus::draw_focus_ring` reads `effects.focus_ring_offset_px` / `colors.interaction.focus`; `TitleBarComponent` reads `window_chrome.active_border_alpha` / `inactive_border_alpha`).
- **Still Missing / Out of Scope in `dl-kit`:** full PDF/video/audio media players, WYSIWYG rich-text editor, Kanban board drag-drop, screen-magnification/screenshot overlays, and live CUPS printing backend.
- **Validation Status:** Automated tests (`dl-graphics 13/13`, `dl-design 4/4`, `dl-kit 43/43 + 9/9 + 7/7`, `dl-shell 12/12`, `dl-settings 10/10`, `dl-files 7/7`, `dl-edit 25/25`, `dl-terminal 13/13`, `dl-monitor 4/4`, `dl-about 2/2`), `dl-gallery` (`25/25` baselines, `total_diags=0`), `cargo clippy --workspace --no-default-features --all-targets -- -D warnings`, `12/12` architecture boundary checks, `compliance-check.sh --sbom`, and 4K Light/Dark/Adaptive PNG visual inspection all pass. Physical-device Wayland compositor, real GPU backdrop blur, touch/stylus, and AT-SPI2 screen-reader runtime validation remain pending.
