use crate::session::{self, Outcome, Request};
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::os::windows::{
    ffi::OsStringExt, fs::OpenOptionsExt, io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, ERROR_SHARING_VIOLATION, GetHandleInformation, GetLastError, HANDLE, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT,
        HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation},
    Security::SECURITY_ATTRIBUTES,
    System::{
        SystemInformation::GetSystemWindowsDirectoryW,
        Threading::{CREATE_NO_WINDOW, CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, GetProcessId,
            INFINITE, OpenEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            SetEvent, WaitForMultipleObjects, WaitForSingleObject},
    },
    UI::WindowsAndMessaging::{FindWindowW, GetShellWindow, GetWindowThreadProcessId},
};
use windows::core::{PCWSTR, w};

#[path = "desktop_session.rs"]
mod desktop;

const CONTROL: PCWSTR = w!(r"Local\LumaShellSessionRecovery.v1");
const BACKUP: &str = "--shell-backstop";
const FULL_BACKUP: &str = "--desktop-full-guard";
const ONCE_BACKUP: &str = "--desktop-once-guard";
const BUSY: i32 = 20;
const NO_SHELL: i32 = 21;
const INVALID: i32 = 22;
const LAUNCHER_RESCUE: i32 = 23;

fn desktop_available(launcher: bool) -> bool {
    if launcher {
        platform_win32::shell_launcher::active() && !platform_win32::explorer_ready()
    } else {
        unsafe { GetShellWindow() }.0.is_null() && native_tray().is_none()
    }
}

fn h(handle: &impl AsRawHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn own(handle: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn event() -> Option<OwnedHandle> {
    let attrs = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: true.into(),
        ..Default::default()
    };
    unsafe { CreateEventW(Some(&attrs), true, false, None).ok().map(own) }
}

fn private(handle: HANDLE) -> bool {
    unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)).is_ok() }
}

fn inherited(handles: &[HANDLE]) -> bool {
    handles.iter().enumerate().all(|(index, handle)| {
        let mut flags = 0;
        !handles[..index].contains(handle)
            && unsafe { GetHandleInformation(*handle, &mut flags).is_ok() }
            && flags & HANDLE_FLAG_INHERIT.0 != 0
    })
}

fn signal(handle: HANDLE) -> bool {
    unsafe { SetEvent(handle).is_ok() }
}

fn wait(handles: &[HANDLE], timeout: u32) -> Result<Option<usize>, ()> {
    let code = unsafe { WaitForMultipleObjects(handles, false, timeout) };
    if code == WAIT_TIMEOUT { return Ok(None); }
    let index = code.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    if index < handles.len() { Ok(Some(index)) } else { Err(()) }
}

fn native_path() -> Option<PathBuf> {
    let mut buf = [0u16; 32768];
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() { return None; }
    let dir = PathBuf::from(OsString::from_wide(&buf[..n]));
    dir.is_absolute().then(|| dir.join("explorer.exe"))
}

fn native_tray() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok() }
}

fn belongs_to(hwnd: HWND, path: &Path) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)); }
    platform_win32::process_exe_path_for_pid(pid)
        .is_some_and(|s| s.eq_ignore_ascii_case(&path.to_string_lossy()))
}

fn explorer_running(exe: &Path) -> bool {
    let desktop = unsafe { GetShellWindow() };
    !desktop.0.is_null() && belongs_to(desktop, exe)
}

fn wait_desktop(exe: &Path, seconds: u64) -> i32 {
    let start = Instant::now();
    loop {
        if explorer_running(exe) {
            tracing::info!("shell_session explorer_ready");
            return 0;
        }
        if start.elapsed() >= Duration::from_secs(seconds) {
            tracing::error!("shell_session explorer_unconfirmed");
            return NO_SHELL;
        }
        std::thread::sleep(Duration::from_millis(125));
    }
}

