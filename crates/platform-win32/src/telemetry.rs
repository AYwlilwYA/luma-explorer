//! Native Windows system telemetry (CPU / RAM / Network ↓↑) and live privacy
//! indicator detection (Microphone / Location / Camera active usage) with zero
//! extra crate dependencies.

/// Live system telemetry and privacy activity snapshot rendered on the Topbar,
/// Control Center, System Monitor popup, and Live Privacy capsule.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemTelemetrySnapshot {
    pub cpu_available: bool,
    pub ram_available: bool,
    pub net_available: bool,
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
    pub cpu_history: [u8; 10],
    pub mic_in_use_app: Option<String>,
    pub loc_in_use_app: Option<String>,
    pub cam_in_use_app: Option<String>,
}

impl Default for SystemTelemetrySnapshot {
    fn default() -> Self {
        Self {
            cpu_available: false,
            ram_available: false,
            net_available: false,
            cpu_pct: 0,
            ram_pct: 0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            net_down_kbps: 0.0,
            net_up_kbps: 0.0,
            cpu_history: [0; 10],
            mic_in_use_app: None,
            loc_in_use_app: None,
            cam_in_use_app: None,
        }
    }
}

impl SystemTelemetrySnapshot {
    pub fn has_privacy_activity(&self) -> bool {
        self.mic_in_use_app.is_some()
            || self.loc_in_use_app.is_some()
            || self.cam_in_use_app.is_some()
    }
}

/// Formats a network speed in KB/s into a compact Topbar label (e.g. `1.4M`, `92K`, `0K`).
pub fn format_net_rate_compact(kbps: f32) -> String {
    let v = kbps.max(0.0);
    if v >= 1024.0 * 1024.0 {
        format!("{:.1}G", v / (1024.0 * 1024.0))
    } else if v >= 1024.0 {
        format!("{:.1}M", v / 1024.0)
    } else if v >= 10.0 {
        format!("{:.0}K", v)
    } else if v >= 0.5 {
        format!("{:.1}K", v)
    } else {
        "0K".to_string()
    }
}

/// Computes CPU utilization percentage from previous and current `(idle, kernel, user)` 100ns ticks.
pub fn compute_cpu_pct_delta(
    prev: (u64, u64, u64),
    curr: (u64, u64, u64),
) -> u8 {
    let idle = curr.0.saturating_sub(prev.0);
    let kernel = curr.1.saturating_sub(prev.1);
    let user = curr.2.saturating_sub(prev.2);
    let total = kernel.saturating_add(user);
    if total == 0 {
        return 0;
    }
    let busy = total.saturating_sub(idle);
    ((busy.saturating_mul(100)) / total).min(100) as u8
}

/// Turns a Windows CapabilityAccessManager registry subkey name into a concise human-readable app name.
#[cfg(windows)]
fn is_ignored_privacy_noise_app(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "immersivecontrolpanel"
            | "systemsettings"
            | "shellexperiencehost"
            | "searchhost"
            | "startmenuexperiencehost"
            | "textinputhost"
            | "runtimebroker"
            | "applicationframehost"
            | "lockapp"
            | "widgets"
            | "audiodg"
            | "svchost"
    )
}

