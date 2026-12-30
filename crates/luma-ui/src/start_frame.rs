use crate::widgets::RectF;
#[path = "start_power.rs"]
pub mod power;
#[path = "start_avatar.rs"]
pub mod avatar;

/// 同一投影用于列表绘制和命中。缩放中心锁定在应用栏内。
#[derive(Clone, Copy)]
pub struct LetterList {
    scale: f32,
    shift: (f32, f32),
}

impl LetterList {
    pub fn new(view: RectF, progress: f32, spatial: bool) -> Self {
        let shrink = if spatial {
            0.24 * progress.clamp(0., 1.)
        } else {
            0.
        };
        Self {
            scale: 1. - shrink,
            shift: (
                (view.x + view.w * 0.5) * shrink,
                (view.y + view.h * 0.5) * shrink,
            ),
        }
    }

    pub fn bounds(self, r: RectF) -> RectF {
        RectF::new(
            r.x * self.scale + self.shift.0,
            r.y * self.scale + self.shift.1,
            r.w * self.scale,
            r.h * self.scale,
        )
    }

    #[cfg(windows)]
    pub fn draw(self, canvas: &crate::LumaCanvas, draw: impl FnOnce()) {
        if self.scale == 1. {
            return draw();
        }
        unsafe {
            let rt = &canvas.target;
            let mut base = Default::default();
            rt.GetTransform(&mut base);
            let mut m = base;
            m.M11 *= self.scale;
            m.M12 *= self.scale;
            m.M21 *= self.scale;
            m.M22 *= self.scale;
            m.M31 += self.shift.0 * base.M11 + self.shift.1 * base.M21;
            m.M32 += self.shift.0 * base.M12 + self.shift.1 * base.M22;
            rt.SetTransform(&m);
            draw();
            rt.SetTransform(&base);
        }
    }
}

#[test]
fn letter_list_keeps_center_and_restores_bounds() {
    let r = RectF::new(100., 80., 300., 500.);
    let inner = LetterList::new(r, 0.6, true).bounds(r);
    assert!(inner.w < r.w && inner.h < r.h);
    assert!((inner.x + inner.w * 0.5 - 250.).abs() < 0.001);
    assert!((inner.y + inner.h * 0.5 - 330.).abs() < 0.001);
    assert_eq!(LetterList::new(r, 0.6, false).bounds(r).w, r.w);
    assert_eq!(LetterList::new(r, 0., true).bounds(r).h, r.h);
}

/// 网格从中心展开，字符与热区共用同一格几何。反向时按同一进度退回。
pub fn letter_cell(
    cell: (f32, f32, f32, f32),
    center: (f32, f32),
    progress: f32,
) -> (f32, f32, f32, f32) {
    let (l, t, r, b) = cell;
    let dx = (l + r) * 0.5 - center.0;
    let dy = (t + b) * 0.5 - center.1;
    let lag = ((dx.abs() / (r - l).max(1.) + dy.abs() / (b - t).max(1.)) * 0.048).min(0.28);
    let k = ((progress - lag) / (1. - lag)).clamp(0., 1.);
    if k >= 1. {
        return cell;
    }
    let remain = (1. - k).powi(2);
    let cx = center.0 + dx * (1. - remain * 0.32);
    let cy = center.1 + dy * (1. - remain * 0.32);
    let w = (r - l) * 0.5 * (1. - remain * 0.54);
    let h = (b - t) * 0.5 * (1. - remain * 0.54);
    (cx - w, cy - h, cx + w, cy + h)
}

#[test]
fn letter_cells_settle_and_reverse() {
    let cell = (0., 0., 60., 50.);
    let at = |p| letter_cell(cell, (180., 125.), p);
    assert_eq!(at(1.), cell);
    assert!(at(0.).0 > at(0.6).0 && at(0.6).0 > at(1.).0);
}

/// 退场时按实际遮罩可见度交还底层列表。
pub fn grid_owns_pointer(progress: f32) -> bool {
    1. - (1. - progress.clamp(0., 1.)).powi(3) >= 0.5
}

