// SPDX-License-Identifier: MIT OR Apache-2.0
//! Two-pass hybrid layout engine combining deterministic Stack/Row/Column/Grid/
//! Overlay/Split/Scroll/AspectRatio layout with intrinsic sizing, min/max/grow
//! sizing, hugging & compression-resistance priorities, baseline alignment,
//! safe-area insets, RTL mirroring, and responsive breakpoints.

use dl_core::{Rect, Size};

use crate::layout::{Axis, InsetsPx, ResponsiveClass};
use crate::runtime::text_input::TextDirection;

/// Measure constraints passed top-down during the measure pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutConstraints {
    pub min_w: u32,
    pub max_w: u32,
    pub min_h: u32,
    pub max_h: u32,
}

impl LayoutConstraints {
    pub const UNBOUNDED: Self = Self {
        min_w: 0,
        max_w: u32::MAX / 2,
        min_h: 0,
        max_h: u32::MAX / 2,
    };

    pub fn tight(size: Size) -> Self {
        Self {
            min_w: size.width,
            max_w: size.width,
            min_h: size.height,
            max_h: size.height,
        }
    }

    pub fn loose(size: Size) -> Self {
        Self {
            min_w: 0,
            max_w: size.width,
            min_h: 0,
            max_h: size.height,
        }
    }

    pub fn clamp(self, w: u32, h: u32) -> Size {
        Size::new(
            w.clamp(self.min_w, self.max_w.max(self.min_w)),
            h.clamp(self.min_h, self.max_h.max(self.min_h)),
        )
    }

    pub fn shrink(self, insets: InsetsPx) -> Self {
        let hw = insets.left.saturating_add(insets.right);
        let hh = insets.top.saturating_add(insets.bottom);
        Self {
            min_w: self.min_w.saturating_sub(hw),
            max_w: self.max_w.saturating_sub(hw),
            min_h: self.min_h.saturating_sub(hh),
            max_h: self.max_h.saturating_sub(hh),
        }
    }
}

/// Measured intrinsic size plus optional text baseline offset from the top edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeasureResult {
    pub size: Size,
    pub baseline: Option<u32>,
}

impl MeasureResult {
    pub const fn new(w: u32, h: u32) -> Self {
        Self {
            size: Size::new(w, h),
            baseline: None,
        }
    }

    pub const fn with_baseline(w: u32, h: u32, baseline: u32) -> Self {
        Self {
            size: Size::new(w, h),
            baseline: Some(baseline),
        }
    }
}

/// Declarative per-axis sizing specification.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LengthSpec {
    #[default]
    Hug,
    Fixed(u32),
    Grow(f32),
    MinMax {
        min: u32,
        max: u32,
    },
}

/// Constraint priority (`0..=1000`, where `1000` is required).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LayoutPriority(pub u16);

impl LayoutPriority {
    pub const LOW: Self = Self(250);
    pub const DEFAULT: Self = Self(500);
    pub const HIGH: Self = Self(750);
    pub const REQUIRED: Self = Self(1000);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MainAlign {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrossAlign {
    #[default]
    Stretch,
    Start,
    Center,
    End,
    Baseline,
}

/// Per-node layout properties applied uniformly across all containers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutStyle {
    pub width: LengthSpec,
    pub height: LengthSpec,
    pub min_w: u32,
    pub max_w: u32,
    pub min_h: u32,
    pub max_h: u32,
    pub padding: InsetsPx,
    pub margin: InsetsPx,
    pub aspect_ratio: Option<f32>,
    pub hugging: LayoutPriority,
    pub compression_resistance: LayoutPriority,
    pub respect_safe_area: bool,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            width: LengthSpec::Hug,
            height: LengthSpec::Hug,
            min_w: 0,
            max_w: u32::MAX / 2,
            min_h: 0,
            max_h: u32::MAX / 2,
            padding: InsetsPx::ZERO,
            margin: InsetsPx::ZERO,
            aspect_ratio: None,
            hugging: LayoutPriority::DEFAULT,
            compression_resistance: LayoutPriority::HIGH,
            respect_safe_area: false,
        }
    }
}

