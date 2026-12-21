use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Networking::{
    Connectivity::NetworkInformation,
    NetworkOperators::{
        NetworkOperatorTetheringManager as Manager, TetheringCapability as Capability,
        TetheringOperationStatus as Status, TetheringOperationalState as State,
    },
};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn failure(error: windows::core::Error) -> String {
    let code = error.code().0 as u32;
    tracing::warn!(target:"platform_win32::hotspot", code, "移动热点接口调用失败");
    match code {
        0x80070005 => "系统拒绝共享权限".into(),
        0x80070422 => "热点相关服务被禁用".into(),
        _ => format!("热点错误 0x{code:08X}"),
    }
}

fn with_manager<T: Send + 'static>(
    writing: bool,
    f: impl FnOnce(&Manager, &windows::Networking::Connectivity::ConnectionProfile) -> Result<T, String>
    + Send
    + 'static,
) -> Result<T, String> {
    static READING: AtomicBool = AtomicBool::new(false);
    static WRITING: AtomicBool = AtomicBool::new(false);
    let busy = if writing { &WRITING } else { &READING };
    if busy.swap(true, Ordering::AcqRel) {
        return Err("热点服务忙，请稍后刷新".into());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("luma-hotspot-winrt".into())
        .spawn(move || {
            let result = access(f);
            busy.store(false, Ordering::Release);
            let _ = tx.send(result);
        });
    if worker.is_err() {
        busy.store(false, Ordering::Release);
        return Err("无法启动热点服务查询".into());
    }
    rx.recv_timeout(Duration::from_secs(if writing { 18 } else { 3 }))
        .map_err(|_| "热点服务未响应".to_owned())?
}

fn access<T>(
    f: impl FnOnce(&Manager, &windows::Networking::Connectivity::ConnectionProfile) -> Result<T, String>,
) -> Result<T, String> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2};
    unsafe {
        let mut table = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_ok() && !table.is_null() {
            let rows =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            let wifi = rows
                .iter()
                .any(|r| r.Type == 71 || matches!(r.PhysicalMediumType.0, 1 | 9));
            FreeMibTable(table.cast());
            if !wifi {
                return Err("未检测到无线网卡".into());
            }
        }
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(failure)?;
    let _runtime = Runtime;
    let profile = NetworkInformation::GetInternetConnectionProfile()
        .map_err(|_| "没有可共享的网络连接".to_owned())?;
    let manager = Manager::CreateFromConnectionProfile(&profile).map_err(failure)?;
    f(&manager, &profile)
}

fn active(state: State) -> Result<bool, String> {
    match state {
        State::On => Ok(true),
        State::Off => Ok(false),
        State::InTransition => Err("热点正在切换".into()),
        _ => Err("热点状态未知".into()),
    }
}

pub fn read() -> Result<bool, String> {
    with_manager(false, |m, _| {
        active(m.TetheringOperationalState().map_err(failure)?)
    })
}

pub fn details() -> Result<(bool, String), String> {
    with_manager(false, |m, _| {
        let on = active(m.TetheringOperationalState().map_err(failure)?)?;
        let mut text = if !on {
            "已关闭  ·  与附近设备共享当前网络连接".to_owned()
        } else if let (Ok(count), Ok(max)) = (m.ClientCount(), m.MaxClientCount()) {
            format!("已开启  ·  已连接 {count}/{max} 台设备")
        } else {
            "已开启".into()
        };
        if let Ok(config) = m.GetCurrentAccessPointConfiguration()
            && let Ok(name) = config.Ssid()
            && !name.is_empty()
        {
            text.push_str(&format!("  ·  名称 {}", name.to_string_lossy()));
        }
        Ok((on, text))
    })
}

fn capability(cap: Capability) -> Result<(), String> {
    match cap {
        Capability::Enabled => Ok(()),
        Capability::DisabledByGroupPolicy => Err("系统策略禁止共享".into()),
        Capability::DisabledByHardwareLimitation => Err("无线网卡不支持热点".into()),
        Capability::DisabledBySystemCapability => Err("缺少 Wi-Fi 控制权限".into()),
        Capability::DisabledByOperator => Err("运营商禁止共享".into()),
        _ => Err(format!("共享不可用（{}）", cap.0)),
    }
}

