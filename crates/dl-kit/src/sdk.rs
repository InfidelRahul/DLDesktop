// SPDX-License-Identifier: MIT OR Apache-2.0
//! Official application-facing DLDesktop UI SDK facade.
//!
//! Ordinary applications should depend on `dl-kit` and import exclusively from
//! `dl_kit::sdk::*` (or `dl_kit::sdk::prelude::*`) instead of reaching into
//! internal `dl-kit` modules, `dl-core` tokens, `dl-design` internals, or
//! `dl-ui` drawing primitives.
//!
//! ## Documented SDK Namespaces
//! - [`prelude`] — recommended one-line import for ordinary DLDesktop apps.
//! - [`app`] — application lifecycle, window management, commands, runtime, `TestHarness`.
//! - [`components`] — retained Horizon Glass UI & layout components.
//! - [`declarative`] — reactive `View` / `ViewHost` composition layer.
//! - [`layout`] — constraints, flex specs, insets, scroll state, responsive helpers.
//! - [`theme`] — canonical `dl-design` tokens, recipes, materials, and immutable `KitTheme`.
//! - [`events`] — unified input events, modifiers, pointer kinds, evdev keycodes.
//! - [`a11y`] — semantic roles, nodes, trees, and live regions.
//! - [`icons`] — Horizon Glass `IconName`, `IconVariant`, `AppIconId`, typography faces.
//! - [`overlays`] — menus, dialogs, and toast notification models.
//! - [`services`] — platform-neutral OS service traits and capability descriptors.
//! - [`geometry`] — shared `ColorRgba`, `Point`, `Rect`, `Size`.
//! - [`editor`] — intentional escape hatch for document-editor piece-table/highlighting engines.

pub use dl_core::{
    normalize_scale_120, scale_120_rect, scale_120_to_phys_u32, ColorRgba, DisplayPreset,
    DisplayScaleOverride, Point, Rect, Size, CANONICAL_DESIGN_REFERENCE,
};
pub use dl_design::{
    accent_swatch, adaptive_ink, alpha_composite, is_wcag_large_text, meets_wcag_22,
    meets_wcag_22_composited, meets_wcag_aa, pairing_contrast_ratio, relative_luminance,
    resolve_foreground, resolve_foreground_for_theme, resolve_foreground_over_range,
    resolve_foreground_strict, validate_approved_pairings, wcag_contrast_ratio, AccentColor,
    AppearancePreference, ApprovedPairing, BannerRecipe, BorderWidthScale, ButtonMetrics,
    ButtonRecipe, ButtonSize, ChipRecipe, ComponentRecipes, ContrastTarget, ControlHeightScale,
    DensityMetrics, DensityMode, DesignSystem, DialogRecipe, DisplayClass, DisplayValidationTarget,
    DlColorCategory, DlColorId, DlPaletteV1, DockItemRecipe, ElevationToken, FallbackMode,
    FocusRingColours, FontFamilyRole, FontWeight, ForegroundContrastError, ForegroundRequest,
    IconSizeScale, InputRecipe, InspectorRecipe, InteractionState, ListTableRecipe, MaterialRecipe,
    MaterialRole, MaterialStyle, MenuRecipe, MotionCurve, MotionSpec, NavEntryRecipe, PickerRecipe,
    RadiusScale, ResolvedForeground, ResolvedTheme, ResponsiveBreakpoints, ResponsivePolicy,
    SearchFieldRecipe, SemanticColors, SpacingScale, SpringSpec, StateViewRecipe, StatusPalette,
    SurfaceRemediation, SurfaceStack, TabRecipe, TextStyle, ThemeMode, ThemeResolver, ToastRecipe,
    ToggleRecipe, ToolbarRecipe, TypeScale, TypographyRole, WindowChromeRecipe, ZLayerTokens,
    APPROVED_PAIRINGS, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT, HLG_EDGE_TINT_INTENSITY,
    PALETTE_VERSION, VALIDATION_DISPLAY_MATRIX, WCAG_LARGE_BOLD_MIN_PX, WCAG_LARGE_TEXT_MIN_PX,
};
pub use dl_ui::{FontAtlas, FontFace};

/// Geometry and color primitives shared across applications.
pub mod geometry {
    pub use dl_core::{ColorRgba, Point, Rect, Size};
}

