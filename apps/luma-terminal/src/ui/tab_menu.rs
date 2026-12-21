use super::*;
use crate::terminal::{MAX_TITLE, title_char};
use luma_ui::{
    LumaMenu, MenuClickResult, TextFieldState,
    menu::tab_menu::{
        SWATCHES, TabMenu, draw_tab_mark,
        rename::{self, button, field, modal, visible_edit},
    },
};

#[derive(Default)]
pub(super) struct State {
    caption: String,
    styles: HashMap<u64, Style>,
    overlay: Overlay,
    context: TabMenu,
}
#[derive(Default, Clone)]
struct Style {
    title: Option<String>,
    color: Option<usize>,
}
#[derive(Default)]
enum Overlay {
    #[default]
    None,
    Menu {
        id: u64,
    },
    Rename {
        id: u64,
        edit: TextFieldState,
        surrogate: Option<u16>,
        ctx_menu: LumaMenu,
    },
}
impl State {
    pub(super) fn style_ref(&self, id: u64) -> (Option<&str>, Option<usize>) {
        self.styles
            .get(&id)
            .map_or((None, None), |s| (s.title.as_deref(), s.color))
    }
    pub(super) fn get_style(&self, id: u64) -> (Option<String>, Option<usize>) {
        let (title, color) = self.style_ref(id);
        (title.map(str::to_owned), color)
    }
    pub(super) fn set_style(&mut self, id: u64, title: Option<String>, color: Option<usize>) {
        let title = title
            .map(|s| clean(&s))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let color = color.filter(|&n| n < SWATCHES.len());
        if title.is_some() || color.is_some() {
            self.styles.insert(id, Style { title, color });
        } else {
            self.styles.remove(&id);
        }
    }
    pub(super) fn transfer(&mut self, primary: u64, keep: u64) {
        if primary != keep
            && let Some(style) = self.styles.remove(&primary)
        {
            self.styles.insert(keep, style);
        }
    }
    pub(super) fn is_animating(&self) -> bool {
        self.context.is_animating()
            || matches!(&self.overlay, Overlay::Rename{ctx_menu,..} if ctx_menu.is_animating())
    }
    pub(super) fn tick(&mut self, dt: f32) -> bool {
        let mut dirty = self.context.tick(dt);
        if let Overlay::Rename { edit, ctx_menu, .. } = &mut self.overlay {
            dirty |= edit.tick(dt) | ctx_menu.tick(dt);
        }
        dirty
    }
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| title_char(c))
        .take(MAX_TITLE)
        .collect()
}

fn input_char(edit: &mut TextFieldState, surrogate: &mut Option<u16>, ch: u16) {
    if (0xd800..=0xdbff).contains(&ch) {
        *surrogate = Some(ch);
        return;
    }
    let hi = surrogate.take();
    let code = if let (Some(h), 0xdc00..=0xdfff) = (hi, ch) {
        (u32::from(h - 0xd800) << 10) + u32::from(ch - 0xdc00) + 0x10000
    } else {
        u32::from(ch)
    };
    if let Some(c) = char::from_u32(code)
        && title_char(c)
    {
        edit.insert_char(c)
    }
}

fn target_index(tabs: &LumaTabBar, id: u64) -> Option<usize> {
    tabs.tabs.iter().position(|t| t.id == id)
}
fn update_label(label: &mut String, manual: Option<&str>, automatic: &str, split: bool) -> bool {
    let (prefix, name) = if let Some(name) = manual {
        ("", name)
    } else {
        let (prefix, title) = ["Administrator:", "管理员:", "管理员："]
            .iter()
            .find_map(|p| automatic.strip_prefix(p))
            .map_or(("", automatic), |text| ("管理 · ", text.trim_start()));
        let basename = title.rsplit(['/', '\\']).next().unwrap_or(title);
        let name = if basename.eq_ignore_ascii_case("cmd.exe") {
            "命令提示符"
        } else if basename.eq_ignore_ascii_case("pwsh.exe")
            || basename.eq_ignore_ascii_case("powershell.exe")
        {
            "PowerShell"
        } else {
            title
        };
        (prefix, name)
    };
    let suffix = if split && manual.is_none() {
        " × 2"
    } else {
        ""
    };
    if label
        .strip_prefix(prefix)
        .and_then(|s| s.strip_prefix(name))
        == Some(suffix)
    {
        return false;
    }
    label.clear();
    label.push_str(prefix);
    label.push_str(name);
    label.push_str(suffix);
    true
}

