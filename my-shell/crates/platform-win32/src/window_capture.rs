//! Non-blocking off-UI-thread window texture capture (`PrintWindow(PW_RENDERFULLCONTENT)`)
//! producing premultiplied BGRA bitmaps for hardware-accelerated Direct2D 3D perspective rendering.

use shell_protocol::WindowId;

/// Captured window frame in premultiplied BGRA8 format ready for Direct2D `ID2D1Bitmap1` upload.
/// Checks whether `LUMA_DEBUG` enables verbose telemetry for `module` (e.g. `LUMA_DEBUG=anim,dock,alttab` or `all`).
pub fn luma_debug_enabled(module: &str) -> bool {
    let Ok(val) = std::env::var("LUMA_DEBUG") else {
        return false;
    };
    val.split(|c| c == ',' || c == ';' || c == ' ')
        .map(str::trim)
        .any(|tok| tok.eq_ignore_ascii_case("all") || tok.eq_ignore_ascii_case(module))
}

#[derive(Debug, Clone)]
pub struct CapturedWindowTex {
    pub wid: WindowId,
    pub width: u32,
    pub height: u32,
    pub bgra_premul: Vec<u8>,
}

/// Computes target capture size preserving aspect ratio within `(max_w, max_h)`.
pub fn fit_capture_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (1, 1);
    }
    let sx = (max_w as f32) / (src_w as f32);
    let sy = (max_h as f32) / (src_h as f32);
    let s = sx.min(sy).min(1.0);
    let w = ((src_w as f32) * s).round().max(1.0) as u32;
    let h = ((src_h as f32) * s).round().max(1.0) as u32;
    (w, h)
}

/// Ensures opaque alpha (`255`) for captured GDI/DWM window pixels (since `PrintWindow` often leaves
/// the alpha channel as 0 for standard opaque Win32/Electron/Terminal windows).
pub fn normalize_captured_bgra_opaque(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }
}

/// Fast O(W*H) 3-pass separable box blur (approximates a smooth Gaussian blur) with subtle
/// 1.15x saturation lift for frosted desktop backdrop rendering. Guaranteed zero-black & GPU-agnostic.
pub fn blur_bgra_separable_3pass(bgra: &mut [u8], width: usize, height: usize, radius: usize) {
    if width < 2 || height < 2 || radius == 0 || bgra.len() < width * height * 4 {
        return;
    }
    let r = radius.min(width.min(height) / 2).max(1);
    let win = (2 * r + 1) as u32;
    let mut tmp = vec![0u8; width * height * 4];

    for _pass in 0..3 {
        // Horizontal pass: bgra -> tmp
        for y in 0..height {
            let row = y * width * 4;
            let mut sb = 0u32;
            let mut sg = 0u32;
            let mut sr = 0u32;
            for k in -(r as isize)..=(r as isize) {
                let x = k.clamp(0, (width - 1) as isize) as usize;
                let idx = row + x * 4;
                sb += bgra[idx] as u32;
                sg += bgra[idx + 1] as u32;
                sr += bgra[idx + 2] as u32;
            }
            for x in 0..width {
                let out = row + x * 4;
                tmp[out] = (sb / win) as u8;
                tmp[out + 1] = (sg / win) as u8;
                tmp[out + 2] = (sr / win) as u8;
                tmp[out + 3] = 255;

                let x_sub = (x as isize - r as isize).clamp(0, (width - 1) as isize) as usize;
                let x_add = (x as isize + r as isize + 1).clamp(0, (width - 1) as isize) as usize;
                let isub = row + x_sub * 4;
                let iadd = row + x_add * 4;
                sb = sb + bgra[iadd] as u32 - bgra[isub] as u32;
                sg = sg + bgra[iadd + 1] as u32 - bgra[isub + 1] as u32;
                sr = sr + bgra[iadd + 2] as u32 - bgra[isub + 2] as u32;
            }
        }
        // Vertical pass: tmp -> bgra
        for x in 0..width {
            let mut sb = 0u32;
            let mut sg = 0u32;
            let mut sr = 0u32;
            for k in -(r as isize)..=(r as isize) {
                let y = k.clamp(0, (height - 1) as isize) as usize;
                let idx = (y * width + x) * 4;
                sb += tmp[idx] as u32;
                sg += tmp[idx + 1] as u32;
                sr += tmp[idx + 2] as u32;
            }
            for y in 0..height {
                let out = (y * width + x) * 4;
                bgra[out] = (sb / win) as u8;
                bgra[out + 1] = (sg / win) as u8;
                bgra[out + 2] = (sr / win) as u8;
                bgra[out + 3] = 255;

                let y_sub = (y as isize - r as isize).clamp(0, (height - 1) as isize) as usize;
                let y_add = (y as isize + r as isize + 1).clamp(0, (height - 1) as isize) as usize;
                let isub = (y_sub * width + x) * 4;
                let iadd = (y_add * width + x) * 4;
                sb = sb + tmp[iadd] as u32 - tmp[isub] as u32;
                sg = sg + tmp[iadd + 1] as u32 - tmp[isub + 1] as u32;
                sr = sr + tmp[iadd + 2] as u32 - tmp[isub + 2] as u32;
            }
        }
    }

    // Subtle 1.15x saturation boost for rich frosted glass feel
    for px in bgra.chunks_exact_mut(4) {
        let b = px[0] as f32;
        let g = px[1] as f32;
        let r_c = px[2] as f32;
        let luma = 0.114 * b + 0.587 * g + 0.299 * r_c;
        px[0] = (luma + (b - luma) * 1.15).clamp(0.0, 255.0) as u8;
        px[1] = (luma + (g - luma) * 1.15).clamp(0.0, 255.0) as u8;
        px[2] = (luma + (r_c - luma) * 1.15).clamp(0.0, 255.0) as u8;
        px[3] = 255;
    }
}


