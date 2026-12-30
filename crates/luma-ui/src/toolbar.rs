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

/// 颜色状态随命令标识走，不参与工具栏布局。
#[derive(Default)]
pub struct ToolbarMotion {
    targets:Vec<ToolbarHit>,
    deck:crate::HoverDeck<&'static str>,
}
impl ToolbarMotion {
    pub fn sync(&mut self,hits:&[ToolbarHit]){
        self.targets.clear();
        self.targets.extend_from_slice(hits);
    }
    fn key(&self,p:Option<(f32,f32)>)->Option<&'static str>{
        p.and_then(|(x,y)|self.targets.iter().find(|t|t.rect.contains(x,y)).map(|t|t.id))
    }
    pub fn hover(&mut self,p:Option<(f32,f32)>){self.deck.set_hovered(self.key(p));}
    pub fn press(&mut self,p:Option<(f32,f32)>){self.deck.set_pressed(self.key(p));}
    pub fn feedback(&self,id:&'static str)->(f32,f32){(self.deck.hover_amount(id),self.deck.press_amount(id))}
    pub fn tick(&mut self,dt:f32)->bool{self.deck.tick(dt)}
    pub fn active(&self)->bool{self.deck.is_animating()}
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

/// 窗格展开时预留列表最小宽度，不修改用户保存的侧栏状态。
pub fn workspace_widths(width:f32, sidebar:f32, preview:f32, split:f32) -> (f32,f32) {
    let available=(width-220.-80.*split.clamp(0.,1.)).max(0.);
    let preview=preview.clamp(0.,268.).min(available);
    let sidebar=sidebar.clamp(0.,196.);
    let show=if available-preview>=sidebar {sidebar} else {0.};
    (show,preview)
}

pub fn workspace_body(height: f32) -> (f32, f32) {
    (118., (height - 46.).max(198.))
}

pub fn pane_divider(left: f32, right: f32, split: f32) -> f32 {
    (left + ((right - left) * (1. - 0.5 * split.clamp(0., 1.))).max(120.)).min(right - 2.)
}

/// 首帧与窗口调整期间不依赖上一帧的命中矩形。
pub fn file_viewport(width: f32, height: f32, sidebar: f32, preview: f32,
                     split: f32, dual: bool, left: bool) -> (f32, f32) {
    let (l, preview) = workspace_widths(width, sidebar, preview, split);
    let r = (width - preview).max(l + 220.);
    let (top, bottom) = workspace_body(height);
    let mid = pane_divider(l, r, split);
    let w = if !dual && split <= 0.01 { r - l }
        else if left { mid - 1. - l } else { r - mid - 1. };
    let bar = if dual || split > 0.15 || !left { pane_toolbar_height(w, left) } else { 0. };
    (w.max(120.), (bottom - top - bar).max(40.))
}

#[test]
fn reveal_after_resize_accounts_for_both_toolbars() {
    let (_, h) = file_viewport(996., 705., 196., 268., 1., true, true);
    assert_eq!(h, 511.);
    let rows = crate::file_grid::FileRows::new(h, true, 28., 65. * 28.);
    let offset = rows.reveal(45. * 28., 795.);
    assert_eq!(offset, 815.);
    assert_eq!(rows.reveal(45. * 28., offset), offset);
    let (_, narrow) = file_viewport(760., 705., 196., 258., 1., true, false);
    assert!(narrow < h);
}

/// 同一优先级的命令一起折叠，保留原有阅读顺序。
pub struct CommandSlot<'a> {
    pub icon: Option<crate::icons::LumaIcon>,
    pub label: &'a str,
    pub priority: u8,
    pub right: bool,
    pub enabled: bool,
    pub selected: bool,
}

impl CommandSlot<'_> {
    fn width(&self) -> f32 {
        if self.label.is_empty() { return 30.; }
        let base = if self.icon.is_some() { 34. } else { 20. };
        base + self.label.chars().count() as f32 * 14.
    }
}

