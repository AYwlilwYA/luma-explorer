//! Unified Tile Grid & Drag-Reorder / Cross-Zone Transfer Board (`luma-ui::tile_grid`) —
//! Single Source of Truth shared by:
//! - Start Menu App Tile Grid (`edit_mode = false`)
//! - Control Center & Status Bar Drag-and-Drop Customizer (`edit_mode = true`)
//!
//! Fixes the exact start-point & landing-point animation defects of hardcoded drag UIs:
//! - **Exact Grab Offset**: Picking up a tile preserves `(mx - tile_x, my - tile_y)` so it never jumps.
//! - **Live Reflow + Drop Placeholder**: Neighboring tiles spring-glide around the live insertion index
//!   while a crisp dashed/tinted slot marks the exact landing target.
//! - **Exact-Landing Drop**: On release, the tile's `x_spring`/`y_spring` start at the exact release
//!   coordinates `(drag_x, drag_y)` and smoothly spring-fly directly into the target slot `(slot_x, slot_y)`.
//! - **Exact-Origin Cross-Zone Flight**: Clicking `-` to remove or clicking a pool tile to add carries
//!   its exact current `(x_spring, y_spring)` screen position into the destination zone so it flies
//!   smoothly from its old slot straight into its new slot!

use crate::motion::{SpringValue, effective_motion_level};
use crate::theme::Rgba;
use crate::widgets::RectF;

#[derive(Debug, Clone)]
pub struct LumaTileItem {
    pub id: String,
    pub label: String,
    pub glyph: String,
    pub accent: Rgba,
    pub x_spring: SpringValue,
    pub y_spring: SpringValue,
    pub width_spring: SpringValue,
    pub height_spring: SpringValue,
    pub scale_spring: SpringValue,
    pub initialized: bool,
}

impl LumaTileItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>, glyph: impl Into<String>, accent: Rgba) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            glyph: glyph.into(),
            accent,
            x_spring: SpringValue::snappy(0.0),
            y_spring: SpringValue::snappy(0.0),
            width_spring: SpringValue::snappy(0.),
            height_spring: SpringValue::snappy(0.),
            scale_spring: SpringValue::snappy(1.0),
            initialized: false,
        }
    }

    pub fn snap_to(&mut self, x: f32, y: f32) {
        self.x_spring.snap(x);
        self.y_spring.snap(y);
        self.initialized = true;
    }

    pub fn fly_rect(&mut self, r: RectF) -> RectF {
        let initial = !self.initialized || effective_motion_level() == 0;
        self.fly_to(r.x,r.y);
        for (s,to) in [(&mut self.width_spring,r.w),(&mut self.height_spring,r.h)] {
            if initial { s.snap(to); } else { s.set_target(to); }
        }
        RectF::new(self.x_spring.value,self.y_spring.value,self.width_spring.value.max(1.),self.height_spring.value.max(1.))
    }

    pub fn fly_to(&mut self, x: f32, y: f32) {
        if !self.initialized || effective_motion_level() == 0 {
            self.snap_to(x, y);
        } else {
            self.x_spring.set_target(x);
            self.y_spring.set_target(y);
        }
    }
}

/// Active drag session holding exact grab offset and live coordinates.
#[derive(Debug, Clone)]
pub struct TileDragState {
    pub item: LumaTileItem,
    /// `true` if dragged from active zone, `false` if dragged from pool.
    pub from_active: bool,
    pub grab_dx: f32,
    pub grab_dy: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub tile_w: f32,
    pub tile_h: f32,
    /// Live insertion index inside `active_items` when hovering over active zone.
    pub hover_insert_idx: Option<usize>,
}

/// Reusable dual-zone (Active Grid + Available Pool) drag-reorder & cross-zone flight board.
/// Set `edit_mode = false` for Start Menu App Tiles; `edit_mode = true` for Control Center /
/// Status Bar customizer!
#[derive(Debug, Clone)]
pub struct LumaReorderBoard {
    pub active_items: Vec<LumaTileItem>,
    pub pool_items: Vec<LumaTileItem>,
    pub edit_mode: bool,
    pub columns: usize,
    pub drag: Option<TileDragState>,
    pub active_bounds: RectF,
    pub pool_bounds: RectF,
    pub tile_w: f32,
    pub tile_h: f32,
    pub gap: f32,
}

