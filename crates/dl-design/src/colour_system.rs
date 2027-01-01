// SPDX-License-Identifier: MIT OR Apache-2.0
//! **DLDesign Colour System v1.0** — the official, frozen eight-colour
//! identity foundation for DLDesktop and DLKit.
//!
//! Ownership contract:
//! - **DL Palette (`DlPaletteV1` / `DlColorId`)** owns the eight colour identities,
//!   text & icon colour assignments, brand/identity colours, semantic status
//!   colours, interactive emphasis, and selection/active-state identities.
//! - **HLG (Horizon Luminous Glass)** owns the desktop canvas, background
//!   treatment, window surfaces, glass materials, transparency, blur, borders,
//!   edge highlights, shadows, elevation, and component geometry.
//!
//! Any change to the three immutable primary colours or the five other frozen
//! palette entries requires an intentional, documented palette version revision.

use dl_core::ColorRgba;

use crate::system::{relative_luminance, wcag_contrast_ratio};

/// Current frozen palette specification version.
pub const PALETTE_VERSION: &str = "1.0.0";

/// Classification of the eight official DLDesign Colour System v1.0 identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DlColorCategory {
    /// Immutable primary brand/identity colours (`DL Red`, `DL Blue`, `DL Green`).
    PrimaryImmutable,
    /// Frozen supporting identity colours (`DL Yellow`, `DL Cyan`, `DL Purple`).
    SupportingFrozen,
    /// Pure neutral endpoints (`DL White`, `DL Black`). No greys, beige, or milky white.
    NeutralEndpoint,
}

/// Strongly typed identifier for the exact eight official DLDesign v1.0 colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DlColorId {
    Red,
    Blue,
    Green,
    Yellow,
    Cyan,
    Purple,
    White,
    Black,
}

impl DlColorId {
    /// Exact eight official palette identities (3 primary + 3 supporting + 2 neutral).
    pub const ALL: [Self; 8] = [
        Self::Red,
        Self::Blue,
        Self::Green,
        Self::Yellow,
        Self::Cyan,
        Self::Purple,
        Self::White,
        Self::Black,
    ];

    /// The three immutable primary colour identities.
    pub const PRIMARY: [Self; 3] = [Self::Red, Self::Blue, Self::Green];

    /// The three frozen supporting colour identities.
    pub const SUPPORTING: [Self; 3] = [Self::Yellow, Self::Cyan, Self::Purple];

    /// The two pure neutral endpoint identities.
    pub const NEUTRALS: [Self; 2] = [Self::White, Self::Black];

    /// Official canonical name (must never be renamed within v1.0).
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Red => "DL Red",
            Self::Blue => "DL Blue",
            Self::Green => "DL Green",
            Self::Yellow => "DL Yellow",
            Self::Cyan => "DL Cyan",
            Self::Purple => "DL Purple",
            Self::White => "DL White",
            Self::Black => "DL Black",
        }
    }

    /// Official hexadecimal string (`#RRGGBB`, uppercase).
    #[inline]
    pub const fn hex(self) -> &'static str {
        match self {
            Self::Red => "#E65A43",
            Self::Blue => "#3978D0",
            Self::Green => "#39945C",
            Self::Yellow => "#FBD530",
            Self::Cyan => "#00BDCE",
            Self::Purple => "#8F6EDB",
            Self::White => "#FFFFFF",
            Self::Black => "#000000",
        }
    }

    /// Category ownership rule for this colour identity.
    #[inline]
    pub const fn category(self) -> DlColorCategory {
        match self {
            Self::Red | Self::Blue | Self::Green => DlColorCategory::PrimaryImmutable,
            Self::Yellow | Self::Cyan | Self::Purple => DlColorCategory::SupportingFrozen,
            Self::White | Self::Black => DlColorCategory::NeutralEndpoint,
        }
    }

    /// Whether this identity is an immutable primary colour.
    #[inline]
    pub const fn is_immutable_primary(self) -> bool {
        matches!(self.category(), DlColorCategory::PrimaryImmutable)
    }

    /// Exact sRGB triple `(r, g, b)`.
    #[inline]
    pub const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Red => (0xE6, 0x5A, 0x43),
            Self::Blue => (0x39, 0x78, 0xD0),
            Self::Green => (0x39, 0x94, 0x5C),
            Self::Yellow => (0xFB, 0xD5, 0x30),
            Self::Cyan => (0x00, 0xBD, 0xCE),
            Self::Purple => (0x8F, 0x6E, 0xDB),
            Self::White => (0xFF, 0xFF, 0xFF),
            Self::Black => (0x00, 0x00, 0x00),
        }
    }

    /// Opaque [`ColorRgba`] value for this identity.
    #[inline]
    pub const fn color(self) -> ColorRgba {
        let (r, g, b) = self.rgb();
        ColorRgba::rgb(r, g, b)
    }

    /// Looks up a typed [`DlColorId`] strictly by canonical name or exact `#RRGGBB` hex.
    /// Returns `None` for any non-v1.0 name/hex (zero silent fallback).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "DL Red" | "#E65A43" | "#e65a43" => Some(Self::Red),
            "DL Blue" | "#3978D0" | "#3978d0" => Some(Self::Blue),
            "DL Green" | "#39945C" | "#39945c" => Some(Self::Green),
            "DL Yellow" | "#FBD530" | "#fbd530" => Some(Self::Yellow),
            "DL Cyan" | "#00BDCE" | "#00bdce" => Some(Self::Cyan),
            "DL Purple" | "#8F6EDB" | "#8f6edb" => Some(Self::Purple),
            "DL White" | "#FFFFFF" | "#ffffff" => Some(Self::White),
            "DL Black" | "#000000" => Some(Self::Black),
            _ => None,
        }
    }

    /// Whether `self` meets WCAG 2.2 UI component contrast (`>= 3.0:1`) as a
    /// standalone icon/graphic directly on a pure white (`#FFFFFF`) surface.
    /// Explicitly rejects `DL Yellow` (`1.43:1`) and `DL Cyan` (`2.29:1`).
    #[inline]
    pub fn allowed_as_standalone_icon_on_white(self) -> bool {
        meets_wcag_22(
            self.color(),
            DlPaletteV1::WHITE,
            ContrastTarget::UiComponent,
        )
    }
}

