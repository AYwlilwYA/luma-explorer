use platform_win32::{log_input_event, read_window_pid_tid};
use std::collections::HashMap;
use std::sync::{
    Condvar, Mutex, OnceLock,
    mpsc::{self, SyncSender},
};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, IsWindowEnabled, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, GW_ENABLEDPOPUP, GWL_EXSTYLE,
        GetForegroundWindow, GetLastActivePopup, GetWindow, GetWindowLongPtrW,
        GetWindowThreadProcessId, HWND_TOP, IsHungAppWindow, IsIconic, IsWindowVisible,
        SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SW_MINIMIZE, SW_RESTORE,
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW,
        SetForegroundWindow, SetWindowPos, ShowWindowAsync,
        WM_NULL, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    },
};

/// Dummy injected key tag matching `platform_win32::input_hooks::MY_SHELL_INJECTED_TAG` ("SHEL").
const SHELL_INJECTED_EXTRA_INFO: usize = 0x5348_454C;
/// Maximum age before a queued focus request is discarded as stale (raised from 500ms in r266
/// so slow targets under load are not silently dropped while still guarding against old bursts).
const FOCUS_STALE_MS: u128 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeAction {
    Minimize,
    Restore,
    Focus,
    AlreadyMinimized,
}

// 请求入队后若外部已完成最小化，不再提交或反向还原。
fn native_action(minimize: bool, iconic: bool, enabled: bool) -> NativeAction {
    match (minimize, iconic, enabled) {
        (true, true, _) => NativeAction::AlreadyMinimized,
        (true, false, true) => NativeAction::Minimize,
        (false, true, _) => NativeAction::Restore,
        _ => NativeAction::Focus,
    }
}

// 将图标中心转换成系统最小化标题条在对应工作区的左上角。
fn min_origin(
    icon: shell_protocol::Rect,
    inset: (i32, i32),
    size: (i32, i32),
) -> Option<(i32, i32)> {
    if icon.is_empty() || size.0 <= 0 || size.1 <= 0 {
        return None;
    }
    let axis = |a: i32, b: i32, shift: i32, width: i32| {
        let coord = (a as i64 + b as i64) / 2 - shift as i64 - (width / 2) as i64;
        i32::try_from(coord).ok()
    };
    Some((
        axis(icon.left, icon.right, inset.0, size.0)?,
        axis(icon.top, icon.bottom, inset.1, size.1)?,
    ))
}

// 从目标屏工作区和窗口 DPI 求最小化坐标。
fn native_position(hwnd: HWND, icon: shell_protocol::Rect) -> Option<((i32, i32), (i32, i32))> {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::*,
        },
    };
    unsafe {
        if !IsWindowVisible(hwnd).as_bool()
            || IsHungAppWindow(hwnd).as_bool()
            || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0
                != 0
            || GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 != 0
        {
            return None;
        }
        let r = RECT {
            left: icon.left,
            top: icon.top,
            right: icon.right,
            bottom: icon.bottom,
        };
        let monitor = MonitorFromRect(&r, MONITOR_DEFAULTTONULL);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let dpi = GetDpiForWindow(hwnd);
        if monitor.0.is_null() || dpi == 0 || !GetMonitorInfoW(monitor, &mut mi).as_bool() {
            return None;
        }
        let size = (
            GetSystemMetricsForDpi(SM_CXMINIMIZED, dpi),
            GetSystemMetricsForDpi(SM_CYMINIMIZED, dpi),
        );
        let inset = (
            mi.rcWork.left - mi.rcMonitor.left,
            mi.rcWork.top - mi.rcMonitor.top,
        );
        Some((min_origin(icon, inset, size)?, size))
    }
}

// 只接受可见且可用的最小化按钮屏幕矩形。
fn caption_contains(r: windows::Win32::Foundation::RECT, state: u32, x: i32, y: i32) -> bool {
    const UNAVAILABLE: u32 = 1;
    const INVISIBLE: u32 = 0x8000;
    const OFFSCREEN: u32 = 0x10000;
    state & (UNAVAILABLE | INVISIBLE | OFFSCREEN) == 0
        && x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

// 最小化按钮只对前台普通或最大化窗口生效，不再依赖异步线程读到按键仍按住。
fn caption_valid(show: u32, active: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMAXIMIZED, SW_SHOWNORMAL};
    active
        && (show == SW_SHOWNORMAL.0 as u32 || show == SW_SHOWMAXIMIZED.0 as u32)
}

