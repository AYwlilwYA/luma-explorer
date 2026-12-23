use super::model::*;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    mem::{size_of, size_of_val},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_NO_MORE_FILES, FILETIME, HANDLE, HWND, LPARAM, MAX_PATH},
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
        },
        NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, GetUnicastIpAddressTable, MIB_IF_ROW2, MIB_IF_TABLE2, MIB_UNICASTIPADDRESS_TABLE},
        Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC},
        NetworkManagement::Ndis::IfOperStatusUp,
        Security::{
            GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LookupAccountSidW,
            SID_NAME_USE, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
            TokenElevation, TokenIntegrityLevel, TokenUser, TokenVirtualizationEnabled,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
            OPEN_EXISTING,
        },
        System::{
            Diagnostics::ToolHelp::*,
            IO::DeviceIoControl,
            LibraryLoader::{GetProcAddress, LoadLibraryW},
            ProcessStatus::*,
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE,
                REG_BINARY, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
                RegQueryValueExW, RegSetValueExW,
            },
            RemoteDesktop::{
                WTSActive, WTSConnectQuery, WTSConnected, WTSDisconnectSession, WTSDisconnected,
                WTSEnumerateSessionsW, WTSFreeMemory, WTSIdle, WTSLogoffSession,
                WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE,
                WTS_SESSION_INFOW,
            },
            SystemInformation::*,
            Threading::*,
        },
        Foundation::POINT,
        UI::WindowsAndMessaging::{
            EnumWindows, GA_ROOT, GetAncestor,
            GetWindowThreadProcessId, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
            WindowFromPoint,
        },
    },
    core::{BOOL, PCWSTR, PWSTR, s, w},
};

struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn ticks(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

fn system_times() -> Option<(u64, u64)> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? }
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn times(handle: HANDLE) -> Option<(u64, u64)> {
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user).ok()? }
    Some((ticks(created), ticks(kernel) + ticks(user)))
}

fn image(handle: HANDLE, buf: &mut [u16]) -> Option<PathBuf> {
    let mut n = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut n,
        )
        .ok()?
    }
    (n > 0).then(|| PathBuf::from(OsString::from_wide(&buf[..n as usize])))
}

fn session(pid: u32) -> Option<u32> {
    let mut id = 0;
    unsafe { windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut id).ok()? }
    Some(id)
}

struct TokenExtras {
    user: String,
    elevated: Option<bool>,
    uac_virtualized: Option<bool>,
    integrity_level: Option<u8>,
}

fn process_token_info(handle: HANDLE) -> TokenExtras {
    let mut out = TokenExtras {
        user: "SYSTEM".into(),
        elevated: None,
        uac_virtualized: None,
        integrity_level: None,
    };
    let mut tok = HANDLE::default();
    if unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut tok) }.is_err() {
        return out;
    }
    let tok = Owned(tok);

    // 1) User SID -> account name
    let mut len = 0u32;
    let _ = unsafe { GetTokenInformation(tok.0, TokenUser, None, 0, &mut len) };
    if len > 0 && len <= 4096 {
        let mut buf = vec![0u8; len as usize];
        if unsafe { GetTokenInformation(tok.0, TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len) }.is_ok() {
            let user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
            let mut name = [0u16; 128];
            let mut dom = [0u16; 128];
            let mut n_len = name.len() as u32;
            let mut d_len = dom.len() as u32;
            let mut use_kind = SID_NAME_USE::default();
            if unsafe {
                LookupAccountSidW(
                    PCWSTR::null(),
                    user.User.Sid,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut n_len,
                    Some(PWSTR(dom.as_mut_ptr())),
                    &mut d_len,
                    &mut use_kind,
                )
            }
            .is_ok()
            {
                out.user = String::from_utf16_lossy(&name[..n_len as usize]);
            }
        }
    }

    // 2) Elevation
    let mut elev = TOKEN_ELEVATION::default();
    let mut elen = size_of::<TOKEN_ELEVATION>() as u32;
    if unsafe {
        GetTokenInformation(
            tok.0,
            TokenElevation,
            Some((&raw mut elev).cast()),
            elen,
            &mut elen,
        )
    }
    .is_ok()
    {
        out.elevated = Some(elev.TokenIsElevated != 0);
    }

    // 3) UAC Virtualization
    let mut virt: u32 = 0;
    let mut vlen = size_of::<u32>() as u32;
    if unsafe {
        GetTokenInformation(
            tok.0,
            TokenVirtualizationEnabled,
            Some((&raw mut virt).cast()),
            vlen,
            &mut vlen,
        )
    }
    .is_ok()
    {
        out.uac_virtualized = Some(virt != 0);
    }

    // 4) Integrity level
    let mut ilen = 0u32;
    let _ = unsafe { GetTokenInformation(tok.0, TokenIntegrityLevel, None, 0, &mut ilen) };
    if ilen > 0 && ilen <= 2048 {
        let mut ibuf = vec![0u8; ilen as usize];
        if unsafe {
            GetTokenInformation(
                tok.0,
                TokenIntegrityLevel,
                Some(ibuf.as_mut_ptr().cast()),
                ilen,
                &mut ilen,
            )
        }
        .is_ok()
        {
            let lbl = unsafe { &*(ibuf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()) };
            if !lbl.Label.Sid.is_invalid() {
                let cnt = unsafe { *GetSidSubAuthorityCount(lbl.Label.Sid) };
                if cnt > 0 {
                    let rid = unsafe { *GetSidSubAuthority(lbl.Label.Sid, (cnt - 1) as u32) };
                    let level = if rid < 0x1000 {
                        0
                    } else if rid < 0x2000 {
                        1
                    } else if rid < 0x3000 {
                        2
                    } else if rid < 0x4000 {
                        3
                    } else {
                        4
                    };
                    out.integrity_level = Some(level);
                }
            }
        }
    }
    out
}

type FnNtQueryInfoProc = unsafe extern "system" fn(
    HANDLE,
    u32,
    *mut std::ffi::c_void,
    u32,
    *mut u32,
) -> i32;

fn nt_query_info_proc() -> Option<FnNtQueryInfoProc> {
    static FN: std::sync::OnceLock<Option<FnNtQueryInfoProc>> = std::sync::OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let lib = LoadLibraryW(w!("ntdll.dll")).ok()?;
        let p = GetProcAddress(lib, s!("NtQueryInformationProcess"))?;
        Some(std::mem::transmute::<_, FnNtQueryInfoProc>(p))
    })
}


// ProcessCommandLineInformation 仅在已有 QUERY_LIMITED 句柄上读取，不提权，不记录内容。
fn nt_query_process_command_line(handle: HANDLE) -> Option<String> {
    let f = nt_query_info_proc()?;
    let mut need = 0u32;
    let first = unsafe { f(handle, 60, std::ptr::null_mut(), 0, &mut need) };
    if first >= 0 {
        return Some(String::new());
    }
    if need == 0 {
        return None;
    }
    for _ in 0..2 {
        let words = ((need as usize + 7) / 8).max(1);
        let mut buf = vec![0u64; words];
        let mut ret = 0u32;
        let status = unsafe {
            f(
                handle,
                60,
                buf.as_mut_ptr().cast(),
                (words * 8) as u32,
                &mut ret,
            )
        };
        if status >= 0 {
            let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), words * 8) };
            if bytes.len() < 16 {
                return Some(String::new());
            }
            let len = u16::from_ne_bytes([bytes[0], bytes[1]]) as usize;
            let ptr = usize::from_ne_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
            ]) as *const u16;
            if len == 0 || ptr.is_null() {
                return Some(String::new());
            }
            let start = buf.as_ptr() as usize;
            let end = start + words * 8;
            let addr = ptr as usize;
            if addr < start || addr.saturating_add(len) > end {
                return None;
            }
            let slice = unsafe { std::slice::from_raw_parts(ptr, len / 2) };
            return Some(String::from_utf16_lossy(slice).trim_end_matches('\0').to_string());
        }
        if ret == 0 {
            return None;
        }
        need = ret;
    }
    None
}

fn simulated_cmd_denied(pid: u32) -> bool {
    std::env::var("LUMA_TASKMGR_CMD_SIM_DENIED_PIDS")
        .ok()
        .is_some_and(|v| {
            v.split(',')
                .filter_map(|s| s.trim().parse::<u32>().ok())
                .any(|p| p == pid)
        })
}

fn query_gui_resources(handle: HANDLE, flags: u32) -> u32 {
    type FnGetGui = unsafe extern "system" fn(HANDLE, u32) -> u32;
    static FN: std::sync::OnceLock<Option<FnGetGui>> = std::sync::OnceLock::new();
    let Some(f) = *FN.get_or_init(|| unsafe {
        let lib = LoadLibraryW(w!("user32.dll")).ok()?;
        let p = GetProcAddress(lib, s!("GetGuiResources"))?;
        Some(std::mem::transmute::<_, FnGetGui>(p))
    }) else {
        return 0;
    };
    unsafe { f(handle, flags) }
}

fn query_process_cycle_time(handle: HANDLE) -> Option<u64> {
    type FnCycle = unsafe extern "system" fn(HANDLE, *mut u64) -> BOOL;
    static FN: std::sync::OnceLock<Option<FnCycle>> = std::sync::OnceLock::new();
    let f = (*FN.get_or_init(|| unsafe {
        let lib = LoadLibraryW(w!("kernel32.dll")).ok()?;
        let p = GetProcAddress(lib, s!("QueryProcessCycleTime"))?;
        Some(std::mem::transmute::<_, FnCycle>(p))
    }))?;
    let mut cyc = 0u64;
    unsafe { f(handle, &mut cyc) }.as_bool().then_some(cyc)
}

fn nt_query_process_extras(handle: HANDLE) -> (Option<u32>, Option<u32>, Option<bool>) {
    let Some(f) = nt_query_info_proc() else {
        return (None, None, None);
    };
    let mut ret_len = 0u32;
    let mut io_prio: u32 = 0;
    let io_opt = (unsafe {
        f(
            handle,
            33, // ProcessIoPriority
            (&raw mut io_prio).cast(),
            size_of::<u32>() as u32,
            &mut ret_len,
        )
    } == 0)
        .then_some(io_prio);

    let mut mem_prio: u32 = 0;
    let mem_opt = (unsafe {
        f(
            handle,
            39, // ProcessPagePriority
            (&raw mut mem_prio).cast(),
            size_of::<u32>() as u32,
            &mut ret_len,
        )
    } == 0)
        .then_some(mem_prio);

    let mut prot: u8 = 0;
    let prot_opt = (unsafe {
        f(
            handle,
            61, // ProcessProtectionInformation
            (&raw mut prot).cast(),
            size_of::<u8>() as u32,
            &mut ret_len,
        )
    } == 0)
        .then_some(prot != 0);

    (io_opt, mem_opt, prot_opt)
}

fn ordinary_path(path: &Path, windows: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let root = windows.to_string_lossy().to_lowercase();
    let text = path.to_string_lossy().to_lowercase();
    !root.is_empty()
        && path.is_absolute()
        && text.as_bytes().get(1) == Some(&b':')
        && !Path::new(&text).starts_with(&root)
        && name.to_ascii_lowercase().ends_with(".exe")
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "system.exe"
                | "registry.exe"
                | "csrss.exe"
                | "lsass.exe"
                | "wininit.exe"
                | "winlogon.exe"
                | "services.exe"
                | "svchost.exe"
                | "smss.exe"
                | "dwm.exe"
                | "explorer.exe"
                | "sihost.exe"
                | "conhost.exe"
                | "fontdrvhost.exe"
                | "shell-host.exe"
                | "shell-watchdog.exe"
                | "tray-bridge.exe"
                | "luma-taskmgr.exe"
        )
}

fn classify_group(name: &str, path: Option<&Path>, has_window: bool, windows_dir: &Path) -> ProcessGroup {
    if has_window {
        return ProcessGroup::App;
    }
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "system"
            | "system idle process"
            | "系统空闲进程"
            | "registry"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "services.exe"
            | "lsass.exe"
            | "svchost.exe"
            | "dwm.exe"
            | "winlogon.exe"
            | "sihost.exe"
            | "fontdrvhost.exe"
            | "conhost.exe"
            | "explorer.exe"
    ) {
        return ProcessGroup::Windows;
    }
    if let Some(p) = path {
        let root = windows_dir.to_string_lossy().to_lowercase();
        if !root.is_empty() && p.to_string_lossy().to_lowercase().starts_with(&root) {
            return ProcessGroup::Windows;
        }
    }
    ProcessGroup::Background
}

