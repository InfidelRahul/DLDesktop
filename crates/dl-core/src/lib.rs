//! `dl-core`: pure-Rust, platform-independent core for the `dl` desktop environment.

pub mod capabilities;
pub mod display;
pub mod geometry;
pub mod gesture;
pub mod input;
pub mod layout;
pub mod tokens;
pub mod window;

pub use capabilities::{
    DisplayCapabilities, GraphicsCapabilities, InputCapabilities, IntegrationCapabilities,
    PlatformCapabilities, SystemCapabilities,
};
pub use display::{
    compute_auto_scale_120, validate_scale_120, CanonicalDesignReference, DisplayPreset,
    DisplayScaleOverride, DisplayTopology, OutputPlacement, PresetTransaction,
    CANONICAL_DESIGN_REFERENCE, SUPPORTED_SCALE_120_LADDER,
};
pub use geometry::{
    normalize_scale_120, phys_to_logical_f64, scale_120_damage_rect, scale_120_rect,
    scale_120_to_phys_f32, scale_120_to_phys_i32, scale_120_to_phys_u32, Insets, OutputInfo, Point,
    Rect, Rotation, Size,
};
pub use gesture::{
    GestureArbiter, GestureKind, GestureOwner, GestureState, ScreenEdge, ScrollMomentum,
    TouchGestureConfig, DEFAULT_DOUBLE_TAP_MS, DEFAULT_DRAG_THRESHOLD_PX, DEFAULT_EDGE_ZONE_PX,
    DEFAULT_LONG_PRESS_MS, DEFAULT_SWIPE_THRESHOLD_PX, DEFAULT_TOUCH_SLOP_PX,
    DEFAULT_VELOCITY_WINDOW_MS, MAX_TOUCH_CONTACTS,
};
pub use input::{
    DragDropOperation, InputDeviceCapabilities, InputDeviceEvent, InputDeviceInfo, InputSource,
    StylusData, StylusTool,
};
pub use layout::{DockPosition, LayoutClass, LayoutEngine, LayoutInputs, LayoutPolicy};
#[allow(deprecated)]
pub use tokens::DesignTokens;
pub use tokens::{AccentColor, ColorRgba, MaterialPolicy, MaterialQuality, ThemeMode, UiStyle};
pub use window::{
    WindowId, WindowManager, WindowRecord, WindowRole, WindowState, WmError, Workspace, WorkspaceId,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn phone_portrait() -> LayoutInputs {
        LayoutInputs {
            output: OutputInfo::from_logical(
                1,
                Size::new(412, 915),
                300, // 2.5x
                120_000,
                Rotation::Normal,
                Insets::new(42, 0, 24, 0),
            ),
            top_bar_height: 32,
            dock_reserved_height: 76,
            dock_position: DockPosition::Bottom,
            dock_reserved_width: 0,
            has_touch: true,
            has_pointer: false,
            has_keyboard: false,
            window_count: 1,
        }
    }

    #[test]
    fn portrait_floating_keeps_background_and_respects_safe_area() {
        let inputs = phone_portrait();
        let work = inputs.work_area();
        let rect = LayoutEngine::initial_floating_rect(&inputs, Size::new(200, 140), 0);

        assert!(
            rect.width < work.width,
            "desktop margin should remain visible horizontally"
        );
        assert!(
            rect.height < work.height,
            "desktop margin should remain visible vertically"
        );
        assert!(rect.x >= work.x && rect.right() <= work.right());
        assert!(rect.y >= work.y && rect.bottom() <= work.bottom());
        assert_eq!(inputs.recommended_titlebar_height_for_density(42, 38), 42);
    }

    #[test]
    fn layout_classes_and_floating_rects_cover_all_aspect_ratios() {
        let cases = [
            (1584, 720, LayoutClass::WideDesktop), // 3168x1440@2x, 2376x1080@1.5x, 1584x720@1x
            (1280, 720, LayoutClass::WideDesktop), // 16:9
            (1680, 720, LayoutClass::WideDesktop), // 21:9
            (1720, 720, LayoutClass::WideDesktop), // 21.5:9
            (1152, 720, LayoutClass::Tablet),      // 16:10
            (960, 720, LayoutClass::Tablet),       // 4:3
            (720, 720, LayoutClass::Tablet),       // 1:1
            (720, 1584, LayoutClass::Portrait),    // 20:9 portrait twins
            (540, 960, LayoutClass::Compact),      // narrow split-screen
        ];
        for (w, h, expected) in cases {
            let inputs = LayoutInputs {
                output: OutputInfo::from_logical(
                    1,
                    Size::new(w, h),
                    120,
                    120_000,
                    Rotation::Normal,
                    Insets::zero(),
                ),
                top_bar_height: 30,
                dock_reserved_height: 80,
                dock_position: DockPosition::Bottom,
                dock_reserved_width: 0,
                has_touch: true,
                has_pointer: true,
                has_keyboard: true,
                window_count: 1,
            };
            assert_eq!(inputs.layout_class(), expected, "{w}x{h}");
            let work = inputs.work_area();
            let rect = LayoutEngine::initial_floating_rect(&inputs, Size::new(240, 180), 0);
            assert!(
                rect.x >= work.x && rect.right() <= work.right(),
                "{w}x{h}: {rect:?} vs {work:?}"
            );
            assert!(
                rect.y >= work.y && rect.bottom() <= work.bottom(),
                "{w}x{h}: {rect:?} vs {work:?}"
            );
        }
    }

    #[test]
    fn rotation_clamps_window_without_losing_workspace_or_focus() {
        let mut wm = WindowManager::new();
        let ws2 = wm.add_workspace("Code");
        let portrait = phone_portrait();
        let r = LayoutEngine::initial_floating_rect(&portrait, Size::new(200, 140), 0);
        let w1 = wm.create_window(WindowRole::Toplevel, "org.dl.terminal", "Terminal", r);
        wm.map_window(w1).unwrap();
        wm.move_to_workspace(w1, ws2).unwrap();
        wm.switch_workspace(ws2).unwrap();

        let landscape = LayoutInputs {
            output: OutputInfo::from_logical(
                1,
                Size::new(915, 412),
                portrait.output.scale_120,
                portrait.output.refresh_mhz,
                Rotation::Rotate90,
                Insets::new(0, 42, 16, 42),
            ),
            ..portrait
        };
        let clamped = LayoutEngine::clamp_into(
            wm.window(w1).unwrap().geometry,
            landscape.work_area(),
            Size::new(200, 140),
        );
        wm.move_resize(w1, clamped).unwrap();

        assert_eq!(wm.active_workspace(), ws2);
        assert_eq!(wm.focused_window(), Some(w1));
        assert!(clamped.bottom() <= landscape.work_area().bottom());
        assert!(clamped.right() <= landscape.work_area().right());
    }

    #[test]
    fn window_lifecycle_restores_focus_and_removes_popups() {
        let mut wm = WindowManager::new();
        let w1 = wm.create_window(
            WindowRole::Toplevel,
            "a",
            "One",
            Rect::new(10, 10, 300, 200),
        );
        let w2 = wm.create_window(
            WindowRole::Toplevel,
            "b",
            "Two",
            Rect::new(40, 40, 300, 200),
        );
        let pop = wm.create_window(
            WindowRole::Popup { parent: w2 },
            "b",
            "Menu",
            Rect::new(50, 50, 120, 80),
        );
        wm.map_window(w1).unwrap();
        wm.map_window(w2).unwrap();
        wm.map_window(pop).unwrap();

        let serial = wm.issue_configure(w2, Rect::new(0, 0, 400, 300)).unwrap();
        assert_eq!(
            wm.window(w2).unwrap().pending_configure_serial,
            Some(serial)
        );
        wm.ack_configure(w2, serial).unwrap();
        assert_eq!(wm.window(w2).unwrap().pending_configure_serial, None);

        wm.minimize_window(pop).unwrap();
        assert_eq!(wm.focused_window(), Some(w2));

        let closed = wm.close_window(w2);
        assert!(closed.contains(&w2) && closed.contains(&pop));
        assert_eq!(wm.window(pop), None);
        assert_eq!(wm.focused_window(), Some(w1));
    }

    #[test]
    fn material_policy_degrades_gracefully() {
        let sw = PlatformCapabilities::minimal();
        assert_eq!(
            MaterialPolicy::resolve(sw, false, false).quality,
            MaterialQuality::Solid
        );

        let mut gpu = sw;
        gpu.graphics.hardware_acceleration = true;
        assert_eq!(
            MaterialPolicy::resolve(gpu, false, false).quality,
            MaterialQuality::TranslucentFlat
        );

        gpu.graphics.blur_supported = true;
        assert_eq!(
            MaterialPolicy::resolve(gpu, false, false).quality,
            MaterialQuality::GlassBlur
        );
        assert_eq!(
            MaterialPolicy::resolve(gpu, true, true).quality,
            MaterialQuality::Solid
        );
    }

    #[test]
    fn split_layout_stacks_vertically_in_portrait_and_horizontally_in_landscape() {
        let portrait = phone_portrait();
        let (p1, p2) = LayoutEngine::split_rects(&portrait, 8);
        assert_eq!(p1.x, p2.x);
        assert!(p2.y > p1.y);

        let landscape = LayoutInputs {
            output: OutputInfo::from_logical(
                1,
                Size::new(1280, 720),
                portrait.output.scale_120,
                portrait.output.refresh_mhz,
                portrait.output.rotation,
                Insets::zero(),
            ),
            ..portrait
        };
        let (l1, l2) = LayoutEngine::split_rects(&landscape, 8);
        assert_eq!(l1.y, l2.y);
        assert!(l2.x > l1.x);
    }
}
