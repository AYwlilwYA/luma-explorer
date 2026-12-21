use shell_protocol::Rect;
use std::cell::RefCell;
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    },
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Overlay {
    hwnd: HWND,
    pid: u32,
    bounds: Rect,
}

thread_local! {
    static ACTIVE: RefCell<Vec<Overlay>> = const { RefCell::new(Vec::new()) };
}

fn fills(bounds: Rect, display: Rect) -> bool {
    !bounds.is_empty() && !display.is_empty() && bounds.covers(&display, 4)
}

fn monitor(hwnd: HWND) -> Rect {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }
        .as_bool()
    {
        return Rect::default();
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcMonitor;
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

// 只匹配覆盖屏幕的无边框选区，排除编辑器、置顶贴图和普通最大化窗口。
fn capture_surface(style: u32, ex: u32, class: &str, process: &str) -> bool {
    if ex & WS_EX_TOPMOST.0 == 0 || style & WS_CAPTION.0 == WS_CAPTION.0 {
        return false;
    }
    let class = class.to_ascii_lowercase();
    if [
        "lumascreenshotoverlay",
        "snippercaptureform",
        "screenclipping",
        "screenshotoverlay",
        "screenshotwindow",
        "screencaptureoverlay",
        "snippingoverlay",
        "snippingwindow",
        "captureoverlay",
        "screencutwindow",
    ]
    .iter()
    .any(|tag| class.contains(*tag))
    {
        return true;
    }
    if style & (WS_THICKFRAME.0 | WS_MAXIMIZE.0) != 0 {
        return false;
    }
    let name = process.to_ascii_lowercase();
    match name.trim_end_matches(".exe") {
        "screenclippinghost" | "snippingtool" | "screensketch" => true,
        "snipaste" | "pixpin" | "sharex" | "greenshot" | "lightshot" | "flameshot"
        | "fscapture" | "picpick" | "ksnip" | "faststonecapture" => style & WS_POPUP.0 != 0,
        "wechat" | "weixin" | "qq" | "dingtalk" | "feishu" | "lark" => {
            style & WS_POPUP.0 != 0 && ex & WS_EX_LAYERED.0 != 0 && ex & WS_EX_TOOLWINDOW.0 != 0
        }
        _ => false,
    }
}

fn inspect(hwnd: HWND, ex: u32) -> Option<Overlay> {
    if ex & WS_EX_TOPMOST.0 == 0
        || !unsafe { IsWindowVisible(hwnd) }.as_bool()
        || unsafe { IsIconic(hwnd) }.as_bool()
    {
        return None;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    if style & WS_CAPTION.0 == WS_CAPTION.0 {
        return None;
    }
    let (pid, _) = platform_win32::read_window_pid_tid(hwnd);
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let bounds = platform_win32::read_window_rect(hwnd);
    if bounds.width() < 240 || bounds.height() < 180 || !fills(bounds, monitor(hwnd)) {
        return None;
    }
    let mut cloaked = 0u32;
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast(),
            4,
        )
    }
    .is_ok()
        && cloaked != 0
        || platform_win32::is_transparent_zero_alpha_window(hwnd)
    {
        return None;
    }
    let mut name = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut name) }.max(0) as usize;
    let class = String::from_utf16_lossy(&name[..len]);
    if !capture_surface(style, ex, &class, "") {
        let process = platform_win32::process_exe_name_for_pid(pid)?;
        if !capture_surface(style, ex, &class, &process) {
            return None;
        }
    }
    Some(Overlay { hwnd, pid, bounds })
}

// 在现有层级维护批次内只遍历置顶窗口，不依赖截图工具取得焦点。
pub fn refresh() {
    let mut candidates = Vec::new();
    let mut current = unsafe { GetTopWindow(None) }.ok();
    for _ in 0..96 {
        let Some(hwnd) = current else {
            break;
        };
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if ex & WS_EX_TOPMOST.0 == 0 && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            break;
        }
        if let Some(overlay) = inspect(hwnd, ex) {
            candidates.push(overlay);
        }
        current = unsafe { GetWindow(hwnd, GW_HWNDNEXT) }
            .ok()
            .filter(|next| *next != hwnd);
    }
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        if *active != candidates {
            tracing::debug!(target: "luma::layers", captures = candidates.len(), "截屏覆盖层变化");
            *active = candidates;
        }
    });
}

