#![allow(dead_code)]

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
pub mod win {
    use crate::state::{
        BatchProgressUi, CrossVolumeBackupStateUi, CrossVolumeBackupUi, FileRow,
        OpenWithModalState, OpenWithRowUi, PaneId, PreviewContentUi, SidebarPlace,
    };
    use file_engine::open::{OpenProgramToken, OpenWithToken};
    use file_engine::operations::{Collision, CrossVolumeState, FileAction, ItemResult, UndoState};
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
        ListOpenWith {
            path: PathBuf,
            no_association: bool,
        },
        OpenWithChoice {
            row_id: u64,
        },
        InspectAndRunLocalExe {
            file_path: PathBuf,
            exe_path: PathBuf,
        },
        OpenDefaultAppsSettings {
            owner_hwnd: isize,
        },
        PreviewFile {
            req_gen: u64,
            path: PathBuf,
            pdf_page: u16,
            max_edge: u32,
        },
        NewFolder {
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
            sources: Vec<PathBuf>,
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
        DeletePermanent {
            targets: Vec<PathBuf>,
        },
        ZipCreate {
            sources: Vec<PathBuf>,
            dest_zip: PathBuf,
        },
        ZipExtract {
            archive: PathBuf,
            dest_dir: PathBuf,
        },
        CopyClipboard {
            paths: Vec<PathBuf>,
        },
        Rename {
            path: PathBuf,
            new_name: String,
            pane: PaneId,
        },
        ShowProperties {
            path: PathBuf,
            owner_hwnd: isize,
            page: Option<String>,
        },
        LoadPropertiesAcl {
            path: PathBuf,
        },
        OpenSystemTool {
            tool: &'static str,
        },
        UndoLast,
        UndoById {
            id: i64,
        },
        ListCrossVolumeBackups,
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
        Shutdown,
    }

    #[derive(Debug, Clone)]
    pub enum WorkerEvent {
        PlacesLoaded {
            places: Vec<SidebarPlace>,
            drives: Vec<SidebarPlace>,
        },
        PaneLoaded {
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
        },
        PropertiesAclLoaded {
            path: PathBuf,
            acl_lines: Vec<String>,
            owner_name: Option<String>,
            child_summary: Option<String>,
        },
        SearchResults {
            tab_id: u64,
            req_gen: u64,
            pane: PaneId,
            entries: Vec<FileRow>,
            warming_hint: bool,
        },
        OpenWithReady(OpenWithModalState),
        OpenWithStale,
        LocalExeFeedback(String),
        PreviewReady {
            req_gen: u64,
            preview: PreviewContentUi,
        },
        BatchProgress(BatchProgressUi),
        Toast(String),
        RefreshPane(PaneId),
        UndoSummary(Option<String>),
        CrossVolumeBackupsLoaded(Vec<CrossVolumeBackupUi>),
    }

    type TransferAggMap = Arc<Mutex<HashMap<u64, (u64, u64, Vec<char>)>>>;

    pub struct EngineController {
        tx: Sender<WorkerCmd>,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        latest_gens: Arc<Mutex<HashMap<(u64, PaneId), u64>>>,
        active_transfers: Arc<std::sync::atomic::AtomicUsize>,
        cancel_transfer_flag: Arc<std::sync::atomic::AtomicBool>,
        pause_transfer_flag: Arc<std::sync::atomic::AtomicBool>,
        transfer_agg: TransferAggMap,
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
            let cancel_transfer_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let cf_bg = Arc::clone(&cancel_transfer_flag);
            let pause_transfer_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let pf_bg = Arc::clone(&pause_transfer_flag);
            let transfer_agg: TransferAggMap = Arc::new(Mutex::new(HashMap::new()));
            let ta_bg = Arc::clone(&transfer_agg);
            let hwnd_raw = notify_hwnd.0 as isize;

            let _ = std::thread::Builder::new()
                .name("luma-files-engine".to_string())
                .spawn(move || worker_loop(rx, ev_bg, hwnd_raw, lg_bg, at_bg, cf_bg, pf_bg, ta_bg));

            let ctrl = Self {
                tx,
                events,
                latest_gens,
                active_transfers,
                cancel_transfer_flag,
                pause_transfer_flag,
                transfer_agg,
            };
            ctrl.send(WorkerCmd::InitPlaces);
            ctrl
        }

        pub fn has_active_transfer(&self) -> bool {
            self.active_transfers.load(std::sync::atomic::Ordering::Acquire) > 0
        }

        pub fn cancel_active_transfer(&self) {
            self.pause_transfer_flag.store(false, std::sync::atomic::Ordering::SeqCst);
            self.cancel_transfer_flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }

        pub fn toggle_pause_transfer(&self) -> bool {
            let prev = self.pause_transfer_flag.load(std::sync::atomic::Ordering::Acquire);
            let next = !prev;
            self.pause_transfer_flag.store(next, std::sync::atomic::Ordering::SeqCst);
            next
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

    fn mft_db_path(drive: char) -> PathBuf {
        data_dir().join(format!("mft-{}.db", drive.to_ascii_lowercase()))
    }

    fn format_size(size: Option<u64>, is_dir: bool) -> String {
        if is_dir {
            return "—".to_string();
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

    fn enumerate_known_shell_folder_items(is_recycle_bin: bool) -> Vec<FileRow> {
        use std::ffi::c_void;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
        use windows::Win32::UI::Shell::{
            FOLDERID_NetworkFolder, FOLDERID_RecycleBinFolder, IShellFolder, SHBindToObject,
            SHGetKnownFolderIDList, SHCONTF_FOLDERS, SHCONTF_INCLUDEHIDDEN, SHCONTF_NONFOLDERS,
            SHGDN_FORPARSING, SHGDN_NORMAL,
        };
        let mut out = Vec::new();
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
                if let Ok(folder) = SHBindToObject::<_, _, IShellFolder>(None, root_pidl, None) {
                    let flags = (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0 | SHCONTF_INCLUDEHIDDEN.0) as u32;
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
                            let mut sr_name = STRRET::default();
                            let disp = if folder.GetDisplayNameOf(pidl, SHGDN_NORMAL, &mut sr_name).is_ok() {
                                strret_to_string(&mut sr_name, pidl)
                            } else {
                                String::new()
                            };
                            let mut sr_parse = STRRET::default();
                            let parse = if folder.GetDisplayNameOf(pidl, SHGDN_FORPARSING, &mut sr_parse).is_ok() {
                                strret_to_string(&mut sr_parse, pidl)
                            } else {
                                disp.clone()
                            };
                            if !disp.is_empty() {
                                let pbuf = PathBuf::from(&parse);
                                let meta = std::fs::metadata(&pbuf).ok();
                                let is_dir = !is_recycle_bin || meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                                let sz = meta.as_ref().and_then(|m| if m.is_file() { Some(m.len()) } else { None });
                                let (mod_ep, mod_disp) = format_sys_time(meta.as_ref().and_then(|m| m.modified().ok()));
                                out.push(FileRow {
                                    id: parse.clone(),
                                    name: disp.clone(),
                                    full_path: pbuf,
                                    is_dir,
                                    file_type: if is_recycle_bin {
                                        if is_dir { "已删除文件夹".to_string() } else { file_type_label(&disp, false) }
                                    } else {
                                        "网络计算机 / 共享".to_string()
                                    },
                                    size_bytes: sz,
                                    size_display: format_size(sz, is_dir),
                                    modified_epoch: mod_ep,
                                    modified_display: mod_disp,
                                    created_display: "—".to_string(),
                                    cloud_placeholder: false,
                                    tag: None,
                                    drive_used_ratio: None,
                                });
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
        out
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

    fn is_local_fixed_non_cloud_drive(ch: char) -> bool {
        let (_, ftype, _, _) = resolve_drive_info(ch);
        let low = ftype.to_ascii_lowercase();
        if low.contains("云盘") || low.contains("网络") || low.contains("可移动") || low.contains("cd") {
            return false;
        }
        #[cfg(windows)]
        {
            use windows::core::HSTRING;
            use windows::Win32::Storage::FileSystem::GetDriveTypeW;
            let root = HSTRING::from(format!("{}:\\", ch.to_ascii_uppercase()));
            let dtype = unsafe { GetDriveTypeW(&root) };
            dtype == 3 // DRIVE_FIXED
        }
        #[cfg(not(windows))]
        {
            let _ = ch;
            false
        }
    }

    fn resolve_drive_info(ch: char) -> (String, String, String, f32) {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW};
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
        let low = display.to_ascii_lowercase();
        if low.contains("google drive") || low.contains("onedrive") || low.contains("dropbox") || low.contains("云盘") {
            ftype = "云端驱动器".to_string();
        }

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
            "mp4" | "mkv" | "mov" => "视频文件".to_string(),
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
            let q = Query::by_name(rid, q_trimmed.to_string(), Match::Contains, 120);
            if let Ok(task) = eng.search(q)
                && let Ok(Some(out)) = task.wait(Duration::from_millis(700))
                && let Some(page) = out.page
            {
                let root = PathBuf::from(format!("{drv}:\\"));
                for it in page.items {
                    let full_path = root.join(&it.relative_path);
                    if let Some(within) = within_dir
                        && !within.to_string_lossy().to_ascii_lowercase().starts_with("shell:")
                        && !full_path.starts_with(within)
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
                        cloud_placeholder: false,
                        tag: None,
                        drive_used_ratio: None,
                    });
                }
            }
        }
        if let Some(within) = within_dir {
            let within_s = within.to_string_lossy();
            if !within_s.to_ascii_lowercase().starts_with("shell:") && within.is_dir() {
                let walk_rows = fallback_walk_search(within, q_trimmed, 200, 1500);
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

    fn measure_tree_bytes(path: &Path) -> u64 {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return 0;
        };
        if meta.is_file() {
            return meta.len();
        }
        if !meta.is_dir() {
            return 0;
        }
        let mut sum = 0u64;
        let mut stack = vec![path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                if let Ok(ft) = ent.file_type() {
                    if ft.is_dir() && !ft.is_symlink() {
                        stack.push(ent.path());
                    } else if ft.is_file()
                        && let Ok(m) = ent.metadata()
                    {
                        sum = sum.saturating_add(m.len());
                    }
                }
            }
        }
        sum
    }

    fn resolve_dest_collision(dest_dir: &Path, file_name: &std::ffi::OsStr, collision: Collision) -> Option<PathBuf> {
        let candidate = dest_dir.join(file_name);
        if !candidate.exists() {
            return Some(candidate);
        }
        match collision {
            Collision::Fail => None,
            Collision::Skip => None,
            Collision::KeepBoth => {
                let stem = Path::new(file_name)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file_name.to_string_lossy().into_owned());
                let ext = Path::new(file_name)
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                for n in 2..=9999u32 {
                    let alt = dest_dir.join(format!("{stem} ({n}){ext}"));
                    if !alt.exists() {
                        return Some(alt);
                    }
                }
                Some(candidate)
            }
        }
    }

    static PART_FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    static TRANSFER_JOB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    /// Unified transfer endpoint abstraction (r123):
    /// Local / USB drives use self-owned 4 MiB Win32 chunked I/O with hidden staging + atomic publish;
    /// MTP / non-drive Shell targets use `IShellItem` + `IStorage`/`IStream` chunked I/O with the exact
    /// same byte-accounting, pause, cancel, and progress-window pipeline.
    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    enum TransferSink {
        LocalWin32(PathBuf),
        ShellNamespace { parent_parsing: String, sanitized_name: String },
    }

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
            STGM_CREATE, STGM_SHARE_EXCLUSIVE, STGM_WRITE,
        };
        use windows::Win32::UI::Shell::{BHID_Storage, IShellItem, SHCreateItemFromParsingName};

        struct ComGuard;
        impl Drop for ComGuard {
            fn drop(&mut self) {
                unsafe { CoUninitialize(); }
            }
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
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
                STGM_CREATE | STGM_WRITE | STGM_SHARE_EXCLUSIVE,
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

    /// Self-owned 4 MiB chunked Win32 file copy (r122 + r123):
    /// - Supports pause/resume & instant cancel before every 4 MiB chunk
    /// - Detects USB disconnect errors explicitly ("设备已断开")
    /// - Writes to hidden sibling `.luma-part.<pid>.<seq>`, calls `FlushFileBuffers`, verifies length,
    ///   and atomically publishes via `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`
    fn copy_single_file_cancellable(
        src: &Path,
        dst: &Path,
        base_bytes: &mut u64,
        bytes_done: &Arc<std::sync::atomic::AtomicU64>,
        cancel_flag: &Arc<std::sync::atomic::AtomicBool>,
        pause_flag: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FlushFileBuffers, GetFileSizeEx, MoveFileExW, ReadFile, WriteFile,
            CREATE_ALWAYS, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_SEQUENTIAL_SCAN,
            FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_DELETE, FILE_SHARE_NONE,
            FILE_SHARE_READ, MOVEFILE_REPLACE_EXISTING, OPEN_EXISTING,
        };

        struct HandleGuard(HANDLE);
        impl Drop for HandleGuard {
            fn drop(&mut self) {
                if !self.0.is_invalid() {
                    unsafe {
                        let _ = CloseHandle(self.0);
                    }
                }
            }
        }

        if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
            return Err("已取消".to_string());
        }

        let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
        let src_handle = unsafe {
            CreateFileW(
                PCWSTR(src_w.as_ptr()),
                FILE_GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_SEQUENTIAL_SCAN,
                None,
            )
        }
        .map_err(|e| format_io_error_with_disconnect("无法打开源文件", src, &e))?;
        let src_guard = HandleGuard(src_handle);

        let mut src_size_i64: i64 = 0;
        unsafe { GetFileSizeEx(src_guard.0, &mut src_size_i64) }
            .map_err(|e| format_io_error_with_disconnect("无法读取源文件长度", src, &e))?;
        let expected_len = src_size_i64.max(0) as u64;

        let seq = PART_FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pid = std::process::id();
        let staging_name = format!(
            ".{}.luma-part.{pid}.{seq}",
            dst.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string())
        );
        let staging_path = dst.with_file_name(staging_name);
        let stg_w: Vec<u16> = staging_path.as_os_str().encode_wide().chain(Some(0)).collect();

        let dst_handle = unsafe {
            CreateFileW(
                PCWSTR(stg_w.as_ptr()),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                CREATE_ALWAYS,
                FILE_ATTRIBUTE_HIDDEN,
                None,
            )
        }
        .map_err(|e| format_io_error_with_disconnect("无法创建目标文件", dst, &e))?;

        const CHUNK_SIZE: usize = 4 * 1024 * 1024;
        let mut buf = vec![0u8; CHUNK_SIZE];
        let mut written_total: u64 = 0;

        let copy_res: Result<(), String> = (|| {
            let dst_guard = HandleGuard(dst_handle);
            loop {
                while pause_flag.load(std::sync::atomic::Ordering::Acquire)
                    && !cancel_flag.load(std::sync::atomic::Ordering::Acquire)
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
                    return Err("已取消".to_string());
                }
                let mut n_read: u32 = 0;
                unsafe { ReadFile(src_guard.0, Some(&mut buf), Some(&mut n_read), None) }
                    .map_err(|e| format_io_error_with_disconnect("读取源文件失败", src, &e))?;
                if n_read == 0 {
                    break;
                }
                let mut offset = 0usize;
                let to_write = n_read as usize;
                while offset < to_write {
                    if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
                        return Err("已取消".to_string());
                    }
                    let mut n_written: u32 = 0;
                    unsafe {
                        WriteFile(
                            dst_guard.0,
                            Some(&buf[offset..to_write]),
                            Some(&mut n_written),
                            None,
                        )
                    }
                    .map_err(|e| format_io_error_with_disconnect("写入目标文件失败", dst, &e))?;
                    if n_written == 0 {
                        return Err(format!("写入目标文件返回 0 字节：{}", dst.display()));
                    }
                    offset += n_written as usize;
                    written_total = written_total.saturating_add(n_written as u64);
                    bytes_done.store(
                        base_bytes.saturating_add(written_total),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                }
            }

            if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
                return Err("已取消".to_string());
            }

