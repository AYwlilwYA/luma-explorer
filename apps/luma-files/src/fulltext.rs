//! 仅对用户指定的本地范围建立正文索引。搜索仍按当前文件权限和版本核对。
use rusqlite::{Connection, params};
use std::{
    collections::{HashSet, VecDeque},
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
        PRAGMA max_page_count=131072;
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
fn overview(db: &Connection, _dir: &Path) -> Result<Overview> {
    Ok(Overview {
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
fn readable(path: &Path) -> Option<File> {
    File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()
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
    progress: &mut impl FnMut(Overview),
) -> Result<Overview> {
    let mut status = overview(db, dir)?;
    let scope = Scope::new(&status.folders, dir);
    let mut todo = VecDeque::new();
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
    let mut visited = HashSet::new();
    let mut keep = HashSet::new();
    let start = Instant::now();
    let mut last = start;
    let mut changed = 0;
    progress(status.clone());
    while let Some(folder) = todo.pop_front() {
        let k = key(&folder);
        if !scope.allowed(&k)
            || !visited.insert(k)
            || !folder
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && m.file_attributes() & MASK == 0)
        {
            continue;
        }
        let Ok(entries) = folder.read_dir() else {
            status.skipped += 1;
            continue;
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
            let Ok(entry) = entry else {
                status.skipped += 1;
                continue;
            };
            let path = entry.path();
            let Ok(m) = entry.metadata() else {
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
            let Some(file) = readable(&path) else {
                status.skipped += 1;
                continue;
            };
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
    prune(&tx, |path| keep.contains(path))?;
    tx.commit().map_err(err)?;
    let mut done = overview(db, dir)?;
    done.scanned = status.scanned;
    done.skipped = status.skipped;
    tracing::debug!(target:"luma_files::fulltext",count=done.count,changed,skipped=done.skipped,ms=start.elapsed().as_millis() as u64,"built");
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
    build(&mut db, dir, rev, action == Action::Rebuild, &mut progress)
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
pub fn maintain() {
    let Some(dir) = location() else { return };
    if !dir.join("text.db").exists() {
        return;
    }
    let Ok(mut db) = open(&dir) else { return };
    let Ok(rev) = revision(&db) else { return };
    let Ok(info) = overview(&db, &dir) else {
        return;
    };
    if info.paused || info.folders.is_empty() {
        return;
    }
    let _ = build(&mut db, &dir, rev, false, &mut |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
