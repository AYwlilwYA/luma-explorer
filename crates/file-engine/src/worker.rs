use crate::index::{Checkpoint, Index};
use crate::ntfs::{BUFFER_SIZE, Location, Volume};
use crate::{Error, Query, Request, SearchPage};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const DIRECTORY_SCAN_INTERVAL: Duration = Duration::from_secs(300);
const SEARCH_QUEUE_SIZE: usize = 32;
const CHECKPOINT_INTERVAL: i64 = 8 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexState {
    Building,
    CatchingUp,
    Ready,
    ReadOnly,
    Rebuilding,
    Unsupported,
    AccessDenied,
    Offline,
    JournalUnavailable,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexStatus {
    pub drive: char,
    pub state: IndexState,
    pub index_version: Option<u64>,
    pub as_of_unix_ms: Option<u64>,
    pub native_error: Option<u32>,
    pub scanned_records: Option<u64>,
}

#[derive(Debug)]
pub struct SearchOutput {
    pub request_id: u64,
    pub page: Option<SearchPage>,
    pub coverage: IndexStatus,
}

pub type SearchTask = Request<SearchOutput>;

pub fn search_volumes(
    engines: &[&Engine],
    template: &Query,
    cursors: &std::collections::BTreeMap<char, crate::SearchCursor>,
) -> Result<std::collections::BTreeMap<char, Result<SearchTask, Error>>, Error> {
    let mut searches = std::collections::BTreeMap::new();
    for engine in engines {
        let drive = engine.index_status().drive;
        if searches.contains_key(&drive) {
            return Err(Error::InvalidInput);
        }
        let mut query = template.clone();
        query.cursor = cursors.get(&drive).cloned();
        searches.insert(drive, engine.search(query));
    }
    Ok(searches)
}

type Status = Arc<RwLock<IndexStatus>>;

struct Job {
    query: Query,
    cancel: Arc<AtomicBool>,
    reply: SyncSender<Result<SearchOutput, Error>>,
}

pub struct Engine {
    session: u64,
    status: Status,
    stop: Arc<AtomicBool>,
    refresh: SyncSender<()>,
    searches: SyncSender<Job>,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
}

impl Engine {
    /// 仅维护本地缓存，绝不访问被索引的卷。正在构建或有读者时稍后再试。
    pub fn checkpoint_idle(database: &Path) -> Result<u64, Error> {
        if !database.is_absolute() { return Err(Error::InvalidInput); }
        let mut wal = database.as_os_str().to_os_string();
        wal.push("-wal");
        let len = match std::fs::symlink_metadata(&wal) {
            Ok(meta) if meta.is_file() => meta.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            _ => return Err(Error::InvalidInput),
        };
        if len <= crate::index::WAL_RETAIN_BYTES as u64 { return Ok(0); }
        if !std::fs::symlink_metadata(database)?.is_file() { return Err(Error::InvalidInput); }
        let _guard = writer_lock(database)?;
        Index::checkpoint_idle(database)?;
        tracing::debug!(previous_bytes = len, "idle index WAL checkpoint complete");
        Ok(len)
    }

    pub fn start(drive: char, database: impl Into<PathBuf>) -> Result<Self, Error> {
        let database = database.into();
        if !drive.is_ascii_alphabetic() || !database.is_absolute() {
            return Err(Error::InvalidInput);
        }
        let drive = drive.to_ascii_uppercase();
        let status = Arc::new(RwLock::new(IndexStatus {
            drive,
            state: IndexState::Building,
            index_version: None,
            as_of_unix_ms: None,
            native_error: None,
            scanned_records: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (searches, jobs) = mpsc::sync_channel(SEARCH_QUEUE_SIZE);
        let (refresh, wake) = mpsc::sync_channel(1);
        let reader = thread::Builder::new()
            .name("file-engine-search".into())
            .spawn({
                let database = database.clone();
                let status = status.clone();
                let stop = stop.clone();
                move || search_loop(drive, &database, status, &stop, jobs)
            })?;
        let writer = thread::Builder::new()
            .name("file-engine-index".into())
            .spawn({
                let status = status.clone();
                let stop = stop.clone();
                move || index_loop(drive, &database, status, &stop, wake)
            })?;
        Ok(Self {
            session: crate::request::next_session(),
            status,
            stop,
            refresh,
            searches,
            writer: Some(writer),
            reader: Some(reader),
        })
    }

    pub fn index_status(&self) -> IndexStatus {
        read_status(&self.status)
    }

    pub fn refresh_index(&self) -> Result<(), Error> {
        match self.refresh.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => Ok(()),
            Err(TrySendError::Disconnected(())) => Err(Error::Closed),
        }
    }

    pub fn search(&self, mut query: Query) -> Result<SearchTask, Error> {
        query.session = self.session;
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, reply) = mpsc::sync_channel(1);
        let job = Job {
            query,
            cancel: cancel.clone(),
            reply: send,
        };
        self.searches.try_send(job).map_err(|error| match error {
            TrySendError::Full(_) => Error::Busy,
            TrySendError::Disconnected(_) => Error::Closed,
        })?;
        Ok(SearchTask { cancel, reply })
    }

    pub fn shutdown(mut self) {
        self.request_shutdown();
        for thread in [self.writer.take(), self.reader.take()]
            .into_iter()
            .flatten()
        {
            if thread.join().is_err() {
                tracing::error!("file engine worker stopped unexpectedly");
            }
        }
    }

    fn request_shutdown(&self) {
        self.stop.store(true, Relaxed);
        let _ = self.refresh.try_send(());
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}

fn read_status(status: &Status) -> IndexStatus {
    status
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

fn disk_full(error: &Error) -> bool {
    match error {
        Error::Windows(112 | 39) => true,
        Error::Io(e) => matches!(e.raw_os_error(), Some(112 | 39)),
        Error::Windows(1816) => true,
        Error::Database(e) => e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull),
        _ => false,
    }
}

fn update_status(
    status: &Status,
    state: IndexState,
    version: Option<&Checkpoint>,
    error: Option<&Error>,
) {
    let mut current = status.write().unwrap_or_else(|error| error.into_inner());
    let native_error = match error {
        Some(Error::Windows(1816)) => Some(1816),
        Some(e) if disk_full(e) => Some(112),
        Some(Error::Windows(code)) => Some(*code),
        Some(Error::Io(error)) => error.raw_os_error().map(|code| code as u32),
        _ => None,
    };
    let next = IndexStatus {
        drive: current.drive,
        state,
        index_version: version.map(|record| record.version),
        as_of_unix_ms: version.map(|record| record.as_of_unix_ms),
        native_error,
        scanned_records: None,
    };
    if *current != next {
        tracing::debug!(
            ?state,
            ?native_error,
            index_version = next.index_version,
            "index status updated"
        );
        *current = next;
    }
}

pub(crate) fn writer_lock(database: &Path) -> Result<File, Error> {
    let mut guard = database.as_os_str().to_os_string();
    guard.push(".writer.lock");
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(guard)?)
}

fn index_loop(drive: char, database: &Path, status: Status, stop: &AtomicBool, wake: Receiver<()>) {
    let (_guard, mut index) = loop {
        if stop.load(Relaxed) { return; }
        let setup = writer_lock(database)
            .and_then(|guard| Index::open_writer(database).map(|index| (guard, index)));
        match setup {
            Ok(ready) => break ready,
            Err(error) => {
                update_status(&status, IndexState::Error, None, Some(&error));
                if !disk_full(&error)
                    || matches!(wake.recv_timeout(Duration::from_secs(60)), Err(RecvTimeoutError::Disconnected))
                {
                    return;
                }
            }
        }
    };
    let mut buffer = vec![0; BUFFER_SIZE];
    let mut read_ahead = None;
    let mut next_trim = Instant::now();
    while !stop.load(Relaxed) {
        if Instant::now() >= next_trim {
            index.trim_wal();
            next_trim = Instant::now() + Duration::from_secs(60);
        }
        let mut delay = POLL_INTERVAL;
        let mut mode = IndexState::Ready;
        let result = refresh(
            drive,
            &mut index,
            &status,
            stop,
            &mut buffer,
            &mut read_ahead,
        ).or_else(|error| match error {
            Error::AccessDenied | Error::JournalUnavailable => {
                read_ahead = None;
                mode = IndexState::ReadOnly;
                delay = DIRECTORY_SCAN_INTERVAL;
                directory_snapshot(drive, &mut index, &status, stop)
            }
            _ => Err(error),
        });
        match result {
            Ok(committed) => {
                if mode == IndexState::Ready && index.pending_links().is_ok_and(|ids| !ids.is_empty()) {
                    mode = IndexState::CatchingUp;
                }
                update_status(&status, mode, Some(&committed), None);
            }
            Err(Error::Closed) => break,
            Err(error) => {
                if matches!(&error, Error::Windows(1816)) {
                    // 全卷建库成本高，预算耗尽时等待回收或显式刷新。
                    delay = Duration::from_secs(900);
                } else if disk_full(&error) {
                    delay = Duration::from_secs(60);
                }
                let state = match error {
                    Error::AccessDenied => IndexState::AccessDenied,
                    Error::Offline => IndexState::Offline,
                    Error::Unsupported => IndexState::Unsupported,
                    Error::JournalUnavailable => IndexState::JournalUnavailable,
                    Error::JournalGap => IndexState::Rebuilding,
                    _ => IndexState::Error,
                };
                update_status(&status, state, None, Some(&error));
                if !matches!(
                    state,
                    IndexState::AccessDenied
                        | IndexState::Offline
                        | IndexState::Unsupported
                        | IndexState::JournalUnavailable
                        | IndexState::Rebuilding
                ) {
                    tracing::warn!(kind = error_kind(&error), "index refresh failed");
                }
            }
        }
        if matches!(
            wake.recv_timeout(delay),
            Err(RecvTimeoutError::Disconnected)
        ) {
            break;
        }
    }
}

fn directory_snapshot(
    drive: char, index: &mut Index, status: &Status, stop: &AtomicBool,
) -> Result<Checkpoint, Error> {
    let location = Location::resolve(drive)?;
    let volume_id = location.identity();
    let prior = index.checkpoint()?.filter(|known| known.volume == volume_id);
    let mode = if prior.is_some() { IndexState::CatchingUp } else { IndexState::Building };
    update_status(status, mode, prior.as_ref(), None);
    let start = Instant::now();
    let mut scanned = 0u64;
    let mut denied = 0u64;
    let stamp = index.rebuild(&volume_id, 0, |writer| {
        let (_, skipped) = location.directory_records(Path::new(&location.guid), stop, |row| {
            scanned += 1;
            if scanned.is_multiple_of(65_536) {
                status.write().unwrap_or_else(|e| e.into_inner()).scanned_records = Some(scanned);
            }
            writer.baseline(row)
        })?;
        denied = skipped;
        if Location::resolve(drive)?.identity() != volume_id { return Err(Error::Offline); }
        Ok(-1)
    })?;
    tracing::info!(scanned, skipped_directories = denied, elapsed_ms = start.elapsed().as_millis() as u64,
        "read-only directory coverage published");
    Ok(stamp)
}

fn repair_pending(
    drive: char, index: &mut Index, stamp: Checkpoint, volume: &Volume, location: &Location, stop: &AtomicBool,
) -> Result<Checkpoint, Error> {
    let ids = index.pending_links()?;
    if ids.is_empty() { return Ok(stamp); }
    let mut resolved = Vec::with_capacity(ids.len());
    for id in ids {
        if stop.load(Relaxed) { return Err(Error::Closed); }
        let records = match volume.links_for(location, id, stop) {
            Ok(records) => Some(records),
            Err(Error::Closed) => return Err(Error::Closed),
            Err(_) => None,
        };
        resolved.push((id, records));
    }
    if Location::resolve(drive)?.identity() != stamp.volume { return Err(Error::Offline); }
    let deferred = resolved.iter().filter(|(_, links)| links.is_none()).count();
    tracing::debug!(batch = resolved.len(), deferred, "reconciled hard-link names");
    if deferred == resolved.len() && resolved.len() < 32 {
        return Ok(stamp);
    }
    index.reconcile_links(&stamp, &resolved)
}

struct ReadAhead {
    volume: String,
    journal: u64,
    committed: i64,
    next: i64,
}

fn refresh(
    drive: char,
    index: &mut Index,
    status: &Status,
    stop: &AtomicBool,
    buffer: &mut [u8],
    read_ahead: &mut Option<ReadAhead>,
) -> Result<Checkpoint, Error> {
    let location = Location::resolve(drive)?;
    let volume = Volume::open(&location)?;
    let volume_id = location.identity();
    let journal = volume.journal()?;
    let prior = index.checkpoint()?;
    let current_volume = prior.as_ref().filter(|known| known.volume == volume_id);
    let resumable = current_volume
        .filter(|old| old.journal == journal.id)
        .and_then(|old| {
            let cursor = read_ahead
                .as_ref()
                .filter(|read| {
                    read.volume == volume_id
                        && read.journal == journal.id
                        && read.committed == old.next_usn
                })
                .map_or(old.next_usn, |read| read.next);
            (cursor >= journal.first && cursor <= journal.next).then(|| (old.clone(), cursor))
        });
    if let Some((mut known, mut cursor)) = resumable {
        if cursor < journal.next {
            update_status(status, IndexState::CatchingUp, Some(&known), None);
        }
        while cursor < journal.next {
            if stop.load(Relaxed) {
                return Err(Error::Closed);
            }
            let mut records = Vec::new();
            let next = volume.read(journal.id, cursor, buffer, |record| {
                records.push(record.clone());
                Ok(())
            })?;
            check_advance(cursor, next)?;
            let persist_cursor =
                known.next_usn < journal.first || next - known.next_usn >= CHECKPOINT_INTERVAL;
            if Location::resolve(drive)?.identity() != volume_id { return Err(Error::Offline); }
            known = index.apply(&volume_id, journal.id, known.next_usn, next, &records, persist_cursor)?;
            cursor = next;
            *read_ahead = Some(ReadAhead {
                volume: volume_id.clone(),
                journal: journal.id,
                committed: known.next_usn,
                next: cursor,
            });
        }
        return repair_pending(drive, index, known, &volume, &location, stop);
    }

    *read_ahead = None;
    let state = if prior.is_some() {
        IndexState::Rebuilding
    } else {
        IndexState::Building
    };
    update_status(status, state, current_volume, None);
    let start = Instant::now();
    let mut seen = 0_u64;
    let committed = index.rebuild(&volume_id, journal.id, |writer| {
        volume.enumerate(buffer, stop, |record| {
            seen += 1;
            if seen.is_multiple_of(65_536) {
                let mut current = status.write().unwrap_or_else(|error| error.into_inner());
                current.scanned_records = Some(seen);
                tracing::debug!(enumerated_records = seen, "MFT scan progress");
            }
            writer.baseline(record)
        })?;
        let (directory_entries, skipped_directories) = location.directory_records(
            Path::new(&location.guid), stop, |row| writer.baseline(row),
        )?;
        tracing::debug!(directory_entries, skipped_directories, "supplemented MFT directory names");
        let reached = volume.journal()?;
        if reached.id != journal.id || journal.next < reached.first || journal.next > reached.next {
            return Err(Error::JournalGap);
        }
        update_status(status, IndexState::CatchingUp, current_volume, None);
        let mut cursor = journal.next;
        while cursor < reached.next {
            if stop.load(Relaxed) {
                return Err(Error::Closed);
            }
            let next = volume.read(journal.id, cursor, buffer, |record| writer.change(record))?;
            check_advance(cursor, next)?;
            cursor = next;
        }
        if Location::resolve(drive)?.identity() != volume_id {
            return Err(Error::Offline);
        }
        Ok(cursor)
    })?;
    tracing::info!(
        enumerated_records = seen,
        elapsed_ms = start.elapsed().as_millis() as u64,
        index_version = committed.version,
        "initial MFT index published"
    );
    repair_pending(drive, index, committed, &volume, &location, stop)
}

fn check_advance(previous: i64, next: i64) -> Result<(), Error> {
    if next <= previous {
        return Err(Error::JournalGap);
    }
    Ok(())
}

fn search_loop(drive: char, path: &Path, status: Status, stop: &AtomicBool, jobs: Receiver<Job>) {
    let mut reader = None;
    while !stop.load(Relaxed) {
        let job = match jobs.recv_timeout(Duration::from_millis(100)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let start = Instant::now();
        let result = read_search(drive, path, &status, &mut reader, &job);
        tracing::debug!(
            request_id = job.query.request_id,
            elapsed_ms = start.elapsed().as_millis() as u64,
            status = result.as_ref().err().map(error_kind),
            "search request finished"
        );
        let _ = job.reply.send(result);
    }
}

fn read_search(
    drive: char,
    path: &Path,
    status: &Status,
    reader: &mut Option<Index>,
    job: &Job,
) -> Result<SearchOutput, Error> {
    if job.cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    let coverage = read_status(status);
    if coverage.index_version.is_none() {
        return Ok(SearchOutput {
            request_id: job.query.request_id,
            page: None,
            coverage,
        });
    }
    if reader.is_none() {
        *reader = Some(Index::open_reader(path)?);
    }
    let db = reader.as_ref().ok_or(Error::IndexUnavailable)?;
    query_index(drive, db, &job.query, job.cancel.clone(), coverage)
}

impl crate::Browser {
    pub fn search_committed_index(
        &self,
        drive: char,
        database: PathBuf,
        mut query: Query,
    ) -> Result<SearchTask, Error> {
        if !drive.is_ascii_alphabetic() || !crate::browse::valid_location(&database) {
            return Err(Error::InvalidInput);
        }
        let drive = drive.to_ascii_uppercase();
        query.session = self.session;
        self.submit_search(move |cancel| {
            let source = Index::open_reader(&database)?;
            let coverage = IndexStatus {
                drive,
                state: IndexState::ReadOnly,
                index_version: None,
                as_of_unix_ms: None,
                native_error: None,
                scanned_records: None,
            };
            query_index(drive, &source, &query, cancel.clone(), coverage)
        })
    }
}

fn query_index(
    drive: char,
    db: &Index,
    query: &Query,
    cancel: Arc<AtomicBool>,
    mut coverage: IndexStatus,
) -> Result<SearchOutput, Error> {
    let identity = Location::resolve(drive)?;
    let mut visible = identity.visibility();
    let mut scoped;
    let query = if let Some(root) = &query.filter.within {
        scoped = query.clone();
        scoped.scope_id = visible.search_scope(root)?;
        &scoped
    } else { query };
    let page = db.cancellable_search(query, cancel, |path, handles| {
        if !visible.allows(path, handles) {
            return false;
        }
        let filter = &query.filter;
        if filter.min_size.is_none()
            && filter.max_size.is_none()
            && filter.modified_after.is_none()
            && filter.modified_before.is_none()
        {
            return true;
        }
        let Ok(info) = std::fs::symlink_metadata(Path::new(&identity.guid).join(path)) else {
            return false;
        };
        if (filter.min_size.is_some() || filter.max_size.is_some()) && !info.is_file() {
            return false;
        }
        filter.min_size.is_none_or(|min| info.len() >= min)
            && filter.max_size.is_none_or(|max| info.len() <= max)
            && filter
                .modified_after
                .is_none_or(|after| info.modified().is_ok_and(|time| time >= after))
            && filter
                .modified_before
                .is_none_or(|before| info.modified().is_ok_and(|time| time <= before))
    })?;
    if page.volume != identity.identity() || Location::resolve(drive)?.identity() != page.volume {
        return Err(Error::Offline);
    }
    if let Some(root) = &query.filter.within
        && visible.search_scope(root)? != query.scope_id
    {
        return Err(Error::SnapshotExpired);
    }
    coverage.index_version = Some(page.snapshot_id);
    coverage.as_of_unix_ms = Some(page.as_of_unix_ms);
    Ok(SearchOutput {
        request_id: query.request_id,
        page: Some(page),
        coverage,
    })
}

fn error_kind(error: &Error) -> &'static str {
    match error {
        Error::Database(_) => "database",
        Error::Io(_) => "io",
        Error::Windows(112) => "disk_space",
        Error::Windows(_) => "windows",
        Error::InvalidRecord => "ntfs_record",
        Error::UnexpectedDatabase => "schema",
        Error::Cancelled => "cancelled",
        Error::SnapshotExpired => "snapshot_expired",
        _ => "request",
    }
}
