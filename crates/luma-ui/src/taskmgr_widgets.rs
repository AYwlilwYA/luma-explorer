//! Structured Task-Manager & Settings Widgets (`luma-ui::taskmgr_widgets`) —
//! Shared `LumaKeyValueGrid`, `LumaCheckGrid` (CPU Affinity), and `LumaSettingList`
//! built strictly on `LumaPalette` and `LumaCanvas` primitives.

use crate::theme::Rgba;
use crate::widgets::RectF;

#[derive(Debug, Clone)]
pub struct LumaKeyValueItem {
    pub label: String,
    pub value: String,
    pub accent: Option<Rgba>,
}

impl LumaKeyValueItem {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            accent: None,
        }
    }

    pub fn with_accent(mut self, color: Rgba) -> Self {
        self.accent = Some(color);
        self
    }
}

#[derive(Debug, Clone)]
pub struct LumaKeyValueGrid {
    pub title: Option<String>,
    pub columns: usize,
    pub items: Vec<LumaKeyValueItem>,
}

impl LumaKeyValueGrid {
    pub fn new(columns: usize, items: Vec<LumaKeyValueItem>) -> Self {
        Self {
            title: None,
            columns: columns.max(1),
            items,
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn preferred_height(&self) -> f32 {
        let rows = self.items.len().div_ceil(self.columns).max(1);
        let hdr = if self.title.is_some() { 28.0 } else { 8.0 };
        hdr + rows as f32 * 44.0 + 8.0
    }
}

#[derive(Debug, Clone)]
pub struct LumaCheckGrid {
    pub title: String,
    pub items: Vec<(String, bool)>,
    pub columns: usize,
    pub hovered: Option<isize>, // -1 = select all, >=0 = item index
}

impl LumaCheckGrid {
    pub fn new(title: impl Into<String>, items: Vec<(String, bool)>, columns: usize) -> Self {
        Self {
            title: title.into(),
            items,
            columns: columns.max(1),
            hovered: None,
        }
    }

    pub fn all_checked(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|(_, c)| *c)
    }

    pub fn toggle_all(&mut self) {
        let next = !self.all_checked();
        for (_, c) in &mut self.items {
            *c = next;
        }
    }

    pub fn toggle_item(&mut self, idx: usize) {
        if let Some((_, c)) = self.items.get_mut(idx) {
            *c = !*c;
        }
    }

    pub fn select_all_rect(&self, bounds: RectF) -> RectF {
        RectF::new(bounds.x + 14.0, bounds.y + 38.0, (bounds.w - 28.0).max(80.0), 28.0)
    }

    pub fn item_rect(&self, bounds: RectF, idx: usize) -> RectF {
        let cols = self.columns.max(1);
        let row = idx / cols;
        let col = idx % cols;
        let pad_x = 14.0;
        let cell_w = ((bounds.w - pad_x * 2.0) / cols as f32).max(60.0);
        let cell_h = 28.0;
        let top = bounds.y + 72.0 + row as f32 * (cell_h + 4.0);
        RectF::new(bounds.x + pad_x + col as f32 * cell_w, top, (cell_w - 6.0).max(54.0), cell_h)
    }

    pub fn hit_test(&self, bounds: RectF, px: f32, py: f32) -> Option<isize> {
        if self.select_all_rect(bounds).contains(px, py) {
            return Some(-1);
        }
        for i in 0..self.items.len() {
            if self.item_rect(bounds, i).contains(px, py) {
                return Some(i as isize);
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
pub enum LumaSettingKind {
    Toggle(bool),
    Segmented {
        options: Vec<String>,
        selected: usize,
    },
    Action(String),
}

#[derive(Debug, Clone)]
pub struct LumaSettingItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: LumaSettingKind,
}

impl LumaSettingItem {
    pub fn toggle(id: impl Into<String>, title: impl Into<String>, subtitle: impl Into<String>, on: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            kind: LumaSettingKind::Toggle(on),
        }
    }

    pub fn segmented(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            kind: LumaSettingKind::Segmented { options, selected },
        }
    }

    pub fn action(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        button_label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            kind: LumaSettingKind::Action(button_label.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LumaSettingHit {
    pub rect: RectF,
    pub item_idx: usize,
    pub option_idx: usize,
}

#[derive(Debug, Clone, Default)]
pub struct LumaSettingList {
    pub items: Vec<LumaSettingItem>,
    pub hovered_item: Option<usize>,
}

impl LumaSettingList {
    pub fn new(items: Vec<LumaSettingItem>) -> Self {
        Self {
            items,
            hovered_item: None,
        }
    }

    pub fn row_rect(&self, bounds: RectF, idx: usize) -> RectF {
        let row_h = 64.0;
        let gap = 8.0;
        RectF::new(bounds.x, bounds.y + idx as f32 * (row_h + gap), bounds.w, row_h)
    }

    pub fn control_rect(&self, row: RectF, kind: &LumaSettingKind) -> RectF {
        match kind {
            LumaSettingKind::Toggle(_) => RectF::new(row.right() - 56.0, row.y + (row.h - 22.0) * 0.5, 42.0, 22.0),
            LumaSettingKind::Segmented { options, .. } => {
                let w = (options.len() as f32 * 76.0).clamp(140.0, (row.w * 0.52).max(140.0));
                RectF::new(row.right() - w - 14.0, row.y + (row.h - 30.0) * 0.5, w, 30.0)
            }
            LumaSettingKind::Action(_) => RectF::new(row.right() - 124.0, row.y + (row.h - 30.0) * 0.5, 110.0, 30.0),
        }
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaCheckGrid, LumaKeyValueGrid, LumaSettingHit, LumaSettingKind, LumaSettingList};
    use crate::theme::LumaPalette;
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{ButtonTone, RectF, TextStyle};

    impl LumaCanvas {
        pub fn draw_key_value_grid(
            &self,
            bounds: RectF,
            grid: &LumaKeyValueGrid,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            self.fill_rounded(bounds, 10.0, palette.sidebar_bg.mul_alpha(0.84 * alpha));
            self.stroke_rounded(bounds, 10.0, 1.0, palette.card_border.mul_alpha(0.75 * alpha));

            let mut top = bounds.y + 10.0;
            if let Some(title) = &grid.title {
                self.draw_text(
                    title,
                    RectF::new(bounds.x + 14.0, top, (bounds.w - 28.0).max(20.0), 18.0),
                    TextStyle::BodyBold,
                    palette.text_primary.mul_alpha(alpha),
                );
                top += 24.0;
            }

            let cols = grid.columns.max(1);
            let col_w = ((bounds.w - 28.0) / cols as f32).max(40.0);
            let row_h = 44.0;
            for (idx, item) in grid.items.iter().enumerate() {
                let r = idx / cols;
                let c = idx % cols;
                let x = bounds.x + 14.0 + c as f32 * col_w;
                let y = top + r as f32 * row_h;
                if y + row_h > bounds.bottom() + 4.0 {
                    break;
                }
                self.draw_text(
                    &item.label,
                    RectF::new(x, y, (col_w - 8.0).max(20.0), 15.0),
                    TextStyle::Caption,
                    palette.text_muted.mul_alpha(alpha),
                );
                let val_col = item.accent.unwrap_or(palette.text_primary).mul_alpha(alpha);
                self.draw_text(
                    &item.value,
                    RectF::new(x, y + 17.0, (col_w - 8.0).max(20.0), 20.0),
                    TextStyle::BodyBold,
                    val_col,
                );
            }
        }

        pub fn draw_check_grid(
            &self,
            bounds: RectF,
            grid: &LumaCheckGrid,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            self.fill_rounded(bounds, 12.0, palette.card_bg.mul_alpha(0.96 * alpha));
            self.stroke_rounded(bounds, 12.0, 1.0, palette.card_border.mul_alpha(0.9 * alpha));
            self.draw_text(
                &grid.title,
                RectF::new(bounds.x + 14.0, bounds.y + 12.0, (bounds.w - 28.0).max(40.0), 22.0),
                TextStyle::Title,
                palette.text_primary.mul_alpha(alpha),
            );

            let all_r = grid.select_all_rect(bounds);
            self.draw_checkbox(
                all_r,
                "<所有处理器>",
                if grid.all_checked() { 1.0 } else { 0.0 },
                false,
                palette,
                if grid.hovered == Some(-1) { 1.0 } else { 0.0 },
                alpha,
            );

            self.push_clip(bounds);
            for (i, (label, checked)) in grid.items.iter().enumerate() {
                let r = grid.item_rect(bounds, i);
                if r.bottom() > bounds.bottom() - 8.0 {
                    break;
                }
                self.draw_checkbox(
                    r,
                    label,
                    if *checked { 1.0 } else { 0.0 },
                    false,
                    palette,
                    if grid.hovered == Some(i as isize) { 1.0 } else { 0.0 },
                    alpha,
                );
            }
            self.pop_clip();
        }

        pub fn draw_setting_list(
            &self,
            bounds: RectF,
            list: &LumaSettingList,
            cursor: Option<(f32, f32)>,
            palette: &LumaPalette,
            alpha: f32,
        ) -> Vec<LumaSettingHit> {
            let mut hits = Vec::new();
            for (i, item) in list.items.iter().enumerate() {
                let row = list.row_rect(bounds, i);
                if row.bottom() > bounds.bottom() + 4.0 {
                    break;
                }
                let hov_row = cursor.is_some_and(|(mx, my)| row.contains(mx, my));
                self.draw_card_rounded(row, 10.0, palette, if hov_row { 1.0 } else { 0.0 }, 0.0, alpha);

                let ctrl = list.control_rect(row, &item.kind);
                let text_w = (ctrl.x - row.x - 24.0).max(80.0);
                self.draw_text(
                    &item.title,
                    RectF::new(row.x + 14.0, row.y + 12.0, text_w, 20.0),
                    TextStyle::BodyBold,
                    palette.text_primary.mul_alpha(alpha),
                );
                self.draw_text(
                    &item.subtitle,
                    RectF::new(row.x + 14.0, row.y + 34.0, text_w, 18.0),
                    TextStyle::Caption,
                    palette.text_muted.mul_alpha(alpha),
                );

                match &item.kind {
                    LumaSettingKind::Toggle(on) => {
                        let hov = cursor.is_some_and(|(mx, my)| ctrl.contains(mx, my));
                        self.draw_toggle(ctrl, palette, if *on { 1.0 } else { 0.0 }, 0.0, if hov { 1.0 } else { 0.0 }, alpha);
                        hits.push(LumaSettingHit {
                            rect: ctrl,
                            item_idx: i,
                            option_idx: 0,
                        });
                    }
                    LumaSettingKind::Segmented { options, selected } => {
                        let refs: Vec<&str> = options.iter().map(String::as_str).collect();
                        let ind = crate::motion::SlideIndicator::new(*selected as f32, 1.0);
                        let seg_rects = self.draw_segmented_control(ctrl, 6.0, &refs, *selected, &ind, palette, alpha);
                        for (oi, sr) in seg_rects.into_iter().enumerate() {
                            hits.push(LumaSettingHit {
                                rect: sr,
                                item_idx: i,
                                option_idx: oi,
                            });
                        }
                    }
                    LumaSettingKind::Action(label) => {
                        let hov = cursor.is_some_and(|(mx, my)| ctrl.contains(mx, my));
                        self.draw_button_rounded(ctrl, 7.0, label, ButtonTone::Secondary, palette, if hov { 1.0 } else { 0.0 }, 0.0, alpha);
                        hits.push(LumaSettingHit {
                            rect: ctrl,
                            item_idx: i,
                            option_idx: 0,
                        });
                    }
                }
            }
            hits
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_grid_and_setting_list_layout_work() {
        let mut grid = LumaCheckGrid::new(
            "处理器相关性",
            vec![("CPU 0".into(), true), ("CPU 1".into(), false), ("CPU 2".into(), true), ("CPU 3".into(), true)],
            2,
        );
        assert!(!grid.all_checked());
        grid.toggle_all();
        assert!(grid.all_checked());
        let b = RectF::new(0.0, 0.0, 320.0, 240.0);
        assert_eq!(grid.hit_test(b, 30.0, 50.0), Some(-1));
        assert_eq!(grid.hit_test(b, 30.0, 82.0), Some(0));

        let kv = LumaKeyValueGrid::new(3, vec![
            LumaKeyValueItem::new("利用率", "24%"),
            LumaKeyValueItem::new("速度", "3.80 GHz"),
            LumaKeyValueItem::new("进程", "186"),
            LumaKeyValueItem::new("线程", "2410"),
        ]);
        assert!(kv.preferred_height() >= 90.0);
    }
}
