use crate::{LumaIcon, RectF, motion::HoverDeck};
#[derive(Default)]
pub struct PreferenceGroup {
    motion: HoverDeck<usize>,
}
pub enum Item<A> {
    Section(LumaIcon, String, String),
    StorageRow {
        title: String,
        detail: String,
        bytes: u64,
        journal: u64,
        scale: u64,
    },
    ActionRow(String, String, &'static str, A),
    Toggle(&'static str, &'static str, bool, A),
    Views(&'static str, Vec<(&'static str, bool, A)>),
    Choices(&'static str, Vec<(&'static str, bool, A)>),
}
impl<A> Item<A> {
    fn height(&self) -> f32 {
        match self {
            Self::Section(..) => 60.,
            Self::StorageRow { .. } => 68.,
            Self::Toggle(..) | Self::ActionRow(..) => 52.,
            Self::Views(_, values) => 30. + values.len().div_ceil(3) as f32 * 44.,
            Self::Choices(_, values) => {
                30. + values.len().div_ceil(if values.len() == 4 { 4 } else { 3 }) as f32 * 38.
            }
        }
    }
}
fn meter_widths(width: f32, bytes: u64, journal: u64, scale: u64) -> (f32, f32) {
    if scale == 0 || bytes == 0 {
        return (0., 0.);
    }
    let used = width.max(0.) * (bytes.min(scale) as f64 / scale as f64) as f32;
    let log = used * (journal.min(bytes) as f64 / bytes as f64) as f32;
    (used - log, log)
}

