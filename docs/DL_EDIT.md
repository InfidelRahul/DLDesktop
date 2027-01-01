# DL-Edit (`org.dl.edit`)

First-party text, Markdown, and source-code editor for DLDesktop (`dl`), built on `dl_kit::sdk` (retained `ComponentTree`, `AppRuntime`, `CommandRegistry`, `MenuBarModel`, `TextFieldComponent`, Horizon Luminous Glass `MaterialRole` surfaces, and `dl_platform_linux::services`).

## Architecture

- **Reusable editing engine (`crates/dl-kit/src/editor/`):**
  - `buffer.rs` — `PieceTableBuffer` keeping original bytes immutable with append-only add buffer, incremental `line_starts`, `slice_lines`, undo/redo snapshots, `find_all` / `find_all_opts` / `find_next_opts` / `find_prev_opts` / `replace_range` / `replace_all_opts` (case-sensitive and whole-word), word/line/char stats, `LineEnding` (`LF` / `CRLF`), `TextEncoding` (`UTF-8`, `UTF-8 BOM`, `ISO-8859-1`, `UTF-16 LE`, `UTF-16 BE`), pure-Rust extended grapheme stepping (incl. Devanagari and Arabic combining marks, ZWJ, flags), and hard-breaking `wrap_line`.
  - `highlight.rs` — declarative `LanguageDefinition` registry supporting **18** languages (`Plain`, `Markdown`, `Rust`, `TOML`, `JSON`, `YAML`, `XML`, `HTML`, `CSS`, `JavaScript`, `TypeScript`, `Python`, `Shell`, `SQL`, `C`, `C++`, `INI`, `Log`) with multi-span inline tokenization and `SyntaxLanguage::from_name_or_ext` for fenced code blocks.
  - `markdown.rs` — `parse_markdown` and `parse_inline` supporting headings (`H1`–`H6`), paragraphs, unordered/ordered/task lists, blockquotes, fenced code blocks, GFM tables, horizontal rules, `**bold**`, `*italic*`, `` `code` ``, and `[label](url)`.
  - `recovery.rs` — `save_file_atomic` (temp write + `fsync` + permission preservation + atomic rename + dir `fsync`), `file_modified_externally`, checksummed `DLRCV01` crash-recovery snapshots with `.recovery.corrupt` quarantine (backward compatible with legacy raw `.recovery` files), and persisted `RecentDocuments`.
- **Application (`apps/dl-edit/src/`):**
  - `cli.rs` — terminal argument parser, path validation, help/version output, and conflicting/invalid option rejection.
  - `ipc.rs` — incremental, non-blocking single-instance Unix-domain socket IPC (`DLEDIT_IPC_V1`, `0600` socket, `0700` dir) with typed `IpcBindError`, `resolve_socket_path()`, Linux `SO_PEERCRED` peer-UID verification before reading content, explicit `ConnState` machine (`ReadingHeader` → `ReadingStdin` → `AwaitingDelivery` → `WritingResponse` → `Closed`, plus isolated `waiters` list for `--wait` / `CLOSED\n`), centralized `IpcLimits`, monotonic idle/total/write deadlines, anti-preallocation stdin reservation, fair round-robin scheduling, queued non-blocking response writes, `IpcStats` counters (no per-client log spam), and `(dev, ino)`-guarded stale-socket recovery & `Drop` cleanup.
  - `privileged.rs` — safe `sudoedit`-style privileged handoff (never runs the GUI as root), validating `SUDO_UID`/`SUDO_GID`/`SUDO_USER` against `/etc/passwd` and `0700` `XDG_RUNTIME_DIR`, using `dir_fd` + `openat` + `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC` + unsafe non-sticky writable parent-dir rejection + advisory `flock` + `nlink == 1`/owner verification + fd-based `fchown`/`fchmod`/xattr preservation (`user.*`, `security.selinux` skipped when matching, `system.posix_acl_*`, refusing `security.capability`) + `fstatat` re-check + `renameat` + `fsync(dir_fd)` + `(dev, ino)`-checked Drop cleanup.
  - `doc_state.rs` — versioned `DLDOCSTATE01` document/scroll/viewport persistence (`4 MiB` read cap, `2048`-line parse cap, `256` MRU entries, finite `split_ratio` guard, `load_checked()`) keyed by canonical path and Unix `(dev, ino)` file identity.
  - `prefs.rs` — `EditorPrefs` (12 settings) persisted atomically to `$XDG_CONFIG_HOME/dl/dl-edit.toml`.
  - `state.rs` — `EditorTab`, `EditorSharedState`, per-tab `preview_mode` / `scroll_line` / `scroll_x` / `preview_scroll_y` / `read_only`, wrapped logical-line syntax span slicing (`VisualLine`), `FontAtlas` glyph-metric `point_to_byte`, `Save All` / `Close Others` / `Close All`, `Find Prev`/`Next`/`Replace`/`Replace All` (case-sensitive & whole-word), external-conflict reload/overwrite, `file://` drag-and-drop URI parsing, `goto_line_col`, `open_stdin`, and debounced state persistence.
  - `viewport.rs` — `EditorViewportComponent`: inline syntax highlighting, active-line band, multi-line selection overlay, search-match highlights, horizontal scrolling (`scroll_x`), independent Markdown preview scroll (`preview_scroll_y`), cursor caret, IME preedit underline (preserved across unrelated updates), draggable touch selection handles with scroll-vs-tap disambiguation, proportional scrollbar, resizable split divider (auto-stacked vertically when width `< 600px`), and read-only enforcement.
  - `chrome.rs` — `CompactActionStrip`, `DocumentStrip` (`[RO]` badge, dirty dot, per-tab `×`, `+`, overflow scroll arrows, tab context menu), `ConflictNotice`, `FindActionRow` (`Aa`, `W` whole-word, `Prev`, `Next`, `Rep`, `All`, `X`), `StatusStrip` (`RO`/`RW`, language, encoding, line-ending pills), `ConfirmChangesOverlay`, `EditorPrefsOverlay`, `RecentDocsOverlay`, and `FloatingMenuOverlay`.
  - `main.rs` — CLI entry, root detection & `sudo` handoff, single-instance forwarding / IPC server bind, `AppRuntime` lifecycle (`80ms` tick interval for non-blocking IPC polling & `2s` debounced doc-state flush), shortcut suite, `MenuBarModel`, and graceful shutdown signaling.

