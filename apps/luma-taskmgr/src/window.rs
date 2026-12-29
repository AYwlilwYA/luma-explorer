use super::{
    model::{Sample, TaskmgrPage, TaskmgrSettings},
    sample::{
        EndError, Sampler, analyze_wait_chain, create_dump_file, disconnect_session,
        end_confirmed, execute_end_plan, get_process_affinity, list_startup_apps, logoff_session,
        pick_process_at_screen_point, plan_end, set_efficiency_mode, set_process_affinity,
        set_process_priority, suspend_or_resume_process, switch_to_process_window,
        toggle_startup_app,
    },
    services::{ServiceOp, control_service, list_all_services},
    view::{Action, AffinityModal, DialogState, View},
};
use crate::inspect::{Reader, Tab};
use luma_ui::{DialogHit, LumaCanvas, LumaCheckGrid, TitleBarButton, ToastTone};
use std::{
    cell::RefCell,
    os::windows::ffi::OsStrExt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{
                DWMWCP_ROUND, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
                DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
            },
            Gdi::*,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Memory::*,
        },
        UI::{
            Controls::MARGINS,
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, w},
};

const TRAY_EVENT: u32 = WM_APP + 74;
const TO_TRAY: u32 = WM_APP + 75;

fn tray_icon(h: HWND, add: bool) -> bool {
    use windows::Win32::UI::Shell::*;
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_EVENT,
        hIcon: luma_ui::application_icon().unwrap_or_default(),
        ..Default::default()
    };
    let tip = wide("Luma 任务管理器");
    icon.szTip[..tip.len()].copy_from_slice(&tip);
    unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &icon).as_bool() }
}

const DATA: u32 = WM_APP + 71;
const DETAIL: u32 = WM_APP + 72;
const STARTUP_DATA: u32 = WM_APP + 73;
const AUTO: usize = 1;
const ANIM: usize = 2;
const LEAVE: u32 = 0x02a3;

struct App {
    reader: Option<Reader>,
    view: View,
    canvas: Option<LumaCanvas>,
    dpi: f32,
    size: (u32, u32),
    tx: SyncSender<u64>,
    rx: Receiver<(u64, Result<Sample, ()>)>,
    startup_tx: SyncSender<()>,
    startup_rx: Receiver<(Vec<super::model::StartupEntry>, u128)>,
    epoch: u64,
    last: Option<Instant>,
    frame_interval: u32,
    modal: bool,
    minimized: bool,
    high: Option<u16>,
    prompt_drag: bool,
    cmdline_flag: Arc<AtomicBool>,
}

thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
fn with_app<T: Default>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|a| {
        a.try_borrow_mut()
            .ok()
            .and_then(|mut cell| cell.as_mut().map(f))
            .unwrap_or_default()
    })
}

