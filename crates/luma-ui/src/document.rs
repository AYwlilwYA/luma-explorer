use crate::{ButtonTone, LumaCanvas, LumaPalette, RectF, TextStyle};

pub fn next_page(page: u16, count: u32, delta: i32) -> Option<u16> {
    let next = u16::try_from(i32::from(page).checked_add(delta)?).ok()?;
    (u32::from(next) < count && next != page).then_some(next)
}
#[derive(Default)]
pub struct Pager {
    motion: crate::motion::HoverDeck<i32>,
    arrival: Option<shell_core::anim::SharedAxisAnim>,
    pending: Option<u16>,
}

impl Pager {
    pub fn pending(&mut self, displayed: u16, requested: u16) {
        self.pending = (displayed != requested).then_some(requested);
    }

    pub fn arrive(&mut self, from: u16, to: u16, motion: u8) {
        self.pending = None;
        self.arrival = None;
        if from == to || motion == 0 {
            return;
        }
        let mut axis = shell_core::anim::SharedAxisAnim::settled();
        axis.trigger(if to > from { 1 } else { -1 }, 155.);
        self.arrival = axis.active.then_some(axis);
    }

    /// 翻页时保留纸面亮度，减少连续切页的明暗闪烁。
    pub fn frame(&self) -> (f32, f32) {
        let Some(axis) = &self.arrival else {
            return (0., 1.);
        };
        let (dx, _, opacity) = axis.eval();
        (dx * 0.55, 0.84 + 0.16 * opacity)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let moving = self.arrival.is_some();
        if let Some(axis) = &mut self.arrival {
            if !axis.step(dt) {
                self.arrival = None;
            }
        }
        self.motion.tick(dt) || moving
    }
    pub fn active(&self) -> bool {
        self.arrival.is_some() || self.motion.is_animating()
    }

    pub fn draw(
        &mut self,
        pal: &LumaPalette,
        press: Option<(f32, f32)>,
        c: &LumaCanvas,
        l: f32,
        r: f32,
        y: f32,
        page: u16,
        count: u32,
        mouse: (f32, f32),
    ) -> Vec<(RectF, i32)> {
        let (mut hot, mut down) = (None, None);
        let mut active = Vec::new();
        let width = if r - l < 220. { 34. } else { 62. };
        for (d, x, name) in [(-1, l, "上一页"), (1, r - width, "下一页")] {
            let rect = RectF::new(x, y, width, 28.);
            let enabled = next_page(self.pending.unwrap_or(page), count, d).is_some();
            let title = if width >= 60. {
                name
            } else if d == -1 {
                "‹"
            } else {
                "›"
            };
            if enabled && rect.contains(mouse.0, mouse.1) {
                hot = Some(d);
                if press.is_some_and(|(x, y)| rect.contains(x, y)) {
                    down = Some(d);
                }
            }
            c.draw_button(
                rect,
                title,
                ButtonTone::Secondary,
                pal,
                self.motion.hover_amount(d),
                self.motion.press_amount(d),
                if enabled { 1. } else { 0.36 },
            );
            if enabled {
                active.push((rect, d))
            }
        }
        let label = match self.pending {
            Some(target) => format!("{} → {}", u32::from(page) + 1, u32::from(target) + 1),
            None => format!("{} / {}", u32::from(page) + 1, count),
        };
        let (dx, _) = self.frame();
        c.draw_text_vcenter(
            &label,
            RectF::new(
                ((l + r) * 0.5 + dx * 0.4 - label.chars().count() as f32 * 3.3).max(l + width + 2.),
                y,
                (r - l - 2. * width - 4.).max(0.),
                28.,
            ),
            TextStyle::Caption,
            pal.text_secondary,
        );
        self.motion.set_hovered(hot);
        self.motion.set_pressed(down);
        active
    }
}
#[test]
fn page_boundaries_do_not_clear_the_document() {
    assert_eq!(next_page(0, 2, -1), None);
    assert_eq!(next_page(0, 2, 1), Some(1));
    assert_eq!(next_page(1, 2, 1), None);
    assert_eq!(next_page(u16::MAX, 100000, 1), None);
}

#[test]
fn reversing_and_reduced_motion_settle_on_target() {
    let mut pager = Pager::default();
    pager.pending(0, 1);
    assert_eq!(next_page(pager.pending.unwrap(), 3, -1), Some(0));
    pager.arrive(0, 1, 2);
    assert!(pager.pending.is_none());
    assert!(pager.frame().0 >= 0.);
    pager.tick(0.02);
    pager.arrive(1, 0, 2);
    assert!(pager.frame().0 <= 0.);
    for _ in 0..12 {
        pager.tick(0.02);
    }
    assert_eq!(pager.frame(), (0., 1.));
    pager.arrive(1, 2, 0);
    assert!(!pager.active());
}

