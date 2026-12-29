use crate::Error;
use crate::record::{
    DIRECTORY, FILE_DELETE, HARD_LINK_CHANGE, RENAME_NEW, RENAME_OLD, Record, is_root,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const APPLICATION_ID: i32 = 0x4b53_4645;
const SCHEMA_VERSION: i32 = 2;
// 只限制日志复用后的保留量。大事务和活跃读者仍可暂时超过此值。
pub(crate) const WAL_RETAIN_BYTES: i64 = 8 * 1024 * 1024;
const LINK_SCHEMA: &str = "
CREATE UNIQUE INDEX entries_by_file ON entries(file_id, parent, name);
CREATE TABLE pending_links(file_id INTEGER PRIMARY KEY, attempts INTEGER NOT NULL DEFAULT 0);";
const SCHEMA: &str = "
CREATE TABLE entries (
    id INTEGER PRIMARY KEY,
    file_id INTEGER NOT NULL,
    parent INTEGER NOT NULL,
    name BLOB NOT NULL,
    folded TEXT NOT NULL,
    attributes INTEGER NOT NULL
);
CREATE VIRTUAL TABLE names USING fts5(folded, content='entries', content_rowid='id', tokenize='trigram case_sensitive 1');
CREATE TABLE checkpoint (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    volume TEXT NOT NULL,
    journal INTEGER NOT NULL,
    next_usn INTEGER NOT NULL,
    version INTEGER NOT NULL,
    as_of INTEGER NOT NULL
);";

const NAME_ORDER: &str = "CREATE INDEX entries_by_name ON entries (folded, id)";

const TRIGGERS: &str = "
CREATE TRIGGER entries_add AFTER INSERT ON entries BEGIN
    INSERT INTO names(rowid, folded) VALUES (new.id, new.folded);
END;
CREATE TRIGGER entries_remove AFTER DELETE ON entries BEGIN
    INSERT INTO names(names, rowid, folded) VALUES ('delete', old.id, old.folded);
END;
CREATE TRIGGER entries_update AFTER UPDATE OF folded ON entries WHEN old.folded IS NOT new.folded BEGIN
    INSERT INTO names(names, rowid, folded) VALUES ('delete', old.id, old.folded);
    INSERT INTO names(rowid, folded) VALUES (new.id, new.folded);
END;";

const STORE_ENTRY: &str = "
INSERT INTO entries(file_id, parent, name, folded, attributes) VALUES (?1, ?2, ?3, ?4, ?5)
ON CONFLICT(file_id, parent, name) DO UPDATE SET attributes=excluded.attributes
WHERE attributes IS NOT excluded.attributes";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Match {
    Exact,
    Prefix,
    Contains,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub request_id: u64,
    pub name: String,
    pub matching: Match,
    pub limit: usize,
    pub cursor: Option<SearchCursor>,
    pub filter: SearchFilter,
    pub(crate) session: u64,
    pub(crate) scope_id: Option<(usize, u64)>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchFilter {
    pub within: Option<PathBuf>,
    pub exclude_attributes: u32,
    pub path_contains: Option<String>,
    pub extension: Option<String>,
    pub is_directory: Option<bool>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub modified_after: Option<SystemTime>,
    pub modified_before: Option<SystemTime>,
}

impl Query {
    pub fn by_name(
        request_id: u64,
        name: impl Into<String>,
        matching: Match,
        limit: usize,
    ) -> Self {
        Self {
            request_id,
            name: name.into(),
            matching,
            limit,
            cursor: None,
            filter: SearchFilter::default(),
            session: 0,
            scope_id: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SearchCursor {
    scope_id: Option<(usize, u64)>,
    session: u64,
    volume: String,
    version: u64,
    name: String,
    matching: Match,
    filter: SearchFilter,
    last_name: String,
    last_id: i64,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ItemRef {
    volume: String,
    id: u64,
    parent: u64,
    name: Vec<u16>,
}

impl ItemRef {
    pub(crate) fn same_file(&self, other: &Self) -> bool {
        self.id == other.id && self.volume == other.volume
    }
    pub(crate) fn from_native(volume: String, id: u64, parent: u64, name: Vec<u16>) -> Self {
        Self {
            volume,
            id,
            parent,
            name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub item: ItemRef,
    pub display_name: String,
    pub relative_path: PathBuf,
    pub is_directory: bool,
    pub attributes: u32,
}

#[derive(Clone, Debug)]
pub struct SearchPage {
    pub request_id: u64,
    pub snapshot_id: u64,
    pub as_of_unix_ms: u64,
    pub items: Vec<Entry>,
    pub next_cursor: Option<SearchCursor>,
    pub(crate) volume: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Checkpoint {
    pub volume: String,
    pub journal: u64,
    pub next_usn: i64,
    pub version: u64,
    pub as_of_unix_ms: u64,
}

// 预留系统与事务收尾空间，检查的是数据库所在卷，不是被扫描卷。
fn check_build_space(directory: Option<&Path>) -> Result<(), Error> {
    #[cfg(windows)]
    if let Some(dir) = directory {
        use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};
        let mut free = 0;
        let path = HSTRING::from(dir.as_os_str());
        unsafe { GetDiskFreeSpaceExW(&path, Some(&mut free), None, None) }
            .map_err(|_| std::io::Error::last_os_error())?;
        if free < 256 * 1024 * 1024 {
            return Err(Error::Windows(112));
        }
    }
    #[cfg(not(windows))]
    let _ = directory;
    Ok(())
}

pub(crate) struct Index(Connection);

impl Index {
    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, Error> {
        Self::initialize(Connection::open_in_memory()?)
    }

    #[cfg(windows)]
    pub(crate) fn open_writer(path: &Path) -> Result<Self, Error> {
        Self::initialize(Connection::open(path)?)
    }

    #[cfg(windows)]
    pub(crate) fn open_reader(path: &Path) -> Result<Self, Error> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_millis(200))?;
        let (id, version) = db_metadata(&db)?;
        if id != APPLICATION_ID || !matches!(version, 1 | SCHEMA_VERSION) {
            return Err(Error::UnexpectedDatabase);
        }
        Ok(Self(db))
    }

    fn initialize(db: Connection) -> Result<Self, Error> {
        db.busy_timeout(Duration::from_millis(500))?;
        db.pragma_update(None, "cache_size", -65_536)?;
        let txn = db.unchecked_transaction()?;
        match db_metadata(&txn)? {
            (APPLICATION_ID, SCHEMA_VERSION) => {}
            (APPLICATION_ID, 1) => {
                txn.execute_batch("ALTER TABLE entries ADD COLUMN file_id INTEGER NOT NULL DEFAULT 0;
                    UPDATE entries SET file_id = id;
                    UPDATE checkpoint SET next_usn = -1;")?;
                txn.execute_batch(LINK_SCHEMA)?;
                txn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
                tracing::info!("upgraded index to directory-entry identities");
            }
            (0, 0)
                if txn.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| {
                    row.get::<_, u32>(0)
                })? == 0 =>
            {
                txn.execute_batch(SCHEMA)?;
                txn.execute_batch(LINK_SCHEMA)?;
                txn.execute(NAME_ORDER, [])?;
                txn.execute_batch(TRIGGERS)?;
                txn.pragma_update(None, "application_id", APPLICATION_ID)?;
                txn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            _ => return Err(Error::UnexpectedDatabase),
        }
        txn.commit()?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "journal_size_limit", WAL_RETAIN_BYTES)?;
        Ok(Self(db))
    }

    // 休眠卷只合并已提交日志，不建表、不迁移、不改卷标识或 USN。
    #[cfg(windows)]
    pub(crate) fn checkpoint_idle(path: &Path) -> Result<(), Error> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::ZERO)?;
        let (id, schema) = db_metadata(&db)?;
        if id != APPLICATION_ID || !matches!(schema, 1 | SCHEMA_VERSION) {
            return Err(Error::UnexpectedDatabase);
        }
        let before = checkpoint(&db)?.ok_or(Error::UnexpectedDatabase)?;
        if before.volume.is_empty() { return Err(Error::UnexpectedDatabase); }
        let (busy, pages): (i32, i32) = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [],
            |r| Ok((r.get(0)?, r.get(1)?)))?;
        if busy != 0 || pages != 0 { return Err(Error::Busy); }
        if checkpoint(&db)?.as_ref() != Some(&before) { return Err(Error::OutcomeUnknown); }
        Ok(())
    }

    // 仅由持写入锁的索引线程调用。由 SQLite 判断是否仍有读者，绝不直接改动旁文件。
    #[cfg(windows)]
    pub(crate) fn trim_wal(&self) {
        let Some(path) = self.0.path().filter(|p| !p.is_empty()) else { return };
        let Ok(meta) = std::fs::metadata(format!("{path}-wal")) else { return };
        if meta.len() <= WAL_RETAIN_BYTES as u64 { return; }
        if self.0.busy_timeout(Duration::ZERO).is_err() { return; }
        let result = self.0.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get::<_, i32>(0));
        if self.0.busy_timeout(Duration::from_millis(500)).is_err() {
            tracing::warn!("index writer busy timeout restore failed");
        }
        match result {
            Ok(0) => tracing::debug!(previous_bytes = meta.len(), "index WAL truncated"),
            Ok(_) => tracing::debug!("index WAL trim deferred while busy"),
            Err(err) => tracing::warn!(code = ?err.sqlite_error_code(), "index WAL trim deferred"),
        }
    }

    pub(crate) fn checkpoint(&self) -> Result<Option<Checkpoint>, Error> {
        checkpoint(&self.0)
    }

    #[cfg(windows)]
    pub(crate) fn cancellable_search(
        &self,
        query: &Query,
        cancel: std::sync::Arc<AtomicBool>,
        visible: impl FnMut(&Path, &[(u64, u32)]) -> bool,
    ) -> Result<SearchPage, Error> {
        let interrupt = cancel.clone();
        self.0
            .progress_handler(2_000, Some(move || interrupt.load(Relaxed)));
        let result = self.search(query, &cancel, visible);
        self.0.progress_handler(0, None::<fn() -> bool>);
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        result
    }

    #[cfg(test)]
    pub(crate) fn replace<'a>(
        &mut self,
        volume: &str,
        journal: u64,
        next_usn: i64,
        records: impl IntoIterator<Item = &'a Record>,
    ) -> Result<Checkpoint, Error> {
        self.rebuild_transaction(volume, journal, None, |writer| {
            for record in records {
                writer.baseline(record)?;
            }
            Ok(next_usn)
        })
    }

    pub(crate) fn rebuild(
        &mut self,
        volume: &str,
        journal: u64,
        load: impl FnOnce(&mut RecordWriter<'_>) -> Result<i64, Error>,
    ) -> Result<Checkpoint, Error> {
        let directory = self.0.path().filter(|s| !s.is_empty())
            .and_then(|s| Path::new(s).parent()).filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_owned);
        check_build_space(directory.as_deref())?;
        self.rebuild_transaction(volume, journal, directory.as_deref(), load)
    }

    fn rebuild_transaction(
        &mut self,
        volume: &str,
        journal: u64,
        directory: Option<&Path>,
        load: impl FnOnce(&mut RecordWriter<'_>) -> Result<i64, Error>,
    ) -> Result<Checkpoint, Error> {
        #[cfg(windows)]
        let budget = crate::index_budget::Budget::enter(&self.0)?;
        let txn = self.0.transaction()?;
        let prior = checkpoint(&txn)?;
        txn.execute_batch(
            "DROP TRIGGER entries_add; DROP TRIGGER entries_remove;
            DROP TRIGGER entries_update; DROP INDEX entries_by_name; DELETE FROM entries; DELETE FROM pending_links;",
        )?;
        let next_usn = {
            let mut writer = RecordWriter::new(&txn)?;
            writer.build_directory = directory;
            load(&mut writer)?
        };
        check_build_space(directory)?;
        txn.execute(NAME_ORDER, [])?;
        check_build_space(directory)?;
        txn.execute("INSERT INTO names(names) VALUES ('rebuild')", [])?;
        txn.execute_batch(TRIGGERS)?;
        let version = prior.map_or(1, |current| current.version + 1);
        let committed = save_checkpoint(&txn, volume, journal, next_usn, version)?;
        #[cfg(windows)]
        let _reservation = budget.check_growth(&txn)?;
        txn.commit()?;
        #[cfg(windows)]
        self.trim_wal();
        Ok(committed)
    }

    pub(crate) fn apply<'a>(
        &mut self,
        volume: &str,
        journal: u64,
        start: i64,
        next: i64,
        records: impl IntoIterator<Item = &'a Record>,
        persist_cursor: bool,
    ) -> Result<Checkpoint, Error> {
        #[cfg(windows)]
        let budget = crate::index_budget::Budget::enter(&self.0)?;
        let txn = self.0.transaction()?;
        let current = checkpoint(&txn)?.ok_or(Error::JournalGap)?;
        if current.volume != volume || current.journal != journal || current.next_usn != start || next <= start {
            return Err(Error::JournalGap);
        }
        let (changed, scheduled) = {
            let mut writer = RecordWriter::new(&txn)?;
            for record in records {
                writer.change(record)?;
            }
            (writer.changed, writer.scheduled)
        };
        if !changed && !scheduled && !persist_cursor {
            return Ok(current);
        }
        let version = current.version + u64::from(changed);
        let committed = save_checkpoint(&txn, &current.volume, journal, next, version)?;
        #[cfg(windows)]
        let _reservation = budget.check_growth(&txn)?;
        txn.commit()?;
        Ok(committed)
    }

    pub(crate) fn pending_links(&self) -> Result<Vec<u64>, Error> {
        let mut stmt = self.0.prepare("SELECT file_id FROM pending_links ORDER BY attempts, file_id LIMIT 32")?;
        let ids = stmt.query_map([], |r| Ok(r.get::<_, i64>(0)? as u64))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    pub(crate) fn reconcile_links(
        &mut self,
        expected: &Checkpoint,
        resolved: &[(u64, Option<Vec<Record>>)],
    ) -> Result<Checkpoint, Error> {
        #[cfg(windows)]
        let budget = crate::index_budget::Budget::enter(&self.0)?;
        let txn = self.0.transaction()?;
        let current = checkpoint(&txn)?.ok_or(Error::JournalGap)?;
        if current.volume != expected.volume || current.journal != expected.journal
            || current.next_usn != expected.next_usn || current.version != expected.version
        {
            return Err(Error::JournalGap);
        }
        let changed = {
            let mut writer = RecordWriter::new(&txn)?;
            let mut prior = txn.prepare("SELECT parent, name FROM entries WHERE file_id=?1")?;
            for (id, links) in resolved {
                let Some(links) = links else {
                    txn.execute("UPDATE pending_links SET attempts=attempts+1 WHERE file_id=?1", [*id as i64])?;
                    continue;
                };
                if links.iter().any(|r| r.id != *id || !valid_component(&r.name) || r.attributes & DIRECTORY != 0) {
                    return Err(Error::InvalidRecord);
                }
                let old = prior.query_map([*id as i64], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                })?.collect::<Result<Vec<_>, _>>()?;
                for (parent, bytes) in old {
                    let name = utf16(&bytes)?;
                    if !links.iter().any(|link| link.parent == parent as u64 && link.name == name) {
                        writer.changed |= writer.delete.execute(params![*id as i64, parent, bytes])? != 0;
                    }
                }
                for link in links { writer.baseline(link)?; }
                txn.execute("DELETE FROM pending_links WHERE file_id=?1", [*id as i64])?;
            }
            writer.changed
        };
        let committed = if changed {
            save_checkpoint(&txn, &current.volume, current.journal, current.next_usn, current.version + 1)?
        } else { current };
        #[cfg(windows)]
        let _reservation = budget.check_growth(&txn)?;
        txn.commit()?;
        Ok(committed)
    }

    pub(crate) fn search(
        &self,
        query: &Query,
        cancel: &AtomicBool,
        mut visible: impl FnMut(&Path, &[(u64, u32)]) -> bool,
    ) -> Result<SearchPage, Error> {
        let needle = query.name.to_lowercase();
        let filter = &query.filter;
        if (needle.is_empty() && filter == &SearchFilter::default())
            || needle.contains('\0')
            || !(1..=1_000).contains(&query.limit)
            || filter.within.as_ref().is_some_and(|path| {
                path.components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
            })
        {
            return Err(Error::InvalidInput);
        }
        let txn = self.0.unchecked_transaction()?;
        let stamp = checkpoint(&txn)?.ok_or(Error::IndexUnavailable)?;
        let (last_name, last_id) = match &query.cursor {
            Some(cursor)
                if cursor.session == query.session
                    && cursor.scope_id == query.scope_id
                    && cursor.volume == stamp.volume
                    && cursor.version == stamp.version
                    && cursor.name == needle
                    && cursor.matching == query.matching
                    && cursor.filter == *filter =>
            {
                (Some(cursor.last_name.as_str()), cursor.last_id)
            }
            Some(_) => return Err(Error::SnapshotExpired),
            None => (None, 0),
        };
        let (condition, pattern) = if needle.is_empty() {
            ("?1 = ''", String::new())
        } else {
            match query.matching {
                Match::Exact => ("e.folded = ?1", needle.clone()),
                Match::Prefix => ("e.folded GLOB ?1", glob_prefix(&needle)),
                Match::Contains if needle.chars().count() >= 3 => (
                    "e.id IN (SELECT rowid FROM names WHERE names MATCH ?1)",
                    format!("\"{}\"", needle.replace('"', "\"\"")),
                ),
                Match::Contains => ("instr(e.folded, ?1) > 0", needle.clone()),
            }
        };
        let path_needle = filter
            .path_contains
            .as_ref()
            .map(|value| value.to_lowercase());
        let extension = filter
            .extension
            .as_ref()
            .map(|value| value.trim_start_matches('.').to_lowercase());
        let native_id = if db_metadata(&txn)?.1 == 1 { "id" } else { "file_id" };
        let sql = format!("SELECT e.id, e.parent, e.name, e.folded, e.attributes, e.{native_id} FROM entries e
            WHERE {condition} AND (?2 IS NULL OR (e.folded, e.id) > (?2, ?3)) ORDER BY e.folded, e.id");
        let mut statement = txn.prepare(&sql)?;
        let mut rows = statement.query(params![pattern, last_name, last_id])?;
        let mut ancestors =
            txn.prepare_cached(&format!("SELECT parent, name, attributes FROM entries WHERE {native_id} = ?1 AND attributes & 16 != 0"))?;
        let mut known_parents = HashMap::new();
        let mut items = Vec::with_capacity(query.limit);
        let mut next_cursor = None;
        let mut last = None;
        while let Some(row) = rows.next()? {
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let row_id: i64 = row.get(0)?;
            let id: i64 = row.get(5)?;
            let parent: i64 = row.get(1)?;
            let name = utf16(&row.get::<_, Vec<u8>>(2)?)?;
            let attributes: u32 = row.get(4)?;
            let Some((path, mut identities)) =
                resolve_path(parent as u64, &mut ancestors, &mut known_parents)?
            else {
                continue;
            };
            if !valid_component(&name) {
                continue;
            }
            let path = path.join(native_name(&name));
            if filter
                .within
                .as_ref()
                .is_some_and(|root| match query.scope_id {
                    Some((depth, id)) => identities.get(depth).map(|v| v.0) != Some(id),
                    None => !path.starts_with(root) || path == *root,
                })
                || path_needle
                    .as_ref()
                    .is_some_and(|value| !path.to_string_lossy().to_lowercase().contains(value))
                || extension.as_ref().is_some_and(|value| {
                    path.extension()
                        .is_none_or(|ext| ext.to_string_lossy().to_lowercase() != *value)
                })
                || filter
                    .is_directory
                    .is_some_and(|expected| (attributes & DIRECTORY != 0) != expected)
            {
                continue;
            }
            let mask = filter.exclude_attributes;
            if mask != 0 && (attributes & mask != 0 || identities.iter()
                .skip(query.scope_id.map_or(0, |(depth, _)| depth + 1))
                .any(|(_, attrs)| attrs & mask != 0))
            {
                continue;
            }
            identities.push((id as u64, attributes));
            if !visible(&path, &identities) {
                continue;
            }
            if items.len() == query.limit {
                next_cursor = last;
                break;
            }
            last = Some(SearchCursor {
                session: query.session,
                scope_id: query.scope_id,
                volume: stamp.volume.clone(),
                version: stamp.version,
                name: needle.clone(),
                matching: query.matching,
                filter: filter.clone(),
                last_name: row.get(3)?,
                last_id: row_id,
            });
            items.push(Entry {
                item: ItemRef::from_native(
                    stamp.volume.clone(),
                    id as u64,
                    parent as u64,
                    name.clone(),
                ),
                display_name: String::from_utf16_lossy(&name),
                relative_path: path,
                is_directory: attributes & DIRECTORY != 0,
                attributes,
            });
        }
        Ok(SearchPage {
            request_id: query.request_id,
            snapshot_id: stamp.version,
            as_of_unix_ms: stamp.as_of_unix_ms,
            items,
            next_cursor,
            volume: stamp.volume,
        })
    }
}

pub(crate) struct RecordWriter<'a> {
    build_directory: Option<&'a Path>,
    scanned: u64,
    store: rusqlite::CachedStatement<'a>,
    delete: rusqlite::CachedStatement<'a>,
    rename_directory: rusqlite::CachedStatement<'a>,
    schedule: rusqlite::CachedStatement<'a>,
    scheduled: bool,
    changed: bool,
}