impl App {
    fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let mut rc = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rc)? }
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
        let size = (rc.right as u32, rc.bottom as u32);
        let canvas = LumaCanvas::new(hwnd, size.0, size.1, dpi)?;
        let (tx, requests) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::sync_channel(1);
        let cmdline_flag = Arc::new(AtomicBool::new(false));
        let sampler_cmdline = cmdline_flag.clone();
        let raw = hwnd.0 as usize;
        std::thread::Builder::new()
            .name("luma-task-sampler".into())
            .spawn(move || {
                let mut sampler = Sampler::default().with_cmdline_wanted(sampler_cmdline);
                while let Ok(epoch) = requests.recv() {
                    let data = sampler
                        .read()
                        .map_err(|e| tracing::warn!(error=?e.code(),"采样失败"));
                    if results.send((epoch, data)).is_err() {
                        break;
                    }
                    if unsafe { PostMessageW(Some(HWND(raw as _)), DATA, WPARAM(0), LPARAM(0)) }
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| windows::core::Error::from(E_FAIL))?;

        let (startup_tx, startup_req_rx) = mpsc::sync_channel::<()>(1);
        let (startup_res_tx, startup_rx) = mpsc::sync_channel::<(Vec<super::model::StartupEntry>, u128)>(1);
        std::thread::Builder::new()
            .name("luma-startup-loader".into())
            .spawn(move || {
                while startup_req_rx.recv().is_ok() {
                    let t0 = Instant::now();
                    let list = list_startup_apps();
                    let elapsed_ms = t0.elapsed().as_millis();
                    if startup_res_tx.send((list, elapsed_ms)).is_err() {
                        break;
                    }
                    if unsafe { PostMessageW(Some(HWND(raw as _)), STARTUP_DATA, WPARAM(0), LPARAM(0)) }
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| windows::core::Error::from(E_FAIL))?;

        let mut view = View::default();
        view.settings = load_preferences();
        let initial_dark = if view.settings.follow_theme { resolve_global_dark_mode() } else { view.settings.dark };
        view.interval = view.settings.interval_ms;
        view.dark = initial_dark;
        view.settings.dark = initial_dark;
        view.sync_settings_ui();
        load_column_prefs(&mut view);
        view.startups_loading = true;
        let _ = startup_tx.try_send(());
        if let Ok(svcs) = list_all_services() {
            view.services = svcs;
            view.services_loaded = true;
        }

        view.switch_page(TaskmgrPage::ALL[view.settings.default_page]);
        Ok(Self {
            view,
            reader: None,
            canvas: Some(canvas),
            size,
            dpi,
            tx,
            rx,
            startup_tx,
            startup_rx,
            epoch: 0,
            last: None,
            frame_interval: 0,
            modal: false,
            minimized: false,
            high: None,
            prompt_drag: false,
            cmdline_flag,
        })
    }

    fn get_details(&mut self, h: HWND) {
        if let Some(sheet) = &mut self.view.sheet
            && sheet.tab.query()
            && !sheet.exited
        {
            if self.reader.is_none() {
                self.reader = Reader::new(h, DETAIL);
            }
            if let Some(reader) = &mut self.reader {
                reader.request(sheet);
            } else {
                sheet.unavailable();
            }
        }
    }

    fn request(&self) {
        self.cmdline_flag
            .store(self.view.wants_cmdline(), AtomicOrdering::Relaxed);
        let _ = self.tx.try_send(self.epoch);
    }

    fn schedule(&self, h: HWND) {
        unsafe {
            let _ = KillTimer(Some(h), AUTO);
            if !self.view.paused && !self.minimized {
                SetTimer(Some(h), AUTO, self.view.interval, None);
                self.request();
            }
        }
    }

    fn receive(&mut self) {
        while let Ok((epoch, data)) = self.rx.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            if let Ok(data) = data {
                self.view.receive(data);
            } else {
                self.view
                    .push_toast("采样失败", "保留上次快照数据", ToastTone::Warning);
            }
        }
    }

    fn request_startups(&mut self) {
        self.view.startups_loading = true;
        let _ = self.startup_tx.try_send(());
    }

    fn receive_startups(&mut self) {
        while let Ok((list, enum_ms)) = self.startup_rx.try_recv() {
            let count = list.len();
            self.view.startups = list;
            self.view.startups_loading = false;
            self.view.startups_loaded = true;
            self.view.rebuild_active_page_rows();
            tracing::info!(
                target: "luma::startup",
                count,
                enum_ms,
                "startup registry load completed in background"
            );
        }
    }

    fn size(&mut self, h: HWND, size: (u32, u32), dpi: f32) {
        self.size = size;
        self.dpi = dpi;
        if let Some(c) = self.canvas.as_ref() {
            c.resize(size.0, size.1, dpi);
        }
        self.invalidate(h);
    }

    fn invalidate(&self, h: HWND) {
        if !self.minimized {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }

    fn needs_anim_timer(&self) -> bool {
        self.view.animating()
            || self.canvas.as_ref().is_some_and(|c| c.has_pending_icons())
    }

    fn animate(&mut self, h: HWND) {
        if self.minimized {
            self.stop(h);
            return;
        }
        if !self.needs_anim_timer() {
            self.stop(h);
            return;
        }
        let target = luma_ui::motion::FramePacer::timer_interval_ms();
        if self.frame_interval != target {
            self.frame_interval = target;
            self.last.get_or_insert_with(Instant::now);
            unsafe {
                SetTimer(Some(h), ANIM, target, None);
            }
        }
    }

    fn stop(&mut self, h: HWND) {
        self.last = None;
        if self.frame_interval != 0 {
            self.frame_interval = 0;
            unsafe {
                let _ = KillTimer(Some(h), ANIM);
            }
        }
    }

    fn tick(&mut self, h: HWND) {
        let now = Instant::now();
        let dt = self
            .last
            .replace(now)
            .map_or(0.016, |t| (now - t).as_secs_f32().clamp(0.001, 0.025));
        let was_active = self.view.animating();
        let mut need_redraw = self.view.step(dt) || was_active;
        if let Some(c) = &self.canvas {
            if c.poll_ready_icons() {
                need_redraw = true;
            }
            if self.view.page == TaskmgrPage::Startup
                && self.view.startups_loaded
                && !self.view.startup_icons_logged
                && !c.has_pending_icons()
            {
                self.view.startup_icons_logged = true;
                let total_ms = self
                    .view
                    .startup_enter_at
                    .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                    .unwrap_or(0.0);
                tracing::info!(
                    target: "luma::startup",
                    total_ms = format_args!("{total_ms:.2}"),
                    rows = self.view.startups.len(),
                    "startup page all icons ready"
                );
            }
        }
        if need_redraw {
            self.invalidate(h);
        }
        if !self.needs_anim_timer() {
            self.stop(h);
        }
    }

    fn paint(&mut self, h: HWND) {
        if self.minimized {
            return;
        }
        let mut ps = PAINTSTRUCT::default();
        unsafe { BeginPaint(h, &mut ps) };
        let mut pending_icons = false;
        if let Some(c) = &mut self.canvas {
            c.begin_draw(crate::view::palette(self.view.dark).window_bg);
            let scale = self.dpi / 96.0;
            self.view
                .draw(c, self.size.0 as f32 / scale, self.size.1 as f32 / scale);
            let _ = c.end_draw();
            pending_icons = c.has_pending_icons();
        }
        unsafe {
            let _ = EndPaint(h, &ps);
        }
        if pending_icons || self.view.animating() {
            self.animate(h);
        }
    }

    fn input(&mut self, unit: u16) {
        let ch = if (0xD800..=0xDBFF).contains(&unit) {
            self.high = Some(unit);
            return;
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            let Some(hi) = self.high.take() else { return };
            char::decode_utf16([hi, unit]).next().and_then(Result::ok)
        } else {
            self.high = None;
            char::from_u32(unit as u32)
        };
        let Some(ch) = ch.filter(|c| !c.is_control()) else {
            return;
        };
        if self.view.dialog.is_visible()
            && matches!(self.view.dialog_state, Some(DialogState::RunNewTask))
        {
            if let Some(field) = self.view.dialog.prompt_input.as_mut() {
                field.insert_char(ch);
            }
            return;
        }
        if let Some(sheet) = &mut self.view.sheet {
            if sheet.filter.focused && sheet.tab.query() {
                sheet.filter.insert_char(ch);
                sheet.refilter();
            }
            return;
        }
        if self.view.search.focused {
            self.view.search.insert_char(ch);
            self.view.rebuild_active_page_rows();
        }
    }

    fn key(&mut self, vk: u16, repeat: bool) -> Option<Action> {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let key = VIRTUAL_KEY(vk);

        if self.view.dialog.is_visible() {
            if self.view.luma_menu.is_visible() {
                if key == VK_ESCAPE {
                    self.view.luma_menu.close();
                }
                return None;
            }
            if matches!(self.view.dialog_state, Some(DialogState::RunNewTask)) {
                if vk == 0xE5 {
                    return None;
                }
                if let Some(field) = self.view.dialog.prompt_input.as_mut() {
                    match key {
                        VK_BACK => {
                            field.backspace();
                            return None;
                        }
                        VK_DELETE => {
                            field.delete_forward();
                            return None;
                        }
                        VK_LEFT => {
                            field.move_left(shift);
                            return None;
                        }
                        VK_RIGHT => {
                            field.move_right(shift);
                            return None;
                        }
                        VK_HOME => {
                            field.move_home(shift);
                            return None;
                        }
                        VK_END => {
                            field.move_end(shift);
                            return None;
                        }
                        _ => {}
                    }
                }
                if ctrl {
                    return match key {
                        VK_A => Some(Action::RunTextOp(3)),
                        VK_C => Some(Action::RunTextOp(1)),
                        VK_X => Some(Action::RunTextOp(0)),
                        VK_V => Some(Action::RunTextOp(2)),
                        VK_Z => Some(Action::RunTextOp(if shift { 6 } else { 5 })),
                        VK_Y => Some(Action::RunTextOp(6)),
                        _ => None,
                    };
                }
            }
            return match self.view.dialog.key(vk as u32, repeat) {
                Some(DialogHit::Confirm) => Some(Action::DialogConfirm),
                Some(DialogHit::Cancel) => Some(Action::DialogCancel),
                _ => None,
            };
        }

        if self.view.affinity.is_some() {
            return match key {
                VK_RETURN => Some(Action::AffinityApply),
                VK_ESCAPE => Some(Action::Dismiss),
                _ => None,
            };
        }

        if self.view.luma_menu.is_visible() {
            if key == VK_ESCAPE {
                self.view.luma_menu.close();
                return None;
            }
            return None;
        }

        if let Some(sheet) = &mut self.view.sheet {
            if sheet.filter.focused {
                if key == VK_ESCAPE {
                    if sheet.filter.text.is_empty() {
                        sheet.filter.set_focused(false);
                    } else {
                        sheet.filter.clear();
                        sheet.refilter();
                    }
                    return None;
                }
                if handle_tf_key(&mut sheet.filter, vk, ctrl, shift) {
                    sheet.refilter();
                    return None;
                }
            }
            if ctrl && key == VK_F && sheet.tab.query() {
                sheet.filter.set_focused(true);
                return None;
            }
            let max = Tab::TABS.len();
            let cur = sheet.tab.index();
            let step = sheet.page_size();
            return match key {
                VK_ESCAPE => Some(Action::Dismiss),
                VK_F5 => Some(Action::Refresh),
                VK_LEFT if !sheet.filter.focused => {
                    Some(Action::Inspect(Tab::TABS[(cur + max - 1) % max]))
                }
                VK_RIGHT if !sheet.filter.focused => Some(Action::Inspect(Tab::TABS[(cur + 1) % max])),
                VK_UP => {
                    sheet.scroll(-1);
                    None
                }
                VK_DOWN => {
                    sheet.scroll(1);
                    None
                }
                VK_PRIOR => {
                    sheet.scroll(-step);
                    None
                }
                VK_NEXT => {
                    sheet.scroll(step);
                    None
                }
                _ => None,
            };
        }

        if self.view.page == TaskmgrPage::Settings && !ctrl && !self.view.luma_menu.is_visible() {
            let list = &mut self.view.setting_list;
            match key {
                VK_TAB | VK_UP | VK_DOWN => {
                    list.move_focus(key == VK_UP || (key == VK_TAB && shift));
                    return None;
                }
                VK_LEFT | VK_RIGHT | VK_SPACE | VK_RETURN => {
                    if repeat && matches!(key, VK_SPACE | VK_RETURN) { return None; }
                    let step = if key == VK_LEFT { -1 } else if key == VK_RIGHT { 1 } else { 0 };
                    return list.choose(step).map(|(i,o)| Action::SettingClick(i,o));
                }
                VK_HOME | VK_END | VK_PRIOR | VK_NEXT => {
                    list.wheel(match key { VK_HOME => 1e6, VK_END => -1e6, VK_PRIOR => 300., _ => -300. });
                    return None;
                }
                _ => {}
            }
        }
        if self.view.search.focused {
            if key == VK_ESCAPE {
                if self.view.search.text.is_empty() {
                    self.view.search.set_focused(false);
                } else {
                    self.view.search.clear();
                    self.view.rebuild_active_page_rows();
                }
                return None;
            }
            if handle_tf_key(&mut self.view.search, vk, ctrl, shift) {
                self.view.rebuild_active_page_rows();
                return None;
            }
        }

        if ctrl {
            return match key {
                VK_F => Some(Action::Search),
                VK_R => Some(Action::RunNewTask),
                VK_C => Some(Action::Copy),
                VK_O => Some(Action::Folder),
                _ => None,
            };
        }

        match key {
            VK_F5 => Some(Action::Refresh),
            VK_SPACE if !repeat && !self.view.search.focused => Some(Action::Pause),
            VK_DELETE if !repeat => Some(Action::End),
            VK_RETURN if !repeat => Some(Action::Properties),
            VK_APPS if !repeat => {
                self.view.keyboard_menu();
                None
            }
            VK_F10 if !repeat && shift => {
                self.view.keyboard_menu();
                None
            }
            VK_UP => {
                self.view.move_selection(-1);
                None
            }
            VK_DOWN => {
                self.view.move_selection(1);
                None
            }
            VK_PRIOR => {
                self.view.move_selection(-10);
                None
            }
            VK_NEXT => {
                self.view.move_selection(10);
                None
            }
            VK_ESCAPE if !self.view.search.text.is_empty() => Some(Action::Clear),
            _ => None,
        }
    }

    fn run_prompt_hit_index(&self, x: f32, y: f32) -> Option<usize> {
        if !matches!(self.view.dialog_state, Some(DialogState::RunNewTask)) {
            return None;
        }
        let canvas = self.canvas.as_ref()?;
        let scale = (self.dpi / 96.0).max(1.0);
        let vp = luma_ui::RectF::new(
            0.0,
            0.0,
            self.size.0 as f32 / scale,
            self.size.1 as f32 / scale,
        );
        self.view
            .dialog
            .prompt_hit_index(vp, x, y, |text, idx| canvas.measure_text_x(text, idx))
    }

    fn run_prompt_index(&self, x: f32) -> Option<usize> {
        if !matches!(self.view.dialog_state, Some(DialogState::RunNewTask)) {
            return None;
        }
        let canvas = self.canvas.as_ref()?;
        let scale = (self.dpi / 96.0).max(1.0);
        let vp = luma_ui::RectF::new(
            0.0,
            0.0,
            self.size.0 as f32 / scale,
            self.size.1 as f32 / scale,
        );
        self.view
            .dialog
            .prompt_index_at_x(vp, x, |text, idx| canvas.measure_text_x(text, idx))
    }

    fn run_prompt_press(&mut self, x: f32, y: f32, shift: bool) -> bool {
        let Some(idx) = self.run_prompt_hit_index(x, y) else {
            return false;
        };
        let Some(field) = self.view.dialog.prompt_input.as_mut() else {
            return false;
        };
        field.set_caret_from_click(idx, shift);
        self.prompt_drag = true;
        true
    }

    fn run_prompt_drag_to(&mut self, x: f32) -> bool {
        if !self.prompt_drag {
            return false;
        }
        let Some(idx) = self.run_prompt_index(x) else {
            return false;
        };
        let Some(field) = self.view.dialog.prompt_input.as_mut() else {
            return false;
        };
        field.set_caret_from_click(idx, true);
        true
    }
}

fn handle_tf_key(tf: &mut luma_ui::TextFieldState, vk: u16, ctrl: bool, shift: bool) -> bool {
    let key = VIRTUAL_KEY(vk);
    if ctrl && key == VK_A {
        tf.select_all();
        return true;
    }
    match key {
        VK_BACK => { tf.backspace(); true }
        VK_DELETE => { tf.delete_forward(); true }
        VK_LEFT => { tf.move_left(shift); true }
        VK_RIGHT => { tf.move_right(shift); true }
        VK_HOME => { tf.move_home(shift); true }
        VK_END => { tf.move_end(shift); true }
        _ => false,
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn theme(h: HWND, dark: bool) {
    let val = BOOL::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const val).cast(),
            size_of::<BOOL>() as u32,
        );
    }
}

fn reload_shell_config_msg() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LumaShell.ReloadShellConfig")) })
}

fn system_uses_light_theme() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    for key in [w!("SystemUsesLightTheme"), w!("AppsUseLightTheme")] {
        let mut value = 0u32;
        let mut len = size_of::<u32>() as u32;
        if unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                key,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut len),
            )
        }
        .is_ok()
        {
            return value != 0;
        }
    }
    false
}

