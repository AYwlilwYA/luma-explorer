//! 文件名主库共享预算。日志按读快照生命周期单独归并。
use crate::{Engine, Error, index::Index, ntfs::Location, worker::writer_lock};
use rusqlite::Connection;
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};

pub const VOLUME_INDEX_LIMIT: u64 = 8 << 30;
const DAY: u64 = 86400;

fn volume_cache(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name.len() == 8
        && name.starts_with("mft-")
        && name.ends_with(".db")
        && name.as_bytes()[4].is_ascii_lowercase()
}

fn size(db: &Connection) -> Result<u64, Error> {
    let pages: u64 = db.pragma_query_value(None, "page_count", |r| r.get(0))?;
    let page: u64 = db.pragma_query_value(None, "page_size", |r| r.get(0))?;
    Ok(pages.saturating_mul(page))
}

pub(crate) struct Budget(Option<(PathBuf, u64)>);
impl Budget {
    pub(crate) fn enter(db: &Connection) -> Result<Self, Error> {
        let Some(path) = db.path().map(PathBuf::from).filter(|p| volume_cache(p)) else {
            return Ok(Self(None));
        };
        Ok(Self(Some((path, size(db)?))))
    }
    // 只有增长的事务在提交前短暂串行。计入别卷已提交但仍在 WAL 中的页。
    pub(crate) fn check_growth(&self, db: &Connection) -> Result<Option<File>, Error> {
        self.check_limit(db, VOLUME_INDEX_LIMIT)
    }

    fn check_limit(&self, db: &Connection, limit: u64) -> Result<Option<File>, Error> {
        let Some((path, prior)) = &self.0 else {
            return Ok(None);
        };
        let mut used = size(db)?;
        if used <= *prior {
            return Ok(None);
        }
        let dir = path.parent().ok_or(Error::InvalidInput)?;
        let lock = dir.join("volume-budget");
        let deadline = std::time::Instant::now() + Duration::from_millis(500);
        let gate = loop {
            match writer_lock(&lock) {
                Ok(file) => break file,
                Err(Error::Io(e))
                    if e.raw_os_error() == Some(32) && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(8))
                }
                Err(e) => return Err(e),
            }
        };
        for item in fs::read_dir(dir)? {
            let item = item?;
            let other = item.path();
            if other == *path || !volume_cache(&other) || !item.file_type()?.is_file() {
                continue;
            }
            let bytes = item.metadata()?.len();
            let committed = if other.with_extension("db-wal").try_exists()? {
                let reader = Connection::open_with_flags(
                    &other,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )?;
                reader.busy_timeout(Duration::ZERO)?;
                size(&reader)?
            } else {
                0
            };
            used = used.saturating_add(bytes.max(committed));
        }
        if used > limit {
            tracing::warn!(used, limit, "volume index growth deferred");
            return Err(Error::Windows(1816));
        }
        Ok(Some(gate))
    }
}

fn eligible(days: u64, pressured: bool) -> bool {
    days >= if pressured { 7 } else { 30 }
}

impl Engine {
    /// 只回收已离线的自有文件名库，在线卷即使换盘符也保留。
    pub fn retire_inactive_index(path: &Path, pressured: bool) -> Result<bool, Error> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or(Error::InvalidInput)?
            .join("LumaShell")
            .join("file-engine");
        if !path.is_absolute() || !volume_cache(path) || path.parent() != Some(root.as_path()) {
            return Err(Error::InvalidInput);
        }
        let _guard = writer_lock(path)?;
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file()
            || meta.file_attributes() & 0x400 != 0
            || fs::symlink_metadata(&root)?.file_attributes() & 0x400 != 0
        {
            return Ok(false);
        }
        let days = meta.modified()?.elapsed().unwrap_or_default().as_secs() / DAY;
        if !eligible(days, pressured) {
            return Ok(false);
        }
        let Some(saved) = Index::open_reader(path)?.checkpoint()? else {
            return Ok(false);
        };
        if !saved
            .volume
            .to_ascii_lowercase()
            .starts_with(r"\\?\volume{")
        {
            return Ok(false);
        }
        let mask = unsafe { GetLogicalDrives() };
        if mask == 0 {
            return Ok(false);
        }
        for (i, drive) in ('A'..='Z').enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            let root = windows::core::HSTRING::from(format!("{drive}:\\"));
            if unsafe { GetDriveTypeW(&root) } == 4 {
                continue;
            }
            match Location::resolve(drive) {
                Ok(location) if location.identity() == saved.volume => return Ok(false),
                Ok(_) | Err(Error::Unsupported) => {}
                Err(_)
                    if drive as u8
                        == path.file_name().unwrap().as_encoded_bytes()[4].to_ascii_uppercase() =>
                {
                    return Ok(false);
                }
                Err(_) => {}
            }
        }
        // 不拆散活跃的 SQLite 文件组。只读检查可能创建空旁文件，交给 SQLite 正常关闭。
        if path.with_extension("db-wal").try_exists()?
            || path.with_extension("db-shm").try_exists()?
        {
            Index::checkpoint_idle(path)?;
        }
        if path.with_extension("db-wal").try_exists()?
            || path.with_extension("db-shm").try_exists()?
        {
            return Ok(false);
        }
        let handle = fs::OpenOptions::new().read(true).share_mode(0).open(path)?;
        if handle.metadata()?.modified()? != meta.modified()?
            || unsafe { GetLogicalDrives() } != mask
        {
            return Ok(false);
        }
        drop(handle);
        crate::operations::recycle(
            path,
            &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )?;
        tracing::info!(
            bytes = meta.len(),
            days,
            "inactive index sent to recycle bin"
        );
        Ok(true)
    }
}

#[test]
fn index_budget_limits_only_volume_caches() {
    assert!(volume_cache(Path::new("mft-j.db")));
    for name in [
        "mft-1.db",
        "mft-j.db-wal",
        "undo-journal.db",
        "mft-j.db.bak",
    ] {
        assert!(!volume_cache(Path::new(name)));
    }
    assert!(!eligible(6, true) && eligible(7, true));
    assert!(!eligible(29, false) && eligible(30, false));
}

#[test]
fn index_budget_rejects_uncommitted_growth_and_allows_same_size_updates() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE sample (id INTEGER PRIMARY KEY)")
        .unwrap();
    let base = size(&db).unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local")
        .join("quota-test")
        .join("mft-x.db");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let budget = Budget(Some((path, base)));
    let tx = db.transaction().unwrap();
    tx.execute_batch("CREATE TABLE over_limit (data BLOB)")
        .unwrap();
    assert!(matches!(
        budget.check_limit(&tx, base),
        Err(Error::Windows(1816))
    ));
    tx.rollback().unwrap();
    assert_eq!(size(&db).unwrap(), base);
    db.execute_batch("INSERT INTO sample VALUES(1)").unwrap();
    assert!(budget.check_limit(&db, base).unwrap().is_none());
}
