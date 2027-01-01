// SPDX-License-Identifier: MIT OR Apache-2.0
//! Foundational Horizon Glass control types and deprecated immediate-mode
//! `draw_*` helpers. Prefer retained `dl_kit::components::*` for all UI code.

use dl_core::{ColorRgba, Rect};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

use crate::theme::KitTheme;
use crate::widgets::{sr, HitEntry, WidgetState};

pub use dl_design::ButtonSize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Tertiary,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Unchecked,
    Checked,
    Indeterminate,
}

impl CheckState {
    pub fn toggle(self) -> Self {
        match self {
            Self::Checked => Self::Unchecked,
            Self::Unchecked | Self::Indeterminate => Self::Checked,
        }
    }
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ButtonComponent instead."
)]
pub fn draw_button_variant(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    icon: Option<BootstrapIcon>,
    variant: ButtonVariant,
    loading: bool,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let (bg, fg, border) = match variant {
        ButtonVariant::Primary => {
            let b = if state.pressed {
                theme
                    .resolved()
                    .colors
                    .accent
                    .primary
                    .scale_brightness(0.84)
            } else {
                theme.resolved().colors.accent.primary
            };
            (b, dl_design::adaptive_ink(b), None)
        }
        ButtonVariant::Secondary => (
            if state.pressed || state.hovered {
                theme.control_hover()
            } else {
                theme.control_bg()
            },
            theme.resolved().colors.text.primary,
            Some(theme.divider()),
        ),
        ButtonVariant::Tertiary => (
            if state.pressed || state.hovered {
                theme.control_bg()
            } else {
                ColorRgba::rgba(0, 0, 0, 0)
            },
            theme.resolved().colors.accent.primary,
            None,
        ),
        ButtonVariant::Ghost => (
            if state.pressed || state.hovered {
                theme.control_bg()
            } else {
                ColorRgba::rgba(0, 0, 0, 0)
            },
            theme.resolved().colors.text.primary,
            None,
        ),
        ButtonVariant::Destructive => {
            let red = theme.resolved().colors.status.error;
            let b = if state.pressed {
                red.scale_brightness(0.84)
            } else {
                red
            };
            (b, dl_design::adaptive_ink(b), None)
        }
    };
    let bg = if state.disabled {
        bg.with_alpha(bg.a / 2)
    } else {
        bg
    };
    let fg = if state.disabled {
        theme.resolved().colors.text.tertiary
    } else {
        fg
    };
    let border = if state.focused {
        Some(theme.resolved().colors.accent.primary)
    } else {
        border
    };
    if bg.a > 0 || border.is_some() {
        canvas.fill_rounded_rect(sr(rect, s), 9.0 * sf, bg, border);
    }
    let display = if loading { "Loading..." } else { label };
    let face = if matches!(variant, ButtonVariant::Primary | ButtonVariant::Destructive) {
        FontFace::SansBold
    } else {
        FontFace::Sans
    };
    if let Some(ic) = icon.filter(|_| !loading) {
        let id = 14u32;
        let ix = rect.x + 11;
        let iy = rect.y + ((rect.height.saturating_sub(id)) / 2) as i32;
        crate::icon_system::draw_bootstrap_compat(canvas, sr(Rect::new(ix, iy, id, id), s), ic, fg);
        let atlas = FontAtlas::for_face(face);
        let ty = atlas.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
        canvas.draw_text_ttf(
            (ix + id as i32 + 7) * s,
            ty,
            display,
            fg,
            face,
            12.5 * sf,
            Some(rect.width.saturating_sub(id + 26) * s as u32),
        );
    } else {
        canvas.draw_text_ttf_centered(sr(rect, s), display, fg, face, 12.5 * sf, false);
    }
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::ButtonComponent instead."
)]
pub fn draw_icon_button(
    canvas: &mut Canvas,
    rect: Rect,
    icon: BootstrapIcon,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let bg = if state.active {
        theme.resolved().colors.accent.primary
    } else if state.pressed || state.hovered {
        theme.control_hover()
    } else {
        theme.control_bg()
    };
    let fg = if state.active {
        theme.resolved().colors.accent.foreground
    } else if state.disabled {
        theme.resolved().colors.text.tertiary
    } else {
        theme.resolved().colors.text.primary
    };
    let border = if state.focused {
        Some(theme.resolved().colors.accent.primary)
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(sr(rect, s), 9.0 * sf, bg, border);
    let id = (rect.width.min(rect.height) * 52 / 100).clamp(12, 22);
    let ix = rect.x + ((rect.width.saturating_sub(id)) / 2) as i32;
    let iy = rect.y + ((rect.height.saturating_sub(id)) / 2) as i32;
    crate::icon_system::draw_bootstrap_compat(canvas, sr(Rect::new(ix, iy, id, id), s), icon, fg);
}

/// Split button returning `(primary_rect, dropdown_rect)`.
#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SplitButtonComponent instead."
)]
pub fn draw_split_button(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    variant: ButtonVariant,
    theme: &KitTheme,
) -> (Rect, Rect) {
    let drop_w = 28u32.min(rect.width / 3);
    let main_r = Rect::new(
        rect.x,
        rect.y,
        rect.width.saturating_sub(drop_w + 1),
        rect.height,
    );
    let drop_r = Rect::new(main_r.right() + 1, rect.y, drop_w, rect.height);
    draw_button_variant(
        canvas,
        main_r,
        label,
        None,
        variant,
        false,
        WidgetState::default(),
        theme,
    );
    draw_icon_button(
        canvas,
        drop_r,
        BootstrapIcon::ChevronRight,
        WidgetState::default(),
        theme,
    );
    (main_r, drop_r)
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SegmentedControlComponent instead."
)]
pub fn draw_segmented_control(
    canvas: &mut Canvas,
    rect: Rect,
    labels: &[&str],
    active: usize,
    theme: &KitTheme,
) -> Vec<HitEntry<usize>> {
    crate::widgets::draw_tabs(canvas, rect, labels, active, theme)
}

