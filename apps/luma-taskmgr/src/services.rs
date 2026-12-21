use crate::{
    model::{Key, ServiceEntry},
    sample::Details,
};
use std::mem::{size_of, size_of_val};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_MORE_DATA};
use windows::Win32::System::Services::*;
use windows::core::PCWSTR;

struct Manager(SC_HANDLE);
impl Drop for Manager {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceOp {
    Start,
    Stop,
    Restart,
}

fn status(value: SERVICE_STATUS_CURRENT_STATE) -> &'static str {
    match value {
        SERVICE_RUNNING => "正在运行",
        SERVICE_PAUSED => "已暂停",
        SERVICE_START_PENDING => "正在启动",
        SERVICE_STOP_PENDING => "正在停止",
        SERVICE_CONTINUE_PENDING => "正在恢复",
        SERVICE_PAUSE_PENDING => "正在暂停",
        SERVICE_STOPPED => "已停止",
        _ => "未知",
    }
}

fn start_type_label(t: SERVICE_START_TYPE) -> &'static str {
    match t {
        SERVICE_BOOT_START => "引导",
        SERVICE_SYSTEM_START => "系统",
        SERVICE_AUTO_START => "自动",
        SERVICE_DEMAND_START => "手动",
        SERVICE_DISABLED => "已禁用",
        _ => "未知",
    }
}

// 仅在打开服务页时枚举当前用户可见的活动服务（属性页单进程关联服务）。
pub fn list(key: Key) -> Details {
    if key.pid == 0 {
        return Ok(Vec::new());
    }
    let manager = Manager(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }
            .map_err(|_| "无法访问服务管理器")?,
    );
    let mut resume = 0;
    let mut rows = Vec::new();
    let mut storage = vec![0usize; (256 * 1024) / size_of::<usize>()];
    loop {
        let last = resume;
        let (mut needed, mut count) = (0, 0);
        let buf = unsafe {
            std::slice::from_raw_parts_mut(
                storage.as_mut_ptr().cast::<u8>(),
                size_of_val(storage.as_slice()),
            )
        };
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(buf),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        if let Err(e) = &result
            && (e.code() != ERROR_MORE_DATA.to_hresult() || resume == last || count == 0)
        {
            return Err("无法枚举此进程的服务");
        }
        if count as usize > buf.len() / size_of::<ENUM_SERVICE_STATUS_PROCESSW>() {
            return Err("服务列表长度异常");
        }
        let services = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        for entry in services {
            let info = entry.ServiceStatusProcess;
            if info.dwProcessId != key.pid || info.dwCurrentState == SERVICE_STOPPED {
                continue;
            }
            let name = unsafe { entry.lpServiceName.to_string() }.map_err(|_| "服务名不可用")?;
            let label = unsafe { entry.lpDisplayName.to_string() }.unwrap_or_else(|_| name.clone());
            rows.push([name, status(info.dwCurrentState).into(), label]);
        }
        if result.is_ok() {
            break;
        }
    }
    rows.sort_unstable_by(|a, b| a[0].cmp(&b[0]));
    rows.dedup_by(|a, b| a[0] == b[0]);
    Ok(rows)
}

