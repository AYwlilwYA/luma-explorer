//! Windows clipboard reader/writer and one-click Project / System action launchers.

use shell_core::SystemActionKind;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

/// Reads UTF-16 text from the Windows clipboard without blocking or panicking.
pub fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle: HANDLE = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            if handle.0.is_null() {
                return None;
            }
            let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            // P2 ⑥: Bound UTF-16 scan by GlobalSize (and 2048-char cap) so malformed payloads never over-read.
            let max_u16 = (GlobalSize(HGLOBAL(handle.0)) / std::mem::size_of::<u16>()).min(2048);
            let mut len = 0usize;
            while len < max_u16 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Copies UTF-16 text into the Windows clipboard.
pub fn write_clipboard_text(text: &str) -> bool {
    write_clipboard_text_with_owner(None, text)
}

/// Copies UTF-16 text into the Windows clipboard with an explicit owner HWND (P2 ⑥:
/// MSDN requires a non-NULL owner window when calling `EmptyClipboard` + `SetClipboardData`).
pub fn write_clipboard_text_with_owner(owner: Option<HWND>, text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        if OpenClipboard(owner).is_err() {
            return false;
        }
        let ok = (|| {
            if EmptyClipboard().is_err() {
                return false;
            }
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
                return false;
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0))).is_ok()
        })();
        let _ = CloseClipboard();
        ok
    }
}

// 在后台打开项目所在目录的终端。
pub fn open_project_terminal(dir: &str) {
    let dir = std::path::PathBuf::from(dir);
    run_bg_shell(move || {
        if let Err(error) = shell_core::suite_apps::open_terminal(&dir) {
            tracing::warn!(%error, "启动终端失败");
        }
    });
}

/// Persistent background STA worker for all `ShellExecuteW` / settings / launcher calls
/// so the foreground UI thread NEVER blocks on COM/DCOM/UWP activation (0ms UI latency).
fn bg_shell_tx() -> &'static std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>> =
        std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new()
            .name("luma-bg-actions".to_string())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                    );
                }
                while let Ok(job) = rx.recv() {
                    job();
                }
                unsafe {
                    windows::Win32::System::Com::CoUninitialize();
                }
            });
        tx
    })
}

fn run_bg_shell(f: impl FnOnce() + Send + 'static) {
    let _ = bg_shell_tx().send(Box::new(f));
}

/// Opens VS Code in `dir` asynchronously on the background STA worker.
pub fn open_project_code(dir: &str) {
    let owned = dir.to_string();
    run_bg_shell(move || {
        let args = HSTRING::from(format!("/c code \"{owned}\""));
        let work_dir = HSTRING::from(owned);
        unsafe {
            let _ = ShellExecuteW(None, w!("open"), w!("cmd.exe"), &args, &work_dir, SW_HIDE);
        }
    });
}

/// Opens a folder in our built-in `luma-files.exe` (falling back to Windows Explorer if absent).
pub fn open_project_folder(dir: &str) {
    let owned = dir.to_string();
    run_bg_shell(move || {
        if let Ok(cur) = std::env::current_exe()
            && let Some(exe_dir) = cur.parent()
        {
            let luma = exe_dir.join("luma-files.exe");
            if luma.exists() {
                let mut cmd = std::process::Command::new(&luma);
                if !owned.is_empty() {
                    cmd.arg("--open").arg(&owned);
                }
                if cmd.spawn().is_ok() {
                    return;
                }
            }
        }
        let args = HSTRING::from(format!("\"{owned}\""));
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                &args,
                None,
                SW_SHOWNORMAL,
            );
        }
    });
}

/// 设置窗口可以长期存在，禁止继承启动者的管道和其他可继承句柄。
pub fn start_settings_page(page: usize) -> std::io::Result<(u32, std::os::windows::io::OwnedHandle, std::path::PathBuf)> {
    use std::os::windows::{ffi::OsStrExt, io::{FromRawHandle, OwnedHandle}};
    use windows::Win32::System::Threading::{
        CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
    };
    use windows::core::{PCWSTR, PWSTR};
    let app = shell_core::suite_apps::SuiteApp::Settings;
    let exe = app.installed_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, app.filename()))?;
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut command: Vec<u16> = format!("{} --tab {page}", app.filename()).encode_utf16().chain([0]).collect();
    let startup = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut process = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(PCWSTR(path.as_ptr()), Some(PWSTR(command.as_mut_ptr())), None, None,
            false, CREATE_NO_WINDOW, None, PCWSTR::null(), &startup, &mut process)
            .map_err(std::io::Error::other)?;
        drop(OwnedHandle::from_raw_handle(process.hThread.0));
        Ok((process.dwProcessId, OwnedHandle::from_raw_handle(process.hProcess.0), exe))
    }
}

