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
}

#[derive(Debug)]
pub struct CrossVolumeRecovery {
    pub id: i64,
    pub state: CrossVolumeState,
    pub original: PathBuf,
    pub destination: PathBuf,
    pub source_backup: PathBuf,
    pub destination_backup: PathBuf,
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
    staged_item: ItemRef,
}

impl Record {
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
                &self.staged_item,
            ),
            _ => Err(Error::Conflict),
        }
    }

    fn to_public(&self, id: i64, state: i64) -> CrossVolumeRecovery {
        CrossVolumeRecovery {
            id,
            state: public_state(state),
            original: self.original.folder.path().join(&self.original.name),
            destination: self.destination_folder.path().join(&self.destination_name),
            source_backup: self.source_backup(),
            destination_backup: self.destination_backup(),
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

pub(super) struct MoveLog {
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
    let (_, staged_item) = capture_child(&staging_folder, OsStr::new(STAGED_NAME))?;
    let record = Record {
        original: original.clone(),
        destination_folder: destination_folder.clone(),
        destination_name: destination
            .file_name()
            .ok_or(Error::InvalidInput)?
            .to_owned(),
        recovery_folder,
        staging_folder,
        staged_item,
    };
    let payload = serde_json::to_vec(&record).map_err(|_| Error::InvalidRecord)?;
    let mut db = open_undo(journal)?;
    let tx = db.transaction_with_behavior(Immediate)?;
    tx.execute("INSERT INTO undo_history(payload,state) VALUES(X'',1)", [])?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO cross_volume_moves(id,payload,state) VALUES(?1,?2,?3)",
        params![id, payload, PREPARING],
    )?;
    tx.commit()?;
    Ok(MoveLog { db, id })
}

impl MoveLog {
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
            &record.staged_item,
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

impl Browser {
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
            let backup = record.checked_backup(confirmed_state)?;
            if confirmed_state == CrossVolumeState::Available {
                check_item(
                    &record.destination_folder,
                    &record.destination_name,
                    &record.staged_item,
                )?;
            }
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let native = extended_path(&backup);
            let metadata = fs::symlink_metadata(&native)?;
            set_state(&tx, id, previous, DISCARDING)?;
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
        ).unwrap();
        for id in 3..=68 {
            db.execute("INSERT INTO undo_history VALUES(?1,2)", [id]).unwrap();
        }
        assert_eq!(available_ids(&db).unwrap(), vec![1]);
    }

    #[test]
    fn cancellation_exits_paused_transfer() {
        assert!(matches!(wait_for_resume(&AtomicBool::new(true), &AtomicBool::new(true)), Err(Error::Cancelled)));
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
