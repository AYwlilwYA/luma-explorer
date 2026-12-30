//! 180Hz Desktop Icon Grid, Smartphone-Style Resizable Folders & Wave-Physics State Machine (Stage K r37b).
//!
//! Pure-Rust, zero-Win32 state machine driving:
//! - Column-first Windows desktop grid placement with persistent `(col, row)` coordinates
//! - Smartphone-style Desktop Folders (`1x1` Small, `2x1` Wide, `1x2` Tall, `2x2` Large, `3x2` XL)
//! - Drag-to-merge icons into folders + right-click "调整文件夹大小" bottom-right corner drag handle
//! - Single-click direct launch inside Large Folders + Expanded Folder Overlay for Small Folders / "更多"
//! - Independent per-node 180Hz springs (`pos_x`, `pos_y`, `width`, `height`, `hover`, `scale`, `wave_x`, `wave_y`)
//! - Real-time radial **Drag Wave Repulsion** and distance-phased **Drop Shockwave Ripple**
//! - Strict zero-idle-CPU convergence (`step(dt)` returns `false` once all springs settle)

use std::collections::{HashMap, HashSet};

use crate::anim::SpringValue;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesktopGridMetrics {
    pub area_w: f32,
    pub area_h: f32,
    pub margin_left: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub cols: u16,
    pub rows: u16,
}

impl DesktopGridMetrics {
    pub fn for_surface(width_dip: f32, height_dip: f32) -> Self {
        let margin_left = 14.0;
        let margin_top = 52.0;
        let margin_bottom = 86.0;
        let cell_w = 88.0;
        let cell_h = 94.0;
        let gap_x = 6.0;
        let gap_y = 6.0;
        let usable_w = (width_dip - margin_left * 2.0).max(cell_w);
        let usable_h = (height_dip - margin_top - margin_bottom).max(cell_h);
        let cols = (((usable_w + gap_x) / (cell_w + gap_x)).floor() as u16).max(1);
        let rows = (((usable_h + gap_y) / (cell_h + gap_y)).floor() as u16).max(1);
        Self {
            area_w: width_dip,
            area_h: height_dip,
            margin_left,
            margin_top,
            margin_bottom,
            cell_w,
            cell_h,
            gap_x,
            gap_y,
            cols,
            rows,
        }
    }

    pub fn cell_origin(&self, col: u16, row: u16) -> (f32, f32) {
        let x = self.margin_left + (col as f32) * (self.cell_w + self.gap_x);
        let y = self.margin_top + (row as f32) * (self.cell_h + self.gap_y);
        (x, y)
    }

    pub fn span_size(&self, span_cols: u16, span_rows: u16) -> (f32, f32) {
        let sc = span_cols.max(1) as f32;
        let sr = span_rows.max(1) as f32;
        let w = sc * self.cell_w + (sc - 1.0) * self.gap_x;
        let h = sr * self.cell_h + (sr - 1.0) * self.gap_y;
        (w, h)
    }

    pub fn node_center(&self, col: u16, row: u16, span_cols: u16, span_rows: u16) -> (f32, f32) {
        let (x, y) = self.cell_origin(col, row);
        let (w, h) = self.span_size(span_cols, span_rows);
        (x + w * 0.5, y + h * 0.5)
    }

    pub fn cell_center(&self, col: u16, row: u16) -> (f32, f32) {
        self.node_center(col, row, 1, 1)
    }

    pub fn point_to_cell(&self, x_dip: f32, y_dip: f32) -> (u16, u16) {
        let pitch_x = self.cell_w + self.gap_x;
        let pitch_y = self.cell_h + self.gap_y;
        let col = (((x_dip - self.margin_left) / pitch_x).floor() as i32)
            .clamp(0, self.cols.saturating_sub(1) as i32) as u16;
        let row = (((y_dip - self.margin_top) / pitch_y).floor() as i32)
            .clamp(0, self.rows.saturating_sub(1) as i32) as u16;
        (col, row)
    }
}

#[derive(Debug, Clone)]
pub struct DesktopItemInput {
    pub id: String,
    pub label: String,
    pub path: String,
    pub is_dir: bool,
    pub is_special: bool,
}

#[derive(Debug, Clone)]
pub struct DesktopFolderInput {
    pub id: String,
    pub title: String,
    pub col: u16,
    pub row: u16,
    pub span_cols: u16,
    pub span_rows: u16,
    pub item_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DesktopNode {
    pub id: String,
    pub label: String,
    pub path: String,
    pub is_dir: bool,
    pub is_special: bool,
    pub is_folder: bool,
    pub folder_item_ids: Vec<String>,
    pub folder_page: usize,
    pub page_slide_x: SpringValue,
    pub child_hover_springs: Vec<SpringValue>,
    pub col: u16,
    pub row: u16,
    pub span_cols: u16,
    pub span_rows: u16,
    pub selected: bool,
    pub pos_x: SpringValue,
    pub pos_y: SpringValue,
    pub width_spring: SpringValue,
    pub height_spring: SpringValue,
    pub hover: SpringValue,
    pub scale: SpringValue,
    pub wave_x: SpringValue,
    pub wave_y: SpringValue,
    pub ripple_delay_s: f32,
    pub pending_impulse: (f32, f32),
}

/// 翻页位置用页为单位。绘制和命中只访问同一对可见页。
#[derive(Clone, Copy)]
pub struct FolderPages {
    pub count: usize,
    pub position: f32,
    stride: usize,
    total: usize,
}
impl FolderPages {
    pub fn grid(cols: u16, rows: u16) -> (usize, usize) {
        let slots = |n: u16| ((n as f32 * 1.35).round() as usize).max(n as usize + 1);
        match (cols, rows) {
            (1, 1) => (2, 2),
            (c, 1) => ((c as usize + 1).max(3), 1),
            (1, r) => (1, (r as usize + 1).max(3)),
            (c, r) => (slots(c), slots(r)),
        }
    }

    pub fn new(total: usize, capacity: usize, position: f32) -> Self {
        let stride = capacity.saturating_sub(1).max(1);
        let count = total.saturating_sub(1).div_ceil(stride).max(1);
        Self { count, position: position.clamp(0., (count - 1) as f32), stride, total }
    }

    pub fn visible(self) -> std::ops::RangeInclusive<usize> {
        self.position.floor() as usize..=self.position.ceil() as usize
    }

    pub fn items(self, page: usize) -> std::ops::Range<usize> {
        let start = page * self.stride;
        let end = if page + 1 == self.count { self.total } else { start + self.stride };
        start..end
    }
}

impl DesktopNode {
    fn clamp_page(&mut self) {
        let (cols, rows) = self.folder_inner_grid();
        let pages = FolderPages::new(self.folder_item_ids.len(), cols * rows, 0.);
        self.folder_page = self.folder_page.min(pages.count - 1);
        self.page_slide_x.set_target(self.folder_page as f32);
    }

    pub fn occupies_cell(&self, col: u16, row: u16) -> bool {
        col >= self.col
            && col < self.col + self.span_cols.max(1)
            && row >= self.row
            && row < self.row + self.span_rows.max(1)
    }

    pub fn overlaps_rect(&self, col: u16, row: u16, sc: u16, sr: u16) -> bool {
        let a_r = self.col + self.span_cols.max(1);
        let a_b = self.row + self.span_rows.max(1);
        let b_r = col + sc.max(1);
        let b_b = row + sr.max(1);
        self.col < b_r && a_r > col && self.row < b_b && a_b > row
    }