/// 枚举系统全部 Win32 服务（含正在运行与已停止），供主界面「服务」页使用。
pub fn list_all_services() -> Result<Vec<ServiceEntry>, &'static str> {
    let manager = Manager(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }
            .map_err(|_| "无法访问服务管理器")?,
    );
    let mut resume = 0;
    let mut out = Vec::new();
    // Win32 EnumServicesStatusExW 缓冲区上限为 256 KB，超过将返回 ERROR_INVALID_PARAMETER
    let mut storage = vec![0usize; (64 * 1024) / size_of::<usize>()];
    let mut cfg_buf = vec![0u8; 8192];

    loop {
        let last = resume;
        let (mut needed, mut count) = (0, 0);
        let buf = unsafe {
            std::slice::from_raw_parts_mut(
                storage.as_mut_ptr().cast::<u8>(),
                size_of_val(storage.as_slice()),
            )
        };
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(buf),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        if let Err(e) = &result {
            if e.code() != ERROR_MORE_DATA.to_hresult() || (resume == last && count == 0) {
                if !out.is_empty() {
                    break;
                }
                return Err("无法枚举系统服务列表");
            }
        }
        if count as usize > buf.len() / size_of::<ENUM_SERVICE_STATUS_PROCESSW>() {
            return Err("服务列表长度异常");
        }
        let services = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        for entry in services {
            let info = entry.ServiceStatusProcess;
            let Ok(name) = (unsafe { entry.lpServiceName.to_string() }) else {
                continue;
            };
            let display_name =
                unsafe { entry.lpDisplayName.to_string() }.unwrap_or_else(|_| name.clone());

            let mut start_type = String::from("—");
            let mut group = String::from("—");
            if let Ok(svc) =
                unsafe { OpenServiceW(manager.0, entry.lpServiceName, SERVICE_QUERY_CONFIG) }
            {
                let svc = ServiceHandle(svc);
                let mut cb_needed = 0u32;
                let ok = unsafe {
                    QueryServiceConfigW(
                        svc.0,
                        Some(cfg_buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>()),
                        cfg_buf.len() as u32,
                        &mut cb_needed,
                    )
                };
                if ok.is_ok() {
                    let cfg = unsafe { &*(cfg_buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()) };
                    start_type = start_type_label(cfg.dwStartType).into();
                    if !cfg.lpLoadOrderGroup.is_null()
                        && let Ok(g) = unsafe { cfg.lpLoadOrderGroup.to_string() }
                        && !g.is_empty()
                    {
                        group = g;
                    }
                }
            }

            out.push(ServiceEntry {
                name,
                display_name,
                pid: info.dwProcessId,
                status: status(info.dwCurrentState).into(),
                running: info.dwCurrentState == SERVICE_RUNNING,
                start_type,
                group,
            });
        }
        if result.is_ok() {
            break;
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.dedup_by(|a, b| a.name == b.name);
    Ok(out)
}

pub fn control_service(name: &str, op: ServiceOp) -> Result<(), String> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let manager = Manager(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|_| "无法连接服务管理器".to_string())?,
    );
    let access = match op {
        ServiceOp::Start => SERVICE_START | SERVICE_QUERY_STATUS,
        ServiceOp::Stop => SERVICE_STOP | SERVICE_QUERY_STATUS,
        ServiceOp::Restart => SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS,
    };
    let svc = ServiceHandle(
        unsafe { OpenServiceW(manager.0, PCWSTR(wide.as_ptr()), access) }.map_err(|e| {
            if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                "权限不足：请以管理员身份运行任务管理器以控制此服务".to_string()
            } else {
                format!("无法打开服务 {name}")
            }
        })?,
    );

    if matches!(op, ServiceOp::Stop | ServiceOp::Restart) {
        let mut st = SERVICE_STATUS::default();
        if let Err(e) = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st) } {
            if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                return Err("权限不足：系统拒绝停止此服务".to_string());
            }
            if op == ServiceOp::Stop {
                return Err(format!("停止服务 {name} 失败"));
            }
        }
        if op == ServiceOp::Restart {
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
    }
    if matches!(op, ServiceOp::Start | ServiceOp::Restart) {
        unsafe { StartServiceW(svc.0, None) }.map_err(|e| {
            if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                "权限不足：系统拒绝启动此服务".to_string()
            } else {
                format!("启动服务 {name} 失败")
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_is_not_a_service_host() {
        assert!(list(Key::default()).unwrap().is_empty());
        assert_eq!(status(SERVICE_RUNNING), "正在运行");
        assert_eq!(status(SERVICE_PAUSED), "已暂停");
        assert_eq!(status(SERVICE_STATUS_CURRENT_STATE(88)), "未知");
    }

    #[test]
    fn test_binary_has_no_services() {
        let test = Key {
            pid: std::process::id(),
            born: 0,
        };
        assert!(list(test).expect("读取本地服务").is_empty());
    }
}