/// Application lifecycle, runtime, command, menu, and window APIs.
pub mod app {
    pub use crate::runtime::{
        mount_root, std_commands, AppConfig, AppContext, AppPhase, AppRuntime, Application,
        Binding, CommandArg, CommandDescriptor, CommandDispatchResult, CommandId, CommandRegistry,
        Component, ComponentTree, DirtyFlags, Document, DocumentController, Environment,
        MeasureResult, MenuBarModel, MenuModel, MenuNode, NavigationStackState, NodeId,
        NodeInteraction, NodeKey, Observable, OutgoingDragRequest, Painter, ResolvedMenuEntry,
        Shortcut, State, TestHarness, TreeError, UiNode, WindowId, WindowOptions,
    };
    #[cfg(feature = "wayland")]
    pub use crate::wayland_host::run_application;
}

/// Retained Horizon Glass UI components and material surface primitives.
pub mod components {
    pub use crate::components::*;
}

/// Reactive declarative view DSL (`View`, `ViewHost`, layout helpers).
pub mod declarative {
    pub use crate::declarative::*;
}

/// Layout constraints, alignment, insets, responsive policy, and virtualization helpers.
pub mod layout {
    pub use crate::layout::{Axis, InsetsPx, ScrollState};
    pub use crate::runtime::{CrossAlign, LayoutConstraints, LayoutStyle, LengthSpec, MainAlign};
    pub use dl_core::{
        normalize_scale_120, scale_120_rect, scale_120_to_phys_u32, DisplayPreset,
        DisplayScaleOverride, CANONICAL_DESIGN_REFERENCE,
    };
    pub use dl_design::{
        DisplayClass, DisplayValidationTarget, ResponsiveBreakpoints, ResponsivePolicy,
        VALIDATION_DISPLAY_MATRIX,
    };
}

/// Canonical `dl-design` theme contract, registry, runtime, recipes, materials, and immutable [`KitTheme`].
pub mod theme {
    pub use crate::theme::KitTheme;
    pub use dl_design::{
        accent_swatch, adaptive_ink, alpha_composite, is_wcag_large_text, meets_wcag_22,
        meets_wcag_22_composited, pairing_contrast_ratio, parse_package_manifest_toml,
        relative_luminance, resolve_foreground, resolve_foreground_for_theme,
        resolve_foreground_over_range, resolve_foreground_strict, validate_approved_pairings,
        validate_package_file_on_dir, validate_package_manifest, validate_relative_asset_path,
        wcag_contrast_ratio, AccentColor, AppThemeOverrides, AppearancePreference, ApprovedPairing,
        BannerRecipe, BorderWidthScale, ButtonMetrics, ButtonRecipe, ButtonSize, ChipRecipe,
        ComponentRecipes, ContrastTarget, ControlHeightScale, DensityMetrics, DensityMode,
        DesignSystem, DialogRecipe, DlColorCategory, DlColorId, DlPaletteV1, DockItemRecipe,
        EffectsThemeTokens, ElevationToken, FallbackMode, FocusRingColours, FontFamilyRole,
        FontWeight, ForegroundContrastError, ForegroundRequest, HlgTheme, IconSizeScale,
        IconThemeTokens, InputRecipe, InspectorRecipe, InteractionState, ListTableRecipe,
        MaterialFamily, MaterialFamilyProfile, MaterialRecipe, MaterialRole, MaterialStyle,
        MaterialSystemTokens, MenuRecipe, MotionCurve, MotionSpec, NavEntryRecipe, PickerRecipe,
        RadiusScale, ResolvedForeground, ResolvedTheme, SearchFieldRecipe, SemanticColors,
        SpacingScale, SpringSpec, StateViewRecipe, StatusPalette, SurfaceRemediation, SurfaceStack,
        TabRecipe, TextStyle, ThemeAssetDecl, ThemeAssetKind, ThemeCapabilities, ThemeContext,
        ThemeContractVersion, ThemeDefinition, ThemeError, ThemeId, ThemeMetadata, ThemeMode,
        ThemePackageError, ThemePackageLimits, ThemePackageManifest, ThemeRegistry, ThemeResolver,
        ThemeRuntime, ThemeValidationError, ToastRecipe, ToggleRecipe, ToolbarRecipe, TypeScale,
        TypographyRole, TypographySystemTokens, WindowChromeRecipe, WindowChromeThemeTokens,
        ZLayerTokens, APPROVED_PAIRINGS, HLG_DEFAULT_BLUR_PCT, HLG_DEFAULT_OPACITY_PCT,
        HLG_EDGE_TINT_INTENSITY, PALETTE_VERSION, THEME_PACKAGE_FORMAT_VERSION,
        WCAG_LARGE_BOLD_MIN_PX, WCAG_LARGE_TEXT_MIN_PX,
    };
}

