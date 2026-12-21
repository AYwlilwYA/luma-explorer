//! 两列设置卡片。窄窗口回落到单列。
use super::*;

pub fn columns(w: f32) -> usize {
    if w >= 590. { 2 } else { 1 }
}

fn split(text: &str, mut fits: impl FnMut(&str) -> bool) -> (&str, &str) {
    if fits(text) {
        return (text, "");
    }
    let end = text
        .char_indices()
        .skip(1)
        .take_while(|(i, _)| fits(&text[..*i]))
        .last()
        .map(|(i, _)| i)
        .unwrap_or_else(|| text.chars().next().map_or(0, char::len_utf8));
    (&text[..end], text[end..].trim_start())
}

impl<A: Clone> PanelPainter<'_, A> {
    pub fn takeover_demo(
        &mut self,
        paint: (&LumaCanvas, &LumaPalette, f32),
        row: PanelRow<A>,
        r: RectF,
        ripples: &RipplePool,
        scale: f32,
    ) -> Option<ClickSurface> {
        let card = std::cell::Cell::new(None);
        let feedback = CardInk::Demo { pool: ripples, scale, card: &card };
        self.takeover_card(paint.0, paint.1, row, r, paint.2, feedback);
        card.get()
    }

    pub(super) fn takeover_card(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        row: PanelRow<A>,
        r: RectF,
        a: f32,
        feedback: CardInk<'_>,
    ) {
        use PanelWidget as W;
        let id = row.id;
        let hover = self.hover_deck.hover_amount(id);
        let press = self.hover_deck.press_amount(id);
        let frame = r.inset(press * 1.4, press);
        let on = matches!(&row.widget, W::Toggle(true, _) | W::PendingToggle(true, _));
        let warn = matches!(&row.widget, W::Warning | W::Confirm { .. });
        let bg = if on { 0.085 } else { 0. };
        c.fill_rounded(
            frame,
            15.,
            p.card_bg.lerp(p.accent, bg + hover * 0.065).mul_alpha(a),
        );
        c.stroke_rounded(
            frame,
            15.,
            1.,
            if row.selected {
                p.accent
            } else {
                p.card_border
            }
            .mul_alpha(a),
        );
        c.draw_proximity_reveal(frame, 15., p, a, false);
        feedback.draw(c, p, frame, 15., a);
        let x = r.x + 18.;
        let w = r.w - 36.;
        let top = r.y + 13. + press;
        c.draw_text_vcenter(
            &row.title,
            RectF::new(x, top, w, 23.),
            TextStyle::BodyBold,
            p.text_primary.mul_alpha(a),
        );
        let mut tail = row.detail.as_str();
        let lines = if r.h < 150. && !matches!(row.widget, W::Info) { 3 } else { 4 };
        for i in 0..lines {
            let (part, rest) = if i + 1 == lines {
                (tail, "")
            } else {
                split(tail, |s| c.measure_text_width(s, TextStyle::Caption) <= w)
            };
            c.draw_text_vcenter(
                part,
                RectF::new(x, top + 26. + i as f32 * 16., w, 16.),
                TextStyle::Caption,
                if warn { p.warning } else { p.text_secondary }.mul_alpha(a),
            );
            tail = rest;
            if tail.is_empty() {
                break;
            }
        }
        let y = r.bottom() - 45.;
        let right = r.right() - 18.;
        let label = |text: &str, color: Rgba| {
            c.draw_text_vcenter(
                text,
                RectF::new(x, y, w - 65., 32.),
                TextStyle::Caption,
                color.mul_alpha(a),
            )
        };
        let pill = RectF::new(right - 44., y + 4., 44., 24.);
        match row.widget {
            W::Link(icon, act) => {
                draw_icon(c, icon, x + 10., y + 16., 20., p.accent.mul_alpha(a));
                c.draw_text_vcenter(
                    "选择模式",
                    RectF::new(x + 30., y, (w - 58.).max(1.), 32.),
                    TextStyle::BodyBold,
                    p.accent.mul_alpha(a),
                );
                c.draw_chevron(right - 10. + hover * 3., y + 16., 10., 0., 1.5,
                    p.text_secondary.lerp(p.accent, hover).mul_alpha(a));
                self.hit(id, r, act, true);
                self.control(r, 15.);
            }
            W::Toggle(on, act) => {
                label(
                    if on { "已开启" } else { "已关闭" },
                    if on { p.accent } else { p.text_secondary },
                );
                let (progress, stretch) = self.hover_deck.toggle_state(id, on);
                c.draw_toggle(pill, p, progress, stretch, hover, a);
                self.hit(id, r, act, true);
                self.control(pill, 12.);
            }
            W::PendingToggle(on, phase) => {
                label("正在切换并核对…", p.text_secondary);
                let (progress, stretch) = self.hover_deck.toggle_state(id, on);
                c.draw_pending_toggle(pill, p, progress, stretch, phase, a);
            }
            W::Confirm { cancel, accept } => {
                self.button(
                    (c, p, a),
                    RectF::new(right - 152., y, 72., 32.),
                    id + 5,
                    "取消",
                    ButtonTone::Secondary,
                    cancel,
                );
                self.button(
                    (c, p, a),
                    RectF::new(right - 72., y, 72., 32.),
                    id + 6,
                    "确认",
                    ButtonTone::Primary,
                    accept,
                );
            }
            W::Button(title, act) => self.button(
                (c, p, a),
                RectF::new(right - 80., y, 80., 32.),
                id,
                title,
                ButtonTone::Secondary,
                act,
            ),
            W::Warning => label("无法读取", p.warning),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn takeover_grid_fits_six_cards_and_wraps_cjk() {
        let layout = PanelLayout {
            width: 996.,
            height: 660.,
            count: 6,
            kind: PanelKind::Integration,
        };
        assert_eq!(layout.max_scroll(), 0.);
        assert_eq!(layout.row_rect(0, 0., 0.).y, layout.row_rect(1, 0., 0.).y);
        assert!(layout.row_rect(3, 0., 0.).bottom() < layout.row_rect(4, 0., 0.).y);
        let compact = PanelLayout { width: 964., height: 603., ..layout };
        assert_eq!(compact.max_scroll(), 0.);
        assert!(compact.row_rect(5, 0., 0.).bottom() <= compact.height - FOOT);
        assert!(compact.row_rect(5, 0., 0.).h >= 136.);
        assert_eq!(columns(512.), 1);
        let narrow = PanelLayout { width: 520., height: 500., ..layout };
        assert!(narrow.row_rect(0, 0., 0.).bottom() < narrow.row_rect(1, 0., 0.).y);
        assert!(narrow.max_scroll() > 0.);
        assert_eq!(
            split("桌面和任务栏", |s| s.chars().count() <= 2),
            ("桌面", "和任务栏")
        );
    }
}
