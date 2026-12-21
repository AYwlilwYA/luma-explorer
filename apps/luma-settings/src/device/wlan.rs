//! 在后台按无线网卡读取连接状态、附近网络与已保存配置。
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::core::{GUID, PCWSTR};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { Open, Wpa2Personal, Unsupported }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    pub signal: u32,
    pub security: String,
    pub profile: Option<String>,
    pub connected: bool,
    pub connectable: bool,
    pub mode: Mode,
    owner: GUID,
    ssid: Vec<u8>,
    auth: i32,
    cipher: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub id: GUID,
    pub name: String,
    pub current: Option<Network>,
    pub nearby: Vec<Network>,
    pub saved: Vec<String>,
    pub warnings: Vec<String>,
}

fn status(code: u32, operation: &str) -> Result<(), String> {
    let detail = match code {
        0 => return Ok(()),
        5 => "系统拒绝访问，请检查位置权限或组织策略",
        1062 => "WLAN 自动配置服务未运行",
        1168 => "网卡或网络配置已变化，请刷新",
        5023 => "无线连接状态已变化，请刷新",
        _ => "请检查无线开关、驱动或网络状态",
    };
    Err(format!("{operation}失败，{detail}（{code}）"))
}

struct Client(HANDLE);
impl Drop for Client {
    fn drop(&mut self) { unsafe { WlanCloseHandle(self.0, None); } }
}

struct Buffer<T>(*mut T);
impl<T> Drop for Buffer<T> {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { WlanFreeMemory(self.0.cast()); } }
    }
}

// 从 WLAN 返回的可变长结构复制有效条目，随后释放系统缓冲区。
macro_rules! read_list {
    ($kind:ty, $member:ident, $operation:expr, $read:expr) => {{
        let mut ptr: *mut $kind = std::ptr::null_mut();
        let rc = unsafe { ($read)(&mut ptr) };
        status(rc, $operation)?;
        if ptr.is_null() { return Err(format!("{}未返回数据", $operation)); }
        let list = Buffer(ptr);
        unsafe {
            let count = (*list.0).dwNumberOfItems as usize;
            let first = std::ptr::addr_of!((*list.0).$member).cast::<_>();
            std::slice::from_raw_parts(first, count).to_vec()
        }
    }};
}

fn name(raw: &[u16]) -> Option<String> {
    let end = raw.iter().position(|&ch| ch == 0)?;
    if end == 0 { return None; }
    String::from_utf16(&raw[..end]).ok()
}

fn classify(secure: bool, auth: DOT11_AUTH_ALGORITHM, cipher: DOT11_CIPHER_ALGORITHM) -> (Mode, &'static str) {
    match (secure, auth, cipher) {
        (false, DOT11_AUTH_ALGO_80211_OPEN, DOT11_CIPHER_ALGO_NONE) => (Mode::Open, "开放"),
        (true, DOT11_AUTH_ALGO_RSNA_PSK, DOT11_CIPHER_ALGO_CCMP) => (Mode::Wpa2Personal, "WPA2 个人版"),
        (_, DOT11_AUTH_ALGO_RSNA_PSK, _) => (Mode::Unsupported, "WPA2 个人版（其他加密）"),
        (_, DOT11_AUTH_ALGO_RSNA, _) => (Mode::Unsupported, "WPA2 企业版"),
        (_, DOT11_AUTH_ALGO_WPA3_SAE, _) => (Mode::Unsupported, "WPA3 个人版"),
        (_, DOT11_AUTH_ALGO_WPA3_ENT | DOT11_AUTH_ALGO_WPA3_ENT_192, _) => (Mode::Unsupported, "WPA3 企业版"),
        (_, DOT11_AUTH_ALGO_OWE, _) => (Mode::Unsupported, "增强开放网络"),
        (_, DOT11_AUTH_ALGO_WPA_PSK, _) => (Mode::Unsupported, "WPA 个人版"),
        (_, DOT11_AUTH_ALGO_WPA, _) => (Mode::Unsupported, "WPA 企业版"),
        (_, _, DOT11_CIPHER_ALGO_WEP | DOT11_CIPHER_ALGO_WEP40 | DOT11_CIPHER_ALGO_WEP104) =>
            (Mode::Unsupported, "WEP"),
        _ => (Mode::Unsupported, "其他安全类型"),
    }
}

