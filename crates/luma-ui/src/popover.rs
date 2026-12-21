#[cfg(windows)]
use crate::{ButtonTone, LumaCanvas, LumaPalette, Rgba, TextStyle};
use crate::{
    ClickEffectStyle, RippleLayer, RipplePool,
    click_feedback::{self, ClickSurface},
};
use crate::{HoverDeck, RectF, SpringValue, effective_motion_level};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

#[derive(Clone, Debug, Default)]
pub struct PopoverContent {
    pub title: String,
    pub subtitle: String,
    pub rows: Vec<(String, String)>,
    pub primary: Option<String>,
    pub secondary: Option<String>,
    pub danger: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PopoverAction {
    Primary,
    Secondary,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Action(PopoverAction),
    Body,
    Outside,
}

struct Layout {
    panel: RectF,
    close: RectF,
    primary: Option<RectF>,
    secondary: Option<RectF>,
}

impl Layout {
    fn surface(&self, action: PopoverAction) -> Option<ClickSurface> {
        let r = match action {
            PopoverAction::Primary => self.primary?,
            PopoverAction::Secondary => self.secondary?,
            PopoverAction::Close => self.close,
        };
        Some(ClickSurface::new(r, 7.))
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if !self.panel.contains(x, y) {
            Hit::Outside
        } else if self.close.contains(x, y) {
            Hit::Action(PopoverAction::Close)
        } else if self.primary.is_some_and(|r| r.contains(x, y)) {
            Hit::Action(PopoverAction::Primary)
        } else if self.secondary.is_some_and(|r| r.contains(x, y)) {
            Hit::Action(PopoverAction::Secondary)
        } else {
            Hit::Body
        }
    }
}

pub struct LumaPopover {
    anchor: RectF,
    content: PopoverContent,
    open: bool,
    anim: SpringValue,
    hot: HoverDeck<PopoverAction>,
    held: Option<Hit>,
    feedback: RipplePool,
    strength: f32,
    focus: Option<PopoverAction>,
    pointer: Option<(RectF, f32, f32)>,
}

impl Default for LumaPopover {
    fn default() -> Self {
        Self {
            anchor: RectF::default(),
            content: PopoverContent::default(),
            open: false,
            anim: SpringValue::entrance(0.0),
            hot: HoverDeck::default(),
            held: None,
            feedback: RipplePool::default(),
            strength: click_feedback::DEFAULT_STRENGTH,
            focus: None,
            pointer: None,
        }
    }
}

impl LumaPopover {
    pub fn set_click_feedback(&mut self, strength: f32, style: ClickEffectStyle) {
        self.strength = strength;
        self.feedback.style = style;
        if click_feedback::strength_scale(strength) <= 0.002 {
            self.feedback.ripples.clear();
        }
    }
    pub fn clear_feedback(&mut self) {
        self.feedback.ripples.clear();
    }

    pub fn set_spring_params(&mut self, stiffness: f32, damping: f32) {
        self.anim.stiffness = stiffness;
        self.anim.damping = damping;
    }

    pub fn open(&mut self, anchor: RectF, content: PopoverContent) {
        self.anchor = anchor;
        self.open = true;
        self.replace(content);
        self.animate(1.);
    }

    pub fn replace(&mut self, content: PopoverContent) {
        self.content = content;
        self.cancel_press();
        self.clear_feedback();
        self.leave();
        self.focus = None;
        self.hot = HoverDeck::default();
    }

