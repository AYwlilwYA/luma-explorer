use crate::transfer_report::{Outcome, Report};
use std::{
    fs::File,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::{CloudFilters::*, FileSystem::*},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    remote: bool,
    pinned: bool,
    synced: bool,
}

pub fn classify(attrs: u32, tag: u32) -> Option<Status> {
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 || tag == 0 {
        return None;
    }
    let flags = unsafe { CfGetPlaceholderStateFromAttributeTag(attrs, tag) };
    if flags == CF_PLACEHOLDER_STATE_INVALID
        || !flags.contains(CF_PLACEHOLDER_STATE_PLACEHOLDER)
        || flags.contains(CF_PLACEHOLDER_STATE_SYNC_ROOT)
    {
        return None;
    }
    Some(Status {
        remote: attrs
            & (FILE_ATTRIBUTE_OFFLINE.0
                | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0)
            != 0
            || flags.contains(CF_PLACEHOLDER_STATE_PARTIAL),
        pinned: attrs & FILE_ATTRIBUTE_PINNED.0 != 0,
        synced: flags.contains(CF_PLACEHOLDER_STATE_IN_SYNC),
    })
}
impl Status {
    pub fn label(self) -> &'static str {
        match (self.synced, self.pinned, self.remote) {
            (false, _, _) => "尚未同步",
            (true, true, true) => "等待下载",
            (true, true, false) => "始终保留在本机",
            (true, false, true) => "联机可用",
            (true, false, false) => "本机可用",
        }
    }
    pub fn remote(self) -> bool {
        self.remote
    }
    fn allowed(self, keep: bool) -> bool {
        if keep {
            !self.pinned
        } else {
            self.synced && (self.pinned || !self.remote)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Keep,
    Release,
    Download,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Keep => "始终保留在此设备上",
            Self::Release => "释放空间",
            Self::Download => "立即下载",
        }
    }
}
#[derive(Debug)]
pub struct Task {
    pub action: Action,
    total: usize,
    finished: AtomicUsize,
    cancelled: AtomicBool,
    waiting: AtomicBool,
}
impl Task {
    pub fn new(action: Action, total: usize) -> Arc<Self> {
        Arc::new(Self {
            action,
            total,
            finished: AtomicUsize::new(0),
            cancelled: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
        })
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn progress(&self) -> String {
        let verb = if self.cancelled() {
            "正在取消"
        } else {
            "取消"
        };
        let hint = if self.waiting.load(Ordering::Relaxed) && !self.cancelled() {
            " · 等待云盘响应"
        } else {
            ""
        };
        format!(
            "{verb}{} · {}/{}{hint}",
            self.action.label(),
            self.finished.load(Ordering::Relaxed),
            self.total
        )
    }
}
#[derive(Debug, Default)]
pub struct Active(pub Weak<Task>);
impl Drop for Active {
    fn drop(&mut self) {
        if let Some(t) = self.0.upgrade() {
            t.cancel();
        }
    }
}

pub fn options(rows: &[crate::state::FileRow], selected: &[String]) -> (bool, bool, bool) {
    let mut targets: std::collections::HashSet<_> =
        selected.iter().map(std::ffi::OsStr::new).collect();
    if targets.is_empty() {
        return (false, false, false);
    }
    let (mut keep, mut release, mut download, mut synced) = (false, false, false, true);
    for row in rows {
        if !targets.remove(row.full_path.as_os_str()) {
            continue;
        }
        let Some(s) = row
            .cloud
            .filter(|_| !row.is_dir && row.full_path.is_absolute())
        else {
            return (false, false, false);
        };
        keep |= s.allowed(true);
        release |= s.allowed(false);
        download |= s.remote;
        synced &= s.synced;
        if targets.is_empty() {
            return (keep, release && synced, download && synced);
        }
    }
    (false, false, false)
}

fn failure(stage: &str, e: windows::core::Error) -> &'static str {
    let code = e.code().0 as u32;
    tracing::debug!(target:"luma_files::cloud",stage,code,"云文件请求失败");
    match code {
        0x80070002 | 0x80070003 => "文件已移动，请刷新",
        0x80070070 => "本地磁盘空间不足",
        0x800703e3 => "下载已取消",
        0x80070005 => "没有修改云文件的权限",
        0x80070020 => "文件正在使用，请关闭后重试",
        0x8007016a => "请先启动云盘同步应用",
        0x80070179 => "文件尚未同步，请稍后重试",
        0x80070184 => "云盘网络不可用",
        0x800701aa => "云盘响应超时，请检查同步应用",
        _ => "请检查同步应用和文件权限",
    }
}
fn read_status(handle: HANDLE) -> Result<(Status, CF_PIN_STATE), &'static str> {
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileAttributeTagInfo,
            std::ptr::from_mut(&mut info).cast(),
            size_of_val(&info) as u32,
        )
    }
    .map_err(|e| failure("attributes", e))?;
    if info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        return Err("不支持批量更改目录内容");
    }
    let mut status = classify(info.FileAttributes, info.ReparseTag).ok_or("目标不是云文件")?;
    // 预留文件标识尾部空间，按 8 字节对齐。
    let mut buf = [0u64; 520];
    unsafe {
        CfGetPlaceholderInfo(
            handle,
            CF_PLACEHOLDER_INFO_BASIC,
            buf.as_mut_ptr().cast(),
            size_of_val(&buf) as u32,
            None,
        )
    }
    .map_err(|e| failure("info", e))?;
    let basic = unsafe { &*buf.as_ptr().cast::<CF_PLACEHOLDER_BASIC_INFO>() };
    if basic.PinState == CF_PIN_STATE_EXCLUDED {
        return Err("同步应用已排除此文件");
    }
    status.synced = basic.InSyncState == CF_IN_SYNC_STATE_IN_SYNC;
    status.pinned = basic.PinState == CF_PIN_STATE_PINNED;
    Ok((status, basic.PinState))
}
// 异步下载只改变内容可用性，保留同步应用的长期固定策略。
fn hydrate(handle: HANDLE, task: &Task) -> windows::core::Result<()> {
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_IO_PENDING, WAIT_TIMEOUT},
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Threading::{CreateEventW, WaitForSingleObject},
        },
    };
    let event = unsafe { CreateEventW(None, true, false, None) }?;
    let mut ov = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    let mut result =
        unsafe { CfHydratePlaceholder(handle, 0, -1, CF_HYDRATE_FLAG_NONE, Some(&mut ov)) };
    if result
        .as_ref()
        .is_err_and(|e| e.code() == ERROR_IO_PENDING.to_hresult())
    {
        let start = std::time::Instant::now();
        while unsafe { WaitForSingleObject(event, 150) } == WAIT_TIMEOUT {
            if start.elapsed().as_secs() >= 15 && !task.waiting.swap(true, Ordering::Relaxed) {
                tracing::debug!(target:"luma_files::cloud","下载仍在等待同步应用");
            }
            if task.cancelled() {
                unsafe {
                    let _ = CancelIoEx(handle, Some(&ov));
                }
                break;
            }
        }
        // 即使请求取消，也要等内核不再使用 OVERLAPPED。
        let mut bytes = 0;
        result = unsafe { GetOverlappedResult(handle, &ov, &mut bytes, true) };
        task.waiting.store(false, Ordering::Relaxed);
    }
    unsafe {
        let _ = CloseHandle(event);
    }
    result
}

