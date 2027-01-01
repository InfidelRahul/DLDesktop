// SPDX-License-Identifier: MIT OR Apache-2.0
//! High-level DLKit drawing context (`Painter`) built over `dl-ui::Canvas` and
//! `dl-graphics` (`DamageTracker`, `RenderMetrics`, Horizon Glass materials).

use std::collections::HashMap;

use dl_core::{phys_to_logical_f64, scale_120_rect, scale_120_to_phys_i32, ColorRgba, Point, Rect};
use dl_graphics::{DamageTracker, MaterialClass, MaterialParams, RenderMetrics};
use dl_ui::{BootstrapIcon, Canvas, FontAtlas, FontFace};

#[cfg(feature = "shaping")]
fn needs_shaping(text: &str, rtl: bool) -> bool {
    rtl || !text.is_ascii()
}

#[cfg(feature = "shaping")]
fn with_shared_shaper<R>(f: impl FnOnce(&mut dl_ui::text_engine::TextShaper) -> R) -> R {
    use std::cell::RefCell;
    thread_local! {
        static SHAPER: RefCell<dl_ui::text_engine::TextShaper> =
            RefCell::new(dl_ui::text_engine::TextShaper::with_system_fallbacks());
    }
    SHAPER.with(|s| f(&mut s.borrow_mut()))
}

/// Bounded text-width memoization cache eliminating repeated glyph scans.
#[derive(Clone, Debug, Default)]
pub struct TextLayoutCache {
    widths: HashMap<(u8, u16, String), f32>,
}

impl TextLayoutCache {
    pub fn measure_width(&mut self, text: &str, face: FontFace, px: f32) -> f32 {
        let key = (face as u8, (px * 10.0).round() as u16, text.to_owned());
        if let Some(&w) = self.widths.get(&key) {
            return w;
        }
        #[cfg(feature = "shaping")]
        let w = if needs_shaping(text, false) {
            with_shared_shaper(|sh| {
                if sh.font_count() > 0 {
                    sh.shape_line(text, px, None, &[]).total_advance_px
                } else {
                    FontAtlas::for_face(face).measure_width(text, px)
                }
            })
        } else {
            FontAtlas::for_face(face).measure_width(text, px)
        };
        #[cfg(not(feature = "shaping"))]
        let w = FontAtlas::for_face(face).measure_width(text, px);
        if self.widths.len() >= 1024 {
            self.widths.clear();
        }
        self.widths.insert(key, w);
        w
    }

    pub fn len(&self) -> usize {
        self.widths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.widths.is_empty()
    }
}

use crate::focus::draw_focus_ring;
use crate::icon_system::{
    draw_app_icon_direct, draw_bootstrap_compat, draw_glyph_cached, AppIconId, Appearance,
    IconName, IconVariant,
};
use crate::runtime::text_input::TextDirection;
use crate::theme::KitTheme;
use crate::tokens::ElevationToken;

#[derive(Clone, Copy, Debug)]
struct PainterState {
    tx: i32,
    ty: i32,
    clip: Option<Rect>,
    opacity: f32,
}

/// High-level DPI-aware painting context with clip, transform, opacity stacks,
/// partial damage tracking, and Horizon Glass rendering primitives.
pub struct Painter<'a> {
    canvas: &'a mut Canvas,
    theme: &'a KitTheme,
    damage: Option<&'a mut DamageTracker>,
    metrics: Option<&'a mut RenderMetrics>,
    stack: Vec<PainterState>,
    current: PainterState,
    direction: TextDirection,
}

impl<'a> Painter<'a> {
    pub fn new(
        canvas: &'a mut Canvas,
        theme: &'a KitTheme,
        damage: Option<&'a mut DamageTracker>,
        metrics: Option<&'a mut RenderMetrics>,
    ) -> Self {
        let sc_120 = theme.scale_120();
        let vp = Rect::new(
            0,
            0,
            phys_to_logical_f64(canvas.width() as f64, sc_120)
                .round()
                .max(1.0) as u32,
            phys_to_logical_f64(canvas.height() as f64, sc_120)
                .round()
                .max(1.0) as u32,
        );
        canvas.set_clip(None);
        Self {
            canvas,
            theme,
            damage,
            metrics,
            stack: Vec::new(),
            current: PainterState {
                tx: 0,
                ty: 0,
                clip: Some(vp),
                opacity: 1.0,
            },
            direction: TextDirection::Ltr,
        }
    }

