use crate::{RecoveryStore, associations, task_takeover, terminal_takeover};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};
use windows::{
    Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*},
    core::{PWSTR, w},
};

type Result<T> = std::result::Result<T, String>;
const TRIAL: usize = 1;
const DESKTOP: usize = 2;
const FULL: usize = 3;
const ONCE: usize = 4;

mod modes;
pub use modes::{DesktopMode, DesktopStatus, desktop_status, prepare_desktop_uninstall, set_desktop_mode};

fn root() -> Result<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
        .ok_or_else(|| "找不到 Luma 安装位置".to_string())
}

pub fn open_settings() -> Result<()> {
    let base = root()?;
    Command::new(base.join("luma-settings.exe"))
        .arg("--takeover")
        .current_dir(base)
        .creation_flags(0x08000000)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开接管设置：{e}"))
}

pub fn descriptions() -> [String; 4] {
    [
        terminal_takeover::description(),
        task_takeover::description(),
        "可随 Explorer 启动，或在下次登录使用独立桌面。Ctrl + Alt + Q 仅退出当前会话。".into(),
        "用 Luma Files 打开文件夹和磁盘，退出桌面后仍生效。".into(),
    ]
}

fn session_kind(trial: bool, pure: bool, once: bool) -> usize {
    match (trial, pure, once) {
        (true, _, _) => TRIAL,
        (_, false, _) => DESKTOP,
        (_, true, true) => ONCE,
        (_, true, false) => FULL,
    }
}

pub fn mark_session(hwnd: HWND, trial: bool, pure: bool) -> windows::core::Result<()> {
    let mode = session_kind(trial, pure, pure && std::env::var("LUMA_DESKTOP_ONCE").as_deref() == Ok("1"));
    unsafe { SetPropW(hwnd, w!("Luma.Session.Kind"), Some(HANDLE(mode as *mut _))) }
}

fn session(base: &Path) -> Option<(u32, usize)> {
    session_window(base).map(|(_, tid, mode)| (tid, mode))
}

fn session_window(base: &Path) -> Option<(HWND, u32, usize)> {
    // 广播窗口是隐藏工具窗，按窗口类枚举并核实本安装身份。
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        let mut name = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut name) };
        if n > 0 && name[..n as usize].iter().copied().eq("MyShellBroadcastWindow".encode_utf16()) {
            unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
        }
        true.into()
    }
    let mut windows = Vec::<HWND>::new();
    unsafe { EnumWindows(Some(collect), LPARAM((&mut windows as *mut Vec<HWND>) as isize)) }.ok()?;
    windows.into_iter().find_map(|hwnd| owned_session(base, hwnd).map(|(tid, mode)| (hwnd, tid, mode)))
}

fn owned_session(base: &Path, hwnd: HWND) -> Option<(u32, usize)> {
    unsafe {
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mode = GetPropW(hwnd, w!("Luma.Session.Kind")).0 as usize;
        if !matches!(mode, TRIAL | DESKTOP | FULL | ONCE) {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut text = vec![0u16; 32768];
        let mut n = text.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        ok.ok()?;
        let path = PathBuf::from(String::from_utf16(&text[..n as usize]).ok()?);
        let mut current = 0;
        (path == base.join("shell-host.exe") && tid != 0
            && GetWindowThreadProcessId(hwnd, Some(&mut current)) == tid && current == pid
            && GetPropW(hwnd, w!("Luma.Session.Kind")).0 as usize == mode).then_some((tid, mode))
    }
}

// 仅用于设置页状态显示，不能作为登录或接管的授权依据。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum AppHost {
    Unknown = 0,
    Starting = 1,
    Ready = 2,
    Unsupported = 3,
    Stopped = 4,
    Managed = 5,
    Unresponsive = 6,
}

pub fn app_host_query() -> u32 {
    static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Luma.Session.AppHost.v1")) })
}

