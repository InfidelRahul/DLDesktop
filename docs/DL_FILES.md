# DL Files (`org.dl.files`)

First-party native file manager for DLDesktop (`dl`), built on `dl_kit::sdk`, `dl-design`, and Horizon Luminous Glass (`HLG`) surfaces with real Linux filesystem operations, safe **Open Terminal Here** integration, capability-detected archive browsing/extraction/compression, ISO/IMG disk-image detection and UDisks2 mount management, bounded background transfers, and cancellable async search.

## Architecture

- **`apps/dl-files/src/model.rs`** — `Location` (`Directory`, virtual `Archive`, `Recent`, `Starred`, `Trash`, `Network`), `DirEntryItem`, `FileMetadata`, `SortKey`/`SortOrder`/`GroupBy`/`ViewMode`, MIME classification, formatting helpers (`format_size`, `format_permissions`, `format_timestamp`), and pure-Rust PNG/GIF/BMP/JPEG header dimension probing.
- **`apps/dl-files/src/prefs.rs`** — atomic key-value preferences (`$XDG_CONFIG_HOME/dl/dl-files.conf`): view mode, hidden files, sort/group, resizable sidebar width (`140`–`320px`), inspector visibility, starred items, and recent locations.
- **`apps/dl-files/src/fs_ops.rs`** — real directory listing, create folder/file, rename (refusing overwrite), duplicate, recursive copy/move with symlink handling and conflict policies (`KeepBoth`, `Replace`, `Skip`), freedesktop Trash (`.trashinfo` with URL-encoded `Path=`) + **Restore from Trash**, permanent deletion, text preview, metadata/owner inspection, and reversible undo stack.
- **`apps/dl-files/src/terminal.rs`** — safe **Open Terminal Here** delegating to `org.dl.terminal.desktop` with structured argv (`--cwd`, `<canonical_path>`). Validates readability and symlink targets; zero shell interpolation.
- **`apps/dl-files/src/archive.rs`** — runtime capability-detected archive engine (`BackendCapabilities`), virtual folder browsing without full extraction, text-entry preview (`64 KiB` cap), selective and full extraction, archive creation with capability-gated options, conflict handling, cancellation, and strict anti-traversal / anti-bomb security limits.
- **`apps/dl-files/src/mounts.rs`** — magic-byte + extension disk-image detection (`ISO 9660`, `GPT`, `MBR`, `ext2/3/4`, `SquashFS`, raw images), `/proc/self/mountinfo` + loop `backing_file` parsing, duplicate-mount prevention, safe unprivileged read-only loop mounting/unmounting via `udisksctl` (UDisks2/PolicyKit), and active-browse unmount refusal.
- **`apps/dl-files/src/tasks.rs`** — bounded worker-pool `TransferManager` (`MAX_ACTIVE_JOBS = 2`, progress, cancel, retry, bounded history) and debounced, cancellable, generation-tagged `SearchCoordinator` (max depth `4`, max `500` results).
- **`apps/dl-files/src/state.rs`** — `FilesState`, multi-tab `TabState` (back/forward history capped at `64`), selection/archive selection, inspector state, dialogs, context menus, sidebar volume refresh.
- **`apps/dl-files/src/views.rs`** — `FilesSidebarComponent`, `FilesWorkspaceComponent` (virtualized Grid & List views, multi-select, DnD, keyboard nav, right-click & touch long-press), `FilesInspectorComponent`, and `FilesOverlayComponent` (all implementing `fn semantics()` using `painter.theme()` tokens exclusively).
- **`apps/dl-files/src/app.rs`** & **`apps/dl-files/src/main.rs`** — `FilesRuntimeApp` wiring `AppRuntime` (`80ms` tick), menu bar, toolbar, breadcrumbs, search, split dual pane, inspector, transfers, and overlays.

## Archive Format Support Matrix (Capability-Detected)

Operations and settings are strictly gated at runtime by `BackendCapabilities::detect()` — unsupported settings (such as RAR creation without `rar`, or ZIP password writing without `7z`/`7zz`) are never falsely advertised.

| Format | Browse (no full extract) | Preview text | Extract | Create | Compression Level | Password Read / Write | Solid | Backend |
|---|---|---|---|---|---|---|---|---|
| `ZIP` | Yes | Yes | Yes | Yes | `0`–`9` (Store/Deflate) | With `7z`/`unzip` / `7z` only | No | Pure Rust (`zip 2`) + optional `7z`/`unzip` |
| `TAR` | Yes | Yes | Yes | Yes | No | No / No | No | Pure Rust (`tar`) |
| `TAR.GZ` / `TGZ` | Yes | Yes | Yes | Yes | `0`–`9` | No / No | No | Pure Rust (`tar` + `flate2`) |
| `GZIP` (`.gz`) | Yes (single stream) | Yes | Yes | Yes (single file) | `0`–`9` | No / No | No | Pure Rust (`flate2`) |
| `TAR.BZ2` / `TBZ2` | `tar`+`bzip2` or `bsdtar` | No | Yes (if present) | `tar`+`bzip2` | No | No / No | No | Host CLI (`Command::arg`) |
| `TAR.XZ` / `TXZ` | `tar`+`xz` or `bsdtar` | No | Yes (if present) | `tar`+`xz` | No | No / No | No | Host CLI |
| `TAR.ZST` / `TZST` | `tar`+`zstd` or `bsdtar` | No | Yes (if present) | `tar`+`zstd` | No | No / No | No | Host CLI |
| `TAR.LZMA` / `TLZ` | `tar`+`lzma` or `bsdtar` | No | Yes (if present) | `tar`+`lzma` | No | No / No | No | Host CLI |
| `BZIP2`/`XZ`/`ZSTD`/`LZMA` | Matching tool | No | Matching tool | Single file | `1`–`9` | No / No | No | Host CLI |
| `7z` | `7z`/`7zz`/`7za` or `bsdtar` | `7z` | `7z` or `bsdtar` | `7z` only | `0`–`9` (`7z`) | `7z` / `7z` | `7z` | Host CLI |
| `RAR` | `unrar`/`7z`/`bsdtar` | `unrar`/`7z` | `unrar`/`7z`/`bsdtar` | `rar` binary **only** | `rar` only | `unrar`/`7z` / `rar` only | `rar` only | Honest extract-only unless `rar` installed |
| `ISO` (archive fallback) | `7z`/`bsdtar`/`isoinfo` | `7z` | `7z`/`bsdtar` | No | No | No / No | No | Read-only fallback when `udisksctl` unavailable |

