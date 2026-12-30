//! Unified Standard Tab Bar component (`luma-ui::tab_bar`) — Single Source of Truth shared by
//! `luma-files` (File Manager) and `luma-ui-studio` (Preview & Live Tuner).
//!
//! Features:
//! - Sleek modern Win11 / Arc / Chrome tab styling: recessed tray, elevated glass active tab,
//!   subtle top specular rim, dividers only between inactive tabs, crisp `×` and `+` buttons
//! - Full horizontal **drag-to-reorder** with live neighbor spring dodging & exact release-point snap-back
//! - Responsive tab width clamping (`118..168 DIP`) + horizontal scroll math (`compute_tab_strip_layout`)
//! - Shared `LumaTabVisualTokens` so File Manager and UI Studio share 100% identical visuals

use crate::motion::{SpringValue, effective_motion_level};
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;

/// Shared visual tokens for ALL Tab Bars across `luma-files` and `luma-ui-studio`.
#[derive(Debug, Clone, Copy)]
pub struct LumaTabVisualTokens {
    pub strip_bg: Rgba,
    pub active_bg: Rgba,
    pub inactive_bg: Rgba,
    pub hover_bg: Rgba,
    pub border: Rgba,
    pub specular_top: Rgba,
    pub accent: Rgba,
    pub text_active: Rgba,
    pub text_inactive: Rgba,
    pub corner_radius: f32,
    pub tab_gap: f32,
    pub min_tab_w: f32,
    pub max_tab_w: f32,
}

impl LumaTabVisualTokens {
    pub fn from_palette(p: &LumaPalette) -> Self {
        Self {
            strip_bg: p.window_bg.lerp(p.sidebar_bg, 0.55),
            active_bg: p.card_bg.lerp(p.card_hover, 0.22).with_alpha(1.0),
            inactive_bg: p.window_bg.lerp(p.card_bg, 0.42),
            hover_bg: p.card_bg.lerp(p.card_hover, 0.55),
            border: p.card_border,
            specular_top: p.specular_top,
            accent: p.accent,
            text_active: p.text_primary,
            text_inactive: p.text_secondary,
            corner_radius: 8.0,
            tab_gap: 4.0,
            min_tab_w: 118.0,
            max_tab_w: 176.0,
        }
    }
}

/// Shared responsive tab-strip geometry calculation used by both `luma-files` and `luma-ui-studio`.
#[derive(Debug, Clone, Copy)]
pub struct TabStripLayout {
    pub tab_width: f32,
    pub tab_gap: f32,
    pub total_width: f32,
    pub max_scroll_x: f32,
    pub clamped_scroll_x: f32,
}

pub fn compute_tab_strip_layout(strip_w: f32, tab_count: usize, scroll_x: f32) -> TabStripLayout {
    let tab_gap = 4.0f32;
    let n = tab_count.max(1);
    let tw = ((strip_w - tab_gap * (n.saturating_sub(1) as f32)) / n as f32).clamp(118.0, 176.0);
    let total_w = n as f32 * tw + (n.saturating_sub(1) as f32) * tab_gap;
    let max_scroll = (total_w - strip_w).max(0.0);
    TabStripLayout {
        tab_width: tw,
        tab_gap,
        total_width: total_w,
        max_scroll_x: max_scroll,
        clamped_scroll_x: scroll_x.clamp(0.0, max_scroll),
    }
}

/// 用标签 ID 保存位移，这样一帧跨过多个标签或中途反向都能从当前画面接续。
#[derive(Default, Debug, Clone)]
pub struct TabSlides(std::collections::HashMap<u64, SpringValue>);