    /// Returns `(inner_cols, inner_rows)` for direct clickable slots inside a Large Folder (`span > 1x1`).
    /// Adaptive inner icon grid matching ColorOS 15 style and scaling smoothly up to 6x6+!
    pub fn folder_inner_grid(&self) -> (usize, usize) {
        FolderPages::grid(self.span_cols, self.span_rows)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopHit {
    None,
    Node(usize),
    FolderResizeHandle(usize),
    FolderInnerItem(usize, usize),
    FolderMore(usize),
}

#[derive(Debug, Clone)]
pub struct DesktopDragMember {
    pub node_idx: usize,
    pub grab_offset_x: f32,
    pub grab_offset_y: f32,
    pub orig_col: u16,
    pub orig_row: u16,
}

#[derive(Debug, Clone)]
pub struct DesktopDragSession {
    pub node_idx: usize,
    pub grab_offset_x: f32,
    pub grab_offset_y: f32,
    pub start_x: f32,
    pub start_y: f32,
    pub cursor_x: f32,
    pub cursor_y: f32,
    pub active: bool,
    pub target_cell: (u16, u16),
    pub merge_target_idx: Option<usize>,
    pub group_members: Vec<DesktopDragMember>,
    pub collapse_selection_on_click: bool,
}

#[derive(Debug, Clone)]
pub struct FolderResizeDrag {
    pub folder_idx: usize,
    pub origin: (f32, f32),
    pub initial: (u16, u16),
}

#[derive(Debug, Clone)]
pub struct DesktopGridState {
    folder_wheel: Option<(String, std::time::Instant, i32)>,
    pub metrics: DesktopGridMetrics,
    pub nodes: Vec<DesktopNode>,
    pub all_items: HashMap<String, DesktopItemInput>,
    pub hovered_idx: Option<usize>,
    pub drag: Option<DesktopDragSession>,
    pub resizing_folder_idx: Option<usize>,
    pub resize_drag: Option<FolderResizeDrag>,
    pub open_folder_idx: Option<usize>,
    pub open_folder_anim: SpringValue,
    pub open_folder_origin: (f32, f32, f32, f32),
    pub overlay_scroll_y: SpringValue,
    pub resize_handle_hover: SpringValue,
    pub overlay_hovered_slot: Option<usize>,
    pub renaming_folder_idx: Option<usize>,
    pub rename_buffer: String,
    pub marquee_start: Option<(f32, f32)>,
    pub marquee_cur: Option<(f32, f32)>,
    pub next_folder_seq: u32,
}

impl DesktopGridState {
    pub fn new(width_dip: f32, height_dip: f32) -> Self {
        Self {
            metrics: DesktopGridMetrics::for_surface(width_dip, height_dip),
            folder_wheel: None,
            nodes: Vec::new(),
            all_items: HashMap::new(),
            hovered_idx: None,
            drag: None,
            resizing_folder_idx: None,
            resize_drag: None,
            open_folder_idx: None,
            open_folder_anim: SpringValue::entrance(0.0),
            open_folder_origin: (0.0, 0.0, 72.0, 72.0),
            overlay_scroll_y: SpringValue::snappy(0.0),
            resize_handle_hover: SpringValue::snappy(0.0),
            overlay_hovered_slot: None,
            renaming_folder_idx: None,
            rename_buffer: String::new(),
            marquee_start: None,
            marquee_cur: None,
            next_folder_seq: 1,
        }
    }

    pub fn resize(&mut self, width_dip: f32, height_dip: f32) {
        self.metrics = DesktopGridMetrics::for_surface(width_dip, height_dip);
        for n in &mut self.nodes {
            n.span_cols = n.span_cols.clamp(1, self.metrics.cols.max(1));
            n.span_rows = n.span_rows.clamp(1, self.metrics.rows.max(1));
            n.col = n.col.min(self.metrics.cols.saturating_sub(n.span_cols));
            n.row = n.row.min(self.metrics.rows.saturating_sub(n.span_rows));
            let (tx, ty) = self.metrics.cell_origin(n.col, n.row);
            let (tw, th) = self.metrics.span_size(n.span_cols, n.span_rows);
            n.pos_x.set_target(tx);
            n.pos_y.set_target(ty);
            n.width_spring.set_target(tw);
            n.height_spring.set_target(th);
        }
    }

    fn next_free_rect(&self, occupied: &HashSet<(u16, u16)>, sc: u16, sr: u16) -> (u16, u16) {
        self.try_free_rect(occupied, sc, sr).unwrap_or((0, 0))
    }

    fn try_free_rect(&self, occupied: &HashSet<(u16, u16)>, sc: u16, sr: u16) -> Option<(u16, u16)> {
        if sc > self.metrics.cols || sr > self.metrics.rows { return None; }
        let max_c = self.metrics.cols.saturating_sub(sc.max(1));
        let max_r = self.metrics.rows.saturating_sub(sr.max(1));
        for c in 0..=max_c {
            for r in 0..=max_r {
                let mut ok = true;
                'inner: for dc in 0..sc.max(1) {
                    for dr in 0..sr.max(1) {
                        if occupied.contains(&(c + dc, r + dr)) {
                            ok = false;
                            break 'inner;
                        }
                    }
                }
                if ok {
                    return Some((c, r));
                }
            }
        }
        None
    }

    /// 先排完整布局再提交，节点下标保持不变，保留焦点、选中和动画。
    pub fn sort_desktop(&mut self, by_type: bool) -> bool {
        if self.drag.is_some() || self.resize_drag.is_some() { return false; }
        let mut order: Vec<_> = (0..self.nodes.len()).collect();
        order.sort_by_cached_key(|&idx| {
            let n = &self.nodes[idx];
            (by_type && !n.is_folder, by_type && !n.is_dir, n.label.to_lowercase())
        });
        let pack = |indices: &[usize]| {
            let mut occupied = HashSet::new();
            let mut plan = Vec::with_capacity(indices.len());
            for &i in indices {
                let n = &self.nodes[i];
                let (x, y) = self.try_free_rect(&occupied, n.span_cols, n.span_rows)?;
                Self::mark_occupied(&mut occupied, x, y, n.span_cols, n.span_rows);
                plan.push((i, x, y));
            }
            Some(plan)
        };
        // 空间紧张时先安排大分组，单格按原排序填空，无法容纳则保留原布局。
        let plan = pack(&order).or_else(|| {
            order.sort_by_key(|&i| {
                let n = &self.nodes[i];
                std::cmp::Reverse(u32::from(n.span_cols) * u32::from(n.span_rows))
            });
            pack(&order)
        });
        let Some(plan) = plan else { return false };
        for (i, x, y) in plan {
            let n = &mut self.nodes[i];
            (n.col, n.row) = (x, y);
            let (tx, ty) = self.metrics.cell_origin(x, y);
            n.pos_x.set_target(tx);
            n.pos_y.set_target(ty);
        }
        true
    }

    fn mark_occupied(occupied: &mut HashSet<(u16, u16)>, col: u16, row: u16, sc: u16, sr: u16) {
        for dc in 0..sc.max(1) {
            for dr in 0..sr.max(1) {
                occupied.insert((col + dc, row + dr));
            }
        }
    }

    /// Synchronizes live desktop items & saved folders with smooth elastic entrance for added items.
    pub fn sync_items(
        &mut self,
        items: Vec<DesktopItemInput>,
        saved_positions: &HashMap<String, (u16, u16)>,
        saved_folders: &[DesktopFolderInput],
        animate_new: bool,
    ) {
        self.all_items = items.iter().map(|it| (it.id.clone(), it.clone())).collect();
        let mut prev_map: HashMap<String, DesktopNode> = self
            .nodes
            .drain(..)
            .map(|n| (n.id.clone(), n))
            .collect();
        let mut occupied: HashSet<(u16, u16)> = HashSet::new();
        let mut in_any_folder: HashSet<String> = HashSet::new();
        let mut next_nodes: Vec<DesktopNode> = Vec::new();

        // 1. Place folders first (so multi-cell spans reserve their footprint cleanly)
        for f in saved_folders {
            let valid_children: Vec<String> = f
                .item_ids
                .iter()
                .filter(|id| self.all_items.contains_key(*id))
                .cloned()
                .collect();
            if valid_children.is_empty() {
                continue;
            }
            for cid in &valid_children {
                in_any_folder.insert(cid.clone());
            }
            let sc = f.span_cols.clamp(1, self.metrics.cols.max(1));
            let sr = f.span_rows.clamp(1, self.metrics.rows.max(1));
            let pref_c = f.col.min(self.metrics.cols.saturating_sub(sc));
            let pref_r = f.row.min(self.metrics.rows.saturating_sub(sr));
            let mut fits = true;
            for dc in 0..sc {
                for dr in 0..sr {
                    if occupied.contains(&(pref_c + dc, pref_r + dr)) {
                        fits = false;
                    }
                }
            }
            let (col, row) = if fits { (pref_c, pref_r) } else { self.next_free_rect(&occupied, sc, sr) };
            Self::mark_occupied(&mut occupied, col, row, sc, sr);
            let (tx, ty) = self.metrics.cell_origin(col, row);
            let (tw, th) = self.metrics.span_size(sc, sr);
            if let Some(mut node) = prev_map.remove(&f.id) {
                node.label = f.title.clone();
                node.folder_item_ids = valid_children;
                node.col = col;
                node.row = row;
                node.span_cols = sc;
                node.span_rows = sr;
                node.clamp_page();
                node.pos_x.set_target(tx);
                node.pos_y.set_target(ty);
                node.width_spring.set_target(tw);
                node.height_spring.set_target(th);
                next_nodes.push(node);
            } else {
                let mut scale = SpringValue::entrance(if animate_new { 0.05 } else { 1.0 });
                scale.set_target(1.0);
                next_nodes.push(DesktopNode {
                    id: f.id.clone(),
                    label: f.title.clone(),
                    path: String::new(),
                    is_dir: true,
                    is_special: false,
                    is_folder: true,
                    folder_item_ids: valid_children,
                    folder_page: 0,
                    page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
                    col,
                    row,
                    span_cols: sc,
                    span_rows: sr,
                    selected: false,
                    pos_x: SpringValue::snappy(tx),
                    pos_y: SpringValue::snappy(ty),
                    width_spring: SpringValue::snappy(tw),
                    height_spring: SpringValue::snappy(th),
                    hover: SpringValue::snappy(0.0),
                    scale,
                    wave_x: SpringValue::entrance(0.0),
                    wave_y: SpringValue::entrance(0.0),
                    ripple_delay_s: 0.0,
                    pending_impulse: (0.0, 0.0),
                });
            }
        }

        // 2. Place standalone desktop items not inside any folder
        let mut pending_unplaced: Vec<(DesktopItemInput, Option<DesktopNode>)> = Vec::new();
        for it in items {
            if in_any_folder.contains(&it.id) {
                continue;
            }
            let prev = prev_map.remove(&it.id);
            let preferred = prev
                .as_ref()
                .map(|n| (n.col, n.row))
                .or_else(|| saved_positions.get(&it.id).copied())
                .map(|(c, r)| {
                    (
                        c.min(self.metrics.cols.saturating_sub(1)),
                        r.min(self.metrics.rows.saturating_sub(1)),
                    )
                });
            if let Some(cell) = preferred
                && !occupied.contains(&cell)
            {
                Self::mark_occupied(&mut occupied, cell.0, cell.1, 1, 1);
                let (tx, ty) = self.metrics.cell_origin(cell.0, cell.1);
                let (tw, th) = self.metrics.span_size(1, 1);
                if let Some(mut node) = prev {
                    node.label = it.label;
                    node.path = it.path;
                    node.is_dir = it.is_dir;
                    node.is_special = it.is_special;
                    node.col = cell.0;
                    node.row = cell.1;
                    node.pos_x.set_target(tx);
                    node.pos_y.set_target(ty);
                    node.width_spring.set_target(tw);
                    node.height_spring.set_target(th);
                    next_nodes.push(node);
                } else {
                    let mut scale = SpringValue::entrance(if animate_new { 0.05 } else { 1.0 });
                    scale.set_target(1.0);
                    next_nodes.push(DesktopNode {
                        id: it.id,
                        label: it.label,
                        path: it.path,
                        is_dir: it.is_dir,
                        is_special: it.is_special,
                        is_folder: false,
                        folder_item_ids: Vec::new(),
                folder_page: 0,
                page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
                        col: cell.0,
                        row: cell.1,
                        span_cols: 1,
                        span_rows: 1,
                        selected: false,
                        pos_x: SpringValue::snappy(tx),
                        pos_y: SpringValue::snappy(ty),
                        width_spring: SpringValue::snappy(tw),
                        height_spring: SpringValue::snappy(th),
                        hover: SpringValue::snappy(0.0),
                        scale,
                        wave_x: SpringValue::entrance(0.0),
                        wave_y: SpringValue::entrance(0.0),
                        ripple_delay_s: 0.0,
                        pending_impulse: (0.0, 0.0),
                    });
                }
            } else {
                pending_unplaced.push((it, prev));
            }
        }

        for (it, prev) in pending_unplaced {
            let cell = self.next_free_rect(&occupied, 1, 1);
            Self::mark_occupied(&mut occupied, cell.0, cell.1, 1, 1);
            let (tx, ty) = self.metrics.cell_origin(cell.0, cell.1);
            let (tw, th) = self.metrics.span_size(1, 1);
            if let Some(mut node) = prev {
                node.label = it.label;
                node.path = it.path;
                node.is_dir = it.is_dir;
                node.is_special = it.is_special;
                node.col = cell.0;
                node.row = cell.1;
                node.pos_x.set_target(tx);
                node.pos_y.set_target(ty);
                next_nodes.push(node);
            } else {
                let mut scale = SpringValue::entrance(if animate_new { 0.05 } else { 1.0 });
                scale.set_target(1.0);
                next_nodes.push(DesktopNode {
                    id: it.id,
                    label: it.label,
                    path: it.path,
                    is_dir: it.is_dir,
                    is_special: it.is_special,
                    is_folder: false,
                    folder_item_ids: Vec::new(),
                folder_page: 0,
                page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
                    col: cell.0,
                    row: cell.1,
                    span_cols: 1,
                    span_rows: 1,
                    selected: false,
                    pos_x: SpringValue::snappy(tx),
                    pos_y: SpringValue::snappy(ty),
                    width_spring: SpringValue::snappy(tw),
                    height_spring: SpringValue::snappy(th),
                    hover: SpringValue::snappy(0.0),
                    scale,
                    wave_x: SpringValue::entrance(0.0),
                    wave_y: SpringValue::entrance(0.0),
                    ripple_delay_s: 0.0,
                    pending_impulse: (0.0, 0.0),
                });
            }
        }

        self.nodes = next_nodes;
        self.hovered_idx = None;
        self.drag = None;
        self.resizing_folder_idx = None;
        self.resize_drag = None;
        self.open_folder_idx = None;
    }

    pub fn export_positions(&self) -> HashMap<String, (u16, u16)> {
        self.nodes
            .iter()
            .filter(|n| !n.is_folder)
            .map(|n| (n.id.clone(), (n.col, n.row)))
            .collect()
    }

    pub fn export_folders(&self) -> Vec<DesktopFolderInput> {
        self.nodes
            .iter()
            .filter(|n| n.is_folder)
            .map(|n| DesktopFolderInput {
                id: n.id.clone(),
                title: n.label.clone(),
                col: n.col,
                row: n.row,
                span_cols: n.span_cols,
                span_rows: n.span_rows,
                item_ids: n.folder_item_ids.clone(),
            })
            .collect()
    }

    /// Detailed hit-test supporting smartphone-style bottom-right folder resize handle
    /// AND direct single-click inner icon slots inside Large Folders (`span > 1x1`).
    pub fn hit_test_detailed(&self, x_dip: f32, y_dip: f32) -> DesktopHit {
        // 1. If a folder is in Resize Mode, test its glowing bottom-right corner handle first!
        if let Some(fidx) = self.resizing_folder_idx
            && let Some(n) = self.nodes.get(fidx)
        {
            let (x,y,w,h) = Self::folder_glass_origin_rect(n);
            let handle_x = x + w;
            let handle_y = y + h;
            if x_dip >= handle_x - 24.0 && x_dip <= handle_x + 16.0 && y_dip >= handle_y - 24.0 && y_dip <= handle_y + 18.0 {
                return DesktopHit::FolderResizeHandle(fidx);
            }
        }

        for (i, n) in self.nodes.iter().enumerate().rev() {
            let nx = n.pos_x.value + n.wave_x.value;
            let ny = n.pos_y.value + n.wave_y.value - n.hover.value * 4.0;
            let nw = n.width_spring.value;
            let nh = n.height_spring.value;
            if x_dip >= nx && x_dip <= nx + nw && y_dip >= ny && y_dip <= ny + nh {
                // Large folder (span > 1x1) inner grid: direct double-click icons + bottom-right "More" cluster!
                if n.is_folder && (n.span_cols > 1 || n.span_rows > 1) && self.resizing_folder_idx != Some(i) {
                    let glass_l = nx + 4.0;
                    let glass_t = ny + 4.0;
                    let glass_r = nx + nw - 4.0;
                    let glass_b = (ny + nh - 24.0).max(ny + 40.0);
                    let pad = 12.0f32;
                    let inner_x = glass_l + pad;
                    let inner_y = glass_t + pad;
                    let inner_w = (glass_r - glass_l - pad * 2.0).max(16.0);
                    let inner_h = (glass_b - glass_t - pad * 2.0).max(16.0);
                    if x_dip >= inner_x && x_dip <= inner_x + inner_w && y_dip >= inner_y && y_dip <= inner_y + inner_h {
                        let (ic, ir) = n.folder_inner_grid();
                        let cw = inner_w / ic as f32;
                        let ch = inner_h / ir as f32;
                        let pages = FolderPages::new(n.folder_item_ids.len(), ic * ir, n.page_slide_x.value);
                        for page in pages.visible() {
                            let local = x_dip - inner_x - (page as f32 - pages.position) * inner_w;
                            if !(0.0..inner_w).contains(&local) { continue; }
                            let c = ((local / cw).floor() as usize).min(ic - 1);
                            let r = (((y_dip - inner_y) / ch).floor() as usize).min(ir - 1);
                            let slot = r * ic + c;
                            if page + 1 < pages.count && slot + 1 == ic * ir {
                                return DesktopHit::FolderMore(i);
                            }
                            if let Some(idx) = pages.items(page).nth(slot) {
                                return DesktopHit::FolderInnerItem(i, idx);
                            }
                        }
                    }
                }
                return DesktopHit::Node(i);
            }
        }
        DesktopHit::None
    }

    pub fn hit_test(&self, x_dip: f32, y_dip: f32) -> Option<usize> {
        match self.hit_test_detailed(x_dip, y_dip) {
            DesktopHit::Node(i)
            | DesktopHit::FolderResizeHandle(i)
            | DesktopHit::FolderInnerItem(i, _)
            | DesktopHit::FolderMore(i) => Some(i),
            DesktopHit::None => None,
        }
    }

    pub fn set_folder_child_hover(&mut self, target: Option<(usize, usize)>) -> bool {
        let mut changed = false;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if !n.is_folder {
                continue;
            }
            if n.child_hover_springs.len() != n.folder_item_ids.len() {
                n.child_hover_springs.resize(n.folder_item_ids.len(), SpringValue::snappy(0.0));
            }
            for (ci, sp) in n.child_hover_springs.iter_mut().enumerate() {
                let want = if target == Some((i, ci)) { 1.0 } else { 0.0 };
                if (sp.target - want).abs() > 0.01 {
                    sp.set_target(want);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn set_hover(&mut self, next: Option<usize>) -> bool {
        if self.hovered_idx == next {
            return false;
        }
        self.hovered_idx = next;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            let is_h = next == Some(i);
            n.hover.set_target(if is_h { 1.0 } else { 0.0 });
            if self.drag.as_ref().map(|d| d.node_idx) != Some(i) {
                let hover_scale = if n.is_folder && (n.span_cols > 1 || n.span_rows > 1) { 1.02 } else { 1.08 };
                n.scale.set_target(if is_h { hover_scale } else { 1.0 });
            }
        }
        true
    }

    pub fn select_only(&mut self, idx: Option<usize>) {
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.selected = idx == Some(i);
        }
    }

    pub fn toggle_select(&mut self, idx: usize) {
        if let Some(n) = self.nodes.get_mut(idx) {
            n.selected = !n.selected;
        }
    }

    pub fn begin_marquee(&mut self, x_dip: f32, y_dip: f32) {
        self.select_only(None);
        self.resizing_folder_idx = None;
        self.open_folder_idx = None;
        self.marquee_start = Some((x_dip, y_dip));
        self.marquee_cur = Some((x_dip, y_dip));
    }

    pub fn update_marquee(&mut self, x_dip: f32, y_dip: f32) {
        if let Some((sx, sy)) = self.marquee_start {
            self.marquee_cur = Some((x_dip, y_dip));
            let l = sx.min(x_dip);
            let r = sx.max(x_dip);
            let t = sy.min(y_dip);
            let b = sy.max(y_dip);
            for n in &mut self.nodes {
                let nx = n.pos_x.value;
                let ny = n.pos_y.value;
                n.selected = nx + n.width_spring.value >= l
                    && nx <= r
                    && ny + n.height_spring.value >= t
                    && ny <= b;
            }
        }
    }

    pub fn end_marquee(&mut self) {
        self.marquee_start = None;
        self.marquee_cur = None;
    }

    pub fn marquee_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let (sx, sy) = self.marquee_start?;
        let (cx, cy) = self.marquee_cur?;
        if (cx - sx).abs() < 4.0 && (cy - sy).abs() < 4.0 {
            return None;
        }
        Some((sx.min(cx), sy.min(cy), sx.max(cx), sy.max(cy)))
    }

    /// Creates a new `1x1` folder at `col, row` containing `item_ids` (or merges into an existing folder).
    pub fn create_folder_from_items(&mut self, col: u16, row: u16, title: String, item_ids: Vec<String>) -> usize {
        let id = format!("folder:{}", self.next_folder_seq);
        self.next_folder_seq += 1;
        let (tx, ty) = self.metrics.cell_origin(col, row);
        let (tw, th) = self.metrics.span_size(1, 1);
        let mut scale = SpringValue::entrance(0.82);
        scale.set_target(1.0);
        self.nodes.push(DesktopNode {
            id,
            label: title,
            path: String::new(),
            is_dir: true,
            is_special: false,
            is_folder: true,
            folder_item_ids: item_ids,
            folder_page: 0,
            page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
            col,
            row,
            span_cols: 1,
            span_rows: 1,
            selected: true,
            pos_x: SpringValue::snappy(tx),
            pos_y: SpringValue::snappy(ty),
            width_spring: SpringValue::snappy(tw),
            height_spring: SpringValue::snappy(th),
            hover: SpringValue::snappy(0.0),
            scale,
            wave_x: SpringValue::entrance(0.0),
            wave_y: SpringValue::entrance(0.0),
            ripple_delay_s: 0.0,
            pending_impulse: (0.0, 0.0),
        });
        let idx = self.nodes.len() - 1;
        self.emit_shockwave(idx, col, row, 1, 1);
        idx
    }

    /// 先校验整个矩形。超过可用区域或占用邻格时保持最后合法尺寸。
    pub fn set_folder_span(&mut self, folder_idx: usize, sc: u16, sr: u16) -> bool {
        let Some(f) = self.nodes.get(folder_idx) else { return false };
        if !f.is_folder || sc == 0 || sr == 0
            || sc > self.metrics.cols.saturating_sub(f.col)
            || sr > self.metrics.rows.saturating_sub(f.row)
            || self.nodes.iter().enumerate().any(|(i,n)|
                i != folder_idx && n.overlaps_rect(f.col, f.row, sc, sr))
        {
            return false;
        }
        if (sc, sr) != (f.span_cols, f.span_rows) {
            let (tw, th) = self.metrics.span_size(sc, sr);
            let node = &mut self.nodes[folder_idx];
            (node.span_cols, node.span_rows) = (sc, sr);
            node.clamp_page();
            node.width_spring.set_target(tw);
            node.height_spring.set_target(th);
        }
        true
    }

    pub fn begin_folder_rename(&mut self, folder_idx: usize) {
        if let Some(f) = self.nodes.get(folder_idx)
            && f.is_folder
        {
            self.resizing_folder_idx = None;
            self.open_folder_idx = None;
            self.renaming_folder_idx = Some(folder_idx);
            self.rename_buffer = f.label.clone();
        }
    }

    pub fn commit_folder_rename(&mut self) -> bool {
        let Some(fidx) = self.renaming_folder_idx.take() else {
            return false;
        };
        let next = self.rename_buffer.trim().to_string();
        self.rename_buffer.clear();
        if !next.is_empty()
            && let Some(f) = self.nodes.get_mut(fidx)
            && f.is_folder
        {
            f.label = next;
            return true;
        }
        false
    }

    pub fn begin_node_rename(&mut self, node_idx: usize) {
        if let Some(n) = self.nodes.get(node_idx) {
            if n.is_special {
                return;
            }
            self.resizing_folder_idx = None;
            self.open_folder_idx = None;
            self.renaming_folder_idx = Some(node_idx);
            self.rename_buffer = n.label.clone();
        }
    }

    /// Commits an active desktop node rename.
    /// Returns `Some((is_virtual_folder, old_path, new_label))` when a rename should be applied.
    pub fn commit_node_rename(&mut self) -> Option<(bool, String, String)> {
        let idx = self.renaming_folder_idx.take()?;
        let next = self.rename_buffer.trim().to_string();
        self.rename_buffer.clear();
        if next.is_empty() {
            return None;
        }
        let n = self.nodes.get_mut(idx)?;
        if n.is_folder {
            n.label = next.clone();
            return Some((true, n.path.clone(), next));
        }
        let old_path = n.path.clone();
        n.label = next.clone();
        Some((false, old_path, next))
    }

    pub fn cancel_folder_rename(&mut self) {
        self.renaming_folder_idx = None;
        self.rename_buffer.clear();
    }

    /// Dissolves a folder back into standalone desktop icons (with elastic pop-in!).
    pub fn dissolve_folder(&mut self, folder_idx: usize) -> bool {
        if folder_idx >= self.nodes.len() || !self.nodes[folder_idx].is_folder {
            return false;
        }
        let folder = self.nodes.remove(folder_idx);
        self.resizing_folder_idx = None;
        self.open_folder_idx = None;
        let mut occupied: HashSet<(u16, u16)> = HashSet::new();
        for n in &self.nodes {
            Self::mark_occupied(&mut occupied, n.col, n.row, n.span_cols, n.span_rows);
        }
        let (tw, th) = self.metrics.span_size(1, 1);
        for cid in folder.folder_item_ids {
            if let Some(it) = self.all_items.get(&cid).cloned() {
                let (c, r) = self.next_free_rect(&occupied, 1, 1);
                Self::mark_occupied(&mut occupied, c, r, 1, 1);
                let (tx, ty) = self.metrics.cell_origin(c, r);
                let mut scale = SpringValue::entrance(0.2);
                scale.set_target(1.0);
                self.nodes.push(DesktopNode {
                    id: it.id,
                    label: it.label,
                    path: it.path,
                    is_dir: it.is_dir,
                    is_special: it.is_special,
                    is_folder: false,
                    folder_item_ids: Vec::new(),
                folder_page: 0,
                page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
                    col: c,
                    row: r,
                    span_cols: 1,
                    span_rows: 1,
                    selected: false,
                    pos_x: SpringValue::snappy(tx),
                    pos_y: SpringValue::snappy(ty),
                    width_spring: SpringValue::snappy(tw),
                    height_spring: SpringValue::snappy(th),
                    hover: SpringValue::snappy(0.0),
                    scale,
                    wave_x: SpringValue::entrance(0.0),
                    wave_y: SpringValue::entrance(0.0),
                    ripple_delay_s: 0.0,
                    pending_impulse: (0.0, 0.0),
                });
            }
        }
        true
    }

    /// 一格为 120 单位。余量只属于本次指向同一文件夹的滚动手势。
    pub fn wheel_folder(&mut self, hit: Option<usize>, delta: i16, now: std::time::Instant) -> bool {
        let previous = self.folder_wheel.take();
        let Some((idx, node)) = hit.and_then(|i| self.nodes.get(i).map(|n| (i, n)))
            .filter(|(_, n)| n.is_folder) else { return false };
        let raw = -i32::from(delta);
        let remainder = previous.filter(|(id, last, rem)| {
            id == &node.id && now.saturating_duration_since(*last).as_millis() < 260
                && rem.signum() == raw.signum()
        }).map_or(0, |(_, _, rem)| rem);
        let total = raw + remainder;
        if total % 120 != 0 {
            self.folder_wheel = Some((node.id.clone(), now, total % 120));
        }
        self.scroll_folder_page(idx, total / 120)
    }

    pub fn scroll_folder_page(&mut self, folder_idx: usize, delta: i32) -> bool {
        if delta == 0 { return false; }
        let Some(f) = self.nodes.get_mut(folder_idx) else {
            return false;
        };
        if !f.is_folder {
            return false;
        }
        let (ic, ir) = f.folder_inner_grid();
        let cap = (ic * ir).max(1);
        let pages = FolderPages::new(f.folder_item_ids.len(), cap, 0.).count;
        if pages <= 1 {
            return false;
        }
        f.folder_page = f.folder_page.min(pages - 1);
        let next = f.folder_page.saturating_add_signed(delta as isize).min(pages - 1);
        if next == f.folder_page {
            return false;
        }
        f.folder_page = next;
        f.page_slide_x.set_target(next as f32);
        true
    }

    /// Pulls a child icon straight out of a folder and starts dragging it on the desktop!
    pub fn extract_child_for_drag(&mut self, folder_idx: usize, child_global_idx: usize, x_dip: f32, y_dip: f32) -> bool {
        if !self.is_folder_overlay_open() || self.open_folder_idx != Some(folder_idx) {
            return false;
        }
        let Some(cid) = self
            .nodes
            .get(folder_idx)
            .filter(|f| f.is_folder)
            .and_then(|f| f.folder_item_ids.get(child_global_idx))
            .cloned()
        else {
            return false;
        };
        let Some(it) = self.all_items.get(&cid).cloned() else { return false };
        self.snap_folder_closed();
        if let Some(f) = self.nodes.get_mut(folder_idx) {
            f.folder_item_ids.remove(child_global_idx);
            f.clamp_page();
            if f.folder_item_ids.is_empty() {
                self.nodes.remove(folder_idx);
                self.open_folder_idx = None;
                self.resizing_folder_idx = None;
            }
        }
        let (col, row) = self.metrics.point_to_cell(x_dip, y_dip);
        let (tw, th) = self.metrics.span_size(1, 1);
        let nx = x_dip - tw * 0.5;
        let ny = y_dip - th * 0.5;
        let mut scale = SpringValue::entrance(1.10);
        scale.set_target(1.10);
        self.nodes.push(DesktopNode {
            id: it.id,
            label: it.label,
            path: it.path,
            is_dir: it.is_dir,
            is_special: it.is_special,
            is_folder: false,
            folder_item_ids: Vec::new(),
            folder_page: 0,
            page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
            col,
            row,
            span_cols: 1,
            span_rows: 1,
            selected: true,
            pos_x: SpringValue::snappy(nx),
            pos_y: SpringValue::snappy(ny),
            width_spring: SpringValue::snappy(tw),
            height_spring: SpringValue::snappy(th),
            hover: SpringValue::snappy(1.0),
            scale,
            wave_x: SpringValue::entrance(0.0),
            wave_y: SpringValue::entrance(0.0),
            ripple_delay_s: 0.0,
            pending_impulse: (0.0, 0.0),
        });
        let new_idx = self.nodes.len() - 1;
        self.drag = Some(DesktopDragSession {
            node_idx: new_idx,
            grab_offset_x: tw * 0.5,
            grab_offset_y: th * 0.5,
            start_x: x_dip,
            start_y: y_dip,
            cursor_x: x_dip,
            cursor_y: y_dip,
            active: true,
            target_cell: (col, row),
            merge_target_idx: None,
            group_members: vec![DesktopDragMember {
                node_idx: new_idx,
                grab_offset_x: tw * 0.5,
                grab_offset_y: th * 0.5,
                orig_col: col,
                orig_row: row,
            }],
            collapse_selection_on_click: false,
        });
        true
    }

    /// Removes a single child item from a folder and places it back onto the desktop.
    pub fn remove_item_from_folder(&mut self, folder_idx: usize, item_id: &str) -> bool {
        let Some(f) = self.nodes.get_mut(folder_idx) else {
            return false;
        };
        if !f.is_folder {
            return false;
        }
        f.folder_item_ids.retain(|id| id != item_id);
        let empty = f.folder_item_ids.is_empty();
        if empty {
            self.nodes.remove(folder_idx);
            self.open_folder_idx = None;
            self.resizing_folder_idx = None;
        }
        let mut occupied: HashSet<(u16, u16)> = HashSet::new();
        for n in &self.nodes {
            Self::mark_occupied(&mut occupied, n.col, n.row, n.span_cols, n.span_rows);
        }
        if let Some(it) = self.all_items.get(item_id).cloned() {
            let (c, r) = self.next_free_rect(&occupied, 1, 1);
            let (tx, ty) = self.metrics.cell_origin(c, r);
            let (tw, th) = self.metrics.span_size(1, 1);
            let mut scale = SpringValue::entrance(0.2);
            scale.set_target(1.0);
            self.nodes.push(DesktopNode {
                id: it.id,
                label: it.label,
                path: it.path,
                is_dir: it.is_dir,
                is_special: it.is_special,
                is_folder: false,
                folder_item_ids: Vec::new(),
                folder_page: 0,
                page_slide_x: SpringValue::smooth(0.0),
                    child_hover_springs: Vec::new(),
                col: c,
                row: r,
                span_cols: 1,
                span_rows: 1,
                selected: false,
                pos_x: SpringValue::snappy(tx),
                pos_y: SpringValue::snappy(ty),
                width_spring: SpringValue::snappy(tw),
                height_spring: SpringValue::snappy(th),
                hover: SpringValue::snappy(0.0),
                scale,
                wave_x: SpringValue::entrance(0.0),
                wave_y: SpringValue::entrance(0.0),
                ripple_delay_s: 0.0,
                pending_impulse: (0.0, 0.0),
            });
            return true;
        }
        false
    }

    pub fn begin_folder_resize_drag(&mut self, folder_idx: usize, x: f32, y: f32) {
        if let Some(f) = self.nodes.get(folder_idx)
            && self.resizing_folder_idx == Some(folder_idx) && f.is_folder
        {
            self.resize_drag = Some(FolderResizeDrag {
                folder_idx,
                origin: (x,y),
                initial: (f.span_cols, f.span_rows),
            });
        }
    }

    pub fn update_folder_resize_drag(&mut self, dx: i32, dy: i32) -> bool {
        let Some(rd) = &self.resize_drag else { return false };
        let (Ok(sc),Ok(sr)) = (u16::try_from(i32::from(rd.initial.0).saturating_add(dx)),
                                u16::try_from(i32::from(rd.initial.1).saturating_add(dy)))
            else { return false };
        self.resizing_folder_idx == Some(rd.folder_idx) && self.set_folder_span(rd.folder_idx, sc, sr)
    }

    pub fn end_folder_resize_drag(&mut self) -> bool {
        self.resize_drag.take().is_some()
    }

    pub fn begin_drag(&mut self, idx: usize, x_dip: f32, y_dip: f32) {
        self.begin_drag_ex(idx, x_dip, y_dip, false);
    }

    pub fn begin_drag_ex(
        &mut self,
        idx: usize,
        x_dip: f32,
        y_dip: f32,
        collapse_selection_on_click: bool,
    ) {
        if let Some(n) = self.nodes.get(idx) {
            let grab_offset_x = x_dip - n.pos_x.value;
            let grab_offset_y = y_dip - n.pos_y.value;
            let mut group_members: Vec<DesktopDragMember> = if n.selected {
                self.nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.selected)
                    .map(|(mi, m)| DesktopDragMember {
                        node_idx: mi,
                        grab_offset_x: x_dip - m.pos_x.value,
                        grab_offset_y: y_dip - m.pos_y.value,
                        orig_col: m.col,
                        orig_row: m.row,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if group_members.is_empty() || !group_members.iter().any(|m| m.node_idx == idx) {
                group_members = vec![DesktopDragMember {
                    node_idx: idx,
                    grab_offset_x,
                    grab_offset_y,
                    orig_col: n.col,
                    orig_row: n.row,
                }];
            }
            self.drag = Some(DesktopDragSession {
                node_idx: idx,
                grab_offset_x,
                grab_offset_y,
                start_x: x_dip,
                start_y: y_dip,
                cursor_x: x_dip,
                cursor_y: y_dip,
                active: false,
                target_cell: (n.col, n.row),
                merge_target_idx: None,
                group_members,
                collapse_selection_on_click,
            });
        }
    }

    /// Updates active drag position, detects merge-into-folder target when hovering over another icon's center,
    /// and applies radial **Drag Wave Repulsion** to surrounding icons!
    pub fn update_drag(&mut self, x_dip: f32, y_dip: f32) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        drag.cursor_x = x_dip;
        drag.cursor_y = y_dip;
        if !drag.active && ((x_dip - drag.start_x).abs() > 6.0 || (y_dip - drag.start_y).abs() > 6.0) {
            drag.active = true;
            let member_indices: Vec<usize> = drag.group_members.iter().map(|m| m.node_idx).collect();
            let target_scale = if member_indices.len() > 1 { 1.07 } else { 1.10 };
            for mi in member_indices {
                if let Some(n) = self.nodes.get_mut(mi) {
                    n.scale.set_target(target_scale);
                }
            }
        }
        if !drag.active {
            return false;
        }
        let drag_idx = drag.node_idx;
        let is_multi_drag = drag.group_members.len() > 1;
        let members_snapshot: Vec<(usize, f32, f32)> = drag
            .group_members
            .iter()
            .map(|m| (m.node_idx, m.grab_offset_x, m.grab_offset_y))
            .collect();
        let dragging_is_folder = self.nodes.get(drag_idx).map(|n| n.is_folder).unwrap_or(false);
        let (dw, dh) = self
            .nodes
            .get(drag_idx)
            .map(|n| (n.width_spring.value, n.height_spring.value))
            .unwrap_or((self.metrics.cell_w, self.metrics.cell_h));
        let center_x = x_dip - drag.grab_offset_x + dw * 0.5;
        let center_y = y_dip - drag.grab_offset_y + dh * 0.5;
        drag.target_cell = self.metrics.point_to_cell(x_dip - drag.grab_offset_x + self.metrics.cell_w * 0.5, y_dip - drag.grab_offset_y + self.metrics.cell_h * 0.5);

        // 分组按指针命中整个可见区域，组本身不可嵌套。普通图标仍只在中心合组。
        let can_group = !dragging_is_folder && drag.group_members.iter()
            .all(|m| self.nodes.get(m.node_idx).is_some_and(|n| !n.is_folder));
        let merge_target = if can_group {
            self.nodes.iter().enumerate().rev().find_map(|(i, n)| {
                if n.is_folder {
                    let x = n.pos_x.value + n.wave_x.value;
                    let y = n.pos_y.value + n.wave_y.value - n.hover.value * 4.;
                    return (x_dip >= x && x_dip < x + n.width_spring.value
                        && y_dip >= y && y_dip < y + n.height_spring.value).then_some(i);
                }
                if is_multi_drag || i == drag_idx { return None; }
                let (cx, cy) = self.metrics.node_center(n.col, n.row, n.span_cols, n.span_rows);
                ((cx - center_x).hypot(cy - center_y) < 28.).then_some(i)
            })
        } else { None };
        drag.merge_target_idx = merge_target;

        // Move anchor + every selected sibling together in exact formation!
        for &(mi, gx, gy) in &members_snapshot {
            if let Some(n) = self.nodes.get_mut(mi) {
                n.pos_x.snap(x_dip - gx);
                n.pos_y.snap(y_dip - gy);
                n.wave_x.set_target(0.0);
                n.wave_y.set_target(0.0);
            }
        }

        // Radial Drag Wave Repulsion on non-dragged neighbors
        let radius = (self.metrics.cell_w + self.metrics.gap_x) * 2.6;
        let max_push = 18.0f32;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if members_snapshot.iter().any(|&(mi, _, _)| mi == i) || merge_target == Some(i) {
                if merge_target == Some(i) {
                    n.wave_x.set_target(0.0);
                    n.wave_y.set_target(0.0);
                    n.scale.set_target(1.12);
                }
                continue;
            }
            let (cx, cy) = self.metrics.node_center(n.col, n.row, n.span_cols, n.span_rows);
            let dx = cx - center_x;
            let dy = cy - center_y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > 1.0 && dist < radius {
                let falloff = (1.0 - dist / radius).powi(2);
                let push = max_push * falloff;
                n.wave_x.set_target((dx / dist) * push);
                n.wave_y.set_target((dy / dist) * push);
            } else {
                n.wave_x.set_target(0.0);
                n.wave_y.set_target(0.0);
            }
        }
        true
    }

    fn emit_shockwave(&mut self, origin_idx: usize, col: u16, row: u16, sc: u16, sr: u16) {
        let (drop_cx, drop_cy) = self.metrics.node_center(col, row, sc, sr);
        let pitch = (self.metrics.cell_w + self.metrics.gap_x).max(1.0);
        let max_rings = 3.6f32;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.wave_x.set_target(0.0);
            n.wave_y.set_target(0.0);
            if i == origin_idx {
                continue;
            }
            let (cx, cy) = self.metrics.node_center(n.col, n.row, n.span_cols, n.span_rows);
            let dx = cx - drop_cx;
            let dy = cy - drop_cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let ring = dist / pitch;
            if dist > 1.0 && ring <= max_rings {
                let strength = 210.0 * (-ring * 0.52).exp();
                n.ripple_delay_s = (ring * 0.032).min(0.14);
                n.pending_impulse = ((dx / dist) * strength, (dy / dist) * strength);
            }
        }
    }

