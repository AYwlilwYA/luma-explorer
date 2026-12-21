use crate::media::Control;
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WPARAM},
        System::{
            Com::CoTaskMemFree,
            Registry::{
                HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
            WindowsProgramming::GetUserNameW,
        },
        UI::{
            Shell::{
                FOLDERID_AppCaptures, FOLDERID_Profile, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, HWND_BROADCAST, SM_REMOTESESSION, SMTO_ABORTIFHUNG,
                SendMessageTimeoutW, WM_SETTINGCHANGE,
            },
        },
    },
    core::{GUID, PCWSTR, PWSTR, w},
};

const USER: u32 = 0x0400;
const DISPLAY_NAME: u32 = 0x0002;
const MEASURE: u32 = 0x000d;
const TIME: u32 = 0x0023;
const FIRST_DAY: u32 = 0x100c;
const GAME_BAR: PCWSTR = w!("Software\\Microsoft\\GameBar");

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
    fn GetUserDefaultGeoName(buf: *mut u16, len: i32) -> i32;
    fn GetLocaleInfoW(locale: u32, kind: u32, buf: *mut u16, len: i32) -> i32;
    fn SetLocaleInfoW(locale: u32, kind: u32, buf: *const u16) -> i32;
    fn GetDynamicTimeZoneInformation(zone: *mut Zone) -> u32;
    fn GetDateFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const u16,
        fmt: *const u16,
        buf: *mut u16,
        len: i32,
        calendar: *const u16,
    ) -> i32;
    fn GetTimeFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const u16,
        fmt: *const u16,
        buf: *mut u16,
        len: i32,
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Zone {
    bias: i32,
    standard: [u16; 32],
    standard_time: [u16; 8],
    standard_bias: i32,
    daylight: [u16; 32],
    daylight_time: [u16; 8],
    daylight_bias: i32,
    key: [u16; 128],
    disabled: u8,
}

fn wide(buf: &[u16]) -> String {
    String::from_utf16_lossy(buf.split(|v| *v == 0).next().unwrap_or_default())
}

fn text(f: impl FnOnce(*mut u16, i32) -> i32) -> Option<String> {
    let mut buf = [0; 256];
    let n = f(buf.as_mut_ptr(), buf.len() as i32);
    (n > 1).then(|| wide(&buf))
}

fn locale(id: u32, kind: u32) -> Option<String> {
    text(|buf, n| unsafe { GetLocaleInfoW(id, kind, buf, n) })
}

fn folder(id: &GUID) -> Option<String> {
    unsafe {
        let ptr = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let path = ptr.to_string().ok();
        CoTaskMemFree(Some(ptr.0.cast()));
        path
    }
}

fn account(rows: &mut Vec<Control>) {
    let mut buf = [0u16; 257];
    let mut count = buf.len() as u32;
    if unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut count) }.is_ok() {
        rows.push(Control::info(
            "personal/account/name",
            "当前用户名",
            &wide(&buf),
        ));
    }
    if let Some(path) = folder(&FOLDERID_Profile) {
        rows.push(Control::info(
            "personal/account/profile",
            "个人文件夹",
            &path,
        ));
    }
    let remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0;
    rows.push(Control::info(
        "personal/account/session",
        "当前会话",
        if remote {
            "远程桌面"
        } else {
            "本机桌面"
        },
    ));
}

fn offset(minutes: i32) -> String {
    let abs = minutes.unsigned_abs();
    format!(
        "UTC{}{:02}:{:02}",
        if minutes < 0 { '-' } else { '+' },
        abs / 60,
        abs % 60
    )
}

fn regional(rows: &mut Vec<Control>) {
    let null = std::ptr::null();
    let date = text(|b, n| unsafe { GetDateFormatEx(null, 0, null, null, b, n, null) });
    let time = text(|b, n| unsafe { GetTimeFormatEx(null, 0, null, null, b, n) });
    if let (Some(date), Some(time)) = (date, time) {
        rows.push(Control::info(
            "personal/clock/local",
            "本地日期和时间",
            &format!("{date}  {time}   ·   按 F5 刷新"),
        ));
    }
    let mut tz = std::mem::MaybeUninit::<Zone>::zeroed();
    let state = unsafe { GetDynamicTimeZoneInformation(tz.as_mut_ptr()) };
    if state <= 2 {
        let zone = unsafe { tz.assume_init() };
        let (name, bias) = match state {
            2 => (zone.daylight, zone.daylight_bias),
            1 => (zone.standard, zone.standard_bias),
            _ => (zone.standard, 0),
        };
        let label = wide(&name);
        let label = if label.is_empty() {
            wide(&zone.key)
        } else {
            label
        };
        rows.push(Control::info(
            "personal/clock/zone",
            "时区",
            &format!("{}   ·   {}", offset(-zone.bias - bias), label),
        ));
    }
    rows.push(Control::adjust(
        "personal/clock/24h",
        "使用 24 小时制",
        "调整当前用户的时间显示格式",
        current(TIME),
        1,
        1,
    ));
    let language = unsafe { GetUserDefaultUILanguage() };
    if let Some(ui) = locale(language.into(), DISPLAY_NAME) {
        rows.push(Control::info(
            "personal/language/ui",
            "Windows 显示语言",
            &ui,
        ));
    }
    if let Some(format) = locale(USER, DISPLAY_NAME) {
        rows.push(Control::info(
            "personal/language/format",
            "区域格式",
            &format,
        ));
    }
    if let Some(geo) = text(|b, n| unsafe { GetUserDefaultGeoName(b, n) }) {
        rows.push(Control::info(
            "personal/language/region",
            "国家或地区代码",
            &geo,
        ));
    }
    let first = current(FIRST_DAY);
    let caption = match &first {
        Ok(n) => [
            "星期一",
            "星期二",
            "星期三",
            "星期四",
            "星期五",
            "星期六",
            "星期日",
        ][(*n - 1) as usize],
        Err(_) => "",
    };
    let mut day = Control::adjust(
        "personal/language/week",
        "每周的第一天",
        caption,
        first,
        7,
        1,
    );
    day.min = 1;
    rows.push(day);
    rows.push(Control::adjust(
        "personal/language/metric",
        "使用公制单位",
        "关闭后使用美制单位",
        current(MEASURE),
        1,
        1,
    ));
}

