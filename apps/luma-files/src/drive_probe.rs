use super::{Browser, PaneId, WorkerEvent, emit, resolve_drive_info};
use crate::state::LumaFilesState;
use std::{
    collections::HashMap,
    io::{Read, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

type Info = (String, String, String, f32);
const FLAG: &str = "--luma-network-volume";
const DEADLINE: Duration = Duration::from_secs(4);
const MAX_REPLY: usize = 3072;

fn root_is_remote(ch: char) -> bool {
    Browser::is_share_path(Path::new(&format!("{ch}:\\")))
}

// 磁盘提供程序可能卡在 Shell 或文件系统调用中。只向探测进程传单个盘符。
pub(crate) fn helper_exit() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != FLAG {
        return None;
    }
    let Some(arg) = args.next() else {
        return Some(2);
    };
    let Some(&[letter]) = arg.to_str().map(str::as_bytes) else {
        return Some(2);
    };
    if !letter.is_ascii_uppercase() || args.next().is_some() {
        return Some(2);
    }
    let ch = char::from(letter);
    if !root_is_remote(ch) {
        return Some(2);
    }
    if std::thread::Builder::new()
        .spawn(|| {
            std::thread::sleep(DEADLINE + Duration::from_secs(1));
            std::process::exit(4);
        })
        .is_err()
    {
        return Some(3);
    }
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let info = resolve_drive_info(ch);
    if com {
        unsafe { CoUninitialize() }
    }
    let Ok(reply) = serde_json::to_vec(&info) else {
        return Some(3);
    };
    let mut out = std::io::stdout().lock();
    Some(
        if reply.len() <= MAX_REPLY && out.write_all(&reply).and_then(|_| out.flush()).is_ok() {
            0
        } else {
            3
        },
    )
}

fn request(cmd: &mut Command, limit: Duration) -> Result<Info, &'static str> {
    use windows::Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            Pipes::PeekNamedPipe,
            Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
        },
    };
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "spawn")?;
    let waited =
        unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), limit.as_millis() as u32) };
    if waited != WAIT_OBJECT_0 {
        let _ = child.kill();
        return Err(if waited == WAIT_TIMEOUT {
            "timeout"
        } else {
            "wait"
        });
    }
    if !child.wait().is_ok_and(|s| s.success()) {
        return Err("probe");
    }
    // 只读已到达的短报文，不等第三方 Shell 组件释放继承的句柄。
    let mut pipe = child.stdout.take().ok_or("pipe")?;
    let mut n = 0;
    unsafe {
        PeekNamedPipe(
            HANDLE(pipe.as_raw_handle()),
            None,
            0,
            None,
            Some(&mut n),
            None,
        )
    }
    .map_err(|_| "pipe")?;
    if !(1..=MAX_REPLY).contains(&(n as usize)) {
        return Err("length");
    }
    let mut bytes = vec![0; n as usize];
    pipe.read_exact(&mut bytes).map_err(|_| "read")?;
    serde_json::from_slice(&bytes).map_err(|_| "json")
}

fn probe(ch: char) -> Result<Info, &'static str> {
    let path = std::env::current_exe().map_err(|_| "exe")?;
    request(Command::new(path).arg(FLAG).arg(ch.to_string()), DEADLINE)
}

fn display(ch: char, result: Result<Info, &'static str>) -> Info {
    let kind = "网络驱动器".to_owned();
    let fallback = || format!("网络驱动器 ({ch}:)");
    match result {
        Ok((label, _, hint, ratio)) if hint != "—" && (0.0..=1.).contains(&ratio) => {
            (label, kind, hint, ratio)
        }
        Ok((label, _, _, _)) => (label, kind, "容量不可用 · F5 重试".into(), -1.),
        Err("timeout") => (fallback(), kind, "查询超时 · F5 重试".into(), -1.),
        Err(_) => (fallback(), kind, "查询失败 · F5 重试".into(), -1.),
    }
}

