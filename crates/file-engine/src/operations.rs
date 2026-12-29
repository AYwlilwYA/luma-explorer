use crate::browse::{browse_error, capture_child, child_name, extended_path, reopen, verify_child};
use crate::shell::{ShellLocation, ShellRef, Sta, item_at, recycle_reference, wide};
use crate::{Browser, DirectoryEntry, Error, ItemRef, LocationRef, Request};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, PCWSTR, Ref, implement};

mod move_recovery;
pub use move_recovery::{BackupSpace, CrossVolumeRecovery, CrossVolumeState};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Target {
    folder: LocationRef,
    name: OsString,
    item: ItemRef,
}

impl Target {
    pub fn from_entry(folder: LocationRef, entry: &DirectoryEntry) -> Result<Self, Error> {
        Ok(Self {
            folder,
            name: entry.name.clone(),
            item: entry.item.clone().ok_or(Error::Unsupported)?,
        })
    }

    pub(crate) fn from_name(folder: LocationRef, name: OsString) -> Result<Self, Error> {
        let (_, item) = capture_child(&folder, &name)?;
        Ok(Self { folder, name, item })
    }
    pub(crate) fn check(&self) -> Result<PathBuf, Error> {
        verify_child(&self.folder, &self.name, &self.item)
    }

    pub(crate) fn preview_on_share(&self) -> bool {
        crate::browse::Browser::is_share_path(self.folder.path())
    }