## Terminal Usage & CLI Options

Executable name: `dl-edit` (packaged at `/usr/bin/dl-edit`).

```sh
dl-edit                                  # launch or restore recovery drafts
dl-edit file.txt file2.rs                # open one or more files
dl-edit --line 120 document.rs           # jump to 1-indexed line 120
dl-edit --line 120 --column 8 doc.rs     # jump to 1-indexed line 120, column 8
dl-edit --readonly config.toml           # open read-only (blocks edits/saves)
dl-edit --encoding utf-16le notes.txt    # override encoding detection
dl-edit --new-window file.txt            # start separate window/instance
dl-edit --reuse-window file.txt          # explicitly forward to running instance
dl-edit --wait file.txt                  # block until opened tab(s) close
cat application.log | dl-edit -          # load document from stdin
dl-edit --stdin < application.log        # equivalent explicit stdin flag
dl-edit --version                        # print version and exit
dl-edit --help                           # print usage and exit
dl-edit -- -leading-dash.txt             # open filenames starting with '-'
```

- **Indexing convention:** `--line` (`-l`) and `--column` (`-c`) are **1-indexed** (`0` or non-numeric values exit with status `2`). If `--column` is given without `--line`, line defaults to `1`.
- **Conflicting flags:** `--new-window` and `--reuse-window` together exit with status `2`.
- **Missing/invalid paths:** directories, missing parent directories, and unreadable files print a clear error on `stderr` and exit non-zero. Nonexistent files inside an existing parent directory open as a new buffer bound to that path.
- **Standard input:** `-` or `--stdin` reads bytes losslessly into a `stdin-<id>.txt` buffer (max `16 MiB` when forwarded over IPC).

## Single-Instance Operation & Incremental Non-Blocking IPC