    fn animate(&mut self, target: f32) {
        if effective_motion_level() == 0 {
            self.anim.snap(target)
        } else {
            self.anim.set_target(target)
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.cancel_press();
        self.clear_feedback();
        self.leave();
        self.focus = None;
        self.animate(0.);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn visible(&self) -> bool {
        self.open || !self.anim.is_settled()
    }
    pub fn is_animating(&self) -> bool {
        !self.anim.is_settled() || self.hot.is_animating() || self.feedback.is_animating()
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let moving = !self.anim.is_settled();
        let changed = self.anim.step_with_level(dt, effective_motion_level());
        if moving && let Some((vp, x, y)) = self.pointer {
            self.pointer_move(vp, x, y);
        }
        let hover = self.hot.tick(dt);
        let feedback = click_feedback::tick(&mut self.feedback, dt);
        moving || changed || hover || feedback
    }

    fn progress(&self) -> f32 {
        self.anim.value.clamp(0., 1.)
    }

    fn layout(&self, viewport: RectF) -> Layout {
        let slots = usize::from(self.content.primary.is_some())
            + usize::from(self.content.secondary.is_some());
        let count = self.content.rows.len().min(6) as f32;
        let height = 77. + count * 25. + if slots == 0 { 0. } else { 50. };
        let width = if self.content.rows.is_empty() {
            344.
        } else {
            378.
        };
        let pad = (viewport.w.min(viewport.h).max(0.) * 0.05).min(12.);
        let inner = viewport.inset(pad, pad);
        let fit = |anchor: RectF| {
            let w = anchor.w.clamp(0., inner.w);
            let h = anchor.h.clamp(0., inner.h);
            RectF::new(
                anchor.x.clamp(inner.x, (inner.right() - w).max(inner.x)),
                anchor.y.clamp(inner.y, (inner.bottom() - h).max(inner.y)),
                w,
                h,
            )
        };
        let cx = self.anchor.x + self.anchor.w * 0.5;
        let cy = self.anchor.y + self.anchor.h * 0.5;
        let target = fit(RectF::new(
            cx - width * 0.5,
            cy - height * 0.5,
            width,
            height,
        ));
        let panel = fit(self.anchor).lerp(target, self.progress());
        let close = RectF::new(panel.right() - 38., panel.y + 9., 28., 28.);
        let gap = 8.;
        let button_w = ((panel.w - 32. - gap * (slots.saturating_sub(1) as f32))
            / (slots.max(1) as f32))
            .clamp(0., 158.);
        let button = RectF::new(
            panel.right() - 16. - button_w,
            panel.bottom() - 46.,
            button_w,
            32.,
        );
        let primary = self.content.primary.as_ref().map(|_| button);
        let secondary = self.content.secondary.as_ref().map(|_| {
            if slots == 1 {
                button
            } else {
                button.translate(-button_w - gap, 0.)
            }
        });
        Layout {
            panel,
            close,
            primary,
            secondary,
        }
    }

    fn hit(&self, vp: RectF, x: f32, y: f32) -> Hit {
        let layout = self.layout(vp);
        let hit = layout.hit(x, y);
        if matches!(hit, Hit::Action(_)) && self.progress() < 0.9 {
            Hit::Body
        } else {
            hit
        }
    }

    pub fn pointer_move(&mut self, vp: RectF, x: f32, y: f32) {
        if !self.open {
            return;
        }
        self.pointer = Some((vp, x, y));
        let hovered = match self.hit(vp, x, y) {
            Hit::Action(action) => Some(action),
            _ => None,
        };
        self.hot.set_hovered(hovered);
        self.hot
            .set_pressed(hovered.filter(|a| self.held == Some(Hit::Action(*a))));
    }

    pub fn leave(&mut self) {
        self.pointer = None;
        self.hot.set_hovered(None);
        self.hot.set_pressed(None);
    }

    pub fn press(&mut self, vp: RectF, x: f32, y: f32) -> bool {
        if !self.open {
            return false;
        }
        self.cancel_press();
        let hit = self.hit(vp, x, y);
        self.held = Some(hit);
        if let Hit::Action(action) = hit
            && let Some(surface) = self.layout(vp).surface(action)
        {
            surface.press(
                &mut self.feedback,
                (x, y),
                RippleLayer::Overlay,
                self.strength,
            );
        }
        self.focus = None;
        self.pointer_move(vp, x, y);
        true
    }

    pub fn cancel_press(&mut self) {
        self.held = None;
        self.feedback.release_all();
        self.hot.set_pressed(None);
    }

    pub fn release(&mut self, vp: RectF, x: f32, y: f32) -> Option<PopoverAction> {
        let held = self.held.take()?;
        self.feedback.release_all();
        self.pointer_move(vp, x, y);
        if !self.open || self.hit(vp, x, y) != held {
            return None;
        }
        match held {
            Hit::Outside | Hit::Action(PopoverAction::Close) => {
                self.close();
                Some(PopoverAction::Close)
            }
            Hit::Body => None,
            Hit::Action(a) => Some(a),
        }
    }

    pub fn key(&mut self, vk: u16, shift: bool, repeat: bool) -> Option<PopoverAction> {
        use PopoverAction::*;
        if !self.open || repeat {
            return None;
        }
        match vk {
            0x1b => {
                self.close();
                Some(Close)
            }
            0x09 | 0x25..=0x28 => {
                self.cancel_press();
                let list: Vec<_> = [
                    Some(Close),
                    self.content.secondary.as_ref().map(|_| Secondary),
                    self.content.primary.as_ref().map(|_| Primary),
                ]
                .into_iter()
                .flatten()
                .collect();
                let reverse = if vk == 9 {
                    shift
                } else {
                    vk == 0x25 || vk == 0x26
                };
                let i = list.iter().position(|a| Some(*a) == self.focus);
                let n = match i {
                    Some(i) if reverse => (i + list.len() - 1) % list.len(),
                    Some(i) => (i + 1) % list.len(),
                    None if reverse => list.len() - 1,
                    None if list.len() > 1 => 1,
                    _ => 0,
                };
                self.focus = Some(list[n]);
                None
            }
            0x0d | 0x20 => {
                let action = self.focus?;
                self.cancel_press();
                if action == Close {
                    self.close();
                }
                Some(action)
            }
            _ => None,
        }
    }

    #[cfg(windows)]
    pub fn draw(&self, c: &LumaCanvas, p: &LumaPalette, vp: RectF, icon: Option<&ID2D1Bitmap>) {
        use PopoverAction::*;
        let t = self.progress();
        if !self.visible() || t < 0.005 || vp.w < 2. || vp.h < 2. {
            return;
        }
        let layout = self.layout(vp);
        let r = layout.panel;
        let rad = 7. + 7. * t;
        let body = ((t - 0.35) / 0.65).clamp(0., 1.);
        c.push_clip(vp);
        for (d, a) in [(7., 0.045), (4., 0.075), (1.5, 0.13)] {
            c.fill_rounded(
                r.inset(-d, -d).translate(0., d * 0.6),
                rad + d,
                Rgba::new(0., 0., 0., a * t),
            );
        }
        c.fill_rounded(r, rad, p.accent_soft.lerp(p.card_bg, t).with_alpha(1.));
        c.stroke_rounded(r, rad, 1.1, p.accent.with_alpha(0.45));
        c.draw_proximity_reveal(r, rad, p, 1., false);
        c.push_clip(r);
        let icon = icon.filter(|_| r.w > 245.);
        let leading = if icon.is_some() { 60. } else { 16. };
        let left = r.x + leading * t + (r.w * 0.5 - 66.).max(10.) * (1. - t);
        let top = r.y + 14. * t + (r.h * 0.5 - 10.) * (1. - t);
        let line_w = (layout.close.x - left - 6.).max(0.);
        c.draw_text(
            &self.content.title,
            RectF::new(left, top, line_w, 21.),
            TextStyle::BodyBold,
            p.accent.lerp(p.text_primary, t),
        );
        if body > 0. {
            if let Some(bmp) = icon {
                c.draw_bitmap(bmp, RectF::new(r.x + 16., r.y + 17., 32., 32.), body);
            }
            c.draw_text(
                &self.content.subtitle,
                RectF::new(left, top + 22., (r.right() - left - 14.).max(0.), 20.),
                TextStyle::Caption,
                p.text_secondary.mul_alpha(body),
            );
            let close = layout.close;
            let hover = self.hot.hover_amount(Close);
            let press = self.hot.press_amount(Close);
            c.fill_rounded(
                close,
                7.,
                p.card_hover.mul_alpha((hover + press).min(1.) * body),
            );
            c.draw_close_icon(
                close.x + 14.,
                close.y + 14.,
                4.5 - press,
                p.text_secondary.lerp(p.text_primary, hover).mul_alpha(body),
            );
            if self.focus == Some(Close) {
                c.stroke_rounded(close, 7., 1.5, p.accent.mul_alpha(body));
            }
            let limit = layout
                .primary
                .or(layout.secondary)
                .map_or(r.bottom() - 8., |b| b.y - 8.);
            let mut y = r.y + 64.;
            if !self.content.rows.is_empty() && y + 22. <= limit {
                c.draw_line(
                    r.x + 16.,
                    y - 5.,
                    r.right() - 16.,
                    y - 5.,
                    1.,
                    p.divider.mul_alpha(body),
                );
                let label_w = (r.w * 0.28).min(92.);
                for (label, value) in self.content.rows.iter().take(6) {
                    if y + 22. > limit {
                        break;
                    }
                    c.draw_text(
                        label,
                        RectF::new(r.x + 16., y, label_w - 4., 21.),
                        TextStyle::Caption,
                        p.text_secondary.mul_alpha(body),
                    );
                    c.draw_text(
                        value,
                        RectF::new(r.x + 16. + label_w, y, (r.w - 32. - label_w).max(0.), 21.),
                        TextStyle::Body,
                        p.text_primary.mul_alpha(body),
                    );
                    y += 25.;
                }
            }
            for (action, slot, label, tone) in [
                (
                    Secondary,
                    layout.secondary,
                    &self.content.secondary,
                    ButtonTone::Secondary,
                ),
                (
                    Primary,
                    layout.primary,
                    &self.content.primary,
                    if self.content.danger {
                        ButtonTone::Danger
                    } else {
                        ButtonTone::Tinted
                    },
                ),
            ] {
                if let (Some(b), Some(text)) = (slot, label) {
                    c.draw_button_rounded(
                        b,
                        7.,
                        text,
                        tone,
                        p,
                        self.hot.hover_amount(action),
                        self.hot.press_amount(action),
                        body,
                    );
                    if self.focus == Some(action) {
                        c.stroke_rounded(b.inset(-2., -2.), 9., 1.4, p.accent.mul_alpha(body));
                    }
                }
            }
        }
        c.draw_ripples_for_layer(
            &self.feedback,
            RippleLayer::Overlay,
            p,
            click_feedback::strength_scale(self.strength),
        );
        c.pop_clip();
        c.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PopoverAction::*;
    const VIEW: RectF = RectF::new(200., 50., 640., 540.);
    const ANCHOR: RectF = RectF::new(376., 222., 180., 40.);
    fn sample() -> LumaPopover {
        let mut pop = LumaPopover::default();
        pop.open(
            ANCHOR,
            PopoverContent {
                title: "示例".into(),
                subtitle: "说明".into(),
                rows: vec![
                    ("版本".into(), "1".into()),
                    ("发布者".into(), "Luma".into()),
                ],
                primary: Some("卸载".into()),
                secondary: Some("查看".into()),
                danger: true,
            },
        );
        for _ in 0..240 {
            pop.step(1. / 120.);
        }
        assert!(!pop.is_animating());
        pop
    }

    #[test]
    fn morph_stays_in_bounds_and_uses_anchor_center() {
        let mut pop = sample();
        let target = pop.layout(VIEW).panel;
        assert_eq!(target.x + target.w * 0.5, ANCHOR.x + ANCHOR.w * 0.5);
        assert_eq!(target.y + target.h * 0.5, ANCHOR.y + ANCHOR.h * 0.5);
        pop.anim.snap(0.);
        assert_eq!(pop.layout(VIEW).panel, ANCHOR);
        pop.anim.snap(0.5);
        assert_eq!(pop.layout(VIEW).panel, ANCHOR.lerp(target, 0.5));
        for w in [220., 290., 344., 515., 988.] {
            let vp = RectF::new(24., 40., w, 256.);
            for x in [vp.x - 210., vp.x + 2., vp.right() - 2.] {
                for y in [vp.y - 70., vp.bottom() - 2.] {
                    pop.anchor = RectF::new(x, y, w * 0.94, 65.);
                    for t in [0., 0.2, 0.6, 1.] {
                        pop.anim.snap(t);
                        let l = pop.layout(vp);
                        assert!(l.panel.x >= vp.x && l.panel.right() <= vp.right());
                        assert!(l.panel.y >= vp.y && l.panel.bottom() <= vp.bottom());
                        if t == 1. {
                            let first = l.primary.unwrap();
                            let second = l.secondary.unwrap();
                            assert!(first.x > second.right() && second.x > l.panel.x);
                            assert!(l.panel.contains(first.right(), first.bottom()));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pointer_click_requires_matching_control_and_capture() {
        let mut pop = sample();
        let layout = pop.layout(VIEW);
        let a = layout.primary.unwrap();
        let b = layout.secondary.unwrap();
        pop.press(VIEW, a.x, a.y);
        assert_eq!(pop.release(VIEW, b.x, b.y), None);
        pop.press(VIEW, a.x, a.y);
        pop.cancel_press();
        assert_eq!(pop.release(VIEW, a.x, a.y), None);
        pop.press(VIEW, b.x, b.y);
        assert_eq!(pop.release(VIEW, b.x, b.y), Some(Secondary));
        pop.press(VIEW, a.x, a.y);
        assert_eq!(pop.release(VIEW, a.x, a.y), Some(Primary));
        assert!(pop.is_open());
        pop.press(VIEW, layout.close.x, layout.close.y);
        assert_eq!(
            pop.release(VIEW, layout.close.x, layout.close.y),
            Some(Close)
        );
        assert!(!pop.is_open());
    }

    #[test]
    fn outside_click_closes_and_exit_stops_work() {
        let mut pop = sample();
        let p = pop.layout(VIEW).panel;
        let below = (p.x - 10., p.y);
        pop.press(VIEW, p.x + 20., p.y + 10.);
        assert_eq!(pop.release(VIEW, p.x + 20., p.y + 10.), None);
        assert!(pop.is_open());
        pop.press(VIEW, below.0, below.1);
        assert_eq!(pop.release(VIEW, below.0, below.1), Some(Close));
        assert!(!pop.press(VIEW, p.x, p.y));
        assert!(pop.release(VIEW, p.x, p.y).is_none());
        for _ in 0..240 {
            pop.step(1. / 120.);
        }
        assert!(!pop.visible());
        assert!(!pop.is_animating());
        assert!(!pop.step(1. / 120.));
    }

    #[test]
    fn content_change_resets_press_and_keyboard_focus() {
        let mut pop = sample();
        assert_eq!(pop.key(13, false, false), None);
        assert_eq!(pop.key(9, false, false), None);
        assert_eq!(pop.key(13, false, false), Some(Secondary));
        pop.key(0x27, false, false);
        assert_eq!(pop.key(13, false, true), None);
        assert_eq!(pop.key(13, false, false), Some(Primary));
        let b = pop.layout(VIEW).primary.unwrap();
        pop.press(VIEW, b.x, b.y);
        pop.replace(PopoverContent {
            primary: Some("确认".into()),
            danger: true,
            ..Default::default()
        });
        assert_eq!(pop.release(VIEW, b.x, b.y), None);
        assert_eq!(pop.key(13, false, false), None);
        pop.key(9, true, false);
        assert_eq!(pop.key(0x20, false, false), Some(Primary));
        assert_eq!(pop.key(0x1b, false, false), Some(Close));
        assert_eq!(pop.key(0x1b, false, false), None);
    }

    #[test]
    fn feedback_only_on_actions_and_cleared_on_replace() {
        let mut pop = sample();
        let l = pop.layout(VIEW);
        pop.press(VIEW, l.panel.x + 12., l.panel.y + 12.);
        assert!(pop.feedback.ripples.is_empty());
        pop.cancel_press();
        for r in [l.primary.unwrap(), l.secondary.unwrap(), l.close] {
            assert!(pop.press(VIEW, r.x + r.w * 0.5, r.y + r.h * 0.5));
            if crate::current_motion_budget().allows_reveal_highlight {
                assert_eq!(pop.feedback.ripples.len(), 1);
                assert_eq!(pop.feedback.ripples[0].clip_w, r.w);
            }
            pop.cancel_press();
            for _ in 0..120 {
                pop.step(1. / 60.);
            }
            assert!(pop.feedback.ripples.is_empty());
        }
        pop.press(VIEW, l.close.x + 5., l.close.y + 5.);
        pop.replace(PopoverContent::default());
        assert!(pop.feedback.ripples.is_empty());
    }
}