#[test]
fn grid_releases_pointer_before_invisible_tail() {
    assert!(grid_owns_pointer(0.25));
    assert!(!grid_owns_pointer(0.15));
}

/// 字母矩阵在覆盖列表时阻止底层命中，退出时用有界过渡，避免弹簧尾段挡住输入。
#[derive(Default)]
pub struct LetterZoom {
    pub value: f32,
    from: f32,
    target: f32,
    elapsed: f32,
    duration: f32,
}

impl LetterZoom {
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.elapsed = 0.;
    }
    pub fn set_target(&mut self, target: f32) {
        self.retarget(target, crate::effective_motion_level());
    }
    fn retarget(&mut self, target: f32, motion: u8) {
        if motion == 0 {
            self.snap(target);
            return;
        }
        if self.target == target {
            return;
        }
        self.from = self.value;
        self.target = target;
        self.elapsed = 0.;
        self.duration = if motion == 1 {
            0.075
        } else if target > self.from {
            0.205
        } else {
            0.115
        };
    }
    pub fn step(&mut self, dt: f32) -> bool {
        if self.value == self.target {
            return false;
        }
        self.elapsed += dt.max(0.);
        let t = (self.elapsed / self.duration).min(1.);
        self.value = if t >= 1. {
            self.target
        } else {
            self.target + (self.from - self.target) * (1. - t).powi(2)
        };
        true
    }
}

