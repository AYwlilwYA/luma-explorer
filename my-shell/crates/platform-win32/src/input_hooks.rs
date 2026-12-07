//! Global low-level keyboard (`WH_KEYBOARD_LL`) and mouse (`WH_MOUSE_LL`) hooks
//! for three-way `Win` key dispatch (single-tap Start Menu, >220ms hold Radial Taskbar,
//! and native `Win+*` chord passthrough) plus optional mouse side-button binding.

pub const RADIAL_EVENT_ARM_HOLD: usize = 1;
pub const RADIAL_EVENT_CANCEL_HOLD: usize = 2;
pub const RADIAL_EVENT_COMMIT: usize = 3;
pub const RADIAL_EVENT_WHEEL: usize = 4;
pub const RADIAL_EVENT_STEP: usize = 5;
pub const RADIAL_EVENT_CANCEL: usize = 6;

pub const ALTTAB_EVENT_TAB: usize = 1;
pub const ALTTAB_EVENT_BACKTICK: usize = 2;
pub const ALTTAB_EVENT_COMMIT: usize = 3;
pub const ALTTAB_EVENT_CANCEL: usize = 4;
pub const ALTTAB_EVENT_DELETE: usize = 5;
pub const ALTTAB_EVENT_CHAR: usize = 6;
pub const GLOBAL_EVENT_LBUTTON_DOWN: usize = 7;

/// Returns true only when `LUMA_TEST_RADIAL=1` is explicitly set for automated testing.
pub fn is_test_radial_enabled() -> bool {
    std::env::var("LUMA_TEST_RADIAL").ok().as_deref() == Some("1")
}

/// Configurable mouse side-button trigger for the cursor-anchored Start Menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideButtonBinding {
    Disabled,
    XButton1,
    XButton2,
}

impl SideButtonBinding {
    /// Parses `MY_SHELL_SIDE_BUTTON` env var (`x1`, `x2`, `none`/`off`). Defaults to `XButton2`
    /// (Browser Forward) so Browser Back (`XButton1`) remains untouched unless requested.
    pub fn from_env_str(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("none" | "off" | "disabled" | "0") => Self::Disabled,
            Some("x1" | "xbutton1" | "back" | "1") => Self::XButton1,
            Some("x2" | "xbutton2" | "forward" | "2") | None => Self::XButton2,
            _ => Self::XButton2,
        }
    }

    pub fn from_env() -> Self {
        let val = std::env::var("MY_SHELL_SIDE_BUTTON").ok();
        Self::from_env_str(val.as_deref())
    }

    pub const fn as_u16(self) -> u16 {
        match self {
            Self::Disabled => 0,
            Self::XButton1 => 1,
            Self::XButton2 => 2,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::XButton1 => "XButton1",
            Self::XButton2 => "XButton2",
        }
    }
}

