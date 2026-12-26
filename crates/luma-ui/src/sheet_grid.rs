//! 工作簿的只读网格，行列标题固定，只绘制视口内的单元格。
use crate::{ButtonTone, LumaCanvas, LumaPalette, RectF, TextStyle, motion::HoverDeck};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Sheet(u16),
    Column(usize),
    Cell(usize, usize),
    Copy,
    Original,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Cursor {
    pub column: usize,
    pub selected: Option<(usize, usize)>,
    pub original: bool,
    pub pending: Option<u16>,
}

impl Cursor {
    pub fn value<'a>(&self, rows: &'a [Vec<String>]) -> Option<&'a str> {
        let (r, c) = self.selected?;
        Some(rows.get(r)?.get(c)?.as_str())
    }
    pub fn apply(&mut self, a: Action) {
        match a {
            Action::Cell(r, c) => self.selected = (self.selected != Some((r, c))).then_some((r, c)),
            Action::Column(c) => {
                self.column = c;
                self.selected = None;
            }
            Action::Sheet(i) => self.pending = Some(i),
            Action::Original => self.original = !self.original,
            Action::Copy => {}
        }
    }
}

pub struct Sheet<'a> {
    pub name: &'a str,
    pub rows: &'a [Vec<String>],
    pub page: u16,
    pub count: u32,
    pub truncated: bool,
    pub has_original: bool,
}

fn col_label(col: usize) -> String {
    let mut n = col + 1;
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    s
}

