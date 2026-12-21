//! 纯壳会话补注册系统未占用的截图和计算器快捷键。
use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HWND},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
                RegGetValueW,
            },
            SystemInformation::GetSystemDirectoryW,
        },
        UI::{
            Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
                UnregisterHotKey, VK_LAUNCH_APP2, VK_SNAPSHOT,
            },
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{PCWSTR, w},
};

const BASE: i32 = 0x6070;
const SHIFT_WIN: u32 = MOD_SHIFT.0 | MOD_WIN.0;
const NT: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Image,
    Print,
    Video,
    Calculator,
}

impl Key {
    const ALL: [Self; 4] = [Self::Image, Self::Print, Self::Video, Self::Calculator];
    fn chord(self) -> (u32, u32) {
        match self {
            Self::Image => (SHIFT_WIN, b'S' as u32),
            Self::Print => (0, VK_SNAPSHOT.0 as u32),
            Self::Video => (SHIFT_WIN, b'R' as u32),
            Self::Calculator => (0, VK_LAUNCH_APP2.0 as u32),
        }
    }
    fn id(self) -> i32 {
        BASE + self as i32
    }
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

#[derive(Clone, Copy)]
struct Session {
    hwnd: HWND,
    build: u32,
    held: u8,
    print: bool,
}

thread_local! {
    static ACTIVE: Cell<Option<Session>> = const { Cell::new(None) };
}

fn dword(root: HKEY, path: PCWSTR, name: PCWSTR) -> Result<Option<u32>, ()> {
    let mut value = 0u32;
    let mut bytes = 4;
    let rc = unsafe {
        RegGetValueW(
            root,
            path,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast()),
            Some(&mut bytes),
        )
    };
    match rc {
        ERROR_SUCCESS if bytes == 4 => Ok(Some(value)),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        _ => Err(()),
    }
}

fn system_value(name: PCWSTR) -> String {
    let mut buf = [0u16; 64];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            NT,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .is_err()
    {
        return String::new();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn print_policy(option: Result<Option<u32>, ()>, client: bool, build: u32, revision: u32) -> bool {
    match option {
        Ok(Some(value)) => value == 1,
        Ok(None) => client && (build, revision) >= (22621, 1928),
        Err(()) => false,
    }
}

fn use_print(build: u32) -> bool {
    let setting = dword(
        HKEY_CURRENT_USER,
        w!(r"Control Panel\Keyboard"),
        w!("PrintScreenKeyForSnippingEnabled"),
    );
    if setting != Ok(None) {
        return print_policy(setting, false, build, 0);
    }
    let client = system_value(w!("InstallationType")).eq_ignore_ascii_case("Client");
    let revision = dword(HKEY_LOCAL_MACHINE, NT, w!("UBR"))
        .ok()
        .flatten()
        .unwrap_or(0);
    print_policy(setting, client, build, revision)
}

impl Session {
    fn set(&mut self, key: Key, enable: bool) {
        if (self.held & key.bit() != 0) == enable {
            return;
        }
        let (mods, vk) = key.chord();
        let result = if enable {
            unsafe {
                RegisterHotKey(
                    Some(self.hwnd),
                    key.id(),
                    HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0),
                    vk,
                )
            }
        } else {
            unsafe { UnregisterHotKey(Some(self.hwnd), key.id()) }
        };
        match result {
            Ok(()) => {
                if enable {
                    self.held |= key.bit();
                } else {
                    self.held &= !key.bit();
                }
                tracing::debug!(target: "luma::shortcuts", ?key, enable, "纯壳热键注册状态");
            }
            Err(e) => {
                tracing::debug!(target: "luma::shortcuts", ?key, enable, code = e.code().0, "保留系统或现有注册")
            }
        }
    }

    fn resolve(self, hwnd: HWND, id: usize, data: isize) -> Option<Key> {
        if hwnd != self.hwnd {
            return None;
        }
        let key = Key::ALL.into_iter().find(|key| key.id() as usize == id)?;
        if self.held & key.bit() == 0 || (key == Key::Print && !self.print) {
            return None;
        }
        let mods = (data as u32 & 0xffff) & !MOD_NOREPEAT.0;
        let vk = (data as u32) >> 16;
        (key.chord() == (mods, vk)).then_some(key)
    }
}

#[must_use]
pub(crate) struct Guard(Option<HWND>);

pub(crate) fn register(hwnd: HWND) -> Guard {
    if hwnd.0.is_null() || ACTIVE.get().is_some() {
        return Guard(None);
    }
    let build = system_value(w!("CurrentBuildNumber")).parse().unwrap_or(0);
    let mut session = Session {
        hwnd,
        build,
        held: 0,
        print: use_print(build),
    };
    session.set(Key::Image, true);
    session.set(Key::Print, session.print);
    session.set(Key::Video, build >= 22621);
    session.set(Key::Calculator, true);
    tracing::debug!(target: "luma::shortcuts", build, mask = session.held, "纯壳热键就绪");
    ACTIVE.set(Some(session));
    Guard(Some(hwnd))
}

pub(crate) fn refresh(hwnd: HWND) {
    let Some(mut session) = ACTIVE.get().filter(|s| s.hwnd == hwnd) else {
        return;
    };
    let print = use_print(session.build);
    if print != session.print {
        session.print = print;
        session.set(Key::Print, print);
        ACTIVE.set(Some(session));
    }
}

pub(crate) fn unregister(hwnd: HWND) {
    if let Some(mut session) = ACTIVE.get().filter(|s| s.hwnd == hwnd) {
        ACTIVE.set(None);
        for key in Key::ALL {
            session.set(key, false);
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(hwnd) = self.0 {
            unregister(hwnd);
        }
    }
}

fn system_dir() -> Option<std::path::PathBuf> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    String::from_utf16(&buf[..n]).ok().map(std::path::PathBuf::from)
}

fn classic() -> bool {
    let Some(dir) = system_dir() else {
        return false;
    };
    let path = dir.join("SnippingTool.exe");
    std::process::Command::new(path)
        .current_dir(dir)
        .arg("/clip")
        .spawn()
        .is_ok()
}

fn local_snip() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    std::process::Command::new(dir.join("luma-snip.exe"))
        .current_dir(dir)
        .spawn()
        .is_ok()
}

