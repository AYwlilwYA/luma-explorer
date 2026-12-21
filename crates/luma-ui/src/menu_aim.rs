use crate::RectF;
use std::time::{Duration, Instant};

type Point = (f32, f32);
const DWELL: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, Default)]
pub struct MenuAim {
    anchor: Option<Point>,
    pending: Option<(Point, Instant)>,
}

// 按菜单层级保存独立预测区状态，避免主菜单与子菜单的停留计时互相覆盖。
#[derive(Clone, Debug, Default)]
pub struct LayeredMenuAim {
    layers: Vec<MenuAim>,
}

impl LayeredMenuAim {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    fn entry(&mut self, layer: usize) -> &mut MenuAim {
        if self.layers.len() <= layer {
            self.layers.resize_with(layer + 1, MenuAim::default);
        }
        &mut self.layers[layer]
    }

    pub fn track(&mut self, layer: usize, point: Point) {
        self.entry(layer).track(point);
    }

    pub fn pending(&self, layer: usize) -> bool {
        self.layers.get(layer).is_some_and(MenuAim::pending)
    }

    pub fn due(&self, layer: usize, now: Instant) -> Option<Point> {
        self.layers.get(layer).and_then(|aim| aim.due(now))
    }

    pub fn delay(&mut self, layer: usize, point: Point, child: RectF, now: Instant) -> Option<u32> {
        self.entry(layer).delay(point, child, now)
    }

    pub fn reset(&mut self, layer: usize) {
        if let Some(aim) = self.layers.get_mut(layer) {
            aim.reset();
        }
    }

    pub fn reset_all(&mut self) {
        for aim in &mut self.layers {
            aim.reset();
        }
    }
}

impl MenuAim {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn track(&mut self, point: Point) {
        self.anchor = Some(point);
        self.pending = None;
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn due(&self, now: Instant) -> Option<Point> {
        self.pending
            .filter(|(_, until)| now >= *until)
            .map(|(point, _)| point)
    }

