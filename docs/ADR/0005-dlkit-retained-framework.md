# ADR-0005: Retained Application Framework in DLKit

- **Status:** Accepted
- **Date:** 2026-12-28

## Context

`dl-kit` `v0.2` delivered Horizon Glass design tokens, icon rendering (`DLIcon`), standalone layout helpers, and immediate-mode `draw_*` widgets. However, first-party applications still implemented their own event loops, manual rectangle hit-testing, ad-hoc state flags, disconnected focus/accessibility structures, and duplicated command/menu handling.

To scale to complex desktop and touch applications (and third-party SDK consumers), `dl-kit` needs a cohesive, retained, composition-based Rust UI application framework that remains strictly acyclic, platform-neutral, and backward compatible with existing `draw_*` callers and `dl-compositor`.

## Decision

1. **Retained Composition Tree (`dl_kit::runtime::tree`)**
   - Use an arena-backed `ComponentTree` with generational `NodeId` handles, optional stable `NodeKey`s, parent/child relationships, dirty flags (`LAYOUT | PAINT | SEMANTICS | ENV`), lifecycle hooks (`on_mount`, `on_update`, `on_unmount`, `on_environment_changed`), and declarative builder helpers.
   - Use trait-based Rust composition (`Component` trait), not class inheritance.
2. **Scoped Reactive State & Observation (`dl_kit::runtime::state`)**
   - Provide `Observable<T>`, `Computed<T>`, `StateScope`, `SubscriptionGuard`, `BatchGuard`, generation-indexed observer slots (preventing retain cycles), UI-thread ownership checks, and a thread-safe `UiDispatcher<M>` mailbox for background-to-UI delivery.
   - Mutations mark only dependent nodes/subtrees dirty rather than forcing whole-window redraws.
3. **Hybrid Two-Pass Layout Engine (`dl_kit::runtime::layout_engine`)**
   - Combine fast deterministic Stack/Row/Column/Grid/Overlay/Scroll/Split/AspectRatio layout with intrinsic sizing, `min`/`max`/fixed/grow constraints, hugging and compression-resistance priorities, baseline alignment, safe-area insets, RTL direction mirroring, responsive breakpoints, and cached incremental measure/arrange results.
4. **Unified Event Routing, Commands, Focus & Accessibility**
   - Normalize pointer, touch, scroll, trackpad, stylus, keyboard, IME, drag-and-drop, window, and accessibility events into `UiEvent`.
   - Route events deterministically: hit-test → `Capture` → `Target` → `Bubble` → default action, integrated with `GestureArbiter`, pointer capture, and modal focus trapping.
   - Route `CommandId` actions through a single `CommandRegistry` shared by menus, shortcuts, toolbars, context menus, command palettes, and accessibility actions (target chain: focused component → active window → application).
   - Auto-generate live `A11yTree` snapshots directly from retained component semantics, enforcing modal trap isolation for both keyboard input and assistive focus.
5. **High-Level `Painter` over `dl-ui::Canvas` + `dl-graphics`**
   - Retain `dl-ui::Canvas` as the pixel rasterizer and `dl-graphics` for material policies, `DamageTracker`, and `RenderMetrics`. No parallel renderer or second compositor is created.
6. **Non-Owning `AppRuntime` & Platform-Neutral Services**
   - `AppRuntime` coordinates multi-window content, lifecycle (`Starting`/`Active`/`Inactive`/`Suspended`/`ShuttingDown`), commands, menus, services, documents, undo/redo history, and shared animation scheduling without taking ownership of the compositor's event loop.
   - Platform services (`ClipboardService`, `FileDialogService`, `NotificationService`, `PrintService`, `UrlOpener`, `AppLauncher`, `SettingsService`, `SystemInfoService`, `A11yBridge`, `TextInputBridge`) report `ServiceError::Unsupported` honestly when no adapter backs them.
7. **Dependency Direction**
   - Strict acyclic layering preserved:
     `dl-core` → `dl-graphics`, `dl-ui` → `dl-kit` → `dl-shell`, `dl-compositor`, first-party apps, SDK examples.
   - Zero Android or compositor internals inside `dl-kit`.

## Consequences

- Existing `dl-kit` immediate-mode `draw_*` APIs and `dl-compositor` integrations stay intact during incremental migration.
- Applications gain headless testability (`TestHarness`) alongside Wayland hosting (`dl_kit::wayland_host`).
- Third-party Rust applications share the exact same runtime, component, command, and service contracts as first-party `DLDesktop` apps.
