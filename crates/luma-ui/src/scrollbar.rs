#[cfg(windows)]
use crate::{LumaCanvas, Rgba};
use crate::{RectF, current_motion_budget};

pub const SCROLLBAR_HOT: f32 = 30.;
pub const SCROLLBAR_HIT: f32 = 16.;
pub const SCROLLBAR_CENTER: f32 = 11.;
pub const SCROLLBAR_OPEN: f32 = 10.;
pub const SCROLLBAR_CLOSED: f32 = 4.;

const HOT: f32 = SCROLLBAR_HOT;
const HIT: f32 = SCROLLBAR_HIT;
const CENTER: f32 = SCROLLBAR_CENTER;
const OPEN: f32 = SCROLLBAR_OPEN;
const CLOSED: f32 = SCROLLBAR_CLOSED;

/// 滚动条方向：支持纵向（右侧边缘）与横向（底部边缘），共用同一套动效与命中逻辑。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ScrollOrientation {
    #[default]
    Vertical,
    Horizontal,
}

/// 按视口、最大滚动距离和偏移计算纵向或横向滚动条几何，单位为 DIP。
#[derive(Clone, Copy, Debug)]
pub struct ScrollMetrics {
    orientation: ScrollOrientation,
    view: RectF,
    max: f32,
    pos: f32,
    thumb: f32,
    padding: f32,
}

impl Default for ScrollMetrics {
    fn default() -> Self {
        Self {
            orientation: ScrollOrientation::Vertical,
            view: RectF::new(0., 0., 0., 0.),
            max: 0.,
            pos: 0.,
            thumb: 0.,
            padding: 0.,
        }
    }
}

impl ScrollMetrics {
    /// 构建纵向滚动条度量（保持与历史调用方 100% 兼容）。
    pub fn new(view: RectF, max: f32, offset: f32) -> Self {
        Self::with_orientation(ScrollOrientation::Vertical, view, max, offset)
    }

    /// 显式构建纵向滚动条度量。
    pub fn vertical(view: RectF, max: f32, offset: f32) -> Self {
        Self::with_orientation(ScrollOrientation::Vertical, view, max, offset)
    }

    /// 显式构建横向滚动条度量（紧贴 `view.bottom()`，命中高度至少 `16 DIP`）。
    pub fn horizontal(view: RectF, max: f32, offset: f32) -> Self {
        Self::with_orientation(ScrollOrientation::Horizontal, view, max, offset)
    }

    /// 按方向构建滚动条度量。
    pub fn with_orientation(
        orientation: ScrollOrientation,
        view: RectF,
        max: f32,
        offset: f32,
    ) -> Self {
        let (cross_len, main_len, main_origin) = match orientation {
            ScrollOrientation::Vertical => (view.w, view.h, view.y),
            ScrollOrientation::Horizontal => (view.h, view.w, view.x),
        };
        let valid = cross_len >= HIT
            && main_len >= 12.
            && max > 0.
            && [view.x, view.y, view.w, view.h, max, offset]
                .into_iter()
                .all(f32::is_finite);
        if !valid {
            return Self {
                orientation,
                view,
                max: 0.,
                pos: 0.,
                thumb: 0.,
                padding: 0.,
            };
        }
        let thumb = (main_len * (main_len / (main_len + max)))
            .max(34.)
            .min(main_len - 6.);
        let pos = main_origin + (main_len - thumb) * (offset / max).clamp(0., 1.);
        Self {
            orientation,
            view,
            max,
            pos,
            thumb,
            padding: 0.,
        }
    }

    /// 用主轴两端留白扩展命中区域，保留原轨道长度。
    pub fn with_vertical_padding(mut self, padding: f32) -> Self {
        self.padding = padding.max(0.);
        self
    }

