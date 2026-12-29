# DL Component Specification

All components live in `crates/dl-kit/src/components/`, implement `dl_kit::runtime::Component`, consume Horizon Glass tokens from `Painter::theme()`, honor `Environment::min_hit_target()` for touch targets, and emit `A11yNode` semantics.

## Implemented Categories

- **Basic Controls (`controls.rs`):** `ButtonComponent` (Primary/Secondary/Tertiary/Destructive/Icon/Loading/Command), `SplitButtonComponent`, `CheckboxComponent` (tri-state), `RadioGroupComponent`, `SwitchComponent`, `SliderComponent`, `RangeSliderComponent`, `StepperComponent`, `SegmentedControlComponent`, `SelectComponent`, `HoldToConfirmComponent`, `RepeatButtonComponent`, `RatingControlComponent`, `ColorWellComponent`, `DatePickerComponent`, `TimePickerComponent`.
- **Text & Editing (`text.rs`):** `LabelComponent`, `RichTextComponent`, `TextFieldComponent` (plain/password/search/numeric/prefix/suffix/max chars/validation/selection/IME/clipboard/undo/redo), `TextAreaComponent`, `TokenInputComponent`, `AutocompleteComponent`.
- **Containers & Layout (`containers.rs`):** `SurfaceComponent` (`card`, `panel`, `group`), `StackComponent` (`row`, `column`, flex/RTL/baseline/safe-area), `ZStackComponent`, `OverlayContainerComponent`, `GridContainerComponent`, `ScrollContainerComponent`, `SplitContainerComponent`, `AccordionComponent`, `DisclosureComponent`, `ResizableRegionComponent`, `AspectRatioComponent`, `DividerComponent`, `InspectorPanelComponent`.
- **Navigation (`navigation.rs`):** `TabBarComponent`, `SidebarNavComponent`, `BreadcrumbComponent`, `ToolbarComponent`, `PaginationComponent`, `NavDrawerComponent`, `HistoryControlsComponent`.
- **Overlays & Feedback (`overlays.rs`):** `MenuViewComponent`, `DialogComponent` (modal trap), `PopoverComponent`, `TooltipComponent`, `SheetComponent`, `ToastHostComponent` (`LiveRegion::Assertive`), `CommandPaletteComponent`, `InlineErrorComponent`, `BannerComponent`.
- **Data Presentation (`data.rs`):** `ListItemComponent`, `ListViewComponent` (virtualized), `DataTableComponent` (sortable), `TreeViewComponent`, `TimelineComponent`, `EmptyStateComponent`, `LoadingStateComponent`, `ErrorStateComponent` (with retry command), `SkeletonComponent`, `ProgressBarComponent`, `SpinnerComponent`.
- **Window Chrome (`window_chrome.rs`):** `TitleBarComponent` (original Horizon Glass pill controls), `SnapPreviewComponent`, `WorkspaceSelectorComponent`, `DockItemComponent`.

## Gaps / Future Work

- Dedicated `FontPicker`, `ComboBox`, `CalendarGrid`, `MediaControls` stateful `Component` wrappers, and system `PrintPanel` / `ColorPanel` portals remain unimplemented as standalone retained components (legacy drawing helpers exist in `dl_kit::{inputs,media,settings,system_ui}`).
- Live screen-reader export via AT-SPI2 DBus requires `zbus` (not cached in the offline Termux build environment).