impl LayoutStyle {
    pub fn apply_constraints(&self, base: LayoutConstraints) -> LayoutConstraints {
        let min_w = match self.width {
            LengthSpec::Fixed(v) => v,
            LengthSpec::MinMax { min, .. } => min.max(self.min_w),
            _ => self.min_w,
        }
        .max(base.min_w);
        let max_w = match self.width {
            LengthSpec::Fixed(v) => v,
            LengthSpec::MinMax { max, .. } => max.min(self.max_w),
            _ => self.max_w,
        }
        .min(base.max_w)
        .max(min_w);
        let min_h = match self.height {
            LengthSpec::Fixed(v) => v,
            LengthSpec::MinMax { min, .. } => min.max(self.min_h),
            _ => self.min_h,
        }
        .max(base.min_h);
        let max_h = match self.height {
            LengthSpec::Fixed(v) => v,
            LengthSpec::MinMax { max, .. } => max.min(self.max_h),
            _ => self.max_h,
        }
        .min(base.max_h)
        .max(min_h);
        LayoutConstraints {
            min_w,
            max_w,
            min_h,
            max_h,
        }
    }
}

/// Child entry for hybrid stack distribution solver.
#[derive(Clone, Copy, Debug)]
pub struct StackChildSpec {
    pub measured: MeasureResult,
    pub main_spec: LengthSpec,
    pub cross_spec: LengthSpec,
    pub min_main: u32,
    pub max_main: u32,
    pub margin: InsetsPx,
    pub compression_resistance: LayoutPriority,
    pub hugging: LayoutPriority,
}

/// Constraint conflict or layout anomaly detected during measure/arrange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutDiagnosticKind {
    MinExceedsMax {
        axis: Axis,
        min: u32,
        max: u32,
    },
    CompressionOverflow {
        container_main: u32,
        required_main: u32,
        deficit: u32,
    },
    ZeroSizeVisible,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutDiagnostic {
    pub kind: LayoutDiagnosticKind,
    pub message: String,
}

/// Checks a `LayoutStyle` for contradictory `min > max` bounds before clamping.
pub fn diagnose_style(style: &LayoutStyle) -> Vec<LayoutDiagnostic> {
    let mut out = Vec::new();
    if style.min_w > style.max_w {
        out.push(LayoutDiagnostic {
            kind: LayoutDiagnosticKind::MinExceedsMax {
                axis: Axis::Horizontal,
                min: style.min_w,
                max: style.max_w,
            },
            message: format!(
                "horizontal min_w ({}) exceeds max_w ({})",
                style.min_w, style.max_w
            ),
        });
    }
    if style.min_h > style.max_h {
        out.push(LayoutDiagnostic {
            kind: LayoutDiagnosticKind::MinExceedsMax {
                axis: Axis::Vertical,
                min: style.min_h,
                max: style.max_h,
            },
            message: format!(
                "vertical min_h ({}) exceeds max_h ({})",
                style.min_h, style.max_h
            ),
        });
    }
    if let LengthSpec::MinMax { min, max } = style.width {
        if min > max {
            out.push(LayoutDiagnostic {
                kind: LayoutDiagnosticKind::MinExceedsMax {
                    axis: Axis::Horizontal,
                    min,
                    max,
                },
                message: format!("width MinMax min ({min}) exceeds max ({max})"),
            });
        }
    }
    if let LengthSpec::MinMax { min, max } = style.height {
        if min > max {
            out.push(LayoutDiagnostic {
                kind: LayoutDiagnosticKind::MinExceedsMax {
                    axis: Axis::Vertical,
                    min,
                    max,
                },
                message: format!("height MinMax min ({min}) exceeds max ({max})"),
            });
        }
    }
    out
}

