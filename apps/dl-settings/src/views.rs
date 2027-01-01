// SPDX-License-Identifier: MIT OR Apache-2.0
//! Original Horizon Luminous Glass (`HLG`) custom DLKit components for
//! `dl-settings`:
//! - `SettingsSidebarComponent` (always visible, icon + title + subtitle, search-filtered)
//! - `ThemeModePillsComponent` (`Light` / `Dark` / `Auto` rounded pills)
//! - `AccentSwatchesComponent` (8 DLDesign circular swatches + outer active ring)
//! - `WallpaperPickerComponent` (4 procedural Horizon/Prism thumbnails + `More…`)
//! - `DesktopPreviewComponent` (live mini desktop w/ single dynamic Dock & glass window)
//! - `GlassPreviewTileComponent` (independent live blur & opacity optical-glass tile)
//!
//! Uses `painter.theme().resolved().colors` exclusively (zero `ColorRgba::rgb/rgba`,
//! zero raw `Canvas`, genuine `semantics()` on every component).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use dl_core::DockPosition;
use dl_kit::sdk::a11y::{A11yNode, A11yRole};
use dl_kit::sdk::app::{
    CommandId, Component, DirtyFlags, Environment, MeasureResult, NodeId, NodeInteraction, Painter,
};
use dl_kit::sdk::events::{
    keycode, EventContext, EventOutcome, EventPhase, FocusPolicy, PointerButton, UiEvent,
};
use dl_kit::sdk::geometry::{Point, Rect, Size};
use dl_kit::sdk::icons::{FontFace, IconName, IconVariant};
use dl_kit::sdk::layout::LayoutConstraints;
use dl_kit::sdk::{AccentColor, ThemeMode};

use crate::preview::{
    render_glass_sample_from_rgba, render_glass_sample_rgba, render_wallpaper_rgba,
};
use crate::schema::{
    filter_categories, SearchResult, SettingsCategory, ThemePref, WALLPAPER_NAMES,
};

pub const CMD_SYNC_UI: &str = "settings.sync_ui";
pub const CMD_WALLPAPER_MORE: &str = "settings.wallpaper_more";

/// Shared state reference passed into lightweight custom Settings components.
pub struct SettingsUiModel {
    pub theme_pref: ThemePref,
    pub accent: AccentColor,
    pub wallpaper_id: u8,
    pub custom_wallpaper_preview: Option<Vec<u8>>, // 384x208 RGBA cover
    pub custom_wallpaper_tile: Option<Vec<u8>>,    // 96x96 RGBA cover
    pub blur_enabled: bool,
    pub glass_blur_pct: u8,
    pub glass_opacity_pct: u8,
    pub dock_position: DockPosition,
    pub dock_auto_hide: bool,
    pub titlebar_buttons_right: bool,
    pub selected_category: SettingsCategory,
    pub search_query: String,
    pub search_results: Vec<SearchResult>,
    pub search_selected_idx: usize,
    pub search_open: bool,
    pub on_select_category: Option<Box<dyn FnMut(SettingsCategory)>>,
    pub on_select_theme: Option<Box<dyn FnMut(ThemePref)>>,
    pub on_select_accent: Option<Box<dyn FnMut(AccentColor)>>,
    pub on_select_wallpaper: Option<Box<dyn FnMut(u8)>>,
    pub on_select_search_result: Option<Box<dyn FnMut(SearchResult)>>,
}

impl Default for SettingsUiModel {
    fn default() -> Self {
        Self {
            theme_pref: ThemePref::Dark,
            accent: AccentColor::Blue,
            wallpaper_id: 0,
            custom_wallpaper_preview: None,
            custom_wallpaper_tile: None,
            blur_enabled: true,
            glass_blur_pct: 30,
            glass_opacity_pct: 20,
            dock_position: DockPosition::Bottom,
            dock_auto_hide: false,
            titlebar_buttons_right: false,
            selected_category: SettingsCategory::Appearance,
            search_query: String::new(),
            search_results: Vec::new(),
            search_selected_idx: 0,
            search_open: false,
            on_select_category: None,
            on_select_theme: None,
            on_select_accent: None,
            on_select_wallpaper: None,
            on_select_search_result: None,
        }
    }
}

pub struct SettingsSidebarComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
    scroll_px: i32,
}

impl SettingsSidebarComponent {
    pub fn new(model: Rc<RefCell<SettingsUiModel>>) -> Self {
        Self {
            model,
            scroll_px: 0,
        }
    }