#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::CheckboxComponent instead."
)]
pub fn draw_checkbox_tristate(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    check_state: CheckState,
    state: WidgetState,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let box_d = 20u32;
    let bx = rect.x + 2;
    let by = rect.y + ((rect.height.saturating_sub(box_d)) / 2) as i32;
    let active = !matches!(check_state, CheckState::Unchecked);
    let fill = if active {
        theme.resolved().colors.accent.primary
    } else {
        theme.control_bg()
    };
    let border = if state.focused {
        Some(theme.resolved().colors.accent.primary)
    } else if active {
        None
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(
        sr(Rect::new(bx, by, box_d, box_d), s),
        6.0 * sf,
        fill,
        border,
    );
    match check_state {
        CheckState::Checked => crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(bx + 3, by + 3, 14, 14), s),
            BootstrapIcon::Check,
            theme.resolved().colors.accent.foreground,
        ),
        CheckState::Indeterminate => crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(Rect::new(bx + 3, by + 3, 14, 14), s),
            BootstrapIcon::Dash,
            theme.resolved().colors.accent.foreground,
        ),
        CheckState::Unchecked => {}
    }
    let sans = FontAtlas::for_face(FontFace::Sans);
    let ly = sans.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
    canvas.draw_text_ttf(
        (bx + box_d as i32 + 10) * s,
        ly,
        label,
        if state.disabled {
            theme.resolved().colors.text.tertiary
        } else {
            theme.resolved().colors.text.primary
        },
        FontFace::Sans,
        12.5 * sf,
        Some(rect.width.saturating_sub(box_d + 16) * s as u32),
    );
}

#[allow(deprecated)]
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SwitchComponent instead."
)]
pub fn draw_switch_row(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    description: Option<&str>,
    on: bool,
    theme: &KitTheme,
) -> Rect {
    let s = theme.scale();
    let sf = s as f32;
    let sw_w = 42u32;
    let sw_h = 24u32;
    let sw_r = Rect::new(
        rect.right() - sw_w as i32,
        rect.y + ((rect.height.saturating_sub(sw_h)) / 2) as i32,
        sw_w,
        sw_h,
    );
    let text_w = rect.width.saturating_sub(sw_w + 16);
    if let Some(desc) = description {
        canvas.draw_text_ttf(
            rect.x * s,
            (rect.y + 5) * s,
            label,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            12.5 * sf,
            Some(text_w * s as u32),
        );
        canvas.draw_text_ttf(
            rect.x * s,
            (rect.y + 23) * s,
            desc,
            theme.resolved().colors.text.secondary,
            FontFace::Sans,
            11.0 * sf,
            Some(text_w * s as u32),
        );
    } else {
        let atlas = FontAtlas::for_face(FontFace::SansBold);
        let ty = atlas.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
        canvas.draw_text_ttf(
            rect.x * s,
            ty,
            label,
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            12.5 * sf,
            Some(text_w * s as u32),
        );
    }
    crate::widgets::draw_switch(canvas, sw_r, on, theme);
    sw_r
}

/// Range slider (`start..=end` normalized `0.0..=1.0`).
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SliderComponent instead."
)]
pub fn draw_range_slider(
    canvas: &mut Canvas,
    track_area: Rect,
    start: f32,
    end: f32,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let a = start.clamp(0.0, 1.0);
    let b = end.clamp(a, 1.0);
    let th = 4u32;
    let ty = track_area.y + ((track_area.height.saturating_sub(th)) / 2) as i32;
    canvas.fill_rounded_rect(
        sr(Rect::new(track_area.x, ty, track_area.width, th), s),
        2.0 * sf,
        theme.track_off(),
        None,
    );
    let x0 = track_area.x + (track_area.width as f32 * a).round() as i32;
    let x1 = track_area.x + (track_area.width as f32 * b).round() as i32;
    let w = (x1 - x0).max(2) as u32;
    canvas.fill_rounded_rect(
        sr(Rect::new(x0, ty, w, th), s),
        2.0 * sf,
        theme.resolved().colors.accent.primary,
        None,
    );
    let kd = 14u32;
    let ky = track_area.y + ((track_area.height.saturating_sub(kd)) / 2) as i32;
    for kx in [x0 - (kd / 2) as i32, x1 - (kd / 2) as i32] {
        canvas.fill_rounded_rect(
            sr(Rect::new(kx, ky, kd, kd), s),
            kd as f32 * 0.5 * sf,
            ColorRgba::rgb(255, 255, 255),
            Some(ColorRgba::rgba(0, 0, 0, 38)),
        );
    }
}

