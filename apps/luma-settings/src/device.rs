mod network;
mod system;
mod wireless;
pub(crate) mod wlan;
use crate::media::Control;
fn wide(raw: &[u16]) -> String {
    String::from_utf16_lossy(&raw[..raw.iter().position(|c| *c == 0).unwrap_or(raw.len())])
        .trim()
        .to_owned()
}
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::NetworkManagement::{
    IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2},
    Ndis::IfOperStatusUp,
};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::{
    WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    WindowsProgramming::DRIVE_FIXED,
};
use windows::core::PCWSTR;

struct Runtime;
impl Runtime {
    fn start() -> Result<Self, String> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| "无线设备服务未就绪")?;
        Ok(Self)
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

fn radio_state(r: &Radio) -> Result<i32, String> {
    match r.State() {
        Ok(RadioState::On) => Ok(1),
        Ok(RadioState::Off) => Ok(0),
        Ok(RadioState::Disabled) => Err("已由硬件开关或系统策略禁用".into()),
        _ => Err("无法读取无线电状态".into()),
    }
}

fn radios(request: Option<(&str, i32)>) -> Result<Vec<Control>, String> {
    let all = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(|_| "无法枚举无线设备")?;
    let mut rows = Vec::new();
    for r in all {
        let (kind, label) = match r.Kind() {
            Ok(RadioKind::WiFi) => ("wifi", "Wi-Fi"),
            Ok(RadioKind::Bluetooth) => ("bt", "蓝牙"),
            _ => continue,
        };
        let name = r
            .Name()
            .map(|s| s.to_string_lossy())
            .unwrap_or_else(|_| label.into());
        let key = format!("device/{kind}/{name}");
        if let Some((id, value)) = request {
            if id != key {
                continue;
            }
            if radio_state(&r)? != value {
                let target = if value == 1 {
                    RadioState::On
                } else {
                    RadioState::Off
                };
                let access = Radio::RequestAccessAsync()
                    .and_then(|op| op.join())
                    .map_err(|_| "系统未授予无线控制权限")?;
                if access != RadioAccessStatus::Allowed {
                    return Err("系统策略禁止控制此设备".into());
                }
                let status = r
                    .SetStateAsync(target)
                    .and_then(|op| op.join())
                    .map_err(|_| "无线设备未接受操作")?;
                if status != RadioAccessStatus::Allowed {
                    return Err("系统拒绝了开关操作".into());
                }
                for _ in 0..12 {
                    if radio_state(&r)? == value {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(80));
                }
                if radio_state(&r)? != value {
                    return Err("状态未改变，请刷新后重试".into());
                }
            }
            rows.push(Control::adjust(&key, label, &name, radio_state(&r), 1, 1));
            break;
        }
        rows.push(Control::adjust(&key, label, &name, radio_state(&r), 1, 1));
    }
    Ok(rows)
}

fn rate(n: u64) -> String {
    match n {
        0 | u64::MAX => "未知速率".into(),
        1_000_000_000.. => format!("{:.1} Gbps", n as f64 / 1e9),
        _ => format!("{:.0} Mbps", n as f64 / 1e6),
    }
}

struct Interfaces(*mut MIB_IF_TABLE2);
impl Drop for Interfaces {
    fn drop(&mut self) {
        unsafe {
            FreeMibTable(self.0.cast());
        }
    }
}