    /// Commits a drag drop: either merges into a folder when dropped on another icon's center,
    /// or snaps into target cell and fires the radial **Drop Shockwave Ripple**!
    pub fn end_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if !drag.active {
            if drag.collapse_selection_on_click {
                self.select_only(Some(drag.node_idx));
            }
            return false;
        }
        let idx = drag.node_idx;

        if let Some(target) = drag.merge_target_idx
            && self.nodes.get(target).is_some_and(|n| n.is_folder)
            && drag.group_members.iter().all(|m| self.nodes.get(m.node_idx).is_some_and(|n| !n.is_folder))
        {
            // 按桌面从左至右、列内从上至下追加，倒序移除避免下标漂移。
            let mut members = drag.group_members;
            members.sort_by_key(|m| (m.orig_col, m.orig_row));
            let ids: Vec<_> = members.iter().map(|m| self.nodes[m.node_idx].id.clone()).collect();
            let f = &mut self.nodes[target];
            for id in ids {
                if !f.folder_item_ids.contains(&id) { f.folder_item_ids.push(id); }
            }
            let (c, r, w, h) = (f.col, f.row, f.span_cols, f.span_rows);
            f.scale = SpringValue::entrance(1.14);
            f.scale.set_target(1.);
            let dest = target - members.iter().filter(|m| m.node_idx < target).count();
            members.sort_by_key(|m| std::cmp::Reverse(m.node_idx));
            for m in members { self.nodes.remove(m.node_idx); }
            self.hovered_idx = None;
            self.resizing_folder_idx = None;
            self.emit_shockwave(dest, c, r, w, h);
            return true;
        }

