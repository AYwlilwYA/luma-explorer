//! Isolated system-tray bridge child process (`tray-bridge`).
//!
//! Runs completely out-of-process from `shell-host.exe` with zero DLL injection into
//! `explorer.exe` or `dwm.exe`. Communicates over framed stdio IPC (`IpcFrameHeader`)
//! so parent exit or pipe close immediately terminates the bridge with zero orphan processes.

use platform_win32::fnv1a_64;
#[cfg(any(windows, test))]
use platform_win32::ExtractedIcon;
use shell_protocol::TrayItemWire;
use std::collections::{HashMap, HashSet};

#[cfg(windows)]
const TEST_TRAY_ID_A: u64 = 0x5452_4159_0000_0001;
#[cfg(windows)]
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
    pub guid: Option<[u8; 16]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum NotifyKey {
    Guid([u8; 16]),
    Legacy(u32, u32),
}

impl ParsedNotifyIcon {
    fn key(&self) -> NotifyKey {
        self.guid.map(NotifyKey::Guid).unwrap_or(NotifyKey::Legacy(self.owner_hwnd, self.u_id))
    }
}

impl NotifyKey {
    fn matches(self, item: &TrayItemWire, owner: u32, pid: u32) -> bool {
        pid != 0 && item.pid == pid && owner != 0 && item.owner_hwnd == owner as u64
            && item.automation_id == self.automation(owner)
    }

    fn automation(self, owner: u32) -> String {
        match self {
            Self::Guid(bytes) => format!("live:{owner:08x}:guid-{:032x}", u128::from_le_bytes(bytes)),
            Self::Legacy(hwnd, id) => format!("live:{hwnd:08x}:{id}"),
        }
    }
}

#[cfg(any(windows, test))]
fn icon_message(icon: &ExtractedIcon) -> Option<shell_protocol::TrayBridgeToHost> {
    if !platform_win32::icon_extract::valid_tray_icon(icon.key, icon.width, icon.height, &icon.bgra_premul) {
        return None;
    }
    Some(shell_protocol::TrayBridgeToHost::IconData {
        icon_hash: icon.key, width: icon.width, height: icon.height,
        bgra_b64: shell_protocol::encode_base64(&icon.bgra_premul),
    })
}

#[cfg(any(windows, test))]
fn transparent_frame() -> ExtractedIcon {
    let bgra_premul = vec![0; 32 * 32 * 4];
    ExtractedIcon { key: fnv1a_64(&bgra_premul), width: 32, height: 32, bgra_premul }
}

#[cfg(any(windows, test))]
fn tray_callback_params(version: u32, uid: u32, event: u32, x: i32, y: i32) -> (usize, isize) {
    if version == 4 {
        let xy = ((y as u16 as u32) << 16) | x as u16 as u32;
        (xy as usize, ((uid << 16) | (event & 0xffff)) as isize)
    } else {
        (uid as usize, event as isize)
    }
}

// 解析系统托盘图标位置请求中的窗口标识或 GUID。
#[cfg(any(windows, test))]
fn parse_rect_query(data: &[u8]) -> Option<(NotifyKey, u32)> {
    if data.len() != 40 { return None; }
    let word = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
    let op = word(4);
    if word(0) != 0x3475_3423 || !matches!(op, 1 | 2) || !matches!(word(8), 28 | 32 | 40) {
        return None;
    }
    let guid = data[24..40].try_into().ok()?;
    let key = if guid != [0; 16] {
        NotifyKey::Guid(guid)
    } else if word(16) != 0 {
        NotifyKey::Legacy(word(16), word(20))
    } else {
        return None;
    };
    Some((key, op))
}

// 按系统请求分别返回屏幕坐标和图标尺寸。
#[cfg(any(windows, test))]
fn icon_rect_reply(op: u32, [x, y, r, b]: [i32; 4]) -> Option<isize> {
    let (w, h) = (r.checked_sub(x)?, b.checked_sub(y)?);
    if !(1..=32767).contains(&w) || !(1..=32767).contains(&h) { return None; }
    let (a, b) = match op { 1 => (x, y), 2 => (w, h), _ => return None };
    let packed = (a as u16 as u32) | ((b as u16 as u32) << 16);
    Some(packed as isize)
}

#[test]
fn tray_query_matches_identity_and_rejects_invalid_frames() {
    let mut q = [0u8; 40];
    for (i, w) in [0x3475_3423u32, 2, 32, 0, 555, 8].iter().enumerate() {
        q[4*i..4*i+4].copy_from_slice(&w.to_le_bytes());
    }
    assert_eq!(parse_rect_query(&q), Some((NotifyKey::Legacy(555, 8), 2)));
    q[24..].fill(9);
    q[4] = 1;
    assert_eq!(parse_rect_query(&q), Some((NotifyKey::Guid([9; 16]), 1)));
    assert_eq!(parse_rect_query(&q[..39]), None);
    for i in [0, 4, 8] {
        let mut bad = q;
        bad[i] = 0;
        assert_eq!(parse_rect_query(&bad), None);
    }
}

#[test]
fn tray_rect_reports_origin_and_size_on_secondary_monitor() {
    let r = [-17, 88, 3, 108];
    assert_eq!(icon_rect_reply(1, r), Some(0x0058_ffef));
    assert_eq!(icon_rect_reply(2, r), Some(0x0014_0014));
    assert_eq!(icon_rect_reply(2, [0; 4]), None);
    assert_eq!(icon_rect_reply(2, [i32::MIN, 1, 22, 2]), None);
}