fn protocol(key: Key) -> bool {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: if key == Key::Video {
            w!("ms-screenclip://capture/video?user-agent=LumaShell")
        } else {
            w!("ms-screenclip:///?source=HotKey")
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let sent = unsafe { ShellExecuteExW(&mut info) }.is_ok();
    if init.is_ok() {
        unsafe { CoUninitialize() };
    }
    sent
}

fn launch(key: Key, build: u32, classic: impl Fn() -> bool, protocol: impl Fn() -> bool) -> bool {
    if key == Key::Video {
        return protocol();
    }
    if build < 22000 {
        classic() || protocol()
    } else {
        protocol() || classic()
    }
}

pub(crate) fn exclude_radial(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
    if system_value(w!("CurrentBuildNumber")).parse::<u32>().unwrap_or(0) >= 19041 {
        if let Err(error) = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
            tracing::debug!(%error, "轮盘使用截图前隐藏");
        }
    }
}

pub(crate) fn dispatch(hwnd: HWND, id: usize, data: isize, before: impl FnOnce()) -> bool {
    if !(BASE as usize..BASE as usize + Key::ALL.len()).contains(&id) {
        return false;
    }
    if id == Key::Print.id() as usize {
        refresh(hwnd);
    }
    let Some(session) = ACTIVE.get() else {
        return false;
    };
    let Some(key) = session.resolve(hwnd, id, data) else {
        return false;
    };
    if key == Key::Calculator {
        if let Some(dir) = system_dir() {
            let path = dir.join("calc.exe");
            crate::launch_placement::open(&path.to_string_lossy());
            platform_win32::log_input_event("shortcut", "calculator requested");
        } else {
            platform_win32::log_input_event("shortcut", "calculator system_dir unavailable");
        }
        return true;
    }
    before();
    start(key, session.build)
}

pub(crate) fn capture_region() -> bool {
    ACTIVE
        .get()
        .is_some_and(|session| start(Key::Image, session.build))
}

