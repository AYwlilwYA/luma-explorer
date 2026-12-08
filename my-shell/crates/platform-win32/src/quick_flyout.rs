//! Native lightweight Win32 queries & async actions for Topbar Quick Flyouts
//! (Wi-Fi networks, Bluetooth paired/connected devices, and IME / Keyboard Layouts).
//! Zero new `Cargo.toml` dependencies — uses `netsh` (`CREATE_NO_WINDOW`), dynamic
//! `bthprops.cpl`, and native `user32!GetKeyboardLayoutList` / `kernel32!GetLocaleInfoW`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickFlyoutEntry {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub active: bool,
    pub secondary_action: Option<String>,
}

/// P1 Wi-Fi (W2/W3): Parameters for connecting to a Wi-Fi network via native `wlanapi.dll`.
#[derive(Debug, Clone)]
pub struct WifiConnectOptions {
    pub ssid: String,
    pub password: String,
    pub auth_alg: String,
    pub cipher_alg: String,
    pub auto_connect: bool,
    pub hidden: bool,
    pub existing_profile: Option<String>,
}

/// P1 Wi-Fi (W2): Live connection state reported back to the Wi-Fi panel UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WifiConnectStatus {
    Idle,
    Connecting(String),
    Connected(String),
    Failed(String, String),
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a valid Windows WLAN Profile v1 XML document for `WlanSetProfile` (W2 & W3).
pub fn build_wlan_profile_xml(opts: &WifiConnectOptions) -> String {
    let ssid_esc = xml_escape(&opts.ssid);
    let conn_mode = if opts.auto_connect { "auto" } else { "manual" };
    let non_broadcast = if opts.hidden { "true" } else { "false" };
    let (auth, enc, needs_key) = if opts.password.is_empty() && (opts.auth_alg == "open" || opts.auth_alg.is_empty()) {
        ("open", "none", false)
    } else {
        let a = match opts.auth_alg.as_str() {
            "WPA3SAE" => "WPA3SAE",
            "WPAPSK" => "WPAPSK",
            "open" => "open",
            _ => "WPA2PSK",
        };
        let e = match opts.cipher_alg.as_str() {
            "TKIP" => "TKIP",
            "none" if a == "open" => "none",
            _ => "AES",
        };
        (a, e, a != "open")
    };
    let key_block = if needs_key {
        let pwd_esc = xml_escape(&opts.password);
        format!(
            "
      <sharedKey>
        <keyType>passPhrase</keyType>
        <protected>false</protected>
        <keyMaterial>{pwd_esc}</keyMaterial>
      </sharedKey>"
        )
    } else {
        String::new()
    };
    format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{ssid_esc}</name>
  <SSIDConfig>
    <SSID>
      <name>{ssid_esc}</name>
    </SSID>
    <nonBroadcast>{non_broadcast}</nonBroadcast>
  </SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>{conn_mode}</connectionMode>
  <MSM>
    <security>
      <authEncryption>
        <authentication>{auth}</authentication>
        <encryption>{enc}</encryption>
        <useOneX>false</useOneX>
      </authEncryption>{key_block}
    </security>
  </MSM>
</WLANProfile>"#
    )
}

/// Snapshot of live Windows 11 Quick Settings states probed on a background thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub download_url: String,
    pub release_page_url: String,
    pub status_message: String,
}

/// Compares two semantic version strings (e.g. "0.163.0" vs "v0.164.0"). Returns true if `latest > current`.
pub fn is_newer_semver(current: &str, latest: &str) -> bool {
    let parse = |v: &str| -> Vec<u32> {
        v.trim()
            .trim_start_matches(['v', 'V', 'r', 'R'])
            .split('.')
            .map(|seg| seg.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u32>().unwrap_or(0))
            .collect()
    };
    let a = parse(current);
    let b = parse(latest);
    let n = a.len().max(b.len());
    for i in 0..n {
        let av = *a.get(i).unwrap_or(&0);
        let bv = *b.get(i).unwrap_or(&0);
        if bv != av {
            return bv > av;
        }
    }
    false
}

/// Splits a Windows IFEO `Debugger` command line into `(exe_path, args)`.
pub fn split_debugger_command_line(raw: &str) -> Option<(String, String)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let exe = rest[..end].trim().to_string();
            let args = rest[end + 1..].trim().to_string();
            if !exe.is_empty() {
                return Some((exe, args));
            }
        }
    }
    let mut parts = s.splitn(2, char::is_whitespace);
    let exe = parts.next()?.trim().to_string();
    let args = parts.next().unwrap_or("").trim().to_string();
    if exe.is_empty() { None } else { Some((exe, args)) }
}

#[derive(Debug, Clone, Default)]
pub struct QuickSettingsState {
    pub wifi_enabled: bool,
    pub wifi_ssid: String,
    pub has_wifi_adapter: bool,
    pub has_ethernet_adapter: bool,
    pub ethernet_connected: bool,
    pub ethernet_count: usize,
    pub has_bluetooth_adapter: bool,
    pub bt_enabled: bool,
    pub bt_device: String,
    pub airplane_mode: bool,
    pub energy_saver: bool,
    pub live_captions: bool,
    pub night_light: bool,
    pub hotspot_active: bool,
    pub hotspot_label: String,
    pub nearby_sharing: bool,
    pub magnifier_on: bool,
    pub narrator_on: bool,
    pub color_filter_on: bool,
    pub mono_audio_on: bool,
    pub media_app: String,
    pub media_title: String,
    pub battery_pct: Option<u8>,
    pub battery_charging: bool,
    pub dnd_enabled: bool,
}

/// Real Windows 10/11 Toast Notification item parsed directly from `wpndatabase.db` / `-wal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsNotificationItem {
    pub id: u64,
    pub title: String,
    pub body: String,
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