- Socket path: `$XDG_RUNTIME_DIR/dl/dl-edit.sock` (validated via `resolve_socket_path()`: must be absolute, real non-symlink dir owned by `geteuid()`). Falls back to `$TMPDIR/dl-edit-<uid>/dl-edit.sock` only when `XDG_RUNTIME_DIR` is unset.
- Permissions: directory `0700` (owned by current UID, symlink-rejected), socket `0600`; `Drop` removes the socket only when `(dev, ino)` still matches the bound socket.
- Error handling: `IpcServer::bind` returns typed `IpcBindError` (`AlreadyRunning`, `StaleSocket`, `PermissionDenied`, `RuntimeDirUnavailable`, `Unexpected`). Startup never silently swallows bind errors (`IpcServer::bind(...).ok()` removed): `--reuse-window` exits non-zero on any resolution/bind/forward error, and `AlreadyRunning` retries forwarding once (or exits non-zero when no file/stdin payload exists) rather than silently launching duplicate instances.
- Non-blocking incremental architecture: every accepted socket is placed in non-blocking mode immediately after `accept()` with zero blocking reads, writes, or `read_exact` calls on the UI loop. Each connection progresses independently across ticks (`ReadingHeader` → `ReadingStdin` → `AwaitingDelivery` → `WritingResponse` → `Closed`) with a shared reusable `8 KiB` read scratch buffer and fair round-robin scheduling (`rr_cursor`). Queued responses (`OK`, `ERR`, `CLOSED`) flush incrementally without blocking. Active `--wait` streams live in a separate bounded `waiters` list so pending connection floods cannot drop `CLOSED\n` notifications.
- Centralized `IpcLimits` & monotonic deadlines (`Instant`):
  - `max_pending_connections = 32` (excess connections receive best-effort non-blocking `ERR server busy` and drop immediately)
  - `max_wait_watchers = 64` (separate from pending connections; disconnected peers pruned via `MSG_PEEK | MSG_DONTWAIT`)
  - `max_accepts_per_tick = 16`, `max_requests_per_tick = 8`, `max_tick_budget = 8ms`, `max_read_chunk_bytes = 64 KiB`
  - `max_line_bytes = 8 KiB`, `max_header_lines = 512`, `max_header_bytes = 64 KiB`, `max_files_per_request = 64`
  - `max_stdin_bytes = 16 MiB`, `max_total_request_bytes = 16 MiB + 64 KiB`, `initial_payload_reserve = 64 KiB` (prevents multi-MiB upfront allocation before bytes arrive)
  - `max_idle_time = 2s` (resets only on forward byte progress), `max_request_time = 10s` (absolute from `accept()` — prevents drip-feed keep-alive), `max_response_write_time = 2s`
- Peer validation & protocol security: Linux `SO_PEERCRED` verified on **both** client and server (`peer.uid == geteuid()`) before reading any request content. `DLEDIT_IPC_V1` allowlists `OPEN` fields only, enforces the mandatory `END` terminator, rejects duplicate `line`/`column`/`readonly`/`wait`/`encoding`/`stdin_len` fields, rejects `0` or overflowing integers, rejects invalid UTF-8/escapes/encodings, rejects unexpected trailing bytes after `END` or `stdin_len`, and tracks rejections/expirations via `IpcStats` counters without per-client log spam.
- `--new-window` skips forwarding and leaves the primary socket owner untouched.
- `--wait` keeps the duplex socket open until every tab opened by that request closes (or the editor exits), then receives `CLOSED\n` (note: waiting clients must keep the duplex socket open rather than calling `shutdown(SHUT_WR)` while awaiting `CLOSED\n`).

## Privileged System-File Editing (`sudo` / `sudoedit`)

**DL-Edit never runs the graphical editor process as root.**

```sh
sudo dl-edit /etc/example.conf
EDITOR="dl-edit --wait" sudoedit /etc/example.conf
```

