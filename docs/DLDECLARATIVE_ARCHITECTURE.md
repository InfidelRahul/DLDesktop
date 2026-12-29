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

- **Core:** `View`, `AnyView`, `HybridView`, `ViewHost`, `ViewContext`, `EnvironmentValues` (typed DI via `inject<T>` / `get<T>`), `ViewNodeExt` (`.with_padding`, `.with_grow`, `.with_fixed_size`, `.with_key`, `.with_visible`, `.with_enabled`).
- **State:** `State<T>`, `ReadOnlyState<T>`, `Binding<T>`, `Observable<T>`, `Computed<U>`, `batch()`, `UiDispatcher<M>`.
- **Primitives:** `text`, `heading`, `button`, `primary_button`, `icon_button`, `toggle_switch`, `checkbox`, `slider`, `text_field`, `search_field`, `progress_indicator`, `activity_indicator`, `divider`.
- **Containers & Control Flow:** `v_stack`, `h_stack`, `z_stack`, `card`, `panel`, `group_box`, `lazy_list`, `when`, `for_each`.
- **Developer Preview:** `PreviewConfig`, `PreviewResult`, `run_preview` (renders across dark/light themes, desktop/phone dimensions, and touch/pointer settings).

## Known Scope Notes

- Uses zero procedural macros so compile times remain fast and errors stay readable.
- `UiNode` does not implement `Clone`, so reusable views implement `View` on structs or closures rather than cloning pre-built `UiNode` instances.
- Procedural implicit `.with_animation()` view modifier transitions and `DatePicker`/`TimePicker`/`ColorWell` declarative sugar constructors are not yet wrapped as top-level helpers in `declarative/mod.rs` (the underlying `dl_kit::components::*` types are implemented and usable via `UiNode::new(...)` / `HybridView`).