    pub fn theme(&self) -> &KitTheme {
        self.theme
    }

    /// Resolves pure opaque `DL White` or `DL Black` foreground ink against `effective_bg`
    /// using the immutable runtime [`KitTheme`] snapshot and DLDesign typography policy.
    pub fn resolve_foreground(
        &self,
        effective_bg: ColorRgba,
        role: dl_design::TypographyRole,
        font_size_px: f32,
        bold: bool,
        state: dl_design::InteractionState,
    ) -> dl_design::ResolvedForeground {
        dl_design::resolve_foreground_for_theme(
            self.theme.resolved(),
            effective_bg,
            role,
            font_size_px,
            bold,
            state,
        )
    }

    /// Composites a translucent [`dl_design::SurfaceStack`] and resolves pure opaque ink.
    pub fn resolve_foreground_stack(
        &self,
        stack: dl_design::SurfaceStack,
        role: dl_design::TypographyRole,
        font_size_px: f32,
        bold: bool,
        state: dl_design::InteractionState,
    ) -> dl_design::ResolvedForeground {
        self.resolve_foreground(stack.composite(), role, font_size_px, bold, state)
    }

    pub fn scale(&self) -> i32 {
        self.theme.scale().max(1)
    }

    pub fn scale_120(&self) -> u32 {
        self.theme.scale_120()
    }

    pub fn scale_f32(&self) -> f32 {
        self.theme.scale_f32()
    }

    pub fn canvas_mut(&mut self) -> &mut Canvas {
        self.canvas
    }

    pub fn direction(&self) -> TextDirection {
        self.direction
    }

    pub fn set_direction(&mut self, dir: TextDirection) {
        self.direction = dir;
    }

    pub fn current_opacity(&self) -> f32 {
        self.current.opacity
    }

    pub fn current_clip(&self) -> Option<Rect> {
        self.current.clip
    }

    pub fn save(&mut self) {
        self.stack.push(self.current);
    }

    pub fn restore(&mut self) {
        if let Some(prev) = self.stack.pop() {
            self.current = prev;
            let phys_clip = self.current.clip.map(|c| self.to_phys(c));
            self.canvas.set_clip(phys_clip);
        }
    }

    pub fn translate(&mut self, dx: i32, dy: i32) {
        self.current.tx = self.current.tx.saturating_add(dx);
        self.current.ty = self.current.ty.saturating_add(dy);
    }

    pub fn push_clip(&mut self, rect: Rect) {
        self.save();
        let abs = self.to_logical_abs(rect);
        self.current.clip = match self.current.clip {
            Some(c) => intersect_rect(c, abs),
            None => Some(abs),
        };
        let phys_clip = self.current.clip.map(|c| self.to_phys(c));
        self.canvas.set_clip(phys_clip);
    }

    pub fn push_opacity(&mut self, alpha: f32) {
        self.save();
        self.current.opacity = (self.current.opacity * alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    }

    pub fn record_damage(&mut self, rect: Rect) {
        let abs = self.to_logical_abs(rect);
        if let Some(d) = self.damage.as_deref_mut() {
            d.add_rect(abs);
        }
    }

    pub fn clear(&mut self, color: ColorRgba) {
        self.canvas.clear(self.apply_opacity(color));
        if let Some(d) = self.damage.as_deref_mut() {
            d.mark_full();
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, color: ColorRgba) {
        let Some(clipped) = self.clip_logical(rect) else {
            return;
        };
        let c = self.apply_opacity(color);
        self.canvas.fill_rect(self.to_phys(clipped), c);
    }

    pub fn fill_rounded_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: ColorRgba,
        border: Option<ColorRgba>,
    ) {
        if self.clip_logical(rect).is_none() || self.current.opacity <= 0.002 {
            return;
        }
        let sf = self.scale_f32();
        let abs = self.to_logical_abs(rect);
        let fill_c = self.apply_opacity(fill);
        let border_c = border.map(|b| self.apply_opacity(b));
        self.canvas
            .fill_rounded_rect(self.to_phys(abs), radius * sf, fill_c, border_c);
    }

    pub fn fill_rounded_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        top: ColorRgba,
        bottom: ColorRgba,
        border: Option<ColorRgba>,
    ) {
        self.fill_rounded_gradient_glass(rect, radius, top, bottom, border, None);
    }

