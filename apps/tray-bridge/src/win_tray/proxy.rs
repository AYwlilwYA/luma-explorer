use super::{HostToTrayBridge, live_tray, log_input_event, query_exe_path_for_pid, tray_host_wnd_proc};
use std::sync::{OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, w};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        SystemInformation::GetWindowsDirectoryW,
        Threading::GetCurrentThreadId,
    },
    UI::WindowsAndMessaging::*,
};

const PROBE_MS: u32 = 220;
const START_LIMIT: Duration = Duration::from_secs(2);

pub(super) fn created_message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn owner(hwnd: HWND) -> (u32, u32) {
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (tid, pid)
}

fn system_explorer(path: &str, root: &str) -> bool {
    !root.is_empty() && path.eq_ignore_ascii_case(&format!(r"{}\explorer.exe", root.trim_end_matches('\\')))
}

// 只向系统桌面进程拥有的原生主栏转发消息。
pub(super) fn explorer(proxy: HWND) -> Option<HWND> {
    thread_local! {
        static CACHED: std::cell::Cell<(isize, u32)> = const { std::cell::Cell::new((0, 0)) };
    }
    let shell = unsafe { GetShellWindow() };
    if shell.0.is_null() { return None; }
    let (_, pid) = owner(shell);
    if pid == 0 || pid == std::process::id() { return None; }
    let (raw, prior_pid) = CACHED.with(|c| c.get());
    let cached = HWND(raw as *mut _);
    if prior_pid == pid && cached != proxy && owner(cached).1 == pid {
        let mut class = [0u16; 32];
        let len = unsafe { GetClassNameW(cached, &mut class) };
        if len > 0 && class[..len as usize].iter().copied().eq("Shell_TrayWnd".encode_utf16()) {
            return Some(cached);
        }
    }
    CACHED.with(|c| c.set((0, 0)));
    let mut root = [0u16; 512];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut root)) } as usize;
    if n == 0 || n >= root.len() || !system_explorer(&query_exe_path_for_pid(pid), &String::from_utf16_lossy(&root[..n])) {
        return None;
    }
    let mut prev = None;
    for _ in 0..32 {
        let hwnd = unsafe { FindWindowExW(None, prev, w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
        if hwnd != proxy && owner(hwnd).1 == pid {
            CACHED.with(|c| c.set((hwnd.0 as isize, pid)));
            return Some(hwnd);
        }
        prev = Some(hwnd);
    }
    None
}

fn first(hwnd: HWND) -> bool {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.is_ok_and(|top| top == hwnd)
}

fn raise(hwnd: HWND) -> bool {
    unsafe {
        SetWindowPos(
            hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0,
            SWP_ASYNCWINDOWPOS | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW,
        ).is_ok()
    }
}

fn probe(hwnd: HWND) -> bool {
    unsafe {
        SendMessageTimeoutW(
            hwnd, WM_NULL, WPARAM(0), LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT | SMTO_BLOCK, PROBE_MS, None,
        ).0 != 0
    }
}

unsafe extern "system" fn child_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn create_window() -> Result<HWND, &'static str> {
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|_| "module")?.into();
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(tray_host_wnd_proc),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 { return Err("class"); }
        let child = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(child_proc),
            lpszClassName: w!("TrayNotifyWnd"),
            ..Default::default()
        };
        if RegisterClassW(&child) == 0 { return Err("child_class"); }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.lpszClassName,
            w!(""), WS_POPUP, -32000, -32000, 1, 1, None, None, Some(instance), None,
        ).map_err(|_| "window")?;
        if ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None).is_err() {
            log_input_event("tray", "proxy_filter_unavailable");
        }
        if CreateWindowExW(
            Default::default(), child.lpszClassName, w!(""), WS_CHILD, 0, 0, 1, 1,
            Some(hwnd), None, Some(instance), None,
        ).is_err() {
            let _ = DestroyWindow(hwnd);
            return Err("child_window");
        }
        if !first(hwnd) { raise(hwnd); }
        Ok(hwnd)
    }
}

type WindowInfo = Result<(isize, u32), &'static str>;