pub fn selecting() -> bool {
    let own = unsafe { FindWindowW(windows::core::w!("LumaScreenshotOverlay"), windows::core::PCWSTR::null()) };
    if own.is_ok_and(|h| unsafe { IsWindowVisible(h).as_bool() }) { return true; }
    let fg = unsafe { GetForegroundWindow() };
    !fg.0.is_null() && is_overlay(fg)
}

pub fn is_overlay(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    inspect(hwnd, ex).is_some()
}

pub fn covers_monitor(display: Rect) -> bool {
    ACTIVE.with(|active| active.borrow().iter().any(|o| fills(o.bounds, display)))
}

fn covering(target: HWND) -> Option<HWND> {
    let candidate = ACTIVE.with(|active| {
        let overlays = active.borrow();
        if overlays.is_empty() {
            return None;
        }
        let display = monitor(target);
        overlays
            .iter()
            .rev()
            .find(|o| fills(o.bounds, display))
            .copied()
    })?;
    let hwnd = candidate.hwnd;
    (platform_win32::read_window_pid_tid(hwnd).0 == candidate.pid
        && unsafe { IsWindowVisible(hwnd) }.as_bool()
        && unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0)
        .then_some(hwnd)
}

// 只调整当前进程的外壳窗口，绝不提升或激活截图工具。
pub fn yield_layer(target: HWND) -> bool {
    let Some(overlay) = covering(target) else {
        return false;
    };
    if platform_win32::read_window_pid_tid(target).0 == std::process::id()
        && unsafe { IsWindowVisible(target) }.as_bool()
        && platform_win32::is_window_above_in_z_order(target, overlay)
    {
        let moved = unsafe {
            SetWindowPos(
                target,
                Some(overlay),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
            )
        }
        .is_ok();
        tracing::debug!(target: "luma::layers", moved, "外壳窗口让位截屏");
    }
    true
}

// 收放动画的连续移动保留坐标和显示标志，不越过截图层。
pub fn guard_raise(pos: &mut WINDOWPOS) {
    if pos.flags.contains(SWP_NOZORDER)
        || !(pos.hwndInsertAfter == HWND_TOPMOST || pos.hwndInsertAfter == HWND_TOP)
    {
        return;
    }
    if let Some(overlay) = covering(pos.hwnd) {
        pos.hwndInsertAfter = overlay;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_surface_filters_editor_and_foreign_pinned_windows() {
        let popup = WS_POPUP.0;
        let top = WS_EX_TOPMOST.0;
        assert!(capture_surface(
            popup,
            top,
            "Microsoft-Windows-SnipperCaptureForm",
            ""
        ));
        assert!(capture_surface(
            popup,
            top,
            "Windows.UI.Core.CoreWindow",
            "ScreenClippingHost.exe"
        ));
        assert!(capture_surface(popup, top, "QtWindow", "PixPin"));
        assert!(capture_surface(popup, top, "QtWindow", "Snipaste"));
        assert!(!capture_surface(popup, top, "QtWindow", "Game"));
        assert!(!capture_surface(popup, top, "QtWindow", "WeChat"));
        assert!(!capture_surface(
            popup,
            0,
            "ScreenClippingOverlay",
            "SnippingTool"
        ));
        assert!(!capture_surface(
            popup | WS_CAPTION.0,
            top,
            "ScreenClippingOverlay",
            "SnippingTool"
        ));
        assert!(capture_surface(WS_POPUP.0, top, "LumaScreenshotOverlay", "luma-snip"));
        assert!(!capture_surface(WS_POPUP.0, top, "LumaSnipEditor", "luma-snip"));
        assert!(!capture_surface(WS_MAXIMIZE.0, top, "QtWindow", "PixPin"));
    }

    #[test]
    fn screenshot_overlay_only_yields_on_covered_displays() {
        let left = Rect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let right = Rect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let all = Rect {
            left: -1920,
            ..right
        };
        assert!(fills(left, left) && !fills(left, right));
        assert!(fills(all, left) && fills(all, right));
        assert!(!fills(
            Rect {
                bottom: 700,
                ..left
            },
            left
        ));
        assert!(!fills(Rect::default(), left));
        assert!(!fills(all, Rect::default()));
    }
}