impl<'a> RecordWriter<'a> {
    fn new(txn: &'a Transaction<'_>) -> Result<Self, Error> {
        Ok(Self {
            build_directory: None,
            scanned: 0,
            store: txn.prepare_cached(STORE_ENTRY)?,
            delete: txn.prepare_cached("DELETE FROM entries WHERE file_id=?1 AND parent=?2 AND name=?3")?,
            rename_directory: txn.prepare_cached("DELETE FROM entries WHERE file_id=?1 AND (parent!=?2 OR name!=?3)")?,
            schedule: txn.prepare_cached("INSERT INTO pending_links(file_id) VALUES (?1)
                ON CONFLICT(file_id) DO UPDATE SET attempts=0")?,
            scheduled: false,
            changed: false,
        })
    }

    pub(crate) fn baseline(&mut self, record: &Record) -> Result<(), Error> {
        self.scanned += 1;
        if self.scanned.is_multiple_of(16_384) {
            check_build_space(self.build_directory)?;
        }
        if is_root(record.id) || !valid_component(&record.name) {
            return Ok(());
        }
        let name_bytes = record
            .name
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect::<Vec<_>>();
        let folded = String::from_utf16_lossy(&record.name).to_lowercase();
        self.changed |= self.store.execute(params![
            record.id as i64,
            record.parent as i64,
            name_bytes,
            folded,
            record.attributes
        ])? != 0;
        Ok(())
    }

    pub(crate) fn change(&mut self, record: &Record) -> Result<(), Error> {
        if is_root(record.id) || !valid_component(&record.name) { return Ok(()); }
        let file = record.attributes & DIRECTORY == 0;
        let hard_link = file && record.reason & HARD_LINK_CHANGE != 0;
        if hard_link {
            self.schedule.execute([record.id as i64])?;
            self.scheduled = true;
        }
        let removed = record.reason & FILE_DELETE != 0
            || (record.reason & RENAME_OLD != 0 && record.reason & RENAME_NEW == 0);
        if removed || (!file && record.reason & RENAME_NEW != 0) {
            let bytes = record.name.iter().flat_map(|unit| unit.to_le_bytes()).collect::<Vec<_>>();
            let stmt = if removed { &mut self.delete } else { &mut self.rename_directory };
            self.changed |= stmt.execute(params![record.id as i64, record.parent as i64, bytes])? != 0;
        }
        if !removed && (!hard_link || record.reason & RENAME_NEW != 0) {
            self.baseline(record)?;
        }
        Ok(())
    }
}

fn db_metadata(db: &Connection) -> Result<(i32, i32), Error> {
    Ok((
        db.pragma_query_value(None, "application_id", |row| row.get(0))?,
        db.pragma_query_value(None, "user_version", |row| row.get(0))?,
    ))
}

fn checkpoint(db: &Connection) -> Result<Option<Checkpoint>, Error> {
    Ok(db
        .query_row(
            "SELECT volume, journal, next_usn, version, as_of FROM checkpoint WHERE singleton=1",
            [],
            |row| {
                Ok(Checkpoint {
                    volume: row.get(0)?,
                    journal: row.get::<_, i64>(1)? as u64,
                    next_usn: row.get(2)?,
                    version: row.get(3)?,
                    as_of_unix_ms: row.get(4)?,
                })
            },
        )
        .optional()?)
}

fn save_checkpoint(
    db: &Transaction<'_>,
    volume: &str,
    journal: u64,
    next_usn: i64,
    version: u64,
) -> Result<Checkpoint, Error> {
    let as_of_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    db.execute(
        "INSERT INTO checkpoint VALUES (1, ?1, ?2, ?3, ?4, ?5)
        ON CONFLICT(singleton) DO UPDATE SET volume=excluded.volume, journal=excluded.journal,
        next_usn=excluded.next_usn, version=excluded.version, as_of=excluded.as_of",
        params![volume, journal as i64, next_usn, version, as_of_unix_ms],
    )?;
    Ok(Checkpoint {
        volume: volume.into(),
        journal,
        next_usn,
        version,
        as_of_unix_ms,
    })
}

struct Ancestor {
    parent: u64,
    name: Vec<u16>,
    attributes: u32,
}

type ResolvedPath = (PathBuf, Vec<(u64, u32)>);

fn resolve_path(
    mut id: u64,
    lookup: &mut rusqlite::CachedStatement<'_>,
    cache: &mut HashMap<u64, Option<Ancestor>>,
) -> Result<Option<ResolvedPath>, Error> {
    let mut parts = Vec::new();
    let mut identities = Vec::new();
    while !is_root(id) {
        if parts.len() >= 512 || identities.iter().any(|(known, _)| *known == id) {
            return Ok(None);
        }
        if cache.len() >= 4_096 {
            cache.clear();
        }
        if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(id) {
            let found = lookup
                .query_row([id as i64], |row| {
                    Ok((
                        row.get::<_, i64>(0)? as u64,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, u32>(2)?,
                    ))
                })
                .optional()?;
            let ancestor = found
                .map(|(parent, bytes, attributes)| -> Result<Ancestor, Error> {
                    Ok(Ancestor {
                        parent,
                        name: utf16(&bytes)?,
                        attributes,
                    })
                })
                .transpose()?;
            entry.insert(ancestor);
        }
        let Some(ancestor) = &cache[&id] else {
            return Ok(None);
        };
        if ancestor.attributes & DIRECTORY == 0 || !valid_component(&ancestor.name) {
            return Ok(None);
        }
        parts.push(native_name(&ancestor.name));
        identities.push((id, ancestor.attributes));
        id = ancestor.parent;
    }
    identities.reverse();
    Ok(Some((parts.into_iter().rev().collect(), identities)))
}

fn utf16(bytes: &[u8]) -> Result<Vec<u16>, Error> {
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::InvalidRecord);
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
        .collect())
}

