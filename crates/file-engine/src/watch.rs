use crate::Error;
use crate::browse::{LocationRef, browse_error, child_name, reopen, utf16_units};
use crate::ntfs::OwnedHandle;
use crate::record::read_le;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

const MAX_WATCHES: usize = 32;
const MAX_EVENTS: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DirectoryChange {
    Ready,
    Upserted(OsString),
    Removed(OsString),
    Renamed { from: OsString, to: OsString },
    ResetRequired,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WatchEvent {
    pub sequence: u64,
    pub change: DirectoryChange,
}

pub(crate) struct SharedWatch {
    pub queue: VecDeque<WatchEvent>,
    terminal: Option<Error>,
    closed: bool,
    limit: usize,
    sequence: u64,
}

impl SharedWatch {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            terminal: None,
            closed: false,
            limit,
            sequence: 0,
        }
    }

    pub(crate) fn push(&mut self, mut change: DirectoryChange) {
        self.sequence += 1;
        if self.queue.len() == self.limit {
            self.queue.clear();
            change = DirectoryChange::ResetRequired;
        }
        self.queue.push_back(WatchEvent {
            sequence: self.sequence,
            change,
        });
    }

    fn pop(&mut self) -> Result<Option<WatchEvent>, Error> {
        if let Some(event) = self.queue.pop_front() {
            return Ok(Some(event));
        }
        if let Some(error) = self.terminal.take() {
            return Err(error);
        }
        if self.closed {
            return Err(Error::Closed);
        }
        Ok(None)
    }
}

type Queue = Arc<(Mutex<SharedWatch>, Condvar)>;

pub struct WatchSubscription {
    queue: Queue,
    stop: Arc<AtomicBool>,
}

impl WatchSubscription {
    pub fn has_changes(&self) -> bool {
        let state = self.queue.0.lock().unwrap_or_else(|error| error.into_inner());
        !state.queue.is_empty() || state.closed
    }

    pub fn try_next(&self) -> Result<Option<WatchEvent>, Error> {
        self.queue
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop()
    }

    pub fn wait(&self, timeout: Duration) -> Result<Option<WatchEvent>, Error> {
        let (queue, available) = &*self.queue;
        let initial = queue.lock().unwrap_or_else(|error| error.into_inner());
        let (mut ready, _) = available
            .wait_timeout_while(initial, timeout, |state| {
                state.queue.is_empty() && !state.closed
            })
            .unwrap_or_else(|error| error.into_inner());
        ready.pop()
    }

    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }
}

impl Drop for WatchSubscription {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct WatchSlot(Arc<AtomicUsize>);

impl Drop for WatchSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

pub(crate) fn start(
    location: LocationRef,
    since_snapshot: Option<u64>,
    slots: Arc<AtomicUsize>,
) -> Result<WatchSubscription, Error> {
    start_mode(location, since_snapshot, slots, false)
}

/// 树订阅仅返回根内相对路径，普通目录订阅仍限直接子项。
pub fn watch_tree(root: std::path::PathBuf) -> Result<WatchSubscription, Error> {
    static SLOTS: std::sync::OnceLock<Arc<AtomicUsize>> = std::sync::OnceLock::new();
    if !crate::browse::valid_location(&root) {
        return Err(Error::InvalidInput);
    }
    let (_, location) = crate::browse::open_directory(root, Default::default())?;
    start_mode(
        location,
        None,
        SLOTS.get_or_init(Default::default).clone(),
        true,
    )
}

fn start_mode(
    location: LocationRef,
    since_snapshot: Option<u64>,
    slots: Arc<AtomicUsize>,
    tree: bool,
) -> Result<WatchSubscription, Error> {
    slots
        .fetch_update(Relaxed, Relaxed, |used| {
            (used < MAX_WATCHES).then_some(used + 1)
        })
        .map_err(|_| Error::Busy)?;
    let slot = WatchSlot(slots);
    let queue = Arc::new((Mutex::new(SharedWatch::new(MAX_EVENTS)), Condvar::new()));
    let stop = Arc::new(AtomicBool::new(false));
    thread::Builder::new()
        .name("file-engine-watch".into())
        .spawn({
            let queue = queue.clone();
            let stop = stop.clone();
            move || {
                let _slot = slot;
                let result =
                    watch_directory(&location, since_snapshot.is_some(), tree, &stop, &queue);
                let mut state = queue.0.lock().unwrap_or_else(|error| error.into_inner());
                state.terminal = result.err();
                state.closed = true;
                queue.1.notify_all();
            }
        })?;
    Ok(WatchSubscription { queue, stop })
}

fn emit(queue: &Queue, change: DirectoryChange) {
    if change == DirectoryChange::ResetRequired {
        tracing::debug!("directory watcher requires a new snapshot");
    }
    queue
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(change);
    queue.1.notify_all();
}

#[repr(align(8))]
struct WatchBuffer([u8; 65_536]);

fn watch_directory(
    location: &LocationRef,
    since: bool,
    tree: bool,
    stop: &AtomicBool,
    queue: &Queue,
) -> Result<(), Error> {
    let directory = reopen(location, FILE_FLAG_OVERLAPPED)?;
    let event = OwnedHandle(
        unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(browse_error)?,
    );
    let mut buffer = WatchBuffer([0; 65_536]);
    let mut initial = true;
    let mut changes = Changes::default();
    while !stop.load(Relaxed) {
        unsafe { ResetEvent(event.0) }.map_err(browse_error)?;
        let mut overlapped = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        let mut filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        if tree {
            filter |= windows::Win32::Storage::FileSystem::FILE_NOTIFY_CHANGE_SECURITY;
        }
        let begin = unsafe {
            ReadDirectoryChangesW(
                directory.0,
                buffer.0.as_mut_ptr().cast(),
                buffer.0.len() as u32,
                tree,
                filter,
                None,
                Some(&mut overlapped),
                None,
            )
        };
        match begin {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
            Err(error) if error.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => {
                changes.reset();
                emit(queue, DirectoryChange::ResetRequired);
                continue;
            }
            Err(error) => return Err(browse_error(error)),
        }
        let mut pending = PendingRead {
            directory: &directory,
            overlapped: &overlapped,
            pending: true,
        };
        if initial {
            emit(queue, DirectoryChange::Ready);
            if since {
                emit(queue, DirectoryChange::ResetRequired);
            }
            initial = false;
        }
        let received = loop {
            if stop.load(Relaxed) {
                return Ok(());
            }
            match unsafe { WaitForSingleObject(event.0, 200) } {
                WAIT_OBJECT_0 => break pending.finish(),
                WAIT_TIMEOUT => {
                    if changes.pending.take().is_some() {
                        emit(queue, DirectoryChange::ResetRequired);
                    }
                }
                _ => return Err(browse_error(windows::core::Error::from_thread())),
            }
        };
        let records = match received {
            Ok(size) if size > 0 && size <= buffer.0.len() => {
                decode_records(&buffer.0[..size], tree)
            }
            Ok(_) => Err(Error::InvalidRecord),
            Err(error) if error.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => {
                Err(Error::InvalidRecord)
            }
            Err(error) => return Err(browse_error(error)),
        };
        match records {
            Ok(records) => changes.add(records, |change| emit(queue, change)),
            Err(_) => {
                changes.reset();
                emit(queue, DirectoryChange::ResetRequired);
            }
        }
    }
    Ok(())
}

struct PendingRead<'a> {
    directory: &'a OwnedHandle,
    overlapped: &'a OVERLAPPED,
    pending: bool,
}

