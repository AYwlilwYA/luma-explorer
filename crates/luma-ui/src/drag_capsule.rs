//! 文件和标签拖动提示。
use crate::RectF;

const HEIGHT: f32 = 27.;
const MAX_ANGLE: f32 = 17. * std::f32::consts::PI / 180.;

/// 吊牌的速度驱动按时间积分，鼠标事件频率不改变摆幅。
#[derive(Default)]
pub struct Pendant {
    pub angle_rad: f32,
    velocity: f32,
    drive: f32,
}

impl Pendant {
    pub fn apply_velocity(&mut self, speed: f32) {
        self.drive = (-speed * 0.00026).clamp(-MAX_ANGLE, MAX_ANGLE);
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if crate::effective_motion_level() == 0 {
            *self = Self::default();
            return false;
        }
        self.integrate(dt)
    }

    fn integrate(&mut self, dt: f32) -> bool {
        let mut remaining = dt.clamp(0.,0.05);
        while remaining > 0. {
            let h = remaining.min(0.004);
            self.velocity += (540. * (self.drive - self.angle_rad) - 19. * self.velocity) * h;
            self.angle_rad = (self.angle_rad + self.velocity*h).clamp(-MAX_ANGLE, MAX_ANGLE);
            if self.angle_rad.abs() >= MAX_ANGLE { self.velocity = 0.; }
            remaining -= h;
        }
        self.drive = 0.;
        if self.angle_rad.abs() < 0.001 && self.velocity.abs() < 0.01 {
            *self = Self::default();
            return false;
        }
        true
    }
}

#[test]
fn tab157_jerk_lags_then_rings_and_settles() {
    let mut p=Pendant::default();
    for _ in 0..15 {
        p.apply_velocity(3000.);
        p.integrate(0.01);
        assert!(p.angle_rad.abs() <= MAX_ANGLE);
    }
    assert!(swing(p.angle_rad)>0.);
    let mut reversed=false;
    for _ in 0..100 {
        p.integrate(0.01);
        reversed |= swing(p.angle_rad)<0.;
    }
    assert!(reversed);
    assert_eq!(p.angle_rad,0.);
}

#[derive(Clone, Copy, Debug)]
pub struct Capsule {
    pub pin: (f32, f32),
    pub card: RectF,
    pub angle: f32,
}

pub fn swing(angle: f32) -> f32 {
    -angle.clamp(-MAX_ANGLE, MAX_ANGLE)
}

impl Capsule {
    pub fn layout(pin: (f32, f32), area: RectF, label: &str, angle: f32) -> Self {
        let width = (label.chars().map(|c| if c.is_ascii() { 7. } else { 12. }).sum::<f32>() + 20.).clamp(80., 276.);
        let margin = HEIGHT * MAX_ANGLE.sin() + 7.;
        let left = (pin.0 - width * 0.5).clamp(area.x + margin, (area.right() - margin - width).max(area.x + margin));
        let max_swing = width * 0.5 * MAX_ANGLE.sin();
        let down = area.bottom() - pin.1;
        let above = down < HEIGHT + 20. + max_swing * 2. + 2. && down < pin.1 - area.y;
        let gap = 20. + width * 0.5 * angle.sin().abs();
        let top = if above { pin.1 - HEIGHT - gap } else { pin.1 + gap };
        Self { pin, card: RectF::new(left, top, width, HEIGHT), angle }
    }

    // 窗口边界向外取整，圆心反算到原始物理像素。
    pub fn overlay(cursor: (i32, i32), work: (i32, i32, i32, i32), dpi: u32, label: &str, angle: f32)
        -> ((i32, i32), (f32, f32), Self)
    {
        let scale = dpi.max(96) as f32 / 96.;
        let area = RectF::new(
            (work.0 - cursor.0) as f32 / scale,
            (work.1 - cursor.1) as f32 / scale,
            (work.2 - work.0) as f32 / scale,
            (work.3 - work.1) as f32 / scale,
        );
        let mut layout = Self::layout((0., 0.), area, label, angle);
        let r = layout.card;
        let pad_x = HEIGHT * angle.sin().abs() + 7.;
        let pad_y = r.w * 0.5 * angle.sin().abs() + 7.;
        let dx = ((r.x - pad_x).min(-5.) * scale).floor() as i32;
        let dy = ((r.y - pad_y).min(-5.) * scale).floor() as i32;
        layout.pin = (-dx as f32 / scale, -dy as f32 / scale);
        layout.card.x += layout.pin.0;
        layout.card.y += layout.pin.1;
        let size = (r.w + 2. * (HEIGHT * MAX_ANGLE.sin() + 8.), HEIGHT + 34. + r.w * MAX_ANGLE.sin());
        ((cursor.0 + dx, cursor.1 + dy), size, layout)
    }

    #[cfg(windows)]
    pub fn draw(&self, rt: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        font: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, label: &str, copy: bool) {
        self.draw_phase(rt, font, label, copy, 0., false);
    }

