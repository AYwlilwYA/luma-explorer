//! 蓝牙列表以已配对端点为准。设备节点只补充电量，不推断连接和配对状态。
use super::quick_flyout::QuickFlyoutEntry as Entry;
use std::time::Duration;
use windows::Devices::{
    Bluetooth::{BluetoothDevice, BluetoothLEDevice},
    Enumeration::DeviceInformation,
    Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
};
use windows::Foundation::IPropertyValue;
use windows::Win32::Devices::Bluetooth::*;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::{GUID, HSTRING, Interface};
use windows_collections::IIterable;

// 所有 WinRT 等待均在后台且有上限，服务挂起时允许再次刷新。
macro_rules! complete {
    ($op:expr,$secs:expr) => {{
        let op = $op;
        let until = std::time::Instant::now() + Duration::from_secs($secs);
        loop {
            match op.Status() {
                Ok(s) if s.0 == 0 => {
                    if std::time::Instant::now() >= until {
                        let _ = op.Cancel();
                        break Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                            0x800705B4u32 as i32,
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(12));
                }
                Ok(_) => break op.GetResults(),
                Err(e) => break Err(e),
            }
        }
    }};
}

struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

fn runtime() -> Option<Runtime> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
        .ok()
        .map(|_| Runtime)
}

fn radio_states(radios: &[Radio]) -> Option<bool> {
    let mut all_off = !radios.is_empty();
    for radio in radios {
        match radio.State() {
            Ok(RadioState::On) => return Some(true),
            Ok(RadioState::Off | RadioState::Disabled) => {}
            _ => all_off = false,
        }
    }
    all_off.then_some(false)
}

