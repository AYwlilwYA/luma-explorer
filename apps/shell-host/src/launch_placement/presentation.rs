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

#[derive(Clone, Copy, PartialEq, Eq)]
enum KnownApp { Settings, Calculator, Store }

fn known(target: &str) -> Option<KnownApp> {
    if target.eq_ignore_ascii_case(CALCULATOR) { Some(KnownApp::Calculator) }
    else if target.eq_ignore_ascii_case(STORE) { Some(KnownApp::Store) }
    else if platform_win32::apps_index::packaged_id(target).is_some_and(crate::activation::is_settings) {
        Some(KnownApp::Settings)
    } else { None }
}

pub(super) fn needs_check(target: &str) -> bool {
    known(target).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    frame: isize,
    owner: (u32, u32),
    body: isize,
    content: (u32, u32),
}

// 每个应用只保留最后一次在前台核实的外框与内容配对，不缓存标题或路径。
#[derive(Default)]
struct Frames([Option<Sample>; 3]);

impl Frames {
    fn remember(&mut self, app: KnownApp, window: Sample) {
        for slot in &mut self.0 {
            if slot.is_some_and(|s| s.frame == window.frame || s.body == window.body) {
                *slot = None;
            }
        }
        self.0[app as usize] = (window.frame != window.body).then_some(window);
    }

    fn lookup(&self, app: KnownApp, frame: isize) -> Option<Sample> {
        self.0[app as usize].filter(|saved| saved.frame == frame)
    }
}

static FRAMES: std::sync::Mutex<Frames> = std::sync::Mutex::new(Frames([None; 3]));

fn remember_frame(target: &str, window: Sample) {
    if let Some(app) = known(target) {
        FRAMES.lock().unwrap_or_else(|e| e.into_inner()).remember(app, window);
    }
}

fn minimized(frame: HWND, target: &str) -> Option<Sample> {
    let app = known(target)?;
    if !unsafe { IsIconic(frame).as_bool() } { return None; }
    let saved = FRAMES.lock().unwrap_or_else(|e| e.into_inner()).lookup(app, frame.0 as _)?;
    let body = HWND(saved.body as _);
    (read_window_pid_tid(frame) == saved.owner && read_window_pid_tid(body) == saved.content)
        .then_some(saved)
}

pub(super) fn detached_frame(frame: HWND, target: &str) -> bool {
    use platform_win32::icon_extract::matches_package_window;
    let Some(saved) = minimized(frame, target) else { return false; };
    let body = HWND(saved.body as _);
    class_is(frame, "ApplicationFrameWindow")
        && class_is(body, "Windows.UI.Core.CoreWindow")
        && unsafe { GetAncestor(body, GA_ROOT) == body }
        && unsafe { FindWindowExW(Some(frame), None, w!("Windows.UI.Core.CoreWindow"), None) }
            .is_err()
        && matches_package_window(body, saved.content.0, target)
}

// IsIconic 会先于 CoreWindow 脱离生效。仅在已确认的同一应用窗口上等待交接。
pub(super) fn settling_frame(frame: HWND, target: &str) -> bool {
    let Some(saved) = minimized(frame, target) else { return false; };
    let body = HWND(saved.body as _);
    unsafe { IsChild(frame, body) }.as_bool()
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
        || (framed && (!matches_package_window(body, content.0, target) || !responsive(body)))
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
                remember_frame(target, identity);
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
        remember_frame(target, identity);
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

#[test]
fn verified_frames_are_isolated_and_reused_handles_are_invalidated() {
    let mut frames = Frames::default();
    let calc = Sample { frame: 1, body: 2, owner: (10, 20), content: (11, 21) };
    let store = Sample { frame: 3, body: 4, ..calc };
    let settings = Sample { frame: 5, body: 6, ..calc };
    frames.remember(KnownApp::Calculator, calc);
    frames.remember(KnownApp::Store, store);
    frames.remember(KnownApp::Settings, settings);
    assert_eq!(frames.lookup(known(CALCULATOR).unwrap(), 1), Some(calc));
    assert_eq!(frames.lookup(known(STORE).unwrap(), 3), Some(store));
    assert_eq!(frames.lookup(KnownApp::Settings, 5), Some(settings));
    assert_eq!(frames.lookup(KnownApp::Calculator, 3), None);
    frames.remember(KnownApp::Settings, Sample { frame: 1, body: 4, ..settings });
    assert_eq!(frames.lookup(KnownApp::Calculator, 1), None);
    assert_eq!(frames.lookup(KnownApp::Store, 3), None);
    frames.remember(KnownApp::Settings, Sample { frame: 1, body: 1, ..settings });
    assert_eq!(frames.lookup(KnownApp::Settings, 1), None);
}
