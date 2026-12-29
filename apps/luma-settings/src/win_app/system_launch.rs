//! 在后台请求系统页。协议被接受不代表窗口能交互。
use super::{AppState, SystemUi, targets};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::{
    Foundation::Uri,
    System::Launcher,
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

pub(super) const TIMER: usize = 11;
const LIMIT: Duration = Duration::from_secs(9);
type Outcome = Result<(), String>;

#[derive(Debug, Copy, Clone)]
pub(super) enum Request {
    Page(SystemUi),
    Catalog(usize),
}

pub(super) struct Launch {
    rx: Receiver<Outcome>,
    start: Instant,
}

fn trace(message: &str) {
    if std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1") {
        eprintln!("settings launch {message}");
    }
}

impl Launch {
    fn poll(&self) -> Option<Outcome> {
        match self.rx.try_recv() {
            Ok(out) => Some(out),
            Err(TryRecvError::Disconnected) => Some(Err("打开系统设置的任务已中断".into())),
            Err(TryRecvError::Empty) if self.start.elapsed() >= LIMIT => {
                Some(Err("Windows 设置未响应，仍可使用当前 Luma 页面".into()))
            }
            Err(TryRecvError::Empty) => None,
        }
    }
}

impl AppState {
    pub(super) fn launch_system(&mut self, request: Request) {
        if self.system_launch.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        if unsafe { SetTimer(Some(self.hwnd), TIMER, 100, None) } == 0 {
            self.report(Err("无法监测系统设置启动状态".into()));
            return;
        }
        let worker = std::thread::Builder::new()
            .name("settings-launch".into())
            .spawn(move || {
                trace(&format!("begin {request:?}"));
                let result = match request {
                    Request::Page(target) => target.open(),
                    Request::Catalog(index) => targets::open_system_target(index)
                        .then_some(())
                        .ok_or_else(|| "系统页面未打开或无响应".to_string()),
                };
                let _ = tx.send(result);
            });
        if worker.is_err() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
            self.report(Err("无法启动系统设置任务".into()));
            return;
        }
        self.refresh_on_return = true;
        self.system_launch = Some(Launch {
            rx,
            start: Instant::now(),
        });
    }

    pub(super) fn poll_system_launch(&mut self) {
        let Some(result) = self.system_launch.as_ref().and_then(Launch::poll) else {
            return;
        };
        self.system_launch = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        if let Err(err) = result {
            trace("failed");
            self.refresh_on_return = false;
            self.report(Err(err));
            self.render();
        } else {
            trace("ready");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PageWindow {
    frame: isize,
    body: isize,
    pid: u32,
}

fn responsive(window: HWND) -> bool {
    unsafe {
        let mut rect = RECT::default();
        IsWindowVisible(window).as_bool()
            && GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_DISABLED.0 == 0
            && !IsHungAppWindow(window).as_bool()
            && GetClientRect(window, &mut rect).is_ok()
            && rect.right > 0
            && rect.bottom > 0
            && SendMessageTimeoutW(
                window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                150,
                None,
            )
            .0 != 0
    }
}

fn usable_class(class: &[u16]) -> bool {
    [
        "ApplicationFrameWindow",
        "Windows.UI.Core.CoreWindow",
        "WinUIDesktopWin32WindowClass",
    ]
    .iter()
    .any(|name| class.iter().copied().eq(name.encode_utf16()))
}

fn inspect_page(window: HWND) -> Option<PageWindow> {
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(window, &mut class) as usize;
        if !usable_class(&class[..n]) {
            return None;
        }
        let framed = class[..n]
            .iter()
            .copied()
            .eq("ApplicationFrameWindow".encode_utf16());
        let target = if framed {
            FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None).ok()?
        } else {
            window
        };
        let mut pid = 0;
        GetWindowThreadProcessId(target, Some(&mut pid));
        let path = platform_win32::process_exe_path_for_pid(pid)?;
        if pid == 0
            || !path
                .to_ascii_lowercase()
                .ends_with(r"\immersivecontrolpanel\systemsettings.exe")
        {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).ok()?;
        if cloaked != 0 || !responsive(window) || (framed && !responsive(target)) {
            return None;
        }
        let mut after = 0;
        GetWindowThreadProcessId(target, Some(&mut after));
        if pid != after || (framed && !IsChild(window, target).as_bool()) {
            return None;
        }
        Some(PageWindow {
            frame: window.0 as isize,
            body: target.0 as isize,
            pid,
        })
    }
}