    fn row_height(bounds: Rect) -> i32 {
        if bounds.width >= 180 {
            37
        } else {
            34
        }
    }
}

impl Component for SettingsSidebarComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }
    fn clips_children(&self) -> bool {
        true
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let policy = env.responsive_policy(Size::new(c.max_w, c.max_h.max(120)));
        MeasureResult::new(c.max_w.min(policy.sidebar_width_px), c.max_h.max(120))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        let m = self.model.borrow();
        let cats = filter_categories(&m.search_query);
        let rh = Self::row_height(bounds);
        let show_sub = bounds.width >= 180;
        let border = if state.focused {
            c.accent.primary
        } else {
            c.border.subtle
        };
        painter.fill_rounded_rect(bounds, 12.0, c.surface.sidebar, Some(border));
        painter.push_clip(bounds);

        if cats.is_empty() {
            painter.draw_text(
                bounds.x + 12,
                bounds.y + 18,
                "No matching categories",
                c.text.tertiary,
                FontFace::Sans,
                11.5,
                Some(bounds.width.saturating_sub(24)),
            );
            painter.restore();
            return;
        }

        let mut y = bounds.y + 6 - self.scroll_px;
        for cat in cats {
            if y + rh >= bounds.y && y <= bounds.bottom() {
                let active = cat == m.selected_category;
                let row = Rect::new(
                    bounds.x + 6,
                    y + 1,
                    bounds.width.saturating_sub(12),
                    (rh - 2) as u32,
                );
                if active {
                    painter.fill_rounded_rect(row, 9.0, c.accent.soft, Some(c.accent.primary));
                }
                let icon_col = if active {
                    c.accent.primary
                } else {
                    c.text.secondary
                };
                painter.draw_icon(
                    Rect::new(row.x + 8, row.y + (row.height as i32 - 16) / 2, 16, 16),
                    cat.icon(),
                    IconVariant::Outline,
                    icon_col,
                );
                let text_w = row.width.saturating_sub(34);
                if show_sub {
                    painter.draw_text(
                        row.x + 30,
                        row.y + 4,
                        cat.label(),
                        if active { c.accent.ink } else { c.text.primary },
                        FontFace::SansBold,
                        11.5,
                        Some(text_w),
                    );
                    painter.draw_text(
                        row.x + 30,
                        row.y + 19,
                        cat.subtitle(),
                        c.text.tertiary,
                        FontFace::Sans,
                        9.4,
                        Some(text_w),
                    );
                } else {
                    painter.draw_text(
                        row.x + 28,
                        row.y + (row.height as i32 - 13) / 2,
                        cat.label(),
                        if active { c.accent.ink } else { c.text.primary },
                        FontFace::Sans,
                        11.0,
                        Some(row.width.saturating_sub(30)),
                    );
                }
            }
            y += rh;
        }
        painter.restore();
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => {
                ctx.request_focus = Some(ctx.node);
                let rh = Self::row_height(ctx.bounds);
                let rel_y = pos.y - (ctx.bounds.y + 6) + self.scroll_px;
                if rel_y >= 0 {
                    let idx = (rel_y / rh) as usize;
                    let picked = {
                        let m = self.model.borrow();
                        let cats = filter_categories(&m.search_query);
                        cats.get(idx).copied()
                    };
                    if let Some(cat) = picked {
                        let mut cb = {
                            let mut m = self.model.borrow_mut();
                            m.selected_category = cat;
                            m.on_select_category.take()
                        };
                        if let Some(ref mut f) = cb {
                            f(cat);
                        }
                        self.model.borrow_mut().on_select_category = cb;
                        ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                        ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                        return EventOutcome::StopPropagation;
                    }
                }
                EventOutcome::Ignored
            }
            UiEvent::Scroll { dy, .. } => {
                let count = filter_categories(&self.model.borrow().search_query).len() as i32;
                let max_scroll =
                    (count * Self::row_height(ctx.bounds) - ctx.bounds.height as i32 + 12).max(0);
                self.scroll_px = (self.scroll_px + (*dy).round() as i32).clamp(0, max_scroll);
                ctx.request_repaint();
                EventOutcome::StopPropagation
            }
            UiEvent::KeyDown { keycode: code, .. }
                if *code == keycode::UP || *code == keycode::DOWN =>
            {
                let next_cat = {
                    let m = self.model.borrow();
                    let cats = filter_categories(&m.search_query);
                    if cats.is_empty() {
                        None
                    } else {
                        let cur = cats
                            .iter()
                            .position(|c| *c == m.selected_category)
                            .unwrap_or(0);
                        let next = if *code == keycode::DOWN {
                            (cur + 1).min(cats.len() - 1)
                        } else {
                            cur.saturating_sub(1)
                        };
                        Some(cats[next])
                    }
                };
                if let Some(cat) = next_cat {
                    let mut cb = {
                        let mut m = self.model.borrow_mut();
                        m.selected_category = cat;
                        m.on_select_category.take()
                    };
                    if let Some(ref mut f) = cb {
                        f(cat);
                    }
                    self.model.borrow_mut().on_select_category = cb;
                    ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                    return EventOutcome::StopPropagation;
                }
                EventOutcome::Ignored
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(
            id.raw(),
            A11yRole::Navigation,
            "Settings Categories",
            bounds,
        );
        n.focused = state.focused;
        n.value_text = Some(self.model.borrow().selected_category.label().to_owned());
        Some(n)
    }
}

