// SPDX-License-Identifier: MIT OR Apache-2.0
//! Typed DLDesktop Horizon Glass icon system (`DLIcon`, `DLGlyph`, `DLAppIcon`,
//! `DLIconTheme`, `DLIconRegistry`, `DLIconRenderer`, `DLIconCache`,
//! `DLIconAnimation`, and `DLIconAccessibility`).
//!
//! Renders every canonical 24x24 glyph (`icon_catalog::IconName`) and all 40
//! dimensional 1024x1024 application icons (`icon_catalog::AppIconId`) directly
//! onto `dl_ui::Canvas` via analytical signed-distance-field (SDF) anti-aliasing
//! at arbitrary logical sizes and fractional DPI scales (`1.0x`, `1.5x`, `2.0x`,
//! `3.0x`) with zero upscaling pixelation and zero external runtime deps.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use dl_core::{ColorRgba, Rect, ThemeMode};
use dl_ui::{BootstrapIcon, Canvas};

use crate::a11y::{A11yNode, A11yRole};
pub use crate::icon_catalog::{AppIconId, AppIconSpec, IconName, VecOp};
use crate::theme::KitTheme;

pub const DEFAULT_STROKE_W: f32 = 1.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconVariant {
    Outline,
    Filled,
    Duotone,
    Hierarchical,
    Monochrome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconColor {
    Primary,
    Secondary,
    Tertiary,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
    Custom(ColorRgba),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Adaptive,
    Light,
    Dark,
}

/// Builder describing a rendered interface glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DLIcon {
    pub name: IconName,
    pub size_px: u32,
    pub variant: IconVariant,
    pub color: IconColor,
    pub selected: bool,
    pub active: bool,
    pub disabled: bool,
    pub decorative: bool,
    pub label_override: Option<String>,
}

impl DLIcon {
    pub const fn new(name: IconName) -> Self {
        Self {
            name,
            size_px: 24,
            variant: IconVariant::Outline,
            color: IconColor::Primary,
            selected: false,
            active: false,
            disabled: false,
            decorative: false,
            label_override: None,
        }
    }

    pub const fn size(mut self, px: u32) -> Self {
        self.size_px = if px < 8 { 8 } else { px };
        self
    }

    pub const fn variant(mut self, variant: IconVariant) -> Self {
        self.variant = variant;
        self
    }

    pub const fn color(mut self, color: IconColor) -> Self {
        self.color = color;
        self
    }

    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label_override = Some(label.into());
        self
    }

    pub const fn decorative(mut self, decorative: bool) -> Self {
        self.decorative = decorative;
        self
    }
}

/// Optical-alignment wrapper for sharp 24x24 glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DLGlyph {
    pub icon: IconName,
    pub variant: IconVariant,
    pub optical_size_px: u32,
    pub stroke_width: f32,
}

impl DLGlyph {
    pub const fn new(icon: IconName, optical_size_px: u32) -> Self {
        Self {
            icon,
            variant: IconVariant::Outline,
            optical_size_px,
            stroke_width: DEFAULT_STROKE_W,
        }
    }
}

/// Builder describing a dimensional 1024x1024 application icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DLAppIcon {
    pub id: AppIconId,
    pub size_px: u32,
    pub appearance: Appearance,
    pub badge_count: u32,
    pub running: bool,
}

impl DLAppIcon {
    pub const fn new(id: AppIconId) -> Self {
        Self {
            id,
            size_px: 64,
            appearance: Appearance::Adaptive,
            badge_count: 0,
            running: false,
        }
    }

    pub const fn size(mut self, px: u32) -> Self {
        self.size_px = if px < 16 { 16 } else { px };
        self
    }

    pub const fn appearance(mut self, appearance: Appearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub const fn badge(mut self, count: u32) -> Self {
        self.badge_count = count;
        self
    }

    pub const fn running(mut self, running: bool) -> Self {
        self.running = running;
        self
    }
}

/// Theme adapter resolving semantic icon colors & appearances from `KitTheme`.
#[derive(Clone, Copy, Debug)]
pub struct DLIconTheme {
    pub primary: ColorRgba,
    pub secondary: ColorRgba,
    pub tertiary: ColorRgba,
    pub accent: ColorRgba,
    pub mode: ThemeMode,
    pub stroke_width: f32,
}

impl DLIconTheme {
    pub fn from_kit(theme: &KitTheme) -> Self {
        Self {
            primary: theme.tokens.text_primary,
            secondary: theme.tokens.text_secondary,
            tertiary: theme.tokens.text_tertiary,
            accent: theme.tokens.accent,
            mode: theme.mode,
            stroke_width: DEFAULT_STROKE_W,
        }
    }

    pub fn resolve_color(&self, color: IconColor, disabled: bool) -> ColorRgba {
        let base = match color {
            IconColor::Primary => self.primary,
            IconColor::Secondary => self.secondary,
            IconColor::Tertiary => self.tertiary,
            IconColor::Accent => self.accent,
            IconColor::Success => ColorRgba::rgb(48, 209, 88),
            IconColor::Warning => ColorRgba::rgb(255, 214, 10),
            IconColor::Danger => ColorRgba::rgb(255, 69, 58),
            IconColor::Info => ColorRgba::rgb(100, 210, 255),
            IconColor::Custom(c) => c,
        };
        if disabled {
            base.with_alpha((base.a as f32 * 0.42).round() as u8)
        } else {
            base
        }
    }

