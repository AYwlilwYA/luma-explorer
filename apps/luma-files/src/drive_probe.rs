use super::{Browser, PaneId, WorkerEvent, emit, resolve_drive_info};
use crate::state::LumaFilesState;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, mpsc},
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

type Info = (String, String, String, f32);

pub(super) fn initial(ch: char, deferred: &mut Vec<char>) -> Info {
    let root = format!("{ch}:\\");
    if Browser::is_share_path(Path::new(&root)) {
        deferred.push(ch);
        return (
            format!("网络驱动器 ({ch}:)"),
            "网络驱动器".into(),
            "—".into(),
            0.,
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
                    d.used_ratio = info.3;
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
                    .find(|r| r.id == root && r.drive_used_ratio.is_some())
                {
                    row.name.clone_from(&info.0);
                    row.file_type.clone_from(&info.1);
                    row.size_display.clone_from(&info.2);
                    row.drive_used_ratio = Some(info.3);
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
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    loop {
        let Ok(ch) = rx.lock().unwrap().recv() else {
            break;
        };
        loop {
            let targets = std::mem::take(pending.lock().unwrap().get_mut(&ch).unwrap());
            let start = std::time::Instant::now();
            let root = format!("{ch}:\\");
            if Browser::is_share_path(Path::new(&root)) {
                let mut info = resolve_drive_info(ch);
                if Browser::is_share_path(Path::new(&root)) {
                    info.1 = "网络驱动器".into();
                    emit(
                        &events,
                        hwnd,
                        WorkerEvent::NetworkDrive { ch, targets, info },
                    );
                }
            }
            tracing::debug!(target:"luma_files::network",elapsed_ms=start.elapsed().as_millis() as u64,"共享盘信息探测结束");
            let mut jobs = pending.lock().unwrap();
            if jobs[&ch].is_empty() {
                jobs.remove(&ch);
                break;
            }
        }
    }
    if com {
        unsafe { CoUninitialize() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
