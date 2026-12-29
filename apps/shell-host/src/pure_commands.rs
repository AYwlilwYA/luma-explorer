use std::cell::Cell;
use windows::Win32::{
    Foundation::HWND,
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, MOD_WIN, RegisterHotKey, UnregisterHotKey},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Files,
    Desktop,
    Control,
    Notifications,
    Search,
    Run,
}

const KEYS: &[(u8, Action)] = &[
    (b'E', Action::Files),
    (b'D', Action::Desktop),
    (b'A', Action::Control),
    (b'N', Action::Notifications),
    (b'S', Action::Search),
    (b'R', Action::Run),
];
pub const CONTROL_MESSAGE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x331;
const BASE: i32 = 0x6050;
thread_local! {
    static REGISTERED: Cell<(isize, u32)> = const { Cell::new((0, 0)) };
}

pub struct Guard(HWND);

pub fn register(hwnd: HWND) -> Guard {
    let mut mask = 0;
    for (index, &(key, _)) in KEYS.iter().enumerate() {
        match unsafe {
            RegisterHotKey(
                Some(hwnd),
                BASE + index as i32,
                MOD_WIN | MOD_NOREPEAT,
                key as u32,
            )
        } {
            Ok(()) => mask |= 1 << index,
            Err(error) if key == b'A' && error.code().0 as u32 == 0x80070581 => {
                platform_win32::input_hooks::control_fallback(CONTROL_MESSAGE);
                tracing::info!("win_a fallback on input thread");
            }
            Err(error) => tracing::warn!(key, %error, "pure_hotkey busy"),
        }
    }
    REGISTERED.set((hwnd.0 as isize, mask));
    tracing::info!(mask, "pure_hotkeys registered");
    Guard(hwnd)
}

impl Drop for Guard {
    fn drop(&mut self) {
        platform_win32::input_hooks::control_fallback(0);
        let (_, mask) = REGISTERED.replace((0, 0));
        for index in 0..KEYS.len() {
            if mask & (1 << index) != 0 {
                let _ = unsafe { UnregisterHotKey(Some(self.0), BASE + index as i32) };
            }
        }
    }
}

pub fn active() -> bool {
    REGISTERED.get().0 != 0
}

fn decode(id: usize, data: isize, mask: u32) -> Option<Action> {
    let index = id.checked_sub(BASE as usize)?;
    let &(vk, action) = KEYS.get(index)?;
    (mask & (1 << index) != 0
        && (data as usize & !(MOD_NOREPEAT.0 as usize))
            == ((vk as usize) << 16 | MOD_WIN.0 as usize))
        .then_some(action)
}

pub fn action(hwnd: HWND, id: usize, data: isize) -> Option<Action> {
    let (owner, mask) = REGISTERED.get();
    if owner == 0 || owner != hwnd.0 as isize {
        return None;
    }
    decode(id, data, mask)
}

pub fn run_dialog() {
    let _ = std::thread::Builder::new()
        .name("shell-run-dialog".into())
        .spawn(|| unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
            use windows::core::{PCSTR, PCWSTR, w};
            type RunFileDialog =
                unsafe extern "system" fn(HWND, isize, PCWSTR, PCWSTR, PCWSTR, u32);
            // 直接调用系统运行对话框，避免把请求转给缺席的资源管理器。
            if let Some(entry) = GetModuleHandleW(w!("shell32.dll"))
                .ok()
                .and_then(|lib| GetProcAddress(lib, PCSTR(61usize as *const u8)))
            {
                let run: RunFileDialog = std::mem::transmute(entry);
                run(
                    HWND::default(),
                    0,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                );
            } else {
                tracing::warn!("shell_run unavailable");
            }
            CoUninitialize();
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_only_accept_bound_exact_chords() {
        for (i, &(vk, expected)) in KEYS.iter().enumerate() {
            let id = BASE as usize + i;
            let data = (vk as isize) << 16 | MOD_WIN.0 as isize;
            assert_eq!(decode(id, data, 1 << i), Some(expected));
            assert_eq!(decode(id, data, 0), None);
            assert_eq!(decode(id, data | 4, 1 << i), None);
            assert_eq!(decode(id, data ^ (1 << 16), 1 << i), None);
        }
        assert_eq!(decode(0, 0, u32::MAX), None);
        assert_eq!(decode(usize::MAX, 0, u32::MAX), None);
    }
}