// 仅通过系统目录启动桌面，原生任务栏出现后等待桌面就绪。
pub(crate) fn fallback() -> i32 {
    let Some(exe) = native_path() else { return NO_SHELL };
    let Ok(lock) = (unsafe { CreateMutexW(None, false, w!(r"Local\LumaShellExplorerRestore.v1")) }) else {
        return NO_SHELL;
    };
    let busy = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _lock = own(lock);
    if explorer_running(&exe) { return 0; }
    // 受管登录下 Explorer 只会打开文件夹，交给系统任务管理器提供应急入口。
    if platform_win32::shell_launcher::active() {
        if busy { return BUSY; }
        let taskmgr = exe.with_file_name("System32").join("Taskmgr.exe");
        let requested = Command::new(taskmgr).spawn().is_ok();
        tracing::warn!(requested, "shell_session launcher_rescue");
        return if requested { LAUNCHER_RESCUE } else { NO_SHELL };
    }
    if busy || native_tray().is_some_and(|w| belongs_to(w, &exe)) {
        return wait_desktop(&exe, 15);
    }
    if !unsafe { GetShellWindow() }.0.is_null() {
        tracing::warn!("shell_session another_desktop");
        return BUSY;
    }
    tracing::warn!("shell_session restoring_explorer");
    if Command::new(&exe).env_remove("LUMA_DESKTOP_ONCE").spawn().is_err() {
        tracing::error!("shell_session explorer_start_failed");
        return NO_SHELL;
    }
    wait_desktop(&exe, 15)
}

// 备用进程只通知本次子壳退出，不根据 PID 终止进程。
fn backup(args: &[OsString], mode: Request) -> i32 {
    let handles: Option<Vec<_>> = args.iter().map(|a| {
        let raw = a.to_str()?.parse::<usize>().ok()?;
        let handle = HANDLE(raw as *mut _);
        (!handle.is_invalid()).then_some(handle)
    }).collect();
    let Some(handles) = handles else { return INVALID };
    let [parent, stop, done, armed] = handles.as_slice() else { return INVALID };
    if mode.desktop() && !inherited(&handles) { return INVALID; }
    let owner = unsafe { GetProcessId(*parent) };
    if mode.desktop() && !platform_win32::process_exe_path_for_pid(owner).is_some_and(|path| {
        desktop::with_base(|base| path.eq_ignore_ascii_case(
            &base.join("shell-watchdog.exe").to_string_lossy()
        )) == Some(true)
    }) {
        return INVALID;
    }
    if owner == 0 || owner == std::process::id()
        || !handles.iter().copied().all(private) || !signal(*armed)
    {
        return INVALID;
    }
    if wait(&[*done, *parent], INFINITE) != Ok(Some(1)) { return 0; }
    tracing::error!("shell_session supervisor_lost");
    signal(*stop);
    let start = Instant::now();
    while platform_win32::acquire_single_instance_mutex().is_none()
        && start.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    desktop::finish(mode, Outcome::LostGuard)
}

struct Backstop {
    child: Child,
    done: OwnedHandle,
}

impl Backstop {
    fn start(watchdog: &Path, stop: HANDLE, mode: Request) -> Option<Self> {
        let parent = own(unsafe {
            OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, true, std::process::id()).ok()?
        });
        let armed = event()?;
        let done = event()?;
        let mut cmd = Command::new(watchdog);
        cmd.arg(match mode {
            Request::Full => FULL_BACKUP,
            Request::Once => ONCE_BACKUP,
            _ => BACKUP,
        }).env_remove("LUMA_DESKTOP_ONCE").creation_flags(CREATE_NO_WINDOW.0);
        for item in [h(&parent), stop, h(&done), h(&armed)] {
            cmd.arg((item.0 as usize).to_string());
        }
        let mut child = cmd.spawn().ok()?;
        let ready = wait(&[h(&child), h(&armed)], 3000) == Ok(Some(1));
        if !ready || !private(h(&done)) {
            signal(h(&done));
            if unsafe { WaitForSingleObject(h(&child), 1000) } == WAIT_TIMEOUT {
                let _ = child.kill();
            }
            return None;
        }
        Some(Self { child, done })
    }

    fn disarm(&self) {
        signal(h(&self.done));
        unsafe { let _ = WaitForSingleObject(h(&self.child), 1500); }
    }
}