/// Pill segmented Theme Mode selector (`Light` / `Dark` / `Auto`) with icons.
pub struct ThemeModePillsComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
}

impl ThemeModePillsComponent {
    const OPTIONS: [(ThemePref, &'static str, IconName); 3] = [
        (ThemePref::Light, "Light", IconName::Brightness),
        (ThemePref::Dark, "Dark", IconName::NightLight),
        (ThemePref::Auto, "Adaptive", IconName::Refresh),
    ];

    fn pill_rects(bounds: Rect) -> [Rect; 3] {
        let gap = if bounds.width < 250 { 4i32 } else { 8i32 };
        let w = ((bounds.width as i32 - gap * 2).max(120) / 3).max(40) as u32;
        let h = 36u32.min(bounds.height.max(30));
        [
            Rect::new(bounds.x, bounds.y + 1, w, h),
            Rect::new(bounds.x + w as i32 + gap, bounds.y + 1, w, h),
            Rect::new(bounds.x + (w as i32 + gap) * 2, bounds.y + 1, w, h),
        ]
    }
}

impl Component for ThemeModePillsComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w.min(340), 34)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let active = self.model.borrow().theme_pref;
        let compact = bounds.width < 260;
        let rects = Self::pill_rects(bounds);
        for (i, &(pref, label, icon)) in Self::OPTIONS.iter().enumerate() {
            let r = rects[i];
            let is_on = pref == active;
            painter.fill_rounded_rect(
                r,
                18.0,
                if is_on {
                    c.accent.primary
                } else {
                    c.surface.control
                },
                Some(if is_on {
                    c.accent.primary
                } else {
                    c.border.subtle
                }),
            );
            let fg = if is_on {
                c.accent.foreground
            } else {
                c.text.primary
            };
            let display = if compact && pref == ThemePref::Auto {
                "Auto"
            } else {
                label
            };
            let icon_pad = if compact { 6 } else { 12 };
            let text_x = if compact { r.x + 21 } else { r.x + 30 };
            painter.draw_icon(
                Rect::new(
                    r.x + icon_pad,
                    r.y + (r.height as i32 - 12) / 2,
                    if compact { 12 } else { 14 },
                    if compact { 12 } else { 14 },
                ),
                icon,
                IconVariant::Outline,
                fg,
            );
            painter.draw_text(
                text_x,
                r.y + (r.height as i32 - 13) / 2,
                display,
                fg,
                if is_on {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                if compact { 10.0 } else { 12.0 },
                Some(r.width.saturating_sub(if compact { 24 } else { 36 })),
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let pos = match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => *pos,
            _ => return EventOutcome::Ignored,
        };
        for (i, &(pref, _, _)) in Self::OPTIONS.iter().enumerate() {
            if Self::pill_rects(ctx.bounds)[i].contains(pos) {
                let mut cb = {
                    let mut m = self.model.borrow_mut();
                    m.theme_pref = pref;
                    m.on_select_theme.take()
                };
                if let Some(ref mut f) = cb {
                    f(pref);
                }
                self.model.borrow_mut().on_select_theme = cb;
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::TabList, "Theme Mode", bounds);
        n.focused = state.focused;
        n.value_text = Some(self.model.borrow().theme_pref.as_str().to_owned());
        Some(n)
    }
}

/// Horizontal row of 8 circular DLDesign Accent Color swatches with selection ring.
pub struct AccentSwatchesComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
}

impl AccentSwatchesComponent {
    fn swatch_rect(bounds: Rect, idx: usize) -> Rect {
        let compact = bounds.width < 270;
        let size = if compact { 22i32 } else { 26i32 };
        let gap = if compact { 5i32 } else { 7i32 };
        Rect::new(
            bounds.x + idx as i32 * (size + gap),
            bounds.y + 4,
            size as u32,
            size as u32,
        )
    }
}