    pub fn resolve_appearance(&self, req: Appearance) -> Appearance {
        match req {
            Appearance::Adaptive => match self.mode {
                ThemeMode::Light => Appearance::Light,
                ThemeMode::Dark => Appearance::Dark,
            },
            other => other,
        }
    }
}

/// Typed lookup registry mapping kebab names, aliases, and categories.
pub struct DLIconRegistry;

impl DLIconRegistry {
    pub const fn glyph_count() -> usize {
        IconName::COUNT
    }

    pub const fn app_icon_count() -> usize {
        AppIconId::COUNT
    }

    pub fn by_name(kebab: &str) -> Option<IconName> {
        let canonical = match kebab {
            "close" => "window-close",
            "favorite" => "favorites",
            "attach" => "attachment",
            "synchronization" => "sync",
            "mission-control" => "workspace-overview",
            "global-search" => "launcher-search",
            other => other,
        };
        IconName::all()
            .iter()
            .copied()
            .find(|i| i.kebab_name() == canonical)
    }

    pub fn app_by_name(kebab: &str) -> Option<AppIconId> {
        AppIconId::all()
            .iter()
            .copied()
            .find(|a| a.spec().name == kebab)
    }

    pub fn glyphs_in_category(category: &str) -> Vec<IconName> {
        IconName::all()
            .iter()
            .copied()
            .filter(|i| i.category() == category)
            .collect()
    }
}

/// Bounded alpha-tile cache preventing repeated SDF rasterization across frames.
#[derive(Default)]
pub struct DLIconCache {
    glyph_tiles: HashMap<(IconName, u32, IconVariant, u32), Vec<(u8, u8)>>,
    max_entries: usize,
}

impl DLIconCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            glyph_tiles: HashMap::new(),
            max_entries: max_entries.max(16),
        }
    }

    pub fn len(&self) -> usize {
        self.glyph_tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyph_tiles.is_empty()
    }

    pub fn clear(&mut self) {
        self.glyph_tiles.clear();
    }

    fn key(
        name: IconName,
        px_size: u32,
        variant: IconVariant,
        scale_120: u32,
    ) -> (IconName, u32, IconVariant, u32) {
        (name, px_size, variant, scale_120)
    }

    fn get_or_rasterize(
        &mut self,
        name: IconName,
        px_size: u32,
        variant: IconVariant,
        scale_120: u32,
    ) -> &[(u8, u8)] {
        let k = Self::key(name, px_size, variant, scale_120);
        if self.glyph_tiles.contains_key(&k) {
            return self.glyph_tiles.get(&k).unwrap();
        }
        if self.glyph_tiles.len() >= self.max_entries {
            self.glyph_tiles.clear();
        }
        let tile = rasterize_glyph_layers(name.ops(), px_size, variant, DEFAULT_STROKE_W);
        self.glyph_tiles.insert(k, tile);
        self.glyph_tiles.get(&k).unwrap()
    }
}

/// Icon motion helper honoring reduced-motion accessibility.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DLIconAnimation {
    pub progress: f32,
    pub rotation_rad: f32,
    pub scale: f32,
}

impl DLIconAnimation {
    pub const REST: Self = Self {
        progress: 0.0,
        rotation_rad: 0.0,
        scale: 1.0,
    };

    pub fn hover_scale(hovered: bool, pressed: bool, reduce_motion: bool) -> Self {
        if reduce_motion {
            return Self::REST;
        }
        let scale = if pressed {
            0.92
        } else if hovered {
            1.06
        } else {
            1.0
        };
        Self {
            progress: if pressed { 1.0 } else { 0.0 },
            rotation_rad: 0.0,
            scale,
        }
    }

    pub fn spinner_at(elapsed_ms: u32, reduce_motion: bool) -> Self {
        if reduce_motion {
            return Self::REST;
        }
        let frac = (elapsed_ms % 900) as f32 / 900.0;
        Self {
            progress: frac,
            rotation_rad: frac * core::f32::consts::TAU,
            scale: 1.0,
        }
    }
}

/// Accessibility metadata builder pairing icons with `dl_kit::a11y::A11yNode`.
pub struct DLIconAccessibility;

impl DLIconAccessibility {
    pub fn node(id: u64, icon: &DLIcon, bounds: Rect) -> Option<A11yNode> {
        if icon.decorative {
            return None;
        }
        let label = icon
            .label_override
            .as_deref()
            .unwrap_or_else(|| icon.name.label());
        let mut node = A11yNode::new(id, A11yRole::Label, label, bounds);
        node.disabled = icon.disabled;
        if icon.selected || icon.active {
            node.checked = Some(true);
        }
        Some(node)
    }
}

/// Global bounded SDF tile cache shared across `chrome`, `dl-kit`, and apps.
fn shared_cache() -> &'static Mutex<DLIconCache> {
    static CACHE: OnceLock<Mutex<DLIconCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(DLIconCache::new(512)))
}

