//! 纯壳的窗口宿主。监护句柄只由当前桌面进程持有。
mod lifecycle;
use platform_win32::takeover::AppHost;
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
            SystemInformation::GetTickCount64,
            Threading::{CREATE_NO_WINDOW, GetCurrentProcess},
        },
        UI::WindowsAndMessaging::{GetPropW, GetShellWindow, GetWindowThreadProcessId, SetPropW},
    },
    core::{PCWSTR, w},
};

pub const FLAG: &str = "--uwp-session";
const START: &[u8; 8] = b"LUMA-U01";

static ACTIVE: Mutex<Option<(u32, Instant)>> = Mutex::new(None);

static INACTIVE: Mutex<AppHost> = Mutex::new(AppHost::Unknown);

fn inactive(state: AppHost) {
    *INACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = state;
}

// 纯壳宿主退出后仍需限制激活等待，不能把无 PID 当成 Explorer 已恢复。
pub(crate) fn needs_activation_guard() -> bool {
    let state = *INACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard_inactive(state)
}

fn guard_inactive(state: AppHost) -> bool {
    matches!(state, AppHost::Stopped | AppHost::Unsupported)
}

#[test]
fn pure_without_host_retains_activation_limits() {
    assert!(guard_inactive(AppHost::Stopped));
    assert!(guard_inactive(AppHost::Unsupported));
    assert!(!guard_inactive(AppHost::Unknown));
    assert!(!guard_inactive(AppHost::Managed));
}

pub(crate) fn status() -> AppHost {
    match active() {
        Some((pid, _)) => host_health(pid),
        None => *INACTIVE.lock().unwrap_or_else(|e| e.into_inner()),
    }
}