    // 返回到下次重测的毫秒数，重复的静止事件不重置计时。
    pub fn delay(&mut self, point: Point, child: RectF, now: Instant) -> Option<u32> {
        if self.anchor.is_some_and(|a| inside(a, point, child)) {
            let deadline = match self.pending {
                Some((p, t)) if p == point => t,
                _ => now + DWELL,
            };
            if now < deadline {
                self.pending = Some((point, deadline));
                return Some((deadline - now).as_millis().max(1) as u32);
            }
        }
        self.track(point);
        None
    }
}

// 用子菜单靠近父菜单的一条边和最后有效指针位置确定三角形。
fn inside((ax, ay): Point, (x, y): Point, rect: RectF) -> bool {
    if !(rect.w > 0. && rect.h > 0.) || rect.contains(x, y) {
        return false;
    }
    let edge = if ax < rect.x {
        rect.x
    } else if ax > rect.right() {
        rect.right()
    } else {
        return false;
    };
    let t = (x - ax) / (edge - ax);
    t > 0. && t < 1. && y >= ay + (rect.y - ay) * t && y <= ay + (rect.bottom() - ay) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_works_on_either_side_and_above_anchor() {
        for sign in [1., -1.] {
            let r = RectF::new(if sign > 0. { 100. } else { -280. }, -160., 180., 200.);
            assert!(inside((0., 0.), (50. * sign, -80.), r));
            assert!(inside((0., 0.), (50. * sign, 20.), r));
            assert!(!inside((0., 0.), (50. * sign, 21.), r));
            assert!(!inside((0., 0.), (-4. * sign, 0.), r));
            assert!(!inside((0., 0.), (101. * sign, 2.), r));
            assert!(!inside((0., 0.), (0., 15.), r));
        }
    }

    #[test]
    fn dwell_starts_on_last_real_motion_and_cancels_on_exit() {
        let t = Instant::now();
        let at = |n| t + Duration::from_millis(n);
        let r = RectF::new(200., 0., 50., 250.);
        let mut a = MenuAim::default();
        a.track((0., 0.));
        assert_eq!(a.delay((60., 45.), r, t), Some(300));
        assert_eq!(a.delay((80., 60.), r, at(99)), Some(300));
        assert_eq!(a.delay((80., 60.), r, at(398)), Some(1));
        assert_eq!(a.due(at(399)), Some((80., 60.)));
        assert_eq!(a.delay((80., 60.), r, at(399)), None);
        assert!(!a.pending());
        assert!(a.delay((110., 72.), r, at(401)).is_some());
        assert_eq!(a.delay((110., 120.), r, at(402)), None);
        assert!(!a.pending());
        a.reset();
        assert_eq!(a.delay((120., 140.), r, at(450)), None);
    }

    #[test]
    fn triangle_flips_on_negative_monitor_for_left_and_right_child_placements() {
        let root = (-500., -80.);
        // 副屏位于负坐标，子菜单排在根节点右侧。
        let right_child = RectF::new(-260., -180., 180., 200.);
        assert!(inside(root, (-400., -80.), right_child));
        assert!(inside(root, (-400., -80.), right_child));
        assert!(!inside(root, (-400., -20.), right_child));
        // 同一位于负坐标的根节点，子菜单翻到左侧。
        let left_child = RectF::new(-900., -180., 180., 200.);
        assert!(inside(root, (-600., -80.), left_child));
        assert!(!inside(root, (-600., -20.), left_child));
        assert!(!inside(root, (-725., -80.), left_child));
        assert!(!inside(root, (-500., -80.), left_child));
    }

    #[test]
    fn dwell_keeps_current_item_switches_outside_and_resets_immediately() {
        let t = Instant::now();
        let at = |n| t + Duration::from_millis(n);
        let r = RectF::new(200., 0., 50., 250.);
        let mut a = MenuAim::default();
        a.track((0., 0.));
        assert_eq!(a.delay((60., 45.), r, t), Some(300));
        assert_eq!(a.due(at(299)), None);
        assert_eq!(a.delay((60., 45.), r, at(100)), Some(200));
        assert_eq!(a.delay((60., 45.), r, at(200)), Some(100));
        assert_eq!(a.due(at(300)), Some((60., 45.)));
        assert_eq!(a.delay((60., 45.), r, at(300)), None);
        assert!(!a.pending());
        // 移到三角区外立即切换，不等待 300 毫秒。
        assert_eq!(a.delay((10., 200.), r, at(301)), None);
        assert!(!a.pending());
        a.track((10., 200.));
        assert_eq!(a.delay((110., 150.), r, at(302)), Some(300));
        assert!(a.pending());
        a.reset();
        assert_eq!(a.due(at(900)), None);
        assert!(!a.pending());
        assert_eq!(a.delay((110., 150.), r, at(700)), None);
    }

    #[test]
    fn layered_aim_keeps_main_and_child_timers_independent() {
        let t = Instant::now();
        let at = |n| t + Duration::from_millis(n);
        let r = RectF::new(200., 0., 50., 250.);
        let mut aim = LayeredMenuAim::new();
        aim.track(0, (0., 0.));
        aim.track(1, (0., 0.));
        assert_eq!(aim.delay(0, (60., 45.), r, t), Some(300));
        assert_eq!(aim.delay(1, (60., 45.), r, at(100)), Some(300));
        assert!(aim.pending(0) && aim.pending(1));
        assert_eq!(aim.due(0, at(300)), Some((60., 45.)));
        assert_eq!(aim.due(1, at(300)), None);
        assert_eq!(aim.due(1, at(400)), Some((60., 45.)));
        assert_eq!(aim.delay(1, (60., 45.), r, at(200)), Some(200));
        assert_eq!(aim.layer_count(), 2);

        let mut second = LayeredMenuAim::new();
        second.track(0, (0., 0.));
        second.track(1, (0., 0.));
        second.delay(0, (60., 45.), r, t);
        second.delay(1, (60., 45.), r, at(150));
        second.reset(0);
        assert!(!second.pending(0));
        assert!(second.pending(1));
        assert_eq!(second.due(1, at(450)), Some((60., 45.)));
        second.reset_all();
        assert!(!second.pending(1));
        assert_eq!(second.due(1, at(600)), None);
    }
}