        // 0. Multi-select group drag: move ALL selected icons together preserving their (dcol, drow) formation!
        if drag.group_members.len() > 1 {
            let anchor_orig = drag
                .group_members
                .iter()
                .find(|m| m.node_idx == idx)
                .map(|m| (m.orig_col, m.orig_row))
                .or_else(|| self.nodes.get(idx).map(|n| (n.col, n.row)))
                .unwrap_or(drag.target_cell);
            let mut d_col = drag.target_cell.0 as i32 - anchor_orig.0 as i32;
            let mut d_row = drag.target_cell.1 as i32 - anchor_orig.1 as i32;

            // Clamp group delta so every member stays strictly inside the desktop grid bounds
            let cols = self.metrics.cols as i32;
            let rows = self.metrics.rows as i32;
            for m in &drag.group_members {
                let Some(n) = self.nodes.get(m.node_idx) else {
                    continue;
                };
                let min_dc = -(m.orig_col as i32);
                let max_dc = (cols - n.span_cols as i32 - m.orig_col as i32).max(min_dc);
                let min_dr = -(m.orig_row as i32);
                let max_dr = (rows - n.span_rows as i32 - m.orig_row as i32).max(min_dr);
                d_col = d_col.clamp(min_dc, max_dc);
                d_row = d_row.clamp(min_dr, max_dr);
            }

            let group_set: HashSet<usize> = drag.group_members.iter().map(|m| m.node_idx).collect();
            let mut occupied: HashSet<(u16, u16)> = HashSet::new();

            // Place all group members at their shifted formation cells first
            for m in &drag.group_members {
                if let Some(n) = self.nodes.get_mut(m.node_idx) {
                    let nc = (m.orig_col as i32 + d_col).max(0) as u16;
                    let nr = (m.orig_row as i32 + d_row).max(0) as u16;
                    n.col = nc;
                    n.row = nr;
                    Self::mark_occupied(&mut occupied, nc, nr, n.span_cols, n.span_rows);
                }
            }

            // Collect non-group nodes that are overlapped by the dropped formation, and mark untouched ones
            let mut overlapped = Vec::new();
            for (i, n) in self.nodes.iter().enumerate() {
                if group_set.contains(&i) {
                    continue;
                }
                let mut hits = false;
                'outer: for dc in 0..n.span_cols {
                    for dr in 0..n.span_rows {
                        if occupied.contains(&(n.col + dc, n.row + dr)) {
                            hits = true;
                            break 'outer;
                        }
                    }
                }
                if hits {
                    overlapped.push(i);
                } else {
                    Self::mark_occupied(&mut occupied, n.col, n.row, n.span_cols, n.span_rows);
                }
            }

