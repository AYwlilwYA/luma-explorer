use super::*;
use file_engine::shell::{ShellEntry, ShellRef, ShellRoot};
use std::sync::LazyLock;

// 不解析来自地址栏或剪贴板的 PIDL。令牌只映射本进程枚举到的对象。
#[derive(Clone)]
struct DeviceItem {
    entry: ShellEntry,
    level: u32,
    parents: Arc<Vec<(String,String)>>,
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
fn trail(path:&str,item:Option<&DeviceItem>)->Vec<(String,String)>{
    if let Some(item)=item {
        let mut parts=(*item.parents).clone();
        parts.push((item.entry.display_name.clone(),path.to_owned()));
        return parts
    }
    vec![("便携设备".into(),ROOT.into())]
}
pub(crate) fn breadcrumbs(path:&str)->Vec<(String,String)>{
    trail(path,lookup(path).as_ref())
}
pub(super) fn rows(browser: &Browser, path: &str) -> Result<Vec<FileRow>, String> {
    let (parent, level, ancestors) = if path == ROOT {
        (ShellLocation::Root(ShellRoot::ThisPc), 0,trail(ROOT,None))
    } else {
        let item = lookup(path).ok_or("设备会话已过期，请从便携设备重新打开")?;
        let chain=trail(path,Some(&item));
        (ShellLocation::Item(item.entry.item), item.level + 1,chain)
    };
    let task = browser
        .shell_children(parent)
        .map_err(|e| friendly_error(&e))?;
    let entries = task
        .wait(Duration::from_secs(12))
        .map_err(|e| friendly_error(&e))?;
    let Some(entries) = entries else {
        task.cancel();
        return Err("连接超时，请解锁设备并允许文件传输".into());
    };
    let parents=Arc::new(ancestors);
    let mut out = Vec::new();
    let mut batch = Vec::new();
    for entry in entries {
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
        batch.push((id, DeviceItem { entry, level, parents:parents.clone() }));
        out.push(row);
    }
    tracing::debug!(target:"luma_files::portable",level,items=batch.len(),"enumerated");
    let mut index = INDEX.lock().map_err(|_| "设备索引不可用")?;
    for (n,(id, item)) in batch.into_iter().enumerate() {
        if n>0 && n%128==0 {
            drop(index);
            index=INDEX.lock().map_err(|_|"设备索引不可用")?;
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
pub(super) fn run(
    browser: &Browser,
    paths: Vec<PathBuf>,
    dest: Option<PathBuf>,
    owner: isize,
) -> Result<(), String> {
    let resolve = |path: PathBuf, is_source: bool| -> Result<ShellLocation, String> {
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
        let fresh = browser
            .shell_entry(loc.clone())
            .and_then(wait_result)
            .map_err(|_| "设备已断开或项目已移除")?;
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
        .into_iter()
        .map(|p| resolve(p, true))
        .collect::<Result<Vec<_>, _>>()?;
    let to = dest.map(|d| resolve(d, false)).transpose()?;
    file_engine::shell::portable_operation(&sources, to.as_ref(), HWND(owner as _))
        .map_err(|e| friendly_error(&e))
}
pub(super) fn open(path: &str) -> Result<(), Error> {
    let dev = lookup(path).ok_or(Error::NotFound)?;
    file_engine::shell::invoke_native(&ShellLocation::Item(dev.entry.item), NativeVerb::Open, None)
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

pub(crate) fn can_transfer(path:&str)->bool {lookup(path).is_some_and(|item|item.level>=2)}