/// Official frozen DLDesign Colour System v1.0 runtime palette object.
/// Exposed independently on `ResolvedTheme` so HLG material tokens and DL
/// Palette colour identities never mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DlPaletteV1 {
    pub version: &'static str,
    pub red: ColorRgba,
    pub blue: ColorRgba,
    pub green: ColorRgba,
    pub yellow: ColorRgba,
    pub cyan: ColorRgba,
    pub purple: ColorRgba,
    pub white: ColorRgba,
    pub black: ColorRgba,
}

impl DlPaletteV1 {
    // Immutable primary colours.
    pub const RED: ColorRgba = DlColorId::Red.color();
    pub const BLUE: ColorRgba = DlColorId::Blue.color();
    pub const GREEN: ColorRgba = DlColorId::Green.color();
    // Frozen supporting colours.
    pub const YELLOW: ColorRgba = DlColorId::Yellow.color();
    pub const CYAN: ColorRgba = DlColorId::Cyan.color();
    pub const PURPLE: ColorRgba = DlColorId::Purple.color();
    // Neutral endpoints (no grey, beige, or milky white).
    pub const WHITE: ColorRgba = DlColorId::White.color();
    pub const BLACK: ColorRgba = DlColorId::Black.color();

    /// Frozen v1.0 runtime palette instance.
    pub const V1: Self = Self {
        version: PALETTE_VERSION,
        red: Self::RED,
        blue: Self::BLUE,
        green: Self::GREEN,
        yellow: Self::YELLOW,
        cyan: Self::CYAN,
        purple: Self::PURPLE,
        white: Self::WHITE,
        black: Self::BLACK,
    };

    #[inline]
    pub const fn get(&self, id: DlColorId) -> ColorRgba {
        match id {
            DlColorId::Red => self.red,
            DlColorId::Blue => self.blue,
            DlColorId::Green => self.green,
            DlColorId::Yellow => self.yellow,
            DlColorId::Cyan => self.cyan,
            DlColorId::Purple => self.purple,
            DlColorId::White => self.white,
            DlColorId::Black => self.black,
        }
    }
}

impl Default for DlPaletteV1 {
    fn default() -> Self {
        Self::V1
    }
}

/// Official WCAG 2.2 AA contrast ratio thresholds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContrastTarget {
    /// Normal body text (`>= 4.5:1`).
    NormalText,
    /// Large text (`>= 18pt` or bold `>= 14pt`, `>= 3.0:1`).
    LargeText,
    /// Meaningful UI components and graphical objects (`>= 3.0:1`).
    UiComponent,
}

impl ContrastTarget {
    #[inline]
    pub const fn min_ratio(self) -> f32 {
        match self {
            Self::NormalText => 4.5,
            Self::LargeText | Self::UiComponent => 3.0,
        }
    }
}

/// Source-over Porter-Duff alpha compositing of translucent `fg` onto opaque `bg`.
/// Required when validating contrast on translucent HLG glass surfaces.
#[inline]
pub fn alpha_composite(fg: ColorRgba, bg: ColorRgba) -> ColorRgba {
    let a = fg.a as f32 / 255.0;
    let inv = 1.0 - a;
    let ch = |f: u8, b: u8| -> u8 {
        ((f as f32 * a) + (b as f32 * inv))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    ColorRgba::rgb(ch(fg.r, bg.r), ch(fg.g, bg.g), ch(fg.b, bg.b))
}

/// Checks whether opaque `(fg, bg)` satisfies the given WCAG 2.2 threshold.
#[inline]
pub fn meets_wcag_22(fg: ColorRgba, bg: ColorRgba, target: ContrastTarget) -> bool {
    wcag_contrast_ratio(fg, bg) >= target.min_ratio()
}

/// Composites `fg` (if translucent) over `surface_bg` (already composited over `backdrop`)
/// and validates the resulting rendered contrast against `target`.
#[inline]
pub fn meets_wcag_22_composited(
    fg: ColorRgba,
    surface: ColorRgba,
    backdrop: ColorRgba,
    target: ContrastTarget,
) -> bool {
    let rendered_bg = alpha_composite(surface, backdrop);
    let rendered_fg = alpha_composite(fg, rendered_bg);
    wcag_contrast_ratio(rendered_fg, rendered_bg) >= target.min_ratio()
}

/// Official approved normal-text AA pairing record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApprovedPairing {
    pub foreground: DlColorId,
    pub background: DlColorId,
    pub target: ContrastTarget,
}

