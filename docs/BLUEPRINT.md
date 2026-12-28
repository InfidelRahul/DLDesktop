# DLDesktop — Blueprint, Design & Subsystem Docs

See [ARCHITECTURE.md](ARCHITECTURE.md) for the full KEEP / REFACTOR / REPLACE / VERIFY inventory and crate dependency graph.

## Companion Documents

- **Platform Separation:** [ADR-0001](ADR/0001-platform-ownership-separation.md)
- **Original Design Language (Horizon Glass):** [ADR-0002](ADR/0002-clean-room-design-language.md) & [../legal/DESIGN_ORIGINALITY.md](../legal/DESIGN_ORIGINALITY.md)
- **Compositor & Presenter Contract:** [ADR-0003](ADR/0003-smithay-compositor-and-frame-presenter-trait.md)
- **Independent Toolkit (DLKit):** [ADR-0004](ADR/0004-dlkit-independent-toolkit.md) & `sdk/examples/dlkit-hello/`
- **IP & Provenance:** [../legal/IP_POLICY.md](../legal/IP_POLICY.md), [../legal/ASSET_PROVENANCE.md](../legal/ASSET_PROVENANCE.md), [../legal/THIRD_PARTY_LICENSES.md](../legal/THIRD_PARTY_LICENSES.md)

## Status Legend

- **Implemented & Tested:** `dl-core`, `dl-graphics`, `dl-kit`, `dl-ui`, `dl-ipc`, `dl-shell`, `dl-session`, `dl-platform-linux`, `dl-compositor` protocol/E2E, `dl-files`, `dl-terminal`, `dl-settings`, `dl-monitor`, `dl-about`, `scripts/compliance-check.sh`.
- **Migrated & Device-Tested (in `DroidLinux`):** `dl-platform-android` (`AndroidEglPresenter`, `AHardwareBuffer`, `EGL_ANDROID_native_fence_sync`, `ahb-bridge.sock`).
- **IMPLEMENTED — HARDWARE VALIDATION PENDING:** Native Linux DRM/KMS/GBM/libinput/XWayland bare-metal session, multi-monitor hotplug, and Fedora/Arch/openSUSE/Ubuntu native distro CI runs.
