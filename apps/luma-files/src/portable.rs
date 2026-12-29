use super::*;
use file_engine::shell::{ShellEntry, ShellRef, ShellRoot};
use std::sync::LazyLock;

// 不解析来自地址栏或剪贴板的 PIDL。令牌只映射本进程枚举到的对象。
#[derive(Clone)]
struct DeviceItem {
    entry: ShellEntry,
    level: u32,
    parents: Arc<Vec<(String, String)>>,
}
static INDEX: LazyLock<Mutex<HashMap<String, DeviceItem>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const ROOT: &str = "shell:Devices";
fn lookup(key: &str) -> Option<DeviceItem> {
    INDEX.lock().ok()?.get(key).cloned()
}
fn key(item: &ShellRef) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    item.hash(&mut h);
    format!("shell:Devices/{:016x}", h.finish())
}
fn trail(path: &str, item: Option<&DeviceItem>) -> Vec<(String, String)> {
    if let Some(item) = item {
        let mut parts = (*item.parents).clone();
        parts.push((item.entry.display_name.clone(), path.to_owned()));
        return parts;
    }
    vec![("便携设备".into(), ROOT.into())]
}
pub(crate) fn breadcrumbs(path: &str) -> Vec<(String, String)> {
    trail(path, lookup(path).as_ref())
}
pub(super) struct Load {
    pub generation: u64,
    started: std::time::Instant,
    path: String,
    selected: Option<String>,
    task: file_engine::Request<Result<Vec<FileRow>, String>>,
}

impl Load {
    pub(super) fn start(
        browser: &Browser,
        path: &str,
        generation: u64,
        selected: Option<String>,
    ) -> Result<Self, String> {
        let (parent, level, ancestors) = if path == ROOT {
            (ShellLocation::Root(ShellRoot::ThisPc), 0, trail(ROOT, None))
        } else {
            let item = lookup(path).ok_or("设备会话已过期，请从便携设备重新打开")?;
            let chain = trail(path, Some(&item));
            (ShellLocation::Item(item.entry.item), item.level + 1, chain)
        };
        let task = browser
            .portable_children_with(parent, move |entries, cancel| {
                build_rows(entries, level, ancestors, cancel)
            })
            .map_err(|e| match e {
                Error::Busy => "设备正忙，请稍后刷新".into(),
                _ => friendly_error(&e),
            })?;
        Ok(Self {
            generation,
            started: std::time::Instant::now(),
            path: path.into(),
            selected,
            task,
        })
    }

    pub(super) fn poll(&mut self, tab_id: u64, pane: PaneId) -> Option<WorkerEvent> {
        let elapsed = self.started.elapsed();
        let result = match self.task.try_result() {
            Ok(Some(result)) => result,
            Ok(None) if elapsed < Duration::from_secs(12) => return None,
            Ok(None) => {
                self.task.cancel();
                Err("连接超时，请解锁设备并允许文件传输".into())
            }
            Err(e) => Err(friendly_error(&e)),
        };
        let (entries, error) = match result {
            Ok(rows) => (rows, None),
            Err(e) => (vec![], Some(e)),
        };
        tracing::debug!(target:"luma_files::portable",count=entries.len(),failed=error.is_some(),elapsed_ms=elapsed.as_millis() as u64,"设备枚举");
        Some(WorkerEvent::PaneLoaded {
            done: true,
            tab_id,
            req_gen: self.generation,
            pane,
            path: std::mem::take(&mut self.path),
            entries,
            select_file: self.selected.take(),
            error,
        })
    }
}

fn build_rows(
    entries: Vec<ShellEntry>,
    level: u32,
    ancestors: Vec<(String, String)>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<FileRow>, String> {
    let parents = Arc::new(ancestors);
    let mut out = Vec::new();
    let mut batch = Vec::new();
    for entry in entries {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("已取消".into());
        }
        if entry.file_system_path.is_some()
            || level == 0 && !file_engine::shell::portable_root(&entry)
        {
            continue;
        }
        let id = key(&entry.item);
        let mut row = query_row(
            Path::new(""),
            entry.display_name.clone(),
            entry.is_directory,
            true,
            None,
            None,
            None,
        );
        row.id = id.clone();
        row.full_path = PathBuf::from(&id);
        if level == 0 {
            row.file_type = "便携设备".into();
        }
        batch.push((
            id,
            DeviceItem {
                entry,
                level,
                parents: parents.clone(),
            },
        ));
        out.push(row);
    }
    tracing::debug!(target:"luma_files::portable",level,items=batch.len(),"enumerated");
    if level == 1 && batch.is_empty() {
        return Err("未发现可访问的存储空间，请解锁设备并允许文件传输，再按 F5 重试".into());
    }
    let mut index = INDEX.lock().map_err(|_| "设备索引不可用")?;
    for (n, (id, item)) in batch.into_iter().enumerate() {
        if n % 128 == 0 {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("已取消".into());
            }
            if n > 0 {
                drop(index);
                index = INDEX.lock().map_err(|_| "设备索引不可用")?;
            }
        }
        if let Some(old) = index.get(&id) {
            if old.entry.item != item.entry.item || old.level != item.level {
                return Err("设备标识冲突，请重新打开窗口".into());
            }
        } else if index.len() >= 100_000 {
            return Err("设备目录过大，请重新打开窗口".into());
        }
        index.insert(id, item);
    }
    Ok(out)
}
fn display_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.into();
    }
    let token = path.to_string_lossy();
    if lookup(&token).is_none() {
        return "设备项目（会话已过期）".into();
    }
    breadcrumbs(&token)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