#[derive(Clone, Copy)]
enum MinTargetSource {
    Caption { x: i32, y: i32 },
    Layout { trigger: &'static str },
}

impl MinTargetSource {
    fn label(self) -> &'static str {
        match self {
            Self::Caption { .. } => "caption",
            Self::Layout { trigger } => trigger,
        }
    }
}

struct MinTargetJob {
    raw: isize,
    owner: (u32, u32),
    wid: shell_protocol::WindowId,
    icon: shell_protocol::Rect,
    source: MinTargetSource,
    queued: Instant,
}

// 最新目标覆盖旧的布局同步；标题栏首点任务优先于后台布局同步，避免快速点击被冲掉。
struct MinTargetQueue {
    slot: Mutex<Option<MinTargetJob>>,
    cv: Condvar,
}

impl MinTargetQueue {
    fn new() -> Self {
        Self {
            slot: Mutex::new(None),
            cv: Condvar::new(),
        }
    }

    fn push(&self, job: MinTargetJob) {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let keep_caption = matches!(g.as_ref().map(|j| j.source), Some(MinTargetSource::Caption { .. }))
            && matches!(job.source, MinTargetSource::Layout { .. });
        if !keep_caption {
            *g = Some(job);
        }
        self.cv.notify_one();
    }

    fn take_blocking(&self) -> MinTargetJob {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(job) = g.take() {
                return job;
            }
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

fn min_target_queue(
    registry: &std::sync::Arc<platform_win32::WindowIdRegistry>,
) -> Option<&'static std::sync::Arc<MinTargetQueue>> {
    static QUEUE: OnceLock<Option<std::sync::Arc<MinTargetQueue>>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let q = std::sync::Arc::new(MinTargetQueue::new());
            let q_bg = std::sync::Arc::clone(&q);
            let reg = std::sync::Arc::clone(registry);
            std::thread::Builder::new()
                .name("luma-min-target".into())
                .spawn(move || loop {
                    let job = q_bg.take_blocking();
                    process_min_target(job, &reg);
                })
                .ok()
                .map(|_| q)
        })
        .as_ref()
}

fn push_min_target(
    job: MinTargetJob,
    registry: &std::sync::Arc<platform_win32::WindowIdRegistry>,
) -> bool {
    let Some(q) = min_target_queue(registry) else {
        log_input_event(
            "minimize",
            &format!("native_caption_skip hwnd=0x{:X} source={} reason=worker_unavailable",
                job.raw as usize, job.source.label()),
        );
        return false;
    };
    q.push(job);
    true
}

fn process_min_target(job: MinTargetJob, registry: &platform_win32::WindowIdRegistry) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let hwnd = HWND(job.raw as *mut _);
    let source = job.source.label();
    let elapsed_ms = job.queued.elapsed().as_millis();
    let max_age = match job.source {
        MinTargetSource::Caption { .. } => 1200,
        MinTargetSource::Layout { .. } => 2000,
    };
    let skip = |reason: &str| {
        log_input_event(
            "minimize",
            &format!(
                "native_caption_skip hwnd=0x{:X} source={source} reason={reason} elapsed_ms={elapsed_ms} icon={},{},{},{}",
                job.raw as usize, job.icon.left, job.icon.top, job.icon.right, job.icon.bottom
            ),
        );
    };
    if elapsed_ms > max_age {
        skip("stale");
        return;
    }
    if !handoff_identity_ok(registry, job.wid, hwnd, job.owner) {
        skip("identity");
        return;
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            skip("iconic");
            return;
        }
        if GetForegroundWindow() != hwnd {
            skip("not_foreground");
            return;
        }
    }
    match job.source {
        MinTargetSource::Caption { x, y } => {
            let mut bar = TITLEBARINFOEX {
                cbSize: size_of::<TITLEBARINFOEX>() as u32,
                ..Default::default()
            };
            if unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_GETTITLEBARINFOEX,
                    WPARAM(0),
                    LPARAM((&mut bar as *mut TITLEBARINFOEX) as isize),
                    SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                    24,
                    None,
                )
                .0 == 0
            } || !caption_contains(bar.rgrect[2], bar.rgstate[2], x, y)
            {
                skip("caption_moved");
                return;
            }
        }
        MinTargetSource::Layout { .. } => {
            // 布局主动同步只在没有按键交互时写入，避免干扰正在进行的点击或拖拽。
            if platform_win32::is_left_mouse_button_down() {
                skip("pointer_down");
                return;
            }
            let up = platform_win32::last_lbutton_up_ms();
            let tick = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
            if up != 0 && tick.wrapping_sub(up) < 120 {
                skip("recent_click");
                return;
            }
        }
    }
    let Some(((min_x, min_y), _)) = native_position(hwnd, job.icon) else {
        skip("no_native_position");
        return;
    };
    apply_min_target(&job, registry, min_x, min_y, source, elapsed_ms, &skip);
}

