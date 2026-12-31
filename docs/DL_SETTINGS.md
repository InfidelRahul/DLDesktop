# DL Settings (`org.dl.settings`)

Native first-party System Settings application for DLDesktop (`dl`), built on `dl_kit::sdk`, `dl-design`, and Horizon Luminous Glass (`HLG`).

## Visual Concept Mockup

Clean-room Horizon Luminous Glass concept mockup (original DLDesktop identity, `Inter` typography, original alpine-lake & aurora wallpapers, independent `Blur 30%` / `Opacity 20%` optical-glass sample):

- File: [dl_settings_hlg_concept.jpg](design/dl_settings_hlg_concept.jpg)
- SHA-256: `e5af481f238b70a784e880875d5d5e706aa7174098c4c648da1317bdef4a958d`

## Repository Audit Summary (Before Refactor)

- Previously a single 1,527-line `main.rs` dumped all appearance/display/dock/accessibility controls onto one static scrolling page regardless of which of the 18 sidebar items was selected.
- Missing: category-switched pages, sidebar subtitles, `Theme Mode` icon pills, circular `Accent Color` swatches, `Wallpaper` thumbnails + live `Desktop Preview`, 3-column `Transparency & Blur` / `Visual Effects` / `Font & Text` card row, 15-second Display auto-revert confirmation, `Sound`/`Network`/`Bluetooth`/`Power`/`Applications`/`Users`/`System` live panels, `StartupWMClass` in `.desktop`, and `docs/DL_SETTINGS.md`.
- Existing live sync infrastructure (`~/.config/dl/appearance.toml` → `dl-session` IPC v4 → `dl-compositor` / `dl-shell`, plus `$DL_DISPLAY_BRIDGE_DIR`) and `dl_kit::sdk::services::ServiceRegistry` were preserved and reused without introducing duplicate stores.

## Architecture

- **`apps/dl-settings/src/schema.rs`** — `CONFIG_VERSION = 6`, typed `DlSettings`, validation/clamping, v1–v5 → v6 migration, atomic fsync+rename persistence (`~/.config/dl/appearance.toml`), 16 `SettingsCategory` definitions with icons/subtitles/keywords/`sync_scope()` (`SyncScope::badge()`), and cross-category search (`filter_categories`).
- **`apps/dl-settings/src/display_bridge.rs`** — hardware mode parsing from `$DL_DISPLAY_BRIDGE_DIR/display-modes.txt`, atomic `display-mode.req`, and 15-second `PendingDisplayChange` confirmation/auto-revert state machine.
- **`apps/dl-settings/src/preview.rs`** — procedural RGBA artwork matching DLDesktop's 4 original Horizon/Prism wallpapers (`0..=3`) plus separable box-blur & optical-glass tint compositing (`HLG_EDGE_TINT_INTENSITY`) with strictly independent blur and opacity.
- **`apps/dl-settings/src/views.rs`** — custom HLG DLKit components (`SettingsSidebarComponent`, `ThemeModePillsComponent`, `AccentSwatchesComponent`, `WallpaperPickerComponent`, `DesktopPreviewComponent`, `GlassPreviewTileComponent`), all using `painter.theme().resolved().colors` exclusively and implementing `fn semantics()`.
- **`apps/dl-settings/src/app.rs`** & **`apps/dl-settings/src/main.rs`** — `SettingsRuntimeApp` (`AppRuntime`, `100ms` tick), header (`Settings` + `Search settings...` + `Clear` button), persistent responsive sidebar (`136px` portrait / `184px` medium / `220px` desktop), 16 dedicated category pages (responsive `GridContainerComponent` hero + 3-col cards on `Appearance`, live `DesktopPreviewComponent` on `Appearance`/`Dock`/`Display`, `df -Pk /` storage readout on `System`), 15s display revert banner, footer (`Reset to Defaults` + live status + `Apply Changes`), shortcuts (`Ctrl+F`, `Ctrl+R`, `Up`/`Down`), and `ServiceRegistry` wiring (`FileDialogService` on wallpaper `More…`, honest degradation when unavailable).

## Configuration Ownership & Sync Matrix

Single authoritative file: `$XDG_CONFIG_HOME/dl/appearance.toml` (fallback `~/.config/dl/appearance.toml`).