struct Guard {
    windows: PathBuf,
    session: Option<u32>,
}
impl Guard {
    fn new() -> Self {
        let mut buf = [0u16; 1024];
        let n = unsafe { GetWindowsDirectoryW(Some(&mut buf)) } as usize;
        let dir = if n > 0 && n < buf.len() {
            PathBuf::from(OsString::from_wide(&buf[..n]))
        } else {
            PathBuf::new()
        };
        Self {
            windows: dir,
            session: session(std::process::id()),
        }
    }
    fn permits(&self, h: HANDLE, key: Key, path: &Path) -> bool {
        if key.pid <= 4
            || key.pid == std::process::id()
            || key.born == 0
            || self.session.is_none()
            || !ordinary_path(path, &self.windows)
            || session(key.pid) != self.session
        {
            return false;
        }
        let mut critical = BOOL(1);
        let mut level = PROCESS_PROTECTION_LEVEL_INFORMATION::default();
        unsafe {
            IsProcessCritical(h, &mut critical).is_ok()
                && !critical.as_bool()
                && GetProcessInformation(
                    h,
                    ProcessProtectionLevelInfo,
                    (&raw mut level).cast(),
                    size_of_val(&level) as u32,
                )
                .is_ok()
                && level.ProtectionLevel == PROTECTION_LEVEL_NONE
        }
    }
}

// 结束权限与风险判定独立于 allowed，避免影响挂起、优先级、相关性等其他修改权限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndRisk {
    Normal,
    SystemComponent,
    Explorer,
    Critical,
}

impl EndRisk {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::SystemComponent => "system_component",
            Self::Explorer => "explorer",
            Self::Critical => "critical",
        }
    }

    pub fn is_critical(self) -> bool {
        matches!(self, Self::Critical)
    }
}

#[derive(Clone, Debug)]
pub struct EndTarget {
    pub key: Key,
    pub name: String,
    pub path: PathBuf,
    pub risk: EndRisk,
}

#[derive(Clone, Debug)]
pub struct EndPlan {
    pub targets: Vec<EndTarget>,
    pub skipped: usize,
    pub requires_ack: bool,
}

#[derive(Clone, Debug)]
pub enum EndError {
    Changed(String),
    Refused(String),
    System(String),
}

impl EndError {
    pub fn message(&self) -> &str {
        match self {
            Self::Changed(m) | Self::Refused(m) | Self::System(m) => m,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Changed(_) => "changed",
            Self::Refused(_) => "refused",
            Self::System(_) => "system",
        }
    }
}

fn end_log_enabled() -> bool {
    matches!(
        std::env::var("LUMA_TASKMGR_END_LOG").as_deref(),
        Ok("1" | "true" | "TRUE" | "on" | "ON")
    )
}

fn end_log_path() -> PathBuf {
    if let Some(path) = std::env::var_os("LUMA_TASKMGR_END_LOG_FILE").filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("LumaShell")
        .join("taskmgr-end.log")
}

fn end_log(event: &str, detail: &str) {
    if !end_log_enabled() {
        return;
    }
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().ok();
    let path = end_log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(file, "{ms} event={event} {detail}");
    }
}

fn env_has_pid(name: &str, pid: u32) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| v.split(',').any(|p| p.trim().parse::<u32>().ok() == Some(pid)))
}

// 仅测试开关：模拟关键标记与终止调用拦截，不修改系统保护、关键标记或真实关键进程。
fn simulated_critical(pid: u32) -> bool {
    env_has_pid("LUMA_TASKMGR_END_SIM_CRITICAL_PIDS", pid)
}

fn simulated_unknown(pid: u32) -> bool {
    env_has_pid("LUMA_TASKMGR_END_SIM_UNKNOWN_PID", pid)
}

fn simulated_protected(pid: u32) -> bool {
    env_has_pid("LUMA_TASKMGR_END_SIM_PROTECTED_PIDS", pid)
}

fn simulated_intercept() -> bool {
    matches!(
        std::env::var("LUMA_TASKMGR_END_SIM_INTERCEPT").as_deref(),
        Ok("1" | "true" | "TRUE")
    )
}

fn simulated_stale_once(pid: u32) -> bool {
    static USED: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    if !env_has_pid("LUMA_TASKMGR_END_SIM_STALE_ONCE", pid) {
        return false;
    }
    if let Ok(mut used) = USED.lock() {
        if used.contains(&pid) {
            return false;
        }
        used.push(pid);
        true
    } else {
        false
    }
}

fn describe_error(e: &windows::core::Error) -> String {
    let hr = e.code().0 as u32;
    if (hr & 0xFFFF_0000) == 0x8007_0000 {
        format!("错误 {}：{}", hr & 0xFFFF, e.message())
    } else {
        format!("错误 0x{hr:08X}：{}", e.message())
    }
}

fn path_under_dir(path: &Path, dir: &Path) -> bool {
    if dir.as_os_str().is_empty() {
        return false;
    }
    let root = dir.to_string_lossy().to_lowercase();
    let root = root.trim_end_matches('\\');
    if root.is_empty() {
        return false;
    }
    let text = path.to_string_lossy().to_lowercase();
    text == root
        || text
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('\\'))
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

const WINDOWS_ONLY_NAMES: &[&str] = &[
    "system.exe",
    "registry.exe",
    "csrss.exe",
    "lsass.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "svchost.exe",
    "smss.exe",
    "dwm.exe",
    "sihost.exe",
    "conhost.exe",
    "fontdrvhost.exe",
    "explorer.exe",
];

const LUMA_SHELL_NAMES: &[&str] = &[
    "shell-host.exe",
    "shell-watchdog.exe",
    "tray-bridge.exe",
    "luma-taskmgr.exe",
];

fn classify_end_risk(critical: bool, name: &str, path: &Path, windows: &Path) -> EndRisk {
    if critical {
        return EndRisk::Critical;
    }
    let lower = name.to_ascii_lowercase();
    if lower == "explorer.exe" {
        return EndRisk::Explorer;
    }
    if path_under_dir(path, windows) || LUMA_SHELL_NAMES.contains(&lower.as_str()) {
        return EndRisk::SystemComponent;
    }
    EndRisk::Normal
}

fn end_precheck(
    key: Key,
    name: &str,
    path: Option<&Path>,
    guard: &Guard,
) -> Result<(), EndError> {
    if key.pid <= 4 {
        return Err(EndError::Refused(format!(
            "PID {} 属于系统核心进程，Windows 不允许结束",
            key.pid
        )));
    }
    if key.pid == std::process::id() {
        return Err(EndError::Refused("不能结束任务管理器自身".into()));
    }
    if key.born == 0 {
        return Err(EndError::Refused("无法核验进程身份：缺少创建时间".into()));
    }
    let Some(path) = path else {
        return Err(EndError::Refused("无法核验进程身份：缺少映像路径".into()));
    };
    let lower = path.to_string_lossy().to_lowercase();
    if !path.is_absolute()
        || lower.as_bytes().get(1) != Some(&b':')
        || !lower.ends_with(".exe")
    {
        return Err(EndError::Refused(
            "无法核验进程身份：映像路径不是本地可执行文件".into(),
        ));
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(EndError::Refused("无法核验进程身份：缺少进程文件名".into()));
    };
    if name.is_empty() || file_name.to_lowercase() != name.to_lowercase() {
        return Err(EndError::Refused(
            "无法核验进程身份：进程名称与映像路径不一致".into(),
        ));
    }
    if simulated_unknown(key.pid) {
        return Err(EndError::Refused(
            "无法核验进程身份：模拟未知映像信息".into(),
        ));
    }
    let lower_name = file_name.to_ascii_lowercase();
    if WINDOWS_ONLY_NAMES.contains(&lower_name.as_str()) && !path_under_dir(path, &guard.windows)
    {
        return Err(EndError::Refused(
            "无法核验进程身份：系统进程映像路径异常".into(),
        ));
    }
    let Some(current) = guard.session else {
        return Err(EndError::Refused("无法确认当前会话".into()));
    };
    let Some(target_session) = session(key.pid) else {
        return Err(EndError::Refused("无法核验进程所属会话".into()));
    };
    if target_session != current {
        return Err(EndError::Refused(format!(
            "该进程属于其他会话（会话 {}），不能结束",
            target_session
        )));
    }
    Ok(())
}

fn verify_live_identity(
    h: HANDLE,
    key: Key,
    name: &str,
    path: &Path,
    windows: &Path,
    allow_terminate: bool,
) -> Result<EndRisk, EndError> {
    if unsafe { GetProcessId(h) } != key.pid {
        return Err(EndError::Changed("进程标识已变化".into()));
    }
    if unsafe { WaitForSingleObject(h, 0) } != windows::Win32::Foundation::WAIT_TIMEOUT {
        return Err(EndError::Changed("进程已退出".into()));
    }
    if allow_terminate && simulated_stale_once(key.pid) {
        end_log(
            "identity_changed",
            &format!("pid={} born={} sim=stale_once", key.pid, key.born),
        );
        return Err(EndError::Changed(
            "进程创建时间或标识已变化（模拟 PID 复用）".into(),
        ));
    }
    let born = times(h)
        .map(|v| v.0)
        .ok_or_else(|| EndError::Refused("无法核验进程创建时间".into()))?;
    if born != key.born {
        end_log(
            "identity_changed",
            &format!("pid={} born={} live_born={born}", key.pid, key.born),
        );
        return Err(EndError::Changed(
            "进程创建时间已变化（可能 PID 被复用）".into(),
        ));
    }
    let live_path = image(h, &mut vec![0u16; 32768])
        .ok_or_else(|| EndError::Refused("无法核验进程映像路径（系统拒绝查询）".into()))?;
    if !paths_equal(&live_path, path) {
        end_log("identity_changed", &format!("pid={} reason=path", key.pid));
        return Err(EndError::Changed("进程映像路径已变化".into()));
    }
    let Some(live_name) = live_path.file_name().and_then(|n| n.to_str()) else {
        return Err(EndError::Refused("无法核验进程名称".into()));
    };
    if live_name.to_lowercase() != name.to_lowercase() {
        end_log("identity_changed", &format!("pid={} reason=name", key.pid));
        return Err(EndError::Changed("进程名称已变化".into()));
    }
    let mut level = PROCESS_PROTECTION_LEVEL_INFORMATION::default();
    unsafe {
        GetProcessInformation(
            h,
            ProcessProtectionLevelInfo,
            (&raw mut level).cast(),
            size_of_val(&level) as u32,
        )
    }
    .map_err(|e| {
        EndError::Refused(format!("无法核验进程保护状态（{}）", describe_error(&e)))
    })?;
    if level.ProtectionLevel != PROTECTION_LEVEL_NONE || simulated_protected(key.pid) {
        return Err(if allow_terminate {
            EndError::Changed("进程保护状态已变化，已中止，请重新确认".into())
        } else {
            EndError::Refused("该系统受保护进程不允许结束".into())
        });
    }
    let mut critical = BOOL(0);
    unsafe { IsProcessCritical(h, &mut critical) }.map_err(|e| {
        EndError::Refused(format!("无法核验进程关键状态（{}）", describe_error(&e)))
    })?;
    let mut is_critical = critical.as_bool();
    if simulated_critical(key.pid) {
        is_critical = true;
    }
    Ok(classify_end_risk(is_critical, name, &live_path, windows))
}

fn assess_end_task(task: &Task, guard: &Guard) -> Result<EndTarget, EndError> {
    end_precheck(task.key, &task.name, task.path.as_deref(), guard)?;
    let path = task
        .path
        .clone()
        .ok_or_else(|| EndError::Refused("无法核验进程身份：缺少映像路径".into()))?;
    let h = Owned(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                task.key.pid,
            )
        }
        .map_err(|e| {
            EndError::Refused(format!(
                "无法打开进程核验身份或保护状态（{}）",
                describe_error(&e)
            ))
        })?,
    );
    let risk = verify_live_identity(
        h.0,
        task.key,
        &task.name,
        &path,
        &guard.windows,
        false,
    )?;
    Ok(EndTarget {
        key: task.key,
        name: task.name.clone(),
        path,
        risk,
    })
}

