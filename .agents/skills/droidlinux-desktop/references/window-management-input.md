# Window Management, Input and Touch Interaction

## Window model

Represent each window with:
- stable ID;
- client/surface identity;
- title and app identity;
- geometry and constraints;
- state (normal, minimized, maximized, fullscreen, tiled);
- workspace membership;
- z-order and focus;
- decoration/resize policy (including `zxdg_decoration_manager_v1` SSD/CSD negotiation);
- lifecycle state.

Do not use the window title as identity.

## Geometry

- Use one canonical coordinate space (`3840×2160` 16:9 reference in `dl-core`) and explicit transforms for output scale, density, and rotation.
- Use `dl-core` HiDPI `scale_120` helpers (`1.0×`–`4.0×`) and `DisplayTopology` for multi-display layouts; define clearly whether dimensions are logical or physical pixels.
- Use checked conversions and clamp geometry to usable output bounds.
- Preserve a window's logical placement across orientation changes; recompute layout without destroying its identity.
- Support minimum/maximum size constraints and client configure negotiation.
- Avoid fractional rounding drift during repeated resize/rotation.

## Touch-first portrait UX & `GestureArbiter`

- Keep the desktop workspace visible and usable in portrait.
- Keep the single `GlassDock` configurable across `Bottom`/`Left`/`Right` with identical styling and upright icons — recognizably a desktop Dock, not a generic phone navigation bar.
- Overview exposes real windows, drag-to-workspace movement (`MoveWindowToWorkspace`), and workspace switching without hiding the underlying desktop concept.
- Use generous touch targets and predictable gesture regions, backed by `dl-core`'s bounded zero-alloc `GestureArbiter` and `TouchGestureConfig` (ownership lock, `on_device_removed`, `ScrollMomentum`, zero phantom tap after partial pinch release).
- Avoid gesture conflicts with host OS system navigation edges, app edges, and guest application gestures.
- Support one-finger move from an explicit title/drag region; use deliberate handles or gestures for resize, plus rounded-square pill window controls (`Minimize`, `Maximize`, `Close`).
- Multi-touch gestures require arbitration and cancellation rules (`TouchCancel` / `PointerCancel` routed cleanly through `ComponentTree`).
- Provide visible feedback for drag, resize, snap target, focus, and drop (including `wl_data_device` cross-app DnD).
- Never make a gesture the only way to perform a critical action; provide accessible controls.

## `DLKit` layout & overlay rules

When building shell or first-party app UI with `dl_kit::sdk`:
- **`StackComponent::specs`:** size children via `.specs(...)` (`LengthSpec`), not child `UiNode::style`.
- **`ScrollContainerComponent::child_measure_constraints`:** preserve natural touch heights (`max_h = 16_384`) for scrollable children.
- **Viewport-level overlays:** mount modal overlays (`DialogComponent`) in a viewport-level `z_stack`, never inside a scroll container.
- **Accessibility:** implement non-placeholder `fn semantics()` returning `A11yNode` on interactive non-container `Component` implementations (`rule-12` in `scripts/check-architecture-boundaries.sh`).

## Pointer and keyboard

- Support mouse hover, click, drag, wheel, buttons, and pointer capture semantics.
- Support keyboard focus, shortcuts, text entry, and modifier state.
- Handle keyboard attach/detach without resetting the workspace.
- Provide trackpad scroll and gesture interpretation where available.
- Keep IME text composition distinct from raw key events (and isolate IME/touch handles from accidental gesture capture).
- Do not swallow key events intended for guest applications.
- Ensure accessibility navigation and visible two-colour focus indication (`FocusRingColours::V1`: outer black, inner white).

## Focus and stacking

- Define activation policy and focus-stealing prevention.
- Handle transient dialogs, modal windows, and parent/child relationships.
- Ensure closing/minimizing a focused window chooses the next focus target deterministically.
- Do not let shell panels permanently steal focus from guest apps.
- Keep z-order consistent across workspace switches and Overview transitions.

## Testing

Test drag/resize at edges, tiny windows, large windows, client size constraints, touch cancellation, rotation mid-gesture, partial pinch release, pointer disconnect, keyboard detach, device removal (`on_device_removed`), multi-window focus, modal dialogs, double-tap titlebar, workspace swipe, dock reorder/long-press, and client crash.
