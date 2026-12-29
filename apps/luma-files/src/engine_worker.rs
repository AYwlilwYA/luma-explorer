#![allow(dead_code)]

pub(crate) fn volume_relative_scope(path: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let p = path?;
    extract_drive_letter(p)?;
    let mut components = p.components();
    if !matches!(components.next(), Some(std::path::Component::Prefix(_)))
        || !matches!(components.next(), Some(std::path::Component::RootDir)) {
        return None;
    }
    let rel = components.as_path();
    (!rel.as_os_str().is_empty()).then(|| rel.to_owned())
}

/// Case-insensitive component-wise prefix check for Windows directory scoping.
pub(crate) fn path_starts_with_ci(path: &std::path::Path, prefix: &std::path::Path) -> bool {
    let mut pc = path.components();
    let mut rc = prefix.components();
    loop {
        match (rc.next(), pc.next()) {
            (None, _) => return true,
            (Some(_), None) => return false,
            (Some(r), Some(p)) => {
                if r.as_os_str().to_string_lossy().to_lowercase()
                    != p.as_os_str().to_string_lossy().to_lowercase()
                {
                    return false;
                }
            }
        }
    }
}

#[test]
fn r250_path_starts_with_ci_matches_subfolders_case_insensitively() {
    use std::path::Path;
    assert!(path_starts_with_ci(
        Path::new("D:/Projects/Sub/File.txt"),
        Path::new("d:/projects"),
    ));
    assert!(!path_starts_with_ci(
        Path::new("D:/Projects2/File.txt"),
        Path::new("D:/Projects"),
    ));
}

#[cfg(windows)]
#[test]
fn indexed_scope_is_relative_before_paging() {
    use std::path::Path;
    assert_eq!(volume_relative_scope(Some(Path::new(r"C:\demo\sub"))).as_deref(), Some(Path::new(r"demo\sub")));
    assert_eq!(volume_relative_scope(Some(Path::new(r"C:\"))), None);
    assert_eq!(volume_relative_scope(Some(Path::new(r"\\host\share"))), None);
}

pub(crate) fn extract_drive_letter(path: &std::path::Path) -> Option<char> {
    let s = path.to_string_lossy();
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some((b[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

/// Select the newest Available undo record ID from `undo_history` results (ordered newest-first).
/// Skips already-Completed or NeedsInspection records so repeated Ctrl+Z never stalls on a finished row.
pub(crate) fn select_latest_available_undo_id(history: &[(i64, bool)]) -> Option<i64> {
    history.iter().find(|(_, available)| *available).map(|(id, _)| *id)
}

/// Format backup path display for Contract v1.2.0 cross-volume recovery records.
/// `NeedsInspection` exposes BOTH source-volume and destination-volume backup paths for manual audit.
pub(crate) fn format_cross_volume_backup_path(
    is_restored: bool,
    needs_inspection: bool,
    source_backup: &std::path::Path,
    destination_backup: &std::path::Path,
) -> String {
    if needs_inspection {
        format!(
            "源卷：{} | 目标卷：{}",
            source_backup.display(),
            destination_backup.display()
        )
    } else if is_restored {
        destination_backup.to_string_lossy().into_owned()
    } else {
        source_backup.to_string_lossy().into_owned()
    }
}

#[cfg(windows)]
pub(crate) use win::{fixed_drive_letters, is_local_fixed_non_cloud_drive, mft_db_path};

#[cfg(windows)]
pub mod win {
    use crate::transfer_sources::TransferSources;
    use crate::state::{
        BatchProgressUi, CrossVolumeBackupStateUi, CrossVolumeBackupUi, DeleteFailure, DeleteIdentity,
        DeleteTarget, FileRow, OpenWithModalState, OpenWithRowUi, PaneId, PreviewContentUi,
        SidebarPlace,
    };
    use file_engine::open::OpenWithToken;
    use file_engine::operations::{Collision, CrossVolumeState, FileAction, ItemResult, UndoAction};
    use file_engine::preview::{Preview, PreviewOptions};
    use file_engine::shell::{NativeVerb, ShellLocation};
    use file_engine::{
        Browser, DirectoryChange, DirectorySort, Engine, Error, IndexState, KnownFolder,
        ListOptions, LocationRef, Locator, Match, Place, Query, WatchSubscription,
    };
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

    pub(crate) mod zip_external {include!("zip_external.rs");}
    mod zip_edit {include!("zip_edit.rs");}
    pub(crate) mod portable {include!("portable.rs");}
    mod devices {include!("device_actions.rs");}
    mod session {include!("session_ops.rs");}
    mod conflicts {
        include!("transfer_conflicts.rs");
    }

    pub const WM_LUMA_FILES_UPDATE: u32 = 0x8000 + 0x41;

    #[derive(Debug, Clone)]
    pub enum WorkerCmd {
        InitPlaces,
        Navigate {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            path: String,
            select_file: Option<String>,
        },
        SearchCancel { tab_id: u64, pane: PaneId },
        SearchMore { tab_id: u64, pane: PaneId, req_gen: u64 },
        Search {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            query: String,
            within_dir: Option<PathBuf>,
        },
        OpenDefault {
            path: PathBuf,
        },
        ResolveAddress {
            tab_id: u64,
            pane: PaneId,
            seq: u64,
            raw: String,
            base_dir: String,
        },
        ListOpenWith {
            path: PathBuf,
            no_association: bool,
        },
        OpenWithChoice { row_id: u64, remember: bool },
        MoreOpenWith { path: PathBuf },
        PickOpenWith { owner: isize, path: PathBuf },
        OpenDefaultAppsSettings {
            owner_hwnd: isize,
        },
        PreviewFile {
            epoch: Arc<std::sync::atomic::AtomicU64>,
            archive_folder: bool,
            req_gen: u64,
            path: PathBuf,
            pdf_page: u16,
            max_edge: u32,
        },
        NewFolder {
            tab_id: u64,
            pane: PaneId,
            parent_dir: PathBuf,
            name: String,
        },
        NewFile {
            pane: PaneId,
            parent_dir: PathBuf,
            base_name: String,
            ext: String,
            initial_content: Vec<u8>,
        },
        CopyOrMove {
            sources: TransferSources,
            dest_dir: PathBuf,
            is_move: bool,
            collision: Collision,
        },
        SetListFilters {
            include_hidden: bool,
            include_system: bool,
        },
        Recycle {
            targets: Vec<PathBuf>,
        },
        PrepareDeleteConfirm {
            tab_id: u64,
            pane: PaneId,
            seq: u64,
            paths: Vec<PathBuf>,
            in_recycle: bool,
        },
        DeletePermanentVerified {
            request: u64,
            targets: Vec<DeleteTarget>,
            in_recycle: bool,
        },
        Pack { sources: Vec<PathBuf>, format: file_engine::archive::PackFormat },
        ZipCreate {
            sources: Vec<PathBuf>,
            dest_zip: PathBuf,
        },
        CheckZipEdits(bool),
        CommitZipEdit(zip_external::Offer),
        UpdateZip {file:PathBuf,stamp:DeleteIdentity,prefix:PathBuf,add:Vec<PathBuf>,remove:Vec<PathBuf>},
        ZipMerge { archive:PathBuf, dest_dir:PathBuf },
        ZipExtract {
            archive: PathBuf,
            dest_dir: PathBuf,
        },
        CopyClipboard {
            paths: Vec<PathBuf>,
        },
        CreateShortcuts {
            category: &'static str,
            sources: Vec<PathBuf>,
            dest_dir: PathBuf,
        },
        PrepareRename { tab:u64,pane:PaneId,paths:Vec<PathBuf> },
        RenameMany { set:crate::daily::RenameSet,base:String },
        Rename {
            path: PathBuf,
            new_name: String,
            pane: PaneId,
        },
        Portable { paths:Vec<PathBuf>,dest:Option<PathBuf>,owner:isize,task:Arc<crate::transfer_report::DeviceTask> },
        ShareCandidates(u64,usize),
        ReadShares { id:u64, path:PathBuf },
        EditShare { id:u64, path:PathBuf, change:crate::sharing::Change },
        CloudAction { task: Arc<crate::cloud::Task>, paths: Vec<PathBuf> },
        DeviceAction { action: &'static str, path: PathBuf, owner: isize },
        ShowProperties {
            path: PathBuf,
            owner_hwnd: isize,
            page: Option<String>,
        },
        LoadPropertySummary {
            summary: crate::property_summary::PropertySummary,
        },
        ScanProperties {
            path: PathBuf,
            token: std::sync::Weak<()>,
        },
        LoadPropertiesAcl {
            path: PathBuf,
        },
        OpenSystemTool {
            tool: &'static str,
        },
        UndoLast,
        RedoLast,
        UndoById {
            id: i64,
        },
        ListCrossVolumeBackups,
        ReconcileCrossVolume { id: i64 },
        ReviewReplacements,
        DiscardCrossVolumeBackup {
            id: i64,
            confirmed_state: CrossVolumeBackupStateUi,
        },
        CloseTab {
            tab_id: u64,
        },
        EmptyRecycleBin {
            owner_hwnd: isize,
            root: Option<String>,
        },
        RestoreRecycleItems {
            targets: Vec<PathBuf>,
        },
        ComputeDirSizes {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            dirs: Vec<PathBuf>,
        },
        QueryColumnCatalog { generation: u64, dir: String },
        QueryExtraProperties {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            dir_path: PathBuf,
            files: Vec<PathBuf>,
            columns: Vec<String>,
        },
        Shutdown,
    }

    #[derive(Debug, Clone)]
    pub enum AddressOutcome {
        Navigate(String),
        Open(PathBuf),
        Missing(String),
        Failed(&'static str),
    }

    #[derive(Debug, Clone)]
    pub enum WorkerEvent {
        Candidates(u64,usize,Result<Vec<crate::sharing::Member>,u32>),
        Shares(u64,Result<Vec<crate::sharing::Entry>,u32>),
        TextSnapshot(u64,Option<crate::fulltext::Overview>,Option<(Vec<crate::index_daemon::VolumeIndexInfo>,Vec<char>)>, crate::index_storage::Storage),
        TextOverview{serial:u64,done:bool,result:Result<crate::fulltext::Overview,String>},
        ZipPending(bool,Result<Vec<zip_external::Offer>,String>),
        ZipSaved(Result<(),String>),
        IndexOverview(Option<(Vec<crate::index_daemon::VolumeIndexInfo>,Vec<char>)>, crate::index_storage::Storage),
        GalleryChanged,
        GalleryMonths{tab_id:u64,pane:PaneId,req_gen:u64,months:crate::state::GallerySummary},
        PlaybackEnd{id:u64,failed:bool},
        PlaybackProgress{id:u64,paused:bool,position:u32,duration:u32},
        AddressChoices { query: crate::navigation::AddressQuery, paths: Vec<String> },
        FolderCreated { tab_id: u64, pane: PaneId, parent_dir: PathBuf, result: Result<PathBuf,String> },
        SidebarBranch { tab_id: u64, pane: PaneId, path: String, tree: crate::navigation::Tree },
        Conflict(crate::state::ConflictPromptUi),
        DropConflict(u64),
        PlacesLoaded {
            places: Vec<SidebarPlace>,
            drives: Vec<SidebarPlace>,
        },
        PaneLoaded {
            done: bool,
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            path: String,
            entries: Vec<FileRow>,
            select_file: Option<String>,
            error: Option<String>,
        },
        PanePageAppended {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            path: String,
            entries: Vec<FileRow>,
            done: bool,
            error: Option<String>,
        },
        PropertySummaryReady(crate::property_summary::PropertySummary),
        PropertiesAclLoaded {
            path: PathBuf,
            acl_lines: Vec<String>,
            owner_name: Option<String>,
        },
        FolderStats {
            token: std::sync::Weak<()>,
            labels: (String, String, String),
        },
        SearchFinished {tab_id:u64,pane:PaneId,req_gen:u64},
        SearchStatus { tab_id: u64, pane: PaneId, req_gen: u64, message: String, more: bool },
        SearchResults {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            entries: Vec<FileRow>,
            warming_hint: bool,
            append: bool,
        },
        OpenWithReady(OpenWithModalState),
        OpenWithIcon { row_id: u64, icon: (u32, u32, Vec<u8>) },
        OpenWithMore { path: PathBuf, rows: Vec<OpenWithRowUi>, done: bool },
        OpenWithPicked { path: PathBuf, row: OpenWithRowUi },
        OpenWithCancelled,
        OpenWithStale,
        LocalExeFeedback(String),
        RegisteredPreview {
            req_gen: u64,
            preview: PreviewContentUi,
        },
        PreviewReady {
            req_gen: u64,
            preview: PreviewContentUi,
        },
        RenameReady(crate::daily::RenameSet),
        TransferReport(Arc<crate::transfer_report::Report>),
        BatchProgress(BatchProgressUi),
        Toast(String),
        AddressResolved {
            tab_id: u64,
            pane: PaneId,
            seq: u64,
            outcome: AddressOutcome,
        },
        DeleteConfirmReady {
            tab_id: u64,
            pane: PaneId,
            seq: u64,
            targets: Vec<DeleteTarget>,
            missing: Vec<(String, String)>,
            in_recycle: bool,
        },
        DeleteFailures {
            request: u64,
            permanent: bool,
            total: usize,
            failures: Vec<DeleteFailure>,
        },
        ShortcutsCreated {
            request: u64,
            category: &'static str,
            created: usize,
            failed: Vec<(String, String, i32)>,
            elapsed_ms: u64,
        },
        VirtualImportDone {
            request: u64,
            dest_dir: PathBuf,
            report: file_engine::interop::VirtualImportReport,
        },
        RefreshPane(PaneId),
        PortableChanged(std::collections::HashSet<String>),
        CloudChanged(crate::cloud::Updates),
        UndoSummary(Option<String>, Option<String>),
        CrossVolumeBackupsLoaded(Vec<CrossVolumeBackupUi>),
        DirSizeResolved {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            path: PathBuf,
            bytes: u64,
            partial: bool,
        },
        ColumnCatalogLoaded { generation: u64, columns: Vec<(String,String)> },
        ExtraPropertiesLoaded {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            values: HashMap<PathBuf, HashMap<String, String>>,
            keys:crate::property_columns::SortValues,
        },
    }

    type TransferAggMap = Arc<Mutex<HashMap<u64, (u64, u64, Vec<char>)>>>;

    type Flag = Arc<std::sync::atomic::AtomicBool>;

    #[derive(Default, Clone)]
    struct TransferFlags {
        cancel: Flag,
        pause: Flag,
    }

    impl TransferFlags {
        fn next_job(&mut self, active: usize) -> Self {
            if active == 0 || self.cancel.load(std::sync::atomic::Ordering::Acquire) {
                *self = Self::default();
            }
            self.clone()
        }

        fn cancel_all(&self) {
            self.cancel.store(true, std::sync::atomic::Ordering::Release);
            self.pause.store(false, std::sync::atomic::Ordering::Release);
        }
    }

    #[derive(Default)]
    struct UndoStack {
        entries: Vec<(i64, String)>,
        redo: Vec<(session::Redo, String)>,
        local:HashMap<i64,Vec<session::Step>>,
        serial:i64,
        blocked: bool,
    }

    impl UndoStack {
        fn latest(&self) -> Option<&(i64, String)> {
            self.entries.last().filter(|_| !self.blocked)
        }

        fn record(&mut self, entry: Option<(i64, String)>) {
            self.redo.clear();
            self.blocked = entry.is_none();
            self.entries.extend(entry);
        }

        fn publish(&self, events: &Arc<Mutex<Vec<WorkerEvent>>>, hwnd: isize) {
            emit(events, hwnd, WorkerEvent::UndoSummary(self.latest().map(|e| e.1.clone()), self.redo.last().map(|e| e.1.clone())));
        }
    }

    type UndoLog = Arc<Mutex<UndoStack>>;

    fn record_undo(log: &UndoLog, entry: Option<(i64, String)>, events: &Arc<Mutex<Vec<WorkerEvent>>>, hwnd: isize) {
        let mut stack = log.lock().unwrap_or_else(|e| e.into_inner());
        stack.record(entry);
        stack.publish(events, hwnd);
    }

    fn wait_result<T>(req: file_engine::Request<T>) -> Result<T, Error> {
        loop {
            if let Some(value) = req.wait(Duration::from_secs(1))? {
                return Ok(value);
            }
        }
    }

    // 只重放引擎按文件身份生成的逆操作，目标已存在时绝不覆盖。
    fn replay_move(browser: &Browser, action: FileAction) -> Result<ItemResult, Error> {
        if !matches!(action, FileAction::Move { .. }) { return Err(Error::Unsupported); }
        let batch = browser.file_batch(vec![action], Collision::Fail)?;
        match wait_result(batch.request)?.pop() {
            Some(done @ ItemResult::Done { .. }) => Ok(done),
            Some(ItemResult::Failed(e)) => Err(e),
            _ => Err(Error::OutcomeUnknown),
        }
    }

    fn persist_undo(browser: &Browser, undo: Option<UndoAction>, recovery: Option<i64>) -> Result<i64, Error> {
        if let Some(id) = recovery {
            return Ok(id);
        }
        wait_result(browser.save_undo(undo_journal_path(), undo.ok_or(Error::OutcomeUnknown)?)?)
    }

    struct DirSizeJob {
        epoch: u64,
        req_gen: u64,
        dirs: Vec<PathBuf>,
    }

    #[derive(Clone)]
    pub struct EventHandle {
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
    }

    impl EventHandle {
        pub fn send(&self, ev: WorkerEvent) {
            emit(&self.events, self.hwnd_raw, ev);
        }
    }

    pub struct EngineController {
        pub registered: crate::registered_preview::Controller,
        tx: Sender<WorkerCmd>,
        dir_size_tx: mpsc::SyncSender<()>,
        pending_sizes: SizeJobs,
        size_epoch: SizeEpoch,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        latest_gens: Arc<Mutex<HashMap<(u64, PaneId), u64>>>,
        active_transfers: Arc<std::sync::atomic::AtomicUsize>,
        transfer_flags: Arc<Mutex<TransferFlags>>,
        transfer_agg: TransferAggMap,
        hwnd_raw: isize,
    }

    impl EngineController {
        pub fn start(notify_hwnd: HWND) -> Self {
            let (tx, rx) = mpsc::channel::<WorkerCmd>();
            let events = Arc::new(Mutex::new(Vec::<WorkerEvent>::new()));
            let ev_bg = Arc::clone(&events);
            let latest_gens = Arc::new(Mutex::new(HashMap::<(u64, PaneId), u64>::new()));
            let lg_bg = Arc::clone(&latest_gens);
            let active_transfers = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let at_bg = Arc::clone(&active_transfers);
            let transfer_flags = Arc::new(Mutex::new(TransferFlags::default()));
            let flags_bg = Arc::clone(&transfer_flags);
            let transfer_agg: TransferAggMap = Arc::new(Mutex::new(HashMap::new()));
            let ta_bg = Arc::clone(&transfer_agg);
            let hwnd_raw = notify_hwnd.0 as isize;

            let (dir_size_tx, dir_size_rx) = mpsc::sync_channel(1);
            let size_epoch = SizeEpoch::default();
            let epoch = size_epoch.clone();
            let pending_sizes = SizeJobs::default();
            let pending = pending_sizes.clone();
            let ev_ds = Arc::clone(&events);
            let lg_ds = Arc::clone(&latest_gens);
            let _ = std::thread::Builder::new()
                .name("luma-files-dirsize".to_string())
                .spawn(move || dir_size_worker_loop(dir_size_rx, pending, epoch, ev_ds, hwnd_raw, lg_ds));

            let _ = std::thread::Builder::new()
                .name("luma-files-engine".to_string())
                .spawn(move || worker_loop(rx, ev_bg, hwnd_raw, lg_bg, at_bg, flags_bg, ta_bg));

            let preview_events = events.clone();
            let registered = crate::registered_preview::Controller::new(move |req_gen, preview| {
                emit(&preview_events, hwnd_raw, WorkerEvent::RegisteredPreview { req_gen, preview });
            });
            let ctrl = Self {
                registered,
                tx,
                dir_size_tx, pending_sizes, size_epoch,
                events,
                latest_gens,
                active_transfers,
                transfer_flags,
                transfer_agg,
                hwnd_raw,
            };
            ctrl.send(WorkerCmd::InitPlaces);
            ctrl
        }

        pub fn event_handle(&self) -> EventHandle {
            EventHandle {
                events: Arc::clone(&self.events),
                hwnd_raw: self.hwnd_raw,
            }
        }

        pub fn has_active_transfer(&self) -> bool {
            self.active_transfers.load(std::sync::atomic::Ordering::Acquire) > 0
        }

        pub fn cancel_active_transfer(&self) {
            self.transfer_flags.lock().unwrap_or_else(|e| e.into_inner()).cancel_all();
        }

        pub fn toggle_pause_transfer(&self) -> bool {
            let flags = self.transfer_flags.lock().unwrap_or_else(|e| e.into_inner());
            !flags.pause.fetch_xor(true, std::sync::atomic::Ordering::SeqCst)
        }

        pub fn cancel_dir_sizes(&self) {
            self.size_epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            self.pending_sizes.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }

        pub fn send(&self, cmd: WorkerCmd) {
            match &cmd {
                WorkerCmd::Navigate { tab_id, pane, req_gen, .. }
                | WorkerCmd::Search { tab_id, pane, req_gen, .. } => {
                    if *req_gen > 0
                        && let Ok(mut g) = self.latest_gens.lock()
                    {
                        g.insert((*tab_id, *pane), *req_gen);
                    }
                }
                WorkerCmd::Shutdown => self.cancel_dir_sizes(),
                WorkerCmd::ComputeDirSizes { .. } => {
                    if let WorkerCmd::ComputeDirSizes { tab_id, req_gen, pane, dirs } = cmd {
                        self.pending_sizes.lock().unwrap_or_else(|e| e.into_inner()).insert(
                            (tab_id, pane), DirSizeJob {
                                epoch: self.size_epoch.load(std::sync::atomic::Ordering::Acquire),
                                req_gen, dirs,
                            });
                        let _ = self.dir_size_tx.try_send(());
                    }
                    return;
                }
                _ => {}
            }
            let _ = self.tx.send(cmd);
        }

        pub fn drain_events(&self) -> Vec<WorkerEvent> {
            self.events
                .lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }
    }

    fn emit(events: &Arc<Mutex<Vec<WorkerEvent>>>, hwnd_raw: isize, ev: WorkerEvent) {
        if let Ok(mut g) = events.lock() {
            g.push(ev);
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut std::ffi::c_void)),
                WM_LUMA_FILES_UPDATE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn size_index() -> Option<file_engine::FolderSizes> {
        file_engine::FolderSizes::open(&data_dir().join("folder-sizes.db"))
            .map_err(|error| tracing::warn!(%error, "暂时无法读取文件夹大小索引")).ok()
    }

    const SIZE_SKIP: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;

    // 仅对本地目录计算完整大小，超出预算时保留未知状态。
    fn walk_size(path: &Path, cancelled: impl Fn() -> bool) -> Option<(u64, std::time::SystemTime)> {
        use std::os::windows::fs::MetadataExt;
        let started = std::time::Instant::now();
        let stop = || cancelled() || started.elapsed() > Duration::from_millis(180);
        let mut bytes = 0u64;
        let mut count = 0;
        let mut stack = vec![path.to_owned()];
        let mut before = None;
        while let Some(dir) = stack.pop() {
            if stop() { return None; }
            let info = std::fs::symlink_metadata(&dir).ok()?;
            if !info.is_dir() || info.file_attributes() & SIZE_SKIP != 0 { return None; }
            if before.is_none() { before = Some(info.modified().ok()?); }
            for item in std::fs::read_dir(dir).ok()? {
                count += 1;
                if count > 16_000 || stop() { return None; }
                let item = item.ok()?;
                let meta = item.metadata().ok()?;
                if meta.file_attributes() & SIZE_SKIP != 0 { return None; }
                if meta.is_dir() {
                    if stack.len() >= 1024 { return None; }
                    stack.push(item.path());
                } else {
                    bytes = bytes.checked_add(meta.len())?;
                }
            }
        }
        let before = before?;
        if stop() || std::fs::symlink_metadata(path).ok()?.modified().ok()? != before { return None; }
        Some((bytes, before))
    }

    type SizeJobs = Arc<Mutex<HashMap<(u64, PaneId), DirSizeJob>>>;
    type SizeEpoch = Arc<std::sync::atomic::AtomicU64>;

    fn dir_size_worker_loop(
        rx: Receiver<()>,
        pending: SizeJobs,
        epoch: SizeEpoch,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
        latest_gens: Arc<Mutex<HashMap<(u64, PaneId), u64>>>,
    ) {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL); }
        let mut index = None;
        while rx.recv().is_ok() {
            std::thread::sleep(Duration::from_millis(450));
            let jobs = std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner()));
            for (key, job) in jobs {
                let (tab_id, pane) = key;
                let req_gen = job.req_gen;
                let stale = || epoch.load(std::sync::atomic::Ordering::Acquire) != job.epoch
                    || latest_gens.lock().is_ok_and(|g| g.get(&key).is_some_and(|&v| v != req_gen))
                    || pending.lock().is_ok_and(|p| p.contains_key(&key));
                let mut fixed = None;
                for path in job.dirs {
                    if stale() { break; }
                    let Some(std::path::Component::Prefix(prefix)) = path.components().next() else { continue };
                    let std::path::Prefix::Disk(drive) = prefix.kind() else { continue };
                    if path.parent().is_none() || !path.is_absolute() { continue; }
                    if fixed != Some(drive) {
                        if !is_local_fixed_non_cloud_drive(drive as char) { break; }
                        fixed = Some(drive);
                    }
                    if let Some((bytes, before)) = walk_size(&path, stale) && !stale() {
                        if index.is_none() { index = size_index(); }
                        if let Some(db) = &index { db.remember(&path, bytes, before); }
                        emit(&events, hwnd_raw, WorkerEvent::DirSizeResolved {
                            tab_id, req_gen, pane, path, bytes, partial: false,
                        });
                    }
                    std::thread::sleep(Duration::from_millis(35));
                }
            }
        }
    }

    #[test]
    fn recursive_size_cancels_without_returning_partial_values() {
        let dir = std::env::temp_dir().join(format!("size-walk-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("a"), b"abc").unwrap();
        std::fs::write(dir.join("nested/b"), b"abcd").unwrap();
        assert_eq!(walk_size(&dir, || false).unwrap().0, 7);
        let checks = std::cell::Cell::new(0);
        assert!(walk_size(&dir, || {checks.set(checks.get()+1); checks.get() > 1}).is_none());
    }

    fn data_dir() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("LumaShell").join("file-engine");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn undo_journal_path() -> PathBuf {
        data_dir().join("undo-journal.db")
    }

    pub(crate) fn mft_db_path(drive: char) -> PathBuf {
        data_dir().join(format!("mft-{}.db", drive.to_ascii_lowercase()))
    }

    fn format_size(size: Option<u64>, is_dir: bool) -> String {
        if is_dir {
            return size.map_or_else(|| "—".to_owned(), |n| format!("≈{}", format_size(Some(n), false)));
        }
        let Some(b) = size else {
            return "—".to_string();
        };
        if b >= 1024 * 1024 * 1024 {
            format!("{:.1} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
        } else if b >= 1024 * 1024 {
            format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
        } else if b >= 1024 {
            format!("{} KB", (b / 1024).max(1))
        } else {
            format!("{b} B")
        }
    }


    fn strret_to_string(
        strret: &mut windows::Win32::UI::Shell::Common::STRRET,
        pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST,
    ) -> String {
        use windows::Win32::UI::Shell::StrRetToBufW;
        let mut buf = [0u16; 520];
        unsafe {
            if StrRetToBufW(strret, Some(pidl), &mut buf).is_ok() {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                return String::from_utf16_lossy(&buf[..end]).trim().to_string();
            }
        }
        String::new()
    }

    fn filetime_to_sys_time(ft: u64) -> Option<std::time::SystemTime> {
        const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
        let secs_since_1601 = ft / 10_000_000;
        if secs_since_1601 < EPOCH_DIFF_SECS {
            return None;
        }
        let unix_secs = secs_since_1601 - EPOCH_DIFF_SECS;
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(unix_secs))
    }

    fn scan_direct_recycle_bin_entries(
        seen_paths: &mut std::collections::HashSet<String>,
        out: &mut Vec<crate::state::FileRow>,
    ) {
        use windows::Win32::Storage::FileSystem::GetLogicalDrives;
        let mask = unsafe { GetLogicalDrives() };
        for bit in 0..26u32 {
            if (mask & (1u32 << bit)) == 0 {
                continue;
            }
            let drive = (b'A' + bit as u8) as char;
            let rb_root = PathBuf::from(format!("{drive}:\\$Recycle.Bin"));
            let Ok(sid_dirs) = std::fs::read_dir(&rb_root) else {
                continue;
            };
            for sid_ent in sid_dirs.flatten() {
                let sid_path = sid_ent.path();
                if !sid_path.is_dir() {
                    continue;
                }
                let Ok(entries) = std::fs::read_dir(&sid_path) else {
                    continue;
                };
                for ent in entries.flatten() {
                    let i_path = ent.path();
                    let Some(fname) = i_path.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if !(fname.starts_with("$I") || fname.starts_with("$i")) || fname.len() <= 2 {
                        continue;
                    }
                    let Ok(bytes) = std::fs::read(&i_path) else {
                        continue;
                    };
                    let Some((orig_full, orig_size, del_ft)) =
                        crate::engine_worker::parse_recycle_bin_i_file(&bytes)
                    else {
                        continue;
                    };
                    let r_name = format!("$R{}", &fname[2..]);
                    let r_path = sid_path.join(&r_name);
                    if !r_path.exists() {
                        continue;
                    }
                    let r_str = r_path.to_string_lossy().into_owned();
                    let key = r_str.to_ascii_lowercase();
                    if !seen_paths.insert(key) {
                        continue;
                    }
                    let meta = std::fs::metadata(&r_path).ok();
                    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                    let sz = if is_dir {
                        None
                    } else if orig_size > 0 {
                        Some(orig_size)
                    } else {
                        meta.as_ref().map(|m| m.len())
                    };
                    let (disp_name, orig_dir) =
                        crate::engine_worker::split_recycle_display_name(&orig_full, &r_name);
                    let (mod_ep, mod_disp) = format_sys_time(
                        filetime_to_sys_time(del_ft)
                            .or_else(|| meta.as_ref().and_then(|m| m.modified().ok())),
                    );
                    let ftype = if orig_dir.is_empty() {
                        if is_dir { "已删除文件夹".to_string() } else { file_type_label(&disp_name, false) }
                    } else {
                        format!("原位置: {orig_dir}")
                    };
                    out.push(FileRow {
                        id: r_str,
                        name: disp_name,
                        full_path: r_path,
                        is_dir,
                        file_type: ftype,
                        size_bytes: sz,
                        size_display: format_size(sz, is_dir),
                        modified_epoch: mod_ep,
                        modified_display: mod_disp,
                        created_display: "—".to_string(),
                        cloud: None,
                        cloud_placeholder: false,
                        tag: None,
                        drive_used_ratio: None,
                    });
                }
            }
        }
    }

    fn enumerate_known_shell_folder_items(is_recycle_bin: bool) -> Vec<crate::state::FileRow> {
        use std::ffi::c_void;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
        use windows::Win32::UI::Shell::{
            FOLDERID_NetworkFolder, FOLDERID_RecycleBinFolder, IShellFolder, SHBindToObject,
            SHGetDesktopFolder, SHGetKnownFolderIDList, SHCONTF_FOLDERS, SHCONTF_INCLUDEHIDDEN,
            SHCONTF_INCLUDESUPERHIDDEN, SHCONTF_NONFOLDERS, SHGDN_FORPARSING, SHGDN_INFOLDER,
            SHGDN_NORMAL,
        };
        let mut out = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();

        // Layer 1 (Recycle Bin): Direct $Recycle.Bin $I/$R scan guarantees all drives' deleted items
        // appear with exact original filenames, original locations, sizes, and deletion dates.
        // Return immediately when non-empty so Layer 2 IShellFolder (which uses different PIDL/parsing
        // path formats) never produces duplicate rows for the same Recycle Bin item.
        if is_recycle_bin {
            scan_direct_recycle_bin_entries(&mut seen_paths, &mut out);
            if !out.is_empty() {
                return out;
            }
        }

        // Layer 2: Shell IShellFolder enumeration (merges any shell-only Recycle Bin items & Network)
        let folder_id = if is_recycle_bin {
            &FOLDERID_RecycleBinFolder
        } else {
            &FOLDERID_NetworkFolder
        };
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            if let Ok(root_pidl) = SHGetKnownFolderIDList(folder_id, 0, None)
                && !root_pidl.is_null()
            {
                let bound_folder: Option<IShellFolder> = SHGetDesktopFolder()
                    .ok()
                    .and_then(|desk| desk.BindToObject::<_, IShellFolder>(root_pidl, None).ok())
                    .or_else(|| SHBindToObject::<_, _, IShellFolder>(None, root_pidl, None).ok());
                if let Some(folder) = bound_folder {
                    let flags = (SHCONTF_FOLDERS.0
                        | SHCONTF_NONFOLDERS.0
                        | SHCONTF_INCLUDEHIDDEN.0
                        | SHCONTF_INCLUDESUPERHIDDEN.0) as u32;
                    let mut enum_obj = None;
                    if folder.EnumObjects(windows::Win32::Foundation::HWND::default(), flags, &mut enum_obj).is_ok()
                        && let Some(enumerator) = enum_obj
                    {
                        let mut item_pidl: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
                        let mut fetched = 0u32;
                        let mut count = 0usize;
                        while count < 2000
                            && enumerator.Next(&mut item_pidl, Some(&mut fetched)).is_ok()
                            && fetched > 0
                            && !item_pidl[0].is_null()
                        {
                            count += 1;
                            let pidl = item_pidl[0];
                            let mut sr_infolder = STRRET::default();
                            let short_disp = if folder.GetDisplayNameOf(pidl, SHGDN_INFOLDER, &mut sr_infolder).is_ok() {
                                strret_to_string(&mut sr_infolder, pidl)
                            } else {
                                String::new()
                            };
                            let mut sr_name = STRRET::default();
                            let full_disp = if folder.GetDisplayNameOf(pidl, SHGDN_NORMAL, &mut sr_name).is_ok() {
                                strret_to_string(&mut sr_name, pidl)
                            } else {
                                short_disp.clone()
                            };
                            let mut sr_parse = STRRET::default();
                            let parse = if folder.GetDisplayNameOf(pidl, SHGDN_FORPARSING, &mut sr_parse).is_ok() {
                                strret_to_string(&mut sr_parse, pidl)
                            } else {
                                full_disp.clone()
                            };
                            let key = parse.to_ascii_lowercase();
                            if !parse.is_empty() && seen_paths.insert(key) {
                                let pbuf = PathBuf::from(&parse);
                                // 网络列表只用 Shell 返回的名称，避免逐台唤醒或等待共享主机。
                                let meta = if is_recycle_bin { std::fs::metadata(&pbuf).ok() } else { None };
                                let is_dir = !is_recycle_bin || meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                                let sz = meta.as_ref().and_then(|m| if m.is_file() { Some(m.len()) } else { None });
                                let (mod_ep, mod_disp) = format_sys_time(meta.as_ref().and_then(|m| m.modified().ok()));
                                let (clean_name, orig_dir) = if is_recycle_bin {
                                    let raw = if !full_disp.is_empty() { &full_disp } else { &short_disp };
                                    let (n, d) = crate::engine_worker::split_recycle_display_name(raw, &short_disp);
                                    (if !short_disp.is_empty() && !short_disp.contains('\\') && !short_disp.contains('/') {
                                        short_disp
                                    } else {
                                        n
                                    }, d)
                                } else {
                                    let n = if !short_disp.is_empty() { short_disp } else { full_disp };
                                    (n, String::new())
                                };
                                if !clean_name.is_empty() {
                                    out.push(FileRow {
                                        id: parse.clone(),
                                        name: clean_name.clone(),
                                        full_path: pbuf,
                                        is_dir,
                                        file_type: if is_recycle_bin {
                                            if !orig_dir.is_empty() {
                                                format!("原位置: {orig_dir}")
                                            } else if is_dir {
                                                "已删除文件夹".to_string()
                                            } else {
                                                file_type_label(&clean_name, false)
                                            }
                                        } else {
                                            "网络计算机 / 共享".to_string()
                                        },
                                        size_bytes: sz,
                                        size_display: format_size(sz, is_dir),
                                        modified_epoch: mod_ep,
                                        modified_display: mod_disp,
                                        created_display: "—".to_string(),
                                        cloud: None,
                                        cloud_placeholder: false,
                                        tag: None,
                                        drive_used_ratio: None,
                                    });
                                }
                            }
                            CoTaskMemFree(Some(pidl as *const c_void));
                            item_pidl[0] = std::ptr::null_mut();
                        }
                    }
                }
                CoTaskMemFree(Some(root_pidl as *const c_void));
            }
            if com_ok {
                CoUninitialize();
            }
        }
        if is_recycle_bin {
            out.sort_by(|a, b| b.modified_epoch.cmp(&a.modified_epoch).then_with(|| a.name.cmp(&b.name)));
        }
        out
    }

    fn network_snapshot(
        deadline: Duration,
        enumerate: impl FnOnce() -> Vec<FileRow> + Send + 'static,
    ) -> Result<Vec<FileRow>, &'static str> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ACTIVE: AtomicUsize = AtomicUsize::new(0);
        if ACTIVE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 2).then_some(n+1)).is_err() {
            return Err("网络发现仍在等待系统响应，可直接输入共享路径");
        }
        struct Permit;
        impl Drop for Permit {
            fn drop(&mut self) { ACTIVE.fetch_sub(1, Ordering::Relaxed); }
        }
        let permit = Permit;
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("files-network-shell".into()).spawn(move || {
            let rows = enumerate();
            drop(permit);
            let _ = tx.send(rows);
        }).map_err(|_| "无法启动网络发现，请按 F5 重试")?;
        rx.recv_timeout(deadline).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => "网络发现超时，按 F5 重试或直接输入共享路径",
            mpsc::RecvTimeoutError::Disconnected => "网络发现已中断，请按 F5 重试",
        })
    }

    #[test]
    fn network_discovery_timeout_does_not_block_retry() {
        let (release, wait) = mpsc::channel();
        let stalled = network_snapshot(Duration::from_millis(40), move || {
            let _ = wait.recv_timeout(Duration::from_secs(3));
            vec![]
        });
        assert!(matches!(stalled, Err(msg) if msg.contains("超时")));
        assert!(network_snapshot(Duration::from_secs(2), Vec::new).unwrap().is_empty());
        let _ = release.send(());
    }

    fn enumerate_wsl_distros() -> Vec<FileRow> {
        use windows::core::{HSTRING, PWSTR};
        use windows::Win32::System::Registry::{
            RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_READ, REG_SZ, REG_VALUE_TYPE,
        };
        let mut out = Vec::new();
        let sub = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Lxss");
        let mut hroot = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &sub, Some(0), KEY_READ, &mut hroot).is_ok() {
                let mut idx = 0u32;
                let mut name_buf = [0u16; 128];
                loop {
                    let mut nlen = name_buf.len() as u32;
                    if RegEnumKeyExW(hroot, idx, Some(PWSTR(name_buf.as_mut_ptr())), &mut nlen, None, None, None, None).is_err() {
                        break;
                    }
                    idx += 1;
                    let guid = String::from_utf16_lossy(&name_buf[..nlen as usize]);
                    let kpath = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Lxss\{guid}"));
                    let mut hsub = HKEY::default();
                    if RegOpenKeyExW(HKEY_CURRENT_USER, &kpath, Some(0), KEY_READ, &mut hsub).is_ok() {
                        let val_name = HSTRING::from("DistributionName");
                        let mut vtype = REG_VALUE_TYPE(0);
                        let mut sz = 0u32;
                        if RegQueryValueExW(hsub, &val_name, None, Some(&mut vtype), None, Some(&mut sz)).is_ok()
                            && vtype == REG_SZ
                            && sz >= 2
                        {
                            let mut buf = vec![0u16; (sz as usize / 2) + 1];
                            if RegQueryValueExW(
                                hsub,
                                &val_name,
                                None,
                                Some(&mut vtype),
                                Some(buf.as_mut_ptr() as *mut u8),
                                Some(&mut sz),
                            )
                            .is_ok()
                            {
                                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                                let distro = String::from_utf16_lossy(&buf[..end]).trim().to_string();
                                if !distro.is_empty() {
                                    let unc = format!("\\\\wsl.localhost\\{distro}\\");
                                    out.push(FileRow {
                                        id: unc.clone(),
                                        name: distro,
                                        full_path: PathBuf::from(&unc),
                                        is_dir: true,
                                        file_type: "WSL Linux 发行版".to_string(),
                                        size_bytes: None,
                                        size_display: "WSL2".to_string(),
                                        modified_epoch: 0,
                                        modified_display: "—".to_string(),
                                        created_display: "—".to_string(),
                                        cloud: None,
                                        cloud_placeholder: false,
                                        tag: None,
                                        drive_used_ratio: None,
                                    });
                                }
                            }
                        }
                        let _ = RegCloseKey(hsub);
                    }
                }
                let _ = RegCloseKey(hroot);
            }
        }
        out
    }

    fn enumerate_printer_rows() -> Vec<FileRow> {
        match platform_win32::printers::list() {
            Ok(printers) => printers
                .into_iter()
                .map(|printer| FileRow {
                    id: format!("printer:{}", printer.name),
                    full_path: PathBuf::from(format!("printer:{}", printer.name)),
                    name: printer.name,
                    is_dir: false,
                    file_type: if printer.default { "默认打印机".to_string() } else { "打印机".to_string() },
                    size_bytes: None,
                    size_display: if printer.problem { "需要处理".to_string() } else { format!("{} 个任务", printer.jobs) },
                    modified_epoch: 0,
                    modified_display: "—".to_string(),
                    created_display: "—".to_string(),
                    cloud: None,
                    cloud_placeholder: false,
                    tag: None,
                    drive_used_ratio: None,
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    fn cloud_volume(label: &str) -> bool {
        let lower = label.to_ascii_lowercase();
        ["google drive", "onedrive", "dropbox", "云盘", "云端驱动器"]
            .iter().any(|name| lower.contains(name))
    }

    fn indexable_drive(kind: u32, labels: impl FnOnce() -> (String, String)) -> bool {
        // 不向断开的网络盘、光驱和可移动盘请求名称或容量。
        if kind != 3 { return false; }
        let (name, ty) = labels();
        !cloud_volume(&name) && !cloud_volume(&ty)
            && !["网络", "可移动", "cd"].iter().any(|s| ty.to_ascii_lowercase().contains(s))
    }

    pub(crate) fn is_local_fixed_non_cloud_drive(ch: char) -> bool {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetDriveTypeW;
        if !ch.is_ascii_alphabetic() { return false; }
        let root = HSTRING::from(format!("{}:\\", ch.to_ascii_uppercase()));
        indexable_drive(unsafe { GetDriveTypeW(&root) }, || drive_labels(ch))
    }

    pub(crate) fn fixed_drive_letters() -> Vec<char> {
        let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        ('A'..='Z').enumerate().filter_map(|(n, d)| {
            (mask & (1u32 << n) != 0 && is_local_fixed_non_cloud_drive(d)).then_some(d)
        }).collect()
    }

    #[test]
    fn skip_remote_probes_and_cloud_types() {
        for kind in [0, 1, 2, 4, 5, 6] {
            assert!(!indexable_drive(kind, || panic!("non-fixed volume queried")));
        }
        for label in ["Google Drive (H:)", "OneDrive", "DROPBOX", "网盘云盘", "云端驱动器"] {
            assert!(!indexable_drive(3, || (label.into(), "Fixed".into())));
            assert!(!indexable_drive(3, || (String::new(), label.into())));
        }
        assert!(indexable_drive(3, || ("数据 (E:)".into(), "本地磁盘".into())));
    }

    fn drive_labels(ch: char) -> (String, String) {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
        use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME, SHGFI_TYPENAME};

        let root = format!("{ch}:\\");
        let root_w = HSTRING::from(root.as_str());

        let mut display = String::new();
        let mut ftype = String::new();
        unsafe {
            let mut sfi = SHFILEINFOW::default();
            if SHGetFileInfoW(
                &root_w,
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_DISPLAYNAME | SHGFI_TYPENAME,
            ) != 0
            {
                let d_end = sfi.szDisplayName.iter().position(|&c| c == 0).unwrap_or(sfi.szDisplayName.len());
                display = String::from_utf16_lossy(&sfi.szDisplayName[..d_end]).trim().to_string();
                let t_end = sfi.szTypeName.iter().position(|&c| c == 0).unwrap_or(sfi.szTypeName.len());
                ftype = String::from_utf16_lossy(&sfi.szTypeName[..t_end]).trim().to_string();
            }
        }
        if display.is_empty() {
            let mut vol_buf = [0u16; 261];
            unsafe {
                if GetVolumeInformationW(&root_w, Some(&mut vol_buf), None, None, None, None).is_ok() {
                    let end = vol_buf.iter().position(|&c| c == 0).unwrap_or(vol_buf.len());
                    let vname = String::from_utf16_lossy(&vol_buf[..end]).trim().to_string();
                    if !vname.is_empty() {
                        display = format!("{vname} ({ch}:)");
                    }
                }
            }
        }
        if display.is_empty() {
            let dtype = unsafe { GetDriveTypeW(&root_w) };
            let prefix = match dtype {
                2 => "可移动磁盘",
                4 => "网络驱动器",
                5 => "CD 驱动器",
                _ => "本地磁盘",
            };
            display = format!("{prefix} ({ch}:)");
        }
        if ftype.is_empty() {
            let dtype = unsafe { GetDriveTypeW(&root_w) };
            ftype = match dtype {
                2 => "可移动磁盘".to_string(),
                4 => "网络驱动器".to_string(),
                5 => "CD 驱动器".to_string(),
                _ => "本地磁盘".to_string(),
            };
        }
        if cloud_volume(&display) {
            ftype = "云端驱动器".to_string();
        }
        (display, ftype)
    }

    fn resolve_drive_info(ch: char) -> (String, String, String, f32) {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let (display, ftype) = drive_labels(ch);
        let root_w = HSTRING::from(format!("{ch}:\\"));
        let mut free_avail = 0u64;
        let mut total_bytes = 0u64;
        let mut total_free = 0u64;
        let (free_hint, used_ratio) = unsafe {
            if GetDiskFreeSpaceExW(&root_w, Some(&mut free_avail), Some(&mut total_bytes), Some(&mut total_free)).is_ok()
                && total_bytes > 0
            {
                let used = total_bytes.saturating_sub(free_avail);
                let ratio = (used as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32;
                let hint = format!(
                    "{} 可用 / {}",
                    crate::state::format_bytes_adaptive(free_avail),
                    crate::state::format_bytes_adaptive(total_bytes)
                );
                (hint, ratio)
            } else {
                ("—".to_string(), 0.0)
            }
        };

        (display, ftype, free_hint, used_ratio)
    }

    fn format_sys_time(st: Option<SystemTime>) -> (i64, String) {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let Some(t) = st else {
            return (0, "—".to_string());
        };
        let secs = t
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let ticks = (secs as u64).saturating_add(11_644_473_600).saturating_mul(10_000_000);
        let ft_utc = FILETIME {
            dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut sys_utc = SYSTEMTIME::default();
        let mut sys = SYSTEMTIME::default();
        unsafe {
            if FileTimeToSystemTime(&ft_utc, &mut sys_utc).is_ok()
                && SystemTimeToTzSpecificLocalTime(None, &sys_utc, &mut sys).is_ok()
            {
                return (
                    secs,
                    format!(
                        "{:04}-{:02}-{:02} {:02}:{:02}",
                        sys.wYear, sys.wMonth, sys.wDay, sys.wHour, sys.wMinute
                    ),
                );
            }
        }
        (secs, "—".to_string())
    }

    fn address_error(code: Option<i32>) -> Option<&'static str> {
        match code {
            Some(2 | 3) => None,
            Some(5 | 65) => Some("无权访问此位置，请检查文件夹或共享权限"),
            Some(53 | 64 | 121 | 1231 | 1232) => Some("无法连接网络位置，请检查网络和服务器地址"),
            Some(67) => Some("找不到此网络共享，请检查共享名称"),
            Some(86 | 1326) => Some("网络登录失败，请检查 Windows 保存的凭据"),
            Some(21 | 1167) => Some("设备尚未就绪，请连接设备后重试"),
            Some(123 | 161) => Some("路径格式有误，请修改地址"),
            _ => Some("无法读取此位置，请检查地址或稍后重试"),
        }
    }

    struct AddressSlot(&'static std::sync::atomic::AtomicUsize);

    impl Drop for AddressSlot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    // 与目录加载共用盘符判断，失联的映射盘不能耗尽本地地址栏的槽位。
    fn reserve_address_slot(path: &Path) -> Option<AddressSlot> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NETWORK: AtomicUsize = AtomicUsize::new(0);
        static DISK: AtomicUsize = AtomicUsize::new(0);
        let remote = Browser::is_share_path(path);
        let active = if remote { &NETWORK } else { &DISK };
        if active.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 4).then_some(n + 1)).is_err() {
            tracing::debug!(target:"luma_files::address", remote, "地址检查并发已满");
            return None;
        }
        Some(AddressSlot(active))
    }

    #[test]
    #[ignore = "VMware mapped share fixture"]
    fn guest_mapped_address_slots_leave_local_files_available() {
        let mapped = PathBuf::from(std::env::var("LUMA_GUEST_MAPPED").unwrap());
        assert!(mapped.join("item-045.txt").is_file());
        let held: Vec<_> = (0..4).map(|_| reserve_address_slot(&mapped).unwrap()).collect();
        let unc = Path::new(r"\\vmware-host\Shared Folders\Luma\unc82\pages");
        assert!(reserve_address_slot(unc).is_none());
        assert!(reserve_address_slot(&mapped).is_none());
        let local = std::env::current_exe().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(start_address_probe(local.clone(), String::new(), move |result| {
            tx.send(matches!(result, AddressOutcome::Open(p) if p == local)).unwrap();
        }));
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
        drop(held);
        assert!(reserve_address_slot(unc).is_some());
        assert!(reserve_address_slot(&mapped).is_some());
    }

    fn start_address_probe(path: PathBuf, raw: String, deliver: impl FnOnce(AddressOutcome) + Send + 'static) -> bool {
        let Some(slot) = reserve_address_slot(&path) else { return false };
        std::thread::Builder::new().name("files-address".into()).spawn(move || {
            let _slot = slot;
            let resolved = expand_short_path(&path.to_string_lossy());
            let probe = PathBuf::from(&resolved);
            let outcome = match std::fs::metadata(&probe) {
                Ok(meta) if meta.is_dir() => AddressOutcome::Navigate(resolved),
                Ok(_) if crate::state::is_supported_archive_path(&probe) =>
                    AddressOutcome::Navigate(crate::state::format_archive_virtual_path(&resolved, "")),
                Ok(_) => AddressOutcome::Open(probe),
                Err(e) => {
                    let code = e.raw_os_error();
                    tracing::debug!(target:"luma_files::address", ?code, "位置检查失败");
                    match address_error(code) {
                        Some(msg) => AddressOutcome::Failed(msg),
                        None => AddressOutcome::Missing(raw),
                    }
                }
            };
            if let Ok(ms) = std::env::var("LUMA_TEST_ADDRESS_DELAY_MS") {
                if let Ok(ms) = ms.parse::<u64>() {
                    std::thread::sleep(Duration::from_millis(ms.min(30_000)));
                }
            }
            deliver(outcome);
        }).is_ok()
    }

    #[test]
    fn address_errors_distinguish_access_missing_and_disconnect() {
        assert_eq!(address_error(Some(3)), None);
        assert!(address_error(Some(5)).unwrap().contains("无权"));
        assert!(address_error(Some(53)).unwrap().contains("网络"));
        assert!(address_error(Some(67)).unwrap().contains("共享"));
        assert!(address_error(Some(1326)).unwrap().contains("登录"));
        assert!(address_error(None).is_some());
    }

    fn expand_short_path(raw: &str) -> String {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetLongPathNameW;
        if raw.starts_with("shell:") || !raw.contains('~') {
            return raw.to_string();
        }
        let wide = HSTRING::from(raw);
        let mut buf = vec![0u16; 1024];
        let n = unsafe { GetLongPathNameW(&wide, Some(&mut buf)) } as usize;
        if n > 0 && n < buf.len() {
            String::from_utf16_lossy(&buf[..n])
        } else {
            raw.to_string()
        }
    }

    fn file_type_label(name: &str, is_dir: bool) -> String {
        if is_dir {
            return "文件夹".to_string();
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "pdf" => "PDF 文档".to_string(),
            "xlsx" | "xls" | "csv" => "电子表格".to_string(),
            "docx" | "doc" => "Word 文档".to_string(),
            "pptx" | "ppt" => "演示文稿".to_string(),
            "zip" | "7z" | "rar" => "压缩文件夹".to_string(),
            "png" | "jpg" | "jpeg" | "svg" | "webp" => "图像文件".to_string(),
            "wav" | "mp3" | "flac" => "音频文件".to_string(),
            "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "flv" | "m4v" | "ts" | "mts" | "3gp" | "mpeg" | "mpg" => "视频文件".to_string(),
            "rs" => "Rust 源码".to_string(),
            "md" => "Markdown 文档".to_string(),
            "txt" | "log" => "文本文档".to_string(),
            "exe" => "应用程序".to_string(),
            "" => "文件".to_string(),
            other => format!("{} 文件", other.to_ascii_uppercase()),
        }
    }

    fn known_folder_label(kf: KnownFolder) -> &'static str {
        match kf {
            KnownFolder::Desktop => "桌面",
            KnownFolder::Downloads => "下载",
            KnownFolder::Documents => "文档",
            KnownFolder::Pictures => "图片",
            KnownFolder::Music => "音乐",
            KnownFolder::Videos => "视频",
            KnownFolder::Profile => "用户主目录",
        }
    }

    /// Detects whether a drive letter uses NTFS (supports MFT+USN) vs FAT32/exFAT/USB/network.
    fn is_ntfs_volume(drive: char) -> bool {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
        let root = HSTRING::from(format!("{}:\\", drive.to_ascii_uppercase()));
        let mut fs_buf = [0u16; 32];
        unsafe {
            if GetVolumeInformationW(
                &root,
                None,
                None,
                None,
                None,
                Some(&mut fs_buf),
            )
            .is_ok()
            {
                let end = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
                let fs_name = String::from_utf16_lossy(&fs_buf[..end]);
                return fs_name.eq_ignore_ascii_case("NTFS");
            }
        }
        false
    }

    /// Queries the resident `luma-files --daemon` index over Named Pipe IPC so GUI windows
    /// share one in-memory MFT+USN index without duplicate RAM or DB file-lock contention.
    fn search_via_daemon_ipc(
        q_trimmed: &str,
        within_dir: Option<&Path>,
        limit: usize,
    ) -> Option<(Vec<FileRow>, bool)> {
        let within_str = within_dir
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty() && !s.to_ascii_lowercase().starts_with("shell:"));
        let req = crate::index_daemon::DaemonRequest::Search {
            query: q_trimmed.to_string(),
            within_dir: within_str,
            limit: Some(limit),
        };
        let Ok(crate::index_daemon::DaemonResponse::SearchResult { warming, items, .. }) =
            crate::index_daemon::send_request(&req, 950)
        else {
            return None;
        };
        let mut rows = Vec::with_capacity(items.len());
        for it in items {
            let full_path = PathBuf::from(&it.path);
            let ftype = file_type_label(&it.name, it.is_dir);
            let mod_disp = if it.modified_epoch > 0 {
                format_sys_time(Some(
                    std::time::UNIX_EPOCH + Duration::from_secs(it.modified_epoch as u64),
                ))
                .1
            } else {
                "—".to_string()
            };
            rows.push(FileRow {
                id: it.path,
                name: it.name,
                full_path,
                is_dir: it.is_dir,
                file_type: ftype,
                size_bytes: it.size_bytes,
                size_display: format_size(it.size_bytes, it.is_dir),
                modified_epoch: it.modified_epoch,
                modified_display: mod_disp,
                created_display: "—".to_string(),
                cloud: None,
                cloud_placeholder: false,
                tag: None,
                drive_used_ratio: None,
            });
        }
        Some((rows, warming))
    }

    /// Non-blocking bounded BFS fallback search for FAT32/exFAT/USB/network drives (never freezes UI).
    fn run_mft_and_walk_search(
        mft_engines: &HashMap<char, Engine>,
        pending_index_drives: &std::collections::VecDeque<char>,
        q_trimmed: &str,
        within_dir: Option<&Path>,
        target_drive: Option<char>,
        next_req_id: &mut u64,
    ) -> (Vec<FileRow>, bool) {
        let mut rows = Vec::new();
        let mut warming_hint = target_drive.is_none() && !pending_index_drives.is_empty();
        let mut covered = false;
        for (&drv, eng) in mft_engines {
            if let Some(td) = target_drive
                && td != drv
            {
                continue;
            }
            let st = eng.index_status();
            if matches!(st.state, IndexState::Building | IndexState::Rebuilding) {
                warming_hint = true;
                continue;
            }
            if matches!(st.state, IndexState::CatchingUp) {
                warming_hint = true;
            }
            let rid = *next_req_id;
            *next_req_id += 1;
            let mut q = Query::by_name(rid, q_trimmed.to_string(), Match::Contains, 250);
            q.filter.within = crate::engine_worker::volume_relative_scope(within_dir);
            if let Ok(task) = eng.search(q)
                && let Ok(Some(out)) = task.wait(Duration::from_millis(700))
                && let Some(page) = out.page
            {
                let root = PathBuf::from(format!("{drv}:\\"));
                covered = true;
                for it in page.items {
                    let full_path = root.join(&it.relative_path);
                    if let Some(within) = within_dir
                        && !within.to_string_lossy().to_ascii_lowercase().starts_with("shell:")
                        && !crate::engine_worker::path_starts_with_ci(&full_path, within)
                    {
                        continue;
                    }
                    let ftype = file_type_label(&it.display_name, it.is_directory);
                    let meta = std::fs::metadata(&full_path).ok();
                    let sz = if it.is_directory { None } else { meta.as_ref().map(|m| m.len()) };
                    let (mod_ep, mod_disp) = format_sys_time(meta.as_ref().and_then(|m| m.modified().ok()));
                    rows.push(FileRow {
                        id: full_path.to_string_lossy().into_owned(),
                        name: it.display_name,
                        full_path,
                        is_dir: it.is_directory,
                        file_type: ftype,
                        size_bytes: sz,
                        size_display: format_size(sz, it.is_directory),
                        modified_epoch: mod_ep,
                        modified_display: mod_disp,
                        created_display: format_sys_time(meta.as_ref().and_then(|m| m.created().ok())).1,
                        cloud: None,
                        cloud_placeholder: false,
                        tag: None,
                        drive_used_ratio: None,
                    });
                }
            }
        }
        if !covered && let Some(within) = within_dir {
            let within_s = within.to_string_lossy();
            if !within_s.to_ascii_lowercase().starts_with("shell:") && within.is_dir() {
                let walk_rows = fallback_walk_search(within, q_trimmed, 250, 8000);
                let mut seen: std::collections::HashSet<String> = rows
                    .iter()
                    .map(|r| r.full_path.to_string_lossy().to_ascii_lowercase())
                    .collect();
                for wr in walk_rows {
                    let k = wr.full_path.to_string_lossy().to_ascii_lowercase();
                    if seen.insert(k) {
                        rows.push(wr);
                    }
                }
                warming_hint = false;
            }
        }
        (rows, warming_hint)
    }

    fn is_reparse(meta: &std::fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    }

    fn choose_destination(
        dest_dir: &Path,
        file_name: &std::ffi::OsStr,
        collision: Collision,
        mut occupied: impl FnMut(&Path) -> std::io::Result<bool>,
    ) -> Result<Option<PathBuf>, String> {
        let candidate = dest_dir.join(file_name);
        if !occupied(&candidate).map_err(|e| e.to_string())? {
            return Ok(Some(candidate));
        }
        match collision {
            Collision::Fail => Err("目标已存在，未覆盖".to_string()),
            Collision::Skip => Ok(None),
            Collision::KeepBoth => {
                let path = Path::new(file_name);
                for n in 2..=9999u32 {
                    let mut name = path.file_stem().unwrap_or(file_name).to_os_string();
                    name.push(format!(" ({n})"));
                    if let Some(ext) = path.extension() {
                        name.push(".");
                        name.push(ext);
                    }
                    let alt = dest_dir.join(name);
                    if !occupied(&alt).map_err(|e| e.to_string())? {
                        return Ok(Some(alt));
                    }
                }
                Err("没有可用的同名副本编号，未覆盖目标".to_string())
            }
        }
    }

    fn resolve_dest_collision(dest_dir: &Path, file_name: &std::ffi::OsStr, collision: Collision) -> Result<Option<PathBuf>, String> {
        choose_destination(dest_dir, file_name, collision, |path| match std::fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        })
    }

    fn check_transfer(source: &Path, destination: &Path, directory: bool, move_item: bool, device: bool) -> Result<(), String> {
        if device && (directory || move_item) {
            return Err("此设备仅支持复制单个文件，无法保证目录层级和移动恢复，已保留源项目".into());
        }
        if directory && destination.starts_with(source) {
            return Err("不能将文件夹复制或移动到自身或子文件夹".into());
        }
        Ok(())
    }

    fn wait_transfer(cancel: &Flag, pause: &Flag) -> Result<(), String> {
        use std::sync::atomic::Ordering::Acquire;
        while pause.load(Acquire) && !cancel.load(Acquire) {
            std::thread::sleep(Duration::from_millis(40));
        }
        if cancel.load(Acquire) { Err("操作已取消".into()) } else { Ok(()) }
    }

    fn journaled_move(
        browser: &Browser,
        src: &Path,
        dest: &Path,
        collision: Collision,
        control: &TransferFlags,
        base: &mut u64,
        bytes_done: &std::sync::atomic::AtomicU64,
    ) -> Result<Option<(PathBuf, Result<i64, Error>, bool)>, String> {
        use std::sync::atomic::Ordering::{Acquire, Relaxed};
        let friendly = |e| friendly_error(&e);
        let source = browser.resolve_file_target(src.to_owned()).and_then(wait_result).map_err(friendly)?;
        let folder = browser.resolve_location(Locator::Path(dest.to_owned())).and_then(wait_result).map_err(friendly)?;
        let name = src.file_name().ok_or("源名称无效")?.to_owned();
        wait_transfer(&control.cancel, &control.pause)?;
        let batch = browser.file_batch_with_journal(
            vec![FileAction::Move { source, folder, name }], collision, undo_journal_path(),
        ).map_err(friendly)?;
        let result = loop {
            if control.cancel.load(Acquire) {
                batch.request.cancel();
            }
            batch.set_paused(control.pause.load(Acquire));
            bytes_done.store(base.saturating_add(batch.progress().1), Relaxed);
            if let Some(mut results) = batch.request.wait(Duration::from_millis(40)).map_err(friendly)? {
                break results.pop().ok_or("移动没有返回结果，请检查源和目标")?;
            }
        };
        *base = base.saturating_add(batch.progress().1);
        bytes_done.store(*base, Relaxed);
        match result {
            ItemResult::Done { output: Some(path), undo, recovery_id, .. } => {
                Ok(Some((path, persist_undo(browser, undo, recovery_id), recovery_id.is_none())))
            }
            ItemResult::Skipped => Ok(None),
            ItemResult::Failed(e) => Err(friendly_error(&e)),
            _ => Err("移动未完成，请检查源和目标".into()),
        }
    }

    static PART_FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    static TRANSFER_JOB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    fn is_shell_or_mtp_dest(path: &Path) -> bool {
        let s = path.to_string_lossy().to_ascii_lowercase();
        s.starts_with("shell:") || s.starts_with("::{") || s.starts_with("\\\\?\\usb#")
    }

    fn is_usb_disconnect_win32_code(code: u32) -> bool {
        matches!(
            code,
            20 | 21 | 29 | 30 | 31 | 1110 | 1167
        ) // BAD_UNIT, NOT_READY, WRITE_FAULT, READ_FAULT, GEN_FAILURE, MEDIA_CHANGED, DEVICE_NOT_CONNECTED
    }

    fn format_io_error_with_disconnect(action: &str, path: &Path, err: &windows::core::Error) -> String {
        let win32 = (err.code().0 as u32) & 0xFFFF;
        if is_usb_disconnect_win32_code(win32) {
            "设备已断开，已清理未完成暂存文件并保留源文件".to_string()
        } else {
            format!("{action} {}：{err}", path.display())
        }
    }

    /// Writes a local file into an MTP / Shell Namespace destination via `SHCreateItemFromParsingName`
    /// -> `BHID_Storage` (`IStorage::CreateStream`) in 4 MiB chunks with unified byte accounting,
    /// pause, and instant cancellation.
    fn copy_local_to_shell_sink(
        src: &Path,
        parent_parsing: &str,
        sanitized_name: &str,
        base_bytes: &mut u64,
        bytes_done: &Arc<std::sync::atomic::AtomicU64>,
        cancel_flag: &Arc<std::sync::atomic::AtomicBool>,
        pause_flag: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, StructuredStorage::IStorage, COINIT_APARTMENTTHREADED,
            STGM_SHARE_EXCLUSIVE, STGM_WRITE,
        };
        use windows::Win32::UI::Shell::{BHID_Storage, IShellItem, SHCreateItemFromParsingName};

        struct ComGuard;
        impl Drop for ComGuard {
            fn drop(&mut self) {
                unsafe { CoUninitialize(); }
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| e.to_string())?;
        }
        let _com = ComGuard;

        let parent_w: Vec<u16> = parent_parsing.encode_utf16().chain(Some(0)).collect();
        let folder_item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(parent_w.as_ptr()), None) }
            .map_err(|e| format!("无法访问目标设备路径 {parent_parsing}：{e}"))?;
        let storage: IStorage = unsafe { folder_item.BindToHandler(None, &BHID_Storage) }
            .map_err(|e| format!("目标设备不支持流式写入（请检查手机已切换为「文件传输 / MTP」模式）：{e}"))?;

        let name_w: Vec<u16> = sanitized_name.encode_utf16().chain(Some(0)).collect();
        let stream = unsafe {
            storage.CreateStream(
                PCWSTR(name_w.as_ptr()),
                STGM_WRITE | STGM_SHARE_EXCLUSIVE,
                0,
                0,
            )
        }
        .map_err(|e| format!("目标设备拒绝创建文件 {sanitized_name}（可能容量不足或只读）：{e}"))?;

        let mut reader = std::fs::File::open(src)
            .map_err(|e| format!("无法打开源文件 {}：{e}", src.display()))?;
        let expected_len = reader.metadata().map(|m| m.len()).unwrap_or(0);
        let mut buf = vec![0u8; 4 * 1024 * 1024];
        let mut written_total: u64 = 0;

        loop {
            while pause_flag.load(std::sync::atomic::Ordering::Acquire)
                && !cancel_flag.load(std::sync::atomic::Ordering::Acquire)
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
                let _ = unsafe { storage.DestroyElement(PCWSTR(name_w.as_ptr())) };
                return Err("已取消".to_string());
            }
            use std::io::Read;
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("读取源文件失败 {}：{e}", src.display()))?;
            if n == 0 {
                break;
            }
            let mut offset = 0usize;
            while offset < n {
                let mut cb_written: u32 = 0;
                let hr = unsafe {
                    stream.Write(
                        buf[offset..n].as_ptr().cast(),
                        (n - offset) as u32,
                        Some(&mut cb_written),
                    )
                };
                if hr.is_err() || cb_written == 0 {
                    let _ = unsafe { storage.DestroyElement(PCWSTR(name_w.as_ptr())) };
                    return Err("设备已断开或写入失败，已保留源文件".to_string());
                }
                offset += cb_written as usize;
                written_total = written_total.saturating_add(cb_written as u64);
                bytes_done.store(
                    base_bytes.saturating_add(written_total),
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
        }
        if written_total != expected_len {
            let _ = unsafe { storage.DestroyElement(PCWSTR(name_w.as_ptr())) };
            return Err(format!("设备写入长度校验失败（源 {expected_len} B，实际 {written_total} B）"));
        }
        let _ = src.as_os_str().encode_wide().next();
        *base_bytes = base_bytes.saturating_add(expected_len);
        bytes_done.store(*base_bytes, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    // 分块写入暂存文件并拒绝覆盖既有目标。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    struct TargetStamp {
        volume: u32,
        id: (u32, u32),
        size: (u32, u32),
        written: (u32, u32),
    }

    fn locked_target(path: &Path) -> Option<(std::fs::File, TargetStamp)> {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
        let file = std::fs::OpenOptions::new().read(true)
            .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path).ok()?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.ok()?;
        let excluded = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_READONLY
            | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_SYSTEM;
        if info.dwFileAttributes & excluded.0 != 0 || info.nNumberOfLinks != 1 {
            return None;
        }
        Some((file, TargetStamp::from_info(info)))
    }

    impl TargetStamp {
        fn from_info(info: windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION) -> Self {
            Self {
                volume: info.dwVolumeSerialNumber,
                id: (info.nFileIndexHigh, info.nFileIndexLow),
                size: (info.nFileSizeHigh, info.nFileSizeLow),
                written: (info.ftLastWriteTime.dwHighDateTime, info.ftLastWriteTime.dwLowDateTime),
            }
        }
    }

    // 通过已锁定的文件句柄移动旧内容，拒绝替换并发创建的目标。
    fn rename_locked(file: &std::fs::File, target: &Path) -> windows::core::Result<()> {
        use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
        use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
        let wide: Vec<u16> = target.as_os_str().encode_wide().collect();
        let len = std::mem::size_of::<FILE_RENAME_INFO>() + wide.len() * 2;
        let mut buf = vec![0u64; len.div_ceil(8)];
        let ptr = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        unsafe {
            (*ptr).FileNameLength = (wide.len() * 2) as u32;
            std::ptr::copy_nonoverlapping(wide.as_ptr(), std::ptr::addr_of_mut!((*ptr).FileName).cast::<u16>(), wide.len());
            SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileRenameInfo, ptr.cast(), len as u32)
        }
    }

    enum ReplacementMode { Copy, Move }

    fn publish_replacement(dst: &Path, expected: TargetStamp, backup: &Path,
        journal: Option<(&Path, &std::fs::File, ReplacementMode)>,
        publish: impl FnOnce() -> windows::core::Result<()>) -> Result<(), String> {
        let (file, stamp) = locked_target(dst).ok_or("原文件已变化或正被占用，已停止替换")?;
        if stamp != expected {
            return Err("原文件在确认期间已变化，已停止替换".into());
        }
        publish_locked_replacement(dst, expected, backup, file, journal, publish)
    }

    fn publish_locked_replacement(dst: &Path, expected: TargetStamp, backup: &Path, file: std::fs::File,
        journal: Option<(&Path, &std::fs::File, ReplacementMode)>,
        publish: impl FnOnce() -> windows::core::Result<()>) -> Result<(), String> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        let receipt = if let Some((dir, stage, mode)) = journal {
            if matches!(mode, ReplacementMode::Copy) {
                conflicts::preserve_target_security(&file, stage)?;
            }
            Some(conflicts::prepare(dir, dst, backup, expected, stage)?)
        } else { None };
        let rollback_log = || {
            if let Some(log) = &receipt {
                let _ = discard_stage(HANDLE(log.as_raw_handle()));
            }
        };
        if rename_locked(&file, backup).is_err() {
            rollback_log();
            return Err("无法保留旧文件，已停止替换".into());
        }
        if publish().is_err() {
            return Err(if rename_locked(&file, dst).is_ok() {
                rollback_log();
                "提交失败，已还原旧文件".to_owned()
            } else {
                format!("提交失败，旧文件保留在 {}", backup.display())
            });
        }
        Ok(())
    }

    #[derive(Clone, Copy)]
    struct CopyPair {
        source: TargetStamp,
        target: TargetStamp,
    }

    fn can_replace_copy(src: &Path, dst: &Path, is_move: bool) -> Option<CopyPair> {
        if is_move || !conflicts::local_disk(dst) {
            return None;
        }
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle}};
        let meta = std::fs::symlink_metadata(src).ok()?;
        if !meta.is_file() || is_reparse(&meta) {
            return None;
        }
        let source = std::fs::File::open(src).ok()?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(source.as_raw_handle()), &mut info) }.ok()?;
        let (_, target) = locked_target(dst)?;
        let id = (info.nFileIndexHigh, info.nFileIndexLow);
        if id == (0, 0) || target.id == (0, 0)
            || (info.dwVolumeSerialNumber == target.volume && id == target.id) {
            return None;
        }
        Some(CopyPair { source: TargetStamp::from_info(info), target })
    }

    #[test]
    fn conflict_hard_link_alias_is_never_replaced() {
        let root = std::env::temp_dir().join(format!("luma-conflict-link-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        let src = root.join("source.bin");
        let dest = root.join("alias.bin");
        let other = root.join("other.bin");
        std::fs::write(&src, b"same").unwrap();
        std::fs::write(&other, b"other").unwrap();
        std::fs::hard_link(&src, &dest).unwrap();
        assert!(can_replace_copy(&src, &dest, false).is_none());
        assert!(can_replace_copy(&other, &dest, false).is_none());
        assert!(locked_target(&dest).is_none());
    }

    #[test]
    fn conflict_backup_and_concurrent_target_are_preserved() {
        let root = std::env::temp_dir().join(format!("luma-conflict-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        let dest = root.join("file.txt");
        let source = root.join("stage.txt");
        let backup = root.join("file backup.txt");
        std::fs::write(&source, b"new").unwrap();
        std::fs::write(&dest, b"old").unwrap();
        assert!(can_replace_copy(&source, &dest, true).is_none());
        assert!(can_replace_copy(&dest, &dest, false).is_none());
        let stamp = locked_target(&dest).unwrap().1;
        std::fs::write(&dest, b"concurrent").unwrap();
        assert!(publish_replacement(&dest, stamp, &backup, None, || panic!("目标变化后不应继续发布")).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"concurrent");
        let stamp = locked_target(&dest).unwrap().1;
        assert!(publish_replacement(&dest, stamp, &backup, None, || Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"concurrent");
        let (stage, _) = locked_target(&source).unwrap();
        publish_replacement(&dest, stamp, &backup, None, || rename_locked(&stage, &dest)).unwrap();
        drop(stage);
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert_eq!(std::fs::read(&backup).unwrap(), b"concurrent");
    }

    fn named_streams(path: &Path, handle: windows::Win32::Foundation::HANDLE) -> Result<Vec<(OsString, u64)>, String> {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::{Foundation::ERROR_HANDLE_EOF, Storage::FileSystem::*, System::SystemServices::FILE_NAMED_STREAMS};
        let mut entry = WIN32_FIND_STREAM_DATA::default();
        let source = windows::core::HSTRING::from(path.as_os_str());
        let search = match unsafe { FindFirstStreamW(&source, FindStreamInfoStandard, (&raw mut entry).cast(), None) } {
            Ok(value) => value,
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(Vec::new()),
            Err(e) => {
                let mut flags = 0;
                if unsafe { GetVolumeInformationByHandleW(handle, None, None, None, Some(&mut flags), None) }.is_ok()
                    && flags & FILE_NAMED_STREAMS == 0 {
                    return Ok(Vec::new());
                }
                return Err(format!("无法枚举备用数据流：{e}"));
            }
        };
        let mut streams = Vec::new();
        let result = loop {
            let n = entry.cStreamName.iter().position(|v| *v == 0).unwrap_or(entry.cStreamName.len());
            let name = OsString::from_wide(&entry.cStreamName[..n]);
            if name != "::$DATA" {
                if entry.StreamSize < 0 || entry.cStreamName[..n].iter().any(|v| matches!(*v, 47 | 92)) {
                    break Err("无效的数据流记录".to_string());
                }
                streams.push((name, entry.StreamSize as u64));
            }
            if let Err(e) = unsafe { FindNextStreamW(search, (&raw mut entry).cast()) } {
                break if e.code() == ERROR_HANDLE_EOF.to_hresult() { Ok(()) }
                    else { Err(format!("读取备用数据流失败：{e}")) };
            }
        };
        unsafe { let _ = FindClose(search); }
        result?;
        streams.sort_unstable();
        Ok(streams)
    }

    // 仅清理已持有句柄的临时文件，禁止按路径重新定位后删除。
    fn discard_stage(handle: windows::Win32::Foundation::HANDLE) -> bool {
        use windows::Win32::Storage::FileSystem::*;
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_INFO_EX_FLAGS(FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0),
        };
        let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(handle, FileDispositionInfoEx, (&raw const info).cast(), std::mem::size_of_val(&info) as u32).is_ok()
            || SetFileInformationByHandle(handle, FileDispositionInfo, (&raw const plain).cast(), std::mem::size_of_val(&plain) as u32).is_ok()
        }
    }

    #[test]
    fn copy_preserves_ads_times_attributes_and_rejects_conflict() {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY};
        let root = std::env::temp_dir().join(format!("luma-streams-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        let src = root.join("原件.txt");
        let dst = root.join("目标.txt");
        let input = std::fs::OpenOptions::new().write(true).create_new(true).attributes(FILE_ATTRIBUTE_HIDDEN.0).open(&src).unwrap();
        std::io::Write::write_all(&mut &input, b"primary").unwrap();
        std::fs::write(root.join("原件.txt:TestData"), b"stream contents").unwrap();
        let written = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        input.set_modified(written).unwrap();
        let mut perms = input.metadata().unwrap().permissions();
        perms.set_readonly(true);
        input.set_permissions(perms).unwrap();
        drop(input);
        let copy = || copy_single_file_cancellable(&open_copy_source(&src).unwrap(), None, &src, &dst, Collision::Fail,
            &mut 0, &Arc::default(), &Arc::default(), &Arc::default());
        copy().unwrap();
        let out = std::fs::metadata(&dst).unwrap();
        assert_eq!(out.modified().unwrap(), written);
        assert_eq!(out.creation_time(), std::fs::metadata(&src).unwrap().creation_time());
        assert_ne!(out.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0, 0);
        assert_ne!(out.file_attributes() & FILE_ATTRIBUTE_READONLY.0, 0);
        assert_eq!(std::fs::read(&dst).unwrap(), b"primary");
        assert_eq!(std::fs::read(root.join("目标.txt:TestData")).unwrap(), b"stream contents");
        assert!(copy().is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"primary");
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 2);
    }

    fn verify_named_stream(
        mut source: impl std::io::Read + std::io::Seek,
        mut target: impl std::io::Read + std::io::Seek,
        cancel: &Flag,
        pause: &Flag,
    ) -> Result<(), String> {
        source.rewind().and_then(|_| target.rewind()).map_err(|e| format!("无法复核备用数据流：{e}"))?;
        let mut buffers = vec![0u8; 128 * 1024];
        let (left, right) = buffers.split_at_mut(64 * 1024);
        loop {
            wait_transfer(cancel, pause)?;
            let n = source.read(left).map_err(|e| format!("复读源数据流失败：{e}"))?;
            if n == 0 {
                let more = target.read(&mut right[..1]).map_err(|e| e.to_string())?;
                return if more == 0 { Ok(()) } else { Err("目标备用数据流长度不符".into()) };
            }
            target.read_exact(&mut right[..n]).map_err(|e| format!("复读目标数据流失败：{e}"))?;
            if left[..n] != right[..n] {
                return Err("备用数据流内容不一致，未提交".into());
            }
        }
    }

    #[test]
    fn stream_readback_detects_same_size_changes_and_cancellation() {
        use std::io::Cursor;
        let source = vec![1u8; 65539];
        let cancel = Flag::default();
        let pause = Flag::default();
        let verify = |data: &[u8]| verify_named_stream(Cursor::new(&source), Cursor::new(data), &cancel, &pause);
        assert!(verify(&source).is_ok());
        let mut different = source.clone();
        different[65536] = 2;
        assert!(verify(&different).is_err());
        assert!(verify(&source[..65535]).is_err());
        cancel.store(true, std::sync::atomic::Ordering::Release);
        assert!(verify(&source).is_err());
    }

    mod storage { include!("storage_layout.rs"); }

    fn open_copy_source(src: &Path) -> std::io::Result<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::*;
        std::fs::OpenOptions::new().read(true)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags((FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(src)
    }

    // 仅限发布前的目标端写入错误。身份校验、提交或清理失败一律停止。
    #[derive(Debug)]
    struct CopyFailure {
        message: String,
        retry: Option<i32>,
    }

    impl From<String> for CopyFailure {
        fn from(message: String) -> Self {
            Self { message, retry: None }
        }
    }

    impl From<&str> for CopyFailure {
        fn from(message: &str) -> Self { message.to_owned().into() }
    }

    impl CopyFailure {
        fn write(stage: &'static str, error: std::io::Error) -> Self {
            let code = error.raw_os_error();
            tracing::debug!(target: "luma_files::conflict", stage, ?code, "stage_write_failed");
            Self {
                message: format!("{stage}：{error}"),
                retry: code.filter(|n| matches!(n, 5 | 19 | 32 | 33 | 39 | 112)),
            }
        }
    }

    fn copy_single_file_cancellable(
        source: &std::fs::File,
        replacement: Option<(CopyPair, &Path, &Path)>,
        src: &Path,
        dst: &Path,
        collision: Collision,
        base_bytes: &mut u64,
        bytes_done: &Arc<std::sync::atomic::AtomicU64>,
        cancel_flag: &Arc<std::sync::atomic::AtomicBool>,
        pause_flag: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), CopyFailure> {
        use std::io::{Read, Write};
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows::Win32::{Foundation::{HANDLE, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS}, Storage::FileSystem::*};

        wait_transfer(cancel_flag, pause_flag)?;
        let src_handle = HANDLE(source.as_raw_handle());
        // 复核已经打开的源句柄，后续读取始终使用同一对象。
        if let Some((pair, _, _)) = replacement {
            let mut observed = BY_HANDLE_FILE_INFORMATION::default();
            unsafe { GetFileInformationByHandle(src_handle, &mut observed) }
                .map_err(|e| format!("无法核对源文件，已停止替换：{e}"))?;
            if TargetStamp::from_info(observed) != pair.source {
                tracing::warn!(target:"luma_files::replacement", "源文件在确认期间变化");
                return Err("源文件在确认期间已变化，未覆盖目标。请重新选择文件。".into());
            }
        }
        let mut info = FILE_BASIC_INFO::default();
        unsafe {
            GetFileInformationByHandleEx(src_handle, FileBasicInfo, (&raw mut info).cast(), std::mem::size_of_val(&info) as u32)
        }.map_err(|e| format_io_error_with_disconnect("读取源属性失败", src, &e))?;
        if info.FileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_DIRECTORY).0 != 0 {
            return Err("源文件需要专用复制方式，已保留原件".into());
        }
        let expected_len = source.metadata().map_err(|e| e.to_string())?.len();
        let streams = named_streams(src, src_handle)?;
        use std::os::windows::fs::MetadataExt;
        let old_attrs = if replacement.is_some() {
            std::fs::symlink_metadata(dst).map_err(|e|format!("无法核对目标存储属性：{e}"))?.file_attributes()
        } else { 0 };
        let layout = storage::choose(info.FileAttributes, old_attrs)?;
        let source_sparse = info.FileAttributes & FILE_ATTRIBUTE_SPARSE_FILE.0 != 0;
        tracing::debug!(target:"luma_files::replacement", ?layout, replace=replacement.is_some(), "准备暂存文件");
        let seq = PART_FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let staging_path = dst.with_file_name(format!(".luma-part.{}.{}", std::process::id(), seq));
        let stage = std::fs::OpenOptions::new().write(true).create_new(true)
            .access_mode((FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE).0
                | if layout != storage::Layout::Ordinary { FILE_READ_DATA.0 } else { 0 }
                | if replacement.is_some() { (READ_CONTROL | WRITE_DAC | WRITE_OWNER).0 } else { 0 })
            .attributes(FILE_ATTRIBUTE_HIDDEN.0).share_mode(FILE_SHARE_NONE.0)
            .open(&staging_path).map_err(|e| CopyFailure::write("无法创建暂存文件", e))?;
        let stage_handle = HANDLE(stage.as_raw_handle());
        let mut buf = vec![0u8; 4 * 1024 * 1024];
        let mut copy_stream = |mut from: &std::fs::File, mut to: &std::fs::File, length: u64, primary: bool| -> Result<(), CopyFailure> {
            if primary && source_sparse {
                return storage::copy_sparse(from, to, length, &mut buf, |n| {
                    wait_transfer(cancel_flag, pause_flag)?;
                    bytes_done.store(base_bytes.saturating_add(n), std::sync::atomic::Ordering::Relaxed);
                    Ok(())
                });
            }
            let mut written = 0u64;
            loop {
                wait_transfer(cancel_flag, pause_flag)?;
                let n = from.read(&mut buf).map_err(|e| format!("读取数据流失败：{e}"))?;
                if n == 0 { break; }
                to.write_all(&buf[..n]).map_err(|e| CopyFailure::write("写入数据流失败", e))?;
                written = written.saturating_add(n as u64);
                if primary {
                    bytes_done.store(base_bytes.saturating_add(written), std::sync::atomic::Ordering::Relaxed);
                }
            }
            to.sync_all().map_err(|e| CopyFailure::write("刷新数据流失败", e))?;
            if written != length || to.metadata().map_err(|e| e.to_string())?.len() != length {
                return Err("数据流长度校验失败".into());
            }
            Ok(())
        };

        let result = (|| -> Result<(), CopyFailure> {
            storage::apply(&stage, layout)?;
            copy_stream(source, &stage, expected_len, true)?;
            let mut copy_ads = |path: &Path, name: &OsString, len: u64| -> Result<(), CopyFailure> {
                let mut src_path = path.as_os_str().to_owned();
                src_path.push(name);
                let mut dst_path = staging_path.as_os_str().to_owned();
                dst_path.push(name);
                let from = std::fs::OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0)
                    .open(src_path).map_err(|e| format!("无法读取备用数据流：{e}"))?;
                let to = std::fs::OpenOptions::new().read(true).write(true).create_new(true)
                    .share_mode(FILE_SHARE_DELETE.0)
                    .open(dst_path).map_err(|e| CopyFailure::write("无法保留备用数据流，已停止复制", e))?;
                copy_stream(&from, &to, len, false)?;
                verify_named_stream(&from, &to, cancel_flag, pause_flag).map_err(Into::into)
            };
            for (name, len) in &streams {
                copy_ads(src, name, *len)?;
            }
            let mut held_target = None;
            if let Some((expected, _, _)) = replacement {
                let (old, stamp) = locked_target(dst).ok_or("无法核对目标数据流，已停止替换")?;
                if stamp != expected.target { return Err("目标已变化，已停止替换".into()); }
                let handle = HANDLE(old.as_raw_handle());
                let current = old.metadata().map_err(|e|e.to_string())?.file_attributes();
                if storage::choose(current, 0)? != storage::choose(old_attrs, 0)? {
                    return Err("目标存储属性已改变，已停止替换".into());
                }
                let previous = named_streams(dst, handle)?;
                for (name, len) in &previous {
                    if !streams.iter().any(|(s, _)| s.eq_ignore_ascii_case(name)) {
                        copy_ads(dst, name, *len)?;
                    }
                }
                if named_streams(dst, handle)? != previous {
                    return Err("目标备用数据流已变化，已停止替换".into());
                }
                held_target = Some(old);
            }
            if named_streams(src, src_handle)? != streams {
                return Err("源文件数据流在复制期间发生变化".into());
            }
            info.ChangeTime = 0;
            info.FileAttributes &= (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_ARCHIVE
                | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED).0;
            if info.FileAttributes == 0 { info.FileAttributes = FILE_ATTRIBUTE_NORMAL.0; }
            unsafe {
                SetFileInformationByHandle(stage_handle, FileBasicInfo, (&raw const info).cast(), std::mem::size_of_val(&info) as u32)
            }.map_err(|e| format_io_error_with_disconnect("复制时间和属性失败", dst, &e))?;
            stage.sync_all().map_err(|e| CopyFailure::write("刷新暂存文件失败", e))?;
            storage::verify(&stage, layout)?;
            if let Some((stamp, backup, journal)) = replacement {
                wait_transfer(cancel_flag, pause_flag)?;
                return publish_locked_replacement(dst, stamp.target, backup, held_target.take().ok_or("目标未锁定")?, Some((journal, &stage, ReplacementMode::Copy)), || rename_locked(&stage, dst)).map_err(Into::into);
            }
            let mut next = dst.to_owned();
            for _ in 0..64 {
                wait_transfer(cancel_flag, pause_flag)?;
                match rename_locked(&stage, &next) {
                    Ok(()) => return Ok(()),
                    Err(e) if matches!(collision, Collision::KeepBoth)
                        && [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS].iter().any(|err| err.to_hresult() == e.code()) =>
                    {
                        next = resolve_dest_collision(
                            dst.parent().ok_or("缺少目标文件夹")?,
                            dst.file_name().ok_or("目标名称无效")?,
                            collision,
                        )?.ok_or("目标已存在")?;
                    }
                    Err(e) => return Err(format_io_error_with_disconnect("提交目标文件失败", &next, &e).into()),
                }
            }
            Err("并发写入冲突，请重试，已有目标未被覆盖".into())
        })();
        if let Err(e) = result {
            bytes_done.store(*base_bytes, std::sync::atomic::Ordering::Relaxed);
            if !discard_stage(stage_handle) {
                return Err(format!("{}，暂存文件未清理：{}", e.message, staging_path.display()).into());
            }
            drop(stage);
            if e.retry.is_some() && !matches!(std::fs::symlink_metadata(&staging_path),
                Err(ref error) if error.kind() == std::io::ErrorKind::NotFound)
            {
                return Err(format!("{}，无法确认暂存文件已清理，已停止复制", e.message).into());
            }
            return Err(e);
        }
        *base_bytes = base_bytes.saturating_add(expected_len);
        bytes_done.store(*base_bytes, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    #[cfg(test)]
    mod transfer_regressions {
        use super::*;
        use std::sync::atomic::Ordering::SeqCst;

        #[test]
        fn later_tasks_preserve_pause_and_cannot_clear_a_cancelled_generation() {
            let mut group = TransferFlags::default();
            let first = group.next_job(0);
            first.pause.store(true, SeqCst);
            let second = group.next_job(1);
            assert!(second.pause.load(SeqCst));
            group.cancel_all();
            let third = group.next_job(2);
            for old in [first, second] {
                assert!(old.cancel.load(SeqCst));
                assert!(!old.pause.load(SeqCst));
                assert!(wait_transfer(&old.cancel, &old.pause).is_err());
            }
            assert!(wait_transfer(&third.cancel, &third.pause).is_ok());
        }

        #[test]
        fn redo_validates_identity_conflicts_and_new_history() {
            let root = std::env::temp_dir().join(format!("luma-redo-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir(&root).unwrap();
            let a = root.join("a.txt");
            let b = root.join("b.txt");
            let db = root.join("history.db");
            std::fs::write(&a, b"original").unwrap();
            let browser = Browser::start().unwrap();
            let source = wait_result(browser.resolve_file_target(a.clone()).unwrap()).unwrap();
            let op = FileAction::Rename { source, name: "b.txt".into() };
            let batch = browser.file_batch(vec![op], Collision::Fail).unwrap();
            let Some(ItemResult::Done { undo: Some(undo), .. }) = wait_result(batch.request).unwrap().pop() else { panic!() };
            let id = wait_result(browser.save_undo(db.clone(), undo).unwrap()).unwrap();
            let ItemResult::Done { undo: Some(inverse), .. } = wait_result(browser.apply_saved_undo(db, id).unwrap()).unwrap() else { panic!() };
            let action = inverse.into_action();
            std::fs::write(&b, b"occupied").unwrap();
            assert!(replay_move(&browser, action.clone()).is_err());
            assert_eq!(std::fs::read(&b).unwrap(), b"occupied");
            std::fs::rename(&b, root.join("other")).unwrap();
            let ItemResult::Done { undo: Some(back), .. } = replay_move(&browser, action).unwrap() else { panic!() };
            assert_eq!(std::fs::read(&b).unwrap(), b"original");
            std::fs::rename(&b, root.join("old")).unwrap();
            std::fs::write(&b, b"new").unwrap();
            let stale = back.into_action();
            assert!(replay_move(&browser, stale.clone()).is_err());
            assert!(!a.exists());
            let mut stack = UndoStack::default();
            stack.redo.push((session::Redo::Move(stale), "test".into()));
            stack.record(Some((1, "new".into())));
            assert!(stack.redo.is_empty());
        }

        #[test]
        fn failed_receipt_or_recycle_blocks_older_undo_in_that_window() {
            let mut first = UndoStack::default();
            let mut second = UndoStack::default();
            first.record(Some((7, "移动 A".into())));
            second.record(Some((8, "移动 B".into())));
            assert_eq!(first.latest().unwrap().0, 7);
            first.record(None);
            assert!(first.latest().is_none());
            second.record(Some((9, "重命名 C".into())));
            assert_eq!(second.latest().unwrap().0, 9);
            assert!(first.latest().is_none());
        }

        #[test]
        #[ignore = "需要两个不同卷的专用测试目录"]
        fn host_move_reopen_undo_and_parallel_keep_both() {
            let source_root = PathBuf::from(std::env::var_os("KEY_SHELL_TEST_SOURCE").unwrap());
            let dest_root = PathBuf::from(std::env::var_os("KEY_SHELL_TEST_SECOND_VOLUME").unwrap());
            let profile = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
            assert!(source_root.is_absolute() && dest_root.is_absolute());
            assert_ne!(crate::engine_worker::extract_drive_letter(&source_root), crate::engine_worker::extract_drive_letter(&dest_root));
            assert!(profile.starts_with(&source_root));
            let id = format!("move-probe-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
            let src = source_root.join(&id);
            let to = dest_root.join(&id);
            std::fs::create_dir(&src).unwrap();
            std::fs::create_dir(&to).unwrap();
            let browser = Browser::start().unwrap();
            for directory in [true, false] {
                let name = if directory { "tree" } else { "single.txt" };
                let item = src.join(name);
                if directory { std::fs::create_dir(&item).unwrap(); }
                let file = |p: &Path| if directory { p.join("a.txt") } else { p.to_owned() };
                std::fs::write(file(&item), b"original").unwrap();
                let (out, ack, _) = journaled_move(&browser, &item, &to, Collision::KeepBoth,
                    &TransferFlags::default(), &mut 0, &std::sync::atomic::AtomicU64::new(0)).unwrap().unwrap();
                let receipt = ack.unwrap();
                assert!(!item.exists());
                assert_eq!(std::fs::read(file(&out)).unwrap(), b"original");
                std::fs::write(file(&out), b"after-edit").unwrap();
                let again = Browser::start().unwrap();
                let result = wait_result(again.apply_saved_undo(undo_journal_path(), receipt).unwrap()).unwrap();
                let ItemResult::Done { retained_source: Some(parked), .. } = result else { panic!("撤销缺少暂存路径") };
                assert_eq!(std::fs::read(file(&item)).unwrap(), b"original");
                assert_eq!(std::fs::read(file(&parked)).unwrap(), b"after-edit");
                assert!(!out.exists());
                println!("cross_volume name={name} restored=true parked_edit=true");
            }
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|pool| {
                for n in [1u8, 2] {
                    let from = src.join(format!("input-{n}"));
                    std::fs::write(&from, vec![n; 65536]).unwrap();
                    let dest = to.join("parallel.bin");
                    let ready = &barrier;
                    pool.spawn(move || {
                        ready.wait();
                        copy_single_file_cancellable(&open_copy_source(&from).unwrap(), None, &from, &dest, Collision::KeepBoth,
                            &mut 0, &Arc::default(), &Arc::default(), &Arc::default()).unwrap();
                    });
                }
            });
            let mut data = ["parallel.bin", "parallel (2).bin"].map(|f| std::fs::read(to.join(f)).unwrap());
            data.sort();
            assert_eq!(data, [vec![1; 65536], vec![2; 65536]]);
            println!("parallel_keep_both verified=2");
        }

        #[test]
        fn keep_both_reselects_on_conflict_or_returns_exhaustion() {
            let dir = Path::new(r"D:\review");
            let name = std::ffi::OsStr::new("a.txt");
            let first = choose_destination(dir, name, Collision::KeepBoth, |_| Ok(false)).unwrap().unwrap();
            let second = choose_destination(dir, name, Collision::KeepBoth, |p| Ok(p == first)).unwrap().unwrap();
            assert_eq!(second, dir.join("a (2).txt"));
            assert!(choose_destination(dir, name, Collision::KeepBoth, |_| Ok(true)).is_err());
            assert!(choose_destination(dir, name, Collision::Skip, |_| Ok(true)).unwrap().is_none());
        }

        #[test]
        fn rejects_self_descendant_and_incomplete_device_transfers() {
            let src = Path::new(r"D:\review");
            let other = Path::new(r"D:\review2");
            for target in [src.to_owned(), src.join("child")] {
                assert!(check_transfer(src, &target, true, false, false).is_err());
                assert!(check_transfer(src, &target, true, true, false).is_err());
            }
            assert!(check_transfer(src, other, true, false, false).is_ok());
            assert!(check_transfer(src, other, true, false, true).is_err());
            assert!(check_transfer(src, other, false, true, true).is_err());
            assert!(check_transfer(src, other, false, false, true).is_ok());
        }
    }

    fn publish_shared_transfer_ring(
        transfer_agg: &TransferAggMap,
        ring_state: shell_protocol::TransferRingState,
    ) -> u32 {
        let mut total_done = 0u64;
        let mut total_all = 0u64;
        let mut active_cnt = 0u32;
        let mut drives: Vec<char> = Vec::new();
        if let Ok(g) = transfer_agg.lock() {
            active_cnt = g.len() as u32;
            for (done_b, tot_b, drvs) in g.values() {
                total_done = total_done.saturating_add(*done_b);
                total_all = total_all.saturating_add(*tot_b);
                for &d in drvs {
                    if !drives.contains(&d) {
                        drives.push(d);
                    }
                }
            }
        }
        let prog = if ring_state == shell_protocol::TransferRingState::Done {
            1.0
        } else if total_all > 0 {
            (total_done as f64 / total_all as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        shell_protocol::write_shared_transfer_snapshot(&shell_protocol::SharedTransferSnapshot {
            pid: std::process::id(),
            app_exe: "luma-files.exe".to_string(),
            active_count: active_cnt,
            active_drives: drives,
            bytes_done: total_done,
            total_bytes: total_all,
            progress: prog,
            state: ring_state,
            updated_unix_ms: shell_protocol::now_unix_ms(),
        });
        // Wake shell-host immediately so Dock square progress ring animates smoothly from frame 0
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{
                FindWindowW, PostMessageW, RegisterWindowMessageW,
            };
            let msg_w: Vec<u16> = "LumaShell.TransferProgress\0".encode_utf16().collect();
            let msg_id = RegisterWindowMessageW(PCWSTR(msg_w.as_ptr()));
            let cls_w: Vec<u16> = "MyShellDockWindow\0".encode_utf16().collect();
            if msg_id != 0
                && let Ok(dock_hwnd) = FindWindowW(PCWSTR(cls_w.as_ptr()), PCWSTR::null())
                && !dock_hwnd.0.is_null()
            {
                let _ = PostMessageW(Some(dock_hwnd), msg_id, WPARAM(0), LPARAM(0));
            }
        }
        active_cnt
    }

    fn count_tree_items_and_bytes(p: &Path, cancel: &Flag, pause: &Flag) -> (u64, u64) {
        let mut items = 0u64;
        let mut bytes = 0u64;
        let mut stack = vec![p.to_owned()];
        while let Some(entry) = stack.pop() {
            if wait_transfer(cancel, pause).is_err() {
                break;
            }
            items = items.saturating_add(1);
            let Ok(meta) = std::fs::symlink_metadata(&entry) else { continue };
            if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
            } else if meta.is_dir() && !is_reparse(&meta)
                && let Ok(rd) = std::fs::read_dir(&entry)
            {
                for child in rd.flatten() {
                    if wait_transfer(cancel, pause).is_err() {
                        return (items, bytes);
                    }
                    stack.push(child.path());
                }
            }
        }
        (items, bytes)
    }

    fn describe_io_error(e: std::io::Error) -> (String, i32) {
        let code = e.raw_os_error().unwrap_or(0);
        (format!("{e}（错误码 {code}）"), code)
    }

    // 读取删除目标的卷序列号与文件索引，作为执行前身份复核的依据。
    pub(crate) fn capture_delete_identity(path: &Path) -> Result<DeleteIdentity, (String, i32)> {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
            OPEN_EXISTING,
        };
        let wide = HSTRING::from(path.as_os_str());
        let fail = |e: windows::core::Error| {
            let code = (e.code().0 & 0xFFFF) as i32;
            if code == 2 || code == 3 {
                ("目标已不存在".to_string(), code)
            } else {
                (format!("无法访问目标（错误码 {code}）"), code)
            }
        };
        let handle = unsafe {
            CreateFileW(
                &wide,
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
        }
        .map_err(fail)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let queried = unsafe { GetFileInformationByHandle(handle, &mut info) };
        unsafe { let _ = CloseHandle(handle); }
        queried.map_err(fail)?;
        Ok(DeleteIdentity {
            volume: Some(info.dwVolumeSerialNumber),
            index: Some((u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)),
            is_dir: info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
            size: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
            modified: (u64::from(info.ftLastWriteTime.dwHighDateTime) << 32)
                | u64::from(info.ftLastWriteTime.dwLowDateTime),
        })
    }

    fn verify_delete_identity(path: &Path, expected: &DeleteIdentity) -> Result<(), (String, i32)> {
        let actual = capture_delete_identity(path)?;
        if actual.same_object(expected) {
            Ok(())
        } else {
            Err(("目标已被替换或修改，未删除".to_string(), -1))
        }
    }

    fn force_remove_tree(
        root: &Path,
        done_items: &Arc<std::sync::atomic::AtomicU64>,
        bytes_done: &Arc<std::sync::atomic::AtomicU64>,
        cancel_flag: &Flag,
        pause_flag: &Flag,
    ) -> Result<(), (String, i32)> {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
        let mut stack = vec![(root.to_owned(), false)];
        while let Some((path, visited)) = stack.pop() {
            wait_transfer(cancel_flag, pause_flag).map_err(|e| (e, -4))?;
            let meta = std::fs::symlink_metadata(&path).map_err(describe_io_error)?;
            let dir = meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            if dir && !is_reparse(&meta) && !visited {
                stack.push((path.clone(), true));
                for entry in std::fs::read_dir(&path).map_err(describe_io_error)? {
                    wait_transfer(cancel_flag, pause_flag).map_err(|e| (e, -4))?;
                    stack.push((entry.map_err(describe_io_error)?.path(), false));
                }
                continue;
            }
            if dir {
                std::fs::remove_dir(&path).map_err(describe_io_error)?;
            } else {
                std::fs::remove_file(&path).map_err(describe_io_error)?;
                bytes_done.fetch_add(meta.len(), std::sync::atomic::Ordering::Relaxed);
            }
            done_items.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    static RECYCLE_OP_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    struct RecycleOpGuard;
    impl RecycleOpGuard {
        fn try_acquire() -> Option<Self> {
            RECYCLE_OP_BUSY
                .compare_exchange(
                    false,
                    true,
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                )
                .ok()
                .map(|_| Self)
        }
    }
    impl Drop for RecycleOpGuard {
        fn drop(&mut self) {
            RECYCLE_OP_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn is_recycle_bin_path(p: &std::path::Path) -> bool {
        p.to_string_lossy()
            .to_ascii_lowercase()
            .contains("\\$recycle.bin\\")
    }

    const RESTORE_LIMIT: u32 = 999;

    fn restore_candidate(dest: &Path, is_dir: bool, index: u32) -> PathBuf {
        if index == 0 {
            return dest.to_owned();
        }
        let mut name = if is_dir { dest.file_name() } else { dest.file_stem() }.unwrap_or_default().to_os_string();
        name.push(format!(" (已还原 {index})"));
        if !is_dir && let Some(ext) = dest.extension() {
            name.push(".");
            name.push(ext);
        }
        dest.with_file_name(name)
    }

    // 每个候选名直接尝试无替换移动，由文件系统判定并发重名。
    fn restore_without_replace(source: &Path, dest: &Path) -> Result<u32, &'static str> {
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
        use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
        use windows::core::HSTRING;
        let is_dir = std::fs::symlink_metadata(source).map_err(|_| "回收站条目无法访问")?.is_dir();
        let src = HSTRING::from(source.as_os_str());
        for index in 0..=RESTORE_LIMIT {
            let candidate = restore_candidate(dest, is_dir, index);
            let dst = HSTRING::from(candidate.as_os_str());
            match unsafe { MoveFileExW(&src, &dst, MOVE_FILE_FLAGS(0)) } {
                Ok(()) => return Ok(index),
                Err(e) if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS].iter().any(|code| code.to_hresult() == e.code()) => continue,
                Err(_) => return Err("移动失败，请检查权限或原目录"),
            }
        }
        Err("重名已达上限，未覆盖已有项目")
    }

    // 持有原始元数据句柄，移动完成后只清理该记录。
    fn restore_recycle_item(source: &Path) -> Result<(u32, bool), &'static str> {
        restore_checked(source,None)
    }
    fn restore_checked(source:&Path,expected:Option<&Path>)->Result<(u32,bool),&'static str>{
        use std::io::Read;
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
            FILE_SHARE_READ, FileDispositionInfo, SetFileInformationByHandle,
        };
        let name = source.file_name().and_then(|n| n.to_str())
            .filter(|n| n.len() > 2 && (n.starts_with("$R") || n.starts_with("$r")))
            .ok_or("回收站条目名称无效")?;
        let record = source.with_file_name(format!("$I{}", &name[2..]));
        let open=|| std::fs::OpenOptions::new().read(true)
            .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&record);
        let mut opened=open();
        for delay in [15,30,60,120,240] {
            let Err(err)=&opened else{break};
            if !matches!(err.raw_os_error(),Some(32|33)){break}
            tracing::debug!(target:"luma_files::recycle",delay,"metadata_busy");
            std::thread::sleep(std::time::Duration::from_millis(delay));
            opened=open();
        }
        let mut file=opened.map_err(|e|{
            tracing::warn!(target:"luma_files::recycle",code=e.raw_os_error(),"metadata_unavailable");
            match e.raw_os_error(){
                Some(2|3)=>"回收站记录已不存在",
                Some(32|33)=>"回收站记录仍被占用，请稍后重试",
                _=>"无法锁定回收站元数据",
            }
        })?;
        let meta = file.metadata().map_err(|_| "元数据无法读取")?;
        if !meta.is_file() || is_reparse(&meta) || meta.len() > 65564 {
            return Err("元数据格式无效");
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|_| "元数据无法读取")?;
        let (original, _, _) = super::parse_recycle_bin_i_file(&bytes).ok_or("元数据格式无效")?;
        let start = if bytes[0] == 2 { 28 } else { 24 };
        let path_units: Vec<u16> = bytes[start..].chunks_exact(2)
            .map(|u| u16::from_le_bytes([u[0], u[1]])).collect();
        if !path_units.contains(&0)
            || !original.encode_utf16().eq(path_units.iter().copied().take_while(|&ch| ch != 0))
            || (start == 28 && u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize > path_units.len())
        {
            return Err("元数据中的路径不完整");
        }
        let dest = Path::new(&original);
        if expected.is_some_and(|p|p!=dest){return Err("回收站原路径不一致")}
        if !dest.is_absolute() || dest.file_name().is_none()
            || dest.components().next() != source.components().next()
            || dest.components().any(|c| matches!(c, std::path::Component::ParentDir))
            || is_recycle_bin_path(dest)
        {
            return Err("原路径无效");
        }
        std::fs::create_dir_all(dest.parent().ok_or("原目录无效")?).map_err(|_| "无法创建原目录")?;
        let index = restore_without_replace(source, dest)?;
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        let cleaned = unsafe {
            SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileDispositionInfo,
                (&raw const info).cast(), std::mem::size_of_val(&info) as u32)
        }.is_ok();
        Ok((index, cleaned))
    }

    #[cfg(test)]
    mod restore_tests {
        use super::*;
        use std::fs;

        fn fixture() -> (PathBuf, PathBuf, PathBuf) {
            static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!("luma-restore-{}-{}-{}",
                std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
                SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            fs::create_dir(&root).unwrap();
            let dest = root.join("原文件.txt");
            let source = root.join("$Rtest.txt");
            let record = root.join("$Itest.txt");
            let units: Vec<_> = dest.to_str().unwrap().encode_utf16().chain([0]).collect();
            let mut meta = vec![0; 24];
            meta[0] = 2;
            meta.extend_from_slice(&(units.len() as u32).to_le_bytes());
            meta.extend(units.into_iter().flat_map(u16::to_le_bytes));
            fs::write(&source, b"recovered").unwrap();
            fs::write(&record, meta).unwrap();
            (source, record, dest)
        }

        #[test]
        fn restore_retries_transient_share() {
            use std::os::windows::fs::OpenOptionsExt;
            let (source,record,dest)=fixture();
            let held=std::fs::File::options().read(true).share_mode(0).open(&record).unwrap();
            let release=std::thread::spawn(move||{
                std::thread::sleep(std::time::Duration::from_millis(70));
                drop(held);
            });
            restore_recycle_item(&source).unwrap();
            release.join().unwrap();
            assert_eq!(fs::read(dest).unwrap(),b"recovered");
            assert!(!record.exists());
        }

        #[test]
        fn restore_truncated_metadata_keeps_payload() {
            let (source, record, dest) = fixture();
            let mut bytes = fs::read(&record).unwrap();
            bytes.truncate(bytes.len() - 4);
            fs::write(&record, bytes).unwrap();
            assert!(restore_recycle_item(&source).is_err());
            assert!(source.is_file() && record.is_file() && !dest.exists());
        }

        #[test]
        fn restore_exhaustion_preserves_original_and_record() {
            let (source, record, dest) = fixture();
            for i in 0..=RESTORE_LIMIT {
                fs::write(restore_candidate(&dest, false, i), b"keep").unwrap();
            }
            assert_eq!(restore_recycle_item(&source), Err("重名已达上限，未覆盖已有项目"));
            assert_eq!(fs::read(&source).unwrap(), b"recovered");
            assert_eq!(fs::read(&dest).unwrap(), b"keep");
            assert!(record.is_file());
        }

        #[test]
        fn restore_racing_writers_keep_both_and_clean_only_success() {
            let (source, record, dest) = fixture();
            let second = source.with_file_name("$Rsecond.txt");
            fs::write(&second, b"other").unwrap();
            let barrier = std::sync::Barrier::new(2);
            let (chosen, other) = std::thread::scope(|scope| {
                let competing = scope.spawn(|| {
                    barrier.wait();
                    restore_without_replace(&second, &dest).unwrap()
                });
                barrier.wait();
                let (chosen, cleaned) = restore_recycle_item(&source).unwrap();
                assert!(cleaned && !record.exists());
                (chosen, competing.join().unwrap())
            });
            assert_ne!(chosen, other);
            assert_eq!(fs::read(restore_candidate(&dest, false, chosen)).unwrap(), b"recovered");
            assert_eq!(fs::read(restore_candidate(&dest, false, other)).unwrap(), b"other");
        }

        #[test]
        fn restore_directory_preserves_existing_children() {
            let (_, _, dest) = fixture();
            let source = dest.with_file_name("$Rfolder");
            fs::create_dir(&source).unwrap();
            fs::create_dir(&dest).unwrap();
            fs::write(source.join("item"), b"recovered").unwrap();
            fs::write(dest.join("item"), b"keep").unwrap();
            assert_eq!(restore_without_replace(&source, &dest), Ok(1));
            assert_eq!(fs::read(dest.join("item")).unwrap(), b"keep");
            assert_eq!(fs::read(restore_candidate(&dest, true, 1).join("item")).unwrap(), b"recovered");
        }
    }

    fn finish_archive(
        task: Result<file_engine::Request<usize>, Error>,
        verb: &'static str,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd: isize,
        active: Arc<std::sync::atomic::AtomicUsize>,
        flags: TransferFlags,
    ) {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        let notify = events.clone();
        let count = active.clone();
        active.fetch_add(1, AcqRel);
        if let Err(error) = std::thread::Builder::new().name("luma-archive".into()).spawn(move || {
            let result = task.and_then(|req| {
                loop {
                    if flags.cancel.load(Acquire) {
                        req.cancel();
                    }
                    if let Some(n) = req.wait(Duration::from_millis(150))? {
                        return Ok(n);
                    }
                }
            });
            let message = match &result {
                Ok(n) => format!("{verb}完成（共 {n} 项）"),
                Err(e) => format!("{verb}未完成：{}", friendly_error(e)),
            };
            let remaining = count.fetch_sub(1, AcqRel) - 1;
            if remaining == 0 {
                emit(&notify, hwnd, WorkerEvent::BatchProgress(BatchProgressUi {
                    title: message.clone(),
                    finished: true,
                    failed_reason: result.err().map(|e| friendly_error(&e)),
                    ..Default::default()
                }));
            }
            emit(&notify, hwnd, WorkerEvent::RefreshPane(PaneId::Left));
            emit(&notify, hwnd, WorkerEvent::RefreshPane(PaneId::Right));
            emit(&notify, hwnd, WorkerEvent::Toast(message));
        }) {
            active.fetch_sub(1, AcqRel);
            emit(&events, hwnd, WorkerEvent::Toast(format!("{verb}无法等待结果，请核对目标：{error}")));
        }
    }

    fn spawn_decoupled_delete(
        targets: Vec<(PathBuf, Option<DeleteIdentity>)>,
        permanent: bool,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
        active_transfers: Arc<std::sync::atomic::AtomicUsize>,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
        pause_flag: Arc<std::sync::atomic::AtomicBool>,
        transfer_agg: TransferAggMap,
        undo_log: UndoLog,
    ) {
        let touches_recycle = targets.iter().any(|(p, _)| is_recycle_bin_path(p));
        let recycle_guard = if touches_recycle {
            match RecycleOpGuard::try_acquire() {
                Some(g) => Some(g),
                None => {
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::Toast("回收站正在执行删除或清空操作，请等待当前操作完成…".to_string()),
                    );
                    return;
                }
            }
        } else {
            None
        };
        if touches_recycle && (!permanent || targets.iter().any(|(t, _)| !is_recycle_bin_path(t))) {
            emit(&events, hwnd_raw, WorkerEvent::Toast("请分开处理回收站与普通位置的项目，并确认删除方式".into()));
            return;
        }
        active_transfers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let job_id = TRANSFER_JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let reserve = active_transfers.clone();
        let notice = events.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("luma-delete-coord".to_string())
            .spawn(move || {
                let _recycle_guard = recycle_guard;
                struct ActiveGuard(Arc<std::sync::atomic::AtomicUsize>, TransferAggMap, u64);
                impl Drop for ActiveGuard {
                    fn drop(&mut self) {
                        if let Ok(mut g) = self.1.lock() {
                            g.remove(&self.2);
                        }
                        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                let _guard = ActiveGuard(active_transfers, Arc::clone(&transfer_agg), job_id);

                let mut total_items = 0u64;
                let mut total_bytes = 0u64;
                let mut touched_drives: Vec<char> = Vec::new();
                for (t, _) in &targets {
                    let (ci, cb) = count_tree_items_and_bytes(t, &cancel_flag, &pause_flag);
                    total_items = total_items.saturating_add(ci);
                    total_bytes = total_bytes.saturating_add(cb);
                    if let Some(d) = crate::engine_worker::extract_drive_letter(t)
                        && !touched_drives.contains(&d)
                    {
                        touched_drives.push(d);
                    }
                }
                let total_items = total_items.max(targets.len() as u64).max(1);
                let total_targets = targets.len();
                if let Ok(mut g) = transfer_agg.lock() {
                    g.insert(job_id, (0, total_bytes.max(total_items), touched_drives));
                }

                let verb = if permanent { "永久删除" } else { "移至回收站" };
                let source_dest_label = if targets.len() == 1 {
                    let sname = targets[0]
                        .0
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| targets[0].0.to_string_lossy().into_owned());
                    if permanent {
                        format!("{sname} → 永久删除")
                    } else {
                        format!("{sname} → 回收站")
                    }
                } else if permanent {
                    format!("{total_targets} 个项目（共 {total_items} 项）→ 永久删除")
                } else {
                    format!("{total_targets} 个项目（共 {total_items} 项）→ 回收站")
                };

                let done_items = Arc::new(std::sync::atomic::AtomicU64::new(0));
                let bytes_done = Arc::new(std::sync::atomic::AtomicU64::new(0));
                let finished_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let failed_count = Arc::new(std::sync::atomic::AtomicU64::new(0));
                let failures: Arc<Mutex<Vec<DeleteFailure>>> = Arc::new(Mutex::new(Vec::new()));

                let di_w = Arc::clone(&done_items);
                let bd_w = Arc::clone(&bytes_done);
                let ff_w = Arc::clone(&finished_flag);
                let fc_w = Arc::clone(&failed_count);
                let fl_w = Arc::clone(&failures);
                let cf_w = Arc::clone(&cancel_flag);
                let pf_w = Arc::clone(&pause_flag);
                let targets_w = targets.clone();
                let history=undo_log.clone();let queue=events.clone();

                let io_handle = std::thread::Builder::new()
                    .name("luma-delete-io".to_string())
                    .spawn(move || {
                        let mut group=session::Group::default();
                        let recycle=(!permanent).then(Browser::start);
                        for (t, expected) in targets_w {
                            if cf_w.load(std::sync::atomic::Ordering::Acquire) {
                                break;
                            }
                            while pf_w.load(std::sync::atomic::Ordering::Acquire)
                                && !cf_w.load(std::sync::atomic::Ordering::Acquire)
                            {
                                std::thread::sleep(Duration::from_millis(60));
                            }
                            if cf_w.load(std::sync::atomic::Ordering::Acquire) {
                                break;
                            }
                            // 确认后的永久删除在执行前复核对象身份，替换件不删除。
                            let guard = match expected.as_ref() {
                                Some(identity) => verify_delete_identity(&t, identity),
                                None => Ok(()),
                            };
                            let res = guard.and_then(|()| {
                                if permanent {
                                    force_remove_tree(&t, &di_w, &bd_w, &cf_w, &pf_w).and_then(|()| {
                                        if touches_recycle
                                            && let (Some(parent), Some(name)) = (t.parent(), t.file_name().and_then(|n| n.to_str()))
                                            && (name.starts_with("$R") || name.starts_with("$r")) && name.len() > 2
                                        {
                                            let metadata = parent.join(format!("$I{}", &name[2..]));
                                            if let Err(e) = std::fs::remove_file(&metadata)
                                                && e.kind() != std::io::ErrorKind::NotFound
                                            {
                                                return Err((format!("回收信息未清理：{e}"), e.raw_os_error().unwrap_or(0)));
                                            }
                                        }
                                        Ok(())
                                    })
                                } else {
                                    let (ci, cb) = count_tree_items_and_bytes(&t, &cf_w, &pf_w);
                                    let r = wait_transfer(&cf_w, &pf_w)
                                        .and_then(|_|{
                                            let b=recycle.as_ref().and_then(|r|r.as_ref().ok()).ok_or("无法连接回收站")?;
                                            let change=session::Change::recycle(b,&t,None)?;
                                            group.add(change);
                                            Ok(())
                                        })
                                        .map_err(|e| (e, -3));
                                    if r.is_ok() {
                                        di_w.fetch_add(ci.max(1), std::sync::atomic::Ordering::Relaxed);
                                        bd_w.fetch_add(cb, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    r
                                }
                            });
                            if let Err((reason, code)) = res {
                                fc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let name = t
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| t.to_string_lossy().into_owned());
                                if let Ok(mut g) = fl_w.lock() {
                                    g.push(DeleteFailure { name, reason, code });
                                }
                            }
                        }
                        group.publish("删除",&history,&queue,hwnd_raw);
                        ff_w.store(true, std::sync::atomic::Ordering::Release);
                    });

                let started = std::time::Instant::now();
                let mut ever_showed = total_items > 1;
                let mut speed_history: Vec<u64> = Vec::new();
                let mut last_hist = started;

                while !finished_flag.load(std::sync::atomic::Ordering::Acquire)
                    && io_handle.as_ref().is_ok_and(|h| !h.is_finished()) {
                    std::thread::sleep(Duration::from_millis(60));
                    let cur_done = done_items.load(std::sync::atomic::Ordering::Relaxed).min(total_items);
                    let cur_bytes = bytes_done.load(std::sync::atomic::Ordering::Relaxed).min(total_bytes);
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    if elapsed >= 0.45 {
                        ever_showed = true;
                    }
                    let is_paused = pause_flag.load(std::sync::atomic::Ordering::Acquire);
                    let avg_bps = (cur_bytes as f64 / elapsed) as u64;
                    if last_hist.elapsed() >= Duration::from_millis(250) {
                        last_hist = std::time::Instant::now();
                        speed_history.push(avg_bps);
                        if speed_history.len() > 120 {
                            speed_history.remove(0);
                        }
                    }
                    let progress_val = if total_bytes > 0 { cur_bytes } else { cur_done };
                    if let Ok(mut g) = transfer_agg.lock()
                        && let Some(entry) = g.get_mut(&job_id)
                    {
                        entry.0 = progress_val;
                    }
                    let ring_st = if is_paused {
                        shell_protocol::TransferRingState::Paused
                    } else {
                        shell_protocol::TransferRingState::Running
                    };
                    let active_cnt = publish_shared_transfer_ring(&transfer_agg, ring_st);
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::BatchProgress(BatchProgressUi {
                            title: if is_paused {
                                format!("已暂停{verb}")
                            } else {
                                format!("正在{verb}…")
                            },
                            source_dest_label: source_dest_label.clone(),
                            dest_dir: None,
                            done: cur_done,
                            total: total_items,
                            bytes: cur_bytes,
                            total_bytes,
                            speed_bps: avg_bps,
                            avg_speed_bps: avg_bps,
                            speed_history: speed_history.clone(),
                            eta_secs: None,
                            show_window: ever_showed,
                            failed_reason: None,
                            stall_hint: None,
                            paused: is_paused,
                            active_count: active_cnt,
                            cancelled: false,
                            finished: false,
                            can_undo: false,
                        }),
                    );
                }

                if !io_handle.is_ok_and(|h| h.join().is_ok()) {
                    failed_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if let Ok(mut g) = failures.lock() {
                        g.push(DeleteFailure { name: "删除任务".to_string(), reason: "删除任务中断，请核对结果".to_string(), code: -5 });
                    }
                }

                let was_cancelled = cancel_flag.load(std::sync::atomic::Ordering::Acquire);
                let final_done = done_items.load(std::sync::atomic::Ordering::Relaxed);
                let final_bytes = bytes_done.load(std::sync::atomic::Ordering::Relaxed);
                let fails = failed_count.load(std::sync::atomic::Ordering::Relaxed);
                let final_failures = failures.lock().map(|g| g.clone()).unwrap_or_default();
                let err_msg = final_failures.first().map(|f| f.reason.clone());
                let elapsed_ms = started.elapsed().as_millis() as u64;
                tracing::info!(
                    "delete_job request={job_id} permanent={permanent} targets={total_targets} failed={fails} cancelled={was_cancelled} elapsed_ms={elapsed_ms}"
                );
                for f in &final_failures {
                    tracing::info!("delete_job_fail request={job_id} code={} reason={}", f.code, f.reason);
                }

                if let Ok(mut g) = transfer_agg.lock() {
                    g.remove(&job_id);
                }
                let rem_active = publish_shared_transfer_ring(
                    &transfer_agg,
                    if was_cancelled {
                        shell_protocol::TransferRingState::Idle
                    } else if fails > 0 {
                        shell_protocol::TransferRingState::Failed
                    } else {
                        shell_protocol::TransferRingState::Done
                    },
                );

                emit(
                    &events,
                    hwnd_raw,
                    WorkerEvent::BatchProgress(BatchProgressUi {
                        title: if was_cancelled {
                            format!("已取消{verb}")
                        } else if fails > 0 {
                            format!("{verb}部分失败")
                        } else {
                            format!("{verb}完成")
                        },
                        source_dest_label,
                        dest_dir: None,
                        done: final_done.min(total_items),
                        total: total_items,
                        bytes: final_bytes.min(total_bytes),
                        total_bytes,
                        speed_bps: 0,
                        avg_speed_bps: 0,
                        speed_history,
                        eta_secs: Some(0),
                        show_window: ever_showed,
                        failed_reason: err_msg.clone(),
                        stall_hint: None,
                        paused: false,
                        active_count: rem_active,
                        cancelled: was_cancelled,
                        finished: true,
                        can_undo: false,
                    }),
                );

                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                if permanent && final_done > 0 {
                    record_undo(&undo_log, None, &events, hwnd_raw);
                }
                if was_cancelled {
                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("已取消{verb}")));
                } else if fails == 0 {
                    let note = if permanent { "" } else { "，可在回收站还原" };
                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("已{verb} {total_targets} 个项目{note}")));
                } else {
                    let detail = err_msg.unwrap_or_else(|| "文件可能正被占用或权限不足".to_string());
                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败（失败 {fails} 项）：{detail}")));
                }
                if !final_failures.is_empty() {
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::DeleteFailures {
                            request: job_id,
                            permanent,
                            total: total_targets,
                            failures: final_failures,
                        },
                    );
                }
            }) {
            reserve.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            emit(&notice, hwnd_raw, WorkerEvent::Toast(format!("无法启动删除任务：{e}")));
        }
    }

    fn spawn_decoupled_transfer(
        cache:Option<super::PreviewCache>,
        sources: TransferSources,
        dest_dir: PathBuf,
        is_move: bool,
        is_cross_vol: bool,
        collision: Collision,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
        active_transfers: Arc<std::sync::atomic::AtomicUsize>,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
        pause_flag: Arc<std::sync::atomic::AtomicBool>,
        transfer_agg: TransferAggMap,
        undo_log: UndoLog,
    ) {
        let sources = sources.into_paths();
        active_transfers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let job_id = TRANSFER_JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let reserve = active_transfers.clone();
        let notice = events.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("luma-transfer-coord".to_string())
            .spawn(move || {
                let _cache=cache;
                struct ActiveGuard(Arc<std::sync::atomic::AtomicUsize>, TransferAggMap, u64);
                impl Drop for ActiveGuard {
                    fn drop(&mut self) {
                        if let Ok(mut g) = self.1.lock() {
                            g.remove(&self.2);
                        }
                        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                let _guard = ActiveGuard(active_transfers, Arc::clone(&transfer_agg), job_id);

                let total_items = sources.len() as u64;
                let total_bytes = if (is_move && !is_cross_vol) || is_shell_or_mtp_dest(&dest_dir) {
                    0
                } else {
                    sources.iter().fold(0u64, |total, path| {
                        total.saturating_add(count_tree_items_and_bytes(path, &cancel_flag, &pause_flag).1)
                    })
                };
                let mut touched_drives: Vec<char> = Vec::new();
                if let Some(d) = crate::engine_worker::extract_drive_letter(&dest_dir) {
                    touched_drives.push(d);
                }
                for s in &sources {
                    if let Some(d) = crate::engine_worker::extract_drive_letter(s)
                        && !touched_drives.contains(&d)
                    {
                        touched_drives.push(d);
                    }
                }
                if let Ok(mut g) = transfer_agg.lock() {
                    g.insert(job_id, (0, total_bytes, touched_drives.clone()));
                }

                let verb = if is_move { "移动" } else { "复制" };
                let dest_name = dest_dir
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| dest_dir.to_string_lossy().into_owned());
                let source_dest_label = if sources.len() == 1 {
                    let sname = sources[0]
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| sources[0].to_string_lossy().into_owned());
                    format!("{sname} → {dest_name}")
                } else {
                    format!("{total_items} 项 → {dest_name}")
                };

                let done_items = Arc::new(std::sync::atomic::AtomicU64::new(0));
                let bytes_done = Arc::new(std::sync::atomic::AtomicU64::new(0));
                let finished_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let failed_reason: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
                let skipped_count = Arc::new(std::sync::atomic::AtomicU64::new(0));
                let failed_count = Arc::new(std::sync::atomic::AtomicU64::new(0));

                let di_w = Arc::clone(&done_items);
                let bd_w = Arc::clone(&bytes_done);
                let ff_w = Arc::clone(&finished_flag);
                let fr_w = Arc::clone(&failed_reason);
                let sc_w = Arc::clone(&skipped_count);
                let fc_w = Arc::clone(&failed_count);
                let cf_w = Arc::clone(&cancel_flag);
                let pf_w = Arc::clone(&pause_flag);
                let dest_w = dest_dir.clone();
                let is_shell_dest = is_shell_or_mtp_dest(&dest_w);

                let ev_w = Arc::clone(&events);
                let asking = Flag::default();
                let pending = asking.clone();
                let aborted = Flag::default();
                let stopped = aborted.clone();
                let backups = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
                let saved = backups.clone();
                use crate::transfer_report::{Report, Outcome, Receipts};
                let receipts = Receipts::default();
                let writer = receipts.clone();
                let selected = Arc::new(sources);
                let sources = Arc::clone(&selected);
                let io_handle = std::thread::Builder::new()
                    .name("luma-transfer-io".to_string())
                    .spawn(move || {
                        let mut moves=session::Moves::default();
                        let mut group=session::Group::default();
                        let mut base_bytes = 0u64;
                        let control = TransferFlags { cancel: cf_w.clone(), pause: pf_w.clone() };
                        let transfer = (|| -> Result<(), String> {
                            let local_dest = if is_shell_dest {
                                dest_w.clone()
                            } else {
                                std::fs::canonicalize(&dest_w).map_err(|e| e.to_string())?
                            };
                            let browser = if is_move { Some(Browser::start().map_err(|e| friendly_error(&e))?) } else { None };
                            let mut choices = conflicts::BatchChoices::default();
                            for src in sources.iter() {
                                use std::sync::atomic::Ordering::{Acquire, Relaxed};
                                wait_transfer(&cf_w, &pf_w)?;
                                let result = writer.record(|| {
                                    let before = sc_w.load(Relaxed);
                                    let result = (|| -> Result<bool, String> {
                                        let fname = src.file_name().ok_or("无效的源名称")?;
                                        let meta = std::fs::symlink_metadata(src).map_err(|e| e.to_string())?;
                                        let canonical = std::fs::canonicalize(src).map_err(|e| e.to_string())?;
                                        check_transfer(&canonical, &local_dest, meta.is_dir(), is_move, is_shell_dest)?;
                                        let mut prompt = |src: &Path, dst: &Path, kind| choices.decide(kind, || {
                                            conflicts::ask(&ev_w, hwnd_raw, job_id, Some(src), dst, kind, &cf_w, &pending)
                                        });
                                        if let Some(browser) = &browser {
                                            let journal = data_dir().join("replacements");
                                            let mut tree = conflicts::CopyTree {
                                                base: &mut base_bytes, bytes: &bd_w, flags: &control, skipped: &sc_w, saved: &saved,
                                                prompt: &mut prompt, stopped: &stopped, journal: &journal,
                                            };
                                            let mut record = |id: Option<i64>, output: &Path, ordinary:bool| {
                                                let entry = id.map(|id| (id, format!("移动 {}", output.file_name().unwrap_or(fname).to_string_lossy())));
                                                moves.record(entry,ordinary,&undo_log,&ev_w,hwnd_raw);
                                            };
                                            return tree.move_item(browser, src, &dest_w, collision, 0, &mut record);
                                        }
                                        if is_shell_dest {
                                            if is_reparse(&meta) || !meta.is_file() { return Err("不支持此设备项目".into()); }
                                            let name = crate::engine_worker::sanitize_mtp_filename(&fname.to_string_lossy());
                                            copy_local_to_shell_sink(&src, &dest_w.to_string_lossy(), &name,
                                                &mut base_bytes, &bd_w, &cf_w, &pf_w)?;
                                        } else {
                                            let journal = data_dir().join("replacements");
                                            let mut copy = conflicts::CopyTree {
                                                base: &mut base_bytes, bytes: &bd_w, flags: &control, skipped: &sc_w, saved: &saved,
                                                prompt: &mut prompt, stopped: &stopped, journal: &journal,
                                            };
                                            let mut output=None;
                                            let result=copy.copy_recorded(src,&dest_w.join(fname),collision,0,&mut output);
                                            if matches!(result,Ok(true)){
                                                let change=output.and_then(|p|session::Change::created(&p));
                                                group.add(change);
                                            }
                                            return result;
                                        }
                                        Ok(true)
                                    })();
                                    let skipped = sc_w.load(Relaxed).saturating_sub(before);
                                    let outcome = match &result {
                                        Ok(true) if skipped > 0 => Outcome::Partial(skipped),
                                        Ok(true) => Outcome::Complete,
                                        Ok(false) => Outcome::Skipped,
                                        Err(_) if cf_w.load(Acquire) || stopped.load(Acquire) => Outcome::Stopped,
                                        Err(_) => Outcome::Failed,
                                    };
                                    (result, outcome)
                                });
                                if result? { di_w.fetch_add(1, Relaxed); }
                            }
                            Ok(())
                        })();
                        moves.flush(&undo_log,&ev_w,hwnd_raw);
                        group.publish("复制",&undo_log,&ev_w,hwnd_raw);
                        if let Err(e) = transfer && !stopped.load(std::sync::atomic::Ordering::Acquire) {
                            if !cf_w.load(std::sync::atomic::Ordering::Acquire) {
                                fc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                            if let Ok(mut g) = fr_w.lock() {
                                *g = Some(e);
                            }
                        }
                        ff_w.store(true, std::sync::atomic::Ordering::SeqCst);
                    });

                let started_at = std::time::Instant::now();
                let mut last_advance_at = started_at;
                let mut sampled_at = started_at;
                let mut idle = Duration::ZERO;
                let mut last_bytes = 0u64;
                let mut last_done = 0u64;
                // r123 P1: True 1.5s sliding window for stable speed & ETA (no 0/4MiB quantization spikes!)
                let mut speed_window: std::collections::VecDeque<(std::time::Instant, u64)> =
                    std::collections::VecDeque::with_capacity(24);
                speed_window.push_back((started_at, 0));
                let mut smoothed_bps: f64 = 0.0;
                // 30-second rolling speed history (120 samples @ 250ms)
                let mut speed_history: Vec<u64> = Vec::with_capacity(120);
                let mut last_hist_at = started_at;
                let mut last_eta_display: Option<u64> = None;
                let mut last_eta_down_at = started_at;
                let mut last_eta_up_at = started_at;
                let mut ever_showed_window =
                    is_cross_vol || is_shell_dest || total_bytes > 256 * 1024 * 1024;

                while !finished_flag.load(std::sync::atomic::Ordering::Acquire)
                    && io_handle.as_ref().is_ok_and(|h| !h.is_finished()) {
                    std::thread::sleep(Duration::from_millis(100));
                    let now = std::time::Instant::now();
                    let cur_bytes = bytes_done.load(std::sync::atomic::Ordering::Relaxed);
                    let cur_done = done_items.load(std::sync::atomic::Ordering::Relaxed);
                    let is_paused = pause_flag.load(std::sync::atomic::Ordering::Acquire);

                    let waiting = asking.load(std::sync::atomic::Ordering::Acquire);
                    let inactive = waiting || is_paused;
                    if inactive {
                        idle += now.duration_since(sampled_at);
                        speed_window.clear();
                    }
                    sampled_at = now;
                    if cur_bytes > last_bytes || cur_done > last_done || inactive {
                        last_advance_at = now;
                    }
                    last_bytes = cur_bytes;
                    last_done = cur_done;

                    let elapsed_s = started_at.elapsed().saturating_sub(idle).as_secs_f64().max(0.1);
                    let avg_speed_bps = (cur_bytes as f64 / elapsed_s) as u64;

                    // r125 P1: 2.0s sliding window with >=1.0s warmup + single-frame cache-burst clamp
                    speed_window.push_back((now, cur_bytes));
                    while speed_window.len() > 2
                        && speed_window
                            .front()
                            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_millis(2000))
                    {
                        speed_window.pop_front();
                    }
                    let raw_window_bps = if inactive {
                        0.0
                    } else if let Some(&(t0, b0)) = speed_window.front() {
                        let dt = now.duration_since(t0).as_secs_f64();
                        if dt >= 1.0 {
                            cur_bytes.saturating_sub(b0) as f64 / dt
                        } else {
                            avg_speed_bps as f64
                        }
                    } else {
                        avg_speed_bps as f64
                    };
                    // Reject single-frame RAM write-cache spikes (>2.4x sustained avg once >1.5s elapsed)
                    let clamped_bps = if elapsed_s >= 1.5 && avg_speed_bps > 0 {
                        let cap = (avg_speed_bps as f64 * 2.4).max(16.0 * 1024.0 * 1024.0);
                        raw_window_bps.min(cap)
                    } else {
                        raw_window_bps
                    };
                    smoothed_bps = if inactive {
                        0.0
                    } else if smoothed_bps <= 1.0 {
                        clamped_bps
                    } else {
                        smoothed_bps * 0.72 + clamped_bps * 0.28
                    };
                    let speed_bps = smoothed_bps.max(0.0) as u64;

                    if now.duration_since(last_hist_at) >= Duration::from_millis(250) {
                        last_hist_at = now;
                        speed_history.push(speed_bps);
                        if speed_history.len() > 120 {
                            speed_history.remove(0);
                        }
                    }

                    // r131 P1: Strictly bounded balanced ETA — preserves display across pause/resume,
                    // tracks upward cooldown independently (>= 4.0s strictly), and caps upward step <= +15%.
                    let raw_eta = if inactive || elapsed_s < 1.5 || avg_speed_bps < 10_240 || total_bytes <= cur_bytes {
                        None
                    } else {
                        let secs = (total_bytes - cur_bytes) / avg_speed_bps;
                        if secs > 86_400 { None } else { Some(secs) }
                    };
                    let eta_secs = match raw_eta {
                        None if waiting => None,
                        None => last_eta_display,
                        Some(s) => {
                            let dt_down = now.duration_since(last_eta_down_at).as_secs_f64();
                            let dt_up = now.duration_since(last_eta_up_at).as_secs_f64();
                            let (next_val, did_down, did_up) =
                                super::smooth_eta_step(last_eta_display, s, dt_down, dt_up);
                            last_eta_display = Some(next_val);
                            if did_down {
                                last_eta_down_at = now;
                            }
                            if did_up {
                                last_eta_up_at = now;
                            }
                            last_eta_display
                        }
                    };

                    if !inactive && !ever_showed_window
                        && (elapsed_s > 2.0 || eta_secs.is_some_and(|e| e > 2))
                    {
                        ever_showed_window = true;
                    }

                    // Non-fatal busy hint (>=60s without auto-abort)
                    let stall_secs = last_advance_at.elapsed().as_secs();
                    let stall_hint = if waiting {
                        Some("请在文件管理器中选择处理方式".to_owned())
                    } else if !inactive && stall_secs >= 60 {
                        Some(format!("已 {stall_secs} 秒无进展，设备可能繁忙（仍在等待 I/O…）"))
                    } else {
                        None
                    };

                    if let Ok(mut g) = transfer_agg.lock()
                        && let Some(entry) = g.get_mut(&job_id)
                    {
                        entry.0 = cur_bytes;
                    }
                    let ring_st = if inactive {
                        shell_protocol::TransferRingState::Paused
                    } else {
                        shell_protocol::TransferRingState::Running
                    };
                    let active_cnt = publish_shared_transfer_ring(&transfer_agg, ring_st);

                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::BatchProgress(BatchProgressUi {
                            title: if waiting {
                                format!("{verb} · 等待选择处理方式")
                            } else if is_paused {
                                format!("已暂停{verb}")
                            } else {
                                format!("正在{verb}…")
                            },
                            source_dest_label: source_dest_label.clone(),
                            dest_dir: Some(dest_dir.clone()),
                            done: cur_done,
                            total: total_items,
                            bytes: cur_bytes,
                            total_bytes,
                            speed_bps,
                            avg_speed_bps,
                            speed_history: speed_history.clone(),
                            eta_secs,
                            show_window: ever_showed_window,
                            failed_reason: None,
                            stall_hint,
                            paused: is_paused,
                            active_count: active_cnt,
                            cancelled: false,
                            finished: false,
                            can_undo: false,
                        }),
                    );
                }

                let interruption = match io_handle {
                    Err(_) => Some("无法启动传输线程，未处理任何项目"),
                    Ok(thread) => thread.join().err().map(|_| "传输线程中断，请核对源和目标位置后再试"),
                };
                let outcomes = receipts.finish();
                if let Some(reason) = interruption {
                    failed_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    *failed_reason.lock().unwrap_or_else(|e| e.into_inner()) = Some(reason.into());
                    tracing::warn!(target:"luma_files::results",job_id,recorded=outcomes.len(),total=selected.len(),"传输线程中断");
                }

                let final_done = done_items.load(std::sync::atomic::Ordering::Relaxed);
                let final_bytes = bytes_done.load(std::sync::atomic::Ordering::Relaxed);
                let final_skipped = skipped_count.load(std::sync::atomic::Ordering::Relaxed);
                let final_failed = failed_count.load(std::sync::atomic::Ordering::Relaxed);
                let was_cancelled = aborted.load(std::sync::atomic::Ordering::Acquire) || cancel_flag.load(std::sync::atomic::Ordering::Acquire) && final_done < total_items;
                let err_detail = failed_reason.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let elapsed_s = started_at.elapsed().saturating_sub(idle).as_secs_f64().max(0.1);
                let avg_speed_bps = (final_bytes as f64 / elapsed_s) as u64;

                let mut final_title = {
                    let report = Arc::new(Report::new(job_id, verb, dest_dir.clone(), selected, outcomes, err_detail.clone()));
                    let title = if interruption.is_some() && !report.outcomes.is_empty() {
                        format!("{verb}中断 · {}", report.summary)
                    } else if was_cancelled {
                        format!("已取消{verb} · {}", report.summary)
                    } else if final_failed > 0 && report.outcomes.is_empty() {
                        format!("{verb}未能开始 · {}", report.summary)
                    } else if final_failed == 0 && final_skipped == 0 && final_done == total_items {
                        format!("{verb}完成（{final_done}/{total_items}）")
                    } else {
                        format!("{verb} · {}", report.summary)
                    };
                    emit(&events, hwnd_raw, WorkerEvent::TransferReport(report));
                    title
                };

                if let Ok(saved) = backups.lock() && !saved.is_empty() {
                    final_title.push_str(&format!(" · 已保留 {} 份旧版", saved.len()));
                }
                // Remove this job from active agg & publish final Dock ring state
                if let Ok(mut g) = transfer_agg.lock() {
                    g.remove(&job_id);
                }
                let final_ring_state = if err_detail.is_some() || final_failed > 0 {
                    shell_protocol::TransferRingState::Failed
                } else if was_cancelled {
                    shell_protocol::TransferRingState::Idle
                } else {
                    shell_protocol::TransferRingState::Done
                };
                let rem_active = publish_shared_transfer_ring(
                    &transfer_agg,
                    if transfer_agg.lock().is_ok_and(|g| !g.is_empty()) {
                        shell_protocol::TransferRingState::Running
                    } else {
                        final_ring_state
                    },
                );

                emit(
                    &events,
                    hwnd_raw,
                    WorkerEvent::BatchProgress(BatchProgressUi {
                        title: final_title.clone(),
                        source_dest_label,
                        dest_dir: Some(dest_dir.clone()),
                        done: final_done,
                        total: total_items,
                        bytes: final_bytes,
                        total_bytes,
                        speed_bps: 0,
                        avg_speed_bps,
                        speed_history,
                        eta_secs: Some(0),
                        show_window: ever_showed_window && (err_detail.is_some() || !was_cancelled),
                        failed_reason: err_detail.clone(),
                        stall_hint: None,
                        paused: false,
                        active_count: rem_active,
                        cancelled: was_cancelled,
                        finished: true,
                        can_undo: false,
                    }),
                );
                if let Some(detail) = err_detail {
                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{final_title}：{detail}")));
                } else {
                    emit(&events, hwnd_raw, WorkerEvent::Toast(final_title));
                }
                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
            }) {
            reserve.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            emit(&notice, hwnd_raw, WorkerEvent::Toast(format!("无法启动传输任务：{e}")));
        }
    }

    struct FastFindEntry {
        name: String,
        is_dir: bool,
        is_reparse: bool,
        cloud: Option<crate::cloud::Status>,
        size: Option<u64>,
        modified: Option<std::time::SystemTime>,
        created: Option<std::time::SystemTime>,
    }

    fn ft_to_sys_time(ft: windows::Win32::Foundation::FILETIME) -> Option<std::time::SystemTime> {
        let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
        const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
        let unix_100ns = ticks.checked_sub(EPOCH_DIFF_100NS)?;
        Some(std::time::UNIX_EPOCH + Duration::from_nanos(unix_100ns.saturating_mul(100)))
    }

    /// Fast single-syscall batched directory enumeration using `FindFirstFileExW` with
    /// `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH` (eliminates per-entry `stat()` calls).
    fn scan_dir_find_first_ex(dir: &std::path::Path) -> Vec<FastFindEntry> {
        let _metadata = file_engine::PlaceholderMetadata::expose();
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
            FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
            WIN32_FIND_DATAW,
        };
        use windows::core::PCWSTR;

        let mut pattern = dir.as_os_str().to_os_string();
        let s = pattern.to_string_lossy();
        if !s.ends_with('\\') && !s.ends_with('/') {
            pattern.push("\\");
        }
        pattern.push("*");
        let wide: Vec<u16> = pattern.encode_wide().chain(std::iter::once(0)).collect();
        let mut data = WIN32_FIND_DATAW::default();
        let handle = match unsafe {
            FindFirstFileExW(
                PCWSTR(wide.as_ptr()),
                FindExInfoBasic,
                std::ptr::from_mut(&mut data).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        } {
            Ok(h) => h,
            Err(_) => return Vec::new(),
        };
        let mut out = Vec::new();
        loop {
            let len = data
                .cFileName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(data.cFileName.len());
            let name_u16 = &data.cFileName[..len];
            let is_dots = name_u16 == [b'.' as u16] || name_u16 == [b'.' as u16, b'.' as u16];
            if !is_dots && !name_u16.is_empty() {
                let attrs = data.dwFileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
                let size = (!is_dir)
                    .then_some(((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64));
                out.push(FastFindEntry {
                    cloud: crate::cloud::classify(attrs,data.dwReserved0),
                    name: String::from_utf16_lossy(name_u16),
                    is_dir,
                    is_reparse,
                    size,
                    modified: ft_to_sys_time(data.ftLastWriteTime),
                    created: ft_to_sys_time(data.ftCreationTime),
                });
            }
            if unsafe { FindNextFileW(handle, &mut data) }.is_err() {
                break;
            }
        }
        unsafe {
            let _ = FindClose(handle);
        }
        out
    }

    fn fast_entry_to_file_row(dir: &std::path::Path, ent: FastFindEntry) -> FileRow {
        let p = dir.join(&ent.name);
        let (epoch, mod_disp) = format_sys_time(ent.modified);
        FileRow {
            id: p.to_string_lossy().into_owned(),
            file_type: file_type_label(&ent.name, ent.is_dir),
            size_display: format_size(ent.size, ent.is_dir),
            size_bytes: ent.size,
            modified_epoch: epoch,
            modified_display: mod_disp,
            created_display: format_sys_time(ent.created).1,
            cloud: ent.cloud,
            cloud_placeholder: ent.cloud.is_some_and(crate::cloud::Status::remote),
            tag: None,
            drive_used_ratio: None,
            name: ent.name,
            full_path: p,
            is_dir: ent.is_dir,
        }
    }

    mod workspace { include!("workspace.rs"); }
    pub(crate) use workspace::gallery::invalidate as invalidate_gallery;

    fn query_row(dir: &Path, name: String, is_dir: bool, placeholder: bool,
                 size: Option<u64>, modified: Option<SystemTime>, created: Option<SystemTime>) -> FileRow {
        let mut row = fast_entry_to_file_row(dir, FastFindEntry {
            name, is_dir, is_reparse: placeholder, cloud: None, size, modified, created
        });
        row.cloud_placeholder = placeholder;
        row
    }

    enum VolumePage {
        Pending,
        Failed,
        Rows(Vec<FileRow>, bool),
    }

    // 同一搜索最多让两个卷在途，等待用户翻页时没有打开的读取事务。
    fn poll_name_page(
        reader: &Browser, drive: char, root: &Path, query: &mut Query,
        cancelled: &impl Fn() -> bool,
        tasks: &mut HashMap<char, (file_engine::SearchTask, std::time::Instant)>,
    ) -> VolumePage {
        if !tasks.contains_key(&drive) {
            if tasks.len() >= 2 { return VolumePage::Pending; }
            let Ok(task) = reader.search_committed_index(drive, mft_db_path(drive), query.clone())
                else { return VolumePage::Failed; };
            tasks.insert(drive, (task, std::time::Instant::now()));
            return VolumePage::Pending;
        }
        let (task, start) = &tasks[&drive];
        let output = task.wait(Duration::from_millis(8));
        if matches!(output, Ok(None)) && start.elapsed() < Duration::from_secs(2) {
            return VolumePage::Pending;
        }
        tasks.remove(&drive);
        let Ok(Some(output)) = output else { return VolumePage::Failed };
        let Some(page) = output.page else { return VolumePage::Failed };
        match decode_name_page(root, query, page, cancelled) {
            Some(rows) => VolumePage::Rows(rows, query.cursor.is_some()),
            None => VolumePage::Failed,
        }
    }

    fn decode_name_page(
        root: &Path, query: &mut Query, page: file_engine::SearchPage,
        cancelled: &impl Fn() -> bool,
    ) -> Option<Vec<FileRow>> {
        let depth = query.filter.within.as_ref().map_or(0, |p| p.components().count());
        let mut rows = Vec::with_capacity(page.items.len());
        for item in page.items {
            if cancelled() { return None; }
            // 保留输入目录的原始拼写，游标失效改走枚举时沿用同一份去重键。
            let mut parts = item.relative_path.components();
            if depth != 0 { parts.nth(depth - 1)?; }
            if parts.as_path().as_os_str().is_empty() { return None; }
            let path = root.join(parts.as_path());
            let meta = path.symlink_metadata().ok()?;
            let row = query_row(path.parent()?, item.display_name, item.is_directory,
                item.attributes & (0x1000 | 0x00440000) != 0,
                (!item.is_directory).then(|| meta.len()), meta.modified().ok(), meta.created().ok());
            rows.push(row);
        }
        query.cursor = page.next_cursor;
        query.request_id += 1;
        Some(rows)
    }

    fn indexed_name_pages(
        reader: &Browser, raw: &str, roots: &mut Vec<PathBuf>, fixed_scope: bool,
        more: &std::sync::mpsc::Receiver<()>, send: &impl Fn(crate::search_expr::Batch),
        hidden: bool, system: bool, loaded: &mut std::collections::HashSet<PathBuf>,
    ) -> bool {
        use crate::index_daemon::{DaemonRequest, DaemonResponse, send_request};
        // 全机范围已经过滤；显式目录只探测当前卷一次，不跨查询缓存盘符。
        if !fixed_scope && !roots.first().and_then(|root| crate::engine_worker::extract_drive_letter(root))
            .is_some_and(is_local_fixed_non_cloud_drive) { return false; }
        let Ok(DaemonResponse::Status { volumes, .. }) = send_request(&DaemonRequest::Status, 600) else {
            crate::index_daemon::ensure_daemon_running();
            return false;
        };
        let cancelled = || matches!(more.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
        let indexed = |root: &Path| crate::engine_worker::extract_drive_letter(root).filter(|&drive| volumes.iter().any(|v|
            v.drive == drive && matches!(v.state.as_str(), "Ready" | "ReadOnly")));
        let exclude = (if hidden { 0 } else { 2 }) | (if system { 0 } else { 4 });
        let mut tasks = HashMap::new();
        merge_name_pages(raw, roots, more, send, exclude, loaded, indexed,
            |drive, root, q| poll_name_page(reader, drive, root, q, &cancelled, &mut tasks))
    }

    fn merge_name_pages(
        raw: &str, roots: &mut Vec<PathBuf>, more: &std::sync::mpsc::Receiver<()>,
        send: &impl Fn(crate::search_expr::Batch), exclude: u32,
        loaded: &mut std::collections::HashSet<PathBuf>,
        indexed: impl Fn(&Path) -> Option<char>,
        mut read: impl FnMut(char, &Path, &mut Query) -> VolumePage,
    ) -> bool {
        use crate::search_expr::Batch;
        let mut pending = std::collections::VecDeque::new();
        let count = roots.iter().filter(|r| indexed(r).is_some()).count();
        // 各卷轮询，避免第一块盘占满整页。每卷游标始终使用相同的查询大小。
        let limit = 250usize.div_ceil(count.max(1));
        roots.retain(|root| {
            let Some(drive) = indexed(root) else { return true };
            let mut query = Query::by_name(1, raw, Match::Contains, limit);
            query.filter.within = crate::engine_worker::volume_relative_scope(Some(root));
            query.filter.exclude_attributes = exclude;
            pending.push_back((drive, root.clone(), query));
            false
        });
        let cancelled = || matches!(more.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
        while let Some((drive, root, mut query)) = pending.pop_front() {
            if cancelled() { return true; }
            let (rows, has_next) = match read(drive, &root, &mut query) {
                VolumePage::Pending => {
                    pending.push_back((drive, root, query));
                    continue;
                }
                VolumePage::Failed => {
                    if cancelled() { return true; }
                    roots.push(root);
                    continue;
                }
                VolumePage::Rows(rows, more) => (rows, more),
            };
            let mut batch = Vec::new();
            for row in rows {
                if loaded.contains(&row.full_path) { continue; }
                if !loaded.is_empty() && loaded.len() % 250 == 0 {
                    if !batch.is_empty() { send(Batch::Rows(std::mem::take(&mut batch))); }
                    send(Batch::Status(format!("前 {} 项 · Ctrl+Enter 加载更多", loaded.len()), true));
                    if more.recv().is_err() { return true; }
                }
                loaded.insert(row.full_path.clone());
                batch.push(row);
            }
            if !batch.is_empty() { send(Batch::Rows(batch)); }
            if has_next { pending.push_back((drive, root, query)); }
            tracing::debug!(target:"luma_files::query",count=loaded.len(),pending=pending.len(),fallback=roots.len(),"index page");
        }
        if !roots.is_empty() { return false; }
        send(Batch::Status(format!("搜索完成 · {} 项", loaded.len()), false));
        true
    }

    #[test]
    fn this_pc_interleaves_ready_volumes_and_resumes_only_failed_ones() {
        use crate::search_expr::{Batch, paged};
        use std::cell::RefCell;
        assert!(paged("OR", Some(Path::new("shell:ThisPc"))));
        assert!(!paged("OR", Some(Path::new("shell:PrintersFolder"))));
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let mut roots = vec![PathBuf::from(r"C:\"), r"D:\".into(), r"E:\".into(), r"F:\".into()];
        let mut loaded = Default::default();
        let mut calls = String::new();
        let shown = RefCell::new(Vec::new());
        let pages = RefCell::new(Vec::new());
        let done = merge_name_pages("OR", &mut roots, &rx, &|event| match event {
            Batch::Rows(rows) => shown.borrow_mut().extend(rows.into_iter().map(|r| r.full_path)),
            Batch::Status(_, true) => {
                pages.borrow_mut().push(shown.borrow().len());
                tx.try_send(()).unwrap();
            }
            _ => {}
        }, 6, &mut loaded, |p| crate::engine_worker::extract_drive_letter(p).filter(|&d| d != 'F'),
        |drive, root, q| {
            calls.push(drive);
            assert_eq!((q.limit, q.name.as_str(), q.filter.exclude_attributes), (84, "OR", 6));
            let page = q.request_id;
            if drive == 'D' && page == 2 { return VolumePage::Failed; }
            q.request_id += 1;
            let rows = (0..84).map(|i| query_row(root, format!("OR-{page}-{i}"), false, false, None, None, None)).collect();
            VolumePage::Rows(rows, page < 3)
        });
        assert!(!done);
        assert_eq!(calls, "CDECDECE");
        assert_eq!(roots, [PathBuf::from(r"F:\"), PathBuf::from(r"D:\")]);
        assert_eq!(pages.into_inner(), [250, 500]);
        assert_eq!((shown.borrow().len(), loaded.len()), (588, 588));
    }

    #[test]
    fn slow_volume_yields_and_cancel_stops_all_volumes() {
        use crate::search_expr::Batch;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let keep = std::cell::RefCell::new(Some(tx));
        let mut calls = String::new();
        let mut loaded = Default::default();
        let mut roots = vec![PathBuf::from(r"C:\"), PathBuf::from(r"D:\")];
        let done = merge_name_pages("note", &mut roots, &rx, &|event| {
            if let Batch::Rows(rows) = event {
                assert_eq!(rows[0].full_path, Path::new(r"D:\note.txt"));
                keep.borrow_mut().take();
            }
        }, 0, &mut loaded, crate::engine_worker::extract_drive_letter, |drive, root, _| {
            calls.push(drive);
            assert!(calls.len() <= 2);
            if drive == 'C' { return VolumePage::Pending; }
            VolumePage::Rows(vec![query_row(root, "note.txt".into(), false, false, None, None, None)], true)
        });
        assert!(done);
        assert_eq!(calls, "CD");
        assert_eq!(loaded.len(), 1);
    }

    #[test]
    fn query_pages_scope_and_body() {
        use crate::search_expr::{Batch, scan};
        let root = std::env::temp_dir().join(format!("luma-query-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        let nested = root.join("资料");
        std::fs::create_dir(&nested).unwrap();
        for i in 0..251 {
            std::fs::write(root.join(format!("file{i}.txt")), b"record").unwrap();
        }
        std::fs::write(nested.join("a.txt"), "离散数学").unwrap();
        std::fs::write(nested.join("b.txt"), [255, 254, b'A', 0, b'B', 0]).unwrap();
        for (q, expected, pages) in [
            ("file", 251, 1), ("OR", 0, 0),
            ("scope:here ext:txt", 251, 1), ("ext:txt", 253, 1),
            ("scope:here content:离散", 0, 0), ("content:离散 OR content:ab", 2, 0),
            ("name:file1.txt AND NOT content:record", 0, 0),
        ] {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let mut count = 0;
            let mut requests = 0;
            scan(q, Some(root.clone()), rx, |batch| match batch {
                Batch::Rows(rows) => count += rows.len(),
                Batch::Status(_, true) => {
                    assert_eq!(count, 250);
                    requests += 1;
                    tx.try_send(()).unwrap();
                }
                Batch::Status(_, false) => {}
            }, query_row, true, true).unwrap();
            assert_eq!((count, requests), (expected, pages), "{q}");
        }
        let (keep, rx) = std::sync::mpsc::sync_channel(1);
        let first = (0..250).map(|i| root.join(format!("file{i}.txt"))).collect();
        let mut rest = Vec::new();
        crate::search_expr::scan_after("file", vec![root.clone()], rx, |batch| match batch {
            Batch::Rows(rows) => rest.extend(rows.into_iter().map(|r| r.name)),
            Batch::Status(_, true) => keep.try_send(()).unwrap(),
            _ => {}
        }, query_row, true, true, first).unwrap();
        drop(keep);
        assert_eq!(rest, ["file250.txt"]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        drop(tx);
        scan("ext:txt", Some(root.clone()), rx, |_| panic!("stale result"), query_row, true, true).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn fallback_walk_search(root: &std::path::Path, query: &str, max_results: usize, max_dirs: usize) -> Vec<FileRow> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(root.to_path_buf());
        let mut out = Vec::new();
        let mut visited = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_millis(2500);
        while let Some(dir) = queue.pop_front() {
            if visited >= max_dirs || out.len() >= max_results || std::time::Instant::now() > deadline {
                break;
            }
            visited += 1;
            for ent in scan_dir_find_first_ex(&dir) {
                let is_dir = ent.is_dir;
                let is_reparse = ent.is_reparse;
                let matched = ent.name.to_lowercase().contains(&q);
                let sub_path = if is_dir && !is_reparse { Some(dir.join(&ent.name)) } else { None };
                if matched {
                    out.push(fast_entry_to_file_row(&dir, ent));
                    if out.len() >= max_results {
                        break;
                    }
                }
                if let Some(sp) = sub_path && visited + queue.len() < max_dirs {
                    queue.push_back(sp);
                }
            }
        }
        out
    }

    /// Parallel low-priority streaming subfolder search using `FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH`.
    /// Streams incremental batches to the UI as matches are found and stops immediately when `cancel` is set.
    #[allow(clippy::too_many_arguments)]
    fn spawn_parallel_streaming_walk_search(
        root: PathBuf,
        query: String,
        max_results: usize,
        max_dirs: usize,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        tab_id: u64,
        req_gen: u64,
        pane: PaneId,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
    ) {
        let _ = std::thread::Builder::new()
            .name("luma-walk-coord".into())
            .spawn(move || {
                use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
                let q = Arc::new(query.trim().to_lowercase());
                if q.is_empty() || cancel.load(Ordering::Relaxed) {
                    return;
                }
                let queue = Arc::new(Mutex::new(std::collections::VecDeque::from([root])));
                let visited = Arc::new(AtomicUsize::new(0));
                let total_found = Arc::new(AtomicUsize::new(0));
                let active_workers = Arc::new(AtomicUsize::new(0));
                let first_batch_sent = Arc::new(AtomicBool::new(false));
                let deadline = std::time::Instant::now() + Duration::from_millis(6000);
                let worker_count = std::thread::available_parallelism()
                    .map(|n| n.get().clamp(2, 4))
                    .unwrap_or(2);
                let mut handles = Vec::with_capacity(worker_count);
                for wi in 0..worker_count {
                    let q_c = Arc::clone(&q);
                    let queue_c = Arc::clone(&queue);
                    let visited_c = Arc::clone(&visited);
                    let found_c = Arc::clone(&total_found);
                    let active_c = Arc::clone(&active_workers);
                    let first_c = Arc::clone(&first_batch_sent);
                    let cancel_c = Arc::clone(&cancel);
                    let events_c = Arc::clone(&events);
                    if let Ok(h) = std::thread::Builder::new()
                        .name(format!("luma-walk-{wi}"))
                        .spawn(move || {
                            unsafe {
                                use windows::Win32::System::Threading::{
                                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                                };
                                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                            }
                            let mut local_batch: Vec<FileRow> = Vec::with_capacity(16);
                            let mut last_flush = std::time::Instant::now();
                            loop {
                                if cancel_c.load(Ordering::Relaxed)
                                    || std::time::Instant::now() > deadline
                                    || found_c.load(Ordering::Relaxed) >= max_results
                                {
                                    break;
                                }
                                let next_dir = {
                                    let mut guard = queue_c.lock().unwrap_or_else(|e| e.into_inner());
                                    if let Some(d) = guard.pop_front() {
                                        active_c.fetch_add(1, Ordering::AcqRel);
                                        Some(d)
                                    } else {
                                        None
                                    }
                                };
                                let Some(dir) = next_dir else {
                                    if active_c.load(Ordering::Acquire) == 0 {
                                        break;
                                    }
                                    std::thread::sleep(Duration::from_millis(4));
                                    continue;
                                };
                                if visited_c.fetch_add(1, Ordering::Relaxed) < max_dirs {
                                    let mut subdirs = Vec::new();
                                    for ent in scan_dir_find_first_ex(&dir) {
                                        if cancel_c.load(Ordering::Relaxed) {
                                            break;
                                        }
                                        let is_dir = ent.is_dir;
                                        let is_reparse = ent.is_reparse;
                                        let matched = ent.name.to_lowercase().contains(q_c.as_str());
                                        if is_dir && !is_reparse {
                                            subdirs.push(dir.join(&ent.name));
                                        }
                                        if matched {
                                            let prev = found_c.fetch_add(1, Ordering::Relaxed);
                                            if prev < max_results {
                                                local_batch.push(fast_entry_to_file_row(&dir, ent));
                                            } else {
                                                break;
                                            }
                                        }
                                    }
                                    if !subdirs.is_empty() && !cancel_c.load(Ordering::Relaxed) {
                                        let mut guard = queue_c.lock().unwrap_or_else(|e| e.into_inner());
                                        let v = visited_c.load(Ordering::Relaxed);
                                        for sd in subdirs {
                                            if v + guard.len() >= max_dirs {
                                                break;
                                            }
                                            guard.push_back(sd);
                                        }
                                    }
                                }
                                active_c.fetch_sub(1, Ordering::AcqRel);
                                if !local_batch.is_empty()
                                    && (local_batch.len() >= 16 || last_flush.elapsed() >= Duration::from_millis(120))
                                    && !cancel_c.load(Ordering::Relaxed)
                                {
                                    let append = first_c.swap(true, Ordering::AcqRel);
                                    let entries = std::mem::take(&mut local_batch);
                                    emit(
                                        &events_c,
                                        hwnd_raw,
                                        WorkerEvent::SearchResults {
                                            tab_id,
                                            req_gen,
                                            pane,
                                            entries,
                                            warming_hint: true,
                                            append,
                                        },
                                    );
                                    last_flush = std::time::Instant::now();
                                }
                            }
                            if !local_batch.is_empty() && !cancel_c.load(Ordering::Relaxed) {
                                let append = first_c.swap(true, Ordering::AcqRel);
                                emit(
                                    &events_c,
                                    hwnd_raw,
                                    WorkerEvent::SearchResults {
                                        tab_id,
                                        req_gen,
                                        pane,
                                        entries: local_batch,
                                        warming_hint: true,
                                        append,
                                    },
                                );
                            }
                        })
                    {
                        handles.push(h);
                    }
                }
                for h in handles {
                    let _ = h.join();
                }
                if !cancel.load(Ordering::Relaxed) {
                    let append = first_batch_sent.swap(true, Ordering::AcqRel);
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::SearchResults {
                            tab_id,
                            req_gen,
                            pane,
                            entries: Vec::new(),
                            warming_hint: false,
                            append,
                        },
                    );
                }
            });
    }

    fn friendly_error(err: &Error) -> String {
        match err {
            Error::AccessDenied => "没有权限访问此位置。".to_string(),
            Error::Offline => "该驱动器或网络共享当前离线。".to_string(),
            Error::NotFound => "找不到指定的文件或文件夹。".to_string(),
            Error::NotDirectory => "目标路径不是文件夹。".to_string(),
            Error::StaleReference => "该位置已更改或被移动，请返回上一级重试。".to_string(),
            Error::PreviewUnavailable => "当前预览组件不可用。".to_string(),
            Error::PreviewTooLarge => "文件体积超出预览上限，请直接用默认应用打开。".to_string(),
            Error::Conflict => "目标位置已存在同名项目（拒绝覆盖）。".to_string(),
            Error::Cancelled => "操作已取消。".to_string(),
            Error::ArchiveStaging { staging, cause } => {
                format!(
                    "归档发布失败且暂存清理未完成，请核对残留路径 {}（原因：{}）",
                    staging.display(),
                    friendly_error(cause)
                )
            }
            Error::MoveInterrupted { destination_staging, source_backup } => {
                if let Some(sb) = source_backup {
                    format!(
                        "跨盘移动意外中断，请核对目标暂存 {} 与源卷备份 {}",
                        destination_staging.display(),
                        sb.display()
                    )
                } else {
                    format!("跨盘移动意外中断，已保留暂存目录：{}", destination_staging.display())
                }
            }
            other => {
                let raw = other.to_string();
                let low = raw.to_ascii_lowercase();
                if low.contains("storage provider") {
                    "暂不支持此操作".to_string()
                } else if low.contains("unsupported") || low.contains("not support") {
                    "当前文件格式或位置暂不支持此操作。".to_string()
                } else if low.contains("already exists") {
                    "目标位置已存在同名项目。".to_string()
                } else if low.contains("invalid") && low.contains("name") {
                    "文件名包含系统不支持的字符。".to_string()
                } else if low.contains("cancel") {
                    "操作已取消。".to_string()
                } else {
                    format!("操作未能完成：{raw}")
                }
            }
        }
    }

    pub(super) fn shortcut_link_name(source: &Path, index: u32) -> Option<String> {
        let name = source.file_name()?.to_string_lossy();
        if name.is_empty() {
            return None;
        }
        let suffix = if index <= 1 { String::new() } else { format!(" ({index})") };
        Some(format!("{name} - 快捷方式{suffix}.lnk"))
    }

    pub(super) fn shortcut_error_code(error: &Error) -> i32 {
        match error {
            Error::Io(io) => io.raw_os_error().unwrap_or(-1),
            Error::AccessDenied => 5,
            Error::Conflict => 80,
            Error::Windows(code) => *code as i32,
            _ => -1,
        }
    }

    fn create_shortcuts_batch(
        browser: &Browser,
        sources: &[PathBuf],
        dest_dir: &Path,
    ) -> (usize, Vec<(String, String, i32)>) {
        let mut created = 0usize;
        let mut failed = Vec::new();
        if !dest_dir.is_dir() {
            failed.push(("目标文件夹".to_string(), "目标位置不是可用文件夹。".to_string(), 3));
            return (created, failed);
        }
        for source in sources {
            let display = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| source.display().to_string());
            if !source.is_absolute() || std::fs::symlink_metadata(source).is_err() {
                failed.push((display, "源文件或文件夹不存在。".to_string(), 2));
                continue;
            }
            let mut link_created = false;
            let mut last_error: Option<Error> = None;
            for index in 1..=999u32 {
                let Some(link_name) = shortcut_link_name(source, index) else {
                    failed.push((display.clone(), "无法为该项目创建快捷方式。".to_string(), -1));
                    link_created = true;
                    break;
                };
                let link = dest_dir.join(&link_name);
                match browser
                    .create_shortcut(link, source.clone())
                    .and_then(wait_result)
                {
                    Ok(()) => {
                        created += 1;
                        link_created = true;
                        break;
                    }
                    Err(Error::Io(io)) if io.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => {
                        last_error = Some(error);
                        break;
                    }
                }
            }
            if !link_created {
                let reason = last_error
                    .as_ref()
                    .map(|e| {
                        if matches!(e, Error::Io(io) if io.kind() == std::io::ErrorKind::AlreadyExists) {
                            "同名快捷方式过多，未覆盖已有项目。".to_string()
                        } else {
                            friendly_error(e)
                        }
                    })
                    .unwrap_or_else(|| "创建快捷方式失败。".to_string());
                let code = last_error.as_ref().map(shortcut_error_code).unwrap_or(-1);
                failed.push((display, reason, code));
            }
        }
        (created, failed)
    }

    fn summarize_batch_results(results: &[ItemResult]) -> (usize, usize, usize, Option<String>) {
        let mut done = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut first_err: Option<String> = None;
        for r in results {
            match r {
                ItemResult::Done { .. } => done += 1,
                ItemResult::Skipped => skipped += 1,
                ItemResult::Failed(e) => {
                    failed += 1;
                    if first_err.is_none() {
                        first_err = Some(friendly_error(e));
                    }
                }
                ItemResult::NotAttempted => {
                    failed += 1;
                    if first_err.is_none() {
                        first_err = Some("部分项目未执行".to_string());
                    }
                }
            }
        }
        (done, skipped, failed, first_err)
    }

    use platform_win32::open_with::{self as programs, Destination, Program};
    type OpenFile = file_engine::operations::Target;

    #[derive(Default)]
    struct OpenVault {
        generation: u64,
        next: u64,
        path: PathBuf,
        file: Option<OpenFile>,
        remember: bool,
        ids: HashMap<String, u64>,
        rows: HashMap<u64, (Program, Option<OpenWithToken>, std::time::Instant)>,
    }

    type SharedOpenVault = Arc<Mutex<OpenVault>>;

    impl OpenVault {
        fn reset(&mut self) {
            self.generation = self.generation.wrapping_add(1);
            self.ids.clear();
            self.rows.clear();
            self.file = None;
            self.path.clear();
        }

        fn insert(&mut self, app: Program, token: Option<OpenWithToken>, picked: bool) -> Option<u64> {
            let key = app.key();
            let id = if let Some(&id) = self.ids.get(&key) {
                if !picked { return None; }
                id
            } else {
                self.next += 1;
                self.ids.insert(key, self.next);
                self.next
            };
            self.rows.insert(id, (app, token, std::time::Instant::now()));
            Some(id)
        }
    }

    fn should_list(recent: bool, recommended: bool, default: bool) -> bool {
        recent || recommended || default
    }

    #[test]
    fn open_with_initial_rows_and_vault_never_reuse_a_stale_selection() {
        assert!(!should_list(false, false, false));
        for flags in [(true, false, false), (false, true, false), (false, false, true)] {
            assert!(should_list(flags.0, flags.1, flags.2));
        }
        let mut v = OpenVault::default();
        let app = Program::handler("Editor.View", "Editor").unwrap();
        let id = v.insert(app.clone(), None, false).unwrap();
        assert_eq!(v.insert(app.clone(), None, false), None);
        assert_eq!(v.insert(app.clone(), None, true), Some(id));
        let version = v.generation;
        v.reset();
        assert_ne!(version, v.generation);
        assert!(v.rows.is_empty());
        assert_ne!(v.insert(app, None, true), Some(id));
    }

    fn list_open_programs(
        browser: &Browser, vault: &SharedOpenVault, path: PathBuf, file: OpenFile, no_association: bool,
        events: &Arc<Mutex<Vec<WorkerEvent>>>, hwnd: isize,
    ) {
        let started = std::time::Instant::now();
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
        let recent = programs::recent(ext);
        let can_remember = programs::remember_allowed(&path);
        let (choices, local_exe_status) = match browser.list_open_with(file.clone()).and_then(|r| r.wait(Duration::from_secs(4))) {
            Ok(Some(rows)) => (Some(rows), None),
            Ok(None) => (None, Some("获取推荐程序超时，可选择其他应用".into())),
            Err(e) => (None, Some(friendly_error(&e))),
        };
        let mut candidates = Vec::new();
        let mut default_app_name = None;
        let mut all = Vec::new();
        if let Some(choices) = choices {
            default_app_name = choices.default_app.and_then(|a| a.display_name);
            for ch in choices.applications {
                let Some(name) = ch.token.handler_name() else { continue; };
                let used = recent.iter().any(|app| app.key().eq_ignore_ascii_case(name));
                if !should_list(used, ch.recommended, ch.is_default) { continue; }
                let Some(app) = Program::handler(name, &ch.display_name) else { continue; };
                all.push((app, Some(ch.token), ch.icon, ch.recommended, ch.is_default));
            }
        }
        for app in &recent {
            if !matches!(app.destination, Destination::Handler(_)) && !all.iter().any(|(p, ..)| p.key() == app.key()) {
                all.push((app.clone(), None, None, false, false));
            }
        }
        let rank = |app: &Program| recent.iter().position(|p| p.key() == app.key());
        all.sort_by_key(|(app, ..)| rank(app).unwrap_or(usize::MAX));
        let mut state = vault.lock().unwrap_or_else(|e| e.into_inner());
        state.reset();
        state.path = path.clone();
        state.file = Some(file);
        state.remember = can_remember;
        let mut icons = Vec::new();
        for (app, token, resource, recommended, is_default) in all {
            let Some(row_id) = state.insert(app.clone(), token, false) else { continue; };
            icons.push((row_id, resource, app.clone()));
            candidates.push(OpenWithRowUi {
                row_id, used: rank(&app).is_some(), icon: None, recommended, is_default,
                search_alias: app.search_alias(), display_name: app.label, more: false, can_remember,
            });
        }
        let generation = state.generation;
        drop(state);
        tracing::debug!(action = "open_with_ready", count = candidates.len(), ms = started.elapsed().as_millis() as u64, "luma document handler");
        emit(events, hwnd, WorkerEvent::OpenWithReady(OpenWithModalState {
            chooser: Default::default(),
            file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            extension: if ext.is_empty() { String::new() } else { format!(".{ext}") },
            file_path: path, default_app_name, candidates, no_association, stale_token: false, local_exe_status,
        }));
        if icons.is_empty() { return; }
        let events = Arc::clone(events);
        let vault = Arc::clone(vault);
        let browser = browser.clone();
        // 先显示名单，再按本次选择器的行号回填图标。
        let launch = std::thread::Builder::new().name("luma-open-icons".into()).spawn(move || {
            for (row_id, resource, app) in icons {
                if vault.lock().unwrap_or_else(|e| e.into_inner()).generation != generation { return; }
                let icon = resource.and_then(|icon| browser.open_app_icon(icon, 40).ok())
                    .and_then(|req| req.wait(Duration::from_millis(180)).ok().flatten())
                    .map(|image| (image.width, image.height, image.bgra)).or_else(|| app.icon());
                if let Some(icon) = icon {
                    emit(&events, hwnd, WorkerEvent::OpenWithIcon { row_id, icon });
                }
            }
        });
        if launch.is_err() { tracing::debug!(action = "open_with_icons_unavailable"); }
    }

    fn more_programs(
        events: &Arc<Mutex<Vec<WorkerEvent>>>, hwnd: isize, vault: &SharedOpenVault, path: PathBuf, pick: Option<isize>,
    ) {
        let (generation, can_remember) = {
            let state = vault.lock().unwrap_or_else(|e| e.into_inner());
            if state.path != path || state.file.is_none() {
                emit(events, hwnd, WorkerEvent::OpenWithStale);
                return;
            }
            (state.generation, state.remember)
        };
        let reply = Arc::clone(events);
        let vault = Arc::clone(vault);
        let request_path = path.clone();
        let launch = std::thread::Builder::new().name("luma-open-apps".into()).spawn(move || {
            let current = || vault.lock().unwrap_or_else(|e| e.into_inner()).generation == generation;
            let mut rows = Vec::new();
            let mut insert = |app: Program| {
                let row_id = {
                    let mut state = vault.lock().unwrap_or_else(|e| e.into_inner());
                    if state.generation != generation { return false; }
                    let Some(id) = state.insert(app.clone(), None, pick.is_some()) else { return true; };
                    id
                };
                let row = OpenWithRowUi {
                    row_id, icon: app.icon(), search_alias: app.search_alias(), display_name: app.label, can_remember, used: false,
                    recommended: false, is_default: false, more: pick.is_none(),
                };
                if !current() { return false; }
                if pick.is_some() {
                    emit(&reply, hwnd, WorkerEvent::OpenWithPicked { path: path.clone(), row });
                } else {
                    rows.push(row);
                    if rows.len() >= 12 {
                        emit(&reply, hwnd, WorkerEvent::OpenWithMore {
                            path: path.clone(), rows: std::mem::take(&mut rows), done: false,
                        });
                    }
                }
                true
            };
            if let Some(owner) = pick {
                match programs::pick(owner) {
                    Ok(Some(app)) => { insert(app); }
                    Ok(None) if current() => emit(&reply, hwnd, WorkerEvent::OpenWithCancelled),
                    Err(e) if current() => emit(&reply, hwnd, WorkerEvent::LocalExeFeedback(e)),
                    _ => {}
                }
            } else {
                let result = programs::installed(insert);
                if current() {
                    emit(&reply, hwnd, WorkerEvent::OpenWithMore { path, rows, done: true });
                    if let Err(e) = result { emit(&reply, hwnd, WorkerEvent::LocalExeFeedback(e)); }
                }
            }
        });
        if launch.is_err() {
            if pick.is_none() {
                emit(events, hwnd, WorkerEvent::OpenWithMore { path: request_path, rows: Vec::new(), done: true });
            }
            emit(events, hwnd, WorkerEvent::LocalExeFeedback("无法启动应用选择线程".into()));
        }
    }

    enum Preferred {
        System,
        Started,
        Uncertain,
    }

    fn run_selected(
        browser: &Browser, file: OpenFile, app: &Program, token: Option<OpenWithToken>,
    ) -> Result<Preferred, String> {
        if !app.validate() { return Err("程序已变化或不可用，请重新选择".into()); }
        let request = match &app.destination {
            Destination::Desktop(path, _) => {
                let program = browser.resolve_file_target(path.clone()).and_then(|r| r.wait(Duration::from_secs(3)))
                    .map_err(|e| friendly_error(&e))?.ok_or("所选应用定位超时")?;
                let token = browser.inspect_open_program(program).and_then(|r| r.wait(Duration::from_secs(3)))
                    .map_err(|e| friendly_error(&e))?.ok_or("所选应用验证超时")?.token;
                if !app.validate() { return Err("所选应用已变化，请重新选择".into()); }
                browser.open_with_program(file, token).and_then(|r| r.wait(Duration::from_secs(4))).map(|pid| pid.map(|_| ()))
            }
            Destination::Handler(name) => {
                let token = if let Some(token) = token { token } else {
                    let choices = browser.list_open_with(file).and_then(|r| r.wait(Duration::from_secs(4)))
                        .map_err(|e| friendly_error(&e))?.ok_or("重新验证关联超时")?;
                    choices.applications.into_iter().find(|candidate| candidate.token.handler_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))).ok_or("应用不再关联此文件类型")?.token
                };
                browser.open_with_choice(token).and_then(|r| r.wait(Duration::from_secs(4)))
            }
            Destination::Package(id) => browser.open_with_package(file, id.clone()).and_then(|r| r.wait(Duration::from_secs(4))),
        };
        match request {
            Ok(Some(())) => Ok(Preferred::Started),
            Ok(None) | Err(Error::OutcomeUnknown) => Ok(Preferred::Uncertain),
            Err(e) => Err(friendly_error(&e)),
        }
    }

    fn open_preferred(browser: &Browser, file: OpenFile, path: &Path) -> Result<Preferred, String> {
        let Some(app) = programs::preferred(path)? else { return Ok(Preferred::System); };
        let result = run_selected(browser, file, &app, None)?;
        if matches!(result, Preferred::Started) {
            let _ = programs::record_success(path, &app, false);
        }
        Ok(result)
    }

    fn confirm_program(browser: &Browser, vault: &SharedOpenVault, row_id: u64, remember: bool) -> WorkerEvent {
        let (app, token, file, path, allowed) = {
            let mut state = vault.lock().unwrap_or_else(|e| e.into_inner());
            let Some((app, token, created)) = state.rows.remove(&row_id) else { return WorkerEvent::OpenWithStale; };
            let Some(file) = state.file.take() else { return WorkerEvent::OpenWithStale; };
            let path = state.path.clone();
            state.reset();
            if created.elapsed() > Duration::from_secs(300) { return WorkerEvent::OpenWithStale; }
            (app, token, file, path, state.remember)
        };
        if remember && (!allowed || !programs::remember_allowed(&path)) {
            return WorkerEvent::Toast("该文件不支持记住打开方式，请选择仅一次".into());
        }
        let msg = match run_selected(browser, file, &app, token) {
            Ok(Preferred::Started) => match programs::record_success(&path, &app, remember) {
                Ok(()) if remember => "已启动应用，已保存 Luma 打开方式".into(),
                Ok(()) => "已启动所选应用".into(),
                Err(_) if remember => "已启动应用，但无法保存 Luma 打开方式".into(),
                Err(_) => "已启动应用，使用记录未保存".into(),
            },
            Ok(Preferred::Uncertain) => "启动结果待确认，未重复打开或更改偏好".into(),
            Ok(Preferred::System) => "所选程序不可用".into(),
            Err(e) => e,
        };
        WorkerEvent::Toast(msg)
    }

    fn start_places_worker(browser: Browser, events: Arc<Mutex<Vec<WorkerEvent>>>, hwnd_raw: isize) -> mpsc::SyncSender<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new().name("luma-places".into()).spawn(move || {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
            while rx.recv().is_ok() {
                if let Ok(req) = browser.get_places()
                    && let Ok(Some(places)) = req.wait(Duration::from_secs(3))
                {
                    let mut quick = Vec::new();
                    let mut drives = Vec::new();
                    for p in places {
                        match p {
                            Place::KnownFolder(kf) => {
                                if let Ok(r) = browser.resolve_location(Locator::KnownFolder(kf))
                                    && let Ok(Some(l)) = r.wait(Duration::from_secs(2))
                                {
                                    quick.push(SidebarPlace {
                                        label: known_folder_label(kf).to_string(),
                                        path: l.path().to_string_lossy().into_owned(),
                                        is_drive: false,
                                        free_hint: String::new(),
                                        used_ratio: 0.0,
                                    });
                                }
                            }
                            Place::Drive(ch) => {
                                let (dname, _, free_hint, used_ratio) = resolve_drive_info(ch);
                                drives.push(SidebarPlace {
                                    label: dname,
                                    path: format!("{ch}:\\"),
                                    is_drive: true,
                                    free_hint,
                                    used_ratio,
                                });
                            }
                        }
                    }
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::PlacesLoaded {
                            places: quick,
                            drives,
                        },
                    );
                }
            }
            if com { unsafe { CoUninitialize(); } }
        });
        if thread.is_err() { tracing::warn!("places_worker_unavailable"); }
        tx
    }

    fn directory_rows(loc: &LocationRef, raw: Vec<file_engine::DirectoryEntry>) -> Vec<FileRow> {
        raw.into_iter()
            .map(|e| {
                let full_path = loc.path().join(&e.name);
                let created_disp = format_sys_time(e.created).1;
                let (mod_ep, mod_disp) = format_sys_time(e.modified);
                let ftype = file_type_label(&e.display_name, e.is_directory);
                let cloud = crate::cloud::classify(e.attributes, e.reparse_tag);
                FileRow {
                    id: full_path.to_string_lossy().into_owned(),
                    name: e.display_name,
                    full_path,
                    is_dir: e.is_directory,
                    file_type: ftype,
                    size_bytes: e.size,
                    size_display: format_size(e.size, e.is_directory),
                    modified_epoch: mod_ep,
                    modified_display: mod_disp,
                    created_display: created_disp,
                    cloud,
                    cloud_placeholder: cloud.is_some_and(crate::cloud::Status::remote) || e.attributes & (SIZE_SKIP & !0x400) != 0,
                    tag: None,
                    drive_used_ratio: None,
                }
            })
            .collect()
    }

    mod share_read { include!("share_read.rs"); }

    fn wait_navigation<T>(req: file_engine::Request<T>, seconds: u64, stale: impl Fn() -> bool) -> Result<Option<T>, Error> {
        let end = std::time::Instant::now() + Duration::from_secs(seconds);
        loop {
            if stale() {
                req.cancel();
                return Err(Error::Cancelled);
            }
            let remaining = end.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() { return Ok(None); }
            if let Some(value) = req.wait(remaining.min(Duration::from_millis(24)))? {
                return Ok(Some(value));
            }
        }
    }

    // 过期时释放 Request，触发引擎的协作取消。
    fn wait_preview<T>(request: file_engine::Request<T>, epoch: &std::sync::atomic::AtomicU64,
        generation: u64, timeout: Duration) -> Result<Option<T>, Error> {
        let start = std::time::Instant::now();
        loop {
            if epoch.load(std::sync::atomic::Ordering::Acquire) != generation {
                tracing::debug!(target:"luma_files::pages",generation,"取消旧预览");
                return Err(Error::Cancelled);
            }
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() { return Ok(None); }
            let value = request.wait(remaining.min(Duration::from_millis(24)))?;
            if value.is_some() { return Ok(value); }
        }
    }

    fn worker_loop(
        rx: Receiver<WorkerCmd>,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
        latest_gens: Arc<Mutex<HashMap<(u64, PaneId), u64>>>,
        active_transfers: Arc<std::sync::atomic::AtomicUsize>,
        transfer_flags: Arc<Mutex<TransferFlags>>,
        transfer_agg: TransferAggMap,
    ) {
        let next_transfer = || {
            transfer_flags.lock().unwrap_or_else(|e| e.into_inner())
                .next_job(active_transfers.load(std::sync::atomic::Ordering::Acquire))
        };
        let browser = match Browser::start() {
            Ok(b) => b.with_folder_sizes(size_index()),
            Err(e) => {
                emit(
                    &events,
                    hwnd_raw,
                    WorkerEvent::Toast(format!("文件引擎初始化失败：{e}")),
                );
                return;
            }
        };

        let backup_epoch = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let undo_log = Arc::new(Mutex::new(UndoStack::default()));
        // 撤销栈仅属于当前会话，恢复与备份仍由独立日志管理。
        // Silent background per-volume MFT+USN engines (zero UI jargon!)
        let mut mft_engines: HashMap<char, Engine> = HashMap::new();
        let mut pending_index_drives: std::collections::VecDeque<char> = std::collections::VecDeque::new();
        let mut building_drives: std::collections::HashSet<char> = std::collections::HashSet::new();
        let mut active_searches: HashMap<(u64, PaneId), (u64, String, Option<PathBuf>)> = HashMap::new();
        let mut query_pages = HashMap::<(u64, PaneId), (u64, std::sync::mpsc::SyncSender<()>)>::new();
        let mut active_walk_cancels: HashMap<(u64, PaneId), Arc<std::sync::atomic::AtomicBool>> = HashMap::new();
        let mut pane_locs: HashMap<(u64, PaneId), LocationRef> = HashMap::new();
        let mut pane_tab_ids: HashMap<PaneId, u64> = HashMap::new();
        let mut pane_watches: HashMap<(u64, PaneId), WatchSubscription> = HashMap::new();
        let open_vault = SharedOpenVault::default();
        let mut next_req_id: u64 = 1;
        let mut include_hidden = false;
        let mut include_system = false;

        // r225: Bounded next-level directory prefetch LRU cache (max 64 dirs / 5000 rows / 30s TTL).
        struct PrefetchDirCache {
            entries: HashMap<String, (std::time::Instant, Vec<FileRow>, bool)>,
            order: std::collections::VecDeque<String>,
            total_rows: usize,
        }
        impl PrefetchDirCache {
            const MAX_DIRS: usize = 64;
            const MAX_ROWS: usize = 5000;
            const TTL: Duration = Duration::from_secs(30);
            fn new() -> Self {
                Self {
                    entries: HashMap::new(),
                    order: std::collections::VecDeque::new(),
                    total_rows: 0,
                }
            }
            fn is_fresh(&self, key: &str) -> bool {
                self.entries
                    .get(key)
                    .is_some_and(|(ts, _, _)| ts.elapsed() < Self::TTL)
            }
            fn get_fresh(&mut self, key: &str) -> Option<(Vec<FileRow>, bool)> {
                let fresh = self.is_fresh(key);
                if !fresh {
                    self.invalidate(key);
                    return None;
                }
                if let Some(pos) = self.order.iter().position(|k| k == key) {
                    self.order.remove(pos);
                    self.order.push_back(key.to_string());
                }
                self.entries.get(key).map(|(_, rows, complete)| (rows.clone(), *complete))
            }
            fn invalidate(&mut self, key: &str) {
                if let Some((_, rows, _)) = self.entries.remove(key) {
                    self.total_rows = self.total_rows.saturating_sub(rows.len());
                }
                if let Some(pos) = self.order.iter().position(|k| k == key) {
                    self.order.remove(pos);
                }
            }
            fn insert(&mut self, key: String, rows: Vec<FileRow>, complete: bool) {
                if rows.len() > 600 {
                    return;
                }
                self.invalidate(&key);
                self.total_rows += rows.len();
                self.entries.insert(key.clone(), (std::time::Instant::now(), rows, complete));
                self.order.push_back(key);
                while self.entries.len() > Self::MAX_DIRS || self.total_rows > Self::MAX_ROWS {
                    let Some(oldest) = self.order.pop_front() else {
                        break;
                    };
                    if let Some((_, old_rows, _)) = self.entries.remove(&oldest) {
                        self.total_rows = self.total_rows.saturating_sub(old_rows.len());
                    }
                }
            }
            fn clear(&mut self) {
                self.entries.clear();
                self.order.clear();
                self.total_rows = 0;
            }
        }
        let prefetch_cache = std::cell::RefCell::new(PrefetchDirCache::new());
        let places_tx = start_places_worker(browser.clone(), events.clone(), hwnd_raw);
        let is_pane_gen_stale = |tab_id: u64, pane: PaneId, req_gen: u64| -> bool {
            if req_gen == 0 {
                return false;
            }
            let latest = latest_gens
                .lock()
                .ok()
                .and_then(|g| g.get(&(tab_id, pane)).copied())
                .unwrap_or(0);
            latest != 0 && latest != req_gen
        };

        let (workspace_tx, workspace_rx) = mpsc::sync_channel::<Box<dyn FnOnce() + Send>>(32);
        let gallery_events=events.clone();
        std::thread::spawn(move || {
            loop {
                match workspace_rx.recv_timeout(std::time::Duration::from_millis(750)) {
                    Ok(job)=>job(),
                    Err(mpsc::RecvTimeoutError::Disconnected)=>break,
                    Err(mpsc::RecvTimeoutError::Timeout)=>{
                        if workspace::gallery::needs_refresh(){
                            emit(&gallery_events,hwnd_raw,WorkerEvent::GalleryChanged);
                        }
                    }
                }
            }
        });
        let devices = std::cell::RefCell::new(HashMap::<(u64, PaneId), portable::Load>::new());
        let shares = std::cell::RefCell::new(HashMap::<(u64, PaneId), share_read::Load>::new());
        let load_pane = |tab_id: u64,
                         req_gen: u64,
                         pane: PaneId,
                         path_str: &str,
                         select_file: Option<String>,
                         include_hidden: bool,
                         include_system: bool,
                         browser: &Browser,
                         pane_locs: &mut HashMap<(u64, PaneId), LocationRef>,
                         pane_tab_ids: &mut HashMap<PaneId, u64>,
                         pane_watches: &mut HashMap<(u64, PaneId), WatchSubscription>,
                         next_req_id: &mut u64,
                         events: &Arc<Mutex<Vec<WorkerEvent>>>| {
            if is_pane_gen_stale(tab_id, pane, req_gen) {
                return;
            }
            if tab_id != 0 {
                pane_tab_ids.insert(pane, tab_id);
            }
            if let Some(old_w) = pane_watches.remove(&(tab_id, pane)) {
                old_w.cancel();
            }

            devices.borrow_mut().remove(&(tab_id, pane));
            shares.borrow_mut().remove(&(tab_id, pane));
            if Browser::is_share_path(Path::new(path_str)) {
                let refresh = pane_locs.get(&(tab_id, pane)).is_some_and(|loc|
                    loc.path().to_string_lossy().eq_ignore_ascii_case(path_str));
                if !refresh { pane_locs.remove(&(tab_id, pane)); }
                let options = ListOptions { sort: DirectorySort::Name, descending: false,
                    folders_first: true, include_hidden, include_system };
                match share_read::Load::start(browser, req_gen, path_str, select_file, options) {
                    Ok(mut load) => {
                        if refresh { load.keep_visible_until_complete(); }
                        shares.borrow_mut().insert((tab_id, pane), load);
                    }
                    Err(e) => emit(events, hwnd_raw, WorkerEvent::PaneLoaded {
                        tab_id, pane, req_gen, path: path_str.into(), entries: vec![],
                        select_file: None, done: true, error: Some(friendly_error(&e)),
                    }),
                }
                return;
            }
            if crate::state::portable_path(path_str) {
                pane_locs.remove(&(tab_id, pane));
                match portable::Load::start(browser, path_str, req_gen, select_file.clone()) {
                    Ok(load) => { devices.borrow_mut().insert((tab_id, pane), load); }
                    Err(error) => emit(events, hwnd_raw, WorkerEvent::PaneLoaded {
                        done: true, tab_id, req_gen, pane, path: path_str.into(),
                        entries: vec![], select_file, error: Some(error),
                    }),
                }
                return;
            }
            if crate::state::workspace_label(path_str).is_some() {
                pane_locs.remove(&(tab_id, pane));
                let path = path_str.to_string();
                let gens = latest_gens.clone();
                let queue = events.clone();
                let reader = browser.clone();
                let job = move || {
                    let stale = || req_gen != 0 && gens.lock().is_ok_and(|g| g.get(&(tab_id,pane)).is_some_and(|v| *v != req_gen));
                    if stale() { return; }
                    let entries = workspace::load(&reader, &path, stale, |rows| {
                        emit(&queue, hwnd_raw, WorkerEvent::PaneLoaded {
                            done:false,tab_id,req_gen,pane,path:path.clone(),entries:rows.to_vec(),
                            select_file:select_file.clone(),error:None,
                        });
                    },|months|emit(&queue,hwnd_raw,WorkerEvent::GalleryMonths{tab_id,pane,req_gen,months}));
                    if stale() { return; }
                    tracing::debug!(target:"luma_files::workspace",count=entries.len(),page=?crate::state::workspace_label(&path),"工作区已加载");
                    emit(&queue, hwnd_raw, WorkerEvent::PaneLoaded {
                        done:true,tab_id,req_gen,pane,path,entries,select_file,error:None,
                    });
                };
                if workspace_tx.try_send(Box::new(job)).is_err() {
                    emit(events,hwnd_raw,WorkerEvent::PaneLoaded { done:true,tab_id,req_gen,pane,
                        path:path_str.into(),entries:vec![],select_file:None,error:Some("工作区正忙，请刷新重试".into()) });
                }
                return;
            }

            if let Some((arch_path, inner_dir)) = crate::state::parse_archive_virtual_path(&path_str) {
                let canon = crate::state::format_archive_virtual_path(&arch_path, &inner_dir);
                match super::list_archive_virtual_dir(&arch_path, &inner_dir) {
                    Ok(rows) => emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: canon,
                            entries: rows,
                            select_file,
                            error: None,
                        },
                    ),
                    Err(err_msg) => emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: canon,
                            entries: Vec::new(),
                            select_file,
                            error: Some(err_msg),
                        },
                    ),
                }
                return;
            }
            let low_p = path_str.trim().to_ascii_lowercase();
            if low_p == "shell:recyclebinfolder"
                || low_p == "shell:recyclebin"
                || low_p.contains("645ff040-5081-101b-9f08-00aa002f954e")
            {
                let rows = enumerate_known_shell_folder_items(true);
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
                        done: true,
                        tab_id,
                        req_gen,
                        pane,
                        path: "shell:RecycleBinFolder".to_string(),
                        entries: rows,
                        select_file,
                        error: None,
                    },
                );
                return;
            }
            if path_str.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
                let sink = events.clone();
                let generations = latest_gens.clone();
                let finish = move |result: Result<Vec<FileRow>, &'static str>| {
                    let current = generations.lock().ok()
                        .and_then(|g| g.get(&(tab_id, pane)).copied()).unwrap_or(0);
                    if req_gen != 0 && current != 0 && current != req_gen { return; }
                    let (entries, error) = match result {
                        Ok(rows) => (rows, None),
                        Err(e) => (Vec::new(), Some(e.to_owned())),
                    };
                    tracing::debug!(target:"luma_files::network",req_gen,rows=entries.len(),failed=error.is_some(),"网络发现返回");
                    emit(&sink, hwnd_raw, WorkerEvent::PaneLoaded {
                        done:true, tab_id, req_gen, pane, path:"shell:NetworkPlacesFolder".into(),
                        entries, select_file, error,
                    });
                };
                let deliver = finish.clone();
                if std::thread::Builder::new().name("files-network-wait".into()).spawn(move || {
                    deliver(network_snapshot(Duration::from_secs(8), || enumerate_known_shell_folder_items(false)));
                }).is_err() {
                    finish(Err("无法启动网络发现，请按 F5 重试"));
                }
                return;
            }
            if path_str.eq_ignore_ascii_case("shell:Wsl") {
                let rows = enumerate_wsl_distros();
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
                        done: true,
                        tab_id,
                        req_gen,
                        pane,
                        path: "shell:Wsl".to_string(),
                        entries: rows,
                        select_file,
                        error: None,
                    },
                );
                return;
            }
            if path_str.eq_ignore_ascii_case("shell:PrintersFolder") {
                let rows = enumerate_printer_rows();
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
                        done: true,
                        tab_id,
                        req_gen,
                        pane,
                        path: "shell:PrintersFolder".to_string(),
                        entries: rows,
                        select_file,
                        error: None,
                    },
                );
                return;
            }
            let locator = if path_str == "shell:ThisPc" {
                // Present drives as entries in This PC, strictly sorted by drive letter (C:, D:, E:...)!
                if let Ok(req) = browser.get_places()
                    && let Ok(Some(places)) = req.wait(Duration::from_secs(3))
                {
                    let mut drive_chars: Vec<char> = places
                        .into_iter()
                        .filter_map(|p| match p {
                            Place::Drive(ch) => Some(ch.to_ascii_uppercase()),
                            _ => None,
                        })
                        .collect();
                    drive_chars.sort();
                    drive_chars.dedup();
                    let rows: Vec<FileRow> = drive_chars
                        .into_iter()
                        .map(|ch| {
                            let (dname, mut dtype, free_hint, used_ratio) = resolve_drive_info(ch);
                            let root = windows::core::HSTRING::from(format!("{ch}:\\"));
                            match unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&root) } {
                                2=>dtype="可移动磁盘".into(),4=>dtype="网络驱动器".into(),5=>dtype="光驱".into(),_=>{}
                            }
                            FileRow {
                                id: format!("{ch}:\\"),
                                name: dname,
                                full_path: PathBuf::from(format!("{ch}:\\")),
                                is_dir: true,
                                file_type: dtype,
                                size_bytes: None,
                                size_display: free_hint,
                                modified_epoch: 0,
                                modified_display: "—".to_string(),
                                created_display: "—".to_string(),
                                cloud: None,
                                cloud_placeholder: false,
                                tag: None,
                                drive_used_ratio: Some(used_ratio),
                            }
                        })
                        .collect();
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: "shell:ThisPc".to_string(),
                            entries: rows,
                            select_file,
                            error: None,
                        },
                    );
                    return;
                }
                Locator::KnownFolder(KnownFolder::Desktop)
            } else {
                Locator::Path(PathBuf::from(path_str))
            };

            let started = std::time::Instant::now();
            let stale = || is_pane_gen_stale(tab_id, pane, req_gen);
            let loc = match browser
                .resolve_location(locator)
                .and_then(|r| wait_navigation(r, 4, stale))
            {
                Ok(Some(l)) => l,
                Ok(None) => {
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: path_str.to_string(),
                            entries: Vec::new(),
                            select_file: None,
                            error: Some("打开目录超时，请稍后重试。".to_string()),
                        },
                    );
                    return;
                }
                Err(e) => {
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: path_str.to_string(),
                            entries: Vec::new(),
                            select_file: None,
                            error: Some(friendly_error(&e)),
                        },
                    );
                    return;
                }
            };

            let resolved_str = loc.path().to_string_lossy().into_owned();
            // 同一目录的定位请求使用枚举器解析后的父目录路径。
            let select_file = select_file.map(|requested| {
                let file = std::path::Path::new(&requested);
                if file.parent() == Some(std::path::Path::new(path_str))
                    && let Some(name) = file.file_name()
                {
                    return loc.path().join(name).to_string_lossy().into_owned();
                }
                requested
            });
            if let Ok(sub) = browser.watch_location(loc.clone(), None) {
                pane_watches.insert((tab_id, pane), sub);
            }

            let rid = *next_req_id;
            *next_req_id += 1;
            let opts = ListOptions {
                sort: DirectorySort::Name,
                descending: false,
                folders_first: true,
                include_hidden,
                include_system,
            };
            const FIRST_SCREEN_LIMIT: usize = 40;
            const PAGE_LIMIT: usize = 1000;
            let norm_cache_key = crate::state::normalize_path_key(&resolved_str);
            let cached = if req_gen != 0 {
                prefetch_cache.borrow_mut().get_fresh(&norm_cache_key)
            } else {
                None
            };
            let first_limit = if cached.is_some() { PAGE_LIMIT } else { FIRST_SCREEN_LIMIT };
            if let Some((cached_rows, _)) = cached {
                pane_locs.insert((tab_id, pane), loc.clone());
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
                        done: false,
                        tab_id,
                        req_gen,
                        pane,
                        path: resolved_str.clone(),
                        entries: cached_rows,
                        select_file: select_file.clone(),
                        error: None,
                    },
                );
            }
            match browser
                .list_entries(rid, loc.clone(), opts.clone(), None, first_limit)
                .and_then(|r| wait_navigation(r, 20, stale))
            {
                Ok(Some(page)) => {
                    if is_pane_gen_stale(tab_id, pane, req_gen) {
                        return;
                    }
                    let next_cur = page.next_cursor;
                    let rows = directory_rows(&loc, page.entries);
                    if std::env::var_os("LUMA_LOCATION_PROBE").is_some() {
                        tracing::info!(rows = rows.len(), ms = started.elapsed().as_millis() as u64, "directory_first_page");
                    }
                    pane_locs.insert((tab_id, pane), loc.clone());
                    // 缓存本次已列出的目录。
                    prefetch_cache
                        .borrow_mut()
                        .insert(norm_cache_key.clone(), rows.clone(), next_cur.is_none());
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: next_cur.is_none(),
                            tab_id,
                            req_gen,
                            pane,
                            path: resolved_str.clone(),
                            entries: rows,
                            select_file,
                            error: None,
                        },
                    );
                    // Stream remaining pages via cursor pagination, aborting immediately if a newer Navigate arrives!
                    let mut cur = next_cur;
                    while let Some(c) = cur {
                        if is_pane_gen_stale(tab_id, pane, req_gen) {
                            break;
                        }
                        let pr = *next_req_id;
                        *next_req_id += 1;
                        match browser
                            .list_entries(pr, loc.clone(), opts.clone(), Some(c), PAGE_LIMIT)
                            .and_then(|r| wait_navigation(r, 10, stale))
                        {
                            Ok(Some(next_page)) => {
                                if is_pane_gen_stale(tab_id, pane, req_gen) {
                                    break;
                                }
                                cur = next_page.next_cursor;
                                let more_rows = directory_rows(&loc, next_page.entries);
                                emit(
                                    events,
                                    hwnd_raw,
                                    WorkerEvent::PanePageAppended {
                                        tab_id,
                                        req_gen,
                                        pane,
                                        path: resolved_str.clone(),
                                        entries: more_rows,
                                        done: cur.is_none(),
                                        error: None,
                                    },
                                );
                            }
                            _ => {
                                if !is_pane_gen_stale(tab_id, pane, req_gen) {
                                    emit(events, hwnd_raw, WorkerEvent::PanePageAppended {
                                        tab_id, req_gen, pane, path: resolved_str.clone(),
                                        entries: Vec::new(), done: true, error: Some("后续目录页加载失败".into()),
                                    });
                                }
                                break;
                            }
                        }
                    }
                }
                Ok(None) => {
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: resolved_str,
                            entries: Vec::new(),
                            select_file: None,
                            error: Some("目录枚举已取消或超时。".to_string()),
                        },
                    );
                }
                Err(e) => {
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
                            done: true,
                            tab_id,
                            req_gen,
                            pane,
                            path: resolved_str,
                            entries: Vec::new(),
                            select_file: None,
                            error: Some(friendly_error(&e)),
                        },
                    );
                }
            }
        };

        loop {
            // r137 P1: Adaptive idle sleep (60ms only while searching/indexing; 1000ms idle) for ~0% idle CPU
            shares.borrow_mut().retain(|&(tab, pane), load| {
                !is_pane_gen_stale(tab, pane, load.generation())
                    && load.poll((tab, pane), &browser, &mut next_req_id,
                        &mut pane_locs, &mut pane_watches, |event| emit(&events, hwnd_raw, event))
            });
            devices.borrow_mut().retain(|&(tab, pane), load| {
                if is_pane_gen_stale(tab, pane, load.generation) {
                    return false;
                }
                if let Some(event) = load.poll(tab, pane) {
                    emit(&events, hwnd_raw, event);
                    return false;
                }
                true
            });
            let poll_ms = if !shares.borrow().is_empty() || !devices.borrow().is_empty() {
                16
            } else if !active_searches.is_empty() || !building_drives.is_empty() {
                60
            } else {
                1000
            };
            match rx.recv_timeout(Duration::from_millis(poll_ms)) {
                Ok(WorkerCmd::ComputeDirSizes { .. }) => {}
                Ok(WorkerCmd::QueryColumnCatalog { generation, dir }) => {
                    let ev_tx = Arc::clone(&events);
                    if std::thread::Builder::new().name("luma-column-catalog".into()).spawn(move || {
                        let started = std::time::Instant::now();
                        let columns = crate::property_columns::catalog::enumerate(&dir);
                        tracing::debug!(target:"luma_files::columns", count=columns.len(),
                            elapsed_ms=started.elapsed().as_millis() as u64, "目录列枚举结束");
                        emit(&ev_tx, hwnd_raw, WorkerEvent::ColumnCatalogLoaded { generation, columns });
                    }).is_err() {
                        emit(&events, hwnd_raw, WorkerEvent::ColumnCatalogLoaded { generation, columns:Vec::new() });
                    }
                }
                Ok(WorkerCmd::QueryExtraProperties {
                    tab_id,
                    req_gen,
                    pane,
                    dir_path,
                    files,
                    columns,
                }) => {
                    let ev_tx = Arc::clone(&events);
                    let _ = std::thread::Builder::new()
                        .name("luma-prop-cols".into())
                        .spawn(move || {
                            let mut keys=HashMap::new();
                            let values = crate::property_columns::query_details(
                                &dir_path,
                                &files,
                                &columns,&mut keys,true,
                            );
                            tracing::debug!(target:"luma_files::properties",typed_rows=keys.len(),"sort_values");
                            if !values.is_empty() {
                                emit(
                                    &ev_tx,
                                    hwnd_raw,
                                    WorkerEvent::ExtraPropertiesLoaded {
                                        tab_id,
                                        req_gen,
                                        pane,
                                        values,keys,
                                    },
                                );
                            }
                        });
                }
                Ok(WorkerCmd::Shutdown) => break,
                Ok(WorkerCmd::InitPlaces) => {
                    prefetch_cache.borrow_mut().clear();
                    let _ = places_tx.try_send(());
                }
                Ok(WorkerCmd::ResolveAddress {
                    tab_id,
                    pane,
                    seq,
                    raw,
                    base_dir,
                }) => {
                    let target = crate::state::resolve_address_input(&raw, &base_dir);
                    let sink = events.clone();
                    let deliver = move |outcome| {
                        if std::env::var_os("LUMA_LOCATION_PROBE").is_some() {
                            let kind = match &outcome {
                                AddressOutcome::Navigate(_) => "navigate",
                                AddressOutcome::Open(_) => "open",
                                AddressOutcome::Missing(_) => "missing",
                                AddressOutcome::Failed(_) => "failed",
                            };
                            tracing::info!("location_probe address_resolve kind={kind} seq={seq}");
                        }
                        emit(&sink, hwnd_raw, WorkerEvent::AddressResolved { tab_id, pane, seq, outcome });
                    };
                    match target {
                        crate::state::AddressTarget::Navigate(path) => deliver(AddressOutcome::Navigate(path)),
                        crate::state::AddressTarget::Invalid => deliver(AddressOutcome::Missing(raw)),
                        crate::state::AddressTarget::Probe(path) => {
                            let work = deliver.clone();
                            if !start_address_probe(path, raw, work) {
                                deliver(AddressOutcome::Failed("仍有多个位置未响应，请稍后按 Enter 重试"));
                            }
                        }
                    }
                }
                Ok(WorkerCmd::Navigate {
                    tab_id,
                    req_gen,
                    pane,
                    path,
                    select_file,
                }) => {
                    active_searches.remove(&(tab_id, pane));
                    query_pages.remove(&(tab_id, pane));
                    if let Some(prev) = active_walk_cancels.remove(&(tab_id, pane)) {
                        prev.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    let remote = Browser::is_share_path(Path::new(&path));
                    let resolved_path = if remote { path.clone() } else { expand_short_path(&path) };
                    let select_file = select_file.map(|file| {
                        if remote { return file; }
                        let resolved = expand_short_path(&file);
                        if std::env::var_os("LUMA_LOCATION_PROBE").is_some() {
                            tracing::info!("location_probe folder_expanded={} file_expanded={}",
                                resolved_path != path, resolved != file);
                        }
                        resolved
                    });
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        load_pane(
                            tab_id,
                            req_gen,
                            pane,
                            &resolved_path,
                            select_file,
                            include_hidden,
                            include_system,
                            &browser,
                            &mut pane_locs,
                            &mut pane_tab_ids,
                            &mut pane_watches,
                            &mut next_req_id,
                            &events,
                        );
                    }))
                    .is_err()
                    {
                        tracing::error!("load_pane panicked while navigating to {}", resolved_path);
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::PaneLoaded {
                                done: true,
                                tab_id,
                                req_gen,
                                pane,
                                path: resolved_path,
                                entries: Vec::new(),
                                select_file: None,
                                error: Some("目录加载异常中止，请重试。".to_string()),
                            },
                        );
                    }
                }
                Ok(WorkerCmd::SearchCancel { tab_id, pane }) => {
                    active_searches.remove(&(tab_id, pane));
                    query_pages.remove(&(tab_id, pane));
                    if let Some(prev) = active_walk_cancels.remove(&(tab_id, pane)) {
                        prev.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                Ok(WorkerCmd::SearchMore { tab_id, pane, req_gen }) => {
                    if let Some((generation, tx)) = query_pages.get(&(tab_id, pane))
                        && *generation == req_gen {
                        let _ = tx.try_send(());
                    }
                }
                Ok(WorkerCmd::Search {
                    tab_id,
                    req_gen,
                    pane,
                    query,
                    within_dir,
                }) => {
                    if is_pane_gen_stale(tab_id, pane, req_gen) {
                        continue;
                    }
                    devices.borrow_mut().remove(&(tab_id, pane));
                    shares.borrow_mut().remove(&(tab_id, pane));
                    let q_trimmed = query.trim().to_string();
                    query_pages.remove(&(tab_id, pane));
                    if let Some(prev_cancel) = active_walk_cancels.remove(&(tab_id, pane)) {
                        prev_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if q_trimmed.is_empty() {
                        active_searches.remove(&(tab_id, pane));
                        if let Some(loc) = pane_locs.get(&(tab_id, pane)).cloned() {
                            let p = loc.path().to_string_lossy().into_owned();
                            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                load_pane(
                                    tab_id,
                                    req_gen,
                                    pane,
                                    &p,
                                    None,
                                    include_hidden,
                                    include_system,
                                    &browser,
                                    &mut pane_locs,
                                    &mut pane_tab_ids,
                                    &mut pane_watches,
                                    &mut next_req_id,
                                    &events,
                                );
                            }))
                            .is_err()
                            {
                                tracing::error!("load_pane panicked while clearing search for {}", p);
                                emit(
                                    &events,
                                    hwnd_raw,
                                    WorkerEvent::PaneLoaded {
                                        done: true,
                                        tab_id,
                                        req_gen,
                                        pane,
                                        path: p,
                                        entries: Vec::new(),
                                        select_file: None,
                                        error: Some("目录加载异常中止，请重试。".to_string()),
                                    },
                                );
                            }
                        } else {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::SearchResults {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    entries: Vec::new(),
                                    warming_hint: false,
                                    append: false,
                                },
                            );
                        }
                        continue;
                    }
                    if crate::search_expr::paged(&q_trimmed, within_dir.as_deref()) {
                        use crate::search_expr::{Batch, scan_after};
                        let reader = browser.clone();
                        active_searches.remove(&(tab_id, pane));
                        let (tx, rx) = std::sync::mpsc::sync_channel(1);
                        query_pages.insert((tab_id, pane), (req_gen, tx));
                        let ev = Arc::clone(&events);
                        emit(&events, hwnd_raw, WorkerEvent::SearchResults {
                            tab_id, req_gen, pane, entries: Vec::new(), warming_hint: false, append: false
                        });
                        let task = std::thread::Builder::new().name("luma-query".into()).spawn(move || {
                            let send = |batch| match batch {
                                Batch::Rows(entries) => emit(&ev, hwnd_raw, WorkerEvent::SearchResults {
                                    tab_id, req_gen, pane, entries, warming_hint: false, append: true
                                }),
                                Batch::Status(message, more) => emit(&ev, hwnd_raw, WorkerEvent::SearchStatus {
                                    tab_id, req_gen, pane, message, more
                                }),
                            };
                            let fixed_scope = within_dir.as_deref().is_none_or(|p| !p.is_absolute());
                            let mut sources = match crate::search_expr::roots(within_dir) {
                                Ok(roots) => roots,
                                Err(message) => {
                                    send(Batch::Status(message.into(), false));
                                    emit(&ev,hwnd_raw,WorkerEvent::SearchFinished{tab_id,pane,req_gen});
                                    return;
                                }
                            };
                            let mut loaded = std::collections::HashSet::new();
                            if !crate::search_expr::advanced(&q_trimmed)
                                && indexed_name_pages(&reader, &q_trimmed, &mut sources, fixed_scope, &rx, &send,
                                    include_hidden, include_system, &mut loaded)
                            {
                                emit(&ev,hwnd_raw,WorkerEvent::SearchFinished{tab_id,pane,req_gen});
                                return;
                            }
                            if let Err(message) = scan_after(&q_trimmed, sources, rx, send, query_row, include_hidden, include_system, loaded) {
                                send(Batch::Status(message.into(), false));
                            } else {
                                emit(&ev,hwnd_raw,WorkerEvent::SearchFinished{tab_id,pane,req_gen});
                            }
                        });
                        if task.is_err() {
                            query_pages.remove(&(tab_id, pane));
                            emit(&events, hwnd_raw, WorkerEvent::SearchStatus {
                                tab_id, req_gen, pane, message: "无法启动搜索线程".into(), more: false
                            });
                        }
                        continue;
                    }
                    // Prefer the resident index daemon over Named Pipe IPC so GUI windows never
                    // duplicate in-memory MFT indexes or contend on mft-*.db locks.
                    if let Some((rows, warming_hint)) =
                        search_via_daemon_ipc(&q_trimmed, within_dir.as_deref(), 250)
                    {
                        if warming_hint {
                            active_searches.insert((tab_id, pane), (req_gen, q_trimmed, within_dir));
                        } else {
                            active_searches.remove(&(tab_id, pane));
                        }
                        if !is_pane_gen_stale(tab_id, pane, req_gen) {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::SearchResults {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    entries: rows,
                                    warming_hint,
                                    append: false,
                                },
                            );
                        }
                        continue;
                    }
                    // Daemon unreachable (e.g. first launch): ensure it is started in background
                    // while falling back gracefully for this search.
                    std::thread::spawn(crate::index_daemon::ensure_daemon_running);

                    let target_drive = within_dir
                        .as_deref()
                        .and_then(crate::engine_worker::extract_drive_letter);

                    if let Some(prev_cancel) = active_walk_cancels.remove(&(tab_id, pane)) {
                        prev_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if target_drive.is_none() && let Some(dir) = within_dir.as_deref()
                        && !dir.to_string_lossy().to_ascii_lowercase().starts_with("shell:") {
                        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                        active_walk_cancels.insert((tab_id, pane), Arc::clone(&cancel));
                        spawn_parallel_streaming_walk_search(
                            dir.to_path_buf(),
                            q_trimmed,
                            250,
                            12000,
                            cancel,
                            tab_id,
                            req_gen,
                            pane,
                            Arc::clone(&events),
                            hwnd_raw,
                        );
                        active_searches.remove(&(tab_id, pane));
                        continue;
                    }
                    if let Some(td) = target_drive {
                        if !mft_engines.contains_key(&td)
                            && is_local_fixed_non_cloud_drive(td)
                            && let Ok(eng) = Engine::start(td, mft_db_path(td))
                        {
                            mft_engines.insert(td, eng);
                            building_drives.insert(td);
                        }
                    } else {
                        let fixed_drives = fixed_drive_letters();
                        let mut started_cold = mft_engines.values().any(|eng| {
                            matches!(eng.index_status().state, IndexState::Building | IndexState::Rebuilding)
                        });
                        for drv in fixed_drives {
                            if mft_engines.contains_key(&drv) {
                                continue;
                            }
                            let dbp = mft_db_path(drv);
                            if dbp.exists() || !started_cold {
                                if let Ok(eng) = Engine::start(drv, dbp) {
                                    if matches!(
                                        eng.index_status().state,
                                        IndexState::Building | IndexState::Rebuilding | IndexState::CatchingUp
                                    ) {
                                        building_drives.insert(drv);
                                        started_cold = true;
                                    }
                                    mft_engines.insert(drv, eng);
                                }
                            } else if !pending_index_drives.contains(&drv) {
                                pending_index_drives.push_back(drv);
                            }
                        }
                    }

                    let (rows, warming_hint) = run_mft_and_walk_search(
                        &mft_engines,
                        &pending_index_drives,
                        &q_trimmed,
                        within_dir.as_deref(),
                        target_drive,
                        &mut next_req_id,
                    );
                    if warming_hint {
                        active_searches.insert((tab_id, pane), (req_gen, q_trimmed, within_dir));
                    } else {
                        active_searches.remove(&(tab_id, pane));
                    }
                    if !is_pane_gen_stale(tab_id, pane, req_gen) {
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::SearchResults {
                                tab_id,
                                req_gen,
                                pane,
                                entries: rows,
                                warming_hint,
                                    append: false,
                            },
                        );
                    }
                }
                Ok(WorkerCmd::OpenDefault { path }) if crate::state::portable_path(&path.to_string_lossy())=>{
                    let queue=events.clone();
                    std::thread::spawn(move||{if portable::open(&path.to_string_lossy()).is_err(){emit(&queue,hwnd_raw,WorkerEvent::Toast("无法打开设备文件，请复制到本地后打开".into()));}});
                }
                Ok(WorkerCmd::OpenDefault { path }) => {
                    let path = match super::openable_path(path) {
                        Ok(path) => path,
                        Err(message) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(message));
                            continue;
                        }
                    };
                    let target = match browser
                        .resolve_file_target(path.clone())
                        .and_then(|r| r.wait(Duration::from_secs(3)))
                    {
                        Ok(Some(t)) => t,
                        Ok(None) | Err(_) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("无法定位目标文件".to_string()));
                            continue;
                        }
                    };
                    match open_preferred(&browser, target.clone(), &path) {
                        Ok(Preferred::Started) => continue,
                        Ok(Preferred::Uncertain) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("启动结果待确认，未重复打开文件".into()));
                            continue;
                        }
                        Ok(Preferred::System) => {}
                        Err(_) => {
                            tracing::debug!(action = "fallback", "luma document handler");
                            emit(&events, hwnd_raw, WorkerEvent::Toast("Luma 所选程序不可用，正在尝试系统默认应用".into()));
                        }
                    }
                    match browser
                        .open_default_file(target.clone())
                        .and_then(|r| r.wait(Duration::from_secs(4)))
                    {
                        Ok(Some(())) => {}
                        Err(Error::NoFileAssociation) => {
                            list_open_programs(&browser, &open_vault, path, target, true, &events, hwnd_raw);
                        }
                        Err(e) => emit(&events, hwnd_raw, WorkerEvent::Toast(friendly_error(&e))),
                        Ok(None) => emit(&events, hwnd_raw, WorkerEvent::Toast("启动结果待确认，未重复打开文件".into())),
                    }
                }
                Ok(WorkerCmd::ListOpenWith { path, no_association }) => {
                    let path = match super::openable_path(path) {
                        Ok(path) => path,
                        Err(message) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(message));
                            continue;
                        }
                    };
                    let event = match browser.resolve_file_target(path.clone()).and_then(|r| r.wait(Duration::from_secs(3))) {
                        Ok(Some(file)) => {
                            list_open_programs(&browser, &open_vault, path, file, no_association, &events, hwnd_raw);
                            continue;
                        }
                        Ok(None) => WorkerEvent::Toast("定位目标文件超时，请重试".into()),
                        Err(e) => WorkerEvent::Toast(friendly_error(&e)),
                    };
                    emit(&events, hwnd_raw, event);
                }
                Ok(WorkerCmd::MoreOpenWith { path }) => {
                    more_programs(&events, hwnd_raw, &open_vault, path, None);
                }
                Ok(WorkerCmd::PickOpenWith { owner, path }) => {
                    more_programs(&events, hwnd_raw, &open_vault, path, Some(owner));
                }
                Ok(WorkerCmd::OpenWithChoice { row_id, remember }) => {
                    emit(&events, hwnd_raw, confirm_program(&browser, &open_vault, row_id, remember));
                }
                Ok(WorkerCmd::OpenDefaultAppsSettings { owner_hwnd }) => {
                    let owner = if owner_hwnd != 0 {
                        Some(HWND(owner_hwnd as *mut std::ffi::c_void))
                    } else {
                        None
                    };
                    if let Err(e) = file_engine::open::open_default_apps_settings(owner) {
                        emit(&events, hwnd_raw, WorkerEvent::Toast(friendly_error(&e)));
                    }
                }
                Ok(WorkerCmd::PreviewFile {
                    epoch, archive_folder,
                    req_gen,
                    path,
                    pdf_page,
                    max_edge,
                }) => {
                    let stale = || epoch.load(std::sync::atomic::Ordering::Acquire) != req_gen;
                    if stale() { continue; }
                    let mut _cache = None;
                    let path = if let Some((archive, member)) = crate::state::parse_archive_virtual_path(&path.to_string_lossy()) {
                        if archive_folder {
                            let preview = match super::list_archive_virtual_dir(&archive, &member) {
                                Ok(rows) => {
                                    let folder_count = rows.iter().filter(|row| row.is_dir).count();
                                    PreviewContentUi::Folder {
                                        folder_count,
                                        file_count: rows.len() - folder_count,
                                        partial:false,
                                        preview_entries: rows.into_iter().take(22).map(|row| (row.name, row.is_dir)).collect(),
                                    }
                                }
                                Err(message) => PreviewContentUi::Unavailable(message),
                            };
                            emit(&events, hwnd_raw, WorkerEvent::PreviewReady { req_gen, preview });
                            continue;
                        }
                        match super::extract_archive_member_to_new_cache(&archive, &member, "preview") {
                            Ok((real, dir)) => {
                                _cache = Some(super::PreviewCache(dir));
                                real
                            }
                            Err(message) => {
                                emit(&events, hwnd_raw, WorkerEvent::PreviewReady {req_gen,
                                    preview: PreviewContentUi::Unavailable(message)});
                                continue;
                            }
                        }
                    } else {path};
                    if stale() { continue; }
                    if path.is_dir() {
                        let mut folder_count = 0usize;
                        let mut file_count = 0usize;
                        let mut preview_entries: Vec<(String, bool)> = Vec::new();
                        let mut partial=false;
                        match std::fs::read_dir(&path) {
                            Err(e)=>{
                                emit(&events,hwnd_raw,WorkerEvent::PreviewReady{req_gen,
                                    preview:PreviewContentUi::Unavailable(format!("无法读取文件夹 · {e}"))});
                                continue;
                            }
                            Ok(rd)=>for (index,item) in rd.take(5001).enumerate() {
                                if stale() { break; }
                                if index==5000 { partial=true; break; }
                                let Ok(entry)=item else{partial=true;continue};
                                let Ok(kind)=entry.file_type() else{partial=true;continue};
                                let is_d = kind.is_dir();
                                if is_d {
                                    folder_count += 1;
                                } else {
                                    file_count += 1;
                                }
                                if preview_entries.len() < 40 {
                                    preview_entries.push((
                                        entry.file_name().to_string_lossy().into_owned(),
                                        is_d,
                                    ));
                                }
                            }
                        }
                        if stale() {continue;}
                        preview_entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
                        preview_entries.truncate(22);
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Folder {
                                folder_count,
                                file_count,
                                partial,
                                preview_entries,
                            } },
                        );
                        continue;
                    }
                    let extension = path.extension().and_then(|v| v.to_str()).unwrap_or_default().to_owned();
                    let target = match browser
                        .resolve_file_target(path)
                        .and_then(|r| wait_preview(r, &epoch, req_gen, Duration::from_secs(2)))
                    {
                        Ok(Some(t)) => t,
                        _ if stale() => continue,
                        _ => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Unavailable(
                                    "无法读取该文件预览。".to_string(),
                                ) },
                            );
                            continue;
                        }
                    };
                    match browser
                        .preview(target, PreviewOptions { max_edge, pdf_page })
                        .and_then(|r| wait_preview(r, &epoch, req_gen, Duration::from_secs(5)))
                    {
                        _ if stale() => continue,
                        Ok(Some(Preview::Text { text, truncated })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Text { text, truncated } },
                            );
                        }
                        Ok(Some(Preview::Table {
                            sheet, sheet_index, sheet_count,
                            rows,
                            truncated,
                        })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Table {
                                    sheet, sheet_index, sheet_count,
                                    rows:std::sync::Arc::new(rows),
                                    truncated,
                                } },
                            );
                        }
                        Ok(Some(Preview::Archive {
                            entries,
                            total_entries,
                        })) => {
                            let names = entries.into_iter().take(24).map(|e| e.name).collect();
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Archive {
                                    entries: names,
                                    total_entries,
                                } },
                            );
                        }
                        Ok(Some(Preview::Media { mime_type, size })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Media {
                                    mime_type: mime_type.to_string(),
                                    size_bytes: size,
                                } },
                            );
                        }
                        Ok(Some(Preview::Png {
                            width,
                            height,
                            bytes,
                            embedded_thumbnail,
                            pdf_page_count,
                        })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Image {
                                    width,
                                    height,
                                    png_bytes: bytes,
                                    embedded_thumbnail,
                                    pdf_page,
                                    pdf_page_count,
                                } },
                            );
                        }
                        Err(e) => {
                            let raw_msg = friendly_error(&e);
                            let photoshop = extension.eq_ignore_ascii_case("psd") || extension.eq_ignore_ascii_case("psb");
                            let msg = if photoshop && matches!(e, Error::InvalidRecord) {
                                "无法读取 Photoshop 文档，文件可能已损坏或未保存完整。".to_string()
                            } else if photoshop && matches!(e, Error::PreviewTooLarge) {
                                "合并画面超出预览上限，且没有可用的缩略图。请使用“打开方式”查看。".to_string()
                            } else if matches!(e, Error::PreviewUnavailable) {
                                file_engine::preview::preview_unavailable_hint(&extension).to_owned()
                            } else if matches!(e, Error::Unsupported)
                                || raw_msg.contains("占位符")
                                || raw_msg.contains("虚拟位置")
                            {
                                "不支持预览该文件".to_string()
                            } else {
                                raw_msg
                            };
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Unavailable(msg) },
                            );
                        }
                        Ok(None) => emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Unavailable(
                                "生成预览超时，请重试或使用默认应用打开。".into(),
                            ) },
                        ),
                    }
                }
                Ok(WorkerCmd::NewFolder { tab_id, pane, parent_dir, name }) => {
                    let create = || -> Result<PathBuf, String> {
                        if !parent_dir.is_absolute() { return Err("此位置不支持新建文件夹".into()); }
                        let err = |e| friendly_error(&e);
                        let location = browser.resolve_location(Locator::Path(parent_dir.clone())).map_err(err)?;
                        let folder = location.wait(Duration::from_secs(5)).map_err(err)?
                            .ok_or("读取目录超时，请重试")?;
                        let batch = browser.file_batch(vec![FileAction::NewDirectory {
                            folder, name: OsString::from(name),
                        }], Collision::KeepBoth).map_err(err)?;
                        match batch.request.wait(Duration::from_secs(10)).map_err(err)?.and_then(|mut v| v.pop()) {
                            Some(ItemResult::Done { output: Some(path), .. }) => Ok(path),
                            Some(ItemResult::Failed(error)) => Err(friendly_error(&error)),
                            _ => Err("没有收到创建结果，请刷新目录后核对".into()),
                        }
                    };
                    let result = create();
                    if let Ok(p)=&result{
                        session::record(&undo_log,session::Change::created(p),"新建文件夹".into(),&events,hwnd_raw);
                    }
                    tracing::info!(target:"luma_files::navigation", tab_id, success=result.is_ok(), "new_folder");
                    emit(&events, hwnd_raw, WorkerEvent::FolderCreated { tab_id, pane, parent_dir, result });
                }
                Ok(WorkerCmd::NewFile {
                    pane,
                    parent_dir,
                    base_name,
                    ext,
                    initial_content,
                }) => {
                    let dot_ext = if ext.is_empty() { String::new() } else { format!(".{ext}") };
                    let mut candidate = parent_dir.join(format!("{base_name}{dot_ext}"));
                    let mut idx = 1u32;
                    while candidate.exists() {
                        candidate = parent_dir.join(format!("{base_name} ({idx}){dot_ext}"));
                        idx += 1;
                    }
                    use std::io::Write;
                    if let Err(e)=std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate).and_then(|mut f|f.write_all(&initial_content)){
                        emit(&events,hwnd_raw,WorkerEvent::Toast(format!("新建失败：{e}")));
                    }else{
                        session::record(&undo_log,session::Change::created(&candidate),"新建文件".into(),&events,hwnd_raw);
                        let p = parent_dir.to_string_lossy().into_owned();
                        let sel = Some(candidate.to_string_lossy().into_owned());
                        let tid = pane_tab_ids.get(&pane).copied().unwrap_or(0);
                        load_pane(
                            tid,
                            0,
                            pane,
                            &p,
                            sel,
                            include_hidden,
                            include_system,
                            &browser,
                            &mut pane_locs,
                            &mut pane_tab_ids,
                            &mut pane_watches,
                            &mut next_req_id,
                            &events,
                        );
                    }
                }
                Ok(WorkerCmd::CopyOrMove {
                    sources,
                    dest_dir,
                    is_move,
                    collision,
                }) => {
                    let dest_drive = crate::engine_worker::extract_drive_letter(&dest_dir);
                    let all_same_vol = dest_drive.is_some()
                        && sources
                            .as_slice()
                            .iter()
                            .all(|s| crate::engine_worker::extract_drive_letter(s) == dest_drive);

                    let flags = next_transfer();
                    spawn_decoupled_transfer(
                        None,sources, dest_dir, is_move, !all_same_vol, collision, Arc::clone(&events),
                        hwnd_raw, Arc::clone(&active_transfers), flags.cancel, flags.pause,
                        Arc::clone(&transfer_agg), Arc::clone(&undo_log),
                    );
                }
                Ok(WorkerCmd::SetListFilters {
                    include_hidden: ih,
                    include_system: is,
                }) => {
                    include_hidden = ih;
                    include_system = is;
                    emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                    emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                }
                Ok(WorkerCmd::PrepareDeleteConfirm { tab_id, pane, seq, paths, in_recycle }) => {
                    let mut targets = Vec::new();
                    let mut missing = Vec::new();
                    for p in paths {
                        match capture_delete_identity(&p) {
                            Ok(identity) => targets.push(DeleteTarget { path: p, identity }),
                            Err((reason, _)) => {
                                let name = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.to_string_lossy().into_owned());
                                missing.push((name, reason));
                            }
                        }
                    }
                    if let Ok(ms) = std::env::var("LUMA_TEST_DELETE_DELAY_MS") {
                        if let Ok(ms) = ms.parse::<u64>() {
                            std::thread::sleep(Duration::from_millis(ms.min(30_000)));
                        }
                    }
                    tracing::info!(
                        "delete_confirm prepared seq={seq} count={} missing={} recycle={in_recycle}",
                        targets.len(),
                        missing.len()
                    );
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::DeleteConfirmReady { tab_id, pane, seq, targets, missing, in_recycle },
                    );
                }
                Ok(WorkerCmd::DeletePermanentVerified { request, targets, in_recycle: _ }) => {
                    tracing::info!("delete_confirm accepted request={request} count={}", targets.len());
                    if !targets.is_empty() {
                        let flags = next_transfer();
                        let items = targets.into_iter().map(|t| (t.path, Some(t.identity))).collect();
                        spawn_decoupled_delete(
                            items,
                            true,
                            Arc::clone(&events),
                            hwnd_raw,
                            Arc::clone(&active_transfers),
                            flags.cancel,
                            flags.pause,
                            Arc::clone(&transfer_agg),
                            Arc::clone(&undo_log),
                        );
                    }
                }
                Ok(WorkerCmd::Recycle { targets }) => {
                    if !targets.is_empty() {
                        let flags = next_transfer();
                        let items = targets.into_iter().map(|p| (p, None)).collect();
                        spawn_decoupled_delete(
                            items,
                            false,
                            Arc::clone(&events),
                            hwnd_raw,
                            Arc::clone(&active_transfers),
                            flags.cancel,
                            flags.pause,
                            Arc::clone(&transfer_agg),
                            Arc::clone(&undo_log),
                        );
                    }
                }
                Ok(WorkerCmd::Pack { sources, format }) => {
                    if !matches!(format, file_engine::archive::PackFormat::Tar)
                        && !["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os)
                            .any(|p| PathBuf::from(p).join("7-Zip").join("7z.exe").is_file()) {
                        emit(&events, hwnd_raw, WorkerEvent::Toast("创建 7z 需要安装 7-Zip，也可以选择 ZIP 或 TAR".into()));
                        continue;
                    }
                    let task = browser.pack_siblings(sources, format);
                    finish_archive(task, "压缩", events.clone(), hwnd_raw, active_transfers.clone(), next_transfer());
                }
                Ok(WorkerCmd::ZipCreate { sources, dest_zip }) => {
                    let task = browser.zip_create(dest_zip, sources);
                    finish_archive(task, "压缩", events.clone(), hwnd_raw, active_transfers.clone(), next_transfer());
                }
                Ok(WorkerCmd::CheckZipEdits(manual))=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("files-zip-check".into()).spawn(move||{
                        emit(&queue,hwnd_raw,WorkerEvent::ZipPending(manual,zip_external::pending(manual)));
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::ZipPending(manual,Err("无法检查编辑副本".into())));}
                }
                Ok(WorkerCmd::CommitZipEdit(offer))=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("files-zip-commit".into()).spawn(move||{
                        let result=zip_external::commit(offer);
                        if result.is_ok(){
                            for side in [PaneId::Left,PaneId::Right]{emit(&queue,hwnd_raw,WorkerEvent::RefreshPane(side));}
                        }
                        emit(&queue,hwnd_raw,WorkerEvent::ZipSaved(result));
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::ZipSaved(Err("无法启动写回任务".into())));}
                }
                Ok(WorkerCmd::UpdateZip{file,stamp,prefix,add,remove})=>{
                    let queue=events.clone();
                    let _=std::thread::Builder::new().name("files-zip-update".into()).spawn(move||{
                        let result=zip_edit::update(&file,&stamp,&prefix,&add,&remove);
                        tracing::debug!(target:"luma_files::zip",ok=result.is_ok(),added=add.len(),removed=remove.len(),"rewrite");
                        let message=match result{
                            Ok(n)=>format!("已更新 ZIP · {n} 项，原件可在替换备份中查看"),
                            Err(e)=>format!("未完成 ZIP 更新 · {e}"),
                        };
                        emit(&queue,hwnd_raw,WorkerEvent::Toast(message));
                        for side in [PaneId::Left,PaneId::Right]{emit(&queue,hwnd_raw,WorkerEvent::RefreshPane(side));}
                    });
                }
                Ok(WorkerCmd::ZipMerge { archive, dest_dir })=>{
                    let flags=next_transfer();
                    let (queue,reader,active,agg,history)=(events.clone(),browser.clone(),active_transfers.clone(),transfer_agg.clone(),undo_log.clone());
                    active_transfers.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
                    if std::thread::Builder::new().name("luma-unpack".into()).spawn(move||{
                        match zip_edit::stage(&reader,&archive,&dest_dir,&flags) {
                            Ok((cache,sources))=>{
                                tracing::debug!(target:"luma_files::zip",count=sources.as_slice().len(),"解包后交给冲突处理");
                                spawn_decoupled_transfer(Some(cache),sources,dest_dir,false,false,Collision::KeepBoth,
                                    queue,hwnd_raw,active.clone(),flags.cancel,flags.pause,agg,history);
                            }
                            Err(err)=>emit(&queue,hwnd_raw,WorkerEvent::Toast(err)),
                        }
                        active.fetch_sub(1,std::sync::atomic::Ordering::AcqRel);
                    }).is_err(){
                        active_transfers.fetch_sub(1,std::sync::atomic::Ordering::AcqRel);
                        emit(&events,hwnd_raw,WorkerEvent::Toast("无法启动解压任务".into()));
                    }
                }
                Ok(WorkerCmd::ZipExtract { archive, dest_dir }) => {
                    let task = browser.zip_extract(archive, dest_dir, 512 * 1024 * 1024);
                    finish_archive(task, "解压", events.clone(), hwnd_raw, active_transfers.clone(), next_transfer());
                }
                Ok(WorkerCmd::CopyClipboard { paths }) => {
                    let locs: Vec<ShellLocation> = paths.into_iter().map(ShellLocation::Path).collect();
                    if file_engine::interop::copy_to_clipboard(&locs).is_ok() {
                        emit(&events, hwnd_raw, WorkerEvent::Toast("已复制到剪贴板".to_string()));
                    }
                }
                Ok(WorkerCmd::CreateShortcuts { category, sources, dest_dir }) => {
                    let request = TRANSFER_JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let started = std::time::Instant::now();
                    let count = sources.len();
                    let (created, failed) = create_shortcuts_batch(&browser, &sources, &dest_dir);
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    tracing::info!(
                        "shortcut_job request={request} category={category} count={count} allowed=link created={created} failed={} elapsed_ms={elapsed_ms}",
                        failed.len()
                    );
                    for (_, _, code) in &failed {
                        tracing::info!(
                            "shortcut_job_fail request={request} category={category} code={code}"
                        );
                    }
                    emit(
                        &events,
                        hwnd_raw,
                        WorkerEvent::ShortcutsCreated {
                            request,
                            category,
                            created,
                            failed,
                            elapsed_ms,
                        },
                    );
                    emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                    emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                }
                Ok(WorkerCmd::PrepareRename { tab,pane,paths }) => {
                    let items:Result<Vec<_>,_>=paths.into_iter().map(|p|{
                        capture_delete_identity(&p).map(|id|(p,id))
                    }).collect();
                    let event=match items{
                        Ok(items)=>WorkerEvent::RenameReady(crate::daily::RenameSet{tab,pane,items}),
                        Err((reason,_))=>WorkerEvent::Toast(format!("无法准备重命名：{reason}")),
                    };
                    emit(&events,hwnd_raw,event);
                }
                Ok(WorkerCmd::RenameMany { set, base }) => {
                    let mut count=0;
                    let mut skipped=0;
                    let mut receipts=Vec::with_capacity(set.items.len());
                    let result=(||->Result<(),String>{
                        let mut actions=Vec::new();
                        for (i,(path,id)) in set.items.iter().enumerate(){
                            let name=set.name(i,&base)?;
                            verify_delete_identity(path,id).map_err(|e|e.0)?;
                            if path.file_name()==Some(std::ffi::OsStr::new(&name)){skipped+=1;continue;}
                            match std::fs::symlink_metadata(path.with_file_name(&name)){
                                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
                                Ok(_)=>return Err(format!("“{name}”已存在，未改动任何项目")),
                                Err(e)=>return Err(format!("无法检查“{name}”：{e}")),
                            }
                            let source=browser.resolve_file_target(path.clone()).and_then(wait_result).map_err(|e|friendly_error(&e))?;
                            verify_delete_identity(path,id).map_err(|e|e.0)?;
                            actions.push((i,FileAction::Rename{source,name:name.into()}));
                        }
                        for (i,action) in actions{
                            let (path,id)=&set.items[i];
                            verify_delete_identity(path,id).map_err(|e|e.0)?;
                            let batch=browser.file_batch(vec![action],Collision::Fail).map_err(|e|friendly_error(&e))?;
                            match wait_result(batch.request).map_err(|e|friendly_error(&e))?.pop(){
                                Some(ItemResult::Done{undo,recovery_id,..})=>{
                                    count+=1;
                                    if let Ok(key) = persist_undo(&browser, undo, recovery_id) {
                                        receipts.push(key);
                                    }
                                }
                                Some(ItemResult::Failed(e))=>return Err(friendly_error(&e)),
                                _=>return Err("结果未知，请核对当前目录".into()),
                            }
                        }
                        Ok(())
                    })();
                    let no_undo = count - receipts.len();
                    if count > 0 {
                        let mut stack = undo_log.lock().unwrap_or_else(|e| e.into_inner());
                        stack.record_renames(receipts, no_undo);
                        stack.publish(&events, hwnd_raw);
                    }
                    tracing::debug!(target:"luma_files::daily",count,skipped,no_undo,ok=result.is_ok(),"rename_many");
                    let mut text=format!("批量重命名 · 已完成 {count} 项");
                    if skipped>0{text.push_str(&format!("，名称未变 {skipped} 项"));}
                    if no_undo>0{text.push_str(&format!("，{no_undo} 项未保存撤销记录"));}
                    if let Err(reason)=result{text.push_str(&format!(" · 已停止：{reason}"));}
                    emit(&events,hwnd_raw,WorkerEvent::RefreshPane(set.pane));
                    emit(&events,hwnd_raw,WorkerEvent::Toast(text));
                }
                Ok(WorkerCmd::Rename { path, new_name, pane }) => {
                    let trimmed = new_name.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let old_name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let renamed = (|| -> Result<_, Error> {
                        let target = wait_result(browser.resolve_file_target(path.clone())?)?;
                        let batch = browser.file_batch(
                            vec![FileAction::Rename { source: target, name: OsString::from(trimmed) }],
                            Collision::KeepBoth,
                        )?;
                        match wait_result(batch.request)?.pop() {
                            Some(ItemResult::Done { output: Some(output), undo, recovery_id, .. }) =>
                                Ok((output, persist_undo(&browser, undo, recovery_id))),
                            Some(ItemResult::Failed(e)) => Err(e),
                            _ => Err(Error::OutcomeUnknown),
                        }
                    })();
                    match renamed {
                        Ok((output, receipt)) => {
                            let actual = output.file_name().unwrap_or_default().to_string_lossy();
                            let message = match receipt {
                                Ok(id) => {
                                    record_undo(&undo_log, Some((id, format!("重命名 {old_name} 为 {actual}"))), &events, hwnd_raw);
                                    format!("已重命名为 {actual}")
                                }
                                Err(e) => {
                                    record_undo(&undo_log, None, &events, hwnd_raw);
                                    format!("已重命名为 {actual}，撤销记录未确认：{}", friendly_error(&e))
                                }
                            };
                            if let Some(parent_dir) = output.parent() {
                                let tid = pane_tab_ids.get(&pane).copied().unwrap_or(0);
                                load_pane(
                                    tid, 0, pane, &parent_dir.to_string_lossy(),
                                    Some(output.to_string_lossy().into_owned()), include_hidden,
                                    include_system, &browser, &mut pane_locs, &mut pane_tab_ids,
                                    &mut pane_watches, &mut next_req_id, &events,
                                );
                            }
                            emit(&events, hwnd_raw, WorkerEvent::Toast(message));
                        }
                        Err(e) => emit(&events, hwnd_raw, WorkerEvent::Toast(format!("重命名失败：{}", friendly_error(&e)))),
                    }
                }
                Ok(WorkerCmd::OpenSystemTool { tool }) => {
                    use windows::core::{w, HSTRING};
                    use windows::Win32::UI::Shell::ShellExecuteW;
                    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                    unsafe {
                        match tool {
                            "recycle_properties" => {
                                let queue = events.clone();
                                if std::thread::Builder::new().name("luma-recycle-properties".into()).spawn(move || {
                                    let location = ShellLocation::Root(file_engine::shell::ShellRoot::RecycleBin);
                                    let result = file_engine::shell::invoke_native(&location, NativeVerb::Properties, None);
                                    tracing::debug!(target: "luma_files::tools", ok=result.is_ok(), "recycle_properties");
                                    if result.is_err() {
                                        emit(&queue, hwnd_raw, WorkerEvent::Toast("无法打开回收站属性".into()));
                                    }
                                }).is_err() {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast("无法启动回收站属性任务".into()));
                                }
                            }
                            "disk_management" | "bitlocker" | "optimize" | "sync_center" => {
                                let (program, args) = match tool {
                                    "disk_management" => ("mmc.exe", "diskmgmt.msc"),
                                    "bitlocker" => ("control.exe", "/name Microsoft.BitLockerDriveEncryption"),
                                    "sync_center" => ("control.exe", "/name Microsoft.SyncCenter"),
                                    "optimize" => ("dfrgui.exe", ""),
                                    _ => unreachable!(),
                                };
                                let system = std::env::var_os("SystemRoot").map(PathBuf::from)
                                    .unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32");
                                let exe = HSTRING::from(system.join(program).as_os_str());
                                let args = HSTRING::from(args);
                                let ok = ShellExecuteW(None, w!("open"), &exe, &args, None, SW_SHOWNORMAL).0 as isize > 32;
                                tracing::debug!(target: "luma_files::tools", tool, ok, "launch");
                                if !ok {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast("系统工具未能启动，请检查系统组件与权限".into()));
                                }
                            }
                            "map_drive" => {
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    w!("rundll32.exe"),
                                    w!("shell32.dll,SHHelpShortcuts_RunDLL Connect"),
                                    None,
                                    SW_SHOWNORMAL,
                                );
                            }
                            "disconnect_drive" => {
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    w!("rundll32.exe"),
                                    w!("shell32.dll,SHHelpShortcuts_RunDLL Disconnect"),
                                    None,
                                    SW_SHOWNORMAL,
                                );
                            }
                            "add_network" => {
                                let Some(root) = std::env::var_os("SystemRoot") else {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast("无法定位 Windows 系统目录".into()));
                                    continue;
                                };
                                let system = std::path::PathBuf::from(root).join("System32");
                                let exe = HSTRING::from(system.join("rundll32.exe").as_os_str());
                                let dll = system.join("shwebsvc.dll");
                                let args = HSTRING::from(format!("\"{}\",AddNetPlaceRunDll", dll.display()));
                                if !dll.is_file() || ShellExecuteW(
                                    None,
                                    w!("open"),
                                    &exe,
                                    &args,
                                    None,
                                    SW_SHOWNORMAL,
                                ).0 as isize <= 32 {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast("无法启动添加网络位置向导".into()));
                                }
                            }
                            "computer_properties" => {
                                let page = shell_protocol::settings_page::ABOUT.to_string();
                                if shell_core::suite_apps::SuiteApp::Settings.launch(&["--tab", &page]).is_err()
                                    && ShellExecuteW(None, w!("open"), w!("ms-settings:about"), None, None, SW_SHOWNORMAL).0 as isize <= 32
                                {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast("无法打开关于本机".into()));
                                }
                            }
                            "media_server" => {
                                let arg = HSTRING::from("ms-settings:network");
                                let _ = ShellExecuteW(None, w!("open"), &arg, None, None, SW_SHOWNORMAL);
                            }
                            _ => {}
                        }
                    }
                }
                Ok(WorkerCmd::Portable{paths,dest,owner,task})=>{
                    let (reader,queue)=(browser.clone(),events.clone());
                    let _=std::thread::Builder::new().name("luma-portable".into()).spawn(move||{
                        let deleting=dest.is_none();
                        let changed = portable::changed_directories(&paths, dest.as_deref());
                        let report=portable::run(&reader,paths,dest,owner,&task);
                        let cancel_requested = task.cancelled();
                        drop(task);
                        let complete=report.outcomes.iter().all(|r|*r==crate::transfer_report::Outcome::Complete);
                        tracing::debug!(target:"luma_files::portable",deleting,complete,cancel_requested,count=report.sources.len(),"设备操作");
                        let suffix=if complete{""}else{" · 查看最近操作记录"};
                        let msg=format!("{}：{}{}{}",report.verb,report.summary,report.reason.as_ref().map(|r|format!(" · {r}")).unwrap_or_default(),suffix);
                        let attempted = report.outcomes.iter().any(|o| !matches!(o, crate::transfer_report::Outcome::Pending));
                        emit(&queue,hwnd_raw,WorkerEvent::TransferReport(report));
                        emit(&queue,hwnd_raw,WorkerEvent::Toast(msg));
                        if attempted && !changed.is_empty() {
                            emit(&queue, hwnd_raw, WorkerEvent::PortableChanged(changed));
                        }
                    }).map_err(|_|emit(&events,hwnd_raw,WorkerEvent::Toast("无法启动设备操作".into())));
                }
                Ok(WorkerCmd::CloudAction{task,paths})=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("luma-cloud".into()).spawn(move||{
                        let report=crate::cloud::perform(paths, &task, |updates| {
                            emit(&queue, hwnd_raw, WorkerEvent::CloudChanged(updates));
                        });
                        let msg=format!("{} · {}{} · 查看最近操作记录",report.verb,report.summary,
                            report.reason.as_ref().map_or(String::new(),|r|format!(" · {r}")));
                        drop(task);
                        emit(&queue,hwnd_raw,WorkerEvent::TransferReport(report));
                        emit(&queue,hwnd_raw,WorkerEvent::Toast(msg));
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::Toast("无法启动云文件操作".into()));}
                }
                Ok(WorkerCmd::DeviceAction{action,path,owner})=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("luma-device".into()).spawn(move||{
                        let result=devices::perform(action,&path,owner);
                        tracing::debug!(target:"luma_files::device",action,ok=result.is_ok(),"设备操作");
                        if !matches!(result,Ok("")) {
                            emit(&queue,hwnd_raw,WorkerEvent::Toast(result.unwrap_or_else(|e|e).into()));
                        }
                        for side in [PaneId::Left,PaneId::Right] {emit(&queue,hwnd_raw,WorkerEvent::RefreshPane(side));}
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::Toast("设备操作线程不可用".into()));}
                }
                Ok(WorkerCmd::ShareCandidates(id,index))=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("luma-share-members".into()).spawn(move||{
                        let result=crate::sharing::members();
                        tracing::debug!(target:"luma_files::sharing",id,count=result.as_ref().map_or(0,Vec::len),error=result.as_ref().err().copied().unwrap_or(0),"可选账户");
                        emit(&queue,hwnd_raw,WorkerEvent::Candidates(id,index,result));
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::Candidates(id,index,Err(8)));}
                }
                Ok(WorkerCmd::EditShare{id,path,change})=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("luma-share-edit".into()).spawn(move||{
                        let result=change.apply();
                        tracing::debug!(target:"luma_files::sharing",id,error=result.err().unwrap_or(0),"共享权限更新");
                        let text=match result {
                            Ok(())=>"共享权限已保存并核对".into(),
                            Err(5)=>"没有更改共享权限的权限".into(),
                            Err(1306)=>"共享已变化，未覆盖。请核对最新权限".into(),
                            Err(299)=>"已提交，但无法确认结果。请检查共享权限".into(),
                            Err(code)=>format!("更改共享权限失败（错误 {code}）"),
                        };
                        emit(&queue,hwnd_raw,WorkerEvent::Toast(text));
                        emit(&queue,hwnd_raw,WorkerEvent::Shares(id,crate::sharing::inspect(&path)));
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::Shares(id,Err(8)));}
                }
                Ok(WorkerCmd::ReadShares{id,path})=>{
                    let queue=events.clone();
                    if std::thread::Builder::new().name("luma-share-info".into()).spawn(move||{
                        let result=crate::sharing::inspect(&path);
                        tracing::debug!(target:"luma_files::sharing",id,count=result.as_ref().map_or(0,Vec::len),error=result.as_ref().err().copied().unwrap_or(0),"共享信息");
                        emit(&queue,hwnd_raw,WorkerEvent::Shares(id,result));
                    }).is_err(){emit(&events,hwnd_raw,WorkerEvent::Shares(id,Err(8)));}
                }
                Ok(WorkerCmd::ShowProperties { path, owner_hwnd, page }) => {
                    if page.as_deref()==Some("共享") {
                        let queue=events.clone();
                        if std::thread::Builder::new().name("luma-sharing-properties".into()).spawn(move||{
                            use windows::Win32::{System::Ole::{OleInitialize,OleUninitialize},UI::Shell::{SHObjectProperties,SHOP_FILEPATH}};
                            use windows::core::HSTRING;
                            let ok=unsafe{
                                if OleInitialize(None).is_ok(){
                                    let result=SHObjectProperties(Some(HWND(owner_hwnd as _)),SHOP_FILEPATH,&HSTRING::from(path.as_os_str()),&HSTRING::from("共享")).as_bool();
                                    OleUninitialize();
                                    result
                                }else{false}
                            };
                            if !ok {emit(&queue,hwnd_raw,WorkerEvent::Toast("无法打开 Windows 共享属性，请检查共享服务".into()));}
                        }).is_err(){emit(&events,hwnd_raw,WorkerEvent::Toast("无法启动共享属性".into()));}
                    } else if let Some(tab_name) = page {
                        use windows::core::{HSTRING, PCWSTR};
                        use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
                        use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
                        let verb = HSTRING::from("properties");
                        let file_w = HSTRING::from(path.to_string_lossy().as_ref());
                        let param_w = HSTRING::from(tab_name.as_str());
                        let mut sei = SHELLEXECUTEINFOW {
                            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                            fMask: SEE_MASK_INVOKEIDLIST,
                            hwnd: HWND(owner_hwnd as *mut std::ffi::c_void),
                            lpVerb: PCWSTR(verb.as_ptr()),
                            lpFile: PCWSTR(file_w.as_ptr()),
                            lpParameters: PCWSTR(param_w.as_ptr()),
                            nShow: SW_SHOW.0,
                            ..Default::default()
                        };
                        let ok = unsafe { ShellExecuteExW(&mut sei).is_ok() };
                        if !ok {
                            let owner = if owner_hwnd != 0 {
                                Some(HWND(owner_hwnd as *mut std::ffi::c_void))
                            } else {
                                None
                            };
                            let _ = file_engine::shell::invoke_native(
                                &ShellLocation::Path(path),
                                NativeVerb::Properties,
                                owner,
                            );
                        }
                    } else {
                        let queue = events.clone();
                        if std::thread::Builder::new().name("luma-native-properties".into()).spawn(move || {
                            let owner = (owner_hwnd != 0).then_some(HWND(owner_hwnd as *mut _));
                            if file_engine::shell::invoke_native(&ShellLocation::Path(path), NativeVerb::Properties, owner).is_err() {
                                emit(&queue, hwnd_raw, WorkerEvent::Toast("无法打开系统属性页".into()));
                            }
                        }).is_err() {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("无法启动属性任务".into()));
                        }
                    }
                }
                Ok(WorkerCmd::ScanProperties { path, token }) => {
                    let ev = Arc::clone(&events);
                    let hw = hwnd_raw;
                    let fallback = token.clone();
                    if std::thread::Builder::new().name("luma-folder-stats".into()).spawn(move || {
                        let send = |s: &crate::folder_stats::Stats, done| {
                            emit(&ev, hw, WorkerEvent::FolderStats { token: token.clone(), labels: s.labels(done) });
                        };
                        let start = std::time::Instant::now();
                        let result = crate::folder_stats::scan(&path, true, || token.strong_count() == 0, |s| send(s, false));
                        tracing::trace!(target: "luma_files::menu", elapsed_ms = start.elapsed().as_millis() as u64, cancelled = result.is_none(), "属性递归统计结束");
                        if let Some(stats) = result { send(&stats, true); }
                    }).is_err() {
                        emit(&events, hw, WorkerEvent::FolderStats { token: fallback, labels: ("无法启动统计".into(), "—".into(), "—".into()) });
                    }
                }
                Ok(WorkerCmd::LoadPropertySummary { summary }) => {
                    let ev = Arc::clone(&events);
                    let hw = hwnd_raw;
                    let mut fallback = summary.clone();
                    if std::thread::Builder::new().name("luma-prop-summary".into()).spawn(move || {
                        use crate::property_summary::{Item, Volume};
                        use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeInformationW};
                        let paths = Arc::downgrade(&summary.paths);
                        let stop = || paths.strong_count() <= 1;
                        let result = summary.resolve(|path| {
                            if let Some(root) = crate::state::drive_root(path) {
                                let w = windows::core::HSTRING::from(root);
                                let mut label = [0u16; 261];
                                let mut fs = [0u16; 64];
                                let mut total = 0u64;
                                let mut avail = 0u64;
                                let mut volume = Volume::default();
                                if paths.upgrade().is_some_and(|items| items.len() > 1) {
                                    volume.identity = crate::property_summary::volume_identity(path);
                                }
                                unsafe {
                                    if GetVolumeInformationW(&w, Some(&mut label), None, None, None, Some(&mut fs)).is_ok() {
                                        volume.label = String::from_utf16_lossy(&label).trim_end_matches('\0').to_owned();
                                        volume.fs = String::from_utf16_lossy(&fs).trim_end_matches('\0').to_owned();
                                    }
                                    if GetDiskFreeSpaceExW(&w, Some(&mut avail), Some(&mut total), None).is_ok()
                                        && total > 0 && avail <= total
                                    {
                                        volume.space = Some((total, avail));
                                    }
                                }
                                return Item::Drive(volume);
                            }
                            match std::fs::symlink_metadata(path) {
                                Ok(md) if md.is_dir() => {
                                    let size = crate::folder_stats::scan(path, false, stop, |_| {}).and_then(|s| s.total());
                                    Item::Folder(size)
                                }
                                Ok(md) => Item::File(md.len()),
                                Err(_) => Item::Unknown,
                            }
                        });
                        if let Some(done) = result {
                            tracing::trace!(target: "luma_files::menu", count = done.paths.len(), "属性摘要读取完成");
                            emit(&ev, hw, WorkerEvent::PropertySummaryReady(done));
                        }
                    }).is_err() {
                        fallback.detail = "无法启动属性读取任务".into();
                        emit(&events, hw, WorkerEvent::PropertySummaryReady(fallback));
                    }
                }
                Ok(WorkerCmd::LoadPropertiesAcl { path }) => {
                    let ev_c = Arc::clone(&events);
                    let hw = hwnd_raw;
                    let _ = std::thread::Builder::new()
                        .name("luma-prop-acl".into())
                        .spawn(move || {
                            use std::os::windows::process::CommandExt;
                            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                            let mut out_lines = Vec::new();
                            if !path.to_string_lossy().to_ascii_lowercase().starts_with("shell:")
                                && let Ok(out) = std::process::Command::new("icacls.exe")
                                    .arg(&path)
                                    .creation_flags(CREATE_NO_WINDOW)
                                    .output()
                            {
                                let txt = String::from_utf8_lossy(&out.stdout);
                                for raw in txt.lines() {
                                    let s = raw.trim();
                                    if s.is_empty()
                                        || s.starts_with("Successfully processed")
                                        || s.contains("已成功处理")
                                    {
                                        continue;
                                    }
                                    let cleaned = s
                                        .strip_prefix(path.to_string_lossy().as_ref())
                                        .unwrap_or(s)
                                        .trim();
                                    if !cleaned.is_empty() {
                                        out_lines.push(cleaned.to_string());
                                    }
                                }
                            }
                            let mut owner_name: Option<String> = None;
                            if !path.to_string_lossy().to_ascii_lowercase().starts_with("shell:")
                                && let Ok(out) = std::process::Command::new("cmd.exe")
                                    .args(["/C", "dir", "/Q", "/A"])
                                    .arg(&path)
                                    .creation_flags(CREATE_NO_WINDOW)
                                    .output()
                            {
                                let txt = String::from_utf8_lossy(&out.stdout);
                                let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                for l in txt.lines() {
                                    if !fname.is_empty() && l.contains(fname) {
                                        for tok in l.split_whitespace() {
                                            if tok.contains('\\') {
                                                owner_name = Some(tok.to_string());
                                                break;
                                            }
                                        }
                                        if owner_name.is_some() {
                                            break;
                                        }
                                    }
                                }
                            }
                            emit(&ev_c, hw, WorkerEvent::PropertiesAclLoaded { path, acl_lines: out_lines, owner_name });
                        });
                }
                Ok(cmd @ (WorkerCmd::UndoLast | WorkerCmd::RedoLast)) if active_transfers.load(std::sync::atomic::Ordering::Acquire)==0 && {
                    let stack=undo_log.lock().unwrap_or_else(|e|e.into_inner());
                    if matches!(cmd,WorkerCmd::RedoLast){matches!(stack.redo.last(),Some((session::Redo::Local(_),_)))}
                    else{stack.latest().is_some_and(|e|stack.local.contains_key(&e.0))}
                }=>{
                    let mut stack=undo_log.lock().unwrap_or_else(|e|e.into_inner());
                    let redo=matches!(cmd,WorkerCmd::RedoLast);
                    if let Some(message)=stack.local_action(&browser,redo){
                        tracing::debug!(target:"luma_files::history",redo,"session");
                        stack.publish(&events,hwnd_raw);
                        emit(&events,hwnd_raw,WorkerEvent::Toast(message));
                        for side in [PaneId::Left,PaneId::Right]{emit(&events,hwnd_raw,WorkerEvent::RefreshPane(side));}
                    }
                }
                Ok(WorkerCmd::RedoLast) => {
                    let notify = |s: String| emit(&events, hwnd_raw, WorkerEvent::Toast(s));
                    if active_transfers.load(std::sync::atomic::Ordering::Acquire) != 0 {
                        notify("请等文件操作结束后再重做".into());
                        continue;
                    }
                    let mut stack = undo_log.lock().unwrap_or_else(|e| e.into_inner());
                    let Some((session::Redo::Move(action), label)) = stack.redo.last().cloned() else {
                        notify("当前没有可重做的移动或重命名".into());
                        continue;
                    };
                    let result = replay_move(&browser, action);
                    tracing::debug!(target: "luma_files::history", ok=result.is_ok(), "redo");
                    match result {
                        Ok(ItemResult::Done { undo, recovery_id, .. }) => {
                            stack.redo.pop();
                            match persist_undo(&browser, undo, recovery_id) {
                                Ok(id) => {
                                    stack.entries.push((id, label));
                                    stack.blocked = false;
                                    notify("已重做".into());
                                }
                                Err(_) => {
                                    stack.record(None);
                                    notify("重做成功，但未能保存新的撤销记录".into());
                                }
                            }
                            stack.publish(&events, hwnd_raw);
                            for pane in [PaneId::Left, PaneId::Right] {
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(pane));
                            }
                        }
                        Err(Error::Conflict) => notify("目标已被占用，重做已停止".into()),
                        Err(e) => notify(format!("重做失败：{}", friendly_error(&e))),
                        _ => notify("未执行重做".into()),
                    }
                }
                Ok(cmd @ (WorkerCmd::UndoLast | WorkerCmd::UndoById { .. })) => {
                    if active_transfers.load(std::sync::atomic::Ordering::Acquire) != 0 {
                        emit(&events, hwnd_raw, WorkerEvent::Toast("请等文件操作结束后再撤销".into()));
                        continue;
                    }
                    let id = match cmd {
                        WorkerCmd::UndoById { id } => Some(id),
                        _ => undo_log.lock().unwrap_or_else(|e| e.into_inner()).latest().map(|e| e.0),
                    };
                    let Some(id) = id else {
                        emit(&events, hwnd_raw, WorkerEvent::Toast("当前操作不可撤销，已回收项目请在回收站还原".into()));
                        continue;
                    };
                    match browser.apply_saved_undo(undo_journal_path(), id).and_then(wait_result) {
                        Ok(ItemResult::Done { retained_source, undo, .. }) => {
                            let mut stack = undo_log.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(reverse) = undo {
                                let label = stack.entries.iter().find(|e| e.0 == id)
                                    .map(|e| e.1.clone()).unwrap_or_else(|| "移动".into());
                                stack.redo.push((session::Redo::Move(reverse.into_action()), label));
                            } else {
                                stack.redo.clear();
                            }
                            stack.entries.retain(|e| e.0 != id);
                            stack.publish(&events, hwnd_raw);
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                            let message = retained_source.map(|p| format!("已恢复原件，目标副本暂存于 {}", p.display()))
                                .unwrap_or_else(|| "已撤销选定操作".into());
                            emit(&events, hwnd_raw, WorkerEvent::Toast(message));
                        }
                        Err(e) | Ok(ItemResult::Failed(e)) => {
                            let message = if matches!(e, Error::Conflict) {
                                "原位置已被占用或此记录已处理，请核对后重试".to_string()
                            } else {
                                format!("撤销失败：{}", friendly_error(&e))
                            };
                            emit(&events, hwnd_raw, WorkerEvent::Toast(message));
                        }
                        _ => emit(&events, hwnd_raw, WorkerEvent::Toast("未执行撤销，请核对记录".into())),
                    }
                }
                Ok(WorkerCmd::ReviewReplacements) => {
                    let queue = events.clone();
                    if let Err(e) = std::thread::Builder::new().name("luma-replacement-review".into()).spawn(move ||
                        conflicts::review(&queue, hwnd_raw)) {
                        emit(&events, hwnd_raw, WorkerEvent::Toast(format!("无法读取替换备份：{e}")));
                    }
                }
                Ok(WorkerCmd::ReconcileCrossVolume { id }) => {
                    let result = browser.reconcile_cross_volume_move(undo_journal_path(), id).and_then(wait_result);
                    let message = match result {
                        Ok(status) => {
                            let mut stack = undo_log.lock().unwrap_or_else(|e| e.into_inner());
                            stack.entries.retain(|e| e.0 != id);
                            if status == CrossVolumeState::Available {
                                stack.entries.push((id, format!("跨卷移动 #{id}")));
                                stack.entries.sort_by_key(|entry| entry.0);
                            }
                            stack.publish(&events, hwnd_raw);
                            drop(stack);
                            for pane in [PaneId::Left, PaneId::Right] {
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(pane));
                            }
                            match status {
                                CrossVolumeState::Available => "目标已就位，已恢复撤销记录",
                                CrossVolumeState::Restored => "原件已在原位置，暂存内容已保留",
                                _ => "原件完好，空暂存记录已关闭",
                            }.to_string()
                        }
                        Err(e) => format!("未完成核对，请检查两侧路径和暂存内容。{}", friendly_error(&e)),
                    };
                    emit(&events, hwnd_raw, WorkerEvent::Toast(message));
                }
                Ok(WorkerCmd::ListCrossVolumeBackups) => {
                    use std::sync::atomic::Ordering::SeqCst;
                    let generation = backup_epoch.fetch_add(1, SeqCst) + 1;
                    let j = undo_journal_path();
                    let list = match browser.active_cross_volume_recoveries(j.clone()).and_then(wait_result) {
                        Ok(list) => list,
                        Err(e) => {
                            emit(&events, hwnd_raw, WorkerEvent::CrossVolumeBackupsLoaded(Vec::new()));
                            emit(&events, hwnd_raw, WorkerEvent::Toast(format!("备份记录读取失败：{}", friendly_error(&e))));
                            continue;
                        }
                    };
                    let mut out = Vec::with_capacity(list.len());
                    for rec in list {
                        let state = match rec.state {
                            CrossVolumeState::Available => CrossVolumeBackupStateUi::Available,
                            CrossVolumeState::Restored => CrossVolumeBackupStateUi::Restored,
                            CrossVolumeState::Discarded => continue,
                            CrossVolumeState::NeedsInspection => CrossVolumeBackupStateUi::NeedsInspection,
                            CrossVolumeState::CleanupPending => CrossVolumeBackupStateUi::CleanupPending,
                        };
                        let backup_path = crate::engine_worker::format_cross_volume_backup_path(
                            rec.state == CrossVolumeState::Restored,
                            matches!(rec.state, CrossVolumeState::NeedsInspection | CrossVolumeState::CleanupPending),
                            &rec.source_backup,
                            &rec.destination_backup,
                        );
                        out.push(CrossVolumeBackupUi {
                            incomplete: rec.incomplete,
                            id: rec.id,
                            state,
                            original: rec.original.to_string_lossy().into_owned(),
                            destination: rec.destination.to_string_lossy().into_owned(),
                            backup_path,
                            files: None,
                            logical_bytes: None,
                        });
                    }
                    emit(&events, hwnd_raw, WorkerEvent::CrossVolumeBackupsLoaded(out.clone()));
                    let latest = backup_epoch.clone();
                    let reader = browser.clone();
                    let notify = events.clone();
                    if let Err(e) = std::thread::Builder::new().name("luma-backup-space".into()).spawn(move || {
                        for index in 0..out.len() {
                            if latest.load(SeqCst) != generation {
                                return;
                            }
                            let rec = &mut out[index];
                            if matches!(rec.state, CrossVolumeBackupStateUi::Available | CrossVolumeBackupStateUi::Restored)
                                && let Ok(sr) = reader.cross_volume_backup_space(j.clone(), rec.id)
                                && let Ok(Some(sp)) = sr.wait(Duration::from_secs(5))
                            {
                                rec.files = Some(sp.files);
                                rec.logical_bytes = Some(sp.logical_bytes);
                            }
                            if (index == 4 || index + 1 == out.len()) && latest.load(SeqCst) == generation {
                                emit(&notify, hwnd_raw, WorkerEvent::CrossVolumeBackupsLoaded(out.clone()));
                            }
                        }
                    }) {
                        tracing::warn!(error = %e, "备份容量统计未启动");
                    }
                }
                Ok(WorkerCmd::DiscardCrossVolumeBackup { id, confirmed_state }) => {
                    let j = undo_journal_path();
                    let eng_state = match confirmed_state {
                        CrossVolumeBackupStateUi::Available => CrossVolumeState::Available,
                        CrossVolumeBackupStateUi::Restored => CrossVolumeState::Restored,
                        CrossVolumeBackupStateUi::Discarded => CrossVolumeState::Discarded,
                        CrossVolumeBackupStateUi::NeedsInspection => CrossVolumeState::NeedsInspection,
                        CrossVolumeBackupStateUi::CleanupPending => CrossVolumeState::CleanupPending,
                    };
                    match browser
                        .discard_cross_volume_backup(j, id, eng_state)
                        .and_then(wait_result)
                    {
                        Ok(()) => {
                            let mut stack = undo_log.lock().unwrap_or_else(|e| e.into_inner());
                            stack.entries.retain(|e| e.0 != id);
                            stack.publish(&events, hwnd_raw);
                            emit(&events, hwnd_raw, WorkerEvent::Toast("已确认清理选中的跨卷备份副本".to_string()));
                        }
                        Err(e) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(format!("清理备份失败：{}", friendly_error(&e))));
                        }
                    }
                }
                Ok(WorkerCmd::CloseTab { tab_id }) => {
                    devices.borrow_mut().retain(|(id, _), _| *id != tab_id);
                    shares.borrow_mut().retain(|(id, _), _| *id != tab_id);
                    query_pages.retain(|(id, _), _| *id != tab_id);
                    for p in [PaneId::Left, PaneId::Right] {
                        if let Some(w) = pane_watches.remove(&(tab_id, p)) {
                            w.cancel();
                        }
                        pane_locs.remove(&(tab_id, p));
                    }
                }
                Ok(WorkerCmd::EmptyRecycleBin { owner_hwnd, root }) => {
                    let Some(recycle_guard) = RecycleOpGuard::try_acquire() else {
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::Toast("回收站正在执行删除或清空操作，请等待当前操作完成…".to_string()),
                        );
                        continue;
                    };
                    emit(&events, hwnd_raw, WorkerEvent::Toast("正在清空回收站…".to_string()));
                    let ev_c = Arc::clone(&events);
                    let hw = hwnd_raw;
                    let _ = std::thread::Builder::new()
                        .name("luma-empty-recycle".into())
                        .spawn(move || {
                            let _recycle_guard = recycle_guard;
                            use windows::core::{HSTRING, PCWSTR};
                            use windows::Win32::UI::Shell::SHEmptyRecycleBinW;
                            let root_w = root.as_deref().map(HSTRING::from);
                            let root_pcw = root_w.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null());
                            let res = unsafe {
                                SHEmptyRecycleBinW(
                                    Some(HWND(owner_hwnd as *mut std::ffi::c_void)),
                                    root_pcw,
                                    0,
                                )
                            };
                            match res {
                                Ok(()) => {
                                    emit(&ev_c, hw, WorkerEvent::RefreshPane(PaneId::Left));
                                    emit(&ev_c, hw, WorkerEvent::RefreshPane(PaneId::Right));
                                    let msg = match &root {
                                        Some(r) => format!("已清空 {r} 回收站"),
                                        None => "已清空回收站".to_string(),
                                    };
                                    emit(&ev_c, hw, WorkerEvent::Toast(msg));
                                }
                                Err(e) => {
                                    const E_CANCELLED: u32 = 0x8007_04C7;
                                    const E_UNEXPECTED_EMPTY: u32 = 0x8000_FFFF;
                                    let code = e.code().0 as u32;
                                    if code == E_CANCELLED {
                                        // User cancelled native confirmation dialog
                                    } else if code == E_UNEXPECTED_EMPTY {
                                        emit(&ev_c, hw, WorkerEvent::Toast("回收站已为空".to_string()));
                                    } else {
                                        emit(&ev_c, hw, WorkerEvent::Toast(format!("清空回收站失败：{e}")));
                                    }
                                }
                            }
                        });
                }
                Ok(WorkerCmd::RestoreRecycleItems { targets }) => {
                    let Some(recycle_guard) = RecycleOpGuard::try_acquire() else {
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::Toast("回收站正在执行删除或清空操作，请等待当前操作完成…".to_string()),
                        );
                        continue;
                    };
                    let ev_c = Arc::clone(&events);
                    let hw = hwnd_raw;
                    let _ = std::thread::Builder::new()
                        .name("luma-restore-recycle".into())
                        .spawn(move || {
                            let _recycle_guard = recycle_guard;
                            let mut restored = 0usize;
                            let mut failed = 0usize;
                            let mut renamed = 0usize;
                            let mut pending = 0usize;
                            let mut first_failure = None;
                            for r_path in targets {
                                match restore_recycle_item(&r_path) {
                                    Ok((index, cleaned)) => {
                                        restored += 1;
                                        renamed += usize::from(index != 0);
                                        pending += usize::from(!cleaned);
                                    }
                                    Err(reason) => {
                                        failed += 1;
                                        first_failure.get_or_insert(reason);
                                    }
                                }
                            }
                            emit(&ev_c, hw, WorkerEvent::RefreshPane(PaneId::Left));
                            emit(&ev_c, hw, WorkerEvent::RefreshPane(PaneId::Right));
                            let mut msg = format!("已还原 {restored} 个项目");
                            if renamed > 0 {
                                msg.push_str(&format!("，其中 {renamed} 个已另存为新名称"));
                            }
                            if let Some(reason) = first_failure {
                                msg.push_str(&format!("，{failed} 个失败：{reason}"));
                            }
                            if pending > 0 {
                                msg.push_str(&format!("，{pending} 条回收站记录未清理"));
                            }
                            tracing::debug!(target: "luma_files::restore", restored, renamed, failed, pending, ?first_failure);
                            emit(&ev_c, hw, WorkerEvent::Toast(msg));
                        });
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let mut newly_ready = false;
                    building_drives.retain(|drv| {
                        let still_building = mft_engines.get(drv).is_some_and(|eng| {
                            matches!(
                                eng.index_status().state,
                                IndexState::Building | IndexState::Rebuilding | IndexState::CatchingUp
                            )
                        });
                        if !still_building {
                            newly_ready = true;
                        }
                        still_building
                    });

                    if !pending_index_drives.is_empty() {
                        let any_building = mft_engines.values().any(|eng| {
                            matches!(
                                eng.index_status().state,
                                IndexState::Building | IndexState::Rebuilding
                            )
                        });
                        if !any_building
                            && let Some(next_drv) = pending_index_drives.pop_front()
                            && !mft_engines.contains_key(&next_drv)
                            && let Ok(eng) = Engine::start(next_drv, mft_db_path(next_drv))
                        {
                            building_drives.insert(next_drv);
                            mft_engines.insert(next_drv, eng);
                        }
                    }

                    if (newly_ready || mft_engines.is_empty()) && !active_searches.is_empty() {
                        let keys: Vec<(u64, PaneId)> = active_searches.keys().copied().collect();
                        for key in keys {
                            let Some((req_gen, q_trimmed, within_dir)) = active_searches.get(&key).cloned() else {
                                continue;
                            };
                            let (tab_id, pane) = key;
                            if is_pane_gen_stale(tab_id, pane, req_gen) {
                                active_searches.remove(&key);
                                continue;
                            }
                            let (rows, warming_hint) = if let Some(ipc_res) =
                                search_via_daemon_ipc(&q_trimmed, within_dir.as_deref(), 250)
                            {
                                ipc_res
                            } else {
                                let target_drive = within_dir
                                    .as_deref()
                                    .and_then(crate::engine_worker::extract_drive_letter);
                                run_mft_and_walk_search(
                                    &mft_engines,
                                    &pending_index_drives,
                                    &q_trimmed,
                                    within_dir.as_deref(),
                                    target_drive,
                                    &mut next_req_id,
                                )
                            };
                            if !warming_hint {
                                active_searches.remove(&key);
                            }
                            if !is_pane_gen_stale(tab_id, pane, req_gen) {
                                emit(
                                    &events,
                                    hwnd_raw,
                                    WorkerEvent::SearchResults {
                                        tab_id,
                                        req_gen,
                                        pane,
                                        entries: rows,
                                        warming_hint,
                                    append: false,
                                    },
                                );
                            }
                        }
                    }
                    // Poll per-(tab_id, pane) WatchSubscriptions so every open tab stays live across tab switches!
                    let mut refresh_slots = Vec::new();
                    for (&(tid, pane), sub) in &pane_watches {
                        let mut changed = false;
                        while let Ok(Some(ev)) = sub.try_next() {
                            if matches!(
                                ev.change,
                                DirectoryChange::Upserted(_)
                                    | DirectoryChange::Removed(_)
                                    | DirectoryChange::Renamed { .. }
                                    | DirectoryChange::ResetRequired
                            ) {
                                changed = true;
                            }
                        }
                        if changed {
                            refresh_slots.push((tid, pane));
                        }
                    }
                    for (tid, pane) in refresh_slots {
                        if let Some(loc) = pane_locs.get(&(tid, pane)).cloned() {
                            let p = loc.path().to_string_lossy().into_owned();
                            prefetch_cache
                                .borrow_mut()
                                .invalidate(&crate::state::normalize_path_key(&p));
                            load_pane(
                                tid,
                                0,
                                pane,
                                &p,
                                None,
                                include_hidden,
                                include_system,
                                &browser,
                                &mut pane_locs,
                                &mut pane_tab_ids,
                                &mut pane_watches,
                                &mut next_req_id,
                                &events,
                            );
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        for (_, w) in pane_watches {
            w.cancel();
        }
        for (_, eng) in mft_engines {
            eng.shutdown();
        }
        drop(browser);
    }
}


/// Sanitizes filenames for MTP / portable devices by replacing illegal device characters
/// (`\/:*?"<>|`), trimming trailing dots/spaces, and clamping length to 220 characters.
pub fn sanitize_mtp_filename(name: &str) -> String {
    let mut cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        cleaned = "file".to_string();
    }
    if cleaned.chars().count() > 220 {
        cleaned = cleaned.chars().take(220).collect();
    }
    cleaned
}


/// Pure balanced ETA filter:
/// - Downward: updates smoothly when `s <= 20`, `dt_down >= 2.0s`, or drop >= 8s.
/// - Upward: strictly requires BOTH `dt_up >= 4.0s` AND `raw_s > prev * 1.20`,
///   and strictly caps single upward step to `<= floor(prev * 1.15)` (or `prev + 1` when `prev < 7`).
pub(crate) fn smooth_eta_step(
    prev: Option<u64>,
    raw_s: u64,
    dt_down_secs: f64,
    dt_up_secs: f64,
) -> (u64, bool, bool) {
    let Some(p) = prev else {
        return (raw_s, true, true);
    };
    if raw_s < p {
        if raw_s <= 20 || dt_down_secs >= 2.0 || p.saturating_sub(raw_s) >= 8 {
            return (raw_s, true, false);
        }
        return (p, false, false);
    }
    if raw_s > p {
        let thresh = p.saturating_mul(120) / 100;
        if dt_up_secs >= 4.0 && raw_s > thresh {
            let max_step = if p >= 7 {
                p.saturating_mul(115) / 100
            } else {
                p + 1
            };
            return (raw_s.min(max_step), false, true);
        }
    }
    (p, false, false)
}


// =============================================================================
// Virtual Archive Filesystem Engine (.zip / .rar / .7z) — Offline Zero-Crate
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArchiveRawEntry {
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_secs: Option<i64>,
}

fn dos_datetime_to_unix(dos_date: u16, dos_time: u16) -> Option<i64> {
    let year = 1980 + ((dos_date >> 9) & 0x7F) as i32;
    let month = ((dos_date >> 5) & 0x0F) as u32;
    let day = (dos_date & 0x1F) as u32;
    let hour = ((dos_time >> 11) & 0x1F) as i64;
    let minute = ((dos_time >> 5) & 0x3F) as i64;
    let second = ((dos_time & 0x1F) as i64) * 2;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = (era as i64) * 146_097 + (doe as i64) - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Pure-Rust ZIP Central Directory parser (instant, zero subprocess overhead).
fn zip_uncompressed_size(size:u64, mut extra:&[u8])->Result<u64,String>{
    if size!=u32::MAX as u64{return Ok(size);}
    // 仅未压缩长度为哨兵时才读取 ZIP64 附加字段的首个 64 位值。
    while extra.len()>=4 {
        let tag=u16::from_le_bytes([extra[0],extra[1]]);
        let len=u16::from_le_bytes([extra[2],extra[3]]) as usize;
        let field=extra.get(4..4+len).ok_or("ZIP 附加字段不完整")?;
        if tag==1 {
            let raw=field.get(..8).ok_or("ZIP64 文件长度不完整")?;
            return Ok(u64::from_le_bytes(raw.try_into().unwrap()));
        }
        extra=&extra[4+len..];
    }
    Err("ZIP64 文件长度缺失".into())
}
#[test]
fn zip64_size_requires_complete_extra(){
    let sentinel=u32::MAX as u64;
    let mut extra=vec![0x75,0x70,1,0,5,1,0,8,0];
    assert!(zip_uncompressed_size(sentinel,&extra).is_err());
    extra.extend_from_slice(&3u64.to_le_bytes());
    assert_eq!(zip_uncompressed_size(sentinel,&extra),Ok(3));
    assert_eq!(zip_uncompressed_size(11,&extra),Ok(11));
    assert!(zip_uncompressed_size(sentinel,&[]).is_err());
}

pub(crate) fn parse_zip_central_directory(bytes: &[u8]) -> Result<Vec<ArchiveRawEntry>, String> {
    if bytes.len() < 22 {
        return Err("ZIP 文件过小".to_string());
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    let mut pos = bytes.len() - 22;
    loop {
        if bytes[pos..pos + 4] == [0x50, 0x4B, 0x05, 0x06] {
            let comment_len = u16::from_le_bytes([bytes[pos + 20], bytes[pos + 21]]) as usize;
            if pos + 22 + comment_len == bytes.len() {
                eocd_pos = Some(pos);
                break;
            }
        }
        if pos == search_start {
            break;
        }
        pos -= 1;
    }
    let eocd = eocd_pos.ok_or_else(|| "未找到 ZIP EOCD 记录".to_string())?;
    let total_entries = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]);
    let cd_size = u32::from_le_bytes([bytes[eocd + 12], bytes[eocd + 13], bytes[eocd + 14], bytes[eocd + 15]]);
    let cd_offset = u32::from_le_bytes([bytes[eocd + 16], bytes[eocd + 17], bytes[eocd + 18], bytes[eocd + 19]]);
    if total_entries == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        return Err("ZIP64_FALLBACK".to_string());
    }
    let mut cur = cd_offset as usize;
    let cd_end = cur.saturating_add(cd_size as usize).min(bytes.len());
    let mut out = Vec::with_capacity(total_entries as usize);
    while cur + 46 <= cd_end {
        if bytes[cur..cur + 4] != [0x50, 0x4B, 0x01, 0x02] {
            break;
        }
        let mod_time = u16::from_le_bytes([bytes[cur + 12], bytes[cur + 13]]);
        let mod_date = u16::from_le_bytes([bytes[cur + 14], bytes[cur + 15]]);
        let uncomp_size = u32::from_le_bytes([bytes[cur + 24], bytes[cur + 25], bytes[cur + 26], bytes[cur + 27]]) as u64;
        let name_len = u16::from_le_bytes([bytes[cur + 28], bytes[cur + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[cur + 30], bytes[cur + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[cur + 32], bytes[cur + 33]]) as usize;
        let ext_attr = u32::from_le_bytes([bytes[cur + 38], bytes[cur + 39], bytes[cur + 40], bytes[cur + 41]]);
        let name_start = cur + 46;
        let name_end = name_start + name_len;
        if name_end > bytes.len() {
            break;
        }
        if name_end + extra_len + comment_len > cd_end { return Err("ZIP 目录条目不完整".into()); }
        let raw = &bytes[name_start..name_end];
        if bytes[cur+9] & 8 != 0 && std::str::from_utf8(raw).is_err() {
            return Err("ZIP 文件名 UTF-8 标记无效".into());
        }
        let extra=&bytes[name_end..name_end+extra_len];
        let uncomp_size=zip_uncompressed_size(uncomp_size,extra)?;
        let raw_name = file_engine::archive::zip_member_name(raw, extra);
        let is_dir = raw_name.ends_with('/') || raw_name.ends_with('\\') || (ext_attr & 0x10) != 0;
        let norm = crate::state::normalize_archive_inner_path(&raw_name);
        if !norm.is_empty() {
            out.push(ArchiveRawEntry {
                path: norm,
                is_dir,
                size_bytes: if is_dir { 0 } else { uncomp_size },
                modified_secs: dos_datetime_to_unix(mod_date, mod_time),
            });
        }
        cur = name_end + extra_len + comment_len;
    }
    Ok(out)
}

/// Parses `7z l -slt -ba <archive>` output into `ArchiveRawEntry` items.
pub(crate) fn parse_7z_slt_output(stdout: &str) -> Vec<ArchiveRawEntry> {
    let mut out = Vec::new();
    let mut cur_path = String::new();
    let mut cur_size = 0u64;
    let mut cur_dir = false;
    let flush = |out: &mut Vec<ArchiveRawEntry>, path: &mut String, size: &mut u64, is_dir: &mut bool| {
        let norm = crate::state::normalize_archive_inner_path(path);
        if !norm.is_empty() {
            out.push(ArchiveRawEntry {
                path: norm,
                is_dir: *is_dir,
                size_bytes: if *is_dir { 0 } else { *size },
                modified_secs: None,
            });
        }
        path.clear();
        *size = 0;
        *is_dir = false;
    };
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut out, &mut cur_path, &mut cur_size, &mut cur_dir);
            continue;
        }
        if let Some(v) = trimmed.strip_prefix("Path = ") {
            cur_path = v.trim().to_string();
        } else if let Some(v) = trimmed.strip_prefix("Size = ") {
            cur_size = v.trim().parse::<u64>().unwrap_or(0);
        } else if let Some(v) = trimmed.strip_prefix("Folder = ") {
            cur_dir = v.trim() == "+";
        } else if let Some(v) = trimmed.strip_prefix("Attributes = ")
            && (v.starts_with('D') || v.contains(" D"))
        {
            cur_dir = true;
        }
    }
    flush(&mut out, &mut cur_path, &mut cur_size, &mut cur_dir);
    out
}

/// Parses `bsdtar -tvf <archive>` (`tar.exe -tvf`) output into `ArchiveRawEntry` items.
pub(crate) fn parse_tar_tvf_output(stdout: &str) -> Vec<ArchiveRawEntry> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let t = line.trim_end();
        if t.len() < 12 {
            continue;
        }
        let is_dir_flag = t.starts_with('d');
        let mut parts = t.split_whitespace();
        let _perms = parts.next();
        let _links = parts.next();
        let _user = parts.next();
        let _group = parts.next();
        let size_bytes = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let _mon = parts.next();
        let _day = parts.next();
        let Some(time_or_yr) = parts.next() else { continue };
        let mut rem = t;
        let mut ok = true;
        for _ in 0..8 {
            rem = rem.trim_start();
            if let Some(sp) = rem.find(char::is_whitespace) {
                rem = &rem[sp..];
            } else {
                ok = false;
                break;
            }
        }
        if !ok || time_or_yr.is_empty() {
            continue;
        }
        let raw_name = rem.trim_start();
        let is_dir = is_dir_flag || raw_name.ends_with('/') || raw_name.ends_with('\\');
        let norm = crate::state::normalize_archive_inner_path(raw_name);
        if !norm.is_empty() {
            out.push(ArchiveRawEntry {
                path: norm,
                is_dir,
                size_bytes: if is_dir { 0 } else { size_bytes },
                modified_secs: None,
            });
        }
    }
    out
}

/// Formats a byte size cleanly for virtual archive rows.
fn format_archive_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Builds immediate child `FileRow` items for `inner_dir` inside an archive,
/// synthesizing implicit parent folders when archives omit explicit directory entries.
pub(crate) fn build_archive_dir_rows(
    archive_path: &str,
    inner_dir: &str,
    raw_entries: &[ArchiveRawEntry],
) -> Vec<crate::state::FileRow> {
    let prefix = crate::state::normalize_archive_inner_path(inner_dir);
    let mut seen_dirs = std::collections::HashSet::<String>::new();
    let mut rows = Vec::new();
    let mut file_rows = Vec::new();

    for entry in raw_entries {
        let p = crate::state::normalize_archive_inner_path(&entry.path);
        if p.is_empty() {
            continue;
        }
        let rel = if prefix.is_empty() {
            p.as_str()
        } else if let Some(rest) = p.strip_prefix(&prefix).and_then(|r| r.strip_prefix('/')) {
            rest
        } else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        if let Some(slash) = rel.find('/') {
            let folder_name = &rel[..slash];
            if seen_dirs.insert(folder_name.to_ascii_lowercase()) {
                let child_inner = if prefix.is_empty() {
                    folder_name.to_string()
                } else {
                    format!("{prefix}/{folder_name}")
                };
                let virt = crate::state::format_archive_virtual_path(archive_path, &child_inner);
                rows.push(crate::state::FileRow {
                    id: virt.clone(),
                    name: folder_name.to_string(),
                    full_path: std::path::PathBuf::from(virt),
                    is_dir: true,
                    file_type: "压缩包文件夹".to_string(),
                    size_bytes: None,
                    size_display: String::new(),
                    modified_epoch: entry.modified_secs.unwrap_or(0),
                    modified_display: String::new(),
                    created_display: String::new(),
                    cloud: None,
                    cloud_placeholder: false,
                    tag: None,
                    drive_used_ratio: None,
                });
            }
        } else if entry.is_dir {
            if seen_dirs.insert(rel.to_ascii_lowercase()) {
                let child_inner = if prefix.is_empty() {
                    rel.to_string()
                } else {
                    format!("{prefix}/{rel}")
                };
                let virt = crate::state::format_archive_virtual_path(archive_path, &child_inner);
                rows.push(crate::state::FileRow {
                    id: virt.clone(),
                    name: rel.to_string(),
                    full_path: std::path::PathBuf::from(virt),
                    is_dir: true,
                    file_type: "压缩包文件夹".to_string(),
                    size_bytes: None,
                    size_display: String::new(),
                    modified_epoch: entry.modified_secs.unwrap_or(0),
                    modified_display: String::new(),
                    created_display: String::new(),
                    cloud: None,
                    cloud_placeholder: false,
                    tag: None,
                    drive_used_ratio: None,
                });
            }
        } else {
            let child_inner = if prefix.is_empty() {
                rel.to_string()
            } else {
                format!("{prefix}/{rel}")
            };
            let virt = crate::state::format_archive_virtual_path(archive_path, &child_inner);
            let ext = std::path::Path::new(rel)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_uppercase();
            let ftype = if ext.is_empty() {
                "文件".to_string()
            } else {
                format!("{ext} 文件")
            };
            file_rows.push(crate::state::FileRow {
                id: virt.clone(),
                name: rel.to_string(),
                full_path: std::path::PathBuf::from(virt),
                is_dir: false,
                file_type: ftype,
                size_bytes: Some(entry.size_bytes),
                size_display: format_archive_size(entry.size_bytes),
                modified_epoch: entry.modified_secs.unwrap_or(0),
                modified_display: String::new(),
                created_display: String::new(),
                cloud: None,
                cloud_placeholder: false,
                tag: None,
                drive_used_ratio: None,
            });
        }
    }

    rows.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    file_rows.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    rows.extend(file_rows);
    rows
}

#[cfg(windows)]
fn run_hidden_cli(program: &str, args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(not(windows))]
fn run_hidden_cli(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn find_7z_executable() -> Option<String> {
    for cand in [
        r"C:\Program Files\7-Zip\7z.exe",
        r"C:\Program Files (x86)\7-Zip\7z.exe",
    ] {
        if std::path::Path::new(cand).exists() {
            return Some(cand.to_string());
        }
    }
    if run_hidden_cli("7z", &["i"]).is_some() {
        return Some("7z".to_string());
    }
    None
}

fn find_unrar_executable() -> Option<String> {
    for cand in [
        r"C:\Program Files\WinRAR\UnRAR.exe",
        r"C:\Program Files (x86)\WinRAR\UnRAR.exe",
        r"C:\Program Files\WinRAR\Rar.exe",
    ] {
        if std::path::Path::new(cand).exists() {
            return Some(cand.to_string());
        }
    }
    None
}

fn find_tar_executable() -> String {
    let sys_tar = r"C:\Windows\System32\tar.exe";
    if std::path::Path::new(sys_tar).exists() {
        sys_tar.to_string()
    } else {
        "tar".to_string()
    }
}

pub(crate) fn list_archive_virtual_dir(archive_path: &str, inner_dir: &str) -> Result<Vec<crate::state::FileRow>, String> {
    let p = std::path::Path::new(archive_path);
    if !p.is_file() {
        return Err(format!("压缩包不存在：{archive_path}"));
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    // 1. Instant pure-Rust path for standard .zip
    if ext == "zip"
        && let Ok(bytes) = std::fs::read(p)
        && let Ok(entries) = parse_zip_central_directory(&bytes)
    {
        return Ok(build_archive_dir_rows(archive_path, inner_dir, &entries));
    }

    // 2. 7-Zip CLI (handles .7z, .rar, .rar5, .zip, ZIP64)
    if let Some(z7) = find_7z_executable()
        && let Some(stdout) = run_hidden_cli(&z7, &["l", "-slt", "-ba", archive_path])
    {
        let entries = parse_7z_slt_output(&stdout);
        return Ok(build_archive_dir_rows(archive_path, inner_dir, &entries));
    }

    // 3. WinRAR / UnRAR for .rar
    if ext == "rar"
        && let Some(unrar) = find_unrar_executable()
        && let Some(stdout) = run_hidden_cli(&unrar, &["lb", archive_path])
    {
        let entries: Vec<ArchiveRawEntry> = stdout
            .lines()
            .filter_map(|l| {
                let norm = crate::state::normalize_archive_inner_path(l);
                if norm.is_empty() {
                    None
                } else {
                    Some(ArchiveRawEntry {
                        path: norm,
                        is_dir: l.ends_with('/') || l.ends_with('\\'),
                        size_bytes: 0,
                        modified_secs: None,
                    })
                }
            })
            .collect();
        return Ok(build_archive_dir_rows(archive_path, inner_dir, &entries));
    }

    // 4. Windows 11 built-in bsdtar (tar.exe supports .zip, .7z, .rar via libarchive)
    let tar_exe = find_tar_executable();
    if let Some(stdout) = run_hidden_cli(&tar_exe, &["-tvf", archive_path]) {
        let entries = parse_tar_tvf_output(&stdout);
        return Ok(build_archive_dir_rows(archive_path, inner_dir, &entries));
    }

    Err(format!(
        "无法浏览 {ext} 压缩包（系统未安装 7-Zip / WinRAR 且内置 tar 不支持该格式）"
    ))
}

static ARCHIVE_CACHE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static ARCHIVE_CACHE_OWNED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
static ARCHIVE_CACHE_TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static ARCHIVE_CACHE_OWNER_READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();
static ARCHIVE_CACHE_OWNER_LOCK: std::sync::Mutex<Option<std::fs::File>> =
    std::sync::Mutex::new(None);
static ARCHIVE_CACHE_EXIT_WAIT: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>> =
    std::sync::Mutex::new(None);
const ARCHIVE_CACHE_EXIT_WAIT_MS: u64 = 3000;
const ARCHIVE_CACHE_REPARSE_POINT: u32 = 0x400;
const ARCHIVE_CACHE_WALK_MAX_DEPTH: usize = 64;
const ARCHIVE_CACHE_WALK_MAX_ENTRIES: usize = 100_000;

fn archive_cache_hash(archive_path: &str, inner_member: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in archive_path
        .as_bytes()
        .iter()
        .chain(b"\0")
        .chain(inner_member.as_bytes())
    {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn archive_cache_root() -> std::path::PathBuf {
    std::env::temp_dir().join("LumaFilesArchiveCache")
}

fn archive_cache_token() -> &'static str {
    ARCHIVE_CACHE_TOKEN.get_or_init(|| {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("{:x}{:x}", std::process::id(), stamp)
    })
}

pub(crate) fn archive_cache_label(dir: &std::path::Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".to_string())
}

fn archive_cache_dir_token(name: &str) -> Option<&str> {
    let mut parts = name.split('-');
    let purpose = parts.next()?;
    if !matches!(purpose, "open" | "drag" | "preview") {
        return None;
    }
    let owner = parts.next()?.strip_prefix('o')?;
    if owner.is_empty() || !owner.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for _ in 0..3 {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some(owner)
}

fn archive_cache_owner_lock_path(root: &std::path::Path, token: &str) -> std::path::PathBuf {
    root.join(format!("owner-{token}.lock"))
}

fn open_archive_cache_lock(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0);
    }
    opts.open(path)
}

fn create_archive_cache_lock(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0);
    }
    opts.open(path)
}

fn ensure_archive_cache_owner() {
    ARCHIVE_CACHE_OWNER_READY.get_or_init(|| {
        let root = archive_cache_root();
        if let Err(e) = std::fs::create_dir_all(&root) {
            tracing::warn!("archive_cache_owner_root_fail err={e}");
            return;
        }
        let path = archive_cache_owner_lock_path(&root, archive_cache_token());
        match create_archive_cache_lock(&path) {
            Ok(f) => {
                if let Ok(mut slot) = ARCHIVE_CACHE_OWNER_LOCK.lock() {
                    *slot = Some(f);
                }
            }
            Err(e) => tracing::warn!("archive_cache_owner_lock_fail err={e}"),
        }
    });
}

fn archive_cache_meta_is_link(md: &std::fs::Metadata) -> bool {
    if md.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if md.file_attributes() & ARCHIVE_CACHE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn archive_cache_file_in_use(path: &std::path::Path) -> bool {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0);
    }
    match opts.open(path) {
        Ok(_) => false,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

fn archive_cache_dir_in_use(dir: &std::path::Path) -> bool {
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((d, depth)) = stack.pop() {
        if depth > ARCHIVE_CACHE_WALK_MAX_DEPTH {
            return true;
        }
        let rd = match std::fs::read_dir(&d) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return true,
        };
        for entry in rd {
            seen += 1;
            if seen > ARCHIVE_CACHE_WALK_MAX_ENTRIES {
                return true;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(_) => return true,
            };
            let p = entry.path();
            let md = match std::fs::symlink_metadata(&p) {
                Ok(md) => md,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return true,
            };
            if archive_cache_meta_is_link(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push((p, depth + 1));
            } else if archive_cache_file_in_use(&p) {
                return true;
            }
        }
    }
    false
}

fn safe_archive_cache_member(norm_member: &str) -> Result<std::path::PathBuf, String> {
    if norm_member.is_empty() {
        return Err("无效的压缩包内部路径".to_string());
    }
    let mut rel = std::path::PathBuf::new();
    for seg in norm_member.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.contains(':')
            || seg.contains('\\')
            || seg.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}')
        {
            return Err("无效的压缩包内部路径".to_string());
        }
        rel.push(seg);
    }
    Ok(rel)
}

fn new_archive_cache_dir(
    purpose: &str,
    archive_path: &str,
    inner_member: &str,
) -> Result<std::path::PathBuf, String> {
    ensure_archive_cache_owner();
    let seq = ARCHIVE_CACHE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let hash = archive_cache_hash(archive_path, inner_member);
    let dir = archive_cache_root().join(format!(
        "{purpose}-o{}-{seq}-{stamp:x}-{hash:016x}",
        archive_cache_token()
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建归档缓存目录失败：{e}"))?;
    Ok(dir)
}

pub(crate) fn register_archive_cache_dir(dir: &std::path::Path) {
    if let Ok(mut owned) = ARCHIVE_CACHE_OWNED.lock()
        && !owned.iter().any(|p| p == dir)
    {
        owned.push(dir.to_path_buf());
    }
}

fn archive_cache_file_count(dir: &std::path::Path) -> usize {
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    let mut n = 0usize;
    while let Some((d, depth)) = stack.pop() {
        if depth > ARCHIVE_CACHE_WALK_MAX_DEPTH {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in rd.flatten() {
            seen += 1;
            if seen > ARCHIVE_CACHE_WALK_MAX_ENTRIES {
                return n;
            }
            let p = entry.path();
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if archive_cache_meta_is_link(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push((p, depth + 1));
            } else {
                n += 1;
            }
        }
    }
    n
}

pub(crate) fn release_archive_cache_dir(dir: &std::path::Path, reason: &str) -> (usize, bool) {
    let files = archive_cache_file_count(dir);
    let active = dir.exists() && archive_cache_dir_in_use(dir);
    if !active && dir.exists() {
        let _ = std::fs::remove_dir_all(dir);
    }
    let gone = !dir.exists();
    if gone && let Ok(mut owned) = ARCHIVE_CACHE_OWNED.lock() {
        owned.retain(|p| p != dir);
    }
    let retained = if let Ok(owned) = ARCHIVE_CACHE_OWNED.lock() {
        owned.iter().any(|p| p == dir)
    } else {
        !gone
    };
    tracing::info!(
        "archive_cache_release reason={reason} cache={} files={files} active={} removed={} retained={retained}",
        archive_cache_label(dir),
        usize::from(active),
        usize::from(gone)
    );
    (files, gone)
}

fn archive_cache_drop_registration(dir: &std::path::Path) {
    if let Ok(mut owned) = ARCHIVE_CACHE_OWNED.lock() {
        owned.retain(|p| p != dir);
    }
}

pub(crate) fn cleanup_owned_archive_caches(reason: &str) -> (usize, usize, usize) {
    let dirs: Vec<std::path::PathBuf> = match ARCHIVE_CACHE_OWNED.lock() {
        Ok(owned) => owned.clone(),
        Err(_) => Vec::new(),
    };
    let mut cleaned = 0usize;
    let mut remaining = 0usize;
    let mut active = 0usize;
    let mut deferred = 0usize;
    let mut files = 0usize;
    for dir in &dirs {
        files += archive_cache_file_count(dir);
        if !dir.exists() {
            archive_cache_drop_registration(dir);
            cleaned += 1;
            continue;
        }
        if archive_cache_dir_in_use(dir) {
            active += 1;
            remaining += 1;
            continue;
        }
        let drag_handoff = reason == "exit"
            && dir
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("drag-o"));
        if drag_handoff {
            deferred += 1;
            remaining += 1;
            continue;
        }
        let _ = std::fs::remove_dir_all(dir);
        if dir.exists() {
            remaining += 1;
        } else {
            archive_cache_drop_registration(dir);
            cleaned += 1;
        }
    }
    tracing::info!(
        "archive_cache_cleanup_all reason={reason} dirs={} files={files} cleaned={cleaned} remaining={remaining} active={active} deferred={deferred}",
        dirs.len()
    );
    (dirs.len(), cleaned, remaining)
}

fn release_archive_cache_owner_if_clean() {
    let clean = match ARCHIVE_CACHE_OWNED.lock() {
        Ok(owned) => owned.is_empty(),
        Err(_) => false,
    };
    if !clean {
        return;
    }
    let path = archive_cache_owner_lock_path(&archive_cache_root(), archive_cache_token());
    if let Ok(mut slot) = ARCHIVE_CACHE_OWNER_LOCK.lock() {
        slot.take();
    }
    let _ = std::fs::remove_file(&path);
}

pub(crate) fn begin_exit_archive_cache_cleanup(reason: &'static str) {
    let (tx, rx) = std::sync::mpsc::channel();
    if let Ok(mut slot) = ARCHIVE_CACHE_EXIT_WAIT.lock() {
        if slot.is_some() {
            return;
        }
        *slot = Some(rx);
    } else {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("luma-archive-cache-exit".to_string())
        .spawn(move || {
            let _ = cleanup_owned_archive_caches(reason);
            release_archive_cache_owner_if_clean();
            let _ = tx.send(());
        });
    if spawned.is_err() {
        if let Ok(mut slot) = ARCHIVE_CACHE_EXIT_WAIT.lock() {
            *slot = None;
        }
        tracing::warn!("archive_cache_exit_spawn_fail");
    }
}

pub(crate) fn wait_exit_archive_cache_cleanup() {
    let rx = match ARCHIVE_CACHE_EXIT_WAIT.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    let Some(rx) = rx else {
        return;
    };
    let started = std::time::Instant::now();
    let done = rx
        .recv_timeout(std::time::Duration::from_millis(ARCHIVE_CACHE_EXIT_WAIT_MS))
        .is_ok();
    tracing::info!(
        "archive_cache_exit_wait done={done} waited_ms={}",
        started.elapsed().as_millis() as u64
    );
}

fn sweep_stale_archive_caches(root: &std::path::Path) {
    let mut lock_paths: Vec<(String, std::path::PathBuf)> = Vec::new();
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(token) = name
            .strip_prefix("owner-")
            .and_then(|s| s.strip_suffix(".lock"))
        {
            if token != archive_cache_token() {
                lock_paths.push((token.to_string(), p));
            }
            continue;
        }
        if archive_cache_dir_token(name).is_some() {
            dirs.push(p);
        }
    }
    let mut dead_locks = 0usize;
    let mut dir_count = 0usize;
    let mut files = 0usize;
    let mut cleaned = 0usize;
    let mut retained = 0usize;
    let mut active = 0usize;
    for (token, lock_path) in lock_paths {
        let Ok(lock) = open_archive_cache_lock(&lock_path) else {
            continue;
        };
        dead_locks += 1;
        let mut token_retained = false;
        for dir in &dirs {
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if archive_cache_dir_token(name) != Some(token.as_str()) {
                continue;
            }
            dir_count += 1;
            files += archive_cache_file_count(dir);
            if dir.exists() && archive_cache_dir_in_use(dir) {
                active += 1;
                retained += 1;
                token_retained = true;
                continue;
            }
            let _ = std::fs::remove_dir_all(dir);
            if dir.exists() {
                retained += 1;
                token_retained = true;
            } else {
                cleaned += 1;
            }
        }
        if !token_retained {
            drop(lock);
            let _ = std::fs::remove_file(&lock_path);
        }
    }
    tracing::info!(
        "archive_cache_stale_cleanup dead_locks={dead_locks} dirs={dir_count} files={files} cleaned={cleaned} retained={retained} active={active}"
    );
}

pub(crate) fn init_archive_cache_lifecycle() {
    ensure_archive_cache_owner();
    let root = archive_cache_root();
    let _ = std::thread::Builder::new()
        .name("luma-archive-cache-sweep".to_string())
        .spawn(move || sweep_stale_archive_caches(&root));
}

struct PreviewCache(std::path::PathBuf);
impl Drop for PreviewCache {
    fn drop(&mut self) {
        release_archive_cache_dir(&self.0, "preview");
    }
}

fn openable_path(path: std::path::PathBuf) -> Result<std::path::PathBuf, String> {
    let Some((archive, member)) = crate::state::parse_archive_virtual_path(&path.to_string_lossy()) else {
        return Ok(path);
    };
    if member.is_empty() {return Ok(archive.into());}
    #[cfg(windows)]
    if archive.to_ascii_lowercase().ends_with(".zip"){
        return win::zip_external::prepare(std::path::Path::new(&archive), &member);
    }
    let (real, dir) = extract_archive_member_to_new_cache(&archive, &member, "open")?;
    tracing::info!("archive_open_cache cache={} archive_len={} member_len={}",
        archive_cache_label(&dir), archive.len(), member.len());
    Ok(real)
}

pub(crate) fn extract_archive_member_to_new_cache(
    archive_path: &str,
    inner_member: &str,
    purpose: &str,
) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let norm_member = crate::state::normalize_archive_inner_path(inner_member);
    let rel = safe_archive_cache_member(&norm_member)?;
    if !file_engine::archive::valid_member_path(&rel) {return Err("无效的压缩包内部路径".into());}
    let cache_dir = new_archive_cache_dir(purpose, archive_path, &norm_member)?;
    let out_str = cache_dir.to_string_lossy().into_owned();
    let expected = cache_dir.join(&rel);
    tracing::info!(
        "archive_cache_alloc purpose={purpose} cache={} member_len={}",
        archive_cache_label(&cache_dir),
        norm_member.len()
    );
    if archive_path.to_ascii_lowercase().ends_with(".zip") {
        let result = std::fs::create_dir_all(expected.parent().unwrap())
            .map_err(file_engine::Error::from)
            .and_then(|_| file_engine::archive::extract_zip_member(
                std::path::Path::new(archive_path), &rel, &expected, 512 * 1024 * 1024));
        match result {
            Ok(()) => {
                register_archive_cache_dir(&cache_dir);
                return Ok((expected, cache_dir));
            }
            Err(file_engine::Error::Unsupported) if purpose != "preview" => {}
            Err(_) => {
                let _ = std::fs::remove_dir_all(&cache_dir);
                return Err("无法读取 ZIP 条目，请检查文件名、加密状态及大小".into());
            }
        }
    }
    let mut extracted = false;
    if let Some(z7) = find_7z_executable() {
        let o_arg = format!("-o{out_str}");
        if run_hidden_cli(&z7, &["x", "-y", &o_arg, archive_path, &norm_member]).is_some()
            && expected.is_file()
        {
            extracted = true;
        }
    }
    if !extracted
        && archive_path.to_ascii_lowercase().ends_with(".rar")
        && let Some(unrar) = find_unrar_executable()
    {
        let dest_slash = format!("{out_str}\\");
        if run_hidden_cli(&unrar, &["x", "-y", archive_path, &norm_member, &dest_slash])
            .is_some()
            && expected.is_file()
        {
            extracted = true;
        }
    }
    if !extracted {
        let tar_exe = find_tar_executable();
        if run_hidden_cli(&tar_exe, &["-xf", archive_path, "-C", &out_str, &norm_member])
            .is_some()
            && expected.is_file()
        {
            extracted = true;
        }
    }
    if !extracted {
        let _ = std::fs::remove_dir_all(&cache_dir);
        tracing::info!(
            "archive_cache_alloc_fail purpose={purpose} cache={} member_len={}",
            archive_cache_label(&cache_dir),
            norm_member.len()
        );
        return Err("无法解压预览压缩包内文件".to_string());
    }
    register_archive_cache_dir(&cache_dir);
    Ok((expected, cache_dir))
}

/// Parses Windows Vista/7/10/11 Recycle Bin `$I*` binary metadata file.
/// Returns `(original_full_path, original_size_bytes, deleted_windows_filetime)`.
pub fn parse_recycle_bin_i_file(bytes: &[u8]) -> Option<(String, u64, u64)> {
    if bytes.len() < 28 {
        return None;
    }
    let version = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let orig_size = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let del_ft = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let utf16_slice = if version == 2 {
        let char_len = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;
        let max_chars = (bytes.len().saturating_sub(28)) / 2;
        let n = char_len.min(max_chars);
        &bytes[28..28 + n * 2]
    } else if version == 1 {
        &bytes[24..bytes.len().min(544)]
    } else {
        return None;
    };
    let mut u16s = Vec::with_capacity(utf16_slice.len() / 2);
    for chunk in utf16_slice.chunks_exact(2) {
        let ch = u16::from_le_bytes([chunk[0], chunk[1]]);
        if ch == 0 {
            break;
        }
        u16s.push(ch);
    }
    let path = String::from_utf16_lossy(&u16s).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some((path, orig_size, del_ft))
    }
}

/// Splits a Recycle Bin original path (e.g. `C:\Users\Alice\Desktop\report.pdf`)
/// into `(clean_filename, parent_directory)`.
pub fn split_recycle_display_name(raw_orig_path: &str, fallback: &str) -> (String, String) {
    let trimmed = raw_orig_path.trim().trim_end_matches(['\\', '/']);
    if let Some(pos) = trimmed.rfind(['\\', '/']) {
        let name = trimmed[pos + 1..].trim();
        let dir = trimmed[..pos].trim();
        if !name.is_empty() {
            return (name.to_string(), dir.to_string());
        }
    }
    let name = if !trimmed.is_empty() { trimmed } else { fallback };
    (name.to_string(), String::new())
}

#[cfg(test)]
mod tests {
    #[test]
    fn parse_recycle_bin_i_file_v2_and_v1_extract_clean_filename_and_dir() {
        // Win10/11 v2 format
        let orig = "C:\\Users\\Alice\\Desktop\\测试文档.pdf";
        let utf16: Vec<u16> = orig.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u64.to_le_bytes());
        buf.extend_from_slice(&4096u64.to_le_bytes());
        buf.extend_from_slice(&133_500_000_000_000_000u64.to_le_bytes());
        buf.extend_from_slice(&(utf16.len() as u32).to_le_bytes());
        for w in &utf16 {
            buf.extend_from_slice(&w.to_le_bytes());
        }
        let (path, sz, ft) = super::parse_recycle_bin_i_file(&buf).expect("v2 parse");
        assert_eq!(path, orig);
        assert_eq!(sz, 4096);
        assert_eq!(ft, 133_500_000_000_000_000);
        let (fname, pdir) = super::split_recycle_display_name(&path, "$R1234.pdf");
        assert_eq!(fname, "测试文档.pdf");
        assert_eq!(pdir, "C:\\Users\\Alice\\Desktop");

        // Vista/7 v1 format
        let mut v1 = Vec::new();
        v1.extend_from_slice(&1u64.to_le_bytes());
        v1.extend_from_slice(&512u64.to_le_bytes());
        v1.extend_from_slice(&133_000_000_000_000_000u64.to_le_bytes());
        for w in &utf16 {
            v1.extend_from_slice(&w.to_le_bytes());
        }
        let (p1, sz1, _) = super::parse_recycle_bin_i_file(&v1).expect("v1 parse");
        assert_eq!(p1, orig);
        assert_eq!(sz1, 512);
    }

    use super::*;

    #[test]
    fn smooth_eta_step_enforces_4s_cooldown_and_15pct_upward_cap() {
        // Initial seed
        let (v0, _, _) = super::smooth_eta_step(None, 53, 0.0, 0.0);
        assert_eq!(v0, 53);
        // 1.54s later, raw ETA spikes to 90s (+70%): MUST hold 53s because dt_up < 4.0s
        let (v1, _, up1) = super::smooth_eta_step(Some(53), 90, 1.54, 1.54);
        assert_eq!(v1, 53);
        assert!(!up1);
        // 4.1s later, raw ETA is still 90s (> 53 * 1.20 = 63): MUST cap strictly <= floor(53 * 1.15) = 60 (+13.2%)
        let (v2, _, up2) = super::smooth_eta_step(Some(53), 90, 4.1, 4.1);
        assert_eq!(v2, 60);
        assert!(up2);
        assert!(v2 * 100 <= 53 * 115);
        // Within +20% deadband (e.g. 60 -> 70 after 5s): holds 60
        let (v3, _, up3) = super::smooth_eta_step(Some(60), 70, 5.0, 5.0);
        assert_eq!(v3, 60);
        assert!(!up3);
    }

    #[test]
    fn extract_drive_letter_ignores_shell_virtual_paths() {
        assert_eq!(extract_drive_letter(std::path::Path::new("F:\\PC\\key-shell")), Some('F'));
        assert_eq!(extract_drive_letter(std::path::Path::new("c:\\Windows")), Some('C'));
        assert_eq!(extract_drive_letter(std::path::Path::new("shell:MyComputerFolder")), None);
        assert_eq!(extract_drive_letter(std::path::Path::new("shell:RecycleBinFolder")), None);
        assert_eq!(extract_drive_letter(std::path::Path::new("\\server\\share")), None);
    }

    #[test]
    fn undo_selection_skips_completed_and_needs_inspection_shows_both_volumes() {
        assert_eq!(
            select_latest_available_undo_id(&[(9, false), (8, false), (7, true), (6, true)]),
            Some(7)
        );
        assert_eq!(select_latest_available_undo_id(&[(9, false), (8, false)]), None);

        let src = std::path::Path::new("C:\\src_bak");
        let dst = std::path::Path::new("F:\\dst_bak");
        assert_eq!(
            format_cross_volume_backup_path(false, false, src, dst),
            "C:\\src_bak"
        );
        assert_eq!(
            format_cross_volume_backup_path(true, false, src, dst),
            "F:\\dst_bak"
        );
        let inspect = format_cross_volume_backup_path(false, true, src, dst);
        assert!(inspect.contains("C:\\src_bak") && inspect.contains("F:\\dst_bak"));
    }

    #[test]
    fn sanitize_mtp_filename_strips_illegal_chars_and_clamps_length() {
        assert_eq!(sanitize_mtp_filename("photo:2026*?.jpg "), "photo_2026__.jpg");
        assert_eq!(sanitize_mtp_filename("..."), "file");
        let long_name = "a".repeat(300);
        assert_eq!(sanitize_mtp_filename(&long_name).chars().count(), 220);
    }

    #[test]
    fn archive_parsers_and_virtual_dir_rows() {
        let slt = "Path = docs\\guide.md\nSize = 512\nFolder = -\n\nPath = src\\main.rs\nSize = 1024\nFolder = -\n\nPath = README.txt\nSize = 128\nFolder = -\n";
        let entries = parse_7z_slt_output(slt);
        assert_eq!(entries.len(), 3);
        let root_rows = build_archive_dir_rows(r"C:\a.7z", "", &entries);
        assert_eq!(root_rows.len(), 3);
        assert!(root_rows[0].is_dir && root_rows[0].name == "docs");
        assert!(root_rows[1].is_dir && root_rows[1].name == "src");
        assert!(!root_rows[2].is_dir && root_rows[2].name == "README.txt" && root_rows[2].size_bytes == Some(128));

        let src_rows = build_archive_dir_rows(r"C:\a.7z", "src", &entries);
        assert_eq!(src_rows.len(), 1);
        assert_eq!(src_rows[0].name, "main.rs");
        assert_eq!(src_rows[0].full_path.to_string_lossy(), r"archive://C:\a.7z!/src/main.rs");

        let tvf = "drwxr-xr-x  0 root   root        0 Dec 10 01:00 assets/\n-rw-r--r--  0 root   root     2048 Dec 10 01:00 assets/logo.png\n";
        let t_entries = parse_tar_tvf_output(tvf);
        assert_eq!(t_entries.len(), 2);
        assert!(t_entries[0].is_dir && t_entries[0].path == "assets");
        assert!(!t_entries[1].is_dir && t_entries[1].size_bytes == 2048);

        let mut zip = Vec::new();
        let name = b"hello/world.txt";
        let cd_offset = zip.len() as u32;
        zip.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        zip.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0]);
        zip.extend_from_slice(&[0, 0, 0x21, 0x58]);
        zip.extend_from_slice(&[0, 0, 0, 0]);
        zip.extend_from_slice(&42u32.to_le_bytes());
        zip.extend_from_slice(&42u32.to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&[0, 0, 0, 0]);
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(name);
        let cd_size = (zip.len() as u32) - cd_offset;
        zip.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        zip.extend_from_slice(&[0, 0, 0, 0]);
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());

        let z_entries = parse_zip_central_directory(&zip).unwrap();
        assert_eq!(z_entries.len(), 1);
        assert_eq!(z_entries[0].path, "hello/world.txt");
        assert_eq!(z_entries[0].size_bytes, 42);
    }

    #[test]
    fn shortcut_link_name_avoids_overwrite_and_maps_failure_codes() {
        let src = std::path::Path::new(r"C:\work\报告.txt");
        let suffix = "快捷方式";
        assert_eq!(
            super::win::shortcut_link_name(src, 1).as_deref(),
            Some(format!("报告.txt - {suffix}.lnk").as_str())
        );
        assert_eq!(
            super::win::shortcut_link_name(src, 2).as_deref(),
            Some(format!("报告.txt - {suffix} (2).lnk").as_str())
        );
        assert_eq!(
            super::win::shortcut_link_name(src, 3).as_deref(),
            Some(format!("报告.txt - {suffix} (3).lnk").as_str())
        );
        use file_engine::Error;
        assert_eq!(super::win::shortcut_error_code(&Error::AccessDenied), 5);
        assert_eq!(super::win::shortcut_error_code(&Error::Conflict), 80);
        assert_eq!(
            super::win::shortcut_error_code(&Error::Io(std::io::Error::from_raw_os_error(32))),
            32
        );
        assert_eq!(super::win::shortcut_error_code(&Error::InvalidInput), -1);
    }

    fn archive_cache_test_dir(tag: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "luma-ac-unit-{}-{tag}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("test dir");
        dir
    }

    #[test]
    fn archive_cache_release_retains_when_file_in_use_then_retries() {
        let dir = archive_cache_test_dir("release");
        let sub = dir.join("nested");
        std::fs::create_dir_all(&sub).expect("sub dir");
        let member = sub.join("m.txt");
        std::fs::write(&member, b"payload").expect("member");
        super::register_archive_cache_dir(&dir);
        let held = std::fs::File::open(&member).expect("hold open");
        let (files, removed) = super::release_archive_cache_dir(&dir, "unit_busy");
        assert_eq!(files, 1);
        assert!(!removed, "busy cache must not be removed");
        assert!(dir.exists());
        let registered = super::ARCHIVE_CACHE_OWNED
            .lock()
            .map(|o| o.iter().any(|p| p == &dir))
            .unwrap_or(false);
        assert!(registered, "failed release must keep registration");
        drop(held);
        let (_, removed2) = super::release_archive_cache_dir(&dir, "unit_retry");
        assert!(removed2, "retry after close must remove");
        assert!(!dir.exists());
        let registered2 = super::ARCHIVE_CACHE_OWNED
            .lock()
            .map(|o| o.iter().any(|p| p == &dir))
            .unwrap_or(true);
        assert!(!registered2, "successful release must drop registration");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn archive_cache_walk_skips_junction_and_keeps_target() {
        let base = archive_cache_test_dir("junction");
        let cache = base.join("cache");
        let target = base.join("target");
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::create_dir_all(&target).expect("target");
        std::fs::write(cache.join("real.txt"), b"real").expect("real");
        std::fs::write(target.join("keep.txt"), b"keep").expect("keep");
        #[cfg(windows)]
        {
            let link = cache.join("link");
            let out = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(&link)
                .arg(&target)
                .output();
            let made = out.map(|o| o.status.success()).unwrap_or(false);
            if made {
                assert_eq!(super::archive_cache_file_count(&cache), 1);
                assert!(!super::archive_cache_dir_in_use(&cache));
                let (_, removed) = super::release_archive_cache_dir(&cache, "unit_junction");
                assert!(removed);
                assert!(target.join("keep.txt").is_file(), "target must survive");
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn archive_cache_stale_sweep_only_dead_tokens_and_inactive_dirs() {
        let root = archive_cache_test_dir("sweep");
        let dead = "1a2b3c";
        let live = "4d5e6f";
        let self_token = super::archive_cache_token();
        let dead_dir = root.join(format!("open-o{dead}-0-1-abc"));
        let busy_dir = root.join(format!("drag-o{dead}-1-2-def"));
        let live_dir = root.join(format!("open-o{live}-0-1-abc"));
        let self_dir = root.join(format!("open-o{self_token}-0-1-abc"));
        let unknown_dir = root.join("open-123-0-1-abc");
        for d in [&dead_dir, &busy_dir, &live_dir, &self_dir, &unknown_dir] {
            std::fs::create_dir_all(d).expect("dir");
            std::fs::write(d.join("f.txt"), b"x").expect("file");
        }
        let dead_lock = root.join(format!("owner-{dead}.lock"));
        let live_lock = root.join(format!("owner-{live}.lock"));
        let self_lock = root.join(format!("owner-{self_token}.lock"));
        std::fs::write(&dead_lock, b"").expect("dead lock");
        std::fs::write(&live_lock, b"").expect("live lock");
        std::fs::write(&self_lock, b"").expect("self lock");
        let live_held = super::open_archive_cache_lock(&live_lock).expect("live owner lock");
        let busy_held = std::fs::File::open(busy_dir.join("f.txt")).expect("busy file");
        super::sweep_stale_archive_caches(&root);
        assert!(!dead_dir.exists(), "dead inactive dir removed");
        assert!(busy_dir.exists(), "busy dir retained");
        assert!(dead_lock.exists(), "lock kept while busy dir remains");
        assert!(live_dir.exists(), "live owner dir untouched");
        assert!(live_lock.exists());
        assert!(self_dir.exists(), "self token untouched");
        assert!(self_lock.exists());
        assert!(unknown_dir.exists(), "unknown legacy dir untouched");
        drop(busy_held);
        super::sweep_stale_archive_caches(&root);
        assert!(!busy_dir.exists(), "busy dir cleaned after close");
        assert!(!dead_lock.exists());
        drop(live_held);
        super::sweep_stale_archive_caches(&root);
        assert!(!live_dir.exists(), "dead owner cleaned after release");
        assert!(!live_lock.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_cache_exit_defers_drag_handoff_but_cleans_open_and_busy_open() {
        let base = archive_cache_test_dir("exit");
        let drag = base.join(format!("drag-o{}-0-1-abc", super::archive_cache_token()));
        let open = base.join(format!("open-o{}-1-2-def", super::archive_cache_token()));
        let busy = base.join(format!("open-o{}-2-3-456", super::archive_cache_token()));
        for d in [&drag, &open, &busy] {
            std::fs::create_dir_all(d).expect("dir");
            std::fs::write(d.join("f.txt"), b"x").expect("file");
            super::register_archive_cache_dir(d);
        }
        let held = std::fs::File::open(busy.join("f.txt")).expect("busy");
        let (dirs, cleaned, remaining) = super::cleanup_owned_archive_caches("exit");
        assert_eq!(dirs, 3);
        assert_eq!(cleaned, 1);
        assert_eq!(remaining, 2);
        assert!(drag.exists(), "drag handoff deferred for slow target");
        assert!(!open.exists(), "open cache cleaned");
        assert!(busy.exists(), "busy cache retained");
        drop(held);
        for d in [&drag, &open, &busy] {
            super::archive_cache_drop_registration(d);
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn archive_cache_logs_do_not_leak_archive_or_member_paths() {
        use std::sync::{Arc, Mutex as StdMutex};
        #[derive(Clone)]
        struct Buf(Arc<StdMutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buf {
            type Writer = Buf;
            fn make_writer(&'a self) -> Buf {
                self.clone()
            }
        }
        let buf = Buf(Arc::new(StdMutex::new(Vec::new())));
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buf.clone())
            .without_time()
            .with_ansi(false)
            .finish();
        let dir = archive_cache_test_dir("logs");
        let member = dir.join("secret_member_name.txt");
        std::fs::write(&member, b"x").expect("member");
        tracing::subscriber::with_default(subscriber, || {
            let _ = super::release_archive_cache_dir(&dir, "unit_logs");
        });
        let text = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap_or_default();
        assert!(text.contains("archive_cache_release"));
        assert!(!text.contains("secret_member_name.txt"));
        assert!(!text.contains(&dir.to_string_lossy().into_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