    pub fn fill_rounded_gradient_glass(
        &mut self,
        rect: Rect,
        radius: f32,
        top: ColorRgba,
        bottom: ColorRgba,
        border: Option<ColorRgba>,
        top_highlight: Option<ColorRgba>,
    ) {
        if self.clip_logical(rect).is_none() || self.current.opacity <= 0.002 {
            return;
        }
        let sf = self.scale_f32();
        let abs = self.to_logical_abs(rect);
        self.canvas.fill_rounded_rect_gradient(
            self.to_phys(abs),
            radius * sf,
            self.apply_opacity(top),
            self.apply_opacity(bottom),
            border.map(|b| self.apply_opacity(b)),
            top_highlight.map(|h| self.apply_opacity(h)),
        );
    }

    pub fn draw_elevation_shadow(&mut self, rect: Rect, radius: f32, elev: ElevationToken) {
        if elev.alpha == 0 || self.current.opacity <= 0.002 {
            return;
        }
        let s = self.scale();
        let sf = self.scale_f32();
        let abs = self.to_logical_abs(Rect::new(
            rect.x,
            rect.y + elev.offset_y,
            rect.width,
            rect.height,
        ));
        let mode_scale = if self.theme.mode() == dl_core::ThemeMode::Light {
            0.28
        } else {
            0.85
        };
        let alpha = ((elev.alpha as f32) * mode_scale * self.current.opacity)
            .round()
            .clamp(0.0, 255.0) as u8;
        self.canvas.fill_rounded_rect_shadow(
            self.to_phys(abs),
            radius * sf,
            elev.blur_px * sf,
            s,
            alpha,
        );
    }

    /// Draws a fully resolved `dl_graphics::MaterialStyle` using Horizon Luminous
    /// Glass optical rendering: independent backdrop blur (`blur_radius_px`),
    /// independent tint opacity (`tint_alpha`), ultra-subtle ice-blue crystal tint,
    /// permanent polished hairline edge, environmental sheen, corner refraction,
    /// and context-sensitive interaction highlight.
    pub fn draw_material_style(
        &mut self,
        rect: Rect,
        radius: f32,
        style: dl_graphics::MaterialStyle,
        elevation: ElevationToken,
    ) {
        if self.clip_logical(rect).is_none() || self.current.opacity <= 0.002 {
            return;
        }
        let params: MaterialParams = style.params;
        let dark = self.theme.mode() == dl_core::ThemeMode::Dark;
        let sf = self.scale_f32();
        let abs = self.to_logical_abs(rect);
        let phys = self.to_phys(abs);
        let phys_rad = radius * sf;

        match style.fallback {
            dl_graphics::FallbackMode::SolidHighContrast => {
                self.draw_elevation_shadow(rect, radius, elevation);
                self.fill_rounded_gradient_glass(
                    rect,
                    radius,
                    params.tint.with_alpha(252),
                    params.tint.with_alpha(255),
                    Some(self.theme.resolved().colors.border.strong),
                    None,
                );
            }
            dl_graphics::FallbackMode::SolidSoftware => {
                self.draw_elevation_shadow(rect, radius, elevation);
                self.fill_rounded_gradient_glass(
                    rect,
                    radius,
                    params.tint.with_alpha(248),
                    params
                        .tint
                        .scale_brightness(if dark { 0.96 } else { 0.97 })
                        .with_alpha(252),
                    Some(self.theme.resolved().colors.border.subtle),
                    Some(dl_design::NeutralPalette::WHITE.with_alpha(if dark { 38 } else { 140 })),
                );
            }
            dl_graphics::FallbackMode::None | dl_graphics::FallbackMode::TranslucentNoBlur => {
                self.draw_elevation_shadow(rect, radius, elevation);
                let l = params.lighting;
                let eff_blur = if style.fallback == dl_graphics::FallbackMode::None {
                    params.blur_radius_px * sf
                } else {
                    0.0
                };
                self.canvas.fill_rounded_rect_crystal_glass(
                    phys,
                    phys_rad,
                    params.tint,
                    (params.tint_alpha * self.current.opacity).clamp(0.0, 1.0),
                    eff_blur,
                    (l.permanent_edge_alpha * self.current.opacity).clamp(0.0, 1.0),
                    l.environmental_reflection * self.current.opacity,
                    l.interaction_highlight * self.current.opacity,
                    l.corner_refraction,
                    l.luminous_shadow_alpha * self.current.opacity,
                    l.edge_tint_intensity,
                );
            }
        }
    }