fn apply_min_target(
    job: &MinTargetJob,
    registry: &platform_win32::WindowIdRegistry,
    x: i32,
    y: i32,
    source: &str,
    elapsed_ms: u128,
    skip: &impl Fn(&str),
) {
    use windows::Win32::{
        Foundation::POINT,
        UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowPlacement, SetWindowPlacement,
            WINDOWPLACEMENT, WPF_SETMINPOSITION,
        },
    };
    let hwnd = HWND(job.raw as *mut _);
    unsafe {
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut p).is_err() {
            skip("get_placement");
            return;
        }
        if !caption_valid(p.showCmd, GetForegroundWindow() == hwnd) {
            skip("show_state");
            return;
        }
        if p.ptMinPosition.x == x && p.ptMinPosition.y == y {
            log_input_event(
                "minimize",
                &format!(
                    "native_caption hwnd=0x{:X} source={source} icon={},{},{},{} min={x},{y} show={} accepted=true unchanged=true stored_min={x},{y} elapsed_ms={elapsed_ms}",
                    job.raw as usize, job.icon.left, job.icon.top, job.icon.right, job.icon.bottom, p.showCmd
                ),
            );
            return;
        }
        if !handoff_identity_ok(registry, job.wid, hwnd, job.owner) {
            skip("identity");
            return;
        }
        if !responsive(hwnd, 25) {
            skip("unresponsive");
            return;
        }
        p.flags = WPF_SETMINPOSITION;
        p.ptMinPosition = POINT { x, y };
        let ok = SetWindowPlacement(hwnd, &p).is_ok();
        let mut after = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let stored = GetWindowPlacement(hwnd, &mut after).is_ok();
        log_input_event(
            "minimize",
            &format!(
                "native_caption hwnd=0x{:X} source={source} icon={},{},{},{} min={x},{y} show={} accepted={ok} stored={stored} stored_min={},{} elapsed_ms={elapsed_ms}",
                job.raw as usize, job.icon.left, job.icon.top, job.icon.right, job.icon.bottom,
                p.showCmd, after.ptMinPosition.x, after.ptMinPosition.y
            ),
        );
    }
}

// 后台同步当前最小化目标，仅改 ptMinPosition，不改显示状态与焦点。
pub(super) fn sync_min_target(
    hwnd: HWND,
    wid: shell_protocol::WindowId,
    owner: (u32, u32),
    icon: shell_protocol::Rect,
    registry: &std::sync::Arc<platform_win32::WindowIdRegistry>,
    trigger: &'static str,
) {
    if hwnd.0.is_null() || owner.0 == 0 || icon.is_empty() {
        return;
    }
    log_input_event(
        "minimize",
        &format!(
            "native_min_sync_request hwnd=0x{:X} icon={},{},{},{} source={trigger}",
            hwnd.0 as usize, icon.left, icon.top, icon.right, icon.bottom
        ),
    );
    let _ = push_min_target(
        MinTargetJob {
            raw: hwnd.0 as isize,
            owner,
            wid,
            icon,
            source: MinTargetSource::Layout { trigger },
            queued: Instant::now(),
        },
        registry,
    );
}

