//! Native Windows system telemetry (CPU / RAM / Network ↓↑) and live privacy
//! indicator detection (Microphone / Location / Camera active usage) with zero
//! extra crate dependencies.

/// Live system telemetry and privacy activity snapshot rendered on the Topbar,
/// Control Center, System Monitor popup, and Live Privacy capsule.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemTelemetrySnapshot {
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
    if v >= 1024.0 {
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
    prev_net: Option<(u64, u64, std::time::Instant)>,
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
        // 1. CPU via GetSystemTimes
        if let Some(curr) = read_system_times() {
            let pct = if let Some(prev) = self.prev_cpu {
                compute_cpu_pct_delta(prev, curr)
            } else {
                0
            };
            self.prev_cpu = Some(curr);
            self.snapshot.cpu_pct = pct;
            self.snapshot.cpu_history.rotate_left(1);
            self.snapshot.cpu_history[9] = pct;
        }

        // 2. RAM via GlobalMemoryStatusEx
        if let Some((pct, used_gb, total_gb)) = read_memory_status() {
            self.snapshot.ram_pct = pct;
            self.snapshot.ram_used_gb = used_gb;
            self.snapshot.ram_total_gb = total_gb;
        }

        // 3. Network ↓/↑ via dynamic iphlpapi!GetIfTable
        if let Some((rx_bytes, tx_bytes)) = read_network_octets() {
            let now = std::time::Instant::now();
            if let Some((prev_rx, prev_tx, prev_t)) = self.prev_net {
                let dt = now.duration_since(prev_t).as_secs_f32().max(0.2);
                let drx = rx_bytes.saturating_sub(prev_rx) as f32;
                let dtx = tx_bytes.saturating_sub(prev_tx) as f32;
                self.snapshot.net_down_kbps = (drx / 1024.0) / dt;
                self.snapshot.net_up_kbps = (dtx / 1024.0) / dt;
            }
            self.prev_net = Some((rx_bytes, tx_bytes, now));
        }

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

#[cfg(windows)]
fn read_network_octets() -> Option<(u64, u64)> {
    use std::ffi::c_void;
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    // Standard Win32 MIB_IFROW layout (860 bytes on x86_64/x86)
    #[repr(C)]
    struct MibIfRow {
        wsz_name: [u16; 256],
        dw_index: u32,
        dw_type: u32,
        dw_mtu: u32,
        dw_speed: u32,
        dw_phys_addr_len: u32,
        b_phys_addr: [u8; 8],
        dw_admin_status: u32,
        dw_oper_status: u32,
        dw_last_change: u32,
        dw_in_octets: u32,
        dw_in_ucast_pkts: u32,
        dw_in_nucast_pkts: u32,
        dw_in_discards: u32,
        dw_in_errors: u32,
        dw_in_unknown_protos: u32,
        dw_out_octets: u32,
        dw_out_ucast_pkts: u32,
        dw_out_nucast_pkts: u32,
        dw_out_discards: u32,
        dw_out_errors: u32,
        dw_out_qlen: u32,
        dw_descr_len: u32,
        b_descr: [u8; 256],
    }

    type GetIfTableFn = unsafe extern "system" fn(*mut c_void, *mut u32, i32) -> u32;
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

    unsafe {
        let hmod = LoadLibraryW(w!("iphlpapi.dll")).ok()?;
        let proc = GetProcAddress(hmod, s!("GetIfTable"))?;
        let get_if_table: GetIfTableFn = std::mem::transmute(proc);

        let mut size: u32 = 0;
        let r0 = get_if_table(std::ptr::null_mut(), &mut size, 0);
        if r0 != ERROR_INSUFFICIENT_BUFFER || size < 4 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let r1 = get_if_table(buf.as_mut_ptr() as *mut c_void, &mut size, 0);
        if r1 != 0 {
            return None;
        }
        let num_entries = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_size = std::mem::size_of::<MibIfRow>();
        let header_off = 4usize;
        let max_rows = buf.len().saturating_sub(header_off) / row_size;
        let count = num_entries.min(max_rows);

        let mut total_in: u64 = 0;
        let mut total_out: u64 = 0;
        for i in 0..count {
            let ptr = buf.as_ptr().add(header_off + i * row_size) as *const MibIfRow;
            let row = std::ptr::read_unaligned(ptr);
            if row.dw_type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            // Operational status >= 4 (IF_OPER_STATUS_CONNECTED / OPERATIONAL)
            if row.dw_oper_status >= 4 {
                total_in = total_in.saturating_add(row.dw_in_octets as u64);
                total_out = total_out.saturating_add(row.dw_out_octets as u64);
            }
        }
        Some((total_in, total_out))
    }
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
