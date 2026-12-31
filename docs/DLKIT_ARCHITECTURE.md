# DLKit Architecture

**Module:** `crates/dl-kit` (`v0.2.0`, `MIT OR Apache-2.0`)  
**Decision Record:** [ADR-0005](ADR/0005-dlkit-retained-framework.md)  
**Platform Boundary:** [ADR-0001](ADR/0001-platform-ownership-separation.md)

## Subsystems (`crates/dl-kit/src/runtime/`)

| Module | Responsibilities |
|---|---|
| `tree.rs` | Retained `ComponentTree`, generational `NodeId`, `component_type_id(NodeId)`, cycle/self-edge/duplicate/root validation (`TreeError` incl. `DuplicateKey`, `IncompatibleType`), atomic `try_set_children`, dirty-subtree invalidation, layout cache hit/miss counters (`layout_cache_hits`, `layout_cache_misses`), capture→target→bubble event dispatch, modal focus/pointer/a11y traps, `find_all_by_role`, live `A11yTree`. |
| `compose.rs` | Declarative `UiNode` tree builder, `mount_node`, `mount_root`, sibling key uniqueness enforcement, `TypeId`-checked `reconcile_children` (compatible reuse preserves `NodeId` + state; incompatible type cleanly unmounts old node and mounts new one; deterministic `on_mount`/`on_update`/`on_unmount` ordering). |
| `state.rs` | `Observable<T>`, `State<T>`, `ReadOnlyState<T>`, `Binding<T>`, `Computed<U>`, `batch()`, `StateScope`, `SubscriptionGuard`, thread-local `track_reads()` automatic dependency capture, and thread-safe `UiDispatcher<M>`. |
| `layout_engine.rs` | Two-pass intrinsic measurement + arrange: `LayoutConstraints`, `LengthSpec` (`Hug`/`Fixed`/`Grow`/`MinMax`), `LayoutPriority` hugging & compression resistance, `solve_stack`, `solve_grid`, `responsive_columns`, baseline alignment, safe-area insets, RTL mirroring. |
| `event.rs` | Unified `UiEvent` (mouse, touch, stylus, keyboard, IME, drag, gesture, accessibility, resize, scale) + evdev `keycode` constants (`UP`/`DOWN`/`LEFT`/`RIGHT`/`HOME`/`END`/`PAGE_UP`/`PAGE_DOWN`/`KEY_F`, etc.). |
| `command.rs` | `CommandId`, `Shortcut`, `CommandDescriptor`, `CommandRegistry`, `std_commands`, plus extensible `CommandProvider` trait and `CommandHub` ranked by shared `fuzzy_score`. |
| `navigation.rs` | `NavigationStackState` (push/pop/pop-to-root, sheets, active tab, compact snapshot encode/decode) and `dl://` `parse_deep_link`. |
| `animation.rs` | `AnimationScheduler`, `SpringSpec`, `eval_curve`, reduced-motion collapse. |
| `document.rs` / `history.rs` | `DocumentController` (dirty confirm, autosave, revert, snapshot) and `HistoryStack<Ctx>` (nested groups, coalescing, bounds). |
| `session.rs` | `SessionSnapshot` atomic persistence (`SESSION_SCHEMA_VERSION = 1`, size clamping `120..=8192`, corrupt-file rejection). |
| `services.rs` | Platform-neutral service traits (`ClipboardService`, `FileDialogService`, `DragDropService`, `NotificationService`, `PrintService`, `UrlOpener`, `AppLauncher`, `SettingsService`, `SystemInfoService`, `A11yBridge`, `TextInputBridge`) returning `ServiceError::Unsupported` honestly when unbacked. |
| `painter.rs` | `Painter<'a>` over `dl_ui::Canvas` with clip/transform/opacity stacks, exact fractional `scale_120` coordinate conversion (`dl_core::scale_120_rect` / `scale_f32()`), `TextLayoutCache`, Horizon Glass materials, shadows, icons, and focus rings. |
| `app.rs` / `window.rs` | `Application`, `AppRuntime`, `AppContext`, `WindowContent`, `WindowOptions`, `TestHarness`. |
| `editor/` | `PieceTableBuffer` (zero whole-document flattening on `insert`/`delete`/`line_text`/`slice_lines`, Unicode-safe `find_all` preserving original UTF-8 byte offsets, word/grapheme stepping, `LineEnding`/`TextEncoding`), `highlight_line`, `parse_markdown`, durable `save_file_atomic` (`File::sync_all` + `rename` + parent dir `sync_all`), `list_recovery_snapshots`, `RecentDocuments`. |