// 限时确认原生最小化按钮，仅更新位置，按钮松开仍由应用处理。
pub(super) fn prepare_caption(
    x: i32,
    y: i32,
    registry: &std::sync::Arc<platform_win32::WindowIdRegistry>,
    lookup: impl FnOnce(HWND) -> Option<shell_protocol::Rect>,
) {
    use windows::Win32::{
        Foundation::{POINT, RECT},
        UI::WindowsAndMessaging::*,
    };
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() || WindowFromPoint(POINT { x, y }) != h {
            return;
        }
        let mut rect = RECT::default();
        if GetWindowRect(h, &mut rect).is_err() || y < rect.top || y > rect.top.saturating_add(128)
        {
            return;
        }
        let owner = read_window_pid_tid(h);
        if owner.0 == 0 || owner.0 == std::process::id() {
            return;
        }
        let Some(wid) = registry.get(h.0 as isize) else { return };
        let Some(icon) = lookup(h) else {
            log_input_event(
                "minimize",
                &format!(
                    "native_caption_unavailable hwnd=0x{:X} press={x},{y}", h.0 as usize
                ),
            );
            return;
        };
        log_input_event(
            "minimize",
            &format!(
                "native_caption_request hwnd=0x{:X} icon={},{},{},{} press={x},{y} gen={}",
                h.0 as usize, icon.left, icon.top, icon.right, icon.bottom, wid.generation
            ),
        );
        let _ = push_min_target(
            MinTargetJob {
                raw: h.0 as isize,
                owner,
                wid,
                icon,
                source: MinTargetSource::Caption { x, y },
                queued: Instant::now(),
            },
            registry,
        );
    }
}

// 读取还原矩形和最大化状态，一次请求内提交原生操作与目标位置。
fn place_native(
    hwnd: HWND,
    owner: (u32, u32),
    icon: shell_protocol::Rect,
    action: NativeAction,
    immediate: bool,
) -> bool {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::*};
    let Some(((x, y), size)) = native_position(hwnd, icon) else {
        return false;
    };
    unsafe {
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut p).is_err() || read_window_pid_tid(hwnd) != owner {
            return false;
        }
        if IsIconic(hwnd).as_bool() != (action == NativeAction::Restore) {
            return false;
        }
        let was_max = if action == NativeAction::Minimize {
            IsZoomed(hwnd).as_bool()
        } else {
            p.flags.contains(WPF_RESTORETOMAXIMIZED)
        };
        p.ptMinPosition = POINT { x, y };
        p.flags = WPF_SETMINPOSITION;
        if !immediate {
            p.flags |= WPF_ASYNCWINDOWPLACEMENT;
        }
        p.showCmd = if action == NativeAction::Minimize {
            if was_max {
                p.flags |= WPF_RESTORETOMAXIMIZED;
            }
            SW_SHOWMINIMIZED.0 as u32
        } else if was_max {
            SW_SHOWMAXIMIZED.0 as u32
        } else {
            SW_RESTORE.0 as u32
        };
        let ok = SetWindowPlacement(hwnd, &p).is_ok();
        log_input_event(
            "minimize",
            &format!(
                "native_place action={action:?} hwnd=0x{:X} icon={},{},{},{} min={x},{y} size={},{} max={was_max} accepted={ok}",
                hwnd.0 as usize, icon.left, icon.top, icon.right, icon.bottom, size.0, size.1
            ),
        );
        ok
    }
}

struct FocusRequest {
    icon: Option<shell_protocol::Rect>,
    raw: isize,
    owner: (u32, u32),
    start: Instant,
    toggle: bool,
}

impl FocusRequest {
    fn stale(&self, owner: (u32, u32)) -> bool {
        self.owner != owner || self.start.elapsed().as_millis() >= FOCUS_STALE_MS
    }

    fn run(self) {
        let _ = self.run_inner(false);
    }

    fn run_now(self) -> bool {
        self.run_inner(true)
    }

