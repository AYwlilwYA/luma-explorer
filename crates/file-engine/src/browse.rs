use crate::ntfs::{OwnedHandle, volume_identity};
use crate::record::{DIRECTORY, read_le};
use crate::watch::{self, WatchSubscription};
use crate::{Error, ItemRef, Request};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::mem::offset_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BAD_NET_NAME, ERROR_BAD_NETPATH, ERROR_DIRECTORY,
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_DRIVE, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER,
    ERROR_NO_MORE_FILES, ERROR_NOT_READY, ERROR_NOT_SUPPORTED, ERROR_PATH_NOT_FOUND,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAGS_AND_ATTRIBUTES, FILE_ID_BOTH_DIR_INFO,
    FILE_LIST_DIRECTORY, FILE_NAME_OPENED, FileIdBothDirectoryInfo, GETFINALPATHNAMEBYHANDLE_FLAGS,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLogicalDrives, VOLUME_NAME_GUID,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Profile, FOLDERID_Videos, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};

const MAX_PAGE: usize = 1_000;
const MAX_SNAPSHOTS: usize = 8;
const MAX_CACHED_ROWS: usize = 250_000;
const SNAPSHOT_TTL: Duration = Duration::from_secs(90);
const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
static NEXT_SNAPSHOT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KnownFolder {
    Profile,
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Locator {
    Path(PathBuf),
    KnownFolder(KnownFolder),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    Drive(char),
    KnownFolder(KnownFolder),
}

impl Place {
    pub fn locator(&self) -> Locator {
        match self {
            Self::Drive(letter) => Locator::Path(PathBuf::from(format!("{letter}:\\"))),
            Self::KnownFolder(folder) => Locator::KnownFolder(*folder),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LocationRef {
    path: PathBuf,
    volume: String,
    directory_id: u64,
}

impl LocationRef {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn parent(&self) -> Option<Locator> {
        self.path
            .parent()
            .filter(|path| valid_location(path))
            .map(|path| Locator::Path(path.into()))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DirectorySort {
    #[default]
    Name,
    Size,
    Modified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListOptions {
    pub sort: DirectorySort,
    pub descending: bool,
    pub folders_first: bool,
    pub include_hidden: bool,
    pub include_system: bool,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            sort: DirectorySort::Name,
            descending: false,
            folders_first: true,
            include_hidden: false,
            include_system: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DirectoryEntry {
    pub item: Option<ItemRef>,
    pub name: OsString,
    pub display_name: String,
    pub is_directory: bool,
    pub size: Option<u64>,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
    pub attributes: u32,
    pub reparse_tag: u32,
}

impl DirectoryEntry {
    pub fn child_location(&self, parent: &LocationRef) -> Option<Locator> {
        (self.is_directory && child_name(&self.name.encode_wide().collect::<Vec<_>>()))
            .then(|| Locator::Path(parent.path.join(&self.name)))
    }
}

#[derive(Clone, Debug)]
pub struct DirectoryCursor {
    snapshot: u64,
    next: usize,
}

#[derive(Clone, Debug)]
pub struct DirectoryPage {
    pub request_id: u64,
    pub snapshot_id: u64,
    pub entries: Vec<DirectoryEntry>,
    pub total_entries: usize,
    pub next_cursor: Option<DirectoryCursor>,
}

type Job = Box<dyn FnOnce() + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DriveTarget {
    Other,
    Share,
    Alias(u8),
}

fn drive_target(targets: &[u16]) -> DriveTarget {
    // 多字符串中的第一项是当前映射，后续可能仍含旧盘符目标。
    let current = targets.split(|c| *c == 0).next().unwrap_or_default();
    let prefix = String::from_utf16_lossy(&current[..current.len().min(64)]);
    let mut parts = prefix.split('\\');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(""), Some(ns), Some(dev)) if ns.eq_ignore_ascii_case("Device") => {
            if ["Mup", "LanmanRedirector", "WebDavRedirector", "Hgfs", "VBoxMiniRdr"]
                .iter().any(|name| dev.eq_ignore_ascii_case(name))
            {
                return DriveTarget::Share;
            }
        }
        (Some(""), Some("??"), Some(dev)) => {
            if dev.eq_ignore_ascii_case("UNC") { return DriveTarget::Share; }
            if let [letter, b':'] = dev.as_bytes() {
                if letter.is_ascii_alphabetic() {
                    return DriveTarget::Alias(letter.to_ascii_uppercase());
                }
            }
        }
        _ => {}
    }
    DriveTarget::Other
}

fn query_drive(letter: u8) -> DriveTarget {
    use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
    let name = [u16::from(letter), b':' as u16, 0];
    let query = |buf: &mut [u16]| unsafe {
        QueryDosDeviceW(windows::core::PCWSTR(name.as_ptr()), Some(buf)) as usize
    };
    let mut buf = [0u16; 1024];
    let n = query(&mut buf);
    if n > 0 { return drive_target(&buf[..n]); }
    if unsafe { windows::Win32::Foundation::GetLastError() }
        != windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER { return DriveTarget::Other; }
    let mut buf = vec![0u16; 32768];
    let n = query(&mut buf);
    drive_target(&buf[..n])
}

// SUBST 可以指向另一个别名。每个盘符至多查询一次，绝不打开远程目录。
fn share_drive(letter: u8, mut query: impl FnMut(u8) -> DriveTarget) -> Option<u8> {
    let mut next = letter.to_ascii_uppercase();
    let mut seen = 0u32;
    while next.is_ascii_uppercase() {
        let bit = 1u32 << (next - b'A');
        if seen & bit != 0 { return None; }
        seen |= bit;
        match query(next) {
            DriveTarget::Share => return Some(next),
            DriveTarget::Other => return None,
            DriveTarget::Alias(target) => next = target,
        }
    }
    None
}

#[cfg(test)]
mod share_queue_tests {
    use super::*;

    #[test]
    fn mapped_drive_uses_only_current_redirector() {
        let remote = |s: &str| drive_target(&s.encode_utf16().collect::<Vec<_>>()) == DriveTarget::Share;
        assert!(remote(r"\Device\Mup\;LanmanRedirector\;Z:0000\host\share"));
        assert!(remote(r"\Device\LanmanRedirector\;X:0000\host\share"));
        assert!(remote(r"\Device\webdavredirector\;A:0000\host\share"));
        assert!(remote(r"\??\UNC\host\share"));
        assert!(!remote("\\Device\\HarddiskVolume4\0\\Device\\Mup\\host\\share\0"));
        assert!(!remote(r"\Device\Muppet"));
        assert!(!remote(r"\??\C:\local"));
        assert!(!remote(""));
    }

    #[test]
    fn nested_drive_aliases_do_not_cache_replaced_targets_or_loop() {
        let parse = |s: &str| drive_target(&s.encode_utf16().collect::<Vec<_>>());
        assert_eq!(parse(r"\??\c:relative"), DriveTarget::Other);
        assert_eq!(parse(r"\??\1:\bad"), DriveTarget::Other);
        assert_eq!(parse(r"\??\C:\folder"), DriveTarget::Alias(b'C'));
        for (last, expected) in [
            (r"\Device\Mup\;S:0000\host\share", true),
            ("\\Device\\HarddiskVolume3\0\\Device\\Mup\\host\\share", false),
            (r"\??\x:\cycle", false),
            ("", false),
        ] {
            let mut visited = Vec::new();
            assert_eq!(share_drive(b'x', |letter| {
                visited.push(letter);
                parse(match letter {
                    b'X' => r"\??\y:\photos",
                    b'Y' => r"\??\S:\data",
                    b'S' => last,
                    _ => unreachable!(),
                })
            }), expected.then_some(b'S'));
            assert_eq!(visited, b"XYS");
        }
        let mut count = 0;
        assert!(share_drive(b'A', |letter| {
            count += 1;
            DriveTarget::Alias(if letter == b'Z' { b'A' } else { letter + 1 })
        }).is_none());
        assert_eq!(count, 26);
    }

    #[test]
    fn stalled_share_decoders_leave_preview_and_directory_queues_free() {
        let b = Browser::start().unwrap();
        let (started, ready) = mpsc::channel();
        let mut locks = Vec::new();
        for _ in 0..2 {
            let (tx, rx) = mpsc::channel::<()>();
            let signal = started.clone();
            let task = b.submit_preview(true, move |_| {
                signal.send(()).unwrap();
                let _ = rx.recv_timeout(Duration::from_secs(12));
                Ok(())
            }).unwrap();
            locks.push((tx, task));
        }
        for _ in 0..2 { ready.recv_timeout(Duration::from_secs(3)).unwrap(); }
        let local = b.submit_preview(false, |_| Ok(12)).unwrap();
        let dir = b.submit_inner(b.browse_queue(true).unwrap(), "directory", true, |_| Ok(34)).unwrap();
        assert_eq!(local.wait(Duration::from_secs(2)).unwrap(), Some(12));
        assert_eq!(dir.wait(Duration::from_secs(2)).unwrap(), Some(34));
        drop(locks);
        let retry = b.submit_preview(true, |_| Ok(56)).unwrap();
        assert_eq!(retry.wait(Duration::from_secs(2)).unwrap(), Some(56));
    }

    #[test]
    fn stalled_devices_leave_local_and_network_queues_free() {
        let b = Browser::start().unwrap();
        assert!(b.devices.get().is_none());
        let (started, ready) = mpsc::channel();
        let mut locks = Vec::new();
        for _ in 0..2 {
            let (tx, rx) = mpsc::channel::<()>();
            let signal = started.clone();
            let task = b.submit_device("slow", move |_| {
                signal.send(()).unwrap();
                let _ = rx.recv_timeout(Duration::from_secs(15));
                Ok(())
            }).unwrap();
            locks.push((tx, task));
        }
        for _ in 0..2 { ready.recv_timeout(Duration::from_secs(3)).unwrap(); }
        let mut queued = Vec::new();
        for _ in 0..8 {
            let task = b.clone().submit_device("queued", |_| Ok(())).unwrap();
            task.cancel();
            queued.push(task);
        }
        assert!(matches!(b.submit_device("full", |_| Ok(())), Err(Error::Busy)));
        let local = b.resolve_location(Locator::Path(std::env::temp_dir())).unwrap();
        let network = b.submit_inner(b.browse_queue(true).unwrap(), "ping", true, |_| Ok(())).unwrap();
        assert!(local.wait(Duration::from_secs(3)).unwrap().is_some());
        assert!(network.wait(Duration::from_secs(3)).unwrap().is_some());
        drop(locks);
        for task in queued {
            assert!(matches!(task.wait(Duration::from_secs(3)), Err(Error::Cancelled)));
        }
        let again = b.submit_device("retry", |_| Ok(())).unwrap();
        assert!(again.wait(Duration::from_secs(3)).unwrap().is_some());
    }

    #[test]
    fn two_stalled_shares_do_not_starve_local_browsing() {
        assert!(Browser::is_share_path(Path::new(r"\\host\share\folder")));
        assert!(Browser::is_share_path(Path::new(r"\\?\UNC\host\share\folder")));
        assert!(!Browser::is_share_path(Path::new(r"\\?\C:\folder")));
        let b = Browser::start().unwrap();
        let queue = b.browse_queue(true).unwrap();
        let (started, ready) = mpsc::channel();
        let mut release = Vec::new();
        for _ in 0..2 {
            let (tx, rx) = mpsc::channel::<()>();
            release.push(tx);
            let signal = started.clone();
            queue.try_send(Box::new(move || {
                signal.send(()).unwrap();
                let _ = rx.recv_timeout(Duration::from_secs(15));
            })).unwrap();
        }
        for _ in 0..2 { ready.recv_timeout(Duration::from_secs(3)).unwrap(); }
        let share = b.resolve_location(Locator::Path(r"\\host\share".into())).unwrap();
        assert!(share.try_result().unwrap().is_none());
        share.cancel();
        let local = b.resolve_location(Locator::Path(std::env::temp_dir())).unwrap()
            .wait(Duration::from_secs(3)).unwrap().unwrap();
        let page = b.list_entries(1, local, ListOptions::default(), None, 40).unwrap()
            .wait(Duration::from_secs(3)).unwrap();
        assert!(page.is_some());
        drop(release);
        assert!(matches!(share.wait(Duration::from_secs(2)), Err(Error::Cancelled)));
    }
}

#[derive(Clone)]
pub struct Browser {
    sizes: Option<folder_sizes::FolderSizes>,
    pub(crate) session: u64,
    jobs: SyncSender<Job>,
    shares: Arc<std::sync::OnceLock<SyncSender<Job>>>,
    devices: Arc<std::sync::OnceLock<SyncSender<Job>>>,
    searches: Arc<std::sync::OnceLock<Option<SyncSender<Job>>>>,
    mutations: SyncSender<Job>,
    previews: SyncSender<Job>,
    share_previews: Arc<std::sync::OnceLock<Option<SyncSender<Job>>>>,
    snapshots: Arc<Mutex<VecDeque<Snapshot>>>,
    watchers: Arc<AtomicUsize>,
}

struct Snapshot {
    id: u64,
    opened: Instant,
    location: LocationRef,
    options: ListOptions,
    rows: Vec<DirectoryEntry>,
}

impl Snapshot {
    fn page(&self, request_id: u64, from: usize, limit: usize) -> DirectoryPage {
        let end = (from + limit).min(self.rows.len());
        DirectoryPage {
            request_id,
            snapshot_id: self.id,
            entries: self.rows[from..end].to_vec(),
            total_entries: self.rows.len(),
            next_cursor: (end < self.rows.len()).then_some(DirectoryCursor {
                snapshot: self.id,
                next: end,
            }),
        }
    }
}

#[path = "folder_sizes.rs"]
pub mod folder_sizes;

impl Browser {
    pub fn with_folder_sizes(mut self, sizes: Option<folder_sizes::FolderSizes>) -> Self {
        self.sizes = sizes;
        self
    }

    fn read_pool(name: &str, capacity: usize) -> Result<SyncSender<Job>, Error> {
        let (jobs, receive) = mpsc::sync_channel::<Job>(capacity);
        let receive = Arc::new(Mutex::new(receive));
        for position in 1..=2 {
            let queue = receive.clone();
            thread::Builder::new()
                .name(format!("file-engine-{name}-{position}"))
                .spawn(move || {
                    loop {
                        let work = queue
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .recv();
                        match work {
                            Ok(job) => job(),
                            Err(_) => break,
                        }
                    }
                })?;
        }
        Ok(jobs)
    }

    pub fn start() -> Result<Self, Error> {
        let jobs = Self::read_pool("browse", 32)?;
        let (mutations, receive_mutations) = mpsc::sync_channel::<Job>(32);
        thread::Builder::new()
            .name("file-engine-mutations".into())
            .spawn(move || {
                for job in receive_mutations {
                    job();
                }
            })?;
        let (previews, receive_previews) = mpsc::sync_channel::<Job>(8);
        thread::Builder::new()
            .name("file-engine-preview".into())
            .spawn(move || {
                for job in receive_previews {
                    job();
                }
            })?;
        Ok(Self {
            session: crate::request::next_session(),
            jobs,
            shares: Arc::default(),
            devices: Arc::default(),
            searches: Arc::default(),
            mutations,
            previews,
            share_previews: Arc::default(),
            snapshots: Arc::default(),
            watchers: Arc::default(),
            sizes: None,
        })
    }

    pub fn get_places(&self) -> Result<Request<Vec<Place>>, Error> {
        self.submit("get_places", |_| {
            let mask = unsafe { GetLogicalDrives() };
            if mask == 0 {
                return Err(browse_error(windows::core::Error::from_thread()));
            }
            let known = [
                KnownFolder::Profile,
                KnownFolder::Desktop,
                KnownFolder::Downloads,
                KnownFolder::Documents,
                KnownFolder::Pictures,
                KnownFolder::Music,
                KnownFolder::Videos,
            ];
            let places = known.into_iter().map(Place::KnownFolder);
            let drives = (0_u8..26)
                .filter(|index| mask & (1 << index) != 0)
                .map(|index| Place::Drive(char::from(b'A' + index)));
            Ok(places.chain(drives).collect())
        })
    }

    /// 仅返回多层替代路径最终指向的共享盘符，普通盘符保留自身 Shell 信息。
    pub fn share_alias_root(path: &Path) -> Option<char> {
        let Component::Prefix(prefix) = path.components().next()? else { return None };
        let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else { return None };
        share_drive(letter, query_drive)
            .filter(|root| *root != letter.to_ascii_uppercase())
            .map(char::from)
    }

    pub fn is_share_path(path: &Path) -> bool {
        let Some(Component::Prefix(p)) = path.components().next() else { return false };
        match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                share_drive(letter, query_drive).is_some()
            }
            _ => false,
        }
    }

    // 系统可能在共享断线时长时间不返回。两条网络读取线程不占用本地浏览名额。
    fn browse_queue(&self, remote: bool) -> Result<&SyncSender<Job>, Error> {
        if !remote { return Ok(&self.jobs); }
        if self.shares.get().is_none() {
            let _ = self.shares.set(Self::read_pool("share", 8)?);
        }
        self.shares.get().ok_or(Error::Busy)
    }

    /// 共享上的短名展开也会访问网络，和目录打开一起排队。
    pub fn resolve_share(
        &self,
        path: PathBuf,
        selected: Option<PathBuf>,
    ) -> Result<Request<(LocationRef, Option<PathBuf>)>, Error> {
        fn expand(path: PathBuf) -> PathBuf {
            use windows::Win32::Storage::FileSystem::GetLongPathNameW;
            if !path.as_os_str().encode_wide().any(|c| c == b'~' as u16) {
                return path;
            }
            let src = windows::core::HSTRING::from(path.as_os_str());
            let mut buf = vec![0; 32768];
            let len = unsafe { GetLongPathNameW(&src, Some(&mut buf)) } as usize;
            if len == 0 || len >= buf.len() { return path; }
            PathBuf::from(OsString::from_wide(&buf[..len]))
        }
        if !Self::is_share_path(&path) || !valid_location(&path) {
            return Err(Error::InvalidInput);
        }
        self.submit_inner(self.browse_queue(true)?, "resolve_share", true, move |cancel| {
            let absolute = std::path::absolute(expand(path.clone()))?;
            if cancel.load(Relaxed) { return Err(Error::Cancelled); }
            let (_, loc) = open_directory(absolute, FILE_FLAGS_AND_ATTRIBUTES(0))?;
            if cancel.load(Relaxed) { return Err(Error::Cancelled); }
            let file = selected.map(|file| {
                if file.parent() == Some(&path) && let Some(name) = file.file_name() {
                    expand(loc.path().join(name))
                } else {
                    file
                }
            });
            Ok((loc, file))
        })
    }

    pub fn resolve_location(&self, locator: Locator) -> Result<Request<LocationRef>, Error> {
        let remote = matches!(&locator, Locator::Path(p) if Self::is_share_path(p));
        self.submit_inner(self.browse_queue(remote)?, "resolve_location", true, move |_| {
            let path = match locator {
                Locator::Path(path) => path,
                Locator::KnownFolder(folder) => known_path(folder)?,
            };
            if !valid_location(&path) {
                return Err(Error::InvalidInput);
            }
            let path = std::path::absolute(path)?;
            let (_, location) = open_directory(path, FILE_FLAGS_AND_ATTRIBUTES(0))?;
            Ok(location)
        })
    }

    pub fn list_entries(
        &self,
        request_id: u64,
        location: LocationRef,
        options: ListOptions,
        cursor: Option<DirectoryCursor>,
        limit: usize,
    ) -> Result<Request<DirectoryPage>, Error> {
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(Error::InvalidInput);
        }
        let snapshots = self.snapshots.clone();
        let sizes = self.sizes.clone();
        let queue = self.browse_queue(Self::is_share_path(location.path()))?;
        self.submit_inner(queue, "list_entries", true, move |cancel| {
            if let Some(cursor) = cursor {
                reopen(&location, FILE_FLAGS_AND_ATTRIBUTES(0))?;
                let mut saved = snapshots.lock().unwrap_or_else(|error| error.into_inner());
                saved.retain(|item| item.opened.elapsed() < SNAPSHOT_TTL);
                let snapshot = saved
                    .iter()
                    .find(|item| {
                        item.id == cursor.snapshot
                            && item.location == location
                            && item.options == options
                    })
                    .ok_or(Error::SnapshotExpired)?;
                return Ok(snapshot.page(request_id, cursor.next, limit));
            }
            let handle = reopen(&location, FILE_FLAGS_AND_ATTRIBUTES(0))?;
            let rows = enumerate(&handle, &location, options, cancel, sizes.as_ref())?;
            let snapshot = Snapshot {
                id: NEXT_SNAPSHOT.fetch_add(1, Relaxed),
                opened: Instant::now(),
                location,
                options,
                rows,
            };
            let page = snapshot.page(request_id, 0, limit);
            if page.next_cursor.is_some() {
                let mut saved = snapshots.lock().unwrap_or_else(|error| error.into_inner());
                saved.retain(|item| item.opened.elapsed() < SNAPSHOT_TTL);
                let mut retained: usize = saved.iter().map(|item| item.rows.len()).sum();
                while !saved.is_empty()
                    && (saved.len() >= MAX_SNAPSHOTS
                        || retained.saturating_add(snapshot.rows.len()) > MAX_CACHED_ROWS)
                {
                    if let Some(old) = saved.pop_front() {
                        retained -= old.rows.len();
                    }
                }
                saved.push_back(snapshot);
            }
            Ok(page)
        })
    }

    pub fn resolve_file_target(
        &self,
        path: PathBuf,
    ) -> Result<Request<crate::operations::Target>, Error> {
        if !valid_location(&path) {
            return Err(Error::InvalidInput);
        }
        self.submit_inner(self.browse_queue(Self::is_share_path(&path))?, "resolve_file_target", true, move |_| {
            let name = path.file_name().ok_or(Error::InvalidInput)?.to_owned();
            let parent = path.parent().ok_or(Error::InvalidInput)?.to_owned();
            let (_, location) = open_directory(parent, FILE_FLAGS_AND_ATTRIBUTES(0))?;
            crate::operations::Target::from_name(location, name)
        })
    }

    pub fn watch_location(
        &self,
        location: LocationRef,
        since_snapshot: Option<u64>,
    ) -> Result<WatchSubscription, Error> {
        watch::start(location, since_snapshot, self.watchers.clone())
    }

    pub(crate) fn submit<T: Send + 'static>(
        &self,
        operation: &'static str,
        run: impl FnOnce(&AtomicBool) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        self.submit_inner(&self.jobs, operation, true, move |cancel| run(cancel))
    }

    // WPD 驱动调用期间可能不响应取消，避免占满本地和共享目录的读线程。
    pub(crate) fn submit_device<T: Send + 'static>(
        &self,
        operation: &'static str,
        run: impl FnOnce(&AtomicBool) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        if self.devices.get().is_none() {
            let _ = self.devices.set(Self::read_pool("device", 8)?);
        }
        let queue = self.devices.get().ok_or(Error::Busy)?;
        self.submit_inner(queue, operation, true, move |cancel| run(cancel))
    }

    pub(crate) fn submit_operation<T: Send + 'static>(
        &self,
        operation: &'static str,
        run: impl FnOnce(&Arc<AtomicBool>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        self.submit_inner(&self.mutations, operation, false, run)
    }

    pub(crate) fn submit_read<T: Send + 'static>(
        &self,
        operation: &'static str,
        run: impl FnOnce(&Arc<AtomicBool>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        self.submit_inner(&self.jobs, operation, true, run)
    }

    // 首次查索引才创建，所有窗格共用，慢卷不占浏览目录的线程。
    pub(crate) fn submit_search<T: Send + 'static>(
        &self,
        run: impl FnOnce(&Arc<AtomicBool>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        let queue = self.searches.get_or_init(|| Self::read_pool("index", 8).ok())
            .as_ref().ok_or(Error::Busy)?;
        self.submit_inner(queue, "search_committed_index", true, run)
    }

    pub(crate) fn submit_preview<T: Send + 'static>(
        &self,
        remote: bool,
        run: impl FnOnce(&AtomicBool) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        let queue = if remote {
            self.share_previews.get_or_init(|| Self::read_pool("share-preview", 4).ok())
                .as_ref().ok_or(Error::Busy)?
        } else {
            &self.previews
        };
        self.submit_inner(queue, "preview", true, move |cancel| run(cancel))
    }

    pub(crate) fn submit_launch<T: Send + 'static>(
        &self,
        operation: &'static str,
        run: impl FnOnce(&AtomicBool) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        self.submit_inner(&self.jobs, operation, false, move |cancel| run(cancel))
    }

    fn submit_inner<T: Send + 'static>(
        &self,
        queue: &SyncSender<Job>,
        operation: &'static str,
        discard_cancelled_result: bool,
        run: impl FnOnce(&Arc<AtomicBool>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Request<T>, Error> {
        let cancel = Arc::new(AtomicBool::new(false));
        let task_cancel = cancel.clone();
        let (send, reply) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            let start = Instant::now();
            let result = if discard_cancelled_result && task_cancel.load(Relaxed) {
                Err(Error::Cancelled)
            } else {
                run(&task_cancel)
            };
            let result = if discard_cancelled_result && task_cancel.load(Relaxed) {
                Err(Error::Cancelled)
            } else {
                result
            };
            tracing::debug!(
                operation,
                elapsed_ms = start.elapsed().as_millis() as u64,
                success = result.is_ok(),
                "file engine request finished"
            );
            let _ = send.send(result);
        });
        queue.try_send(job).map_err(|error| match error {
            TrySendError::Full(_) => Error::Busy,
            TrySendError::Disconnected(_) => Error::Closed,
        })?;
        Ok(Request { cancel, reply })
    }
}

