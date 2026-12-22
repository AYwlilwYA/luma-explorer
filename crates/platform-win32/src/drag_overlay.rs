//! Drag-and-drop visual overlays for free window repositioning:
//! 1. `DropOutlineOverlay`: click-through translucent rounded dashed drop-zone preview frame.
//!    Builds the DIB surface ONCE per window size, then updates position & opacity via
//!    zero-pixel-copy `UpdateLayeredWindow(..., None, ..., Some(&blend), ULW_ALPHA)` (<0.05ms)
//!    for silky 180Hz spring tracking and fade-in.
//! 2. `ThumbnailDragOverlay`: cursor-following live `DwmRegisterThumbnail` mini-preview card.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, RegisterClassW, SetLayeredWindowAttributes, SetWindowPos,
    ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOWNA, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

fn ensure_overlay_class(class_name: PCWSTR) {
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(crate::win32_impl::default_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
}

/// Click-through layered window rendering a smooth, rounded translucent dashed drop-zone frame.
pub struct DropOutlineOverlay {
    hwnd: HWND,
    visible: bool,
    cached_size: (i32, i32),
    last_pos: (i32, i32),
    last_alpha: u8,
}

impl DropOutlineOverlay {
    pub fn new() -> Option<Self> {
        let cls = w!("LumaShellDropOutline");
        ensure_overlay_class(cls);
        let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                cls,
                w!("LumaShell Drop Outline"),
                WS_POPUP,
                0,
                0,
                100,
                100,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .ok()?
        };
        Some(Self {
            hwnd,
            visible: false,
            cached_size: (0, 0),
            last_pos: (i32::MIN, i32::MIN),
            last_alpha: 0,
        })
    }

    /// Updates position, size, and overall opacity (`alpha_t` in `0.0..=1.0`) at 180Hz.
    /// Only rebuilds pixels when `(w, h)` changes; subsequent moves/fades are zero-copy DWM calls.
    pub fn show_at_animated(&mut self, x: i32, y: i32, w: i32, h: i32, alpha_t: f32) {
        let w = w.max(64);
        let h = h.max(64);
        let alpha = (alpha_t.clamp(0.0, 1.0) * 255.0).round() as u8;
        if alpha < 4 {
            self.hide();
            return;
        }
        unsafe {
            if self.cached_size != (w, h) {
                self.build_and_upload_surface(x, y, w, h, alpha);
                self.cached_size = (w, h);
                self.last_pos = (x, y);
                self.last_alpha = alpha;
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                self.visible = true;
                return;
            }

            if !self.visible || self.last_pos != (x, y) || self.last_alpha != alpha {
                let dst_pt = POINT { x, y };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    None,
                    Some(&dst_pt),
                    None,
                    None,
                    None,
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                if !self.visible {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                    self.visible = true;
                }
                self.last_pos = (x, y);
                self.last_alpha = alpha;
            }
        }
    }

    pub fn show_at(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.show_at_animated(x, y, w, h, 1.0);
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.last_alpha = 0;
        }
    }

    unsafe fn build_and_upload_surface(&self, x: i32, y: i32, w: i32, h: i32, master_alpha: u8) {
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return;
            };
            let old_bmp = SelectObject(mem_dc, bmp.into());

            if !bits.is_null() {
                let total = (w as usize) * (h as usize);
                let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, total);
                let fill_px: u32 = 0x2C09_212C;
                let border_px: u32 = 0xEE38_BDF8;
                let radius = 14i32;
                let r_sq = radius * radius;
                let inner_r_sq = (radius - 3) * (radius - 3);

                for py in 0..h {
                    let row_off = (py as usize) * (w as usize);
                    let dy_corner = if py < radius {
                        radius - 1 - py
                    } else if py >= h - radius {
                        py - (h - radius)
                    } else {
                        0
                    };
                    let on_h_edge = py < 3 || py >= h - 3;

                    for px in 0..w {
                        let dx_corner = if px < radius {
                            radius - 1 - px
                        } else if px >= w - radius {
                            px - (w - radius)
                        } else {
                            0
                        };

                        if dx_corner > 0 && dy_corner > 0 {
                            let d2 = dx_corner * dx_corner + dy_corner * dy_corner;
                            if d2 > r_sq {
                                pixels[row_off + px as usize] = 0;
                                continue;
                            } else if d2 >= inner_r_sq {
                                pixels[row_off + px as usize] = border_px;
                                continue;
                            }
                        }

                        let on_v_edge = px < 3 || px >= w - 3;
                        if on_h_edge || on_v_edge {
                            let dash_phase = if on_h_edge { px } else { py };
                            pixels[row_off + px as usize] = if (dash_phase / 12) % 2 == 0 {
                                border_px
                            } else {
                                fill_px
                            };
                        } else {
                            pixels[row_off + px as usize] = fill_px;
                        }
                    }
                }
            }

            let dst_pt = POINT { x, y };
            let size = SIZE { cx: w, cy: h };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: master_alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                self.hwnd,
                Some(screen_dc),
                Some(&dst_pt),
                Some(&size),
                Some(mem_dc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
    }
}

