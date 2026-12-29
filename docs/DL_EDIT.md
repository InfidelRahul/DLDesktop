# DL-Edit (`org.dl.edit`)

First-party plain-text and Markdown document editor for DLDesktop (`dl`), built directly on `dl-kit`'s retained UI application framework (`AppRuntime`, `ComponentTree`, declarative `UiNode` composition, `CommandRegistry`, `MenuBarModel`, `ToolbarComponent`, `TabBarComponent`, `DialogComponent`, and `dl_platform_linux::services`).

## Architecture

- **Reusable editing engine (`crates/dl-kit/src/editor/`):**
  - `buffer.rs` — `PieceTableBuffer` keeping original file bytes immutable while recording edits in an append-only add buffer, with incremental `line_starts` indexing, visible-line slicing (`slice_lines`), undo/redo snapshot stacks, `find_all`/`replace_all`, word/line/char stats, `LineEnding` (`LF` / `CRLF`) preservation, `TextEncoding` (`UTF-8`, `UTF-8 BOM`, lossless `Latin-1` fallback), pure-Rust grapheme boundary stepping, and word wrapping.
  - `highlight.rs` — incremental line-level `SyntaxLanguage` tokenizer (`Plain`, `Markdown`, `Json`, `Xml`, `Yaml`, `Toml`, `Ini`, `Log`).
  - `markdown.rs` — `parse_markdown` producing headings, paragraphs, lists, blockquotes, fenced code blocks, and horizontal rules for live split/preview rendering.
  - `recovery.rs` — `save_file_atomic` (temp write + `sync_all` + rename), `file_modified_externally` conflict probe, autosave recovery snapshots, and `RecentDocuments`.
- **Application (`apps/dl-edit/src/main.rs`):**
  - Tabbed editor viewport (`EditorViewportComponent`) mounted via `mount_root`/`UiNode`.
  - Toolbar & menu commands: `New`, `Open...`, `Save`, `Save As...`, `Close Tab`, `Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Select All`, `Find`, `Find Next`, `Replace All`, `Word Wrap`, `Line Numbers`, `Cycle Preview` (`Edit` / `Split` / `Preview`), `Zoom In` / `Zoom Out`, `Toggle LF/CRLF`.
  - Dirty-tab close confirmation via modal `DialogComponent`.
  - Periodic autosave recovery drafts under `$XDG_STATE_HOME/dl/dl-edit-recovery` (cleared on explicit save) and external-modification status warning.
  - Clipboard wired through `ctx.services.clipboard` (`wl_data_device` on Wayland; in-memory fallback in headless tests) and IME commits routed through `UiEvent::Ime(ImeEvent::Commit)`.
  - File-open integration from `dl-files` via `"files.open_edit"` (`app_launcher.launch_app("dl-edit", ...)`).

## Packaging & Desktop Integration

- Desktop entry: `packaging/linux/applications/org.dl.edit.desktop` (`org.dl.edit`).
- Debian package: `dl-edit_<version>_<arch>.deb` built by `packaging/debian/build-deb.sh` and depended on by `dl-desktop`.

## Testing & Known Limits

- Run `cargo test -p dl-kit editor::` and `cargo test -p dl-edit`.
- Offline Cargo cache lacks `rustybuzz`/`cosmic-text`/`harfbuzz`, so `dl-ui` font rendering uses the embedded ASCII `.dlfa` atlas (`0x20..=0x7E`); non-ASCII bytes are stored and round-tripped losslessly in `PieceTableBuffer`.
- Native open/save file dialogs require `zenity` or `kdialog` on `PATH` (otherwise `ServiceError::Unsupported` is reported cleanly in the status bar).
- Interactive live Wayland rendering and input testing are pending hardware/display session validation.