// 调用方只在后台读取。写入结束后重新读取所有适配器。
pub fn radio(request: Option<bool>) -> Result<bool, &'static str> {
    let _runtime = runtime().ok_or("蓝牙服务不可用")?;
    let radios: Vec<_> = Radio::GetRadiosAsync()
        .and_then(|op| complete!(op, 2))
        .map_err(|_| "无法读取蓝牙")?
        .into_iter()
        .filter(|r| r.Kind().ok() == Some(RadioKind::Bluetooth))
        .collect();
    if radios.is_empty() {
        return Err("未检测到蓝牙适配器");
    }
    if let Some(on) = request {
        let target = if on { RadioState::On } else { RadioState::Off };
        if Radio::RequestAccessAsync()
            .and_then(|op| complete!(op, 4))
            .ok()
            != Some(RadioAccessStatus::Allowed)
        {
            return Err("系统未允许切换蓝牙");
        }
        for r in &radios {
            if r.State().ok() == Some(target) {
                continue;
            }
            if r.SetStateAsync(target).and_then(|op| complete!(op, 4)).ok()
                != Some(RadioAccessStatus::Allowed)
            {
                return Err("蓝牙开关未响应");
            }
        }
        for _ in 0..15 {
            if radios.iter().all(|r| r.State().ok() == Some(target)) {
                return Ok(on);
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        return Err("蓝牙状态未改变");
    }
    radio_states(&radios).ok_or("蓝牙状态未知")
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub enabled: Option<bool>,
    pub name: Option<String>,
    pub discoverable: Option<bool>,
    pub devices: Vec<Device>,
    pub partial: bool,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub protocol: &'static str,
    pub can_unpair: bool,
    pub container: Option<GUID>,
    pub addresses: Vec<String>,
    pub name: String,
    pub audio_link: bool,
    pub connected: Option<bool>,
    pub battery: Option<u8>,
}

fn merge(out: &mut Vec<Device>, mut d: Device) {
    if let Some(prev) = out.iter_mut().find(|p| {
        p.id == d.id
            || d.container
                .is_some_and(|g| g != GUID::zeroed() && p.container == Some(g))
            || d.addresses.iter().any(|a| p.addresses.contains(a))
    }) {
        prev.connected = match (prev.connected, d.connected) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
        if d.can_unpair && !prev.can_unpair {
            prev.id = d.id.clone();
            prev.container = d.container;
        }
        if prev.protocol != d.protocol {
            prev.protocol = "经典 + BLE";
        }
        prev.can_unpair |= d.can_unpair;
        prev.battery = prev.battery.or(d.battery);
        prev.addresses.append(&mut d.addresses);
    } else {
        out.push(d);
    }
}

fn paired(
    selector: HSTRING,
    protocol: &'static str,
    out: &mut Vec<Device>,
    handles: &mut Vec<(String, DeviceInformation)>,
) -> windows::core::Result<()> {
    let connected = HSTRING::from("System.Devices.Aep.IsConnected");
    let container = HSTRING::from("System.Devices.Aep.ContainerId");
    let address = HSTRING::from("System.Devices.Aep.DeviceAddress");
    let battery = HSTRING::from("System.Devices.BatteryLife");
    let props = IIterable::from(vec![
        connected.clone(),
        container.clone(),
        address.clone(),
        battery.clone(),
    ]);
    let devices = complete!(
        DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector, &props)?,
        3
    )?;
    for i in 0..devices.Size()? {
        let dev = devices.GetAt(i)?;
        let prop = |k: &HSTRING| {
            dev.Properties()
                .ok()?
                .Lookup(k)
                .ok()?
                .cast::<IPropertyValue>()
                .ok()
        };
        let addresses = prop(&address)
            .and_then(|p| p.GetString().ok())
            .map(|s| {
                s.to_string_lossy()
                    .replace([':', '-'], "")
                    .to_ascii_uppercase()
            })
            .filter(|s| {
                s.len() == 12 && s.chars().all(|c| c.is_ascii_hexdigit()) && s != "000000000000"
            })
            .into_iter()
            .collect();
        let name = dev.Name().unwrap_or_default().to_string_lossy();
        let container = prop(&container)
            .and_then(|p| p.GetGuid().ok())
            .filter(|g| *g != GUID::zeroed());
        let id = if let Some(g) = container {
            format!("bt:{g:?}")
        } else {
            format!("bt:{}", dev.Id()?.to_string_lossy())
        };
        let can_unpair = dev.Pairing().and_then(|p| p.IsPaired()).unwrap_or(false);
        if can_unpair {
            handles.push((id.clone(), dev.clone()));
        }
        merge(
            out,
            Device {
                id,
                container,
                protocol,
                can_unpair,
                addresses,
                name: if name.trim().is_empty() {
                    "蓝牙设备".into()
                } else {
                    name
                },
                audio_link: false,
                connected: prop(&connected).and_then(|p| p.GetBoolean().ok()),
                battery: prop(&battery)
                    .and_then(|p| p.GetUInt8().ok())
                    .filter(|&b| b <= 100),
            },
        );
    }
    Ok(())
}