fn valid_component(name: &[u16]) -> bool {
    !name.is_empty()
        && name != [46]
        && name != [46, 46]
        && !name.iter().any(|unit| matches!(unit, 0 | 47 | 58 | 92))
}

fn native_name(name: &[u16]) -> OsString {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(name)
    }
    #[cfg(not(windows))]
    OsString::from(String::from_utf16_lossy(name))
}

fn glob_prefix(prefix: &str) -> String {
    let mut escaped = String::with_capacity(prefix.len() + 1);
    for ch in prefix.chars() {
        if matches!(ch, '*' | '?' | '[') {
            escaped.extend(['[', ch, ']']);
        } else {
            escaped.push(ch);
        }
    }
    escaped.push('*');
    escaped
}

#[test]
fn hardlink_v1_migration_preserves_searchable_rows_and_requires_alias_rebuild() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&SCHEMA.replace("    file_id INTEGER NOT NULL,\n", "")).unwrap();
    db.execute(NAME_ORDER, []).unwrap();
    db.execute_batch(TRIGGERS).unwrap();
    db.pragma_update(None, "application_id", APPLICATION_ID).unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    db.execute("INSERT INTO checkpoint VALUES (1,'test',9,700,4,0)", []).unwrap();
    let name: Vec<u8> = "legacy.txt".encode_utf16().flat_map(u16::to_le_bytes).collect();
    db.execute("INSERT INTO entries VALUES (919,5,?1,'legacy.txt',32)", [name]).unwrap();
    let db = Index::initialize(db).unwrap();
    let stamp = db.checkpoint().unwrap().unwrap();
    assert_eq!((stamp.version, stamp.next_usn), (4, -1));
    let q = Query::by_name(1, "legacy", Match::Contains, 5);
    let page = db.search(&q, &AtomicBool::new(false), |_, _| true).unwrap();
    assert_eq!(page.items[0].item.id, 919);
    assert!(db.pending_links().unwrap().is_empty());
}