    pub(crate) fn open_preview(&self) -> Result<(PathBuf, std::fs::File), Error> {
        use std::os::windows::io::FromRawHandle;
        use windows::Win32::Foundation::GENERIC_READ;

        let (path, item, handle) = crate::browse::open_child(
            &self.folder,
            &self.name,
            GENERIC_READ.0,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
        )?;
        if item != self.item {
            return Err(Error::StaleReference);
        }
        let attributes = handle.file_info().map_err(browse_error)?.dwFileAttributes;
        let excluded = FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_DIRECTORY
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        if attributes & excluded.0 != 0 {
            return Err(Error::Unsupported);
        }
        let handle = std::mem::ManuallyDrop::new(handle);
        Ok((path, unsafe { std::fs::File::from_raw_handle(handle.0.0) }))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Collision {
    #[default]
    Fail,
    Skip,
    KeepBoth,
}

#[derive(Clone, Debug)]
pub enum FileAction {
    NewFile {
        folder: LocationRef,
        name: OsString,
    },
    NewDirectory {
        folder: LocationRef,
        name: OsString,
    },
    Rename {
        source: Target,
        name: OsString,
    },
    Copy {
        source: Target,
        folder: LocationRef,
        name: OsString,
    },
    Move {
        source: Target,
        folder: LocationRef,
        name: OsString,
    },
    Recycle(Target),
    Trash {
        source: Target,
        vault: LocationRef,
    },
    DeletePermanently(Target),
    Restore(ShellRef),
}

#[derive(Debug)]
pub enum ItemResult {
    Done {
        output: Option<PathBuf>,
        recycled: Option<ShellRef>,
        undo: Option<UndoAction>,
        retained_source: Option<PathBuf>,
        recovery_id: Option<i64>,
    },
    Skipped,
    Failed(Error),
    NotAttempted,
}

#[derive(Debug)]
pub struct UndoAction(Box<FileAction>);

impl UndoAction {
    /// 仅当改名后的对象与调用方保存的源身份相同时生成逆操作。
    pub fn after_verified_rename(source: &Target, folder: &LocationRef, name: &OsStr) -> Option<Self> {
        validate_name(name).ok()?;
        undo_move(source, folder, &folder.path().join(name))
    }

    pub fn into_action(self) -> FileAction {
        *self.0
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedMove {
    source: Target,
    folder: LocationRef,
    name: OsString,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UndoState {
    Available,
    NeedsInspection,
    Completed,
}

impl Browser {
    pub fn save_undo(&self, journal: PathBuf, undo: UndoAction) -> Result<Request<i64>, Error> {
        let FileAction::Move {
            source,
            folder,
            name,
        } = undo.into_action()
        else {
            return Err(Error::Unsupported);
        };
        self.submit_operation("save_undo", move |cancel| {
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let db = open_undo(&journal)?;
            let data = serde_json::to_vec(&PersistedMove {
                source,
                folder,
                name,
            })
            .map_err(|_| Error::InvalidRecord)?;
            db.execute(
                "INSERT INTO undo_history(payload,state) VALUES(?1,0)",
                [&data],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn undo_history(
        &self,
        journal: PathBuf,
        limit: usize,
    ) -> Result<Request<Vec<(i64, UndoState)>>, Error> {
        if !(1..=1000).contains(&limit) {
            return Err(Error::InvalidInput);
        }
        self.submit("undo_history", move |_| {
            let db = open_undo(&journal)?;
            let mut stmt =
                db.prepare("SELECT id,state FROM undo_history ORDER BY id DESC LIMIT ?1")?;
            let history = stmt
                .query_map([limit as i64], |row| {
                    let state = match row.get::<_, u8>(1)? {
                        0 => UndoState::Available,
                        2 => UndoState::Completed,
                        _ => UndoState::NeedsInspection,
                    };
                    Ok((row.get(0)?, state))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(history)
        })
    }

    pub fn available_undo_ids(&self, journal: PathBuf) -> Result<Request<Vec<i64>>, Error> {
        self.submit("available_undo_ids", move |_| {
            if !journal.try_exists()? {
                return Ok(Vec::new());
            }
            let db = open_undo(&journal)?;
            available_ids(&db)
        })
    }

    /// 只读检查同卷移动的整批凭据。执行时仍由 apply_saved_undo 单独认领与复核。
    pub fn preflight_saved_moves(&self, journal: PathBuf, ids: Vec<i64>) -> Result<Request<()>, Error> {
        self.submit_operation("preflight_saved_moves", move |cancel| {
            let db = open_undo(&journal)?;
            let mut query = db.prepare("SELECT payload FROM undo_history WHERE id=?1 AND state=0")?;
            for id in ids {
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                let data: Vec<u8> = query.query_row([id], |row| row.get(0))
                    .map_err(|e| match e {
                        rusqlite::Error::QueryReturnedNoRows => Error::Conflict,
                        other => other.into(),
                    })?;
                let entry: PersistedMove = serde_json::from_slice(&data).map_err(|_| Error::InvalidRecord)?;
                check_move_target(&entry.source, &entry.folder, &entry.name)?;
            }
            Ok(())
        })
    }

    pub fn apply_saved_undo(
        &self,
        journal: PathBuf,
        id: i64,
    ) -> Result<Request<ItemResult>, Error> {
        if id <= 0 {
            return Err(Error::InvalidInput);
        }
        self.submit_operation("apply_saved_undo", move |cancel| {
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let mut db = open_undo(&journal)?;
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if tx.execute(
                "UPDATE undo_history SET state=1 WHERE id=?1 AND state=0",
                [id],
            )? != 1
            {
                return Err(Error::Conflict);
            }
            if let Some(record) = move_recovery::load(&tx, id)? {
                let _lease = move_recovery::lease(&journal, id)?;
                move_recovery::claim_restore(&tx, id)?;
                tx.commit()?;
                return move_recovery::restore(&mut db, id, &record, cancel);
            }
            let data: Vec<u8> = tx.query_row(
                "SELECT payload FROM undo_history WHERE id=?1",
                [id],
                |row| row.get(0),
            )?;
            let entry: PersistedMove =
                serde_json::from_slice(&data).map_err(|_| Error::InvalidRecord)?;
            if !crate::browse::valid_location(entry.source.folder.path())
                || !crate::browse::valid_location(entry.folder.path())
            {
                return Err(Error::InvalidRecord);
            }
            tx.commit()?;
            if cancel.load(Relaxed) {
                db.execute("UPDATE undo_history SET state=0 WHERE id=?1", [id])?;
                return Err(Error::Cancelled);
            }
            let result = run(
                FileAction::Move {
                    source: entry.source.clone(),
                    folder: entry.folder.clone(),
                    name: entry.name.clone(),
                },
                Collision::Fail,
                cancel,
                &AtomicBool::new(false),
                &AtomicU64::new(0),
                None,
            );
            let state = match &result {
                Ok(_) => 2,
                Err(Error::Conflict) => 0,
                // 被占用时只有原件仍在且目标仍空才允许重新认领。
                Err(Error::Windows(code))
                    if [windows::Win32::Foundation::ERROR_SHARING_VIOLATION,
                        windows::Win32::Foundation::ERROR_LOCK_VIOLATION,
                        windows::Win32::Foundation::ERROR_ACCESS_DENIED]
                        .iter().any(|e| e.to_hresult().0 as u32 == *code)
                        && check_move_target(&entry.source, &entry.folder, &entry.name).is_ok() => 0,
                Err(_) => 1,
            };
            db.execute(
                "UPDATE undo_history SET state=?1 WHERE id=?2",
                rusqlite::params![state, id],
            )
            .map_err(|_| Error::OutcomeUnknown)?;
            result
        })
    }
}

fn check_move_target(source: &Target, folder: &LocationRef, name: &OsStr) -> Result<(), Error> {
    if !crate::browse::valid_location(source.folder.path()) || !crate::browse::valid_location(folder.path()) {
        return Err(Error::InvalidRecord);
    }
    validate_name(name)?;
    source.check()?;
    reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    match fs::symlink_metadata(extended_path(&folder.path().join(name))) {
        Ok(_) => Err(Error::Conflict),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(e)),
    }
}

impl FileAction {
    /// 在工作线程上预检重做；不创建目标、不占用撤销凭据。
    pub fn preflight_move(&self) -> Result<(), Error> {
        let Self::Move { source, folder, name } = self else { return Err(Error::Unsupported); };
        check_move_target(source, folder, name)
    }
}

fn available_ids(db: &rusqlite::Connection) -> Result<Vec<i64>, Error> {
    let mut stmt = db.prepare("SELECT id FROM undo_history WHERE state=0 ORDER BY id")?;
    Ok(stmt.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
}

fn open_undo(path: &Path) -> Result<rusqlite::Connection, Error> {
    const APPLICATION_ID: u32 = 0x4b53554e;
    if !crate::browse::valid_location(path) {
        return Err(Error::InvalidInput);
    }
    let mut db = rusqlite::Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let id: u32 = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if id == 0 {
        let contents: u32 =
            tx.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
        if contents != 0 {
            return Err(Error::UnexpectedDatabase);
        }
        tx.execute_batch("CREATE TABLE undo_history(id INTEGER PRIMARY KEY AUTOINCREMENT,payload BLOB NOT NULL,state INTEGER NOT NULL CHECK(state IN (0,1,2)))")?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    } else if id != APPLICATION_ID {
        return Err(Error::UnexpectedDatabase);
    }
    move_recovery::ensure_schema(&tx)?;
    tx.commit()?;
    Ok(db)
}

pub struct FileBatch {
    pub request: Request<Vec<ItemResult>>,
    paused: Arc<AtomicBool>,
    processed: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    pub total: usize,
}

impl FileBatch {
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Relaxed);
    }

    pub fn progress(&self) -> (u64, u64) {
        (self.processed.load(Relaxed), self.bytes.load(Relaxed))
    }
}

impl Browser {
    pub fn file_batch(
        &self,
        actions: Vec<FileAction>,
        collision: Collision,
    ) -> Result<FileBatch, Error> {
        self.submit_file_batch(actions, collision, None)
    }

    pub fn file_batch_with_journal(
        &self,
        actions: Vec<FileAction>,
        collision: Collision,
        journal: PathBuf,
    ) -> Result<FileBatch, Error> {
        if !crate::browse::valid_location(&journal) {
            return Err(Error::InvalidInput);
        }
        self.submit_file_batch(actions, collision, Some(journal))
    }

    fn submit_file_batch(
        &self,
        actions: Vec<FileAction>,
        collision: Collision,
        journal: Option<PathBuf>,
    ) -> Result<FileBatch, Error> {
        if actions.is_empty() || actions.len() > 10_000 {
            return Err(Error::InvalidInput);
        }
        let total = actions.len();
        let paused = Arc::new(AtomicBool::new(false));
        let processed = Arc::new(AtomicU64::new(0));
        let bytes = Arc::new(AtomicU64::new(0));
        let request = self.submit_operation("file_batch", {
            let paused = paused.clone();
            let processed = processed.clone();
            let bytes = bytes.clone();
            move |cancel| {
                let results = actions
                    .into_iter()
                    .map(|action| {
                        if cancel.load(Relaxed) {
                            return ItemResult::NotAttempted;
                        }
                        let result =
                            match run(action, collision, cancel, &paused, &bytes, journal.as_deref()) {
                                Ok(result) => result,
                                Err(Error::Conflict) if matches!(collision, Collision::Skip) => {
                                    ItemResult::Skipped
                                }
                                Err(error) => ItemResult::Failed(error),
                            };
                        processed.fetch_add(1, Relaxed);
                        result
                    })
                    .collect();
                Ok(results)
            }
        })?;
        Ok(FileBatch {
            request,
            paused,
            processed,
            bytes,
            total,
        })
    }
}

fn run(
    action: FileAction,
    collision: Collision,
    cancel: &Arc<AtomicBool>,
    paused: &AtomicBool,
    bytes: &AtomicU64,
    journal: Option<&Path>,
) -> Result<ItemResult, Error> {
    wait_for_resume(cancel, paused)?;
    let mut undo = None;
    let mut retained_source = None;
    let mut recovery_id = None;
    let out = match action {
        FileAction::NewFile { folder, name } => {
            let path = destination(&folder, &name, collision)?;
            fs::File::create_new(extended_path(&path)).map_err(io_error)?;
            Some(path)
        }
        FileAction::NewDirectory { folder, name } => {
            let path = destination(&folder, &name, collision)?;
            fs::create_dir(extended_path(&path)).map_err(io_error)?;
            Some(path)
        }
        FileAction::Rename { source, name } => {
            let path = source.check()?;
            let target = destination(&source.folder, &name, collision)?;
            move_entry(&path, &target, false)?;
            undo = undo_move(&source, &source.folder, &target);
            Some(target)
        }
        FileAction::Copy {
            source,
            folder,
            name,
        } => {
            let src = source.check()?;
            let dst = destination(&folder, &name, collision)?;
            let from = fs::canonicalize(&src).map_err(io_error)?;
            let target_parent = fs::canonicalize(folder.path()).map_err(io_error)?;
            if target_parent.starts_with(&from) {
                return Err(Error::InvalidInput);
            }
            copy_entry(&src, &dst, cancel, paused, bytes)?;
            Some(dst)
        }
        FileAction::Move {
            source,
            folder,
            name,
        } => {
            let src = source.check()?;
            let dst = destination(&folder, &name, collision)?;
            let metadata = fs::symlink_metadata(extended_path(&src)).map_err(io_error)?;
            match move_entry(&src, &dst, metadata.is_file() && journal.is_none()) {
                Ok(()) => undo = undo_move(&source, &folder, &dst),
                Err(Error::Windows(code))
                    if (metadata.is_dir() || (journal.is_some() && metadata.is_file()))
                        && code
                            == windows::Win32::Foundation::ERROR_NOT_SAME_DEVICE
                                .to_hresult()
                                .0 as u32 =>
                {
                    let (backup, id) = move_across_volumes(
                        &source, &folder, &src, &dst, cancel, paused, bytes, journal,
                        |staged, _| move_entry(staged, &dst, false),
                    )?;
                    retained_source = Some(backup);
                    recovery_id = id;
                }
                Err(error) => return Err(error),
            }
            Some(dst)
        }
        FileAction::DeletePermanently(target) => {
            let path = extended_path(&target.check()?);
            let path = Path::new(&path);
            let attrs = fs::symlink_metadata(path)
                .map_err(io_error)?
                .file_attributes();
            if attrs & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
                fs::remove_file(path).map_err(io_error)?;
            } else if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                fs::remove_dir(path).map_err(io_error)?;
            } else {
                fs::remove_dir_all(path).map_err(|_| Error::OutcomeUnknown)?;
            }
            None
        }
        FileAction::Recycle(target) => return recycle(&target.check()?, cancel),
        FileAction::Trash { source, vault } => {
            let path = source.check()?;
            let target = destination(&vault, &source.name, Collision::KeepBoth)?;
            move_entry(&path, &target, false)?;
            undo = undo_move(&source, &vault, &target);
            Some(target)
        }
        FileAction::Restore(_) => return Err(Error::Unsupported),
    };
    Ok(ItemResult::Done {
        output: out,
        recycled: None,
        undo,
        retained_source,
        recovery_id,
    })
}

fn staging_directory(parent: &Path) -> Result<PathBuf, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let serial = NEXT.fetch_add(1, Relaxed);
        let path = parent.join(format!(".key-shell-move-{}-{serial}", std::process::id()));
        match fs::create_dir(extended_path(&path)) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(io_error(error)),
        }
    }
    Err(Error::Conflict)
}

impl Target {
    /// 由传输线程调用。发布方必须同时保留原目标，失败时不得消耗暂存文件。
    pub fn move_with_backup(
        &self,
        folder: &LocationRef,
        journal: &Path,
        cancel: &AtomicBool,
        paused: &AtomicBool,
        bytes: &AtomicU64,
        publish: impl FnOnce(&Path, &Path) -> Result<(), Error>,
    ) -> Result<i64, Error> {
        let src = self.check()?;
        validate_name(&self.name)?;
        reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
        let dst = folder.path().join(&self.name);
        if !fs::symlink_metadata(extended_path(&src))?.is_file() ||
            !fs::symlink_metadata(extended_path(&dst))?.is_file() {
            return Err(Error::InvalidInput);
        }
        let (_, id) = move_across_volumes(self, folder, &src, &dst, cancel, paused, bytes,
            Some(journal), publish)?;
        id.ok_or(Error::OutcomeUnknown)
    }
}

#[allow(clippy::too_many_arguments)]
fn move_across_volumes(
    source: &Target,
    folder: &LocationRef,
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    paused: &AtomicBool,
    bytes: &AtomicU64,
    journal: Option<&Path>,
    publish: impl FnOnce(&Path, &Path) -> Result<(), Error>,
) -> Result<(PathBuf, Option<i64>), Error> {
    let src_parent = src.parent().ok_or(Error::InvalidInput)?;
    let dst_parent = dst.parent().ok_or(Error::InvalidInput)?;
    let from = fs::canonicalize(extended_path(src)).map_err(io_error)?;
    let to = fs::canonicalize(extended_path(dst_parent)).map_err(io_error)?;
    if to.starts_with(&from) {
        return Err(Error::InvalidInput);
    }
    if let Some(journal) = journal {
        let parent = journal.parent().ok_or(Error::InvalidInput)?;
        let parent = fs::canonicalize(extended_path(parent)).map_err(io_error)?;
        if parent.starts_with(&from) {
            return Err(Error::InvalidInput);
        }
    }
    let staging = staging_directory(dst_parent)?;
    let staged = staging.join("data");
    let interrupted = |source_backup| Error::MoveInterrupted {
        source_backup,
        destination_staging: staging.clone(),
    };
    let recovery_dir = staging_directory(src_parent).map_err(|_| interrupted(None))?;
    let recovery = recovery_dir.join(src.file_name().ok_or(Error::InvalidInput)?);
    let mut log = journal
        .map(|journal| {
            move_recovery::prepare(journal, source, folder, dst, &recovery_dir, &staging)
        })
        .transpose()
        .map_err(|error| {
            tracing::warn!(%error, "cross-volume recovery registration failed");
            let _ = fs::remove_dir(extended_path(&recovery_dir));
            interrupted(None)
        })?;
    let copied = copy_entry_tracked(src, &staged, cancel, paused, bytes, || {
        if let Some(log) = log.as_mut() {
            log.started_directory()?;
        }
        Ok(())
    })
        .and_then(|_| wait_for_resume(cancel, paused))
        .and_then(|_| source.check())
        .and_then(|_| reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0)));
    if copied.is_err() {
        if log.is_none() {
            let _ = fs::remove_dir(extended_path(&recovery_dir));
        }
        return Err(interrupted(None));
    }
    if let Some(log) = log.as_mut() {
        log.copied().map_err(|_| interrupted(None))?;
    }
    if move_entry(src, &recovery, false).is_err() {
        if log.is_none() { let _ = fs::remove_dir(extended_path(&recovery_dir)); }
        return Err(interrupted(None));
    }
    if let Some(log) = &log {
        log.verify_pair().map_err(|_| interrupted(Some(recovery.clone())))?;
    }
    let published = wait_for_resume(cancel, paused)
        .and_then(|_| reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0)))
        .and_then(|_| publish(&staged, &recovery));
    if published.is_err() {
        let backup = if move_entry(&recovery, src, false).is_ok() {
            if log.is_none() { let _ = fs::remove_dir(extended_path(&recovery_dir)); }
            None
        } else {
            Some(recovery)
        };
        return Err(interrupted(backup));
    }
    let id = if let Some(log) = log {
        Some(log.publish().map_err(|error| {
            tracing::warn!(%error, "cross-volume recovery commit could not be recorded");
            interrupted(Some(recovery.clone()))
        })?)
    } else {
        let _ = fs::remove_dir(extended_path(&staging));
        None
    };
    Ok((recovery, id))
}