    fn run_inner(self, immediate: bool) -> bool {
        let target = HWND(self.raw as *mut _);
        if self.stale(read_window_pid_tid(target)) {
            log_input_event(
                "perf",
                &format!("window_focus_stale hwnd=0x{:X}", self.raw as usize),
            );
            return false;
        }
        unsafe {
            let action = native_action(self.toggle, IsIconic(target).as_bool(), IsWindowEnabled(target).as_bool());
            match action {
                NativeAction::Minimize | NativeAction::Restore => {
                    let cmd = if action == NativeAction::Minimize { SW_MINIMIZE } else { SW_RESTORE };
                    let placed = self.icon.is_some_and(|r| place_native(target, self.owner, r, action, immediate));
                    if immediate && !placed {
                        log_input_event("minimize", &format!(
                            "native_place_failed action={action:?} hwnd=0x{:X}", self.raw as usize));
                        return false;
                    }
                    let queued = placed || (read_window_pid_tid(target) == self.owner
                        && IsIconic(target).as_bool() == (action == NativeAction::Restore)
                        && ShowWindowAsync(target, cmd).as_bool());
                    log_input_event("minimize", &format!(
                        "native_submit action={action:?} hwnd=0x{:X} queued={queued}", self.raw as usize));
                    if action == NativeAction::Minimize { return placed; }
                }
                NativeAction::AlreadyMinimized => {
                    log_input_event("minimize", "native_skip already_minimized");
                    return false;
                }
                NativeAction::Focus => {}
            }
            let popup = [
                GetLastActivePopup(target),
                GetWindow(target, GW_ENABLEDPOPUP).unwrap_or_default(),
            ]
            .into_iter()
            .find(|&h| {
                !h.0.is_null()
                    && h != target
                    && IsWindowVisible(h).as_bool()
                    && IsWindowEnabled(h).as_bool()
                    && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 == 0
            });
            let focus = popup.unwrap_or(target);
            if focus != target && IsIconic(focus).as_bool() {
                let _ = ShowWindowAsync(focus, SW_RESTORE);
            }

            // r266: Grant foreground-lock permission before SetForegroundWindow so keyboard-driven
            // Alt+Tab commits (where the last real input belonged to another process) succeed reliably.
            let fg_hwnd = GetForegroundWindow();
            let inputs = [
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0xE8),
                            wScan: 0,
                            dwFlags: Default::default(),
                            time: 0,
                            dwExtraInfo: SHELL_INJECTED_EXTRA_INFO,
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0xE8),
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: SHELL_INJECTED_EXTRA_INFO,
                        },
                    },
                },
            ];
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            let _ = AllowSetForegroundWindow(ASFW_ANY);

            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !fg_hwnd.0.is_null() {
                GetWindowThreadProcessId(fg_hwnd, None)
            } else {
                0
            };
            let target_tid = GetWindowThreadProcessId(focus, None);
            let attached_fg =
                fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let attached_target = target_tid != 0
                && target_tid != cur_tid
                && target_tid != fg_tid
                && AttachThreadInput(cur_tid, target_tid, true).as_bool();

            let _ = SetWindowPos(
                focus,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = BringWindowToTop(focus);
            let ok = SetForegroundWindow(focus).as_bool();

            if attached_target {
                let _ = AttachThreadInput(cur_tid, target_tid, false);
            }
            if attached_fg {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }

            if !ok {
                let after_fg = GetForegroundWindow();
                log_input_event(
                    "perf",
                    &format!(
                        "foreground_request_declined target=0x{:X} before_fg=0x{:X} after_fg=0x{:X} attached_fg={} attached_target={}",
                        focus.0 as usize,
                        fg_hwnd.0 as usize,
                        after_fg.0 as usize,
                        attached_fg as u8,
                        attached_target as u8,
                    ),
                );
            }
        }
        let elapsed = self.start.elapsed().as_millis();
        if elapsed >= 100 {
            log_input_event("perf", &format!("window_focus_slow elapsed_ms={elapsed}"));
        }
        true
    }
}

/// Latest-wins focus slot so rapid Alt+Tab / Dock clicks never silently drop under backpressure.
struct FocusQueue {
    slot: Mutex<Option<FocusRequest>>,
    cv: Condvar,
}

impl FocusQueue {
    fn new() -> Self {
        Self {
            slot: Mutex::new(None),
            cv: Condvar::new(),
        }
    }

    fn push_latest(&self, req: FocusRequest) {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(req);
        self.cv.notify_one();
    }

