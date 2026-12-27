//! 仅对用户指定的本地范围建立正文索引。搜索仍按当前文件权限和版本核对。
use crate::index_daemon::{TextHealth, TextMode};
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::File,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FileBasicInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx,
    },
};

#[derive(Clone, Debug, Default)]
pub struct Overview {
    revision: i64,
    pub health: Option<TextHealth>,
    pub folders: Vec<(String, bool)>,
    pub count: usize,
    pub bytes: u64,
    pub paused: bool,
    pub scanned: usize,
    pub skipped: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Status,
    Add(bool),
    Remove(String),
    Update,
    Rebuild,
    Pause(bool),
    Clear,
}
type Result<T> = std::result::Result<T, String>;
const MASK: u32 = 2 | 4 | 0x400 | 0x1000 | 0x4000 | 0x00440000;
fn location() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("LumaShell")
            .join("fulltext-v1"),
    )
}
fn err(e: rusqlite::Error) -> String {
    tracing::debug!(target:"luma_files::fulltext",code=?e.sqlite_error_code(),"database_error");
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DiskFull) => "正文索引空间不足，请缩小范围或清理磁盘",
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
            "索引正忙，请稍后重试"
        }
        _ => "无法读写正文索引，请检查磁盘和文件权限",
    }
    .into()
}
fn open(dir: &Path) -> Result<Connection> {
    std::fs::create_dir_all(dir).map_err(|_| "无法创建索引目录")?;
    let db = Connection::open(dir.join("text.db")).map_err(err)?;
    db.busy_timeout(Duration::from_secs(2)).map_err(err)?;
    db.execute_batch("PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;PRAGMA secure_delete=ON;
        PRAGMA wal_autocheckpoint=128; PRAGMA journal_size_limit=524288; PRAGMA max_page_count=131072;
        CREATE TABLE IF NOT EXISTS scope(path TEXT PRIMARY KEY,excluded INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS state(id INTEGER PRIMARY KEY,rev INTEGER NOT NULL,paused INTEGER NOT NULL);
        INSERT OR IGNORE INTO state VALUES(1,0,0);
        CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY,path TEXT UNIQUE,stamp TEXT NOT NULL);
        CREATE VIRTUAL TABLE IF NOT EXISTS body USING fts5(text,tokenize='trigram case_sensitive 1');
        CREATE TRIGGER IF NOT EXISTS purge AFTER DELETE ON files BEGIN DELETE FROM body WHERE rowid=old.id; END;").map_err(err)?;
    Ok(db)
}
fn scopes(db: &Connection) -> Result<Vec<(String, bool)>> {
    db.prepare("SELECT path,excluded FROM scope ORDER BY excluded,path")
        .map_err(err)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}
pub fn snapshot() -> Option<Overview> {
    let dir = location()?;
    let db = Connection::open_with_flags(
        dir.join("text.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    db.busy_timeout(Duration::from_millis(50)).ok()?;
    let tx = db.unchecked_transaction().ok()?;
    overview(&tx, &dir).ok()
}
fn overview(db: &Connection, _dir: &Path) -> Result<Overview> {
    Ok(Overview {
        revision: revision(db)?,
        folders: scopes(db)?,
        count: db
            .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
            .map_err(err)?,
        bytes:db.query_row("SELECT (page_count-freelist_count)*page_size FROM pragma_page_count,pragma_freelist_count,pragma_page_size",[],|r|r.get(0)).map_err(err)?,
        paused: db
            .query_row("SELECT paused FROM state", [], |r| r.get(0))
            .map_err(err)?,
        ..Default::default()
    })
}
impl Overview {
    pub fn attach(&mut self, report: Option<TextHealth>) {
        self.health = report.filter(|h| !self.paused && self.revision == h.revision
            && h.roots.len() == self.folders.iter().filter(|(_, skip)| !skip).count());
    }

    pub fn mode_label(&self, index: usize) -> &'static str {
        if self.paused { return "已暂停"; }
        match self.health.as_ref().and_then(|h| h.roots.get(index)) {
            Some(TextMode::Files) => "逐项更新",
            Some(TextMode::Folder) => "变更后校对目录",
            Some(TextMode::Waiting) => "等待重连",
            Some(TextMode::Periodic) => "定期校对",
            None => "包含",
        }
    }
}

fn under(path: &str, folder: &str) -> bool {
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|tail| tail.starts_with('\\') || folder.ends_with('\\'))
}
fn key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}
struct Scope {
    roots: Vec<String>,
    excluded: Vec<String>,
}
impl Scope {
    fn new(folders: &[(String, bool)], dir: &Path) -> Self {
        let mut s = Self {
            roots: vec![],
            excluded: vec![key(dir)],
        };
        for (p, skip) in folders {
            if *skip { &mut s.excluded } else { &mut s.roots }.push(key(Path::new(p)));
        }
        s
    }
    fn allowed(&self, path: &str) -> bool {
        self.roots.iter().any(|f| under(path, f)) && !self.excluded.iter().any(|f| under(path, f))
    }
}
fn supported(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "txt"
            | "md"
            | "rst"
            | "csv"
            | "tsv"
            | "json"
            | "xml"
            | "html"
            | "htm"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "rs"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "py"
            | "js"
            | "ts"
            | "css"
            | "java"
            | "cs"
            | "go"
            | "sql"
            | "tex"
            | "pdf"
            | "docx"
            | "docm"
            | "dotx"
            | "pptx"
            | "pptm"
            | "ppsx"
            | "xlsx"
            | "xlsm"
            | "odt"
            | "odp"
            | "ods"
    )
}
fn safe_root(p: &Path) -> bool {
    let Some(s) = p.to_str() else { return false };
    p.is_absolute()
        && s.as_bytes().get(1) == Some(&b':')
        && p.parent().is_some()
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        && crate::engine_worker::is_local_fixed_non_cloud_drive(s.as_bytes()[0] as char)
        && p.ancestors().filter(|a| a.parent().is_some()).all(|a| {
            a.symlink_metadata()
                .is_ok_and(|m| m.is_dir() && m.file_attributes() & MASK == 0)
        })
}
fn stamp(f: &File) -> Option<String> {
    let h = HANDLE(f.as_raw_handle());
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut basic = FILE_BASIC_INFO::default();
    unsafe {
        GetFileInformationByHandle(h, &mut info).ok()?;
        GetFileInformationByHandleEx(
            h,
            FileBasicInfo,
            (&raw mut basic).cast(),
            std::mem::size_of_val(&basic) as u32,
        )
        .ok()?;
    }
    if info.dwFileAttributes & (MASK | 16) != 0 {
        return None;
    }
    Some(format!(
        "{}:{}:{}:{}:{}:{}:{}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.nFileSizeHigh,
        info.nFileSizeLow,
        basic.LastWriteTime,
        basic.ChangeTime
    ))
}
fn open_text(path: &Path) -> std::io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}
fn readable(path: &Path) -> Option<File> {
    open_text(path).ok()
}

