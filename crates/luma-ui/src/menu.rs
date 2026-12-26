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
            panel_bg: p.card_bg.mul_alpha(0.985),
            border: p.card_border_hover,
            hover_bg: p.card_hover.lerp(p.accent, p.accent_soft.a * 0.55),
            active_bg: p.accent_soft,
            divider: p.divider,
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
    pub title: Cow<'static, str>,
    pub items: Vec<LumaMenuItem>,
    pub hovered_idx: Option<usize>,
    pub pressed_idx: Option<usize>,
    pub opened_child_idx: Option<usize>,
    pub hover_pill: SlideIndicator,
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

    fn hit_item(&self, mx: f32, my: f32) -> Option<(usize, f32)> {
        let lv = self.list_viewport();
        if !lv.contains(mx, my) {
            return None;
        }
        let sy = self.scroll.offset();
        let mut cy = 4.0f32;
        for (i, item) in self.items.iter().enumerate() {
            let ih = match item.kind {
                MenuItemKind::Separator => 9.0,
                MenuItemKind::Header => 24.0,
                MenuItemKind::Normal | MenuItemKind::Danger => 31.0,
            };
            if item.is_interactive() {
                let screen_y = lv.y + cy - sy;
                let r = RectF::new(self.x + 6.0, screen_y, self.width - 12.0, 28.0);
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
            title,
            items,
            hovered_idx: None,
            pressed_idx: None,
            opened_child_idx: None,
            hover_pill: SlideIndicator::new(4.0, 28.0),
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
        self.panel.as_mut().is_some_and(|p| p.hover_pill.tick(dt) | p.scroll.tick(dt))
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
            if reduced || same.and_then(|old| old.hovered_idx).is_none() { p.hover_pill.snap(y, 28.0); }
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

impl LumaMenu {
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
        let mut active = false;
        if let Some((x,y)) = self.aim.due(std::time::Instant::now()) {
            active |= self.update_hover(x,y);
        }
        active |= self.aim.pending();
        for p in &mut self.panels {
            if p.open_spring.step(dt) {
                active = true;
            }
            if p.hover_pill.tick(dt) {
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
            if p.hover_pill.tick(dt) {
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
            !p.open_spring.is_settled() || p.hover_pill.is_animating() || p.scroll.is_animating()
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
                    if p.hovered_idx.is_none() {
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

#[cfg(windows)]
pub mod d2d {
    use super::{LumaMenu, LumaMenuVisualTokens, MenuItemKind, MenuPanel};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    impl LumaCanvas {
        pub fn draw_embedded_menu(&self, menu: &super::EmbeddedMenu, palette: &LumaPalette, interactive: bool) {
            if let Some(panel) = &menu.panel {
                let tokens = LumaMenuVisualTokens::from_palette(palette);
                self.draw_single_menu_panel(panel, tokens.corner_radius, palette, &tokens, interactive, true, 0.0, 0.0);
            }
        }

        fn draw_single_menu_panel(
            &self,
            panel: &MenuPanel,
            corner_radius: f32,
            palette: &LumaPalette,
            tokens: &LumaMenuVisualTokens,
            interactive: bool,
            embedded: bool,
            cascade_dx: f32,
            cascade_dy: f32,
        ) -> Option<RectF> {
            let t = panel.open_spring.value.clamp(0.0, 1.0);
            if t <= 0.02 {
                return None;
            }
            // Exact cursor-pivot 2D bloom + inherited parent cascade motion!
            let mr = panel.animated_rect(cascade_dx, cascade_dy);

            // Soft drop shadow
            self.fill_rounded(
                RectF::new(mr.x - 2.0, mr.y + 4.0, mr.w + 4.0, mr.h + 4.0),
                corner_radius + 2.0,
                Rgba::new(0.0, 0.0, 0.0, 0.36 * t),
            );

            self.push_clip(mr);
            self.fill_rounded(mr, corner_radius, tokens.panel_bg.mul_alpha(t));
            self.stroke_rounded(mr, corner_radius, 1.05, tokens.border.mul_alpha(t));
            let pad = (corner_radius + 2.0).min(mr.w * 0.4);
            self.fill_rect(
                RectF::new(mr.x + pad, mr.y + 0.8, (mr.w - pad * 2.0).max(0.0), 1.0),
                tokens.specular_top.mul_alpha(t),
            );
            if interactive {
                self.draw_proximity_reveal(mr, corner_radius, palette, t, false);
            }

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

            if interactive && let Some(active_i) = panel.hovered_idx.or(panel.opened_child_idx) {
                let pill_y = if panel.hovered_idx.is_some() {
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
                let pcol = if is_danger {
                    tokens.danger_soft
                } else if pressed || panel.opened_child_idx == Some(active_i) {
                    tokens.active_bg
                } else {
                    tokens.hover_bg
                };
                let pill_r = pill_r.translate(0.0, if pressed { 1.0 } else { 0.0 });
                self.fill_rounded(pill_r, (corner_radius - 3.0).max(4.0), pcol.mul_alpha(t));
                self.stroke_rounded(pill_r, (corner_radius - 3.0).max(4.0), 1.0,
                    if is_danger { tokens.danger.mul_alpha(0.35 * t) }
                    else { tokens.border.mul_alpha(if pressed { t } else { t * 0.55 }) });
                if embedded {
                    self.draw_file_reveal(pill_r, (corner_radius - 3.0).max(4.0), palette, 1., t);
                } else {
                    self.draw_proximity_reveal(pill_r, (corner_radius - 3.0).max(4.0), palette, t, false);
                }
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
                        let rr = rr.translate(0.0, if interactive && panel.pressed_idx == Some(i) { 1.0 } else { 0.0 });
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

                            if !item.shortcut.is_empty() && hint>0. {
                                self.draw_text(
                                    &item.shortcut,
                                    RectF::new(rr.right() - shortcut_width - 6., rr.y + 5., shortcut_width, 18.),
                                    TextStyle::Caption,
                                    tokens.text_muted.mul_alpha(t * hint * if item.disabled { 0.45 } else { 0.85 }),
                                );
                            } else if item.has_submenu() {
                                let cx = rr.right() - 12.0;
                                let cy_m = rr.y + 14.0;
                                let fg = if is_hov && !item.disabled { tokens.accent } else { fg };
                                self.draw_line(cx - 2.5, cy_m - 3.5, cx + 1.5, cy_m, 1.5, fg.mul_alpha(t * 0.85));
                                self.draw_line(cx + 1.5, cy_m, cx - 2.5, cy_m + 3.5, 1.5, fg.mul_alpha(t * 0.85));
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
    fn menu_highlights_follow_the_current_palette_in_both_modes() {
        for p in [LumaPalette::dark(), LumaPalette::light()] {
            let violet = p.with_accent(Rgba::from_u8(151, 84, 195, 255));
            let green = p.with_accent(Rgba::from_u8(15, 146, 85, 255));
            let first = LumaMenuVisualTokens::from_palette(&violet);
            let next = LumaMenuVisualTokens::from_palette(&green);
            assert_ne!(first.hover_bg, next.hover_bg);
            assert_eq!(next.active_bg, green.accent_soft);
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