impl Component for AccentSwatchesComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w.min(310), 34)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let mode = painter.theme().mode();
        let active = self.model.borrow().accent;
        for (i, &ac) in AccentColor::ALL.iter().enumerate() {
            let r = Self::swatch_rect(bounds, i);
            if r.right() > bounds.right() + 4 {
                break;
            }
            if ac == active {
                painter.fill_rounded_rect(
                    Rect::new(r.x - 3, r.y - 3, r.width + 6, r.height + 6),
                    (r.height + 6) as f32 * 0.5,
                    c.surface.canvas.with_alpha(0),
                    Some(c.accent.primary),
                );
            }
            let col = ac.color(mode);
            painter.fill_rounded_rect(r, r.height as f32 * 0.5, col, Some(c.border.subtle));
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let pos = match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => *pos,
            _ => return EventOutcome::Ignored,
        };
        for (i, &ac) in AccentColor::ALL.iter().enumerate() {
            if Self::swatch_rect(ctx.bounds, i).contains(pos) {
                let mut cb = {
                    let mut m = self.model.borrow_mut();
                    m.accent = ac;
                    m.on_select_accent.take()
                };
                if let Some(ref mut f) = cb {
                    f(ac);
                }
                self.model.borrow_mut().on_select_accent = cb;
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                return EventOutcome::StopPropagation;
            }
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::List, "Accent Color", bounds);
        n.focused = state.focused;
        n.value_text = Some(self.model.borrow().accent.as_str().to_owned());
        Some(n)
    }
}

/// 4 rounded Horizon/Prism wallpaper thumbnails with active checkmark badge + `More…`.
pub struct WallpaperPickerComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
    thumbs: [Vec<u8>; 4],
}

impl WallpaperPickerComponent {
    pub fn new(model: Rc<RefCell<SettingsUiModel>>) -> Self {
        Self {
            model,
            thumbs: [
                render_wallpaper_rgba(0, 128, 84),
                render_wallpaper_rgba(1, 128, 84),
                render_wallpaper_rgba(2, 128, 84),
                render_wallpaper_rgba(3, 128, 84),
            ],
        }
    }

    fn tile_rect(bounds: Rect, idx: usize) -> Rect {
        let gap = if bounds.width >= 300 { 7i32 } else { 5i32 };
        let w = ((bounds.width as i32 - gap * 4).max(180) / 5).clamp(36, 78) as u32;
        let h = if bounds.width >= 300 { 46u32 } else { 38u32 };
        Rect::new(bounds.x + idx as i32 * (w as i32 + gap), bounds.y + 2, w, h)
    }
}

impl Component for WallpaperPickerComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w.min(420), 62)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let active = self.model.borrow().wallpaper_id.min(3);
        for i in 0..4usize {
            let r = Self::tile_rect(bounds, i);
            let is_on = i as u8 == active;
            painter.draw_image_rgba(r, 128, 84, &self.thumbs[i]);
            painter.fill_rounded_rect(
                r,
                8.0,
                c.surface.canvas.with_alpha(0),
                Some(if is_on {
                    c.accent.primary
                } else {
                    c.border.subtle
                }),
            );
            if is_on {
                let badge = Rect::new(r.right() - 18, r.bottom() - 18, 15, 15);
                painter.fill_rounded_rect(badge, 7.5, c.accent.primary, None);
                painter.draw_icon(
                    Rect::new(badge.x + 2, badge.y + 2, 11, 11),
                    IconName::Check,
                    IconVariant::Outline,
                    c.accent.foreground,
                );
            }
            painter.draw_text(
                r.x,
                r.bottom() + 3,
                WALLPAPER_NAMES[i],
                c.text.secondary,
                FontFace::Sans,
                9.0,
                Some(r.width.saturating_sub(2)),
            );
        }
        // 5th tile: More…
        let mr = Self::tile_rect(bounds, 4);
        painter.fill_rounded_rect(mr, 8.0, c.surface.control, Some(c.border.subtle));
        painter.draw_icon(
            Rect::new(mr.x + (mr.width as i32 - 14) / 2, mr.y + 8, 14, 14),
            IconName::ImageFile,
            IconVariant::Outline,
            c.text.secondary,
        );
        painter.draw_text_centered(
            Rect::new(mr.x, mr.y + 24, mr.width, 14),
            "More…",
            c.text.secondary,
            FontFace::Sans,
            9.0,
        );
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let pos = match event {
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => *pos,
            _ => return EventOutcome::Ignored,
        };
        for i in 0..4usize {
            if Self::tile_rect(ctx.bounds, i).contains(pos) {
                let mut cb = {
                    let mut m = self.model.borrow_mut();
                    m.wallpaper_id = i as u8;
                    m.on_select_wallpaper.take()
                };
                if let Some(ref mut f) = cb {
                    f(i as u8);
                }
                self.model.borrow_mut().on_select_wallpaper = cb;
                ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
                ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                return EventOutcome::StopPropagation;
            }
        }
        if Self::tile_rect(ctx.bounds, 4).contains(pos) {
            ctx.emit_command(CommandId::new(CMD_WALLPAPER_MORE));
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::List, "Wallpaper Picker", bounds);
        n.focused = state.focused;
        n.value_text =
            Some(WALLPAPER_NAMES[self.model.borrow().wallpaper_id.min(3) as usize].into());
        Some(n)
    }
}

