use super::{
    LumaMenu, LumaMenuItem as Item, MenuPanel, RectF, Rgba, compute_submenu_origin,
    effective_motion_level,
};
use crate::motion::HoverDeck;
#[cfg(windows)]
use crate::{
    ButtonTone, LumaCanvas, LumaIcon, LumaPalette, TextFieldState, TextStyle, icons::d2d::draw_icon,
};

pub const SWATCHES: [Rgba; 8] = [
    Rgba::from_u8(252, 119, 121, 255),
    Rgba::from_u8(255, 161, 89, 255),
    Rgba::from_u8(249, 208, 91, 255),
    Rgba::from_u8(132, 222, 132, 255),
    Rgba::from_u8(63, 211, 198, 255),
    Rgba::from_u8(92, 169, 255, 255),
    Rgba::from_u8(170, 143, 255, 255),
    Rgba::from_u8(239, 135, 202, 255),
];

#[derive(Debug, Clone, Default)]
pub struct TabColors {
    selected: usize,
    feedback: HoverDeck<usize>,
}

#[derive(Default)]
pub struct TabMenu {
    menu: LumaMenu,
    cursor: usize,
    pressed: Option<usize>,
    pointer: Option<(f32, f32)>,
    focused: bool,
}

fn chip(r: RectF, i: usize) -> RectF {
    let step = (r.w - 16.).max(9.) / 9.;
    let d = (step - 1.).clamp(1., 26.);
    RectF::new(
        r.x + 8. + step * (i as f32 + 0.5) - d * 0.5,
        r.y + 22. - d * 0.5,
        d,
        d,
    )
}

fn command(i: usize) -> Option<usize> {
    match i {
        9..=12 => Some(i - 9),
        13..=14 => Some(i - 8),
        _ => None,
    }
}

fn hit(panel: &MenuPanel, x: f32, y: f32) -> Option<usize> {
    let rect = panel.animated_rect(0., 0.);
    if panel.open_spring.value <= 0.02 || !rect.contains(x, y) {
        return None;
    }
    if y < rect.y + panel.header_height() {
        return (0..9).find(|&i| {
            let b = chip(rect, i);
            b.w >= 12. && b.contains(x, y)
        });
    }
    let right = if panel.is_scrollable() { 14. } else { 6. };
    if x > rect.right() - right {
        return None;
    }
    let (i, _) = panel.hit_item(x - rect.x + panel.x, y - rect.y + panel.y)?;
    Some(if i < 4 { i + 9 } else { i + 8 })
}

