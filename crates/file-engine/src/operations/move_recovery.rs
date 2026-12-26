use super::*;
use crate::browse::{open_directory, valid_location};
use rusqlite::{
    Connection, OptionalExtension, Transaction, TransactionBehavior::Immediate, params,
};

const PREPARING: i64 = 0;
const AVAILABLE: i64 = 1;
const RESTORING: i64 = 2;
const RESTORED: i64 = 3;
const DISCARDING: i64 = 4;
const DISCARDED: i64 = 5;
const STAGED_NAME: &str = "data";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossVolumeState {
    Available,
    Restored,
    Discarded,
    NeedsInspection,
    CleanupPending,
}

#[derive(Debug)]
pub struct CrossVolumeRecovery {
    pub id: i64,
    pub state: CrossVolumeState,
    pub original: PathBuf,
    pub destination: PathBuf,
    pub source_backup: PathBuf,
    pub destination_backup: PathBuf,
    pub incomplete: bool,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct BackupSpace {
    pub files: u64,
    pub logical_bytes: u64,
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct Record {
    original: Target,
    destination_folder: LocationRef,
    destination_name: OsString,
    recovery_folder: LocationRef,
    staging_folder: LocationRef,
    staged_item: Option<ItemRef>,
    // 只证明暂存根的身份，不证明复制完成。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partial_directory: Option<ItemRef>,
    #[serde(default)]
    cleanup_from: Option<i64>,
}

impl Record {
    fn staged(&self) -> Result<&ItemRef, Error> {
        self.staged_item.as_ref().ok_or(Error::InvalidRecord)
    }

    fn retained_copy(&self) -> Result<&ItemRef, Error> {
        self.staged_item.as_ref().or(self.partial_directory.as_ref()).ok_or(Error::InvalidRecord)
    }

    fn source_backup(&self) -> PathBuf {
        self.recovery_folder.path().join(&self.original.name)
    }

    fn destination_backup(&self) -> PathBuf {
        self.staging_folder.path().join(STAGED_NAME)
    }

    fn checked_backup(&self, state: CrossVolumeState) -> Result<PathBuf, Error> {
        match state {
            CrossVolumeState::Available => check_item(
                &self.recovery_folder,
                &self.original.name,
                &self.original.item,
            ),
            CrossVolumeState::Restored => check_item(
                &self.staging_folder,
                OsStr::new(STAGED_NAME),
                self.retained_copy()?,
            ),
            _ => Err(Error::Conflict),
        }
    }

    fn to_public(&self, id: i64, state: i64) -> CrossVolumeRecovery {
        CrossVolumeRecovery {
            id,
            state: if state == DISCARDING && matches!(self.cleanup_from, Some(AVAILABLE | RESTORED))
            {
                CrossVolumeState::CleanupPending
            } else {
                public_state(state)
            },
            original: self.original.folder.path().join(&self.original.name),
            destination: self.destination_folder.path().join(&self.destination_name),
            source_backup: self.source_backup(),
            destination_backup: self.destination_backup(),
            incomplete: self.partial_directory.is_some(),
        }
    }
}

fn decode(payload: &[u8]) -> Result<Record, Error> {
    let record: Record = serde_json::from_slice(payload).map_err(|_| Error::InvalidRecord)?;
    if ![
        &record.original.folder,
        &record.destination_folder,
        &record.recovery_folder,
        &record.staging_folder,
    ]
    .iter()
    .all(|folder| valid_location(folder.path()))
        || validate_name(&record.original.name).is_err()
        || validate_name(&record.destination_name).is_err()
    {
        return Err(Error::InvalidRecord);
    }
    Ok(record)
}

fn public_state(state: i64) -> CrossVolumeState {
    match state {
        AVAILABLE => CrossVolumeState::Available,
        RESTORED => CrossVolumeState::Restored,
        DISCARDED => CrossVolumeState::Discarded,
        _ => CrossVolumeState::NeedsInspection,
    }
}

pub(super) fn ensure_schema(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS cross_volume_moves (
            id INTEGER PRIMARY KEY REFERENCES undo_history(id),
            payload BLOB NOT NULL,
            state INTEGER NOT NULL CHECK(state BETWEEN 0 AND 5)
        )",
    )?;
    Ok(())
}

// 每条记录独占。进程异常退出后 Windows 会释放句柄并清除锁文件。
pub(super) fn lease(journal: &Path, id: i64) -> Result<fs::File, Error> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut path = journal.as_os_str().to_os_string();
    path.push(format!(".move-{id}.lock"));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(extended_path(Path::new(&path)))
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => Error::Conflict,
            _ => io_error(e),
        })
}

pub(super) struct MoveLog {
    _lease: fs::File,
    record: Record,
    db: Connection,
    id: i64,
}

