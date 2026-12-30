use super::Control;
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
    Endpoints::IAudioEndpointVolume, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture, eCommunications,
    eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::*;
use windows::core::Interface;

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn with_devices<T>(
    action: impl FnOnce(&IMMDeviceEnumerator) -> Result<T, String>,
) -> Result<T, String> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| "音频服务初始化失败")?;
        let _guard = Com;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|_| "音频服务不可用")?;
        action(&devices)
    }
}

fn take_text(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn endpoint_id(device: &IMMDevice) -> Option<String> {
    unsafe { device.GetId() }
        .ok()
        .map(take_text)
        .filter(|id| !id.is_empty())
}

fn endpoint_name(device: &IMMDevice) -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc,
    };
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let name = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        name.ok().map(take_text).filter(|v| !v.trim().is_empty())
    }
}

fn scalar(v: f32) -> Result<i32, String> {
    if !(0.0..=1.0).contains(&v) {
        return Err("音量超出设备范围".into());
    }
    Ok((v * 100.0).round() as i32)
}

fn role(multimedia: bool, communications: bool) -> &'static str {
    match (multimedia, communications) {
        (true, true) => "默认设备 · 默认通信设备",
        (true, false) => "默认设备",
        (false, true) => "默认通信设备",
        (false, false) => "可用设备",
    }
}

fn endpoints(
    devices: &IMMDeviceEnumerator,
    flow: EDataFlow,
    group: &str,
    default_id: Option<&str>,
) -> Result<Vec<Control>, String> {
    let comm_id = unsafe { devices.GetDefaultAudioEndpoint(flow, eCommunications) }
        .ok()
        .and_then(|d| endpoint_id(&d));
    let list = unsafe { devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }
        .map_err(|_| "无法枚举音频设备")?;
    let count = unsafe { list.GetCount() }.map_err(|_| "无法获取音频设备数量")?;
    let mut rows = Vec::new();
    for n in 0..count {
        let Ok(device) = (unsafe { list.Item(n) }) else {
            continue;
        };
        let Some(id) = endpoint_id(&device) else {
            continue;
        };
        let multimedia = Some(id.as_str()) == default_id;
        let communication = Some(&id) == comm_id.as_ref();
        let name = endpoint_name(&device).unwrap_or_else(|| format!("音频设备 {}", n + 1));
        let mut row = Control::info(
            &format!("{group}/device/{id}"),
            &name,
            role(multimedia, communication),
        );
        row.value = Ok(i32::from(multimedia) | (i32::from(communication) << 1));
        rows.push(((!multimedia, !communication), row));
    }
    rows.sort_by_key(|pair| pair.0);
    Ok(rows.into_iter().map(|(_, c)| c).collect())
}

fn endpoint_volume(device: &IMMDevice) -> Result<IAudioEndpointVolume, String> {
    unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|_| "无法访问音频设备".into())
}

fn read_endpoint(vol: &IAudioEndpointVolume, mute: bool) -> Result<i32, String> {
    unsafe {
        if mute {
            vol.GetMute()
                .map(|v| i32::from(v.as_bool()))
                .map_err(|_| "无法读取静音状态".into())
        } else {
            scalar(
                vol.GetMasterVolumeLevelScalar()
                    .map_err(|_| "无法读取音量")?,
            )
        }
    }
}

fn push_default(
    rows: &mut Vec<Control>,
    input: bool,
    device: Option<&IMMDevice>,
    id: Option<&str>,
    error: &str,
) {
    let (prefix, title, mute_title) = if input {
        ("audio/in", "麦克风音量", "麦克风静音")
    } else {
        ("audio/out", "输出音量", "输出静音")
    };
    let name = device.and_then(endpoint_name).unwrap_or_else(|| {
        if input {
            "默认录音设备"
        } else {
            "默认播放设备"
        }
        .into()
    });
    let volume = device.ok_or_else(|| error.to_owned()).and_then(|d| {
        id.ok_or("无法识别默认音频设备")?;
        endpoint_volume(d)
    });
    for (field, label, mute) in [("level", title, false), ("mute", mute_title, true)] {
        let key = match id {
            Some(id) => format!("{prefix}/{field}/{id}"),
            None => format!("{prefix}/{field}"),
        };
        let value = volume
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|v| read_endpoint(v, mute));
        rows.push(Control::adjust(
            &key,
            label,
            &name,
            value,
            if mute { 1 } else { 100 },
            1,
        ));
    }
}