/// Solves a 1D stack layout and returns any overflow diagnostics where even
/// compressing children down to `min_main` cannot fit inside `bounds`.
pub fn solve_stack_diagnosed(
    bounds: Rect,
    axis: Axis,
    gap: u32,
    main_align: MainAlign,
    cross_align: CrossAlign,
    direction: TextDirection,
    children: &[StackChildSpec],
) -> (Vec<Rect>, Vec<LayoutDiagnostic>) {
    let rects = solve_stack(
        bounds,
        axis,
        gap,
        main_align,
        cross_align,
        direction,
        children,
    );
    let mut diags = Vec::new();
    if !children.is_empty() {
        let total_gap = gap.saturating_mul(children.len().saturating_sub(1) as u32);
        let container_main = match axis {
            Axis::Horizontal => bounds.width,
            Axis::Vertical => bounds.height,
        };
        let min_sum: u32 = children
            .iter()
            .map(|c| {
                let m = match axis {
                    Axis::Horizontal => c.margin.left.saturating_add(c.margin.right),
                    Axis::Vertical => c.margin.top.saturating_add(c.margin.bottom),
                };
                let floor = match c.main_spec {
                    LengthSpec::Fixed(v) => v,
                    LengthSpec::MinMax { min, .. } => min,
                    _ => c.min_main,
                };
                floor.saturating_add(m)
            })
            .sum::<u32>()
            .saturating_add(total_gap);
        if min_sum > container_main {
            let deficit = min_sum - container_main;
            diags.push(LayoutDiagnostic {
                kind: LayoutDiagnosticKind::CompressionOverflow {
                    container_main,
                    required_main: min_sum,
                    deficit,
                },
                message: format!(
                    "stack minimum main size ({min_sum}px) overflows container ({container_main}px) by {deficit}px"
                ),
            });
        }
    }
    (rects, diags)
}

