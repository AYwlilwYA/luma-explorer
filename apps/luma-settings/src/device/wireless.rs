use super::Control;
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Foundation::IPropertyValue;
use windows::Networking::Connectivity::NetworkInformation;
use windows::core::{GUID, HSTRING, Interface, Result};
use windows_collections::IIterable;

const WIFI: &str = "device/wifi/";
const BT: &str = "device/bt/";

pub(super) fn unavailable(message: &str) -> Vec<Control> {
    vec![
        Control::info("device/wifi/status/radio", "Wi-Fi", message),
        Control::info("device/bt/status/radio", "蓝牙", message),
    ]
}

fn radio_off(rows: &mut Vec<Control>, prefix: &str, title: &str) -> bool {
    let mut matches = rows.iter().filter(|r| r.id.starts_with(prefix));
    let Some(first) = matches.next() else {
        rows.push(Control::info(
            &format!("{prefix}status/radio"),
            title,
            "没有可用的无线开关",
        ));
        return false;
    };
    first.value == Ok(0) && first.max == 1 && matches.all(|r| r.value == Ok(0) && r.max == 1)
}

pub(super) fn append(rows: &mut Vec<Control>) {
    radio_off(rows, WIFI, "Wi-Fi");
    append_hotspot(rows);
    let off = radio_off(rows, BT, "蓝牙");
    bluetooth(rows, off);
}

fn hotspot_manager() -> Option<windows::Networking::NetworkOperators::NetworkOperatorTetheringManager> {
    use windows::Networking::NetworkOperators::NetworkOperatorTetheringManager;
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile).ok()
}

fn append_hotspot(rows: &mut Vec<Control>) {
    use windows::Networking::NetworkOperators::TetheringOperationalState;
    let Some(mgr) = hotspot_manager() else {
        return;
    };
    let state = mgr.TetheringOperationalState().unwrap_or(TetheringOperationalState::Unknown);
    let is_on = state == TetheringOperationalState::On;
    let ssid = mgr
        .GetCurrentAccessPointConfiguration()
        .ok()
        .and_then(|c| c.Ssid().ok())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let clients = mgr.ClientCount().unwrap_or(0);
    let max_clients = mgr.MaxClientCount().unwrap_or(8);
    let state_label = match state {
        TetheringOperationalState::On => format!("已开启  ·  已连接 {clients}/{max_clients} 台设备"),
        TetheringOperationalState::InTransition => "正在切换状态…".into(),
        _ => "已关闭  ·  与附近设备共享当前网络连接".into(),
    };
    let detail = if ssid.is_empty() {
        state_label
    } else {
        format!("{state_label}  ·  名称: {ssid}")
    };
    rows.push(Control::adjust(
        "device/wifi/hotspot",
        "移动热点",
        &detail,
        Ok(i32::from(is_on)),
        1,
        1,
    ));
}

pub(super) fn set_hotspot(on: bool) -> std::result::Result<i32, String> {
    let mgr = hotspot_manager().ok_or_else(|| "当前没有可用于共享的网络连接".to_string())?;
    let op = if on {
        mgr.StartTetheringAsync()
    } else {
        mgr.StopTetheringAsync()
    }
    .map_err(|_| "无法切换移动热点状态".to_string())?;
    let _ = op.join();
    Ok(i32::from(on))
}

fn display_name(text: HSTRING, fallback: &str) -> String {
    let mut name = text.to_string_lossy();
    name.retain(|c| !c.is_control());
    if name.trim().is_empty() {
        fallback.to_string()
    } else {
        name
    }
}

struct Paired {
    container: Option<GUID>,
    name: String,
    connected: Option<bool>,
}

fn merge(devices: &mut Vec<Paired>, item: Paired) {
    // 按设备容器合并同一设备的经典蓝牙和低功耗端点。
    if let Some(key) = item.container
        && key != GUID::zeroed()
        && let Some(old) = devices.iter_mut().find(|d| d.container == Some(key))
    {
        old.connected = match (old.connected, item.connected) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
        return;
    }
    devices.push(item);
}