// 只操作本启动器创建并一直持有句柄的主程序。
fn stop_host(host: &mut Child, stop: HANDLE) {
    signal(stop);
    if unsafe { WaitForSingleObject(h(host), 5000) } == WAIT_TIMEOUT {
        tracing::warn!("shell_session child_stop_timeout");
        if host.kill().is_ok() {
            unsafe { let _ = WaitForSingleObject(h(host), 2000); }
        }
    }
}

fn supervise(
    exe: &Path, backup: &Backstop, request: HANDLE, stop: HANDLE, state: &Path, attempt: u8, mode: Request,
) -> Outcome {
    let mut restarted = false;
    let mut attempt = attempt;
    'launch: loop {
        let Some(ready) = event() else { return Outcome::Failed };
        let mut cmd = Command::new(exe);
        if mode == Request::Once {
            cmd.env("LUMA_DESKTOP_ONCE", "1");
        } else {
            cmd.env_remove("LUMA_DESKTOP_ONCE");
        }
        let Ok(mut host) = cmd
            .args(["--desktop-session", if mode == Request::Launcher { "--launcher-desktop" } else { "--pure-shell" }, "--pure-ready-event"])
            .arg((h(&ready).0 as usize).to_string())
            .arg("--pure-stop-event").arg((stop.0 as usize).to_string())
            .env_remove("LUMA_TRIAL_SESSION")
            .current_dir(exe.parent().unwrap())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
        else {
            tracing::error!("shell_session host_start_failed");
            return Outcome::Failed;
        };
        let signals = [request, h(&backup.child), h(&host), h(&ready)];
        let mut healthy = false;
        let mut stable = false;
        let end = loop {
            let (len, timeout) = if !healthy { (4, session::START_MS) }
                else if !stable { (3, session::STABLE_MS) } else { (3, INFINITE) };
            match wait(&signals[..len], timeout) {
                Ok(Some(0)) => break Outcome::Manual,
                Ok(Some(1)) => break Outcome::LostGuard,
                Ok(Some(2)) => {
                    let code = host.try_wait().ok().flatten().and_then(|status| status.code());
                    if mode.desktop() && code == Some(session::HOTKEY_EXIT as i32) {
                        tracing::info!("shell_session hotkey_exit");
                    }
                    // 只在原进程确实退出后重试一次，保留原恢复请求和独立保险进程。
                    if mode.restart_crash(healthy, code, restarted) {
                        match wait(&[request, h(&backup.child), stop], 350) {
                            Ok(Some(0 | 2)) => break Outcome::Manual,
                            Ok(None) => {}
                            _ => break Outcome::LostGuard,
                        }
                        if mode.desktop() && !exe.parent().is_some_and(|base| desktop::still_current(base, mode)) {
                            break Outcome::Clean;
                        }
                        let Some(next) = session::next_attempt(if stable { 0 } else { attempt }) else {
                            break Outcome::Failed;
                        };
                        if session::write(state, next).is_err() { break Outcome::LostGuard; }
                        tracing::warn!(?code, next, "shell_session crash_restart");
                        restarted = true;
                        attempt = next;
                        continue 'launch;
                    }
                    break mode.outcome(healthy, code);
                }
                Ok(Some(3)) => {
                    healthy = true;
                    tracing::info!("shell_session ui_ready");
                }
                Ok(None) if healthy => {
                    if session::write(state, 0).is_err() {
                        tracing::error!("shell_session clear_count_failed");
                        break Outcome::LostGuard;
                    }
                    stable = true;
                    tracing::info!("shell_session stable");
                }
                _ => {
                    tracing::error!("shell_session ready_timeout_or_wait_failed");
                    break Outcome::Failed;
                }
            }
        };
        let count = session::finish(attempt, stable, end);
        if (!stable || count != 0) && session::write(state, count).is_err() {
            tracing::error!("shell_session persist_outcome_failed");
        }
        tracing::info!(?end, count, "shell_session ending");
        stop_host(&mut host, stop);
        return end;
    }
}

