use crate::media::Control;
use windows::Win32::System::{
    Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    WinRT::{RO_INIT_SINGLETHREADED, RoGetActivationFactory, RoInitialize, RoUninitialize},
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core as windows_core;
use windows::core::{HSTRING, Interface, PCWSTR, w};

#[path = "windows_pages/updates.rs"]
mod updates;

type Spi = SYSTEM_PARAMETERS_INFO_ACTION;
struct OptionSpec {
    id: &'static str,
    title: &'static str,
    hint: &'static str,
    get: Spi,
    set: Spi,
}

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        id: "sys/multi/snap",
        title: "贴靠窗口",
        hint: "拖动和调整窗口大小时自动排列窗口",
        get: SPI_GETWINARRANGING,
        set: SPI_SETWINARRANGING,
    },
    OptionSpec {
        id: "sys/multi/dock",
        title: "拖到边缘时贴靠",
        hint: "将窗口拖到屏幕的顶部、左侧或右侧",
        get: SPI_GETDOCKMOVING,
        set: SPI_SETDOCKMOVING,
    },
    OptionSpec {
        id: "sys/multi/restore",
        title: "拖动标题栏还原最大化窗口",
        hint: "拖动最大化窗口时自动还原窗口大小",
        get: SPI_GETDRAGFROMMAXIMIZE,
        set: SPI_SETDRAGFROMMAXIMIZE,
    },
    OptionSpec {
        id: "sys/multi/height",
        title: "拉伸窗口至屏幕高度",
        hint: "将窗口边缘拉到屏幕顶部或底部时垂直铺满",
        get: SPI_GETSNAPSIZING,
        set: SPI_SETSNAPSIZING,
    },
    OptionSpec {
        id: "sys/access/sticky",
        title: "粘滞键",
        hint: "依次按下组合键中的按键，无需同时按住",
        get: SPI_GETSTICKYKEYS,
        set: SPI_SETSTICKYKEYS,
    },
    OptionSpec {
        id: "sys/access/toggle",
        title: "切换键",
        hint: "按 Caps Lock、Num Lock 或 Scroll Lock 时发出提示音",
        get: SPI_GETTOGGLEKEYS,
        set: SPI_SETTOGGLEKEYS,
    },
];