fn classic(inquiry: bool) -> Vec<Device> {
    let mut out = Vec::new();
    unsafe {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: (!inquiry).into(),
            fReturnConnected: (!inquiry).into(),
            fReturnUnknown: inquiry.into(),
            fIssueInquiry: inquiry.into(),
            cTimeoutMultiplier: 2,
            ..Default::default()
        };
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if let Ok(h) = BluetoothFindFirstDevice(&params, &mut info) {
            loop {
                let n = info
                    .szName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(info.szName.len());
                let name = String::from_utf16_lossy(&info.szName[..n]);
                if !name.trim().is_empty()
                    && (!inquiry || !(info.fAuthenticated.as_bool() || info.fConnected.as_bool()))
                {
                    let addr = format!("{:012X}", info.Address.Anonymous.ullLong);
                    out.push(Device {
                        id: format!("bt:{addr}"),
                        protocol: "经典",
                        name,
                        addresses: vec![addr],
                        connected: Some(info.fConnected.as_bool()),
                        ..Default::default()
                    });
                }
                if BluetoothFindNextDevice(h, &mut info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(h);
        }
    }
    out
}

fn section(id: &str, label: &str) -> Entry {
    Entry {
        id: format!("sec:bt_{id}"),
        title: label.into(),
        active: false,
        wifi: None,
        subtitle: String::new(),
        secondary_action: None,
    }
}

fn rows(mut devices: Vec<Device>, nearby: Vec<Device>, failed: bool) -> Vec<Entry> {
    let mut rows = Vec::new();
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.name.cmp(&b.name))
    });
    for (status, key, title, caption) in [
        (Some(true), "connected", "已连接", "已连接"),
        (Some(false), "paired", "已配对", "未连接"),
        (None, "unknown", "状态未知", "已配对 · 连接状态未知"),
    ] {
        let mut first = true;
        for d in devices.iter().filter(|d| d.connected == status) {
            if first {
                rows.push(section(key, title));
                first = false;
            }
            let active = status == Some(true);
            let subtitle = match d.battery {
                Some(b) if active => format!("已连接 · 电量 {b}%"),
                _ => caption.to_owned(),
            };
            rows.push(Entry {
                id: d.id.clone(),
                title: d.name.clone(),
                subtitle,
                active,
                wifi: None,
                secondary_action: link_label(d).map(str::to_owned),
            });
        }
    }
    if failed {
        rows.push(section(
            "missing",
            if devices.is_empty() {
                "无法读取已配对设备"
            } else {
                "部分设备状态不可用"
            },
        ));
    }
    let mut first = true;
    for d in nearby {
        if devices
            .iter()
            .any(|a| a.addresses.iter().any(|addr| d.addresses.contains(addr)))
        {
            continue;
        }
        if first {
            rows.push(section("nearby", "附近的设备"));
            first = false;
        }
        rows.push(Entry {
            id: format!("bt_new:{}", d.id),
            title: d.name,
            subtitle: "未配对".into(),
            active: false,
            wifi: None,
            secondary_action: Some("管理".into()),
        });
    }
    if rows.is_empty() {
        rows.push(section("empty", "暂无蓝牙设备"));
    }
    rows
}

fn endpoints(handles: &mut Vec<(String, DeviceInformation)>) -> (Vec<Device>, bool) {
    let mut devices = Vec::new();
    let classic_failed = BluetoothDevice::GetDeviceSelectorFromPairingState(true)
        .and_then(|s| paired(s, "经典", &mut devices, handles))
        .is_err();
    if classic_failed {
        for d in classic(false) {
            merge(&mut devices, d);
        }
    }
    let ble_failed = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)
        .and_then(|s| paired(s, "BLE", &mut devices, handles))
        .is_err();
    (devices, classic_failed || ble_failed)
}

fn local_info() -> (Option<String>, Option<bool>) {
    unsafe {
        let params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut handle = Default::default();
        let Ok(search) = BluetoothFindFirstRadio(&params, &mut handle) else {
            return (None, None);
        };
        let _ = BluetoothFindRadioClose(search);
        let mut info = BLUETOOTH_RADIO_INFO {
            dwSize: size_of::<BLUETOOTH_RADIO_INFO>() as u32,
            ..Default::default()
        };
        let ok = BluetoothGetRadioInfo(handle, &mut info) == 0;
        let discoverable = ok.then(|| BluetoothIsDiscoverable(Some(handle)).as_bool());
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        let length = info
            .szName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szName.len());
        (
            (ok && length > 0).then(|| String::from_utf16_lossy(&info.szName[..length])),
            discoverable,
        )
    }
}

