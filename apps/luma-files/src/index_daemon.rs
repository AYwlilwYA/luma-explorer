use serde::{Deserialize, Serialize};

pub const INDEX_PIPE_NAME: &str = r"\\.\pipe\luma-file-index-v1";
pub const DAEMON_MUTEX_NAME: &str = r"Local\LumaFileIndexDaemonV1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum DaemonRequest {
    Ping,
    Status,
    Search {
        query: String,
        #[serde(default)]
        within_dir: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
    },
    DirSize {
        path: String,
        #[serde(default)]
        max_ms: Option<u64>,
        #[serde(default)]
        max_entries: Option<u64>,
    },
    ListDir {
        path: String,
        #[serde(default)]
        include_hidden: bool,
        #[serde(default)]
        limit: Option<usize>,
    },
    Stat {
        path: String,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VolumeIndexInfo {
    pub drive: char,
    pub state: String,
    pub index_version: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DaemonSearchItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub modified_epoch: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum TextMode {
    Files,
    Folder,
    Waiting,
    Periodic,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TextHealth {
    pub revision: i64,
    pub roots: Vec<TextMode>,
    pub busy: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DaemonResponse {
    Pong {
        pid: u32,
        uptime_secs: u64,
    },
    Status {
        pid: u32,
        uptime_secs: u64,
        volumes: Vec<VolumeIndexInfo>,
        pending_drives: Vec<char>,
        #[serde(default)]
        text: Option<TextHealth>,
    },
    SearchResult {
        warming: bool,
        total: usize,
        items: Vec<DaemonSearchItem>,
    },
    DirSizeResult {
        path: String,
        total_bytes: u64,
        file_count: u64,
        dir_count: u64,
        elapsed_ms: u64,
        #[serde(default)]
        partial: bool,
        #[serde(default)]
        cached: bool,
    },
    ListDirResult {
        path: String,
        items: Vec<DaemonSearchItem>,
    },
    StatResult {
        path: String,
        exists: bool,
        is_dir: bool,
        size_bytes: u64,
        modified_epoch: i64,
        created_epoch: i64,
    },
    Ack {
        message: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    Help,
    CheckpointIdle(char),
    Request { req: DaemonRequest, json: bool },
}

pub fn cli_usage() -> &'static str {
    concat!(
        "Luma Files CLI (via resident index daemon IPC)\n",
        "Usage:\n",
        "  luma-files.exe cli status [--json]\n",
        "  luma-files.exe cli ping [--json]\n",
        "  luma-files.exe cli search <query> [--dir <path>] [--limit <n>] [--json]\n",
        "  luma-files.exe cli dir-size <path> [--json]\n",
        "  luma-files.exe cli ls <path> [--hidden] [--limit <n>] [--json]\n",
        "  luma-files.exe cli stat <path> [--json]\n",
        "  luma-files.exe cli checkpoint-idle <letter>\n",
        "  luma-files.exe cli shutdown [--json]\n",
    )
}

pub fn parse_cli_args(args: &[String]) -> Result<CliAction, String> {
    if args.is_empty() {
        return Ok(CliAction::Help);
    }
    let sub = args[0].as_str();
    if matches!(sub, "-h" | "--help" | "help") {
        return Ok(CliAction::Help);
    }
    let rest = &args[1..];
    let mut json = false;
    match sub {
        "checkpoint-idle" => match rest {
            [arg] if arg.len() == 1 && arg.as_bytes()[0].is_ascii_alphabetic() =>
                Ok(CliAction::CheckpointIdle((arg.as_bytes()[0] as char).to_ascii_uppercase())),
            _ => Err("checkpoint-idle requires a single drive letter".into()),
        },
        "ping" => {
            for a in rest {
                if a == "--json" {
                    json = true;
                }
            }
            Ok(CliAction::Request {
                req: DaemonRequest::Ping,
                json,
            })
        }
        "status" => {
            for a in rest {
                if a == "--json" {
                    json = true;
                }
            }
            Ok(CliAction::Request {
                req: DaemonRequest::Status,
                json,
            })
        }
        "shutdown" => {
            for a in rest {
                if a == "--json" {
                    json = true;
                }
            }
            Ok(CliAction::Request {
                req: DaemonRequest::Shutdown,
                json,
            })
        }
        "search" => {
            let mut query_parts: Vec<String> = Vec::new();
            let mut within_dir: Option<String> = None;
            let mut limit: Option<usize> = None;
            let mut i = 0usize;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--json" => json = true,
                    "--dir" | "-d" => {
                        i += 1;
                        if i >= rest.len() {
                            return Err("missing value for --dir".to_string());
                        }
                        within_dir = Some(rest[i].clone());
                    }
                    "--limit" | "-n" => {
                        i += 1;
                        if i >= rest.len() {
                            return Err("missing value for --limit".to_string());
                        }
                        let parsed = rest[i]
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --limit value: {}", rest[i]))?;
                        limit = Some(parsed.clamp(1, 5000));
                    }
                    "-h" | "--help" => return Ok(CliAction::Help),
                    other => query_parts.push(other.to_string()),
                }
                i += 1;
            }
            let query = query_parts.join(" ").trim().to_string();
            if query.is_empty() {
                return Err("search requires a non-empty <query>".to_string());
            }
            Ok(CliAction::Request {
                req: DaemonRequest::Search {
                    query,
                    within_dir,
                    limit,
                },
                json,
            })
        }
        "dir-size" | "dirsize" | "du" => {
            let mut path: Option<String> = None;
            for a in rest {
                if a == "--json" {
                    json = true;
                } else if matches!(a.as_str(), "-h" | "--help") {
                    return Ok(CliAction::Help);
                } else if path.is_none() {
                    path = Some(a.clone());
                }
            }
            let p = path.ok_or_else(|| "dir-size requires a <path>".to_string())?;
            Ok(CliAction::Request {
                req: DaemonRequest::DirSize { path: p, max_ms: None, max_entries: None },
                json,
            })
        }
        "ls" | "list" => {
            let mut path: Option<String> = None;
            let mut include_hidden = false;
            let mut limit: Option<usize> = None;
            let mut i = 0usize;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--json" => json = true,
                    "--hidden" | "-a" => include_hidden = true,
                    "--limit" | "-n" => {
                        i += 1;
                        if i >= rest.len() {
                            return Err("missing value for --limit".to_string());
                        }
                        let parsed = rest[i]
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --limit value: {}", rest[i]))?;
                        limit = Some(parsed.clamp(1, 10000));
                    }
                    "-h" | "--help" => return Ok(CliAction::Help),
                    other => {
                        if path.is_none() {
                            path = Some(other.to_string());
                        }
                    }
                }
                i += 1;
            }
            let p = path.ok_or_else(|| "ls requires a <path>".to_string())?;
            Ok(CliAction::Request {
                req: DaemonRequest::ListDir {
                    path: p,
                    include_hidden,
                    limit,
                },
                json,
            })
        }
        "stat" => {
            let mut path: Option<String> = None;
            for a in rest {
                if a == "--json" {
                    json = true;
                } else if matches!(a.as_str(), "-h" | "--help") {
                    return Ok(CliAction::Help);
                } else if path.is_none() {
                    path = Some(a.clone());
                }
            }
            let p = path.ok_or_else(|| "stat requires a <path>".to_string())?;
            Ok(CliAction::Request {
                req: DaemonRequest::Stat { path: p },
                json,
            })
        }
        other => Err(format!("unknown cli subcommand: {other}")),
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use file_engine::{Engine, IndexState, Match, Query};
    use std::collections::{HashMap, VecDeque};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, RwLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
        OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS,
    };

    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    unsafe extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }

    #[derive(Debug, Clone)]
    struct CachedDirSize {
        sampled: Instant,
        dir_mtime: i64,
        total_bytes: u64,
        file_count: u64,
        dir_count: u64,
        partial: bool,
    }

    struct DaemonState {
        started_at: Instant,
        engines: RwLock<HashMap<char, Engine>>,
        pending_drives: Mutex<VecDeque<char>>,
        dir_size_cache: Mutex<HashMap<String, CachedDirSize>>,
        next_req_id: AtomicU64,
        shutdown: AtomicBool,
    }

    fn sys_time_epoch(st: Option<SystemTime>) -> i64 {
        st.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    fn index_state_label(s: IndexState) -> &'static str {
        match s {
            IndexState::Building => "Building",
            IndexState::CatchingUp => "CatchingUp",
            IndexState::Ready => "Ready",
            IndexState::ReadOnly => "ReadOnly",
            IndexState::Rebuilding => "Rebuilding",
            IndexState::Unsupported => "Unsupported",
            IndexState::AccessDenied => "AccessDenied",
            IndexState::Offline => "Offline",
            IndexState::JournalUnavailable => "JournalUnavailable",
            IndexState::Error => "Error",
        }
    }

    fn write_all_handle(h: HANDLE, mut buf: &[u8]) -> Result<(), String> {
        while !buf.is_empty() {
            let mut written = 0u32;
            unsafe {
                WriteFile(h, Some(buf), Some(&mut written), None)
                    .map_err(|e| format!("WriteFile failed: {e}"))?;
            }
            if written == 0 {
                return Err("WriteFile wrote 0 bytes".to_string());
            }
            buf = &buf[written as usize..];
        }
        Ok(())
    }

    fn read_line_handle(h: HANDLE, max_bytes: usize) -> Result<String, String> {
        let mut out = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let mut n = 0u32;
            let res = unsafe { ReadFile(h, Some(&mut chunk), Some(&mut n), None) };
            match res {
                Ok(()) => {
                    if n == 0 {
                        break;
                    }
                    let slice = &chunk[..n as usize];
                    if let Some(pos) = slice.iter().position(|&b| b == b'\n') {
                        out.extend_from_slice(&slice[..pos]);
                        break;
                    }
                    out.extend_from_slice(slice);
                    if out.len() >= max_bytes {
                        return Err("IPC message exceeded max size".to_string());
                    }
                }
                Err(_) => {
                    if !out.is_empty() {
                        break;
                    }
                    return Err("ReadFile failed".to_string());
                }
            }
        }
        String::from_utf8(out).map_err(|e| format!("invalid UTF-8 IPC payload: {e}"))
    }

    fn compute_dir_size_iterative(
        root: &Path,
        max_ms: Option<u64>,
        max_entries: Option<u64>,
    ) -> Result<(u64, u64, u64, bool), String> {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTR_OFFLINE: u32 = 0x0000_1000;
        const FILE_ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
        const FILE_ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
        const CLOUD_PLACEHOLDER_MASK: u32 =
            FILE_ATTR_OFFLINE | FILE_ATTR_RECALL_ON_OPEN | FILE_ATTR_RECALL_ON_DATA_ACCESS;

        if !root.exists() {
            return Err(format!("path does not exist: {}", root.display()));
        }
        let meta = std::fs::symlink_metadata(root).map_err(|e| e.to_string())?;
        if !meta.is_dir() {
            return Ok((meta.len(), 1, 0, false));
        }
        let t0 = Instant::now();
        let entry_cap = max_entries.unwrap_or(u64::MAX);
        let mut total_bytes = 0u64;
        let mut file_count = 0u64;
        let mut dir_count = 0u64;
        let mut visited = 0u64;
        let mut partial = false;
        let mut stack = vec![root.to_path_buf()];
        'walk: while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                partial = true;
                continue;
            };
            for item in rd {
                let Ok(entry) = item else { partial = true; continue };
                visited += 1;
                if visited >= entry_cap {
                    partial = true;
                    break 'walk;
                }
                if (visited & 0x3F) == 1
                    && let Some(ms) = max_ms
                    && t0.elapsed().as_millis() as u64 >= ms
                {
                    partial = true;
                    break 'walk;
                }
                let Ok(m) = entry.metadata() else {
                    partial = true;
                    continue;
                };
                let attrs = m.file_attributes();
                // Skip NTFS junctions/symlinks so recursive walk never loops infinitely.
                if (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
                    partial = true;
                    continue;
                }
                if m.is_dir() {
                    // Never descend into unhydrated cloud placeholder directories.
                    if (attrs & CLOUD_PLACEHOLDER_MASK) != 0 {
                        partial = true;
                        continue;
                    }
                    dir_count += 1;
                    stack.push(entry.path());
                } else {
                    file_count += 1;
                    total_bytes = total_bytes.saturating_add(m.len());
                }
            }
        }
        Ok((total_bytes, file_count, dir_count, partial))
    }

    fn handle_request(state: &Arc<DaemonState>, req: DaemonRequest) -> DaemonResponse {
        match req {
            DaemonRequest::Ping => DaemonResponse::Pong {
                pid: std::process::id(),
                uptime_secs: state.started_at.elapsed().as_secs(),
            },
            DaemonRequest::Status => {
                let mut volumes = Vec::new();
                if let Ok(map) = state.engines.read() {
                    let mut keys: Vec<char> = map.keys().copied().collect();
                    keys.sort_unstable();
                    for drv in keys {
                        if let Some(eng) = map.get(&drv) {
                            let st = eng.index_status();
                            volumes.push(VolumeIndexInfo {
                                drive: drv,
                                state: if st.native_error == Some(1816) { "Quota" } else if st.native_error == Some(112) { "LowSpace" } else { index_state_label(st.state) }.to_string(),
                                index_version: st.index_version,
                            });
                        }
                    }
                }
                let pending = state
                    .pending_drives
                    .lock()
                    .map(|q| q.iter().copied().collect())
                    .unwrap_or_default();
                DaemonResponse::Status {
                    pid: std::process::id(),
                    uptime_secs: state.started_at.elapsed().as_secs(),
                    volumes,
                    pending_drives: pending,
                    text: crate::fulltext::health(),
                }
            }
            DaemonRequest::Search {
                query,
                within_dir,
                limit,
            } => {
                let q_trimmed = query.trim();
                if q_trimmed.is_empty() {
                    return DaemonResponse::SearchResult {
                        warming: false,
                        total: 0,
                        items: Vec::new(),
                    };
                }
                let cap = limit.unwrap_or(200).clamp(1, 5000);
                let within_pb = within_dir
                    .as_deref()
                    .filter(|s| !s.trim().is_empty() && !s.to_ascii_lowercase().starts_with("shell:"))
                    .map(PathBuf::from);
                let target_drive = within_pb
                    .as_deref()
                    .and_then(crate::engine_worker::extract_drive_letter);

                if within_pb.is_some() && target_drive.is_none() {
                    return DaemonResponse::Error { message: "目标不属于本地索引卷".into() };
                }
                let mut covered = false;
                let mut warming = target_drive.is_none()
                    && state
                        .pending_drives
                        .lock()
                        .map(|q| !q.is_empty())
                        .unwrap_or(false);
                let mut items: Vec<DaemonSearchItem> = Vec::new();

                if let Ok(map) = state.engines.read() {
                    let mut keys: Vec<char> = map.keys().copied().collect();
                    keys.sort_unstable();
                    for drv in keys {
                        if let Some(td) = target_drive
                            && td != drv
                        {
                            continue;
                        }
                        let Some(eng) = map.get(&drv) else {
                            continue;
                        };
                        let st = eng.index_status();
                        if matches!(st.state, IndexState::Building | IndexState::Rebuilding) {
                            warming = true;
                            continue;
                        }
                        if matches!(st.state, IndexState::CatchingUp) {
                            warming = true;
                        }
                        let rid = state.next_req_id.fetch_add(1, Ordering::Relaxed);
                        let per_vol_cap = cap.min(1000);
                        let mut q = Query::by_name(rid, q_trimmed.to_string(), Match::Contains, per_vol_cap);
                        q.filter.within = crate::engine_worker::volume_relative_scope(within_pb.as_deref());
                        if let Ok(task) = eng.search(q)
                            && let Ok(Some(out)) = task.wait(Duration::from_millis(800))
                            && let Some(page) = out.page
                        {
                            let root = PathBuf::from(format!("{drv}:\\"));
                            covered = true;
                            for it in page.items {
                                let full_path = root.join(&it.relative_path);
                                if let Some(ref within) = within_pb
                                    && !crate::engine_worker::path_starts_with_ci(&full_path, within)
                                {
                                    continue;
                                }
                                let meta = std::fs::metadata(&full_path).ok();
                                let sz = if it.is_directory {
                                    None
                                } else {
                                    meta.as_ref().map(|m| m.len())
                                };
                                let mod_ep = sys_time_epoch(meta.as_ref().and_then(|m| m.modified().ok()));
                                items.push(DaemonSearchItem {
                                    path: full_path.to_string_lossy().into_owned(),
                                    name: it.display_name,
                                    is_dir: it.is_directory,
                                    size_bytes: sz,
                                    modified_epoch: mod_ep,
                                });
                                if items.len() >= cap {
                                    break;
                                }
                            }
                        }
                        if items.len() >= cap {
                            break;
                        }
                    }
                }
                if !covered {
                    return DaemonResponse::Error { message: "索引尚不可用或查询超时".into() };
                }
                let total = items.len();
                DaemonResponse::SearchResult {
                    warming,
                    total,
                    items,
                }
            }
            DaemonRequest::DirSize {
                path,
                max_ms,
                max_entries,
            } => {
                let t0 = Instant::now();
                let root = Path::new(&path);
                let dir_mtime = std::fs::symlink_metadata(root)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|st| sys_time_epoch(Some(st)))
                    .unwrap_or(0);
                let want_exact = max_ms.is_none() && max_entries.is_none();
                let cache_key = crate::state::normalize_path_key(&path);
                if let Ok(cache) = state.dir_size_cache.lock()
                    && let Some(hit) = cache.get(&cache_key)
                    && !want_exact && hit.sampled.elapsed() < Duration::from_secs(3)
                    && hit.dir_mtime == dir_mtime
                    && !hit.partial
                {
                    return DaemonResponse::DirSizeResult {
                        path,
                        total_bytes: hit.total_bytes,
                        file_count: hit.file_count,
                        dir_count: hit.dir_count,
                        elapsed_ms: 0,
                        partial: hit.partial,
                        cached: true,
                    };
                }
                match compute_dir_size_iterative(root, max_ms, max_entries) {
                    Ok((total_bytes, file_count, dir_count, partial)) => {
                        if let Ok(mut cache) = state.dir_size_cache.lock() {
                            if cache.len() >= 4096 {
                                cache.clear();
                            }
                            cache.insert(
                                cache_key,
                                CachedDirSize {
                                    sampled: Instant::now(),
                                    dir_mtime,
                                    total_bytes,
                                    file_count,
                                    dir_count,
                                    partial,
                                },
                            );
                        }
                        DaemonResponse::DirSizeResult {
                            path,
                            total_bytes,
                            file_count,
                            dir_count,
                            elapsed_ms: t0.elapsed().as_millis() as u64,
                            partial,
                            cached: false,
                        }
                    }
                    Err(e) => DaemonResponse::Error { message: e },
                }
            }
            DaemonRequest::ListDir {
                path,
                include_hidden,
                limit,
            } => {
                use std::os::windows::fs::MetadataExt;
                let cap = limit.unwrap_or(500).clamp(1, 10000);
                match std::fs::read_dir(&path) {
                    Ok(rd) => {
                        let mut items = Vec::new();
                        for entry in rd.flatten() {
                            let Ok(meta) = entry.metadata() else {
                                continue;
                            };
                            if !include_hidden && (meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0) != 0 {
                                continue;
                            }
                            let is_dir = meta.is_dir();
                            items.push(DaemonSearchItem {
                                path: entry.path().to_string_lossy().into_owned(),
                                name: entry.file_name().to_string_lossy().into_owned(),
                                is_dir,
                                size_bytes: if is_dir { None } else { Some(meta.len()) },
                                modified_epoch: sys_time_epoch(meta.modified().ok()),
                            });
                            if items.len() >= cap {
                                break;
                            }
                        }
                        DaemonResponse::ListDirResult { path, items }
                    }
                    Err(e) => DaemonResponse::Error {
                        message: format!("read_dir failed: {e}"),
                    },
                }
            }
            DaemonRequest::Stat { path } => {
                let p = Path::new(&path);
                match std::fs::metadata(p) {
                    Ok(m) => DaemonResponse::StatResult {
                        path,
                        exists: true,
                        is_dir: m.is_dir(),
                        size_bytes: if m.is_dir() { 0 } else { m.len() },
                        modified_epoch: sys_time_epoch(m.modified().ok()),
                        created_epoch: sys_time_epoch(m.created().ok()),
                    },
                    Err(_) => DaemonResponse::StatResult {
                        path,
                        exists: false,
                        is_dir: false,
                        size_bytes: 0,
                        modified_epoch: 0,
                        created_epoch: 0,
                    },
                }
            }
            DaemonRequest::Shutdown => {
                state.shutdown.store(true, Ordering::SeqCst);
                DaemonResponse::Ack {
                    message: "daemon shutting down".to_string(),
                }
            }
        }
    }

    fn start_index_coordinator(state: Arc<DaemonState>) {
        std::thread::Builder::new()
            .name("luma-index-coordinator".into())
            .spawn(move || {
                let mut missing = Vec::new();
                let mut last_idle = None::<Instant>;
                loop {
                    if state.shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    // Discover fixed non-cloud NTFS volumes
                    let fixed_drives = crate::engine_worker::fixed_drive_letters();

                    // 两轮均未发现时释放旧卷的写锁，避免盘符重用后沿用旧任务。
                    if !fixed_drives.is_empty() {
                        if let Ok(mut engines) = state.engines.write() {
                            engines.retain(|drv, _| fixed_drives.contains(drv) || !missing.contains(drv));
                            missing = engines.keys().filter(|d| !fixed_drives.contains(d)).copied().collect();
                        }
                        if let Ok(mut pending) = state.pending_drives.lock() {
                            pending.retain(|drv| fixed_drives.contains(drv));
                        }
                    }

                    // Check if any volume is currently doing a cold build
                    let mut any_cold_building = state
                        .engines
                        .read()
                        .map(|m| {
                            m.values().any(|eng| {
                                matches!(
                                    eng.index_status().state,
                                    IndexState::Building | IndexState::Rebuilding
                                )
                            })
                        })
                        .unwrap_or(false);

                    for &drv in &fixed_drives {
                        let already = state
                            .engines
                            .read()
                            .map(|m| m.contains_key(&drv))
                            .unwrap_or(false);
                        if already {
                            continue;
                        }
                        let dbp = crate::engine_worker::mft_db_path(drv);
                        if dbp.exists() || !any_cold_building {
                            if let Ok(eng) = Engine::start(drv, dbp) {
                                if matches!(
                                    eng.index_status().state,
                                    IndexState::Building | IndexState::Rebuilding
                                ) {
                                    any_cold_building = true;
                                }
                                if let Ok(mut w) = state.engines.write() {
                                    w.insert(drv, eng);
                                }
                                if let Ok(mut q) = state.pending_drives.lock() {
                                    q.retain(|&c| c != drv);
                                }
                            }
                        } else if let Ok(mut q) = state.pending_drives.lock()
                            && !q.contains(&drv)
                        {
                            q.push_back(drv);
                        }
                    }

                    // Advance next pending cold-build drive once previous finishes
                    if !any_cold_building {
                        let next_drv = state
                            .pending_drives
                            .lock()
                            .ok()
                            .and_then(|mut q| q.pop_front());
                        if let Some(drv) = next_drv {
                            let already = state
                                .engines
                                .read()
                                .map(|m| m.contains_key(&drv))
                                .unwrap_or(false);
                            if !already
                                && let Ok(eng) = Engine::start(drv, crate::engine_worker::mft_db_path(drv))
                                && let Ok(mut w) = state.engines.write()
                            {
                                w.insert(drv, eng);
                            }
                        }
                    }

                    if !any_cold_building && last_idle.is_none_or(|t| t.elapsed() >= Duration::from_secs(300)) {
                        last_idle = Some(Instant::now());
                        let usage = crate::index_storage::Storage::read();
                        let pressured = usage.total().db >= file_engine::VOLUME_INDEX_LIMIT * 95 / 100;
                        for drive in 'A'..='Z' {
                            if state.shutdown.load(Ordering::Relaxed) { break; }
                            if fixed_drives.contains(&drive) { continue; }
                            let path = crate::engine_worker::mft_db_path(drive);
                            if Engine::checkpoint_idle(&path).is_err() {
                                tracing::debug!(target: "luma_files::index", %drive, "idle checkpoint deferred");
                            } else if !usage.incomplete && !fixed_drives.is_empty() && path.is_file()
                                && Engine::retire_inactive_index(&path, pressured).is_err() {
                                tracing::debug!(target: "luma_files::index", %drive, "inactive volume retained");
                            }
                        }
                    }

                    for _ in 0..30 {
                        if state.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            })
            .ok();
    }

    pub fn run_daemon() {
        let mutex_name = HSTRING::from(DAEMON_MUTEX_NAME);
        let mutex_handle = unsafe { CreateMutexW(None, false, &mutex_name) };
        let Ok(mh) = mutex_handle else {
            return;
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(mh);
            }
            return;
        }
        // Keep background daemon polite to foreground UI/games
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        }

        let state = empty_daemon();
        start_index_coordinator(Arc::clone(&state));
        let stop=Arc::clone(&state);
        let _=std::thread::Builder::new().name("luma-fulltext".into()).spawn(move||{
            crate::fulltext::maintain(|| stop.shutdown.load(Ordering::Relaxed));
        });

        serve(state, INDEX_PIPE_NAME.to_owned());
        unsafe { let _ = CloseHandle(mh); }
    }

    fn empty_daemon() -> Arc<DaemonState> {
        Arc::new(DaemonState {
            started_at: Instant::now(),
            engines: RwLock::new(HashMap::new()),
            pending_drives: Mutex::new(VecDeque::new()),
            dir_size_cache: Mutex::new(HashMap::new()),
            next_req_id: AtomicU64::new(1),
            shutdown: AtomicBool::new(false),
        })
    }

    fn serve(state: Arc<DaemonState>, name: String) {
        // 阻塞接入只在监听线程发生。主线程等回复写完，不依赖下一个客户端唤醒。
        let (done, ack) = std::sync::mpsc::channel();
        let listener = Arc::clone(&state);
        let accept = std::thread::Builder::new().name("luma-index-accept".into())
            .spawn(move || accept_loop(listener, done, &name));
        if accept.is_ok() {
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = ack.recv_timeout(Duration::from_millis(100)) {
                if state.shutdown.load(Ordering::Acquire) {
                    let _ = ack.recv_timeout(Duration::from_millis(500));
                    break;
                }
            }
        }
        if let Ok(mut writers) = state.engines.write() { writers.clear(); }
        tracing::debug!(target:"luma_files::index", "index daemon stopped");
    }

    fn accept_loop(state: Arc<DaemonState>, done: std::sync::mpsc::Sender<()>, name: &str) {
        let pipe_w = HSTRING::from(name);
        loop {
            if state.shutdown.load(Ordering::SeqCst) {
                break;
            }
            let pipe = unsafe {
                CreateNamedPipeW(
                    &pipe_w,
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    65536,
                    65536,
                    0,
                    None,
                )
            };
            if pipe == INVALID_HANDLE_VALUE {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
                Ok(()) => true,
                Err(_) => unsafe { GetLastError() == ERROR_PIPE_CONNECTED },
            };
            if !connected {
                unsafe {
                    let _ = CloseHandle(pipe);
                }
                continue;
            }
            let ack = done.clone();
            let st = Arc::clone(&state);
            let pipe_raw = pipe.0 as usize;
            std::thread::spawn(move || {
                let h = HANDLE(pipe_raw as *mut std::ffi::c_void);
                let resp = match read_line_handle(h, 1024 * 1024) {
                    Ok(line) => match serde_json::from_str::<DaemonRequest>(line.trim()) {
                        Ok(req) => handle_request(&st, req),
                        Err(e) => DaemonResponse::Error {
                            message: format!("invalid JSON request: {e}"),
                        },
                    },
                    Err(e) => DaemonResponse::Error { message: e },
                };
                let stopping = matches!(&resp, DaemonResponse::Ack { .. }) && st.shutdown.load(Ordering::Acquire);
                if let Ok(mut out) = serde_json::to_string(&resp) {
                    out.push('\n');
                    let _ = write_all_handle(h, out.as_bytes());
                    unsafe {
                        let _ = FlushFileBuffers(h);
                    }
                }
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                    let _ = CloseHandle(h);
                }
                if stopping { let _ = ack.send(()); }
            });
        }

    }

    type Reply = Result<DaemonResponse, String>;
    type PipeJob = (DaemonRequest, Instant, std::sync::mpsc::SyncSender<Reply>);

    // 每个调用线程共用一个有限队列，阻塞的管道不会拖住后续导航。
    pub fn send_request(req: &DaemonRequest, timeout_ms: u32) -> Reply {
        thread_local! {
            static PIPE: std::sync::mpsc::SyncSender<PipeJob> = {
                let (tx, rx) = std::sync::mpsc::sync_channel::<PipeJob>(1);
                let _ = std::thread::Builder::new().name("luma-pipe-io".into()).spawn(move || {
                    while let Ok((request, deadline, reply)) = rx.recv() {
                        if Instant::now() < deadline {
                            let _ = reply.send(pipe_exchange(&request, deadline));
                        }
                    }
                });
                tx
            };
        }
        let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        PIPE.with(|tx| tx.try_send((req.clone(), deadline, reply)))
            .map_err(|_| "索引请求繁忙".to_string())?;
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "索引响应超时".to_string())?
    }

    fn pipe_exchange(req: &DaemonRequest, deadline: Instant) -> Reply {
        pipe_exchange_at(req, deadline, INDEX_PIPE_NAME)
    }

    #[test]
    fn idle_shutdown_one_request() {
        let name = format!(r"\\.\pipe\luma-idle-test-{}", std::process::id());
        let pipe = HSTRING::from(name.as_str());
        let (tx, rx) = std::sync::mpsc::channel();
        let server = name.clone();
        std::thread::spawn(move || {
            serve(empty_daemon(), server);
            tx.send(()).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while !unsafe { WaitNamedPipeW(&pipe, 50) }.as_bool() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let response = pipe_exchange_at(&DaemonRequest::Shutdown, deadline, &name).unwrap();
        assert!(matches!(response, DaemonResponse::Ack { .. }));
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
    }

    fn pipe_exchange_at(req: &DaemonRequest, deadline: Instant, name: &str) -> Reply {
        let pipe_w = HSTRING::from(name);
        let h = loop {
            let res = unsafe {
                CreateFileW(
                    &pipe_w,
                    (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    Default::default(),
                    None,
                )
            };
            match res {
                Ok(handle) if handle != INVALID_HANDLE_VALUE => break handle,
                _ => {
                    let err = unsafe { GetLastError() };
                    if Instant::now() >= deadline {
                        return Err(format!("failed to connect to index daemon pipe: {err:?}"));
                    }
                    if err == ERROR_PIPE_BUSY {
                        let rem = deadline
                            .saturating_duration_since(Instant::now())
                            .as_millis()
                            .clamp(20, 500) as u32;
                        unsafe {
                            let _ = WaitNamedPipeW(&pipe_w, rem);
                        }
                    } else {
                        return Err(format!("索引服务未连接: {err:?}"));
                    }
                }
            }
        };

        let mut payload = serde_json::to_string(req).map_err(|e| e.to_string())?;
        payload.push('\n');
        let result = write_all_handle(h, payload.as_bytes())
            .and_then(|()| read_line_handle(h, 16 * 1024 * 1024))
            .and_then(|line| {
                serde_json::from_str::<DaemonResponse>(line.trim())
                    .map_err(|e| format!("invalid daemon JSON response: {e}"))
            });
        unsafe {
            let _ = CloseHandle(h);
        }
        result
    }

    pub fn is_daemon_alive() -> bool {
        matches!(
            send_request(&DaemonRequest::Ping, 120),
            Ok(DaemonResponse::Pong { .. })
        )
    }

    pub fn ensure_daemon_running() {
        if std::env::var_os("LUMA_TRIAL_SESSION").is_some() || is_daemon_alive() {
            return;
        }
        if let Ok(exe) = std::env::current_exe() {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new(exe)
                .arg("--daemon")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }

    pub fn run_cli(args: &[String]) -> i32 {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        let action = match parse_cli_args(args) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("error: {e}\n\n{}", cli_usage());
                return 2;
            }
        };
        let (req, json) = match action {
            CliAction::CheckpointIdle(drive) => {
                match Engine::checkpoint_idle(&crate::engine_worker::mft_db_path(drive)) {
                    Ok(bytes) => { println!("checkpointed_wal_bytes={bytes}"); return 0; }
                    Err(e) => { eprintln!("checkpoint deferred: {e}"); return 1; }
                }
            }
            CliAction::Help => {
                print!("{}", cli_usage());
                return 0;
            }
            CliAction::Request { req, json } => (req, json),
        };

        if !matches!(req, DaemonRequest::Shutdown) {
            ensure_daemon_running();
        }
        let resp = match send_request(&req, 3000) {
            Ok(r) => r,
            Err(e) => {
                if json {
                    if let Ok(s) = serde_json::to_string(&DaemonResponse::Error { message: e }) {
                        println!("{s}");
                    }
                } else {
                    eprintln!("error: {e}");
                }
                return 1;
            }
        };

        if json {
            if let Ok(s) = serde_json::to_string_pretty(&resp) {
                println!("{s}");
            }
            return if matches!(resp, DaemonResponse::Error { .. }) {
                1
            } else {
                0
            };
        }

        match resp {
            DaemonResponse::Pong { pid, uptime_secs } => {
                println!("pong (pid={pid}, uptime={uptime_secs}s)");
                0
            }
            DaemonResponse::Status {
                pid,
                uptime_secs,
                volumes,
                pending_drives,
                ..
            } => {
                println!("luma-index-daemon pid={pid} uptime={uptime_secs}s");
                for v in volumes {
                    println!(
                        "  {}:\\  state={}  version={}",
                        v.drive,
                        v.state,
                        v.index_version
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "-".to_string())
                    );
                }
                if !pending_drives.is_empty() {
                    println!("  pending: {:?}", pending_drives);
                }
                0
            }
            DaemonResponse::SearchResult {
                warming,
                total,
                items,
            } => {
                if warming {
                    eprintln!("[index warming up; results may still be updating]");
                }
                for it in &items {
                    println!("{}", it.path);
                }
                eprintln!("({total} items)");
                0
            }
            DaemonResponse::DirSizeResult {
                path,
                total_bytes,
                file_count,
                dir_count,
                elapsed_ms,
                partial,
                cached,
            } => {
                let _ = (partial, cached);
                println!(
                    "{path}: {total_bytes} bytes ({file_count} files, {dir_count} dirs, {elapsed_ms} ms)"
                );
                0
            }
            DaemonResponse::ListDirResult { items, .. } => {
                for it in items {
                    let kind = if it.is_dir { "DIR " } else { "FILE" };
                    println!("{kind}\t{}\t{}", it.size_bytes.unwrap_or(0), it.name);
                }
                0
            }
            DaemonResponse::StatResult {
                path,
                exists,
                is_dir,
                size_bytes,
                modified_epoch,
                ..
            } => {
                if !exists {
                    println!("{path}: not found");
                    return 1;
                }
                let kind = if is_dir { "dir" } else { "file" };
                println!("{path}: {kind} size={size_bytes} mtime={modified_epoch}");
                0
            }
            DaemonResponse::Ack { message } => {
                println!("{message}");
                0
            }
            DaemonResponse::Error { message } => {
                eprintln!("error: {message}");
                1
            }
        }
    }
}

