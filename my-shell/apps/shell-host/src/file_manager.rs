//! Stage K r38: Async File Manager Worker connected directly to `key-shell-file-engine v0.2.0`.
//!
//! Strictly follows the v0.2.0 integration sequence on a dedicated background thread (ZERO UI-thread blocking):
//! 1. `Browser::start()` + `get_places()` for sidebar Known Folders & Drives
//! 2. `resolve_location(locator)` -> `watch_location(loc, None)` -> wait for `DirectoryChange::Ready`
//! 3. `list_entries(req_id, loc, options, None, 200)` for initial page + `next_cursor` pagination
//! 4. Live `WatchSubscription::try_next()`: on `Upserted / Removed / Renamed / ResetRequired`, re-list with `cursor = None`
//! 5. Per-volume NTFS MFT + USN name search via `Engine::start(drive, db_path)` + `Query::by_name` (ZERO Windows Search!)

#[cfg(windows)]
pub mod win_fm {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use file_engine::{
        Browser, DirectoryChange, DirectoryCursor, DirectoryEntry, DirectorySort, Engine,
        IndexState, KnownFolder, ListOptions, LocationRef, Locator, Match, Place, Query,
        WatchSubscription,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

    #[derive(Debug, Clone)]
    pub struct FmPlaceItem {
        pub label: String,
        pub locator: Locator,
    }

    #[derive(Debug, Clone)]
    pub struct FmEntryItem {
        pub name: String,
        pub meta: String,
        pub full_path: PathBuf,
        pub is_dir: bool,
    }

    #[derive(Debug, Clone, Default)]
    pub struct FmSnapshot {
        pub current_path: String,
        pub can_go_up: bool,
        pub places: Vec<FmPlaceItem>,
        pub entries: Vec<FmEntryItem>,
        pub total_entries: usize,
        pub has_next_page: bool,
        pub watch_ready: bool,
        pub loading: bool,
        pub sort_label: String,
        pub status_text: String,
        pub mft_status_text: String,
        pub search_active: bool,
    }

    #[derive(Debug)]
    pub enum FmCommand {
        Init,
        Navigate(Locator),
        GoUp,
        Refresh,
        LoadNextPage,
        CycleSort,
        SearchMft(String),
        ClearSearch,
        Shutdown,
    }

    pub struct FileManagerController {
        tx: Sender<FmCommand>,
        pub snapshot: Arc<Mutex<FmSnapshot>>,
        _worker: Option<std::thread::JoinHandle<()>>,
    }

    impl FileManagerController {
        pub fn spawn(msg_hwnd: HWND, wake_msg: u32) -> Self {
            let (tx, rx) = mpsc::channel();
            let snapshot = Arc::new(Mutex::new(FmSnapshot {
                current_path: "正在初始化文件引擎…".to_string(),
                sort_label: "按名称 ↑".to_string(),
                status_text: "文件引擎 v0.2.0 启动中…".to_string(),
                mft_status_text: "MFT: 待命".to_string(),
                loading: true,
                ..Default::default()
            }));
            let snap_c = Arc::clone(&snapshot);
            let hwnd_raw = msg_hwnd.0 as isize;
            let worker = std::thread::Builder::new()
                .name("luma-file-engine-ui".to_string())
                .spawn(move || run_worker(rx, snap_c, hwnd_raw, wake_msg))
                .ok();
            let _ = tx.send(FmCommand::Init);
            Self {
                tx,
                snapshot,
                _worker: worker,
            }
        }

        pub fn send(&self, cmd: FmCommand) {
            let _ = self.tx.send(cmd);
        }
    }

    impl Drop for FileManagerController {
        fn drop(&mut self) {
            let _ = self.tx.send(FmCommand::Shutdown);
        }
    }

