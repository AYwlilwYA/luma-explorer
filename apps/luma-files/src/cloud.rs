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
enum Retention {
    Default,
    Keep,
    Unpinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub directory: bool,
    remote: bool,
    retention: Retention,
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
        directory: attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
        remote: attrs
            & (FILE_ATTRIBUTE_OFFLINE.0
                | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0)
            != 0
            || flags.contains(CF_PLACEHOLDER_STATE_PARTIAL),
        retention: match attrs & (FILE_ATTRIBUTE_PINNED.0 | FILE_ATTRIBUTE_UNPINNED.0) {
            v if v == FILE_ATTRIBUTE_PINNED.0 => Retention::Keep,
            v if v == FILE_ATTRIBUTE_UNPINNED.0 => Retention::Unpinned,
            _ => Retention::Default,
        },
        synced: flags.contains(CF_PLACEHOLDER_STATE_IN_SYNC),
    })
}
impl Status {
    fn pinned(self) -> bool {
        self.retention == Retention::Keep
    }

    pub fn label(self) -> &'static str {
        if self.directory {
            // 目录策略无法证明子文件已下载或已释放。
            return match (self.synced, self.retention) {
                (false, _) => "文件夹尚未同步",
                (true, Retention::Keep) => "已设置文件夹保留",
                (true, Retention::Unpinned) => "文件夹未固定",
                (true, Retention::Default) => "云文件夹",
            };
        }
        match (self.synced, self.pinned(), self.remote) {
            (false, _, _) => "尚未同步",
            (true, true, true) => "等待下载",
            (true, true, false) => "始终保留在本机",
            (true, false, true) => "联机可用",
            (true, false, false) => "本机可用",
        }
    }
    pub fn icon(self) -> luma_ui::LumaIcon {
        if self.pinned() && self.synced && (self.directory || !self.remote) {
            luma_ui::LumaIcon::CloudKeep
        } else if self.synced && self.pinned() && self.remote {
            luma_ui::LumaIcon::CloudDownload
        } else {
            luma_ui::LumaIcon::Cloud
        }
    }
    pub fn remote(self) -> bool {
        self.remote
    }
    fn allowed(self, keep: bool) -> bool {
        if keep {
            !self.pinned()
        } else {
            self.synced && (self.pinned() || !self.remote)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Keep,
    Release,
    Download,
    KeepTree,
    ReleaseTree,
}
impl Action {
    pub fn folder(self) -> bool {
        matches!(self, Self::KeepTree | Self::ReleaseTree)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Keep => "始终保留在此设备上",
            Self::Release => "释放空间",
            Self::Download => "立即下载",
            Self::KeepTree => "保留文件夹及其内容",
            Self::ReleaseTree => "取消保留文件夹及其内容",
        }
    }
}
#[derive(Debug)]
pub struct Task {
    pub action: Action,
    pub id: u64,
    submitted: AtomicBool,
    previous: AtomicU64,
    total: usize,
    finished: AtomicUsize,
    cancelled: AtomicBool,
    waiting: AtomicBool,
    folder: std::sync::OnceLock<(PathBuf, u64, [u8; 16])>,
}
impl Task {
    pub fn new(action: Action, total: usize) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Self {
            action,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            submitted: AtomicBool::new(false),
            previous: AtomicU64::new(u64::MAX),
            total,
            finished: AtomicUsize::new(0),
            cancelled: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            folder: Default::default(),
        })
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    #[cfg(test)]
    pub(crate) fn simulate_wait(&self) {
        self.finished.store(2, Ordering::Release);
        std::thread::sleep(std::time::Duration::from_millis(1800));
        self.waiting.store(true, Ordering::Release);
        for _ in 0..120 {
            if self.cancelled() { break; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!("cloud_cancelled={}", self.cancelled());
        std::thread::sleep(std::time::Duration::from_millis(800));
    }

    pub fn submit(&self) { self.submitted.store(true, Ordering::Release); }

    fn checking(&self) -> bool {
        self.action.folder() && !self.submitted.load(Ordering::Acquire)
    }

    pub fn changed(&self) -> bool {
        let key = ((self.finished.load(Ordering::Acquire) as u64) << 3)
            | ((self.waiting.load(Ordering::Acquire) as u64) << 2)
            | ((self.checking() as u64) << 1)
            | self.cancelled() as u64;
        self.previous.swap(key, Ordering::Relaxed) != key
    }

    pub fn footer(&self, compact: bool) -> String {
        if self.cancelled() { return "云盘 · 正在取消".into(); }
        if self.checking() { return "核对云文件夹 · 取消".into(); }
        if self.waiting.load(Ordering::Acquire) { return "等待云盘响应 · 取消".into(); }
        let label = match self.action {
            Action::Keep => "云盘保留",
            Action::Release => "释放空间",
            Action::Download => "云盘下载",
            Action::KeepTree => "保留云文件夹",
            Action::ReleaseTree => "取消固定云文件夹",
        };
        let n = self.finished.load(Ordering::Acquire);
        if self.action.folder() || self.total == 1 {
            return format!("{label} · 取消");
        }
        if compact { return format!("{label} {n}/{} · 取消", self.total); }
        format!("{label} · 已处理 {n}/{} · 取消", self.total)
    }

    pub fn progress(&self) -> String {
        if self.checking() && !self.cancelled() { return self.footer(false); }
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
impl Active {
    pub fn visible(&self) -> Option<Arc<Task>> {
        self.0.upgrade().filter(|task| !task.checking() || task.folder.get().is_none())
    }

    pub fn cancel_id(&self, id: u64) -> bool {
        let Some(task) = self.visible().filter(|t| t.id == id && !t.cancelled()) else { return false };
        task.cancel();
        true
    }
}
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
    read_kind(handle, false)
}

fn read_kind(handle: HANDLE, folder: bool) -> Result<(Status, CF_PIN_STATE), &'static str> {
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
    if (info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0) != folder {
        return Err("项目类型已变化，请刷新后重试");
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
    status.retention = match basic.PinState {
        CF_PIN_STATE_PINNED => Retention::Keep,
        CF_PIN_STATE_UNPINNED => Retention::Unpinned,
        _ => Retention::Default,
    };
    Ok((status, basic.PinState))
}
// 异步下载只改变内容可用性，保留同步应用的长期固定策略。
fn hydrate(handle: HANDLE, task: &Task) -> windows::core::Result<()> {
    wait_cloud(handle, task, |ov| unsafe {
        CfHydratePlaceholder(handle, 0, -1, CF_HYDRATE_FLAG_NONE, Some(ov))
    })
}

fn wait_cloud(handle: HANDLE, task: &Task, submit: impl FnOnce(*mut windows::Win32::System::IO::OVERLAPPED) -> windows::core::Result<()>) -> windows::core::Result<()> {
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
    let mut result = submit(&mut ov);
    if result
        .as_ref()
        .is_err_and(|e| e.code() == ERROR_IO_PENDING.to_hresult())
    {
        let start = std::time::Instant::now();
        while unsafe { WaitForSingleObject(event, 150) } == WAIT_TIMEOUT {
            if start.elapsed().as_secs() >= 15 && !task.waiting.swap(true, Ordering::Relaxed) {
                tracing::debug!(target:"luma_files::cloud","仍在等待同步应用");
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
        && !status.pinned()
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

fn folder_handle(path: &Path) -> Result<File, &'static str> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err("请选择云盘中的子文件夹");
    }
    File::options().access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
            | FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OVERLAPPED).0)
        .open(path).map_err(|_| "无法打开云文件夹，请检查权限或刷新")
}

fn folder_key(handle: HANDLE, path: &Path) -> Result<(PathBuf, u64, [u8; 16]), &'static str> {
    let mut id = FILE_ID_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(handle, FileIdInfo, std::ptr::from_mut(&mut id).cast(),
            size_of_val(&id) as u32)
    }.map_err(|_| "无法确认文件夹身份，请刷新")?;
    Ok((path.to_owned(), id.VolumeSerialNumber, id.FileId.Identifier))
}