// 只读取当前存在且地址与已连接端点相符的节点，避免读取历史电量。
fn supplement_battery(devices: &mut [Device]) {
    if !devices
        .iter()
        .any(|d| d.connected == Some(true) && d.battery.is_none())
    {
        return;
    }
    use windows::Win32::Foundation::DEVPROPKEY;
    #[link(name = "cfgmgr32")]
    unsafe extern "system" {
        fn CM_Get_Device_ID_List_SizeW(len: *mut u32, filter: *const u16, flags: u32) -> u32;
        fn CM_Get_Device_ID_ListW(filter: *const u16, out: *mut u16, len: u32, flags: u32) -> u32;
        fn CM_Locate_DevNodeW(node: *mut u32, id: *const u16, flags: u32) -> u32;
        fn CM_Get_DevNode_PropertyW(
            node: u32,
            key: *const DEVPROPKEY,
            ty: *mut u32,
            val: *mut u8,
            len: *mut u32,
            flags: u32,
        ) -> u32;
    }
    let key = DEVPROPKEY {
        fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
        pid: 2,
    };
    unsafe {
        for filter in ["BTHLE", "BTHENUM", "BTH"] {
            let name: Vec<u16> = filter.encode_utf16().chain([0]).collect();
            let mut n = 0;
            if CM_Get_Device_ID_List_SizeW(&mut n, name.as_ptr(), 1) != 0
                || !(2..=1048576).contains(&n)
            {
                continue;
            }
            let mut ids = vec![0u16; n as usize];
            if CM_Get_Device_ID_ListW(name.as_ptr(), ids.as_mut_ptr(), n, 1) != 0 {
                continue;
            }
            for id in ids.split_inclusive(|c| *c == 0) {
                if id.last() != Some(&0) {
                    continue;
                }
                let path = String::from_utf16_lossy(id).to_ascii_uppercase();
                let Some(addr) = path.split("\\DEV_").nth(1).and_then(|s| s.get(..12)) else {
                    continue;
                };
                let Some(d) = devices.iter_mut().find(|d| {
                    d.connected == Some(true)
                        && d.battery.is_none()
                        && d.addresses.iter().any(|a| a == addr)
                }) else {
                    continue;
                };
                let (mut node, mut ty, mut value, mut len) = (0, 0, 0, 1);
                if CM_Locate_DevNodeW(&mut node, id.as_ptr(), 0) == 0
                    && CM_Get_DevNode_PropertyW(node, &key, &mut ty, &mut value, &mut len, 0) == 0
                    && ty == 3
                    && len == 1
                    && value <= 100
                {
                    d.battery = Some(value);
                }
            }
        }
    }
}

pub fn link_label(device: &Device) -> Option<&'static str> {
    if !device.audio_link {
        return None;
    }
    Some(if device.connected? {
        "断开"
    } else {
        "连接"
    })
}

// 同一耳机可能同时有立体声、通话及录音端点。仅按设备容器匹配。
fn audio_nodes(target: Option<GUID>) -> Vec<(GUID, windows::Win32::Media::Audio::IMMDevice, bool)> {
    use windows::Win32::{
        Devices::FunctionDiscovery::PKEY_Device_ContainerId,
        Media::Audio::*,
        System::Com::{StructuredStorage::*, *},
    };
    let mut out = Vec::new();
    unsafe {
        let Ok(manager) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let Ok(list) = manager.EnumAudioEndpoints(
            eAll,
            DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0),
        ) else {
            return out;
        };
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(dev) = list.Item(i) else { continue };
            let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
                continue;
            };
            let Ok(mut prop) = store.GetValue(&PKEY_Device_ContainerId) else {
                continue;
            };
            let id = PropVariantToGUID(&prop);
            let _ = PropVariantClear(&mut prop);
            let Ok(id) = id else { continue };
            if id == GUID::zeroed() || target.is_some_and(|t| t != id) {
                continue;
            }
            let Ok(state) = dev.GetState() else { continue };
            out.push((id, dev, state == DEVICE_STATE_ACTIVE));
        }
    }
    out
}