#[test]
fn slow_index_jobs_leave_browsing_available() {
    let browser = Browser::start().unwrap();
    assert!(browser.searches.get().is_none());
    let (started, rx) = mpsc::channel();
    let mut holds = Vec::new();
    for _ in 0..2 {
        let (release, wait) = mpsc::channel();
        let ready = started.clone();
        let task = browser.clone().submit_search(move |_| {
            ready.send(()).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(6));
            Ok(())
        }).unwrap();
        holds.push((release, task));
    }
    for _ in 0..2 { rx.recv_timeout(Duration::from_secs(2)).unwrap(); }
    let browse = browser.submit_read("browse_probe", |_| Ok(42)).unwrap();
    assert_eq!(browse.wait(Duration::from_secs(1)).unwrap(), Some(42));
    for (release, task) in holds {
        release.send(()).unwrap();
        assert_eq!(task.wait(Duration::from_secs(1)).unwrap(), Some(()));
    }
}

fn known_path(folder: KnownFolder) -> Result<PathBuf, Error> {
    let id = match folder {
        KnownFolder::Profile => FOLDERID_Profile,
        KnownFolder::Desktop => FOLDERID_Desktop,
        KnownFolder::Downloads => FOLDERID_Downloads,
        KnownFolder::Documents => FOLDERID_Documents,
        KnownFolder::Pictures => FOLDERID_Pictures,
        KnownFolder::Music => FOLDERID_Music,
        KnownFolder::Videos => FOLDERID_Videos,
    };
    let result =
        unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None) }.map_err(browse_error)?;
    if result.is_null() {
        return Err(Error::NotFound);
    }
    let path = unsafe { OsString::from_wide(result.as_wide()) };
    unsafe { CoTaskMemFree(Some(result.0.cast())) };
    Ok(path.into())
}