    /// Draws a semantic `dl_design::MaterialRole` resolved against `self.theme`.
    pub fn draw_material_role(
        &mut self,
        rect: Rect,
        radius: f32,
        role: dl_design::MaterialRole,
        elevation: ElevationToken,
    ) {
        let style = self.theme.resolve_role(role);
        self.draw_material_style(rect, radius, style, elevation);
    }

    /// Draws a semantic `dl_design::MaterialRole` with interaction illumination (`0..=100`).
    pub fn draw_material_role_interactive(
        &mut self,
        rect: Rect,
        radius: f32,
        role: dl_design::MaterialRole,
        elevation: ElevationToken,
        interaction_pct: u8,
    ) {
        let style = self
            .theme
            .resolve_role_with_interaction(role, interaction_pct);
        self.draw_material_style(rect, radius, style, elevation);
    }

    /// Draws a Horizon Glass surface resolving material tint, alpha, border, and specular edge
    /// directly from `self.theme`'s active `MaterialPolicy`, opacity, and contrast mode.
    pub fn draw_material(
        &mut self,
        rect: Rect,
        radius: f32,
        class: MaterialClass,
        elevation: ElevationToken,
    ) {
        let style = self.theme.resolve_style(class);
        self.draw_material_style(rect, radius, style, elevation);
    }

    pub fn draw_line(&mut self, p0: Point, p1: Point, color: ColorRgba) {
        let c = self.apply_opacity(color);
        if c.a == 0 {
            return;
        }
        let sc_120 = self.scale_120();
        let a = Point {
            x: scale_120_to_phys_i32(p0.x + self.current.tx, sc_120),
            y: scale_120_to_phys_i32(p0.y + self.current.ty, sc_120),
        };
        let b = Point {
            x: scale_120_to_phys_i32(p1.x + self.current.tx, sc_120),
            y: scale_120_to_phys_i32(p1.y + self.current.ty, sc_120),
        };
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let steps = dx.abs().max(dy.abs()).max(1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = (a.x as f32 + dx as f32 * t).round() as i32;
            let py = (a.y as f32 + dy as f32 * t).round() as i32;
            self.canvas.blend_pixel(px, py, c, 1.0);
        }
    }

    pub fn draw_polyline(&mut self, pts: &[Point], color: ColorRgba) {
        for pair in pts.windows(2) {
            self.draw_line(pair[0], pair[1], color);
        }
    }

