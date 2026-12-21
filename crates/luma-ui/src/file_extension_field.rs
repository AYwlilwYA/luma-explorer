//! 扩展名输入、查询与常用类型快捷选择。
use super::*;

fn slots(r: RectF) -> [RectF; 7] {
    let narrow = r.w < 545.;
    let x = r.x + 14.;
    let y = r.y + if narrow { 13. } else { (r.h - 36.) * 0.5 };
    let w = (r.w - 28.).max(0.);
    let presets = if narrow { w } else { (w * 0.54).min(356.) };
    let query = if narrow { w } else { w - presets - 14. };
    std::array::from_fn(|n| match n {
        0 => RectF::new(x, y, (query - 78.).max(0.), 36.),
        1 => RectF::new(x + query - 70., y, 70., 36.),
        _ => {
            let step = (presets + 6.) / 5.;
            RectF::new(
                x + w - presets + step * (n - 2) as f32,
                y + if narrow { 48. } else { 0. },
                step - 6.,
                36.,
            )
        }
    })
}

impl<A: Clone> PanelPainter<'_, A> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn extension_field(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        r: RectF,
        id: u32,
        field: &TextFieldState,
        focus: &A,
        submit: &A,
        presets: &[(&'static str, A); 5],
        selected: bool,
        a: f32,
        feedback: Option<CardInk<'_>>,
    ) {
        let boxs = slots(r);
        c.fill_rounded(r, 14., p.card_bg.mul_alpha(a));
        c.stroke_rounded(
            r,
            14.,
            1.,
            if selected { p.accent } else { p.card_border }.mul_alpha(a),
        );
        if let Some(ink) = feedback { ink.draw(c, p, r, 14., a); }
        c.draw_text_field_state(boxs[0], 9., field, "输入扩展名，如 .xyz", true, p, a);
        self.hit(id, boxs[0], focus.clone(), true);
        self.control(boxs[0], 9.);
        self.button(
            (c, p, a),
            boxs[1],
            id + 1,
            "查询",
            ButtonTone::Primary,
            submit.clone(),
        );
        for (i, (label, act)) in presets.iter().enumerate() {
            let on = field.text.eq_ignore_ascii_case(label);
            self.button(
                (c, p, a),
                boxs[i + 2],
                id + i as u32 + 2,
                label,
                if on {
                    ButtonTone::Tinted
                } else {
                    ButtonTone::Secondary
                },
                act.clone(),
            );
        }
    }
}

#[test]
fn file_extension_controls_fit_narrow_and_wide_settings() {
    for width in [322., 443., 544., 545., 748., 1150.] {
        let r = RectF::new(16., 10., width, if width < 545. { 110. } else { 70. });
        let rects = slots(r);
        for (i, a) in rects.iter().enumerate() {
            assert!(a.x >= r.x && a.right() <= r.right() && a.bottom() <= r.bottom());
            for b in &rects[i + 1..] {
                assert!(a.right() < b.x || a.bottom() < b.y);
            }
        }
    }
}
