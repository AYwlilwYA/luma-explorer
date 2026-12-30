//! Unified Context Menu component (`luma-ui::menu`) — Single Source of Truth shared by
//! `luma-ui-studio`, `luma-files`, and `shell-host` (`gpu-raw`).
//!
//! Features:
//! - Arbitrary N-level cascading submenus (1 → 2 → 3 → 4 → 5+ levels) with Windows 11 WinUI
//!   non-self-folding cascade placement (Level 3+ never folds back over Level 1)
//! - True parallel open + close submenu animations (`closing_panels` fade/shrink out while
//!   newly hovered sibling submenus spring in simultaneously)
//! - Clicking a submenu parent item keeps the menu open instead of dismissing it
//! - Ultra-long scrollable lists with independent inertial `SpringScroll` and scrollbar thumb
//! - Checkmarks, radio dots, section headers, separators, disabled items, danger items, shortcuts

#[path = "start_frame.rs"]
pub mod start_frame;
#[path = "tab_menu.rs"]
pub mod tab_menu;

use std::borrow::Cow;

use crate::motion::{SlideIndicator, SpringScroll, SpringValue, effective_motion_level};
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;

/// Shared visual & geometry tokens for ALL context menus across `luma-ui-studio`, `luma-files`,
/// and `shell-host` (`gpu-raw`), guaranteeing 100% visual consistency from one source of truth.
#[derive(Debug, Clone, Copy)]
pub struct LumaMenuVisualTokens {
    pub panel_bg: Rgba,
    pub border: Rgba,
    pub hover_bg: Rgba,
    pub active_bg: Rgba,
    pub divider: Rgba,
    pub specular_top: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub corner_radius: f32,
    pub item_height: f32,
    pub separator_height: f32,
    pub header_height: f32,
}

impl LumaMenuVisualTokens {
    pub fn from_palette(p: &LumaPalette) -> Self {
        Self {
            panel_bg: p.card_bg.with_alpha(0.995),
            border: p.text_primary.with_alpha(if p.is_dark { 0.095 } else { 0.13 }),
            hover_bg: p.text_primary.with_alpha(if p.is_dark { 0.078 } else { 0.064 }),
            active_bg: p.text_primary.with_alpha(if p.is_dark { 0.13 } else { 0.105 }),
            divider: p.text_primary.with_alpha(if p.is_dark {0.155}else{0.135}),
            specular_top: p.specular_top,
            text_primary: p.text_primary,
            text_secondary: p.text_secondary,
            text_muted: p.text_muted,
            accent: p.accent,
            danger: p.danger,
            danger_soft: p.danger_soft,
            corner_radius: 10.0,
            item_height: 31.0,
            separator_height: 9.0,
            header_height: 24.0,
        }
    }

    pub fn dark_default() -> Self {
        Self::from_palette(&LumaPalette::dark())
    }
}

/// Computes Windows 11 WinUI-compliant cascading submenu coordinates `(x, y, next_cascade_dir)`.
///
/// - **Depth 0 (root)**: clamps cleanly inside `viewport`.
/// - **Depth 1 (Level 2)**: opens to the right of Level 1; flips cleanly to the left of Level 1
///   only if the right side overflows `viewport.right()`.
/// - **Depth 2+ (Level 3+)**: **never folds backward over Level 1**. If cascading right hits
///   `viewport.right()`, docks cleanly to `viewport.right() - width - pad` with a subtle `+4 DIP`
///   vertical cascade offset so Level 1 stays completely visible and reachable.
pub fn compute_submenu_origin(
    depth: usize,
    desired_x: f32,
    desired_y: f32,
    width: f32,
    height: f32,
    viewport: RectF,
    parent_left: Option<f32>,
    parent_cascade_dir: i8,
) -> (f32, f32, i8) {
    let pad = 8.0;
    let mut px = desired_x;
    let mut py = desired_y;
    let mut dir = if parent_cascade_dir < 0 { -1 } else { 1 };

    match depth {
        0 => {
            if px + width > viewport.right() - pad {
                px = (viewport.right() - width - pad).max(viewport.x + pad);
            }
            dir = 1;
        }
        1 => {
            if px + width > viewport.right() - pad {
                if let Some(left_edge) = parent_left {
                    let flipped = left_edge - width + 4.0;
                    if flipped >= viewport.x + pad {
                        px = flipped;
                        dir = -1;
                    } else {
                        px = (viewport.right() - width - pad).max(viewport.x + pad);
                        dir = 1;
                    }
                } else {
                    px = (viewport.right() - width - pad).max(viewport.x + pad);
                }
            } else {
                dir = 1;
            }
        }
        _ => {
            if dir >= 0 {
                if px + width > viewport.right() - pad {
                    // Right-edge cascade dock: keep elevated on the right edge instead of folding
                    // backwards on top of Level 1!
                    px = (viewport.right() - width - pad).max(viewport.x + pad);
                    py += 4.0;
                }
            } else if let Some(left_edge) = parent_left {
                let left_try = left_edge - width + 4.0;
                if left_try < viewport.x + pad {
                    // Left-edge cascade dock: never ping-pong back onto Level 1
                    px = viewport.x + pad;
                    py += 4.0;
                } else {
                    px = left_try;
                }
            }
        }
    }

    if py + height > viewport.bottom() - pad {
        py = (viewport.bottom() - height - pad).max(viewport.y + pad);
    }
    px = px.clamp(viewport.x + pad, (viewport.right() - width - pad).max(viewport.x + pad));
    py = py.max(viewport.y + pad);
    (px, py, dir)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItemKind {
    Normal,
    Danger,
    Separator,
    Header,
}

#[derive(Debug, Clone)]
pub struct LumaMenuItem {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub shortcut: Cow<'static, str>,
    pub kind: MenuItemKind,
    pub disabled: bool,
    pub checked: bool,
    pub radio_selected: bool,
    pub children: Vec<LumaMenuItem>,
}

impl LumaMenuItem {
    pub const fn action(id: &'static str, label: &'static str, shortcut: &'static str) -> Self {
        Self {
            id: Cow::Borrowed(id),
            label: Cow::Borrowed(label),
            shortcut: Cow::Borrowed(shortcut),
            kind: MenuItemKind::Normal,
            disabled: false,
            checked: false,
            radio_selected: false,
            children: Vec::new(),
        }
    }

    pub fn action_owned(id: impl Into<String>, label: impl Into<String>, shortcut: impl Into<String>) -> Self {
        Self {
            id: Cow::Owned(id.into()),
            label: Cow::Owned(label.into()),
            shortcut: Cow::Owned(shortcut.into()),
            kind: MenuItemKind::Normal,
            disabled: false,
            checked: false,
            radio_selected: false,
            children: Vec::new(),
        }
    }

    pub const fn danger(id: &'static str, label: &'static str, shortcut: &'static str) -> Self {
        Self {
            id: Cow::Borrowed(id),
            label: Cow::Borrowed(label),
            shortcut: Cow::Borrowed(shortcut),
            kind: MenuItemKind::Danger,
            disabled: false,
            checked: false,
            radio_selected: false,
            children: Vec::new(),
        }
    }

    pub fn danger_owned(id: impl Into<String>, label: impl Into<String>, shortcut: impl Into<String>) -> Self {
        Self {
            id: Cow::Owned(id.into()),
            label: Cow::Owned(label.into()),
            shortcut: Cow::Owned(shortcut.into()),
            kind: MenuItemKind::Danger,
            disabled: false,
            checked: false,
            radio_selected: false,
            children: Vec::new(),
        }
    }

    pub const fn separator() -> Self {
        Self {
            id: Cow::Borrowed(""),
            label: Cow::Borrowed(""),
            shortcut: Cow::Borrowed(""),
            kind: MenuItemKind::Separator,
            disabled: false,
            checked: false,
            radio_selected: false,
            children: Vec::new(),
        }
    }

    pub const fn header(label: &'static str) -> Self {
        Self {
            id: Cow::Borrowed(""),
            label: Cow::Borrowed(label),
            shortcut: Cow::Borrowed(""),
            kind: MenuItemKind::Header,
            disabled: false,
            checked: false,
            radio_selected: false,
            children: Vec::new(),
        }
    }

    pub fn submenu(label: &'static str, children: Vec<LumaMenuItem>) -> Self {
        Self {
            id: Cow::Borrowed(""),
            label: Cow::Borrowed(label),
            shortcut: Cow::Borrowed(""),
            kind: MenuItemKind::Normal,
            disabled: false,
            checked: false,
            radio_selected: false,
            children,
        }
    }

    pub fn submenu_owned(label: impl Into<String>, children: Vec<LumaMenuItem>) -> Self {
        Self {
            id: Cow::Borrowed(""),
            label: Cow::Owned(label.into()),
            shortcut: Cow::Borrowed(""),
            kind: MenuItemKind::Normal,
            disabled: false,
            checked: false,
            radio_selected: false,
            children,
        }
    }

    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub const fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub const fn with_radio(mut self, selected: bool) -> Self {
        self.radio_selected = selected;
        self
    }

    #[inline]
    pub fn is_interactive(&self) -> bool {
        !self.disabled && matches!(self.kind, MenuItemKind::Normal | MenuItemKind::Danger)
    }

    #[inline]
    pub fn has_submenu(&self) -> bool {
        !self.children.is_empty()
    }
}

/// Result of clicking on a `LumaMenu`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuClickResult {
    /// An enabled leaf item was clicked; the menu has been closed and this action ID should run.
    Action(String),
    /// Click landed inside a panel (submenu parent, header, separator, or disabled item) — keep open!
    KeepOpen,
    /// Click landed outside all menu panels; the menu has been closed.
    Outside,
}