fn receiver(startup: mpsc::SyncSender<WindowInfo>) {
    let hwnd = match create_window() {
        Ok(hwnd) => hwnd,
        Err(reason) => { let _ = startup.send(Err(reason)); return; }
    };
    unsafe {
        if startup.send(Ok((hwnd.0 as isize, GetCurrentThreadId()))).is_err() {
            let _ = DestroyWindow(hwnd);
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[derive(Default)]
struct Health {
    registered: bool,
    missed: u8,
}

#[derive(Debug, Eq, PartialEq)]
enum Action { Register, Keep, Raise, Retry, Exit }

// 仅首次探活并确认路由时广播，运行期置顶不要求应用重新注册。
impl Health {
    fn observe(&mut self, alive: bool, responsive: bool, routed: bool) -> Action {
        if !alive { return Action::Exit; }
        if !responsive {
            self.missed = self.missed.saturating_add(1);
            return if self.missed >= 4 { Action::Exit } else { Action::Retry };
        }
        self.missed = 0;
        if !routed { return Action::Raise; }
        if std::mem::replace(&mut self.registered, true) { Action::Keep } else { Action::Register }
    }
}

pub(super) struct Proxy {
    hwnd: HWND,
    thread_id: u32,
    thread: JoinHandle<()>,
    health: Health,
    next_raise: Instant,
}

impl Proxy {
    pub(super) fn start(tx: mpsc::Sender<HostToTrayBridge>) -> Result<Self, &'static str> {
        if created_message() == 0 { return Err("registration_message"); }
        *live_tray().refresh_tx.lock().map_err(|_| "refresh_queue")? = Some(tx);
        let (send, recv) = mpsc::sync_channel(1);
        let deadline = Instant::now() + START_LIMIT;
        let thread = std::thread::Builder::new().name("tray-notify-host".into())
            .spawn(move || receiver(send)).map_err(|_| "thread")?;
        let (raw, thread_id) = recv.recv_timeout(START_LIMIT).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => "startup_timeout",
            mpsc::RecvTimeoutError::Disconnected => "startup_disconnected",
        })??;
        let mut proxy = Self {
            hwnd: HWND(raw as *mut _), thread_id, thread,
            health: Health::default(), next_raise: Instant::now(),
        };
        while Instant::now() < deadline {
            if proxy.check()? { return Ok(proxy); }
            std::thread::sleep(Duration::from_millis(35));
        }
        Err("route_timeout")
    }

    fn alive(&self) -> bool {
        !self.thread.is_finished() && owner(self.hwnd) == (self.thread_id, std::process::id())
    }

    pub(super) fn check(&mut self) -> Result<bool, &'static str> {
        let ok = self.alive() && probe(self.hwnd);
        let alive = self.alive();
        let routed = ok && alive && first(self.hwnd);
        match self.health.observe(alive, ok, routed) {
            Action::Exit => return Err(if alive { "pump_timeout" } else { "window_lost" }),
            Action::Register => {
                unsafe { PostMessageW(Some(HWND_BROADCAST), created_message(), WPARAM(0), LPARAM(0)) }
                    .map_err(|_| "registration_broadcast")?;
                log_input_event("tray", "proxy_ready broadcast=1");
            }
            Action::Raise if Instant::now() >= self.next_raise => {
                let accepted = raise(self.hwnd);
                self.next_raise = Instant::now() + if self.health.registered {
                    Duration::from_secs(2)
                } else { Duration::from_millis(100) };
                log_input_event("tray", &format!("proxy_route_repair accepted={accepted} broadcast=0"));
            }
            _ => {}
        }
        Ok(self.health.registered)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        if self.alive() {
            unsafe { let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_ready_requires_a_live_responsive_preferred_window() {
        let mut health = Health::default();
        assert_eq!(health.observe(true, false, true), Action::Retry);
        assert_eq!(health.observe(true, true, false), Action::Raise);
        assert!(!health.registered);
        assert_eq!(health.observe(true, true, true), Action::Register);
        assert!(health.registered);
        assert_eq!(health.observe(false, true, true), Action::Exit);
    }

    #[test]
    fn z_order_competition_never_rebroadcasts_registration() {
        let mut health = Health::default();
        assert_eq!(health.observe(true, true, true), Action::Register);
        for _ in 0..100 {
            assert_eq!(health.observe(true, true, false), Action::Raise);
            assert_eq!(health.observe(true, true, true), Action::Keep);
        }
    }

    #[test]
    fn transient_delay_recovers_but_stuck_receiver_exits() {
        let mut health = Health::default();
        assert_eq!(health.observe(true, true, true), Action::Register);
        for _ in 0..3 { assert_eq!(health.observe(true, false, true), Action::Retry); }
        assert_eq!(health.observe(true, true, true), Action::Keep);
        for _ in 0..3 { assert_eq!(health.observe(true, false, true), Action::Retry); }
        assert_eq!(health.observe(true, false, true), Action::Exit);
    }

    #[test]
    fn forwarding_requires_system_explorer_not_just_matching_name() {
        assert!(system_explorer(r"C:\WINDOWS\Explorer.EXE", r"C:\Windows"));
        assert!(!system_explorer(r"C:\Other\explorer.exe", r"C:\Windows"));
        assert!(!system_explorer(r"C:\Windows\tray-bridge.exe", r"C:\Windows"));
        assert!(!system_explorer(r"\explorer.exe", ""));
    }
}