#[cfg(windows)]
mod win_impl {
    use super::*;
    use parking_lot::Mutex;
    use std::ffi::c_void;
    use std::sync::mpsc::{self, Sender};
    use std::sync::Arc;
    use windows::core::s;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        GetDC, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC, SRCCOPY,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsIconic, IsWindow, IsWindowVisible, PostMessageW, SendMessageTimeoutW,
        SMTO_ABORTIFHUNG, WM_NULL,
    };

    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
    type PrintWindowFn = unsafe extern "system" fn(HWND, HDC, u32) -> i32;

    fn resolve_print_window() -> Option<PrintWindowFn> {
        unsafe {
            let hmod = GetModuleHandleA(s!("user32.dll")).ok()?;
            let proc = GetProcAddress(hmod, s!("PrintWindow"))?;
            Some(std::mem::transmute(proc))
        }
    }

    /// Captures a single window's live visual into a downscaled premultiplied BGRA buffer.
    /// Returns `None` if the window is minimized (`IsIconic`), invalid, or has zero size.
    pub fn capture_window_bgra(
        wid: WindowId,
        max_w: u32,
        max_h: u32,
    ) -> Option<CapturedWindowTex> {
        let print_window = resolve_print_window()?;
        let hwnd = HWND(wid.hwnd as *mut c_void);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool()
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
            {
                return None;
            }
            // Fast 35ms non-blocking responsiveness probe so a hung window never stalls PrintWindow
            let mut probe_res: usize = 0;
            if SendMessageTimeoutW(
                hwnd,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                35,
                Some(&mut probe_res),
            )
            .0 == 0
            {
                return None;
            }
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_err() {
                return None;
            }
            let src_w = (rc.right - rc.left).max(0) as u32;
            let src_h = (rc.bottom - rc.top).max(0) as u32;
            if src_w < 16 || src_h < 16 {
                return None;
            }
            let (dst_w, dst_h) = fit_capture_dimensions(src_w, src_h, max_w, max_h);

            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return None;
            }

            // 1. Capture full-content window into a compatible offscreen DC
            let src_dc = CreateCompatibleDC(Some(screen_dc));
            let src_bmp = CreateCompatibleBitmap(screen_dc, src_w as i32, src_h as i32);
            if src_dc.is_invalid() || src_bmp.is_invalid() {
                if !src_bmp.is_invalid() {
                    let _ = DeleteObject(src_bmp.into());
                }
                if !src_dc.is_invalid() {
                    let _ = DeleteDC(src_dc);
                }
                let _ = ReleaseDC(None, screen_dc);
                return None;
            }
            let old_src = SelectObject(src_dc, src_bmp.into());
            let ok = print_window(hwnd, src_dc, PW_RENDERFULLCONTENT) != 0;

            // 2. High-quality HALFTONE downscale into a top-down 32-bit BGRA DIB section
            let mut result = None;
            if ok {
                let dst_dc = CreateCompatibleDC(Some(screen_dc));
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = dst_w as i32;
                bmi.bmiHeader.biHeight = -(dst_h as i32); // top-down
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = BI_RGB.0;
                let mut bits_ptr: *mut c_void = std::ptr::null_mut();
                if let Ok(dst_bmp) =
                    CreateDIBSection(Some(dst_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
                    && !bits_ptr.is_null()
                {
                    let old_dst = SelectObject(dst_dc, dst_bmp.into());
                    let _ = SetStretchBltMode(dst_dc, HALFTONE);
                    let blt_ok = StretchBlt(
                        dst_dc,
                        0,
                        0,
                        dst_w as i32,
                        dst_h as i32,
                        Some(src_dc),
                        0,
                        0,
                        src_w as i32,
                        src_h as i32,
                        SRCCOPY,
                    )
                    .as_bool();
                    if blt_ok {
                        let byte_len = (dst_w as usize) * (dst_h as usize) * 4;
                        let slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
                        let mut buf = slice.to_vec();
                        normalize_captured_bgra_opaque(&mut buf);
                        result = Some(CapturedWindowTex {
                            wid,
                            width: dst_w,
                            height: dst_h,
                            bgra_premul: buf,
                        });
                    }
                    let _ = SelectObject(dst_dc, old_dst);
                    let _ = DeleteObject(dst_bmp.into());
                }
                if !dst_dc.is_invalid() {
                    let _ = DeleteDC(dst_dc);
                }
            }

            let _ = SelectObject(src_dc, old_src);
            let _ = DeleteObject(src_bmp.into());
            let _ = DeleteDC(src_dc);
            let _ = ReleaseDC(None, screen_dc);
            result
        }
    }

    /// Background thread worker that captures batches of windows for 3D Alt+Tab without
    /// blocking the 180Hz DirectComposition UI loop.
    pub struct WindowCaptureWorker {
        tx: Sender<Vec<WindowId>>,
        ready: Arc<Mutex<Vec<CapturedWindowTex>>>,
    }

    impl WindowCaptureWorker {
        pub fn spawn(notify_hwnd: HWND, notify_msg: u32) -> Self {
            let (tx, rx) = mpsc::channel::<Vec<WindowId>>();
            let ready: Arc<Mutex<Vec<CapturedWindowTex>>> = Arc::new(Mutex::new(Vec::new()));
            let ready_bg = Arc::clone(&ready);
            let hwnd_raw = notify_hwnd.0 as usize;

            let _ = std::thread::Builder::new()
                .name("luma-win-capture".into())
                .spawn(move || {
                    while let Ok(mut batch) = rx.recv() {
                        // Drain queued bursts so we always capture the freshest open list
                        while let Ok(newer) = rx.try_recv() {
                            batch = newer;
                        }
                        for (idx, wid) in batch.into_iter().take(24).enumerate() {
                            if let Some(tex) = capture_window_bgra(wid, 720, 460) {
                                ready_bg.lock().push(tex);
                                // Wake UI every 2 captured textures so 3D glass plates pop in progressively
                                if idx % 2 == 1 {
                                    unsafe {
                                        let _ = PostMessageW(
                                            Some(HWND(hwnd_raw as *mut c_void)),
                                            notify_msg,
                                            WPARAM(0),
                                            LPARAM(0),
                                        );
                                    }
                                }
                            }
                        }
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd_raw as *mut c_void)),
                                notify_msg,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                });

            Self { tx, ready }
        }

        pub fn request_batch(&self, wids: Vec<WindowId>) {
            let _ = self.tx.send(wids);
        }

        pub fn drain_ready(&self) -> Vec<CapturedWindowTex> {
            std::mem::take(&mut *self.ready.lock())
        }
    }

    /// Captures the target monitor's current desktop bitmap (downscaled via HALFTONE)
    /// once on modal Alt+Tab open so `gpu-raw` can render a true Direct2D Gaussian-blurred
    /// frosted backdrop without per-frame capture overhead.
    pub fn capture_monitor_backdrop_bgra(
        mon_x: i32,
        mon_y: i32,
        mon_w: i32,
        mon_h: i32,
        max_w: u32,
        max_h: u32,
    ) -> Option<CapturedWindowTex> {
        if mon_w < 32 || mon_h < 32 {
            return None;
        }
        let (dst_w, dst_h) = fit_capture_dimensions(mon_w as u32, mon_h as u32, max_w, max_h);
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return None;
            }
            let dst_dc = CreateCompatibleDC(Some(screen_dc));
            if dst_dc.is_invalid() {
                let _ = ReleaseDC(None, screen_dc);
                return None;
            }
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = dst_w as i32;
            bmi.bmiHeader.biHeight = -(dst_h as i32);
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;
            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let mut result = None;
            if let Ok(dst_bmp) =
                CreateDIBSection(Some(dst_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
                && !bits_ptr.is_null()
            {
                let old_dst = SelectObject(dst_dc, dst_bmp.into());
                let _ = SetStretchBltMode(dst_dc, HALFTONE);
                let ok = StretchBlt(
                    dst_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    Some(screen_dc),
                    mon_x,
                    mon_y,
                    mon_w,
                    mon_h,
                    SRCCOPY,
                )
                .as_bool();
                if ok {
                    let byte_len = (dst_w as usize) * (dst_h as usize) * 4;
                    let slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
                    let mut buf = slice.to_vec();
                    normalize_captured_bgra_opaque(&mut buf);
                    blur_bgra_separable_3pass(&mut buf, dst_w as usize, dst_h as usize, 3);
                    result = Some(CapturedWindowTex {
                        wid: WindowId { hwnd: 0, generation: 0 },
                        width: dst_w,
                        height: dst_h,
                        bgra_premul: buf,
                    });
                }
                let _ = SelectObject(dst_dc, old_dst);
                let _ = DeleteObject(dst_bmp.into());
            }
            let _ = DeleteDC(dst_dc);
            let _ = ReleaseDC(None, screen_dc);
            result
        }
    }

    /// Reads Windows `SystemUsesLightTheme` (authoritative for Shell/Taskbar) from HKCU Personalize
    /// via `advapi32!RegGetValueW`, falling back to `AppsUseLightTheme` if absent.
    pub fn is_system_light_theme() -> bool {
        use windows::Win32::System::LibraryLoader::LoadLibraryA;
        type RegGetValueWFn = unsafe extern "system" fn(
            isize,
            *const u16,
            *const u16,
            u32,
            *mut u32,
            *mut c_void,
            *mut u32,
        ) -> i32;
        const HKEY_CURRENT_USER_RAW: isize = -2147483647isize; // 0x80000001
        const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
        unsafe {
            let Ok(hmod) = GetModuleHandleA(s!("advapi32.dll"))
                .or_else(|_| LoadLibraryA(s!("advapi32.dll")))
            else {
                return false;
            };
            let Some(proc_ptr) = GetProcAddress(hmod, s!("RegGetValueW")) else {
                return false;
            };
            let reg_get: RegGetValueWFn = std::mem::transmute(proc_ptr);
            let subkey: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let read_dword = |name: &str| -> Option<u32> {
                let val_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
                let mut val: u32 = 0;
                let mut sz: u32 = std::mem::size_of::<u32>() as u32;
                let st = reg_get(
                    HKEY_CURRENT_USER_RAW,
                    subkey.as_ptr(),
                    val_name.as_ptr(),
                    RRF_RT_REG_DWORD,
                    std::ptr::null_mut(),
                    &mut val as *mut u32 as *mut c_void,
                    &mut sz,
                );
                if st == 0 { Some(val) } else { None }
            };
            let sys_val = read_dword("SystemUsesLightTheme");
            let app_val = if sys_val.is_none() {
                read_dword("AppsUseLightTheme")
            } else {
                None
            };
            super::resolve_system_light_theme(sys_val, app_val)
        }
    }
}

