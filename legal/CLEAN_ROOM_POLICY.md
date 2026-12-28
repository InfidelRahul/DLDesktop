# Clean-Room Development Policy

## Scope

Applies to all `DLDesktop` repositories, crates, shaders, assets, toolkits (`DLKit`), graphics engines (`DLGraphics`), and automated agent contributions.

## Rules

1. **Concept-Level Inspiration Only:** General interaction paradigms (floating windows, global top bar, application dock, translucent surfaces, overview grid) may be discussed at a functional level. Never inspect, decompile, disassemble, extract assets from, or copy proprietary desktop operating systems.
2. **Original Implementation:** All Rust source code, GLSL shaders, material formulas, icon glyphs, animations, layout engines, and IPC protocols must be authored independently or sourced from clearly licensed open-source dependencies.
3. **No Pixel-for-Pixel Clones:** Window controls, Settings layouts, sidebar proportions, color tokens, and iconography must belong to DLDesktop's own original **Horizon Glass** design language rather than duplicating another vendor's distinctive composition pixel-for-pixel.
4. **Provenance Verification:** Any contributor importing an external asset or snippet must record source URL, author, version, license, and SHA-256 checksum where practical inside `legal/ASSET_PROVENANCE.md`.