// 复制只更新目标。删除的父目录取自枚举时的设备层级，不能对不透明令牌做 Path::parent。
pub(super) fn changed_directories(
    paths: &[PathBuf],
    dest: Option<&Path>,
) -> std::collections::HashSet<String> {
    use crate::state::normalize_path_key;
    if let Some(dir) = dest {
        return [normalize_path_key(&dir.to_string_lossy())].into_iter().collect();
    }
    let mut dirs = std::collections::HashSet::new();
    for path in paths {
        if let Some(item) = lookup(&path.to_string_lossy())
            && item.level >= 2
            && let Some((_, parent)) = item.parents.last()
        {
            dirs.insert(normalize_path_key(parent));
        }
    }
    dirs
}

pub(super) fn run(
    browser: &Browser,
    paths: Vec<PathBuf>,
    dest: Option<PathBuf>,
    owner: isize,
    task: &crate::transfer_report::DeviceTask,
) -> Arc<crate::transfer_report::Report> {
    use crate::transfer_report::{Outcome, Report};
    use file_engine::shell::PortableOutcome;
    let id = TRANSFER_JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sources = Arc::new(paths.iter().map(|p| display_path(p)).collect::<Vec<_>>());
    let destination = dest
        .as_deref()
        .map(display_path)
        .unwrap_or_else(|| PathBuf::from("从设备永久删除"));
    let verb = if dest.is_some() {
        "设备复制"
    } else {
        "设备删除"
    };
    let (outcomes, reason) = match perform(browser, &paths, dest, owner, task) {
        Ok(batch) => {
            let reason = interruption_reason(&batch, verb);
            let outcomes = batch
                .items
                .into_iter()
                .map(|r| match r {
                    PortableOutcome::Done => Outcome::Complete,
                    PortableOutcome::Cancelled => Outcome::Stopped,
                    PortableOutcome::Skipped => Outcome::Skipped,
                    PortableOutcome::Failed(code) => Outcome::DeviceError(code),
                    PortableOutcome::Unknown => Outcome::Unknown,
                })
                .collect::<Vec<_>>();
            (outcomes, reason)
        }
        Err(failure) => failure.report(sources.len()),
    };
    Arc::new(Report::new(
        id,
        verb,
        destination,
        sources,
        outcomes,
        reason,
    ).with_source_keys(paths))
}

fn interruption_reason(batch: &file_engine::shell::PortableBatch, verb: &str) -> Option<String> {
    use file_engine::shell::PortableOutcome::*;
    let status = batch.interruption?;
    tracing::debug!(target:"luma_files::portable", ?status, count=batch.items.len(), "设备批次中断");
    let reason = match status {
        Cancelled => "操作已取消".to_owned(),
        Failed(code) => crate::transfer_report::device_failure(code),
        _ => "设备未确认操作完成".to_owned(),
    };
    let next = if verb == "设备删除" {
        "请刷新设备目录，核对后再删除"
    } else {
        "请检查目标文件是否完整，再重试未完成项"
    };
    Some(format!("{reason} · {next}"))
}

#[test]
fn interrupted_device_batch_guidance() {
    use file_engine::shell::{PortableBatch, PortableOutcome::*};
    let mut b = PortableBatch {
        items: vec![Done, Unknown],
        interruption: Some(Failed(0x8007048f)),
    };
    let msg = interruption_reason(&b, "设备复制").unwrap();
    assert!(msg.contains("检查连接") && msg.contains("目标文件"));
    b.interruption = Some(Cancelled);
    let msg = interruption_reason(&b, "设备删除").unwrap();
    assert!(msg.contains("已取消") && !msg.contains("重试"));
    b.interruption = None;
    assert!(interruption_reason(&b, "设备复制").is_none());
}