// 缩放以整页为起点。平移坐标相对于视口中心，缩放中途可直接接管。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewAction {
    Smaller,
    Fit,
    Width,
    Larger,
}
#[derive(Clone, Copy, Debug, Default)]
struct Pose {
    scale: f32,
    x: f32,
    y: f32,
}
#[derive(Default)]
pub struct PageView {
    vertical: crate::ScrollBar,
    horizontal: crate::ScrollBar,
    viewport: RectF,
    image: (f32, f32),
    now: Pose,
    target: Pose,
    width_mode: bool,
    drag: Option<(f32, f32)>,
    double_down: bool,
    pressed: Option<ViewAction>,
    buttons: Vec<(RectF, ViewAction)>,
    hover: crate::motion::HoverDeck<ViewAction>,
}
impl PageView {
    // 轨道放在纸面与弹窗边缘之间，避免遮字和挤占翻页按钮。
    fn tracks(&self) -> (crate::ScrollMetrics, crate::ScrollMetrics) {
        let v = self.viewport;
        let (x, y) = self.limits(self.now.scale);
        let max = |half: f32| if half > 0.25 { 2. * half } else { 0. };
        (
            crate::ScrollMetrics::vertical(
                RectF::new(v.x, v.y, v.w + 19., v.h),
                max(y),
                y - self.now.y,
            ),
            crate::ScrollMetrics::horizontal(
                RectF::new(v.x, v.y, v.w, v.h + 16.),
                max(x),
                x - self.now.x,
            ),
        )
    }
    fn move_track(&mut self, x: f32, y: f32, press: bool) -> bool {
        let (v, h) = self.tracks();
        let move_axis = |bar: &mut crate::ScrollBar, m| {
            if press {
                bar.press(m, x, y)
            } else {
                bar.move_to(m, x, y)
            }
        };
        if let Some(value) = move_axis(&mut self.vertical, v) {
            self.set(
                Pose {
                    y: v.max() * 0.5 - value,
                    ..self.now
                },
                false,
            );
        } else if let Some(value) = move_axis(&mut self.horizontal, h) {
            self.set(
                Pose {
                    x: h.max() * 0.5 - value,
                    ..self.now
                },
                false,
            );
        } else {
            return false;
        }
        true
    }
    fn base(&self) -> (f32, f32) {
        let (w, h) = self.image;
        let f = (self.viewport.w / w.max(1.))
            .min(self.viewport.h / h.max(1.))
            .min(1.);
        (w * f, h * f)
    }
    fn limits(&self, scale: f32) -> (f32, f32) {
        let (w, h) = self.base();
        (
            (w * scale - self.viewport.w).max(0.) * 0.5,
            (h * scale - self.viewport.h).max(0.) * 0.5,
        )
    }
    fn clamp(&self, p: Pose) -> Pose {
        let (x, y) = self.limits(p.scale);
        Pose {
            x: p.x.clamp(-x, x),
            y: p.y.clamp(-y, y),
            ..p
        }
    }
    pub fn configure(&mut self, viewport: RectF, image: (f32, f32)) {
        if self.image == image && self.viewport == viewport {
            return;
        }
        self.image = image;
        self.viewport = viewport;
        if self.width_mode {
            self.action(ViewAction::Width, false)
        } else {
            self.target.scale = self.target.scale.max(1.);
            self.target = self.clamp(self.target);
            self.now = self.target;
        }
    }
    pub fn rect(&self) -> RectF {
        let v = self.viewport;
        let (w, h) = self.base();
        let (w, h) = (w * self.now.scale, h * self.now.scale);
        RectF::new(
            v.x + (v.w - w) * 0.5 + self.now.x,
            v.y + (v.h - h) * 0.5 + self.now.y,
            w,
            h,
        )
    }
    pub fn page_changed(&mut self) {
        self.target.y = self.limits(self.target.scale).1;
        self.now = self.target;
    }
    pub fn active(&self) -> bool {
        self.hover.is_animating()
            || self.vertical.is_animating()
            || self.horizontal.is_animating()
            || self.moving()
    }
    fn moving(&self) -> bool {
        (self.now.scale - self.target.scale).abs() > 0.0005
            || (self.now.x - self.target.x).abs() > 0.1
            || (self.now.y - self.target.y).abs() > 0.1
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        let dirty =
            self.hover.tick(dt) | self.vertical.tick(dt) | self.horizontal.tick(dt) | self.moving();
        let t = 1. - (-dt * 32.).exp();
        self.now.scale += (self.target.scale - self.now.scale) * t;
        self.now.x += (self.target.x - self.now.x) * t;
        self.now.y += (self.target.y - self.now.y) * t;
        self.now = self.clamp(self.now);
        if !self.moving() {
            self.now = self.target
        }
        dirty
    }
    fn set(&mut self, p: Pose, animate: bool) {
        self.target = self.clamp(p);
        if !animate || !self.moving() {
            self.now = self.target
        }
    }
    pub fn scale(&self) -> f32 {
        self.target.scale
    }
    fn zoom(&mut self, factor: f32, x: f32, y: f32, animate: bool) {
        let v = self.viewport;
        let old = self.target;
        let scale = (old.scale * factor).clamp(1., 12.);
        let ratio = scale / old.scale.max(1.);
        let ax = x - v.x - v.w / 2.;
        let ay = y - v.y - v.h / 2.;
        self.width_mode = false;
        self.set(
            Pose {
                scale,
                x: ax + (old.x - ax) * ratio,
                y: ay + (old.y - ay) * ratio,
            },
            animate,
        )
    }
    pub fn action(&mut self, a: ViewAction, animate: bool) {
        use ViewAction::*;
        let v = self.viewport;
        match a {
            Smaller | Larger => self.zoom(
                if a == Larger { 1.25 } else { 0.8 },
                v.x + v.w / 2.,
                v.y + v.h / 2.,
                animate,
            ),
            Width | Fit => {
                self.width_mode = a == Width;
                let scale = if self.width_mode {
                    (v.w / self.base().0.max(1.)).clamp(1., 12.)
                } else {
                    1.
                };
                self.set(
                    Pose {
                        scale,
                        x: 0.,
                        y: self.limits(scale).1,
                    },
                    animate,
                );
            }
        }
    }
    pub fn wheel(
        &mut self,
        x: f32,
        y: f32,
        delta: f32,
        ctrl: bool,
        shift: bool,
        animate: bool,
    ) -> bool {
        let (v, h) = self.tracks();
        let over_h = h.is_scrollable() && h.hit_rect().contains(x, y);
        if !self.viewport.contains(x, y)
            && !over_h
            && !(v.is_scrollable() && v.hit_rect().contains(x, y))
        {
            return false;
        }
        if ctrl {
            self.zoom(1.25_f32.powf(delta / 120.), x, y, animate)
        } else {
            let mut p = self.target;
            if shift || over_h || self.limits(p.scale).1 == 0. {
                p.x += delta * 0.65
            } else {
                p.y += delta * 0.65
            }
            self.set(p, animate)
        }
        true
    }
    fn hit(&self, x: f32, y: f32) -> Option<ViewAction> {
        self.buttons
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| *a)
    }
    pub fn down(&mut self, x: f32, y: f32, double: bool, animate: bool) -> bool {
        if self.move_track(x, y, true) {
            return true;
        }
        self.pressed = self.hit(x, y);
        if self.pressed.is_some() {
            return true;
        }
        if !self.viewport.contains(x, y) {
            return false;
        }
        if double {
            self.double_down = true;
            if self.scale() > 1.01 {
                self.action(ViewAction::Fit, animate)
            } else {
                self.zoom(2., x, y, animate)
            }
        } else {
            self.drag = Some((x, y));
            self.target = self.now;
        }
        true
    }
    pub fn captured(&self) -> bool {
        self.vertical.dragging()
            || self.horizontal.dragging()
            || self.drag.is_some()
            || self.pressed.is_some()
            || self.double_down
    }
    pub fn pan(&mut self, x: f32, y: f32) {
        if self.move_track(x, y, false) {
            return;
        }
        if let Some((px, py)) = self.drag {
            self.drag = Some((x, y));
            self.set(
                Pose {
                    x: self.now.x + x - px,
                    y: self.now.y + y - py,
                    ..self.now
                },
                false,
            )
        }
    }
    pub fn cancel(&mut self) {
        self.vertical.release();
        self.horizontal.release();
        self.drag = None;
        self.pressed = None;
        self.double_down = false;
        self.hover.set_pressed(None);
    }
    pub fn up(&mut self, x: f32, y: f32, animate: bool) {
        let pressed = self.pressed;
        self.cancel();
        if let Some(a) = pressed
            && self.hit(x, y) == Some(a)
        {
            self.action(a, animate)
        }
    }
    pub fn sample(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        area: RectF,
        mouse: (f32, f32),
    ) -> Vec<(RectF, ViewAction)> {
        let frame = RectF::new(
            area.x,
            area.y + 36.,
            (area.w - 19.).max(1.),
            (area.h - 52.).max(1.),
        );
        self.configure(frame, (600., 800.));
        let page = self.rect();
        c.push_clip(frame);
        c.fill_rect(frame, p.sidebar_bg);
        c.fill_rect(page, p.card_border);
        let unit = page.w / 100.;
        for row in 0..13 {
            let w = if row % 4 == 0 { 50. } else { 80. };
            c.fill_rect(
                RectF::new(
                    page.x + 10. * unit,
                    page.y + (10. + row as f32 * 9.) * unit,
                    w * unit,
                    3. * unit,
                ),
                if row % 4 == 0 {
                    p.accent
                } else {
                    p.text_secondary
                },
            );
        }
        c.pop_clip();
        self.toolbar(c, p, area, mouse)
    }
    pub fn toolbar(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        area: RectF,
        mouse: (f32, f32),
    ) -> Vec<(RectF, ViewAction)> {
        use ViewAction::*;
        let (v, h) = self.tracks();
        for (bar, m) in [(&mut self.vertical, v), (&mut self.horizontal, h)] {
            bar.set_hover_from_cursor(m, Some(mouse));
            bar.draw_styled(c, m, p.text_secondary, p.accent, 1.);
        }
        self.buttons.clear();
        let mut x = area.x + area.w;
        for (a, w) in [(Larger, 30.), (Width, 52.), (Fit, 52.), (Smaller, 30.)] {
            x -= w;
            if x < area.x {
                self.buttons.clear();
                break;
            }
            self.buttons.push((RectF::new(x, area.y, w, 28.), a));
            x -= 4.;
        }
        let hot = self.hit(mouse.0, mouse.1);
        self.hover.set_hovered(hot);
        self.hover.set_pressed(self.pressed);
        for &(r, a) in &self.buttons {
            let name = match a {
                Smaller => "−",
                Larger => "+",
                Width => "适宽",
                Fit => "整页",
            };
            c.draw_button(
                r,
                name,
                ButtonTone::Secondary,
                p,
                self.hover.hover_amount(a),
                self.hover.press_amount(a),
                1.,
            );
        }
        if x - area.x >= 50. {
            c.draw_text_vcenter(
                &format!("{:.0}%", self.scale() * 100.),
                RectF::new(x - 48., area.y, 48., 28.),
                TextStyle::Caption,
                p.text_secondary,
            );
        }
        self.buttons.clone()
    }
}
#[test]
fn reading_zoom_reverses_and_never_loses_the_page() {
    let mut v = PageView::default();
    v.configure(RectF::new(10., 20., 600., 400.), (900., 1200.));
    assert_eq!(v.rect(), RectF::new(160., 20., 300., 400.));
    v.action(ViewAction::Width, false);
    assert_eq!(v.rect(), RectF::new(10., 20., 600., 800.));
    v.wheel(100., 200., -120., false, false, false);
    assert_eq!(v.rect().y, -58.);
    let f = (200. - v.rect().y) / v.rect().h;
    v.wheel(310., 200., 120., true, false, false);
    assert!(((200. - v.rect().y) / v.rect().h - f).abs() < 0.001);
    assert!(v.down(310., 200., false, false));
    v.pan(-5000., -5000.);
    v.up(0., 0., false);
    assert_eq!(v.rect().y + v.rect().h, 420.);
    v.page_changed();
    assert_eq!(v.rect().y, 20.);
    v.action(ViewAction::Fit, true);
    v.tick(0.016);
    let mid = v.rect();
    v.action(ViewAction::Larger, true);
    assert_eq!(v.rect(), mid);
    for _ in 0..60 {
        v.tick(0.016);
    }
    assert!(!v.active());
    v.action(ViewAction::Fit, false);
    assert_eq!(v.rect().x, 160.);
}

#[test]
fn page_scrollbars_match_both_axes_and_release_capture() {
    let mut v = PageView::default();
    v.configure(RectF::new(10., 20., 600., 400.), (900., 1200.));
    assert!(!v.down(618., 310., false, false));
    v.action(ViewAction::Width, false);
    assert!(v.down(618., 115., false, false));
    assert!(v.captured());
    v.pan(619., 510.);
    assert_eq!(v.rect().y, -380.);
    v.cancel();
    assert!(!v.captured());
    v.action(ViewAction::Larger, false);
    assert!(v.down(270., 426., false, false));
    v.pan(930., 425.);
    v.up(930., 425., false);
    assert_eq!(v.rect().x, -140.);
    assert!(!v.captured());
    v.action(ViewAction::Fit, false);
    assert!(!v.down(270., 426., false, false));
}