| Category / Setting | Storage / Service | Actual Runtime Status |
|---|---|---|
| `Appearance` (`theme`, `accent`, `wallpaper_id`, `blur_enabled`, `glass_blur_pct`, `glass_opacity_pct`) | `appearance.toml` → `dl-session` IPC v4 | **Live synced** to `dl-compositor` / `dl-shell` |
| `Appearance` (`window_animations`, `dock_animations`, `blur_behind_panels`, `font_family`, `text_size_px`, `ui_density`) | `appearance.toml` (v6 additive) | Persisted & validated locally (shell binding pending) |
| `Desktop` (`ui_style`, `workspace_count`) | `appearance.toml` | `ui_style` **live synced**; `workspace_count` persisted |
| `Dock` (`dock_position`, `dock_auto_hide`, `dock_size_px`, `dock_magnification`, `dock_running_indicators`) | `appearance.toml` | Single dock; position & auto-hide **live synced**; size/mag/indicators persisted |
| `Top Bar` (`blur_behind_panels`) | `appearance.toml` | Persisted locally |
| `Windows` (`window_animations`, `focus_follows_pointer`, `titlebar_buttons_side`) | `appearance.toml` | Persisted locally (compositor policy pending) |
| `Display` (hardware modes, `scale_override`, `orientation_pref`) | `$DL_DISPLAY_BRIDGE_DIR` + `appearance.toml` | Atomic mode switch resets scale to `Auto`; 15s auto-revert guard |
| `Input` & `Gestures` | `libinput` / XKB / `dl-core::GestureArbiter` | Honest informational boundary (no fake sliders) |
| `Notifications` (`dnd_enabled`, test notification) | `appearance.toml` + `NotificationService` | Test notification live when daemon present; DND persisted |
| `Sound` (volume, mute, default sink) | `AudioService` | Live when PipeWire/audio service present; honest unavailable otherwise |
| `Network` (Wi-Fi, Bluetooth) | `NetworkService` + `BluetoothService` | Live toggle/status when NetworkManager/BlueZ present |
| `Power` (battery/AC/level, `screen_timeout_min`) | `PowerService` + `appearance.toml` | Live battery readout when UPower/sysfs present |
| `Applications` (autostart list) | `AutostartService` | Live XDG autostart listing |
| `Users & Security` | `$USER`, `/proc/self/status`, host polkit/passwd | Honest read-only readout (GUI never runs as root) |
| `Accessibility` (`reduced_motion`, `high_contrast`, AT-SPI2) | `appearance.toml` + `ServiceCapabilities` | Motion & contrast **live synced**; AT-SPI2 probe live |
| `System` (OS, kernel, arch, CPU, RAM, About DLDesktop) | `SystemInfoService` | Live readout + version/license info |

## Adding a New Setting or Category

1. Add the typed field, default, `validate()` clamp, `serialize_appearance()`, and `parse_settings()` branch in [schema.rs](../apps/dl-settings/src/schema.rs).
2. For a new category, append a variant to `SettingsCategory::ALL` with `as_key`, `label`, `subtitle`, `icon`, `search_keywords`, and `sync_note`, then add its `NodeId` and HLG `GlassCard` page in [app.rs](../apps/dl-settings/src/app.rs).
3. Add round-trip/validation/search/render coverage in [tests.rs](../apps/dl-settings/src/tests.rs).

## Desktop Registration

- [org.dl.settings.desktop](../packaging/linux/applications/org.dl.settings.desktop): `Exec=dl-settings`, `StartupWMClass=org.dl.settings`, `Categories=Settings;DesktopSettings;`, `Keywords=...`.
- Preserves `app_id = "org.dl.settings"` and `title = "Settings"` for `dl-compositor` `apps_e2e`.

## Validation Status & Pending Runtime Checks

- **Automated tests (`apps/dl-settings/src/tests.rs`):** `6/6` passed (+ ignored `export_visual_snapshots` test to render real-time PNG/PPM captures via `TestHarness`) — schema round-trip, atomic save, v5→v6 migration, clamping, corrupt recovery, cross-category keyword search + `Clear` search reset, 15s Display auto-revert & Keep Changes, scale reset on mode switch, independent blur/opacity preview rendering, all 16 categories switching & rendering, portrait/desktop bounds + non-collapsed card controls, independent opacity slider drag, touch tap on blur switch, and unsupported service degradation.
- **Visual screenshot comparison (vs. [dl_settings_hlg_concept.jpg](design/dl_settings_hlg_concept.jpg)):** inspected real rendered `1180×760` Light, `1180×760` Dark, `1080×680` Dock Left, and `420×700` Portrait captures across 4 iterations; fixed root causes in `dl-ui` (`Canvas::set_clip` pixel-exact clipping), `dl-kit` (`Painter` clip sync + Light/Dark adaptive `GlassWindow` titlebar ink + `GridContainerComponent` auto row-height when `item_h == 0`), and `dl-settings` (outer/footer `StackComponent::specs`, duplicate `GlassCard` padding removal, square optical-glass tile beside stacked Blur/Opacity sliders, live `win.tree.set_environment` sync, single-row portrait pills/8 swatches/5 wallpaper tiles).
- **Automated Wayland E2E (CI `debian-x86_64`):** `apps_e2e` launches fresh release `dl-settings` against `DlCompositorServer` (verifies map, metadata, `wl_shm` commit, shell close).
- **Pending live desktop / hardware validation:** interactive `dl-session` IPC v4 live sync on real device, real `$DL_DISPLAY_BRIDGE_DIR` mode switch & 15s revert on Android/DRM displays, live NetworkManager/BlueZ/PipeWire/UPower/AT-SPI2 daemons, and custom image-file wallpaper persistence in `dl-compositor` after `FileDialogService` selection (`More…`).
