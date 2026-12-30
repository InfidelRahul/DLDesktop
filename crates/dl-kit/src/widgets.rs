// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deprecated immediate-mode widget drawing helpers retained solely for
//! backward compatibility with internal tests. New code must use the retained
//! `dl_kit::sdk` / `dl_kit::declarative` components (`dl_kit::components::*`).

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;

/// Minimum recommended touch hit target in logical pixels (Section 3 touch-first policy).
pub const RECOMMENDED_TOUCH_TARGET_PX: u32 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct WidgetState {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    pub disabled: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct HitEntry<A> {
    pub rect: Rect,
    pub action: A,
}

pub(crate) fn sr(r: Rect, s: i32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s as u32, r.height * s as u32)
}

#[deprecated(since = "0.2.0", note = "Use retained dl_kit::components::* instead.")]
pub fn draw_card(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    let dark = theme.mode() == dl_core::ThemeMode::Dark;
    let top = if dark {
        ColorRgba::rgba(255, 255, 255, 16)
    } else {
        ColorRgba::rgba(255, 255, 255, 232)
    };
    let bot = if dark {
        ColorRgba::rgba(255, 255, 255, 10)
    } else {
        ColorRgba::rgba(248, 250, 255, 224)
    };
    let border = ColorRgba::rgba(
        if dark { 255 } else { 18 },
        if dark { 255 } else { 22 },
        if dark { 255 } else { 40 },
        (theme.surface_card().border_alpha * 255.0).round() as u8,
    );
    canvas.fill_rounded_rect_gradient(sr(rect, s), radius * sf, top, bot, Some(border), None);
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ButtonComponent instead."
)]
pub fn draw_button(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    icon: Option<BootstrapIcon>,
    primary: bool,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let bg = if state.disabled {
        theme.control_bg().with_alpha(theme.control_bg().a / 2)
    } else if primary {
        if state.pressed {
            theme
                .resolved()
                .colors
                .accent
                .primary
                .scale_brightness(0.84)
        } else {
            theme.resolved().colors.accent.primary
        }
    } else if state.pressed || state.hovered {
        theme.control_hover()
    } else {
        theme.control_bg()
    };
    let border = if state.focused {
        Some(theme.resolved().colors.accent.primary)
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(sr(rect, s), 10.0 * sf, bg, border);
    let fg = if primary {
        theme.resolved().colors.accent.primary.on_color()
    } else if state.disabled {
        theme.resolved().colors.text.tertiary
    } else {
        theme.resolved().colors.text.primary
    };
    let face = if primary {
        FontFace::SansBold
    } else {
        FontFace::Sans
    };
    let atlas = FontAtlas::for_face(face);
    let px = 12.5 * sf;
    if let Some(ic) = icon {
        let icon_d = 14u32;
        let ix = rect.x + 12;
        let iy = rect.y + ((rect.height.saturating_sub(icon_d)) / 2) as i32;
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(ix, iy, icon_d, icon_d), s),
            ic,
            fg,
        );
        let ty = atlas.centered_text_y(rect.y * s, rect.height * s as u32, px);
        canvas.draw_text_ttf(
            (ix + icon_d as i32 + 7) * s,
            ty,
            label,
            fg,
            face,
            px,
            Some(rect.width.saturating_sub(icon_d + 28) * s as u32),
        );
    } else {
        canvas.draw_text_ttf_centered(sr(rect, s), label, fg, face, px, false);
    }
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SwitchComponent instead."
)]
pub fn draw_switch(canvas: &mut Canvas, rect: Rect, on: bool, theme: &KitTheme) {
    canvas.draw_toggle_switch(
        sr(rect, theme.scale()),
        on,
        theme.resolved().colors.accent.primary,
        theme.track_off(),
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SliderComponent instead."
)]
pub fn draw_slider(canvas: &mut Canvas, track_area: Rect, frac: f32, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    let th = 4u32;
    let ty = track_area.y + ((track_area.height.saturating_sub(th)) / 2) as i32;
    let track = Rect::new(track_area.x, ty, track_area.width, th);
    canvas.fill_rounded_rect(sr(track, s), 2.0 * sf, theme.track_off(), None);
    let fw = ((track_area.width as f32) * frac.clamp(0.0, 1.0)).round() as u32;
    if fw > 0 {
        canvas.fill_rounded_rect(
            sr(Rect::new(track.x, track.y, fw, th), s),
            2.0 * sf,
            theme.resolved().colors.accent.primary,
            None,
        );
    }
    let kd = 16u32;
    let kx =
        (track.x + fw as i32 - (kd / 2) as i32).clamp(track.x - 2, track.right() - kd as i32 + 2);
    let ky = track_area.y + ((track_area.height.saturating_sub(kd)) / 2) as i32;
    let knob = Rect::new(kx, ky, kd, kd);
    canvas.fill_rounded_rect_shadow(sr(knob, s), kd as f32 * 0.5 * sf, 4.0 * sf, s, 88);
    canvas.fill_rounded_rect(
        sr(knob, s),
        kd as f32 * 0.5 * sf,
        ColorRgba::rgb(255, 255, 255),
        Some(ColorRgba::rgba(0, 0, 0, 32)),
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::BadgeComponent instead."
)]
pub fn draw_badge(
    canvas: &mut Canvas,
    rect: Rect,
    icon: BootstrapIcon,
    color: ColorRgba,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    canvas.fill_rounded_rect(sr(rect, s), 7.0 * sf, color, None);
    let id = (rect.width.min(rect.height) * 58 / 100).max(12);
    let ix = rect.x + ((rect.width.saturating_sub(id)) / 2) as i32;
    let iy = rect.y + ((rect.height.saturating_sub(id)) / 2) as i32;
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(Rect::new(ix, iy, id, id), s),
        icon,
        color.on_color(),
    );
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ListItemComponent instead."
)]
pub fn draw_list_row(canvas: &mut Canvas, rect: Rect, key: &str, value: &str, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    draw_card(canvas, rect, 10.0, theme);
    let bold = FontAtlas::for_face(FontFace::SansBold);
    let sans = FontAtlas::for_face(FontFace::Sans);
    let ky = bold.centered_text_y(rect.y * s, rect.height * s as u32, 12.0 * sf);
    let vy = sans.centered_text_y(rect.y * s, rect.height * s as u32, 12.0 * sf);
    let key_w = (rect.width * 34 / 100).clamp(88, 160);
    canvas.draw_text_ttf(
        (rect.x + 14) * s,
        ky,
        key,
        theme.resolved().colors.text.secondary,
        FontFace::SansBold,
        12.0 * sf,
        Some(key_w * s as u32),
    );
    canvas.draw_text_ttf(
        (rect.x + 14 + key_w as i32 + 12) * s,
        vy,
        value,
        theme.resolved().colors.text.primary,
        FontFace::Sans,
        12.0 * sf,
        Some(rect.width.saturating_sub(key_w + 38) * s as u32),
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::CheckboxComponent instead."
)]
pub fn draw_checkbox(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    checked: bool,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let box_d = 20u32;
    let bx = rect.x + 2;
    let by = rect.y + ((rect.height.saturating_sub(box_d)) / 2) as i32;
    let box_r = Rect::new(bx, by, box_d, box_d);
    let fill = if checked {
        theme.resolved().colors.accent.primary
    } else {
        theme.control_bg()
    };
    let border = if state.focused {
        Some(theme.resolved().colors.accent.primary)
    } else if checked {
        None
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(sr(box_r, s), 6.0 * sf, fill, border);
    if checked {
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(bx + 3, by + 3, 14, 14), s),
            BootstrapIcon::Check,
            theme.resolved().colors.accent.primary.on_color(),
        );
    }
    let sans = FontAtlas::for_face(FontFace::Sans);
    let px = 12.5 * sf;
    let ly = sans.centered_text_y(rect.y * s, rect.height * s as u32, px);
    let fg = if state.disabled {
        theme.resolved().colors.text.tertiary
    } else {
        theme.resolved().colors.text.primary
    };
    canvas.draw_text_ttf(
        (bx + box_d as i32 + 10) * s,
        ly,
        label,
        fg,
        FontFace::Sans,
        px,
        Some(rect.width.saturating_sub(box_d + 16) * s as u32),
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::RadioGroupComponent instead."
)]
pub fn draw_radio(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    selected: bool,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let d = 20u32;
    let rx = rect.x + 2;
    let ry = rect.y + ((rect.height.saturating_sub(d)) / 2) as i32;
    let border = if selected || state.focused {
        Some(theme.resolved().colors.accent.primary)
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(
        sr(Rect::new(rx, ry, d, d), s),
        d as f32 * 0.5 * sf,
        theme.control_bg(),
        border,
    );
    if selected {
        let dot = 10u32;
        canvas.fill_rounded_rect(
            sr(Rect::new(rx + 5, ry + 5, dot, dot), s),
            dot as f32 * 0.5 * sf,
            theme.resolved().colors.accent.primary,
            None,
        );
    }
    let sans = FontAtlas::for_face(FontFace::Sans);
    let px = 12.5 * sf;
    let ly = sans.centered_text_y(rect.y * s, rect.height * s as u32, px);
    let fg = if state.disabled {
        theme.resolved().colors.text.tertiary
    } else {
        theme.resolved().colors.text.primary
    };
    canvas.draw_text_ttf(
        (rx + d as i32 + 10) * s,
        ly,
        label,
        fg,
        FontFace::Sans,
        px,
        Some(rect.width.saturating_sub(d + 16) * s as u32),
    );
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::TabBarComponent instead."
)]
pub fn draw_tabs(
    canvas: &mut Canvas,
    rect: Rect,
    labels: &[&str],
    active_idx: usize,
    theme: &KitTheme,
) -> Vec<HitEntry<usize>> {
    if labels.is_empty() {
        return Vec::new();
    }
    let s = theme.scale();
    let sf = s as f32;
    canvas.fill_rounded_rect(
        sr(rect, s),
        10.0 * sf,
        theme.control_bg(),
        Some(theme.divider()),
    );
    let pad = 3i32;
    let inner_w = rect.width.saturating_sub((pad * 2) as u32);
    let seg_w = inner_w / labels.len() as u32;
    let seg_h = rect.height.saturating_sub((pad * 2) as u32);
    let mut hits = Vec::with_capacity(labels.len());
    for (idx, label) in labels.iter().enumerate() {
        let sx = rect.x + pad + idx as i32 * seg_w as i32;
        let sw = if idx + 1 == labels.len() {
            (rect.right() - pad - sx).max(1) as u32
        } else {
            seg_w
        };
        let seg = Rect::new(sx, rect.y + pad, sw, seg_h);
        let active = idx == active_idx;
        if active {
            canvas.fill_rounded_rect(
                sr(seg, s),
                8.0 * sf,
                theme.resolved().colors.accent.primary,
                None,
            );
        }
        let fg = if active {
            theme.resolved().colors.accent.primary.on_color()
        } else {
            theme.resolved().colors.text.secondary
        };
        canvas.draw_text_ttf_centered(
            sr(seg, s),
            label,
            fg,
            if active {
                FontFace::SansBold
            } else {
                FontFace::Sans
            },
            12.0 * sf,
            false,
        );
        hits.push(HitEntry {
            rect: seg,
            action: idx,
        });
    }
    hits
}