/// Unified pointer, touch, keyboard, drag, and focus event APIs.
pub mod events {
    pub use crate::runtime::{
        keycode, DragEvent, EventContext, EventOutcome, EventPhase, FocusPolicy, GesturePayload,
        ImeEvent, Modifiers, PointerButton, PointerKind, UiEvent,
    };
}

/// Shared native DL Touch recognition, arbitration, capabilities, momentum,
/// drag-and-drop operation, and text-selection APIs.
pub mod touch {
    pub use crate::gestures::{
        ensure_touch_target, grapheme_offsets, snap_to_grapheme_floor, DragDropOperation,
        DragDropSession, GestureArbiter, GestureKind, GestureOwner, GestureState, HapticKind,
        InputDeviceCapabilities, InputDeviceEvent, InputDeviceInfo, InputSource, PullToRefresh,
        ScreenEdge, ScrollMomentum, SelectionHandleKind, StylusData, StylusSample, StylusTool,
        TextTouchSelection, TouchCapabilities, TouchGestureConfig, DEFAULT_DOUBLE_TAP_MS,
        DEFAULT_DRAG_THRESHOLD_PX, DEFAULT_EDGE_ZONE_PX, DEFAULT_LONG_PRESS_MS,
        DEFAULT_TOUCH_SLOP_PX, MAX_TOUCH_CONTACTS, MIN_TOUCH_TARGET_PX, TARGET_MIN_PX,
    };
    pub use crate::text_interaction::{
        SelectionToolbarAction, SelectionToolbarContext, SelectionToolbarItem,
        SelectionToolbarState, TextInteractionController, TextTouchResult,
    };
}

/// Semantic accessibility tree types.
pub mod a11y {
    pub use crate::a11y::{A11yNode, A11yRole, A11yTree, LiveRegion};
}

/// Horizon Glass icon enums and typography face/atlas types.
pub mod icons {
    pub use crate::icon_system::{draw_glyph_cached, AppIconId, IconName, IconVariant};
    pub use dl_ui::{FontAtlas, FontFace};
}

/// Dialog, menu, toast, and input model types.
pub mod overlays {
    pub use crate::controls::{ButtonSize, ButtonVariant, CheckState};
    pub use crate::data::{SortOrder, TableColumn};
    pub use crate::inputs::{DateValue, TimeValue, ValidationState};
    pub use crate::overlays::{DialogKind, MenuItem, ToastItem};
}

/// Platform-neutral application services (clipboard, dialogs, URLs, printing, etc.).
pub mod services {
    pub use crate::runtime::{
        FileDialogOptions, NotificationRequest, ServiceCapabilities, ServiceError, ServiceRegistry,
        SystemInfoSnapshot,
    };
}

/// Bounded pure-Rust image decoding (`PNG`, `BMP`, `PPM P6`) and cover scaling.
pub mod media {
    pub use dl_ui::image::{
        decode_image_bytes_rgba, decode_image_file_rgba, is_supported_wallpaper_ext,
        scale_rgba_cover, ImageLimits,
    };
}

/// Intentional escape hatch exposing DLDesktop's piece-table/highlight/Markdown
/// document editor engine for specialized editor applications such as `dl-edit`.
pub mod editor {
    pub use crate::editor::*;
}

/// Recommended one-line import for ordinary DLDesktop applications.
pub mod prelude {
    pub use super::{
        a11y::*, app::*, events::*, geometry::*, icons::*, layout::*, overlays::*, services::*,
        theme::*,
    };
    pub use crate::components::*;
}