impl TabMenu {
    pub fn show(
        &mut self,
        origin: (f32, f32),
        viewport: RectF,
        color: Option<usize>,
        others: bool,
    ) {
        let items = vec![
            Item::action("rename", "重命名标签页", "Ctrl + Shift + R"),
            Item::action("new", "新建同类标签页", ""),
            Item::action("vertical", "左右分屏", "Alt + Shift + +"),
            Item::action("horizontal", "上下分屏", "Alt + Shift + −"),
            Item::separator(),
            Item::action("others", "关闭其他标签页", "").with_disabled(!others),
            Item::danger("close", "关闭此标签页", ""),
        ];
        let (x, y) = origin;
        let width = 264_f32.min((viewport.w - 16.).max(1.));
        let mut panel =
            MenuPanel::new_positioned(0, x, y, width, viewport, "".into(), items, None, 1);
        panel.tab_colors = Some(Box::new(TabColors {
            selected: color.filter(|&i| i < 8).map_or(0, |i| i + 1),
            ..Default::default()
        }));
        let h = panel.display_height();
        (panel.x, panel.y, _) = compute_submenu_origin(0, x, y, width, h, viewport, None, 1);
        panel.anchor_x = x.clamp(panel.x, panel.x + width);
        panel.anchor_y = y.clamp(panel.y, panel.y + h);
        panel
            .scroll
            .set_max_scroll((panel.content_height() - panel.list_viewport().h).max(0.));
        self.menu.close();
        self.menu.viewport = viewport;
        self.menu.open = true;
        self.menu.panels.push(panel);
        self.pressed = None;
        self.focus(Some(9), true);
    }
    pub fn close(&mut self) {
        self.pressed = None;
        self.pointer = None;
        self.menu.close();
    }
    pub fn is_animating(&self) -> bool {
        self.menu.is_animating()
            || self.menu.panels.iter().any(|panel| {
                panel
                    .tab_colors
                    .as_ref()
                    .is_some_and(|c| c.feedback.is_animating())
            })
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        let was_animating = self.is_animating();
        let mut dirty = self.menu.tick(dt) || was_animating;
        if dirty && let Some((x, y)) = self.pointer {
            self.hover(x, y);
        }
        for panel in &mut self.menu.panels {
            if let Some(colors) = &mut panel.tab_colors {
                dirty |= colors.feedback.tick(dt);
            }
        }
        dirty
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.menu.contains_point(x, y)
    }
    fn focus(&mut self, target: Option<usize>, keyboard: bool) {
        let Some(panel) = self.menu.panels.first_mut() else {
            return;
        };
        if keyboard {
            self.pointer = None;
        }
        self.focused = target.is_some();
        if let Some(i) = target {
            self.cursor = i;
        }
        let row = target.and_then(command);
        if let Some(index) = row {
            let top = panel.item_y_rel(index);
            if panel.hovered_idx.is_none() || effective_motion_level() == 0 {
                panel.hover_pill.snap(top, 28.);
            } else if panel.hovered_idx != row {
                panel.hover_pill.set_target(top, 28.);
            }
            if keyboard {
                let y = panel.scroll.target();
                let next = y.min(top).max(top + 28. - panel.list_viewport().h);
                panel.scroll.scroll_by(next - y);
            }
        }
        panel.hovered_idx = row;
        let down = self.pressed.filter(|i| Some(*i) == target);
        panel.pressed_idx = down.and_then(command);
        if let Some(colors) = &mut panel.tab_colors {
            colors.feedback.set_hovered(target.filter(|&i| i < 9));
            colors.feedback.set_pressed(down.filter(|&i| i < 9));
        }
    }
    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let panel = self.menu.panels.first()?;
        hit(panel, x, y)
    }
    pub fn hover(&mut self, x: f32, y: f32) {
        self.pointer = Some((x, y));
        self.focus(self.hit(x, y), false);
    }
    pub fn press(&mut self, x: f32, y: f32) {
        self.pointer = Some((x, y));
        self.pressed = self.hit(x, y);
        self.focus(self.pressed, false);
    }
    pub fn release(&mut self, x: f32, y: f32) -> Option<usize> {
        self.pointer = Some((x, y));
        let hit = self.hit(x, y);
        let pressed = self.pressed.take();
        self.focus(hit, false);
        pressed.filter(|i| Some(*i) == hit)
    }
    pub fn wheel(&mut self, x: f32, y: f32, delta: f32) {
        self.pressed = None;
        self.focus(None, false);
        self.pointer = Some((x, y));
        self.menu.handle_wheel(x, y, delta);
        self.hover(x, y);
    }
    pub fn key(&mut self, vk: u32) -> Option<usize> {
        let panel = self.menu.panels.first()?;
        let i = self.cursor;
        let disabled = panel.items[5].disabled;
        let next = match vk {
            0x25 => {
                if i > 8 {
                    8
                } else {
                    (i + 8) % 9
                }
            }
            0x27 => {
                if i > 8 {
                    0
                } else {
                    (i + 1) % 9
                }
            }
            0x26 => match i {
                0..=8 => 14,
                9 => 0,
                14 if disabled => 12,
                _ => i - 1,
            },
            0x28 => match i {
                0..=8 | 14 => 9,
                12 if disabled => 14,
                _ => i + 1,
            },
            0x24 => 9,
            0x23 => 14,
            13 | 32 => return self.focused.then_some(i),
            _ => return None,
        };
        self.pressed = None;
        self.focus(Some(next), true);
        None
    }
    #[cfg(windows)]
    pub fn draw(&self, c: &LumaCanvas, p: &LumaPalette) {
        c.draw_luma_menu(
            &self.menu,
            super::LumaMenuVisualTokens::from_palette(p).corner_radius,
            p,
        );
    }
}

#[cfg(windows)]
impl TabColors {
    pub(super) fn draw(
        &self,
        c: &LumaCanvas,
        r: RectF,
        p: &LumaPalette,
        t: f32,
        interactive: bool,
    ) {
        for i in 0..9 {
            let a = chip(r, i);
            if a.w < 12. {
                continue;
            }
            let hover = if interactive {
                self.feedback.hover_amount(i)
            } else {
                0.
            };
            let press = if interactive {
                self.feedback.press_amount(i)
            } else {
                0.
            };
            let pad = 4.5 - hover;
            let t=t*(1.-0.18*press);
            let b = a.inset(pad, pad);
            if i == 0 {
                c.stroke_rounded(b, 9., 1.3, p.text_secondary.mul_alpha(t));
                c.draw_line(
                    b.x + 2.7,
                    b.bottom() - 2.7,
                    b.right() - 2.7,
                    b.y + 2.7,
                    1.3,
                    p.text_secondary.mul_alpha(t),
                );
            } else {
                c.fill_rounded(b, 9., SWATCHES[i - 1].mul_alpha(t));
            }
            let ink = if self.selected == i {
                p.text_primary
            } else {
                p.text_secondary.mul_alpha(hover)
            };
            c.stroke_rounded(a.inset(1.5, 1.5), 12., 1.5, ink.mul_alpha(t));
        }
    }
}