fn start(state: &Path, request: HANDLE, mode: Request) -> i32 {
    let failed = || desktop::finish(mode, Outcome::Failed);
    let Some(attempt) = session::read(state).ok().and_then(session::next_attempt) else {
        tracing::warn!("shell_session locked_or_invalid");
        return failed();
    };
    if session::write(state, attempt).is_err() {
        tracing::error!("shell_session count_write_failed");
        return failed();
    }
    tracing::info!(attempt, "shell_session starting");
    let Ok(me) = std::env::current_exe() else { return failed() };
    let Some(stop) = event() else { return failed() };
    let Some(backup) = Backstop::start(&me, h(&stop), mode) else {
        tracing::error!("shell_session backup_unavailable");
        drop(stop);
        return failed();
    };
    let host = me.with_file_name("shell-host.exe");
    let current = !mode.desktop() || me.parent().is_some_and(|base| desktop::still_current(base, mode));
    let end = if current && desktop_available(mode == Request::Launcher) {
        supervise(&host, &backup, request, h(&stop), state, attempt, mode)
    } else {
        tracing::warn!(?mode, current, "shell_session login_changed");
        if mode.desktop() && session::write(state, attempt - 1).is_err() {
            tracing::error!("shell_session cancel_count_failed");
        }
        Outcome::Clean
    };
    drop(stop);
    let code = desktop::finish(mode, end);
    backup.disarm();
    code
}

fn lease(path: &Path) -> std::io::Result<std::fs::File> {
    OpenOptions::new().write(true).create(true).truncate(false).share_mode(0)
        .open(path.with_extension("lock"))
}

fn retry(pure: &Path) -> i32 {
    let desktop = pure.with_file_name(session::DESKTOP_STATE);
    let Ok(_desktop_lease) = lease(&desktop) else { return BUSY; };
    for state in [pure, desktop.as_path()] {
        if session::write(state, 0).is_err() || !matches!(session::read(state), Ok(0)) {
            tracing::error!("shell_session retry_reset_failed");
            return INVALID;
        }
    }
    tracing::info!("shell_session counters_reset");
    0
}