    /// Renders a circular progress arc or indeterminate spinner ring.
    pub fn draw_arc_ring(
        &mut self,
        center: Point,
        radius: f32,
        thickness: f32,
        start_rad: f32,
        sweep_rad: f32,
        color: ColorRgba,
    ) {
        let c = self.apply_opacity(color);
        if c.a == 0 || radius <= 0.5 || sweep_rad.abs() <= 0.001 {
            return;
        }
        let sf = self.scale_f32();
        let cx = (center.x + self.current.tx) as f32 * sf;
        let cy = (center.y + self.current.ty) as f32 * sf;
        let r = radius * sf;
        let half_t = (thickness * sf * 0.5).max(0.75);
        let steps = ((r * sweep_rad.abs()) * 1.5).ceil().max(12.0) as usize;
        for i in 0..=steps {
            let a = start_rad + sweep_rad * (i as f32 / steps as f32);
            let px = cx + a.cos() * r;
            let py = cy + a.sin() * r;
            let d = half_t.ceil() as i32;
            for oy in -d..=d {
                for ox in -d..=d {
                    let dist = ((ox * ox + oy * oy) as f32).sqrt();
                    let cov = (half_t + 0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.01 {
                        self.canvas.blend_pixel(
                            px.round() as i32 + ox,
                            py.round() as i32 + oy,
                            c,
                            cov,
                        );
                    }
                }
            }
        }
    }

    pub fn draw_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: ColorRgba,
        face: FontFace,
        px: f32,
        max_width: Option<u32>,
    ) {
        let c = self.apply_opacity(color);
        if c.a == 0 || text.is_empty() {
            return;
        }
        let sc_120 = self.scale_120();
        let sf = self.scale_f32();
        let abs_x = scale_120_to_phys_i32(x + self.current.tx, sc_120);
        let abs_y = scale_120_to_phys_i32(y + self.current.ty, sc_120);
        #[cfg(feature = "shaping")]
        if needs_shaping(text, self.direction.is_rtl()) {
            let base = self
                .direction
                .is_rtl()
                .then_some(dl_ui::text_engine::ScriptDirection::Rtl);
            let drawn = with_shared_shaper(|sh| {
                if sh.font_count() == 0 {
                    return false;
                }
                let line = sh.shape_line(text, px * sf, base, &[]);
                let baseline_y = abs_y + (px * sf * 0.88).round() as i32;
                sh.draw_shaped_line(self.canvas, abs_x, baseline_y, &line, px * sf, c);
                true
            });
            if drawn {
                return;
            }
        }
        let mw = max_width.map(|w| dl_core::scale_120_to_phys_u32(w, sc_120));
        self.canvas
            .draw_text_ttf(abs_x, abs_y, text, c, face, px * sf, mw);
    }

    pub fn draw_text_centered(
        &mut self,
        rect: Rect,
        text: &str,
        color: ColorRgba,
        face: FontFace,
        px: f32,
    ) {
        if self.clip_logical(rect).is_none() || text.is_empty() {
            return;
        }
        let c = self.apply_opacity(color);
        let abs = self.to_logical_abs(rect);
        #[cfg(feature = "shaping")]
        if needs_shaping(text, self.direction.is_rtl()) {
            let phys = self.to_phys(abs);
            let fpx = px * self.scale_f32();
            let base = self
                .direction
                .is_rtl()
                .then_some(dl_ui::text_engine::ScriptDirection::Rtl);
            let drawn = with_shared_shaper(|sh| {
                if sh.font_count() == 0 {
                    return false;
                }
                let line = sh.shape_line(text, fpx, base, &[]);
                let tx =
                    phys.x + ((phys.width as f32 - line.total_advance_px) * 0.5).round() as i32;
                let baseline_y = phys.y + ((phys.height as f32 + fpx * 0.72) * 0.5).round() as i32;
                sh.draw_shaped_line(self.canvas, tx, baseline_y, &line, fpx, c);
                true
            });
            if drawn {
                return;
            }
        }
        self.canvas.draw_text_ttf_centered(
            self.to_phys(abs),
            text,
            c,
            face,
            px * self.scale_f32(),
            false,
        );
    }

    pub fn measure_text(&self, text: &str, face: FontFace, px: f32) -> f32 {
        #[cfg(feature = "shaping")]
        if needs_shaping(text, self.direction.is_rtl()) {
            let base = self
                .direction
                .is_rtl()
                .then_some(dl_ui::text_engine::ScriptDirection::Rtl);
            return with_shared_shaper(|sh| {
                if sh.font_count() > 0 {
                    sh.shape_line(text, px, base, &[]).total_advance_px
                } else {
                    FontAtlas::for_face(face).measure_width(text, px)
                }
            });
        }
        FontAtlas::for_face(face).measure_width(text, px)
    }