impl Default for LumaReorderBoard {
    fn default() -> Self {
        Self::sample_control_center_customizer()
    }
}

impl LumaReorderBoard {
    pub fn sample_control_center_customizer() -> Self {
        let active = vec![
            LumaTileItem::new("wlan", "WLAN", "W", Rgba::from_u8(96, 165, 250, 255)),
            LumaTileItem::new("bt", "蓝牙", "B", Rgba::from_u8(129, 140, 248, 255)),
            LumaTileItem::new("flight", "飞行模式", "F", Rgba::from_u8(56, 189, 248, 255)),
            LumaTileItem::new("night", "夜间模式", "N", Rgba::from_u8(167, 139, 250, 255)),
            LumaTileItem::new("saver", "省电模式", "P", Rgba::from_u8(52, 211, 153, 255)),
            LumaTileItem::new("hotspot", "移动热点", "H", Rgba::from_u8(251, 191, 36, 255)),
            LumaTileItem::new("snip", "截屏", "S", Rgba::from_u8(244, 114, 182, 255)),
            LumaTileItem::new("mic", "麦克风", "M", Rgba::from_u8(251, 146, 60, 255)),
        ];
        let pool = vec![
            LumaTileItem::new("share", "就近共享", "共", Rgba::from_u8(96, 165, 250, 255)),
            LumaTileItem::new("theme", "深浅主题", "主", Rgba::from_u8(167, 139, 250, 255)),
            LumaTileItem::new("project", "投影", "投", Rgba::from_u8(52, 211, 153, 255)),
            LumaTileItem::new("taskmgr", "任务管理", "任", Rgba::from_u8(251, 191, 36, 255)),
        ];
        Self {
            active_items: active,
            pool_items: pool,
            edit_mode: true,
            columns: 4,
            drag: None,
            active_bounds: RectF::default(),
            pool_bounds: RectF::default(),
            tile_w: 92.0,
            tile_h: 58.0,
            gap: 8.0,
        }
    }

    pub fn slot_pos(&self, origin: RectF, idx: usize) -> (f32, f32) {
        let cols = self.columns.max(1);
        let col = idx % cols;
        let row = idx / cols;
        (
            origin.x + col as f32 * (self.tile_w + self.gap),
            origin.y + row as f32 * (self.tile_h + self.gap),
        )
    }

    /// Recomputes spring targets for all active and pool tiles inside `active_origin` and `pool_origin`.
    pub fn sync_layout(&mut self, active_origin: RectF, pool_origin: RectF) {
        let cols = self.columns.max(1);
        self.tile_w = ((active_origin.w - self.gap * (cols.saturating_sub(1) as f32)) / cols as f32)
            .clamp(68.0, 128.0);
        self.tile_h = 56.0;
        self.active_bounds = active_origin;
        self.pool_bounds = pool_origin;

        let insert_gap = self.drag.as_ref().and_then(|d| d.hover_insert_idx);
        for (i, item) in self.active_items.iter_mut().enumerate() {
            let visual_slot = if let Some(gap_i) = insert_gap {
                if i >= gap_i { i + 1 } else { i }
            } else {
                i
            };
            let (tx, ty) = Self::calc_slot(active_origin, cols, self.tile_w, self.tile_h, self.gap, visual_slot);
            item.fly_to(tx, ty);
            item.scale_spring.set_target(1.0);
        }
        for (i, item) in self.pool_items.iter_mut().enumerate() {
            let (tx, ty) = Self::calc_slot(pool_origin, cols, self.tile_w, self.tile_h, self.gap, i);
            item.fly_to(tx, ty);
            item.scale_spring.set_target(1.0);
        }
    }

    fn calc_slot(origin: RectF, cols: usize, tw: f32, th: f32, gap: f32, idx: usize) -> (f32, f32) {
        let col = idx % cols;
        let row = idx / cols;
        (origin.x + col as f32 * (tw + gap), origin.y + row as f32 * (th + gap))
    }