/// One floating level in a cascading `LumaMenu` stack.
#[derive(Debug, Clone)]
pub struct MenuPanel {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub max_height: f32,
    pub depth: usize,
    pub cascade_dir: i8,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub retire_chain_id: u64,
    dropdown: Option<u32>,
    pub title: Cow<'static, str>,
    pub items: Vec<LumaMenuItem>,
    pub hovered_idx: Option<usize>,
    pub pressed_idx: Option<usize>,
    pub opened_child_idx: Option<usize>,
    pub hover_pill: SlideIndicator,
    // 分隔线和行间留白不响应点击，但不能重置滑块的位置。
    last_hover: Option<usize>,
    hover_opacity: f32,
    pub open_spring: SpringValue,
    pub scroll: SpringScroll,
    pub tab_colors: Option<Box<tab_menu::TabColors>>,
}

impl MenuPanel {
    pub fn content_height(&self) -> f32 {
        let mut h = 8.0f32;
        for item in &self.items {
            h += match item.kind {
                MenuItemKind::Separator => 9.0,
                MenuItemKind::Header => 24.0,
                MenuItemKind::Normal | MenuItemKind::Danger => 31.0,
            };
        }
        h
    }

    pub fn header_height(&self) -> f32 {
        if self.tab_colors.is_some() { 44.0 } else if self.title.is_empty() { 0.0 } else { 26.0 }
    }

    pub fn display_height(&self) -> f32 {
        (self.header_height() + self.content_height()).min(self.max_height).max(40.0)
    }

    pub fn rect(&self) -> RectF {
        RectF::new(self.x, self.y, self.width, self.display_height())
    }

    /// Computes live animated rect anchored at `(anchor_x, anchor_y)` plus inherited parent cascade delta.
    pub fn animated_rect(&self, cascade_dx: f32, cascade_dy: f32) -> RectF {
        let t = self.open_spring.value.clamp(0.0, 1.0);
        let full_r = self.rect();
        let cur_w = (full_r.w * (0.24 + 0.76 * t)).max(24.0);
        let cur_h = (full_r.h * (0.20 + 0.80 * t)).max(20.0);
        let px = ((self.anchor_x - full_r.x) / full_r.w.max(1.0)).clamp(0.0, 1.0);
        let py = ((self.anchor_y - full_r.y) / full_r.h.max(1.0)).clamp(0.0, 1.0);
        let cur_x = self.anchor_x - cur_w * px + cascade_dx;
        let cur_y = self.anchor_y - cur_h * py + cascade_dy;
        RectF::new(cur_x, cur_y, cur_w, cur_h)
    }

    pub fn list_viewport(&self) -> RectF {
        let hh = self.header_height();
        let dh = self.display_height();
        RectF::new(self.x, self.y + hh, self.width, (dh - hh).max(20.0))
    }

    pub fn is_scrollable(&self) -> bool {
        self.content_height() > self.list_viewport().h + 1.0
    }

    /// Computes each item's Y offset relative to the top of the scrollable list area.
    pub fn item_y_rel(&self, target_idx: usize) -> f32 {
        let mut y = 4.0f32;
        for (i, item) in self.items.iter().enumerate() {
            if i == target_idx {
                return y;
            }
            y += match item.kind {
                MenuItemKind::Separator => 9.0,
                MenuItemKind::Header => 24.0,
                MenuItemKind::Normal | MenuItemKind::Danger => 31.0,
            };
        }
        y
    }

    fn glide(&mut self,dt:f32)->bool{
        let mut moving=step_highlight(&mut self.hover_pill.pos,dt) | self.hover_pill.extent.step(dt);
        if let Some(i)=self.hovered_idx {self.last_hover=Some(i);}
        let target=if self.hovered_idx.is_some(){1.}else{0.};
        if self.hover_opacity!=target {
            let step=if effective_motion_level()==0{1.}else{dt.max(0.)/if target>0.{0.07}else{0.14}};
            self.hover_opacity+= (target-self.hover_opacity).clamp(-step,step);
            if (target-self.hover_opacity).abs()<0.001 {self.hover_opacity=target;}
            moving=true;
        }
        if self.hover_opacity==0. && self.hovered_idx.is_none(){self.last_hover=None;}
        moving
    }
    fn popup_row_offset(&self) -> f32 {
        if self.dropdown.is_none() { return 0.; }
        let direction = if self.anchor_y > self.y { 5. } else { -5. };
        (1. - self.open_spring.value.clamp(0., 1.)) * direction
    }

