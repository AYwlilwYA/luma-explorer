#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "../setup_window.rs"]
mod setup;
#[cfg(windows)]
#[path = "../uninstall.rs"]
mod uninstall;

fn main() {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--prepare-uninstall")) {
        std::process::exit(uninstall::prepare());
    }
    #[cfg(windows)]
    if let Err(e) = setup::run() {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let _ = MessageBoxW(
                None,
                &windows::core::HSTRING::from(e.to_string()),
                windows::core::w!("Luma"),
                MB_ICONERROR,
            );
        }
    }
}
