//! 开始菜单头像。取图像中央的正方形，不改变图像宽高比。
use super::RectF;

pub fn bounds(rail: RectF) -> RectF {
    let side = rail.w.min(rail.h);
    RectF::new(
        rail.x + (rail.w - side) * 0.5,
        rail.y + (rail.h - side) * 0.5,
        side,
        side,
    )
}
fn cover(square: RectF, width: f32, height: f32) -> Option<(f32, f32, f32)> {
    if width <= 0. || height <= 0. {
        return None;
    }
    let s = square.w / width.min(height);
    Some((
        s,
        square.x + (square.w - s * width) * 0.5,
        square.y + (square.h - s * height) * 0.5,
    ))
}

#[cfg(windows)]
impl super::StartPane {
    pub fn draw_avatar(
        &self,
        c: &crate::LumaCanvas,
        p: &crate::LumaPalette,
        r: RectF,
        bitmap: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
        a: f32,
    ) {
        use windows::Win32::Graphics::Direct2D::*;
        let hit = super::StartMenu2Hit::RailAction(0);
        let hover = self.deck.hover_amount(hit);
        let press = self.deck.press_amount(hit);
        let radius = r.w * 0.5;
        let cx = r.x + radius;
        let cy = r.y + radius;
        c.with_press(r, press, || {
            c.fill_rounded(
                r,
                radius,
                p.text_primary.mul_alpha((0.075 + hover * 0.07) * a),
            );
            let drawn = bitmap.is_some_and(|bmp| unsafe {
                let size = bmp.GetSize();
                let Some((scale, x, y)) = cover(r, size.width, size.height) else {
                    return false;
                };
                let mut props = D2D1_BRUSH_PROPERTIES {
                    opacity: a,
                    ..Default::default()
                };
                props.transform.M11 = scale;
                props.transform.M22 = scale;
                props.transform.M31 = x;
                props.transform.M32 = y;
                let Ok(brush) = c.target.CreateBitmapBrush(bmp, None, Some(&props)) else {
                    return false;
                };
                let mut mask = D2D1_ELLIPSE::default();
                mask.point.X = cx;
                mask.point.Y = cy;
                mask.radiusX = radius;
                mask.radiusY = radius;
                c.target.FillEllipse(&mask, &brush);
                true
            });
            if !drawn {
                let color = p.text_secondary.lerp(p.text_primary, hover).mul_alpha(a);
                c.stroke_rounded(RectF::new(cx - 4., cy - 9., 8., 8.), 4., 1.5, color);
                crate::icons::d2d::draw_arc(
                    c,
                    cx,
                    cy + 9.,
                    7.5,
                    std::f32::consts::PI,
                    std::f32::consts::TAU,
                    1.5,
                    color,
                );
            }
            c.stroke_rounded(
                r.inset(0.5, 0.5),
                radius - 0.5,
                1.,
                p.text_primary.mul_alpha((0.1 + 0.11 * hover) * a),
            );
            self.draw_ink(c, hit, r, p, a);
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avatar_circle_and_center_crop_are_concentric() {
        let r = bounds(RectF::new(6., 16., 40., 36.));
        assert_eq!(r, RectF::new(8., 16., 36., 36.));
        for (w, h) in [(64., 64.), (64., 128.), (128., 64.)] {
            let (scale, x, y) = cover(r, w, h).unwrap();
            assert_eq!(x + w * scale / 2., 26.);
            assert_eq!(y + h * scale / 2., 34.);
            assert_eq!(scale * w.min(h), r.w);
        }
        assert!(cover(r, 0., 32.).is_none());
    }
}
