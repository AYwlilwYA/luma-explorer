//! Collapsible Left Navigation Rail (`luma-ui::nav_rail`) —
//! Shared Fluent/Luma navigation rail with spring expand/collapse,
//! gliding `SlideIndicator` active bar, vector icons, and pinned bottom items.

use crate::icons::LumaIcon;
use crate::motion::{SlideIndicator, ToggleSpring, effective_motion_level};
use crate::widgets::RectF;

#[derive(Debug, Clone)]
pub struct NavRailItem {
    pub id: String,
    pub label: String,
    pub icon: LumaIcon,
    pub badge: Option<String>,
    pub pinned_bottom: bool,
}

impl NavRailItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>, icon: LumaIcon) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            badge: None,
            pinned_bottom: false,
        }
    }

    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn pinned_bottom(mut self) -> Self {
        self.pinned_bottom = true;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavRailHit {
    ToggleExpand,
    Item(usize),
}

#[derive(Debug, Clone)]
pub struct LumaNavRail {
    pub items: Vec<NavRailItem>,
    pub selected: usize,
    pub expanded: bool,
    pub collapsed_width: f32,
    pub expanded_width: f32,
    pub expand_spring: ToggleSpring,
    pub indicator: SlideIndicator,
    pub hovered: Option<usize>,
    pub toggle_hovered: bool,
    pub pressed: Option<usize>,
}

impl LumaNavRail {
    pub fn new(items: Vec<NavRailItem>) -> Self {
        Self {
            items,
            selected: 0,
            expanded: true,
            collapsed_width: 52.0,
            expanded_width: 196.0,
            expand_spring: ToggleSpring::new(true),
            indicator: SlideIndicator::new(0.0, 22.0),
            hovered: None,
            toggle_hovered: false,
            pressed: None,
        }
    }

    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self.expand_spring = ToggleSpring::new(expanded);
        self
    }

    pub fn width_dip(&self) -> f32 {
        let t = self.expand_spring.value().clamp(0.0, 1.0);
        self.collapsed_width + (self.expanded_width - self.collapsed_width) * t
    }

    pub fn toggle_expand(&mut self) {
        self.expanded = !self.expanded;
        if effective_motion_level() == 0 {
            self.expand_spring.thumb.snap(if self.expanded { 1.0 } else { 0.0 });
        } else {
            self.expand_spring.sync(self.expanded);
        }
    }

    pub fn select(&mut self, index: usize, bounds: RectF) {
        if index < self.items.len() {
            self.selected = index;
            if let Some(r) = self.item_rect(bounds, index) {
                let target_y = r.y + (r.h - 18.0) * 0.5;
                if effective_motion_level() == 0 {
                    self.indicator.snap(target_y, 18.0);
                } else {
                    self.indicator.set_target(target_y, 18.0);
                }
            }
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let a = self.expand_spring.thumb.step(dt);
        let b = self.indicator.tick(dt);
        a || b
    }

    pub fn is_animating(&self) -> bool {
        !self.expand_spring.thumb.is_settled() || self.indicator.is_animating()
    }

    pub fn toggle_rect(&self, bounds: RectF) -> RectF {
        RectF::new(bounds.x + 8.0, bounds.y + 8.0, 36.0, 32.0)
    }

    pub fn item_rect(&self, bounds: RectF, index: usize) -> Option<RectF> {
        let item = self.items.get(index)?;
        let item_h = 36.0;
        let gap = 4.0;
        let w = (bounds.w - 12.0).max(32.0);
        if !item.pinned_bottom {
            let top_idx = self.items[..index]
                .iter()
                .filter(|it| !it.pinned_bottom)
                .count();
            let y = bounds.y + 48.0 + top_idx as f32 * (item_h + gap);
            Some(RectF::new(bounds.x + 6.0, y, w, item_h))
        } else {
            let total_bottom = self.items.iter().filter(|it| it.pinned_bottom).count();
            let bot_idx = self.items[..index]
                .iter()
                .filter(|it| it.pinned_bottom)
                .count();
            let from_bottom = total_bottom - 1 - bot_idx;
            let y = bounds.bottom() - 10.0 - item_h - from_bottom as f32 * (item_h + gap);
            Some(RectF::new(bounds.x + 6.0, y, w, item_h))
        }
    }

    pub fn update_hover(&mut self, bounds: RectF, px: f32, py: f32) -> bool {
        let old_hov = self.hovered;
        let old_tog = self.toggle_hovered;
        self.toggle_hovered = self.toggle_rect(bounds).contains(px, py);
        self.hovered = if self.toggle_hovered {
            None
        } else {
            self.items
                .iter()
                .enumerate()
                .find_map(|(i, _)| self.item_rect(bounds, i).filter(|r| r.contains(px, py)).map(|_| i))
        };
        old_hov != self.hovered || old_tog != self.toggle_hovered
    }

    pub fn hit_test(&self, bounds: RectF, px: f32, py: f32) -> Option<NavRailHit> {
        if self.toggle_rect(bounds).contains(px, py) {
            return Some(NavRailHit::ToggleExpand);
        }
        for i in 0..self.items.len() {
            if let Some(r) = self.item_rect(bounds, i)
                && r.contains(px, py)
            {
                return Some(NavRailHit::Item(i));
            }
        }
        None
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaNavRail, NavRailHit};
    use crate::theme::LumaPalette;
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    impl LumaCanvas {
        pub fn draw_nav_rail(
            &self,
            bounds: RectF,
            rail: &mut LumaNavRail,
            palette: &LumaPalette,
            alpha: f32,
        ) -> Vec<(RectF, NavRailHit)> {
            let mut hits = Vec::with_capacity(rail.items.len() + 1);
            self.fill_rounded(bounds, 10.0, palette.sidebar_bg.mul_alpha(0.86 * alpha));
            self.stroke_rounded(bounds, 10.0, 1.0, palette.card_border.mul_alpha(0.75 * alpha));

            // Hamburger / expand-collapse button
            let tog = rail.toggle_rect(bounds);
            if rail.toggle_hovered {
                self.fill_rounded(tog, 7.0, palette.card_hover.mul_alpha(alpha));
            }
            self.draw_proximity_reveal(tog, 7.0, palette, alpha, false);
            let cx = tog.x + tog.w * 0.5;
            let cy = tog.y + tog.h * 0.5;
            let bar_col = palette.text_secondary.mul_alpha(alpha);
            for dy in [-4.5f32, 0.0, 4.5] {
                self.draw_line(cx - 7.0, cy + dy, cx + 7.0, cy + dy, 1.6, bar_col);
            }
            hits.push((tog, NavRailHit::ToggleExpand));

            // Keep slide indicator aligned if bounds moved
            if let Some(sel_r) = rail.item_rect(bounds, rail.selected) {
                let target_y = sel_r.y + (sel_r.h - 18.0) * 0.5;
                if (rail.indicator.pos.target - target_y).abs() > 0.5 {
                    rail.indicator.snap(target_y, 18.0);
                }
            }

            let expand_t = rail.expand_spring.value().clamp(0.0, 1.0);
            let show_labels = expand_t > 0.25 && bounds.w > 90.0;
            let label_alpha = ((expand_t - 0.25) / 0.75).clamp(0.0, 1.0) * alpha;

            self.push_clip(bounds);
            for (i, item) in rail.items.iter().enumerate() {
                let Some(r) = rail.item_rect(bounds, i) else {
                    continue;
                };
                let is_sel = i == rail.selected;
                let is_hov = rail.hovered == Some(i);
                let is_press = rail.pressed == Some(i);

                if is_sel {
                    self.fill_rounded(r, 8.0, palette.accent.mul_alpha(0.16 * alpha));
                    self.stroke_rounded(r, 8.0, 1.0, palette.accent.mul_alpha(0.32 * alpha));
                } else if is_press {
                    self.fill_rounded(r, 8.0, palette.card_hover.mul_alpha(1.2 * alpha));
                } else if is_hov {
                    self.fill_rounded(r, 8.0, palette.card_hover.mul_alpha(alpha));
                }
                self.draw_proximity_reveal(r, 8.0, palette, alpha, false);

                let ic_col = if is_sel {
                    palette.accent.mul_alpha(alpha)
                } else if is_hov {
                    palette.text_primary.mul_alpha(alpha)
                } else {
                    palette.text_secondary.mul_alpha(alpha)
                };
                self.draw_luma_icon(item.icon, r.x + 20.0, r.y + r.h * 0.5, 17.0, ic_col);

                if show_labels {
                    let tx = r.x + 38.0;
                    let tw = (r.right() - tx - if item.badge.is_some() { 42.0 } else { 8.0 }).max(8.0);
                    let style = if is_sel { TextStyle::BodyBold } else { TextStyle::Body };
                    let fg = if is_sel {
                        palette.text_primary.mul_alpha(label_alpha)
                    } else {
                        palette.text_secondary.mul_alpha(label_alpha)
                    };
                    self.draw_text(&item.label, RectF::new(tx, r.y + 8.0, tw, 20.0), style, fg);
                    if let Some(badge) = &item.badge {
                        let br = RectF::new(r.right() - 38.0, r.y + 9.0, 32.0, 18.0);
                        self.fill_rounded(br, 6.0, palette.accent.mul_alpha(0.18 * label_alpha));
                        self.draw_text_centered(
                            badge,
                            br,
                            TextStyle::Caption,
                            palette.accent.mul_alpha(label_alpha),
                        );
                    }
                }

                hits.push((r, NavRailHit::Item(i)));
            }

            // Active accent pill indicator
            let ind_y = rail.indicator.pos.value;
            let ind_h = rail.indicator.extent.value.max(14.0);
            self.fill_rounded(
                RectF::new(bounds.x + 7.5, ind_y, 3.0, ind_h),
                1.5,
                palette.accent.mul_alpha(alpha),
            );
            self.pop_clip();

            hits
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_rail_layout_and_selection_work() {
        let items = vec![
            NavRailItem::new("processes", "进程", LumaIcon::ControlCenter),
            NavRailItem::new("perf", "性能", LumaIcon::Monitor),
            NavRailItem::new("settings", "设置", LumaIcon::Settings).pinned_bottom(),
        ];
        let mut rail = LumaNavRail::new(items);
        let bounds = RectF::new(0.0, 0.0, rail.width_dip(), 600.0);
        assert_eq!(rail.hit_test(bounds, 20.0, 20.0), Some(NavRailHit::ToggleExpand));
        let top_r = rail.item_rect(bounds, 0).unwrap();
        let bot_r = rail.item_rect(bounds, 2).unwrap();
        assert!(bot_r.y > top_r.bottom());
        rail.select(1, bounds);
        assert_eq!(rail.selected, 1);
        rail.toggle_expand();
        assert!(!rail.expanded);
    }
}
