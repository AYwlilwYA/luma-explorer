//! 按本帧的可见范围选择单个按下反馈层。
use luma_ui::{RectF, RippleLayer, RipplePool, click_feedback::ClickSurface};

#[derive(Default)]
pub struct Frame {
    cards: Vec<ClickSurface>,
    pub rows: Vec<ClickSurface>,
    pub checks: Vec<ClickSurface>,
    overlay_rows: usize,
    overlay_checks: usize,
}

fn inside(s: ClickSurface, (x, y): (f32, f32)) -> bool {
    let r = s.rect;
    if r.w <= 0.5 || r.h <= 0.5 || !r.contains(x, y) { return false; }
    let dx = (s.radius - (x - r.x).min(r.right() - x)).max(0.);
    let dy = (s.radius - (y - r.y).min(r.bottom() - y)).max(0.);
    dx * dx + dy * dy <= s.radius * s.radius
}

impl Frame {
    pub fn clear(&mut self) {
        self.cards.clear();
        self.rows.clear();
        self.checks.clear();
        self.overlay_rows = 0;
        self.overlay_checks = 0;
    }

    pub fn add_card(&mut self, rect: RectF, radius: f32) {
        self.cards.push(ClickSurface::new(rect, radius));
    }

    pub fn overlays_begin(&mut self) {
        self.overlay_rows = self.rows.len();
        self.overlay_checks = self.checks.len();
    }

    pub fn visual(&self, point: (f32, f32), clip: RectF, overlay: bool, check: bool) -> Option<ClickSurface> {
        let (regions, split) = if check { (&self.checks, self.overlay_checks) } else { (&self.rows, self.overlay_rows) };
        let visible = if overlay { &regions[split..] } else { &regions[..split] };
        visible.iter().rev().find_map(|&s| {
            if !inside(s, point) { return None; }
            let l = clip.x.max(s.rect.x);
            let t = clip.y.max(s.rect.y);
            let r = clip.right().min(s.rect.right());
            let b = clip.bottom().min(s.rect.bottom());
            let clipped = ClickSurface::new(RectF::new(l, t, r - l, b - t), s.radius);
            inside(clipped, point).then_some(clipped)
        })
    }

    pub fn choose(&self, point: (f32, f32), overlay: bool, control: Option<ClickSurface>, base: RectF)
        -> Option<(RippleLayer, ClickSurface)>
    {
        if let Some(s) = control.filter(|s| inside(*s, point)) {
            return Some((if overlay { RippleLayer::Overlay } else { RippleLayer::Top }, s));
        }
        if overlay { return None; }
        if let Some(&s) = self.cards.iter().rev().find(|&&s| inside(s, point)) {
            return Some((RippleLayer::Mid, s));
        }
        let s = ClickSurface::new(base, 0.);
        inside(s, point).then_some((RippleLayer::Base, s))
    }
}

pub fn press(pool: &mut RipplePool, point: (f32, f32), (layer, surface): (RippleLayer, ClickSurface)) {
    let r = surface.rect;
    let radius = match layer {
        RippleLayer::Base => 160.,
        RippleLayer::Mid => r.w.max(r.h) * 0.6,
        RippleLayer::Top | RippleLayer::Overlay => r.w.max(r.h) * 1.1,
    };
    tracing::debug!(target:"luma_files::ink", ?layer, w = r.w, h = r.h, radius = surface.radius, "按下水墨");
    pool.trigger_layered(point.0, point.1, radius, layer, r.x, r.y, r.w, r.h, surface.radius);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_ink_selects_one_visible_layer_and_keeps_the_press_origin() {
        let mut frame = Frame::default();
        let pane = RectF::new(240., 132., 500., 400.);
        let sidebar = RectF::new(0., 132., 240., 400.);
        let card = RectF::new(12., 200., 180., 96.);
        let control = ClickSurface::new(RectF::new(22., 212., 80., 24.), 6.);
        frame.add_card(sidebar, 0.);
        frame.add_card(card, 10.);
        let pt = (30., 224.);
        let selected = frame.choose(pt, false, Some(control), pane).unwrap();
        assert_eq!((selected.0, selected.1.rect), (RippleLayer::Top, control.rect));
        let mut pool = RipplePool::default();
        press(&mut pool, pt, selected);
        if luma_ui::current_motion_budget().allows_reveal_highlight {
            assert_eq!(pool.ripples.len(), 1);
            let r = &pool.ripples[0];
            assert_eq!((r.origin_x, r.origin_y, r.clip_radius), (pt.0, pt.1, 6.));
        }
        let corner = frame.choose((22., 212.), false, Some(control), pane).unwrap();
        assert_eq!((corner.0, corner.1.rect), (RippleLayer::Mid, card));
        let empty = frame.choose((430., 189.), false, None, pane).unwrap();
        assert_eq!((empty.0, empty.1.rect), (RippleLayer::Base, pane));
        assert!(frame.choose(pt, true, None, pane).is_none());
        assert_eq!(frame.choose(pt, true, Some(control), pane).unwrap().0, RippleLayer::Overlay);
    }

    #[test]
    fn file_ink_checkbox_uses_visual_box_not_row_hit_padding() {
        let mut frame = Frame::default();
        let hit = RectF::new(12., 134., 24., 36.);
        let check = RectF::new(16., 143., 14., 14.);
        frame.checks.push(ClickSurface::new(check, 3.));
        frame.overlays_begin();
        assert_eq!(frame.visual((20., 150.), hit, false, true).unwrap().rect, check);
        assert!(frame.visual((13., 138.), hit, false, true).is_none());
        assert!(frame.visual((20., 150.), hit, true, true).is_none());
        frame.clear();
        assert!(frame.visual((20., 150.), hit, false, true).is_none());
    }
}