fn ssid_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(2 * bytes.len());
    for byte in bytes { let _ = write!(text, "{byte:02X}"); }
    text
}

fn network(owner: GUID, item: &WLAN_AVAILABLE_NETWORK) -> Network {
    let bytes = item.dot11Ssid.ucSSID.get(..item.dot11Ssid.uSSIDLength as usize).unwrap_or(&[]);
    let title = if bytes.is_empty() { "隐藏的网络".to_owned() } else {
        match std::str::from_utf8(bytes) {
            Ok(s) if !s.trim().is_empty() && !s.chars().any(char::is_control) => s.to_owned(),
            _ => format!("SSID {}", ssid_hex(bytes)),
        }
    };
    let profile = if item.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 {
        name(&item.strProfileName)
    } else { None };
    let (mode, label) = classify(item.bSecurityEnabled.as_bool(), item.dot11DefaultAuthAlgorithm,
        item.dot11DefaultCipherAlgorithm);
    Network {
        name: title,
        signal: item.wlanSignalQuality.min(100),
        security: label.into(),
        connected: item.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        connectable: item.bNetworkConnectable.as_bool() && item.dot11BssType == dot11_BSS_type_infrastructure
            && (!bytes.is_empty() || profile.is_some()),
        profile, mode, owner, ssid: bytes.to_vec(),
        auth: item.dot11DefaultAuthAlgorithm.0,
        cipher: item.dot11DefaultCipherAlgorithm.0,
    }
}

fn active(owner: GUID, current: &WLAN_CONNECTION_ATTRIBUTES) -> Network {
    let assoc = &current.wlanAssociationAttributes;
    let sec = &current.wlanSecurityAttributes;
    let mut flags = WLAN_AVAILABLE_NETWORK_CONNECTED;
    if current.wlanConnectionMode != wlan_connection_mode_temporary_profile {
        flags |= WLAN_AVAILABLE_NETWORK_HAS_PROFILE;
    }
    network(owner, &WLAN_AVAILABLE_NETWORK {
        strProfileName: current.strProfileName,
        dot11Ssid: assoc.dot11Ssid,
        dot11BssType: assoc.dot11BssType,
        wlanSignalQuality: assoc.wlanSignalQuality,
        bSecurityEnabled: sec.bSecurityEnabled,
        dot11DefaultAuthAlgorithm: sec.dot11AuthAlgorithm,
        dot11DefaultCipherAlgorithm: sec.dot11CipherAlgorithm,
        dwFlags: flags,
        ..Default::default()
    })
}

fn require_enabled_radio(radios: &[WLAN_PHY_RADIO_STATE]) -> Result<(), String> {
    if radios.iter().any(|phy| phy.dot11SoftwareRadioState == dot11_radio_state_on
        && phy.dot11HardwareRadioState == dot11_radio_state_on) {
        Ok(())
    } else if !radios.is_empty() && radios.iter().all(|phy| phy.dot11SoftwareRadioState == dot11_radio_state_off
        || phy.dot11HardwareRadioState == dot11_radio_state_off) {
        Err("Wi-Fi 已关闭，请打开无线开关后重试。".into())
    } else {
        Err("无法确认无线开关状态，请刷新。".into())
    }
}

fn available(id: GUID, rows: &[WLAN_AVAILABLE_NETWORK]) -> Vec<Network> {
    let mut networks: Vec<_> = rows.iter().map(|row| network(id, row)).collect();
    networks.sort_by_key(|row| (!row.connected, std::cmp::Reverse(row.signal)));
    networks
}

