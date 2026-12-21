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

/// Checks whether a captured BGRA buffer contains genuine visible window content rather than
/// an all-zero/all-black blank buffer (common when `PrintWindow` is called on a minimized window
/// whose surface was discarded by the app).
///
/// When `strict_iconic` is `true`, requires both non-black pixels and luminance variance so a flat
/// solid-color/black placeholder never overwrites a previously cached live snapshot or blocks
/// fallback to an app-icon + title card.
pub fn captured_bgra_has_visible_content(bgra: &[u8], strict_iconic: bool) -> bool {
    let pixel_count = bgra.len() / 4;
    if pixel_count == 0 {
        return false;
    }
    let stride = if pixel_count > 16_384 { 4 } else { 1 };
    let mut non_black: usize = 0;
    let mut min_luma: u8 = 255;
    let mut max_luma: u8 = 0;

    let mut i = 0usize;
    while i < pixel_count {
        let off = i * 4;
        let b = bgra[off];
        let g = bgra[off + 1];
        let r = bgra[off + 2];
        let hi = r.max(g).max(b);
        if hi > 8 {
            non_black += 1;
        }
        let luma = ((29u32 * b as u32 + 150u32 * g as u32 + 77u32 * r as u32) >> 8) as u8;
        if luma < min_luma {
            min_luma = luma;
        }
        if luma > max_luma {
            max_luma = luma;
        }
        i += stride;
    }

    let min_non_black = (pixel_count / stride / 200).clamp(8, 64);
    non_black >= min_non_black && max_luma.saturating_sub(min_luma) >= if strict_iconic { 10 } else { 5 }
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
    use parking_lot::{Condvar, Mutex};
    use std::ffi::c_void;
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::core::s;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        GetDC, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC, SRCCOPY,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, GetWindowRect, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WINDOWPLACEMENT, WM_NULL,
    };

    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
    type PrintWindowFn = unsafe extern "system" fn(HWND, HDC, u32) -> i32;

    // 显式允许截图的窗口才能采集或展示已缓存画面。
    pub fn preview_allowed(wid: WindowId) -> bool {
        let hwnd = HWND(wid.hwnd as *mut c_void);
        let mut affinity = u32::MAX;
        unsafe {
            IsWindowVisible(hwnd).as_bool()
                && windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok()
                && affinity == 0
        }
    }

    fn resolve_print_window() -> Option<PrintWindowFn> {
        unsafe {
            let hmod = GetModuleHandleA(s!("user32.dll")).ok()?;
            let proc = GetProcAddress(hmod, s!("PrintWindow"))?;
            Some(std::mem::transmute(proc))
        }
    }

    /// Captures a single window's live visual into a downscaled premultiplied BGRA buffer.
    ///
    /// r266: No longer blindly aborts on minimized (`IsIconic`) windows — attempts `PrintWindow`
    /// using the normal placement dimensions when parked and verifies the pixels are not all-black
    /// or uniform before returning `Some(...)`, so:
    /// - minimized windows with intact DWM/GDI surfaces produce real thumbnails;
    /// - minimized windows that render blank return `None`, preserving any previously cached live
    ///   texture or allowing the UI to draw an app-icon + title fallback card.
    pub fn capture_window_bgra(
        wid: WindowId,
        max_w: u32,
        max_h: u32,
    ) -> Option<CapturedWindowTex> {
        let print_window = resolve_print_window()?;
        let hwnd = HWND(wid.hwnd as *mut c_void);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() || !preview_allowed(wid) {
                return None;
            }
            let iconic = IsIconic(hwnd).as_bool();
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
            let mut src_w = (rc.right - rc.left).max(0) as u32;
            let mut src_h = (rc.bottom - rc.top).max(0) as u32;
            if iconic && (src_w < 64 || src_h < 64) {
                let mut wp = WINDOWPLACEMENT {
                    length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                if GetWindowPlacement(hwnd, &mut wp).is_ok() {
                    let nw = (wp.rcNormalPosition.right - wp.rcNormalPosition.left).max(0) as u32;
                    let nh = (wp.rcNormalPosition.bottom - wp.rcNormalPosition.top).max(0) as u32;
                    if nw >= 64 && nh >= 64 {
                        src_w = nw;
                        src_h = nh;
                    }
                }
            }
            if src_w < 16 || src_h < 16 || u64::from(src_w) * u64::from(src_h) > 36_000_000 {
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
            let ok = preview_allowed(wid) && print_window(hwnd, src_dc, PW_RENDERFULLCONTENT) != 0
                && preview_allowed(wid);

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
                        if captured_bgra_has_visible_content(&buf, iconic) {
                            result = Some(CapturedWindowTex {
                                wid,
                                width: dst_w,
                                height: dst_h,
                                bgra_premul: buf,
                            });
                        }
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

    fn is_non_iconic_live(wid: WindowId) -> bool {
        let hwnd = HWND(wid.hwnd as *mut c_void);
        unsafe {
            IsWindow(Some(hwnd)).as_bool()
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
        }
    }

    use shell_core::alt_tab::{MAX_PAGE_PREVIEWS, preview_bounds};
    const READY_LIMIT: usize = 6;
    const WORKERS: usize = 3;

    #[derive(Default)]
    struct PreviewQueue {
        pending: VecDeque<WindowId>,
        active: Vec<WindowId>,
        retry: VecDeque<(Instant, WindowId)>,
        ready: Vec<CapturedWindowTex>,
        page_size: usize,
        stopped: bool,
    }

    impl PreviewQueue {
        fn enqueue(&mut self, wid: WindowId) {
            if self.pending.len() < MAX_PAGE_PREVIEWS && !self.active.contains(&wid)
                && !self.pending.contains(&wid) && !self.ready.iter().any(|tex| tex.wid == wid)
            {
                self.retry.retain(|&(_, id)| id != wid);
                self.pending.push_back(wid);
            }
        }

        fn prioritize(&mut self, ids: Vec<WindowId>, count: usize) {
            self.page_size = count.max(ids.len());
            self.pending.clear();
            self.retry.clear();
            for id in ids {
                self.enqueue(id);
            }
        }

        fn take_job(&mut self) -> Option<(WindowId, bool)> {
            let job = self.pending.pop_front().map(|id| (id, true)).or_else(|| {
                if self.retry.front()?.0 <= Instant::now() {
                    self.retry.pop_front().map(|(_, id)| (id, false))
                } else {
                    None
                }
            })?;
            self.active.push(job.0);
            Some(job)
        }
    }

    pub struct WindowCaptureWorker {
        shared: Arc<(Mutex<PreviewQueue>, Condvar)>,
    }

    impl WindowCaptureWorker {
        pub fn spawn(notify_hwnd: HWND, notify_msg: u32) -> Self {
            let shared = Arc::new((Mutex::new(PreviewQueue::default()), Condvar::new()));
            let hwnd_raw = notify_hwnd.0 as usize;
            for lane in 0..WORKERS {
                let state = Arc::clone(&shared);
                let _ = std::thread::Builder::new()
                    .name(format!("luma-win-capture-{lane}"))
                    .spawn(move || loop {
                        let (lock, wake) = &*state;
                        let ((wid, first), (max_w, max_h)) = {
                            let mut q = lock.lock();
                            loop {
                                if q.stopped { return; }
                                if q.ready.len() + q.active.len() >= READY_LIMIT {
                                    wake.wait(&mut q);
                                    continue;
                                }
                                if let Some(job) = q.take_job() {
                                    break (job, preview_bounds(q.page_size));
                                }
                                if let Some(&(deadline, _)) = q.retry.front() {
                                    wake.wait_until(&mut q, deadline);
                                } else {
                                    wake.wait(&mut q);
                                }
                            }
                        };
                        // 在锁外调用窗口所属进程的同步绘制接口。
                        let result = capture_window_bgra(wid, max_w, max_h);
                        let retry = result.is_none() && first && is_non_iconic_live(wid) && preview_allowed(wid);
                        let mut q = lock.lock();
                        q.active.retain(|&id| id != wid);
                        if q.stopped { return; }
                        if let Some(tex) = result {
                            q.ready.push(tex);
                            drop(q);
                            let sent = unsafe {
                                PostMessageW(Some(HWND(hwnd_raw as *mut c_void)), notify_msg, WPARAM(0), LPARAM(0))
                            };
                            if sent.is_err() {
                                lock.lock().ready.retain(|t| t.wid != wid);
                                wake.notify_all();
                            }
                        } else if retry && q.retry.len() < 8 {
                            q.retry.push_back((Instant::now() + Duration::from_millis(120), wid));
                        }
                    });
            }
            Self { shared }
        }

        pub fn request_batch(&self, wids: Vec<WindowId>, count: usize) {
            self.shared.0.lock().prioritize(wids, count);
            self.shared.1.notify_all();
        }

        pub fn request_single(&self, wid: WindowId, count: usize) {
            let mut q = self.shared.0.lock();
            q.page_size = q.page_size.max(count);
            q.enqueue(wid);
            drop(q);
            self.shared.1.notify_one();
        }

        pub fn drain_ready(&self) -> Vec<CapturedWindowTex> {
            let ready = std::mem::take(&mut self.shared.0.lock().ready);
            self.shared.1.notify_all();
            ready
        }
    }

    impl Drop for WindowCaptureWorker {
        fn drop(&mut self) {
            self.shared.0.lock().stopped = true;
            self.shared.1.notify_all();
        }
    }

    #[cfg(test)]
    mod queue_tests {
        use super::*;

        #[test]
        fn alttab_queue_prioritizes_page_without_duplicate_active_capture() {
            let mut q = PreviewQueue::default();
            let id = |n| WindowId::new(n, 1);
            for n in 1..100 { q.enqueue(id(n)); }
            assert_eq!(q.pending.len(), 99);
            assert_eq!(q.take_job(), Some((id(1), true)));
            q.prioritize(vec![id(42), id(1), id(42), id(45)], 4);
            q.enqueue(id(1));
            q.enqueue(id(3));
            assert_eq!(q.pending, [id(42), id(45), id(3)]);
            assert_eq!(q.take_job(), Some((id(42), true)));
            q.prioritize(vec![WindowId::new(42, 2)], 1);
            assert_eq!(q.take_job(), Some((WindowId::new(42, 2), true)));
            assert_eq!(q.take_job(), None);
        }

        #[test]
        fn alttab_large_pages_process_every_window_within_pixel_budget() {
            for n in [1, 24, 25, 50, 84, 160, MAX_PAGE_PREVIEWS] {
                let mut q = PreviewQueue::default();
                q.prioritize((0..n).map(|i| WindowId::new(i as isize, 1)).collect(), n);
                let (w, h) = preview_bounds(n);
                assert!(w as usize * h as usize * n <= shell_core::alt_tab::PREVIEW_PAGE_PIXELS);
                for i in 0..n {
                    assert_eq!(q.take_job(), Some((WindowId::new(i as isize, 1), true)));
                    q.active.clear();
                }
                assert!(q.take_job().is_none());
            }
        }

        #[test]
        fn alttab_capture_rejects_unverified_window() {
            let wid = WindowId::new(0, 0);
            assert!(!preview_allowed(wid));
            assert!(capture_window_bgra(wid, 720, 460).is_none());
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
    capture_monitor_backdrop_bgra, capture_window_bgra, is_system_light_theme, preview_allowed, WindowCaptureWorker,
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
    use super::*;

    #[test]
    fn resolve_system_light_theme_prefers_system_key_with_apps_fallback() {
        // Custom mode: Dark Windows + Light Apps -> Shell stays Dark
        assert!(!resolve_system_light_theme(Some(0), Some(1)));
        // Custom mode: Light Windows + Dark Apps -> Shell is Light
        assert!(resolve_system_light_theme(Some(1), Some(0)));
        // Missing SystemUsesLightTheme -> falls back to AppsUseLightTheme
        assert!(resolve_system_light_theme(None, Some(1)));
        assert!(!resolve_system_light_theme(None, Some(0)));
        assert!(!resolve_system_light_theme(None, None));
    }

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
    fn captured_bgra_visible_content_rejects_blank_iconic_and_accepts_real_frames() {
        // All-black with opaque alpha (classic blank PrintWindow output)
        let mut blank = vec![0u8; 64 * 64 * 4];
        normalize_captured_bgra_opaque(&mut blank);
        assert!(!captured_bgra_has_visible_content(&blank, false));
        assert!(!captured_bgra_has_visible_content(&blank, true));

        // Flat solid gray iconic placeholder -> rejected in strict iconic mode
        let mut flat = vec![0u8; 64 * 64 * 4];
        for px in flat.chunks_exact_mut(4) {
            px[0] = 32;
            px[1] = 32;
            px[2] = 32;
            px[3] = 255;
        }
        assert!(!captured_bgra_has_visible_content(&flat, false));
        assert!(!captured_bgra_has_visible_content(&flat, true));

        // Real window content with contrast -> accepted in both modes
        let mut real = flat.clone();
        for px in real.chunks_exact_mut(4).take(120) {
            px[0] = 210;
            px[1] = 220;
            px[2] = 230;
            px[3] = 255;
        }
        assert!(captured_bgra_has_visible_content(&real, false));
        assert!(captured_bgra_has_visible_content(&real, true));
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