impl App {
    pub(super) fn sync_labels(&mut self) -> bool {
        if let Overlay::Menu { id } = self.tab_menu.overlay
            && target_index(&self.tabs, id).is_none()
        {
            self.dismiss_tabs();
        }
        self.tab_menu
            .styles
            .retain(|id, _| self.terms.contains_key(id));
        let mut changed = false;
        for tab in &mut self.tabs.tabs {
            let split = self.splits.get(&tab.id);
            let id = split.map_or(tab.id, |s| s.focused(tab.id));
            if let Some(term) = self.terms.get(&id) {
                let manual = self.tab_menu.style_ref(tab.id).0;
                changed |= update_label(
                    &mut tab.title,
                    manual,
                    term.display_title(),
                    split.is_some(),
                );
            }
        }
        // 仅在活动标题变化时通知任务栏与窗口切换器。
        if let Some(tab) = self.tabs.tabs.get(self.tabs.active_idx)
            && self.tab_menu.caption != tab.title
        {
            let wide: Vec<u16> = tab
                .title
                .encode_utf16()
                .chain(" — Luma 终端\0".encode_utf16())
                .collect();
            if unsafe { SetWindowTextW(self.hwnd, windows::core::PCWSTR(wide.as_ptr())) }.is_ok() {
                self.tab_menu.caption.clone_from(&tab.title);
            }
        }
        changed
    }
    pub(super) fn open_tab_menu(&mut self, index: usize, x: f32, y: f32) {
        if matches!(self.tab_menu.overlay, Overlay::Rename { .. }) {
            return;
        }
        let Some(tab) = self.tabs.tabs.get(index) else {
            return;
        };
        let id = tab.id;
        let style = self.tab_menu.styles.get(&id);
        // 仅记录标签选择和显示状态，省略实际标题。
        tracing::debug!(
            tab_id = id,
            tab_color = style.and_then(|s| s.color).map_or(0, |c| c + 1),
            tab_chars = tab.title.chars().count(),
            tab_han = tab
                .title
                .chars()
                .filter(|c| matches!(c, '一'..='鿿'))
                .count(),
            tab_custom = style.and_then(|s| s.title.as_ref()) == Some(&tab.title),
            "打开标签菜单"
        );
        self.cancel_gesture();
        self.menu = false;
        self.pending = None;
        self.surrogate = None;
        let color = self.tab_menu.style_ref(id).1;
        self.tab_menu.context.show(
            (x, y),
            RectF::new(0., HEAD, self.w, (self.h - HEAD).max(1.)),
            color,
            self.tabs.tabs.len() > 1,
        );
        self.tab_menu.overlay = Overlay::Menu { id };
        if !self.fast_timer
            && self.tab_menu.is_animating()
            && unsafe { SetTimer(Some(self.hwnd), 1, 10, None) } != 0
        {
            self.fast_timer = true;
        }
    }
    pub(super) fn rename_tab(&mut self, index: usize) {
        self.cancel_gesture();
        let Some(tab) = self.tabs.tabs.get(index) else {
            return;
        };
        let mut edit = TextFieldState::new(MAX_TITLE);
        edit.insert_str(&tab.title);
        edit.set_focused(true);
        edit.select_all();
        self.pending = None;
        self.menu = false;
        self.surrogate = None;
        self.tab_menu.context.close();
        self.tab_menu.overlay = Overlay::Rename {
            id: tab.id,
            edit,
            surrogate: None,
            ctx_menu: LumaMenu::default(),
        };
    }
    pub(super) fn rename_point(&self) -> Option<(f32, f32)> {
        let Overlay::Rename { edit, .. } = &self.tab_menu.overlay else {
            return None;
        };
        let r = field(modal(self.w, self.h));
        let c = &self.surface.as_ref()?.canvas;
        let (view, _) = visible_edit(c, edit, r.w);
        Some((
            r.x + 12. + c.measure_text_x(&view.text, view.caret),
            r.y + 10.,
        ))
    }
    pub(super) fn tab_overlay(&self) -> bool {
        !matches!(self.tab_menu.overlay, Overlay::None)
    }
    pub(super) fn dismiss_tabs(&mut self) {
        if matches!(self.tab_menu.overlay, Overlay::Menu { .. }) {
            tracing::debug!("关闭标签菜单");
        }
        self.tab_menu.context.close();
        self.tab_menu.overlay = Overlay::None;
    }
    pub(super) fn cancel_tab_menu(&mut self) {
        match &mut self.tab_menu.overlay {
            Overlay::Menu { .. } => self.dismiss_tabs(),
            Overlay::Rename { ctx_menu, .. } => ctx_menu.close(),
            Overlay::None => {}
        }
    }
    pub(super) fn tab_release(&mut self, x: f32, y: f32) {
        if let Overlay::Menu { id } = self.tab_menu.overlay
            && let Some(item) = self.tab_menu.context.release(x, y)
        {
            self.choice(id, item);
        }
    }
    pub(super) fn tab_wheel(&mut self, x: f32, y: f32, delta: f32) {
        match &mut self.tab_menu.overlay {
            Overlay::Menu { .. } => self.tab_menu.context.wheel(x, y, delta),
            Overlay::Rename { ctx_menu, .. } => {
                ctx_menu.handle_wheel(x, y, delta);
            }
            Overlay::None => {}
        }
    }
    fn finish_name(&mut self, reset: bool) {
        let Overlay::Rename { id, edit, .. } = std::mem::take(&mut self.tab_menu.overlay) else {
            return;
        };
        if target_index(&self.tabs, id).is_none() {
            return;
        }
        let color = self.tab_menu.style_ref(id).1;
        self.tab_menu
            .set_style(id, (!reset).then_some(edit.text), color);
        self.sync_labels();
    }
    fn choice(&mut self, id: u64, item: usize) {
        self.dismiss_tabs();
        let Some(i) = target_index(&self.tabs, id) else {
            return;
        };
        match item {
            0..=8 => {
                let title = self.tab_menu.get_style(id).0;
                self.tab_menu.set_style(id, title, item.checked_sub(1));
            }
            9 => self.rename_tab(i),
            10 => {
                if let Some(t) = self.terms.get(&id) {
                    self.add(t.shell)
                }
            }
            11 | 12 => {
                if self.tabs.active_idx != i {
                    self.activate(i)
                }
                self.split(if item == 11 {
                    Axis::Columns
                } else {
                    Axis::Rows
                });
            }
            13 if self.tabs.tabs.len() > 1 => self.request_close_others(id),
            14 => self.close(i),
            _ => {}
        }
    }
    pub(super) fn tab_click(&mut self, x: f32, y: f32) {
        match &mut self.tab_menu.overlay {
            Overlay::None => {}
            Overlay::Menu { .. } => {
                if self.tab_menu.context.contains(x, y) {
                    self.tab_menu.context.press(x, y);
                } else {
                    self.dismiss_tabs()
                }
            }
            Overlay::Rename {
                edit,
                surrogate,
                ctx_menu,
                ..
            } => {
                if ctx_menu.open || ctx_menu.is_visible() {
                    match ctx_menu.handle_click(x, y) {
                        MenuClickResult::Action(act) => {
                            match act.as_str() {
                                "rename_tf:cut" => {
                                    if clipboard::copy(self.hwnd, &edit.selected_text()) {
                                        edit.delete_selection();
                                    }
                                }
                                "rename_tf:copy" => {
                                    let _ = clipboard::copy(self.hwnd, &edit.selected_text());
                                }
                                "rename_tf:paste" => {
                                    if let Some(text) = clipboard::read(self.hwnd) {
                                        let s = clean(&text);
                                        if !s.is_empty() {
                                            edit.insert_str(&s);
                                        }
                                    }
                                }
                                "rename_tf:delete" => {
                                    edit.delete_selection();
                                }
                                "rename_tf:select_all" => edit.select_all(),
                                _ => {}
                            }
                            *surrogate = None;
                            return;
                        }
                        MenuClickResult::KeepOpen | MenuClickResult::Outside => return,
                    }
                }
                let r = modal(self.w, self.h);
                let input = field(r);
                if input.contains(x, y)
                    && let Some(surface) = &self.surface
                {
                    let c = &surface.canvas;
                    let (view, first) = visible_edit(c, edit, input.w);
                    edit.caret = c.hit_test_text_char(&view.text, x - input.x - 12.) + first;
                    edit.anchor = edit.caret;
                    edit.blink_phase = 0.;
                } else if button(r, 0).contains(x, y) {
                    self.finish_name(true)
                } else if button(r, 1).contains(x, y) || !r.contains(x, y) {
                    self.dismiss_tabs()
                } else if button(r, 2).contains(x, y) {
                    self.finish_name(false)
                }
            }
        }
    }
    pub(super) fn tab_right_click(&mut self, x: f32, y: f32) {
        let r = modal(self.w, self.h);
        let input = field(r);
        let vp = RectF::new(0., 0., self.w, self.h);
        if let Overlay::Rename { edit, ctx_menu, .. } = &mut self.tab_menu.overlay {
            if input.contains(x, y) {
                let has_clip = clipboard::read(self.hwnd).is_some_and(|s| !clean(&s).is_empty());
                let items = edit.context_menu_items("rename_tf", has_clip);
                ctx_menu.show(x, y, vp, "", items);
            } else if ctx_menu.open {
                ctx_menu.close();
            }
        }
    }
    pub(super) fn tab_hover(&mut self, x: f32, y: f32) {
        self.tab_menu.context.hover(x, y);
        if let Overlay::Rename { ctx_menu, .. } = &mut self.tab_menu.overlay
            && (ctx_menu.open || ctx_menu.is_visible())
        {
            ctx_menu.update_hover(x, y);
        }
    }
    pub(super) fn tab_translate(&self, vk: u32, ctrl: bool) -> bool {
        matches!(self.tab_menu.overlay, Overlay::Rename { .. })
            && !ctrl
            && !matches!(vk, 8 | 9 | 13 | 27 | 0x21..=0x28 | 0x2d | 0x2e)
    }
    pub(super) fn tab_char(&mut self, ch: u16) {
        if let Overlay::Rename {
            edit, surrogate, ..
        } = &mut self.tab_menu.overlay
        {
            input_char(edit, surrogate, ch)
        }
    }
    pub(super) fn tab_key(&mut self, vk: u32, ctrl: bool, shift: bool) {
        if vk == 27 {
            if let Overlay::Rename { ctx_menu, .. } = &mut self.tab_menu.overlay
                && ctx_menu.open
            {
                ctx_menu.close();
                return;
            }
            self.dismiss_tabs();
            return;
        }
        match &mut self.tab_menu.overlay {
            Overlay::None => {}
            Overlay::Menu { id } => {
                let id = *id;
                if let Some(item) = self.tab_menu.context.key(vk) {
                    self.choice(id, item);
                }
            }
            Overlay::Rename {
                edit, surrogate, ..
            } => {
                match vk {
                    13 => {
                        self.finish_name(false);
                        return;
                    }
                    0x41 if ctrl => edit.select_all(),
                    0x56 | 0x2d if (vk == 0x56 && ctrl) || (vk == 0x2d && shift) => {
                        if let Some(text) = clipboard::read(self.hwnd) {
                            let s = clean(&text);
                            if !s.is_empty() {
                                edit.insert_str(&s)
                            }
                        }
                    }
                    0x43 | 0x58 | 0x2d if ctrl => {
                        if clipboard::copy(self.hwnd, &edit.selected_text()) && vk == 0x58 {
                            edit.delete_selection();
                        }
                    }
                    8 => edit.backspace(),
                    0x2e => edit.delete_forward(),
                    0x25 => edit.move_left(shift),
                    0x27 => edit.move_right(shift),
                    0x24 => edit.move_home(shift),
                    0x23 => edit.move_end(shift),
                    _ => return,
                }
                *surrogate = None;
            }
        }
    }
    pub(super) fn draw_tab_menu(&self, c: &LumaCanvas, p: &LumaPalette) {
        if !self.tab_menu.styles.is_empty() {
            let strip = self.strip();
            c.push_clip(RectF::new(
                strip.x,
                strip.y,
                (strip.w - 34.).max(0.),
                strip.h,
            ));
            for hit in &self.hits {
                if let TabBarHitKind::Select(i) = hit.kind
                    && let Some(tab) = self.tabs.tabs.get(i)
                    && let Some(index) = self.tab_menu.styles.get(&tab.id).and_then(|s| s.color)
                {
                    draw_tab_mark(c, p, hit.rect, index);
                }
            }
            c.pop_clip();
        }
        self.tab_menu.context.draw(c, p);
        if let Overlay::Rename { edit, ctx_menu, .. } = &self.tab_menu.overlay {
            rename::draw(
                c,
                p,
                (self.w, self.h),
                edit,
                ctx_menu,
                self.hovered,
                MAX_TITLE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_prefers_readable_application_name() {
        let mut label = String::new();
        assert!(update_label(
            &mut label,
            None,
            r"管理员:C:\Program Files\PowerShell/7/pwsh.exe",
            false
        ));
        assert_eq!(label, "管理 · PowerShell");
        assert!(update_label(
            &mut label,
            None,
            "Administrator:  编程 TUI",
            false
        ));
        assert_eq!(label, "管理 · 编程 TUI");
        assert!(update_label(&mut label, Some("cmd.exe"), "任务", false));
        assert_eq!(label, "cmd.exe");
    }
    #[test]
    fn manual_label_masks_changes_and_reset_uses_latest_focused_title() {
        let mut label = String::new();
        assert!(update_label(&mut label, None, "构建", true));
        assert_eq!(label, "构建 × 2");
        assert!(!update_label(&mut label, None, "构建", true));
        assert!(update_label(&mut label, Some("工作"), "构建", true));
        assert!(!update_label(&mut label, Some("工作"), "编辑", true));
        assert_eq!(label, "工作");
        assert!(update_label(&mut label, None, "编辑", true));
        assert_eq!(label, "编辑 × 2");
        assert!(update_label(&mut label, None, "编辑", false));
        assert_eq!(label, "编辑");
    }

    #[test]
    fn target_follows_id_when_reordered_and_disappears_when_closed() {
        let mut bar = LumaTabBar::default();
        bar.tabs.clear();
        bar.add_tab("一", TabIconKind::Code, false);
        let target = bar.tabs[0].id;
        bar.add_tab("二", TabIconKind::Code, false);
        bar.tabs.swap(0, 1);
        assert_eq!(target_index(&bar, target), Some(1));
        bar.close_tab(1);
        assert_eq!(target_index(&bar, target), None);
    }

    #[test]
    fn appearance_moves_with_remaining_pane_and_restores_after_rebuild() {
        let mut s = State::default();
        s.set_style(2, Some("  工作区 🟢  ".to_owned()), Some(3));
        s.set_style(9, Some("命令".to_owned()), None);
        s.transfer(2, 2);
        s.transfer(2, 6);
        assert_eq!(s.get_style(2), (None, None));
        assert_eq!(s.get_style(9), (Some("命令".to_owned()), None));
        let (name, color) = s.get_style(6);
        assert_eq!(name.as_deref(), Some("工作区 🟢"));
        assert_eq!(color, Some(3));
        let mut restored = State::default();
        restored.set_style(12, name, color);
        assert_eq!(restored.get_style(12), s.get_style(6));
        restored.set_style(12, Some(" \n ".to_owned()), Some(3));
        assert_eq!(restored.get_style(12), (None, Some(3)));
        restored.set_style(12, None, Some(8));
        assert!(restored.styles.is_empty());
    }

    #[test]
    fn select_and_replace_handles_utf16_surrogates_and_invalid_units() {
        let mut t = TextFieldState::new(MAX_TITLE);
        t.insert_str("PowerShell");
        t.select_all();
        let mut high = None;
        for ch in "项目🚀".encode_utf16() {
            input_char(&mut t, &mut high, ch);
        }
        assert_eq!(t.text, "项目🚀");
        t.backspace();
        assert_eq!(t.text, "项目");
        t.move_left(true);
        t.insert_str("名");
        assert_eq!(t.text, "项名");
        input_char(&mut t, &mut high, 0xdc12);
        input_char(&mut t, &mut high, 0xd812);
        input_char(&mut t, &mut high, 0x61);
        input_char(&mut t, &mut high, 0x0d);
        assert_eq!(t.text, "项名a");
        assert_eq!(clean("\u{202e}A\nB\u{0}C\u{2066}"), "ABC");
        assert_eq!(clean(&"中".repeat(1024)).chars().count(), MAX_TITLE);
    }

    #[test]
    fn rename_card_keeps_hit_regions_separate() {
        for (w, h) in [(630., 320.), (1100., 700.), (1920., 1080.)] {
            let card = modal(w, h);
            assert!(card.y > HEAD && card.right() < w && card.bottom() < h);
            assert!(field(card).bottom() < button(card, 0).y);
            assert!(button(card, 1).right() < button(card, 2).x);
        }
    }
}
