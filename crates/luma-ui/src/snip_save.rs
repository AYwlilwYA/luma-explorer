//! 以同一套菜单和表单组件选择截图保存位置。
use crate::{ButtonTone, DialogHit, HoverDeck, LumaCanvas, LumaDialog, LumaPalette, LumaTitleBar,
    RectF, RipplePool, TextFieldState, TextStyle, click_feedback::ClickSurface};
use std::{cell::RefCell, path::{Path, PathBuf}};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

type Pt = (f32, f32);
type Browse = fn(HWND, &Path) -> Result<Option<PathBuf>, &'static str>;
type Paste = fn(HWND) -> Option<String>;

fn trace(stage: &str) {
    if std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1") {
        eprintln!("snip save panel {stage}");
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Action { Name, Folder, Browse, Cancel, Save, Close }

impl Action {
    fn field(self) -> Option<usize> {
        match self { Self::Name => Some(0), Self::Folder => Some(1), _ => None }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    bounds: RectF,
    bar: RectF,
    fields: [RectF; 2],
    controls: [(Action, RectF); 3],
}

impl Layout {
    fn new(w: f32, h: f32) -> Self {
        let right = w - 22.;
        Self {
            bounds: RectF::new(0., 0., w, h),
            bar: RectF::new(8., 8., w - 16., 40.),
            fields: [
                RectF::new(22., 84., w - 44., 36.),
                RectF::new(22., 156., w - 138., 36.),
            ],
            controls: [
                (Action::Browse, RectF::new(right - 84., 156., 84., 36.)),
                (Action::Cancel, RectF::new(right - 196., h - 54., 90., 34.)),
                (Action::Save, RectF::new(right - 96., h - 54., 96., 34.)),
            ],
        }
    }

    fn hit(&self, title: &LumaTitleBar, (x, y): Pt) -> Option<(Action, RectF)> {
        let close = title.layout(self.bar).close_rect;
        [(Action::Close, close), (Action::Name, self.fields[0]), (Action::Folder, self.fields[1])]
            .into_iter().chain(self.controls).find(|(_, r)| r.contains(x, y))
    }
}

fn clean(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(text)
}

fn destination(folder: &str, name: &str) -> Result<PathBuf, &'static str> {
    let (folder, name) = (clean(folder), clean(name));
    if name.is_empty() || name.ends_with(['\\', '/', '.']) {
        return Err("请输入文件名");
    }
    let mut path = Path::new(folder).join(name);
    let raw = path.to_string_lossy();
    if !path.is_absolute() || raw.starts_with(r"\\.\") || raw.starts_with(r"\\?\")
        || raw.chars().any(|c| c.is_control() || "<>\"|?*".contains(c))
        || raw.char_indices().any(|(i, c)| c == ':' && i != 1)
    {
        return Err("请填写有效的完整目录或 PNG 文件路径");
    }
    let leaf = path.file_name().and_then(|s| s.to_str()).ok_or("请输入文件名")?;
    let stem = leaf.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    if stem.is_empty() || matches!(stem.as_str(), "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$")
        || (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.get(3..), Some("1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³"))
    {
        return Err("请更换文件名");
    }
    if path.extension().is_none() { path.set_extension("png"); }
    if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("png")) {
        return Err("文件名请使用 .png 扩展名");
    }
    Ok(path)
}

fn check(path: &Path) -> Result<bool, &'static str> {
    if !path.parent().is_some_and(Path::is_dir) { return Err("保存目录不存在或无法访问"); }
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err("目标不是常规文件，请更换名称"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("无法检查目标文件，请检查访问权限"),
    }
}

struct Panel {
    canvas: LumaCanvas,
    title: LumaTitleBar,
    layout: Layout,
    fields: [TextFieldState; 2],
    first: [usize; 2],
    focus: Action,
    hover: HoverDeck<Action>,
    held: Option<Action>,
    pointer: Option<Pt>,
    ink: RipplePool,
    dimensions: String,
    warning: LumaDialog,
    replacement: Option<PathBuf>,
    error: Option<&'static str>,
    pending: Option<Action>,
    surrogate: Option<u16>,
    failed: bool,
}