fn undo_move(source: &Target, folder: &LocationRef, destination: &Path) -> Option<UndoAction> {
    let name = destination.file_name()?.to_owned();
    let (_, item) = capture_child(folder, &name).ok()?;
    if !item.same_file(&source.item) {
        return None;
    }
    let current = Target {
        folder: folder.clone(),
        name,
        item,
    };
    Some(UndoAction(Box::new(FileAction::Move {
        source: current,
        folder: source.folder.clone(),
        name: source.name.clone(),
    })))
}

fn validate_name(name: &OsStr) -> Result<(), Error> {
    let units = name.encode_wide().collect::<Vec<_>>();
    if !child_name(&units)
        || units.len() > 255
        || units.last().is_some_and(|c| matches!(c, 32 | 46))
        || units
            .iter()
            .any(|c| matches!(*c, 1..=31 | 34 | 42 | 60 | 62 | 63 | 124))
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

fn destination(folder: &LocationRef, name: &OsStr, collision: Collision) -> Result<PathBuf, Error> {
    validate_name(name)?;
    reopen(folder, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    if !matches!(collision, Collision::KeepBoth) {
        return Ok(folder.path().join(name));
    }
    let filename = Path::new(name);
    for suffix in 0..10_000 {
        let candidate = if suffix == 0 {
            name.to_owned()
        } else {
            let mut candidate = filename.file_stem().unwrap_or(name).to_owned();
            candidate.push(format!(" ({suffix})"));
            if let Some(ext) = filename.extension() {
                candidate.push(".");
                candidate.push(ext);
            }
            candidate
        };
        validate_name(&candidate)?;
        let path = folder.path().join(candidate);
        match fs::symlink_metadata(extended_path(&path)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(path),
            Err(error) => return Err(io_error(error)),
            Ok(_) => {}
        }
    }
    Err(Error::Conflict)
}

pub(crate) fn move_entry(
    from: &Path,
    to: &Path,
    allow_cross_volume_file: bool,
) -> Result<(), Error> {
    let a = wide(&extended_path(from));
    let b = wide(&extended_path(to));
    let flags = if allow_cross_volume_file {
        MOVEFILE_COPY_ALLOWED
    } else {
        MOVE_FILE_FLAGS(0)
    };
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), flags) }.map_err(native_error)?;
    if allow_cross_volume_file
        && !matches!(fs::symlink_metadata(extended_path(from)), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    {
        return Err(Error::OutcomeUnknown);
    }
    Ok(())
}