/// The eight official approved DLDesign Colour System v1.0 normal-text pairings.
pub const APPROVED_PAIRINGS: [ApprovedPairing; 8] = [
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::White,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::Red,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::Blue,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::Green,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::Yellow,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::Cyan,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::Black,
        background: DlColorId::Purple,
        target: ContrastTarget::NormalText,
    },
    ApprovedPairing {
        foreground: DlColorId::White,
        background: DlColorId::Black,
        target: ContrastTarget::NormalText,
    },
];

/// Validates every approved pairing against WCAG 2.2 AA and returns all failures.
pub fn validate_approved_pairings() -> Vec<(ApprovedPairing, f32)> {
    APPROVED_PAIRINGS
        .iter()
        .copied()
        .filter_map(|p| {
            let ratio = wcag_contrast_ratio(p.foreground.color(), p.background.color());
            (ratio < p.target.min_ratio()).then_some((p, ratio))
        })
        .collect()
}

/// High-contrast two-colour focus indicator contract: Black outer ring, White inner ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRingColours {
    pub outer: ColorRgba,
    pub inner: ColorRgba,
}

impl FocusRingColours {
    pub const V1: Self = Self {
        outer: DlPaletteV1::BLACK,
        inner: DlPaletteV1::WHITE,
    };
}

/// Computes exact WCAG 2.2 contrast ratio between two typed palette IDs.
#[inline]
pub fn pairing_contrast_ratio(fg: DlColorId, bg: DlColorId) -> f32 {
    let _ = relative_luminance(fg.color());
    wcag_contrast_ratio(fg.color(), bg.color())
}

/// Official WCAG 2.2 large-text thresholds in CSS/logical pixels (`18pt` = `24px`, `14pt` bold ≈ `18.67px`).
pub const WCAG_LARGE_TEXT_MIN_PX: f32 = 24.0;
pub const WCAG_LARGE_BOLD_MIN_PX: f32 = 18.67;

/// Returns `true` when `(font_size_px, bold)` qualifies as WCAG 2.2 large text (`3.0:1`).
#[inline]
pub fn is_wcag_large_text(font_size_px: f32, bold: bool) -> bool {
    font_size_px >= WCAG_LARGE_TEXT_MIN_PX || (bold && font_size_px >= WCAG_LARGE_BOLD_MIN_PX)
}

/// Semantic typography/graphic role consumed by the centralized foreground resolver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypographyRole {
    /// Expressive hero / display text (white preferred on Red/Blue/Green/Purple when large).
    Display,
    /// Large section/page heading (white preferred on Red/Blue/Green/Purple when large).
    HeadingLarge,
    /// Prominent coloured-surface label (white preferred only when WCAG large-text thresholds apply).
    ProminentLabel,
    /// Standard body copy (`4.5:1`).
    Body,
    /// Standard control/field label (`4.5:1`).
    Label,
    /// Small control caption/badge (`4.5:1`).
    SmallControl,
    /// Supporting caption/metadata (`4.5:1`).
    Caption,
    /// Interactive link (`4.5:1`).
    Link,
    /// Meaningful non-text icon or graphical indicator (`3.0:1`).
    IconGraphic,
}

impl TypographyRole {
    /// Whether this role expresses white typography priority on chromatic v1.0 surfaces
    /// (`DL Red`, `DL Blue`, `DL Green`, `DL Purple`) when contrast permits.
    #[inline]
    pub const fn prefers_white_on_chromatic(self) -> bool {
        matches!(
            self,
            Self::Display | Self::HeadingLarge | Self::ProminentLabel
        )
    }

    /// Derives the honest WCAG 2.2 contrast threshold from role, size, and weight.
    /// Small `ProminentLabel` text (`< 18.67px` bold / `< 24px` regular) stays `NormalText` (`4.5:1`).
    #[inline]
    pub fn contrast_target(self, font_size_px: f32, bold: bool) -> ContrastTarget {
        if matches!(self, Self::IconGraphic) {
            ContrastTarget::UiComponent
        } else if is_wcag_large_text(font_size_px, bold) {
            ContrastTarget::LargeText
        } else {
            ContrastTarget::NormalText
        }
    }
}

/// Component interaction state tracked during typography contrast resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InteractionState {
    Default,
    Hover,
    Pressed,
    Focused,
    Selected,
    Active,
    Disabled,
    ReadOnly,
}

impl InteractionState {
    /// Exhaustive list of all eight supported interaction states.
    pub const ALL: [Self; 8] = [
        Self::Default,
        Self::Hover,
        Self::Pressed,
        Self::Focused,
        Self::Selected,
        Self::Active,
        Self::Disabled,
        Self::ReadOnly,
    ];
}

/// Bounded zero-allocation stack of translucent HLG layers composited source-over
/// onto an opaque backdrop (transparent/frosted/smoked glass, overlaps, reflections).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceStack {
    pub backdrop: ColorRgba,
    layers: [Option<ColorRgba>; 4],
    count: usize,
}

impl SurfaceStack {
    #[inline]
    pub const fn new(backdrop: ColorRgba) -> Self {
        Self {
            backdrop,
            layers: [None; 4],
            count: 0,
        }
    }

    /// Pushes one translucent HLG material, tint, overlap, or reflection layer (max 4).
    #[inline]
    pub const fn with_layer(mut self, layer: ColorRgba) -> Self {
        if self.count < 4 {
            self.layers[self.count] = Some(layer);
            self.count += 1;
        }
        self
    }