impl Client {
    fn open() -> Result<Self, String> {
        let mut handle = HANDLE::default();
        let mut version = 0;
        status(unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) }, "打开 WLAN 服务")?;
        Ok(Self(handle))
    }

    fn interfaces(&self) -> Result<Vec<WLAN_INTERFACE_INFO>, String> {
        Ok(read_list!(WLAN_INTERFACE_INFO_LIST, InterfaceInfo, "读取无线网卡",
            |out| WlanEnumInterfaces(self.0, None, out)))
    }

    fn profiles(&self, id: GUID) -> Result<Vec<WLAN_PROFILE_INFO>, String> {
        Ok(read_list!(WLAN_PROFILE_INFO_LIST, ProfileInfo, "读取已保存网络",
            |out| WlanGetProfileList(self.0, &id, None, out)))
    }

    fn require_radio(&self, id: GUID) -> Result<(), String> {
        let mut size = 0;
        let mut ptr = std::ptr::null_mut();
        let rc = unsafe { WlanQueryInterface(self.0, &id, wlan_intf_opcode_radio_state,
            None, &mut size, &mut ptr, None) };
        status(rc, "读取无线开关")?;
        let data = Buffer(ptr.cast::<WLAN_RADIO_STATE>());
        if data.0.is_null() || (size as usize) < std::mem::size_of::<WLAN_RADIO_STATE>() {
            return Err("系统返回的无线开关信息不完整".into());
        }
        let state = unsafe { &*data.0 };
        let radios = state.PhyRadioState.get(..state.dwNumberOfPhys as usize)
            .ok_or_else(|| "系统返回的无线开关信息无效".to_owned())?;
        require_enabled_radio(radios)
    }

    fn nearby(&self, id: GUID) -> Result<Vec<Network>, String> {
        let rows: Vec<WLAN_AVAILABLE_NETWORK> = read_list!(WLAN_AVAILABLE_NETWORK_LIST, Network,
            "读取附近网络", |out| WlanGetAvailableNetworkList(self.0, &id, 0, None, out));
        Ok(available(id, &rows))
    }

    fn current(&self, id: GUID) -> Result<Option<Network>, String> {
        let mut size = 0;
        let mut ptr = std::ptr::null_mut();
        let rc = unsafe { WlanQueryInterface(self.0, &id, wlan_intf_opcode_current_connection,
            None, &mut size, &mut ptr, None) };
        if rc == 5023 { return Ok(None); }
        status(rc, "读取当前连接")?;
        let data = Buffer(ptr.cast::<WLAN_CONNECTION_ATTRIBUTES>());
        if data.0.is_null() || (size as usize) < std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
            return Err("系统返回的连接信息不完整".into());
        }
        let state = unsafe { &*data.0 };
        Ok((state.isState == wlan_interface_state_connected).then(|| active(id, state)))
    }

    fn adapter(&self, iface: WLAN_INTERFACE_INFO) -> Adapter {
        let id = iface.InterfaceGuid;
        let mut warnings = Vec::new();
        let saved = self.profiles(id).unwrap_or_else(|e| { warnings.push(e); Vec::new() })
            .into_iter().filter_map(|p| name(&p.strProfileName)).collect();
        let mut adapter = Adapter { id, name: name(&iface.strInterfaceDescription).unwrap_or_else(|| "无线网卡".into()),
            current: None, nearby: vec![], saved, warnings };
        if let Err(e) = self.require_radio(id) {
            adapter.warnings.push(e);
            return adapter;
        }
        match self.nearby(id) {
            Ok(rows) => adapter.nearby = rows,
            Err(e) => adapter.warnings.push(e),
        }
        match self.current(id) {
            Ok(current) => adapter.current = current,
            Err(e) => {
                adapter.warnings.push(e);
                adapter.current = adapter.nearby.iter().find(|n| n.connected).cloned();
            }
        }
        // 以当前连接校正系统附近列表中滞后的已连接标志。
        for row in &mut adapter.nearby {
            row.connected = adapter.current.as_ref().is_some_and(|n| same_network(n, row)
                && (n.profile == row.profile || n.profile.is_none() || row.profile.is_none()));
        }
        adapter
    }

    fn connect(&self, id: GUID, mode: WLAN_CONNECTION_MODE, profile: &[u16]) -> Result<(), String> {
        let parameters = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: mode,
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        status(unsafe { WlanConnect(self.0, &id, &parameters, None) }, "请求连接")
    }

    fn await_connection(&self, id: GUID, matches: impl Fn(&Network) -> bool) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(12);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(250));
            if self.current(id)?.as_ref().is_some_and(&matches) { return Ok(()); }
        }
        Err("暂未确认连接，请刷新并检查网络或密码。".into())
    }
}

