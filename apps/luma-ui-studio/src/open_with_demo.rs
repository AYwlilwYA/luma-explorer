use luma_ui::open_with::{Action, Chooser, Row};
use luma_ui::{HoverDeck, LumaCanvas, LumaPalette, RectF, RipplePool, SpringValue, click_feedback::ClickSurface};

const APPS: &[&str] = &[
    "记事本", "Visual Studio Code", "Notepad++", "写字板", "Sublime Text", "Vim",
    "LibreOffice Writer", "Microsoft Word", "EmEditor", "UltraEdit", "TextPad",
    "Kate", "文本编辑器", "Typora", "Markdown 编辑器", "示例文本阅读器",
];
const ALIASES: [&str; APPS.len()] = [
    "notepad.exe", "code.exe", "notepad++.exe", "wordpad.exe", "sublime_text.exe", "vim.exe",
    "swriter.exe", "winword.exe", "emeditor.exe", "uedit64.exe", "textpad.exe", "kate.exe",
    "editor.exe", "typora.exe", "markdown.exe", "sample-reader.exe",
];
const LOCAL: u64 = APPS.len() as u64;

pub struct OpenWithDemo {
    chooser: Chooser,
    hits: Vec<(RectF, Action)>,
    pressed: Option<Action>,
    deck: HoverDeck<usize>,
    ink: RipplePool,
    bounds: RectF,
    visible: bool,
    progress: SpringValue,
    local: bool,
    history: Vec<u64>,
    default: u64,
}

impl Default for OpenWithDemo {
    fn default() -> Self {
        Self {
            chooser: Chooser::default(), hits: Vec::new(), pressed: None,
            deck: HoverDeck::new(), ink: RipplePool::default(), bounds: RectF::default(),
            visible: false, progress: SpringValue::entrance(0.), local: false,
            history: vec![2, 1], default: 1,
        }
    }
}

fn log(action: &str) {
    if std::env::var("LUMA_DEBUG").as_deref() == Ok("studio") {
        eprintln!("[studio] open_with {action}");
    }
}