            // Push overlapped non-group nodes smoothly to the nearest free cells
            for oi in overlapped {
                let (osc, osr) = (self.nodes[oi].span_cols, self.nodes[oi].span_rows);
                let free = self.next_free_rect(&occupied, osc, osr);
                Self::mark_occupied(&mut occupied, free.0, free.1, osc, osr);
                let (nx, ny) = self.metrics.cell_origin(free.0, free.1);
                if let Some(on) = self.nodes.get_mut(oi) {
                    on.col = free.0;
                    on.row = free.1;
                    on.pos_x.set_target(nx);
                    on.pos_y.set_target(ny);
                }
            }

            // Spring every group member smoothly into its final grid cell
            for m in &drag.group_members {
                if let Some(n) = self.nodes.get_mut(m.node_idx) {
                    let (tx, ty) = self.metrics.cell_origin(n.col, n.row);
                    n.pos_x.set_target(tx);
                    n.pos_y.set_target(ty);
                    n.scale = SpringValue::entrance(1.08);
                    n.scale.set_target(if self.hovered_idx == Some(m.node_idx) { 1.06 } else { 1.0 });
                }
            }
            if let Some(an) = self.nodes.get(idx) {
                let (ac, ar, asc, asr) = (an.col, an.row, an.span_cols, an.span_rows);
                self.emit_shockwave(idx, ac, ar, asc, asr);
            }
            return true;
        }