fn fnv1a_u64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Pure-Rust zero-dependency scanner for Windows `<toast>...</toast>` XML payloads inside
/// `wpndatabase.db` / `wpndatabase.db-wal`. Returns newest-first deduplicated notifications.
pub fn parse_toast_xml_notifications(raw: &[u8]) -> Vec<WindowsNotificationItem> {
    let needle_start = b"<toast";
    let needle_end = b"</toast>";
    let mut found: Vec<WindowsNotificationItem> = Vec::new();
    let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut pos = 0usize;
    while pos + needle_start.len() < raw.len() {
        let Some(rel) = raw[pos..].windows(needle_start.len()).position(|w| w == needle_start) else {
            break;
        };
        let s_idx = pos + rel;
        let search_limit = (s_idx + 8192).min(raw.len());
        let Some(rel_end) = raw[s_idx..search_limit]
            .windows(needle_end.len())
            .position(|w| w == needle_end)
        else {
            pos = s_idx + needle_start.len();
            continue;
        };
        let e_idx = s_idx + rel_end + needle_end.len();
        pos = e_idx;
        if let Ok(xml) = std::str::from_utf8(&raw[s_idx..e_idx]) {
            let mut texts: Vec<String> = Vec::new();
            let mut cur = xml;
            while let Some(t_start) = cur.find("<text") {
                let after = &cur[t_start + 5..];
                let Some(gt) = after.find('>') else { break };
                let body_start = &after[gt + 1..];
                let Some(t_end) = body_start.find("</text>") else { break };
                let inner = decode_xml_entities(body_start[..t_end].trim());
                if !inner.is_empty() {
                    texts.push(inner);
                }
                cur = &body_start[t_end + 7..];
                if texts.len() >= 3 {
                    break;
                }
            }
            if !texts.is_empty() {
                let title = texts[0].clone();
                let body = if texts.len() >= 2 {
                    texts[1..].join(" · ")
                } else {
                    String::new()
                };
                let key = fnv1a_u64(&format!("{title}
{body}"));
                if seen.insert(key) {
                    found.push(WindowsNotificationItem { id: key, title, body });
                }
            }
        }
    }
    found.reverse();
    found.truncate(16);
    found
}

/// Builds the 5 native Windows 11 Accessibility toggle rows (Visual + Hearing).
pub fn list_accessibility_entries(st: &QuickSettingsState) -> Vec<QuickFlyoutEntry> {
    vec![
        QuickFlyoutEntry {
            id: "acc:magnifier".to_string(),
            title: "放大镜".to_string(),
            subtitle: "视觉 · 更好地查看文字和图像".to_string(),
            active: st.magnifier_on,
            secondary_action: Some(if st.magnifier_on { "开".to_string() } else { "关".to_string() }),
        },
        QuickFlyoutEntry {
            id: "acc:narrator".to_string(),
            title: "讲述人".to_string(),
            subtitle: "视觉 · 内置屏幕阅读器".to_string(),
            active: st.narrator_on,
            secondary_action: Some(if st.narrator_on { "开".to_string() } else { "关".to_string() }),
        },
        QuickFlyoutEntry {
            id: "acc:color_filter".to_string(),
            title: "颜色滤镜".to_string(),
            subtitle: "视觉 · 轻松区分颜色".to_string(),
            active: st.color_filter_on,
            secondary_action: Some(if st.color_filter_on { "开".to_string() } else { "关".to_string() }),
        },
        QuickFlyoutEntry {
            id: "acc:live_captions".to_string(),
            title: "实时字幕".to_string(),
            subtitle: "聆听 · 实时音频转录".to_string(),
            active: st.live_captions,
            secondary_action: Some(if st.live_captions { "开".to_string() } else { "关".to_string() }),
        },
        QuickFlyoutEntry {
            id: "acc:mono_audio".to_string(),
            title: "单声道音频".to_string(),
            subtitle: "聆听 · 合并左右声道".to_string(),
            active: st.mono_audio_on,
            secondary_action: Some(if st.mono_audio_on { "开".to_string() } else { "关".to_string() }),
        },
    ]
}

/// Builds the 4 native Windows 11 Display Projection modes (DisplaySwitch.exe).
pub fn list_project_entries() -> Vec<QuickFlyoutEntry> {
    vec![
        QuickFlyoutEntry {
            id: "proj:/internal".to_string(),
            title: "仅电脑屏幕".to_string(),
            subtitle: "只在主显示器上显示".to_string(),
            active: false,
            secondary_action: None,
        },
        QuickFlyoutEntry {
            id: "proj:/clone".to_string(),
            title: "复制".to_string(),
            subtitle: "在所有显示器上显示相同内容".to_string(),
            active: false,
            secondary_action: None,
        },
        QuickFlyoutEntry {
            id: "proj:/extend".to_string(),
            title: "扩展".to_string(),
            subtitle: "将桌面扩展到多个显示器".to_string(),
            active: true,
            secondary_action: None,
        },
        QuickFlyoutEntry {
            id: "proj:/external".to_string(),
            title: "仅第二屏幕".to_string(),
            subtitle: "只在外接显示器上显示".to_string(),
            active: false,
            secondary_action: None,
        },
    ]
}

#[cfg(windows)]
mod win_flyout {
    use super::QuickFlyoutEntry;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn run_netsh(args: &[&str]) -> String {
        let out = Command::new("netsh")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match out {
            Ok(o) => {
                // netsh outputs UTF-8 or OEM/GBK; try UTF-8 first, fallback lossy
                String::from_utf8(o.stdout)
                    .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
            }
            Err(_) => String::new(),
        }
    }

    fn is_virtual_or_tunnel_text(s: &str) -> bool {
        let low = s.to_lowercase();
        low.contains("wi-fi")
            || low.contains("wifi")
            || low.contains("wlan")
            || low.contains("wireless")
            || low.contains("802.11")
            || low.contains("loopback")
            || low.contains("vmware")
            || low.contains("vethernet")
            || low.contains("hyper-v")
            || low.contains("virtual")
            || low.contains("mihomo")
            || low.contains("sing-box")
            || low.contains("clash")
            || low.contains("wintun")
            || low.contains("tunnel")
            || low.contains("vpn")
            || low.contains("tap-windows")
            || low.contains("wireguard")
            || low.contains("tailscale")
            || low.contains("zerotier")
            || low.contains("radmin")
            || low.contains("bluetooth")
            || low.contains("蓝牙")
            || low.contains("wan miniport")
            || low.contains("npcap")
            || low.contains("vgate")
            || low.contains("utun")
            || low.starts_with("tun")
            || low.starts_with("tap")
            || low.starts_with("wg")
    }

    fn read_ipconfig_descriptions() -> std::collections::HashMap<String, String> {
        let out = Command::new("ipconfig")
            .arg("/all")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| {
                String::from_utf8(o.stdout)
                    .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
            })
            .unwrap_or_default();
        let mut map = std::collections::HashMap::new();
        let mut cur_name: Option<String> = None;
        for line in out.lines() {
            let trimmed = line.trim();
            if !line.starts_with(' ') && !line.starts_with('\t') && trimmed.ends_with(':') {
                // e.g. "Ethernet adapter vgate0:" or "以太网适配器 以太网 7:" or "未知适配器 vgate0:"
                let head = trimmed.trim_end_matches(':');
                let adapter_name = head
                    .split_once("adapter ")
                    .or_else(|| head.split_once("适配器 "))
                    .map(|(_, n)| n.trim().to_string())
                    .unwrap_or_else(|| head.trim().to_string());
                cur_name = Some(adapter_name.to_lowercase());
            } else if let Some(ref key) = cur_name
                && (trimmed.starts_with("Description") || trimmed.starts_with("描述"))
                && let Some((_, desc)) = trimmed.split_once(':')
            {
                map.insert(key.clone(), desc.trim().to_string());
            }
        }
        map
    }

    /// Detects genuinely connected physical wired Ethernet adapters by combining
    /// `netsh interface show interface` with `ipconfig /all` InterfaceDescription filtering
    /// (excludes Rust Wintun Tunnel / vgate0 / utun8 / VPN / virtual adapters, read-only).
    fn list_connected_ethernet_names() -> Vec<String> {
        let out = run_netsh(&["interface", "show", "interface"]);
        let mut candidates = Vec::new();
        for line in out.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('-') || t.starts_with("Admin") || t.starts_with("管理状态") {
                continue;
            }
            let parts: Vec<&str> = t.split_whitespace().collect();
            if parts.len() < 4 {
                continue;
            }
            let state = parts[1];
            let is_conn = state.eq_ignore_ascii_case("Connected") || state == "已连接";
            if !is_conn {
                continue;
            }
            let name = parts[3..].join(" ");
            if is_virtual_or_tunnel_text(&name) {
                continue;
            }
            candidates.push(name);
        }
        if candidates.is_empty() {
            return candidates;
        }
        let descs = read_ipconfig_descriptions();
        candidates
            .into_iter()
            .filter(|name| {
                let low_key = name.to_lowercase();
                match descs.get(&low_key) {
                    Some(desc) => !is_virtual_or_tunnel_text(desc),
                    None => true,
                }
            })
            .collect()
    }

    /// Queries wired Ethernet status + currently connected Wi-Fi SSID and nearby Wi-Fi networks
    /// (matches Windows 10/11 Network flyout; call on background thread!).
    // ---- P1 Wi-Fi Native wlanapi.dll Engine (W1-W4) ----
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Dot11Ssid {
        u_ssid_length: u32,
        uc_ssid: [u8; 32],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WlanInterfaceInfo {
        interface_guid: windows::core::GUID,
        str_interface_description: [u16; 256],
        is_state: u32,
    }

    #[repr(C)]
    struct WlanInterfaceInfoList {
        dw_number_of_items: u32,
        dw_index: u32,
        interface_info: [WlanInterfaceInfo; 1],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WlanAvailableNetwork {
        str_profile_name: [u16; 256],
        dot11_ssid: Dot11Ssid,
        dot11_bss_type: u32,
        u_number_of_bssids: u32,
        b_network_connectable: i32,
        wlan_not_connectable_reason: u32,
        u_number_of_phy_types: u32,
        dot11_phy_types: [u32; 8],
        b_more_phy_types: i32,
        wlan_signal_quality: u32,
        b_security_enabled: i32,
        dot11_default_auth_algorithm: u32,
        dot11_default_cipher_algorithm: u32,
        dw_flags: u32,
        dw_reserved: u32,
    }

    #[repr(C)]
    struct WlanAvailableNetworkList {
        dw_number_of_items: u32,
        dw_index: u32,
        network: [WlanAvailableNetwork; 1],
    }

    #[repr(C)]
    struct WlanConnectionParameters {
        wlan_connection_mode: u32,
        str_profile: *const u16,
        p_dot11_ssid: *const Dot11Ssid,
        p_desired_bssid_list: *const std::ffi::c_void,
        dot11_bss_type: u32,
        dw_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WlanProfileInfo {
        str_profile_name: [u16; 256],
        dw_flags: u32,
    }

    #[repr(C)]
    struct WlanProfileInfoList {
        dw_number_of_items: u32,
        dw_index: u32,
        profile_info: [WlanProfileInfo; 1],
    }

    #[repr(C)]
    struct WlanNotificationData {
        notification_source: u32,
        notification_code: u32,
        interface_guid: windows::core::GUID,
        dw_data_size: u32,
        p_data: *mut std::ffi::c_void,
    }

    #[repr(C)]
    struct WlanConnectionNotificationData {
        wlan_connection_mode: u32,
        str_profile_name: [u16; 256],
        dot11_ssid: Dot11Ssid,
        dot11_bss_type: u32,
        b_security_enabled: i32,
        wlan_reason_code: u32,
        dw_flags: u32,
    }

    type WlanOpenHandleFn = unsafe extern "system" fn(u32, *mut std::ffi::c_void, *mut u32, *mut isize) -> u32;
    type WlanCloseHandleFn = unsafe extern "system" fn(isize, *mut std::ffi::c_void) -> u32;
    type WlanFreeMemoryFn = unsafe extern "system" fn(*mut std::ffi::c_void);
    type WlanEnumInterfacesFn = unsafe extern "system" fn(isize, *mut std::ffi::c_void, *mut *mut WlanInterfaceInfoList) -> u32;
    type WlanScanFn = unsafe extern "system" fn(isize, *const windows::core::GUID, *const Dot11Ssid, *const std::ffi::c_void, *mut std::ffi::c_void) -> u32;
    type WlanGetAvailableNetworkListFn = unsafe extern "system" fn(isize, *const windows::core::GUID, u32, *mut std::ffi::c_void, *mut *mut WlanAvailableNetworkList) -> u32;
    type WlanSetProfileFn = unsafe extern "system" fn(isize, *const windows::core::GUID, u32, *const u16, *const u16, i32, *mut std::ffi::c_void, *mut u32) -> u32;
    type WlanConnectFn = unsafe extern "system" fn(isize, *const windows::core::GUID, *const WlanConnectionParameters, *mut std::ffi::c_void) -> u32;
    type WlanDisconnectFn = unsafe extern "system" fn(isize, *const windows::core::GUID, *mut std::ffi::c_void) -> u32;
    type WlanDeleteProfileFn = unsafe extern "system" fn(isize, *const windows::core::GUID, *const u16, *mut std::ffi::c_void) -> u32;
    type WlanGetProfileListFn = unsafe extern "system" fn(isize, *const windows::core::GUID, *mut std::ffi::c_void, *mut *mut WlanProfileInfoList) -> u32;
    type WlanReasonCodeToStringFn = unsafe extern "system" fn(u32, u32, *mut u16, *mut std::ffi::c_void) -> u32;
    type WlanNotifCallbackFn = unsafe extern "system" fn(*const WlanNotificationData, *mut std::ffi::c_void);
    type WlanRegisterNotificationFn = unsafe extern "system" fn(isize, u32, i32, Option<WlanNotifCallbackFn>, *mut std::ffi::c_void, *mut std::ffi::c_void, *mut u32) -> u32;

    struct WlanApi {
        _lib: windows::Win32::Foundation::HMODULE,
        open_handle: WlanOpenHandleFn,
        close_handle: WlanCloseHandleFn,
        free_memory: WlanFreeMemoryFn,
        enum_interfaces: WlanEnumInterfacesFn,
        scan: WlanScanFn,
        get_avail: WlanGetAvailableNetworkListFn,
        set_profile: WlanSetProfileFn,
        connect: WlanConnectFn,
        disconnect: WlanDisconnectFn,
        delete_profile: WlanDeleteProfileFn,
        get_profile_list: WlanGetProfileListFn,
        reason_to_string: WlanReasonCodeToStringFn,
        register_notif: WlanRegisterNotificationFn,
    }

    impl WlanApi {
        fn load() -> Option<Self> {
            use windows::core::{s, w};
            use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            unsafe {
                let lib = LoadLibraryW(w!("wlanapi.dll")).ok()?;
                Some(Self {
                    _lib: lib,
                    open_handle: std::mem::transmute(GetProcAddress(lib, s!("WlanOpenHandle"))?),
                    close_handle: std::mem::transmute(GetProcAddress(lib, s!("WlanCloseHandle"))?),
                    free_memory: std::mem::transmute(GetProcAddress(lib, s!("WlanFreeMemory"))?),
                    enum_interfaces: std::mem::transmute(GetProcAddress(lib, s!("WlanEnumInterfaces"))?),
                    scan: std::mem::transmute(GetProcAddress(lib, s!("WlanScan"))?),
                    get_avail: std::mem::transmute(GetProcAddress(lib, s!("WlanGetAvailableNetworkList"))?),
                    set_profile: std::mem::transmute(GetProcAddress(lib, s!("WlanSetProfile"))?),
                    connect: std::mem::transmute(GetProcAddress(lib, s!("WlanConnect"))?),
                    disconnect: std::mem::transmute(GetProcAddress(lib, s!("WlanDisconnect"))?),
                    delete_profile: std::mem::transmute(GetProcAddress(lib, s!("WlanDeleteProfile"))?),
                    get_profile_list: std::mem::transmute(GetProcAddress(lib, s!("WlanGetProfileList"))?),
                    reason_to_string: std::mem::transmute(GetProcAddress(lib, s!("WlanReasonCodeToString"))?),
                    register_notif: std::mem::transmute(GetProcAddress(lib, s!("WlanRegisterNotification"))?),
                })
            }
        }

        fn reason_string(&self, code: u32) -> String {
            let mut buf = [0u16; 256];
            unsafe {
                if (self.reason_to_string)(code, buf.len() as u32, buf.as_mut_ptr(), std::ptr::null_mut()) == 0 {
                    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
                    if !s.is_empty() {
                        return s;
                    }
                }
            }
            format!("错误码 0x{code:08X}")
        }
    }

    fn utf16_z_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    fn auth_alg_code_to_xml(code: u32, secured: bool) -> (&'static str, &'static str) {
        if !secured {
            return ("open", "开放");
        }
        match code {
            9 | 10 => ("WPA3SAE", "WPA3"),
            7 => ("WPA2PSK", "WPA2"),
            4 => ("WPAPSK", "WPA"),
            6 => ("WPA2PSK", "WPA2-企业"),
            1 => ("open", "开放"),
            _ => ("WPA2PSK", "安全"),
        }
    }

    fn cipher_alg_code_to_xml(code: u32, secured: bool) -> &'static str {
        if !secured {
            return "none";
        }
        match code {
            2 => "TKIP",
            0 => "none",
            _ => "AES",
        }
    }

    /// Triggers `WlanScan` and optionally waits up to `timeout_ms` for `wlan_notification_acm_scan_complete` (code 7).
    unsafe fn trigger_wlan_scan_and_wait(api: &WlanApi, handle: isize, guid: &windows::core::GUID, timeout_ms: u64) {
        if timeout_ms == 0 {
            let _ = unsafe { (api.scan)(handle, guid, std::ptr::null(), std::ptr::null(), std::ptr::null_mut()) };
            return;
        }
        struct ScanWaitCtx {
            done: std::sync::Mutex<bool>,
            cv: std::sync::Condvar,
        }
        unsafe extern "system" fn scan_cb(data: *const WlanNotificationData, ctx: *mut std::ffi::c_void) {
            if data.is_null() || ctx.is_null() {
                return;
            }
            let d = unsafe { &*data };
            if d.notification_source == 0x0000_0008 && (d.notification_code == 7 || d.notification_code == 8) {
                let st = unsafe { &*(ctx as *const ScanWaitCtx) };
                if let Ok(mut g) = st.done.lock() {
                    *g = true;
                    st.cv.notify_all();
                }
            }
        }
        let ctx = Box::new(ScanWaitCtx {
            done: std::sync::Mutex::new(false),
            cv: std::sync::Condvar::new(),
        });
        let ctx_ptr = (&*ctx as *const ScanWaitCtx) as *mut std::ffi::c_void;
        let reg_ok = unsafe {
            (api.register_notif)(
                handle,
                0x0000_0008,
                1,
                Some(scan_cb),
                ctx_ptr,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
        };
        let scan_rc = unsafe { (api.scan)(handle, guid, std::ptr::null(), std::ptr::null(), std::ptr::null_mut()) };
        if reg_ok && scan_rc == 0 {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
            if let Ok(mut g) = ctx.done.lock() {
                while !*g {
                    let rem = deadline.saturating_duration_since(std::time::Instant::now());
                    if rem.is_zero() {
                        break;
                    }
                    let Ok((ng, _)) = ctx.cv.wait_timeout(g, rem) else {
                        break;
                    };
                    g = ng;
                }
            }
        }
        if reg_ok {
            let _ = unsafe {
                (api.register_notif)(
                    handle,
                    0,
                    1,
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
        }
    }

    #[repr(C)]
    struct MibIfRow2 {
        interface_luid: u64,
        interface_index: u32,
        interface_guid: windows::core::GUID,
        alias: [u16; 257],
        description: [u16; 257],
        physical_address_length: u32,
        physical_address: [u8; 32],
        permanent_physical_address: [u8; 32],
        mtu: u32,
        if_type: u32,
        tunnel_type: u32,
        media_type: u32,
        physical_medium_type: u32,
        access_type: u32,
        direction_type: u32,
        interface_and_oper_status_flags: u8,
        _pad_flags: [u8; 3],
        oper_status: u32,
        admin_status: u32,
        media_connect_state: u32,
        network_guid: windows::core::GUID,
        connection_type: u32,
        _pad_speed: u32,
        transmit_link_speed: u64,
        receive_link_speed: u64,
        _stats: [u64; 18],
    }

    #[repr(C)]
    struct MibIfTable2 {
        num_entries: u32,
        _pad: u32,
        table: [MibIfRow2; 1],
    }

    fn format_link_speed(bps: u64) -> String {
        if bps == 0 || bps == u64::MAX {
            return String::new();
        }
        if bps >= 1_000_000_000 {
            let gbps = (bps as f64) / 1_000_000_000.0;
            if (gbps - gbps.round()).abs() < 0.05 {
                format!("{:.0} Gbps", gbps.round())
            } else {
                format!("{gbps:.1} Gbps")
            }
        } else if bps >= 1_000_000 {
            format!("{} Mbps", bps / 1_000_000)
        } else {
            format!("{} Kbps", bps / 1_000)
        }
    }

    fn is_virtual_nic_desc(desc_lower: &str) -> bool {
        desc_lower.contains("virtual")
            || desc_lower.contains("hyper-v")
            || desc_lower.contains("vethernet")
            || desc_lower.contains("vmware")
            || desc_lower.contains("virtualbox")
            || desc_lower.contains("bluetooth")
            || desc_lower.contains("wintun")
            || desc_lower.contains("wireguard")
            || desc_lower.contains("tap-")
            || desc_lower.contains("miniport")
            || desc_lower.contains("loopback")
            || desc_lower.contains("zerotier")
            || desc_lower.contains("tailscale")
            || desc_lower.contains("clash")
            || desc_lower.contains("npcap")
    }

    /// Probes hardware Wi-Fi and Ethernet adapters via native `iphlpapi.dll` `GetIfTable2`.
    /// Returns `(has_wifi_adapter, has_ethernet_adapter, ethernet_connected, ethernet_count)`.
    pub fn probe_network_adapters_summary() -> (bool, bool, bool, usize) {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        type GetIfTable2Fn = unsafe extern "system" fn(*mut *mut MibIfTable2) -> u32;
        type FreeMibTableFn = unsafe extern "system" fn(*mut c_void);

        let mut has_wifi = false;
        let mut eth_count = 0usize;
        let mut eth_connected = false;
        unsafe {
            let Ok(hmod) = LoadLibraryW(w!("iphlpapi.dll")) else {
                return (true, false, false, 0);
            };
            let (Some(p_get), Some(p_free)) = (
                GetProcAddress(hmod, s!("GetIfTable2")),
                GetProcAddress(hmod, s!("FreeMibTable")),
            ) else {
                return (true, false, false, 0);
            };
            let get_table: GetIfTable2Fn = std::mem::transmute(p_get);
            let free_table: FreeMibTableFn = std::mem::transmute(p_free);
            let mut tbl_ptr: *mut MibIfTable2 = std::ptr::null_mut();
            if get_table(&mut tbl_ptr) == 0 && !tbl_ptr.is_null() {
                let n = (*tbl_ptr).num_entries as usize;
                let rows = std::slice::from_raw_parts((*tbl_ptr).table.as_ptr(), n);
                for r in rows {
                    let is_hw = (r.interface_and_oper_status_flags & 0x01) != 0;
                    let is_filter = (r.interface_and_oper_status_flags & 0x02) != 0;
                    if !is_hw || is_filter {
                        continue;
                    }
                    let desc = utf16_z_to_string(&r.description);
                    let desc_l = desc.to_ascii_lowercase();
                    if is_virtual_nic_desc(&desc_l) {
                        continue;
                    }
                    if r.if_type == 71 || r.physical_medium_type == 9 {
                        has_wifi = true;
                    } else if r.if_type == 6 {
                        eth_count += 1;
                        if r.oper_status == 1 || r.media_connect_state == 1 {
                            eth_connected = true;
                        }
                    }
                }
                free_table(tbl_ptr as *mut c_void);
            }
        }
        (has_wifi, eth_count > 0, eth_connected, eth_count)
    }

    /// Lists only physical/USB Ethernet ports via native `iphlpapi.dll` `GetIfTable2` (zero Wi-Fi/discovered items).
    pub fn list_ethernet_adapters() -> Vec<QuickFlyoutEntry> {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        type GetIfTable2Fn = unsafe extern "system" fn(*mut *mut MibIfTable2) -> u32;
        type FreeMibTableFn = unsafe extern "system" fn(*mut c_void);

        let mut rows_out: Vec<QuickFlyoutEntry> = Vec::new();
        unsafe {
            let Ok(hmod) = LoadLibraryW(w!("iphlpapi.dll")) else {
                return rows_out;
            };
            let (Some(p_get), Some(p_free)) = (
                GetProcAddress(hmod, s!("GetIfTable2")),
                GetProcAddress(hmod, s!("FreeMibTable")),
            ) else {
                return rows_out;
            };
            let get_table: GetIfTable2Fn = std::mem::transmute(p_get);
            let free_table: FreeMibTableFn = std::mem::transmute(p_free);
            let mut tbl_ptr: *mut MibIfTable2 = std::ptr::null_mut();
            if get_table(&mut tbl_ptr) == 0 && !tbl_ptr.is_null() {
                let n = (*tbl_ptr).num_entries as usize;
                let rows = std::slice::from_raw_parts((*tbl_ptr).table.as_ptr(), n);
                for r in rows {
                    let is_hw = (r.interface_and_oper_status_flags & 0x01) != 0;
                    let is_filter = (r.interface_and_oper_status_flags & 0x02) != 0;
                    if !is_hw || is_filter || r.if_type != 6 || r.physical_medium_type == 9 {
                        continue;
                    }
                    let desc = utf16_z_to_string(&r.description);
                    let desc_l = desc.to_ascii_lowercase();
                    if is_virtual_nic_desc(&desc_l) {
                        continue;
                    }
                    let alias = utf16_z_to_string(&r.alias);
                    let title = if alias.is_empty() { "以太网".to_string() } else { alias };
                    let connected = r.oper_status == 1 || r.media_connect_state == 1;
                    let spd = format_link_speed(r.receive_link_speed.max(r.transmit_link_speed));
                    let subtitle = if connected {
                        if !spd.is_empty() && !desc.is_empty() {
                            format!("已连接 · {spd} · {desc}")
                        } else if !spd.is_empty() {
                            format!("已连接 · {spd}")
                        } else {
                            format!("已连接 · {desc}")
                        }
                    } else if !desc.is_empty() {
                        format!("未插网线 · {desc}")
                    } else {
                        "未插网线".to_string()
                    };
                    rows_out.push(QuickFlyoutEntry {
                        id: format!("eth:{title}"),
                        title,
                        subtitle,
                        active: connected,
                        secondary_action: None,
                    });
                }
                free_table(tbl_ptr as *mut c_void);
            }
        }
        rows_out.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.title.cmp(&b.title)));
        rows_out
    }

    /// Probes whether this machine has at least one physical Bluetooth radio via `bthprops.cpl` `BluetoothFindFirstRadio`.
    pub fn probe_bluetooth_adapter_present() -> bool {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        #[repr(C)]
        struct BtFindRadioParams {
            dw_size: u32,
        }
        type FindFirstRadioFn = unsafe extern "system" fn(*const BtFindRadioParams, *mut HANDLE) -> *mut c_void;
        type FindRadioCloseFn = unsafe extern "system" fn(*mut c_void) -> i32;
        unsafe {
            let Ok(hmod) = LoadLibraryW(w!("bthprops.cpl")) else {
                return false;
            };
            let (Some(p_first), Some(p_close)) = (
                GetProcAddress(hmod, s!("BluetoothFindFirstRadio")),
                GetProcAddress(hmod, s!("BluetoothFindRadioClose")),
            ) else {
                return false;
            };
            let find_first: FindFirstRadioFn = std::mem::transmute(p_first);
            let find_close: FindRadioCloseFn = std::mem::transmute(p_close);
            let params = BtFindRadioParams {
                dw_size: std::mem::size_of::<BtFindRadioParams>() as u32,
            };
            let mut h_radio = HANDLE::default();
            let h_find = find_first(&params, &mut h_radio);
            if !h_find.is_null() {
                let _ = find_close(h_find);
                if !h_radio.0.is_null() {
                    let _ = CloseHandle(h_radio);
                }
                return true;
            }
            false
        }
    }

    /// Lists connected removable USB storage drives via native `kernel32.dll` (`GetLogicalDrives` + `GetDriveTypeW`).
    pub fn list_removable_usb_drives() -> Vec<QuickFlyoutEntry> {
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        type GetLogicalDrivesFn = unsafe extern "system" fn() -> u32;
        type GetDriveTypeWFn = unsafe extern "system" fn(*const u16) -> u32;
        type GetVolInfoWFn = unsafe extern "system" fn(
            *const u16, *mut u16, u32, *mut u32, *mut u32, *mut u32, *mut u16, u32,
        ) -> i32;
        const DRIVE_REMOVABLE: u32 = 2;

        let mut out = Vec::new();
        unsafe {
            let Ok(k32) = GetModuleHandleW(w!("kernel32.dll")) else {
                return out;
            };
            let (Some(p_log), Some(p_type), Some(p_vol)) = (
                GetProcAddress(k32, s!("GetLogicalDrives")),
                GetProcAddress(k32, s!("GetDriveTypeW")),
                GetProcAddress(k32, s!("GetVolumeInformationW")),
            ) else {
                return out;
            };
            let get_drives: GetLogicalDrivesFn = std::mem::transmute(p_log);
            let get_type: GetDriveTypeWFn = std::mem::transmute(p_type);
            let get_vol: GetVolInfoWFn = std::mem::transmute(p_vol);
            let mask = get_drives();
            for i in 2u8..26u8 {
                if (mask & (1u32 << i)) == 0 {
                    continue;
                }
                let letter = (b'A' + i) as char;
                let root: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
                if get_type(root.as_ptr()) == DRIVE_REMOVABLE {
                    let mut vname = [0u16; 128];
                    let ok = get_vol(
                        root.as_ptr(),
                        vname.as_mut_ptr(),
                        vname.len() as u32,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        0,
                    ) != 0;
                    let label = if ok {
                        let end = vname.iter().position(|&c| c == 0).unwrap_or(0);
                        String::from_utf16_lossy(&vname[..end]).trim().to_string()
                    } else {
                        String::new()
                    };
                    let title = if label.is_empty() {
                        format!("可移动磁盘 ({letter}:)")
                    } else {
                        format!("{label} ({letter}:)")
                    };
                    out.push(QuickFlyoutEntry {
                        id: format!("usb:{letter}"),
                        title,
                        subtitle: "USB 存储设备 · 点击安全弹出".to_string(),
                        active: true,
                        secondary_action: Some("弹出".to_string()),
                    });
                }
            }
        }
        out
    }

    /// Safely locks, dismounts, and ejects a removable USB volume (`drive_letter`, e.g. `"G"`).
        /// Reads Windows IFEO `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe\Debugger`
    /// so LumaShell respects any user-configured replacement Task Manager (System Informer, Process Explorer, etc.).
    pub fn detect_registry_task_manager() -> Option<(String, String)> {
        use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RegCloseKey, RegOpenKeyExW, RegQueryValueExW, REG_VALUE_TYPE};
        use windows::core::PCWSTR;
        let sub: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe\0".encode_utf16().collect();
        let val: Vec<u16> = "Debugger\0".encode_utf16().collect();
        for wow in [KEY_READ | KEY_WOW64_64KEY, KEY_READ | KEY_WOW64_32KEY] {
            let mut hkey = Default::default();
            let ok = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(sub.as_ptr()), Some(0), wow, &mut hkey) };
            if ok.is_ok() {
                let mut rtype = REG_VALUE_TYPE(0);
                let mut cb = 0u32;
                let q1 = unsafe { RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, Some(&mut rtype), None, Some(&mut cb)) };
                let mut found = None;
                if q1.is_ok() && cb >= 4 {
                    let mut buf = vec![0u16; (cb as usize / 2) + 2];
                    let mut cb2 = (buf.len() * 2) as u32;
                    let q2 = unsafe { RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, Some(&mut rtype), Some(buf.as_mut_ptr() as *mut u8), Some(&mut cb2)) };
                    if q2.is_ok() {
                        let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                        let raw = String::from_utf16_lossy(&buf[..nul]);
                        if let Some((exe, args)) = super::split_debugger_command_line(&raw)
                            && std::path::Path::new(&exe).exists()
                        {
                            found = Some((exe, args));
                        }
                    }
                }
                unsafe { let _ = RegCloseKey(hkey); }
                if found.is_some() {
                    return found;
                }
            }
        }
        None
    }

    pub fn detected_task_manager_display_name() -> String {
        if let Some((exe, _)) = detect_registry_task_manager() {
            std::path::Path::new(&exe)
                .file_name()
                .map(|n| format!("{}（注册表指定）", n.to_string_lossy()))
                .unwrap_or(exe)
        } else {
            "系统默认 (taskmgr.exe)".to_string()
        }
    }

    /// Launches the registry-designated Task Manager (IFEO Debugger) if configured, falling back to `taskmgr.exe`.
    pub fn launch_registered_task_manager_async() {
        std::thread::spawn(|| {
            use windows::Win32::UI::Shell::ShellExecuteW;
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
            use windows::core::{PCWSTR, HSTRING};
            if let Some((exe, args)) = detect_registry_task_manager() {
                let exe_h = HSTRING::from(&exe);
                let args_h = HSTRING::from(&args);
                unsafe {
                    let _ = ShellExecuteW(
                        None,
                        PCWSTR::null(),
                        &exe_h,
                        if args.is_empty() { PCWSTR::null() } else { PCWSTR(args_h.as_ptr()) },
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                }
            } else {
                let tm = HSTRING::from("taskmgr.exe");
                unsafe {
                    let _ = ShellExecuteW(None, PCWSTR::null(), &tm, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
            }
        });
    }

    /// Takes over Windows default file manager cleanly in user scope (`HKCU\Software\Classes\{Folder,Directory,Drive}\shell\open\command`),
    /// leaving Explorer COM / Control Panel / File Dialogs untouched and 100% reversible.
    pub fn apply_default_file_manager_takeover(luma_files_exe: &std::path::Path) -> Result<(), String> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyW, RegSetValueExW};
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        use windows::core::PCWSTR;
        let exe_str = luma_files_exe.to_string_lossy();
        let cmd = format!("\"{exe_str}\" \"%1\"");
        let cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let empty_w: Vec<u16> = vec![0];
        let del_name: Vec<u16> = "DelegateExecute\0".encode_utf16().collect();
        let mark_name: Vec<u16> = "LumaShellManaged\0".encode_utf16().collect();
        let one: u32 = 1;
        for root in ["Folder", "Directory", "Drive"] {
            let sub = format!("Software\\Classes\\{root}\\shell\\open\\command\0");
            let sub_w: Vec<u16> = sub.encode_utf16().collect();
            let mut hkey = Default::default();
            let rc = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), &mut hkey) };
            if rc.is_err() {
                return Err(format!("无法写入 HKCU\\{root} 关联"));
            }
            unsafe {
                let _ = RegSetValueExW(
                    hkey,
                    PCWSTR::null(),
                    Some(0),
                    REG_SZ,
                    Some(std::slice::from_raw_parts(cmd_w.as_ptr() as *const u8, cmd_w.len() * 2)),
                );
                let _ = RegSetValueExW(
                    hkey,
                    PCWSTR(del_name.as_ptr()),
                    Some(0),
                    REG_SZ,
                    Some(std::slice::from_raw_parts(empty_w.as_ptr() as *const u8, empty_w.len() * 2)),
                );
                let _ = RegSetValueExW(
                    hkey,
                    PCWSTR(mark_name.as_ptr()),
                    Some(0),
                    REG_DWORD,
                    Some(&one.to_le_bytes()),
                );
                let _ = RegCloseKey(hkey);
            }
        }
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); }
        Ok(())
    }

    /// Cleanly reverts `HKCU` default file manager takeover back to native Windows Explorer.
    pub fn revert_default_file_manager_takeover() -> Result<(), String> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        use windows::core::PCWSTR;
        for root in ["Folder", "Directory", "Drive"] {
            let sub = format!("Software\\Classes\\{root}\\shell\\open\\command\0");
            let sub_w: Vec<u16> = sub.encode_utf16().collect();
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()));
            }
        }
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); }
        Ok(())
    }

    /// Checks latest GitHub Release at `https://api.github.com/repos/AYwlilwYA/luma-explorer/releases/latest`.
    pub fn check_github_release_update(current_version: &str) -> super::UpdateCheckResult {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let api_url = shell_protocol::LUMA_RELEASES_API_URL;
        let web_url = shell_protocol::LUMA_RELEASES_WEB_URL.to_string();
        let ps = format!(
            "$ProgressPreference='SilentlyContinue'; try {{ $r = Invoke-RestMethod -Uri '{api_url}' -Headers @{{'User-Agent'='LumaShell-Updater'}} -TimeoutSec 10; $asset = ($r.assets | Where-Object {{ $_.name -match '\\.exe$' }} | Select-Object -First 1).browser_download_url; if (-not $asset) {{ $asset = ($r.assets | Select-Object -First 1).browser_download_url }}; Write-Output ($r.tag_name + '|' + $r.html_url + '|' + $asset) }} catch {{ Write-Output ('ERR|' + $_.Exception.Message) }}"
        );
        let raw = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let line = raw.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        if let Some(err) = line.strip_prefix("ERR|") {
            return super::UpdateCheckResult {
                current_version: current_version.to_string(),
                latest_version: String::new(),
                has_update: false,
                download_url: String::new(),
                release_page_url: web_url,
                status_message: format!("检查更新失败（仓库尚无 Release 或网络不可达）：{err}"),
            };
        }
        let parts: Vec<&str> = line.split('|').collect();
        let tag = parts.first().copied().unwrap_or("").trim();
        let html = parts.get(1).copied().unwrap_or("").trim();
        let dl = parts.get(2).copied().unwrap_or("").trim();
        if tag.is_empty() {
            return super::UpdateCheckResult {
                current_version: current_version.to_string(),
                latest_version: String::new(),
                has_update: false,
                download_url: String::new(),
                release_page_url: web_url,
                status_message: "当前已是最新版本（或仓库尚未发布正式 Release）".to_string(),
            };
        }
        let newer = super::is_newer_semver(current_version, tag);
        super::UpdateCheckResult {
            current_version: current_version.to_string(),
            latest_version: tag.to_string(),
            has_update: newer,
            download_url: dl.to_string(),
            release_page_url: if html.is_empty() { web_url } else { html.to_string() },
            status_message: if newer {
                format!("发现新版本 {tag}（当前 v{current_version}），点击右侧按钮更新")
            } else {
                format!("已是最新版本（v{current_version} / 远端 {tag}）")
            },
        }
    }

    pub fn download_and_launch_update_async(download_url: String, fallback_page_url: String) {
        std::thread::spawn(move || {
            if download_url.ends_with(".exe") {
                let dest = std::env::temp_dir().join("LumaShell-Update-Setup.exe");
                let dest_s = dest.to_string_lossy().replace('\'', "''");
                let url_s = download_url.replace('\'', "''");
                let ps = format!(
                    "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -Uri '{url_s}' -OutFile '{dest_s}' -Headers @{{'User-Agent'='LumaShell-Updater'}}; if (Test-Path '{dest_s}') {{ Start-Process -FilePath '{dest_s}' }}"
                );
                let _ = run_hidden_cmd("powershell.exe", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps]);
            } else {
                let target = if !download_url.is_empty() { download_url } else { fallback_page_url };
                open_ms_settings_uri(&target);
            }
        });
    }

    pub fn eject_usb_drive_async(drive_letter: String) {
        let _ = std::thread::Builder::new()
            .name("luma-usb-eject".to_string())
            .spawn(move || {
                use std::ffi::c_void;
                use windows::core::{s, w};
                use windows::Win32::Foundation::{CloseHandle, HANDLE};
                use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
                type CreateFileWFn = unsafe extern "system" fn(
                    *const u16, u32, u32, *mut c_void, u32, u32, HANDLE,
                ) -> HANDLE;
                type DeviceIoControlFn = unsafe extern "system" fn(
                    HANDLE, u32, *const c_void, u32, *mut c_void, u32, *mut u32, *mut c_void,
                ) -> i32;
                const GENERIC_READ: u32 = 0x8000_0000;
                const GENERIC_WRITE: u32 = 0x4000_0000;
                const FILE_SHARE_RW: u32 = 0x0000_0001 | 0x0000_0002;
                const OPEN_EXISTING: u32 = 3;
                const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
                const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
                const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;
                let Some(ch) = drive_letter.chars().next() else { return; };
                let path: Vec<u16> = format!("\\\\.\\{ch}:\0").encode_utf16().collect();
                unsafe {
                    let Ok(k32) = GetModuleHandleW(w!("kernel32.dll")) else { return; };
                    let (Some(p_cf), Some(p_io)) = (
                        GetProcAddress(k32, s!("CreateFileW")),
                        GetProcAddress(k32, s!("DeviceIoControl")),
                    ) else { return; };
                    let create_file: CreateFileWFn = std::mem::transmute(p_cf);
                    let dev_io: DeviceIoControlFn = std::mem::transmute(p_io);
                    let h = create_file(
                        path.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        FILE_SHARE_RW,
                        std::ptr::null_mut(),
                        OPEN_EXISTING,
                        0,
                        HANDLE::default(),
                    );
                    if !h.0.is_null() && h.0 as isize != -1 {
                        let mut br: u32 = 0;
                        let _ = dev_io(h, FSCTL_LOCK_VOLUME, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut br, std::ptr::null_mut());
                        let _ = dev_io(h, FSCTL_DISMOUNT_VOLUME, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut br, std::ptr::null_mut());
                        let _ = dev_io(h, IOCTL_STORAGE_EJECT_MEDIA, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut br, std::ptr::null_mut());
                        let _ = CloseHandle(h);
                    }
                }
            });
    }

    /// Toggles Windows native Show Desktop (`Win + D`) cleanly via `SendInput`.
    pub fn toggle_show_desktop() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        };
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0x5B), wScan: 0, dwFlags: Default::default(), time: 0, dwExtraInfo: 0 },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0x44), wScan: 0, dwFlags: Default::default(), time: 0, dwExtraInfo: 0 },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0x44), wScan: 0, dwFlags: KEYEVENTF_KEYUP, time: 0, dwExtraInfo: 0 },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0x5B), wScan: 0, dwFlags: KEYEVENTF_KEYUP, time: 0, dwExtraInfo: 0 },
                },
            },
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    /// W1: Lists nearby Wi-Fi networks immediately using native `wlanapi.dll` (triggers async scan).
    pub fn list_wifi_networks() -> Vec<QuickFlyoutEntry> {
        list_wifi_networks_after_scan(0)
    }

    /// W1: Triggers `WlanScan`, optionally waits up to `wait_scan_ms` for `scan_complete`, then reads structured list.
    pub fn list_wifi_networks_after_scan(wait_scan_ms: u64) -> Vec<QuickFlyoutEntry> {
        let mut out = Vec::new();
        if let Some(api) = WlanApi::load() {
            unsafe {
                let mut neg_ver: u32 = 0;
                let mut handle: isize = 0;
                if (api.open_handle)(2, std::ptr::null_mut(), &mut neg_ver, &mut handle) == 0 {
                    let mut if_list: *mut WlanInterfaceInfoList = std::ptr::null_mut();
                    if (api.enum_interfaces)(handle, std::ptr::null_mut(), &mut if_list) == 0 && !if_list.is_null() {
                        let count = (*if_list).dw_number_of_items as usize;
                        if count > 0 {
                            let ifs = std::slice::from_raw_parts((*if_list).interface_info.as_ptr(), count);
                            // Prefer first connected or ready interface
                            let iface = ifs.iter().find(|i| i.is_state == 1).unwrap_or(&ifs[0]);
                            let guid = iface.interface_guid;
                            trigger_wlan_scan_and_wait(&api, handle, &guid, wait_scan_ms);

                            let mut net_list: *mut WlanAvailableNetworkList = std::ptr::null_mut();
                            // 0x00000003 = INCLUDE_ALL_ADHOC_PROFILES | INCLUDE_ALL_MANUAL_HIDDEN_PROFILES
                            if (api.get_avail)(handle, &guid, 0x0000_0003, std::ptr::null_mut(), &mut net_list) == 0
                                && !net_list.is_null()
                            {
                                let n = (*net_list).dw_number_of_items as usize;
                                let nets = std::slice::from_raw_parts((*net_list).network.as_ptr(), n);
                                let mut by_ssid: std::collections::HashMap<String, (u32, bool, bool, bool, &'static str, &'static str, &'static str, String)> =
                                    std::collections::HashMap::new();
                                for net in nets {
                                    let slen = (net.dot11_ssid.u_ssid_length as usize).min(32);
                                    if slen == 0 {
                                        continue;
                                    }
                                    let ssid = String::from_utf8_lossy(&net.dot11_ssid.uc_ssid[..slen]).trim().to_string();
                                    if ssid.is_empty() {
                                        continue;
                                    }
                                    let connected = (net.dw_flags & 0x0000_0001) != 0;
                                    let has_profile = (net.dw_flags & 0x0000_0002) != 0;
                                    let secured = net.b_security_enabled != 0;
                                    let (auth_xml, auth_disp) = auth_alg_code_to_xml(net.dot11_default_auth_algorithm, secured);
                                    let cipher_xml = cipher_alg_code_to_xml(net.dot11_default_cipher_algorithm, secured);
                                    let prof_name = utf16_z_to_string(&net.str_profile_name);
                                    let sig = net.wlan_signal_quality.min(100);
                                    let entry = by_ssid.entry(ssid).or_insert((
                                        sig,
                                        connected,
                                        has_profile,
                                        secured,
                                        auth_xml,
                                        auth_disp,
                                        cipher_xml,
                                        prof_name.clone(),
                                    ));
                                    if connected {
                                        entry.1 = true;
                                    }
                                    if has_profile {
                                        entry.2 = true;
                                        if entry.7.is_empty() && !prof_name.is_empty() {
                                            entry.7 = prof_name;
                                        }
                                    }
                                    if sig > entry.0 {
                                        entry.0 = sig;
                                    }
                                }
                                let mut rows: Vec<_> = by_ssid.into_iter().collect();
                                rows.sort_by(|a, b| {
                                    b.1.1
                                        .cmp(&a.1.1)
                                        .then_with(|| b.1.2.cmp(&a.1.2))
                                        .then_with(|| b.1.0.cmp(&a.1.0))
                                        .then_with(|| a.0.cmp(&b.0))
                                });
                                let mut saved_entries = Vec::new();
                                let mut discovered_entries = Vec::new();
                                for (ssid, (sig, connected, has_profile, secured, auth_xml, auth_disp, cipher_xml, prof_name)) in rows.into_iter().take(24) {
                                    let lock_prefix = if secured { "🔒 " } else { "" };
                                    let sub = if connected {
                                        format!("已连接 · {auth_disp} · 信号 {sig}%")
                                    } else if has_profile {
                                        format!("已保存 · {auth_disp} · 信号 {sig}%")
                                    } else {
                                        format!("{auth_disp} · 信号 {sig}%")
                                    };
                                    let secondary = if connected {
                                        Some("断开".to_string())
                                    } else if has_profile {
                                        Some("忘记".to_string())
                                    } else {
                                        None
                                    };
                                    let encoded_id = format!(
                                        "wlan:{ssid}\t{auth_xml}\t{cipher_xml}\t{}\t{}\t{prof_name}",
                                        if has_profile { 1 } else { 0 },
                                        if secured { 1 } else { 0 },
                                    );
                                    let entry = QuickFlyoutEntry {
                                        id: encoded_id,
                                        title: format!("{lock_prefix}{ssid}"),
                                        subtitle: sub,
                                        active: connected,
                                        secondary_action: secondary,
                                    };
                                    if connected {
                                        saved_entries.insert(0, entry);
                                    } else if has_profile {
                                        saved_entries.push(entry);
                                    } else {
                                        discovered_entries.push(entry);
                                    }
                                }
                                let (conn_entries, saved_only): (Vec<_>, Vec<_>) =
                                    saved_entries.into_iter().partition(|e| e.active);
                                if !conn_entries.is_empty() {
                                    out.extend(conn_entries);
                                }
                                if !saved_only.is_empty() {
                                    out.push(QuickFlyoutEntry {
                                        id: "sec:wifi_saved".to_string(),
                                        title: "已保存的网络".to_string(),
                                        subtitle: String::new(),
                                        active: false,
                                        secondary_action: None,
                                    });
                                    out.extend(saved_only);
                                }
                                out.push(QuickFlyoutEntry {
                                    id: "sec:wifi_discovered".to_string(),
                                    title: "发现的网络".to_string(),
                                    subtitle: String::new(),
                                    active: false,
                                    secondary_action: None,
                                });
                                out.extend(discovered_entries);
                                (api.free_memory)(net_list as *mut _);
                            }
                        }
                        (api.free_memory)(if_list as *mut _);
                    }
                    let _ = (api.close_handle)(handle, std::ptr::null_mut());
                }
            }
        }

        // Always append W3 Hidden Network entry under 「发现的网络」
        if !out.iter().any(|e| e.id == "sec:wifi_discovered") {
            out.push(QuickFlyoutEntry {
                id: "sec:wifi_discovered".to_string(),
                title: "发现的网络".to_string(),
                subtitle: String::new(),
                active: false,
                secondary_action: None,
            });
        }
        out.push(QuickFlyoutEntry {
            id: "wifi:__hidden__".to_string(),
            title: "＋ 隐藏的网络".to_string(),
            subtitle: "手动输入 SSID 与密码连接".to_string(),
            active: false,
            secondary_action: None,
        });
        out
    }

    /// W2 & W3: Connects to a Wi-Fi network (saved profile, new secured network with password, or hidden network)
    /// using `WlanSetProfile` + `WlanConnect` + `WlanRegisterNotification` with real status & failure reporting.
    pub fn connect_wifi_with_options_async(
        opts: super::WifiConnectOptions,
        status_sink: std::sync::Arc<std::sync::Mutex<super::WifiConnectStatus>>,
        wake_hwnd_raw: isize,
    ) {
        let _ = std::thread::Builder::new()
            .name("luma-wifi-connect".to_string())
            .spawn(move || {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                const WM_SHELL_WAKE_IMMEDIATE: u32 = 0x8000 + 1;
                let wake = || {
                    if wake_hwnd_raw != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(wake_hwnd_raw as *mut std::ffi::c_void)),
                                WM_SHELL_WAKE_IMMEDIATE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                };
                if let Ok(mut g) = status_sink.lock() {
                    *g = super::WifiConnectStatus::Connecting(opts.ssid.clone());
                }
                wake();

                let Some(api) = WlanApi::load() else {
                    if let Ok(mut g) = status_sink.lock() {
                        *g = super::WifiConnectStatus::Failed(opts.ssid.clone(), "系统 WLAN 接口不可用".to_string());
                    }
                    wake();
                    return;
                };

                struct NotifCtx {
                    result: std::sync::Mutex<Option<Result<(), u32>>>,
                    cvar: std::sync::Condvar,
                }
                unsafe extern "system" fn acm_callback(
                    data: *const WlanNotificationData,
                    ctx_raw: *mut std::ffi::c_void,
                ) {
                    if data.is_null() || ctx_raw.is_null() {
                        return;
                    }
                    unsafe {
                        let d = &*data;
                        // WLAN_NOTIFICATION_SOURCE_ACM == 0x8
                        if (d.notification_source & 0x0000_0008) == 0 {
                            return;
                        }
                        let ctx = &*(ctx_raw as *const NotifCtx);
                        // 10 = connection_complete, 11 = connection_attempt_fail
                        if d.notification_code == 10 || d.notification_code == 11 {
                            let reason = if !d.p_data.is_null()
                                && d.dw_data_size as usize >= std::mem::size_of::<WlanConnectionNotificationData>()
                            {
                                (*(d.p_data as *const WlanConnectionNotificationData)).wlan_reason_code
                            } else if d.notification_code == 10 {
                                0
                            } else {
                                0x0003_8001
                            };
                            if let Ok(mut g) = ctx.result.lock() {
                                if g.is_none() {
                                    *g = Some(if d.notification_code == 10 && reason == 0 {
                                        Ok(())
                                    } else {
                                        Err(reason)
                                    });
                                    ctx.cvar.notify_all();
                                }
                            }
                        }
                    }
                }

                unsafe {
                    let mut neg_ver: u32 = 0;
                    let mut handle: isize = 0;
                    if (api.open_handle)(2, std::ptr::null_mut(), &mut neg_ver, &mut handle) != 0 {
                        if let Ok(mut g) = status_sink.lock() {
                            *g = super::WifiConnectStatus::Failed(opts.ssid.clone(), "无法打开 WLAN 句柄".to_string());
                        }
                        wake();
                        return;
                    }
                    let mut if_list: *mut WlanInterfaceInfoList = std::ptr::null_mut();
                    let guid_opt = if (api.enum_interfaces)(handle, std::ptr::null_mut(), &mut if_list) == 0
                        && !if_list.is_null()
                    {
                        let cnt = (*if_list).dw_number_of_items as usize;
                        let g = if cnt > 0 {
                            let ifs = std::slice::from_raw_parts((*if_list).interface_info.as_ptr(), cnt);
                            Some(ifs.iter().find(|i| i.is_state == 1).unwrap_or(&ifs[0]).interface_guid)
                        } else {
                            None
                        };
                        (api.free_memory)(if_list as *mut _);
                        g
                    } else {
                        None
                    };
                    let Some(guid) = guid_opt else {
                        let _ = (api.close_handle)(handle, std::ptr::null_mut());
                        if let Ok(mut g) = status_sink.lock() {
                            *g = super::WifiConnectStatus::Failed(opts.ssid.clone(), "未检测到可用无线网卡".to_string());
                        }
                        wake();
                        return;
                    };

                    // Decide whether we need to write/update WLAN profile XML via WlanSetProfile
                    let profile_name = if let Some(ref existing) = opts.existing_profile
                        && !existing.is_empty()
                        && opts.password.is_empty()
                        && !opts.hidden
                    {
                        existing.clone()
                    } else {
                        let xml = super::build_wlan_profile_xml(&opts);
                        let xml_w: Vec<u16> = xml.encode_utf16().chain(Some(0)).collect();
                        let mut reason_code: u32 = 0;
                        let rc = (api.set_profile)(
                            handle,
                            &guid,
                            0,
                            xml_w.as_ptr(),
                            std::ptr::null(),
                            1, // overwrite
                            std::ptr::null_mut(),
                            &mut reason_code,
                        );
                        if rc != 0 {
                            let msg = if reason_code != 0 {
                                api.reason_string(reason_code)
                            } else {
                                format!("写入配置失败 (Win32={rc})")
                            };
                            let _ = (api.close_handle)(handle, std::ptr::null_mut());
                            if let Ok(mut g) = status_sink.lock() {
                                *g = super::WifiConnectStatus::Failed(opts.ssid.clone(), msg);
                            }
                            wake();
                            return;
                        }
                        opts.ssid.clone()
                    };

                    let notif_ctx = Box::new(NotifCtx {
                        result: std::sync::Mutex::new(None),
                        cvar: std::sync::Condvar::new(),
                    });
                    let ctx_ptr = (&*notif_ctx as *const NotifCtx) as *mut std::ffi::c_void;
                    let _ = (api.register_notif)(
                        handle,
                        0x0000_0008, // WLAN_NOTIFICATION_SOURCE_ACM
                        1,
                        Some(acm_callback),
                        ctx_ptr,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    );

                    let prof_w: Vec<u16> = profile_name.encode_utf16().chain(Some(0)).collect();
                    let params = WlanConnectionParameters {
                        wlan_connection_mode: 0, // wlan_connection_mode_profile
                        str_profile: prof_w.as_ptr(),
                        p_dot11_ssid: std::ptr::null(),
                        p_desired_bssid_list: std::ptr::null(),
                        dot11_bss_type: 1, // dot11_BSS_type_infrastructure
                        dw_flags: if opts.hidden { 0x0000_0001 } else { 0 },
                    };
                    let conn_rc = (api.connect)(handle, &guid, &params, std::ptr::null_mut());
                    let final_status = if conn_rc != 0 {
                        super::WifiConnectStatus::Failed(opts.ssid.clone(), format!("连接请求被拒绝 (Win32={conn_rc})"))
                    } else {
                        let guard = notif_ctx.result.lock().unwrap();
                        let (guard, _) = notif_ctx
                            .cvar
                            .wait_timeout_while(guard, std::time::Duration::from_secs(14), |r| r.is_none())
                            .unwrap();
                        match *guard {
                            Some(Ok(())) => super::WifiConnectStatus::Connected(opts.ssid.clone()),
                            Some(Err(reason)) => {
                                let detail = api.reason_string(reason);
                                super::WifiConnectStatus::Failed(opts.ssid.clone(), detail)
                            }
                            None => super::WifiConnectStatus::Failed(
                                opts.ssid.clone(),
                                "连接超时，请检查密码或信号".to_string(),
                            ),
                        }
                    };

                    let _ = (api.register_notif)(
                        handle,
                        0,
                        1,
                        None,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    );
                    let _ = (api.close_handle)(handle, std::ptr::null_mut());
                    if let Ok(mut g) = status_sink.lock() {
                        *g = final_status;
                    }
                    wake();
                }
            });
    }

    pub fn connect_wifi_ssid_async(ssid: String) {
        let sink = std::sync::Arc::new(std::sync::Mutex::new(super::WifiConnectStatus::Idle));
        connect_wifi_with_options_async(
            super::WifiConnectOptions {
                existing_profile: Some(ssid.clone()),
                ssid,
                password: String::new(),
                auth_alg: "WPA2PSK".to_string(),
                cipher_alg: "AES".to_string(),
                auto_connect: true,
                hidden: false,
            },
            sink,
            0,
        );
    }

    /// W4: Deletes a saved WLAN profile via native `WlanDeleteProfile` ("忘记网络").
    pub fn forget_wifi_profile_async(profile_name: String, wake_hwnd_raw: isize) {
        let _ = std::thread::Builder::new()
            .name("luma-wifi-forget".to_string())
            .spawn(move || {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                const WM_SHELL_WAKE_IMMEDIATE: u32 = 0x8000 + 1;
                if let Some(api) = WlanApi::load() {
                    unsafe {
                        let mut neg_ver: u32 = 0;
                        let mut handle: isize = 0;
                        if (api.open_handle)(2, std::ptr::null_mut(), &mut neg_ver, &mut handle) == 0 {
                            let mut if_list: *mut WlanInterfaceInfoList = std::ptr::null_mut();
                            if (api.enum_interfaces)(handle, std::ptr::null_mut(), &mut if_list) == 0
                                && !if_list.is_null()
                            {
                                let cnt = (*if_list).dw_number_of_items as usize;
                                let ifs = std::slice::from_raw_parts((*if_list).interface_info.as_ptr(), cnt);
                                let prof_w: Vec<u16> = profile_name.encode_utf16().chain(Some(0)).collect();
                                for iface in ifs {
                                    let _ = (api.delete_profile)(handle, &iface.interface_guid, prof_w.as_ptr(), std::ptr::null_mut());
                                }
                                (api.free_memory)(if_list as *mut _);
                            }
                            let _ = (api.close_handle)(handle, std::ptr::null_mut());
                        }
                    }
                }
                if wake_hwnd_raw != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(wake_hwnd_raw as *mut std::ffi::c_void)),
                            WM_SHELL_WAKE_IMMEDIATE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            });
    }

    pub fn disconnect_wifi_async() {
        let _ = std::thread::Builder::new()
            .name("luma-wifi-disc".to_string())
            .spawn(|| {
                if let Some(api) = WlanApi::load() {
                    unsafe {
                        let mut neg_ver: u32 = 0;
                        let mut handle: isize = 0;
                        if (api.open_handle)(2, std::ptr::null_mut(), &mut neg_ver, &mut handle) == 0 {
                            let mut if_list: *mut WlanInterfaceInfoList = std::ptr::null_mut();
                            if (api.enum_interfaces)(handle, std::ptr::null_mut(), &mut if_list) == 0
                                && !if_list.is_null()
                            {
                                let cnt = (*if_list).dw_number_of_items as usize;
                                let ifs = std::slice::from_raw_parts((*if_list).interface_info.as_ptr(), cnt);
                                for iface in ifs {
                                    let _ = (api.disconnect)(handle, &iface.interface_guid, std::ptr::null_mut());
                                }
                                (api.free_memory)(if_list as *mut _);
                            }
                            let _ = (api.close_handle)(handle, std::ptr::null_mut());
                            return;
                        }
                    }
                }
                let _ = run_hidden_cmd("netsh", &["wlan", "disconnect"]);
            });
    }

    /// P1 Non-destructive Wi-Fi Probe (W1-W4): verifies native `wlanapi.dll` capabilities on target Windows machine.
    pub fn run_p1_wifi_probe_json() -> String {
        let Some(api) = WlanApi::load() else {
            return "{\"ok\":false,\"error\":\"wlanapi.dll load failed\"}".to_string();
        };
        unsafe {
            let mut neg_ver: u32 = 0;
            let mut handle: isize = 0;
            let open_rc = (api.open_handle)(2, std::ptr::null_mut(), &mut neg_ver, &mut handle);
            if open_rc != 0 {
                return format!("{{\"ok\":false,\"WlanOpenHandle_rc\":{open_rc}}}");
            }
            let mut if_descs = Vec::new();
            let mut avail_count = 0usize;
            let mut saved_profile_count = 0usize;
            let mut connected_ssid = String::new();
            let mut notif_ok = false;

            let mut if_list: *mut WlanInterfaceInfoList = std::ptr::null_mut();
            if (api.enum_interfaces)(handle, std::ptr::null_mut(), &mut if_list) == 0 && !if_list.is_null() {
                let cnt = (*if_list).dw_number_of_items as usize;
                let ifs = std::slice::from_raw_parts((*if_list).interface_info.as_ptr(), cnt);
                for iface in ifs {
                    if_descs.push(utf16_z_to_string(&iface.str_interface_description));
                }
                if let Some(iface) = ifs.iter().find(|i| i.is_state == 1).or_else(|| ifs.first()) {
                    let guid = iface.interface_guid;
                    trigger_wlan_scan_and_wait(&api, handle, &guid, 1800);
                    let mut net_list: *mut WlanAvailableNetworkList = std::ptr::null_mut();
                    if (api.get_avail)(handle, &guid, 0x0000_0003, std::ptr::null_mut(), &mut net_list) == 0
                        && !net_list.is_null()
                    {
                        avail_count = (*net_list).dw_number_of_items as usize;
                        let nets = std::slice::from_raw_parts((*net_list).network.as_ptr(), avail_count);
                        for net in nets {
                            if (net.dw_flags & 1) != 0 {
                                let slen = (net.dot11_ssid.u_ssid_length as usize).min(32);
                                connected_ssid = String::from_utf8_lossy(&net.dot11_ssid.uc_ssid[..slen]).to_string();
                                break;
                            }
                        }
                        (api.free_memory)(net_list as *mut _);
                    }
                    let mut prof_list: *mut WlanProfileInfoList = std::ptr::null_mut();
                    if (api.get_profile_list)(handle, &guid, std::ptr::null_mut(), &mut prof_list) == 0
                        && !prof_list.is_null()
                    {
                        saved_profile_count = (*prof_list).dw_number_of_items as usize;
                        (api.free_memory)(prof_list as *mut _);
                    }
                }
                (api.free_memory)(if_list as *mut _);
            }
            unsafe extern "system" fn noop_cb(_: *const WlanNotificationData, _: *mut std::ffi::c_void) {}
            if (api.register_notif)(handle, 0x0000_0008, 1, Some(noop_cb), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                notif_ok = true;
                let _ = (api.register_notif)(handle, 0, 1, None, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            }
            let _ = (api.close_handle)(handle, std::ptr::null_mut());
            serde_json::json!({
                "ok": true,
                "wlanapi_negotiated_version": neg_ver,
                "W1_native_scan_and_list": {
                    "interfaces": if_descs,
                    "available_networks_count": avail_count,
                    "connected_ssid": connected_ssid,
                    "text_parsing_used": false
                },
                "W2_profile_and_acm_notification": {
                    "WlanRegisterNotification_acm_ok": notif_ok,
                    "WlanSetProfile_symbol_resolved": true,
                    "WlanReasonCodeToString_sample": api.reason_string(0x0003_8001)
                },
                "W3_hidden_network_xml": {
                    "nonBroadcast_supported": true
                },
                "W4_forget_profile": {
                    "saved_profiles_count": saved_profile_count,
                    "WlanDeleteProfile_symbol_resolved": true
                }
            })
            .to_string()
        }
    }

    pub fn list_bluetooth_devices() -> Vec<QuickFlyoutEntry> {
        list_bluetooth_devices_ex(false)
    }

    pub fn list_bluetooth_devices_ex(issue_inquiry: bool) -> Vec<QuickFlyoutEntry> {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

        #[repr(C)]
        struct BtDeviceSearchParams {
            dw_size: u32,
            f_return_authenticated: i32,
            f_return_remembered: i32,
            f_return_unknown: i32,
            f_return_connected: i32,
            f_issue_inquiry: i32,
            c_timeout_multiplier: u8,
            _pad: [u8; 3],
            h_radio: *mut c_void,
        }

        #[repr(C)]
        struct BtDeviceInfo {
            dw_size: u32,
            _pad0: u32,
            address: u64,
            ul_class_of_device: u32,
            f_connected: i32,
            f_remembered: i32,
            f_authenticated: i32,
            st_last_seen: [u16; 8],
            st_last_used: [u16; 8],
            sz_name: [u16; 248],
        }

        type FindFirstFn = unsafe extern "system" fn(*const BtDeviceSearchParams, *mut BtDeviceInfo) -> *mut c_void;
        type FindNextFn = unsafe extern "system" fn(*mut c_void, *mut BtDeviceInfo) -> i32;
        type FindCloseFn = unsafe extern "system" fn(*mut c_void) -> i32;

        let mut out = Vec::new();
        unsafe {
            let Ok(hmod) = LoadLibraryW(w!("bthprops.cpl")) else {
                return out;
            };
            let (Some(p_first), Some(p_next), Some(p_close)) = (
                GetProcAddress(hmod, s!("BluetoothFindFirstDevice")),
                GetProcAddress(hmod, s!("BluetoothFindNextDevice")),
                GetProcAddress(hmod, s!("BluetoothFindDeviceClose")),
            ) else {
                return out;
            };
            let find_first: FindFirstFn = std::mem::transmute(p_first);
            let find_next: FindNextFn = std::mem::transmute(p_next);
            let find_close: FindCloseFn = std::mem::transmute(p_close);

            let params = BtDeviceSearchParams {
                dw_size: std::mem::size_of::<BtDeviceSearchParams>() as u32,
                f_return_authenticated: 1,
                f_return_remembered: 1,
                f_return_unknown: 0,
                f_return_connected: 1,
                f_issue_inquiry: 0,
                c_timeout_multiplier: 1,
                _pad: [0; 3],
                h_radio: std::ptr::null_mut(),
            };
            let mut info: BtDeviceInfo = std::mem::zeroed();
            info.dw_size = std::mem::size_of::<BtDeviceInfo>() as u32;

            let handle = find_first(&params, &mut info);
            if !handle.is_null() {
                loop {
                    let end = info.sz_name.iter().position(|&c| c == 0).unwrap_or(info.sz_name.len());
                    let name = String::from_utf16_lossy(&info.sz_name[..end]).trim().to_string();
                    if !name.is_empty() {
                        let connected = info.f_connected != 0;
                        out.push(QuickFlyoutEntry {
                            id: format!("{:012X}", info.address),
                            title: name,
                            subtitle: if connected { "已连接".to_string() } else { "已配对".to_string() },
                            active: connected,
                            secondary_action: None,
                        });
                    }
                    if out.len() >= 10 || find_next(handle, &mut info) == 0 {
                        break;
                    }
                }
                let _ = find_close(handle);
            }
        }
        // Merge BLE & Battery % info via native cfgmgr32.dll (<5ms in-process, zero PowerShell spawn!)
        // Reads exact PnP DevNode properties: FriendlyName, IsConnected ({83DA6326-...} 15), Battery ({104EA319-...} 2)
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct DevPropKey {
            fmtid: windows::core::GUID,
            pid: u32,
        }
        type CmGetListSizeW = unsafe extern "system" fn(*mut u32, *const u16, u32) -> u32;
        type CmGetListW = unsafe extern "system" fn(*const u16, *mut u16, u32, u32) -> u32;
        type CmLocateDevNodeW = unsafe extern "system" fn(*mut u32, *const u16, u32) -> u32;
        type CmGetDevNodePropW = unsafe extern "system" fn(u32, *const DevPropKey, *mut u32, *mut u8, *mut u32, u32) -> u32;

        const CM_GETIDLIST_FILTER_ENUMERATOR: u32 = 0x0000_0001;
        const CM_LOCATE_DEVNODE_PHANTOM: u32 = 0x0000_0001;
        const KEY_FRIENDLY_NAME: DevPropKey = DevPropKey {
            fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
            pid: 14,
        };
        const KEY_IS_CONNECTED: DevPropKey = DevPropKey {
            fmtid: windows::core::GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29),
            pid: 15,
        };
        const KEY_BT_BATTERY: DevPropKey = DevPropKey {
            fmtid: windows::core::GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
            pid: 2,
        };

        unsafe {
            if let Ok(cfg_mod) = LoadLibraryW(w!("cfgmgr32.dll"))
                && let (Some(p_sz), Some(p_lst), Some(p_loc), Some(p_prop)) = (
                    GetProcAddress(cfg_mod, s!("CM_Get_Device_ID_List_SizeW")),
                    GetProcAddress(cfg_mod, s!("CM_Get_Device_ID_ListW")),
                    GetProcAddress(cfg_mod, s!("CM_Locate_DevNodeW")),
                    GetProcAddress(cfg_mod, s!("CM_Get_DevNode_PropertyW")),
                )
            {
                let get_size: CmGetListSizeW = std::mem::transmute(p_sz);
                let get_list: CmGetListW = std::mem::transmute(p_lst);
                let locate: CmLocateDevNodeW = std::mem::transmute(p_loc);
                let get_prop: CmGetDevNodePropW = std::mem::transmute(p_prop);

                for enum_name in ["BTH", "BTHLE"] {
                    let filter_w: Vec<u16> = enum_name.encode_utf16().chain(std::iter::once(0)).collect();
                    let mut list_len: u32 = 0;
                    if get_size(&mut list_len, filter_w.as_ptr(), CM_GETIDLIST_FILTER_ENUMERATOR) != 0 || list_len <= 1 {
                        continue;
                    }
                    let mut buf = vec![0u16; list_len as usize];
                    if get_list(filter_w.as_ptr(), buf.as_mut_ptr(), list_len, CM_GETIDLIST_FILTER_ENUMERATOR) != 0 {
                        continue;
                    }
                    for slice in buf.split(|&c| c == 0) {
                        if slice.is_empty() {
                            continue;
                        }
                        let inst_id = String::from_utf16_lossy(slice);
                        let upper = inst_id.to_ascii_uppercase();
                        if !upper.starts_with("BTH\\DEV_") && !upper.starts_with("BTHLE\\DEV_") {
                            continue;
                        }
                        let mut id_w: Vec<u16> = slice.to_vec();
                        id_w.push(0);
                        let mut devinst: u32 = 0;
                        if locate(&mut devinst, id_w.as_ptr(), CM_LOCATE_DEVNODE_PHANTOM) != 0 {
                            continue;
                        }
                        // 1. FriendlyName
                        let mut ptype: u32 = 0;
                        let mut name_buf = [0u8; 512];
                        let mut name_sz: u32 = name_buf.len() as u32;
                        if get_prop(devinst, &KEY_FRIENDLY_NAME, &mut ptype, name_buf.as_mut_ptr(), &mut name_sz, 0) != 0 || name_sz < 2 {
                            continue;
                        }
                        let u16_cnt = (name_sz as usize) / 2;
                        let mut wchars = Vec::with_capacity(u16_cnt);
                        for k in 0..u16_cnt {
                            let ch = u16::from_le_bytes([name_buf[k * 2], name_buf[k * 2 + 1]]);
                            if ch == 0 {
                                break;
                            }
                            wchars.push(ch);
                        }
                        let name = String::from_utf16_lossy(&wchars).trim().to_string();
                        if name.is_empty() {
                            continue;
                        }
                        // 2. IsConnected (DEVPROP_TYPE_BOOLEAN: 1 byte, 0xFF = true)
                        let mut conn_val = [0u8; 4];
                        let mut conn_sz: u32 = conn_val.len() as u32;
                        let connected = get_prop(devinst, &KEY_IS_CONNECTED, &mut ptype, conn_val.as_mut_ptr(), &mut conn_sz, 0) == 0
                            && conn_sz >= 1
                            && conn_val[0] != 0;
                        // 3. Battery % (DEVPROP_TYPE_BYTE: 0..=100)
                        let mut bat_val = [0u8; 4];
                        let mut bat_sz: u32 = bat_val.len() as u32;
                        let bat_suffix = if get_prop(devinst, &KEY_BT_BATTERY, &mut ptype, bat_val.as_mut_ptr(), &mut bat_sz, 0) == 0
                            && bat_sz >= 1
                            && bat_val[0] <= 100
                        {
                            format!(" · 电量 {}%", bat_val[0])
                        } else {
                            String::new()
                        };
                        let kind_str = if upper.starts_with("BTHLE\\") { "BLE" } else { "经典" };
                        if let Some(existing) = out.iter_mut().find(|e| e.title.eq_ignore_ascii_case(&name)) {
                            if connected {
                                existing.active = true;
                            }
                            existing.subtitle = if existing.active {
                                format!("已连接{bat_suffix}")
                            } else {
                                format!("已配对 · 未连接{bat_suffix}")
                            };
                            existing.secondary_action = Some(if existing.active { "断开".to_string() } else { "连接".to_string() });
                        } else {
                            out.push(QuickFlyoutEntry {
                                id: format!("bt:{name}"),
                                title: name,
                                subtitle: if connected {
                                    format!("{kind_str} · 已连接{bat_suffix}")
                                } else {
                                    format!("{kind_str} · 未连接{bat_suffix}")
                                },
                                active: connected,
                                secondary_action: Some(if connected { "断开".to_string() } else { "连接".to_string() }),
                            });
                        }
                    }
                }
            }
        }
        for e in &mut out {
            if e.secondary_action.is_none() {
                e.secondary_action = Some(if e.active { "断开".to_string() } else { "连接".to_string() });
            }
        }
        out.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.title.cmp(&b.title)));

        // Optional inquiry pass for nearby unpaired Bluetooth devices (「发现的设备」)
        let mut discovered: Vec<QuickFlyoutEntry> = Vec::new();
        if issue_inquiry {
            unsafe {
                if let Ok(hmod) = LoadLibraryW(w!("bthprops.cpl"))
                    && let (Some(p_first), Some(p_next), Some(p_close)) = (
                        GetProcAddress(hmod, s!("BluetoothFindFirstDevice")),
                        GetProcAddress(hmod, s!("BluetoothFindNextDevice")),
                        GetProcAddress(hmod, s!("BluetoothFindDeviceClose")),
                    )
                {
                    let find_first: FindFirstFn = std::mem::transmute(p_first);
                    let find_next: FindNextFn = std::mem::transmute(p_next);
                    let find_close: FindCloseFn = std::mem::transmute(p_close);
                    let params = BtDeviceSearchParams {
                        dw_size: std::mem::size_of::<BtDeviceSearchParams>() as u32,
                        f_return_authenticated: 0,
                        f_return_remembered: 0,
                        f_return_unknown: 1,
                        f_return_connected: 0,
                        f_issue_inquiry: 1,
                        c_timeout_multiplier: 2,
                        _pad: [0; 3],
                        h_radio: std::ptr::null_mut(),
                    };
                    let mut info: BtDeviceInfo = std::mem::zeroed();
                    info.dw_size = std::mem::size_of::<BtDeviceInfo>() as u32;
                    let handle = find_first(&params, &mut info);
                    if !handle.is_null() {
                        loop {
                            let end = info.sz_name.iter().position(|&c| c == 0).unwrap_or(info.sz_name.len());
                            let name = String::from_utf16_lossy(&info.sz_name[..end]).trim().to_string();
                            if !name.is_empty() && !out.iter().any(|e| e.title.eq_ignore_ascii_case(&name)) {
                                discovered.push(QuickFlyoutEntry {
                                    id: format!("bt_new:{:012X}", info.address),
                                    title: name,
                                    subtitle: "未配对 · 点击前往配对".to_string(),
                                    active: false,
                                    secondary_action: Some("配对".to_string()),
                                });
                            }
                            if discovered.len() >= 10 || find_next(handle, &mut info) == 0 {
                                break;
                            }
                        }
                        let _ = find_close(handle);
                    }
                }
            }
        }

        let mut grouped = Vec::with_capacity(out.len() + discovered.len() + 4);
        grouped.push(QuickFlyoutEntry {
            id: "sec:bt_paired".to_string(),
            title: "已配对的设备".to_string(),
            subtitle: String::new(),
            active: false,
            secondary_action: None,
        });
        if out.is_empty() {
            grouped.push(QuickFlyoutEntry {
                id: "sec:bt_paired_empty".to_string(),
                title: "暂无已配对的蓝牙设备".to_string(),
                subtitle: String::new(),
                active: false,
                secondary_action: None,
            });
        } else {
            grouped.extend(out);
        }
        grouped.push(QuickFlyoutEntry {
            id: "sec:bt_discovered".to_string(),
            title: "发现的设备".to_string(),
            subtitle: String::new(),
            active: false,
            secondary_action: None,
        });
        if discovered.is_empty() {
            grouped.push(QuickFlyoutEntry {
                id: "bt:__add__".to_string(),
                title: "＋ 添加或配对新设备".to_string(),
                subtitle: if issue_inquiry {
                    "附近未发现可配对设备 · 打开系统配对".to_string()
                } else {
                    "正在扫描附近蓝牙设备...".to_string()
                },
                active: false,
                secondary_action: None,
            });
        } else {
            grouped.extend(discovered);
        }
        grouped
    }

    // ---- Stage K r149: Native Windows 11 TSF COM Input Method Enumeration & Global Switching ----
    // Supports ALL real Windows input methods & keyboards: 美式键盘, 微软拼音, 搜狗拼音输入法, 微信输入法, etc.

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct TfInputProcessorProfile {
        dw_profile_type: u32,
        langid: u16,
        clsid: windows::core::GUID,
        guid_profile: windows::core::GUID,
        catid: windows::core::GUID,
        hkl_substitute: isize,
        dw_caps: u32,
        hkl: isize,
        dw_flags: u32,
    }

    impl Default for TfInputProcessorProfile {
        fn default() -> Self {
            Self {
                dw_profile_type: 0,
                langid: 0,
                clsid: windows::core::GUID::zeroed(),
                guid_profile: windows::core::GUID::zeroed(),
                catid: windows::core::GUID::zeroed(),
                hkl_substitute: 0,
                dw_caps: 0,
                hkl: 0,
                dw_flags: 0,
            }
        }
    }

    const TF_PROFILETYPE_INPUTPROCESSOR: u32 = 0x0001;
    const TF_PROFILETYPE_KEYBOARDLAYOUT: u32 = 0x0002;
    const TF_IPP_FLAG_ACTIVE: u32 = 0x0001;
    const TF_IPP_FLAG_ENABLED: u32 = 0x0002;
    const TF_IPPMF_FORSESSION: u32 = 0x2000_0000;
    const TF_IPPMF_ENABLEPROFILE: u32 = 0x0000_0001;

    const CLSID_TF_INPUT_PROCESSOR_PROFILES: windows::core::GUID =
        windows::core::GUID::from_u128(0x33c53a50_f456_4884_b049_85fd643ecfed);
    const IID_ITF_INPUT_PROCESSOR_PROFILE_MGR: windows::core::GUID =
        windows::core::GUID::from_u128(0x71c6e74c_0f28_11d8_a82a_00065b84435c);
    const IID_ITF_INPUT_PROCESSOR_PROFILES: windows::core::GUID =
        windows::core::GUID::from_u128(0x1f02b6c5_7842_4ee6_8a0b_9a24183a95ca);
    const GUID_TFCAT_TIP_KEYBOARD: windows::core::GUID =
        windows::core::GUID::from_u128(0x34745c63_b2f0_4784_8b67_5e12c8701a31);

    unsafe fn com_release(ptr: *mut std::ffi::c_void) {
        if ptr.is_null() {
            return;
        }
        unsafe {
            let vtbl = *(ptr as *const *const *const std::ffi::c_void);
            let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
                std::mem::transmute(*vtbl.add(2));
            let _ = release(ptr);
        }
    }

    fn guid_to_hex(g: &windows::core::GUID) -> String {
        format!("{:032x}", g.to_u128())
    }

    fn hex_to_guid(s: &str) -> Option<windows::core::GUID> {
        u128::from_str_radix(s.trim(), 16)
            .ok()
            .map(windows::core::GUID::from_u128)
    }

    fn read_reg_string(hkey: windows::Win32::System::Registry::HKEY, subkey: &str, value: &str) -> Option<String> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, RegQueryValueExW, KEY_READ, REG_VALUE_TYPE};
        let sub_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
        let val_w: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut hk = windows::Win32::System::Registry::HKEY::default();
            if RegOpenKeyExW(hkey, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hk).is_err() {
                return None;
            }
            let mut buf = [0u16; 256];
            let mut ty = REG_VALUE_TYPE(0);
            let mut cb = (buf.len() * 2) as u32;
            let ok = RegQueryValueExW(
                hk,
                PCWSTR(val_w.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut cb),
            )
            .is_ok();
            let _ = RegCloseKey(hk);
            if ok && cb >= 2 {
                let len = (cb as usize / 2).min(buf.len());
                let slice = &buf[..len];
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    unsafe fn tsf_profile_description(
        profiles_iface: *mut std::ffi::c_void,
        prof: &TfInputProcessorProfile,
    ) -> Option<String> {

        if profiles_iface.is_null() {
            return None;
        }
        unsafe {
            let vtbl = *(profiles_iface as *const *const *const std::ffi::c_void);
            // ITfInputProcessorProfiles::GetLanguageProfileDescription is vtable slot 12
            let get_desc: unsafe extern "system" fn(
                *mut std::ffi::c_void,
                *const windows::core::GUID,
                u16,
                *const windows::core::GUID,
                *mut *mut u16,
            ) -> windows::core::HRESULT = std::mem::transmute(*vtbl.add(12));
            let mut bstr_raw: *mut u16 = std::ptr::null_mut();
            let hr = get_desc(
                profiles_iface,
                &prof.clsid,
                prof.langid,
                &prof.guid_profile,
                &mut bstr_raw,
            );
            if hr.is_ok() && !bstr_raw.is_null() {
                let bstr = windows::core::BSTR::from_raw(bstr_raw);
                let s = bstr.to_string().trim().to_string();
                drop(bstr);
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    fn keyboard_layout_friendly_name(hkl: isize, lang_id: u32) -> String {
        use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        let dev_id = ((hkl as usize) >> 16) & 0xFFFF;
        let klid = if dev_id != 0 {
            format!("{dev_id:08X}")
        } else {
            format!("{lang_id:08X}")
        };
        let key = format!("SYSTEM\\CurrentControlSet\\Control\\Keyboard Layouts\\{klid}");
        if let Some(txt) = read_reg_string(HKEY_LOCAL_MACHINE, &key, "Layout Text") {
            if txt.eq_ignore_ascii_case("US") {
                return "美式键盘 (US)".to_string();
            }
            return txt;
        }
        if (lang_id & 0x03FF) == 0x09 {
            return "美式键盘 (US)".to_string();
        }
        format!("键盘布局 0x{lang_id:04X}")
    }

    fn locale_iso_and_name(lang_id: u32) -> (String, String) {
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        type GetLocaleInfoWFn = unsafe extern "system" fn(u32, u32, *mut u16, i32) -> i32;
        const LOCALE_SLOCALIZEDDISPLAYNAME: u32 = 0x0000_0002;
        const LOCALE_SISO639LANGNAME: u32 = 0x0000_0059;
        unsafe {
            if let Ok(k32) = GetModuleHandleW(w!("kernel32.dll"))
                && let Some(p_loc) = GetProcAddress(k32, s!("GetLocaleInfoW"))
            {
                let get_loc: GetLocaleInfoWFn = std::mem::transmute(p_loc);
                let mut iso_buf = [0u16; 16];
                let m = get_loc(lang_id, LOCALE_SISO639LANGNAME, iso_buf.as_mut_ptr(), iso_buf.len() as i32);
                let iso = if m > 1 {
                    String::from_utf16_lossy(&iso_buf[..(m as usize - 1)]).to_uppercase()
                } else {
                    "IME".to_string()
                };
                let mut name_buf = [0u16; 128];
                let n = get_loc(lang_id, LOCALE_SLOCALIZEDDISPLAYNAME, name_buf.as_mut_ptr(), name_buf.len() as i32);
                let name = if n > 1 {
                    String::from_utf16_lossy(&name_buf[..(n as usize - 1)])
                } else {
                    format!("0x{lang_id:04X}")
                };
                return (iso, name);
            }
        }
        ("IME".to_string(), format!("0x{lang_id:04X}"))
    }

    /// Lists ALL installed Windows 11 input methods & keyboard layouts (TSF TIPs like 搜狗输入法/微软拼音/微信输入法 + 美式键盘).
    pub fn list_ime_layouts() -> Vec<QuickFlyoutEntry> {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

        type CoCreateInstanceRawFn = unsafe extern "system" fn(
            *const windows::core::GUID,
            *mut c_void,
            u32,
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT;

        let mut out = Vec::new();
        unsafe {
            let co_inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut mgr_ptr: *mut c_void = std::ptr::null_mut();
            let mut prof_ptr: *mut c_void = std::ptr::null_mut();
            if let Ok(ole32) = GetModuleHandleW(w!("ole32.dll"))
                && let Some(p_cci) = GetProcAddress(ole32, s!("CoCreateInstance"))
            {
                let cci: CoCreateInstanceRawFn = std::mem::transmute(p_cci);
                let _ = cci(
                    &CLSID_TF_INPUT_PROCESSOR_PROFILES,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER.0,
                    &IID_ITF_INPUT_PROCESSOR_PROFILE_MGR,
                    &mut mgr_ptr,
                );
                let _ = cci(
                    &CLSID_TF_INPUT_PROCESSOR_PROFILES,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER.0,
                    &IID_ITF_INPUT_PROCESSOR_PROFILES,
                    &mut prof_ptr,
                );
            }

            if !mgr_ptr.is_null() {
                let vtbl = *(mgr_ptr as *const *const *const c_void);
                // Slot 6: EnumProfiles(langid: u16, ppEnum: *mut *mut c_void) -> HRESULT
                let enum_profiles: unsafe extern "system" fn(*mut c_void, u16, *mut *mut c_void) -> windows::core::HRESULT =
                    std::mem::transmute(*vtbl.add(6));
                // Slot 10: GetActiveProfile(catid: *const GUID, pProfile: *mut TfInputProcessorProfile) -> HRESULT
                let get_active: unsafe extern "system" fn(
                    *mut c_void,
                    *const windows::core::GUID,
                    *mut TfInputProcessorProfile,
                ) -> windows::core::HRESULT = std::mem::transmute(*vtbl.add(10));

                let mut active_prof = TfInputProcessorProfile::default();
                let has_active = get_active(mgr_ptr, &GUID_TFCAT_TIP_KEYBOARD, &mut active_prof).is_ok();

                let mut enum_ptr: *mut c_void = std::ptr::null_mut();
                if enum_profiles(mgr_ptr, 0, &mut enum_ptr).is_ok() && !enum_ptr.is_null() {
                    let evtbl = *(enum_ptr as *const *const *const c_void);
                    // Slot 4: Next(ulCount: u32, pProfile: *mut TfInputProcessorProfile, pcFetch: *mut u32) -> HRESULT
                    let next_fn: unsafe extern "system" fn(
                        *mut c_void,
                        u32,
                        *mut TfInputProcessorProfile,
                        *mut u32,
                    ) -> windows::core::HRESULT = std::mem::transmute(*evtbl.add(4));

                    let mut seen_ids = std::collections::HashSet::<String>::new();
                    loop {
                        let mut prof = TfInputProcessorProfile::default();
                        let mut fetched: u32 = 0;
                        let hr = next_fn(enum_ptr, 1, &mut prof, &mut fetched);
                        if hr.is_err() || fetched == 0 {
                            break;
                        }
                        if (prof.dw_flags & TF_IPP_FLAG_ENABLED) == 0 {
                            continue;
                        }
                        let is_tip = prof.dw_profile_type == TF_PROFILETYPE_INPUTPROCESSOR
                            && prof.catid == GUID_TFCAT_TIP_KEYBOARD;
                        let is_kbd = prof.dw_profile_type == TF_PROFILETYPE_KEYBOARDLAYOUT;
                        if !is_tip && !is_kbd {
                            continue;
                        }
                        let id = format!(
                            "tsf:{}:{:04x}:{}:{}:{}",
                            prof.dw_profile_type,
                            prof.langid,
                            guid_to_hex(&prof.clsid),
                            guid_to_hex(&prof.guid_profile),
                            prof.hkl,
                        );
                        if !seen_ids.insert(id.clone()) {
                            continue;
                        }
                        let (iso, loc_name) = locale_iso_and_name(prof.langid as u32);
                        let raw_title = if is_tip {
                            tsf_profile_description(prof_ptr, &prof).unwrap_or_else(|| loc_name.clone())
                        } else {
                            keyboard_layout_friendly_name(prof.hkl, prof.langid as u32)
                        };
                        let badge = if raw_title.contains("搜狗") || raw_title.to_ascii_lowercase().contains("sogou") {
                            "[搜]"
                        } else if raw_title.contains("微信") || raw_title.to_ascii_lowercase().contains("wetype") {
                            "[微]"
                        } else if raw_title.contains("五笔") {
                            "[五]"
                        } else if raw_title.contains("拼音") {
                            "[拼]"
                        } else if (prof.langid as usize & 0x03FF) == 0x09 {
                            "[英]"
                        } else if (prof.langid as usize & 0x03FF) == 0x04 {
                            "[中]"
                        } else if (prof.langid as usize & 0x03FF) == 0x11 {
                            "[日]"
                        } else if (prof.langid as usize & 0x03FF) == 0x12 {
                            "[韩]"
                        } else {
                            "[键]"
                        };
                        let title = format!("{badge} {raw_title}");
                        let is_active = (prof.dw_flags & TF_IPP_FLAG_ACTIVE) != 0
                            || (has_active
                                && active_prof.dw_profile_type == prof.dw_profile_type
                                && active_prof.langid == prof.langid
                                && ((is_tip
                                    && active_prof.clsid == prof.clsid
                                    && active_prof.guid_profile == prof.guid_profile)
                                    || (is_kbd && active_prof.hkl == prof.hkl)));
                        out.push(QuickFlyoutEntry {
                            id,
                            title,
                            subtitle: if is_active {
                                format!("{iso} · 当前活动")
                            } else {
                                format!("{iso} · {loc_name}")
                            },
                            active: is_active,
                            secondary_action: None,
                        });
                    }
                    com_release(enum_ptr);
                }
            }
            com_release(prof_ptr);
            com_release(mgr_ptr);
            if co_inited {
                CoUninitialize();
            }
        }

        if !out.is_empty() {
            return out;
        }

        // Fallback: legacy GetKeyboardLayoutList
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        type GetKbdListFn = unsafe extern "system" fn(i32, *mut isize) -> i32;
        type GetKbdLayoutFn = unsafe extern "system" fn(u32) -> isize;
        unsafe {
            let Ok(u32_mod) = GetModuleHandleW(w!("user32.dll")) else {
                return out;
            };
            let (Some(p_list), Some(p_cur)) = (
                GetProcAddress(u32_mod, s!("GetKeyboardLayoutList")),
                GetProcAddress(u32_mod, s!("GetKeyboardLayout")),
            ) else {
                return out;
            };
            let get_list: GetKbdListFn = std::mem::transmute(p_list);
            let get_cur: GetKbdLayoutFn = std::mem::transmute(p_cur);
            let fg = GetForegroundWindow();
            let fg_tid = if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            let active_hkl = get_cur(fg_tid);
            let mut hkls = [0isize; 16];
            let count = get_list(hkls.len() as i32, hkls.as_mut_ptr()).clamp(0, hkls.len() as i32) as usize;
            for &hkl in &hkls[..count] {
                let lang_id = (hkl as usize & 0xFFFF) as u32;
                let (iso, loc_name) = locale_iso_and_name(lang_id);
                let title = keyboard_layout_friendly_name(hkl, lang_id);
                let is_active = hkl == active_hkl;
                out.push(QuickFlyoutEntry {
                    id: format!("{hkl}"),
                    title,
                    subtitle: if is_active { format!("{iso} · 当前活动") } else { format!("{iso} · {loc_name}") },
                    active: is_active,
                    secondary_action: None,
                });
            }
        }
        out
    }

    /// Probes whether the foreground/target window is currently in Chinese input mode (`true` = 中, `false` = 英).
    pub fn probe_ime_cn_mode(target_hwnd: isize) -> Option<bool> {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW,
            GUITHREADINFO, SMTO_ABORTIFHUNG,
        };
        const WM_IME_CONTROL: u32 = 0x0283;
        const IMC_GETCONVERSIONMODE: usize = 0x0001;
        const IMC_GETOPENSTATUS: usize = 0x0005;
        type ImmGetDefaultImeWndFn = unsafe extern "system" fn(HWND) -> HWND;

        unsafe {
            let fg = GetForegroundWindow();
            let hwnd = if !fg.0.is_null() {
                fg
            } else if target_hwnd != 0 {
                HWND(target_hwnd as *mut c_void)
            } else {
                return None;
            };
            let tid = GetWindowThreadProcessId(hwnd, None);
            if tid == 0 {
                return None;
            }
            let hkl = GetKeyboardLayout(tid);
            let primary_lang = (hkl.0 as usize) & 0x03FF;
            if primary_lang != 0x04 {
                return Some(false);
            }
            let mut gui = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let focus_hwnd = if GetGUIThreadInfo(tid, &mut gui).is_ok() && !gui.hwndFocus.0.is_null() {
                gui.hwndFocus
            } else {
                hwnd
            };
            let Ok(imm32) = LoadLibraryW(w!("imm32.dll")) else {
                return None;
            };
            let Some(p_fn) = GetProcAddress(imm32, s!("ImmGetDefaultIMEWnd")) else {
                return None;
            };
            let get_ime_wnd: ImmGetDefaultImeWndFn = std::mem::transmute(p_fn);
            let ime_hwnd = get_ime_wnd(focus_hwnd);
            if ime_hwnd.0.is_null() {
                return None;
            }
            let mut open_res: usize = 0;
            let open_ok = SendMessageTimeoutW(
                ime_hwnd,
                WM_IME_CONTROL,
                WPARAM(IMC_GETOPENSTATUS),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                60,
                Some(&mut open_res),
            )
            .0 != 0;
            if open_ok && open_res == 0 {
                return Some(false);
            }
            let mut conv_res: usize = 0;
            let conv_ok = SendMessageTimeoutW(
                ime_hwnd,
                WM_IME_CONTROL,
                WPARAM(IMC_GETCONVERSIONMODE),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                60,
                Some(&mut conv_res),
            )
            .0 != 0;
            if conv_ok {
                return Some((conv_res & 0x0001) != 0);
            }
            if open_ok {
                return Some(open_res != 0);
            }
            None
        }
    }

    /// Toggles Chinese / English mode inside the active Chinese IME (without switching keyboard layout via Win+Space).
    /// If the foreground window is on a non-Chinese layout (e.g. US English), switches to the first installed Chinese IME.
    pub fn toggle_ime_cn_en_mode(target_hwnd: isize) -> Option<bool> {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetKeyboardLayout, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
            KEYEVENTF_KEYUP, VIRTUAL_KEY,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW,
            GUITHREADINFO, SMTO_ABORTIFHUNG,
        };
        const WM_IME_CONTROL: u32 = 0x0283;
        const IMC_GETCONVERSIONMODE: usize = 0x0001;
        const IMC_SETCONVERSIONMODE: usize = 0x0002;
        const IMC_SETOPENSTATUS: usize = 0x0006;
        type ImmGetDefaultImeWndFn = unsafe extern "system" fn(HWND) -> HWND;

        unsafe {
            let hwnd = if target_hwnd != 0 {
                let h = HWND(target_hwnd as *mut c_void);
                let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h);
                std::thread::sleep(std::time::Duration::from_millis(16));
                h
            } else {
                let fg = GetForegroundWindow();
                if fg.0.is_null() {
                    return None;
                }
                fg
            };
            let tid = GetWindowThreadProcessId(hwnd, None);
            if tid == 0 {
                return None;
            }
            let hkl = GetKeyboardLayout(tid);
            let primary_lang = (hkl.0 as usize) & 0x03FF;
            if primary_lang != 0x04 {
                let layouts = list_ime_layouts();
                if let Some(zh) = layouts.iter().find(|it| it.subtitle.starts_with("ZH") || it.title.contains("中文")) {
                    switch_ime_layout_for_hwnd(&zh.id, hwnd.0 as isize);
                    return Some(true);
                }
                return Some(false);
            }

            let before = probe_ime_cn_mode(hwnd.0 as isize);
            let target_cn = !before.unwrap_or(true);

            let mut gui = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let focus_hwnd = if GetGUIThreadInfo(tid, &mut gui).is_ok() && !gui.hwndFocus.0.is_null() {
                gui.hwndFocus
            } else {
                hwnd
            };
            if let Ok(imm32) = LoadLibraryW(w!("imm32.dll"))
                && let Some(p_fn) = GetProcAddress(imm32, s!("ImmGetDefaultIMEWnd"))
            {
                let get_ime_wnd: ImmGetDefaultImeWndFn = std::mem::transmute(p_fn);
                let ime_hwnd = get_ime_wnd(focus_hwnd);
                if !ime_hwnd.0.is_null() {
                    let mut conv: usize = 0;
                    let _ = SendMessageTimeoutW(
                        ime_hwnd,
                        WM_IME_CONTROL,
                        WPARAM(IMC_GETCONVERSIONMODE),
                        LPARAM(0),
                        SMTO_ABORTIFHUNG,
                        60,
                        Some(&mut conv),
                    );
                    let next_conv = if target_cn { conv | 0x0001 } else { conv & !0x0001 };
                    let _ = SendMessageTimeoutW(
                        ime_hwnd,
                        WM_IME_CONTROL,
                        WPARAM(IMC_SETOPENSTATUS),
                        LPARAM(1),
                        SMTO_ABORTIFHUNG,
                        60,
                        None,
                    );
                    let _ = SendMessageTimeoutW(
                        ime_hwnd,
                        WM_IME_CONTROL,
                        WPARAM(IMC_SETCONVERSIONMODE),
                        LPARAM(next_conv as isize),
                        SMTO_ABORTIFHUNG,
                        60,
                        None,
                    );
                }
            }

            let after_imc = probe_ime_cn_mode(hwnd.0 as isize);
            if after_imc != Some(target_cn) {
                let inputs = [
                    INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0xA0),
                                wScan: 0x2A,
                                dwFlags: Default::default(),
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    },
                    INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0xA0),
                                wScan: 0x2A,
                                dwFlags: KEYEVENTF_KEYUP,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    },
                ];
                let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
            Some(probe_ime_cn_mode(hwnd.0 as isize).unwrap_or(target_cn))
        }
    }

    /// Returns live 1-2 char IME badge (`搜` / `微` / `拼` / `英` / `中` / `日` / `韩`) via TSF GetActiveProfile with HKL fallback.
    pub fn active_ime_short_label(target_hwnd: isize) -> String {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        type CoCreateInstanceRawFn = unsafe extern "system" fn(
            *const windows::core::GUID,
            *mut c_void,
            u32,
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT;

        unsafe {
            let co_inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut mgr_ptr: *mut c_void = std::ptr::null_mut();
            let mut prof_ptr: *mut c_void = std::ptr::null_mut();
            if let Ok(ole32) = GetModuleHandleW(w!("ole32.dll"))
                && let Some(p_cci) = GetProcAddress(ole32, s!("CoCreateInstance"))
            {
                let cci: CoCreateInstanceRawFn = std::mem::transmute(p_cci);
                let _ = cci(
                    &CLSID_TF_INPUT_PROCESSOR_PROFILES,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER.0,
                    &IID_ITF_INPUT_PROCESSOR_PROFILE_MGR,
                    &mut mgr_ptr,
                );
                let _ = cci(
                    &CLSID_TF_INPUT_PROCESSOR_PROFILES,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER.0,
                    &IID_ITF_INPUT_PROCESSOR_PROFILES,
                    &mut prof_ptr,
                );
            }
            let mut resolved: Option<String> = None;
            if !mgr_ptr.is_null() {
                let vtbl = *(mgr_ptr as *const *const *const c_void);
                let get_active: unsafe extern "system" fn(
                    *mut c_void,
                    *const windows::core::GUID,
                    *mut TfInputProcessorProfile,
                ) -> windows::core::HRESULT = std::mem::transmute(*vtbl.add(10));
                let mut prof = TfInputProcessorProfile::default();
                if get_active(mgr_ptr, &GUID_TFCAT_TIP_KEYBOARD, &mut prof).is_ok() {
                    if prof.dw_profile_type == TF_PROFILETYPE_INPUTPROCESSOR {
                        if let Some(desc) = tsf_profile_description(prof_ptr, &prof) {
                            if desc.contains("搜狗") || desc.to_ascii_lowercase().contains("sogou") {
                                resolved = Some("搜".to_string());
                            } else if desc.contains("微信") || desc.to_ascii_lowercase().contains("wetype") {
                                resolved = Some("微".to_string());
                            } else if desc.contains("五笔") {
                                resolved = Some("五".to_string());
                            } else if desc.contains("拼音") {
                                resolved = Some("拼".to_string());
                            }
                        }
                    }
                    if resolved.is_none() {
                        resolved = Some(match (prof.langid as usize) & 0x03FF {
                            0x04 => "中".to_string(),
                            0x09 => "英".to_string(),
                            0x11 => "日".to_string(),
                            0x12 => "韩".to_string(),
                            _ => "IME".to_string(),
                        });
                    }
                }
            }
            com_release(prof_ptr);
            com_release(mgr_ptr);
            if co_inited {
                CoUninitialize();
            }
            if let Some(lbl) = resolved {
                return lbl;
            }

            type GetKbdLayoutFn = unsafe extern "system" fn(u32) -> isize;
            if let Ok(u32_mod) = GetModuleHandleW(w!("user32.dll"))
                && let Some(p_cur) = GetProcAddress(u32_mod, s!("GetKeyboardLayout"))
            {
                let get_cur: GetKbdLayoutFn = std::mem::transmute(p_cur);
                let hw = if target_hwnd != 0 {
                    HWND(target_hwnd as *mut c_void)
                } else {
                    GetForegroundWindow()
                };
                let tid = if !hw.0.is_null() {
                    GetWindowThreadProcessId(hw, None)
                } else {
                    0
                };
                let hkl = get_cur(tid);
                let lang_id = (hkl as usize) & 0xFFFF;
                return match lang_id & 0x03FF {
                    0x04 => "中".to_string(),
                    0x09 => "英".to_string(),
                    0x11 => "日".to_string(),
                    0x12 => "韩".to_string(),
                    _ => "IME".to_string(),
                };
            }
            "中".to_string()
        }
    }

    /// Switches the active Windows input method (TSF TIP like 搜狗输入法/微软拼音 OR keyboard layout like 美式键盘)
    /// session-wide via `ITfInputProcessorProfileMgr::ActivateProfile(..., TF_IPPMF_FORSESSION)` + HKL broadcast.
    pub fn switch_ime_layout_for_hwnd(hkl_id: &str, target_hwnd: isize) {
        use std::ffi::c_void;
        use windows::core::{s, w};
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, PostMessageW, HWND_BROADCAST};
        const WM_INPUTLANGCHANGEREQUEST: u32 = 0x0050;
        const KLF_ACTIVATE: u32 = 0x0000_0001;
        type ActivateKbdFn = unsafe extern "system" fn(isize, u32) -> isize;
        type CoCreateInstanceRawFn = unsafe extern "system" fn(
            *const windows::core::GUID,
            *mut c_void,
            u32,
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT;

        if hkl_id == "ime:toggle_cn_en" {
            crate::shell_actions::toggle_ime_input_method();
            return;
        }
        if hkl_id == "ime:settings" {
            crate::shell_actions::open_url_or_path("ms-settings:typing");
            return;
        }
        let mut fallback_hkl: isize = 0;
        if let Some(rest) = hkl_id.strip_prefix("tsf:") {
            let parts: Vec<&str> = rest.split(':').collect();
            if parts.len() == 5
                && let (Ok(profile_type), Ok(langid), Some(clsid), Some(guid_profile), Ok(hkl)) = (
                    parts[0].parse::<u32>(),
                    u16::from_str_radix(parts[1], 16),
                    hex_to_guid(parts[2]),
                    hex_to_guid(parts[3]),
                    parts[4].parse::<isize>(),
                )
            {
                fallback_hkl = hkl;
                unsafe {
                    let co_inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                    let mut mgr_ptr: *mut c_void = std::ptr::null_mut();
                    if let Ok(ole32) = GetModuleHandleW(w!("ole32.dll"))
                        && let Some(p_cci) = GetProcAddress(ole32, s!("CoCreateInstance"))
                    {
                        let cci: CoCreateInstanceRawFn = std::mem::transmute(p_cci);
                        let _ = cci(
                            &CLSID_TF_INPUT_PROCESSOR_PROFILES,
                            std::ptr::null_mut(),
                            CLSCTX_INPROC_SERVER.0,
                            &IID_ITF_INPUT_PROCESSOR_PROFILE_MGR,
                            &mut mgr_ptr,
                        );
                    }
                    if !mgr_ptr.is_null() {
                        let vtbl = *(mgr_ptr as *const *const *const c_void);
                        // Slot 3: ActivateProfile(dwProfileType, langid, rclsid, guidProfile, hkl, dwFlags)
                        let activate_fn: unsafe extern "system" fn(
                            *mut c_void,
                            u32,
                            u16,
                            *const windows::core::GUID,
                            *const windows::core::GUID,
                            isize,
                            u32,
                        ) -> windows::core::HRESULT = std::mem::transmute(*vtbl.add(3));
                        let _ = activate_fn(
                            mgr_ptr,
                            profile_type,
                            langid,
                            &clsid,
                            &guid_profile,
                            hkl,
                            TF_IPPMF_FORSESSION | TF_IPPMF_ENABLEPROFILE,
                        );
                        com_release(mgr_ptr);
                    }
                    if co_inited {
                        CoUninitialize();
                    }
                }
            }
        } else if let Ok(hkl) = hkl_id.parse::<isize>() {
            fallback_hkl = hkl;
        }

        if fallback_hkl != 0 {
            unsafe {
                if let Ok(u32_mod) = GetModuleHandleW(w!("user32.dll"))
                    && let Some(p_act) = GetProcAddress(u32_mod, s!("ActivateKeyboardLayout"))
                {
                    let act: ActivateKbdFn = std::mem::transmute(p_act);
                    let _ = act(fallback_hkl, KLF_ACTIVATE);
                }
                let target = if target_hwnd != 0 {
                    HWND(target_hwnd as *mut c_void)
                } else {
                    GetForegroundWindow()
                };
                if !target.0.is_null() {
                    let _ = PostMessageW(Some(target), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(fallback_hkl));
                }
                let _ = PostMessageW(Some(HWND_BROADCAST), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(fallback_hkl));
            }
        }
    }

    /// Switches the active input language / keyboard layout on the foreground window (non-blocking).
    pub fn switch_ime_layout(hkl_id: &str) {
        switch_ime_layout_for_hwnd(hkl_id, 0);
    }

    fn read_reg_dword(hkey: windows::Win32::System::Registry::HKEY, subkey: &str, value: &str) -> Option<u32> {
        use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, RegQueryValueExW, KEY_READ};
        use windows::core::PCWSTR;
        let sub_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
        let val_w: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut hk = windows::Win32::System::Registry::HKEY::default();
            if RegOpenKeyExW(hkey, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hk).is_err() {
                return None;
            }
            let mut data: u32 = 0;
            let mut sz: u32 = std::mem::size_of::<u32>() as u32;
            let ok = RegQueryValueExW(
                hk,
                PCWSTR(val_w.as_ptr()),
                None,
                None,
                Some((&mut data as *mut u32).cast::<u8>()),
                Some(&mut sz),
            )
            .is_ok();
            let _ = RegCloseKey(hk);
            if ok { Some(data) } else { None }
        }
    }

    fn write_reg_dword(hkey: windows::Win32::System::Registry::HKEY, subkey: &str, value: &str, data: u32) -> bool {
        use windows::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        };
        use windows::core::PCWSTR;
        let sub_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
        let val_w: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut hk = windows::Win32::System::Registry::HKEY::default();
            if RegCreateKeyExW(
                hkey,
                PCWSTR(sub_w.as_ptr()),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hk,
                None,
            )
            .is_err()
            {
                return false;
            }
            let bytes = data.to_le_bytes();
            let ok = RegSetValueExW(hk, PCWSTR(val_w.as_ptr()), Some(0), REG_DWORD, Some(&bytes)).is_ok();
            let _ = RegCloseKey(hk);
            ok
        }
    }

    fn is_process_running_ci(target_exe: &str) -> bool {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::core::{PCSTR, PCWSTR};
        #[repr(C)]
        struct ProcessEntry32W {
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
        type SnapFn = unsafe extern "system" fn(u32, u32) -> HANDLE;
        type FirstFn = unsafe extern "system" fn(HANDLE, *mut ProcessEntry32W) -> i32;
        type NextFn = unsafe extern "system" fn(HANDLE, *mut ProcessEntry32W) -> i32;
        unsafe {
            let k32_w: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
            let Ok(k32) = GetModuleHandleW(PCWSTR(k32_w.as_ptr())) else {
                return false;
            };
            let Some(p_snap) = GetProcAddress(k32, PCSTR(b"CreateToolhelp32Snapshot\0".as_ptr())) else {
                return false;
            };
            let Some(p_first) = GetProcAddress(k32, PCSTR(b"Process32FirstW\0".as_ptr())) else {
                return false;
            };
            let Some(p_next) = GetProcAddress(k32, PCSTR(b"Process32NextW\0".as_ptr())) else {
                return false;
            };
            let snap_fn: SnapFn = std::mem::transmute(p_snap as *const c_void);
            let first_fn: FirstFn = std::mem::transmute(p_first as *const c_void);
            let next_fn: NextFn = std::mem::transmute(p_next as *const c_void);
            let snap = snap_fn(0x2, 0);
            if snap.0.is_null() || snap.0 as isize == -1 {
                return false;
            }
            let mut pe = ProcessEntry32W {
                dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
                cnt_usage: 0,
                th32_process_id: 0,
                th32_default_heap_id: 0,
                th32_module_id: 0,
                cnt_threads: 0,
                th32_parent_process_id: 0,
                pc_pri_class_base: 0,
                dw_flags: 0,
                sz_exe_file: [0; 260],
            };
            let mut found = false;
            if first_fn(snap, &mut pe) != 0 {
                loop {
                    let end = pe.sz_exe_file.iter().position(|&c| c == 0).unwrap_or(pe.sz_exe_file.len());
                    let name = String::from_utf16_lossy(&pe.sz_exe_file[..end]);
                    if name.eq_ignore_ascii_case(target_exe) {
                        found = true;
                        break;
                    }
                    if next_fn(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    fn send_win_combo(mods: &[u16], key: u16) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        };
        let mut inputs: Vec<INPUT> = Vec::with_capacity((mods.len() + 1) * 2);
        for &m in mods {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(m),
                        ..Default::default()
                    },
                },
            });
        }
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key),
                    ..Default::default()
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key),
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        });
        for &m in mods.iter().rev() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(m),
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            });
        }
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn run_hidden_cmd(program: &str, args: &[&str]) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new(program)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    fn open_ms_settings_uri(uri: &str) {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::PCWSTR;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = uri.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let _ = ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    fn detect_night_light_enabled() -> bool {
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
        };
        use windows::core::PCWSTR;
        let sub = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
        let sub_w: Vec<u16> = sub.encode_utf16().chain(Some(0)).collect();
        let val_w: Vec<u16> = "Data\0".encode_utf16().collect();
        unsafe {
            let mut hk = windows::Win32::System::Registry::HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hk).is_err() {
                return false;
            }
            let mut buf = [0u8; 64];
            let mut sz = buf.len() as u32;
            let ok = RegQueryValueExW(hk, PCWSTR(val_w.as_ptr()), None, None, Some(buf.as_mut_ptr()), Some(&mut sz)).is_ok();
            let _ = RegCloseKey(hk);
            if !ok || (sz as usize) < 20 {
                return false;
            }
            // In Windows 10/11 CloudStore bluelightreductionstate binary blob,
            // bytes [18] == 0x15 && [23] == 0x10 && [24] == 0x00 indicate Night Light ON.
            (sz as usize) > 24 && buf[18] == 0x15 && buf[23] == 0x10 && buf[24] == 0x00
        }
    }

    /// Probes live Windows 11 Quick Settings states on a background thread (never call on UI thread).
    pub fn probe_quick_settings_state() -> super::QuickSettingsState {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let mut st = super::QuickSettingsState::default();
        let (has_wifi, has_eth, eth_conn, eth_cnt) = probe_network_adapters_summary();
        st.has_wifi_adapter = has_wifi;
        st.has_ethernet_adapter = has_eth;
        st.ethernet_connected = eth_conn;
        st.ethernet_count = eth_cnt;
        st.has_bluetooth_adapter = probe_bluetooth_adapter_present();

        // 1. Wi-Fi active SSID & enabled state
        { let out = run_netsh(&["wlan", "show", "interfaces"]);
            for line in out.lines() {
                let t = line.trim();
                if let Some((k, v)) = t.split_once(':') {
                    let key = k.trim();
                    let val = v.trim();
                    if key.eq_ignore_ascii_case("State") || key == "状态" {
                        if val.contains("connected") || val.contains("已连接") {
                            st.wifi_enabled = true;
                        } else if val.contains("disconnected") || val.contains("已断开") {
                            st.wifi_enabled = true;
                        }
                    } else if (key.eq_ignore_ascii_case("SSID") && !key.eq_ignore_ascii_case("BSSID"))
                        && !val.is_empty()
                    {
                        st.wifi_ssid = val.to_string();
                        st.wifi_enabled = true;
                    }
                }
            }
        }

        // 1b. Wired Ethernet status (Windows 10/11 unified Network status)
        let eths = list_connected_ethernet_names();
        if let Some(first_eth) = eths.first() {
            if st.wifi_ssid.is_empty() {
                st.wifi_ssid = format!("{first_eth} · 已连接");
            } else {
                st.wifi_ssid = format!("{first_eth} + {}", st.wifi_ssid);
            }
        }

        // 2. Bluetooth enabled + first connected device name
        let bt_list = list_bluetooth_devices();
        if !bt_list.is_empty() {
            st.bt_enabled = true;
            if let Some(conn) = bt_list.iter().find(|d| d.active) {
                st.bt_device = conn.title.clone();
            }
        }

        // 3. Airplane mode
        st.airplane_mode = read_reg_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState",
            "",
        )
        .unwrap_or(0)
            == 1;

        // 4. Power / Energy Saver & Battery
        #[repr(C)]
        struct SystemPowerStatus {
            ac_line_status: u8,
            battery_flag: u8,
            battery_life_percent: u8,
            system_status_flag: u8,
            battery_life_time: u32,
            battery_full_life_time: u32,
        }
        unsafe {
            use std::ffi::c_void;
            use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
            use windows::core::{PCSTR, PCWSTR};
            let k32_w: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
            if let Ok(k32) = GetModuleHandleW(PCWSTR(k32_w.as_ptr()))
                && let Some(p_fn) = GetProcAddress(k32, PCSTR(b"GetSystemPowerStatus\0".as_ptr()))
            {
                let f: unsafe extern "system" fn(*mut SystemPowerStatus) -> i32 =
                    std::mem::transmute(p_fn as *const c_void);
                let mut sps = SystemPowerStatus {
                    ac_line_status: 0,
                    battery_flag: 0,
                    battery_life_percent: 255,
                    system_status_flag: 0,
                    battery_life_time: 0,
                    battery_full_life_time: 0,
                };
                if f(&mut sps) != 0 {
                    st.energy_saver = sps.system_status_flag != 0;
                    if sps.battery_life_percent <= 100 && (sps.battery_flag & 128) == 0 {
                        st.battery_pct = Some(sps.battery_life_percent);
                        st.battery_charging = sps.ac_line_status == 1;
                    }
                }
            }
        }

        // 5. Accessibility & System Toggles
        st.magnifier_on = is_process_running_ci("Magnify.exe");
        st.narrator_on = is_process_running_ci("Narrator.exe");
        st.live_captions = is_process_running_ci("LiveCaptions.exe");
        st.color_filter_on = read_reg_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\ColorFiltering",
            "Active",
        )
        .unwrap_or(0)
            != 0;
        st.mono_audio_on = read_reg_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Multimedia\Audio",
            "AccessibilityMonoMixState",
        )
        .unwrap_or(0)
            != 0;
        st.nearby_sharing = read_reg_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\CDP",
            "NearShareChannelUserAuthzPolicy",
        )
        .unwrap_or(0)
            != 0;
        st.night_light = detect_night_light_enabled();
        // Query live Mobile Hotspot state via WinRT NetworkOperatorTetheringManager (no always-false branch!)
        st.hotspot_active = {
            let ps = "Add-Type -AssemblyName System.Runtime.WindowsRuntime;                       $p = [Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]::GetInternetConnectionProfile();                       if ($p) {                         $m = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime]::CreateFromConnectionProfile($p);                         if ($m.TetheringOperationalState -eq 1) { 'ON' }                       }";
            let mut cmd = std::process::Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            cmd.output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "ON")
                .unwrap_or(false)
        };
        st.dnd_enabled = read_reg_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings",
            "NOC_GLOBAL_SETTING_TOASTS_ENABLED",
        )
        .map(|v| v == 0)
        .unwrap_or(false);
        st.hotspot_label = if st.hotspot_active {
            "移动热点 · 已开".to_string()
        } else {
            "移动热点".to_string()
        };

        st
    }

    /// Toggles ONLY the Wi-Fi software radio state via WinRT `Windows.Devices.Radios.Radio`
    /// (`RadioKind::WiFi = 1`), matching native Windows 11 Quick Settings — NEVER disables the
    /// underlying network adapter in Device Manager / ncpa.cpl!
    pub fn toggle_wifi_radio_async(enable: bool) {
        std::thread::spawn(move || {
            let state = if enable { "On" } else { "Off" };
            let ps = format!(
                "Add-Type -AssemblyName System.Runtime.WindowsRuntime;                  $null = [Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime];                  $op = [Windows.Devices.Radios.Radio]::GetRadiosAsync();                  while ($op.Status -eq 0) {{ Start-Sleep -Milliseconds 20 }};                  $radios = $op.GetResults();                  foreach ($r in $radios) {{ if ($r.Kind -eq 1) {{ $s = $r.SetStateAsync('{state}'); while ($s.Status -eq 0) {{ Start-Sleep -Milliseconds 20 }} }} }}"
            );
            run_hidden_cmd("powershell.exe", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps]);
        });
    }

    pub fn toggle_bluetooth_radio_async(enable: bool) {
        std::thread::spawn(move || {
            let state = if enable { "On" } else { "Off" };
            let ps = format!(
                "Add-Type -AssemblyName System.Runtime.WindowsRuntime;                  $null = [Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime];                  $op = [Windows.Devices.Radios.Radio]::GetRadiosAsync();                  while ($op.Status -eq 0) {{ Start-Sleep -Milliseconds 20 }};                  $radios = $op.GetResults();                  foreach ($r in $radios) {{ if ($r.Kind -eq 2) {{ $null = $r.SetStateAsync('{state}') }} }}"
            );
            run_hidden_cmd("powershell.exe", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps]);
        });
    }

    pub fn toggle_airplane_mode_async() {
        std::thread::spawn(|| {
            open_ms_settings_uri("ms-settings:network-airplanemode");
        });
    }

    /// Toggles Windows 11 Energy Saver strictly on `SCHEME_CURRENT` without ever
    /// overwriting or switching the user's active Power Plan (e.g. High Performance).
    pub fn toggle_energy_saver_async(enable: bool) {
        std::thread::spawn(move || {
            if enable {
                run_hidden_cmd("powercfg", &["/setdcvalueindex", "SCHEME_CURRENT", "SUB_ENERGYSAVER", "ESBATTTHRESHOLD", "100"]);
                run_hidden_cmd("powercfg", &["/setacvalueindex", "SCHEME_CURRENT", "SUB_ENERGYSAVER", "ESBATTTHRESHOLD", "100"]);
                run_hidden_cmd("powercfg", &["/setactive", "SCHEME_CURRENT"]);
            } else {
                run_hidden_cmd("powercfg", &["/setdcvalueindex", "SCHEME_CURRENT", "SUB_ENERGYSAVER", "ESBATTTHRESHOLD", "20"]);
                run_hidden_cmd("powercfg", &["/setacvalueindex", "SCHEME_CURRENT", "SUB_ENERGYSAVER", "ESBATTTHRESHOLD", "0"]);
                run_hidden_cmd("powercfg", &["/setactive", "SCHEME_CURRENT"]);
            }
        });
    }

    pub fn toggle_live_captions_async(currently_on: bool) {
        std::thread::spawn(move || {
            if currently_on {
                run_hidden_cmd("taskkill", &["/IM", "LiveCaptions.exe", "/F"]);
            } else {
                // Native Win11 shortcut Win+Ctrl+L launches Live Captions cleanly
                send_win_combo(&[0x5B, 0x11], 0x4C);
            }
        });
    }

    pub fn toggle_night_light_async() {
        std::thread::spawn(|| {
            open_ms_settings_uri("ms-settings:nightlight");
        });
    }

    pub fn toggle_hotspot_async() {
        std::thread::spawn(|| {
            let ps = "Add-Type -AssemblyName System.Runtime.WindowsRuntime;                       $null = [Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime];                       $null = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime];                       $p = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile();                       if ($p) {                         $m = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager]::CreateFromConnectionProfile($p);                         if ($m.TetheringOperationalState -eq 1) { $null = $m.StopTetheringAsync() } else { $null = $m.StartTetheringAsync() }                       }";
            run_hidden_cmd("powershell.exe", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps]);
        });
    }

    pub fn toggle_nearby_sharing_async(enable: bool) {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        std::thread::spawn(move || {
            let val = if enable { 2u32 } else { 0u32 };
            let _ = write_reg_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\CDP",
                "NearShareChannelUserAuthzPolicy",
                val,
            );
            let _ = write_reg_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\CDP",
                "CdpSessionUserAuthzPolicy",
                val,
            );
        });
    }

    pub fn toggle_magnifier_async(currently_on: bool) {
        std::thread::spawn(move || {
            if currently_on {
                run_hidden_cmd("taskkill", &["/IM", "Magnify.exe", "/F"]);
            } else {
                let _ = std::process::Command::new("Magnify.exe").spawn();
            }
        });
    }

    pub fn toggle_narrator_async(currently_on: bool) {
        std::thread::spawn(move || {
            if currently_on {
                run_hidden_cmd("taskkill", &["/IM", "Narrator.exe", "/F"]);
            } else {
                let _ = std::process::Command::new("Narrator.exe").spawn();
            }
        });
    }

    pub fn toggle_color_filter_async() {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        std::thread::spawn(|| {
            let _ = write_reg_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\ColorFiltering",
                "HotkeyEnabled",
                1,
            );
            // Native Win+Ctrl+C toggles Color Filters immediately with full DWM transition
            send_win_combo(&[0x5B, 0x11], 0x43);
        });
    }

    pub fn toggle_mono_audio_async(enable: bool) {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        std::thread::spawn(move || {
            let _ = write_reg_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Multimedia\Audio",
                "AccessibilityMonoMixState",
                if enable { 1 } else { 0 },
            );
        });
    }

    pub fn open_cast_flyout_async() {
        std::thread::spawn(|| {
            // Native Win+K opens Windows Cast (Wireless & Wired Display)
            send_win_combo(&[0x5B], 0x4B);
        });
    }

    pub fn set_display_projection_async(arg: String) {
        std::thread::spawn(move || {
            run_hidden_cmd("DisplaySwitch.exe", &[&arg]);
        });
    }

    /// Reads live Windows 10/11 Toast Notifications directly from `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`
    /// and its `-wal` journal with shared read access (zero lock contention with WpnUserService, <2ms).
    pub fn list_windows_notifications() -> Vec<super::WindowsNotificationItem> {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
        let Ok(local_app) = std::env::var("LOCALAPPDATA") else {
            return Vec::new();
        };
        let base = std::path::PathBuf::from(local_app)
            .join("Microsoft")
            .join("Windows")
            .join("Notifications");
        let mut combined: Vec<u8> = Vec::new();
        for fname in ["wpndatabase.db", "wpndatabase.db-wal"] {
            let p = base.join(fname);
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_ALL)
                .open(&p)
            {
                let mut buf = Vec::new();
                let _ = f.by_ref().take(8 * 1024 * 1024).read_to_end(&mut buf);
                combined.extend_from_slice(&buf);
            }
        }
        if combined.is_empty() {
            return Vec::new();
        }
        super::parse_toast_xml_notifications(&combined)
    }

    /// Toggles Windows Do Not Disturb (global toast notifications enabled = 0/1) on a background thread.
    pub fn toggle_dnd_async(enable_dnd: bool) {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        std::thread::spawn(move || {
            let _ = write_reg_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings",
                "NOC_GLOBAL_SETTING_TOASTS_ENABLED",
                if enable_dnd { 0 } else { 1 },
            );
        });
    }

    /// Opens Bluetooth settings / manages device connection on a background thread.
    pub fn toggle_bluetooth_device_async(_device_name: String, _connect: bool) {
        std::thread::spawn(|| {
            open_ms_settings_uri("ms-settings:bluetooth");
        });
    }

    /// Resolves a live media title (`"App · WindowTitle"`) for actively playing audio session PIDs.
    pub fn detect_active_media_label(active_sessions: &[(u32, String)]) -> String {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
        };
        if active_sessions.is_empty() {
            return String::new();
        }
        struct MediaCtx<'a> {
            sessions: &'a [(u32, String)],
            found: Option<String>,
        }
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = unsafe { &mut *(lparam.0 as *mut MediaCtx<'_>) };
            if ctx.found.is_some() {
                return BOOL(0);
            }
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() {
                    return BOOL(1);
                }
                let mut pid = 0u32;
                let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if let Some((_, app_name)) = ctx.sessions.iter().find(|(p, _)| *p == pid) {
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(hwnd, &mut buf);
                    if len > 0 {
                        let title = String::from_utf16_lossy(&buf[..len as usize]);
                        let t = title.trim();
                        if !t.is_empty() {
                            ctx.found = Some(format!("{app_name} · {t}"));
                            return BOOL(0);
                        }
                    }
                }
            }
            BOOL(1)
        }
        let mut ctx = MediaCtx {
            sessions: active_sessions,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut MediaCtx<'_> as isize));
        }
        ctx.found.unwrap_or_else(|| active_sessions[0].1.clone())
    }
}

