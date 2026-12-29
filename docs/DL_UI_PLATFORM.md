# DL UI Platform Overview

`DLDesktop` ships a cohesive, Rust-native application UI platform designed for both touch-first displays and conventional desktop input (mouse, keyboard, trackpad, stylus).

## Layering (Single Foundational Stack)

```text
Applications (Imperative · Declarative · Hybrid)
  ├── DLDeclarative  (crates/dl-kit/src/declarative/)
  │     Reactive View trait, ViewHost, State/Binding, automatic track_reads(),
  │     When, ForEach, LazyList, HybridView, EnvironmentValues, PreviewHost
  └── DLKit          (crates/dl-kit/src/runtime/ + components/ + editor/)
        AppRuntime, WindowContent, ComponentTree, UiNode, reconcile_children,
        two-pass LayoutEngine, capture→target→bubble events, focus/modal traps,
        CommandRegistry/CommandHub, NavigationStackState, SessionSnapshot,
        AnimationScheduler, PieceTableBuffer editor engine, A11yTree
          ├── DLDesign     (crates/dl-core tokens + crates/dl-kit/src/tokens.rs)
          ├── DLGraphics   (crates/dl-graphics MaterialClass, DamageTracker, shaders)
          └── dl-ui        (Canvas SDF rasterizer, .dlfa/.dlia atlases, single & multi_window Wayland runners)
                └── dl-compositor (Smithay 0.7 Wayland server + live dl_shell::kit_view overlay composition)
```

## Non-Duplication Guarantee

Both **DLKit** and **DLDeclarative** share the exact same:
- `NodeId` / `NodeKey` / `TypeId` identity model
- `ComponentTree` and `reconcile_children`
- `solve_stack` / `solve_grid` two-pass layout engine
- `UiEvent` capture → target → bubble dispatcher & `FocusManager`
- `A11yTree` accessibility semantic output
- `Painter` → `dl_ui::Canvas` / `dl_graphics` rendering path
- `dl-core` / `dl-kit::tokens` Horizon Glass design tokens
- `dl-compositor` top-level window ownership (neither `DLKit` nor `DLDeclarative` implements a competing window manager)

## Three Interoperating Application Styles

1. **Imperative** (`sdk/examples/dlkit-hello`, `apps/dl-about`, `apps/dl-monitor`, `apps/dl-edit`) — direct `AppRuntime`, `ComponentTree`, `CommandRegistry`, and `WindowContent` control.
2. **Declarative** (`sdk/examples/dl-declarative-counter`) — `View` + `State<T>` + `Binding<T>` + `ViewHost` automatic dependency tracking and keyed reconciliation.
3. **Hybrid** (`sdk/examples/dl-hybrid-app`) — declarative `View` trees embedding arbitrary custom imperative `Component` implementations via `HybridView`.