pub(crate) fn valid_location(path: &Path) -> bool {
    path.is_absolute()
        && !path.as_os_str().encode_wide().any(|unit| unit == 0)
        && matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(),
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
}

pub(crate) fn extended_path(path: &Path) -> OsString {
    let (mut result, skip) = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => (OsString::from(r"\\?\"), 0),
            Prefix::UNC(..) => (OsString::from(r"\\?\UNC\"), 2),
            _ => return path.as_os_str().to_owned(),
        },
        _ => return path.as_os_str().to_owned(),
    };
    let units = path.as_os_str().encode_wide().skip(skip)
        .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
        .collect::<Vec<_>>();
    result.push(OsString::from_wide(&units));
    result
}

pub(crate) fn reopen(
    location: &LocationRef,
    flags: FILE_FLAGS_AND_ATTRIBUTES,
) -> Result<OwnedHandle, Error> {
    let (handle, observed) = open_directory(location.path.clone(), flags)?;
    if observed != *location {
        return Err(Error::StaleReference);
    }
    Ok(handle)
}

pub(crate) fn verify_child(
    location: &LocationRef,
    name: &std::ffi::OsStr,
    item: &ItemRef,
) -> Result<PathBuf, Error> {
    let (path, observed) = capture_child(location, name)?;
    if observed != *item {
        return Err(Error::StaleReference);
    }
    Ok(path)
}

pub(crate) fn capture_child(
    location: &LocationRef,
    name: &std::ffi::OsStr,
) -> Result<(PathBuf, ItemRef), Error> {
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES};
    let (path, item, _) = open_child(
        location,
        name,
        FILE_READ_ATTRIBUTES.0,
        FILE_FLAG_OPEN_REPARSE_POINT,
    )?;
    Ok((path, item))
}

pub(crate) fn open_child(
    location: &LocationRef,
    name: &std::ffi::OsStr,
    access: u32,
    flags: FILE_FLAGS_AND_ATTRIBUTES,
) -> Result<(PathBuf, ItemRef, OwnedHandle), Error> {
    let units = name.encode_wide().collect::<Vec<_>>();
    if !child_name(&units) {
        return Err(Error::InvalidInput);
    }
    reopen(location, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    let path = location.path.join(name);
    let handle = OwnedHandle::open(
        &extended_path(&path),
        access,
        FILE_FLAG_BACKUP_SEMANTICS | flags,
    )
    .map_err(browse_error)?;
    let info = handle.file_info().map_err(browse_error)?;
    let id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    let observed = ItemRef::from_native(location.volume.clone(), id, location.directory_id, units);
    if id == 0 {
        return Err(Error::StaleReference);
    }
    Ok((path, observed, handle))
}

pub(crate) fn open_directory(
    path: PathBuf,
    flags: FILE_FLAGS_AND_ATTRIBUTES,
) -> Result<(OwnedHandle, LocationRef), Error> {
    let handle = OwnedHandle::open(
        &extended_path(&path),
        FILE_LIST_DIRECTORY.0,
        FILE_FLAG_BACKUP_SEMANTICS | flags,
    )
    .map_err(browse_error)?;
    let info = handle.file_info().map_err(browse_error)?;
    if info.dwFileAttributes & DIRECTORY == 0 {
        return Err(Error::NotDirectory);
    }
    let id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    let volume = match volume_guid(&handle) {
        Some(guid) => volume_identity(&guid, info.dwVolumeSerialNumber),
        None => {
            let root = path.components().next().ok_or(Error::InvalidInput)?;
            format!(
                "{}:{:08x}",
                root.as_os_str().to_string_lossy().to_lowercase(),
                info.dwVolumeSerialNumber
            )
        }
    };
    Ok((
        handle,
        LocationRef {
            path,
            volume,
            directory_id: id,
        },
    ))
}

fn volume_guid(handle: &OwnedHandle) -> Option<String> {
    let mut buffer = vec![0; 512];
    let flags = GETFINALPATHNAMEBYHANDLE_FLAGS(VOLUME_NAME_GUID.0 | FILE_NAME_OPENED.0);
    let mut size = unsafe { GetFinalPathNameByHandleW(handle.0, &mut buffer, flags) } as usize;
    if size >= buffer.len() && size <= 32_768 {
        buffer.resize(size + 1, 0);
        size = unsafe { GetFinalPathNameByHandleW(handle.0, &mut buffer, flags) } as usize;
    }
    if size == 0 || size >= buffer.len() {
        return None;
    }
    let result = String::from_utf16_lossy(&buffer[..size]);
    if !result.starts_with(r"\\?\Volume{") {
        return None;
    }
    let end = result.find("}\\")?;
    Some(result[..end + 2].to_owned())
}

#[repr(align(8))]
struct DirectoryBuffer([u8; 65_536]);

pub(crate) struct RawEntry {
    pub name: OsString,
    pub id: Option<u64>,
    pub(crate) attributes: u32,
    pub(crate) reparse_tag: u32,
    size: Option<u64>,
    pub(crate) created: Option<SystemTime>,
    modified: Option<SystemTime>,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlSetThreadPlaceholderCompatibilityMode(mode: i8) -> i8;
}

/// 仅在当前工作线程读取元数据时显示真实云标签，离开作用域恢复原模式。
#[must_use]
pub struct PlaceholderMetadata(i8, std::marker::PhantomData<*mut ()>);

impl PlaceholderMetadata {
    pub fn expose() -> Self {
        const PHCM_EXPOSE_PLACEHOLDERS: i8 = 2;
        Self(unsafe { RtlSetThreadPlaceholderCompatibilityMode(PHCM_EXPOSE_PLACEHOLDERS) }, std::marker::PhantomData)
    }
}

impl Drop for PlaceholderMetadata {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { RtlSetThreadPlaceholderCompatibilityMode(self.0); }
        }
    }
}