    /// Starts dragging a tile from either `active_items` or `pool_items`, or handles `-` remove / pool click.
    /// Returns `true` if the pointer press was consumed by this board.
    pub fn on_pointer_down(&mut self, mx: f32, my: f32) -> bool {
        if !self.edit_mode {
            return false;
        }
        // 1) Check `-` remove badge on active tiles first (exact-origin cross-zone flight to pool!)
        for i in 0..self.active_items.len() {
            let x = self.active_items[i].x_spring.value;
            let y = self.active_items[i].y_spring.value;
            let badge = RectF::new(x + self.tile_w - 20.0, y + 3.0, 17.0, 17.0);
            if badge.contains(mx, my) {
                if self.active_items.len() > 1 {
                    let mut item = self.active_items.remove(i);
                    // Preserve exact current `(x, y)` so it flies cleanly from active slot into pool slot!
                    item.scale_spring.set_target(1.0);
                    self.pool_items.push(item);
                }
                return true;
            }
        }
        // 2) Check drag start on active tiles (preserve exact grab offset!)
        for i in 0..self.active_items.len() {
            let r = RectF::new(
                self.active_items[i].x_spring.value,
                self.active_items[i].y_spring.value,
                self.tile_w,
                self.tile_h,
            );
            if r.contains(mx, my) {
                let mut item = self.active_items.remove(i);
                item.scale_spring.set_target(1.06);
                self.drag = Some(TileDragState {
                    item,
                    from_active: true,
                    grab_dx: mx - r.x,
                    grab_dy: my - r.y,
                    cur_x: r.x,
                    cur_y: r.y,
                    tile_w: self.tile_w,
                    tile_h: self.tile_h,
                    hover_insert_idx: Some(i),
                });
                return true;
            }
        }
        // 3) Check drag/click on pool tiles (can either click to fly into active grid OR drag directly!)
        for i in 0..self.pool_items.len() {
            let r = RectF::new(
                self.pool_items[i].x_spring.value,
                self.pool_items[i].y_spring.value,
                self.tile_w,
                self.tile_h,
            );
            if r.contains(mx, my) {
                let mut item = self.pool_items.remove(i);
                item.scale_spring.set_target(1.06);
                self.drag = Some(TileDragState {
                    item,
                    from_active: false,
                    grab_dx: mx - r.x,
                    grab_dy: my - r.y,
                    cur_x: r.x,
                    cur_y: r.y,
                    tile_w: self.tile_w,
                    tile_h: self.tile_h,
                    hover_insert_idx: None,
                });
                return true;
            }
        }
        false
    }

    /// Updates live drag coordinates and real-time neighbor reflow insertion index.
    pub fn on_pointer_move(&mut self, mx: f32, my: f32) -> bool {
        let Some(ref mut d) = self.drag else {
            return false;
        };
        d.cur_x = mx - d.grab_dx;
        d.cur_y = my - d.grab_dy;
        let cx = d.cur_x + d.tile_w * 0.5;
        let cy = d.cur_y + d.tile_h * 0.5;

        // Expand hit test slightly around active_bounds for forgiving drops
        let zone = RectF::new(
            self.active_bounds.x - 16.0,
            self.active_bounds.y - 16.0,
            self.active_bounds.w + 32.0,
            self.active_bounds.h + 32.0,
        );
        if zone.contains(cx, cy) {
            let cols = self.columns.max(1);
            let step_x = (self.tile_w + self.gap).max(1.0);
            let step_y = (self.tile_h + self.gap).max(1.0);
            let col = ((cx - self.active_bounds.x) / step_x).floor().clamp(0.0, (cols - 1) as f32) as usize;
            let row = ((cy - self.active_bounds.y) / step_y).floor().max(0.0) as usize;
            let raw_idx = row * cols + col;
            d.hover_insert_idx = Some(raw_idx.min(self.active_items.len()));
        } else {
            d.hover_insert_idx = None;
        }
        true
    }

