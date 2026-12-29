//! 文件打开方式选择器与预览区打开操作。
use crate::{RectF, ScrollBar, ScrollMetrics, TextFieldState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Close, Body, Select(u64), Grid(bool), More, Search, Clear, Pick,
    Confirm(bool), Windows, Refresh, Scroll,
}

#[derive(Debug, Clone, Copy)]
pub struct Row<'a> {
    pub id: u64,
    pub name: &'a str,
    pub search_alias: &'a str,
    pub default: bool,
    pub recommended: bool,
    pub can_remember: bool,
    pub more: bool,
    pub used: bool,
    pub icon: Option<(u32, u32, &'a [u8])>,
}

impl Row<'_> {
    fn matches(&self, needle: &str, expanded: bool) -> bool {
        (self.used || !self.more || expanded) && (needle.is_empty()
            || self.name.to_lowercase().contains(needle) || self.search_alias.to_lowercase().contains(needle))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Chooser {
    pub cursor: usize,
    pub grid: bool,
    pub expanded: bool,
    pub more_loaded: bool,
    pub loading: bool,
    pub picking: bool,
    pub closing: bool,
    pub search: TextFieldState,
    pub message: Option<String>,
    pub scroll: f32,
    target: f32,
    expansion: f32,
    expand_start: Option<std::time::Instant>,
    bar: ScrollBar,
    focus: Option<Action>,
    keyboard: bool,
}

struct Layout {
    panel: RectF,
    view: RectF,
    columns: usize,
    step: f32,
    cells: Vec<(usize, RectF)>,
    groups: Vec<(&'static str, RectF)>,
    more: RectF,
    max: f32,
    offset: f32,
}

impl Layout {
    fn metrics(&self) -> ScrollMetrics {
        ScrollMetrics::vertical(self.view, self.max, self.offset)
    }

    fn clipped(&self, r: RectF) -> Option<RectF> {
        let y = r.y.max(self.view.y);
        let h = r.bottom().min(self.view.bottom()) - y;
        (h > 0.).then(|| RectF::new(r.x, y, r.w, h))
    }
}

impl Chooser {
    fn layout(&self, bounds: RectF, rows: &[Row<'_>], progress: f32) -> Layout {
        let w = (bounds.w - 24.).clamp(0., 572.);
        let limit = (bounds.h - 24.).clamp(0., 572.);
        let step = if self.grid { 66. } else { 46. };
        let columns = if self.grid && w >= 378. { 2 } else { 1 };
        let mut compact = 236.0_f32;
        for history in [true, false] {
            let count = rows.iter().filter(|r| r.used == history && (!r.more || history)).count();
            if count > 0 { compact += 26. + count.div_ceil(columns) as f32 * step; }
        }
        let compact = compact.max(316.).min(limit);
        let t = if !self.expanded { 0. } else if !crate::current_motion_budget().allows_hover_repaint {
            1.
        } else {
            let elapsed = self.expand_start.map_or(1., |at| at.elapsed().as_secs_f32());
            self.expansion.max(1. - (1. - elapsed / 0.18).clamp(0., 1.).powi(3))
        };
        let h = compact + (limit - compact) * t;
        let panel = RectF::new(bounds.x + (bounds.w - w) * 0.5,
            bounds.y + (bounds.h - h) * 0.5 + 8. * (1. - progress.clamp(0., 1.)), w, h);
        let view = RectF::new(panel.x + 16., panel.y + 94., (w - 28.).max(0.), (h - 176.).max(0.));
        let usable = (view.w - 18.).max(0.);
        let cw = (usable + 6.) / columns as f32;
        let needle = self.search.text.trim().to_lowercase();
        let mut cells = Vec::new();
        let mut groups = Vec::new();
        let mut y = view.y;
        for history in [true, false] {
            let mut pos = 0usize;
            for (i, row) in rows.iter().enumerate() {
                if row.used != history || !row.matches(&needle, self.expanded) { continue; }
                if pos == 0 {
                    groups.push((if history { "使用过的应用" } else { "应用列表" }, RectF::new(view.x + 6., y, usable - 6., 26.)));
                    y += 26.;
                }
                let r = RectF::new(view.x + (pos % columns) as f32 * cw, y + (pos / columns) as f32 * step,
                    (cw - 6.).max(0.), step - 4.);
                cells.push((i, r));
                pos += 1;
            }
            y += pos.div_ceil(columns) as f32 * step;
        }
        let mut more = RectF::new(view.x, y + 2., usable, 36.);
        if !self.expanded || !self.more_loaded || cells.is_empty() { y += 42.; }
        let max = (y - view.bottom()).max(0.);
        let offset = self.scroll.clamp(0., max);
        for (_, r) in &mut cells { r.y -= offset; }
        for (_, r) in &mut groups { r.y -= offset; }
        more.y -= offset;
        Layout { panel, view, columns, step, cells, groups, more, max, offset }
    }

    pub fn searching(&self) -> bool { self.expanded && self.search.focused }
    pub fn dragging(&self) -> bool { self.bar.dragging() }
    pub fn current(&self, rows: &[Row<'_>]) -> Option<u64> {
        let row = rows.get(self.cursor)?;
        row.matches(&self.search.text.trim().to_lowercase(), self.expanded).then_some(row.id)
    }

    fn set_focus(&mut self, action: Option<Action>) {
        self.focus = action;
        self.search.set_focused(action == Some(Action::Search));
        if !crate::current_motion_budget().allows_hover_repaint {
            self.search.focus_spring.snap(if self.search.focused { 1. } else { 0. });
        }
    }

    fn scroll_to(&mut self, value: f32, max: f32, instant: bool) {
        self.target = value.clamp(0., max);
        self.scroll = self.scroll.clamp(0., max);
        if instant || !crate::current_motion_budget().allows_hover_repaint { self.scroll = self.target; }
    }

    fn reveal(&mut self, layout: &Layout, instant: bool) {
        let r = if self.focus == Some(Action::More) { layout.more }
            else if let Some((_, r)) = layout.cells.iter().find(|(i, _)| *i == self.cursor) { *r }
            else { self.scroll_to(0., layout.max, true); return; };
        if self.focus != Some(Action::More) && layout.cells.first().is_some_and(|(_, first)| first.y == r.y) {
            self.scroll_to(0., layout.max, instant);
            return;
        }
        let delta = if r.y < layout.view.y { r.y - layout.view.y }
            else { (r.bottom() - layout.view.bottom()).max(0.) };
        self.scroll_to(layout.offset + delta, layout.max, instant);
    }

    pub fn reset_results(&mut self, bounds: RectF, rows: &[Row<'_>]) {
        let layout = self.layout(bounds, rows, 1.);
        self.cursor = layout.cells.first().map_or(usize::MAX, |(i, _)| *i);
        self.scroll_to(0., layout.max, true);
    }

    pub fn apply(&mut self, action: Action, bounds: RectF, rows: &[Row<'_>]) {
        self.keyboard = false;
        match action {
            Action::Select(id) => {
                if let Some(i) = rows.iter().position(|r| r.id == id) {
                    self.cursor = i;
                    self.set_focus(None);
                    self.reveal(&self.layout(bounds, rows, 1.), true);
                }
            }
            Action::Grid(grid) => {
                self.grid = grid;
                self.set_focus(None);
                self.reveal(&self.layout(bounds, rows, 1.), true);
            }
            Action::More => {
                if !self.expanded { self.expand_start = Some(std::time::Instant::now()); }
                self.expanded = true;
                self.set_focus(Some(Action::Search));
                let layout = self.layout(bounds, rows, 1.);
                self.scroll_to(layout.offset, layout.max, true);
            }
            Action::Search => self.set_focus(Some(Action::Search)),
            Action::Clear => {
                self.search.clear();
                self.set_focus(Some(Action::Search));
                self.reset_results(bounds, rows);
            }
            _ => {}
        }
    }

    pub fn input(&mut self, text: &str, bounds: RectF, rows: &[Row<'_>]) {
        if self.picking || self.closing || text.chars().all(char::is_control) { return; }
        if !self.expanded {
            if text.trim().is_empty() { return; }
            self.expand_start = Some(std::time::Instant::now());
            self.expanded = true;
        }
        self.set_focus(Some(Action::Search));
        self.search.insert_str(text);
        self.reset_results(bounds, rows);
    }

    pub fn wheel(&mut self, bounds: RectF, rows: &[Row<'_>], delta: f32) {
        if self.dragging() || !delta.is_finite() { return; }
        let layout = self.layout(bounds, rows, 1.);
        self.scroll_to(self.target.clamp(0., layout.max) - delta / 120. * layout.step * 2., layout.max, false);
    }

    pub fn press_scroll(&mut self, bounds: RectF, rows: &[Row<'_>], x: f32, y: f32) -> bool {
        let layout = self.layout(bounds, rows, 1.);
        let Some(value) = self.bar.press(layout.metrics(), x, y) else { return false; };
        self.scroll_to(value, layout.max, true);
        self.keyboard = false;
        true
    }

    pub fn pointer(&mut self, bounds: RectF, rows: &[Row<'_>], x: f32, y: f32) -> bool {
        let layout = self.layout(bounds, rows, 1.);
        let was = self.bar.is_hovered();
        if let Some(value) = self.bar.move_to(layout.metrics(), x, y) {
            self.scroll_to(value, layout.max, true);
        }
        self.dragging() || was != self.bar.is_hovered()
    }

    pub fn release(&mut self) { self.bar.release(); }
    pub fn leave(&mut self) { self.bar.leave(); }
    pub fn is_animating(&self) -> bool {
        (self.expanded && self.expansion < 1.) || self.scroll != self.target || self.bar.is_animating() || self.search.is_animating()
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let changed = self.scroll != self.target;
        let animated = crate::current_motion_budget().allows_hover_repaint;
        let opening = self.expanded && self.expansion < 1.;
        if opening {
            self.expansion += (1. - self.expansion) * (1. - (-26. * dt.max(0.)).exp());
            if !animated || self.expansion > 0.995 { self.expansion = 1.; }
        }
        if changed {
            self.scroll += (self.target - self.scroll) * (1. - (-22. * dt.max(0.)).exp());
            if !animated || (self.target - self.scroll).abs() < 0.25 { self.scroll = self.target; }
        }
        self.bar.tick(dt) | self.search.tick(dt) | changed | opening
    }

    pub fn key(&mut self, code: u16, shift: bool, bounds: RectF, rows: &[Row<'_>]) -> Option<Action> {
        use Action::*;
        if self.picking || self.closing { return None; }
        self.keyboard = true;
        if code == 0x1b { return Some(Close); }
        if code == 0x74 { return Some(Refresh); }
        let layout = self.layout(bounds, rows, 1.);
        if code == 9 {
            let mut stops = Vec::new();
            if self.expanded { stops.push(Some(Search)); }
            stops.extend([Some(Grid(false)), Some(Grid(true))]);
            if !layout.cells.is_empty() { stops.push(None); }
            if !self.expanded { stops.push(Some(More)); }
            stops.push(Some(Pick));
            if self.current(rows).is_some() {
                stops.push(Some(Confirm(false)));
                if rows[self.cursor].can_remember { stops.push(Some(Confirm(true))); }
            }
            stops.push(Some(Close));
            let i = stops.iter().position(|&s| s == self.focus).unwrap_or(stops.len() - 1);
            self.set_focus(stops[(i + if shift { stops.len() - 1 } else { 1 }) % stops.len()]);
            if self.focus.is_none() || self.focus == Some(More) { self.reveal(&layout, false); }
            return None;
        }
        if self.searching() {
            match code {
                8 | 0x2e => {
                    if code == 8 { self.search.backspace(); } else { self.search.delete_forward(); }
                    self.reset_results(bounds, rows);
                    return None;
                }
                0x25 => { self.search.move_left(shift); return None; }
                0x27 => { self.search.move_right(shift); return None; }
                0x24 => { self.search.move_home(shift); return None; }
                0x23 => { self.search.move_end(shift); return None; }
                0x28 => { self.set_focus(None); self.reveal(&layout, false); return None; }
                _ => {}
            }
        }
        if code == 13 || (code == 32 && !self.searching()) {
            return match self.focus {
                Some(Search) | None => self.current(rows).map(|_| Confirm(false)),
                other => other,
            };
        }
        if let Some(Grid(_)) = self.focus && matches!(code, 0x25 | 0x27) {
            return Some(Grid(code == 0x27));
        }
        let n = layout.cells.len();
        if n == 0 { return None; }
        let pos = layout.cells.iter().position(|(i, _)| *i == self.cursor).unwrap_or(0);
        let page = (layout.view.h / layout.step).floor().max(1.) as usize * layout.columns;
        let vertical = |down: bool| {
            let here = layout.cells[pos].1;
            let adjacent = if down {
                layout.cells.iter().find(|(_, r)| r.y > here.y)
            } else {
                layout.cells.iter().rev().find(|(_, r)| r.y < here.y)
            }?;
            layout.cells.iter().enumerate().filter(|(_, (_, r))| r.y == adjacent.1.y)
                .min_by(|(_, (_, a)), (_, (_, b))| (a.x - here.x).abs().total_cmp(&(b.x - here.x).abs()))
                .map(|(i, _)| i)
        };
        let next = match code {
            0x24 => 0,
            0x23 => n - 1,
            0x21 => pos.saturating_sub(page),
            0x22 => (pos + page).min(n - 1),
            0x25 => pos.saturating_sub(1),
            0x27 => (pos + 1).min(n - 1),
            0x26 if self.focus == Some(More) => n - 1,
            0x26 => vertical(false).unwrap_or(pos),
            0x28 if vertical(true).is_none() && !self.expanded => {
                self.set_focus(Some(More));
                self.reveal(&layout, false);
                return None;
            }
            0x28 => vertical(true).unwrap_or(pos),
            _ => return None,
        };
        self.cursor = layout.cells[next].0;
        self.set_focus(None);
        self.reveal(&layout, false);
        None
    }
}

pub fn preview_actions(rect: RectF) -> [RectF; 2] {
    let w = (rect.w - 8.).max(0.) * 0.5;
    [RectF::new(rect.x, rect.y, w, rect.h), RectF::new(rect.x + w + 8., rect.y, w, rect.h)]
}

#[cfg(windows)]
impl crate::LumaCanvas {
    /// 列表保留类型，窄列只用图标提示云状态，避免截断状态文字。
    pub fn draw_document_type_cell(&self, rect: RectF, kind: &str, status: &str,
        icon: crate::LumaIcon, p: &crate::LumaPalette) {
        use crate::TextStyle::Caption;
        if rect.w < 16. { return; }
        let inset = if rect.w < 80. { 2. } else { 8. };
        let gap = if rect.w < 80. { 17. } else { 20. };
        self.draw_luma_icon(icon, rect.x + inset + 7., rect.y + rect.h * 0.5, 14., p.accent);
        let available = rect.w - inset - gap - 3.;
        if available < 12. { return; }
        let text = RectF::new(rect.x + inset + gap, rect.y, available, rect.h);
        if available >= 72. {
            let combined = format!("{kind} · {status}");
            if self.measure_text_width(&combined, Caption).ceil() + 2. <= available {
                self.draw_text_vcenter(&combined, text, Caption, p.text_secondary);
                return;
            }
        }
        if self.measure_text_width(kind, Caption).ceil() <= available {
            self.draw_text_vcenter(kind, text, Caption, p.text_secondary);
        } else {
            let mut short = String::with_capacity(32);
            for c in kind.chars().take(32) {
                short.push(c);
                short.push('…');
                let fits = self.measure_text_width(&short, Caption).ceil() <= available;
                short.pop();
                if !fits { short.pop(); break; }
            }
            short.push('…');
            self.draw_text_vcenter(&short, text, Caption, p.text_secondary);
        }
    }

    /// 窄窗先保留云状态，文件类型使用余下的宽度。
    pub fn draw_document_availability(&self, rect: RectF, kind: &str, status: &str,
        icon: crate::LumaIcon, p: &crate::LumaPalette) {
        use crate::TextStyle::Caption;
        let width = (self.measure_text_width(status, Caption).ceil() + 24.).min(rect.w);
        let left = (rect.w - width - 8.).max(0.);
        let mut x = rect.x;
        if left >= 48. {
            self.draw_text_vcenter(kind, RectF::new(x, rect.y, left, rect.h), Caption, p.text_secondary);
            x += left + 8.;
        }
        self.draw_luma_icon(icon, x + 8., rect.y + rect.h * 0.5, 17., p.accent);
        self.draw_text_vcenter(status, RectF::new(x + 21., rect.y, (width - 21.).max(0.), rect.h), Caption, p.text_primary);
    }

    pub fn draw_document_actions(&self, rect: RectF, p: &crate::LumaPalette,
        interaction: impl Fn(RectF) -> (f32, bool)) -> [RectF; 2] {
        let areas = preview_actions(rect);
        for (i, r) in areas.iter().copied().enumerate() {
            let (hover, down) = interaction(r);
            self.draw_button(r, ["打开", "打开方式…"][i],
                [crate::ButtonTone::Tinted, crate::ButtonTone::Secondary][i], p, hover, down as u8 as f32, 1.);
        }
        areas
    }

    pub fn draw_open_with(&self, bounds: RectF, chooser: &Chooser, file: &str, ext: &str,
        rows: &[Row<'_>], stale: bool, progress: f32, p: &crate::LumaPalette,
        interaction: impl Fn(RectF) -> (f32, bool)) -> Vec<(RectF, Action)> {
        use windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS;
        let t = progress.clamp(0., 1.);
        if t <= 0.001 { return vec![(bounds, Action::Body)]; }
        let layer = self.clip_layer.as_ref().filter(|_| t < 0.999);
        if let Some(layer) = layer {
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: bounds.to_d2d(), opacity: t, ..Default::default()
            };
            unsafe { self.target.PushLayer(&params, layer); }
        }
        let hits = self.draw_open_with_content(bounds, chooser, file, ext, rows, stale, t, p, interaction);
        if layer.is_some() { unsafe { self.target.PopLayer(); } }
        if chooser.closing { vec![(bounds, Action::Body)] } else { hits }
    }

    fn draw_open_with_content(&self, bounds: RectF, chooser: &Chooser, file: &str, ext: &str,
        rows: &[Row<'_>], stale: bool, progress: f32, p: &crate::LumaPalette,
        interaction: impl Fn(RectF) -> (f32, bool)) -> Vec<(RectF, Action)> {
        use crate::{ButtonTone as B, TextStyle as T};
        use Action::*;
        let layout = chooser.layout(bounds, rows, progress);
        let panel = layout.panel;
        let view = layout.view;
        let mut hits = vec![(bounds, Close), (panel, Body)];
        self.fill_rounded(bounds, 0., crate::Rgba::new(0., 0., 0., 0.43));
        self.fill_rounded(panel, 16., p.window_bg.with_alpha(1.));
        self.stroke_rounded(panel, 16., 1., p.card_border);
        let x = panel.x + 18.;
        let w = (panel.w - 36.).max(0.);
        let ext = ext.trim_start_matches('.');
        let subject = if ext.is_empty() || (!file.is_empty() && file.chars().count() <= 24) { file.to_string() } else { format!(".{ext} 文件") };
        self.draw_text_vcenter(&format!("选择用于打开 {subject} 的应用"), RectF::new(x, panel.y + 10., w, 32.), T::Heading, p.text_primary);
        if panel.h < 240. || w < 352. {
            self.draw_text_vcenter("请扩大窗口，或按 Esc 关闭", RectF::new(x, panel.y + 54., w, 30.), T::Body, p.text_secondary);
            return hits;
        }
        let ring = |r: RectF| self.stroke_rounded(r.inset(1., 1.), 7., 1.5, p.accent);
        let button = |r: RectF, label: &str, tone, action, enabled: bool, hit: RectF, hits: &mut Vec<(RectF, Action)>| {
            let enabled = enabled && !chooser.picking;
            let (hot, down) = if enabled { interaction(hit) } else { (0., false) };
            self.draw_button_rounded(r, 8., label, tone, p, hot, down as u8 as f32, if enabled { 1. } else { 0.4 });
            if enabled {
                hits.push((hit, action));
                if chooser.keyboard && chooser.focus == Some(action) { ring(r); }
            }
        };
        let y = panel.y + 50.;
        if chooser.expanded {
            let sw = w - 126. - if chooser.search.text.is_empty() { 0. } else { 36. };
            let r = RectF::new(x, y, sw, 32.);
            self.draw_text_field_state(r, 8., &chooser.search, "搜索应用名称", true, p, 1.);
            hits.push((r, Search));
            if !chooser.search.text.is_empty() {
                let clear = RectF::new(r.right() + 4., y, 32., 32.);
                button(clear, "×", B::Ghost, Clear, true, clear, &mut hits);
            }
        } else {
            let r = RectF::new(x, y, w - 126., 32.);
            self.draw_text_field_state(r, 8., &chooser.search, "直接输入应用名称或程序名", true, p, 1.);
            if !chooser.picking { hits.push((r, More)); }
        }
        for (i, label) in ["列表", "图标"].iter().enumerate() {
            let r = RectF::new(x + w - 116. + i as f32 * 60., y, 56., 32.);
            button(r, label, if chooser.grid == (i == 1) { B::Tinted } else { B::Ghost }, Grid(i == 1), true, r, &mut hits);
        }
        self.push_clip(view);
        for &(title, r) in &layout.groups {
            if layout.clipped(r).is_some() { self.draw_text_vcenter(title, r, T::Caption, p.text_secondary); }
        }
        for &(idx, cell) in &layout.cells {
            let Some(hit) = layout.clipped(cell) else { continue };
            let app = &rows[idx];
            let enabled = !stale && !chooser.picking;
            let (hot, down) = if enabled { interaction(hit) } else { (0., false) };
            let selected = chooser.cursor == idx && enabled;
            let r = cell.translate(0., if down { 1. } else { 0. });
            if hot > 0.005 || selected || down {
                let amount = if selected { 1. } else { 0.45 * hot } + if down { 0.35 } else { 0. };
                self.fill_rounded(r, 9., p.accent_soft.mul_alpha(amount));
            }
            if enabled {
                self.draw_file_reveal(r, 9., p, hot, 1.);
                if selected && chooser.keyboard && chooser.focus.is_none() { ring(r); }
                hits.push((hit, Select(app.id)));
            }
            let side = if chooser.grid { 38. } else { 28. };
            let icon = RectF::new((r.x + 10.).round(), (r.y + (r.h - side) * 0.5).round(), side, side);
            let bitmap = app.icon.and_then(|(iw, ih, data)| {
                if !(1..=512).contains(&iw) || !(1..=512).contains(&ih) { return None; }
                let key = format!("\0open-with:{}", app.id);
                let mut cache = self.icon_cache.borrow_mut();
                if let Some(b) = cache.get(&key) { return b.clone(); }
                let b = self.create_bitmap_from_bgra(iw, ih, data);
                if cache.len() > 384 { cache.retain(|key, _| !key.starts_with("\0open-with:")); }
                cache.insert(key, b.clone());
                b
            });
            if let Some(bmp) = bitmap {
                self.draw_bitmap(&bmp, icon, if enabled { 1. } else { 0.45 });
            } else {
                self.draw_luma_icon(crate::LumaIcon::ViewGrid, icon.x + side * 0.5, icon.y + side * 0.5,
                    side * 0.8, p.text_secondary);
            }
            let tx = icon.right() + 12.;
            let badge = if app.default { "系统默认" } else if app.recommended { "推荐" } else { "" };
            let bw = if badge.is_empty() || chooser.grid { 0. } else { 64. };
            let label = RectF::new(tx, r.y, (r.right() - tx - 8. - bw).max(0.), r.h);
            self.push_clip(label);
            let shift = if chooser.grid && !badge.is_empty() { -9. } else { 0. };
            self.draw_text_vcenter(app.name, label.translate(0., shift), if selected { T::BodyBold } else { T::Body },
                if enabled { p.text_primary } else { p.text_muted });
            let badge_color = if app.default && enabled { p.accent } else { p.text_secondary };
            if shift != 0. { self.draw_text_vcenter(badge, label.translate(0., 11.), T::Caption, badge_color); }
            self.pop_clip();
            if bw > 0. {
                self.draw_text_vcenter(badge, RectF::new(label.right() + 6., r.y, bw, r.h), T::Caption, badge_color);
            }
        }
        if let Some(hit) = layout.clipped(layout.more) {
            let r = layout.more;
            if !chooser.expanded {
                button(r, "更多应用", B::Ghost, More, true, hit, &mut hits);
            } else if chooser.loading || !chooser.more_loaded {
                if chooser.loading {
                    self.draw_text_vcenter("正在查找应用…", r, T::Caption, p.text_secondary);
                } else {
                    button(r, "重新查找应用", B::Ghost, More, true, hit, &mut hits);
                }
            } else if layout.cells.is_empty() {
                self.draw_text_centered("没有匹配的应用", r, T::Body, p.text_secondary);
            }
        }
        self.pop_clip();
        let metrics = layout.metrics();
        if metrics.is_scrollable() {
            chooser.bar.draw_styled(self, metrics, p.text_muted, p.text_primary, 1.);
            hits.push((metrics.hit_rect(), Scroll));
        }
        let line = RectF::new(x, panel.bottom() - 80., w, 22.);
        let current = chooser.current(rows).and_then(|_| rows.get(chooser.cursor)).filter(|_| !stale);
        let can_remember = current.is_some_and(|a| a.can_remember);
        if stale {
            button(line, "列表已过期，重新加载", B::Tinted, Refresh, true, line, &mut hits);
        } else {
            let message = if chooser.picking { "正在选择应用…" }
                else if let Some(text) = &chooser.message { text }
                else if can_remember { "“始终使用”仅在 Luma 中生效，不更改 Windows 默认应用" }
                else if current.is_some() { "此应用仅支持打开一次" }
                else { "选择一个应用以继续" };
            self.draw_text_vcenter(message, line, T::Caption, p.text_secondary);
        }
        let bw = ((w - 156.) / 3.).clamp(64., 94.);
        let mut left = x;
        let widths = [w - bw * 3. - 24., bw, bw, bw];
        for (i, (title, action, tone, enabled)) in [
            ("电脑上选择应用", Pick, B::Secondary, true),
            ("仅此一次", Confirm(false), B::Primary, current.is_some()),
            ("始终使用", Confirm(true), B::Tinted, can_remember),
            ("取消", Close, B::Secondary, true),
        ].into_iter().enumerate() {
            let r = RectF::new(left, panel.bottom() - 50., widths[i], 34.);
            button(r, title, tone, action, enabled, r, &mut hits);
            left = r.right() + 8.;
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64) -> Row<'static> {
        Row { id, name: "记事本", search_alias: "notepad.exe", recommended: false,
            default: false, used: false, more: false, can_remember: true, icon: None }
    }

    fn viewport() -> RectF { RectF::new(0., 0., 900., 660.) }

    #[test]
    fn open_with_short_list_expands_without_clipping_the_footer() {
        let mut c = Chooser::default();
        let rows = [row(1)];
        let b = viewport();
        let initial = c.layout(b, &rows, 1.);
        assert!(initial.panel.h < 340.);
        assert!(initial.more.bottom() <= initial.view.bottom());
        c.apply(Action::More, b, &rows);
        for _ in 0..30 { c.tick(0.016); }
        assert_eq!(c.layout(b, &rows, 1.).panel.h, 572.);
    }

    #[test]
    fn document_chooser_does_not_implicitly_remember() {
        let mut c = Chooser::default();
        let b = viewport();
        let rows = [row(1), row(2)];
        c.apply(Action::Select(2), b, &rows);
        assert_eq!(c.current(&rows), Some(2));
        assert_eq!(c.key(13, false, b, &rows), Some(Action::Confirm(false)));
        assert_eq!(c.key(0x1b, false, b, &rows), Some(Action::Close));
        assert_eq!(c.key(13, false, b, &[]), None);
        for _ in 0..4 { c.key(9, false, b, &rows); }
        assert_eq!(c.key(13, false, b, &rows), Some(Action::Confirm(true)));
    }

    #[test]
    fn open_with_search_keeps_first_input_and_matches_later_exe_aliases() {
        let mut c = Chooser::default();
        let b = viewport();
        c.input("NOTE", b, &[]);
        assert!(c.expanded && c.searching());
        assert_eq!(c.search.text, "NOTE");
        assert_eq!(c.current(&[]), None);
        let rows = [Row { more: true, ..row(3) }];
        c.reset_results(b, &rows);
        assert_eq!(c.current(&rows), Some(3));
        c.input("no match", b, &rows);
        assert_eq!(c.key(13, false, b, &rows), None);
        c.apply(Action::Clear, b, &rows);
        c.input("记事", b, &rows);
        assert_eq!(c.current(&rows), Some(3));
    }

    #[test]
    fn open_with_grid_navigates_ragged_groups_and_omits_empty_history() {
        let b = viewport();
        let mut c = Chooser::default();
        let mut rows = [row(1), row(2), row(3)];
        assert_eq!(c.layout(b, &rows, 1.).groups.len(), 1);
        rows[0].used = true;
        c.apply(Action::Grid(true), b, &rows);
        let layout = c.layout(b, &rows, 1.);
        assert_eq!(layout.groups.len(), 2);
        assert_eq!(layout.cells[1].1.y, layout.cells[2].1.y);
        c.key(0x28, false, b, &rows);
        assert_eq!(c.current(&rows), Some(2));
        c.key(0x27, false, b, &rows);
        assert_eq!(c.current(&rows), Some(3));
        c.key(0x26, false, b, &rows);
        assert_eq!(c.current(&rows), Some(1));
    }

    #[test]
    fn open_with_wheel_and_thumb_scroll_independently_of_selection() {
        let b = viewport();
        let rows: Vec<_> = (1..=60).map(row).collect();
        for grid in [false, true] {
            let mut c = Chooser::default();
            c.apply(Action::Grid(grid), b, &rows);
            let layout = c.layout(b, &rows, 1.);
            assert!(layout.max > 0.);
            c.wheel(b, &rows, -120.);
            for _ in 0..50 { c.tick(0.016); }
            assert!(c.scroll > 0.);
            assert_eq!(c.current(&rows), Some(1));
            let rail = layout.metrics().hit_rect();
            assert!(c.press_scroll(b, &rows, rail.x + 5., rail.y + 10.));
            c.pointer(b, &rows, rail.x, rail.bottom() + 90.);
            assert_eq!(c.scroll, layout.max);
            c.release();
            assert!(!c.dragging());
            c.key(0x24, false, b, &rows);
            for _ in 0..50 { c.tick(0.016); }
            assert_eq!(c.scroll, 0.);
            assert!(c.layout(b, &rows, 1.).clipped(layout.more).is_none());
        }
    }
}