    fn wake_ui(hwnd_raw: isize, wake_msg: u32) {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut c_void)),
                wake_msg,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn place_label(p: &Place) -> String {
        match p {
            Place::KnownFolder(KnownFolder::Desktop) => "桌面".to_string(),
            Place::KnownFolder(KnownFolder::Downloads) => "下载".to_string(),
            Place::KnownFolder(KnownFolder::Documents) => "文档".to_string(),
            Place::KnownFolder(KnownFolder::Pictures) => "图片".to_string(),
            Place::KnownFolder(KnownFolder::Music) => "音乐".to_string(),
            Place::KnownFolder(KnownFolder::Videos) => "视频".to_string(),
            Place::KnownFolder(KnownFolder::Profile) => "用户主目录".to_string(),
            Place::Drive(ch) => format!("本地磁盘 ({ch}:)"),
        }
    }

    fn format_size(size: Option<u64>, is_dir: bool) -> String {
        if is_dir {
            return "文件夹".to_string();
        }
        let Some(b) = size else {
            return "文件".to_string();
        };
        if b >= 1024 * 1024 * 1024 {
            format!("{:.1} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
        } else if b >= 1024 * 1024 {
            format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
        } else if b >= 1024 {
            format!("{:.1} KB", b as f64 / 1024.0)
        } else {
            format!("{b} B")
        }
    }

    fn format_index_state(drive: char, st: IndexState, version: Option<u64>) -> String {
        match st {
            IndexState::Ready => match version {
                Some(v) => format!("MFT {drive}: 就绪 (v{v})"),
                None => format!("MFT {drive}: 就绪"),
            },
            IndexState::ReadOnly => match version {
                Some(v) => format!("MFT {drive}: 只读快照 (v{v})"),
                None => format!("MFT {drive}: 只读快照"),
            },
            IndexState::Building => format!("MFT {drive}: 初建索引中…"),
            IndexState::CatchingUp => format!("MFT {drive}: USN 增量追赶中…"),
            IndexState::Rebuilding => format!("MFT {drive}: 重建中…"),
            IndexState::AccessDenied => format!("MFT {drive}: 无卷读取权限"),
            IndexState::Unsupported => format!("MFT {drive}: 非 NTFS 卷"),
            IndexState::Offline => format!("MFT {drive}: 卷离线"),
            IndexState::JournalUnavailable => format!("MFT {drive}: 无 USN 日志"),
            IndexState::Error => format!("MFT {drive}: 索引异常"),
        }
    }

    fn current_drive_char(loc: Option<&LocationRef>) -> Option<char> {
        let s = loc?.path().to_string_lossy();
        let bytes = s.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            Some((bytes[0] as char).to_ascii_uppercase())
        } else {
            None
        }
    }

