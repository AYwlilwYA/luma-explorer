use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use windows::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HWND, WAIT_OBJECT_0},
    Security::SECURITY_ATTRIBUTES,
    System::Threading::{CREATE_NO_WINDOW, CreateEventW, GetCurrentProcess, WaitForMultipleObjects},
};

pub(super) fn start(hwnd: HWND, recovery: &Path) -> Option<Child> {
    let exe = std::env::current_exe()
        .ok()?
        .with_file_name("shell-watchdog.exe");
    let (host, ready) = unsafe {
        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            bInheritHandle: true.into(),
            ..Default::default()
        };
        let event = CreateEventW(Some(&attrs), true, false, None).ok()?;
        let ready = OwnedHandle::from_raw_handle(event.0);
        let current = GetCurrentProcess();
        let mut copy = HANDLE::default();
        DuplicateHandle(
            current,
            current,
            current,
            &mut copy,
            0,
            true,
            DUPLICATE_SAME_ACCESS,
        )
        .ok()?;
        (OwnedHandle::from_raw_handle(copy.0), ready)
    };
    let mut child = Command::new(exe)
        .arg("--host-handle")
        .arg((host.as_raw_handle() as usize).to_string())
        .arg("--ready-event")
        .arg((ready.as_raw_handle() as usize).to_string())
        .arg("--host-hwnd")
        .arg((hwnd.0 as isize).to_string())
        .arg("--mode")
        .arg("hybrid")
        .arg("--recovery-file")
        .arg(recovery)
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .ok()?;
    drop(host);
    let signals = [HANDLE(ready.as_raw_handle()), HANDLE(child.as_raw_handle())];
    let wait = unsafe { WaitForMultipleObjects(&signals, false, 2000) };
    if wait == WAIT_OBJECT_0 && child.try_wait().is_ok_and(|v| v.is_none()) {
        Some(child)
    } else {
        let _ = child.kill();
        None
    }
}