impl PendingRead<'_> {
    fn finish(&mut self) -> windows::core::Result<usize> {
        let mut transferred = 0;
        let result = unsafe {
            GetOverlappedResult(self.directory.0, self.overlapped, &mut transferred, true)
        };
        self.pending = false;
        result.map(|()| transferred as usize)
    }
}

impl Drop for PendingRead<'_> {
    fn drop(&mut self) {
        if self.pending {
            let _ = unsafe { CancelIoEx(self.directory.0, Some(self.overlapped)) };
            let _ = self.finish();
        }
    }
}

pub(crate) enum RawChange {
    Upserted(OsString),
    Removed(OsString),
    RenameFrom(OsString),
    RenameTo(OsString),
}

#[derive(Default)]
pub(crate) struct Changes {
    pending: Option<OsString>,
}

impl Changes {
    fn reset(&mut self) {
        self.pending = None;
    }

    pub(crate) fn add(&mut self, records: Vec<RawChange>, mut write: impl FnMut(DirectoryChange)) {
        for record in records {
            let pending = self.pending.take();
            match record {
                RawChange::RenameTo(to) => match pending {
                    Some(from) => write(DirectoryChange::Renamed { from, to }),
                    None => write(DirectoryChange::ResetRequired),
                },
                other => {
                    if pending.is_some() {
                        write(DirectoryChange::ResetRequired);
                    }
                    match other {
                        RawChange::RenameFrom(from) => self.pending = Some(from),
                        RawChange::Upserted(name) => write(DirectoryChange::Upserted(name)),
                        RawChange::Removed(name) => write(DirectoryChange::Removed(name)),
                        RawChange::RenameTo(_) => unreachable!(),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn decode_changes(buffer: &[u8]) -> Result<Vec<RawChange>, Error> {
    decode_records(buffer, false)
}

pub(crate) fn decode_records(mut buffer: &[u8], tree: bool) -> Result<Vec<RawChange>, Error> {
    const HEADER: usize = 12;
    let mut changes = Vec::new();
    loop {
        let next = u32::from_le_bytes(read_le(buffer, 0)?) as usize;
        let action = u32::from_le_bytes(read_le(buffer, 4)?);
        let length = u32::from_le_bytes(read_le(buffer, 8)?) as usize;
        let end = HEADER.checked_add(length).ok_or(Error::InvalidRecord)?;
        if length == 0
            || !length.is_multiple_of(2)
            || end > buffer.len()
            || (next != 0 && (next < end || !next.is_multiple_of(4) || next >= buffer.len()))
        {
            return Err(Error::InvalidRecord);
        }
        let units = utf16_units(&buffer[HEADER..end]);
        if !(if tree {
            units.split(|u| *u == 92).all(child_name)
        } else {
            child_name(&units)
        }) {
            return Err(Error::InvalidRecord);
        }
        let name = OsString::from_wide(&units);
        changes.push(match action {
            1 | 3 => RawChange::Upserted(name),
            2 => RawChange::Removed(name),
            4 => RawChange::RenameFrom(name),
            5 => RawChange::RenameTo(name),
            _ => return Err(Error::InvalidRecord),
        });
        if next == 0 {
            return Ok(changes);
        }
        buffer = &buffer[next..];
    }
}