## SDK Facade & Theme Ownership

- `crates/dl-kit/src/sdk.rs` exposes documented namespaces (`prelude`, `app`, `components`, `declarative`, `layout`, `theme`, `events`, `a11y`, `icons`, `overlays`, `services`, `geometry`, and the `editor` escape hatch) plus backward-compatible flat re-exports; all 6 first-party apps and all 8 public SDK examples (`dl-sdk-minimal`, `dl-declarative-counter`, `dlkit-hello`, `dlkit-commands`, `dlkit-editor`, `dlkit-form`, `dlkit-multiwindow`, `dlkit-touch`) depend strictly on `dl-kit` and consume `dl_kit::sdk::*`.
- `KitTheme` keeps all authoritative and derived fields private with read-only accessors and controlled `with_*` transitions routed through `ThemeResolver::resolve` (`6/6` tests); all 7 `GlassSurface` primitives store `padding_override: Option<InsetsPx>` and resolve active `MaterialRecipe` padding/radius/elevation dynamically from `Environment::resolved_theme().recipes` during `measure`, `arrange`, and `paint`; `MenuView`, `Dialog`, `Popover`, `Sheet`, `Toolbar`, `TitleBar`, `Select`, `ListView`, and `DataTable` share unified recipe geometry across `measure`/`arrange`/`paint`/`handle_event`; `47` `impl Component` blocks consume canonical `ComponentRecipes`; `52` obsolete immediate-mode `draw_*` helpers are marked `#[deprecated(since = "0.2.0")]`.
- `dl-kit/tests/structural_foundations.rs` (`5/5`) validates all 11 recipe/geometry propagation contracts, portrait/landscape/desktop/HiDPI `2×` responsive transitions preserving state, unified touch+pointer hit-test parity, live `A11yTree` roles/names/states/bounds, and minimal dirty-flag/layout-cache invalidation.
- `dl-core`, `dl-graphics`, `dl-design`, `dl-kit`, `dl-shell`, `dl-compositor`, all 6 apps, and the 8 public SDK examples are governed by `scripts/check-architecture-boundaries.sh` + `scripts/check_arch_rust.py` (`12` distinct rules `rule-1`–`rule-12`, `cargo metadata` graph check, per-component recipe & `test-refs` checks, dynamic `GlassSurface` padding check, non-placeholder `fn semantics()` check) verified by `scripts/test-architecture-boundaries.sh` (`25` negative + `13` positive fixtures).
- **Visual Language (HLG):** Horizon Luminous Glass optical glass material (`HlgLighting`, independent `glass_blur_pct` default `30%`, `glass_opacity_pct` default `20%`, optical ice-blue tint at `~9.57%` edge intensity, 3-layer crystal edge in `dl-ui::Canvas::fill_rounded_rect_crystal_glass` and `dl-graphics::HORIZON_FRAG_GLES2`) powers all 21 reusable HLG components (`crates/dl-kit/src/components/{glass,hlg}.rs`), `dl-shell` (`SystemBar`, single `GlassDock` with `Bottom`/`Left`/`Right`, `ControlCenter`, `GlassNotification`), `dl-files` (`GlassWindow`), and `dl-settings` (independent blur/opacity sliders + `Dock Position`).

## Platform Services Boundary

- Linux adapters live in `crates/dl-platform-linux/src/services.rs` behind `--features services` (`LinuxSystemInfoService`, `LinuxUrlOpener`, `LinuxNotificationService`, `LinuxSettingsService`, `LinuxAppLauncher`, `LinuxFileDialogService`, `LinuxPrintService`, `query_mime_type`, `at_spi_bus_available`).
- Wayland multi-window hosting lives in `crates/dl-ui/src/multi_window.rs` + `crates/dl-kit/src/wayland_host.rs` (`wl_data_device` clipboard, `zwp_text_input_v3` IME, `wp_viewporter`, `wp_fractional_scale_v1`, `wl_callback` w/ 250ms watchdog, `wl_buffer.release`, partial `damage_buffer`).
- Android host integration stays strictly in the sibling `DroidLinux` repository (`ADR-0001`).