fn app_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(h);
        ok.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Some(
            std::path::Path::new(&path)
                .file_stem()?
                .to_string_lossy()
                .into_owned(),
        )
    }
}

fn read_session(vol: &ISimpleAudioVolume, mute: bool) -> Result<i32, String> {
    unsafe {
        if mute {
            vol.GetMute()
                .map(|v| i32::from(v.as_bool()))
                .map_err(|_| "无法读取应用静音状态".into())
        } else {
            scalar(vol.GetMasterVolume().map_err(|_| "无法读取应用音量")?)
        }
    }
}

fn sessions(
    dev: &IMMDevice,
    mut visit: impl FnMut(&str, &IAudioSessionControl2, &ISimpleAudioVolume) -> bool,
) -> Result<(), String> {
    unsafe {
        let manager: IAudioSessionManager2 =
            dev.Activate(CLSCTX_ALL, None).map_err(|_| "混音器不可用")?;
        let list = manager
            .GetSessionEnumerator()
            .map_err(|_| "无法读取音频会话")?;
        let count = list.GetCount().map_err(|_| "无法读取会话数量")?;
        for n in 0..count {
            let Ok(control) = list.GetSession(n) else {
                continue;
            };
            if !matches!(control.GetState(), Ok(state) if state != AudioSessionStateExpired) {
                continue;
            }
            let Ok(info) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(raw) = info.GetSessionInstanceIdentifier() else {
                continue;
            };
            let id = take_text(raw);
            if !id.is_empty()
                && let Ok(vol) = control.cast::<ISimpleAudioVolume>()
                && visit(&id, &info, &vol)
            {
                break;
            }
        }
    }
    Ok(())
}

fn read_mixer(device: &IMMDevice, rows: &mut Vec<Control>) -> Result<(), String> {
    sessions(device, |id, info, vol| {
        let name = unsafe {
            if info.IsSystemSoundsSession().0 == 0 {
                "系统声音".to_string()
            } else {
                let pid = info.GetProcessId().unwrap_or_default();
                app_name(pid).unwrap_or_else(|| format!("应用 {pid}"))
            }
        };
        rows.push(Control::adjust(
            &format!("mixer/level/{id}"),
            &name,
            "应用音量 · 默认输出",
            read_session(vol, false),
            100,
            1,
        ));
        rows.push(Control::adjust(
            &format!("mixer/mute/{id}"),
            &format!("{name} 静音"),
            "当前音频会话",
            read_session(vol, true),
            1,
            1,
        ));
        false
    })
}

#[cfg(test)]
mod fixture {
    use super::*;
    use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
    static DEFAULTS: [AtomicI32; 4] = [
        AtomicI32::new(0),
        AtomicI32::new(1),
        AtomicI32::new(0),
        AtomicI32::new(0),
    ];
    pub fn active() -> bool {
        std::env::var("LUMA_SETTINGS_DEMO").as_deref() == Ok("guest-fixture")
    }
    pub fn read() -> Vec<Control> {
        let mut rows = Vec::new();
        for (flow, idx, title, names) in [
            (
                "out",
                0,
                "输出音量",
                [
                    "Realtek Digital Output (Realtek High Definition Audio)",
                    "DP (NVIDIA High Definition Audio)",
                    "Studio USB Headphones",
                ],
            ),
            (
                "in",
                2,
                "麦克风音量",
                ["Studio USB Mic", "麦克风阵列", "Line In"],
            ),
        ] {
            let main = DEFAULTS[idx].load(SeqCst);
            let comm = DEFAULTS[idx + 1].load(SeqCst);
            let name = names[main as usize];
            rows.push(Control::adjust(
                &format!("audio/{flow}/level/{main}"),
                title,
                name,
                Ok(44 + main * 19),
                100,
                1,
            ));
            rows.push(Control::adjust(
                &format!("audio/{flow}/mute/{main}"),
                "静音",
                name,
                Ok(0),
                1,
                1,
            ));
            for (n, label) in names.into_iter().enumerate() {
                let (m, c) = (main == n as i32, comm == n as i32);
                let mut row = Control::info(&format!("audio/{flow}/device/{n}"), label, role(m, c));
                row.value = Ok(i32::from(m) + 2 * i32::from(c));
                rows.push(row);
            }
        }
        rows
    }
    pub fn write(id: &str, value: i32) -> Result<i32, String> {
        let (flow, key, _) = device_request(id, value).ok_or("仅模拟切换")?;
        let n = key
            .parse::<i32>()
            .ok()
            .filter(|i| (0..=2).contains(i))
            .ok_or("模拟端点不存在")?;
        DEFAULTS[2 * usize::from(flow == eCapture) + usize::from(value == 2)].store(n, SeqCst);
        Ok(value)
    }
}

