# DLDesktop Intellectual Property Policy

**Status:** Mandatory for all contributors, maintainers, AI coding agents, and contractors.

## Core Requirements

1. **Project Licensing:** Original `DLDesktop` source code is dual-licensed under `MIT OR Apache-2.0`. All new source files should carry an SPDX identifier (`// SPDX-License-Identifier: MIT OR Apache-2.0`).
2. **Independence:** `DLDesktop`, `DLKit`, and `DLGraphics` are independently designed and implemented. No proprietary source code, private frameworks, extracted binaries, confidential documentation, or proprietary assets from Apple or any other third party may be copied, extracted, reverse-engineered, or redistributed.
3. **Dependencies & Assets:** Every external Rust crate, font, icon pack, wallpaper, sound, and shader must have documented provenance and a license compatible with `MIT OR Apache-2.0` distribution.
4. **Release Gate:** Before any public release, run `scripts/compliance-check.sh`, review `legal/THIRD_PARTY_LICENSES.md`, `legal/ASSET_PROVENANCE.md`, and generated SBOM output, and escalate any uncertain IP, patent, trademark, or trade-dress questions to qualified legal counsel.

This policy overrides visual-similarity requests or implementation shortcuts.
