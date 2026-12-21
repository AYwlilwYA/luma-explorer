use super::*;

pub enum Overview {
    Identity { model: String, system: String },
    Hardware { arch: String, memory: String },
    Activity { power: String },
}

pub fn section_height(w: f32) -> f32 {
    if w < 570. { 184. } else { 146. }
}

pub fn grid_shape(w: f32) -> (usize, f32, f32) {
    let cols = (((w + 16.) / 232.).floor() as usize).clamp(1, 5);
    let cell = (w + 16.) / cols as f32 - 16.;
    (cols, cell.clamp(202., 238.) + 14., 2.)
}

fn lines(c: &LumaCanvas, text: &str, r: RectF, style: TextStyle, color: Rgba) {
    let mut end = text.len();
    if c.measure_text_width(text, style) > r.w {
        let mut n = 0;
        for (i, ch) in text.char_indices().take(96) {
            if c.measure_text_width(&text[..i + ch.len_utf8()], style) > r.w {
                break;
            }
            n = i + ch.len_utf8();
            if ch == ' ' && c.measure_text_width(&text[..i], style) > r.w * 0.6 {
                break;
            }
        }
        end = n;
    }
    c.draw_text_vcenter(&text[..end], r, style, color);
    if end < text.len() {
        c.draw_text_vcenter(
            text[end..].trim_start(),
            RectF::new(r.x, r.y + r.h, r.w, r.h),
            style,
            color,
        );
    }
}

impl Overview {
    pub fn draw(&self, c: &LumaCanvas, p: &LumaPalette, r: RectF, a: f32, value: &str) {
        self.draw_inner(c, p, r, a, value, None);
    }

    fn draw_inner(&self, c: &LumaCanvas, p: &LumaPalette, r: RectF, a: f32, value: &str,
        feedback: Option<CardInk<'_>>) {
        let narrow = r.w < 570.;
        let identity = matches!(self, Self::Identity { .. });
        let (icon, title, detail, right, sub) = match self {
            Self::Identity { model, system } => (
                LumaIcon::ThisPc,
                "设备名称",
                model.as_str(),
                "Windows 版本",
                system,
            ),
            Self::Hardware { arch, memory } => (
                LumaIcon::ControlCenter,
                "处理器",
                arch.as_str(),
                "物理内存",
                memory,
            ),
            Self::Activity { power } => (
                LumaIcon::Battery,
                "系统运行时间",
                "自上次启动以来",
                "供电状态",
                power,
            ),
        };
        let accent = p.accent.mul_alpha(a);
        let muted = p.text_secondary.mul_alpha(a);
        let fg = p.text_primary.mul_alpha(a);
        let x = r.x + 76.;
        let y = r.y + 18.;
        let side = if narrow { r.right() } else { r.x + r.w * 0.55 };
        c.fill_rounded(
            r,
            16.,
            p.card_bg
                .lerp(p.accent, if identity { 0.095 } else { 0. })
                .mul_alpha(a),
        );
        c.stroke_rounded(r, 16., 1., p.card_border.mul_alpha(a));
        c.draw_proximity_reveal(r, 16., p, a, false);
        if let Some(ink) = feedback { ink.draw(c, p, r, 16., a); }
        c.fill_rounded(
            RectF::new(r.x + 18., y + 2., 42., 42.),
            13.,
            p.accent_soft.mul_alpha(a),
        );
        draw_icon(c, icon, r.x + 39., y + 23., 24., accent);
        let width = side - x - 14.;
        c.draw_text_vcenter(
            title,
            RectF::new(x, y, width, 19.),
            TextStyle::Caption,
            muted,
        );
        lines(
            c,
            value,
            RectF::new(x, y + 23., width, 22.),
            if identity {
                TextStyle::Title
            } else {
                TextStyle::BodyBold
            },
            fg,
        );
        c.draw_text_vcenter(
            detail,
            RectF::new(x, y + 69., width, 20.),
            TextStyle::Caption,
            muted,
        );
        let (sx, sy) = if narrow {
            (x, y + 94.)
        } else {
            c.draw_line(
                side,
                y + 2.,
                side,
                r.bottom() - 20.,
                1.,
                p.divider.mul_alpha(a),
            );
            (side + 20., y)
        };
        let sw = r.right() - sx - 12.;
        c.draw_text_vcenter(
            right,
            RectF::new(sx, sy, sw, 19.),
            TextStyle::Caption,
            muted,
        );
        if !narrow && let Some((first, rest)) = sub.split_once("  ·  ") {
            c.draw_text_vcenter(
                first,
                RectF::new(sx, sy + 24., sw, 23.),
                TextStyle::BodyBold,
                fg,
            );
            lines(
                c,
                rest,
                RectF::new(sx, sy + 55., sw, 20.),
                TextStyle::Caption,
                muted,
            );
        } else {
            lines(
                c,
                sub,
                RectF::new(sx, sy + 22., sw, 18.),
                TextStyle::Body,
                fg,
            );
        }
    }
}