// Flat convenience re-exports preserved for existing SDK callers.
pub use crate::a11y::{A11yNode, A11yRole, A11yTree, LiveRegion};
pub use crate::components::{
    clamp_overlay_rect, AccordionComponent, AspectRatioComponent, AutocompleteComponent,
    AvatarComponent, BadgeComponent, BannerComponent, BreadcrumbComponent, ButtonComponent,
    ButtonGroupComponent, CalendarGridComponent, CheckboxComponent, ChipComponent,
    ColorPanelComponent, ColorWellComponent, ComboBoxComponent, CommandPaletteComponent,
    ControlCenter, DataTableComponent, DatePickerComponent, DesktopIcon, DialogComponent,
    DisclosureComponent, DividerComponent, DockItemComponent, DockSurface, EmptyStateComponent,
    ErrorStateComponent, FabComponent, FloatingSurface, FontPickerComponent,
    FormContainerComponent, FormFieldComponent, GlassButton, GlassCard, GlassDialog, GlassDock,
    GlassDockItem, GlassIconButton, GlassInput, GlassMenu, GlassNotification, GlassPanel,
    GlassPopover, GlassSearch, GlassSlider, GlassSurface, GlassToggle, GlassToolbar, GlassTooltip,
    GlassWindow, GridContainerComponent, HistoryControlsComponent, HoldToConfirmComponent,
    IconComponent, ImageContainerComponent, InlineErrorComponent, InspectorPanelComponent,
    KeyValueRowComponent, LabelComponent, ListItemComponent, ListViewComponent,
    LoadingStateComponent, MediaControlsComponent, MenuViewComponent, ModalSurface,
    NavDrawerComponent, NavEntry, OverlayContainerComponent, PaginationComponent, PopoverComponent,
    PrintPanelComponent, ProgressBarComponent, ProgressRingComponent, RadialMenuComponent,
    RadialMenuItem, RadioGroupComponent, RangeSliderComponent, RatingControlComponent,
    RepeatButtonComponent, ResizableRegionComponent, RichSpan, RichTextComponent,
    ScrollContainerComponent, SegmentedControlComponent, SelectComponent, SelectableCardComponent,
    SheetComponent, SheetPlacement, SidebarNavComponent, SkeletonComponent, SliderComponent,
    SnapPreviewComponent, SparklineComponent, SpinnerComponent, SplitButtonComponent,
    SplitContainerComponent, StackComponent, StatusIndicatorComponent, StatusTone,
    StepperComponent, SurfaceComponent, SwitchComponent, SystemBar, TabBarComponent,
    TextAreaComponent, TextFieldComponent, TimePickerComponent, TimelineComponent,
    TitleBarComponent, ToastHostComponent, ToggleButtonComponent, TokenInputComponent,
    ToolbarAction, ToolbarComponent, TooltipComponent, TreeViewComponent,
    ValidationSummaryComponent, WorkspaceSelectorComponent, ZStackComponent,
};
pub use crate::controls::{ButtonVariant, CheckState};
pub use crate::data::{SortOrder, TableColumn};
pub use crate::icon_system::{AppIconId, IconName, IconVariant};
pub use crate::inputs::{DateValue, TimeValue, ValidationState};
pub use crate::layout::{Axis, InsetsPx, ScrollState};
pub use crate::overlays::{DialogKind, MenuItem, ToastItem};
pub use crate::runtime::{
    keycode, AppConfig, AppContext, AppPhase, AppRuntime, Application, Binding, CommandArg,
    CommandDescriptor, CommandDispatchResult, CommandId, CommandRegistry, Component, ComponentTree,
    CrossAlign, DirtyFlags, Document, DocumentController, Environment, EventContext, EventOutcome,
    EventPhase, FocusPolicy, LayoutConstraints, LayoutStyle, LengthSpec, MainAlign, MenuBarModel,
    MenuModel, MenuNode, Modifiers, NavigationStackState, NodeId, NodeInteraction, NodeKey,
    Observable, Painter, PointerButton, PointerKind, ResolvedMenuEntry, ServiceCapabilities,
    ServiceError, ServiceRegistry, Shortcut, State, SystemInfoSnapshot, TestHarness, TreeError,
    UiEvent, UiNode, WindowId, WindowOptions,
};
pub use crate::theme::KitTheme;
#[cfg(feature = "wayland")]
pub use crate::wayland_host::run_application;

/// Standardized contract metadata summarizing how any SDK component declares
/// identity, interactivity, modality, and accessibility role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentContract {
    pub name: &'static str,
    pub interactive: bool,
    pub modal: bool,
    pub role: A11yRole,
}

impl ComponentContract {
    pub const fn new(name: &'static str, interactive: bool, modal: bool, role: A11yRole) -> Self {
        Self {
            name,
            interactive,
            modal,
            role,
        }
    }
}