pub fn snapshot() -> Result<Vec<Adapter>, String> {
    let client = Client::open()?;
    Ok(client.interfaces()?.into_iter().map(|iface| client.adapter(iface)).collect())
}

pub fn scan() -> Result<(), String> {
    let client = Client::open()?;
    let interfaces = client.interfaces()?;
    if interfaces.is_empty() { return Err("未检测到无线网卡".into()); }
    let mut failure = None;
    let mut skipped = None;
    let mut requested = false;
    for iface in interfaces {
        if let Err(e) = client.require_radio(iface.InterfaceGuid) {
            skipped = Some(e);
            continue;
        }
        requested = true;
        let code = unsafe { WlanScan(client.0, &iface.InterfaceGuid, None, None, None) };
        if let Err(e) = status(code, "请求系统刷新附近网络") { failure = Some(e); }
    }
    if !requested { return Err(skipped.unwrap_or_else(|| "没有可用的无线网卡".into())); }
    failure.map_or(Ok(()), Err)
}

fn checked_profile(profiles: &[WLAN_PROFILE_INFO], selected: &str, deleting: bool) -> Result<Vec<u16>, String> {
    let item = profiles.iter().find(|item| name(&item.strProfileName).as_deref() == Some(selected))
        .ok_or_else(|| "此网卡没有该配置，请刷新已保存网络。".to_owned())?;
    if deleting && item.dwFlags & WLAN_PROFILE_GROUP_POLICY != 0 {
        return Err("组织策略管理的网络不能在这里移除。".into());
    }
    Ok(selected.encode_utf16().chain([0]).collect())
}

pub fn connect_saved(id: GUID, profile: &str) -> Result<(), String> {
    let client = Client::open()?;
    client.require_radio(id)?;
    let selected = checked_profile(&client.profiles(id)?, profile, false)?;
    client.connect(id, wlan_connection_mode_profile, &selected)?;
    client.await_connection(id, |current| current.profile.as_deref() == Some(profile))
}

fn can_disconnect(id: GUID, expected: &Network, current: Option<&Network>) -> bool {
    expected.owner == id && expected.connected && !expected.ssid.is_empty()
        && current.is_some_and(|n| n.connected && same_network(expected, n) && expected.profile == n.profile)
}

pub fn disconnect(id: GUID, expected: &Network) -> Result<(), String> {
    let client = Client::open()?;
    if !can_disconnect(id, expected, client.current(id)?.as_ref()) {
        return Err("当前连接已变化，请刷新后重新选择。".into());
    }
    status(unsafe { WlanDisconnect(client.0, &id, None) }, "断开连接")?;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(150));
        if client.interfaces()?.iter().any(|i| i.InterfaceGuid == id && i.isState == wlan_interface_state_disconnected) {
            return Ok(());
        }
    }
    Err("暂未确认断开，请刷新连接状态。".into())
}

fn verify_inactive(state: WLAN_INTERFACE_STATE, current: Option<&Network>, profile: &str) -> Result<(), String> {
    if state == wlan_interface_state_disconnected && current.is_none() {
        return Ok(());
    }
    if state == wlan_interface_state_connected
        && let Some(active) = current.and_then(|n| n.profile.as_deref()) {
        if active == profile { return Err("请先断开此网络，再移除保存的配置。".into()); }
        return Ok(());
    }
    Err("无法确认配置是否正在使用，请稍后重试。".into())
}

pub fn forget(id: GUID, profile: &str) -> Result<(), String> {
    let client = Client::open()?;
    let state = client.interfaces()?.into_iter().find(|i| i.InterfaceGuid == id)
        .ok_or_else(|| "所选无线网卡已变化，请刷新。".to_owned())?.isState;
    let current = client.current(id)?;
    verify_inactive(state, current.as_ref(), profile)?;
    let selected = checked_profile(&client.profiles(id)?, profile, true)?;
    status(unsafe { WlanDeleteProfile(client.0, &id, PCWSTR(selected.as_ptr()), None) }, "忘记网络")
}

struct TemporaryProfile(Vec<u16>);

