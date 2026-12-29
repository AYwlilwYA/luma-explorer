//! 显式启动时记住指针所在屏，只跟踪本次请求的目标窗口。
use platform_win32::{log_input_event, read_window_pid_tid};
use shell_core::{SystemActionKind, suite_apps::SuiteApp};
use std::{
    os::windows::io::AsRawHandle,
    path::Path,
    process::{Child, Command},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, STGM_READ},
            SystemInformation::GetSystemTimeAsFileTime,
            Threading::{GetProcessId, GetProcessTimes},
        },
        UI::{
            Shell::{IShellLinkW, SEE_MASK_HMONITOR, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
                SHELLEXECUTEINFOW, SHELLEXECUTEINFOW_0, ShellExecuteExW, ShellLink},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, w},
};

mod pending;
mod presentation;
static REQUESTS:std::sync::LazyLock<pending::Requests<LaunchInput>>=std::sync::LazyLock::new(pending::Requests::default);

static LATEST: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static ACTION_POINT: std::cell::Cell<Option<POINT>> = const { std::cell::Cell::new(None) };
}

// 保留输入消息产生时的位置，避免渲染和启动分派期间指针跨屏。
pub(crate) fn dispatch_input(msg: &MSG, dispatch: impl FnOnce()) {
    let point = matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK |
        WM_RBUTTONUP | WM_MBUTTONUP | WM_KEYDOWN | WM_SYSKEYDOWN).then_some(msg.pt);
    let old = ACTION_POINT.replace(point);
    dispatch();
    ACTION_POINT.set(old);
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool().then_some(info)
}

// 保持原尺寸与工作区内相对位置，只在目标屏容不下时缩小。
fn project(rect: RECT, source: RECT, dest: RECT) -> Option<RECT> {
    fn axis(start: i32, end: i32, a: i32, b: i32, c: i32, d: i32) -> Option<(i32, i32)> {
        let size = end.checked_sub(start)?;
        let src = b.checked_sub(a)?;
        let dst = d.checked_sub(c)?;
        if size <= 0 || src <= 0 || dst <= 0 { return None; }
        let span = size.min(dst);
        let range = src - size;
        let offset = if range <= 0 { (dst - span) / 2 } else {
            ((i64::from(start.saturating_sub(a).clamp(0, range)) * i64::from(dst - span)
                + i64::from(range / 2)) / i64::from(range)) as i32
        };
        Some((c + offset, c + offset + span))
    }
    let (left, right) = axis(rect.left, rect.right, source.left, source.right, dest.left, dest.right)?;
    let (top, bottom) = axis(rect.top, rect.bottom, source.top, source.bottom, dest.top, dest.bottom)?;
    Some(RECT { left, top, right, bottom })
}

fn workspace(info: &MONITORINFO) -> RECT {
    let r = info.rcMonitor;
    let w = info.rcWork;
    RECT { left: r.left, top: r.top, right: r.left + (w.right - w.left), bottom: r.top + (w.bottom - w.top) }
}

// 移动时保留窗口显示状态，不主动前置或还原窗口。
pub(crate) fn move_to_monitor(hwnd: HWND, monitor: isize) -> bool {
    let dest = HMONITOR(monitor as *mut _);
    let src = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if src.0.is_null() || dest.0.is_null() { return false; }
    if src == dest { return true; }
    let (Some(a), Some(b)) = (monitor_info(src), monitor_info(dest)) else { return false; };
    let (a, b) = (a.monitorInfo, b.monitorInfo);
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() { return false; }
        let max = IsZoomed(hwnd).as_bool();
        let min = IsIconic(hwnd).as_bool();
        if max || min {
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(hwnd, &mut wp).is_err() { return false; }
            let Some(normal) = project(wp.rcNormalPosition, workspace(&a), workspace(&b)) else { return false; };
            wp.rcNormalPosition = normal;
            wp.ptMaxPosition = POINT { x: -1, y: -1 };
            wp.flags |= WPF_ASYNCWINDOWPLACEMENT;
            if max {
                // 最大化窗口的边框通常略超出工作区，跨屏时保留此边距。
                let left = (a.rcWork.left - r.left).clamp(0, 48);
                let right = (r.right - a.rcWork.right).clamp(0, 48);
                let top = (a.rcWork.top - r.top).clamp(0, 48);
                let bottom = (r.bottom - a.rcWork.bottom).clamp(0, 48);
                let w = b.rcWork;
                if SetWindowPos(hwnd, None, w.left - left, w.top - top, w.right - w.left + left + right,
                    w.bottom - w.top + top + bottom, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER).is_err() {
                    return false;
                }
            }
            return SetWindowPlacement(hwnd, &wp).is_ok();
        }
        let Some(to) = project(r, a.rcWork, b.rcWork) else { return false; };
        SetWindowPos(hwnd, None, to.left, to.top, to.right - to.left, to.bottom - to.top,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS).is_ok()
    }
}

#[derive(Clone)]
struct Origin {
    monitor: isize,
    device: [u16; 32],
    previous: isize,
    click: u32,
    generation: u64,
    start: Instant,
    created_after: u64,
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

impl Origin {
    fn capture() -> Option<Self> {
        let generation = LATEST.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let mut pt = POINT::default();
        unsafe {
            if GetSystemMetrics(SM_CMONITORS) < 2 { return None; }
            if let Some(point) = ACTION_POINT.get() {
                pt = point;
            } else {
                GetCursorPos(&mut pt).ok()?;
            }
            let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONULL);
            Some(Self {
                monitor: monitor.0 as isize,
                device: monitor_info(monitor)?.szDevice,
                previous: GetForegroundWindow().0 as isize,
                click: platform_win32::last_lbutton_down_ms(),
                generation,
                start: Instant::now(),
                created_after: ticks(GetSystemTimeAsFileTime()),
            })
        }
    }

