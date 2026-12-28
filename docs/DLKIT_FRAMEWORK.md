# DLKit Application Framework Specification & Migration Guide

**Crate:** `crates/dl-kit` (`dl-kit` `v0.2.0`, `MIT OR Apache-2.0`)  
**Decision Record:** [ADR-0005](ADR/0005-dlkit-retained-framework.md)  
**Platform Boundary:** [ADR-0001](ADR/0001-platform-ownership-separation.md) — zero Android SDK/NDK, zero compositor internals, zero proprietary naming or assets.

---

## 1. Architecture & Dependency Direction

Strict acyclic layering is preserved across the workspace:

```
dl-core (domain primitives, display, geometry, tokens, gesture arbiter)
  ├── dl-graphics (Horizon Glass materials, DamageTracker, RenderMetrics, buffers)
  └── dl-ui (Canvas rasterizer, FontAtlas, IconAtlas, optional wayland_app)
        └── dl-kit (retained runtime, components, Painter, commands, services, docs)
              ├── dl-platform-linux (optional `services` feature: native Linux adapters)
              ├── dl-shell (shared command/fuzzy-scoring integration)
              ├── dl-compositor (Wayland compositor; uses DLIcon glyphs)
              ├── apps/* (dl-about, dl-monitor, dl-files, dl-settings, dl-terminal)
              └── sdk/examples/* (7 runnable examples)
```

No parallel renderer or competing compositor is introduced. `Painter` writes directly onto `dl_ui::Canvas` while honoring `dl_graphics` materials, `DamageTracker`, and `RenderMetrics`.

---

## 2. Subsystems (`crates/dl-kit/src/runtime/`)

| Module | Key Types | Status |
|---|---|---|
| `state.rs` | `Observable<T>`, `Computed<T>`, `StateScope`, `SubscriptionGuard`, `BatchGuard`, `UiDispatcher<M>` | Automated-test verified |
| `event.rs` | `UiEvent`, `Modifiers`, `PointerButton`, `PointerKind`, `EventPhase`, `EventOutcome`, `A11yAction`, `ImeEvent`, `DragEvent`, `GesturePayload`, `keycode` | Automated-test verified |
| `command.rs` | `CommandId`, `Shortcut`, `CommandDescriptor`, `CommandRegistry`, `CommandDispatchResult`, `std_commands` | Automated-test verified |
| `animation.rs` | `AnimationScheduler`, `AnimationId`, `SpringSpec`, `eval_curve` (reduced-motion collapse & visibility gating) | Automated-test verified |
| `history.rs` | `HistoryStack<Ctx>`, `EditOperation<Ctx>`, `TextReplaceOp` (nested groups, coalescing, dirty revision, limits) | Automated-test verified |
| `text_input.rs` | `TextBuffer`, `PreeditState`, `TextDirection` (Unicode cursor/selection, clipboard, IME, undo/redo, vertical scroll) | Automated-test verified |
| `painter.rs` | `Painter<'a>` (clip/transform/opacity stacks, Horizon Glass materials, shadows, gradients, lines/arcs, text/icons, focus rings) | Automated-test verified |
| `layout_engine.rs` | `LayoutConstraints`, `LayoutStyle`, `LengthSpec`, `LayoutPriority`, `MainAlign`, `CrossAlign`, `solve_stack`, `solve_grid`, `responsive_columns` | Automated-test verified |
| `tree.rs` | `ComponentTree`, `NodeId`, `NodeKey`, `DirtyFlags`, `Environment`, `Component`, `EventContext`, `FocusPolicy`, modal traps, live `A11yTree` | Automated-test verified |
| `services.rs` | `ServiceRegistry`, `ServiceError::Unsupported`, `ClipboardService`, `FileDialogService`, `DragDropService`, `NotificationService`, `PrintService`, `UrlOpener`, `AppLauncher`, `SettingsService`, `SystemInfoService`, `A11yBridge`, `TextInputBridge` | Automated-test verified |
| `menu.rs` | `MenuModel`, `MenuBarModel`, `MenuNode`, `ResolvedMenuEntry` | Automated-test verified |
| `document.rs` | `Document`, `DocumentId`, `DocumentType`, `DocumentController` (dirty confirm, autosave, revert, session snapshot) | Automated-test verified |
| `window.rs` | `WindowId`, `WindowOptions`, `WindowPresentation`, `WindowContent`, `WindowRestoration` | Automated-test verified |
| `app.rs` | `AppConfig`, `AppPhase`, `AppContext`, `Application`, `AppRuntime`, `TestHarness` | Automated-test verified |
| `wayland_host.rs` | `run_application` bridge over `dl_ui::wayland_app` (frame callbacks w/ 250ms watchdog, `wl_buffer.release`, modifiers, dynamic title, partial `damage_buffer`, `wl_data_device` clipboard, `zwp_text_input_v3` IME) | Integrated (compile-verified; hardware run pending) |