// 仅确认当前可交互的内容，不能用背后的旧设置窗口替代本次启动。
fn ready() -> Option<PageWindow> {
    let frame = unsafe { GetForegroundWindow() };
    let page = inspect_page(frame)?;
    (frame == unsafe { GetForegroundWindow() }).then_some(page)
}

const SETTINGS_APP: &str = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
static ROOT_REQUEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn allow_root_retry(uri: &str, from: HWND, current: HWND, elapsed: Duration) -> bool {
    uri == "ms-settings:"
        && !from.is_invalid()
        && from == current
        && elapsed < Duration::from_secs(6)
}

fn launch_root(started: Instant, current: impl Fn() -> bool + Send + 'static) -> Outcome {
    trace("root_activation");
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
        .map_err(|_| "无法初始化 Windows 应用服务".to_string())?;
    let result = platform_win32::apps_index::activate_packaged_guarded(
        SETTINGS_APP,
        Some(started + Duration::from_secs(7)),
        current,
    );
    unsafe { RoUninitialize() };
    result.map(|_| ()).map_err(|err| {
        let hr = err.code().0 as u32;
        if hr == 0x800704C7 {
            trace("root_activation_cancelled");
            return "已取消打开 Windows 设置".into();
        }
        trace(&format!("root_activation_failed hr=0x{hr:08X}"));
        format!("Windows 设置启动失败（0x{hr:08X}），可继续使用当前页面")
    })
}

fn stable(previous: Option<PageWindow>, current: Option<PageWindow>) -> bool {
    current.is_some() && previous == current
}

fn explorer_owns_desktop() -> bool {
    // Luma 托盘也有 Shell_TrayWnd，按桌面实际所有者判断。
    let mut pid = 0;
    unsafe {
        let desktop = GetShellWindow();
        if desktop.0.is_null() || GetWindowThreadProcessId(desktop, Some(&mut pid)) == 0 {
            return false;
        }
    }
    platform_win32::process_exe_path_for_pid(pid).is_some_and(|path| {
        std::path::Path::new(&path)
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
    })
}