    pub fn draw_text_vcentered(
        &mut self,
        rect: Rect,
        text: &str,
        color: ColorRgba,
        face: FontFace,
        px: f32,
    ) {
        if self.clip_logical(rect).is_none() || text.is_empty() {
            return;
        }
        let sf = self.scale_f32();
        let abs = self.to_logical_abs(rect);
        let phys = self.to_phys(abs);
        #[cfg(feature = "shaping")]
        if needs_shaping(text, self.direction.is_rtl()) {
            let fpx = px * sf;
            let c = self.apply_opacity(color);
            let rtl = self.direction.is_rtl();
            let base = rtl.then_some(dl_ui::text_engine::ScriptDirection::Rtl);
            let drawn = with_shared_shaper(|sh| {
                if sh.font_count() == 0 {
                    return false;
                }
                let line = sh.shape_line(text, fpx, base, &[]);
                let tx = if rtl {
                    (phys.right() - line.total_advance_px.ceil() as i32).max(phys.x)
                } else {
                    phys.x
                };
                let baseline_y = phys.y + ((phys.height as f32 + fpx * 0.72) * 0.5).round() as i32;
                sh.draw_shaped_line(self.canvas, tx, baseline_y, &line, fpx, c);
                true
            });
            if drawn {
                return;
            }
        }
        let atlas = FontAtlas::for_face(face);
        let ty = atlas.centered_text_y(phys.y, phys.height, px * sf);
        let x = if self.direction.is_rtl() {
            let tw = atlas.measure_width(text, px * sf).ceil() as i32;
            (phys.right() - tw).max(phys.x)
        } else {
            phys.x
        };
        self.canvas.draw_text_ttf(
            x,
            ty,
            text,
            self.apply_opacity(color),
            face,
            px * sf,
            Some(phys.width),
        );
    }

    pub fn draw_icon(
        &mut self,
        rect: Rect,
        icon: IconName,
        variant: IconVariant,
        color: ColorRgba,
    ) {
        if self.clip_logical(rect).is_none() {
            return;
        }
        let abs = self.to_logical_abs(rect);
        let c = self.apply_opacity(color);
        draw_glyph_cached(
            self.canvas,
            self.to_phys(abs),
            icon,
            variant,
            c,
            self.theme.resolved().colors.accent.primary,
        );
    }

    pub fn draw_bootstrap_icon(&mut self, rect: Rect, icon: BootstrapIcon, color: ColorRgba) {
        if self.clip_logical(rect).is_none() {
            return;
        }
        let abs = self.to_logical_abs(rect);
        draw_bootstrap_compat(
            self.canvas,
            self.to_phys(abs),
            icon,
            self.apply_opacity(color),
        );
    }

    pub fn draw_app_icon(&mut self, rect: Rect, id: AppIconId) {
        if self.clip_logical(rect).is_none() {
            return;
        }
        let appearance = if self.theme.mode() == dl_core::ThemeMode::Dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        let abs = self.to_logical_abs(rect);
        draw_app_icon_direct(self.canvas, self.to_phys(abs), id, appearance);
    }

    pub fn draw_focus_ring(&mut self, rect: Rect, radius: f32) {
        let abs = self.to_logical_abs(rect);
        draw_focus_ring(self.canvas, abs, radius, self.theme);
    }

    /// Draws an RGBA image using cover scaling into logical `rect`.
    pub fn draw_image_rgba(&mut self, rect: Rect, src_w: usize, src_h: usize, rgba: &[u8]) {
        if self.clip_logical(rect).is_none()
            || src_w == 0
            || src_h == 0
            || rgba.len() < src_w * src_h * 4
        {
            return;
        }
        let abs = self.to_logical_abs(rect);
        self.canvas
            .blit_image_cover(self.to_phys(abs), src_w, src_h, rgba);
    }