impl Drop for TemporaryProfile {
    fn drop(&mut self) {
        for unit in &mut self.0 { unsafe { std::ptr::write_volatile(unit, 0); } }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

fn temporary_profile(network: &Network, password: &str) -> Result<TemporaryProfile, String> {
    if network.ssid.is_empty() || network.ssid.len() > 32 || !network.connectable || network.profile.is_some() {
        return Err("请选择可用、尚未保存的无线网络。".into());
    }
    let (auth, cipher, key_type) = match network.mode {
        Mode::Open if password.is_empty() => ("open", "none", ""),
        Mode::Open => return Err("开放网络不接受密码。".into()),
        Mode::Wpa2Personal => {
            let key_type = if password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit()) {
                "networkKey"
            } else if (8..=63).contains(&password.len()) && password.bytes().all(|b| (32..=126).contains(&b)) {
                "passPhrase"
            } else {
                return Err("WPA2 密码需为 8 至 63 个可打印 ASCII 字符或 64 位十六进制密钥。".into());
            };
            ("WPA2PSK", "AES", key_type)
        }
        Mode::Unsupported => return Err("此安全类型需要 Windows 或组织提供的配置。".into()),
    };
    let ssid = ssid_hex(&network.ssid);
    let mut xml = TemporaryProfile(Vec::with_capacity(2048));
    xml.0.extend(format!(
        r#"<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>Luma-{ssid}</name><SSIDConfig><SSID><hex>{ssid}</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>manual</connectionMode><MSM><security><authEncryption><authentication>{auth}</authentication><encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>"#
    ).encode_utf16());
    if !key_type.is_empty() {
        xml.0.extend(format!("<sharedKey><keyType>{key_type}</keyType><protected>false</protected><keyMaterial>").encode_utf16());
        for byte in password.bytes() {
            match byte {
                b'&' => xml.0.extend("&amp;".encode_utf16()),
                b'<' => xml.0.extend("&lt;".encode_utf16()),
                b'>' => xml.0.extend("&gt;".encode_utf16()),
                _ => xml.0.push(u16::from(byte)),
            }
        }
        xml.0.extend("</keyMaterial></sharedKey>".encode_utf16());
    }
    xml.0.extend("</security></MSM></WLANProfile>".encode_utf16());
    xml.0.push(0);
    Ok(xml)
}

fn same_network(wanted: &Network, observed: &Network) -> bool {
    wanted.owner == observed.owner && wanted.ssid == observed.ssid
        && wanted.auth == observed.auth && wanted.cipher == observed.cipher && wanted.mode == observed.mode
}

fn eligible_new(id: GUID, selected: &Network, available: &[Network]) -> bool {
    id == selected.owner && selected.profile.is_none() && available.iter().any(|n|
        same_network(selected, n) && n.connectable && n.profile.is_none() && !n.connected)
}

pub fn connect_new(id: GUID, network: &Network, password: &str) -> Result<(), String> {
    if network.owner != id { return Err("所选无线网卡已变化，请刷新后重试。".into()); }
    let client = Client::open()?;
    client.require_radio(id)?;
    if !eligible_new(id, network, &client.nearby(id)?) {
        return Err("网络或安全类型已变化，请刷新后重新选择。".into());
    }
    {
        let xml = temporary_profile(network, password)?;
        client.connect(id, wlan_connection_mode_temporary_profile, &xml.0)?;
    }
    client.await_connection(id, |current| same_network(network, current))
}

#[cfg(test)]
fn sample(id: GUID, title: &str, signal: u32, auth: DOT11_AUTH_ALGORITHM, saved: Option<&str>, connected: bool) -> Network {
    let mut row = WLAN_AVAILABLE_NETWORK {
        wlanSignalQuality: signal,
        bNetworkConnectable: true.into(),
        dot11BssType: dot11_BSS_type_infrastructure,
        bSecurityEnabled: (auth != DOT11_AUTH_ALGO_80211_OPEN).into(),
        dot11DefaultAuthAlgorithm: auth,
        dot11DefaultCipherAlgorithm: if auth == DOT11_AUTH_ALGO_80211_OPEN {
            DOT11_CIPHER_ALGO_NONE
        } else { DOT11_CIPHER_ALGO_CCMP },
        ..Default::default()
    };
    row.dot11Ssid.uSSIDLength = title.len() as u32;
    row.dot11Ssid.ucSSID[..title.len()].copy_from_slice(title.as_bytes());
    if let Some(profile) = saved {
        row.dwFlags |= WLAN_AVAILABLE_NETWORK_HAS_PROFILE;
        for (dst, src) in row.strProfileName.iter_mut().zip(profile.encode_utf16()) { *dst = src; }
    }
    if connected { row.dwFlags |= WLAN_AVAILABLE_NETWORK_CONNECTED; }
    network(id, &row)
}

#[cfg(test)]
pub fn demo() -> Vec<Adapter> {
    let id = GUID::from_u128(42);
    let current = sample(id, "Luma Studio 5G", 96, DOT11_AUTH_ALGO_RSNA_PSK, Some("Luma Studio 5G"), true);
    vec![Adapter {
        id, name: "Wi-Fi 6E".into(),
        current: Some(current.clone()),
        nearby: vec![
            current,
            sample(id, "书房", 81, DOT11_AUTH_ALGO_RSNA_PSK, Some("书房 · 家庭"), false),
            sample(id, "Maple", 74, DOT11_AUTH_ALGO_RSNA_PSK, None, false),
            sample(id, "Guest", 52, DOT11_AUTH_ALGO_80211_OPEN, None, false),
            sample(id, "Office", 31, DOT11_AUTH_ALGO_RSNA, None, false),
        ],
        saved: vec!["Luma Studio 5G".into(), "书房 · 家庭".into(), "远方 · 图书馆".into()],
        warnings: vec![],
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wlan_simulated_radio_gates_cached_networks_per_adapter() {
        let on = WLAN_PHY_RADIO_STATE { dot11HardwareRadioState: dot11_radio_state_on,
            dot11SoftwareRadioState: dot11_radio_state_on, ..Default::default() };
        let hard_off = WLAN_PHY_RADIO_STATE { dot11HardwareRadioState: dot11_radio_state_off, ..on };
        let soft_off = WLAN_PHY_RADIO_STATE { dot11SoftwareRadioState: dot11_radio_state_off, ..on };
        assert!(require_enabled_radio(&[]).is_err());
        assert!(require_enabled_radio(&[Default::default()]).is_err());
        assert!(require_enabled_radio(&[hard_off, soft_off]).is_err());
        assert!(require_enabled_radio(&[hard_off, on]).is_ok());
    }

    #[test]
    fn wlan_simulated_nearby_does_not_truncate_or_merge_names() {
        let mut rows = [WLAN_AVAILABLE_NETWORK::default(); 32];
        for (i, row) in rows.iter_mut().enumerate() {
            row.dot11Ssid.uSSIDLength = 1;
            row.dot11Ssid.ucSSID[0] = b'A';
            row.wlanSignalQuality = (i * 3) as u32;
        }
        rows[2].dwFlags = WLAN_AVAILABLE_NETWORK_CONNECTED;
        let networks = available(GUID::from_u128(5), &rows);
        assert_eq!(networks.len(), rows.len());
        assert!(networks[0].connected);
        assert_eq!(networks[1].signal, 93);
        assert_eq!(networks.last().unwrap().signal, 0);
    }

    #[test]
    fn wlan_simulated_disconnect_requires_the_same_connection() {
        let adapter = demo().remove(0);
        let selected = adapter.current.unwrap();
        let mut current = selected.clone();
        current.signal = 24;
        assert!(can_disconnect(adapter.id, &selected, Some(&current)));
        assert!(!can_disconnect(GUID::from_u128(1), &selected, Some(&current)));
        assert!(!can_disconnect(adapter.id, &selected, None));
        current.profile = Some("同名网络的另一配置".into());
        assert!(!can_disconnect(adapter.id, &selected, Some(&current)));
        current = selected.clone();
        current.ssid = b"other".to_vec();
        assert!(!can_disconnect(adapter.id, &selected, Some(&current)));
        current = selected.clone();
        current.cipher = DOT11_CIPHER_ALGO_NONE.0;
        assert!(!can_disconnect(adapter.id, &selected, Some(&current)));
    }

    #[test]
    fn wlan_simulated_forget_rejects_uncertain_or_active_profiles() {
        let adapter = demo().remove(0);
        let current = adapter.current.as_ref();
        assert!(verify_inactive(wlan_interface_state_connected, current, &adapter.saved[0]).is_err());
        assert!(verify_inactive(wlan_interface_state_connected, current, &adapter.saved[1]).is_ok());
        assert!(verify_inactive(wlan_interface_state_connected, None, &adapter.saved[1]).is_err());
        assert!(verify_inactive(wlan_interface_state_disconnected, current, &adapter.saved[1]).is_err());
        assert!(verify_inactive(wlan_interface_state_disconnected, None, &adapter.saved[1]).is_ok());
        assert!(verify_inactive(wlan_interface_state_associating, None, &adapter.saved[1]).is_err());
    }

    #[test]
    fn wlan_simulated_offline_profiles_and_network_types() {
        let adapter = demo().remove(0);
        assert_eq!(adapter.current.as_ref(), adapter.nearby.first());
        assert!(adapter.nearby.iter().all(|n| n.profile.as_ref() != adapter.saved.last()));
        assert_ne!(adapter.nearby[1].name, adapter.nearby[1].profile.as_deref().unwrap());
        assert_eq!(adapter.nearby[2].mode, Mode::Wpa2Personal);
        assert_eq!(adapter.nearby[3].mode, Mode::Open);
        assert_eq!(adapter.nearby[4].mode, Mode::Unsupported);
        assert!(temporary_profile(&adapter.nearby[4], "").is_err());
        assert!(temporary_profile(&adapter.nearby[3], "").is_ok());
        assert!(temporary_profile(&adapter.nearby[3], "x").is_err());
    }

    #[test]
    fn wlan_simulated_same_ssid_does_not_cross_adapters_or_security_modes() {
        let a = demo().remove(0);
        let wanted = &a.nearby[2];
        let other = GUID::from_u128(43);
        assert!(eligible_new(a.id, wanted, &a.nearby));
        assert!(!eligible_new(other, wanted, &a.nearby));
        assert!(!eligible_new(a.id, wanted, &[sample(other, &wanted.name, 99, DOT11_AUTH_ALGO_RSNA_PSK, None, false)]));
        assert!(!eligible_new(a.id, wanted, &[sample(a.id, &wanted.name, 99, DOT11_AUTH_ALGO_80211_OPEN, None, false)]));
        let mut updated = wanted.clone();
        updated.profile = Some("saved".into());
        assert!(!eligible_new(a.id, wanted, &[updated]));
    }

    #[test]
    fn wlan_simulated_profile_is_scoped_and_exact() {
        let mut row = WLAN_PROFILE_INFO::default();
        let saved = "家庭 · 5G ";
        for (dst, src) in row.strProfileName.iter_mut().zip(saved.encode_utf16()) { *dst = src; }
        assert!(checked_profile(&[row], saved, false).is_ok());
        assert!(checked_profile(&[row], saved.trim(), true).is_err());
        assert!(checked_profile(&[row], "家庭\0", false).is_err());
        row.dwFlags = WLAN_PROFILE_GROUP_POLICY;
        assert!(checked_profile(&[row], saved, true).is_err());
        assert!(checked_profile(&[row], saved, false).is_ok());
    }

    #[test]
    fn wlan_simulated_temporary_profile_encodes_binary_ssid_and_escapes_text() {
        let mut n = demo().remove(0).nearby.remove(2);
        n.ssid = vec![0xff, b'<', 0, b'&'];
        assert!(temporary_profile(&n, &"x".repeat(7)).is_err());
        assert!(temporary_profile(&n, &"0".repeat(64)).is_ok());
        assert!(temporary_profile(&n, &"g".repeat(64)).is_err());
        let xml = temporary_profile(&n, &"<&>".repeat(4)).unwrap();
        let has = |part: &str| {
            let wide: Vec<_> = part.encode_utf16().collect();
            xml.0.windows(wide.len()).any(|w| w == wide)
        };
        assert!(has("<hex>FF3C0026</hex>"));
        assert!(has("&lt;&amp;&gt;"));
        assert!(has("<authentication>WPA2PSK</authentication>"));
        assert!(has("<connectionMode>manual</connectionMode>"));
        assert_eq!(xml.0.last(), Some(&0));
    }
}