    fn take_blocking(&self) -> FocusRequest {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(req) = g.take() {
                return req;
            }
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

fn responsive(hwnd: HWND, timeout: u32) -> bool {
    if timeout == 0 || hwnd.0.is_null() {
        return false;
    }
    unsafe {
        !IsHungAppWindow(hwnd).as_bool()
            && SendMessageTimeoutW(
                hwnd,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                timeout,
                None,
            )
            .0 != 0
    }
}

/// Aero Peek per-window liveness check (r246): removes the shared 60ms batch budget that
/// starved trailing candidates under heavy GPU/CPU load (e.g. UnrealEditor). Each window is
/// checked independently via free `IsHungAppWindow` + a short 15ms `WM_NULL` probe.
pub(super) fn peek_window_responsive(hwnd: HWND) -> bool {
    responsive(hwnd, 15)
}

fn peek_gen_map() -> &'static Mutex<HashMap<isize, u64>> {
    static MAP: OnceLock<Mutex<HashMap<isize, u64>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn bump_peek_gen(raw: isize) -> u64 {
    let mut g = peek_gen_map().lock().unwrap_or_else(|e| e.into_inner());
    let next = g.get(&raw).copied().unwrap_or(0).wrapping_add(1);
    g.insert(raw, next);
    next
}

fn current_peek_gen(raw: isize) -> u64 {
    peek_gen_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&raw)
        .copied()
        .unwrap_or(0)
}

/// Marks `hwnd` as actively dimmed by Aero Peek so any in-flight async `RestoreRequest`
/// from a prior hover-out will abort instead of stripping `WS_EX_LAYERED` mid-peek.
pub(super) fn mark_peek_active(hwnd: HWND) {
    let _ = bump_peek_gen(hwnd.0 as isize);
}

struct RestoreRequest {
    raw: isize,
    owner: (u32, u32),
    original: isize,
    generation: u64,
}

impl RestoreRequest {
    fn finish(&self) -> bool {
        if current_peek_gen(self.raw) != self.generation {
            return true;
        }
        let hwnd = HWND(self.raw as *mut _);
        if read_window_pid_tid(hwnd) != self.owner {
            return true;
        }
        if !responsive(hwnd, 15) {
            return false;
        }
        if current_peek_gen(self.raw) != self.generation {
            return true;
        }
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if current & WS_EX_LAYERED.0 as isize == 0 || read_window_pid_tid(hwnd) != self.owner {
                return true;
            }
            let clean = current & !(WS_EX_LAYERED.0 as isize);
            if clean != self.original {
                log_input_event("perf", "window_style_preserved");
            }
            windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(hwnd, GWL_EXSTYLE, clean);
        }
        true
    }
}

fn clean_styles(rx: mpsc::Receiver<RestoreRequest>) {
    let mut retry: Vec<RestoreRequest> = Vec::new();
    loop {
        let request = if retry.is_empty() {
            let Ok(job) = rx.recv() else {
                return;
            };
            job
        } else {
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(job) => job,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    retry.retain(|job| !job.finish());
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };
        if !request.finish() {
            if retry.len() < 256 {
                retry.push(request);
            } else {
                log_input_event("perf", "window_style_retry_full");
            }
        }
    }
}

pub(super) fn restore_opacity(hwnd: HWND, original: isize) {
    static TX: OnceLock<Option<SyncSender<RestoreRequest>>> = OnceLock::new();
    let owner = read_window_pid_tid(hwnd);
    if owner.0 == 0 || owner.1 == 0 || original & WS_EX_LAYERED.0 as isize != 0 {
        return;
    }
    platform_win32::update_real_window_alpha(hwnd, 255);
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(256);
        std::thread::Builder::new()
            .name("luma-style-restore".into())
            .spawn(move || clean_styles(rx))
            .ok()
            .map(|_| tx)
    });
    let generation = bump_peek_gen(hwnd.0 as isize);
    let request = RestoreRequest {
        raw: hwnd.0 as isize,
        owner,
        original,
        generation,
    };
    if !tx.as_ref().is_some_and(|t| t.try_send(request).is_ok()) {
        log_input_event("perf", "window_style_busy");
    }
}

pub(super) fn restore_peek_entry(hwnd: HWND, state: platform_win32::win32_impl::PeekDimState) {
    let _ = bump_peek_gen(hwnd.0 as isize);
    if state.pid != 0 {
        let (cur_pid, _) = read_window_pid_tid(hwnd);
        if cur_pid != state.pid {
            return;
        }
    }
    if state.hidden {
        let _ = platform_win32::win32_impl::peek_restore_window_ex(hwnd, state);
        return;
    }
    if state.wireframe {
        platform_win32::clear_window_clip(hwnd);
    }
    if !state.dimmed {
        return;
    }
    if let Some(orig_alpha) = state.orig_alpha {
        platform_win32::update_real_window_alpha(hwnd, orig_alpha);
    } else if (state.orig_ex as u32 & WS_EX_LAYERED.0) != 0 {
        platform_win32::update_real_window_alpha(hwnd, 255);
    } else {
        restore_opacity(hwnd, state.orig_ex);
    }
}

