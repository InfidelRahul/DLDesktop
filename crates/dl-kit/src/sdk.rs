// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stable application-facing DLDesktop UI SDK facade.
//!
//! Applications should import from `dl_kit::sdk::*` (and `dl_kit::declarative::*`
//! when using reactive view composition) rather than inventing local color
//! palettes, typography systems, glass renderers, or competing runtimes.

pub use dl_design::{
    AccentColor, AppearancePreference, BorderWidthScale, ComponentRecipes, ControlHeightScale,
    DensityMetrics, DensityMode, DesignSystem, ElevationToken, FallbackMode, IconSizeScale,
    MaterialRecipe, MaterialRole, MaterialStyle, MotionCurve, MotionSpec, RadiusScale,
    ResolvedTheme, SemanticColors, SpacingScale, SpringSpec, ThemeMode, ThemeResolver, TypeScale,
    ZLayerTokens,
};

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
pub use crate::runtime::{
    AppConfig, AppContext, AppPhase, AppRuntime, Application, Binding, CommandArg,
    CommandDescriptor, CommandDispatchResult, CommandId, CommandRegistry, Component, ComponentTree,
    DirtyFlags, Document, DocumentController, Environment, EventContext, EventOutcome, FocusPolicy,
    LayoutConstraints, LayoutStyle, LengthSpec, MenuBarModel, MenuModel, MenuNode, NodeId,
    NodeInteraction, Observable, Painter, ServiceCapabilities, ServiceError, ServiceRegistry,
    State, TestHarness, TreeError, UiEvent, UiNode, WindowId, WindowOptions,
};
pub use crate::theme::KitTheme;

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
