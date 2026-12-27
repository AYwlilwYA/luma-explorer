//! Unified Command Toolbar / Action Bar (`luma-ui::toolbar`) —
//! Single Source of Truth shared by `luma-files` (navigation + file command strip),
//! `luma-taskmgr`, `luma-settings`, and `luma-ui-studio`.
//!
//! Covers all toolbar primitives:
//! - Icon-only square buttons (Back, Forward, Up, Refresh, Cut, Copy, Paste, Rename, Share, Delete)
//! - Primary / Tinted / Secondary icon+label pill buttons (`+ 新建`, `全选`, `反选`, `取消`, `名称↑`)
//! - Vertical dividers, disabled dimming, proximity reveal border glow, and vector icons

use crate::widgets::{ButtonTone, RectF};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarIcon {
    None,
    Back,
    Forward,
    Up,
    Refresh,
    Plus,
    Cut,
    Copy,
    Paste,
    Rename,
    Delete,
    SelectAll,
    InvertSelect,
    ClearSelect,
    Sort,
}

#[derive(Debug, Clone)]
pub struct LumaToolbarItem {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: ToolbarIcon,
    pub tone: ButtonTone,
    pub disabled: bool,
    pub active: bool,
    pub is_separator: bool,
}

impl LumaToolbarItem {
    pub const fn icon_btn(id: &'static str, icon: ToolbarIcon, disabled: bool) -> Self {
        Self {
            id,
            label: "",
            icon,
            tone: ButtonTone::Secondary,
            disabled,
            active: false,
            is_separator: false,
        }
    }

    pub const fn pill_btn(id: &'static str, label: &'static str, icon: ToolbarIcon, tone: ButtonTone) -> Self {
        Self {
            id,
            label,
            icon,
            tone,
            disabled: false,
            active: false,
            is_separator: false,
        }
    }