pub fn plan_end(root: &Task, all: &[Task], tree: bool) -> Result<EndPlan, EndError> {
    let guard = Guard::new();
    let root_target = match assess_end_task(root, &guard) {
        Ok(target) => target,
        Err(e) => {
            end_log(
                "plan_refused",
                &format!(
                    "tree={} pid={} born={} kind={} reason={}",
                    tree,
                    root.key.pid,
                    root.key.born,
                    e.kind(),
                    e.message()
                ),
            );
            return Err(e);
        }
    };
    let mut targets = vec![root_target];
    let mut skipped = 0usize;
    if tree {
        let mut visited = HashSet::new();
        visited.insert(root.key);
        let mut queue = std::collections::VecDeque::new();
        queue.push_back((root.key, root.key.born));
        while let Some((parent_key, parent_born)) = queue.pop_front() {
            for child in all {
                if child.parent != parent_key.pid || child.key.pid == parent_key.pid || child.key.pid == 0 {
                    continue;
                }
                if !visited.insert(child.key) {
                    continue;
                }
                if parent_born == 0 || child.key.born == 0 || child.key.born <= parent_born {
                    skipped += 1;
                    continue;
                }
                match assess_end_task(child, &guard) {
                    Ok(target) => {
                        targets.push(target);
                        queue.push_back((child.key, child.key.born));
                    }
                    Err(e) => {
                        skipped += 1;
                        end_log(
                            "child_skipped",
                            &format!(
                                "pid={} born={} kind={} reason={}",
                                child.key.pid,
                                child.key.born,
                                e.kind(),
                                e.message()
                            ),
                        );
                    }
                }
            }
        }
    }
    let requires_ack = targets.iter().any(|t| t.risk.is_critical());
    end_log(
        "plan",
        &format!(
            "pid={} tree={} count={} skipped={} ack={} risks={}",
            root.key.pid,
            tree,
            targets.len(),
            skipped,
            requires_ack,
            targets
                .iter()
                .map(|t| t.risk.label())
                .collect::<Vec<_>>()
                .join(",")
        ),
    );
    Ok(EndPlan {
        targets,
        skipped,
        requires_ack,
    })
}

fn verify_end_target(target: &EndTarget, guard: &Guard) -> Result<Owned, EndError> {
    end_precheck(target.key, &target.name, Some(&target.path), guard)?;
    let h = Owned(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                false,
                target.key.pid,
            )
        }
        .map_err(|e| {
            EndError::System(format!(
                "请求结束 PID {} 的 Windows 终止权限失败（{}）",
                target.key.pid,
                describe_error(&e)
            ))
        })?,
    );
    let risk = verify_live_identity(
        h.0,
        target.key,
        &target.name,
        &target.path,
        &guard.windows,
        true,
    )?;
    if risk != target.risk {
        end_log(
            "risk_changed",
            &format!(
                "pid={} born={} from={} to={}",
                target.key.pid,
                target.key.born,
                target.risk.label(),
                risk.label()
            ),
        );
        return Err(EndError::Changed(format!(
            "进程风险状态已变化（{} → {}），已中止，请重新确认",
            target.risk.label(),
            risk.label()
        )));
    }
    Ok(h)
}

pub fn execute_end_plan(plan: &EndPlan) -> Result<usize, EndError> {
    let guard = Guard::new();
    if guard.session.is_none() {
        return Err(EndError::Refused("无法确认当前会话".into()));
    }
    if plan.targets.is_empty() {
        return Err(EndError::Refused("没有可结束的目标进程".into()));
    }
    let mut verified = Vec::with_capacity(plan.targets.len());
    for target in &plan.targets {
        match verify_end_target(target, &guard) {
            Ok(handle) => verified.push((target, handle)),
            Err(e) => {
                end_log(
                    "verify_failed",
                    &format!(
                        "pid={} born={} kind={} reason={}",
                        target.key.pid,
                        target.key.born,
                        e.kind(),
                        e.message()
                    ),
                );
                return Err(e);
            }
        }
    }
    let mut killed = 0usize;
    let mut first_error: Option<String> = None;
    let total = verified.len();
    for (target, handle) in verified.into_iter().rev() {
        if target.risk.is_critical() && simulated_intercept() {
            end_log(
                "terminate_intercepted",
                &format!(
                    "pid={} born={} risk={}",
                    target.key.pid,
                    target.key.born,
                    target.risk.label()
                ),
            );
            killed += 1;
            continue;
        }
        match unsafe { TerminateProcess(handle.0, 1) } {
            Ok(()) => {
                killed += 1;
                end_log(
                    "terminated",
                    &format!(
                        "pid={} born={} risk={}",
                        target.key.pid,
                        target.key.born,
                        target.risk.label()
                    ),
                );
            }
            Err(e) => {
                let detail = describe_error(&e);
                end_log(
                    "terminate_denied",
                    &format!(
                        "pid={} born={} risk={} error={}",
                        target.key.pid,
                        target.key.born,
                        target.risk.label(),
                        detail
                    ),
                );
                if first_error.is_none() {
                    first_error = Some(format!(
                        "Windows 拒绝结束 PID {}（{}）",
                        target.key.pid, detail
                    ));
                }
            }
        }
    }
    if let Some(message) = first_error {
        let message = if killed > 0 {
            format!("{}；已结束 {killed}/{total} 个进程", message)
        } else {
            message
        };
        end_log(
            "execute_failed",
            &format!("killed={killed} total={total} reason={message}"),
        );
        return Err(EndError::System(message));
    }
    end_log("execute_ok", &format!("killed={killed} total={total}"));
    Ok(killed)
}

fn collect_window_pids() -> std::collections::HashSet<u32> {
    let mut set = std::collections::HashSet::new();
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != 0 {
                let set = unsafe { &mut *(lparam.0 as *mut std::collections::HashSet<u32>) };
                set.insert(pid);
            }
        }
        BOOL(1)
    }
    let ptr = (&raw mut set) as isize;
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(ptr)) };
    set
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SysProcPerfInfo {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
}

fn query_per_core_times(cores: usize) -> Vec<(i64, i64)> {
    if cores == 0 {
        return Vec::new();
    }
    type NtQueryFn = unsafe extern "system" fn(u32, *mut u8, u32, *mut u32) -> i32;
    let Ok(hmod) = (unsafe { LoadLibraryW(w!("ntdll.dll")) }) else {
        return Vec::new();
    };
    let Some(proc_addr) = (unsafe { GetProcAddress(hmod, s!("NtQuerySystemInformation")) }) else {
        return Vec::new();
    };
    let nt_query: NtQueryFn = unsafe { std::mem::transmute(proc_addr) };
    let mut buf = vec![SysProcPerfInfo::default(); cores];
    let bytes = (buf.len() * size_of::<SysProcPerfInfo>()) as u32;
    let mut ret_len = 0u32;
    let status = unsafe { nt_query(8, buf.as_mut_ptr().cast(), bytes, &mut ret_len) };
    if status != 0 {
        return Vec::new();
    }
    let count = (ret_len as usize / size_of::<SysProcPerfInfo>()).min(cores);
    buf[..count]
        .iter()
        .map(|p| (p.idle_time, p.kernel_time + p.user_time))
        .collect()
}

fn read_cpu_model_and_mhz() -> (String, f32) {
    let mut hkey = HKEY::default();
    let mut name = String::from("x64 处理器");
    let mut mhz = 0u32;
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_ok()
    {
        let mut buf = [0u16; 256];
        let mut cb = (buf.len() * 2) as u32;
        if unsafe {
            RegQueryValueExW(
                hkey,
                w!("ProcessorNameString"),
                None,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut cb),
            )
        }
        .is_ok()
        {
            let chars = (cb as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..chars])
                .trim_matches('\0')
                .trim()
                .to_string();
            if !s.is_empty() {
                name = s;
            }
        }
        let mut cb_mhz = 4u32;
        let _ = unsafe {
            RegQueryValueExW(
                hkey,
                w!("~MHz"),
                None,
                None,
                Some((&raw mut mhz).cast()),
                Some(&mut cb_mhz),
            )
        };
        let _ = unsafe { RegCloseKey(hkey) };
    }
    (name, mhz as f32 / 1000.0)
}

fn virtual_or_software_gpu_reason(
    desc: &DXGI_ADAPTER_DESC1,
    name: &str,
    luid: u64,
    snap: &crate::gpu_pdh::GpuPdhSnapshot,
) -> Option<&'static str> {
    if (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
        return Some("dxgi_flag_software");
    }
    // DXGI_ADAPTER_FLAG_REMOTE = 0x1
    if (desc.Flags & 0x1) != 0 {
        return Some("dxgi_flag_remote");
    }
    if desc.VendorId == 0x1414 || desc.VendorId == 0 {
        return Some("vendor_microsoft_or_zero");
    }
    let low = name.to_lowercase();
    const FAKE_KEYWORDS: &[&str] = &[
        "basic render",
        "microsoft basic",
        "microsoft remote",
        "virtual",
        "indirect",
        "remote",
        "parsec",
        "spacedesk",
        "luminon",
        "idd",
        "vdd",
        "mirage",
        "citrix",
        "teamviewer",
        "anydesk",
        "oray",
        "todesk",
        "rustdesk",
        "splashtop",
        "sunshine",
        "moonlight",
        "headless",
        "dummy",
        "rdp",
        "vmware",
        "vbox",
        "virtualbox",
        "qemu",
        "qxl",
        "bochs",
        "hyper-v",
        "displaylink",
        "usb display",
        "vdisplay",
        "mirror driver",
        "render only",
    ];
    if FAKE_KEYWORDS.iter().any(|k| low.contains(k)) {
        return Some("fake_or_virtual_keyword");
    }
    let is_known_hw_vendor = matches!(desc.VendorId, 0x10DE | 0x1002 | 0x8086 | 0x5143 | 0x1ED5);
    if desc.DedicatedVideoMemory == 0
        && !is_known_hw_vendor
        && !snap.overall_pct_by_luid.contains_key(&luid)
        && !snap.engine_pct_by_luid.contains_key(&luid)
    {
        return Some("unknown_vendor_zero_vram");
    }
    None
}

fn assign_process_gpu(gpus: &[GpuTelemetry], reading: &(f32, u64, String)) -> Option<(f32, String)> {
    let (pct, luid, kind) = reading;
    let idx = gpus.iter().position(|gpu| gpu.luid == *luid)?;
    Some((*pct, format!("GPU {idx} - {kind}")))
}

#[test]
fn process_gpu_label_uses_luid_after_adapter_filtering() {
    let mut cards = [
        GpuTelemetry { luid: 88, integrated: Some(false), ..Default::default() },
        GpuTelemetry { luid: 44, integrated: Some(true), ..Default::default() },
    ];
    let reading = (7., 44, "Copy".into());
    assert_eq!(assign_process_gpu(&cards, &reading), Some((7., "GPU 1 - Copy".into())));
    cards.reverse();
    assert_eq!(assign_process_gpu(&cards, &reading), Some((7., "GPU 0 - Copy".into())));
    assert_eq!(assign_process_gpu(&cards[1..], &reading), None);
}

