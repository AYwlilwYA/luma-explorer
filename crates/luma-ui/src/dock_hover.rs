//! Dock 真实悬停与扫过动效。
use crate::SpringValue;

const MAX_GAP_MS: u32 = 90;
const MAX_DISTANCE: f32 = 720.;
const RISE: f32 = 0.034;
const RELEASE: f32 = 0.112;
const STAGGER: f32 = 0.009;
const MAX_DELAY: f32 = 0.054;

#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub x: f32,
    pub y: f32,
    pub time_ms: u32,
    pub hit: Option<usize>,
}

struct Slot {
    hover: SpringValue,
    age: Option<f32>,
    lift: f32,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            hover: SpringValue { stiffness: 1050., damping: 36., ..SpringValue::hover_wave(0.) },
            age: None,
            lift: 0.0,
        }
    }
}

impl Slot {
    fn step(&mut self, dt: f32) -> bool {
        let previous = self.lift;
        let moving = self.hover.step_with_level(dt, 2);
        self.lift = self.hover.value.clamp(0., 1.16);
        if let Some(age) = self.age {
            let next = age + dt;
            self.age = (next < RISE + RELEASE).then_some(next);
            let t = if next < RISE {
                next.max(0.0) / RISE
            } else {
                (1.0 - (next - RISE) / RELEASE).max(0.0)
            };
            self.lift = self.lift.max(1.08 * t * t * (3.0 - 2.0 * t));
        }
        moving || self.age.is_some() || self.lift != previous
    }
}

#[derive(Default)]
pub struct DockHover {
    last: Option<Sample>,
    slots: Vec<Slot>,
    pending: Vec<usize>,
}

impl DockHover {
    pub fn lift(&self, i: usize) -> f32 {
        self.slots.get(i).map_or(0., |slot| slot.lift)
    }

    pub fn is_lifted(&self) -> bool {
        self.slots.iter().any(|slot| slot.lift > 0.02)
    }

    pub fn is_animating(&self) -> bool {
        !self.pending.is_empty()
            || self
                .slots
                .iter()
                .any(|slot| slot.age.is_some() || !slot.hover.is_settled())
    }

    pub fn break_path(&mut self) {
        self.last = None;
    }

    pub fn reset(&mut self) {
        self.break_path();
        self.pending.clear();
        self.slots.clear();
    }

    pub fn leave(&mut self) {
        self.break_path();
        for slot in &mut self.slots {
            slot.hover.set_target(0.);
        }
    }

    // 只保留当前真实悬停项作为弹簧目标，过境图标独立衰减。
    pub fn sample(
        &mut self,
        point: Sample,
        count: usize,
        full_motion: bool,
        centers: impl FnOnce() -> Vec<(usize, f32)>,
    ) -> usize {
        if !full_motion || count == 0 {
            self.reset();
            return 0;
        }
        if count != self.slots.len() {
            self.reset();
            self.slots.resize_with(count, Slot::default);
        }
        let prev = self.last.replace(point);
        if prev.is_none_or(|p| p.hit != point.hit) {
            for (i, slot) in self.slots.iter_mut().enumerate() {
                slot.hover
                    .set_target(match point.hit.map(|h| i.abs_diff(h)) {
                        Some(0) => 1.,
                        Some(1) => 0.56,
                        Some(2) => 0.22,
                        _ => 0.,
                    });
            }
        }
        let Some(prev) = prev else {
            return 0;
        };
        let dx = point.x - prev.x;
        if !dx.is_finite()
            || dx.abs() < 0.01
            || (point.y - prev.y).abs() > 48.
            || point.time_ms.wrapping_sub(prev.time_ms) > MAX_GAP_MS
            || (prev.hit.is_some() && prev.hit == point.hit)
        {
            return 0;
        }
        let mut slots = centers();
        // 同一长 Dock 内的跳帧仍按实际槽位补齐，跨屏跳变不补。
        if dx.abs() > MAX_DISTANCE {
            let in_dock = |sample: Sample| {
                sample.hit.is_some_and(|id| slots.iter().any(|&(slot, cx)|
                    slot == id && (cx - sample.x).abs() <= 96.))
            };
            if !in_dock(point) || !in_dock(prev) {
                return 0;
            }
        }
        if dx < 0. {
            slots.reverse();
        }
        let old = self.pending.len();
        for (i, center) in slots {
            if i >= count || point.hit == Some(i) {
                continue;
            }
            let crossed = if dx > 0. {
                prev.x <= center && center <= point.x
            } else {
                point.x <= center && center <= prev.x
            };
            if !crossed && prev.hit != Some(i) {
                continue;
            }
            if !self.pending.contains(&i) {
                self.pending.push(i);
            }
        }
        self.pending.len() - old
    }