    pub const fn separator() -> Self {
        Self {
            id: "",
            label: "",
            icon: ToolbarIcon::None,
            tone: ButtonTone::Secondary,
            disabled: false,
            active: false,
            is_separator: true,
        }
    }

    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn preferred_width(&self) -> f32 {
        if self.is_separator {
            return 10.0;
        }
        if self.label.is_empty() {
            return 30.0;
        }
        let chars = self.label.chars().count() as f32;
        let icon_w = if self.icon == ToolbarIcon::None { 0.0 } else { 18.0 };
        (chars * 13.0 + icon_w + 22.0).max(58.0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ToolbarHit {
    pub id: &'static str,
    pub rect: RectF,
}

/// Computes horizontal item rects for a `LumaToolbar` inside `bar_rect`.
pub fn layout_toolbar_items(bar_rect: RectF, items: &[LumaToolbarItem]) -> Vec<RectF> {
    let mut out = Vec::with_capacity(items.len());
    let mut x = bar_rect.x;
    let h = bar_rect.h.clamp(24.0, 34.0);
    let y = bar_rect.y + (bar_rect.h - h) * 0.5;
    for item in items {
        let w = item.preferred_width();
        out.push(RectF::new(x, y, w, h));
        x += w + 6.0;
    }
    out
}

/// 双栏操作按完整按钮换行，标题和命中区使用同一组矩形。
pub fn pane_toolbar_height(width: f32, left: bool) -> f32 {
    let columns = (((width - 8.) / 42.).floor() as usize).max(1);
    let count: usize = if left { 4 } else { 5 };
    30. * count.div_ceil(columns) as f32
}

pub fn pane_toolbar_layout(bar: RectF, left: bool) -> Vec<ToolbarHit> {
    let width = (bar.w - 8.).max(0.);
    if width < 42. {
        return Vec::new();
    }
    let ids: &[&'static str] = if left {
        &["左栏", "交换", "复制", "移动"]
    } else {
        &["右栏", "差异", "同步", "复制", "移动"]
    };
    let columns = ((width / 42.).floor() as usize).min(ids.len());
    let mut hits = Vec::with_capacity(ids.len());
    for (row, chunk) in ids.chunks(columns).enumerate() {
        let slot = (width / chunk.len() as f32).min(54.);
        let mut x = bar.x + 4.;
        for (i, &id) in chunk.iter().enumerate() {
            let w = if i == 0 && row == 0 { width - slot * (chunk.len() - 1) as f32 } else { slot };
            hits.push(ToolbarHit { id, rect: RectF::new(x, bar.y + 3. + 30. * row as f32, w - 2., 24.) });
            x += w;
        }
    }
    hits
}

#[test]
fn pane_commands_fit_each_visible_width() {
    for width in 98..=1024 {
        for left in [false, true] {
            let height = pane_toolbar_height(width as f32, left);
            let hits = pane_toolbar_layout(RectF::new(10., 20., width as f32, height), left);
            assert_eq!(hits.len(), if left { 4 } else { 5 });
            for (i, hit) in hits.iter().enumerate() {
                let a = hit.rect;
                assert!(a.w >= 39.99 && a.x >= 10. && a.x + a.w <= 10. + width as f32);
                assert!(a.y >= 20. && a.y + a.h <= 20. + height);
                for other in &hits[i + 1..] {
                    let b = other.rect;
                    assert!(a.x + a.w <= b.x || a.y + a.h <= b.y);
                }
            }
        }
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaToolbarItem, ToolbarHit, ToolbarIcon, layout_toolbar_items};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{ButtonTone, RectF, TextStyle};

    impl LumaCanvas {
        pub fn draw_pane_toolbar(
            &self, bar: RectF, left: bool, title: &str, active: bool,
            palette: &LumaPalette, alpha: f32,
            feedback: impl Fn(usize, RectF) -> (f32, f32),
        ) -> Vec<ToolbarHit> {
            let hits = super::pane_toolbar_layout(bar, left);
            for (i, hit) in hits.iter().enumerate() {
                let (hover, press) = feedback(i, hit.rect);
                let full;
                let label = match hit.id {
                    side if i == 0 && hit.rect.w >= 88. => {
                        full = self.breadcrumb_label(&format!("{side} · {title}"), hit.rect.w).0;
                        &full
                    }
                    "复制" if hit.rect.w >= 50. => if left { "复制→" } else { "←复制" },
                    "移动" if hit.rect.w >= 50. => if left { "移动→" } else { "←移动" },
                    id => id,
                };
                let tone = if i == 0 && active { ButtonTone::Tinted } else { ButtonTone::Ghost };
                self.draw_button(hit.rect, label, tone, palette, hover, press, alpha);
            }
            hits
        }

        fn draw_toolbar_icon(&self, icon: ToolbarIcon, cx: f32, cy: f32, col: Rgba) {
            match icon {
                ToolbarIcon::None => {}
                ToolbarIcon::Back => {
                    self.draw_line(cx + 5.0, cy, cx - 5.0, cy, 1.6, col);
                    self.draw_line(cx - 5.0, cy, cx - 1.0, cy - 4.0, 1.6, col);
                    self.draw_line(cx - 5.0, cy, cx - 1.0, cy + 4.0, 1.6, col);
                }
                ToolbarIcon::Forward => {
                    self.draw_line(cx - 5.0, cy, cx + 5.0, cy, 1.6, col);
                    self.draw_line(cx + 5.0, cy, cx + 1.0, cy - 4.0, 1.6, col);
                    self.draw_line(cx + 5.0, cy, cx + 1.0, cy + 4.0, 1.6, col);
                }
                ToolbarIcon::Up => {
                    self.draw_line(cx, cy + 5.0, cx, cy - 5.0, 1.6, col);
                    self.draw_line(cx, cy - 5.0, cx - 4.0, cy - 1.0, 1.6, col);
                    self.draw_line(cx, cy - 5.0, cx + 4.0, cy - 1.0, 1.6, col);
                }
                ToolbarIcon::Refresh => {
                    self.stroke_rounded(RectF::new(cx - 5.0, cy - 5.0, 10.0, 10.0), 5.0, 1.5, col);
                    self.draw_line(cx + 3.0, cy - 5.0, cx + 6.0, cy - 2.0, 1.5, col);
                }
                ToolbarIcon::Plus => {
                    self.draw_line(cx - 4.5, cy, cx + 4.5, cy, 1.7, col);
                    self.draw_line(cx, cy - 4.5, cx, cy + 4.5, 1.7, col);
                }
                ToolbarIcon::Cut => {
                    self.draw_line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, 1.4, col);
                    self.draw_line(cx + 4.0, cy - 4.0, cx - 4.0, cy + 4.0, 1.4, col);
                    self.stroke_rounded(RectF::new(cx - 5.5, cy + 1.5, 4.0, 4.0), 2.0, 1.2, col);
                    self.stroke_rounded(RectF::new(cx + 1.5, cy + 1.5, 4.0, 4.0), 2.0, 1.2, col);
                }
                ToolbarIcon::Copy => {
                    self.stroke_rounded(RectF::new(cx - 5.0, cy - 5.0, 7.0, 8.0), 1.5, 1.3, col);
                    self.stroke_rounded(RectF::new(cx - 2.0, cy - 2.0, 7.0, 8.0), 1.5, 1.3, col);
                }
                ToolbarIcon::Paste => {
                    self.stroke_rounded(RectF::new(cx - 4.5, cy - 4.0, 9.0, 10.0), 1.8, 1.3, col);
                    self.fill_rounded(RectF::new(cx - 2.5, cy - 6.0, 5.0, 3.0), 1.0, col);
                }
                ToolbarIcon::Rename => {
                    self.draw_line(cx - 4.5, cy + 4.5, cx + 4.0, cy - 4.0, 1.6, col);
                    self.draw_line(cx - 5.0, cy + 5.0, cx - 2.0, cy + 5.0, 1.4, col);
                }
                ToolbarIcon::Delete => {
                    self.draw_line(cx - 5.0, cy - 4.0, cx + 5.0, cy - 4.0, 1.4, col);
                    self.stroke_rounded(RectF::new(cx - 4.0, cy - 3.5, 8.0, 9.0), 1.5, 1.3, col);
                }
                ToolbarIcon::SelectAll => {
                    self.stroke_rounded(RectF::new(cx - 5.0, cy - 5.0, 10.0, 10.0), 2.5, 1.4, col);
                    self.draw_line(cx - 2.5, cy, cx - 0.5, cy + 2.5, 1.5, col);
                    self.draw_line(cx - 0.5, cy + 2.5, cx + 3.2, cy - 2.2, 1.5, col);
                }
                ToolbarIcon::InvertSelect => {
                    self.draw_line(cx - 4.5, cy - 2.5, cx + 4.5, cy - 2.5, 1.4, col);
                    self.draw_line(cx + 2.0, cy - 5.0, cx + 4.5, cy - 2.5, 1.4, col);
                    self.draw_line(cx + 4.5, cy + 2.5, cx - 4.5, cy + 2.5, 1.4, col);
                    self.draw_line(cx - 2.0, cy + 5.0, cx - 4.5, cy + 2.5, 1.4, col);
                }
                ToolbarIcon::ClearSelect => {
                    self.stroke_rounded(RectF::new(cx - 5.0, cy - 5.0, 10.0, 10.0), 2.5, 1.3, col);
                }
                ToolbarIcon::Sort => {
                    self.draw_line(cx - 2.5, cy - 4.5, cx - 2.5, cy + 4.5, 1.4, col);
                    self.draw_line(cx - 5.0, cy - 2.0, cx - 2.5, cy - 4.5, 1.4, col);
                    self.draw_line(cx + 2.5, cy - 4.5, cx + 2.5, cy + 4.5, 1.4, col);
                    self.draw_line(cx + 5.0, cy + 2.0, cx + 2.5, cy + 4.5, 1.4, col);
                }
            }
        }

        /// Draws a unified `LumaToolbar` strip inside `bar_rect` and returns interactive hits.
        pub fn draw_toolbar(
            &self,
            bar_rect: RectF,
            items: &[LumaToolbarItem],
            corner_radius: f32,
            palette: &LumaPalette,
            cursor: Option<(f32, f32)>,
            alpha: f32,
        ) -> Vec<ToolbarHit> {
            let mut hits = Vec::new();
            let rects = layout_toolbar_items(bar_rect, items);
            for (item, rr) in items.iter().zip(rects.into_iter()) {
                if rr.right() > bar_rect.right() + 2.0 {
                    break;
                }
                if item.is_separator {
                    let sx = rr.x + rr.w * 0.5;
                    self.fill_rect(
                        RectF::new(sx, rr.y + 5.0, 1.0, (rr.h - 10.0).max(4.0)),
                        palette.divider.mul_alpha(alpha),
                    );
                    continue;
                }
                let hov = !item.disabled && cursor.map(|(mx, my)| rr.contains(mx, my)).unwrap_or(false);
                let bg = if item.disabled {
                    palette.pill_bg.mul_alpha(0.35)
                } else if item.active || matches!(item.tone, ButtonTone::Tinted) {
                    if hov { palette.accent_soft.lerp(palette.accent, 0.16) } else { palette.accent_soft }
                } else if matches!(item.tone, ButtonTone::Primary) {
                    if hov { palette.accent_hover } else { palette.accent }
                } else if hov {
                    palette.card_hover
                } else {
                    palette.pill_bg.mul_alpha(0.75)
                };
                let fg = if item.disabled {
                    palette.text_muted.mul_alpha(0.45)
                } else if matches!(item.tone, ButtonTone::Primary) {
                    palette.text_on_accent
                } else if item.active || matches!(item.tone, ButtonTone::Tinted) {
                    palette.accent
                } else {
                    palette.text_primary
                };

                self.fill_rounded(rr, corner_radius, bg.mul_alpha(alpha));
                self.stroke_rounded(
                    rr,
                    corner_radius,
                    1.0,
                    if item.active {
                        palette.accent.with_alpha(0.45 * alpha)
                    } else {
                        palette.card_border.mul_alpha(alpha * if item.disabled { 0.4 } else { 1.0 })
                    },
                );
                if !item.disabled {
                    self.draw_proximity_reveal(rr, corner_radius, palette, alpha, false);
                }

                if item.label.is_empty() {
                    self.draw_toolbar_icon(item.icon, rr.x + rr.w * 0.5, rr.y + rr.h * 0.5, fg.mul_alpha(alpha));
                } else {
                    let text_x = if item.icon != ToolbarIcon::None {
                        self.draw_toolbar_icon(item.icon, rr.x + 15.0, rr.y + rr.h * 0.5, fg.mul_alpha(alpha));
                        rr.x + 26.0
                    } else {
                        rr.x + 10.0
                    };
                    self.draw_text(
                        item.label,
                        RectF::new(text_x, rr.y + (rr.h - 18.0) * 0.5, (rr.right() - text_x - 6.0).max(16.0), 18.0),
                        TextStyle::Body,
                        fg.mul_alpha(alpha),
                    );
                }

                if !item.disabled {
                    hits.push(ToolbarHit { id: item.id, rect: rr });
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
    fn toolbar_layouts_icon_and_pill_buttons_cleanly() {
        let items = vec![
            LumaToolbarItem::icon_btn("back", ToolbarIcon::Back, false),
            LumaToolbarItem::icon_btn("fwd", ToolbarIcon::Forward, true),
            LumaToolbarItem::separator(),
            LumaToolbarItem::pill_btn("new", "新建", ToolbarIcon::Plus, ButtonTone::Tinted),
        ];
        let rects = layout_toolbar_items(RectF::new(0.0, 0.0, 400.0, 32.0), &items);
        assert_eq!(rects.len(), 4);
        assert!(rects[3].w > rects[0].w);
        assert!(rects[3].x > rects[2].right());
    }
}
