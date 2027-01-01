// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable stateful Horizon Glass components implementing `runtime::Component`.

pub mod containers;
pub mod controls;
pub mod data;
pub mod elements;
pub mod forms;
pub mod glass;
pub mod hlg;
pub mod navigation;
pub mod overlays;
pub mod session_ui;
pub mod text;
pub mod window_chrome;

pub use elements::{
    AvatarComponent, BadgeComponent, ChipComponent, FabComponent, IconComponent,
    ImageContainerComponent, ToggleButtonComponent,
};
pub use forms::{
    ButtonGroupComponent, FormContainerComponent, FormFieldComponent, KeyValueRowComponent,
    ProgressRingComponent, SelectableCardComponent, StatusIndicatorComponent, StatusTone,
    ValidationSummaryComponent,
};
pub use glass::{
    DockSurface, FloatingSurface, GlassCard, GlassPanel, GlassPopover, GlassSurface, ModalSurface,
};
pub use hlg::{
    ControlCenter, DesktopIcon, GlassButton, GlassDialog, GlassDock, GlassDockItem,
    GlassIconButton, GlassInput, GlassMenu, GlassMenuItem, GlassNotification, GlassSearch,
    GlassSlider, GlassToggle, GlassToolbar, GlassTooltip, GlassWindow, SystemBar,
};

pub use containers::{
    AccordionComponent, AspectRatioComponent, DisclosureComponent, DividerComponent,
    GridContainerComponent, InspectorPanelComponent, OverlayContainerComponent,
    ResizableRegionComponent, ScrollContainerComponent, SplitContainerComponent, StackComponent,
    SurfaceComponent, ZStackComponent,
};
pub use controls::{
    ButtonComponent, CheckboxComponent, ColorWellComponent, DatePickerComponent,
    HoldToConfirmComponent, MediaControlsComponent, RadioGroupComponent, RangeSliderComponent,
    RatingControlComponent, RepeatButtonComponent, SegmentedControlComponent, SelectComponent,
    SliderComponent, SplitButtonComponent, StepperComponent, SwitchComponent, TimePickerComponent,
};
pub use data::{
    CalendarGridComponent, DataTableComponent, EmptyStateComponent, ErrorStateComponent,
    ListItemComponent, ListViewComponent, LoadingStateComponent, ProgressBarComponent,
    SkeletonComponent, SparklineComponent, SpinnerComponent, TimelineComponent, TreeViewComponent,
};
pub use navigation::{
    BreadcrumbComponent, HistoryControlsComponent, NavDrawerComponent, NavEntry,
    PaginationComponent, SidebarNavComponent, TabBarComponent, ToolbarAction, ToolbarComponent,
};
pub use overlays::{
    clamp_overlay_rect, BannerComponent, ColorPanelComponent, CommandPaletteComponent,
    DialogComponent, InlineErrorComponent, MenuViewComponent, PopoverComponent,
    PrintPanelComponent, RadialMenuComponent, RadialMenuItem, SheetComponent, SheetPlacement,
    ToastHostComponent, TooltipComponent,
};
pub use session_ui::{
    LoginAccountItem, LoginScreenAction, LoginScreenComponent, PowerMenuAction, PowerMenuComponent,
};
pub use text::{
    AutocompleteComponent, ComboBoxComponent, FontPickerComponent, LabelComponent, RichSpan,
    RichTextComponent, TextAreaComponent, TextFieldComponent, TokenInputComponent,
};
pub use window_chrome::{
    DockItemComponent, SnapPreviewComponent, TitleBarComponent, WorkspaceSelectorComponent,
};
