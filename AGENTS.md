# DLDesktop Agent Guidelines

## Workflow & Git
- Before starting non-trivial implementation work, create a detailed atomic task list grounded in the real source tree and execute against it in dependency order.
- Always create clean, atomic Conventional Commits (`feat`, `fix`, `refactor`, `chore`, `docs`) once a unit of work is complete and verified.
- Stage explicit paths only (never `git add -A`); never commit `target/`, `Cargo.lock`, or scratch outputs.
- Always push commits to the remote branch (`origin/main`) after committing verified work.

## Architecture & Clean-Room Boundaries
- Maintain the strict acyclic graph: `dl-core → dl-graphics → dl-design → dl-kit → dl-shell → dl-compositor / apps/*`. Keep `dl-core` and `dl-graphics` independent of `dl-design` and keep `DLDesktop` completely free of Android SDK/NDK/runtime dependencies.
- Preserve `dl-core::tokens` compatibility re-exports until sibling consumer `DroidLinux` migrates.
- Run `./scripts/check-architecture-boundaries.sh` and `./scripts/compliance-check.sh` before committing.
- Never hardcode `ColorRgba::rgb(` or direct `fill_rounded_rect_gradient`/`fill_rounded_rect_shadow` calls in shell or migrated app UI code (all palettes belong in `crates/dl-design/src/palette.rs`; intentional VT/ANSI color math stays scoped to `apps/dl-terminal/src/{config,emulator,render}.rs`).
- Use original DLDesktop / Horizon Glass terminology across `crates/`, `apps/`, `sdk/`, and `packaging/`.

## DLKit Layout & Visual Verification
- `StackComponent` sizes children from `.specs(...)` (`LengthSpec`), not child `UiNode::style`.
- `ScrollContainerComponent` overrides `Component::child_measure_constraints` (`max_h = 16_384`) so scrollable children retain natural touch heights; mount modal overlays (`DialogComponent`) in a viewport-level `z_stack`, never inside a scroll container.
- For UI, theme, or `Painter` changes, regenerate `cargo run --manifest-path sdk/examples/dl-gallery/Cargo.toml` and visually inspect the relevant `target/gallery-baselines/*.png` outputs.

## Termux Build Note
- Linking `dl-compositor` tests on `aarch64-linux-android` requires `RUSTFLAGS="-L native=/data/data/com.termux/files/home/dl-desktop/target/android-deps/lib"` (static `libxkbcommon.a`). Omit `RUSTFLAGS` for other crates to preserve cached artifacts.