fn parse_shell_config_theme_mode(raw: &str) -> Option<&str> {
    let key = r#""theme_mode""#;
    let idx = raw.find(key)?;
    let rest = &raw[idx + key.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    let after_quote = after_colon.strip_prefix('"')?;
    let end = after_quote.find('"')?;
    Some(&after_quote[..end])
}

fn resolve_global_dark_mode() -> bool {
    let path = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .map(|p| p.join("LumaShell").join("config.json"));
    if let Some(raw) = path.and_then(|p| std::fs::read_to_string(p).ok()) {
        if let Some(mode) = parse_shell_config_theme_mode(&raw) {
            if mode.eq_ignore_ascii_case("Dark") {
                return true;
            }
            if mode.eq_ignore_ascii_case("Light") {
                return false;
            }
            if mode.eq_ignore_ascii_case("System") {
                return !system_uses_light_theme();
            }
        }
    }
    !system_uses_light_theme()
}

fn sync_global_theme(h: HWND) {
    let dark = resolve_global_dark_mode();
    let changed = with_app(|a| {
        if !a.view.settings.follow_theme { return false; }
        let diff = a.view.dark != dark || a.view.settings.dark != dark;
        a.view.dark = dark;
        a.view.settings.dark = dark;
        a.view.sync_settings_ui();
        if diff {
            a.invalidate(h);
        }
        diff
    });
    if changed {
        theme(h, dark);
    }
}

fn set_topmost(h: HWND, topmost: bool) {
    unsafe {
        let insert = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(h, Some(insert), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}


fn parse_preferences(text: &str) -> TaskmgrSettings {
    let mut s = TaskmgrSettings::default();
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        match (key, value) {
            ("theme", "light" | "dark") => { s.follow_theme = false; s.dark = value == "dark"; }
            ("interval", "500" | "1000" | "2000") => s.interval_ms = value.parse().unwrap_or(1000),
            ("page", "0" | "1" | "5" | "6") => s.default_page = value.parse().unwrap_or(0),
            ("motion", "0" | "1" | "2") => s.motion_mode = value.parse().unwrap_or(2),
            ("group", "true" | "false") => s.group_by_type = value == "true",
            ("top", "true" | "false") => s.always_on_top = value == "true",
            ("tray", "true" | "false") => s.hide_when_minimized = value == "true",
            _ => {}
        }
    }
    s
}

fn preferences(s: &TaskmgrSettings) -> String {
    let theme = if s.follow_theme { "auto" } else if s.dark { "dark" } else { "light" };
    format!("theme={theme}\ninterval={}\npage={}\nmotion={}\ngroup={}\ntop={}\ntray={}\n",
        s.interval_ms, s.default_page, s.motion_mode, s.group_by_type, s.always_on_top, s.hide_when_minimized)
}

fn load_preferences() -> TaskmgrSettings {
    column_prefs_path().and_then(|p| std::fs::read_to_string(p.with_file_name("taskmgr.cfg")).ok())
        .map(|text| parse_preferences(&text)).unwrap_or_default()
}

fn save_preferences(view: &mut View) {
    let save = || -> std::io::Result<()> {
        let path = column_prefs_path().ok_or(std::io::ErrorKind::NotFound)?.with_file_name("taskmgr.cfg");
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&temp, preferences(&view.settings))?;
        std::fs::rename(temp, path)
    };
    if let Err(e) = save() {
        tracing::warn!(kind=?e.kind(), "taskmgr preferences save failed");
        view.push_toast("无法保存设置", "本次运行仍然有效", ToastTone::Warning);
    }
}

fn column_prefs_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let mut p = std::path::PathBuf::from(base);
    p.push("LumaShell");
    p.push("taskmgr_columns.cfg");
    Some(p)
}

fn save_column_prefs(view: &View) {
    let Some(path) = column_prefs_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut lines = Vec::new();
    for (page_tag, lv) in [
        ("processes", &view.table.list),
        ("details", &view.details_list),
        ("services", &view.service_list),
        ("startup", &view.startup_list),
        ("users", &view.user_list),
        ("history", &view.app_history_list),
    ] {
        for col in &lv.columns {
            let w = col.width_px.unwrap_or(0.0);
            let vis = if col.visible { 1 } else { 0 };
            lines.push(format!("{page_tag}|{}|{vis}|{w:.1}", col.id));
        }
    }
    let _ = std::fs::write(path, lines.join("\n"));
}

fn load_column_prefs(view: &mut View) {
    let Some(path) = column_prefs_path() else { return };
    let Ok(text) = std::fs::read_to_string(path) else { return };
    for line in text.lines() {
        let mut parts = line.split('|');
        let (Some(page_tag), Some(col_id), Some(vis_s), Some(w_s)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let lv = match page_tag {
            "processes" => &mut view.table.list,
            "details" => &mut view.details_list,
            "services" => &mut view.service_list,
            "startup" => &mut view.startup_list,
            "users" => &mut view.user_list,
            "history" => &mut view.app_history_list,
            _ => continue,
        };
        if let Some(col) = lv.columns.iter_mut().find(|c| c.id == col_id) {
            if col_id != "name" {
                col.visible = vis_s != "0";
            }
            if let Ok(w) = w_s.parse::<f32>() {
                if w >= col.min_width && w.is_finite() {
                    col.width_px = Some(w);
                }
            }
        }
    }
}

fn copy_text(h: HWND, text: &str) -> bool {
    let bytes = wide(text).len() * 2;
    let Ok(mem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }) else {
        return false;
    };
    let ptr = unsafe { GlobalLock(mem) };
    if ptr.is_null() {
        let _ = unsafe { GlobalFree(Some(mem)) };
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide(text).as_ptr(), ptr.cast::<u16>(), wide(text).len());
        let _ = GlobalUnlock(mem);
    }
    if unsafe { OpenClipboard(Some(h)) }.is_err() {
        let _ = unsafe { GlobalFree(Some(mem)) };
        return false;
    }
    let ok = unsafe {
        EmptyClipboard().is_ok()
            && SetClipboardData(13u32, Some(HANDLE(mem.0))).is_ok()
    };
    let _ = unsafe { CloseClipboard() };
    if !ok {
        let _ = unsafe { GlobalFree(Some(mem)) };
    }
    ok
}

fn paste_text(h: HWND) -> Option<String> {
    if unsafe { OpenClipboard(Some(h)) }.is_err() {
        return None;
    }
    let out = unsafe {
        GetClipboardData(13u32).ok().and_then(|handle| {
            let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 4096 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hmem);
            Some(text)
        })
    };
    let _ = unsafe { CloseClipboard() };
    out.filter(|s| !s.is_empty())
}

fn shell_open(h: HWND, verb: PCWSTR, file: PCWSTR, params: PCWSTR) -> bool {
    unsafe { ShellExecuteW(Some(h), verb, file, params, PCWSTR::null(), SW_SHOWNORMAL).0 as usize > 32 }
}

#[derive(Debug, PartialEq)]
enum LocationHandler {
    Luma(std::path::PathBuf),
    Native,
    Default,
}

fn location_handler(exe: Option<std::path::PathBuf>) -> LocationHandler {
    let Some(path) = exe else { return LocationHandler::Default };
    let name = path.file_name().unwrap_or_default();
    if name.eq_ignore_ascii_case("luma-files.exe") && path.is_absolute() {
        LocationHandler::Luma(path)
    } else if name.eq_ignore_ascii_case("explorer.exe") {
        LocationHandler::Native
    } else {
        LocationHandler::Default
    }
}

// 按当前用户生效的目录关联查找处理程序。
fn associated_manager() -> LocationHandler {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_INIT_FIXED_PROGID, ASSOCSTR_EXECUTABLE};
    for class in [w!("Directory"), w!("Folder")] {
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let hr = unsafe {
            AssocQueryStringW(ASSOCF_INIT_FIXED_PROGID, ASSOCSTR_EXECUTABLE, class,
                w!("open"), Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len)
        };
        if hr == S_OK && len > 1 && len as usize <= buf.len() {
            return location_handler(Some(std::ffi::OsString::from_wide(&buf[..len as usize - 1]).into()));
        }
    }
    LocationHandler::Default
}

fn select_command(exe: &std::path::Path, path: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new(exe);
    command.arg("--select").arg(path);
    command
}

#[test]
fn sandbox_location_probe() {
    if std::env::var("LUMA_LOCATION_PROBE").as_deref() != Ok("1") {
        return;
    }
    let route = match associated_manager() {
        LocationHandler::Luma(_) => "luma",
        LocationHandler::Native => "native",
        LocationHandler::Default => "system_parent",
    };
    let handler = std::path::Path::new(r"C:\Program Files\示例\luma-files.exe");
    let file = std::path::Path::new(r"C:\Demo folder\项目, a & b.exe");
    let command = select_command(handler, file);
    assert_eq!(command.get_program(), handler.as_os_str());
    assert_eq!(command.get_args().collect::<Vec<_>>(), [std::ffi::OsStr::new("--select"), file.as_os_str()]);
    println!("association={route} luma_selection_arguments=2 spaced_unicode_path=ok");
}

fn open_folder(h: HWND, path: &std::path::Path) -> bool {
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    let Some(parent) = path.parent() else { return false };
    let handler = associated_manager();
    let (route, selected) = match handler {
        LocationHandler::Luma(exe) => {
            let ok = select_command(&exe, path).spawn().is_ok();
            ("luma", ok)
        }
        LocationHandler::Native => {
            let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let item = unsafe { ILCreateFromPathW(PCWSTR(file.as_ptr())) };
            let ok = !item.is_null() && unsafe {
                let result = SHOpenFolderAndSelectItems(item, None, 0);
                ILFree(Some(item));
                result.is_ok()
            };
            ("native", ok)
        }
        LocationHandler::Default => ("system", false),
    };
    let ok = selected || {
        let dir: Vec<u16> = parent.as_os_str().encode_wide().chain([0]).collect();
        shell_open(h, PCWSTR::null(), PCWSTR(dir.as_ptr()), PCWSTR::null())
    };
    tracing::debug!(target: "luma::location", route, selected, ok);
    ok
}