    /// `with_vertical_padding` 的方向无关别名，同时适用于纵向与横向滚动条。
    pub fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding.max(0.);
        self
    }

    pub fn orientation(self) -> ScrollOrientation {
        self.orientation
    }

    pub fn is_scrollable(self) -> bool {
        self.max > 0.
    }

    pub fn max(self) -> f32 {
        self.max
    }

    /// 返回无障碍命中区域（细条 4px 展开至 10px，但命中区始终为 `16px >= 14px`）。
    pub fn hit_rect(self) -> RectF {
        if self.max <= 0. {
            return RectF::new(0., 0., 0., 0.);
        }
        match self.orientation {
            ScrollOrientation::Vertical => RectF::new(
                self.view.right() - HIT,
                self.view.y - self.padding,
                HIT,
                self.view.h + self.padding * 2.,
            ),
            ScrollOrientation::Horizontal => RectF::new(
                self.view.x - self.padding,
                self.view.bottom() - HIT,
                self.view.w + self.padding * 2.,
                HIT,
            ),
        }
    }

    fn near(self, x: f32, y: f32) -> bool {
        if self.max <= 0. {
            return false;
        }
        match self.orientation {
            ScrollOrientation::Vertical => {
                x >= self.view.x.max(self.view.right() - HOT)
                    && x < self.view.right()
                    && y >= self.view.y - self.padding
                    && y <= self.view.bottom() + self.padding
            }
            ScrollOrientation::Horizontal => {
                y >= self.view.y.max(self.view.bottom() - HOT)
                    && y < self.view.bottom()
                    && x >= self.view.x - self.padding
                    && x <= self.view.right() + self.padding
            }
        }
    }

    fn in_hit(self, x: f32, y: f32) -> bool {
        if !self.near(x, y) {
            return false;
        }
        match self.orientation {
            ScrollOrientation::Vertical => x >= self.view.right() - HIT,
            ScrollOrientation::Horizontal => y >= self.view.bottom() - HIT,
        }
    }

    fn axis_coord(self, x: f32, y: f32) -> f32 {
        match self.orientation {
            ScrollOrientation::Vertical => y,
            ScrollOrientation::Horizontal => x,
        }
    }

    fn offset(self, coord: f32, grab: f32) -> f32 {
        let (main_origin, main_len) = match self.orientation {
            ScrollOrientation::Vertical => (self.view.y, self.view.h),
            ScrollOrientation::Horizontal => (self.view.x, self.view.w),
        };
        let span = (main_len - self.thumb).max(1.);
        let progress = (coord - main_origin - self.thumb * grab) / span;
        progress.clamp(0., 1.) * self.max
    }

    pub fn bounds(self, thickness: f32) -> RectF {
        match self.orientation {
            ScrollOrientation::Vertical => RectF::new(
                self.view.right() - CENTER - thickness * 0.5,
                self.pos,
                thickness,
                self.thumb,
            ),
            ScrollOrientation::Horizontal => RectF::new(
                self.pos,
                self.view.bottom() - CENTER - thickness * 0.5,
                self.thumb,
                thickness,
            ),
        }
    }

    #[cfg(windows)]
    fn track_bounds(self) -> RectF {
        match self.orientation {
            ScrollOrientation::Vertical => RectF::new(self.bounds(OPEN).x, self.view.y, OPEN, self.view.h),
            ScrollOrientation::Horizontal => RectF::new(self.view.x, self.bounds(OPEN).y, self.view.w, OPEN),
        }
    }
}

/// 通用滚动条控件（`LumaScrollBar`），支持纵向与横向：
/// 靠近时 0.12s 平滑放大至 `10px`，离开时 0.17s 自动缩回至 `4px`；
/// 拖动期间保持展开；减少动效时瞬时切换。
#[derive(Clone, Default, Debug)]
pub struct ScrollBar {
    hover: bool,
    grab: Option<f32>,
    progress: f32,
    dirty: bool,
}

/// `luma-ui` 顶层导出的通用滚动条别名。
pub type LumaScrollBar = ScrollBar;

impl ScrollBar {
    /// 更新悬停，拖动期间返回新的滚动距离。
    pub fn move_to(&mut self, m: ScrollMetrics, x: f32, y: f32) -> Option<f32> {
        self.hover = m.near(x, y);
        if self.dragging() {
            self.progress = 1.;
        }
        let coord = m.axis_coord(x, y);
        if m.max == 0. || !coord.is_finite() {
            return None;
        }
        self.grab.map(|grab| m.offset(coord, grab))
    }

    /// 仅根据指针位置刷新接近/悬停状态（不触发拖拽偏移，适用于在 `draw_list_view` 中同步）。
    pub fn set_hover_from_cursor(&mut self, m: ScrollMetrics, cursor: Option<(f32, f32)>) {
        self.hover = cursor.is_some_and(|(x, y)| m.near(x, y));
        if self.dragging() {
            self.progress = 1.;
        }
    }

    /// 按住滑块时保留抓取点，点按轨道时将滑块中心移到指针。
    pub fn press(&mut self, m: ScrollMetrics, x: f32, y: f32) -> Option<f32> {
        if !m.in_hit(x, y) {
            return None;
        }
        let coord = m.axis_coord(x, y);
        let grab = if (m.pos..=m.pos + m.thumb).contains(&coord) {
            (coord - m.pos) / m.thumb
        } else {
            0.5
        };
        self.hover = true;
        self.grab = Some(grab);
        self.progress = 1.;
        self.dirty = true;
        Some(m.offset(coord, grab))
    }

    pub fn release(&mut self) {
        self.dirty |= self.grab.take().is_some();
    }