#[test]
fn letter_zoom_interruption_restores_hits_without_spring_tail() {
    let mut z = LetterZoom::default();
    z.retarget(1., 2);
    z.step(0.052);
    let half = z.value;
    assert!(half > 0. && half < 1.);
    z.retarget(0., 2);
    assert_eq!(z.value, half);
    z.step(0.040);
    assert!(z.value < half);
    z.step(0.076);
    assert_eq!(z.value, 0.);
    assert!(!z.step(0.01));
    z.retarget(1., 0);
    assert_eq!(z.value, 1.);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartMenu2Hit {
    None,
    RailAction(usize),
    PowerAction(usize),
    FileShortcut(usize),
    ClipboardAction(usize),
    AlphaHeader(usize),
    AlphaFolder(usize),
    AlphaApp(usize),
    AlphaJumpCell(usize),
    SearchResult(usize),
    RightTab(usize),
    PinnedTile(usize),
    FooterAction(usize),
}

pub const START_TAB_RADIUS: f32 = 8.;
pub const START_FILE_RADIUS: f32 = 10.;

pub fn start_tabs(x: f32, top: f32) -> [RectF; 2] {
    [RectF::new(x, top + 2., 96., 28.), RectF::new(x + 104., top + 2., 112., 28.)]
}

pub fn start_file_card(i: usize, x: f32, y: f32, width: f32) -> RectF {
    let w = ((width - 8.) * 0.5).max(90.);
    RectF::new(x + (i % 2) as f32 * (w + 8.), y + (i / 2) as f32 * 60., w, 52.)
}

pub fn start_control_contains(rect: RectF, radius: f32, x: f32, y: f32) -> bool {
    Slot { hit: StartMenu2Hit::None, rect, visible: rect, radius }.contains(x, y)
}

#[derive(Default)]
pub struct StartPane {
    deck: crate::HoverDeck<StartMenu2Hit>,
    ink: std::collections::HashMap<StartMenu2Hit, crate::RipplePool>,
}

impl StartPane {
    pub fn clipboard_rect(right: f32, top: f32, height: f32, from_right: usize) -> RectF {
        RectF::new(right - (from_right + 1) as f32 * 78., top + 4., 72., height - 8.)
    }

    pub fn update(&mut self, hover: StartMenu2Hit, pressed: Option<StartMenu2Hit>) {
        use StartMenu2Hit::*;
        let target = matches!(hover, PowerAction(_) | RightTab(_) | FileShortcut(_) | ClipboardAction(_) | RailAction(0 | 1)).then_some(hover);
        self.deck.set_hovered(target);
        self.deck.set_pressed(target.filter(|&hit| Some(hit) == pressed));
    }

    // 水墨使用控件局部坐标，随标签页横移和菜单开合一起移动。
    pub fn press(&mut self, frame: &StartMenuFrame, hit: StartMenu2Hit, pointer: Option<(f32, f32)>) -> bool {
        use StartMenu2Hit::*;
        if !matches!(hit, PowerAction(_) | RightTab(_) | FileShortcut(_) | ClipboardAction(_) | RailAction(0 | 1)) { return false; }
        let Some(slot) = frame.slots.iter().find(|s| s.hit == hit) else { return false; };
        let r = slot.rect;
        let (x, y) = pointer.unwrap_or((r.x + r.w * 0.5, r.y + r.h * 0.5));
        if !slot.contains(x, y) { return false; }
        self.release();
        let pool = self.ink.entry(hit).or_default();
        let surface = crate::click_feedback::ClickSurface::new(RectF::new(0., 0., r.w, r.h), slot.radius);
        let local = (x - r.x, y - r.y);
        if pointer.is_some() {
            pool.hold_ink_layer(local, surface, crate::RippleLayer::Top);
        } else {
            pool.press_ink_layer(local, surface, crate::RippleLayer::Top);
        }
        true
    }

    pub fn release(&mut self) {
        self.deck.set_pressed(None);
        for pool in self.ink.values_mut() { pool.release_all(); }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut dirty = self.deck.tick(dt);
        self.ink.retain(|_, pool| {
            dirty |= pool.tick_ink(dt);
            !pool.ripples.is_empty()
        });
        dirty
    }

    pub fn file_navigation(hit: StartMenu2Hit, key: usize, count: usize) -> Option<StartMenu2Hit> {
        use StartMenu2Hit::{FileShortcut, RightTab};
        if count == 0 { return None; }
        let i = match hit {
            RightTab(1) if key == 0x28 => return Some(FileShortcut(0)),
            FileShortcut(i) if i < count => i,
            _ => return None,
        };
        Some(match key {
            0x26 if i < 2 => RightTab(1),
            0x26 => FileShortcut(i - 2),
            0x28 if i + 2 < count => FileShortcut(i + 2),
            0x25 if i % 2 == 1 => FileShortcut(i - 1),
            0x27 if i % 2 == 0 && i + 1 < count => FileShortcut(i + 1),
            0x24 => FileShortcut(0),
            0x23 => FileShortcut(count - 1),
            0x25..=0x28 => hit,
            _ => return None,
        })
    }

    #[cfg(windows)]
    fn draw_ink(&self, c: &crate::LumaCanvas, hit: StartMenu2Hit, r: RectF, p: &crate::LumaPalette, alpha: f32) {
        let Some(mut pool) = self.ink.get(&hit).cloned() else { return; };
        for wave in &mut pool.ripples {
            wave.origin_x += r.x;
            wave.origin_y += r.y;
            wave.clip_x = r.x;
            wave.clip_y = r.y;
            wave.clip_w = r.w;
            wave.clip_h = r.h;
        }
        c.draw_ink_layer(&pool, p, alpha, crate::RippleLayer::Top);
    }

    #[cfg(windows)]
    pub fn draw_clipboard_action(&self,c:&crate::LumaCanvas,r:RectF,p:&crate::LumaPalette,i:usize,label:&str,a:f32){
        let hit=StartMenu2Hit::ClipboardAction(i);
        c.draw_button_rounded(r,7.,label,crate::ButtonTone::Ghost,p,self.deck.hover_amount(hit),self.deck.press_amount(hit),a);
        self.draw_ink(c,hit,r,p,a);
    }

    #[cfg(windows)]
    pub fn draw_folder(&self, c: &crate::LumaCanvas, r: RectF, p: &crate::LumaPalette, a: f32) {
        let hit = StartMenu2Hit::RailAction(1);
        let (h, d) = (self.deck.hover_amount(hit), self.deck.press_amount(hit));
        c.draw_button_rounded(r, 9., "", crate::ButtonTone::Ghost, p, h, d, a);
        let icon = r.inset((r.w - 20.) * 0.5, (r.h - 20.) * 0.5);
        c.draw_flat_symbol(icon, crate::icons::LumaIcon::Folder, p.text_secondary.lerp(p.accent, h).mul_alpha(a));
        self.draw_ink(c, hit, r, p, a);
    }

    #[cfg(windows)]
    pub fn draw_tabs(&self, c: &crate::LumaCanvas, tabs: [RectF; 2], t: f32, p: &crate::LumaPalette, a: f32) {
        let [l, r] = tabs;
        let pill = RectF::new(l.x + (r.x - l.x) * t, l.y, l.w + (r.w - l.w) * t, l.h);
        c.fill_rounded(pill, START_TAB_RADIUS, p.accent_soft.mul_alpha(a));
        c.stroke_rounded(pill, START_TAB_RADIUS, 1., p.accent.mul_alpha(a * 0.28));
        for (i, r) in tabs.into_iter().enumerate() {
            let hit = StartMenu2Hit::RightTab(i);
            let (h, d) = (self.deck.hover_amount(hit), self.deck.press_amount(hit));
            c.draw_button_rounded(r, START_TAB_RADIUS, "", crate::ButtonTone::Ghost, p, h, d, a);
            let selected = if i == 0 { 1. - t } else { t };
            let fg = p.text_secondary.lerp(p.text_primary, h.max(selected)).mul_alpha(a);
            let mut label = r;
            label.y = r.y;
            if i == 1 {
                c.draw_flat_symbol(RectF::new(r.x + 29., r.y + 5., 18., 18.), crate::icons::LumaIcon::Folder, fg);
                label.x += 11.;
            }
            c.draw_text_centered(if i == 0 { "常用磁贴" } else { "文件" }, label, crate::TextStyle::BodyBold, fg);
            self.draw_ink(c, hit, r, p, a);
        }
    }

    #[cfg(windows)]
    #[allow(clippy::too_many_arguments)]
    pub fn draw_file(&self, c: &crate::LumaCanvas, i: usize, r: RectF, glyph: &str, title: &str,
        detail: &str, p: &crate::LumaPalette, a: f32) {
        use crate::icons::LumaIcon;
        let hit = StartMenu2Hit::FileShortcut(i);
        let (h, d) = (self.deck.hover_amount(hit), self.deck.press_amount(hit));
        c.draw_card_rounded(r, START_FILE_RADIUS, p, h, d, a);
        let icon = match glyph {
            "💻" => LumaIcon::ThisPc,
            "💾" => LumaIcon::Drive,
            "🖥" => LumaIcon::Monitor,
            "📄" => LumaIcon::File,
            "🖼" => LumaIcon::ViewGrid,
            _ => LumaIcon::Folder,
        };
        let y = r.y;
        c.draw_flat_symbol(RectF::new(r.x + 11., y + 14., 24., 24.), icon, p.accent.mul_alpha(a));
        let w = (r.w - 52.).max(0.);
        c.draw_text_vcenter(title, RectF::new(r.x + 42., y + 6., w, 21.), crate::TextStyle::BodyBold,
            p.text_primary.lerp(p.accent, h * 0.55).mul_alpha(a));
        c.draw_text_vcenter(detail, RectF::new(r.x + 42., y + 27., w, 19.), crate::TextStyle::Caption,
            p.text_secondary.mul_alpha(a));
        self.draw_ink(c, hit, r, p, a);
    }
}

#[derive(Clone, Copy)]
struct Slot {
    hit: StartMenu2Hit,
    rect: RectF,
    visible: RectF,
    radius: f32,
}

fn intersect(a: RectF, b: RectF) -> RectF {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    RectF::new(
        x,
        y,
        (a.right().min(b.right()) - x).max(0.),
        (a.bottom().min(b.bottom()) - y).max(0.),
    )
}

impl Slot {
    fn contains(self, x: f32, y: f32) -> bool {
        let v = self.visible;
        if !(x >= v.x && y >= v.y && x < v.right() && y < v.bottom()) {
            return false;
        }
        let r = self.radius;
        self.rect.inset(r, r).distance_to_point(x, y) <= r
    }
}

#[derive(Default)]
pub struct StartMenuFrame {
    viewport: RectF,
    clip: RectF,
    slots: Vec<Slot>,
    ink_panels: Vec<crate::click_feedback::ClickSurface>,
    modal: bool,
    grid: bool,
}

impl StartMenuFrame {
    pub fn new(w: f32, h: f32, panel_y: f32) -> Self {
        let viewport = intersect(
            RectF::new(0., 0., w, h),
            RectF::new(1., panel_y + 1., w - 2., h - 2.),
        );
        Self {
            viewport,
            clip: viewport,
            slots: Vec::with_capacity(56),
            ..Default::default()
        }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.viewport.w > 0. && self.viewport.h > 0. && self.viewport.contains(x, y)
    }
    pub fn is_modal(&self) -> bool {
        self.modal
    }
    pub fn reset_clip(&mut self) {
        self.clip = self.viewport;
    }
    pub fn clip_to(&mut self, clip: RectF) {
        self.clip = intersect(self.viewport, clip);
    }
    pub fn tile_rect(&self,i:usize)->Option<RectF>{
        self.slots.iter().find(|s|s.hit==StartMenu2Hit::PinnedTile(i)).map(|s|s.rect)
    }
    pub fn begin_power(&mut self) {
        self.modal = true;
        self.slots.clear();
        self.ink_panels.clear();
        self.reset_clip();
    }
    pub fn begin_grid(&mut self) {
        self.grid = true;
    }
    pub fn push(&mut self, hit: StartMenu2Hit, rect: RectF, radius: f32) {
        let visible = intersect(rect, self.clip);
        if visible.w <= 0. || visible.h <= 0. {
            return;
        }
        let radius = radius.clamp(0., rect.w.min(rect.h) * 0.5);
        self.slots.push(Slot {
            hit,
            rect,
            visible,
            radius,
        });
    }
    #[cfg(windows)]
    pub fn push_rounded(
        &mut self,
        hit: StartMenu2Hit,
        shape: &windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT,
    ) {
        let r = shape.rect;
        self.push(
            hit,
            RectF::new(r.left, r.top, r.right - r.left, r.bottom - r.top),
            shape.radiusX,
        );
    }
    pub fn hit(&self, x: f32, y: f32, power_open: bool, grid_open: bool) -> StartMenu2Hit {
        use StartMenu2Hit::*;
        if self.modal != power_open {
            return None;
        }
        let Some(slot) = self.slots.iter().rev().find(|s| s.contains(x, y)) else {
            return None;
        };
        match slot.hit {
            AlphaApp(_) | AlphaFolder(_) | AlphaHeader(_) if grid_open || self.grid => None,
            AlphaJumpCell(_) if !grid_open => None,
            hit => hit,
        }
    }
    pub fn panel(&mut self, rect: RectF, radius: f32) {
        self.ink_panels.push(crate::click_feedback::ClickSurface::new(intersect(rect, self.viewport), radius));
    }

    pub fn press_ink(&self, pool: &mut crate::RipplePool, hit: StartMenu2Hit, point: (f32, f32)) {
        use crate::{RippleLayer, click_feedback::ClickSurface};
        let (x, y) = point;
        if !self.contains(x, y) { return; }
        if let Some((l, t, w, h, radius)) = self.surface(hit) {
            let layer = if self.modal { RippleLayer::Overlay } else { RippleLayer::Top };
            pool.hold_ink_layer(point, ClickSurface::new(RectF::new(l, t, w, h), radius), layer);
        } else if let Some(s) = self.ink_panels.iter().rev().find(|s| s.contains(x, y)) {
            pool.press_ink_layer(point, *s, RippleLayer::Mid);
        } else if !self.modal {
            pool.press_ink_layer(point, ClickSurface::new(self.viewport, 16.), RippleLayer::Base);
        }
    }

    pub fn surface(&self, hit: StartMenu2Hit) -> Option<(f32, f32, f32, f32, f32)> {
        let s = self.slots.iter().find(|s| s.hit == hit)?;
        let v = s.visible;
        Some((v.x, v.y, v.w, v.h, s.radius.min(v.w.min(v.h) * 0.5)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use StartMenu2Hit::*;

    #[test]
    fn clipboard_buttons_follow_visible_order_and_press() {
        let mut frame = StartMenuFrame::new(808., 528., 0.);
        let mut pane = StartPane::default();
        for i in 0..2 {
            let r = StartPane::clipboard_rect(790., 56., 34., 1-i);
            let hit = ClipboardAction(i);
            frame.push(hit, r, 7.);
            let pt = (r.x + 30., r.y + 12.);
            assert_eq!(frame.hit(pt.0, pt.1, false, false), hit);
            assert!(pane.press(&frame, hit, Some(pt)));
            pane.update(hit, Some(hit));
            pane.tick(0.016);
            assert!(pane.deck.press_amount(hit) > 0.);
            pane.release();
        }
        assert_eq!(frame.hit(709., 70., false, false), None);
    }

    #[test]
    fn slide_overflow_and_scroll_use_clipped_frame_bounds() {
        for dpi in [96., 120., 144., 192.] {
            for offset in [-105., 0., 105.] {
                let mut frame = StartMenuFrame::new(808., 528., offset);
                let y = offset + 155.;
                frame.clip_to(RectF::new(64., y, 252., 200.));
                frame.push(AlphaApp(12), RectF::new(82., y - 18., 228., 31.), 7.);
                frame.push(AlphaFolder(13), RectF::new(66., y + 16., 244., 31.), 7.);
                frame.push(AlphaHeader(14), RectF::new(66., y + 50., 244., 24.), 7.);
                let point = |x: f32, y: f32| {
                    frame.hit(
                        (x * dpi / 96.).round() * 96. / dpi,
                        (y * dpi / 96.).round() * 96. / dpi,
                        false,
                        false,
                    )
                };
                assert_eq!(point(90., y - 1.), None);
                assert_eq!(point(70., y + 3.), None);
                assert_eq!(point(90., y + 3.), AlphaApp(12));
                assert_eq!(point(110., y + 14.), None);
                assert_eq!(point(110., y + 21.), AlphaFolder(13));
                assert_eq!(point(110., y + 55.), AlphaHeader(14));
                assert_eq!(frame.surface(AlphaApp(12)).unwrap().3, 13.);
            }
        }
    }

    #[test]
    fn start_tabs_and_files_ink_use_local_rounded_bounds() {
        for top in [66., 108.] {
            let tabs = start_tabs(330., top);
            let mut frame = StartMenuFrame::new(808., 528., 0.);
            let mut pane = StartPane::default();
            for (i, r) in tabs.into_iter().enumerate() { frame.push(RightTab(i), r, START_TAB_RADIUS); }
            frame.push(RailAction(1), RectF::new(6., 356., 40., 36.), 9.);
            let card = start_file_card(0, 330., top + 40., 462.);
            frame.push(FileShortcut(0), card, START_FILE_RADIUS);
            assert_eq!(frame.hit(430., top + 16., false, false), None);
            assert_eq!(frame.hit(434., top + 2., false, false), None);
            assert_eq!(frame.hit(330., top + 40., false, false), None);
            assert!(!pane.press(&frame, RightTab(1), Some((430., top + 16.))));
            for (hit, point, local, radius) in [
                (RightTab(1), (466., top + 15.), (32., 13.), START_TAB_RADIUS),
                (FileShortcut(0), (372., top + 59.), (42., 19.), START_FILE_RADIUS),
                (RailAction(1), (26., 374.), (20., 18.), 9.),
            ] {
                assert_eq!(frame.hit(point.0, point.1, false, false), hit);
                assert!(pane.press(&frame, hit, Some(point)));
                if crate::effective_motion_level() > 0 {
                    let wave = &pane.ink[&hit].ripples[0];
                    assert_eq!((wave.origin_x, wave.origin_y), local);
                    assert_eq!(wave.layer, crate::RippleLayer::Top);
                    assert_eq!(wave.clip_radius, radius);
                    assert_eq!((wave.clip_x, wave.clip_y), (0., 0.));
                }
                pane.release();
                for _ in 0..120 { pane.tick(0.016); }
                assert!(pane.ink.is_empty());
            }
            assert!(pane.press(&frame, RightTab(0), Option::None));
            frame.begin_power();
            assert!(!pane.press(&frame, FileShortcut(0), Option::None));
        }
    }

    #[test]
    fn files_keyboard_stays_on_valid_cards_and_returns_to_tab() {
        let nav = |hit, key| StartPane::file_navigation(hit, key, 5);
        assert_eq!(nav(RightTab(1), 0x28), Some(FileShortcut(0)));
        assert_eq!(nav(FileShortcut(0), 0x27), Some(FileShortcut(1)));
        assert_eq!(nav(FileShortcut(1), 0x28), Some(FileShortcut(3)));
        assert_eq!(nav(FileShortcut(3), 0x28), Some(FileShortcut(3)));
        assert_eq!(nav(FileShortcut(4), 0x27), Some(FileShortcut(4)));
        assert_eq!(nav(FileShortcut(4), 0x26), Some(FileShortcut(2)));
        assert_eq!(nav(FileShortcut(1), 0x26), Some(RightTab(1)));
        assert!(nav(RightTab(0), 0x28).is_none());
        assert!(nav(FileShortcut(5), 0x25).is_none());
    }

    #[test]
    fn partially_visible_tiles_and_shortcuts_never_cross_column_clip() {
        let mut frame = StartMenuFrame::new(808., 528., 0.);
        frame.push(RightTab(0), RectF::new(330., 68., 96., 28.), 7.);
        frame.push(RightTab(1), RectF::new(434., 68., 112., 28.), 7.);
        frame.clip_to(RectF::new(328., 102., 466., 414.));
        frame.push(PinnedTile(4), RectF::new(281., 110., 93., 75.), 12.);
        frame.push(FileShortcut(0), RectF::new(602., 106., 212., 60.), 10.);
        frame.push(PinnedTile(7), RectF::new(700., 533., 72., 80.), 12.);
        for (x, y, expected) in [
            (430., 76., None),
            (442., 76., RightTab(1)),
            (308., 140., None),
            (340., 140., PinnedTile(4)),
            (786., 155., FileShortcut(0)),
            (795., 155., None),
        ] {
            assert_eq!(frame.hit(x, y, false, false), expected);
        }
        assert!(frame.surface(PinnedTile(7)).is_none());
    }

    #[test]
    fn search_clipboard_and_power_use_visible_controls_only() {
        let mut frame = StartMenuFrame::new(808., 528., 0.);
        frame.push(RailAction(1), RectF::new(6., 108., 40., 32.), 9.);
        frame.push(ClipboardAction(2), RectF::new(714., 68., 72., 26.), 7.);
        frame.push(SearchResult(0), RectF::new(64., 110., 728., 40.), 8.);
        assert_eq!(frame.hit(782., 88., false, false), ClipboardAction(2));
        assert_eq!(frame.hit(789., 88., false, false), None);
        assert_eq!(frame.hit(90., 109., false, false), None);
        assert_eq!(frame.hit(64., 110., false, false), None);
        assert_eq!(frame.hit(101., 118., false, false), SearchResult(0));
        assert_eq!(frame.hit(101., 118., true, false), None);
        frame.begin_power();
        frame.push(PowerAction(2), RectF::new(310., 202., 190., 36.), 8.);
        assert_eq!(frame.hit(26., 122., true, false), None);
        assert_eq!(frame.hit(340., 211., true, false), PowerAction(2));
        assert_eq!(frame.hit(340., 211., false, false), None);
        assert_eq!(frame.hit(101., 118., false, false), None);
        assert!(!frame.contains(f32::NAN, 2.));
    }

    #[test]
    fn grid_blocks_underlying_apps_while_opening_and_retiring() {
        let mut frame = StartMenuFrame::new(808., 528., 0.);
        frame.push(AlphaApp(3), RectF::new(66., 108., 244., 32.), 7.);
        assert_eq!(frame.hit(90., 118., false, true), None);
        frame.begin_grid();
        frame.push(AlphaJumpCell(0), RectF::new(79., 103., 48., 42.), 7.);
        assert_eq!(frame.hit(90., 118., false, true), AlphaJumpCell(0));
        assert_eq!(frame.hit(152., 118., false, true), None);
        assert_eq!(frame.hit(90., 118., false, false), None);
    }
}