fn active() -> Option<(u32, Instant)> {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn generation() -> Option<Instant> {
    active().map(|(_, start)| start)
}

// 所有请求共享宿主的启动期限。已运行的宿主无需再等一个启动周期。
#[cfg(test)]
fn await_ready(start: Instant) -> bool {
    await_ready_while(start, || true)
}

pub(crate) fn await_ready_while(start: Instant, current: impl Fn() -> bool) -> bool {
    let wait_start = Instant::now();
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
        let left = match host_health(pid) {
            AppHost::Ready => return active() == Some((pid, start)),
            // 唤醒后允许消息队列重新运转，不沿用已耗尽的首次启动期限。
            AppHost::Unresponsive => Duration::from_millis(1200).saturating_sub(wait_start.elapsed()),
            _ => lifecycle::remaining(start.elapsed()),
        };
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

fn initializing() -> bool {
    active().is_some_and(|(pid, _)| pid == 0 || !ready_for(pid))
}

#[derive(Default)]
pub(crate) struct TaskmanClaim {
    pending: bool,
}

impl TaskmanClaim {
    pub(crate) fn request(&mut self, enabled: bool) -> bool {
        self.pending = enabled;
        self.take_ready()
    }

    pub(crate) fn take_ready(&mut self) -> bool {
        self.poll(initializing)
    }

    fn poll(&mut self, waiting: impl FnOnce() -> bool) -> bool {
        if !self.pending || waiting() {
            return false;
        }
        self.pending = false;
        true
    }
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

fn publish_pulse(hwnd: windows::Win32::Foundation::HWND, stamp: u64) -> bool {
    !hwnd.is_invalid() && owner_of(hwnd) == std::process::id()
        && unsafe { SetPropW(hwnd, w!("Luma.UwpSession.Pulse.1"), Some(HANDLE(stamp.max(1) as usize as _))) }.is_ok()
}

fn pulse_of(hwnd: windows::Win32::Foundation::HWND, pid: u32) -> u64 {
    if pid == 0 || hwnd.is_invalid() || owner_of(hwnd) != pid { return 0; }
    unsafe { GetPropW(hwnd, w!("Luma.UwpSession.Pulse.1")) }.0 as usize as u64
}

fn classify_pulse(stamp: u64, now: u64) -> AppHost {
    if stamp == 0 { AppHost::Starting }
    else if now.saturating_sub(stamp) > 5000 { AppHost::Unresponsive }
    else { AppHost::Ready }
}

fn host_health(pid: u32) -> AppHost {
    if pid == 0 { return AppHost::Starting; }
    let hwnd = unsafe { GetShellWindow() };
    let stamp = pulse_of(hwnd, pid);
    if unsafe { GetShellWindow() } != hwnd { return AppHost::Starting; }
    classify_pulse(stamp, unsafe { GetTickCount64() })
}

// 一次慢帧或系统休眠不能导致监护程序退出并带走应用窗口。
fn ready_for(pid: u32) -> bool {
    matches!(host_health(pid), AppHost::Ready | AppHost::Unresponsive)
}

fn validate_start(mut pipe: impl Read, in_job: impl FnOnce() -> bool) -> Result<(), &'static str> {
    // 先等待父进程完成作业绑定。收到启动信号后仍要核验作业和桌面。
    let mut command = [0; 8];
    if pipe.read_exact(&mut command).is_err() || &command != START {
        return Err("startup_pipe_invalid");
    }
    if !in_job() {
        return Err("startup_no_job");
    }
    Ok(())
}

fn managed_process() -> bool {
    let mut managed = windows::core::BOOL::default();
    unsafe { IsProcessInJob(GetCurrentProcess(), None, &mut managed) }.is_ok() && managed.as_bool()
}

pub fn child_main() -> i32 {
    if let Err(stage) = validate_start(std::io::stdin(), managed_process) {
        log(stage);
        return 2;
    }
    let desktop = owner();
    if desktop != 0 {
        log(&format!("startup_owner pid={desktop}"));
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
    let mut first = true;
    let pulse = || {
        if publish_pulse(unsafe { GetShellWindow() }, unsafe { GetTickCount64() }) && first {
            first = false;
            log("ready");
        }
    };
    match nickel_uwu::run(pulse, || stop.load(Ordering::Acquire)) {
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
        if !pure { return None; }
        if platform_win32::shell_launcher::active() {
            inactive(AppHost::Managed);
            return None;
        }
        inactive(AppHost::Stopped);
        if owner() != 0 {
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
            if !self.registered && status.code() == Some(4) {
                inactive(AppHost::Unsupported);
                log("unsupported_image");
            }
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
    fn heartbeat_tracks_real_window_without_blocking_or_changing_desktop() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let pid = std::process::id();
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), w!(""),
            WS_CHILD, 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        let probe = |now| classify_pulse(pulse_of(hwnd, pid), now);
        assert_eq!(probe(1), AppHost::Starting);
        assert!(publish_pulse(hwnd, 100));
        assert_eq!(pulse_of(hwnd, pid + 1), 0);
        assert_eq!(probe(5100), AppHost::Ready);
        assert_eq!(probe(5101), AppHost::Unresponsive);
        assert!(publish_pulse(hwnd, 86400000));
        assert_eq!(probe(86400010), AppHost::Ready);
        unsafe { DestroyWindow(hwnd) }.unwrap();
        assert_eq!(probe(86400011), AppHost::Starting);
    }

    #[test]
    #[ignore = "仅限固定客机独立运行，使用系统激活和消息窗口"]
    fn unavailable_during_first_click_returns_real_result() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        assert_eq!(std::env::var("LUMA_RESUME_LAB").as_deref(), Ok("activate50"));
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), w!(""),
            WS_CHILD, 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        crate::activation::bind(hwnd.0 as isize);
        let case = std::env::var("LUMA_HANDOFF_CASE").unwrap_or_default();
        let target = match case.as_str() {
            "settings" | "pure" => r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
            _ => r"shell:AppsFolder\Luma.MissingActivation_8wekyb3d8bbwe!App",
        };
        publish(Some((0, Instant::now())));
        crate::launch_placement::open(target);
        std::thread::sleep(Duration::from_millis(160));
        assert!(crate::activation::drain().is_empty());
        inactive(AppHost::Unsupported);
        publish(None);
        let started = Instant::now();
        let outcome = loop {
            let mut events = crate::activation::drain();
            if let Some(event) = events.pop() { break event; }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        };
        eprintln!("activation result={:X?} elapsed={:?}", outcome.error, started.elapsed());
        assert_eq!(Some(outcome.id.as_str()), platform_win32::apps_index::packaged_id(target));
        match case.as_str() {
            "settings" => assert_eq!(outcome.error, None),
            "pure" => assert!(matches!(outcome.error, Some(0x87B20C15 | 0x80270257))),
            _ => assert!(matches!(outcome.error, Some(0x80270254 | 0x80070490 | 0x87B20C15 | 0x80270257))),
        }
        crate::activation::bind(0);
        inactive(AppHost::Unknown);
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }

    #[test]
    fn desktop_receiver_waits_once_and_can_be_cancelled() {
        let mut claim = TaskmanClaim { pending: true };
        assert!(!claim.poll(|| true));
        assert!(!claim.poll(|| true));
        assert!(claim.poll(|| false));
        assert!(!claim.poll(|| panic!("already registered")));
        claim.pending = true;
        assert!(!claim.request(false));
        assert!(!claim.poll(|| false));
    }

    #[test]
    fn startup_handshake_checks_job_only_after_parent_signal() {
        for bad in [&START[..7], b"BADSTART"] {
            assert_eq!(validate_start(bad, || panic!("premature job check")), Err("startup_pipe_invalid"));
        }
        assert_eq!(validate_start(&START[..], || false), Err("startup_no_job"));
        assert_eq!(validate_start(&START[..], || true), Ok(()));
    }

    #[test]
    #[ignore]
    fn pipe_fixture() {
        if std::env::var_os("LUMA_UWP_PIPE_FIXTURE").is_none() {
            return;
        }
        validate_start(std::io::stdin(), managed_process).unwrap();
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
