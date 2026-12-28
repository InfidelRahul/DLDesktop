# DLDesktop Implementation Roadmap

Statuses reflect verified repository state (see [AUDIT.md](AUDIT.md)).

| Milestone | Scope | Status |
|---|---|---|
| M0 | Clean-room IP policy, `MIT OR Apache-2.0` licensing, ADRs 0001–0004, compliance scanner | `COMPLETE AND VERIFIED` |
| M1 | `dl-core` display model (`scale_120`, `DisplayPreset`, `PresetTransaction`, `GestureArbiter`) | `COMPLETE AND VERIFIED` |
| M2 | `dl-graphics` platform-neutral materials, render graph, damage tracker, metrics, `ZeroCopyPathClass`, GLSL | `COMPLETE AND VERIFIED` |
| M3 | `dl-compositor` Smithay 0.7 library + `PresenterBackend` + `AuxLoopSetup` + standalone `dl-compositor` binary | `COMPLETE AND VERIFIED` |
| M4 | Strict separation from `DroidLinux` (zero Android code/deps/scripts in `DLDesktop`) | `COMPLETE AND VERIFIED` |
| M5 | `dl-shell` Horizon Glass pill controls, responsive portrait & landscape layout | `COMPLETE AND VERIFIED` |
| M6 | `dl-kit` v0.2 layout (`row`/`col`/`grid`), theme, buttons/switch/slider/checkbox/radio/tabs/`TextField`/popover/dialog, `A11yNode` | `PARTIALLY IMPLEMENTED` (multi-line text area, clipboard/DnD remain) |
| M7 | First-party apps (`dl-files` search/rename/copy/cut/paste/Trash/preview, `dl-terminal` multi-tab/internal copy-paste, `dl-settings`, `dl-monitor` `VmRSS` sort, `dl-about`) | `PARTIALLY IMPLEMENTED` (archives & Wayland `wl_data_device` clipboard remain) |
| M8 | Original Horizon & Prism wallpapers + SHA-256 provenance ledger | `IMPLEMENTED, VALIDATION PENDING` (confirm generator terms pre-release) |
| M9 | Debian 13 (Trixie) ARM64 `glibc` `.deb` suite | `COMPLETE AND VERIFIED` |
| M10 | Native Linux DRM/KMS + GBM + `libinput`/`seatd` + XWayland backend | `MISSING` (probes only; hardware required) |
| M11 | `dl-kit` full widget catalog + IME (`zwp_text_input_v3`) + clipboard/DnD | `MISSING` |
| M12 | Secondary distro packaging CI (Ubuntu, Fedora, Arch, openSUSE, Flatpak) | `DOCUMENTATION ONLY` |
| M13 | Multi-monitor layout policies & bare-metal x86_64/ARM64 validation | `IMPLEMENTED, VALIDATION PENDING` |
| M14 | Public release legal sign-off (`cargo-deny` + generator provenance review) | `IMPLEMENTED, VALIDATION PENDING` |