#[cfg(windows)]
#[test]
#[ignore = "uses an isolated guest directory"]
fn index_wal_trim_preserves_reader_and_checkpoint() {
    let path = std::path::PathBuf::from(std::env::var_os("LUMA_WAL_LAB").unwrap()).join("index77.db");
    std::fs::File::create_new(&path).unwrap();
    let writer = Index::open_writer(&path).unwrap();
    let wal = format!("{}-wal", path.display());
    let size = || std::fs::metadata(&wal).unwrap().len();
    let limit: i64 = writer.0.query_row("PRAGMA journal_size_limit", [], |r| r.get(0)).unwrap();
    assert_eq!(limit, WAL_RETAIN_BYTES);
    writer.0.execute_batch("INSERT INTO checkpoint VALUES(1,'lab',1,10,1,0); CREATE TABLE sample(data BLOB);").unwrap();
    let reader = Index::open_reader(&path).unwrap();
    let hold = reader.0.unchecked_transaction().unwrap();
    assert_eq!(reader.checkpoint().unwrap().unwrap().next_usn, 10);
    writer.0.execute_batch("BEGIN; INSERT INTO sample VALUES(zeroblob(12582912)); UPDATE checkpoint SET next_usn=11; COMMIT;").unwrap();
    let peak = size();
    assert!(peak > WAL_RETAIN_BYTES as u64);
    writer.trim_wal();
    assert_eq!(size(), peak);
    assert_eq!(reader.checkpoint().unwrap().unwrap().next_usn, 10);
    hold.commit().unwrap();
    writer.trim_wal();
    eprintln!("peak={peak} after={}", size());
    assert_eq!(size(), 0);
    assert_eq!(reader.checkpoint().unwrap().unwrap().next_usn, 11);
    let bytes: i64 = reader.0.query_row("SELECT length(data) FROM sample", [], |r| r.get(0)).unwrap();
    assert_eq!(bytes, 12582912);
    assert_eq!(writer.0.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap(), 500);
    let check: String = reader.0.query_row("PRAGMA quick_check", [], |r| r.get(0)).unwrap();
    assert_eq!(check, "ok");
}

