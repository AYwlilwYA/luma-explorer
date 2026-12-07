//! Asynchronous real application icon extractor (`WM_GETICON` -> `GCLP_HICON` -> EXE icon)
//! rasterized off the UI thread into 32×32 premultiplied BGRA buffers for Direct2D upload.

/// 32×32 premultiplied BGRA icon pixel buffer with content-addressed FNV-1a key.
#[derive(Debug, Clone)]
pub struct ExtractedIcon {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub bgra_premul: Vec<u8>,
}

/// Deterministic 64-bit FNV-1a hash for content-addressed icon deduplication.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Premultiplies straight BGRA pixels in place (required by Direct2D `D2D1_ALPHA_MODE_PREMULTIPLIED`).
pub fn premultiply_bgra_in_place(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }
}

#[cfg(windows)]
mod win_icons {
    use super::{fnv1a_64, premultiply_bgra_in_place, ExtractedIcon};
    use shell_protocol::WindowId;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, Mutex};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, DrawIconEx, GetClassLongPtrW, PostMessageW, SendMessageTimeoutW, DI_NORMAL,
        GCLP_HICON, GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL, ICON_SMALL2, SMTO_ABORTIFHUNG,
        WM_GETICON,
    };

    const ICON_PX: i32 = 32;

    /// Queries the full executable path (e.g. `"C:\\Program Files\\...\\app.exe"`) for a PID.
    pub fn process_exe_path_for_pid(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return None;
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if !ok || len == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    /// Queries the executable stem (e.g. `"WindowsTerminal"`, `"msedge"`) for a PID.
    pub fn process_exe_name_for_pid(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return None;
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if !ok || len == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        }
    }

    fn query_process_exe_wide(pid: u32) -> Option<Vec<u16>> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return None;
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if !ok || len == 0 {
                return None;
            }
            buf.truncate(len as usize);
            buf.push(0);
            Some(buf)
        }
    }

    fn rasterize_hicon(hicon: HICON) -> Option<ExtractedIcon> {
        if hicon.0.is_null() {
            return None;
        }
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: ICON_PX,
                    biHeight: -ICON_PX, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return None;
            };
            let old = SelectObject(mem_dc, bmp.into());
            let byte_len = (ICON_PX * ICON_PX * 4) as usize;
            if !bits.is_null() {
                std::ptr::write_bytes(bits as *mut u8, 0, byte_len);
            }
            let drawn = DrawIconEx(mem_dc, 0, 0, hicon, ICON_PX, ICON_PX, 0, None, DI_NORMAL).is_ok();
            let mut out = if drawn && !bits.is_null() {
                std::slice::from_raw_parts(bits as *const u8, byte_len).to_vec()
            } else {
                Vec::new()
            };

            // Detect legacy 24-bit icons OR mixed 24-bit icon + 32-bit shortcut-arrow overlay
            // (where RGB pixels have alpha == 0 and would otherwise be wiped to transparent!)
            let needs_mask_recovery = !out.is_empty()
                && out
                    .chunks_exact(4)
                    .any(|px| px[3] == 0 && (px[0] != 0 || px[1] != 0 || px[2] != 0));
            if needs_mask_recovery && !bits.is_null() {
                // Pass 2: draw onto opaque white background to recover true per-pixel alpha
                std::ptr::write_bytes(bits as *mut u8, 0xFF, byte_len);
                let drawn_w = DrawIconEx(mem_dc, 0, 0, hicon, ICON_PX, ICON_PX, 0, None, DI_NORMAL).is_ok();
                if drawn_w {
                    let white = std::slice::from_raw_parts(bits as *const u8, byte_len);
                    for (bpx, wpx) in out.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
                        if bpx[3] == 0 {
                            let db = wpx[0].saturating_sub(bpx[0]);
                            let dg = wpx[1].saturating_sub(bpx[1]);
                            let dr = wpx[2].saturating_sub(bpx[2]);
                            let a = 255u8.saturating_sub(db.max(dg).max(dr));
                            bpx[3] = a;
                        }
                    }
                }
            }

            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);

            if out.is_empty() || out.iter().all(|&b| b == 0) {
                return None;
            }
            // Only premultiply pixels that are NOT already premultiplied (avoid double-darkening)
            if !needs_mask_recovery {
                let any_alpha = out.chunks_exact(4).any(|px| px[3] != 0);
                if !any_alpha {
                    for px in out.chunks_exact_mut(4) {
                        if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                            px[3] = 255;
                        }
                    }
                }
                // Check if any pixel exceeds its alpha channel (straight alpha -> premultiply)
                let is_straight = out.chunks_exact(4).any(|px| px[0] > px[3] || px[1] > px[3] || px[2] > px[3]);
                if is_straight {
                    premultiply_bgra_in_place(&mut out);
                }
            }
            let key = fnv1a_64(&out);
            Some(ExtractedIcon {
                key,
                width: ICON_PX as u32,
                height: ICON_PX as u32,
                bgra_premul: out,
            })
        }
    }

    /// Extracts a window's real icon (`WM_GETICON` -> `GCLP_HICON` -> EXE resource).
    /// Safe to run on a background worker thread; never blocks the UI loop.
    pub fn extract_window_icon_bgra(hwnd: HWND, pid: u32) -> Option<ExtractedIcon> {
        unsafe {
            for icon_kind in [ICON_BIG as usize, ICON_SMALL2 as usize, ICON_SMALL as usize] {
                let mut res: usize = 0;
                let ok = SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    WPARAM(icon_kind),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    40,
                    Some(&mut res),
                );
                if ok.0 != 0 && res != 0 {
                    if let Some(ic) = rasterize_hicon(HICON(res as *mut c_void)) {
                        return Some(ic);
                    }
                }
            }

            for idx in [GCLP_HICON, GCLP_HICONSM] {
                let raw = GetClassLongPtrW(hwnd, idx);
                if raw != 0 {
                    if let Some(ic) = rasterize_hicon(HICON(raw as *mut c_void)) {
                        return Some(ic);
                    }
                }
            }

            if let Some(exe_w) = query_process_exe_wide(pid) {
                let exe_s = String::from_utf16_lossy(&exe_w[..exe_w.len().saturating_sub(1)]);
                let is_uwp_frame = exe_s.to_ascii_lowercase().ends_with("applicationframehost.exe");
                let mut large = HICON::default();
                let count = if is_uwp_frame {
                    let dll: Vec<u16> = r"C:\Windows\System32\shell32.dll"
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();
                    ExtractIconExW(PCWSTR(dll.as_ptr()), 314, Some(&mut large), None, 1)
                } else {
                    ExtractIconExW(PCWSTR(exe_w.as_ptr()), 0, Some(&mut large), None, 1)
                };
                if count > 0 && !large.0.is_null() {
                    let res = rasterize_hicon(large);
                    let _ = DestroyIcon(large);
                    if res.is_some() {
                        return res;
                    }
                }
            }
        }
        None
    }


    /// Extracts a 32x32 premultiplied BGRA icon directly from an executable path via `ExtractIconExW`.
    pub fn extract_exe_icon_bgra(exe_path: &str) -> Option<ExtractedIcon> {
        if exe_path.is_empty() {
            return None;
        }
        let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut large = HICON::default();
            let mut small = HICON::default();
            let count = ExtractIconExW(
                PCWSTR(wide.as_ptr()),
                0,
                Some(&mut large),
                Some(&mut small),
                1,
            );
            let res = if count > 0 && !large.0.is_null() {
                rasterize_hicon(large)
            } else if count > 0 && !small.0.is_null() {
                rasterize_hicon(small)
            } else {
                None
            };
            if !large.0.is_null() {
                let _ = DestroyIcon(large);
            }
            if !small.0.is_null() {
                let _ = DestroyIcon(small);
            }
            res
        }
    }

    /// Extracts a real 32×32 premultiplied BGRA icon for any `.lnk`, `.exe`, folder, or
    /// system shortcut (`ms-settings:`, `taskmgr`) via `shell32!SHGetFileInfoW` / `ExtractIconExW`.
    pub fn extract_shell_file_icon_bgra(path: &str) -> Option<ExtractedIcon> {
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::core::{s, w};

        #[repr(C)]
        struct ShFileInfoW {
            h_icon: HICON,
            i_icon: i32,
            dw_attributes: u32,
            sz_display_name: [u16; 260],
            sz_type_name: [u16; 80],
        }
        const SHGFI_ICON: u32 = 0x000000100;
        const SHGFI_LARGEICON: u32 = 0x000000000;

        let trimmed = path.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.eq_ignore_ascii_case("ms-settings:") {
            let wide: Vec<u16> = r"C:\Windows\System32\shell32.dll"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                let mut large = HICON::default();
                let cnt = ExtractIconExW(PCWSTR(wide.as_ptr()), 314, Some(&mut large), None, 1);
                let res = if cnt > 0 && !large.0.is_null() {
                    rasterize_hicon(large)
                } else {
                    None
                };
                if !large.0.is_null() {
                    let _ = DestroyIcon(large);
                }
                return res;
            }
        }
        if trimmed.eq_ignore_ascii_case("taskmgr") {
            return extract_exe_icon_bgra(r"C:\Windows\System32\Taskmgr.exe");
        }
        if trimmed.len() >= 6 && trimmed[..6].eq_ignore_ascii_case("shell:") {
            if let Some(img) = extract_special_shell_icon_bgra(trimmed) {
                return Some(img);
            }
        }
        let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if let Ok(hmod) = GetModuleHandleW(w!("shell32.dll"))
                && let Some(proc) = GetProcAddress(hmod, s!("SHGetFileInfoW"))
            {
                let func: unsafe extern "system" fn(PCWSTR, u32, *mut ShFileInfoW, u32, u32) -> usize =
                    std::mem::transmute(proc);
                let mut sfi = ShFileInfoW {
                    h_icon: HICON::default(),
                    i_icon: 0,
                    dw_attributes: 0,
                    sz_display_name: [0u16; 260],
                    sz_type_name: [0u16; 80],
                };
                let ok = func(
                    PCWSTR(wide.as_ptr()),
                    0,
                    &mut sfi,
                    std::mem::size_of::<ShFileInfoW>() as u32,
                    SHGFI_ICON | SHGFI_LARGEICON,
                );
                if ok != 0 && !sfi.h_icon.0.is_null() {
                    let res = rasterize_hicon(sfi.h_icon);
                    let _ = DestroyIcon(sfi.h_icon);
                    if res.is_some() {
                        return res;
                    }
                }
            }
        }
        if let Some(img) = extract_shell_item_image_bgra(trimmed) {
            return Some(img);
        }
        extract_exe_icon_bgra(trimmed)
    }

    fn extract_dll_resource_icon_bgra(dll_path: &str, icon_index: i32) -> Option<ExtractedIcon> {
        let wide: Vec<u16> = dll_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut large = HICON::default();
            let cnt = ExtractIconExW(PCWSTR(wide.as_ptr()), icon_index, Some(&mut large), None, 1);
            let res = if cnt > 0 && !large.0.is_null() {
                rasterize_hicon(large)
            } else {
                None
            };
            if !large.0.is_null() {
                let _ = DestroyIcon(large);
            }
            res
        }
    }

    fn is_recycle_bin_non_empty() -> bool {
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        unsafe {
            let mut info = SHQUERYRBINFO {
                cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
                ..Default::default()
            };
            SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() && info.i64NumItems > 0
        }
    }

    fn extract_special_shell_icon_bgra(shell_path: &str) -> Option<ExtractedIcon> {
        let lower = shell_path.to_ascii_lowercase();
        let is_this_pc = lower == "shell:mycomputerfolder" || lower == "shell:thispc";
        let is_recycle = lower == "shell:recyclebinfolder" || lower == "shell:recyclebin";

        if is_this_pc {
            if let Some(img) = extract_shell_item_image_bgra("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}") {
                return Some(img);
            }
            if let Some(img) = extract_shell_item_image_bgra(shell_path) {
                return Some(img);
            }
            return extract_dll_resource_icon_bgra(r"C:\Windows\System32\imageres.dll", -109)
                .or_else(|| extract_dll_resource_icon_bgra(r"C:\Windows\System32\shell32.dll", 15));
        }
        if is_recycle {
            if let Some(img) = extract_shell_item_image_bgra("::{645FF040-5081-101B-9F08-00AA002F954E}") {
                return Some(img);
            }
            if let Some(img) = extract_shell_item_image_bgra(shell_path) {
                return Some(img);
            }
            let res_id = if is_recycle_bin_non_empty() { -54 } else { -55 };
            return extract_dll_resource_icon_bgra(r"C:\Windows\System32\imageres.dll", res_id)
                .or_else(|| extract_dll_resource_icon_bgra(r"C:\Windows\System32\shell32.dll", 31));
        }
        extract_shell_item_image_bgra(shell_path)
    }

    fn extract_shell_item_image_bgra(path: &str) -> Option<ExtractedIcon> {
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::Graphics::Gdi::GetDIBits;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
            SIIGBF_RESIZETOFIT,
        };

        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe {
                        CoUninitialize();
                    }
                }
            }
        }
        let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _com_guard = ComGuard(com_hr.is_ok());

        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
            let hbmp = factory
                .GetImage(
                    SIZE { cx: ICON_PX, cy: ICON_PX },
                    SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT,
                )
                .ok()?;
            if hbmp.0.is_null() {
                return None;
            }
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: ICON_PX,
                    biHeight: -ICON_PX,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u8; (ICON_PX * ICON_PX * 4) as usize];
            let got = GetDIBits(
                mem_dc,
                hbmp,
                0,
                ICON_PX as u32,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            let _ = DeleteObject(hbmp.into());
            if got == 0 || !pixels.iter().any(|&b| b != 0) {
                return None;
            }
            premultiply_bgra_in_place(&mut pixels);
            let key = fnv1a_64(&pixels);
            Some(ExtractedIcon {
                key,
                width: ICON_PX as u32,
                height: ICON_PX as u32,
                bgra_premul: pixels,
            })
        }
    }

    pub type ReadyIconItem = (WindowId, Option<String>, ExtractedIcon);

    /// Off-UI-thread worker extracting real window icons & exe names on demand.
    pub struct IconExtractorWorker {
        tx: Option<Sender<(WindowId, isize, u32)>>,
        ready: Arc<Mutex<Vec<ReadyIconItem>>>,
        requested: HashSet<WindowId>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl IconExtractorWorker {
        pub fn spawn(msg_hwnd: HWND, ready_msg: u32) -> Self {
            let (tx, rx) = mpsc::channel::<(WindowId, isize, u32)>();
            let ready: Arc<Mutex<Vec<ReadyIconItem>>> = Arc::new(Mutex::new(Vec::new()));
            let ready_c = Arc::clone(&ready);
            let hwnd_raw = msg_hwnd.0 as isize;
            let join = std::thread::Builder::new()
                .name("lumashell-icon-worker".to_string())
                .spawn(move || {
                    while let Ok((wid, raw_hwnd, pid)) = rx.recv() {
                        let exe_name = process_exe_name_for_pid(pid);
                        if let Some(icon) =
                            extract_window_icon_bgra(HWND(raw_hwnd as *mut c_void), pid)
                        {
                            if let Ok(mut g) = ready_c.lock() {
                                g.push((wid, exe_name, icon));
                            }
                            unsafe {
                                let _ = PostMessageW(
                                    Some(HWND(hwnd_raw as *mut c_void)),
                                    ready_msg,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                    }
                })
                .ok();
            Self {
                tx: Some(tx),
                ready,
                requested: HashSet::new(),
                join,
            }
        }

        pub fn request(&mut self, id: WindowId, pid: u32) {
            if self.requested.insert(id)
                && let Some(tx) = &self.tx
            {
                let _ = tx.send((id, id.hwnd, pid));
            }
        }

        pub fn forget(&mut self, id: WindowId) {
            self.requested.remove(&id);
        }

        pub fn drain_ready(&self) -> Vec<ReadyIconItem> {
            self.ready
                .lock()
                .ok()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }

        pub fn stop(&mut self) {
            self.tx.take();
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }
}

#[cfg(windows)]
pub use win_icons::{
    extract_exe_icon_bgra, extract_shell_file_icon_bgra, extract_window_icon_bgra, process_exe_name_for_pid, process_exe_path_for_pid, IconExtractorWorker, ReadyIconItem,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiply_and_hash_icon_pixels() {
        let mut px = vec![200u8, 100, 50, 128, 255, 255, 255, 0];
        premultiply_bgra_in_place(&mut px);
        assert_eq!(px[0], 100);
        assert_eq!(px[1], 50);
        assert_eq!(px[2], 25);
        assert_eq!(px[3], 128);
        assert_eq!(&px[4..8], &[0, 0, 0, 0]);
        assert_ne!(fnv1a_64(&px), 0);
    }
}
