# DL Settings (`org.dl.settings`)

Native first-party System Settings application for DLDesktop (`dl`), built on `dl_kit::sdk`, `dl-design`, and Horizon Luminous Glass (`HLG`).

## Visual Concept Mockup

Clean-room Horizon Luminous Glass structural reference (original DLDesktop identity, `Inter` typography, original alpine-lake & aurora imagery, independent `Blur 30%` / `Opacity 20%` optical-glass sample):

- File: [dl_settings_hlg_concept.jpg](design/dl_settings_hlg_concept.jpg)
- SHA-256: `e5af481f238b70a784e880875d5d5e706aa7174098c4c648da1317bdef4a958d`

## Architecture & Key Modules

- **`apps/dl-settings/src/schema.rs`** — `CONFIG_VERSION = 7`, typed `DlSettings` (incl. `custom_wallpaper_path`), validation/clamping, v1–v6 → v7 migration, atomic fsync+rename persistence (`~/.config/dl/appearance.toml`), 16 `SettingsCategory` entries, **`reset_category()`** (per-section reset preserving unrelated categories), and centralized **`SETTING_CATALOG` + ranked `search_settings()`** across individual settings.
- **`apps/dl-settings/src/display_bridge.rs`** — active hardware mode discovery (`display-active.txt` / `*` in `display-modes.txt`), distinct `(width, height, refresh_hz)` parsing, atomic `display-mode.req` writes, and **`30s` `PendingDisplayChange`** confirmation/auto-revert transaction guard.
- **`apps/dl-settings/src/preview.rs`** — procedural RGBA artwork matching DLDesktop's 4 Horizon/Prism wallpapers (`0..=3`) plus `render_glass_sample_from_rgba()` / `render_glass_sample_rgba()` supporting independent blur (`0–100%`) and tint opacity (`0–100%`) on both built-in and custom wallpapers.
- **`apps/dl-settings/src/views.rs`** — custom HLG DLKit components (`SettingsSidebarComponent`, `SearchResultsOverlayComponent`, `ThemeModePillsComponent`, `AccentSwatchesComponent`, `WallpaperPickerComponent`, `DesktopPreviewComponent`, `GlassPreviewTileComponent`), all using `painter.theme().resolved().colors` exclusively and implementing `fn semantics()`.
- **`apps/dl-settings/src/app.rs`** & **`apps/dl-settings/src/main.rs`** — `SettingsRuntimeApp` (`AppRuntime`, `100ms` tick), inline-clear search (`TextFieldComponent::search` trailing `×`, no separate Clear button), integrated live `SearchResultsOverlayComponent` jumping straight to the matching setting & focusing it, centralized `dl_design::ResponsivePolicy` driving collapsible portrait `Categories` drawer (`< 600px`) / persistent wide sidebar (`≥ 600px`, `248px` at `>= 1400px`) and ultrawide preview/content bounds (`3168×1440` `2.2:1`), per-category `Reset <Category>` header action + 2-step `Reset All Settings` in `System`, contextual footer (`Apply Changes` + `Cancel` visible **only** when staged display changes exist), global 30s Display confirmation/rollback across navigation & `on_shutdown()`, custom PNG/BMP/PPM wallpaper loading via `dl_kit::sdk::media`, Display class & exact fractional scale readout (`1.0x`–`4.0x`), and live `ServiceRegistry` bindings.

## Shared Platform Plumbing

- **`crates/dl-kit/src/components/text.rs`** — integrated trailing `×` clear button inside `TextFieldComponent::search` (hidden & zero-width when empty; hover/pressed tints; `ESC` clears).
- **`crates/dl-kit/src/components/containers.rs`** — `GridContainerComponent` auto row-height (`item_h: 0`) and `cols` clamped to `children.len()` so 2- and 3-card rows span `4K 16:10` (`1920×1200`) evenly.
- **`crates/dl-kit/src/runtime/tree.rs`** — `ComponentTree::is_visible`.
- **`crates/dl-ui/src/image.rs`** — bounded pure-Rust `PNG` / `BMP` / `PPM P6` image decoder + bilinear `scale_rgba_cover` shared by `dl-settings` and `dl-compositor` (`dl_kit::sdk::media`).
- **`crates/dl-ipc/src/lib.rs`, `crates/dl-session/src/server.rs`, `crates/dl-shell/src/{ipc_client,state,scene,kit_view}.rs`, `crates/dl-compositor/src/{events,state}.rs`** — additive `GetAppearanceExt` / `AppearanceExtState` IPC (preserving `AppearanceSnapshot` compatibility with `DroidLinux`), custom wallpaper decoding in `dl-compositor`, plus live `ShellState` bindings for `dock_size_px`, `dock_running_indicators`, `blur_behind_panels`, and `titlebar_buttons_right`.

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
| `System` | `SystemInfoService` + `df -Pk /` | Live OS/CPU/RAM/storage readout + global `Reset All Settings` (2-step confirm) |

## Adding a New Setting or Category

1. Add the typed field, default, `validate()`, `reset_category()`, `serialize_appearance()`, and `parse_settings()` branch in [schema.rs](../apps/dl-settings/src/schema.rs).
2. Add a `SettingMeta` entry to `SETTING_CATALOG` (with its control's `target_key`) and `setting_value_label()` branch so live search indexes and focuses it automatically.
3. For a new category, append to `SettingsCategory::ALL` and add its page `NodeId` and HLG card in [app.rs](../apps/dl-settings/src/app.rs).
4. Add unit/harness tests in [tests.rs](../apps/dl-settings/src/tests.rs).

## Validation Status & Pending Hardware Checks

- **Automated tests (`apps/dl-settings/src/tests.rs`):** `6/6` passed (+ ignored `export_visual_snapshots` rendering 5 viewports: `4K 16:10` `1920×1200` Light, `1180×760` Dark, `1180×760` live search `"blu"`, `1180×760` staged Display + 30s banner, `420×700` Portrait collapsed drawer).
- **Automated Wayland E2E (CI `debian-x86_64`):** `apps_e2e` launches fresh release `dl-settings` against `DlCompositorServer`.
- **Limitations / pending live hardware work:** compositor loop polling `GetAppearanceExt` automatically on live Debian TTY/Wayland sessions (currently handled via `HostCommand::ApplyAppearanceExt`); JPEG/WebP custom wallpaper formats (built-in pure-Rust decoder supports PNG/BMP/PPM P6); per-device input/key-repeat/gesture daemons; real NetworkManager/BlueZ/PipeWire/UPower/AT-SPI2 daemons; real `$DL_DISPLAY_BRIDGE_DIR` mode switch & 30s revert on Android/DRM displays.