#[cfg(windows)]
mod win_hooks {
    use super::{
        is_test_radial_enabled, SideButtonBinding, ALTTAB_EVENT_BACKTICK, ALTTAB_EVENT_CANCEL,
        ALTTAB_EVENT_CHAR, ALTTAB_EVENT_COMMIT, ALTTAB_EVENT_DELETE, ALTTAB_EVENT_TAB,
        GLOBAL_EVENT_LBUTTON_DOWN, RADIAL_EVENT_ARM_HOLD, RADIAL_EVENT_CANCEL,
        RADIAL_EVENT_CANCEL_HOLD, RADIAL_EVENT_COMMIT, RADIAL_EVENT_STEP, RADIAL_EVENT_WHEEL,
    };
    use shell_core::{WinKeyDecision, WinKeyStateMachine};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU32, Ordering};
    use std::sync::{mpsc, Mutex, OnceLock};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    use windows::Win32::System::Threading::{
        GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, PostMessageW, PostThreadMessageW,
        SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
        LLKHF_INJECTED, MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP,
        WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
        WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
    };

    const MY_SHELL_INJECTED_TAG: usize = 0x5348_454C; // "SHEL"
    const VK_DUMMY_SUPPRESS: u16 = 0xE8;
    const VK_ESCAPE_U16: u16 = 0x1B;
    const VK_BACK_U16: u16 = 0x08;
    const VK_LEFT_U16: u16 = 0x25;
    const VK_UP_U16: u16 = 0x26;
    const VK_RIGHT_U16: u16 = 0x27;
    const VK_DOWN_U16: u16 = 0x28;
    const VK_DELETE_U16: u16 = 0x2E;
    const VK_TAB_U16: u16 = 0x09;
    const VK_LBUTTON_I32: i32 = 0x01;
    const VK_OEM_3_U16: u16 = 0xC0; // Backtick (`)
    const VK_LMENU_U16: u16 = 0xA4;
    const VK_RMENU_U16: u16 = 0xA5;
    const VK_SHIFT_I32: i32 = 0x10;
    const VK_CONTROL_I32: i32 = 0x11;
    const LLKHF_ALTDOWN_MASK: u32 = 0x20;

    static HOOK_TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
    static HOOK_TOGGLE_MSG: AtomicU16 = AtomicU16::new(0);
    static HOOK_RADIAL_MSG: AtomicU16 = AtomicU16::new(0);
    static SIDE_BUTTON_XID: AtomicU16 = AtomicU16::new(2);
    static SWALLOW_NEXT_XUP: AtomicU16 = AtomicU16::new(0);
    static HOOK_ALTTAB_MSG: AtomicU16 = AtomicU16::new(0);
    static RADIAL_ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);
    static ALTTAB_ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);
    static WIN_KEY_ENGAGED: AtomicBool = AtomicBool::new(false);
    static ALLOW_INJECTED_TEST: AtomicBool = AtomicBool::new(false);

    static WIN_SM: OnceLock<Mutex<WinKeyStateMachine>> = OnceLock::new();

    fn win_sm() -> &'static Mutex<WinKeyStateMachine> {
        WIN_SM.get_or_init(|| Mutex::new(WinKeyStateMachine::new()))
    }

    /// Called on the UI thread when the 220ms `Win`-hold timer fires.
    /// Returns `true` if `Win` is still cleanly held and the Radial Taskbar should open.
    pub fn trigger_win_hold_timeout() -> bool {
        let should_open = win_sm()
            .lock()
            .map(|mut sm| sm.on_hold_timeout())
            .unwrap_or(false);
        if should_open {
            RADIAL_ACTIVE_FLAG.store(true, Ordering::Release);
        }
        should_open
    }

    /// Clears active Radial state inside the keyboard/mouse hook (e.g. on click-commit or Esc).
    pub fn cancel_radial_hook_state() {
        RADIAL_ACTIVE_FLAG.store(false, Ordering::Release);
        if let Ok(mut sm) = win_sm().lock() {
            sm.cancel_radial();
        }
    }

    pub fn set_alttab_hook_active(active: bool) {
        ALTTAB_ACTIVE_FLAG.store(active, Ordering::Release);
    }

    pub fn is_left_mouse_button_down() -> bool {
        unsafe { (GetAsyncKeyState(VK_LBUTTON_I32) as u16 & 0x8000) != 0 }
    }

    /// Returns true if any modifier key, screenshot key, Escape, or secondary mouse button
    /// is currently held down (used to avoid Dock drag-hover conflicts with screenshot chords).
    pub fn is_any_modifier_or_extra_key_down() -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON,
            VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
        };
        let keys = [
            VK_SHIFT.0 as i32,
            VK_CONTROL.0 as i32,
            VK_MENU.0 as i32,
            VK_LWIN.0 as i32,
            VK_RWIN.0 as i32,
            VK_RBUTTON.0 as i32,
            VK_MBUTTON.0 as i32,
            VK_ESCAPE.0 as i32,
            VK_SNAPSHOT.0 as i32,
        ];
        unsafe { keys.iter().any(|&vk| (GetAsyncKeyState(vk) as u16 & 0x8000) != 0) }
    }

    /// Runs `WH_KEYBOARD_LL` and `WH_MOUSE_LL` on a dedicated high-priority message-loop thread
    /// completely decoupled from `shell-host` D2D/DComp rendering, COM/WASAPI, and Registry I/O,
    /// eliminating system-wide cursor stutter.
    pub struct GlobalInputHooks {
        hook_tid: AtomicU32,
        kbd_ok: bool,
        mouse_ok: bool,
        side_binding: SideButtonBinding,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl GlobalInputHooks {
        pub fn install(
            target_hwnd: HWND,
            toggle_msg: u32,
            radial_msg: u32,
            alttab_msg: u32,
            side_binding: SideButtonBinding,
        ) -> Self {
            HOOK_TARGET_HWND.store(target_hwnd.0 as isize, Ordering::SeqCst);
            HOOK_TOGGLE_MSG.store(toggle_msg as u16, Ordering::SeqCst);
            HOOK_RADIAL_MSG.store(radial_msg as u16, Ordering::SeqCst);
            HOOK_ALTTAB_MSG.store(alttab_msg as u16, Ordering::SeqCst);
            SIDE_BUTTON_XID.store(side_binding.as_u16(), Ordering::SeqCst);
            SWALLOW_NEXT_XUP.store(0, Ordering::SeqCst);
            RADIAL_ACTIVE_FLAG.store(false, Ordering::SeqCst);
            ALTTAB_ACTIVE_FLAG.store(false, Ordering::SeqCst);
            ALLOW_INJECTED_TEST.store(is_test_radial_enabled(), Ordering::SeqCst);
            if let Ok(mut sm) = win_sm().lock() {
                sm.reset();
            }

            let (tx, rx) = mpsc::channel::<(u32, bool, bool)>();
            let thread = std::thread::Builder::new()
                .name("luma-input-hooks".to_string())
                .spawn(move || unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                    let tid = GetCurrentThreadId();
                    let kbd_hook: Option<HHOOK> =
                        SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_kbd_proc), None, 0).ok();
                    let mouse_hook: Option<HHOOK> =
                        SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0).ok();
                    let _ = tx.send((tid, kbd_hook.is_some(), mouse_hook.is_some()));

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if let Some(h) = kbd_hook {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    if let Some(h) = mouse_hook {
                        let _ = UnhookWindowsHookEx(h);
                    }
                })
                .ok();

            let (tid, kbd_ok, mouse_ok) = rx
                .recv_timeout(std::time::Duration::from_millis(800))
                .unwrap_or((0, false, false));

            Self {
                hook_tid: AtomicU32::new(tid),
                kbd_ok,
                mouse_ok,
                side_binding,
                thread,
            }
        }

        pub fn kbd_active(&self) -> bool {
            self.kbd_ok
        }

        pub fn mouse_active(&self) -> bool {
            self.mouse_ok
        }

        pub fn side_binding(&self) -> SideButtonBinding {
            self.side_binding
        }
    }

    impl Drop for GlobalInputHooks {
        fn drop(&mut self) {
            let tid = self.hook_tid.swap(0, Ordering::SeqCst);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
            RADIAL_ACTIVE_FLAG.store(false, Ordering::SeqCst);
            HOOK_TARGET_HWND.store(0, Ordering::SeqCst);
        }
    }

    fn inject_dummy_key_to_suppress_start() {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(VK_DUMMY_SUPPRESS),
                        wScan: 0,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: MY_SHELL_INJECTED_TAG,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(VK_DUMMY_SUPPRESS),
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: MY_SHELL_INJECTED_TAG,
                    },
                },
            },
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn post_toggle_menu(trigger_source: usize) {
        let raw_hwnd = HOOK_TARGET_HWND.load(Ordering::Acquire);
        let msg = HOOK_TOGGLE_MSG.load(Ordering::Acquire) as u32;
        if raw_hwnd != 0 && msg != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw_hwnd as *mut _)),
                    msg,
                    WPARAM(trigger_source),
                    LPARAM(0),
                );
            }
        }
    }

    fn post_alttab_event(kind: usize, arg: isize) {
        let raw_hwnd = HOOK_TARGET_HWND.load(Ordering::Acquire);
        let msg = HOOK_ALTTAB_MSG.load(Ordering::Acquire) as u32;
        if raw_hwnd != 0 && msg != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw_hwnd as *mut _)),
                    msg,
                    WPARAM(kind),
                    LPARAM(arg),
                );
            }
        }
    }

    fn post_radial_event(kind: usize, arg: isize) {
        let raw_hwnd = HOOK_TARGET_HWND.load(Ordering::Acquire);
        let msg = HOOK_RADIAL_MSG.load(Ordering::Acquire) as u32;
        if raw_hwnd != 0 && msg != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw_hwnd as *mut _)),
                    msg,
                    WPARAM(kind),
                    LPARAM(arg),
                );
            }
        }
    }

    unsafe extern "system" fn low_level_kbd_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && lparam.0 != 0 {
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let msg = wparam.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            if is_down || is_up {
                let is_own_injected = kb.dwExtraInfo == MY_SHELL_INJECTED_TAG;
                let is_injected = is_own_injected
                    || (!ALLOW_INJECTED_TEST.load(Ordering::Relaxed)
                        && (kb.flags.0 & LLKHF_INJECTED.0) != 0);
                let vk = kb.vkCode as u16;
                let alt_down = (kb.flags.0 & LLKHF_ALTDOWN_MASK) != 0;
                let is_win_key = vk == 0x5B || vk == 0x5C;

                // Zero-syscall, zero-mutex fast-path for 99.9% of regular typing:
                // bypasses GetAsyncKeyState and Mutex<WinKeyStateMachine> completely!
                if !is_win_key
                    && !alt_down
                    && vk != VK_LMENU_U16
                    && vk != VK_RMENU_U16
                    && !WIN_KEY_ENGAGED.load(Ordering::Relaxed)
                    && !ALTTAB_ACTIVE_FLAG.load(Ordering::Relaxed)
                    && !RADIAL_ACTIVE_FLAG.load(Ordering::Relaxed)
                {
                    return unsafe { CallNextHookEx(None, code, wparam, lparam) };
                }

                // Dual-mode Alt+Tab & Alt+` interception (query Ctrl/Shift ONLY on Alt+Tab / Alt+`)
                if !is_injected {
                    if is_down && alt_down && (vk == VK_TAB_U16 || vk == VK_OEM_3_U16) {
                        let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL_I32) as u16 & 0x8000) != 0 };
                        if !ctrl_down {
                            if vk == VK_TAB_U16 {
                                let shift_down = unsafe { (GetAsyncKeyState(VK_SHIFT_I32) as u16 & 0x8000) != 0 };
                                ALTTAB_ACTIVE_FLAG.store(true, Ordering::Release);
                                post_alttab_event(ALTTAB_EVENT_TAB, if shift_down { -1 } else { 1 });
                                return LRESULT(1);
                            } else {
                                post_alttab_event(ALTTAB_EVENT_BACKTICK, 0);
                                return LRESULT(1);
                            }
                        }
                    }
                    if is_down && ALTTAB_ACTIVE_FLAG.load(Ordering::Acquire) {
                        if vk == VK_ESCAPE_U16 {
                            ALTTAB_ACTIVE_FLAG.store(false, Ordering::Release);
                            post_alttab_event(ALTTAB_EVENT_CANCEL, 0);
                            return LRESULT(1);
                        }
                        if vk == VK_DELETE_U16 {
                            post_alttab_event(ALTTAB_EVENT_DELETE, 0);
                            return LRESULT(1);
                        }
                        if vk == VK_BACK_U16
                            || vk == VK_LEFT_U16
                            || vk == VK_RIGHT_U16
                            || vk == VK_UP_U16
                            || vk == VK_DOWN_U16
                            || (0x30..=0x39).contains(&vk)
                            || (0x41..=0x5A).contains(&vk)
                        {
                            post_alttab_event(ALTTAB_EVENT_CHAR, vk as isize);
                            return LRESULT(1);
                        }
                    }
                    if is_up
                        && (vk == VK_LMENU_U16 || vk == VK_RMENU_U16)
                        && ALTTAB_ACTIVE_FLAG.swap(false, Ordering::AcqRel)
                    {
                        post_alttab_event(ALTTAB_EVENT_COMMIT, 0);
                    }
                }

                // While Radial Taskbar is open, intercept Esc / Left / Right cleanly.
                if !is_injected && is_down && RADIAL_ACTIVE_FLAG.load(Ordering::Acquire) {
                    if vk == VK_ESCAPE_U16 {
                        cancel_radial_hook_state();
                        post_radial_event(RADIAL_EVENT_CANCEL, 0);
                        return LRESULT(1);
                    } else if vk == VK_LEFT_U16 {
                        post_radial_event(RADIAL_EVENT_STEP, -1);
                        return LRESULT(1);
                    } else if vk == VK_RIGHT_U16 {
                        post_radial_event(RADIAL_EVENT_STEP, 1);
                        return LRESULT(1);
                    }
                }

                if !is_win_key && !WIN_KEY_ENGAGED.load(Ordering::Relaxed) {
                    return unsafe { CallNextHookEx(None, code, wparam, lparam) };
                }
                if is_win_key {
                    WIN_KEY_ENGAGED.store(is_down, Ordering::Release);
                }
                let decision = win_sm()
                    .lock()
                    .map(|mut sm| sm.on_key_event(vk, is_down, is_injected))
                    .unwrap_or(WinKeyDecision::PassThrough);
                if !matches!(decision, WinKeyDecision::ArmHoldTimer) && (!is_win_key || is_up) {
                    WIN_KEY_ENGAGED.store(false, Ordering::Release);
                }

                match decision {
                    WinKeyDecision::ArmHoldTimer => {
                        post_radial_event(RADIAL_EVENT_ARM_HOLD, 0);
                    }
                    WinKeyDecision::CancelHoldTimer => {
                        let was_rad = RADIAL_ACTIVE_FLAG.swap(false, Ordering::AcqRel);
                        post_radial_event(RADIAL_EVENT_CANCEL_HOLD, 0);
                        if was_rad {
                            post_radial_event(RADIAL_EVENT_CANCEL, 0);
                        }
                    }
                    WinKeyDecision::SuppressStartAndTriggerMenu => {
                        RADIAL_ACTIVE_FLAG.store(false, Ordering::Release);
                        post_radial_event(RADIAL_EVENT_CANCEL_HOLD, 0);
                        inject_dummy_key_to_suppress_start();
                        post_toggle_menu(1);
                    }
                    WinKeyDecision::CommitRadialAndSuppressStart => {
                        RADIAL_ACTIVE_FLAG.store(false, Ordering::Release);
                        inject_dummy_key_to_suppress_start();
                        post_radial_event(RADIAL_EVENT_COMMIT, 0);
                    }
                    WinKeyDecision::PassThrough => {}
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    unsafe extern "system" fn low_level_mouse_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && lparam.0 != 0 {
            let msg = wparam.0 as u32;
            match msg {
                WM_MOUSEWHEEL => {
                    if RADIAL_ACTIVE_FLAG.load(Ordering::Acquire) {
                        let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
                        let delta = ((ms.mouseData >> 16) & 0xFFFF) as i16;
                        post_radial_event(RADIAL_EVENT_WHEEL, delta as isize);
                        return LRESULT(1);
                    }
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    if msg == WM_LBUTTONDOWN {
                        post_alttab_event(GLOBAL_EVENT_LBUTTON_DOWN, 0);
                    }
                    let canceled = win_sm()
                        .lock()
                        .map(|mut sm| sm.on_mouse_button_down())
                        .unwrap_or(false);
                    if canceled {
                        post_radial_event(RADIAL_EVENT_CANCEL_HOLD, 0);
                    }
                }
                WM_XBUTTONDOWN => {
                    let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
                    let xbtn = ((ms.mouseData >> 16) & 0xFFFF) as u16;
                    let bound = SIDE_BUTTON_XID.load(Ordering::Relaxed);
                    if bound != 0 && xbtn == bound {
                        SWALLOW_NEXT_XUP.store(xbtn, Ordering::Relaxed);
                        post_toggle_menu(2);
                        return LRESULT(1);
                    }
                    let canceled = win_sm()
                        .lock()
                        .map(|mut sm| sm.on_mouse_button_down())
                        .unwrap_or(false);
                    if canceled {
                        post_radial_event(RADIAL_EVENT_CANCEL_HOLD, 0);
                    }
                }
                WM_XBUTTONUP => {
                    let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
                    let xbtn = ((ms.mouseData >> 16) & 0xFFFF) as u16;
                    if xbtn != 0 && SWALLOW_NEXT_XUP.load(Ordering::Relaxed) == xbtn {
                        SWALLOW_NEXT_XUP.store(0, Ordering::Relaxed);
                        return LRESULT(1);
                    }
                }
                _ => {}
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

#[cfg(windows)]
pub use win_hooks::{cancel_radial_hook_state, is_any_modifier_or_extra_key_down, is_left_mouse_button_down, set_alttab_hook_active, trigger_win_hold_timeout, GlobalInputHooks};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_side_button_binding() {
        assert_eq!(SideButtonBinding::from_env_str(None), SideButtonBinding::XButton2);
        assert_eq!(SideButtonBinding::from_env_str(Some("x1")), SideButtonBinding::XButton1);
        assert_eq!(SideButtonBinding::from_env_str(Some("back")), SideButtonBinding::XButton1);
        assert_eq!(SideButtonBinding::from_env_str(Some("none")), SideButtonBinding::Disabled);
    }
}
