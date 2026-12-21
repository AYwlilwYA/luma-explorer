use std::time::{Duration, Instant};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

// 仅在边缘停留展开后才接收点击。
pub fn pass_through(hwnd: HWND, pass: bool) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let flags = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        let next = if pass { ex | flags } else { ex & !flags };
        if next != ex {
            SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
            if pass {
                let _ = SetLayeredWindowAttributes(
                    hwnd,
                    windows::Win32::Foundation::COLORREF(0),
                    255,
                    LWA_ALPHA,
                );
            }
        }
    }
}
pub fn passive(hwnd: HWND) -> bool {
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 }
}

#[derive(Default)]
pub struct EdgeShelf {
    pub folded: bool,
    active: bool,
    dwell: Option<(Instant, i32)>,
    away: Option<Instant>,
}
impl EdgeShelf {
    fn update(
        &mut self,
        now: Instant,
        enabled: bool,
        edge: Option<i32>,
        near: bool,
        held: bool,
    ) -> bool {
        let old = self.folded;
        if !enabled {
            self.dwell = None;
            self.away = None;
            self.folded = false;
        } else if !self.active {
            self.folded = true;
            self.dwell = None;
            self.away = None;
        } else if self.folded {
            if let Some(x) = edge.filter(|_| !held) {
                let (start, anchor) = *self.dwell.get_or_insert((now, x));
                if (anchor - x).abs() > 6 {
                    self.dwell = Some((now, x));
                } else if now.duration_since(start) >= Duration::from_millis(160) {
                    self.folded = false;
                    self.dwell = None;
                }
            } else {
                self.dwell = None;
            }
        } else if near || held {
            self.away = None;
        } else if now.duration_since(*self.away.get_or_insert(now)) >= Duration::from_millis(260) {
            self.folded = true;
            self.away = None;
        }
        self.active = enabled;
        old != self.folded
    }
    pub fn poll(
        &mut self,
        enabled: bool,
        held: bool,
        pointer: (i32, i32),
        bounds: (i32, i32),
        spans: &[(i32, i32)],
        dpi: f32,
        top_strip: Option<(i32, i32)>,
    ) -> bool {
        let (x, y) = pointer;
        let (top, bottom) = bounds;
        let scale = dpi.max(96.) / 96.;
        let px = |n: f32| (n * scale).round() as i32;
        let over = spans.iter().any(|&(l, r)| x >= l && x < r);
        let at_top = top_strip.is_some_and(|(t, b)| y >= t && y < b);
        let edge = (over && (at_top || (y >= bottom - px(2.) && y < bottom)))
            .then_some((x as f32 / scale).round() as i32);
        let near = over && (at_top || (y >= top - px(10.) && y < bottom));
        self.update(Instant::now(), enabled, edge, near, held)
    }
}
pub fn shelf_radius(height: f32) -> f32 {
    (height * 0.37).clamp(0., 16.)
}

impl crate::LumaCanvas {
    // 在面板内侧绘制单圈轮廓，拖放时只替换描边颜色。
    pub fn draw_shelf_frame(&self, body: crate::RectF, palette: &crate::LumaPalette, dpi: f32, drop: bool) -> f32 {
        let radius = shelf_radius(body.h).min(body.w * 0.5);
        let stroke = if drop { 2. } else { 96. / dpi.max(96.) };
        let border = if drop { palette.accent } else { palette.card_border };
        self.fill_rounded(body, radius, palette.window_bg);
        let inset = stroke * 0.5;
        self.stroke_rounded(body.inset(inset, inset), (radius - inset).max(0.), stroke, border);
        radius
    }
}

pub fn compact_scale(progress: f32) -> f32 {
    1.0 - 0.22 * progress.clamp(0., 1.)
}

#[derive(Clone, Copy, Debug)]
pub struct BarSections {
    pub start: (f32, f32),
    pub status: (f32, f32),
}

impl BarSections {
    pub fn new(w: f32, button: (f32, f32), zone_left: f32, bottom: bool) -> Self {
        let start = if bottom {
            (10.5, 10.5 + (button.1 - button.0 + 8.).max(36.))
        } else {
            button
        };
        let left = (zone_left - 8.).clamp(120., (w - 48.).max(120.));
        let right = if bottom { (w - 10.5).max(left + 32.) } else { w };
        Self { start, status: (left, right) }
    }