#[cfg(windows)]
pub(super) fn draw_command(c: &LumaCanvas, index: usize, r: RectF, ink: Rgba) {
    let i = if index < 4 { index } else { index - 1 };
    let (cx, cy) = (r.x + 16., r.y + 14.);
    match i {
        0 | 1 => draw_icon(
            &c.target,
            &c.brush,
            if i == 0 {
                LumaIcon::Rename
            } else {
                LumaIcon::Plus
            },
            cx,
            cy,
            16.,
            ink,
        ),
        2 | 3 => {
            c.stroke_rounded(RectF::new(cx - 7., cy - 6., 14., 12.), 2., 1.3, ink);
            if i == 2 {
                c.draw_line(cx, cy - 6., cx, cy + 6., 1.3, ink)
            } else {
                c.draw_line(cx - 7., cy, cx + 7., cy, 1.3, ink)
            }
        }
        4 => {
            c.stroke_rounded(RectF::new(cx - 7., cy - 5., 6., 10.), 1.5, 1.2, ink);
            c.draw_close_icon(cx + 5., cy, 2.3, ink)
        }
        _ => c.draw_close_icon(cx, cy, 5., ink),
    }
}

#[cfg(windows)]
pub fn draw_tab_mark(c: &LumaCanvas, p: &LumaPalette, r: RectF, index: usize) {
    let Some(&color) = SWATCHES.get(index) else {
        return;
    };
    let mark = RectF::new(r.x + 9., r.y + (r.h - 14.) / 2., 14., 14.);
    c.fill_rounded(mark, 3.5, p.card_bg);
    c.fill_rounded(mark, 3.5, color.with_alpha(0.32));
    c.fill_rounded(mark.inset(3., 3.), 2., color);
    c.fill_rounded(
        RectF::new(r.x + 9., r.y + 0.8, (r.w - 18.).max(1.), 3.),
        1.5,
        color,
    );
}

#[cfg(windows)]
pub mod rename {
    use super::*;
    pub fn modal(w: f32, h: f32) -> RectF {
        RectF::new((w - 440.) * 0.5, (h - 200.) * 0.5, 440., 200.)
    }
    pub fn field(r: RectF) -> RectF {
        RectF::new(r.x + 22., r.y + 64., r.w - 44., 40.)
    }
    pub fn button(r: RectF, i: usize) -> RectF {
        RectF::new(
            r.x + [22., 232., 330.][i],
            r.y + 144.,
            if i == 0 { 98. } else { 88. },
            34.,
        )
    }

    // 长标题只平移编辑视口，选区和光标始终按完整字符串计数。
    pub fn visible_edit(c: &LumaCanvas, edit: &TextFieldState, w: f32) -> (TextFieldState, usize) {
        let mut visible = edit.clone();
        let caret = c.measure_text_x(&edit.text, edit.caret);
        let first = if caret > w - 26. {
            let mut lo = 0;
            let mut hi = edit.caret;
            while lo < hi {
                let mid = (lo + hi) / 2;
                if c.measure_text_x(&edit.text, mid) < caret - (w - 30.) {
                    lo = mid + 1
                } else {
                    hi = mid
                }
            }
            lo
        } else {
            0
        };
        visible.text = edit.text.chars().skip(first).collect();
        visible.caret -= first;
        visible.anchor = visible.anchor.saturating_sub(first);
        (visible, first)
    }

