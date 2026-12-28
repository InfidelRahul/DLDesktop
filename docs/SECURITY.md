# Security Model & Clean-Room Controls

## IPC & Socket Isolation

- Runtime sockets live under `$XDG_RUNTIME_DIR/dl` (fallback `/tmp/dl-<uid>`) created with mode `0700`.
- Both the Wayland listener (`wayland-0`) and `dl-launcher.sock` bind with mode `0600`.
- `dl-compositor::server::verify_peer_same_uid()` checks `SO_PEERCRED` (`getsockopt`) before inserting every Wayland client socket, rejecting cross-UID peers.
- `dl-ipc` (`DLIP` v4) enforces bounded length-prefixed framing to prevent unbounded allocation attacks from malformed peers.

## Filesystem Safety (`dl-files`)

- Folder creation never overwrites existing entries (`New Folder`, `New Folder 2`, ...).
- Deletion requires a two-tap confirmation and uses `remove_file` / `remove_dir` only — it never calls `remove_dir_all` recursively, preventing accidental data loss.

## Packaging Integrity

- `packaging/debian/build-deb.sh` inspects every ELF binary with `readelf -dW` and aborts if linked against Android Bionic `libc.so`.
- `scripts/compliance-check.sh --sbom` verifies:
  1. Presence of `LICENSE-MIT`, `LICENSE-APACHE`, `deny.toml`, and all `legal/*.md` policy documents.
  2. Zero Android host API leakage inside `DLDesktop`.
  3. Zero disallowed third-party brand terms in source/packaging.
  4. CycloneDX 1.5 JSON SBOM generated from `Cargo.lock`.

## Residual Risks

- `panic = "abort"` in `[profile.release]` means an unexpected compositor panic terminates the process instead of recovering; host integrations should isolate or harden client-facing paths.
- Image-generator commercial licensing terms for `assets/wallpapers/*.jpg` must be confirmed prior to public distribution.
