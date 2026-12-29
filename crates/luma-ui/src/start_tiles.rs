use crate::{RectF, Rgba};

pub const GAP: f32 = 4.;

pub fn layout(wide: impl Iterator<Item = bool>, x: f32, y: f32, width: f32) -> Vec<RectF> {
    const COLS: usize = 4;
    let pitch = (width + GAP) / COLS as f32;
    let (mut row, mut col) = (0, 0);
    wide.map(|double| {
        let span = if double { 2 } else { 1 };
        if col + span > COLS {
            row += 1;
            col = 0;
        }
        let rect = RectF::new(
            x + pitch * col as f32,
            y + pitch * row as f32,
            pitch * span as f32 - GAP,
            pitch - GAP,
        );
        col += span;
        rect
    })
    .collect()
}

// 压低浅色强调色的亮度，保持白色磁贴文字清晰。
fn surface(accent: Rgba, hover: f32, press: f32) -> Rgba {
    let level = 0.2126 * accent.r + 0.7152 * accent.g + 0.0722 * accent.b;
    let gain = (0.37 / level.max(0.01)).min(1.) * (1. + 0.06 * hover - 0.10 * press);
    Rgba::new(
        (accent.r * gain).min(1.),
        (accent.g * gain).min(1.),
        (accent.b * gain).min(1.),
        1.,
    )
}

#[cfg(windows)]
impl crate::LumaCanvas {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_start_tile(
        &self,
        rect: RectF,
        title: &str,
        palette: &crate::LumaPalette,
        hover: f32,
        press: f32,
        alpha: f32,
        icon: impl FnOnce(RectF) -> bool,
    ) {
        let white = Rgba::new(1., 1., 1., alpha);
        self.push_clip(rect);
        self.fill_rect(rect, surface(palette.accent, hover, press).mul_alpha(alpha));
        self.draw_proximity_reveal(rect, 0., palette, alpha, false);
        if hover > 0.001 {
            self.stroke_rounded(rect, 0., 3., white.mul_alpha(0.55 * hover));
        }
        let side = (rect.h * 0.38).min(44.);
        let dst = RectF::new(
            (rect.x + (rect.w - side) / 2.).round(),
            (rect.y + (rect.h - side) / 2. - 5.).round(),
            side.round(),
            side.round(),
        );
        if !icon(dst) {
            use crate::icons::LumaIcon;
            let glyph = match title {
                "控制中心" => LumaIcon::ControlCenter,
                "Luma 设置" => LumaIcon::Settings,
                "Windows 设置" => LumaIcon::Monitor,
                _ => LumaIcon::ViewGrid,
            };
            self.draw_flat_symbol(dst, glyph, white);
        }
        self.draw_text_vcenter(
            title,
            RectF::new(
                rect.x + 8.,
                rect.y + rect.h - 25.,
                (rect.w - 16.).max(0.),
                20.,
            ),
            crate::TextStyle::Caption,
            white,
        );
        self.pop_clip();
    }

    pub fn draw_tile_scroll(&self, view: RectF, offset: f32, max: f32, p: &crate::LumaPalette) {
        if max <= 0. || view.h <= 0. {
            return;
        }
        let h = (view.h * view.h / (view.h + max)).max(18.).min(view.h);
        let y = view.y + (view.h - h) * (offset / max).clamp(0., 1.);
        self.fill_rounded(
            RectF::new(view.right() - 3., y, 3., h),
            1.5,
            p.text_secondary.with_alpha(0.78),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squares_and_double_width_tiles_wrap_without_dangling_hits() {
        let tiles = layout([false, true, true, false, false].into_iter(), 10., 0., 460.);
        assert_eq!(tiles[0].w, tiles[0].h);
        assert_eq!(tiles[1].w, tiles[0].w * 2. + GAP);
        assert_eq!(tiles[2].x, 10.);
        assert_eq!(tiles[2].y, tiles[0].h + GAP);
        assert_eq!(tiles[4].right(), 470.);
        assert_eq!(tiles[1].x, tiles[0].right() + GAP);
    }

    #[test]
    fn tiles_use_an_opaque_accent_and_darken_on_press() {
        let blue = Rgba::new(0.35, 0.70, 1., 0.3);
        let base = surface(blue, 0., 0.);
        assert_eq!(base.a, 1.);
        assert!(base.b > base.r);
        assert!(base.b > surface(blue, 1., 1.).b);
        let amber = surface(Rgba::from_u8(248, 175, 35, 255), 0., 0.);
        assert!(amber.r > amber.g && amber.g > amber.b);
        assert_eq!(amber.a, 1.);
    }
}
