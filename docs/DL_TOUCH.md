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
  - When `ShellChrome`, `EdgeSwipe`, `ThreeFingerSwipe`, or `FourFingerGesture` claims an active touch sequence in `dl-compositor/src/state.rs`, the compositor emits `touch.cancel(self)` to the client and records `grabbed_touch_slot` so apps never retain stuck touch contacts.
  - 3- and 4-finger gestures never fall through into single-finger `DragStart` / `Pan`, even when toggled off.
  - Out-of-order (`time_ms < last.time_ms`) and exact duplicate motion samples are ignored safely; releasing or cancelling one finger during `Pinching` / `Rotating` recovers cleanly to `Panning` with the remaining contact.
  - `cancel_slot(slot)`, `cancel_all()`, `on_device_removed()`, and `on_surface_destroyed()` clean up all contacts and reset ownership deterministically.
  - `HostCommand::TouchCancel` invokes `ShellState::cancel_interaction()` (never `on_pointer_up()`), preventing cancelled launcher/mobile-grid touches from accidentally launching apps.
  - `DoubleTap` on a floating window titlebar triggers `ShellState::on_titlebar_double_tap` (maximize/restore); `ThreeFingerSwipe` triggers `ShellState::on_workspace_swipe`; `FourFingerGesture` toggles `ShellMode::Overview`.

## Live Settings Sync (`DLIP v4` Compatible)

- `dl-compositor/src/server.rs::sync_touch_config_from_toml` polls `~/.config/dl/appearance.toml` on startup and every `500 ms` alongside `sync_appearance_ext`, parsing `touch_*` fields via the shared `dl_core::TouchGestureConfig::parse_toml_fields` helper.
- Zero `DLIP v4` wire changes are introduced, preserving full compatibility with older `DroidLinux` hosts.
- Unchanged file mtimes are skipped; malformed `touch_*` values log a diagnostic once per mtime and preserve the last valid active configuration across both `GestureArbiter` and `ShellState`.

## Native Wayland & Mixed-Input Coexistence

- **`dl-ui/src/{wayland_app,multi_window}.rs`:** handles `wl_touch::Event::Down`, `Motion`, `Up`, `Cancel`, `Frame`, `Shape`, and `Orientation` with per-slot `touch_contacts: HashMap<i32, u64>`.
- **`dl-kit/src/wayland_host.rs`:** tracks `touch_positions: HashMap<i32, Point>` strictly isolated from mouse `pointer_pos` and forwards `AppEvent::TouchCancel` → `UiEvent::TouchCancel`.
- **Mouse, trackpad, keyboard, and stylus:** remain independent input paths (`InputSource`, `StylusData` with optional `pressure`, `tilt_x_deg`, `tilt_y_deg`, `hovering`, `barrel_button_mask`, `tool`, `tool_id` — unavailable fields remain `None`, never fabricated).

## DLKit & Application Integration

