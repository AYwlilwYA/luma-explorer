//! 纯壳的窗口宿主。监护句柄只由当前桌面进程持有。
mod lifecycle;
use std::{
    io::{Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            JobObjects::*,
            Threading::{CREATE_NO_WINDOW, GetCurrentProcess},
        },
        UI::WindowsAndMessaging::{GetPropW, GetShellWindow, GetWindowThreadProcessId, SetPropW},
    },
    core::{PCWSTR, w},
};

pub const FLAG: &str = "--uwp-session";
const START: &[u8; 8] = b"LUMA-U01";

static ACTIVE: Mutex<Option<(u32, Instant)>> = Mutex::new(None);

fn active() -> Option<(u32, Instant)> {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn managed_pid() -> u32 {
    active().map_or(0, |(pid, _)| pid)
}

// 所有请求共享宿主的启动期限。已运行的宿主无需再等一个启动周期。
pub(crate) fn await_ready(pid: u32) -> bool {
    let Some(session @ (id, start)) = active() else {
        return false;
    };
    if id != pid {
        return false;
    }
    loop {
        if ready_for(pid) {
            return active() == Some(session);
        }
        let left = lifecycle::remaining(start.elapsed());
        if left.is_zero() || active() != Some(session) {
            log("activation_wait_ended");
            return false;
        }
        std::thread::sleep(left.min(Duration::from_millis(40)));
    }
}

fn log(stage: &str) {
    platform_win32::log_input_event("uwp_session", stage);
}

fn owner() -> u32 {
    owner_of(unsafe { GetShellWindow() })
}

fn owner_of(hwnd: windows::Win32::Foundation::HWND) -> u32 {
    let mut id = 0;
    unsafe {
        if !hwnd.is_invalid() {
            GetWindowThreadProcessId(hwnd, Some(&mut id));
        }
    }
    id
}

fn publish_ready() {
    let hwnd = unsafe { GetShellWindow() };
    if !hwnd.is_invalid()
        && owner_of(hwnd) == std::process::id()
        && unsafe {
            SetPropW(
                hwnd,
                w!("Luma.UwpSession.Ready.1"),
                Some(HANDLE(1usize as _)),
            )
        }
        .is_ok()
    {
        log("ready")
    }
}

fn ready_for(pid: u32) -> bool {
    let hwnd = unsafe { GetShellWindow() };
    !hwnd.is_invalid()
        && owner_of(hwnd) == pid
        && unsafe { GetPropW(hwnd, w!("Luma.UwpSession.Ready.1")) }.0 as usize == 1
        && unsafe { GetShellWindow() } == hwnd
}

pub fn child_main() -> i32 {
    let mut managed = windows::core::BOOL::default();
    if unsafe { IsProcessInJob(GetCurrentProcess(), None, &mut managed) }.is_err()
        || !managed.as_bool()
    {
        return 2;
    }
    let mut command = [0; 8];
    if std::io::stdin().read_exact(&mut command).is_err() || &command != START || owner() != 0 {
        return 2;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    if std::thread::Builder::new()
        .name("uwp-stop".into())
        .spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0]);
            signal.store(true, Ordering::Release);
        })
        .is_err()
    {
        return 3;
    }
    match nickel_uwu::run(publish_ready, || stop.load(Ordering::Acquire)) {
        Ok(()) => 0,
        Err(reason) => {
            log(&format!("disabled reason={reason}"));
            if reason == "unsupported_image" { 4 } else { 5 }
        }
    }
}

pub struct Session {
    child: Child,
    job: Option<OwnedHandle>,
    start: Instant,
    registered: bool,
}

impl Session {
    pub fn start(pure: bool) -> Option<Self> {
        if !pure || owner() != 0 || platform_win32::shell_launcher::active() {
            return None;
        }
        match Self::spawn() {
            Ok(s) => Some(s),
            Err(stage) => {
                log(stage);
                None
            }
        }
    }

    fn spawn() -> Result<Self, &'static str> {
        let raw = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(|_| "job_create")?;
        let job = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            )
        }
        .map_err(|_| "job_limit")?;
        let mut child = Command::new(std::env::current_exe().map_err(|_| "exe")?)
            .arg(FLAG)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "spawn")?;
        // 加入本次桌面的作业后再允许子进程注册窗口。
        if unsafe { AssignProcessToJobObject(raw, HANDLE(child.as_raw_handle())) }.is_err() {
            drop(child.stdin.take());
            return Err("job_assign");
        }
        child
            .stdin
            .as_mut()
            .ok_or("pipe")?
            .write_all(START)
            .map_err(|_| "start")?;
        let start = Instant::now();
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some((child.id(), start));
        log("starting");
        Ok(Self {
            child,
            job: Some(job),
            start,
            registered: false,
        })
    }

    pub fn check(slot: &mut Option<Self>) {
        let Some(session) = slot else { return };
        if let Ok(Some(status)) = session.child.try_wait() {
            log(&format!("exit status={:?}", status.code()));
            *slot = None;
            return;
        }
        let current = owner();
        let ready = ready_for(session.child.id());
        if current == session.child.id() && ready {
            session.registered = true;
            return;
        }
        if lifecycle::expired(
            session.registered,
            current,
            session.child.id(),
            ready,
            session.start.elapsed(),
        ) {
            log("owner_missing");
            if let Some(mut session) = slot.take() {
                // 消息循环不等待失效的辅助进程。
                session.job.take();
            }
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        drop(self.child.stdin.take());
        if self.job.is_none() {
            return;
        }
        let start = Instant::now();
        while !matches!(self.child.try_wait(), Ok(Some(_))) {
            if start.elapsed() > Duration::from_millis(1200) {
                self.job.take();
                log("stop_timeout");
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}