fn released(status: Status, info: &CF_PLACEHOLDER_STANDARD_INFO) -> bool {
    status.remote
        && status.synced
        && !status.pinned
        && info.PinState == CF_PIN_STATE_UNPINNED
        && info.InSyncState == CF_IN_SYNC_STATE_IN_SYNC
        && info.OnDiskDataSize == 0
        && info.ModifiedDataSize == 0
}

fn release_feedback(handle: HANDLE, status: Status) -> Outcome {
    // 部分下载的文件也可能标记为联机可用，需要核实实际驻留数据。
    let mut buf = [0u64; 528];
    let result = unsafe {
        CfGetPlaceholderInfo(
            handle,
            CF_PLACEHOLDER_INFO_STANDARD,
            buf.as_mut_ptr().cast(),
            size_of_val(&buf) as u32,
            None,
        )
    };
    match result {
        Ok(()) if released(status, unsafe { &*buf.as_ptr().cast() }) => return Outcome::Complete,
        Err(e) => {
            failure("release_check", e);
        }
        _ => {}
    }
    Outcome::CloudWaiting("已取消固定，等待云盘释放本地数据")
}

fn finish_keep(handle: HANDLE, status: Status, task: &Task) -> Outcome {
    if !status.synced {
        return Outcome::CloudWaiting("已设置保留，等待文件同步后下载");
    }
    if !status.remote {
        return Outcome::Complete;
    }
    // 固定仅表达保留意愿。继续用同一个句柄取回内容，取消不撤销已确认的策略。
    let cancelled = Outcome::CloudWaiting("已设置保留，本次下载已取消，云盘仍可继续同步");
    if task.cancelled() {
        return cancelled;
    }
    let result = hydrate(handle, task).map_err(|err| {
        let code = err.code().0 as u32;
        failure("keep_download", err);
        code
    });
    let Ok((after, pin)) = read_status(handle) else {
        return Outcome::CloudWaiting("已设置保留，无法确认本地状态，请刷新");
    };
    if pin != CF_PIN_STATE_PINNED {
        return Outcome::CloudWaiting("同步应用更改了保留策略，请刷新核对");
    }
    if after.synced && !after.remote {
        return Outcome::Complete;
    }
    if task.cancelled() {
        return cancelled;
    }
    Outcome::CloudWaiting(match result {
        Err(0x8007016a) => "已设置保留，请启动云盘同步应用后继续下载",
        Err(0x80070070) => "已设置保留，本地磁盘空间不足，请腾出空间后下载",
        Err(0x80070184) => "已设置保留，请在联网后继续下载",
        Err(_) => "已设置保留，下载未完成，请检查云盘后重试“立即下载”",
        Ok(()) => "已设置保留，等待云盘确认本地状态",
    })
}