fn connections(out: &mut Vec<Control>, virtuals: &mut Vec<Control>) {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            out.push(Control::info(
                "device/net",
                "网络适配器",
                "无法读取连接状态",
            ));
            return;
        }
        let _guard = Interfaces(t);
        let mut details = network::addresses();
        let count = (*t).NumEntries as usize;
        let entries = std::slice::from_raw_parts((*t).Table.as_ptr(), count);
        let mut active = 0;
        for row in entries {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if row.OperStatus != IfOperStatusUp || row.Type == 24 || flags & FILTER != 0 {
                continue;
            }
            let name = String::from_utf16_lossy(
                &row.Alias[..row
                    .Alias
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(row.Alias.len())],
            );
            let detail = format!(
                "已连接  ·  接收 {}  ·  发送 {}",
                rate(row.ReceiveLinkSpeed),
                rate(row.TransmitLinkSpeed)
            );
            let list = if flags & HARDWARE != 0 {
                &mut *out
            } else {
                &mut *virtuals
            };
            list.push(Control::info(
                &format!("device/if/{}", row.InterfaceIndex),
                &name,
                &detail,
            ));
            let id = format!("device/if/{}/", row.InterfaceIndex);
            let mut info = |key: &str, title: &str, value: &str| {
                list.push(Control::info(&format!("{id}{key}"), title, value))
            };
            info("alias", "连接名称", &name);
            info("name", "网络适配器", &wide(&row.Description));
            info("rate", "链路速度", &detail);
            info("mtu", "最大传输单元", &format!("{} 字节", row.Mtu));
            if let Some(addresses) = details.remove(&row.InterfaceIndex) {
                for (i, (title, value)) in addresses.iter().enumerate() {
                    info(&format!("address{i}"), title, value);
                }
            } else {
                info(
                    "unavailable",
                    "IP 配置",
                    "无法读取地址或连接已变化，按 F5 刷新",
                );
            }
            active += 1;
        }
        if active == 0 {
            out.push(Control::info(
                "device/net",
                "网络适配器",
                "没有已连接的网络适配器",
            ));
        }
    }
}

fn disks(out: &mut Vec<Control>) {
    let drives = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if drives & (1 << i) == 0 {
            continue;
        }
        let letter = char::from(b'A' + i);
        let path = [letter as u16, 58, 92, 0];
        let (mut free, mut total) = (0, 0);
        unsafe {
            if GetDriveTypeW(PCWSTR(path.as_ptr())) != DRIVE_FIXED {
                continue;
            }
            if GetDiskFreeSpaceExW(
                PCWSTR(path.as_ptr()),
                Some(&mut free),
                Some(&mut total),
                None,
            )
            .is_err()
                || total == 0
            {
                continue;
            }
        }
        let gib = 1073741824.0;
        let detail = format!(
            "可用 {:.1} GiB  /  共 {:.1} GiB  ·  已用 {:.0}%",
            free as f64 / gib,
            total as f64 / gib,
            100.0 * (total.saturating_sub(free) as f64 / total as f64)
        );
        out.push(Control::info(
            &format!("device/disk/{letter}"),
            &format!("本地磁盘 ({letter}:)"),
            &detail,
        ));
        let mut name = [0u16; 261];
        let mut fs = [0u16; 261];
        let mut info = |key: &str, title: &str, value: &str| {
            out.push(Control::info(
                &format!("device/disk/{letter}/{key}"),
                title,
                value,
            ))
        };
        let mut title = format!("{letter}:");
        if unsafe {
            GetVolumeInformationW(
                PCWSTR(path.as_ptr()),
                Some(&mut name),
                None,
                None,
                None,
                Some(&mut fs),
            )
        }
        .is_ok()
        {
            let label = wide(&name);
            if !label.is_empty() {
                title.push_str(&format!("  ·  {label}"));
            }
            info("name", "驱动器", &title);
            info("fs", "文件系统", &wide(&fs));
        } else {
            info("name", "驱动器", &title);
        }
        for (key, label, bytes) in [
            ("free", "可用空间", free),
            ("used", "已用空间", total.saturating_sub(free)),
            ("total", "总容量", total),
        ] {
            info(
                key,
                label,
                &format!("{:.2} GiB  ·  {bytes} 字节", bytes as f64 / gib),
            );
        }
    }
}

#[cfg(test)]
static FIXTURE_RADIO:std::sync::atomic::AtomicI32=std::sync::atomic::AtomicI32::new(1);
#[cfg(test)]
static FIXTURE_AP:std::sync::atomic::AtomicI32=std::sync::atomic::AtomicI32::new(0);

