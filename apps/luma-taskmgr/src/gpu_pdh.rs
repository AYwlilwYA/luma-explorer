//! 真实系统级 GPU 利用率（3D / Copy / Video Encode / Video Decode）、
//! 系统级专用/共享 GPU 显存、按进程 GPU 占用与温度采集模块。
//!
//! - 主通道：Windows PDH (`pdh.dll` + `PdhAddEnglishCounterW`)，兼容中英文系统，
//!   同时支持 NVIDIA / AMD / Intel 显卡，获取与系统任务管理器同源的真实数据。
//! - 温度/兜底通道：动态加载 `nvml.dll`（存在时自动读取实时 GPU 温度与显存兜底）。
//! - 驱动元数据：读取注册表 Display Class (`{4d36e968-e325-11ce-bfc1-08002be10318}`)
//!   获取真实驱动程序版本与日期。

#[cfg(windows)]
use std::collections::HashMap;

/// 从 PDH GPU Engine 实例名解析 `(pid, luid_u64, engtype)`。
/// 典型格式：`pid_1234_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D`
pub fn parse_gpu_engine_instance(name: &str) -> Option<(u32, u64, String)> {
    let pid_start = name.find("pid_")? + 4;
    let pid_rest = &name[pid_start..];
    let pid_end = pid_rest.find('_')?;
    let pid = pid_rest[..pid_end].parse::<u32>().ok()?;
    let luid = parse_gpu_luid(name)?;
    let eng_marker = "engtype_";
    let eng_start = name.find(eng_marker)? + eng_marker.len();
    let engtype = name[eng_start..].trim().to_string();
    if engtype.is_empty() {
        return None;
    }
    Some((pid, luid, engtype))
}

/// 从 PDH GPU Process Memory 实例名解析 `pid_1234_...` 的 PID。
pub fn parse_gpu_pid(name: &str) -> Option<u32> {
    let pid_start = name.find("pid_")? + 4;
    let pid_rest = &name[pid_start..];
    let pid_end = pid_rest.find('_').unwrap_or(pid_rest.len());
    pid_rest[..pid_end].parse::<u32>().ok()
}

/// 从 PDH 实例名解析 `luid_0x{HIGH}_0x{LOW}` 为 `u64`（高 32 位为 HighPart，低 32 位为 LowPart）。
pub fn parse_gpu_luid(name: &str) -> Option<u64> {
    let start = name.find("luid_0x")? + 7;
    let rest = &name[start..];
    let sep = rest.find("_0x")?;
    let hi = u32::from_str_radix(&rest[..sep], 16).ok()?;
    let lo_rest = &rest[sep + 3..];
    let lo_end = lo_rest.find('_').unwrap_or(lo_rest.len());
    let lo = u32::from_str_radix(&lo_rest[..lo_end], 16).ok()?;
    Some(((hi as u64) << 32) | (lo as u64))
}

/// 将 `engtype` 映射到 Windows 任务管理器 4 引擎分图索引：
/// 0 = 3D, 1 = Copy, 2 = Video Encode, 3 = Video Decode
pub fn classify_engine_bucket(engtype: &str) -> Option<usize> {
    let low = engtype.to_lowercase();
    if low == "3d" || low.starts_with("3d") {
        Some(0)
    } else if low.starts_with("copy") {
        Some(1)
    } else if low.contains("videoencode") || low.contains("video_encode") || low.contains("encode") {
        Some(2)
    } else if low.contains("videodecode") || low.contains("video_decode") || low.contains("decode") {
        Some(3)
    } else if low.contains("videoprocessing") || low.contains("video_processing") || low.contains("processing") {
        Some(4)
    } else if low.contains("compute") {
        Some(5)
    } else if low.contains("gdi") {
        Some(6)
    } else {
        None
    }
}

pub fn format_engine_display_name(engtype: &str) -> String {
    let low = engtype.to_lowercase();
    if low == "3d" {
        "3D".into()
    } else if low.starts_with("copy") {
        "Copy".into()
    } else if low.contains("encode") {
        "Video Encode".into()
    } else if low.contains("decode") {
        "Video Decode".into()
    } else if low.contains("compute") {
        "Compute".into()
    } else {
        engtype.replace('_', " ")
    }
}

#[cfg(windows)]
#[derive(Default, Debug, Clone)]
pub struct GpuPdhSnapshot {
    /// `luid -> [3D%, Copy%, VideoEncode%, VideoDecode%]`
    pub engine_pct_by_luid: HashMap<u64, [Option<f32>; 7]>,
    /// `luid -> overall max engine %` (与系统任务管理器一致：取各引擎组利用率最大值)
    pub overall_pct_by_luid: HashMap<u64, f32>,
    /// `luid -> dedicated VRAM used bytes` (系统级真实占用)
    pub dedicated_bytes_by_luid: HashMap<u64, u64>,
    /// `luid -> shared GPU memory used bytes` (系统级真实占用)
    pub shared_bytes_by_luid: HashMap<u64, u64>,
    // 进程最忙的引擎与所属显卡。
    pub per_pid_gpu: HashMap<u32, (f32, u64, String)>,
    /// `pid -> dedicated GPU memory bytes` (按进程真实专用显存)
    pub per_pid_dedicated_bytes: HashMap<u32, u64>,
    /// `pid -> shared GPU memory bytes` (按进程真实共享显存)
    pub per_pid_shared_bytes: HashMap<u32, u64>,
    /// NVML 温度 / 显存 / 利用率兜底（按设备索引 0..N）
    pub nvml_devices: Vec<NvmlDeviceReading>,
}