        // 1. Merge into folder if dropped directly onto merge_target_idx!
        if let Some(target_idx) = drag.merge_target_idx
            && target_idx < self.nodes.len()
            && idx < self.nodes.len()
            && target_idx != idx
            && !self.nodes[idx].is_folder
        {
            let dragged_id = self.nodes[idx].id.clone();
            if !self.nodes[target_idx].is_folder {
                // Combine two standalone icons into a brand-new 1x1 smartphone folder!
                let target_id = self.nodes[target_idx].id.clone();
                let (tc, tr) = (self.nodes[target_idx].col, self.nodes[target_idx].row);
                let (hi, lo) = if idx > target_idx { (idx, target_idx) } else { (target_idx, idx) };
                self.nodes.remove(hi);
                self.nodes.remove(lo);
                self.create_folder_from_items(tc, tr, "文件夹".to_string(), vec![target_id, dragged_id]);
                return true;
            }
        }

        let (sc, sr) = self.nodes.get(idx).map(|n| (n.span_cols, n.span_rows)).unwrap_or((1, 1));
        let target = (
            drag.target_cell.0.min(self.metrics.cols.saturating_sub(sc)),
            drag.target_cell.1.min(self.metrics.rows.saturating_sub(sr)),
        );
        let old_cell = self.nodes.get(idx).map(|n| (n.col, n.row)).unwrap_or(target);

        if sc == 1 && sr == 1 {
            if let Some(other_idx) = self
                .nodes
                .iter()
                .position(|n| n.occupies_cell(target.0, target.1))
                && other_idx != idx
                && self.nodes[other_idx].span_cols == 1
                && self.nodes[other_idx].span_rows == 1
            {
                let (ox, oy) = self.metrics.cell_origin(old_cell.0, old_cell.1);
                if let Some(other) = self.nodes.get_mut(other_idx) {
                    other.col = old_cell.0;
                    other.row = old_cell.1;
                    other.pos_x.set_target(ox);
                    other.pos_y.set_target(oy);
                }
            }
        }