// 关闭独占句柄不一定产生新通知。仅在后台维护线程保留有限的重试路径。
#[derive(Default)]
struct RetryPaths(HashMap<PathBuf, (Instant, usize)>);

impl RetryPaths {
    const DELAYS: [u64; 6] = [1, 3, 10, 30, 90, 300];
    const LIMIT: usize = 512;

    fn defer(&mut self, path: &Path, now: Instant) {
        let attempt = match self.0.get(path) {
            Some(&(due, _)) if now < due => return,
            Some(&(_, n)) => (n + 1).min(Self::DELAYS.len() - 1),
            None if self.0.len() >= Self::LIMIT => return,
            None => 0,
        };
        let due = now + Duration::from_secs(Self::DELAYS[attempt]);
        self.0.insert(path.to_owned(), (due, attempt));
    }

    fn due(&self, now: Instant) -> impl Iterator<Item = &PathBuf> {
        self.0.iter().filter_map(move |(p, (due, _))| (*due <= now).then_some(p))
    }
}
pub struct Lookup {
    db: Connection,
    scope: Scope,
    pub hits: usize,
}
impl Lookup {
    pub fn load() -> Option<Self> {
        Self::at(&location()?)
    }
    fn at(dir: &Path) -> Option<Self> {
        let db = Connection::open_with_flags(
            dir.join("text.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .ok()?;
        db.busy_timeout(Duration::from_millis(25)).ok()?;
        let scope = Scope::new(&scopes(&db).ok()?, &dir);
        (!scope.roots.is_empty()).then_some(Self { db, scope, hits: 0 })
    }
    pub fn contains(&mut self, path: &Path, phrase: &str) -> Option<bool> {
        if !supported(path) {
            return None;
        }
        let path_str = path.to_str()?;
        // Windows 接受混合分隔符，数据库按枚举返回的反斜杠保存。
        let normalized;
        let path_str = if path_str.contains('/') {
            normalized = path_str.replace('/', "\\");
            normalized.as_str()
        } else { path_str };
        if !self.scope.allowed(&key(path)) {
            return None;
        }
        let f = readable(path)?;
        let version = stamp(&f)?;
        let tx = self.db.transaction().ok()?;
        let id: i64 = tx
            .prepare_cached("SELECT id FROM files WHERE path=?1 AND stamp=?2")
            .ok()?
            .query_row(params![path_str, version], |r| r.get(0))
            .ok()?;
        let (sql, q) = if phrase.chars().take(3).count() == 3 {
            (
                "SELECT EXISTS(SELECT 1 FROM body WHERE rowid=?1 AND body MATCH ?2)",
                format!("\"{}\"", phrase.replace('"', "\"\"")),
            )
        } else {
            (
                "SELECT instr(text,?2)>0 FROM body WHERE rowid=?1",
                phrase.to_owned(),
            )
        };
        let value = tx
            .prepare_cached(sql)
            .ok()?
            .query_row(params![id, q], |r| r.get(0))
            .ok()?;
        if stamp(&f)? != version {
            return None;
        }
        self.hits += 1;
        Some(value)
    }
}

fn prune(db: &Connection, keep: impl Fn(&str) -> bool) -> Result<()> {
    let mut q = db.prepare("SELECT id,path FROM files").map_err(err)?;
    let mut rows = q.query([]).map_err(err)?;
    let mut removed = Vec::new();
    while let Some(r) = rows.next().map_err(err)? {
        if !keep(&r.get::<_, String>(1).map_err(err)?) {
            removed.push(r.get::<_, i64>(0).map_err(err)?);
        }
    }
    drop(rows);
    for id in removed {
        db.execute("DELETE FROM files WHERE id=?", [id])
            .map_err(err)?;
    }
    Ok(())
}
fn revision(db: &Connection) -> Result<i64> {
    db.query_row("SELECT rev FROM state", [], |r| r.get(0))
        .map_err(err)
}
fn build(
    db: &mut Connection,
    dir: &Path,
    rev: i64,
    force: bool,
    changes: Option<&HashSet<PathBuf>>,
    mut busy: Option<&mut RetryPaths>,
    progress: &mut impl FnMut(Overview),
) -> Result<Overview> {
    let mut status = overview(db, dir)?;
    let scope = Scope::new(&status.folders, dir);
    let mut todo = VecDeque::new();
    if let Some(paths) = changes {
        for path in paths {
            // 父目录重扫已包含后代，避免旧名通知沿 Windows 大小写别名再次写入。
            if path
                .ancestors()
                .skip(1)
                .any(|parent| paths.contains(parent))
            {
                continue;
            }
            if scope.allowed(&key(path))
                && (if path.is_dir() {
                    safe_root(path)
                } else {
                    path.parent().is_some_and(safe_root)
                })
            {
                todo.push_back(path.clone());
            }
        }
    } else {
        for (root, excluded) in &status.folders {
            if !excluded {
                let p = PathBuf::from(root);
                if safe_root(&p) {
                    todo.push_back(p)
                } else {
                    status.skipped += 1;
                }
            }
        }
    }
    let mut visited = HashSet::new();
    let mut keep = HashSet::new();
    let start = Instant::now();
    let mut last = start;
    let mut changed = 0;
    progress(status.clone());
    while let Some(folder) = todo.pop_front() {
        let k = key(&folder);
        if !scope.allowed(&k) || !visited.insert(folder.clone()) {
            continue;
        }
        let Ok(meta) = folder.symlink_metadata() else {
            continue;
        };
        if meta.file_attributes() & MASK != 0 {
            continue;
        }
        // 通知可指向单文件，也可能是整个移入的目录。
        let entries: Box<dyn Iterator<Item = std::io::Result<(PathBuf, std::fs::Metadata)>>> =
            if meta.is_dir() {
                let Ok(entries) = folder.read_dir() else {
                    status.skipped += 1;
                    continue;
                };
                Box::new(entries.map(|entry| {
                    let entry = entry?;
                    Ok((entry.path(), entry.metadata()?))
                }))
            } else {
                Box::new(std::iter::once(Ok((folder, meta))))
            };
        for entry in entries {
            if last.elapsed() >= Duration::from_millis(320) {
                if revision(db)? != rev {
                    return Err("索引任务已停止".into());
                }
                progress(status.clone());
                last = Instant::now();
                std::thread::sleep(Duration::from_millis(12));
            }
            let Ok((path, m)) = entry else {
                status.skipped += 1;
                continue;
            };
            if m.file_attributes() & MASK != 0 {
                continue;
            }
            if m.is_dir() {
                todo.push_back(path);
                continue;
            }
            if !supported(&path) || !m.is_file() {
                continue;
            }
            status.scanned += 1;
            let Some(name) = path.to_str() else {
                status.skipped += 1;
                continue;
            };
            if keep.contains(name) {
                continue;
            }
            let file = match open_text(&path) {
                Ok(file) => file,
                Err(error) => {
                    if matches!(error.raw_os_error(), Some(32 | 33))
                        && let Some(queue) = busy.as_deref_mut()
                    {
                        queue.defer(&path, Instant::now());
                    }
                    status.skipped += 1;
                    continue;
                }
            };
            if let Some(queue) = busy.as_deref_mut() {
                queue.0.remove(&path);
            }
            let Some(version) = stamp(&file) else {
                status.skipped += 1;
                continue;
            };
            if !force
                && db
                    .prepare_cached("SELECT 1 FROM files WHERE path=?1 AND stamp=?2")
                    .map_err(err)?
                    .exists(params![name, version])
                    .map_err(err)?
            {
                keep.insert(name.to_owned());
                continue;
            }
            let Some(text) = crate::search_expr::read_text(&path) else {
                status.skipped += 1;
                continue;
            };
            if stamp(&file).as_ref() != Some(&version)
                || readable(&path).and_then(|f| stamp(&f)).as_ref() != Some(&version)
            {
                if let Some(queue) = busy.as_deref_mut() {
                    queue.defer(&path, Instant::now());
                }
                status.skipped += 1;
                continue;
            }
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            if revision(&tx)? != rev {
                return Err("索引任务已停止".into());
            }
            let replaced = tx
                .execute("DELETE FROM files WHERE path=?", [name])
                .map_err(err)?;
            tx.execute(
                "INSERT INTO files(path,stamp) VALUES(?,?)",
                params![name, version],
            )
            .map_err(err)?;
            tx.execute(
                "INSERT INTO body(rowid,text) VALUES(?,?)",
                params![tx.last_insert_rowid(), text],
            )
            .map_err(err)?;
            tx.commit().map_err(err)?;
            status.count += 1 - replaced;
            keep.insert(name.to_owned());
            changed += 1;
        }
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    if revision(&tx)? != rev {
        return Err("索引任务已停止".into());
    }
    if let Some(paths) = changes {
        // 仅走路径唯一索引的相等和前缀区间，避免每次保存都扫描全库。
        let mut q = tx
            .prepare("SELECT path FROM files WHERE path=?1 OR (path>=?2 AND path<?3)")
            .map_err(err)?;
        for path in paths {
            let Some(name) = path.to_str() else { continue };
            let stale = q
                .query_map(
                    params![name, format!("{name}\\"), format!("{name}]")],
                    |r| r.get::<_, String>(0),
                )
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            for old in stale {
                if !keep.contains(&old) {
                    tx.execute("DELETE FROM files WHERE path=?", [old])
                        .map_err(err)?;
                }
            }
        }
    } else {
        prune(&tx, |path| keep.contains(path))?;
    }
    tx.commit().map_err(err)?;
    let mut done = overview(db, dir)?;
    done.scanned = status.scanned;
    done.skipped = status.skipped;
    tracing::debug!(target:"luma_files::fulltext",incremental=changes.is_some(),count=done.count,changed,skipped=done.skipped,ms=start.elapsed().as_millis() as u64,"built");
    Ok(done)
}
fn execute(
    dir: &Path,
    action: Action,
    chosen: Option<PathBuf>,
    mut progress: impl FnMut(Overview),
) -> Result<Overview> {
    if action == Action::Status && !dir.join("text.db").exists() {
        return Ok(Overview::default());
    }
    if let Some(path) = &chosen
        && (!safe_root(path) || under(&key(path), &key(dir)))
    {
        return Err("请选择本机磁盘上的普通文件夹，不能选择卷根或云占位目录".into());
    }
    let mut db = open(dir)?;
    if action == Action::Status {
        return overview(&db, dir);
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let old = scopes(&tx)?;
    match &action {
        Action::Add(exclude) => {
            let path = chosen
                .as_deref()
                .and_then(Path::to_str)
                .ok_or("未选择文件夹")?;
            let k = key(Path::new(path));
            if old.iter().any(|(p, _)| key(Path::new(p)) == k) {
                return Err("该文件夹已在列表中".into());
            }
            let before = Scope::new(&old, dir);
            if *exclude && !before.allowed(&k) {
                return Err("请在已加入的文件夹内选择要排除的子目录".into());
            }
            if !*exclude && before.excluded.iter().any(|x| under(&k, x)) {
                return Err("该位置在排除范围内".into());
            }
            tx.execute("INSERT INTO scope VALUES(?,?)", params![path, exclude])
                .map_err(err)?;
        }
        Action::Remove(path) => {
            tx.execute("DELETE FROM scope WHERE path=?", [path])
                .map_err(err)?;
        }
        Action::Pause(on) => {
            tx.execute("UPDATE state SET paused=?", [on]).map_err(err)?;
        }
        Action::Clear => {
            tx.execute_batch("DELETE FROM files; DELETE FROM scope; UPDATE state SET paused=0;")
                .map_err(err)?;
        }
        _ => {}
    }
    tx.execute("UPDATE state SET rev=rev+1", []).map_err(err)?;
    let rev = revision(&tx)?;
    if matches!(action, Action::Remove(_) | Action::Add(true)) {
        let scope = Scope::new(&scopes(&tx)?, dir);
        prune(&tx, |p| scope.allowed(&key(Path::new(p))))?;
    }
    tx.commit().map_err(err)?;
    if action == Action::Clear {
        db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(err)?;
    }
    let info = overview(&db, dir)?;
    if info.paused || !info.folders.iter().any(|(_, skip)| !*skip) || action == Action::Clear {
        return Ok(info);
    }
    build(
        &mut db,
        dir,
        rev,
        action == Action::Rebuild,
        None,
        None,
        &mut progress,
    )
}
pub fn run(action: Action, owner: isize, progress: impl FnMut(Overview)) -> Result<Overview> {
    let dir = location().ok_or("无法定位本地应用数据")?;
    let path = if matches!(action, Action::Add(_)) {
        let Some(p) = pick(owner)? else {
            return execute(&dir, Action::Status, None, progress);
        };
        Some(p)
    } else {
        None
    };
    execute(&dir, action, path, progress)
}
fn pick(owner: isize) -> Result<Option<PathBuf>> {
    use windows::Win32::{Foundation::HWND, System::Com::*, UI::Shell::*};
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| "无法初始化文件夹选择器")?;
        let result = (|| -> windows::core::Result<PathBuf> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()?
                    | FOS_PICKFOLDERS
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_DONTADDTORECENT,
            )?;
            dialog.Show(Some(HWND(owner as *mut _)))?;
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string();
            CoTaskMemFree(Some(name.0.cast()));
            Ok(PathBuf::from(path?))
        })();
        CoUninitialize();
        match result {
            Ok(p) => Ok(Some(p)),
            Err(e) if e.code().0 as u32 == 0x800704c7 => Ok(None),
            Err(_) => Err("无法打开文件夹选择器".into()),
        }
    }
}
#[derive(Default)]
struct Maintenance {
    busy: RetryPaths,
    reconnect: RetryPaths,
    rev: Option<i64>,
    watches: Vec<(PathBuf, TreeWatch)>,
    probe: usize,
    next_probe: Option<Instant>,
    scope: Option<Scope>,
    pending: HashSet<PathBuf>,
    dirty: Option<(Instant, Instant)>,
    last: Option<Instant>,
    reset: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct RootId(u32, u32, u32);

fn root_id(root: &Path) -> Option<RootId> {
    if !safe_root(root) { return None; }
    directory_identity(root)
}

// 调用方先按各自的来源策略校验路径。
pub(crate) fn directory_identity(root: &Path) -> Option<RootId> {
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES};
    let f = File::options().access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(root).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info).ok()?; }
    (info.dwFileAttributes & (MASK | 16) == 16).then_some(RootId(
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow,
    ))
}

