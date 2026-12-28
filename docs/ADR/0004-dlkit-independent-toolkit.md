# ADR-0004: Independent DLKit Rust UI Toolkit on Public Wayland Protocols

- **Status:** Accepted
- **Date:** 2026-12-28

## Context

First-party apps (`dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`) duplicated button/card/slider/sidebar/scroll drawing directly over `dl-ui::Canvas`.

## Decision

Introduce `crates/dl-kit/` as an independent Rust application toolkit built strictly on `dl-core`, `dl-graphics`, and `dl-ui` (with optional `wayland` client integration):

- Must never depend on `dl-shell`, `dl-compositor`, or any proprietary protocol.
- Provides reusable layout primitives (`Stack`, `Row`, `Column`, `Grid`), widgets (`Button`, `IconButton`, `Switch`, `Slider`, `Card`, `ListRow`, `TextField`, `Badge`, `ScrollView`), touch-first sizing (`48px` recommended minimum), focus/accessibility nodes, and `WaylandApp` runner.
- Power `dl-about` and SDK examples directly with `dl-kit`, allowing incremental adoption across existing first-party apps without breaking working UX.

## Consequences

- Third-party Rust Wayland apps can build native `DLDesktop` applications without coupling to compositor or shell internals.
