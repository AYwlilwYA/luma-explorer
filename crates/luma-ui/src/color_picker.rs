use crate::{HoverDeck, RectF, Rgba, SpringValue, TextFieldState, theme::ACCENT_PRESETS};

pub fn color(n: u32) -> Rgba {
    Rgba::from_u8((n >> 16) as u8, (n >> 8) as u8, n as u8, 255)
}
pub fn rgb(c: Rgba) -> u32 {
    let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
    byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
}
pub fn parse(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.contains(',') {
        let body = if s.get(..4).is_some_and(|v| v.eq_ignore_ascii_case("rgb(")) {
            s[4..].strip_suffix(')')?
        } else {
            s
        };
        let mut v = body
            .split(',')
            .map(|x| x.trim().parse::<u8>().ok().map(u32::from));
        let n = v.next()?? << 16 | v.next()?? << 8 | v.next()??;
        return v.next().is_none().then_some(n);
    }
    let h = s.strip_prefix('#').unwrap_or(s);
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(n),
        3 => Some(((n & 0xf00) << 8 | (n & 0xf0) << 4 | (n & 15)) * 17),
        _ => None,
    }
}
fn hsv(n: u32, previous: f32) -> [f32; 3] {
    let Rgba { r, g, b, .. } = color(n);
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    if d == 0. {
        return [previous, 0., v];
    }
    let h = if v == r {
        ((g - b) / d).rem_euclid(6.)
    } else if v == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6., d / v, v]
}
fn from_hsv([h, s, v]: [f32; 3]) -> u32 {
    let f = |k: f32| v * (1. - s * (((k + h * 6.).rem_euclid(6.) - 3.).abs() - 1.).clamp(0., 1.));
    rgb(Rgba::new(f(3.), f(1.), f(5.), 1.))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Plane,
    Hue,
    Field,
    Original,
    Preset(usize),
    Cancel,
    Apply,
    Outside,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Cancel,
    Apply(u32),
}
pub struct Picker {
    original: u32,
    value: [f32; 3],
    pub field: TextFieldState,
    pressed: Option<Part>,
    hover: HoverDeck<Part>,
    motion: SpringValue,
    closing: bool,
}
impl Picker {
    pub fn new(original: u32) -> Self {
        let mut motion = SpringValue::snappy(0.);
        if crate::effective_motion_level() == 0 {
            motion.snap(1.)
        } else {
            motion.set_target(1.)
        }
        let mut out = Self {
            original,
            value: hsv(original, 0.),
            field: TextFieldState::new(40),
            pressed: None,
            hover: HoverDeck::default(),
            motion,
            closing: false,
        };
        out.sync();
        out
    }
    fn sync(&mut self) {
        self.field = TextFieldState::new(40);
        self.field.text = format!("#{:06X}", from_hsv(self.value));
        self.field.move_end(false);
    }
    pub fn edited(&mut self) {
        if let Some(n) = parse(&self.field.text) {
            self.value = hsv(n, self.value[0]);
        }
    }
    pub fn apply(&self) -> Option<Event> {
        parse(&self.field.text).map(Event::Apply)
    }
    pub fn close(&mut self) {
        self.closing = true;
        self.field.set_focused(false);
        self.pressed = None;
        self.motion.set_target(0.);
        if crate::effective_motion_level() == 0 {
            self.motion.snap(0.)
        }
    }
    pub fn done(&self) -> bool {
        self.closing && self.motion.is_settled()
    }
    pub fn closing(&self) -> bool {
        self.closing
    }
    pub fn active(&self) -> bool {
        !self.motion.is_settled()
            || self.hover.is_animating()
            || self.field.focused
            || !self.field.focus_spring.is_settled()
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        self.motion.step(dt) | self.hover.tick(dt) | self.field.tick(dt) | self.field.focused
    }
    pub fn cancel_press(&mut self) {
        self.pressed = None;
    }
    fn panel(&self, w: f32, h: f32) -> RectF {
        let width = (w - 22.).clamp(290., 502.);
        let height = (h - 24.).clamp(300., 440.);
        RectF::new(
            (w - width) * 0.5,
            (h - height) * 0.5 + 12. * (1. - self.motion.value),
            width,
            height,
        )
    }
    fn rect(p: RectF, k: Part) -> RectF {
        let x = p.x + 22.;
        let w = p.w - 44.;
        let b = p.bottom();
        match k {
            Part::Plane => RectF::new(x, p.y + 58., w, p.h - 270.),
            Part::Hue => RectF::new(x, b - 205., w, 28.),
            Part::Field => RectF::new(x, b - 116., w, 35.),
            Part::Original => RectF::new(p.right() - 114., p.y + 16., 40., 26.),
            Part::Preset(i) => {
                let a = w / 15.;
                RectF::new(x + a * i as f32, b - 171., a, 29.)
            }
            Part::Cancel => RectF::new(p.right() - 208., b - 48., 88., 32.),
            Part::Apply => RectF::new(p.right() - 112., b - 48., 90., 32.),
            Part::Outside => p,
        }
    }
    fn hit(p: RectF, x: f32, y: f32) -> Option<Part> {
        if !p.contains(x, y) {
            return Some(Part::Outside);
        }
        [
            Part::Plane,
            Part::Hue,
            Part::Field,
            Part::Original,
            Part::Apply,
            Part::Cancel,
        ]
        .into_iter()
        .chain((0..15).map(Part::Preset))
        .find(|k| Self::rect(p, *k).contains(x, y))
    }
    fn adjust(&mut self, p: RectF, x: f32, y: f32) {
        let Some(k @ (Part::Plane | Part::Hue)) = self.pressed else {
            return;
        };
        let r = Self::rect(p, k);
        let u = ((x - r.x) / r.w).clamp(0., 1.);
        if k == Part::Plane {
            self.value[1] = u;
            self.value[2] = 1. - ((y - r.y) / r.h).clamp(0., 1.);
        } else {
            self.value[0] = u
        }
        self.sync();
    }
    pub fn release(&mut self, w: f32, h: f32, x: f32, y: f32) -> Option<Event> {
        let p = self.panel(w, h);
        self.adjust(p, x, y);
        let k = self.pressed.take()?;
        if Self::hit(p, x, y) != Some(k) {
            return None;
        }
        match k {
            Part::Cancel | Part::Outside => return Some(Event::Cancel),
            Part::Apply => return self.apply(),
            Part::Original => self.value = hsv(self.original, 0.),
            Part::Preset(i) => self.value = hsv(rgb(ACCENT_PRESETS[i].1), self.value[0]),
            _ => return None,
        }
        self.sync();
        None
    }
}
#[cfg(windows)]
impl Picker {
    pub fn pointer(&mut self, c: &crate::LumaCanvas, w: f32, h: f32, x: f32, y: f32, down: bool) {
        let p = self.panel(w, h);
        let k = Self::hit(p, x, y);
        self.hover.set_hovered(k);
        if down {
            self.pressed = k;
            self.field.set_focused(k == Some(Part::Field));
        }
        if self.pressed == Some(Part::Field) {
            let r = Self::rect(p, Part::Field);
            let scroll = self
                .field
                .scroll_for_caret_with(r.w - 24., |s, i| c.measure_text_x(s, i));
            let pos = c.hit_test_text_char(&self.field.text, x - r.x - 12. + scroll);
            self.field.set_caret_from_click(pos, !down);
        }
        self.adjust(p, x, y)
    }
    pub fn draw(&self, c: &crate::LumaCanvas, p: &crate::LumaPalette, w: f32, h: f32) {
        use crate::{ButtonTone, widgets::TextStyle::*};
        let a = self.motion.value.clamp(0., 1.);
        let b = self.panel(w, h);
        let r = |k| Self::rect(b, k);
        let plane = r(Part::Plane);
        let hue = r(Part::Hue);
        let black = Rgba::new(0., 0., 0., 1.);
        let white = Rgba::new(1., 1., 1., 1.);
        c.fill_rounded(RectF::new(0., 0., w, h), 0., black.with_alpha(a * 0.46));
        c.fill_rounded(b, 16., p.card_bg.with_alpha(a));
        c.stroke_rounded(b, 16., 1., p.card_border.mul_alpha(a));
        c.draw_text_vcenter(
            "选择强调色",
            RectF::new(plane.x, b.y + 12., 160., 34.),
            Heading,
            p.text_primary.mul_alpha(a),
        );
        let n = from_hsv(self.value);
        let [hh, s, v] = self.value;
        let old = r(Part::Original);
        c.draw_text_vcenter(
            "原色",
            RectF::new(old.x - 36., old.y, 36., 26.),
            Caption,
            p.text_secondary.mul_alpha(a),
        );
        for (x, value) in [(old.x, self.original), (old.x + 51., n)] {
            let sw = RectF::new(x, old.y, 40., 26.);
            c.fill_rounded(sw, 6., color(value).mul_alpha(a));
            c.stroke_rounded(sw, 6., 1., p.card_border.mul_alpha(a));
        }
        use windows::Win32::Graphics::Direct2D::*;
        let gradient = |rect: RectF, rad: f32, vertical: bool, colors: &[Rgba]| {
            let stops = colors
                .iter()
                .enumerate()
                .map(|(i, col)| Common::D2D1_GRADIENT_STOP {
                    position: i as f32 / (colors.len() - 1) as f32,
                    color: col.mul_alpha(a).to_d2d(),
                })
                .collect::<Vec<_>>();
            let mut props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default();
            props.startPoint.X = rect.x;
            props.startPoint.Y = rect.y;
            props.endPoint.X = if vertical { rect.x } else { rect.right() };
            props.endPoint.Y = if vertical { rect.bottom() } else { rect.y };
            unsafe {
                if let Ok(sc) = c.target.CreateGradientStopCollection(
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) && let Ok(brush) = c.target.CreateLinearGradientBrush(&props, None, &sc)
                {
                    c.target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect.to_d2d(),
                            radiusX: rad,
                            radiusY: rad,
                        },
                        &brush,
                    );
                }
            }
        };
        gradient(plane, 9., false, &[white, color(from_hsv([hh, 1., 1.]))]);
        gradient(plane, 9., true, &[black.with_alpha(0.), black]);
        gradient(
            hue.inset(0., 7.),
            7.,
            false,
            &[
                0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000,
            ]
            .map(color),
        );
        let ring = |x: f32, y: f32| {
            let rect = RectF::new(x - 7., y - 7., 14., 14.);
            c.stroke_rounded(rect, 7., 4., black.with_alpha(0.55 * a));
            c.stroke_rounded(rect, 7., 2., white.mul_alpha(a));
        };
        ring(plane.x + s * plane.w, plane.y + (1. - v) * plane.h);
        ring(hue.x + hh * hue.w, hue.y + 14.);
        for (i, &(_, col)) in ACCENT_PRESETS.iter().enumerate() {
            let part = Part::Preset(i);
            let t = self.hover.hover_amount(part);
            let sw = r(part).inset(3. - t, 4. - t);
            c.fill_rounded(sw, 5., col.mul_alpha(a));
            if rgb(col) == n {
                c.stroke_rounded(sw.inset(-2., -2.), 6., 1.5, p.text_primary.mul_alpha(a));
            }
        }
        let f = r(Part::Field);
        c.draw_text_vcenter(
            "HEX 或 RGB",
            RectF::new(f.x, f.y - 24., f.w, 22.),
            Caption,
            p.text_secondary.mul_alpha(a),
        );
        c.draw_text_field_state(f, 7., &self.field, "#60A5FA 或 96, 165, 250", false, p, a);
        let valid = self.apply().is_some();
        let hint = if valid {
            format!(
                "#{:06X}     RGB  {}, {}, {}",
                n,
                n >> 16,
                (n >> 8) & 255,
                n & 255
            )
        } else {
            "请输入 3 或 6 位十六进制色值，或 0–255 的 RGB 三色值".into()
        };
        c.draw_text_vcenter(
            &hint,
            RectF::new(f.x, f.bottom() + 2., f.w, 24.),
            Caption,
            if valid { p.text_secondary } else { p.danger }.mul_alpha(a),
        );
        for (k, label, tone) in [
            (Part::Cancel, "取消", ButtonTone::Secondary),
            (Part::Apply, "应用", ButtonTone::Primary),
        ] {
            c.draw_button(
                r(k),
                label,
                tone,
                p,
                self.hover.hover_amount(k),
                (self.pressed == Some(k)) as u8 as f32,
                if k == Part::Apply && !valid {
                    a * 0.4
                } else {
                    a
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_hex_and_rgb() {
        for s in ["#f80", "FF8800", " 255,136,0 ", "rgb(255, 136, 0)"] {
            assert_eq!(parse(s), Some(0xff8800))
        }
        for s in ["#ggg", "1234", "256,0,0", "0,0,0,1", "αβ", ""] {
            assert_eq!(parse(s), None)
        }
    }
    #[test]
    fn roundtrips() {
        for n in (0..=0xffffff).step_by(197) {
            assert_eq!(from_hsv(hsv(n, 0.)), n);
        }
        for n in [0xffffff, 0, 0x808080, 0x00ff00] {
            assert_eq!(from_hsv(hsv(n, 0.5)), n);
        }
    }
    #[test]
    fn invalid_input_cannot_commit() {
        let mut c = Picker::new(0x112233);
        c.field.text = "#ff".into();
        c.edited();
        assert_eq!(c.apply(), None);
        c.field.text = "rgb(0,255,0)".into();
        c.edited();
        assert_eq!(c.apply(), Some(Event::Apply(0xff00)));
    }
}

#[cfg(windows)]
pub fn handles(msg: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONUP
            | WM_RBUTTONDOWN
            | WM_MOUSEWHEEL
            | WM_KEYDOWN
            | WM_CHAR
            | WM_CAPTURECHANGED
            | WM_CANCELMODE
            | WM_KILLFOCUS
    ) {
        return false;
    }
    true
}

#[cfg(windows)]
impl Picker {
    pub fn input(
        &mut self,
        canvas: Option<&crate::LumaCanvas>,
        (width, height, dpi): (f32, f32, f32),
        msg: u32,
        w: windows::Win32::Foundation::WPARAM,
        l: windows::Win32::Foundation::LPARAM,
        copy: impl Fn(&str) -> bool,
        paste: impl Fn() -> Option<String>,
    ) -> (bool, Option<Event>) {
        use windows::Win32::UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT},
            WindowsAndMessaging::*,
        };
        let px_to_dip = |px: i16, d: f32| px as f32 * 96. / d;
        let p = self;
        if p.closing() {
            return (true, None);
        }
        let x = px_to_dip(l.0 as i16, dpi);
        let y = px_to_dip((l.0 >> 16) as i16, dpi);

        let mut result = None;
        match msg {
            WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
                p.cancel_press();
                return (false, None);
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(c) = canvas {
                    let capture = msg != WM_MOUSEMOVE;
                    p.pointer(c, width, height, x, y, capture);
                    if msg == WM_LBUTTONDBLCLK && p.field.focused {
                        p.field.select_all();
                    }
                }
            }
            WM_LBUTTONUP => result = p.release(width, height, x, y),
            WM_CHAR => {
                if let Some(ch) =
                    char::from_u32(w.0 as u32).filter(|c| c.is_ascii_graphic() || *c == ' ')
                {
                    if !p.field.focused {
                        p.field.set_focused(true);
                        p.field.select_all();
                    }
                    p.field.insert_char(ch);
                    p.edited();
                }
            }
            WM_KEYDOWN => {
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let f = &mut p.field;
                match w.0 {
                    27 => result = Some(Event::Cancel),
                    13 => result = p.apply(),
                    9 => {
                        f.set_focused(true);
                        f.select_all();
                    }
                    65 if ctrl => {
                        f.set_focused(true);
                        f.select_all();
                    }
                    67 if ctrl => {
                        let _ = copy(&if f.selection_range().is_some() {
                            f.selected_text()
                        } else {
                            f.text.clone()
                        });
                    }
                    88 if ctrl => {
                        if f.selection_range().is_some() && copy(&f.selected_text()) {
                            f.delete_selection();
                        }
                    }
                    86 if ctrl => {
                        if let Some(s) = paste() {
                            if !f.focused {
                                f.set_focused(true);
                                f.select_all();
                            }
                            if s.trim().chars().count() <= f.max_chars {
                                f.insert_str(s.trim());
                            }
                        }
                    }
                    90 if ctrl => {
                        f.undo();
                    }
                    89 if ctrl => {
                        f.redo();
                    }
                    8 if f.focused => f.backspace(),
                    46 if f.focused => f.delete_forward(),
                    37 if f.focused => f.move_left(shift),
                    39 if f.focused => f.move_right(shift),
                    36 if f.focused => f.move_home(shift),
                    35 if f.focused => f.move_end(shift),
                    _ => {}
                }
                p.edited();
            }
            _ => {}
        }

        (true, result)
    }
}