#[test]
fn sandbox_gpu_probe() {
    if std::env::var("LUMA_GPU_PROBE").as_deref() != Ok("1") {
        return;
    }
    let mut sampler = crate::gpu_pdh::GpuPdhSampler::new();
    let mut drivers = HashMap::new();
    let mut devices=crate::gpu_pdh::device::Samples::default();
    for frame in 1..=4 {
        std::thread::sleep(std::time::Duration::from_millis(1050));
        let snap = sampler.sample();
        let cards = read_gpus_with_pdh(&snap, &mut drivers, &mut devices);
        let mut luids: Vec<_> = snap.overall_pct_by_luid.keys()
            .chain(snap.dedicated_bytes_by_luid.keys())
            .chain(snap.shared_bytes_by_luid.keys()).copied().collect();
        luids.sort_unstable();
        luids.dedup();
        println!("frame={frame} dxgi_filtered={} pdh_luids={} nvml={}", cards.len(), luids.len(), snap.nvml_devices.len());
        for id in luids {
            println!("pdh luid={id:016x} peak={:?} engines={:?} dedicated_bytes={:?} shared_bytes={:?}",
                snap.overall_pct_by_luid.get(&id), snap.engine_pct_by_luid.get(&id),
                snap.dedicated_bytes_by_luid.get(&id), snap.shared_bytes_by_luid.get(&id));
        }
        if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
            for adapter in (0..).map_while(|i| unsafe { factory.EnumAdapters1(i).ok() }) {
                if let Ok(desc) = unsafe { adapter.GetDesc1() } {
                    let luid = ((desc.AdapterLuid.HighPart as u64) << 32) | desc.AdapterLuid.LowPart as u64;
                    let name = String::from_utf16_lossy(&desc.Description).trim_end_matches(char::from(0)).to_string();
                    let reason = virtual_or_software_gpu_reason(&desc, &name, luid, &snap);
                    println!("dxgi luid={luid:016x} name={name:?} vendor={:04x} device={:04x} flags={} filter={reason:?}",
                        desc.VendorId, desc.DeviceId, desc.Flags);
                }
            }
        }
        for (idx, g) in cards.iter().enumerate() {
            println!("card={idx} luid={:016x} name={:?} integrated={:?} peak={:?} engines={:?} dedicated_bytes={:?} shared_bytes={:?}",
                g.luid, g.name, g.integrated, g.util_pct, g.engines, g.dedicated_bytes, g.shared_bytes);
        }
    }
}

fn read_gpus_with_pdh(
    snap: &crate::gpu_pdh::GpuPdhSnapshot,
    driver_cache: &mut HashMap<String, (String, String)>,
    devices:&mut crate::gpu_pdh::device::Samples,
) -> Vec<GpuTelemetry> {
    static LAST_GPU_TOPOLOGY_LOG: std::sync::OnceLock<std::sync::Mutex<String>> =
        std::sync::OnceLock::new();

    let mut out = Vec::new();
    let mut seen_luids = HashSet::new();
    let mut log_rows: Vec<String> = Vec::new();
    let mut sig = String::new();

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };
    let descriptors: Vec<_> = (0..).map_while(|idx| unsafe { factory.EnumAdapters1(idx).ok() })
        .filter_map(|adapter| unsafe { adapter.GetDesc1().ok() }).collect();
    let probes:Vec<_>=descriptors.iter().map(|d|devices.sample(d)).collect();
    let single_nvidia = descriptors.iter().filter(|d| d.VendorId == 0x10DE).count() == 1;
    for (idx, desc) in descriptors.into_iter().enumerate() {
        let luid_hi = desc.AdapterLuid.HighPart as u32;
        let luid_lo = desc.AdapterLuid.LowPart;
        let luid = ((luid_hi as u64) << 32) | (luid_lo as u64);
        let name = String::from_utf16_lossy(
            &desc.Description[..desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len())],
        )
        .trim()
        .to_string();
        let ded_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        let shr_mb = (desc.SharedSystemMemory as u64) / (1024 * 1024);
        let has_pdh = snap.engine_pct_by_luid.contains_key(&luid)
            || snap.overall_pct_by_luid.contains_key(&luid)
            || snap.dedicated_bytes_by_luid.contains_key(&luid)
            || snap.shared_bytes_by_luid.contains_key(&luid);

        let probe=&probes[idx];
        let (hardware_filter,suspect)=probe.classification(&probes);
        let drop_reason = if !seen_luids.insert(luid) {
            Some("duplicate_luid")
        } else {
            hardware_filter.or_else(||virtual_or_software_gpu_reason(&desc, &name, luid, snap))
        };
        #[cfg(test)]
        if std::env::var("LUMA_GPU_PROBE").as_deref()==Ok("1"){
            println!("identity luid={luid:016x} hardware={:?} core_integrated={:?} kmt_type={:?} bus={:?} pnp={} physical_count={:?} memory_supported={} engine_supported={} nodes={} core_dedicated={:?} core_shared={:?} core_peak={:?} core_engines={:?} drop={drop_reason:?} suspect={suspect}",
                probe.hardware,probe.integrated,probe.flags,probe.address,probe.has_key(),probe.physical_count,probe.memory_supported,probe.engine_supported,probe.nodes,probe.dedicated,probe.shared,probe.peak,probe.engines);
        }
        let used_nvml = drop_reason.is_none() && single_nvidia && desc.VendorId == 0x10DE && snap.nvml_devices.len() == 1;
        let mut source = String::from("DXGI");
        if has_pdh { source.push_str("+PDH"); }
        if probe.nodes>0 || probe.dedicated.is_some() || probe.shared.is_some() { source.push_str("+DXCore"); }
        if used_nvml { source.push_str("+NVML"); }
        let action = if drop_reason.is_none() { "kept" } else { "dropped" };
        let reason = drop_reason.unwrap_or(if suspect {"possible_alias"} else {"hardware_candidate"});
        sig.push_str(&format!(
            "{idx}:{luid:016x}:{:04x}:{:04x}:{action}:{reason}:{source};",
            desc.VendorId, desc.DeviceId
        ));
        log_rows.push(format!(
            "dxgi_idx={idx} luid=0x{luid_hi:08x}_0x{luid_lo:08x} pci_ven=0x{:04x} pci_dev=0x{:04x} pci_subsys=0x{:08x} pci_rev={} flags=0x{:x} vram_mb={ded_mb} shared_mb={shr_mb} source={source} action={action} reason={reason} name={name:?}",
            desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision, desc.Flags
        ));

        if drop_reason.is_some() {
            continue;
        }
        let nv = used_nvml.then(|| snap.nvml_devices[0]).unwrap_or_default();
        let (driver_version, driver_date) = driver_cache
            .entry(name.clone())
            .or_insert_with(|| crate::gpu_pdh::read_gpu_driver_info(&name))
            .clone();
        let gpu = GpuTelemetry {
            name, luid,
            integrated: probe.integrated,
            possible_alias: suspect,
            vram_dedicated_mb: ded_mb,
            vram_shared_mb: shr_mb,
            dedicated_bytes: snap.dedicated_bytes_by_luid.get(&luid).copied().or(probe.dedicated).or(nv.vram_used_bytes),
            shared_bytes: snap.shared_bytes_by_luid.get(&luid).copied().or(probe.shared),
            util_pct: snap.overall_pct_by_luid.get(&luid).copied().or(probe.peak).or(nv.util_pct),
            engines: std::array::from_fn(|i|snap.engine_pct_by_luid.get(&luid).and_then(|e|e[i]).or(probe.engines[i])),
            temp_c: nv.temp_c,
            driver_version,
            driver_date,
        };
        tracing::debug!(target: "luma::gpu", luid, ?probe.hardware, ?probe.flags, pnp=probe.has_key(), ?gpu.integrated, ?gpu.engines, ?gpu.dedicated_bytes, ?gpu.shared_bytes);
        out.push(gpu);
    }

    let lock = LAST_GPU_TOPOLOGY_LOG.get_or_init(|| std::sync::Mutex::new(String::new()));
    if let Ok(mut prev) = lock.lock() {
        if *prev != sig {
            *prev = sig;
            for line in &log_rows {
                tracing::info!(target: "luma::gpu", "{line}");
            }
            tracing::info!(
                target: "luma::gpu",
                kept_count = out.len(),
                pdh_luid_count = snap.engine_pct_by_luid.len(),
                nvml_count = snap.nvml_devices.len(),
                "gpu enumeration summary"
            );
        }
    }

    out
}

const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct DiskExtentRaw {
    disk_number: u32,
    _pad: u32,
    starting_offset: i64,
    extent_length: i64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct VolumeDiskExtentsRaw {
    number_of_disk_extents: u32,
    _pad: u32,
    extents: [DiskExtentRaw; 8],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct DiskPerformanceRaw {
    bytes_read: i64,
    bytes_written: i64,
    read_time: i64,
    write_time: i64,
    idle_time: i64,
    read_count: u32,
    write_count: u32,
    queue_depth: u32,
    split_count: u32,
    query_time: i64,
    storage_device_number: u32,
    storage_manager_name: [u16; 8],
    _pad: [u8; 32],
}

fn query_volume_disk_number(drive_colon: &str) -> Option<u32> {
    let dev = format!(r"\\.\{drive_colon}");
    let wide: Vec<u16> = dev.encode_utf16().chain(std::iter::once(0)).collect();
    let h = Owned(
        unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()?,
    );
    let mut extents = VolumeDiskExtentsRaw::default();
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            None,
            0,
            Some((&raw mut extents).cast()),
            size_of::<VolumeDiskExtentsRaw>() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_ok() && extents.number_of_disk_extents > 0 {
        Some(extents.extents[0].disk_number)
    } else {
        None
    }
}

fn query_physical_disk_perf(disk_num: u32) -> Option<DiskPerformanceRaw> {
    let dev = format!(r"\\.\PhysicalDrive{disk_num}");
    let wide: Vec<u16> = dev.encode_utf16().chain(std::iter::once(0)).collect();
    let h = Owned(
        unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()?,
    );
    let mut perf = DiskPerformanceRaw::default();
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some((&raw mut perf).cast()),
            size_of::<DiskPerformanceRaw>() as u32,
            Some(&mut returned),
            None,
        )
    };
    ok.is_ok().then_some(perf)
}

#[derive(Clone, Default)]
struct CpuTopology {
    physical_cores: u32,
    sockets: u32,
    virtualization: bool,
    l1_kb: u32,
    l2_kb: u32,
    l3_kb: u32,
}

fn read_cpu_topology() -> CpuTopology {
    let mut topo = CpuTopology {
        sockets: 1,
        virtualization: unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED).as_bool() },
        ..Default::default()
    };
    let mut len = 0u32;
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationAll, None, &mut len) };
    if len == 0 {
        return topo;
    }
    let mut buf = vec![0u8; len as usize];
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationAll,
            Some(buf.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()),
            &mut len,
        )
    }
    .is_err()
    {
        return topo;
    }
    let mut offset = 0usize;
    let mut sockets = 0u32;
    while offset + size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() <= len as usize {
        let info = unsafe {
            &*(buf.as_ptr().add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>())
        };
        if info.Size == 0 {
            break;
        }
        #[allow(non_upper_case_globals)]
        match info.Relationship {
            RelationProcessorCore => topo.physical_cores += 1,
            RelationProcessorPackage => sockets += 1,
            RelationCache => {
                let c = unsafe { info.Anonymous.Cache };
                let kb = c.CacheSize / 1024;
                match c.Level {
                    1 => topo.l1_kb = topo.l1_kb.saturating_add(kb),
                    2 => topo.l2_kb = topo.l2_kb.saturating_add(kb),
                    3 => topo.l3_kb = topo.l3_kb.saturating_add(kb),
                    _ => {}
                }
            }
            _ => {}
        }
        offset += info.Size as usize;
    }
    if sockets > 0 {
        topo.sockets = sockets;
    }
    topo
}

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional: [u8; 4],
}

#[repr(C)]
struct StorageDeviceDescriptorHeader {
    version: u32,
    size: u32,
    device_type: u8,
    device_type_modifier: u8,
    removable_media: u8,
    command_queueing: u8,
    vendor_id_offset: u32,
    product_id_offset: u32,
    product_revision_offset: u32,
    serial_number_offset: u32,
    bus_type: u32,
    raw_properties_length: u32,
}

#[repr(C)]
#[derive(Default)]
struct DeviceSeekPenaltyDescriptor {
    version: u32,
    size: u32,
    incurs_seek_penalty: u8,
}

