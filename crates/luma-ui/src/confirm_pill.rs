//! 共享行内确认。展开和回收沿用同一条弹簧，圆钮所在侧始终执行确认。
use super::*;

#[derive(Clone, Copy, Debug)]
pub enum Origin {
    Switch(bool),
    Button(&'static str),
}

pub(super) fn key(id: u32) -> u32 {
    id | 0x8000_0000
}

fn geometry(src: RectF, knob: Option<bool>, progress: f32) -> [RectF; 2] {
    let t = progress.clamp(0., 1.);
    let mid = src.y + src.h * 0.5;
    let h = src.h + (32. - src.h) * t;
    let width = src.w + (150. - src.w) * t;
    let track = RectF::new(src.right() - width, mid - h * 0.5, width, h);
    let half = (width - 6. * t) * 0.5;
    let right = knob.unwrap_or(true);
    let pad = if knob.is_some() { 3. * (1. - t) } else { 0. };
    let yes_w = half - pad * (4. / 3.);
    let yes_x = if right {
        track.right() - pad - yes_w
    } else {
        track.x + pad
    };
    let no_x = if right { track.x } else { track.right() - half };
    [
        RectF::new(yes_x, track.y + pad, yes_w, h - pad * 2.),
        RectF::new(no_x, track.y, half, h),
    ]
}

impl<A: Clone> PanelPainter<'_, A> {
    pub(super) fn split_confirm(
        &mut self,
        (c, p, a): (&LumaCanvas, &LumaPalette, f32),
        id: u32,
        widget: &PanelWidget<A>,
        toggle: RectF,
        button: RectF,
    ) -> bool {
        // 使用与分段控件相同的逐帧调度。extent 固定保存初始圆钮侧，提交后也不反转。
        let key = key(id);
        let open = matches!(widget, PanelWidget::Confirm { .. });
        if let PanelWidget::Confirm { origin, .. } = widget {
            let side = match origin {
                Origin::Switch(false) => 0.,
                Origin::Switch(true) => 1.,
                Origin::Button(_) => 2.,
            };
            self.seg_indicators
                .entry(key)
                .or_insert_with(|| SlideIndicator {
                    pos: crate::motion::SpringValue::snappy(0.),
                    extent: crate::motion::SpringValue::snappy(side),
                });
        }
        let Some(indicator) = self.seg_indicators.get_mut(&key) else {
            return false;
        };
        let side = indicator.extent.value;
        indicator.set_target(if open { 1. } else { 0. }, side);
        if !open && (!indicator.is_animating() || indicator.pos.value < 0.005) {
            self.seg_indicators.remove(&key);
            return false;
        }
        let t = indicator.pos.value.clamp(0., 1.);
        let knob = (side < 2.).then_some(side > 0.);
        let src = if knob.is_some() { toggle } else { button };
        let [yes, no] = geometry(src, knob, t);
        let labels = ((t - 0.5) * 2.).max(0.);
        let merged = (1. - t * 2.).max(0.);
        let hot = |i| {
            (self.hover_deck.hover_amount(i) * 0.65 + self.hover_deck.press_amount(i) * 0.35)
                .min(1.)
        };
        if let Some(on) = knob {
            let track = if on { p.accent } else { p.toggle_off_track };
            let w = src.w + (150. - src.w) * t;
            let base = RectF::new(src.right() - w, no.y, w, no.h);
            c.fill_rounded(base, base.h * 0.5, track.mul_alpha(a * merged));
        } else if merged > 0. {
            let title = match widget {
                PanelWidget::Button(title, _)
                | PanelWidget::Confirm {
                    origin: Origin::Button(title),
                    ..
                } => *title,
                _ => "",
            };
            c.draw_button(button, title, ButtonTone::Secondary, p, 0., 0., merged * a);
        }
        let active = p.accent.lerp(p.accent_hover, hot(id + 6));
        let base = p.text_primary.mul_alpha(0.08 + 0.10 * hot(id + 5));
        c.fill_rounded(no, no.h * 0.5, base.mul_alpha((1. - merged) * a));
        let ink = if knob.is_some() {
            p.toggle_thumb.lerp(active, 1. - merged).mul_alpha(a)
        } else {
            active.mul_alpha((1. - merged) * a)
        };
        c.fill_rounded(yes, yes.h * 0.5, ink);
        if labels > 0. {
            c.draw_text_centered(
                "确认",
                yes,
                TextStyle::BodyBold,
                p.text_on_accent.mul_alpha(a * labels),
            );
            c.draw_text_centered(
                "取消",
                no,
                TextStyle::BodyBold,
                p.text_primary.mul_alpha(a * labels),
            );
        }
        if let PanelWidget::Confirm { accept, cancel, .. } = widget {
            if t >= 0.8 {
                self.hit(id + 5, no, cancel.clone(), true);
                self.control(no, no.h * 0.5);
                self.hit(id + 6, yes, accept.clone(), true);
                self.control(yes, yes.h * 0.5);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thumb_keeps_its_side_and_returns_to_exact_circle() {
        let r = RectF::new(210., 15., 44., 24.);
        for side in [true, false] {
            let [knob, _] = geometry(r, Some(side), 0.);
            assert_eq!(
                (knob.x, knob.y, knob.w, knob.h),
                (if side { 233. } else { 213. }, 18., 18., 18.)
            );
            for i in 0..=100 {
                let [yes, no] = geometry(r, Some(side), i as f32 / 100.);
                assert_eq!(yes.x > no.x, side);
                assert!(yes.right().max(no.right()) <= 254.001);
                assert!(yes.right() <= no.x + 0.001 || no.right() <= yes.x + 0.001);
            }
        }
    }
    #[test]
    fn button_uses_right_confirmation_and_fixed_right_edge() {
        let [yes, no] = geometry(RectF::new(80., 5., 90., 34.), None, 1.);
        assert_eq!(
            (yes.right(), yes.w, no.w, yes.x - no.right()),
            (170., 72., 72., 6.)
        );
    }
}
