use crate::media::Control;
use windows::Win32::Foundation::{HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::System::{Power::*, SystemServices::*};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::GUID;

type Spi = SYSTEM_PARAMETERS_INFO_ACTION;
struct Input {
    key: &'static str,
    title: &'static str,
    hint: &'static str,
    min: i32,
    max: i32,
    get: Spi,
    set: Spi,
    via_pv: bool,
}
const fn input(
    key: &'static str,
    title: &'static str,
    hint: &'static str,
    range: (i32, i32),
    get: Spi,
    set: Spi,
    via_pv: bool,
) -> Input {
    Input {
        key,
        title,
        hint,
        min: range.0,
        max: range.1,
        get,
        set,
        via_pv,
    }
}
const INPUTS: &[Input] = &[
    input(
        "mouse",
        "鼠标指针速度",
        "1 最慢，20 最快，默认 10",
        (1, 20),
        SPI_GETMOUSESPEED,
        SPI_SETMOUSESPEED,
        true,
    ),
    input(
        "wheel",
        "滚轮滚动行数",
        "滚动一格时移动的行数，0 表示不滚动",
        (0, 30),
        SPI_GETWHEELSCROLLLINES,
        SPI_SETWHEELSCROLLLINES,
        false,
    ),
    input(
        "sonar",
        "按 Ctrl 定位指针",
        "松开 Ctrl 后短暂显示定位圆环",
        (0, 1),
        SPI_GETMOUSESONAR,
        SPI_SETMOUSESONAR,
        true,
    ),
    input(
        "vanish",
        "键入时隐藏指针",
        "移动鼠标后重新显示",
        (0, 1),
        SPI_GETMOUSEVANISH,
        SPI_SETMOUSEVANISH,
        true,
    ),
    input(
        "snap",
        "自动定位到默认按钮",
        "打开对话框时移动指针",
        (0, 1),
        SPI_GETSNAPTODEFBUTTON,
        SPI_SETSNAPTODEFBUTTON,
        false,
    ),
    input(
        "repeat",
        "键盘重复速度",
        "长按按键时，数值越大重复越快",
        (0, 31),
        SPI_GETKEYBOARDSPEED,
        SPI_SETKEYBOARDSPEED,
        false,
    ),
    input(
        "delay",
        "键盘重复延迟",
        "从 0 到 3，约 250 毫秒至 1 秒",
        (0, 3),
        SPI_GETKEYBOARDDELAY,
        SPI_SETKEYBOARDDELAY,
        false,
    ),
    input(
        "caret",
        "文本光标宽度",
        "标准编辑框中插入光标的像素宽度",
        (1, 20),
        SPI_GETCARETWIDTH,
        SPI_SETCARETWIDTH,
        true,
    ),
    input(
        "cues",
        "显示快捷键下划线",
        "突出显示菜单访问键",
        (0, 1),
        SPI_GETKEYBOARDCUES,
        SPI_SETKEYBOARDCUES,
        true,
    ),
    input(
        "animate",
        "Windows 动画效果",
        "控制支持系统动画偏好的应用",
        (0, 1),
        SPI_GETCLIENTAREAANIMATION,
        SPI_SETCLIENTAREAANIMATION,
        true,
    ),
    input(
        "drag",
        "拖动时显示窗口内容",
        "关闭后仅显示窗口轮廓",
        (0, 1),
        SPI_GETDRAGFULLWINDOWS,
        SPI_SETDRAGFULLWINDOWS,
        false,
    ),
];
impl Input {
    fn get(&self) -> Result<i32, String> {
        let mut v = 0i32;
        unsafe {
            SystemParametersInfoW(
                self.get,
                0,
                Some((&raw mut v).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .map_err(|e| format!("无法读取 · {e}"))?;
        if self.key == "wheel" && v == -1 {
            return Ok(31);
        }
        if !(self.min..=self.max).contains(&v) {
            return Err(format!("当前值 {v} 超出可调范围"));
        }
        Ok(v)
    }
    fn set(&self, v: i32) -> Result<i32, String> {
        let page = self.key == "wheel" && v == 31;
        if !page && !(self.min..=self.max).contains(&v) {
            return Err("超出可调范围".into());
        }
        let arg = if page { u32::MAX } else { v as u32 };
        let (u, p) = if self.via_pv {
            (0, Some(arg as usize as *mut _))
        } else {
            (arg, None)
        };
        unsafe { SystemParametersInfoW(self.set, u, p, SPIF_SENDCHANGE | SPIF_UPDATEINIFILE) }
            .map_err(|e| format!("系统未接受修改 · {e}"))?;
        self.get()
    }
}
pub fn input_controls() -> Vec<Control> {
    INPUTS
        .iter()
        .map(|i| Control {
            id: format!("input/{}", i.key),
            title: i.title.into(),
            detail: i.hint.into(),
            min: i.min,
            max: if i.key == "wheel" { 31 } else { i.max },
            step: 1,
            value: i.get(),
        })
        .collect()
}
pub fn input_write(id: &str, v: i32) -> Result<i32, String> {
    let key = id.strip_prefix("input/").unwrap_or("");
    INPUTS
        .iter()
        .find(|i| i.key == key)
        .ok_or("没有此输入设置")?
        .set(v)
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub id: GUID,
    pub label: String,
    pub active: bool,
}
fn check(e: WIN32_ERROR) -> Result<(), String> {
    e.ok().map_err(|e| format!("电源管理 · {e}"))
}
fn active() -> Result<GUID, String> {
    let mut ptr = std::ptr::null_mut();
    unsafe {
        check(PowerGetActiveScheme(None, &mut ptr))?;
        if ptr.is_null() {
            return Err("未找到活动电源计划".into());
        }
        let id = *ptr;
        let _ = LocalFree(Some(HLOCAL(ptr.cast())));
        Ok(id)
    }
}
fn name(id: &GUID) -> String {
    let mut buf = [0u16; 512];
    let mut len = std::mem::size_of_val(&buf) as u32;
    if unsafe {
        PowerReadFriendlyName(
            None,
            Some(id),
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            &mut len,
        )
    }
    .is_err()
    {
        return format!("{id:?}");
    }
    String::from_utf16_lossy(buf.split(|&c| c == 0).next().unwrap_or_default())
}
pub fn plans() -> Result<Vec<Plan>, String> {
    let current = active()?;
    let mut out = Vec::new();
    for idx in 0..256 {
        let mut id = GUID::zeroed();
        let mut len = std::mem::size_of::<GUID>() as u32;
        let err = unsafe {
            PowerEnumerate(
                None,
                None,
                None,
                ACCESS_SCHEME,
                idx,
                Some((&raw mut id).cast()),
                &mut len,
            )
        };
        if err == windows::Win32::Foundation::ERROR_NO_MORE_ITEMS {
            break;
        }
        check(err)?;
        out.push(Plan {
            id,
            label: name(&id),
            active: id == current,
        });
    }
    if out.is_empty() {
        return Err("没有可用电源计划".into());
    }
    Ok(out)
}
pub fn activate(id: GUID) -> Result<(), String> {
    check(unsafe { PowerSetActiveScheme(None, Some(&id)) })?;
    if active()? != id {
        return Err("当前使用的计划与选择不一致，可能受策略限制".into());
    }
    Ok(())
}
struct Timeout {
    id: &'static str,
    title: &'static str,
    group: GUID,
    setting: GUID,
    dc: bool,
}
const TIMEOUTS: &[Timeout] = &[
    Timeout {
        id: "power/screen",
        title: "关闭屏幕",
        group: GUID_VIDEO_SUBGROUP,
        setting: GUID_VIDEO_POWERDOWN_TIMEOUT,
        dc: false,
    },
    Timeout {
        id: "power/sleep",
        title: "进入睡眠",
        group: GUID_SLEEP_SUBGROUP,
        setting: GUID_STANDBY_TIMEOUT,
        dc: false,
    },
    Timeout {
        id: "power/battery_screen",
        title: "关闭屏幕",
        group: GUID_VIDEO_SUBGROUP,
        setting: GUID_VIDEO_POWERDOWN_TIMEOUT,
        dc: true,
    },
    Timeout {
        id: "power/battery_sleep",
        title: "进入睡眠",
        group: GUID_SLEEP_SUBGROUP,
        setting: GUID_STANDBY_TIMEOUT,
        dc: true,
    },
];
impl Timeout {
    fn read(&self, plan: &GUID) -> Result<u32, String> {
        let mut s = 0;
        let group = Some(&self.group as *const _);
        let key = Some(&self.setting as *const _);
        unsafe {
            check(if self.dc {
                WIN32_ERROR(PowerReadDCValueIndex(None, Some(plan), group, key, &mut s))
            } else {
                PowerReadACValueIndex(None, Some(plan), group, key, &mut s)
            })?;
        }
        Ok(s)
    }
    fn store(&self, plan: &GUID, secs: u32) -> Result<(), String> {
        let group = Some(&self.group as *const _);
        let key = Some(&self.setting as *const _);
        unsafe {
            check(if self.dc {
                WIN32_ERROR(PowerWriteDCValueIndex(None, plan, group, key, secs))
            } else {
                PowerWriteACValueIndex(None, plan, group, key, secs)
            })
        }
    }
}
pub fn timeout_controls(plan: GUID) -> Vec<Control> {
    let mut status = SYSTEM_POWER_STATUS::default();
    let battery =
        unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.BatteryFlag & 128 == 0;
    TIMEOUTS
        .iter()
        .filter(|t| !t.dc || battery)
        .map(|t| {
            let seconds = t.read(&plan);
            let max = seconds
                .as_ref()
                .ok()
                .copied()
                .unwrap_or(0)
                .clamp(7200, 86400);
            let detail = if let Ok(s) = seconds {
                if s == 0 {
                    "从不自动执行".into()
                } else if s % 60 == 0 {
                    format!("闲置 {} 分钟后", s / 60)
                } else {
                    format!("闲置 {s} 秒后")
                }
            } else {
                String::new()
            };
            Control {
                id: t.id.into(),
                title: format!("{} · {}", if t.dc { "电池" } else { "接通电源" }, t.title),
                detail,
                value: seconds.and_then(|s| {
                    if s <= 86400 {
                        Ok(s as i32)
                    } else {
                        Err("当前超时超过一天".into())
                    }
                }),
                min: 0,
                max: max as i32,
                step: 60,
            }
        })
        .collect()
}
pub fn timeout_write(id: &str, plan: GUID, seconds: i32) -> Result<i32, String> {
    let t = TIMEOUTS.iter().find(|t| t.id == id).ok_or("未知超时项")?;
    if !(0..=86400).contains(&seconds) || seconds % 60 != 0 {
        return Err("请选择整分钟".into());
    }
    if active()? != plan {
        return Err("电源计划已切换，请刷新后重试".into());
    }
    let old = t.read(&plan)?;
    t.store(&plan, seconds as u32)?;
    let apply = active().and_then(|now| {
        if now == plan {
            activate(plan)
        } else {
            Err("电源计划已切换".into())
        }
    });
    if let Err(e) = apply {
        if t.store(&plan, old).is_err() {
            return Err(format!("{e}，无法还原，请刷新核实"));
        }
        return Err(e);
    }
    Ok(t.read(&plan)? as i32)
}
pub fn system_light() -> bool {
    use windows::Win32::System::Registry::*;
    use windows::core::w;
    for key in [w!("SystemUsesLightTheme"), w!("AppsUseLightTheme")] {
        let mut value = 0u32;
        let mut len = 4;
        if unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                key,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut len),
            )
        }
        .is_ok()
        {
            return value != 0;
        }
    }
    false
}
#[test]
fn input_and_timeout_metadata_is_unique() {
    let mut seen = std::collections::HashSet::new();
    for i in INPUTS {
        assert!(seen.insert(i.key));
        assert!(i.min < i.max);
        assert_ne!(i.get, i.set);
    }
    for t in TIMEOUTS {
        assert!(seen.insert(t.id));
    }
}