impl Drop for DropOutlineOverlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Cursor-following mini live thumbnail window backed by `DwmRegisterThumbnail`.
pub struct ThumbnailDragOverlay {
    hwnd: HWND,
    thumb: Option<isize>,
    source_hwnd: Option<HWND>,
    visible: bool,
    last_alpha: u8,
}

impl ThumbnailDragOverlay {
    const PREVIEW_W: i32 = 184;
    const PREVIEW_H: i32 = 114;

    pub fn new() -> Option<Self> {
        let cls = w!("LumaShellThumbDrag");
        ensure_overlay_class(cls);
        let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                cls,
                w!("LumaShell Drag Preview"),
                WS_POPUP,
                0,
                0,
                Self::PREVIEW_W,
                Self::PREVIEW_H,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .ok()?
        };
        let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 236, LWA_ALPHA) };
        Some(Self {
            hwnd,
            thumb: None,
            source_hwnd: None,
            visible: false,
            last_alpha: 236,
        })
    }

    pub fn update_animated(&mut self, source: HWND, cursor_x: i32, cursor_y: i32, alpha_t: f32) {
        let alpha = (alpha_t.clamp(0.0, 1.0) * 238.0).round() as u8;
        if alpha < 8 {
            self.hide();
            return;
        }
        unsafe {
            if self.last_alpha != alpha {
                let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
                self.last_alpha = alpha;
            }
            if self.source_hwnd != Some(source) {
                self.unregister_thumb();
                if let Ok(ht) = DwmRegisterThumbnail(self.hwnd, source) {
                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                        rcDestination: RECT {
                            left: 4,
                            top: 4,
                            right: Self::PREVIEW_W - 4,
                            bottom: Self::PREVIEW_H - 4,
                        },
                        opacity: 245,
                        fVisible: true.into(),
                        ..Default::default()
                    };
                    let _ = DwmUpdateThumbnailProperties(ht, &props);
                    self.thumb = Some(ht);
                    self.source_hwnd = Some(source);
                }
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                cursor_x - Self::PREVIEW_W / 2,
                cursor_y - Self::PREVIEW_H / 2,
                Self::PREVIEW_W,
                Self::PREVIEW_H,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                self.visible = true;
            }
        }
    }

    pub fn hide(&mut self) {
        self.unregister_thumb();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.last_alpha = 0;
        }
    }

    fn unregister_thumb(&mut self) {
        if let Some(ht) = self.thumb.take() {
            unsafe {
                let _ = DwmUnregisterThumbnail(ht);
            }
        }
        self.source_hwnd = None;
    }
}

impl Drop for ThumbnailDragOverlay {
    fn drop(&mut self) {
        self.unregister_thumb();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}


/// Live `DwmRegisterThumbnail` preview slot hosted inside the `Alt+Tab` switcher window.
pub struct LiveThumbSlot {
    dest_hwnd: HWND,
    thumb: Option<isize>,
    source_hwnd: Option<HWND>,
}

impl LiveThumbSlot {
    pub fn new(dest_hwnd: HWND) -> Self {
        Self {
            dest_hwnd,
            thumb: None,
            source_hwnd: None,
        }
    }

    pub fn show(&mut self, source: HWND, left: i32, top: i32, right: i32, bottom: i32) {
        unsafe {
            if self.source_hwnd != Some(source) {
                self.clear();
                if let Ok(ht) = DwmRegisterThumbnail(self.dest_hwnd, source) {
                    self.thumb = Some(ht);
                    self.source_hwnd = Some(source);
                }
            }
            if let Some(ht) = self.thumb {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    rcDestination: RECT {
                        left,
                        top,
                        right: right.max(left + 16),
                        bottom: bottom.max(top + 16),
                    },
                    opacity: 255,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(ht, &props);
            }
        }
    }