/// Opens a URL or file/directory path with the default Windows handler asynchronously on the background STA worker.
pub fn open_url_or_path(target: &str) {
    let owned = target.to_string();
    run_bg_shell(move || {
        if let Some(page) = shell_core::suite_apps::settings_page(&owned)
            && start_settings_page(page).is_ok()
        {
            return;
        }
        let file = HSTRING::from(owned);
        unsafe {
            let _ = ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL);
        }
    });
}

/// Executes built-in system actions asynchronously on the background STA worker (0ms UI blocking).
pub fn execute_system_action(kind: SystemActionKind) {
    run_bg_shell(move || unsafe {
        match kind {
            SystemActionKind::LockScreen => {
                let _ = LockWorkStation();
            }
            SystemActionKind::TaskManager => {
                crate::quick_flyout::launch_registered_task_manager_async();
            }
            SystemActionKind::Settings => open_url_or_path("ms-settings:"),
            SystemActionKind::Terminal => {
                let dir = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
                if let Err(error) = shell_core::suite_apps::open_terminal(&dir) {
                    tracing::warn!(%error, "启动终端失败");
                }
            }
            SystemActionKind::ControlPanel => {
                // Launch Windows native Control Panel directly via explorer.exe so default file-manager
                // takeover (`Folder\shell\open\command` -> luma-files) never intercepts its CLSID UUID.
                let _ = std::process::Command::new(r"C:\Windows\explorer.exe")
                    .arg("shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}")
                    .spawn();
            }
            SystemActionKind::RestartExplorer => {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    w!("cmd.exe"),
                    w!("/c taskkill /f /im explorer.exe && start explorer.exe"),
                    None,
                    SW_HIDE,
                );
            }
            SystemActionKind::ToggleDockStyle | SystemActionKind::SafeExitShell => {}
        }
    });
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockContextMenuChoice {
    TaskManager,
    ControlPanel,
    ToggleDockStyle,
    RestartExplorer,
    SafeExitShell,
}

/// Moves `hwnd` to `(x, y)` while keeping `(w, h)` strictly unchanged.
/// Restores minimized windows asynchronously before repositioning.
pub fn move_window_preserve_size(hwnd: windows::Win32::Foundation::HWND, x: i32, y: i32, w: i32, h: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsZoomed, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE,
    };
    unsafe {
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            // Synchronous SW_RESTORE so SetWindowPos immediately moves the un-maximized/un-minimized HWND!
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Shows a native right-click popup menu on empty Dock space.
pub fn show_dock_context_menu(
    owner: windows::Win32::Foundation::HWND,
    screen_x: i32,
    screen_y: i32,
    current_style: shell_protocol::DockStyle,
) -> Option<DockContextMenuChoice> {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, PostMessageW, SetForegroundWindow,
        TrackPopupMenuEx, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
    };

    const CMD_TASKMGR: usize = 1001;
    const CMD_TOGGLE_STYLE: usize = 1002;
    const CMD_RESTART_EXPLORER: usize = 1003;
    const CMD_SAFE_EXIT: usize = 1004;

    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return None;
        };
        let style_label = HSTRING::from(format!(
            "切换 Dock 风格 (当前: {} -> {})",
            current_style.label(),
            current_style.toggled().label()
        ));
        let _ = AppendMenuW(hmenu, MF_STRING, CMD_TASKMGR, w!("任务管理器"));
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(hmenu, MF_STRING, CMD_TOGGLE_STYLE, &style_label);
        let _ = AppendMenuW(hmenu, MF_STRING, CMD_RESTART_EXPLORER, w!("重启资源管理器"));
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(hmenu, MF_STRING, CMD_SAFE_EXIT, w!("安全退出 LumaShell"));

        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
            screen_x,
            screen_y,
            owner,
            None,
        );
        let _ = PostMessageW(Some(owner), WM_NULL, Default::default(), Default::default());
        let _ = DestroyMenu(hmenu);

        match cmd.0 as usize {
            CMD_TASKMGR => Some(DockContextMenuChoice::TaskManager),
            CMD_TOGGLE_STYLE => Some(DockContextMenuChoice::ToggleDockStyle),
            CMD_RESTART_EXPLORER => Some(DockContextMenuChoice::RestartExplorer),
            CMD_SAFE_EXIT => Some(DockContextMenuChoice::SafeExitShell),
            _ => None,
        }
    }
}


#[path = "touch_keyboard.rs"]
mod touch_keyboard;

pub fn open_touch_keyboard() {
    touch_keyboard::request();
}