impl Panel {
    fn new(canvas: LumaCanvas, layout: Layout, initial: &Path, w: i32, h: i32) -> Self {
        let mut name = TextFieldState::new(32767);
        name.insert_str(&initial.file_name().unwrap_or_default().to_string_lossy());
        name.set_focused(true);
        name.anchor = 0;
        name.caret = name.char_len().saturating_sub(4);
        let mut folder = TextFieldState::new(32767);
        folder.insert_str(&initial.parent().unwrap_or(Path::new("")).to_string_lossy());
        Self {
            canvas, title: LumaTitleBar::new("另存为 PNG", "图"), layout, fields: [name, folder],
            first: [0; 2], focus: Action::Name, hover: HoverDeck::new(), held: None,
            pointer: None, ink: RipplePool::default(), dimensions: format!("{w} × {h} 像素"),
            warning: LumaDialog::default(), replacement: None, error: None, pending: None,
            surrogate: None, failed: false,
        }
    }

    fn focus(&mut self, action: Action) {
        self.focus = action;
        self.surrogate = None;
        for (i, field) in self.fields.iter_mut().enumerate() {
            field.set_focused(action.field() == Some(i));
        }
    }

    fn target(&self) -> Result<PathBuf, &'static str> {
        destination(&self.fields[1].text, &self.fields[0].text)
    }

    fn paint(&mut self) {
        let c = &mut self.canvas;
        let p = LumaPalette::dark();
        let l = self.layout;
        c.set_reveal(self.pointer, 78., 0.5);
        c.begin_draw(p.window_bg);
        c.draw_ink_layer(&self.ink, &p, 1., crate::RippleLayer::Base);
        let chrome = self.title.layout(l.bar);
        c.fill_rounded(l.bar, 10., p.card_bg);
        for clip in [RectF::new(l.bar.x, l.bar.y, chrome.minimize_rect.x - l.bar.x, l.bar.h), chrome.close_rect] {
            c.push_clip(clip);
            c.draw_title_bar(l.bar, &self.title, self.pointer, &p, 1.);
            c.pop_clip();
        }
        c.draw_text_centered(&self.dimensions, RectF::new(chrome.close_rect.x - 147., l.bar.y, 144., l.bar.h),
            TextStyle::Caption, p.text_secondary);
        for (i, r) in l.fields.into_iter().enumerate() {
            c.draw_text_vcenter(["文件名", "保存位置"][i], RectF::new(r.x, r.y - 25., r.w, 20.),
                TextStyle::BodyBold, p.text_primary);
            let mut field = self.fields[i].clone();
            let caret = field.caret;
            let mut start = self.first[i].min(caret);
            let end = c.measure_text_x(&field.text, caret);
            let available = (r.w - 30.).max(12.);
            if end < available { start = 0; }
            if end - c.measure_text_x(&field.text, start) > available {
                let mut upper = caret;
                while start < upper {
                    let mid = (start + upper) / 2;
                    if end - c.measure_text_x(&field.text, mid) > available { start = mid + 1; }
                    else { upper = mid; }
                }
            }
            self.first[i] = start;
            field.text = field.text.chars().skip(start).collect();
            field.anchor = field.anchor.saturating_sub(start);
            field.caret -= start;
            c.draw_text_field_state(r, 8., &field, ["输入 PNG 文件名或完整路径", "图片目录"][i], false, &p, 1.);
        }
        c.draw_text_vcenter(self.error.unwrap_or("可直接在文件名中粘贴完整路径"), RectF::new(22., 199., l.bounds.w - 44., 24.),
            TextStyle::Caption, if self.error.is_some() { p.danger } else { p.text_muted });
        c.fill_rect(RectF::new(22., l.bounds.h - 67., l.bounds.w - 44., 1.), p.divider);
        for (action, r) in l.controls {
            let (label, tone) = match action {
                Action::Save => ("保存", ButtonTone::Primary),
                Action::Browse => ("浏览…", ButtonTone::Secondary),
                _ => ("取消", ButtonTone::Secondary),
            };
            c.draw_button_rounded(r, 8., label, tone, &p, self.hover.hover_amount(action), self.hover.press_amount(action), 1.);
            if self.focus == action { c.stroke_rounded(r.inset(-3., -3.), 10., 1.2, p.accent); }
        }
        c.draw_ink_layer(&self.ink, &p, 1., crate::RippleLayer::Top);
        c.draw_dialog(l.bounds, &self.warning, self.pointer, &p);
        self.failed = c.end_draw().is_err();
    }

    fn position(&mut self, i: usize, x: f32, extend: bool) {
        let text: String = self.fields[i].text.chars().skip(self.first[i]).take(256).collect();
        let caret = self.first[i] + self.canvas.hit_test_text_char(&text, x - self.layout.fields[i].x - 12.);
        let field = &mut self.fields[i];
        field.caret = caret.min(field.char_len());
        if !extend { field.anchor = field.caret; }
        field.blink_phase = 0.;
    }

    fn motion(&mut self, point: Pt) {
        self.pointer = Some(point);
        if self.warning.open {
            self.warning.pointer_move(self.layout.bounds, point.0, point.1);
            return;
        }
        if let Some(i) = self.held.and_then(Action::field) { self.position(i, point.0, true); }
        let hot = self.layout.hit(&self.title, point).map(|v| v.0);
        self.hover.set_hovered(hot);
        self.hover.set_pressed(hot.filter(|a| Some(*a) == self.held));
    }

    fn cancel_pointer(&mut self) {
        self.held = None;
        self.hover.set_pressed(None);
        self.ink.release_all();
        self.warning.cancel_pointer();
    }

    fn press(&mut self, point: Pt, shift: bool) {
        self.pointer = Some(point);
        if self.warning.open {
            self.warning.press(self.layout.bounds, point.0, point.1);
            return;
        }
        let hit = self.layout.hit(&self.title, point);
        self.ink.press_ink(point, hit.map(|(_, rect)| ClickSurface::new(rect, 8.)));
        if let Some((action, _)) = hit {
            self.focus(action);
            if let Some(i) = action.field() { self.position(i, point.0, shift); }
            self.held = Some(action);
            self.hover.set_pressed(Some(action));
        }
    }

    fn confirm(&mut self, hit: Option<DialogHit>) {
        match hit {
            Some(DialogHit::Confirm) => self.pending = Some(Action::Save),
            Some(DialogHit::Cancel) => {
                self.warning.close();
                self.replacement = None;
                self.focus(Action::Name);
            }
            _ => {}
        }
    }

    fn release(&mut self, point: Pt) {
        if self.warning.open {
            let hit = self.warning.release(self.layout.bounds, point.0, point.1);
            self.confirm(hit);
        } else if let Some(action) = self.held
            && action.field().is_none() && self.layout.hit(&self.title, point).is_some_and(|h| h.0 == action)
        {
            self.pending = Some(action);
        }
        self.cancel_pointer();
    }

    fn paste(&mut self, text: Option<String>) {
        if self.warning.open { return; }
        let Some(i) = self.focus.field() else { return };
        let Some(raw) = text else { self.error = Some("剪贴板中没有文本"); return };
        let text = clean(&raw);
        let field = &mut self.fields[i];
        let selected = field.selection_range().map_or(0, |(a,b)| b - a);
        if text.is_empty() || text.chars().any(char::is_control)
            || field.char_len() - selected + text.chars().count() > field.max_chars && !Path::new(text).is_absolute()
            || text.chars().count() > field.max_chars
        {
            self.error = Some("请粘贴单行有效路径");
            return;
        }
        if Path::new(text).is_absolute() { field.select_all(); }
        field.insert_str(text);
        self.error = None;
    }

    fn key(&mut self, vk: u32, repeat: bool, ctrl: bool, shift: bool) {
        if self.warning.open {
            let hit = self.warning.key(vk, repeat);
            self.confirm(hit);
            return;
        }
        if vk == 27 { self.pending = Some(Action::Cancel); return; }
        if vk == 9 {
            let order = [Action::Name, Action::Folder, Action::Browse, Action::Cancel, Action::Save];
            let i = order.iter().position(|a| *a == self.focus).unwrap_or(0);
            self.focus(order[(i + if shift { 4 } else { 1 }) % 5]);
            return;
        }
        if vk == 13 || (vk == 32 && self.focus.field().is_none()) {
            if !repeat { self.pending = Some(if self.focus.field().is_some() { Action::Save } else { self.focus }); }
            return;
        }
        let Some(i) = self.focus.field() else { return };
        let f = &mut self.fields[i];
        match vk {
            0x41 if ctrl => f.select_all(),
            0x25 => f.move_left(shift),
            0x27 => f.move_right(shift),
            0x24 => f.move_home(shift),
            0x23 => f.move_end(shift),
            8 => f.backspace(),
            46 => f.delete_forward(),
            _ => return,
        }
        self.error = None;
    }

    fn character(&mut self, u: u16) {
        if self.warning.open || u < 32 { return; }
        let Some(i) = self.focus.field() else { return };
        if (0xd800..=0xdbff).contains(&u) { self.surrogate = Some(u); return; }
        if let Some(Ok(c)) = char::decode_utf16(self.surrogate.take().into_iter().chain([u])).next() {
            self.fields[i].insert_char(c);
            self.error = None;
        }
    }
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