/// Live miniature desktop preview reflecting wallpaper, theme, accent,
/// blur/opacity, and the **single** floating Dock at `Bottom`/`Left`/`Right`.
pub struct DesktopPreviewComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
    wallpapers: [Vec<u8>; 4],
}

impl DesktopPreviewComponent {
    pub fn new(model: Rc<RefCell<SettingsUiModel>>) -> Self {
        Self {
            model,
            wallpapers: [
                render_wallpaper_rgba(0, 384, 208),
                render_wallpaper_rgba(1, 384, 208),
                render_wallpaper_rgba(2, 384, 208),
                render_wallpaper_rgba(3, 384, 208),
            ],
        }
    }
}

impl Component for DesktopPreviewComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let policy = env.responsive_policy(Size::new(c.max_w, c.max_h.max(120)));
        MeasureResult::new(
            c.max_w.min(policy.preview_max_width_px),
            policy.preview_max_height_px.min(186),
        )
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let m = self.model.borrow();
        let wp = m.wallpaper_id.min(3) as usize;
        let dark = match m.theme_pref {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::Auto => painter.theme().mode() == ThemeMode::Dark,
        };
        let glass_a = ((m.glass_opacity_pct as u16 * 210) / 100).clamp(32, 230) as u8;
        let acc = m.accent.color(if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        });

        if let Some(ref custom) = m.custom_wallpaper_preview {
            painter.draw_image_rgba(bounds, 384, 208, custom);
        } else {
            painter.draw_image_rgba(bounds, 384, 208, &self.wallpapers[wp]);
        }
        painter.fill_rounded_rect(
            bounds,
            12.0,
            c.surface.canvas.with_alpha(0),
            Some(c.border.strong),
        );

        // Mini top system bar with DLDesktop emblem, clock, and status glyph.
        let bar = Rect::new(
            bounds.x + 1,
            bounds.y + 1,
            bounds.width.saturating_sub(2),
            18,
        );
        painter.fill_rect(bar, c.surface.dock.with_alpha(glass_a.max(82)));
        painter.draw_icon(
            Rect::new(bar.x + 6, bar.y + 4, 10, 10),
            IconName::Graphics,
            IconVariant::Outline,
            acc,
        );
        painter.draw_text(
            bar.x + 20,
            bar.y + 3,
            "DLDesktop",
            c.text.primary,
            FontFace::SansBold,
            9.0,
            Some(80),
        );
        painter.draw_icon(
            Rect::new(bar.right() - 62, bar.y + 4, 10, 10),
            IconName::Wifi,
            IconVariant::Outline,
            c.text.secondary,
        );
        painter.draw_text(
            bar.right() - 46,
            bar.y + 3,
            "10:24",
            c.text.primary,
            FontFace::Mono,
            9.0,
            Some(40),
        );

        // Mini translucent HLG floating window chrome honoring user's Left/Right control side.
        let win_w = bounds.width.saturating_sub(76).max(110);
        let win_h = bounds.height.saturating_sub(68).max(58);
        let win_r = Rect::new(
            bounds.x + (bounds.width as i32 - win_w as i32) / 2,
            bounds.y + 28,
            win_w,
            win_h,
        );
        let win_fill = if dark {
            c.surface.elevated.with_alpha(glass_a.max(108))
        } else {
            c.surface.card.with_alpha(glass_a.max(138))
        };
        painter.fill_rounded_rect(win_r, 9.0, win_fill, Some(c.border.strong));
        painter.fill_rect(
            Rect::new(win_r.x + 6, win_r.y + 18, win_r.width.saturating_sub(12), 1),
            c.border.subtle,
        );
        // Single rounded-square pill HLG control group (never both sides, no colored dots).
        let pill_sz = 7u32;
        let pill_y = win_r.y + 6;
        let pills_x = if m.titlebar_buttons_right {
            [win_r.right() - 14, win_r.right() - 24, win_r.right() - 34]
        } else {
            [win_r.x + 8, win_r.x + 18, win_r.x + 28]
        };
        for (idx, px) in pills_x.into_iter().enumerate() {
            let fill = if idx == 0 {
                c.status.error.with_alpha(220)
            } else {
                c.text.tertiary.with_alpha(if dark { 95 } else { 115 })
            };
            painter.fill_rounded_rect(Rect::new(px, pill_y, pill_sz, pill_sz), 2.5, fill, None);
        }
        // Mini sidebar + content card demonstrating live theme & accent color.
        let sb_w = (win_r.width / 4).clamp(28, 62);
        let body_y = win_r.y + 23;
        let body_h = win_r.height.saturating_sub(28);
        painter.fill_rounded_rect(
            Rect::new(win_r.x + 6, body_y, sb_w, body_h),
            5.0,
            c.surface.sidebar.with_alpha(glass_a.max(100)),
            None,
        );
        painter.fill_rounded_rect(
            Rect::new(win_r.x + 9, body_y + 5, sb_w.saturating_sub(6), 7),
            3.0,
            acc,
            None,
        );
        let cx = win_r.x + 12 + sb_w as i32;
        let cw = win_r.width.saturating_sub(sb_w + 18);
        painter.fill_rounded_rect(
            Rect::new(cx, body_y + 2, cw, 12),
            4.0,
            acc.with_alpha(if dark { 195 } else { 220 }),
            None,
        );
        painter.fill_rounded_rect(
            Rect::new(cx, body_y + 20, cw, body_h.saturating_sub(22)),
            5.0,
            c.surface.elevated.with_alpha(if dark { 155 } else { 196 }),
            Some(c.border.subtle),
        );

        // ONE single floating Dock dynamically positioned at Bottom / Left / Right (upright icons!)
        let icons = [
            IconName::Folder,
            IconName::Terminal,
            IconName::Document,
            IconName::Settings,
            IconName::Trash,
        ];
        if !m.dock_auto_hide {
            match m.dock_position {
                DockPosition::Bottom => {
                    let dw = 136u32.min(bounds.width.saturating_sub(24));
                    let dr = Rect::new(
                        bounds.x + (bounds.width as i32 - dw as i32) / 2,
                        bounds.bottom() - 28,
                        dw,
                        22,
                    );
                    painter.fill_rounded_rect(
                        dr,
                        10.0,
                        c.surface.dock.with_alpha(glass_a.max(96)),
                        Some(c.border.strong),
                    );
                    let step = dw as i32 / 5;
                    for (i, ic) in icons.iter().enumerate() {
                        painter.draw_icon(
                            Rect::new(dr.x + 6 + i as i32 * step, dr.y + 3, 13, 13),
                            *ic,
                            IconVariant::Outline,
                            if i == 3 { acc } else { c.text.primary },
                        );
                        if i == 3 {
                            painter.fill_rounded_rect(
                                Rect::new(dr.x + 11 + i as i32 * step, dr.bottom() - 4, 3, 2),
                                1.0,
                                acc,
                                None,
                            );
                        }
                    }
                }
                DockPosition::Left | DockPosition::Right => {
                    let dx = if m.dock_position == DockPosition::Left {
                        bounds.x + 6
                    } else {
                        bounds.right() - 28
                    };
                    let dh = 112u32.min(bounds.height.saturating_sub(36));
                    let dr = Rect::new(
                        dx,
                        bounds.y + (bounds.height as i32 - dh as i32) / 2 + 6,
                        22,
                        dh,
                    );
                    painter.fill_rounded_rect(
                        dr,
                        10.0,
                        c.surface.dock.with_alpha(glass_a),
                        Some(c.border.strong),
                    );
                    let step = dh as i32 / 5;
                    for (i, ic) in icons.iter().enumerate() {
                        painter.draw_icon(
                            Rect::new(dr.x + 4, dr.y + 6 + i as i32 * step, 14, 14),
                            *ic,
                            IconVariant::Outline,
                            if i == 3 { acc } else { c.text.primary },
                        );
                    }
                }
            }
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let m = self.model.borrow();
        let mut n = A11yNode::new(id.raw(), A11yRole::Card, "Desktop Preview", bounds);
        n.description = Some(format!(
            "Wallpaper {}, Dock {}",
            WALLPAPER_NAMES[m.wallpaper_id.min(3) as usize],
            m.dock_position.as_str()
        ));
        Some(n)
    }
}