fn start(key: Key, build: u32) -> bool {
    static STARTING: AtomicBool = AtomicBool::new(false);
    if STARTING.swap(true, Ordering::AcqRel) {
        return true;
    }
    if std::thread::Builder::new()
        .name("shell-snip".into())
        .spawn(move || {
            let sent = (key != Key::Video && local_snip())
                || launch(key, build, classic, || protocol(key));
            STARTING.store(false, Ordering::Release);
            tracing::debug!(target: "luma::shortcuts", ?key, sent, "系统截图工具启动请求");
        })
        .is_err()
    {
        STARTING.store(false, Ordering::Release);
        tracing::debug!(target: "luma::shortcuts", "无法创建截图工具启动线程");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_preference_overrides_build_and_unknown_stays_native() {
        assert!(print_policy(Ok(Some(1)), true, 17763, 0));
        assert!(!print_policy(Ok(Some(0)), true, 26100, 0));
        assert!(!print_policy(Ok(None), true, 22621, 1927));
        assert!(print_policy(Ok(None), true, 22621, 1928));
        assert!(!print_policy(Ok(None), false, 26100, 0));
        assert!(!print_policy(Err(()), true, 26100, 0));
    }

    #[test]
    fn dispatch_requires_our_window_and_successful_registration() {
        let hwnd = HWND(23usize as _);
        let image = Key::Image;
        let data = ((b'S' as u32) << 16 | SHIFT_WIN) as isize;
        let mut s = Session {
            hwnd,
            build: 17763,
            held: 0,
            print: true,
        };
        assert_eq!(s.resolve(hwnd, image.id() as usize, data), None);
        s.held = image.bit() | Key::Print.bit();
        assert_eq!(s.resolve(hwnd, image.id() as usize, data), Some(image));
        assert_eq!(s.resolve(HWND::default(), image.id() as usize, data), None);
        assert_eq!(
            s.resolve(hwnd, image.id() as usize, data & !(MOD_SHIFT.0 as isize)),
            None
        );
        let print = (VK_SNAPSHOT.0 as isize) << 16;
        assert_eq!(
            s.resolve(hwnd, Key::Print.id() as usize, print),
            Some(Key::Print)
        );
        assert_eq!(
            s.resolve(hwnd, Key::Print.id() as usize, print | MOD_WIN.0 as isize),
            None
        );
        assert_eq!(s.resolve(hwnd, Key::Video.id() as usize, data), None);
    }

    #[test]
    fn calculator_requires_the_registered_unmodified_launch_app2_key() {
        let hwnd = HWND(23usize as _);
        let key = Key::Calculator;
        let id = key.id() as usize;
        let data = (VK_LAUNCH_APP2.0 as isize) << 16;
        assert!(!dispatch(hwnd, id, data, || panic!()));
        let mut s = Session { hwnd, build: 17763, held: 0, print: false };
        assert_eq!(s.resolve(hwnd, id, data), None);
        s.held = key.bit();
        assert_eq!(s.resolve(hwnd, id, data), Some(key));
        assert_eq!(s.resolve(hwnd, id, data | MOD_NOREPEAT.0 as isize), Some(key));
        assert_eq!(s.resolve(hwnd, id, data | MOD_WIN.0 as isize), None);
        assert_eq!(s.resolve(hwnd, id, (VK_SNAPSHOT.0 as isize) << 16), None);
        assert_eq!(s.resolve(HWND::default(), id, data), None);
        assert_eq!(s.resolve(hwnd, Key::Print.id() as usize, data), None);
    }

    #[test]
    fn launch_is_interactive_and_falls_back_only_on_failure() {
        assert!(launch(Key::Image, 17763, || true, || panic!()));
        assert!(launch(Key::Image, 26100, || panic!(), || true));
        assert!(launch(Key::Print, 17763, || false, || true));
        assert!(!launch(Key::Video, 26100, || panic!(), || false));
    }

    #[test]
    fn win_shift_s_and_r_cancel_start_and_pass_through() {
        use shell_core::{WinKeyDecision::*, WinKeyStateMachine};
        for vk in [b'S', b'R'] {
            let mut sm = WinKeyStateMachine::new();
            assert_eq!(sm.on_key_event(0x5b, true, false), ArmHoldTimer);
            assert_eq!(sm.on_key_event(0xa0, true, false), CancelHoldTimer);
            assert_eq!(sm.on_key_event(vk as u16, true, false), PassThrough);
            assert_eq!(sm.on_key_event(0x5b, false, false), CancelHoldTimer);
        }
    }
}