struct TreeWatch {
    id: RootId,
    source: Source,
}

enum Source {
    Detailed(file_engine::WatchSubscription),
    Root(RootSignal),
}

// 精细订阅满时仅保留变更信号，共用维护线程和增量校对队列。
struct RootSignal(HANDLE);

impl Drop for RootSignal {
    fn drop(&mut self) {
        unsafe { let _ = windows::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0); }
    }
}

impl RootSignal {
    fn open(root: &Path) -> Option<Self> {
        use windows::Win32::Storage::FileSystem::*;
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SECURITY;
        let path = windows::core::HSTRING::from(root.as_os_str());
        unsafe { FindFirstChangeNotificationW(&path, true, filter).ok().map(Self) }
    }

    fn changed(&self) -> std::result::Result<bool, ()> {
        use windows::Win32::{Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            Storage::FileSystem::FindNextChangeNotification, System::Threading::WaitForSingleObject};
        match unsafe { WaitForSingleObject(self.0, 0) } {
            WAIT_TIMEOUT => Ok(false),
            // 先续订，校对期间的新写入留到下一轮。
            WAIT_OBJECT_0 => unsafe { FindNextChangeNotification(self.0) }.map(|_| true).map_err(|_| ()),
            _ => Err(()),
        }
    }
}

fn subscribe(root: &Path, dir: &Path) -> Option<TreeWatch> {
    let id = root_id(root)?;
    let source = match file_engine::watch_tree(root.to_owned()) {
        Ok(w) => matches!(w.wait(Duration::from_millis(250)), Ok(Some(e)) if e.change == file_engine::DirectoryChange::Ready)
            .then_some(Source::Detailed(w)),
        // 根级信号不带文件名，不能用它监视索引数据库自身。
        Err(file_engine::Error::Busy) if !under(&key(dir), &key(root)) => {
            RootSignal::open(root).map(Source::Root)
        }
        Err(_) => None,
    }?;
    (root_id(root)? == id).then_some(TreeWatch { id, source })
}

