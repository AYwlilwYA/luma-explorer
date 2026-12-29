//! Zero-polling WASAPI audio endpoint volume push monitor (`IAudioEndpointVolumeCallback`),
//! active output device enumeration & default-device switching (`IPolicyConfig`), mic mute,
//! and native DDC/CI physical monitor brightness control (`dxva2.dll`).

/// Per-monitor physical DDC/CI brightness info (Twinkle Tray style).
#[derive(Debug, Clone)]
pub struct MonitorBrightnessInfo {
    pub layout_key: String,
    pub index: usize,
    pub name: String,
    pub is_primary: bool,
    pub brightness: f32,
    pub supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Active per-application WASAPI audio session for the inline Volume Mixer.
#[derive(Debug, Clone, PartialEq)]
pub struct AppAudioSession {
    pub pid: u32,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
}

#[cfg(windows)]
mod win_audio {
    use super::{AppAudioSession, AudioOutputDevice};
    use crate::win32_impl::Win32WakerBackend;
    use shell_core::EventInbox;
    use shell_protocol::{CoalesceKey, SystemEvent};
    use std::ffi::c_void;
    use std::sync::Arc;
    use windows::core::{implement, BOOL, GUID, HRESULT, PCWSTR, Result as WinResult};
    use windows::Win32::Foundation::{HANDLE, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume};
    use windows::Win32::Media::Audio::Endpoints::{
        IAudioMeterInformation,
        IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    };
    use windows::Win32::Media::Audio::{
        eCapture, eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoTaskMemFree, CLSCTX_ALL,
    };

    const CLSID_POLICY_CONFIG_CLIENT: GUID =
        GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_IPOLICY_CONFIG: GUID =
        GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    #[repr(C)]
    struct IPolicyConfigVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        _reserved: [usize; 10],
        set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    }

