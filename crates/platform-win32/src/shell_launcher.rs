use windows::Win32::{
    System::SystemInformation::GetSystemDirectoryW,
    UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId},
};

fn system_host(dir: &str, image: &str) -> bool {
    !dir.is_empty() && image.eq_ignore_ascii_case(&format!(r"{}\CustomShellHost.exe", dir.trim_end_matches('\\')))
}

// 只识别当前桌面的系统 Shell Launcher 持有者。
pub fn active() -> bool {
    unsafe {
        let hwnd = GetShellWindow();
        if hwnd.0.is_null() { return false; }
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 { return false; }
        let Some(image) = crate::process_exe_path_for_pid(pid) else { return false };
        let mut path = [0u16; 512];
        let n = GetSystemDirectoryW(Some(&mut path)) as usize;
        if n == 0 || n >= path.len() { return false; }
        let mut current = 0;
        system_host(&String::from_utf16_lossy(&path[..n]), &image)
            && GetShellWindow() == hwnd
            && GetWindowThreadProcessId(hwnd, Some(&mut current)) != 0
            && current == pid
    }
}

#[test]
fn requires_system_launcher_path() {
    let dir = r"D:\Windows\System32";
    assert!(system_host(dir, r"d:\windows\system32\customshellhost.exe"));
    for other in [r"D:\Downloads\CustomShellHost.exe", r"D:\Windows\System32\eshell.exe",
                  r"D:\Windows\System32\CustomShellHost.exe.bak", "CustomShellHost.exe"] {
        assert!(!system_host(dir, other));
    }
}