fn normalized_path(path: &str) -> String {
    path.trim().trim_matches('"').trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase()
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
    let guid = if flags & 0x20 != 0 {
        let bytes: [u8; 16] = nid.get(936..952)?.try_into().ok()?;
        if bytes == [0; 16] { return None; }
        Some(bytes)
    } else { None };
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
        guid,
    })
}

#[cfg(windows)]
mod win_tray {
    mod proxy;
    use super::*;
    use platform_win32::{extract_exe_icon_bgra, extract_hicon_bgra, log_input_event};
    use shell_protocol::{
        read_ipc_frame, write_ipc_frame, HostToTrayBridge, TrayBridgeToHost,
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
        GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, DefWindowProcW, DestroyWindow, EnumWindows, GetWindow, GetWindowLongW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        PostMessageW, PostQuitMessage, SendMessageTimeoutW, SetForegroundWindow, ShowWindow,
        GWL_EXSTYLE, GW_OWNER, SMTO_ABORTIFHUNG, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_COPYDATA,
        WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MBUTTONUP, WM_RBUTTONUP, WS_EX_TOOLWINDOW,
    };

    #[repr(C)]
    struct RawCopyDataStruct {
        dw_data: usize,
        cb_data: u32,
        lp_data: *const u8,
    }

    #[derive(Clone)]
    struct LiveNotifyEntry {
        bounds: Option<[i32; 4]>,
        owner_hwnd: u32,
        u_id: u32,
        callback_msg: u32,
        tooltip: String,
        pid: u32,
        exe_path: String,
        hidden: bool,
        awaiting_registration: bool,
        u_version: u32,
        /// Live dynamic HICON rasterized from `NIM_ADD`/`NIM_MODIFY` (`NIF_ICON`), overriding static `.exe` icon.
        dynamic_icon: Option<Arc<ExtractedIcon>>,
    }

    struct LiveTrayShared {
        entries: Mutex<HashMap<NotifyKey, LiveNotifyEntry>>,
        /// `(normalized_stem, pid)` pairs that explicitly sent `NIM_DELETE`, preventing
        /// `NotifyIconSettings` registry fallback from resurrecting deleted tray icons.
        deleted_pids: Mutex<HashSet<(String, u32)>>,
        refresh_tx: Mutex<Option<mpsc::Sender<HostToTrayBridge>>>,
    }

    static LIVE_TRAY: OnceLock<Arc<LiveTrayShared>> = OnceLock::new();