fn with_panel<T>(func: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    PANEL.with(|p| p.try_borrow_mut().ok()?.as_mut().map(func))
}

fn redraw(hwnd: HWND) {
    unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
}

unsafe extern "system" fn save_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
        let point = (lp.0 as i16 as f32 / scale, (lp.0 >> 16) as i16 as f32 / scale);
        match msg {
            WM_NCHITTEST => {
                let mut pt = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                if ScreenToClient(hwnd, &mut pt).as_bool() && with_panel(|s| {
                    let p = (pt.x as f32 / scale, pt.y as f32 / scale);
                    !s.warning.open && p.1 < 48. && s.layout.hit(&s.title, p).is_none()
                }) == Some(true) { return LRESULT(HTCAPTION as isize); }
                return LRESULT(HTCLIENT as isize);
            }
            WM_DPICHANGED => {
                if let Some(r) = (lp.0 as *const RECT).as_ref() {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right-r.left, r.bottom-r.top, SWP_NOACTIVATE | SWP_NOZORDER);
                }
            }
            WM_SIZE => {
                let (w, h) = (lp.0 as u16 as u32, (lp.0 >> 16) as u16 as u32);
                if w > 0 && h > 0 {
                    with_panel(|s| {
                        s.canvas.resize(w, h, scale * 96.);
                        s.layout = Layout::new(w as f32 / scale, h as f32 / scale);
                    });
                }
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                with_panel(Panel::paint);
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            WM_TIMER if wp.0 == 1 => {
                let active = with_panel(|s| {
                    let dt = 0.02;
                    s.hover.tick(dt) | s.ink.tick_ink(dt) | s.warning.step(dt)
                        | s.fields[0].tick(dt) | s.fields[1].tick(dt)
                });
                if active != Some(true) { return LRESULT(0); }
            }
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE, hwndTrack: hwnd, ..Default::default() };
                let _ = TrackMouseEvent(&mut t);
                let shape = with_panel(|s| {
                    s.motion(point);
                    if s.warning.open { return IDC_ARROW; }
                    match s.layout.hit(&s.title, point) {
                        Some((a, _)) if a.field().is_some() => IDC_IBEAM,
                        Some(_) => IDC_HAND,
                        None => IDC_ARROW,
                    }
                }).unwrap_or(IDC_ARROW);
                if let Ok(c) = LoadCursorW(None, shape) { SetCursor(Some(c)); }
            }
            0x02A3 => {
                with_panel(|s| { s.pointer = None; s.hover.set_hovered(None); s.warning.leave(); });
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let _ = SetCapture(hwnd);
                with_panel(|s| {
                    s.press(point, GetKeyState(VK_SHIFT.0 as i32) < 0);
                    if msg == WM_LBUTTONDBLCLK && let Some(i) = s.held.and_then(Action::field) {
                        s.fields[i].select_all();
                    }
                });
            }
            WM_LBUTTONUP => {
                with_panel(|s| s.release(point));
                if GetCapture() == hwnd { let _ = ReleaseCapture(); }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
                with_panel(Panel::cancel_pointer);
                if msg != WM_CAPTURECHANGED && GetCapture() == hwnd { let _ = ReleaseCapture(); }
            }
            WM_KEYDOWN => {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                with_panel(|s| s.key(wp.0 as u32, lp.0 & (1 << 30) != 0, ctrl, shift));
            }
            WM_CHAR => { with_panel(|s| s.character(wp.0 as u16)); }
            WM_CLOSE => {
                with_panel(|s| s.pending = Some(Action::Cancel));
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            }
            WM_DESTROY => return LRESULT(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        redraw(hwnd);
        LRESULT(0)
    }
}