#[cfg(windows)]
#[derive(Default, Debug, Clone, Copy)]
pub struct NvmlDeviceReading {
    pub temp_c: Option<u32>,
    pub util_pct: Option<f32>,
    pub vram_used_bytes: Option<u64>,
}

#[cfg(windows)]
fn valid_sample(status: u32) -> bool {
    matches!(status, 0 | 1)
}

#[cfg(windows)]
impl GpuPdhSnapshot {
    fn collect_engines(&mut self, rows: Vec<(String, f64)>) {
        let mut usage = HashMap::<(u64, String, String), f64>::new();
        for (instance, pct) in rows {
            let Some((pid, luid, kind)) = parse_gpu_engine_instance(&instance) else { continue };
            let Some((_, rest)) = instance.split_once("_phys_") else { continue };
            let Some((node, _)) = rest.split_once("_engtype_") else { continue };
            *usage.entry((luid, node.to_owned(), kind.clone())).or_default() += pct;
            if pid > 0 && self.per_pid_gpu.get(&pid).is_none_or(|v| pct > v.0 as f64) {
                self.per_pid_gpu.insert(pid, (pct.min(100.) as f32, luid, format_engine_display_name(&kind)));
            }
        }
        // 先汇总同一物理引擎的进程占用，再选取同类中最忙的引擎。
        for ((luid, _, kind), sum) in usage {
            let value = sum.clamp(0., 100.) as f32;
            let overall = self.overall_pct_by_luid.entry(luid).or_default();
            *overall = overall.max(value);
            if let Some(bucket) = classify_engine_bucket(&kind) {
                let slot = &mut self.engine_pct_by_luid.entry(luid).or_default()[bucket];
                *slot = Some(slot.unwrap_or_default().max(value));
            }
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::transmute;
    use windows::{
        Win32::{
            Foundation::HMODULE,
            System::{
                LibraryLoader::{GetProcAddress, LoadLibraryW},
                Registry::{
                    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
                    RegQueryValueExW,
                },
            },
        },
        core::{PCWSTR, s, w},
    };

    type PdhHQuery = *mut c_void;
    type PdhHCounter = *mut c_void;

    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
    const PDH_FMT_LARGE: u32 = 0x0000_0400;
    const PDH_FMT_NOCAP100: u32 = 0x0000_8000;

    #[repr(C)]
    #[derive(Clone, Copy)]
    union PdhFmtValue {
        long_val: i32,
        double_val: f64,
        large_val: i64,
        ptr_val: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PdhFmtCounterValue {
        c_status: u32,
        _pad: u32,
        val: PdhFmtValue,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PdhFmtCounterValueItemW {
        sz_name: *mut u16,
        fmt_value: PdhFmtCounterValue,
    }

    type FnPdhOpenQueryW = unsafe extern "system" fn(*const u16, usize, *mut PdhHQuery) -> u32;
    type FnPdhCloseQuery = unsafe extern "system" fn(PdhHQuery) -> u32;
    type FnPdhAddEnglishCounterW =
        unsafe extern "system" fn(PdhHQuery, *const u16, usize, *mut PdhHCounter) -> u32;
    type FnPdhCollectQueryData = unsafe extern "system" fn(PdhHQuery) -> u32;
    type FnPdhGetFormattedCounterArrayW = unsafe extern "system" fn(
        PdhHCounter,
        u32,
        *mut u32,
        *mut u32,
        *mut PdhFmtCounterValueItemW,
    ) -> u32;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct NvmlUtilization {
        gpu: u32,
        memory: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct NvmlMemory {
        total: u64,
        free: u64,
        used: u64,
    }

    type FnNvmlInit = unsafe extern "system" fn() -> u32;
    type FnNvmlShutdown = unsafe extern "system" fn() -> u32;
    type FnNvmlDeviceGetCount = unsafe extern "system" fn(*mut u32) -> u32;
    type FnNvmlDeviceGetHandleByIndex = unsafe extern "system" fn(u32, *mut *mut c_void) -> u32;
    type FnNvmlDeviceGetTemperature = unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> u32;
    type FnNvmlDeviceGetUtilizationRates =
        unsafe extern "system" fn(*mut c_void, *mut NvmlUtilization) -> u32;
    type FnNvmlDeviceGetMemoryInfo =
        unsafe extern "system" fn(*mut c_void, *mut NvmlMemory) -> u32;

    struct NvmlApi {
        _lib: HMODULE,
        shutdown: Option<FnNvmlShutdown>,
        get_count: FnNvmlDeviceGetCount,
        get_handle: FnNvmlDeviceGetHandleByIndex,
        get_temp: Option<FnNvmlDeviceGetTemperature>,
        get_util: Option<FnNvmlDeviceGetUtilizationRates>,
        get_mem: Option<FnNvmlDeviceGetMemoryInfo>,
    }

    impl Drop for NvmlApi {
        fn drop(&mut self) {
            if let Some(f) = self.shutdown {
                unsafe {
                    let _ = f();
                }
            }
        }
    }

    impl NvmlApi {
        fn load() -> Option<Self> {
            let lib = unsafe { LoadLibraryW(w!("nvml.dll")) }.ok()?;
            let init: FnNvmlInit = unsafe { transmute(GetProcAddress(lib, s!("nvmlInit_v2"))?) };
            if unsafe { init() } != 0 {
                return None;
            }
            let shutdown = unsafe {
                GetProcAddress(lib, s!("nvmlShutdown")).map(|f| transmute::<_, FnNvmlShutdown>(f))
            };
            let get_count: FnNvmlDeviceGetCount =
                unsafe { transmute(GetProcAddress(lib, s!("nvmlDeviceGetCount_v2"))?) };
            let get_handle: FnNvmlDeviceGetHandleByIndex =
                unsafe { transmute(GetProcAddress(lib, s!("nvmlDeviceGetHandleByIndex_v2"))?) };
            let get_temp = unsafe {
                GetProcAddress(lib, s!("nvmlDeviceGetTemperature"))
                    .map(|f| transmute::<_, FnNvmlDeviceGetTemperature>(f))
            };
            let get_util = unsafe {
                GetProcAddress(lib, s!("nvmlDeviceGetUtilizationRates"))
                    .map(|f| transmute::<_, FnNvmlDeviceGetUtilizationRates>(f))
            };
            let get_mem = unsafe {
                GetProcAddress(lib, s!("nvmlDeviceGetMemoryInfo"))
                    .map(|f| transmute::<_, FnNvmlDeviceGetMemoryInfo>(f))
            };
            Some(Self {
                _lib: lib,
                shutdown,
                get_count,
                get_handle,
                get_temp,
                get_util,
                get_mem,
            })
        }

        fn sample(&self) -> Vec<NvmlDeviceReading> {
            let mut count = 0u32;
            if unsafe { (self.get_count)(&mut count) } != 0 || count == 0 {
                return Vec::new();
            }
            let mut out = Vec::with_capacity(count.min(8) as usize);
            for i in 0..count.min(8) {
                let mut handle: *mut c_void = std::ptr::null_mut();
                if unsafe { (self.get_handle)(i, &mut handle) } != 0 || handle.is_null() {
                    out.push(NvmlDeviceReading::default());
                    continue;
                }
                let temp_c = self.get_temp.and_then(|f| {
                    let mut t = 0u32;
                    (unsafe { f(handle, 0, &mut t) } == 0).then_some(t)
                });
                let util_pct = self.get_util.and_then(|f| {
                    let mut u = NvmlUtilization::default();
                    (unsafe { f(handle, &mut u) } == 0).then_some((u.gpu as f32).clamp(0.0, 100.0))
                });
                let vram_used_bytes = self.get_mem.and_then(|f| {
                    let mut m = NvmlMemory::default();
                    (unsafe { f(handle, &mut m) } == 0).then_some(m.used)
                });
                out.push(NvmlDeviceReading {
                    temp_c,
                    util_pct,
                    vram_used_bytes,
                });
            }
            out
        }
    }

    pub struct GpuPdhSampler {
        _pdh_lib: Option<HMODULE>,
        query: PdhHQuery,
        close_query: Option<FnPdhCloseQuery>,
        collect: Option<FnPdhCollectQueryData>,
        get_array: Option<FnPdhGetFormattedCounterArrayW>,
        c_engine: PdhHCounter,
        c_dedicated: PdhHCounter,
        c_shared: PdhHCounter,
        c_proc_dedicated: PdhHCounter,
        c_proc_shared: PdhHCounter,
        nvml: Option<NvmlApi>,
        primed: bool,
    }

    // PDH 句柄仅在单线程 Sampler 后台线程中持有与使用
    unsafe impl Send for GpuPdhSampler {}

    impl Drop for GpuPdhSampler {
        fn drop(&mut self) {
            if !self.query.is_null()
                && let Some(close) = self.close_query
            {
                unsafe {
                    let _ = close(self.query);
                }
            }
        }
    }

    fn wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn wstr_to_string(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while len < 512 && unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
    }

    impl Default for GpuPdhSampler {
        fn default() -> Self {
            Self::new()
        }
    }

    impl GpuPdhSampler {
        pub fn new() -> Self {
            let nvml = NvmlApi::load();
            let mut s = Self {
                _pdh_lib: None,
                query: std::ptr::null_mut(),
                close_query: None,
                collect: None,
                get_array: None,
                c_engine: std::ptr::null_mut(),
                c_dedicated: std::ptr::null_mut(),
                c_shared: std::ptr::null_mut(),
                c_proc_dedicated: std::ptr::null_mut(),
                c_proc_shared: std::ptr::null_mut(),
                nvml,
                primed: false,
            };
            let Ok(lib) = (unsafe { LoadLibraryW(w!("pdh.dll")) }) else {
                return s;
            };
            let (Some(p_open), Some(p_close), Some(p_add), Some(p_collect), Some(p_arr)) = (unsafe {
                (
                    GetProcAddress(lib, s!("PdhOpenQueryW")),
                    GetProcAddress(lib, s!("PdhCloseQuery")),
                    GetProcAddress(lib, s!("PdhAddEnglishCounterW")),
                    GetProcAddress(lib, s!("PdhCollectQueryData")),
                    GetProcAddress(lib, s!("PdhGetFormattedCounterArrayW")),
                )
            }) else {
                return s;
            };
            let open_query: FnPdhOpenQueryW = unsafe { transmute(p_open) };
            let close_query: FnPdhCloseQuery = unsafe { transmute(p_close) };
            let add_counter: FnPdhAddEnglishCounterW = unsafe { transmute(p_add) };
            let collect: FnPdhCollectQueryData = unsafe { transmute(p_collect) };
            let get_array: FnPdhGetFormattedCounterArrayW = unsafe { transmute(p_arr) };

            let mut query: PdhHQuery = std::ptr::null_mut();
            if unsafe { open_query(std::ptr::null(), 0, &mut query) } != 0 || query.is_null() {
                return s;
            }
            let p_eng = wide_z(r"\GPU Engine(*)\Utilization Percentage");
            let p_ded = wide_z(r"\GPU Adapter Memory(*)\Dedicated Usage");
            let p_shr = wide_z(r"\GPU Adapter Memory(*)\Shared Usage");
            let p_pded = wide_z(r"\GPU Process Memory(*)\Dedicated Usage");
            let p_pshr = wide_z(r"\GPU Process Memory(*)\Shared Usage");

            let mut c_eng: PdhHCounter = std::ptr::null_mut();
            let mut c_ded: PdhHCounter = std::ptr::null_mut();
            let mut c_shr: PdhHCounter = std::ptr::null_mut();
            let mut c_pded: PdhHCounter = std::ptr::null_mut();
            let mut c_pshr: PdhHCounter = std::ptr::null_mut();

            let _ = unsafe { add_counter(query, p_eng.as_ptr(), 0, &mut c_eng) };
            let _ = unsafe { add_counter(query, p_ded.as_ptr(), 0, &mut c_ded) };
            let _ = unsafe { add_counter(query, p_shr.as_ptr(), 0, &mut c_shr) };
            let _ = unsafe { add_counter(query, p_pded.as_ptr(), 0, &mut c_pded) };
            let _ = unsafe { add_counter(query, p_pshr.as_ptr(), 0, &mut c_pshr) };

            // 首次采样作为差分基线
            let primed = unsafe { collect(query) } == 0;

            s._pdh_lib = Some(lib);
            s.query = query;
            s.close_query = Some(close_query);
            s.collect = Some(collect);
            s.get_array = Some(get_array);
            s.c_engine = c_eng;
            s.c_dedicated = c_ded;
            s.c_shared = c_shr;
            s.c_proc_dedicated = c_pded;
            s.c_proc_shared = c_pshr;
            s.primed = primed;
            s
        }

        fn read_counter<T>(&self, counter: PdhHCounter, format: u32, convert: impl Fn(PdhFmtValue) -> Option<T>) -> Vec<(String, T)> {
            let Some(get_arr) = self.get_array else { return Vec::new() };
            if counter.is_null() {
                return Vec::new();
            }
            // 两次调用之间实例数量可能增加，重新按最新容量申请对齐的缓冲区。
            for _ in 0..3 {
                let (mut bytes, mut count) = (0, 0);
                let status = unsafe { get_arr(counter, format, &mut bytes, &mut count, std::ptr::null_mut()) };
                if status != PDH_MORE_DATA || bytes == 0 {
                    tracing::debug!(target: "luma::gpu", status, format, "计数器容量查询失败");
                    break;
                }
                let size = std::mem::size_of::<PdhFmtCounterValueItemW>();
                let mut raw = vec![std::mem::MaybeUninit::<PdhFmtCounterValueItemW>::zeroed(); (bytes as usize).div_ceil(size)];
                let status = unsafe { get_arr(counter, format, &mut bytes, &mut count, raw.as_mut_ptr().cast()) };
                if status == PDH_MORE_DATA {
                    continue;
                }
                if status != 0 || count as usize > raw.len() {
                    tracing::debug!(target: "luma::gpu", status, format, "计数器读取失败");
                    break;
                }
                let items = unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<PdhFmtCounterValueItemW>(), count as usize) };
                return items.iter().filter(|it| valid_sample(it.fmt_value.c_status)).filter_map(|it| {
                    let value = convert(it.fmt_value.val)?;
                    Some((unsafe { wstr_to_string(it.sz_name) }, value))
                }).collect();
            }
            Vec::new()
        }

        fn read_counter_doubles(&self, counter: PdhHCounter) -> Vec<(String, f64)> {
            self.read_counter(counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, |raw| {
                let v = unsafe { raw.double_val };
                (v.is_finite() && v >= 0.).then_some(v)
            })
        }

        fn read_counter_large(&self, counter: PdhHCounter) -> Vec<(String, u64)> {
            self.read_counter(counter, PDH_FMT_LARGE, |raw| {
                u64::try_from(unsafe { raw.large_val }).ok()
            })
        }

        pub fn sample(&mut self) -> GpuPdhSnapshot {
            let mut snap = GpuPdhSnapshot::default();
            if let Some(nvml) = &self.nvml {
                snap.nvml_devices = nvml.sample();
            }
            let Some(collect) = self.collect else {
                return snap;
            };
            if self.query.is_null() {
                return snap;
            }
            if unsafe { collect(self.query) } != 0 {
                return snap;
            }
            if !self.primed {
                self.primed = true;
            }

            snap.collect_engines(self.read_counter_doubles(self.c_engine));

            // 2. 系统级专用 / 共享 GPU 内存（按 LUID 聚合）
            for (inst, bytes) in self.read_counter_large(self.c_dedicated) {
                if let Some(luid) = parse_gpu_luid(&inst) {
                    let e = snap.dedicated_bytes_by_luid.entry(luid).or_insert(0);
                    *e = (*e).max(bytes);
                }
            }
            for (inst, bytes) in self.read_counter_large(self.c_shared) {
                if let Some(luid) = parse_gpu_luid(&inst) {
                    let e = snap.shared_bytes_by_luid.entry(luid).or_insert(0);
                    *e = (*e).max(bytes);
                }
            }

            // 3. 按进程专用 / 共享 GPU 内存（按 PID 聚合）
            for (inst, bytes) in self.read_counter_large(self.c_proc_dedicated) {
                if let Some(pid) = parse_gpu_pid(&inst) && pid != 0 {
                    *snap.per_pid_dedicated_bytes.entry(pid).or_insert(0) += bytes;
                }
            }
            for (inst, bytes) in self.read_counter_large(self.c_proc_shared) {
                if let Some(pid) = parse_gpu_pid(&inst) && pid != 0 {
                    *snap.per_pid_shared_bytes.entry(pid).or_insert(0) += bytes;
                }
            }

            snap
        }
    }

    fn read_reg_string(hkey: HKEY, val_name: PCWSTR) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut cb = (buf.len() * 2) as u32;
        if unsafe {
            RegQueryValueExW(
                hkey,
                val_name,
                None,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut cb),
            )
        }
        .is_ok()
        {
            let chars = (cb as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..chars])
                .trim_matches('\0')
                .trim()
                .to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        None
    }

    /// 从注册表 Display Class 读取显卡驱动程序版本与日期
    pub fn read_gpu_driver_info(adapter_name: &str) -> (String, String) {
        let low_target = adapter_name.to_lowercase();
        let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        for idx in 0..8 {
            let sub = format!("{base}\\{idx:04}");
            let wide_sub = wide_z(&sub);
            let mut hkey = HKEY::default();
            if unsafe {
                RegOpenKeyExW(
                    HKEY_LOCAL_MACHINE,
                    PCWSTR(wide_sub.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut hkey,
                )
            }
            .is_ok()
            {
                let desc = read_reg_string(hkey, w!("DriverDesc")).unwrap_or_default();
                let ver = read_reg_string(hkey, w!("DriverVersion")).unwrap_or_default();
                let date = read_reg_string(hkey, w!("DriverDate")).unwrap_or_default();
                let _ = unsafe { RegCloseKey(hkey) };
                if !desc.is_empty()
                    && (desc.to_lowercase().contains(&low_target)
                        || low_target.contains(&desc.to_lowercase()))
                {
                    return (ver, date);
                }
            }
        }
        (String::new(), String::new())
    }
}

#[cfg(windows)]
pub use win_impl::{GpuPdhSampler, read_gpu_driver_info};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn multiple_adapters_new_samples_idle_and_missing_engines() {
        assert!(valid_sample(0) && valid_sample(1));
        assert!(!valid_sample(0xC000_0BC6));
        let mut snap = GpuPdhSnapshot::default();
        snap.collect_engines(vec![
            ("pid_42_luid_0x0_0x1_phys_0_eng_0_engtype_3D".into(), 2.),
            ("pid_42_luid_0x1_0x1_phys_0_eng_1_engtype_Copy".into(), 25.),
            ("pid_43_luid_0x1_0x1_phys_0_eng_1_engtype_Copy".into(), 14.),
            ("pid_44_luid_0x1_0x1_phys_0_eng_2_engtype_Copy".into(), 12.),
            ("pid_44_luid_0x1_0x1_phys_0_eng_0_engtype_3D".into(), 0.),
        ]);
        let intel = 0x1_0000_0001;
        assert_eq!(snap.overall_pct_by_luid[&1], 2.);
        assert_eq!(snap.overall_pct_by_luid[&intel], 39.);
        assert_eq!(snap.engine_pct_by_luid[&intel][0], Some(0.));
        assert_eq!(snap.engine_pct_by_luid[&intel][2], None);
        assert_eq!(snap.per_pid_gpu[&42], (25., intel, "Copy".to_owned()));
    }

    #[test]
    fn parses_pdh_gpu_engine_and_luid_instances() {
        let inst = "pid_4120_luid_0x00000000_0x00012A3F_phys_0_eng_0_engtype_3D";
        let (pid, luid, eng) = parse_gpu_engine_instance(inst).expect("parse engine");
        assert_eq!(pid, 4120);
        assert_eq!(luid, 0x0001_2A3F);
        assert_eq!(eng, "3D");
        assert_eq!(classify_engine_bucket(&eng), Some(0));

        let mem_inst = "luid_0x00000001_0x0000ABCD_phys_0";
        assert_eq!(parse_gpu_luid(mem_inst), Some(0x0000_0001_0000_ABCD));
        assert_eq!(classify_engine_bucket("Copy"), Some(1));
        assert_eq!(classify_engine_bucket("VideoEncode"), Some(2));
        assert_eq!(classify_engine_bucket("VideoDecode"), Some(3));
    }
}

#[cfg(windows)]
pub(crate) mod device {
    use std::{collections::HashMap, time::Instant};
    use windows::{
        Wdk::Graphics::Direct3D::*,
        Win32::{
            Foundation::LUID,
            Graphics::{DXCore::*, Dxgi::DXGI_ADAPTER_DESC1},
        },
        core::PWSTR,
    };