    fn mft_db_path(drive: char) -> PathBuf {
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir())
            .join("LumaShell")
            .join("mft-index");
        let _ = std::fs::create_dir_all(&base);
        base.join(format!("vol-{}.sqlite3", drive.to_ascii_lowercase()))
    }

    fn map_dir_entry(parent: &LocationRef, e: DirectoryEntry) -> FmEntryItem {
        let full_path = parent.path().join(&e.name);
        let meta = format_size(e.size, e.is_directory);
        FmEntryItem {
            name: e.display_name,
            meta,
            full_path,
            is_dir: e.is_directory,
        }
    }

    fn run_worker(
        rx: Receiver<FmCommand>,
        snapshot: Arc<Mutex<FmSnapshot>>,
        hwnd_raw: isize,
        wake_msg: u32,
    ) {
        let Ok(browser) = Browser::start() else {
            if let Ok(mut g) = snapshot.lock() {
                g.loading = false;
                g.status_text = "文件引擎 Browser::start 失败".to_string();
            }
            wake_ui(hwnd_raw, wake_msg);
            return;
        };

        let mut req_seq: u64 = 1;
        let mut options = ListOptions::default();
        let mut current_loc: Option<LocationRef> = None;
        let mut next_cursor: Option<DirectoryCursor> = None;
        let mut active_watch: Option<WatchSubscription> = None;
        let mut mft_engines: HashMap<char, Engine> = HashMap::new();
        let mut search_active = false;

        let sort_text = |opt: ListOptions| -> String {
            let arrow = if opt.descending { "↓" } else { "↑" };
            match opt.sort {
                DirectorySort::Name => format!("按名称 {arrow}"),
                DirectorySort::Size => format!("按大小 {arrow}"),
                DirectorySort::Modified => format!("按时间 {arrow}"),
            }
        };

        let navigate_to = |locator: Locator,
                               browser: &Browser,
                               req_seq: &mut u64,
                               options: ListOptions,
                               current_loc: &mut Option<LocationRef>,
                               next_cursor: &mut Option<DirectoryCursor>,
                               active_watch: &mut Option<WatchSubscription>,
                               mft_engines: &mut HashMap<char, Engine>,
                               search_active: &mut bool| {
            *search_active = false;
            if let Some(old_w) = active_watch.take() {
                old_w.cancel();
            }
            if let Ok(mut g) = snapshot.lock() {
                g.loading = true;
                g.search_active = false;
            }

            let resolved = match browser.resolve_location(locator) {
                Ok(req) => req.wait(Duration::from_secs(3)).ok().flatten(),
                Err(_) => None,
            };
            let Some(loc) = resolved else {
                if let Ok(mut g) = snapshot.lock() {
                    g.loading = false;
                    g.status_text = "无法打开目标位置".to_string();
                }
                wake_ui(hwnd_raw, wake_msg);
                return;
            };

            // Strict v0.2.0 sequence: 1) watch_location -> wait for Ready -> 2) list_entries!
            let mut watch_ready = false;
            if let Ok(sub) = browser.watch_location(loc.clone(), None) {
                if let Ok(Some(ev)) = sub.wait(Duration::from_millis(120))
                    && matches!(ev.change, DirectoryChange::Ready)
                {
                    watch_ready = true;
                }
                *active_watch = Some(sub);
            }

            let rid = *req_seq;
            *req_seq += 1;
            let page_res = browser
                .list_entries(rid, loc.clone(), options, None, 200)
                .and_then(|req| req.wait(Duration::from_secs(5)));

            let drive = current_drive_char(Some(&loc));
            let mft_text = if let Some(drv) = drive {
                if let Some(eng) = mft_engines.get(&drv) {
                    let st = eng.index_status();
                    format_index_state(drv, st.state, st.index_version)
                } else {
                    format!("MFT {drv}: 搜索时按需建库")
                }
            } else {
                "MFT: 非本机卷".to_string()
            };

            match page_res {
                Ok(Some(page)) => {
                    let entries: Vec<FmEntryItem> = page
                        .entries
                        .into_iter()
                        .map(|e| map_dir_entry(&loc, e))
                        .collect();
                    *next_cursor = page.next_cursor;
                    let total = page.total_entries;
                    let path_str = loc.path().to_string_lossy().into_owned();
                    let can_up = loc.parent().is_some();
                    *current_loc = Some(loc);
                    if let Ok(mut g) = snapshot.lock() {
                        g.current_path = path_str;
                        g.can_go_up = can_up;
                        g.entries = entries;
                        g.total_entries = total;
                        g.has_next_page = next_cursor.is_some();
                        g.watch_ready = watch_ready;
                        g.loading = false;
                        g.sort_label = sort_text(options);
                        g.status_text = format!(
                            "共 {} 项{}",
                            total,
                            if watch_ready { " · 实时监听已就绪" } else { "" }
                        );
                        g.mft_status_text = mft_text;
                    }
                }
                _ => {
                    *current_loc = Some(loc);
                    *next_cursor = None;
                    if let Ok(mut g) = snapshot.lock() {
                        g.loading = false;
                        g.status_text = "读取目录超时或无权限".to_string();
                        g.mft_status_text = mft_text;
                    }
                }
            }
            wake_ui(hwnd_raw, wake_msg);
        };

        loop {
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(FmCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(FmCommand::Init) => {
                    if let Ok(req) = browser.get_places()
                        && let Ok(Some(places)) = req.wait(Duration::from_secs(3))
                    {
                        let mapped: Vec<FmPlaceItem> = places
                            .into_iter()
                            .map(|p| FmPlaceItem {
                                label: place_label(&p),
                                locator: p.locator(),
                            })
                            .collect();
                        let first_loc = mapped
                            .first()
                            .map(|p| p.locator.clone())
                            .unwrap_or(Locator::KnownFolder(KnownFolder::Desktop));
                        if let Ok(mut g) = snapshot.lock() {
                            g.places = mapped;
                        }
                        navigate_to(
                            first_loc,
                            &browser,
                            &mut req_seq,
                            options,
                            &mut current_loc,
                            &mut next_cursor,
                            &mut active_watch,
                            &mut mft_engines,
                            &mut search_active,
                        );
                    }
                }
                Ok(FmCommand::Navigate(locator)) => {
                    navigate_to(
                        locator,
                        &browser,
                        &mut req_seq,
                        options,
                        &mut current_loc,
                        &mut next_cursor,
                        &mut active_watch,
                        &mut mft_engines,
                        &mut search_active,
                    );
                }
                Ok(FmCommand::GoUp) => {
                    if let Some(parent) = current_loc.as_ref().and_then(|l| l.parent()) {
                        navigate_to(
                            parent,
                            &browser,
                            &mut req_seq,
                            options,
                            &mut current_loc,
                            &mut next_cursor,
                            &mut active_watch,
                            &mut mft_engines,
                            &mut search_active,
                        );
                    }
                }
                Ok(FmCommand::Refresh) | Ok(FmCommand::ClearSearch) => {
                    if let Some(loc) = current_loc.as_ref() {
                        let locator = Locator::Path(loc.path().to_path_buf());
                        navigate_to(
                            locator,
                            &browser,
                            &mut req_seq,
                            options,
                            &mut current_loc,
                            &mut next_cursor,
                            &mut active_watch,
                            &mut mft_engines,
                            &mut search_active,
                        );
                    }
                }
                Ok(FmCommand::CycleSort) => {
                    options.sort = match options.sort {
                        DirectorySort::Name => DirectorySort::Size,
                        DirectorySort::Size => DirectorySort::Modified,
                        DirectorySort::Modified => DirectorySort::Name,
                    };
                    if let Some(loc) = current_loc.as_ref() {
                        let locator = Locator::Path(loc.path().to_path_buf());
                        navigate_to(
                            locator,
                            &browser,
                            &mut req_seq,
                            options,
                            &mut current_loc,
                            &mut next_cursor,
                            &mut active_watch,
                            &mut mft_engines,
                            &mut search_active,
                        );
                    }
                }
                Ok(FmCommand::LoadNextPage) => {
                    if !search_active
                        && let Some(loc) = current_loc.as_ref()
                        && let Some(cur) = next_cursor.take()
                    {
                        let rid = req_seq;
                        req_seq += 1;
                        if let Ok(req) = browser.list_entries(rid, loc.clone(), options, Some(cur), 200)
                            && let Ok(Some(page)) = req.wait(Duration::from_secs(4))
                        {
                            let more: Vec<FmEntryItem> = page
                                .entries
                                .into_iter()
                                .map(|e| map_dir_entry(loc, e))
                                .collect();
                            next_cursor = page.next_cursor;
                            if let Ok(mut g) = snapshot.lock() {
                                g.entries.extend(more);
                                g.has_next_page = next_cursor.is_some();
                                g.status_text = format!("已加载 {} / {} 项", g.entries.len(), page.total_entries);
                            }
                            wake_ui(hwnd_raw, wake_msg);
                        }
                    }
                }
                Ok(FmCommand::SearchMft(query_str)) => {
                    let q = query_str.trim().to_string();
                    if q.is_empty() {
                        if let Some(loc) = current_loc.as_ref() {
                            let locator = Locator::Path(loc.path().to_path_buf());
                            navigate_to(
                                locator,
                                &browser,
                                &mut req_seq,
                                options,
                                &mut current_loc,
                                &mut next_cursor,
                                &mut active_watch,
                                &mut mft_engines,
                                &mut search_active,
                            );
                        }
                        continue;
                    }
                    search_active = true;
                    let drv = current_drive_char(current_loc.as_ref()).unwrap_or('C');
                    if !mft_engines.contains_key(&drv)
                        && let Ok(eng) = Engine::start(drv, mft_db_path(drv))
                    {
                        mft_engines.insert(drv, eng);
                    }
                    let Some(eng) = mft_engines.get(&drv) else {
                        if let Ok(mut g) = snapshot.lock() {
                            g.search_active = true;
                            g.mft_status_text = format!("MFT {drv}: 无法启动引擎");
                        }
                        wake_ui(hwnd_raw, wake_msg);
                        continue;
                    };
                    let rid = req_seq;
                    req_seq += 1;
                    let query = Query::by_name(rid, q.clone(), Match::Contains, 100);
                    let out = eng
                        .search(query)
                        .and_then(|task| task.wait(Duration::from_secs(3)));
                    if let Ok(Some(res)) = out {
                        let cov_txt = format_index_state(drv, res.coverage.state, res.coverage.index_version);
                        if let Some(page) = res.page {
                            let root_p = PathBuf::from(format!("{drv}:\\"));
                            let items: Vec<FmEntryItem> = page
                                .items
                                .into_iter()
                                .map(|it| {
                                    let full = root_p.join(&it.relative_path);
                                    FmEntryItem {
                                        name: it.display_name,
                                        meta: it.relative_path.to_string_lossy().into_owned(),
                                        full_path: full,
                                        is_dir: it.is_directory,
                                    }
                                })
                                .collect();
                            let cnt = items.len();
                            if let Ok(mut g) = snapshot.lock() {
                                g.search_active = true;
                                g.entries = items;
                                g.total_entries = cnt;
                                g.has_next_page = false;
                                g.loading = false;
                                g.status_text = format!("MFT 搜索 \"{q}\" 命中 {cnt} 项");
                                g.mft_status_text = cov_txt;
                            }
                        } else if let Ok(mut g) = snapshot.lock() {
                            g.search_active = true;
                            g.entries.clear();
                            g.loading = false;
                            g.status_text = format!("MFT 索引尚未就绪（{cov_txt}）");
                            g.mft_status_text = cov_txt;
                        }
                        wake_ui(hwnd_raw, wake_msg);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Drain live WatchSubscription events (Ready / Upserted / Removed / Renamed / ResetRequired)
                    if !search_active
                        && let Some(sub) = &active_watch
                        && let Some(loc) = current_loc.as_ref()
                    {
                        let mut need_relist = false;
                        while let Ok(Some(ev)) = sub.try_next() {
                            match ev.change {
                                DirectoryChange::Ready => {
                                    if let Ok(mut g) = snapshot.lock() {
                                        g.watch_ready = true;
                                    }
                                }
                                DirectoryChange::Upserted(_)
                                | DirectoryChange::Removed(_)
                                | DirectoryChange::Renamed { .. }
                                | DirectoryChange::ResetRequired => {
                                    need_relist = true;
                                }
                            }
                        }
                        if need_relist {
                            // Contract rule: re-list with empty cursor (None)!
                            let rid = req_seq;
                            req_seq += 1;
                            if let Ok(req) = browser.list_entries(rid, loc.clone(), options, None, 200)
                                && let Ok(Some(page)) = req.wait(Duration::from_secs(4))
                            {
                                let entries: Vec<FmEntryItem> = page
                                    .entries
                                    .into_iter()
                                    .map(|e| map_dir_entry(loc, e))
                                    .collect();
                                next_cursor = page.next_cursor;
                                if let Ok(mut g) = snapshot.lock() {
                                    g.entries = entries;
                                    g.total_entries = page.total_entries;
                                    g.has_next_page = next_cursor.is_some();
                                    g.status_text = format!("共 {} 项 · 实时监听已更新", page.total_entries);
                                }
                                wake_ui(hwnd_raw, wake_msg);
                            }
                        }
                    }
                }
            }
        }

        if let Some(w) = active_watch.take() {
            w.cancel();
        }
        for (_, eng) in mft_engines {
            eng.shutdown();
        }
    }
}
