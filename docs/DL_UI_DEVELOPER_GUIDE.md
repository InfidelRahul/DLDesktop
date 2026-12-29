# DL UI Developer Guide

## Choosing an Application Style

- **Declarative (`dl_kit::declarative`):** Best for forms, settings panels, dashboards, and reactive tools. Implement `View` over `State<T>` / `Binding<T>` and mount with `ViewHost`. See `sdk/examples/dl-declarative-counter/`.
- **Imperative (`dl_kit::runtime`):** Best for custom editors, terminals, multi-window tools, and fine-grained command/lifecycle control. Implement `Application`, register commands/menus in `on_startup`, and run via `dl_kit::run_application`. See `sdk/examples/dlkit-hello/` and `apps/dl-edit/`.
- **Hybrid:** Compose screens declaratively with `View` and embed specialized custom `Component` renderers via `HybridView`. See `sdk/examples/dl-hybrid-app/`.

## Running Examples & Tests

```bash
# Workspace unit & E2E tests (headless host)
cargo test --workspace --exclude dl-compositor

# Optional Linux services & Wayland host feature checks
cargo test -p dl-platform-linux --features services
cargo check -p dl-kit --features wayland

# Declarative & hybrid SDK examples
cargo run --offline --manifest-path sdk/examples/dl-declarative-counter/Cargo.toml
cargo run --offline --manifest-path sdk/examples/dl-hybrid-app/Cargo.toml

# Compliance & CycloneDX 1.5 SBOM
./scripts/compliance-check.sh --sbom
```

## Key Correctness Rules

- Always give dynamic sibling items inside `for_each` / `reconcile_children` unique stable `.key(...)` strings; duplicate keys fail atomically with `TreeError::DuplicateKey`.
- Do not assume `String::to_lowercase()` preserves UTF-8 byte length; use `PieceTableBuffer::find_all`.
- Keep all Android host/NDK/JNI code out of `DLDesktop` (`ADR-0001`).