#[test]
fn location_follows_current_association() {
    let luma = std::path::PathBuf::from(r"C:\自定义 目录\LUMA-FILES.EXE");
    assert_eq!(location_handler(Some(luma.clone())), LocationHandler::Luma(luma));
    assert_eq!(location_handler(Some(r"C:\Windows\explorer.exe".into())), LocationHandler::Native);
    assert_eq!(location_handler(Some(r"C:\Other\files.exe".into())), LocationHandler::Default);
    assert_eq!(location_handler(Some("luma-files.exe".into())), LocationHandler::Default);
    assert_eq!(location_handler(None), LocationHandler::Default);
    assert_eq!(super::view::extract_startup_icon_path(r#"C:\Program Files\工具.exe --hidden"#).as_deref(), Some(r"C:\Program Files\工具.exe"));
}

fn point(lp: LPARAM, dpi: f32) -> (f32, f32) {
    let s = dpi / 96.;
    (
        (lp.0 as i16) as f32 / s,
        ((lp.0 >> 16) as i16) as f32 / s,
    )
}

fn active_task(a: &App) -> Option<super::model::Task> {
    a.view
        .menu_target_key
        .and_then(|k| a.view.table.data.tasks.iter().find(|t| t.key == k))
        .or_else(|| {
            if a.view.page == TaskmgrPage::Details {
                a.view
                    .details_selected
                    .and_then(|k| a.view.table.data.tasks.iter().find(|t| t.key == k))
            } else {
                a.view.table.current()
            }
        })
        .cloned()
}

fn begin_end(tree: bool) {
    let payload = with_app(|a| active_task(a).map(|t| (t, a.view.table.data.tasks.clone())));
    let Some((task, all)) = payload else {
        return;
    };
    match plan_end(&task, &all, tree) {
        Ok(plan) => with_app(|a| a.view.open_end_dialog(plan, tree)),
        Err(EndError::Changed(reason)) => with_app(|a| {
            a.view.push_toast("进程身份已变化", &reason, ToastTone::Warning);
            a.request();
        }),
        Err(e) => with_app(|a| a.view.push_toast("无法结束进程", e.message(), ToastTone::Warning)),
    }
}

fn act(h: HWND, action: Action) {
    match action {
        Action::TitleDrag => unsafe {
            let _ = ReleaseCapture();
            let _ = SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
        },
        Action::TitleBtn(btn) => unsafe {
            match btn {
                TitleBarButton::Minimize => {
                    let _ = ShowWindow(h, SW_MINIMIZE);
                }
                TitleBarButton::MaximizeRestore => {
                    let mut wp = WINDOWPLACEMENT {
                        length: size_of::<WINDOWPLACEMENT>() as u32,
                        ..Default::default()
                    };
                    let _ = GetWindowPlacement(h, &mut wp);
                    let cmd = if wp.showCmd == SW_MAXIMIZE.0 as u32 {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    };
                    let _ = ShowWindow(h, cmd);
                }
                TitleBarButton::Close => {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        },
        Action::ToggleNavRail => {
            with_app(|a| a.view.nav_rail.toggle_expand());
        }
        Action::Nav(page) => {
            with_app(|a| {
                a.view.switch_page(page);
                if page == TaskmgrPage::Startup && !a.view.startups_loaded && !a.view.startups_loading {
                    a.request_startups();
                } else if page == TaskmgrPage::Services && !a.view.services_loaded {
                    if let Ok(svcs) = list_all_services() {
                        a.view.services = svcs;
                        a.view.services_loaded = true;
                        a.view.rebuild_active_page_rows();
                    }
                }
                a.request();
            });
        }
        Action::Theme => {
            let dark = with_app(|a| {
                a.view.settings.follow_theme = false;
                a.view.dark = !a.view.dark;
                a.view.settings.dark = a.view.dark;
                a.view.sync_settings_ui();
                save_preferences(&mut a.view);
                a.view.dark
            });
            theme(h, dark);
        }
        Action::Refresh => {
            with_app(|a| {
                if a.view.sheet.is_some() {
                    a.get_details(h);
                } else {
                    if a.view.page == TaskmgrPage::Startup {
                        a.request_startups();
                    } else if a.view.page == TaskmgrPage::Services {
                        if let Ok(svcs) = list_all_services() {
                            a.view.services = svcs;
                            a.view.services_loaded = true;
                        }
                    }
                    a.request();
                }
            });
        }
        Action::Pause => {
            with_app(|a| {
                a.view.paused = !a.view.paused;
                a.view.settings.paused = a.view.paused;
                if a.view.paused {
                    a.epoch = a.epoch.wrapping_add(1);
                    if let Some(sheet) = &mut a.view.sheet {
                        sheet.stop_pending();
                    }
                    a.view.push_toast("采样已暂停", "按空格键恢复实时刷新", ToastTone::Info);
                } else {
                    a.view.push_toast("采样已恢复", "正在实时采集系统与进程指标", ToastTone::Success);
                }
                a.schedule(h);
            });
        }
        Action::Search => with_app(|a| a.view.search.set_focused(true)),
        Action::SearchTextOp(op) => match op {
            0 => {
                let sel = with_app(|a| {
                    let s = a.view.search.selected_text();
                    if !s.is_empty() {
                        a.view.search.delete_selection();
                        a.view.rebuild_active_page_rows();
                    }
                    s
                });
                if !sel.is_empty() {
                    copy_text(h, &sel);
                }
            }
            1 => {
                let sel = with_app(|a| a.view.search.selected_text());
                if !sel.is_empty() {
                    copy_text(h, &sel);
                }
            }
            2 => {
                if let Some(txt) = paste_text(h) {
                    with_app(|a| {
                        a.view.search.set_focused(true);
                        a.view.search.insert_str(&txt);
                        a.view.rebuild_active_page_rows();
                    });
                }
            }
            3 => with_app(|a| {
                a.view.search.set_focused(true);
                a.view.search.select_all();
            }),
            4 => with_app(|a| {
                a.view.search.clear();
                a.view.rebuild_active_page_rows();
            }),
            _ => {}
        },
        Action::RunTextOp(op) => {
            match op {
                0 | 1 => {
                    let sel = with_app(|a| {
                        a.view
                            .dialog
                            .prompt_input
                            .as_ref()
                            .map(|f| f.selected_text())
                            .unwrap_or_default()
                    });
                    if !sel.is_empty() {
                        copy_text(h, &sel);
                        if op == 0 {
                            with_app(|a| {
                                if let Some(field) = a.view.dialog.prompt_input.as_mut() {
                                    field.delete_selection();
                                }
                            });
                        }
                    }
                }
                2 => {
                    if let Some(text) = paste_text(h) {
                        with_app(|a| {
                            if let Some(field) = a.view.dialog.prompt_input.as_mut() {
                                field.insert_str(&text);
                            }
                        });
                    }
                }
                3 => with_app(|a| {
                    if let Some(field) = a.view.dialog.prompt_input.as_mut() {
                        field.select_all();
                    }
                }),
                4 => with_app(|a| {
                    if let Some(field) = a.view.dialog.prompt_input.as_mut() {
                        field.clear();
                    }
                }),
                5 => with_app(|a| {
                    if let Some(field) = a.view.dialog.prompt_input.as_mut() {
                        field.undo();
                    }
                }),
                6 => with_app(|a| {
                    if let Some(field) = a.view.dialog.prompt_input.as_mut() {
                        field.redo();
                    }
                }),
                _ => {}
            }
            with_app(|a| a.invalidate(h));
        }
        Action::DetailSearch => with_app(|a| {
            if let Some(s) = &mut a.view.sheet {
                s.filter.set_focused(true);
            }
        }),
        Action::Clear => with_app(|a| {
            a.view.search.clear();
            a.view.rebuild_active_page_rows();
        }),
        Action::Tree => with_app(|a| {
            a.view.table.tree.active = !a.view.table.tree.active;
            a.view.rebuild_active_page_rows();
        }),
        Action::GroupToggle => with_app(|a| {
            a.view.settings.group_by_type = !a.view.settings.group_by_type;
            if a.view.settings.group_by_type {
                a.view.table.tree.active = false;
            }
            a.view.sync_settings_ui();
            save_preferences(&mut a.view);
            a.view.rebuild_active_page_rows();
        }),
        Action::GroupExpand(row_idx) => with_app(|a| {
            if let Some(row) = a.view.table.list.rows.get(row_idx) {
                if let Some(rest) = row.id.strip_prefix("grp-") {
                    if let Ok(g_idx) = rest.parse::<usize>() {
                        if !a.view.collapsed_groups.remove(&g_idx) {
                            a.view.collapsed_groups.insert(g_idx);
                        }
                        a.view.rebuild_active_page_rows();
                    }
                }
            }
        }),
        Action::Branch(key) => with_app(|a| {
            if !a.view.table.tree.closed.remove(&key) { a.view.table.tree.closed.insert(key); }
            a.view.rebuild_active_page_rows();
        }),
        Action::ColumnHeaderMenu | Action::ResizeColumn(_) | Action::HorizontalScrollBar | Action::VerticalScrollBar => {}
        Action::PerfGpuModeToggle => with_app(|a| {
            a.view.gpu_split_view = !a.view.gpu_split_view;
        }),
        Action::GpuSlotMenu(gpu_idx, slot_idx) => with_app(|a| {
            let pt = a.view.cursor.unwrap_or((360.0, 200.0));
            a.view.open_gpu_slot_menu(gpu_idx, slot_idx, pt);
        }),
        Action::GpuSlotSet(gpu_idx, slot_idx, eng_idx) => with_app(|a| {
            if let Some(g) = a.view.gpu_charts.get_mut(gpu_idx) {
                if slot_idx < 4 && eng_idx < g.engines.len() {
                    g.slots[slot_idx] = eng_idx;
                }
            }
        }),
        Action::ToggleColumn(ci) => with_app(|a| {
            if let Some(lv) = a.view.active_list_mut() {
                lv.toggle_column_visible(ci);
            }
            save_column_prefs(&a.view);
            a.request();
        }),
        Action::ResetColumnWidths => with_app(|a| {
            if let Some(lv) = a.view.active_list_mut() {
                lv.reset_column_widths();
            }
            save_column_prefs(&a.view);
        }),
        Action::ResourceValueMode(pct) => with_app(|a| {
            a.view.table.show_percent_values = pct;
            a.view.rebuild_active_page_rows();
        }),
        Action::Sort(col) => with_app(|a| {
            match a.view.page {
                TaskmgrPage::Details => {
                    a.view.details_list.sort_asc = if a.view.details_list.sort_col_idx == Some(col) {
                        !a.view.details_list.sort_asc
                    } else {
                        col <= 1
                    };
                    a.view.details_list.sort_col_idx = Some(col);
                    a.view.rebuild_active_page_rows();
                }
                TaskmgrPage::Processes => {
                    let q = a.view.search.text.clone();
                    a.view.table.sort(col, &q);
                    a.view.rebuild_active_page_rows();
                }
                _ => {
                    if let Some(lv) = a.view.active_list_mut() {
                        lv.toggle_sort(col);
                    }
                }
            }
        }),
        Action::Row(key) => with_app(|a| {
            a.view.select_process_key(key);
        }),
        Action::RowIdx(idx) => with_app(|a| match a.view.page {
            TaskmgrPage::Startup => {
                a.view.startup_selected = Some(idx);
                a.view.startup_list.select_row(idx, false);
            }
            TaskmgrPage::Users => {
                if let Some(u) = a.view.users.get(idx) {
                    a.view.user_selected = Some(u.session_id);
                    a.view.user_list.select_row(idx, false);
                }
            }
            TaskmgrPage::Services => {
                if let Some(s) = a.view.services.get(idx) {
                    a.view.service_selected = Some(s.name.clone());
                    a.view.service_list.select_row(idx, false);
                }
            }
            TaskmgrPage::AppHistory => {
                a.view.app_history_list.select_row(idx, false);
            }
            _ => {}
        }),
        Action::PerfSelect(idx) => with_app(|a| {
            a.view.perf_device = idx;
            a.view.perf_detail_scroll.jump_to(0.0);
        }),
        Action::JumpPerfDevice(idx) => with_app(|a| {
            a.view.perf_device = idx;
            a.view.perf_detail_scroll.jump_to(0.0);
            a.view.switch_page(TaskmgrPage::Performance);
        }),
        Action::PerfLogicalToggle => with_app(|a| {
            a.view.cpu_logical_view = !a.view.cpu_logical_view;
        }),
        Action::PickWindowStart => {
            with_app(|a| {
                a.view.picking_window = true;
                a.view.luma_menu.close();
                a.view.push_toast("取窗定位已启动", "点击桌面任意目标窗口以定位其进程（Esc 取消）", ToastTone::Info);
            });
            unsafe {
                let _ = SetCapture(h);
                if let Ok(cur) = LoadCursorW(None, IDC_CROSS) {
                    SetCursor(Some(cur));
                }
            }
        }
        Action::Suspend(suspend) => {
            let task = with_app(|a| active_task(a));
            if let Some(t) = task {
                match suspend_or_resume_process(&t, suspend) {
                    Ok(()) => with_app(|a| {
                        if suspend {
                            a.view.suspended_keys.insert(t.key);
                        } else {
                            a.view.suspended_keys.remove(&t.key);
                        }
                        if let Some(live) = a.view.table.data.tasks.iter_mut().find(|x| x.key == t.key) {
                            live.suspended = suspend;
                        }
                        a.view.rebuild_active_page_rows();
                        a.view.push_toast(
                            if suspend { "已挂起进程" } else { "已恢复进程" },
                            &format!("{} (PID {})", t.name, t.key.pid),
                            if suspend { ToastTone::Warning } else { ToastTone::Success },
                        );
                    }),
                    Err(e) => with_app(|a| a.view.push_toast("挂起/恢复失败", e, ToastTone::Error)),
                }
            }
        }
        Action::RestartProcess => {
            let task = with_app(|a| active_task(a));
            if let Some(t) = task {
                if let Some(path) = t.path.clone() {
                    match end_confirmed(&t) {
                        Ok(()) => {
                            let wpath = wide(&path.to_string_lossy());
                            let ok = shell_open(h, w!("open"), PCWSTR(wpath.as_ptr()), PCWSTR::null());
                            with_app(|a| {
                                if ok {
                                    a.view.push_toast("已重新启动进程", &t.name, ToastTone::Success);
                                    a.request();
                                } else {
                                    a.view.push_toast("重启失败", "原进程已结束，但无法重新启动可执行文件", ToastTone::Error);
                                }
                            });
                        }
                        Err(e) => with_app(|a| a.view.push_toast("重启进程失败", e, ToastTone::Error)),
                    }
                }
            }
        }
        Action::RunNewTask => with_app(|a| {
            a.view.open_run_dialog();
        }),
        Action::Properties => with_app(|a| {
            if let Some(t) = active_task(a) {
                a.view.table.select(Some(t.key));
                a.view.inspect(Tab::Summary);
            }
        }),
        Action::Inspect(tab) => with_app(|a| {
            a.view.inspect(tab);
            a.get_details(h);
        }),
        Action::Parent => with_app(|a| {
            if let Some(k) = a.view.parent() {
                a.view.table.select(Some(k));
                a.view.dismiss();
                a.view.rebuild_active_page_rows();
            }
        }),
        Action::Locate(k) => with_app(|a| {
            a.view.table.select(Some(k));
            a.view.dismiss();
            a.view.rebuild_active_page_rows();
        }),
        Action::Reveal => with_app(|a| {
            if let Some(k) = a.view.table.selected {
                if let Some(pos) = a.view.table.index(k) {
                    let task_idx = a.view.table.order[pos];
                    a.view.table.tree.reveal(task_idx, &a.view.table.data.tasks);
                }
                a.view.table.tree.active = true;
                a.view.settings.group_by_type = false;
                a.view.table.select(Some(k));
                a.view.dismiss();
                a.view.rebuild_active_page_rows();
            }
        }),
        Action::SwitchTo => {
            let pid = with_app(|a| active_task(a).map(|t| t.key.pid));
            if let Some(pid) = pid {
                if !switch_to_process_window(pid) {
                    with_app(|a| a.view.push_toast("无法切换", "该进程暂无可见主窗口", ToastTone::Warning));
                }
            }
        }
        Action::End => begin_end(false),
        Action::EndTree => begin_end(true),
        Action::Efficiency(enable) => {
            let task = with_app(|a| active_task(a));
            if let Some(t) = task {
                match set_efficiency_mode(&t, enable) {
                    Ok(()) => with_app(|a| {
                        a.view.push_toast(
                            if enable { "已开启效率模式" } else { "已关闭效率模式" },
                            &format!("{} (PID {})", t.name, t.key.pid),
                            ToastTone::Success,
                        );
                        a.request();
                    }),
                    Err(e) => with_app(|a| a.view.push_toast("设置效率模式失败", e, ToastTone::Error)),
                }
            }
        }
        Action::Priority(prio) => {
            let task = with_app(|a| active_task(a));
            if let Some(t) = task {
                match set_process_priority(t.key.pid, prio) {
                    Ok(()) => with_app(|a| {
                        a.view.push_toast(
                            "优先级已更新",
                            &format!("{} (PID {})", t.name, t.key.pid),
                            ToastTone::Success,
                        );
                        a.request();
                    }),
                    Err(e) => with_app(|a| a.view.push_toast("修改优先级失败", e, ToastTone::Error)),
                }
            }
        }
        Action::AffinityOpen => {
            with_app(|a| {
                if let Some(t) = active_task(a) {
                    match get_process_affinity(t.key.pid) {
                        Ok((proc_mask, sys_mask)) => {
                            let cores = (0..64).filter(|&i| (sys_mask >> i) & 1 != 0).collect::<Vec<_>>();
                            let items = cores
                                .into_iter()
                                .map(|c| (format!("CPU {c}"), (proc_mask >> c) & 1 != 0))
                                .collect();
                            a.view.affinity = Some(AffinityModal {
                                pid: t.key.pid,
                                name: t.name.clone(),
                                grid: LumaCheckGrid::new(format!("处理器相关性 · {}", t.name), items, 4),
                            });
                        }
                        Err(e) => a.view.push_toast("读取相关性失败", e, ToastTone::Error),
                    }
                }
            });
        }
        Action::AffinityToggle(idx) => with_app(|a| {
            if let Some(aff) = &mut a.view.affinity {
                if idx < 0 {
                    aff.grid.toggle_all();
                } else {
                    aff.grid.toggle_item(idx as usize);
                }
            }
        }),
        Action::AffinityApply => {
            let payload = with_app(|a| {
                a.view.affinity.take().map(|aff| {
                    let mut mask = 0usize;
                    for (i, (_, checked)) in aff.grid.items.iter().enumerate() {
                        if *checked && i < 64 {
                            mask |= 1usize << i;
                        }
                    }
                    (aff.pid, aff.name, mask)
                })
            });
            if let Some((pid, name, mask)) = payload {
                if mask == 0 {
                    with_app(|a| a.view.push_toast("相关性无效", "至少保留一个逻辑处理器", ToastTone::Warning));
                } else {
                    match set_process_affinity(pid, mask) {
                        Ok(()) => with_app(|a| {
                            a.view.push_toast("处理器相关性已应用", &format!("{name} (PID {pid})"), ToastTone::Success)
                        }),
                        Err(e) => with_app(|a| a.view.push_toast("设置相关性失败", e, ToastTone::Error)),
                    }
                }
            }
        }
        Action::CreateDump => {
            let task = with_app(|a| active_task(a));
            if let Some(t) = task {
                match create_dump_file(&t) {
                    Ok(path) => with_app(|a| {
                        a.view.push_toast(
                            "已创建转储文件",
                            &path.display().to_string(),
                            ToastTone::Success,
                        );
                    }),
                    Err(e) => with_app(|a| a.view.push_toast("创建转储失败", &e, ToastTone::Error)),
                }
            }
        }
        Action::WaitChain => {
            let task = with_app(|a| active_task(a));
            if let Some(t) = task {
                let report = analyze_wait_chain(t.key.pid);
                with_app(|a| {
                    a.view.dialog_state = Some(DialogState::WaitChain);
                    a.view.dialog.open_danger(
                        format!("分析等待链 · {} (PID {})", t.name, t.key.pid),
                        report,
                        "关闭",
                    );
                });
            }
        }
        Action::GoToDetails(pid) => with_app(|a| {
            let found = a
                .view
                .table
                .data
                .tasks
                .iter()
                .find(|t| t.key.pid == pid)
                .map(|t| t.key);
            if let Some(k) = found {
                a.view.select_process_key(k);
            }
            a.view.switch_page(TaskmgrPage::Details);
        }),
        Action::GoToServices(pid) => with_app(|a| {
            if !a.view.services_loaded {
                if let Ok(svcs) = list_all_services() {
                    a.view.services = svcs;
                    a.view.services_loaded = true;
                }
            }
            if let Some(s) = a.view.services.iter().find(|s| s.pid == pid) {
                a.view.service_selected = Some(s.name.clone());
            }
            a.view.search.text = pid.to_string();
            a.view.switch_page(TaskmgrPage::Services);
        }),
        Action::Folder => {
            let path = with_app(|a| active_task(a).and_then(|t| t.path));
            if let Some(path) = path {
                if !open_folder(h, &path) {
                    with_app(|a| a.view.push_toast("打开位置失败", "无法打开默认文件管理器", ToastTone::Error));
                }
            }
        }
        Action::OnlineSearch(query) => {
            let url = format!("https://www.bing.com/search?q={}", query.replace(' ', "+"));
            let wurl = wide(&url);
            shell_open(h, w!("open"), PCWSTR(wurl.as_ptr()), PCWSTR::null());
        }
        Action::Copy => {
            let text = with_app(|a| {
                if a.view.page == TaskmgrPage::Details {
                    a.view
                        .selected_row_copy_text()
                        .or_else(|| active_task(a).map(|t| t.info()))
                } else {
                    active_task(a)
                        .map(|t| t.info())
                        .or_else(|| a.view.selected_row_copy_text())
                }
            });
            if let Some(t) = text {
                let ok = copy_text(h, &t);
                with_app(|a| {
                    a.view.push_toast(
                        if ok { "已复制选中行" } else { "复制失败" },
                        "",
                        if ok { ToastTone::Success } else { ToastTone::Error },
                    );
                });
            }
        }
        Action::CopyPid => {
            let pid = with_app(|a| active_task(a).map(|t| t.key.pid.to_string()));
            if let Some(s) = pid {
                let _ = copy_text(h, &s);
            }
        }
        Action::CopyPath => {
            let path = with_app(|a| active_task(a).and_then(|t| t.path).map(|p| p.display().to_string()));
            if let Some(s) = path {
                let _ = copy_text(h, &s);
            }
        }
        Action::AppHistoryClear => with_app(|a| {
            a.view.app_history.clear();
            a.view.rebuild_active_page_rows();
            a.view.push_toast("已清除应用历史记录", "", ToastTone::Success);
        }),
        Action::StartupToggle(idx) => {
            let entry = with_app(|a| a.view.startups.get(idx).cloned());
            if let Some(e) = entry {
                match toggle_startup_app(&e) {
                    Ok(new_state) => with_app(|a| {
                        if let Some(item) = a.view.startups.get_mut(idx) {
                            item.enabled = new_state;
                        }
                        a.view.rebuild_active_page_rows();
                        a.request_startups();
                        a.view.push_toast(
                            if new_state { "已启用启动项" } else { "已禁用启动项" },
                            &e.name,
                            ToastTone::Success,
                        );
                    }),
                    Err(err) => with_app(|a| a.view.push_toast("修改启动项失败", &err, ToastTone::Error)),
                }
            }
        }
        Action::StartupFolder(idx) => {
            let cmd = with_app(|a| a.view.startups.get(idx).map(|s| s.command.clone()));
            if let Some(cmd) = cmd {
                let path = super::view::extract_startup_icon_path(&cmd).map(std::path::PathBuf::from);
                if let Some(path) = path.filter(|path| path.exists()) {
                    if !open_folder(h, &path) {
                        with_app(|a| a.view.push_toast("打开位置失败", "无法打开默认文件管理器", ToastTone::Error));
                    }
                } else {
                    with_app(|a| a.view.push_toast("路径未找到", "无法定位启动项文件", ToastTone::Warning));
                }
            }
        }
        Action::UserDisconnect(sid) => with_app(|a| {
            let name = a
                .view
                .users
                .iter()
                .find(|u| u.session_id == sid)
                .map(|u| u.user.clone())
                .unwrap_or_default();
            a.view.open_user_dialog(sid, name, false);
        }),
        Action::UserLogoff(sid) => with_app(|a| {
            let name = a
                .view
                .users
                .iter()
                .find(|u| u.session_id == sid)
                .map(|u| u.user.clone())
                .unwrap_or_default();
            a.view.open_user_dialog(sid, name, true);
        }),
        Action::ServiceStart(name) => {
            match control_service(&name, ServiceOp::Start) {
                Ok(()) => with_app(|a| {
                    if let Ok(svcs) = list_all_services() {
                        a.view.services = svcs;
                    }
                    a.view.rebuild_active_page_rows();
                    a.view.push_toast("服务已启动", &name, ToastTone::Success);
                }),
                Err(e) => with_app(|a| a.view.push_toast("启动服务失败", &e, ToastTone::Error)),
            }
        }
        Action::ServiceStop(name) => {
            match control_service(&name, ServiceOp::Stop) {
                Ok(()) => with_app(|a| {
                    if let Ok(svcs) = list_all_services() {
                        a.view.services = svcs;
                    }
                    a.view.rebuild_active_page_rows();
                    a.view.push_toast("服务已停止", &name, ToastTone::Success);
                }),
                Err(e) => with_app(|a| a.view.push_toast("停止服务失败", &e, ToastTone::Error)),
            }
        }
        Action::ServiceRestart(name) => {
            match control_service(&name, ServiceOp::Restart) {
                Ok(()) => with_app(|a| {
                    if let Ok(svcs) = list_all_services() {
                        a.view.services = svcs;
                    }
                    a.view.rebuild_active_page_rows();
                    a.view.push_toast("服务已重启", &name, ToastTone::Success);
                }),
                Err(e) => with_app(|a| a.view.push_toast("重启服务失败", &e, ToastTone::Error)),
            }
        }
        Action::OpenServicesMsc => {
            shell_open(h, w!("open"), w!("services.msc"), PCWSTR::null());
        }
        Action::SettingClick(item_idx, opt_idx) => {
            with_app(|a| {
                let Some(item) = a.view.setting_list.items.get(item_idx) else { return; };
                match item.id.as_str() {
                    "theme" => {
                        a.view.settings.follow_theme = opt_idx == 0;
                        a.view.dark = if opt_idx == 0 { resolve_global_dark_mode() } else { opt_idx == 2 };
                        a.view.settings.dark = a.view.dark;
                        theme(h, a.view.dark);
                    }
                    "speed" => {
                        a.view.settings.interval_ms = [500,1000,2000][opt_idx.min(2)];
                        a.view.interval = a.view.settings.interval_ms;
                        a.schedule(h);
                    }
                    "default_page" => a.view.settings.default_page = [0,1,5,6][opt_idx.min(3)],
                    "group_by_type" => {
                        a.view.settings.group_by_type = !a.view.settings.group_by_type;
                        if a.view.settings.group_by_type { a.view.table.tree.active = false; }
                        a.view.rebuild_active_page_rows();
                    }
                    "always_on_top" => {
                        a.view.settings.always_on_top = !a.view.settings.always_on_top;
                        set_topmost(h, a.view.settings.always_on_top);
                    }
                    "hide_min" => a.view.settings.hide_when_minimized = !a.view.settings.hide_when_minimized,
                    "motion" => a.view.settings.motion_mode = opt_idx.min(2),
                    _ => return,
                }
                tracing::debug!(item=item_idx, option=opt_idx, "taskmgr preference");
                a.view.sync_settings_ui();
                save_preferences(&mut a.view);
            });
        }
        Action::DialogConfirm => {
            let (state, run_cmd) = with_app(|a| {
                if !a.view.dialog.confirm_allowed() {
                    return (None, String::new());
                }
                let run_cmd = if matches!(a.view.dialog_state, Some(DialogState::RunNewTask)) {
                    a.view
                        .dialog
                        .prompt_input
                        .as_ref()
                        .map(|f| f.text.trim().to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                a.view.dialog.close();
                (a.view.dialog_state.take(), run_cmd)
            });
            if let Some(st) = state {
                match st {
                    DialogState::EndTask(plan) => {
                        let root_name = plan.targets.first().map(|t| t.name.clone()).unwrap_or_default();
                        let root_pid = plan.targets.first().map(|t| t.key.pid).unwrap_or(0);
                        match execute_end_plan(&plan) {
                            Ok(_) => with_app(|a| {
                                a.view.push_toast("已结束任务", &format!("{root_name} (PID {root_pid})"), ToastTone::Success);
                                a.request();
                            }),
                            Err(EndError::Changed(reason)) => {
                                with_app(|a| {
                                    a.view.push_toast("结束已中止", &reason, ToastTone::Warning);
                                    a.request();
                                });
                                begin_end(false);
                            }
                            Err(e) => with_app(|a| a.view.push_toast("结束任务失败", e.message(), ToastTone::Error)),
                        }
                    }
                    DialogState::EndTree(plan) => {
                        let root_name = plan.targets.first().map(|t| t.name.clone()).unwrap_or_default();
                        match execute_end_plan(&plan) {
                            Ok(cnt) => with_app(|a| {
                                a.view.push_toast(
                                    "已结束进程树",
                                    &format!("{root_name}（共终止 {cnt} 个进程）"),
                                    ToastTone::Success,
                                );
                                a.request();
                            }),
                            Err(EndError::Changed(reason)) => {
                                with_app(|a| {
                                    a.view.push_toast("结束已中止", &reason, ToastTone::Warning);
                                    a.request();
                                });
                                begin_end(true);
                            }
                            Err(e) => with_app(|a| a.view.push_toast("结束进程树失败", e.message(), ToastTone::Error)),
                        }
                    }
                    DialogState::RunNewTask => {
                        let cmd = run_cmd;
                        if !cmd.is_empty() {
                            let mut parts = cmd.splitn(2, char::is_whitespace);
                            let exe = parts.next().unwrap_or("");
                            let args = parts.next().unwrap_or("");
                            let w_exe = wide(exe);
                            let w_args = wide(args);
                            let ok = shell_open(
                                h,
                                w!("open"),
                                PCWSTR(w_exe.as_ptr()),
                                if args.is_empty() {
                                    PCWSTR::null()
                                } else {
                                    PCWSTR(w_args.as_ptr())
                                },
                            );
                            with_app(|a| {
                                if ok {
                                    a.view.push_toast("已启动任务", &cmd, ToastTone::Success);
                                    a.request();
                                } else {
                                    a.view.push_toast("启动失败", &format!("找不到「{cmd}」"), ToastTone::Error);
                                }
                            });
                        }
                    }
                    DialogState::UserDisconnect(sid, name) => match disconnect_session(sid) {
                        Ok(()) => with_app(|a| {
                            a.view.push_toast("已断开会话", &name, ToastTone::Success);
                            a.request();
                        }),
                        Err(e) => with_app(|a| a.view.push_toast("断开会话失败", e, ToastTone::Error)),
                    },
                    DialogState::UserLogoff(sid, name) => match logoff_session(sid) {
                        Ok(()) => with_app(|a| {
                            a.view.push_toast("已注销会话", &name, ToastTone::Success);
                            a.request();
                        }),
                        Err(e) => with_app(|a| a.view.push_toast("注销会话失败", e, ToastTone::Error)),
                    },
                    DialogState::WaitChain => {}
                }
            }
        }
        Action::DialogCancel => with_app(|a| {
            a.view.dialog.close();
            a.view.dialog_state = None;
        }),
        Action::ToastClose(id) => with_app(|a| {
            a.view.toasts.dismiss(id);
        }),
        Action::Dismiss => with_app(|a| a.view.dismiss()),
        Action::Ignore | Action::Scroll => {}
    }
    with_app(|a| {
        a.animate(h);
        a.invalidate(h);
    });
}

fn track(h: HWND) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: h,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

extern "system" fn wnd(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use luma_ui::touch::{self, Mode};
    let mode = touch::target_point(h, msg, wp).and_then(|((x, y), scale)| {
        with_app(|a| {
            if a.modal || a.view.luma_menu.is_visible() { return Some(Mode::Scroll); }
            let action = a.view.action_at((x as f32 / scale, y as f32 / scale));
            Some(match action {
                Some(Action::Scroll | Action::HorizontalScrollBar | Action::ResizeColumn(_)) => Mode::Drag,
                Some(Action::Row(k) | Action::Branch(k)) => Mode::ContextTarget(touch::target_key(k)),
                _ => Mode::ContextTarget(touch::target_key(format!("{action:?}"))),
            })
        })
    }).unwrap_or(Mode::Scroll);
    if let Some(result) = touch::handle(h, msg, wp, lp, mode) { return result; }
    unsafe {
        match msg {
            TO_TRAY => {
                if IsIconic(h).as_bool() && IsWindowVisible(h).as_bool()
                    && with_app(|a| a.view.settings.hide_when_minimized) {
                    if tray_icon(h, true) {
                        let _ = ShowWindow(h, SW_HIDE);
                    } else {
                        tracing::warn!("taskmgr tray unavailable, retaining minimized window");
                    }
                }
            }
            TRAY_EVENT if wp.0 == 1 && matches!(lp.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP | 0x400 | 0x401) => {
                tray_icon(h, false);
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
            WM_NCCALCSIZE => {
                if wp.0 != 0 {
                    if IsZoomed(h).as_bool() {
                        let params = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                        let pad = GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                        params.rgrc[0].left += pad;
                        params.rgrc[0].top += pad;
                        params.rgrc[0].right -= pad;
                        params.rgrc[0].bottom -= pad;
                    }
                    return LRESULT(0);
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
            WM_NCACTIVATE => {
                // Prevent DefWindowProcW from repainting the native Win32 caption bar & icon on focus changes
                return LRESULT(1);
            }
            WM_NCHITTEST => {
                let mut rc = RECT::default();
                let _ = GetWindowRect(h, &mut rc);
                let x = (lp.0 & 0xFFFF) as i16 as i32;
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
                if !IsZoomed(h).as_bool() {
                    let border = 6;
                    let left = x - rc.left < border;
                    let right = rc.right - x < border;
                    let top = y - rc.top < border;
                    let bottom = rc.bottom - y < border;
                    if top && left { return LRESULT(HTTOPLEFT as isize); }
                    if top && right { return LRESULT(HTTOPRIGHT as isize); }
                    if bottom && left { return LRESULT(HTBOTTOMLEFT as isize); }
                    if bottom && right { return LRESULT(HTBOTTOMRIGHT as isize); }
                    if left { return LRESULT(HTLEFT as isize); }
                    if right { return LRESULT(HTRIGHT as isize); }
                    if top { return LRESULT(HTTOP as isize); }
                    if bottom { return LRESULT(HTBOTTOM as isize); }
                }
                let is_caption = with_app(|a| {
                    if a.view.picking_window
                        || a.view.luma_menu.is_visible()
                        || a.view.dialog.is_visible()
                        || a.view.sheet.is_some()
                        || a.view.affinity.is_some()
                    {
                        return false;
                    }
                    let mut pt = POINT { x, y };
                    let _ = ScreenToClient(h, &mut pt);
                    let scale = (a.dpi / 96.0).max(1.0);
                    let cx = pt.x as f32 / scale;
                    let cy = pt.y as f32 / scale;
                    match a.view.action_at((cx, cy)) {
                        Some(Action::TitleDrag) => true,
                        None => cy < 44.0,
                        _ => false,
                    }
                });
                if is_caption {
                    return LRESULT(HTCAPTION as isize);
                }
                return LRESULT(HTCLIENT as isize);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                with_app(|a| a.paint(h));
                return LRESULT(0);
            }
            DATA => with_app(|a| {
                a.receive();
                a.animate(h);
            }),
            DETAIL => with_app(|a| {
                if let Some(r) = &a.reader {
                    r.receive(a.view.sheet.as_mut());
                }
                a.animate(h);
            }),
            STARTUP_DATA => with_app(|a| {
                a.receive_startups();
                a.animate(h);
                a.invalidate(h);
            }),
            WM_TIMER => match wp.0 {
                AUTO => with_app(|a| {
                    if !a.view.paused && !a.minimized {
                        a.request();
                    }
                }),
                ANIM => with_app(|a| a.tick(h)),
                _ => {}
            },
            WM_SIZE => {
                let min = wp.0 as u32 == SIZE_MINIMIZED;
                with_app(|a| {
                    a.minimized = min;
                    if min {
                        if a.view.settings.hide_when_minimized {
                            let _ = PostMessageW(Some(h), TO_TRAY, WPARAM(0), LPARAM(0));
                        }
                        a.stop(h);
                        let _ = KillTimer(Some(h), AUTO);
                    } else {
                        a.size(
                            h,
                            ((lp.0 as u32) & 0xffff, (lp.0 as u32) >> 16),
                            GetDpiForWindow(h).max(96) as f32,
                        );
                        a.schedule(h);
                        a.animate(h);
                    }
                });
            }
            WM_DPICHANGED => {
                luma_ui::set_window_icons(h);
                let rect = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                with_app(|a| {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(h, &mut rc);
                    a.size(h, (rc.right as u32, rc.bottom as u32), (wp.0 as u32 & 0xffff) as f32);
                });
            }
            WM_SETTINGCHANGE => {
                luma_ui::set_os_reduce_motion(luma_ui::motion::query_os_reduce_motion());
                sync_global_theme(h);
            }
            WM_SETCURSOR => {
                let picking = with_app(|a| a.view.picking_window);
                if picking {
                    if let Ok(cur) = LoadCursorW(None, IDC_CROSS) {
                        SetCursor(Some(cur));
                        return LRESULT(1);
                    }
                }
                if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                    let is_resize = with_app(|a| {
                        a.view.active_list_mut().is_some_and(|lv| lv.active_resize.is_some())
                            || a.view
                                .cursor
                                .and_then(|pt| a.view.action_at(pt))
                                .is_some_and(|act| matches!(act, Action::ResizeColumn(_)))
                    });
                    if is_resize {
                        if let Ok(cur) = LoadCursorW(None, IDC_SIZEWE) {
                            SetCursor(Some(cur));
                            return LRESULT(1);
                        }
                    }
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
            WM_MOUSEHWHEEL => {
                let delta = ((wp.0 >> 16) as i16) as f32 / WHEEL_DELTA as f32 * 72.;
                with_app(|a| {
                    if let Some(lv) = a.view.active_list_mut() {
                        if lv.scroll_x_by(delta) {
                            a.invalidate(h);
                        }
                    }
                });
            }
            WM_MOUSEWHEEL => {
                let delta = touch::scroll_dip(h).unwrap_or(((wp.0 >> 16) as i16) as f32 / WHEEL_DELTA as f32 * 72.);
                let shift = (wp.0 & 0x0004) != 0;
                with_app(|a| {
                    if shift {
                        if let Some(lv) = a.view.active_list_mut() {
                            if lv.scroll_x_by(-delta) {
                                a.invalidate(h);
                            }
                        }
                    } else if let Some((x, y)) = touch::client_point(h) {
                        let old = a.view.cursor.replace((x as f32 * 96. / a.dpi, y as f32 * 96. / a.dpi));
                        let changed = a.view.wheel(delta);
                        a.view.cursor = old;
                        if changed { a.animate(h); } else { touch::stop_scroll(h); }
                    } else if a.view.wheel(delta) {
                        a.animate(h);
                    }
                });
            }
            WM_MOUSEMOVE => {
                track(h);
                with_app(|a| {
                    let (x, y) = point(lp, a.dpi);
                    a.view.hover(Some((x, y)));
                    if a.prompt_drag {
                        if a.run_prompt_drag_to(x) {
                            a.invalidate(h);
                        }
                    } else if a.view.pressed == Some(Action::Scroll) && a.view.drag(y) {
                        a.animate(h);
                    }
                });
            }
            LEAVE => with_app(|a| a.view.hover(None)),
            WM_LBUTTONDBLCLK => {
                let prompt_handled = with_app(|a| {
                    let (x, y) = point(lp, a.dpi);
                    let Some(idx) = a.run_prompt_hit_index(x, y) else {
                        return false;
                    };
                    let Some(field) = a.view.dialog.prompt_input.as_mut() else {
                        return false;
                    };
                    field.select_word_at(idx);
                    a.prompt_drag = false;
                    a.invalidate(h);
                    true
                });
                if prompt_handled {
                    return LRESULT(0);
                }
                let maybe = with_app(|a| {
                    let (x, y) = point(lp, a.dpi);
                    a.view.action_at((x, y))
                });
                match maybe {
                    Some(Action::Row(k)) => {
                        with_app(|a| a.view.select_process_key(k));
                        act(h, Action::Properties);
                    }
                    Some(Action::TitleDrag) => act(h, Action::TitleBtn(TitleBarButton::MaximizeRestore)),
                    _ => {}
                }
            }
            WM_RBUTTONUP => {
                let prompt_pt = with_app(|a| {
                    let (x, y) = point(lp, a.dpi);
                    a.run_prompt_hit_index(x, y).map(|_| (x, y))
                });
                if let Some(pt) = prompt_pt {
                    let has_clip = paste_text(h).is_some();
                    with_app(|a| a.view.open_run_context_menu(pt, has_clip));
                    return LRESULT(0);
                }
                let (pt, hit) = with_app(|a| {
                    let (x, y) = point(lp, a.dpi);
                    ((x, y), a.view.action_at((x, y)))
                });
                let has_clip = matches!(hit, Some(Action::Search)) && paste_text(h).is_some();
                with_app(|a| match (a.view.page, hit) {
                    (_, Some(Action::Search)) => {
                        a.view.open_search_context_menu(pt, has_clip);
                    }
                    (
                        _,
                        Some(
                            Action::ColumnHeaderMenu
                            | Action::Sort(_)
                            | Action::ResizeColumn(_),
                        ),
                    ) => {
                        a.view.open_column_header_menu(pt);
                    }
                    (TaskmgrPage::Processes | TaskmgrPage::Details, Some(Action::Row(k) | Action::Branch(k))) => {
                        a.view.open_process_menu(k, pt);
                    }
                    (TaskmgrPage::Startup, Some(Action::RowIdx(idx))) => {
                        a.view.open_startup_menu(idx, pt);
                    }
                    (TaskmgrPage::Users, Some(Action::RowIdx(idx))) => {
                        if let Some(u) = a.view.users.get(idx) {
                            a.view.open_user_menu(u.session_id, pt);
                        }
                    }
                    (TaskmgrPage::Services, Some(Action::RowIdx(idx))) => {
                        if let Some(s) = a.view.services.get(idx) {
                            let name = s.name.clone();
                            a.view.open_service_menu(&name, pt);
                        }
                    }
                    _ => {}
                });
            }
            WM_LBUTTONDOWN => {
                let was_picking = with_app(|a| {
                    if a.view.picking_window {
                        a.view.picking_window = false;
                        true
                    } else {
                        false
                    }
                });
                if was_picking {
                    if GetCapture() == h {
                        let _ = ReleaseCapture();
                    }
                    let mut sp = POINT::default();
                    let found = if let Some((x, y)) = touch::client_point(h) {
                        sp = POINT { x, y };
                        ClientToScreen(h, &mut sp).as_bool()
                    } else { GetCursorPos(&mut sp).is_ok() };
                    if found {
                        if let Some(pid) = pick_process_at_screen_point(sp.x, sp.y) {
                            with_app(|a| {
                                if let Some(t) = a.view.table.data.tasks.iter().find(|t| t.key.pid == pid).cloned() {
                                    a.view.search.clear();
                                    a.view.select_process_key(t.key);
                                    a.view.rebuild_active_page_rows();
                                    if a.view.page == TaskmgrPage::Processes {
                                        if let Some(pos) = a.view.proc_group_rows.iter().position(|k| *k == Some(t.key)) {
                                            let target_y = (pos as f32 * 30.0 - 90.0).max(0.0);
                                            let max_s = a.view.table.list.scroll.max_scroll;
                                            a.view.table.list.scroll.spring.set_target(target_y.min(max_s));
                                        }
                                    } else if a.view.page == TaskmgrPage::Details {
                                        if let Some(pos) = a.view.details_order.iter().position(|&i| a.view.table.data.tasks[i].key == t.key) {
                                            let target_y = (pos as f32 * 30.0 - 90.0).max(0.0);
                                            let max_s = a.view.details_list.scroll.max_scroll;
                                            a.view.details_list.scroll.spring.set_target(target_y.min(max_s));
                                        }
                                    }
                                    a.view.push_toast(
                                        "已定位目标窗口进程",
                                        &format!("{} (PID {})", t.name, pid),
                                        ToastTone::Success,
                                    );
                                } else {
                                    a.view.push_toast("未找到进程", &format!("PID {pid} 不在当前快照中"), ToastTone::Warning);
                                }
                            });
                        } else {
                            with_app(|a| a.view.push_toast("未拾取到外部窗口", "请点击其他应用窗口", ToastTone::Warning));
                        }
                    }
                    with_app(|a| {
                        a.animate(h);
                        a.invalidate(h);
                    });
                    return LRESULT(0);
                }
                let menu_act = with_app(|a| {
                    if a.modal {
                        return None;
                    }
                    let (x, y) = point(lp, a.dpi);
                    if a.view.luma_menu.open || a.view.luma_menu.is_visible() {
                        match a.view.luma_menu.handle_click(x, y) {
                            luma_ui::MenuClickResult::Action(id) => {
                                return Some(a.view.menu_action_from_id(&id));
                            }
                            luma_ui::MenuClickResult::KeepOpen => return Some(None),
                            luma_ui::MenuClickResult::Outside => {
                                a.view.luma_menu.close();
                                return Some(None);
                            }
                        }
                    }
                    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                    if a.run_prompt_press(x, y, shift) {
                        let _ = SetCapture(h);
                        return Some(None);
                    }
                    a.view.press((x, y));
                    if a.view.dialog.is_visible() {
                        a.animate(h);
                        a.invalidate(h);
                    }
                    if a.view.pressed == Some(Action::TitleDrag) {
                        a.view.pressed = None;
                        return Some(Some(Action::TitleDrag));
                    }
                    None
                });
                if let Some(maybe_act) = menu_act {
                    if let Some(a) = maybe_act {
                        act(h, a);
                    }
                } else {
                    let _ = SetCapture(h);
                }
            }
            WM_LBUTTONUP => {
                let prompt_drag = with_app(|a| {
                    let drag = a.prompt_drag;
                    a.prompt_drag = false;
                    drag
                });
                if prompt_drag {
                    if GetCapture() == h {
                        let _ = ReleaseCapture();
                    }
                    with_app(|a| a.invalidate(h));
                    return LRESULT(0);
                }
                let clicked = with_app(|a| {
                    let was_resize = matches!(a.view.pressed, Some(Action::ResizeColumn(_)));
                    let (x, y) = point(lp, a.dpi);
                    let res = a.view.release((x, y));
                    if a.view.dialog.is_visible() {
                        a.animate(h);
                        a.invalidate(h);
                    }
                    if was_resize {
                        save_column_prefs(&a.view);
                    }
                    res
                });
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                if let Some(a) = clicked {
                    act(h, a);
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => with_app(|a| {
                a.prompt_drag = false;
                a.view.cancel();
            }),
            WM_KILLFOCUS => with_app(|a| {
                a.prompt_drag = false;
                a.view.luma_menu.close();
                a.view.cancel();
                a.view.search.set_focused(false);
                if let Some(s) = &mut a.view.sheet {
                    s.filter.set_focused(false);
                }
                a.high = None;
            }),
            WM_KEYDOWN => {
                if VIRTUAL_KEY(wp.0 as u16) == VK_ESCAPE && with_app(|a| a.view.picking_window) {
                    with_app(|a| {
                        a.view.picking_window = false;
                        a.view.push_toast("已取消取窗定位", "", ToastTone::Info);
                    });
                    if GetCapture() == h {
                        let _ = ReleaseCapture();
                    }
                    with_app(|a| a.invalidate(h));
                    return LRESULT(0);
                }
                if let Some(a) = with_app(|app| app.key(wp.0 as u16, lp.0 & (1 << 30) != 0)) {
                    act(h, a);
                }
            }
            WM_CHAR => with_app(|a| a.input(wp.0 as u16)),
            WM_IME_CHAR => with_app(|a| a.input(wp.0 as u16)),
            WM_DESTROY => {
                if with_app(|a| a.view.settings.hide_when_minimized) { tray_icon(h, false); }
                for id in [AUTO, ANIM] {
                    let _ = KillTimer(Some(h), id);
                }
                APP.with(|a| a.borrow_mut().take());
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {
                if luma_ui::theme::colors_changed(msg) {
                    with_app(|a| a.invalidate(h));
                    return LRESULT(0);
                }
                if msg >= 0xC000 && msg == RegisterWindowMessageW(w!("TaskbarCreated")) && !IsWindowVisible(h).as_bool()
                    && IsIconic(h).as_bool() && with_app(|a| a.view.settings.hide_when_minimized)
                    && !tray_icon(h, true) {
                    let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
                }
                let reload_msg = reload_shell_config_msg();
                if reload_msg != 0 && msg == reload_msg {
                    sync_global_theme(h);
                    return LRESULT(0);
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
        }
        with_app(|a| {
            a.animate(h);
            a.invalidate(h);
        });
        LRESULT(0)
    }
}

pub fn run() -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        luma_ui::set_os_reduce_motion(luma_ui::motion::query_os_reduce_motion());
        let class = w!("LumaTaskManagerWindow");
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let wc = WNDCLASSW {
            hIcon: luma_ui::application_icon().unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: Some(wnd),
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let scale = GetDpiForSystem().max(96) as f32 / 96.;
        let width = ((1180. * scale) as i32).min(GetSystemMetrics(SM_CXSCREEN) - 32);
        let height = ((800. * scale) as i32).min(GetSystemMetrics(SM_CYSCREEN) - 72);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Luma 任务管理器"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?;
        luma_ui::set_window_icons(hwnd);
        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner_pref).cast(),
            size_of::<u32>() as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        // Force Win32 to fire WM_NCCALCSIZE(wparam=1) immediately so native titlebar & icon disappear completely
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
        let app = App::new(hwnd)?;
        theme(hwnd, app.view.dark);
        if app.view.settings.always_on_top { set_topmost(hwnd,true); }
        app.schedule(hwnd);
        APP.with(|a| *a.borrow_mut() = Some(app));
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(windows::core::Error::from_thread()),
                0 => break,
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_ignore_invalid_values() {
        let data = "theme=light\npage=5\nmotion=0\ninterval=2000\ngroup=false\ntop=true\ntray=true\n";
        let s = parse_preferences(data);
        assert!(!s.follow_theme && !s.dark && s.always_on_top && s.hide_when_minimized);
        assert_eq!(preferences(&parse_preferences(&preferences(&s))), preferences(&s));
        assert_eq!(s.default_page,5);
        let s = parse_preferences("theme=old\npage=999\nmotion=4\ninterval=0\n");
        assert!(s.follow_theme && s.group_by_type);
        assert_eq!((s.default_page,s.interval_ms,s.motion_mode),(0,1000,2));
    }

    #[test]
    fn parses_shell_config_theme_mode_values() {
        assert_eq!(
            parse_shell_config_theme_mode(r#"{"theme_mode": "Light", "other": 1}"#),
            Some("Light")
        );
        assert_eq!(
            parse_shell_config_theme_mode(r#"{"a":true,"theme_mode":"Dark"}"#),
            Some("Dark")
        );
        assert_eq!(
            parse_shell_config_theme_mode(r#"{"theme_mode": "System"}"#),
            Some("System")
        );
        assert_eq!(parse_shell_config_theme_mode(r#"{"other": "Dark"}"#), None);
    }
    #[test]
    fn incoming_old_sample_cannot_overwrite_paused_table() {
        let (tx, _) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::sync_channel(2);
        let (startup_tx, _) = mpsc::sync_channel(1);
        let (_, startup_rx) = mpsc::sync_channel(1);
        let mut app = App {
            view: View::default(),
            reader: None,
            canvas: None,
            dpi: 96.,
            size: (800, 600),
            tx,
            rx,
            startup_tx,
            startup_rx,
            epoch: 1,
            last: None,
            frame_interval: 0,
            modal: false,
            minimized: false,
            high: None,
            prompt_drag: false,
            cmdline_flag: Arc::new(AtomicBool::new(false)),
        };
        app.view.paused = true;
        results
            .send((
                0,
                Ok(Sample {
                    cores: 8,
                    ..Default::default()
                }),
            ))
            .unwrap();
        app.receive();
        assert_eq!(app.view.table.data.cores, 0);
        results
            .send((
                1,
                Ok(Sample {
                    cores: 12,
                    ..Default::default()
                }),
            ))
            .unwrap();
        app.receive();
        assert_eq!(app.view.table.data.cores, 12);
        app.view.search.set_focused(true);
        app.input(0xD83D);
        app.input(0xDCBB);
        assert_eq!(app.view.search.text, "💻");
    }

    #[test]
    fn signed_dpi_coordinates() {
        assert_eq!(point(LPARAM((180 << 16) | 0xffe2), 144.), (-20., 120.))
    }
}