pub(super) fn read() -> Vec<Control> {
    #[cfg(test)]
    if fixture::active() {
        return fixture::read();
    }
    let mut rows = Vec::new();
    let result = with_devices(|devices| {
        let mut details = Vec::new();
        let mut mixer = Vec::new();
        for (flow, group) in [(eRender, "audio/out"), (eCapture, "audio/in")] {
            let default = unsafe { devices.GetDefaultAudioEndpoint(flow, eMultimedia) }.ok();
            let id = default.as_ref().and_then(endpoint_id);
            push_default(
                &mut rows,
                flow == eCapture,
                default.as_ref(),
                id.as_deref(),
                "没有可用的默认设备",
            );
            match endpoints(devices, flow, group, id.as_deref()) {
                Ok(available) => details.extend(available),
                Err(error) => {
                    details.push(Control::info(&format!("{group}/error"), "设备列表", &error))
                }
            }
            if flow == eRender {
                let sessions = default
                    .as_ref()
                    .ok_or_else(|| "没有默认输出设备".to_string())
                    .and_then(|dev| read_mixer(dev, &mut mixer));
                if let Err(error) = sessions {
                    mixer.push(Control::info("mixer/error", "应用音量", &error));
                }
            }
        }
        rows.extend(details);
        rows.extend(mixer);
        Ok(())
    });
    if let Err(error) = result {
        for input in [false, true] {
            push_default(&mut rows, input, None, None, &error);
        }
        rows.push(Control::info("mixer/error", "应用音量", &error));
    }
    rows
}

// 保留设备和会话标识中的所有分隔符。
fn target(id: &str, value: i32) -> Result<(EDataFlow, bool, bool, &str), String> {
    let (flow, app, tail) = if let Some(tail) = id.strip_prefix("audio/out/") {
        (eRender, false, tail)
    } else if let Some(tail) = id.strip_prefix("audio/in/") {
        (eCapture, false, tail)
    } else if let Some(tail) = id.strip_prefix("mixer/") {
        (eRender, true, tail)
    } else {
        return Err("未知音频项".into());
    };
    let (field, key) = tail
        .split_once('/')
        .filter(|(_, s)| !s.is_empty())
        .ok_or("请刷新后重新选择音频设备")?;
    let mute = match field {
        "mute" if (0..=1).contains(&value) => true,
        "level" if (0..=100).contains(&value) => false,
        "mute" | "level" => return Err("音频控制值超出范围".into()),
        _ => return Err("未知音频控制".into()),
    };
    Ok((flow, app, mute, key))
}

fn write_session(vol: &ISimpleAudioVolume, mute: bool, value: i32) -> Result<i32, String> {
    unsafe {
        if mute {
            vol.SetMute(value == 1, std::ptr::null())
                .map_err(|_| "应用未接受静音变更")?;
        } else {
            vol.SetMasterVolume(value as f32 / 100., std::ptr::null())
                .map_err(|_| "应用未接受音量变更")?;
        }
    }
    read_session(vol, mute)
}

fn verify_endpoint(current: Option<&str>, expected: &str) -> Result<(), String> {
    if current == Some(expected) {
        Ok(())
    } else {
        Err("默认音频设备已变化，请刷新后重试".into())
    }
}

fn device_request(id: &str, value: i32) -> Option<(EDataFlow, &str, &'static [ERole])> {
    let (flow, key) = if let Some(key) = id.strip_prefix("audio/out/device/") {
        (eRender, key)
    } else {
        (eCapture, id.strip_prefix("audio/in/device/")?)
    };
    if key.is_empty() || key.contains('\0') {
        return None;
    }
    let roles: &'static [ERole] = match value {
        1 => &[eConsole, eMultimedia],
        2 => &[eCommunications],
        _ => return None,
    };
    Some((flow, key, roles))
}

