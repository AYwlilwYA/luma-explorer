use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{thread::sleep, time::Duration};
use windows::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation, WAIT_TIMEOUT},
    System::Threading::{SetEvent, WaitForSingleObject},
    UI::WindowsAndMessaging::GetShellWindow,
};

pub struct Login {
    ready: OwnedHandle,
    stop: OwnedHandle,
    signaled: bool,
}

fn as_handle(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn check_login() -> bool {
    platform_win32::takeover::login_enabled() == Ok(true)
}

pub fn wait_for_explorer() -> bool {
    if !check_login() {
        return false;
    }
    for _ in 0..240 {
        if !unsafe { GetShellWindow() }.0.is_null() && platform_win32::win32_impl::explorer_ready()
        {
            return check_login();
        }
        sleep(Duration::from_millis(250));
    }
    false
}

fn parse_handles(args: &[String]) -> Option<(usize, usize)> {
    if args.len() != 7
        || args[1] != "--desktop-session"
        || !matches!(args[2].as_str(), "--pure-shell" | "--launcher-desktop")
        || args[3] != "--pure-ready-event"
        || args[5] != "--pure-stop-event"
    {
        return None;
    }
    let ready = args[4].parse::<usize>().ok()?;
    let stop = args[6].parse::<usize>().ok()?;
    (ready != stop && ready > 0 && stop > 0 && ready != usize::MAX && stop != usize::MAX)
        .then_some((ready, stop))
}

impl Login {
    pub fn from_args(args: &[String]) -> Result<Option<Self>, ()> {
        if !args.iter().any(|v| matches!(v.as_str(), "--pure-shell" | "--launcher-desktop")) {
            return Ok(None);
        }
        let (ready, stop) = parse_handles(args).ok_or(())?;
        let valid = if args[2] == "--launcher-desktop" {
            platform_win32::shell_launcher::active()
        } else {
            unsafe { GetShellWindow() }.0.is_null()
        };
        if !valid || platform_win32::win32_impl::explorer_ready()
        {
            return Err(());
        }
        // 仅接收登录监护程序留下的可继承句柄。
        for raw in [ready, stop] {
            let h = HANDLE(raw as *mut _);
            let mut flags = 0;
            unsafe {
                windows::Win32::Foundation::GetHandleInformation(h, &mut flags).map_err(|_| ())?;
                if flags & HANDLE_FLAG_INHERIT.0 == 0 || WaitForSingleObject(h, 0) != WAIT_TIMEOUT {
                    return Err(());
                }
                SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)).map_err(|_| ())?;
            }
        }
        Ok(Some(unsafe {
            Self {
                ready: OwnedHandle::from_raw_handle(ready as *mut _),
                stop: OwnedHandle::from_raw_handle(stop as *mut _),
                signaled: false,
            }
        }))
    }
    pub fn stopping(&self) -> bool {
        unsafe { WaitForSingleObject(as_handle(&self.stop), 0) != WAIT_TIMEOUT }
    }
    pub fn mark_ready(&mut self) -> bool {
        if !self.signaled {
            self.signaled = unsafe { SetEvent(as_handle(&self.ready)).is_ok() };
        }
        self.signaled
    }
}


// 独立登录前保留同一安装上次注销未清理的 Explorer 快照。
pub fn prepare_recovery(store: &platform_win32::RecoveryStore) -> std::io::Result<()> {
    use std::{env, fs, io};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::{PCWSTR, w};

    let Some(snapshot) = store.load_scoped()? else { return Ok(()) };
    if !store.owned_by(&env::current_exe()?)? {
        return Err(io::Error::other("原恢复快照属于其他安装"));
    }
    if !snapshot.taskbar && !snapshot.desktop {
        return Ok(());
    }
    if !snapshot.original.explorer_was_running || snapshot.original.schema_version != 1
        || !unsafe { GetShellWindow() }.0.is_null()
        || unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.is_ok()
    {
        return Err(io::Error::other("请先在 Windows 桌面完成恢复"));
    }
    let archive = store.path().with_file_name("recovery_previous_login.json");
    fs::rename(store.path(), archive)?;
    platform_win32::log_input_event("desktop_login", "previous_explorer_snapshot_archived");
    Ok(())
}

#[test]
fn pure_login_requires_two_distinct_inherited_events() {
    let mut a: Vec<String> =
        "host --desktop-session --pure-shell --pure-ready-event 84 --pure-stop-event 88"
            .split_whitespace()
            .map(str::to_owned)
            .collect();
    assert_eq!(parse_handles(&a), Some((84, 88)));
    a[2] = "--launcher-desktop".into();
    assert_eq!(parse_handles(&a), Some((84, 88)));
    a[6] = "84".into();
    assert_eq!(parse_handles(&a), None);
    a[6] = "0".into();
    assert_eq!(parse_handles(&a), None);
    a.push("--trial".into());
    assert_eq!(parse_handles(&a), None);
}