fn modal(hwnd: HWND, browse: Browse, paste: Paste) -> Result<Option<(PathBuf, bool)>, ()> {
    let mut msg = MSG::default();
    loop {
        let read = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if read == 0 {
            unsafe { PostQuitMessage(msg.wParam.0 as i32); }
            return Ok(None);
        }
        if read < 0 || !unsafe { IsWindow(Some(hwnd)) }.as_bool() { return Ok(None); }
        let paste_key = msg.message == WM_KEYDOWN && unsafe {
            (msg.wParam.0 == 0x56 && GetKeyState(VK_CONTROL.0 as i32) < 0)
            || (msg.wParam.0 == 0x2d && GetKeyState(VK_SHIFT.0 as i32) < 0)
        };
        if msg.hwnd == hwnd && (paste_key || msg.message == WM_PASTE) {
            let text = paste(hwnd);
            with_panel(|s| s.paste(text));
            redraw(hwnd);
        } else {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if with_panel(|s| s.failed) != Some(false) { return Err(()); }
        let Some(action) = with_panel(|s| s.pending.take()).flatten() else { continue };
        match action {
            Action::Cancel | Action::Close => return Ok(None),
            Action::Browse => {
                trace("browse");
                let initial = with_panel(|s| s.target().unwrap_or_else(|_| PathBuf::from("Luma.png"))).ok_or(())?;
                match browse(hwnd, &initial) {
                    Ok(Some(path)) => match check(&path) {
                        Ok(replace) => return Ok(Some((path, replace))),
                        Err(e) => { with_panel(|s| s.error = Some(e)); }
                    },
                    Ok(None) => {}
                    Err(e) => { with_panel(|s| s.error = Some(e)); }
                }
                with_panel(|s| s.focus(Action::Name));
                unsafe { let _ = SetFocus(Some(hwnd)); }
            }
            Action::Save => {
                if let Some(path) = with_panel(|s| s.replacement.take()).flatten() {
                    trace("replace_confirmed");
                    return Ok(Some((path, true)));
                }
                let checked = with_panel(|s| s.target()).ok_or(())?
                    .and_then(|p| check(&p).map(|replace| (p, replace)));
                match checked {
                    Ok((path, false)) => return Ok(Some((path, false))),
                    Ok((path, true)) => {
                        trace("replace_prompt");
                        with_panel(|s| {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            s.warning.open_guarded("替换已有图片？", format!("“{name}” 已存在。替换后原图将丢失。"), "替换");
                            s.replacement = Some(path);
                        });
                    }
                    Err(e) => { with_panel(|s| s.error = Some(e)); }
                }
            }
            _ => {}
        }
        redraw(hwnd);
    }
}

pub fn choose(initial: &Path, w: i32, h: i32, browse: Browse, paste: Paste)
    -> Result<Option<(PathBuf, bool)>, ()>
{
    if PANEL.with(|p| p.borrow().is_some()) { return Ok(None); }
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None).map_err(|_| ())?.0);
        let class = w!("LumaSnipSave");
        let wc = WNDCLASSW {
            hInstance: instance, lpfnWndProc: Some(save_proc), lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS, ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let active = GetActiveWindow();
        let mut name = [0u16; 64];
        let len = GetClassNameW(active, &mut name).max(0) as usize;
        let owner = (String::from_utf16_lossy(&name[..len]) == "LumaSnipEditor"
            && IsWindowEnabled(active).as_bool()).then_some(active);
        let monitor = if let Some(editor) = owner {
            MonitorFromWindow(editor, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() { return Err(()); }
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let work = info.rcWork;
        let (mw, mh) = (work.right - work.left, work.bottom - work.top);
        let scale = dx.max(96) as f32 / 96.;
        let pw = (536. * scale).round() as i32;
        let ph = (296. * scale).round() as i32;
        let pw = pw.min(mw - 12);
        if (pw as f32) < 350. * scale || ph > mh { return Err(()); }
        let style = if owner.is_some() { WS_EX_TOOLWINDOW } else { WS_EX_APPWINDOW };
        let hwnd = CreateWindowExW(style, class, w!("另存为 PNG"), WS_POPUP | WS_SYSMENU,
            work.left + (mw - pw) / 2, work.top + (mh - ph) / 2, pw, ph,
            owner, None, Some(instance), None).map_err(|_| ())?;
        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let Ok(c) = LumaCanvas::new(hwnd, pw as u32, ph as u32, dpi) else {
            let _ = DestroyWindow(hwnd);
            return Err(());
        };
        let layout = Layout::new(pw as f32 * 96. / dpi, ph as f32 * 96. / dpi);
        PANEL.with(|p| *p.borrow_mut() = Some(Panel::new(c, layout, initial, w, h)));
        if let Some(editor) = owner { let _ = EnableWindow(editor, false); }
        crate::set_window_icons(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = SetTimer(Some(hwnd), 1, 20, None);
        redraw(hwnd);
        trace("open");
        let result = modal(hwnd, browse, paste);
        let _ = KillTimer(Some(hwnd), 1);
        let restore = GetActiveWindow() == hwnd;
        if let Some(editor) = owner { let _ = EnableWindow(editor, true); }
        PANEL.with(|p| *p.borrow_mut() = None);
        let _ = DestroyWindow(hwnd);
        if restore && let Some(editor) = owner { let _ = SetFocus(Some(editor)); }
        let _ = UnregisterClassW(class, Some(instance));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snip_save_path_supports_pasted_paths_and_preserves_png() {
        let folder = r"C:\Pictures";
        assert_eq!(destination(folder, "文档").unwrap(), PathBuf::from(r"C:\Pictures\文档.png"));
        assert_eq!(destination(folder, r#""D:\示例\A.PNG""#).unwrap(), PathBuf::from(r"D:\示例\A.PNG"));
        assert_eq!(destination(folder, r"\\server\share\a.png").unwrap(), PathBuf::from(r"\\server\share\a.png"));
        for name in ["", " .", "NUL.png", "aux", "con", "COM7.png", "a.png:x.png", "a?.png",
            "a.bmp", r"C:\Pictures\", r"\\.\PhysicalDrive0.png"] {
            assert!(destination(folder, name).is_err(), "{name}");
        }
        assert!(destination("relative", "a.png").is_err());
    }

    #[test]
    fn snip_save_controls_share_layout_and_guard_replacement() {
        let title = LumaTitleBar::new("另存为 PNG", "图");
        for width in [350., 536.] {
            let l = Layout::new(width, 296.);
            for (a, r) in l.controls {
                assert!(l.hit(&title, (r.x + r.w/2., r.y+10.)).is_some_and(|v| v.0 == a));
            }
            assert!(l.fields[1].right() < l.controls[0].1.x);
            assert!(l.controls[1].1.right() < l.controls[2].1.x);
            assert!(l.hit(&title, (30., 36.)).is_none());
        }
        let mut dialog = LumaDialog::default();
        dialog.open_guarded("确认", "已有文件", "替换");
        assert_eq!(dialog.key(13, false), Some(DialogHit::Cancel));
        assert_eq!(dialog.key(9, false), None);
        assert_eq!(dialog.key(13, false), Some(DialogHit::Confirm));
    }
}