impl OpenWithDemo {
    fn rows(&self) -> Vec<Row<'static>> {
        let mut ids = self.history.clone();
        ids.extend((1..=LOCAL).filter(|&id| (id != LOCAL || self.local) && !self.history.contains(&id)));
        ids.into_iter().map(|id| {
            let used = self.history.contains(&id);
            Row {
                id, name: APPS[id as usize - 1], search_alias: ALIASES[id as usize - 1], default: id == 1,
                recommended: id <= 4, used, can_remember: id != 6,
                more: !used && id != self.default && id > 5 && id != LOCAL, icon: None,
            }
        }).collect()
    }

    pub fn open(&mut self, empty: bool) {
        log("open");
        self.chooser = Chooser::default();
        self.chooser.more_loaded = true;
        if empty { self.history.clear(); }
        let rows = self.rows();
        self.chooser.cursor = rows.iter().position(|row| row.id == self.default).unwrap_or(0);
        self.chooser.message = Some("仅模拟选择，不启动程序或修改系统设置".into());
        self.pressed = None;
        self.hits.clear();
        self.ink = RipplePool::default();
        self.deck = HoverDeck::new();
        self.visible = true;
        self.progress.snap(if luma_ui::effective_motion_level() == 2 { 0.04 } else { 1. });
        self.progress.set_target(1.);
    }

    pub fn active(&self) -> bool {
        self.visible || !self.progress.is_settled()
    }

    pub fn animating(&self) -> bool {
        self.active() && (self.chooser.is_animating() || !self.progress.is_settled() || self.deck.is_animating() || self.ink.is_animating())
    }

    pub fn tick(&mut self, dt: f32) {
        self.chooser.tick(dt);
        self.progress.step(dt);
        self.deck.tick(dt);
        self.ink.tick_ink(dt);
    }

    pub fn draw(&mut self, c: &LumaCanvas, bounds: RectF, palette: &LumaPalette, strength: f32) {
        self.bounds = bounds;
        let rows = self.rows();
        let hits = c.draw_open_with(bounds, &self.chooser, "项目说明.txt", ".txt", &rows,
            false, self.progress.value.clamp(0., 1.), palette, |rect| {
                let Some(i) = self.hits.iter().position(|(r, _)| *r == rect) else { return (0., false) };
                (self.deck.hover_amount(i), self.pressed == Some(self.hits[i].1))
            });
        self.hits = hits;
        c.draw_ink(&self.ink, palette, strength * self.progress.value.clamp(0., 1.));
    }

    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.hits.iter().rposition(|(r, _)| r.contains(x, y))
    }

    pub fn pointer(&mut self, x: f32, y: f32) {
        let hovered = self.hit(x, y);
        self.deck.set_hovered(hovered);
        if self.visible {
            let rows = self.rows();
            self.chooser.pointer(self.bounds, &rows, x, y);
        }
    }

    pub fn leave(&mut self) {
        self.chooser.leave();
        self.deck.set_hovered(None);
    }

    pub fn press(&mut self, x: f32, y: f32) -> bool {
        if !self.visible { return false; }
        let Some(i) = self.hit(x, y) else { return false };
        let (r, action) = self.hits[i];
        self.pressed = Some(action);
        self.deck.set_pressed(Some(i));
        if action == Action::Scroll {
            let rows = self.rows();
            self.chooser.press_scroll(self.bounds, &rows, x, y);
        } else {
            let surface = (!matches!(action, Action::Close | Action::Body)).then(|| ClickSurface::new(r, 8.));
            self.ink.press_ink((x, y), surface);
        }
        true
    }

    pub fn cancel_pointer(&mut self) {
        self.chooser.release();
        self.pressed = None;
        self.deck.set_pressed(None);
    }

    pub fn release(&mut self, x: f32, y: f32, captured: bool, toast: &mut String) {
        let pressed = self.pressed;
        self.cancel_pointer();
        if captured && let Some(i) = self.hit(x, y) && pressed == Some(self.hits[i].1) {
            self.act(self.hits[i].1, toast);
        }
    }

    pub fn wheel(&mut self, delta: f32) {
        if !self.visible { return; }
        let rows = self.rows();
        self.chooser.wheel(self.bounds, &rows, delta);
    }

    pub fn search_rect(&self) -> Option<RectF> {
        if !self.visible || !self.chooser.searching() { return None; }
        self.hits.iter().find(|(_, a)| *a == Action::Search).map(|(r, _)| *r)
    }

    pub fn input(&mut self, ch: char) {
        if !self.visible || ch.is_control() || !self.chooser.searching() { return; }
        let rows = self.rows();
        self.chooser.input(&ch.to_string(), self.bounds, &rows);
    }

    pub fn key(&mut self, code: u16, shift: bool, toast: &mut String) {
        if !self.visible { return; }
        let rows = self.rows();
        if let Some(action) = self.chooser.key(code, shift, self.bounds, &rows) {
            self.act(action, toast);
        }
    }

    fn close(&mut self) {
        self.cancel_pointer();
        self.visible = false;
        self.progress.set_target(0.);
        if luma_ui::effective_motion_level() < 2 { self.progress.snap(0.); }
    }

    fn act(&mut self, action: Action, toast: &mut String) {
        if !self.visible { return; }
        let rows = self.rows();
        match action {
            Action::Close => {
                log("cancel");
                *toast = "打开方式演示已取消".into();
                self.close();
            }
            Action::Confirm(remember) => {
                let Some(id) = self.chooser.current(&rows) else { return };
                let Some(row) = rows.iter().find(|r| r.id == id) else { return };
                if remember && !row.can_remember { return; }
                if remember { self.default = id; }
                self.history.retain(|&v| v != id);
                self.history.insert(0, id);
                self.history.truncate(3);
                log(if remember { "always" } else { "once" });
                *toast = format!("仅演示 · {} · {}", row.name, if remember { "本次 Studio 会话默认" } else { "仅此一次" });
                self.close();
            }
            Action::Pick => {
                log("pick_sample");
                self.local = true;
                self.chooser = Chooser::default();
                self.chooser.more_loaded = true;
                let rows = self.rows();
                self.chooser.apply(Action::Select(LOCAL), self.bounds, &rows);
                self.chooser.message = Some("已模拟选择「示例文本阅读器」".into());
            }
            Action::Windows => {
                *toast = "仅演示，未打开 Windows 设置".into();
                self.close();
            }
            Action::Refresh => {
                self.chooser = Chooser::default();
                self.chooser.more_loaded = true;
            }
            other => {
                self.chooser.apply(other, self.bounds, &rows);
                self.chooser.message = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_open_with_uses_local_history_and_preview_only() {
        let mut demo = OpenWithDemo::default();
        demo.bounds = RectF::new(0., 0., 920., 660.);
        let mut text = String::new();
        demo.open(true);
        assert!(demo.rows().iter().all(|row| !row.used));
        demo.act(Action::Select(3), &mut text);
        demo.act(Action::Confirm(false), &mut text);
        assert_eq!(demo.default, 1);
        assert_eq!(demo.history, [3]);
        demo.open(false);
        demo.act(Action::Pick, &mut text);
        demo.act(Action::Confirm(true), &mut text);
        assert_eq!(demo.default, LOCAL);
        assert_eq!(demo.history[0], LOCAL);
        demo.open(false);
        assert_eq!(demo.chooser.current(&demo.rows()), Some(LOCAL));
        assert!(demo.rows().iter().any(|r| r.id == 1 && r.default));
        assert_eq!(OpenWithDemo::default().default, 1);
    }

    #[test]
    fn studio_open_with_searches_executable_alias_for_localized_name() {
        let mut demo = OpenWithDemo::default();
        demo.bounds = RectF::new(0., 0., 920., 660.);
        let mut text = String::new();
        demo.open(false);
        demo.act(Action::More, &mut text);
        for ch in "notepad.exe".chars() { demo.input(ch); }
        let rows = demo.rows();
        assert_eq!(demo.chooser.current(&rows), Some(1));
        assert_eq!(rows[demo.chooser.cursor].name, "记事本");
    }

    #[test]
    fn studio_open_with_rejects_lost_capture_and_filters_extra_rows() {
        let mut demo = OpenWithDemo::default();
        demo.bounds = RectF::new(0., 0., 920., 660.);
        let mut text = String::new();
        demo.open(false);
        demo.hits.push((RectF::new(0., 0., 110., 32.), Action::Confirm(true)));
        assert!(demo.press(8., 12.));
        demo.release(8., 12., false, &mut text);
        assert!(demo.visible);
        demo.act(Action::More, &mut text);
        demo.act(Action::Search, &mut text);
        demo.input('K');
        demo.input('a');
        demo.input('t');
        demo.input('e');
        assert_eq!(demo.chooser.current(&demo.rows()), Some(12));
        demo.act(Action::Grid(true), &mut text);
        assert!(demo.chooser.grid);
        assert_eq!(demo.chooser.current(&demo.rows()), Some(12));
        demo.key(0x1b, false, &mut text);
        assert!(!demo.visible);
    }
}
