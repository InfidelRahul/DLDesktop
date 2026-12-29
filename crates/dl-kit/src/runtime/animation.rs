// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared animation scheduler with interruptible retargetable springs, easing
//! curves, reduced-motion collapse, and visibility-aware frame demand.

use std::collections::BTreeMap;

use crate::tokens::MotionCurve;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnimationId(u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringSpec {
    /// Buoyant settle (~8% overshoot, settles under 250ms).
    pub const BUOYANT: Self = Self {
        stiffness: 280.0,
        damping: 24.0,
    };
    pub const SNAPPY: Self = Self {
        stiffness: 420.0,
        damping: 32.0,
    };
    pub const GENTLE: Self = Self {
        stiffness: 180.0,
        damping: 22.0,
    };
}

#[derive(Clone, Debug)]
enum AnimationKind {
    Tween {
        from: f32,
        to: f32,
        elapsed_ms: f32,
        duration_ms: f32,
        curve: MotionCurve,
    },
    Spring {
        target: f32,
        velocity: f32,
        spec: SpringSpec,
    },
}

#[derive(Clone, Debug)]
struct AnimationEntry {
    tag: String,
    value: f32,
    visible: bool,
    kind: AnimationKind,
    done: bool,
}

/// Evaluates normalized easing progress `t` in `0.0..=1.0`.
pub fn eval_curve(curve: MotionCurve, t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    match curve {
        MotionCurve::Linear => x,
        MotionCurve::EaseOut => 1.0 - (1.0 - x).powi(3),
        MotionCurve::EaseIn => x * x * x,
        MotionCurve::SpringSettle => {
            if x >= 1.0 {
                1.0
            } else {
                let c4 = (2.0 * std::f32::consts::PI) / 3.0;
                2.0f32.powf(-8.5 * x) * ((x * 8.5 - 0.75) * c4).sin() + 1.0
            }
        }
        MotionCurve::ToggleSnap => {
            let s = 1.35;
            let u = x - 1.0;
            1.0 + (s + 1.0) * u * u * u + s * u * u
        }
    }
}

/// Single shared scheduler ticked once per compositor/app frame (zero per-widget timers).
#[derive(Clone, Debug, Default)]
pub struct AnimationScheduler {
    next_id: u64,
    reduce_motion: bool,
    entries: BTreeMap<AnimationId, AnimationEntry>,
}

impl AnimationScheduler {
    pub fn new(reduce_motion: bool) -> Self {
        Self {
            next_id: 1,
            reduce_motion,
            entries: BTreeMap::new(),
        }
    }

    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.reduce_motion = reduce;
        if reduce {
            for e in self.entries.values_mut() {
                match e.kind {
                    AnimationKind::Tween { to, .. } => {
                        e.value = to;
                        e.done = true;
                    }
                    AnimationKind::Spring { target, .. } => {
                        e.value = target;
                        e.done = true;
                    }
                }
            }
        }
    }

    pub fn start_tween(
        &mut self,
        tag: impl Into<String>,
        from: f32,
        to: f32,
        duration_ms: u32,
        curve: MotionCurve,
    ) -> AnimationId {
        let id = AnimationId(self.next_id);
        self.next_id += 1;
        let done = self.reduce_motion || duration_ms == 0 || (from - to).abs() < 1e-4;
        self.entries.insert(
            id,
            AnimationEntry {
                tag: tag.into(),
                value: if done { to } else { from },
                visible: true,
                kind: AnimationKind::Tween {
                    from,
                    to,
                    elapsed_ms: 0.0,
                    duration_ms: duration_ms.max(1) as f32,
                    curve,
                },
                done,
            },
        );
        id
    }

    /// Starts or smoothly retargets an interruptible spring animation.
    pub fn animate_spring(
        &mut self,
        existing: Option<AnimationId>,
        tag: impl Into<String>,
        from: f32,
        target: f32,
        spec: SpringSpec,
    ) -> AnimationId {
        if let Some(id) = existing {
            if let Some(entry) = self.entries.get_mut(&id) {
                if self.reduce_motion {
                    entry.value = target;
                    entry.done = true;
                    return id;
                }
                let vel = match entry.kind {
                    AnimationKind::Spring { velocity, .. } => velocity,
                    AnimationKind::Tween { .. } => 0.0,
                };
                entry.kind = AnimationKind::Spring {
                    target,
                    velocity: vel,
                    spec,
                };
                entry.done = false;
                return id;
            }
        }
        let id = AnimationId(self.next_id);
        self.next_id += 1;
        let done = self.reduce_motion || (from - target).abs() < 1e-4;
        self.entries.insert(
            id,
            AnimationEntry {
                tag: tag.into(),
                value: if done { target } else { from },
                visible: true,
                kind: AnimationKind::Spring {
                    target,
                    velocity: 0.0,
                    spec,
                },
                done,
            },
        );
        id
    }

    pub fn set_visible(&mut self, id: AnimationId, visible: bool) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.visible = visible;
        }
    }

    pub fn cancel(&mut self, id: AnimationId) {
        self.entries.remove(&id);
    }

    pub fn value(&self, id: AnimationId) -> Option<f32> {
        self.entries.get(&id).map(|e| e.value)
    }

    pub fn is_done(&self, id: AnimationId) -> bool {
        self.entries.get(&id).is_none_or(|e| e.done)
    }

    pub fn tag(&self, id: AnimationId) -> Option<&str> {
        self.entries.get(&id).map(|e| e.tag.as_str())
    }

    pub fn has_active_animations(&self) -> bool {
        self.entries.values().any(|e| !e.done && e.visible)
    }

    /// Advances all visible animations by `dt_ms` and returns the number updated.
    pub fn tick(&mut self, dt_ms: f32) -> usize {
        let dt_s = (dt_ms.clamp(0.0, 50.0)) / 1000.0;
        let mut updated = 0usize;
        for entry in self.entries.values_mut() {
            if entry.done || !entry.visible {
                continue;
            }
            updated += 1;
            match &mut entry.kind {
                AnimationKind::Tween {
                    from,
                    to,
                    elapsed_ms,
                    duration_ms,
                    curve,
                } => {
                    *elapsed_ms = (*elapsed_ms + dt_ms.max(0.0)).min(*duration_ms);
                    let t = *elapsed_ms / *duration_ms;
                    if t >= 1.0 {
                        entry.value = *to;
                        entry.done = true;
                    } else {
                        entry.value = *from + (*to - *from) * eval_curve(*curve, t);
                    }
                }
                AnimationKind::Spring {
                    target,
                    velocity,
                    spec,
                } => {
                    let displacement = entry.value - *target;
                    let accel = -spec.stiffness * displacement - spec.damping * *velocity;
                    *velocity += accel * dt_s;
                    entry.value += *velocity * dt_s;
                    if (entry.value - *target).abs() < 0.002 && velocity.abs() < 0.01 {
                        entry.value = *target;
                        *velocity = 0.0;
                        entry.done = true;
                    }
                }
            }
        }
        updated
    }

    /// Removes completed entries to keep memory bounded.
    pub fn prune_completed(&mut self) {
        self.entries.retain(|_, e| !e.done);
    }

    pub fn active_count(&self) -> usize {
        self.entries.values().filter(|e| !e.done).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_retargets_tween_cancels_and_reduce_motion_collapses() {
        let mut sched = AnimationScheduler::new(false);
        let tw = sched.start_tween("fade", 0.0, 1.0, 200, MotionCurve::EaseOut);
        assert!(sched.has_active_animations());
        sched.tick(100.0);
        let mid = sched.value(tw).unwrap();
        assert!(mid > 0.5 && mid < 1.0);
        sched.cancel(tw);
        assert!(sched.value(tw).is_none());

        let sp = sched.animate_spring(None, "sheet", 0.0, 100.0, SpringSpec::BUOYANT);
        sched.tick(16.0);
        let v1 = sched.value(sp).unwrap();
        assert!(v1 > 0.0);
        let sp2 = sched.animate_spring(Some(sp), "sheet", 0.0, 20.0, SpringSpec::BUOYANT);
        assert_eq!(sp, sp2);
        sched.set_visible(sp, false);
        assert!(!sched.has_active_animations());
        sched.set_visible(sp, true);
        for _ in 0..80 {
            sched.tick(16.0);
        }
        assert!((sched.value(sp).unwrap() - 20.0).abs() < 0.1);

        sched.set_reduce_motion(true);
        let instant = sched.start_tween("pop", 0.0, 1.0, 300, MotionCurve::SpringSettle);
        assert_eq!(sched.value(instant), Some(1.0));
        assert!(sched.is_done(instant));
    }
}