fn request_audio(id: GUID, connect: bool) -> Result<(), &'static str> {
    use windows::Win32::{
        Media::{Audio::*, KernelStreaming::*},
        System::Com::*,
    };
    let mut sent = false;
    let mut seen = std::collections::HashSet::new();
    unsafe {
        let manager: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|_| "音频服务不可用")?;
        for (_, device, _) in audio_nodes(Some(id)) {
            let Ok(topology) = device.Activate::<IDeviceTopology>(CLSCTX_ALL, None) else {
                continue;
            };
            for i in 0..topology.GetConnectorCount().unwrap_or(0) {
                let Ok(pin) = topology.GetConnector(i) else {
                    continue;
                };
                let Ok(path) = pin.GetDeviceIdConnectedTo() else {
                    continue;
                };
                let key = path.to_string();
                CoTaskMemFree(Some(path.0.cast()));
                let Ok(key) = key else { continue };
                if !seen.insert(key.clone()) {
                    continue;
                }
                let Ok(filter) = manager.GetDevice(&HSTRING::from(key)) else {
                    continue;
                };
                let Ok(control) = filter.Activate::<IKsControl>(CLSCTX_ALL, None) else {
                    continue;
                };
                let mut req = KSIDENTIFIER::default();
                req.Anonymous.Anonymous = KSIDENTIFIER_0_0 {
                    Set: KSPROPSETID_BtAudio,
                    Id: if connect {
                        KSPROPERTY_ONESHOT_RECONNECT
                    } else {
                        KSPROPERTY_ONESHOT_DISCONNECT
                    }
                    .0 as u32,
                    Flags: KSPROPERTY_TYPE_GET,
                };
                let mut bytes = 0;
                let result = control.KsProperty(
                    &req,
                    std::mem::size_of_val(&req) as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut bytes,
                );
                tracing::debug!(target:"platform_win32::bluetooth",connect,code=?result.as_ref().err().map(|e|e.code().0),"音频连接请求");
                sent |= result.is_ok();
            }
        }
    }
    if sent {
        Ok(())
    } else {
        Err("设备驱动不支持此操作，或设备已移除")
    }
}

pub fn set_audio_link(key: &str, connect: bool) -> Result<(), &'static str> {
    let _runtime = runtime().ok_or("蓝牙服务不可用")?;
    let device = snapshot()
        .devices
        .into_iter()
        .find(|d| d.id == key && d.audio_link)
        .ok_or("未找到对应的蓝牙音频设备")?;
    if device.connected == Some(connect) {
        return Ok(());
    }
    let id = device.container.ok_or("设备标识不可用")?;
    request_audio(id, connect)?;
    for _ in 0..32 {
        std::thread::sleep(Duration::from_millis(250));
        let nodes = audio_nodes(Some(id));
        if !nodes.is_empty() && nodes.iter().any(|n| n.2) == connect {
            return Ok(());
        }
    }
    Err(if connect {
        "连接超时，请检查设备电源和距离"
    } else {
        "设备仍在连接，请重试"
    })
}

pub fn snapshot() -> Snapshot {
    let _runtime = runtime();
    let enabled = radio(None).ok();
    let (name, discoverable) = local_info();
    let (mut devices, partial) = endpoints(&mut Vec::new());
    if enabled == Some(false) {
        for d in &mut devices {
            d.connected = Some(false);
        }
    }
    for d in &mut devices {
        if d.connected != Some(true) {
            d.battery = None;
        }
    }
    if enabled != Some(false) {
        for (id, _, active) in audio_nodes(None) {
            if let Some(d) = devices.iter_mut().find(|d| d.container == Some(id)) {
                d.connected = Some(active || (d.audio_link && d.connected == Some(true)));
                d.audio_link = true;
            }
        }
    }
    supplement_battery(&mut devices);
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.name.cmp(&b.name))
    });
    Snapshot {
        enabled,
        name,
        discoverable,
        devices,
        partial,
    }
}