    use std::ffi::c_void;
    use windows::core::{GUID, HRESULT, IUnknown, Interface};

    #[repr(transparent)]
    #[derive(Clone)]
    struct Adapter1(IUnknown);
    #[repr(C)]
    struct Adapter1Vtable {
        base: IDXCoreAdapter_Vtbl,
        property_with_input: unsafe extern "system" fn(
            *mut c_void,
            DXCoreAdapterProperty,
            usize,
            *const c_void,
            usize,
            *mut c_void,
        ) -> HRESULT,
    }
    unsafe impl Interface for Adapter1 {
        type Vtable = Adapter1Vtable;
        const IID: GUID = GUID::from_u128(0xa0783366_cfa3_43be_9d79_55b2da97c63c);
    }
    #[repr(C)]
    struct EngineName {
        physical: u32,
        index: u32,
        length: u32,
        name: *mut u16,
    }
    impl Adapter1 {
        fn property<T>(&self, property: u32, input: &T) -> Option<u32> {
            let mut result = 0u32;
            unsafe {
                (self.vtable().property_with_input)(
                    self.as_raw(),
                    DXCoreAdapterProperty(property),
                    size_of::<T>(),
                    (input as *const T).cast(),
                    4,
                    (&raw mut result).cast(),
                )
                .ok()
                .ok()?;
            }
            Some(result)
        }
        fn name(&self, i: u32) -> Option<String> {
            let mut buf = [0u16; 128];
            let request = EngineName {
                physical: 0,
                index: i,
                length: buf.len() as u32,
                name: buf.as_mut_ptr(),
            };
            self.property(17, &request)?;
            let len = buf.iter().position(|v| *v == 0)?;
            String::from_utf16(&buf[..len]).ok()
        }
    }