pub(super) fn focus_or_toggle_window(hwnd: HWND, toggle: bool) {
    dock_action(hwnd,toggle,None);
}

pub(super) fn dock_action(hwnd: HWND, toggle: bool, icon: Option<shell_protocol::Rect>) {
    static QUEUE: OnceLock<Option<std::sync::Arc<FocusQueue>>> = OnceLock::new();
    let owner = read_window_pid_tid(hwnd);
    if owner.0 == 0 || owner.1 == 0 {
        return;
    }
    let queue = QUEUE.get_or_init(|| {
        let q = std::sync::Arc::new(FocusQueue::new());
        let q_bg = std::sync::Arc::clone(&q);
        std::thread::Builder::new()
            .name("luma-focus".into())
            .spawn(move || loop {
                let request = q_bg.take_blocking();
                request.run();
            })
            .ok()
            .map(|_| q)
    });
    let request = FocusRequest {
        icon,
        raw: hwnd.0 as isize,
        owner,
        toggle,
        start: Instant::now(),
    };
    if let Some(q) = queue.as_ref() {
        q.push_latest(request);
    } else {
        // Fallback: if worker thread failed to spawn, execute directly instead of silently dropping.
        request.run();
    }
}

/// 同步执行一次 Dock 最小化/还原，用于缩略图飞行的当帧交接；目标无响应或未生效返回 false。
pub(super) fn dock_action_now(hwnd: HWND, toggle: bool, icon: Option<shell_protocol::Rect>) -> bool {
    let owner = read_window_pid_tid(hwnd);
    if owner.0 == 0 || owner.1 == 0 || !responsive(hwnd, 25) {
        return false;
    }
    FocusRequest {
        icon,
        raw: hwnd.0 as isize,
        owner,
        toggle,
        start: Instant::now(),
    }
    .run_now()
}

/// 缩略图飞行交接结果；Stale 表示 HWND 已销毁或复用，调用方不得再操作该窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NativeHandoffOutcome {
    Applied,
    Failed,
    Stale,
}

fn test_flag(name: &str) -> bool {
    std::env::var(name).ok().as_deref() == Some("1")
}

fn handoff_identity_ok(
    registry: &platform_win32::WindowIdRegistry,
    wid: shell_protocol::WindowId,
    hwnd: HWND,
    owner: (u32, u32),
) -> bool {
    registry.get(wid.hwnd) == Some(wid) && read_window_pid_tid(hwnd) == owner
}