When `geteuid() == 0`:
1. Validates non-root `SUDO_UID` / `SUDO_GID` and optional `SUDO_USER` against `/etc/passwd` (rejects missing, non-numeric, `UID 0`, missing `/etc/passwd` entry, `SUDO_USER` mismatch, and spoofed `SUDO_GID=0`; prefers `pw_name` and `pw_dir`).
2. Verifies a validated user-owned `XDG_RUNTIME_DIR` (`0700`, `(mode & 0o077) == 0`, non-symlink, `uid == SUDO_UID`) and display socket (`WAYLAND_DISPLAY` or `DISPLAY`). Otherwise refuses cleanly with instructions for `EDITOR="dl-edit --wait" sudoedit <file>`.
3. Opens targets via `dir_fd` (`O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`) + `openat(..., O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)` (rejecting symlinks, directories, and FIFOs) and records `(dev, ino, mode, uid, gid, size, mtime, FNV-1a hash)`.
4. Creates a `0700` temp directory (tracking `(dev, ino)`) and `0600` working copy owned by the invoking user via `openat(..., O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC)`.
5. Spawns unprivileged `dl-edit --wait <tmp>` after `env_clear()`, passing only sanitized invoking-user variables (`USER`, `LOGNAME`, `HOME`, `XDG_RUNTIME_DIR`, display/locale/`PATH`), dropping groups/GID/UID via `setgroups`/`setgid`/`setuid`.
6. On exit: validates `temp_dir` `(dev, ino)` and working-copy `is_file`, `nlink == 1`, and expected `uid`. If unchanged or cancelled, removes temp files without touching target; on change, opens parent `dir_fd` (rejecting world-writable non-sticky dirs and non-root group-writable dirs under root), locks target with non-blocking advisory `flock`, and re-validates `(dev, ino, mode, uid, gid, size, mtime, FNV-1a hash)` — refusing overwrite and preserving the temp draft on conflict or failure.
7. Writes back via `openat(..., O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC)` staging file, calls `fchown` (when privileged), `fchmod(mode & 0o7777)` (after `fchown` to preserve setuid/setgid semantics), and copies supported xattrs (`user.*`, `security.selinux` skipped when destination already matches, `system.posix_acl_access`/`default`; refuses overwrite if `security.capability` is present; ignores `ENOTSUP`/`ENOSYS`). `mtime` intentionally advances on content write. Re-checks target with `fstatat(..., AT_SYMLINK_NOFOLLOW)` right before `renameat`, then `fsync(dir_fd)`. Residual POSIX limit: an uncooperative root writer bypassing `flock` could theoretically race between the final `fstatat` and `renameat` without a kernel atomic replace-if-inode-matches primitive.
8. `Drop` removes `temp_dir` only when `(dev, ino)` still matches the directory created by `prepare()`.

## Document State, Scroll-Position Restoration & Recovery

- State file: `$XDG_STATE_HOME/dl/dl-edit-docstate.v1` (`DLDOCSTATE01`, max `256` MRU entries, atomic write).
- Identity: canonical path + Unix `(dev, ino)` so symlinks and renamed/moved files keep their saved state. Ephemeral paths (`dl-edit-priv-*`, `.recovery`, `sudoedit`, `/var/tmp/`) are never persisted.
- Preserved fields: vertical scroll (`scroll_line`), horizontal scroll (`scroll_x`), independent Markdown preview scroll (`preview_scroll_y`), cursor byte/line/col, selection anchor, active pane (`Edit`/`Split`/`Preview`), `split_ratio`, read-only flag, and content fingerprint.
- Safety: if file contents match the fingerprint, exact clamped byte offsets are restored; if modified substantially or shortened, cursor falls back to clamped `(cursor_line, cursor_col)` and clamped `scroll_line`.
- Debouncing & failure handling: in-memory updates mark dirty; disk writes flush after `2s` idle, on save, on tab close, and on shutdown. `flush_doc_state()` returns `Result<bool, String>`, keeps `doc_state_dirty = true` on write error, records `last_doc_state_error`, preserves the prior valid state file via atomic replacement, and backs off (`5s` doubling to `30s`) without spamming failing writes or triggering full redraws on successful background saves. `DocumentStateStore::load_checked()` caps reads at `4 MiB`, line parsing at `2048` lines, and rejects non-finite `split_ratio` (`NaN`/`inf`) and invalid UTF-8. Edits strictly above `scroll_line` adjust `scroll_line` to keep visible content anchored.
- Crash recovery: dirty non-read-only tabs autosave every `30s` and on close/shutdown as checksummed `DLRCV01` snapshots under `$XDG_STATE_HOME/dl/dl-edit-recovery`; corrupt snapshots are quarantined as `*.recovery.corrupt`.

## Desktop Integration & Packaging