    pub fn draw(
        c: &LumaCanvas,
        p: &LumaPalette,
        size: (f32, f32),
        edit: &TextFieldState,
        ctx_menu: &LumaMenu,
        hovered: Option<(f32, f32)>,
        limit: usize,
    ) {
        let (w, h) = size;
        let r = modal(w, h);
        c.fill_rect(RectF::new(0., 0., w, h), Rgba::new(0., 0., 0., 0.47));
        c.fill_rounded(r, 12., p.card_bg);
        c.stroke_rounded(r, 12., 1., p.card_border_hover);
        c.draw_text(
            "重命名标签页",
            RectF::new(r.x + 22., r.y + 20., 240., 32.),
            TextStyle::Heading,
            p.text_primary,
        );
        let input = field(r);
        let (view, _) = visible_edit(c, edit, input.w);
        c.draw_text_field_state(input, 7., &view, "标签名称", false, p, 1.);
        c.draw_text(
            "留空可恢复默认名称",
            RectF::new(input.x, r.y + 111., 225., 23.),
            TextStyle::Caption,
            p.text_secondary,
        );
        c.draw_text(
            &format!("{} / {limit}", edit.char_len()),
            RectF::new(input.right() - 52., r.y + 111., 60., 22.),
            TextStyle::Caption,
            p.text_secondary,
        );
        for (i, (label, tone)) in [
            ("恢复默认", ButtonTone::Ghost),
            ("取消", ButtonTone::Secondary),
            ("保存", ButtonTone::Primary),
        ]
        .iter()
        .enumerate()
        {
            let b = button(r, i);
            let hover = if !ctx_menu.open && hovered.is_some_and(|(x, y)| b.contains(x, y)) {
                1.
            } else {
                0.
            };
            c.draw_button(b, label, *tone, p, hover, 0., 1.);
        }
        if ctx_menu.is_visible() {
            c.draw_luma_menu(ctx_menu, 10., p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(m: &mut TabMenu) {
        for _ in 0..160 {
            m.tick(1. / 60.);
        }
        assert!(!m.is_animating());
    }

    #[test]
    fn menu_clamps_to_window_and_keeps_hit_regions_separate() {
        for (w, h) in [(630., 320.), (1100., 700.), (1920., 1080.)] {
            for origin in [(-4., 0.), (213., 24.), (w, h)] {
                let mut m = TabMenu::default();
                m.show(origin, RectF::new(0., 46., w, h - 46.), Some(1), true);
                settle(&mut m);
                let panel = &m.menu.panels[0];
                let r = panel.rect();
                assert!(r.x >= 0. && r.y >= 46. && r.right() <= w && r.bottom() <= h);
                assert!(!panel.is_scrollable());
                for i in 0..15 {
                    let (x, y) = if let Some(index) = command(i) {
                        (
                            r.x + 40.,
                            panel.list_viewport().y + panel.item_y_rel(index) + 14.,
                        )
                    } else {
                        let b = chip(r, i);
                        (b.x + b.w * 0.5, b.y + b.h * 0.5)
                    };
                    assert_eq!(m.hit(x, y), Some(i));
                }
                assert_eq!(m.hit(r.right() + 1., r.y + 72.), None);
            }
        }
    }

    #[test]
    fn retiring_menu_stops_input_and_reopening_keeps_new_target() {
        let mut m = TabMenu::default();
        let vp = RectF::new(0., 46., 900., 540.);
        m.show((20., 28.), vp, Some(0), true);
        settle(&mut m);
        let r = m.menu.panels[0].rect();
        let (x, y) = (r.x + 46., r.y + 62.);
        m.press(x, y);
        m.close();
        assert!(!m.contains(x, y));
        assert_eq!(m.release(x, y), None);
        assert_eq!(m.key(13), None);
        if effective_motion_level() != 0 {
            assert!(m.is_animating());
            assert!(m.tick(1. / 60.));
        }
        m.show((780., 20.), vp, Some(7), false);
        settle(&mut m);
        assert!(m.menu.closing_panels.is_empty());
        assert_eq!(m.menu.panels.len(), 1);
        assert_eq!(m.menu.panels[0].tab_colors.as_ref().unwrap().selected, 8);
        assert_eq!(m.hit(x, y), None);
        m.close();
        settle(&mut m);
        assert!(!m.menu.is_visible());
    }

    #[test]
    fn release_requires_same_item_and_keyboard_skips_disabled_command() {
        let mut m = TabMenu::default();
        m.show((300., 30.), RectF::new(0., 46., 640., 420.), None, false);
        settle(&mut m);
        let r = m.menu.panels[0].rect();
        let (x, y) = (r.x + 46., r.y + 62.);
        m.press(x, y);
        assert_eq!(m.release(x, y + 31.), None);
        m.press(x, y);
        assert_eq!(m.release(x, y), Some(9));
        assert_eq!(m.release(x, y), None);
        m.key(0x23);
        m.key(0x26);
        assert_eq!(m.key(13), Some(12));
        m.key(0x28);
        assert_eq!(m.key(13), Some(14));
        m.hover(-1., -1.);
        assert_eq!(m.key(13), None);
        m.key(0x27);
        assert_eq!(m.key(13), Some(0));
        m.key(0x25);
        assert_eq!(m.key(32), Some(8));
    }

    #[test]
    fn animated_hit_tracks_right_edge_and_short_menu_scroll() {
        let mut m = TabMenu::default();
        m.show((622., 60.), RectF::new(0., 46., 630., 204.), None, true);
        m.menu.panels[0].open_spring.snap(0.55);
        let r = m.menu.panels[0].animated_rect(0., 0.);
        let b = chip(r, 1);
        assert_eq!(m.hit(b.x + b.w * 0.5, b.y + b.h * 0.5), Some(1));
        assert_eq!(m.hit(r.x - 5., r.y + 22.), None);
        m.menu.panels[0].open_spring.snap(1.);
        m.key(0x23);
        settle(&mut m);
        let panel = &m.menu.panels[0];
        assert!(panel.scroll.offset() > 0.);
        let y = panel.list_viewport().y + panel.item_y_rel(6) - panel.scroll.offset() + 14.;
        assert_eq!(m.hit(panel.x + 36., y), Some(14));
    }
}