fn decode(kind: u32, n: i32) -> Result<i32, String> {
    match (kind, n) {
        (MEASURE, 0..=1) => Ok(1 - n),
        (TIME, 0..=1) => Ok(n),
        (FIRST_DAY, 0..=6) => Ok(n + 1),
        _ => Err("区域选项超出范围".into()),
    }
}

fn current(kind: u32) -> Result<i32, String> {
    let n = locale(USER, kind)
        .and_then(|s| s.parse().ok())
        .ok_or("无法读取区域选项")?;
    decode(kind, n)
}

fn set_region(kind: u32, v: i32) -> Result<i32, String> {
    let raw = match (kind, v) {
        (MEASURE, 0..=1) => 1 - v,
        (TIME, 0..=1) => v,
        (FIRST_DAY, 1..=7) => v - 1,
        _ => return Err("区域选项超出范围".into()),
    };
    if current(kind)? != v {
        let buf = [b'0' as u16 + raw as u16, 0];
        unsafe {
            if SetLocaleInfoW(USER, kind, buf.as_ptr()) == 0 {
                return Err(format!(
                    "无法保存区域选项 · {}",
                    std::io::Error::last_os_error()
                ));
            }
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w!("intl").0 as isize),
                SMTO_ABORTIFHUNG,
                100,
                None,
            );
        }
    }
    current(kind)
}

fn game_pref(name: PCWSTR) -> Result<i32, String> {
    let mut value = 0u32;
    let mut len = 4;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            GAME_BAR,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut len),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(2);
    }
    if !status.is_ok() || len != 4 || value > 1 {
        return Err("无法识别游戏设置".into());
    }
    Ok(value as i32)
}

fn set_game(name: PCWSTR, v: i32) -> Result<i32, String> {
    if !(0..=2).contains(&v) {
        return Err("游戏选项超出范围".into());
    }
    if game_pref(name)? != v {
        let status = unsafe {
            if v == 2 {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, GAME_BAR, name)
            } else {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    GAME_BAR,
                    name,
                    REG_DWORD.0,
                    Some((&raw const v).cast()),
                    4,
                )
            }
        };
        status.ok().map_err(|e| format!("无法保存游戏设置 · {e}"))?;
    }
    game_pref(name)
}

const MODE: PCWSTR = w!("AutoGameModeEnabled");
const CONTROLLER: PCWSTR = w!("UseNexusForGameBarEnabled");

pub fn read() -> Vec<Control> {
    let mut rows = Vec::with_capacity(19);
    account(&mut rows);
    regional(&mut rows);
    rows.push(Control::adjust(
        "personal/game/mode",
        "游戏模式",
        "游戏运行时优先分配系统资源",
        game_pref(MODE),
        2,
        1,
    ));
    rows.push(Control::adjust(
        "personal/game/controller",
        "用控制器打开 Game Bar",
        "允许使用手柄上的 Xbox 按钮",
        game_pref(CONTROLLER),
        2,
        1,
    ));
    rows.push(Control::info(
        "personal/game/bar",
        "Game Bar 默认快捷键",
        "Win + G",
    ));
    if let Some(path) = folder(&FOLDERID_AppCaptures) {
        rows.push(Control::info(
            "personal/capture/location",
            "屏幕截图和剪辑保存位置",
            &path,
        ));
    }
    rows.push(Control::info(
        "personal/capture/record",
        "开始或停止录制",
        "Game Bar 默认快捷键   ·   Win + Alt + R",
    ));
    rows.push(Control::info(
        "personal/capture/screenshot",
        "游戏截图",
        "Game Bar 默认快捷键   ·   Win + Alt + Print Screen",
    ));
    rows
}

pub fn write(id: &str, v: i32) -> Result<i32, String> {
    match id {
        "personal/clock/24h" => set_region(TIME, v),
        "personal/language/week" => set_region(FIRST_DAY, v),
        "personal/language/metric" => set_region(MEASURE, v),
        "personal/game/mode" => set_game(MODE, v),
        "personal/game/controller" => set_game(CONTROLLER, v),
        _ => Err("该设置仅供查看".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_units_and_first_day() {
        assert_eq!(decode(MEASURE, 0), Ok(1));
        assert_eq!(decode(MEASURE, 1), Ok(0));
        assert_eq!(decode(FIRST_DAY, 0), Ok(1));
        assert_eq!(decode(FIRST_DAY, 6), Ok(7));
        assert!(decode(FIRST_DAY, 7).is_err());
        assert!(decode(TIME, 2).is_err());
    }
    #[test]
    fn rejects_invalid_preferences_before_writing() {
        for (id, v) in [
            ("personal/game/mode", 3),
            ("personal/game/controller", -1),
            ("personal/clock/24h", 2),
            ("personal/language/metric", 2),
            ("personal/language/week", 0),
            ("personal/language/week", 8),
            ("personal/account/name", 0),
        ] {
            assert!(write(id, v).is_err());
        }
    }
    #[test]
    fn zone_offsets_include_minutes() {
        assert_eq!(offset(-210), "UTC-03:30");
        assert_eq!(offset(345), "UTC+05:45");
        assert_eq!(offset(0), "UTC+00:00");
        assert_eq!(size_of::<Zone>(), 432);
    }
}