/// Live square frosted optical-glass preview tile showing independent
/// `glass_blur_pct` (`0..=100%`) and `glass_opacity_pct` (`0..=100%`).
pub struct GlassPreviewTileComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
}

impl Component for GlassPreviewTileComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(c.max_w.min(86), 86)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let c = painter.theme().resolved().colors;
        let m = self.model.borrow();
        let dark = match m.theme_pref {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::Auto => painter.theme().mode() == ThemeMode::Dark,
        };
        let rgba = if let Some(ref custom) = m.custom_wallpaper_tile {
            render_glass_sample_from_rgba(
                custom,
                m.blur_enabled,
                m.glass_blur_pct,
                m.glass_opacity_pct,
                dark,
                96,
                96,
            )
        } else {
            render_glass_sample_rgba(
                m.wallpaper_id,
                m.blur_enabled,
                m.glass_blur_pct,
                m.glass_opacity_pct,
                dark,
                96,
                96,
            )
        };
        painter.draw_image_rgba(bounds, 96, 96, &rgba);
        painter.fill_rounded_rect(
            bounds,
            10.0,
            c.surface.canvas.with_alpha(0),
            Some(c.border.strong),
        );
        let pill_w = 68u32.min(bounds.width.saturating_sub(10));
        let pill = Rect::new(
            bounds.x + (bounds.width as i32 - pill_w as i32) / 2,
            bounds.bottom() - 24,
            pill_w,
            18,
        );
        painter.fill_rounded_rect(
            pill,
            9.0,
            c.surface.elevated.with_alpha(210),
            Some(c.border.subtle),
        );
        painter.draw_text(
            pill.x + 6,
            pill.y + 3,
            &format!(
                "{}% · {}%",
                if m.blur_enabled { m.glass_blur_pct } else { 0 },
                m.glass_opacity_pct
            ),
            c.text.primary,
            FontFace::SansBold,
            9.0,
            Some(pill.width.saturating_sub(8)),
        );
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let m = self.model.borrow();
        let mut n = A11yNode::new(id.raw(), A11yRole::Card, "Optical Glass Preview", bounds);
        n.description = Some(format!(
            "Blur {}%, Opacity {}%",
            m.glass_blur_pct, m.glass_opacity_pct
        ));
        Some(n)
    }
}