            unsafe { FlushFileBuffers(dst_guard.0) }
                .map_err(|e| format_io_error_with_disconnect("刷新目标文件缓冲区失败", dst, &e))?;

            let mut dst_size_i64: i64 = 0;
            unsafe { GetFileSizeEx(dst_guard.0, &mut dst_size_i64) }
                .map_err(|e| format_io_error_with_disconnect("无法核验目标文件长度", dst, &e))?;
            let actual_len = dst_size_i64.max(0) as u64;
            if written_total != expected_len || actual_len != expected_len {
                return Err(format!(
                    "长度校验失败（源 {expected_len} B，实际写入 {written_total} B，目标 {actual_len} B）"
                ));
            }
            Ok(())
        })();

        if let Err(err) = copy_res {
            let _ = std::fs::remove_file(&staging_path);
            return Err(err);
        }

        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::SetFileAttributesW(
                PCWSTR(stg_w.as_ptr()),
                FILE_ATTRIBUTE_NORMAL,
            );
            MoveFileExW(
                PCWSTR(stg_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING,
            )
        }
        .map_err(|e| {
            let _ = std::fs::remove_file(&staging_path);
            format_io_error_with_disconnect("提交目标文件失败", dst, &e)
        })?;

        *base_bytes = base_bytes.saturating_add(expected_len);
        bytes_done.store(*base_bytes, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    fn copy_tree_cancellable(
        src: &Path,
        sink: &TransferSink,
        base_bytes: &mut u64,
        bytes_done: &Arc<std::sync::atomic::AtomicU64>,
        cancel_flag: &Arc<std::sync::atomic::AtomicBool>,
        pause_flag: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), String> {
        let meta = std::fs::symlink_metadata(src).map_err(|e| e.to_string())?;
        match sink {
            TransferSink::ShellNamespace { parent_parsing, sanitized_name } => {
                if meta.is_file() {
                    return copy_local_to_shell_sink(
                        src,
                        parent_parsing,
                        sanitized_name,
                        base_bytes,
                        bytes_done,
                        cancel_flag,
                        pause_flag,
                    );
                }
                if meta.is_dir() {
                    let rd = std::fs::read_dir(src).map_err(|e| e.to_string())?;
                    for ent in rd.flatten() {
                        if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
                            return Err("已取消".to_string());
                        }
                        let child_src = ent.path();
                        let child_name = crate::engine_worker::sanitize_mtp_filename(
                            &ent.file_name().to_string_lossy(),
                        );
                        let child_sink = TransferSink::ShellNamespace {
                            parent_parsing: parent_parsing.clone(),
                            sanitized_name: child_name,
                        };
                        copy_tree_cancellable(&child_src, &child_sink, base_bytes, bytes_done, cancel_flag, pause_flag)?;
                    }
                }
                Ok(())
            }
            TransferSink::LocalWin32(dst) => {
                if meta.is_file() {
                    return copy_single_file_cancellable(src, dst, base_bytes, bytes_done, cancel_flag, pause_flag);
                }
                if meta.is_dir() {
                    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
                    let rd = std::fs::read_dir(src).map_err(|e| e.to_string())?;
                    for ent in rd.flatten() {
                        if cancel_flag.load(std::sync::atomic::Ordering::Acquire) {
                            return Err("已取消".to_string());
                        }
                        let child_src = ent.path();
                        let child_dst = TransferSink::LocalWin32(dst.join(ent.file_name()));
                        copy_tree_cancellable(&child_src, &child_dst, base_bytes, bytes_done, cancel_flag, pause_flag)?;
                    }
                }
                Ok(())
            }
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

    #[allow(clippy::too_many_arguments)]
    fn spawn_decoupled_transfer(
        sources: Vec<PathBuf>,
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
    ) {
        cancel_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        pause_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        active_transfers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let job_id = TRANSFER_JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let _ = std::thread::Builder::new()
            .name("luma-transfer-coord".to_string())
            .spawn(move || {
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
                let total_bytes: u64 = sources.iter().map(|s| measure_tree_bytes(s)).sum();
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

                let io_handle = std::thread::Builder::new()
                    .name("luma-transfer-io".to_string())
                    .spawn(move || {
                        let mut base_bytes = 0u64;
                        for src in sources {
                            if cf_w.load(std::sync::atomic::Ordering::Acquire) {
                                break;
                            }
                            let Some(fname) = src.file_name() else {
                                fc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                continue;
                            };
                            let sink = if is_shell_dest {
                                TransferSink::ShellNamespace {
                                    parent_parsing: dest_w.to_string_lossy().into_owned(),
                                    sanitized_name: crate::engine_worker::sanitize_mtp_filename(
                                        &fname.to_string_lossy(),
                                    ),
                                }
                            } else {
                                let Some(dst) = resolve_dest_collision(&dest_w, fname, collision) else {
                                    sc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    continue;
                                };
                                if src == dst {
                                    sc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    continue;
                                }
                                TransferSink::LocalWin32(dst)
                            };
                            match copy_tree_cancellable(&src, &sink, &mut base_bytes, &bd_w, &cf_w, &pf_w) {
                                Ok(()) => {
                                    if is_move && !cf_w.load(std::sync::atomic::Ordering::Acquire) {
                                        let rm_res = if src.is_dir() {
                                            std::fs::remove_dir_all(&src)
                                        } else {
                                            std::fs::remove_file(&src)
                                        };
                                        if let Err(e) = rm_res {
                                            fc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                            if let Ok(mut g) = fr_w.lock()
                                                && g.is_none()
                                            {
                                                *g = Some(format!("已复制但删除源文件失败：{e}"));
                                            }
                                            continue;
                                        }
                                    }
                                    di_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                }
                                Err(e) => {
                                    if !cf_w.load(std::sync::atomic::Ordering::Acquire) {
                                        fc_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                        if let Ok(mut g) = fr_w.lock()
                                            && g.is_none()
                                        {
                                            *g = Some(e);
                                        }
                                    }
                                    break;
                                }
                            }
                        }
                        ff_w.store(true, std::sync::atomic::Ordering::SeqCst);
                    });

                let started_at = std::time::Instant::now();
                let mut last_advance_at = started_at;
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

                while !finished_flag.load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(100));
                    let now = std::time::Instant::now();
                    let cur_bytes = bytes_done.load(std::sync::atomic::Ordering::Relaxed);
                    let cur_done = done_items.load(std::sync::atomic::Ordering::Relaxed);
                    let is_paused = pause_flag.load(std::sync::atomic::Ordering::Acquire);

                    if cur_bytes > last_bytes || cur_done > last_done || is_paused {
                        last_advance_at = now;
                    }
                    last_bytes = cur_bytes;
                    last_done = cur_done;

                    let elapsed_s = started_at.elapsed().as_secs_f64().max(0.1);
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
                    let raw_window_bps = if is_paused {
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
                    smoothed_bps = if is_paused {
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
                    let raw_eta = if is_paused || elapsed_s < 1.5 || avg_speed_bps < 10_240 || total_bytes <= cur_bytes {
                        None
                    } else {
                        let secs = (total_bytes - cur_bytes) / avg_speed_bps;
                        if secs > 86_400 { None } else { Some(secs) }
                    };
                    let eta_secs = match raw_eta {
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

                    if !ever_showed_window
                        && (elapsed_s > 2.0 || eta_secs.is_some_and(|e| e > 2))
                    {
                        ever_showed_window = true;
                    }

                    // Non-fatal busy hint (>=60s without auto-abort)
                    let stall_secs = last_advance_at.elapsed().as_secs();
                    let stall_hint = if !is_paused && stall_secs >= 60 {
                        Some(format!("已 {stall_secs} 秒无进展，设备可能繁忙（仍在等待 I/O…）"))
                    } else {
                        None
                    };

                    if let Ok(mut g) = transfer_agg.lock()
                        && let Some(entry) = g.get_mut(&job_id)
                    {
                        entry.0 = cur_bytes;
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

                if let Ok(h) = io_handle {
                    let _ = h.join();
                }

                let final_done = done_items.load(std::sync::atomic::Ordering::Relaxed);
                let final_bytes = bytes_done.load(std::sync::atomic::Ordering::Relaxed);
                let final_skipped = skipped_count.load(std::sync::atomic::Ordering::Relaxed);
                let final_failed = failed_count.load(std::sync::atomic::Ordering::Relaxed);
                let was_cancelled = cancel_flag.load(std::sync::atomic::Ordering::Acquire);
                let err_detail = failed_reason.lock().ok().and_then(|g| g.clone());
                let elapsed_s = started_at.elapsed().as_secs_f64().max(0.1);
                let avg_speed_bps = (final_bytes as f64 / elapsed_s) as u64;

                let final_title = if was_cancelled {
                    format!("已取消{verb}（已完成 {final_done}/{total_items}）")
                } else if final_failed == 0 && final_skipped == 0 {
                    format!("{verb}完成（{final_done}/{total_items}）")
                } else if final_done > 0 {
                    format!("{verb}部分完成：成功 {final_done}，跳过 {final_skipped}，失败 {final_failed}")
                } else {
                    format!("{verb}失败（共 {final_failed} 项）")
                };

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
            });
    }

    fn fallback_walk_search(root: &std::path::Path, query: &str, max_results: usize, max_dirs: usize) -> Vec<FileRow> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(root.to_path_buf());
        let mut out = Vec::new();
        let mut visited = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_millis(900);
        while let Some(dir) = queue.pop_front() {
            if visited >= max_dirs || out.len() >= max_results || std::time::Instant::now() > deadline {
                break;
            }
            visited += 1;
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                let p = ent.path();
                let name = ent.file_name().to_string_lossy().into_owned();
                let is_dir = ent.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if name.to_ascii_lowercase().contains(&q) {
                    let meta = ent.metadata().ok();
                    let size = if is_dir { None } else { meta.as_ref().map(|m| m.len()) };
                    let (epoch, mod_disp) = format_sys_time(meta.as_ref().and_then(|m| m.modified().ok()));
                    out.push(FileRow {
                        id: p.to_string_lossy().into_owned(),
                        file_type: file_type_label(&name, is_dir),
                        size_display: format_size(size, is_dir),
                        size_bytes: size,
                        modified_epoch: epoch,
                        modified_display: mod_disp,
                        created_display: format_sys_time(meta.as_ref().and_then(|m| m.created().ok())).1,
                        cloud_placeholder: false,
                        tag: None,
                        drive_used_ratio: None,
                        name,
                        full_path: p.clone(),
                        is_dir,
                    });
                    if out.len() >= max_results {
                        break;
                    }
                }
                if is_dir && visited + queue.len() < max_dirs {
                    queue.push_back(p);
                }
            }
        }
        out
    }

    fn friendly_error(err: &Error) -> String {
        match err {
            Error::AccessDenied => "没有权限访问此位置。".to_string(),
            Error::Offline => "该驱动器或网络共享当前离线。".to_string(),
            Error::NotFound => "找不到指定的文件或文件夹。".to_string(),
            Error::NotDirectory => "目标路径不是文件夹。".to_string(),
            Error::StaleReference => "该位置已更改或被移动，请返回上一级重试。".to_string(),
            Error::PreviewUnavailable => "当前未部署 PDF 预览组件（preview-runtime/pdfium.dll）。".to_string(),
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

    /// Fast single-pass Win32 directory scan for `ftCreationTime` (~3ms for 2,300+ files)
    /// so large directories never show '—' in the Created column.
    fn scan_dir_created_times(dir: &Path) -> HashMap<OsString, String> {
        use std::os::windows::ffi::OsStringExt;
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::Storage::FileSystem::{
            FindClose, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW,
        };
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

        let mut map = HashMap::new();
        let pattern = dir.join("*");
        let pattern_w = HSTRING::from(pattern.to_string_lossy().as_ref());
        let mut data = WIN32_FIND_DATAW::default();
        let handle = match unsafe { FindFirstFileW(&pattern_w, &mut data) } {
            Ok(h) if !h.is_invalid() => h,
            _ => return map,
        };
        let fmt_ft = |ft: FILETIME| -> String {
            if ft.dwLowDateTime == 0 && ft.dwHighDateTime == 0 {
                return "—".to_string();
            }
            let mut su = SYSTEMTIME::default();
            let mut sl = SYSTEMTIME::default();
            unsafe {
                if FileTimeToSystemTime(&ft, &mut su).is_ok()
                    && SystemTimeToTzSpecificLocalTime(None, &su, &mut sl).is_ok()
                {
                    return format!(
                        "{:04}-{:02}-{:02} {:02}:{:02}",
                        sl.wYear, sl.wMonth, sl.wDay, sl.wHour, sl.wMinute
                    );
                }
            }
            "—".to_string()
        };
        loop {
            let len = data
                .cFileName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(data.cFileName.len());
            if len > 0 {
                let name = OsString::from_wide(&data.cFileName[..len]);
                if name != "." && name != ".." {
                    map.insert(name, fmt_ft(data.ftCreationTime));
                }
            }
            if unsafe { FindNextFileW(handle, &mut data) }.is_err() {
                break;
            }
        }
        unsafe {
            let _ = FindClose(handle);
        }
        map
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

    #[allow(clippy::too_many_arguments)]
    fn worker_loop(
        rx: Receiver<WorkerCmd>,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd_raw: isize,
        latest_gens: Arc<Mutex<HashMap<(u64, PaneId), u64>>>,
        active_transfers: Arc<std::sync::atomic::AtomicUsize>,
        cancel_transfer_flag: Arc<std::sync::atomic::AtomicBool>,
        pause_transfer_flag: Arc<std::sync::atomic::AtomicBool>,
        transfer_agg: TransferAggMap,
    ) {
        let browser = match Browser::start() {
            Ok(b) => b,
            Err(e) => {
                emit(
                    &events,
                    hwnd_raw,
                    WorkerEvent::Toast(format!("文件引擎初始化失败：{e}")),
                );
                return;
            }
        };

        // Silent background per-volume MFT+USN engines (zero UI jargon!)
        let mut mft_engines: HashMap<char, Engine> = HashMap::new();
        let mut pending_index_drives: std::collections::VecDeque<char> = std::collections::VecDeque::new();
        let mut building_drives: std::collections::HashSet<char> = std::collections::HashSet::new();
        let mut active_searches: HashMap<(u64, PaneId), (u64, String, Option<PathBuf>)> = HashMap::new();
        let mut pane_locs: HashMap<(u64, PaneId), LocationRef> = HashMap::new();
        let mut pane_tab_ids: HashMap<PaneId, u64> = HashMap::new();
        let mut pane_watches: HashMap<(u64, PaneId), WatchSubscription> = HashMap::new();
        let mut open_token_vault: HashMap<u64, OpenWithToken> = HashMap::new();
        let mut _program_token_vault: HashMap<u64, OpenProgramToken> = HashMap::new();
        let mut next_req_id: u64 = 1;
        let mut include_hidden = false;
        let mut include_system = false;
        let mut next_token_row_id: u64 = 1;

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

            if path_str.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                let rows = enumerate_known_shell_folder_items(true);
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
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
                let rows = enumerate_known_shell_folder_items(false);
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
                        tab_id,
                        req_gen,
                        pane,
                        path: "shell:NetworkPlacesFolder".to_string(),
                        entries: rows,
                        select_file,
                        error: None,
                    },
                );
                return;
            }
            if path_str.eq_ignore_ascii_case("shell:Wsl") {
                let rows = enumerate_wsl_distros();
                emit(
                    events,
                    hwnd_raw,
                    WorkerEvent::PaneLoaded {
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
                            let (dname, dtype, free_hint, used_ratio) = resolve_drive_info(ch);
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

            let loc = match browser
                .resolve_location(locator)
                .and_then(|r| r.wait(Duration::from_secs(4)))
            {
                Ok(Some(l)) => l,
                Ok(None) => {
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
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
            const PAGE_LIMIT: usize = 1000;
            let created_map = scan_dir_created_times(loc.path());
            let map_entries = |raw: Vec<file_engine::DirectoryEntry>| -> Vec<FileRow> {
                raw.into_iter()
                    .map(|e| {
                        let full_path = loc.path().join(&e.name);
                        let created_disp = created_map
                            .get(std::ffi::OsStr::new(&e.name))
                            .cloned()
                            .unwrap_or_else(|| "—".to_string());
                        let (mod_ep, mod_disp) = format_sys_time(e.modified);
                        let ftype = file_type_label(&e.display_name, e.is_directory);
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
                            cloud_placeholder: false,
                            tag: None,
                            drive_used_ratio: None,
                        }
                    })
                    .collect()
            };
            match browser
                .list_entries(rid, loc.clone(), opts.clone(), None, PAGE_LIMIT)
                .and_then(|r| r.wait(Duration::from_secs(20)))
            {
                Ok(Some(page)) => {
                    if is_pane_gen_stale(tab_id, pane, req_gen) {
                        return;
                    }
                    let next_cur = page.next_cursor;
                    let rows = map_entries(page.entries);
                    pane_locs.insert((tab_id, pane), loc.clone());
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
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
                            .and_then(|r| r.wait(Duration::from_secs(10)))
                        {
                            Ok(Some(next_page)) => {
                                if is_pane_gen_stale(tab_id, pane, req_gen) {
                                    break;
                                }
                                cur = next_page.next_cursor;
                                let more_rows = map_entries(next_page.entries);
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
                                    },
                                );
                            }
                            _ => break,
                        }
                    }
                }
                Ok(None) => {
                    emit(
                        events,
                        hwnd_raw,
                        WorkerEvent::PaneLoaded {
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
            let poll_ms = if !active_searches.is_empty() || !building_drives.is_empty() {
                60
            } else {
                1000
            };
            match rx.recv_timeout(Duration::from_millis(poll_ms)) {
                Ok(WorkerCmd::Shutdown) => break,
                Ok(WorkerCmd::InitPlaces) => {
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
                                    // Defer NTFS MFT indexing strictly to on-demand Search requests so launching
                                    // Luma Files consumes ~0% idle CPU instead of scanning all local volumes at startup.
                                    let _ = ch;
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
                Ok(WorkerCmd::Navigate {
                    tab_id,
                    req_gen,
                    pane,
                    path,
                    select_file,
                }) => {
                    active_searches.remove(&(tab_id, pane));
                    let resolved_path = expand_short_path(&path);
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
                    let q_trimmed = query.trim().to_string();
                    if q_trimmed.is_empty() {
                        active_searches.remove(&(tab_id, pane));
                        if let Some(loc) = pane_locs.get(&(tab_id, pane)).cloned() {
                            let p = loc.path().to_string_lossy().into_owned();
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
                        }
                        continue;
                    }
                    let target_drive = within_dir
                        .as_deref()
                        .and_then(crate::engine_worker::extract_drive_letter);

                    if let Some(td) = target_drive {
                        if !mft_engines.contains_key(&td)
                            && is_local_fixed_non_cloud_drive(td)
                            && let Ok(eng) = Engine::start(td, mft_db_path(td))
                        {
                            mft_engines.insert(td, eng);
                            building_drives.insert(td);
                        }
                    } else {
                        let mut fixed_drives = Vec::new();
                        for drv in 'C'..='Z' {
                            let root_str = format!("{drv}:\\");
                            if Path::new(&root_str).exists() && is_local_fixed_non_cloud_drive(drv) {
                                fixed_drives.push(drv);
                            }
                        }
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
                            },
                        );
                    }
                }
                Ok(WorkerCmd::OpenDefault { path }) => {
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
                    match browser
                        .open_default_file(target.clone())
                        .and_then(|r| r.wait(Duration::from_secs(4)))
                    {
                        Ok(Some(())) => {}
                        Err(Error::NoFileAssociation) => {
                            // Contract v1.1.0: auto-open custom Open-With modal when unassociated
                            if let Ok(req) = browser.list_open_with(target)
                                && let Ok(Some(choices)) = req.wait(Duration::from_secs(4))
                            {
                                open_token_vault.clear();
                                let mut ui_rows = Vec::new();
                                for ch in choices.applications {
                                    let row_id = next_token_row_id;
                                    next_token_row_id += 1;
                                    open_token_vault.insert(row_id, ch.token);
                                    ui_rows.push(OpenWithRowUi {
                                        row_id,
                                        display_name: ch.display_name,
                                        recommended: ch.recommended,
                                        is_default: ch.is_default,
                                    });
                                }
                                let file_name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                emit(
                                    &events,
                                    hwnd_raw,
                                    WorkerEvent::OpenWithReady(OpenWithModalState {
                                        file_path: path,
                                        file_name,
                                        extension: choices
                                            .extension
                                            .map(|e| e.to_string_lossy().into_owned())
                                            .unwrap_or_default(),
                                        default_app_name: choices
                                            .default_app
                                            .and_then(|d| d.display_name),
                                        candidates: ui_rows,
                                        no_association: true,
                                        stale_token: false,
                                        local_exe_status: None,
                                    }),
                                );
                            }
                        }
                        Err(e) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(friendly_error(&e)));
                        }
                        Ok(None) => {}
                    }
                }
                Ok(WorkerCmd::ListOpenWith {
                    path,
                    no_association,
                }) => {
                    if let Ok(r) = browser.resolve_file_target(path.clone())
                        && let Ok(Some(target)) = r.wait(Duration::from_secs(3))
                        && let Ok(req) = browser.list_open_with(target)
                        && let Ok(Some(choices)) = req.wait(Duration::from_secs(4))
                    {
                        open_token_vault.clear();
                        let mut ui_rows = Vec::new();
                        for ch in choices.applications {
                            let row_id = next_token_row_id;
                            next_token_row_id += 1;
                            open_token_vault.insert(row_id, ch.token);
                            ui_rows.push(OpenWithRowUi {
                                row_id,
                                display_name: ch.display_name,
                                recommended: ch.recommended,
                                is_default: ch.is_default,
                            });
                        }
                        let file_name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::OpenWithReady(OpenWithModalState {
                                file_path: path,
                                file_name,
                                extension: choices
                                    .extension
                                    .map(|e| e.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                                default_app_name: choices
                                    .default_app
                                    .and_then(|d| d.display_name),
                                candidates: ui_rows,
                                no_association,
                                stale_token: false,
                                local_exe_status: None,
                            }),
                        );
                    }
                }
                Ok(WorkerCmd::OpenWithChoice { row_id }) => {
                    if let Some(token) = open_token_vault.remove(&row_id) {
                        match browser
                            .open_with_choice(token)
                            .and_then(|r| r.wait(Duration::from_secs(4)))
                        {
                            Ok(Some(())) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast("已启动所选应用".to_string()));
                            }
                            Err(Error::StaleReference) => {
                                emit(&events, hwnd_raw, WorkerEvent::OpenWithStale);
                            }
                            Err(e) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(friendly_error(&e)));
                            }
                            Ok(None) => {}
                        }
                    } else {
                        emit(&events, hwnd_raw, WorkerEvent::OpenWithStale);
                    }
                }
                Ok(WorkerCmd::InspectAndRunLocalExe {
                    file_path,
                    exe_path,
                }) => {
                    let exe_target = match browser
                        .resolve_file_target(exe_path)
                        .and_then(|r| r.wait(Duration::from_secs(3)))
                    {
                        Ok(Some(t)) => t,
                        _ => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::LocalExeFeedback("无法定位该可执行文件。".to_string()),
                            );
                            continue;
                        }
                    };
                    match browser
                        .inspect_open_program(exe_target)
                        .and_then(|r| r.wait(Duration::from_secs(3)))
                    {
                        Ok(Some(prog)) => {
                            if let Ok(r) = browser.resolve_file_target(file_path)
                                && let Ok(Some(ftarget)) = r.wait(Duration::from_secs(3))
                            {
                                match browser
                                    .open_with_program(ftarget, prog.token)
                                    .and_then(|r| r.wait(Duration::from_secs(4)))
                                {
                                    Ok(Some(pid)) => {
                                        emit(
                                            &events,
                                            hwnd_raw,
                                            WorkerEvent::LocalExeFeedback(format!(
                                                "已用 {} 启动（PID {}）",
                                                prog.display_name, pid
                                            )),
                                        );
                                    }
                                    Err(e) => {
                                        emit(
                                            &events,
                                            hwnd_raw,
                                            WorkerEvent::LocalExeFeedback(friendly_error(&e)),
                                        );
                                    }
                                    Ok(None) => {}
                                }
                            }
                        }
                        Err(_) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::LocalExeFeedback(
                                    "安全拦截：仅支持选择本地 32/64 位 .exe 程序。".to_string(),
                                ),
                            );
                        }
                        Ok(None) => {}
                    }
                }
                Ok(WorkerCmd::OpenDefaultAppsSettings { owner_hwnd }) => {
                    let owner = if owner_hwnd != 0 {
                        Some(HWND(owner_hwnd as *mut std::ffi::c_void))
                    } else {
                        None
                    };
                    let _ = file_engine::open::open_default_apps_settings(owner);
                }
                Ok(WorkerCmd::PreviewFile {
                    req_gen,
                    path,
                    pdf_page,
                    max_edge,
                }) => {
                    if path.is_dir() {
                        let mut folder_count = 0usize;
                        let mut file_count = 0usize;
                        let mut preview_entries: Vec<(String, bool)> = Vec::new();
                        if let Ok(rd) = std::fs::read_dir(&path) {
                            for entry in rd.take(5000).flatten() {
                                let is_d = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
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
                        preview_entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
                        preview_entries.truncate(22);
                        emit(
                            &events,
                            hwnd_raw,
                            WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Folder {
                                folder_count,
                                file_count,
                                preview_entries,
                            } },
                        );
                        continue;
                    }
                    let target = match browser
                        .resolve_file_target(path)
                        .and_then(|r| r.wait(Duration::from_secs(2)))
                    {
                        Ok(Some(t)) => t,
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
                        .and_then(|r| r.wait(Duration::from_secs(5)))
                    {
                        Ok(Some(Preview::Text { text, truncated })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Text { text, truncated } },
                            );
                        }
                        Ok(Some(Preview::Table {
                            sheet,
                            rows,
                            truncated,
                        })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Table {
                                    sheet,
                                    rows,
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
                            pdf_page_count,
                        })) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::PreviewReady { req_gen, preview: PreviewContentUi::Image {
                                    width,
                                    height,
                                    png_bytes: bytes,
                                    pdf_page,
                                    pdf_page_count,
                                } },
                            );
                        }
                        Err(e) => {
                            let raw_msg = friendly_error(&e);
                            let msg = if matches!(e, Error::Unsupported)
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
                        Ok(None) => {}
                    }
                }
                Ok(WorkerCmd::NewFolder {
                    pane,
                    parent_dir,
                    name,
                }) => {
                    let mut candidate = parent_dir.join(&name);
                    let mut idx = 1u32;
                    while candidate.exists() {
                        candidate = parent_dir.join(format!("{name} ({idx})"));
                        idx += 1;
                    }
                    let final_name = candidate
                        .file_name()
                        .map(|n| n.to_os_string())
                        .unwrap_or_else(|| OsString::from(&name));
                    let created_ok = if let Ok(r) = browser.resolve_location(Locator::Path(parent_dir.clone()))
                        && let Ok(Some(folder)) = r.wait(Duration::from_secs(3))
                        && let Ok(batch) = browser.file_batch(
                            vec![FileAction::NewDirectory {
                                folder,
                                name: final_name,
                            }],
                            Collision::KeepBoth,
                        )
                    {
                        let _ = batch.request.wait(Duration::from_secs(5));
                        true
                    } else {
                        std::fs::create_dir(&candidate).is_ok()
                    };
                    if created_ok {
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
                    if std::fs::write(&candidate, &initial_content).is_ok() {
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
                    let verb = if is_move { "移动" } else { "复制" };
                    if sources.is_empty() {
                        emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败：未找到有效的源项目")));
                        continue;
                    }
                    let dest_drive = crate::engine_worker::extract_drive_letter(&dest_dir);
                    let all_same_vol = dest_drive.is_some()
                        && sources
                            .iter()
                            .all(|s| crate::engine_worker::extract_drive_letter(s) == dest_drive);

                    // Policy C: Same-volume Move is an instant pure rename -> zero progress window, instant toast + undo!
                    if is_move && all_same_vol {
                        let r = match browser.resolve_location(Locator::Path(dest_dir)) {
                            Ok(r) => r,
                            Err(e) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败：无法解析目标目录（{}）", friendly_error(&e))));
                                continue;
                            }
                        };
                        let dest_loc = match r.wait(Duration::from_secs(3)) {
                            Ok(Some(loc)) => loc,
                            Ok(None) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败：目标目录解析超时")));
                                continue;
                            }
                            Err(e) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败：目标目录不可用（{}）", friendly_error(&e))));
                                continue;
                            }
                        };
                        let mut actions = Vec::new();
                        for sp in sources {
                            let Some(name) = sp.file_name().map(|n| n.to_os_string()) else {
                                continue;
                            };
                            if let Ok(tr) = browser.resolve_file_target(sp)
                                && let Ok(Some(target)) = tr.wait(Duration::from_secs(2))
                            {
                                actions.push(FileAction::Move {
                                    source: target,
                                    folder: dest_loc.clone(),
                                    name,
                                });
                            }
                        }
                        if actions.is_empty() {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败：未找到有效的源项目")));
                            continue;
                        }
                        let batch = match browser.file_batch_with_journal(actions, collision, undo_journal_path()) {
                            Ok(b) => b,
                            Err(e) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{verb}失败：{}", friendly_error(&e))));
                                continue;
                            }
                        };
                        let total = batch.total as u64;
                        match batch.request.wait(Duration::from_secs(15)) {
                            Ok(Some(results)) => {
                                let (done_cnt, skipped_cnt, failed_cnt, first_err) = summarize_batch_results(&results);
                                let mut saved_any_undo = false;
                                for res in results {
                                    if let ItemResult::Done { undo, .. } = res
                                        && let Some(u) = undo
                                        && let Ok(ur) = browser.save_undo(undo_journal_path(), u)
                                    {
                                        let _ = ur.wait(Duration::from_secs(2));
                                        saved_any_undo = true;
                                    }
                                }
                                let final_title = if failed_cnt == 0 && skipped_cnt == 0 {
                                    format!("移动完成（{done_cnt}/{total}）")
                                } else if done_cnt > 0 {
                                    format!("移动部分完成：成功 {done_cnt}，跳过 {skipped_cnt}，失败 {failed_cnt}")
                                } else {
                                    format!("移动失败（共 {failed_cnt} 项）")
                                };
                                emit(
                                    &events,
                                    hwnd_raw,
                                    WorkerEvent::BatchProgress(BatchProgressUi {
                                        title: final_title.clone(),
                                        done: done_cnt as u64,
                                        total,
                                        finished: true,
                                        can_undo: saved_any_undo,
                                        show_window: false,
                                        ..BatchProgressUi::default()
                                    }),
                                );
                                if failed_cnt > 0 {
                                    let detail = first_err.unwrap_or_else(|| "请检查权限或目标状态".to_string());
                                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("{final_title}：{detail}")));
                                }
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                            }
                            Ok(None) | Err(_) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast("同卷移动失败，请刷新目录确认状态".to_string()));
                            }
                        }
                        continue;
                    }

                    // Policy A + C + D: Cross-volume Move OR Copy runs on a decoupled background thread
                    let ev_tx = Arc::clone(&events);
                    let at_tx = Arc::clone(&active_transfers);
                    let cf_tx = Arc::clone(&cancel_transfer_flag);
                    let pf_tx = Arc::clone(&pause_transfer_flag);
                    let ta_tx = Arc::clone(&transfer_agg);
                    let is_cross_vol = !all_same_vol;
                    spawn_decoupled_transfer(
                        sources,
                        dest_dir,
                        is_move,
                        is_cross_vol,
                        collision,
                        ev_tx,
                        hwnd_raw,
                        at_tx,
                        cf_tx,
                        pf_tx,
                        ta_tx,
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
                Ok(WorkerCmd::DeletePermanent { targets }) => {
                    let mut actions = Vec::new();
                    for tp in targets {
                        if let Ok(tr) = browser.resolve_file_target(tp)
                            && let Ok(Some(target)) = tr.wait(Duration::from_secs(2))
                        {
                            actions.push(FileAction::DeletePermanently(target));
                        }
                    }
                    if !actions.is_empty()
                        && let Ok(batch) = browser.file_batch(actions, Collision::KeepBoth)
                    {
                        match batch.request.wait(Duration::from_secs(15)) {
                            Ok(Some(results)) => {
                                let (done_cnt, _, failed_cnt, first_err) = summarize_batch_results(&results);
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                                if failed_cnt == 0 && done_cnt > 0 {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("已永久删除 {done_cnt} 个项目")));
                                } else {
                                    let err = first_err.unwrap_or_else(|| "部分项目未能删除".to_string());
                                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("永久删除失败（成功 {done_cnt}，失败 {failed_cnt}）：{err}")));
                                }
                            }
                            Ok(None) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast("永久删除超时，请刷新确认".to_string()));
                            }
                            Err(e) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(format!("永久删除失败：{}", friendly_error(&e))));
                            }
                        }
                    }
                }
                Ok(WorkerCmd::Recycle { targets }) => {
                    let mut actions = Vec::new();
                    for sp in targets {
                        if let Ok(tr) = browser.resolve_file_target(sp)
                            && let Ok(Some(target)) = tr.wait(Duration::from_secs(2))
                        {
                            actions.push(FileAction::Recycle(target));
                        }
                    }
                    if !actions.is_empty()
                        && let Ok(batch) = browser.file_batch(actions, Collision::Fail)
                    {
                        match batch.request.wait(Duration::from_secs(15)) {
                            Ok(Some(results)) => {
                                let (done_cnt, _, failed_cnt, first_err) = summarize_batch_results(&results);
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                                if failed_cnt == 0 && done_cnt > 0 {
                                    emit(&events, hwnd_raw, WorkerEvent::UndoSummary(Some("移至回收站".to_string())));
                                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("已将 {done_cnt} 个项目移至回收站")));
                                } else {
                                    let err = first_err.unwrap_or_else(|| "部分项目未能移至回收站".to_string());
                                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("移至回收站失败（成功 {done_cnt}，失败 {failed_cnt}）：{err}")));
                                }
                            }
                            Ok(None) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast("移至回收站超时，请刷新确认".to_string()));
                            }
                            Err(e) => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast(format!("移至回收站失败：{}", friendly_error(&e))));
                            }
                        }
                    }
                }
                Ok(WorkerCmd::ZipCreate { sources, dest_zip }) => {
                    match browser.zip_create(dest_zip, sources).and_then(|r| r.wait(Duration::from_secs(30))) {
                        Ok(Some(cnt)) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::Toast(format!("压缩完成（共 {cnt} 项）")),
                            );
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                        }
                        Ok(None) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("压缩超时或已取消".to_string()));
                        }
                        Err(e) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(format!("压缩失败：{}", friendly_error(&e))));
                        }
                    }
                }
                Ok(WorkerCmd::ZipExtract { archive, dest_dir }) => {
                    match browser.zip_extract(archive, dest_dir, 512 * 1024 * 1024).and_then(|r| r.wait(Duration::from_secs(30))) {
                        Ok(Some(cnt)) => {
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::Toast(format!("解压完成（共 {cnt} 项）")),
                            );
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                        }
                        Ok(None) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("解压超时或已取消".to_string()));
                        }
                        Err(e) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(format!("解压失败：{}", friendly_error(&e))));
                        }
                    }
                }
                Ok(WorkerCmd::CopyClipboard { paths }) => {
                    let locs: Vec<ShellLocation> = paths.into_iter().map(ShellLocation::Path).collect();
                    if file_engine::interop::copy_to_clipboard(&locs).is_ok() {
                        emit(&events, hwnd_raw, WorkerEvent::Toast("已复制到剪贴板".to_string()));
                    }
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
                    if let Ok(tr) = browser.resolve_file_target(path.clone())
                        && let Ok(Some(target)) = tr.wait(Duration::from_secs(2))
                    {
                        if let Ok(batch) = browser.file_batch(
                            vec![FileAction::Rename {
                                source: target,
                                name: OsString::from(trimmed),
                            }],
                            Collision::KeepBoth,
                        ) {
                            match batch.request.wait(Duration::from_secs(10)) {
                                Ok(Some(results)) => {
                                    let (done_cnt, _, failed_cnt, first_err) = summarize_batch_results(&results);
                                    if failed_cnt == 0 && done_cnt > 0 {
                                        emit(&events, hwnd_raw, WorkerEvent::UndoSummary(Some(format!("重命名 {old_name}"))));
                                        if let Some(parent_dir) = path.parent() {
                                            let p_str = parent_dir.to_string_lossy().into_owned();
                                            let sel_str = parent_dir.join(trimmed).to_string_lossy().into_owned();
                                            let tid = pane_tab_ids.get(&pane).copied().unwrap_or(0);
                                            load_pane(
                                                tid,
                                                0,
                                                pane,
                                                &p_str,
                                                Some(sel_str),
                                                include_hidden,
                                                include_system,
                                                &browser,
                                                &mut pane_locs,
                                                &mut pane_tab_ids,
                                                &mut pane_watches,
                                                &mut next_req_id,
                                                &events,
                                            );
                                        } else {
                                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(pane));
                                        }
                                        emit(&events, hwnd_raw, WorkerEvent::Toast(format!("已重命名为 {trimmed}")));
                                    } else {
                                        let err = first_err.unwrap_or_else(|| "文件名无效或目标已存在".to_string());
                                        emit(&events, hwnd_raw, WorkerEvent::Toast(format!("重命名失败：{err}")));
                                    }
                                }
                                Ok(None) => {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast("重命名超时，请刷新确认".to_string()));
                                }
                                Err(e) => {
                                    emit(&events, hwnd_raw, WorkerEvent::Toast(format!("重命名失败：{}", friendly_error(&e))));
                                }
                            }
                        }
                    }
                }
                Ok(WorkerCmd::OpenSystemTool { tool }) => {
                    use windows::core::{w, HSTRING};
                    use windows::Win32::UI::Shell::ShellExecuteW;
                    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                    unsafe {
                        match tool {
                            "folder_options" => {
                                let _ = ShellExecuteW(None, w!("open"), w!("control.exe"), w!("folders"), None, SW_SHOWNORMAL);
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
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    w!("rundll32.exe"),
                                    w!("shell32.dll,SHHelpShortcuts_RunDLL AddNetPlace"),
                                    None,
                                    SW_SHOWNORMAL,
                                );
                            }
                            "media_server" => {
                                let arg = HSTRING::from("ms-settings:network");
                                let _ = ShellExecuteW(None, w!("open"), &arg, None, None, SW_SHOWNORMAL);
                            }
                            _ => {}
                        }
                    }
                }
                Ok(WorkerCmd::ShowProperties { path, owner_hwnd, page }) => {
                    if let Some(tab_name) = page {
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
                            let child_summary = if path.is_dir() {
                                let mut fc = 0usize;
                                let mut dc = 0usize;
                                if let Ok(rd) = std::fs::read_dir(&path) {
                                    for e in rd.take(5000).flatten() {
                                        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                                            dc += 1;
                                        } else {
                                            fc += 1;
                                        }
                                    }
                                }
                                Some(format!("{dc} 个文件夹，{fc} 个文件"))
                            } else {
                                None
                            };
                            emit(&ev_c, hw, WorkerEvent::PropertiesAclLoaded { path, acl_lines: out_lines, owner_name, child_summary });
                        });
                }
                Ok(WorkerCmd::UndoLast) => {
                    let j = undo_journal_path();
                    let next_id = if let Ok(r) = browser.undo_history(j.clone(), 64)
                        && let Ok(Some(list)) = r.wait(Duration::from_secs(3))
                    {
                        let flags: Vec<(i64, bool)> = list
                            .iter()
                            .map(|(id, st)| (*id, *st == UndoState::Available))
                            .collect();
                        crate::engine_worker::select_latest_available_undo_id(&flags)
                    } else {
                        None
                    };
                    if let Some(id) = next_id {
                        match browser.apply_saved_undo(j, id).and_then(|ar| ar.wait(Duration::from_secs(30))) {
                            Ok(Some(ItemResult::Done { retained_source: Some(parked), .. })) => {
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                                emit(
                                    &events,
                                    hwnd_raw,
                                    WorkerEvent::Toast(format!(
                                        "已撤销跨卷移动并恢复原件；目标副本已暂存于 {}",
                                        parked.display()
                                    )),
                                );
                            }
                            Ok(Some(ItemResult::Done { .. })) => {
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                                emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                                emit(&events, hwnd_raw, WorkerEvent::Toast("已撤销最近一次文件操作".to_string()));
                            }
                            Ok(Some(ItemResult::Failed(e))) | Err(e) => {
                                let msg = if matches!(e, Error::Conflict) {
                                    "撤销冲突：原位置已被占用，请清理冲突后重试".to_string()
                                } else {
                                    format!("撤销失败：{}", friendly_error(&e))
                                };
                                emit(&events, hwnd_raw, WorkerEvent::Toast(msg));
                            }
                            _ => {
                                emit(&events, hwnd_raw, WorkerEvent::Toast("撤销超时或未执行".to_string()));
                            }
                        }
                    } else {
                        emit(&events, hwnd_raw, WorkerEvent::Toast("当前没有可撤销的操作".to_string()));
                    }
                }
                Ok(WorkerCmd::UndoById { id }) => {
                    let j = undo_journal_path();
                    match browser.apply_saved_undo(j, id).and_then(|ar| ar.wait(Duration::from_secs(30))) {
                        Ok(Some(ItemResult::Done { retained_source: Some(parked), .. })) => {
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                            emit(
                                &events,
                                hwnd_raw,
                                WorkerEvent::Toast(format!("已恢复原位置，目标副本暂存于 {}", parked.display())),
                            );
                        }
                        Ok(Some(ItemResult::Done { .. })) => {
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Left));
                            emit(&events, hwnd_raw, WorkerEvent::RefreshPane(PaneId::Right));
                            emit(&events, hwnd_raw, WorkerEvent::Toast("已撤销选定记录".to_string()));
                        }
                        Ok(Some(ItemResult::Failed(e))) | Err(e) => {
                            let msg = if matches!(e, Error::Conflict) {
                                "撤销冲突：原位置已被占用，请清理冲突后重试".to_string()
                            } else {
                                format!("撤销失败：{}", friendly_error(&e))
                            };
                            emit(&events, hwnd_raw, WorkerEvent::Toast(msg));
                        }
                        _ => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("撤销超时或未执行".to_string()));
                        }
                    }
                }
                Ok(WorkerCmd::ListCrossVolumeBackups) => {
                    let j = undo_journal_path();
                    let mut out = Vec::new();
                    if let Ok(req) = browser.cross_volume_recovery_history(j.clone(), 32)
                        && let Ok(Some(list)) = req.wait(Duration::from_secs(5))
                    {
                        for rec in list {
                            let st_ui = match rec.state {
                                CrossVolumeState::Available => CrossVolumeBackupStateUi::Available,
                                CrossVolumeState::Restored => CrossVolumeBackupStateUi::Restored,
                                CrossVolumeState::Discarded => CrossVolumeBackupStateUi::Discarded,
                                CrossVolumeState::NeedsInspection => CrossVolumeBackupStateUi::NeedsInspection,
                            };
                            let backup_path = crate::engine_worker::format_cross_volume_backup_path(
                                rec.state == CrossVolumeState::Restored,
                                rec.state == CrossVolumeState::NeedsInspection,
                                &rec.source_backup,
                                &rec.destination_backup,
                            );
                            let (files, logical_bytes) = if matches!(
                                rec.state,
                                CrossVolumeState::Available | CrossVolumeState::Restored
                            ) {
                                if let Ok(sr) = browser.cross_volume_backup_space(j.clone(), rec.id)
                                    && let Ok(Some(sp)) = sr.wait(Duration::from_secs(5))
                                {
                                    (Some(sp.files), Some(sp.logical_bytes))
                                } else {
                                    (None, None)
                                }
                            } else {
                                (None, None)
                            };
                            out.push(CrossVolumeBackupUi {
                                id: rec.id,
                                state: st_ui,
                                original: rec.original.to_string_lossy().into_owned(),
                                destination: rec.destination.to_string_lossy().into_owned(),
                                backup_path,
                                files,
                                logical_bytes,
                            });
                        }
                    }
                    emit(&events, hwnd_raw, WorkerEvent::CrossVolumeBackupsLoaded(out));
                }
                Ok(WorkerCmd::DiscardCrossVolumeBackup { id, confirmed_state }) => {
                    let j = undo_journal_path();
                    let eng_state = match confirmed_state {
                        CrossVolumeBackupStateUi::Available => CrossVolumeState::Available,
                        CrossVolumeBackupStateUi::Restored => CrossVolumeState::Restored,
                        CrossVolumeBackupStateUi::Discarded => CrossVolumeState::Discarded,
                        CrossVolumeBackupStateUi::NeedsInspection => CrossVolumeState::NeedsInspection,
                    };
                    match browser
                        .discard_cross_volume_backup(j, id, eng_state)
                        .and_then(|r| r.wait(Duration::from_secs(30)))
                    {
                        Ok(Some(())) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("已确认清理选中的跨卷备份副本".to_string()));
                        }
                        Ok(None) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast("清理备份超时，请刷新核对状态".to_string()));
                        }
                        Err(e) => {
                            emit(&events, hwnd_raw, WorkerEvent::Toast(format!("清理备份失败：{}", friendly_error(&e))));
                        }
                    }
                }
                Ok(WorkerCmd::CloseTab { tab_id }) => {
                    for p in [PaneId::Left, PaneId::Right] {
                        if let Some(w) = pane_watches.remove(&(tab_id, p)) {
                            w.cancel();
                        }
                        pane_locs.remove(&(tab_id, p));
                    }
                }
                Ok(WorkerCmd::EmptyRecycleBin { owner_hwnd, root }) => {
                    let ev_c = Arc::clone(&events);
                    let hw = hwnd_raw;
                    let _ = std::thread::Builder::new()
                        .name("luma-empty-recycle".into())
                        .spawn(move || {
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

                    if newly_ready && !active_searches.is_empty() {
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
                            let target_drive = within_dir
                                .as_deref()
                                .and_then(crate::engine_worker::extract_drive_letter);
                            let (rows, warming_hint) = run_mft_and_walk_search(
                                &mft_engines,
                                &pending_index_drives,
                                &q_trimmed,
                                within_dir.as_deref(),
                                target_drive,
                                &mut next_req_id,
                            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
        assert_eq!(extract_drive_letter(Path::new("F:\\PC\\key-shell")), Some('F'));
        assert_eq!(extract_drive_letter(Path::new("c:\\Windows")), Some('C'));
        assert_eq!(extract_drive_letter(Path::new("shell:MyComputerFolder")), None);
        assert_eq!(extract_drive_letter(Path::new("shell:RecycleBinFolder")), None);
        assert_eq!(extract_drive_letter(Path::new("\\server\\share")), None);
    }

    #[test]
    fn undo_selection_skips_completed_and_needs_inspection_shows_both_volumes() {
        assert_eq!(
            select_latest_available_undo_id(&[(9, false), (8, false), (7, true), (6, true)]),
            Some(7)
        );
        assert_eq!(select_latest_available_undo_id(&[(9, false), (8, false)]), None);

        let src = Path::new("C:\\src_bak");
        let dst = Path::new("F:\\dst_bak");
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
}