fn enumerate(
    handle: &OwnedHandle,
    location: &LocationRef,
    options: ListOptions,
    cancel: &AtomicBool,
    sizes: Option<&folder_sizes::FolderSizes>,
) -> Result<Vec<DirectoryEntry>, Error> {
    let _metadata = PlaceholderMetadata::expose();
    let mut buffer = DirectoryBuffer([0; 65_536]);
    let mut rows = Vec::new();
    loop {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        buffer.0.fill(0);
        let read = unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                FileIdBothDirectoryInfo,
                buffer.0.as_mut_ptr().cast(),
                buffer.0.len() as u32,
            )
        };
        match read {
            Ok(()) => decode_directory(&buffer.0, &mut rows)?,
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            Err(error)
                if rows.is_empty()
                    && [
                        ERROR_INVALID_FUNCTION,
                        ERROR_NOT_SUPPORTED,
                        ERROR_INVALID_PARAMETER,
                    ]
                    .iter()
                    .any(|code| error.code() == code.to_hresult()) =>
            {
                for item in std::fs::read_dir(extended_path(&location.path))? {
                    if cancel.load(Relaxed) {
                        return Err(Error::Cancelled);
                    }
                    let item = item?;
                    let metadata = item.metadata()?;
                    rows.push(RawEntry {
                        name: item.file_name(),
                        id: None,
                        attributes: metadata.file_attributes(),
                        reparse_tag: 0,
                        size: metadata.is_file().then_some(metadata.len()),
                        created: metadata.created().ok(),
                        modified: metadata.modified().ok(),
                    });
                }
                reopen(location, FILE_FLAGS_AND_ATTRIBUTES(0))?;
                break;
            }
            Err(error) => return Err(browse_error(error)),
        }
    }
    for row in &mut rows {
        if row.attributes & DIRECTORY != 0 { row.size = None; }
    }
    if let Some(index) = sizes && !cancel.load(Relaxed)
        && matches!(location.path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) {
        index.observe(handle, location, &mut rows);
    }
    let mut entries = rows
        .into_iter()
        .filter(|row| {
            (options.include_hidden || row.attributes & HIDDEN == 0)
                && (options.include_system || row.attributes & SYSTEM == 0)
        })
        .map(|row| {
            let display_name = row.name.to_string_lossy().into_owned();
            let folded = display_name.to_lowercase();
            let is_directory = row.attributes & DIRECTORY != 0;
            let item = row.id.map(|id| {
                ItemRef::from_native(
                    location.volume.clone(),
                    id,
                    location.directory_id,
                    row.name.encode_wide().collect(),
                )
            });
            (
                folded,
                DirectoryEntry {
                    item,
                    name: row.name,
                    display_name,
                    is_directory,
                    size: row.size,
                    created: row.created,
                    modified: row.modified,
                    attributes: row.attributes,
                    reparse_tag: row.reparse_tag,
                },
            )
        })
        .collect::<Vec<_>>();
    entries.sort_unstable_by(|(a_folded, a), (b_folded, b)| {
        if options.folders_first && a.is_directory != b.is_directory {
            return b.is_directory.cmp(&a.is_directory);
        }
        let primary = match options.sort {
            DirectorySort::Name => a_folded.cmp(b_folded),
            DirectorySort::Size => a.size.cmp(&b.size),
            DirectorySort::Modified => a.modified.cmp(&b.modified),
        };
        let order = primary
            .then_with(|| a_folded.cmp(b_folded))
            .then_with(|| a.name.cmp(&b.name));
        if options.descending {
            order.reverse()
        } else {
            order
        }
    });
    if cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    Ok(entries.into_iter().map(|(_, entry)| entry).collect())
}