/// Opens Windows Pen & Ink / Whiteboard / Pen Settings (never launches Screen Snip!).
pub fn open_pen_workspace() {
    run_bg_shell(|| {
        unsafe {
            let r1 = ShellExecuteW(None, w!("open"), w!("ms-penworkspace:"), None, None, SW_SHOWNORMAL);
            if (r1.0 as isize) <= 32 {
                let r2 = ShellExecuteW(None, w!("open"), w!("ms-whiteboard-cmd:"), None, None, SW_SHOWNORMAL);
                if (r2.0 as isize) <= 32 {
                    let _ = ShellExecuteW(None, w!("open"), w!("ms-settings:pen"), None, None, SW_SHOWNORMAL);
                }
            }
        }
    });
}

/// Launches an application elevated ("以管理员身份运行").
pub fn launch_app_as_admin(path: &str) {
    let owned = path.to_string();
    run_bg_shell(move || {
        let file = windows::core::HSTRING::from(owned.as_str());
        unsafe {
            let _ = ShellExecuteW(None, w!("runas"), &file, None, None, SW_SHOWNORMAL);
        }
    });
}

/// Loads the current Windows user account picture as a circularly masked premultiplied BGRA bitmap.
/// Reads the real decoded image path from `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\*`
/// (with `ProgramData\Microsoft\User Account Pictures` PNG fallback — never `.accountpicture-ms` file icons!).
pub fn load_user_avatar_bgra() -> Option<crate::icon_extract::ExtractedIcon> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
    };

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    // 1. Official Windows Registry AccountPicture\Users\<SID>\Image192 / Image96 / Image448 / Image48
    unsafe {
        let root_w: Vec<u16> = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AccountPicture\\Users\0"
            .encode_utf16()
            .collect();
        let mut hroot = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(root_w.as_ptr()), Some(0), KEY_READ, &mut hroot).is_ok() {
            for idx in 0..16u32 {
                let mut name_buf = [0u16; 128];
                let mut name_len = name_buf.len() as u32;
                if RegEnumKeyExW(
                    hroot,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
                .is_err()
                {
                    break;
                }
                let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let sub_w: Vec<u16> = sub_name.encode_utf16().chain(Some(0)).collect();
                let mut hsub = HKEY::default();
                if RegOpenKeyExW(hroot, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hsub).is_ok() {
                    for val_name in ["Image192", "Image96", "Image448", "Image48"] {
                        let vw: Vec<u16> = val_name.encode_utf16().chain(Some(0)).collect();
                        let mut buf = [0u16; 512];
                        let mut ty = REG_VALUE_TYPE(0);
                        let mut cb = (buf.len() * 2) as u32;
                        if RegQueryValueExW(
                            hsub,
                            PCWSTR(vw.as_ptr()),
                            None,
                            Some(&mut ty),
                            Some(buf.as_mut_ptr() as *mut u8),
                            Some(&mut cb),
                        )
                        .is_ok()
                            && cb >= 2
                        {
                            let len = (cb as usize / 2).min(buf.len());
                            let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
                            let path_str = String::from_utf16_lossy(&buf[..end]).trim().to_string();
                            let pb = std::path::PathBuf::from(&path_str);
                            if pb.is_file() {
                                candidates.push(pb);
                            }
                        }
                    }
                    let _ = RegCloseKey(hsub);
                }
            }
            let _ = RegCloseKey(hroot);
        }
    }

    // 2. Fallback: ProgramData User Account Pictures (real PNG/BMP only, never .accountpicture-ms)
    if let Ok(pd) = std::env::var("PROGRAMDATA") {
        let base = std::path::PathBuf::from(pd).join("Microsoft").join("User Account Pictures");
        for name in ["user-192.png", "user-48.png", "user.png", "user.bmp"] {
            let p = base.join(name);
            if p.is_file() {
                candidates.push(p);
            }
        }
    }

    let sz = 96i32;
    unsafe {
        let co_inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mut result: Option<crate::icon_extract::ExtractedIcon> = None;
        for p in candidates {
            let Some(pstr) = p.to_str() else {
                continue;
            };
            let hpath = HSTRING::from(pstr);
            let Ok(factory): windows::core::Result<IShellItemImageFactory> =
                SHCreateItemFromParsingName(&hpath, None)
            else {
                continue;
            };
            let hbmp = factory
                .GetImage(SIZE { cx: sz, cy: sz }, SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT)
                .or_else(|_| factory.GetImage(SIZE { cx: sz, cy: sz }, SIIGBF_RESIZETOFIT));
            let Ok(hbmp) = hbmp else {
                continue;
            };
            let hdc = CreateCompatibleDC(None);
            if !hdc.0.is_null() {
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = sz;
                bi.bmiHeader.biHeight = -sz; // top-down
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                bi.bmiHeader.biCompression = BI_RGB.0;
                let mut bgra = vec![0u8; (sz * sz * 4) as usize];
                let rows = GetDIBits(
                    hdc,
                    hbmp,
                    0,
                    sz as u32,
                    Some(bgra.as_mut_ptr() as *mut _),
                    &mut bi,
                    DIB_RGB_COLORS,
                );
                let _ = DeleteDC(hdc);
                let _ = DeleteObject(hbmp.into());
                if rows > 0 {
                    // Apply smooth anti-aliased circular alpha mask + premultiply BGRA
                    let w = sz as f32;
                    let half = w * 0.5;
                    let rad = half - 1.0;
                    for y in 0..sz as usize {
                        for x in 0..sz as usize {
                            let dx = (x as f32 + 0.5) - half;
                            let dy = (y as f32 + 0.5) - half;
                            let dist = (dx * dx + dy * dy).sqrt();
                            let mask = (rad + 0.75 - dist).clamp(0.0, 1.0);
                            let idx = (y * sz as usize + x) * 4;
                            let orig_a = if bgra[idx + 3] == 0 { 255.0 } else { bgra[idx + 3] as f32 };
                            let a = ((orig_a * mask).round()).clamp(0.0, 255.0);
                            let af = a / 255.0;
                            bgra[idx] = (bgra[idx] as f32 * af).round() as u8;
                            bgra[idx + 1] = (bgra[idx + 1] as f32 * af).round() as u8;
                            bgra[idx + 2] = (bgra[idx + 2] as f32 * af).round() as u8;
                            bgra[idx + 3] = a as u8;
                        }
                    }
                    result = Some(crate::icon_extract::ExtractedIcon {
                        key: 0x4C55_4D41_4156_4154,
                        width: sz as u32,
                        height: sz as u32,
                        bgra_premul: bgra,
                    });
                    break;
                }
            } else {
                let _ = DeleteObject(hbmp.into());
            }
        }
        if co_inited {
            CoUninitialize();
        }
        result
    }
}

