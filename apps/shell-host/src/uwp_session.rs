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
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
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

static ACTIVE: AtomicU32 = AtomicU32::new(0);

pub(crate) fn managed_pid() -> u32 {
    ACTIVE.load(Ordering::Acquire)
}

// 仅从激活工作线程调用。就绪后无额外休眠。
pub(crate) fn await_ready(pid: u32) -> bool {
    let start = Instant::now();
    while managed_pid() == pid {
        if ready_for(pid) {
            return true;
        }
        if start.elapsed() >= Duration::from_secs(8) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    false
}

fn log(stage: &str) {
    platform_win32::log_input_event("uwp_session", stage);
}

fn owner() -> u32 {
    let mut id = 0;
    unsafe {
        let hwnd = GetShellWindow();
        if !hwnd.is_invalid() {
            GetWindowThreadProcessId(hwnd, Some(&mut id));
        }
    }
    id
}

fn publish_ready() {
    let hwnd = unsafe { GetShellWindow() };
    if !hwnd.is_invalid()
        && owner() == std::process::id()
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
        && owner() == pid
        && unsafe { GetPropW(hwnd, w!("Luma.UwpSession.Ready.1")) }.0 as usize == 1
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
        ACTIVE.store(child.id(), Ordering::Release);
        log("starting");
        Ok(Self {
            child,
            job: Some(job),
            start: Instant::now(),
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
        ACTIVE.store(0, Ordering::Release);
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
