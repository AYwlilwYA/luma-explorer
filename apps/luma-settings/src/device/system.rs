use super::{Control, wide};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
use windows::Win32::System::WindowsProgramming::GetComputerNameW;
use windows::core::{PCWSTR, PWSTR, w};

fn reg_text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut raw = [0u16; 512];
    let mut bytes = size_of_val(&raw) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(raw.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .ok()?;
    let s = wide(&raw);
    (!s.is_empty()).then_some(s)
}
fn version(rows: &mut Vec<Control>) {
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let mut version = Vec::new();
    if let Some(release) = reg_text(key, w!("DisplayVersion")) {
        version.push(release)
    }
    if let Some(mut build) = reg_text(key, w!("CurrentBuildNumber")) {
        let mut revision = 0u32;
        let mut size = 4;
        if unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key,
                w!("UBR"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut revision).cast()),
                Some(&mut size),
            )
        }
        .is_ok()
        {
            build.push_str(&format!(".{revision}"));
        }
        version.push(format!("内部版本 {build}"));
    }
    if let Some(edition) = reg_text(key, w!("EditionID")) {
        version.push(edition)
    }
    if !version.is_empty() {
        rows.push(Control::info(
            "about/version",
            "Windows 版本",
            &version.join("  ·  "),
        ));
    }
}
pub(super) fn about(rows: &mut Vec<Control>) {
    let mut name = [0u16; 256];
    let mut count = name.len() as u32;
    if unsafe { GetComputerNameW(Some(PWSTR(name.as_mut_ptr())), &mut count) }.is_ok() {
        rows.push(Control::info("about/name", "设备名称", &wide(&name)));
    }
    version(rows);
    let hardware = w!("HARDWARE\\DESCRIPTION\\System\\BIOS");
    let model = [
        reg_text(hardware, w!("SystemManufacturer")),
        reg_text(hardware, w!("SystemProductName")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  ·  ");
    if !model.is_empty() {
        rows.push(Control::info("about/model", "设备型号", &model));
    }
    let mut si = SYSTEM_INFO::default();
    unsafe { GetNativeSystemInfo(&mut si) };
    let arch = match unsafe { si.Anonymous.Anonymous.wProcessorArchitecture } {
        PROCESSOR_ARCHITECTURE_AMD64 => "x64",
        PROCESSOR_ARCHITECTURE_INTEL => "x86",
        PROCESSOR_ARCHITECTURE_ARM64 => "ARM64",
        PROCESSOR_ARCHITECTURE_ARM => "ARM",
        _ => "未知架构",
    };
    if let Some(cpu) = reg_text(
        w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
        w!("ProcessorNameString"),
    ) {
        rows.push(Control::info("about/cpu", "处理器", &cpu));
    }
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    rows.push(Control::info(
        "about/arch",
        "系统类型",
        &format!(
            "{arch}  ·  {} 个逻辑处理器",
            if count == 0 {
                si.dwNumberOfProcessors
            } else {
                count
            }
        ),
    ));
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
        rows.push(Control::info(
            "about/memory",
            "物理内存",
            &format!(
                "系统可用总量 {:.1} GiB  ·  当前可用 {:.1} GiB",
                mem.ullTotalPhys as f64 / 1073741824.,
                mem.ullAvailPhys as f64 / 1073741824.
            ),
        ));
    }
    let minutes = unsafe { GetTickCount64() } / 60000;
    rows.push(Control::info(
        "about/uptime",
        "系统运行时间",
        &format!(
            "{} 天 {} 小时 {} 分钟",
            minutes / 1440,
            (minutes / 60) % 24,
            minutes % 60
        ),
    ));
    let mut power = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut power) }.is_ok() {
        let mut text = match power.ACLineStatus {
            0 => "电池供电",
            1 => "已接通电源",
            _ => "供电状态未知",
        }
        .to_owned();
        if power.BatteryLifePercent <= 100 && power.BatteryFlag & 128 == 0 {
            text.push_str(&format!("  ·  剩余 {}%", power.BatteryLifePercent));
            if power.BatteryFlag & 8 != 0 {
                text.push_str("  ·  充电中");
            }
        }
        rows.push(Control::info("about/power", "供电状态", &text));
    }
}