---

## 3. Stateful Component Library (`crates/dl-kit/src/components/`)

- **Controls (`controls.rs`):** `ButtonComponent` (Primary/Secondary/Tertiary/Destructive/Icon/Loading/Command), `SplitButtonComponent`, `SwitchComponent`, `CheckboxComponent` (tri-state), `RadioGroupComponent`, `SliderComponent`, `RangeSliderComponent`, `StepperComponent`, `SegmentedControlComponent`, `SelectComponent`, `HoldToConfirmComponent`, `RepeatButtonComponent`.
- **Text & Editing (`text.rs`):** `LabelComponent`, `RichTextComponent`, `TextFieldComponent` (plain/password/search/numeric/prefix/suffix/max chars/validation/selection/IME/clipboard/undo/redo), `TextAreaComponent` (multiline, gutter, scrolling, word/char/line counters), `TokenInputComponent`, `AutocompleteComponent`.
- **Containers & Layout (`containers.rs`):** `SurfaceComponent` (Card/Panel/Group), `StackComponent` (`Row`/`Column`, safe-area, RTL, baseline, flex), `OverlayContainerComponent`, `GridContainerComponent`, `ScrollContainerComponent` (clipping, wheel/touch drag, scrollbar), `SplitContainerComponent` (draggable divider), `AccordionComponent`, `ResizableRegionComponent`, `AspectRatioComponent`.
- **Navigation (`navigation.rs`):** `TabBarComponent`, `SidebarNavComponent` (sidebar/rail), `BreadcrumbComponent`, `ToolbarComponent`, `PaginationComponent`, `NavDrawerComponent`, `HistoryControlsComponent`.
- **Overlays & Menus (`overlays.rs`):** `MenuViewComponent`, `DialogComponent` (modal focus/pointer/a11y trap), `PopoverComponent`, `TooltipComponent`, `SheetComponent` (bottom/side), `ToastHostComponent` (`LiveRegion::Assertive`), `CommandPaletteComponent` (fuzzy scoring).
- **Data Presentation (`data.rs`):** `ListItemComponent`, `ListViewComponent` (virtualized for 10k+ rows), `DataTableComponent` (sortable columns + selection), `TreeViewComponent`, `TimelineComponent`, `EmptyStateComponent`, `SkeletonComponent`, `ProgressBarComponent`, `SpinnerComponent`.
- **Window Chrome (`window_chrome.rs`):** `TitleBarComponent` (original Horizon Glass pill controls), `SnapPreviewComponent`, `WorkspaceSelectorComponent`, `DockItemComponent`.

---

## 4. Platform Services & Honest Limitations

- **`dl-platform-linux::services` (feature `services`):** implements `LinuxSystemInfoService` (`/etc/os-release`, `/proc`), `LinuxUrlOpener` (`xdg-open`), `LinuxNotificationService` (`notify-send` + `DBUS_SESSION_BUS_ADDRESS`), and `LinuxSettingsService` (atomic XDG `appearance.toml`).
- **Unbacked services return `ServiceError::Unsupported`:** `PrintService`, `FileDialogService` (portal bridge pending), `DragDropService` (`wl_data_device` DnD offer handling pending), and `A11yBridge` (AT-SPI2 DBus registration pending; bus probe exposed via `dl_platform_linux::services::at_spi_bus_available()`). System clipboard (`wl_data_device`) and IME (`zwp_text_input_v3`) are wired inside `dl-ui::wayland_app` + `dl-kit::wayland_host` (with `InMemoryClipboard` fallback for headless tests).
- **Font shaping:** `dl-ui` embedded `.dlfa` atlases cover ASCII (`0x20..=0x7E`). `TextBuffer` is fully Unicode-safe for editing, selection, IME preedit/commit, and undo/redo; non-ASCII glyph rasterization awaits FreeType/HarfBuzz shaping or extended atlases.

