use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
        WindowsAndMessaging::{
            HICON, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON,
            SM_CXSMICON, SendMessageW, WM_SETICON,
        },
    },
};
use windows::core::PCWSTR;

pub const APP_ICON_RESOURCE: u16 = 1;

// 每个尺寸保留一个进程级句柄供窗口类和各窗口共享。
fn icon(size: i32) -> Option<HICON> {
    static CACHE: OnceLock<Mutex<HashMap<i32, usize>>> = OnceLock::new();
    if !(1..=256).contains(&size) { return None; }
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    if let Some(value) = cache.get(&size) { return Some(HICON(*value as *mut _)); }
    let raw = unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        LoadImageW(Some(instance.into()), PCWSTR(APP_ICON_RESOURCE as usize as *const u16),
            IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok()?
    };
    cache.insert(size, raw.0 as usize);
    Some(HICON(raw.0))
}

pub fn application_icon() -> Option<HICON> {
    icon(unsafe { GetSystemMetricsForDpi(SM_CXICON, GetDpiForSystem().max(96)) })
}

pub fn set_window_icons(hwnd: HWND) {
    if hwnd.0.is_null() { return; }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { return; }
    for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let size = unsafe { GetSystemMetricsForDpi(metric, dpi) };
        if let Some(handle) = icon(size) {
            unsafe {
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(handle.0 as isize)));
            }
        }
    }
}