    /// Updates the DWM thumbnail with true compositor-level clipping to `[clip_top, clip_bottom]`
    /// by cropping `rcSource` + `rcDestination` proportionally. When the clip band does not yet
    /// intersect `[top, bottom]`, the thumbnail is hidden (`fVisible = false`) so it never bleeds
    /// outside an unfolding glass panel (unlike GDI `SetWindowRgn`, which DWM thumbnails bypass).
    #[allow(clippy::too_many_arguments)]
    pub fn show_clipped(
        &mut self,
        source: HWND,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        clip_top: i32,
        clip_bottom: i32,
        opacity: u8,
    ) {
        unsafe {
            if self.source_hwnd != Some(source) {
                self.clear();
                if let Ok(ht) = DwmRegisterThumbnail(self.dest_hwnd, source) {
                    self.thumb = Some(ht);
                    self.source_hwnd = Some(source);
                }
            }
            let Some(ht) = self.thumb else { return };
            let vis_top = top.max(clip_top);
            let vis_bot = bottom.min(clip_bottom);
            if vis_bot - vis_top < 4 || opacity < 4 {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    opacity: 0,
                    fVisible: false.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(ht, &props);
                return;
            }
            let src_sz = DwmQueryThumbnailSourceSize(ht).ok();
            // Strictly preserve source window aspect ratio inside `(left, top, right, bottom)` (NEVER stretch!)
            let (fit_l, fit_t, fit_r, fit_b) = if let Some(sz) = src_sz
                && sz.cx > 0
                && sz.cy > 0
            {
                let dw = (right - left).max(1) as f32;
                let dh = (bottom - top).max(1) as f32;
                let sc = (dw / sz.cx as f32).min(dh / sz.cy as f32);
                let fw = (sz.cx as f32 * sc).min(dw).max(1.0);
                let fh = (sz.cy as f32 * sc).min(dh).max(1.0);
                let fl = left as f32 + (dw - fw) * 0.5;
                let ft = top as f32 + (dh - fh) * 0.5;
                (
                    fl.round() as i32,
                    ft.round() as i32,
                    (fl + fw).round() as i32,
                    (ft + fh).round() as i32,
                )
            } else {
                (left, top, right, bottom)
            };
            let f_vis_top = fit_t.max(clip_top);
            let f_vis_bot = fit_b.min(clip_bottom);
            if f_vis_bot - f_vis_top < 4 {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    opacity: 0,
                    fVisible: false.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(ht, &props);
                return;
            }
            let full_h = (fit_b - fit_t).max(1) as f32;
            let (flags, rc_src) = if let Some(sz) = src_sz
                && sz.cx > 0
                && sz.cy > 0
            {
                let frac_t = ((f_vis_top - fit_t).max(0) as f32 / full_h).clamp(0.0, 1.0);
                let frac_b = ((f_vis_bot - fit_t).max(0) as f32 / full_h).clamp(0.0, 1.0);
                let st = ((sz.cy as f32) * frac_t).round() as i32;
                let sb = ((sz.cy as f32) * frac_b).round().max(st as f32 + 1.0) as i32;
                (
                    DWM_TNP_RECTDESTINATION
                        | DWM_TNP_RECTSOURCE
                        | DWM_TNP_VISIBLE
                        | DWM_TNP_OPACITY,
                    RECT {
                        left: 0,
                        top: st.clamp(0, sz.cy - 1),
                        right: sz.cx,
                        bottom: sb.clamp(1, sz.cy),
                    },
                )
            } else {
                (
                    DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    RECT::default(),
                )
            };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: flags,
                rcDestination: RECT {
                    left: fit_l,
                    top: f_vis_top,
                    right: fit_r.max(fit_l + 16),
                    bottom: f_vis_bot.max(f_vis_top + 4),
                },
                rcSource: rc_src,
                opacity,
                fVisible: true.into(),
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(ht, &props);
        }
    }

    pub fn clear(&mut self) {
        if let Some(ht) = self.thumb.take() {
            unsafe {
                let _ = DwmUnregisterThumbnail(ht);
            }
        }
        self.source_hwnd = None;
    }
}

impl Drop for LiveThumbSlot {
    fn drop(&mut self) {
        self.clear();
    }
}


/// 180Hz rect-to-rect live `DwmRegisterThumbnail` transition overlay used for:
/// - Dock click minimize (window rect -> Dock icon rect) & restore (Dock icon rect -> window rect)
/// - FreeDrop release expansion (cursor mini-thumbnail -> full target drop-zone rect)
pub struct WindowFlyOverlay {
    hwnd: HWND,
    thumb: Option<isize>,
    source_hwnd: Option<HWND>,
    visible: bool,
}

impl WindowFlyOverlay {
    pub fn new() -> Option<Self> {
        let cls = w!("LumaShellFlyTransition");
        ensure_overlay_class(cls);
        let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                cls,
                w!("LumaShell Fly Transition"),
                WS_POPUP,
                -2000,
                -2000,
                100,
                100,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .ok()?
        };
        Some(Self {
            hwnd,
            thumb: None,
            source_hwnd: None,
            visible: false,
        })
    }

    /// 更新缩略图目标矩形；返回缩略图是否已成功注册（失败时调用方应回退原生动作）。
    pub fn update_rect(&mut self, source: HWND, x: i32, y: i32, w: i32, h: i32, opacity: u8) -> bool {
        // 客机故障注入：模拟缩略图注册失败。
        if std::env::var("LUMA_TEST_FLIGHT_FAKE_THUMBNAIL_FAIL").ok().as_deref() == Some("1") {
            return false;
        }
        let w = w.max(24);
        let h = h.max(24);
        unsafe {
            if self.source_hwnd != Some(source) {
                self.unregister();
                if let Ok(ht) = DwmRegisterThumbnail(self.hwnd, source) {
                    self.thumb = Some(ht);
                    self.source_hwnd = Some(source);
                }
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            if let Some(ht) = self.thumb {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    rcDestination: RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    },
                    opacity,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(ht, &props);
            }
            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                self.visible = true;
            }
            self.thumb.is_some()
        }
    }

    pub fn hide(&mut self) {
        self.unregister();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    fn unregister(&mut self) {
        if let Some(ht) = self.thumb.take() {
            unsafe {
                let _ = DwmUnregisterThumbnail(ht);
            }
        }
        self.source_hwnd = None;
    }
}

impl Drop for WindowFlyOverlay {
    fn drop(&mut self) {
        self.unregister();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