    fn valid(&self) -> bool {
        self.start.elapsed() < Duration::from_secs(5)
            && self.generation == LATEST.load(Ordering::Relaxed)
            && self.click == platform_win32::last_lbutton_down_ms()
    }

    fn monitor(&self) -> Option<HMONITOR> {
        let mon = HMONITOR(self.monitor as *mut _);
        (monitor_info(mon)?.szDevice == self.device).then_some(mon)
    }

    fn started_process(&self, handle: HANDLE) -> bool {
        let mut creation = FILETIME::default();
        unsafe { GetProcessTimes(handle, &mut creation, &mut FILETIME::default(),
            &mut FILETIME::default(), &mut FILETIME::default()) }.is_ok()
            && ticks(creation) >= self.created_after
    }
}

fn eligible(hwnd: HWND) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        (ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0) == 0
            && (style & (WS_CHILD | WS_DISABLED).0) == 0
            && GetWindow(hwnd, GW_OWNER).is_err()
            && !platform_win32::is_desktop_or_shell_window(hwnd)
            && platform_win32::is_taskbar_eligible_window(hwnd)
            && !IsHungAppWindow(hwnd).as_bool()
    }
}

// 仅由临时 Dock 的显式窗口点击调用。
pub(crate) fn bring_here(hwnd: HWND, expected: (u32, u32)) {
    if expected.0 == 0 || read_window_pid_tid(hwnd) != expected { return; }
    if let Some(origin) = Origin::capture() && eligible(hwnd) && read_window_pid_tid(hwnd) == expected {
        let sent = move_to_monitor(hwnd, origin.monitor);
        log_input_event("launch", &format!("source=dwell sent={sent}"));
    }
    if read_window_pid_tid(hwnd) == expected {
        crate::window_actions::focus_or_toggle_window(hwnd, false);
    }
}

fn class_is(hwnd: HWND, name: &str) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    n > 0 && buf[..n as usize].iter().copied().eq(name.encode_utf16())
}

fn has_content(hwnd: HWND, pid: u32) -> bool {
    if !class_is(hwnd, "ApplicationFrameWindow") { return false; }
    unsafe extern "system" fn check(child: HWND, data: LPARAM) -> BOOL {
        let found = unsafe { &mut *(data.0 as *mut (u32, bool)) };
        if read_window_pid_tid(child).0 == found.0 && class_is(child, "Windows.UI.Core.CoreWindow") {
            found.1 = true;
        }
        (!found.1).into()
    }
    let mut state = (pid, false);
    unsafe { let _ = EnumChildWindows(Some(hwnd), Some(check), LPARAM((&mut state as *mut (u32, bool)) as isize)); }
    state.1
}

fn local_exe(path: &str) -> bool {
    path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.get(1..3) == Some(":\\")
        && !path[3..].contains([':', '"', '\0'])
        && path.to_ascii_lowercase().ends_with(".exe")
}

// 后台只读快捷方式的可执行目标，启动仍交给原始快捷方式。
fn expected_image(path: &str) -> Option<String> {
    if local_exe(path) { return Some(path.to_owned()); }
    if path.get(1..3) != Some(":\\") || !path.to_ascii_lowercase().ends_with(".lnk") { return None; }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let mut buf = vec![0u16; 32768];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let image = String::from_utf16(&buf[..buf.iter().position(|&v| v == 0)?]).ok()?;
        local_exe(&image).then_some(image)
    }
}

fn identity(pid: u32, requested: u32, expected: Option<&str>, actual: Option<&str>) -> bool {
    if pid == 0 { return false; }
    if requested != 0 && pid == requested { return true; }
    expected.zip(actual).is_some_and(|(a, b)| {
        local_exe(a) && a.eq_ignore_ascii_case(b) && Path::new(a).file_name().is_some_and(|name|
            !["explorer.exe", "applicationframehost.exe", "rundll32.exe", "dllhost.exe", "svchost.exe"]
                .iter().any(|s| name.eq_ignore_ascii_case(s)))
    })
}

// 未获得前台的新进程只能有一个可见主窗口，匹配既有进程时不走此分支。
fn sole_new_window(pid: u32) -> Option<HWND> {
    struct Search { pid: u32, windows: Vec<HWND> }
    unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        if read_window_pid_tid(hwnd).0 == search.pid && eligible(hwnd) {
            search.windows.push(hwnd);
        }
        (search.windows.len() < 2).into()
    }
    let mut search = Search { pid, windows: Vec::new() };
    unsafe { EnumWindows(Some(find), LPARAM((&mut search as *mut Search) as isize)) }.ok()?;
    if let [hwnd] = search.windows.as_slice() { Some(*hwnd) } else { None }
}

