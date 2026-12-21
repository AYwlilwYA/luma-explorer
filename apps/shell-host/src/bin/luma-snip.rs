#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "../region_clipboard.rs"]
mod region_clipboard;
#[cfg(windows)]
#[path = "../snip_wire.rs"]
mod snip_wire;
#[cfg(windows)]
#[path = "../snip_client.rs"]
mod snip_client;

#[cfg(windows)]
fn message(text: &str) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW},
        core::{HSTRING, w},
    };
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Luma 截图"),
            MB_OK | MB_ICONWARNING,
        );
    }
}

#[cfg(windows)]
fn save(w: i32, h: i32, pixels: &[u8]) -> bool {
    match region_clipboard::save_as_result(w, h, pixels) {
        Ok(saved) => saved,
        Err(reason) => {
            message(reason);
            false
        }
    }
}

#[cfg(windows)]
fn main() {
    use snip_client::Choice;
    use windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
            UI::HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
            },
        },
        core::w,
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let Ok(lock) = (unsafe { CreateMutexW(None, false, w!(r"Local\LumaSnip.Selection.v1")) })
    else {
        return;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(lock);
        }
        return;
    }
    let trace = std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1");
    if trace {
        eprintln!("snip selecting");
    }
    let result = luma_ui::region_select::select_frozen();
    unsafe {
        let _ = CloseHandle(lock);
    }
    let Some((w, h, pixels)) = result else {
        if trace {
            eprintln!("snip canceled or unavailable");
        }
        return;
    };
    let copied = region_clipboard::copy_bitmap(w, h, &pixels);
    loop {
        let choice = snip_client::notify(w, h, &pixels, copied).unwrap_or(Choice::Edit);
        if trace {
            eprintln!("snip action={choice:?}");
        }
        match choice {
            Choice::Edit => {
                luma_ui::snip_editor::edit(w, h, pixels, region_clipboard::copy_bitmap, save);
                break;
            }
            Choice::Save if !save(w, h, &pixels) => continue,
            _ => break,
        }
    }
}

#[cfg(not(windows))]
fn main() {}