impl TabSlides {
    pub fn offset(&self, id: u64) -> f32 {
        self.0.get(&id).map_or(0., |s| s.value)
    }
    pub fn shift(&mut self, id: u64, delta: f32) {
        let spring = self.0.entry(id).or_insert_with(|| SpringValue::snappy(0.));
        spring.value += delta;
        spring.stiffness = 560.;
        spring.damping = 43.;
    }
    pub fn release(&mut self, id: u64, offset: f32) {
        self.0.remove(&id);
        if offset.abs() > 0.01 { self.shift(id, offset); }
    }
    pub fn active(&self) -> bool { !self.0.is_empty() }
    pub fn tick(&mut self, dt: f32) -> bool {
        let redraw = self.active();
        self.0.retain(|_, s| s.step(dt));
        redraw
    }
}

impl TabStripLayout {
    pub fn pitch(self) -> f32 { self.tab_width + self.tab_gap }
    /// 目标按标签中心越过相邻槽位的中线换位，不依赖事件频率。
    pub fn drag_slot(self, local_left: f32, viewport: f32, count: usize) -> (usize, f32) {
        let left = local_left.clamp(0., (viewport.min(self.total_width) - self.tab_width).max(0.));
        let x = left + self.clamped_scroll_x;
        let index = ((x / self.pitch()).round() as usize).min(count.saturating_sub(1));
        (index, x - index as f32 * self.pitch())
    }
    pub fn scroll_edge(self, pointer: f32, viewport: f32, dt: f32) -> f32 {
        let speed = ((pointer - viewport + 26.) / 26.).clamp(0.,1.) - ((26. - pointer) / 26.).clamp(0.,1.);
        (self.clamped_scroll_x + speed * dt.min(0.04) * 740.).clamp(0., self.max_scroll_x)
    }
}

#[test]
fn tab157_skips_slots_without_covering_add_or_jumping_on_reverse() {
    let layout = compute_tab_strip_layout(1250., 5, 0.);
    assert_eq!(layout.drag_slot(540., 1250., 5), (3, 0.));
    assert_eq!(layout.drag_slot(1500., 1250., 5), (4, 0.));
    let mut motion = TabSlides::default();
    motion.shift(11, layout.pitch());
    motion.shift(11, -layout.pitch());
    assert_eq!(motion.offset(11), 0.);
    let narrow = compute_tab_strip_layout(360., 10, 0.);
    assert!(narrow.scroll_edge(359., 360., 0.016) > 0.);
    let (i, dx) = narrow.drag_slot(500., 360., 10);
    assert_eq!(i as f32 * narrow.pitch() + dx + narrow.tab_width, 360.);
}

/// 以实际绘制的标签中心为分界，包含水平滚动后移出视口的标签。
pub fn drop_index(rects: &[(f32, f32)], x: f32) -> usize {
    rects.iter().filter(|&&(left, width)| left + width * 0.5 <= x).count()
}

