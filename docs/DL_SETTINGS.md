# DL Settings (`org.dl.settings`)

Native first-party System Settings application for DLDesktop (`dl`), built on `dl_kit::sdk`, `dl-design`, and Horizon Luminous Glass (`HLG`).

## Visual Concept Mockup

Clean-room Horizon Luminous Glass structural reference (original DLDesktop identity, `Inter` typography, original alpine-lake & aurora imagery, independent `Blur 30%` / `Opacity 20%` optical-glass sample):

- File: [dl_settings_hlg_concept.jpg](design/dl_settings_hlg_concept.jpg)
- SHA-256: `e5af481f238b70a784e880875d5d5e706aa7174098c4c648da1317bdef4a958d`

## Architecture & Key Modules

- **`apps/dl-settings/src/schema.rs`** — `CONFIG_VERSION = 9`, typed `DlSettings` (incl. `theme_id` validated against `ThemeRegistry::builtin()` with automatic safe fallback to `ThemeId::HLG`, validated `TouchGestureConfig` fields persisted for `Settings → Gestures`, `custom_wallpaper_path`, `titlebar_buttons_side` defaulting to `Left`), validation/clamping, v1–v8 → v9 migration, atomic `0600` fsync+rename persistence (`~/.config/dl/appearance.toml`), 16 `SettingsCategory` entries, **`reset_category()`** (incl. `Gestures`, preserving unrelated categories), and centralized **`SETTING_CATALOG` + ranked `search_settings()`**. The Appearance page displays `Theme Mode · Horizon Luminous Glass (HLG)` with zero alternative-theme cards or placeholder galleries; the Gestures page exposes real timing/threshold/edge/momentum/multitouch controls with honest haptics status (no fake toggle). See [DL_TOUCH.md](DL_TOUCH.md).
- **`apps/dl-settings/src/sysinfo.rs`** — bounded (`256 KiB` cap), fixture-testable, zero-root, zero-shell-interpolation system-info provider (`FullSystemReport`) collecting OS/kernel (`/etc/os-release`, `/proc/sys/kernel/osrelease`), CPU topology (distinguishing physical `(physical id, core id)` cores vs logical processors from `/proc/cpuinfo`), memory (`/proc/meminfo`), fixed-arg `df -Pk` storage, active GPU/driver/API/backend from `$XDG_RUNTIME_DIR/gpu-diag.json`, installed GPU(s) from DRM/KGSL sysfs, Wayland/compositor session metadata, and verified repository/maintainer/license constants. Honestly reports `Unavailable` where host permissions restrict access (e.g. Android SELinux).
- **`apps/dl-settings/src/display_bridge.rs`** — active hardware mode discovery (`display-active.txt` / `*` in `display-modes.txt`), distinct `(width, height, refresh_hz)` parsing, atomic `display-mode.req` writes, and **`30s` `PendingDisplayChange`** confirmation/auto-revert transaction guard.
- **`apps/dl-settings/src/preview.rs`** — procedural RGBA artwork matching DLDesktop's 4 Horizon/Prism wallpapers (`0..=3`) plus `render_glass_sample_from_rgba()` / `render_glass_sample_rgba()` supporting independent blur (`0–100%`) and tint opacity (`0–100%`) on both built-in and custom wallpapers.
- **`apps/dl-settings/src/views.rs`** — custom HLG DLKit components (`SettingsSidebarComponent` tightened to `37px` rows so all 16 categories fit cleanly at `1080×680`, `SearchResultsOverlayComponent`, `ThemeModePillsComponent`, `AccentSwatchesComponent`, `WallpaperPickerComponent` with centered `More…` tile, authentic `DesktopPreviewComponent` with DLDesktop emblem, Top Bar w/ Wi-Fi + clock, floating HLG window honoring user's `Left`/`Right` rounded-square pill controls, mini sidebar + accent card, and Dock w/ original `IconName` glyphs + active dot, plus `GlassPreviewTileComponent`), all using `painter.theme().resolved().colors` exclusively and implementing `fn semantics()`.
- **`apps/dl-settings/src/app.rs`** & **`apps/dl-settings/src/main.rs`** — `SettingsRuntimeApp` (`AppRuntime`, `100ms` tick), balanced default `1080×680` window (`min_size 360×320`), single compact contextual header (`[Categories] [Heading] [Search 210px] [Reset <Category>]`, with full-width portrait heading below the row when narrow `< 600px`), `OverlayContainerComponent` wrapping the 16 mutually-exclusive pages (zero phantom sibling gaps), right-side scroll padding (`14px`) clearing the scrollbar track, contextual `font_preview` (`Aa Bb · Inter 14px`), **no debug text or dead footer** (footer hidden unless staged display changes or an actual error exist), live `titlebar_buttons_right` sync to `Environment` & `DesktopPreview`, upgraded `System` page (`DLDesktop v0.2.0` hero + `Open GitHub` + `Copy System Info` + `Refresh`, 2-column `Hardware` + `Graphics & Session` cards, expandable `Technical Details` + 2-step `Reset All Settings`), global 30s Display confirmation/rollback across navigation & `on_shutdown()`, custom PNG/BMP/PPM wallpaper loading via `dl_kit::sdk::media`, `Auto` display scaling default (`Standard720` maps `3168×1440` `2.2:1` → `1584×720 @ 2.0×`), and live `ServiceRegistry` bindings.

## Single-Owner Window Decorations (`Left` Default / `Right` Optional)

Duplicate window controls had two root causes, both fixed at the ownership layer:
1. `GlassWindow::paint` drew colored dots on the left **and** `Minus`/`WindowMaximize`/`WindowClose` icons on the right simultaneously. Replaced with **exactly one** rounded-square HLG pill control group (`WindowClose`, `Minus`, `WindowMaximize`), placed `Left` by default or `Right` when `env.titlebar_buttons_right` is set, with hit-testing emitting `window.close` / `window.minimize` / `window.maximize`.
2. `dl-compositor` negotiates `zxdg_toplevel_decoration_v1::Mode::ServerSide` while `dl-ui` clients never bound `zxdg_decoration_manager_v1` and still rendered `GlassWindow` chrome. `dl-ui/src/multi_window.rs` now binds `zxdg_decoration_manager_v1`, requests `Mode::ServerSide`, and dispatches `UiEvent::WindowDecorationChanged(server_side)` via `wayland_host.rs` → `WindowContent::set_server_side_decorations(bool)` so `GlassWindow` collapses its titlebar (`tb_h = 0`) whenever the compositor owns decorations.

## Shared Platform Plumbing

- **`crates/dl-kit/src/components/text.rs`** — integrated trailing `×` clear button inside `TextFieldComponent::search` (hidden & zero-width when empty; hover/pressed tints; `ESC` clears), plus newline (`\n`) splitting and word-wrapping in `LabelComponent::measure()` / `paint()` so multi-line cards (`System → About`, `Hardware`, `Graphics & Session`, `Technical Details`, `Network`, `Power`) reserve accurate vertical space without truncation or overlap.
- **`crates/dl-kit/src/components/hlg.rs`, `crates/dl-kit/src/runtime/{event,tree,window}.rs`, `crates/dl-kit/src/wayland_host.rs`, `crates/dl-ui/src/multi_window.rs`, `crates/dl-compositor/src/state.rs`** — single-owner `zxdg_decoration_manager_v1` SSD/CSD negotiation and `Environment::{titlebar_buttons_right, server_side_decorations}`.
- **`crates/dl-kit/src/components/containers.rs`** — `GridContainerComponent` auto row-height (`item_h: 0`) and `cols` clamped to `children.len()` so 2- and 3-card rows span `4K 16:10` (`1920×1200`) evenly.
- **`crates/dl-kit/src/runtime/tree.rs`** — `ComponentTree::is_visible`.
- **`crates/dl-ui/src/image.rs`** — bounded pure-Rust `PNG` / `BMP` / `PPM P6` image decoder + bilinear `scale_rgba_cover` shared by `dl-settings` and `dl-compositor` (`dl_kit::sdk::media`).
- **`crates/dl-ipc/src/lib.rs`, `crates/dl-session/src/server.rs`, `crates/dl-shell/src/{ipc_client,state,scene,kit_view}.rs`, `crates/dl-compositor/src/{events,state,server}.rs`** — additive `GetAppearanceExt` / `AppearanceExtState` IPC (preserving `AppearanceSnapshot` compatibility with `DroidLinux`), custom wallpaper decoding in `dl-compositor`, live `SessionClient::get_appearance_ext()` polling on startup + 500ms `appearance.toml` mtime check inside `dl-compositor/src/server.rs` (150ms socket timeout), symmetric `Left`/`Right` titlebar icon & title placement in `dl-shell/src/scene.rs`, plus live `ShellState` bindings for `dock_size_px`, `dock_running_indicators`, `blur_behind_panels`, and `titlebar_buttons_right`.
- **`crates/dl-kit/src/runtime/app.rs`** — routes unhandled `window.close` commands emitted by `GlassWindow` / `window_chrome` straight through `on_window_close_requested` so standalone CSD close controls close windows cleanly.

## Immediate vs. Staged Settings

- **Immediate-apply (persisted via `save_if_changed`, zero duplicate writes):** `theme_pref`, `accent`, `wallpaper_id`, `custom_wallpaper_path`, `blur_enabled`, `glass_blur_pct`, `glass_opacity_pct`, `window_animations`, `dock_animations`, `blur_behind_panels`, `font_family`, `text_size_px`, `ui_density`, `ui_style`, `workspace_count`, `dock_position`, `dock_auto_hide`, `dock_size_px`, `dock_magnification`, `dock_running_indicators`, `focus_follows_pointer`, `titlebar_buttons_side`, `dnd_enabled`, `screen_timeout_min`, `reduced_motion`, `high_contrast`.
- **Staged (`Apply Changes` / `Cancel` in footer):** `scale_override`, `orientation_pref`, and hardware `mode` (`request_mode()` triggers the **30s Keep/Revert** workflow and does **not** commit to `appearance.toml` until `Keep Changes`).

## Ownership & Runtime Sync Matrix

Single authoritative file: `$XDG_CONFIG_HOME/dl/appearance.toml` (fallback `~/.config/dl/appearance.toml`).

| Category | Storage / IPC | Actual Runtime Status |
|---|---|---|
| `Appearance` | `appearance.toml` → `AppearanceState` + `AppearanceExtState` | Core theme/accent/wallpaper/blur/opacity live in `dl-compositor`/`dl-shell`; custom PNG/BMP/PPM wallpaper decoded by shared `dl_ui::image`; font/text/density/window-anim/dock-anim/panel-blur carried by `AppearanceExtState` |
| `Desktop` | `appearance.toml` → `AppearanceState` + `AppearanceExtState` | `ui_style` live; `workspace_count` carried in `AppearanceExtState` |
| `Dock` | `appearance.toml` → `AppearanceState` + `AppearanceExtState` | Single dock; position, auto-hide, `dock_size_px`, & `dock_running_indicators` wired in `dl-shell` |
| `Top Bar` | `appearance.toml` → `AppearanceExtState` | `blur_behind_panels` wired into `dl-shell` `SceneBuilder` |
| `Windows` | `appearance.toml` → `AppearanceExtState` | `titlebar_buttons_right` wired into `dl-shell` `window_chrome_rects` |
| `Display` | `$DL_DISPLAY_BRIDGE_DIR` + `appearance.toml` | Active-mode discovery, width×height@Hz request, overlap guard, 30s Keep/Revert, `on_shutdown` rollback |
| `Input` & `Gestures` | `libinput` / XKB / `dl-core::GestureArbiter` | Honest read-only boundary (no fake sliders) |
| `Notifications`, `Sound`, `Network`, `Power`, `Applications` | `ServiceRegistry` | Live when corresponding host daemon is present; honest unavailable errors otherwise |
| `Users & Security` | `$USER`, `/proc/self/status`, polkit/passwd | Honest read-only readout (GUI never runs as root) |
| `Accessibility` | `appearance.toml` + `ServiceCapabilities` | Motion & contrast live; AT-SPI2 status live |
| `System` | `apps/dl-settings/src/sysinfo.rs` + `df -Pk` | Live OS/kernel, physical vs logical CPU topology, RAM, storage, `$XDG_RUNTIME_DIR/gpu-diag.json` active GPU, DRM/KGSL installed GPUs, `Open GitHub`, `Copy System Info`, expandable `Technical Details`, 2-step `Reset All Settings` |

## Adding a New Setting or Category

1. Add the typed field, default, `validate()`, `reset_category()`, `serialize_appearance()`, and `parse_settings()` branch in [schema.rs](../apps/dl-settings/src/schema.rs).
2. Add a `SettingMeta` entry to `SETTING_CATALOG` (with its control's `target_key`) and `setting_value_label()` branch so live search indexes and focuses it automatically.
3. For a new category, append to `SettingsCategory::ALL` and add its page `NodeId` and HLG card in [app.rs](../apps/dl-settings/src/app.rs).
4. Add unit/harness tests in [tests.rs](../apps/dl-settings/src/tests.rs).

## Validation Status & Pending Hardware Checks

- **Automated tests (`apps/dl-settings/src/tests.rs`):** `10/10` passed (+ 4 ignored screenshot exporters incl. `export_settings_refinement_snaps` and `export_all_categories_snaps` — all 16 categories plus Dark mode, Right controls, SSD mode, `System → About`, Ultrawide `3168×1440 @ 2.0×`, and Portrait `540×1200 @ 2.0×` visually inspected).
- **Automated Wayland E2E (CI `debian-x86_64`):** `apps_e2e` launches fresh release `dl-settings` against `DlCompositorServer`.
- **Limitations / pending live hardware work:** JPEG/WebP custom wallpaper formats (built-in pure-Rust decoder supports PNG/BMP/PPM P6); per-device input/key-repeat/gesture daemons; real NetworkManager/BlueZ/PipeWire/UPower/AT-SPI2 daemons; live Wayland SSD/CSD, real compositor backdrop blur, & `3168×1440` visual verification on physical hardware; Android/SELinux sandboxes restrict `/proc/sys/kernel/osrelease` and `/etc/os-release` (reported honestly as `Unavailable`).