pub(super) fn initial(ch: char, deferred: &mut Vec<char>) -> Info {
    let root = format!("{ch}:\\");
    if Browser::is_share_path(Path::new(&root)) {
        deferred.push(ch);
        return (
            format!("网络驱动器 ({ch}:)"),
            "网络驱动器".into(),
            "正在查询容量…".into(),
            -1.,
        );
    }
    let mut info = resolve_drive_info(ch);
    match unsafe {
        windows::Win32::Storage::FileSystem::GetDriveTypeW(&windows::core::HSTRING::from(root))
    } {
        2 => info.1 = "可移动磁盘".into(),
        4 => info.1 = "网络驱动器".into(),
        5 => info.1 = "光驱".into(),
        _ => {}
    }
    info
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveTarget {
    Sidebar(u64),
    Pane(u64, PaneId, u64),
}

impl DriveTarget {
    fn same_view(self, other: Self) -> bool {
        match (self, other) {
            (Self::Sidebar(_), Self::Sidebar(_)) => true,
            (Self::Pane(a, p, _), Self::Pane(b, q, _)) => a == b && p == q,
            _ => false,
        }
    }

    pub(crate) fn apply(self, state: &mut LumaFilesState, ch: char, info: &Info) {
        let root = format!("{ch}:\\");
        match self {
            Self::Sidebar(generation) if generation == state.sidebar_generation => {
                if let Some(d) = state.sidebar_drives.iter_mut().find(|d| d.path == root) {
                    d.label.clone_from(&info.0);
                    d.free_hint.clone_from(&info.2);
                    d.used_ratio = info.3.max(0.);
                }
            }
            Self::Pane(tab, pane, req) => {
                let idx = if tab == 0 {
                    Some(state.active_tab_idx)
                } else {
                    state.tabs.iter().position(|t| t.id == tab)
                };
                let Some(t) = idx.and_then(|i| state.tabs.get_mut(i)) else {
                    return;
                };
                let p = t.pane_mut(pane);
                if p.current_path != "shell:ThisPc" || (req != 0 && req != p.active_request_id) {
                    return;
                }
                if let Some(row) = p
                    .entries
                    .iter_mut()
                    .find(|r| r.id == root && r.is_dir && r.file_type == "网络驱动器")
                {
                    row.name.clone_from(&info.0);
                    row.file_type.clone_from(&info.1);
                    row.size_display.clone_from(&info.2);
                    row.drive_used_ratio = (info.3 >= 0.).then_some(info.3);
                }
            }
            _ => {}
        }
    }
}

// 每个盘符只排一次。探测期间刷新时，下一轮只保留每个视图最新的请求。
#[derive(Clone)]
pub(super) struct Queue {
    pending: Arc<Mutex<HashMap<char, Vec<DriveTarget>>>>,
    tx: mpsc::Sender<char>,
}

impl Queue {
    pub(super) fn new(events: Arc<Mutex<Vec<WorkerEvent>>>, hwnd: isize) -> Self {
        let (tx, rx) = mpsc::channel::<char>();
        let rx = Arc::new(Mutex::new(rx));
        let q = Self {
            pending: Default::default(),
            tx,
        };
        for i in 0..3 {
            let (rx, pending, events) = (rx.clone(), q.pending.clone(), events.clone());
            let result = std::thread::Builder::new()
                .name(format!("luma-drive-{i}"))
                .spawn(move || run(rx, pending, events, hwnd));
            if result.is_err() {
                tracing::warn!("drive_probe_unavailable");
            }
        }
        q
    }

    pub(super) fn submit(&self, letters: Vec<char>, target: DriveTarget) {
        let mut jobs = self.pending.lock().unwrap();
        for ch in letters {
            if let Some(list) = jobs.get_mut(&ch) {
                list.retain(|old| !old.same_view(target));
                list.push(target);
            } else if self.tx.send(ch).is_ok() {
                jobs.insert(ch, vec![target]);
            }
        }
    }
}

fn run(
    rx: Arc<Mutex<mpsc::Receiver<char>>>,
    pending: Arc<Mutex<HashMap<char, Vec<DriveTarget>>>>,
    events: Arc<Mutex<Vec<WorkerEvent>>>,
    hwnd: isize,
) {
    loop {
        let Ok(ch) = rx.lock().unwrap().recv() else {
            break;
        };
        loop {
            let targets = std::mem::take(pending.lock().unwrap().get_mut(&ch).unwrap());
            let start = std::time::Instant::now();
            if root_is_remote(ch) {
                let result = probe(ch);
                let status = result.as_ref().err().copied().unwrap_or("ok");
                tracing::debug!(target:"luma_files::network",status,elapsed_ms=start.elapsed().as_millis() as u64,"共享盘信息探测结束");
                if root_is_remote(ch) {
                    let info = display(ch, result);
                    emit(
                        &events,
                        hwnd,
                        WorkerEvent::NetworkDrive { ch, targets, info },
                    );
                }
            }
            let mut jobs = pending.lock().unwrap();
            if jobs[&ch].is_empty() {
                jobs.remove(&ch);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_capacity_is_not_an_empty_disk() {
        for result in [
            Err("timeout"),
            Err("probe"),
            Ok(("Share".into(), String::new(), "—".into(), 0.)),
        ] {
            let (_, _, hint, ratio) = display('Q', result);
            assert!(hint.contains("F5") && ratio < 0.);
        }
        assert_eq!(
            display(
                'Q',
                Ok(("Share".into(), String::new(), "100 / 100".into(), 0.))
            )
            .3,
            0.
        );
    }
    #[test]
    #[ignore = "guest only"]
    fn sleeping_probe() {
        std::thread::sleep(Duration::from_secs(10));
    }
    #[test]
    fn stalled_probe_releases_slot() {
        let start = std::time::Instant::now();
        let path = std::env::current_exe().unwrap();
        assert_eq!(
            request(
                Command::new(path).args(["--ignored", "drive_probe::tests::sleeping_probe"]),
                Duration::from_millis(400)
            ),
            Err("timeout")
        );
        assert!(start.elapsed() < Duration::from_secs(4));
    }
    #[test]
    fn repeated_refresh_keeps_only_latest_per_pane() {
        let (tx, rx) = mpsc::channel();
        let q = Queue {
            pending: Default::default(),
            tx,
        };
        for n in 1..=100 {
            q.submit(vec!['Q'], DriveTarget::Sidebar(n));
            q.submit(vec!['Q'], DriveTarget::Pane(1, PaneId::Left, n));
        }
        q.submit(vec!['R', 'Q'], DriveTarget::Pane(1, PaneId::Right, 1));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), vec!['Q', 'R']);
        assert_eq!(
            q.pending.lock().unwrap()[&'Q'],
            vec![
                DriveTarget::Sidebar(100),
                DriveTarget::Pane(1, PaneId::Left, 100),
                DriveTarget::Pane(1, PaneId::Right, 1)
            ]
        );
    }
}
