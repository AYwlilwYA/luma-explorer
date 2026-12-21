//! 有序多选列编辑器。
use crate::RectF;

#[derive(Debug, Clone)]
pub struct Column {
    pub id: String,
    pub title: String,
    pub group: String,
}

#[derive(Default, Debug, Clone)]
pub struct ColumnChooser {
    pub columns: Vec<Column>,
    pub selected: Vec<String>,
    pub source: &'static str,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Focus,
    Cancel,
    Apply,
    Restore,
    Toggle(String),
    Shift(String, i8),
}

pub const ROW: f32 = 39.;

pub fn extension_property(id: &str) -> bool {
    id.split_once('.').is_some_and(|(provider, _)| {
        !provider.eq_ignore_ascii_case("System") && !provider.eq_ignore_ascii_case("Luma")
    })
}

impl ColumnChooser {
    fn required(&self, index:Option<usize>) -> bool {
        index.is_some() && index == self.selected.iter().position(|id|id=="System.ItemNameDisplay").or(Some(0))
    }
    fn sibling(&self, index: usize, delta: i8) -> Option<usize> {
        let external = extension_property(self.selected.get(index)?);
        let same = |&i: &usize| !self.required(Some(i)) && extension_property(&self.selected[i]) == external;
        if delta < 0 { (0..index).rev().find(same) }
        else { (index + 1..self.selected.len()).find(same) }
    }

    pub fn matches(&self, query: &str) -> Vec<&Column> {
        let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut rows: Vec<_> = self
            .columns
            .iter()
            .filter(|c| {
                words.is_empty() || {
                    let text = format!("{} {} {}", c.title, c.id, c.group).to_lowercase();
                    words.iter().all(|s| text.contains(s.as_str()))
                }
            })
            .collect();
        rows.sort_by_cached_key(|c| {
            let index = self.selected.iter().position(|v| v == &c.id).unwrap_or(usize::MAX);
            (extension_property(&c.id), index)
        });
        rows
    }

    pub fn change(&mut self, command: &Command) {
        let (Command::Toggle(id) | Command::Shift(id, _)) = command else {
            return;
        };
        let index = self.selected.iter().position(|k| k == id);
        if self.required(index) || !self.columns.iter().any(|c| &c.id == id) {
            return;
        }
        match (command, index) {
            (Command::Toggle(_), Some(i)) => {
                self.selected.remove(i);
            }
            (Command::Toggle(_), None) => self.selected.push(id.clone()),
            (Command::Shift(_, delta), Some(i)) => {
                if let Some(j) = self.sibling(i, *delta) {
                    self.selected.swap(i, j);
                }
            }
            _ => {}
        }
    }

    pub fn navigate(&mut self, query: &str, delta: isize, scroll: f32, height: f32) -> f32 {
        let rows = self.matches(query);
        if rows.is_empty() {
            self.cursor = None;
            return 0.;
        }
        let i = rows
            .iter()
            .position(|c| Some(&c.id) == self.cursor.as_ref())
            .map(|i| i.saturating_add_signed(delta))
            .unwrap_or((scroll / ROW).ceil() as usize)
            .min(rows.len() - 1);
        self.cursor = Some(rows[i].id.clone());
        scroll
            .min(i as f32 * ROW)
            .max((i + 1) as f32 * ROW - height.max(ROW))
            .max(0.)
    }
}

pub fn viewport(bounds: RectF) -> (RectF, RectF) {
    let w = (bounds.w - 32.).clamp(0., 660.);
    let h = (bounds.h - 32.).clamp(0., 620.);
    let panel = RectF::new(
        bounds.x + (bounds.w - w) * 0.5,
        bounds.y + (bounds.h - h) * 0.5,
        w,
        h,
    );
    let list = RectF::new(
        panel.x + 14.,
        panel.y + 112.,
        (w - 28.).max(0.),
        (h - 174.).max(0.),
    );
    (panel, list)
}

