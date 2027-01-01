# DLDesign Colour System v1.0

**Status:** Implemented & automated-tested in `crates/dl-design/src/colour_system.rs` (`PALETTE_VERSION = "1.0.0"`).  
**Relationship to HLG:** **DL Palette** owns colour identities, text/icon foreground assignments, semantic status colours, interactive emphasis, and selection/active-state identities. **Horizon Luminous Glass (HLG)** owns the desktop canvas, background treatment, window surfaces, glass materials, transparency, blur, borders, edge highlights, shadows, elevation, and component geometry. Neither layer replaces or mutates the other.

---

## 1. Official Frozen Eight-Colour Palette

| Name | Enum ID | Category | Hex | sRGB `(R, G, B)` | Mutability |
|---|---|---|---|---|---|
| **DL Red** | `DlColorId::Red` | `PrimaryImmutable` | `#E65A43` | `(230, 90, 67)` | **Immutable primary** |
| **DL Blue** | `DlColorId::Blue` | `PrimaryImmutable` | `#3978D0` | `(57, 120, 208)` | **Immutable primary** |
| **DL Green** | `DlColorId::Green` | `PrimaryImmutable` | `#39945C` | `(57, 148, 92)` | **Immutable primary** |
| **DL Yellow** | `DlColorId::Yellow` | `SupportingFrozen` | `#FBD530` | `(251, 213, 48)` | Frozen supporting |
| **DL Cyan** | `DlColorId::Cyan` | `SupportingFrozen` | `#00BDCE` | `(0, 189, 206)` | Frozen supporting |
| **DL Purple** | `DlColorId::Purple` | `SupportingFrozen` | `#8F6EDB` | `(143, 110, 219)` | Frozen supporting |
| **DL White** | `DlColorId::White` | `NeutralEndpoint` | `#FFFFFF` | `(255, 255, 255)` | Pure neutral endpoint |
| **DL Black** | `DlColorId::Black` | `NeutralEndpoint` | `#000000` | `(0, 0, 0)` | Pure neutral endpoint |

- No greys, beige, milky white, or combination-colour categories exist inside `DlPaletteV1`.
- HLG surface/glass neutrals (`NeutralPalette`, `HlgOpticalTokens`) remain strictly separate under HLG ownership.
- `DlColorId::parse(...)` rejects any unknown name or hex (e.g., `#808080` or `"DL Grey"` returns `None`).

---

## 2. Ownership Separation

| Layer | Owns | Must NOT Own |
|---|---|---|
| **DL Palette (`DlPaletteV1`, `DlColorId`, `StatusPalette`)** | Exact 8 hex identities, text/icon assignments, status hues, active/selection/focus identities | Glass blur, opacity, shadows, surface hierarchy, borders, geometry |
| **HLG (`HlgTheme`, `HlgOpticalTokens`, `NeutralPalette`, `dl-graphics`)** | Canvas, window surfaces, glass materials, blur, transparency, edge highlights, shadows, elevation, proportions | Redefining or renaming DL Palette identities |
| **DLKit & Applications** | Consuming resolved tokens via `dl_kit::sdk::theme::*` and `painter.theme()` | Arbitrary hardcoded palette/semantic RGB literals or duplicate palettes |

---

## 3. Semantic Assignments (Light & Dark Appearances)

The eight hex identities never change between appearance modes; only semantic assignments differ:

| Semantic Token | Light Mode | Dark Mode | Notes |
|---|---|---|---|
| `text.primary` | `DL Black` (`#000000`, `a = 255`) | `DL White` (`#FFFFFF`, `a = 255`) | Pure opaque primary copy |
| `text.secondary` | `DL Black` (`#000000`, `a = 255`) | `DL White` (`#FFFFFF`, `a = 255`) | Pure opaque — hierarchy via weight, size & spacing (no alpha grey) |
| `text.tertiary` | `DL Black` (`#000000`, `a = 255`) | `DL White` (`#FFFFFF`, `a = 255`) | Pure opaque — hierarchy via weight, size & spacing (no alpha grey) |
| `text.icon` | `DL Black` (`#000000`, `a = 255`) | `DL White` (`#FFFFFF`, `a = 255`) | Default opaque icon foreground |
| `accent.primary` | `accent_swatch(accent, mode)` | `accent_swatch(accent, mode)` | Mapped strictly to `DlPaletteV1` identities |
| `accent.foreground` | `adaptive_ink(accent.primary)` | `adaptive_ink(accent.primary)` | Strictly `DL Black` on all 6 chromatic fills |
| `accent.ink` | `DL Black` (`#000000`) | `DL White` (`#FFFFFF`) | Links/emphasis guaranteed AA/AAA on HLG glass |
| `status.success` / `on_success` | `DL Green` / `DL Black` | `DL Green` / `DL Black` | `5.56:1` AA normal text |
| `status.warning` / `on_warning` | `DL Yellow` / `DL Black` | `DL Yellow` / `DL Black` | `14.66:1` AAA normal text |
| `status.error` / `on_error` | `DL Red` / `DL Black` | `DL Red` / `DL Black` | `5.91:1` AA normal text |
| `status.info` / `on_info` | `DL Cyan` / `DL Black` | `DL Cyan` / `DL Black` | `9.17:1` AAA normal text |
| `interaction.focus_outer` | `DL Black` (`#000000`) | `DL Black` (`#000000`) | Two-colour outer ring |
| `interaction.focus_inner` | `DL White` (`#FFFFFF`) | `DL White` (`#FFFFFF`) | Two-colour inner ring |
| `interaction.disabled` | `DL Black @ alpha 108` | `DL White @ alpha 108` | Visually distinct; WCAG inactive exception |

