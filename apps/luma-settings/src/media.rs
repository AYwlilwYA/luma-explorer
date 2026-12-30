#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub value: Result<i32, String>,
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

impl Control {
    pub fn info(id: &str, title: &str, detail: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            detail: detail.into(),
            value: Ok(0),
            min: 0,
            max: 0,
            step: 1,
        }
    }
    pub fn adjust(
        id: &str,
        title: &str,
        detail: &str,
        v: Result<i32, String>,
        max: i32,
        step: i32,
    ) -> Self {
        Self {
            value: v,
            max,
            step,
            ..Self::info(id, title, detail)
        }
    }
}

fn percent(value: u32, min: u32, max: u32) -> Result<i32, String> {
    if max <= min || !(min..=max).contains(&value) {
        return Err("设备返回的数值范围无效".into());
    }
    let span = u64::from(max - min);
    Ok(((u64::from(value - min) * 100 + span / 2) / span) as i32)
}

fn native(value: i32, min: u32, max: u32) -> Result<u32, String> {
    if max <= min || !(0..=100).contains(&value) {
        return Err("调整值超出范围".into());
    }
    Ok(min + ((u64::from(max - min) * value as u64 + 50) / 100) as u32)
}

#[cfg(windows)]
pub(crate) mod audio;

#[cfg(windows)]
mod win {
    use super::*;
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Foundation::{HANDLE, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::{BOOL, PCWSTR};

    struct Screens(Vec<PHYSICAL_MONITOR>);
    impl Drop for Screens {
        fn drop(&mut self) {
            if !self.0.is_empty() {
                unsafe {
                    let _ = DestroyPhysicalMonitors(&self.0);
                }
            }
        }
    }
    fn screens(m: HMONITOR) -> Option<Screens> {
        unsafe {
            let mut count = 0;
            GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut count).ok()?;
            if !(1..=64).contains(&count) {
                return None;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            GetPhysicalMonitorsFromHMONITOR(m, &mut list).ok()?;
            Some(Screens(list))
        }
    }
    fn monitors() -> Vec<(String, HMONITOR)> {
        unsafe extern "system" fn visit(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of_val(&info) as u32;
            if unsafe { GetMonitorInfoW(m, &mut info.monitorInfo) }.as_bool() {
                let end = info
                    .szDevice
                    .iter()
                    .position(|v| *v == 0)
                    .unwrap_or(info.szDevice.len());
                let name = String::from_utf16_lossy(&info.szDevice[..end]);
                let out = unsafe { &mut *(data.0 as *mut Vec<(String, HMONITOR)>) };
                out.push((name, m));
            }
            BOOL(1)
        }
        let mut out: Vec<(String, HMONITOR)> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(visit),
                LPARAM((&mut out as *mut Vec<_>) as isize),
            );
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn ddc(handle: HANDLE, contrast: bool, set: Option<i32>) -> Result<i32, String> {
        let sample = || {
            let (mut lo, mut now, mut hi) = (0, 0, 0);
            let ok = unsafe {
                if contrast {
                    GetMonitorContrast(handle, &mut lo, &mut now, &mut hi)
                } else {
                    GetMonitorBrightness(handle, &mut lo, &mut now, &mut hi)
                }
            };
            if ok == 0 {
                return Err("显示器未提供此控制，请检查 DDC/CI".to_string());
            }
            Ok((lo, percent(now, lo, hi)?, hi))
        };
        let (lo, now, hi) = sample()?;
        let Some(request) = set else { return Ok(now) };
        let raw = native(request, lo, hi)?;
        let ok = unsafe {
            if contrast {
                SetMonitorContrast(handle, raw)
            } else {
                SetMonitorBrightness(handle, raw)
            }
        };
        if ok == 0 {
            return Err("显示器没有接受调整".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(85));
        sample().map(|(_, current, _)| current)
    }
    fn mode(dev: &str) -> String {
        let name: Vec<u16> = dev.encode_utf16().chain([0]).collect();
        let mut dm = DEVMODEW::default();
        dm.dmSize = std::mem::size_of_val(&dm) as u16;
        if unsafe { EnumDisplaySettingsW(PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) }
            .as_bool()
        {
            format!(
                "{} × {}  ·  {} Hz",
                dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency
            )
        } else {
            "未能读取当前模式".into()
        }
    }
    pub fn read(displays: bool) -> Vec<Control> {
        if displays {
            read_displays()
        } else {
            audio::read()
        }
    }
    // 复用控制中心的设备接口路径，仅读取名称，不探测亮度。
    pub fn level_names() -> Vec<(String, String)> {
        monitors().into_iter().enumerate().map(|(index,(name,monitor))| {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of_val(&info) as u32;
            let primary = unsafe { GetMonitorInfoW(monitor,&mut info.monitorInfo) }.as_bool()
                && info.monitorInfo.dwFlags & 1 != 0;
            let mut dev=DISPLAY_DEVICEW::default();
            dev.cb=std::mem::size_of_val(&dev) as u32;
            let key:Vec<u16>=name.encode_utf16().chain([0]).collect();
            let _ = unsafe { EnumDisplayDevicesW(PCWSTR(key.as_ptr()),0,&mut dev,1) };
            let text=|b:&[u16]|String::from_utf16_lossy(&b[..b.iter().position(|v|*v==0).unwrap_or(b.len())]);
            let path=text(&dev.DeviceID);
            let desc=text(&dev.DeviceString);
            let desc=if desc.trim().is_empty(){format!("显示器 {}",index+1)}else{desc};
            let role=if primary{"主屏"}else{"副屏"};
            (format!("brightness:{}",if path.is_empty(){name}else{path}),format!("{role} · {desc}"))
        }).collect()
    }
    fn read_displays() -> Vec<Control> {
        let mut rows = Vec::new();
        for (idx, (name, m)) in monitors().into_iter().enumerate() {
            let mut device = DISPLAY_DEVICEW::default();
            device.cb = std::mem::size_of_val(&device) as u32;
            let key: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let title = if unsafe { EnumDisplayDevicesW(PCWSTR(key.as_ptr()), 0, &mut device, 0) }
                .as_bool()
            {
                let n = device
                    .DeviceString
                    .iter()
                    .position(|x| *x == 0)
                    .unwrap_or(device.DeviceString.len());
                let description = String::from_utf16_lossy(&device.DeviceString[..n]);
                format!("{} · {}", idx + 1, description)
            } else {
                format!("显示器 {}", idx + 1)
            };
            let detail = mode(&name);
            if let Some(list) = screens(m) {
                for (n, monitor) in list.0.iter().enumerate() {
                    let label = if list.0.len() == 1 {
                        title.clone()
                    } else {
                        format!("{} · {}", title, n + 1)
                    };
                    for (key, attr, contrast) in
                        [("brightness", "亮度", false), ("contrast", "对比度", true)]
                    {
                        let id = format!("display/{name}/{n}/{key}");
                        rows.push(Control::adjust(
                            &id,
                            &format!("{label} · {attr}"),
                            &detail,
                            ddc(monitor.hPhysicalMonitor, contrast, None),
                            100,
                            5,
                        ));
                    }
                }
            } else {
                rows.push(Control::info(
                    &format!("display/{name}"),
                    &title,
                    &format!("{detail} · 不支持 DDC/CI"),
                ));
            }
        }
        rows
    }
    pub fn write(id: &str, value: i32) -> Result<i32, String> {
        if id.starts_with("mixer/") || id.starts_with("audio/") {
            return audio::write(id, value);
        }
        if !id.starts_with("display/") || !(0..=100).contains(&value) {
            return Err("显示项或数值无效".into());
        }
        for (name, m) in monitors() {
            let Some(rest) = id.strip_prefix(&format!("display/{name}/")) else {
                continue;
            };
            let Some((slot, k)) = rest.split_once('/') else {
                break;
            };
            let Ok(n) = slot.parse::<usize>() else { break };
            if !matches!(k, "brightness" | "contrast") {
                break;
            }
            let Some(list) = screens(m) else { break };
            let Some(monitor) = list.0.get(n) else { break };
            return ddc(monitor.hPhysicalMonitor, k == "contrast", Some(value));
        }
        Err("设备已变化，请刷新后重试".into())
    }
}
#[cfg(windows)]
pub use win::{level_names, read, write};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_range_mapping() {
        assert_eq!(percent(60, 10, 110), Ok(50));
        assert_eq!(native(100, 20, 218), Ok(218));
        assert_eq!(native(0, 20, 218), Ok(20));
        assert_eq!(percent(u32::MAX, 0, u32::MAX), Ok(100));
        assert!(native(-1, 0, 100).is_err());
        assert!(percent(5, 10, 10).is_err());
    }
}