#[cfg(windows)]
#[test]
#[ignore = "needs an isolated LUMA_WAL_LAB"]
fn idle_wal_respects_locks_and_preserves_index() {
    use std::os::windows::fs::OpenOptionsExt;
    let path = PathBuf::from(std::env::var_os("LUMA_WAL_LAB").unwrap()).join("idle143.db");
    std::fs::File::create_new(&path).unwrap();
    let writer = Index::open_writer(&path).unwrap();
    writer.0.execute_batch("INSERT INTO checkpoint VALUES(1,'lab',1,10,1,0); CREATE TABLE payload(data BLOB);").unwrap();
    let reader = Index::open_reader(&path).unwrap();
    let hold = reader.0.unchecked_transaction().unwrap();
    let _ = reader.checkpoint().unwrap();
    writer.0.execute_batch("BEGIN; INSERT INTO payload VALUES(zeroblob(12582912)); UPDATE checkpoint SET next_usn=90; COMMIT;").unwrap();
    let guard = std::fs::OpenOptions::new().create_new(true).write(true).share_mode(0)
        .open(path.with_extension("db.writer.lock")).unwrap();
    assert!(matches!(crate::Engine::checkpoint_idle(&path), Err(Error::Io(_))));
    drop(guard);
    assert!(matches!(crate::Engine::checkpoint_idle(&path), Err(Error::Busy)));
    assert_eq!(reader.checkpoint().unwrap().unwrap().next_usn, 10);
    hold.commit().unwrap();
    assert!(crate::Engine::checkpoint_idle(&path).unwrap() > WAL_RETAIN_BYTES as u64);
    assert_eq!(crate::Engine::checkpoint_idle(&path).unwrap(), 0);
    assert_eq!(reader.checkpoint().unwrap().unwrap().next_usn, 90);
    assert_eq!(reader.0.query_row("SELECT length(data) FROM payload", [], |r| r.get::<_,i64>(0)).unwrap(), 12582912);
}