#[cfg(windows)]
impl crate::LumaCanvas {
    pub fn draw_column_chooser(
        &self,
        bounds: RectF,
        chooser: &ColumnChooser,
        search: &crate::TextFieldState,
        scroll: f32,
        elastic: f32,
        p: &crate::LumaPalette,
        hover: impl Fn(RectF) -> f32,
    ) -> (Vec<(RectF, Command)>, f32) {
        use crate::{ButtonTone as B, TextStyle as T};
        let (panel, list) = viewport(bounds);
        let mut hits = vec![(bounds, Command::Cancel), (panel, Command::Focus)];
        let rows = chooser.matches(&search.text);
        let max = (rows.len() as f32 * ROW - list.h).max(0.);
        let scroll = scroll.clamp(0., max);
        let left = panel.x + 22.;
        let width = panel.w - 44.;
        self.fill_rounded(bounds, 0., crate::Rgba::new(0., 0., 0., 0.52));
        self.fill_rounded(panel, 16., p.window_bg.with_alpha(1.));
        self.stroke_rounded(panel, 16., 1., p.card_border);
        self.draw_text(
            "选择详细信息列",
            RectF::new(left, panel.y + 14., width, 25.),
            T::Heading,
            p.text_primary,
        );
        let info = format!(
            "{}   ·   匹配 {} / {} 项   ·   已选 {} 项",
            chooser.source,
            rows.len(),
            chooser.columns.len(),
            chooser.selected.len()
        );
        self.draw_text(
            &info,
            RectF::new(left, panel.y + 41., width, 19.),
            T::Caption,
            p.text_secondary,
        );
        let field = RectF::new(left, panel.y + 66., width, 34.);
        self.draw_text_field_state(field, 8., search, "搜索列名、属性键或类别", true, p, 1.);
        hits.push((field, Command::Focus));
        self.push_clip(list);
        if rows.is_empty() {
            self.draw_text_centered("没有匹配的列", list, T::Body, p.text_secondary);
        }
        let button =
            |r: RectF, title: &str, tone: B| self.draw_button(r, title, tone, p, hover(r), 0., 1.);
        for (i, c) in rows.iter().enumerate() {
            let y = list.y + i as f32 * ROW - scroll + elastic;
            if y >= list.bottom() || y + ROW <= list.y {
                continue;
            }
            let r = RectF::new(list.x, y + 1., list.w - 6., ROW - 2.);
            let clip = |r: RectF| {
                RectF::new(
                    r.x,
                    r.y.max(list.y),
                    r.w,
                    (r.bottom().min(list.bottom()) - r.y.max(list.y)).max(0.),
                )
            };
            let index = chooser.selected.iter().position(|id| id == &c.id);
            let mark = index.is_some();
            let h = hover(r);
            self.fill_rounded(
                r,
                8.,
                p.accent
                    .with_alpha(if mark { 0.105 + h * 0.10 } else { h * 0.11 }),
            );
            self.draw_file_reveal(r, 8., p, h, 1.);
            if Some(&c.id) == chooser.cursor.as_ref() {
                self.stroke_rounded(r.inset(0.6, 0.6), 8., 1., p.accent);
            }
            self.draw_checkbox_mark(
                RectF::new(r.x + 9., y + 11., 17., 17.),
                if mark { 1. } else { 0. },
                false,
                p,
                h,
                if chooser.required(index) { 0.65 } else { 1. },
            );
            let title_w = (r.w - 134.).max(0.);
            self.draw_text(
                &c.title,
                RectF::new(r.x + 37., y + 1., title_w, 20.),
                T::Body,
                p.text_primary,
            );
            self.draw_text(
                &c.id,
                RectF::new(r.x + 37., y + 20., title_w, 17.),
                T::Caption,
                p.text_muted,
            );
            let right = r.right() - 88.;
            if !chooser.required(index) {
                hits.push((clip(r), Command::Toggle(c.id.clone())));
            }
            if let Some(j) = index.filter(|j| *j > 0) {
                for (offset, delta, label, enabled) in [
                    (0., -1, "上移", chooser.sibling(j, -1).is_some()),
                    (43., 1, "下移", chooser.sibling(j, 1).is_some()),
                ] {
                    let rect = RectF::new(right + offset, y + 5., 41., 29.);
                    if enabled {
                        button(rect, label, B::Ghost);
                        hits.push((clip(rect), Command::Shift(c.id.clone(), delta)));
                    } else {
                        hits.push((clip(rect), Command::Focus));
                    }
                }
            } else {
                self.draw_text_centered(
                    if mark { "固定" } else { &c.group },
                    RectF::new(right, y, 84., ROW),
                    T::Caption,
                    p.text_secondary,
                );
            }
        }
        self.pop_clip();
        if max > 0. {
            let thumb = (list.h * list.h / (list.h + max)).max(16.).min(list.h);
            self.fill_rounded(
                RectF::new(
                    list.right() - 3.,
                    list.y + (list.h - thumb) * scroll / max,
                    3.,
                    thumb,
                ),
                1.5,
                p.text_muted.with_alpha(0.58),
            );
        }
        let y = panel.bottom() - 47.;
        for (x, w, title, tone, cmd) in [
            (left, 80., "恢复默认", B::Ghost, Command::Restore),
            (
                panel.right() - 178.,
                72.,
                "取消",
                B::Secondary,
                Command::Cancel,
            ),
            (panel.right() - 98., 76., "应用", B::Primary, Command::Apply),
        ] {
            let rect = RectF::new(x, y, w, 32.);
            button(rect, title, tone);
            hits.push((rect, cmd));
        }
        (hits, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_properties_stay_below_unselected_system_properties() {
        let mut chooser = ColumnChooser {
            columns: ["System.ItemNameDisplay", "Ext.Media", "Luma.Tag", "SYSTEM.Author", "Ext.Camera", "System.Size"]
                .map(|id| Column { id: id.into(), title: id.into(), group: "列".into() }).to_vec(),
            selected: vec!["System.ItemNameDisplay".into(), "Ext.Media".into(), "System.Size".into(), "Ext.Camera".into()],
            ..Default::default()
        };
        chooser.change(&Command::Shift("Ext.Camera".into(), -1));
        assert_eq!(chooser.selected[1], "Ext.Camera");
        assert_eq!(chooser.selected[2], "System.Size");
        assert_eq!(chooser.matches("列").iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["System.ItemNameDisplay", "System.Size", "Luma.Tag", "SYSTEM.Author", "Ext.Camera", "Ext.Media"]);
        assert_eq!(chooser.sibling(2, 1), None);
    }

    #[test]
    fn pinned_key_search_reorder_and_keyboard_scroll() {
        let mut m = ColumnChooser {
            columns: ["name", "System.Title", "System.Author", "System.Size"]
                .map(|s| Column {
                    id: s.into(),
                    title: s.into(),
                    group: "文档".into(),
                })
                .to_vec(),
            selected: vec!["name".into(), "System.Size".into()],
            ..Default::default()
        };
        m.change(&Command::Toggle("name".into()));
        m.change(&Command::Toggle("System.Author".into()));
        m.change(&Command::Shift("System.Author".into(), -1));
        m.change(&Command::Shift("System.Author".into(), -1));
        assert_eq!(m.selected, ["name", "System.Author", "System.Size"]);
        assert_eq!(
            m.matches("文档 SYSTEM")
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            ["System.Author", "System.Size", "System.Title"]
        );
        assert!(m.matches("文档 nothing").is_empty());
        m.navigate("", 1, 0., ROW);
        assert_eq!(m.navigate("", 1, 0., ROW), ROW);
        assert_eq!(m.cursor.as_deref(), Some("System.Author"));
        for (w, h) in [(996., 705.), (420., 320.)] {
            let (panel, list) = viewport(RectF::new(0., 0., w, h));
            assert!(list.bottom() <= panel.bottom() - 60. && list.h >= ROW);
        }
    }
}
