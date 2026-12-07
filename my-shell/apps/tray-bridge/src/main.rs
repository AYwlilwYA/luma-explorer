//! Isolated system-tray bridge child process (`tray-bridge`).
//!
//! Runs completely out-of-process from `shell-host.exe` with zero DLL injection into
//! `explorer.exe` or `dwm.exe`. Communicates over framed stdio IPC (`IpcFrameHeader`)
//! so parent exit or pipe close immediately terminates the bridge with zero orphan processes.

use platform_win32::fnv1a_64;
use shell_protocol::TrayItemWire;
use std::collections::{HashMap, HashSet};

#[cfg(windows)]
const TEST_TRAY_ID_A: u64 = 0x5452_4159_0000_0001;
    const SYSTEM_USB_TRAY_ID: u64 = 0x5553_4200_0000_0001;
#[cfg(windows)]
const TEST_TRAY_ID_B: u64 = 0x5452_4159_0000_0002;

/// Returns true when the `LUMA_TEST_TRAY=1` test-only trigger is enabled.
pub fn is_test_tray_enabled() -> bool {
    std::env::var("LUMA_TEST_TRAY")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Normalizes an executable path or name to a lowercase file stem for matching.
pub fn normalize_exe_stem(path: &str) -> String {
    let trimmed = path.trim().trim_matches('"');
    let without_prefix = trimmed.strip_prefix(r"\??\").unwrap_or(trimmed);
    let file_part = without_prefix
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(without_prefix);
    let lower = file_part.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

/// Sanitizes multi-line tray tooltips (e.g. antivirus version banners) to their first non-empty line.
pub fn sanitize_tray_tooltip(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Filters out Windows host/system background processes that should not appear as user tray apps.
pub fn is_noise_exe_stem(stem_lower: &str) -> bool {
    matches!(
        stem_lower,
        "" | "explorer"
            | "svchost"
            | "runtimebroker"
            | "sihost"
            | "shell-host"
            | "tray-bridge"
            | "shell-watchdog"
            | "conhost"
            | "dwm"
            | "csrss"
            | "winlogon"
            | "searchhost"
            | "startmenuexperiencehost"
            | "shellexperiencehost"
            | "textinputhost"
            | "ctfmon"
            | "dllhost"
            | "taskhostw"
            | "backgroundtaskhost"
            | "applicationframehost"
            | "systemsettings"
            | "lockapp"
            | "widgetservice"
            | "widgets"
    )
}

/// Generates a deterministic 32x32 premultiplied BGRA test badge icon for `LUMA_TEST_TRAY=1`.
pub fn build_synthetic_test_icon(r: u8, g: u8, b: u8) -> (u64, Vec<u8>) {
    let mut bgra = vec![0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = (y * 32 + x) * 4;
            if dist <= 13.0 {
                // Premultiplied alpha = 255
                bgra[idx] = b;
                bgra[idx + 1] = g;
                bgra[idx + 2] = r;
                bgra[idx + 3] = 255;
            }
        }
    }
    let hash = fnv1a_64(&bgra);
    (hash, bgra)
}

/// Tracks newly started or restarted tray processes across polls so fresh tray icons
/// immediately surface in the visible Topbar instead of getting buried in the overflow list.
#[derive(Default)]
pub struct TrayRecencyTracker {
    baseline_done: bool,
    next_seq: u64,
    known_pids: HashMap<String, HashSet<u32>>,
    recency_seq: HashMap<String, u64>,
}

impl TrayRecencyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(
        &mut self,
        current_pids: &HashMap<String, Vec<(u32, String)>>,
        live_stems: &HashSet<String>,
    ) {
        self.recency_seq
            .retain(|stem, _| current_pids.contains_key(stem) || live_stems.contains(stem));
        if !self.baseline_done {
            for (stem, entries) in current_pids {
                let set: HashSet<u32> = entries.iter().map(|(pid, _)| *pid).collect();
                self.known_pids.insert(stem.clone(), set);
            }
            self.baseline_done = true;
            return;
        }
        let mut next_known: HashMap<String, HashSet<u32>> = HashMap::with_capacity(current_pids.len());
        for (stem, entries) in current_pids {
            let cur_set: HashSet<u32> = entries.iter().map(|(pid, _)| *pid).collect();
            let has_new_pid = match self.known_pids.get(stem) {
                None => !cur_set.is_empty(),
                Some(prev_set) => cur_set.iter().any(|pid| !prev_set.contains(pid)),
            };
            if has_new_pid {
                self.next_seq += 1;
                self.recency_seq.insert(stem.clone(), self.next_seq);
            }
            next_known.insert(stem.clone(), cur_set);
        }
        for stem in live_stems {
            if !self.recency_seq.contains_key(stem) && !self.known_pids.contains_key(stem) {
                self.next_seq += 1;
                self.recency_seq.insert(stem.clone(), self.next_seq);
            }
        }
        self.known_pids = next_known;
    }

    pub fn recency_map(&self) -> &HashMap<String, u64> {
        &self.recency_seq
    }
}

/// Deduplicates, sorts (newly started/restarted first, then promoted, then tooltip), and caps tray items.
pub fn rank_and_dedup_tray_items_with_recency(
    mut items: Vec<TrayItemWire>,
    recency: &HashMap<String, u64>,
    max_items: usize,
) -> Vec<TrayItemWire> {
    // Collect normalized full exe paths already represented by live Shell_NotifyIconW icons
    // (`owner_hwnd != 0`) so stale registry fallback rows (`owner_hwnd == 0`) for the exact same
    // executable never produce duplicate tray entries.
    let live_paths: HashSet<String> = items
        .iter()
        .filter(|it| it.owner_hwnd != 0 && !it.exe_path.trim().is_empty())
        .map(|it| it.exe_path.trim().replace('/', "\\").to_ascii_lowercase())
        .collect();

    let mut by_key: HashMap<String, (u64, TrayItemWire)> = HashMap::new();
    for mut item in items.drain(..) {
        if item.owner_hwnd == 0 && !item.exe_path.trim().is_empty() {
            let norm_path = item.exe_path.trim().replace('/', "\\").to_ascii_lowercase();
            if live_paths.contains(&norm_path) {
                continue;
            }
        }
        let rec_stem = if !item.exe_path.is_empty() {
            normalize_exe_stem(&item.exe_path)
        } else {
            format!("id:{}", item.id)
        };
        // Real Shell_NotifyIconW icons (owner_hwnd != 0) are uniquely identified by (owner_hwnd, id)
        // so multiple icons from the same exe never collide. Registry fallback entries (owner_hwnd == 0)
        // key by full normalized exe_path (when present) so two distinct apps with the same filename
        // in different directories never overwrite each other.
        let key = if item.owner_hwnd != 0 {
            format!("hwnd:{}:id:{}", item.owner_hwnd, item.id)
        } else if !item.exe_path.is_empty() {
            format!(
                "path:{}",
                item.exe_path.trim().replace('/', "\\").to_ascii_lowercase()
            )
        } else {
            rec_stem.clone()
        };
        let rec = recency.get(&rec_stem).copied().unwrap_or(0);
        if rec > 0 {
            item.promoted = true;
        }
        match by_key.get_mut(&key) {
            Some((existing_rec, existing)) => {
                if rec > *existing_rec {
                    *existing_rec = rec;
                }
                if item.promoted && !existing.promoted {
                    existing.promoted = true;
                }
                if existing.tooltip.is_empty() && !item.tooltip.is_empty() {
                    existing.tooltip = item.tooltip;
                }
                if existing.icon_hash.is_none() && item.icon_hash.is_some() {
                    existing.icon_hash = item.icon_hash;
                }
                if item.pid > existing.pid {
                    existing.pid = item.pid;
                    existing.id = item.id;
                    existing.owner_hwnd = item.owner_hwnd;
                    existing.automation_id = item.automation_id;
                }
            }
            None => {
                by_key.insert(key, (rec, item));
            }
        }
    }
    let mut out: Vec<(u64, TrayItemWire)> = by_key.into_values().collect();
    out.sort_by(|(ra, a), (rb, b)| {
        rb.cmp(ra)
            .then_with(|| b.promoted.cmp(&a.promoted))
            .then_with(|| a.tooltip.to_lowercase().cmp(&b.tooltip.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out.truncate(max_items);
    out.into_iter().map(|(_, item)| item).collect()
}

/// Deduplicates, sorts (promoted first, then tooltip), and caps tray items for Topbar display.
pub fn rank_and_dedup_tray_items(items: Vec<TrayItemWire>, max_items: usize) -> Vec<TrayItemWire> {
    rank_and_dedup_tray_items_with_recency(items, &HashMap::new(), max_items)
}


/// Parsed `SHELLTRAYDATA` payload delivered via `WM_COPYDATA` (`dwData == 1`) from `Shell_NotifyIconW`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedNotifyIcon {
    pub message: u32,       // NIM_ADD=0, NIM_MODIFY=1, NIM_DELETE=2, NIM_SETFOCUS=3, NIM_SETVERSION=4
    pub owner_hwnd: u32,
    pub u_id: u32,
    pub flags: u32,         // NIF_MESSAGE=1, NIF_ICON=2, NIF_TIP=4, NIF_STATE=8
    pub callback_msg: u32,
    pub hicon: u32,
    pub tooltip: Option<String>,
    pub state: u32,
    pub state_mask: u32,
    pub u_version: u32,
}

/// Parses the 32-bit wire ABI `SHELLTRAYDATA` buffer sent by `shell32!Shell_NotifyIconW` on Win10/11.
pub fn parse_shell_tray_copydata(data: &[u8]) -> Option<ParsedNotifyIcon> {
    // Minimum header: dwSignature(4) + dwMessage(4) + cbSize(4) + hWnd(4) + uID(4) + uFlags(4) + uCallback(4) + hIcon(4) = 32 bytes
    if data.len() < 32 {
        return None;
    }
    let u32_at = |off: usize| -> u32 {
        u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
    };
    let sig = u32_at(0);
    if sig != 0x3475_3423 {
        return None;
    }
    let message = u32_at(4);
    let nid = &data[8..];
    if nid.len() < 24 {
        return None;
    }
    let nid_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([nid[off], nid[off + 1], nid[off + 2], nid[off + 3]])
    };
    let owner_hwnd = nid_u32(4);
    let u_id = nid_u32(8);
    let flags = nid_u32(12);
    let callback_msg = nid_u32(16);
    let hicon = nid_u32(20);

    // szTip[128] (UTF-16) starts at nid offset 24 (256 bytes -> up to offset 280)
    let tooltip = if (flags & 0x0000_0004) != 0 && nid.len() >= 26 {
        let max_end = nid.len().min(280);
        let mut units = Vec::new();
        let mut off = 24;
        while off + 1 < max_end {
            let u = u16::from_le_bytes([nid[off], nid[off + 1]]);
            if u == 0 {
                break;
            }
            units.push(u);
            off += 2;
        }
        Some(sanitize_tray_tooltip(&String::from_utf16_lossy(&units)))
    } else {
        None
    };

    let (state, state_mask) = if nid.len() >= 288 {
        (nid_u32(280), nid_u32(284))
    } else {
        (0, 0)
    };

    let u_version = if nid.len() >= 804 { nid_u32(800) } else { 0 };
    Some(ParsedNotifyIcon {
        message,
        owner_hwnd,
        u_id,
        flags,
        callback_msg,
        hicon,
        tooltip,
        state,
        state_mask,
        u_version,
    })
}

#[cfg(windows)]
mod win_tray {
    use super::*;
    use platform_win32::extract_exe_icon_bgra;
    use shell_protocol::{
        encode_base64, read_ipc_frame, write_ipc_frame, HostToTrayBridge, TrayBridgeToHost,
        TrayClickKind,
    };
    use std::io::{self, BufReader, BufWriter};
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::core::{w, BOOL, PCWSTR};
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex, OnceLock};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_READ, REG_DWORD, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, EnumWindows, FindWindowW, GetMessageW, GetWindow, GetWindowLongW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
        SendMessageTimeoutW, SendNotifyMessageW, SetForegroundWindow, ShowWindow,
        TranslateMessage, GWL_EXSTYLE, GW_OWNER, HWND_BROADCAST, MSG, SMTO_ABORTIFHUNG,
        SW_RESTORE, SW_SHOW, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
        WM_MBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    #[repr(C)]
    struct RawCopyDataStruct {
        dw_data: usize,
        cb_data: u32,
        lp_data: *const u8,
    }

    #[derive(Clone)]
    struct LiveNotifyEntry {
        owner_hwnd: u32,
        u_id: u32,
        callback_msg: u32,
        tooltip: String,
        pid: u32,
        exe_path: String,
        hidden: bool,
        u_version: u32,
    }

    struct LiveTrayShared {
        entries: Mutex<HashMap<(u32, u32), LiveNotifyEntry>>,
        explorer_hwnd: std::sync::atomic::AtomicIsize,
        refresh_tx: Mutex<Option<mpsc::Sender<HostToTrayBridge>>>,
    }

    static LIVE_TRAY: OnceLock<Arc<LiveTrayShared>> = OnceLock::new();

    fn live_tray() -> &'static Arc<LiveTrayShared> {
        LIVE_TRAY.get_or_init(|| {
            Arc::new(LiveTrayShared {
                entries: Mutex::new(HashMap::new()),
                explorer_hwnd: std::sync::atomic::AtomicIsize::new(0),
                refresh_tx: Mutex::new(None),
            })
        })
    }

    fn query_exe_path_for_pid(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        unsafe {
            if let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buf = [0u16; 512];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(
                    hproc,
                    PROCESS_NAME_FORMAT(0),
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut len,
                )
                .is_ok();
                let _ = CloseHandle(hproc);
                if ok && len > 0 {
                    return String::from_utf16_lossy(&buf[..len as usize]);
                }
            }
        }
        String::new()
    }

    unsafe extern "system" fn tray_host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_COPYDATA => {
                    let cds_ptr = lparam.0 as *const RawCopyDataStruct;
                    if !cds_ptr.is_null() {
                        let cds = &*cds_ptr;
                        if cds.dw_data == 1 && !cds.lp_data.is_null() && cds.cb_data >= 32 {
                            let bytes = std::slice::from_raw_parts(cds.lp_data, cds.cb_data as usize);
                            if let Some(parsed) = parse_shell_tray_copydata(bytes) {
                                let shared = live_tray();
                                let key = (parsed.owner_hwnd, parsed.u_id);
                                let mut changed = false;
                                if let Ok(mut map) = shared.entries.lock() {
                                    match parsed.message {
                                        0 | 1 => {
                                            // NIM_ADD (0) / NIM_MODIFY (1): only trigger refresh on actual metadata change!
                                            let owner_h = HWND(parsed.owner_hwnd as isize as *mut c_void);
                                            let mut pid = 0u32;
                                            let _ = GetWindowThreadProcessId(owner_h, Some(&mut pid));
                                            let is_new = !map.contains_key(&key);
                                            let entry = map.entry(key).or_insert_with(|| LiveNotifyEntry {
                                                owner_hwnd: parsed.owner_hwnd,
                                                u_id: parsed.u_id,
                                                callback_msg: 0,
                                                tooltip: String::new(),
                                                pid,
                                                exe_path: query_exe_path_for_pid(pid),
                                                hidden: false,
                                                u_version: 0,
                                            });
                                            if is_new {
                                                changed = true;
                                            }
                                            if pid != 0 && entry.pid == 0 {
                                                entry.pid = pid;
                                                entry.exe_path = query_exe_path_for_pid(pid);
                                                changed = true;
                                            }
                                            if (parsed.flags & 1) != 0 && entry.callback_msg != parsed.callback_msg {
                                                entry.callback_msg = parsed.callback_msg;
                                                changed = true;
                                            }
                                            if let Some(tip) = parsed.tooltip
                                                && entry.tooltip != tip
                                            {
                                                entry.tooltip = tip;
                                                changed = true;
                                            }
                                            if (parsed.flags & 8) != 0 && (parsed.state_mask & 1) != 0 {
                                                let new_hidden = (parsed.state & 1) != 0;
                                                if entry.hidden != new_hidden {
                                                    entry.hidden = new_hidden;
                                                    changed = true;
                                                }
                                            }
                                        }
                                        2 => {
                                            // NIM_DELETE (2)
                                            if map.remove(&key).is_some() {
                                                changed = true;
                                            }
                                        }
                                        4 => {
                                            // NIM_SETVERSION (4)
                                            if let Some(entry) = map.get_mut(&key) {
                                                entry.u_version = parsed.u_version;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                if changed
                                    && let Ok(guard) = shared.refresh_tx.lock()
                                    && let Some(ref tx) = *guard
                                {
                                    let _ = tx.send(HostToTrayBridge::Refresh);
                                }
                            }
                        }
                        // Forward WM_COPYDATA to Explorer's real Shell_TrayWnd so native tray stays in sync!
                        let exp_raw = live_tray()
                            .explorer_hwnd
                            .load(std::sync::atomic::Ordering::Relaxed);
                        if exp_raw != 0 {
                            let exp_hwnd = HWND(exp_raw as *mut c_void);
                            if exp_hwnd != hwnd && IsWindow(Some(exp_hwnd)).as_bool() {
                                let mut fwd_res = 0usize;
                                let _ = SendMessageTimeoutW(
                                    exp_hwnd,
                                    WM_COPYDATA,
                                    wparam,
                                    lparam,
                                    SMTO_ABORTIFHUNG,
                                    50,
                                    Some(&mut fwd_res),
                                );
                            }
                        }
                    }
                    LRESULT(1)
                }
                WM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    /// Spawns the live `Shell_NotifyIcon` (`WM_COPYDATA`) receiver thread and returns a handle
    /// holding the proxy `Shell_TrayWnd` HWND so shutdown cleanly destroys it.
    fn spawn_live_tray_host(tx: mpsc::Sender<HostToTrayBridge>) -> (Arc<std::sync::atomic::AtomicIsize>, std::thread::JoinHandle<()>) {
        let shared = live_tray();
        if let Ok(mut guard) = shared.refresh_tx.lock() {
            *guard = Some(tx);
        }
        let proxy_hwnd_slot = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let slot_bg = Arc::clone(&proxy_hwnd_slot);
        let handle = std::thread::Builder::new()
            .name("tray-notify-host".to_string())
            .spawn(move || unsafe {
                // Record Explorer's existing Shell_TrayWnd BEFORE creating our proxy above it in Z-order
                if let Ok(exp) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null())
                    && !exp.0.is_null()
                {
                    live_tray()
                        .explorer_hwnd
                        .store(exp.0 as isize, std::sync::atomic::Ordering::Relaxed);
                }
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(tray_host_wnd_proc),
                    lpszClassName: w!("Shell_TrayWnd"),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                let Ok(hwnd) = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    w!("Shell_TrayWnd"),
                    w!(""),
                    WS_POPUP,
                    -32000,
                    -32000,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                ) else {
                    return;
                };
                slot_bg.store(hwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);
                // Broadcast TaskbarCreated once so already-running tray apps re-register their
                // live owner_hwnd / callback_msg / uVersion with our proxy Shell_TrayWnd!
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    let tc_msg = windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(w!("TaskbarCreated"));
                    if tc_msg != 0 {
                        let _ = PostMessageW(
                            Some(windows::Win32::UI::WindowsAndMessaging::HWND_BROADCAST),
                            tc_msg,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
                #[link(name = "user32")]
                unsafe extern "system" {
                    fn ChangeWindowMessageFilterEx(
                        hwnd: HWND,
                        message: u32,
                        action: u32,
                        pchangefilterstruct: *mut c_void,
                    ) -> i32;
                }
                // MSGFLT_ALLOW = 1: allow elevated/cross-IL apps to send Shell_NotifyIcon WM_COPYDATA
                let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, 1, std::ptr::null_mut());
                let _ = CreateWindowExW(
                    Default::default(),
                    w!("TrayNotifyWnd"),
                    w!(""),
                    WS_CHILD,
                    0,
                    0,
                    1,
                    1,
                    Some(hwnd),
                    None,
                    None,
                    None,
                );
                // Broadcast TaskbarCreated so running tray apps immediately re-send Shell_NotifyIcon(NIM_ADD)!
                let tb_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
                if tb_msg != 0 {
                    let _ = SendNotifyMessageW(HWND_BROADCAST, tb_msg, WPARAM(0), LPARAM(0));
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                slot_bg.store(0, std::sync::atomic::Ordering::Relaxed);
            })
            .expect("spawn tray-notify-host");
        (proxy_hwnd_slot, handle)
    }

    pub struct RegNotifyEntry {
        subkey: String,
        exe_path: String,
        tooltip: String,
        promoted: bool,
    }

    fn expand_env(raw: &str) -> String {
        if !raw.contains('%') {
            return raw.to_string();
        }
        let wide: Vec<u16> = raw.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut buf = vec![0u16; 1024];
            let n = ExpandEnvironmentStringsW(PCWSTR(wide.as_ptr()), Some(&mut buf));
            if n == 0 || (n as usize) > buf.len() {
                return raw.to_string();
            }
            let len = (n as usize).saturating_sub(1);
            String::from_utf16_lossy(&buf[..len])
        }
    }

    fn query_reg_string(hkey: HKEY, name: PCWSTR) -> Option<String> {
        unsafe {
            let mut ty = REG_VALUE_TYPE(0);
            let mut size = 0u32;
            if RegQueryValueExW(hkey, name, None, Some(&mut ty), None, Some(&mut size)).is_err()
                || size == 0
                || (ty != REG_SZ && ty != REG_EXPAND_SZ)
            {
                return None;
            }
            let mut bytes = vec![0u8; size as usize];
            if RegQueryValueExW(
                hkey,
                name,
                None,
                Some(&mut ty),
                Some(bytes.as_mut_ptr()),
                Some(&mut size),
            )
            .is_err()
            {
                return None;
            }
            let words: Vec<u16> = bytes[..size as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&w| w != 0)
                .collect();
            let s = String::from_utf16_lossy(&words);
            if ty == REG_EXPAND_SZ || s.contains('%') {
                Some(expand_env(&s))
            } else {
                Some(s)
            }
        }
    }

    fn query_reg_dword(hkey: HKEY, name: PCWSTR) -> Option<u32> {
        unsafe {
            let mut ty = REG_VALUE_TYPE(0);
            let mut val = 0u32;
            let mut size = std::mem::size_of::<u32>() as u32;
            if RegQueryValueExW(
                hkey,
                name,
                None,
                Some(&mut ty),
                Some(&mut val as *mut u32 as *mut u8),
                Some(&mut size),
            )
            .is_ok()
                && ty == REG_DWORD
            {
                Some(val)
            } else {
                None
            }
        }
    }

    fn enumerate_notify_icon_settings() -> Vec<RegNotifyEntry> {
        let mut out = Vec::new();
        unsafe {
            let mut root = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!(r"Control Panel\NotifyIconSettings"),
                Some(0),
                KEY_READ,
                &mut root,
            )
            .is_err()
            {
                return out;
            }

            let mut idx = 0u32;
            let mut name_buf = [0u16; 256];
            loop {
                let mut name_len = name_buf.len() as u32;
                let res = RegEnumKeyExW(
                    root,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                );
                if res.is_err() {
                    break;
                }
                idx += 1;
                let subkey = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let mut sub_w: Vec<u16> = name_buf[..name_len as usize].to_vec();
                sub_w.push(0);

                let mut sub_hkey = HKEY::default();
                if RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut sub_hkey)
                    .is_ok()
                {
                    let exe_path =
                        query_reg_string(sub_hkey, w!("ExecutablePath")).unwrap_or_default();
                    let tooltip =
                        query_reg_string(sub_hkey, w!("InitialTooltip")).unwrap_or_default();
                    let promoted = query_reg_dword(sub_hkey, w!("IsPromoted")).unwrap_or(0) != 0;
                    let _ = RegCloseKey(sub_hkey);

                    if !exe_path.is_empty() {
                        out.push(RegNotifyEntry {
                            subkey,
                            exe_path,
                            tooltip,
                            promoted,
                        });
                    }
                }
            }

            let _ = RegCloseKey(root);
        }
        out
    }

    /// Maps normalized lowercase exe stem -> all live `(pid, full_dos_path)` instances.
    fn enumerate_running_processes(stem_path_cache: &mut HashMap<String, String>) -> HashMap<String, Vec<(u32, String)>> {
        let mut map: HashMap<String, Vec<(u32, String)>> = HashMap::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return map;
            };
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    let name_len = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&pe.szExeFile[..name_len]);
                    let stem = normalize_exe_stem(&exe_name);
                    if !is_noise_exe_stem(&stem) {
                        let full_path = if let Some(cached) = stem_path_cache.get(&stem) {
                            cached.clone()
                        } else {
                            let mut fp = String::new();
                            if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                                let mut buf = vec![0u16; 512];
                                let mut len = buf.len() as u32;
                                if QueryFullProcessImageNameW(
                                    proc_h,
                                    PROCESS_NAME_FORMAT(0),
                                    windows::core::PWSTR(buf.as_mut_ptr()),
                                    &mut len,
                                )
                                .is_ok()
                                    && len > 0
                                {
                                    fp = String::from_utf16_lossy(&buf[..len as usize]);
                                }
                                let _ = CloseHandle(proc_h);
                            }
                            stem_path_cache.insert(stem.clone(), fp.clone());
                            fp
                        };
                        map.entry(stem).or_default().push((pid, full_path));
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        map
    }

    /// Discovers active tray items by intersecting Win11 `NotifyIconSettings` with running processes.
    pub fn discover_tray_items(
        icon_cache: &mut HashMap<String, Option<(u64, Vec<u8>)>>,
        stem_path_cache: &mut HashMap<String, String>,
        reg_cache: &mut (Option<std::time::Instant>, Vec<RegNotifyEntry>),
        recency: &mut TrayRecencyTracker,
    ) -> (Vec<TrayItemWire>, Vec<(u64, Vec<u8>)>) {
        let running = enumerate_running_processes(stem_path_cache);
        let refresh_reg = reg_cache
            .0
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(15));
        if refresh_reg {
            reg_cache.1 = enumerate_notify_icon_settings();
            reg_cache.0 = Some(std::time::Instant::now());
        }
        let reg_entries = &reg_cache.1;
        let mut raw_items: Vec<TrayItemWire> = Vec::new();
        let mut new_icons: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut live_stems: HashSet<String> = HashSet::new();

        // 1. Live Shell_NotifyIconW (WM_COPYDATA) entries — captures EVERY newly created tray icon immediately!
        if let Ok(mut live_map) = live_tray().entries.lock() {
            live_map.retain(|_, e| unsafe {
                IsWindow(Some(HWND(e.owner_hwnd as isize as *mut c_void))).as_bool()
            });
            for entry in live_map.values() {
                if entry.hidden {
                    continue;
                }
                let stem = normalize_exe_stem(&entry.exe_path);
                if !stem.is_empty() && is_noise_exe_stem(&stem) {
                    continue;
                }
                if !stem.is_empty() {
                    live_stems.insert(stem.clone());
                }
                let tooltip = if !entry.tooltip.is_empty() {
                    entry.tooltip.clone()
                } else if !stem.is_empty() {
                    stem.clone()
                } else {
                    format!("Tray #{}", entry.u_id)
                };
                let icon_hash = if !entry.exe_path.is_empty() {
                    if let Some(cached) = icon_cache.get(&entry.exe_path) {
                        cached.as_ref().map(|(h, _)| *h)
                    } else if let Some(ext) = extract_exe_icon_bgra(&entry.exe_path) {
                        let h = ext.key;
                        new_icons.push((h, ext.bgra_premul.clone()));
                        icon_cache.insert(entry.exe_path.clone(), Some((h, ext.bgra_premul)));
                        Some(h)
                    } else {
                        icon_cache.insert(entry.exe_path.clone(), None);
                        None
                    }
                } else {
                    None
                };
                let id = fnv1a_64(format!("live:{:08x}:{}", entry.owner_hwnd, entry.u_id).as_bytes());
                raw_items.push(TrayItemWire {
                    id,
                    tooltip,
                    exe_path: entry.exe_path.clone(),
                    pid: entry.pid,
                    icon_hash,
                    promoted: true,
                    automation_id: format!("live:{:08x}:{}", entry.owner_hwnd, entry.u_id),
                    owner_hwnd: entry.owner_hwnd as u64,
                });
            }
        }

        for entry in reg_entries {
            let stem = normalize_exe_stem(&entry.exe_path);
            if is_noise_exe_stem(&stem) {
                continue;
            }
            let Some(live_procs) = running.get(&stem) else {
                continue;
            };
            let Some((pid, live_path)) = live_procs.iter().max_by_key(|(p, _)| *p) else {
                continue;
            };
            let resolved_path = if !live_path.is_empty() {
                live_path.clone()
            } else {
                entry.exe_path.clone()
            };
            let clean_tip = sanitize_tray_tooltip(&entry.tooltip);
            let tooltip = if !clean_tip.is_empty() {
                clean_tip
            } else {
                stem.clone()
            };
            let icon_hash = if let Some(cached) = icon_cache.get(&resolved_path) {
                cached.as_ref().map(|(h, _)| *h)
            } else if let Some(ext) = extract_exe_icon_bgra(&resolved_path) {
                let h = ext.key;
                new_icons.push((h, ext.bgra_premul.clone()));
                icon_cache.insert(resolved_path.clone(), Some((h, ext.bgra_premul)));
                Some(h)
            } else {
                icon_cache.insert(resolved_path.clone(), None);
                None
            };
            let id = fnv1a_64(format!("{}:{}", entry.subkey, stem).as_bytes());
            raw_items.push(TrayItemWire {
                id,
                tooltip,
                exe_path: resolved_path,
                pid: *pid,
                icon_hash,
                promoted: entry.promoted,
                automation_id: entry.subkey.clone(),
                owner_hwnd: 0,
            });
        }

        let usb_drives = detect_removable_usb_drives();
        if !usb_drives.is_empty() {
            let transfer_busy = shell_protocol::read_shared_transfer_snapshot(6000)
                .is_some_and(|s| s.active_count > 0 && s.state == shell_protocol::TransferRingState::Running);
            let usb_cache_key = if transfer_busy {
                "sys:usb-eject-busy".to_string()
            } else {
                "sys:usb-eject".to_string()
            };
            let hu = if let Some(Some((h, _))) = icon_cache.get(&usb_cache_key) {
                *h
            } else {
                let (h, bgra_u) = if transfer_busy {
                    build_synthetic_test_icon(148, 163, 184) // Grayed out while transfers are active
                } else {
                    build_synthetic_test_icon(56, 188, 248)
                };
                new_icons.push((h, bgra_u.clone()));
                icon_cache.insert(usb_cache_key, Some((h, bgra_u)));
                h
            };
            let tip = if transfer_busy {
                format!("安全弹出 ({}) — 有传输进行中（已禁止弹出）", usb_drives.join(", "))
            } else {
                format!("安全弹出移动设备 ({})", usb_drives.join(", "))
            };
            raw_items.push(TrayItemWire {
                id: SYSTEM_USB_TRAY_ID,
                tooltip: tip,
                exe_path: "luma-safe-eject".to_string(),
                pid: 0,
                icon_hash: Some(hu),
                promoted: true,
                automation_id: "sys:usb-eject".to_string(),
                owner_hwnd: 0,
            });
        }

        if is_test_tray_enabled() {
            let (ha, ba) = build_synthetic_test_icon(56, 189, 248);
            let (hb, bb) = build_synthetic_test_icon(168, 85, 247);
            new_icons.push((ha, ba));
            new_icons.push((hb, bb));
            raw_items.push(TrayItemWire {
                id: TEST_TRAY_ID_A,
                tooltip: "LumaTrayTestA".to_string(),
                exe_path: "luma-tray-test-a.exe".to_string(),
                pid: std::process::id(),
                icon_hash: Some(ha),
                promoted: true,
                automation_id: "LumaTestTrayA".to_string(),
                owner_hwnd: 0,
            });
            raw_items.push(TrayItemWire {
                id: TEST_TRAY_ID_B,
                tooltip: "LumaTrayTestB".to_string(),
                exe_path: "luma-tray-test-b.exe".to_string(),
                pid: std::process::id(),
                icon_hash: Some(hb),
                promoted: true,
                automation_id: "LumaTestTrayB".to_string(),
                owner_hwnd: 0,
            });
        }

        recency.update(&running, &live_stems);
        let ranked = rank_and_dedup_tray_items_with_recency(raw_items, recency.recency_map(), 64);
        (ranked, new_icons)
    }

    struct FindPidCtx {
        target_pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn find_pid_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let ctx = &mut *(lparam.0 as *mut FindPidCtx);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != ctx.target_pid {
                return BOOL(1);
            }
            // NEVER force-show hidden internal helper windows (e.g. `vmware-tray Main UI Window`)!
            if !IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
            if !owner.0.is_null() {
                return BOOL(1);
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 {
                return BOOL(1);
            }
            let mut tbuf = [0u16; 128];
            let tlen = GetWindowTextW(hwnd, &mut tbuf);
            if tlen > 0 {
                let title = String::from_utf16_lossy(&tbuf[..tlen as usize]);
                let tl = title.to_ascii_lowercase();
                if tl.contains("vmware-tray") || tl.contains("main ui window") {
                    return BOOL(1);
                }
            }
            ctx.found = Some(hwnd);
            BOOL(0)
        }
    }

    fn spawn_tray_popup_origin_guard(target_pid: u32, click_x: i32, click_y: i32) {
        if target_pid == 0 {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("luma-tray-menu-guard".to_string())
            .spawn(move || {
                use windows::Win32::Foundation::{POINT, RECT};
                use windows::Win32::Graphics::Gdi::{
                    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
                };
                use windows::Win32::UI::WindowsAndMessaging::{
                    GetClassNameW, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
                    IsWindowVisible, SetWindowPos, GWL_EXSTYLE, GWL_STYLE, SWP_NOACTIVATE,
                    SWP_NOSIZE, SWP_NOZORDER, WS_EX_TOPMOST, WS_POPUP,
                };
                struct GuardCtx {
                    pid: u32,
                    found: Option<(HWND, RECT)>,
                }
                unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
                    unsafe {
                        let ctx = &mut *(lp.0 as *mut GuardCtx);
                        if !IsWindowVisible(hwnd).as_bool() {
                            return BOOL(1);
                        }
                        let mut p = 0u32;
                        let _ = GetWindowThreadProcessId(hwnd, Some(&mut p));
                        if p != ctx.pid {
                            return BOOL(1);
                        }
                        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
                        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                        let mut cls = [0u16; 32];
                        let len = GetClassNameW(hwnd, &mut cls);
                        let is_menu_cls = len > 0 && String::from_utf16_lossy(&cls[..len as usize]) == "#32768";
                        let is_popup = (style & WS_POPUP.0) != 0 || (ex & WS_EX_TOPMOST.0) != 0;
                        if !is_menu_cls && !is_popup {
                            return BOOL(1);
                        }
                        let mut rc = RECT::default();
                        if GetWindowRect(hwnd, &mut rc).is_ok() {
                            let w = rc.right - rc.left;
                            let h = rc.bottom - rc.top;
                            if w >= 60 && h >= 40 && w <= 700 && h <= 900 && rc.left <= 6 && rc.top <= 6 {
                                ctx.found = Some((hwnd, rc));
                                return BOOL(0);
                            }
                        }
                        BOOL(1)
                    }
                }
                for delay_ms in [25u64, 45, 70, 90] {
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    let mut ctx = GuardCtx { pid: target_pid, found: None };
                    unsafe {
                        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut GuardCtx as isize));
                        if let Some((hwnd, rc)) = ctx.found {
                            let w = rc.right - rc.left;
                            let h = rc.bottom - rc.top;
                            let mut mi = MONITORINFO {
                                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                                ..Default::default()
                            };
                            let hmon = MonitorFromPoint(POINT { x: click_x, y: click_y }, MONITOR_DEFAULTTONEAREST);
                            let (wl, wt, wr, wb) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                                (mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom)
                            } else {
                                (0, 0, 1920, 1080)
                            };
                            let mut nx = click_x - w / 2;
                            let mut ny = click_y + 10;
                            if nx + w > wr - 8 { nx = wr - w - 8; }
                            if nx < wl + 8 { nx = wl + 8; }
                            if ny + h > wb - 8 { ny = (click_y - h - 10).max(wt + 8); }
                            if ny < wt + 8 { ny = wt + 8; }
                            let _ = SetWindowPos(
                                hwnd,
                                None,
                                nx,
                                ny,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                            break;
                        }
                    }
                }
            });
    }

    fn detect_removable_usb_drives() -> Vec<String> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLogicalDrives() -> u32;
            fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
        }
        const DRIVE_REMOVABLE_U32: u32 = 2;
        let mut out = Vec::new();
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u32 {
            if (mask & (1 << i)) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root = format!("{letter}:\\\0");
            let wide: Vec<u16> = root.encode_utf16().collect();
            let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
            if kind == DRIVE_REMOVABLE_U32 {
                out.push(format!("{letter}:"));
            }
        }
        out
    }


    fn show_eject_notice(title: &str, body: &str, is_warning: bool) {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK};
        let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let b: Vec<u16> = body.encode_utf16().chain(Some(0)).collect();
        let flags = MB_OK | if is_warning { MB_ICONWARNING } else { MB_ICONINFORMATION };
        unsafe {
            let _ = MessageBoxW(None, PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), flags);
        }
    }

    fn broadcast_device_change() {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_DEVICECHANGE,
        };
        const DBT_DEVNODES_CHANGED: usize = 0x0007;
        let mut _res = 0usize;
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_DEVICECHANGE,
                WPARAM(DBT_DEVNODES_CHANGED),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                400,
                Some(&mut _res),
            );
        }
    }

    /// Queries Windows Restart Manager (dynamically loaded `rstrtmgr.dll`) for processes
    /// holding open handles under `drive:\` when `FSCTL_LOCK_VOLUME` fails.
    fn query_volume_locking_processes(drive: char) -> Vec<String> {
        #[repr(C)]
        struct RmUniqueProcess {
            pid: u32,
            start_time_low: u32,
            start_time_high: u32,
        }
        #[repr(C)]
        struct RmProcessInfo {
            process: RmUniqueProcess,
            app_name: [u16; 256],
            service_short_name: [u16; 64],
            app_type: u32,
            app_status: u32,
            ts_session_id: u32,
            restartable: i32,
        }
        type FnRmStartSession = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
        type FnRmRegisterResources = unsafe extern "system" fn(
            u32, u32, *const *const u16, u32, *const std::ffi::c_void, u32, *const *const u16,
        ) -> u32;
        type FnRmGetList = unsafe extern "system" fn(
            u32, *mut u32, *mut u32, *mut RmProcessInfo, *mut u32,
        ) -> u32;
        type FnRmEndSession = unsafe extern "system" fn(u32) -> u32;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(name: *const u16) -> isize;
            fn GetProcAddress(hmod: isize, name: *const u8) -> isize;
            fn FreeLibrary(hmod: isize) -> i32;
        }

        let dll_w: Vec<u16> = "rstrtmgr.dll\0".encode_utf16().collect();
        let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
        if hmod == 0 {
            return Vec::new();
        }
        let mut names = Vec::new();
        unsafe {
            let p_start = GetProcAddress(hmod, b"RmStartSession\0".as_ptr());
            let p_reg = GetProcAddress(hmod, b"RmRegisterResources\0".as_ptr());
            let p_list = GetProcAddress(hmod, b"RmGetList\0".as_ptr());
            let p_end = GetProcAddress(hmod, b"RmEndSession\0".as_ptr());
            if p_start != 0 && p_reg != 0 && p_list != 0 && p_end != 0 {
                let rm_start: FnRmStartSession = std::mem::transmute(p_start);
                let rm_reg: FnRmRegisterResources = std::mem::transmute(p_reg);
                let rm_list: FnRmGetList = std::mem::transmute(p_list);
                let rm_end: FnRmEndSession = std::mem::transmute(p_end);

                let mut session: u32 = 0;
                let mut key = [0u16; 64];
                if rm_start(&mut session, 0, key.as_mut_ptr()) == 0 {
                    // Register drive root and top-level files on the volume
                    let mut paths_w: Vec<Vec<u16>> = Vec::new();
                    let root = format!("{drive}:\\");
                    paths_w.push(root.encode_utf16().chain(Some(0)).collect());
                    if let Ok(rd) = std::fs::read_dir(&root) {
                        for ent in rd.flatten().take(48) {
                            let s = ent.path().to_string_lossy().into_owned();
                            paths_w.push(s.encode_utf16().chain(Some(0)).collect());
                        }
                    }
                    let ptrs: Vec<*const u16> = paths_w.iter().map(|v| v.as_ptr()).collect();
                    let _ = rm_reg(
                        session,
                        ptrs.len() as u32,
                        ptrs.as_ptr(),
                        0,
                        std::ptr::null(),
                        0,
                        std::ptr::null(),
                    );
                    let mut needed: u32 = 0;
                    let mut count: u32 = 0;
                    let mut reasons: u32 = 0;
                    let rc = rm_list(session, &mut needed, &mut count, std::ptr::null_mut(), &mut reasons);
                    if rc == 234 && needed > 0 {
                        let cap = (needed as usize).min(32);
                        let mut infos: Vec<RmProcessInfo> = Vec::with_capacity(cap);
                        let mut got = cap as u32;
                        if rm_list(session, &mut needed, &mut got, infos.as_mut_ptr(), &mut reasons) == 0 {
                            infos.set_len((got as usize).min(cap));
                            for info in &infos {
                                let nul = info.app_name.iter().position(|&c| c == 0).unwrap_or(info.app_name.len());
                                let app = String::from_utf16_lossy(&info.app_name[..nul]).trim().to_string();
                                if !app.is_empty() && !names.contains(&app) {
                                    names.push(format!("{app} (PID {})", info.process.pid));
                                }
                            }
                        }
                    }
                    let _ = rm_end(session);
                }
            }
            let _ = FreeLibrary(hmod);
        }
        names
    }

    /// Self-owned safe eject (r123):
    /// `IOCTL_STORAGE_MEDIA_REMOVAL` (allow) -> `FSCTL_LOCK_VOLUME` -> `FSCTL_DISMOUNT_VOLUME` -> `IOCTL_STORAGE_EJECT_MEDIA`.
    fn safe_eject_removable_drive(drive: char) -> Result<String, String> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateFileW(
                lpFileName: *const u16,
                dwDesiredAccess: u32,
                dwShareMode: u32,
                lpSecurityAttributes: *const std::ffi::c_void,
                dwCreationDisposition: u32,
                dwFlagsAndAttributes: u32,
                hTemplateFile: isize,
            ) -> isize;
            fn DeviceIoControl(
                hDevice: isize,
                dwIoControlCode: u32,
                lpInBuffer: *const std::ffi::c_void,
                nInBufferSize: u32,
                lpOutBuffer: *mut std::ffi::c_void,
                nOutBufferSize: u32,
                lpBytesReturned: *mut u32,
                lpOverlapped: *mut std::ffi::c_void,
            ) -> i32;
            fn GetLastError() -> u32;
        }
        const INVALID_HANDLE: isize = -1;
        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_SHARE_WRITE: u32 = 0x0000_0002;
        const OPEN_EXISTING: u32 = 3;
        const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = 0x002D_4804;
        const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;
        const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
        const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;

        let vol_path: Vec<u16> = format!("\\\\.\\{drive}:\0").encode_utf16().collect();
        let h = unsafe {
            CreateFileW(
                vol_path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if h == INVALID_HANDLE {
            let err = unsafe { GetLastError() };
            return Err(format!("无法打开卷 {drive}:（错误码 {err}）"));
        }

        struct VolGuard(isize);
        impl Drop for VolGuard {
            fn drop(&mut self) {
                unsafe {
                    #[link(name = "kernel32")]
                    unsafe extern "system" {
                        fn CloseHandle(hObject: isize) -> i32;
                    }
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let _guard = VolGuard(h);
        let mut bytes_ret: u32 = 0;

        // 1. Allow media removal
        let prevent: u8 = 0;
        unsafe {
            let _ = DeviceIoControl(
                h,
                IOCTL_STORAGE_MEDIA_REMOVAL,
                (&prevent as *const u8).cast(),
                1,
                std::ptr::null_mut(),
                0,
                &mut bytes_ret,
                std::ptr::null_mut(),
            );
        }

        // 2. Lock volume (retry 3x)
        let mut locked = false;
        for _ in 0..3 {
            let ok = unsafe {
                DeviceIoControl(
                    h,
                    FSCTL_LOCK_VOLUME,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    &mut bytes_ret,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 {
                locked = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        if !locked {
            let lockers = query_volume_locking_processes(drive);
            if lockers.is_empty() {
                return Err(format!("卷 {drive}: 正被占用，无法锁定弹出，请先关闭该驱动器上的文件或程序"));
            } else {
                return Err(format!("卷 {drive}: 正被以下程序占用：{}", lockers.join("、")));
            }
        }

        // 3. Dismount volume
        let dismounted = unsafe {
            DeviceIoControl(
                h,
                FSCTL_DISMOUNT_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        if dismounted == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("卷 {drive}: 卸载失败（错误码 {err}）"));
        }

        // 4. Eject media
        let ejected = unsafe {
            DeviceIoControl(
                h,
                IOCTL_STORAGE_EJECT_MEDIA,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        if ejected == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("卷 {drive}: 已卸载，但弹出指令返回错误码 {err}，可尝试重新插拔"));
        }

        Ok(format!("移动设备 {drive}: 已安全弹出，现在可以拔出"))
    }

    pub fn activate_tray_item(item: &TrayItemWire, kind: TrayClickKind, screen_x: i32, screen_y: i32) -> (bool, String) {
        if item.id == SYSTEM_USB_TRAY_ID {
            if let Some(snap) = shell_protocol::read_shared_transfer_snapshot(6000)
                && snap.active_count > 0
                && snap.state == shell_protocol::TransferRingState::Running
            {
                show_eject_notice(
                    "LumaShell — 禁止弹出",
                    "当前有文件传输正在进行中，已禁止弹出移动设备。\n请等待传输完成或手动取消后再弹出。",
                    true,
                );
                return (false, "blocked-active-transfer".to_string());
            }
            let drives = detect_removable_usb_drives();
            if drives.is_empty() {
                return (false, "no-removable-drives".to_string());
            }
            let mut results = Vec::new();
            let mut any_err = false;
            for d in drives {
                if let Some(ch) = d.chars().next() {
                    match safe_eject_removable_drive(ch) {
                        Ok(msg) => results.push(msg),
                        Err(err) => {
                            any_err = true;
                            results.push(err);
                        }
                    }
                }
            }
            // Broadcast WM_DEVICECHANGE so luma-files & shell immediately refresh drive list & sidebar
            broadcast_device_change();
            show_eject_notice(
                if any_err { "LumaShell — 弹出受阻" } else { "LumaShell — 安全弹出完成" },
                &results.join("\n"),
                any_err,
            );
            return (!any_err, if any_err { "eject-busy" } else { "eject-ok" }.to_string());
        }
        if item.id == TEST_TRAY_ID_A || item.id == TEST_TRAY_ID_B {
            return (true, format!("synthetic-{kind:?}"));
        }
        let item_stem = normalize_exe_stem(&item.exe_path);
        let live_match: Option<(u32, u32, u32, u32, u32)> = live_tray().entries.lock().ok().and_then(|map| {
            if item.automation_id.starts_with("live:") {
                for e in map.values() {
                    if format!("live:{:08x}:{}", e.owner_hwnd, e.u_id) == item.automation_id && e.callback_msg != 0 {
                        return Some((e.owner_hwnd, e.u_id, e.callback_msg, e.pid, e.u_version));
                    }
                }
            }
            if item.pid != 0 {
                for e in map.values() {
                    if e.pid == item.pid && e.callback_msg != 0 {
                        return Some((e.owner_hwnd, e.u_id, e.callback_msg, e.pid, e.u_version));
                    }
                }
            }
            if !item_stem.is_empty() {
                for e in map.values() {
                    if e.callback_msg != 0 && normalize_exe_stem(&e.exe_path) == item_stem {
                        return Some((e.owner_hwnd, e.u_id, e.callback_msg, e.pid, e.u_version));
                    }
                }
            }
            None
        });

        if let Some((owner_raw, u_id, cb_msg, pid, u_ver)) = live_match {
            let owner_h = HWND(owner_raw as isize as *mut c_void);
            unsafe {
                if IsWindow(Some(owner_h)).as_bool() {
                    const WM_LBUTTONDOWN_U32: u32 = 0x0201;
                    const WM_RBUTTONDOWN_U32: u32 = 0x0204;
                    const WM_CONTEXTMENU_U32: u32 = 0x007B;
                    // Native Explorer fast path per Microsoft Learn (Shell_NotifyIconW / NOTIFYICONDATAW):
                    // Never block on AttachThreadInput or SendInput; simply grant foreground permission
                    // via AllowSetForegroundWindow and deliver via non-blocking SendNotifyMessageW!
                    {
                        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, ASFW_ANY};
                        let _ = AllowSetForegroundWindow(pid);
                        let _ = AllowSetForegroundWindow(ASFW_ANY);
                        // Microsoft KB135788: owner_h MUST be foreground before opening a TrackPopupMenu
                        // so clicking anywhere outside cleanly dismisses the native tray menu!
                        if matches!(kind, TrayClickKind::RightClick | TrayClickKind::LeftClick) {
                            let _ = SetForegroundWindow(owner_h);
                        }
                        let make_wp_xy = (((screen_y as i16 as u16) as usize) << 16) | ((screen_x as i16 as u16) as usize);
                        let make_lp_v4 = |ev: u32| -> LPARAM {
                            LPARAM((((u_id & 0xFFFF) << 16) | (ev & 0xFFFF)) as isize)
                        };
                        // Use PostMessageW (non-blocking AND populates MSG.pt so GetMessagePos() returns real cursor coords instead of (0,0)!)
                        if u_ver >= 4 {
                            // NOTIFYICON_VERSION_4: wParam = MAKEWPARAM(x, y), lParam = MAKELPARAM(event, uID)
                            match kind {
                                TrayClickKind::RightClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_RBUTTONDOWN_U32));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_RBUTTONUP));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_CONTEXTMENU_U32));
                                }
                                TrayClickKind::LeftClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_LBUTTONDOWN_U32));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_LBUTTONUP));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(0x0400));
                                }
                                TrayClickKind::DoubleClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_LBUTTONDBLCLK));
                                }
                                TrayClickKind::MiddleClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(make_wp_xy), make_lp_v4(WM_MBUTTONUP));
                                }
                            }
                        } else if u_ver == 3 {
                            // NOTIFYICON_VERSION (v3): wParam = uID, lParam = event (including WM_CONTEXTMENU)
                            match kind {
                                TrayClickKind::RightClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_RBUTTONDOWN_U32 as isize));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_RBUTTONUP as isize));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_CONTEXTMENU_U32 as isize));
                                }
                                TrayClickKind::LeftClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_LBUTTONDOWN_U32 as isize));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_LBUTTONUP as isize));
                                }
                                TrayClickKind::DoubleClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_LBUTTONDBLCLK as isize));
                                }
                                TrayClickKind::MiddleClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_MBUTTONUP as isize));
                                }
                            }
                        } else {
                            // Legacy v0: wParam = uID, lParam = WM_RBUTTONDOWN/WM_RBUTTONUP + WM_CONTEXTMENU
                            match kind {
                                TrayClickKind::RightClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_RBUTTONDOWN_U32 as isize));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_RBUTTONUP as isize));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_CONTEXTMENU_U32 as isize));
                                }
                                TrayClickKind::LeftClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_LBUTTONDOWN_U32 as isize));
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_LBUTTONUP as isize));
                                }
                                TrayClickKind::DoubleClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_LBUTTONDBLCLK as isize));
                                }
                                TrayClickKind::MiddleClick => {
                                    let _ = PostMessageW(Some(owner_h), cb_msg, WPARAM(u_id as usize), LPARAM(WM_MBUTTONUP as isize));
                                }
                            }
                        }
                        // Guard against apps whose Shell_NotifyIconGetRect() returns (0,0,0,0) while Shell_TrayWnd is hidden:
                        // if a small popup/menu window for this PID appears stuck at (0,0) right after a left/right click,
                        // reposition it directly under the clicked tray icon!
                        // Microsoft Learn TrackPopupMenu remarks: post WM_NULL so 2nd click never self-dismisses!
                        let _ = PostMessageW(Some(owner_h), 0x0000, WPARAM(0), LPARAM(0));
                        if matches!(kind, TrayClickKind::LeftClick | TrayClickKind::RightClick) && (screen_x > 24 || screen_y > 24) {
                            spawn_tray_popup_origin_guard(pid, screen_x, screen_y);
                        }
                    }
                    return (true, format!("live-v{u_ver}-cb=0x{cb_msg:X}"));
                }
            }
        }
        match kind {
            TrayClickKind::LeftClick | TrayClickKind::DoubleClick => {
                let mut ctx = FindPidCtx {
                    target_pid: item.pid,
                    found: None,
                };
                unsafe {
                    let _ = EnumWindows(
                        Some(find_pid_window_proc),
                        LPARAM(&mut ctx as *mut FindPidCtx as isize),
                    );
                    if let Some(hwnd) = ctx.found
                        && IsWindow(Some(hwnd)).as_bool()
                    {
                        let _ = AllowSetForegroundWindow(item.pid);
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                        return (
                            true,
                            format!("restored-hwnd=0x{:X}", hwnd.0 as usize),
                        );
                    }
                    let stem = normalize_exe_stem(&item.exe_path);
                    let is_tray_daemon = stem.ends_with("-tray") || stem.ends_with("tray") && stem != "twinkle tray";
                    if !is_tray_daemon && !item.exe_path.is_empty() && std::path::Path::new(&item.exe_path).exists() {
                        let wide: Vec<u16> = item
                            .exe_path
                            .encode_utf16()
                            .chain(std::iter::once(0))
                            .collect();
                        let res = ShellExecuteW(
                            None,
                            w!("open"),
                            PCWSTR(wide.as_ptr()),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            SW_SHOW,
                        );
                        if (res.0 as isize) > 32 {
                            return (true, "woke-single-instance".to_string());
                        }
                    }
                }
                (false, "no-restorable-window".to_string())
            }
            TrayClickKind::RightClick | TrayClickKind::MiddleClick => {
                (true, format!("routed-{kind:?}"))
            }
        }
    }

    pub fn run_bridge() {
        let stdout = io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        let _ = write_ipc_frame(
            &mut writer,
            &TrayBridgeToHost::Ready {
                pid: std::process::id(),
                source: "live-shell-notifyicon+registry".to_string(),
            },
        );

        let (tx, rx) = mpsc::channel::<HostToTrayBridge>();
        let (proxy_tray_hwnd, proxy_tray_thread) = spawn_live_tray_host(tx.clone());
        let _reader_thread = std::thread::Builder::new()
            .name("tray-bridge-stdin".to_string())
            .spawn(move || {
                let stdin = io::stdin();
                let mut reader = BufReader::new(stdin.lock());
                loop {
                    match read_ipc_frame::<_, HostToTrayBridge>(&mut reader) {
                        Ok(Some(cmd)) => {
                            let is_shutdown = matches!(cmd, HostToTrayBridge::Shutdown);
                            if tx.send(cmd).is_err() || is_shutdown {
                                break;
                            }
                        }
                        Ok(None) | Err(_) => {
                            let _ = tx.send(HostToTrayBridge::Shutdown);
                            break;
                        }
                    }
                }
            });

        let mut icon_cache: HashMap<String, Option<(u64, Vec<u8>)>> = HashMap::new();
        let mut stem_path_cache: HashMap<String, String> = HashMap::new();
        let mut reg_cache: (Option<std::time::Instant>, Vec<RegNotifyEntry>) = (None, Vec::new());
        let mut recency = TrayRecencyTracker::new();
        let mut last_publish_at = std::time::Instant::now() - Duration::from_secs(10);
        let mut sent_icons: HashSet<u64> = HashSet::new();
        let mut last_items: Vec<TrayItemWire> = Vec::new();
        let mut seq: u64 = 0;

        let publish = |force: bool,
                           writer: &mut BufWriter<io::StdoutLock<'_>>,
                           icon_cache: &mut HashMap<String, Option<(u64, Vec<u8>)>>,
                           stem_path_cache: &mut HashMap<String, String>,
                           reg_cache: &mut (Option<std::time::Instant>, Vec<RegNotifyEntry>),
                           recency: &mut TrayRecencyTracker,
                           sent_icons: &mut HashSet<u64>,
                           last_items: &mut Vec<TrayItemWire>,
                           seq: &mut u64|
         -> bool {
            let (items, new_icons) = discover_tray_items(icon_cache, stem_path_cache, reg_cache, recency);
            for (hash, bgra) in new_icons {
                if sent_icons.insert(hash) {
                    let msg = TrayBridgeToHost::IconData {
                        icon_hash: hash,
                        width: 32,
                        height: 32,
                        bgra_b64: encode_base64(&bgra),
                    };
                    if write_ipc_frame(writer, &msg).is_err() {
                        return false;
                    }
                }
            }
            if force || items != *last_items {
                *seq += 1;
                *last_items = items.clone();
                let snap = TrayBridgeToHost::Snapshot { seq: *seq, items };
                if write_ipc_frame(writer, &snap).is_err() {
                    return false;
                }
            }
            true
        };

        if !publish(
            true,
            &mut writer,
            &mut icon_cache,
            &mut stem_path_cache,
            &mut reg_cache,
            &mut recency,
            &mut sent_icons,
            &mut last_items,
            &mut seq,
        ) {
            return;
        }

        loop {
            match rx.recv_timeout(Duration::from_millis(3000)) {
                Ok(HostToTrayBridge::Shutdown) => break,
                Ok(HostToTrayBridge::Refresh) => {
                    // Coalesce burst Refresh signals and enforce a 350ms debounce floor
                    let mut should_shutdown = false;
                    while let Ok(extra) = rx.try_recv() {
                        if matches!(extra, HostToTrayBridge::Shutdown) {
                            should_shutdown = true;
                            break;
                        }
                    }
                    if should_shutdown {
                        break;
                    }
                    if last_publish_at.elapsed() < Duration::from_millis(350) {
                        continue;
                    }
                    last_publish_at = std::time::Instant::now();
                    if !publish(
                        false,
                        &mut writer,
                        &mut icon_cache,
                        &mut stem_path_cache,
                        &mut reg_cache,
                        &mut recency,
                        &mut sent_icons,
                        &mut last_items,
                        &mut seq,
                    ) {
                        break;
                    }
                }
                Ok(HostToTrayBridge::Ping { seq: pseq }) => {
                    if write_ipc_frame(&mut writer, &TrayBridgeToHost::Pong { seq: pseq }).is_err()
                    {
                        break;
                    }
                }
                Ok(HostToTrayBridge::Activate {
                    id,
                    kind,
                    screen_x,
                    screen_y,
                }) => {
                    let (ok, detail) = if let Some(item) = last_items.iter().find(|i| i.id == id) {
                        activate_tray_item(item, kind, screen_x, screen_y)
                    } else {
                        (false, "tray-item-not-found".to_string())
                    };
                    if write_ipc_frame(
                        &mut writer,
                        &TrayBridgeToHost::ActionResult {
                            id,
                            kind,
                            ok,
                            detail,
                        },
                    )
                    .is_err()
                    {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    last_publish_at = std::time::Instant::now();
                    if !publish(
                        false,
                        &mut writer,
                        &mut icon_cache,
                        &mut stem_path_cache,
                        &mut reg_cache,
                        &mut recency,
                        &mut sent_icons,
                        &mut last_items,
                        &mut seq,
                    ) {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        // Cleanly destroy proxy Shell_TrayWnd on exit so native Explorer taskbar resumes cleanly!
        let ph = proxy_tray_hwnd.load(std::sync::atomic::Ordering::Relaxed);
        if ph != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(ph as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        let _ = proxy_tray_thread.join();
    }
}

#[cfg(not(windows))]
mod non_win {
    pub fn run_bridge() {
        eprintln!("tray-bridge requires Windows 11");
    }
}

fn main() {
    #[cfg(windows)]
    win_tray::run_bridge();
    #[cfg(not(windows))]
    non_win::run_bridge();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_stem_normalization_and_noise_filtering() {
        assert_eq!(
            normalize_exe_stem(r#""C:\Program Files\Clash Verge\clash-verge.exe""#),
            "clash-verge"
        );
        assert_eq!(normalize_exe_stem(r"\??\C:\Windows\explorer.exe"), "explorer");
        assert!(is_noise_exe_stem("explorer"));
        assert!(is_noise_exe_stem("tray-bridge"));
        assert!(!is_noise_exe_stem("clash-verge"));
        assert!(!is_noise_exe_stem("qq"));
    }

    #[test]
    fn rank_and_dedup_promotes_and_merges() {
        let items = vec![
            TrayItemWire {
                id: 1,
                tooltip: "Zeta".into(),
                exe_path: r"C:\Apps\zeta.exe".into(),
                pid: 100,
                icon_hash: None,
                promoted: false,
                automation_id: "1".into(),
                owner_hwnd: 0,
            },
            TrayItemWire {
                id: 2,
                tooltip: "Alpha".into(),
                exe_path: r"C:\Apps\alpha.exe".into(),
                pid: 200,
                icon_hash: Some(99),
                promoted: true,
                automation_id: "2".into(),
                owner_hwnd: 0,
            },
            TrayItemWire {
                id: 3,
                tooltip: "".into(),
                exe_path: r"C:\Apps\zeta.exe".into(),
                pid: 100,
                icon_hash: Some(77),
                promoted: true,
                automation_id: "3".into(),
                owner_hwnd: 0,
            },
        ];
        let ranked = rank_and_dedup_tray_items(items, 8);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].tooltip, "Alpha");
        assert_eq!(ranked[1].tooltip, "Zeta");
        assert!(ranked[1].promoted);
        assert_eq!(ranked[1].icon_hash, Some(77));
    }

    #[test]
    fn synthetic_test_icon_is_valid_32x32_premul_bgra() {
        let (h, bgra) = build_synthetic_test_icon(56, 189, 248);
        assert_ne!(h, 0);
        assert_eq!(bgra.len(), 32 * 32 * 4);
        let center = (16 * 32 + 16) * 4;
        assert_eq!(bgra[center + 3], 255);
    }

    #[test]
    fn parses_shell_tray_copydata_add_and_delete() {
        let mut buf = vec![0u8; 300];
        buf[0..4].copy_from_slice(&0x3475_3423u32.to_le_bytes()); // dwSignature
        buf[4..8].copy_from_slice(&0u32.to_le_bytes());           // NIM_ADD
        // nid starts at 8: cbSize(0), hWnd(4), uID(8), uFlags(12), uCallback(16), hIcon(20), szTip(24)
        buf[8 + 4..8 + 8].copy_from_slice(&0x0012_3456u32.to_le_bytes());
        buf[8 + 8..8 + 12].copy_from_slice(&7u32.to_le_bytes());
        buf[8 + 12..8 + 16].copy_from_slice(&0x7u32.to_le_bytes()); // NIF_MESSAGE|ICON|TIP
        buf[8 + 16..8 + 20].copy_from_slice(&0x8001u32.to_le_bytes());
        for (i, u) in "Quota Monitor".encode_utf16().enumerate() {
            buf[8 + 24 + i * 2..8 + 24 + i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        let parsed = parse_shell_tray_copydata(&buf).expect("valid SHELLTRAYDATA");
        assert_eq!(parsed.message, 0);
        assert_eq!(parsed.owner_hwnd, 0x0012_3456);
        assert_eq!(parsed.u_id, 7);
        assert_eq!(parsed.callback_msg, 0x8001);
        assert_eq!(parsed.tooltip.as_deref(), Some("Quota Monitor"));
    }

    #[test]
    fn recency_tracker_promotes_restarted_tray_app_to_front_without_16_cap() {
        let mut tracker = TrayRecencyTracker::new();
        let mut p0: HashMap<String, Vec<(u32, String)>> = HashMap::new();
        p0.insert("alpha".to_string(), vec![(100, r"C:\alpha.exe".to_string())]);
        p0.insert("pythonw".to_string(), vec![(38480, r"C:\pythonw.exe".to_string())]);
        tracker.update(&p0, &HashSet::new());
        assert!(tracker.recency_map().is_empty());

        // Kill pythonw
        let mut p1 = p0.clone();
        p1.remove("pythonw");
        tracker.update(&p1, &HashSet::new());

        // Restart pythonw with new pid 32900 -> must get recency > 0
        let mut p2 = p1.clone();
        p2.insert("pythonw".to_string(), vec![(32900, r"C:\pythonw.exe".to_string())]);
        tracker.update(&p2, &HashSet::new());
        assert!(*tracker.recency_map().get("pythonw").unwrap_or(&0) > 0);

        // Build 20 items (exceeding old 16 cap) with pythonw unpromoted alphabetically late
        let mut items: Vec<TrayItemWire> = (0..19)
            .map(|i| TrayItemWire {
                id: i as u64 + 1,
                tooltip: format!("App{:02}", i),
                exe_path: format!(r"C:\app{:02}.exe", i),
                pid: 1000 + i as u32,
                icon_hash: Some(i as u64 + 1),
                promoted: true,
                automation_id: format!("k{i}"),
                owner_hwnd: 0,
            })
            .collect();
        items.push(TrayItemWire {
            id: 99,
            tooltip: "QuotaViewer".to_string(),
            exe_path: r"C:\pythonw.exe".to_string(),
            pid: 32900,
            icon_hash: Some(99),
            promoted: false,
            automation_id: "q".to_string(),
                owner_hwnd: 0,
        });
        let ranked = rank_and_dedup_tray_items_with_recency(items, tracker.recency_map(), 64);
        assert_eq!(ranked.len(), 20);
        assert_eq!(ranked[0].tooltip, "QuotaViewer");
        assert!(ranked[0].promoted);
    }

    #[test]
    fn tooltip_sanitization_keeps_first_line() {
        assert_eq!(
            sanitize_tray_tooltip("火绒安全软件\r\n版本号: 6.0.3.0\r\n病毒库: 2024"),
            "火绒安全软件"
        );
        assert_eq!(sanitize_tray_tooltip("\n  Clash Verge  \n"), "Clash Verge");
        assert_eq!(sanitize_tray_tooltip("   "), "");
    }

    #[test]
    fn tray_identity_isolates_multi_icon_app_and_same_name_different_paths() {
        let items = vec![
            // Same app (HWiNFO) with two distinct live tray icons (CPU & GPU)
            TrayItemWire {
                id: 101,
                tooltip: "CPU 45%".into(),
                exe_path: r"C:\Tools\HWiNFO\hwinfo64.exe".into(),
                pid: 5000,
                icon_hash: Some(11),
                promoted: true,
                automation_id: "live:00010020:1".into(),
                owner_hwnd: 0x0001_0020,
            },
            TrayItemWire {
                id: 102,
                tooltip: "GPU 32C".into(),
                exe_path: r"C:\Tools\HWiNFO\hwinfo64.exe".into(),
                pid: 5000,
                icon_hash: Some(12),
                promoted: true,
                automation_id: "live:00010020:2".into(),
                owner_hwnd: 0x0001_0020,
            },
            // Two distinct registry apps with identical basename `monitor.exe` in different folders
            TrayItemWire {
                id: 201,
                tooltip: "Vendor A Monitor".into(),
                exe_path: r"C:\VendorA\monitor.exe".into(),
                pid: 6001,
                icon_hash: Some(21),
                promoted: false,
                automation_id: "sub_a".into(),
                owner_hwnd: 0,
            },
            TrayItemWire {
                id: 202,
                tooltip: "Vendor B Monitor".into(),
                exe_path: r"D:\VendorB\monitor.exe".into(),
                pid: 6002,
                icon_hash: Some(22),
                promoted: false,
                automation_id: "sub_b".into(),
                owner_hwnd: 0,
            },
        ];
        let ranked = rank_and_dedup_tray_items(items, 16);
        assert_eq!(ranked.len(), 4, "all 4 distinct tray icons must remain isolated");
    }

    #[test]
    fn live_icon_suppresses_duplicate_registry_fallback_for_same_exe_path() {
        let items = vec![
            TrayItemWire {
                id: 101,
                tooltip: "Clash Verge 2.5.6".into(),
                exe_path: r"C:\Program Files\Clash Verge\clash-verge.exe".into(),
                pid: 4000,
                icon_hash: Some(55),
                promoted: true,
                automation_id: "live:00010010:1".into(),
                owner_hwnd: 0x0001_0010,
            },
            // Duplicate registry fallback for the exact same exe path
            TrayItemWire {
                id: 102,
                tooltip: "Clash Verge".into(),
                exe_path: r"c:\program files\clash verge\clash-verge.exe".into(),
                pid: 4000,
                icon_hash: Some(55),
                promoted: false,
                automation_id: "reg_subkey_clash".into(),
                owner_hwnd: 0,
            },
            // Registry fallback for a different app (must be preserved)
            TrayItemWire {
                id: 103,
                tooltip: "NVIDIA Settings".into(),
                exe_path: r"C:\Program Files\NVIDIA\nvtray.exe".into(),
                pid: 4001,
                icon_hash: Some(66),
                promoted: false,
                automation_id: "reg_subkey_nv".into(),
                owner_hwnd: 0,
            },
        ];
        let ranked = rank_and_dedup_tray_items(items, 16);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].owner_hwnd, 0x0001_0010);
        assert_eq!(ranked[1].tooltip, "NVIDIA Settings");
    }
}