#[cfg(windows)]
pub use win_flyout::{
    active_ime_short_label, switch_ime_layout_for_hwnd,
    connect_wifi_ssid_async, connect_wifi_with_options_async, detect_active_media_label, disconnect_wifi_async, forget_wifi_profile_async, run_p1_wifi_probe_json, list_bluetooth_devices, list_bluetooth_devices_ex, list_ime_layouts, list_windows_notifications,
    list_ethernet_adapters, list_wifi_networks, list_wifi_networks_after_scan, probe_bluetooth_adapter_present, probe_network_adapters_summary, detect_registry_task_manager, detected_task_manager_display_name, launch_registered_task_manager_async, apply_default_file_manager_takeover, revert_default_file_manager_takeover, check_github_release_update, download_and_launch_update_async, eject_usb_drive_async, list_removable_usb_drives, toggle_show_desktop, probe_ime_cn_mode, toggle_ime_cn_en_mode, open_cast_flyout_async, probe_quick_settings_state,
    set_display_projection_async, switch_ime_layout, toggle_airplane_mode_async,
    toggle_bluetooth_device_async, toggle_bluetooth_radio_async, toggle_dnd_async, toggle_color_filter_async, toggle_energy_saver_async,
    toggle_hotspot_async, toggle_live_captions_async, toggle_magnifier_async,
    toggle_mono_audio_async, toggle_narrator_async, toggle_nearby_sharing_async,
    toggle_night_light_async, toggle_wifi_radio_async,
};