    fn hit_item(&self, mx: f32, my: f32) -> Option<(usize, f32)> {
        let lv = self.list_viewport();
        if !lv.contains(mx, my) {
            return None;
        }
        let sy = self.scroll.offset();
        let dy = self.popup_row_offset();
        let mut cy = 4.0f32;
        for (i, item) in self.items.iter().enumerate() {
            let ih = match item.kind {
                MenuItemKind::Separator => 9.0,
                MenuItemKind::Header => 24.0,
                MenuItemKind::Normal | MenuItemKind::Danger => 31.0,
            };
            if item.is_interactive() {
                let screen_y = lv.y + cy - sy + dy;
                let r = RectF::new(self.x + 6.0, screen_y, self.width - if self.dropdown.is_some() && self.is_scrollable(){19.}else{12.}, 28.0);
                if r.contains(mx, my) {
                    return Some((i, cy));
                }
            }
            cy += ih;
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn new_positioned(
        depth: usize,
        x: f32,
        y: f32,
        width: f32,
        viewport: RectF,
        title: Cow<'static, str>,
        items: Vec<LumaMenuItem>,
        parent_left: Option<f32>,
        parent_cascade_dir: i8,
    ) -> Self {
        let max_h = (viewport.h - 24.0).clamp(140.0, 380.0);
        let mut panel = Self {
            x,
            y,
            width,
            max_height: max_h,
            depth,
            cascade_dir: parent_cascade_dir,
            anchor_x: x,
            anchor_y: y,
            retire_chain_id: 0,
            dropdown: None,
            title,
            items,
            hovered_idx: None,
            pressed_idx: None,
            opened_child_idx: None,
            hover_pill: SlideIndicator::new(4.0, 28.0),
            last_hover:None,hover_opacity:0.,
            open_spring: SpringValue::snappy(0.0),
            scroll: SpringScroll::new(),
            tab_colors: None,
        };
        let dh = panel.display_height();
        let (px, py, next_dir) = compute_submenu_origin(
            depth,
            x,
            y,
            width,
            dh,
            viewport,
            parent_left,
            parent_cascade_dir,
        );
        panel.x = px;
        panel.y = py;
        panel.cascade_dir = next_dir;
        if depth == 0 {
            // Exact mouse click point clamped inside the final panel rect!
            panel.anchor_x = x.clamp(px, px + width);
            panel.anchor_y = y.clamp(py, py + dh);
        } else {
            // Submenu blooms from its attachment edge on the parent panel
            panel.anchor_x = if next_dir < 0 { px + width } else { px };
            panel.anchor_y = (y + 14.0).clamp(py, py + dh);
        }
        let max_scroll = (panel.content_height() - panel.list_viewport().h).max(0.0);
        panel.scroll.set_max_scroll(max_scroll);
        if effective_motion_level() == 0 {
            panel.open_spring.snap(1.0);
        } else {
            panel.open_spring.set_target(1.0);
        }
        panel
    }
}

#[derive(Default)]
pub struct EmbeddedMenu {
    panel: Option<MenuPanel>,
}

impl EmbeddedMenu {
    pub fn tick(&mut self, dt: f32) -> bool {
        let dt = frame_delta(dt);
        self.panel.as_mut().is_some_and(|p| p.glide(dt) | p.scroll.tick(dt))
    }

    pub fn wheel(&mut self, x: f32, y: f32, delta: f32, reduced: bool) -> bool {
        let Some(p) = self.panel.as_mut().filter(|p| p.list_viewport().contains(x, y)) else {
            return false;
        };
        if reduced { p.scroll.jump_to(p.scroll.offset() + delta); }
        else { p.scroll.scroll_by(delta); }
        true
    }

    pub fn bind(
        &mut self,
        viewport: RectF,
        anchor: (f32, f32),
        width: f32,
        parent: Option<f32>,
        items: Vec<LumaMenuItem>,
        selected: Option<usize>,
        pointer: (f32, f32),
        pressed: Option<(f32, f32)>,
        progress: f32,
        reduced: bool,
    ) -> (RectF, Option<f32>, Vec<(usize, RectF)>) {
        self.bind_at(viewport,anchor,width,parent,items,selected,pointer,pressed,progress,reduced,false)
    }

    pub fn bind_toolbar_right(
        &mut self,
        viewport: RectF,
        anchor: (f32, f32),
        width: f32,
        parent: Option<f32>,
        items: Vec<LumaMenuItem>,
        selected: Option<usize>,
        pointer: (f32, f32),
        pressed: Option<(f32, f32)>,
        progress: f32,
        reduced: bool,
    ) -> (RectF, Option<f32>, Vec<(usize, RectF)>) {
        self.bind_at(viewport,anchor,width,parent,items,selected,pointer,pressed,progress,reduced,true)
    }

    fn bind_at(
        &mut self,
        viewport: RectF,
        anchor: (f32, f32),
        width: f32,
        parent: Option<f32>,
        items: Vec<LumaMenuItem>,
        selected: Option<usize>,
        pointer: (f32, f32),
        pressed: Option<(f32, f32)>,
        progress: f32,
        reduced: bool,
        toolbar: bool,
    ) -> (RectF, Option<f32>, Vec<(usize, RectF)>) {
        let mut p = MenuPanel::new_positioned(
            usize::from(parent.is_some()), anchor.0, anchor.1,
            width.min((viewport.w - 20.0).max(1.0)), viewport.inset(2.0, 2.0),
            Cow::Borrowed(""), items, parent, 1,
        );
        if toolbar && parent.is_none() {
            // 定位与展开都沿用按钮右边缘，内容超出下方空间才滚动。
            let right=anchor.0.min(viewport.right()-6.).max(viewport.x+p.width);
            p.x=right-p.width;
            p.y=anchor.1.max(viewport.y).min((viewport.bottom()-48.).max(viewport.y));
            p.anchor_x=right;
            p.anchor_y=p.y;
            p.max_height=(viewport.bottom()-p.y-8.).max(40.);
            p.scroll.set_max_scroll((p.content_height()-p.list_viewport().h).max(0.));
        }
        let same = self.panel.as_ref().filter(|old| old.x == p.x && old.y == p.y
            && old.items.len() == p.items.len() && old.items.iter().zip(&p.items).all(|(a,b)| a.label == b.label));
        if let Some(old) = same {
            p.scroll = old.scroll.clone();
            p.scroll.set_max_scroll((p.content_height() - p.list_viewport().h).max(0.0));
            p.hover_pill = old.hover_pill.clone();
            p.last_hover=old.hovered_idx.or(old.last_hover);
            p.hover_opacity=old.hover_opacity;
        }
        p.open_spring.snap(if reduced { 1.0 } else { progress.clamp(0.0, 1.0) });
        p.opened_child_idx = selected;
        let frame = p.animated_rect(0., 0.);
        let locate = |p: &MenuPanel, x: f32, y: f32| {
            if p.open_spring.value <= 0.02 || !frame.contains(x, y) { return None; }
            p.hit_item(x + p.x - frame.x, y + p.y - frame.y)
        };
        if let Some((idx, y)) = locate(&p, pointer.0, pointer.1) {
            p.hovered_idx = Some(idx);
            if reduced || p.last_hover.is_none() { p.hover_pill.snap(y, 28.0); }
            else { p.hover_pill.set_target(y, 28.0); }
            p.pressed_idx = pressed.and_then(|(x, y)| locate(&p, x, y)).map(|(i, _)| i).filter(|&i| i == idx);
        }
        let clip = p.list_viewport();
        let mut hits = Vec::new();
        let mut sub_y = None;
        let mut y = clip.y + 4.0 - p.scroll.offset();
        for (idx, item) in p.items.iter().enumerate() {
            let top = y.max(clip.y);
            let bottom = (y + 28.0).min(clip.bottom());
            if item.is_interactive() && bottom > top {
                let frame_top = top + frame.y - p.y;
                let frame_bottom = (bottom + frame.y - p.y).min(frame.bottom());
                if p.open_spring.value > 0.02 && frame_bottom > frame_top {
                    hits.push((idx, RectF::new(frame.x + 6., frame_top, frame.w - 12., frame_bottom - frame_top)));
                }
                if selected == Some(idx) { sub_y = Some(top); }
            }
            y += match item.kind {
                MenuItemKind::Separator => 9.0,
                MenuItemKind::Header => 24.0,
                _ => 31.0,
            };
        }
        let bounds = p.rect();
        self.panel = Some(p);
        (bounds, sub_y, hits)
    }
}

#[test]
fn embedded_menu_clips_hits_and_keeps_disabled_rows_inert() {
    let mut menu = EmbeddedMenu::default();
    let items = (0..24).map(|i| LumaMenuItem::action("a","a","").with_disabled(i==0)).collect();
    let (rect, active, hits) = menu.bind(RectF::new(0.,0.,260.,280.), (250.,200.), 180., None,
        items, Some(1), (0.,0.), None, 1.0, false);
    assert!(active.is_some());
    assert!(rect.right() <= 250. && rect.bottom() <= 270.);
    assert!(hits.iter().all(|(i, r)| *i != 0 && r.y >= rect.y && r.bottom() <= rect.bottom()));
    assert!(hits.len() < 23);
    assert!(menu.wheel(rect.x+10., rect.y+10., 64., true));
    assert!(!menu.wheel(0.,0.,64.,true));
    let items = (0..20).map(|_| LumaMenuItem::action("b","b","")).collect();
    let (_, _, hidden) = menu.bind(RectF::new(0.,0.,280.,280.), (0.,0.), 160., Some(20.),
        items, None, (0.,0.), None, 0., false);
    assert!(hidden.is_empty());
}

/// Stateful N-level cascading + scrollable unified context menu with true parallel
/// open/close submenu transitions.
#[derive(Debug, Clone, Default)]
pub struct LumaMenu {
    pub open: bool,
    pub viewport: RectF,
    pub panels: Vec<MenuPanel>,
    /// Displaced submenus currently animating smoothly closed in parallel with newly opened panels.
    pub closing_panels: Vec<MenuPanel>,
    next_chain_id: u64,
    aim: crate::menu_aim::MenuAim,
    aim_depth: usize,
}

/// 设置项按钮的绘制和菜单展开共用箭头坐标。
pub fn dropdown_arrow(rect: RectF) -> (f32, f32) {
    (rect.right() - 16., rect.y + 0.5 * rect.h)
}

pub(crate) fn dropdown_angle(t:f32)->f32 {
    std::f32::consts::FRAC_PI_2 - std::f32::consts::PI*t.clamp(0.,1.)
}

impl LumaMenu {
    pub fn command_row_at(&self,x:f32,y:f32)->Option<RectF>{
        let p=self.panels.first()?;
        let (_,dy)=p.hit_item(x,y)?;
        Some(RectF::new(p.x+6.,p.list_viewport().y+dy-p.scroll.offset()+p.popup_row_offset(),p.width-12.,28.))
    }
    pub fn dropdown_open(&self)->bool {
        self.open && self.panels.first().is_some_and(|p|p.dropdown.is_some())
    }

    /// 返回被确认的选项；导航和取消沿用浮层的焦点及滚动状态。
    pub fn dropdown_key(&mut self,key:u16,repeat:bool)->Option<String> {
        if !self.dropdown_open(){return None;}
        let panel=self.panels.first_mut()?;
        let choices:Vec<_>=panel.items.iter().enumerate()
            .filter(|(_,it)|!it.disabled && matches!(it.kind,MenuItemKind::Normal|MenuItemKind::Danger))
            .map(|(i,_)|i).collect();
        let current=panel.hovered_idx.or_else(||panel.items.iter().position(|it|it.checked||it.radio_selected));
        let pos=current.and_then(|idx|choices.iter().position(|&v|v==idx));
        match key {
            0x1b|0x09=>self.close(),
            0x0d|0x20 if !repeat=>{
                let id=panel.items[*choices.get(pos?)?].id.to_string();
                self.close();
                return Some(id);
            }
            0x26|0x28|0x24|0x23 if !choices.is_empty()=>{
                let n=choices.len();
                let i = choices[match key {
                    0x26 => (pos.unwrap_or(0) + n - 1) % n,
                    0x28 => pos.map_or(0, |v| (v + 1) % n),
                    0x24 => 0,
                    _ => n - 1,
                }];
                let y=panel.item_y_rel(i);
                panel.hovered_idx=Some(i);
                panel.hover_pill.set_target(y,28.);
                let top=panel.scroll.offset().min(y).max(y+31.-panel.list_viewport().h);
                panel.scroll.jump_to(top);
            }
            _=>{}
        }
        None
    }

    /// 从箭头同列的按钮边缘展开。只改变动画支点，命中始终根据最终位置计算。
    pub fn show_dropdown(&mut self, owner:u32, button:RectF, viewport:RectF, items:Vec<LumaMenuItem>) {
        self.aim.reset();
        self.retire_panels_from(0);
        self.viewport=viewport;
        self.open=true;
        let width=button.w.max(168.).min((viewport.w-28.).max(1.));
        let x=(button.right()-width).clamp(viewport.x+14.,(viewport.right()-14.-width).max(viewport.x+14.));
        let mut root=MenuPanel::new_positioned(0,x,button.bottom(),width,viewport,"".into(),items,None,1);
        let below=viewport.bottom()-19.-button.bottom()-4.;
        let above=button.y-4.-viewport.y-13.;
        let upward=root.content_height()>below && above>below;
        root.max_height=(if upward{above}else{below}).max(40.);
        root.x=x;
        root.y=if upward{button.y-4.-root.display_height()}else{button.bottom()+4.};
        root.anchor_x=dropdown_arrow(button).0.clamp(x,x+width);
        root.anchor_y=if upward{root.rect().bottom()}else{root.y};
        root.dropdown=Some(owner);
        root.scroll.set_max_scroll((root.content_height()-root.list_viewport().h).max(0.));
        if let Some(i)=root.items.iter().position(|item|item.checked){
            root.scroll.jump_to((root.item_y_rel(i)+31.-root.list_viewport().h).max(0.));
        }
        if effective_motion_level()!=0 && let Some(i)=self.closing_panels.iter().rposition(|p|p.dropdown==Some(owner)){
            root.open_spring=self.closing_panels.remove(i).open_spring;
            root.open_spring.set_target(1.);
        }
        self.panels.push(root);
    }

    pub fn dropdown_progress(&self,owner:u32)->f32 {
        self.panels.iter().chain(self.closing_panels.iter().rev())
            .find(|p|p.dropdown==Some(owner))
            .map_or(0.,|p|p.open_spring.value.clamp(0.,1.))
    }

    /// Moves `self.panels[start_depth..]` into `self.closing_panels` so they animate closed smoothly
    /// in parallel rather than vanishing instantaneously.
    fn retire_panels_from(&mut self, start_depth: usize) {
        if start_depth >= self.panels.len() {
            return;
        }
        let instant = effective_motion_level() == 0;
        self.next_chain_id = self.next_chain_id.wrapping_add(1).max(1);
        let cid = self.next_chain_id;
        for mut p in self.panels.drain(start_depth..) {
            p.hovered_idx = None;
            p.opened_child_idx = None;
            p.retire_chain_id = cid;
            if instant {
                p.open_spring.snap(0.0);
            } else {
                p.open_spring.set_target(0.0);
                if p.open_spring.value > 0.02 {
                    self.closing_panels.push(p);
                }
            }
        }
        // Cap closing queue to avoid unbounded growth under frantic mouse waving
        if self.closing_panels.len() > 8 {
            let excess = self.closing_panels.len() - 8;
            self.closing_panels.drain(0..excess);
        }
    }

    pub fn show(
        &mut self,
        x: f32,
        y: f32,
        viewport: RectF,
        title: impl Into<Cow<'static, str>>,
        items: Vec<LumaMenuItem>,
    ) {
        self.aim.reset();
        self.retire_panels_from(0);
        self.viewport = viewport;
        self.open = true;
        let width = 232.0;
        let root = MenuPanel::new_positioned(0, x, y, width, viewport, title.into(), items, None, 1);
        self.panels.push(root);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.aim.reset();
        self.retire_panels_from(0);
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let dt = frame_delta(dt);
        let mut active = false;
        if let Some((x,y)) = self.aim.due(std::time::Instant::now()) {
            active |= self.update_hover(x,y);
        }
        active |= self.aim.pending();
        for p in &mut self.panels {
            if p.open_spring.step(dt) {
                active = true;
            }
            if p.glide(dt) {
                active = true;
            }
            if p.scroll.tick(dt) {
                active = true;
            }
        }
        for p in &mut self.closing_panels {
            if p.open_spring.step(dt) {
                active = true;
            }
            if p.glide(dt) {
                active = true;
            }
            if p.scroll.tick(dt) {
                active = true;
            }
        }
        self.closing_panels.retain(|p| p.open_spring.value > 0.02);
        if !self.open {
            self.panels.retain(|p| p.open_spring.value > 0.02);
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.aim.pending() || self.panels.iter().chain(self.closing_panels.iter()).any(|p| {
            !p.open_spring.is_settled() || p.hover_opacity!=if p.hovered_idx.is_some(){1.}else{0.} || p.hover_pill.is_animating() || p.scroll.is_animating()
        })
    }

    pub fn is_visible(&self) -> bool {
        self.panels.iter().any(|p| p.open_spring.value > 0.02)
            || self.closing_panels.iter().any(|p| p.open_spring.value > 0.02)
    }

    pub fn contains_point(&self, mx: f32, my: f32) -> bool {
        self.open && self.panels.iter().any(|p| p.rect().contains(mx, my))
    }

    /// Scrolls the menu panel under `(mx, my)` if scrollable; returns `true` when consumed.
    pub fn handle_wheel(&mut self, mx: f32, my: f32, delta_dip: f32) -> bool {
        self.aim.reset();
        if !self.open {
            return false;
        }
        for p in self.panels.iter_mut().rev() {
            if p.rect().contains(mx, my) {
                if p.is_scrollable() {
                    p.scroll.scroll_by(delta_dip);
                }
                return true;
            }
        }
        false
    }

    /// Handles a left-click at `(mx, my)`:
    /// - Leaf interactive item → closes menu and returns `MenuClickResult::Action(id)`.
    /// - Submenu parent item → ensures submenu is open and returns `MenuClickResult::KeepOpen`.
    /// - Non-interactive area inside any open panel → returns `MenuClickResult::KeepOpen`.
    /// - Outside all panels → closes menu and returns `MenuClickResult::Outside`.
    pub fn handle_click(&mut self, mx: f32, my: f32) -> MenuClickResult {
        self.aim.reset();
        if !self.open {
            return MenuClickResult::Outside;
        }
        let mut hit_panel: Option<usize> = None;
        for (pi, p) in self.panels.iter().enumerate().rev() {
            if p.rect().contains(mx, my) {
                hit_panel = Some(pi);
                break;
            }
        }
        let Some(pi) = hit_panel else {
            self.close();
            return MenuClickResult::Outside;
        };

        let found = self.panels[pi].hit_item(mx, my);
        if let Some((idx, rel_y)) = found {
            let item = self.panels[pi].items[idx].clone();
            if item.has_submenu() {
                self.aim.track((mx,my));
                self.aim_depth = pi;
                if self.panels[pi].opened_child_idx != Some(idx) {
                    let lv = self.panels[pi].list_viewport();
                    let sy = self.panels[pi].scroll.offset();
                    let parent_x = self.panels[pi].x;
                    let parent_w = self.panels[pi].width;
                    let parent_dir = self.panels[pi].cascade_dir;
                    self.panels[pi].opened_child_idx = Some(idx);
                    self.retire_panels_from(pi + 1);
                    let child_x = if parent_dir < 0 {
                        parent_x - 224.0 + 4.0
                    } else {
                        parent_x + parent_w - 4.0
                    };
                    let child_y = lv.y + rel_y - sy - 6.0;
                    let child_panel = MenuPanel::new_positioned(
                        pi + 1,
                        child_x,
                        child_y,
                        224.0,
                        self.viewport,
                        item.label,
                        item.children,
                        Some(parent_x),
                        parent_dir,
                    );
                    self.panels.push(child_panel);
                }
                return MenuClickResult::KeepOpen;
            }
            let cmd = item.id.into_owned();
            self.close();
            return MenuClickResult::Action(cmd);
        }

        MenuClickResult::KeepOpen
    }

    /// Updates hover across the cascading stack and smoothly opens/retires child submenus in parallel.
    pub fn update_hover(&mut self, mx: f32, my: f32) -> bool {
        if !self.open {
            return false;
        }
        let mut hit_panel: Option<usize> = None;
        for (pi, p) in self.panels.iter().enumerate().rev() {
            if p.rect().contains(mx, my) {
                hit_panel = Some(pi);
                break;
            }
        }
        let Some(pi) = hit_panel else {
            self.aim.reset();
            if self.dropdown_open() {
                return self.panels[0].hovered_idx.take().is_some();
            }
            return false;
        };

        if self.aim_depth == pi
            && let Some(child) = self.panels.get(pi + 1)
            && self.panels[pi].hit_item(mx, my).map(|(idx, _)| idx) != self.panels[pi].opened_child_idx
            && self.aim.delay((mx, my), child.rect(), std::time::Instant::now()).is_some()
        {
            return true;
        }
        self.aim_depth = pi;
        self.aim.track((mx,my));

        let mut changed = false;
        let mut spawn_child: Option<(usize, f32, f32, f32, i8, Cow<'static, str>, Vec<LumaMenuItem>)> = None;
        let mut retire_from: Option<usize> = None;

        {
            let p = &mut self.panels[pi];
            let lv = p.list_viewport();
            let sy = p.scroll.offset();
            let found = p.hit_item(mx, my);

            let new_idx = found.map(|(i, _)| i);
            if new_idx != p.hovered_idx {
                if let Some((_, rel_y)) = found {
                    if effective_motion_level()==0 || (p.hovered_idx.is_none() && p.last_hover.is_none()) {
                        p.hover_pill.snap(rel_y, 28.0);
                    } else {
                        p.hover_pill.set_target(rel_y, 28.0);
                    }
                }
                p.hovered_idx = new_idx;
                changed = true;
            }

            if let Some((idx, rel_y)) = found
            {
                let item = &p.items[idx];
                if item.has_submenu() {
                    if p.opened_child_idx != Some(idx) {
                        p.opened_child_idx = Some(idx);
                        let child_x = if p.cascade_dir < 0 {
                            p.x - 224.0 + 4.0
                        } else {
                            p.x + p.width - 4.0
                        };
                        let child_y = lv.y + rel_y - sy - 6.0;
                        spawn_child = Some((
                            pi + 1,
                            child_x,
                            child_y,
                            p.x,
                            p.cascade_dir,
                            item.label.clone(),
                            item.children.clone(),
                        ));
                        changed = true;
                    }
                } else if p.opened_child_idx.is_some() {
                    p.opened_child_idx = None;
                    retire_from = Some(pi + 1);
                    changed = true;
                }
            }
        }

        if let Some(level) = retire_from {
            self.retire_panels_from(level);
        }
        if let Some((level, cx, cy, parent_left, parent_dir, title, children)) = spawn_child {
            // Retire previous sibling submenu into `closing_panels` so it animates out IN PARALLEL
            // while the new child panel springs in!
            self.retire_panels_from(level);
            let child_panel = MenuPanel::new_positioned(
                level,
                cx,
                cy,
                224.0,
                self.viewport,
                title,
                children,
                Some(parent_left),
                parent_dir,
            );
            self.panels.push(child_panel);
        }
        changed
    }
}

// 让快捷键在菜单宽度足够时淡入。
#[cfg(any(windows,test))]
fn shortcut_opacity(width:f32, full:f32, available:f32)->f32{
    ((width/full.max(1.)-0.88)/0.12).clamp(0.,1.)*((available-36.)/24.).clamp(0.,1.)
}

pub const COMMAND_PAD: f32 = 8.;
pub const COMMAND_HEIGHT: f32 = 34.;
pub const COMMAND_GAP: f32 = 4.;

/// 界面线程越过多个刷新周期时，保留展开、收起和高亮的中间帧。
// 菜单滑块独立于命中。长距离换行限制速度，反向时不越过新的目标。
pub fn step_highlight(s: &mut crate::motion::SpringValue, dt: f32) -> bool {
    let before = s.value;
    s.stiffness = 900.;
    s.damping = 60.;
    let dt = frame_delta(dt);
    let distance = s.target - before;
    if distance * s.velocity < 0. { s.velocity = 0.; }
    let active = s.step(dt);
    if effective_motion_level() != 0 {
        // 低帧率或连续跨行时，单帧也不能直接越过一行。
        let limit = (1740. * dt).min(18.);
        let step = (s.value - before).clamp(-limit, limit);
        s.value = before + step;
        s.velocity = s.velocity.clamp(-1740., 1740.);
        if (s.target - s.value) * distance <= 0. { s.snap(s.target); }
    }
    active || before != s.value || !s.is_settled()
}

#[test]
fn menu162_reversal_and_long_frame_keep_highlight_in_bounds() {
    let mut s = crate::motion::SpringValue::smooth(12.);
    for target in [530., 35., 94., 6., 110.] {
        s.set_target(target);
        for dt in [0.016, 0.08, 0.008, 0.016] {
            let before = s.value;
            step_highlight(&mut s, dt);
            assert!((before.min(target)..=before.max(target)).contains(&s.value));
            assert!((before - s.value).abs() <= 18.01);
        }
    }
    for _ in 0..120 { step_highlight(&mut s, 0.016); }
    assert_eq!(s.value, 110.);
}

pub fn frame_delta(dt:f32)->f32 { dt.clamp(0.,1./40.) }

pub fn cascade_x(parent: (i32,i32), width:i32, bounds:(i32,i32), scale:f32)->(i32,bool) {
    let gap=(5.*scale).round() as i32;
    let right=parent.1+gap;
    let left=parent.0-width-gap;
    let opens_right=right+width <= bounds.1 ||
        (left < bounds.0 && bounds.1-parent.1 >= parent.0-bounds.0);
    let x=if opens_right {right} else {left};
    (x.clamp(bounds.0,(bounds.1-width).max(bounds.0)),opens_right)
}

fn command_parts(label:&str)->(&str,&str){
    if let Some((title,hint))=label.split_once('\t'){return (title,hint)}
    if let Some(title)=label.strip_suffix(['▸','›']){return (title.trim_end(),"›")}
    (label,"")
}

#[cfg(windows)]
pub mod d2d {
    use super::{LumaMenu, LumaMenuVisualTokens, MenuItemKind, MenuPanel};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    #[allow(clippy::too_many_arguments)]
    pub fn render_luma_context_menu(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        h: f32,
        labels: &[String],
        hovered_idx: Option<usize>,
        highlight_y_dip: Option<f32>,
        open_progress: f32,
        fold_from_top: bool,
        fold_from_left: bool,
    ) {
        let raw_t = open_progress.clamp(0.0, 1.08);
        let fold_t = raw_t.clamp(0.0, 1.0);
        if fold_t <= 0.03 {
            return;
        }
        // Smooth organic alpha curve (prevents harsh guillotine pop on collapse)
        let alpha = fold_t.powf(0.82).clamp(0.0, 1.0);
        // Gentle scale from cursor anchor corner (0.82 -> 1.0 + tiny spring overshoot)
        let scale_w = (0.82 + 0.18 * raw_t).clamp(0.70, 1.02);
        let scale_h = (0.68 + 0.32 * raw_t).clamp(0.45, 1.02);
        let vis_w = (w * scale_w).max(24.0).min(w);
        let vis_h = (h * scale_h).max(16.0).min(h);
        let x0 = if fold_from_left { 0.0 } else { (w - vis_w).max(0.0) };
        let y0 = if fold_from_top { 0.0 } else { (h - vis_h).max(0.0) };
        // Subtle 5 DIP directional glide toward/away from cursor origin
        let lift_y = (1.0 - fold_t) * if fold_from_top { -5.0 } else { 5.0 };

        use super::{COMMAND_PAD as CTX_MENU_PAD_DIP, COMMAND_HEIGHT as CTX_MENU_ROW_H_DIP, COMMAND_GAP as CTX_MENU_ROW_GAP_DIP};
        let tokens=LumaMenuVisualTokens::from_palette(palette);
        let shell = RectF::new(
            x0 + 1.0,
            y0 + 1.0,
            (vis_w - 2.0).max(20.0),
            (vis_h - 2.0).max(12.0),
        );
        canvas.draw_command_surface(shell,&tokens,alpha);
        // D9: Lower early-frame cutoff so opening/hovered context menus never flash empty.
        if fold_t < 0.05 {
            return;
        }

        canvas.push_clip(shell);
        let content_alpha = ((fold_t - 0.04) / 0.96).clamp(0.0, 1.0);
        let content_x = x0;
        let content_w = vis_w;

        // Smooth gliding hover highlight pill + glowing left accent bar
        if let Some(hy) = highlight_y_dip {
            let hl_y = y0 + hy + lift_y;
            let hl = RectF::new(
                content_x + CTX_MENU_PAD_DIP - 1.0,
                hl_y,
                (content_w - (CTX_MENU_PAD_DIP - 1.0) * 2.0).max(32.0),
                CTX_MENU_ROW_H_DIP,
            );
            canvas.draw_command_highlight(hl,&tokens,content_alpha,0.,false);
        }

        let stride = CTX_MENU_ROW_H_DIP + CTX_MENU_ROW_GAP_DIP;
        for (i, raw_label) in labels.iter().enumerate() {
            let top = y0 + CTX_MENU_PAD_DIP + (i as f32) * stride + lift_y;
            let (sep_before, label_full) = if let Some(rest) = raw_label.strip_prefix('\x1f') {
                (true, rest)
            } else {
                (false, raw_label.as_str())
            };
            if sep_before && i > 0 {
                canvas.fill_rect(
                    RectF::new(
                        content_x + CTX_MENU_PAD_DIP + 8.0,
                        top - 2.0,
                        (content_w - (CTX_MENU_PAD_DIP + 8.0) * 2.0).max(24.0),
                        1.0,
                    ),
                    tokens.divider.mul_alpha(content_alpha),
                );
            }

            let (label,hint)=super::command_parts(label_full);
            let hov_t=if hovered_idx == Some(i) {
                highlight_y_dip.map_or(1.,|hy| (1.-((top-y0-lift_y-hy)/stride).abs()).clamp(0.,1.))
            } else {0.};
            let text=if label.starts_with('✓') {tokens.accent} else {tokens.text_primary};
            let row=RectF::new(content_x+CTX_MENU_PAD_DIP,top,content_w-2.*CTX_MENU_PAD_DIP,CTX_MENU_ROW_H_DIP);
            let columns=crate::file_menu::file_row_columns(row,hint);
            let label_x=row.x+13.;
            let text_rect=RectF::new(label_x,top,(columns.title.right()-label_x).max(0.),row.h);
            canvas.draw_text_vcenter(label,text_rect,TextStyle::Body,text.mul_alpha(content_alpha));
            canvas.draw_command_hint(hint,columns.hint,tokens.text_muted
                .lerp(tokens.text_secondary,hov_t).mul_alpha(content_alpha));
        }
        canvas.pop_clip();
    }

    impl LumaCanvas {
        pub(crate) fn draw_command_shadow(&self,mr:RectF,corner_radius:f32,palette:&LumaPalette,t:f32) {
                // 同心圆角渐变在面板裁切前绘制；外缘收至透明。
                let density=if palette.is_dark {0.050}else{0.028};
                for i in (1..=14).rev(){
                    let spread=i as f32;
                    let strength=1.-spread/15.;
                    self.fill_rounded(mr.inset(-spread,-spread).translate(0.,4.),
                        corner_radius+spread,Rgba::new(0.,0.,0.,density*strength*t));
                }
        }

        pub(crate) fn draw_command_surface(&self, r:RectF, t:&LumaMenuVisualTokens, alpha:f32) {
            self.fill_rounded(r,t.corner_radius,t.panel_bg.mul_alpha(alpha));
            self.stroke_rounded(r,t.corner_radius,1.,t.border.mul_alpha(alpha));
            let pad=(t.corner_radius+2.).min(r.w*0.4);
            self.fill_rect(RectF::new(r.x+pad,r.y+0.8,(r.w-2.*pad).max(0.),1.),t.specular_top.mul_alpha(alpha*0.66));
        }

        pub(crate) fn draw_command_highlight(&self,r:RectF,t:&LumaMenuVisualTokens,alpha:f32,press:f32,danger:bool) {
            if alpha<=0.002 {return}
            let tone=if danger {t.danger} else {t.accent};
            let bg=if danger {t.danger_soft} else {t.hover_bg.lerp(t.active_bg,press.clamp(0.,1.))};
            self.fill_rounded(r,7.,bg.mul_alpha(alpha));
            self.fill_rounded(RectF::new(r.x+3.,r.y+7.,3.,(r.h-14.).max(5.)),1.5,tone.mul_alpha(alpha));
        }

        pub(crate) fn draw_command_hint(&self,hint:&str,rect:RectF,color:Rgba){
            if hint.is_empty()||rect.w<4.||color.a<=0.002{return}
            if matches!(hint,"▸"|"›"|"▶") {
                let x=rect.right()-7.;
                let y=rect.y+rect.h*0.5;
                self.draw_line(x-2.,y-3.5,x+1.5,y,1.35,color);
                self.draw_line(x+1.5,y,x-2.,y+3.5,1.35,color);
                return;
            }
            unsafe {
                use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
                let alignment=self.fmt_caption.GetTextAlignment();
                let _=self.fmt_caption.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                self.draw_text_vcenter(hint,rect,TextStyle::Caption,color);
                let _=self.fmt_caption.SetTextAlignment(alignment);
            }
        }

        pub fn draw_embedded_menu(&self, menu: &super::EmbeddedMenu, palette: &LumaPalette, interactive: bool) {
            if let Some(panel) = &menu.panel {
                let tokens = LumaMenuVisualTokens::from_palette(palette);
                self.draw_single_menu_panel(panel, tokens.corner_radius, palette, &tokens, interactive, true, 0.0, 0.0);
            }
        }

        /// 选项列表沿用下拉按钮材质和右侧选中标记，文字按最终宽度测量。
        fn draw_popup_options(&self,panel:&MenuPanel,mr:RectF,p:&LumaPalette,t:f32,interactive:bool) {
            let radius=11.;
            self.draw_command_shadow(mr,radius,p,t);
            let body=p.card_bg.lerp(p.window_bg,0.22).with_alpha(0.985*t);
            self.fill_rounded(mr,radius,body);
            self.stroke_rounded(mr.inset(0.5,0.5),radius,1.,p.card_border.mul_alpha(0.7*t));
            self.fill_rounded(RectF::new(mr.x+radius,mr.y+1.,(mr.w-2.*radius).max(0.),1.),
                0.5,p.specular_top.mul_alpha(t));
            self.draw_proximity_reveal(mr,radius,p,t*0.20,false);
            self.push_clip(mr.inset(3.,3.));
            let view=panel.list_viewport();
            let sy=panel.scroll.offset();
            let scrollable=panel.is_scrollable();
            let width=(view.w-if scrollable{19.}else{12.}).max(1.);
            let x=view.x+6.;
            let opacity=((t-0.2)/0.8).clamp(0.,1.);
            let inset=panel.popup_row_offset();
            let top=view.y-sy+inset;
            if interactive && panel.hover_opacity>0.{
                let pill=RectF::new(x,top+panel.hover_pill.pos.value,width,28.);
                let pressed=panel.pressed_idx.is_some() && panel.pressed_idx==panel.hovered_idx;
                self.fill_rounded(pill,7.,p.text_primary.with_alpha(if pressed{0.115}else{0.065}).mul_alpha(opacity*panel.hover_opacity));
            }
            let mut y=top+4.;
            for item in &panel.items {
                let height:f32=match item.kind{MenuItemKind::Separator=>9.,MenuItemKind::Header=>24.,_=>31.};
                let row=RectF::new(x,y,width,(height-3.).max(1.));
                y+=height;
                if row.y>mr.bottom(){break;}
                if row.bottom()<mr.y{continue;}
                if item.kind==MenuItemKind::Separator {
                    self.fill_rect(RectF::new(x+6.,row.y+4.,(width-12.).max(1.),1.),LumaMenuVisualTokens::from_palette(p).divider.mul_alpha(opacity));
                    continue;
                }
                let selected=item.checked||item.radio_selected;
                if selected{self.fill_rounded(row,7.,p.accent_soft.mul_alpha(0.78*opacity));}
                let style=if selected {TextStyle::BodyBold} else if item.kind==MenuItemKind::Header {TextStyle::Caption} else {TextStyle::Body};
                let fg=if item.disabled || item.kind==MenuItemKind::Header{p.text_muted}else if selected{p.accent}else{p.text_primary};
                let hint=if item.shortcut.is_empty(){0.}else{(self.measure_text_width(&item.shortcut,TextStyle::Caption)+12.).min(width*0.55)};
                let label=RectF::new(x+9.,row.y,(width-hint-if selected{38.}else{18.}).max(1.),row.h);
                if hint>0.{
                    self.draw_text_vcenter(&self.fit_label(&item.shortcut,hint-10.,TextStyle::Caption),RectF::new(label.right()+10.,row.y,hint-10.,row.h),TextStyle::Caption,p.text_secondary.mul_alpha(opacity));
                }
                self.draw_text_vcenter(&self.fit_label(&item.label,label.w,style),label,style,fg.mul_alpha(opacity));
                if selected {
                    let (cx,cy)=(row.right()-14.,row.y+14.);
                    self.draw_line(cx-5.,cy,cx-1.5,cy+3.5,1.7,fg.mul_alpha(opacity));
                    self.draw_line(cx-1.5,cy+3.5,cx+5.,cy-4.,1.7,fg.mul_alpha(opacity));
                }
            }
            if scrollable {
                let total=panel.content_height();
                let length=(view.h-12.).max(1.);
                let h=(length*view.h/total).max(14.).min(length);
                let frac=(sy/(total-view.h).max(1.)).clamp(0.,1.);
                self.fill_rounded(RectF::new(view.right()-8.,view.y+6.+(length-h)*frac,3.,h),
                    1.5,p.text_muted.mul_alpha(0.52*opacity));
            }
            self.pop_clip();
        }

        fn draw_single_menu_panel(
            &self,
            panel: &MenuPanel,
            corner_radius: f32,
            palette: &LumaPalette,
            tokens: &LumaMenuVisualTokens,
            interactive: bool,
            _embedded: bool,
            cascade_dx: f32,
            cascade_dy: f32,
        ) -> Option<RectF> {
            let t = panel.open_spring.value.clamp(0.0, 1.0);
            if t <= 0.02 {
                return None;
            }
            // Exact cursor-pivot 2D bloom + inherited parent cascade motion!
            let mr = panel.animated_rect(cascade_dx, cascade_dy);

            if panel.dropdown.is_some() {
                self.draw_popup_options(panel,mr,palette,t,interactive);
                return Some(mr);
            } else {
                self.fill_rounded(
                    RectF::new(mr.x - 2.0, mr.y + 4.0, mr.w + 4.0, mr.h + 4.0),
                    corner_radius + 2.0,
                    Rgba::new(0.0, 0.0, 0.0, 0.36 * t),
                );
            }

            self.push_clip(mr);
            self.draw_command_surface(mr,tokens,t);

            let hh = panel.header_height();
            if hh > 0.0 {
                if let Some(colors) = &panel.tab_colors {
                    colors.draw(self, mr, palette, t, interactive);
                } else {
                    self.draw_text(
                        &panel.title,
                        RectF::new(mr.x + 12.0, mr.y + 6.0, mr.w - 24.0, 16.0),
                        TextStyle::Caption,
                        tokens.text_muted.mul_alpha(t),
                    );
                }
                self.fill_rect(
                    RectF::new(mr.x + 10.0, mr.y + hh - 1.0, mr.w - 20.0, 1.0),
                    tokens.divider.mul_alpha(t * 0.7),
                );
            }

            let lv = RectF::new(mr.x, mr.y + hh, mr.w, (mr.h - hh).max(16.0));
            self.push_clip(lv);
            let sy = panel.scroll.offset();
            let scrollable = panel.is_scrollable();
            let right_pad = if scrollable { 14.0 } else { 6.0 };
            let has_left_gutter = panel.items.iter().any(|it| it.checked || it.radio_selected);
            let text_left = if panel.tab_colors.is_some() { 33.0 } else if has_left_gutter { 26.0 } else { 10.0 };
            let shortcut_width = if panel.tab_colors.is_some() { 98.0 } else { 56.0 };

            if interactive && let Some(active_i) = panel.hovered_idx.or(panel.opened_child_idx).or(panel.last_hover) {
                let pill_y = if panel.hovered_idx.is_some() || panel.opened_child_idx.is_none() {
                    lv.y + panel.hover_pill.pos.value - sy
                } else {
                    lv.y + panel.item_y_rel(active_i) - sy
                };
                let pill_r = RectF::new(mr.x + 6.0, pill_y, mr.w - 6.0 - right_pad, 28.0);
                let is_danger = panel
                    .items
                    .get(active_i)
                    .map(|it| it.kind == MenuItemKind::Danger)
                    .unwrap_or(false);
                let pressed = panel.pressed_idx == Some(active_i);
                let active=pressed || panel.opened_child_idx==Some(active_i);
                self.draw_command_highlight(pill_r,tokens,t*if active{1.}else{panel.hover_opacity},if active {1.} else {0.},is_danger);
            }

            let mut cy = 4.0f32;
            for (i, item) in panel.items.iter().enumerate() {
                match item.kind {
                    MenuItemKind::Separator => {
                        let y_line = lv.y + cy + 4.0 - sy;
                        if y_line >= lv.y && y_line <= lv.bottom() {
                            self.fill_rect(
                                RectF::new(mr.x + 10.0, y_line, mr.w - 14.0 - right_pad, 1.0),
                                tokens.divider.mul_alpha(t),
                            );
                        }
                        cy += 9.0;
                    }
                    MenuItemKind::Header => {
                        let y_hdr = lv.y + cy + 4.0 - sy;
                        if y_hdr + 20.0 >= lv.y && y_hdr <= lv.bottom() {
                            self.draw_text(
                                &item.label,
                                RectF::new(mr.x + 12.0, y_hdr, mr.w - 24.0, 16.0),
                                TextStyle::Badge,
                                tokens.accent.mul_alpha(t * 0.9),
                            );
                        }
                        cy += 24.0;
                    }
                    MenuItemKind::Normal | MenuItemKind::Danger => {
                        let rr = RectF::new(mr.x + 6.0, lv.y + cy - sy, mr.w - 6.0 - right_pad, 28.0);
                        if rr.bottom() >= lv.y && rr.y <= lv.bottom() {
                            let is_hov = interactive
                                && (panel.hovered_idx == Some(i) || panel.opened_child_idx == Some(i));
                            let fg = if item.disabled {
                                tokens.text_muted.mul_alpha(0.55)
                            } else {
                                match item.kind {
                                    MenuItemKind::Danger => tokens.danger,
                                    _ if is_hov => tokens.text_primary,
                                    _ => tokens.text_secondary.lerp(tokens.text_primary, 0.72),
                                }
                            };

                            if panel.tab_colors.is_some() {
                                super::tab_menu::draw_command(self, i, rr, fg.mul_alpha(t));
                            } else if item.checked {
                                self.draw_line(
                                    rr.x + 7.0,
                                    rr.y + 14.0,
                                    rr.x + 10.5,
                                    rr.y + 17.5,
                                    1.8,
                                    tokens.accent.mul_alpha(t),
                                );
                                self.draw_line(
                                    rr.x + 10.5,
                                    rr.y + 17.5,
                                    rr.x + 17.0,
                                    rr.y + 10.5,
                                    1.8,
                                    tokens.accent.mul_alpha(t),
                                );
                            } else if item.radio_selected {
                                self.fill_rounded(
                                    RectF::new(rr.x + 8.8, rr.y + 10.8, 6.4, 6.4),
                                    3.2,
                                    tokens.accent.mul_alpha(t),
                                );
                            }

                            let room=rr.w-text_left-shortcut_width-10.;
                            let hint=super::shortcut_opacity(mr.w,panel.rect().w,room);
                            let label_w = if !item.shortcut.is_empty() && hint>0. {
                                room
                            } else if item.has_submenu() {
                                rr.w - text_left - 24.0
                            } else {
                                rr.w - text_left - 8.0
                            };
                            self.draw_text(
                                &item.label,
                                RectF::new(rr.x + text_left, rr.y + 4.0, label_w.max(20.0), 20.0),
                                TextStyle::Body,
                                fg.mul_alpha(t),
                            );

                            let hint_r=RectF::new(rr.right()-shortcut_width-6.,rr.y,shortcut_width,28.);
                            if !item.shortcut.is_empty() && hint>0. {
                                self.draw_command_hint(&item.shortcut,hint_r,tokens.text_muted.mul_alpha(
                                    t * hint * if item.disabled {0.45} else {0.85}
                                ));
                            } else if item.has_submenu() {
                                self.draw_command_hint("›",hint_r,tokens.text_muted.mul_alpha(t));
                            }
                        }
                        cy += 31.0;
                    }
                }
            }
            self.pop_clip();

            if scrollable {
                let total_h = panel.content_height().max(1.0);
                let vp_h = lv.h.max(1.0);
                let max_s = (total_h - vp_h).max(1.0);
                let ratio = (vp_h / total_h).clamp(0.14, 1.0);
                let thumb_h = (vp_h - 12.0) * ratio;
                let frac = (sy / max_s).clamp(0.0, 1.0);
                let thumb_y = lv.y + 6.0 + frac * ((vp_h - 12.0) - thumb_h).max(0.0);
                self.fill_rounded(
                    RectF::new(mr.right() - 8.0, thumb_y, 4.0, thumb_h),
                    2.0,
                    tokens.text_muted.mul_alpha(0.45 * t),
                );
            }

            self.pop_clip();
            Some(mr)
        }

        /// Draws both retiring (`closing_panels`, fading out smoothly) and active cascading
        /// `LumaMenu` panels in parallel!
        pub fn draw_luma_menu(
            &self,
            menu: &LumaMenu,
            corner_radius: f32,
            palette: &LumaPalette,
        ) {
            if !menu.is_visible() {
                return;
            }
            let tokens = LumaMenuVisualTokens::from_palette(palette);
            // Draw retiring panels FIRST with connected telescopic cascade tracking:
            // child levels ride their parent's shrinking edge instead of floating in place!
            let mut closing_deltas: Vec<(u64, usize, f32, f32)> = Vec::new();
            for panel in &menu.closing_panels {
                let (dx, dy) = if panel.depth > 0 {
                    closing_deltas
                        .iter()
                        .rev()
                        .find(|(cid, d, _, _)| *cid == panel.retire_chain_id && *d == panel.depth - 1)
                        .map(|(_, _, x, y)| (*x, *y))
                        .unwrap_or((0.0, 0.0))
                } else {
                    (0.0, 0.0)
                };
                if let Some(mr) = self.draw_single_menu_panel(panel, corner_radius, palette, &tokens, false, false, dx, dy) {
                    let full_r = panel.rect();
                    let out_dx = if panel.cascade_dir < 0 {
                        mr.x - full_r.x
                    } else {
                        mr.right() - full_r.right()
                    };
                    let out_dy = mr.y - full_r.y;
                    closing_deltas.push((panel.retire_chain_id, panel.depth, out_dx, out_dy));
                }
            }
            let mut active_deltas: Vec<(usize, f32, f32)> = Vec::new();
            for panel in &menu.panels {
                let (dx, dy) = if panel.depth > 0 {
                    active_deltas
                        .iter()
                        .rev()
                        .find(|(d, _, _)| *d == panel.depth - 1)
                        .map(|(_, x, y)| (*x, *y))
                        .unwrap_or((0.0, 0.0))
                } else {
                    (0.0, 0.0)
                };
                if let Some(mr) = self.draw_single_menu_panel(panel, corner_radius, palette, &tokens, true, false, dx, dy) {
                    let full_r = panel.rect();
                    let out_dx = if panel.cascade_dir < 0 {
                        mr.x - full_r.x
                    } else {
                        mr.right() - full_r.right()
                    };
                    let out_dy = mr.y - full_r.y;
                    active_deltas.push((panel.depth, out_dx, out_dy));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropdown_glides_across_inert_gaps() {
        for dropdown in [false,true] {
            let mut menu=LumaMenu::default();
            let vp=RectF::new(0.,0.,680.,520.);
            let items=vec![LumaMenuItem::action("test","首项","");3];
            if dropdown {menu.show_dropdown(1,RectF::new(50.,40.,250.,32.),vp,items);}
            else {menu.show(50.,40.,vp,"",items);}
            menu.panels[0].open_spring.snap(1.);
            let r=menu.panels[0].list_viewport();
            let x=r.x+30.;
            menu.update_hover(x,r.y+12.);
            menu.tick(0.08);
            let start=menu.panels[0].hover_pill.pos.value;
            menu.update_hover(x,r.y+33.);
            assert!(menu.command_row_at(x,r.y+33.).is_none());
            menu.tick(0.008);
            menu.update_hover(x,r.y+42.);
            assert_eq!(menu.panels[0].hovered_idx,Some(1));
            if effective_motion_level()!=0 {
                assert_eq!(menu.panels[0].hover_pill.pos.value,start);
                menu.tick(0.016);
                let y=menu.panels[0].hover_pill.pos.value;
                assert!(y>start && y<start+31.);
            }
        }
    }

    #[test]
    fn dropdown_keyboard_skips_disabled_and_ignores_repeated_confirmation() {
        let mut menu = LumaMenu::default();
        let button = RectF::new(60., 40., 140., 32.);
        let viewport = RectF::new(0., 0., 360., 300.);
        let items = vec![
            LumaMenuItem::action("a", "A", "").with_checked(true),
            LumaMenuItem::action("b", "B", "").with_disabled(true),
            LumaMenuItem::action("c", "C", ""),
        ];
        menu.show_dropdown(220, button, viewport, items.clone());
        assert_eq!(dropdown_angle(0.5), 0.);
        assert_eq!(menu.dropdown_key(0x28, false), None);
        assert_eq!(menu.panels[0].hovered_idx, Some(2));
        assert_eq!(menu.dropdown_key(0x0d, true), None);
        assert!(menu.dropdown_open());
        assert_eq!(menu.dropdown_key(0x0d, false).as_deref(), Some("c"));
        menu.show_dropdown(220, button, viewport, items);
        assert_eq!(menu.dropdown_key(0x1b, false), None);
        assert!(!menu.dropdown_open());
    }
    #[test]
    fn dropdown_arrow_and_panel_are_collinear_on_both_sides() {
        let mut menu=LumaMenu::default();
        let vp=RectF::new(0.,35.,640.,560.);
        for (y,above) in [(92.,false),(535.,true)]{
            let button=RectF::new(506.,y,108.,34.);
            let items=vec![LumaMenuItem::action("test","首项","");5];
            menu.show_dropdown(42,button,vp,items);
            let root=&mut menu.panels[0];
            let (cx,cy)=dropdown_arrow(button);
            assert_eq!(cy,y+17.);
            assert_eq!(root.anchor_x,cx);
            let edge=if above{button.y-4.}else{button.bottom()+4.};
            assert_eq!(root.anchor_y,edge);
            assert!(root.rect().right()+14.<=vp.right());
            assert!(root.y-13.>=vp.y && root.rect().bottom()+19.<=vp.bottom());
            root.open_spring.snap(0.45);
            let mr=root.animated_rect(0.,0.);
            assert!(((if above{mr.bottom()}else{mr.y})-edge).abs()<0.01);
            assert!(mr.x<cx && cx<mr.right());
            assert_eq!(root.hit_item(root.x+14.,root.y+15.).unwrap().0,0);
            assert_eq!(menu.dropdown_progress(42),0.45);
            assert_eq!(menu.dropdown_progress(41),0.);
            menu.close();
            if effective_motion_level()!=0 {
                menu.show_dropdown(42,button,vp,vec![LumaMenuItem::action("test","首项","");5]);
                assert_eq!(menu.dropdown_progress(42),0.45);
                assert!(menu.closing_panels.is_empty());
            }
            menu=LumaMenu::default();
        }
    }

    #[test]
    fn dropdown_keeps_selected_choice_in_view_when_constrained() {
        let mut menu=LumaMenu::default();
        let vp=RectF::new(0.,36.,480.,300.);
        let button=RectF::new(320.,171.,132.,34.);
        let mut items=vec![LumaMenuItem::action("test","选择","");12];
        items[11].checked=true;
        menu.show_dropdown(5,button,vp,items);
        let panel=&menu.panels[0];
        assert!(panel.is_scrollable());
        let point=panel.y+panel.item_y_rel(11)-panel.scroll.offset()+12.;
        assert_eq!(panel.hit_item(panel.x+12.,point).unwrap().0,11);
        assert!(panel.rect().bottom()+19.<=vp.bottom());
    }

    #[test]
    fn cascade_leaves_a_scaled_gap_and_flips_at_the_work_area_edge() {
        assert_eq!(frame_delta(0.1),0.025);
        assert_eq!(frame_delta(0.008),0.008);
        assert_eq!(cascade_x((20,244),224,(0,980),1.),(249,true));
        assert_eq!(cascade_x((-320,-96),224,(-1024,0),2.),(-554,false));
        assert_eq!(command_parts("刷新\tF5"),("刷新","F5"));
        assert_eq!(command_parts("排序方式  ▸"),("排序方式","›"));
    }

    #[test]
    fn menu_highlights_follow_the_current_palette_in_both_modes() {
        for p in [LumaPalette::dark(), LumaPalette::light()] {
            let violet = p.with_accent(Rgba::from_u8(151, 84, 195, 255));
            let green = p.with_accent(Rgba::from_u8(15, 146, 85, 255));
            let first = LumaMenuVisualTokens::from_palette(&violet);
            let next = LumaMenuVisualTokens::from_palette(&green);
            assert_eq!(first.hover_bg, next.hover_bg);
            assert_eq!(first.active_bg, next.active_bg);
            assert_eq!(next.accent,green.accent);
            assert_eq!(first.border,next.border);
            assert!(next.panel_bg.a >= 0.99 && next.border.a < 0.15);
            assert_eq!(first.danger_soft, next.danger_soft);
            assert_eq!(first.text_primary, next.text_primary);
        }
    }

    #[test]
    fn shortcut_fades_before_label_can_overlap(){
        for w in 1..=264 {
            let room=w as f32-150.;
            let alpha=shortcut_opacity(w as f32,264.,room);
            if room<36. || w<=232 {assert_eq!(alpha,0.);}
        }
        assert!(shortcut_opacity(264.,264.,114.)>0.99);
        assert_eq!(shortcut_opacity(150.,150.,0.),0.);
    }
    #[test]
    fn cascading_four_level_menu_parallel_close_and_non_folding_work() {
        let mut m = LumaMenu::default();
        let vp = RectF::new(0.0, 0.0, 620.0, 600.0);
        let l4 = vec![LumaMenuItem::action("leaf4", "四级终端动作", "")];
        let l3 = vec![LumaMenuItem::submenu("三级子菜单", l4)];
        let l2_a = vec![LumaMenuItem::submenu("二级子菜单 A", l3)];
        let l2_b = vec![LumaMenuItem::action("leaf_b", "二级子菜单 B 动作", "")];
        let root = vec![
            LumaMenuItem::submenu("打开方式", l2_a),
            LumaMenuItem::submenu("发送到", l2_b),
            LumaMenuItem::action("open", "打开", "Enter"),
        ];
        m.show(120.0, 80.0, vp, "文件管理器", root);
        for _ in 0..20 {
            m.tick(1.0 / 60.0);
        }
        assert_eq!(m.panels.len(), 1);

        // Hover Level 1 "打开方式" → spawns Level 2
        let p0 = m.panels[0].rect();
        assert!(m.update_hover(p0.x + 40.0, p0.y + 38.0));
        for _ in 0..20 {
            m.tick(1.0 / 60.0);
        }
        assert_eq!(m.panels.len(), 2);

        assert_eq!(m.handle_click(p0.x + 40.0, p0.y + 38.0), MenuClickResult::KeepOpen);
        assert!(m.open);
        // 穿过行间空隙时仍沿用打开子菜单时的锚点。
        assert!(m.update_hover(p0.x + 145.0, p0.y + 59.0));
        assert!(m.update_hover(p0.x + 148.0, p0.y + 62.0));
        assert!(m.aim.pending());
        assert_eq!(m.panels[0].opened_child_idx, Some(0));
        assert!(m.update_hover(p0.x + 195.0, p0.y + 69.0));
        assert!(m.aim.pending());
        assert_eq!(m.panels[0].opened_child_idx, Some(0));

        // Hover Level 2 → spawns Level 3; viewport is only 620px wide, so Level 3 MUST NOT fold
        // backwards on top of Level 1 (x = 120)! It must dock cleanly to viewport right edge.
        let p1 = m.panels[1].rect();
        assert!(m.update_hover(p1.x + 40.0, p1.y + 38.0));
        assert_eq!(m.panels.len(), 3);
        let p2 = m.panels[2].rect();
        assert!(p2.x > p0.right() - 10.0, "Level 3 should dock right instead of folding over Level 1: p0={:?} p2={:?}", p0, p2);

        // Slide quickly to sibling parent "发送到" → old Level 2 & 3 retire into closing_panels IN PARALLEL!
        assert!(m.update_hover(p0.x + 40.0, p0.y + 69.0));
        assert_eq!(m.panels.len(), 2);
        assert!(!m.closing_panels.is_empty(), "Displaced submenus must animate out in parallel");

        // Tick until closing_panels finish fading out
        for _ in 0..60 {
            m.tick(1.0 / 60.0);
        }
        assert!(m.closing_panels.is_empty());

        // Clicking leaf item "打开" returns Action("open") and closes menu
        assert_eq!(m.handle_click(p0.x + 40.0, p0.y + 100.0), MenuClickResult::Action("open".to_string()));
        assert!(!m.open);
    }
}

#[test]
fn toolbar_menu_uses_right_edge_and_all_remaining_height() {
    for (h,scroll) in [(840.,false),(440.,true)] {
        let mut m=EmbeddedMenu::default();
        let items=(0..16).map(|_|LumaMenuItem::action("a","a","")).collect();
        let _=m.bind_toolbar_right(RectF::new(0.,32.,900.,h-32.),(890.,114.),264.,None,
            items,None,(0.,0.),None,0.42,false);
        let p=m.panel.as_ref().unwrap();
        assert_eq!(p.is_scrollable(),scroll);
        assert!(p.rect().bottom()<=h-8.);
        let frame=p.animated_rect(0.,0.);
        assert!((frame.right()-890.).abs()<0.01 && frame.y==114.);
    }
}
