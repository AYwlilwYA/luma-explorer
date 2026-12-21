//! 文件和标签拖动提示。
use crate::RectF;

const HEIGHT: f32 = 32.;
const MAX_ANGLE: f32 = 0.2443461;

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
        let width = (label.chars().count() as f32 * 10.5 + 34.).clamp(116., 290.);
        let margin = HEIGHT * MAX_ANGLE.sin() + 2.;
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
        let pad_x = HEIGHT * angle.sin().abs() + 2.;
        let pad_y = r.w * 0.5 * angle.sin().abs() + 2.;
        let dx = ((r.x - pad_x).min(-5.) * scale).floor() as i32;
        let dy = ((r.y - pad_y).min(-5.) * scale).floor() as i32;
        layout.pin = (-dx as f32 / scale, -dy as f32 / scale);
        layout.card.x += layout.pin.0;
        layout.card.y += layout.pin.1;
        let size = ((r.right() + pad_x).max(5.) + layout.pin.0, (r.bottom() + pad_y).max(5.) + layout.pin.1);
        ((cursor.0 + dx, cursor.1 + dy), size, layout)
    }

    #[cfg(windows)]
    pub fn draw(&self, rt: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        font: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, label: &str, copy: bool) {
        use windows::Win32::Graphics::{
            Direct2D::{Common::{D2D1_COLOR_F, D2D_RECT_F}, D2D1_ROUNDED_RECT, D2D1_DRAW_TEXT_OPTIONS_CLIP},
            DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        };
        let (bg, accent) = if copy {
            (D2D1_COLOR_F { r: 0.11, g: 0.24, b: 0.19, a: 0.94 }, D2D1_COLOR_F { r: 0.30, g: 0.82, b: 0.54, a: 0.96 })
        } else {
            (D2D1_COLOR_F { r: 0.13, g: 0.18, b: 0.26, a: 0.94 }, D2D1_COLOR_F { r: 0.38, g: 0.72, b: 0.99, a: 0.96 })
        };
        let (x, y) = self.pin;
        let r = self.card;
        unsafe {
            let Ok(brush) = rt.CreateSolidColorBrush(&accent, None) else { return; };
            // 先画热点，旋转仅作用于提示卡片。
            let dot = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x - 2.5, top: y - 2.5, right: x + 2.5, bottom: y + 2.5 },
                radiusX: 2.5, radiusY: 2.5,
            };
            rt.FillRoundedRectangle(&dot, &brush);
            let mut saved = Default::default();
            rt.GetTransform(&mut saved);
            if self.angle.abs() > 0.001 {
                let (px, py) = (r.x + r.w * 0.5, r.y);
                let (s, c) = self.angle.sin_cos();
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
                radiusX: 9., radiusY: 9.,
            };
            brush.SetColor(&bg);
            rt.FillRoundedRectangle(&rect, &brush);
            brush.SetColor(&accent);
            rt.DrawRoundedRectangle(&rect, &brush, 1.25, None);
            brush.SetColor(&D2D1_COLOR_F { r: 0.96, g: 0.97, b: 0.99, a: 1. });
            rt.DrawText(&label.encode_utf16().collect::<Vec<_>>(), font,
                &D2D_RECT_F { left: r.x + 10., top: r.y, right: r.right() - 10., bottom: r.bottom() },
                &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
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