    /// Releases the dragged tile, seeding its springs at the EXACT release position `(cur_x, cur_y)`
    /// so it smoothly flies straight into its exact destination slot!
    pub fn on_pointer_up(&mut self) -> bool {
        let Some(mut d) = self.drag.take() else {
            return false;
        };
        // Seed exact start position = exact release position (fixes wrong start/landing point!)
        d.item.x_spring.snap(d.cur_x);
        d.item.y_spring.snap(d.cur_y);
        d.item.initialized = true;
        d.item.scale_spring.set_target(1.0);

        if let Some(ins_idx) = d.hover_insert_idx {
            let idx = ins_idx.min(self.active_items.len());
            self.active_items.insert(idx, d.item);
        } else if !d.from_active {
            // Simple click on a pool tile (didn't drag far) -> smoothly fly into active grid!
            let moved = (d.cur_x - d.item.x_spring.target).hypot(d.cur_y - d.item.y_spring.target);
            if moved < 10.0 {
                self.active_items.push(d.item);
            } else {
                self.pool_items.push(d.item);
            }
        } else {
            // Dragged out of active zone into pool
            if !self.active_items.is_empty() {
                self.pool_items.push(d.item);
            } else {
                self.active_items.push(d.item);
            }
        }
        true
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for it in self.active_items.iter_mut().chain(self.pool_items.iter_mut()) {
            active |= it.width_spring.step(dt);
            active |= it.height_spring.step(dt);
            if it.x_spring.step(dt) { active = true; }
            if it.y_spring.step(dt) { active = true; }
            if it.scale_spring.step(dt) { active = true; }
        }
        if let Some(ref mut d) = self.drag {
            if d.item.scale_spring.step(dt) { active = true; }
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.drag.is_some()
            || self.active_items.iter().chain(self.pool_items.iter()).any(|it| {
                !it.width_spring.is_settled() || !it.height_spring.is_settled() || !it.x_spring.is_settled() || !it.y_spring.is_settled() || !it.scale_spring.is_settled()
            })
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaReorderBoard, LumaTileItem};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    impl LumaCanvas {
        fn draw_one_tile(
            &self,
            item: &LumaTileItem,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            scale: f32,
            show_remove: bool,
            elevated: bool,
            corner_radius: f32,
            palette: &LumaPalette,
            cursor: Option<(f32, f32)>,
            alpha: f32,
        ) {
            let sw = w * scale;
            let sh = h * scale;
            let r = RectF::new(x - (sw - w) * 0.5, y - (sh - h) * 0.5, sw, sh);
            if elevated {
                self.fill_rounded(
                    RectF::new(r.x - 3.0, r.y + 6.0, r.w + 6.0, r.h + 4.0),
                    corner_radius + 2.0,
                    Rgba::new(0.0, 0.0, 0.0, 0.42 * alpha),
                );
            }
            let hov = !elevated && cursor.map(|(mx, my)| r.contains(mx, my)).unwrap_or(false);
            let bg = if elevated {
                palette.card_hover
            } else if hov {
                palette.card_hover
            } else {
                palette.pill_bg.mul_alpha(0.85)
            };
            self.fill_rounded(r, corner_radius, bg.mul_alpha(alpha));
            self.stroke_rounded(
                r,
                corner_radius,
                if elevated { 1.3 } else { 1.0 },
                if elevated { palette.accent.with_alpha(0.85 * alpha) } else { palette.card_border_hover.mul_alpha(alpha * 0.85) },
            );
            if !elevated {
                self.draw_proximity_reveal(r, corner_radius, palette, alpha, false);
            }

            // Icon pill + label
            let badge = RectF::new(r.x + (r.w - 22.0) * 0.5, r.y + 8.0, 22.0, 22.0);
            self.fill_rounded(badge, 6.0, item.accent.mul_alpha(alpha * 0.9));
            self.draw_text_centered(&item.glyph, badge, TextStyle::Badge, palette.text_on_accent.mul_alpha(alpha));
            self.draw_text_centered(
                &item.label,
                RectF::new(r.x + 4.0, r.y + 34.0, (r.w - 8.0).max(16.0), 16.0),
                TextStyle::Caption,
                palette.text_primary.mul_alpha(alpha),
            );

            // `-` remove badge in edit mode
            if show_remove {
                let rm = RectF::new(r.right() - 18.0, r.y + 3.0, 15.0, 15.0);
                let rm_hov = cursor.map(|(mx, my)| rm.contains(mx, my)).unwrap_or(false);
                self.fill_rounded(
                    rm,
                    7.5,
                    if rm_hov { palette.danger } else { palette.text_secondary.mul_alpha(0.75) }.mul_alpha(alpha),
                );
                self.draw_line(
                    rm.x + 4.0,
                    rm.y + rm.h * 0.5,
                    rm.right() - 4.0,
                    rm.y + rm.h * 0.5,
                    1.6,
                    palette.window_bg.mul_alpha(alpha),
                );
            }
        }

        /// Draws the dual-zone `LumaReorderBoard` (active drag-reorder grid + available pool)
        /// with exact drop placeholder and elevated floating dragged tile on top.
        pub fn draw_reorder_board(
            &self,
            board: &mut LumaReorderBoard,
            active_origin: RectF,
            pool_origin: RectF,
            corner_radius: f32,
            palette: &LumaPalette,
            cursor: Option<(f32, f32)>,
            alpha: f32,
        ) {
            board.sync_layout(active_origin, pool_origin);
            let tw = board.tile_w;
            let th = board.tile_h;

            // Draw live drop placeholder slot when dragging over active grid
            if let Some(ref d) = board.drag
                && let Some(gap_i) = d.hover_insert_idx
            {
                let (gx, gy) = board.slot_pos(active_origin, gap_i);
                let pr = RectF::new(gx, gy, tw, th);
                self.fill_rounded(pr, corner_radius, palette.accent_soft.mul_alpha(0.65 * alpha));
                self.stroke_rounded(pr, corner_radius, 1.4, palette.accent.with_alpha(0.75 * alpha));
            }

            // Draw active tiles
            for it in &board.active_items {
                self.draw_one_tile(
                    it,
                    it.x_spring.value,
                    it.y_spring.value,
                    tw,
                    th,
                    it.scale_spring.value,
                    board.edit_mode && board.active_items.len() > 1,
                    false,
                    corner_radius,
                    palette,
                    cursor,
                    alpha,
                );
            }

            // Draw pool tiles
            for it in &board.pool_items {
                self.draw_one_tile(
                    it,
                    it.x_spring.value,
                    it.y_spring.value,
                    tw,
                    th,
                    it.scale_spring.value,
                    false,
                    false,
                    corner_radius,
                    palette,
                    cursor,
                    alpha * 0.9,
                );
            }

            // Draw actively dragged tile on top with elevated 3D shadow and exact cursor grab offset
            if let Some(ref d) = board.drag {
                self.draw_one_tile(
                    &d.item,
                    d.cur_x,
                    d.cur_y,
                    d.tile_w,
                    d.tile_h,
                    d.item.scale_spring.value,
                    false,
                    true,
                    corner_radius,
                    palette,
                    None,
                    alpha,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_board_preserves_exact_drag_release_origin_and_cross_zone_flight() {
        let mut board = LumaReorderBoard::sample_control_center_customizer();
        let active_r = RectF::new(20.0, 20.0, 400.0, 140.0);
        let pool_r = RectF::new(20.0, 190.0, 400.0, 80.0);
        board.sync_layout(active_r, pool_r);
        let orig_first_id = board.active_items[0].id.clone();

        // Grab tile 0 at (35, 35)
        assert!(board.on_pointer_down(35.0, 35.0));
        assert!(board.drag.is_some());
        // Drag over slot 2
        board.on_pointer_move(250.0, 45.0);
        assert!(board.drag.as_ref().unwrap().hover_insert_idx.is_some());
        let rel_x = board.drag.as_ref().unwrap().cur_x;
        // Drop -> tile must start flying from exact release position `rel_x`!
        assert!(board.on_pointer_up());
        let landed = board.active_items.iter().find(|it| it.id == orig_first_id).unwrap();
        assert!((landed.x_spring.value - rel_x).abs() < 0.01);
        board.sync_layout(active_r, pool_r);
        for _ in 0..45 {
            board.tick(1.0 / 60.0);
        }
        assert!(board.active_items.len() == 8);
    }
}