    pub fn leave(&mut self) {
        self.hover = false;
    }

    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    pub fn is_hovered(&self) -> bool {
        self.hover
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    pub fn thickness(&self) -> f32 {
        self.style().0
    }

    pub fn is_animating(&self) -> bool {
        if self.hover || self.dragging() {
            self.progress < 1.
        } else {
            self.progress > 0.
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        self.advance(dt, current_motion_budget().allows_hover_repaint)
    }

    fn advance(&mut self, dt: f32, animated: bool) -> bool {
        let old = self.progress;
        let on = self.hover || self.dragging();
        let dt = dt.max(0.);
        self.progress = if !animated {
            if on { 1. } else { 0. }
        } else if on {
            (old + dt / 0.12).min(1.)
        } else {
            (old - dt / 0.17).max(0.)
        };
        std::mem::take(&mut self.dirty) || self.progress != old
    }

    fn style(&self) -> (f32, f32) {
        let progress = if self.dragging() { 1. } else { self.progress };
        let t = 1. - (1. - progress).powi(3);
        (CLOSED + (OPEN - CLOSED) * t, t)
    }

    #[cfg(windows)]
    pub fn draw(&self, c: &LumaCanvas, m: ScrollMetrics, ink: Rgba) {
        self.draw_styled(c, m, ink, ink, 1.0);
    }

    #[cfg(windows)]
    pub fn draw_styled(
        &self,
        c: &LumaCanvas,
        m: ScrollMetrics,
        idle_ink: Rgba,
        active_ink: Rgba,
        alpha: f32,
    ) {
        if m.max == 0. {
            return;
        }
        let (thickness, t) = self.style();
        if t > 0. {
            let track = m.track_bounds();
            c.fill_rounded(track, OPEN * 0.5, idle_ink.mul_alpha(0.105 * t * alpha));
        }
        let opacity = if self.dragging() {
            0.92
        } else {
            0.38 + t * 0.42
        };
        let ink = if self.dragging() {
            active_ink
        } else {
            Rgba::lerp(idle_ink, active_ink, t * 0.65)
        };
        c.fill_rounded(m.bounds(thickness), thickness * 0.5, ink.mul_alpha(opacity * alpha));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(max: f32, offset: f32) -> ScrollMetrics {
        ScrollMetrics::new(RectF::new(550., 56., 550., 594.), max, offset)
    }

    fn hmetrics(max: f32, offset: f32) -> ScrollMetrics {
        ScrollMetrics::horizontal(RectF::new(40., 100., 600., 300.), max, offset)
    }

    #[test]
    fn hover_reports_only_pending_motion() {
        let m = metrics(1500., 0.);
        let mut bar = ScrollBar::default();
        bar.move_to(m, 780., 126.);
        assert!(!bar.is_animating());
        bar.move_to(m, 1075., 126.);
        assert!(bar.is_animating());
        bar.advance(0.06, true);
        assert!(bar.is_animating());
        bar.advance(0.07, true);
        assert!(!bar.is_animating());
        bar.leave();
        assert!(bar.is_animating());
        bar.advance(0.18, true);
        assert!(!bar.is_animating());
        bar.move_to(m, 1080., 120.);
        bar.advance(0.01, false);
        assert!(!bar.is_animating());
    }

    #[test]
    fn hover_and_press_use_the_same_right_edge() {
        let m = metrics(257. * 22., 0.);
        let mut bar = ScrollBar::default();
        assert_eq!(m.bounds(CLOSED).x, 1087.);
        assert_eq!(m.bounds(OPEN).x, 1084.);
        assert!(bar.move_to(m, 1070., 56.).is_none());
        assert!(bar.hover);
        assert!(bar.press(m, 1083., 56.).is_none());
        assert!(bar.press(m, 1100., 56.).is_none());
        assert!(bar.press(m, 1084., 55.).is_none());
        assert!(bar.press(m.with_vertical_padding(5.), 1084., 51.).is_some());
        bar.release();
        assert!(bar.press(m, 1084., 56.).is_some());
        assert!(bar.dragging());
    }

    #[test]
    fn drag_preserves_grab_across_history_lengths_and_clamps_outside() {
        for rows in [1, 20, 257, 6000] {
            for offset in [0, rows / 2, rows] {
                let max = rows as f32 * 22.;
                let m = metrics(max, offset as f32 * 22.);
                for grab in [0., 0.4, 1.] {
                    let mut bar = ScrollBar::default();
                    let y = m.pos + grab * m.thumb;
                    let pressed = bar.press(m, 1089., y).unwrap();
                    assert_eq!((pressed / 22.).round() as i32, offset);
                    assert_eq!(bar.move_to(m, -200., -100.), Some(0.));
                    assert_eq!(bar.move_to(m, 1200., 900.), Some(max));
                    bar.release();
                    assert!(!bar.dragging());
                    assert!(bar.move_to(m, 1089., y).is_none());
                }
            }
        }
    }

    #[test]
    fn disabled_and_narrow_views_do_not_capture() {
        let mut bar = ScrollBar::default();
        for m in [
            metrics(0., 0.),
            metrics(3., f32::NAN),
            metrics(f32::INFINITY, 0.),
            ScrollMetrics::new(RectF::new(1090., 0., 10., 100.), 300., 0.),
            ScrollMetrics::new(RectF::new(0., 55., 1100., 10.), 300., 0.),
        ] {
            assert!(bar.press(m, 1091., 59.).is_none());
            assert!(!bar.dragging());
        }
        let narrow = ScrollMetrics::new(RectF::new(1082., 0., 18., 100.), 300., 0.);
        assert!(!narrow.near(1079., 50.));
        assert_eq!(bar.press(narrow, 1089., 50.), Some(150.));
    }

    #[test]
    fn hover_eases_and_stops_and_reduced_motion_snaps() {
        let mut bar = ScrollBar::default();
        let m = metrics(500., 0.);
        bar.move_to(m, 1076., 120.);
        assert!(bar.advance(0.03, true));
        assert!(bar.style().0 > CLOSED && bar.style().0 < OPEN);
        assert!(bar.advance(0.12, true));
        assert_eq!(bar.style().0, OPEN);
        assert!(!bar.advance(0.03, true));
        bar.leave();
        assert!(bar.advance(0.18, true));
        assert_eq!(bar.style().0, CLOSED);
        assert!(!bar.advance(0.1, true));
        bar.move_to(m, 1088., 120.);
        assert!(bar.advance(0.001, false));
        assert_eq!(bar.style().0, OPEN);
        bar.press(m, 1088., 120.);
        bar.leave();
        assert!(bar.advance(0.03, false));
        assert_eq!(bar.style().0, OPEN);
        assert!(!bar.advance(0.03, false));
        bar.release();
        assert!(bar.advance(0.001, false));
        assert_eq!(bar.style().0, CLOSED);
        assert!(!bar.advance(0.03, false));
    }

    #[test]
    fn horizontal_proximity_expand_collapse_drag_and_reduced_motion() {
        let m = hmetrics(900., 0.);
        assert_eq!(m.orientation(), ScrollOrientation::Horizontal);
        assert!(m.hit_rect().h >= 14.0);
        assert!(metrics(900., 0.).hit_rect().w >= 14.0);

        let mut bar = LumaScrollBar::default();
        // Far from bottom edge -> stays CLOSED
        bar.move_to(m, 200., 200.);
        assert!(!bar.is_hovered());
        assert_eq!(bar.thickness(), CLOSED);

        // Approach bottom edge (within HOT = 30px of y=400) -> expands to OPEN
        bar.move_to(m, 200., 380.);
        assert!(bar.is_hovered());
        assert!(bar.advance(0.05, true));
        assert!(bar.thickness() > CLOSED && bar.thickness() < OPEN);
        assert!(bar.advance(0.10, true));
        assert_eq!(bar.thickness(), OPEN);

        // Leave -> collapses back to CLOSED
        bar.leave();
        assert!(bar.advance(0.20, true));
        assert_eq!(bar.thickness(), CLOSED);

        // Press inside bottom HIT zone (y >= 384) -> dragging stays OPEN even after leave()
        let pressed = bar.press(m, 120., 390.);
        assert!(pressed.is_some());
        assert!(bar.dragging());
        assert_eq!(bar.thickness(), OPEN);
        bar.leave();
        bar.advance(0.30, true);
        assert_eq!(bar.thickness(), OPEN);

        // Dragging clamps to [0, max]
        assert_eq!(bar.move_to(m, -500., 390.), Some(0.));
        assert_eq!(bar.move_to(m, 2000., 390.), Some(900.));

        // Release -> collapses back to CLOSED
        bar.release();
        bar.advance(0.20, true);
        assert_eq!(bar.thickness(), CLOSED);

        // Reduced motion snaps immediately
        bar.move_to(m, 200., 385.);
        assert!(bar.advance(0.001, false));
        assert_eq!(bar.thickness(), OPEN);
        bar.leave();
        assert!(bar.advance(0.001, false));
        assert_eq!(bar.thickness(), CLOSED);
    }

    #[test]
    fn dragging_stays_expanded_when_pointer_moves_far_away() {
        let m = metrics(1200., 200.);
        let mut bar = ScrollBar::default();
        assert!(bar.press(m, 1089., 120.).is_some());
        assert_eq!(bar.thickness(), OPEN);
        // Move pointer far to the left horizontally while still dragging
        assert!(bar.move_to(m, 100., 300.).is_some());
        bar.set_hover_from_cursor(m, Some((100., 300.)));
        bar.advance(0.25, true);
        assert!(bar.dragging());
        assert_eq!(bar.thickness(), OPEN);
        // Release -> collapses smoothly back to CLOSED
        bar.release();
        bar.advance(0.25, true);
        assert_eq!(bar.thickness(), CLOSED);
    }
}