pub(super) fn prepare(
    journal: &Path,
    original: &Target,
    destination_folder: &LocationRef,
    destination: &Path,
    recovery: &Path,
    staging: &Path,
) -> Result<MoveLog, Error> {
    let (_, recovery_folder) = open_directory(recovery.to_owned(), FILE_FLAGS_AND_ATTRIBUTES(0))?;
    let (_, staging_folder) = open_directory(staging.to_owned(), FILE_FLAGS_AND_ATTRIBUTES(0))?;
    check_vacant(&staging.join(STAGED_NAME))?;
    let record = Record {
        original: original.clone(),
        destination_folder: destination_folder.clone(),
        destination_name: destination
            .file_name()
            .ok_or(Error::InvalidInput)?
            .to_owned(),
        recovery_folder,
        staging_folder,
        staged_item: None,
        partial_directory: None,
        cleanup_from: None,
    };
    let payload = serde_json::to_vec(&record).map_err(|_| Error::InvalidRecord)?;
    let mut db = open_undo(journal)?;
    let tx = db.transaction_with_behavior(Immediate)?;
    tx.execute("INSERT INTO undo_history(payload,state) VALUES(X'',1)", [])?;
    let id = tx.last_insert_rowid();
    let guard = lease(journal, id)?;
    tx.execute(
        "INSERT INTO cross_volume_moves(id,payload,state) VALUES(?1,?2,?3)",
        params![id, payload, PREPARING],
    )?;
    tx.commit()?;
    tracing::info!(id, phase = "copy", "cross-volume move");
    Ok(MoveLog {
        db,
        id,
        record,
        _lease: guard,
    })
}

impl MoveLog {
    pub(super) fn started_directory(&mut self) -> Result<(), Error> {
        if self.record.staged_item.is_some() || self.record.partial_directory.is_some() {
            return Err(Error::Conflict);
        }
        let (_, item) = capture_child(&self.record.staging_folder, OsStr::new(STAGED_NAME))?;
        self.record.partial_directory = Some(item);
        self.save_copy_state()?;
        tracing::info!(id = self.id, phase = "directory_registered", "cross-volume move");
        Ok(())
    }

    // 复制完成后才允许把暂存对象用于发布或恢复。
    pub(super) fn copied(&mut self) -> Result<(), Error> {
        let (_, item) = capture_child(&self.record.staging_folder, OsStr::new(STAGED_NAME))?;
        if self.record.partial_directory.as_ref().is_some_and(|root| !root.same_file(&item)) {
            return Err(Error::StaleReference);
        }
        self.record.staged_item = Some(item);
        self.record.partial_directory = None;
        self.save_copy_state()?;
        tracing::info!(id = self.id, phase = "copied", "cross-volume move");
        Ok(())
    }