    /// Sequentially composites all layers via Porter-Duff source-over to an opaque RGB colour.
    pub fn composite(self) -> ColorRgba {
        let mut bg = ColorRgba::rgb(self.backdrop.r, self.backdrop.g, self.backdrop.b);
        let mut i = 0;
        while i < self.count {
            if let Some(layer) = self.layers[i] {
                bg = alpha_composite(layer, bg);
            }
            i += 1;
        }
        bg
    }
}

/// Explicit remediation required when neither `DL Black` nor `DL White` satisfies contrast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SurfaceRemediation {
    AdjustMaterialOpacity {
        suggested_ink: DlColorId,
        min_required_ratio: f32,
        worst_ratio: f32,
    },
    AddContrastingScrim {
        suggested_ink: DlColorId,
        min_required_ratio: f32,
        worst_ratio: f32,
    },
    UseOpaqueBacking {
        suggested_ink: DlColorId,
    },
}

/// Input contract for the centralized, strongly typed typography foreground resolver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForegroundRequest {
    pub appearance: crate::ThemeMode,
    pub background: ColorRgba,
    pub role: TypographyRole,
    pub font_size_px: f32,
    pub bold: bool,
    pub state: InteractionState,
    pub target_override: Option<ContrastTarget>,
}

impl ForegroundRequest {
    #[inline]
    pub const fn new(
        appearance: crate::ThemeMode,
        background: ColorRgba,
        role: TypographyRole,
        font_size_px: f32,
        bold: bool,
        state: InteractionState,
    ) -> Self {
        Self {
            appearance,
            background,
            role,
            font_size_px,
            bold,
            state,
            target_override: None,
        }
    }

    #[inline]
    pub const fn with_target(mut self, target: ContrastTarget) -> Self {
        self.target_override = Some(target);
        self
    }
}

/// Resolved typography foreground guaranteed to be strictly opaque `DL White` or `DL Black`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedForeground {
    pub color: ColorRgba,
    pub ink: DlColorId,
    pub effective_bg: ColorRgba,
    pub contrast_ratio: f32,
    pub target: ContrastTarget,
    pub white_preferred: bool,
    pub meets_target: bool,
    pub remediation: Option<SurfaceRemediation>,
}

/// Explicit failure returned by [`resolve_foreground_strict`] and
/// [`resolve_foreground_over_range`] when neither pure ink satisfies the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForegroundContrastError {
    pub effective_bg: ColorRgba,
    pub target: ContrastTarget,
    pub black_ratio: f32,
    pub white_ratio: f32,
    pub remediation: SurfaceRemediation,
}

impl core::fmt::Display for ForegroundContrastError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "neither DL Black ({:.2}:1) nor DL White ({:.2}:1) satisfies {:.1}:1 over #{:02X}{:02X}{:02X} ({:?})",
            self.black_ratio,
            self.white_ratio,
            self.target.min_ratio(),
            self.effective_bg.r,
            self.effective_bg.g,
            self.effective_bg.b,
            self.remediation
        )
    }
}

impl std::error::Error for ForegroundContrastError {}

/// Central typography & icon foreground resolver enforcing DLDesign Colour System v1.0:
/// - Returns strictly opaque `DL White (#FFFFFF)` or `DL Black (#000000)` (`a = 255`).
/// - Resolves against `req.background` (actual effective composited colour), never appearance alone.
/// - Prefers `DL White` on `DL Red`/`DL Blue`/`DL Green`/`DL Purple` for WCAG-large headings,
///   prominent labels, and icons when `white_ratio >= target.min_ratio()`.
/// - Always selects `DL Black` on `DL Yellow`, `DL Cyan`, and `DL White` (`white_ratio < 3.0`).
/// - Flags `meets_target = false` with [`SurfaceRemediation`] if neither pure ink passes.
pub fn resolve_foreground(req: ForegroundRequest) -> ResolvedForeground {
    let target = req
        .target_override
        .unwrap_or_else(|| req.role.contrast_target(req.font_size_px, req.bold));
    let min_r = target.min_ratio();
    let effective_bg = ColorRgba::rgb(req.background.r, req.background.g, req.background.b);
    let white_ratio = wcag_contrast_ratio(DlPaletteV1::WHITE, effective_bg);
    let black_ratio = wcag_contrast_ratio(DlPaletteV1::BLACK, effective_bg);
    let white_preferred = req.role.prefers_white_on_chromatic()
        || matches!(req.role, TypographyRole::IconGraphic)
        || is_wcag_large_text(req.font_size_px, req.bold);
    let white_ok = white_ratio >= min_r;
    let black_ok = black_ratio >= min_r;

    let (ink, contrast_ratio, meets_target, remediation) = if req.background.a < 255 {
        let suggested_ink = if white_ratio >= black_ratio {
            DlColorId::White
        } else {
            DlColorId::Black
        };
        let ratio = white_ratio.max(black_ratio);
        (
            suggested_ink,
            ratio,
            false,
            Some(SurfaceRemediation::UseOpaqueBacking { suggested_ink }),
        )
    } else if white_ok
        && (white_preferred
            || req.appearance == crate::ThemeMode::Dark
            || white_ratio >= black_ratio)
    {
        (DlColorId::White, white_ratio, true, None)
    } else if black_ok {
        (DlColorId::Black, black_ratio, true, None)
    } else if white_ratio >= black_ratio {
        (
            DlColorId::White,
            white_ratio,
            false,
            Some(SurfaceRemediation::AdjustMaterialOpacity {
                suggested_ink: DlColorId::White,
                min_required_ratio: min_r,
                worst_ratio: white_ratio,
            }),
        )
    } else {
        (
            DlColorId::Black,
            black_ratio,
            false,
            Some(SurfaceRemediation::AdjustMaterialOpacity {
                suggested_ink: DlColorId::Black,
                min_required_ratio: min_r,
                worst_ratio: black_ratio,
            }),
        )
    };

    ResolvedForeground {
        color: ink.color(),
        ink,
        effective_bg,
        contrast_ratio,
        target,
        white_preferred,
        meets_target,
        remediation,
    }
}

