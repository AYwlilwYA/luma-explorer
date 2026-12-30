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
    pub section: String,
    pub icon: crate::LumaIcon,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: LumaSettingKind,
}

impl LumaSettingItem {
    pub fn decorated(mut self, section: &str, icon: crate::LumaIcon) -> Self {
        self.section = section.to_owned();
        self.icon = icon;
        self
    }

    fn index(&self) -> usize {
        match self.kind {
            LumaSettingKind::Segmented { selected, .. } => selected,
            LumaSettingKind::Toggle(on) => on as usize,
            _ => 0,
        }
    }

    pub fn toggle(id: impl Into<String>, title: impl Into<String>, subtitle: impl Into<String>, on: bool) -> Self {
        Self {
            section: String::new(), icon: crate::LumaIcon::Settings,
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
            section: String::new(), icon: crate::LumaIcon::Settings,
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
            section: String::new(), icon: crate::LumaIcon::Settings,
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

#[derive(Debug, Clone)]
struct RowMotion {
    indicator: crate::SlideIndicator,
    toggle: crate::ToggleSpring,
    hover: crate::SpringValue,
    press: crate::SpringValue,
}

#[derive(Debug, Clone, Default)]
pub struct LumaSettingList {
    pub items: Vec<LumaSettingItem>,
    rows: Vec<RowMotion>,
    scroll: crate::SpringScroll,
    bar: crate::ScrollBar,
    viewport: RectF,
    focus: Option<usize>,
}

impl LumaSettingList {
    pub fn new(items: Vec<LumaSettingItem>) -> Self {
        let rows = items.iter().map(|item| RowMotion {
            indicator: crate::SlideIndicator::new(item.index() as f32, 1.),
            toggle: crate::ToggleSpring::new(item.index() != 0),
            hover: crate::SpringValue::snappy(0.),
            press: crate::SpringValue::snappy(0.),
        }).collect();
        Self { items, rows, ..Self::default() }
    }

    pub fn sync(&mut self, other: Self) {
        if !self.items.iter().map(|r| &r.id).eq(other.items.iter().map(|r| &r.id)) {
            *self = other;
            return;
        }
        self.items = other.items;
        for (row, item) in self.rows.iter_mut().zip(&self.items) {
            row.indicator.set_target(item.index() as f32, 1.);
            row.toggle.sync(item.index() != 0);
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.scroll.tick(dt) | self.bar.tick(dt);
        for r in &mut self.rows {
            active |= r.hover.step(dt) | r.press.step(dt) | r.indicator.tick(dt) | r.toggle.tick(dt);
        }
        active
    }

    pub fn animating(&self) -> bool {
        self.scroll.is_animating() || self.bar.is_animating() || self.rows.iter().any(|r|
            !r.hover.is_settled() || !r.press.is_settled() || r.indicator.is_animating() || !r.toggle.thumb.is_settled())
    }

    fn layout(&self, bounds: RectF) -> (Vec<RectF>, f32) {
        let width = (bounds.w - 32.).clamp(1., 924.);
        let x = bounds.x + (bounds.w - width) * 0.5;
        let mut y = 4.;
        let mut rows = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if !item.section.is_empty() { y += if i == 0 { 34. } else { 46. }; }
            let stacked = matches!(item.kind, LumaSettingKind::Segmented { .. }) && width < 594.;
            let h = if stacked { 110. } else { 72. };
            rows.push(RectF::new(x, bounds.y + y - self.scroll.offset(), width, h));
            y += h + 4.;
        }
        (rows, y + 8.)
    }

    fn metrics(&self) -> crate::ScrollMetrics {
        crate::ScrollMetrics::vertical(self.viewport, self.scroll.max_scroll, self.scroll.offset())
    }

    pub fn wheel(&mut self, delta: f32) -> bool {
        let old = self.scroll.target();
        self.scroll.scroll_by(-delta);
        old != self.scroll.target()
    }

    pub fn pointer(&mut self, pos: Option<(f32, f32)>, down: bool) -> bool {
        let m = self.metrics();
        let Some((x,y)) = pos else { self.bar.leave(); return false };
        if down { self.focus = None; }
        let offset = if down { self.bar.press(m,x,y) } else { self.bar.move_to(m,x,y) };
        if let Some(s) = offset { self.scroll.jump_to(s); return true; }
        if down {
            let (layout, _) = self.layout(self.viewport);
            for (r, rect) in self.rows.iter_mut().zip(layout) {
                if rect.contains(x,y) && self.viewport.contains(x,y) { r.press.set_target(1.); }
            }
        }
        false
    }

    pub fn release(&mut self) {
        self.bar.release();
        for row in &mut self.rows { row.press.set_target(0.); }
    }

    pub fn move_focus(&mut self, backwards: bool) {
        let n = self.items.len();
        if n == 0 { return; }
        let i = match self.focus {
            Some(i) if backwards => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if backwards => n - 1,
            None => 0,
        };
        self.focus = Some(i);
        let rect = self.layout(self.viewport).0[i];
        let delta = (rect.y - self.viewport.y - 4.).min(0.) + (rect.bottom() + 4. - self.viewport.bottom()).max(0.);
        self.scroll.jump_to(self.scroll.offset() + delta);
    }

    pub fn choose(&mut self, step: i32) -> Option<(usize, usize)> {
        if self.focus.is_none() { self.move_focus(false); }
        let i = self.focus?;
        match &self.items[i].kind {
            LumaSettingKind::Segmented { options, selected } if !options.is_empty() => {
                Some((i, (*selected as i32 + step).clamp(0, options.len() as i32 - 1) as usize))
            }
            _ if step == 0 => Some((i, 0)),
            _ => None,
        }
    }

    pub fn control_rect(&self, row: RectF, kind: &LumaSettingKind) -> RectF {
        match kind {
            LumaSettingKind::Toggle(_) => RectF::new(row.right()-64., row.y+24., 46., 24.),
            LumaSettingKind::Segmented { .. } if row.h > 90. => RectF::new(row.x+14., row.bottom()-45., row.w-28., 34.),
            LumaSettingKind::Segmented { options, .. } => {
                let w = (options.len() as f32 * 82.).min(row.w * 0.53);
                RectF::new(row.right()-w-16., row.y+19., w, 34.)
            }
            LumaSettingKind::Action(_) => RectF::new(row.right()-124., row.y+20., 110., 32.),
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
            &self, bounds: RectF, list: &mut LumaSettingList, cursor: Option<(f32, f32)>,
            palette: &LumaPalette, alpha: f32,
        ) -> Vec<LumaSettingHit> {
            let mut hits = Vec::new();
            list.viewport = bounds;
            let (_, height) = list.layout(bounds);
            list.scroll.set_max_scroll(height - bounds.h);
            let (layout, _) = list.layout(bounds);
            let metrics = list.metrics();
            list.bar.set_hover_from_cursor(metrics, cursor);
            self.push_clip(bounds);
            for (i, item) in list.items.iter().enumerate() {
                let row = layout[i];
                let ctrl = list.control_rect(row, &item.kind);
                let r = &mut list.rows[i];
                let hover = cursor.is_some_and(|(x,y)| bounds.contains(x,y) && row.contains(x,y));
                r.hover.set_target(if hover {1.} else {0.});
                if row.bottom() < bounds.y || row.y - 36. > bounds.bottom() { continue; }
                if !item.section.is_empty() {
                    self.draw_text(&item.section, RectF::new(row.x+8., row.y-32., row.w-16., 26.),
                        TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
                }
                self.draw_flat_feedback(row, 10., palette, crate::flat_app::Feedback::new(r.hover.value, r.press.value), alpha);
                self.draw_borderless_proximity_glow(row, 10., palette, r.hover.value, alpha);
                if list.focus == Some(i) { self.stroke_rounded(row,10.,1.5,palette.accent.mul_alpha(alpha)); }
                self.draw_luma_icon(item.icon, row.x+28., row.y+35., 20., palette.text_secondary.mul_alpha(alpha));
                let right = if row.h > 90. { row.right() } else { ctrl.x };
                let text_w = (right-row.x-64.).max(1.);
                self.draw_text(&item.title, RectF::new(row.x+52., row.y+13., text_w, 21.),
                    TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
                self.draw_text(&item.subtitle, RectF::new(row.x+52., row.y+37., text_w, 19.),
                    TextStyle::Caption, palette.text_muted.mul_alpha(alpha));
                let mut hit = |rect: RectF, option_idx| {
                    let y = rect.y.max(bounds.y);
                    let h = rect.bottom().min(bounds.bottom()) - y;
                    if h > 0. {
                        hits.push(LumaSettingHit { rect: RectF::new(rect.x, y, rect.w, h), item_idx:i, option_idx });
                    }
                };
                match &item.kind {
                    LumaSettingKind::Toggle(_) => {
                        self.draw_toggle(ctrl, palette, r.toggle.raw_value(), r.toggle.stretch(), r.hover.value, alpha);
                        hit(row, 0);
                    }
                    LumaSettingKind::Segmented { options, selected } => {
                        let refs: Vec<_> = options.iter().map(String::as_str).collect();
                        for (oi, rect) in self.draw_segmented_control(ctrl, 7., &refs, *selected, &r.indicator, palette, alpha).into_iter().enumerate() {
                            if cursor.is_some_and(|(x,y)| rect.contains(x,y)) && oi != *selected {
                                self.draw_flat_feedback(rect,6.,palette,crate::flat_app::Feedback::new(r.hover.value,r.press.value),alpha);
                            }
                            hit(rect, oi);
                        }
                    }
                    LumaSettingKind::Action(label) => {
                        self.draw_button_rounded(ctrl, 7., label, ButtonTone::Ghost, palette, r.hover.value, r.press.value, alpha);
                        hit(ctrl, 0);
                    }
                }
            }
            list.bar.draw(self, metrics, palette.text_muted.mul_alpha(alpha));
            self.pop_clip();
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
