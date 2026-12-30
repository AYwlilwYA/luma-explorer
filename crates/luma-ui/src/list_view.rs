//! Unified Schema-Driven Multi-Column Data / Table ListView (`luma-ui::list_view`) —
//! Single Source of Truth shared by `luma-files` (File Manager), `luma-taskmgr` (Task Manager),
//! `luma-settings`, and `luma-ui-studio`.
//!
//! Features:
//! - Arbitrary caller-supplied `Vec<LumaListColumn>` (weights, min width, alignment, sortable)
//! - Typed `ListSortKey` (`Text` / `Number(f64)`) so sizes, PIDs, CPU%, and RAM sort numerically
//! - Optional `pin_top` per row (e.g., folders pinned first in File Manager; flat in Task Manager)
//! - Stable `row.id` selection that survives column re-sorting + Ctrl multi-select
//! - Optional per-cell semantic tone (`Accent` / `Success` / `Warning` / `Danger`)
//! - Inertial `SpringScroll`, gliding hover pill (`SlideIndicator`), and proximity reveal glow

use crate::motion::{SlideIndicator, SpringScroll};
use crate::scrollbar::{LumaScrollBar, ScrollMetrics};
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;

/// Shared visual tokens for ALL multi-column ListViews across the LumaShell suite.
#[derive(Debug, Clone, Copy)]
pub struct LumaListVisualTokens {
    pub bg: Rgba,
    pub header_bg: Rgba,
    pub row_hover: Rgba,
    pub row_selected: Rgba,
    pub row_selected_border: Rgba,
    pub divider: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub row_height: f32,
    pub header_height: f32,
    pub corner_radius: f32,
}

impl LumaListVisualTokens {
    pub fn from_palette(p: &LumaPalette) -> Self {
        Self {
            bg: p.card_bg.mul_alpha(0.75),
            header_bg: p.sidebar_bg.mul_alpha(0.92),
            row_hover: p.card_hover,
            row_selected: p.accent_soft,
            row_selected_border: p.accent.with_alpha(0.45),
            divider: p.divider,
            text_primary: p.text_primary,
            text_secondary: p.text_secondary,
            text_muted: p.text_muted,
            accent: p.accent,
            row_height: 30.0,
            header_height: 28.0,
            corner_radius: 7.0,
        }
    }
}

/// Column definition supplied by any caller (`luma-files`, `luma-taskmgr`, etc.).
#[derive(Debug, Clone)]
pub struct LumaListColumn {
    pub id: String,
    pub title: String,
    pub sub_title: Option<String>,
    /// Relative width share (normalized across all columns automatically).
    pub width_weight: f32,
    /// Explicit pixel width set by user drag-resizing (None = proportional weight).
    pub width_px: Option<f32>,
    pub min_width: f32,
    pub sortable: bool,
    pub align_right: bool,
    pub visible: bool,
    pub resizable: bool,
}

impl LumaListColumn {
    pub fn new(id: impl Into<String>, title: impl Into<String>, width_weight: f32) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            sub_title: None,
            width_weight: width_weight.max(0.05),
            width_px: None,
            min_width: 48.0,
            sortable: true,
            align_right: false,
            visible: true,
            resizable: true,
        }
    }

    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn with_width_px(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px.max(self.min_width));
        self
    }

    pub fn non_resizable(mut self) -> Self {
        self.resizable = false;
        self
    }

    pub fn with_sub_title(mut self, sub: impl Into<String>) -> Self {
        self.sub_title = Some(sub.into());
        self
    }

    pub fn right_aligned(mut self) -> Self {
        self.align_right = true;
        self
    }

    pub fn with_min_width(mut self, min_w: f32) -> Self {
        self.min_width = min_w.max(24.0);
        self
    }

    pub fn unsortable(mut self) -> Self {
        self.sortable = false;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListCellTone {
    Normal,
    Secondary,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone)]
pub enum ListSortKey {
    Text(String),
    Number(f64),
}

/// One cell inside a `LumaListRow`.
#[derive(Debug, Clone)]
pub struct LumaListCell {
    pub text: String,
    pub sort_key: ListSortKey,
    pub tone: ListCellTone,
}

impl LumaListCell {
    pub fn text(s: impl Into<String>) -> Self {
        let s = s.into();
        let key = s.to_lowercase();
        Self {
            text: s,
            sort_key: ListSortKey::Text(key),
            tone: ListCellTone::Normal,
        }
    }

    pub fn number(display: impl Into<String>, value: f64) -> Self {
        Self {
            text: display.into(),
            sort_key: ListSortKey::Number(value),
            tone: ListCellTone::Secondary,
        }
    }

