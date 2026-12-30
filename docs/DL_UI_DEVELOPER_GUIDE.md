# DL UI Developer Guide

## Choosing an Application Style

- **Public SDK (`dl-kit` only, `dl_kit::sdk::*`):**
  - **Declarative (`dl_kit::sdk::declarative`):** Forms, settings panels, dashboards, reactive tools. Implement `View` over `State<T>` / `Binding<T>` and mount with `ViewHost`. Example: `sdk/examples/dl-declarative-counter/`.
  - **Imperative (`dl_kit::sdk::prelude::*`):** Multi-window apps, command palettes, editors, touch UIs, minimal shells. Implement `Application`, register commands/menus in `on_startup`, and run via `dl_kit::sdk::app::run_application`. Examples: `sdk/examples/dl-sdk-minimal/`, `dlkit-hello/`, `dlkit-commands/`, `dlkit-editor/`, `dlkit-form/`, `dlkit-multiwindow/`, `dlkit-touch/`.
- **Advanced Escape Hatches:**
  - **Hybrid (`dl-hybrid-app`):** Compose declaratively with `View` and embed a custom `Painter`-based `Component` via `HybridView`.
  - **Custom Component (`dlkit-custom`):** Direct `Component` implementation with custom measurement/painting/a11y over `dl-ui::FontFace`.
- **Internal Validation Tool:**
  - **Component Gallery (`dl-gallery`):** Internal tool depending on `dl-core`, `dl-design`, `dl-graphics`, `dl-kit`, and `dl-ui` for deterministic snapshots, structural invariants, and equivalence validation.

## Running Examples & Tests

```bash
# Workspace unit & E2E tests (headless host)
cargo test --workspace --exclude dl-compositor

# Structural, responsive, input, a11y & invalidation foundation tests
cargo test -p dl-kit --no-default-features --test structural_foundations

# Optional Linux services & Wayland host feature checks
cargo test -p dl-platform-linux --features services
cargo check -p dl-kit --features wayland

# Public SDK-only examples
cargo run --offline --manifest-path sdk/examples/dl-sdk-minimal/Cargo.toml
cargo run --offline --manifest-path sdk/examples/dl-declarative-counter/Cargo.toml
cargo run --offline --manifest-path sdk/examples/dlkit-commands/Cargo.toml
cargo run --offline --manifest-path sdk/examples/dlkit-form/Cargo.toml
cargo check --offline --manifest-path sdk/examples/dlkit-hello/Cargo.toml

# Advanced & internal examples
cargo check --offline --manifest-path sdk/examples/dl-hybrid-app/Cargo.toml
cargo check --offline --manifest-path sdk/examples/dlkit-custom/Cargo.toml
cargo run --offline --manifest-path sdk/examples/dl-gallery/Cargo.toml -- --no-write

# Architecture boundary checker & CycloneDX 1.5 SBOM
./scripts/test-architecture-boundaries.sh
./scripts/compliance-check.sh --sbom
```

## Key Correctness Rules

- Always give dynamic sibling items inside `for_each` / `reconcile_children` unique stable `.key(...)` strings; duplicate keys fail atomically with `TreeError::DuplicateKey`.
- Do not assume `String::to_lowercase()` preserves UTF-8 byte length; use `PieceTableBuffer::find_all`.
- Keep all Android host/NDK/JNI code out of `DLDesktop` (`ADR-0001`).