// 已有单实例必须主动成为前台，后台窗口仅接受本次返回的新进程。
fn track(origin: Origin, requested: u32, expected: Option<String>, packaged: bool, fresh: bool) {
    if requested == 0 && expected.is_none() { return; }
    let settings = expected.as_deref().is_some_and(|path|
        Path::new(path).file_name().is_some_and(|name| name.eq_ignore_ascii_case(SuiteApp::Settings.filename())));
    let mut previous = 0;
    let mut pending = None;
    let mut candidate = None;
    let mut next_check = Duration::from_millis(450);
    while origin.valid() {
        let hwnd = unsafe { GetForegroundWindow() };
        let raw = hwnd.0 as isize;
        if raw != previous { pending = None; }
        if raw != 0 && (raw != origin.previous || (settings && class_is(hwnd, "LumaSettingsWindowClassV2"))) {
            let owner = read_window_pid_tid(hwnd);
            if owner.0 != 0 && owner.0 != std::process::id() {
                let by_pid = requested == owner.0 || (packaged && has_content(hwnd, requested));
                let image = if !by_pid && expected.is_some() && previous != raw && origin.start.elapsed() < Duration::from_secs(2) {
                    platform_win32::process_exe_path_for_pid(owner.0)
                } else { None };
                let matched = by_pid || identity(owner.0, requested, expected.as_deref(), image.as_deref());
                if pending == Some((raw, owner)) && (!packaged || by_pid)
                    && eligible(hwnd) && !platform_win32::is_window_minimized(hwnd) {
                    if origin.valid() && origin.monitor().is_some() && read_window_pid_tid(hwnd) == owner
                        && unsafe { GetForegroundWindow() } == hwnd {
                        let sent = move_to_monitor(hwnd, origin.monitor);
                        log_input_event("launch", &format!("source=foreground sent={sent} pid_match={by_pid} monitor={:x}", origin.monitor));
                    }
                    return;
                }
                if matched { pending = Some((raw, owner)); }
            }
        }
        previous = raw;
        if fresh && requested != 0 && origin.start.elapsed() >= next_check {
            next_check += Duration::from_millis(320);
            let found = sole_new_window(requested);
            if let Some(window) = found && found == candidate && origin.valid()
                && origin.monitor().is_some() && read_window_pid_tid(window).0 == requested
                && !platform_win32::is_window_minimized(window) && !platform_win32::is_window_maximized(window) {
                let sent = move_to_monitor(window, origin.monitor);
                log_input_event("launch", &format!("source=new_process sent={sent}"));
                return;
            }
            candidate = found;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn follow(origin: Option<Origin>, child: Child, image: Option<String>) {
    if let Some(origin) = origin {
        let _ = std::thread::Builder::new().name("luma-launch-follow".into())
            .spawn(move || {
                let fresh = origin.started_process(HANDLE(child.as_raw_handle()));
                track(origin, child.id(), image, false, fresh);
            });
    }
}

pub(crate) fn spawn_settings(page: usize) -> std::io::Result<()> {
    let origin = Origin::capture();
    let (pid, handle, exe) = platform_win32::shell_actions::start_settings_page(page)?;
    if let Some(origin) = origin {
        let _ = std::thread::Builder::new().name("luma-launch-follow".into()).spawn(move || {
            let fresh = origin.started_process(HANDLE(handle.as_raw_handle()));
            track(origin, pid, exe.to_str().filter(|s| local_exe(s)).map(str::to_owned), false, fresh);
        });
    }
    Ok(())
}

pub(crate) fn spawn(cmd: &mut Command) -> std::io::Result<()> {
    let origin = Origin::capture();
    let child = cmd.spawn()?;
    let image = cmd.get_program().to_str().filter(|s| local_exe(s)).map(str::to_owned);
    follow(origin, child, image);
    Ok(())
}

const CALCULATOR: &str = r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";

pub(crate) fn open_calculator(legacy: Option<std::path::PathBuf>) {
    open_package(CALCULATOR, Origin::capture(), legacy);
}

fn can_resume(hr: u32, elapsed: Duration, generation: u64, click: u32) -> bool {
    matches!(hr, 0x87B20C15 | 0x80270257)
        && elapsed < Duration::from_secs(2)
        && generation == LATEST.load(Ordering::Relaxed)
        && click == platform_win32::last_lbutton_down_ms()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resume {
    Missing,
    Ready,
    Superseded,
    Unconfirmed,
}

fn resume_package(path: &str, origin: Option<&Origin>, current: impl Fn() -> bool) -> Resume {
    restore_before(path, origin, None, current)
}

fn restore_before(path: &str, origin: Option<&Origin>, deadline: Option<Instant>, current: impl Fn() -> bool) -> Resume {
    use platform_win32::icon_extract::matches_package_window;
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
        }
        true.into()
    }
    let mut windows = Vec::<HWND>::new();
    if unsafe { EnumWindows(Some(collect), LPARAM((&mut windows as *mut Vec<HWND>) as isize)) }.is_err() {
        return Resume::Missing;
    }
    let may_activate = || current() && deadline.is_none_or(|end| Instant::now() < end);
    for hwnd in windows {
        if !may_activate() { break; }
        let owner = read_window_pid_tid(hwnd);
        if !eligible(hwnd) { continue; }
        if presentation::settling_frame(hwnd, path) {
            let handoff = Instant::now();
            while handoff.elapsed() < Duration::from_millis(160)
                && presentation::settling_frame(hwnd, path)
            {
                if !may_activate() { return Resume::Superseded; }
                std::thread::sleep(Duration::from_millis(10));
            }
            log_input_event("app_activate", &format!("stage=restore_handoff ms={}", handoff.elapsed().as_millis()));
            #[cfg(test)]
            eprintln!("restore_handoff ms={}", handoff.elapsed().as_millis());
        }
        let detached = !matches_package_window(hwnd, owner.0, path);
        if detached && !presentation::detached_frame(hwnd, path) { continue; }
        // 避免先把无响应或仅剩框架的后台窗口拉到前台。
        if !unsafe { IsIconic(hwnd).as_bool() } && !presentation::ready_now(hwnd, path) { continue; }
        if !may_activate() || read_window_pid_tid(hwnd) != owner { return Resume::Missing; }
        if detached {
            if !presentation::detached_frame(hwnd, path) || !may_activate() { return Resume::Missing; }
            let stage = if platform_win32::apps_index::packaged_id(path).is_some_and(crate::activation::is_settings) {
                "stage=restore_detached_settings"
            } else { "stage=restore_detached_package" };
            log_input_event("app_activate", stage);
            #[cfg(test)]
            eprintln!("{stage}");
        }
        unsafe {
            if IsIconic(hwnd).as_bool() { let _ = ShowWindowAsync(hwnd, SW_RESTORE); }
            let _ = SetForegroundWindow(hwnd);
        }
        // 前台切换异步完成，只有实际还原并获得焦点才撤销失败提示。
        let restoring = Instant::now();
        let mut had_focus = false;
        while restoring.elapsed() < Duration::from_millis(750) {
            if !current() { return Resume::Superseded; }
            if read_window_pid_tid(hwnd) != owner { return Resume::Unconfirmed; }
            if unsafe { GetForegroundWindow() } == hwnd {
                had_focus = true;
            } else if had_focus {
                return Resume::Superseded;
            }
            let focused = || current() && read_window_pid_tid(hwnd) == owner
                && unsafe { GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() };
            if focused() {
                // 外框已在前台，只被动等待内容重新挂接。切走立即停止，不再激活。
                let ready = if presentation::needs_check(path) {
                    presentation::wait(path, None, Duration::from_secs(3), &focused)
                } else {
                    matches_package_window(hwnd, owner.0, path)
                };
                if !focused() { return Resume::Superseded; }
                if !ready { break; }
                if restoring.elapsed() >= Duration::from_millis(750) {
                    log_input_event("app_activate", &format!("stage=restore_content_ready ms={}", restoring.elapsed().as_millis()));
                }
                if let Some(origin) = origin.filter(|o| o.valid() && o.monitor().is_some()) {
                    let _ = move_to_monitor(hwnd, origin.monitor);
                }
                return Resume::Ready;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        log_input_event("app_activate", "stage=restore_unconfirmed");
        return Resume::Unconfirmed;
    }
    Resume::Missing
}

// 仅无参数的系统设置入口可复用当前页面，带页面的 URI 和多实例应用仍交给系统。
fn resume_settings(path: &str, origin: Option<&Origin>, start: Instant, generation: u64, click: u32) -> Resume {
    if !platform_win32::apps_index::packaged_id(path).is_some_and(crate::activation::is_settings) {
        return Resume::Missing;
    }
    let current = || generation == LATEST.load(Ordering::Relaxed)
        && click == platform_win32::last_lbutton_down_ms();
    if !current() { return Resume::Superseded; }
    let outcome = restore_before(path, origin, Some(start + Duration::from_millis(900)), current);
    if current() { outcome } else { Resume::Superseded }
}

fn dispatch_package(
    target: &str,
    host: Option<Instant>,
    budget: Option<Duration>,
    current_host: impl Fn() -> bool + Send + 'static,
) -> windows::core::Result<Option<u32>> {
    let app = target.to_owned();
    let activate = move |deadline| {
        if !current_host() {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(0x800704C7u32 as i32)));
        }
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if com.is_err() { return Err(windows::core::Error::from_hresult(com)); }
        let result = platform_win32::apps_index::activate_packaged_guarded(&app, deadline, current_host);
        unsafe { CoUninitialize(); }
        result
    };
    if let Some(limit) = budget {
        pending::bounded(target, host, limit, move |until| activate(Some(until)))
            .unwrap_or_else(|hr| Err(windows::core::Error::from_hresult(windows::core::HRESULT(hr as i32))))
    } else { activate(None) }
}

#[derive(Clone, Copy)]
pub(crate) struct NotificationIntent {
    host: Option<Instant>,
    generation: u64,
    click: u32,
}

impl NotificationIntent {
    pub(crate) fn capture() -> Self {
        Self {
            host: crate::uwp_session::generation(),
            generation: LATEST.load(Ordering::Relaxed),
            click: platform_win32::last_lbutton_down_ms(),
        }
    }

    pub(crate) fn unchanged(self) -> bool {
        self.generation == LATEST.load(Ordering::Relaxed)
            && self.click == platform_win32::last_lbutton_down_ms()
    }
}

// 通知使用自己的超时和失败反馈，避免再弹一条启动失败通知。
pub(crate) fn notification_package(
    target: &str,
    intent: NotificationIntent,
    deadline: Instant,
    live: std::sync::Weak<()>,
) -> Result<(), &'static str> {
    let host = intent.host;
    let current = move || live.strong_count() != 0 && Instant::now() < deadline
        && crate::uwp_session::generation() == host;
    if !current() { return Err("host_unavailable"); }
    let settings = platform_win32::apps_index::packaged_id(target).is_some_and(crate::activation::is_settings);
    let valid = current.clone();
    let may_start = move || valid() && (!settings || intent.unchanged());
    if settings {
        if !may_start() { return Err("superseded"); }
        let until = deadline.min(Instant::now() + Duration::from_millis(900));
        match restore_before(target, None, Some(until), &may_start) {
            Resume::Ready => {
                log_input_event("app_activate", "stage=notification_settings_reused");
                #[cfg(test)]
                eprintln!("notification_settings_reused");
                return Ok(());
            }
            Resume::Superseded => return Err("superseded"),
            Resume::Unconfirmed => return Err("window_unconfirmed"),
            Resume::Missing => {}
        }
    }
    if host.is_some_and(|epoch| !crate::uwp_session::await_ready_while(epoch, &may_start)) {
        return Err("host_unavailable");
    }
    if !may_start() { return Err("superseded"); }
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let started = Instant::now();
    let pid = match dispatch_package(target, host, Some(remaining().min(Duration::from_secs(8))), may_start) {
        Ok(pid) => pid,
        Err(error) => {
            let hr = error.code().0 as u32;
            // 保留多实例的正常启动语义。仅服务不可用时，尝试恢复已核实的窗口。
            let valid = || current() && intent.unchanged();
            if !settings && presentation::needs_check(target)
                && can_resume(hr, started.elapsed(), intent.generation, intent.click) && valid()
            {
                let until = deadline.min(Instant::now() + Duration::from_millis(900));
                match restore_before(target, None, Some(until), valid) {
                    Resume::Ready => {
                        log_input_event("app_activate", "stage=notification_package_reused");
                        return Ok(());
                    }
                    Resume::Superseded => return Err("superseded"),
                    Resume::Unconfirmed => return Err("window_unconfirmed"),
                    Resume::Missing => {}
                }
            }
            return Err(match hr {
                0x800705B4 => "timeout",
                0x800703E5 => "launch_pending",
                0x800704C7 => "superseded",
                _ => "launch_failed",
            });
        }
    };
    if !current() {
        return Err("superseded");
    }
    if presentation::needs_check(target)
        && !presentation::wait(target, pid, remaining().min(Duration::from_secs(6)), current) {
        return Err("window_unconfirmed");
    }
    Ok(())
}

type LaunchInput = (Option<Origin>, u64, u32);

fn confirm_launch(
    ticket: pending::Ticket<'_, LaunchInput>,
    target: &str,
    pid: Option<u32>,
    input: LaunchInput,
    current_host: impl Fn() -> bool,
) -> Option<(LaunchInput, bool)> {
    let created = input.0.as_ref().map(|o| o.created_after);
    let (mut last, confirmed) = ticket.follow_latest(
        input,
        |a, b| (a.1, a.2) == (b.1, b.2),
        |(origin, generation, click), repeated, latest| {
            let current = || current_host() && latest();
            if !current() { return false; }
            // 只在再次明确点击设置时允许拉回原窗。商店、计算器不猜测多实例归属。
            if repeated && platform_win32::apps_index::packaged_id(target).is_some_and(crate::activation::is_settings) {
                let intent = || current() && *generation == LATEST.load(Ordering::Relaxed)
                    && *click == platform_win32::last_lbutton_down_ms();
                if !intent() { return false; }
                log_input_event("app_activate", "stage=retry_existing_settings");
                match restore_before(target, origin.as_ref(), Some(Instant::now() + Duration::from_millis(900)), intent) {
                    Resume::Ready => return true,
                    Resume::Missing => {}
                    _ => return false,
                }
            }
            presentation::wait(target, pid, Duration::from_secs(6), current)
        },
    )?;
    if let (Some(first), Some(latest)) = (created, last.0.as_mut()) {
        latest.created_after = first;
    }
    Some((last, confirmed))
}

fn open_package(path: &str, origin: Option<Origin>, legacy: Option<std::path::PathBuf>) {
    let target = path.to_owned();
    let generation = LATEST.load(Ordering::Relaxed);
    let click = platform_win32::last_lbutton_down_ms();
    let start = Instant::now();
    let host = crate::uwp_session::generation();
    let guarded = host.is_some() || presentation::needs_check(&target)
        || crate::uwp_session::needs_activation_guard();
    let mut request = if guarded {
        let Some(ticket) = REQUESTS.begin(path, (origin.clone(), generation, click), host) else {
            log_input_event("app_activate", "stage=coalesced");
            return;
        };
        Some(ticket)
    } else { None };
    let job = std::thread::Builder::new().name("luma-app-activate".into()).spawn(move || {
        if let Some(exe) = legacy {
            // LTSC 等没有计算器包的环境保留系统桌面程序，只派发一次。
            if !platform_win32::apps_index::calculator_registered().unwrap_or(false) {
                match Command::new(&exe).spawn() {
                    Ok(child) => {
                        log_input_event("app_activate", "stage=calculator_native");
                        crate::activation::report(&target, None);
                        follow(origin, child, exe.to_str().map(str::to_owned));
                    }
                    Err(err) => crate::activation::report(&target, Some(io_hr(err))),
                }
                return;
            }
        }
        let (mut origin, mut generation, mut click, mut start) = (origin, generation, click, start);
        while let Some(ticket) = request.as_mut() {
            let outcome = resume_settings(&target, origin.as_ref(), start, generation, click);
            if outcome == Resume::Missing { break; }
            match ticket.settle(|(_, g, c)| (*g, *c) == (generation, click)) {
                None => return,
                Some(Err((next, g, c))) => {
                    (origin, generation, click, start) = (next, g, c, Instant::now());
                    continue;
                }
                Some(Ok(())) => {}
            }
            match outcome {
                Resume::Ready => {
                    log_input_event("app_activate", "stage=settings_reused");
                    crate::activation::report(&target, None);
                }
                Resume::Unconfirmed => crate::activation::report(&target, Some(0x800705B4)),
                Resume::Superseded => log_input_event("app_activate", "stage=restore_superseded"),
                Resume::Missing => unreachable!(),
            }
            return;
        }
        let mut host = host;
        let mut handed_off = false;
        let settings = platform_win32::apps_index::packaged_id(&target).is_some_and(crate::activation::is_settings);
        let result = loop {
            let current_host = move || host == crate::uwp_session::generation();
            let intent = NotificationIntent { host, generation, click };
            let live = move || !(settings || handed_off) || intent.unchanged();
            let ready = host.is_none_or(|epoch| crate::uwp_session::await_ready_while(epoch, live));
            if !current_host() {
                // 只有首次等待中明确不适配的宿主可以转入正常无宿主路径。
                // 已就绪、重启中或已进入系统派发的请求不在这里重放。
                if !ready && host.is_some() && crate::uwp_session::generation().is_none()
                    && matches!(crate::uwp_session::status(), platform_win32::takeover::AppHost::Unsupported)
                    && let Some((next, g, c)) = request.as_mut().and_then(|t| t.without_host())
                {
                    log_input_event("app_activate", "stage=unsupported_before_dispatch");
                    (origin, generation, click, host, handed_off) = (next, g, c, None, true);
                    continue;
                }
                log_input_event("app_activate", "stage=host_superseded");
                return;
            }
            if ready && live() {
                // 只在投递前取消。系统已经接受的请求不可因再次点击重复派发。
                let gate = pending::DispatchGate::default();
                let check = gate.watch(move || current_host() && live());
                let result = dispatch_package(&target, host, guarded.then_some(Duration::from_secs(8)), check);
                if !gate.rejected() { break result; }
            } else if live() {
                let Some((_, g, c)) = request.and_then(|ticket| ticket.finish()) else { return; };
                if current_host() && (!settings || (NotificationIntent { host, generation: g, click: c }).unchanged()) {
                    log_input_event("app_activate", "stage=host_unavailable");
                    crate::activation::report(&target, Some(0x800705B4));
                }
                return;
            }
            // 仅合并到同一请求的新点击可重新排队，不能重放已撤销的旧操作。
            let Some(ticket) = request.as_mut() else { return; };
            match ticket.settle(|(_, g, c)| (*g, *c) == (generation, click)) {
                Some(Err((next, g, c))) if current_host() => {
                    (origin, generation, click) = (next, g, c);
                }
                _ => {
                    log_input_event("app_activate", "stage=dispatch_superseded");
                    return;
                }
            }
        };
        let current_host = move || host == crate::uwp_session::generation();
        let input = (origin, generation, click);
        let ((origin, generation, click), confirmed) = if let Some(ticket) = request {
            if presentation::needs_check(&target) && let Ok(pid) = &result {
                let Some(checked) = confirm_launch(ticket, &target, *pid, input, current_host) else { return };
                checked
            } else {
                let Some(mut last) = ticket.finish() else { return };
                if let (Some(first), Some(latest)) = (input.0, last.0.as_mut()) {
                    latest.created_after = first.created_after;
                }
                (last, true)
            }
        } else { (input, true) };
        if !current_host() {
            log_input_event("app_activate", "stage=host_changed_during_activation");
            return;
        }
        if !confirmed {
            // 用户切走时不抢焦点，也不弹误导性的启动失败通知。
            if generation == LATEST.load(Ordering::Relaxed) && click == platform_win32::last_lbutton_down_ms() {
                log_input_event("app_activate", "stage=window_unconfirmed");
                crate::activation::report(&target, Some(0x800705B4));
            } else {
                log_input_event("app_activate", "stage=window_superseded");
            }
            return;
        }
        let hr = result.as_ref().err().map(|e| e.code().0 as u32);
        if let Some(code) = hr {
            let current = || can_resume(code, start.elapsed(), generation, click);
            if current() {
                match resume_package(&target, origin.as_ref(), current) {
                    Resume::Ready => {
                        log_input_event("app_activate", "stage=resumed");
                        crate::activation::report(&target, None);
                        return;
                    }
                    Resume::Superseded => {
                        log_input_event("app_activate", "stage=restore_superseded");
                        return;
                    }
                    _ => {}
                }
            }
            log_input_event("app_activate", &format!("stage=failed hr=0x{code:08X}"));
        }
        crate::activation::report(&target, hr);
        if let (Some(origin), Ok(Some(pid))) = (origin, result) { track(origin, pid, None, true, false); }
    });
    if let Err(error) = job { crate::activation::report(path, Some(io_hr(error))); }
}

fn io_hr(error: std::io::Error) -> u32 {
    error.raw_os_error().map(|code| windows::core::HRESULT::from_win32(code as u32).0 as u32)
        .unwrap_or(0x80004005)
}

#[test]
#[ignore = "固定客机冷启动显示设置，需核对实际页面"]
fn cold_guest_settings_protocol() {
    use windows::Win32::{
        System::Com::{CLSCTX_LOCAL_SERVER, CoAllowSetForegroundWindow},
        UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, IShellItem,
            IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem},
    };
    assert_eq!(std::env::var("LUMA_RESUME_LAB").as_deref(), Ok("activate50"));
    let target = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
    let id = platform_win32::apps_index::packaged_id(target).unwrap();
    let started = Instant::now();
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap(); }
    let mut stage = "parse";
    let result = (|| -> windows::core::Result<u32> {
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(w!("ms-settings:display"), None)?;
            stage = "array";
            let items: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item)?;
            stage = "manager";
            let manager: IApplicationActivationManager = CoCreateInstance(
                &ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            let _ = CoAllowSetForegroundWindow(&manager, None);
            stage = "protocol";
            manager.ActivateForProtocol(&HSTRING::from(id), &items)
        }
    })();
    unsafe { CoUninitialize(); }
    let hr = result.as_ref().err().map_or(0, |e| e.code().0 as u32);
    eprintln!("settings_protocol stage={stage} hr=0x{hr:08X} elapsed_ms={}", started.elapsed().as_millis());
    let pid = result.unwrap();
    assert_ne!(pid, 0);
    assert!(presentation::wait(target, Some(pid), Duration::from_secs(6), || true));
    eprintln!("settings_protocol ready=true pid={pid}");
}