    // 将同一帧的多次经过合并成一次有界波形。
    pub fn step(&mut self, dt: f32, full_motion: bool) -> bool {
        if !full_motion {
            let changed = !self.slots.is_empty();
            self.reset();
            return changed;
        }
        let step = STAGGER.min(MAX_DELAY / self.pending.len().saturating_sub(1).max(1) as f32);
        for (order, i) in self.pending.drain(..).enumerate() {
            let slot = &mut self.slots[i];
            if slot.age.is_none_or(|age| age > RISE + RELEASE * 0.65) {
                slot.age = Some(-(order as f32) * step);
            }
        }
        let mut active = false;
        for slot in &mut self.slots {
            active |= slot.step(dt.clamp(0., 0.032));
        }
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(w: &mut DockHover, i: usize, at: u32) -> usize {
        w.sample(
            Sample {
                x: i as f32 * 50. + 24.,
                y: 26.,
                time_ms: at,
                hit: Some(i),
            },
            8,
            true,
            || (0..8).map(|i| (i, i as f32 * 50. + 24.)).collect(),
        )
    }

    #[test]
    fn dock_hover_coalesced_and_batched_samples_lift_all_in_order() {
        for (start, end) in [(0, 7), (7, 0)] {
            for batched in [true, false] {
                let mut w = DockHover::default();
                input(&mut w, start, 20);
                let seq: Vec<_> = if start == 0 {
                    (0..8).collect()
                } else {
                    (0..8).rev().collect()
                };
                if batched {
                    for &i in &seq[1..] {
                        input(&mut w, i, 21);
                    }
                } else {
                    assert_eq!(input(&mut w, end, 21), 7);
                }
                let mut first = [usize::MAX; 8];
                for f in 0..120 {
                    w.step(0.004, true);
                    for (i, t) in first.iter_mut().enumerate() {
                        if w.lift(i) > 0.65 {
                            *t = (*t).min(f);
                        }
                    }
                }
                assert!(first.iter().all(|&t| t < 40));
                for pair in seq[..7].windows(2) {
                    assert!(first[pair[0]] < first[pair[1]], "{first:?}");
                }
                assert!((w.lift(end) - 1.).abs() < 0.01);
                assert!(w.lift(start) < 0.01);
            }
        }
    }

    #[test]
    fn long_dock_still_lifts_every_crossed_slot() {
        let mut w = DockHover::default();
        let centers = || (0..22).map(|i|(i,24.+i as f32*48.)).collect::<Vec<_>>();
        for (i, time_ms) in [(0,10),(21,23)] {
            let n=w.sample(Sample{x:24.+i as f32*48.,y:30.,time_ms,hit:Some(i)},22,true,centers);
            assert_eq!(n,i);
        }
        let mut peak = [0.0f32;22];
        for _ in 0..30 {
            w.step(0.008,true);
            for (i,v) in peak.iter_mut().enumerate() { *v=v.max(w.lift(i)); }
        }
        assert!(peak.iter().all(|&v|v>0.68));
    }

    #[test]
    fn dock_hover_no_bridge_across_leave_layout_idle_or_jump() {
        for mode in 0..5 {
            let mut w = DockHover::default();
            input(&mut w, 0, 2);
            match mode {
                0 => w.leave(),
                1 => w.reset(),
                2 => w.break_path(),
                3 => {}
                _ => {
                    w.sample(
                        Sample {
                            x: -1500.,
                            y: 26.,
                            time_ms: 3,
                            hit: Some(0),
                        },
                        8,
                        true,
                        Vec::new,
                    );
                }
            }
            assert_eq!(input(&mut w, 7, if mode == 3 { 200 } else { 4 }), 0);
            for _ in 0..15 {
                w.step(0.016, true);
                assert_eq!(w.lift(3), 0.);
            }
        }
    }

    #[test]
    fn dock_hover_gap_exit_and_reduced_motion() {
        let mut w = DockHover::default();
        input(&mut w, 0, u32::MAX - 1);
        let gap = Sample {
            x: 300.,
            y: 25.,
            time_ms: 1,
            hit: None,
        };
        assert_eq!(
            w.sample(gap, 8, true, || vec![
                (0, 24.),
                (1, 74.),
                (3, 174.),
                (4, 224.),
                (5, 274.)
            ]),
            5
        );
        w.leave();
        for _ in 0..5 {
            w.step(0.016, true);
        }
        assert_eq!(w.lift(2), 0.);
        assert!(w.lift(4) > 0.5);
        assert!(w.step(0.016, false));
        assert!(!w.is_lifted());
        assert!(!w.step(0.016, false));
        assert_eq!(w.sample(gap, 8, false, || panic!()), 0);
    }
}
