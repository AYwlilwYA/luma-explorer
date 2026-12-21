use crate::RectF;
use std::time::{Duration, Instant};

type Point = (f32, f32);
const DWELL: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, Default)]
pub struct MenuAim {
    anchor: Option<Point>,
    pending: Option<(Point, Instant)>,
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
}