## Archive Security Limits

- Entry-path validator rejects `..`, absolute paths, backslashes, drive prefixes, and NUL bytes (Zip Slip defense).
- Rejects symlink and hardlink archive members and verifies every destination stays strictly inside the canonicalized extraction directory without traversing existing symlinks.
- Defaults (`ArchiveSecurityLimits`): max `10,000` entries, max `512 MiB` per file, max `2 GiB` total extracted bytes, max `100:1` compression ratio (checked above `1 MiB`), max `64 KiB` text preview.
- Extracted files are never executed automatically.
- Archive creation stages to a temporary file and atomically renames on completion.

## Open Terminal Here

- Available via folder right-click menu, current-directory background context menu, sidebar folder entries, touch long-press menu (`500ms`), and toolbar/menu command `files.open_terminal`.
- `dl-terminal` was extended with structured `--cwd <DIR>` / `--working-directory <DIR>` CLI parsing (handles spaces, Unicode, and leading `-` directory names safely with canonicalization and directory validation).
- `dl-files` never constructs shell command strings and never embeds a second terminal emulator.

## Disk Image Mounting (`ISO` / `IMG`)

- Magic-byte signatures detected: `ISO 9660` (`CD001` at `0x8001`/`0x8801`/`0x9001`), `GPT` (`EFI PART` at `0x200`), `ext2/3/4` (`0xEF53` at `0x438`), `SquashFS` (`hsqs`/`sqsh`), `MBR` (`0x55AA` at `0x1FE`), and raw `.img`/`.raw`.
- Reads `/proc/self/mountinfo` and `/sys/block/loop*/loop/backing_file` to list mounted volumes and prevent duplicate loop mounts of the same image.
- Uses unprivileged `udisksctl loop-setup -r -f <img_path>` and `udisksctl mount -o ro -b <loop_dev>` (UDisks2/PolicyKit authorization). Never runs the GUI as root or calls `sudo` with shell strings.
- Refuses to eject a volume while the user is actively browsing inside it.
- When `udisksctl` is absent, reports an honest error and (for `.iso` files when `7z`/`bsdtar`/`isoinfo` is installed) offers read-only **Archive View** fallback.

## Keyboard Shortcuts

- `Ctrl+C` Copy · `Ctrl+X` Cut · `Ctrl+V` Paste · `Ctrl+A` Select All · `Ctrl+Z` Undo
- `F2` Rename · `Delete` Move to Trash · `Enter` Open · `Backspace` Parent folder
- `Ctrl+L` Location focus · `Ctrl+F` Search focus · `Ctrl+T` New Tab · `Ctrl+N` New Folder · `Ctrl+R` Refresh · `Esc` Dismiss overlay
- `Up` / `Down` Navigate items

## Desktop Integration & Dependencies

- Desktop entry: [org.dl.files.desktop](../packaging/linux/applications/org.dl.files.desktop) (`Exec=dl-files %F`, `StartupWMClass=org.dl.files`, registers `inode/directory` plus supported archive/disk-image MIME types) with `postinst`/`postrm` calling `update-desktop-database` in `packaging/debian/build-deb.sh`.
- Required Rust crates (already in workspace `Cargo.lock`): `dl-kit` (`wayland`), `dl-platform-linux` (`services`), `flate2`, `tar`, `zip`, `libc`.
- Optional runtime tools detected dynamically: `tar`, `bzip2`, `xz`, `zstd`, `lzma`, `7z`/`7zz`/`7za`, `bsdtar`, `unrar`, `rar`, `unzip`, `isoinfo`, `udisksctl` (UDisks2/PolicyKit).

## Known Limitations & Pending Validation

- Live Wayland desktop session testing, drag-and-drop between real desktop windows, physical-device touch/long-press ergonomics, real UDisks2/PolicyKit ISO/IMG loop mounting, `7z`/`unrar`/`bsdtar` live CLI archive interoperability, and full image-thumbnail decoding (only header dimensions are probed today; inline preview shows text/code snippets) remain pending desktop/hardware validation.
- In-dialog inline text editing for `NewFolder`/`NewFile`/`Rename`/`Password` currently exposes dialog actions without a mounted `TextField` widget inside `FilesOverlayComponent`.
- `dl-files` `Network` sidebar entry honestly reports when no SMB/SFTP/NFS shares are mounted via system tools (no built-in GVFS/Samba client).
- Pure-Rust `zip 2` without AES crypto cannot decrypt/encrypt password-protected ZIPs directly; `7z` or `unzip` is required when installed.