        let (tx, ty) = self.metrics.cell_origin(target.0, target.1);
        if let Some(n) = self.nodes.get_mut(idx) {
            n.col = target.0;
            n.row = target.1;
        }
        // Automatically push away any icons overlapped by a dragged multi-cell folder (or icon dropped onto a folder)!
        let mut occupied: HashSet<(u16, u16)> = HashSet::new();
        Self::mark_occupied(&mut occupied, target.0, target.1, sc, sr);
        let mut overlapped = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if i == idx {
                continue;
            }
            if n.overlaps_rect(target.0, target.1, sc, sr) {
                overlapped.push(i);
            } else {
                Self::mark_occupied(&mut occupied, n.col, n.row, n.span_cols, n.span_rows);
            }
        }
        for oi in overlapped {
            let (osc, osr) = (self.nodes[oi].span_cols, self.nodes[oi].span_rows);
            let free = self.next_free_rect(&occupied, osc, osr);
            Self::mark_occupied(&mut occupied, free.0, free.1, osc, osr);
            let (nx, ny) = self.metrics.cell_origin(free.0, free.1);
            if let Some(on) = self.nodes.get_mut(oi) {
                on.col = free.0;
                on.row = free.1;
                on.pos_x.set_target(nx);
                on.pos_y.set_target(ny);
            }
        }
        if let Some(n) = self.nodes.get_mut(idx) {
            n.pos_x.set_target(tx);
            n.pos_y.set_target(ty);
            n.scale = SpringValue::entrance(1.12);
            n.scale.set_target(if self.hovered_idx == Some(idx) { 1.06 } else { 1.0 });
        }
        self.emit_shockwave(idx, target.0, target.1, sc, sr);
        true
    }

    fn folder_glass_origin_rect(n: &DesktopNode) -> (f32, f32, f32, f32) {
        Self::glass_rect(n, n.width_spring.value, n.height_spring.value)
    }

    pub fn folder_glass_target_rect(n: &DesktopNode) -> (f32, f32, f32, f32) {
        Self::glass_rect(n, n.width_spring.target, n.height_spring.target)
    }

    fn glass_rect(n: &DesktopNode, bw:f32, bh:f32) -> (f32, f32, f32, f32) {
        let bx = n.pos_x.value + n.wave_x.value;
        let by = n.pos_y.value + n.wave_y.value - n.hover.value * 4.0;
        let is_large = n.span_cols > 1 || n.span_rows > 1;
        if is_large {
            let bottom = (by + bh - 24.0).max(by + 40.0);
            (bx + 4.0, by + 4.0, (bw - 8.0).max(32.0), (bottom - (by + 4.0)).max(32.0))
        } else {
            let cx = bx + bw * 0.5;
            let gsz = 56.0;
            (cx - gsz * 0.5, by + 4.0, gsz, gsz)
        }
    }

    pub fn is_folder_overlay_open(&self) -> bool {
        self.open_folder_idx.is_some() && self.open_folder_anim.target > 0.5
    }

    pub fn open_folder_animated(&mut self, fidx: usize) {
        if let Some(n) = self.nodes.get(fidx)
            && n.is_folder
        {
            self.open_folder_origin = Self::folder_glass_origin_rect(n);
            self.open_folder_idx = Some(fidx);
            self.overlay_hovered_slot = None;
            self.overlay_scroll_y.stiffness = 320.0;
            self.overlay_scroll_y.damping = 36.0;
            self.overlay_scroll_y.snap(0.0);
            self.open_folder_anim = SpringValue::snappy(0.0);
            self.open_folder_anim.set_target(1.0);
        }
    }

    pub fn scroll_folder_overlay(&mut self, delta_dip: f32, max_scroll_dip: f32) -> bool {
        if !self.is_folder_overlay_open() {
            return false;
        }
        let next = (self.overlay_scroll_y.target + delta_dip).clamp(0.0, max_scroll_dip.max(0.0));
        if (next - self.overlay_scroll_y.target).abs() > 0.1 {
            self.overlay_scroll_y.stiffness = 320.0;
            self.overlay_scroll_y.damping = 36.0;
            self.overlay_scroll_y.set_target(next);
            true
        } else {
            false
        }
    }

    pub fn close_folder_animated(&mut self) {
        if let Some(fidx) = self.open_folder_idx {
            if let Some(n) = self.nodes.get(fidx) {
                self.open_folder_origin = Self::folder_glass_origin_rect(n);
            }
            self.overlay_hovered_slot = None;
            self.open_folder_anim.set_target(0.0);
        }
    }

    pub fn snap_folder_closed(&mut self) {
        self.open_folder_idx = None;
        self.overlay_hovered_slot = None;
        self.overlay_scroll_y.snap(0.0);
        self.open_folder_anim.snap(0.0);
    }

    /// 在推进前记录展开层，避免关闭末帧被归为可跳过的悬停帧。
    pub fn step_desktop_frame(&mut self, dt: f32) -> (bool, bool) {
        let overlay = self.open_folder_idx.is_some();
        let moving = overlay && (!self.open_folder_anim.is_settled()
            || !self.overlay_scroll_y.is_settled());
        let active = self.step(dt);
        (active, moving || (overlay && self.open_folder_idx.is_none()))
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut active = false;
        if self.open_folder_idx.is_some() {
            if self.open_folder_anim.step(dt) {
                active = true;
            }
            if self.overlay_scroll_y.step(dt) {
                active = true;
            }
            if self.open_folder_anim.target <= 0.01 && self.open_folder_anim.value <= 0.02 {
                self.open_folder_anim.snap(0.0);
                self.overlay_scroll_y.snap(0.0);
                self.open_folder_idx = None;
                self.overlay_hovered_slot = None;
                active = true;
            }
        }
        if self.resize_handle_hover.step(dt) {
            active = true;
        }
        for n in &mut self.nodes {
            if n.ripple_delay_s > 0.0 {
                n.ripple_delay_s = (n.ripple_delay_s - dt).max(0.0);
                active = true;
                if n.ripple_delay_s == 0.0 {
                    let (ix, iy) = n.pending_impulse;
                    n.pending_impulse = (0.0, 0.0);
                    n.wave_x.velocity += ix;
                    n.wave_y.velocity += iy;
                }
            }
            if n.pos_x.step(dt) { active = true; }
            if n.pos_y.step(dt) { active = true; }
            if n.width_spring.step(dt) { active = true; }
            if n.height_spring.step(dt) { active = true; }
            if n.hover.step(dt) { active = true; }
            if n.scale.step(dt) { active = true; }
            if n.wave_x.step(dt) { active = true; }
            if n.wave_y.step(dt) { active = true; }
            if n.page_slide_x.step(dt) { active = true; }
            for csp in &mut n.child_hover_springs {
                if csp.step(dt) { active = true; }
            }
        }
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items(n: usize) -> Vec<DesktopItemInput> {
        (0..n)
            .map(|i| DesktopItemInput {
                id: format!("item-{i}"),
                label: format!("App {i}"),
                path: format!("C:\\Desktop\\App{i}.lnk"),
                is_dir: false,
                is_special: i == 0,
            })
            .collect()
    }

    #[test]
    fn folder_resize_rejects_occupied_or_offscreen_targets() {
        let mut g = DesktopGridState::new(600., 500.);
        let folder = DesktopFolderInput {
            id: "folder:a".into(), title: "A".into(), col: 0, row: 0,
            span_cols: 1, span_rows: 1, item_ids: vec!["item-0".into()],
        };
        g.sync_items(sample_items(2), &HashMap::new(), &[folder], false);
        assert_eq!((g.nodes[1].col, g.nodes[1].row), (0,1));
        g.resizing_folder_idx=Some(0);
        g.begin_folder_resize_drag(0,70.,50.);
        assert!(g.update_folder_resize_drag(1,0));
        for (x,y) in [(1,1),(-1,0),(10,0),(0,10)] {
            assert!(!g.update_folder_resize_drag(x,y));
            assert_eq!((g.nodes[0].span_cols, g.nodes[0].span_rows), (2,1));
            assert_eq!((g.nodes[1].col, g.nodes[1].row), (0,1));
        }
        assert!(g.update_folder_resize_drag(0,0));
        assert!(g.end_folder_resize_drag());
        assert_eq!((g.nodes[0].span_cols, g.nodes[0].span_rows), (1,1));
    }

    #[test]
    fn desktop_sort_reserves_all_cells_and_never_partially_commits() {
        let mut g = DesktopGridState::new(490., 440.);
        let folders = [(2, 2, "App 3B"), (3, 1, "App 7B")].map(|(w, h, name)| DesktopFolderInput {
            id: format!("folder:{name}"), title: name.into(), col: 0, row: 0,
            span_cols: w, span_rows: h, item_ids: vec![if w == 2 { "item-0" } else { "item-1" }.into()],
        });
        g.sync_items(sample_items(10), &HashMap::new(), &folders, false);
        assert_eq!((g.metrics.cols, g.metrics.rows), (4, 3));
        g.metrics.cols = 5;
        for by_type in [false,true] {
            assert!(g.sort_desktop(by_type));
            for (i, n) in g.nodes.iter().enumerate() {
                assert!(n.col+n.span_cols<=g.metrics.cols && n.row+n.span_rows<=g.metrics.rows);
                assert!(!g.nodes[..i].iter().any(|other|other.overlaps_rect(n.col,n.row,n.span_cols,n.span_rows)));
            }
        }
        let before = g.nodes.iter().map(|n|(n.col,n.row)).collect::<Vec<_>>();
        g.metrics.cols = 4;
        assert!(!g.sort_desktop(false));
        assert_eq!(before, g.nodes.iter().map(|n|(n.col,n.row)).collect::<Vec<_>>());
    }

    #[test]
    fn drag_wave_repels_neighbors_and_drop_emits_phased_shockwave() {
        let mut g = DesktopGridState::new(1920.0, 1080.0);
        g.sync_items(sample_items(4), &HashMap::new(), &[], false);
        let (x0, y0) = g.metrics.cell_center(0, 0);
        let (x1, y1) = g.metrics.cell_center(0, 1);
        g.begin_drag(0, x0, y0);
        assert!(g.update_drag(x1, y1 - 30.0));
        assert!(g.nodes[1].wave_y.target > 2.0);

        let (xd, yd) = g.metrics.cell_center(2, 0);
        g.update_drag(xd, yd);
        assert!(g.end_drag());
        assert_eq!((g.nodes[0].col, g.nodes[0].row), (2, 0));

        let mut settled = false;
        for _ in 0..700 {
            if !g.step(1.0 / 180.0) {
                settled = true;
                break;
            }
        }
        assert!(settled);
    }

    #[test]
    fn multi_select_group_drag_moves_together_preserving_formation() {
        let mut g = DesktopGridState::new(1920.0, 1080.0);
        g.sync_items(
            vec![
                DesktopItemInput {
                    id: "a".into(),
                    label: "A".into(),
                    path: "C:\\Desktop\\A.txt".into(),
                    is_dir: false,
                    is_special: false,
                },
                DesktopItemInput {
                    id: "b".into(),
                    label: "B".into(),
                    path: "C:\\Desktop\\B.txt".into(),
                    is_dir: false,
                    is_special: false,
                },
                DesktopItemInput {
                    id: "c".into(),
                    label: "C".into(),
                    path: "C:\\Desktop\\C.txt".into(),
                    is_dir: false,
                    is_special: false,
                },
            ],
            &HashMap::new(),
            &[],
            false,
        );
        // Select A (0,0) and B (0,1), leave C (0,2) unselected
        g.nodes[0].selected = true;
        g.nodes[1].selected = true;
        g.nodes[2].selected = false;

        let (ax, ay) = g.metrics.cell_origin(0, 0);
        let (dx, dy) = g.metrics.cell_origin(3, 2);
        g.begin_drag_ex(0, ax + 20.0, ay + 20.0, true);
        assert!(g.update_drag(dx + 20.0, dy + 20.0));
        assert!(g.end_drag());

        // A moved to (3,2), B moved in formation to (3,3), C untouched at (0,2)
        assert_eq!((g.nodes[0].col, g.nodes[0].row), (3, 2));
        assert_eq!((g.nodes[1].col, g.nodes[1].row), (3, 3));
        assert_eq!((g.nodes[2].col, g.nodes[2].row), (0, 2));
        assert!(g.nodes[0].selected && g.nodes[1].selected);

        // Plain click without dragging collapses multi-selection to the clicked icon
        let (ax2, ay2) = g.metrics.cell_origin(3, 2);
        g.begin_drag_ex(0, ax2 + 10.0, ay2 + 10.0, true);
        assert!(!g.end_drag());
        assert!(g.nodes[0].selected);
        assert!(!g.nodes[1].selected);
    }

    #[test]
    fn group_drop_all_members_near_folder_edge_and_reload() {
        let mut g = DesktopGridState::new(1920., 1080.);
        let items = sample_items(6);
        let ids: Vec<_> = items.iter().map(|it| it.id.clone()).collect();
        g.sync_items(items, &HashMap::new(), &[], false);
        let (x, y) = g.metrics.cell_center(0, 0);
        g.begin_drag(0, x, y);
        let (x, y) = g.metrics.cell_center(0, 1);
        g.update_drag(x, y);
        assert!(g.end_drag());
        for _ in 0..180 { g.step(1. / 120.); }
        let f = g.nodes.iter().find(|n| n.is_folder).unwrap();
        let dest = (f.pos_x.value + 6., f.pos_y.value + 8.);
        let mut expected = f.folder_item_ids.clone();
        g.select_only(None); // 新建分组本身默认选中，模拟框选外部三项。
        for i in [0, 2, 3] {
            g.nodes[i].selected = true;
            expected.push(g.nodes[i].id.clone());
        }
        let (x,y) = g.metrics.cell_center(g.nodes[2].col, g.nodes[2].row);
        g.begin_drag(2,x,y);
        g.update_drag(dest.0, dest.1);
        assert!(g.end_drag());
        let saved = g.export_folders();
        assert_eq!(saved[0].item_ids, expected);
        g.sync_items(sample_items(6), &HashMap::new(), &saved, false);
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.export_folders()[0].item_ids, expected);
        assert_eq!(expected.len() + 1, ids.len());
    }

    #[test]
    fn folder_merge_corner_resize_and_inner_direct_hit_test() {
        let mut g = DesktopGridState::new(1920.0, 1080.0);
        g.sync_items(sample_items(2), &HashMap::new(), &[], false);
        // Drag item 0 onto item 1 center -> merges into a 1x1 folder!
        let (x0, y0) = g.metrics.cell_center(0, 0);
        let (x1, y1) = g.metrics.cell_center(0, 1);
        g.begin_drag(0, x0, y0);
        g.update_drag(x1, y1);
        assert!(g.end_drag());
        let fidx = g.nodes.iter().position(|n| n.is_folder).expect("folder created");
        assert_eq!(g.nodes[fidx].folder_item_ids.len(), 2);

        // Enter resize mode and drag bottom-right handle to 2x2 Large Folder
        g.resizing_folder_idx = Some(fidx);
        let (fx, fy) = g.metrics.cell_origin(g.nodes[fidx].col, g.nodes[fidx].row);
        assert_eq!(
            g.hit_test_detailed(fx + 72.0, fy + 60.0),
            DesktopHit::FolderResizeHandle(fidx)
        );
        g.begin_folder_resize_drag(fidx, fx + 72., fy + 60.);
        assert!(g.update_folder_resize_drag(1, 1));
        assert!(g.end_folder_resize_drag());
        assert_eq!((g.nodes[fidx].span_cols, g.nodes[fidx].span_rows), (2, 2));

        // Exit resize mode and verify direct single-click hit on inner item 0
        g.resizing_folder_idx = None;
        for _ in 0..400 {
            g.step(1.0 / 180.0);
        }
        let hit = g.hit_test_detailed(fx + 28.0, fy + 28.0);
        assert_eq!(hit, DesktopHit::FolderInnerItem(fidx, 0));

        // Verify 6x6 Large Folder span + inline rename!
        assert!(g.set_folder_span(fidx, 6, 6));
        assert_eq!((g.nodes[fidx].span_cols, g.nodes[fidx].span_rows), (6, 6));
        assert_eq!(g.nodes[fidx].folder_inner_grid(), (8, 8));
        g.begin_folder_rename(fidx);
        g.rename_buffer = "剪辑工具".to_string();
        assert!(g.commit_folder_rename());
        assert_eq!(g.nodes[fidx].label, "剪辑工具");
    }

    #[test]
    fn precise_wheel_tracks_target_direction_time_and_multiple_detents() {
        use std::time::{Duration, Instant};
        let mut g = DesktopGridState::new(1920., 1080.);
        let items = sample_items(64);
        let folders: Vec<_> = items.chunks(32).enumerate().map(|(i, group)| DesktopFolderInput {
            id: format!("folder:{i}"), title: format!("folder {i}"), col: (i * 2) as u16,
            row: 0, span_cols: 2, span_rows: 2,
            item_ids: group.iter().map(|item| item.id.clone()).collect(),
        }).collect();
        g.sync_items(items, &HashMap::new(), &folders, false);
        let now = Instant::now();
        for _ in 0..3 { assert!(!g.wheel_folder(Some(0), -30, now)); }
        assert!(!g.wheel_folder(Some(1), -30, now));
        assert!(!g.wheel_folder(Some(0), -90, now));
        let later = now + Duration::from_millis(300);
        assert!(!g.wheel_folder(Some(0), -30, later));
        assert!(g.wheel_folder(Some(0), -105, later));
        assert_eq!(g.nodes[0].folder_page, 1);
        assert!(g.wheel_folder(Some(0), -225, later));
        assert_eq!(g.nodes[0].folder_page, 3);
        assert!(!g.wheel_folder(Some(0), -90, later));
        assert!(g.wheel_folder(Some(0), 120, later));
        assert_eq!(g.nodes[0].folder_page, 2);
        assert_eq!(g.nodes[0].page_slide_x.target, 2.);
        assert!(!g.wheel_folder(Some(0), 80, later));
        assert!(!g.wheel_folder(None, 20, later));
        assert!(!g.wheel_folder(Some(0), 40, later));
    }

    #[test]
    fn large_folder_more_slot_and_smooth_close_animation() {
        let mut g = DesktopGridState::new(1920.0, 1080.0);
        let items = sample_items(12);
        let ids: Vec<String> = items.iter().map(|it| it.id.clone()).collect();
        g.sync_items(
            items,
            &HashMap::new(),
            &[DesktopFolderInput {
                id: "folder:1".into(),
                title: "大文件夹".into(),
                col: 0,
                row: 0,
                span_cols: 2,
                span_rows: 2,
                item_ids: ids,
            }],
            false,
        );
        let fidx = 0;
        assert_eq!(g.nodes[fidx].folder_inner_grid(), (3, 3));
        let (fx, fy) = g.metrics.cell_origin(0, 0);
        let (fw, fh) = g.metrics.span_size(2, 2);
        // Top-left inner item hits FolderInnerItem(0, 0)
        assert_eq!(g.hit_test_detailed(fx + 26.0, fy + 26.0), DesktopHit::FolderInnerItem(fidx, 0));
        // Bottom-right slot of overflowing 3x3 large folder hits FolderMore(0)
        assert_eq!(
            g.hit_test_detailed(fx + fw - 26.0, fy + fh - 42.0),
            DesktopHit::FolderMore(fidx)
        );
        // 滑到一半时左上角仍属于旧页，右半边已经是新页。
        assert!(g.scroll_folder_page(fidx, 1));
        assert_eq!(g.nodes[fidx].page_slide_x.value, 0.);
        g.nodes[fidx].page_slide_x.value = 0.5;
        assert_eq!(g.hit_test_detailed(fx + fw * 0.5 + 12., fy + 26.), DesktopHit::FolderInnerItem(fidx, 8));
        assert_eq!(g.hit_test_detailed(fx + 26., fy + 26.), DesktopHit::FolderInnerItem(fidx, 1));
        assert!(g.scroll_folder_page(fidx, -1));
        assert_eq!(g.nodes[fidx].page_slide_x.value, 0.5);
        assert_eq!(g.nodes[fidx].page_slide_x.target, 0.);
        g.nodes[fidx].page_slide_x.snap(1.);
        assert_eq!(g.hit_test_detailed(fx + fw - 26., fy + fh - 42.), DesktopHit::Node(fidx));
        // Open and close smoothly without snapping immediately
        g.open_folder_animated(fidx);
        assert!(g.is_folder_overlay_open());
        for _ in 0..120 {
            g.step(1.0 / 180.0);
        }
        assert!(g.open_folder_anim.value > 0.9);
        g.close_folder_animated();
        assert!(!g.is_folder_overlay_open());
        assert_eq!(g.open_folder_idx, Some(fidx));
        for _ in 0..240 {
            if !g.step(1.0 / 180.0) {
                break;
            }
        }
        assert_eq!(g.open_folder_idx, None);
        // 外部点击后没有任何悬停事件，最后一次绘制也必须恢复原图标。
        for hz in [30., 60., 144., 180., 240.] {
            for start in [0., 0.01, 0.45, 1.] {
                g.open_folder_animated(fidx);
                g.open_folder_anim.snap(start);
                g.close_folder_animated();
                let mut displayed = Some(fidx);
                for _ in 0..500 {
                    let (active, required) = g.step_desktop_frame(1. / hz);
                    if required {
                        displayed = g.open_folder_idx;
                    }
                    if !active { break; }
                }
                assert_eq!(displayed, None, "hz={hz} start={start}");
                assert!(!g.step_desktop_frame(1. / hz).1);
            }
        }
    }
}


#[test]
fn folder_pages_cover_every_item_and_keep_last_slot() {
    assert_eq!(FolderPages::grid(3, 1), (4, 1));
    assert_eq!(FolderPages::grid(1, 4), (1, 5));
    for total in 0..100 {
        let pages = FolderPages::new(total, 9, 0.45);
        let all: Vec<_> = (0..pages.count).flat_map(|i| pages.items(i)).collect();
        assert_eq!(all, (0..total).collect::<Vec<_>>());
        assert!(pages.items(pages.count - 1).len() <= 9);
    }
    assert_eq!(FolderPages::new(17, 9, 1.).items(1), 8..17);
    assert_eq!(FolderPages::new(18, 9, 1.5).visible(), 1..=2);
}
