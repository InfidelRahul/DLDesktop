# DL-Edit (`org.dl.edit`)

First-party text and code document editor for DLDesktop (`dl`), built directly on `dl_kit::sdk` (retained `ComponentTree`, `AppRuntime`, `CommandRegistry`, `MenuBarModel`, `TextFieldComponent`, Horizon Luminous Glass `MaterialRole` surfaces, and `dl_platform_linux::services`).

## Architecture

- **Reusable editing engine (`crates/dl-kit/src/editor/`):**
  - `buffer.rs` — `PieceTableBuffer` keeping original file bytes immutable with append-only add buffer, incremental `line_starts`, `slice_lines`, undo/redo snapshots, `find_all` / `find_next` / `find_prev` / `replace_range` / `replace_all`, word/line/char stats, `LineEnding` (`LF` / `CRLF`), `TextEncoding` (`UTF-8`, `UTF-8 BOM`, `ISO-8859-1`, `UTF-16 LE`, `UTF-16 BE`), pure-Rust extended grapheme stepping (incl. Devanagari and Arabic combining marks, ZWJ, flags), and hard-breaking `wrap_line`.
  - `highlight.rs` — declarative `LanguageDefinition` registry supporting **18** languages (`Plain`, `Markdown`, `Rust`, `TOML`, `JSON`, `YAML`, `XML`, `HTML`, `CSS`, `JavaScript`, `TypeScript`, `Python`, `Shell`, `SQL`, `C`, `C++`, `INI`, `Log`) with multi-span inline tokenization and `SyntaxLanguage::from_name_or_ext` for fenced code blocks.
  - `markdown.rs` — `parse_markdown` and `parse_inline` supporting headings (`H1`–`H6`), paragraphs, unordered/ordered/task lists, blockquotes, fenced code blocks, GFM tables, horizontal rules, `**bold**`, `*italic*`, `` `code` ``, and `[label](url)`.
  - `recovery.rs` — `save_file_atomic` (temp write + `fsync` + rename + dir `fsync`), `file_modified_externally`, checksummed `DLRCV01` crash-recovery snapshots with `.recovery.corrupt` quarantine (backward compatible with legacy raw `.recovery` files), and persisted `RecentDocuments`.
- **Application (`apps/dl-edit/src/`):**
  - `prefs.rs` — `EditorPrefs` (font family, font size, line spacing, word wrap, line numbers, tab width, indent mode, default encoding, default line ending, syntax highlighting, default Markdown preview mode, autosave recovery) persisted atomically to `$XDG_CONFIG_HOME/dl/dl-edit.toml`.
  - `state.rs` — `EditorTab`, `EditorSharedState`, wrapped logical-line span slicing (`VisualLine`), `FontAtlas` glyph-metric `point_to_byte`, `Save All` / `Close Others` / `Close All`, `Find Prev`/`Next`/`Replace`/`Replace All` + case sensitivity + match counter, external-conflict reload/overwrite, `file://` drag-and-drop path decoding, and autosave/recovery integration.
  - `viewport.rs` — `EditorViewportComponent`: per-span inline syntax highlighting (sliced from full logical lines across wrapped segments), active-line tint, multi-line selection overlay, search-match highlights, cursor caret, IME preedit underline, draggable touch selection handles, proportional clickable/draggable scrollbar, resizable split-pane divider (auto-stacked vertically when width `< 600px`), and rich live Markdown preview (tables, task checkboxes, syntax-highlighted fenced code blocks, inline emphasis/code/links).
  - `chrome.rs` — `CompactActionStrip` (responsive labels/icons), `DocumentStrip` (dirty dot, per-tab `×`, `+`, overflow scroll arrows, secondary-click tab menu), `ConflictNotice`, `FindActionRow`, `StatusStrip` (clickable language/encoding/line-ending pills), `ConfirmChangesOverlay`, `EditorPrefsOverlay`, `RecentDocsOverlay`, and `FloatingMenuOverlay`.
  - `main.rs` — `DlEditApp` coordinating `AppRuntime`, full shortcut suite (`Ctrl+N/O/S/Shift+S/Shift+N/W/Z/Shift+Z/Y/F/H/=/-/0/Esc`, plus viewport `Ctrl+X/C/V/A/Left/Right/Home/End/Tab`), `MenuBarModel`, and graceful close/shutdown autosave.
- **Host & launcher fixes shipped alongside:**
  - `AppRuntime::dispatch_event` (`crates/dl-kit/src/runtime/app.rs`) routes descriptor-only shortcuts to `Application::on_command`.
  - `RuntimeMultiHost::on_drag_drop` (`crates/dl-kit/src/wayland_host.rs`) forwards Wayland `wl_data_device` drag-and-drop events as `UiEvent::Drag(DragEvent::*)`.
  - `dl-files` launches `"org.dl.edit.desktop"`, and `LinuxAppLauncher::launch_app` falls back cleanly to `dl-<name>` binaries when `.desktop` entries or `gtk-launch` are absent.

## Packaging & Desktop Integration

- Desktop entry: `packaging/linux/applications/org.dl.edit.desktop` (`org.dl.edit`).
- Debian package: `dl-edit_<version>_<arch>.deb` built by `packaging/debian/build-deb.sh` and depended on by `dl-desktop`.

## Testing & Known Limits

- Run `cargo test -p dl-kit editor::` and `cargo test -p dl-edit`.
- Render real-canvas headless screenshots on demand via `DL_EDIT_RENDER_DIR=<dir> cargo test -p dl-edit --no-default-features`.
- Offline builds without `--features shaping` use the embedded ASCII `.dlfa` atlas (`0x20..=0x7E`); non-ASCII bytes (Devanagari, Arabic, CJK, emoji) are stored, navigated by extended grapheme cluster, and round-tripped losslessly in `PieceTableBuffer`.
- Native open/save file dialogs require `zenity` or `kdialog` on `PATH` (otherwise `ServiceError::Unsupported` is reported cleanly in the status bar without fake dialogs).
- Interactive live Wayland rendering, IME composition on a physical device, and touch selection handle ergonomics remain pending hardware validation.