#[cfg(test)]
fn apply(path: &Path, task: &Task) -> Result<Outcome, &'static str> {
    apply_observed(path, task, |_| {})
}

fn apply_observed(path: &Path, task: &Task, observed: impl FnOnce(Status)) -> Result<Outcome, &'static str> {
    let keep = task.action == Action::Keep;
    let download = task.action == Action::Download;
    if !path.is_absolute() {
        return Err("请选择实际云文件");
    }
    let _metadata = file_engine::PlaceholderMetadata::expose();
    let f = File::options()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(
            (FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL).0
                | if download || keep { FILE_FLAG_OVERLAPPED.0 } else { 0 },
        )
        .open(path)
        .map_err(|e| {
            failure(
                "open",
                windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(
                    e.raw_os_error().unwrap_or(1) as u32,
                )),
            )
        })?;
    let handle = HANDLE(f.as_raw_handle());
    let result = apply_handle(handle, task);
    // 从原句柄回读，失败或中止时也可能已经改变保留策略。
    if let Ok((status, _)) = read_status(handle) {
        observed(status);
    }
    result
}

fn apply_handle(handle: HANDLE, task: &Task) -> Result<Outcome, &'static str> {
    let keep = task.action == Action::Keep;
    let download = task.action == Action::Download;
    let (before, old_pin) = read_status(handle)?;
    if task.cancelled() {
        return Ok(Outcome::Stopped);
    }
    if download {
        if !before.synced {
            return Err("尚未同步，无法下载");
        }
        if !before.remote {
            return Ok(Outcome::Skipped);
        }
        if let Err(e) = hydrate(handle, task) {
            return if task.cancelled() {
                Ok(Outcome::Stopped)
            } else {
                Err(failure("hydrate", e))
            };
        }
        let (after, pin) = read_status(handle).map_err(|_| "下载已返回，无法确认本地状态")?;
        if old_pin != pin {
            return Ok(Outcome::CloudWaiting("同步应用更改了保留策略，请刷新核对"));
        }
        return Ok(if !after.remote && after.synced {
            Outcome::Complete
        } else {
            Outcome::CloudWaiting("下载已提交，请等待云盘更新本地状态")
        });
    }
    if !keep && !before.synced {
        return Err("尚未同步，不能释放空间");
    }
    if !before.allowed(keep) {
        return Ok(Outcome::Skipped);
    }
    let intent = if keep {
        CF_PIN_STATE_PINNED
    } else {
        CF_PIN_STATE_UNPINNED
    };
    unsafe { CfSetPinState(handle, intent, CF_SET_PIN_FLAG_NONE, None) }
        .map_err(|e| failure("set", e))?;
    let (after, pin) = read_status(handle).map_err(|_| "已提交，但无法确认状态，请刷新")?;
    if pin != intent {
        return Err("同步应用未确认设置，请刷新");
    }
    Ok(if keep {
        finish_keep(handle, after, task)
    } else {
        release_feedback(handle, after)
    })
}

