use std::{
    fs::OpenOptions,
    io::Write,
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Diagnostics::ToolHelp::*, Pipes::GetNamedPipeServerProcessId, Threading::*},
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PWSTR},
};

fn image(id: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let mut b = vec![0u16; 32768];
        let mut n = b.len() as u32;
        let result =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        result.ok()?;
        Some(PathBuf::from(String::from_utf16(&b[..n as usize]).ok()?))
    }
}

fn local_apps(dir: &Path) -> windows::core::Result<Vec<(u32, String)>> {
    let mut apps = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(snap, &mut e);
        while next.is_ok() {
            let id = e.th32ProcessID;
            let n = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..n]).to_ascii_lowercase();
            if id != std::process::id()
                && (name.starts_with("luma")
                    || name.starts_with("shell-")
                    || name == "tray-bridge.exe"
                    || name == "openconsole.exe")
                && image(id).as_deref().and_then(Path::parent) == Some(dir)
            {
                apps.push((id, name));
            }
            next = Process32NextW(snap, &mut e);
        }
        let _ = CloseHandle(snap);
        if let Err(err) = next
            && err.code() != ERROR_NO_MORE_FILES.to_hresult()
        {
            return Err(err);
        }
    }
    Ok(apps)
}

unsafe extern "system" fn close_window(hwnd: HWND, lp: LPARAM) -> BOOL {
    unsafe {
        let mut id = 0;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut id));
        if id == lp.0 as u32 {
            let mut b = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut b);
            match String::from_utf16_lossy(&b[..n.max(0) as usize]).as_str() {
                "LumaSetupWindow" => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                "MyShellBroadcastWindow" | "MyShellZeroBarWindow" => {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                    return BOOL(0);
                }
                _ => {}
            }
        }
        BOOL(1)
    }
}

fn stop_index(id: u32) {
    if let Ok(mut pipe) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\luma-file-index-v1")
    {
        let mut server = 0;
        if unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut server) }.is_ok()
            && server == id
        {
            let _ = pipe.write_all(b"{\"cmd\":\"shutdown\"}\n");
            sleep(Duration::from_millis(60));
        }
    }
}

pub fn prepare() -> i32 {
    let Ok(exe) = std::env::current_exe() else {
        return 1;
    };
    let Some(root) = exe.parent() else { return 1 };
    if std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|d| d.join("Programs/Luma-r266"))
        .as_deref()
        != Some(root)
    {
        return 1;
    }
    for i in 0..60 {
        let Ok(apps) = local_apps(root) else { return 1 };
        if apps.is_empty() {
            return if platform_win32::takeover::cleanup(root).is_ok() {
                0
            } else {
                3
            };
        }
        let helper = platform_win32::task_takeover::shortcut_pid(root);
        if apps.iter().any(|(id, name)| {
            if name == "luma-taskmgr.exe" && Some(*id) == helper {
                return false;
            }
            !matches!(
                name.as_str(),
                "luma-setup.exe"
                    | "shell-host.exe"
                    | "luma-files.exe"
                    | "shell-watchdog.exe"
                    | "tray-bridge.exe"
            )
        }) {
            return 2;
        }
        // 退出桌面前撤销本安装的独立登录策略。
        if i == 0 {
            if platform_win32::takeover::prepare_desktop_uninstall(root).is_err() {
                return 3;
            }
            continue;
        }
        if helper.is_some() && platform_win32::task_takeover::set(root, false).is_err() {
            return 3;
        }
        for (id, name) in apps {
            match name.as_str() {
                "luma-files.exe" if i % 4 == 0 => stop_index(id),
                "shell-host.exe" | "luma-setup.exe" if i % 3 == 0 => unsafe {
                    let _ = EnumWindows(Some(close_window), LPARAM(id as isize));
                },
                _ => {}
            }
        }
        sleep(Duration::from_millis(200));
    }
    2
}