pub fn unpair(id: &str) -> Result<(), &'static str> {
    use windows::Devices::Enumeration::DeviceUnpairingResultStatus as Status;
    let _runtime = runtime().ok_or("蓝牙服务不可用")?;
    let mut handles = Vec::new();
    let _ = endpoints(&mut handles);
    let mut found = false;
    for (_, dev) in handles.into_iter().filter(|(key, _)| key == id) {
        found = true;
        let pairing = dev.Pairing().map_err(|_| "无法读取配对状态")?;
        if pairing.IsPaired().ok() == Some(false) {
            continue;
        }
        let status = pairing
            .UnpairAsync()
            .and_then(|op| complete!(op, 8))
            .and_then(|r| r.Status());
        if !matches!(status, Ok(Status::Unpaired | Status::AlreadyUnpaired)) {
            return Err("无法取消配对，请刷新后重试");
        }
    }
    if !found {
        return Err("设备已变化，请刷新后重试");
    }
    let (devices, partial) = endpoints(&mut Vec::new());
    if devices.iter().any(|d| d.id == id) || partial {
        return Err("尚未确认取消配对，请刷新设备列表");
    }
    Ok(())
}

pub fn list(inquiry: bool) -> Vec<Entry> {
    list_with_radio(inquiry).1
}

pub fn list_with_radio(inquiry: bool) -> (Option<bool>, Vec<Entry>) {
    let snap = snapshot();
    if snap.enabled == Some(false) {
        return (snap.enabled, vec![section("off", "蓝牙已关闭")]);
    }
    let nearby = if inquiry && snap.enabled == Some(true) {
        classic(true)
    } else {
        Vec::new()
    };
    tracing::debug!(target:"platform_win32::bluetooth",paired=snap.devices.len(),nearby=nearby.len(),partial=snap.partial,"蓝牙设备回读");
    (snap.enabled, rows(snap.devices, nearby, snap.partial))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(id: &str, connected: Option<bool>) -> Device {
        Device {
            id: id.into(),
            name: "同名设备".into(),
            connected,
            battery: Some(94),
            ..Default::default()
        }
    }
    #[test]
    fn bt157_distinguishes_unknown_and_keeps_duplicate_names() {
        let mut out = Vec::new();
        for dev in [
            sample("a", None),
            sample("b", Some(false)),
            sample("c", Some(true)),
        ] {
            merge(&mut out, dev);
        }
        let result = rows(out, vec![], false);
        let devices: Vec<_> = result
            .iter()
            .filter(|e| !e.id.starts_with("sec:"))
            .collect();
        assert_eq!(devices.len(), 3);
        assert!(devices[0].active && devices[0].subtitle.contains("94%"));
        assert_eq!(devices[1].subtitle, "未连接");
        assert_eq!(devices[2].subtitle, "已配对 · 连接状态未知");
        assert!(devices.iter().all(|e| e.secondary_action.is_none()));
        assert!(!result.iter().any(|e| e.id.contains("nearby")));
    }
    #[test]
    fn bt162_audio_link_only_for_known_audio_endpoints() {
        let mut dev = sample("a", Some(false));
        assert_eq!(link_label(&dev), None);
        dev.audio_link = true;
        assert_eq!(link_label(&dev), Some("连接"));
        dev.connected = Some(true);
        assert_eq!(link_label(&dev), Some("断开"));
        dev.connected = None;
        assert_eq!(link_label(&dev), None);
    }
    #[test]
    fn bt157_merge_uses_real_connection_evidence() {
        let mut out = vec![sample("a", Some(false))];
        merge(&mut out, sample("a", None));
        assert_eq!(out[0].connected, None);
        merge(&mut out, sample("a", Some(true)));
        assert_eq!(out[0].connected, Some(true));
        assert_eq!(out.len(), 1);
        assert_eq!(rows(vec![], vec![], false).len(), 1);
    }
}