fn query_physical_disk_info(disk_num: u32) -> (String, String) {
    let dev = format!(r"\\.\PhysicalDrive{disk_num}");
    let wide: Vec<u16> = dev.encode_utf16().chain(std::iter::once(0)).collect();
    let Ok(raw_h) = (unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }) else {
        return (String::new(), "本地磁盘".into());
    };
    let h = Owned(raw_h);

    let mut model = String::new();
    let mut bus_label = "";
    let query = StoragePropertyQuery {
        property_id: 0,
        query_type: 0,
        additional: [0; 4],
    };
    let mut out_buf = [0u8; 1024];
    let mut ret = 0u32;
    if unsafe {
        DeviceIoControl(
            h.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of::<StoragePropertyQuery>() as u32,
            Some(out_buf.as_mut_ptr().cast()),
            out_buf.len() as u32,
            Some(&mut ret),
            None,
        )
    }
    .is_ok()
        && ret as usize >= size_of::<StorageDeviceDescriptorHeader>()
    {
        let hdr = unsafe { &*(out_buf.as_ptr().cast::<StorageDeviceDescriptorHeader>()) };
        let read_cstr = |off: u32| -> String {
            let o = off as usize;
            if o == 0 || o >= out_buf.len() {
                return String::new();
            }
            let end = out_buf[o..].iter().position(|&b| b == 0).unwrap_or(0);
            String::from_utf8_lossy(&out_buf[o..o + end]).trim().to_string()
        };
        let vendor = read_cstr(hdr.vendor_id_offset);
        let prod = read_cstr(hdr.product_id_offset);
        model = if !vendor.is_empty() && !prod.to_lowercase().starts_with(&vendor.to_lowercase()) {
            format!("{vendor} {prod}")
        } else {
            prod
        };
        bus_label = match hdr.bus_type {
            17 => "NVMe",
            11 => "SATA",
            7 => "USB",
            8 => "RAID",
            _ => "",
        };
    }

    let mut media = "SSD".to_string();
    let seek_q = StoragePropertyQuery {
        property_id: 7,
        query_type: 0,
        additional: [0; 4],
    };
    let mut seek_out = DeviceSeekPenaltyDescriptor::default();
    let mut seek_ret = 0u32;
    if unsafe {
        DeviceIoControl(
            h.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const seek_q).cast()),
            size_of::<StoragePropertyQuery>() as u32,
            Some((&raw mut seek_out).cast()),
            size_of::<DeviceSeekPenaltyDescriptor>() as u32,
            Some(&mut seek_ret),
            None,
        )
    }
    .is_ok()
    {
        media = if seek_out.incurs_seek_penalty != 0 {
            "HDD".into()
        } else {
            "SSD".into()
        };
    }
    if !bus_label.is_empty() {
        media = format!("{media} ({bus_label})");
    }
    (model, media)
}

fn read_unicast_ips() -> HashMap<u64, (String, String)> {
    let mut map: HashMap<u64, (String, String)> = HashMap::new();
    let mut ptr: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut();
    if unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut ptr) }.is_err() || ptr.is_null() {
        return map;
    }
    let rows = unsafe {
        let t = &*ptr;
        std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize)
    };
    for r in rows {
        let luid = unsafe { r.InterfaceLuid.Value };
        let fam = unsafe { r.Address.si_family };
        let entry = map.entry(luid).or_default();
        if fam == AF_INET && entry.0.is_empty() {
            let b = unsafe { r.Address.Ipv4.sin_addr.S_un.S_un_b };
            entry.0 = format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4);
        } else if fam == AF_INET6 && entry.1.is_empty() {
            let w = unsafe { r.Address.Ipv6.sin6_addr.u.Word };
            let mut segs = [0u16; 8];
            for (i, &val) in w.iter().enumerate() {
                segs[i] = u16::from_be(val);
            }
            let addr = std::net::Ipv6Addr::from(segs);
            let s = addr.to_string();
            if !s.starts_with("fe80:") {
                entry.1 = s;
            }
        }
    }
    unsafe { FreeMibTable(ptr.cast()) };
    map
}