fn paired(selector: HSTRING, devices: &mut Vec<Paired>) -> Result<()> {
    let connected = HSTRING::from("System.Devices.Aep.IsConnected");
    let container = HSTRING::from("System.Devices.Aep.ContainerId");
    let props = IIterable::<HSTRING>::from(vec![connected.clone(), container.clone()]);
    let found = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector, &props)?
        .join()?;
    for i in 0..found.Size()? {
        let device = found.GetAt(i)?;
        let property = |key: &HSTRING| {
            device
                .Properties()
                .ok()?
                .Lookup(key)
                .ok()?
                .cast::<IPropertyValue>()
                .ok()
        };
        merge(
            devices,
            Paired {
                container: property(&container).and_then(|value| value.GetGuid().ok()),
                name: display_name(device.Name().unwrap_or_default(), "蓝牙设备"),
                connected: property(&connected).and_then(|value| value.GetBoolean().ok()),
            },
        );
    }
    Ok(())
}

fn bluetooth(rows: &mut Vec<Control>, off: bool) {
    let mut devices = Vec::new();
    let mut failed = false;
    for selector in [
        BluetoothDevice::GetDeviceSelectorFromPairingState(true),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
    ] {
        if selector.and_then(|s| paired(s, &mut devices)).is_err() {
            failed = true;
        }
    }
    if failed || devices.is_empty() {
        let message = match (failed, devices.is_empty()) {
            (true, true) => "无法读取已配对设备",
            (true, false) => "部分蓝牙设备无法读取",
            _ => "暂无已配对的蓝牙设备",
        };
        rows.push(Control::info(
            "device/bt/status/list",
            "已配对设备",
            message,
        ));
    }
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.name.cmp(&b.name))
    });
    for (i, device) in devices.into_iter().enumerate() {
        let detail = match device.connected {
            _ if off => "已配对 · 蓝牙已关闭",
            Some(true) => "已连接",
            Some(false) => "已配对",
            None => "已配对 · 连接状态未知",
        };
        rows.push(Control::info(
            &format!("{BT}status/{i}"),
            &device.name,
            detail,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_endpoints_only_merge_by_nonempty_container() {
        let mut devices = Vec::new();
        let item = |container, connected| Paired {
            container,
            connected,
            name: "同名".to_owned(),
        };
        let key = Some(GUID::from_u128(42));
        merge(&mut devices, item(key, Some(false)));
        merge(&mut devices, item(key, None));
        assert_eq!(devices[0].connected, None);
        merge(&mut devices, item(key, Some(true)));
        merge(&mut devices, item(key, Some(false)));
        assert_eq!(devices[0].connected, Some(true));
        merge(&mut devices, item(None, None));
        merge(&mut devices, item(None, Some(false)));
        merge(&mut devices, item(Some(GUID::zeroed()), None));
        merge(&mut devices, item(Some(GUID::zeroed()), None));
        assert_eq!(devices.len(), 5);
    }

    #[test]
    fn radio_snapshot_contains_read_only_status() {
        let rows = super::super::read_radios();
        for prefix in [WIFI, BT] {
            let controls = rows
                .iter()
                .filter(|r| r.id.starts_with(prefix))
                .collect::<Vec<_>>();
            assert!(!controls.is_empty());
            let status = controls
                .iter()
                .filter(|c| c.id.starts_with(&format!("{prefix}status/")))
                .collect::<Vec<_>>();
            assert!(
                status
                    .iter()
                    .all(|c| c.min == c.max && !c.detail.is_empty())
            );
            if prefix == BT {
                assert!(!status.is_empty() || controls.iter().all(|r| r.value == Ok(0)));
            } else {
                assert!(controls.iter().all(|r| !r.id.contains("nearby_") && !r.id.ends_with("/rescan")));
            }
            println!(
                "{} switches={} status={} connected={} errors={}",
                prefix,
                controls.len() - status.len(),
                status.len(),
                status
                    .iter()
                    .filter(|r| r.detail.starts_with("已连接"))
                    .count(),
                status.iter().filter(|r| r.detail.contains("无法")).count()
            );
        }
    }
}