#[cfg(windows)]
fn is_capability_app_running(cleaned_name: &str) -> bool {
    use std::ffi::c_void;
    use windows::core::{s, w};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    #[repr(C)]
    struct RawProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    type SnapFn = unsafe extern "system" fn(u32, u32) -> isize;
    type ProcWalkFn = unsafe extern "system" fn(isize, *mut RawProcessEntry32W) -> i32;

    let needle = cleaned_name.to_ascii_lowercase();
    if needle.is_empty() {
        return false;
    }
    unsafe {
        let Ok(k32) = GetModuleHandleW(w!("kernel32.dll")) else {
            return false;
        };
        let (Some(p_snap), Some(p_first), Some(p_next)) = (
            GetProcAddress(k32, s!("CreateToolhelp32Snapshot")),
            GetProcAddress(k32, s!("Process32FirstW")),
            GetProcAddress(k32, s!("Process32NextW")),
        ) else {
            return false;
        };
        let create_snap: SnapFn = std::mem::transmute(p_snap);
        let first_fn: ProcWalkFn = std::mem::transmute(p_first);
        let next_fn: ProcWalkFn = std::mem::transmute(p_next);

        let snap = create_snap(0x0000_0002, 0); // TH32CS_SNAPPROCESS
        if snap == 0 || snap == -1 {
            return false;
        }
        let mut pe = RawProcessEntry32W {
            dw_size: std::mem::size_of::<RawProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut running = false;
        if first_fn(snap, &mut pe) != 0 {
            loop {
                let end = pe.sz_exe_file.iter().position(|&c| c == 0).unwrap_or(pe.sz_exe_file.len());
                let exe = String::from_utf16_lossy(&pe.sz_exe_file[..end]).to_ascii_lowercase();
                let stem = exe.strip_suffix(".exe").unwrap_or(&exe);
                if !stem.is_empty() && (stem == needle || stem.contains(&needle) || needle.contains(stem)) {
                    running = true;
                    break;
                }
                if next_fn(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(HANDLE(snap as *mut c_void));
        running
    }
}

pub fn clean_capability_app_name(raw_key: &str) -> String {
    let trimmed = raw_key.trim();
    if trimmed.is_empty() {
        return "应用".to_string();
    }
    // NonPackaged keys look like `C:#Program Files#Tencent#WeMeet#wemeetapp.exe`
    let last_seg = trimmed
        .rsplit(['#', '\\', '/'])
        .next()
        .unwrap_or(trimmed);
    let no_exe = last_seg
        .strip_suffix(".exe")
        .or_else(|| last_seg.strip_suffix(".EXE"))
        .unwrap_or(last_seg);
    // Packaged AppUserModelIds look like `Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe`
    let no_pkg = no_exe.split('_').next().unwrap_or(no_exe);
    let clean = no_pkg.rsplit('.').next().unwrap_or(no_pkg);
    if clean.is_empty() {
        "应用".to_string()
    } else {
        clean.chars().take(24).collect()
    }
}

/// Stateful sampler that computes real CPU/RAM/Net deltas and queries Windows
/// CapabilityAccessManager for active Microphone/Location/Camera usage.
pub struct SystemTelemetrySampler {
    #[cfg_attr(not(windows), allow(dead_code))]
    prev_cpu: Option<(u64, u64, u64)>,
    #[cfg_attr(not(windows), allow(dead_code))]
    prev_net: Option<(LinkTotals, std::time::Instant)>,
    #[cfg_attr(not(windows), allow(dead_code))]
    last_privacy_scan: Option<std::time::Instant>,
    snapshot: SystemTelemetrySnapshot,
}

impl Default for SystemTelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemTelemetrySampler {
    pub fn new() -> Self {
        Self {
            prev_cpu: None,
            prev_net: None,
            last_privacy_scan: None,
            snapshot: SystemTelemetrySnapshot::default(),
        }
    }

    pub fn latest(&self) -> &SystemTelemetrySnapshot {
        &self.snapshot
    }

    pub fn sample(&mut self) -> SystemTelemetrySnapshot {
        #[cfg(windows)]
        {
            self.sample_windows();
        }
        self.snapshot.clone()
    }

    #[cfg(windows)]
    fn sample_windows(&mut self) {
        let current = read_system_times();
        self.snapshot.cpu_available = false;
        if let (Some(prev), Some(curr)) = (self.prev_cpu, current)
            && curr.0 >= prev.0 && curr.1 >= prev.1 && curr.2 >= prev.2
            && (curr.1 > prev.1 || curr.2 > prev.2) {
            self.snapshot.cpu_available = true;
            self.snapshot.cpu_pct = compute_cpu_pct_delta(prev, curr);
            self.snapshot.cpu_history.rotate_left(1);
            self.snapshot.cpu_history[9] = self.snapshot.cpu_pct;
        }
        self.prev_cpu = current;
        self.snapshot.ram_available = false;
        if let Some((pct, used_gb, total_gb)) = read_memory_status() {
            self.snapshot.ram_available = total_gb > 0.;
            self.snapshot.ram_pct = pct;
            self.snapshot.ram_used_gb = used_gb;
            self.snapshot.ram_total_gb = total_gb;
        }
        let links = read_network_octets();
        let now = std::time::Instant::now();
        self.snapshot.net_available = false;
        if let Some((prev, at)) = &self.prev_net && let Some(curr) = &links
            && let Some((rx, tx)) = network_delta(prev, curr, now.duration_since(*at).as_secs_f32()) {
            self.snapshot.net_available = true;
            self.snapshot.net_down_kbps = rx;
            self.snapshot.net_up_kbps = tx;
        }
        self.prev_net = links.map(|rows| (rows, now));

        // 4. Active Privacy Usage via HKCU CapabilityAccessManager\ConsentStore (throttled to every 4s)
        let should_scan_privacy = self
            .last_privacy_scan
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(4));
        if should_scan_privacy {
            self.last_privacy_scan = Some(std::time::Instant::now());
            self.snapshot.mic_in_use_app = query_active_capability_app("microphone");
            self.snapshot.loc_in_use_app = query_active_capability_app("location");
            self.snapshot.cam_in_use_app = query_active_capability_app("webcam");
        }
    }
}

#[cfg(windows)]
fn filetime_to_u64(ft: windows::Win32::Foundation::FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

#[cfg(windows)]
fn read_system_times() -> Option<(u64, u64, u64)> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            return Some((
                filetime_to_u64(idle),
                filetime_to_u64(kernel),
                filetime_to_u64(user),
            ));
        }
    }
    None
}

#[cfg(windows)]
fn read_memory_status() -> Option<(u8, f32, f32)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut st = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut st).is_ok() {
            let total = st.ullTotalPhys as f64;
            let avail = st.ullAvailPhys as f64;
            let used = (total - avail).max(0.0);
            let gb = 1024.0 * 1024.0 * 1024.0;
            return Some((
                st.dwMemoryLoad.min(100) as u8,
                (used / gb) as f32,
                (total / gb) as f32,
            ));
        }
    }
    None
}