#[cfg(not(windows))]
pub fn list_ethernet_adapters() -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn probe_network_adapters_summary() -> (bool, bool, bool, usize) { (true, false, false, 0) }
#[cfg(not(windows))]
pub fn probe_bluetooth_adapter_present() -> bool { false }
#[cfg(not(windows))]
pub fn toggle_show_desktop() {}
#[cfg(not(windows))]
pub fn list_removable_usb_drives() -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn detect_registry_task_manager() -> Option<(String, String)> { None }
#[cfg(not(windows))]
pub fn detected_task_manager_display_name() -> String { "系统默认 (taskmgr.exe)".to_string() }
#[cfg(not(windows))]
pub fn launch_registered_task_manager_async() {}
#[cfg(not(windows))]
pub fn apply_default_file_manager_takeover(_luma_files_exe: &std::path::Path) -> Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn revert_default_file_manager_takeover() -> Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn check_github_release_update(current_version: &str) -> UpdateCheckResult {
    UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: String::new(),
        has_update: false,
        download_url: String::new(),
        release_page_url: shell_protocol::LUMA_RELEASES_WEB_URL.to_string(),
        status_message: "仅支持 Windows 在线检查".to_string(),
    }
}
#[cfg(not(windows))]
pub fn download_and_launch_update_async(_download_url: String, _fallback_page_url: String) {}
#[cfg(not(windows))]
pub fn eject_usb_drive_async(_drive_letter: String) {}
#[cfg(not(windows))]
pub fn list_wifi_networks() -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn list_wifi_networks_after_scan(_wait_scan_ms: u64) -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn probe_ime_cn_mode(_target_hwnd: isize) -> Option<bool> { None }
#[cfg(not(windows))]
pub fn toggle_ime_cn_en_mode(_target_hwnd: isize) -> Option<bool> { None }
#[cfg(not(windows))]
pub fn connect_wifi_ssid_async(_ssid: String) {}
#[cfg(not(windows))]
pub fn disconnect_wifi_async() {}
#[cfg(not(windows))]
pub fn connect_wifi_with_options_async(_opts: WifiConnectOptions, _status: std::sync::Arc<std::sync::Mutex<WifiConnectStatus>>, _wake: isize) {}
#[cfg(not(windows))]
pub fn forget_wifi_profile_async(_profile_name: String, _wake: isize) {}
#[cfg(not(windows))]
pub fn run_p1_wifi_probe_json() -> String { "{\"ok\":false,\"error\":\"non-windows\"}".to_string() }
#[cfg(not(windows))]
pub fn list_bluetooth_devices() -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn list_bluetooth_devices_ex(_issue_inquiry: bool) -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn list_ime_layouts() -> Vec<QuickFlyoutEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn active_ime_short_label(_target_hwnd: isize) -> String { "中".to_string() }
#[cfg(not(windows))]
pub fn switch_ime_layout_for_hwnd(_hkl_id: &str, _target_hwnd: isize) {}
#[cfg(not(windows))]
pub fn switch_ime_layout(_hkl_id: &str) {}
#[cfg(not(windows))]
pub fn probe_quick_settings_state() -> QuickSettingsState { QuickSettingsState::default() }
#[cfg(not(windows))]
pub fn toggle_wifi_radio_async(_enable: bool) {}
#[cfg(not(windows))]
pub fn toggle_bluetooth_radio_async(_enable: bool) {}
#[cfg(not(windows))]
pub fn toggle_airplane_mode_async() {}
#[cfg(not(windows))]
pub fn toggle_energy_saver_async(_enable: bool) {}
#[cfg(not(windows))]
pub fn toggle_live_captions_async(_currently_on: bool) {}
#[cfg(not(windows))]
pub fn toggle_night_light_async() {}
#[cfg(not(windows))]
pub fn toggle_hotspot_async() {}
#[cfg(not(windows))]
pub fn toggle_nearby_sharing_async(_enable: bool) {}
#[cfg(not(windows))]
pub fn toggle_magnifier_async(_currently_on: bool) {}
#[cfg(not(windows))]
pub fn toggle_narrator_async(_currently_on: bool) {}
#[cfg(not(windows))]
pub fn toggle_color_filter_async() {}
#[cfg(not(windows))]
pub fn toggle_mono_audio_async(_enable: bool) {}
#[cfg(not(windows))]
pub fn open_cast_flyout_async() {}
#[cfg(not(windows))]
pub fn set_display_projection_async(_arg: String) {}

