use crate::Rgba;

#[derive(Clone, Copy)]
pub struct ColorScheme {
    pub name: &'static str,
    pub ansi: [Rgba; 16],
    pub back: Rgba,
    pub ink: Rgba,
    pub cursor: Rgba,
}

#[cfg(any(windows, test))]
struct SampleKey {
    family: String,
    font: u16,
    lines: Vec<String>,
}

#[cfg(any(windows, test))]
impl SampleKey {
    fn matches(&self, family: &str, font: u16, lines: &[&str]) -> bool {
        self.family == family && self.font == font && self.lines == lines
    }
}

#[derive(Default)]
pub struct SchemePreview {
    #[cfg(windows)]
    cache: std::cell::RefCell<Option<paint::Sample>>,
}

#[cfg(windows)]
pub use paint::draw_scheme_card;

#[cfg(any(windows, test))]
mod layout {
    use crate::{RectF, Rgba};

    pub(super) struct Card {
        pub name: RectF,
        pub check: RectF,
        pub band: RectF,
    }

    impl Card {
        pub fn new(r: RectF) -> Self {
            let compact = r.h < 57.;
            let pad = if compact { 7. } else { 9. };
            let h = if compact { 17. } else { 24. };
            let band = RectF::new(r.x + pad, r.bottom() - pad - h, r.w - 2. * pad, h);
            let cy = (r.y + band.y) * 0.5;
            let x = r.x + pad + 1.;
            let check = RectF::new(r.right() - pad - 16., cy - 8., 16., 16.);
            let name = RectF::new(x, cy - 9., check.x - x - 4., 19.);
            Self { name, check, band }
        }
    }

    pub(super) struct Preview {
        pub text: RectF,
        pub colors: Option<RectF>,
        pub rows: usize,
        pub pitch: f32,
    }

    impl Preview {
        pub fn new(r: RectF, em: f32, widths: &[f32]) -> Self {
            let compact = r.h < 82.;
            let body = if compact {
                r.inset(12., 3.)
            } else {
                r.inset(18., 9.)
            };
            let limit = if compact {
                1
            } else if body.h >= em * 3.95 {
                3
            } else {
                2
            };
            let rows = widths.len().min(limit);
            let pitch = (em * 1.4).max(31.).min(body.h / rows.max(1) as f32);
            let needed = widths[..rows].iter().copied().fold(0f32, f32::max) + 8.;
            let span = (body.w * 0.4).min(354.).min(body.w - needed - 36.);
            let colors = if span >= if compact { 130. } else { 207. } {
                let height = if compact {
                    28.
                } else {
                    (body.h - 16.).clamp(48., 68.)
                };
                Some(RectF::new(
                    body.right() - span,
                    body.y + (body.h - height) / 2.,
                    span,
                    height,
                ))
            } else {
                None
            };
            let w = colors.map_or(body.w, |area| area.x - body.x - 36.);
            let h = pitch * rows as f32;
            let text = RectF::new(body.x, body.y + (body.h - h) * 0.5, w, h);
            Self {
                text,
                colors,
                rows,
                pitch,
            }
        }
    }

    pub(super) fn swatch(area: RectF, i: usize, gap: f32) -> RectF {
        let w = (area.w - 7. * gap) / 8.;
        let h = (area.h - gap) / 2.;
        RectF::new(
            area.x + (i % 8) as f32 * (w + gap),
            area.y + (i / 8) as f32 * (h + gap),
            w,
            h,
        )
    }

