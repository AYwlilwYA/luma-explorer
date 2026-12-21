use super::*;
use windows::Win32::Graphics::{
    Direct2D::{
        D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    },
    DirectWrite::*,
};

use crate::palette::{self, BACK, INK, MINT};

fn cell_colors(cell: &vt100::Cell, selected: bool) -> (Rgba, Rgba) {
    let style = palette::active();
    if selected {
        return (style.selection_ink, style.scheme.selection);
    }
    let mut fg = style.foreground(cell);
    let mut bg = style.scheme.color(cell.bgcolor(), style.scheme.back);
    if cell.inverse() {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.dim() {
        fg = fg.lerp(bg, 0.3);
    }
    (fg, bg)
}

fn is_selected(selection: Option<crate::terminal::Selection>, y: u16, x: u16, wide: bool) -> bool {
    selection.is_some_and(|(u, v)| (y, x + u16::from(wide)) >= u.min(v) && (y, x) <= u.max(v))
}

// 按同行同色合并背景，宽字符的后半格跟随首格。
fn backgrounds(
    s: &vt100::Screen,
    y: u16,
    selection: Option<crate::terminal::Selection>,
    mut paint: impl FnMut(u16, u16, Rgba),
) {
    let mut start = 0;
    let style = palette::active();
    let scheme = style.scheme;
    let mut previous = scheme.back;
    let mut x = 0;
    let cols = s.size().1;
    while x < cols {
        let Some(cell) = s.cell(y, x) else { break };
        let wide = cell.is_wide();
        let bg = if is_selected(selection, y, x, wide) {
            scheme.selection
        } else if cell.inverse() {
            style.foreground(cell)
        } else {
            scheme.color(cell.bgcolor(), scheme.back)
        };
        if bg != previous {
            if previous != scheme.back {
                paint(start, x, previous);
            }
            previous = bg;
            start = x;
        }
        x += 1 + u16::from(wide);
    }
    if previous != scheme.back {
        // 扩大窗口后，历史行可能比当前网格窄。
        paint(start, x.min(cols), previous);
    }
}

// 共享物理像素边界，避免分数缩放导致相邻矩形重叠或留缝。
fn aligned_rect(x0: f32, y0: f32, x1: f32, y1: f32, scale: f32) -> RectF {
    let px = |v: f32| (v * scale).round() / scale;
    RectF::new(px(x0), px(y0), px(x1) - px(x0), px(y1) - px(y0))
}

fn status_symbol(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    if !matches!(
        ch,
        '⚠' | '✓' | '✔' | '❯' | '⏺' | '●' | '○' | '✗' | '✘'
    ) {
        return None;
    }
    match (chars.next(), chars.next()) {
        (None | Some('\u{fe0f}' | '\u{fe0e}'), None) => Some(ch),
        _ => None,
    }
}

// 将常用状态符限制在当前字符宽度内。
fn draw_status(c: &LumaCanvas, ch: char, r: RectF, color: Rgba, scale: f32) {
    let old = unsafe { c.target.GetAntialiasMode() };
    unsafe { c.target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    let (cx, cy) = (r.x + r.w / 2., r.y + r.h / 2.);
    let w = r.w.min(r.h * 0.72);
    let pen = (w * 0.128).max(1. / scale);
    let x = (w - pen) / 2.;
    let y = (w * 0.58).min((r.h - pen) / 2.);
    let dot =
        |x: f32, y: f32, r: f32| c.fill_rounded(RectF::new(x - r, y - r, 2. * r, 2. * r), r, color);
    match ch {
        '⚠' => {
            c.draw_line(cx, cy - y, cx - x, cy + y, pen, color);
            c.draw_line(cx, cy - y, cx + x, cy + y, pen, color);
            c.draw_line(cx - x, cy + y, cx + x, cy + y, pen, color);
            dot(cx, cy - y, pen / 2.);
            c.draw_line(cx, cy - y * 0.28, cx, cy + y * 0.24, pen, color);
            dot(cx, cy + y * 0.58, pen * 0.56);
        }
        '✓' | '✔' => {
            c.draw_line(cx - x, cy, cx - x * 0.3, cy + x * 0.88, pen * 1.2, color);
            c.draw_line(
                cx - x * 0.3,
                cy + x * 0.88,
                cx + x,
                cy - x * 0.9,
                pen * 1.2,
                color,
            );
        }
        '❯' => {
            c.draw_line(cx - x * 0.58, cy - y, cx + x * 0.62, cy, pen * 1.9, color);
            c.draw_line(cx + x * 0.62, cy, cx - x * 0.58, cy + y, pen * 1.9, color);
        }
        '⏺' | '●' => dot(cx, cy, x),
        '○' => c.stroke_rounded(RectF::new(cx - x, cy - x, x * 2., x * 2.), x, pen, color),
        '✗' | '✘' => {
            c.draw_line(cx - x, cy - x, cx + x, cy + x, pen, color);
            c.draw_line(cx - x, cy + x, cx + x, cy - x, pen, color);
        }
        _ => unreachable!(),
    }
    unsafe { c.target.SetAntialiasMode(old) };
}

// 用网格边界绘制单线框和状态符号。
fn graphic(c: &LumaCanvas, text: &str, r: RectF, color: Rgba, scale: f32) -> bool {
    let (l, t, b, e) = (r.x, r.y, r.bottom(), r.right());
    let (cx, cy) = (l + r.w / 2., t + r.h / 2.);
    let fill = |x0, y0, x1, y1| c.fill_rect(aligned_rect(x0, y0, x1, y1, scale), color);
    if let Some(ch) = status_symbol(text) {
        draw_status(c, ch, r, color, scale);
        return true;
    }
    let paths = match text {
        "─" => 3,
        "│" => 12,
        "┌" => 10,
        "┐" => 9,
        "└" => 6,
        "┘" => 5,
        "├" => 14,
        "┤" => 13,
        "┬" => 11,
        "┴" => 7,
        "┼" => 15,
        _ => return false,
    };
    let width = scale.round().max(1.) / scale;
    let (x, y) = (cx - width / 2., cy - width / 2.);
    if paths & 3 != 0 {
        fill(
            if paths & 1 != 0 { l } else { x },
            y,
            if paths & 2 != 0 { e } else { x + width },
            y + width,
        );
    }
    if paths & 12 != 0 {
        fill(
            x,
            if paths & 4 != 0 { t } else { y },
            x + width,
            if paths & 8 != 0 { b } else { y + width },
        );
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Glyph {
    ch: char,
    bold: bool,
    italic: bool,
    wide: bool,
}

#[derive(Default)]
struct GlyphCache {
    layouts: HashMap<Glyph, IDWriteTextLayout>,
    scale: f32,
}

impl GlyphCache {
    // 仅缓存单个字符的字形布局，缩放变化时重建。
    fn layout(
        &mut self,
        key: Glyph,
        canvas: &LumaCanvas,
        fmt: &IDWriteTextFormat,
        rect: RectF,
    ) -> Option<&IDWriteTextLayout> {
        if self.layouts.len() >= 1024 && !self.layouts.contains_key(&key) {
            self.layouts.retain(|k, _| k.ch.is_ascii());
        }
        match self.layouts.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => Some(e.into_mut()),
            std::collections::hash_map::Entry::Vacant(e) => {
                let mut buf = [0u16; 2];
                let layout = unsafe {
                    canvas.dwrite.CreateTextLayout(
                        key.ch.encode_utf16(&mut buf),
                        fmt,
                        rect.w,
                        rect.h,
                    )
                }
                .ok()?;
                if !key.ch.is_ascii() {
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    unsafe {
                        if layout.GetMetrics(&mut metrics).is_ok() && metrics.width > rect.w + 0.25
                        {
                            let range = DWRITE_TEXT_RANGE {
                                startPosition: 0,
                                length: key.ch.len_utf16() as u32,
                            };
                            let _ = layout
                                .SetFontSize(fmt.GetFontSize() * (rect.w / metrics.width), range);
                        }
                    }
                }
                Some(e.insert(layout))
            }
        }
    }
}

pub(super) struct Surface {
    glyphs: RefCell<GlyphCache>,
    pub canvas: LumaCanvas,
    pub advance: f32,
    regular: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    italic: IDWriteTextFormat,
    bold_italic: IDWriteTextFormat,
}
impl Surface {
    pub fn new(hwnd: HWND, w: u32, h: u32, dpi: f32, font: f32, requested: &str) -> Result<Self> {
        let canvas = LumaCanvas::new(hwnd, w, h, dpi)?;
        use luma_ui::terminal_fonts;
        let family = terminal_fonts::resolve(requested);
        tracing::debug!(dpi, font, family = %family, fallback = !requested.is_empty() && !requested.eq_ignore_ascii_case(&family), "终端字形与全高网格");
        let format = |weight, style| -> Result<IDWriteTextFormat> {
            unsafe {
                let f = terminal_fonts::format(&canvas.dwrite, &family, font, weight, style)?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            }
        };
        let regular = format(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
        let advance = terminal_fonts::advance(&canvas.dwrite, &regular)
            .unwrap_or(font * 0.6).clamp(font * 0.4, font);
        Ok(Self {
            glyphs: RefCell::default(),
            advance,
            regular,
            bold: format(DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL)?,
            italic: format(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_ITALIC)?,
            bold_italic: format(DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_ITALIC)?,
            canvas,
        })
    }
    fn cells(&self, a: &App, term: &Terminal, pane: RectF, active: bool) {
        let left = pane.x + LEFT;
        let top = pane.y + TOP - HEAD;
        let c = &self.canvas;
        let scheme = palette::active().scheme;
        let s = term.parser.screen();
        let (rows, cols) = s.size();
        let (dx, dy) = (a.dx(), a.dy());
        let rect = |y: u16, x: u16, end: u16| {
            aligned_rect(
                left + x as f32 * dx,
                top + y as f32 * dy,
                left + end as f32 * dx,
                top + (y + 1) as f32 * dy,
                a.scale,
            )
        };
        let old = unsafe { c.target.GetAntialiasMode() };
        unsafe { c.target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED) };
        let mut glyphs = self.glyphs.borrow_mut();
        if glyphs.scale != a.scale {
            glyphs.layouts.clear();
            glyphs.scale = a.scale;
        }
        let mut utf16 = Vec::with_capacity(16);
        for y in 0..rows {
            backgrounds(s, y, term.selection, |start, end, bg| {
                c.fill_rect(rect(y, start, end), bg)
            });
            for x in 0..cols {
                let Some(cell) = s.cell(y, x) else { continue };
                let text = cell.contents();
                let blank = text.is_empty() || text == " ";
                if cell.is_wide_continuation() || (blank && !cell.underline()) {
                    continue;
                }
                let wide = cell.is_wide();
                let r = rect(y, x, (x + 1 + u16::from(wide)).min(cols));
                let (fg, bg) = cell_colors(cell, is_selected(term.selection, y, x, wide));
                let drawn = !text.is_ascii()
                    && (c.draw_terminal_block(text, r, a.scale, fg, bg)
                        || c.draw_terminal_spinner(text, r, a.scale, fg)
                        || graphic(c, text, r, fg, a.scale));
                if !blank && !drawn {
                    let fmt = match (cell.bold(), cell.italic()) {
                        (true, true) => &self.bold_italic,
                        (true, false) => &self.bold,
                        (false, true) => &self.italic,
                        (false, false) => &self.regular,
                    };
                    let mut chars = text.chars();
                    let layout = match (chars.next(), chars.next()) {
                        (Some(ch), None) => glyphs.layout(
                            Glyph {
                                ch,
                                bold: cell.bold(),
                                italic: cell.italic(),
                                wide,
                            },
                            c,
                            fmt,
                            r,
                        ),
                        _ => None,
                    };
                    unsafe {
                        c.brush.SetColor(&fg.to_d2d());
                        if let Some(layout) = layout {
                            let mut origin = D2D1_ELLIPSE::default().point;
                            origin.X = r.x;
                            origin.Y = r.y;
                            c.target.DrawTextLayout(
                                origin,
                                layout,
                                &c.brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                        } else {
                            utf16.clear();
                            utf16.extend(text.encode_utf16());
                            c.target.DrawText(
                                &utf16,
                                fmt,
                                &r.to_d2d(),
                                &c.brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
                if cell.underline() {
                    c.fill_rect(
                        aligned_rect(r.x, r.bottom() - 2., r.right(), r.bottom() - 1., a.scale),
                        fg,
                    );
                }
            }
        }
        if s.scrollback() == 0
            && !s.hide_cursor()
            && active
            && a.focus
            && (a.cursor || !a.prefs.blink)
            && term.session.is_some()
        {
            let (y, x) = s.cursor_position();
            let cx = left + x.min(cols - 1) as f32 * dx;
            let cy = top + y as f32 * dy;
            let caret = if term.overwrite && term.local_editing() {
                let cells = if s.cell(y, x).is_some_and(vt100::Cell::is_wide) {
                    2.
                } else {
                    1.
                };
                RectF::new(cx, cy + dy - 4., dx * cells, 3.)
            } else {
                RectF::new(cx, cy + 2., 2., dy - 4.)
            };
            c.fill_rect(caret, scheme.cursor);
        }
        unsafe { c.target.SetAntialiasMode(old) };
    }
}
impl App {
    pub(super) fn paint(&mut self) -> Result<()> {
        if self.surface.is_none() {
            self.resize()?;
        }
        let pointer = self.hovered.filter(|_| self.tab_overlay());
        let canvas = &mut self.surface.as_mut().unwrap().canvas;
        canvas.set_reveal(pointer, canvas.reveal_radius, canvas.reveal_intensity);
        let surface = self.surface.as_ref().unwrap();
        let c = &surface.canvas;
        let mut p = LumaPalette::dark();
        if luma_ui::theme::surface_index() == 0 { p.card_bg = Rgba::from_u8(29, 36, 48, 255); }
        let header = self.header();
        let strip = self.strip();
        c.begin_draw(palette::active().scheme.back);
        c.draw_ripples_for_layer(&self.ripples, RippleLayer::Base, &p, 1.0);
        c.fill_rect(header, if luma_ui::theme::surface_index() == 0 { BACK } else { p.sidebar_bg });
        c.draw_title_bar(header, &self.title, self.hovered, &p, 1.);
        self.hits = c.draw_tab_bar(&mut self.tabs, strip, &p, self.hovered, 1.);
        // 后台页首次收到输出时点亮标记，切回后清除。
        for hit in &self.hits {
            if let TabBarHitKind::Select(i) = hit.kind
                && i != self.tabs.active_idx
            {
                let id = self.tabs.tabs[i].id;
                let x = hit.rect.x + 23.;
                if x > strip.x
                    && x + 7. < strip.right() - 34.
                    && (self.terms[&id].activity
                        || self
                            .splits
                            .get(&id)
                            .is_some_and(|s| s.owns_activity(&self.terms)))
                {
                    c.fill_rounded(RectF::new(x, hit.rect.y + 4., 6., 6.), 3., p.accent);
                }
            }
        }
        let toggle = self.profile();
        if self.menu || self.hovered.is_some_and(|(x, y)| toggle.contains(x, y)) {
            c.fill_rounded(toggle, 7., p.card_hover);
        }
        let x = toggle.x + 15.;
        c.draw_line(x - 4., 21., x, 25., 1.5, INK);
        c.draw_line(x, 25., x + 4., 21., 1.5, INK);
        if self.settings.is_some() {
            self.paint_overlays(c, &p);
            c.draw_ripples_for_layer(&self.ripples, RippleLayer::Top, &p, 1.0);
            return c.end_draw();
        }
        let t = self.active();
        let split = self.split_info();
        if let Some((axis, r)) = self.divider() {
            let hot = self.resizing_pane
                || self
                    .hovered
                    .is_some_and(|(x, y)| self.divider_at(x, y).is_some());
            let color = if hot { p.accent } else { p.card_border_hover };
            let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
            let (line, handle) = match axis {
                Axis::Columns => (
                    RectF::new(x - 0.5, r.y, 1., r.h),
                    RectF::new(x - 1.5, y - 16., 3., 32.),
                ),
                Axis::Rows => (
                    RectF::new(r.x, y - 0.5, r.w, 1.),
                    RectF::new(x - 16., y - 1.5, 32., 3.),
                ),
            };
            c.fill_rect(line, color);
            c.fill_rounded(handle, 1.5, if hot { p.accent } else { p.text_secondary });
        }
        for (id, pane) in self.panes() {
            if pane.w <= 0. {
                continue;
            }
            let active = id == self.id();
            c.push_clip(pane);
            surface.cells(self, &self.terms[&id], pane, active);
            self.draw_scrollbar(c, id, pane, palette::active().scheme.ink);
            c.pop_clip();
            if active && split.is_some() {
                let edge = RectF::new(
                    pane.x + 1.,
                    pane.y + 1.,
                    (pane.w - 2.).max(1.),
                    (pane.h - 2.).max(1.),
                );
                c.stroke_rounded(
                    edge,
                    4.,
                    1.5,
                    p.accent.with_alpha(if self.focus { 0.78 } else { 0.32 }),
                );
            }
        }
        let y = self.h - FOOT;
        c.fill_rect(RectF::new(0., y, self.w, FOOT), p.card_bg);
        let dot = if t.problem {
            p.danger
        } else if !t.started || t.session.is_none() {
            p.warning
        } else {
            MINT
        };
        c.fill_rounded(RectF::new(16., y + 12., 8., 8.), 4., dot);
        let (rows, cols) = self.grid();
        let scroll = t.parser.screen().scrollback();
        let mode = if !t.local_editing() || t.session.is_none() {
            ""
        } else if t.overwrite {
            "覆盖   ·   "
        } else {
            "插入   ·   "
        };
        let text = if let Some((note, _)) = self.note {
            format!("{mode}{note}")
        } else if t.session.is_none() {
            t.status.clone()
        } else if scroll > 0 {
            format!("{mode}向上回看 {scroll} 行   ·   输入时返回底部")
        } else {
            format!(
                "{mode}{}   ·   {}   ·   起始目录  {}",
                t.shell.title(),
                t.status,
                self.cwd.display()
            )
        };
        let tail = if self.w > 960. { 346. } else { 176. };
        c.draw_text(
            &text,
            RectF::new(34., y + 8., self.w - tail - 56., FOOT - 8.),
            TextStyle::Caption,
            p.text_secondary,
        );
        let hint = if self.w > 960. {
            if split.is_some() {
                "Alt + 方向键   切换窗格      "
            } else {
                "Alt + Shift +  ±   分屏      "
            }
        } else {
            ""
        };
        c.draw_text_centered(
            &format!(
                "{hint}UTF-8     {cols} × {rows}     {} pt",
                self.font * 0.75
            ),
            RectF::new(self.w - tail - 6., y, tail, FOOT),
            TextStyle::Badge,
            p.text_secondary,
        );
        if self.menu_anim > 0.005 {
            let t = self.menu_anim.clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            let alpha = ease;
            let slide_y = (1.0 - ease) * -8.0;
            let base = self.menu_rect();
            let anim_h = (base.h * (0.86 + 0.14 * ease)).max(24.0);
            let r = RectF::new(base.x, base.y + slide_y, base.w, anim_h);
            c.fill_rounded(
                RectF::new(r.x + 2.0, r.y + 5.0, r.w, r.h),
                10.,
                Rgba::new(0.0, 0.0, 0.0, 0.32 * alpha),
            );
            c.fill_rounded(r, 10., p.card_bg.with_alpha(p.card_bg.a * alpha));
            c.stroke_rounded(r, 10., 1., p.card_border.with_alpha(p.card_border.a * alpha));
            c.push_clip(r);
            for (i, (name, key)) in [
                ("PowerShell", "Ctrl + Shift + T"),
                ("命令提示符", "Ctrl + Shift + D"),
                (
                    if split.is_some() {
                        "左右排列"
                    } else {
                        "左右分屏"
                    },
                    "Alt + Shift + +",
                ),
                (
                    if split.is_some() {
                        "上下排列"
                    } else {
                        "上下分屏"
                    },
                    "Alt + Shift + −",
                ),
                (
                    if split.is_some() {
                        "关闭当前窗格"
                    } else {
                        "关闭当前标签"
                    },
                    "Ctrl + Shift + W",
                ),
                ("重建界面", "Ctrl + Shift + F5"),
                ("设置", "Ctrl + ,"),
                ("新建窗口", "Ctrl + Shift + N"),
            ]
            .iter()
            .enumerate()
            {
                let mut row = self.menu_row(i);
                row.y += slide_y;
                if matches!(i, 2 | 4 | 6) {
                    c.fill_rect(
                        RectF::new(row.x + 8., row.y - 0.5, row.w - 16., 1.),
                        p.card_border.with_alpha(p.card_border.a * alpha),
                    );
                }
                if self.menu && self.hovered.is_some_and(|(x, y)| row.contains(x, y)) {
                    c.fill_rounded(row, 6., p.accent_soft.with_alpha(p.accent_soft.a * alpha));
                }
                c.draw_text_vcenter(
                    name,
                    RectF::new(row.x + 10., row.y, 110., row.h),
                    TextStyle::Body,
                    INK.with_alpha(INK.a * alpha),
                );
                c.draw_text_vcenter(
                    key,
                    RectF::new(row.x + 128., row.y, 120., row.h),
                    TextStyle::Caption,
                    p.text_secondary.with_alpha(p.text_secondary.a * alpha),
                );
            }
            c.pop_clip();
        }
        self.draw_paste(c, &p);
        self.paint_overlays(c, &p);
        c.draw_ripples_for_layer(&self.ripples, RippleLayer::Top, &p, 1.0);
        c.end_draw()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_scrollback_row_does_not_bleed_across_resized_pane() {
        let mut p = vt100::Parser::new(2, 10, 8);
        p.process(b"\x1b[48;2;40;50;60m1234567890\x1b[0m\r\nsecond\r\nthird");
        p.screen_mut().set_size(2, 24);
        p.screen_mut().set_scrollback(1);
        let mut spans = vec![];
        backgrounds(p.screen(), 0, None, |start, end, _| {
            spans.push((start, end))
        });
        assert_eq!(spans, [(0, 10)]);
    }

    #[test]
    fn fallback_symbols_keep_the_next_cell() {
        let mut p = vt100::Parser::new(2, 80, 0);
        for icon in ["⚠", "✓", "❯", "✻", "✢", "✳", "✶", "✽", "✢\u{fe0f}", "✢\u{fe0e}", "⏺", "⚠\u{fe0f}"] {
            p.process(b"\x1b[2J\x1b[H");
            p.process(icon.as_bytes());
            let end = p.screen().cursor_position().1;
            p.process(b"A");
            let cell = p.screen().cell(0, 0).unwrap();
            if luma_ui::terminal_blocks::spinner_glyph(icon).is_some() {
                assert_eq!(luma_ui::terminal_blocks::spinner_glyph(cell.contents()), luma_ui::terminal_blocks::spinner_glyph(icon));
            } else {
                assert_eq!(status_symbol(cell.contents()), icon.chars().next());
            }
            assert_eq!(end, 1 + u16::from(cell.is_wide()));
            assert_eq!(p.screen().cell(0, end).unwrap().contents(), "A");
        }
        assert_eq!(status_symbol("中"), None);
    }

    #[test]
    fn ansi_colors() {
        let scheme = palette::active().scheme;
        assert_eq!(
            scheme.color(vt100::Color::Idx(196), BACK),
            Rgba::from_u8(255, 0, 0, 255)
        );
        assert_eq!(
            scheme.color(vt100::Color::Idx(255), BACK),
            Rgba::from_u8(238, 238, 238, 255)
        );
    }

    #[test]
    fn highlight_merges_rows_and_both_wide_cells() {
        let selected = palette::active().scheme.selection;
        let mut p = vt100::Parser::new(4, 100, 2);
        p.process("\x1b[48;2;90;80;160mA中B \x1b[0m!".as_bytes());
        let mut spans = Vec::new();
        backgrounds(p.screen(), 0, None, |x, e, bg| spans.push((x, e, bg)));
        let bg = Rgba::from_u8(90, 80, 160, 255);
        assert_eq!(spans, vec![(0, 5, bg)]);
        spans.clear();
        backgrounds(p.screen(), 0, Some(((0, 2), (0, 2))), |x, e, bg| {
            spans.push((x, e, bg))
        });
        assert_eq!(spans, vec![(0, 1, bg), (1, 3, selected), (3, 5, bg)]);
        spans.clear();
        backgrounds(p.screen(), 1, Some(((2, 50), (0, 4))), |x, e, bg| {
            spans.push((x, e, bg))
        });
        assert_eq!(spans, vec![(0, 100, selected)]);
    }

    #[test]
    fn block_art_keeps_grid_columns_and_space_padding() {
        let mut p = vt100::Parser::new(10, 40, 0);
        let lines = [
            " ▐▛███▜▌",
            "▝▜█████▛▘",
            "  ▘▘ ▝▝",
            "",
            "█ ▀ ▄ ▌ ▐",
            "▘ ▝ ▖ ▗",
            "▛ ▜ ▙ ▟",
            "▚ ▞",
        ];
        p.process(lines.join("\r\n").as_bytes());
        for (y, line) in lines.iter().enumerate() {
            for (x, ch) in line.chars().enumerate() {
                let cell = p.screen().cell(y as u16, x as u16).unwrap();
                assert!(!cell.is_wide() && !cell.is_wide_continuation());
                assert_eq!(cell.contents(), ch.to_string());
                assert_eq!(
                    luma_ui::TerminalBlock::from_text(cell.contents()).is_some(),
                    ch != ' '
                );
            }
        }
    }

    #[test]
    fn blocks_resolve_inverse_shading_and_selection_after_ansi() {
        let mut p = vt100::Parser::new(2, 10, 0);
        p.process("\x1b[38;2;240;96;24;48;2;16;32;64m░\x1b[7m▓▚".as_bytes());
        let screen = p.screen();
        let ink = Rgba::from_u8(240, 96, 24, 255);
        let back = Rgba::from_u8(16, 32, 64, 255);
        let paint = |x, selected| {
            let cell = screen.cell(0, x).unwrap();
            let (fg, bg) = cell_colors(cell, selected);
            let mut fills = vec![];
            luma_ui::TerminalBlock::from_text(cell.contents())
                .unwrap()
                .paint(RectF::new(0., 0., 9., 21.), 1., fg, bg, |r, c| {
                    fills.push((r, c))
                });
            fills
        };
        assert_eq!(paint(0, false)[0].1, back.lerp(ink, 0.25));
        assert_eq!(paint(1, false)[0].1, ink.lerp(back, 0.75));
        assert_eq!(
            paint(2, false),
            [
                (RectF::new(0., 0., 5., 11.), back),
                (RectF::new(5., 11., 4., 10.), back)
            ]
        );
        let style = palette::active();
        assert_eq!(
            paint(0, true)[0].1,
            style.scheme.selection.lerp(style.selection_ink, 0.25)
        );
        assert!(
            paint(2, true)
                .iter()
                .all(|(_, c)| *c == style.selection_ink)
        );
    }

    #[test]
    fn fractional_scaling_no_seams() {
        for scale in [1., 1.25, 1.5, 1.75, 2., 2.25] {
            for i in 0..300 {
                let x = LEFT + i as f32 * 8.8;
                let a = aligned_rect(x, TOP, x + 8.8, TOP + 22., scale);
                let b = aligned_rect(x + 8.8, TOP, x + 17.6, TOP + 22., scale);
                assert_eq!((a.right() * scale).round(), (b.x * scale).round());
                assert!((a.right() * scale - (a.right() * scale).round()).abs() < 0.001);
            }
        }
    }

    #[test]
    fn ansi_text_styles() {
        palette::apply(palette::SCHEMES.len() - 1, false);
        let mut p = vt100::Parser::new(2, 48, 0);
        p.process(b"\x1b[1;3;4;31mA\x1b[0;7;38;5;196;48;2;80;160;240mB\x1b[0mC");
        let s = p.screen();
        let a = s.cell(0, 0).unwrap();
        assert!(a.bold() && a.italic() && a.underline());
        assert_eq!(
            cell_colors(a, false),
            (Rgba::from_u8(250, 112, 121, 255), BACK)
        );
        assert_eq!(
            cell_colors(s.cell(0, 1).unwrap(), false),
            (
                Rgba::from_u8(80, 160, 240, 255),
                Rgba::from_u8(255, 0, 0, 255)
            )
        );
        assert_eq!(cell_colors(s.cell(0, 2).unwrap(), false), (INK, BACK));
        palette::apply(0, true);
    }

    #[test]
    fn switched_palette_applies_to_existing_cells_and_inverse_runs() {
        let mut p = vt100::Parser::new(2, 48, 0);
        p.process(b"\x1b[1;31;44mA\x1b[7mB\x1b[0mC\x1b[1;91mD");
        let s = p.screen();
        for index in [0, 2] {
            let scheme = &palette::SCHEMES[index];
            for bright in [false, true] {
                palette::apply(index, bright);
                let red = scheme.ansi[if bright { 9 } else { 1 }];
                let blue = scheme.ansi[4];
                assert_eq!(cell_colors(s.cell(0, 0).unwrap(), false), (red, blue));
                assert_eq!(cell_colors(s.cell(0, 1).unwrap(), false), (blue, red));
                assert_eq!(
                    cell_colors(s.cell(0, 2).unwrap(), false),
                    (scheme.ink, scheme.back)
                );
                assert_eq!(cell_colors(s.cell(0, 3).unwrap(), false).0, scheme.ansi[9]);
                let mut spans = vec![];
                backgrounds(s, 0, None, |x, end, c| spans.push((x, end, c)));
                assert_eq!(spans, [(0, 1, blue), (1, 2, red)]);
                let ink = if index == 0 {
                    Rgba::from_u8(0, 0, 0, 255)
                } else {
                    Rgba::from_u8(255, 255, 255, 255)
                };
                assert_eq!(
                    cell_colors(s.cell(0, 0).unwrap(), true),
                    (ink, scheme.selection)
                );
            }
        }
        palette::apply(0, true);
    }
}