pub type Updates = std::collections::HashMap<PathBuf, Status>;

pub fn perform(paths: Vec<PathBuf>, task: &Task, mut publish: impl FnMut(Updates)) -> Arc<Report> {
    let mut updates = Updates::new();
    let mut sent = std::time::Instant::now();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut outcomes = Vec::with_capacity(paths.len());
    let mut first = None;
    for path in &paths {
        if task.cancelled() {
            break;
        }
        let outcome = apply_observed(path, task, |status| {
            updates.insert(path.clone(), status);
        }).unwrap_or_else(|msg| {
            first.get_or_insert(msg);
            Outcome::CloudError(msg)
        });
        outcomes.push(outcome);
        task.finished.store(outcomes.len(), Ordering::Relaxed);
        if !updates.is_empty() && sent.elapsed() >= std::time::Duration::from_millis(350) {
            publish(std::mem::take(&mut updates));
            sent = std::time::Instant::now();
        }
    }
    if !updates.is_empty() { publish(updates); }
    let destination = match task.action {
        Action::Keep => "云盘保留策略",
        Action::Release => "云盘同步应用",
        Action::Download => "当前设备（不更改保留策略）",
    };
    tracing::debug!(target:"luma_files::cloud",action=?task.action,processed=outcomes.len(),total=paths.len(),"云文件回读");
    let reason = if task.cancelled() {
        Some("已请求取消，已完成的操作仍然保留".into())
    } else {
        first.map(String::from)
    };
    Arc::new(Report::new(
        NEXT.fetch_add(1, Ordering::Relaxed),
        task.action.label(),
        destination.into(),
        Arc::new(paths),
        outcomes,
        reason,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_needs_confirmed_empty_residency() {
        let status = Status {
            remote: true,
            synced: true,
            pinned: false,
        };
        let mut info = CF_PLACEHOLDER_STANDARD_INFO {
            PinState: CF_PIN_STATE_UNPINNED,
            InSyncState: CF_IN_SYNC_STATE_IN_SYNC,
            ..Default::default()
        };
        assert!(released(status, &info));
        assert!(!released(
            Status {
                remote: false,
                ..status
            },
            &info
        ));
        info.OnDiskDataSize = 1;
        assert!(!released(status, &info));
        info.OnDiskDataSize = 0;
        info.ModifiedDataSize = 1;
        assert!(!released(status, &info));
        info.ModifiedDataSize = 0;
        info.PinState = CF_PIN_STATE_PINNED;
        assert!(!released(status, &info));
    }
    #[test]
    fn reject_non_cloud() {
        for tag in [0, 0xa0000003, 0xa000000c] {
            assert_eq!(classify(0x80400, tag), None);
        }
        assert_eq!(classify(0x1000, 0x9000001a), None);
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            apply(&exe, &Task::new(Action::Keep, 1)),
            Err("目标不是云文件")
        );
        assert_eq!(
            apply(&exe, &Task::new(Action::Release, 1)),
            Err("目标不是云文件")
        );
    }
    #[test]
    fn closing_window_cancels_remaining_items() {
        let task = Task::new(Action::Download, 2);
        let owner = Active(Arc::downgrade(&task));
        drop(owner);
        assert!(task.cancelled());
        let report = perform(vec![PathBuf::from("first"), PathBuf::from("second")], &task, |_| panic!("unstarted items must not publish"));
        assert!(report.outcomes.is_empty());
        assert!(report.summary.contains("未开始 2"));
    }
    #[test]
    fn states() {
        let local = Status {
            remote: false,
            pinned: false,
            synced: true,
        };
        assert!(local.allowed(true) && local.allowed(false));
        assert!(
            !Status {
                synced: false,
                ..local
            }
            .allowed(false)
        );
        assert!(
            !Status {
                remote: true,
                ..local
            }
            .allowed(false)
        );
        let downloading = Status {
            remote: true,
            pinned: true,
            ..local
        };
        assert_eq!(downloading.label(), "等待下载");
        assert!(!downloading.allowed(true) && downloading.allowed(false));
        let online = classify(0x400400, 0x9000001a).unwrap();
        assert!(online.remote() && online.allowed(true));
    }
}
#[test]
#[ignore = "仅隔离客机临时 NTFS 同步目录"]
fn cloud_guest_roundtrip() {
    use windows::core::{HSTRING, w};
    let dir = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap());
    let pid = std::env::var("LUMA_CLOUD_VM")
        .unwrap()
        .parse::<u32>()
        .unwrap();
    assert_eq!(dir, PathBuf::from(format!(r"C:\cloud-{pid}")));
    let dir = dir.join("cf-lab");
    std::fs::create_dir(&dir).unwrap();
    struct Root(HSTRING);
    impl Drop for Root {
        fn drop(&mut self) {
            unsafe { CfUnregisterSyncRoot(&self.0) }.unwrap();
        }
    }
    let name = HSTRING::from(dir.as_os_str());
    let reg = CF_SYNC_REGISTRATION {
        StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
        ProviderName: w!("Luma isolated lab"),
        ProviderVersion: w!("1.0"),
        ..Default::default()
    };
    let mut policy = CF_SYNC_POLICIES {
        StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
        ..Default::default()
    };
    policy.Population.Primary = CF_POPULATION_POLICY_ALWAYS_FULL;
    policy.Hydration.Primary = CF_HYDRATION_POLICY_PARTIAL;
    unsafe { CfRegisterSyncRoot(&name, &reg, &policy, CF_REGISTER_FLAG_NONE) }.unwrap();
    let root = Root(name);
    let identity = [1u8, 2, 3, 4];
    let mut sample = CF_PLACEHOLDER_CREATE_INFO {
        RelativeFileName: w!("online.txt"),
        FileIdentity: identity.as_ptr().cast(),
        FileIdentityLength: 4,
        Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
        ..Default::default()
    };
    sample.FsMetadata.BasicInfo.FileAttributes = FILE_ATTRIBUTE_NORMAL.0;
    sample.FsMetadata.FileSize = 8192;
    unsafe {
        CfCreatePlaceholders(
            &root.0,
            std::slice::from_mut(&mut sample),
            CF_CREATE_FLAG_NONE,
            None,
        )
    }
    .unwrap();
    sample.Result.ok().unwrap();
    let path = dir.join("online.txt");
    let browser = file_engine::Browser::start().unwrap();
    let observe = || {
        let timeout = std::time::Duration::from_secs(5);
        let location = browser
            .resolve_location(file_engine::Locator::Path(dir.clone()))
            .unwrap()
            .wait(timeout)
            .unwrap()
            .unwrap();
        let page = browser
            .list_entries(1, location, Default::default(), None, 10)
            .unwrap()
            .wait(timeout)
            .unwrap()
            .unwrap();
        let row = page
            .entries
            .iter()
            .find(|r| r.display_name == "online.txt")
            .unwrap();
        println!(
            "browser attrs={:x} tag={:x}",
            row.attributes, row.reparse_tag
        );
        let from_page = classify(row.attributes, row.reparse_tag);
        let _metadata = file_engine::PlaceholderMetadata::expose();
        let mut data = WIN32_FIND_DATAW::default();
        let find =
            unsafe { FindFirstFileW(&HSTRING::from(dir.join("*.txt").as_os_str()), &mut data) }
                .unwrap();
        unsafe { FindClose(find) }.unwrap();
        let state = classify(data.dwFileAttributes, data.dwReserved0);
        println!(
            "attrs={:x} tag={:x} state={state:?}",
            data.dwFileAttributes, data.dwReserved0
        );
        assert_eq!(state, from_page);
        state.unwrap()
    };
    assert!(observe().allowed(true));
    let t = Task::new(Action::Download, 1);
    let download = apply(&path, &t);
    println!("disconnected download={download:?}");
    assert!(download.is_err());
    assert!(observe().allowed(true));
    let offline_keep = apply(&path, &Task::new(Action::Keep, 1));
    println!("offline_keep={offline_keep:?}");
    assert!(matches!(offline_keep, Ok(Outcome::CloudWaiting(reason)) if reason.contains("启动云盘")));
    assert!(observe().allowed(false));
    assert!(matches!(
        apply(&path, &Task::new(Action::Release, 1)),
        Ok(Outcome::Complete)
    ));
    assert!(observe().allowed(true));

    // 本地受控提供程序。取消第一笔取数，第二笔交付可核对的固定内容。
    static FETCHES: AtomicUsize = AtomicUsize::new(0);
    static SENT: AtomicBool = AtomicBool::new(false);
    const DATA: [u8; 8192] = [0x6d; 8192];
    unsafe extern "system" fn fetch(cb: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
        if cb.is_null() {
            return;
        }
        if FETCHES.fetch_add(1, Ordering::SeqCst) == 0 {
            return;
        }
        let info = CF_OPERATION_INFO {
            StructSize: size_of::<CF_OPERATION_INFO>() as u32,
            Type: CF_OPERATION_TYPE_TRANSFER_DATA,
            ConnectionKey: unsafe { (*cb).ConnectionKey },
            TransferKey: unsafe { (*cb).TransferKey },
            ..Default::default()
        };
        let mut params = CF_OPERATION_PARAMETERS {
            ParamSize: (std::mem::offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
                + size_of::<CF_OPERATION_PARAMETERS_0_0>()) as u32,
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                TransferData: CF_OPERATION_PARAMETERS_0_0 {
                    Buffer: DATA.as_ptr().cast(),
                    Length: DATA.len() as i64,
                    ..Default::default()
                },
            },
        };
        SENT.store(
            unsafe { CfExecute(&info, &mut params) }.is_ok(),
            Ordering::SeqCst,
        );
    }
    struct Connection(CF_CONNECTION_KEY);
    impl Drop for Connection {
        fn drop(&mut self) {
            unsafe {
                let _ = CfDisconnectSyncRoot(self.0);
            }
        }
    }
    let table = [
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_FETCH_DATA,
            Callback: Some(fetch),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NONE,
            Callback: None,
        },
    ];
    let _connection = Connection(
        unsafe { CfConnectSyncRoot(&root.0, table.as_ptr(), None, CF_CONNECT_FLAG_NONE) }.unwrap(),
    );
    let task = Task::new(Action::Download, 1);
    let cancel = task.clone();
    let watcher = std::thread::spawn(move || {
        for _ in 0..200 {
            if FETCHES.load(Ordering::SeqCst) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        cancel.cancel();
    });
    let interrupted = apply(&path, &task);
    watcher.join().unwrap();
    println!(
        "cancel={interrupted:?} requests={}",
        FETCHES.load(Ordering::SeqCst)
    );
    assert_eq!(interrupted, Ok(Outcome::Stopped));
    assert_eq!(FETCHES.load(Ordering::SeqCst), 1);
    assert!(observe().remote());
    let result = apply(&path, &Task::new(Action::Download, 1));
    println!(
        "retry={result:?} requests={}",
        FETCHES.load(Ordering::SeqCst)
    );
    assert_eq!(result, Ok(Outcome::Complete));
    assert!(SENT.load(Ordering::SeqCst));
    let state = observe();
    assert!(!state.remote() && !state.pinned && state.synced);
    assert!(std::fs::read(&path).unwrap().as_slice() == DATA);

    // 单次“保留”必须能在仅响应取数请求的提供程序上落地，不能靠测试读取触发。
    let id = [5u8, 6, 7, 8];
    let mut keep = CF_PLACEHOLDER_CREATE_INFO {
        RelativeFileName: w!("keep.bin"),
        FsMetadata: sample.FsMetadata,
        FileIdentity: id.as_ptr().cast(),
        FileIdentityLength: 4,
        Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
        ..Default::default()
    };
    unsafe {
        CfCreatePlaceholders(&root.0, std::slice::from_mut(&mut keep), CF_CREATE_FLAG_NONE, None)
    }.unwrap();
    keep.Result.ok().unwrap();
    let keep_path = dir.join("keep.bin");
    let previous = FETCHES.load(Ordering::SeqCst);
    SENT.store(false, Ordering::SeqCst);
    let mut updates = Updates::new();
    let report = perform(vec![keep_path.clone()], &Task::new(Action::Keep, 1), |batch| updates.extend(batch));
    assert_eq!(report.outcomes, vec![Outcome::Complete]);
    assert_eq!(updates.len(), 1);
    let returned = updates[&keep_path];
    assert!(returned.synced && returned.pinned && !returned.remote());
    let result = report.outcomes[0];
    let count = FETCHES.load(Ordering::SeqCst);
    println!("keep={result:?} fetch_delta={} reported_local=true", count - previous);
    assert!(count > previous && SENT.load(Ordering::SeqCst));
    assert_eq!(apply(&keep_path, &Task::new(Action::Keep, 1)), Ok(Outcome::Skipped));
    assert_eq!(std::fs::read(&keep_path).unwrap().as_slice(), DATA);
    assert_eq!(FETCHES.load(Ordering::SeqCst), count);
}
