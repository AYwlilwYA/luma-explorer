use crate::{RectF, Rgba};

/// 表示一个占用终端字符网格的块元素。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalBlock(char);

impl TerminalBlock {
    /// 识别单个块字符及其可选的文本或图形显示选择符。
    #[inline]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let ch = chars.next()?;
        (matches!(ch, '\u{2580}'..='\u{259f}')
            && matches!(chars.as_str(), "" | "\u{fe0e}" | "\u{fe0f}"))
        .then_some(Self(ch))
    }

    /// 按前景色和背景色生成至多两个互不重叠的实心矩形。
    pub fn paint(
        self,
        cell: RectF,
        scale: f32,
        fg: Rgba,
        bg: Rgba,
        mut fill: impl FnMut(RectF, Rgba),
    ) {
        if !scale.is_finite() || scale <= 0. || cell.w <= 0. || cell.h <= 0. {
            return;
        }
        let px = |v: f32| (v * scale).round();
        let (left, top) = (px(cell.x), px(cell.y));
        let (right, bottom) = (px(cell.right()), px(cell.bottom()));
        let (width, height) = (right - left, bottom - top);
        if !(width >= 1. && height >= 1. && width.is_finite() && height.is_finite()) {
            return;
        }

        // 从同一条物理边界量取八分之一网格的各个分割点。
        let boundary = |size: f32, eighths: u32| match eighths {
            0 => 0.,
            8 => size,
            _ => {
                let split = (size * eighths as f32 * 0.125).round();
                if size >= 2. {
                    split.clamp(1., size - 1.)
                } else {
                    split
                }
            }
        };
        let color = match self.0 {
            '░' => bg.lerp(fg, 0.25),
            '▒' => bg.lerp(fg, 0.5),
            '▓' => bg.lerp(fg, 0.75),
            _ => fg,
        };
        let mut piece = |x0, y0, x1, y1| {
            let l = left + boundary(width, x0);
            let t = top + boundary(height, y0);
            let r = left + boundary(width, x1);
            let b = top + boundary(height, y1);
            if l < r && t < b {
                fill(
                    RectF::new(l / scale, t / scale, (r - l) / scale, (b - t) / scale),
                    color,
                );
            }
        };
        match self.0 {
            '▀' => piece(0, 0, 8, 4),
            '▁'..='▇' => piece(0, '█' as u32 - self.0 as u32, 8, 8),
            '█' | '░' | '▒' | '▓' => piece(0, 0, 8, 8),
            '▉'..='▏' => piece(0, 0, '▐' as u32 - self.0 as u32, 8),
            '▐' => piece(4, 0, 8, 8),
            '▔' => piece(0, 0, 8, 1),
            '▕' => piece(7, 0, 8, 8),
            '▖' => piece(0, 4, 4, 8),
            '▗' => piece(4, 4, 8, 8),
            '▘' => piece(0, 0, 4, 4),
            '▙' => {
                piece(0, 0, 4, 4);
                piece(0, 4, 8, 8);
            }
            '▚' => {
                piece(0, 0, 4, 4);
                piece(4, 4, 8, 8);
            }
            '▛' => {
                piece(0, 0, 8, 4);
                piece(0, 4, 4, 8);
            }
            '▜' => {
                piece(0, 0, 8, 4);
                piece(4, 4, 8, 8);
            }
            '▝' => piece(4, 0, 8, 4),
            '▞' => {
                piece(4, 0, 8, 4);
                piece(0, 4, 4, 8);
            }
            '▟' => {
                piece(4, 0, 8, 4);
                piece(0, 4, 8, 8);
            }
            _ => unreachable!(),
        }
    }
}

// 将星形状态符映射到辐条数量和端点样式。
pub fn spinner_glyph(text: &str) -> Option<(usize, bool)> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    if !matches!(chars.as_str(), "" | "\u{fe0e}" | "\u{fe0f}") {
        return None;
    }
    match ch {
        '✢' => Some((4, true)),
        '✳' => Some((8, false)),
        '✶' => Some((6, false)),
        '✻' => Some((6, true)),
        '✽' => Some((8, true)),
        _ => None,
    }
}

