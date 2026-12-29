//! 在激活线程核对前台承载窗口与实际应用内容，不在消息循环中等待。
use super::{CALCULATOR, class_is, eligible, read_window_pid_tid};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

const STORE: &str = r"shell:AppsFolder\Microsoft.WindowsStore_8wekyb3d8bbwe!App";

pub(super) fn needs_check(target: &str) -> bool {
    target.eq_ignore_ascii_case(CALCULATOR)
        || target.eq_ignore_ascii_case(STORE)
        || platform_win32::apps_index::packaged_id(target)
            .is_some_and(crate::activation::is_settings)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    frame: isize,
    owner: (u32, u32),
    body: isize,
    content: (u32, u32),
}

// 最小化时 Windows 可把 CoreWindow 暂时移出外框。仅记住本会话中
// 曾在前台完整核验的设置窗口对，不能把其他空框架当成设置。
static SETTINGS: std::sync::Mutex<Option<Sample>> = std::sync::Mutex::new(None);

fn remember_settings(target: &str, window: Sample) {
    if window.frame != window.body
        && platform_win32::apps_index::packaged_id(target)
            .is_some_and(crate::activation::is_settings)
    {
        *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(window);
    }
}

pub(super) fn detached_settings(frame: HWND, target: &str) -> bool {
    use platform_win32::icon_extract::matches_package_window;
    if !platform_win32::apps_index::packaged_id(target).is_some_and(crate::activation::is_settings)
        || !unsafe { IsIconic(frame).as_bool() }
    {
        return false;
    }
    let Some(saved) = *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) else {
        return false;
    };
    let body = HWND(saved.body as _);
    saved.frame == frame.0 as isize
        && read_window_pid_tid(frame) == saved.owner
        && read_window_pid_tid(body) == saved.content
        && class_is(frame, "ApplicationFrameWindow")
        && class_is(body, "Windows.UI.Core.CoreWindow")
        && unsafe { GetAncestor(body, GA_ROOT) == body }
        && unsafe { FindWindowExW(Some(frame), None, w!("Windows.UI.Core.CoreWindow"), None) }
            .is_err()
        && matches_package_window(body, saved.content.0, target)
}

// IsIconic 会先于 CoreWindow 脱离生效。仅在已确认的同一设置窗口上等待交接。
pub(super) fn settling_settings(frame: HWND, target: &str) -> bool {
    if !platform_win32::apps_index::packaged_id(target).is_some_and(crate::activation::is_settings)
        || !unsafe { IsIconic(frame).as_bool() }
    {
        return false;
    }
    let Some(saved) = *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) else {
        return false;
    };
    let body = HWND(saved.body as _);
    saved.frame == frame.0 as isize
        && read_window_pid_tid(frame) == saved.owner
        && read_window_pid_tid(body) == saved.content
        && unsafe { IsChild(frame, body) }.as_bool()
}

fn responsive(hwnd: HWND) -> bool {
    let mut rect = RECT::default();
    unsafe {
        IsWindowVisible(hwnd).as_bool()
            && !IsHungAppWindow(hwnd).as_bool()
            && GetClientRect(hwnd, &mut rect).is_ok()
            && rect.right > 0
            && rect.bottom > 0
            && SendMessageTimeoutW(
                hwnd,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                120,
                None,
            )
            .0 != 0
    }
}

fn sample(frame: HWND, target: &str, pid: Option<u32>) -> Option<Sample> {
    use platform_win32::icon_extract::matches_package_window;
    if frame.is_invalid() || !eligible(frame) || unsafe { IsIconic(frame).as_bool() } {
        return None;
    }
    let owner = read_window_pid_tid(frame);
    let framed = class_is(frame, "ApplicationFrameWindow");
    let body = if framed {
        unsafe { FindWindowExW(Some(frame), None, w!("Windows.UI.Core.CoreWindow"), None) }.ok()?
    } else {
        if class_is(frame, "Xaml_WindowedPopupClass") {
            return None;
        }
        frame
    };
    let content = read_window_pid_tid(body);
    if content.0 == 0
        || pid.is_some_and(|p| p != content.0)
        || !matches_package_window(frame, owner.0, target)
        || !responsive(frame)
        || (framed && !responsive(body))
    {
        return None;
    }
    if read_window_pid_tid(frame) != owner
        || read_window_pid_tid(body) != content
        || (framed && !unsafe { IsChild(frame, body) }.as_bool())
        || !matches_package_window(frame, owner.0, target)
    {
        return None;
    }
    Some(Sample {
        frame: frame.0 as _,
        owner,
        body: body.0 as _,
        content,
    })
}

fn stable(prev: Option<Sample>, next: Option<Sample>) -> bool {
    next.is_some() && next == prev
}

// 只观察本次启动实际到过前台的窗口，不把后台残留进程视为成功。
pub(super) fn wait(
    target: &str,
    pid: Option<u32>,
    budget: Duration,
    current: impl Fn() -> bool,
) -> bool {
    let start = Instant::now();
    let mut previous = None;
    while start.elapsed() < budget && current() {
        let frame = unsafe { GetForegroundWindow() };
        let now = sample(frame, target, pid);
        if stable(previous, now) && current() && frame == unsafe { GetForegroundWindow() } {
            if let Some(identity) = now {
                remember_settings(target, identity);
            }
            return true;
        }
        previous = now;
        std::thread::sleep(Duration::from_millis(90).min(budget.saturating_sub(start.elapsed())));
    }
    false
}

pub(super) fn ready_now(hwnd: HWND, target: &str) -> bool {
    if !needs_check(target) {
        return true;
    }
    let Some(identity) = sample(hwnd, target, None) else {
        return false;
    };
    if unsafe { GetForegroundWindow() } == hwnd {
        remember_settings(target, identity);
    }
    true
}

#[test]
fn presentation_identity_and_scope() {
    assert!(needs_check(STORE));
    assert!(needs_check(CALCULATOR));
    assert!(!needs_check(&format!("{STORE}.other")));
    assert!(!needs_check("unknown"));
    let a = Sample {
        frame: 12,
        owner: (42, 43),
        body: 14,
        content: (54, 55),
    };
    assert!(!stable(None, None));
    assert!(!stable(Some(a), None));
    assert!(!stable(
        Some(a),
        Some(Sample {
            content: (56, 55),
            ..a
        })
    ));
    assert!(!stable(Some(a), Some(Sample { body: 15, ..a })));
    assert!(stable(Some(a), Some(a)));
}
