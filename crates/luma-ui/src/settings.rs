use crate::scheme_picker::{ColorScheme, SchemePreview};
use crate::scrollbar::{ScrollBar, ScrollMetrics};
#[cfg(windows)]
use crate::{
    ButtonTone, LumaCanvas, LumaPalette, TextStyle, icons::d2d::draw_icon,
    scheme_picker::draw_scheme_card,
};
use crate::{
    HoverDeck, LumaIcon, PageTransition, RectF, SlideIndicator, SpringScroll, ToggleSpring,
};

const SECTIONS: [(&str, LumaIcon); 4] = [
    ("配色方案", LumaIcon::ViewGrid),
    ("文字与光标", LumaIcon::Rename),
    ("启动与交互", LumaIcon::ControlCenter),
    ("快捷键", LumaIcon::File),
];
const HISTORY: &[usize] = &[0, 128, 500, 1000, 2000, 4000, 6000];
const GAP: f32 = 10.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Action {
    Nav(usize),
    Scheme(usize),
    Font(bool),
    Family(bool),
    Families,
    PickFamily(usize),
    Blink,
    Bright,
    Shell(bool),
    History(bool),
    Paste,
    Reset,
    Cancel,
    Save,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalOptions {
    pub scheme: usize,
    pub font: u16,
    pub font_family: String,
    pub bright_bold: bool,
    pub blink: bool,
    pub default_cmd: bool,
    pub history: usize,
    pub confirm_paste: bool,
}
impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            scheme: 0,
            font: 16,
            font_family: String::new(),
            bright_bold: true,
            blink: true,
            default_cmd: false,
            history: 0,
            confirm_paste: true,
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    Save(TerminalOptions),
    Cancel,
}