// 留出两次窗口响应检查的时间。超时后不能再次投递相同的 URI。
fn await_protocol(
    mut poll: impl FnMut() -> Option<bool>,
    expired: impl Fn() -> bool,
    cancel: impl FnOnce(),
) -> Result<bool, String> {
    loop {
        if expired() {
            trace("protocol_timeout");
            cancel();
            return Err("Windows 设置启动超时，可在当前页面重试".into());
        }
        if let Some(accepted) = poll() {
            return Ok(accepted);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

pub(super) fn open_uri(uri: &str) -> Outcome {
    if !uri.starts_with("ms-settings:") {
        return Err("无效的系统设置地址".into());
    }
    let _root = if uri == "ms-settings:" {
        Some(
            ROOT_REQUEST
                .try_lock()
                .map_err(|_| "Windows 仍在处理上一次设置请求".to_string())?,
        )
    } else {
        None
    };
    let from = unsafe {
        let frame = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(frame, Some(&mut pid));
        if pid == std::process::id() {
            frame
        } else {
            HWND::default()
        }
    };
    let started = Instant::now();
    let runtime = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let accepted = if runtime.is_ok() {
        use windows_future::AsyncStatus;
        let launched =
            match Uri::CreateUri(&HSTRING::from(uri)).and_then(|u| Launcher::LaunchUriAsync(&u)) {
                Ok(op) => await_protocol(
                    || match op.Status() {
                        Ok(AsyncStatus::Started) => None,
                        Ok(AsyncStatus::Completed) => Some(op.GetResults().unwrap_or(false)),
                        _ => Some(false),
                    },
                    || started.elapsed() >= Duration::from_secs(6),
                    || {
                        let _ = op.Cancel();
                    },
                ),
                Err(_) => Ok(false),
            };
        unsafe { RoUninitialize() };
        launched?
    } else {
        false
    };
    if !accepted {
        trace("rejected");
        if !explorer_owns_desktop() {
            // 只允许无参数入口回退，不能把目标子页替换为首页。
            if !allow_root_retry(
                uri,
                from,
                unsafe { GetForegroundWindow() },
                started.elapsed(),
            ) {
                return Err("未能打开指定的 Windows 设置页面，可继续使用 Luma 设置".into());
            }
            // 创建激活管理器和查询注册入口都可能耗时，派发前再次核对发起窗口。
            let owner = from.0 as isize;
            launch_root(started, move || {
                let foreground = unsafe { GetForegroundWindow() };
                let mut pid = 0;
                if foreground.0 as isize != owner { return false; }
                unsafe { GetWindowThreadProcessId(foreground, Some(&mut pid)); }
                pid == std::process::id()
            })?;
        } else {
            if started.elapsed() >= LIMIT {
                return Err("Windows 设置未响应".into());
            }
            trace("shell fallback");
            let instance = unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    &HSTRING::from(uri),
                    None,
                    None,
                    SW_SHOWNORMAL,
                )
            };
            if instance.0 as isize <= 32 {
                return Err("Windows 未接受设置请求".into());
            }
        }
    }
    trace("accepted");
    let mut seen = None;
    while started.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(250));
        let ok = ready();
        if stable(seen, ok) {
            return Ok(());
        }
        seen = ok;
    }
    Err("Windows 设置窗口未就绪，可继续使用当前 Luma 页面".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "isolated VMware desktop only"]
    fn guest_settings_root_activation() {
        assert_eq!(
            std::env::var("LUMA_ACTIVATION_LAB").as_deref(),
            Ok("root74")
        );
        let pure = std::env::var("LUMA_ACTIVATION_NO_EXPLORER").as_deref() == Ok("1");
        assert_eq!(explorer_owns_desktop(), !pure);
        let start = Instant::now();
        launch_root(start, || true).unwrap();
        let mut seen = None;
        while start.elapsed() < Duration::from_secs(8) {
            let now = ready();
            if stable(seen, now) {
                assert_eq!(explorer_owns_desktop(), !pure);
                return;
            }
            seen = now;
            std::thread::sleep(Duration::from_millis(250));
        }
        panic!("no responsive foreground settings window");
    }
    #[test]
    fn settings_cancelled_retry_never_reaches_activation() {
        let cancelled = launch_root(Instant::now(), || false);
        assert_eq!(cancelled, Err("已取消打开 Windows 设置".into()));
    }

    #[test]
    fn settings_root_retry_preserves_page_and_focus() {
        let a = HWND(1usize as _);
        let b = HWND(2usize as _);
        assert!(platform_win32::apps_index::packaged_id(SETTINGS_APP).is_some());
        assert!(allow_root_retry("ms-settings:", a, a, Duration::ZERO));
        assert!(!allow_root_retry(
            "ms-settings:network-wifi",
            a,
            a,
            Duration::ZERO
        ));
        assert!(!allow_root_retry("ms-settings:", a, b, Duration::ZERO));
        assert!(!allow_root_retry(
            "ms-settings:",
            a,
            a,
            Duration::from_secs(6)
        ));
        assert!(!allow_root_retry(
            "ms-settings:",
            HWND::default(),
            HWND::default(),
            Duration::ZERO
        ));
    }
    #[test]
    fn protocol_timeout_cancels_once_without_shell_retry() {
        let mut cancels = 0;
        let mut polls = 0;
        let result = await_protocol(
            || {
                polls += 1;
                None
            },
            || true,
            || cancels += 1,
        );
        assert!(result.is_err());
        assert_eq!((polls, cancels), (0, 1));
        for accepted in [true, false] {
            let result = await_protocol(|| Some(accepted), || false, || panic!());
            assert_eq!(result, Ok(accepted));
        }
    }
    #[test]
    fn popup_and_changing_content_do_not_confirm_settings() {
        assert!(!usable_class(
            &"Xaml_WindowedPopupClass".encode_utf16().collect::<Vec<_>>()
        ));
        assert!(usable_class(
            &"ApplicationFrameWindow".encode_utf16().collect::<Vec<_>>()
        ));
        let page = PageWindow {
            frame: 1,
            body: 2,
            pid: 3,
        };
        assert!(!stable(None, None));
        assert!(!stable(None, Some(page)));
        assert!(!stable(Some(page), Some(PageWindow { body: 4, ..page })));
        assert!(!stable(Some(page), Some(PageWindow { pid: 5, ..page })));
        assert!(stable(Some(page), Some(page)));
    }
    #[test]
    fn launch_late_reply_is_isolated() {
        let (tx, rx) = mpsc::channel();
        let mut job = Launch {
            rx,
            start: Instant::now(),
        };
        assert!(job.poll().is_none());
        job.start -= LIMIT;
        assert!(job.poll().unwrap().is_err());
        drop(job);
        assert!(tx.send(Ok(())).is_err());
    }
    #[test]
    fn launch_failure_and_success() {
        let (tx, rx) = mpsc::channel();
        let job = Launch {
            rx,
            start: Instant::now(),
        };
        tx.send(Ok(())).unwrap();
        drop(tx);
        assert_eq!(job.poll(), Some(Ok(())));
        assert!(job.poll().unwrap().is_err());
        assert!(open_uri("invalid").is_err());
    }
}
