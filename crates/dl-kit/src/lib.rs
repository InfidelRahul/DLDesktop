#![allow(clippy::too_many_arguments, clippy::type_complexity)]
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-kit`: independent, touch-first Rust application toolkit for DLDesktop.
//!
//! Organized into modular Horizon Glass subsystems built strictly on public
//! abstractions (`dl-core`, `dl-graphics`, `dl-ui`) with zero dependency on
//! `dl-shell` or `dl-compositor` internals.

pub mod a11y;
pub mod components;
pub mod controls;
pub mod data;
pub mod declarative;
pub mod editor;
pub mod feedback;
pub mod focus;
pub mod gestures;
pub mod icon_catalog;
pub mod icon_system;
pub mod icons;
pub mod inputs;
pub mod layout;
pub mod media;
pub mod navigation;
pub mod overlays;
pub mod runtime;
pub mod sdk;
pub mod settings;
pub mod surfaces;
pub mod system_ui;
pub mod text_interaction;
pub mod theme;
pub mod tokens;
pub mod widgets;
pub mod window_kit;

#[cfg(feature = "wayland")]
pub mod wayland_host;

#[cfg(feature = "wayland")]
pub use wayland_host::run_application;

pub use a11y::{A11yNode, A11yRole, A11yTree, LiveRegion};
#[allow(deprecated)]
pub use controls::{
    draw_button_variant, draw_checkbox_tristate, draw_icon_button, draw_range_slider,
    draw_segmented_control, draw_select, draw_split_button, draw_switch_row,
};
pub use controls::{ButtonVariant, CheckState, HoldToConfirm, StepperState};
#[allow(deprecated)]
pub use data::draw_data_table;
pub use data::{KanbanColumn, SelectionModel, SortOrder, TableColumn, TimelineItem, TreeRow};
pub use feedback::TransferProgress;
#[allow(deprecated)]
pub use feedback::{draw_alert_banner, draw_inline_message, draw_progress_bar};
pub use focus::{draw_focus_ring, FocusManager};
pub use gestures::{
    ensure_touch_target, DragDropSession, GestureArbiter, GestureKind, GestureOwner, HapticKind,
    PullToRefresh, ScreenEdge, StylusSample, MIN_TOUCH_TARGET_PX,
};
pub use icon_system::{
    draw_app_icon_direct, draw_bootstrap_compat, draw_glyph_cached, icon_from_bootstrap, AppIconId,
    AppIconSpec, Appearance, DLAppIcon, DLGlyph, DLIcon, DLIconAccessibility, DLIconAnimation,
    DLIconCache, DLIconRegistry, DLIconRenderer, DLIconTheme, IconColor, IconName, IconVariant,
};
pub use icons::{
    draw_counter_badge, draw_dot_indicator, draw_icon, draw_shortcut_chip, icon_for_extension,
    IconSize, PresenceStatus, Severity,
};
pub use inputs::{
    filter_autocomplete, ColorPickerModel, DateValue, InputField, TextArea, TimeValue, TokenInput,
    ValidationState,
};
pub use layout::{
    aspect_ratio_fit, center_in, clip_rect, column_rects, flex_rects, grid_rects, row_rects,
    split_view, Align, Axis, FlexSpec, InsetsPx, ResponsiveClass, ScrollState, SizeConstraint,
    Transform2D, ZLayer,
};
pub use media::AttachmentChip;
#[allow(deprecated)]
pub use media::{draw_avatar, draw_color_swatch, draw_media_controls, draw_waveform};
pub use navigation::NavItem;
#[allow(deprecated)]
pub use navigation::{
    draw_bottom_nav, draw_breadcrumb, draw_pagination, draw_sidebar_nav, draw_workspace_pills,
};
#[allow(deprecated)]
pub use overlays::{draw_menu, draw_sheet, draw_tooltip, draw_typed_dialog};
pub use overlays::{fuzzy_score, DialogKind, MenuItem, ToastItem, ToastQueue};
#[allow(deprecated)]
pub use settings::{draw_battery_meter, draw_settings_row, draw_storage_bar};
#[allow(deprecated)]
pub use surfaces::{
    draw_accordion_header, draw_empty_state, draw_group_box, draw_inset_surface, draw_panel,
    draw_section_header, draw_skeleton_placeholder,
};
#[allow(deprecated)]
pub use system_ui::{draw_lock_banner, draw_osd_overlay};
pub use system_ui::{ClipboardHistory, OsdKind};
pub use theme::KitTheme;
pub use tokens::{
    adaptive_ink, meets_wcag_aa, relative_luminance, wcag_contrast_ratio, ElevationToken,
    MotionCurve, MotionSpec, RadiusScale, SpacingScale, TypeScale,
};
#[allow(deprecated)]
pub use widgets::{
    draw_badge, draw_button, draw_card, draw_checkbox, draw_dialog, draw_list_row, draw_popover,
    draw_radio, draw_slider, draw_switch, draw_tabs,
};
pub use widgets::{HitEntry, TextField, WidgetState, RECOMMENDED_TOUCH_TARGET_PX};
pub use window_kit::SnapZone;
#[allow(deprecated)]
pub use window_kit::{
    draw_dock_capsule, draw_snap_preview, draw_titlebar, draw_window_pill_controls,
};

#[cfg(feature = "wayland")]
pub use dl_ui::wayland_app::{run_app, AppEvent, WaylandApp};

#[cfg(test)]
#[allow(deprecated)]
mod integration_tests {
    use super::*;
    use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, Rect, ThemeMode};
    use dl_ui::{BootstrapIcon, Canvas, PixelFormat};

    #[test]
    fn full_dlkit_inventory_renders_and_behaves_cohesively() {
        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        let mut canvas = Canvas::new(800, 600, PixelFormat::Argb8888);
        let vp = Rect::new(0, 0, 800, 600);

        // Controls
        let (m, d) = draw_split_button(
            &mut canvas,
            Rect::new(12, 12, 160, 36),
            "Save",
            ButtonVariant::Primary,
            &theme,
        );
        assert!(m.right() < d.x);
        draw_checkbox_tristate(
            &mut canvas,
            Rect::new(12, 56, 160, 28),
            "Select all",
            CheckState::Indeterminate,
            WidgetState::default(),
            &theme,
        );
        assert_eq!(CheckState::Indeterminate.toggle(), CheckState::Checked);
        let mut step = StepperState {
            value: 2,
            min: 0,
            max: 5,
            step: 1,
        };
        step.increment();
        assert_eq!(step.value, 3);
        let _ = step.draw(&mut canvas, Rect::new(12, 92, 120, 32), &theme);
        let mut hold = HoldToConfirm::new(500);
        assert!(!hold.advance(300, true));
        assert!(hold.advance(250, true));
        assert!((hold.progress() - 1.0).abs() < 0.001);
        draw_range_slider(&mut canvas, Rect::new(12, 134, 180, 24), 0.2, 0.8, &theme);
        draw_select(
            &mut canvas,
            Rect::new(12, 164, 180, 32),
            "Balanced",
            false,
            &theme,
        );

        // Inputs
        let mut pw = InputField::password("Password");
        pw.field.set_text("secret");
        assert_eq!(pw.displayed_text(), "••••••");
        pw.draw(&mut canvas, Rect::new(220, 12, 200, 36), &theme);
        let mut ta = TextArea::from_text("fn main() {}\n// line two", true);
        assert_eq!(ta.word_count(), 6);
        ta.insert_newline();
        assert_eq!(ta.lines.len(), 3);
        ta.draw(&mut canvas, Rect::new(220, 56, 260, 80), &theme);
        assert_eq!(
            filter_autocomplete(&["Display", "Audio", "Power"], "au", 3),
            vec!["Audio"]
        );
        assert!(DateValue {
            year: 2024,
            month: 2,
            day: 29
        }
        .is_valid());
        assert!(!DateValue {
            year: 2025,
            month: 2,
            day: 29
        }
        .is_valid());
        assert!(TimeValue {
            hour: 23,
            minute: 59
        }
        .is_valid());

        // Surfaces, Navigation, Data, Feedback, Overlays, Media, Settings, Window, System UI
        draw_panel(&mut canvas, Rect::new(12, 210, 200, 80), 12.0, &theme);
        draw_inset_surface(&mut canvas, Rect::new(20, 220, 184, 60), 8.0, &theme);
        draw_section_header(
            &mut canvas,
            Rect::new(24, 226, 170, 36),
            "Section",
            Some("Detail"),
            &theme,
        );
        draw_accordion_header(
            &mut canvas,
            Rect::new(12, 300, 200, 36),
            "Advanced",
            true,
            &theme,
        );
        draw_empty_state(
            &mut canvas,
            Rect::new(12, 344, 200, 90),
            BootstrapIcon::Folder,
            "Empty",
            "Drop files",
            &theme,
        );
        draw_skeleton_placeholder(&mut canvas, Rect::new(12, 444, 180, 16), 8.0, &theme);

        let nav = [NavItem {
            id: 1,
            label: "Display".into(),
            icon: BootstrapIcon::Display,
            badge_count: 2,
        }];
        assert_eq!(
            draw_sidebar_nav(&mut canvas, Rect::new(500, 12, 180, 80), &nav, 1, &theme).len(),
            1
        );
        assert_eq!(
            draw_breadcrumb(
                &mut canvas,
                Rect::new(500, 100, 260, 24),
                &["Home", "Docs"],
                &theme
            )
            .len(),
            2
        );
        let _ = draw_pagination(&mut canvas, Rect::new(500, 130, 140, 28), 0, 5, &theme);
        assert_eq!(
            draw_workspace_pills(&mut canvas, Rect::new(500, 166, 160, 28), 3, 1, &theme).len(),
            3
        );

        let mut sel = SelectionModel::default();
        sel.select_single(0);
        assert!(sel.contains(0));
        let cols = [TableColumn {
            title: "Name".into(),
            width_px: 140,
        }];
        let rows = vec![vec!["README.md".into()]];
        let _ = draw_data_table(
            &mut canvas,
            Rect::new(220, 148, 260, 100),
            &cols,
            &rows,
            Some((0, SortOrder::Ascending)),
            &sel,
            &theme,
        );

        draw_alert_banner(
            &mut canvas,
            Rect::new(220, 258, 260, 52),
            Severity::Info,
            "Note",
            "Ready",
            &theme,
        );
        let tp = TransferProgress {
            label: "copy".into(),
            bytes_done: 50,
            bytes_total: 100,
        };
        assert!((tp.fraction() - 0.5).abs() < 0.001 && !tp.is_complete());

        assert!(fuzzy_score("set", "Settings").unwrap() > fuzzy_score("stg", "Settings").unwrap());
        let mut toasts = ToastQueue::default();
        let tid = toasts.push("Saved", "Preset updated", 2000);
        toasts.tick(2500);
        assert!(toasts.items().is_empty());
        assert!(tid > 0);
        let _ = draw_menu(
            &mut canvas,
            (500, 204),
            180,
            &[MenuItem {
                id: 1,
                label: "Open".into(),
                shortcut: Some("CR".into()),
                icon: Some(BootstrapIcon::Folder),
                separator_after: false,
                disabled: false,
                has_submenu: false,
            }],
            &theme,
        );
        draw_tooltip(&mut canvas, (590, 280), "Tip", &theme);
        draw_color_swatch(
            &mut canvas,
            Rect::new(500, 300, 28, 28),
            theme.resolved().colors.accent.primary,
            true,
            &theme,
        );
        draw_avatar(
            &mut canvas,
            Rect::new(538, 300, 32, 32),
            "DL",
            theme.resolved().colors.accent.primary,
            &theme,
        );
        draw_waveform(
            &mut canvas,
            Rect::new(580, 300, 120, 32),
            &[0.2, 0.8, 0.5, 0.9, 0.3],
            theme.resolved().colors.accent.primary,
            1,
        );
        draw_settings_row(
            &mut canvas,
            Rect::new(500, 344, 260, 52),
            BootstrapIcon::Display,
            theme.resolved().colors.accent.primary,
            "Display",
            Some("1584x720"),
            Some("2.0x"),
            &theme,
        );
        draw_battery_meter(
            &mut canvas,
            Rect::new(500, 404, 34, 16),
            82,
            false,
            false,
            &theme,
        );
        let _ = draw_titlebar(
            &mut canvas,
            Rect::new(220, 320, 260, 36),
            "Preview",
            true,
            &theme,
        );
        assert_eq!(SnapZone::LeftHalf.rect_in(vp).width, 400);
        draw_osd_overlay(&mut canvas, vp, OsdKind::Volume, 0.7, &theme);
        let mut clip = ClipboardHistory::new(2);
        clip.push("a");
        clip.push("b");
        clip.push("c");
        assert_eq!(clip.entries().len(), 2);
        assert_eq!(
            ensure_touch_target(Rect::new(10, 10, 20, 20), MIN_TOUCH_TARGET_PX).width,
            48
        );
        let mut ptr = PullToRefresh::new(64);
        assert!(ptr.update(72) && ptr.release() && ptr.refreshing);
        let mut tree = A11yTree::default();
        tree.push(A11yNode::button(1, "Save", m, true));
        tree.push(A11yNode::alert(2, "Saved", vp));
        assert_eq!(tree.interactive_ids(), vec![1]);
        draw_focus_ring(&mut canvas, m, 9.0, &theme);
    }
}