---

## 4. WCAG 2.2 Accessibility Validation

Official WCAG 2.2 sRGB relative luminance (`0.04045` threshold) and contrast-ratio formula live in `crates/dl-design/src/system.rs` and `crates/dl-design/src/colour_system.rs`.

| Threshold (`ContrastTarget`) | Minimum Ratio | Usage |
|---|---:|---|
| `NormalText` | `4.5:1` | Body text, button labels, badges, links |
| `LargeText` | `3.0:1` | `>= 18pt` or bold `>= 14pt` headings |
| `UiComponent` | `3.0:1` | Meaningful icons, graphical objects, borders |

### Approved Normal-Text Pairings (`APPROVED_PAIRINGS`)

| Foreground | Background | Exact Ratio | Result |
|---|---|---:|---|
| `DL Black` | `DL White` | `21.00:1` | PASS (AA/AAA) |
| `DL White` | `DL Black` | `21.00:1` | PASS (AA/AAA) |
| `DL Black` | `DL Red (#E65A43)` | `5.91:1` | PASS (AA) |
| `DL Black` | `DL Blue (#3978D0)` | `4.77:1` | PASS (AA) |
| `DL Black` | `DL Green (#39945C)` | `5.56:1` | PASS (AA) |
| `DL Black` | `DL Yellow (#FBD530)` | `14.66:1` | PASS (AA/AAA) |
| `DL Black` | `DL Cyan (#00BDCE)` | `9.17:1` | PASS (AA/AAA) |
| `DL Black` | `DL Purple (#8F6EDB)` | `5.42:1` | PASS (AA) |

### Explicitly Rejected Pairings (Automated Test Failures if Approved)

- White text on **any** chromatic v1.0 fill fails normal-text AA:
  - White on Red `3.55:1` · White on Blue `4.40:1` · White on Green `3.77:1` · White on Yellow `1.43:1` · White on Cyan `2.29:1` · White on Purple `3.87:1`.
- Standalone **DL Yellow** (`1.43:1`) and **DL Cyan** (`2.29:1`) icons on White fail even `UiComponent` (`3.0:1`); pair them with a contrasting fill and `DL Black` icon foreground instead (`DlColorId::allowed_as_standalone_icon_on_white()`).

### Typography Colour Policy (Pure Black & White + Coloured Surfaces)

Typography uses strictly opaque **`DL White` (`#FFFFFF`, `a = 255`)** or **`DL Black` (`#000000`, `a = 255`)** — never alpha-reduced greys or arbitrary coloured text. Visual hierarchy comes from font weight, size, spacing, and composition.

Foregrounds are never chosen solely from the active Light/Dark appearance; `resolve_foreground`, `resolve_foreground_strict`, `resolve_foreground_over_range`, and `Painter::resolve_foreground` resolve ink against the **actual effective composited background** (`SurfaceStack`, up to 4 HLG translucent layers composited source-over onto the opaque backdrop):

| Surface Identity | Large Headings / Prominent Labels (`>= 24px` regular or `>= 18.67px` bold, `3.0:1`) | Normal Text / Labels / Small Controls (`4.5:1`) | Exact Ratios (White / Black) |
|---|---|---|---|
| `DL Red (#E65A43)` | **DL White** (preferred expressive) | **DL Black** | `3.55:1` / `5.91:1` |
| `DL Blue (#3978D0)` | **DL White** (preferred expressive) | **DL Black** | `4.40:1` / `4.77:1` |
| `DL Green (#39945C)` | **DL White** (preferred expressive) | **DL Black** | `3.77:1` / `5.56:1` |
| `DL Purple (#8F6EDB)` | **DL White** (preferred expressive) | **DL Black** | `3.87:1` / `5.42:1` |
| `DL Yellow (#FBD530)` | **DL Black** | **DL Black** | `1.43:1` / `14.66:1` |
| `DL Cyan (#00BDCE)` | **DL Black** | **DL Black** | `2.29:1` / `9.17:1` |
| `DL White (#FFFFFF)` | **DL Black** | **DL Black** | `1.00:1` / `21.00:1` |
| `DL Black (#000000)` | **DL White** | **DL White** | `21.00:1` / `1.00:1` |