struct CopyProgress<'a> {
    cancel: &'a AtomicBool,
    paused: &'a AtomicBool,
    bytes: &'a AtomicU64,
    last: u64,
}

unsafe extern "system" fn copied(
    _size: i64,
    total: i64,
    _stream_size: i64,
    _stream_total: i64,
    _stream: u32,
    _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _source: windows::Win32::Foundation::HANDLE,
    _destination: windows::Win32::Foundation::HANDLE,
    data: *const core::ffi::c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    let feedback = unsafe { &mut *data.cast_mut().cast::<CopyProgress<'_>>() };
    let total = total.max(0) as u64;
    feedback
        .bytes
        .fetch_add(total.saturating_sub(feedback.last), Relaxed);
    feedback.last = total;
    if wait_for_resume(feedback.cancel, feedback.paused).is_err() {
        PROGRESS_CANCEL
    } else {
        PROGRESS_CONTINUE
    }
}

fn wait_for_resume(cancel: &AtomicBool, paused: &AtomicBool) -> Result<(), Error> {
    while paused.load(Relaxed) && !cancel.load(Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    if cancel.load(Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
}

fn copy_entry(src: &Path, dst: &Path, cancel: &AtomicBool, paused: &AtomicBool, bytes: &AtomicU64) -> Result<(), Error> {
    copy_entry_tracked(src, dst, cancel, paused, bytes, || Ok(()))
}

fn copy_entry_tracked(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    paused: &AtomicBool,
    bytes: &AtomicU64,
    on_directory: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    let mut register = Some(on_directory);
    let mut stack = vec![(src.to_owned(), dst.to_owned())];
    let mut changed = false;
    while let Some((from, to)) = stack.pop() {
        let result = (|| {
            wait_for_resume(cancel, paused)?;
            let metadata = fs::symlink_metadata(extended_path(&from)).map_err(io_error)?;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                return Err(Error::Unsupported);
            }
            if metadata.is_dir() {
                fs::create_dir(extended_path(&to)).map_err(io_error)?;
                changed = true;
                if let Some(register) = register.take() {
                    register()?;
                }
                for child in fs::read_dir(extended_path(&from)).map_err(io_error)? {
                    wait_for_resume(cancel, paused)?;
                    let child = child.map_err(io_error)?;
                    stack.push((from.join(child.file_name()), to.join(child.file_name())));
                }
            } else {
                let a = wide(&extended_path(&from));
                let b = wide(&extended_path(&to));
                let mut feedback = CopyProgress {
                    cancel,
                    paused,
                    bytes,
                    last: 0,
                };
                let result = unsafe {
                    CopyFileExW(
                        PCWSTR(a.as_ptr()),
                        PCWSTR(b.as_ptr()),
                        Some(copied),
                        Some(std::ptr::from_mut(&mut feedback).cast()),
                        None,
                        COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK,
                    )
                };
                result.map_err(native_error)?;
                changed = true;
            }
            Ok(())
        })();
        if let Err(error) = result {
            return Err(if changed {
                Error::OutcomeUnknown
            } else {
                error
            });
        }
    }
    Ok(())
}

#[implement(IFileOperationProgressSink)]
struct RecycleSink {
    cancel: Arc<AtomicBool>,
    receipt: Arc<Mutex<Option<Result<ShellRef, Error>>>>,
}

impl IFileOperationProgressSink_Impl for RecycleSink_Impl {
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        E_ABORT.ok()
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        E_ABORT.ok()
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        E_ABORT.ok()
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 || self.cancel.load(Relaxed) {
            return E_ABORT.ok();
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        created: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        let captured = if result.is_ok() && result != COPYENGINE_S_USER_IGNORED {
            created
                .as_ref()
                .ok_or(Error::OutcomeUnknown)
                .and_then(recycle_reference)
        } else {
            Err(Error::Windows(result.0 as u32))
        };
        if let Ok(mut receipt) = self.receipt.lock() {
            *receipt = Some(captured);
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        E_ABORT.ok()
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

pub(crate) fn recycle(path: &Path, cancel: &Arc<AtomicBool>) -> Result<ItemResult, Error> {
    if cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    let _sta = Sta::enter()?;
    let item = item_at(&ShellLocation::Path(path.into()))?;
    let operation: IFileOperation =
        unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER) }
            .map_err(browse_error)?;
    let receipt = Arc::new(Mutex::new(None));
    let sink: IFileOperationProgressSink = RecycleSink {
        cancel: cancel.clone(),
        receipt: receipt.clone(),
    }
    .into();
    unsafe {
        operation
            .SetOperationFlags(FILEOPERATION_FLAGS(
                FOFX_RECYCLEONDELETE.0 | FOF_NOERRORUI.0 | FOF_SILENT.0 | FOFX_EARLYFAILURE.0,
            ))
            .map_err(browse_error)?;
        operation.DeleteItem(&item, &sink).map_err(browse_error)?;
        operation
            .PerformOperations()
            .map_err(|_| Error::RecycleUnavailable)?;
    }
    let result = receipt.lock().map_err(|_| Error::OutcomeUnknown)?.take();
    match result {
        Some(Ok(recycled)) => Ok(ItemResult::Done {
            output: None,
            undo: None,
            recycled: Some(recycled),
            retained_source: None,
            recovery_id: None,
        }),
        Some(Err(error)) => Err(error),
        None if unsafe { operation.GetAnyOperationsAborted() }
            .is_ok_and(|value| value.as_bool()) =>
        {
            Err(Error::RecycleUnavailable)
        }
        None => Err(Error::OutcomeUnknown),
    }
}

fn io_error(error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::AlreadyExists {
        Error::Conflict
    } else {
        Error::Io(error)
    }
}
fn native_error(error: windows::core::Error) -> Error {
    use windows::Win32::Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_REQUEST_ABORTED,
    };
    if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
        .iter()
        .any(|item| item.to_hresult() == error.code())
    {
        Error::Conflict
    } else if error.code() == ERROR_REQUEST_ABORTED.to_hresult() {
        Error::Cancelled
    } else {
        browse_error(error)
    }
}