    fn luminance(color: Rgba) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    pub(super) fn contrast(fg: Rgba, bg: Rgba) -> f32 {
        let (a, b) = (luminance(fg), luminance(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    // 保留色块原色，仅为低对比度的预览文字补足明暗差异。
    pub(super) fn legible(fg: Rgba, bg: Rgba) -> Rgba {
        if contrast(fg, bg) >= 4.5 {
            return fg;
        }
        let target = if luminance(bg) > 0.179 { 0. } else { 1. };
        let edge = Rgba::new(target, target, target, 1.);
        for n in 1..10 {
            let color = fg.lerp(edge, n as f32 * 0.1);
            if contrast(color, bg) >= 4.5 {
                return color;
            }
        }
        edge
    }

    // 按示例行中的提示符、命令和增减标记分配 ANSI 颜色。
    pub(super) fn tone(row: usize, index: usize, word: &str) -> Option<usize> {
        match (row, index) {
            (0 | 2, 0) => Some(6),
            (0, 2) => Some(3),
            (1, 0) => Some(2),
            (1, _) if word.starts_with('+') => Some(2),
            (1, _) if word.starts_with('-') => Some(1),
            _ => None,
        }
    }
}

#[cfg(windows)]
mod paint {
    use super::{ColorScheme, SampleKey, SchemePreview, layout::*};
    use crate::{LumaCanvas, LumaPalette, RectF, TextStyle};
    use windows::Win32::Graphics::{
        Direct2D::{D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE},
        DirectWrite::*,
    };

    struct Run {
        layout: IDWriteTextLayout,
        x: f32,
        tone: Option<usize>,
    }
    pub(super) struct Sample {
        key: SampleKey,
        runs: [Vec<Run>; 3],
        widths: [f32; 3],
        height: f32,
    }

    impl Sample {
        fn build(c: &LumaCanvas, family: &str, font: u16, lines: &[&str]) -> Option<Self> {
            let em = f32::from(font);
            let format = unsafe {
                let f = crate::terminal_fonts::format(
                    &c.dwrite,
                    family,
                    em,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
                .ok()?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                    .ok()?;
                f
            };
            let mut sample = Self {
                key: SampleKey {
                    family: family.to_owned(),
                    font,
                    lines: lines.iter().map(|s| s.to_string()).collect(),
                },
                runs: Default::default(),
                widths: [0.; 3],
                height: em * 1.55,
            };
            for (i, line) in lines.iter().enumerate() {
                let mut x = 0.;
                for token in line.split_inclusive(' ') {
                    if token == " " {
                        x += em * 0.55;
                        continue;
                    }
                    let wide: Vec<u16> = token.encode_utf16().collect();
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    let layout = unsafe {
                        let l = c
                            .dwrite
                            .CreateTextLayout(&wide, &format, 8192., sample.height)
                            .ok()?;
                        l.GetMetrics(&mut metrics).ok()?;
                        l
                    };
                    let tone = tone(i, sample.runs[i].len(), token);
                    sample.runs[i].push(Run { layout, x, tone });
                    x += metrics.widthIncludingTrailingWhitespace;
                }
                sample.widths[i] = x;
            }
            Some(sample)
        }
    }

    fn colors(c: &LumaCanvas, r: RectF, s: &ColorScheme, gap: f32, radius: f32) {
        for (i, &ink) in s.ansi.iter().enumerate() {
            let tile = swatch(r, i, gap);
            c.fill_rounded(tile, radius, ink);
            if (ink.r - s.back.r).abs() + (ink.g - s.back.g).abs() + (ink.b - s.back.b).abs() < 0.34
            {
                c.stroke_rounded(tile.inset(0.5, 0.5), radius, 1., s.ink.with_alpha(0.32));
            }
        }
    }

    impl SchemePreview {
        #[allow(clippy::too_many_arguments)]
        pub fn draw(
            &self,
            c: &LumaCanvas,
            p: &LumaPalette,
            r: RectF,
            scheme: &ColorScheme,
            font: u16,
            bright: bool,
            blink: bool,
            lines: &[&str],
        ) {
            self.draw_for_family(c, p, r, scheme, "", font, bright, blink, lines);
        }

        #[allow(clippy::too_many_arguments)]
        pub fn draw_for_family(
            &self,
            c: &LumaCanvas,
            p: &LumaPalette,
            r: RectF,
            scheme: &ColorScheme,
            family: &str,
            font: u16,
            bright: bool,
            blink: bool,
            lines: &[&str],
        ) {
            if r.w < 48. || r.h < 32. {
                return;
            }
            c.fill_rounded(r, 11., scheme.back);
            c.stroke_rounded(r.inset(0.5, 0.5), 10.5, 1., p.card_border);
            let font = font.clamp(10, 34);
            let lines = &lines[..lines.len().min(3)];
            let mut cache = self.cache.borrow_mut();
            if cache
                .as_ref()
                .is_none_or(|x| !x.key.matches(family, font, lines))
            {
                *cache = Sample::build(c, family, font, lines);
            }
            let Some(sample) = cache.as_ref() else {
                c.draw_text(
                    lines.first().copied().unwrap_or_default(),
                    r.inset(12., 8.),
                    TextStyle::Body,
                    scheme.ink,
                );
                return;
            };
            let em = f32::from(font);
            let g = Preview::new(r, em, &sample.widths[..lines.len()]);
            let ink = legible(scheme.ink, scheme.back);
            c.push_clip(g.text);
            for row in 0..g.rows {
                let cy = g.text.y + (row as f32 + 0.5) * g.pitch;
                let mut origin = D2D1_ELLIPSE::default().point;
                origin.Y = cy - sample.height * 0.5;
                for run in &sample.runs[row] {
                    origin.X = g.text.x + run.x;
                    let color = run.tone.map_or(ink, |n| {
                        legible(scheme.ansi[n + usize::from(bright) * 8], scheme.back)
                    });
                    unsafe {
                        c.brush.SetColor(&color.to_d2d());
                        c.target.DrawTextLayout(
                            origin,
                            &run.layout,
                            &c.brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                    }
                }
                if row + 1 == g.rows && blink {
                    let x = (g.text.x + sample.widths[row] + 2.).round();
                    c.fill_rect(
                        RectF::new(x, (cy - em * 0.5).round(), 2., em),
                        legible(scheme.cursor, scheme.back),
                    );
                }
            }
            c.pop_clip();
            if let Some(mut area) = g.colors {
                let labels = area.h > 40.;
                let bar = area.x - 18.;
                c.draw_line(bar, area.y, bar, area.bottom(), 1., ink.with_alpha(0.17));
                if labels {
                    for (i, name) in ["常规", "高亮"].iter().enumerate() {
                        let y = area.y + (i as f32 + 0.5) * (area.h + 5.) / 2. - 2.5;
                        c.draw_text(
                            name,
                            RectF::new(area.x, y - 8.5, 32., 18.),
                            TextStyle::Caption,
                            ink.with_alpha(0.87),
                        );
                    }
                    area.x += 38.;
                    area.w -= 38.;
                }
                colors(
                    c,
                    area,
                    scheme,
                    if labels { 5. } else { 3. },
                    if labels { 4. } else { 2. },
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_scheme_card(
        c: &LumaCanvas,
        p: &LumaPalette,
        r: RectF,
        s: &ColorScheme,
        selected: bool,
        hover: f32,
        pressed: bool,
        focus: bool,
    ) {
        if r.w < 72. || r.h < 44. {
            return;
        }
        let t = hover.clamp(0., 1.);
        let r = if pressed { r.inset(1., 1.) } else { r };
        let g = Card::new(r);
        c.draw_card_rounded(r, 9., p, t, 0., 1.);
        if selected {
            c.fill_rounded(r, 9., p.accent_soft);
            c.stroke_rounded(r.inset(0.75, 0.75), 8.5, 1.5, p.accent);
        }
        if focus {
            c.stroke_rounded(
                r.inset(2.75, 2.75),
                6.5,
                1.,
                p.text_primary.with_alpha(0.84),
            );
        }
        let title = if r.w < 193. && s.name.chars().count() > 16 {
            TextStyle::Caption
        } else {
            TextStyle::BodyBold
        };
        c.draw_text(s.name, g.name, title, p.text_primary);
        let b = g.check;
        if selected {
            c.fill_rounded(b, 8., p.accent);
            let fg = legible(p.text_on_accent, p.accent);
            c.draw_line(b.x + 3.8, b.y + 8., b.x + 7., b.y + 11., 1.7, fg);
            c.draw_line(b.x + 6.2, b.y + 11., b.x + 12.3, b.y + 5., 1.7, fg);
        } else if t > 0. {
            c.stroke_rounded(
                b.inset(1., 1.),
                7.,
                1.3,
                p.text_secondary.mul_alpha(t * 0.8),
            );
        }
        c.fill_rounded(g.band, 5., s.back);
        let compact = g.band.h < 20.;
        let pad = if compact { 2. } else { 3. };
        colors(
            c,
            g.band.inset(pad, pad),
            s,
            if compact { 1. } else { 2. },
            1.5,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{layout::*, *};
    use crate::RectF;

    fn fits(r: RectF, outer: RectF) {
        assert!(r.w > 0. && r.h > 0.);
        assert!(r.x >= outer.x - 0.01 && r.y >= outer.y - 0.01);
        assert!(r.right() <= outer.right() + 0.01 && r.bottom() <= outer.bottom() + 0.01);
    }

    #[test]
    fn terminal_font_cache_invalidates_on_family_size_or_sample_change() {
        let key = SampleKey {
            family: "JetBrains Mono".into(),
            font: 16,
            lines: vec!["✢".into()],
        };
        assert!(key.matches("JetBrains Mono", 16, &["✢"]));
        assert!(!key.matches("Other Mono", 16, &["✢"]));
        assert!(!key.matches("JetBrains Mono", 17, &["✢"]));
        assert!(!key.matches("JetBrains Mono", 16, &["0O"]));
    }

    #[test]
    fn compact_cards_reserve_the_label_and_check() {
        for w in [163., 165., 201., 285.] {
            for h in [48., 50., 56., 58., 64.] {
                let r = RectF::new(88.25, 65.5, w, h);
                let g = Card::new(r);
                for slot in [g.name, g.check, g.band] {
                    fits(slot, r);
                }
                assert!(g.name.w >= 123.);
                assert!(g.name.right() < g.check.x && g.name.bottom() < g.band.y);
                assert!(g.check.bottom() < g.band.y);
                let band = g.band.inset(3., 3.);
                for i in 0..16 {
                    let tile = swatch(band, i, 2.);
                    fits(tile, band);
                    if i < 8 {
                        assert!(tile.bottom() < swatch(band, i + 8, 2.).y);
                    }
                    if i % 8 != 7 {
                        assert!(tile.right() < swatch(band, i + 1, 2.).x);
                    }
                }
            }
        }
    }

    #[test]
    fn preview_keeps_command_clear_of_the_palette() {
        for w in [265., 420., 590., 865., 1100.] {
            for h in [54., 136.] {
                for em in [10., 16., 24., 34.] {
                    let area = RectF::new(24.5, 13., w, h);
                    let widths = [em * 12., em * 15., em * 8.];
                    let g = Preview::new(area, em, &widths);
                    fits(g.text, area);
                    assert_eq!(
                        g.rows,
                        if h == 54. {
                            1
                        } else if em > 29. {
                            2
                        } else {
                            3
                        }
                    );
                    assert!(g.pitch >= em);
                    if let Some(band) = g.colors {
                        fits(band, area);
                        assert!(g.text.right() < band.x);
                        assert!(g.text.w >= widths[..g.rows].iter().copied().fold(0f32, f32::max));
                    }
                }
            }
        }
    }

    #[test]
    fn preview_text_remains_readable_on_light_and_dark() {
        let white = Rgba::from_u8(255, 255, 255, 255);
        let black = Rgba::from_u8(12, 12, 12, 255);
        for back in [white, black, Rgba::from_u8(0, 43, 54, 255)] {
            for color in [
                white,
                black,
                Rgba::from_u8(249, 241, 165, 255),
                Rgba::from_u8(0, 188, 0, 255),
            ] {
                let result = legible(color, back);
                assert!(contrast(result, back) >= 4.5);
                if contrast(color, back) >= 4.5 {
                    assert_eq!(color, result);
                }
            }
        }
        assert_eq!(tone(0, 0, "PS"), Some(6));
        assert_eq!(tone(0, 2, "cargo"), Some(3));
        assert_eq!(tone(1, 1, "编译通过"), None);
        assert_eq!(tone(1, 2, "+18"), Some(2));
        assert_eq!(tone(1, 3, "-4"), Some(1));
    }
}
