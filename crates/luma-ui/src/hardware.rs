//! 设备主页共用布局，滚动、绘制、键盘定位使用同一行矩形。
use super::*;
impl PanelLayout {
    pub(super) fn hardware_rect(self, i: usize, on: usize, off: usize) -> RectF {
        let w = self.content().2;
        let cols = if w >= 604. { 2 } else { 1 };
        let h = 68.;
        if i == 0 {
            return RectF::new(0., 0., w, h);
        }
        let n = i - 1;
        if n < on {
            let step = (w + 10.) / cols as f32;
            return RectF::new(
                (n % cols) as f32 * step,
                h + 40. + (n / cols) as f32 * 76.,
                step - 10.,
                68.,
            );
        }
        let top = h
            + 40.
            + if on == 0 {
                0.
            } else {
                32. + on.div_ceil(cols) as f32 * 76.
            };
        let gap = if off > 0 && n >= on + off { 40. } else { 0. };
        RectF::new(0., top + gap + (n - on) as f32 * 50., w, 50.)
    }
}

impl<A: Clone> PanelPainter<'_, A> {
    pub(super) fn hardware_row(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        r: RectF,
        row: &PanelRow<A>,
        a: f32,
        ink: Option<CardInk<'_>>,
    ) -> bool {
        let id = row.id;
        let cy = r.y + r.h * 0.5;
        let fg = p.text_primary.mul_alpha(a);
        let muted = p.text_secondary.mul_alpha(a);
        let (start, end, dot) = match &row.widget {
            PanelWidget::BluetoothMaster {
                enabled,
                toggle,
                pending,
                add,
            } => {
                c.fill_rounded(r, 10., p.card_bg.mul_alpha(a));
                let pill = RectF::new(r.x + 16., cy - 12., 44., 24.);
                let (k, s) = self.hover_deck.toggle_state(id, enabled.unwrap_or(false));
                if let Some((_, phase)) = pending {
                    c.draw_pending_toggle(pill, p, k, s, *phase, a);
                } else {
                    c.draw_toggle(
                        pill,
                        p,
                        k,
                        s,
                        self.hover_deck.hover_amount(id),
                        if enabled.is_some() { a } else { 0.35 * a },
                    );
                    if enabled.is_some() {
                        self.hit(id, pill.inset(-6., -6.), toggle.clone(), true);
                        self.control(pill, 12.);
                    }
                }
                let add_r = RectF::new(r.right() - 122., cy - 17., 106., 34.);
                self.button(
                    (c, p, a),
                    add_r,
                    id + 1,
                    "＋ 添加设备",
                    ButtonTone::Primary,
                    add.clone(),
                );
                (pill.right() + 14., add_r.x - 10., false)
            }
            PanelWidget::BluetoothDevice {
                connected,
                action,
                link,
            } => {
                let online = *connected == Some(true);
                if online {
                    c.fill_rounded(r, 10., p.card_bg.mul_alpha(a));
                }
                c.draw_row_reveal(r, 9., p, a, false);
                device_symbol(c, &row.title, r.x + 26., cy, muted);
                let more = RectF::new(r.right() - 46., cy - 16., 34., 32.);
                self.button((c, p, a), more, id, "", ButtonTone::Ghost, action.clone());
                draw_icon(c, LumaIcon::MoreDots, more.x + 17., cy, 16., fg);
                let mut end = more.x - 6.;
                if let Some((label, act)) = link {
                    self.button(
                        (c, p, a),
                        RectF::new(end - 56., cy - 16., 56., 32.),
                        id + 1,
                        label,
                        ButtonTone::Ghost,
                        act.clone(),
                    );
                    end -= 62.;
                }
                (r.x + 50., end, online)
            }
            _ => return false,
        };
        if row.selected {
            c.stroke_rounded(r.inset(1., 1.), 9., 1., p.accent.mul_alpha(a));
        }
        if let Some(ink) = ink {
            ink.draw(c, p, r, 9., a);
        }
        let label = |s: &str, x: f32, y: f32, style: TextStyle, color: Rgba| {
            let width = (end - x).max(1.);
            c.draw_text_vcenter(
                &c.fit_label(s, width, style),
                RectF::new(x, y, width, 20.),
                style,
                color,
            );
        };
        label(&row.title, start, cy - 21., TextStyle::BodyBold, fg);
        if dot {
            c.fill_rounded(
                RectF::new(start, cy + 8., 6., 6.),
                3.,
                p.success.mul_alpha(a),
            );
        }
        label(
            &row.detail,
            start + if dot { 11. } else { 0. },
            cy + 1.,
            TextStyle::Caption,
            muted,
        );
        true
    }
}

pub(super) fn device_symbol(c: &LumaCanvas, title: &str, x: f32, y: f32, color: Rgba) {
    let name = title.to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|s| name.contains(s));
    let rect = |dx, dy, w, h, r| c.stroke_rounded(RectF::new(x + dx, y + dy, w, h), r, 1.5, color);
    let line = |a, b, d, e| c.draw_line(x + a, y + b, x + d, y + e, 1.5, color);
    if has(&["麦克风", "microphone"]) {
        draw_icon(c, LumaIcon::Mic, x, y, 18., color);
    } else if has(&["音箱", "音响", "speaker"]) {
        draw_icon(c, LumaIcon::Volume, x, y, 18., color);
    } else if title == "显示器" {
        draw_icon(c, LumaIcon::Monitor, x, y, 19., color);
    } else if title == "摄像头" {
        rect(-10., -6., 20., 13., 3.);
        rect(-3., -3., 6., 6., 3.);
        line(-4., 10., 4., 10.);
    } else if has(&["键盘", "keyboard", "keychron"]) {
        rect(-10., -7., 20., 14., 3.);
        for i in -2..=2 {
            line(i as f32 * 3., -3., i as f32 * 3., -1.);
        }
        line(-6., 3., 6., 3.);
    } else if has(&["mouse", "鼠标", "mx master", "logi m"]) {
        rect(-6., -10., 12., 20., 6.);
        line(0., -6., 0., -2.);
    } else if has(&[
        "耳机",
        "headset",
        "buds",
        "pods",
        "headphone",
        "enco",
        "音频",
    ]) {
        crate::icons::d2d::draw_arc(c, x, y, 9., -std::f32::consts::PI, 0., 1.5, color);
        for dx in [-9., 5.] {
            rect(dx, -1., 4., 9., 2.);
        }
    } else if has(&["gamepad", "手柄", "controller", "xbox"]) {
        rect(-10., -6., 20., 13., 5.);
        line(-7., 0., -1., 0.);
        line(-4., -3., -4., 3.);
        line(3., 1., 3., 3.);
        line(6., -3., 6., -1.);
    } else {
        draw_icon(c, LumaIcon::Bluetooth, x, y, 20., color);
    }
}

#[test]
fn bluetooth_rows_fit_grouped_view() {
    for width in [640., 1080., 1600.] {
        for on in 0..6 {
            for off in 0..7 {
                let l = PanelLayout {
                    width,
                    height: 550.,
                    kind: PanelKind::DevicesHome(on, off),
                    count: 1 + on + off + 7,
                };
                let rows: Vec<_> = (0..l.count).map(|i| l.row_rect(i, 0., 0.)).collect();
                for pair in rows.windows(2) {
                    assert!(pair[0].bottom() <= pair[1].y || pair[0].right() < pair[1].x);
                }
                assert!(
                    (l.row_rect(l.count - 1, l.max_scroll(), 0.).bottom()
                        - (l.height - FOOT - 16.))
                        .abs()
                        < 0.1
                );
            }
        }
    }
}