    // 在调用方初始化的 COM 线程设置指定音频角色。
    pub fn set_audio_roles(device_id:&str,roles:&[ERole])->Option<()> {
        if device_id.is_empty() || device_id.contains('\0') || roles.is_empty() ||
            roles.iter().any(|r| ![eConsole,eMultimedia,eCommunications].contains(r)){return None}
            let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                #[link(name = "ole32")]
                unsafe extern "system" {
                    fn CoCreateInstance(
                        rclsid: *const GUID,
                        punkouter: *mut c_void,
                        dwclscontext: u32,
                        riid: *const GUID,
                        ppv: *mut *mut c_void,
                    ) -> HRESULT;
                }
                let mut raw_ptr: *mut c_void = std::ptr::null_mut();
                let hr = CoCreateInstance(
                    &CLSID_POLICY_CONFIG_CLIENT,
                    std::ptr::null_mut(),
                    CLSCTX_ALL.0,
                    &IID_IPOLICY_CONFIG,
                    &mut raw_ptr,
                );
                if hr.is_err() || raw_ptr.is_null() {
                    return None;
                }
                let vtbl = *(raw_ptr as *const *const IPolicyConfigVtbl);
                let mut result=true;
                for role in roles {
                    if ((*vtbl).set_default_endpoint)(raw_ptr,PCWSTR(wide.as_ptr()),*role).is_err(){
                        result=false;
                        break;
                    }
                }
                let _=((*vtbl).release)(raw_ptr);
                result.then_some(())
            }
    }

    /// Reads friendly name for an MMDevice endpoint ID (e.g. `{0.0.0.00000000}.{guid}`) from HKLM
    /// `SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{guid}\Properties` without
    /// requiring `Win32_UI_Shell_PropertiesSystem` in Cargo.toml.
    fn query_endpoint_friendly_name(endpoint_id: &str) -> Option<String> {
        let guid_part = endpoint_id.rsplit('.').next()?.trim();
        if guid_part.is_empty() {
            return None;
        }
        let subkey = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{guid_part}\Properties"
        );
        let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        // PKEY_Device_FriendlyName = {a45c254e-df1c-4efd-8020-67d146a850e0},14
        // Fallback PKEY_DeviceInterface_FriendlyName = {b3f8fa53-0004-438e-9003-51a46e139bfc},6
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn RegGetValueW(
                hkey: isize,
                lpsubkey: *const u16,
                lpvalue: *const u16,
                dwflags: u32,
                pdwtype: *mut u32,
                pvdata: *mut c_void,
                pcbdata: *mut u32,
            ) -> i32;
        }
        const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
        const RRF_RT_REG_SZ: u32 = 0x0000_0002;
        for val_name in [
            "{a45c254e-df1c-4efd-8020-67d146a850e0},14",
            "{b3f8fa53-0004-438e-9003-51a46e139bfc},6",
        ] {
            let val_w: Vec<u16> = val_name.encode_utf16().chain(std::iter::once(0)).collect();
            let mut buf = [0u16; 256];
            let mut cb = (buf.len() * 2) as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    subkey_w.as_ptr(),
                    val_w.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr() as *mut c_void,
                    &mut cb,
                )
            };
            if status == 0 && cb >= 2 {
                let len = (cb as usize / 2).min(buf.len());
                let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
                let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    #[repr(C)]
    struct PhysicalMonitor {
        h_physical_monitor: HANDLE,
        sz_physical_monitor_description: [u16; 128],
    }

    #[link(name = "dxva2")]
    unsafe extern "system" {
        fn GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor: HMONITOR, count: *mut u32) -> i32;
        fn GetPhysicalMonitorsFromHMONITOR(
            hmonitor: HMONITOR,
            count: u32,
            arr: *mut PhysicalMonitor,
        ) -> i32;
        fn DestroyPhysicalMonitors(count: u32, arr: *const PhysicalMonitor) -> i32;
        fn GetMonitorBrightness(
            hmon: HANDLE,
            min_b: *mut u32,
            cur_b: *mut u32,
            max_b: *mut u32,
        ) -> i32;
        fn SetMonitorBrightness(hmon: HANDLE, new_b: u32) -> i32;
    }

    unsafe extern "system" fn collect_hmonitors_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(lparam.0 as *mut Vec<HMONITOR>) };
        list.push(hmon);
        BOOL(1)
    }

    /// Reads current DDC/CI brightness (0.0..=1.0) from the primary/first physical monitor.
    pub fn get_ddc_brightness() -> Option<f32> {
        let mut hmons: Vec<HMONITOR> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect_hmonitors_proc),
                LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
            );
            for hmon in hmons {
                let mut cnt = 0u32;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut cnt) != 0 && cnt > 0 {
                    let mut pms: Vec<PhysicalMonitor> = (0..cnt)
                        .map(|_| PhysicalMonitor {
                            h_physical_monitor: HANDLE::default(),
                            sz_physical_monitor_description: [0u16; 128],
                        })
                        .collect();
                    if GetPhysicalMonitorsFromHMONITOR(hmon, cnt, pms.as_mut_ptr()) != 0 {
                        let mut out = None;
                        for pm in &pms {
                            let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
                            if GetMonitorBrightness(pm.h_physical_monitor, &mut mn, &mut cur, &mut mx) != 0
                                && mx > mn
                            {
                                out = Some(((cur.saturating_sub(mn)) as f32 / (mx - mn) as f32).clamp(0.0, 1.0));
                                break;
                            }
                        }
                        let _ = DestroyPhysicalMonitors(cnt, pms.as_ptr());
                        if out.is_some() {
                            return out;
                        }
                    }
                }
            }
        }
        None
    }

    /// Sets DDC/CI brightness (0.0..=1.0) across connected physical monitors supporting DDC/CI.
    /// Dispatches DDC/CI hardware brightness updates asynchronously on a coalescing background
    /// thread so dragging the brightness slider never stalls the UI thread on slow I2C monitor writes.
    pub fn set_ddc_brightness(level: f32) -> bool {
        use std::sync::atomic::{AtomicI32, Ordering};
        use std::sync::{mpsc, OnceLock};
        static LATEST_PCT: AtomicI32 = AtomicI32::new(-1);
        static TX: OnceLock<mpsc::Sender<()>> = OnceLock::new();
        let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i32;
        LATEST_PCT.store(pct, Ordering::Release);
        let sender = TX.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<()>();
            let _ = std::thread::Builder::new()
                .name("luma-ddc-worker".to_string())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        while rx.try_recv().is_ok() {}
                        let target = LATEST_PCT.load(Ordering::Acquire);
                        if target >= 0 {
                            let _ = set_ddc_brightness_sync(target as f32 / 100.0);
                        }
                    }
                });
            tx
        });
        let _ = sender.send(());
        true
    }

    fn set_ddc_brightness_sync(level: f32) -> bool {
        let ratio = level.clamp(0.0, 1.0);
        let mut hmons: Vec<HMONITOR> = Vec::new();
        let mut any_ok = false;
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect_hmonitors_proc),
                LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
            );
            for hmon in hmons {
                let mut cnt = 0u32;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut cnt) != 0 && cnt > 0 {
                    let mut pms: Vec<PhysicalMonitor> = (0..cnt)
                        .map(|_| PhysicalMonitor {
                            h_physical_monitor: HANDLE::default(),
                            sz_physical_monitor_description: [0u16; 128],
                        })
                        .collect();
                    if GetPhysicalMonitorsFromHMONITOR(hmon, cnt, pms.as_mut_ptr()) != 0 {
                        for pm in &pms {
                            let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
                            if GetMonitorBrightness(pm.h_physical_monitor, &mut mn, &mut cur, &mut mx) != 0
                                && mx > mn
                            {
                                let target = mn + ((mx - mn) as f32 * ratio).round() as u32;
                                if SetMonitorBrightness(pm.h_physical_monitor, target.clamp(mn, mx)) != 0 {
                                    any_ok = true;
                                }
                            }
                        }
                        let _ = DestroyPhysicalMonitors(cnt, pms.as_ptr());
                    }
                }
            }
        }
        any_ok
    }

    /// Enumerates all connected monitors and reads each monitor's live DDC/CI brightness
    /// (call on a background thread; never blocks UI).
    pub fn list_ddc_monitors() -> Vec<super::MonitorBrightnessInfo> {
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFOEXW, EnumDisplayDevicesW, DISPLAY_DEVICEW};
        let mut hmons: Vec<HMONITOR> = Vec::new();
        let mut out = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect_hmonitors_proc),
                LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
            );
            for (idx, hmon) in hmons.into_iter().enumerate() {
                let mut ex = MONITORINFOEXW::default();
                ex.monitorInfo.cbSize=std::mem::size_of::<MONITORINFOEXW>() as u32;
                let mut layout_key=format!("brightness:slot:{idx}");
                let (is_primary, res_tag) = if GetMonitorInfoW(hmon, &mut ex.monitorInfo).as_bool() {
                    // 与亮度探测共用工作线程，优先采用设备接口路径。
                    let mut dev=DISPLAY_DEVICEW{cb:std::mem::size_of::<DISPLAY_DEVICEW>() as u32,..Default::default()};
                    let id=if EnumDisplayDevicesW(windows::core::PCWSTR(ex.szDevice.as_ptr()),0,&mut dev,1).as_bool() && dev.DeviceID[0]!=0{
                        &dev.DeviceID[..]
                    }else{&ex.szDevice[..]};
                    let end=id.iter().position(|v|*v==0).unwrap_or(id.len());
                    if end>0{layout_key=format!("brightness:{}",String::from_utf16_lossy(&id[..end]));}
                    let mi=ex.monitorInfo;
                    let w = mi.rcMonitor.right - mi.rcMonitor.left;
                    let h = mi.rcMonitor.bottom - mi.rcMonitor.top;
                    ((mi.dwFlags & 1) != 0, format!("{w}×{h}"))
                } else {
                    (idx == 0, String::new())
                };
                let role = if is_primary { "主屏" } else { "副屏" };
                let mut desc_str = String::new();
                let mut bri = 0.7f32;
                let mut supported = false;
                let mut cnt = 0u32;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut cnt) != 0 && cnt > 0 {
                    let mut pms: Vec<PhysicalMonitor> = (0..cnt)
                        .map(|_| PhysicalMonitor {
                            h_physical_monitor: HANDLE::default(),
                            sz_physical_monitor_description: [0u16; 128],
                        })
                        .collect();
                    if GetPhysicalMonitorsFromHMONITOR(hmon, cnt, pms.as_mut_ptr()) != 0 {
                        for pm in &pms {
                            if desc_str.is_empty() {
                                let end = pm
                                    .sz_physical_monitor_description
                                    .iter()
                                    .position(|&c| c == 0)
                                    .unwrap_or(pm.sz_physical_monitor_description.len());
                                let s = String::from_utf16_lossy(&pm.sz_physical_monitor_description[..end]);
                                let trimmed = s.trim();
                                if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("Generic PnP Monitor") {
                                    desc_str = trimmed.to_string();
                                }
                            }
                            let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
                            if GetMonitorBrightness(pm.h_physical_monitor, &mut mn, &mut cur, &mut mx) != 0
                                && mx > mn
                            {
                                bri = ((cur.saturating_sub(mn)) as f32 / (mx - mn) as f32).clamp(0.0, 1.0);
                                supported = true;
                                break;
                            }
                        }
                        let _ = DestroyPhysicalMonitors(cnt, pms.as_ptr());
                    }
                }
                let name = if !desc_str.is_empty() && !res_tag.is_empty() {
                    format!("显示器 {} ({role} · {res_tag}) · {desc_str}", idx + 1)
                } else if !res_tag.is_empty() {
                    format!("显示器 {} ({role} · {res_tag})", idx + 1)
                } else {
                    format!("显示器 {} ({role})", idx + 1)
                };
                out.push(super::MonitorBrightnessInfo {
                    layout_key,
                    index: idx,
                    name,
                    is_primary,
                    brightness: bri,
                    supported,
                });
            }
        }
        out
    }

    /// Coalescing background worker for per-monitor (`Some(idx)`) or linked-all (`None`) DDC/CI brightness.
    pub fn set_monitor_ddc_brightness(monitor_idx: Option<usize>, level: f32) -> bool {
        use std::collections::HashMap;
        use std::sync::{mpsc, Mutex, OnceLock};
        static PENDING: OnceLock<Mutex<HashMap<Option<usize>, i32>>> = OnceLock::new();
        static TX: OnceLock<mpsc::Sender<()>> = OnceLock::new();
        let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i32;
        let map = PENDING.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut g) = map.lock() {
            if monitor_idx.is_none() {
                g.clear();
            }
            g.insert(monitor_idx, pct);
        }
        let sender = TX.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<()>();
            let _ = std::thread::Builder::new()
                .name("luma-ddc-per-mon".to_string())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        while rx.try_recv().is_ok() {}
                        let mut jobs: Vec<(Option<usize>, i32)> = PENDING
                            .get()
                            .and_then(|m| m.lock().ok().map(|mut g| g.drain().collect()))
                            .unwrap_or_default();
                        jobs.sort_by_key(|job| job.0);
                        for (idx_opt, target_pct) in jobs {
                            let ratio = (target_pct as f32 / 100.0).clamp(0.0, 1.0);
                            match idx_opt {
                                None => {
                                    let _ = set_ddc_brightness_sync(ratio);
                                }
                                Some(target_idx) => {
                                    let _ = set_single_monitor_ddc_sync(target_idx, ratio);
                                }
                            }
                        }
                    }
                });
            tx
        });
        let _ = sender.send(());
        true
    }

    fn set_single_monitor_ddc_sync(target_idx: usize, level: f32) -> bool {
        let ratio = level.clamp(0.0, 1.0);
        let mut hmons: Vec<HMONITOR> = Vec::new();
        let mut ok = false;
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect_hmonitors_proc),
                LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
            );
            if let Some(&hmon) = hmons.get(target_idx) {
                let mut cnt = 0u32;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut cnt) != 0 && cnt > 0 {
                    let mut pms: Vec<PhysicalMonitor> = (0..cnt)
                        .map(|_| PhysicalMonitor {
                            h_physical_monitor: HANDLE::default(),
                            sz_physical_monitor_description: [0u16; 128],
                        })
                        .collect();
                    if GetPhysicalMonitorsFromHMONITOR(hmon, cnt, pms.as_mut_ptr()) != 0 {
                        for pm in &pms {
                            let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
                            if GetMonitorBrightness(pm.h_physical_monitor, &mut mn, &mut cur, &mut mx) != 0
                                && mx > mn
                            {
                                let target = mn + ((mx - mn) as f32 * ratio).round() as u32;
                                if SetMonitorBrightness(pm.h_physical_monitor, target.clamp(mn, mx)) != 0 {
                                    ok = true;
                                }
                            }
                        }
                        let _ = DestroyPhysicalMonitors(cnt, pms.as_ptr());
                    }
                }
            }
        }
        ok
    }

    #[implement(IAudioEndpointVolumeCallback)]
    struct VolumeCallback {
        inbox: Arc<EventInbox<Win32WakerBackend>>,
    }

    impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
        fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> WinResult<()> {
            if pnotify.is_null() {
                return Ok(());
            }
            unsafe {
                let data = &*pnotify;
                self.inbox.push_coalesced(
                    CoalesceKey::Audio,
                    SystemEvent::AudioChanged {
                        volume: data.fMasterVolume,
                        muted: data.bMuted.as_bool(),
                    },
                );
            }
            Ok(())
        }
    }

    pub struct AudioVolumeMonitor {
        enumerator: IMMDeviceEnumerator,
        endpoint: IAudioEndpointVolume,
        callback: IAudioEndpointVolumeCallback,
    }

    impl AudioVolumeMonitor {
        pub fn start(inbox: Arc<EventInbox<Win32WakerBackend>>) -> Option<(Self, f32, bool)> {
            unsafe {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .ok()?;
                let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;

                let initial_vol = endpoint.GetMasterVolumeLevelScalar().unwrap_or(0.5);
                let initial_muted = endpoint
                    .GetMute()
                    .map(|b| b.as_bool())
                    .unwrap_or(false);

                let callback: IAudioEndpointVolumeCallback = VolumeCallback { inbox }.into();
                endpoint.RegisterControlChangeNotify(&callback).ok()?;

                Some((
                    Self {
                        enumerator,
                        endpoint,
                        callback,
                    },
                    initial_vol,
                    initial_muted,
                ))
            }
        }

        pub fn set_volume(&self, level: f32) {
            unsafe {
                let clamped = level.clamp(0.0, 1.0);
                let _ = self
                    .endpoint
                    .SetMasterVolumeLevelScalar(clamped, std::ptr::null());
                if clamped > 0.005 {
                    let _ = self.endpoint.SetMute(false, std::ptr::null());
                }
            }
        }

        pub fn adjust_volume(&self, delta: f32) {
            unsafe {
                if let Ok(cur) = self.endpoint.GetMasterVolumeLevelScalar() {
                    let next = (cur + delta).clamp(0.0, 1.0);
                    let _ = self
                        .endpoint
                        .SetMasterVolumeLevelScalar(next, std::ptr::null());
                }
            }
        }

        /// Returns true if the default audio render endpoint currently has active audio output.
        pub fn is_audio_playing(&self) -> bool {
            unsafe {
                let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
                    return false;
                };
                let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
                    return false;
                };
                let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) else {
                    return false;
                };
                meter.GetPeakValue().map(|v| v > 0.001).unwrap_or(false)
            }
        }

        pub fn toggle_mute(&self) -> Option<bool> {
            unsafe {
                let cur = self.endpoint.GetMute().ok()?.as_bool();
                let next = !cur;
                self.endpoint.SetMute(next, std::ptr::null()).ok()?;
                Some(next)
            }
        }

        pub fn is_mic_muted(&self) -> Option<bool> {
            unsafe {
                let dev = self
                    .enumerator
                    .GetDefaultAudioEndpoint(eCapture, eConsole)
                    .ok()?;
                let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
                Some(ep.GetMute().ok()?.as_bool())
            }
        }

        pub fn toggle_mic_mute(&self) -> Option<bool> {
            unsafe {
                let dev = self
                    .enumerator
                    .GetDefaultAudioEndpoint(eCapture, eConsole)
                    .ok()?;
                let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
                let next = !ep.GetMute().ok()?.as_bool();
                ep.SetMute(next, std::ptr::null()).ok()?;
                Some(next)
            }
        }

        /// Enumerates active per-application audio sessions for the inline Volume Mixer.
        pub fn list_app_sessions(&self) -> Vec<AppAudioSession> {
            let mut out: Vec<AppAudioSession> = Vec::new();
            unsafe {
                let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
                    return out;
                };
                let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
                    return out;
                };
                let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    return out;
                };
                let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                    return out;
                };
                let Ok(count) = session_enum.GetCount() else {
                    return out;
                };
                for i in 0..count {
                    let Ok(ctrl) = session_enum.GetSession(i) else {
                        continue;
                    };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    if ctrl2.IsSystemSoundsSession().0 == 0 {
                        continue;
                    }
                    let Ok(pid) = ctrl2.GetProcessId() else {
                        continue;
                    };
                    if pid == 0 || out.iter().any(|s| s.pid == pid) {
                        continue;
                    }
                    let Ok(vol_ctl) = ctrl.cast::<ISimpleAudioVolume>() else {
                        continue;
                    };
                    let volume = vol_ctl.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                    let muted = vol_ctl.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let raw_name = crate::icon_extract::process_exe_name_for_pid(pid)
                        .unwrap_or_else(|| format!("PID {pid}"));
                    let stem = raw_name
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or(&raw_name);
                    let clean = stem
                        .strip_suffix(".exe")
                        .or_else(|| stem.strip_suffix(".EXE"))
                        .unwrap_or(stem);
                    let name = if clean.is_empty() { format!("App {pid}") } else { clean.chars().take(16).collect() };
                    out.push(AppAudioSession { pid, name, volume, muted });
                }
            }
            out
        }

        /// Sets the volume (0.0..=1.0) for every WASAPI audio session belonging to `target_pid`.
        pub fn set_app_session_volume(&self, target_pid: u32, level: f32) {
            let lv = level.clamp(0.0, 1.0);
            unsafe {
                let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
                    return;
                };
                let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
                    return;
                };
                let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    return;
                };
                let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                    return;
                };
                let Ok(count) = session_enum.GetCount() else {
                    return;
                };
                for i in 0..count {
                    let Ok(ctrl) = session_enum.GetSession(i) else { continue; };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue; };
                    if ctrl2.GetProcessId().ok() == Some(target_pid)
                        && let Ok(vol_ctl) = ctrl.cast::<ISimpleAudioVolume>()
                    {
                        let _ = vol_ctl.SetMasterVolume(lv, std::ptr::null());
                        let _ = vol_ctl.SetMute(false, std::ptr::null());
                    }
                }
            }
        }

        /// Toggles mute for every WASAPI audio session belonging to `target_pid`.
        pub fn toggle_app_session_mute(&self, target_pid: u32) -> Option<bool> {
            unsafe {
                let enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
                let mgr = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).ok()?;
                let session_enum = mgr.GetSessionEnumerator().ok()?;
                let count = session_enum.GetCount().ok()?;
                let mut result = None;
                for i in 0..count {
                    let Ok(ctrl) = session_enum.GetSession(i) else { continue; };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue; };
                    if ctrl2.GetProcessId().ok() == Some(target_pid)
                        && let Ok(vol_ctl) = ctrl.cast::<ISimpleAudioVolume>()
                    {
                        let next = match result {
                            Some(v) => v,
                            None => !vol_ctl.GetMute().map(|b| b.as_bool()).unwrap_or(false),
                        };
                        let _ = vol_ctl.SetMute(next, std::ptr::null());
                        result = Some(next);
                    }
                }
                result
            }
        }

        pub fn list_output_devices(&self) -> Vec<AudioOutputDevice> {
            let mut out = Vec::new();
            unsafe {
                let default_id = self
                    .enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .ok()
                    .and_then(|d| {
                        let pw = d.GetId().ok()?;
                        let s = pw.to_string().ok();
                        CoTaskMemFree(Some(pw.0 as *const c_void));
                        s
                    })
                    .unwrap_or_default();

                let Ok(coll) = self
                    .enumerator
                    .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                else {
                    return out;
                };
                let count = coll.GetCount().unwrap_or(0);
                for i in 0..count {
                    let Ok(dev) = coll.Item(i) else {
                        continue;
                    };
                    let Ok(pw) = dev.GetId() else {
                        continue;
                    };
                    let id = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0 as *const c_void));
                    if id.is_empty() {
                        continue;
                    }
                    let name = query_endpoint_friendly_name(&id)
                        .unwrap_or_else(|| format!("音频输出设备 {}", i + 1));
                    let is_default = id.eq_ignore_ascii_case(&default_id);
                    out.push(AudioOutputDevice {
                        id,
                        name,
                        is_default,
                    });
                }
            }
            out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
            out
        }

        pub fn set_default_output_device(&mut self, device_id: &str) -> Option<(f32, bool)> {
            if device_id.is_empty() {
                return None;
            }
            set_audio_roles(device_id,&[eConsole,eMultimedia,eCommunications])?;
            unsafe {
                if let Ok(new_dev) = self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)
                    && let Ok(new_ep) = new_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                {
                    let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
                    let _ = new_ep.RegisterControlChangeNotify(&self.callback);
                    let vol = new_ep.GetMasterVolumeLevelScalar().unwrap_or(0.5);
                    let muted = new_ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    self.endpoint = new_ep;
                    return Some((vol, muted));
                }
                None
            }
        }
    }

    impl Drop for AudioVolumeMonitor {
        fn drop(&mut self) {
            unsafe {
                let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
            }
        }
    }
}

#[cfg(windows)]
pub use win_audio::{set_audio_roles, get_ddc_brightness, list_ddc_monitors, set_ddc_brightness, set_monitor_ddc_brightness, AudioVolumeMonitor};

#[cfg(not(windows))]
pub fn list_ddc_monitors() -> Vec<MonitorBrightnessInfo> { Vec::new() }
#[cfg(not(windows))]
pub fn set_monitor_ddc_brightness(_monitor_idx: Option<usize>, _level: f32) -> bool { false }
