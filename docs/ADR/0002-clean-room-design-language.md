# ADR-0002: Clean-Room Horizon Glass Design Language

- **Status:** Accepted
- **Date:** 2026-12-28

## Context

Prototype comments and layouts referenced competitor desktop names and closely echoed specific window control colors and proportions (e.g. red/yellow/green circular dots, `715px`/`215px` Settings geometry). The mandatory IP & Clean-Room policy prohibits reproducing distinctive third-party interface compositions or shipping proprietary trademarks/assets.

## Decision

Adopt **Horizon Glass**, an original `DLDesktop` design language:

- Distinct capsule/pill window control buttons (`Minimize`, `Maximize`, `Close`) with crisp monochrome fills, subtle accent border on focus, and generous touch-friendly hit targets.
- Six named `DLGraphics` material classes: `Clear`, `Frosted`, `Elevated`, `Floating`, `Modal`, `Solid`.
- Balanced original Settings window proportions (`760px` landscape width, `200px` navigation rail) with hardware-only display mode selection + Retina scaling.
- Dock active indicators rendered as crisp translucent pill bars instead of circular dots.
- Exclusively open-source bundled typography and icons (`Inter 4.1`, `JetBrains Mono 2.304`, `Bootstrap Icons 1.13.2`), tracked in `legal/ASSET_PROVENANCE.md`.

## Consequences

- Zero trademark confusion and clear original identity across docs, code, shaders, and UI.