---

## 5. Consumer Migration Status

| Consumer | Status | Details |
|---|---|---|
| `apps/dl-about` | **Integrated & Automated-test verified** | Fully migrated to `AppRuntime`, retained `ComponentTree`, `CommandRegistry`, `MenuBarModel`, `ListViewComponent`, and `linux_service_registry()`. Zero manual hit-testing. |
| `apps/dl-monitor` | **Integrated & Automated-test verified** | Fully migrated to `AppRuntime`, retained `ComponentTree` (`ProgressBarComponent`, `DataTableComponent`, `ButtonComponent`), `CommandRegistry`, `on_tick` incremental updates. |
| `crates/dl-shell` | **Integrated & Automated-test verified** | Reuses `dl_kit::overlays::fuzzy_score` in `filtered_apps()` and `filtered_windows()`. |
| `apps/dl-files` | **Integrated & Automated-test verified** | Runs on `AppRuntime` + `ComponentTree` (`FilesViewportComponent`) + `CommandRegistry` + `MenuBarModel` + `linux_service_registry()` + `zwp_text_input_v3` IME commit; all 4 tests pass (preserving full real filesystem/Trash/preview behavior). |
| `apps/dl-settings` | **Integrated & Automated-test verified** | Runs on `AppRuntime` + `ComponentTree` (`SettingsViewportComponent`) + `CommandRegistry` + `MenuBarModel` + `linux_service_registry()` + IME commit; all 7 tests pass (preserving atomic TOML & live display IPC). |
| `apps/dl-terminal` | **Integrated & Automated-test verified** | Runs on `AppRuntime` + `ComponentTree` (`TerminalViewportComponent`) + `CommandRegistry` + `MenuBarModel` + `linux_service_registry()` + clipboard sync + IME commit to PTY; all tests pass. |
| `crates/dl-compositor` | **Integrated** | Uses `dl_kit::draw_glyph_cached` for Horizon Glass shell chrome. |

---

## 6. SDK Examples (`sdk/examples/`)

- `dlkit-hello` — minimal retained Wayland application (`Button`, `Switch`, `Label`, `Card`).
- `dlkit-multiwindow` — multiple independent windows with restore keys.
- `dlkit-form` — validated text/password inputs, select, checkbox, and submit command.
- `dlkit-commands` — shared `MenuModel`, `ToolbarComponent`, `Shortcut`, and `CommandPaletteComponent`.
- `dlkit-editor` — `DocumentController` + `TextAreaComponent` with undo/redo and autosave.
- `dlkit-touch` — touch-optimized responsive layout (`>=48px` hit targets, `TabBar`, `Slider`, `Accordion`).
- `dlkit-custom` — custom `Component` with `measure`, `paint`, `handle_event`, announcements, and `A11yNode`.

---

## 7. API Stability & Migration Policy

- Legacy immediate-mode `dl_kit::draw_*` helpers remain intact for backward compatibility during incremental migration.
- New applications and screens should target `dl_kit::runtime` + `dl_kit::components`.
- Breaking changes to `dl_kit::runtime` require a new ADR and corresponding migration notes.

---

## 8. Validation Boundary

- **Automated-test verified:** Unit tests (`dl-kit` 16/16, `dl-platform-linux --features services` 6/6, `dl-shell` 8/8, `dl-about` 2/2, `dl-monitor` 4/4) and display-free E2E tests (`framework_e2e` 5/5 including 10k-row virtualized list benchmark).
- **Hardware validated:** **Pending** interactive Wayland compositor / Linux desktop and Android-hosted device validation (`adb` / DRM display unavailable in the build environment).