impl PreferenceGroup {
    pub fn height<A>(items: &[Item<A>]) -> f32 {
        items.iter().map(Item::height).sum::<f32>() + 8.
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        self.motion.tick(dt)
    }
    pub fn active(&self) -> bool {
        self.motion.is_animating()
    }
    #[cfg(windows)]
    pub fn draw<A: Clone>(
        &mut self,
        c: &crate::LumaCanvas,
        p: &crate::LumaPalette,
        viewport: RectF,
        mut y: f32,
        pointer: (f32, f32),
        press: Option<(f32, f32)>,
        items: &[Item<A>],
        mut hit: impl FnMut(RectF, A),
    ) {
        use crate::widgets::TextStyle::*;
        let mut hovered = None;
        let mut pressed = None;
        let x = viewport.x;
        let w = viewport.w;
        let mut key = 0usize;
        c.push_clip(viewport);
        for item in items {
            let h = item.height();
            let mut zone = |r: RectF, action: &A| {
                key += 1;
                if let Some(b) = crate::SideNavRow::visible_rect(r, viewport) {
                    hit(b, action.clone());
                    if b.contains(pointer.0, pointer.1) {
                        hovered = Some(key);
                        if press.is_some_and(|(x, y)| b.contains(x, y)) {
                            pressed = Some(key);
                        }
                    }
                }
                (key, pressed == Some(key))
            };
            match item {
                Item::StorageRow {
                    title,
                    detail,
                    bytes,
                    journal,
                    scale,
                } => {
                    let left = x + 12.;
                    let width = (w - 24.).max(0.);
                    c.draw_text_vcenter(
                        title,
                        RectF::new(left, y + 4., width, 22.),
                        BodyBold,
                        p.text_primary,
                    );
                    c.draw_text_vcenter(
                        detail,
                        RectF::new(left, y + 25., width, 20.),
                        Caption,
                        p.text_secondary,
                    );
                    let (main, log) = meter_widths(width, *bytes, *journal, *scale);
                    let track = |offset: f32, length: f32, color| {
                        if length >= 0.5 {
                            c.fill_rounded(
                                RectF::new(left + offset, y + 50., length, 4.),
                                2f32.min(length * 0.5),
                                color,
                            );
                        }
                    };
                    track(0., width, p.divider);
                    track(0., main, p.accent);
                    track(main, log, p.text_muted);
                }
                Item::Section(icon, title, note) => {
                    c.fill_rounded(RectF::new(x + 4., y + 14., 36., 36.), 10., p.accent_soft);
                    c.draw_luma_icon(*icon, x + 22., y + 32., 19., p.accent);
                    c.draw_text_vcenter(
                        title,
                        RectF::new(x + 52., y + 8., w - 58., 24.),
                        BodyBold,
                        p.text_primary,
                    );
                    c.draw_text_vcenter(
                        note,
                        RectF::new(x + 52., y + 32., w - 58., 21.),
                        Caption,
                        p.text_secondary,
                    );
                }
                Item::ActionRow(title, note, label, action) => {
                    let r = RectF::new(x, y, w, 52.);
                    let (id, down) = zone(RectF::new(r.right() - 94., y + 10., 86., 32.), action);
                    let hot = self.motion.hover_amount(id);
                    c.draw_file_row(r, 9., p, false, hot, down, 1.);
                    c.draw_text_vcenter(
                        title,
                        RectF::new(x + 12., y + 4., w - 115., 23.),
                        Body,
                        p.text_primary,
                    );
                    c.draw_text_vcenter(
                        note,
                        RectF::new(x + 12., y + 26., w - 115., 20.),
                        Caption,
                        p.text_secondary,
                    );
                    c.draw_button(
                        RectF::new(r.right() - 94., y + 10., 86., 32.),
                        label,
                        crate::ButtonTone::Tinted,
                        p,
                        hot,
                        down as u8 as f32,
                        1.,
                    );
                }
                Item::Toggle(title, note, on, action) => {
                    let r = RectF::new(x, y, w, 52.);
                    let (id, down) = zone(r, action);
                    let hot = self.motion.hover_amount(id);
                    c.draw_file_row(r, 9., p, false, hot, down, 1.);
                    c.draw_text_vcenter(
                        title,
                        RectF::new(x + 12., y + 4., w - 80., 23.),
                        Body,
                        p.text_primary,
                    );
                    c.draw_text_vcenter(
                        note,
                        RectF::new(x + 12., y + 26., w - 80., 20.),
                        Caption,
                        p.text_secondary,
                    );
                    let (t, stretch) = self.motion.toggle_state(id, *on);
                    c.draw_toggle(
                        RectF::new(r.right() - 54., y + 15., 42., 22.),
                        p,
                        t,
                        stretch,
                        hot,
                        1.,
                    );
                }
                Item::Views(title, values) => {
                    c.draw_text_vcenter(
                        title,
                        RectF::new(x + 10., y, w - 20., 24.),
                        Caption,
                        p.text_secondary,
                    );
                    let cell = (w - 12.) / 3.;
                    for (i, (label, selected, action)) in values.iter().enumerate() {
                        let r = RectF::new(
                            x + 9. + (i % 3) as f32 * cell,
                            y + 26. + (i / 3) as f32 * 44.,
                            cell - 6.,
                            40.,
                        );
                        let (id, down) = zone(r, action);
                        c.draw_file_row(
                            r,
                            8.,
                            p,
                            *selected,
                            self.motion.hover_amount(id),
                            down,
                            1.,
                        );
                        let ink = if *selected {
                            p.accent
                        } else {
                            p.text_secondary
                        };
                        let left = r.x + 10.;
                        let top = r.y + 11.;
                        let (cols, rows) = match i {
                            0 => (3, 4),
                            1 => (1, 4),
                            2 => (3, 1),
                            3 => (4, 4),
                            4 => (3, 3),
                            5 => (2, 2),
                            6 => (1, 1),
                            7 => (2, 3),
                            _ => (1, 2),
                        };
                        let (dx, dy) = (21. / cols as f32, 20. / rows as f32);
                        for a in 0..cols {
                            for b in 0..rows {
                                let color = if a == 0 { ink } else { ink.mul_alpha(0.62) };
                                c.fill_rounded(
                                    RectF::new(
                                        left + a as f32 * dx,
                                        top + b as f32 * dy,
                                        dx - 2.,
                                        dy - 2.,
                                    ),
                                    1.3,
                                    color,
                                );
                            }
                        }
                        c.draw_text_vcenter(
                            label,
                            RectF::new(left + 29., r.y, r.w - 42., r.h),
                            if r.w < 125. { Caption } else { Body },
                            if *selected { p.accent } else { p.text_primary },
                        );
                    }
                }
                Item::Choices(title, values) => {
                    c.draw_text_vcenter(
                        title,
                        RectF::new(x + 10., y, w - 20., 24.),
                        Caption,
                        p.text_secondary,
                    );
                    let cols = if values.len() == 4 {
                        4
                    } else {
                        values.len().clamp(1, 3)
                    };
                    let cell = (w - 12.) / cols as f32;
                    for (i, (label, selected, action)) in values.iter().enumerate() {
                        let r = RectF::new(
                            x + 9. + (i % cols) as f32 * cell,
                            y + 26. + (i / cols) as f32 * 38.,
                            cell - 6.,
                            32.,
                        );
                        let (id, down) = zone(r, action);
                        c.draw_button(
                            r,
                            label,
                            if *selected {
                                crate::ButtonTone::Tinted
                            } else {
                                crate::ButtonTone::Secondary
                            },
                            p,
                            self.motion.hover_amount(id),
                            down as u8 as f32,
                            1.,
                        );
                    }
                }
            }
            y += h;
        }
        c.pop_clip();
        self.motion.set_hovered(hovered);
        self.motion.set_pressed(pressed);
    }
}
#[test]
fn choice_grid_reserves_every_row() {
    let choices = Item::Choices("view", vec![("a", false, ()); 9]);
    assert_eq!(PreferenceGroup::height(&[choices]), 152.);
    assert_eq!(
        PreferenceGroup::height(&[Item::Views("view", vec![("v", false, ()); 9])]),
        170.
    );
}

#[test]
fn storage_meter_clamps_inconsistent_samples() {
    assert_eq!(meter_widths(200., 80, 20, 100), (120., 40.));
    assert_eq!(meter_widths(200., 10, 30, 5), (0., 200.));
    assert_eq!(meter_widths(200., 0, 0, 0), (0., 0.));
    assert_eq!(meter_widths(-1., 30, 10, 40), (0., 0.));
}
