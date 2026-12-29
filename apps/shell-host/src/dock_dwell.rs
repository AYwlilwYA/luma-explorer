use shell_protocol::{MonitorId, MonitorInfo, Rect};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Dwell {
    started: Option<(MonitorId, MonitorId, i32, Instant)>,
    away: Option<Instant>,
}

fn px(dip: i32, dpi: u32) -> i32 {
    (dip * dpi.clamp(96, 768) as i32 + 48) / 96
}

fn contains(r: Rect, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn left(anchor: i32, width: i32, limits: (i32, i32)) -> i32 {
    (anchor - width / 2).clamp(limits.0, (limits.1 - width).max(limits.0))
}

impl Dwell {
    pub fn sample<'a>(
        &mut self,
        now: Instant,
        pointer: Option<(i32, i32)>,
        delay_ms: u32,
        monitors: impl Iterator<Item = (&'a MonitorInfo, bool)> + Clone,
    ) -> Option<(usize, MonitorId)> {
        let eligible = pointer.filter(|_| delay_ms != 0).and_then(|(x, y)| {
            monitors.clone().enumerate().find_map(|(index, (m, blocked))| {
                let b = m.bounds;
                let pad = px(6, m.dpi);
                if blocked || m.is_primary || !contains(b, x, y)
                    || y < b.bottom - px(2, m.dpi)
                    || x < b.left + pad || x >= b.right - pad
                {
                    return None;
                }
                let shared = monitors.clone().any(|(other, _)| {
                    let r = other.bounds;
                    other.id != m.id && r.top <= b.bottom && r.bottom > b.bottom
                        && r.left <= x + pad && r.right > x - pad
                });
                if shared { return None; }
                // 用虚拟桌面像素判断接边，排除仅角点相接、上下屏和隔屏。
                let right = x >= b.left + b.width() / 2;
                let (_, _, owner) = monitors.clone().filter_map(|(other, _)| {
                    let r = other.bounds;
                    let adjacent = if right { r.left == b.right } else { r.right == b.left };
                    let overlap = b.bottom.min(r.bottom) - b.top.max(r.top);
                    (other.id != m.id && adjacent && overlap > 0)
                        .then_some((overlap, r.bottom.min(b.bottom), other.id))
                }).max_by_key(|&(span, bottom, id)| (span, bottom, std::cmp::Reverse(id.0)))?;
                Some((index, m, x, owner))
            })
        });
        let Some((idx, mon, x, owner)) = eligible else {
            self.started = None;
            return None;
        };
        let (id, target, anchor, since) = *self.started.get_or_insert((mon.id, owner, x, now));
        if id != mon.id || target != owner || anchor.abs_diff(x) > px(7, mon.dpi) as u32 {
            self.started = Some((mon.id, owner, x, now));
            return None;
        }
        if now.saturating_duration_since(since) < Duration::from_millis(delay_ms.clamp(150, 3000) as u64) {
            return None;
        }
        self.started = None;
        Some((idx, owner))
    }

    pub fn dismiss(
        &mut self,
        now: Instant,
        pointer: Option<(i32, i32)>,
        mon: &MonitorInfo,
        shelf: Rect,
        held: bool,
    ) -> bool {
        let pad = px(18, mon.dpi);
        let near = pointer.is_some_and(|(x, y)| {
            contains(mon.bounds, x, y) && x >= shelf.left - pad && x < shelf.right + pad
                && y >= shelf.top - pad
        });
        if held || near {
            self.away = None;
            return false;
        }
        now.saturating_duration_since(*self.away.get_or_insert(now)) >= Duration::from_millis(260)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn local_odd_pixel_width_does_not_jump_when_primary_arrives() {
        let center = 2560 + 1920 / 2;
        for corridor in [(2572, 4468), (2680, 4010), (2760, 3890)] {
            let idle = super::left(center, 239, corridor);
            let row = luma_ui::edge_shelf::DwellRow::new(corridor, center, 16, 92, 789, 239);
            let width = 789.min(row.primary);
            let pushed = idle.max(corridor.0 + width + 16);
            assert_eq!(row.frame(width, 239, 76, 0.).0[1], (idle, 0));
            assert_eq!(row.frame(width, 239, 76, 1.).0[1], (pushed, 0));
            for step in 0..=100 {
                let ([(x, dy), (local, y)], scale) = row.frame(width, 239, 76, step as f32 / 100.);
                assert_eq!(x, pushed - width - 16);
                assert_eq!(y, 0);
                assert!(dy == 76 || x + (width as f32 * scale).round() as i32 + 16 <= local);
                assert!((idle..=corridor.1 - 239).contains(&local));
            }
        }
    }
    use super::*;

    fn monitor(id: u64, x: i32, y: i32) -> MonitorInfo {
        let bounds = Rect { left: x, right: x + 1000, top: y, bottom: y + 800 };
        MonitorInfo {
            id: MonitorId(id), bounds, work_area: bounds, dpi: 192, is_primary: id == 1,
            device_name: String::new(),
        }
    }

    #[test]
    fn dwell_requires_stationary_time_and_resets_on_drag_or_disable() {
        let m = monitor(2, -1000, -800);
        let p = monitor(1, 0, -800);
        let t = Instant::now();
        let mut dwell = Dwell::default();
        let mut at = |ms, x: Option<i32>, delay| dwell.sample(t + Duration::from_millis(ms),
            x.map(|x| (x, -4)), delay, [(&m, false), (&p, false)].into_iter());
        assert_eq!(at(0, Some(-300), 500), None);
        assert_eq!(at(490, Some(-280), 500), None);
        assert_eq!(at(700, None, 500), None);
        assert_eq!(at(800, Some(-280), 0), None);
        assert_eq!(at(900, Some(-280), 500), None);
        assert_eq!(at(1399, Some(-279), 500), None);
        assert_eq!(at(1400, Some(-279), 500), Some((0, p.id)));
    }

    #[test]
    fn only_exposed_secondary_edge_excluding_corners_and_fullscreen() {
        let p = monitor(1, 0, 0);
        let s = monitor(2, -1000, 0);
        let lower = monitor(3, -200, 800);
        let t = Instant::now();
        for (x, fs, expected) in [(400, false, None), (-100, false, None), (-997, false, None),
            (-300, true, None), (-700, false, None), (-300, false, Some((1, p.id)))] {
            let mut dwell = Dwell::default();
            let mut poll = |ms| dwell.sample(t + Duration::from_millis(ms), Some((x, 799)),
                250, [(&p, false), (&s, fs), (&lower, false)].into_iter());
            assert_eq!(poll(0), None);
            assert_eq!(poll(250), expected);
        }
    }

    #[test]
    fn actual_offset_topology_has_no_right_target() {
        let mut p = monitor(1, 0, 0);
        p.bounds = Rect { left: 0, top: 0, right: 2560, bottom: 1440 };
        let mut s = monitor(2, 2560, 190);
        s.bounds = Rect { left: 2560, top: 190, right: 4480, bottom: 1270 };
        let t = Instant::now();
        let mut d = Dwell::default();
        let mut at = |ms, x| d.sample(t + Duration::from_millis(ms), Some((x,1269)), 250,
            [(&s,false),(&p,false)].into_iter());
        assert_eq!(at(0,3519),None);
        assert_eq!(at(250,3520),None);
        assert_eq!(at(800,3520),None);
        assert_eq!(at(810,3519),None);
        assert_eq!(at(1060,3519),Some((0,p.id)));
    }

    #[test]
    fn crossing_midpoint_restarts_dwell_and_selects_immediate_neighbor() {
        let l = monitor(1, -1000, -100);
        let m = monitor(2, 0, 0);
        let r = monitor(3, 1000, 100);
        let far = monitor(4, 2000, 0);
        let corner = monitor(5, 1000, -800);
        let t = Instant::now();
        let mut d = Dwell::default();
        let mut at = |ms, x| d.sample(t + Duration::from_millis(ms), Some((x,799)), 250,
            [(&far,false),(&corner,false),(&r,false),(&m,false),(&l,false)].into_iter());
        assert_eq!(at(0,499),None);
        assert_eq!(at(249,500),None);
        assert_eq!(at(250,500),None);
        assert_eq!(at(499,500),Some((3,r.id)));
        assert_eq!(at(600,499),None);
        assert_eq!(at(850,499),Some((3,l.id)));
    }

    #[test]
    fn pointer_can_cross_local_dock_and_use_preview_before_departure() {
        let t = Instant::now();
        let m = monitor(2, -1000, 0);
        let shelf = Rect { left: -700, right: -300, top: 550, bottom: 660 };
        let mut dwell = Dwell::default();
        let mut poll = |ms, y, held| dwell.dismiss(t + Duration::from_millis(ms),
            Some((-500, y)), &m, shelf, held);
        assert!(!poll(0, 799, false));
        assert!(!poll(400, 710, false));
        assert!(!poll(500, 320, true));
        assert!(!poll(750, 300, false));
        assert!(poll(1010, 300, false));
    }

    #[test]
    fn shelf_stays_inside_secondary_at_either_edge() {
        assert_eq!(left(-1000, 300, (-988, -12)), -988);
        assert_eq!(left(-500, 300, (-988, -12)), -650);
        assert_eq!(left(-10, 300, (-988, -12)), -312);
    }

    #[test]
    fn legacy_config_defaults_to_half_second_and_preserves_off() {
        let mut cfg = serde_json::to_value(shell_protocol::ShellConfig::default()).unwrap();
        cfg.as_object_mut().unwrap().remove("secondary_dock_delay_ms");
        let read = |v| serde_json::from_value::<shell_protocol::ShellConfig>(v).unwrap().secondary_dock_delay_ms;
        assert_eq!(read(cfg.clone()), 500);
        cfg["secondary_dock_delay_ms"] = 0.into();
        assert_eq!(read(cfg), 0);
    }
}