pub fn prepare_folder(path: &Path, task: &Task) -> Result<(), &'static str> {
    if !task.action.folder() || task.total != 1 || task.cancelled() { return Err("无法核对文件夹"); }
    let _metadata = file_engine::PlaceholderMetadata::expose();
    let file = folder_handle(path)?;
    let handle = HANDLE(file.as_raw_handle());
    let (before, _) = read_kind(handle, true)?;
    if task.action == Action::ReleaseTree && !before.synced { return Err("文件夹尚未同步，请稍后重试"); }
    task.folder.set(folder_key(handle,path)?).map_err(|_| "此请求已核对")
}

fn apply_folder(path: &Path, task: &Task, observed: impl FnOnce(Status)) -> Result<Outcome, &'static str> {
    let _metadata = file_engine::PlaceholderMetadata::expose();
    let file = folder_handle(path)?;
    let handle = HANDLE(file.as_raw_handle());
    if task.folder.get() != Some(&folder_key(handle,path)?) {
        return Err("文件夹已被替换，请重新选择");
    }
    let (before, _) = read_kind(handle, true)?;
    let pin = if task.action == Action::KeepTree {
        CF_PIN_STATE_PINNED
    } else {
        if !before.synced { return Err("文件夹尚未同步，请稍后重试"); }
        CF_PIN_STATE_UNPINNED
    };
    if task.cancelled() { return Ok(Outcome::Stopped); }
    let result = wait_cloud(handle,task,|ov| unsafe {
        CfSetPinState(handle,pin,CF_SET_PIN_FLAG_RECURSE | CF_SET_PIN_FLAG_RECURSE_STOP_ON_ERROR,Some(ov))
    });
    let check = read_kind(handle,true);
    if let Ok((state,_)) = &check { observed(*state); }
    if let Err(err) = result {
        failure("tree",err);
        return Err(if task.cancelled() { "已请求取消，部分子项可能已更改，请刷新核对" }
            else { "未能设置全部子项，请检查同步应用和权限，部分设置可能已生效" });
    }
    let (_,after) = check.map_err(|_| "已提交，无法核对目录状态，请刷新")?;
    if after != pin { return Err("同步应用未确认文件夹策略，请刷新"); }
    Ok(Outcome::Complete)
}