fn read_app_host(base: &Path, hwnd: HWND, tid: u32, mode: usize) -> AppHost {
    let msg = app_host_query();
    let mut status = 0;
    if msg == 0 || unsafe {
        SendMessageTimeoutW(hwnd, msg, WPARAM(0), LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT, 120, Some(&mut status))
    }.0 == 0 || owned_session(base, hwnd) != Some((tid, mode)) {
        return AppHost::Unknown;
    }
    match status {
        1 => AppHost::Starting,
        2 => AppHost::Ready,
        3 => AppHost::Unsupported,
        4 => AppHost::Stopped,
        5 => AppHost::Managed,
        6 => AppHost::Unresponsive,
        _ => AppHost::Unknown,
    }
}

pub fn retry_restore(store: &RecoveryStore) -> std::io::Result<()> {
    for pass in 0..3 {
        match store.recover_before_start(crate::restore_scoped) {
            Err(e) if pass < 2 => {
                crate::log_input_event("takeover", &format!("restore retry {}: {e}", pass + 1));
                sleep(Duration::from_millis(200));
            }
            result => return result,
        }
    }
    unreachable!()
}

pub fn recover_owned(base: &Path) -> Result<()> {
    let store = RecoveryStore::new(RecoveryStore::default_path());
    if store
        .owned_by(&base.join("shell-host.exe"))
        .map_err(|e| e.to_string())?
    {
        let _guard = crate::acquire_single_instance_mutex().ok_or("仍有桌面会话在运行")?;
        retry_restore(&store).map_err(|e| format!("恢复 Windows 桌面失败：{e}"))?;
    }
    Ok(())
}

pub fn cleanup(base: &Path) -> Result<()> {
    let _lock = LOCK.lock().map_err(|_| "接管操作未结束")?;
    let _lease = modes::lease()?;
    modes::uninstall(base)?;
    recover_owned(base)?;
    task_takeover::set(base, false)?;
    terminal_takeover::set(base, false)?;
    crate::restore_installation(&base.join("luma-files.exe"))
}

fn stop(base: &Path, tid: u32) -> Result<()> {
    unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) }.map_err(|e| e.to_string())?;
    for _ in 0..120 {
        sleep(Duration::from_millis(100));
        if session(base).is_none() && crate::acquire_single_instance_mutex().is_some() {
            return recover_owned(base);
        }
    }
    Err("桌面仍在退出，请稍后重试".into())
}

pub fn login_enabled() -> Result<bool> {
    let base = root()?;
    Ok(associations::login::registered(&base)? && crate::desktop_policy::read(&base)?.is_none())
}

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn set_login(enabled: bool) -> Result<bool> {
    let _lock = LOCK.lock().map_err(|_| "接管操作未结束")?;
    let _lease = modes::lease()?;
    let base = root()?;
    if enabled && modes::independent(&base)? {
        return Err("请先在桌面模式中切换为混合桌面".into());
    }
    associations::login::set(&base, enabled)?;
    associations::login::registered(&base)
}

fn desktop(base: &Path, enable: bool) -> Result<()> {
    let _lease = modes::lease()?;
    if modes::independent(base)? {
        return Err("独立桌面已启用或待登录，请通过桌面模式切换".into());
    }
    modes::switch(base, if enable { DesktopMode::Hybrid } else { DesktopMode::Native }).map(|_| ())
}

