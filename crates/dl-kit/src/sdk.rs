// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stable application-facing DLDesktop UI SDK facade.
//!
//! Applications should import from `dl_kit::sdk::*` (and `dl_kit::declarative::*`
//! when using reactive view composition) rather than inventing local color
//! palettes, typography systems, glass renderers, or competing runtimes.

pub use dl_core::{ColorRgba, Point, Rect, Size};
pub use dl_design::{
    accent_swatch, adaptive_ink, meets_wcag_aa, relative_luminance, wcag_contrast_ratio,
    AccentColor, AppearancePreference, BannerRecipe, BorderWidthScale, ButtonRecipe, ChipRecipe,
    ComponentRecipes, ControlHeightScale, DensityMetrics, DensityMode, DesignSystem, DialogRecipe,
    DockItemRecipe, ElevationToken, FallbackMode, FontFamilyRole, FontWeight, IconSizeScale,
    InputRecipe, InspectorRecipe, ListTableRecipe, MaterialRecipe, MaterialRole, MaterialStyle,
    MenuRecipe, MotionCurve, MotionSpec, NavEntryRecipe, PickerRecipe, RadiusScale, ResolvedTheme,
    SearchFieldRecipe, SemanticColors, SpacingScale, SpringSpec, StateViewRecipe, StatusPalette,
    TabRecipe, TextStyle, ThemeMode, ThemeResolver, ToastRecipe, ToggleRecipe, ToolbarRecipe,
    TypeScale, WindowChromeRecipe, ZLayerTokens,
};

/// Recommended one-line import for ordinary DLDesktop applications.
pub mod prelude {
    pub use super::{
        AccentColor, AppConfig, AppContext, AppRuntime, AppearancePreference, Application,
        ColorRgba, CommandDescriptor, CommandId, Component, ComponentTree, DensityMode,
        DesignSystem, Environment, EventContext, EventOutcome, LayoutConstraints, LengthSpec,
        MaterialRole, NodeId, NodeInteraction, Painter, Point, Rect, ResolvedTheme, Size, State,
        ThemeMode, UiEvent, UiNode, WindowId, WindowOptions,
    };
    pub use crate::components::*;
}

pub use crate::a11y::{A11yNode, A11yRole, A11yTree, LiveRegion};
pub use crate::components::{
    clamp_overlay_rect, AccordionComponent, AspectRatioComponent, AutocompleteComponent,
    AvatarComponent, BadgeComponent, BannerComponent, BreadcrumbComponent, ButtonComponent,
    CalendarGridComponent, CheckboxComponent, ChipComponent, ColorPanelComponent,
    ColorWellComponent, ComboBoxComponent, CommandPaletteComponent, DataTableComponent,
    DatePickerComponent, DialogComponent, DisclosureComponent, DividerComponent, DockItemComponent,
    DockSurface, EmptyStateComponent, ErrorStateComponent, FabComponent, FloatingSurface,
    FontPickerComponent, GlassCard, GlassPanel, GlassPopover, GlassSurface, GridContainerComponent,
    HistoryControlsComponent, HoldToConfirmComponent, IconComponent, ImageContainerComponent,
    InlineErrorComponent, InspectorPanelComponent, LabelComponent, ListItemComponent,
    ListViewComponent, LoadingStateComponent, MediaControlsComponent, MenuViewComponent,
    ModalSurface, NavDrawerComponent, NavEntry, OverlayContainerComponent, PaginationComponent,
    PopoverComponent, PrintPanelComponent, ProgressBarComponent, RadialMenuComponent,
    RadialMenuItem, RadioGroupComponent, RangeSliderComponent, RatingControlComponent,
    RepeatButtonComponent, ResizableRegionComponent, RichSpan, RichTextComponent,
    ScrollContainerComponent, SegmentedControlComponent, SelectComponent, SheetComponent,
    SheetPlacement, SidebarNavComponent, SkeletonComponent, SliderComponent, SnapPreviewComponent,
    SparklineComponent, SpinnerComponent, SplitButtonComponent, SplitContainerComponent,
    StackComponent, StepperComponent, SurfaceComponent, SwitchComponent, TabBarComponent,
    TextAreaComponent, TextFieldComponent, TimePickerComponent, TimelineComponent,
    TitleBarComponent, ToastHostComponent, ToggleButtonComponent, TokenInputComponent,
    ToolbarAction, ToolbarComponent, TooltipComponent, TreeViewComponent,
    WorkspaceSelectorComponent, ZStackComponent,
};
pub use crate::controls::ButtonVariant;
pub use crate::data::{SortOrder, TableColumn};
pub use crate::icon_system::{AppIconId, IconName, IconVariant};
pub use crate::inputs::{DateValue, TimeValue, ValidationState};
pub use crate::layout::{InsetsPx, ScrollState};
pub use crate::overlays::{DialogKind, MenuItem, ToastItem};
pub use crate::runtime::{
    keycode, AppConfig, AppContext, AppPhase, AppRuntime, Application, Binding, CommandArg,
    CommandDescriptor, CommandDispatchResult, CommandId, CommandRegistry, Component, ComponentTree,
    CrossAlign, DirtyFlags, Document, DocumentController, Environment, EventContext, EventOutcome,
    EventPhase, FocusPolicy, LayoutConstraints, LayoutStyle, LengthSpec, MainAlign, MenuBarModel,
    MenuModel, MenuNode, Modifiers, NavigationStackState, NodeId, NodeInteraction, Observable,
    Painter, PointerButton, PointerKind, ServiceCapabilities, ServiceError, ServiceRegistry, State,
    TestHarness, TreeError, UiEvent, UiNode, WindowId, WindowOptions,
};
pub use crate::theme::KitTheme;
pub use dl_ui::{FontAtlas, FontFace};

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