    fn save_copy_state(&self) -> Result<(), Error> {
        let payload = serde_json::to_vec(&self.record).map_err(|_| Error::InvalidRecord)?;
        if self.db.execute(
            "UPDATE cross_volume_moves SET payload=?1 WHERE id=?2 AND state=?3",
            params![payload, self.id, PREPARING],
        )? != 1
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub(super) fn verify_pair(&self) -> Result<(), Error> {
        self.record.checked_backup(CrossVolumeState::Available)?;
        self.record.checked_backup(CrossVolumeState::Restored)?;
        Ok(())
    }

    pub(super) fn publish(mut self) -> Result<i64, Error> {
        transition(&mut self.db, self.id, PREPARING, AVAILABLE, 0)?;
        Ok(self.id)
    }
}

fn row(db: &Connection, id: i64) -> Result<Option<(Vec<u8>, i64)>, Error> {
    Ok(db
        .query_row(
            "SELECT payload,state FROM cross_volume_moves WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

pub(super) fn load(db: &Connection, id: i64) -> Result<Option<Record>, Error> {
    row(db, id)?
        .map(|(payload, _)| decode(&payload))
        .transpose()
}

fn set_state(tx: &Transaction<'_>, id: i64, previous: i64, next: i64) -> Result<(), Error> {
    let changed = tx.execute(
        "UPDATE cross_volume_moves SET state=?1 WHERE id=?2 AND state=?3",
        params![next, id, previous],
    )?;
    if changed != 1 {
        return Err(Error::Conflict);
    }
    Ok(())
}

fn transition(
    db: &mut Connection,
    id: i64,
    previous: i64,
    next: i64,
    undo: i64,
) -> Result<(), Error> {
    let tx = db.transaction_with_behavior(Immediate)?;
    set_state(&tx, id, previous, next)?;
    tx.execute(
        "UPDATE undo_history SET state=?1 WHERE id=?2",
        params![undo, id],
    )?;
    tx.commit()?;
    Ok(())
}

pub(super) fn claim_restore(tx: &Transaction<'_>, id: i64) -> Result<(), Error> {
    set_state(tx, id, AVAILABLE, RESTORING)
}

fn check_item(folder: &LocationRef, name: &OsStr, expected: &ItemRef) -> Result<PathBuf, Error> {
    let (path, observed) = capture_child(folder, name)?;
    if !expected.same_file(&observed) {
        return Err(Error::StaleReference);
    }
    Ok(path)
}

fn check_vacant(path: &Path) -> Result<(), Error> {
    match fs::symlink_metadata(extended_path(path)) {
        Ok(_) => Err(Error::Conflict),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(error)),
    }
}

pub(super) fn restore(
    db: &mut Connection,
    id: i64,
    record: &Record,
    cancel: &AtomicBool,
) -> Result<ItemResult, Error> {
    let original = record.original.folder.path().join(&record.original.name);
    let parked = record.destination_backup();
    let mut parked_copy = None;
    let restored = (|| {
        reopen(&record.original.folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
        check_vacant(&original)?;
        let backup = record.checked_backup(CrossVolumeState::Available)?;
        let destination = check_item(
            &record.destination_folder,
            &record.destination_name,
            record.staged()?,
        )?;
        reopen(&record.staging_folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        move_entry(&destination, &parked, false)?;
        parked_copy = Some(destination);
        move_entry(&backup, &original, false)?;
        Ok(())
    })();
    if let Err(error) = restored {
        if let Some(destination) = parked_copy
            && move_entry(&parked, &destination, false).is_err()
        {
            tracing::warn!(id, "cross-volume undo rollback failed");
            return Err(Error::OutcomeUnknown);
        }
        transition(db, id, RESTORING, AVAILABLE, 0).map_err(|_| Error::OutcomeUnknown)?;
        return Err(error);
    }
    transition(db, id, RESTORING, RESTORED, 2).map_err(|_| Error::OutcomeUnknown)?;
    remove_empty(&record.recovery_folder);
    Ok(ItemResult::Done {
        output: Some(original),
        recycled: None,
        undo: None,
        retained_source: Some(parked),
        recovery_id: Some(id),
    })
}

fn remove_empty(folder: &LocationRef) {
    if reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0)).is_ok() {
        let _ = fs::remove_dir(extended_path(folder.path()));
    }
}

// 不用 exists() 判断缺失：脱机、无权限和身份变化都必须阻止修复。
fn present(folder: &LocationRef, name: &OsStr, expected: &ItemRef) -> Result<bool, Error> {
    reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    match check_vacant(&folder.path().join(name)) {
        Ok(()) => Ok(false),
        Err(Error::Conflict) => check_item(folder, name, expected).map(|_| true),
        Err(error) => Err(error),
    }
}

fn reconcile(journal: &Path, id: i64, cancel: &AtomicBool) -> Result<CrossVolumeState, Error> {
    let mut db = open_undo(journal)?;
    let _lease = lease(journal, id)?;
    let (payload, state) = row(&db, id)?.ok_or(Error::NotFound)?;
    if !matches!(state, PREPARING | RESTORING) {
        return Err(Error::Conflict);
    }
    let rec = decode(&payload)?;
    let src = &rec.original;
    let at_source = present(&src.folder, &src.name, &src.item)?;
    reopen(&rec.destination_folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    reopen(&rec.staging_folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    if cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    let (next, undo) = if let Some(partial) = rec.partial_directory.as_ref() {
        if state != PREPARING || !at_source || rec.staged_item.is_some() {
            return Err(Error::Conflict);
        }
        reopen(&rec.recovery_folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
        check_vacant(&rec.source_backup())?;
        check_item(&rec.staging_folder, OsStr::new(STAGED_NAME), partial)?;
        // 保留半成品，只允许明确确认后的清理，不进入撤销栈。
        (RESTORED, 2)
    } else if let Some(item) = rec.staged_item.as_ref() {
        let parked = present(&rec.staging_folder, OsStr::new(STAGED_NAME), item)?;
        if parked {
            // 覆盖事务中旧目标可能仍在。此分支只还原源位置，绝不写入目标。
            reopen(&rec.recovery_folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
            if !at_source {
                let backup = rec.checked_backup(CrossVolumeState::Available)?;
                let original = src.folder.path().join(&src.name);
                reopen(&src.folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
                check_vacant(&original)?;
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                move_entry(&backup, &original, false)?;
                src.check()?;
            } else {
                check_vacant(&rec.source_backup())?;
            }
            (RESTORED, 2)
        } else {
            if at_source {
                return Err(Error::Conflict);
            }
            rec.checked_backup(CrossVolumeState::Available)?;
            check_item(&rec.destination_folder, &rec.destination_name, item)?;
            (AVAILABLE, 0)
        }
    } else {
        // 不完整的副本没有可信身份。只收尾未写入任何文件的记录。
        if state != PREPARING || !at_source {
            return Err(Error::Conflict);
        }
        reopen(&rec.recovery_folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
        for dir in [&rec.recovery_folder, &rec.staging_folder] {
            if fs::read_dir(extended_path(dir.path()))?.next().is_some() {
                return Err(Error::Conflict);
            }
        }
        (DISCARDED, 2)
    };
    transition(&mut db, id, state, next, undo).map_err(|_| Error::OutcomeUnknown)?;
    if next != AVAILABLE {
        remove_empty(&rec.recovery_folder);
    }
    if next == DISCARDED {
        remove_empty(&rec.staging_folder);
    }
    tracing::info!(id, state, next, "cross-volume move reconciled");
    Ok(public_state(next))
}

impl Browser {
    pub fn reconcile_cross_volume_move(
        &self,
        journal: PathBuf,
        id: i64,
    ) -> Result<Request<CrossVolumeState>, Error> {
        if id <= 0 {
            return Err(Error::InvalidInput);
        }
        self.submit_operation("reconcile_cross_volume_move", move |cancel| {
            reconcile(&journal, id, cancel)
        })
    }

    pub fn active_cross_volume_recoveries(
        &self,
        journal: PathBuf,
    ) -> Result<Request<Vec<CrossVolumeRecovery>>, Error> {
        self.submit("active_cross_volume_recoveries", move |cancel| {
            if !journal.try_exists()? {
                return Ok(Vec::new());
            }
            let db = open_undo(&journal)?;
            let mut stmt = db.prepare(
                "SELECT id,payload,state FROM cross_volume_moves WHERE state<>?1 ORDER BY id DESC",
            )?;
            let mut rows = stmt.query([DISCARDED])?;
            let mut history = Vec::new();
            while let Some(row) = rows.next()? {
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                let payload: Vec<u8> = row.get(1)?;
                history.push(decode(&payload)?.to_public(row.get(0)?, row.get(2)?));
            }
            Ok(history)
        })
    }

    pub fn cross_volume_recovery_history(
        &self,
        journal: PathBuf,
        limit: usize,
    ) -> Result<Request<Vec<CrossVolumeRecovery>>, Error> {
        if !(1..=1000).contains(&limit) {
            return Err(Error::InvalidInput);
        }
        self.submit("cross_volume_recovery_history", move |_| {
            let db = open_undo(&journal)?;
            let mut stmt = db.prepare(
                "SELECT id,payload,state FROM cross_volume_moves ORDER BY id DESC LIMIT ?1",
            )?;
            let mut rows = stmt.query([limit as i64])?;
            let mut history = Vec::new();
            while let Some(row) = rows.next()? {
                let payload: Vec<u8> = row.get(1)?;
                history.push(decode(&payload)?.to_public(row.get(0)?, row.get(2)?));
            }
            Ok(history)
        })
    }

    pub fn cross_volume_backup_space(
        &self,
        journal: PathBuf,
        id: i64,
    ) -> Result<Request<BackupSpace>, Error> {
        if id <= 0 {
            return Err(Error::InvalidInput);
        }
        self.submit_read("cross_volume_backup_space", move |cancel| {
            let db = open_undo(&journal)?;
            let (payload, state) = row(&db, id)?.ok_or(Error::NotFound)?;
            let state = public_state(state);
            let record = decode(&payload)?;
            let stats = backup_space(&record.checked_backup(state)?, cancel)?;
            if row(&db, id)?.map(|(_, state)| public_state(state)) != Some(state) {
                return Err(Error::Conflict);
            }
            record.checked_backup(state)?;
            Ok(stats)
        })
    }

    pub fn discard_cross_volume_backup(
        &self,
        journal: PathBuf,
        id: i64,
        confirmed_state: CrossVolumeState,
    ) -> Result<Request<()>, Error> {
        let previous = match confirmed_state {
            CrossVolumeState::Available => AVAILABLE,
            CrossVolumeState::Restored => RESTORED,
            CrossVolumeState::CleanupPending => DISCARDING,
            _ => return Err(Error::InvalidInput),
        };
        if id <= 0 {
            return Err(Error::InvalidInput);
        }
        self.submit_operation("discard_cross_volume_backup", move |cancel| {
            let mut db = open_undo(&journal)?;
            let tx = db.transaction_with_behavior(Immediate)?;
            let (payload, state) = row(&tx, id)?.ok_or(Error::NotFound)?;
            if state != previous {
                return Err(Error::Conflict);
            }
            let record = decode(&payload)?;
            let _lease = lease(&journal, id)?;
            let mut record = record;
            let origin = if state == DISCARDING {
                record.cleanup_from.ok_or(Error::InvalidRecord)?
            } else {
                state
            };
            if !matches!(origin, AVAILABLE | RESTORED) {
                return Err(Error::InvalidRecord);
            }
            if origin == AVAILABLE {
                check_item(
                    &record.destination_folder,
                    &record.destination_name,
                    record.staged()?,
                )?;
            } else {
                record.original.check()?;
            }
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let exists = if origin == AVAILABLE {
                present(
                    &record.recovery_folder,
                    &record.original.name,
                    &record.original.item,
                )?
            } else {
                present(
                    &record.staging_folder,
                    OsStr::new(STAGED_NAME),
                    record.retained_copy()?,
                )?
            };
            if !exists {
                if state != DISCARDING {
                    return Err(Error::StaleReference);
                }
                set_state(&tx, id, DISCARDING, DISCARDED)?;
                tx.execute("UPDATE undo_history SET state=2 WHERE id=?1", [id])?;
                tx.commit()?;
                remove_empty(&record.recovery_folder);
                remove_empty(&record.staging_folder);
                return Ok(());
            }
            let backup = record.checked_backup(public_state(origin))?;
            let native = extended_path(&backup);
            let metadata = fs::symlink_metadata(&native)?;
            if previous != DISCARDING {
                record.cleanup_from = Some(previous);
                let payload = serde_json::to_vec(&record).map_err(|_| Error::InvalidRecord)?;
                tx.execute(
                    "UPDATE cross_volume_moves SET payload=?1 WHERE id=?2",
                    params![payload, id],
                )?;
                set_state(&tx, id, previous, DISCARDING)?;
            }
            tx.execute("UPDATE undo_history SET state=1 WHERE id=?1", [id])?;
            tx.commit()?;
            let result = if metadata.is_dir() {
                fs::remove_dir_all(&native)
            } else {
                fs::remove_file(&native)
            };
            if let Err(error) = result {
                tracing::warn!(id, kind = ?error.kind(), "cross-volume backup cleanup failed");
                return Err(Error::OutcomeUnknown);
            }
            transition(&mut db, id, DISCARDING, DISCARDED, 2).map_err(|_| Error::OutcomeUnknown)?;
            remove_empty(&record.recovery_folder);
            remove_empty(&record.staging_folder);
            Ok(())
        })
    }
}

fn backup_space(root: &Path, cancel: &AtomicBool) -> Result<BackupSpace, Error> {
    let mut stats = BackupSpace::default();
    let mut entries = vec![PathBuf::from(extended_path(root))];
    while let Some(path) = entries.pop() {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            continue;
        }
        if metadata.is_dir() {
            for entry in fs::read_dir(&path).map_err(io_error)? {
                entries.push(entry.map_err(io_error)?.path());
            }
        } else {
            stats.files = stats.files.checked_add(1).ok_or(Error::InvalidRecord)?;
            stats.logical_bytes = stats
                .logical_bytes
                .checked_add(metadata.len())
                .ok_or(Error::InvalidRecord)?;
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Locator;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn available_ids_ignore_completed_rows_without_history_cutoff() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE undo_history(id INTEGER PRIMARY KEY, state INTEGER NOT NULL);
             INSERT INTO undo_history VALUES (1,0), (2,1);",
        )
        .unwrap();
        for id in 3..=68 {
            db.execute("INSERT INTO undo_history VALUES(?1,2)", [id])
                .unwrap();
        }
        assert_eq!(available_ids(&db).unwrap(), vec![1]);
    }

    #[test]
    fn cancellation_exits_paused_transfer() {
        assert!(matches!(
            wait_for_resume(&AtomicBool::new(true), &AtomicBool::new(true)),
            Err(Error::Cancelled)
        ));
        assert!(wait_for_resume(&AtomicBool::new(false), &AtomicBool::new(false)).is_ok());
    }

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(parent: &Path) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = parent.join(format!(
                "key-shell-move-test-{}-{stamp}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ready<T>(request: Request<T>) -> T {
        request.wait(Duration::from_secs(30)).unwrap().unwrap()
    }

    fn seed_legacy_journal(journal: &Path, folder: &LocationRef) -> i64 {
        fs::write(folder.path().join("legacy-renamed.txt"), b"legacy").unwrap();
        let payload = serde_json::to_vec(&PersistedMove {
            source: Target::from_name(folder.clone(), "legacy-renamed.txt".into()).unwrap(),
            folder: folder.clone(),
            name: "legacy.txt".into(),
        })
        .unwrap();
        let db = Connection::open(journal).unwrap();
        db.execute_batch(
            "PRAGMA application_id=0x4b53554e;
             CREATE TABLE undo_history(id INTEGER PRIMARY KEY AUTOINCREMENT,
                 payload BLOB NOT NULL,state INTEGER NOT NULL CHECK(state IN (0,1,2)))",
        )
        .unwrap();
        db.execute(
            "INSERT INTO undo_history(payload,state) VALUES(?1,0)",
            [payload],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    // 在同一临时卷模拟每次原子改名后的磁盘布局，不依赖第二块盘。
    fn interrupted_move() -> (Fixture, PathBuf, MoveLog) {
        let root = Fixture::new(&std::env::temp_dir());
        let journal = root.0.join("undo.sqlite3");
        fs::create_dir(root.0.join("original")).unwrap();
        fs::write(root.0.join("original/file"), b"original").unwrap();
        let (_, folder) = open_directory(root.0.clone(), FILE_FLAGS_AND_ATTRIBUTES(0)).unwrap();
        let source = Target::from_name(folder.clone(), "original".into()).unwrap();
        let log = prepare(
            &journal,
            &source,
            &folder,
            &root.0.join("published"),
            &staging_directory(&root.0).unwrap(),
            &staging_directory(&root.0).unwrap(),
        )
        .unwrap();
        (root, journal, log)
    }

    fn finish_copy(log: &mut MoveLog) {
        let staged = log.record.destination_backup();
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("file"), b"original").unwrap();
        log.copied().unwrap();
    }

    #[test]
    fn reconcile_empty_stage_requires_idle_owner() {
        let (_root, journal, log) = interrupted_move();
        let id = log.id;
        let cancel = AtomicBool::new(false);
        assert!(reconcile(&journal, id, &cancel).is_err());
        drop(log);
        assert_eq!(
            reconcile(&journal, id, &cancel).unwrap(),
            CrossVolumeState::Discarded
        );
        assert!(reconcile(&journal, id, &cancel).is_err());
    }

    #[test]
    fn reconcile_preserves_unknown_partial_copy() {
        let (root, journal, log) = interrupted_move();
        let id = log.id;
        let partial = log.record.destination_backup();
        fs::write(&partial, b"partial").unwrap();
        drop(log);
        assert!(reconcile(&journal, id, &AtomicBool::new(false)).is_err());
        assert_eq!(fs::read(partial).unwrap(), b"partial");
        assert_eq!(fs::read(root.0.join("original/file")).unwrap(), b"original");
    }

    #[test]
    fn partial_directory_survives_restart_until_confirmed() {
        let (root, journal, mut log) = interrupted_move();
        let id = log.id;
        let stage = log.record.destination_backup();
        let cancel = AtomicBool::new(false);
        let paused = AtomicBool::new(false);
        let bytes = AtomicU64::new(0);
        let result = copy_entry_tracked(
            &root.0.join("original"), &stage, &cancel, &paused, &bytes,
            || {
                log.started_directory()?;
                fs::write(stage.join("partial"), b"partial")?;
                cancel.store(true, Relaxed);
                Ok(())
            },
        );
        assert!(result.is_err());
        drop(log);
        cancel.store(false, Relaxed);
        assert_eq!(reconcile(&journal, id, &cancel).unwrap(), CrossVolumeState::Restored);
        assert_eq!(fs::read(stage.join("partial")).unwrap(), b"partial");
        assert!(!root.0.join("published").exists());
        let browser = Browser::start().unwrap();
        let stats = ready(browser.cross_volume_backup_space(journal.clone(), id).unwrap());
        assert_eq!(stats.logical_bytes, 7);
        let discard = |state| browser.discard_cross_volume_backup(journal.clone(), id, state).unwrap();
        assert!(discard(CrossVolumeState::Available).wait(Duration::from_secs(30)).is_err());
        assert!(stage.exists());
        ready(discard(CrossVolumeState::Restored));
        assert!(!stage.exists());
        assert_eq!(fs::read(root.0.join("original/file")).unwrap(), b"original");
    }

    #[test]
    fn swapped_partial_directory_cannot_be_completed_or_reconciled() {
        let (root, journal, mut log) = interrupted_move();
        let id = log.id;
        let stage = log.record.destination_backup();
        fs::create_dir(&stage).unwrap();
        log.started_directory().unwrap();
        fs::rename(&stage, root.0.join("moved")).unwrap();
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("other"), b"foreign").unwrap();
        assert!(matches!(log.copied(), Err(Error::StaleReference)));
        drop(log);
        assert!(reconcile(&journal, id, &AtomicBool::new(false)).is_err());
        assert_eq!(fs::read(stage.join("other")).unwrap(), b"foreign");
    }

    #[test]
    fn interrupted_copy_never_claims_a_missing_original() {
        let (root, journal, mut log) = interrupted_move();
        let id = log.id;
        let stage = log.record.destination_backup();
        fs::create_dir(&stage).unwrap();
        log.started_directory().unwrap();
        drop(log);
        fs::rename(root.0.join("original"),root.0.join("away")).unwrap();
        assert!(reconcile(&journal, id, &AtomicBool::new(false)).is_err());
        assert!(stage.exists());
        assert!(!root.0.join("original").exists());
    }

    #[test]
    fn reconcile_parked_source_and_interrupted_undo() {
        for restoring in [false, true] {
            let (root, journal, mut log) = interrupted_move();
            finish_copy(&mut log);
            let id = log.id;
            let original = root.0.join("original");
            let parked = log.record.destination_backup();
            fs::write(root.0.join("published"), b"unrelated").unwrap();
            fs::rename(&original, log.record.source_backup()).unwrap();
            if restoring {
                transition(&mut log.db, id, PREPARING, RESTORING, 1).unwrap();
            }
            drop(log);
            let cancel = AtomicBool::new(false);
            fs::create_dir(&original).unwrap();
            assert!(reconcile(&journal, id, &cancel).is_err());
            fs::rename(&original, root.0.join("unrelated")).unwrap();
            assert!(reconcile(&journal, id, &AtomicBool::new(true)).is_err());
            assert_eq!(
                reconcile(&journal, id, &cancel).unwrap(),
                CrossVolumeState::Restored
            );
            assert_eq!(fs::read(original.join("file")).unwrap(), b"original");
            assert!(parked.join("file").is_file());
            assert_eq!(fs::read(root.0.join("published")).unwrap(), b"unrelated");
        }
    }

    #[test]
    fn reconcile_published_rebuilds_undo_only_for_same_object() {
        let (root, journal, mut log) = interrupted_move();
        finish_copy(&mut log);
        let id = log.id;
        let published = root.0.join("published");
        fs::rename(root.0.join("original"), log.record.source_backup()).unwrap();
        fs::create_dir(&published).unwrap();
        let staged = log.record.destination_backup();
        fs::rename(&staged, root.0.join("copy")).unwrap();
        drop(log);
        let cancel = AtomicBool::new(false);
        assert!(reconcile(&journal, id, &cancel).is_err());
        fs::rename(&published, root.0.join("foreign")).unwrap();
        fs::rename(root.0.join("copy"), &published).unwrap();
        assert_eq!(
            reconcile(&journal, id, &cancel).unwrap(),
            CrossVolumeState::Available
        );
        assert_eq!(
            available_ids(&open_undo(&journal).unwrap()).unwrap(),
            vec![id]
        );
    }

    #[test]
    fn cleanup_retry_requires_same_survivor_and_confirmation() {
        let (root, journal, mut log) = interrupted_move();
        finish_copy(&mut log);
        let id = log.id;
        let backup = log.record.destination_backup();
        log.record.cleanup_from = Some(RESTORED);
        log.db
            .execute(
                "UPDATE cross_volume_moves SET payload=?1,state=?2 WHERE id=?3",
                params![serde_json::to_vec(&log.record).unwrap(), DISCARDING, id],
            )
            .unwrap();
        drop(log);
        let browser = Browser::start().unwrap();
        let retry = || {
            browser
                .discard_cross_volume_backup(journal.clone(), id, CrossVolumeState::CleanupPending)
                .unwrap()
        };
        let original = root.0.join("original");
        fs::rename(&original, root.0.join("saved")).unwrap();
        fs::create_dir(&original).unwrap();
        assert!(matches!(retry().wait(Duration::from_secs(30)), Err(Error::StaleReference)));
        assert!(backup.exists());
        fs::rename(&original, root.0.join("foreign")).unwrap();
        fs::rename(root.0.join("saved"), original).unwrap();
        ready(retry());
        assert!(!backup.exists());
    }

    #[test]
    #[ignore = "requires KEY_SHELL_TEST_SECOND_VOLUME on a different writable Windows volume"]
    fn journaled_move_undo_and_discard_across_volumes() {
        let second = PathBuf::from(std::env::var_os("KEY_SHELL_TEST_SECOND_VOLUME").unwrap());
        let source_root = Fixture::new(&std::env::temp_dir());
        let destination_root = Fixture::new(&second);
        let source = source_root.0.join("original");
        let destination = destination_root.0.join("published");
        let journal = source_root.0.join("undo.sqlite3");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("file.txt"), b"original").unwrap();
        let browser = Browser::start().unwrap();
        let origin_folder = ready(
            browser
                .resolve_location(Locator::Path(source_root.0.clone()))
                .unwrap(),
        );
        let folder = ready(
            browser
                .resolve_location(Locator::Path(destination_root.0.clone()))
                .unwrap(),
        );
        let legacy_id = seed_legacy_journal(&journal, &origin_folder);
        let action = FileAction::Move {
            source: Target::from_name(origin_folder.clone(), "original".into()).unwrap(),
            folder: folder.clone(),
            name: "published".into(),
        };
        let result = ready(
            browser
                .file_batch_with_journal(vec![action], Collision::Fail, journal.clone())
                .unwrap()
                .request,
        );
        let [
            ItemResult::Done {
                recovery_id: Some(id),
                retained_source: Some(backup),
                ..
            },
        ] = result.as_slice()
        else {
            panic!("expected a durable cross-volume receipt, got {result:?}");
        };
        let id = *id;
        assert!(!source.exists());
        assert_eq!(fs::read(backup.join("file.txt")).unwrap(), b"original");
        assert_eq!(fs::read(destination.join("file.txt")).unwrap(), b"original");
        drop(browser);

        let browser = Browser::start().unwrap();
        assert_eq!(
            ready(browser.undo_history(journal.clone(), 10).unwrap()),
            [
                (id, UndoState::Available),
                (legacy_id, UndoState::Available)
            ]
        );
        ready(
            browser
                .apply_saved_undo(journal.clone(), legacy_id)
                .unwrap(),
        );
        assert_eq!(
            fs::read(source_root.0.join("legacy.txt")).unwrap(),
            b"legacy"
        );
        assert_eq!(
            ready(
                browser
                    .cross_volume_backup_space(journal.clone(), id)
                    .unwrap()
            ),
            BackupSpace {
                files: 1,
                logical_bytes: 8
            }
        );
        fs::create_dir(&source).unwrap();
        assert!(matches!(
            browser
                .apply_saved_undo(journal.clone(), id)
                .unwrap()
                .wait(Duration::from_secs(30)),
            Err(Error::Conflict)
        ));
        fs::remove_dir(&source).unwrap();
        fs::write(destination.join("file.txt"), b"edited after move").unwrap();
        let concurrent_browser = Browser::start().unwrap();
        let first = browser.apply_saved_undo(journal.clone(), id).unwrap();
        let second = concurrent_browser
            .apply_saved_undo(journal.clone(), id)
            .unwrap();
        let restored = match (
            first.wait(Duration::from_secs(30)),
            second.wait(Duration::from_secs(30)),
        ) {
            (Ok(Some(result)), Err(Error::Conflict)) | (Err(Error::Conflict), Ok(Some(result))) => {
                result
            }
            pair => panic!("expected one undo to win, got {pair:?}"),
        };
        let ItemResult::Done {
            retained_source: Some(parked),
            ..
        } = restored
        else {
            panic!("expected a parked destination, got {restored:?}");
        };
        assert!(!destination.exists());
        assert_eq!(fs::read(source.join("file.txt")).unwrap(), b"original");
        assert_eq!(
            fs::read(parked.join("file.txt")).unwrap(),
            b"edited after move"
        );
        assert_eq!(
            ready(
                browser
                    .cross_volume_backup_space(journal.clone(), id)
                    .unwrap()
            ),
            BackupSpace {
                files: 1,
                logical_bytes: 17
            }
        );
        assert!(matches!(
            browser
                .discard_cross_volume_backup(journal.clone(), id, CrossVolumeState::Available)
                .unwrap()
                .wait(Duration::from_secs(30)),
            Err(Error::Conflict)
        ));
        ready(
            browser
                .discard_cross_volume_backup(journal.clone(), id, CrossVolumeState::Restored)
                .unwrap(),
        );
        assert!(!parked.exists());
        assert!(source.exists());
        let history = ready(
            browser
                .cross_volume_recovery_history(journal.clone(), 10)
                .unwrap(),
        );
        assert_eq!(history[0].state, CrossVolumeState::Discarded);
        assert_eq!(
            ready(browser.undo_history(journal.clone(), 10).unwrap()),
            [
                (id, UndoState::Completed),
                (legacy_id, UndoState::Completed)
            ]
        );

        let action = FileAction::Move {
            source: Target::from_name(origin_folder, "original".into()).unwrap(),
            folder,
            name: "published".into(),
        };
        let result = ready(
            browser
                .file_batch_with_journal(vec![action], Collision::Fail, journal.clone())
                .unwrap()
                .request,
        );
        let [
            ItemResult::Done {
                recovery_id: Some(id),
                retained_source: Some(backup),
                ..
            },
        ] = result.as_slice()
        else {
            panic!("expected a second durable receipt, got {result:?}");
        };
        let relocated = destination_root.0.join("relocated");
        fs::rename(&destination, &relocated).unwrap();
        assert!(
            browser
                .discard_cross_volume_backup(journal.clone(), *id, CrossVolumeState::Available)
                .unwrap()
                .wait(Duration::from_secs(30))
                .is_err()
        );
        assert!(backup.exists());
        fs::rename(relocated, &destination).unwrap();
        ready(
            browser
                .discard_cross_volume_backup(journal.clone(), *id, CrossVolumeState::Available)
                .unwrap(),
        );
        assert!(!backup.exists());
        assert_eq!(fs::read(destination.join("file.txt")).unwrap(), b"original");
        assert!(matches!(
            browser
                .apply_saved_undo(journal, *id)
                .unwrap()
                .wait(Duration::from_secs(30)),
            Err(Error::Conflict)
        ));
    }
}