fn spinner_geometry(cell: RectF, scale: f32, spokes: usize, rounded: bool, mut paint: impl FnMut(f32, f32, f32, f32)) {
    if !scale.is_finite() || scale <= 0. || !(cell.w > 0. && cell.h > 0.) {
        return;
    }
    let size = cell.w.min(cell.h);
    let pen = (size * 0.12).max(1. / scale).min(size * 0.5);
    let radius = if rounded { pen * 1.15 } else { pen * 0.5 }.min(size * 0.5);
    let reach = size * 0.5 - radius;
    for i in 0..spokes {
        let (sin, cos) = (i as f32 * std::f32::consts::TAU / spokes as f32).sin_cos();
        let x = cell.x + cell.w * 0.5 + sin * reach;
        let y = cell.y + cell.h * 0.5 - cos * reach;
        paint(x, y, pen, radius);
    }
}

#[test]
fn spinner_is_round_and_centered_at_fractional_dpi() {
    for scale in [1., 1.25, 1.5, 2.] {
        for ch in ['✢','✳','✶','✻','✽'] {
            for suffix in ["", "\u{fe0e}", "\u{fe0f}"] {
                let (count, rounded) = spinner_glyph(&format!("{ch}{suffix}")).unwrap();
                for (w, h) in [(9., 19.), (10.5, 24.), (20., 18.), (16., 16.)] {
                    let cell = RectF::new(3.25, 7.5, w, h);
                    let mut points = 0;
                    spinner_geometry(cell, scale, count, rounded, |x, y, _, r| {
                        let dx = x - (cell.x + w * 0.5);
                        let dy = y - (cell.y + h * 0.5);
                        assert!((dx.hypot(dy) + r - w.min(h) * 0.5).abs() < 0.001);
                        assert!(dx.abs() + r <= w * 0.5 + 0.001);
                        assert!(dy.abs() + r <= h * 0.5 + 0.001);
                        points += 1;
                    });
                    assert_eq!(points, count);
                }
            }
        }
    }
    assert_eq!(spinner_glyph("✢a"), None);
    assert_eq!(spinner_glyph("中"), None);
}

