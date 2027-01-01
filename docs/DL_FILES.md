# DL Files (`org.dl.files`)

First-party native file manager for DLDesktop (`dl`), built on `dl_kit::sdk`, `dl-design`, and Horizon Luminous Glass (`HLG`) surfaces with real Linux filesystem operations, real interactive DLKit modal dialogs, safe **Open Terminal Here** integration, hardened TOCTOU-resistant capability-detected archive browsing/extraction/compression, ISO/IMG disk-image detection and UDisks2 mount lifecycle management, bounded pure-Rust async thumbnails & previews, bounded background transfers, and cancellable async search.

## Architecture

- **`apps/dl-files/src/model.rs`** — `Location` (`Directory`, virtual `Archive`, `Recent`, `Starred`, `Trash`, `Network`), `DirEntryItem`, `FileMetadata`, `SecretString` (redacted `Debug`, volatile zero-on-`Drop`), `SortKey`/`SortOrder`/`GroupBy`/`ViewMode`, MIME classification, formatting helpers, `xdg_user_dir` (honoring `user-dirs.dirs`), and header image-dimension probing.
- **`apps/dl-files/src/safe_fs.rs`** — directory-relative, no-follow (`openat`/`mkdirat`/`unlinkat`/`fstatat` with `O_NOFOLLOW | O_CLOEXEC | O_CREAT | O_EXCL`) helpers defeating TOCTOU symlink races during extraction and `Replace` writes.
- **`apps/dl-files/src/prefs.rs`** — atomic key-value preferences (`$XDG_CONFIG_HOME/dl/dl-files.conf`): view mode, hidden files, sort/group, resizable sidebar width (`140`–`320px`), inspector visibility, starred items, and recent locations.
- **`apps/dl-files/src/fs_ops.rs`** — real directory listing, specific entry-name validation (empty, `.`, `..`, `/`, `\`, control chars, `> 255` bytes), create folder/file, rename (refusing overwrite), duplicate, canonicalized self-containment checks, symlink-safe `Replace` copy/move, freedesktop Trash (`.trashinfo` with URL-encoded `Path=`, traversal-safe Restore), cross-device Undo fallback, permanent deletion, bounded text preview (`2 KiB` inspector / `64 KiB` Quick Preview), and metadata/owner inspection.
- **`apps/dl-files/src/terminal.rs`** — safe **Open Terminal Here** delegating to `org.dl.terminal.desktop` via structured argv (`--cwd`, `<canonical_path>`). Validates readability and symlink targets; zero shell interpolation.
- **`apps/dl-files/src/archive.rs`** — runtime capability-detected archive engine (`BackendCapabilities`), virtual folder browsing without full extraction, bounded streaming preview, selective and full extraction, symlink-skipping streaming compression, encrypted ZIP delegation (`7z`/`unzip`), `0700` CLI staging + post-verification, and strict security limits.
- **`apps/dl-files/src/mounts.rs`** — magic-byte + extension disk-image detection (`ISO 9660`, `GPT`, `MBR`, `ext2/3/4`, `SquashFS`, raw images), `/proc/self/mountinfo` (incl. octal `\040` unescaping) + loop `backing_file` parsing, duplicate-mount prevention, safe unprivileged read-only loop mounting/unmounting via `udisksctl` (UDisks2/PolicyKit), PolicyKit agent error guidance, ownership-only tracking, active-browse unmount refusal, and shutdown cleanup (`cleanup_managed_mounts`).
- **`apps/dl-files/src/thumbs.rs`** — bounded async pure-Rust thumbnail decoder (`PNG`, `BMP`, `GIF`, `PPM P6` using only `std` + `flate2`) with optional safe CLI fallbacks (`djpeg`, `magick`, `rsvg-convert`, `ffmpeg`, `pdftoppm`), `pdfinfo`/`ffprobe` metadata probing, strict pre-allocation dimension/scratch caps, and LRU cache keyed by `(path, size_bytes, modified_epoch_s, max_dim)`.
- **`apps/dl-files/src/tasks.rs`** — bounded worker-pool `TransferManager` (`MAX_ACTIVE_JOBS = 2`, progress, cancel, retry, bounded history, immediate password clearing on finish) and debounced, cancellable, generation-tagged `SearchCoordinator` (max depth `4`, max `500` results).
- **`apps/dl-files/src/state.rs`** — `FilesState`, multi-tab `TabState` (history cap `64`), selection/archive selection, inspector, location-input state, dual-pane selection, dialogs, context menu, sidebar volume refresh.
- **`apps/dl-files/src/views.rs`** — `FilesSidebarComponent`, `FilesWorkspaceComponent` (virtualized Grid & List with live RGBA thumbnails, multi-select, DnD, keyboard nav, right-click & long-press), `FilesSecondaryPaneComponent` (interactive dual-pane split view), `FilesInspectorComponent` (live thumbnail + metadata), `FilesOverlayComponent` (context menus), `FilesModalBackdropComponent` (`is_modal_scope()` HLG scrim + centered `ModalSurface`), `FilesPreviewImageComponent`, and `FilesTransfersPanelComponent`. Every component implements `fn semantics()`.
- **`apps/dl-files/src/app.rs`** & **`apps/dl-files/src/main.rs`** — `FilesRuntimeApp` wiring `AppRuntime` (`80ms` tick), menu bar, toolbar, tabs, breadcrumbs / `Ctrl+L` Location `TextFieldComponent`, search, split pane, inspector, real interactive DLKit modal dialogs, `on_shutdown` mount cleanup, and `TransferManager`/`ThumbnailManager`/`SearchCoordinator` polling.

## Interactive Dialogs (Real DLKit Controls)

All dialogs mount inside a viewport-level `FilesModalBackdropComponent` + `ModalSurface` with genuine DLKit components (`TextFieldComponent`, `ButtonComponent`, `LabelComponent`, `FilesPreviewImageComponent`, `FilesTransfersPanelComponent`), visible focus, `Enter` submit, `Escape` / outside-click dismissal, and `A11yNode` semantics:

- **New Folder / New File / Rename:** focused editable `TextFieldComponent`, live `ValidationState::Error` feedback (empty, `.`, `..`, `/`, `\`, control chars, `> 255` bytes, existing conflict), keeps dialog open on error.
- **Archive Password:** focused `TextFieldComponent::password` (`masked: true`), `Show`/`Hide` visibility toggle, redacted `SecretString` zeroed on Drop and cleared immediately from widget and transfer history on close/completion. Never persisted or logged.
- **Compress Archive:** editable output name, format cycle button, capability-gated level `-`/`+` controls, solid toggle, and password input + visibility toggle (only shown when the selected backend supports password writing).
- **Extraction Conflict:** compares existing destination vs archive entry sizes with working **Keep Both**, **Replace**, **Skip**, and **Cancel** buttons.
- **Quick Preview / Properties / Confirm Permanent Delete / Confirm Unmount / Transfers / Error Notice:** live image/text/PDF/media preview, metadata/permissions/owner readout, explicit destructive confirmation, active-browse eject guard, transfer progress bars with Cancel/Retry.

## Archive Format Support Matrix (Capability-Detected)

Operations and settings are strictly gated at runtime by `BackendCapabilities::detect()`.

| Format | Browse (no full extract) | Preview text | Extract | Create | Compression Level | Password Read / Write | Solid | Backend |
|---|---|---|---|---|---|---|---|---|
| `ZIP` | Yes | Yes | Yes (incl. encrypted via `7z`/`unzip`) | Yes | `0`–`9` (Store/Deflate) | With `7z`/`unzip` / `7z` only | No | Pure Rust (`zip 2`) + optional `7z`/`unzip` |
| `TAR` | Yes | Yes | Yes | Yes | No | No / No | No | Pure Rust (`tar`) |
| `TAR.GZ` / `TGZ` | Yes | Yes | Yes | Yes | `0`–`9` | No / No | No | Pure Rust (`tar` + `flate2`) |
| `GZIP` (`.gz`) | Yes (single stream) | Yes | Yes | Yes (single file) | `0`–`9` | No / No | No | Pure Rust (`flate2`) |
| `TAR.BZ2` / `TBZ2` | `tar`+`bzip2` or `bsdtar` | `tar -xOf` (streamed) | Yes (staged) | Pure-Rust `tar` → `bzip2` | `1`–`9` | No / No | No | Symlink-safe streaming + host CLI |
| `TAR.XZ` / `TXZ` | `tar`+`xz` or `bsdtar` | `tar -xOf` (streamed) | Yes (staged) | Pure-Rust `tar` → `xz` | `1`–`9` | No / No | No | Symlink-safe streaming + host CLI |
| `TAR.ZST` / `TZST` | `tar`+`zstd` or `bsdtar` | `tar -xOf` (streamed) | Yes (staged) | Pure-Rust `tar` → `zstd` | `1`–`9` | No / No | No | Symlink-safe streaming + host CLI |
| `TAR.LZMA` / `TLZ` | `tar`+`lzma` or `bsdtar` | `tar -xOf` (streamed) | Yes (staged) | Pure-Rust `tar` → `lzma` | `1`–`9` | No / No | No | Symlink-safe streaming + host CLI |
| `BZIP2`/`XZ`/`ZSTD`/`LZMA` | Matching tool | `-dc` (bounded) | Matching tool | Single file (streamed) | `1`–`9` | No / No | No | Host CLI |
| `7z` | `7z`/`7zz`/`7za` or `bsdtar` | `7z` | `7z` or `bsdtar` (staged) | `7z` only | `0`–`9` (`7z`) | `7z` / `7z` | `7z` | Host CLI |
| `RAR` | `unrar`/`7z`/`bsdtar` | `unrar`/`7z` | `unrar`/`7z`/`bsdtar` (staged) | `rar` binary **only** | `rar` only | `unrar`/`7z` / `rar` only | `rar` only | Honest extract-only unless `rar` installed |
| `ISO` (archive fallback) | `7z`/`bsdtar`/`isoinfo` | `7z` | `7z`/`bsdtar` (staged) | No | No | No / No | No | Read-only fallback when `udisksctl` unavailable |

## Archive Security Model

- `is_safe_archive_entry` rejects `..`, absolute paths, backslashes, Windows drive prefixes (`C:`), control chars (`\r`, `\n`, etc.), and NUL bytes.
- Pure-Rust extractors (`ZIP`, `TAR`, `TAR.GZ`, `GZIP`) use `safe_fs::DirFd` (`openat`/`mkdirat`/`unlinkat` with `O_NOFOLLOW | O_CREAT | O_EXCL | O_CLOEXEC`) so neither parent symlinks nor existing leaf symlinks can be followed or overwritten through their target (defeats TOCTOU races).
- `extract_zip` re-checks compression ratio *after* reading actual bytes (defeats forged ZIP headers).
- CLI extractors (`tar`, `7z`, `unrar`, `unzip`) inspect listings first (`tar -tvf` rejecting `l`/`h`/`b`/`c`/`p`/`s`, `7z l -slt --` rejecting `Symbolic Link`/`Mode = l...`), pass `--` before archive paths, extract into a private `0700` staging directory with RAII cleanup, verify zero symlinks/hardlinks (`nlink > 1`)/special files/excessive depth, then commit regular files via `DirFd`.
- `compress_tar` and `compress_via_tar` use `follow_symlinks(false)` and skip symlinks/special files; `compress_single_cli` streams directly to a unique temp file (`pid + atomic seq`) with no full-file RAM buffering.
- Defaults (`ArchiveSecurityLimits`): max `10,000` entries, max `32` nesting depth, max `512 MiB` per file, max `2 GiB` total extracted bytes, max `100:1` compression ratio (checked above `1 MiB`), max `64 KiB` text preview.
- Extracted files are never executed automatically.

## Thumbnails & Quick Preview

- Pure-Rust decoders (zero new crates): **PNG** (8-bit Gray/GrayA/RGB/RGBA/PLTE, all 5 filters), **BMP** (24/32-bit `BI_RGB`), **GIF** (`GIF87a`/`GIF89a` first frame, LZW + interlace), **PPM P6**.
- Optional safe CLI decoders: `djpeg`, `magick`/`convert`, `rsvg-convert`, `ffmpeg` (JPEG/WebP/SVG/AVIF), `pdftoppm`/`pdfinfo` (PDF), `ffprobe` (audio/video metadata).
- Limits (`ThumbLimits`): max `16 MiB` file, max `8192×8192` header dimensions, max `32 MiB` decode scratch buffer (checked *before* allocating), LRU cache (`64` entries) invalidated immediately on `(size_bytes, modified_epoch_s)` change.

## Open Terminal Here

- Available via folder context menu, directory background context menu, sidebar folder entries, touch long-press menu (`500ms`), and toolbar/menu command `files.open_terminal`.
- `dl-terminal` accepts structured `--cwd <DIR>` / `--working-directory <DIR>` flags (handles spaces, Unicode, special shell characters, and leading `-` directory names with canonicalization and validation). Zero shell interpolation.

## Disk Image Mounting (`ISO` / `IMG`)

- Magic-byte signatures detected: `ISO 9660` (`CD001` at `0x8001`/`0x8801`/`0x9001`), `GPT` (`EFI PART` at `0x200`), `ext2/3/4` (`0xEF53` at `0x438`), `SquashFS` (`hsqs`/`sqsh`), `MBR` (`0x55AA` at `0x1FE`), and raw `.img`/`.raw`.
- Reads `/proc/self/mountinfo` (with octal escape decoding such as `\040` for spaces) and `/sys/block/loop*/loop/backing_file`.
- Uses unprivileged `udisksctl loop-setup -r -f <img_path>` and `udisksctl mount -o ro -b <loop_dev>` (UDisks2/PolicyKit). Never runs as root or constructs shell commands.
- Claims ownership **only** for mounts actually created by this `dl-files` session (`vol.managed_by_us == true`); `on_shutdown` attempts to release only idle owned mounts, refusing active or external volumes.
- Provides clear PolicyKit authentication-agent guidance on authorization failure, and read-only **Archive View** fallback for `.iso` when `udisksctl` is absent.

## Desktop Integration & Dependencies

- Desktop entry: [org.dl.files.desktop](../packaging/linux/applications/org.dl.files.desktop) (`Exec=dl-files %F`, `StartupWMClass=org.dl.files`, `15` MIME types) with `postinst`/`postrm` calling `update-desktop-database` in [build-deb.sh](../packaging/debian/build-deb.sh).
- Debian `Recommends`: `udisks2, policykit-1, 7zip | p7zip-full, bzip2, xz-utils, zstd`.
- Debian `Suggests`: `unrar-free, libarchive-tools, genisoimage, poppler-utils, ffmpeg`.
- Rust crates (all already in workspace `Cargo.lock`, zero new dependencies): `dl-kit` (`wayland`), `dl-platform-linux` (`services`), `flate2`, `tar`, `zip`, `libc`.

## Validation Status & Known Limitations

- **Implemented & covered by automated tests (`7/7` in `dl-files`, `13/13` in `dl-terminal`):** filesystem validation/symlink-safe `Replace`/Trash+tampered-info/undo/`SecretString`, Open Terminal Here, ZIP/TAR/TAR.GZ/GZIP + host `TAR.BZ2`/`TAR.XZ`/`TAR.ZST` round-trip/preview/selective extract/depth/Zip Slip/TOCTOU parent-symlink/leaf-symlink/TAR symlink & hardlink/corrupt/limits/cancel, mountinfo `\040`/ownership cleanup/active-browse guard, PNG/BMP/GIF bounded thumbnails & cache invalidation, transfer secret clearing & stale search cancellation, and interactive DLKit dialogs/Location bar/Split pane/Preview/ExtractConflict.
- **Pending live desktop / physical-device validation:** live Wayland visual/interaction session, cross-app drag-and-drop, real UDisks2/PolicyKit ISO/IMG loop mounting (`udisksctl` absent in Termux), live CLI interop for `7z`/`unrar`/`bsdtar`/`isoinfo`/`pdftoppm`/`ffprobe`/`djpeg`/`rsvg-convert`/`ffmpeg`/`magick` (absent in Termux), and touch/long-press ergonomics on hardware.
- **Known technical limits:**
  - CLI password backends (`7z`, `unrar`, `unzip`) accept passwords via `-p<pw>`/`-P <pw>` argv (visible to same-UID `/proc/<pid>/cmdline` during execution) because non-TTY stdin password input is unsupported across those tools.
  - Built-in PNG decoder handles non-interlaced 8-bit images; interlaced/16-bit PNGs and JPEG/WebP/SVG/AVIF require optional CLI decoders (`djpeg`, `magick`, `rsvg-convert`, `ffmpeg`).
  - `Network` sidebar entry honestly reports when no SMB/SFTP/NFS shares are mounted via system tools (no built-in GVFS/Samba client).

## Responsive Display & Fractional Scaling

Consumes `dl_kit::sdk::ResponsivePolicy` for portrait sidebar width clamping (`use_sidebar_drawer`) and dynamic `file_grid_cols` calculation, plus exact fractional `scale_120` rendering via `Painter`. See [DISPLAY_ARCHITECTURE.md](DISPLAY_ARCHITECTURE.md).

## DL Touch Integration Status

- **Implemented & Automated unit-tested / Integration-tested (`TestHarness`, `8/8`):** shared `GestureArbiter` + `ScrollMomentum` vertical drag-to-scroll with inertia, long-press `touch_selection_mode` + context menu without accidental opening, multi-select taps, intra-app folder & split-pane `DragDropSession` (`Move`, `Copy`, `Link`) with drop-target highlights and invalid-destination rejection, outgoing `text/uri-list` Wayland drag queue (`take_drag_start`), non-blocking background transfers, and `TouchCancel` / shutdown cleanup.
- **Live Wayland-tested:** Pending.
- **Physical-device-tested:** Pending.