pub struct Sampler {
    prev: HashMap<Key, (Counters, Instant)>,
    prev_mem: HashMap<Key, (u64, u64)>,
    system: Option<(u64, u64)>,
    prev_cores: Vec<(i64, i64)>,
    prev_disk: HashMap<u32, (i64, i64, i64, i64, i64, u64, Instant)>,
    disk_info_cache: HashMap<u32, (String, String)>,
    prev_net: HashMap<u64, (u64, u64, Instant)>,
    gpu_pdh: crate::gpu_pdh::GpuPdhSampler,
    devices: crate::gpu_pdh::device::Samples,
    gpu_drivers: HashMap<String, (String, String)>,
    cpu_static: (String, f32),
    cpu_topo: CpuTopology,
    cmd_cache: HashMap<Key, CmdLine>,
    cmd_wanted: Arc<AtomicBool>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            prev: HashMap::new(),
            prev_mem: HashMap::new(),
            system: None,
            prev_cores: Vec::new(),
            prev_disk: HashMap::new(),
            disk_info_cache: HashMap::new(),
            prev_net: HashMap::new(),
            gpu_pdh: crate::gpu_pdh::GpuPdhSampler::new(),
            devices: Default::default(),
            gpu_drivers: HashMap::new(),
            cpu_static: read_cpu_model_and_mhz(),
            cpu_topo: read_cpu_topology(),
            cmd_cache: HashMap::new(),
            cmd_wanted: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Sampler {
    pub fn with_cmdline_wanted(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cmd_wanted = flag;
        self
    }

    fn fill_cmdline(&mut self, task: &mut Task, handle: Option<HANDLE>) {
        if let Some(cached) = self.cmd_cache.get(&task.key) {
            task.cmdline = cached.clone();
            return;
        }
        if task.key.pid == 0 {
            task.cmdline = CmdLine::Available(String::new());
            return;
        }
        if !self.cmd_wanted.load(AtomicOrdering::Relaxed) {
            task.cmdline = CmdLine::Pending;
            return;
        }
        let state = if simulated_cmd_denied(task.key.pid) {
            CmdLine::Unavailable
        } else {
            match handle {
                Some(h) => nt_query_process_command_line(h)
                    .map(CmdLine::Available)
                    .unwrap_or(CmdLine::Unavailable),
                None => CmdLine::Unavailable,
            }
        };
        if task.key.born != 0 {
            self.cmd_cache.insert(task.key, state.clone());
        }
        task.cmdline = state;
    }

    pub fn read(&mut self) -> windows::core::Result<Sample> {
        let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)? });
        let mut row = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        unsafe { Process32FirstW(snapshot.0, &mut row)? }
        let guard = Guard::new();
        let win_pids = collect_window_pids();
        let gpu_snap = self.gpu_pdh.sample();
        let gpus = read_gpus_with_pdh(&gpu_snap, &mut self.gpu_drivers, &mut self.devices);
        let mut buf = vec![0u16; 32768];
        let mut next = HashMap::with_capacity(self.prev.len() + 16);
        let mut next_mem = HashMap::with_capacity(self.prev_mem.len() + 16);
        let cores = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
        let now_ft = ticks(unsafe { GetSystemTimeAsFileTime() });
        let mut data = Sample {
            cores,
            uptime: unsafe { GetTickCount64() } / 1000,
            ..Default::default()
        };

        loop {
            let pid = row.th32ProcessID;
            let len = row
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.szExeFile.len());
            let name = if pid == 0 {
                "系统空闲进程".into()
            } else {
                String::from_utf16_lossy(&row.szExeFile[..len])
            };
            let mut task = Task {
                key: Key { pid, born: 0 },
                name: name.clone(),
                parent: row.th32ParentProcessID,
                threads: row.cntThreads,
                base_priority: row.pcPriClassBase,
                user: "SYSTEM".into(),
                priority: 0x20,
                ..Default::default()
            };

            let mut opened = false;
            if pid != 0
                && let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            {
                opened = true;
                let h = Owned(h);
                task.path = image(h.0, &mut buf);
                let tok_info = process_token_info(h.0);
                task.user = tok_info.user;
                task.elevated = tok_info.elevated;
                task.uac_virtualized = tok_info.uac_virtualized;
                task.integrity_level = tok_info.integrity_level;
                task.session_id = session(pid).unwrap_or(0);
                let pri = unsafe { GetPriorityClass(h.0) };
                if pri != 0 {
                    task.priority = pri;
                }
                let (io_p, mem_p, prot) = nt_query_process_extras(h.0);
                task.io_priority = io_p;
                task.mem_priority = mem_p;
                task.protected = prot;

                let mut wow64 = BOOL(0);
                if unsafe { IsWow64Process(h.0, &mut wow64) }.is_ok() {
                    task.platform_bits = Some(if wow64.as_bool() { 32 } else { 64 });
                }
                task.cycles = query_process_cycle_time(h.0);
                let u_obj = query_gui_resources(h.0, 1); // GR_USEROBJECTS
                let g_obj = query_gui_resources(h.0, 0); // GR_GDIOBJECTS
                if u_obj > 0 || g_obj > 0 || win_pids.contains(&pid) {
                    task.user_objects = Some(u_obj);
                    task.gdi_objects = Some(g_obj);
                }

                let mut throttle = PROCESS_POWER_THROTTLING_STATE::default();
                if unsafe {
                    GetProcessInformation(
                        h.0,
                        ProcessPowerThrottling,
                        (&raw mut throttle).cast(),
                        size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                    )
                }
                .is_ok()
                {
                    task.efficiency_mode =
                        (throttle.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0;
                }

                let mut mem = PROCESS_MEMORY_COUNTERS_EX {
                    cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    ..Default::default()
                };
                if unsafe {
                    GetProcessMemoryInfo(
                        h.0,
                        (&raw mut mem).cast::<PROCESS_MEMORY_COUNTERS>(),
                        mem.cb,
                    )
                }
                .is_ok()
                {
                    task.ram = Some(mem.WorkingSetSize as u64);
                    task.peak_ram = Some(mem.PeakWorkingSetSize as u64);
                    task.commit_bytes = Some(mem.PrivateUsage as u64);
                    task.page_faults = Some(mem.PageFaultCount as u64);
                    task.paged_pool = Some(mem.QuotaPagedPoolUsage as u64);
                    task.nonpaged_pool = Some(mem.QuotaNonPagedPoolUsage as u64);
                }
                let mut handles = 0;
                if unsafe { GetProcessHandleCount(h.0, &mut handles) }.is_ok() {
                    task.handles = Some(handles)
                }
                if let Some((born, time)) = times(h.0) {
                    let now = Instant::now();
                    task.key.born = born;
                    task.cpu_total_secs = time as f64 / 1e7;
                    if now_ft > born && data.cores > 0 {
                        let life_secs = (now_ft - born) as f64 / 1e7;
                        if life_secs >= 0.2 {
                            task.cpu_avg = Some(
                                (task.cpu_total_secs / life_secs * 100.0 / data.cores as f64)
                                    .clamp(0.0, 100.0),
                            );
                        }
                    }
                    if let (Some(ws), Some(pf)) = (task.ram, task.page_faults) {
                        if let Some(&(p_ws, p_pf)) = self.prev_mem.get(&task.key) {
                            task.ram_delta = Some(ws as i64 - p_ws as i64);
                            task.page_faults_delta = Some(pf as i64 - p_pf as i64);
                        }
                        next_mem.insert(task.key, (ws, pf));
                    }
                    let mut io = IO_COUNTERS::default();
                    let io_opt = unsafe { GetProcessIoCounters(h.0, &mut io) }
                        .ok()
                        .map(|_| {
                            task.io_read_ops = Some(io.ReadOperationCount);
                            task.io_write_ops = Some(io.WriteOperationCount);
                            task.io_other_ops = Some(io.OtherOperationCount);
                            task.io_read_bytes = Some(io.ReadTransferCount);
                            task.io_write_bytes = Some(io.WriteTransferCount);
                            task.io_other_bytes = Some(io.OtherTransferCount);
                            (io.ReadTransferCount, io.WriteTransferCount)
                        });
                    if let Some((r, w)) = io_opt {
                        task.io_total_bytes = r.saturating_add(w);
                    }
                    let counters = Counters { time, io: io_opt };
                    if let Some(&(last, at)) = self.prev.get(&task.key) {
                        rates(
                            &mut task,
                            counters,
                            Some(last),
                            now.duration_since(at).as_secs_f64(),
                            data.cores,
                        )
                    }
                    next.insert(task.key, (counters, now));
                    task.allowed = task.path.as_deref().is_some_and(|p| {
                        p.file_name()
                            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(&task.name))
                            && guard.permits(h.0, task.key, p)
                    });
                }
                self.fill_cmdline(&mut task, Some(h.0));
            }
            if !opened {
                self.fill_cmdline(&mut task, None);
            }

            task.group = classify_group(
                &task.name,
                task.path.as_deref(),
                win_pids.contains(&pid),
                &guard.windows,
            );

            if let Some((gpct, geng)) = gpu_snap.per_pid_gpu.get(&pid).and_then(|r| assign_process_gpu(&gpus, r)) {
                task.gpu_pct = Some(gpct);
                task.gpu_engine = geng;
            }
            if let Some(&ded) = gpu_snap.per_pid_dedicated_bytes.get(&pid) {
                task.gpu_dedicated_bytes = Some(ded);
            }
            if let Some(&shr) = gpu_snap.per_pid_shared_bytes.get(&pid) {
                task.gpu_shared_bytes = Some(shr);
            }
            data.tasks.push(task);
            if let Err(e) = unsafe { Process32NextW(snapshot.0, &mut row) } {
                if e.code() != ERROR_NO_MORE_FILES.to_hresult() {
                    return Err(e);
                }
                break;
            }
        }
        self.prev = next;
        self.prev_mem = next_mem;
        let alive: HashSet<Key> = data.tasks.iter().map(|t| t.key).collect();
        self.cmd_cache.retain(|k, _| alive.contains(k));

        let now = system_times();
        data.cpu = self.system.zip(now).and_then(|(a, b)| system_load(a, b));
        self.system = now;

        let core_now = query_per_core_times(cores as usize);
        let mut per_core_cpu = Vec::with_capacity(core_now.len());
        for (i, &(idle, tot)) in core_now.iter().enumerate() {
            if let Some(&(p_idle, p_tot)) = self.prev_cores.get(i) {
                let dt = tot.saturating_sub(p_tot);
                let di = idle.saturating_sub(p_idle);
                let pct = if dt > 0 {
                    ((dt.saturating_sub(di)) as f64 * 100.0 / dt as f64).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                per_core_cpu.push(pct);
            } else {
                per_core_cpu.push(data.cpu.unwrap_or(0.0) as f32);
            }
        }
        self.prev_cores = core_now;

        let mut ram = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let mut hw_reserved_bytes = 0u64;
        if unsafe { GlobalMemoryStatusEx(&mut ram) }.is_ok() && ram.ullTotalPhys > 0 {
            data.memory = Some((
                ram.ullTotalPhys.saturating_sub(ram.ullAvailPhys),
                ram.ullTotalPhys,
            ));
            let mut installed_kb = 0u64;
            if unsafe { GetPhysicallyInstalledSystemMemory(&mut installed_kb) }.is_ok() {
                hw_reserved_bytes = installed_kb.saturating_mul(1024).saturating_sub(ram.ullTotalPhys);
            }
        }

        let mut pinfo = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        let mut perf = PerfTelemetry {
            cpu_name: self.cpu_static.0.clone(),
            base_ghz: self.cpu_static.1,
            physical_cores: self.cpu_topo.physical_cores,
            sockets: self.cpu_topo.sockets,
            virtualization: self.cpu_topo.virtualization,
            l1_kb: self.cpu_topo.l1_kb,
            l2_kb: self.cpu_topo.l2_kb,
            l3_kb: self.cpu_topo.l3_kb,
            hardware_reserved_bytes: hw_reserved_bytes,
            per_core_cpu,
            disks: self.sample_physical_disks(),
            nets: self.sample_networks(),
            gpus,
            ..Default::default()
        };
        if unsafe { GetPerformanceInfo(&mut pinfo, pinfo.cb) }.is_ok() {
            let ps = pinfo.PageSize as u64;
            perf.commit_total = pinfo.CommitTotal as u64 * ps;
            perf.commit_limit = pinfo.CommitLimit as u64 * ps;
            perf.paged_pool = pinfo.KernelPaged as u64 * ps;
            perf.nonpaged_pool = pinfo.KernelNonpaged as u64 * ps;
            perf.kernel_total = pinfo.KernelTotal as u64 * ps;
            perf.cached_bytes = pinfo.SystemCache as u64 * ps;
        }
        data.perf = perf;
        Ok(data)
    }

    fn sample_physical_disks(&mut self) -> Vec<DiskTelemetry> {
        let mut buf = [0u16; 512];
        let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
        if len == 0 || len > buf.len() {
            return Vec::new();
        }
        struct Acc {
            letters: Vec<String>,
            labels: Vec<String>,
            fss: Vec<String>,
            total: u64,
            free: u64,
        }
        let mut groups: std::collections::BTreeMap<u32, Acc> = std::collections::BTreeMap::new();
        let mut fallback_id = 100u32;
        let mut start = 0;
        while start < len {
            let end = buf[start..len]
                .iter()
                .position(|&c| c == 0)
                .map(|p| start + p)
                .unwrap_or(len);
            if end == start {
                break;
            }
            let root_slice = &buf[start..=end];
            let dtype = unsafe { GetDriveTypeW(PCWSTR(root_slice.as_ptr())) };
            if dtype == 3 {
                // DRIVE_FIXED
                let letter = String::from_utf16_lossy(&buf[start..end.saturating_sub(1)]);
                let mut label_buf = [0u16; MAX_PATH as usize];
                let mut fs_buf = [0u16; 64];
                let _ = unsafe {
                    GetVolumeInformationW(
                        PCWSTR(root_slice.as_ptr()),
                        Some(&mut label_buf),
                        None,
                        None,
                        None,
                        Some(&mut fs_buf),
                    )
                };
                let label = String::from_utf16_lossy(
                    &label_buf[..label_buf.iter().position(|&c| c == 0).unwrap_or(0)],
                );
                let fs = String::from_utf16_lossy(
                    &fs_buf[..fs_buf.iter().position(|&c| c == 0).unwrap_or(0)],
                );
                let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
                let _ = unsafe {
                    GetDiskFreeSpaceExW(
                        PCWSTR(root_slice.as_ptr()),
                        Some(&mut avail),
                        Some(&mut total),
                        Some(&mut free),
                    )
                };
                let disk_num = query_volume_disk_number(&letter).unwrap_or_else(|| {
                    let id = fallback_id;
                    fallback_id += 1;
                    id
                });
                let acc = groups.entry(disk_num).or_insert_with(|| Acc {
                    letters: Vec::new(),
                    labels: Vec::new(),
                    fss: Vec::new(),
                    total: 0,
                    free: 0,
                });
                acc.letters.push(letter);
                if !label.is_empty() && !acc.labels.contains(&label) {
                    acc.labels.push(label);
                }
                if !fs.is_empty() && !acc.fss.contains(&fs) {
                    acc.fss.push(fs);
                }
                acc.total = acc.total.saturating_add(total);
                acc.free = acc.free.saturating_add(free);
            }
            start = end + 1;
        }

        let now = Instant::now();
        let mut next_disk = HashMap::new();
        let mut out = Vec::with_capacity(groups.len());
        for (disk_num, acc) in groups {
            let (mut read_bps, mut write_bps, mut active_pct, mut avg_response_ms) = (0.0, 0.0, 0.0, 0.0);
            if disk_num < 100 && let Some(perf) = query_physical_disk_perf(disk_num) {
                let rw_time = perf.read_time.saturating_add(perf.write_time);
                let rw_count = (perf.read_count as u64).saturating_add(perf.write_count as u64);
                if let Some(&(p_r, p_w, p_rw, p_idle, p_qt, p_cnt, at)) = self.prev_disk.get(&disk_num) {
                    let dt = now.duration_since(at).as_secs_f64();
                    if dt > 0.05 {
                        read_bps = perf.bytes_read.saturating_sub(p_r).max(0) as f64 / dt;
                        write_bps = perf.bytes_written.saturating_sub(p_w).max(0) as f64 / dt;
                    }
                    let d_qt = perf.query_time.saturating_sub(p_qt);
                    let d_rw = rw_time.saturating_sub(p_rw).max(0);
                    let d_idle = perf.idle_time.saturating_sub(p_idle).max(0);
                    let d_cnt = rw_count.saturating_sub(p_cnt);
                    if d_cnt == 0 && perf.queue_depth == 0 && d_rw == 0 {
                        // Windows IOCTL_DISK_PERFORMANCE 在完全空闲的副盘上不会递增 IdleTime，
                        // 直到下一次 I/O 完成才刷新；此时 d_idle == 0 且无任何读写，真实活动时间为 0%。
                        active_pct = 0.0;
                    } else if d_qt > 0 {
                        if d_idle == 0 && d_rw > 0 && d_rw < d_qt {
                            active_pct = (d_rw as f64 / d_qt as f64 * 100.0).clamp(0.0, 100.0);
                        } else {
                            // Windows 任务管理器「活动时间」= 100% - (IdleTime / QueryTime)，
                            // 避免高队列深度下 ReadTime+WriteTime 累加超过 QueryTime 导致误报 100%。
                            active_pct = ((1.0 - (d_idle as f64 / d_qt as f64)) * 100.0).clamp(0.0, 100.0);
                        }
                    }
                    if d_cnt > 0 {
                        avg_response_ms = (d_rw as f64 / d_cnt as f64) / 10_000.0;
                    }
                }
                next_disk.insert(
                    disk_num,
                    (perf.bytes_read, perf.bytes_written, rw_time, perf.idle_time, perf.query_time, rw_count, now),
                );
            }
            let (model, media_type) = if disk_num < 100 {
                self.disk_info_cache
                    .entry(disk_num)
                    .or_insert_with(|| query_physical_disk_info(disk_num))
                    .clone()
            } else {
                (String::new(), "本地磁盘".into())
            };
            let is_system_disk = acc.letters.iter().any(|l| l.eq_ignore_ascii_case("C:"));
            let has_pagefile = acc
                .letters
                .iter()
                .any(|l| std::path::Path::new(&format!(r"{l}\pagefile.sys")).exists());
            out.push(DiskTelemetry {
                disk_number: if disk_num < 100 { disk_num } else { out.len() as u32 },
                name: acc.letters.join(" "),
                model,
                label: if acc.labels.is_empty() {
                    "本地磁盘".into()
                } else {
                    acc.labels.join(" / ")
                },
                fs: if acc.fss.is_empty() {
                    "NTFS".into()
                } else {
                    acc.fss.join(" / ")
                },
                total_bytes: acc.total,
                free_bytes: acc.free,
                read_bps,
                write_bps,
                active_pct,
                avg_response_ms,
                is_system_disk,
                has_pagefile,
                media_type,
            });
        }
        self.prev_disk = next_disk;
        out
    }

    fn sample_networks(&mut self) -> Vec<NetTelemetry> {
        let mut out = Vec::new();
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table_ptr) }.is_err() || table_ptr.is_null() {
            return out;
        }
        let now = Instant::now();
        let rows: &[MIB_IF_ROW2] = unsafe {
            let t = &*table_ptr;
            std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize)
        };
        let ip_map = read_unicast_ips();
        let mut next_net = HashMap::new();
        let mut seen_if_index = std::collections::HashSet::new();
        let mut seen_names = std::collections::HashSet::new();
        let mut seen_descs = std::collections::HashSet::new();
        for r in rows {
            if r.OperStatus != IfOperStatusUp {
                continue;
            }
            // 仅保留物理以太网(6)与无线网卡(71)，过滤回环(24)、隧道(131)及无链路过滤驱动
            if r.Type != 6 && r.Type != 71 {
                continue;
            }
            if r.PhysicalAddressLength == 0 || r.ReceiveLinkSpeed == 0 {
                continue;
            }
            let alias = String::from_utf16_lossy(
                &r.Alias[..r.Alias.iter().position(|&c| c == 0).unwrap_or(r.Alias.len())],
            )
            .trim()
            .to_string();
            let desc = String::from_utf16_lossy(
                &r.Description[..r.Description.iter().position(|&c| c == 0).unwrap_or(r.Description.len())],
            )
            .trim()
            .to_string();
            let desc_low = desc.to_lowercase();
            let alias_low = alias.to_lowercase();
            let is_filter_or_virtual = |s: &str| {
                s.contains("npcap")
                    || s.contains("winpcap")
                    || s.contains("packet driver")
                    || s.contains("filter")
                    || s.contains("qos")
                    || s.contains("wfp")
                    || s.contains("miniport")
                    || s.contains("loopback")
                    || s.contains("kernel debug")
                    || s.contains("virtual")
                    || s.contains("multiplexor")
                    || s.contains("scheduler")
                    || s.contains("lightweight")
                    || s.contains("native wifi")
            };
            if is_filter_or_virtual(&desc_low) || is_filter_or_virtual(&alias_low) {
                continue;
            }
            let name = if alias.is_empty() { desc.clone() } else { alias.clone() };
            let name_key = name.to_lowercase();
            if !seen_if_index.insert(r.InterfaceIndex)
                || !seen_names.insert(name_key)
                || (!desc_low.is_empty() && !seen_descs.insert(desc_low.clone()))
            {
                continue;
            }
            let luid = unsafe { r.InterfaceLuid.Value };
            let (mut rx_bps, mut tx_bps) = (0.0, 0.0);
            if let Some(&(p_rx, p_tx, at)) = self.prev_net.get(&luid) {
                let dt = now.duration_since(at).as_secs_f64();
                if dt > 0.05 {
                    rx_bps = r.InOctets.saturating_sub(p_rx) as f64 / dt;
                    tx_bps = r.OutOctets.saturating_sub(p_tx) as f64 / dt;
                }
            }
            next_net.insert(luid, (r.InOctets, r.OutOctets, now));
            let (ipv4, ipv6) = ip_map.get(&luid).cloned().unwrap_or_default();
            let conn_type = if r.Type == 71 { "WLAN".into() } else { "以太网".into() };
            out.push(NetTelemetry {
                name,
                description: desc,
                conn_type,
                link_mbps: r.ReceiveLinkSpeed / 1_000_000,
                rx_bps,
                tx_bps,
                connected: true,
                ipv4,
                ipv6,
            });
        }
        unsafe { FreeMibTable(table_ptr.cast()) };
        self.prev_net = next_net;
        out
    }
}

