use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{GetWindowThreadProcessId, WM_APP},
};

pub const TAG: usize = 0x4C534E01;
pub const RESULT: u32 = WM_APP + 0x51B;
pub const LIMIT: usize = 16 + 160 * 96 * 4;

// 只与同一发布目录下的配套程序交换截图通知。
pub fn peer(hwnd: HWND, name: &str) -> Option<u32> {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    let expected = std::env::current_exe().ok()?.with_file_name(name);
    let path = platform_win32::process_exe_path_for_pid(pid)?;
    path.eq_ignore_ascii_case(&expected.to_string_lossy())
        .then_some(pid)
}

pub fn preview_size(w: u32, h: u32) -> Option<(u32, u32)> {
    if w < 2 || h < 2 || w.checked_mul(h)? > 7680 * 4320 {
        return None;
    }
    let k = (160. / w as f64).min(96. / h as f64).min(1.);
    Some((
        (w as f64 * k).round().max(1.) as u32,
        (h as f64 * k).round().max(1.) as u32,
    ))
}

#[test]
fn preview_bounds() {
    assert_eq!(preview_size(1920, 1080), Some((160, 90)));
    assert_eq!(preview_size(1080, 1920), Some((54, 96)));
    assert_eq!(preview_size(2, 2), Some((2, 2)));
    assert_eq!(preview_size(u32::MAX, u32::MAX), None);
    assert_eq!(preview_size(0, 80), None);
}