fn switch_device(
    devices: &IMMDeviceEnumerator,
    flow: EDataFlow,
    key: &str,
    roles: &[ERole],
) -> Result<(), String> {
    let list = unsafe { devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }
        .map_err(|_| "无法获取设备")?;
    let count = unsafe { list.GetCount() }.map_err(|_| "无法读取设备数量")?;
    if !(0..count).any(|i| {
        unsafe { list.Item(i) }
            .ok()
            .and_then(|d| endpoint_id(&d))
            .as_deref()
            == Some(key)
    }) {
        return Err("设备已断开，请重新选择".into());
    }
    let current = |role| {
        unsafe { devices.GetDefaultAudioEndpoint(flow, role) }
            .ok()
            .and_then(|d| endpoint_id(&d))
    };
    let previous: Vec<_> = roles.iter().map(|&r| (r, current(r))).collect();
    let ok = platform_win32::audio::set_audio_roles(key, roles).is_some();
    for _ in 0..8 {
        if ok && roles.iter().all(|&r| current(r).as_deref() == Some(key)) {
            return Ok(());
        }
        if !ok {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    for (role, old) in previous {
        if let Some(old) = old
            && old != key
            && current(role).as_deref() == Some(key)
        {
            let _ = platform_win32::audio::set_audio_roles(&old, &[role]);
        }
    }
    Err("系统未确认设备切换，请刷新或使用控制面板".into())
}

pub(super) fn write(id: &str, value: i32) -> Result<i32, String> {
    #[cfg(test)]
    if fixture::active() {
        return fixture::write(id, value);
    }
    if let Some((flow, key, roles)) = device_request(id, value) {
        return with_devices(|d| switch_device(d, flow, key, roles).map(|_| value));
    }
    let (flow, app, mute, key) = target(id, value)?;
    with_devices(|devices| {
        let dev = unsafe { devices.GetDefaultAudioEndpoint(flow, eMultimedia) }
            .map_err(|_| "没有可用的默认设备")?;
        if app {
            let mut result = Err("应用音频会话已变化，请刷新".to_string());
            sessions(&dev, |id, _, vol| {
                if id != key {
                    return false;
                }
                result = write_session(vol, mute, value);
                true
            })?;
            return result;
        }
        verify_endpoint(endpoint_id(&dev).as_deref(), key)?;
        let vol = endpoint_volume(&dev)?;
        unsafe {
            if mute {
                vol.SetMute(value == 1, std::ptr::null())
                    .map_err(|_| "设备未接受静音变更")?;
            } else {
                vol.SetMasterVolumeLevelScalar(value as f32 / 100., std::ptr::null())
                    .map_err(|_| "设备未接受音量变更")?;
            }
        }
        read_endpoint(&vol, mute)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mute_and_level_keep_opaque_ids() {
        for (prefix, flow, app) in [
            ("audio/out", eRender, false),
            ("audio/in", eCapture, false),
            ("mixer", eRender, true),
        ] {
            let key = r"a/b\c/level/mute/d";
            assert_eq!(
                target(&format!("{prefix}/level/{key}"), 100),
                Ok((flow, app, false, key))
            );
            assert_eq!(
                target(&format!("{prefix}/mute/{key}"), 1),
                Ok((flow, app, true, key))
            );
            assert!(target(&format!("{prefix}/mute/{key}"), 2).is_err());
            assert!(target(&format!("{prefix}/level/{key}"), 101).is_err());
            assert!(target(&format!("{prefix}/level/{key}"), -1).is_err());
        }
    }
    #[test]
    fn device_roles_are_independent_and_ids_are_opaque() {
        let (flow, key, roles) = device_request("audio/out/device/a/b", 1).unwrap();
        assert_eq!(flow, eRender);
        assert_eq!(key, "a/b");
        assert_eq!(roles, &[eConsole, eMultimedia]);
        let (flow, _, roles) = device_request("audio/in/device/a", 2).unwrap();
        assert_eq!(flow, eCapture);
        assert_eq!(roles, &[eCommunications]);
        assert!(device_request("audio/in/device/", 1).is_none());
        assert!(device_request("audio/out/device/a", 3).is_none());
        assert!(device_request("mixer/device/a", 1).is_none());
    }
    #[test]
    fn reject_unbound_controls_and_device_info() {
        for id in [
            "audio/out/mute",
            "audio/in/level/",
            "audio/out/device/example",
            "mixer/level/",
            "mixer/test",
            "audio/foo/level/dev",
        ] {
            assert!(target(id, 0).is_err());
        }
    }
    #[test]
    fn stale_endpoint_is_rejected() {
        assert!(verify_endpoint(Some("a/1"), "a/1").is_ok());
        assert!(verify_endpoint(Some("a/1"), "a/10").is_err());
        assert!(verify_endpoint(None, "a/1").is_err());
    }
    #[test]
    fn roles_can_coincide_or_differ() {
        assert_eq!(role(true, false), "默认设备");
        assert_eq!(role(false, true), "默认通信设备");
        assert_eq!(role(true, true), "默认设备 · 默认通信设备");
        assert_eq!(role(false, false), "可用设备");
    }
    #[test]
    fn level_rounding_rejects_invalid_scalars() {
        for n in 0..=100 {
            assert_eq!(scalar(n as f32 / 100.), Ok(n));
        }
        for v in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(scalar(v).is_err());
        }
    }
    #[test]
    fn missing_audio_service_is_read_only() {
        let mut rows = Vec::new();
        push_default(&mut rows, false, None, None, "不可用");
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|c| c.value.is_err() && target(&c.id, 0).is_err())
        );
    }
    #[test]
    #[ignore = "读取本机音频设备"]
    fn live_audio_snapshot() {
        let rows = read();
        for (row, prefix) in rows.iter().zip([
            "audio/out/level/",
            "audio/out/mute/",
            "audio/in/level/",
            "audio/in/mute/",
        ]) {
            assert!(row.id.starts_with(prefix));
        }
        let count = |prefix: &str| rows.iter().filter(|r| r.id.starts_with(prefix)).count();
        for row in &rows {
            if let Some((prefix, tail)) = row.id.split_once("/level/") {
                let mute_id = format!("{prefix}/mute/{tail}");
                assert!(rows.iter().any(|c| c.id == mute_id));
            }
        }
        for prefix in ["audio/out", "audio/in"] {
            let level = rows
                .iter()
                .find(|c| c.id.starts_with(&format!("{prefix}/level/")))
                .expect("未能读取设备");
            let id = level.id.split_once("/level/").unwrap().1;
            assert!(rows.iter().any(
                |c| c.id == format!("{prefix}/device/{id}") && c.detail.starts_with("默认设备")
            ));
            println!(
                "{} devices={} volume={} communication={} shared={}",
                prefix,
                count(&format!("{prefix}/device/")),
                level.value.as_ref().unwrap(),
                rows.iter()
                    .filter(|c| c.id.starts_with(prefix) && c.detail.contains("通信设备"))
                    .count(),
                rows.iter()
                    .any(|c| c.id == format!("{prefix}/device/{id}")
                        && c.detail.contains("通信设备"))
            );
        }
        println!("session_count={}", count("mixer/level/"));
    }
}
/// 只关联非空设备容器。端点名称相同不能证明属于同一台外设。
pub(crate) fn bluetooth_outputs() -> Vec<(windows::core::GUID,String)> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear,PropVariantToGUID};
    with_devices(|devices| unsafe {
        let list=devices.EnumAudioEndpoints(eRender,DEVICE_STATE_ACTIVE).map_err(|_|"读取音频端点失败")?;
        let mut endpoints=Vec::new();
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(device)=list.Item(i) else {continue};
            let Some(id)=endpoint_id(&device) else {continue};
            let Ok(store)=device.OpenPropertyStore(STGM_READ) else {continue};
            let Ok(mut value)=store.GetValue(&PKEY_Device_ContainerId) else {continue};
            let guid=PropVariantToGUID(&value);
            let _=PropVariantClear(&mut value);
            if let Ok(container)=guid && container!=windows::core::GUID::zeroed(){
                endpoints.push((container,format!("audio/out/device/{id}")));
            }
        }
        Ok(endpoints)
    }).unwrap_or_default()
}