    const RENDER: u32 = 1;
    const DISPLAY: u32 = 2;
    const SOFTWARE: u32 = 4;
    const INDIRECT: u32 = 64;
    const PARAVIRTUAL: u32 = 128;
    const PHYSICAL_COUNT: DXCoreAdapterProperty = DXCoreAdapterProperty(15);
    const MEMORY: DXCoreAdapterState = DXCoreAdapterState(2);
    const ENGINE: DXCoreAdapterState = DXCoreAdapterState(4);

    struct Adapter(u32);
    impl Drop for Adapter {
        fn drop(&mut self) {
            unsafe {
                let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 });
            }
        }
    }

    impl Adapter {
        fn open(id: LUID) -> Option<Self> {
            let mut open = D3DKMT_OPENADAPTERFROMLUID {
                AdapterLuid: id,
                hAdapter: 0,
            };
            unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.ok().ok()?;
            Some(Self(open.hAdapter))
        }
        fn query<T>(&self, ty: KMTQUERYADAPTERINFOTYPE, mut data: T) -> Option<T> {
            let mut q = D3DKMT_QUERYADAPTERINFO {
                hAdapter: self.0,
                Type: ty,
                pPrivateDriverData: (&raw mut data).cast(),
                PrivateDriverDataSize: size_of::<T>() as u32,
            };
            unsafe { D3DKMTQueryAdapterInfo(&mut q) }.ok().ok()?;
            Some(data)
        }
        fn hardware_key(&self) -> Option<String> {
            let mut buf = [0u16; 1024];
            let mut count = buf.len() as u32;
            self.query(
                KMTQAITYPE_PHYSICALADAPTERPNPKEY,
                D3DKMT_QUERY_PHYSICAL_ADAPTER_PNP_KEY {
                    PhysicalAdapterIndex: 0,
                    PnPKeyType: D3DKMT_PNP_KEY_HARDWARE,
                    pDest: PWSTR(buf.as_mut_ptr()),
                    pCchDest: &mut count,
                },
            )?;
            let n = buf.iter().position(|&v| v == 0)?;
            let key = String::from_utf16(&buf[..n]).ok()?.to_ascii_lowercase();
            (!key.is_empty() && key.matches('\\').count() >= 2).then_some(key)
        }
    }

    fn property<T: Default>(a: &IDXCoreAdapter, p: DXCoreAdapterProperty) -> Option<T> {
        let mut value = T::default();
        unsafe { a.GetProperty(p, size_of::<T>(), (&raw mut value).cast()) }.ok()?;
        Some(value)
    }

    #[repr(C)]
    struct EngineInput {
        index: [u32; 2],
        process_id: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct EngineOutput {
        running_time: u64,
        process_query_succeeded: u8,
    }

    fn engine_time(adapter: &IDXCoreAdapter, i: u32) -> Option<u64> {
        let input = EngineInput {
            index: [0, i],
            process_id: 0,
        };
        let mut output = EngineOutput::default();
        let input_size = size_of::<EngineInput>();
        let output_size = size_of::<EngineOutput>();
        let result = unsafe {
            adapter.QueryState(
                ENGINE,
                input_size,
                Some((&raw const input).cast()),
                output_size,
                (&raw mut output).cast(),
            )
        };
        #[cfg(test)]
        if i == 0 && std::env::var("LUMA_GPU_PROBE").as_deref() == Ok("1") {
            println!(
                "engine_query input={input_size} output={output_size} hr={:08x}",
                result
                    .as_ref()
                    .err()
                    .map(|e| e.code().0)
                    .unwrap_or_default()
            );
        }
        result.ok().map(|_| output.running_time)
    }

    fn state<T: Default>(
        a: &IDXCoreAdapter,
        s: DXCoreAdapterState,
        details: [u32; 2],
    ) -> Option<T> {
        let mut result = T::default();
        unsafe {
            a.QueryState(
                s,
                size_of_val(&details),
                Some(details.as_ptr().cast()),
                size_of::<T>(),
                (&raw mut result).cast(),
            )
        }
        .ok()?;
        Some(result)
    }

    #[derive(Default)]
    pub struct Probe {
        pci: (u32, u32, u32, u32),
        pub hardware: Option<bool>,
        pub integrated: Option<bool>,
        pub flags: Option<u32>,
        pub address: Option<(u32, u32, u32)>,
        key: Option<String>,
        pub dedicated: Option<u64>,
        pub shared: Option<u64>,
        pub engines: [Option<f32>; 7],
        pub peak: Option<f32>,
        pub nodes: usize,
        pub physical_count: Option<u32>,
        pub memory_supported: bool,
        pub engine_supported: bool,
    }

    #[derive(Default)]
    pub struct Samples {
        times: HashMap<(u64, u32), (Instant, u64)>,
    }

    fn busy(previous: u64, current: u64, elapsed: u128) -> Option<f32> {
        let delta = current.checked_sub(previous)? as u128;
        if elapsed == 0 || delta > elapsed + elapsed / 10 {
            return None;
        }
        Some((100.0 * delta as f64 / elapsed as f64).min(100.0) as f32)
    }

    // 仅从系统目录加载可选的 DXCore 工厂入口。
    fn dxcore_factory() -> Option<IDXCoreAdapterFactory> {
        use std::sync::OnceLock;
        use windows::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        use windows::core::{s, w};
        type Create = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;
        static CREATE: OnceLock<Option<Create>> = OnceLock::new();
        let create = (*CREATE.get_or_init(|| unsafe {
            let module = LoadLibraryExW(w!("dxcore.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let addr = GetProcAddress(module, s!("DXCoreCreateAdapterFactory"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(addr))
        }))?;
        let mut raw = std::ptr::null_mut();
        unsafe { create(&IDXCoreAdapterFactory::IID, &mut raw) }.ok().ok()?;
        (!raw.is_null()).then(|| unsafe { IDXCoreAdapterFactory::from_raw(raw) })
    }

    impl Samples {
        pub fn sample(&mut self, desc: &DXGI_ADAPTER_DESC1) -> Probe {
            let id = desc.AdapterLuid;
            let luid = (id.HighPart as u64) << 32 | id.LowPart as u64;
            let mut p = Probe {
                pci: (desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision),
                ..Default::default()
            };
            let handle = Adapter::open(id);
            if let Some(h) = &handle {
                p.flags = h
                    .query(KMTQAITYPE_ADAPTERTYPE, D3DKMT_ADAPTERTYPE::default())
                    .map(|t| unsafe { t.Anonymous.Value });
                p.address = h
                    .query(KMTQAITYPE_ADAPTERADDRESS, D3DKMT_ADAPTERADDRESS::default())
                    .map(|a| (a.BusNumber, a.DeviceNumber, a.FunctionNumber))
                    .filter(|&(b, d, f)| (b, d, f) != (0, 0, 0) && b <= 255 && d <= 31 && f <= 7);
                p.key = h.hardware_key();
            }
            let Some(adapter) = dxcore_factory().and_then(|f| unsafe {
                f.GetAdapterByLuid::<IDXCoreAdapter>(&id).ok()
            }) else {
                return p;
            };
            p.hardware = property::<u8>(&adapter, IsHardware).map(|v| v != 0);
            p.integrated = property::<u8>(&adapter, IsIntegrated).map(|v| v != 0);
            p.physical_count =
                property::<u32>(&adapter, PHYSICAL_COUNT).filter(|&n| n > 0 && n <= 64);
            if p.hardware == Some(false) || p.flags.is_some_and(|v| v & (SOFTWARE | INDIRECT) != 0)
            {
                return p;
            }
            p.memory_supported = unsafe { adapter.IsQueryStateSupported(MEMORY) };
            p.engine_supported = unsafe { adapter.IsQueryStateSupported(ENGINE) };
            if p.memory_supported
                && let Some(n) = p.physical_count
            {
                let resident = |kind| {
                    (0..n).try_fold(0u64, |sum, physical| {
                        let [_, bytes] = state::<[u64; 2]>(&adapter, MEMORY, [physical, kind])?;
                        sum.checked_add(bytes)
                    })
                };
                p.dedicated = resident(0);
                p.shared = resident(1);
            }
            if p.engine_supported && p.physical_count == Some(1) {
                let ext = adapter.cast::<Adapter1>().ok();
                let count = ext
                    .as_ref()
                    .and_then(|a| a.property(16, &0u32))
                    .filter(|&n| n <= 64);
                #[cfg(test)]
                if std::env::var("LUMA_GPU_PROBE").as_deref() == Ok("1") {
                    println!(
                        "dxcore luid={luid:016x} extended={} engines={count:?}",
                        ext.is_some()
                    );
                }
                for i in 0..count.unwrap_or(64) {
                    let native_name = ext.as_ref().and_then(|a| a.name(i));
                    let native_slot = native_name
                        .as_deref()
                        .and_then(super::classify_engine_bucket);
                    let ty = handle
                        .as_ref()
                        .and_then(|h| {
                            h.query(
                                KMTQAITYPE_NODEMETADATA,
                                D3DKMT_NODEMETADATA {
                                    NodeOrdinalAndAdapterIndex: i,
                                    ..Default::default()
                                },
                            )
                        })
                        .map(|m| m.NodeData.EngineType);
                    let time = engine_time(&adapter, i);
                    #[cfg(test)]
                    if std::env::var("LUMA_GPU_PROBE").as_deref() == Ok("1") {
                        println!(
                            "node luid={luid:016x} id={i} name={native_name:?} type={ty:?} running_us={time:?}"
                        );
                    }
                    let Some(time) = time else {
                        self.times.remove(&(luid, i));
                        if count.is_none() {
                            break;
                        }
                        continue;
                    };
                    p.nodes += 1;
                    let now = Instant::now();
                    let Some((before, old)) = self.times.insert((luid, i), (now, time)) else {
                        continue;
                    };
                    let Some(usage) = busy(old, time, now.duration_since(before).as_micros())
                    else {
                        continue;
                    };
                    p.peak = Some(p.peak.unwrap_or_default().max(usage));
                    let slot = match ty {
                        Some(DXGK_ENGINE_TYPE_3D) => 0,
                        Some(DXGK_ENGINE_TYPE_COPY) => 1,
                        Some(DXGK_ENGINE_TYPE_VIDEO_ENCODE) => 2,
                        Some(DXGK_ENGINE_TYPE_VIDEO_DECODE) => 3,
                        Some(DXGK_ENGINE_TYPE_VIDEO_PROCESSING) => 4,
                        _ => {
                            if let Some(i) = native_slot {
                                i
                            } else {
                                continue;
                            }
                        }
                    };
                    p.engines[slot] = Some(p.engines[slot].unwrap_or_default().max(usage));
                }
            }
            p
        }
    }

    impl Probe {
        pub fn classification(&self, all: &[Probe]) -> (Option<&'static str>, bool) {
            if self.hardware == Some(false)
                || self.flags.is_some_and(|v| v & (SOFTWARE | INDIRECT) != 0)
            {
                return (Some("non_hardware_or_indirect"), false);
            }
            if self.hardware == Some(true) {
                return (None, false);
            }
            let mut suspect = false;
            for other in all
                .iter()
                .filter(|a| a.hardware == Some(true) && a.pci == self.pci)
            {
                let key = self.key.as_ref().zip(other.key.as_ref());
                let bus = self.address.zip(other.address);
                if key.is_some_and(|(x, y)| x != y) || bus.is_some_and(|(x, y)| x != y) {
                    continue;
                }
                if self
                    .flags
                    .is_some_and(|v| v & (RENDER | DISPLAY) == DISPLAY)
                {
                    return (Some("display_only_companion"), false);
                }
                if self.flags.is_none_or(|v| v & PARAVIRTUAL == 0)
                    && (key.is_some() || bus.is_some())
                {
                    return (Some("same_physical_adapter"), false);
                }
                suspect = true;
            }
            (None, suspect)
        }
        pub fn has_key(&self) -> bool {
            self.key.is_some()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn matching_name_and_idle_never_remove_a_real_second_adapter() {
            let physical = || Probe {
                hardware: Some(true),
                address: Some((0, 2, 0)),
                ..Default::default()
            };
            let active = [physical()];
            assert_eq!(physical().classification(&active), (None, false));
            let fake = Probe {
                flags: Some(0x106),
                ..Default::default()
            };
            assert_eq!(
                fake.classification(&active),
                (Some("non_hardware_or_indirect"), false)
            );
            let real = Probe {
                hardware: Some(true),
                flags: Some(0x1a1),
                ..Default::default()
            };
            assert_eq!(real.classification(&active), (None, false));
            assert_eq!(Probe::default().classification(&active), (None, true));
            let other = Probe {
                address: Some((3, 0, 0)),
                ..Default::default()
            };
            assert_eq!(other.classification(&active), (None, false));
            let duplicate = Probe {
                address: Some((0, 2, 0)),
                ..Default::default()
            };
            assert_eq!(
                duplicate.classification(&active),
                (Some("same_physical_adapter"), false)
            );
            let companion = Probe {
                flags: Some(DISPLAY),
                ..Default::default()
            };
            assert_eq!(
                companion.classification(&active),
                (Some("display_only_companion"), false)
            );
        }
        #[test]
        fn engine_reset_is_missing_not_idle() {
            assert_eq!(busy(0, 250000, 1000000), Some(25.));
            assert_eq!(busy(77, 77, 1000000), Some(0.));
            assert_eq!(busy(99, 0, 1000000), None);
            assert_eq!(busy(0, 9999999, 1000000), None);
        }
    }
}
