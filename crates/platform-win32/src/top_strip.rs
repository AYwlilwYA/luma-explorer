//! 纯壳没有 Explorer AppBar。由独立看门狗管理本次会话的顶部预留。
use crate::win32_impl::enumerate_all_monitors;
use std::collections::HashMap;
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, RECT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::*,
};
use windows::core::w;

pub const UPDATE: u32 = WM_APP + 0x457;
const THREAD: windows::core::PCWSTR = w!("Luma.TopStrip.Thread");
const MODE: windows::core::PCWSTR = w!("Luma.TopStrip.Mode");

pub fn listen(hwnd: HWND) {
    unsafe {
        if let Err(e) = SetPropW(
            hwnd,
            THREAD,
            Some(HANDLE(GetCurrentThreadId() as usize as *mut _)),
        ) {
            tracing::warn!("TopStrip listen failed {e}");
        }
    }
}

pub fn publish(hwnd: HWND, top: bool) {
    unsafe {
        let tid = GetPropW(hwnd, THREAD).0 as usize as u32;
        if tid != 0 {
            let mode = if top { 2usize } else { 1usize };
            if let Err(e) = SetPropW(hwnd, MODE, Some(HANDLE(mode as *mut _)))
                .and_then(|_| PostThreadMessageW(tid, UPDATE, WPARAM(0), LPARAM(0)))
            {
                tracing::warn!("TopStrip publish failed {e}");
            }
        }
    }
}

pub fn height(dpi: u32) -> i32 {
    (30.0 * (dpi.max(96) as f32 / 96.0)).round() as i32
}

#[derive(Default)]
pub struct Lease(HashMap<String, (i32, i32)>);

fn resolve(current: i32, last: Option<(i32, i32)>, desired: i32) -> (i32, i32) {
    let original = last
        .filter(|&(_, applied)| applied == current)
        .map_or(current, |v| v.0);
    (original, desired.max(original))
}

impl Lease {
    pub fn sync(&mut self, hwnd: HWND, pid: u32) {
        let mut owner = 0;
        unsafe {
            if GetWindowThreadProcessId(hwnd, Some(&mut owner)) == 0 || owner != pid {
                return;
            }
            match GetPropW(hwnd, MODE).0 as usize {
                1 => self.apply(false),
                2 => self.apply(true),
                _ => {}
            }
        }
    }

    fn apply(&mut self, top: bool) {
        if !top && self.0.is_empty() {
            return;
        }
        let mut changed = false;
        for m in enumerate_all_monitors() {
            let work = m.work_area;
            let current = work.top - m.bounds.top;
            let (original, next) = resolve(
                current,
                self.0.get(&m.device_name).copied(),
                if top { height(m.dpi) } else { 0 },
            );
            if next != current {
                let mut r = RECT {
                    top: m.bounds.top + next,
                    left: work.left,
                    right: work.right,
                    bottom: work.bottom,
                };
                if r.top >= r.bottom {
                    continue;
                }
                // 不保存到用户配置，通知异步分发，避免其他窗口拖住看门狗。
                if let Err(e) = unsafe {
                    SystemParametersInfoW(
                        SPI_SETWORKAREA,
                        0,
                        Some((&mut r as *mut RECT).cast()),
                        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                    )
                } {
                    tracing::warn!("TopStrip apply failed {e}");
                    continue;
                }
                tracing::info!("TopStrip {:?} inset {current} -> {next}", m.id);
                changed = true;
            }
            if next == original {
                self.0.remove(&m.device_name);
            } else {
                self.0.insert(m.device_name, (original, next));
            }
        }
        if changed {
            unsafe {
                let _ = SendNotifyMessageW(
                    HWND_BROADCAST,
                    WM_SETTINGCHANGE,
                    WPARAM(SPI_SETWORKAREA.0 as usize),
                    LPARAM(0),
                );
            }
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.apply(false);
    }
}

#[test]
fn top_strip_restores_only_its_own_inset() {
    let first = resolve(8, None, height(96));
    assert_eq!(first, (8, 30));
    let scaled = resolve(30, Some(first), height(144));
    assert_eq!(scaled, (8, 45));
    assert_eq!(resolve(45, Some(scaled), 0), (8, 8));
    assert_eq!(resolve(50, Some(scaled), 0), (50, 50));
    assert_eq!(resolve(50, None, height(144)), (50, 50));
}
