# DLDeclarative Architecture

**Module:** `crates/dl-kit/src/declarative/mod.rs`

`DLDeclarative` is the higher-level reactive Rust UI interface built directly on top of `dl-kit`'s retained `ComponentTree`, `UiNode`, `reconcile_children`, `Observable`/`State`/`Binding`, `track_reads`, `NavigationStackState`, and `dl-kit::components`.

## Execution Model

1. `ViewHost::mount(&mut tree)` calls `track_reads(|| self.view.build(&ctx))`, capturing every `State<T>` / `Observable<T>` accessed during `build()`.
2. Each dependency registers a `Weak`-backed `SubscriptionGuard` that flips `ViewHost::dirty` without retain cycles.
3. The resulting `UiNode` tree is mounted onto the single authoritative `ComponentTree` via `mount_root`.
4. On subsequent `ViewHost::sync(&mut tree)` calls:
   - If no tracked dependency changed, `sync` returns `Ok(false)` in O(1) without touching the tree.
   - If invalidated, `build()` re-evaluates under `track_reads`, replaces dependency subscriptions cleanly, and reconciles via `reconcile_children` (when root `TypeId` matches) or `mount_root` (when root type changes).
   - Matching keyed nodes with matching `TypeId` preserve their `NodeId` and internal state; incompatible types unmount old nodes before mounting replacements; duplicate sibling keys fail atomically with `TreeError::DuplicateKey`.

## Public Surface

- **Core:** `View`, `AnyView`, `HybridView`, `ViewHost`, `ViewContext`, `EnvironmentValues` (theme mode, accent, scale, density, glass opacity, blur, hardware acceleration, high contrast, reduced motion, font size, `design_system()` / `resolved_theme()`, and typed DI via `inject<T>` / `get<T>`), `ViewNodeExt` (`.with_padding`, `.with_grow`, `.with_fixed_size`, `.with_key`, `.with_visible`, `.with_enabled`).
- **State:** `State<T>`, `ReadOnlyState<T>`, `Binding<T>`, `Observable<T>`, `Computed<U>`, `batch()`, `UiDispatcher<M>`.
- **Primitives:** `text`, `heading`, `button`, `primary_button`, `icon_button`, `fab`, `toggle_button`, `toggle_switch`, `checkbox`, `slider`, `segmented_control`, `select`, `radio_group`, `stepper`, `text_field`, `search_field`, `text_area`, `date_picker`, `time_picker`, `color_well`, `badge`, `chip`, `avatar`, `icon_view`, `image_view`, `progress_indicator`, `activity_indicator`, `spinner`, `skeleton`, `sparkline`, `divider`.
- **Containers, Data, Navigation & Overlays:** `v_stack`, `h_stack`, `z_stack`, `card`, `panel`, `group_box`, `split_view`, `scroll_view`, `grid`, `lazy_list`, `data_table`, `accordion`, `disclosure`, `sidebar_nav`, `toolbar`, `navigation_stack_view`, `tab_bar_view`, `sheet_view`, `alert_view`, `confirmation_dialog_view`, `tooltip`, `popover`, `banner`, `empty_state`, `error_state`, `command_palette`, `toast_host`, `when`, `for_each`.
- **Reconciliation Safety:** `toggle_switch`, `toggle_button`, `checkbox`, `slider`, `segmented_control`, `select`, `radio_group`, `stepper`, `text_field`, and `search_field` refresh their bound `on_change` / `on_toggle` closures on keyed reconciliation to avoid stale binding references.
- **Developer Preview & Gallery:** `PreviewConfig`, `PreviewResult`, `run_preview`, `inspect_preview` (renders across dark/light themes, desktop/phone dimensions, and touch/pointer settings). Standalone interactive showcase: `sdk/examples/dl-gallery`.

## Known Scope Notes

- Uses zero procedural macros so compile times remain fast and errors stay readable.
- `UiNode` does not implement `Clone`, so reusable views implement `View` on structs or closures rather than cloning pre-built `UiNode` instances.
- Animation scheduling is exposed via `ViewHost::with_animation` and `ViewHost::tick(dt_ms)` against `dl_kit::runtime::AnimationScheduler`; implicit modifier-chain animations (`.animation(...)`) are not yet provided.