#[test]
#[ignore = "仅在已打开设置的隔离客机执行"]
fn resume_guest_settings() {
    assert_eq!(std::env::var("LUMA_RESUME_LAB").as_deref(), Ok("activate50"));
    let settings = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
    assert_eq!(resume_package(r"shell:AppsFolder\Luma.None_abcdefghijklm!Missing", None, || true), Resume::Missing);
    assert_eq!(resume_package(settings, None, || true), Resume::Ready);
    let hwnd = unsafe { GetForegroundWindow() };
    assert!(presentation::wait(settings,None,Duration::from_secs(2), || true));
    assert!(!presentation::wait(settings,Some(u32::MAX),Duration::from_millis(200), || true));
    assert!(!presentation::ready_now(hwnd,CALCULATOR));
    for round in 0..8 {
        eprintln!("minimize cycle {round}");
        unsafe { let _ = ShowWindowAsync(hwnd, SW_MINIMIZE); }
        for _ in 0..40 {
            if unsafe { IsIconic(hwnd).as_bool() } { break; }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(unsafe { IsIconic(hwnd).as_bool() });
        assert!(!presentation::ready_now(hwnd, settings));
        assert!(!presentation::detached_frame(hwnd, CALCULATOR));
        assert_eq!(resume_package(settings, None, || false), Resume::Missing);
        let generation = LATEST.load(Ordering::Relaxed);
        let click = platform_win32::last_lbutton_down_ms();
        assert_eq!(resume_settings(CALCULATOR, None, Instant::now(), generation, click), Resume::Missing);
        assert_eq!(resume_settings(settings, None, Instant::now(), generation.wrapping_add(1), click), Resume::Superseded);
        assert_eq!(resume_settings(settings, None, Instant::now(), generation, click.wrapping_add(1)), Resume::Superseded);
        assert!(unsafe { IsIconic(hwnd).as_bool() });
        let start = Instant::now();
        let resumed = std::thread::spawn(move || resume_settings(settings, None, start, generation, click)).join().unwrap();
        eprintln!("resumed={resumed:?} elapsed={:?} foreground={:?} expected={hwnd:?} iconic={} ready={} current_click={} current_generation={}",
            start.elapsed(),unsafe { GetForegroundWindow() }, unsafe { IsIconic(hwnd).as_bool() },
            presentation::ready_now(hwnd,settings), click == platform_win32::last_lbutton_down_ms(), generation == LATEST.load(Ordering::Relaxed));
        assert_eq!(resumed, Resume::Ready);
        assert!(presentation::ready_now(hwnd, settings));
        eprintln!("settings warm resume {:?}", start.elapsed());
        assert_eq!(unsafe { GetForegroundWindow() }, hwnd);
    }
    // 还原真正生效后撤销请求，不能将用户切走误判为需要冷启动。
    unsafe { let _ = ShowWindowAsync(hwnd, SW_MINIMIZE); }
    for _ in 0..40 {
        if unsafe { IsIconic(hwnd).as_bool() } { break; }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(unsafe { IsIconic(hwnd).as_bool() });
    let cancelled = resume_package(settings, None, || unsafe { IsIconic(hwnd).as_bool() });
    assert_eq!(cancelled, Resume::Superseded);
    assert!(presentation::wait(settings, None, Duration::from_secs(2), || true));
    eprintln!("cancel_after_restore={cancelled:?}");
    // 模拟已派发激活、回读前又点击的窗口期，确认只还原原设置窗口。
    unsafe { let _ = ShowWindowAsync(hwnd, SW_MINIMIZE); }
    for _ in 0..40 {
        if unsafe { IsIconic(hwnd).as_bool() } { break; }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(unsafe { IsIconic(hwnd).as_bool() });
    let requests = pending::Requests::default();
    let generation = LATEST.load(Ordering::Relaxed);
    let click = platform_win32::last_lbutton_down_ms();
    let old = (None, generation.wrapping_sub(1), click);
    let ticket = requests.begin(settings, old.clone(), None).unwrap();
    assert!(requests.begin(settings, (None, generation, click), None).is_none());
    let (_, confirmed) = confirm_launch(ticket, settings, None, old, || true).unwrap();
    assert!(confirmed);
    assert_eq!(unsafe { GetForegroundWindow() }, hwnd);
    assert!(!unsafe { IsIconic(hwnd).as_bool() });
    eprintln!("confirmation_retry_same_frame={confirmed}");
    unsafe { let _ = ShowWindowAsync(hwnd, SW_MINIMIZE); }
    for _ in 0..40 {
        if unsafe { IsIconic(hwnd).as_bool() } { break; }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(unsafe { IsIconic(hwnd).as_bool() });
    let intent = NotificationIntent::capture();
    let live = std::sync::Arc::new(());
    let expired = NotificationIntent { click: intent.click.wrapping_sub(1), ..intent };
    let notify = |input| notification_package(settings, input, Instant::now() + Duration::from_secs(5),
        std::sync::Arc::downgrade(&live));
    assert_eq!(notify(expired), Err("superseded"));
    assert!(unsafe { IsIconic(hwnd).as_bool() });
    assert_eq!(notify(intent), Ok(()));
    assert_eq!(unsafe { GetForegroundWindow() }, hwnd);
    assert!(!unsafe { IsIconic(hwnd).as_bool() });
    eprintln!("notice_superseded_then_restored=true");
    eprintln!("calculator_registered={:?}", platform_win32::apps_index::calculator_registered());
}

#[test]
fn resume_only_recent_unavailable_shell_requests() {
    let generation = LATEST.load(Ordering::Relaxed);
    let click = platform_win32::last_lbutton_down_ms();
    let check = |hr, ms, g, c| can_resume(hr, Duration::from_millis(ms), g, c);
    assert!(check(0x87B20C15, 1, generation, click));
    assert!(check(0x80270257, 1, generation, click));
    assert!(!check(0x80070005, 1, generation, click));
    assert!(!check(0x87B20C15, 2000, generation, click));
    assert!(!check(0x87B20C15, 1, generation.wrapping_add(1), click));
    assert!(!check(0x87B20C15, 1, generation, click.wrapping_add(1)));
    assert!(platform_win32::apps_index::packaged_id(CALCULATOR).is_some());
}

// 保留原参数、Shell 默认操作和打包应用的系统激活路径。
pub(crate) fn open(path: &str) {
    let origin=Origin::capture();
    if platform_win32::apps_index::packaged_id(path).is_some(){
        open_package(path, origin, None);
        return;
    }
    if origin.is_none() && !platform_win32::apps_index::local_shortcut(path) {
        platform_win32::launch_app_path(path);
        return;
    }
    let target = path.to_owned();
    let result = std::thread::Builder::new().name("luma-launch-screen".into()).spawn(move || {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if com.is_ok() && let Some(package)=platform_win32::apps_index::packaged_shortcut(&target) {
                CoUninitialize();
                log_input_event("app_activate","stage=shortcut");
                open_package(&package,origin,None);
                return;
            }
            let file = HSTRING::from(target.as_str());
            let mut request = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
                lpVerb: w!("open"),
                lpFile: PCWSTR(file.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            if let Some(monitor) = origin.as_ref().and_then(Origin::monitor) {
                request.fMask |= SEE_MASK_HMONITOR;
                request.Anonymous = SHELLEXECUTEINFOW_0 { hMonitor: HANDLE(monitor.0) };
            }
            let result = ShellExecuteExW(&mut request);
            let handle = request.hProcess;
            let pid = if handle.is_invalid() { 0 } else { GetProcessId(handle) };
            let image = if result.is_ok() && origin.is_some() { expected_image(&target) } else { None };
            if com.is_ok() { CoUninitialize(); }
            if result.is_ok() {
                if let Some(origin)=origin {
                    let fresh = pid != 0 && origin.started_process(handle);
                    track(origin, pid, image, false, fresh);
                }
            } else {
                log_input_event("launch", "stage=shell failed");
            }
            if !handle.is_invalid() { let _ = CloseHandle(handle); }
        }
    });
    if result.is_err() { platform_win32::launch_app_path(path); }
}

pub(crate) fn open_url_or_path(path: &str) {
    if path == "ms-screenclip:" && crate::pure_shortcuts::capture_region() { return; }
    if let Some(page) = crate::settings_routes::uri(path) {
        if spawn_settings(page).is_ok() { return; }
    }
    open(path);
}

pub(crate) fn open_project_terminal(dir: &str) {
    let origin = Origin::capture();
    let dir = std::path::PathBuf::from(dir);
    let _ = std::thread::Builder::new().name("luma-launch-terminal".into()).spawn(move || {
        if dir.is_absolute() && let Some(exe) = SuiteApp::Terminal.installed_path()
            && let Ok(child) = Command::new(&exe).arg("--cwd").arg(&dir).spawn() {
            follow(origin, child, exe.to_str().map(str::to_owned));
            return;
        }
        let _ = shell_core::suite_apps::open_terminal(&dir);
    });
}

pub(crate) fn open_project_folder(dir: &str) {
    let origin = Origin::capture();
    let dir = dir.to_owned();
    let _ = std::thread::Builder::new().name("luma-launch-folder".into()).spawn(move || {
        if let Ok(host) = std::env::current_exe() {
            let exe = host.with_file_name("luma-files.exe");
            let mut cmd = Command::new(&exe);
            if !dir.is_empty() { cmd.arg("--open").arg(&dir); }
            if let Ok(child) = cmd.spawn() {
                follow(origin, child, exe.to_str().map(str::to_owned));
                return;
            }
        }
        platform_win32::open_project_folder(&dir);
    });
}

pub(crate) fn launch_registered_task_manager_async() {
    let origin = Origin::capture();
    platform_win32::launch_registered_task_manager_async();
    if let Some(origin) = origin {
        let _ = std::thread::Builder::new().name("luma-taskmgr-screen".into()).spawn(move || {
            let (_, exe) = platform_win32::task_takeover::presentation();
            track(origin, 0, exe.and_then(|p| p.into_os_string().into_string().ok()), false, false);
        });
    }
}

pub(crate) fn execute_system_action(kind: SystemActionKind) {
    match kind {
        SystemActionKind::TaskManager => launch_registered_task_manager_async(),
        SystemActionKind::Terminal => open_project_terminal(&std::env::var("USERPROFILE").unwrap_or_default()),
        SystemActionKind::Settings => open_url_or_path("ms-settings:"),
        other => platform_win32::execute_system_action(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(l: i32, t: i32, w: i32, h: i32) -> RECT {
        RECT { left: l, top: t, right: l + w, bottom: t + h }
    }

    #[test]
    fn target_is_the_requested_work_area_even_left_of_primary() {
        let src = rect(0, 30, 1920, 1020);
        let dst = rect(-1600, -300, 1600, 880);
        assert_eq!(project(rect(460, 240, 1000, 600), src, dst), Some(rect(-1300, -160, 1000, 600)));
        assert_eq!(project(rect(40, 40, 2200, 1300), src, dst), Some(dst));
        assert_eq!(project(rect(1900, 1020, 200, 120), src, dst), Some(rect(-200, 460, 200, 120)));
        assert!(project(rect(0, 0, 0, 100), src, dst).is_none());
    }

    #[test]
    fn placement_coordinates_do_not_add_the_taskbar_twice() {
        let area = MONITORINFO { rcMonitor: rect(-1200, 100, 1200, 900),
            rcWork: rect(-1180, 135, 1180, 865), ..Default::default() };
        assert_eq!(workspace(&area), rect(-1200, 100, 1180, 865));
    }

    #[test]
    fn explicit_launch_matches_only_pid_or_full_program_path() {
        assert!(identity(12, 12, None, None));
        assert!(!identity(0, 0, None, None));
        assert!(identity(7, 12, Some(r"D:\App\A.exe"), Some(r"d:\app\a.EXE")));
        assert!(!identity(7, 12, Some(r"D:\App\A.exe"), Some(r"C:\Other\A.exe")));
        for s in ["a.exe", r"C:\Windows\explorer.exe", r"\\share\app.exe", "https://host/one.exe"] {
            assert!(!identity(7, 0, Some(s), Some(s)));
        }
    }
}
