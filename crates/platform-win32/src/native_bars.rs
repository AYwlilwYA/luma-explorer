use super::*;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW},
};

#[derive(Default)]
struct Guard {
    primary: Option<(isize, u32)>,
    last: HashMap<(isize, u32), Instant>,
}

static GUARD: std::sync::LazyLock<Mutex<Guard>> = std::sync::LazyLock::new(Default::default);

pub(super) fn is_native(h: HWND) -> bool {
    let mut r = RECT::default();
    (unsafe { GetWindowRect(h, &mut r).is_ok() && r.right - r.left > 1 && r.bottom - r.top > 1 })
        && read_hwnd_process_exe_name(h).eq_ignore_ascii_case("explorer.exe")
}

pub fn explorer_ready() -> bool {
    find_all_taskbar_hwnds().0.is_some()
}

fn identity(h: HWND) -> (isize, u32) {
    (h.0 as isize, read_window_pid_tid(h).0)
}

impl Guard {
    fn replace(&mut self, next: Option<(isize, u32)>) -> bool {
        if next.is_none() || self.primary == next {
            return false;
        }
        self.primary = next;
        true
    }
    fn action(&mut self, id: (isize, u32), now: Instant) -> Option<bool> {
        let gap = self
            .last
            .get(&id)
            .map(|t| now.saturating_duration_since(*t));
        if gap.is_some_and(|t| t.is_zero()) {
            return None;
        }
        self.last.insert(id, now);
        Some(gap.is_some_and(|t| t < Duration::from_secs(3)))
    }
}

pub fn native_taskbar_replaced() -> bool {
    let primary = find_all_taskbar_hwnds().0.map(identity);
    GUARD.lock().is_ok_and(|mut g| g.replace(primary))
}

pub(super) fn forget(raw: isize) {
    if let Ok(mut g) = GUARD.lock() {
        if g.primary.is_some_and(|v| v.0 == raw) {
            g.primary = None;
        }
        g.last.retain(|k, _| k.0 != raw);
    }
}

pub(super) fn reset() {
    if let Ok(mut g) = GUARD.lock() {
        *g = Guard::default();
    }
}

const MARK: windows::core::PCWSTR = w!("Luma.NativeBar.Cloaked.v1");

fn cloak(h: HWND, on: bool) -> bool {
    let flag = u32::from(on);
    unsafe { DwmSetWindowAttribute(h, DWMWA_CLOAK, std::ptr::from_ref(&flag).cast(), 4).is_ok() }
}

pub(super) fn ours(h: HWND) -> bool {
    unsafe { !GetPropW(h, MARK).is_invalid() && is_window_dwm_cloaked(h) }
}

pub(super) fn release_cloaks() -> bool {
    let mut success = true;
    let (primary, others) = find_all_taskbar_hwnds();
    for h in primary.into_iter().chain(others) {
        unsafe {
            if !GetPropW(h, MARK).is_invalid() {
                if !cloak(h, false) || is_window_dwm_cloaked(h) || RemovePropW(h, MARK).is_err() {
                    success = false;
                }
            }
        }
    }
    success
}

pub(super) fn suppress(h: HWND, _class: TaskbarClass) {
    if !is_taskbar_suppression_active() || !unsafe { IsWindowVisible(h).as_bool() } || !is_native(h)
    {
        return;
    }
    let id = identity(h);
    let Ok(mut g) = GUARD.lock() else {
        return;
    };
    if !is_taskbar_suppression_active()
        || !unsafe { IsWindowVisible(h).as_bool() }
        || identity(h) != id
    {
        return;
    }
    if is_window_dwm_cloaked(h) {
        return;
    }
    let Some(repeated) = g.action(id, Instant::now()) else {
        return;
    };
    unsafe {
        // 短期反复弹出的原生栏优先使用可恢复的合成隐藏。
        if repeated && SetPropW(h, MARK, Some(HANDLE(1usize as *mut _))).is_ok() {
            if cloak(h, true) {
                if crate::is_input_log_enabled() {
                    crate::log_input_event("taskbar", "repeat cloaked");
                }
                return;
            }
            let _ = RemovePropW(h, MARK);
        }
        let _ = ShowWindowAsync(h, SW_HIDE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_window_show_is_not_an_explorer_restart() {
        let mut g = Guard::default();
        assert!(g.replace(Some((100, 5))));
        assert!(!g.replace(None));
        for _ in 0..94 {
            assert!(!g.replace(Some((100, 5))));
        }
        assert!(g.replace(Some((100, 6))));
        assert!(g.replace(Some((105, 6))));
    }
    #[test]
    fn suppression_is_local_to_one_native_window() {
        let mut g = Guard::default();
        let now = Instant::now();
        assert_eq!(g.action((100, 5), now), Some(false));
        assert_eq!(g.action((100, 5), now), None);
        assert_eq!(g.action((200, 5), now), Some(false));
        assert_eq!(
            g.action((100, 5), now + Duration::from_millis(200)),
            Some(true)
        );
        assert_eq!(
            g.action((100, 6), now + Duration::from_millis(201)),
            Some(false)
        );
        assert_eq!(
            g.action((100, 5), now + Duration::from_secs(5)),
            Some(false)
        );
    }
}