/// Maps every legacy `BootstrapIcon` to its crisp Horizon Glass `IconName`.
pub const fn icon_from_bootstrap(bi: BootstrapIcon) -> IconName {
    match bi {
        BootstrapIcon::Wifi => IconName::Wifi,
        BootstrapIcon::Bluetooth => IconName::Bluetooth,
        BootstrapIcon::VolumeUp => IconName::VolumeUp,
        BootstrapIcon::BatteryFull => IconName::BatteryFull,
        BootstrapIcon::BatteryCharging => IconName::BatteryCharging,
        BootstrapIcon::Bell => IconName::NotificationBell,
        BootstrapIcon::Sliders => IconName::SettingsSliders,
        BootstrapIcon::GridApps => IconName::ApplicationGrid,
        BootstrapIcon::WindowStack => IconName::WindowOverview,
        BootstrapIcon::Folder => IconName::Folder,
        BootstrapIcon::Terminal => IconName::Terminal,
        BootstrapIcon::Gear => IconName::Settings,
        BootstrapIcon::Activity => IconName::Activity,
        BootstrapIcon::Display => IconName::Display,
        BootstrapIcon::Phone => IconName::Device,
        BootstrapIcon::MoonStars => IconName::DoNotDisturb,
        BootstrapIcon::Sun => IconName::BrightnessUp,
        BootstrapIcon::BrightnessHigh => IconName::Brightness,
        BootstrapIcon::Palette => IconName::ColorProfile,
        BootstrapIcon::Lock => IconName::Lock,
        BootstrapIcon::Eye => IconName::Preview,
        BootstrapIcon::Power => IconName::Power,
        BootstrapIcon::Search => IconName::Search,
        BootstrapIcon::Close => IconName::WindowClose,
        BootstrapIcon::Dash => IconName::Minus,
        BootstrapIcon::Plus => IconName::Plus,
        BootstrapIcon::Check => IconName::Check,
        BootstrapIcon::ChevronRight => IconName::ChevronRight,
        BootstrapIcon::ShieldCheck => IconName::ShieldCheck,
        BootstrapIcon::Globe => IconName::Internet,
        BootstrapIcon::FileText => IconName::Document,
        BootstrapIcon::Image => IconName::ImageFile,
        BootstrapIcon::Music => IconName::Music,
        BootstrapIcon::PlayBtn => IconName::Play,
        BootstrapIcon::Cpu => IconName::Cpu,
        BootstrapIcon::Hdd => IconName::Storage,
        BootstrapIcon::House => IconName::Home,
        BootstrapIcon::Layers => IconName::Graphics,
    }
}

/// Renders an `IconName` directly into physical pixel `rect` using the shared
/// SDF tile cache (zero double-scaling, crisp at `1x`, `1.5x`, `2x`, `3x`).
pub fn draw_glyph_cached(
    canvas: &mut Canvas,
    rect: Rect,
    name: IconName,
    variant: IconVariant,
    fg: ColorRgba,
    accent: ColorRgba,
) {
    let size = rect.width.min(rect.height).clamp(8, 256);
    let ox = rect.x + ((rect.width.saturating_sub(size)) / 2) as i32;
    let oy = rect.y + ((rect.height.saturating_sub(size)) / 2) as i32;
    if let Ok(mut guard) = shared_cache().lock() {
        let tile = guard.get_or_rasterize(name, size, variant, 120);
        blit_dual_layer(canvas, ox, oy, size, tile, fg, accent);
    } else {
        let tile = rasterize_glyph_layers(name.ops(), size, variant, DEFAULT_STROKE_W);
        blit_dual_layer(canvas, ox, oy, size, &tile, fg, accent);
    }
}

/// Drop-in SDF vector upgrade for legacy `BootstrapIcon` call sites.
pub fn draw_bootstrap_compat(
    canvas: &mut Canvas,
    rect: Rect,
    icon: BootstrapIcon,
    color: ColorRgba,
) {
    draw_glyph_cached(
        canvas,
        rect,
        icon_from_bootstrap(icon),
        IconVariant::Outline,
        color,
        color,
    );
}

/// Renders a dimensional rounded-squircle Horizon Glass app icon directly into
/// physical pixel `rect` without double-scaling.
pub fn draw_app_icon_direct(
    canvas: &mut Canvas,
    rect: Rect,
    id: AppIconId,
    appearance: Appearance,
) {
    let spec = id.spec();
    let (gt, gb, rim_a) = match appearance {
        Appearance::Dark => (
            mix_rgb(spec.grad_top, (14, 17, 26), 0.56),
            mix_rgb(spec.grad_bottom, (7, 9, 15), 0.68),
            0.28f32,
        ),
        Appearance::Light => (
            mix_rgb(spec.grad_top, (247, 249, 254), 0.58),
            mix_rgb(spec.grad_bottom, (220, 228, 245), 0.42),
            0.72f32,
        ),
        Appearance::Adaptive => (spec.grad_top, spec.grad_bottom, 0.48f32),
    };
    let size = rect.width.min(rect.height).clamp(16, 512);
    let ox = rect.x + ((rect.width.saturating_sub(size)) / 2) as i32;
    let oy = rect.y + ((rect.height.saturating_sub(size)) / 2) as i32;
    render_app_icon_raw(canvas, ox, oy, size, spec, gt, gb, rim_a);
}