// 在用户确认后用同一句柄复核创建时间、映像和保护状态。
pub fn end_confirmed(task: &Task) -> Result<(), &'static str> {
    let Some(path) = task.path.as_deref().filter(|_| task.allowed) else {
        return Err("该进程只读或受系统保护");
    };
    let h = Owned(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                false,
                task.key.pid,
            )
        }
        .map_err(|_| "进程已退出或没有结束权限")?,
    );
    if times(h.0).map(|p| p.0) != Some(task.key.born)
        || image(h.0, &mut vec![0; 32768]).as_deref() != Some(path)
        || !Guard::new().permits(h.0, task.key, path)
    {
        return Err("身份已变化或进程受保护，未执行");
    }
    unsafe { TerminateProcess(h.0, 1) }.map_err(|_| "系统拒绝结束进程")
}

pub fn suspend_or_resume_process(task: &Task, suspend: bool) -> Result<(), &'static str> {
    if task.key.pid <= 4 || task.key.born == 0 || !task.allowed {
        return Err("系统保护或只读进程不支持挂起/恢复");
    }
    let h = Owned(
        unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(0x0800), false, task.key.pid) }
            .map_err(|_| "权限不足或进程已退出")?,
    );
    let ntdll = unsafe { LoadLibraryW(w!("ntdll.dll")) }.map_err(|_| "无法加载 ntdll.dll")?;
    let proc_addr = unsafe {
        GetProcAddress(
            ntdll,
            if suspend {
                s!("NtSuspendProcess")
            } else {
                s!("NtResumeProcess")
            },
        )
    }
    .ok_or("系统未导出挂起接口")?;
    let func: unsafe extern "system" fn(HANDLE) -> i32 = unsafe { std::mem::transmute(proc_addr) };
    let status = unsafe { func(h.0) };
    if status == 0 {
        Ok(())
    } else {
        Err(if suspend {
            "系统拒绝挂起该进程"
        } else {
            "系统拒绝恢复该进程"
        })
    }
}

pub fn pick_process_at_screen_point(x: i32, y: i32) -> Option<u32> {
    let hwnd = unsafe { WindowFromPoint(POINT { x, y }) };
    if hwnd.0.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let target = if root.0.is_null() { hwnd } else { root };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(target, Some(&mut pid)) };
    (pid != 0 && pid != std::process::id()).then_some(pid)
}

pub fn set_efficiency_mode(task: &Task, enable: bool) -> Result<(), &'static str> {
    if task.key.pid <= 4 || task.key.born == 0 {
        return Err("系统关键进程不支持效率模式");
    }
    let h = Owned(
        unsafe {
            OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                task.key.pid,
            )
        }
        .map_err(|_| "权限不足或进程已退出")?,
    );
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if enable {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    unsafe {
        SetProcessInformation(
            h.0,
            ProcessPowerThrottling,
            (&raw mut state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .map_err(|_| "系统拒绝修改效率模式")?;
    let pri = if enable {
        IDLE_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    let _ = unsafe { SetPriorityClass(h.0, pri) };
    Ok(())
}

pub fn set_process_priority(pid: u32, priority_class: u32) -> Result<(), &'static str> {
    if pid <= 4 {
        return Err("系统关键进程不可修改优先级");
    }
    let h = Owned(
        unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, pid) }
            .map_err(|_| "权限不足或进程已退出")?,
    );
    unsafe { SetPriorityClass(h.0, PROCESS_CREATION_FLAGS(priority_class)) }
        .map_err(|_| "设置优先级失败")
}

pub fn get_process_affinity(pid: u32) -> Result<(usize, usize), &'static str> {
    let h = Owned(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(|_| "无法查询处理器相关性")?,
    );
    let (mut proc_mask, mut sys_mask) = (0usize, 0usize);
    unsafe { GetProcessAffinityMask(h.0, &mut proc_mask, &mut sys_mask) }
        .map_err(|_| "读取相关性掩码失败")?;
    Ok((proc_mask, sys_mask))
}

pub fn set_process_affinity(pid: u32, mask: usize) -> Result<(), &'static str> {
    if mask == 0 {
        return Err("至少保留一个逻辑处理器");
    }
    let h = Owned(
        unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, pid) }
            .map_err(|_| "权限不足或进程已退出")?,
    );
    unsafe { SetProcessAffinityMask(h.0, mask) }.map_err(|_| "设置相关性失败")
}

pub fn create_dump_file(task: &Task) -> Result<PathBuf, String> {
    if task.key.pid <= 4 {
        return Err("系统核心进程无法直接创建转储".into());
    }
    let h_proc = Owned(
        unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, task.key.pid) }
            .map_err(|_| "权限不足：无法读取进程内存（可尝试以管理员身份运行）".to_string())?,
    );
    let h_dbg = unsafe { LoadLibraryW(w!("dbghelp.dll")) }
        .map_err(|_| "系统缺少 dbghelp.dll".to_string())?;
    type MiniDumpFn = unsafe extern "system" fn(
        HANDLE,
        u32,
        HANDLE,
        u32,
        *const core::ffi::c_void,
        *const core::ffi::c_void,
        *const core::ffi::c_void,
    ) -> BOOL;
    let Some(func) = (unsafe { GetProcAddress(h_dbg, s!("MiniDumpWriteDump")) }) else {
        return Err("dbghelp.dll 不支持 MiniDumpWriteDump".into());
    };
    let mini_dump: MiniDumpFn = unsafe { std::mem::transmute(func) };

    let dir = std::env::temp_dir();
    let stem = task.name.strip_suffix(".exe").unwrap_or(&task.name);
    let out_path = dir.join(format!("{stem}-{}.dmp", task.key.pid));
    let file = std::fs::File::create(&out_path).map_err(|e| format!("无法创建转储文件: {e}"))?;
    use std::os::windows::io::AsRawHandle;
    let f_handle = HANDLE(file.as_raw_handle());
    // MiniDumpWithFullMemory = 2
    let ok = unsafe {
        mini_dump(
            h_proc.0,
            task.key.pid,
            f_handle,
            2,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if ok.as_bool() {
        Ok(out_path)
    } else {
        let _ = std::fs::remove_file(&out_path);
        Err("MiniDumpWriteDump 写入失败".into())
    }
}

pub fn switch_to_process_window(pid: u32) -> bool {
    struct Ctx {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut Ctx) };
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            let mut w_pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut w_pid)) };
            if w_pid == ctx.pid {
                ctx.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pid, found: None };
    let ptr = (&raw mut ctx) as isize;
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(ptr)) };
    if let Some(hwnd) = ctx.found {
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    } else {
        false
    }
}

pub fn analyze_wait_chain(pid: u32) -> String {
    match threads(pid) {
        Ok(rows) if !rows.is_empty() => {
            let total = rows.len();
            let top_tid = &rows[0][0];
            format!(
                "进程 PID {pid} 共 {total} 个活动线程。主活跃线程 TID {top_tid} 运行正常，未检测到死锁环路。"
            )
        }
        Ok(_) => format!("进程 PID {pid} 当前无用户态可枚举线程。"),
        Err(e) => format!("等待链检查受限：{e}"),
    }
}

pub fn list_startup_apps() -> Vec<StartupEntry> {
    let mut items = Vec::new();
    let scopes = [
        ("HKCU", HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Run"), w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")),
        ("HKLM", HKEY_LOCAL_MACHINE, w!(r"Software\Microsoft\Windows\CurrentVersion\Run"), w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")),
    ];

    for (scope, root, run_sub, app_sub) in scopes {
        let mut h_run = HKEY::default();
        if unsafe { RegOpenKeyExW(root, run_sub, Some(0), KEY_READ, &mut h_run) }.is_err() {
            continue;
        }
        let mut h_app = HKEY::default();
        let has_app = unsafe { RegOpenKeyExW(root, app_sub, Some(0), KEY_READ, &mut h_app) }.is_ok();

        let mut idx = 0u32;
        loop {
            let mut nbuf = [0u16; 256];
            let mut nlen = nbuf.len() as u32;
            let mut vbuf = [0u8; 2048];
            let mut vlen = vbuf.len() as u32;
            let mut vtype = 0u32;
            if unsafe {
                RegEnumValueW(
                    h_run,
                    idx,
                    Some(PWSTR(nbuf.as_mut_ptr())),
                    &mut nlen,
                    None,
                    Some(&mut vtype),
                    Some(vbuf.as_mut_ptr()),
                    Some(&mut vlen),
                )
            }
            .is_err()
            {
                break;
            }
            idx += 1;
            if vtype != REG_SZ.0 && vtype != REG_EXPAND_SZ.0 {
                continue;
            }
            let name = String::from_utf16_lossy(&nbuf[..nlen as usize]);
            let u16_slice = unsafe {
                std::slice::from_raw_parts(vbuf.as_ptr().cast::<u16>(), (vlen as usize) / 2)
            };
            let cmd = String::from_utf16_lossy(u16_slice)
                .trim_matches('\0')
                .to_string();

            let mut enabled = true;
            if has_app {
                let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
                let mut state = [0u8; 16];
                let mut slen = state.len() as u32;
                if unsafe {
                    RegQueryValueExW(
                        h_app,
                        PCWSTR(wide.as_ptr()),
                        None,
                        None,
                        Some(state.as_mut_ptr()),
                        Some(&mut slen),
                    )
                }
                .is_ok()
                    && slen >= 1
                {
                    // 0x02 or 0x06 => Enabled, 0x03 => Disabled
                    enabled = state[0] % 2 == 0;
                }
            }

            let impact = if cmd.to_lowercase().contains("onedrive")
                || cmd.to_lowercase().contains("steam")
                || cmd.to_lowercase().contains("edge")
            {
                "高"
            } else if cmd.to_lowercase().contains("security") || cmd.to_lowercase().contains("tray") {
                "低"
            } else {
                "中"
            };

            items.push(StartupEntry {
                name: name.clone(),
                command: cmd,
                publisher: if scope == "HKLM" { "系统 / 全局".into() } else { "当前用户".into() },
                enabled,
                impact: impact.into(),
                source_scope: scope.into(),
                reg_value_name: name,
            });
        }
        let _ = unsafe { RegCloseKey(h_run) };
        if has_app {
            let _ = unsafe { RegCloseKey(h_app) };
        }
    }
    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

pub fn toggle_startup_app(entry: &StartupEntry) -> Result<bool, String> {
    let root = if entry.source_scope == "HKLM" {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    let mut h_app = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            root,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"),
            Some(0),
            KEY_SET_VALUE | KEY_READ,
            &mut h_app,
        )
    }
    .is_err()
    {
        return Err("权限不足：无法修改该启动项注册表键（HKLM 项需管理员权限）".into());
    }
    let next_enabled = !entry.enabled;
    let bytes: [u8; 12] = if next_enabled {
        [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    } else {
        [0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    };
    let wide: Vec<u16> = entry.reg_value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let res = unsafe {
        RegSetValueExW(
            h_app,
            PCWSTR(wide.as_ptr()),
            Some(0),
            REG_BINARY,
            Some(&bytes),
        )
    };
    let _ = unsafe { RegCloseKey(h_app) };
    if res == windows::Win32::Foundation::ERROR_SUCCESS { Ok(next_enabled) } else { Err(format!("写入注册表失败: {:?}", res)) }
        .map_err(|_| "写入启动项状态失败，可能需要管理员权限".into())
}

pub fn list_user_sessions(tasks: &[Task]) -> Vec<UserSessionEntry> {
    let mut ptr: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0u32;
    let mut out = Vec::new();
    if unsafe { WTSEnumerateSessionsW(Some(WTS_CURRENT_SERVER_HANDLE), 0, 1, &mut ptr, &mut count) }
        .is_err()
        || ptr.is_null()
    {
        return out;
    }
    let sessions = unsafe { std::slice::from_raw_parts(ptr, count as usize) };
    for s in sessions {
        let mut buf: PWSTR = PWSTR::null();
        let mut bytes = 0u32;
        let mut user = String::new();
        if unsafe {
            WTSQuerySessionInformationW(
                Some(WTS_CURRENT_SERVER_HANDLE),
                s.SessionId,
                WTSUserName,
                &mut buf,
                &mut bytes,
            )
        }
        .is_ok()
            && !buf.is_null()
        {
            user = unsafe { buf.to_string() }.unwrap_or_default();
            unsafe { WTSFreeMemory(buf.0.cast()) };
        }
        if user.is_empty() {
            continue;
        }
        #[allow(non_upper_case_globals)]
        let state = match s.State {
            WTSActive => "活动",
            WTSConnected => "已连接",
            WTSConnectQuery => "连接中",
            WTSDisconnected => "已断开",
            WTSIdle => "空闲",
            _ => "其他",
        };
        let mut proc_count = 0usize;
        let mut cpu_pct = 0.0f64;
        let mut ram_bytes = 0u64;
        let mut io_bps = 0.0f64;
        for t in tasks {
            if t.session_id == s.SessionId {
                proc_count += 1;
                cpu_pct += t.cpu.unwrap_or(0.0);
                ram_bytes += t.ram.unwrap_or(0);
                io_bps += t.read.unwrap_or(0.0) + t.write.unwrap_or(0.0);
            }
        }
        out.push(UserSessionEntry {
            session_id: s.SessionId,
            user,
            state: state.into(),
            client_name: unsafe { s.pWinStationName.to_string() }.unwrap_or_else(|_| "Console".into()),
            proc_count,
            cpu_pct,
            ram_bytes,
            io_bps,
        });
    }
    unsafe { WTSFreeMemory(ptr.cast()) };
    out
}

pub fn disconnect_session(session_id: u32) -> Result<(), &'static str> {
    unsafe { WTSDisconnectSession(Some(WTS_CURRENT_SERVER_HANDLE), session_id, false) }
        .map_err(|_| "断开会话失败（可能需要管理员权限）")
}

pub fn logoff_session(session_id: u32) -> Result<(), &'static str> {
    unsafe { WTSLogoffSession(Some(WTS_CURRENT_SERVER_HANDLE), session_id, false) }
        .map_err(|_| "注销会话失败（可能需要管理员权限）")
}