#[cfg(windows)]
pub use win_impl::{
    capture_monitor_backdrop_bgra, capture_window_bgra, is_system_light_theme, WindowCaptureWorker,
};

/// Resolves whether the Windows shell should use Light mode.
/// Prefers `SystemUsesLightTheme` (taskbar/shell theme) and falls back to `AppsUseLightTheme`.
pub fn resolve_system_light_theme(
    system_uses_light: Option<u32>,
    apps_use_light: Option<u32>,
) -> bool {
    if let Some(v) = system_uses_light {
        v != 0
    } else {
        apps_use_light.is_some_and(|v| v != 0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn resolve_system_light_theme_prefers_system_key_with_apps_fallback() {
        use super::resolve_system_light_theme;
        // Custom mode: Dark Windows + Light Apps -> Shell stays Dark
        assert!(!resolve_system_light_theme(Some(0), Some(1)));
        // Custom mode: Light Windows + Dark Apps -> Shell is Light
        assert!(resolve_system_light_theme(Some(1), Some(0)));
        // Missing SystemUsesLightTheme -> falls back to AppsUseLightTheme
        assert!(resolve_system_light_theme(None, Some(1)));
        assert!(!resolve_system_light_theme(None, Some(0)));
        assert!(!resolve_system_light_theme(None, None));
    }
    use super::*;

    #[test]
    fn fit_capture_dimensions_preserves_aspect_ratio_and_never_upscales() {
        assert_eq!(fit_capture_dimensions(1920, 1080, 560, 360), (560, 315));
        assert_eq!(fit_capture_dimensions(400, 300, 560, 360), (400, 300));
        assert_eq!(fit_capture_dimensions(600, 1200, 560, 360), (180, 360));
    }

    #[test]
    fn normalize_captured_bgra_sets_opaque_alpha() {
        let mut px = vec![10, 20, 30, 0, 200, 150, 100, 12];
        normalize_captured_bgra_opaque(&mut px);
        assert_eq!(px, vec![10, 20, 30, 255, 200, 150, 100, 255]);
    }

    #[test]
    fn blur_bgra_separable_3pass_preserves_luminance_and_variance() {
        let (w, h) = (40usize, 24usize);
        let mut buf = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                let v = if x < w / 2 { 220u8 } else { 20u8 };
                buf[idx] = v;
                buf[idx + 1] = v;
                buf[idx + 2] = v;
                buf[idx + 3] = 255;
            }
        }
        blur_bgra_separable_3pass(&mut buf, w, h, 4);
        let mean: f32 = buf.chunks_exact(4).map(|p| p[0] as f32).sum::<f32>() / (w * h) as f32;
        let var: f32 = buf.chunks_exact(4).map(|p| (p[0] as f32 - mean).powi(2)).sum::<f32>() / (w * h) as f32;
        assert!(mean > 100.0 && mean < 140.0, "mean={mean}");
        assert!(var > 1000.0, "blur must retain bright-window contour variance, got {var}");
    }
}