fn render_app_icon_raw(
    canvas: &mut Canvas,
    ox: i32,
    oy: i32,
    size: u32,
    spec: AppIconSpec,
    gt: (u8, u8, u8),
    gb: (u8, u8, u8),
    rim_a: f32,
) {
    let glow = spec.glow;
    let s = size as f32 / 1024.0;
    let (bx, by, bw, bh, br) = (72.0 * s, 72.0 * s, 880.0 * s, 880.0 * s, 212.0 * s);

    for py in 0..(size as i32 + 2) {
        let ly = py as f32 + 0.5;
        let tv = ((ly - by) / bh.max(1.0)).clamp(0.0, 1.0);
        for px in 0..(size as i32) {
            let lx = px as f32 + 0.5;
            let sd = rrect_sdf(lx, ly - 16.0 * s, bx, by, bw, bh, br);
            let scov = (0.5 - sd / 1.5).clamp(0.0, 1.0);
            if scov > 0.002 {
                canvas.blend_pixel(ox + px, oy + py, ColorRgba::rgb(4, 6, 18), scov * 0.28);
            }
            let d = rrect_sdf(lx, ly, bx, by, bw, bh, br);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.002 {
                let td = (((lx - bx) / bw + (ly - by) / bh) * 0.5).clamp(0.0, 1.0);
                let mut r = gt.0 as f32 + (gb.0 as f32 - gt.0 as f32) * td;
                let mut g = gt.1 as f32 + (gb.1 as f32 - gt.1 as f32) * td;
                let mut b = gt.2 as f32 + (gb.2 as f32 - gt.2 as f32) * td;
                let gd = ((lx - (bx + bw * 0.28)).hypot(ly - (by + bh * 0.18))) / (bw * 0.72);
                let ga = (1.0 - gd).max(0.0) * 0.28;
                r = r * (1.0 - ga) + glow.0 as f32 * ga;
                g = g * (1.0 - ga) + glow.1 as f32 * ga;
                b = b * (1.0 - ga) + glow.2 as f32 * ga;
                if tv < 0.45 {
                    let sa = (1.0 - tv / 0.45) * 0.16;
                    r = r * (1.0 - sa) + 255.0 * sa;
                    g = g * (1.0 - sa) + 255.0 * sa;
                    b = b * (1.0 - sa) + 255.0 * sa;
                }
                canvas.blend_pixel(
                    ox + px,
                    oy + py,
                    ColorRgba::rgb(r as u8, g as u8, b as u8),
                    cov,
                );
                let rim_d = (d + 8.0 * s).abs();
                let rcov = (1.0 - rim_d / (6.0 * s).max(1.0)).clamp(0.0, 1.0);
                if rcov > 0.002 {
                    canvas.blend_pixel(
                        ox + px,
                        oy + py,
                        ColorRgba::rgb(255, 255, 255),
                        rcov * rim_a * (1.0 - tv * 0.72),
                    );
                }
            }
        }
    }

    let sym_sc = 26.0 * s;
    let sym_ox = 200.0 * s;
    let sym_oy = 200.0 * s;
    let aa = 1.0 / sym_sc.max(0.01);
    let p0 = (120.0 * s) as i32;
    let p1 = (904.0 * s).ceil() as i32;
    for &(op, rgb, opacity) in spec.layers {
        let fg = ColorRgba::rgb(rgb.0, rgb.1, rgb.2);
        let hsw = 23.0 / 26.0 * op_sw(op);
        let is_fill = op_filled(op);
        for py in p0..p1.min(size as i32) {
            let gy = (py as f32 + 0.5 - sym_oy) / sym_sc;
            let gys = (py as f32 + 0.5 - (sym_oy + 16.0 * s)) / sym_sc;
            for px in p0..p1.min(size as i32) {
                let gx = (px as f32 + 0.5 - sym_ox) / sym_sc;
                let (ds, df) = if is_fill {
                    (op_fill_sdf(gx, gys, op), op_fill_sdf(gx, gy, op))
                } else {
                    (
                        op_stroke_sdf(gx, gys, op) - hsw,
                        op_stroke_sdf(gx, gy, op) - hsw,
                    )
                };
                let cs = (0.5 - ds / aa).clamp(0.0, 1.0);
                if cs > 0.002 {
                    canvas.blend_pixel(
                        ox + px,
                        oy + py,
                        ColorRgba::rgb(4, 6, 18),
                        cs * 0.20 * opacity,
                    );
                }
                let cf = (0.5 - df / aa).clamp(0.0, 1.0);
                if cf > 0.002 {
                    canvas.blend_pixel(ox + px, oy + py, fg, cf * opacity);
                }
            }
        }
    }
}

/// Analytical SDF anti-aliased renderer over `icon_catalog::VecOp`.
pub struct DLIconRenderer;

impl DLIconRenderer {
    /// Renders a `DLIcon` sharply onto `canvas` using fractional DPI scaling.
    pub fn draw_icon(
        canvas: &mut Canvas,
        top_left: (i32, i32),
        icon: &DLIcon,
        theme: &KitTheme,
        cache: Option<&mut DLIconCache>,
    ) {
        let icon_theme = DLIconTheme::from_kit(theme);
        let eff_variant = if icon.selected || icon.active {
            if icon.variant == IconVariant::Outline {
                IconVariant::Filled
            } else {
                icon.variant
            }
        } else {
            icon.variant
        };
        let eff_color = if icon.selected || icon.active {
            IconColor::Accent
        } else {
            icon.color
        };
        let fg = icon_theme.resolve_color(eff_color, icon.disabled);
        let accent = icon_theme.resolve_color(IconColor::Accent, icon.disabled);

        let scale_f = theme.scale.max(1) as f32;
        let px_size = ((icon.size_px as f32 * scale_f).round() as u32).clamp(8, 256);
        let scale_120 = (theme.scale.max(1) as u32) * 120;
        let ox = top_left.0 * theme.scale.max(1);
        let oy = top_left.1 * theme.scale.max(1);

        if let Some(c) = cache {
            let tile = c.get_or_rasterize(icon.name, px_size, eff_variant, scale_120);
            blit_dual_layer(canvas, ox, oy, px_size, tile, fg, accent);
        } else {
            let tile = rasterize_glyph_layers(
                icon.name.ops(),
                px_size,
                eff_variant,
                icon_theme.stroke_width,
            );
            blit_dual_layer(canvas, ox, oy, px_size, &tile, fg, accent);
        }
    }