    pub fn with_tone(mut self, tone: ListCellTone) -> Self {
        self.tone = tone;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRowIcon {
    Folder,
    Code,
    Image,
    Archive,
    Document,
    App,
    Service,
    Terminal,
    Leaf,
    User,
    Startup,
}

/// One generic row whose `cells` match `LumaListView::columns` 1-to-1.
#[derive(Debug, Clone)]
pub struct LumaListRow {
    pub id: String,
    pub cells: Vec<LumaListCell>,
    pub icon: Option<ListRowIcon>,
    /// Optional executable or file path for real Windows shell icon extraction & caching.
    pub icon_path: Option<String>,
    /// When `true`, row stays pinned above non-pinned rows during sorting (e.g., folders in File Manager).
    pub pin_top: bool,
    pub indent_level: u8,
    pub expand_state: Option<bool>,
    pub is_group_header: bool,
    pub badge: Option<(String, ListCellTone)>,
}

impl LumaListRow {
    pub fn new(id: impl Into<String>, cells: Vec<LumaListCell>) -> Self {
        Self {
            id: id.into(),
            cells,
            icon: None,
            icon_path: None,
            pin_top: false,
            indent_level: 0,
            expand_state: None,
            is_group_header: false,
            badge: None,
        }
    }

    pub fn with_icon(mut self, icon: ListRowIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_icon_path(mut self, path: impl Into<String>) -> Self {
        let s = path.into();
        if !s.is_empty() {
            self.icon_path = Some(s);
        }
        self
    }

    pub fn with_icon_path_opt(mut self, path: Option<String>) -> Self {
        self.icon_path = path.filter(|s| !s.is_empty());
        self
    }

    pub fn pinned_top(mut self, pin: bool) -> Self {
        self.pin_top = pin;
        self
    }

    pub fn with_indent(mut self, level: u8) -> Self {
        self.indent_level = level;
        self
    }

    pub fn with_expand_state(mut self, expanded: Option<bool>) -> Self {
        self.expand_state = expanded;
        self
    }

    pub fn as_group_header(mut self, is_group: bool) -> Self {
        self.is_group_header = is_group;
        self
    }

    pub fn with_badge(mut self, label: impl Into<String>, tone: ListCellTone) -> Self {
        self.badge = Some((label.into(), tone));
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListViewHitKind {
    ColumnHeaderBar,
    SortColumn(usize),
    ResizeColumn(usize),
    VerticalScrollBar,
    HorizontalScrollBar,
    RowExpand(usize),
    SelectRow(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct ListViewHit {
    pub rect: RectF,
    pub kind: ListViewHitKind,
}

/// Computes pixel widths for arbitrary `columns` inside `total_w`.
/// Hidden columns receive `0.0`; explicitly resized columns use `width_px`;
/// remaining visible columns divide remaining width proportionally by `width_weight`.
pub fn compute_column_widths(columns: &[LumaListColumn], total_w: f32) -> Vec<f32> {
    if columns.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0.0f32; columns.len()];
    let mut fixed_sum = 0.0f32;
    let mut flex_weight_sum = 0.0f32;
    let mut last_flex: Option<usize> = None;
    for (i, c) in columns.iter().enumerate() {
        if !c.visible {
            continue;
        }
        if let Some(px) = c.width_px {
            let w = px.max(c.min_width);
            out[i] = w;
            fixed_sum += w;
        } else {
            flex_weight_sum += c.width_weight.max(0.05);
            last_flex = Some(i);
        }
    }
    if flex_weight_sum > 0.0 {
        let rem_total = (total_w - fixed_sum).max(0.0);
        // 先保留每列下限，再按权重分配余量。过窄时由横滚承接。
        let min_sum:f32=columns.iter().filter(|c|c.visible && c.width_px.is_none()).map(|c|c.min_width).sum();
        let mut extra=(rem_total-min_sum).max(0.);
        for (i,c) in columns.iter().enumerate(){
            if !c.visible || c.width_px.is_some(){continue}
            let weight=c.width_weight.max(0.05);
            let share=if Some(i)==last_flex{extra}else{extra*weight/flex_weight_sum.max(weight)};
            out[i]=c.min_width+share;
            extra=(extra-share).max(0.);
            flex_weight_sum-=weight;
        }
    }
    out
}

/// Stateful, schema-driven multi-column ListView usable by File Manager, Task Manager,
/// Settings, and any future LumaShell app.
#[derive(Debug, Clone)]
pub struct LumaListView {
    pub columns: Vec<LumaListColumn>,
    pub rows: Vec<LumaListRow>,
    pub selected_ids: Vec<String>,
    pub sort_col_idx: Option<usize>,
    pub sort_asc: bool,
    pub hovered_row: Option<usize>,
    pub hover_pill: SlideIndicator,
    pub select_pill: SlideIndicator,
    pub last_selected_idx: Option<usize>,
    pub scroll: SpringScroll,
    pub v_scrollbar: LumaScrollBar,
    pub h_scrollbar: LumaScrollBar,
    pub v_metrics: ScrollMetrics,
    pub h_metrics: ScrollMetrics,
    pub scroll_x: f32,
    pub max_scroll_x: f32,
    pub hbar_rect: RectF,
    pub hbar_drag: Option<(f32, f32, f32)>,
    pub last_total_w: f32,
    pub active_resize: Option<(usize, f32, f32)>,
}

impl Default for LumaListView {
    fn default() -> Self {
        Self::sample_file_manager()
    }
}

impl LumaListView {
    pub fn new(columns: Vec<LumaListColumn>, rows: Vec<LumaListRow>) -> Self {
        let initial_sel = rows.first().map(|r| vec![r.id.clone()]).unwrap_or_default();
        let sort_col = if columns.is_empty() { None } else { Some(0) };
        Self {
            columns,
            rows,
            selected_ids: initial_sel,
            sort_col_idx: sort_col,
            sort_asc: true,
            hovered_row: None,
            hover_pill: SlideIndicator::new(0.0, 28.0),
            select_pill: SlideIndicator::new(0.0, 28.0),
            last_selected_idx: None,
            scroll: SpringScroll::new(),
            v_scrollbar: LumaScrollBar::default(),
            h_scrollbar: LumaScrollBar::default(),
            v_metrics: ScrollMetrics::default(),
            h_metrics: ScrollMetrics::default(),
            scroll_x: 0.0,
            max_scroll_x: 0.0,
            hbar_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            hbar_drag: None,
            last_total_w: 800.0,
            active_resize: None,
        }
    }

    /// Scrolls horizontally by `delta` DIPs (positive scrolls right, negative scrolls left).
    pub fn scroll_x_by(&mut self, delta: f32) -> bool {
        if self.max_scroll_x <= 0.5 {
            self.scroll_x = 0.0;
            return false;
        }
        let next = (self.scroll_x + delta).clamp(0.0, self.max_scroll_x);
        if (next - self.scroll_x).abs() > 0.1 {
            self.scroll_x = next;
            true
        } else {
            false
        }
    }

    /// Begins dragging or jumping on the built-in vertical `LumaScrollBar`.
    pub fn begin_vscroll_drag(&mut self, mx: f32, my: f32) -> bool {
        if !self.v_metrics.is_scrollable() {
            return false;
        }
        let hr = self.v_metrics.hit_rect();
        let px = mx.clamp(hr.x + 1.0, hr.right() - 1.0);
        if let Some(off) = self.v_scrollbar.press(self.v_metrics, px, my) {
            self.scroll.jump_to(off);
            return true;
        }
        false
    }

    pub fn update_vscroll_drag(&mut self, mx: f32, my: f32) -> bool {
        if !self.v_scrollbar.dragging() {
            return false;
        }
        if let Some(off) = self.v_scrollbar.move_to(self.v_metrics, mx, my) {
            self.scroll.jump_to(off);
            return true;
        }
        false
    }

    pub fn end_vscroll_drag(&mut self) -> bool {
        let was = self.v_scrollbar.dragging();
        self.v_scrollbar.release();
        was
    }

    /// Begins dragging or jumping on the built-in horizontal `LumaScrollBar`.
    pub fn begin_hscroll_drag(&mut self, mx: f32) -> bool {
        if self.h_metrics.is_scrollable() {
            let hr = self.h_metrics.hit_rect();
            let py = hr.y + hr.h * 0.5;
            if let Some(off) = self.h_scrollbar.press(self.h_metrics, mx, py) {
                self.scroll_x = off;
                self.hbar_drag = Some((mx, self.scroll_x, 1.0));
                return true;
            }
        }
        if self.max_scroll_x <= 0.5 || self.hbar_rect.w <= 16.0 {
            return false;
        }
        let total_w = self.last_total_w + self.max_scroll_x;
        let ratio = (self.last_total_w / total_w).clamp(0.10, 1.0);
        let track_w = (self.hbar_rect.w - 12.0).max(16.0);
        let thumb_w = (track_w * ratio).max(32.0).min(track_w);
        let span = (track_w - thumb_w).max(1.0);
        let thumb_x = self.hbar_rect.x + 6.0 + (self.scroll_x / self.max_scroll_x).clamp(0.0, 1.0) * span;
        if mx < thumb_x || mx > thumb_x + thumb_w {
            let target_ratio = ((mx - (self.hbar_rect.x + 6.0) - thumb_w * 0.5) / span).clamp(0.0, 1.0);
            self.scroll_x = target_ratio * self.max_scroll_x;
        }
        self.hbar_drag = Some((mx, self.scroll_x, span));
        true
    }

    pub fn update_hscroll_drag(&mut self, mx: f32) -> bool {
        if self.h_scrollbar.dragging() && self.h_metrics.is_scrollable() {
            let hr = self.h_metrics.hit_rect();
            if let Some(off) = self.h_scrollbar.move_to(self.h_metrics, mx, hr.y + hr.h * 0.5) {
                self.scroll_x = off;
                return true;
            }
        }
        let Some((start_mx, start_sx, span)) = self.hbar_drag else {
            return false;
        };
        if self.max_scroll_x <= 0.5 {
            return false;
        }
        let dx = mx - start_mx;
        self.scroll_x = (start_sx + (dx / span) * self.max_scroll_x).clamp(0.0, self.max_scroll_x);
        true
    }

    pub fn end_hscroll_drag(&mut self) -> bool {
        let was_sb = self.h_scrollbar.dragging();
        self.h_scrollbar.release();
        self.hbar_drag.take().is_some() || was_sb
    }

    pub fn pointer_leave(&mut self) {
        self.v_scrollbar.leave();
        self.h_scrollbar.leave();
    }

    /// Toggles visibility of column `col_idx` (guarantees at least one column remains visible).
    pub fn toggle_column_visible(&mut self, col_idx: usize) -> bool {
        if col_idx >= self.columns.len() {
            return false;
        }
        let currently_visible = self.columns[col_idx].visible;
        if currently_visible {
            let visible_count = self.columns.iter().filter(|c| c.visible).count();
            if visible_count <= 1 {
                return false;
            }
        }
        self.columns[col_idx].visible = !currently_visible;
        self.scroll_x = 0.0;
        true
    }

    pub fn set_column_visible(&mut self, col_idx: usize, visible: bool) {
        if col_idx >= self.columns.len() {
            return;
        }
        if !visible && self.columns.iter().filter(|c| c.visible).count() <= 1 && self.columns[col_idx].visible {
            return;
        }
        self.columns[col_idx].visible = visible;
    }

    /// Begins interactive drag-resizing of column `col_idx` at cursor X `start_x`.
    pub fn begin_column_resize(&mut self, col_idx: usize, start_x: f32) {
        if col_idx >= self.columns.len() || !self.columns[col_idx].visible || !self.columns[col_idx].resizable {
            return;
        }
        let widths = compute_column_widths(&self.columns, self.last_total_w.max(200.0));
        for (i, c) in self.columns.iter_mut().enumerate() {
            if c.visible && c.width_px.is_none() {
                c.width_px = Some(widths[i].max(c.min_width));
            }
        }
        let start_w = self.columns[col_idx].width_px.unwrap_or(widths[col_idx]);
        self.active_resize = Some((col_idx, start_x, start_w));
    }

    /// Updates column width while dragging. Returns `true` if a resize is active.
    pub fn update_column_resize(&mut self, cur_x: f32) -> bool {
        let Some((col_idx, start_x, start_w)) = self.active_resize else {
            return false;
        };
        if let Some(col) = self.columns.get_mut(col_idx) {
            col.width_px = Some((start_w + (cur_x - start_x)).clamp(col.min_width, 720.0));
        }
        true
    }

    pub fn end_column_resize(&mut self) -> bool {
        self.active_resize.take().is_some()
    }

    pub fn reset_column_widths(&mut self) {
        for c in &mut self.columns {
            c.width_px = None;
        }
        self.scroll_x = 0.0;
    }

    /// Replaces the entire schema (`columns`) and dataset (`rows`) in place (e.g., switching views).
    pub fn set_schema_and_rows(&mut self, columns: Vec<LumaListColumn>, rows: Vec<LumaListRow>) {
        self.columns = columns;
        self.rows = rows;
        self.selected_ids = self.rows.first().map(|r| vec![r.id.clone()]).unwrap_or_default();
        self.sort_col_idx = if self.columns.is_empty() { None } else { Some(0) };
        self.sort_asc = true;
        self.hovered_row = None;
        self.scroll.jump_to(0.0);
        self.apply_sort();
    }

    /// Preset: File Manager (`名称` / `修改日期` / `类型` / `大小`, folders pinned first).
    pub fn sample_file_manager() -> Self {
        let cols = vec![
            LumaListColumn::new("name", "名称", 0.44),
            LumaListColumn::new("modified", "修改日期", 0.24),
            LumaListColumn::new("kind", "类型", 0.18),
            LumaListColumn::new("size", "大小", 0.14).right_aligned(),
        ];
        let rows = vec![
            LumaListRow::new("crates", vec![
                LumaListCell::text("crates"),
                LumaListCell::text("2026-12-10 23:40").with_tone(ListCellTone::Secondary),
                LumaListCell::text("文件夹").with_tone(ListCellTone::Muted),
                LumaListCell::number("—", 0.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Folder).pinned_top(true),
            LumaListRow::new("apps", vec![
                LumaListCell::text("apps"),
                LumaListCell::text("2026-12-10 23:55").with_tone(ListCellTone::Secondary),
                LumaListCell::text("文件夹").with_tone(ListCellTone::Muted),
                LumaListCell::number("—", 0.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Folder).pinned_top(true),
            LumaListRow::new("Cargo.toml", vec![
                LumaListCell::text("Cargo.toml"),
                LumaListCell::text("2026-12-10 21:12").with_tone(ListCellTone::Secondary),
                LumaListCell::text("TOML 配置").with_tone(ListCellTone::Muted),
                LumaListCell::number("2.4 KB", 2_450.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Code),
            LumaListRow::new("luma-ui-tokens.json", vec![
                LumaListCell::text("luma-ui-tokens.json"),
                LumaListCell::text("2026-12-10 22:08").with_tone(ListCellTone::Secondary),
                LumaListCell::text("JSON 令牌").with_tone(ListCellTone::Muted),
                LumaListCell::number("1.1 KB", 1_120.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Code),
            LumaListRow::new("desktop_wallpaper.png", vec![
                LumaListCell::text("desktop_wallpaper.png"),
                LumaListCell::text("2026-12-09 18:30").with_tone(ListCellTone::Secondary),
                LumaListCell::text("PNG 图像").with_tone(ListCellTone::Muted),
                LumaListCell::number("4.8 MB", 5_033_164.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Image),
            LumaListRow::new("my-shell-stage-k-r190.zip", vec![
                LumaListCell::text("my-shell-stage-k-r190.zip"),
                LumaListCell::text("2026-12-11 00:15").with_tone(ListCellTone::Secondary),
                LumaListCell::text("ZIP 归档").with_tone(ListCellTone::Muted),
                LumaListCell::number("4.6 MB", 4_810_000.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Archive),
            LumaListRow::new("README.md", vec![
                LumaListCell::text("README.md"),
                LumaListCell::text("2026-12-08 14:22").with_tone(ListCellTone::Secondary),
                LumaListCell::text("Markdown").with_tone(ListCellTone::Muted),
                LumaListCell::number("12.8 KB", 13_100.0).with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Document),
        ];
        let mut lv = Self::new(cols, rows);
        lv.apply_sort();
        lv
    }

    /// Preset: Task Manager (`进程名` / `PID` / `CPU` / `内存` / `状态`) — demonstrates
    /// dynamic caller-supplied columns, numeric sorting, and semantic load coloring!
    pub fn sample_task_manager() -> Self {
        let cols = vec![
            LumaListColumn::new("proc", "进程名", 0.36),
            LumaListColumn::new("pid", "PID", 0.14).right_aligned(),
            LumaListColumn::new("cpu", "CPU", 0.16).right_aligned(),
            LumaListColumn::new("mem", "内存", 0.18).right_aligned(),
            LumaListColumn::new("status", "状态", 0.16),
        ];
        let rows = vec![
            LumaListRow::new("shell-host", vec![
                LumaListCell::text("shell-host.exe"),
                LumaListCell::number("4120", 4120.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("0.4%", 0.4).with_tone(ListCellTone::Success),
                LumaListCell::number("38.2 MB", 38.2).with_tone(ListCellTone::Secondary),
                LumaListCell::text("运行中").with_tone(ListCellTone::Success),
            ]).with_icon(ListRowIcon::App),
            LumaListRow::new("luma-files", vec![
                LumaListCell::text("luma-files.exe"),
                LumaListCell::number("8452", 8452.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("1.2%", 1.2).with_tone(ListCellTone::Success),
                LumaListCell::number("52.6 MB", 52.6).with_tone(ListCellTone::Secondary),
                LumaListCell::text("运行中").with_tone(ListCellTone::Success),
            ]).with_icon(ListRowIcon::Folder),
            LumaListRow::new("luma-terminal", vec![
                LumaListCell::text("luma-terminal.exe (16 panes)"),
                LumaListCell::number("10924", 10924.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("0.8%", 0.8).with_tone(ListCellTone::Success),
                LumaListCell::number("64.0 MB", 64.0).with_tone(ListCellTone::Accent),
                LumaListCell::text("单渲染器").with_tone(ListCellTone::Accent),
            ]).with_icon(ListRowIcon::Terminal),
            LumaListRow::new("rustc", vec![
                LumaListCell::text("rustc.exe"),
                LumaListCell::number("15280", 15280.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("68.5%", 68.5).with_tone(ListCellTone::Warning),
                LumaListCell::number("1,240 MB", 1240.0).with_tone(ListCellTone::Warning),
                LumaListCell::text("高负载").with_tone(ListCellTone::Warning),
            ]).with_icon(ListRowIcon::Code),
            LumaListRow::new("chrome", vec![
                LumaListCell::text("chrome.exe"),
                LumaListCell::number("2916", 2916.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("14.3%", 14.3).with_tone(ListCellTone::Secondary),
                LumaListCell::number("2,480 MB", 2480.0).with_tone(ListCellTone::Danger),
                LumaListCell::text("高内存").with_tone(ListCellTone::Danger),
            ]).with_icon(ListRowIcon::App),
            LumaListRow::new("tray-bridge", vec![
                LumaListCell::text("tray-bridge.exe"),
                LumaListCell::number("4188", 4188.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("0.0%", 0.0).with_tone(ListCellTone::Muted),
                LumaListCell::number("6.4 MB", 6.4).with_tone(ListCellTone::Muted),
                LumaListCell::text("空闲休眠").with_tone(ListCellTone::Muted),
            ]).with_icon(ListRowIcon::Service),
        ];
        let mut lv = Self::new(cols, rows);
        lv.sort_col_idx = Some(2); // Sort by CPU descending by default
        lv.sort_asc = false;
        lv.apply_sort();
        lv
    }

    pub fn toggle_sort(&mut self, col_idx: usize) {
        if col_idx >= self.columns.len() || !self.columns[col_idx].sortable {
            return;
        }
        if self.sort_col_idx == Some(col_idx) {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_col_idx = Some(col_idx);
            self.sort_asc = true;
        }
        self.apply_sort();
    }

    pub fn apply_sort(&mut self) {
        let Some(col) = self.sort_col_idx else {
            return;
        };
        let asc = self.sort_asc;
        self.rows.sort_by(|a, b| {
            b.pin_top.cmp(&a.pin_top).then_with(|| {
                let ord = match (a.cells.get(col), b.cells.get(col)) {
                    (Some(ca), Some(cb)) => match (&ca.sort_key, &cb.sort_key) {
                        (ListSortKey::Number(na), ListSortKey::Number(nb)) => {
                            na.partial_cmp(nb).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        (ListSortKey::Text(ta), ListSortKey::Text(tb)) => ta.cmp(tb),
                        (ListSortKey::Text(ta), ListSortKey::Number(_)) => ta.cmp(&cb.text),
                        (ListSortKey::Number(_), ListSortKey::Text(tb)) => ca.text.cmp(tb),
                    },
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                };
                if asc { ord } else { ord.reverse() }
            })
        });
    }

    pub fn select_row(&mut self, idx: usize, toggle_multi: bool) {
        let Some(id) = self.rows.get(idx).map(|r| r.id.clone()) else {
            return;
        };
        if toggle_multi {
            if let Some(pos) = self.selected_ids.iter().position(|s| s == &id) {
                self.selected_ids.remove(pos);
            } else {
                self.selected_ids.push(id);
            }
        } else {
            self.selected_ids.clear();
            self.selected_ids.push(id);
        }
    }

    pub fn is_row_selected(&self, idx: usize) -> bool {
        self.rows
            .get(idx)
            .map(|r| self.selected_ids.iter().any(|s| s == &r.id))
            .unwrap_or(false)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let a = self.hover_pill.tick(dt);
        let b = self.select_pill.tick(dt);
        let c = self.scroll.tick(dt);
        let d = self.v_scrollbar.tick(dt);
        let e = self.h_scrollbar.tick(dt);
        a || b || c || d || e
    }

    pub fn is_animating(&self) -> bool {
        self.hover_pill.is_animating()
            || self.select_pill.is_animating()
            || self.scroll.is_animating()
            || self.v_scrollbar.is_animating()
            || self.h_scrollbar.is_animating()
    }
}


fn char_display_units(ch: char) -> f32 {
    if ch.is_ascii() {
        0.56
    } else {
        1.04
    }
}

fn estimate_text_px(text: &str, font_px: f32) -> f32 {
    text.chars().map(char_display_units).sum::<f32>() * font_px
}

fn visible_row_range(
    row_count: usize,
    row_height: f32,
    scroll_y: f32,
    view_h: f32,
) -> std::ops::Range<usize> {
    if row_count == 0 || row_height <= 0.0 || view_h <= 0.0 {
        return 0..0;
    }
    let first = ((scroll_y - row_height) / row_height).floor().max(0.0) as usize;
    let first = first.min(row_count);
    let last = (((scroll_y + view_h + row_height) / row_height).ceil() as usize + 1).min(row_count);
    if first >= last { first..first } else { first..last }
}

#[cfg(test)]
fn wrap_tooltip_lines(text: &str, max_units: f32, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut units = 0.0f32;
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                units = 0.0;
                if lines.len() >= max_lines {
                    break;
                }
            }
            continue;
        }
        let u = char_display_units(ch);
        if units + u > max_units && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            units = 0.0;
            if lines.len() >= max_lines {
                if let Some(last) = lines.last_mut() {
                    last.push('…');
                }
                return lines;
            }
        }
        cur.push(ch);
        units += u;
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}

// 按实际字宽换行，避免估算宽度与真实字体不一致导致提示文字被裁切。
fn wrap_tooltip_lines_measured(
    text: &str,
    max_width: f32,
    max_lines: usize,
    measure: impl Fn(&str) -> f32,
) -> Vec<String> {
    let max_width = max_width.max(24.0);
    let max_lines = max_lines.max(1);
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut buf = [0u8; 4];
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                if lines.len() >= max_lines {
                    return lines;
                }
            }
            continue;
        }
        let mut candidate = String::with_capacity(cur.len() + 4);
        candidate.push_str(&cur);
        candidate.push(ch);
        if !cur.is_empty() && measure(&candidate) > max_width {
            lines.push(std::mem::take(&mut cur));
            if lines.len() >= max_lines {
                if let Some(last) = lines.last_mut() {
                    last.push('…');
                }
                return lines;
            }
        }
        if cur.is_empty() {
            // 单字符宽度超过上限时仍保留一个字符，避免死循环。
            cur.push(ch);
        } else {
            cur.push(ch);
        }
        let _ = ch.encode_utf8(&mut buf);
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    } else if !cur.is_empty() && !lines.is_empty() {
        if let Some(last) = lines.last_mut() {
            last.push('…');
        }
    }
    lines
}

#[cfg(windows)]
pub mod d2d {
    use super::{
        ListCellTone, ListRowIcon, ListViewHit, ListViewHitKind, LumaListView,
        LumaListVisualTokens, compute_column_widths, visible_row_range,
    };
    use crate::scrollbar::ScrollMetrics;
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    impl LumaCanvas {
        /// Draws any schema-driven `LumaListView` inside `rect` and returns interactive hit regions.
        pub fn draw_list_view(
            &self,
            lv: &mut LumaListView,
            rect: RectF,
            palette: &LumaPalette,
            cursor: Option<(f32, f32)>,
            alpha: f32,
        ) -> Vec<ListViewHit> {
            let mut hits = Vec::new();
            let tokens = LumaListVisualTokens::from_palette(palette);

            self.fill_rounded(rect, tokens.corner_radius + 1.0, tokens.bg.mul_alpha(alpha));
            self.stroke_rounded(rect, tokens.corner_radius + 1.0, 1.0, tokens.divider.mul_alpha(alpha));

            let viewport_w=(rect.w-12.).max(1.);
            lv.last_total_w = viewport_w;
            let col_widths = compute_column_widths(&lv.columns, viewport_w);
            let total_cols_w: f32 = col_widths.iter().sum();
            let max_sx = (total_cols_w - viewport_w).max(0.0);
            lv.max_scroll_x = max_sx;
            lv.scroll_x = lv.scroll_x.clamp(0.0, max_sx);

            let mut col_xs = Vec::with_capacity(col_widths.len());
            let mut acc_x = rect.x - lv.scroll_x;
            for &w in &col_widths {
                col_xs.push(acc_x);
                acc_x += w;
            }

            // Header bar (expands smoothly to 44 DIP when any visible column has a summary sub_title)
            let has_sub = lv.columns.iter().any(|c| c.visible && c.sub_title.is_some());
            let hdr_h = if has_sub { tokens.header_height + 15.0 } else { tokens.header_height };
            let hdr_r = RectF::new(rect.x, rect.y, rect.w, hdr_h);
            self.fill_rounded(hdr_r, tokens.corner_radius, tokens.header_bg.mul_alpha(alpha));
            self.fill_rect(
                RectF::new(rect.x + 6.0, hdr_r.bottom() - 1.0, (rect.w - 12.0).max(0.0), 1.0),
                tokens.divider.mul_alpha(alpha),
            );
            hits.push(ListViewHit { rect: hdr_r, kind: ListViewHitKind::ColumnHeaderBar });

            self.push_clip(hdr_r);
            for (ci, col) in lv.columns.iter().enumerate() {
                if !col.visible || col_widths[ci] <= 0.5 {
                    continue;
                }
                let cx = col_xs[ci];
                let cw = col_widths[ci];
                if cx + cw < rect.x || cx > rect.right() {
                    continue;
                }
                let cr = RectF::new(cx + 2.0, hdr_r.y + 2.0, (cw - 8.0).max(16.0), hdr_r.h - 4.0);
                let grip_r = RectF::new(cx + cw - 5.0, hdr_r.y + 2.0, 9.0, hdr_r.h - 4.0);
                let grip_hov = col.resizable
                    && (lv.active_resize.is_some_and(|(rc, _, _)| rc == ci)
                        || cursor.map(|(mx, my)| grip_r.contains(mx, my)).unwrap_or(false));
                let hov = !grip_hov && col.sortable && cursor.map(|(mx, my)| cr.contains(mx, my)).unwrap_or(false);
                if hov {
                    self.fill_rounded(cr, 5.0, tokens.row_hover.mul_alpha(alpha));
                }
                let active_col = lv.sort_col_idx == Some(ci);
                let col_fg = if active_col { tokens.accent } else { tokens.text_secondary };
                self.draw_text(
                    &col.title,
                    RectF::new(cr.x + 6.0, cr.y + 4.0, (cr.w - 18.0).max(14.0), 16.0),
                    TextStyle::Caption,
                    col_fg.mul_alpha(alpha),
                );
                if let Some(sub) = &col.sub_title {
                    self.draw_text(
                        sub,
                        RectF::new(cr.x + 6.0, cr.y + 20.0, (cr.w - 10.0).max(14.0), 16.0),
                        TextStyle::BodyBold,
                        if active_col { tokens.accent } else { tokens.text_primary }.mul_alpha(alpha),
                    );
                }
                if active_col {
                    let ax = cr.right() - 8.0;
                    let ay = cr.y + 12.0;
                    let dy = if lv.sort_asc { -2.2 } else { 2.2 };
                    self.draw_line(ax - 3.0, ay - dy, ax, ay + dy, 1.5, tokens.accent.mul_alpha(alpha));
                    self.draw_line(ax, ay + dy, ax + 3.0, ay - dy, 1.5, tokens.accent.mul_alpha(alpha));
                }
                // Subtle column separator & resize grip
                let div_col = if grip_hov {
                    tokens.accent.mul_alpha(alpha)
                } else {
                    tokens.divider.mul_alpha(0.75 * alpha)
                };
                self.draw_line(
                    cx + cw - 1.0,
                    hdr_r.y + 6.0,
                    cx + cw - 1.0,
                    hdr_r.bottom() - 6.0,
                    if grip_hov { 2.0 } else { 1.0 },
                    div_col,
                );
                if col.sortable {
                    let hit_cr = RectF::new(cr.x.max(rect.x), cr.y, (cr.right().min(rect.right()) - cr.x.max(rect.x)).max(0.0), cr.h);
                    if hit_cr.w > 2.0 {
                        hits.push(ListViewHit { rect: hit_cr, kind: ListViewHitKind::SortColumn(ci) });
                    }
                }
                if col.resizable {
                    let hit_gr = RectF::new(grip_r.x.max(rect.x), grip_r.y, (grip_r.right().min(rect.right()) - grip_r.x.max(rect.x)).max(0.0), grip_r.h);
                    if hit_gr.w > 2.0 {
                        hits.push(ListViewHit { rect: hit_gr, kind: ListViewHitKind::ResizeColumn(ci) });
                    }
                }
            }
            self.pop_clip();

            // Reserve bottom bar for horizontal scrollbar when columns exceed viewport width
            let has_hbar = max_sx > 1.0;
            let hbar_h = if has_hbar { 18.0 } else { 0.0 };
            let vp = RectF::new(rect.x, hdr_r.bottom(), rect.w, (rect.h - hdr_r.h - hbar_h).max(20.0));
            let content_h = lv.rows.len() as f32 * tokens.row_height + 8.0;
            lv.scroll.set_max_scroll((content_h - vp.h).max(0.0));
            let sy = lv.scroll.offset();
            let mut hover_tip: Option<(String, f32, f32)> = None;

            self.push_clip(vp);

            let mut new_hov: Option<usize> = None;
            if let Some((mx, my)) = cursor && vp.contains(mx, my) {
                let rel_y = my - vp.y + sy - 4.0;
                if rel_y >= 0.0 {
                    let idx = (rel_y / tokens.row_height) as usize;
                    if idx < lv.rows.len() {
                        new_hov = Some(idx);
                    }
                }
            }
            if new_hov != lv.hovered_row {
                if let Some(i) = new_hov {
                    let ty = 4.0 + i as f32 * tokens.row_height;
                    if lv.hovered_row.is_none() {
                        lv.hover_pill.snap(ty, tokens.row_height - 2.0);
                    } else {
                        lv.hover_pill.set_target(ty, tokens.row_height - 2.0);
                    }
                }
                lv.hovered_row = new_hov;
            }

            // Gliding selection pill for single selection
            let single_sel_idx = if lv.selected_ids.len() == 1 {
                let sid = &lv.selected_ids[0];
                lv.rows.iter().position(|r| &r.id == sid)
            } else {
                None
            };
            if single_sel_idx != lv.last_selected_idx {
                if let Some(si) = single_sel_idx {
                    let ty = 4.0 + si as f32 * tokens.row_height;
                    if lv.last_selected_idx.is_none() {
                        lv.select_pill.snap(ty, tokens.row_height - 2.0);
                    } else {
                        lv.select_pill.set_target(ty, tokens.row_height - 2.0);
                    }
                }
                lv.last_selected_idx = single_sel_idx;
            }

            if lv.hovered_row.is_some() {
                let pill_r = RectF::new(
                    vp.x + 6.0,
                    vp.y + lv.hover_pill.pos.value - sy,
                    vp.w - 14.0,
                    tokens.row_height - 2.0,
                );
                self.fill_rounded(pill_r, 6.0, tokens.row_hover.mul_alpha(alpha));
            }

            if single_sel_idx.is_some() {
                let sp_r = RectF::new(
                    vp.x + 6.0,
                    vp.y + lv.select_pill.pos.value - sy,
                    vp.w - 14.0,
                    tokens.row_height - 2.0,
                );
                self.fill_rounded(sp_r, 6.0, tokens.row_selected.mul_alpha(alpha));
                self.stroke_rounded(sp_r, 6.0, 1.0, tokens.row_selected_border.mul_alpha(alpha));
                self.fill_rounded(
                    RectF::new(sp_r.x + 2.0, sp_r.y + 5.0, 3.0, (sp_r.h - 10.0).max(8.0)),
                    1.5,
                    tokens.accent.mul_alpha(alpha),
                );
            }

            for i in visible_row_range(lv.rows.len(), tokens.row_height, sy, vp.h) {
                let row = &lv.rows[i];
                let ry = vp.y + 4.0 + i as f32 * tokens.row_height - sy;
                let rr = RectF::new(vp.x + 6.0, ry, vp.w - 14.0, tokens.row_height - 2.0);
                if rr.bottom() < vp.y || rr.y > vp.bottom() {
                    continue;
                }
                let is_sel = lv.is_row_selected(i);
                if is_sel && single_sel_idx.is_none() {
                    self.fill_rounded(rr, 6.0, tokens.row_selected.mul_alpha(alpha));
                    self.stroke_rounded(rr, 6.0, 1.0, tokens.row_selected_border.mul_alpha(alpha));
                }

                if row.is_group_header && !is_sel {
                    self.fill_rounded(rr, 6.0, tokens.header_bg.mul_alpha(0.55 * alpha));
                }
                self.draw_row_reveal(rr, 6.0, palette, alpha, false);

                let indent_px = (row.indent_level as f32 * 16.0).min(64.0);
                let mut left_pad = 10.0 + indent_px;
                if let Some(expanded) = row.expand_state {
                    let exp_r = RectF::new(rr.x + 2.0 + indent_px, rr.y + 2.0, 20.0, rr.h - 4.0);
                    let ecx = exp_r.x + exp_r.w * 0.5;
                    let ecy = exp_r.y + exp_r.h * 0.5;
                    let angle = if expanded { std::f32::consts::FRAC_PI_2 } else { 0.0 };
                    self.draw_chevron(ecx, ecy, 4.0, angle, 1.5, tokens.text_secondary.mul_alpha(alpha));
                    hits.push(ListViewHit { rect: exp_r, kind: ListViewHitKind::RowExpand(i) });
                    left_pad += 18.0;
                }

                let first_vis_col = lv.columns.iter().position(|c| c.visible).unwrap_or(0);
                let first_col_x = col_xs.get(first_vis_col).copied().unwrap_or(rr.x);
                let mut drew_real_icon = false;
                if let Some(path) = row.icon_path.as_deref() {
                    let icon_r = RectF::new(first_col_x + left_pad, rr.y + (rr.h - 16.0) * 0.5, 16.0, 16.0);
                    if self.draw_file_icon(path, icon_r, alpha) {
                        drew_real_icon = true;
                        left_pad += 22.0;
                    }
                }
                if !drew_real_icon && let Some(icon) = row.icon {
                    let icx = first_col_x + left_pad + 7.0;
                    let icy = rr.y + rr.h * 0.5;
                    match icon {
                        ListRowIcon::Folder => {
                            self.fill_rounded(
                                RectF::new(icx - 7.0, icy - 5.0, 14.0, 10.0),
                                2.5,
                                Rgba::from_u8(251, 191, 36, 255).mul_alpha(alpha * 0.9),
                            );
                        }
                        ListRowIcon::Terminal => {
                            let c = Rgba::from_u8(52, 211, 153, 255).mul_alpha(alpha);
                            self.stroke_rounded(RectF::new(icx - 6.5, icy - 5.5, 13.0, 11.0), 2.0, 1.3, c);
                            self.draw_line(icx - 3.0, icy - 2.0, icx - 0.5, icy, 1.3, c);
                            self.draw_line(icx - 0.5, icy, icx - 3.0, icy + 2.0, 1.3, c);
                        }
                        ListRowIcon::App => {
                            let c = tokens.accent.mul_alpha(alpha);
                            self.fill_rounded(RectF::new(icx - 6.5, icy - 5.5, 13.0, 11.0), 2.5, c.mul_alpha(0.18));
                            self.stroke_rounded(RectF::new(icx - 6.5, icy - 5.5, 13.0, 11.0), 2.5, 1.3, c);
                            self.draw_line(icx - 6.0, icy - 2.0, icx + 6.0, icy - 2.0, 1.2, c);
                        }
                        ListRowIcon::Service => {
                            let c = tokens.text_secondary.mul_alpha(alpha);
                            self.stroke_rounded(RectF::new(icx - 5.5, icy - 5.5, 11.0, 11.0), 5.5, 1.4, c);
                            self.fill_rounded(RectF::new(icx - 2.0, icy - 2.0, 4.0, 4.0), 2.0, c);
                        }
                        ListRowIcon::Leaf => {
                            let c = palette.success.mul_alpha(alpha);
                            self.fill_rounded(RectF::new(icx - 5.5, icy - 4.5, 11.0, 9.0), 4.5, c.mul_alpha(0.25));
                            self.stroke_rounded(RectF::new(icx - 5.5, icy - 4.5, 11.0, 9.0), 4.5, 1.4, c);
                        }
                        ListRowIcon::User => {
                            let c = tokens.accent.mul_alpha(alpha);
                            self.stroke_rounded(RectF::new(icx - 3.5, icy - 6.0, 7.0, 7.0), 3.5, 1.4, c);
                            self.draw_line(icx - 6.0, icy + 5.5, icx + 6.0, icy + 5.5, 1.4, c);
                        }
                        ListRowIcon::Startup => {
                            let c = Rgba::from_u8(56, 189, 248, 255).mul_alpha(alpha);
                            self.draw_line(icx - 5.0, icy + 4.0, icx + 5.0, icy - 4.0, 1.6, c);
                            self.draw_line(icx + 1.0, icy - 4.0, icx + 5.0, icy - 4.0, 1.6, c);
                            self.draw_line(icx + 5.0, icy - 4.0, icx + 5.0, icy, 1.6, c);
                        }
                        other => {
                            let ic_col = match other {
                                ListRowIcon::Code => tokens.accent,
                                ListRowIcon::Image => Rgba::from_u8(167, 139, 250, 255),
                                ListRowIcon::Archive => Rgba::from_u8(52, 211, 153, 255),
                                _ => tokens.text_secondary,
                            };
                            self.stroke_rounded(RectF::new(icx - 5.5, icy - 6.5, 11.0, 13.0), 2.0, 1.4, ic_col.mul_alpha(alpha));
                        }
                    }
                    left_pad += 22.0;
                }

                for (ci, cell) in row.cells.iter().enumerate() {
                    if ci >= col_xs.len() {
                        break;
                    }
                    if !lv.columns[ci].visible || col_widths[ci] <= 0.5 {
                        continue;
                    }
                    let cx = col_xs[ci];
                    let cw = col_widths[ci];
                    if cx + cw < rect.x || cx > rect.right() {
                        continue;
                    }
                    let pad_l = if ci == first_vis_col { left_pad } else { 8.0 };
                    let badge_reserve = if ci == first_vis_col && row.badge.is_some() { 64.0 } else { 0.0 };
                    let fg = match cell.tone {
                        ListCellTone::Normal => if is_sel { tokens.text_primary } else { tokens.text_primary.mul_alpha(0.92) },
                        ListCellTone::Secondary => tokens.text_secondary,
                        ListCellTone::Muted => tokens.text_muted,
                        ListCellTone::Accent => tokens.accent,
                        ListCellTone::Success => palette.success,
                        ListCellTone::Warning => palette.warning,
                        ListCellTone::Danger => palette.danger,
                    };
                    let style = if ci == first_vis_col {
                        if is_sel || row.is_group_header { TextStyle::BodyBold } else { TextStyle::Body }
                    } else {
                        TextStyle::Caption
                    };
                    let ty = if ci == first_vis_col { rr.y + 5.0 } else { rr.y + 6.0 };
                    let avail_w = (cw - pad_l - 8.0 - badge_reserve).max(16.0);
                    let cell_r = RectF::new(cx + pad_l, ty, avail_w, 18.0);
                    self.draw_text(
                        &cell.text,
                        cell_r,
                        style,
                        fg.mul_alpha(alpha),
                    );
                    if let Some((mx, my)) = cursor
                        && vp.contains(mx, my)
                        && mx >= cx.max(rect.x)
                        && mx <= (cx + cw).min(rect.right())
                        && my >= rr.y
                        && my <= rr.bottom()
                        && !cell.text.is_empty()
                        && cell.text != "—"
                    {
                        let font_px = if ci == first_vis_col { 13.0 } else { 11.5 };
                        if super::estimate_text_px(&cell.text, font_px) > avail_w - 2.0 {
                            hover_tip = Some((cell.text.clone(), mx, my));
                        }
                    }
                    if ci == first_vis_col && let Some((badge_txt, badge_tone)) = &row.badge {
                        let bc = match badge_tone {
                            ListCellTone::Success => palette.success,
                            ListCellTone::Warning => palette.warning,
                            ListCellTone::Danger => palette.danger,
                            ListCellTone::Accent => tokens.accent,
                            _ => tokens.text_secondary,
                        };
                        let br = RectF::new((cx + cw - 62.0).max(cx + pad_l + 20.0), rr.y + 5.0, 54.0, 18.0);
                        self.fill_rounded(br, 5.0, bc.mul_alpha(0.16 * alpha));
                        self.draw_text_centered(badge_txt, br, TextStyle::Caption, bc.mul_alpha(alpha));
                    }
                }

                hits.push(ListViewHit { rect: rr, kind: ListViewHitKind::SelectRow(i) });
            }
            let max_sy = (content_h - vp.h).max(0.0);
            if max_sy > 1.0 {
                let v_view = RectF::new(vp.x, vp.y + 4.0, vp.w, (vp.h - 8.0).max(0.0));
                let vm = ScrollMetrics::vertical(v_view, max_sy, sy);
                lv.v_metrics = vm;
                lv.v_scrollbar.set_hover_from_cursor(vm, cursor);
                lv.v_scrollbar.draw_styled(self, vm, tokens.text_muted, tokens.accent, alpha);
                if vm.is_scrollable() {
                    hits.push(ListViewHit { rect: vm.hit_rect(), kind: ListViewHitKind::VerticalScrollBar });
                }
            } else {
                lv.v_metrics = ScrollMetrics::default();
                lv.v_scrollbar.leave();
            }

            self.pop_clip();

            // Built-in horizontal scrollbar using the shared LumaScrollBar control
            if has_hbar {
                let hbar_r = RectF::new(rect.x, vp.bottom(), rect.w, hbar_h);
                lv.hbar_rect = hbar_r;
                self.fill_rect(
                    RectF::new(hbar_r.x + 2.0, hbar_r.y, (hbar_r.w - 4.0).max(0.0), 1.0),
                    tokens.divider.mul_alpha(0.7 * alpha),
                );
                let h_top = (hbar_r.bottom() - 32.0).max(vp.y);
                let h_view = RectF::new(
                    hbar_r.x + 6.0,
                    h_top,
                    (hbar_r.w - 12.0).max(0.0),
                    (hbar_r.bottom() - h_top).max(hbar_h),
                );
                let hm = ScrollMetrics::horizontal(h_view, max_sx, lv.scroll_x);
                lv.h_metrics = hm;
                lv.h_scrollbar.set_hover_from_cursor(hm, cursor);
                lv.h_scrollbar.draw_styled(self, hm, tokens.text_muted, tokens.accent, alpha);
                let hit_r = if hm.is_scrollable() { hm.hit_rect() } else { hbar_r };
                hits.push(ListViewHit { rect: hit_r, kind: ListViewHitKind::HorizontalScrollBar });
            } else {
                lv.hbar_rect = RectF::new(0.0, 0.0, 0.0, 0.0);
                lv.h_metrics = ScrollMetrics::default();
                lv.h_scrollbar.leave();
            }

            // Truncated cell full-text hover tooltip (rendered unclipped above rows)
            if let Some((full_text, mx, my)) = hover_tip
                && lv.active_resize.is_none()
                && lv.hbar_drag.is_none()
            {
                let max_tip_w = (rect.w - 24.0).clamp(140.0, 560.0);
                let measure = |s: &str| self.measure_text_width(s, TextStyle::Caption);
                let lines = super::wrap_tooltip_lines_measured(&full_text, max_tip_w - 28.0, 8, measure);
                if !lines.is_empty() {
                    let max_line_w = lines
                        .iter()
                        .map(|l| measure(l))
                        .fold(0.0f32, f32::max);
                    let tip_w = (max_line_w + 28.0).clamp(120.0, max_tip_w);
                    let line_h = 16.5f32;
                    let tip_h = lines.len() as f32 * line_h + 14.0;
                    let mut tx = mx + 12.0;
                    if tx + tip_w > rect.right() - 8.0 {
                        tx = (rect.right() - tip_w - 8.0).max(rect.x + 8.0);
                    }
                    let mut ty = my + 18.0;
                    if ty + tip_h > rect.bottom() - 8.0 {
                        ty = (my - tip_h - 10.0).max(rect.y + 8.0);
                    }
                    let tip_r = RectF::new(tx, ty, tip_w, tip_h);
                    self.fill_rounded(
                        RectF::new(tip_r.x + 2.0, tip_r.y + 4.0, tip_r.w, tip_r.h),
                        8.0,
                        Rgba::from_u8(0, 0, 0, 95).mul_alpha(alpha),
                    );
                    self.fill_rounded(tip_r, 7.0, palette.window_bg.mul_alpha(0.97 * alpha));
                    self.stroke_rounded(tip_r, 7.0, 1.0, palette.card_border_hover.mul_alpha(0.9 * alpha));
                    for (li, line) in lines.iter().enumerate() {
                        self.draw_text(
                            line,
                            RectF::new(tip_r.x + 12.0, tip_r.y + 7.0 + li as f32 * line_h, (tip_r.w - 24.0).max(16.0), line_h),
                            TextStyle::Caption,
                            palette.text_primary.mul_alpha(alpha),
                        );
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
    fn visible_row_range_only_covers_viewport_rows() {
        let range = visible_row_range(10_000, 28.0, 0.0, 500.0);
        assert!(range.start == 0);
        assert!(range.end <= 22);
        let scrolled = visible_row_range(10_000, 28.0, 28_000.0, 500.0);
        assert!(scrolled.start >= 998);
        assert!(scrolled.end <= 1022);
        assert_eq!(visible_row_range(0, 28.0, 0.0, 500.0), 0..0);
        assert_eq!(visible_row_range(5, 28.0, 9999.0, 500.0), 5..5);
    }

    #[test]
    fn list_view_supports_custom_task_manager_and_file_manager_schemas() {
        let mut fm = LumaListView::sample_file_manager();
        fm.toggle_sort(3); // Size column
        assert!(fm.rows[0].pin_top && fm.rows[1].pin_top);

        let mut tm = LumaListView::sample_task_manager();
        assert_eq!(tm.columns.len(), 5);
        // Default sorted by CPU desc -> rustc (68.5%) is first
        assert_eq!(tm.rows[0].id, "rustc");
        // Sort by Memory (col 3) asc -> tray-bridge (6.4 MB) first, then desc -> chrome (2480 MB) first
        tm.toggle_sort(3);
        assert_eq!(tm.rows[0].id, "tray-bridge");
        tm.toggle_sort(3);
        assert_eq!(tm.rows[0].id, "chrome");
        // Selection by stable row ID survives re-sorting
        tm.select_row(0, false);
        assert!(tm.is_row_selected(0));
        tm.toggle_sort(1); // PID
        assert!(tm.selected_ids.contains(&"chrome".to_string()));
    }

    #[test]
    fn list_view_supports_dynamic_column_visibility_and_resize() {
        let mut tm = LumaListView::sample_task_manager();
        tm.last_total_w = 1000.0;
        assert!(tm.toggle_column_visible(1));
        assert!(!tm.columns[1].visible);
        let widths = compute_column_widths(&tm.columns, 1000.0);
        assert_eq!(widths[1], 0.0);
        assert!(widths[0] > 0.0);

        tm.begin_column_resize(0, 200.0);
        assert!(tm.update_column_resize(260.0));
        assert!(tm.end_column_resize());
        assert!(tm.columns[0].width_px.unwrap() >= widths[0] + 59.0);

        tm.max_scroll_x = 400.0;
        assert!(tm.scroll_x_by(120.0));
        assert_eq!(tm.scroll_x, 120.0);
        let wrapped = wrap_tooltip_lines("C:\\Program Files\\VeryLongAppPath\\bin\\worker.exe --flag-one --flag-two --flag-three", 30.0, 4);
        assert!(wrapped.len() >= 2);
    }

    #[test]
    fn measured_wrap_keeps_every_line_within_width_and_loses_no_text() {
        let text = "\"C:\\Users\\ADMINI~1\\AppData\\Local\\Temp\\LumaTMcmd-5a75b772c9104e6f9103951638c5a5a1\\中文目录 测试目录\\very-long-folder-segment-nested\\LumaCmdLong.exe\" --title \"中文参数 参数\" --note \"带空格 arg 引号\"";
        let width = |s: &str| s.chars().map(|c| if c.is_ascii() { 6.2 } else { 11.5 }).sum::<f32>();
        let lines = wrap_tooltip_lines_measured(text, 480.0, 8, width);
        assert!(lines.len() >= 3);
        assert!(lines.iter().all(|l| width(l) <= 480.0), "lines={lines:?}");
        assert_eq!(lines.concat(), text.replace(['\n', '\r'], ""));
        let capped = wrap_tooltip_lines_measured(&"abc ".repeat(200), 100.0, 3, |s| s.chars().count() as f32 * 6.0);
        assert_eq!(capped.len(), 3);
        assert!(capped.last().unwrap().ends_with('…'));
    }
}