fn desktop_session(base: &Path, enable: bool) -> Result<()> {
    if enable {
        for file in ["shell-host.exe", "shell-watchdog.exe", "tray-bridge.exe"] {
            if !base.join(file).is_file() {
                return Err(format!("缺少 {file}，请重新安装"));
            }
        }
    }
    if let Some((tid, mode)) = session(base) {
        if enable && mode == DESKTOP {
            return Ok(());
        }
        modes::stop_current(base, tid, mode)?;
    }
    if !enable {
        return recover_owned(base);
    }
    if crate::acquire_single_instance_mutex().is_none() {
        return Err("请先退出其他 Luma 桌面".into());
    }
    let mut host = Command::new(base.join("shell-host.exe"))
        .arg("--desktop-session")
        .arg(format!("--login-deadline={}", unsafe {windows::Win32::System::SystemInformation::GetTickCount64()}.saturating_add(17000)))
        .env_remove("LUMA_TRIAL_SESSION")
        .env_remove("LUMA_DESKTOP_ONCE")
        .current_dir(base)
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|e| e.to_string())?;
    for _ in 0..180 {
        sleep(Duration::from_millis(100));
        if host.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err("桌面未启动，请检查显示设备和恢复记录".into());
        }
        if session(base).is_some_and(|(_, m)| m == DESKTOP) {
            return Ok(());
        }
    }
    Err("桌面启动超时，请刷新状态，按 Ctrl + Alt + Q 可退出".into())
}

fn state(base: &Path, index: usize) -> Result<bool> {
    match index {
        0 => terminal_takeover::read(base),
        1 => task_takeover::read(base),
        2 => Ok(session(base).is_some_and(|(_, m)| matches!(m, DESKTOP | FULL | ONCE))),
        3 => associations::owns(&base.join("luma-files.exe")),
        _ => Err("未知接管项".into()),
    }
}

pub fn read() -> Result<[bool; 4]> {
    let base = root()?;
    Ok([
        state(&base, 0)?,
        state(&base, 1)?,
        state(&base, 2)?,
        state(&base, 3)?,
    ])
}

fn apply(base: &Path, index: usize, enabled: bool) -> Result<()> {
    match index {
        0 => terminal_takeover::set(base, enabled),
        1 => task_takeover::set(base, enabled),
        2 => desktop(base, enabled),
        3 if enabled => crate::apply_default_file_manager_takeover(&base.join("luma-files.exe")),
        3 => crate::restore_installation(&base.join("luma-files.exe")),
        _ => Err("未知接管项".into()),
    }
}

fn verified_change(
    index: usize,
    enabled: bool,
    write: impl FnOnce(usize, bool) -> Result<()>,
    readback: impl FnOnce() -> Result<[bool; 4]>,
) -> Result<[bool; 4]> {
    if index >= 4 {
        return Err("未知接管项".into());
    }
    write(index, enabled)?;
    let actual = readback()?;
    if actual[index] != enabled {
        return Err("当前系统状态与选择不一致，请刷新后重试".into());
    }
    Ok(actual)
}

pub fn set(index: usize, enabled: bool) -> Result<[bool; 4]> {
    let _lock = LOCK.lock().map_err(|_| "接管操作未结束")?;
    let base = root()?;
    let result = verified_change(index, enabled, |i, on| apply(&base, i, on), read);
    crate::log_input_event(
        "takeover",
        &format!(
            "option={index} enabled={enabled} verified={}",
            result.is_ok()
        ),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_switch_is_independent_in_all_sixteen_combinations() {
        for bits in 0u8..16 {
            for index in 0..4 {
                for on in [false, true] {
                    let original: [bool; 4] = std::array::from_fn(|i| bits & (1 << i) != 0);
                    let values = std::cell::Cell::new(original);
                    let actual = verified_change(
                        index,
                        on,
                        |key, enabled| {
                            let mut next = values.get();
                            next[key] = enabled;
                            values.set(next);
                            Ok(())
                        },
                        || Ok(values.get()),
                    )
                    .unwrap();
                    let mut expected = original;
                    expected[index] = on;
                    assert_eq!(actual, expected);
                }
            }
        }
    }
    #[test]
    fn failed_or_inconsistent_changes_are_reported() {
        assert!(verified_change(1, true, |_, _| Err("failed".into()), || panic!()).is_err());
        assert!(verified_change(0, true, |_, _| Ok(()), || Ok([false; 4])).is_err());
        assert!(verified_change(4, true, |_, _| panic!(), || panic!()).is_err());
    }
}