#[derive(Debug)]
enum CheckFailure {
    Source(usize, String),
    Destination(String),
    Batch(String),
}

impl CheckFailure {
    fn report(self, count: usize) -> (Vec<crate::transfer_report::Outcome>, Option<String>) {
        use crate::transfer_report::Outcome;
        let mut outcomes = vec![Outcome::Pending; count];
        let reason = match self {
            Self::Source(i, why) => {
                tracing::debug!(target:"luma_files::portable", index=i, count, "source_check_failed");
                outcomes[i] = Outcome::Failed;
                format!("第 {} 项核对失败，{why} · 整批未提交", i + 1)
            }
            Self::Destination(why) => format!("目标目录不可用，{why} · 整批未提交"),
            Self::Batch(why) => why,
        };
        (outcomes, Some(reason))
    }
}

impl From<file_engine::shell::PreparationError> for CheckFailure {
    fn from(err: file_engine::shell::PreparationError) -> Self {
        use file_engine::shell::PreparationError::*;
        match err {
            Source(_, Error::Cancelled) | Destination(Error::Cancelled) | Batch(Error::Cancelled) =>
                Self::Batch("核对已取消，未向设备提交操作".into()),
            Source(i, e) => Self::Source(i, friendly_error(&e)),
            Destination(e) => Self::Destination(friendly_error(&e)),
            Batch(e) => Self::Batch(friendly_error(&e)),
        }
    }
}

fn perform(
    browser: &Browser,
    paths: &[PathBuf],
    dest: Option<PathBuf>,
    owner: isize,
    task: &crate::transfer_report::DeviceTask,
) -> Result<file_engine::shell::PortableBatch, CheckFailure> {
    let resolve = |path: PathBuf, is_source: bool| -> Result<ShellLocation, String> {
        if task.cancelled() { return Err("核对已取消，未向设备提交操作".into()); }
        if path.is_absolute() {
            return Ok(ShellLocation::Path(path));
        }
        let item = lookup(&path.to_string_lossy()).ok_or("未找到设备项目")?;
        if item.level == 0
            || (is_source && item.level < 2)
            || (!is_source && !item.entry.is_directory)
        {
            return Err("请选择设备存储空间内的文件或文件夹".into());
        }
        let loc = ShellLocation::Item(item.entry.item.clone());
        let request = browser
            .portable_entry(loc.clone())
            .map_err(|_| "无法查询设备项目")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        let fresh = loop {
            if task.cancelled() {
                request.cancel();
                return Err("核对已取消，未向设备提交操作".into());
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                request.cancel();
                return Err("设备响应超时，请检查连接并解锁设备".into());
            }
            if let Some(fresh) = request.wait(left.min(Duration::from_millis(60)))
                .map_err(|_| "设备已断开或项目已移除")? {
                break fresh;
            }
        };
        if fresh.item != item.entry.item
            || fresh.display_name != item.entry.display_name
            || fresh.is_directory != item.entry.is_directory
            || fresh.file_system_path.is_some()
        {
            return Err("设备项目已变化，请刷新".into());
        }
        Ok(loc)
    };
    let sources = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let source = resolve(p.clone(), true).map_err(|why| {
                if task.cancelled() { CheckFailure::Batch(why) } else { CheckFailure::Source(i, why) }
            })?;
            task.checked();
            Ok::<_, CheckFailure>(source)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let to = dest.map(|d| resolve(d, false)).transpose().map_err(|why| {
        if task.cancelled() { CheckFailure::Batch(why) } else { CheckFailure::Destination(why) }
    })?;
    if task.cancelled() { return Err(CheckFailure::Batch("核对已取消，未向设备提交操作".into())); }
    task.dispatch();
    file_engine::shell::prepare_portable_batch_tracked(&sources, to.as_ref(), HWND(owner as _), task.cancel.clone(), Some(task.current.clone()))
        .map_err(CheckFailure::from)
}
pub(super) fn open(path: &str) -> Result<(), Error> {
    let dev = lookup(path).ok_or(Error::NotFound)?;
    file_engine::shell::invoke_native(&ShellLocation::Item(dev.entry.item), NativeVerb::Open, None)
}
#[test]
#[ignore = "隔离客机枚举此电脑便携设备入口"]
fn guest_device_root_reopens_after_navigation() {
    let browser = Browser::start().unwrap();
    for n in 1..=4 {
        drop(Load::start(&browser, ROOT, n, None).unwrap());
    }
    let mut load = Load::start(&browser, ROOT, 5, None).unwrap();
    let event = loop {
        if let Some(e) = load.poll(42, PaneId::Right) {
            break e;
        }
        std::thread::sleep(Duration::from_millis(16));
    };
    match event {
        WorkerEvent::PaneLoaded {
            tab_id: 42,
            req_gen: 5,
            pane: PaneId::Right,
            path,
            entries,
            error: None,
            done: true,
            ..
        } => {
            assert_eq!(path, ROOT);
            assert!(entries.iter().all(|row| lookup(&row.id).is_some()));
            println!("portable root count={}", entries.len());
        }
        other => panic!("unexpected device response: {other:?}"),
    }
}