    /// Renders a dimensional rounded-squircle application icon with gradient,
    /// ambient glow, glass sheen, specular bezel rim, and offset drop shadows.
    pub fn draw_app_icon(
        canvas: &mut Canvas,
        top_left: (i32, i32),
        app: &DLAppIcon,
        theme: &KitTheme,
    ) {
        let spec = app.id.spec();
        let icon_theme = DLIconTheme::from_kit(theme);
        let appearance = icon_theme.resolve_appearance(app.appearance);
        let (gt, gb, rim_a) = match appearance {
            Appearance::Dark => (
                mix_rgb(spec.grad_top, (14, 17, 26), 0.56),
                mix_rgb(spec.grad_bottom, (7, 9, 15), 0.68),
                0.28f32,
            ),
            Appearance::Light => (
                mix_rgb(spec.grad_top, (247, 249, 254), 0.58),
                mix_rgb(spec.grad_bottom, (220, 228, 245), 0.42),
                0.72f32,
            ),
            Appearance::Adaptive => (spec.grad_top, spec.grad_bottom, 0.48f32),
        };
        let glow = spec.glow;

        let scale = theme.scale.max(1);
        let size = (app.size_px * scale as u32).clamp(16, 512);
        let ox = top_left.0 * scale;
        let oy = top_left.1 * scale;
        let s = size as f32 / 1024.0;
        let (bx, by, bw, bh, br) = (72.0 * s, 72.0 * s, 880.0 * s, 880.0 * s, 212.0 * s);

        for py in 0..(size as i32 + 2) {
            let ly = py as f32 + 0.5;
            let tv = ((ly - by) / bh.max(1.0)).clamp(0.0, 1.0);
            for px in 0..(size as i32) {
                let lx = px as f32 + 0.5;
                let sd = rrect_sdf(lx, ly - 16.0 * s, bx, by, bw, bh, br);
                let scov = (0.5 - sd / 1.5).clamp(0.0, 1.0);
                if scov > 0.002 {
                    canvas.blend_pixel(ox + px, oy + py, ColorRgba::rgb(4, 6, 18), scov * 0.28);
                }
                let d = rrect_sdf(lx, ly, bx, by, bw, bh, br);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.002 {
                    let td = (((lx - bx) / bw + (ly - by) / bh) * 0.5).clamp(0.0, 1.0);
                    let mut r = gt.0 as f32 + (gb.0 as f32 - gt.0 as f32) * td;
                    let mut g = gt.1 as f32 + (gb.1 as f32 - gt.1 as f32) * td;
                    let mut b = gt.2 as f32 + (gb.2 as f32 - gt.2 as f32) * td;
                    let gd = ((lx - (bx + bw * 0.28)).hypot(ly - (by + bh * 0.18))) / (bw * 0.72);
                    let ga = (1.0 - gd).max(0.0) * 0.28;
                    r = r * (1.0 - ga) + glow.0 as f32 * ga;
                    g = g * (1.0 - ga) + glow.1 as f32 * ga;
                    b = b * (1.0 - ga) + glow.2 as f32 * ga;
                    if tv < 0.45 {
                        let sa = (1.0 - tv / 0.45) * 0.16;
                        r = r * (1.0 - sa) + 255.0 * sa;
                        g = g * (1.0 - sa) + 255.0 * sa;
                        b = b * (1.0 - sa) + 255.0 * sa;
                    }
                    canvas.blend_pixel(
                        ox + px,
                        oy + py,
                        ColorRgba::rgb(r as u8, g as u8, b as u8),
                        cov,
                    );
                    let rim_d = (d + 8.0 * s).abs();
                    let rcov = (1.0 - rim_d / (6.0 * s).max(1.0)).clamp(0.0, 1.0);
                    if rcov > 0.002 {
                        canvas.blend_pixel(
                            ox + px,
                            oy + py,
                            ColorRgba::rgb(255, 255, 255),
                            rcov * rim_a * (1.0 - tv * 0.72),
                        );
                    }
                }
            }
        }

        // Foreground vector layers mapped 200..824 (624 / 24 = 26.0 px per unit)
        let sym_sc = 26.0 * s;
        let sym_ox = 200.0 * s;
        let sym_oy = 200.0 * s;
        let aa = 1.0 / sym_sc.max(0.01);
        let p0 = (120.0 * s) as i32;
        let p1 = (904.0 * s).ceil() as i32;
        for &(op, rgb, opacity) in spec.layers {
            let fg = ColorRgba::rgb(rgb.0, rgb.1, rgb.2);
            let hsw = 23.0 / 26.0 * op_sw(op);
            let is_fill = op_filled(op);
            for py in p0..p1.min(size as i32) {
                let gy = (py as f32 + 0.5 - sym_oy) / sym_sc;
                let gys = (py as f32 + 0.5 - (sym_oy + 16.0 * s)) / sym_sc;
                for px in p0..p1.min(size as i32) {
                    let gx = (px as f32 + 0.5 - sym_ox) / sym_sc;
                    let (ds, df) = if is_fill {
                        (op_fill_sdf(gx, gys, op), op_fill_sdf(gx, gy, op))
                    } else {
                        (
                            op_stroke_sdf(gx, gys, op) - hsw,
                            op_stroke_sdf(gx, gy, op) - hsw,
                        )
                    };
                    let cs = (0.5 - ds / aa).clamp(0.0, 1.0);
                    if cs > 0.002 {
                        canvas.blend_pixel(
                            ox + px,
                            oy + py,
                            ColorRgba::rgb(4, 6, 18),
                            cs * 0.20 * opacity,
                        );
                    }
                    let cf = (0.5 - df / aa).clamp(0.0, 1.0);
                    if cf > 0.002 {
                        canvas.blend_pixel(ox + px, oy + py, fg, cf * opacity);
                    }
                }
            }
        }
    }
}