pub(crate) fn decode_directory(
    mut buffer: &[u8],
    entries: &mut Vec<RawEntry>,
) -> Result<(), Error> {
    type Layout = FILE_ID_BOTH_DIR_INFO;
    const NAME: usize = offset_of!(Layout, FileName);
    loop {
        let next =
            u32::from_le_bytes(read_le(buffer, offset_of!(Layout, NextEntryOffset))?) as usize;
        let length =
            u32::from_le_bytes(read_le(buffer, offset_of!(Layout, FileNameLength))?) as usize;
        let end = NAME.checked_add(length).ok_or(Error::InvalidRecord)?;
        if length == 0
            || !length.is_multiple_of(2)
            || end > buffer.len()
            || (next != 0 && (next < end || !next.is_multiple_of(8) || next >= buffer.len()))
        {
            return Err(Error::InvalidRecord);
        }
        let units = utf16_units(&buffer[NAME..end]);
        if units != [46] && units != [46, 46] {
            if !child_name(&units) {
                return Err(Error::InvalidRecord);
            }
            let id = u64::from_le_bytes(read_le(buffer, offset_of!(Layout, FileId))?);
            let attributes = u32::from_le_bytes(read_le(buffer, offset_of!(Layout, FileAttributes))?);
            // MS-FSCC 规定重解析点复用 EaSize 存放标签。
            let reparse_tag = if attributes & 0x400 != 0 {
                u32::from_le_bytes(read_le(buffer, offset_of!(Layout, EaSize))?)
            } else { 0 };
            entries.push(RawEntry {
                name: OsString::from_wide(&units),
                id: (id != 0).then_some(id),
                attributes,
                reparse_tag,
                size: u64::try_from(i64::from_le_bytes(read_le(
                    buffer,
                    offset_of!(Layout, EndOfFile),
                )?))
                .ok(),
                created: file_time(i64::from_le_bytes(read_le(buffer, offset_of!(Layout, CreationTime))?)),
                modified: file_time(i64::from_le_bytes(read_le(
                    buffer,
                    offset_of!(Layout, LastWriteTime),
                )?)),
            });
        }
        if next == 0 {
            return Ok(());
        }
        buffer = &buffer[next..];
    }
}