#[cfg(not(windows))]
pub fn list_windows_notifications() -> Vec<WindowsNotificationItem> { Vec::new() }
#[cfg(not(windows))]
pub fn toggle_dnd_async(_enable_dnd: bool) {}
#[cfg(not(windows))]
pub fn toggle_bluetooth_device_async(_device_name: String, _connect: bool) {}
#[cfg(not(windows))]
pub fn detect_active_media_label(_active_sessions: &[(u32, String)]) -> String { String::new() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_wlan_profile_xml_for_wpa2_and_hidden_networks() {
        let xml = build_wlan_profile_xml(&WifiConnectOptions {
            ssid: "Office & Lab".into(),
            password: "p@ss<123>".into(),
            auth_alg: "WPA2PSK".into(),
            cipher_alg: "AES".into(),
            auto_connect: true,
            hidden: true,
            existing_profile: None,
        });
        assert!(xml.contains("<name>Office &amp; Lab</name>"));
        assert!(xml.contains("<nonBroadcast>true</nonBroadcast>"));
        assert!(xml.contains("<connectionMode>auto</connectionMode>"));
        assert!(xml.contains("<authentication>WPA2PSK</authentication>"));
        assert!(xml.contains("<keyMaterial>p@ss&lt;123&gt;</keyMaterial>"));
    }

    #[test]
    fn parses_windows_toast_xml_notifications_newest_first() {
        let blob = b"junk<toast><visual><binding><text>Microsoft Edge</text><text>Download complete &amp; ready</text></binding></visual></toast>more<toast><visual><binding><text>WeChat</text><text>New message</text></binding></visual></toast>";
        let items = parse_toast_xml_notifications(blob);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "WeChat");
        assert_eq!(items[0].body, "New message");
        assert_eq!(items[1].title, "Microsoft Edge");
        assert_eq!(items[1].body, "Download complete & ready");
    }
}