impl Maintenance {
    fn report(&self) -> Option<TextHealth> {
        let scope = self.scope.as_ref()?;
        let watched: HashMap<_, _> = self.watches.iter().map(|(p, w)| {
            let mode = match w.source {
                Source::Detailed(_) => TextMode::Files,
                Source::Root(_) => TextMode::Folder,
            };
            (key(p), mode)
        }).collect();
        let waiting: HashSet<_> = self.reconnect.0.keys().map(|p| key(p)).collect();
        // 使用与数据库相同的包含目录顺序，不通过管道暴露路径。
        let roots = scope.roots.iter().map(|p| {
            Path::new(p).ancestors().find_map(|a| watched.get(a.to_str()?).copied())
                .unwrap_or_else(|| if waiting.contains(p) { TextMode::Waiting } else { TextMode::Periodic })
        }).collect();
        Some(TextHealth { revision: self.rev?, roots, busy: self.busy.0.len() })
    }

    fn tick(&mut self, db: &mut Connection, dir: &Path) -> Result<()> {
        use file_engine::DirectoryChange::*;
        let rev = revision(db)?;
        let now = Instant::now();
        let periodic = self
            .last
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(900));
        if self.rev != Some(rev) || periodic {
            let mut info = overview(db, dir)?;
            // 保留有效精细订阅，避免刷新时旧线程尚未退出导致所有根都降级。
            let mut existing = std::mem::take(&mut self.watches);
            existing.retain(|(_, w)| matches!(w.source, Source::Detailed(_)));
            *self = Self {
                rev: Some(rev),
                last: Some(now),
                ..Self::default()
            };
            if info.paused {
                return Ok(());
            }
            let scope = Scope::new(&info.folders, dir);
            if scope.roots.is_empty() {
                return Ok(());
            }
            let db_key = key(dir);
            info.folders.sort_by_cached_key(|(p, _)| !under(&db_key, &key(Path::new(p))));
            for (name, skip) in info.folders {
                if skip {
                    continue;
                }
                let root = PathBuf::from(name);
                let k = key(&root);
                if !scope.allowed(&k)
                    || self.watches.iter().any(|(p, _)| under(&k, &key(p)))
                {
                    continue;
                }
                if let Some(i) = existing.iter().position(|(p, w)| *p == root && root_id(p).as_ref() == Some(&w.id)) {
                    self.watches.push(existing.swap_remove(i));
                } else if let Some(w) = subscribe(&root, dir) {
                    self.watches.push((root, w));
                } else {
                    self.reconnect.defer(&root, Instant::now());
                }
            }
            tracing::debug!(target:"luma_files::fulltext",watching=self.watches.len(),signals=self.watches.iter().filter(|(_,w)|matches!(w.source,Source::Root(_))).count(),roots=scope.roots.len(),"watch");
            drop(existing);
            self.scope = Some(scope);
            return build(db, dir, rev, false, None, Some(&mut self.busy), &mut |_| {}).map(|_| ());
        }
        let Some(scope) = &self.scope else {
            return Ok(());
        };
        // 根目录移走后旧句柄仍可能正常收件，每轮至多核对一个目录。
        if !self.watches.is_empty() && self.next_probe.is_none_or(|due| now >= due) {
            let n = self.watches.len();
            let i = self.probe % n;
            self.probe = i + 1;
            self.next_probe = Some(now + Duration::from_millis((10_000 / n as u64).max(250)));
            let (p, w) = &self.watches[i];
            if root_id(p).as_ref() != Some(&w.id) {
                let (root, _) = self.watches.remove(i);
                self.reconnect.defer(&root, now);
                self.pending.insert(root);
                self.dirty.get_or_insert((now, now)).1 = now;
                tracing::debug!(target:"luma_files::fulltext","root changed");
            }
        }
        self.watches.retain(|(root, w)| {
            let w = match &w.source {
                Source::Detailed(w) => w,
                Source::Root(signal) => {
                    let changed = signal.changed();
                    if changed == Ok(false) { return true; }
                    if changed.is_err() {
                        self.reconnect.defer(root, now);
                    }
                    self.pending.insert(root.clone());
                    self.dirty.get_or_insert((now, now)).1 = now;
                    return changed.is_ok();
                }
            };
            for _ in 0..256 {
                let event = match w.try_next() {
                    Ok(Some(e)) => e.change,
                    Ok(None) => break,
                    Err(_) => {
                        self.reconnect.defer(root, now);
                        self.pending.insert(root.clone());
                        self.dirty.get_or_insert((now, now)).1 = now;
                        return false;
                    }
                };
                let mut record = |name: std::ffi::OsString| {
                    let path = if name.is_empty() {
                        root.clone()
                    } else {
                        root.join(name)
                    };
                    if scope.allowed(&key(&path)) {
                        if self.pending.len() < 512 {
                            self.pending.insert(path);
                        } else {
                            self.reset = true;
                        }
                        self.dirty.get_or_insert((now, now)).1 = now;
                    }
                };
                match event {
                    Ready => (),
                    ResetRequired => self.reset = true,
                    Renamed { from, to } => {
                        // 仅大小写变化时旧名仍能打开，枚举父级获得实际拼写。
                        if key(Path::new(&from)) == key(Path::new(&to)) {
                            record(
                                Path::new(&to)
                                    .parent()
                                    .unwrap_or(Path::new(""))
                                    .as_os_str()
                                    .to_owned(),
                            );
                        } else {
                            record(from);
                            record(to);
                        }
                    }
                    Upserted(name) | Removed(name) => record(name),
                }
            }
            true
        });
        // 每轮最多重连一个根。先订阅再扫描，覆盖断开期间的新增、移动和删除。
        let retry = self.reconnect.due(now).next().cloned();
        if let Some(root) = retry {
            let k = key(&root);
            if !scope.allowed(&k) || self.watches.iter().any(|(p, _)| under(&k, &key(p))) {
                self.reconnect.0.remove(&root);
            } else if let Some(watch) = subscribe(&root, dir) {
                self.reconnect.0.remove(&root);
                self.watches.push((root.clone(), watch));
                self.pending.insert(root);
                self.dirty.get_or_insert((now, now)).1 = now;
                tracing::debug!(target:"luma_files::fulltext",watching=self.watches.len(),waiting=self.reconnect.0.len(),"watch restored");
            } else {
                self.reconnect.defer(&root, now);
            }
        }
        if self.reset {
            self.dirty.get_or_insert((now, now));
        }
        let ready = self.dirty.is_some_and(|(first, last)| {
            now.duration_since(last) >= Duration::from_millis(400)
                || now.duration_since(first) >= Duration::from_secs(3)
        });
        let mut paths = if ready {
            self.dirty = None;
            std::mem::take(&mut self.pending)
        } else {
            HashSet::new()
        };
        let full = ready && std::mem::take(&mut self.reset);
        let retry_count = self.busy.due(now).count();
        if !full {
            paths.extend(self.busy.due(now).cloned());
            if paths.is_empty() {
                return Ok(());
            }
        }
        build(db, dir, rev, false, (!full).then_some(&paths), Some(&mut self.busy), &mut |_| {})?;
        // 已消失、已排除或不再支持的文件不会续期。
        self.busy.0.retain(|_, (due, _)| *due > now);
        if retry_count != 0 || !self.busy.0.is_empty() {
            tracing::debug!(target:"luma_files::fulltext",retry_count,waiting=self.busy.0.len(),"busy files");
        }
        Ok(())
    }
}