impl<A: Clone> PanelPainter<'_, A> {
    pub(super) fn draw_device_row(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        r: RectF,
        row: &PanelRow<A>,
        a: f32,
        grid: bool,
        feedback: Option<CardInk<'_>>,
    ) -> bool {
        use PanelWidget as W;
        if let W::Overview(section) = &row.widget {
            section.draw_inner(c, p, r, a, &row.title, feedback);
            return true;
        }
        if !grid {
            return false;
        }
        let id = row.id;
        let (icon, hot) = match &row.widget {
            W::Link(icon, _) => (*icon, false),
            W::Button(..) | W::Warning | W::Info => (LumaIcon::Settings, false),
            W::Endpoint { input, main, .. } => (
                if *input {
                    LumaIcon::Mic
                } else {
                    LumaIcon::Volume
                },
                *main,
            ),
            W::Volume { input, muted, .. } => (VolumeLayout::icon(*input, *muted), false),
            W::Range { .. } => (LumaIcon::Volume, false),
            W::Printer { default, .. } => (LumaIcon::Printer, *default),
            _ => return false,
        };
        let hover = self.hover_deck.hover_amount(id);
        let press = self.hover_deck.press_amount(id);
        let bg = if hot { 0.095 } else { 0. };
        let frame = r.inset(press * 1.5, press);
        let x = r.x + 17.;
        let w = r.w - 34.;
        let y = r.y + 16. + press;
        let accent = p.accent.mul_alpha(a);
        let fg = p.text_primary.mul_alpha(a);
        let muted = p.text_secondary.mul_alpha(a);
        c.fill_rounded(
            frame,
            15.,
            p.card_bg.lerp(p.accent, bg + hover * 0.055).mul_alpha(a),
        );
        c.stroke_rounded(
            frame,
            15.,
            1.,
            if row.selected {
                accent
            } else {
                p.card_border.mul_alpha(a)
            },
        );
        c.draw_proximity_reveal(frame, 15., p, a, false);
        if let Some(ink) = feedback { ink.draw(c, p, frame, 15., a); }
        let symbol = RectF::new(x, y, 40., 40.);
        c.fill_rounded(symbol, 12., p.accent_soft.mul_alpha(a));
        draw_icon(c, icon, x + 20., y + 20., 23. + hover, accent);
        lines(
            c,
            &row.title,
            RectF::new(x, y + 51., w, 21.),
            TextStyle::BodyBold,
            fg,
        );
        let warn = matches!(row.widget, W::Warning | W::Printer { problem: true, .. });
        lines(
            c,
            &row.detail,
            RectF::new(x, y + 95., w, 18.),
            TextStyle::Caption,
            if warn { p.warning.mul_alpha(a) } else { muted },
        );
        let foot = RectF::new(x, r.bottom() - 45., w, 32.);
        let tag = RectF::new(x + 45., y, w - 45., 40.);
        match &row.widget {
            W::Link(_, action) | W::Button(_, action) => {
                let label = if let W::Button(t, _) = &row.widget {
                    *t
                } else {
                    "打开"
                };
                c.draw_text_vcenter(label, foot, TextStyle::Caption, accent);
                draw_icon(
                    c,
                    LumaIcon::Forward,
                    foot.right() - 10. + hover * 2.,
                    foot.y + 16.,
                    15.,
                    accent,
                );
                self.hit(id, r, action.clone(), true);
                self.control(r, 15.);
            }
            W::Endpoint {
                main,
                comm,
                default,
                communication,
                ..
            } => {
                if *main {
                    c.draw_text_centered("✓  默认设备", tag, TextStyle::BodyBold, accent);
                } else {
                    let upper = RectF::new(r.x, r.y, r.w, foot.y - r.y - 3.);
                    self.hit(id, upper, default.clone(), true);
                    self.control(upper, 15.);
                    c.draw_text_centered("设为默认", tag, TextStyle::BodyBold, accent);
                }
                if *comm {
                    c.draw_text_vcenter("✓  默认通信设备", foot, TextStyle::Body, accent);
                } else {
                    self.button(
                        (c, p, a),
                        foot,
                        id + 1,
                        "设为通信设备",
                        ButtonTone::Secondary,
                        communication.clone(),
                    );
                }
            }
            W::Printer {
                default,
                queue,
                preferences,
                set_default,
                ..
            } => {
                if *default {
                    c.draw_text_centered("✓  默认打印机", tag, TextStyle::BodyBold, accent);
                } else {
                    self.button(
                        (c, p, a),
                        tag,
                        id + 2,
                        "设为默认",
                        ButtonTone::Secondary,
                        set_default.clone(),
                    );
                }
                let half = (foot.w - 8.) * 0.5;
                self.button(
                    (c, p, a),
                    RectF::new(foot.x, foot.y, half, foot.h),
                    id,
                    "队列",
                    ButtonTone::Tinted,
                    queue.clone(),
                );
                self.button(
                    (c, p, a),
                    RectF::new(foot.right() - half, foot.y, half, foot.h),
                    id + 1,
                    "首选项",
                    ButtonTone::Secondary,
                    preferences.clone(),
                );
            }
            W::Volume {
                label,
                progress,
                slider,
                dragging,
                ..
            }
            | W::Range {
                label,
                progress,
                slider,
                dragging,
                ..
            } => {
                if let W::Volume {
                    muted, mute, input, ..
                } = &row.widget
                {
                    if *muted && *input {
                        c.draw_line(
                            x + 10.,
                            y + 30.,
                            x + 30.,
                            y + 10.,
                            2.,
                            p.warning.mul_alpha(a),
                        );
                    }
                    self.hit(id + 1, symbol, mute.clone(), true);
                    self.control(symbol, 12.);
                }
                c.draw_text_centered(label, tag, TextStyle::Heading, fg);
                c.draw_slider(foot, *progress, p, hover, *dragging, a);
                self.hit(id, foot, slider.clone(), true);
                self.control(foot, 16.);
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_fits_cards_and_dual_actions() {
        for width in 320..1161 {
            let (cols, pitch, _) = grid_shape(width as f32);
            let card = (width as f32 + 16.) / cols as f32 - 16.;
            assert!(card >= 216. && pitch >= 216.);
            assert!((card - 42.) / 2. >= 84.);
        }
        assert_eq!(grid_shape(730.).0, 3);
    }
}