pub struct TerminalSettings {
    draft: TerminalOptions,
    original: TerminalOptions,
    section: usize,
    focus: usize,
    keyboard: bool,
    error: Option<String>,
    bounds: RectF,
    schemes: Vec<ColorScheme>,
    shortcuts: &'static [(&'static str, &'static str)],
    samples: [&'static str; 3],
    preview: SchemePreview,
    families: Vec<String>,
    auto_family: String,
    listing: bool,
    nav: SlideIndicator,
    segment: SlideIndicator,
    toggles: [ToggleSpring; 3],
    transition: PageTransition,
    exit: Option<shell_core::anim::PopupOriginAnim>,
    hot: HoverDeck<Action>,
    held: Option<Action>,
    pointer: Option<(f32, f32)>,
    scroll: SpringScroll,
    bar: ScrollBar,
    bar_active: bool,
    cursor_sample: f32,
}

struct Layout {
    sidebar: RectF,
    head: RectF,
    preview: RectF,
    view: RectF,
    reset: RectF,
    cancel: RectF,
    save: RectF,
    cols: usize,
    pitch: f32,
    max_scroll: f32,
}
impl Layout {
    fn new(page: &TerminalSettings) -> Self {
        let RectF {
            x: ox,
            y: top,
            w,
            h,
        } = page.bounds;
        let section = page.section;
        let side = if w >= 850. {
            196.
        } else if w < 520. {
            60.
        } else {
            144.
        };
        let margin = if w >= 850. { 26. } else { 16. };
        let x = ox + side + margin;
        let width = (w - side - 2. * margin).max(1.);
        let compact = h < 465.;
        let footer = top + h - if compact { 54. } else { 64. };
        let head = RectF::new(x, top, width, if compact { 44. } else { 70. });
        let preview_h = if section > 1 {
            0.
        } else if compact {
            54.
        } else {
            136.
        };
        let preview = RectF::new(x, head.bottom(), width, preview_h);
        let y = preview.bottom()
            + if preview_h > 0. {
                if compact { 8. } else { 14. }
            } else {
                0.
            };
        let view = RectF::new(x, y, width, (footer - y - 6.).max(1.));
        let cols = ((width - 18. + GAP) / 180.).floor().clamp(1., 5.) as usize;
        let pitch = match section {
            1 if page.listing => 44.,
            1 | 2 if width < 406. => 88.,
            0 => {
                if compact {
                    60.
                } else {
                    72.
                }
            }
            3 => 44.,
            _ => 76.,
        };
        let rows = match section {
            0 => page.schemes.len().div_ceil(cols),
            1 if page.listing => page.families.len(),
            1 | 2 => 4,
            _ => page.shortcuts.len(),
        };
        let max_scroll = (pitch * rows as f32 - view.h).max(0.);
        let button = ((width - 16.) / 3.).clamp(1., 100.);
        let save = RectF::new(
            head.right() - button,
            footer + if compact { 10. } else { 15. },
            button,
            34.,
        );
        Self {
            sidebar: RectF::new(ox, top, side, h),
            head,
            preview,
            view,
            reset: RectF::new(x, save.y, button, 34.),
            cancel: RectF::new(save.x - button - 8., save.y, button, 34.),
            save,
            cols,
            pitch,
            max_scroll,
        }
    }
    fn nav(&self, i: usize) -> RectF {
        let dy = if self.sidebar.h < 255. { 38. } else { 44. };
        RectF::new(
            self.sidebar.x + 10.,
            self.sidebar.y + if self.sidebar.h < 255. { 46. } else { 63. } + i as f32 * dy,
            self.sidebar.w - 20.,
            36.,
        )
    }
    fn metrics(&self, page: &TerminalSettings) -> ScrollMetrics {
        ScrollMetrics::new(self.view, self.max_scroll, page.scroll.offset())
    }
    fn item(&self, page: &TerminalSettings, i: usize) -> RectF {
        let cols = if page.section == 0 { self.cols } else { 1 };
        let step = (self.view.w - if self.max_scroll > 0. { 18. } else { 0. } + GAP) / cols as f32;
        RectF::new(
            self.view.x + step * (i % cols) as f32,
            self.view.y + page.transition.offset_y() + self.pitch * (i / cols) as f32
                - page.scroll.offset().clamp(0., self.max_scroll)
                + 2.,
            step - GAP,
            self.pitch - if page.section == 3 { 4. } else { 8. },
        )
    }
    fn control(r: RectF) -> RectF {
        if r.h > 70. {
            RectF::new(r.x + 10., r.bottom() - 44., (r.w - 20.).max(1.), 34.)
        } else {
            RectF::new(r.right() - 214., r.y + (r.h - 34.) * 0.5, 200., 34.)
        }
    }
    fn family_controls(row: RectF) -> [(RectF, Action); 3] {
        let mut r = Self::control(row);
        if row.h <= 70. {
            r.w = (row.w - 142.).clamp(180., 338.);
            r.x = row.right() - r.w - 14.;
        }
        let edge = ((r.w - 60.) / 2.).clamp(1., 34.);
        [
            (RectF::new(r.x, r.y, edge, r.h), Action::Family(false)),
            (r.inset(edge + 4., 0.), Action::Families),
            (
                RectF::new(r.right() - edge, r.y, edge, r.h),
                Action::Family(true),
            ),
        ]
    }
    fn back(&self) -> RectF {
        RectF::new(
            self.head.right() - 80.,
            self.head.y + (self.head.h - 30.) / 2.,
            80.,
            30.,
        )
    }
    fn click(&self, page: &TerminalSettings, x: f32, y: f32) -> Option<Action> {
        if let Some(i) = (0..SECTIONS.len()).find(|&i| self.nav(i).contains(x, y)) {
            return Some(Action::Nav(i));
        }
        if page.listing && self.back().contains(x, y) {
            return Some(Action::Families);
        }
        for (r, a) in [
            (self.save, Action::Save),
            (self.cancel, Action::Cancel),
            (self.reset, Action::Reset),
        ] {
            if r.contains(x, y) {
                return Some(a);
            }
        }
        if page.error.is_some() && y >= self.view.bottom() - 38. {
            return None;
        }
        if !self.view.contains(x, y) {
            return None;
        }
        let i = (0..page.count()).find(|&i| self.item(page, i).contains(x, y))?;
        if page.listing {
            return Some(Action::PickFamily(i));
        }
        if (page.section, i) == (1, 1) {
            return Self::family_controls(self.item(page, i))
                .into_iter()
                .find_map(|(r, action)| r.contains(x, y).then_some(action));
        }
        let r = Self::control(self.item(page, i));
        if matches!((page.section, i), (1, 0) | (2, 1))
            && (!r.contains(x, y) || (x > r.x + 36. && x < r.right() - 36.))
        {
            return None;
        }
        if (page.section, i) == (2, 0) && !r.contains(x, y) {
            return None;
        }
        page.action(i, x >= r.x + r.w * 0.5)
    }
}

impl TerminalSettings {
    pub fn new(
        mut initial: TerminalOptions,
        schemes: Vec<ColorScheme>,
        shortcuts: &'static [(&'static str, &'static str)],
        samples: [&'static str; 3],
    ) -> Self {
        assert!(!schemes.is_empty(), "至少需要一种配色方案");
        initial.scheme = initial.scheme.min(schemes.len() - 1);
        #[cfg(windows)]
        let (mut families, auto_family) = (
            crate::terminal_fonts::families(),
            crate::terminal_fonts::resolve(""),
        );
        #[cfg(not(windows))]
        let (mut families, auto_family) = (Vec::<String>::new(), String::new());
        families.insert(0, String::new());
        let mut panel = Self {
            families,
            auto_family,
            listing: false,
            focus: initial.scheme,
            section: 0,
            keyboard: false,
            error: None,
            nav: SlideIndicator::new(0., 1.),
            segment: SlideIndicator::new(initial.default_cmd as u8 as f32, 1.),
            toggles: [initial.bright_bold, initial.blink, initial.confirm_paste]
                .map(ToggleSpring::new),
            hot: HoverDeck::new(),
            held: None,
            pointer: None,
            transition: PageTransition::new(8.),
            exit: None,
            scroll: SpringScroll::new(),
            bar: ScrollBar::default(),
            bar_active: false,
            cursor_sample: 0.,
            draft: initial.clone(),
            original: initial,
            bounds: RectF::default(),
            schemes,
            shortcuts,
            samples,
            preview: SchemePreview::default(),
        };
        panel.transition.trigger(1.);
        panel
    }
    pub fn set_bounds(&mut self, r: RectF) -> bool {
        if self.bounds == r {
            return false;
        }
        let reveal = self.bounds.w == 0. || self.keyboard || self.focus_visible();
        let release = self.bar.dragging() || self.held.is_some();
        self.bounds = r;
        self.cancel_pointer();
        self.reflow(reveal);
        release
    }
    fn focus_visible(&self) -> bool {
        if self.focus >= self.count() {
            return false;
        }
        let l = Layout::new(self);
        let r = l
            .item(self, self.focus)
            .translate(0., -self.transition.offset_y());
        r.y >= l.view.y - 0.1 && r.bottom() <= l.view.bottom() + 0.1
    }
    pub fn set_error(&mut self, message: String) {
        self.error = Some(message);
    }
    fn reflow(&mut self, reveal: bool) {
        let l = Layout::new(self);
        self.scroll.set_max_scroll(l.max_scroll);
        if reveal && self.count() > 0 {
            self.reveal(&l)
        }
    }
    fn reveal(&mut self, l: &Layout) {
        let r = l
            .item(self, self.focus)
            .translate(0., -self.transition.offset_y());
        let delta = (r.y - l.view.y).min(0.) + (r.bottom() - l.view.bottom()).max(0.);
        self.scroll.jump_to(self.scroll.offset() + delta);
    }
    fn family_index(&self) -> usize {
        self.families
            .iter()
            .position(|s| s.eq_ignore_ascii_case(&self.draft.font_family))
            .unwrap_or(0)
    }
    fn preview_family(&self) -> &str {
        let idx = if self.listing {
            self.focus
        } else {
            self.family_index()
        };
        self.families
            .get(idx)
            .filter(|name| !name.is_empty())
            .map(String::as_str)
            .unwrap_or(&self.auto_family)
    }
    fn count(&self) -> usize {
        match self.section {
            0 => self.schemes.len(),
            1 if self.listing => self.families.len(),
            1 => 4,
            2 => 3,
            _ => 0,
        }
    }
    fn action(&self, i: usize, positive: bool) -> Option<Action> {
        match (self.section, i) {
            (0, i) if i < self.schemes.len() => Some(Action::Scheme(i)),
            (1, 0) => Some(Action::Font(positive)),
            (1, 1) => Some(Action::Family(positive)),
            (1, 2) => Some(Action::Bright),
            (1, 3) => Some(Action::Blink),
            (2, 0) => Some(Action::Shell(positive)),
            (2, 1) => Some(Action::History(positive)),
            (2, 2) => Some(Action::Paste),
            _ => None,
        }
    }
    fn edit(&mut self, action: Action) {
        self.error = None;
        let selected = self.family_index();
        let d = &mut self.draft;
        match action {
            Action::Nav(section) => {
                self.listing = false;
                self.section = section;
                self.focus = if section == 0 { d.scheme } else { 0 };
                self.scroll.jump_to(0.);
            }
            Action::Scheme(i) => {
                d.scheme = i;
                self.focus = i;
            }
            Action::Shell(cmd) => {
                d.default_cmd = cmd;
                self.focus = 0;
            }
            Action::Family(inc) => {
                let count = self.families.len();
                let index = (selected + if inc { 1 } else { count - 1 }) % count;
                d.font_family.clone_from(&self.families[index]);
                self.focus = 1;
            }
            Action::Families | Action::PickFamily(_) => {
                if let Action::PickFamily(i) = action {
                    if let Some(family) = self.families.get(i) {
                        d.font_family.clone_from(family);
                    }
                }
                self.listing = !self.listing;
                self.focus = if self.listing { selected } else { 1 };
                self.scroll.jump_to(0.);
            }
            Action::Font(inc) => {
                d.font = d
                    .font
                    .saturating_add_signed(if inc { 1 } else { -1 })
                    .clamp(10, 34);
                self.focus = 0;
            }
            Action::History(inc) => {
                let next = if inc {
                    HISTORY.iter().find(|&&v| v > d.history)
                } else {
                    HISTORY.iter().rev().find(|&&v| v < d.history)
                };
                if let Some(&n) = next {
                    d.history = n
                }
                self.focus = 1;
            }
            Action::Bright => {
                d.bright_bold = !d.bright_bold;
                self.focus = 2;
            }
            Action::Blink => {
                d.blink = !d.blink;
                self.focus = 3;
            }
            Action::Paste => {
                d.confirm_paste = !d.confirm_paste;
                self.focus = 2;
            }
            Action::Reset => {
                self.listing = false;
                self.draft = TerminalOptions::default();
                self.focus = 0;
                self.scroll.jump_to(0.);
            }
            Action::Save | Action::Cancel => {}
        }
    }
    fn act(&mut self, action: Action) -> Option<SettingsEvent> {
        match action {
            Action::Save => {
                let mut saved = self.draft.clone();
                if self.listing && self.focus != self.family_index() {
                    saved.font_family.clone_from(&self.families[self.focus]);
                }
                return Some(SettingsEvent::Save(saved));
            }
            Action::Cancel => return Some(SettingsEvent::Cancel),
            Action::Nav(i) if self.section == i && !self.listing => return None,
            _ => {}
        }
        let old = self.section;
        let was_listing = self.listing;
        self.edit(action);
        if matches!(action, Action::Blink | Action::Nav(_) | Action::Reset) {
            self.cursor_sample =
                if self.section == 1 && self.draft.blink && crate::effective_motion_level() > 0 {
                    0.66
                } else {
                    0.
                };
        }
        if old != self.section {
            self.nav.set_target(self.section as f32, 1.);
            self.transition.trigger(self.section as f32 - old as f32);
            self.bar.leave();
        }
        if old == self.section && was_listing != self.listing {
            self.transition.trigger(if self.listing { 1. } else { -1. });
            self.bar.leave();
            self.update_hot(None);
        }
        self.segment
            .set_target(self.draft.default_cmd as u8 as f32, 1.);
        for (t, on) in self.toggles.iter_mut().zip([
            self.draft.bright_bold,
            self.draft.blink,
            self.draft.confirm_paste,
        ]) {
            t.sync(on)
        }
        self.reflow(matches!(
            action,
            Action::Nav(_)
                | Action::Scheme(_)
                | Action::Reset
                | Action::Families
                | Action::PickFamily(_)
        ));
        None
    }
    fn update_hot(&mut self, hit: Option<Action>) {
        self.hot.set_hovered(hit);
        self.hot.set_pressed(self.held.filter(|&k| Some(k) == hit));
    }
    pub fn pointer_move(&mut self, x: f32, y: f32) {
        if self.leaving() { return; }
        if !self.bar.dragging() && !self.within_reveal(y) { self.leave(); return; }
        self.pointer = Some((x, y));
        let l = Layout::new(self);
        if let Some(value) = self.bar.move_to(l.metrics(self), x, y) {
            self.scroll.jump_to(value);
            self.update_hot(None);
        } else {
            self.update_hot(l.click(self, x, y));
        }
        self.bar_active = true;
    }
    pub fn press(&mut self, x: f32, y: f32) -> bool {
        if self.leaving() || !self.within_reveal(y) { return false; }
        self.cancel_pointer();
        self.keyboard = false;
        self.pointer = Some((x, y));
        let l = Layout::new(self);
        if let Some(value) = self.bar.press(l.metrics(self), x, y) {
            self.scroll.jump_to(value);
            self.bar_active = true;
            return true;
        }
        self.held = l.click(self, x, y);
        self.hot.set_pressed(self.held);
        self.hot.set_hovered(self.held);
        self.held.is_some()
    }
    pub fn release(&mut self, x: f32, y: f32) -> Option<SettingsEvent> {
        if self.leaving() || !self.within_reveal(y) { self.cancel_pointer(); return None; }
        self.pointer_move(x, y);
        self.bar.release();
        self.hot.set_pressed(None);
        let action = self.held.take()?;
        if Layout::new(self).click(self, x, y) == Some(action) {
            self.act(action)
        } else {
            None
        }
    }
    pub fn leave(&mut self) {
        self.pointer = None;
        self.bar.leave();
        self.bar_active = true;
        self.update_hot(None);
    }
    pub fn cancel_pointer(&mut self) {
        self.held = None;
        self.hot.set_pressed(None);
        self.bar.release();
        self.leave();
    }
    pub fn wheel(&mut self, delta: i32) {
        if self.leaving() { return; }
        if self.bar.dragging() || self.held.is_some() {
            return;
        }
        let l = Layout::new(self);
        self.scroll.scroll_by(-delta as f32 / 120. * l.pitch * 1.5);
    }
    pub fn key(&mut self, vk: u32, ctrl: bool, shift: bool) -> Option<SettingsEvent> {
        if self.leaving() { return None; }
        if self.bar.dragging() || self.held.is_some() {
            if vk == 27 {
                self.cancel_pointer();
            }
            return None;
        }
        self.keyboard = true;
        let l = Layout::new(self);
        let count = self.count();
        let action = match vk {
            27 if self.listing => Action::Families,
            27 => Action::Cancel,
            0x20 | 0x0d if self.listing => Action::PickFamily(self.focus),
            0x20 | 0x0d if (self.section, self.focus) == (1, 1) => Action::Families,
            0x21..=0x28 if self.listing => {
                let page = (l.view.h / l.pitch).floor().max(1.) as usize;
                self.focus = match vk {
                    0x21 => self.focus.saturating_sub(page),
                    0x22 => (self.focus + page).min(count - 1),
                    0x23 => count - 1,
                    0x24 => 0,
                    0x25 | 0x26 => self.focus.saturating_sub(1),
                    _ => (self.focus + 1).min(count - 1),
                };
                self.reveal(&l);
                return None;
            }
            0x53 if ctrl => Action::Save,
            0x31..=0x34 if ctrl => Action::Nav(vk as usize - 0x31),
            9 => Action::Nav((self.section + if shift { 3 } else { 1 }) % 4),
            0x21..=0x24 => {
                let next = match vk {
                    0x21 => (self.scroll.target() - l.view.h).max(0.),
                    0x22 => (self.scroll.target() + l.view.h).min(l.max_scroll),
                    0x23 => l.max_scroll,
                    _ => 0.,
                };
                self.scroll.jump_to(next);
                return None;
            }
            0x26 | 0x28 if self.section == 3 => {
                self.wheel(if vk == 0x26 { 80 } else { -80 });
                return None;
            }
            0x25..=0x28 if self.section == 0 => {
                let step = match vk {
                    0x25 => -1,
                    0x27 => 1,
                    0x26 => -(l.cols as isize),
                    _ => l.cols as isize,
                };
                Action::Scheme(self.draft.scheme.saturating_add_signed(step).min(count - 1))
            }
            0x26 | 0x28 if count > 0 => {
                self.focus = (self.focus + if vk == 0x26 { count - 1 } else { 1 }) % count;
                self.reveal(&l);
                return None;
            }
            0x25 | 0x27 | 0x20 | 0x0d if count > 0 => {
                let positive = match vk {
                    0x25 => false,
                    0x27 => true,
                    _ if (self.section, self.focus) == (2, 0) => !self.draft.default_cmd,
                    _ => true,
                };
                let a = self.action(self.focus, positive)?;
                if matches!(vk, 0x25 | 0x27) {
                    let on = match a {
                        Action::Bright => Some(self.draft.bright_bold),
                        Action::Blink => Some(self.draft.blink),
                        Action::Paste => Some(self.draft.confirm_paste),
                        _ => None,
                    };
                    if on == Some(positive) {
                        return None;
                    }
                }
                self.reveal(&l);
                a
            }
            _ => return None,
        };
        self.act(action)
    }
    fn cursor_visible(&self) -> bool {
        !(0.12..0.46).contains(&self.cursor_sample)
    }
    pub fn begin_exit(&mut self) {
        if self.leaving() { return; }
        self.cancel_pointer();
        let mut exit = self.exit.take().unwrap_or_else(|| {
            let mut anim = shell_core::anim::PopupOriginAnim::closed();
            anim.progress.snap(1.);
            anim
        });
        exit.close_to_origin();
        self.exit = Some(exit);
    }
    fn reveal_height(&self) -> f32 {
        self.bounds.h * self.exit.as_ref().map_or(1., |e| e.progress.value.clamp(0., 1.))
    }
    fn within_reveal(&self, y: f32) -> bool {
        self.exit.is_none() || (y >= self.bounds.y && y < self.bounds.y + self.reveal_height())
    }
    /// 重开使用已生效的配置，不能让取消的修改重新生效。
    pub fn reverse_exit(&mut self, mut saved: TerminalOptions) -> bool {
        let Some(exit) = self.exit.as_mut().filter(|e| !e.opening && e.active) else { return false };
        exit.open_from(0., 0.);
        if !exit.active { self.exit = None; }
        saved.scheme = saved.scheme.min(self.schemes.len() - 1);
        self.original = saved.clone();
        self.draft = saved;
        self.error = None;
        self.listing = false;
        self.focus = if self.section == 0 {self.draft.scheme} else {self.focus.min(self.count().saturating_sub(1))};
        self.segment.set_target(self.draft.default_cmd as u8 as f32, 1.);
        self.toggles = [self.draft.bright_bold, self.draft.blink, self.draft.confirm_paste].map(ToggleSpring::new);
        self.reflow(true);
        true
    }
    pub fn leaving(&self) -> bool { self.exit.as_ref().is_some_and(|e| !e.opening) }
    pub fn finished(&self) -> bool {
        self.exit.as_ref().is_some_and(|e| !e.opening && !e.active)
    }
    pub fn is_animating(&self) -> bool {
        if let Some(exit) = &self.exit { return exit.active; }
        self.cursor_sample > 0.
            || self.nav.is_animating()
            || self.transition.is_animating()
            || self.segment.is_animating()
            || self.hot.is_animating()
            || self.bar_active
            || self.scroll.is_animating()
            || self.toggles.iter().any(|t| !t.thumb.is_settled())
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        if let Some(exit) = &mut self.exit {
            let active = exit.active;
            exit.step(dt);
            if exit.opening && !exit.active { self.exit = None; }
            return active;
        }
        let dt = dt.clamp(0., 0.033);
        let before = self.is_animating();
        let cursor_visible = self.cursor_visible();
        self.cursor_sample = (self.cursor_sample - dt).max(0.0);
        self.transition.tick(dt);
        self.nav.tick(dt);
        self.segment.tick(dt);
        for toggle in &mut self.toggles {
            toggle.tick(dt);
        }
        let was_scrolling = self.scroll.is_animating();
        self.scroll.tick(dt);
        if was_scrolling && let Some((x, y)) = self.pointer {
            self.update_hot(Layout::new(self).click(self, x, y));
        }
        self.hot.tick(dt);
        self.bar_active = self.bar.tick(dt);
        before || self.is_animating() || cursor_visible != self.cursor_visible()
    }
}

#[cfg(windows)]
impl TerminalSettings {
    fn sidebar(&self, c: &LumaCanvas, p: &LumaPalette, l: &Layout) {
        let r = l.sidebar;
        c.fill_rect(r, p.sidebar_bg);
        c.fill_rect(RectF::new(r.right() - 1., r.y, 1., r.h), p.divider);
        let y = r.y + if r.h < 255. { 24. } else { 32. };
        draw_icon(
            &c.target,
            &c.brush,
            LumaIcon::Settings,
            r.x + 30.,
            y,
            20.,
            p.accent,
        );
        if r.w >= 120. {
            c.draw_text(
                "终端设置",
                RectF::new(r.x + 49., y - 12., 94., 26.),
                TextStyle::Heading,
                p.text_primary,
            );
        }
        let pos = self.nav.pos.value.clamp(0., 3.);
        let pill = l.nav(0).translate(0., pos * (l.nav(1).y - l.nav(0).y));
        c.fill_rounded(pill, 8., p.accent_soft);
        c.fill_rounded(RectF::new(pill.x, pill.y + 8., 3., 20.), 1.5, p.accent);
        for (i, &(title, icon)) in SECTIONS.iter().enumerate() {
            let row = l.nav(i);
            let key = Action::Nav(i);
            let hot = self.hot.hover_amount(key);
            if self.section != i && hot > 0. {
                c.fill_rounded(row, 8., p.card_hover.mul_alpha(hot));
            }
            let ink = if self.section == i {
                p.accent
            } else {
                p.text_secondary.lerp(p.text_primary, hot)
            };
            let off = self.hot.press_amount(key);
            draw_icon(
                &c.target,
                &c.brush,
                icon,
                row.x + 20.,
                row.y + 18. + off,
                16.,
                ink,
            );
            if r.w >= 120. {
                c.draw_text(
                    title,
                    RectF::new(row.x + 38., row.y + 8. + off, row.w - 40., 22.),
                    TextStyle::Body,
                    ink,
                );
            }
        }
        if r.h >= 355. && r.w >= 120. {
            for (i, (key, title)) in [
                ("Tab", "切换分类"),
                ("Esc", if self.listing { "返回" } else { "取消" }),
            ]
            .iter()
            .enumerate()
            {
                let y = r.bottom() - 72. + i as f32 * 28.;
                c.fill_rounded(RectF::new(r.x + 18., y, 35., 21.), 5., p.card_bg);
                c.draw_text_centered(
                    key,
                    RectF::new(r.x + 18., y, 35., 21.),
                    TextStyle::Badge,
                    p.text_secondary,
                );
                c.draw_text(
                    title,
                    RectF::new(r.x + 63., y + 2., 76., 20.),
                    TextStyle::Caption,
                    p.text_secondary,
                );
            }
        }
    }
    pub fn draw(&self, c: &LumaCanvas, p: &LumaPalette) {
        if self.bounds.w < 1. || self.bounds.h < 1. {
            return;
        }
        // 从下边缘收起，露出仍在绘制的终端。
        let mut clip = self.bounds;
        clip.h = self.reveal_height();
        if clip.h < 1. { return; }
        c.push_clip(clip);
        c.fill_rect(self.bounds, p.window_bg);
        let l = Layout::new(self);
        self.sidebar(c, p, &l);
        let d = &self.draft;
        let scheme = &self.schemes[d.scheme];
        let head = l.head;
        let mid = head.y + head.h / 2.;
        c.draw_text(
            if self.listing {
                "选择字体"
            } else {
                SECTIONS[self.section].0
            },
            RectF::new(head.x, mid - 16., 192., 34.),
            TextStyle::Title,
            p.text_primary,
        );
        let hint = match self.section {
            0 => scheme.name,
            1 => self.preview_family(),
            2 => "新窗口与会话",
            _ => "默认快捷键",
        };
        let cap = RectF::new(head.right() - 180., mid - 14., 180., 28.);
        if self.listing {
            c.draw_button_rounded(
                l.back(),
                7.,
                "返回",
                ButtonTone::Secondary,
                p,
                self.hot.hover_amount(Action::Families),
                self.hot.press_amount(Action::Families),
                1.,
            );
        } else if head.w >= 348. {
            c.fill_rounded(cap, 8., p.pill_bg);
            c.draw_text_vcenter(hint, cap.inset(10., 0.), TextStyle::Body, p.text_secondary);
        }
        if l.preview.h > 0. {
            let mut samples = self.samples;
            if self.section == 1 {
                samples[0] = "✢ 0O 1Il 终端 ≠ →";
            }
            self.preview.draw_for_family(
                c,
                p,
                l.preview,
                scheme,
                self.preview_family(),
                d.font,
                d.bright_bold,
                self.cursor_visible(),
                &samples,
            );
        }
        c.push_clip(l.view.inset(-2., 0.));
        if self.listing {
            let selected = self.family_index();
            let automatic = format!("自动 · {}", self.auto_family);
            for (i, family) in self.families.iter().enumerate() {
                let r = l.item(self, i);
                if r.bottom() < l.view.y {
                    continue;
                }
                if r.y > l.view.bottom() {
                    break;
                }
                let key = Action::PickFamily(i);
                let press = self.hot.press_amount(key);
                c.draw_list_row(
                    r.inset(press, press),
                    7.,
                    if i == 0 { &automatic } else { family },
                    (i == selected).then_some("当前"),
                    false,
                    i == selected,
                    p,
                    self.hot.hover_amount(key),
                    1.,
                );
                if self.focus == i && self.keyboard {
                    c.stroke_rounded(r, 7., 1.5, p.accent);
                }
            }
        } else if self.section == 0 {
            for (i, s) in self.schemes.iter().enumerate() {
                let r = l.item(self, i);
                if r.bottom() < l.view.y || r.y > l.view.bottom() {
                    continue;
                }
                let key = Action::Scheme(i);
                draw_scheme_card(
                    c,
                    p,
                    r,
                    s,
                    i == d.scheme,
                    self.hot.hover_amount(key),
                    self.hot.press_amount(key) > 0.5,
                    self.keyboard && self.focus == i,
                );
            }
        } else if self.section == 3 {
            for (i, &(title, keys)) in self.shortcuts.iter().enumerate() {
                let r = l.item(self, i);
                if r.bottom() < l.view.y || r.y > l.view.bottom() {
                    continue;
                }
                if i % 2 == 0 {
                    c.fill_rounded(r, 7., p.card_bg);
                }
                c.draw_text(
                    title,
                    RectF::new(r.x + 14., r.y + 10., r.w - 265., 23.),
                    TextStyle::Body,
                    p.text_primary,
                );
                let k = RectF::new(r.right() - 244., r.y + 7., 234., 26.);
                c.fill_rounded(k, 6., p.pill_bg);
                c.draw_text_centered(keys, k, TextStyle::Body, p.text_secondary);
            }
        } else {
            self.rows(c, p, &l);
        }
        c.pop_clip();
        self.bar.draw(c, l.metrics(self), p.text_secondary);
        let footer = l.save.y - if self.bounds.h < 465. { 10. } else { 15. };
        c.fill_rect(RectF::new(head.x, footer, head.w, 1.), p.divider);
        if self.draft != self.original && head.w > 490. {
            c.draw_text(
                "尚未保存",
                RectF::new(l.cancel.x - 88., l.save.y + 7., 80., 22.),
                TextStyle::Body,
                p.accent,
            );
        }
        for (key, r, text, tone) in [
            (Action::Reset, l.reset, "恢复默认", ButtonTone::Ghost),
            (Action::Cancel, l.cancel, "取消", ButtonTone::Secondary),
            (Action::Save, l.save, "保存", ButtonTone::Primary),
        ] {
            c.draw_button(
                r,
                text,
                tone,
                p,
                self.hot.hover_amount(key),
                self.hot.press_amount(key),
                1.,
            );
        }
        if let Some(message) = self.error.as_deref() {
            let banner = RectF::new(l.view.x, l.view.bottom() - 38., l.view.w, 36.);
            c.fill_rounded(banner, 7., p.card_bg);
            c.draw_text(message, banner.inset(10., 8.), TextStyle::Body, p.danger);
        }
        c.pop_clip();
    }
    fn rows(&self, c: &LumaCanvas, p: &LumaPalette, l: &Layout) {
        let d = &self.draft;
        let font = [
            ("字号", "调整终端文字大小"),
            (
                "字体",
                if !d.font_family.is_empty() && self.family_index() == 0 {
                    "未安装，已回退"
                } else {
                    "选择等宽字体"
                },
            ),
            ("粗体使用高亮色", "用亮色显示粗体 ANSI 文字"),
            ("光标闪烁", "关闭后光标常亮"),
        ];
        let usage = [
            ("默认命令行", "用于新窗口，标签沿用当前类型"),
            ("历史行数", "用于新建会话"),
            ("多行粘贴确认", "粘贴多行命令前再次确认"),
            ("关闭会话", "关闭运行中的会话前确认一次"),
        ];
        let rows: &[(&str, &str)] = if self.section == 1 { &font } else { &usage };
        for (i, &(title, desc)) in rows.iter().enumerate() {
            let r = l.item(self, i);
            if r.bottom() < l.view.y || r.y > l.view.bottom() {
                continue;
            }
            let ctl = Layout::control(r);
            let hot = |inc| self.action(i, inc).map_or(0., |k| self.hot.hover_amount(k));
            let hover = hot(true).max(hot(false));
            let held = |inc| self.action(i, inc).map_or(0., |k| self.hot.press_amount(k));
            let press = held(false).max(held(true));
            c.draw_card_rounded(r, 9., p, hover * 0.7, press, 1.);
            if self.keyboard && i == self.focus {
                c.stroke_rounded(r, 9., 1.5, p.accent);
            }
            let family_row = (self.section, i) == (1, 1);
            let controls = Layout::family_controls(r);
            let stacked = r.h > 70.;
            let w = if stacked {
                r.w - 28.
            } else if family_row {
                controls[0].0.x - r.x - 22.
            } else {
                ctl.x - r.x - 22.
            };
            c.draw_text(
                title,
                RectF::new(r.x + 16., r.y + if stacked { 7. } else { 12. }, w, 22.),
                TextStyle::BodyBold,
                p.text_primary,
            );
            if !stacked {
                c.draw_text(
                    desc,
                    RectF::new(r.x + 16., r.y + 36., w, 22.),
                    TextStyle::Caption,
                    p.text_secondary,
                );
            }
            match (self.section, i) {
                (1, 1) => {
                    let name = if d.font_family.is_empty() {
                        format!("自动 · {}", self.auto_family)
                    } else if self.family_index() == 0 {
                        format!("回退 · {}", self.auto_family)
                    } else {
                        d.font_family.clone()
                    };
                    for (rect, key) in controls {
                        let hover = self.hot.hover_amount(key);
                        let press = self.hot.press_amount(key);
                        if key == Action::Families {
                            c.draw_popup_button(
                                rect.inset(press, press),
                                7.,
                                &name,
                                false,
                                p,
                                hover,
                                1.,
                            );
                        } else {
                            let label = if key == Action::Family(true) {
                                "›"
                            } else {
                                "‹"
                            };
                            c.draw_button_rounded(
                                rect,
                                7.,
                                label,
                                ButtonTone::Secondary,
                                p,
                                hover,
                                press,
                                1.,
                            );
                        }
                    }
                }
                (1, 0) | (2, 1) => {
                    let value = if self.section == 1 {
                        format!("{} pt", f32::from(d.font) * 0.75)
                    } else if d.history == 0 {
                        "自适应".to_owned()
                    } else {
                        format!("{} 行", d.history)
                    };
                    c.draw_stepper(ctl, 7., &value, p, hot(false), hot(true), 1.);
                }
                (2, 0) => {
                    c.draw_segmented_control(
                        ctl,
                        6.,
                        &["PowerShell", "命令提示符"],
                        usize::from(d.default_cmd),
                        &self.segment,
                        p,
                        1.,
                    );
                }
                (2, 3) => c.draw_text_centered(
                    "始终开启",
                    RectF::new(ctl.right() - 84., ctl.y + 3., 84., 28.),
                    TextStyle::Body,
                    p.text_secondary,
                ),
                _ => {
                    let idx = if self.section == 1 { i - 2 } else { 2 };
                    let spring = &self.toggles[idx];
                    c.draw_toggle(
                        RectF::new(ctl.right() - 48., ctl.y + 5., 46., 24.),
                        p,
                        spring.raw_value(),
                        spring.stretch(),
                        hover,
                        1.,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgba;
    fn panel(w: f32, h: f32) -> TerminalSettings {
        let color = Rgba::from_u8(16, 20, 28, 255);
        let schemes = vec![
            ColorScheme {
                name: "test",
                ansi: [color; 16],
                back: color,
                ink: color,
                cursor: color
            };
            17
        ];
        let mut page = TerminalSettings::new(
            TerminalOptions::default(),
            schemes,
            &[("测试", "F1"); 20],
            ["a", "b", "c"],
        );
        page.set_bounds(RectF::new(0., 46., w, h - 46.));
        settle(&mut page);
        page
    }
    #[test]
    fn reopen_preserves_clip_and_discards_cancelled_edits() {
        let mut p = panel(890., 620.);
        let original = p.draft.clone();
        p.draft.blink = !original.blink;
        p.begin_exit();
        p.tick(0.06);
        p.tick(0.05);
        if p.finished() { return; }
        let clip = p.reveal_height();
        assert!(p.reverse_exit(original.clone()));
        assert_eq!(p.draft.blink, original.blink);
        assert_eq!(clip, p.reveal_height());
        assert!(!p.leaving() && !p.finished());
        assert!(!p.within_reveal(p.bounds.y + clip + 1.));
        p.tick(0.016);
        let mid = p.reveal_height();
        assert!(mid > clip);
        p.begin_exit();
        assert_eq!(mid, p.reveal_height());
        assert!(p.reverse_exit(original));
        settle(&mut p);
        assert_eq!(p.reveal_height(), p.bounds.h);
        assert!(!p.finished());
    }
    #[test]
    fn exit_retains_panel_without_accepting_input() {
        let mut p = panel(890., 620.);
        p.begin_exit();
        assert!(p.leaving());
        assert!(p.key(0x1b, false, false).is_none());
        assert!(p.key(0x53, true, false).is_none());
        assert!(!p.press(240., 150.));
        assert!(p.release(240., 150.).is_none());
        p.tick(0.04);
        p.begin_exit();
        settle(&mut p);
        assert!(p.finished());
    }
    fn settle(page: &mut TerminalSettings) {
        for _ in 0..260 {
            if !page.tick(0.016) {
                break;
            }
        }
        assert!(!page.is_animating());
        assert!(!page.tick(0.016));
    }
    fn font_page(w: f32, h: f32) -> TerminalSettings {
        let mut p = panel(w, h);
        p.auto_family = "Auto Mono".into();
        p.families = std::iter::once(String::new())
            .chain((1..=90).map(|n| format!("Mono {n}")))
            .collect();
        p.key(0x32, true, false);
        p.key(0x28, false, false);
        settle(&mut p);
        p
    }

    #[test]
    fn terminal_font_keyboard_previews_without_committing_and_wraps() {
        let mut p = font_page(630., 320.);
        assert_eq!(p.preview_family(), "Auto Mono");
        p.key(0x25, false, false);
        assert_eq!(p.draft.font_family, "Mono 90");
        p.key(0x27, false, false);
        assert!(p.draft.font_family.is_empty());
        p.key(0x0d, false, false);
        assert!(p.listing);
        p.key(0x23, false, false);
        assert!(p.focus_visible());
        assert_eq!(p.preview_family(), "Mono 90");
        assert_eq!(p.draft, p.original);
        assert_eq!(p.key(27, false, false), None);
        assert!(!p.listing);
        assert_eq!(p.preview_family(), "Auto Mono");
        p.key(0x20, false, false);
        p.key(0x22, false, false);
        assert!(p.focus > 0);
        p.key(0x24, false, false);
        p.key(0x28, false, false);
        p.key(0x0d, false, false);
        assert_eq!(p.draft.font_family, "Mono 1");
        assert_eq!(
            p.key(0x53, true, false),
            Some(SettingsEvent::Save(p.draft.clone()))
        );
        p.act(Action::Reset);
        assert_eq!(p.draft, p.original);
        assert_eq!(p.key(27, false, false), Some(SettingsEvent::Cancel));
    }

    #[test]
    fn terminal_font_mouse_and_narrow_layout_share_hits() {
        for (w, h) in [(370., 320.), (520., 320.), (630., 510.), (1100., 700.)] {
            let mut p = font_page(w, h);
            let l = Layout::new(&p);
            assert!(l.reset.right() <= l.cancel.x && l.cancel.right() <= l.save.x);
            let row = l.item(&p, 1);
            let controls = Layout::family_controls(row);
            let point = |r: RectF| (r.x + r.w / 2., r.y + r.h / 2.);
            for (r, action) in controls {
                assert!(r.x >= row.x && r.right() <= row.right());
                let (x, y) = point(r);
                assert_eq!(l.click(&p, x, y), Some(action));
            }
            let (x, y) = point(controls[2].0);
            assert!(p.press(x, y));
            p.release(x, y);
            assert_eq!(p.draft.font_family, "Mono 1");
            let (cx, cy) = point(controls[1].0);
            assert!(p.press(cx, cy));
            p.release(cx, cy);
            settle(&mut p);
            assert!(p.listing && p.focus_visible());
            p.key(0x23, false, false);
            settle(&mut p);
            let (tx, ty) = point(Layout::new(&p).item(&p, 90));
            assert!(p.press(tx, ty));
            p.release(0., 0.);
            assert_eq!(p.draft.font_family, "Mono 1");
            assert!(p.press(tx, ty));
            p.release(tx, ty);
            assert!(!p.listing);
            assert_eq!(p.draft.font_family, "Mono 90");
            assert!(p.focus_visible());
        }
    }

    #[test]
    fn unavailable_font_previews_automatic_without_changing_preferences() {
        let mut p = font_page(630., 320.);
        p.original.font_family = "Missing".into();
        p.draft = p.original.clone();
        assert_eq!(p.preview_family(), "Auto Mono");
        p.key(0x0d, false, false);
        p.key(27, false, false);
        assert_eq!(p.draft, p.original);
        p.act(Action::Reset);
        assert!(p.draft.font_family.is_empty());
        assert_eq!(p.key(27, false, false), Some(SettingsEvent::Cancel));
        assert_eq!(p.original.font_family, "Missing");
    }

    #[test]
    fn all_cards_can_be_selected_at_different_scales() {
        for (w, h) in [(630., 320.), (850., 510.), (1100., 700.), (1680., 1050.)] {
            let mut page = panel(w, h);
            for scale in [1., 1.25, 1.5, 2.] {
                for i in 0..17 {
                    page.focus = i;
                    page.reflow(true);
                    let l = Layout::new(&page);
                    let r = l.item(&page, i);
                    assert!(r.y >= l.view.y - 0.1 && r.bottom() <= l.view.bottom() + 0.1);
                    let x = ((r.x + 12.) * scale).round() / scale;
                    let y = ((r.y + 12.) * scale).round() / scale;
                    assert_eq!(l.click(&page, x, y), Some(Action::Scheme(i)));
                    assert!(page.press(x, y));
                    assert_eq!(page.release(x, y), None);
                    assert_eq!(page.draft.scheme, i);
                }
            }
        }
    }
    #[test]
    fn resize_keeps_selected_card_visible_and_releases_drag() {
        let mut page = panel(1680., 1050.);
        let card = Layout::new(&page).item(&page, 16);
        let (x, y) = (card.x + 12., card.y + 12.);
        assert!(page.press(x, y));
        page.release(x, y);
        assert_eq!(page.focus, 16);
        page.set_bounds(RectF::new(0., 46., 630., 274.));
        assert!(page.focus_visible());
        let l = Layout::new(&page);
        assert!(page.press(l.view.right() - 10., l.view.bottom() - 12.));
        assert!(page.set_bounds(RectF::new(0., 46., 640., 274.)));
        assert!(!page.bar.dragging());
        page.scroll.jump_to(0.);
        page.set_bounds(RectF::new(0., 46., 650., 274.));
        assert_eq!(page.scroll.offset(), 0.);
        let r = Layout::new(&page).save;
        assert!(page.press(r.x + 10., r.y + 10.));
        assert_eq!(page.key(27, false, false), None);
        assert_eq!(page.release(r.x + 10., r.y + 10.), None);
    }
    #[test]
    fn save_requires_release_inside_and_focus() {
        let mut page = panel(1100., 700.);
        let btn = Layout::new(&page).save;
        let (x, y) = (btn.x + 24., btn.y + 13.);
        assert!(page.press(x, y));
        settle(&mut page);
        assert!(page.hot.press_amount(Action::Save) > 0.9);
        page.pointer_move(30., 190.);
        settle(&mut page);
        assert!(page.hot.press_amount(Action::Save) < 0.1);
        page.pointer_move(x, y);
        settle(&mut page);
        assert!(page.hot.press_amount(Action::Save) > 0.9);
        assert_eq!(page.release(30., 190.), None);
        assert!(page.press(x, y));
        page.cancel_pointer();
        assert_eq!(page.release(x, y), None);
        assert!(page.press(x, y));
        assert_eq!(
            page.release(x, y),
            Some(SettingsEvent::Save(TerminalOptions::default()))
        );
    }
    #[test]
    fn segment_and_toggle_keep_intermediate_frames_and_settle() {
        let mut page = panel(1100., 700.);
        page.key(0x33, true, false);
        settle(&mut page);
        page.key(0x27, false, false);
        page.key(0x28, false, false);
        page.key(0x28, false, false);
        page.key(0x25, false, false);
        assert!(page.draft.default_cmd && !page.draft.confirm_paste);
        if crate::effective_motion_level() > 0 {
            assert!(page.tick(0.016));
            assert!(page.segment.pos.value > 0. && page.segment.pos.value < 1.);
            assert!(page.toggles[2].value() > 0. && page.toggles[2].value() < 1.);
        }
        settle(&mut page);
        assert!((page.segment.pos.value - 1.).abs() < 0.01);
        assert!(page.toggles[2].value() < 0.01);
        assert_eq!(page.key(27, false, false), Some(SettingsEvent::Cancel));
    }
    #[test]
    fn wheel_and_drag_respect_current_view() {
        let mut page = panel(630., 320.);
        page.key(0x34, true, false);
        page.wheel(-120);
        settle(&mut page);
        assert!(page.scroll.offset() > 0.);
        let l = Layout::new(&page);
        let x = l.view.right() - 10.;
        assert!(page.press(x, l.view.y + 8.));
        page.pointer_move(x, l.view.bottom() + 35.);
        page.release(x, l.view.bottom() + 35.);
        assert!(!page.bar.dragging());
        assert_eq!(page.scroll.offset(), l.max_scroll);
        page.key(9, false, false);
        assert_eq!(page.section, 0);
        assert_eq!(page.scroll.offset(), 0.);
        page.set_bounds(RectF::new(0., 46., 1200., 900.));
        assert_eq!(page.scroll.max_scroll, 0.);
    }
    #[test]
    fn default_restore_is_only_a_draft_and_close_protection_is_read_only() {
        let mut page = panel(1100., 700.);
        page.key(0x27, false, false);
        page.key(0x32, true, false);
        page.key(0x27, false, false);
        assert_eq!(page.draft.font, 17);
        page.key(0x33, true, false);
        settle(&mut page);
        assert!(!page.press(1014., 379.));
        page.key(0x28, false, false);
        page.key(0x27, false, false);
        assert_eq!(page.draft.history, 128);
        page.act(Action::Reset);
        assert_eq!(page.draft, page.original);
    }
}
