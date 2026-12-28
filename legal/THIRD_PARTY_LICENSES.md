# Third-Party Licenses Summary

Full crate dependency licensing is audited via `deny.toml` and exported to SBOM via `scripts/compliance-check.sh --sbom`.

## Primary Bundled Assets

- **Inter (`4.1+ds-1`)** — Copyright © 2016–2023 The Inter Project Authors. Licensed under SIL Open Font License 1.1 (OFL-1.1) and Apache-2.0. See `crates/dl-ui/assets/fonts/NOTICE.txt`.
- **JetBrains Mono (`2.304+ds-5`)** — Copyright © 2020 JetBrains s.r.o. Licensed under Apache-2.0. See `crates/dl-ui/assets/fonts/NOTICE.txt`.
- **Bootstrap Icons (`1.13.2`)** — Copyright © 2019–2024 The Bootstrap Authors. Licensed under MIT License. See `crates/dl-ui/assets/icons/BOOTSTRAP_ICONS_LICENSE.txt`.

## Core Rust Dependencies (Summary)

- `smithay` (`0.7`) — MIT
- `wayland-client`, `wayland-protocols`, `wayland-protocols-wlr`, `wayland-server` — MIT
- `libc` — MIT OR Apache-2.0
- `rustix` — Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT

Before any public release, regenerate the full dependency inventory and SBOM on a network-enabled CI runner using `cargo deny check licenses` and `scripts/compliance-check.sh --sbom`.