pub(crate) fn utf16_units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

pub(crate) fn child_name(units: &[u16]) -> bool {
    !units.is_empty()
        && units != [46]
        && units != [46, 46]
        && !units.iter().any(|unit| matches!(unit, 0 | 47 | 58 | 92))
}

fn file_time(ticks: i64) -> Option<SystemTime> {
    const UNIX_START: i64 = 116_444_736_000_000_000;
    if ticks <= 0 {
        return None;
    }
    let delta = ticks - UNIX_START;
    let units = delta.unsigned_abs();
    let duration = Duration::new(units / 10_000_000, ((units % 10_000_000) * 100) as u32);
    match delta.cmp(&0) {
        Ordering::Less => UNIX_EPOCH.checked_sub(duration),
        _ => UNIX_EPOCH.checked_add(duration),
    }
}

pub(crate) fn browse_error(error: windows::core::Error) -> Error {
    let code = error.code();
    if code == ERROR_ACCESS_DENIED.to_hresult() {
        return Error::AccessDenied;
    }
    if code == ERROR_DIRECTORY.to_hresult() {
        return Error::NotDirectory;
    }
    if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
        .iter()
        .any(|item| code == item.to_hresult())
    {
        return Error::NotFound;
    }
    if [
        ERROR_INVALID_DRIVE,
        ERROR_NOT_READY,
        ERROR_BAD_NETPATH,
        ERROR_BAD_NET_NAME,
    ]
    .iter()
    .any(|item| code == item.to_hresult())
    {
        return Error::Offline;
    }
    if [ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION]
        .iter()
        .any(|item| code == item.to_hresult())
    {
        return Error::Unsupported;
    }
    Error::Windows(code.0 as u32)
}

#[test]
fn reparse_tag_never_comes_from_ordinary_ea_length() {
    type Layout = FILE_ID_BOTH_DIR_INFO;
    let mut buf = vec![0u8; size_of::<Layout>()];
    let mut put = |at: usize, value: u32| buf[at..at+4].copy_from_slice(&value.to_le_bytes());
    put(offset_of!(Layout, FileNameLength), 2);
    put(offset_of!(Layout, EaSize), 0x9000001a);
    buf[offset_of!(Layout, FileName)] = b'x';
    let mut rows = Vec::new();
    decode_directory(&buf, &mut rows).unwrap();
    buf[offset_of!(Layout, FileAttributes) + 1] = 4;
    decode_directory(&buf, &mut rows).unwrap();
    assert_eq!(rows[0].reparse_tag, 0);
    assert_eq!(rows[1].reparse_tag, 0x9000001a);
}
