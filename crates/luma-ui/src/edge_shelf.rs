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
    1.0 - 0.22 * progress.clamp(0., 1.10)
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

/// 单栏随当前矩形缩放，避免让位途中沿用上次布局的中心。
pub fn dock_group_bounds(mut rects: impl Iterator<Item = (i32, i32)>) -> Option<(i32, i32)> {
    let first = rects.next()?;
    let merge = |(a, b): (i32, i32), (l, r)| (a.min(l), b.max(r));
    let pair = merge(first, rects.next()?);
    Some(rects.fold(pair, merge))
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

// 起飞和侧推共享归一化时钟，反向时取同一位置，不重置弹簧。
#[cfg(test)]
const PEAK: f32 = 0.31;
fn smooth_phase(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub fn dwell_rise(distance: i32, t: f32) -> i32 {
    let t = t.clamp(0., 1.);
    // 连续衰减，落位速度自然归零。
    let y = (1. - t).powi(4) * (8.1 * t).cos();
    (distance as f32 * y).round() as i32
}

pub fn dock_preview_lift(progress: f32, dpi: f32) -> i32 {
    ((progress - 1.).clamp(0., 0.12) * 72. * dpi / 96.).round() as i32
}

pub fn dock_entry_lift(progress: f32) -> f32 {
    ((progress - 1.) * 4.).clamp(0., 0.42)
}

pub fn dock_spring(value: f32) -> crate::SpringValue {
    crate::SpringValue { stiffness: 576., damping: 29., ..crate::SpringValue::entrance(value) }
}

// 普通显隐在弹出终点保留负行程，透明度仍限制在有效范围内。
pub fn dock_transition(value: f32, distance: f32) -> (i32, f32) {
    if value < 0. { (value.max(-0.15 * distance).round() as i32, 0.) }
    else { transition(value.min(distance), distance) }
}

/// 共用一条时间轴，中途反向沿原轨迹返回。
#[derive(Default)]
pub struct DwellMotion {
    pub closing: bool,
    pub phase: f32,
}

impl DwellMotion {
    pub fn advance(&mut self, dt: f32, animate: bool) -> bool {
        let old = self.phase;
        let step = if animate { dt.max(0.) / if self.closing { 0.32 } else { 0.48 } } else { 1. };
        self.phase = (old + if self.closing { -step } else { step }).clamp(0., 1.);
        self.phase != old
    }
}

/// 同一段滚动只能操作起始栏。让位、换栏或溢出消失后吞掉惯性尾段。
#[derive(Default)]
pub struct DockWheel {
    last: Option<std::time::Instant>,
    source: usize,
    overflow: bool,
    blocked: bool,
    remainder: i32,
}

impl DockWheel {
    pub fn steps(&mut self, now: std::time::Instant, source: usize, overflow: bool, delta: i16) -> isize {
        if delta == 0 { return 0; }
        if self.last.is_none_or(|t| now.saturating_duration_since(t) >= std::time::Duration::from_millis(220)) {
            self.source = source;
            self.overflow = overflow;
            self.blocked = false;
            self.remainder = 0;
        }
        self.last = Some(now);
        self.blocked |= source != self.source || overflow != self.overflow;
        if self.blocked { return 0; }
        if self.remainder.signum() != i32::from(delta).signum() {
            self.remainder = 0;
        }
        self.remainder += i32::from(delta);
        let steps = -(self.remainder / 120);
        self.remainder %= 120;
        steps as isize
    }
}

#[test]
fn dock_wheel_precision_and_reverse() {
    let mut w = DockWheel::default();
    let t = std::time::Instant::now();
    for delta in [-30, -30, -30, 0] { assert_eq!(w.steps(t, 1, true, delta), 0); }
    assert_eq!(w.steps(t, 1, true, -30), 1);
    assert_eq!(w.steps(t, 1, true, -295), 2);
    assert_eq!(w.steps(t, 1, true, 120), -1);
    assert_eq!(w.steps(t, 1, true, 90), 0);
    assert_eq!(w.steps(t + std::time::Duration::from_secs(1), 1, true, 30), 0);
}

#[test]
fn dock_wheel_inertia_cannot_switch_apps_or_cross_shelves() {
    let mut w = DockWheel::default();
    let start = std::time::Instant::now();
    let mut step = |ms, id, overflow| w.steps(start + std::time::Duration::from_millis(ms), id, overflow, -120);
    assert_eq!(step(0, 1, true), 1);
    assert_eq!(step(60, 1, false), 0);
    assert_eq!(step(150, 1, true), 0);
    assert_eq!(step(300, 2, false), 0);
    assert_eq!(step(600, 2, false), 1);
    assert_eq!(step(610, 1, false), 0);
    assert_eq!(step(900, 1, true), 1);
}

/// 初次展示或收窄时让前台项留在视野内，手动滚动后不追焦。
pub fn dock_viewport(
    total: usize, capacity: usize, offset: usize, previous: usize, active: Option<usize>,
) -> (usize, usize) {
    let cap = capacity.max(1).min(total);
    let mut start = offset.min(total - cap);
    if let Some(index) = active.filter(|&i| i < total)
        && (previous == 0 || (previous > cap && (offset..offset.saturating_add(previous)).contains(&index)))
    {
        start = start.clamp((index + 1).saturating_sub(cap), index);
    }
    (start, start + cap)
}

#[test]
fn viewport_keeps_focus_on_shrink_but_allows_scrolling_away() {
    assert_eq!(dock_viewport(70, 6, 0, 0, Some(68)), (63, 69));
    assert_eq!(dock_viewport(70, 6, 62, 6, Some(68)), (62, 68));
    assert_eq!(dock_viewport(70, 4, 60, 10, Some(68)), (65, 69));
    assert_eq!(dock_viewport(70, 4, 50, 10, Some(68)), (50, 54));
    assert_eq!(dock_viewport(3, 6, 62, 6, None), (0, 3));
    assert_eq!(dock_viewport(0, 6, 62, 6, None), (0, 0));
    for cap in 1..=32 {
        let mut seen = [false; 70];
        for offset in 0..=70 {
            let (a, b) = dock_viewport(70, cap, offset, cap, Some(69));
            assert_eq!(b - a, cap);
            seen[a..b].fill(true);
        }
        assert!(seen.into_iter().all(|v| v));
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DwellRow {
    pub primary: i32,
    pub local: i32,
    left: i32,
    right: i32,
    center: i32,
    gap: i32,
    swap: bool,
    mirrored: bool,
}

impl DwellRow {
    pub fn from_side(
        right: bool, bounds: (i32, i32), center: i32, gap: i32,
        minimum: i32, primary: i32, local: i32,
    ) -> Self {
        if !right { return Self::new(bounds, center, gap, minimum, primary, local); }
        let mut row = Self::new((-bounds.1, -bounds.0), -center, gap, minimum, primary, local);
        row.mirrored = true;
        row
    }

    pub fn new(
        bounds: (i32, i32),
        center: i32,
        gap: i32,
        minimum: i32,
        primary: i32,
        local: i32,
    ) -> Self {
        let (left, right) = bounds;
        let width = (right - left).max(0);
        let pool = width - gap;
        let swap = pool < 2 * minimum;
        let (primary, local) = if swap {
            (width, width)
        } else {
            // 本地栏优先保留自然宽度，临时栏只借用左侧空间和一段短行程。
            let reserve = primary.clamp(minimum, (2 * minimum).min(pool / 2));
            let b = local.clamp(minimum, pool - reserve);
            let room = (center - b / 2 - left - gap).max(0);
            let split = primary.clamp(minimum, (room + minimum).min(pool - b));
            (split, pool - split)
        };
        Self {
            primary,
            local,
            left,
            right,
            center,
            gap,
            swap,
            mirrored: false,
        }
    }

    /// 只借出不影响已显示图标的零头。相同代价优先保留副屏内容。
    pub fn fit_slots(
        &mut self,
        minimum: i32,
        counts: [usize; 2],
        capacity: impl Fn(i32) -> usize,
    ) {
        // 右侧留白用于维持本地栏居中，不能再借给临时栏。
        if self.swap || capacity(self.local) >= counts[1] {
            return;
        }
        let widths = [self.primary, self.local];
        let visible = |i: usize, w| capacity(w).min(counts[i]);
        let mut best = None;
        for i in [1, 0] {
            let j = 1 - i;
            let current = visible(i, widths[i]);
            let mut hi = widths[j] - minimum;
            if hi <= 0 || current == counts[i] || visible(i, widths[i] + hi) <= current {
                continue;
            }
            let mut lo = 1;
            while lo < hi {
                let mid = (lo + hi) / 2;
                if visible(i, widths[i] + mid) > current {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            if visible(j, widths[j] - lo) == visible(j, widths[j])
                && best.is_none_or(|delta: i32| lo < delta.abs())
            {
                best = Some(if i == 0 { lo } else { -lo });
            }
        }
        if let Some(delta) = best {
            self.primary += delta;
            self.local -= delta;
        }
    }

    /// 左下角为缩放原点。用同一帧的像素宽度裁剪输入和显示。
    pub fn frame(self, a: i32, b: i32, distance: i32, phase: f32) -> ([(i32, i32); 2], f32) {
        let (mut positions, scale) = self.frame_inner(a, b, distance, phase);
        if self.mirrored {
            // 合成缩放以窗口左边为原点，按实际可见宽度镜像，保证命中区同向移动。
            positions[0].0 = -positions[0].0 - (a as f32 * scale).round() as i32;
            positions[1].0 = -positions[1].0 - b;
        }
        (positions, scale)
    }

    fn frame_inner(self, a: i32, b: i32, distance: i32, phase: f32) -> ([(i32, i32); 2], f32) {
        let t = phase.clamp(0., 1.);
        let center = |w: i32| (self.center - (w + self.mirrored as i32) / 2).clamp(self.left, (self.right - w).max(self.left));
        let start = center(b);
        if self.swap || a + b + self.gap > self.right - self.left {
            // 极窄屏在同一位置交替，旧栏完全退出后才露出新栏。
            return ([
                (center(a), dwell_rise(distance, (2. * t - 1.).max(0.))),
                (start, dwell_rise(distance, (1. - 2. * t).max(0.))),
            ], 1.);
        }
        let end = start.max(self.left + a + self.gap);
        let x = end - self.gap - a;
        let travel = end - start;
        let d = distance.max(1) as f32;
        // 左侧空间不足时只预让出最小可辨宽度，仍把主要推力留给回落。
        let prepare = (travel - (a as f32 * 0.32) as i32).max(0);
        let lead = if prepare > 0 { 0.17 } else { 0. };
        let u = ((t - lead) / (1. - lead)).max(0.);
        let room = (self.right - b - end).max(0);
        let impulse = (d * 0.135 + travel as f32 * 0.09).min(d * 0.27).min(room as f32).min(travel as f32 * 0.35);
        // 主栏到顶前已经传递横向速度，窄屏提前让位也与主推力重叠。
        let onset = if prepare > 0 { 0.04 } else { 0.18 };
        let push = smooth_phase((t - onset) / (lead + (1. - lead) * 0.67 - onset));
        let recoil = smooth_phase((u - 0.67) / 0.33);
        // 右侧撞边时向内回弹，保留两栏间距与最小辨识宽度。
        let slack = (a as f32 * 0.32).min(travel as f32);
        let bounce = (d * 0.065 - impulse).max(0.).min(slack)
            * (smooth_phase((u - 0.67) / 0.16) - smooth_phase((u - 0.83) / 0.17));
        let movement = prepare as f32 * smooth_phase(t / lead.max(0.001))
            + (travel - prepare) as f32 * push + impulse * (push - recoil) - bounce;
        let local = (start + movement.round() as i32).clamp(start, self.right - b);
        let available = (local - self.gap - x).clamp(0, a);
        let scale = if a == 0 { 1. } else { (available as f32 / a as f32).max(0.68) };
        ([(x, dwell_rise(distance, u)), (local, 0)], scale)
    }

}

#[cfg(test)]
mod dwell_row_tests {
    use super::*;
    #[test]
    fn moving_local_dock_scales_at_live_center() {
        let cached = dock_group_bounds([(-960, -640)].into_iter());
        assert_eq!(cached, None);
        assert_eq!(
            dock_group_bounds([(-480, -160), (-140, 0), (-960, -640)].into_iter()),
            Some((-960, 0))
        );
        for width in [338, 780, 1500] {
            let row = DwellRow::new((-width, 0), -width / 2, 20, 160, 480, 320);
            for i in 0..=100 {
                let [_, (x, _)] = row.frame(row.primary, row.local, 100, i as f32 / 100.).0;
                let rect = (x, x + row.local);
                assert_eq!(dock_left(cached.unwrap_or(rect), rect, 1.), x);
            }
        }
    }

    #[test]
    fn spare_pixels_restore_slots_without_displacing_visible_apps() {
        for (min, pad, step) in [(92, 19, 47), (160, 16, 84)] {
            let cap = |w: i32| ((w - pad) / step).max(1) as usize;
            for width in 2 * min..1200 {
                let mut row = DwellRow::new((-width, 0), -width / 2, 12, min, 2000, 2000);
                let before = [cap(row.primary), cap(row.local)];
                row.fit_slots(min, [50, 50], cap);
                if width < 2 * min + 12 {
                    assert_eq!((row.primary, row.local), (width, width));
                    continue;
                }
                assert_eq!(row.primary + row.local + 12, width);
                assert!(row.primary >= min && row.local >= min);
                assert!(cap(row.primary) >= before[0] && cap(row.local) >= before[1]);
                let pool = width - 12;
                let possible = (min..=pool - min)
                    .map(|a| (cap(a), cap(pool - a)))
                    .filter(|&(a, b)| a >= before[0] && b >= before[1])
                    .map(|(a, b)| a + b)
                    .max().unwrap();
                assert_eq!(cap(row.primary) + cap(row.local), possible);
            }
        }
    }

    #[test]
    fn bounded_and_separate_throughout_entry() {
        for minimum in [92, 138, 160, 240] {
            for width in [minimum, 2 * minimum + 11, 2 * minimum + 12, 580, 1024, 2560] {
                for (a, b) in [(1300, 270), (180, 1700), (1600, 1600), (70, 90)] {
                    let row = DwellRow::new((-2530, -2530 + width), -1280, 12, minimum, a, b);
                    let a = a.max(minimum).min(row.primary);
                    let b = b.max(minimum).min(row.local);
                    let mut last_y = 100;
                    for i in 0..=100 {
                        let ([(x, y), (u, v)], scale) = row.frame(a, b, 100, i as f32 / 100.);
                        assert!(
                            x >= -2530
                                && u >= -2530
                                && x + a <= -2530 + width
                                && u + b <= -2530 + width
                        );
                        assert!(y == 100 || v == 100 || x + (a as f32 * scale).round() as i32 + 12 <= u);
                        assert!((0.67..=1.).contains(&scale));
                        last_y = y;
                    }
                    assert_eq!(last_y, 0);
                }
            }
        }
    }

    #[test]
    fn small_shortfall_pushes_exactly_one_pixel() {
        // 初始左侧 399，主栏连同间距需要 400。
        let row = DwellRow::new((-998, 0), -499, 12, 92, 388, 200);
        let [(x, y), (u, v)] = row.frame(388, 200, 100, PEAK).0;
        let [_, (end, _)] = row.frame(388, 200, 100, 1.).0;
        assert_eq!((x, u, end), (-998, -599, -598));
        assert!(y < 0 && v == 0);
    }

    #[test]
    fn local_center_survives_asymmetric_corridor_and_long_primary() {
        let mut row = DwellRow::new((-1820, -360), -960, 12, 92, 3200, 300);
        row.fit_slots(92, [70, 6], |w| (w / 50) as usize);
        assert_eq!(row.primary, 790);
        for i in 0..=100 {
            let t = i as f32 / 100.;
            let [(x, y), local] = row.frame(440, 300, 80, t).0;
            assert!((-1110..=-1098).contains(&local.0));
            if t <= 0.18 || t == 1. { assert_eq!(local, (-1110, 0)); }
            assert_eq!(x, -1562);
            assert!((-15..=80).contains(&y));
        }
        assert_eq!(row.frame(row.primary, 300, 80, 1.).0, [(-1820, 0), (-1018, 0)]);
    }

    #[test]
    fn rise_then_push_then_settle() {
        let row = DwellRow::new((0, 1440), 720, 12, 92, 640, 300);
        let at = |t| row.frame(640, 300, 100, t);
        let ([(x, y), (start, _)], scale) = at(PEAK);
        assert_eq!(x, 0);
        assert!((-20..=-16).contains(&y));
        assert!(start > 570 && start < 610);
        assert!(scale < 1.);
        let ([(.., down), (push, _)], _) = at(0.51);
        let ([(.., land), (max, _)], _) = at(0.67);
        let ([(.., rest), (end, _)], full) = at(1.);
        assert!(y < down && down < land && land > 0);
        assert!(start < push && push < end && end < max);
        assert_eq!((rest, end, full), (0, 652, 1.));
    }

    #[test]
    fn dwell_right_neighbor_pushes_left_with_exact_visible_gap() {
        for (left, right, center) in [(-1820, -360, -960), (0, 912, 456), (10, 201, 100)] {
            let row = DwellRow::from_side(true, (left,right), center, 12, 92, 790, 301);
            let (a,b) = (row.primary.min(790),row.local.min(301));
            let home = (center - b / 2).clamp(left, right - b);
            assert_eq!(row.frame(a,b,100,0.).0[1].0, home);
            for n in 0..=150 {
                let ([(x,y),(local,dy)],scale) = row.frame(a,b,100,n as f32/150.);
                let visible = (a as f32 * scale).round() as i32;
                assert!(x >= left && x + visible <= right);
                assert!((left..=home).contains(&local));
                assert!(y == 100 || dy == 100 || local + b + 12 <= x);
            }
        }
    }

    #[test]
    fn dwell_handoff_keeps_moving_across_apex() {
        for (width, a, b) in [(1440, 640, 300), (912, 500, 400)] {
            let row = DwellRow::new((0, width), width / 2, 12, 92, a, b);
            for hz in [60, 120, 144] {
                let frames = (0.48 * hz as f32).round() as i32;
                let x = |i| row.frame(a, b, 100, i as f32 / frames as f32).0[1].0;
                for i in 2..frames {
                    let t = i as f32 / frames as f32;
                    if (0.26..0.61).contains(&t) {
                        assert!(x(i) > x(i - 2), "width={width} hz={hz} frame={i}");
                    }
                }
            }
        }
    }

    #[test]
    fn edge_rebounds_inside_corridor() {
        let row = DwellRow::new((0, 912), 456, 12, 92, 500, 400);
        let at = |t| row.frame(500, 400, 100, t).0[1].0;
        assert_eq!(at(1.), 512);
        assert!(at(0.86) < at(1.));
    }

    #[test]
    fn spring_lifts_and_settles() {
        for hz in [30, 60, 144] {
            let mut s = dock_spring(0.);
            s.set_target(1.);
            let mut peak = 0f32;
            for _ in 0..hz * 2 {
                s.step(1. / hz as f32);
                peak = peak.max(s.value);
            }
            assert!(dock_preview_lift(peak, 96.) > 0 && dock_entry_lift(peak) > 0.);
            assert!(s.is_settled() && dock_preview_lift(s.value, 96.) == 0);
            assert!(dock_transition((1. - peak) * 100., 100.).0 < 0);
        }
    }

    #[test]
    fn reverse_and_reduced_motion() {
        let mut motion = DwellMotion::default();
        motion.advance(0.12, true);
        motion.closing = true;
        motion.advance(0.04, true);
        assert!((motion.phase - 0.125).abs() < 0.001);
        motion.advance(0.01, false);
        assert_eq!(motion.phase, 0.);
        motion.closing = false;
        motion.advance(0.01, false);
        assert_eq!(motion.phase, 1.);
    }
}