pub fn read_radios() -> Vec<Control> {
    #[cfg(test)]
    if std::env::var("LUMA_SETTINGS_DEMO").as_deref()==Ok("guest-fixture"){
        use std::sync::atomic::Ordering::SeqCst;
        return vec![
            Control::adjust("device/wifi/lab","Wi-Fi","WLAN 4",Ok(FIXTURE_RADIO.load(SeqCst)),1,1),
            Control::adjust("device/wifi/hotspot","移动热点","与附近设备共享当前网络连接",Ok(FIXTURE_AP.load(SeqCst)),1,1)
        ];
    }
    let _rt = match Runtime::start() {
        Ok(rt) => rt,
        Err(e) => return wireless::unavailable(&e),
    };
    let mut rows = radios(None).unwrap_or_else(|e| wireless::unavailable(&e));
    wireless::append(&mut rows);
    rows
}
pub fn details() -> Vec<Control> {
    let mut rows = Vec::new();
    system::about(&mut rows);
    let mut virtuals = Vec::new();
    connections(&mut rows, &mut virtuals);
    disks(&mut rows);
    rows.extend(virtuals);
    rows
}

pub fn write(id: &str, value: i32) -> Result<i32, String> {
    #[cfg(test)]
    if std::env::var("LUMA_SETTINGS_DEMO").as_deref()==Ok("guest-fixture"){
        let flag=match id{"device/wifi/lab"=>&FIXTURE_RADIO,"device/wifi/hotspot"=>&FIXTURE_AP,_=>return Err("未知模拟设备".into())};
        std::thread::sleep(std::time::Duration::from_millis(1600));
        flag.store(value,std::sync::atomic::Ordering::SeqCst);
        return Ok(value);
    }
    if id == "device/wifi/hotspot" && (0..=1).contains(&value) {
        let _rt = Runtime::start()?;
        return wireless::set_hotspot(value != 0);
    }
    if !(0..=1).contains(&value)
        || id == "device/wifi/rescan"
        || id.starts_with("device/wifi/status/")
        || id.starts_with("device/bt/status/")
        || !(id.starts_with("device/wifi/") || id.starts_with("device/bt/"))
    {
        return Err("该项只读或取值无效".into());
    }
    let _rt = Runtime::start()?;
    radios(Some((id, value)))?
        .pop()
        .ok_or_else(|| "找不到对应的无线设备，请刷新".to_string())?
        .value
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_only_snapshot_has_consistent_details() {
        let snapshot = details();
        assert!(snapshot.iter().all(|r| r.max == r.min));
        assert!(
            snapshot
                .iter()
                .any(|r| r.id == "about/arch" && !r.detail.is_empty())
        );
        let mut counts = [0usize; 4];
        for c in &snapshot {
            if c.id.starts_with("about/") {
                counts[0] += 1;
            }
            if c.id.ends_with("/alias") {
                counts[1] += 1;
            }
            if c.id.contains("/address") {
                counts[2] += 1;
            }
            if c.id.ends_with("/total") {
                counts[3] += 1;
            }
            if let Some((prefix, _)) = c.id.rsplit_once('/')
                && prefix.starts_with("device/")
                && prefix.split('/').count() == 3
            {
                assert!(snapshot.iter().any(|r| r.id == prefix));
            }
        }
        println!(
            "about={} adapters={} addresses={} disks={}",
            counts[0], counts[1], counts[2], counts[3]
        );
    }
    #[test]
    fn read_only_devices_reject_writes() {
        assert!(write("device/disk/C", 1).is_err());
        assert!(write("device/wifi/test", 2).is_err());
        assert!(write("device/wifi/status/0", 1).is_err());
        assert!(write("device/bt/status/0", 0).is_err());
        assert_eq!(rate(2_500_000_000), "2.5 Gbps");
        assert_eq!(rate(u64::MAX), "未知速率");
    }
}