#[cfg(windows)]
impl crate::LumaCanvas {
    pub fn draw_terminal_spinner(&self, text: &str, cell: RectF, scale: f32, fg: Rgba) -> bool {
        use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
        let Some((count, rounded)) = spinner_glyph(text) else { return false };
        let old = unsafe { self.target.GetAntialiasMode() };
        unsafe { self.target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        self.push_clip(cell);
        let (cx, cy) = (cell.x + cell.w * 0.5, cell.y + cell.h * 0.5);
        spinner_geometry(cell, scale, count, rounded, |x,y,pen,r| {
            self.draw_line(cx, cy, x, y, pen, fg);
            self.fill_rounded(RectF::new(x-r, y-r, r*2., r*2.), r, fg);
        });
        self.pop_clip();
        unsafe { self.target.SetAntialiasMode(old) };
        true
    }

    /// 绘制块元素，未识别的字符交给调用方处理。
    #[inline]
    pub fn draw_terminal_block(
        &self,
        text: &str,
        cell: RectF,
        scale: f32,
        fg: Rgba,
        bg: Rgba,
    ) -> bool {
        let Some(block) = TerminalBlock::from_text(text) else {
            return false;
        };
        block.paint(cell, scale, fg, bg, |r, color| self.fill_rect(r, color));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WHITE: Rgba = Rgba::new(1., 1., 1., 1.);
    const BLACK: Rgba = Rgba::new(0., 0., 0., 1.);

    // 用物理像素覆盖次数校验拼接处是否漏画或重复。
    fn coverage(text: &str, cell: RectF, scale: f32) -> Vec<u8> {
        let px = |v: f32| (v * scale).round() as i32;
        let (left, top) = (px(cell.x), px(cell.y));
        let (width, height) = (px(cell.right()) - left, px(cell.bottom()) - top);
        let mut pixels = vec![0; (width * height) as usize];
        for ch in text.chars() {
            let block = TerminalBlock::from_text(&ch.to_string()).unwrap();
            let mut fills = 0;
            block.paint(cell, scale, WHITE, BLACK, |r, _| {
                fills += 1;
                for v in [r.x, r.right(), r.y, r.bottom()] {
                    assert!((v * scale - px(v) as f32).abs() < 0.002);
                }
                let (x0, x1) = (px(r.x) - left, px(r.right()) - left);
                let (y0, y1) = (px(r.y) - top, px(r.bottom()) - top);
                assert!(0 <= x0 && x0 < x1 && x1 <= width);
                assert!(0 <= y0 && y0 < y1 && y1 <= height);
                for y in y0..y1 {
                    for x in x0..x1 {
                        pixels[(y * width + x) as usize] += 1;
                    }
                }
            });
            assert!((1..=2).contains(&fills));
        }
        pixels
    }

    #[test]
    fn every_block_matches_its_eight_by_eight_mask() {
        let cell = RectF::new(0., 0., 8., 8.);
        for code in 0x2580..=0x259f {
            let ch = char::from_u32(code).unwrap();
            let mask = coverage(&ch.to_string(), cell, 1.);
            for (y, row) in mask.chunks_exact(8).enumerate() {
                assert!(row.iter().all(|v| *v <= 1));
                let bits = row.iter().fold(0u8, |acc, &p| (acc << 1) | p);
                let expected = match code {
                    0x2580 => {
                        if y < 4 {
                            255
                        } else {
                            0
                        }
                    }
                    0x2581..=0x2588 => {
                        if y >= 0x2588 - code as usize {
                            255
                        } else {
                            0
                        }
                    }
                    0x2589..=0x258f => {
                        [254, 252, 248, 240, 224, 192, 128][(code - 0x2589) as usize]
                    }
                    0x2590 => 15,
                    0x2591..=0x2593 => 255,
                    0x2594 => {
                        if y == 0 {
                            255
                        } else {
                            0
                        }
                    }
                    0x2595 => 1,
                    _ => [
                        [0x00, 0xf0],
                        [0x00, 0x0f],
                        [0xf0, 0x00],
                        [0xf0, 0xff],
                        [0xf0, 0x0f],
                        [0xff, 0xf0],
                        [0xff, 0x0f],
                        [0x0f, 0x00],
                        [0x0f, 0xf0],
                        [0x0f, 0xff],
                    ][(code - 0x2596) as usize][y / 4],
                };
                assert_eq!(bits, expected, "{ch} U+{code:04X} row {y}");
            }
        }
    }

    #[test]
    fn complementary_shapes_cover_each_physical_pixel_once() {
        for scale in [1., 1.125, 1.25, 1.3333334, 1.5, 1.75, 2., 2.25, 2.5] {
            for (w, h) in [(6., 14.), (8.8, 22.4), (9., 21.), (18.7, 47.6)] {
                let cell = RectF::new(305.45, 93.72, w, h);
                for pair in ["▀▄", "▌▐", "▔▇", "▕▉", "▖▜", "▗▛", "▘▟", "▙▝", "▚▞", "▘▝▖▗"]
                {
                    assert!(
                        coverage(pair, cell, scale).iter().all(|&p| p == 1),
                        "{pair} at {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn shade_uses_the_resolved_background_and_foreground() {
        for (ch, w) in [('░', 0.25), ('▒', 0.5), ('▓', 0.75)] {
            let block = TerminalBlock::from_text(&ch.to_string()).unwrap();
            let cell = RectF::new(0., 0., 9., 22.);
            for (fg, bg, value) in [(WHITE, BLACK, w), (BLACK, WHITE, 1. - w)] {
                let mut result = vec![];
                block.paint(cell, 1., fg, bg, |r, ink| result.push((r, ink)));
                assert_eq!(result, [(cell, Rgba::new(value, value, value, 1.))]);
            }
        }
    }

    #[test]
    fn block_recognition_preserves_unrelated_graphemes() {
        for code in 0x2580..=0x259f {
            let ch = char::from_u32(code).unwrap();
            for suffix in ["", "\u{fe0e}", "\u{fe0f}"] {
                assert_eq!(
                    TerminalBlock::from_text(&format!("{ch}{suffix}")),
                    Some(TerminalBlock(ch))
                );
            }
        }
        for text in [
            "",
            "─",
            "┼",
            "⚠",
            "字",
            "▚x",
            "▚\u{301}",
            "▚\u{fe0f}x",
            "■",
            "▀▄",
        ] {
            assert_eq!(TerminalBlock::from_text(text), None);
        }
    }
}