type LinkTotals = std::collections::HashMap<u64, (u64, u64)>;

// 逐接口计算变化量，新接入的网卡只记录基线。
#[cfg(any(windows, test))]
fn network_delta(prev: &LinkTotals, curr: &LinkTotals, dt: f32) -> Option<(f32, f32)> {
    if !dt.is_finite() || dt <= 0. { return None; }
    let mut total = None;
    for (id, &(rx, tx)) in curr {
        let Some(&(old_rx, old_tx)) = prev.get(id) else { continue; };
        if rx < old_rx || tx < old_tx { continue; }
        let (down, up) = total.get_or_insert((0u64, 0u64));
        *down = down.saturating_add(rx - old_rx);
        *up = up.saturating_add(tx - old_tx);
    }
    total.map(|(rx, tx)| (rx as f32 / 1024. / dt, tx as f32 / 1024. / dt))
}

#[cfg(windows)]
fn read_network_octets() -> Option<LinkTotals> {
    use windows::Win32::NetworkManagement::{
        IpHelper::{GetIfTable2, FreeMibTable, MIB_IF_TABLE2}, Ndis::IfOperStatusUp,
    };
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() { return None; }
    let rows = unsafe { std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) };
    let mut totals = LinkTotals::new();
    for row in rows {
        if row.OperStatus == IfOperStatusUp && !matches!(row.Type, 24 | 131) {
            totals.insert(unsafe { row.InterfaceLuid.Value }, (row.InOctets, row.OutOctets));
        }
    }
    unsafe { FreeMibTable(table.cast()) };
    Some(totals)
}

#[cfg(windows)]
fn query_active_capability_app(capability: &str) -> Option<String> {
    let base = format!(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{capability}"
    );
    if let Some(app) = scan_consent_subkeys(&base) {
        return Some(app);
    }
    let non_pkg = format!("{base}\\NonPackaged");
    scan_consent_subkeys(&non_pkg)
}

