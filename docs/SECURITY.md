# Security Model & Clean-Room Controls

## IPC & Socket Isolation

- Runtime sockets live under `$XDG_RUNTIME_DIR/dl` (fallback `/tmp/dl-<uid>`) created with mode `0700`.
- Both the Wayland listener (`wayland-0`) and `dl-launcher.sock` bind with mode `0600`.
- `dl-compositor::server::verify_peer_same_uid()` checks `SO_PEERCRED` (`getsockopt`) before inserting every Wayland client socket, rejecting cross-UID peers.
- `dl-ipc` (`DLIP` v4) enforces bounded length-prefixed framing to prevent unbounded allocation attacks from malformed peers.

## Filesystem & Archive Safety (`dl-files`)

- Directory-relative, no-follow primitives (`apps/dl-files/src/safe_fs.rs`: `openat`/`mkdirat`/`unlinkat`/`fstatat` with `O_NOFOLLOW | O_CLOEXEC | O_CREAT | O_EXCL`) defeat TOCTOU symlink races during archive extraction and `Replace` writes (existing leaf symlinks are unlinked rather than followed).
- Entry-name validation rejects empty names, `.`, `..`, `/`, `\`, NUL/control characters, and names exceeding 255 bytes; `restore_from_trash` rejects relative paths and `..` in `.trashinfo`.
- Destructive permanent deletion (`remove_dir_all` / `remove_file`) requires explicit modal confirmation; ordinary deletion moves items to freedesktop Trash (`.trashinfo`) with Restore support.
- Archive security enforces `max_entries` (`10,000`), `max_depth` (`32`), `max_entry_bytes` (`512 MiB`), `max_total_bytes` (`2 GiB`), `max_ratio` (`100:1`, re-verified post-read for ZIP), symlink/hardlink/device refusal, private `0700` staging + post-verification for CLI extractors, and zero automatic execution of extracted files.
- Temporary archive passwords use `SecretString` (redacted `Debug`, volatile zero-on-`Drop`), are cleared from the UI widget on dialog close, and are cleared from transfer history immediately on job completion.
- Thumbnail decoding validates file size (`16 MiB`), header dimensions (`8192×8192`), and decode scratch buffer (`32 MiB`) before allocating.
- **Open Terminal Here** delegates strictly via structured argv (`--cwd`, `<canonical_path>`) to `org.dl.terminal.desktop`; disk-image mounting uses unprivileged `udisksctl` read-only loop mounts (never runs the GUI as root or builds shell strings).

## Packaging Integrity

- `packaging/debian/build-deb.sh` inspects every ELF binary with `readelf -dW` and aborts if linked against Android Bionic `libc.so`.
- `scripts/compliance-check.sh --sbom` verifies:
  1. Presence of `LICENSE-MIT`, `LICENSE-APACHE`, `deny.toml`, and all `legal/*.md` policy documents.
  2. Zero Android host API leakage inside `DLDesktop`.
  3. Zero disallowed third-party brand terms in source/packaging.
  4. CycloneDX 1.5 JSON SBOM generated from `Cargo.lock`.

## Residual Risks

- CLI password archive tools (`7z`, `unrar`, `unzip`) receive passwords via argv flags (`-p`/`-P`), which can be visible in `/proc/<pid>/cmdline` to same-UID processes during execution.
- `panic = "abort"` in `[profile.release]` means an unexpected compositor panic terminates the process instead of recovering; host integrations should isolate or harden client-facing paths.
- Image-generator commercial licensing terms for `assets/wallpapers/*.jpg` must be confirmed prior to public distribution.