fn blit_dual_layer(
    canvas: &mut Canvas,
    ox: i32,
    oy: i32,
    size: u32,
    tile: &[(u8, u8)],
    fg: ColorRgba,
    accent: ColorRgba,
) {
    let w = size as usize;
    for y in 0..w {
        for x in 0..w {
            let (a_fg, a_ac) = tile[y * w + x];
            if a_ac > 0 {
                canvas.blend_pixel(ox + x as i32, oy + y as i32, accent, a_ac as f32 / 255.0);
            }
            if a_fg > 0 {
                canvas.blend_pixel(ox + x as i32, oy + y as i32, fg, a_fg as f32 / 255.0);
            }
        }
    }
}

/// Produces `(primary_alpha, accent_alpha)` per pixel for crisp cached tinting.
fn rasterize_glyph_layers(
    ops: &[VecOp],
    px_size: u32,
    variant: IconVariant,
    base_sw: f32,
) -> Vec<(u8, u8)> {
    let sz = px_size as usize;
    let mut out = vec![(0u8, 0u8); sz * sz];
    let scale = px_size as f32 / 24.0;
    let aa = 1.0 / scale.max(0.01);
    let hsw = base_sw * 0.5;

    let (base_ops, cut_ops) = if variant == IconVariant::Filled {
        split_filled_layers(ops)
    } else {
        (Vec::new(), Vec::new())
    };
    let cutout_mode = !cut_ops.is_empty();

    for py in 0..sz {
        let gy = (py as f32 + 0.5) / scale;
        for px in 0..sz {
            let gx = (px as f32 + 0.5) / scale;
            if cutout_mode {
                let mut base_a = 0.0f32;
                let mut cut_a = 0.0f32;
                for &op in &base_ops {
                    let filled = op_filled(op);
                    let closed = op_closed(op);
                    let sw = hsw * op_sw(op);
                    let cov = if filled || (op_tier(op) == 1 && closed) {
                        (0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0)
                    } else {
                        (0.5 - (op_stroke_sdf(gx, gy, op) - sw * 1.2) / aa).clamp(0.0, 1.0)
                    };
                    base_a = base_a.max(cov);
                }
                for &op in &cut_ops {
                    let filled = op_filled(op);
                    let sw = hsw * op_sw(op);
                    let cov = if filled {
                        (0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0)
                    } else {
                        (0.5 - (op_stroke_sdf(gx, gy, op) - sw * 1.1) / aa).clamp(0.0, 1.0)
                    };
                    cut_a = cut_a.max(cov);
                }
                let final_a = base_a * (1.0 - cut_a);
                out[py * sz + px] = ((final_a * 255.0).round() as u8, 0);
                continue;
            }
            let mut fg_a = 0.0f32;
            let mut ac_a = 0.0f32;
            for &op in ops {
                let tier = op_tier(op);
                let filled = op_filled(op);
                let closed = op_closed(op);
                let sw = hsw * op_sw(op);
                match variant {
                    IconVariant::Outline | IconVariant::Monochrome => {
                        let d = if filled {
                            op_fill_sdf(gx, gy, op)
                        } else {
                            op_stroke_sdf(gx, gy, op) - sw
                        };
                        let cov = (0.5 - d / aa).clamp(0.0, 1.0);
                        fg_a = fg_a.max(cov);
                    }
                    IconVariant::Filled => {
                        if filled {
                            fg_a = fg_a.max((0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0));
                        } else if closed && tier == 1 {
                            fg_a = fg_a.max((0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0));
                        } else if closed {
                            fg_a = fg_a
                                .max((0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0) * 0.35);
                            fg_a = fg_a.max(
                                (0.5 - (op_stroke_sdf(gx, gy, op) - sw) / aa).clamp(0.0, 1.0) * 0.9,
                            );
                        } else {
                            fg_a = fg_a.max(
                                (0.5 - (op_stroke_sdf(gx, gy, op) - sw * 1.25) / aa)
                                    .clamp(0.0, 1.0),
                            );
                        }
                    }
                    IconVariant::Duotone => {
                        if filled {
                            let cov = (0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0);
                            if tier >= 2 {
                                ac_a = ac_a.max(cov);
                            } else {
                                fg_a = fg_a.max(cov);
                            }
                        } else if closed && tier == 1 {
                            ac_a = ac_a
                                .max((0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0) * 0.22);
                            fg_a = fg_a
                                .max((0.5 - (op_stroke_sdf(gx, gy, op) - sw) / aa).clamp(0.0, 1.0));
                        } else if closed {
                            ac_a = ac_a
                                .max((0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0) * 0.32);
                            ac_a = ac_a
                                .max((0.5 - (op_stroke_sdf(gx, gy, op) - sw) / aa).clamp(0.0, 1.0));
                        } else {
                            let cov = (0.5 - (op_stroke_sdf(gx, gy, op) - sw) / aa).clamp(0.0, 1.0);
                            if tier >= 2 {
                                ac_a = ac_a.max(cov * 0.92);
                            } else {
                                fg_a = fg_a.max(cov);
                            }
                        }
                    }
                    IconVariant::Hierarchical => {
                        let ta = match tier {
                            1 => 1.0,
                            2 => 0.56,
                            _ => 0.30,
                        };
                        if filled {
                            let cov = (0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0) * ta;
                            if tier == 1 {
                                ac_a = ac_a.max(cov);
                            } else {
                                fg_a = fg_a.max(cov);
                            }
                        } else if closed && tier >= 2 {
                            fg_a = fg_a.max(
                                (0.5 - op_fill_sdf(gx, gy, op) / aa).clamp(0.0, 1.0) * ta * 0.42,
                            );
                            fg_a = fg_a.max(
                                (0.5 - (op_stroke_sdf(gx, gy, op) - sw) / aa).clamp(0.0, 1.0) * ta,
                            );
                        } else {
                            let cov =
                                (0.5 - (op_stroke_sdf(gx, gy, op) - sw) / aa).clamp(0.0, 1.0) * ta;
                            if tier == 1 {
                                ac_a = ac_a.max(cov);
                            } else {
                                fg_a = fg_a.max(cov);
                            }
                        }
                    }
                }
            }
            out[py * sz + px] = ((fg_a * 255.0).round() as u8, (ac_a * 255.0).round() as u8);
        }
    }
    out
}

fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    (
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t).round() as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t).round() as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t).round() as u8,
    )
}

fn op_bbox(op: VecOp) -> (f32, f32, f32, f32) {
    match op {
        VecOp::Line { x1, y1, x2, y2, .. } => (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)),
        VecOp::Rect { x, y, w, h, .. } => (x, y, x + w, y + h),
        VecOp::Circle { cx, cy, r, .. } => (cx - r, cy - r, cx + r, cy + r),
        VecOp::Ellipse { cx, cy, rx, ry, .. } => (cx - rx, cy - ry, cx + rx, cy + ry),
        VecOp::Poly { pts, .. } => {
            let (mut x0, mut y0, mut x1, mut y1) = (
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            );
            for &(x, y) in pts {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            (x0, y0, x1, y1)
        }
        VecOp::Arc { cx, cy, r, .. } => (cx - r, cy - r, cx + r, cy + r),
    }
}

fn split_filled_layers(ops: &[VecOp]) -> (Vec<VecOp>, Vec<VecOp>) {
    let t1_boxes: Vec<_> = ops
        .iter()
        .copied()
        .filter(|&op| op_tier(op) == 1 && op_closed(op))
        .map(op_bbox)
        .collect();
    if t1_boxes.is_empty() {
        return (ops.to_vec(), Vec::new());
    }
    let mut solid = Vec::new();
    let mut cutouts = Vec::new();
    for &op in ops {
        if op_tier(op) == 1 {
            solid.push(op);
        } else {
            let (bx0, by0, bx1, by1) = op_bbox(op);
            let inside = t1_boxes.iter().any(|&(x0, y0, x1, y1)| {
                bx0 >= x0 - 0.1 && by0 >= y0 - 0.1 && bx1 <= x1 + 0.1 && by1 <= y1 + 0.1
            });
            if inside {
                cutouts.push(op);
            } else {
                solid.push(op);
            }
        }
    }
    (solid, cutouts)
}

fn op_tier(op: VecOp) -> u8 {
    match op {
        VecOp::Line { tier, .. }
        | VecOp::Rect { tier, .. }
        | VecOp::Circle { tier, .. }
        | VecOp::Ellipse { tier, .. }
        | VecOp::Poly { tier, .. }
        | VecOp::Arc { tier, .. } => tier,
    }
}

fn op_sw(op: VecOp) -> f32 {
    match op {
        VecOp::Line { sw, .. }
        | VecOp::Rect { sw, .. }
        | VecOp::Circle { sw, .. }
        | VecOp::Ellipse { sw, .. }
        | VecOp::Poly { sw, .. }
        | VecOp::Arc { sw, .. } => sw,
    }
}

fn op_filled(op: VecOp) -> bool {
    match op {
        VecOp::Rect { filled, .. }
        | VecOp::Circle { filled, .. }
        | VecOp::Ellipse { filled, .. }
        | VecOp::Poly { filled, .. } => filled,
        _ => false,
    }
}

fn op_closed(op: VecOp) -> bool {
    match op {
        VecOp::Rect { .. } | VecOp::Circle { .. } | VecOp::Ellipse { .. } => true,
        VecOp::Poly { closed, .. } => closed,
        _ => false,
    }
}

fn seg_dist(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let (vx, vy) = (x2 - x1, y2 - y1);
    let (wx, wy) = (px - x1, py - y1);
    let l2 = vx * vx + vy * vy;
    if l2 <= 1e-6 {
        return wx.hypot(wy);
    }
    let t = ((wx * vx + wy * vy) / l2).clamp(0.0, 1.0);
    (px - (x1 + t * vx)).hypot(py - (y1 + t * vy))
}