#[cfg(windows)]
pub use win_impl::{ensure_daemon_running, run_cli, run_daemon, send_request};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parse_search_and_flags() {
        let args: Vec<String> = vec![
            "search".into(),
            "Cargo.toml".into(),
            "--dir".into(),
            r"C:\work".into(),
            "--limit".into(),
            "50".into(),
            "--json".into(),
        ];
        let parsed = parse_cli_args(&args).expect("parse search");
        assert_eq!(
            parsed,
            CliAction::Request {
                req: DaemonRequest::Search {
                    query: "Cargo.toml".into(),
                    within_dir: Some(r"C:\work".into()),
                    limit: Some(50),
                },
                json: true,
            }
        );
    }

    #[test]
    fn cli_parse_dir_size_and_status() {
        let ds = parse_cli_args(&["dir-size".into(), r"D:\Games".into(), "--json".into()])
            .expect("parse dir-size");
        assert_eq!(
            ds,
            CliAction::Request {
                req: DaemonRequest::DirSize {
                    path: r"D:\Games".into(),
                    max_ms: None,
                    max_entries: None,
                },
                json: true,
            }
        );
        let st = parse_cli_args(&["status".into()]).expect("parse status");
        assert_eq!(
            st,
            CliAction::Request {
                req: DaemonRequest::Status,
                json: false,
            }
        );
    }

    #[test]
    fn ipc_json_roundtrip() {
        let req = DaemonRequest::Search {
            query: "test".into(),
            within_dir: Some(r"C:\".into()),
            limit: Some(100),
        };
        let s = serde_json::to_string(&req).unwrap();
        let back: DaemonRequest = serde_json::from_str(&s).unwrap();
        assert_eq!(req, back);
    }
}

#[test]
fn checkpoint_idle_only_accepts_drive_letters() {
    assert_eq!(parse_cli_args(&["checkpoint-idle".into(), "j".into()]), Ok(CliAction::CheckpointIdle('J')));
    for bad in ["", ":", "J:", "../C", "1", "数据库"] {
        assert!(parse_cli_args(&["checkpoint-idle".into(), bad.into()]).is_err());
    }
}