/// Solves a 1D stack layout (Row/Column) honoring `Fixed`, `Hug`, `Grow(weight)`,
/// compression-resistance priorities (when space overflows), baseline alignment,
/// distribution (`SpaceBetween`/`SpaceEvenly`/`Center`/`End`), and RTL reversal.
pub fn solve_stack(
    bounds: Rect,
    axis: Axis,
    gap: u32,
    main_align: MainAlign,
    cross_align: CrossAlign,
    direction: TextDirection,
    children: &[StackChildSpec],
) -> Vec<Rect> {
    if children.is_empty() {
        return Vec::new();
    }
    let count = children.len();
    let total_gap = gap.saturating_mul(count.saturating_sub(1) as u32);
    let container_main = match axis {
        Axis::Horizontal => bounds.width,
        Axis::Vertical => bounds.height,
    };
    let container_cross = match axis {
        Axis::Horizontal => bounds.height,
        Axis::Vertical => bounds.width,
    };

    // Pass 1: intrinsic / fixed main-axis sizes (excluding margins).
    let mut main_sizes: Vec<u32> = children
        .iter()
        .map(|c| {
            let intr = match axis {
                Axis::Horizontal => c.measured.size.width,
                Axis::Vertical => c.measured.size.height,
            };
            match c.main_spec {
                LengthSpec::Fixed(v) => v,
                LengthSpec::MinMax { min, max } => intr.clamp(min, max),
                LengthSpec::Hug | LengthSpec::Grow(_) => intr.clamp(c.min_main, c.max_main),
            }
        })
        .collect();

    let margin_mains: Vec<u32> = children
        .iter()
        .map(|c| match axis {
            Axis::Horizontal => c.margin.left.saturating_add(c.margin.right),
            Axis::Vertical => c.margin.top.saturating_add(c.margin.bottom),
        })
        .collect();

    let total_margins: u32 = margin_mains.iter().sum();
    let used: u32 = main_sizes
        .iter()
        .sum::<u32>()
        .saturating_add(total_margins)
        .saturating_add(total_gap);

    if used < container_main {
        let extra = container_main - used;
        let grow_weight: f32 = children
            .iter()
            .map(|c| match c.main_spec {
                LengthSpec::Grow(w) => w.max(0.0),
                _ => 0.0,
            })
            .sum();
        if grow_weight > 0.0 {
            let last_grow = children
                .iter()
                .rposition(|c| matches!(c.main_spec, LengthSpec::Grow(w) if w > 0.0));
            let mut allocated = 0u32;
            for (i, c) in children.iter().enumerate() {
                if let LengthSpec::Grow(w) = c.main_spec {
                    if w > 0.0 {
                        let add = if Some(i) == last_grow {
                            extra.saturating_sub(allocated)
                        } else {
                            let s = ((extra as f32) * (w / grow_weight)).floor() as u32;
                            allocated = allocated.saturating_add(s);
                            s
                        };
                        main_sizes[i] = main_sizes[i].saturating_add(add).min(c.max_main);
                    }
                }
            }
        }
    } else if used > container_main {
        // Overflow: compress flexible (`Grow`) children before `Hug`, and `Fixed` last,
        // breaking ties by lowest compression resistance.
        let mut deficit = used - container_main;
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|&i| {
            let tier = match children[i].main_spec {
                LengthSpec::Grow(_) => 0u8,
                LengthSpec::Hug | LengthSpec::MinMax { .. } => 1u8,
                LengthSpec::Fixed(_) => 2u8,
            };
            (children[i].compression_resistance, tier, i)
        });
        for i in order {
            if deficit == 0 {
                break;
            }
            let floor = children[i].min_main;
            let shrinkable = main_sizes[i].saturating_sub(floor);
            let cut = shrinkable.min(deficit);
            main_sizes[i] -= cut;
            deficit -= cut;
        }
    }

    let final_used: u32 = main_sizes
        .iter()
        .sum::<u32>()
        .saturating_add(total_margins)
        .saturating_add(total_gap);
    let slack = container_main.saturating_sub(final_used);

    let (lead, between_extra) = match main_align {
        MainAlign::Start => (0u32, 0u32),
        MainAlign::Center => (slack / 2, 0u32),
        MainAlign::End => (slack, 0u32),
        MainAlign::SpaceBetween if count > 1 => (0, slack / (count as u32 - 1)),
        MainAlign::SpaceBetween => (0, 0),
        MainAlign::SpaceEvenly => {
            let step = slack / (count as u32 + 1);
            (step, step)
        }
    };

    let max_baseline = children
        .iter()
        .filter_map(|c| c.measured.baseline)
        .max()
        .unwrap_or(0);

    let mut rects = vec![Rect::new(0, 0, 0, 0); count];
    let mut cursor = lead as i32;
    let reverse = axis == Axis::Horizontal && direction.is_rtl();

    for step in 0..count {
        let i = if reverse { count - 1 - step } else { step };
        let c = &children[i];
        let main_len = main_sizes[i];
        let (m_lead, m_trail, m_cross_lead, m_cross_trail) = match axis {
            Axis::Horizontal => (c.margin.left, c.margin.right, c.margin.top, c.margin.bottom),
            Axis::Vertical => (c.margin.top, c.margin.bottom, c.margin.left, c.margin.right),
        };
        let avail_cross =
            container_cross.saturating_sub(m_cross_lead.saturating_add(m_cross_trail));
        let intr_cross = match axis {
            Axis::Horizontal => c.measured.size.height,
            Axis::Vertical => c.measured.size.width,
        };
        let cross_len = match (cross_align, c.cross_spec) {
            (_, LengthSpec::Fixed(v)) => v.min(avail_cross),
            (CrossAlign::Stretch, LengthSpec::Hug | LengthSpec::Grow(_)) => avail_cross,
            (_, LengthSpec::MinMax { min, max }) => intr_cross.clamp(min, max).min(avail_cross),
            _ => intr_cross.min(avail_cross),
        };
        let cross_pos = match cross_align {
            CrossAlign::Start | CrossAlign::Stretch => m_cross_lead as i32,
            CrossAlign::Center => {
                m_cross_lead as i32 + ((avail_cross.saturating_sub(cross_len)) / 2) as i32
            }
            CrossAlign::End => {
                (container_cross
                    .saturating_sub(m_cross_trail)
                    .saturating_sub(cross_len)) as i32
            }
            CrossAlign::Baseline => {
                if let Some(bl) = c.measured.baseline {
                    m_cross_lead as i32 + max_baseline.saturating_sub(bl) as i32
                } else {
                    m_cross_lead as i32
                }
            }
        };

        let r = match axis {
            Axis::Horizontal => Rect::new(
                bounds.x + cursor + m_lead as i32,
                bounds.y + cross_pos,
                main_len,
                cross_len,
            ),
            Axis::Vertical => Rect::new(
                bounds.x + cross_pos,
                bounds.y + cursor + m_lead as i32,
                cross_len,
                main_len,
            ),
        };
        rects[i] = r;
        cursor = cursor.saturating_add((m_lead + main_len + m_trail + gap + between_extra) as i32);
    }

    rects
}