fn apply_observed(path: &Path, task: &Task, observed: impl FnOnce(Status)) -> Result<Outcome, &'static str> {
    if task.action.folder() { return apply_folder(path, task, observed); }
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
        Action::KeepTree => "文件夹保留策略，文件下载由同步应用处理",
        Action::ReleaseTree => "文件夹保留策略，空间释放由同步应用处理",
        Action::Keep => "云盘保留策略",
        Action::Release => "云盘同步应用",
        Action::Download => "当前设备（不更改保留策略）",
    };
    tracing::debug!(target:"luma_files::cloud",action=?task.action,processed=outcomes.len(),total=paths.len(),"云文件回读");
    let reason = if task.action.folder() && first.is_some() {
        first.map(String::from)
    } else if task.cancelled() {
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
            directory: false,
            remote: true,
            synced: true,
            retention: Retention::Default,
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
    fn cloud_footer_tracks_wait_and_checks_identity() {
        let first = Task::new(Action::Download, 6);
        let mut active = Active(Arc::downgrade(&first));
        assert!(first.changed() && !first.changed());
        first.finished.store(2, Ordering::Release);
        assert!(first.changed() && first.footer(false).contains("已处理 2/6"));
        assert!(first.footer(true).contains("2/6"));
        first.waiting.store(true, Ordering::Release);
        assert!(first.changed() && first.footer(true).contains("等待云盘"));
        let second = Task::new(Action::KeepTree, 1);
        active.0 = Arc::downgrade(&second);
        assert!(!active.cancel_id(first.id) && !second.cancelled());
        assert!(second.footer(false).contains("核对"));
        second.folder.set((PathBuf::from("sample"), 1, [0; 16])).unwrap();
        assert!(active.visible().is_none() && !active.cancel_id(second.id));
        second.submit();
        assert!(active.cancel_id(second.id) && !active.cancel_id(second.id));
        assert!(second.footer(false).contains("正在取消"));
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
    fn folder_retention_is_independent_of_residency() {
        let attrs = FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_DIRECTORY.0;
        for (bits, expected, text) in [
            (0, Retention::Default, "云文件夹"),
            (FILE_ATTRIBUTE_PINNED.0, Retention::Keep, "已设置文件夹保留"),
            (FILE_ATTRIBUTE_UNPINNED.0, Retention::Unpinned, "文件夹未固定"),
        ] {
            let mut status = classify(attrs | bits, 0x9000001a).unwrap();
            assert_eq!(status.retention, expected);
            status.synced = true;
            for remote in [true, false] {
                status.remote = remote;
                assert_eq!(status.label(), text);
            }
            status.synced = false;
            assert_eq!(status.label(), "文件夹尚未同步");
        }
    }

    #[test]
    fn states() {
        let local = Status {
            directory: false,
            remote: false,
            retention: Retention::Default,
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
            retention: Retention::Keep,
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
    // CfExecute 返回前，读取端可能已经拿到文件。单独等待提供程序回调的结果。
    fn wait_for_delivery() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !SENT.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline, "provider did not confirm delivery");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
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
    wait_for_delivery();
    let state = observe();
    assert!(!state.remote() && !state.pinned() && state.synced);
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
    assert!(returned.synced && returned.pinned() && !returned.remote());
    let result = report.outcomes[0];
    let count = FETCHES.load(Ordering::SeqCst);
    println!("keep={result:?} fetch_delta={} reported_local=true", count - previous);
    assert!(count > previous);
    wait_for_delivery();
    assert_eq!(apply(&keep_path, &Task::new(Action::Keep, 1)), Ok(Outcome::Skipped));
    assert_eq!(std::fs::read(&keep_path).unwrap().as_slice(), DATA);
    assert_eq!(FETCHES.load(Ordering::SeqCst), count);

    let folder = dir.join("album");
    let child = folder.join("photo.txt");
    let create = |parent: &Path, directory: bool, id: [u8;4]| {
        let mut entry = CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: if directory { w!("album") } else { w!("photo.txt") },
            FileIdentity: id.as_ptr().cast(),
            FileIdentityLength: 4,
            Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
            ..Default::default()
        };
        entry.FsMetadata.BasicInfo.FileAttributes = if directory { FILE_ATTRIBUTE_DIRECTORY.0 } else { FILE_ATTRIBUTE_NORMAL.0 };
        if directory {
            entry.Flags |= CF_PLACEHOLDER_CREATE_FLAG_DISABLE_ON_DEMAND_POPULATION;
        } else {
            entry.FsMetadata.FileSize=8192;
        }
        println!("create directory={directory}");
        unsafe { CfCreatePlaceholders(&HSTRING::from(parent.as_os_str()), std::slice::from_mut(&mut entry), CF_CREATE_FLAG_NONE, None) }.unwrap();
        entry.Result.ok().unwrap();
    };
    create(&dir,true,[11,12,13,14]);
    create(&folder,false,[21,22,23,24]);
    let pinned = |path: &Path, is_folder| {
        let file=folder_handle(path).unwrap();
        read_kind(HANDLE(file.as_raw_handle()),is_folder).unwrap().1
    };
    // 客机界面用例通过真实菜单操作这个临时目录，回读目录和子文件分别核对。
    if std::env::var_os("LUMA_CLOUD_GUI").is_some() {
        let lab = dir.parent().unwrap();
        let start = std::time::Instant::now();
        let mut previous = None;
        while start.elapsed() < std::time::Duration::from_secs(160) {
            let pair = (pinned(&folder, true).0, pinned(&child, false).0);
            if previous != Some(pair) {
                std::fs::write(lab.join("pins.txt"), format!("{} {}", pair.0, pair.1)).unwrap();
                println!("observed {pair:?}");
                previous = Some(pair);
            }
            if lab.join("finish.txt").exists() { return; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("cloud GUI fixture timeout");
    }
    let task=Task::new(Action::KeepTree,1);
    assert!(prepare_folder(&path,&task).is_err());
    assert!(prepare_folder(&dir,&task).is_err());
    prepare_folder(&folder,&task).unwrap();
    task.cancel();
    assert_eq!(apply(&folder,&task),Ok(Outcome::Stopped));
    assert_ne!(pinned(&child,false),CF_PIN_STATE_PINNED);
    for (action,expected) in [(Action::KeepTree,CF_PIN_STATE_PINNED),(Action::ReleaseTree,CF_PIN_STATE_UNPINNED)] {
        let task=Task::new(action,1);
        prepare_folder(&folder,&task).unwrap();
        let mut observed = Updates::new();
        let report=perform(vec![folder.clone()],&task,|items| observed.extend(items));
        println!("tree={action:?} result={:?} root={:?} child={:?}",report.outcomes,pinned(&folder,true),pinned(&child,false));
        assert_eq!(report.outcomes,[Outcome::Complete]);
        assert!(observed[&folder].directory);
        let label = if action == Action::KeepTree { "已设置文件夹保留" } else { "文件夹未固定" };
        assert_eq!(observed[&folder].label(), label);
        assert_eq!(pinned(&folder,true),expected);
        assert_eq!(pinned(&child,false),expected);
    }
    let task = Task::new(Action::KeepTree,1);
    prepare_folder(&folder,&task).unwrap();
    std::fs::rename(&folder,dir.join("old-album")).unwrap();
    create(&dir,true,[31,32,33,34]);
    assert_eq!(apply(&folder,&task),Err("文件夹已被替换，请重新选择"));
    assert_ne!(pinned(&folder,true),CF_PIN_STATE_PINNED);
    println!("tree replacement rejected");
}