/// Strict variant that refuses to silently accept an uncomposited or failing contrast pairing.
pub fn resolve_foreground_strict(
    req: ForegroundRequest,
) -> Result<ResolvedForeground, ForegroundContrastError> {
    let resolved = resolve_foreground(req);
    if resolved.meets_target {
        Ok(resolved)
    } else {
        let effective_bg = resolved.effective_bg;
        let remediation = resolved
            .remediation
            .unwrap_or(SurfaceRemediation::UseOpaqueBacking {
                suggested_ink: resolved.ink,
            });
        Err(ForegroundContrastError {
            effective_bg,
            target: resolved.target,
            black_ratio: wcag_contrast_ratio(DlPaletteV1::BLACK, effective_bg),
            white_ratio: wcag_contrast_ratio(DlPaletteV1::WHITE, effective_bg),
            remediation,
        })
    }
}

/// Validates a translucent `surface` across every candidate `backdrop` (e.g., bright/dark
/// regions of a wallpaper or reflection sweep), choosing pure `DL White` or `DL Black` only
/// when it meets `target` over **all** backdrops; otherwise returns [`ForegroundContrastError`].
pub fn resolve_foreground_over_range(
    backdrops: &[ColorRgba],
    surface: ColorRgba,
    req: ForegroundRequest,
) -> Result<ResolvedForeground, ForegroundContrastError> {
    let target = req
        .target_override
        .unwrap_or_else(|| req.role.contrast_target(req.font_size_px, req.bold));
    let min_r = target.min_ratio();
    if backdrops.is_empty() {
        return Err(ForegroundContrastError {
            effective_bg: ColorRgba::rgb(surface.r, surface.g, surface.b),
            target,
            black_ratio: 0.0,
            white_ratio: 0.0,
            remediation: SurfaceRemediation::UseOpaqueBacking {
                suggested_ink: DlColorId::Black,
            },
        });
    }
    let mut worst_white = f32::INFINITY;
    let mut worst_black = f32::INFINITY;
    let mut worst_bg = ColorRgba::rgb(surface.r, surface.g, surface.b);
    let mut lowest_best = f32::INFINITY;
    for &bd in backdrops {
        let comp = alpha_composite(surface, ColorRgba::rgb(bd.r, bd.g, bd.b));
        let wr = wcag_contrast_ratio(DlPaletteV1::WHITE, comp);
        let br = wcag_contrast_ratio(DlPaletteV1::BLACK, comp);
        worst_white = worst_white.min(wr);
        worst_black = worst_black.min(br);
        let best = wr.max(br);
        if best < lowest_best {
            lowest_best = best;
            worst_bg = comp;
        }
    }
    let white_preferred = req.role.prefers_white_on_chromatic()
        || matches!(req.role, TypographyRole::IconGraphic)
        || is_wcag_large_text(req.font_size_px, req.bold);
    if worst_white >= min_r
        && (white_preferred
            || req.appearance == crate::ThemeMode::Dark
            || worst_white >= worst_black)
    {
        Ok(ResolvedForeground {
            color: DlPaletteV1::WHITE,
            ink: DlColorId::White,
            effective_bg: worst_bg,
            contrast_ratio: worst_white,
            target,
            white_preferred,
            meets_target: true,
            remediation: None,
        })
    } else if worst_black >= min_r {
        Ok(ResolvedForeground {
            color: DlPaletteV1::BLACK,
            ink: DlColorId::Black,
            effective_bg: worst_bg,
            contrast_ratio: worst_black,
            target,
            white_preferred,
            meets_target: true,
            remediation: None,
        })
    } else {
        let (suggested_ink, worst_ratio) = if worst_white >= worst_black {
            (DlColorId::White, worst_white)
        } else {
            (DlColorId::Black, worst_black)
        };
        Err(ForegroundContrastError {
            effective_bg: worst_bg,
            target,
            black_ratio: worst_black,
            white_ratio: worst_white,
            remediation: SurfaceRemediation::AddContrastingScrim {
                suggested_ink,
                min_required_ratio: min_r,
                worst_ratio,
            },
        })
    }
}