fn rrect_sdf(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, rx: f32) -> f32 {
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    let (hw, hh) = (w * 0.5, h * 0.5);
    let r = rx.min(hw).min(hh);
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn point_in_poly(px: f32, py: f32, pts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        let denom = if (yj - yi).abs() < 1e-6 {
            1e-6
        } else {
            yj - yi
        };
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / denom + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn op_stroke_sdf(px: f32, py: f32, op: VecOp) -> f32 {
    match op {
        VecOp::Line { x1, y1, x2, y2, .. } => seg_dist(px, py, x1, y1, x2, y2),
        VecOp::Rect { x, y, w, h, rx, .. } => rrect_sdf(px, py, x, y, w, h, rx).abs(),
        VecOp::Circle { cx, cy, r, .. } => ((px - cx).hypot(py - cy) - r).abs(),
        VecOp::Ellipse { cx, cy, rx, ry, .. } => {
            if rx <= 1e-4 || ry <= 1e-4 {
                return 999.0;
            }
            let d = ((px - cx) / rx).hypot((py - cy) / ry);
            (d - 1.0).abs() * rx.min(ry)
        }
        VecOp::Poly { pts, closed, .. } => {
            let mut best = 999.0f32;
            if pts.len() >= 2 {
                let count = if closed { pts.len() } else { pts.len() - 1 };
                for i in 0..count {
                    let j = (i + 1) % pts.len();
                    best = best.min(seg_dist(px, py, pts[i].0, pts[i].1, pts[j].0, pts[j].1));
                }
            }
            best
        }
        VecOp::Arc {
            cx,
            cy,
            r,
            start_deg,
            end_deg,
            ..
        } => {
            let mut sweep = end_deg - start_deg;
            if sweep < 0.0 {
                sweep += 360.0;
            }
            if sweep.abs() >= 359.5 {
                return ((px - cx).hypot(py - cy) - r).abs();
            }
            let steps = ((sweep.abs() / 12.0) as usize).max(10);
            let mut best = 999.0f32;
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=steps {
                let a = (start_deg + sweep * (i as f32 / steps as f32)).to_radians();
                let pt = (cx + r * a.cos(), cy + r * a.sin());
                if let Some(p0) = prev {
                    best = best.min(seg_dist(px, py, p0.0, p0.1, pt.0, pt.1));
                }
                prev = Some(pt);
            }
            best
        }
    }
}

fn op_fill_sdf(px: f32, py: f32, op: VecOp) -> f32 {
    match op {
        VecOp::Rect { x, y, w, h, rx, .. } => rrect_sdf(px, py, x, y, w, h, rx),
        VecOp::Circle { cx, cy, r, .. } => (px - cx).hypot(py - cy) - r,
        VecOp::Ellipse { cx, cy, rx, ry, .. } => {
            let d = ((px - cx) / rx.max(1e-4)).hypot((py - cy) / ry.max(1e-4));
            (d - 1.0) * rx.min(ry)
        }
        VecOp::Poly {
            pts, closed: true, ..
        } => {
            let d = op_stroke_sdf(px, py, op);
            if point_in_poly(px, py, pts) {
                -d
            } else {
                d
            }
        }
        _ => 999.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities};
    use dl_ui::PixelFormat;

    #[test]
    fn registry_renders_all_variants_caches_and_exposes_a11y() {
        assert!(DLIconRegistry::glyph_count() >= 350);
        assert_eq!(DLIconRegistry::app_icon_count(), 40);
        assert_eq!(
            DLIconRegistry::by_name("mission-control"),
            Some(IconName::WorkspaceOverview)
        );
        assert_eq!(
            DLIconRegistry::by_name("global-search"),
            Some(IconName::LauncherSearch)
        );
        assert_eq!(
            DLIconRegistry::by_name("close"),
            Some(IconName::WindowClose)
        );
        assert_eq!(DLIconRegistry::app_by_name("files"), Some(AppIconId::Files));

        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            2,
        );
        let mut canvas = Canvas::new(320, 200, PixelFormat::Argb8888);
        let mut cache = DLIconCache::new(64);
        for (i, var) in [
            IconVariant::Outline,
            IconVariant::Filled,
            IconVariant::Duotone,
            IconVariant::Hierarchical,
            IconVariant::Monochrome,
        ]
        .into_iter()
        .enumerate()
        {
            let icon = DLIcon::new(IconName::Wifi)
                .size(24)
                .variant(var)
                .color(IconColor::Primary);
            DLIconRenderer::draw_icon(
                &mut canvas,
                (8 + i as i32 * 30, 8),
                &icon,
                &theme,
                Some(&mut cache),
            );
        }
        assert_eq!(cache.len(), 5);
        // Re-drawing hits the cache without growing entries.
        DLIconRenderer::draw_icon(
            &mut canvas,
            (8, 8),
            &DLIcon::new(IconName::Wifi)
                .size(24)
                .variant(IconVariant::Outline),
            &theme,
            Some(&mut cache),
        );
        assert_eq!(cache.len(), 5);

        let app = DLAppIcon::new(AppIconId::Files)
            .size(48)
            .appearance(Appearance::Adaptive);
        DLIconRenderer::draw_app_icon(&mut canvas, (10, 42), &app, &theme);
        assert!(canvas.as_bytes().iter().any(|&b| b > 0));

        let anim = DLIconAnimation::spinner_at(450, false);
        assert!((anim.rotation_rad - core::f32::consts::PI).abs() < 0.01);
        assert_eq!(
            DLIconAnimation::spinner_at(450, true),
            DLIconAnimation::REST
        );

        let icon = DLIcon::new(IconName::Settings).label("System Settings");
        let node = DLIconAccessibility::node(7, &icon, Rect::new(0, 0, 24, 24)).unwrap();
        assert_eq!(node.label, "System Settings");
        assert!(
            DLIconAccessibility::node(8, &icon.decorative(true), Rect::new(0, 0, 24, 24)).is_none()
        );
    }
}