#[test]
fn expired_device_batch_never_reaches_shell() {
    let browser = Browser::start().unwrap();
    let mut slot = crate::transfer_report::DeviceSlot::default();
    let task = slot.begin(2, true).unwrap();
    let r = run(
        &browser,
        vec![
            "shell:Devices/invalid".into(),
            "shell:Devices/expired".into(),
        ],
        None,
        0,
        &task,
    );
    assert!(r.summary.contains("失败 1") && r.summary.contains("未开始 1"));
    assert!(r.text().contains("第 1 项核对失败"));
    assert!(r.text().contains("会话已过期"));
    assert!(!r.text().contains("shell:Devices/"));
}

#[test]
fn preparation_failure_marks_only_the_offending_source() {
    use crate::transfer_report::Outcome::{Failed, Pending};
    use file_engine::shell::PreparationError;
    let (rows, why) = CheckFailure::from(PreparationError::Source(1, Error::NotFound)).report(3);
    assert_eq!(rows, [Pending, Failed, Pending]);
    assert!(why.unwrap().contains("第 2 项核对失败"));
    let (rows, why) = CheckFailure::from(PreparationError::Source(1, Error::Cancelled)).report(3);
    assert_eq!(rows, [Pending; 3]);
    assert!(why.unwrap().contains("已取消"));
    let browser = Browser::start().unwrap();
    let mut slot = crate::transfer_report::DeviceSlot::default();
    let task = slot.begin(1, false).unwrap();
    let r = run(&browser, vec![r"C:\sample.txt".into()], Some("shell:Devices/expired".into()), 0, &task);
    assert_eq!(r.outcomes, [Pending]);
    assert!(r.text().contains("目标目录不可用"));
    assert!(!r.text().contains("shell:Devices/"));
}

#[test]
fn cancelled_device_batch_does_not_resolve_sources_or_send_delete() {
    let browser = Browser::start().unwrap();
    let mut slot = crate::transfer_report::DeviceSlot::default();
    let task = slot.begin(1, true).unwrap();
    task.stop();
    let r = run(&browser, vec!["shell:Devices/invalid".into()], None, 0, &task);
    assert_eq!(r.outcomes, [crate::transfer_report::Outcome::Pending]);
    assert!(r.reason.as_deref().unwrap().contains("未向设备提交"));
}
#[test]
fn forged_device_keys_are_never_parsed() {
    for key in [
        "shell:Devices/../../file",
        "shell:Devices/0000000000000000",
        "shell:Devices/",
    ] {
        assert!(lookup(key).is_none());
    }
}

pub(crate) fn can_transfer(path: &str) -> bool {
    lookup(path).is_some_and(|item| item.level >= 2)
}

#[test]
fn portable_empty_storage_and_empty_folders_are_distinct() {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    for level in [0, 2, 3] {
        assert!(build_rows(vec![], level, vec![], &cancel).unwrap().is_empty());
    }
    assert!(build_rows(vec![], 1, vec![], &cancel).unwrap_err().contains("解锁"));
}

#[test]
fn portable_copy_updates_destination_only_and_expired_delete_updates_nothing() {
    let paths = vec![PathBuf::from("shell:Devices/invalid")];
    assert!(changed_directories(&paths, None).is_empty());
    let dirs = changed_directories(&paths, Some(Path::new(r"C:\Photos\")));
    assert_eq!(dirs.len(), 1);
    assert!(dirs.contains(r"c:\photos"));
}

#[test]
#[ignore = "VMware shell item fixture"]
fn guest_device_delete_refresh_uses_enumerated_parent() {
    let browser = Browser::start().unwrap();
    let mut entry = browser.shell_entry(ShellLocation::Path(std::env::current_exe().unwrap()))
        .unwrap().wait(Duration::from_secs(5)).unwrap().unwrap();
    entry.file_system_path = None;
    let parent = "shell:Devices/abcd";
    let rows = build_rows(vec![entry], 2, vec![("DCIM".into(), parent.into())],
        &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let paths = [rows[0].full_path.clone(), rows[0].full_path.clone()];
    let dirs = changed_directories(&paths, None);
    assert_eq!(dirs, std::collections::HashSet::from([crate::state::normalize_path_key(parent)]));
    INDEX.lock().unwrap().remove(&rows[0].id);
}