/// Solves a responsive grid selecting column count from container width if `cols == 0`.
pub fn solve_grid(
    bounds: Rect,
    cols: usize,
    min_cell_w: u32,
    item_h: u32,
    gap: u32,
    count: usize,
    direction: TextDirection,
) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let resolved_cols = if cols > 0 {
        cols
    } else {
        let cell = min_cell_w.max(60);
        ((bounds.width + gap) / (cell + gap)).max(1) as usize
    };
    let total_gap = gap.saturating_mul(resolved_cols.saturating_sub(1) as u32);
    let cell_w = bounds.width.saturating_sub(total_gap) / resolved_cols as u32;
    let mut out = Vec::with_capacity(count);
    for idx in 0..count {
        let raw_c = idx % resolved_cols;
        let c = if direction.is_rtl() {
            resolved_cols - 1 - raw_c
        } else {
            raw_c
        } as u32;
        let r = (idx / resolved_cols) as u32;
        let x = bounds.x + (c * (cell_w + gap)) as i32;
        let y = bounds.y + (r * (item_h + gap)) as i32;
        out.push(Rect::new(x, y, cell_w, item_h));
    }
    out
}

/// Chooses responsive column count from `ResponsiveClass`.
pub fn responsive_columns(width_px: u32) -> usize {
    match ResponsiveClass::from_logical_width(width_px) {
        ResponsiveClass::Compact => 1,
        ResponsiveClass::Medium => 2,
        ResponsiveClass::Expanded => 3,
        ResponsiveClass::Wide => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_solver_handles_grow_priorities_baseline_and_rtl() {
        let bounds = Rect::new(0, 0, 300, 60);
        let children = vec![
            StackChildSpec {
                measured: MeasureResult::with_baseline(120, 24, 18),
                main_spec: LengthSpec::Hug,
                cross_spec: LengthSpec::Hug,
                min_main: 40,
                max_main: 300,
                margin: InsetsPx::ZERO,
                compression_resistance: LayoutPriority::LOW,
                hugging: LayoutPriority::DEFAULT,
            },
            StackChildSpec {
                measured: MeasureResult::with_baseline(120, 32, 24),
                main_spec: LengthSpec::Grow(1.0),
                cross_spec: LengthSpec::Hug,
                min_main: 80,
                max_main: 300,
                margin: InsetsPx::ZERO,
                compression_resistance: LayoutPriority::REQUIRED,
                hugging: LayoutPriority::DEFAULT,
            },
        ];
        // Normal grow: 120 + 170 + 10 = 300
        let r = solve_stack(
            bounds,
            Axis::Horizontal,
            10,
            MainAlign::Start,
            CrossAlign::Baseline,
            TextDirection::Ltr,
            &children,
        );
        assert_eq!(r[0].width, 120);
        assert_eq!(r[1].width, 170);
        assert_eq!(r[0].y + 18, r[1].y + 24); // baseline aligned

        // Overflow compression: low-priority child shrinks before required child.
        let tight = Rect::new(0, 0, 180, 60);
        let rc = solve_stack(
            tight,
            Axis::Horizontal,
            10,
            MainAlign::Start,
            CrossAlign::Start,
            TextDirection::Ltr,
            &children,
        );
        assert_eq!(rc[0].width, 50);
        assert_eq!(rc[1].width, 120);

        // RTL flips horizontal order cleanly.
        let rtl = solve_stack(
            bounds,
            Axis::Horizontal,
            10,
            MainAlign::Start,
            CrossAlign::Start,
            TextDirection::Rtl,
            &children,
        );
        assert!(rtl[0].x > rtl[1].x);

        let g_ltr = solve_grid(
            Rect::new(0, 0, 400, 200),
            2,
            100,
            40,
            10,
            2,
            TextDirection::Ltr,
        );
        let g_rtl = solve_grid(
            Rect::new(0, 0, 400, 200),
            2,
            100,
            40,
            10,
            2,
            TextDirection::Rtl,
        );
        assert!(g_ltr[0].x < g_ltr[1].x);
        assert!(g_rtl[0].x > g_rtl[1].x);
    }
}
