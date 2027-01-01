# DL Touch Interaction System

**Status:** Built-in foundational subsystem of DLDesktop (implemented & automated-tested; live multi-touch Wayland / physical-device validation pending).  
**Default Design Language:** Horizon Luminous Glass (HLG).

## Architecture Overview

```text
libinput / Wayland Host (dl-compositor)
    │  native wl_touch (Down / Motion / Up / Cancel / Frame) + independent pointer/keyboard/stylus
    ▼
dl-core::{input, gesture}
    │  InputSource, InputDeviceInfo/Capabilities, StylusData, DragDropOperation
    │  TouchGestureConfig, GestureState, GestureArbiter (MAX_TOUCH_CONTACTS=16, zero-alloc ring buffer)
    │  ScrollMomentum (deceleration, reduced-motion instant stop, nested scroll chaining)
    ▼
dl-ui::{wayland_app, multi_window}  ──►  dl-kit::wayland_host
    │  per-slot touch_contacts / touch_positions (isolated from mouse pointer_pos) + Cancel
    ▼
dl-kit::gestures (dl_kit::sdk::touch)
    │  TouchCapabilities bitflags, TARGET_MIN_PX=44, MIN_TOUCH_TARGET_PX=48,
    │  DragDropSession, PullToRefresh, TextTouchSelection, HapticKind
    ▼
DLKit components · DL Shell · First-party apps (dl-files, dl-edit, dl-terminal, dl-settings, dl-monitor, dl-about)
```

## Centralized Defaults (`dl_core::TouchGestureConfig`)

| Setting | Default | Validated Range |
|---|---:|---|
| Long-press delay | `500 ms` | `250..=1500 ms` |
| Double-tap interval | `300 ms` | `150..=700 ms` |
| Tap movement tolerance | `8 logical px` | `4..=24 px` |
| Drag initiation threshold | `10 logical px` | `max(tap_tolerance)..=36 px` |
| Velocity sampling window | `125 ms` | `50..=250 ms` |
| System edge gesture region | `24 logical px` | `8..=64 px` |
| Multi-finger swipe threshold | `72 logical px` | `32..=240 px` |
| Pinch / rotation thresholds | `0.08` / `0.10 rad` | `0.02..=0.35` / `0.03..=0.60` |

## Gesture Catalogue & State Machine

- **States (`GestureState`):** `Idle`, `Contact`, `TapCandidate`, `DoubleTapCandidate`, `LongPressCandidate`, `Dragging`, `Scrolling`, `Pinching`, `Panning`, `Rotating`, `TextSelection`, `WindowMove`, `WindowResize`, `SystemGestureCandidate`, `Completed`, `Cancelled`.
- **Recognized gestures (`GestureKind`):** `Tap`, `DoubleTap`, `LongPress` (fires live via `tick(now_ms)` while held — never duplicated on release), `DragStart`, `Pan` (smoothed velocity over `125 ms` window), `EdgeSwipe`, `TwoFingerSwipe`, `Pinch`, `Rotate`, configurable `ThreeFingerSwipe`, configurable `FourFingerGesture`, `Cancelled`.
- **Arbitration & Ownership (`GestureOwner`):** `Unclaimed`, `CompositorEdge`, `ShellChrome`, `Application`.
  - When `ShellChrome` or `EdgeSwipe` claims an active touch sequence in `dl-compositor/src/state.rs`, the compositor emits `touch.cancel(self)` to the client and records `grabbed_touch_slot` so apps never retain stuck touch contacts.
  - 3- and 4-finger gestures never fall through into single-finger `DragStart` / `Pan`, even when toggled off.
  - `cancel_slot(slot)`, `cancel_all()`, and `on_surface_destroyed()` clean up all contacts and reset ownership deterministically.

## Native Wayland & Mixed-Input Coexistence

- **`dl-ui/src/{wayland_app,multi_window}.rs`:** handles `wl_touch::Event::Down`, `Motion`, `Up`, `Cancel`, `Frame`, `Shape`, and `Orientation` with per-slot `touch_contacts: HashMap<i32, u64>`.
- **`dl-kit/src/wayland_host.rs`:** tracks `touch_positions: HashMap<i32, Point>` strictly isolated from mouse `pointer_pos` and forwards `AppEvent::TouchCancel` → `UiEvent::TouchCancel`.
- **Mouse, trackpad, keyboard, and stylus:** remain independent input paths (`InputSource`, `StylusData` with optional `pressure`, `tilt_x_deg`, `tilt_y_deg`, `hovering`, `barrel_button_mask`, `tool`, `tool_id` — unavailable fields remain `None`, never fabricated).

## DLKit & Application Integration

- `Component::touch_capabilities(&self) -> TouchCapabilities` declares supported modalities (`TAP`, `DOUBLE_TAP`, `LONG_PRESS`, `DRAG_SOURCE`, `DROP_TARGET`, `SCROLL`, `PINCH`, `PAN`, `ROTATE`, `TEXT_SELECTION`, `KEYBOARD`, `POINTER`, `A11Y_ACTION`).
- `ensure_touch_target(visual, TARGET_MIN_PX)` enforces `44 × 44` minimum (`48 × 48` preferred) hit areas symmetrically without distorting HLG visual bounds.
- `TextTouchSelection` provides shared caret placement, Unicode word selection, handle hit-testing, and edge auto-scroll.
- `DragDropSession` preserves `DragDropOperation::{Move, Copy, Link}`.
- `ScrollContainerComponent` handles `TouchCancel` and nested scroll chaining via `ScrollMomentum::chain_axis`.
- **`dl-files`:** migrated off its ad-hoc hardcoded `500 ms` timer onto `dl_kit::sdk::touch::GestureArbiter` with `TouchMotion` drag cancellation and `TouchCancel` cleanup.
- **`dl-terminal` & `dl-edit`:** handle `UiEvent::TouchCancel` cleanly without leaving stuck scroll/drag state or losing IME preedit.
- **`dl-settings` (`Settings → Gestures`):** persists `TouchGestureConfig` in `appearance.toml` (`CONFIG_VERSION = 9`, migrating `v1..=v8` cleanly) with sliders/switches for timing, thresholds, edge region, momentum, 3-finger workspace swipe, and 4-finger Overview gesture; reports haptics honestly as unavailable when hardware lacks haptic feedback (no fake toggle).

## Real-Hardware Validation Checklist (Pending)

| Scenario | Automated | Real Hardware |
|---|---|---|
| Single-touch & multitouch contact IDs/lifecycle | Yes | Pending |
| Portrait / landscape / HiDPI coordinate scaling (no double scale) | Yes (unit) | Pending |
| System `EdgeSwipe` `wl_touch.cancel` handoff to real Wayland apps | Yes (state/logic) | Pending |
| Device hotplug & removal mid-gesture | Yes (cancel/destroy) | Pending |
| Simultaneous mouse + touch + keyboard + stylus | Yes (isolated paths) | Pending |
| Haptic-capable vs non-haptic hardware | Honest UI state | Pending |
| Live `DL_EDIT` / `DL_TERMINAL` / `DL_FILES` Wayland touch UX | Yes (`TestHarness`) | Pending |

## Verification & Limitations

- Status: **Implemented, automated tests passing, hardware validation pending.**
- Known limitations: `wl_tablet_v2` / `libinput` haptic actuator driver bindings are not yet enabled in `dl-compositor`; `dl-settings` `TouchGestureConfig` is persisted in `appearance.toml` and ready for compositor `HostCommand::ApplyTouchConfig` live sync (no breaking `DLIP v4` wire change added yet to preserve sibling `DroidLinux` compatibility).
