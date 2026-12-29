# DLDesktop API Compatibility & Versioning Policy

**Status:** Pre-1.0 Active Development (`0.2.x`)  
**Workspace Version:** `0.2.0` (`MIT OR Apache-2.0`)

## Versioning Principles

DLDesktop does **not** make premature 1.0 API stability promises while the native UI framework, graphics stack, and service adapters continue to mature toward platform parity.

| Layer | Current Version | Stability Tier | Compatibility Expectation |
|---|---|---|---|
| `dl-core` | `0.2.0` | Evolving Core | Minor breaking changes allowed between `0.x` releases; coordinate with `dl-graphics`, `dl-shell`, and `DroidLinux` `main`. |
| `dl-graphics` | `0.2.0` | Evolving Core | `PresenterCaps`, `ExternalBufferDesc`, `SyncFence`, and `ZeroCopyPathClass` are versioned alongside `DroidLinux` host adapters. |
| `dl-ipc` | `0.2.0` (`DLIP v4`) | Versioned Wire Protocol | Breaking message changes must bump protocol version and retain decoder rejection tests. |
| `dl-kit` (imperative runtime & components) | `0.2.0` | Pre-1.0 Developer Preview | Public `Component`, `ComponentTree`, `UiNode`, `AppRuntime`, and `ServiceRegistry` contracts may evolve with documented migrations. |
| `dl-kit::declarative` | `0.2.0` | Pre-1.0 Developer Preview | Shares `ComponentTree` and `AppRuntime` with imperative `dl-kit`; no separate runtime compatibility matrix. |
| `dl-platform-linux` | `0.2.0` | Adapter Tier | Capability-based adapters return `ServiceError::Unsupported` honestly when host tools or daemons are absent. |
| `dl-compositor` / `dl-shell` | `0.2.0` | Internal Platform | Cross-repository integration with `DroidLinux` tracks `InfidelRahul/DLDesktop` `main` directly (no immutable commit pins). |

## Breaking Change Rules

1. **No panicking public APIs:** Public traits and constructors must never panic during normal usage (e.g. `impl View for UiNode` was removed rather than shipping a panicking stub).
2. **Honest capability degradation:** Optional host integrations (NetworkManager, BlueZ, UPower, PipeWire/PulseAudio, Wayland clipboard, printing, file dialogs, AT-SPI2) must expose capability flags and return `ServiceError::Unsupported` when unavailable.
3. **Cross-repository `main` compatibility:** Any change affecting `dl_shell::kit_view`, `dl_core`, or `dl_graphics` presenter contracts requires a matching update in `InfidelRahul/DroidLinux` `main` (which tracks `DLDesktop` `main` directly).
4. **Deprecation before removal (post-`0.3.0`):** Starting with `0.3.0`, widely used public `dl-kit` APIs will be deprecated for at least one minor cycle before removal.
5. **No premature ABI guarantees:** Rust crates are source-compatible only; stable C/dynamic plugin ABIs are deferred until post-`1.0`.