    fn live_tray() -> &'static Arc<LiveTrayShared> {
        LIVE_TRAY.get_or_init(|| {
            Arc::new(LiveTrayShared {
                entries: Mutex::new(HashMap::new()),
                deleted_pids: Mutex::new(HashSet::new()),
                refresh_tx: Mutex::new(None),
            })
        })
    }

    // 首次收到缺失注册的局部更新时请求原窗口重新注册。
    // 部分旧程序只在 ADD 时传 GUID，后续更新退回 HWND + ID。
    // 仅当旧格式键不存在且身份唯一时衔接，避免同窗口的多个图标互串。
    fn update_key(key: NotifyKey, op: u32, exact: bool, matches: impl Iterator<Item=NotifyKey>) -> NotifyKey {
        if exact || !matches!(op, 1 | 2 | 4) || !matches!(key, NotifyKey::Legacy(..)) { return key; }
        let mut candidates = matches.take(2);
        match (candidates.next(), candidates.next()) {
            (Some(unique), None) => unique,
            _ => key,
        }
    }

    #[test]
    fn tray_legacy_partial_updates_only_match_unique_guid() {
        let legacy = NotifyKey::Legacy(42, 7);
        let guid = NotifyKey::Guid([1;16]);
        for op in [1,2,4] {
            assert_eq!(update_key(legacy, op, false, [guid].into_iter()), guid);
            assert_eq!(update_key(legacy, op, true, [guid].into_iter()), legacy);
            assert_eq!(update_key(legacy, op, false, [guid,NotifyKey::Guid([2;16])].into_iter()), legacy);
        }
        assert_eq!(update_key(legacy, 0, false, [guid].into_iter()), legacy);
    }

    fn needs_registration(new_entry: bool, operation: u32, callback: u32, pid: u32) -> bool {
        new_entry && operation == 1 && callback == 0 && pid != 0
    }

    #[test]
    fn tray_partial_update_requests_registration_once_without_guessing_callback() {
        assert!(needs_registration(true, 1, 0, 42));
        assert!(!needs_registration(false, 1, 0, 42));
        assert!(!needs_registration(true, 0, 0, 42));
        assert!(!needs_registration(true, 1, 0x800, 42));
        assert!(!needs_registration(true, 1, 0, 0));
    }

    const STILL_ACTIVE_CODE: u32 = 259;

    fn is_process_still_active(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        unsafe {
            match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(hproc) => {
                    let mut exit_code = 0u32;
                    let ok = GetExitCodeProcess(hproc, &mut exit_code).is_ok();
                    let _ = CloseHandle(hproc);
                    ok && exit_code == STILL_ACTIVE_CODE
                }
                Err(_) => false,
            }
        }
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

    // 本地已受理的托盘更新不依赖原生回包。
    fn copydata_reply(accepted: bool, native: Option<usize>) -> LRESULT {
        LRESULT(if accepted { 1 } else { native.unwrap_or(0) as isize })
    }

    #[test]
    fn proxy_can_acknowledge_local_icons_without_acknowledging_other_calls() {
        assert_eq!(copydata_reply(true, None).0, 1);
        assert_eq!(copydata_reply(true, Some(0)).0, 1);
        assert_eq!(copydata_reply(false, None).0, 0);
        assert_eq!(copydata_reply(false, Some(42)).0, 42);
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
                        if cds.dw_data == 3 && cds.cb_data == 40 && !cds.lp_data.is_null() {
                            let q = std::slice::from_raw_parts(cds.lp_data, 40);
                            if let Some((key, op)) = parse_rect_query(q)
                                && let Ok(map) = live_tray().entries.lock()
                                && let Some(entry) = map.get(&key)
                                && !entry.hidden
                                && let Some(rect) = entry.bounds
                                && let Some(result) = icon_rect_reply(op, rect)
                            {
                                return LRESULT(result);
                            }
                        }
                        let mut accepted = false;
                        if cds.dw_data == 1 && !cds.lp_data.is_null() && cds.cb_data >= 32 {
                            let bytes = std::slice::from_raw_parts(cds.lp_data, cds.cb_data as usize);
                            if let Some(parsed) = parse_shell_tray_copydata(bytes) {
                                let shared = live_tray();
                                let key = parsed.key();
                                let mut changed = false;
                                let mut log_pid = 0u32;
                                let mut log_hidden = false;
                                let mut log_ver = parsed.u_version;
                                let mut log_cb = parsed.callback_msg;
                                if let Ok(mut map) = shared.entries.lock() {
                                    let key = update_key(key, parsed.message, map.contains_key(&key),
                                        map.iter().filter_map(|(candidate, entry)| {
                                            (entry.owner_hwnd == parsed.owner_hwnd && entry.u_id == parsed.u_id
                                                && matches!(candidate, NotifyKey::Guid(_))).then_some(*candidate)
                                        }));
                                    match parsed.message {
                                        0 | 1 => {
                                            // NIM_ADD (0) / NIM_MODIFY (1): only trigger refresh on actual metadata change!
                                            let owner_h = HWND(parsed.owner_hwnd as isize as *mut c_void);
                                            let mut pid = 0u32;
                                            let _ = GetWindowThreadProcessId(owner_h, Some(&mut pid));
                                            if map.get(&key).is_some_and(|old| {
                                                parsed.message == 0 || pid != 0 && (old.pid != pid || old.owner_hwnd != parsed.owner_hwnd)
                                            }) {
                                                map.remove(&key);
                                            }
                                            let is_new = !map.contains_key(&key);
                                            let entry = map.entry(key).or_insert_with(|| LiveNotifyEntry {
                                                bounds: None,
                                                owner_hwnd: parsed.owner_hwnd,
                                                u_id: parsed.u_id,
                                                callback_msg: 0,
                                                tooltip: String::new(),
                                                pid,
                                                exe_path: query_exe_path_for_pid(pid),
                                                hidden: false,
                                                awaiting_registration: parsed.message == 1,
                                                u_version: 0,
                                                dynamic_icon: None,
                                            });
                                            if is_new {
                                                changed = true;
                                                let stem = normalize_exe_stem(&entry.exe_path);
                                                if !stem.is_empty() && entry.pid != 0 {
                                                    if let Ok(mut del) = shared.deleted_pids.lock() {
                                                        del.remove(&(stem, entry.pid));
                                                    }
                                                }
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
                                            accepted = entry.pid != 0;
                                            if entry.callback_msg != 0 { entry.awaiting_registration = false; }
                                            if needs_registration(is_new, parsed.message, entry.callback_msg, pid) {
                                                let created = proxy::created_message();
                                                let requested = created != 0 && PostMessageW(
                                                    Some(owner_h), created, WPARAM(0), LPARAM(0),
                                                ).is_ok();
                                                log_input_event("tray", &format!("partial_registration requested={requested}"));
                                            }
                                            if let Some(tip) = parsed.tooltip
                                                && entry.tooltip != tip
                                            {
                                                entry.tooltip = tip;
                                                changed = true;
                                            }
                                            if parsed.flags & 2 != 0 {
                                                let frame = if parsed.hicon == 0 && parsed.message == 1 && !is_new {
                                                    Some(transparent_frame())
                                                } else {
                                                    extract_hicon_bgra(parsed.hicon)
                                                };
                                                if let Some(icon) = frame
                                                    && entry.dynamic_icon.as_ref().is_none_or(|prev| prev.key != icon.key)
                                                {
                                                    entry.dynamic_icon = Some(Arc::new(icon));
                                                    changed = true;
                                                }
                                            }
                                            if (parsed.flags & 8) != 0 && (parsed.state_mask & 1) != 0 {
                                                let new_hidden = (parsed.state & 1) != 0;
                                                if entry.hidden != new_hidden {
                                                    entry.hidden = new_hidden;
                                                    changed = true;
                                                }
                                            }
                                            log_pid = entry.pid;
                                            log_hidden = entry.hidden;
                                            log_ver = entry.u_version;
                                            log_cb = entry.callback_msg;
                                        }
                                        2 => {
                                            // NIM_DELETE (2)
                                            let removed = map.remove(&key);
                                            let (del_stem, del_pid) = if let Some(ref ent) = removed {
                                                (normalize_exe_stem(&ent.exe_path), ent.pid)
                                            } else {
                                                let owner_h = HWND(parsed.owner_hwnd as isize as *mut c_void);
                                                let mut pid = 0u32;
                                                let _ = GetWindowThreadProcessId(owner_h, Some(&mut pid));
                                                let ep = query_exe_path_for_pid(pid);
                                                (normalize_exe_stem(&ep), pid)
                                            };
                                            log_pid = del_pid;
                                            if !del_stem.is_empty() && del_pid != 0 {
                                                if let Ok(mut del) = shared.deleted_pids.lock() {
                                                    del.insert((del_stem, del_pid));
                                                }
                                            }
                                            if removed.is_some() {
                                                accepted = true;
                                                changed = true;
                                            }
                                        }
                                        4 => {
                                            // NIM_SETVERSION (4)
                                            if let Some(entry) = map.get_mut(&key) {
                                                if matches!(parsed.u_version, 0 | 3 | 4) {
                                                    entry.u_version = parsed.u_version;
                                                    accepted = true;
                                                }
                                                log_pid = entry.pid;
                                                log_hidden = entry.hidden;
                                                log_ver = entry.u_version;
                                                log_cb = entry.callback_msg;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                let msg_name = match parsed.message {
                                    0 => "NIM_ADD",
                                    1 => "NIM_MODIFY",
                                    2 => "NIM_DELETE",
                                    3 => "NIM_SETFOCUS",
                                    4 => "NIM_SETVERSION",
                                    _ => "NIM_OTHER",
                                };
                                log_input_event(
                                    "tray",
                                    &format!("nim msg={msg_name} uid={} pid={log_pid} flags=0x{:X} ver={log_ver} cb=0x{log_cb:X} hidden={log_hidden} changed={changed}",
                                        parsed.u_id, parsed.flags),
                                );
                                if changed
                                    && let Ok(guard) = shared.refresh_tx.lock()
                                    && let Some(ref tx) = *guard
                                {
                                    let _ = tx.send(HostToTrayBridge::Refresh);
                                }
                            }
                        }
                        let mut native = None;
                        if let Some(exp_hwnd) = proxy::explorer(hwnd) {
                            let mut fwd_res = 0usize;
                            let ok = SendMessageTimeoutW(
                                exp_hwnd,
                                WM_COPYDATA,
                                wparam,
                                lparam,
                                SMTO_ABORTIFHUNG,
                                300,
                                Some(&mut fwd_res),
                            );
                            if ok.0 == 0 {
                                log_input_event(
                                    "tray",
                                    &format!(
                                        "fwd_timeout dw_data={} exp_hwnd=0x{:X}",
                                        cds.dw_data, exp_hwnd.0 as usize
                                    ),
                                );
                            } else {
                                native = Some(fwd_res);
                            }
                        }
                        return copydata_reply(accepted, native);
                    }
                    LRESULT(0)
                }
                WM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                m if m >= 0x0400 => {
                    if m == proxy::created_message() { return LRESULT(0); }
                    if let Some(exp_hwnd) = proxy::explorer(hwnd) {
                        {
                            let mut fwd_res = 0usize;
                            let ok = SendMessageTimeoutW(
                                exp_hwnd,
                                msg,
                                wparam,
                                lparam,
                                SMTO_ABORTIFHUNG,
                                150,
                                Some(&mut fwd_res),
                            );
                            if ok.0 != 0 {
                                return LRESULT(fwd_res as isize);
                            }
                        }
                    }
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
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
    type Processes = HashMap<String, Vec<(u32, String)>>;
    type ProcessSnapshot = (Option<std::time::Instant>, Processes);

    fn enumerate_running_processes() -> Processes {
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
                        let mut alive = true;
                        let mut fp_live = None;
                        if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                            let mut exit_code = 0u32;
                            if GetExitCodeProcess(proc_h, &mut exit_code).is_ok()
                                && exit_code != STILL_ACTIVE_CODE
                            {
                                alive = false;
                            } else {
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
                                    fp_live = Some(String::from_utf16_lossy(&buf[..len as usize]));
                                }
                            }
                            let _ = CloseHandle(proc_h);
                        }
                        if alive {
                            let full_path = fp_live.unwrap_or_default();
                            map.entry(stem).or_default().push((pid, full_path));
                        }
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

    type IconCache = HashMap<String, (std::time::Instant, Option<Arc<ExtractedIcon>>)>;

    fn cached_app_icon(cache: &mut IconCache, path: &str) -> Option<Arc<ExtractedIcon>> {
        if path.is_empty() { return None; }
        if let Some((at, icon)) = cache.get(path)
            && (icon.is_some() || at.elapsed() < Duration::from_secs(3))
        {
            return icon.clone();
        }
        let icon = extract_exe_icon_bgra(path).map(Arc::new);
        cache.insert(path.to_string(), (std::time::Instant::now(), icon.clone()));
        icon
    }

    fn badge_frame(key: u64, bgra_premul: Vec<u8>) -> Arc<ExtractedIcon> {
        Arc::new(ExtractedIcon { key, width: 32, height: 32, bgra_premul })
    }

    /// Discovers active tray items by intersecting Win11 `NotifyIconSettings` with running processes.
    fn discover_tray_items(
        icon_cache: &mut IconCache,
        processes: &mut ProcessSnapshot,
        reg_cache: &mut (Option<std::time::Instant>, Vec<RegNotifyEntry>),
        last_pid_fingerprint: &mut u64,
        recency: &mut TrayRecencyTracker,
    ) -> (Vec<TrayItemWire>, Vec<Arc<ExtractedIcon>>, Vec<String>) {
        if processes.0.is_none_or(|at| at.elapsed() >= Duration::from_millis(500)) {
            *processes = (Some(std::time::Instant::now()), enumerate_running_processes());
        }
        let running = &processes.1;
        let mut running_pids: HashSet<u32> = HashSet::new();
        let mut sorted_pids: Vec<u32> = Vec::new();
        for procs in running.values() {
            for (pid, _) in procs {
                if running_pids.insert(*pid) {
                    sorted_pids.push(*pid);
                }
            }
        }
        sorted_pids.sort_unstable();
        let mut fp_bytes = Vec::with_capacity(sorted_pids.len() * 4);
        for p in &sorted_pids {
            fp_bytes.extend_from_slice(&p.to_le_bytes());
        }
        let pid_fp = fnv1a_64(&fp_bytes);
        let pid_set_changed = pid_fp != *last_pid_fingerprint;
        *last_pid_fingerprint = pid_fp;

        let refresh_reg = pid_set_changed
            || reg_cache
                .0
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
        if refresh_reg {
            reg_cache.1 = enumerate_notify_icon_settings();
            reg_cache.0 = Some(std::time::Instant::now());
        }
        let reg_entries = &reg_cache.1;
        let mut raw_items: Vec<TrayItemWire> = Vec::new();
        let mut new_icons: Vec<Arc<ExtractedIcon>> = Vec::new();
        let mut live_stems: HashSet<String> = HashSet::new();
        let mut live_paths = HashSet::new();
        let mut filtered_notes: Vec<String> = Vec::new();

        // Prune deleted_pids for processes that have already exited.
        let deleted_snapshot: HashSet<(String, u32)> = if let Ok(mut del) = live_tray().deleted_pids.lock() {
            del.retain(|(_, pid)| running_pids.contains(pid));
            del.clone()
        } else {
            HashSet::new()
        };

        // 释放通知锁后再读取 EXE 图标，避免阻塞应用的图标更新。
        let live = if let Ok(mut live_map) = live_tray().entries.lock() {
            live_map.retain(|_, e| unsafe {
                let h = HWND(e.owner_hwnd as isize as *mut c_void);
                if !IsWindow(Some(h)).as_bool() {
                    return false;
                }
                let mut cur_pid = 0u32;
                let _ = GetWindowThreadProcessId(h, Some(&mut cur_pid));
                if cur_pid == 0 {
                    return false;
                }
                if e.pid != 0 && cur_pid != e.pid {
                    // Recycled HWND belonging to a different process
                    return false;
                }
                running_pids.contains(&cur_pid) || is_process_still_active(cur_pid)
            });
            live_map.clone()
        } else { HashMap::new() };
        for (key, entry) in live {
            let stem = normalize_exe_stem(&entry.exe_path);
            if !entry.exe_path.is_empty() { live_paths.insert(normalized_path(&entry.exe_path)); }
            if entry.hidden || entry.awaiting_registration {
                filtered_notes.push("live_hidden".to_string());
                continue;
            }
            if !stem.is_empty() && is_noise_exe_stem(&stem) {
                filtered_notes.push("live_noise".to_string());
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
            let frame = entry.dynamic_icon.or_else(|| cached_app_icon(icon_cache, &entry.exe_path));
            let icon_hash = frame.as_ref().map(|icon| icon.key);
            new_icons.extend(frame);
            let automation_id = key.automation(entry.owner_hwnd);
            let id = fnv1a_64(format!("{automation_id}:{}", entry.pid).as_bytes());
            raw_items.push(TrayItemWire {
                id,
                tooltip,
                exe_path: entry.exe_path.clone(),
                pid: entry.pid,
                icon_hash,
                promoted: true,
                automation_id,
                owner_hwnd: entry.owner_hwnd as u64,
            });
        }

        for entry in reg_entries {
            let stem = normalize_exe_stem(&entry.exe_path);
            if is_noise_exe_stem(&stem) {
                continue;
            }
            let path = normalized_path(&entry.exe_path);
            if live_paths.contains(&path) { continue; }
            let Some(live_procs) = running.get(&stem) else { continue; };
            let Some((pid, live_path)) = live_procs.iter()
                .filter(|(pid, p)| !p.is_empty() && normalized_path(p) == path && !deleted_snapshot.contains(&(stem.clone(), *pid)))
                .max_by_key(|(pid, _)| *pid)
            else { continue; };
            let resolved_path = live_path.clone();
            let clean_tip = sanitize_tray_tooltip(&entry.tooltip);
            let tooltip = if !clean_tip.is_empty() {
                clean_tip
            } else {
                stem.clone()
            };
            let frame = cached_app_icon(icon_cache, &resolved_path);
            let icon_hash = frame.as_ref().map(|icon| icon.key);
            new_icons.extend(frame);
            let id = fnv1a_64(format!("registry:{path}:{pid}").as_bytes());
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
            let (hu, pixels) = if transfer_busy {
                build_synthetic_test_icon(148, 163, 184)
            } else {
                build_synthetic_test_icon(56, 188, 248)
            };
            new_icons.push(badge_frame(hu, pixels));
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
            new_icons.push(badge_frame(ha, ba));
            new_icons.push(badge_frame(hb, bb));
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

        let active_paths: HashSet<_> = raw_items.iter().map(|item| item.exe_path.as_str()).collect();
        icon_cache.retain(|path, _| active_paths.contains(path.as_str()));
        recency.update(running, &live_stems);
        let ranked = rank_and_dedup_tray_items_with_recency(raw_items, recency.recency_map(), 64);
        (ranked, new_icons, filtered_notes)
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
            if tlen <= 0 {
                // Reject untitled blank/internal helper windows (e.g. printer status monitors).
                return BOOL(1);
            }
            let title = String::from_utf16_lossy(&tbuf[..tlen as usize]);
            let tl = title.to_ascii_lowercase();
            if tl.trim().is_empty() || tl.contains("vmware-tray") || tl.contains("main ui window") {
                return BOOL(1);
            }
            let mut rc = windows::Win32::Foundation::RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_ok() {
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w < 120 || h < 80 {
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

    fn callback_events(kind: TrayClickKind, version: u32) -> &'static [u32] {
        match kind {
            TrayClickKind::RightClick if version >= 3 => &[0x0204, WM_RBUTTONUP, 0x007b],
            TrayClickKind::RightClick => &[0x0204, WM_RBUTTONUP],
            TrayClickKind::LeftClick if version == 4 => &[0x0201, WM_LBUTTONUP, 0x0400],
            TrayClickKind::LeftClick => &[0x0201, WM_LBUTTONUP],
            TrayClickKind::DoubleClick => &[WM_LBUTTONDBLCLK, WM_LBUTTONUP],
            TrayClickKind::MiddleClick => &[0x0207, WM_MBUTTONUP],
        }
    }

    #[test]
    fn tray_callbacks_keep_version_specific_button_and_context_parameters() {
        for version in [0, 3, 4] {
            let left = callback_events(TrayClickKind::LeftClick, version);
            let right = callback_events(TrayClickKind::RightClick, version);
            assert_eq!(&left[..2], &[0x0201, 0x0202]);
            assert_eq!(&right[..2], &[0x0204, 0x0205]);
            assert_eq!(left.contains(&0x0400), version == 4);
            assert_eq!(right.contains(&0x007b), version >= 3);
            for &event in left.iter().chain(right) {
                let (wp, lp) = tray_callback_params(version, 73, event, -10, 36);
                if version == 4 {
                    assert_eq!((wp, lp), (0x0024_fff6, (73 << 16) | event as isize));
                } else {
                    assert_eq!((wp, lp), (73, event as isize));
                }
            }
        }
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
        if item.owner_hwnd != 0 {
            let live_match = live_tray().entries.lock().ok().and_then(|map| {
                map.iter().find_map(|(key, entry)| {
                    (!entry.hidden && key.matches(item, entry.owner_hwnd, entry.pid) && entry.callback_msg != 0)
                        .then_some((entry.u_id, entry.callback_msg, entry.u_version))
                })
            });
            let Some((uid, callback, version)) = live_match else {
                return (false, "expired-tray-owner".into());
            };
            let owner = HWND(item.owner_hwnd as usize as *mut c_void);
            let mut pid = 0;
            unsafe {
                let _ = GetWindowThreadProcessId(owner, Some(&mut pid));
                if pid != item.pid || !IsWindow(Some(owner)).as_bool() {
                    return (false, "reused-tray-owner".into());
                }
                let _ = AllowSetForegroundWindow(pid);
                let events = callback_events(kind, version);
                for &event in events {
                    let (wp, lp) = tray_callback_params(version, uid, event, screen_x, screen_y);
                    if let Err(err) = PostMessageW(Some(owner), callback, WPARAM(wp), LPARAM(lp)) {
                        return (false, format!("tray-callback-failed-{:X}", err.code().0));
                    }
                }
                if matches!(kind, TrayClickKind::LeftClick | TrayClickKind::RightClick)
                    && (screen_x.unsigned_abs() > 24 || screen_y.unsigned_abs() > 24)
                {
                    spawn_tray_popup_origin_guard(pid, screen_x, screen_y);
                }
            }
            return (true, format!("posted-v{version}-cb=0x{callback:X}"));
        }
        if item.pid == 0 || item.exe_path.is_empty()
            || normalized_path(&query_exe_path_for_pid(item.pid)) != normalized_path(&item.exe_path)
        {
            return (false, "expired-registry-owner".into());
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
                (false, "no-live-tray-callback".to_string())
            }
        }
    }

    fn next_command(
        rx: &mpsc::Receiver<HostToTrayBridge>,
        wait: Duration,
        ready_at: std::time::Instant,
        pending: &mut bool,
    ) -> Result<HostToTrayBridge, mpsc::RecvTimeoutError> {
        let mut timeout = wait;
        loop {
            let msg = rx.recv_timeout(timeout)?;
            if !matches!(msg, HostToTrayBridge::Refresh) || std::time::Instant::now() >= ready_at {
                return Ok(msg);
            }
            *pending = true;
            timeout = ready_at.saturating_duration_since(std::time::Instant::now());
        }
    }

    #[test]
    fn refresh_does_not_drop_clicks_or_ping() {
        let (tx, rx) = mpsc::channel();
        let mut pending = false;
        let click = HostToTrayBridge::Activate { id: 8, kind: TrayClickKind::LeftClick, screen_x: 12, screen_y: 20 };
        let ping = HostToTrayBridge::Ping { seq: 4 };
        for msg in [HostToTrayBridge::Refresh, click.clone(), HostToTrayBridge::Refresh, ping.clone(), HostToTrayBridge::Shutdown] {
            tx.send(msg).unwrap();
        }
        let ready = std::time::Instant::now() + Duration::from_secs(30);
        for expected in [click, ping, HostToTrayBridge::Shutdown] {
            assert_eq!(next_command(&rx, Duration::ZERO, ready, &mut pending).unwrap(), expected);
        }
        assert!(pending);
    }

    pub fn run_bridge() -> Result<(), &'static str> {
        log_input_event("tray", &format!("bridge_start pid={}", std::process::id()));
        let stdout = io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        let (tx, rx) = mpsc::channel::<HostToTrayBridge>();
        let refresh = tx.clone();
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
            }).map_err(|_| "stdin_thread")?;
        let mut proxy = proxy::Proxy::start(refresh)?;
        write_ipc_frame(
            &mut writer,
            &TrayBridgeToHost::Ready {
                pid: std::process::id(),
                source: "live-shell-notifyicon+registry".to_string(),
            },
        ).map_err(|_| "ready_write")?;

        let mut icon_cache: IconCache = HashMap::new();
        let mut processes: ProcessSnapshot = (None, HashMap::new());
        let mut reg_cache: (Option<std::time::Instant>, Vec<RegNotifyEntry>) = (None, Vec::new());
        let mut last_pid_fingerprint: u64 = 0;
        let mut recency = TrayRecencyTracker::new();
        let mut last_publish_at = std::time::Instant::now() - Duration::from_secs(10);
        let mut sent_icons: HashSet<u64> = HashSet::new();
        let mut last_items: Vec<TrayItemWire> = Vec::new();
        let mut seq: u64 = 0;

        let publish = |force: bool,
                           writer: &mut BufWriter<io::StdoutLock<'_>>,
                           icon_cache: &mut IconCache,
                           processes: &mut ProcessSnapshot,
                           reg_cache: &mut (Option<std::time::Instant>, Vec<RegNotifyEntry>),
                           last_pid_fingerprint: &mut u64,
                           recency: &mut TrayRecencyTracker,
                           sent_icons: &mut HashSet<u64>,
                           last_items: &mut Vec<TrayItemWire>,
                           seq: &mut u64|
         -> bool {
            let (mut items, new_icons, filtered_notes) = discover_tray_items(
                icon_cache,
                processes,
                reg_cache,
                last_pid_fingerprint,
                recency,
            );
            // 仅动画帧或提示变化时，保留原有命中顺序。
            if items.len() == last_items.len() {
                let order: HashMap<_, _> = last_items.iter().enumerate().map(|(i, it)| ((it.id, it.promoted), i)).collect();
                if items.iter().all(|it| order.contains_key(&(it.id, it.promoted))) {
                    items.sort_by_key(|it| order[&(it.id, it.promoted)]);
                }
            }
            let active: HashSet<_> = items.iter().filter_map(|it| it.icon_hash).collect();
            sent_icons.retain(|hash| active.contains(hash));
            for icon in new_icons {
                if !active.contains(&icon.key) || sent_icons.contains(&icon.key) { continue; }
                let Some(msg) = icon_message(&icon) else {
                    log_input_event("tray", "frame_rejected");
                    continue;
                };
                if write_ipc_frame(writer, &msg).is_err() { return false; }
                sent_icons.insert(icon.key);
                log_input_event("tray", &format!("frame hash={:X} {}x{}", icon.key, icon.width, icon.height));
            }
            if force || items != *last_items {
                *seq += 1;
                log_input_event("tray", &format!("snapshot seq={} count={} filtered={}", *seq, items.len(), filtered_notes.len()));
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
            &mut processes,
            &mut reg_cache,
            &mut last_pid_fingerprint,
            &mut recency,
            &mut sent_icons,
            &mut last_items,
            &mut seq,
        ) {
            return Err("initial_snapshot");
        }

        let mut last_proxy_check = std::time::Instant::now();
        let mut pending_refresh = false;
        const REFRESH_MIN_INTERVAL: Duration = Duration::from_millis(40);
        loop {
            if last_proxy_check.elapsed() >= Duration::from_millis(500) {
                proxy.check()?;
                last_proxy_check = std::time::Instant::now();
            }
            let wait_dur = if pending_refresh {
                REFRESH_MIN_INTERVAL.saturating_sub(last_publish_at.elapsed())
            } else {
                Duration::from_millis(500)
            };
            match next_command(&rx, wait_dur, last_publish_at + REFRESH_MIN_INTERVAL, &mut pending_refresh) {
                Ok(HostToTrayBridge::Shutdown) => break,
                Ok(HostToTrayBridge::Refresh) => {
                    // 只限流刷新，保留同一队列中的点击及退出指令。
                    pending_refresh = false;
                    last_publish_at = std::time::Instant::now();
                    if !publish(
                        false,
                        &mut writer,
                        &mut icon_cache,
                        &mut processes,
                        &mut reg_cache,
                        &mut last_pid_fingerprint,
                        &mut recency,
                        &mut sent_icons,
                        &mut last_items,
                        &mut seq,
                    ) {
                        break;
                    }
                }
                Ok(HostToTrayBridge::IconBounds { items }) => {
                    if let Ok(mut map) = live_tray().entries.lock() {
                        for (id, rect) in items {
                            let Some(item) = last_items.iter().find(|i| i.id == id) else { continue };
                            if let Some((_, entry)) = map.iter_mut().find(|(key, entry)| {
                                !entry.hidden && key.matches(item, entry.owner_hwnd, entry.pid)
                            }) {
                                entry.bounds = Some(rect);
                            }
                        }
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
                        let res = activate_tray_item(item, kind, screen_x, screen_y);
                        log_input_event(
                            "tray",
                            &format!(
                                "activate id={} kind={:?} auto={} pid={} pos=({},{}) ok={} detail={}",
                                id, kind, item.automation_id, item.pid, screen_x, screen_y, res.0, res.1
                            ),
                        );
                        res
                    } else {
                        log_input_event(
                            "tray",
                            &format!("activate id={} kind={:?} ok=false detail=tray-item-not-found", id, kind),
                        );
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
                    pending_refresh = false;
                    last_publish_at = std::time::Instant::now();
                    if !publish(
                        false,
                        &mut writer,
                        &mut icon_cache,
                        &mut processes,
                        &mut reg_cache,
                        &mut last_pid_fingerprint,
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
        Ok(())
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
    if let Err(reason) = win_tray::run_bridge() {
        platform_win32::log_input_event("tray", &format!("bridge_failed reason={reason}"));
        std::process::exit(2);
    }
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
    fn tray_wire_keeps_full_exe_size_and_live_blank_frames() {
        use shell_protocol::{TrayBridgeToHost, decode_base64};
        let bgra_premul = [30, 210, 0, 255].repeat(128 * 128);
        let icon = ExtractedIcon { key: fnv1a_64(&bgra_premul), width: 128, height: 128, bgra_premul };
        let blank = transparent_frame();
        let mut seen = Vec::new();
        for source in [&icon, &blank, &icon] {
            let Some(TrayBridgeToHost::IconData { icon_hash, width, height, bgra_b64 }) = icon_message(source)
                else { panic!("图标帧丢失") };
            let pixels = decode_base64(&bgra_b64).unwrap();
            assert_eq!(pixels, source.bgra_premul);
            assert_eq!((width, height), (source.width, source.height));
            assert_eq!(pixels.len(), (width * height * 4) as usize);
            assert_eq!(icon_hash, source.key);
            seen.push(icon_hash);
        }
        assert_eq!(seen, [icon.key, blank.key, icon.key]);
        assert_ne!(icon.key, blank.key);
        assert!(icon_message(&ExtractedIcon { width: 32, height: 32, ..icon }).is_none());
    }

    #[test]
    fn tray_guid_and_callback_do_not_jump_between_icons() {
        let mut buf = vec![0u8; 8 + 956];
        buf[..4].copy_from_slice(&0x3475_3423u32.to_le_bytes());
        buf[8..12].copy_from_slice(&956u32.to_le_bytes());
        buf[12..16].copy_from_slice(&42u32.to_le_bytes());
        buf[16..20].copy_from_slice(&7u32.to_le_bytes());
        buf[20..24].copy_from_slice(&0x20u32.to_le_bytes());
        buf[808..812].copy_from_slice(&4u32.to_le_bytes());
        buf[944..960].copy_from_slice(&[0x35; 16]);
        let first = parse_shell_tray_copydata(&buf).unwrap();
        assert_eq!(first.guid, Some([0x35; 16]));
        assert_eq!(first.u_version, 4);
        buf[944] = 0x36;
        let second = parse_shell_tray_copydata(&buf).unwrap();
        assert_ne!(first.key(), second.key());
        assert!(parse_shell_tray_copydata(&buf[..959]).is_none());
        let item = TrayItemWire { owner_hwnd: 42, id: 123, pid: 765, icon_hash: None, promoted: false,
            automation_id: first.key().automation(42), tooltip: String::new(), exe_path: String::new() };
        assert!(first.key().matches(&item, 42, 765));
        assert!(!second.key().matches(&item, 42, 765));
        assert!(!first.key().matches(&item, 42, 766));
        assert!(!first.key().matches(&item, 41, 765));
        buf[20] = 0;
        assert_eq!(parse_shell_tray_copydata(&buf).unwrap().key(), NotifyKey::Legacy(42, 7));
    }

    #[test]
    fn tray_callback_version_legacy_and_negative_monitor_coordinates() {
        assert_eq!(tray_callback_params(4, 0x12345, 0x7b, -2, -8), (0xfff8_fffe, 0x2345_007b));
        assert_eq!(tray_callback_params(3, 0x12345, 0x205, -1, 4), (0x12345, 0x205));
        assert_eq!(tray_callback_params(0, 0x12345, 0x203, 8, 0), (0x12345, 0x203));
        assert_eq!(normalized_path(r"\\?\C:\Suite\Icon.exe"), normalized_path("c:/suite/icon.exe"));
        assert_ne!(normalized_path(r"C:\Suite\Icon.exe"), normalized_path(r"D:\Suite\Icon.exe"));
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