/// Convenience entry point bound directly to an immutable [`crate::ResolvedTheme`] snapshot.
#[inline]
pub fn resolve_foreground_for_theme(
    theme: &crate::ResolvedTheme,
    effective_bg: ColorRgba,
    role: TypographyRole,
    font_size_px: f32,
    bold: bool,
    state: InteractionState,
) -> ResolvedForeground {
    resolve_foreground(ForegroundRequest::new(
        theme.mode,
        effective_bg,
        role,
        font_size_px,
        bold,
        state,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{DesignSystem, ThemeResolver};
    use crate::{AppearancePreference, ThemeMode, ThemeRuntime};

    #[test]
    fn palette_v1_exact_hex_rgb_count_and_immutability() {
        assert_eq!(PALETTE_VERSION, "1.0.0");
        assert_eq!(DlColorId::ALL.len(), 8);
        assert_eq!(DlColorId::PRIMARY.len(), 3);
        assert_eq!(DlColorId::SUPPORTING.len(), 3);
        assert_eq!(DlColorId::NEUTRALS.len(), 2);

        let expected = [
            (
                DlColorId::Red,
                "DL Red",
                "#E65A43",
                (0xE6, 0x5A, 0x43),
                DlColorCategory::PrimaryImmutable,
            ),
            (
                DlColorId::Blue,
                "DL Blue",
                "#3978D0",
                (0x39, 0x78, 0xD0),
                DlColorCategory::PrimaryImmutable,
            ),
            (
                DlColorId::Green,
                "DL Green",
                "#39945C",
                (0x39, 0x94, 0x5C),
                DlColorCategory::PrimaryImmutable,
            ),
            (
                DlColorId::Yellow,
                "DL Yellow",
                "#FBD530",
                (0xFB, 0xD5, 0x30),
                DlColorCategory::SupportingFrozen,
            ),
            (
                DlColorId::Cyan,
                "DL Cyan",
                "#00BDCE",
                (0x00, 0xBD, 0xCE),
                DlColorCategory::SupportingFrozen,
            ),
            (
                DlColorId::Purple,
                "DL Purple",
                "#8F6EDB",
                (0x8F, 0x6E, 0xDB),
                DlColorCategory::SupportingFrozen,
            ),
            (
                DlColorId::White,
                "DL White",
                "#FFFFFF",
                (0xFF, 0xFF, 0xFF),
                DlColorCategory::NeutralEndpoint,
            ),
            (
                DlColorId::Black,
                "DL Black",
                "#000000",
                (0x00, 0x00, 0x00),
                DlColorCategory::NeutralEndpoint,
            ),
        ];
        for (id, name, hex, rgb, cat) in expected {
            assert_eq!(id.name(), name);
            assert_eq!(id.hex(), hex);
            assert_eq!(id.rgb(), rgb);
            assert_eq!(id.category(), cat);
            assert_eq!(DlColorId::parse(name), Some(id));
            assert_eq!(DlColorId::parse(hex), Some(id));
            assert_eq!(DlPaletteV1::V1.get(id), id.color());
        }
        assert!(DlColorId::Red.is_immutable_primary());
        assert!(DlColorId::Blue.is_immutable_primary());
        assert!(DlColorId::Green.is_immutable_primary());
        assert!(!DlColorId::Yellow.is_immutable_primary());
        assert!(!DlColorId::White.is_immutable_primary());
        assert_eq!(
            DlColorId::parse("#808080"),
            None,
            "no greys allowed in v1.0"
        );
        assert_eq!(DlColorId::parse("DL Grey"), None);
    }

    #[test]
    fn wcag_22_approved_pairings_pass_and_invalid_pairings_fail() {
        let failures = validate_approved_pairings();
        assert!(
            failures.is_empty(),
            "approved pairings failed: {failures:?}"
        );

        // Exact expected contrast floor checks.
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::White) >= 20.99);
        assert!(pairing_contrast_ratio(DlColorId::White, DlColorId::Black) >= 20.99);
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::Red) > 5.8);
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::Blue) > 4.7);
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::Green) > 5.5);
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::Yellow) > 14.5);
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::Cyan) > 9.0);
        assert!(pairing_contrast_ratio(DlColorId::Black, DlColorId::Purple) > 5.3);

        // White text on EVERY chromatic v1.0 fill MUST fail normal-text AA (4.5:1).
        for ch in [
            DlColorId::Red,
            DlColorId::Blue,
            DlColorId::Green,
            DlColorId::Yellow,
            DlColorId::Cyan,
            DlColorId::Purple,
        ] {
            assert!(
                !meets_wcag_22(
                    DlColorId::White.color(),
                    ch.color(),
                    ContrastTarget::NormalText
                ),
                "white on {} ({}) must not be approved for normal text",
                ch.name(),
                ch.hex()
            );
        }

        // Yellow and Cyan MUST NOT be allowed as standalone icons on white.
        assert!(!DlColorId::Yellow.allowed_as_standalone_icon_on_white());
        assert!(!DlColorId::Cyan.allowed_as_standalone_icon_on_white());
        assert!(DlColorId::Black.allowed_as_standalone_icon_on_white());

        // Official WCAG 2.2 luminance threshold (0.04045) sanity check.
        assert_eq!(relative_luminance(DlPaletteV1::BLACK), 0.0);
        assert!((relative_luminance(DlPaletteV1::WHITE) - 1.0).abs() < 1e-5);
        assert!((wcag_contrast_ratio(DlPaletteV1::BLACK, DlPaletteV1::WHITE) - 21.0).abs() < 1e-3);
    }

    #[test]
    fn composited_hlg_surface_contrast_and_runtime_resolution() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let sys = DesignSystem {
                appearance: match mode {
                    ThemeMode::Light => AppearancePreference::Light,
                    ThemeMode::Dark => AppearancePreference::Dark,
                },
                ..DesignSystem::default()
            };
            let resolved = ThemeResolver::resolve(sys);
            assert_eq!(resolved.palette, DlPaletteV1::V1);
            assert_eq!(resolved.colors.interaction.focus_outer, DlPaletteV1::BLACK);
            assert_eq!(resolved.colors.interaction.focus_inner, DlPaletteV1::WHITE);
            assert_eq!(resolved.colors.status.on_success, DlPaletteV1::BLACK);
            assert_eq!(resolved.colors.status.on_warning, DlPaletteV1::BLACK);
            assert_eq!(resolved.colors.status.on_error, DlPaletteV1::BLACK);
            assert_eq!(resolved.colors.status.on_info, DlPaletteV1::BLACK);
            assert_eq!(resolved.colors.by_name("nonexistent.token"), None);
            assert_eq!(
                resolved.colors.by_name("palette.red"),
                Some(DlPaletteV1::RED)
            );
            assert_eq!(
                resolved.colors.by_name("interaction.focus_outer"),
                Some(DlPaletteV1::BLACK)
            );
            assert_eq!(
                resolved.colors.by_name("interaction.focus_inner"),
                Some(DlPaletteV1::WHITE)
            );

            // Validate text & icon contrast after compositing translucent HLG surfaces over canvas.
            let backdrop = resolved.colors.surface.canvas;
            for surf in [
                resolved.colors.surface.canvas,
                resolved.colors.surface.card,
                resolved.colors.surface.elevated,
                resolved.colors.surface.dock,
            ] {
                assert!(
                    meets_wcag_22_composited(
                        resolved.colors.text.primary,
                        surf,
                        backdrop,
                        ContrastTarget::NormalText
                    ),
                    "mode={mode:?}: text.primary failed AA over composited HLG surface"
                );
                assert!(
                    meets_wcag_22_composited(
                        resolved.colors.text.secondary,
                        surf,
                        backdrop,
                        ContrastTarget::NormalText
                    ),
                    "mode={mode:?}: text.secondary failed AA over composited HLG surface"
                );
                assert!(
                    meets_wcag_22_composited(
                        resolved.colors.text.icon,
                        surf,
                        backdrop,
                        ContrastTarget::UiComponent
                    ),
                    "mode={mode:?}: text.icon failed 3:1 over composited HLG surface"
                );
                assert!(
                    meets_wcag_22_composited(
                        resolved.colors.accent.ink,
                        surf,
                        backdrop,
                        ContrastTarget::NormalText
                    ),
                    "mode={mode:?}: accent.ink failed AA over composited HLG surface"
                );
            }
            // Disabled state must remain visually distinguishable from primary text.
            assert_ne!(
                resolved.colors.interaction.disabled,
                resolved.colors.text.primary
            );
        }

        // Live runtime switching updates semantic tokens while keeping palette identities frozen.
        let mut rt = ThemeRuntime::new(DesignSystem::default());
        let mut sys = rt.system();
        sys.appearance = AppearancePreference::Light;
        rt.update_system(sys);
        assert_eq!(rt.resolved().palette, DlPaletteV1::V1);
        assert_eq!(rt.resolved().colors.text.primary, DlPaletteV1::BLACK);
        assert_eq!(rt.resolved().colors.text.secondary, DlPaletteV1::BLACK);
        assert_eq!(rt.resolved().colors.text.tertiary, DlPaletteV1::BLACK);
        assert_eq!(rt.resolved().colors.text.icon, DlPaletteV1::BLACK);
        sys.appearance = AppearancePreference::Dark;
        rt.update_system(sys);
        assert_eq!(rt.resolved().palette, DlPaletteV1::V1);
        assert_eq!(rt.resolved().colors.text.primary, DlPaletteV1::WHITE);
        assert_eq!(rt.resolved().colors.text.secondary, DlPaletteV1::WHITE);
        assert_eq!(rt.resolved().colors.text.tertiary, DlPaletteV1::WHITE);
        assert_eq!(rt.resolved().colors.text.icon, DlPaletteV1::WHITE);
    }

    #[test]
    fn typography_policy_pure_ink_large_vs_normal_surface_stack_and_states() {
        // 1. All TextColors must be strictly opaque pure DL Black or DL White (zero alpha grey).
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for hc in [false, true] {
                let sys = DesignSystem {
                    appearance: match mode {
                        ThemeMode::Light => AppearancePreference::Light,
                        ThemeMode::Dark => AppearancePreference::Dark,
                    },
                    high_contrast: hc,
                    ..DesignSystem::default()
                };
                let resolved = ThemeResolver::resolve(sys);
                let expected = match mode {
                    ThemeMode::Light => DlPaletteV1::BLACK,
                    ThemeMode::Dark => DlPaletteV1::WHITE,
                };
                assert_eq!(resolved.colors.text.primary, expected);
                assert_eq!(resolved.colors.text.secondary, expected);
                assert_eq!(resolved.colors.text.tertiary, expected);
                assert_eq!(resolved.colors.text.icon, expected);
                assert_eq!(resolved.colors.text.secondary.a, 255);
                assert_eq!(resolved.colors.text.tertiary.a, 255);
            }
        }

        // 2. Inverted surfaces override Light/Dark default appearance.
        for state in InteractionState::ALL {
            let dark_in_light = resolve_foreground(ForegroundRequest::new(
                ThemeMode::Light,
                DlPaletteV1::BLACK,
                TypographyRole::Body,
                14.0,
                false,
                state,
            ));
            assert_eq!(dark_in_light.ink, DlColorId::White);
            assert_eq!(dark_in_light.color.a, 255);
            assert!(dark_in_light.meets_target);

            let light_in_dark = resolve_foreground(ForegroundRequest::new(
                ThemeMode::Dark,
                DlPaletteV1::WHITE,
                TypographyRole::Body,
                14.0,
                false,
                state,
            ));
            assert_eq!(light_in_dark.ink, DlColorId::Black);
            assert_eq!(light_in_dark.color.a, 255);
            assert!(light_in_dark.meets_target);
        }

        // 3. Coloured surfaces: Red/Blue/Green/Purple prefer White for WCAG-large headings
        //    and switch to Black for normal-sized text.
        assert!(is_wcag_large_text(24.0, false));
        assert!(is_wcag_large_text(18.67, true));
        assert!(!is_wcag_large_text(18.67, false));
        assert!(!is_wcag_large_text(14.0, true));

        for bg in [
            DlColorId::Red,
            DlColorId::Blue,
            DlColorId::Green,
            DlColorId::Purple,
        ] {
            let large_heading = resolve_foreground_strict(ForegroundRequest::new(
                ThemeMode::Light,
                bg.color(),
                TypographyRole::HeadingLarge,
                24.0,
                false,
                InteractionState::Default,
            ))
            .expect("large heading on chromatic fill must meet 3.0:1");
            assert_eq!(
                large_heading.ink,
                DlColorId::White,
                "White should be preferred for large heading on {}",
                bg.name()
            );
            assert!(large_heading.contrast_ratio >= 3.0);

            let bold_prominent = resolve_foreground_strict(ForegroundRequest::new(
                ThemeMode::Dark,
                bg.color(),
                TypographyRole::ProminentLabel,
                19.0,
                true,
                InteractionState::Active,
            ))
            .expect("bold 19px prominent label must meet 3.0:1");
            assert_eq!(bold_prominent.ink, DlColorId::White);

            // Small ProminentLabel MUST still obey NormalText AA (4.5:1) -> DL Black!
            let small_prominent = resolve_foreground_strict(ForegroundRequest::new(
                ThemeMode::Dark,
                bg.color(),
                TypographyRole::ProminentLabel,
                13.0,
                false,
                InteractionState::Default,
            ))
            .expect("small label must meet 4.5:1");
            assert_eq!(
                small_prominent.ink,
                DlColorId::Black,
                "small text on {} must switch to Black for 4.5:1 AA",
                bg.name()
            );
            assert!(small_prominent.contrast_ratio >= 4.5);
        }

        // 4. Yellow and Cyan MUST always select DL Black (even for giant Display text).
        for bg in [DlColorId::Yellow, DlColorId::Cyan, DlColorId::White] {
            for role in [
                TypographyRole::Display,
                TypographyRole::HeadingLarge,
                TypographyRole::Body,
                TypographyRole::IconGraphic,
            ] {
                let res = resolve_foreground_strict(ForegroundRequest::new(
                    ThemeMode::Dark,
                    bg.color(),
                    role,
                    40.0,
                    true,
                    InteractionState::Default,
                ))
                .expect("Black on Yellow/Cyan/White must pass");
                assert_eq!(res.ink, DlColorId::Black, "bg={} role={role:?}", bg.name());
            }
        }

        // 5. Translucent HLG SurfaceStack compositing (backdrop + glass + overlap + reflection).
        let dark_stack = SurfaceStack::new(ColorRgba::rgb(12, 16, 28))
            .with_layer(ColorRgba::rgba(30, 34, 48, 136))
            .with_layer(ColorRgba::rgba(255, 255, 255, 18));
        let dark_res = resolve_foreground_strict(ForegroundRequest::new(
            ThemeMode::Light,
            dark_stack.composite(),
            TypographyRole::Body,
            14.0,
            false,
            InteractionState::Hover,
        ))
        .expect("smoked HLG stack must pass AA");
        assert_eq!(dark_res.ink, DlColorId::White);
        assert!(dark_res.contrast_ratio >= 4.5);

        // 6. Uncomposited alpha background MUST fail strict validation with remediation.
        let err = resolve_foreground_strict(ForegroundRequest::new(
            ThemeMode::Dark,
            ColorRgba::rgba(255, 255, 255, 128),
            TypographyRole::Body,
            14.0,
            false,
            InteractionState::Default,
        ))
        .expect_err("uncomposited translucent colour must not silently pass");
        assert!(matches!(
            err.remediation,
            SurfaceRemediation::UseOpaqueBacking { .. }
        ));

        // 7. Variable wallpaper range (pure black to pure white behind clear glass) MUST fail
        //    with AddContrastingScrim rather than picking an invalid ink.
        let range_err = resolve_foreground_over_range(
            &[DlPaletteV1::BLACK, DlPaletteV1::WHITE],
            ColorRgba::rgba(128, 128, 128, 20),
            ForegroundRequest::new(
                ThemeMode::Dark,
                ColorRgba::rgba(128, 128, 128, 20),
                TypographyRole::Body,
                14.0,
                false,
                InteractionState::Default,
            ),
        )
        .expect_err("clear glass over black+white extremes cannot pass AA for a single ink");
        assert!(matches!(
            range_err.remediation,
            SurfaceRemediation::AddContrastingScrim { .. }
        ));
    }
}