    // 让左右两段的外侧边缘在整个缩放过程中保持固定。
    pub fn offsets(self, scale: f32) -> (f32, f32) {
        let gap = 1. - scale;
        (self.start.0 * gap, self.status.1 * gap)
    }
}

// 按同屏 Dock 组的边界投影各段画布，保留组内间距比例。
pub fn dock_left(host: (i32, i32), rect: (i32, i32), progress: f32) -> i32 {
    let offset = ((host.0 - rect.0) + (host.1 - rect.1)) as f32 * 0.5;
    rect.0 + (offset * (1.0 - compact_scale(progress))).round() as i32
}

pub fn transition(value: f32, distance: f32) -> (i32, f32) {
    let p = (value.abs() / distance.max(1.)).clamp(0., 1.);
    ((value * p * p).round() as i32, p)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dwell_ignores_passing_and_dragging() {
        let mut s = EdgeShelf::default();
        let start = Instant::now();
        let mut tick = |ms, x, held| {
            s.update(
                start + Duration::from_millis(ms),
                true,
                x,
                x.is_some(),
                held,
            )
        };
        assert!(tick(0, None, false));
        assert!(!tick(100, Some(200), false));
        assert!(!tick(280, Some(240), false));
        assert!(!tick(500, Some(240), true));
        assert!(!tick(700, Some(240), false));
        assert!(tick(870, Some(240), false));
        assert!(!tick(900, None, false));
        assert!(!tick(1130, None, false));
        assert!(tick(1180, None, false));
        assert!(s.update(start + Duration::from_secs(2), false, None, false, false));
    }
    #[test]
    fn status_outer_edges_stay_fixed_on_each_monitor() {
        for (w, zone) in [(996., 520.), (1920., 1180.), (2560., 2010.)] {
            for bottom in [true, false] {
                let parts = BarSections::new(w, (14.5, 48.5), zone, bottom);
                for frame in 0..=100 {
                    let scale = compact_scale(frame as f32 / 100.);
                    let (dl, dr) = parts.offsets(scale);
                    for ((left, right), delta, fixed) in [
                        (parts.start, dl, parts.start.0),
                        (parts.status, dr, parts.status.1),
                    ] {
                        let a = left * scale + delta;
                        let b = right * scale + delta;
                        assert!((fixed * scale + delta - fixed).abs() < 0.001);
                        assert!(((b - a) - (right - left) * scale).abs() < 0.001);
                        assert!(a >= left - 0.001 && b <= right + 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn dock_alone_does_not_move_toward_the_screen_center() {
        for rect in [(83, 538), (-1800, -1501)] {
            for t in [0., 0.25, 0.5, 0.75, 1.] {
                assert_eq!(dock_left(rect, rect, t), rect.0);
            }
        }
    }

    #[test]
    fn proxies_stay_together_at_every_frame() {
        for (host, segments) in [
            ((0, 2560), [(510, 869), (885, 1674), (1690, 1929)]),
            ((-1920, 0), [(-1730, -1350), (-1334, -602), (-586, -172)]),
        ] {
            for frame in 0..=100 {
                let t = frame as f32 / 100.;
                let s = compact_scale(t);
                let edges = segments.map(|r| {
                    let left = dock_left(host, r, t) as f32;
                    let w = (r.1 - r.0) as f32;
                    (left + w * (1. - s) * 0.5, left + w * (1. + s) * 0.5)
                });
                for pair in edges.windows(2) {
                    let gap = pair[1].0 - pair[0].1;
                    assert!((gap - 16. * s).abs() <= 1.001, "frame={frame} gap={gap}");
                }
            }
        }
        assert_eq!(dock_left((0, 2560), (1690, 1929), 1.), 1574);
        assert_eq!(dock_left((0, 2560), (1690, 1929), 0.), 1690);
    }

    #[test]
    fn shrink_before_sliding() {
        assert_eq!(transition(40., 80.), (10, 0.5));
        assert_eq!(transition(-40., 40.), (-40, 1.));
        assert_eq!(transition(0., 40.), (0, 0.));
    }
}