#[cfg(windows)]
fn scan_consent_subkeys(subkey_path: &str) -> Option<String> {
    use std::ffi::c_void;
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
    const KEY_READ: u32 = 0x20019;
    const RRF_RT_REG_QWORD: u32 = 0x00000040;

    type RegOpenKeyExWFn =
        unsafe extern "system" fn(isize, *const u16, u32, u32, *mut isize) -> i32;
    type RegEnumKeyExWFn = unsafe extern "system" fn(
        isize,
        u32,
        *mut u16,
        *mut u32,
        *mut u32,
        *mut u16,
        *mut u32,
        *mut c_void,
    ) -> i32;
    type RegGetValueWFn = unsafe extern "system" fn(
        isize,
        *const u16,
        *const u16,
        u32,
        *mut u32,
        *mut c_void,
        *mut u32,
    ) -> i32;
    type RegCloseKeyFn = unsafe extern "system" fn(isize) -> i32;

    unsafe {
        let hmod = LoadLibraryW(w!("advapi32.dll")).ok()?;
        let reg_open: RegOpenKeyExWFn = std::mem::transmute(GetProcAddress(hmod, s!("RegOpenKeyExW"))?);
        let reg_enum: RegEnumKeyExWFn = std::mem::transmute(GetProcAddress(hmod, s!("RegEnumKeyExW"))?);
        let reg_get: RegGetValueWFn = std::mem::transmute(GetProcAddress(hmod, s!("RegGetValueW"))?);
        let reg_close: RegCloseKeyFn = std::mem::transmute(GetProcAddress(hmod, s!("RegCloseKey"))?);

        let path_w: Vec<u16> = subkey_path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey: isize = 0;
        if reg_open(HKEY_CURRENT_USER, path_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }

        let start_val: Vec<u16> = "LastUsedTimeStart\0".encode_utf16().collect();
        let stop_val: Vec<u16> = "LastUsedTimeStop\0".encode_utf16().collect();

        let mut found: Option<String> = None;
        let mut idx: u32 = 0;
        let mut name_buf = [0u16; 260];
        while idx < 128 {
            let mut name_len: u32 = name_buf.len() as u32;
            let rc = reg_enum(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if rc != 0 {
                break;
            }
            idx += 1;
            let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if sub_name.eq_ignore_ascii_case("NonPackaged") {
                continue;
            }
            let sub_w: Vec<u16> = sub_name.encode_utf16().chain(std::iter::once(0)).collect();
            let mut t_start: u64 = 0;
            let mut sz_start: u32 = 8;
            let ok_start = reg_get(
                hkey,
                sub_w.as_ptr(),
                start_val.as_ptr(),
                RRF_RT_REG_QWORD,
                std::ptr::null_mut(),
                &mut t_start as *mut u64 as *mut c_void,
                &mut sz_start,
            ) == 0;
            if !ok_start || t_start == 0 {
                continue;
            }
            let mut t_stop: u64 = 1;
            let mut sz_stop: u32 = 8;
            let ok_stop = reg_get(
                hkey,
                sub_w.as_ptr(),
                stop_val.as_ptr(),
                RRF_RT_REG_QWORD,
                std::ptr::null_mut(),
                &mut t_stop as *mut u64 as *mut c_void,
                &mut sz_stop,
            ) == 0;
            if ok_stop && t_stop == 0 {
                let cleaned = clean_capability_app_name(&sub_name);
                if is_ignored_privacy_noise_app(&cleaned) {
                    continue;
                }
                if !is_capability_app_running(&cleaned) {
                    continue;
                }
                found = Some(cleaned);
                break;
            }
        }
        let _ = reg_close(hkey);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_network_rates_compactly() {
        assert_eq!(format_net_rate_compact(0.0), "0K");
        assert_eq!(format_net_rate_compact(85.4), "85K");
        assert_eq!(format_net_rate_compact(1536.0), "1.5M");
    }

    #[test]
    fn net_delta_tracks_interfaces_without_false_zeros_or_spikes() {
        let base = u32::MAX as u64 - 10;
        let before = LinkTotals::from([(4, (base, 34)), (1, (900_000, 0))]);
        let after = LinkTotals::from([(4, (base + 2048, 1058)), (3, (900_000_000, 10))]);
        assert_eq!(network_delta(&before, &after, 2.), Some((1., 0.5)));
        assert_eq!(network_delta(&after, &after, 1.), Some((0., 0.)));
        assert_eq!(network_delta(&after, &before, 1.), None);
        assert_eq!(network_delta(&LinkTotals::new(), &after, 1.), None);
        assert_eq!(network_delta(&before, &after, 0.), None);
        assert_eq!(format_net_rate_compact(1_048_576.), "1.0G");
    }

    #[test]
    fn computes_cpu_delta_correctly() {
        assert_eq!(compute_cpu_pct_delta((100, 200, 100), (150, 300, 200)), 75);
        assert_eq!(compute_cpu_pct_delta((100, 200, 100), (100, 200, 100)), 0);
    }

    #[test]
    fn cleans_capability_registry_names() {
        assert_eq!(
            clean_capability_app_name("C:#Program Files#Tencent#WeMeet#wemeetapp.exe"),
            "wemeetapp"
        );
        assert_eq!(
            clean_capability_app_name("Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe"),
            "WindowsSoundRecorder"
        );
    }
}
