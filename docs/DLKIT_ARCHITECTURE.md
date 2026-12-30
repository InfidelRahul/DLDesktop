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
| `painter.rs` | `Painter<'a>` over `dl_ui::Canvas` with clip/transform/opacity stacks, `TextLayoutCache`, Horizon Glass materials, shadows, icons, and focus rings. |
| `app.rs` / `window.rs` | `Application`, `AppRuntime`, `AppContext`, `WindowContent`, `WindowOptions`, `TestHarness`. |
| `editor/` | `PieceTableBuffer` (zero whole-document flattening on `insert`/`delete`/`line_text`/`slice_lines`, Unicode-safe `find_all` preserving original UTF-8 byte offsets, word/grapheme stepping, `LineEnding`/`TextEncoding`), `highlight_line`, `parse_markdown`, durable `save_file_atomic` (`File::sync_all` + `rename` + parent dir `sync_all`), `list_recovery_snapshots`, `RecentDocuments`. |

## SDK Facade & Theme Ownership

- `crates/dl-kit/src/sdk.rs` (+ `dl_kit::sdk::prelude`) is the official application-facing facade re-exporting `dl-design` tokens/recipes/resolver, `dl-core` geometry primitives, `FontAtlas`/`FontFace`, `IconName`/`AppIconId`/`IconVariant`, `ButtonVariant`/`DialogKind`/`SortOrder`/`TableColumn`/`ValidationState`/`DateValue`/`TimeValue`/`InsetsPx`/`ScrollState`/`MenuItem`/`ToastItem`/`CrossAlign`/`MainAlign`/`EventPhase`/`Modifiers`/`keycode`/`PointerButton`/`PointerKind`/`NavigationStackState`, all `dl-kit::components::*` (incl. all 7 Horizon Glass surface primitives), `runtime::*`, and `a11y::*`.
- `KitTheme` wraps one authoritative `dl_design::ResolvedTheme` snapshot (`with_glass_opacity()` re-resolves atomically via `DesignSystem`/`ThemeResolver`, guarded by `is_consistent()`); `ComponentRecipes` is actively wired into all 8 `dl-kit/src/components/*.rs` modules; `52` obsolete immediate-mode `draw_*` widget helpers are marked `#[deprecated(since = "0.2.0")]`.
- `dl-core`, `dl-graphics`, `dl-design`, `dl-kit`, `dl-shell`, `dl-compositor`, and all 6 apps are governed by `scripts/check-architecture-boundaries.sh` (`12` distinct rules `rule-1`–`rule-12`) verified by `scripts/test-architecture-boundaries.sh` (`18` negative + `3` positive domain-exception fixtures).

## Platform Services Boundary

- Linux adapters live in `crates/dl-platform-linux/src/services.rs` behind `--features services` (`LinuxSystemInfoService`, `LinuxUrlOpener`, `LinuxNotificationService`, `LinuxSettingsService`, `LinuxAppLauncher`, `LinuxFileDialogService`, `LinuxPrintService`, `query_mime_type`, `at_spi_bus_available`).
- Wayland multi-window hosting lives in `crates/dl-ui/src/multi_window.rs` + `crates/dl-kit/src/wayland_host.rs` (`wl_data_device` clipboard, `zwp_text_input_v3` IME, `wp_viewporter`, `wp_fractional_scale_v1`, `wl_callback` w/ 250ms watchdog, `wl_buffer.release`, partial `damage_buffer`).
- Android host integration stays strictly in the sibling `DroidLinux` repository (`ADR-0001`).