- Inverted surfaces always override mode defaults (a dark surface inside Light Mode resolves `DL White`; a light surface inside Dark Mode resolves `DL Black`).
- Small `ProminentLabel` text (`< 18.67px` bold / `< 24px` regular) stays at the `NormalText` (`4.5:1`) threshold.
- If an uncomposited background (`a < 255`) or a dynamic backdrop range (e.g., clear glass over both pure black and pure white) fails contrast for **both** pure inks, `resolve_foreground_strict` / `resolve_foreground_over_range` return `Err(ForegroundContrastError)` with `SurfaceRemediation` (`UseOpaqueBacking`, `AdjustMaterialOpacity`, or `AddContrastingScrim`) instead of silently accepting an invalid pairing.
- All eight `InteractionState` variants (`Default`, `Hover`, `Pressed`, `Focused`, `Selected`, `Active`, `Disabled`, `ReadOnly`) preserve pure opaque ink and communicate state through borders, geometry, semantic indicator dots/icons, fill opacity, and focus rings rather than grey/faded text.

### Composited HLG Translucent Surface Ratios

Using Porter-Duff source-over `alpha_composite(fg, bg)` and `meets_wcag_22_composited(...)`:
- Dark HLG (`canvas`, `card`, `elevated`, `dock`): pure `DL White` (`15.11–18.22:1` across `text.{primary,secondary,tertiary,icon}`).
- Light HLG (`canvas`, `card`, `elevated`, `dock`): pure `DL Black` (`18.44–20.00:1` across `text.{primary,secondary,tertiary,icon}`).

Note: Live rendered backdrop contrast against photographic wallpapers and physical-device display calibration are **not yet claimed** as complete WCAG 2.2 conformance.

---

## 5. Two-Colour Focus Indicator & Non-Colour States

`crates/dl-kit/src/focus.rs::draw_focus_ring` draws a strictly hollow two-colour indicator outside the control bounds:
- **Outer ring:** `DL Black` (`#000000`, `interaction.focus_outer`)
- **Inner ring:** `DL White` (`#FFFFFF`, `interaction.focus_inner`)

Hover, pressed, selected, focused, active, and disabled states remain distinguished by geometry, borders, labels, icons, and alpha opacity rather than colour alone.

---

## 6. Hardcoded Colour Classification

1. **Palette identity (migrated):** `StatusPalette`, `accent_swatch`, `dl-kit/src/{icons,inputs,settings,icon_system,window_kit}.rs`, `dl-kit/src/components/{overlays,data}.rs`, `dl-compositor/src/chrome.rs` clock foreground.
2. **Semantic colour (migrated):** `SemanticColors::{text, status, accent, interaction}`, `adaptive_ink`, all 34 legacy `.on_color()` call sites across 13 `dl-kit` files (`widgets.rs`, `controls.rs`, `navigation.rs`, `media.rs`, `components/{controls,text,navigation,overlays,data,window_chrome,elements,forms}.rs`) migrated to `dl_design::adaptive_ink(...)`, `accent.foreground`, and `status.on_error`; status-circle/close-button ink in `components/hlg.rs`, `window_kit.rs`, `dl-shell/src/scene.rs`, and `apps/dl-edit/src/chrome.rs`; pure opaque typography cleanup in `components/{controls,text,hlg}.rs`, `text_interaction.rs`, and `dl-shell/src/scene.rs` (disabled Primary/Destructive text, Tertiary button ink, validation error/warning dots + pure text, QuickSettings/TopBar/Notification/Launcher pure Black/White, `LogOut` menu item pure text + bold).
3. **HLG material colour (preserved):** `NeutralPalette`, `HlgOpticalTokens`, `dl-graphics/src/materials.rs`, `dl-ui/src/canvas.rs` shadows/rims, `dl-kit` translucent control/scrim fills, `dl-shell/src/scene.rs` glass gradients.
4. **Decorative / app-specific colour (preserved):** `dl-terminal/src/{config,emulator,render}.rs` VT/ANSI 16-colour terminal palette, `IconTilePalette` app launcher tile artwork.
5. **Compatibility / third-party:** `dl-core/src/tokens.rs` kept strictly for sibling `DroidLinux` compatibility; third-party bundled font/icon assets unchanged.

---

## 7. Developer Usage & Revision Policy

- Import exclusively via `dl_kit::sdk::theme::{DlColorId, DlPaletteV1, ContrastTarget, meets_wcag_22_composited, ...}` or `painter.theme().resolved().colors` / `.palette`.
- Never use string-based colour lookups inside components (`SemanticColors::by_name` is strictly for inspectors, tests, and diagnostics; returns `None` on unknown names).
- Runtime appearance switches flow through `ThemeRuntime::update_system(...)` with zero restart and preserve frozen `DlPaletteV1::V1` identities.
- Any modification to the eight colours requires bumping `PALETTE_VERSION` (e.g., `1.1.0` or `2.0.0`), updating this document and ADR rationale, and passing all WCAG 2.2 automated tests.