/// Probes Windows live power capability (`powrprof.dll!IsPwrHibernateAllowed`) and the
/// Start Menu power flyout visibility policy (`Explorer\FlyoutMenuSettings\ShowHibernateOption`).
/// Returns `true` when the system supports hibernation (S4 + hiberfil enabled) and the user has
/// not explicitly disabled the Hibernate option in Control Panel Power Options (`ShowHibernateOption == 0`).
pub fn is_hibernate_available() -> bool {
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
        REG_DWORD, REG_VALUE_TYPE,
    };

    let hw_allowed = unsafe {
        if let Ok(hmod) = LoadLibraryW(w!("powrprof.dll")) {
            let allowed = if let Some(proc_fn) =
                GetProcAddress(hmod, PCSTR(b"IsPwrHibernateAllowed\0".as_ptr()))
            {
                let f: unsafe extern "system" fn() -> u8 = std::mem::transmute(proc_fn);
                f() != 0
            } else {
                false
            };
            let _ = FreeLibrary(hmod);
            allowed
        } else {
            false
        }
    };
    if !hw_allowed {
        return false;
    }

    // Respect explicit Windows Power Options toggle when present:
    // HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FlyoutMenuSettings\ShowHibernateOption
    let subkey: Vec<u16> =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FlyoutMenuSettings"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
    let val_name: Vec<u16> = "ShowHibernateOption"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let mut ty = REG_VALUE_TYPE::default();
            let mut data: u32 = 1;
            let mut cb = std::mem::size_of::<u32>() as u32;
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                Some(&mut ty),
                Some((&mut data as *mut u32).cast::<u8>()),
                Some(&mut cb),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok && ty == REG_DWORD && cb == 4 && data == 0 {
                return false;
            }
        }
    }
    true
}

/// Executes Windows power actions (`sleep`, `hibernate`, `restart`, `shutdown`, `lock`) safely on background worker.
pub fn execute_power_action(kind: &str) {
    match kind {
        "sleep" => run_bg_shell(|| {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .spawn();
        }),
        "hibernate" => run_bg_shell(|| {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/h"])
                .spawn();
        }),
        "restart" => run_bg_shell(|| {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/r", "/t", "0"])
                .spawn();
        }),
        "shutdown" => run_bg_shell(|| {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/s", "/t", "0"])
                .spawn();
        }),
        _ => execute_system_action(shell_core::start_menu::SystemActionKind::LockScreen),
    }
}

/// Switches the active Windows IME input language via `Win+Space`.
pub fn toggle_ime_input_method() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_LWIN, VK_SPACE,
    };
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: VK_LWIN, ..Default::default() },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: VK_SPACE, ..Default::default() },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: VK_SPACE, dwFlags: KEYEVENTF_KEYUP, ..Default::default() },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: VK_LWIN, dwFlags: KEYEVENTF_KEYUP, ..Default::default() },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Opens Windows Microphone or Location privacy settings.
pub fn open_privacy_settings(kind: &str) {
    match kind {
        "location" => open_url_or_path("ms-settings:privacy-location"),
        "webcam" => open_url_or_path("ms-settings:privacy-webcam"),
        _ => open_url_or_path("ms-settings:privacy-microphone"),
    }
}