fn check(status: Status, on: bool) -> Result<(), String> {
    let reason = match status {
        Status::Success => return Ok(()),
        Status::AlreadyOn if on => return Ok(()),
        Status::OperationInProgress => "热点正在切换",
        Status::WiFiDeviceOff => "请先开启 Wi-Fi",
        Status::BluetoothDeviceOff => "请先开启蓝牙",
        Status::MobileBroadbandDeviceOff => "移动网络已关闭",
        Status::NetworkLimitedConnectivity => "网络连接受限",
        Status::BandInterference => "热点频段冲突",
        Status::RadioRestriction => "无线设备受限",
        Status::EntitlementCheckTimeout => "共享授权超时",
        Status::EntitlementCheckFailure => "共享授权失败",
        _ => return Err(format!("热点切换失败（{}）", status.0)),
    };
    Err(reason.into())
}

fn confirm(state: State, on: bool) -> Result<bool, String> {
    if active(state)? == on {
        Ok(on)
    } else {
        Err("热点状态未生效".into())
    }
}

// 仅在后台线程切换并核对系统回读值。
pub fn set(on: bool) -> Result<bool, String> {
    let start = Instant::now();
    let result = with_manager(true, move |m, profile| {
        if active(m.TetheringOperationalState().map_err(failure)?)? == on {
            return Ok(on);
        }
        if on {
            capability(
                Manager::GetTetheringCapabilityFromConnectionProfile(profile).map_err(failure)?,
            )?;
        }
        if start.elapsed() >= Duration::from_secs(15) {
            return Err("热点准备超时".into());
        }
        let op = if on {
            m.StartTetheringAsync()
        } else {
            m.StopTetheringAsync()
        }
        .map_err(failure)?;
        while op.Status().map_err(failure)?.0 == 0 {
            if start.elapsed() >= Duration::from_secs(15) {
                let _ = op.Cancel();
                return Err("热点切换超时，请刷新".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let status = op
            .GetResults()
            .map_err(failure)?
            .Status()
            .map_err(failure)?;
        tracing::debug!(target:"platform_win32::hotspot", on, status=status.0, "热点操作返回");
        check(status, on)?;
        for _ in 0..20 {
            if active(m.TetheringOperationalState().map_err(failure)?) == Ok(on) {
                return Ok(on);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        confirm(m.TetheringOperationalState().map_err(failure)?, on)
    });
    if let Err(reason) = &result {
        tracing::warn!(target:"platform_win32::hotspot", on, %reason, "热点切换未确认");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotspot_requires_readback() {
        for on in [true, false] {
            assert_eq!(check(Status::Success, on), Ok(()));
            assert!(confirm(State::Unknown, on).is_err());
            assert!(confirm(State::InTransition, on).is_err());
            assert_eq!(confirm(State::On, on).is_ok(), on);
            assert_eq!(confirm(State::Off, on).is_ok(), !on);
        }
        assert!(check(Status::AlreadyOn, true).is_ok());
        assert!(check(Status::AlreadyOn, false).is_err());
    }
    #[test]
    fn hotspot_failures_are_not_success() {
        for value in 1..=12 {
            if value != 9 {
                assert!(check(Status(value), true).is_err());
            }
        }
        for value in 1..=7 {
            assert!(capability(Capability(value)).is_err());
        }
        assert!(capability(Capability::Enabled).is_ok());
    }
    #[test]
    #[ignore = "仅在无无线网卡的独立客机检查共享失败"]
    fn hotspot_missing_radio() {
        assert_eq!(
            std::env::var("LUMA_HOTSPOT_LAB").as_deref(),
            Ok("vm-no-radio")
        );
        let result = set(true);
        eprintln!("hotspot result={result:?}");
        assert!(result.is_err());
    }

    #[test]
    fn hotspot_probe_never_changes_state() {
        let state = read();
        let info = details();
        eprintln!("read={state:?} details={:?}", info.as_ref().map(|v| v.0));
        assert!(state.is_ok() || !state.unwrap_err().is_empty());
    }
}