- Desktop entry: [org.dl.edit.desktop](file:///data/data/com.termux/files/home/dl-desktop/packaging/linux/applications/org.dl.edit.desktop) (`Name=DL-Edit`, `Exec=/usr/bin/dl-edit %F`, `StartupWMClass=org.dl.edit`, `Keywords=editor;text;markdown;code;notes;source;`).
- MIME associations: `text/plain`, `text/markdown`, `text/x-markdown`, `text/x-rust`, `text/x-python`, `text/x-shellscript`, `application/x-shellscript`, `text/x-c`, `text/x-c++`, `text/x-csrc`, `text/x-chdr`, `text/x-c++src`, `text/html`, `text/css`, `text/javascript`, `application/javascript`, `application/json`, `application/toml`, `text/x-toml`, `application/yaml`, `application/x-yaml`, `text/xml`, `application/xml`, `text/x-sql`, `text/x-log`. (No catch-all binary MIME types.)
- Debian package: `dl-edit_<version>_<arch>.deb` built by `packaging/debian/build-deb.sh` (installs `/usr/bin/dl-edit`, `org.dl.edit.desktop`, and non-destructive `postinst`/`postrm` calling `update-desktop-database -q /usr/share/applications`).

## Dependencies & Known Limits

- Dependencies: `dl-kit` (`wayland`), `dl-platform-linux` (`services`), `libc = "0.2"` (already in workspace lockfile). Zero new external crates.
- Native Open/Save dialogs require `zenity` or `kdialog` on `PATH` (reports `ServiceError::Unsupported` honestly otherwise; no XDG Desktop Portal backend yet).
- Builds without `--features shaping` use the embedded ASCII `.dlfa` atlas (`0x20..=0x7E`); non-ASCII bytes (Devanagari, Arabic, CJK, emoji) are stored, grapheme-navigated, and round-tripped losslessly.
- Responsive chrome breakpoints consume centralized `dl_kit::sdk::ResponsiveBreakpoints` (`TOOLBAR_LABELS_MIN = 680`, `STATUS_CHIPS_MIN = 480`, `SPLIT_MIN = 600`) and fractional `scale_120` rendering via `Painter`. See [DISPLAY_ARCHITECTURE.md](DISPLAY_ARCHITECTURE.md).
## Verification Status Matrix

- **Implemented & Automated-Test Verified (`dl-edit` `25/25`, `dl-kit editor::` `7/7`, workspace excl. `dl-compositor` passed, `clippy -D warnings`, `release` `2.9M`, arch `12/12`, compliance + SBOM `246`):** CLI parser & exit codes; incremental non-blocking `SO_PEERCRED` IPC (stale recovery, bad paths, 18 invalid/duplicate/oversized/trailing-byte cases, byte-by-byte fragmentation & split `END`, `160 KiB` multi-tick stdin payload, halfway payload disconnect, idle & total request deadlines, anti-preallocation cap, connection limit busy rejection, round-robin fairness with 8 stalled clients + 4 valid clients, `AppRuntime` tick responsiveness under 6 stalled clients, waiter disconnect pruning, shutdown unblocking `--wait` clients, replaced-socket `Drop` safety); privileged working-copy security; `DLDOCSTATE01` persistence + failure/backoff/size/`NaN` guards; 15-step scroll restoration regression; `IME FocusLost`/redraw survival; and touch selection-handle drag vs scroll isolation.
- **Note on missing-parent CLI paths:** nonexistent files inside a nonexistent parent directory pass `resolve_cli_path` and fail inside `open_path_opts` (after Wayland connect) rather than pre-Wayland.
- **Pending Live Wayland / Desktop / Physical-Device Validation:** live Wayland session launch, `xdg-open` registration & `desktop-file-validate`/`xdg-mime`/`update-desktop-database`, root-owned real `sudo`/`sudoedit` interactive handoff, hardware IME composition, physical touchscreen handle ergonomics, and rebuilt `.deb` installation check (`target/deb/` locally holds the prior Dec 29 `.deb`; CI rebuilds fresh `amd64`/`arm64` `.deb`s).

## Build & Test Commands

```sh
cargo fmt --all -- --check
cargo test -p dl-kit editor:: --no-default-features
cargo test -p dl-edit
cargo clippy -p dl-edit --all-targets -- -D warnings
cargo build -p dl-edit --release
DL_EDIT_RENDER_DIR=/tmp/dl-edit-shots cargo test -p dl-edit --no-default-features
./scripts/test-architecture-boundaries.sh
./scripts/compliance-check.sh --sbom
```

## DL Touch Integration Status

- **Implemented & Automated unit-tested / Integration-tested (`TestHarness`):** shared `dl_kit::sdk::touch::TextInteractionController` (`GestureArbiter` + `TextTouchSelection` + `SelectionToolbarState` + `ScrollMomentum`), tap caret placement, live long-press & double-tap word selection, start/end selection handles with edge auto-scroll, contextual HLG selection toolbar (`Select All`, `Copy`, `Cut`, `Paste`, read-only `Cut`/`Paste` disable), drag-to-scroll with momentum, split-divider drag, outgoing `text/plain;charset=utf-8` drag queue (`queue_drag_selection` / `take_drag_start`), and `TouchCancel` cleanup preserving IME preedit.
- **Live Wayland-tested:** Pending.
- **Physical-device-tested:** Pending.