fn run(mode: Request) -> i32 {
    if mode == Request::Recover
        && let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, CONTROL) }
    {
        let event = own(event);
        if !signal(h(&event)) { return NO_SHELL; }
        if platform_win32::shell_launcher::active() {
            drop(event);
            for _ in 0..200 {
                if unsafe { OpenEventW(EVENT_MODIFY_STATE, false, CONTROL) }.map(own).is_err() {
                    return LAUNCHER_RESCUE;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            return NO_SHELL;
        }
        return native_path().map_or(NO_SHELL, |exe| wait_desktop(&exe, 25));
    }
    let Ok(control) = (unsafe { CreateEventW(None, true, false, CONTROL) }) else {
        if mode.desktop() && desktop_available(false)
            && platform_win32::acquire_single_instance_mutex().is_some()
        {
            tracing::error!("shell_session control_unavailable");
            if desktop::prepare(mode) {
                return desktop::finish(mode, Outcome::LostGuard);
            }
            return desktop::restore(false);
        }
        return BUSY;
    };
    let busy = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let control = own(control);
    if busy || platform_win32::acquire_single_instance_mutex().is_none() {
        tracing::warn!("shell_session already_managed");
        return BUSY;
    }
    if mode != Request::Retry && !desktop_available(mode == Request::Launcher) {
        tracing::info!("shell_session native_desktop_present");
        return BUSY;
    }
    if mode.desktop() && !desktop::prepare(mode) {
        return desktop::restore(false);
    }
    let state = platform_win32::RecoveryStore::default_path().with_file_name(mode.state_file());
    let dir = state.parent().unwrap();
    if std::fs::create_dir_all(dir).is_err() {
        return if mode == Request::Retry { INVALID } else { desktop::finish(mode, Outcome::Failed) };
    }
    // 同一用户跨会话共用计数时只允许一个写入者。
    let _lease = match lease(&state) {
        Ok(file) => file,
        Err(_) if mode == Request::Retry => return BUSY,
        Err(e) if mode.desktop() && e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => {
            tracing::warn!("shell_session desktop_in_another_session");
            return desktop::restore(true);
        }
        Err(_) => return desktop::finish(mode, Outcome::Failed),
    };
    match mode {
        Request::Start | Request::Launcher | Request::Full | Request::Once => start(&state, h(&control), mode),
        Request::Recover => {
            if session::write(&state, session::LIMIT).is_err() {
                tracing::error!("shell_session latch_failed");
            }
            fallback()
        }
        Request::Retry => retry(&state),
    }
}

pub(crate) fn dispatch() -> Option<i32> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let name = args.first()?.to_str()?;
    match name {
        BACKUP => return Some(backup(&args[1..], Request::Start)),
        FULL_BACKUP => return Some(backup(&args[1..], Request::Full)),
        ONCE_BACKUP => return Some(backup(&args[1..], Request::Once)),
        _ => {}
    }
    let mode = session::request(name)?;
    if args.len() != 1 { return Some(INVALID); }
    Some(run(mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_signal_fixture() {
        let Ok(text) = std::env::var("LUMA_TEST_SHELL_SIGNALS") else { return; };
        let handles: Vec<_> = text.split(':')
            .map(|s| HANDLE(s.parse::<usize>().unwrap() as *mut _)).collect();
        let [ready, stop] = handles.as_slice() else { panic!("invalid fixture") };
        assert!(private(*stop) && private(*ready));
        assert_eq!(wait(&[*stop], 0), Ok(None));
        assert!(signal(*ready));
        assert_eq!(wait(&[*stop], 10_000), Ok(Some(0)));
    }

    #[test]
    fn shell_session_uses_real_inherited_signals_and_child_handle() {
        let ready = event().unwrap();
        let stop = event().unwrap();
        let signals = format!("{}:{}", h(&ready).0 as usize, h(&stop).0 as usize);
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "session_win::tests::shell_signal_fixture"])
            .env("LUMA_TEST_SHELL_SIGNALS", signals)
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn().unwrap();
        let handles = [h(&child), h(&ready)];
        let result = wait(&handles, 10_000);
        assert!(signal(h(&stop)));
        assert_eq!(wait(&[h(&child)], 10_000), Ok(Some(0)));
        assert!(child.wait().unwrap().success());
        assert_eq!(result, Ok(Some(1)));
        assert_eq!(wait(&handles, 0), Ok(Some(0)));
    }

    #[test]
    fn desktop_backstop_requires_unique_inheritable_handles() {
        let a = event().unwrap();
        let b = event().unwrap();
        assert!(inherited(&[h(&a), h(&b)]));
        assert!(!inherited(&[h(&a), h(&a)]));
        assert!(private(h(&a)));
        assert!(!inherited(&[h(&a), h(&b)]));
    }

    #[test]
    fn invalid_backup_never_requests_shell_recovery() {
        for mode in [Request::Start, Request::Once, Request::Full] {
            assert_eq!(backup(&[], mode), INVALID);
            assert_eq!(backup(&[OsString::from("0")], mode), INVALID);
            assert_eq!(backup(&[OsString::from("x")], mode), INVALID);
        }
    }
}