#[derive(Default)]
pub struct Grid {
    motion: HoverDeck<Action>,
}
impl Grid {
    pub fn tick(&mut self, dt: f32) -> bool {
        self.motion.tick(dt)
    }
    pub fn active(&self) -> bool {
        self.motion.is_animating()
    }
    pub fn draw(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        b: RectF,
        data: Sheet<'_>,
        cursor: Cursor,
        scroll: f32,
        pointer: (f32, f32),
        press: Option<(f32, f32)>,
        mut hit: impl FnMut(RectF, Action),
    ) -> f32 {
        if b.w < 96. || b.h < 96. {
            return 0.;
        }
        let mut hovered = None;
        let mut pressed = None;
        let mut zone = |r: RectF, key: Action| {
            if r.contains(pointer.0, pointer.1) {
                hovered = Some(key);
                if press.is_some_and(|(x, y)| r.contains(x, y)) {
                    pressed = Some(key);
                }
            }
            hit(r, key);
        };
        c.push_clip(b);
        let top = b.y;
        let x = b.x;
        let right = b.right();
        let bottom = b.bottom();
        let mut button = |r: RectF, title: &str, a: Option<Action>| {
            let (h, d) = if let Some(k) = a {
                zone(r, k);
                (self.motion.hover_amount(k), self.motion.press_amount(k))
            } else {
                (0., 0.)
            };
            c.draw_button(
                r,
                title,
                ButtonTone::Ghost,
                p,
                h,
                d,
                if a.is_some() { 1. } else { 0.33 },
            );
        };
        let sheet = cursor.pending.unwrap_or(data.page);
        let hop = |delta| crate::document::next_page(sheet, data.count, delta).map(Action::Sheet);
        button(RectF::new(x, top, 28., 28.), "‹", hop(-1));
        button(RectF::new(right - 28., top, 28., 28.), "›", hop(1));
        let title = if cursor.pending.is_some() {
            format!("读取第 {} 张表…", u32::from(sheet) + 1)
        } else {
            format!(
                "{}/{}   {}{}",
                u32::from(data.page) + 1,
                data.count,
                data.name,
                if data.truncated { " · 摘录" } else { "" }
            )
        };
        c.draw_text_vcenter(
            &title,
            RectF::new(x + 32., top, b.w - 64., 28.),
            TextStyle::BodyBold,
            p.text_primary,
        );
        let columns = data.rows.iter().map(Vec::len).max().unwrap_or(0);
        let start = cursor.column.min(columns.saturating_sub(1));
        let fit = (((b.w - 40.) / 98.).floor() as usize).clamp(1, 40);
        let end = (start + fit).min(columns);
        let cw = (b.w - 40.) / (end - start).max(1) as f32;
        let by = bottom - 28.;
        button(
            RectF::new(x, by, 26., 28.),
            "‹",
            (start > 0).then_some(Action::Column(start.saturating_sub(fit))),
        );
        button(
            RectF::new(x + 28., by, 26., 28.),
            "›",
            (end < columns).then_some(Action::Column(end)),
        );
        let copy_w = if b.w >= 230. { 90. } else { 52. };
        let copy = match cursor.selected {
            Some((r, col)) if copy_w > 55. => format!("复制 {}{}", col_label(col), r + 1),
            Some(_) => "复制".into(),
            None if copy_w > 55. => if data.truncated {
                "复制摘录"
            } else {
                "复制表格"
            }
            .into(),
            None => "复制".into(),
        };
        if b.w >= 112. {
            button(
                RectF::new(right - copy_w, by, copy_w, 28.),
                &copy,
                (!data.rows.is_empty()).then_some(Action::Copy),
            );
        }
        if data.has_original && b.w >= 190. {
            button(
                RectF::new(x + 57., by, 68., 28.),
                "原版式",
                Some(Action::Original),
            );
        }
        let head = top + 31.;
        let body = head + 23.;
        let visible = (by - 3. - body).max(0.);
        let height = data.rows.len() as f32 * 25.;
        let max = (height - visible).max(0.);
        let offset = scroll.clamp(0., max);
        c.fill_rounded(RectF::new(x, head, b.w, 23.), 5., p.accent_soft);
        c.draw_text_vcenter(
            if data.truncated { "…" } else { "#" },
            RectF::new(x + 7., head, 26., 23.),
            TextStyle::Caption,
            p.accent,
        );
        for col in start..end {
            c.draw_text_vcenter(
                &col_label(col),
                RectF::new(x + 39. + (col - start) as f32 * cw, head, cw - 6., 23.),
                TextStyle::Caption,
                p.accent,
            );
        }
        let view = RectF::new(x, body, b.w, visible);
        c.push_clip(view);
        if data.rows.is_empty() {
            c.draw_text_vcenter(
                if data.truncated {
                    "数据超出预览范围"
                } else {
                    "空白工作表"
                },
                view,
                TextStyle::Caption,
                p.text_secondary,
            );
        }
        for (i, row) in data.rows.iter().enumerate().skip((offset / 25.) as usize) {
            let y = body + i as f32 * 25. - offset;
            if y >= by - 3. {
                break;
            }
            if i % 2 == 1 {
                c.fill_rounded(
                    RectF::new(x, y, b.w - 6., 25.),
                    2.,
                    p.text_primary.with_alpha(0.035),
                );
            }
            c.draw_text_vcenter(
                &(i + 1).to_string(),
                RectF::new(x + 6., y, 27., 25.),
                TextStyle::Caption,
                p.text_secondary,
            );
            for col in start..end {
                let rect = RectF::new(x + 33. + (col - start) as f32 * cw, y, cw - 2., 24.);
                let key = Action::Cell(i, col);
                if let Some(v) = crate::SideNavRow::visible_rect(rect, view) {
                    zone(v, key);
                }
                let hot = self.motion.hover_amount(key);
                if cursor.selected == Some((i, col)) {
                    c.fill_rounded(rect, 4., p.accent_soft);
                    c.stroke_rounded(rect, 4., 1., p.accent);
                } else if hot > 0.001 {
                    c.fill_rounded(rect, 4., p.text_primary.with_alpha(hot * 0.085));
                }
                if let Some(v) = row.get(col) {
                    c.draw_text_vcenter(
                        v,
                        RectF::new(rect.x + 6., y, rect.w - 10., 24.),
                        TextStyle::Caption,
                        p.text_primary,
                    );
                }
            }
        }
        c.pop_clip();
        if max > 0. && visible > 1. {
            let thumb = (visible * visible / height).max(14.).min(visible);
            c.fill_rounded(
                RectF::new(
                    right - 5.,
                    body + offset / max * (visible - thumb),
                    4.,
                    thumb,
                ),
                2.,
                p.text_secondary.with_alpha(0.6),
            );
        }
        c.pop_clip();
        self.motion.set_hovered(hovered);
        self.motion.set_pressed(pressed);
        max
    }
}

#[test]
fn grid_selection_does_not_leak_between_columns() {
    assert_eq!(col_label(25), "Z");
    assert_eq!(col_label(26), "AA");
    assert_eq!(col_label(39), "AN");
    let mut c = Cursor::default();
    let rows = vec![vec!["example".into()]];
    c.apply(Action::Cell(0, 0));
    assert_eq!(c.value(&rows), Some("example"));
    c.apply(Action::Column(2));
    assert_eq!(c.value(&rows), None);
}