    #[cfg(windows)]
    pub fn draw_phase(&self, rt: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        font: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, label: &str, copy: bool,
        exit: f32, retract: bool) {
        use windows::Win32::Graphics::{
            Direct2D::{Common::{D2D1_COLOR_F, D2D_RECT_F}, D2D1_ELLIPSE, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ROUNDED_RECT, D2D1_DRAW_TEXT_OPTIONS_CLIP},
            DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        };
        let fade = 1. - exit.clamp(0., 1.);
        let scale = 0.86 + 0.14 * fade;
        let color = |v: f32, a: f32| D2D1_COLOR_F { r:v, g:v, b:v, a:a*fade };
        let (x, y) = self.pin;
        let mut r = self.card;
        if retract {
            r.x += (x - r.x - r.w * 0.5) * exit;
            r.y += (y - r.y - if r.y < y {r.h} else {0.}) * exit;
        }
        unsafe {
            let Ok(brush) = rt.CreateSolidColorBrush(&color(1.,0.25), None) else { return; };
            let aa = rt.GetAntialiasMode();
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let (px, py) = (r.x + r.w * 0.5, r.y);
            let mut pin = D2D1_ELLIPSE::default().point;
            pin.X=x; pin.Y=y;
            let mut hole = pin;
            hole.X=px; hole.Y=py;
            rt.DrawLine(pin, hole, &brush, 1., None);
            let mut saved = Default::default();
            rt.GetTransform(&mut saved);
            if self.angle.abs() > 0.001 || scale < 1. {
                let (s,c)=self.angle.sin_cos();
                let (s,c)=(s*scale,c*scale);
                let (tx, ty) = (px - c * px + s * py, py - s * px - c * py);
                let mut rot = saved;
                rot.M11 = c * saved.M11 + s * saved.M21;
                rot.M12 = c * saved.M12 + s * saved.M22;
                rot.M21 = c * saved.M21 - s * saved.M11;
                rot.M22 = c * saved.M22 - s * saved.M12;
                rot.M31 += tx * saved.M11 + ty * saved.M21;
                rot.M32 += tx * saved.M12 + ty * saved.M22;
                rt.SetTransform(&rot);
            }
            let rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: r.x + 1., top: r.y + 1., right: r.right() - 1., bottom: r.bottom() - 1. },
                radiusX: 6., radiusY: 6.,
            };
            for d in [5.,3.,1.] {
                let mut shadow=rect;
                shadow.rect.left -= d;
                shadow.rect.right += d;
                shadow.rect.top -= d-1.;
                shadow.rect.bottom += d+1.;
                shadow.radiusX += d;
                shadow.radiusY += d;
                brush.SetColor(&color(0.,0.08));
                rt.FillRoundedRectangle(&shadow,&brush);
            }
            brush.SetColor(&color(0.125,0.94));
            rt.FillRoundedRectangle(&rect, &brush);
            brush.SetColor(&color(1.,0.10));
            rt.DrawRoundedRectangle(&rect, &brush, 1., None);
            brush.SetColor(&if copy { D2D1_COLOR_F {r:0.4,g:0.84,b:0.6,a:fade} } else { color(1.,0.62) });
            rt.FillEllipse(&D2D1_ELLIPSE{point:hole,radiusX:1.55,radiusY:1.55},&brush);
            brush.SetColor(&color(0.96,1.));
            let mut text=String::new();
            let mut width=0.;
            for ch in label.chars() {
                width += if ch.is_ascii() {7.} else {12.};
                if width > r.w-17. { text.pop(); text.push('…'); break; }
                text.push(ch);
            }
            rt.DrawText(&text.encode_utf16().collect::<Vec<_>>(), font,
                &D2D_RECT_F { left: r.x + 6., top: r.y, right: r.right() - 6., bottom: r.bottom() },
                &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            rt.SetAntialiasMode(aa);
            rt.SetTransform(&saved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swinging_card_never_touches_hotspot_or_clips_at_display_corners() {
        for point in [(-1920, -120), (-1, -120), (-1920, 919), (-1, 919), (-1061, 44)] {
            for dpi in [96, 120, 144, 168, 192, 216] {
                for angle in [-MAX_ANGLE, 0., MAX_ANGLE] {
                    let long = "测".repeat(50);
                    let ((ox, oy), (w, h), view) = Capsule::overlay(point, (-1920, -120, 0, 920), dpi, &long, angle);
                    let scale = dpi as f32 / 96.;
                    assert!((ox as f32 + view.pin.0 * scale - point.0 as f32).abs() < 0.001);
                    assert!((oy as f32 + view.pin.1 * scale - point.1 as f32).abs() < 0.001);
                    let r = view.card;
                    let (sin, cos) = angle.sin_cos();
                    for dx in [-r.w * 0.5, r.w * 0.5] {
                        for dy in [0., r.h] {
                            let x = r.x + 0.5 * r.w + cos * dx - sin * dy;
                            let y = r.y + sin * dx + cos * dy;
                            assert!(x > 0. && x < w && y > 0. && y < h);
                            assert!((-1920.0..0.0).contains(&(ox as f32 + x * scale)));
                            assert!((-120.0..920.0).contains(&(oy as f32 + y * scale)));
                            if point.1 == 919 { assert!(y < view.pin.1 - 19.); }
                            else { assert!(y > view.pin.1 + 19.); }
                        }
                    }
                }
            }
        }
    }
}