impl OptionSpec {
    fn needs_snap(&self) -> bool {
        self.id.starts_with("sys/multi/") && self.get != SPI_GETWINARRANGING
    }
    fn read(&self) -> Result<i32, String> {
        if self.id.starts_with("sys/access/") {
            let flags = key_flags::<2>(self.get)?[1];
            if flags & 2 == 0 {
                return Err("当前设备不支持此选项".into());
            }
            return Ok((flags & 1) as i32);
        }
        let mut value = 0i32;
        unsafe {
            SystemParametersInfoW(
                self.get,
                0,
                Some((&raw mut value).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .map_err(|_| "无法读取窗口设置".to_string())?;
        Ok(i32::from(value != 0))
    }
}

// 先读取完整的键盘辅助结构，写入时仅改变启用位。
fn key_flags<const N: usize>(key: Spi) -> Result<[u32; N], String> {
    let mut flags = [0; N];
    flags[0] = size_of_val(&flags) as u32;
    unsafe {
        SystemParametersInfoW(
            key,
            flags[0],
            Some(flags.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .map_err(|_| "无法读取辅助键盘设置".to_string())?;
    Ok(flags)
}

pub fn write(id: &str, v: i32) -> Result<i32, String> {
    if id == "sys/update/com_check" {
        return updates::trigger_com_check();
    }
    let spec = OPTIONS.iter().find(|s| s.id == id).ok_or("不支持此设置")?;
    if !matches!(v, 0 | 1) {
        return Err("无效开关值".into());
    }
    if spec.needs_snap() && OPTIONS[0].read()? != 1 {
        return Err("请先开启贴靠窗口".into());
    }
    if spec.read()? == v {
        return Ok(v);
    }
    let mut keys;
    let (size, arg) = if id.starts_with("sys/access/") {
        keys = key_flags::<2>(spec.get)?;
        keys[1] = (keys[1] & !1) | v as u32;
        (keys[0], keys.as_mut_ptr().cast())
    } else {
        (0, v as usize as *mut _)
    };
    unsafe {
        SystemParametersInfoW(
            spec.set,
            size,
            Some(arg),
            SPIF_SENDCHANGE | SPIF_UPDATEINIFILE,
        )
    }
    .map_err(|_| "系统未接受设置".to_string())?;
    let actual = spec.read()?;
    if actual != v {
        return Err("设置未生效，请刷新后重试".into());
    }
    Ok(actual)
}

fn state(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "已开启",
        Some(false) => "已关闭",
        None => "无法读取当前状态",
    }
}

// 只调用剪贴板的两项状态查询。
#[derive(Clone)]
#[repr(transparent)]
struct ClipboardStatus(windows_core::IUnknown);
unsafe impl Interface for ClipboardStatus {
    type Vtable = ClipboardStatusVtable;
    const IID: windows_core::GUID =
        windows_core::GUID::from_u128(0xd2ac1b6a_d29f_554b_b303_f0452345fe02);
}
#[repr(C)]
struct ClipboardStatusVtable {
    base: windows_core::IInspectable_Vtbl,
    reserved: [usize; 4],
    history: unsafe extern "system" fn(*mut std::ffi::c_void, *mut bool) -> windows_core::HRESULT,
    roaming: unsafe extern "system" fn(*mut std::ffi::c_void, *mut bool) -> windows_core::HRESULT,
}
fn clipboard_status() -> (Option<bool>, Option<bool>) {
    struct Runtime;
    impl Drop for Runtime {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    unsafe {
        let _runtime = RoInitialize(RO_INIT_SINGLETHREADED).ok().map(|_| Runtime);
        let Ok(api) = RoGetActivationFactory::<ClipboardStatus>(&HSTRING::from(
            "Windows.ApplicationModel.DataTransfer.Clipboard",
        )) else {
            return (None, None);
        };
        let mut history = false;
        let mut roaming = false;
        (
            (api.vtable().history)(api.as_raw(), &mut history)
                .ok()
                .ok()
                .map(|_| history),
            (api.vtable().roaming)(api.as_raw(), &mut roaming)
                .ok()
                .ok()
                .map(|_| roaming),
        )
    }
}

fn permission(root: HKEY, cap: &str) -> &'static str {
    let path: Vec<_> = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{cap}"
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let mut data = [0u16; 32];
    let mut bytes = size_of_val(&data) as u32;
    if unsafe {
        RegGetValueW(
            root,
            PCWSTR(path.as_ptr()),
            w!("Value"),
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .is_err()
    {
        return "未读取到记录";
    }
    let s = String::from_utf16_lossy(&data);
    match s.trim_end_matches('\0') {
        "Allow" => "允许",
        "Deny" => "拒绝",
        "Prompt" => "询问",
        _ => "未识别",
    }
}


fn wsc_provider_health(provider: u32) -> &'static str {
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows::core::s;
    type WscFn = unsafe extern "system" fn(u32, *mut i32) -> i32;
    let Ok(hmod) = (unsafe { LoadLibraryExW(w!("wscapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }) else {
        return "安全中心组件不可用";
    };
    let Some(proc) = (unsafe { GetProcAddress(hmod, s!("WscGetSecurityProviderHealth")) }) else {
        return "无法查询安全状态";
    };
    let f: WscFn = unsafe { std::mem::transmute(proc) };
    let mut health = -1i32;
    if unsafe { f(provider, &mut health) } != 0 {
        return "未能读取状态";
    }
    match health {
        0 => "正常（受保护）",
        1 => "未监控",
        2 => "存在风险，建议检查",
        3 => "安全中心服务未运行",
        _ => "未知状态",
    }
}

fn tpm_device_status() -> &'static str {
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows::core::s;
    #[repr(C)]
    #[derive(Default)]
    struct TpmInfo {
        struct_version: u32,
        tpm_version: u32,
        tpm_interface_type: u32,
        tpm_imp_revision: u32,
    }
    type TbsFn = unsafe extern "system" fn(u32, *mut TpmInfo) -> u32;
    let Ok(hmod) = (unsafe { LoadLibraryExW(w!("tbs.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }) else {
        return "未检测到 TPM 模块";
    };
    let Some(proc) = (unsafe { GetProcAddress(hmod, s!("Tbsi_GetDeviceInfo")) }) else {
        return "无法读取 TPM 信息";
    };
    let f: TbsFn = unsafe { std::mem::transmute(proc) };
    let mut info = TpmInfo::default();
    let rc = unsafe { f(std::mem::size_of::<TpmInfo>() as u32, &mut info) };
    if rc != 0 {
        return "未检测到可用 TPM";
    }
    match info.tpm_version {
        2 => "TPM 2.0 已就绪",
        1 => "TPM 1.2 已就绪",
        _ => "TPM 已启用",
    }
}

pub fn read() -> Vec<Control> {
    let mut rows = Vec::new();
    let snap = OPTIONS[0].read();
    for spec in OPTIONS {
        let row = if spec.needs_snap() && snap != Ok(1) {
            Control::info(spec.id, spec.title, "需先开启贴靠窗口")
        } else {
            Control::adjust(spec.id, spec.title, spec.hint, spec.read(), 1, 1)
        };
        rows.push(row);
    }
    let filter = key_flags::<6>(SPI_GETFILTERKEYS)
        .ok()
        .map(|f| f[1] & 1 == 1);
    rows.push(Control::info(
        "sys/access/filter",
        "筛选键",
        &format!("{}  ·  忽略短暂或重复的按键", state(filter)),
    ));
    let (history, roaming) = clipboard_status();
    rows.push(Control::info(
        "sys/clipboard/history",
        "剪贴板历史记录",
        &format!("{}  ·  Win + V 查看历史记录", state(history)),
    ));
    rows.push(Control::info(
        "sys/clipboard/roaming",
        "跨设备同步",
        state(roaming),
    ));
    rows.push(Control::info(
        "sys/privacy/summary",
        "应用访问权限",
        "以下是设备和用户的授权记录，具体应用还可能受单独设置或组织策略限制",
    ));
    for (cap, label) in [
        ("location", "位置"),
        ("webcam", "摄像头"),
        ("microphone", "麦克风"),
        ("contacts", "联系人"),
        ("appointments", "日历"),
        ("documentsLibrary", "文档"),
        ("picturesLibrary", "图片"),
        ("videosLibrary", "视频"),
    ] {
        let machine = permission(HKEY_LOCAL_MACHINE, cap);
        let account = permission(HKEY_CURRENT_USER, cap);
        rows.push(Control::info(
            &format!("sys/privacy/{cap}"),
            label,
            &format!("设备 {machine}  ·  当前用户 {account}"),
        ));
    }
    rows.push(Control::info(
        "sys/privacy/sec_firewall",
        "Windows 防火墙",
        wsc_provider_health(1),
    ));
    rows.push(Control::info(
        "sys/privacy/sec_antivirus",
        "防病毒与实时保护",
        wsc_provider_health(4),
    ));
    rows.push(Control::info(
        "sys/privacy/sec_tpm",
        "TPM 安全芯片",
        tpm_device_status(),
    ));
    updates::append(&mut rows);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_binary_options_are_writable() {
        for id in [
            "sys/privacy/microphone",
            "sys/clipboard/history",
            "sys/history/1",
            "sys/access/filter",
            "sys/update/status",
        ] {
            assert!(write(id, 1).is_err());
        }
        assert!(write("sys/multi/snap", 2).is_err());
        assert!(write("sys/access/sticky", -1).is_err());
    }
}