- `Component::touch_capabilities(&self) -> TouchCapabilities` declares **accurate** supported modalities per component (e.g., `TextFieldComponent` declares `TAP | DOUBLE_TAP | TEXT_SELECTION | KEYBOARD | POINTER | A11Y_ACTION`; `TextAreaComponent` declares `TAP | SCROLL | KEYBOARD | POINTER | A11Y_ACTION`; `FontPickerComponent` declares `TAP | KEYBOARD | POINTER | A11Y_ACTION`; `TokenInputComponent` declares `KEYBOARD | POINTER | A11Y_ACTION`).
- `ensure_touch_target(visual, TARGET_MIN_PX)` enforces `44 × 44` minimum (`48 × 48` preferred) hit areas symmetrically without distorting HLG visual bounds.
- `TextTouchSelection` provides shared caret placement, Unicode word selection, handle hit-testing, and edge auto-scroll.
- `DragDropSession` preserves `DragDropOperation::{Move, Copy, Link}`.
- `ScrollContainerComponent`, `SliderComponent`, `RangeSliderComponent`, `SplitContainerComponent`, `ResizableRegionComponent`, `HoldToConfirmComponent`, `RepeatButtonComponent`, and `TextFieldComponent` all handle `TouchCancel` / `PointerCancel` cleanly and return `EventOutcome::Cancelled`.
- `TextFieldComponent` moves the caret on `TouchDown` / `PointerDown` via measured glyph widths and selects the surrounding word on double-click (`click_count >= 2`).
- **`dl-files`:** migrated off its ad-hoc hardcoded `500 ms` timer onto `dl_kit::sdk::touch::GestureArbiter` with `TouchMotion` drag cancellation and `TouchCancel` cleanup; touch drag-to-scroll with momentum is not yet wired in `views.rs`.
- **`dl-terminal`:** handles `TouchDown` / `TouchMotion` scrollback / pane activation and `TouchCancel` cleanup without leaving stuck scroll state; touch text selection and pinch-to-zoom font size are not yet implemented.
- **`dl-edit`:** handles split-divider drag, selection handles, drag-to-scroll, deferred caret placement on `TouchUp`, and `TouchCancel` cleanup without losing IME preedit; does not yet delegate to `GestureArbiter` or implement double-tap word selection on `TouchUp`.
- **`dl-monitor` & `dl-about`:** consume `dl_kit::sdk` components directly (`DataTableComponent`, `ListViewComponent`, `ButtonComponent`).
- **`dl-settings` (`Settings → Gestures`):** persists `TouchGestureConfig` in `appearance.toml` (`CONFIG_VERSION = 9`, migrating `v1..=v8` cleanly) with sliders/switches for timing, thresholds, edge region, momentum, 3-finger workspace swipe, and 4-finger Overview gesture; reports haptics honestly as unavailable when hardware lacks haptic feedback (no fake toggle).

## Real-Hardware Validation Checklist (Pending)

| Scenario | Automated | Real Hardware |
|---|---|---|
| Single-touch & multitouch contact IDs/lifecycle | Yes | Pending |
| Portrait / landscape / HiDPI coordinate scaling (no double scale) | Yes (unit) | Pending |
| System `EdgeSwipe` / 3-finger / 4-finger `wl_touch.cancel` handoff to real Wayland apps | Yes (state/logic) | Pending |
| Live `appearance.toml` Settings → compositor reload | Yes (`touch_sync_tests` on Linux CI) | Pending |
| Device hotplug & removal mid-gesture | Yes (`on_device_removed` / cancel) | Pending |
| Simultaneous mouse + touch + keyboard + stylus | Yes (isolated paths) | Pending |
| Haptic-capable vs non-haptic hardware | Honest UI state | Pending |
| Live `dl-edit` / `dl-terminal` / `dl-files` Wayland touch UX | Yes (`TestHarness`) | Pending |

## Verification & Known Limitations

- Status: **Implemented, automated tests passing, hardware validation pending.**
- Genuine remaining limitations:
  - Dock icon drag-to-reorder and Overview window drag-between-workspaces are not implemented.
  - Cross-app Wayland DnD (`wl_data_device.start_drag`) exists in `dl-ui/src/multi_window.rs`, but first-party apps (`dl-files`, `dl-edit`) do not yet initiate outgoing drag payloads.
  - `dl-files` does not yet wire touch drag-to-scroll momentum; `dl-edit` does not yet use `GestureArbiter` or double-tap word selection on `TouchUp`; `dl-terminal` does not yet implement touch selection or pinch-to-zoom font size.
  - `TextFieldComponent` supports tap caret placement and pointer double-click word selection; touch long-press selection toolbar is not yet wired inside `dl-kit`.
  - `wl_tablet_v2` / `zwp_tablet_manager_v2` protocol bindings and hardware haptic vibrator drivers are not yet implemented.
  - Physical-device multi-touch, hotplug, and HiDPI validation remain pending.