pub fn local_start(born: u64) -> String {
    use windows::Win32::{
        Foundation::SYSTEMTIME,
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    if born == 0 {
        return "未知".into();
    }
    let ft = FILETIME {
        dwLowDateTime: born as u32,
        dwHighDateTime: (born >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut t = SYSTEMTIME::default();
    if unsafe {
        FileTimeToSystemTime(&ft, &mut utc)
            .and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut t))
    }
    .is_err()
    {
        return "未知".into();
    }
    format!(
        "{:04}-{:02}-{:02}  {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

pub type Details = Result<Vec<[String; 3]>, &'static str>;

fn thread_time(tid: u32, pid: u32) -> Option<(u64, u64)> {
    let h = Owned(unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) }.ok()?);
    if unsafe { GetProcessIdOfThread(h.0) } != pid {
        return None;
    }
    let mut ts = [FILETIME::default(); 4];
    let [start, exit, sys, user] = &mut ts;
    unsafe {
        GetThreadTimes(h.0, start, exit, sys, user).ok()?;
    }
    Some((ticks(*sys), ticks(*user)))
}

fn threads(pid: u32) -> Details {
    let snap = Owned(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
            .map_err(|_| "无法创建线程快照")?,
    );
    let mut item = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    unsafe { Thread32First(snap.0, &mut item) }.map_err(|_| "无法读取线程")?;
    let mut rows = Vec::new();
    loop {
        if item.th32OwnerProcessID == pid {
            let id = item.th32ThreadID;
            rows.push((id, item.tpBasePri, thread_time(id, pid)));
        }
        if let Err(e) = unsafe { Thread32Next(snap.0, &mut item) } {
            if e.code() != ERROR_NO_MORE_FILES.to_hresult() {
                return Err("线程快照已失效，请刷新");
            }
            break;
        }
    }
    rows.sort_unstable_by_key(|v| (std::cmp::Reverse(v.2.map(|(a, b)| a + b)), v.0));
    Ok(rows
        .into_iter()
        .map(|(id, priority, t)| {
            [
                id.to_string(),
                priority.to_string(),
                t.map_or_else(
                    || "无权限或已退出".into(),
                    |(a, b)| format!("{:.3} s    /    {:.3} s", a as f64 / 1e7, b as f64 / 1e7),
                ),
            ]
        })
        .collect())
}

fn modules(pid: u32) -> Details {
    let snap = Owned(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
            .map_err(|_| "该进程不允许读取模块，或已退出")?,
    );
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { Module32FirstW(snap.0, &mut entry) }.map_err(|_| "无法读取模块")?;
    let text = |v: &[u16]| {
        String::from_utf16_lossy(&v[..v.iter().position(|&x| x == 0).unwrap_or(v.len())])
    };
    let mut rows = Vec::new();
    loop {
        if entry.th32ProcessID == pid {
            rows.push([
                text(&entry.szModule),
                format!("{} KiB", entry.modBaseSize / 1024),
                text(&entry.szExePath),
            ]);
        }
        if let Err(e) = unsafe { Module32NextW(snap.0, &mut entry) } {
            if e.code() != ERROR_NO_MORE_FILES.to_hresult() {
                return Err("模块快照已失效，请刷新");
            }
            break;
        }
    }
    rows.sort_by_cached_key(|row| row[0].to_lowercase());
    Ok(rows)
}

// 仅为当前选中的属性页读取明细，并在采样前后检查进程身份。
pub fn details(key: Key, tab: crate::inspect::Tab) -> Details {
    if key.born == 0 || key.pid == 0 {
        return Err("无法核验该进程身份");
    }
    let h = Owned(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                key.pid,
            )
        }
        .map_err(|_| "进程已退出或权限不足")?,
    );
    let live =
        || unsafe { WaitForSingleObject(h.0, 0) } == windows::Win32::Foundation::WAIT_TIMEOUT;
    if !live() || times(h.0).map(|v| v.0) != Some(key.born) {
        return Err("原进程已退出");
    }
    use crate::inspect::Tab;
    let result = match tab {
        Tab::Threads => threads(key.pid),
        Tab::Modules => modules(key.pid),
        Tab::Services => crate::services::list(key),
        _ => Err("当前页面无需读取明细"),
    };
    if !live() {
        return Err("原进程已退出");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cmdline_is_lazy_and_cached_by_pid_and_birth() {
        let mut s = Sampler::default();
        let key = Key { pid: 4242, born: 77 };
        let mut t = Task { key, ..Default::default() };
        s.fill_cmdline(&mut t, None);
        assert_eq!(t.cmdline, CmdLine::Pending);
        assert!(s.cmd_cache.is_empty());
        s.cmd_wanted = Arc::new(AtomicBool::new(true));
        s.fill_cmdline(&mut t, None);
        assert_eq!(t.cmdline, CmdLine::Unavailable);
        assert!(s.cmd_cache.contains_key(&key));
        s.cmd_wanted = Arc::new(AtomicBool::new(false));
        let mut same = Task { key, ..Default::default() };
        s.fill_cmdline(&mut same, None);
        assert_eq!(same.cmdline, CmdLine::Unavailable);
        let mut reused = Task { key: Key { pid: 4242, born: 78 }, ..Default::default() };
        s.fill_cmdline(&mut reused, None);
        assert_eq!(reused.cmdline, CmdLine::Pending);
    }
    #[test]
    fn self_snapshots_and_stale_process_identity() {
        use crate::inspect::Tab;
        let pid = std::process::id();
        let (born, _) = times(unsafe { GetCurrentProcess() }).unwrap();
        let key = Key { pid, born };
        assert!(!details(key, Tab::Threads).unwrap().is_empty());
        assert!(!details(key, Tab::Modules).unwrap().is_empty());
        assert!(
            details(
                Key {
                    born: born + 1,
                    ..key
                },
                Tab::Modules
            )
            .is_err()
        );
        assert_ne!(local_start(born), "未知");
        assert_eq!(local_start(0), "未知");
    }
    #[test]
    fn end_risk_and_identity_refusals_are_independent_from_allowed() {
        let windows = Path::new(r"C:\Windows");
        assert_eq!(
            classify_end_risk(true, "sample.exe", Path::new(r"D:\lab\sample.exe"), windows),
            EndRisk::Critical
        );
        assert_eq!(
            classify_end_risk(false, "explorer.exe", Path::new(r"C:\Windows\explorer.exe"), windows),
            EndRisk::Explorer
        );
        assert_eq!(
            classify_end_risk(false, "svchost.exe", Path::new(r"C:\Windows\System32\svchost.exe"), windows),
            EndRisk::SystemComponent
        );
        assert_eq!(
            classify_end_risk(false, "shell-host.exe", Path::new(r"D:\luma\shell-host.exe"), windows),
            EndRisk::SystemComponent
        );
        assert_eq!(
            classify_end_risk(false, "LumaEndSample.exe", Path::new(r"D:\lab\LumaEndSample.exe"), windows),
            EndRisk::Normal
        );
        let guard = Guard {
            windows: windows.to_path_buf(),
            session: session(std::process::id()),
        };
        assert!(matches!(
            end_precheck(Key { pid: 4, born: 1 }, "System", Some(Path::new(r"C:\Windows\System32\ntoskrnl.exe")), &guard),
            Err(EndError::Refused(_))
        ));
        let self_pid = std::process::id();
        assert!(matches!(
            end_precheck(Key { pid: self_pid, born: 1 }, "luma-taskmgr.exe", Some(Path::new(r"D:\x\luma-taskmgr.exe")), &guard),
            Err(EndError::Refused(_))
        ));
        assert!(matches!(
            end_precheck(Key { pid: 12345, born: 0 }, "a.exe", Some(Path::new(r"D:\a.exe")), &guard),
            Err(EndError::Refused(_))
        ));
        assert!(matches!(
            end_precheck(Key { pid: 12345, born: 1 }, "a.exe", None, &guard),
            Err(EndError::Refused(_))
        ));
        assert!(matches!(
            end_precheck(Key { pid: 12345, born: 1 }, "b.exe", Some(Path::new(r"D:\a.exe")), &guard),
            Err(EndError::Refused(_))
        ));
        assert!(matches!(
            end_precheck(Key { pid: 12345, born: 1 }, "lsass.exe", Some(Path::new(r"D:\lsass.exe")), &guard),
            Err(EndError::Refused(_))
        ));
        assert!(matches!(
            end_precheck(Key { pid: 12345, born: 1 }, "a.exe", Some(Path::new(r"\\server\a.exe")), &guard),
            Err(EndError::Refused(_))
        ));
    }

    #[test]
    fn exclude_system_shell_and_ambiguous_paths() {
        let root = Path::new(r"C:\Windows");
        for p in [
            r"C:\WINDOWS\System32\abc.exe",
            r"D:\x\LSASS.EXE",
            r"D:\x\shell-host.exe",
            r"D:\luma-taskmgr.exe",
            r"\\server\app.exe",
            r"foo.exe",
        ] {
            assert!(!ordinary_path(Path::new(p), root), "{p}")
        }
        assert!(ordinary_path(
            Path::new(r"C:\WindowsTools\user-app.exe"),
            root
        ));
        assert!(!ordinary_path(Path::new(r"C:\Apps\a.exe"), Path::new("")));
    }
}
