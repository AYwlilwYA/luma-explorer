use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_HOTKEY, WM_HOTKEY,
};
use windows::core::HSTRING;

const HOTKEY: i32 = 1;

fn selected(file: &Path, expected: &str) -> bool {
    std::fs::read_to_string(file).is_ok_and(|text| text == expected)
}

fn identity() -> Option<(PathBuf, PathBuf, String)> {
    let marker = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("LumaShell").join("task-manager-v1.txt");
    let here = std::env::current_exe().ok()?;
    let exe = here.parent()?.canonicalize().ok()?.join("luma-taskmgr.exe");
    if !marker.is_absolute() || here.canonicalize().ok()? != exe.canonicalize().ok()? { return None; }
    let expected = format!("{}\n{}", std::process::id(), exe.to_str()?);
    Some((marker, exe, expected))
}

pub fn run() -> i32 {
    let Some((file, exe, expected)) = identity() else { return 24 };
    let started = Instant::now();
    while !selected(&file, &expected) {
        if started.elapsed() >= Duration::from_secs(3) { return 24; }
        std::thread::sleep(Duration::from_millis(30));
    }
    let modifiers = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    if unsafe { RegisterHotKey(None, HOTKEY, modifiers, VK_ESCAPE.0 as u32) }.is_err() {
        return 25;
    }
    let result = listen(&file, &exe, &expected);
    unsafe { let _ = UnregisterHotKey(None, HOTKEY); }
    result
}

fn listen(file: &Path, exe: &Path, expected: &str) -> i32 {
    let name = HSTRING::from(format!(r"Local\Luma.TaskManager.Shortcut.v1.{}", std::process::id()));
    let Ok(stop) = (unsafe { CreateEventW(None, true, false, &name) }) else { return 24 };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { let _ = CloseHandle(stop); }
        return 24;
    }
    let mut message = MSG::default();
    let result = loop {
        if !selected(file, expected) || !exe.is_file() { break 0; }
        let status = unsafe { MsgWaitForMultipleObjects(Some(&[stop]), false, 30000, QS_HOTKEY) };
        if status == WAIT_OBJECT_0 { break 0; }
        if status == WAIT_TIMEOUT { continue; }
        if status.0 != WAIT_OBJECT_0.0 + 1 { break 24; }
        while unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            if message.message == WM_HOTKEY && message.wParam.0 == HOTKEY as usize && selected(file, expected) {
                let _ = std::process::Command::new(exe).current_dir(exe.parent().unwrap()).spawn();
            }
        }
    };
    unsafe { let _ = CloseHandle(stop); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_requires_matching_pid_and_path() {
        let path = std::env::temp_dir().join(format!("luma-task-shortcut-{}-{:?}", std::process::id(), std::thread::current().id()));
        let value = "123\nC:\\Luma\\luma-taskmgr.exe";
        std::fs::write(&path, value).unwrap();
        assert!(selected(&path, value));
        assert!(!selected(&path, "124\nC:\\Luma\\luma-taskmgr.exe"));
        assert!(!selected(&path, "123\nD:\\Luma\\luma-taskmgr.exe"));
        std::fs::remove_file(&path).unwrap();
        assert!(!selected(&path, value));
    }
}