    pub fn record_frame_time(&mut self, elapsed_us: u64) {
        if let Some(m) = self.metrics.as_deref_mut() {
            m.record_frame(elapsed_us);
        }
    }

    pub fn to_logical_abs(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.x.saturating_add(self.current.tx),
            rect.y.saturating_add(self.current.ty),
            rect.width,
            rect.height,
        )
    }

    fn clip_logical(&self, rect: Rect) -> Option<Rect> {
        let abs = self.to_logical_abs(rect);
        match self.current.clip {
            Some(c) => intersect_rect(abs, c),
            None => Some(abs),
        }
    }

    fn to_phys(&self, logical: Rect) -> Rect {
        scale_120_rect(logical, self.scale_120())
    }

    fn apply_opacity(&self, c: ColorRgba) -> ColorRgba {
        let a = ((c.a as f32) * self.current.opacity)
            .round()
            .clamp(0.0, 255.0) as u8;
        c.with_alpha(a)
    }
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

#[cfg(all(test, feature = "shaping"))]
mod tests {
    use super::*;
    use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, ThemeMode};
    use dl_ui::PixelFormat;

    #[test]
    fn painter_shapes_and_measures_multilingual_text_consistently() {
        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        let mut canvas = Canvas::new(360, 120, PixelFormat::Argb8888);
        let mut cache = TextLayoutCache::default();
        let mut painter = Painter::new(&mut canvas, &theme, None, None);

        for sample in [
            "नमस्ते दुनिया",
            "مرحبا بالعالم",
            "שלום עולם",
            "مرحبا DLDesktop",
        ] {
            let w_painter = painter.measure_text(sample, FontFace::Sans, 16.0);
            let w_cache = cache.measure_width(sample, FontFace::Sans, 16.0);
            assert!(
                (w_painter - w_cache).abs() < 0.01,
                "measure mismatch for {sample}"
            );
            assert!(w_painter > 0.0);
        }

        painter.draw_text(
            12,
            16,
            "नमस्ते दुनिया",
            ColorRgba::rgb(255, 255, 255),
            FontFace::Sans,
            16.0,
            Some(300),
        );
        painter.set_direction(TextDirection::Rtl);
        painter.draw_text_vcentered(
            Rect::new(12, 48, 300, 32),
            "مرحبا DLDesktop",
            ColorRgba::rgb(255, 255, 255),
            FontFace::Sans,
            16.0,
        );
        if with_shared_shaper(|s| s.font_count() > 0) {
            assert!(canvas.as_bytes().iter().any(|&b| b != 0));
        }
    }

    #[test]
    fn painter_resolves_pure_typography_ink_dynamically() {
        let mut canvas = Canvas::new(120, 80, PixelFormat::Argb8888);
        let dark = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        let painter = Painter::new(&mut canvas, &dark, None, None);
        // Dark mode on DL Red: large heading prefers White (3.55 >= 3.0); normal body picks Black (5.91 >= 4.5).
        let heading = painter.resolve_foreground(
            dl_design::DlPaletteV1::RED,
            dl_design::TypographyRole::HeadingLarge,
            24.0,
            true,
            dl_design::InteractionState::Default,
        );
        assert_eq!(heading.color, dl_design::DlPaletteV1::WHITE);
        assert!(heading.meets_target);
        let body = painter.resolve_foreground(
            dl_design::DlPaletteV1::RED,
            dl_design::TypographyRole::Body,
            14.0,
            false,
            dl_design::InteractionState::Default,
        );
        assert_eq!(body.color, dl_design::DlPaletteV1::BLACK);
        assert!(body.meets_target);
        // Dark mode on light surface still switches to DL Black.
        let light_card = painter.resolve_foreground_stack(
            dl_design::SurfaceStack::new(dl_design::DlPaletteV1::WHITE),
            dl_design::TypographyRole::Body,
            14.0,
            false,
            dl_design::InteractionState::Hover,
        );
        assert_eq!(light_card.color, dl_design::DlPaletteV1::BLACK);
        assert_eq!(light_card.color.a, 255);
    }
}
