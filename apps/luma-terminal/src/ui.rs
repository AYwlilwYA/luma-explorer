use crate::prefs::Prefs;
use crate::{
    clipboard,
    session::{Input, Session, Shell},
    terminal::{Point, Pointer, Terminal, char_input_bytes, key_bytes, mouse_bytes, paste_bytes},
};
use luma_ui::{
    LumaCanvas, LumaPalette, LumaTabBar, LumaTitleBar, RectF, Rgba, RippleLayer, RipplePool,
    TabBarHit, TabBarHitKind, TabIconKind, TextStyle, TitleBarButton,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};
mod confirm;
mod drag_capsule;
mod handoff;
mod overlays;
mod panes;
mod paste_dialog;
mod scrollbar;
mod settings;
mod tab_menu;
use panes::{Axis, Split};
mod render;
mod window;
pub use window::run;

const TOP: f32 = 56.;
const LEFT: f32 = 16.;
const FOOT: f32 = 32.;

const HEAD: f32 = 46.;

#[derive(Debug, Clone, Copy)]
struct SingleTabDrag {
    grab_screen: (i32, i32),
    win_origin: (i32, i32),
    moving: bool,
}

thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
struct App {
    prefs: Prefs,
    settings: Option<luma_ui::settings::TerminalSettings>,
    tab_menu: tab_menu::State,
    confirm: confirm::Confirm,
    approved: bool,
    synced_styles: HashMap<u64, crate::bridge::Style>,
    hwnd: HWND,
    surface: Option<render::Surface>,
    title: LumaTitleBar,
    tabs: LumaTabBar,
    single_tab_drag: Option<SingleTabDrag>,
    hits: Vec<TabBarHit>,
    terms: HashMap<u64, Terminal>,
    splits: HashMap<u64, Split>,
    resizing_pane: bool,
    cwd: PathBuf,
    scale: f32,
    w: f32,
    h: f32,
    font: f32,
    hovered: Option<(f32, f32)>,
    scrollbar: scrollbar::Scrollbar,
    selecting: bool,
    reporting: Option<Point>,
    menu: bool,
    profile_menu: luma_ui::LumaMenu,
    focus: bool,
    cursor: bool,
    blink: Instant,
    tick: Instant,
    fast_timer: bool,
    last_output: Instant,
    surrogate: Option<u16>,
    paste_dialog: paste_dialog::PasteDialog,
    pending: Option<String>,
    note: Option<(&'static str, Instant)>,
    ripples: RipplePool,
}

fn focused_id(tabs: &LumaTabBar, focused: bool) -> Option<u64> {
    tabs.tabs
        .get(tabs.active_idx)
        .filter(|_| focused)
        .map(|t| t.id)
}

// 只在焦点所属的会话变化时派发失焦和聚焦。
fn focus_change(old: Option<u64>, new: Option<u64>, mut emit: impl FnMut(u64, bool)) {
    if old == new {
        return;
    }
    if let Some(id) = old {
        emit(id, false);
    }
    if let Some(id) = new {
        emit(id, true);
    }
}

impl App {
    fn new(
        hwnd: HWND,
        shell: Shell,
        cwd: PathBuf,
        snapshot: Option<&handoff::Snapshot>,
    ) -> Result<Self> {
        let mut tabs = LumaTabBar::default();
        tabs.tabs.clear();
        tabs.active_idx = 0;
        let prefs = Prefs::load();
        prefs.apply();
        let mut app = Self {
            font: snapshot.map_or(prefs.font as f32, handoff::Snapshot::font),
            prefs,
            settings: None,
            tab_menu: Default::default(),
            confirm: Default::default(),
            approved: false,
            synced_styles: HashMap::new(),
            hwnd,
            surface: None,
            title: LumaTitleBar::new("", ">_").with_terminal_emblem(),
            tabs,
            single_tab_drag: None,
            hits: vec![],
            terms: HashMap::new(),
            splits: HashMap::new(),
            resizing_pane: false,
            cwd,
            scale: 1.,
            w: 0.,
            h: 0.,

            hovered: None,
            scrollbar: Default::default(),
            selecting: false,
            reporting: None,
            menu: false,
            profile_menu: Default::default(),
            focus: false,
            cursor: true,
            blink: Instant::now(),
            tick: Instant::now(),
            fast_timer: true,
            last_output: Instant::now(),
            surrogate: None,
            paste_dialog: Default::default(),
            pending: None,
            note: None,
            ripples: RipplePool::default(),
        };
        app.resize()?;
        let _ = std::thread::Builder::new().name("terminal-fonts".into())
            .spawn(luma_ui::terminal_fonts::families);
        if let Some(snapshot) = snapshot {
            app.attach_layout(snapshot)?;
        } else {
            let restored = crate::bridge::restore_shells();
            if restored.is_empty() {
                app.add(shell);
            } else {
                for (shell, (title, color)) in restored {
                    app.add(shell);
                    app.tab_menu.set_style(app.tab_id(), title, color);
                }
            }
        }
        app.sync_labels();
        Ok(app)
    }
    fn header(&self) -> RectF {
        RectF::new(0., 0., self.w, HEAD)
    }
    fn profile(&self) -> RectF {
        RectF::new(self.w - 162., 7., 30., 32.)
    }
    fn strip(&self) -> RectF {
        let r = self.title.layout(self.header()).center_slot;
        RectF::new(r.x, 3., r.w - 34., HEAD - 3.)
    }
    fn dx(&self) -> f32 {
        (self.surface.as_ref().map_or(self.font * 0.6, |s| s.advance) * self.scale).round() / self.scale
    }
    fn dy(&self) -> f32 {
        (self.font * 1.4 * self.scale).round() / self.scale
    }
    fn grid(&self) -> Point {
        self.grid_for(self.active_rect())
    }
    fn pos(&self, x: f32, y: f32) -> Point {
        let pane = self.active_rect();
        let (rows, cols) = self.grid_for(pane);
        (
            (((y - pane.y - (TOP - HEAD)) / self.dy()) as u16).min(rows - 1),
            (((x - pane.x - LEFT) / self.dx()) as u16).min(cols - 1),
        )
    }
    fn active(&self) -> &Terminal {
        &self.terms[&self.id()]
    }
    fn active_mut(&mut self) -> &mut Terminal {
        let id = self.id();
        self.terms.get_mut(&id).unwrap()
    }
    fn add(&mut self, shell: Shell) {
        self.cancel_gesture();
        let old = self.focused();
        let previous = self.tabs.active_idx;
        let i = self
            .tabs
            .add_tab(shell.title(), TabIconKind::Code, !self.terms.is_empty());
        let term = Terminal::open(shell, &self.cwd, self.grid());
        if term.session.is_none() && i != 0 {
            self.tabs.close_tab(i);
            self.tabs.select(previous);
            self.notice("新标签启动失败，请检查会话数量");
            return;
        }
        self.terms.insert(self.tabs.tabs[i].id, term);
        self.after_activation(old);
    }
    fn activate(&mut self, i: usize) {
        self.cancel_gesture();
        let old = self.focused();
        self.tabs.select(i);
        self.after_activation(old);
    }
    fn update_focus(&self, old: Option<u64>) {
        focus_change(old, self.focused(), |id, on| {
            if let Some(t) = self.terms.get(&id) {
                t.focus(on);
            }
        });
    }
    fn window_focus(&mut self, focused: bool) {
        let old = self.focused();
        self.focus = focused;
        self.update_focus(old);
    }
    fn after_activation(&mut self, old: Option<u64>) {
        self.resize_visible();
        self.cursor = true;
        self.blink = Instant::now();
        self.update_focus(old);
        for (id, _) in self.panes() {
            if let Some(term) = self.terms.get_mut(&id) {
                term.activity = false;
            }
        }
        self.reporting = None;
        self.selecting = false;
        self.dismiss_paste();
        self.menu = false;
        self.surrogate = None;
        self.note = None;
        self.show_active();
    }
    fn show_active(&mut self) {
        let strip = self.strip().w - 4.;
        let layout = self.tabs.sync_layout(strip);
        let width = (strip - 36.).max(120.);
        let left = (layout.tab_width + layout.tab_gap) * self.tabs.active_idx as f32;
        self.tabs.scroll_x = self
            .tabs
            .scroll_x
            .min(left)
            .max(left + layout.tab_width - width)
            .clamp(0., layout.max_scroll_x);
    }
    fn remove_tab(&mut self, i: usize) {
        self.cancel_gesture();
        if i >= self.tabs.tabs.len() {
            return;
        }
        if self.tabs.tabs.len() == 1 {
            self.command(SC_CLOSE);
            return;
        }
        let old = self.focused();
        let removed = self.tabs.tabs[i].id;
        self.tabs.close_tab(i);
        self.after_activation(old);
        self.drop_pair(removed);
        self.hits.clear();
    }
    fn command(&self, cmd: u32) {
        unsafe {
            let _ = PostMessageW(
                Some(self.hwnd),
                WM_SYSCOMMAND,
                WPARAM(cmd as usize),
                LPARAM(0),
            );
        }
    }
    fn resize(&mut self) -> Result<()> {
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut rect)?;
            self.scale = GetDpiForWindow(self.hwnd).max(96) as f32 / 96.;
            self.title.maximized = IsZoomed(self.hwnd).as_bool();
        }
        let (w, h) = (rect.right.max(1) as u32, rect.bottom.max(1) as u32);
        self.w = w as f32 / self.scale;
        self.h = h as f32 / self.scale;
        self.resize_settings();
        self.hits.clear();
        let dpi = self.scale * 96.;
        if let Some(s) = &self.surface {
            s.canvas.resize(w, h, dpi);
        } else {
            self.surface = Some(render::Surface::new(self.hwnd, w, h, dpi, self.font, &self.prefs.font_family)?);
        }
        // 后台标签在切回时同步尺寸。
        self.resize_visible();
        self.show_active();
        Ok(())
    }
    fn zoom(&mut self, delta: f32) {
        self.font = if delta == 0. {
            self.prefs.font as f32
        } else {
            (self.font + delta).clamp(10., 34.)
        };
        self.surface = None;
        let _ = self.resize();
    }
    fn notice(&mut self, text: &'static str) {
        self.note = Some((text, Instant::now()));
    }
    fn send(&mut self, bytes: &[u8]) {
        self.send_input(Input::Raw, bytes)
    }
    fn send_input(&mut self, kind: Input, bytes: &[u8]) {
        self.cursor = true;
        self.blink = Instant::now();
        if !self.active_mut().input(kind, bytes) && self.active().session.is_some() {
            self.notice("输入队列已满，请稍后重试");
        }
    }
    fn copy(&mut self) {
        let text = self.active().selected();
        if text.is_empty() {
            self.notice("请先拖选要复制的文字");
        } else if clipboard::copy(self.hwnd, &text) {
            self.active_mut().selection = None;
            self.notice("已复制选中文本");
        } else {
            self.notice("无法写入剪贴板");
        }
    }
    fn paste(&mut self, text: &str) {
        self.send(&paste_bytes(
            text,
            self.active().parser.screen().bracketed_paste(),
        ));
    }
    fn request_paste(&mut self) {
        self.request_paste_with_passthrough(false);
    }
    fn request_paste_with_passthrough(&mut self, passthrough_ctrl_v_on_image: bool) {
        if self.active().session.is_none() {
            return;
        }
        match clipboard::read_detailed(self.hwnd, self.active().shell) {
            clipboard::ReadResult::Text(text)
                if self.prefs.confirm_paste && text.contains(['\r', '\n']) =>
            {
                self.open_paste(text)
            }
            clipboard::ReadResult::Text(text) => self.paste(&text),
            clipboard::ReadResult::ImageOnly => {
                if passthrough_ctrl_v_on_image {
                    self.send(b"\x16");
                }
            }
            clipboard::ReadResult::TooLarge => self.notice("剪贴板文本超过 4 MiB 上限"),
            clipboard::ReadResult::Empty => self.notice("剪贴板中没有可粘贴的文本或文件路径"),
            clipboard::ReadResult::Unavailable => self.notice("剪贴板暂时不可用，请重试"),
            clipboard::ReadResult::InvalidFiles => self.notice("剪贴板中的文件路径无效"),
        }
    }
    fn key(&mut self, vk: u32, repeated: bool) -> bool {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let (raw_ctrl, shift, raw_alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
        // AltGr on Windows reports VK_LCONTROL + VK_RMENU simultaneously; never trigger Ctrl/Alt shortcuts.
        let altgr = raw_ctrl && raw_alt && down(VK_RMENU);
        let ctrl = raw_ctrl && !altgr;
        let alt = raw_alt && !altgr;
        if self.approved {
            return true;
        }
        if self.confirm.target.is_some() {
            self.confirm_key(vk, repeated);
            return true;
        }
        if self.tab_overlay() {
            let translate = self.tab_translate(vk, ctrl);
            self.tab_key(vk, ctrl, shift);
            return !translate;
        }
        if !repeated && ctrl && !alt && vk == 0xbc && self.settings.as_ref().is_some_and(|s| s.leaving()) {
            self.open_settings();
            return true;
        }
        if self.settings.is_some() {
            self.settings_key(vk, ctrl, shift);
            return true;
        }
        if vk == 27 && self.gesturing() {
            self.cancel_gesture();
            return true;
        }
        if self.pending.is_some() {
            self.paste_key(vk, repeated);
            return true;
        }
        if self.menu {
            if matches!(vk,13|27|35|36|38|40) {
                let choice=self.profile_menu.dropdown_key(vk as u16,repeated);
                self.menu=self.profile_menu.open;
                if let Some(i)=choice.and_then(|v|v.parse().ok()){ self.menu_action(i); }
                return true;
            }
            self.menu = false;
            if vk == 27 {
                return true;
            }
        }
        if repeated && ctrl && shift && matches!(vk, 0x54 | 0x44 | 0x57 | 0x74 | 0x4e | 0x52) {
            return true;
        }
        let idx = self.tabs.active_idx;
        let n = self.tabs.tabs.len();
        match vk {
            0xbc if ctrl && !alt => self.open_settings(),
            0x52 if ctrl && shift => self.rename_tab(idx),
            0x4e if ctrl && shift => self.new_window(),
            0x79 if shift => self.context_tab(idx),
            0x54 if ctrl && shift => self.add(Shell::PowerShell),
            0x44 if ctrl && shift => self.add(Shell::Cmd),
            0x57 if ctrl && shift => self.close_pane(),
            0x74 if ctrl && shift => self.reopen(),
            0xbb | 0x6b if alt && shift => self.split(Axis::Columns),
            0xbd | 0x6d if alt && shift => self.split(Axis::Rows),
            0x25..=0x28 if alt && !shift && !ctrl && self.focus_direction(vk) => {}
            0x43 if ctrl && !alt && (shift || self.active().selection.is_some()) => self.copy(),
            0x56 if ctrl && !alt => self.request_paste_with_passthrough(!shift),
            0x2d if shift && !ctrl && !alt => self.request_paste(),
            0x2d if ctrl && !alt => self.copy(),
            0x2d if !alt && self.active().local_editing() => {
                if !repeated {
                    self.send_input(Input::Insert, b"\x1b[2~");
                }
            }
            0x09 if ctrl && !alt => self.activate(if shift {
                (idx + n - 1) % n
            } else {
                (idx + 1) % n
            }),
            0x31..=0x39 if ctrl && !alt => self.activate((vk as usize - 0x31).min(n - 1)),
            0xbb | 0x6b if ctrl && !alt => self.zoom(1.),
            0xbd | 0x6d if ctrl && !alt => self.zoom(-1.),
            0x30 if ctrl && !alt => self.zoom(0.),
            0x21 | 0x22 if shift && !ctrl && !alt => {
                let jump = self.grid().0 as i32 - 1;
                self.active_mut()
                    .scroll(if vk == 0x21 { jump } else { -jump });
            }
            0x0d if self.active().session.is_none() => {
                let t = Terminal::open(self.active().shell, &self.cwd, self.grid());
                self.terms.insert(self.id(), t);
            }
            27 if self.active().selection.is_some() => self.active_mut().selection = None,
            _ => {
                if let Some(bytes) = key_bytes(
                    vk,
                    self.active().parser.screen().application_cursor(),
                    shift,
                    ctrl,
                    alt,
                ) {
                    self.send(&bytes);
                } else {
                    return false;
                }
            }
        }
        true
    }
    fn character(&mut self, c: u16, alt: bool) {
        if self.approved || self.confirm.target.is_some() || self.settings.is_some() {
            return;
        }
        if self.tab_overlay() {
            if !alt {
                self.tab_char(c);
            }
            return;
        }
        if self.pending.is_some() {
            return;
        }
        if (0xd800..=0xdbff).contains(&c) {
            self.surrogate = Some(c);
            return;
        }
        let text = if let Some(hi) = self.surrogate.take() {
            String::from_utf16_lossy(&[hi, c])
        } else {
            String::from_utf16_lossy(&[c])
        };
        let bytes = char_input_bytes(&text, alt);
        let kind = if !alt && self.active().local_editing() && !text.chars().any(char::is_control) {
            Input::Typed
        } else {
            Input::Raw
        };
        self.send_input(kind, &bytes);
    }
    fn tab_hit_at(&self, x: f32, y: f32) -> Option<TabBarHit> {
        if !self.strip().contains(x, y) {
            return None;
        }
        self.hits
            .iter()
            .filter(|h| h.rect.contains(x, y))
            .min_by_key(|h| match h.kind {
                TabBarHitKind::NewTab => 0,
                TabBarHitKind::Close(_) => 1,
                _ => 2,
            })
            .copied()
    }
    fn tab_at(&self, x: f32, y: f32) -> Option<TabBarHitKind> {
        self.tab_hit_at(x, y).map(|h| h.kind)
    }
    fn report_pointer(&mut self, event: Pointer, at: Point) -> bool {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        if self.reporting.is_none() && down(VK_SHIFT) {
            return false;
        }
        let mods = 4 * u8::from(down(VK_SHIFT)) + 8 * u8::from(down(VK_MENU)) + 16 * u8::from(down(VK_CONTROL));
        if let Some(bytes) = mouse_bytes(self.active().parser.screen(), event, at, mods) {
            self.send(&bytes);
            true
        } else {
            false
        }
    }
    fn wheel(&mut self, delta: i32, x: f32, y: f32, shift: bool) {
        if delta == 0 || self.pending.is_some() || self.gesturing() || self.menu {
            return;
        }
        if !self.active_rect().contains(x, y) {
            if let Some((id, _)) = self
                .panes()
                .into_iter()
                .find(|(_, r)| r.w > 0. && r.contains(x, y))
                && let Some(other) = self.terms.get_mut(&id)
            {
                let _ = other.wheel(delta, (0, 0), true, 0);
            }
            return;
        }
        let at = self.pos(x, y);
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let mods = 8 * u8::from(down(VK_MENU));
        if let Some(bytes) = self.active_mut().wheel(delta, at, shift || down(VK_SHIFT), mods) {
            self.send(&bytes);
        }
    }
    fn trigger_click_ripple(&mut self, x: f32, y: f32) {
        let mut chrome: Option<(RectF, f32)> = None;
        if self.confirm.target.is_none() && self.pending.is_none() {
            if let Some(button) = self.title.hit_test(self.header(), x, y) {
                let lay = self.title.layout(self.header());
                let rect = match button {
                    TitleBarButton::Minimize => lay.minimize_rect,
                    TitleBarButton::MaximizeRestore => lay.maximize_rect,
                    TitleBarButton::Close => lay.close_rect,
                };
                chrome = Some((rect, 0.0));
            } else if !self.tab_overlay() && self.settings.is_none() {
                if self.profile().contains(x, y) {
                    chrome = Some((self.profile(), 7.0));
                } else if self.menu {
                    if let Some(row)=self.profile_menu.command_row_at(x,y) {
                        chrome = Some((row, 6.0));
                    }
                } else if let Some(hit) = self.tab_hit_at(x, y) {
                    let radius = match hit.kind {
                        TabBarHitKind::NewTab => 6.0,
                        TabBarHitKind::Close(_) => 4.0,
                        TabBarHitKind::Select(_) => 8.0,
                    };
                    chrome = Some((hit.rect, radius));
                }
            }
        }
        if let Some((rect, radius)) = chrome {
            self.ripples.trigger_layered(
                x,
                y,
                rect.w.hypot(rect.h),
                RippleLayer::Top,
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                radius,
            );
        } else {
            self.ripples.trigger_layered(
                x,
                y,
                140.0,
                RippleLayer::Base,
                0.0,
                0.0,
                self.w,
                self.h,
                0.0,
            );
        }
        if !self.fast_timer
            && self.ripples.is_animating()
            && unsafe { SetTimer(Some(self.hwnd), 1, 10, None) } != 0
        {
            self.fast_timer = true;
        }
    }
    fn click(&mut self, x: f32, y: f32) {
        if self.approved {
            return;
        }
        if !self.tab_overlay() {
            self.trigger_click_ripple(x, y);
        }
        if self.confirm.target.is_some() {
            self.confirm_click(x, y);
            return;
        }
        if self.pending.is_some() {
            self.paste_press(x, y);
            return;
        }
        if let Some(button) = self.title.hit_test(self.header(), x, y) {
            self.command(match button {
                TitleBarButton::Close => SC_CLOSE,
                TitleBarButton::Minimize => SC_MINIMIZE,
                TitleBarButton::MaximizeRestore if self.title.maximized => SC_RESTORE,
                _ => SC_MAXIMIZE,
            });
            return;
        }
        if self.tab_overlay() {
            self.tab_click(x, y);
            return;
        }
        if self.settings.is_some() {
            self.settings_press(x, y);
            return;
        }
        if self.profile().contains(x, y) {
            self.menu = !self.menu;
            if self.menu {self.open_profile_menu();}else{self.profile_menu.close();}
            return;
        }
        if self.menu {
            let hit=self.profile_menu.handle_click(x,y);
            self.menu=self.profile_menu.open;
            if let luma_ui::MenuClickResult::Action(id)=hit && let Ok(i)=id.parse(){self.menu_action(i);}
            return;
        }
        match self.tab_at(x, y) {
            Some(TabBarHitKind::Close(i)) => self.close(i),
            Some(TabBarHitKind::NewTab) => self.add(self.active().shell),
            Some(TabBarHitKind::Select(i)) if i < self.tabs.tabs.len() => {
                self.cancel_gesture();
                let old = self.focused();
                let drag = self.tabs.on_pointer_down(x, y);
                if !drag || self.tabs.active_idx != i {
                    self.tabs.on_pointer_up();
                    self.tabs.select(i);
                } else {
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                    if self.tabs.tabs.len() == 1 {
                        let mut pt = POINT::default();
                        let mut wr = RECT::default();
                        if unsafe {
                            GetCursorPos(&mut pt).is_ok()
                                && GetWindowRect(self.hwnd, &mut wr).is_ok()
                        } {
                            self.single_tab_drag = Some(SingleTabDrag {
                                grab_screen: (pt.x, pt.y),
                                win_origin: (wr.left, wr.top),
                                moving: false,
                            });
                        }
                    } else {
                        self.single_tab_drag = None;
                    }
                }
                self.after_activation(old);
            }
            _ if y >= HEAD && y < self.h - FOOT => {
                if !self.click_pane(x, y) || self.start_scroll(x, y) {
                    return;
                }
                let pos = self.pos(x, y);
                if self.report_pointer(Pointer::Down, pos) {
                    self.reporting = Some(pos);
                } else if crate::terminal::local_selection(self.active().parser.screen(),unsafe{GetKeyState(VK_SHIFT.0 as i32)<0}){
                    self.active_mut().selection = Some((pos, pos));
                    self.selecting = true;
                } else {
                    self.active_mut().selection=None;
                    return;
                }
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
            }
            _ => {}
        }
    }
    fn right_click(&mut self, x: f32, y: f32) {
        if self.approved || self.gesturing() {
            return;
        }
        if self.rename_point().is_some() {
            self.tab_right_click(x, y);
            return;
        }
        let dismiss = self.menu || self.tab_overlay();
        self.menu = false;
        if let Some(TabBarHitKind::Select(i) | TabBarHitKind::Close(i)) = self.tab_at(x, y) {
            self.open_tab_menu(i, x, y);
            return;
        }
        if dismiss {
            self.dismiss_tabs();
            return;
        }
        if !self
            .panes()
            .iter()
            .any(|(_, r)| r.w > 0. && r.contains(x, y))
        {
            return;
        }
        if !self.click_pane(x, y) {
            return;
        }
        if self.active().selection.is_some() {
            self.copy();
        } else {
            self.request_paste();
        }
    }
    fn mouse_move(&mut self, x: f32, y: f32) {
        if self.menu {self.profile_menu.update_hover(x,y);}
        let prev = self.hovered.replace((x, y));
        if self.scrollbar.dragging() {
            self.drag_scroll(y);
            return;
        }
        if self.resizing_pane {
            self.drag_divider(x, y);
            return;
        }
        if let Some(last) = self.reporting {
            let pos = self.pos(x, y);
            if pos != last {
                self.report_pointer(Pointer::Drag, pos);
                self.reporting = Some(pos);
            }
            return;
        }
        if !self.selecting
            && !self.menu
            && self.pending.is_none()
            && self.tabs.dragging_idx.is_none()
            && self.active_rect().contains(x, y)
            && self.active().selection.is_none()
            && self.active().parser.screen().mouse_protocol_mode()
                == vt100::MouseProtocolMode::AnyMotion
        {
            let pos = self.pos(x, y);
            if prev.is_none_or(|(x, y)| self.pos(x, y) != pos) {
                self.report_pointer(Pointer::Move, pos);
            }
        }
        if self.selecting {
            let pos = self.pos(x, y);
            if let Some(s) = &mut self.active_mut().selection {
                s.1 = pos;
            }
        } else {
            self.tabs.on_pointer_move(x, y);
            if self.tabs.tabs.len() == 1
                && self.tabs.dragging_idx.is_some()
                && let Some(mut drag) = self.single_tab_drag
            {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    let thresh = (6.0 * self.scale).round().max(4.0) as i32;
                    let dx = pt.x - drag.grab_screen.0;
                    let dy = pt.y - drag.grab_screen.1;
                    if !drag.moving && (dx.abs() >= thresh || dy.abs() >= thresh) {
                        drag.moving = true;
                        if unsafe { IsZoomed(self.hwnd).as_bool() } {
                            unsafe {
                                let _ = ShowWindow(self.hwnd, SW_RESTORE);
                            }
                            let mut wr = RECT::default();
                            if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_ok() {
                                let win_w = (wr.right - wr.left).max(200);
                                drag.win_origin = (
                                    pt.x - (win_w / 3).min(240),
                                    pt.y - (HEAD * self.scale * 0.5).round() as i32,
                                );
                                drag.grab_screen = (pt.x, pt.y);
                            }
                        }
                    }
                    self.single_tab_drag = Some(drag);
                    if drag.moving {
                        let new_x = drag.win_origin.0 + (pt.x - drag.grab_screen.0);
                        let new_y = drag.win_origin.1 + (pt.y - drag.grab_screen.1);
                        unsafe {
                            let _ = SetWindowPos(
                                self.hwnd,
                                None,
                                new_x,
                                new_y,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        if crate::merge::find_merge_target_window(self.hwnd, pt.x, pt.y)
                            .is_some()
                            && let Some(tab) = self.tabs.tabs.first()
                        {
                            let label = format!(">_  {}  ·  松开合并到窗口", tab.title);
                            drag_capsule::update(&label);
                        } else {
                            drag_capsule::hide();
                        }
                    } else {
                        drag_capsule::hide();
                    }
                }
            } else if self.tabs.drag_detached
                && let Some(idx) = self.tabs.dragging_idx
                && let Some(tab) = self.tabs.tabs.get(idx)
            {
                let mut pt = POINT::default();
                let over_target = unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && crate::merge::find_merge_target_window(self.hwnd, pt.x, pt.y).is_some();
                let label = if over_target {
                    format!(">_  {}  ·  松开合并到窗口", tab.title)
                } else {
                    format!(">_  {}  ·  松开独立窗口", tab.title)
                };
                drag_capsule::update(&label);
            } else {
                drag_capsule::hide();
            }
        }
    }
    fn gesturing(&self) -> bool {
        self.scrollbar.dragging()
            || self.resizing_pane
            || self.selecting
            || self.reporting.is_some()
            || self.tabs.dragging_idx.is_some()
            || self.single_tab_drag.is_some()
    }
    fn cancel_gesture(&mut self) {
        if !self.gesturing() {
            return;
        }
        self.release(false);
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
    fn merge_tab_to_window(&mut self, idx: usize, target_hwnd: HWND) -> bool {
        if idx >= self.tabs.tabs.len() {
            return false;
        }
        let tab_id = self.tabs.tabs[idx].id;
        let primary_term = self.terms.get(&tab_id);
        let primary_shell = primary_term.map_or(Shell::PowerShell, |t| t.shell);
        let primary_bridge = primary_term
            .and_then(|t| t.session.as_ref())
            .and_then(Session::bridge_id);
        let mut pane_ids = vec![tab_id];
        let mut bridge_ids = Vec::new();
        if let Some(bid) = primary_bridge {
            bridge_ids.push(bid);
        }
        let split_info = self.splits.get(&tab_id).copied().map(|sp| {
            pane_ids.push(sp.other);
            let other_term = self.terms.get(&sp.other);
            let other_shell = other_term.map_or(primary_shell, |t| t.shell);
            let other_bridge = other_term
                .and_then(|t| t.session.as_ref())
                .and_then(Session::bridge_id);
            if let Some(bid) = other_bridge {
                bridge_ids.push(bid);
            }
            crate::merge::MergeSplitInfo {
                other: crate::merge::MergePaneInfo {
                    bridge_id: other_bridge,
                    cmd: other_shell == Shell::Cmd,
                },
                rows: sp.axis == Axis::Rows,
                ratio: sp.ratio,
                second: sp.second,
            }
        });
        let (title, color) = self.tab_menu.get_style(tab_id);
        let payload = crate::merge::MergeTabPayload {
            host_id: crate::merge::current_host_id(),
            primary: crate::merge::MergePaneInfo {
                bridge_id: primary_bridge,
                cmd: primary_shell == Shell::Cmd,
            },
            split: split_info,
            cwd: self.cwd.clone(),
            title,
            color,
        };
        let result = crate::merge::send_merge_tab(target_hwnd, &payload);
        if result == crate::merge::MERGE_RESULT_FAILED {
            return false;
        }
        let live_claimed = result == crate::merge::MERGE_RESULT_CLAIMED;
        if live_claimed && !bridge_ids.is_empty() {
            crate::bridge::release_sessions(&bridge_ids);
        }
        if self.tabs.tabs.len() == 1 {
            if live_claimed {
                // Detach local ports BEFORE window destruction so closing this window
                // does NOT terminate the live PTY sessions now owned by the target window.
                for id in &pane_ids {
                    if let Some(term) = self.terms.get_mut(id)
                        && let Some(sess) = term.session.take()
                    {
                        sess.detach();
                    }
                }
            }
            self.approved = true;
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return true;
        }
        let old = self.focused();
        if live_claimed {
            for id in &pane_ids {
                if let Some(term) = self.terms.remove(id)
                    && let Some(sess) = &term.session
                {
                    sess.detach();
                }
                self.synced_styles.remove(id);
            }
            self.splits.remove(&tab_id);
            self.tabs.tabs.remove(idx);
            if self.tabs.active_idx >= self.tabs.tabs.len() {
                self.tabs.active_idx = self.tabs.tabs.len().saturating_sub(1);
            } else if idx < self.tabs.active_idx {
                self.tabs.active_idx = self.tabs.active_idx.saturating_sub(1);
            }
            self.after_activation(old);
            self.hits.clear();
        } else {
            self.remove_tab(idx);
        }
        true
    }

    pub(super) fn merge_incoming_tab(
        &mut self,
        payload: crate::merge::MergeTabPayload,
    ) -> isize {
        if self.approved || self.confirm.target.is_some() {
            return crate::merge::MERGE_RESULT_FAILED;
        }
        self.cancel_gesture();
        self.menu = false;
        self.dismiss_tabs();
        let old = self.focused();
        let previous = self.tabs.active_idx;
        let same_host =
            payload.host_id != 0 && payload.host_id == crate::merge::current_host_id();
        let cwd = if payload.cwd.is_dir() {
            payload.cwd
        } else {
            self.cwd.clone()
        };
        let primary_shell = if payload.primary.cmd {
            Shell::Cmd
        } else {
            Shell::PowerShell
        };
        let grid = self.grid();
        let mut claimed = false;
        let primary_term = if same_host
            && let Some(bid) = payload.primary.bridge_id
            && let Some(term) = Terminal::attach_bridge(bid, primary_shell, &cwd, grid)
        {
            claimed = true;
            term
        } else {
            Terminal::open(primary_shell, &cwd, grid)
        };
        if primary_term.session.is_none() {
            self.notice("合并标签页失败，请检查会话数量");
            return crate::merge::MERGE_RESULT_FAILED;
        }
        let i = self.tabs.add_tab(
            payload
                .title
                .as_deref()
                .unwrap_or_else(|| primary_shell.title()),
            TabIconKind::Code,
            !self.terms.is_empty(),
        );
        let tab_id = self.tabs.tabs[i].id;
        self.terms.insert(tab_id, primary_term);
        self.tab_menu.set_style(tab_id, payload.title, payload.color);

        if let Some(sp) = payload.split {
            let other_shell = if sp.other.cmd {
                Shell::Cmd
            } else {
                Shell::PowerShell
            };
            let other_term = if same_host
                && let Some(bid) = sp.other.bridge_id
                && let Some(term) = Terminal::attach_bridge(bid, other_shell, &cwd, grid)
            {
                claimed = true;
                term
            } else {
                Terminal::open(other_shell, &cwd, grid)
            };
            if other_term.session.is_some() {
                let other_id = self.tabs.next_id;
                self.tabs.next_id += 1;
                self.terms.insert(other_id, other_term);
                self.splits.insert(
                    tab_id,
                    Split {
                        other: other_id,
                        axis: if sp.rows { Axis::Rows } else { Axis::Columns },
                        ratio: sp.ratio.clamp(0.1, 0.9),
                        second: sp.second,
                    },
                );
            }
        }

        if self.tabs.tabs.len() <= previous {
            self.tabs.select(i);
        }
        self.after_activation(old);
        self.sync_titles();
        self.hits.clear();
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
        if claimed {
            crate::merge::MERGE_RESULT_CLAIMED
        } else {
            crate::merge::MERGE_RESULT_FALLBACK
        }
    }

    fn detach_tab_to_new_process(&mut self, idx: usize) -> bool {
        if self.tabs.tabs.len() <= 1 || idx >= self.tabs.tabs.len() {
            return false;
        }
        let tab_id = self.tabs.tabs[idx].id;
        let mut pane_ids = vec![tab_id];
        if let Some(sp) = self.splits.get(&tab_id) {
            pane_ids.push(sp.other);
        }
        let bridge_ids: Vec<u64> = pane_ids
            .iter()
            .filter_map(|id| self.terms.get(id).and_then(|t| t.session.as_ref()).and_then(Session::bridge_id))
            .collect();
        let mut pt = POINT::default();
        let pos = unsafe { GetCursorPos(&mut pt) }
            .ok()
            .map(|()| (pt.x - 160, pt.y - 20));
        if !bridge_ids.is_empty() && crate::bridge::detach_sessions(&bridge_ids, pos) {
            // Detach ports locally BEFORE dropping Terminal so Drop does NOT send CLOSE
            // and the live ConPTY process (e.g. coding Agent) keeps running uninterrupted
            // in the new independent window with full replay history and zero close prompt.
            for id in &pane_ids {
                if let Some(term) = self.terms.remove(id) {
                    if let Some(sess) = &term.session {
                        sess.detach();
                    }
                }
                self.synced_styles.remove(id);
            }
            self.splits.remove(&tab_id);
            self.tabs.tabs.remove(idx);
            if self.tabs.active_idx >= self.tabs.tabs.len() {
                self.tabs.active_idx = self.tabs.tabs.len().saturating_sub(1);
            } else if idx < self.tabs.active_idx {
                self.tabs.active_idx = self.tabs.active_idx.saturating_sub(1);
            }
            self.show_active();
            return true;
        }
        // Fallback only if session had no live bridge (e.g. already-exited tab)
        let shell = self
            .terms
            .get(&tab_id)
            .map(|t| t.shell)
            .unwrap_or(Shell::PowerShell);
        match crate::commands::launch_window_at(Some(shell == Shell::Cmd), &self.cwd, pos) {
            Ok(()) => {
                self.close(idx);
                true
            }
            Err(error) => {
                tracing::warn!(%error, "标签页拖出独立进程启动失败");
                self.notice("启动新窗口失败");
                false
            }
        }
    }
    fn release(&mut self, commit_detach: bool) {
        drag_capsule::hide();
        self.end_scroll();
        self.resizing_pane = false;
        if let Some(pos) = self.reporting {
            self.report_pointer(Pointer::Up, pos);
            self.reporting = None;
        }
        if self.selecting && self.active().selection.is_some_and(|(a, b)| a == b) {
            self.active_mut().selection = None;
        }
        self.selecting = false;
        if let Some(single_drag) = self.single_tab_drag.take() {
            self.tabs.on_pointer_up();
            if commit_detach && single_drag.moving {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && let Some(target) =
                        crate::merge::find_merge_target_window(self.hwnd, pt.x, pt.y)
                    && self.merge_tab_to_window(0, target)
                {
                    return;
                }
            }
            self.show_active();
            return;
        }
        if commit_detach
            && let Some(detach_idx) = self.tabs.take_detached_on_pointer_up()
        {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok()
                && let Some(target) =
                    crate::merge::find_merge_target_window(self.hwnd, pt.x, pt.y)
                && self.merge_tab_to_window(detach_idx, target)
            {
                return;
            }
            if !self.detach_tab_to_new_process(detach_idx) {
                self.show_active();
            }
            return;
        }
        if self.tabs.on_pointer_up() {
            self.show_active();
        }
    }
    fn poll(&mut self) -> bool {
        let dt = self.tick.elapsed().as_secs_f32().min(0.1);
        self.tick = Instant::now();
        let mut dirty = self.tabs.tick(dt);
        let ripples_ticked = self.ripples.tick(dt);
        let ripples_anim = self.ripples.is_animating();
        dirty |= ripples_ticked || ripples_anim;
        if crate::bridge::switch_failed() {
            self.notice("界面切换失败，已保留当前窗口");
            dirty = true;
        }
        dirty |= self.tab_menu.tick(dt);
        if !self.menu && self.profile_menu.open {self.profile_menu.close();}
        dirty |= self.profile_menu.tick(dt);
        let settings_changed = self.settings.as_mut().is_some_and(|s| s.tick(dt));
        if self.settings.as_ref().is_some_and(|s| s.finished()) {
            self.settings = None;
            dirty = true;
        }
        let paste_changed = self.tick_paste(dt) | self.tick_close(dt);
        let scrolling = self.tick_scrollbar(dt) || settings_changed || paste_changed;
        dirty |= scrolling;
        let panes = self.panes();
        let count = if panes[1].1.w > 0. { 2 } else { 1 };
        let bg = self.terms.len().saturating_sub(count).max(1) as u64;
        let single_inbound = self.terms.len() == 1 && crate::delegation::show_mode().is_some();
        for (id, term) in &mut self.terms {
            let inbound = single_inbound
                && term
                    .session
                    .as_ref()
                    .is_some_and(|s| s.bridge_id() == Some(1));
            let visible = *id == panes[0].0 || *id == panes[1].0;
            let budget = if visible { 1100 } else { 1800 / bg };
            let had_output = term.activity;
            let updated = term.poll_for(Duration::from_micros(budget));
            if inbound && term.started && term.session.is_none() && !term.problem {
                let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            if updated {
                self.last_output = self.tick;
                dirty |= (visible && self.settings.is_none())
                    || (!visible && !had_output && term.activity);
            }
        }
        dirty |= self.sync_titles();
        if self
            .note
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(2))
        {
            self.note = None;
            dirty = true;
        }
        if self.focus
            && self.settings.is_none()
            && self.prefs.blink
            && self.active().session.is_some()
            && !self.active().parser.screen().hide_cursor()
            && self.blink.elapsed() > Duration::from_millis(540)
        {
            self.cursor = !self.cursor;
            self.blink = Instant::now();
            dirty = true;
        }
        // 持续输出和标签动画用较短周期，空闲时减少唤醒。
        let fast = scrolling
            || self.tabs.is_animating()
            || self.profile_menu.is_animating() || self.profile_menu.open!=self.menu
            || self.tab_menu.is_animating()
            || ripples_anim
            || self.last_output.elapsed() < Duration::from_millis(160);
        if fast != self.fast_timer
            && unsafe { SetTimer(Some(self.hwnd), 1, if fast { 10 } else { 32 }, None) } != 0
        {
            self.fast_timer = fast;
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tab_drag_release_remains_idempotent_after_reorder() {
        let mut tabs = LumaTabBar::default();
        let i = tabs.add_tab("A", TabIconKind::Code, false);
        let original = tabs.tabs[i].id;
        tabs.sync_layout(800.);
        tabs.dragging_idx = Some(i);
        tabs.on_pointer_move(0., 9.);
        assert_eq!(focused_id(&tabs, true), Some(original));
        assert!(tabs.on_pointer_up());
        assert!(!tabs.on_pointer_up());
        assert!(tabs.dragging_idx.is_none());
        tabs.select(1);
        assert_ne!(focused_id(&tabs, true), Some(original));
    }
    #[test]
    fn focus_follows_session_not_index() {
        let mut tabs = LumaTabBar::default();
        tabs.tabs.clear();
        let mut events = vec![];
        let mut old = None;
        let mut report = |tabs: &LumaTabBar, on: bool| {
            let next = focused_id(tabs, on);
            focus_change(old, next, |id, focused| events.push((id, focused)));
            old = next;
        };
        tabs.add_tab("A", TabIconKind::Code, false);
        let first = tabs.tabs[0].id;
        report(&tabs, true);
        tabs.add_tab("B", TabIconKind::Code, false);
        let second = tabs.tabs[1].id;
        report(&tabs, true);
        tabs.select(1);
        report(&tabs, true);
        tabs.close_tab(0);
        report(&tabs, true);
        tabs.add_tab("C", TabIconKind::Code, false);
        let third = tabs.tabs[1].id;
        report(&tabs, true);
        tabs.close_tab(1);
        report(&tabs, true);
        report(&tabs, false);
        report(&tabs, false);
        assert_eq!(
            events,
            [
                (first, true),
                (first, false),
                (second, true),
                (second, false),
                (third, true),
                (third, false),
                (second, true),
                (second, false)
            ]
        );
    }
}