/// Numeric stepper state (`value`, `min`, `max`, `step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepperState {
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

impl StepperState {
    pub fn increment(&mut self) {
        self.value = self.value.saturating_add(self.step.max(1)).min(self.max);
    }

    pub fn decrement(&mut self) {
        self.value = self.value.saturating_sub(self.step.max(1)).max(self.min);
    }

    pub fn draw(&self, canvas: &mut Canvas, rect: Rect, theme: &KitTheme) -> (Rect, Rect) {
        let s = theme.scale();
        let sf = s as f32;
        canvas.fill_rounded_rect(
            sr(rect, s),
            9.0 * sf,
            theme.control_bg(),
            Some(theme.divider()),
        );
        let btn_w = 32u32.min(rect.width / 3);
        let dec = Rect::new(rect.x, rect.y, btn_w, rect.height);
        let inc = Rect::new(rect.right() - btn_w as i32, rect.y, btn_w, rect.height);
        let mid = Rect::new(
            dec.right(),
            rect.y,
            rect.width.saturating_sub(btn_w * 2),
            rect.height,
        );
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(
                Rect::new(dec.x + 9, dec.y + (dec.height as i32 - 14) / 2, 14, 14),
                s,
            ),
            BootstrapIcon::Dash,
            theme.resolved().colors.text.primary,
        );
        crate::icon_system::draw_bootstrap_compat(
            canvas,
            sr(
                Rect::new(inc.x + 9, inc.y + (inc.height as i32 - 14) / 2, 14, 14),
                s,
            ),
            BootstrapIcon::Plus,
            theme.resolved().colors.text.primary,
        );
        canvas.draw_text_ttf_centered(
            sr(mid, s),
            &self.value.to_string(),
            theme.resolved().colors.text.primary,
            FontFace::SansBold,
            12.5 * sf,
            false,
        );
        (dec, inc)
    }
}

/// Hold-to-confirm safety control for destructive touch actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldToConfirm {
    pub hold_ms: u32,
    pub required_ms: u32,
    pub confirmed: bool,
}

impl HoldToConfirm {
    pub const fn new(required_ms: u32) -> Self {
        Self {
            hold_ms: 0,
            required_ms: if required_ms == 0 { 600 } else { required_ms },
            confirmed: false,
        }
    }

    pub fn advance(&mut self, delta_ms: u32, holding: bool) -> bool {
        if !holding {
            self.hold_ms = 0;
            self.confirmed = false;
            return false;
        }
        self.hold_ms = self.hold_ms.saturating_add(delta_ms).min(self.required_ms);
        self.confirmed = self.hold_ms >= self.required_ms;
        self.confirmed
    }

    pub fn progress(&self) -> f32 {
        (self.hold_ms as f32 / self.required_ms as f32).clamp(0.0, 1.0)
    }
}

/// Select / dropdown closed pill renderer.
#[deprecated(
    since = "0.2.0",
    note = "Use retained dl_kit::components::SelectComponent instead."
)]
pub fn draw_select(
    canvas: &mut Canvas,
    rect: Rect,
    selected_label: &str,
    open: bool,
    theme: &KitTheme,
) {
    let s = theme.scale();
    let sf = s as f32;
    let border = if open {
        Some(theme.resolved().colors.accent.primary)
    } else {
        Some(theme.divider())
    };
    canvas.fill_rounded_rect(sr(rect, s), 9.0 * sf, theme.control_bg(), border);
    let sans = FontAtlas::for_face(FontFace::Sans);
    let ty = sans.centered_text_y(rect.y * s, rect.height * s as u32, 12.5 * sf);
    canvas.draw_text_ttf(
        (rect.x + 12) * s,
        ty,
        selected_label,
        theme.resolved().colors.text.primary,
        FontFace::Sans,
        12.5 * sf,
        Some(rect.width.saturating_sub(36) * s as u32),
    );
    crate::icon_system::draw_bootstrap_compat(
        canvas,
        sr(
            Rect::new(
                rect.right() - 22,
                rect.y + (rect.height as i32 - 12) / 2,
                12,
                12,
            ),
            s,
        ),
        BootstrapIcon::ChevronRight,
        theme.resolved().colors.text.secondary,
    );
}