/// Integrated HLG live search-results panel (never a separate window).
/// Displays matching individual settings with parent category, description, and
/// live current value, plus keyboard navigation (`Up`/`Down`/`Enter`/`Escape`).
pub struct SearchResultsOverlayComponent {
    pub model: Rc<RefCell<SettingsUiModel>>,
}

impl SearchResultsOverlayComponent {
    const ROW_H: i32 = 44;

    fn visible_count(m: &SettingsUiModel) -> usize {
        m.search_results.len().min(6)
    }
}

impl Component for SearchResultsOverlayComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        c: LayoutConstraints,
        _: &[MeasureResult],
        _: &Environment,
    ) -> MeasureResult {
        let m = self.model.borrow();
        let rows = Self::visible_count(&m).max(1) as i32;
        MeasureResult::new(c.max_w, (rows * Self::ROW_H + 12) as u32)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _: &Environment,
    ) {
        let c = painter.theme().resolved().colors;
        let m = self.model.borrow();
        let border = if state.focused {
            c.accent.primary
        } else {
            c.border.strong
        };
        painter.fill_rounded_rect(bounds, 12.0, c.surface.elevated, Some(border));

        if m.search_results.is_empty() {
            painter.draw_text(
                bounds.x + 14,
                bounds.y + 18,
                &format!("No settings matched \"{}\"", m.search_query.trim()),
                c.text.tertiary,
                FontFace::Sans,
                12.0,
                Some(bounds.width.saturating_sub(28)),
            );
            return;
        }

        let count = Self::visible_count(&m);
        for (i, res) in m.search_results.iter().take(count).enumerate() {
            let ry = bounds.y + 6 + i as i32 * Self::ROW_H;
            let row = Rect::new(
                bounds.x + 6,
                ry,
                bounds.width.saturating_sub(12),
                (Self::ROW_H - 2) as u32,
            );
            let sel = i == m.search_selected_idx;
            if sel {
                painter.fill_rounded_rect(row, 8.0, c.accent.soft, Some(c.accent.primary));
            }
            painter.draw_icon(
                Rect::new(row.x + 10, row.y + (row.height as i32 - 16) / 2, 16, 16),
                res.category.icon(),
                IconVariant::Outline,
                if sel {
                    c.accent.primary
                } else {
                    c.text.secondary
                },
            );
            let val_w = if res.current_value.is_empty() {
                0
            } else {
                96u32
            };
            let text_w = row.width.saturating_sub(42 + val_w);
            painter.draw_text(
                row.x + 34,
                row.y + 6,
                &format!("{}  ·  {}", res.label, res.category.label()),
                if sel { c.accent.ink } else { c.text.primary },
                FontFace::SansBold,
                12.0,
                Some(text_w),
            );
            painter.draw_text(
                row.x + 34,
                row.y + 23,
                res.description,
                c.text.tertiary,
                FontFace::Sans,
                10.0,
                Some(text_w),
            );
            if !res.current_value.is_empty() {
                painter.draw_text(
                    row.right() - val_w as i32 + 4,
                    row.y + 14,
                    &res.current_value,
                    if sel {
                        c.accent.primary
                    } else {
                        c.text.secondary
                    },
                    FontFace::Mono,
                    10.5,
                    Some(val_w.saturating_sub(10)),
                );
            }
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        match event {
            UiEvent::PointerMove { pos, .. } => {
                let rel_y = pos.y - (ctx.bounds.y + 6);
                if rel_y >= 0 {
                    let idx = (rel_y / Self::ROW_H) as usize;
                    let mut m = self.model.borrow_mut();
                    let count = Self::visible_count(&m);
                    if idx < count && m.search_selected_idx != idx {
                        m.search_selected_idx = idx;
                        ctx.request_repaint();
                    }
                }
                EventOutcome::Ignored
            }
            UiEvent::PointerDown {
                pos,
                button: PointerButton::Primary,
                ..
            }
            | UiEvent::TouchDown { pos, .. } => {
                let rel_y = pos.y - (ctx.bounds.y + 6);
                if rel_y >= 0 {
                    let idx = (rel_y / Self::ROW_H) as usize;
                    let picked = {
                        let m = self.model.borrow();
                        m.search_results
                            .get(idx)
                            .filter(|_| idx < Self::visible_count(&m))
                            .cloned()
                    };
                    if let Some(res) = picked {
                        let mut cb = self.model.borrow_mut().on_select_search_result.take();
                        if let Some(ref mut f) = cb {
                            f(res);
                        }
                        self.model.borrow_mut().on_select_search_result = cb;
                        ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                        return EventOutcome::StopPropagation;
                    }
                }
                EventOutcome::Ignored
            }
            UiEvent::KeyDown { keycode: code, .. } => match *code {
                keycode::DOWN => {
                    let mut m = self.model.borrow_mut();
                    let count = Self::visible_count(&m);
                    if count > 0 {
                        m.search_selected_idx = (m.search_selected_idx + 1).min(count - 1);
                        ctx.request_repaint();
                    }
                    EventOutcome::StopPropagation
                }
                keycode::UP => {
                    let mut m = self.model.borrow_mut();
                    m.search_selected_idx = m.search_selected_idx.saturating_sub(1);
                    ctx.request_repaint();
                    EventOutcome::StopPropagation
                }
                keycode::ENTER => {
                    let picked = {
                        let m = self.model.borrow();
                        m.search_results.get(m.search_selected_idx).cloned()
                    };
                    if let Some(res) = picked {
                        let mut cb = self.model.borrow_mut().on_select_search_result.take();
                        if let Some(ref mut f) = cb {
                            f(res);
                        }
                        self.model.borrow_mut().on_select_search_result = cb;
                        ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                        return EventOutcome::StopPropagation;
                    }
                    EventOutcome::Ignored
                }
                keycode::ESC => {
                    let mut m = self.model.borrow_mut();
                    m.search_open = false;
                    ctx.emit_command(CommandId::new(CMD_SYNC_UI));
                    EventOutcome::StopPropagation
                }
                _ => EventOutcome::Ignored,
            },
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let m = self.model.borrow();
        let mut n = A11yNode::new(id.raw(), A11yRole::List, "Search Results", bounds);
        n.focused = state.focused;
        n.description = Some(format!("{} matching settings", m.search_results.len()));
        Some(n)
    }
}

/// Ensures `Point` stays imported cleanly for `UiEvent` matching in tests/helpers.
#[allow(dead_code)]
fn _point_check(_: Point) {}
