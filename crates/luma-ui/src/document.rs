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