pub fn command_slots(bar: RectF, items: &[CommandSlot<'_>]) -> Vec<Option<RectF>> {
    let mut left = bar.x;
    let mut right = bar.right();
    let mut budget = bar.w + 5.;
    let mut result = vec![None; items.len()];
    for rank in 0..=items.iter().map(|i|i.priority).max().unwrap_or(0) {
        let cost: f32 = items.iter().filter(|i|i.priority==rank).map(|i|i.width()+5.).sum();
        if cost > budget { continue; }
        budget -= cost;
        for (index,item) in items.iter().enumerate().filter(|(_,i)|i.priority==rank) {
            result[index]=Some(RectF::new(0.,bar.y,item.width(),bar.h));
        }
    }
    for (item,rect) in items.iter().zip(result.iter_mut()) {
        if !item.right && let Some(r)=rect { r.x=left; left+=r.w+5.; }
    }
    for (item,rect) in items.iter().zip(result.iter_mut()).rev() {
        if item.right && let Some(r)=rect { r.x=right-r.w; right=r.x-5.; }
    }
    result
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaToolbarItem, ToolbarHit, ToolbarIcon, layout_toolbar_items};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{ButtonTone, RectF, TextStyle};

    impl LumaCanvas {
        pub fn draw_command_slot(&self, item: &super::CommandSlot<'_>, rect: RectF,
            palette: &LumaPalette, hover: f32, press: f32, focused: bool) {
            let hot = if item.enabled { hover.clamp(0., 1.) } else { 0. };
            let press=if item.enabled {press.clamp(0.,1.)}else{0.};
            let r = rect;
            let bg = if item.selected { palette.card_hover } else { palette.card_hover.with_alpha(0.) };
            let fg = if !item.enabled {palette.text_muted.mul_alpha(0.48)}
                else if item.selected {palette.text_primary} else {palette.text_secondary.lerp(palette.text_primary,hot)};
            self.fill_rounded(r,6.,bg.lerp(palette.card_hover,hot*0.6));
            self.fill_rounded(r,6.,palette.text_primary.with_alpha(0.09*press));
            if item.enabled {
                self.draw_file_reveal(r,6.,palette,hot,1.);
                if focused || hot>0.01 {
                    self.stroke_rounded(r,6.,1.,if focused {palette.accent} else {palette.text_primary.with_alpha(0.2*hot)});
                }
            }
            let mut label=r;
            if let Some(icon)=item.icon {
                let x=if item.label.is_empty(){r.w*0.5}else{14.};
                crate::icons::d2d::draw_icon(&self.target,&self.brush,icon,r.x+x,r.y+r.h*0.5,14.,fg);
                label.x+=20.;
                label.w-=20.;
            }
            if !item.label.is_empty() {
                self.draw_text_centered(item.label,label,TextStyle::Body,fg);
            }
        }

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
            self.draw_toolbar_motion(bar_rect,items,corner_radius,palette,alpha,|_,_,r|{
                (if cursor.is_some_and(|(x,y)|r.contains(x,y)){1.}else{0.},0.)
            })
        }

        pub fn draw_toolbar_motion(&self,bar_rect:RectF,items:&[LumaToolbarItem],corner_radius:f32,
            palette:&LumaPalette,alpha:f32,feedback:impl Fn(usize,&'static str,RectF)->(f32,f32))->Vec<ToolbarHit>{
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
                let (hot,press)=if item.disabled {(0.,0.)}else{feedback(hits.len(),item.id,rr)};
                let ghost=matches!(item.tone,ButtonTone::Ghost) && !item.active;
                let bg = if item.disabled {
                    palette.pill_bg.mul_alpha(0.35)
                } else if item.active || matches!(item.tone, ButtonTone::Tinted) {
                    palette.accent_soft.lerp(palette.accent,0.16*hot)
                } else if matches!(item.tone, ButtonTone::Primary) {
                    palette.accent.lerp(palette.accent_hover,hot)
                } else if ghost {
                    palette.card_hover.mul_alpha(hot)
                } else {
                    palette.pill_bg.mul_alpha(0.75).lerp(palette.card_hover,hot)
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

                if !ghost || hot>0. { self.fill_rounded(rr,corner_radius,bg.mul_alpha(alpha)); }
                if press>0. {
                    self.fill_rounded(rr,corner_radius,palette.text_primary.with_alpha(0.10*alpha*press.clamp(0.,1.)));
                }
                if !ghost {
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
                }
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
    fn tree157_toolbar_press_keeps_hit_rect() {
        let mut motion = ToolbarMotion::default();
        motion.sync(&[ToolbarHit { id: "run", rect: RectF::new(10., 10., 30., 30.) }]);
        let edge = Some((10.1, 10.1));
        motion.press(edge);
        motion.tick(1. / 60.);
        let first = motion.feedback("run").1;
        assert!(first > 0. && (first < 1. || crate::effective_motion_level() == 0));
        for _ in 0..100 { motion.tick(1. / 60.); }
        assert!(motion.feedback("run").1 > 0.98);
        motion.press(None);
        assert_eq!(motion.key(edge), Some("run"));
        motion.tick(1. / 60.);
        assert!(motion.feedback("run").1 > 0. || crate::effective_motion_level() == 0);
        for _ in 0..100 { motion.tick(1. / 60.); }
        assert!(motion.feedback("run").1 < 0.01);
    }

    #[test]
    fn preview_remains_available_at_800_and_restores_sidebar_on_close() {
        assert_eq!(workspace_widths(800.,196.,268.,0.),(196.,268.));
        assert_eq!(workspace_widths(640.,196.,268.,1.),(0.,268.));
        assert_eq!(workspace_widths(640.,196.,0.,1.),(196.,0.));
    }

    #[test]
    fn command_groups_stay_paired_and_inside_the_bar() {
        let items=[(1,false),(2,false),(2,false),(3,true),(3,true),(0,true)].map(|(priority,right)|
            CommandSlot {priority,right,icon:None,label:"工具",enabled:true,selected:false});
        for width in 48..600 {
            let slots=command_slots(RectF::new(10.,86.,width as f32,25.),&items);
            assert!(slots[5].is_some());
            assert_eq!(slots[1].is_some(),slots[2].is_some());
            assert_eq!(slots[3].is_some(),slots[4].is_some());
            let mut end=10.;
            for r in slots.into_iter().flatten() {
                assert!(r.x>=end && r.right()<=width as f32+10.);
                end=r.right()+5.;
            }
        }
    }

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