/// Stateful single-line text input widget with character-safe cursor editing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    pub text: String,
    pub cursor: usize,
    pub placeholder: String,
    pub focused: bool,
}

impl TextField {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            placeholder: placeholder.into(),
            focused: false,
        }
    }

    pub fn set_text(&mut self, value: impl Into<String>) {
        self.text = value.into();
        self.cursor = self.text.chars().count();
    }

    pub fn insert_char(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        let byte_idx = self.char_to_byte(self.cursor);
        self.text.insert(byte_idx, ch);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor -= 1;
        let byte_idx = self.char_to_byte(self.cursor);
        self.text.remove(byte_idx);
    }

    pub fn delete(&mut self) {
        let len = self.text.chars().count();
        if self.cursor >= len {
            return;
        }
        let byte_idx = self.char_to_byte(self.cursor);
        self.text.remove(byte_idx);
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    fn char_to_byte(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(i, _)| i)
            .unwrap_or(self.text.len())
    }

    pub fn draw(&self, canvas: &mut Canvas, rect: Rect, theme: &KitTheme) {
        let s = theme.scale();
        let sf = s as f32;
        let border = if self.focused {
            Some(theme.resolved().colors.accent.primary)
        } else {
            Some(theme.divider())
        };
        canvas.fill_rounded_rect(sr(rect, s), 9.0 * sf, theme.control_bg(), border);
        let sans = FontAtlas::for_face(FontFace::Sans);
        let px = 12.5 * sf;
        let ty = sans.centered_text_y(rect.y * s, rect.height * s as u32, px);
        let (display, fg) = if self.text.is_empty() {
            (
                self.placeholder.as_str(),
                theme.resolved().colors.text.tertiary,
            )
        } else {
            (self.text.as_str(), theme.resolved().colors.text.primary)
        };
        let tx = (rect.x + 12) * s;
        canvas.draw_text_ttf(
            tx,
            ty,
            display,
            fg,
            FontFace::Sans,
            px,
            Some(rect.width.saturating_sub(24) * s as u32),
        );
        if self.focused {
            let prefix: String = self.text.chars().take(self.cursor).collect();
            let cx = tx + sans.measure_width(&prefix, px).ceil() as i32;
            let max_cx = (rect.right() - 10) * s;
            let ch = (rect.height.saturating_sub(14).max(12)) * s as u32;
            let cy = rect.y * s + ((rect.height * s as u32 - ch) / 2) as i32;
            canvas.fill_rect(
                Rect::new(cx.min(max_cx), cy, (2 * s).max(1) as u32, ch),
                theme.resolved().colors.accent.primary,
            );
        }
    }
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::PopoverComponent instead."
)]
pub fn draw_popover(canvas: &mut Canvas, rect: Rect, theme: &KitTheme) {
    let s = theme.scale();
    let sf = s as f32;
    canvas.fill_rounded_rect_shadow(sr(rect, s), 14.0 * sf, 12.0 * sf, s, 96);
    draw_card(canvas, rect, 14.0, theme);
}