#[test]
fn drop_uses_tab_centers_including_scrolled_tabs() {
    assert_eq!(drop_index(&[(10., 176.)], 360.), 1);
    let scrolled = [(-135., 118.), (-13., 118.), (109., 118.)];
    assert_eq!(drop_index(&scrolled, 15.), 1);
    assert_eq!(drop_index(&scrolled, 46.), 2);
    assert_eq!(drop_index(&scrolled, 290.), 3);
    assert_eq!(drop_index(&[], 50.), 0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabIconKind {
    ThisPc,
    Folder,
    Downloads,
    Code,
    Network,
}

#[derive(Debug, Clone)]
pub struct LumaTabItem {
    pub id: u64,
    pub title: String,
    pub icon: TabIconKind,
    pub pinned: bool,
    pub x_spring: SpringValue,
    pub w_spring: SpringValue,
    pub presence: SpringValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabBarHitKind {
    Select(usize),
    Close(usize),
    NewTab,
}

#[derive(Debug, Clone, Copy)]
pub struct TabBarHit {
    pub rect: RectF,
    pub kind: TabBarHitKind,
}

/// Stateful standard Tab Bar with smooth spring reflow and horizontal drag-to-reorder.
#[derive(Debug, Clone)]
pub struct LumaTabBar {
    pub tabs: Vec<LumaTabItem>,
    pub active_idx: usize,
    pub next_id: u64,
    pub scroll_x: f32,
    // Live drag-to-reorder & tear-off state
    pub dragging_idx: Option<usize>,
    pub drag_detached: bool,
    drag_grab_offset_x: f32,
    drag_start_x: f32,
    drag_pointer_x: f32,
    drag_start_y: f32,
    drag_pointer_y: f32,
    last_bar_rect: RectF,
    last_strip_left: f32,
    last_tab_w: f32,
    last_tab_gap: f32,
}

impl Default for LumaTabBar {
    fn default() -> Self {
        let mut bar = Self {
            tabs: Vec::new(),
            active_idx: 0,
            next_id: 1,
            scroll_x: 0.0,
            dragging_idx: None,
            drag_detached: false,
            drag_grab_offset_x: 0.0,
            drag_start_x: 0.0,
            drag_pointer_x: 0.0,
            drag_start_y: 0.0,
            drag_pointer_y: 0.0,
            last_bar_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            last_strip_left: 0.0,
            last_tab_w: 150.0,
            last_tab_gap: 4.0,
        };
        bar.add_tab("此电脑", TabIconKind::ThisPc, false);
        bar.add_tab("下载", TabIconKind::Downloads, false);
        bar.add_tab("my-shell", TabIconKind::Code, false);
        bar.active_idx = 0;
        bar
    }
}

impl LumaTabBar {
    pub fn add_tab(&mut self, title: impl Into<String>, icon: TabIconKind, animate: bool) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let start_x = self.tabs.last().map(|t| t.x_spring.target + t.w_spring.target).unwrap_or(0.0);
        let mut item = LumaTabItem {
            id,
            title: title.into(),
            icon,
            pinned: false,
            x_spring: SpringValue::snappy(start_x),
            w_spring: SpringValue::snappy(if animate { 48.0 } else { 150.0 }),
            presence: SpringValue::snappy(if animate && effective_motion_level() > 0 { 0.0 } else { 1.0 }),
        };
        item.presence.set_target(1.0);
        self.tabs.push(item);
        self.active_idx = self.tabs.len() - 1;
        self.active_idx
    }

    pub fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        self.dragging_idx = None;
        self.drag_detached = false;
        self.tabs.remove(idx);
        if self.active_idx >= self.tabs.len() {
            self.active_idx = self.tabs.len() - 1;
        } else if idx < self.active_idx {
            self.active_idx = self.active_idx.saturating_sub(1);
        }
    }

    pub fn select(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active_idx = idx;
        }
    }

    /// Starts dragging a tab if `(px, py)` lands on a tab body (excluding its close `×` button).
    pub fn on_pointer_down(&mut self, px: f32, py: f32) -> bool {
        if !self.last_bar_rect.contains(px, py) || self.tabs.is_empty() {
            return false;
        }
        let can_close = self.tabs.len() > 1;
        for (i, tab) in self.tabs.iter().enumerate() {
            let tx = self.last_strip_left + tab.x_spring.value - self.scroll_x;
            let tw = tab.w_spring.value.max(40.0);
            let tr = RectF::new(tx, self.last_bar_rect.y + 4.0, tw, (self.last_bar_rect.h - 8.0).max(24.0));
            if tr.contains(px, py) {
                if can_close {
                    let close_r = RectF::new(tr.right() - 24.0, tr.y + (tr.h - 18.0) * 0.5, 18.0, 18.0);
                    if close_r.contains(px, py) {
                        return false;
                    }
                }
                self.active_idx = i;
                self.dragging_idx = Some(i);
                self.drag_detached = false;
                self.drag_grab_offset_x = px - tr.x;
                self.drag_start_x = px;
                self.drag_pointer_x = px;
                self.drag_start_y = py;
                self.drag_pointer_y = py;
                return true;
            }
        }
        false
    }

    /// Moves the dragged tab, detects tear-off outside the tab strip, and swaps neighbors inside!
    pub fn on_pointer_move(&mut self, px: f32, py: f32) -> bool {
        let Some(cur_idx) = self.dragging_idx else {
            return false;
        };
        self.drag_pointer_x = px;
        self.drag_pointer_y = py;
        let can_detach = self.tabs.len() > 1;
        let bar = self.last_bar_rect;
        let dy = (py - self.drag_start_y).abs();
        let outside_v = py < bar.y - 18.0 || py > bar.bottom() + 24.0 || dy > 38.0;
        let outside_h = px < bar.x - 24.0 || px > bar.right() + 24.0;
        self.drag_detached = can_detach && (outside_v || outside_h);
        if self.drag_detached {
            return true;
        }
        let stride = (self.last_tab_w + self.last_tab_gap).max(40.0);
        let max_local_x = (self.tabs.len().saturating_sub(1) as f32) * stride;
        let drag_local_x = (px - self.drag_grab_offset_x - self.last_strip_left + self.scroll_x)
            .clamp(0.0, max_local_x);
        let drag_center = drag_local_x + self.last_tab_w * 0.5;
        let target_idx = ((drag_center / stride).floor() as usize).min(self.tabs.len().saturating_sub(1));

        if target_idx != cur_idx {
            let item = self.tabs.remove(cur_idx);
            self.tabs.insert(target_idx, item);
            self.dragging_idx = Some(target_idx);
            self.active_idx = target_idx;
            // Immediately update neighbor targets so they spring smoothly out of the way
            for (i, t) in self.tabs.iter_mut().enumerate() {
                let tx = (i as f32) * stride;
                t.x_spring.set_target(tx);
            }
        }
        true
    }

    /// Returns the pointer travel distance (in DIP) since `on_pointer_down` while dragging.
    pub fn drag_distance(&self) -> f32 {
        if self.dragging_idx.is_none() {
            return 0.0;
        }
        (self.drag_pointer_x - self.drag_start_x).hypot(self.drag_pointer_y - self.drag_start_y)
    }

    /// Returns `true` when the sole tab (`tabs.len() == 1`) is being dragged past `threshold` DIP,
    /// enabling Chrome / Windows Terminal-style whole-window drag & cross-window tab merge.
    pub fn is_single_tab_dragging(&self, threshold: f32) -> bool {
        self.tabs.len() == 1 && self.dragging_idx.is_some() && self.drag_distance() >= threshold
    }

    /// Releases a detached tab for window tear-off, returning its index if torn off;
    /// otherwise snaps the tab back into its slot via `on_pointer_up`.
    pub fn take_detached_on_pointer_up(&mut self) -> Option<usize> {
        if self.drag_detached && self.tabs.len() > 1 {
            self.drag_detached = false;
            return self.dragging_idx.take();
        }
        self.on_pointer_up();
        None
    }

    /// Releases the dragged tab from its exact pointer coordinate so it springs cleanly into its slot!
    pub fn on_pointer_up(&mut self) -> bool {
        self.drag_detached = false;
        let Some(idx) = self.dragging_idx.take() else {
            return false;
        };
        let tab_len = self.tabs.len();
        if let Some(tab) = self.tabs.get_mut(idx) {
            let stride = (self.last_tab_w + self.last_tab_gap).max(40.0);
            let max_local_x = (tab_len.saturating_sub(1) as f32) * stride;
            let release_local_x =
                (self.drag_pointer_x - self.drag_grab_offset_x - self.last_strip_left + self.scroll_x)
                    .clamp(0.0, max_local_x);
            tab.x_spring.value = release_local_x;
            tab.x_spring.velocity = 0.0;
            tab.x_spring.set_target(idx as f32 * stride);
        }
        true
    }

    /// Recomputes spring targets for every tab inside `strip_w` (leaving room for `+` button).
    pub fn sync_layout(&mut self, strip_w: f32) -> TabStripLayout {
        let avail_w = (strip_w - 36.0).max(120.0);
        let layout = compute_tab_strip_layout(avail_w, self.tabs.len(), self.scroll_x);
        self.scroll_x = layout.clamped_scroll_x;
        self.last_tab_w = layout.tab_width;
        self.last_tab_gap = layout.tab_gap;
        let instant = effective_motion_level() == 0;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let tx = (i as f32) * (layout.tab_width + layout.tab_gap);
            if instant {
                tab.x_spring.snap(tx);
                tab.w_spring.snap(layout.tab_width);
                tab.presence.snap(1.0);
            } else {
                tab.x_spring.set_target(tx);
                tab.w_spring.set_target(layout.tab_width);
                tab.presence.set_target(1.0);
            }
        }
        layout
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.dragging_idx.is_some();
        for t in &mut self.tabs {
            if t.x_spring.step(dt) {
                active = true;
            }
            if t.w_spring.step(dt) {
                active = true;
            }
            if t.presence.step(dt) {
                active = true;
            }
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.dragging_idx.is_some()
            || self.tabs.iter().any(|t| {
                !t.x_spring.is_settled() || !t.w_spring.is_settled() || !t.presence.is_settled()
            })
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaTabBar, LumaTabVisualTokens, TabBarHit, TabBarHitKind, TabIconKind};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    impl LumaCanvas {
        /// Draws the unified standard connected `LumaTabBar` inside `bar_rect` and returns hit regions.
        /// Every tab has crisp top-rounded individual borders, and the active tab fuses seamlessly
        /// with the content panel directly beneath `bar_rect.bottom()`.
        pub fn draw_tab_bar(&self,bar:&mut LumaTabBar,rect:RectF,palette:&LumaPalette,cursor:Option<(f32,f32)>,alpha:f32)->Vec<TabBarHit>{
            self.draw_tab_strip(bar,rect,palette,cursor,alpha,None)
        }
        pub fn draw_tab_strip(
            &self,
            bar: &mut LumaTabBar,
            bar_rect: RectF,
            palette: &LumaPalette,
            cursor: Option<(f32, f32)>,
            alpha: f32,
            content_bg:Option<Rgba>,
        ) -> Vec<TabBarHit> {
            let mut hits = Vec::new();
            let tokens = LumaTabVisualTokens::from_palette(palette);
            let layout = bar.sync_layout(bar_rect.w - 4.0);
            let strip_left = bar_rect.x;
            let strip_right = bar_rect.right() - 34.0;
            bar.last_bar_rect = bar_rect;
            bar.last_strip_left = strip_left;

            // Continuous bottom seam line along the base of the tab strip;
            // the active tab drawn on top seamlessly erases & bridges over its own span!
            if content_bg.is_none(){
            let base_y = bar_rect.bottom() - 0.5;
            self.draw_line(
                bar_rect.x,
                base_y,
                bar_rect.right(),
                base_y,
                1.0,
                palette.card_border_hover.mul_alpha(0.75 * alpha),
            );

            }
            // Allow active tab to extend 3px below bar_rect.bottom() to fuse seamlessly into the content panel!
            self.push_clip(RectF::new(
                strip_left - 2.0,
                bar_rect.y,
                (strip_right - strip_left + 4.0).max(40.0),
                bar_rect.h + 3.5,
            ));
            let can_close = bar.tabs.len() > 1;
            let stride = (layout.tab_width + layout.tab_gap).max(40.0);
            let max_local_x = (bar.tabs.len().saturating_sub(1) as f32) * stride;
            let mut last_right = strip_left;

            // Draw inactive tabs first, then active tab, then dragged tab on very top!
            let draw_order: Vec<usize> = (0..bar.tabs.len())
                .filter(|&i| i != bar.active_idx && bar.dragging_idx != Some(i))
                .chain((0..bar.tabs.len()).filter(|&i| i == bar.active_idx && bar.dragging_idx != Some(i)))
                .chain(bar.dragging_idx.into_iter().filter(|&i| i < bar.tabs.len()))
                .collect();

            for i in draw_order {
                let tab = &bar.tabs[i];
                let is_dragged = bar.dragging_idx == Some(i);
                let p = tab.presence.value.clamp(0.0, 1.0)
                    * if is_dragged && bar.drag_detached { 0.48 } else { 1.0 };
                let local_x = if is_dragged {
                    (bar.drag_pointer_x - bar.drag_grab_offset_x - strip_left + layout.clamped_scroll_x)
                        .clamp(0.0, max_local_x)
                } else {
                    tab.x_spring.value
                };
                let tx = strip_left + local_x - layout.clamped_scroll_x;
                let tw = tab.w_spring.value.max(40.0);
                let active = i == bar.active_idx;
                let top_inset = if active || is_dragged { 1.0 } else { 4.0 };
                let tr = RectF::new(tx, bar_rect.y + top_inset, tw, (bar_rect.h - top_inset).max(24.0));
                if !is_dragged {
                    last_right = last_right.max(tr.right());
                } else {
                    last_right = last_right.max(strip_left + (bar.tabs.len() as f32) * stride - layout.tab_gap - layout.clamped_scroll_x);
                }
                if tr.right() < strip_left - 4.0 || tr.x > strip_right + 4.0 {
                    continue;
                }
                let hovered = !is_dragged && cursor.map(|(mx, my)| tr.contains(mx, my)).unwrap_or(false);
                let rad = tokens.corner_radius;

                // Top-rounded folder-tab geometry: clip vertically at base (or +3px for active tab)
                // while extending the rounded rect downward by `rad` so bottom corners stay flush & flat!
                let extended_r = RectF::new(tr.x, tr.y, tr.w, tr.h + rad + 5.0);
                if active || is_dragged {
                    let clip_h = if is_dragged { tr.h } else { tr.h + 3.0 };
                    self.push_clip(RectF::new(tr.x - 1.5, tr.y - 1.5, tr.w + 3.0, clip_h + 1.5));
                    if is_dragged {
                        self.fill_rounded(
                            RectF::new(tr.x + 1.0, tr.y + 2.0, tr.w, tr.h),
                            rad,
                            Rgba::new(0.0, 0.0, 0.0, 0.30 * alpha),
                        );
                    }
                    // Solid connected fill matching the content panel below — erases the seam line!
                    self.fill_rounded(extended_r, rad, content_bg.unwrap_or(tokens.active_bg).mul_alpha(alpha * p));
                    // Crisp left, top, and right border (no bottom border so it merges cleanly below)
                    self.stroke_rounded(
                        extended_r,
                        rad,
                        1.1,
                        if is_dragged {
                            tokens.accent.mul_alpha(0.85 * alpha * p)
                        } else {
                            palette.card_border_hover.mul_alpha(0.95 * alpha * p)
                        },
                    );
                    if content_bg.is_none(){
                    // Crisp top accent bar on active tab
                    self.fill_rounded(
                        RectF::new(tr.x + 10.0, tr.y + 1.0, (tr.w - 20.0).max(12.0), 2.2),
                        1.1,
                        tokens.accent.mul_alpha(0.92 * alpha * p),
                    );
                    }
                    self.pop_clip();
                } else {
                    // Inactive tab: clear individual outline (left/top/right border + recessed fill)
                    self.push_clip(RectF::new(tr.x - 1.0, tr.y - 1.0, tr.w + 2.0, tr.h));
                    let bg = if hovered { tokens.hover_bg } else { tokens.inactive_bg };
                    self.fill_rounded(extended_r, rad, bg.mul_alpha(alpha * p));
                    self.stroke_rounded(
                        extended_r,
                        rad,
                        1.0,
                        if hovered {
                            palette.card_border_hover.mul_alpha(0.88 * alpha * p)
                        } else {
                            palette.card_border.mul_alpha(0.95 * alpha * p)
                        },
                    );
                    self.pop_clip();
                }

                // Small vector-style icon emblem
                let icon_r = RectF::new(tr.x + 9.0, tr.y + (tr.h - 14.0) * 0.5, 14.0, 14.0);
                let icon_col = match tab.icon {
                    TabIconKind::ThisPc => palette.accent,
                    TabIconKind::Downloads => palette.success,
                    TabIconKind::Code => palette.warning,
                    TabIconKind::Network => Rgba::from_u8(167, 139, 250, 255),
                    TabIconKind::Folder => palette.accent_hover,
                };
                if content_bg.is_none(){
                self.fill_rounded(icon_r, 3.5, icon_col.mul_alpha(if active { 0.28 } else { 0.16 } * alpha * p));
                self.fill_rounded(icon_r.inset(4.0, 4.0), 2.0, icon_col.mul_alpha(alpha * p));

                }
                // Title
                let lead=if content_bg.is_some(){12.}else{29.};
                let title_w = (tr.w - lead - 21.).max(20.0);
                let fg = if active || is_dragged {
                    tokens.text_active
                } else {
                    tokens.text_inactive
                };
                self.draw_text(
                    &tab.title,
                    RectF::new(tr.x + lead, tr.y + (tr.h - 16.0) * 0.5, title_w, 16.0),
                    if active { TextStyle::BodyBold } else { TextStyle::Caption },
                    fg.mul_alpha(alpha * p),
                );

                // Close `×` button
                if can_close {
                    let close_r = RectF::new(tr.right() - 23.0, tr.y + (tr.h - 18.0) * 0.5, 18.0, 18.0);
                    let close_hov = !is_dragged && cursor.map(|(mx, my)| close_r.contains(mx, my)).unwrap_or(false);
                    if close_hov {
                        self.fill_rounded(close_r, 4.5, palette.danger_soft.mul_alpha(alpha * p));
                    }
                    if active || hovered || close_hov {
                        let c_col = if close_hov { palette.danger } else { palette.text_muted };
                        self.draw_close_icon(
                            close_r.x + close_r.w * 0.5,
                            close_r.y + close_r.h * 0.5,
                            3.4,
                            c_col.mul_alpha(alpha * p),
                        );
                    }
                    hits.push(TabBarHit {
                        rect: close_r,
                        kind: TabBarHitKind::Close(i),
                    });
                }

                hits.push(TabBarHit {
                    rect: tr,
                    kind: TabBarHitKind::Select(i),
                });
            }
            self.pop_clip();

            // `+` New Tab button smoothly follows the last tab
            let add_x = (last_right + 6.0).min(bar_rect.right() - 32.0);
            let add_r = RectF::new(add_x, bar_rect.y + (bar_rect.h - 24.0) * 0.5, 24.0, 24.0);
            let add_hov = cursor.map(|(mx, my)| add_r.contains(mx, my)).unwrap_or(false);
            if add_hov {
                self.fill_rounded(add_r, 6.0, tokens.hover_bg.mul_alpha(alpha));
            }
            let cx = add_r.x + add_r.w * 0.5;
            let cy = add_r.y + add_r.h * 0.5;
            let plus_col = if add_hov { tokens.text_active } else { tokens.text_inactive };
            self.draw_line(cx - 4.5, cy, cx + 4.5, cy, 1.5, plus_col.mul_alpha(alpha));
            self.draw_line(cx, cy - 4.5, cx, cy + 4.5, 1.5, plus_col.mul_alpha(alpha));
            hits.push(TabBarHit {
                rect: add_r,
                kind: TabBarHitKind::NewTab,
            });

            hits
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_bar_layout_and_add_close_reflow() {
        let mut bar = LumaTabBar::default();
        assert_eq!(bar.tabs.len(), 3);
        let lay = bar.sync_layout(520.0);
        assert!(lay.tab_width >= 118.0 && lay.tab_width <= 176.0);
        bar.add_tab("新标签", TabIconKind::Folder, true);
        assert_eq!(bar.tabs.len(), 4);
        assert_eq!(bar.active_idx, 3);
        bar.close_tab(1);
        assert_eq!(bar.tabs.len(), 3);
        assert_eq!(bar.active_idx, 2);
    }

    #[test]
    fn tab_bar_drag_reorder_swaps_and_snaps_back() {
        let mut bar = LumaTabBar::default();
        bar.last_bar_rect = RectF::new(0.0, 0.0, 520.0, 36.0);
        bar.last_strip_left = 5.0;
        bar.sync_layout(512.0);
        for _ in 0..30 {
            bar.tick(0.016);
        }
        assert!(bar.on_pointer_down(40.0, 18.0));
        assert_eq!(bar.dragging_idx, Some(0));
        let first_id = bar.tabs[0].id;
        // Drag past second tab midpoint
        assert!(bar.on_pointer_move(240.0, 18.0));
        assert_eq!(bar.tabs[1].id, first_id);
        assert!(bar.on_pointer_up());
        assert_eq!(bar.dragging_idx, None);
    }

    #[test]
    fn tab_bar_drag_out_detaches_and_returns_index() {
        let mut bar = LumaTabBar::default();
        bar.last_bar_rect = RectF::new(0.0, 0.0, 520.0, 36.0);
        bar.last_strip_left = 5.0;
        bar.sync_layout(512.0);
        for _ in 0..30 {
            bar.tick(0.016);
        }
        assert!(bar.on_pointer_down(40.0, 18.0));
        // Pull downward outside the tab strip -> detached
        assert!(bar.on_pointer_move(40.0, 80.0));
        assert!(bar.drag_detached);
        // Pull back inside -> re-attached
        assert!(bar.on_pointer_move(40.0, 18.0));
        assert!(!bar.drag_detached);
        // Pull horizontally outside the right edge -> detached
        assert!(bar.on_pointer_move(560.0, 18.0));
        assert!(bar.drag_detached);
        assert_eq!(bar.take_detached_on_pointer_up(), Some(0));
        assert_eq!(bar.dragging_idx, None);
        assert!(!bar.drag_detached);

        // With only 1 tab remaining, tear-off must stay disabled
        bar.close_tab(2);
        bar.close_tab(1);
        assert_eq!(bar.tabs.len(), 1);
        bar.sync_layout(512.0);
        for _ in 0..30 {
            bar.tick(0.016);
        }
        assert!(bar.on_pointer_down(40.0, 18.0));
        assert!(bar.on_pointer_move(40.0, 90.0));
        assert!(!bar.drag_detached);
        assert_eq!(bar.take_detached_on_pointer_up(), None);
    }

    #[test]
    fn tab_bar_single_tab_drag_tracks_distance_past_threshold() {
        let mut bar = LumaTabBar::default();
        bar.close_tab(2);
        bar.close_tab(1);
        assert_eq!(bar.tabs.len(), 1);
        bar.last_bar_rect = RectF::new(0.0, 0.0, 520.0, 36.0);
        bar.last_strip_left = 5.0;
        bar.sync_layout(512.0);
        for _ in 0..30 {
            bar.tick(0.016);
        }

        assert_eq!(bar.drag_distance(), 0.0);
        assert!(!bar.is_single_tab_dragging(6.0));

        assert!(bar.on_pointer_down(40.0, 18.0));
        assert_eq!(bar.dragging_idx, Some(0));
        // Small pointer jitter stays below threshold
        assert!(bar.on_pointer_move(43.0, 20.0));
        assert!(bar.drag_distance() < 6.0);
        assert!(!bar.is_single_tab_dragging(6.0));

        // Dragging past 6 DIP activates single-tab window drag without breaking `drag_detached`
        assert!(bar.on_pointer_move(50.0, 22.0));
        assert!(bar.drag_distance() >= 6.0);
        assert!(bar.is_single_tab_dragging(6.0));
        assert!(!bar.drag_detached);

        // Pointer release resets drag state cleanly
        assert!(bar.on_pointer_up());
        assert_eq!(bar.dragging_idx, None);
        assert_eq!(bar.drag_distance(), 0.0);
        assert!(!bar.is_single_tab_dragging(6.0));
    }
}
