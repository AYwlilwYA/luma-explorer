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
        mpsc,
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

pub(crate) fn generation() -> Option<Instant> {
    active().map(|(_, start)| start)
}

// 所有请求共享宿主的启动期限。已运行的宿主无需再等一个启动周期。
pub(crate) fn await_ready(start: Instant) -> bool {
    await_ready_while(start, || true)
}

pub(crate) fn await_ready_while(start: Instant, current: impl Fn() -> bool) -> bool {
    loop {
        if !current() {
            return false;
        }
        let Some((pid, epoch)) = active() else {
            return false;
        };
        if epoch != start {
            return false;
        }
        if pid != 0 && ready_for(pid) {
            return active() == Some((pid, start));
        }
        let left = lifecycle::remaining(start.elapsed());
        if left.is_zero() {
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

pub struct Supervisor {
    stop: mpsc::Sender<()>,
    done: mpsc::Receiver<()>,
}

impl Supervisor {
    pub fn start(pure: bool) -> Option<Self> {
        if !pure || owner() != 0 || platform_win32::shell_launcher::active() {
            return None;
        }
        let (stop, quit) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let epoch = Instant::now();
        publish(Some((0, epoch)));
        let worker = std::thread::Builder::new()
            .name("luma-uwp-monitor".into())
            .spawn(move || {
                supervise(
                    quit,
                    epoch,
                    || {
                        owner() == 0
                            && !platform_win32::shell_launcher::active()
                            && !platform_win32::win32_impl::explorer_ready()
                    },
                    Session::spawn,
                );
                publish(None);
                let _ = finished.send(());
            });
        if worker.is_err() {
            publish(None);
            log("monitor_unavailable");
            return None;
        }
        Some(Self { stop, done })
    }
}

fn publish(value: Option<(u32, Instant)>) {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = value;
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        publish(None);
        let _ = self.done.recv_timeout(Duration::from_millis(1500));
    }
}

fn supervise(
    quit: mpsc::Receiver<()>,
    mut epoch: Instant,
    vacant: impl Fn() -> bool,
    mut spawn: impl FnMut(Instant) -> Result<Session, &'static str>,
) {
    let mut recovery = lifecycle::Recovery::default();
    loop {
        if !vacant() || quit.try_recv() != Err(mpsc::TryRecvError::Empty) {
            return;
        }
        let mut host = match spawn(epoch) {
            Ok(host) => host,
            Err(stage) => {
                log(stage);
                return;
            }
        };
        if quit.try_recv() != Err(mpsc::TryRecvError::Empty) {
            return;
        }
        publish(Some((host.child.id(), epoch)));
        while host.check() {
            if quit.recv_timeout(Duration::from_millis(500)) != Err(mpsc::RecvTimeoutError::Timeout)
            {
                return;
            }
        }
        let Some(delay) = recovery.next(host.registered, epoch.elapsed(), vacant()) else {
            log("recovery_stopped");
            return;
        };
        // 等待期间点击的应用共用下一代宿主，旧请求不能跨代重放。
        epoch = Instant::now();
        publish(Some((0, epoch)));
        drop(host);
        log(&format!("recovery_wait ms={}", delay.as_millis()));
        if quit.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
    }
}

struct Session {
    child: Child,
    job: Option<OwnedHandle>,
    start: Instant,
    registered: bool,
}

impl Session {
    fn spawn(start: Instant) -> Result<Self, &'static str> {
        let mut command = Command::new(std::env::current_exe().map_err(|_| "exe")?);
        command.arg(FLAG);
        Self::spawn_command(start, command)
    }

    fn spawn_command(start: Instant, mut command: Command) -> Result<Self, &'static str> {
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
        let mut child = command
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
        log("starting");
        Ok(Self {
            child,
            job: Some(job),
            start,
            registered: false,
        })
    }

    fn check(&mut self) -> bool {
        if let Ok(Some(status)) = self.child.try_wait() {
            log(&format!("exit status={:?}", status.code()));
            return false;
        }
        let current = owner();
        let ready = ready_for(self.child.id());
        if current == self.child.id() && ready {
            self.registered = true;
            return true;
        }
        if lifecycle::expired(
            self.registered,
            current,
            self.child.id(),
            ready,
            self.start.elapsed(),
        ) {
            log("owner_missing");
            return false;
        }
        true
    }
}
impl Drop for Session {
    fn drop(&mut self) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn pipe_fixture() {
        if std::env::var_os("LUMA_UWP_PIPE_FIXTURE").is_none() {
            return;
        }
        let mut start = [0; 8];
        std::io::stdin().read_exact(&mut start).unwrap();
        assert_eq!(&start, START);
        std::process::exit(17);
    }

    #[test]
    fn monitor_recovers_only_while_desktop_is_vacant() {
        for (mode, expected) in [
            ("startup", 1),
            ("conflict", 1),
            ("quit", 1),
            ("repeated", 3),
        ] {
            let (stop, quit) = mpsc::channel();
            let mut epochs = vec![];
            let vacant = std::cell::Cell::new(true);
            let initial = Instant::now();
            publish(Some((0, initial)));
            supervise(
                quit,
                initial,
                || vacant.get(),
                |epoch| {
                    assert_eq!(active(), Some((0, epoch)));
                    if !epochs.is_empty() {
                        assert!(!await_ready(initial));
                    }
                    epochs.push(epoch);
                    let mut cmd = Command::new(std::env::current_exe().unwrap());
                    cmd.env("LUMA_UWP_PIPE_FIXTURE", "1");
                    cmd.args(["--ignored", "--exact", "uwp_session::tests::pipe_fixture"]);
                    let mut host = Session::spawn_command(epoch, cmd).unwrap();
                    assert_eq!(host.child.wait().unwrap().code(), Some(17));
                    host.registered = mode != "startup";
                    if mode == "conflict" {
                        vacant.set(false);
                    }
                    if mode == "quit" {
                        stop.send(()).unwrap();
                    }
                    Ok(host)
                },
            );
            publish(None);
            assert_eq!(epochs.len(), expected, "{mode}");
            assert!(epochs.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }
}
