//! 纯壳下将仍留在显示器上的最小化标题条移出虚拟桌面。
use platform_win32::{
    is_desktop_or_shell_window, is_taskbar_eligible_window, log_input_event, read_window_pid_tid,
};
use std::{
    collections::HashMap,
    sync::{
        OnceLock,
        mpsc::{SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Gdi::*,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::*,
        },
    },
    core::BOOL,
};

// 仅合并纯壳发来的检查请求，不在界面线程枚举窗口。
pub fn sweep() {
    static REQUEST: OnceLock<Option<SyncSender<Instant>>> = OnceLock::new();
    let sender = REQUEST.get_or_init(|| {
        let (tx, rx) = sync_channel::<Instant>(1);
        thread::Builder::new()
            .name("luma-minimized-bars".into())
            .spawn(move || {
                let mut retries = HashMap::new();
                while let Ok(request) = rx.recv() {
                    if request.elapsed() < Duration::from_millis(500) {
                        scan(&mut retries);
                    }
                }
            })
            .ok()?;
        Some(tx)
    });
    if let Some(tx) = sender {
        let _ = tx.try_send(Instant::now());
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Strip {
    owner: (u32, u32),
    rect: RECT,
    normal: RECT,
    parked_x: i32,
}

fn allowed(style: u32, ex: u32) -> bool {
    let required = (WS_VISIBLE | WS_MINIMIZE).0;
    style & required == required
        && style & (WS_CHILD | WS_MAXIMIZE).0 == 0
        && ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 == 0
}

// 只越过桌面左边界一个条宽，避免移动到远处或改变纵向位置。
fn parked_x(r: RECT, left: i32, cx: i32, cy: i32) -> Option<i32> {
    let w = r.right.checked_sub(r.left)?;
    let h = r.bottom.checked_sub(r.top)?;
    if cx <= 0
        || cy <= 0
        || w <= 0
        || h <= 0
        || w > cx.saturating_mul(2)
        || h > cy.saturating_mul(2)
    {
        return None;
    }
    let x = left.checked_sub(w)?.checked_sub(8)?;
    (x >= i16::MIN as i32 && r.right > left).then_some(x)
}

fn snapshot(hwnd: HWND) -> Option<Strip> {
    unsafe {
        if !IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        // 最小化窗口的 MonitorFromWindow 返回还原位置对应的屏幕。
        if MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).0.is_null() {
            return None;
        }
        let owner = read_window_pid_tid(hwnd);
        if owner.0 == 0
            || owner.1 == 0
            || owner.0 == std::process::id()
            || !allowed(
                GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
            )
            || GetAncestor(hwnd, GA_ROOTOWNER) != hwnd
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || IsHungAppWindow(hwnd).as_bool()
            || is_desktop_or_shell_window(hwnd)
            || !is_taskbar_eligible_window(hwnd)
        {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            return None;
        }
        let parked_x = parked_x(
            rect,
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetricsForDpi(SM_CXMINIMIZED, dpi),
            GetSystemMetricsForDpi(SM_CYMINIMIZED, dpi),
        )?;
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(hwnd, &mut p).ok()?;
        if p.showCmd != SW_SHOWMINIMIZED.0 as u32 {
            return None;
        }
        Some(Strip {
            owner,
            rect,
            normal: p.rcNormalPosition,
            parked_x,
        })
    }
}

fn at_target(s: Strip, r: RECT) -> bool {
    r.left == s.parked_x && r.top == s.rect.top
}

fn park(hwnd: HWND, s: Strip) -> bool {
    if snapshot(hwnd) != Some(s) {
        return false;
    }
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
        {
            return false;
        }
        let flags =
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING;
        if read_window_pid_tid(hwnd) != s.owner
            || !IsIconic(hwnd).as_bool()
            || (GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_MINIMIZE.0) == 0
        {
            return false;
        }
        // 在独立线程完成移动和回读，避免向目标队列投递可迟到的移动命令。
        if SetWindowPos(hwnd, None, s.parked_x, s.rect.top, 0, 0, flags).is_err() {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() || read_window_pid_tid(hwnd) != s.owner {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            return MonitorFromRect(&r, MONITOR_DEFAULTTONULL).0.is_null();
        }
        // 只纠正恰在提交时还原并仍处于本次目标点的窗口。
        if at_target(s, r) {
            let (x, y) = if IsZoomed(hwnd).as_bool() {
                (info.rcWork.left, info.rcWork.top)
            } else {
                (
                    s.normal
                        .left
                        .saturating_add(info.rcWork.left - info.rcMonitor.left),
                    s.normal
                        .top
                        .saturating_add(info.rcWork.top - info.rcMonitor.top),
                )
            };
            if GetWindowRect(hwnd, &mut r).is_ok()
                && at_target(s, r)
                && read_window_pid_tid(hwnd) == s.owner
                && !IsIconic(hwnd).as_bool()
            {
                let _ = SetWindowPos(hwnd, None, x, y, 0, 0, flags);
            }
        }
        false
    }
}

fn scan(retries: &mut HashMap<(isize, u32, u32), Instant>) {
    unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> BOOL {
        if unsafe { IsIconic(hwnd) }.as_bool() {
            unsafe { &mut *(param.0 as *mut Vec<HWND>) }.push(hwnd);
        }
        BOOL(1)
    }
    let mut windows = Vec::<HWND>::new();
    if unsafe {
        EnumWindows(
            Some(collect),
            LPARAM((&mut windows as *mut Vec<HWND>) as isize),
        )
    }
    .is_err()
    {
        return;
    }
    retries.retain(|_, last| last.elapsed() < Duration::from_secs(10));
    let mut pending = Vec::new();
    for hwnd in windows {
        if let Some(s) = snapshot(hwnd) {
            let key = (hwnd.0 as isize, s.owner.0, s.owner.1);
            if !retries.contains_key(&key) {
                pending.push((hwnd, s, key));
            }
        }
    }
    if pending.is_empty() {
        return;
    }
    thread::sleep(Duration::from_millis(24));
    let mut moved = 0;
    let count = pending.len();
    for (hwnd, strip, key) in pending {
        if park(hwnd, strip) {
            moved += 1;
        } else if snapshot(hwnd) == Some(strip) {
            retries.insert(key, Instant::now());
        }
    }
    log_input_event(
        "pure_minimize",
        &format!("candidates={count} offscreen={moved}"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_visible_minimized_application_style() {
        let base = (WS_VISIBLE | WS_MINIMIZE).0;
        assert!(allowed(base, 0));
        assert!(!allowed(WS_VISIBLE.0, 0));
        assert!(!allowed(WS_MINIMIZE.0, 0));
        assert!(!allowed(base | WS_CHILD.0, 0));
        assert!(!allowed(base | WS_MAXIMIZE.0, 0));
        assert!(!allowed(base, WS_EX_TOOLWINDOW.0));
        assert!(!allowed(base, WS_EX_NOACTIVATE.0));
    }

    #[test]
    fn parking_clears_negative_monitor_but_rejects_normal_size_and_overflow() {
        let r = RECT {
            left: -1920,
            top: 900,
            right: -1760,
            bottom: 928,
        };
        let x = parked_x(r, -1920, 160, 28).unwrap();
        assert!(x + 160 < -1920);
        assert_eq!(parked_x(r, 0, 160, 28), None);
        assert_eq!(parked_x(RECT { bottom: 1400, ..r }, -1920, 160, 28), None);
        assert_eq!(parked_x(r, i16::MIN as i32, 160, 28), None);
    }

    #[test]
    fn restore_correction_requires_exact_parked_origin() {
        let rect = RECT {
            left: 8,
            top: 910,
            right: 168,
            bottom: 938,
        };
        let s = Strip {
            owner: (7, 8),
            rect,
            normal: RECT::default(),
            parked_x: -168,
        };
        assert!(!at_target(s, rect));
        assert!(at_target(s, RECT { left: -168, ..rect }));
        assert!(!at_target(
            s,
            RECT {
                left: -168,
                top: 909,
                ..rect
            }
        ));
        assert_ne!(s, Strip { owner: (7, 9), ..s });
    }
}