static HEALTH: std::sync::Mutex<Option<TextHealth>> = std::sync::Mutex::new(None);

pub fn health() -> Option<TextHealth> {
    HEALTH.lock().ok()?.clone()
}

fn publish(report: Option<TextHealth>) {
    if let Ok(mut current) = HEALTH.lock() { *current = report; }
}

pub fn maintain(stop: impl Fn() -> bool) {
    let Some(dir) = location() else { return };
    let mut retry_secs = 2u64;
    while !stop() {
        let exists = dir.join("text.db").exists();
        if exists && let Ok(mut db) = open(&dir) {
            let mut service = Maintenance::default();
            let mut next_report = Instant::now();
            while !stop() {
                let previous = service.rev;
                if service.tick(&mut db, &dir).is_err() {
                    publish(None);
                    // 范围调整直接换订阅，磁盘或数据库故障逐步退避。
                    if service
                        .rev
                        .is_some_and(|old| revision(&db).is_ok_and(|new| new != old))
                    {
                        service = Maintenance::default();
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    }
                    break;
                }
                if previous != service.rev || Instant::now() >= next_report {
                    publish(service.report());
                    next_report = Instant::now() + Duration::from_secs(2);
                }
                retry_secs = 2;
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        publish(None);
        if !exists {
            retry_secs = 2;
        }
        for _ in 0..retry_secs * 4 {
            if stop() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if exists {
            retry_secs = (retry_secs * 2).min(300);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_backoff_is_bounded_and_not_postponed_by_noise() {
        let mut q = RetryPaths::default();
        let p = Path::new("doc.txt");
        let mut t = Instant::now();
        for delay in [1, 3, 10, 30, 90, 300, 300] {
            q.defer(p, t);
            q.defer(p, t + Duration::from_millis(100));
            t += Duration::from_secs(delay);
            assert_eq!(q.due(t - Duration::from_millis(1)).count(), 0);
            assert_eq!(q.due(t).count(), 1);
        }
        for i in 0..600 {
            q.defer(Path::new(&format!("doc{i}.txt")), t);
        }
        assert_eq!(q.0.len(), RetryPaths::LIMIT);
    }

    #[test]
    #[ignore = "固定 Windows 客机临时文件"]
    fn overflow_roots_follow_changes_and_pause() {
        use std::fs;
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("overflow");
        let dir = root.join("db");
        let mut db = open(&dir).unwrap();
        for i in 0..36 {
            let path = root.join(format!("scope{i:02}"));
            fs::create_dir_all(path.join("nested")).unwrap();
            db.execute("INSERT INTO scope VALUES(?,0)", [path.to_str().unwrap()]).unwrap();
        }
        let mut service = Maintenance::default();
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(service.watches.len(), 36);
        let signals = service.watches.iter().filter(|(_, w)| matches!(w.source, Source::Root(_))).count();
        assert!(signals >= 4);
        let mut info = overview(&db, &dir).unwrap();
        info.attach(service.report());
        assert_eq!(info.mode_label(0), "逐项更新");
        assert_eq!(info.mode_label(35), "变更后校对目录");
        info.revision += 1;
        info.attach(service.report());
        assert!(info.health.is_none());
        assert!(subscribe(&root, &dir).is_none());
        eprintln!("roots=36 signals={signals}");
        assert!(service.reconnect.0.is_empty());
        let a = root.join("scope35/nested/a.txt");
        let b = root.join("scope34/nested/b.txt");
        let mut wait = |expected: Option<(&Path, &str)>| {
            let start = Instant::now();
            loop {
                service.tick(&mut db, &dir).unwrap();
                let ready = match expected {
                    Some((p, word)) => overview(&db, &dir).unwrap().count == 1 &&
                        Lookup::at(&dir).unwrap().contains(p, word) == Some(true),
                    None => overview(&db, &dir).unwrap().count == 0,
                };
                if ready { break; }
                assert!(start.elapsed() < Duration::from_secs(8), "expected={expected:?} count={} pending={}", overview(&db, &dir).unwrap().count, service.pending.len());
                std::thread::sleep(Duration::from_millis(80));
            }
            eprintln!("stage={expected:?} elapsed={:?}", start.elapsed());
        };
        fs::write(&a, "alpha").unwrap();
        wait(Some((&a, "alpha")));
        fs::write(&a, "second").unwrap();
        wait(Some((&a, "second")));
        fs::rename(&a, &b).unwrap();
        wait(Some((&b, "second")));
        fs::rename(&b, root.join("outside.txt")).unwrap();
        wait(None);
        service.last = None;
        service.tick(&mut db, &dir).unwrap();
        let old = root.join("scope00");
        let new_file = old.join("replacement.txt");
        fs::rename(&old, root.join("moved")).unwrap();
        fs::create_dir(&old).unwrap();
        fs::write(&new_file, "replacement").unwrap();
        service.probe = 0;
        service.next_probe = None;
        let start = Instant::now();
        loop {
            service.tick(&mut db, &dir).unwrap();
            if service.watches.len() == 36 && Lookup::at(&dir).unwrap().contains(&new_file, "replacement") == Some(true) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(80));
        }
        assert_eq!(service.watches.len(), 36);
        execute(&dir, Action::Pause(true), None, |_| {}).unwrap();
        service.tick(&mut db, &dir).unwrap();
        assert!(service.watches.is_empty());
        assert!(service.pending.is_empty());
    }

    #[test]
    #[ignore = "固定 Windows 客机临时文件"]
    fn missing_root_recovers_and_watches_again() {
        use std::fs;
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("text-return");
        let dir = root.join("db");
        let docs = root.join("docs");
        let away = root.join("away");
        let p = docs.join("doc.txt");
        fs::create_dir_all(&docs).unwrap();
        fs::write(&p, "before").unwrap();
        execute(&dir, Action::Add(false), Some(docs.clone()), |_| {}).unwrap();
        fs::rename(&docs, &away).unwrap();
        let mut db = open(&dir).unwrap();
        let mut service = Maintenance::default();
        service.tick(&mut db, &dir).unwrap();
        assert!(service.reconnect.0.contains_key(&docs));
        assert_eq!(service.report().unwrap().roots, [TextMode::Waiting]);
        assert!(service.watches.is_empty());
        fs::write(away.join("doc.txt"), "returned").unwrap();
        fs::rename(&away, &docs).unwrap();
        for expected in ["returned", "live"] {
            if expected == "live" {
                fs::write(&p, expected).unwrap();
            }
            let start = Instant::now();
            loop {
                service.tick(&mut db, &dir).unwrap();
                if Lookup::at(&dir).unwrap().contains(&p, expected) == Some(true) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(8), "{expected}");
                std::thread::sleep(Duration::from_millis(80));
            }
            assert_eq!(service.watches.len(), 1);
            assert!(service.reconnect.0.is_empty());
        }
    }

    #[test]
    #[ignore = "固定 Windows 客机临时文件"]
    fn busy_file_returns_without_a_second_notification() {
        use std::fs;
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("busy-text");
        let dir = root.join("db");
        let docs = root.join("docs");
        fs::create_dir_all(&docs).unwrap();
        let path = docs.join("notes.txt");
        fs::write(&path, "original").unwrap();
        execute(&dir, Action::Add(false), Some(docs.clone()), |_| {}).unwrap();
        let mut db = open(&dir).unwrap();
        let mut service = Maintenance::default();
        service.tick(&mut db, &dir).unwrap();
        service.watches.clear();
        fs::write(&path, "revised").unwrap();
        let hold = || File::options().read(true).share_mode(0).open(&path).unwrap();
        let lock = hold();
        let simulate_change = |s: &mut Maintenance| {
            s.pending.insert(path.clone());
            let earlier = Instant::now() - Duration::from_secs(1);
            s.dirty = Some((earlier, earlier));
        };
        simulate_change(&mut service);
        service.tick(&mut db, &dir).unwrap();
        assert!(service.busy.0.contains_key(&path));
        assert_eq!(Lookup::at(&dir).unwrap().contains(&path, "original"), None);
        drop(lock);
        std::thread::sleep(Duration::from_millis(1100));
        service.tick(&mut db, &dir).unwrap();
        assert!(service.busy.0.is_empty());
        let mut lookup = Lookup::at(&dir).unwrap();
        assert_eq!(lookup.contains(&path, "revised"), Some(true));
        assert_eq!(lookup.contains(&path, "original"), Some(false));
        let lock = hold();
        simulate_change(&mut service);
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(service.busy.0.len(), 1);
        execute(&dir, Action::Pause(true), None, |_| {}).unwrap();
        service.tick(&mut db, &dir).unwrap();
        assert!(service.busy.0.is_empty());
        drop(lock);
        execute(&dir, Action::Pause(false), None, |_| {}).unwrap();
        let lock = hold();
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(service.busy.0.len(), 1);
        drop(lock);
        execute(&dir, Action::Remove(docs.to_str().unwrap().into()), None, |_| {}).unwrap();
        service.tick(&mut db, &dir).unwrap();
        assert!(service.busy.0.is_empty());
        assert_eq!(overview(&db, &dir).unwrap().count, 0);
    }

    #[test]
    fn scopes_stop_at_component_boundaries() {
        let scope = Scope::new(
            &[
                (r"C:\Docs".into(), false),
                (r"C:\Docs\Private".into(), true),
            ],
            Path::new(r"C:\Docs\Cache"),
        );
        for p in [r"c:\docs", r"c:\docs\private2", r"c:\docs\资料\a.txt"] {
            assert!(scope.allowed(p));
        }
        for p in [r"c:\docs2", r"c:\docs\private\a", r"c:\docs\cache\text.db"] {
            assert!(!scope.allowed(p));
        }
    }
    #[test]
    #[ignore = "固定 Windows 客机临时文件"]
    fn persistent_body_lifecycle() {
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("fulltext");
        let dir = root.join("data");
        let docs = root.join("资料");
        let sub = docs.join("私有");
        std::fs::create_dir_all(&sub).unwrap();
        let first = docs.join("sample.txt");
        let second = sub.join("sample.txt");
        std::fs::write(&first, "离散数学 · A \"quoted\" word").unwrap();
        std::fs::write(&second, "other").unwrap();
        let task = |a, p| execute(&dir, a, p, |_| {}).unwrap();
        let status = task(Action::Add(false), Some(docs.clone()));
        assert_eq!(status.count, 2);
        let mut l = Lookup::at(&dir).unwrap();
        for phrase in ["散数", "离散数学", "a \"quoted\"", "学", " · "] {
            assert_eq!(l.contains(&first, phrase), Some(true), "{phrase}");
        }
        assert_eq!(l.contains(&first, "not here"), Some(false));
        assert_eq!(task(Action::Add(true), Some(sub.clone())).count, 1);
        assert_eq!(l.contains(&second, "other"), None);
        assert!(task(Action::Pause(true), None).paused);
        std::fs::write(&first, "新内容").unwrap();
        assert_eq!(l.contains(&first, "离散数学"), None);
        assert!(!task(Action::Pause(false), None).paused);
        assert_eq!(l.contains(&first, "新内容"), Some(true));
        assert_eq!(
            task(Action::Remove(sub.to_str().unwrap().into()), None).count,
            2
        );
        std::fs::rename(&second, sub.join("moved.txt")).unwrap();
        assert_eq!(task(Action::Rebuild, None).count, 2);
        assert_eq!(l.contains(&second, "other"), None);
        assert_eq!(
            task(Action::Remove(docs.to_str().unwrap().into()), None).count,
            0
        );
        assert_eq!(task(Action::Clear, None).count, 0);
        assert!(first.exists());
    }
    #[test]
    #[ignore = "固定 Windows 客机临时文件"]
    fn live_tree_changes() {
        use std::fs;
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("watch-live");
        let dir = root.join("db");
        let docs = root.join("资料");
        let nested = docs.join("sub");
        let blocked = docs.join("private");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&blocked).unwrap();
        let task = |a, p| execute(&dir, a, p, |_| {}).unwrap();
        task(Action::Add(false), Some(docs.clone()));
        task(Action::Add(true), Some(blocked.clone()));
        let mut db = open(&dir).unwrap();
        let mut service = Maintenance::default();
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(service.watches.len(), 1);
        let mut step = |label: &str, paths: &[(&Path, &str)]| {
            let start = Instant::now();
            loop {
                service.tick(&mut db, &dir).unwrap();
                let mut lookup = Lookup::at(&dir).unwrap();
                let count = overview(&db, &dir).unwrap().count;
                if count == paths.len()
                    && paths
                        .iter()
                        .all(|(p, q)| lookup.contains(p, q) == Some(true))
                {
                    println!("{label} count={count} ms={}", start.elapsed().as_millis());
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(8),
                    "{label} count={count}"
                );
                std::thread::sleep(Duration::from_millis(80));
            }
        };
        let a = nested.join("中文.txt");
        let b = nested.join("第二版.txt");
        fs::write(&a, "alpha").unwrap();
        fs::write(blocked.join("ignored.txt"), "private").unwrap();
        step("created", &[(&a, "alpha")]);
        for i in 0..30 {
            fs::write(&a, format!("revision {i}")).unwrap();
        }
        step("updated", &[(&a, "revision 29")]);
        fs::rename(&a, &b).unwrap();
        step("renamed", &[(&b, "revision 29")]);
        let upper = nested.join("第二版.TXT");
        fs::rename(&b, &upper).unwrap();
        step("case_only", &[(&upper, "revision 29")]);
        let b = upper;
        let incoming = root.join("incoming");
        fs::create_dir_all(&incoming).unwrap();
        fs::write(incoming.join("child.txt"), "book").unwrap();
        let moved = docs.join("moved");
        fs::rename(&incoming, &moved).unwrap();
        step(
            "incoming",
            &[(&b, "revision 29"), (&moved.join("child.txt"), "book")],
        );
        fs::rename(&moved, &incoming).unwrap();
        step("outgoing", &[(&b, "revision 29")]);
        fs::rename(&b, blocked.join("excluded.txt")).unwrap();
        step("excluded", &[]);
        task(Action::Pause(true), None);
        service.tick(&mut db, &dir).unwrap();
        assert!(service.watches.is_empty());
        fs::write(&a, "resume").unwrap();
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(overview(&db, &dir).unwrap().count, 0);
        task(Action::Pause(false), None);
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(service.watches.len(), 1);
        assert_eq!(Lookup::at(&dir).unwrap().contains(&a, "resume"), Some(true));
        service.reset = true;
        service.dirty = Some((Instant::now() - Duration::from_secs(4), Instant::now()));
        fs::rename(&a, root.join("removed.txt")).unwrap();
        service.tick(&mut db, &dir).unwrap();
        assert_eq!(overview(&db, &dir).unwrap().count, 0);
        println!("pause resume overflow recovery ok");
    }
}