/// Renders a modal confirmation dialog centered inside `viewport` and returns
/// `(dialog_rect, secondary_btn_rect, primary_btn_rect)`.
#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::DialogComponent instead."
)]
pub fn draw_dialog(
    canvas: &mut Canvas,
    viewport: Rect,
    title: &str,
    body: &str,
    secondary_label: &str,
    primary_label: &str,
    theme: &KitTheme,
) -> (Rect, Rect, Rect) {
    let s = theme.scale();
    let sf = s as f32;
    canvas.fill_rect(sr(viewport, s), ColorRgba::rgba(8, 10, 18, 132));
    let dw = viewport.width.saturating_sub(40).clamp(240, 380);
    let dh = 162u32.min(viewport.height.saturating_sub(40));
    let dx = viewport.x + ((viewport.width.saturating_sub(dw)) / 2) as i32;
    let dy = viewport.y + ((viewport.height.saturating_sub(dh)) / 2) as i32;
    let dialog = Rect::new(dx, dy, dw, dh);
    draw_popover(canvas, dialog, theme);

    canvas.draw_text_ttf(
        (dx + 20) * s,
        (dy + 20) * s,
        title,
        theme.resolved().colors.text.primary,
        FontFace::SansBold,
        15.0 * sf,
        Some(dw.saturating_sub(40) * s as u32),
    );
    canvas.draw_text_ttf(
        (dx + 20) * s,
        (dy + 52) * s,
        body,
        theme.resolved().colors.text.secondary,
        FontFace::Sans,
        12.5 * sf,
        Some(dw.saturating_sub(40) * s as u32),
    );

    let bw = ((dw.saturating_sub(52)) / 2).max(90);
    let by = dy + dh as i32 - 54;
    let sec = Rect::new(dx + 20, by, bw, 36);
    let pri = Rect::new(dx + 32 + bw as i32, by, bw, 36);
    draw_button(
        canvas,
        sec,
        secondary_label,
        None,
        false,
        WidgetState::default(),
        theme,
    );
    draw_button(
        canvas,
        pri,
        primary_label,
        None,
        true,
        WidgetState::default(),
        theme,
    );
    (dialog, sec, pri)
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use crate::a11y::{A11yNode, A11yRole};
    use crate::layout::{column_rects, grid_rects, row_rects, InsetsPx};
    use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, ThemeMode};
    use dl_ui::PixelFormat;

    #[test]
    fn layout_primitives_and_widgets_render_without_overflow() {
        let area = InsetsPx::all(12).apply(Rect::new(0, 0, 424, 324));
        assert_eq!(area, Rect::new(12, 12, 400, 300));
        let cols = row_rects(area, 2, 10);
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].width, 195);
        assert_eq!(cols[1].x, 217);
        let stacked = column_rects(area, &[48, 48], 8);
        assert_eq!(stacked[1].y, stacked[0].bottom() + 8);
        let grid = grid_rects(area, 2, 60, 8, 4);
        assert_eq!(grid.len(), 4);
        assert_eq!(grid[2].y, grid[0].bottom() + 8);

        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        let mut canvas = Canvas::new(424, 324, PixelFormat::Argb8888);
        draw_card(&mut canvas, stacked[0], 10.0, &theme);
        draw_button(
            &mut canvas,
            Rect::new(20, 20, 120, 40),
            "Open",
            Some(BootstrapIcon::Folder),
            true,
            WidgetState::default(),
            &theme,
        );
        draw_list_row(
            &mut canvas,
            Rect::new(20, 80, 360, 44),
            "Version",
            "0.2.0",
            &theme,
        );
        draw_slider(&mut canvas, Rect::new(20, 140, 200, 24), 0.65, &theme);
        draw_switch(&mut canvas, Rect::new(240, 140, 40, 22), true, &theme);
        draw_badge(
            &mut canvas,
            Rect::new(300, 140, 28, 28),
            BootstrapIcon::Cpu,
            theme.resolved().colors.accent.primary,
            &theme,
        );
        let non_zero = canvas
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] | p[1] | p[2] | p[3] != 0)
            .count();
        assert!(non_zero > 2000);

        let a11y = A11yNode::switch(1, "Blur", Rect::new(240, 140, 40, 22), true);
        assert_eq!(a11y.role, A11yRole::Switch);
        assert_eq!(a11y.checked, Some(true));
    }

    #[test]
    fn checkbox_radio_tabs_textfield_popover_and_dialog_work() {
        let theme = KitTheme::new(
            ThemeMode::Light,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        let mut canvas = Canvas::new(480, 360, PixelFormat::Argb8888);
        draw_checkbox(
            &mut canvas,
            Rect::new(16, 16, 180, 32),
            "Hidden",
            true,
            WidgetState::default(),
            &theme,
        );
        draw_radio(
            &mut canvas,
            Rect::new(16, 56, 180, 32),
            "Dark",
            false,
            WidgetState::default(),
            &theme,
        );
        let hits = draw_tabs(
            &mut canvas,
            Rect::new(16, 96, 300, 36),
            &["General", "Display", "About"],
            1,
            &theme,
        );
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[1].action, 1);

        let mut tf = TextField::new("Search...");
        tf.focused = true;
        tf.insert_char('h');
        tf.insert_char('i');
        tf.move_left();
        tf.insert_char('!');
        assert_eq!(tf.text, "h!i");
        tf.backspace();
        assert_eq!(tf.text, "hi");
        tf.delete();
        assert_eq!(tf.text, "h");
        tf.draw(&mut canvas, Rect::new(16, 144, 240, 36), &theme);
        tf.clear();
        assert!(tf.text.is_empty() && tf.cursor == 0);

        let (dlg, sec, pri) = draw_dialog(
            &mut canvas,
            Rect::new(0, 0, 480, 360),
            "Confirm",
            "Proceed with action?",
            "Cancel",
            "OK",
            &theme,
        );
        assert!(dlg.width >= 240 && sec.right() < pri.x);
        assert_eq!(
            A11yNode::checkbox(2, "Hidden", Rect::new(0, 0, 10, 10), true).role,
            A11yRole::Checkbox
        );
        assert_eq!(
            A11yNode::radio(3, "Dark", Rect::new(0, 0, 10, 10), false).role,
            A11yRole::Radio
        );
        assert_eq!(
            A11yNode::tab(4, "Display", Rect::new(0, 0, 10, 10), true).role,
            A11yRole::Tab
        );
        assert_eq!(
            A11yNode::text_input(5, "Search", Rect::new(0, 0, 10, 10), true).role,
            A11yRole::TextInput
        );
    }
}