/// 在工作线程执行原生最小化/还原，主线程只做有界等待；目标阻塞不会卡住 shell UI。
pub(super) fn submit_native_handoff(
    hwnd_raw: isize,
    toggle: bool,
    icon: shell_protocol::Rect,
    wid: shell_protocol::WindowId,
    owner: (u32, u32),
    registry: std::sync::Arc<platform_win32::WindowIdRegistry>,
) -> Option<std::sync::mpsc::Receiver<NativeHandoffOutcome>> {
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("luma-dock-handoff".into())
        .spawn(move || {
            let hwnd = HWND(hwnd_raw as *mut _);
            let outcome = if !handoff_identity_ok(&registry, wid, hwnd, owner) {
                NativeHandoffOutcome::Stale
            } else if test_flag("LUMA_TEST_FLIGHT_FAKE_NATIVE_FAIL") {
                NativeHandoffOutcome::Failed
            } else {
                if let Some(ms) = std::env::var("LUMA_TEST_FLIGHT_NATIVE_DELAY_MS")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    std::thread::sleep(Duration::from_millis(ms));
                }
                if !handoff_identity_ok(&registry, wid, hwnd, owner) {
                    NativeHandoffOutcome::Stale
                } else if dock_action_now(hwnd, toggle, Some(icon)) {
                    NativeHandoffOutcome::Applied
                } else if !handoff_identity_ok(&registry, wid, hwnd, owner) {
                    NativeHandoffOutcome::Stale
                } else {
                    NativeHandoffOutcome::Failed
                }
            };
            let _ = tx.send(outcome);
        });
    if spawned.is_err() {
        return None;
    }
    Some(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_accepts_active_normal_or_max_window_without_checked_hold() {
        assert!(caption_valid(1, true));
        assert!(caption_valid(3, true));
        assert!(!caption_valid(2, true));
        use windows::Win32::Foundation::RECT;
        let button = RECT { left: 855, top: 8, right: 902, bottom: 22 };
        assert!(caption_contains(button, 0, 878, 11));
        assert!(!caption_contains(button, 0, 925, 13));
        assert!(!caption_contains(button, 0, 902, 11));
        assert!(!caption_contains(button, 0x8000, 878, 11));
        assert!(!caption_contains(button, 1, 878, 11));
        assert!(!caption_valid(1, false));
    }

    #[test]
    fn native_origin_tracks_icon_and_workspace() {
        use shell_protocol::Rect;
        let icon=Rect{left:474,top:656,right:512,bottom:694};
        assert_eq!(min_origin(icon,(0,0),(160,28)),Some((413,661)));
        let left=Rect{left:-1100,top:320,right:-1060,bottom:360};
        assert_eq!(min_origin(left,(30,42),(240,42)),Some((-1230,277)));
        assert_eq!(min_origin(icon,(0,0),(0,28)),None);
    }

    #[test]
    fn native_window_action_is_single_and_respects_current_state() {
        use NativeAction::*;
        assert_eq!(native_action(true, false, true), Minimize);
        assert_eq!(native_action(true, true, true), AlreadyMinimized);
        assert_eq!(native_action(false, true, true), Restore);
        assert_eq!(native_action(false, false, true), Focus);
        assert_eq!(native_action(true, false, false), Focus);
        assert_eq!(native_action(false, true, false), Restore);
    }

    #[test]
    fn rapid_dock_reversal_keeps_only_latest_intent() {
        let queue = FocusQueue::new();
        for toggle in [true, false] {
            queue.push_latest(FocusRequest {
            icon: None,
                raw: 1, owner: (11, 12), toggle, start: Instant::now()
            });
        }
        let request = queue.take_blocking();
        assert_eq!(native_action(request.toggle, true, true), NativeAction::Restore);
        assert_eq!(native_action(request.toggle, false, true), NativeAction::Focus);
        assert!(queue.slot.lock().unwrap().is_none());
    }

    #[test]
    fn stale_or_recycled_windows_are_ignored() {
        let mut request = FocusRequest {
            icon: None,
            raw: 1,
            owner: (12, 34),
            toggle: false,
            start: Instant::now(),
        };
        assert!(!request.stale((12, 34)));
        assert!(request.stale((12, 35)));
        request.start -= std::time::Duration::from_secs(2);
        assert!(request.stale((12, 34)));
    }

    #[test]
    fn caption_click_job_is_not_replaced_by_background_layout_sync() {
        let q = MinTargetQueue::new();
        let icon = shell_protocol::Rect { left: 10, top: 20, right: 42, bottom: 52 };
        let wid = shell_protocol::WindowId::new(0x100, 7);
        q.push(MinTargetJob {
            raw: 0x100,
            owner: (10, 20),
            wid,
            icon,
            source: MinTargetSource::Layout { trigger: "layout" },
            queued: Instant::now(),
        });
        q.push(MinTargetJob {
            raw: 0x100,
            owner: (10, 20),
            wid,
            icon,
            source: MinTargetSource::Caption { x: 500, y: 12 },
            queued: Instant::now(),
        });
        q.push(MinTargetJob {
            raw: 0x100,
            owner: (10, 20),
            wid,
            icon,
            source: MinTargetSource::Layout { trigger: "render" },
            queued: Instant::now(),
        });
        let job = q.take_blocking();
        assert!(matches!(job.source, MinTargetSource::Caption { x: 500, y: 12 }));
        assert!(q.slot.lock().unwrap().is_none());
    }

    #[test]
    fn focus_queue_coalesces_to_latest_without_dropping() {
        let q = FocusQueue::new();
        q.push_latest(FocusRequest {
            icon: None,
            raw: 10,
            owner: (1, 1),
            toggle: false,
            start: Instant::now(),
        });
        q.push_latest(FocusRequest {
            icon: None,
            raw: 20,
            owner: (2, 2),
            toggle: true,
            start: Instant::now(),
        });
        let got = q.take_blocking();
        assert_eq!(got.raw, 20);
        assert_eq!(got.owner, (2, 2));
        assert!(got.toggle);
    }
}
