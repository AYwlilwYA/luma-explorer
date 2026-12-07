#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod shell_ext;
mod engine_worker;
mod renderer;
mod state;
mod tags;

#[cfg(not(windows))]
fn main() {
    println!("luma-files targets Windows 11.");
}

#[cfg(windows)]
fn main() {
    win_app::run();
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn align_up_cluster(size_bytes: u64, cluster_size: u64) -> u64 {
    if size_bytes == 0 {
        return 0;
    }
    let c = if cluster_size == 0 { 4096 } else { cluster_size };
    size_bytes.div_ceil(c).saturating_mul(c)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_allocated_size_bytes(
    size_bytes: u64,
    is_compressed_or_sparse: bool,
    compressed_size: Option<u64>,
    fs_allocation_size: Option<u64>,
    cluster_size: u64,
) -> u64 {
    if size_bytes == 0 {
        return 0;
    }
    if is_compressed_or_sparse {
        return compressed_size.unwrap_or_else(|| align_up_cluster(size_bytes, cluster_size));
    }
    if let Some(alloc) = fs_allocation_size {
        if alloc > 0 {
            return alloc;
        }
        if size_bytes <= 1024 {
            // NTFS MFT-resident small files genuinely occupy 0 cluster bytes on disk.
            return 0;
        }
    }
    align_up_cluster(size_bytes, cluster_size)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn recycle_bin_volume_root(target_path: &str) -> Option<String> {
    let b = target_path.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some(format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pick_non_conflicting_zip_path(base_dir: &std::path::Path, base_stem: &str) -> std::path::PathBuf {
    let stem = if base_stem.trim().is_empty() { "归档" } else { base_stem.trim() };
    let mut dest = base_dir.join(format!("{stem}.zip"));
    let mut idx = 1u32;
    while dest.exists() {
        dest = base_dir.join(format!("{stem} ({idx}).zip"));
        idx += 1;
    }
    dest
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pick_non_conflicting_extract_dir(
    base_dir: &std::path::Path,
    archive_path: &std::path::Path,
) -> std::path::PathBuf {
    let raw_stem = archive_path
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    let stem = if raw_stem.is_empty() {
        "解压文件".to_string()
    } else {
        raw_stem
    };
    let mut dest = base_dir.join(&stem);
    let mut idx = 1u32;
    while dest.exists() {
        dest = base_dir.join(format!("{stem} ({idx})"));
        idx += 1;
    }
    dest
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_point_outside_client(x: f32, y: f32, width: f32, height: f32) -> bool {
    width > 0.0 && height > 0.0 && (x < 0.0 || y < 0.0 || x >= width || y >= height)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn should_trigger_external_ole_drag(
    drag_active: bool,
    lbtn_down: bool,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) -> bool {
    drag_active && lbtn_down && is_point_outside_client(x, y, width, height)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_drag_capsule_screen_pos(cursor_x: i32, cursor_y: i32, dpi: u32) -> (i32, i32) {
    let scale = (dpi.max(96) as f32) / 96.0;
    (
        cursor_x + (16.0 * scale).round() as i32,
        cursor_y + (20.0 * scale).round() as i32,
    )
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_floating_menu_screen_rect(
    cursor_x: i32,
    cursor_y: i32,
    menu_w_px: i32,
    menu_h_px: i32,
    sub_w_px: i32,
    work_l: i32,
    work_t: i32,
    work_r: i32,
    work_b: i32,
) -> (i32, i32, bool) {
    let right_limit = (work_r - 8).max(work_l + 64);
    let bottom_limit = (work_b - 8).max(work_t + 64);
    let mut mx = if cursor_x + menu_w_px > right_limit {
        (cursor_x - menu_w_px).max(work_l + 8)
    } else {
        cursor_x.max(work_l + 8)
    };
    let my = if cursor_y + menu_h_px > bottom_limit {
        (bottom_limit - menu_h_px).max(work_t + 8)
    } else {
        cursor_y.max(work_t + 8)
    };
    let submenu_on_left = sub_w_px > 0 && (mx + menu_w_px + 6 + sub_w_px > right_limit);
    if submenu_on_left {
        mx = (mx - sub_w_px - 6).max(work_l + 8);
    }
    (mx, my, submenu_on_left)
}

/// Decides whether pressing LMB on a file row (filename zone OR blank columns) should preserve
/// the existing selection and arm drag immediately, deferring single-item collapse until LMB up.
/// Returns `(preserve_and_arm_drag, defer_collapse_on_up)`.
/// Computes `(is_copy, capsule_label)` for drag feedback strictly from Ctrl key +
/// same-drive check (never overridden by default Win32 `DROPEFFECT_COPY`).
pub(crate) fn format_drag_capsule_feedback(
    count: usize,
    ctrl_down: bool,
    same_drive_target: bool,
    target_label: Option<&str>,
) -> (bool, String) {
    let is_copy = ctrl_down || !same_drive_target;
    let verb = if is_copy { "复制" } else { "移动" };
    let label = match target_label {
        Some(t) if !t.is_empty() => format!("{verb} {count} 项 → {t}"),
        _ => format!("{verb} {count} 项"),
    };
    (is_copy, label)
}

pub(crate) fn should_defer_multiselect_collapse_and_drag(
    already_selected: bool,
    selected_count: usize,
    ctrl: bool,
    shift: bool,
) -> (bool, bool) {
    if already_selected && !ctrl && !shift && selected_count > 0 {
        (true, selected_count > 1)
    } else {
        (false, false)
    }
}

#[cfg(windows)]
mod win_app {
    use crate::config::{load_config, save_config, LumaFilesConfig};
    use crate::engine_worker::win::{
        EngineController, WorkerCmd, WorkerEvent, WM_LUMA_FILES_UPDATE,
    };
    use crate::renderer::win::{FilesRenderer, HitTarget};
    use crate::state::{
        format_bytes_adaptive, normalize_path_key, ActivePopup, BatchProgressUi, BlankSubmenu, FileCtxSubmenu, DragVisualState,
        step_inertial_scroll, DetailsColKind, DetailsColumnWidths, InputFocus, LumaFilesState, MotionLevel, PaneId, PreviewContentUi, detect_folder_template, FolderTemplate, PropertiesModalState, PropsTab, ViewStyle,
    };
    use crate::tags;
    use file_engine::operations::Collision;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::time::Instant;
    use windows::core::{implement, w, BOOL, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, LPARAM,
        LRESULT, POINT, RECT, SIZE, S_OK, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        ID2D1DCRenderTarget, ID2D1Factory, D2D1_RENDER_TARGET_PROPERTIES,
    };
    use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        GetDC, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ReleaseDC, ScreenToClient,
        SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
        SetClipboardData,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::Storage::FileSystem::{
        GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM,
    };
    use windows::Win32::UI::Input::Ime::{
        ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
        CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM,
    };
    use windows::Win32::System::Ole::{
        IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT_MOVE,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
        VK_APPS, VK_ESCAPE, VK_F10, VK_F2, VK_F5, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
        VK_SHIFT, VK_SPACE, VK_UP,
    };
    use windows::Win32::UI::Shell::{
        DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint,
        SetCurrentProcessExplicitAppUserModelID, HDROP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetAncestor, GetClientRect, GA_ROOT, HWND_BROADCAST, RegisterWindowMessageW,
        GetMessageW, GetSystemMetrics, GetWindowRect, IsZoomed, KillTimer, LoadCursorW,
        DestroyWindow, GetCursorPos, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW,
        SetTimer, SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow, CS_DBLCLKS,
        CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SW_HIDE, ULW_ALPHA, WM_ACTIVATEAPP, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
        HTTOPLEFT, HTTOPRIGHT, ICONINFO, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_SIZEWE, MSG, NCCALCSIZE_PARAMS, SetCursor,
        SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SW_MINIMIZE, SW_SHOW, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DROPFILES,
        WM_DEVICECHANGE, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONDOWN,
        WindowFromPoint, WM_SETCURSOR, WM_SETICON, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN, WNDCLASSW,
        WS_OVERLAPPEDWINDOW,
    };

    const TIMER_SPACE_HOLD: usize = 101;
    const TIMER_TOAST_CLEAR: usize = 102;
    const TIMER_PROGRESS_CLEAR: usize = 103;
    const TIMER_OLE_DRAG_CAPSULE: usize = 104;
    const TIMER_SMOOTH_SCROLL: usize = 105;
    const TIMER_DRAG_CAPSULE_PENDULUM: usize = 201;

    fn wm_open_shell_settings_id() -> u32 {
        static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LumaShell.OpenSettings")) })
    }

    fn wm_reload_files_config_id() -> u32 {
        static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LumaShell.ReloadFilesConfig")) })
    }
    const CF_UNICODETEXT_ID: u32 = 13;
    const CF_HDROP_ID: u32 = 15;
    const DBT_DEVICEARRIVAL_ID: usize = 0x8000;
    const DBT_DEVICEREMOVECOMPLETE_ID: usize = 0x8004;
    const WM_IME_STARTCOMPOSITION_ID: u32 = 0x010D;
    const WM_IME_COMPOSITION_ID: u32 = 0x010F;
    const WM_MBUTTONDOWN_ID: u32 = 0x0207;
    const WM_APP_CTX_EXTS_READY: u32 = 0x8000 + 12;

    struct DragCapsuleCtx {
        hwnd: HWND,
        d2d_factory: ID2D1Factory,
        font_center: IDWriteTextFormat,
        label: String,
        is_copy: bool,
        visible: bool,
        ole_drag_active: bool,
        ole_sources: Vec<PathBuf>,
        ole_src_pane: PaneId,
        pendulum: shell_core::anim::PendulumState,
        last_cursor_x: Option<i32>,
        last_tick: Instant,
    }

    thread_local! {
        static DRAG_CAPSULE: RefCell<Option<DragCapsuleCtx>> = const { RefCell::new(None) };
    }

    fn monitor_work_and_dpi_at(pt: POINT) -> (RECT, u32) {
        unsafe {
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                mi.rcWork
            } else {
                RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
            };
            let mut dx = 96u32;
            let mut dy = 96u32;
            let dpi = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx >= 96 {
                dx
            } else {
                96
            };
            (work, dpi)
        }
    }

    fn present_layered_d2d_overlay<F, R>(
        hwnd: HWND,
        d2d_factory: &ID2D1Factory,
        screen_x: i32,
        screen_y: i32,
        w_dip: f32,
        h_dip: f32,
        dpi: u32,
        draw_fn: F,
    ) -> Option<R>
    where
        F: FnOnce(&ID2D1DCRenderTarget) -> R,
    {
        let scale = (dpi.max(96) as f32) / 96.0;
        let w_px = (w_dip * scale).ceil().max(4.0) as i32;
        let h_px = (h_dip * scale).ceil().max(4.0) as i32;
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w_px,
                    biHeight: -h_px,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbm = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(_) => {
                    let _ = DeleteDC(mem_dc);
                    let _ = ReleaseDC(None, screen_dc);
                    return None;
                }
            };
            let old_obj = SelectObject(mem_dc, hbm.into());
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            };
            let mut out = None;
            if let Ok(dc_rt) = d2d_factory.CreateDCRenderTarget(&props) {
                let bind_rc = RECT { left: 0, top: 0, right: w_px, bottom: h_px };
                if dc_rt.BindDC(mem_dc, &bind_rc).is_ok() {
                    dc_rt.BeginDraw();
                    dc_rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                    out = Some(draw_fn(&dc_rt));
                    let _ = dc_rt.EndDraw(None, None);
                }
            }
            let pt_dst = POINT { x: screen_x, y: screen_y };
            let sz = SIZE { cx: w_px, cy: h_px };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen_dc),
                Some(&pt_dst),
                Some(&sz),
                Some(mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                screen_x,
                screen_y,
                w_px,
                h_px,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(hbm.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            out
        }
    }

    fn show_global_drag_capsule(label: &str, is_copy: bool) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        let (_, dpi) = monitor_work_and_dpi_at(pt);
        let (sx, sy) = crate::compute_drag_capsule_screen_pos(pt.x, pt.y, dpi);
        DRAG_CAPSULE.with(|cell| {
            if let Some(dc) = cell.borrow_mut().as_mut() {
                dc.label = label.to_string();
                dc.is_copy = is_copy;
                dc.visible = true;
                let now_p = Instant::now();
                let dt_p = now_p.duration_since(dc.last_tick).as_secs_f32().clamp(0.004, 0.05);
                dc.last_tick = now_p;
                if let Some(prev_x) = dc.last_cursor_x.replace(pt.x) {
                    let vx = (pt.x - prev_x) as f32 / dt_p;
                    dc.pendulum.apply_velocity(vx);
                }
                let still_swinging = dc.pendulum.step(dt_p);
                let angle_rad = dc.pendulum.angle_rad;
                let w_dip = ((label.chars().count() as f32) * 10.5 + 34.0).clamp(116.0, 290.0);
                let h_dip = 32.0f32;
                let pad_x = 18.0f32;
                let pad_top = 8.0f32;
                let pad_bot = 36.0f32;
                let _ = present_layered_d2d_overlay(
                    dc.hwnd,
                    &dc.d2d_factory,
                    sx - pad_x as i32,
                    sy - pad_top as i32,
                    w_dip + pad_x * 2.0,
                    h_dip + pad_top + pad_bot,
                    dpi,
                    |rt| {
                        FilesRenderer::render_drag_capsule_on_dc(
                            rt,
                            &dc.font_center,
                            w_dip,
                            h_dip,
                            pad_x,
                            pad_top,
                            angle_rad,
                            &dc.label,
                            dc.is_copy,
                        );
                    },
                );
                if still_swinging {
                    unsafe {
                        let _ = SetTimer(Some(dc.hwnd), TIMER_DRAG_CAPSULE_PENDULUM, 8, None);
                    }
                } else {
                    unsafe {
                        let _ = KillTimer(Some(dc.hwnd), TIMER_DRAG_CAPSULE_PENDULUM);
                    }
                }
            }
        });
    }

    fn update_ole_drag_capsule_live() {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        let ole_meta = DRAG_CAPSULE.with(|cell| {
            cell.borrow().as_ref().and_then(|dc| {
                if dc.visible && dc.ole_drag_active && !dc.ole_sources.is_empty() {
                    Some((dc.ole_src_pane, dc.ole_sources.clone()))
                } else {
                    None
                }
            })
        });
        let computed = if let Some((src_pane, srcs)) = ole_meta {
            let hit_root = unsafe {
                let hw = WindowFromPoint(pt);
                if hw.0.is_null() {
                    HWND::default()
                } else {
                    let r = GetAncestor(hw, GA_ROOT);
                    if r.0.is_null() { hw } else { r }
                }
            };
            let self_target = APP.with(|cell| {
                cell.borrow().as_ref().and_then(|ctx| {
                    if !hit_root.0.is_null() && hit_root == ctx.hwnd {
                        let mut cpt = pt;
                        if unsafe { ScreenToClient(ctx.hwnd, &mut cpt) }.as_bool() {
                            return Some(resolve_drop_target(
                                ctx,
                                cpt.x as f32,
                                cpt.y as f32,
                                src_pane,
                                &srcs,
                            ));
                        }
                    }
                    None
                })
            });
            let (dest_path, dest_lbl) = self_target.unwrap_or((None, None));
            let same_drv = dest_path
                .as_ref()
                .zip(srcs.first())
                .map(|(d, s)| same_drive(s, d))
                .unwrap_or(true);
            Some(crate::format_drag_capsule_feedback(
                srcs.len(),
                is_ctrl_down(),
                same_drv,
                dest_lbl.as_deref(),
            ))
        } else {
            None
        };

        let (_, dpi) = monitor_work_and_dpi_at(pt);
        let (sx, sy) = crate::compute_drag_capsule_screen_pos(pt.x, pt.y, dpi);
        DRAG_CAPSULE.with(|cell| {
            if let Some(dc) = cell.borrow_mut().as_mut() {
                if !dc.visible {
                    return;
                }
                if let Some((is_copy, label)) = computed {
                    dc.is_copy = is_copy;
                    dc.label = label;
                }
                let now_p = Instant::now();
                let dt_p = now_p.duration_since(dc.last_tick).as_secs_f32().clamp(0.004, 0.05);
                dc.last_tick = now_p;
                if let Some(prev_x) = dc.last_cursor_x.replace(pt.x) {
                    let vx = (pt.x - prev_x) as f32 / dt_p;
                    dc.pendulum.apply_velocity(vx);
                }
                let _ = dc.pendulum.step(dt_p);
                let angle_rad = dc.pendulum.angle_rad;
                let w_dip = ((dc.label.chars().count() as f32) * 10.5 + 34.0).clamp(116.0, 290.0);
                let h_dip = 32.0f32;
                let pad_x = 18.0f32;
                let pad_top = 8.0f32;
                let pad_bot = 36.0f32;
                let _ = present_layered_d2d_overlay(
                    dc.hwnd,
                    &dc.d2d_factory,
                    sx - pad_x as i32,
                    sy - pad_top as i32,
                    w_dip + pad_x * 2.0,
                    h_dip + pad_top + pad_bot,
                    dpi,
                    |rt| {
                        FilesRenderer::render_drag_capsule_on_dc(
                            rt,
                            &dc.font_center,
                            w_dip,
                            h_dip,
                            pad_x,
                            pad_top,
                            angle_rad,
                            &dc.label,
                            dc.is_copy,
                        );
                    },
                );
            }
        });
    }

    fn set_ole_drag_capsule_guard(active: bool, src_pane: PaneId, sources: Vec<PathBuf>) {
        DRAG_CAPSULE.with(|cell| {
            if let Some(dc) = cell.borrow_mut().as_mut() {
                dc.ole_drag_active = active;
                if active {
                    dc.ole_src_pane = src_pane;
                    dc.ole_sources = sources;
                } else {
                    dc.ole_sources.clear();
                }
            }
        });
    }

    fn hide_global_drag_capsule() {
        hide_global_drag_capsule_force(false);
    }

    fn hide_global_drag_capsule_force(force: bool) {
        DRAG_CAPSULE.with(|cell| {
            if let Some(dc) = cell.borrow_mut().as_mut() {
                if !force && dc.ole_drag_active {
                    return;
                }
                if dc.visible {
                    dc.visible = false;
                    dc.pendulum = shell_core::anim::PendulumState::rest();
                    dc.last_cursor_x = None;
                    unsafe {
                        let _ = KillTimer(Some(dc.hwnd), TIMER_DRAG_CAPSULE_PENDULUM);
                        let _ = ShowWindow(dc.hwnd, SW_HIDE);
                    }
                }
            }
        });
    }

    #[implement(IDropSource)]
    struct LumaDropSource;

    impl IDropSource_Impl for LumaDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            fescapepressed: BOOL,
            grfkeystate: MODIFIERKEYS_FLAGS,
        ) -> HRESULT {
            if fescapepressed.as_bool() {
                set_ole_drag_capsule_guard(false, PaneId::Left, Vec::new());
                hide_global_drag_capsule_force(true);
                DRAGDROP_S_CANCEL
            } else if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
                set_ole_drag_capsule_guard(false, PaneId::Left, Vec::new());
                hide_global_drag_capsule_force(true);
                DRAGDROP_S_DROP
            } else {
                update_ole_drag_capsule_live();
                S_OK
            }
        }

        fn GiveFeedback(&self, _dweffect: windows::Win32::System::Ole::DROPEFFECT) -> HRESULT {
            update_ole_drag_capsule_live();
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    fn cancel_all_pointer_drags(ctx: &mut AppContext) -> bool {
        ctx.input_text_drag = false;
        ctx.preview_text_drag = false;
        ctx.scrollbar_drag = None;
        ctx.col_resize_drag = None;
        ctx.tab_drag = None;
        ctx.state.pressed_pos = None;
        ctx.state.drag_tab_idx = None;
        ctx.state.drag_tab_offset_x = 0.0;
        ctx.drag_start = None;
        ctx.pending_collapse_click = None;
        ctx.marquee_start = None;
        hide_global_drag_capsule();
        let had_drag = ctx.state.drag_visual.take().is_some();
        let had_marquee = ctx.state.marquee_box.take().is_some();
        had_drag || had_marquee
    }

    struct AppContext {
        hwnd: HWND,
        state: LumaFilesState,
        engine: EngineController,
        renderer: FilesRenderer,
        width: f32,
        height: f32,
        space_down_at: Option<Instant>,
        space_hold_triggered: bool,
        drag_start: Option<(f32, f32, PaneId, Vec<PathBuf>)>,
        pending_collapse_click: Option<(PaneId, String, usize)>,
        marquee_start: Option<(PaneId, f32, f32)>,
        scrollbar_drag: Option<(PaneId, f32, f32)>,
        col_resize_drag: Option<(DetailsColKind, f32, f32)>,
        tab_drag: Option<(usize, f32, f32, bool)>,
        input_text_drag: bool,
        preview_text_drag: bool,
        pending_high_surrogate: Option<u16>,
        ctx_menu_hwnd: HWND,
        floating_ctx_hits: Vec<crate::renderer::win::HitRegion>,
        floating_ctx_max_scroll: f32,
        floating_ctx_hover: (f32, f32),
        floating_ctx_pressed: Option<(f32, f32)>,
        floating_ctx_armed: Option<HitTarget>,
        floating_ctx_dpi: u32,
        last_anim_tick: Option<Instant>,
        pressed_button: Option<HitTarget>,
        pending_tab_click: Option<usize>,
        pending_row_click: Option<(PaneId, usize)>,
    }

    thread_local! {
        static APP: RefCell<Option<AppContext>> = const { RefCell::new(None) };
    }

    fn set_toast(ctx: &mut AppContext, msg: impl Into<String>) {
        ctx.state.toast_message = Some(msg.into());
        ctx.state.trigger_toast_anim();
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        unsafe {
            let _ = SetTimer(Some(ctx.hwnd), TIMER_TOAST_CLEAR, 3000, None);
        }
    }

    fn persist_config(state: &LumaFilesState) {
        save_config(&LumaFilesConfig {
            show_nav_pane: state.show_nav_pane,
            compact_rows: state.compact_rows,
            show_checkboxes: state.show_checkboxes,
            show_extensions: state.show_extensions,
            show_hidden: state.show_hidden,
            show_system: state.show_system,
            preview_open: state.preview_open,
            default_view: state.view_style,
            visible_cols: state.visible_cols,
            col_widths: state.col_widths,
            group_by: state.group_by,
            motion_level: state.motion_level,
            context_menu: state.ctx_menu_cfg.clone(),
            restore_tabs_on_startup: true,
            saved_tabs: state
                .tabs
                .iter()
                .take(16)
                .map(|t| crate::config::SavedTabSession {
                    left_path: t.left.current_path.clone(),
                    right_path: t.right.current_path.clone(),
                    dual_pane: t.dual_pane,
                })
                .collect(),
            saved_active_tab: state.active_tab_idx,
        });
    }

    fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let ok = if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let ptr = GlobalLock(hmem) as *mut u16;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    let _ = GlobalUnlock(hmem);
                    SetClipboardData(
                        CF_UNICODETEXT_ID,
                        Some(windows::Win32::Foundation::HANDLE(hmem.0)),
                    )
                    .is_ok()
                } else {
                    false
                }
            } else {
                false
            };
            let _ = CloseClipboard();
            ok
        }
    }

    fn write_files_to_system_clipboard(hwnd: HWND, paths: &[PathBuf], is_cut: bool) {
        if paths.is_empty() {
            return;
        }
        let mut wide_list: Vec<u16> = Vec::new();
        for p in paths {
            wide_list.extend(p.to_string_lossy().encode_utf16());
            wide_list.push(0);
        }
        wide_list.push(0);

        #[repr(C)]
        struct DropFilesHeader {
            p_files: u32,
            pt_x: i32,
            pt_y: i32,
            f_nc: i32,
            f_wide: i32,
        }
        let hdr_size = std::mem::size_of::<DropFilesHeader>();
        let total_bytes = hdr_size + wide_list.len() * std::mem::size_of::<u16>();

        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return;
            }
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) {
                let ptr = GlobalLock(hmem) as *mut u8;
                if !ptr.is_null() {
                    let hdr = DropFilesHeader {
                        p_files: hdr_size as u32,
                        pt_x: 0,
                        pt_y: 0,
                        f_nc: 0,
                        f_wide: 1,
                    };
                    std::ptr::write(ptr as *mut DropFilesHeader, hdr);
                    std::ptr::copy_nonoverlapping(
                        wide_list.as_ptr() as *const u8,
                        ptr.add(hdr_size),
                        wide_list.len() * 2,
                    );
                    let _ = GlobalUnlock(hmem);
                    let _ = SetClipboardData(
                        CF_HDROP_ID,
                        Some(windows::Win32::Foundation::HANDLE(hmem.0)),
                    );
                }
            }
            let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            if fmt != 0
                && let Ok(heff) = GlobalAlloc(GMEM_MOVEABLE, 4)
            {
                let ptr = GlobalLock(heff) as *mut u32;
                if !ptr.is_null() {
                    *ptr = if is_cut { 2 } else { 5 };
                    let _ = GlobalUnlock(heff);
                    let _ = SetClipboardData(fmt, Some(windows::Win32::Foundation::HANDLE(heff.0)));
                }
            }
            let _ = CloseClipboard();
        }
    }

    fn read_files_from_system_clipboard(hwnd: HWND) -> Option<(Vec<PathBuf>, bool)> {
        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return None;
            }
            let mut result = None;
            if let Ok(h) = GetClipboardData(CF_HDROP_ID) {
                let hdrop = HDROP(h.0);
                let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                if count > 0 {
                    let mut paths = Vec::with_capacity(count as usize);
                    for i in 0..count {
                        let len = DragQueryFileW(hdrop, i, None);
                        if len > 0 {
                            let mut buf = vec![0u16; (len + 1) as usize];
                            let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                            if got > 0 {
                                paths.push(PathBuf::from(String::from_utf16_lossy(
                                    &buf[..got as usize],
                                )));
                            }
                        }
                    }
                    let mut is_cut = false;
                    let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
                    if fmt != 0
                        && let Ok(he) = GetClipboardData(fmt)
                    {
                        let hg = windows::Win32::Foundation::HGLOBAL(he.0);
                        let p = GlobalLock(hg) as *const u32;
                        if !p.is_null() {
                            is_cut = (*p & 2) != 0;
                            let _ = GlobalUnlock(hg);
                        }
                    }
                    if !paths.is_empty() {
                        result = Some((paths, is_cut));
                    }
                }
            }
            let _ = CloseClipboard();
            result
        }
    }

    fn read_text_from_clipboard(hwnd: HWND) -> Option<String> {
        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return None;
            }
            let mut out = None;
            if let Ok(handle) = GetClipboardData(CF_UNICODETEXT_ID) {
                let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
                let ptr = GlobalLock(hglobal) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while len < 4096 && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    out = Some(String::from_utf16_lossy(slice));
                    let _ = GlobalUnlock(hglobal);
                }
            }
            let _ = CloseClipboard();
            out
        }
    }

    fn is_ctrl_down() -> bool {
        unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
    }

    fn is_shift_down() -> bool {
        unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
    }

    fn is_alt_down() -> bool {
        unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 }
    }

    fn same_drive(a: &std::path::Path, b: &std::path::Path) -> bool {
        let sa = a.to_string_lossy().to_ascii_lowercase();
        let sb = b.to_string_lossy().to_ascii_lowercase();
        sa.len() >= 2 && sb.len() >= 2 && sa.as_bytes()[1] == b':' && sa.as_bytes()[0] == sb.as_bytes()[0]
    }

    fn is_valid_drop_destination(sources: &[PathBuf], dest_dir: &std::path::Path) -> bool {
        let dest_norm = normalize_path_key(&dest_dir.to_string_lossy());
        if dest_norm.is_empty() {
            return false;
        }
        // Only reject read-only virtual roots; allow writable MTP / Shell namespace device targets!
        if matches!(
            dest_norm.as_str(),
            "shell:thispc"
                | "shell:networkplacesfolder"
                | "shell:wsl"
                | "shell:recyclebinfolder"
                | "shell:quickaccess"
                | "shell:home"
        ) {
            return false;
        }
        for src in sources {
            let src_norm = normalize_path_key(&src.to_string_lossy());
            if src_norm == dest_norm {
                return false;
            }
            if dest_norm.starts_with(&format!("{src_norm}\\")) {
                return false;
            }
            if let Some(parent) = src.parent() {
                let par_norm = normalize_path_key(&parent.to_string_lossy());
                if par_norm == dest_norm {
                    return false;
                }
            }
        }
        true
    }

    fn create_folder_hicon() -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
        unsafe {
            let w = 32i32;
            let h = 32i32;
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
            let hbm_color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            if !bits.is_null() {
                let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                for y in 0..h {
                    for x in 0..w {
                        let mut argb: u32 = 0x0000_0000;
                        if (3..=14).contains(&x) && (5..=10).contains(&y) {
                            argb = 0xFF_38_88_D8;
                        }
                        if (3..=28).contains(&x) && (9..=26).contains(&y) {
                            let corner = (x == 3 || x == 28) && (y == 9 || y == 26);
                            if !corner {
                                let t = (y - 9) as f32 / 17.0;
                                let r = (82.0 - t * 34.0) as u32;
                                let g = (178.0 - t * 48.0) as u32;
                                let b = (252.0 - t * 24.0) as u32;
                                argb = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                            }
                        }
                        if (4..=27).contains(&x) && y == 11 {
                            argb = 0xFF_8C_D4_FF;
                        }
                        pixels[(y * w + x) as usize] = argb;
                    }
                }
            }
            let mask_bytes = [0u8; 128];
            let hbm_mask = CreateBitmap(w, h, 1, 1, Some(mask_bytes.as_ptr() as *const _));
            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: hbm_mask,
                hbmColor: hbm_color,
            };
            let icon = CreateIconIndirect(&info).ok();
            let _ = DeleteObject(hbm_color.into());
            let _ = DeleteObject(hbm_mask.into());
            icon
        }
    }

    fn parse_initial_args() -> (String, Option<String>, Option<(i32, i32)>, Option<String>) {
        let mut args = std::env::args().skip(1);
        let mut open_path = None;
        let mut select_file = None;
        let mut init_pos: Option<(i32, i32)> = None;
        let mut dual_right: Option<String> = None;
        while let Some(arg) = args.next() {
            if arg == "--open" {
                open_path = args.next();
            } else if arg == "--pos" {
                if let Some(v) = args.next()
                    && let Some((xs, ys)) = v.split_once(',')
                    && let (Ok(px), Ok(py)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>())
                {
                    init_pos = Some((px, py));
                }
            } else if arg == "--dual" {
                dual_right = args.next();
            } else if arg == "--select" {
                if let Some(p) = args.next() {
                    let pb = PathBuf::from(&p);
                    if let Some(parent) = pb.parent() {
                        open_path = Some(parent.to_string_lossy().into_owned());
                    }
                    select_file = Some(p);
                }
            } else if !arg.starts_with("--") && open_path.is_none() {
                open_path = Some(arg);
            }
        }
        let default_dir = open_path.unwrap_or_else(|| {
            std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string())
        });
        (default_dir, select_file, init_pos, dual_right)
    }

    pub fn run() {
        let _ = tracing_subscriber::fmt().with_target(false).try_init();
        let (initial_path, select_file, init_pos, dual_right) = parse_initial_args();

        unsafe {
            let ole_ok = OleInitialize(None).is_ok();
            let _ = SetCurrentProcessExplicitAppUserModelID(w!("LumaShell.Files"));
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("LumaFilesMainWindow");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let title = HSTRING::from("文件资源管理器");
            let (win_x, win_y) = init_pos.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
            let hwnd = CreateWindowExW(
                Default::default(),
                class_name,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                win_x,
                win_y,
                1260,
                800,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .expect("create luma-files window");
            DragAcceptFiles(hwnd, true);
            crate::shell_ext::prewarm_common_shell_ext_buckets();

            let drag_cls = w!("LumaFilesDragCapsuleOverlay");
            let wc_drag = WNDCLASSW {
                lpfnWndProc: Some(drag_capsule_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: drag_cls,
                ..Default::default()
            };
            RegisterClassW(&wc_drag);
            let drag_capsule_hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                drag_cls,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default();

            let ctx_cls = w!("LumaFilesFloatingCtxOverlay");
            let wc_ctx = WNDCLASSW {
                lpfnWndProc: Some(floating_ctx_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: ctx_cls,
                ..Default::default()
            };
            RegisterClassW(&wc_ctx);
            let ctx_menu_hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                ctx_cls,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(hwnd),
                None,
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default();

            if let Some(hicon) = create_folder_hicon() {
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(hicon.0 as isize)));
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(hicon.0 as isize)));
            }

            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let backdrop: i32 = 2;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const _ as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let margins = MARGINS {
                cxLeftWidth: 1,
                cxRightWidth: 1,
                cyTopHeight: 1,
                cyBottomHeight: 1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            // Force Win32 to fire WM_NCCALCSIZE(wparam=1) immediately so native titlebar disappears completely
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );

            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let w = (rc.right - rc.left).max(1) as u32;
            let h = (rc.bottom - rc.top).max(1) as u32;

            let renderer = FilesRenderer::new(hwnd, w, h).expect("init D2D renderer");
            let mut pdf_deploy_err: Option<String> = None;
            // A01: Ensure bundled runtime/preview/win-x64/pdfium.dll is deployed next to the exe
            // under `preview-runtime/pdfium.dll` before the first PDF preview request!
            if let Ok(exe_path) = std::env::current_exe()
                && let Some(exe_dir) = exe_path.parent()
            {
                let dst_dir = exe_dir.join("preview-runtime");
                let dst_dll = dst_dir.join("pdfium.dll");
                if !dst_dll.exists() {
                    let mut candidates: Vec<PathBuf> = Vec::new();
                    let mut anc = Some(exe_dir);
                    for _ in 0..6 {
                        if let Some(d) = anc {
                            candidates.push(d.join("runtime").join("preview").join("win-x64").join("pdfium.dll"));
                            candidates.push(d.join("my-shell").join("runtime").join("preview").join("win-x64").join("pdfium.dll"));
                            anc = d.parent();
                        }
                    }
                    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                    if let Some(ws) = manifest_root.parent().and_then(|p| p.parent()) {
                        candidates.push(ws.join("runtime").join("preview").join("win-x64").join("pdfium.dll"));
                    }
                    let mut deploy_err: Option<String> = None;
                    for src in candidates {
                        if src.is_file() {
                            if let Err(e) = std::fs::create_dir_all(&dst_dir) {
                                deploy_err = Some(format!("PDF 预览目录创建失败：{e}"));
                                break;
                            }
                            match std::fs::copy(&src, &dst_dll) {
                                Ok(_) => {
                                    deploy_err = None;
                                    break;
                                }
                                Err(e) => {
                                    deploy_err = Some(format!("PDF 预览组件复制失败：{e}"));
                                }
                            }
                        }
                    }
                    if let Some(ref err_msg) = deploy_err {
                        eprintln!("[luma-files] {err_msg}");
                    }
                    pdf_deploy_err = deploy_err;
                }
            }
            let engine = EngineController::start(hwnd);
            let cfg = load_config();
            let has_open_cli = std::env::args().any(|a| a == "--open");
            let mut state = LumaFilesState::new(initial_path.clone());
            if let Some(ref right_p) = dual_right {
                state.tabs[0].dual_pane = true;
                state.tabs[0].right.current_path = right_p.clone();
                engine.send(WorkerCmd::Navigate {
                    tab_id: 1,
                    req_gen: 2,
                    pane: PaneId::Right,
                    path: right_p.clone(),
                    select_file: None,
                });
            } else if !has_open_cli && cfg.restore_tabs_on_startup && !cfg.saved_tabs.is_empty() {
                let sanitize = |p: &str| -> String {
                    if p.to_ascii_lowercase().starts_with("shell:") || std::path::Path::new(p).exists() {
                        p.to_string()
                    } else {
                        "shell:ThisPc".to_string()
                    }
                };
                state.tabs.clear();
                state.next_tab_id = 1;
                for st_tab in cfg.saved_tabs.iter().take(16) {
                    let id = state.next_tab_id;
                    state.next_tab_id += 1;
                    state.tabs.push(crate::state::TabState::new(
                        id,
                        sanitize(&st_tab.left_path),
                        sanitize(&st_tab.right_path),
                        st_tab.dual_pane,
                    ));
                }
                if state.tabs.is_empty() {
                    state.tabs.push(crate::state::TabState::new(1, initial_path.clone(), initial_path.clone(), false));
                    state.next_tab_id = 2;
                }
                state.active_tab_idx = cfg.saved_active_tab.min(state.tabs.len() - 1);
                if state.current_tab().dual_pane {
                    let rp = state.current_tab().right.current_path.clone();
                    let tid = state.current_tab().id;
                    let rgen = state.next_req_gen;
                    state.next_req_gen += 1;
                    state.current_tab_mut().pane_mut(PaneId::Right).active_request_id = rgen;
                    engine.send(WorkerCmd::Navigate {
                        tab_id: tid,
                        req_gen: rgen,
                        pane: PaneId::Right,
                        path: rp,
                        select_file: None,
                    });
                }
            }
        let fv_store = crate::config::load_folder_views();
        state.folder_view_overrides = fv_store.views;
        state.item_aliases = fv_store.aliases;
            sync_os_reduce_motion(None);
            state.show_nav_pane = cfg.show_nav_pane;
            state.compact_rows = cfg.compact_rows;
            state.show_checkboxes = cfg.show_checkboxes;
            state.show_extensions = cfg.show_extensions;
            state.show_hidden = cfg.show_hidden;
            state.show_system = cfg.show_system;
            state.preview_open = cfg.preview_open;
            state.visible_cols = cfg.visible_cols;
            state.col_widths = cfg.col_widths;
            state.group_by = cfg.group_by;
            state.motion_level = cfg.motion_level;
            shell_core::anim::set_global_motion_level(cfg.motion_level as u8);
            state.ctx_menu_cfg = cfg.context_menu;
            state.shell_ext_catalog = crate::shell_ext::scan_catalog();
            state.view_style = cfg.default_view;
            state.snap_all_ui_anims();
            state.tags = tags::load_tags();
            if let Some(err_msg) = pdf_deploy_err {
                state.toast_message = Some(err_msg);
            }
            state.is_maximized = IsZoomed(hwnd).as_bool();

            engine.send(WorkerCmd::SetListFilters {
                include_hidden: state.show_hidden,
                include_system: state.show_system,
            });
            engine.send(WorkerCmd::InitPlaces);
            let init_tab_id = state.current_tab().id;
            let init_gen = state.next_req_gen;
            state.next_req_gen += 1;
            state.current_tab_mut().pane_mut(PaneId::Left).active_request_id = init_gen;
            let init_left_path = state.current_tab().left.current_path.clone();
            engine.send(WorkerCmd::Navigate {
                tab_id: init_tab_id,
                req_gen: init_gen,
                pane: PaneId::Left,
                path: init_left_path,
                select_file,
            });

            APP.with(|cell| {
                *cell.borrow_mut() = Some(AppContext {
                    hwnd,
                    state,
                    engine,
                    renderer,
                    width: w as f32,
                    height: h as f32,
                    space_down_at: None,
                    space_hold_triggered: false,
                    drag_start: None,
                    pending_collapse_click: None,
                    marquee_start: None,
                    scrollbar_drag: None,
                    col_resize_drag: None,
                    tab_drag: None,
                    input_text_drag: false,
                    preview_text_drag: false,
                    pending_high_surrogate: None,
                    ctx_menu_hwnd,
                    floating_ctx_hits: Vec::new(),
                    floating_ctx_max_scroll: 0.0,
                    floating_ctx_hover: (-1.0, -1.0),
                    floating_ctx_pressed: None,
                    floating_ctx_armed: None,
                    floating_ctx_dpi: 96,
                    last_anim_tick: None,
                    pressed_button: None,
                    pending_tab_click: None,
                    pending_row_click: None,
                });
            });
            APP.with(|cell| {
                if let Some(ctx) = cell.borrow().as_ref() {
                    DRAG_CAPSULE.with(|dc| {
                        *dc.borrow_mut() = Some(DragCapsuleCtx {
                            hwnd: drag_capsule_hwnd,
                            d2d_factory: ctx.renderer.d2d_factory().clone(),
                            font_center: ctx.renderer.font_center().clone(),
                            label: String::new(),
                            is_copy: false,
                            visible: false,
                            ole_drag_active: false,
                            ole_sources: Vec::new(),
                            ole_src_pane: PaneId::Left,
                            pendulum: shell_core::anim::PendulumState::rest(),
                            last_cursor_x: None,
                            last_tick: Instant::now(),
                        });
                    });
                }
            });

            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = InvalidateRect(Some(hwnd), None, false);


            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !drag_capsule_hwnd.0.is_null() {
                let _ = DestroyWindow(drag_capsule_hwnd);
            }
            if !ctx_menu_hwnd.0.is_null() {
                let _ = DestroyWindow(ctx_menu_hwnd);
            }
            // r146: Explicitly release all D2D/DWrite COM resources held in thread-local storage
            // BEFORE OleUninitialize() and CRT TLS teardown (fixes d2d1.dll 0xc0000005 on exit).
            DRAG_CAPSULE.with(|dc| {
                *dc.borrow_mut() = None;
            });
            APP.with(|cell| {
                *cell.borrow_mut() = None;
            });
            if ole_ok {
                OleUninitialize();
            }
        }
    }

    fn update_ime_position(hwnd: HWND, cx: f32, cy: f32) {
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc.0.is_null() {
                return;
            }
            let pt = POINT { x: cx.round() as i32, y: cy.round() as i32 };
            let comp = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: pt,
                rcArea: RECT::default(),
            };
            let _ = ImmSetCompositionWindow(himc, &comp);
            let cand_pos = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_CANDIDATEPOS,
                ptCurrentPos: pt,
                rcArea: RECT::default(),
            };
            let _ = ImmSetCandidateWindow(himc, &cand_pos);
            let cand_ex = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_EXCLUDE,
                ptCurrentPos: pt,
                rcArea: RECT { left: pt.x, top: pt.y - 24, right: pt.x + 2, bottom: pt.y + 4 },
            };
            let _ = ImmSetCandidateWindow(himc, &cand_ex);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }

    fn sync_floating_ctx_menu(ctx: &mut AppContext) {
        if ctx.ctx_menu_hwnd.0.is_null() {
            return;
        }
        let ActivePopup::ContextMenu { x, y, pane, submenu } = ctx.state.active_popup else {
            ctx.floating_ctx_hits.clear();
            ctx.floating_ctx_max_scroll = 0.0;
            ctx.floating_ctx_pressed = None;
            ctx.floating_ctx_armed = None;
            ctx.state.closing_ctx_menu = false;
            unsafe {
                let _ = ShowWindow(ctx.ctx_menu_hwnd, SW_HIDE);
            }
            return;
        };
        let anchor_pt = if let Some((sx, sy)) = ctx.state.ctx_menu_screen_pos {
            POINT { x: sx, y: sy }
        } else {
            let mut pt = POINT { x, y };
            let _ = unsafe { ClientToScreen(ctx.hwnd, &mut pt) };
            pt
        };
        let (work, dpi) = monitor_work_and_dpi_at(anchor_pt);
        let scale = (dpi.max(96) as f32) / 96.0;
        let work_h_dip = ((work.bottom - work.top).max(240) as f32) / scale;
        let (mw, mh, total_w, _) = ctx.renderer.compute_floating_ctx_canvas_dip(&ctx.state, pane, submenu, work_h_dip);
        let sub_w = (total_w - mw - 6.0).max(0.0);
        let mw_px = (mw * scale).ceil() as i32;
        let mh_px = (mh * scale).ceil() as i32;
        let sub_w_px = (sub_w * scale).ceil() as i32;
        let (win_x, win_y, submenu_on_left) = crate::compute_floating_menu_screen_rect(
            anchor_pt.x,
            anchor_pt.y,
            mw_px,
            mh_px,
            sub_w_px,
            work.left,
            work.top,
            work.right,
            work.bottom,
        );
        // r149: Anchor primary context-menu expansion directly to exact cursor position inside floating canvas
        // (handles upward/leftward flips near screen edges and submenu_on_left offset cleanly!).
        ctx.state.ctx_menu_anim.origin_x = ((anchor_pt.x - win_x) as f32 / scale).clamp(0.0, total_w);
        ctx.state.ctx_menu_anim.origin_y = ((anchor_pt.y - win_y) as f32 / scale).clamp(0.0, mh);
        ctx.floating_ctx_dpi = dpi;
        let d2d = ctx.renderer.d2d_factory().clone();
        let hover_dip = ctx.floating_ctx_hover;
        let pressed_dip = ctx.floating_ctx_pressed;
        if let Some((hits, max_scroll)) = present_layered_d2d_overlay(
            ctx.ctx_menu_hwnd,
            &d2d,
            win_x,
            win_y,
            total_w,
            mh,
            dpi,
            |rt| {
                ctx.renderer.render_floating_ctx_on_dc(
                    rt,
                    &ctx.state,
                    pane,
                    submenu,
                    hover_dip,
                    pressed_dip,
                    mw,
                    mh,
                    submenu_on_left,
                    sub_w,
                )
            },
        ) {
            ctx.floating_ctx_hits = hits;
            ctx.floating_ctx_max_scroll = max_scroll;
        }
    }

    unsafe extern "system" fn drag_capsule_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_TIMER && wparam.0 == TIMER_DRAG_CAPSULE_PENDULUM {
            let mut pt = POINT::default();
            let got_pt = unsafe { GetCursorPos(&mut pt) }.is_ok();
            let mut kill_timer = false;
            DRAG_CAPSULE.with(|cell| {
                if let Some(dc) = cell.borrow_mut().as_mut() {
                    if !dc.visible {
                        kill_timer = true;
                        return;
                    }
                    let now_p = Instant::now();
                    let dt_p = now_p.duration_since(dc.last_tick).as_secs_f32().clamp(0.004, 0.05);
                    dc.last_tick = now_p;
                    if got_pt {
                        if let Some(prev_x) = dc.last_cursor_x.replace(pt.x)
                            && pt.x != prev_x
                        {
                            let vx = (pt.x - prev_x) as f32 / dt_p;
                            dc.pendulum.apply_velocity(vx);
                        }
                    }
                    let still_swinging = dc.pendulum.step(dt_p);
                    if !still_swinging {
                        kill_timer = true;
                    }
                    if got_pt {
                        let (_, dpi) = monitor_work_and_dpi_at(pt);
                        let (sx, sy) = crate::compute_drag_capsule_screen_pos(pt.x, pt.y, dpi);
                        let angle_rad = dc.pendulum.angle_rad;
                        let w_dip = ((dc.label.chars().count() as f32) * 10.5 + 34.0).clamp(116.0, 290.0);
                        let h_dip = 32.0f32;
                        let pad_x = 18.0f32;
                        let pad_top = 8.0f32;
                        let pad_bot = 36.0f32;
                        let _ = present_layered_d2d_overlay(
                            dc.hwnd,
                            &dc.d2d_factory,
                            sx - pad_x as i32,
                            sy - pad_top as i32,
                            w_dip + pad_x * 2.0,
                            h_dip + pad_top + pad_bot,
                            dpi,
                            |rt| {
                                FilesRenderer::render_drag_capsule_on_dc(
                                    rt,
                                    &dc.font_center,
                                    w_dip,
                                    h_dip,
                                    pad_x,
                                    pad_top,
                                    angle_rad,
                                    &dc.label,
                                    dc.is_copy,
                                );
                            },
                        );
                    }
                } else {
                    kill_timer = true;
                }
            });
            if kill_timer {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_DRAG_CAPSULE_PENDULUM);
                }
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    unsafe extern "system" fn floating_ctx_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEMOVE => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        let scale = (ctx.floating_ctx_dpi.max(96) as f32) / 96.0;
                        let fx = x_px / scale;
                        let fy = y_px / scale;
                        ctx.floating_ctx_hover = (fx, fy);
                        if let ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: cur_sub } = ctx.state.active_popup {
                            let hit_rec = ctx
                                .floating_ctx_hits
                                .iter()
                                .rev()
                                .find(|h| fx >= h.rect.left && fx <= h.rect.right && fy >= h.rect.top && fy <= h.rect.bottom);
                            let fkey = hit_rec.map(|h| {
                                FilesRenderer::rect_hover_key(h.rect.left, h.rect.top, h.rect.right, h.rect.bottom)
                            });
                            if ctx.state.set_active_hover_key(fkey) {
                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            }
                            let hit_t = hit_rec.map(|h| h.target.clone());
                            let next_sub = match hit_t {
                                Some(HitTarget::CtxAction("sendto")) => Some(FileCtxSubmenu::SendTo),
                                Some(HitTarget::CtxRunShellExt(ref cmd)) => {
                                    if let Some(idx) = ctx.state.active_ext_verbs.iter().position(|e| &e.command == cmd && !e.sub_items.is_empty()) {
                                        Some(FileCtxSubmenu::ExtSub(idx))
                                    } else {
                                        cur_sub
                                    }
                                }
                                Some(HitTarget::CtxRunSendTo(_)) => cur_sub,
                                _ => cur_sub,
                            };
                            if next_sub != cur_sub {
                                ctx.state.active_popup = ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: next_sub };
                                if next_sub.is_some() {
                                    ctx.state.submenu_anim.open_from(0.0, 48.0);
                                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                }
                            }
                            sync_floating_ctx_menu(ctx);
                        }
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut arm_capture = false;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        let scale = (ctx.floating_ctx_dpi.max(96) as f32) / 96.0;
                        let fx = x_px / scale;
                        let fy = y_px / scale;
                        ctx.floating_ctx_hover = (fx, fy);
                        let hit_t = ctx
                            .floating_ctx_hits
                            .iter()
                            .rev()
                            .find(|h| fx >= h.rect.left && fx <= h.rect.right && fy >= h.rect.top && fy <= h.rect.bottom)
                            .map(|h| h.target.clone());
                        if let Some(target) = hit_t {
                            if let HitTarget::CtxRunShellExt(ref cmd) = target
                                && let Some(idx) = ctx.state.active_ext_verbs.iter().position(|e| &e.command == cmd && !e.sub_items.is_empty())
                                && let ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, .. } = ctx.state.active_popup
                            {
                                ctx.state.active_popup = ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: Some(FileCtxSubmenu::ExtSub(idx)) };
                                sync_floating_ctx_menu(ctx);
                                return;
                            }
                            ctx.floating_ctx_pressed = Some((fx, fy));
                            ctx.floating_ctx_armed = Some(target);
                            arm_capture = true;
                            sync_floating_ctx_menu(ctx);
                        }
                    }
                });
                if arm_capture {
                    unsafe {
                        let _ = SetCapture(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                unsafe {
                    let _ = ReleaseCapture();
                }
                let mut main_hwnd = HWND::default();
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        main_hwnd = ctx.hwnd;
                        let scale = (ctx.floating_ctx_dpi.max(96) as f32) / 96.0;
                        let fx = x_px / scale;
                        let fy = y_px / scale;
                        ctx.floating_ctx_hover = (fx, fy);
                        ctx.floating_ctx_pressed = None;
                        let armed = ctx.floating_ctx_armed.take();
                        let hit_t = ctx
                            .floating_ctx_hits
                            .iter()
                            .rev()
                            .find(|h| fx >= h.rect.left && fx <= h.rect.right && fy >= h.rect.top && fy <= h.rect.bottom)
                            .map(|h| h.target.clone());
                        if let (Some(armed_t), Some(rel_t)) = (armed, hit_t)
                            && armed_t == rel_t
                        {
                            dispatch_hit_target(ctx, rel_t, 0.0, 0.0);
                        }
                        sync_floating_ctx_menu(ctx);
                    }
                });
                if !main_hwnd.0.is_null() {
                    repaint(main_hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        if ctx.floating_ctx_max_scroll > 0.0 {
                            let step = -(delta / 120.0) * 54.0;
                            ctx.state.ctx_menu_scroll_y = (ctx.state.ctx_menu_scroll_y + step).clamp(0.0, ctx.floating_ctx_max_scroll);
                            sync_floating_ctx_menu(ctx);
                        }
                    }
                });
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if (wparam.0 as u16) == VK_ESCAPE.0 {
                    let mut main_hwnd = HWND::default();
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            main_hwnd = ctx.hwnd;
                            let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
                            if eff_ml > 0 && matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. }) {
                                ctx.state.closing_ctx_menu = true;
                                ctx.state.ctx_menu_anim.close_to_origin();
                                ctx.state.submenu_anim.close_to_origin();
                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            } else {
                                ctx.state.closing_ctx_menu = false;
                                ctx.state.active_popup = ActivePopup::None;
                            }
                            sync_floating_ctx_menu(ctx);
                        }
                    });
                    if !main_hwnd.0.is_null() {
                        repaint(main_hwnd);
                    }
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn repaint(hwnd: HWND) {
        APP.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(ctx) = guard.as_mut()
            {
                sync_floating_ctx_menu(ctx);
            }
        });
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn open_custom_properties(ctx: &mut AppContext, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let meta = std::fs::metadata(&path).ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let raw_attrs = unsafe {
            let w = HSTRING::from(path.to_string_lossy().as_ref());
            GetFileAttributesW(&w)
        };
        let valid_attrs = raw_attrs != u32::MAX;
        let readonly = if valid_attrs {
            (raw_attrs & FILE_ATTRIBUTE_READONLY.0) != 0
        } else {
            meta.as_ref().map(|m| m.permissions().readonly()).unwrap_or(false)
        };
        let hidden = valid_attrs && (raw_attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        let archive = valid_attrs && (raw_attrs & FILE_ATTRIBUTE_ARCHIVE.0) != 0;
        let system_attr = valid_attrs && (raw_attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0;

        let size_bytes = if is_dir { 0 } else { meta.as_ref().map(|m| m.len()).unwrap_or(0) };
        let size_display = if is_dir {
            "文件夹".to_string()
        } else {
            format!("{} ({} 字节)", format_bytes_adaptive(size_bytes), size_bytes)
        };
        let on_disk = if is_dir || size_bytes == 0 {
            0
        } else {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::Storage::FileSystem::{
                CreateFileW, FileStandardInfo, GetCompressedFileSizeW, GetDiskFreeSpaceW,
                GetFileInformationByHandleEx, FILE_ATTRIBUTE_COMPRESSED,
                FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
                FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, OPEN_EXISTING,
            };
            let is_comp_or_sparse = valid_attrs
                && (raw_attrs & (FILE_ATTRIBUTE_COMPRESSED.0 | FILE_ATTRIBUTE_SPARSE_FILE.0)) != 0;
            let w = HSTRING::from(path.to_string_lossy().as_ref());
            let compressed_size = if is_comp_or_sparse {
                let mut hi = 0u32;
                let lo = unsafe { GetCompressedFileSizeW(&w, Some(&mut hi)) };
                if lo != u32::MAX || unsafe { windows::Win32::Foundation::GetLastError().0 } == 0 {
                    Some(((hi as u64) << 32) | (lo as u64))
                } else {
                    None
                }
            } else {
                None
            };
            let fs_alloc_size = if !is_comp_or_sparse {
                let h = unsafe {
                    CreateFileW(
                        &w,
                        0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                        None,
                        OPEN_EXISTING,
                        FILE_FLAG_BACKUP_SEMANTICS,
                        None,
                    )
                };
                if let Ok(handle) = h {
                    let mut std_info = FILE_STANDARD_INFO::default();
                    let ok = unsafe {
                        GetFileInformationByHandleEx(
                            handle,
                            FileStandardInfo,
                            (&mut std_info as *mut FILE_STANDARD_INFO).cast(),
                            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
                        )
                        .is_ok()
                    };
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    if ok && std_info.AllocationSize >= 0 {
                        Some(std_info.AllocationSize as u64)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            let mut cluster_size = 4096u64;
            if let Some(root_str) = crate::recycle_bin_volume_root(&path.to_string_lossy()) {
                let root_w = HSTRING::from(root_str.as_str());
                let mut spc = 0u32;
                let mut bps = 0u32;
                let mut free_c = 0u32;
                let mut total_c = 0u32;
                if unsafe {
                    GetDiskFreeSpaceW(
                        &root_w,
                        Some(&mut spc),
                        Some(&mut bps),
                        Some(&mut free_c),
                        Some(&mut total_c),
                    )
                    .is_ok()
                } {
                    let c = (spc as u64).saturating_mul(bps as u64);
                    if c > 0 {
                        cluster_size = c;
                    }
                }
            }
            crate::compute_allocated_size_bytes(
                size_bytes,
                is_comp_or_sparse,
                compressed_size,
                fs_alloc_size,
                cluster_size,
            )
        };
        let size_on_disk_display = if is_dir {
            "—".to_string()
        } else {
            format!("{} ({} 字节)", format_bytes_adaptive(on_disk), on_disk)
        };
        // Non-blocking: compute folder child summary asynchronously in LoadPropertiesAcl worker thread!
        let child_summary = if is_dir {
            Some("正在统计…".to_string())
        } else {
            None
        };
        let fmt_st = |st: Option<std::time::SystemTime>| -> String {
            use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
            use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
            let Some(t) = st else {
                return "—".to_string();
            };
            let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let ticks = secs.saturating_add(11_644_473_600).saturating_mul(10_000_000);
            let ft = FILETIME { dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32, dwHighDateTime: (ticks >> 32) as u32 };
            let mut su = SYSTEMTIME::default();
            let mut sl = SYSTEMTIME::default();
            unsafe {
                if FileTimeToSystemTime(&ft, &mut su).is_ok()
                    && SystemTimeToTzSpecificLocalTime(None, &su, &mut sl).is_ok()
                {
                    return format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", sl.wYear, sl.wMonth, sl.wDay, sl.wHour, sl.wMinute, sl.wSecond);
                }
            }
            "—".to_string()
        };
        let created_display = fmt_st(meta.as_ref().and_then(|m| m.created().ok()));
        let modified_display = fmt_st(meta.as_ref().and_then(|m| m.modified().ok()));
        let accessed_display = fmt_st(meta.as_ref().and_then(|m| m.accessed().ok()));
        let file_type = if is_dir {
            "文件夹".to_string()
        } else {
            path.extension()
                .and_then(|e| e.to_str())
                .map(|e| format!("{} 文件 (.{})", e.to_ascii_uppercase(), e.to_ascii_lowercase()))
                .unwrap_or_else(|| "文件".to_string())
        };
        let opens_with = if is_dir {
            "Luma Files".to_string()
        } else {
            "系统默认关联应用".to_string()
        };
        let path_str_low = path.to_string_lossy().to_ascii_lowercase();
        let (name, file_type, opens_with, size_display) = if path_str_low == "shell:thispc" {
            ("此电脑".to_string(), "系统虚拟文件夹".to_string(), "Luma Files".to_string(), format!("{} 个驱动器", ctx.state.sidebar_drives.len()))
        } else if path_str_low == "shell:recyclebinfolder" {
            ("回收站".to_string(), "系统虚拟文件夹".to_string(), "Luma Files".to_string(), "—".to_string())
        } else if path_str_low == "shell:networkplacesfolder" {
            ("网络".to_string(), "系统虚拟文件夹".to_string(), "Luma Files".to_string(), "—".to_string())
        } else {
            (name, file_type, opens_with, size_display)
        };
        let (is_valid_pe, signature_status) = if is_dir || path_str_low.starts_with("shell:") {
            (false, "不适用（非可执行文件）".to_string())
        } else {
            let ext_low = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if matches!(ext_low.as_str(), "exe" | "dll" | "sys" | "ocx" | "scr") {
                // Safe bounds-checked PE header + optional header + Authenticode directory inspection (once on modal open)
                let (valid_pe, has_sig) = std::fs::File::open(&path)
                    .ok()
                    .and_then(|mut f| {
                        use std::io::Read;
                        let mut hdr = vec![0u8; 4096];
                        let n = f.read(&mut hdr).ok()?;
                        let slice = hdr.get(..n)?;
                        if slice.get(0..2) != Some(b"MZ") {
                            return Some((false, false));
                        }
                        let pe_bytes: [u8; 4] = slice.get(0x3c..0x40)?.try_into().ok()?;
                        let pe = u32::from_le_bytes(pe_bytes) as usize;
                        let opt = pe.checked_add(24)?;
                        let opt_magic_end = opt.checked_add(2)?;
                        if opt_magic_end > n || slice.get(pe..pe.checked_add(4)?) != Some(b"PE\0\0") {
                            return Some((false, false));
                        }
                        let magic_bytes: [u8; 2] = slice.get(opt..opt_magic_end)?.try_into().ok()?;
                        let magic = u16::from_le_bytes(magic_bytes);
                        let sec_off = match magic {
                            0x10b => opt.checked_add(128)?, // PE32
                            0x20b => opt.checked_add(144)?, // PE32+
                            _ => return Some((false, false)),
                        };
                        let sec_end = sec_off.checked_add(8)?;
                        if sec_end > n {
                            return Some((true, false));
                        }
                        let rva_b: [u8; 4] = slice.get(sec_off..sec_off + 4)?.try_into().ok()?;
                        let sz_b: [u8; 4] = slice.get(sec_off + 4..sec_end)?.try_into().ok()?;
                        let cert_rva = u32::from_le_bytes(rva_b);
                        let cert_sz = u32::from_le_bytes(sz_b);
                        Some((true, cert_rva > 0 && cert_sz > 0))
                    })
                    .unwrap_or((false, false));
                let status = if has_sig {
                    "已包含 Authenticode 数字签名（PE 证书表有效）".to_string()
                } else {
                    "此文件没有数字签名".to_string()
                };
                (valid_pe, status)
            } else {
                (false, "此文件没有数字签名".to_string())
            }
        };
        ctx.state.properties_modal = Some(PropertiesModalState {
            tab: PropsTab::General,
            path: path.clone(),
            name,
            is_dir,
            file_type,
            opens_with,
            size_bytes,
            size_display,
            size_on_disk_display,
            child_summary,
            created_display,
            modified_display,
            accessed_display,
            readonly,
            hidden,
            archive,
            system_attr,
            is_valid_pe,
            signature_status,
            security_acl_lines: if path_str_low.starts_with("shell:") {
                Vec::new()
            } else {
                vec!["正在后台读取 NTFS 权限…".to_string()]
            },
            security_selected_idx: 0,
            owner_name: {
                let dom = std::env::var("USERDOMAIN").unwrap_or_default();
                let usr = std::env::var("USERNAME").unwrap_or_default();
                if !dom.is_empty() && !usr.is_empty() {
                    format!("{dom}\\{usr}")
                } else if !usr.is_empty() {
                    usr
                } else {
                    "本机用户".to_string()
                }
            },
            computer_name: {
                let cn = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "本机".to_string());
                format!("{cn} (这台电脑)")
            },
            embedded_signatures: Vec::new(),
            catalog_signatures: Vec::new(),
            previous_versions: Vec::new(),
        });
        ctx.state.active_popup = ActivePopup::PropertiesModal;
        if !path_str_low.starts_with("shell:") {
            ctx.engine.send(WorkerCmd::LoadPropertiesAcl { path });
        }
    }

    fn compute_tooltip_for_point(ctx: &AppContext, x: f32, y: f32) -> Option<String> {
        if ctx.state.active_popup != ActivePopup::None {
            return None;
        }
        match ctx.renderer.hit_test(x, y)? {
            HitTarget::NavBack => Some("后退 (Alt+←)".to_string()),
            HitTarget::NavForward => Some("前进 (Alt+→)".to_string()),
            HitTarget::NavUp => Some("上一级 (Alt+↑)".to_string()),
            HitTarget::NavRefresh => Some("刷新 (F5)".to_string()),
            HitTarget::CopyAddressPath => Some("复制当前目录路径".to_string()),
            HitTarget::CopyStatusPath => {
                let active = ctx.state.current_tab().active();
                Some(active.primary_selected.clone().unwrap_or_else(|| active.current_path.clone()))
            }
            HitTarget::CmdNewFolder => Some("新建文件夹".to_string()),
            HitTarget::CmdCut => Some("剪切 (Ctrl+X)".to_string()),
            HitTarget::CmdCopy => Some("复制 (Ctrl+C)".to_string()),
            HitTarget::CmdPaste => Some("粘贴 (Ctrl+V)".to_string()),
            HitTarget::CmdRename => Some("重命名 (F2)".to_string()),
            HitTarget::CmdZip => Some("压缩为 ZIP".to_string()),
            HitTarget::CmdDelete => Some("移至回收站 (Delete)".to_string()),
            HitTarget::CmdSelectAll => Some("全选 (Ctrl+A)".to_string()),
            HitTarget::CmdInvertSel => Some("反向选择".to_string()),
            HitTarget::CmdClearSel => Some("取消选择".to_string()),
            HitTarget::BtnSortMenu => Some("排序与分组".to_string()),
            HitTarget::BtnViewMenu => Some("查看样式与显示项".to_string()),
            HitTarget::BtnToggleDual => Some("切换 MT 双栏模式".to_string()),
            HitTarget::BtnTogglePreview => Some("切换右侧预览窗格".to_string()),
            HitTarget::BtnMoreMenu => Some("更多选项（撤销、网络驱动器、属性、选项）".to_string()),
            HitTarget::FileNameZone { pane, idx } | HitTarget::FileRow { pane, idx } => {
                let row = ctx.state.current_tab().pane(pane).entries.get(idx)?;
                if row.name.chars().count() > 24 {
                    Some(row.name.clone())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn send_navigate(ctx: &mut AppContext, pane: PaneId, path: String, select_file: Option<String>) {
        let tab_id = ctx.state.current_tab().id;
        let req_gen = ctx.state.next_req_gen;
        ctx.state.next_req_gen += 1;
        let prev_len = ctx.state.current_tab().pane(pane).current_path.len();
        let next_len = path.len();
        let dir: i8 = if next_len >= prev_len { 1 } else { -1 };
        let is_this_pc = path.eq_ignore_ascii_case("shell:ThisPc");
        ctx.state.trigger_nav_anim(dir, is_this_pc);
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        let p = ctx.state.current_tab_mut().pane_mut(pane);
        p.active_request_id = req_gen;
        p.loading = true;
        ctx.engine.send(WorkerCmd::Navigate {
            tab_id,
            req_gen,
            pane,
            path,
            select_file,
        });
    }

    fn send_search(ctx: &mut AppContext, pane: PaneId, query: String, within_dir: Option<PathBuf>) {
        let tab_id = ctx.state.current_tab().id;
        let req_gen = ctx.state.next_req_gen;
        ctx.state.next_req_gen += 1;
        let p = ctx.state.current_tab_mut().pane_mut(pane);
        p.active_request_id = req_gen;
        p.loading = true;
        ctx.engine.send(WorkerCmd::Search {
            tab_id,
            req_gen,
            pane,
            query,
            within_dir,
        });
    }

    fn sync_preview_for_active_tab(ctx: &mut AppContext) {
        ctx.state.preview_gen = ctx.state.preview_gen.wrapping_add(1);
        ctx.state.preview = PreviewContentUi::Empty;
        ctx.state.preview_pdf_page = 0;
        ctx.state.reset_preview_view();
        let active = ctx.state.current_tab().active();
        if active.current_path != "shell:ThisPc"
            && let Some(sel) = active.primary_selected.clone()
        {
            let req_gen = ctx.state.preview_gen;
            ctx.state.preview = PreviewContentUi::Loading;
            ctx.engine.send(WorkerCmd::PreviewFile {
                req_gen,
                path: PathBuf::from(sel),
                max_edge: 480,
                pdf_page: 0,
            });
        }
    }

    fn on_navigated(ctx: &mut AppContext) {
        ctx.state.breadcrumb_scroll_x = f32::INFINITY;
        ctx.state.search_input.set_all("", false);
        ctx.state.preview_gen = ctx.state.preview_gen.wrapping_add(1);
        ctx.state.preview = PreviewContentUi::Empty;
        ctx.state.active_popup = ActivePopup::None;
    }

    fn trigger_preview_for_primary(ctx: &mut AppContext) {
        ctx.state.preview_gen = ctx.state.preview_gen.wrapping_add(1);
        if let Some(sel) = ctx.state.current_tab().active().primary_selected.clone() {
            let req_gen = ctx.state.preview_gen;
            ctx.state.preview = PreviewContentUi::Loading;
            ctx.state.preview_pdf_page = 0;
            ctx.state.reset_preview_view();
            ctx.engine.send(WorkerCmd::PreviewFile {
                req_gen,
                path: PathBuf::from(sel),
                max_edge: 480,
                pdf_page: 0,
            });
        } else {
            ctx.state.preview = PreviewContentUi::Empty;
        }
    }

    /// Queries Windows `SPI_GETCLIENTAREAANIMATION` and `SPI_GETHIGHCONTRAST` (plus `LUMA_REDUCE_MOTION=1`).
    /// When animations are disabled or High Contrast is active, all animations snap instantaneously with zero ghosting.
    fn query_os_reduce_motion() -> bool {
        if std::env::var("LUMA_REDUCE_MOTION").ok().as_deref() == Some("1") {
            return true;
        }
        use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };
        unsafe {
            let mut anim_on: i32 = 1;
            if SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut anim_on as *mut i32).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
                && anim_on == 0
            {
                return true;
            }
            let mut hc = HIGHCONTRASTW {
                cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            if SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some((&mut hc as *mut HIGHCONTRASTW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
                && (hc.dwFlags.0 & HCF_HIGHCONTRASTON.0) != 0
            {
                return true;
            }
        }
        false
    }

    fn sync_os_reduce_motion(ctx: Option<&mut AppContext>) {
        let reduced = query_os_reduce_motion();
        shell_core::anim::set_os_reduce_motion(reduced);
        if reduced && let Some(c) = ctx {
            c.state.snap_all_ui_anims();
        }
    }

    fn motion_timer_ms(ml: crate::state::MotionLevel) -> Option<u32> {
        let eff = shell_core::anim::effective_motion_level().min(ml as u8);
        let b = shell_core::anim::MotionBudget::for_level(eff);
        if b.frame_interval_ms == 0 {
            None
        } else {
            Some(b.frame_interval_ms.max(8))
        }
    }

    fn kick_motion_timer(hwnd: HWND, ml: crate::state::MotionLevel) {
        if let Some(ms) = motion_timer_ms(ml) {
            unsafe {
                let _ = SetTimer(Some(hwnd), TIMER_SMOOTH_SCROLL, ms, None);
            }
        }
    }

    fn hint_for_hit_target(target: &HitTarget) -> &'static str {
        match target {
            HitTarget::NavBack => "后退到上一个目录 (Alt+Left)",
            HitTarget::NavForward => "前进到下一个目录 (Alt+Right)",
            HitTarget::NavUp => "返回上一级目录 (Alt+Up)",
            HitTarget::NavRefresh => "刷新当前目录 (F5)",
            HitTarget::ToggleNavPane => "切换左侧导航窗格",
            HitTarget::BtnTogglePreview => "切换右侧预览窗格 (Alt+P)",
            HitTarget::SearchBox => "按文件名快速搜索（支持按需 MFT 索引与目录实时遍历）",
            HitTarget::CopyStatusPath => "点击复制当前路径到剪贴板",
            _ => "",
        }
    }

    thread_local! {
        static TRANSFER_WIN_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
        static TRANSFER_WIN_DATA: std::cell::RefCell<Option<BatchProgressUi>> = const { std::cell::RefCell::new(None) };
        static TRANSFER_WIN_HOVER_BTN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
        static TRANSFER_WIN_PRESS_BTN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
        static TRANSFER_WIN_FOCUS_BTN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    }

    fn format_eta_cn(secs: u64) -> String {
        if secs < 60 {
            format!("剩余 {secs} 秒")
        } else if secs < 3600 {
            format!("剩余 {} 分 {} 秒", secs / 60, secs % 60)
        } else {
            format!("剩余 {} 小时 {} 分", secs / 3600, (secs % 3600) / 60)
        }
    }

    /// P1 Fallback: syncs progress to Windows Taskbar (`ITaskbarList3`) when Dock is hidden.
    fn update_taskbar_progress_fallback(hwnd: HWND, bp: &BatchProgressUi) {
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::{
            ITaskbarList3, TaskbarList, TBPF_ERROR, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED,
        };
        unsafe {
            if let Ok(tb) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
                let _ = tb.HrInit();
                if bp.finished {
                    let st = if bp.failed_reason.is_some() { TBPF_ERROR } else { TBPF_NOPROGRESS };
                    let _ = tb.SetProgressState(hwnd, st);
                } else if bp.paused {
                    let _ = tb.SetProgressState(hwnd, TBPF_PAUSED);
                    if bp.total_bytes > 0 {
                        let _ = tb.SetProgressValue(hwnd, bp.bytes, bp.total_bytes);
                    }
                } else {
                    let _ = tb.SetProgressState(hwnd, TBPF_NORMAL);
                    if bp.total_bytes > 0 {
                        let _ = tb.SetProgressValue(hwnd, bp.bytes, bp.total_bytes);
                    } else if bp.total > 0 {
                        let _ = tb.SetProgressValue(hwnd, bp.done, bp.total);
                    }
                }
            }
        }
    }

    unsafe extern "system" fn transfer_progress_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{
            BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
            FillRect, LineTo, MoveToEx, Polygon, RoundRect, SelectObject, SetBkMode, SetTextColor,
            DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
            FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, PAINTSTRUCT,
            PS_SOLID, TRANSPARENT,
        };
        use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rc = windows::Win32::Foundation::RECT::default();
                unsafe { let _ = GetClientRect(hwnd, &mut rc); }
                let w = (rc.right - rc.left).max(1);
                let h = (rc.bottom - rc.top).max(1);

                let bp_opt = TRANSFER_WIN_DATA.with(|c| c.borrow().clone());
                unsafe {
                    let bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x001F_1916));
                    let _ = FillRect(hdc, &rc, bg);
                    let _ = DeleteObject(bg.into());

                    let _ = SetBkMode(hdc, TRANSPARENT);
                    let font_name: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
                    let hfont_bold = CreateFontW(
                        -16, 0, 0, 0, 700, 0, 0, 0,
                        FONT_CHARSET(1), FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
                        PCWSTR(font_name.as_ptr()),
                    );
                    let hfont_ui = CreateFontW(
                        -13, 0, 0, 0, 400, 0, 0, 0,
                        FONT_CHARSET(1), FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
                        PCWSTR(font_name.as_ptr()),
                    );
                    let hfont_sm = CreateFontW(
                        -11, 0, 0, 0, 400, 0, 0, 0,
                        FONT_CHARSET(1), FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
                        PCWSTR(font_name.as_ptr()),
                    );

                    if let Some(bp) = bp_opt {
                        let old_f = SelectObject(hdc, hfont_bold.into());
                        let title_col = if bp.failed_reason.is_some() {
                            windows::Win32::Foundation::COLORREF(0x0071_71F8)
                        } else if bp.paused {
                            windows::Win32::Foundation::COLORREF(0x0024_BFFB)
                        } else if bp.finished && !bp.cancelled {
                            windows::Win32::Foundation::COLORREF(0x007A_D638)
                        } else {
                            windows::Win32::Foundation::COLORREF(0x00FC_F6F0)
                        };
                        let _ = SetTextColor(hdc, title_col);
                        let mut r_title = windows::Win32::Foundation::RECT { left: 16, top: 10, right: w - 16, bottom: 32 };
                        let mut w_title: Vec<u16> = bp.title.encode_utf16().collect();
                        let _ = DrawTextW(hdc, &mut w_title, &mut r_title, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                        SelectObject(hdc, hfont_ui.into());
                        let _ = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00C2_B2A3));
                        let mut r_sub = windows::Win32::Foundation::RECT { left: 16, top: 34, right: w - 16, bottom: 52 };
                        let mut w_sub: Vec<u16> = bp.source_dest_label.encode_utf16().collect();
                        let _ = DrawTextW(hdc, &mut w_sub, &mut r_sub, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                        // Progress bar
                        let bar_l = 16;
                        let bar_t = 58;
                        let bar_r = w - 16;
                        let bar_b = 68;
                        let track_br = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x003A_3028));
                        let track_pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(0x004A_3F36));
                        let old_b = SelectObject(hdc, track_br.into());
                        let old_p = SelectObject(hdc, track_pen.into());
                        let _ = RoundRect(hdc, bar_l, bar_t, bar_r, bar_b, 6, 6);
                        let ratio = if bp.finished && bp.failed_reason.is_none() && !bp.cancelled {
                            1.0f64
                        } else if bp.total_bytes > 0 {
                            (bp.bytes as f64 / bp.total_bytes as f64).clamp(0.0, 1.0)
                        } else if bp.total > 0 {
                            (bp.done as f64 / bp.total as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let fill_w = ((bar_r - bar_l) as f64 * ratio).round() as i32;
                        if fill_w > 2 {
                            let fill_col = if bp.failed_reason.is_some() {
                                windows::Win32::Foundation::COLORREF(0x0055_55E0)
                            } else if bp.paused {
                                windows::Win32::Foundation::COLORREF(0x0024_BFFB)
                            } else if bp.finished && !bp.cancelled {
                                windows::Win32::Foundation::COLORREF(0x007A_D638)
                            } else {
                                windows::Win32::Foundation::COLORREF(0x00FF_A84F)
                            };
                            let fill_br = CreateSolidBrush(fill_col);
                            let fill_pen = CreatePen(PS_SOLID, 1, fill_col);
                            SelectObject(hdc, fill_br.into());
                            SelectObject(hdc, fill_pen.into());
                            let _ = RoundRect(hdc, bar_l, bar_t, (bar_l + fill_w).min(bar_r), bar_b, 6, 6);
                            let _ = DeleteObject(fill_br.into());
                            let _ = DeleteObject(fill_pen.into());
                        }
                        SelectObject(hdc, old_b);
                        SelectObject(hdc, old_p);
                        let _ = DeleteObject(track_br.into());
                        let _ = DeleteObject(track_pen.into());

                        // Metrics, non-fatal busy hint, or failure reason
                        let metrics = if let Some(ref err) = bp.failed_reason {
                            let _ = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x0071_71F8));
                            err.clone()
                        } else if let Some(ref hint) = bp.stall_hint {
                            let _ = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x0024_BFFB));
                            hint.clone()
                        } else {
                            let pct = (ratio * 100.0).round() as u32;
                            let bytes_s = if bp.total_bytes > 0 {
                                format!("{} / {}", format_bytes_adaptive(bp.bytes), format_bytes_adaptive(bp.total_bytes))
                            } else {
                                format_bytes_adaptive(bp.bytes)
                            };
                            let eta = if bp.paused {
                                " · 已暂停".to_string()
                            } else if !bp.finished {
                                match bp.eta_secs {
                                    Some(s) => format!(" · {}", format_eta_cn(s)),
                                    None => " · 剩余 —".to_string(),
                                }
                            } else {
                                String::new()
                            };
                            format!("{pct}% · {}/{} 项 · {bytes_s}{eta}", bp.done, bp.total.max(1))
                        };
                        let mut r_met = windows::Win32::Foundation::RECT { left: 16, top: 74, right: w - 16, bottom: 94 };
                        let mut w_met: Vec<u16> = metrics.encode_utf16().collect();
                        let _ = DrawTextW(hdc, &mut w_met, &mut r_met, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                        // r123 P1: 30-second rolling speed sparkline graph (60-120 samples) + avg/instant speed labels
                        let gl = 16;
                        let gt = 100;
                        let gr = w - 16;
                        let gb = h - 54;
                        if gb - gt >= 48 {
                            let g_bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x0017_1310));
                            let g_pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(0x003D_342D));
                            let ob = SelectObject(hdc, g_bg.into());
                            let op = SelectObject(hdc, g_pen.into());
                            let _ = RoundRect(hdc, gl, gt, gr, gb, 8, 8);

                            // Subtle mid horizontal grid line
                            let grid_pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(0x002B_241F));
                            SelectObject(hdc, grid_pen.into());
                            let mid_y = (gt + gb) / 2;
                            let _ = MoveToEx(hdc, gl + 4, mid_y, None);
                            let _ = LineTo(hdc, gr - 4, mid_y);
                            let _ = DeleteObject(grid_pen.into());

                            // Compute 3-sample smoothed peak to eliminate single-frame cache burst glitches
                            let peak_bps = if bp.speed_history.len() >= 3 {
                                bp.speed_history
                                    .windows(3)
                                    .map(|w| (w[0] / 3) + (w[1] / 3) + (w[2] / 3))
                                    .max()
                                    .unwrap_or(bp.avg_speed_bps)
                            } else {
                                bp.speed_history.iter().copied().max().unwrap_or(bp.speed_bps)
                            }
                            .max(bp.avg_speed_bps)
                            .max(1024 * 1024);

                            if bp.speed_history.len() >= 2 {
                                let n = bp.speed_history.len();
                                let plot_l = gl + 6;
                                let plot_r = gr - 6;
                                let plot_t = gt + 22;
                                let plot_b = gb - 6;
                                let plot_w = (plot_r - plot_l).max(1) as f64;
                                let plot_h = (plot_b - plot_t).max(1) as f64;

                                let mut poly: Vec<POINT> = Vec::with_capacity(n + 2);
                                poly.push(POINT { x: plot_l, y: plot_b });
                                for (i, &spd) in bp.speed_history.iter().enumerate() {
                                    let x = plot_l + ((i as f64 / (n - 1) as f64) * plot_w).round() as i32;
                                    let frac = (spd as f64 / peak_bps as f64).clamp(0.0, 1.0);
                                    let y = plot_b - (frac * plot_h).round() as i32;
                                    poly.push(POINT { x, y });
                                }
                                poly.push(POINT { x: plot_r, y: plot_b });

                                let area_br = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x003B_2B1D));
                                let area_pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(0x003B_2B1D));
                                SelectObject(hdc, area_br.into());
                                SelectObject(hdc, area_pen.into());
                                let _ = Polygon(hdc, &poly);
                                let _ = DeleteObject(area_br.into());
                                let _ = DeleteObject(area_pen.into());

                                let line_pen = CreatePen(PS_SOLID, 2, windows::Win32::Foundation::COLORREF(0x00FF_A84F));
                                SelectObject(hdc, line_pen.into());
                                let _ = MoveToEx(hdc, poly[1].x, poly[1].y, None);
                                for pt in &poly[2..=n] {
                                    let _ = LineTo(hdc, pt.x, pt.y);
                                }
                                let _ = DeleteObject(line_pen.into());
                            }

                            SelectObject(hdc, ob);
                            SelectObject(hdc, op);
                            let _ = DeleteObject(g_bg.into());
                            let _ = DeleteObject(g_pen.into());

                            SelectObject(hdc, hfont_sm.into());
                            let _ = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00E6_D8CB));
                            let spd_lbl = format!(
                                "瞬时 {}/s · 平均 {}/s",
                                format_bytes_adaptive(bp.speed_bps),
                                format_bytes_adaptive(bp.avg_speed_bps)
                            );
                            let mut r_sl = windows::Win32::Foundation::RECT { left: gl + 8, top: gt + 4, right: gr - 90, bottom: gt + 20 };
                            let mut w_sl: Vec<u16> = spd_lbl.encode_utf16().collect();
                            let _ = DrawTextW(hdc, &mut w_sl, &mut r_sl, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);

                            let _ = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x009B_8C7E));
                            let peak_lbl = format!("30s 峰值 {}/s", format_bytes_adaptive(peak_bps));
                            let mut r_pk = windows::Win32::Foundation::RECT { left: gr - 140, top: gt + 4, right: gr - 8, bottom: gt + 20 };
                            let mut w_pk: Vec<u16> = peak_lbl.encode_utf16().collect();
                            let _ = DrawTextW(hdc, &mut w_pk, &mut r_pk, DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX);
                        }

                        // Action buttons row (bottom-right):
                        // Running: [暂停/继续] [取消传输]
                        // Finished OK: [打开目标文件夹] [关闭]
                        // Failed/Cancelled: [关闭]
                        SelectObject(hdc, hfont_ui.into());
                        let hov_btn = TRANSFER_WIN_HOVER_BTN.with(|c| c.get());
                        let prs_btn = TRANSFER_WIN_PRESS_BTN.with(|c| c.get());
                        let foc_btn = TRANSFER_WIN_FOCUS_BTN.with(|c| c.get());
                        let draw_btn = |btn_id: u8, l: i32, t: i32, r: i32, b: i32, txt: &str| {
                            let is_h = hov_btn == btn_id;
                            let is_p = prs_btn == btn_id && is_h;
                            let is_f = foc_btn == btn_id;
                            let dy = if is_p { 1 } else { 0 };
                            let fill_c = if is_p {
                                0x0024_1E19
                            } else if is_h {
                                0x0048_3D34
                            } else {
                                0x0033_2B24
                            };
                            let border_c = if is_f { 0x00FA_A560 } else if is_h || is_p { 0x008A_7A6C } else { 0x0058_4D44 };
                            let border_w = if is_f { 2 } else { 1 };
                            let b_br = CreateSolidBrush(windows::Win32::Foundation::COLORREF(fill_c));
                            let b_pen = CreatePen(PS_SOLID, border_w, windows::Win32::Foundation::COLORREF(border_c));
                            let ob2 = SelectObject(hdc, b_br.into());
                            let op2 = SelectObject(hdc, b_pen.into());
                            let _ = RoundRect(hdc, l, t + dy, r, b + dy, 8, 8);
                            SelectObject(hdc, ob2);
                            SelectObject(hdc, op2);
                            let _ = DeleteObject(b_br.into());
                            let _ = DeleteObject(b_pen.into());
                            let _ = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00FC_F6F0));
                            let mut r_b = windows::Win32::Foundation::RECT { left: l, top: t + dy, right: r, bottom: b + dy };
                            let mut w_b: Vec<u16> = txt.encode_utf16().collect();
                            let _ = DrawTextW(hdc, &mut w_b, &mut r_b, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                        };

                        let btn_t = h - 42;
                        let btn_b = h - 14;
                        if !bp.finished {
                            draw_btn(1, w - 208, btn_t, w - 116, btn_b, if bp.paused { "继续" } else { "暂停" });
                            draw_btn(2, w - 108, btn_t, w - 16, btn_b, "取消传输");
                        } else {
                            if bp.failed_reason.is_none() && !bp.cancelled && bp.dest_dir.is_some() {
                                draw_btn(1, w - 236, btn_t, w - 116, btn_b, "打开目标文件夹");
                            }
                            draw_btn(2, w - 108, btn_t, w - 16, btn_b, "关闭");
                        }

                        SelectObject(hdc, old_f);
                    }
                    let _ = DeleteObject(hfont_bold.into());
                    let _ = DeleteObject(hfont_ui.into());
                    let _ = DeleteObject(hfont_sm.into());
                    let _ = EndPaint(hwnd, &ps);
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut rc = windows::Win32::Foundation::RECT::default();
                unsafe { let _ = GetClientRect(hwnd, &mut rc); }
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                let next_h = if y >= h - 42 && y <= h - 14 {
                    if x >= w - 108 && x <= w - 16 {
                        2u8
                    } else if x >= w - 236 && x <= w - 116 {
                        1u8
                    } else {
                        0u8
                    }
                } else {
                    0u8
                };
                let changed = TRANSFER_WIN_HOVER_BTN.with(|c| {
                    let prev = c.get();
                    c.set(next_h);
                    prev != next_h
                });
                if changed {
                    unsafe { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false); }
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let h_id = TRANSFER_WIN_HOVER_BTN.with(|c| c.get());
                TRANSFER_WIN_PRESS_BTN.with(|c| c.set(h_id));
                if h_id != 0 {
                    unsafe { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false); }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                TRANSFER_WIN_PRESS_BTN.with(|c| c.set(0));
                unsafe { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false); }
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut rc = windows::Win32::Foundation::RECT::default();
                unsafe { let _ = GetClientRect(hwnd, &mut rc); }
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                let bp_opt = TRANSFER_WIN_DATA.with(|c| c.borrow().clone());
                if y >= h - 42 && y <= h - 14
                    && let Some(bp) = bp_opt
                {
                    if !bp.finished {
                        if x >= w - 208 && x <= w - 116 {
                            APP.with(|cell| {
                                if let Some(ctx) = cell.borrow().as_ref() {
                                    ctx.engine.toggle_pause_transfer();
                                }
                            });
                        } else if x >= w - 108 && x <= w - 16 {
                            APP.with(|cell| {
                                if let Some(ctx) = cell.borrow().as_ref() {
                                    ctx.engine.cancel_active_transfer();
                                }
                            });
                        }
                    } else if x >= w - 236 && x <= w - 116 && bp.failed_reason.is_none() && !bp.cancelled {
                        if let Some(dest) = bp.dest_dir {
                            let mut navigated = false;
                            APP.with(|cell| {
                                if let Some(ctx) = cell.borrow_mut().as_mut()
                                    && !ctx.state.main_hidden_for_transfer
                                {
                                    let ap = ctx.state.current_tab().active_pane;
                                    send_navigate(ctx, ap, dest.to_string_lossy().into_owned(), None);
                                    unsafe {
                                        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(ctx.hwnd);
                                    }
                                    navigated = true;
                                }
                            });
                            if !navigated {
                                let _ = std::process::Command::new("explorer.exe").arg(&dest).spawn();
                            }
                            unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
                        }
                    } else if x >= w - 108 && x <= w - 16 {
                        unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
                        let destroy_main_hwnd = APP.with(|cell| {
                            cell.borrow()
                                .as_ref()
                                .filter(|ctx| ctx.state.main_hidden_for_transfer)
                                .map(|ctx| ctx.hwnd)
                        });
                        if let Some(mh) = destroy_main_hwnd {
                            unsafe { let _ = DestroyWindow(mh); }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB.0 {
                    TRANSFER_WIN_FOCUS_BTN.with(|c| {
                        let cur = c.get();
                        c.set(if cur == 1 { 2 } else { 1 });
                    });
                    unsafe { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false); }
                } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                    let foc = TRANSFER_WIN_FOCUS_BTN.with(|c| c.get());
                    let bp_opt = TRANSFER_WIN_DATA.with(|c| c.borrow().clone());
                    if let Some(bp) = bp_opt {
                        if !bp.finished {
                            if foc == 1 {
                                APP.with(|cell| { if let Some(ctx) = cell.borrow().as_ref() { ctx.engine.toggle_pause_transfer(); } });
                            } else if foc == 2 {
                                APP.with(|cell| { if let Some(ctx) = cell.borrow().as_ref() { ctx.engine.cancel_active_transfer(); } });
                            }
                        } else if foc == 2 {
                            unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == 901 {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), 901);
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    let destroy_main_hwnd = APP.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .filter(|ctx| ctx.state.main_hidden_for_transfer)
                            .map(|ctx| ctx.hwnd)
                    });
                    if let Some(mh) = destroy_main_hwnd {
                        unsafe { let _ = PostMessageW(Some(mh), WM_CLOSE, WPARAM(0), LPARAM(0)); }
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let is_fin = TRANSFER_WIN_DATA.with(|c| c.borrow().as_ref().is_some_and(|b| b.finished));
                if is_fin {
                    unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
                    let destroy_main_hwnd = APP.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .filter(|ctx| ctx.state.main_hidden_for_transfer)
                            .map(|ctx| ctx.hwnd)
                    });
                    if let Some(mh) = destroy_main_hwnd {
                        unsafe { let _ = DestroyWindow(mh); }
                    }
                } else {
                    unsafe { let _ = ShowWindow(hwnd, SW_MINIMIZE); }
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn sync_transfer_progress_window(bp: &BatchProgressUi) {
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
        use windows::Win32::Graphics::Gdi::InvalidateRect;
        use windows::Win32::UI::WindowsAndMessaging::{WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU};

        TRANSFER_WIN_DATA.with(|c| {
            *c.borrow_mut() = Some(bp.clone());
        });

        let mut raw = TRANSFER_WIN_HWND.with(|c| c.get());
        if !bp.show_window {
            if raw != 0 && bp.finished {
                unsafe { let _ = ShowWindow(HWND(raw as *mut std::ffi::c_void), SW_HIDE); }
            }
            return;
        }
        let mut just_created = false;
        if raw == 0 {
            let class_w: Vec<u16> = "LumaTransferProgressWindow\0".encode_utf16().collect();
            let title_w: Vec<u16> = "Luma Files — 文件传输进度\0".encode_utf16().collect();
            unsafe {
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(transfer_progress_wnd_proc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(class_w.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                if let Ok(hw) = CreateWindowExW(
                    WS_EX_TOPMOST,
                    PCWSTR(class_w.as_ptr()),
                    PCWSTR(title_w.as_ptr()),
                    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    460,
                    276,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                ) {
                    let dark: i32 = 1;
                    let _ = DwmSetWindowAttribute(
                        hw,
                        DWMWA_USE_IMMERSIVE_DARK_MODE,
                        (&dark as *const i32).cast(),
                        std::mem::size_of::<i32>() as u32,
                    );
                    raw = hw.0 as isize;
                    TRANSFER_WIN_HWND.with(|c| c.set(raw));
                    just_created = true;
                }
            }
        }
        if raw != 0 {
            let hw = HWND(raw as *mut std::ffi::c_void);
            unsafe {
                // r123 P0: Always elevate above main window with HWND_TOPMOST so it is NEVER buried!
                if just_created || !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hw).as_bool() {
                    let _ = SetWindowPos(
                        hw,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                }
                if bp.finished && bp.failed_reason.is_none() {
                    // r125 P1: Auto-close progress window 2.5s after clean completion
                    let _ = SetTimer(Some(hw), 901, 2500, None);
                } else {
                    let _ = KillTimer(Some(hw), 901);
                }
                let _ = InvalidateRect(Some(hw), None, false);
            }
        }
    }

    /// Ensures `state.active_tab_idx` is scrolled cleanly inside the visible tab strip range.
    fn ensure_active_tab_visible(ctx: &mut AppContext) {
        let (sl, _, sr, _) = ctx.renderer.tab_strip_rect;
        let strip_w = (sr - sl).max(120.0);
        let n = ctx.state.tabs.len().max(1);
        let gap = 6.0f32;
        let tw = ((strip_w - gap * (n.saturating_sub(1) as f32)) / n as f32).clamp(118.0, 168.0);
        let total_w = n as f32 * tw + (n.saturating_sub(1) as f32) * gap;
        let max_scroll = (total_w - strip_w).max(0.0);
        let mut sx = ctx.state.tab_scroll_x.clamp(0.0, max_scroll);
        let idx = ctx.state.active_tab_idx.min(n - 1);
        let tab_l = idx as f32 * (tw + gap);
        let tab_r = tab_l + tw;
        if tab_l < sx {
            sx = tab_l;
        } else if tab_r > sx + strip_w {
            sx = (tab_r - strip_w).clamp(0.0, max_scroll);
        }
        ctx.state.tab_scroll_x = sx.clamp(0.0, max_scroll);
    }

    fn start_copy_or_move(ctx: &mut AppContext, sources: Vec<PathBuf>, dest_dir: PathBuf, is_move: bool) {
        if sources.is_empty() {
            return;
        }
        let total = sources.len() as u64;
        ctx.state.batch_progress = Some(BatchProgressUi {
            title: if is_move {
                format!("正在移动 {total} 个项目…")
            } else {
                format!("正在复制 {total} 个项目…")
            },
            done: 0,
            total,
            bytes: 0,
            finished: false,
            can_undo: true,
            ..BatchProgressUi::default()
        });
        ctx.engine.send(WorkerCmd::CopyOrMove {
            sources,
            dest_dir,
            is_move,
            collision: Collision::KeepBoth,
        });
    }

    fn move_keyboard_selection(ctx: &mut AppContext, delta: isize, jump_end: Option<bool>, extend: bool) {
        let pane_id = ctx.state.current_tab().active_pane;
        let vis: Vec<(usize, String)> = {
            let pane = ctx.state.current_tab().pane(pane_id);
            ctx.state
                .visible_entries(pane)
                .into_iter()
                .map(|(oi, r)| (oi, r.full_path.to_string_lossy().into_owned()))
                .collect()
        };
        if vis.is_empty() {
            return;
        }
        let cur_pos = ctx
            .state
            .current_tab()
            .pane(pane_id)
            .primary_selected
            .as_ref()
            .and_then(|sel| vis.iter().position(|(_, p)| p == sel))
            .unwrap_or(0);
        let next_pos = match jump_end {
            Some(false) => 0,
            Some(true) => vis.len() - 1,
            None => (cur_pos as isize + delta).clamp(0, (vis.len() - 1) as isize) as usize,
        };
        let target_path = vis[next_pos].1.clone();
        let row_h = if ctx.state.compact_rows { 28.0 } else { 34.0 };
        let max_s = ctx.renderer.max_scroll_for(pane_id);
        let view_h = (ctx.height - 200.0).max(120.0);

        let p = ctx.state.current_tab_mut().pane_mut(pane_id);
        if extend {
            let anchor = p.selection_anchor.unwrap_or(cur_pos).min(vis.len() - 1);
            p.selection_anchor = Some(anchor);
            let lo = anchor.min(next_pos);
            let hi = anchor.max(next_pos);
            p.selected_paths.clear();
            for item in &vis[lo..=hi] {
                p.selected_paths.insert(item.1.clone());
            }
            p.primary_selected = Some(target_path);
        } else {
            p.selected_paths.clear();
            p.selected_paths.insert(target_path.clone());
            p.primary_selected = Some(target_path);
            p.selection_anchor = Some(next_pos);
        }
        let row_top = (next_pos as f32) * row_h;
        let row_bot = row_top + row_h;
        if row_top < p.scroll_y {
            p.scroll_y = row_top.clamp(0.0, max_s);
        } else if row_bot > p.scroll_y + view_h {
            p.scroll_y = (row_bot - view_h).clamp(0.0, max_s);
        }
        trigger_preview_for_primary(ctx);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => {
                if wparam.0 != 0 {
                    unsafe {
                        if IsZoomed(hwnd).as_bool() {
                            let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                            let pad = GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                            params.rgrc[0].left += pad;
                            params.rgrc[0].top += pad;
                            params.rgrc[0].right -= pad;
                            params.rgrc[0].bottom -= pad;
                        }
                    }
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_NCHITTEST => {
                let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetWindowRect(hwnd, &mut wr);
                }
                let maximized = unsafe { IsZoomed(hwnd).as_bool() };
                if !maximized {
                    let b = 6;
                    let on_l = sx < wr.left + b;
                    let on_r = sx >= wr.right - b;
                    let on_t = sy < wr.top + b;
                    let on_b = sy >= wr.bottom - b;
                    if on_t && on_l {
                        return LRESULT(HTTOPLEFT as isize);
                    }
                    if on_t && on_r {
                        return LRESULT(HTTOPRIGHT as isize);
                    }
                    if on_b && on_l {
                        return LRESULT(HTBOTTOMLEFT as isize);
                    }
                    if on_b && on_r {
                        return LRESULT(HTBOTTOMRIGHT as isize);
                    }
                    if on_l {
                        return LRESULT(HTLEFT as isize);
                    }
                    if on_r {
                        return LRESULT(HTRIGHT as isize);
                    }
                    if on_t {
                        return LRESULT(HTTOP as isize);
                    }
                    if on_b {
                        return LRESULT(HTBOTTOM as isize);
                    }
                }
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut pt);
                }
                if pt.y >= 0 && pt.y < 38 {
                    let hit_ctrl = APP.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .and_then(|ctx| ctx.renderer.hit_test(pt.x as f32, pt.y as f32))
                    });
                    if hit_ctrl.is_none() {
                        return LRESULT(HTCAPTION as isize);
                    }
                }
                LRESULT(HTCLIENT as isize)
            }
            WM_DEVICECHANGE => {
                crate::shell_ext::invalidate_live_context_menu_cache();
                // Non-blocking USB/external drive hot-plug & safe-retreat on unplug!
                if wparam.0 == DBT_DEVICEARRIVAL_ID || wparam.0 == DBT_DEVICEREMOVECOMPLETE_ID {
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            ctx.engine.send(WorkerCmd::InitPlaces);
                            if wparam.0 == DBT_DEVICEREMOVECOMPLETE_ID {
                                for pane_id in [PaneId::Left, PaneId::Right] {
                                    let cur = ctx.state.current_tab().pane(pane_id).current_path.clone();
                                    if !cur.starts_with("shell:") && !PathBuf::from(&cur).exists() {
                                        ctx.state.current_tab_mut().pane_mut(pane_id).navigate_to("shell:ThisPc".to_string());
                                        send_navigate(ctx, pane_id, "shell:ThisPc".to_string(), None);
                                        set_toast(ctx, "外部设备已移除，已安全返回「此电脑」");
                                    }
                                }
                            } else {
                                set_toast(ctx, "检测到新存储设备，已刷新驱动器列表");
                            }
                        }
                    });
                    repaint(hwnd);
                }
                LRESULT(1)
            }
            WM_SIZE => {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        ctx.width = w.max(1) as f32;
                        ctx.height = h.max(1) as f32;
                        ctx.state.is_maximized = zoomed;
                        ctx.renderer.resize(w, h);
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ime_pt = None;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        ctx.renderer.render(&ctx.state, ctx.width, ctx.height);
                        if ctx.renderer.has_active_thumb_fade {
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        if ctx.state.input_focus != InputFocus::None {
                            ime_pt = Some(ctx.renderer.active_caret_pos);
                        }
                    }
                });
                if let Some((ix, iy)) = ime_pt {
                    update_ime_position(hwnd, ix, iy);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_STARTCOMPOSITION_ID | WM_IME_COMPOSITION_ID => {
                let ime_pt = APP.with(|cell| {
                    cell.borrow().as_ref().map(|ctx| ctx.renderer.active_caret_pos)
                });
                if let Some((ix, iy)) = ime_pt {
                    update_ime_position(hwnd, ix, iy);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MBUTTONDOWN_ID => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        if let Some(HitTarget::Tab(i) | HitTarget::CloseTab(i)) = ctx.renderer.hit_test(x, y) {
                            ctx.state.close_tab(i);
                            ctx.state.breadcrumb_scroll_x = f32::INFINITY;
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_APP_CTX_EXTS_READY => {
                let msg_session = wparam.0 as u64;
                let mut changed = false;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut()
                        && ctx.state.ctx_menu_cfg.load_shell_extensions
                        && msg_session != 0
                        && msg_session == ctx.state.ctx_menu_session_id
                        && matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. })
                    {
                        ctx.state.ctx_menu_loading_exts = false;
                        if let Some(target) = ctx.state.ctx_menu_target_path.as_deref()
                            && let Some(fresh) = crate::shell_ext::get_cached_live_context_menu_items(target)
                        {
                            ctx.state.active_ext_verbs = fresh;
                        }
                        changed = true;
                    }
                });
                if changed {
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let tid = wparam.0;
                if tid == TIMER_OLE_DRAG_CAPSULE {
                    update_ole_drag_capsule_live();
                    return LRESULT(0);
                }
                if tid == TIMER_SMOOTH_SCROLL {
                    let mut still_active = false;
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            let ml = ctx.state.motion_level;
                            let tab = ctx.state.current_tab_mut();
                            let (nlv, left_scroll_act) = step_inertial_scroll(tab.left.scroll_y, tab.left.scroll_target_y, ml);
                            tab.left.scroll_y = nlv;
                            let (nrv, right_scroll_act) = step_inertial_scroll(tab.right.scroll_y, tab.right.scroll_target_y, ml);
                            tab.right.scroll_y = nrv;
                            if left_scroll_act || right_scroll_act {
                                still_active = true;
                            }
                            let (hx, hy) = ctx.state.hover_pos;
                            let over_sb_left = ctx.scrollbar_drag.as_ref().is_some_and(|(p, _, _)| *p == PaneId::Left)
                                || matches!(ctx.renderer.hit_test(hx, hy), Some(HitTarget::ScrollbarTrack { pane: PaneId::Left, .. }));
                            let over_sb_right = ctx.scrollbar_drag.as_ref().is_some_and(|(p, _, _)| *p == PaneId::Right)
                                || matches!(ctx.renderer.hit_test(hx, hy), Some(HitTarget::ScrollbarTrack { pane: PaneId::Right, .. }));
                            if !left_scroll_act && !over_sb_left && ctx.state.scrollbar_expand_left.target > 0.01 {
                                ctx.state.scrollbar_expand_left.animate_to(0.0, 140.0, false);
                                still_active = true;
                            }
                            if !right_scroll_act && !over_sb_right && ctx.state.scrollbar_expand_right.target > 0.01 {
                                ctx.state.scrollbar_expand_right.animate_to(0.0, 140.0, false);
                                still_active = true;
                            }
                            let (npv, pact) = step_inertial_scroll(
                                ctx.state.preview_scroll_y,
                                ctx.state.preview_scroll_target_y,
                                ml,
                            );
                            ctx.state.preview_scroll_y = npv;
                            if pact {
                                still_active = true;
                            }
                            let now_tick = Instant::now();
                            let dt = ctx
                                .last_anim_tick
                                .replace(now_tick)
                                .map(|prev| now_tick.duration_since(prev).as_secs_f32().clamp(0.004, 0.060))
                                .unwrap_or(0.016);
                            let ctx_act = ctx.state.ctx_menu_anim.step(dt);
                            let sub_act = ctx.state.submenu_anim.step(dt);
                            let hint_act = ctx.state.hint_anim.step(dt);
                            if ctx.state.closing_ctx_menu && !ctx_act {
                                ctx.state.closing_ctx_menu = false;
                                ctx.state.active_popup = ActivePopup::None;
                                sync_floating_ctx_menu(ctx);
                            } else if ctx_act || sub_act {
                                sync_floating_ctx_menu(ctx);
                                still_active = true;
                            }
                            if hint_act {
                                still_active = true;
                            }
                            if ctx.state.step_ui_anims(dt) || ctx.renderer.has_active_thumb_fade {
                                still_active = true;
                            }
                        }
                    });
                    if !still_active {
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow_mut().as_mut() {
                                ctx.last_anim_tick = None;
                            }
                        });
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_SMOOTH_SCROLL);
                        }
                    }
                    repaint(hwnd);
                    return LRESULT(0);
                }
                unsafe {
                    let _ = KillTimer(Some(hwnd), tid);
                }
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        match tid {
                            TIMER_SPACE_HOLD => {
                                if ctx.space_down_at.is_some()
                                    && ctx.state.active_popup != ActivePopup::QuickLookModal
                                {
                                    ctx.space_hold_triggered = true;
                                    ctx.state.quick_look_hold_mode = true;
                                    ctx.state.active_popup = ActivePopup::QuickLookModal;
                                    let (ql_ox, ql_oy) = ctx.renderer.primary_icon_center.unwrap_or((ctx.width * 0.5, ctx.height * 0.5));
                                    ctx.state.trigger_modal_open(ql_ox, ql_oy);
                                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                }
                            }
                            TIMER_TOAST_CLEAR => {
                                ctx.state.toast_message = None;
                            }
                            TIMER_PROGRESS_CLEAR => {
                                if ctx.state.batch_progress.as_ref().is_some_and(|b| b.finished) {
                                    ctx.state.batch_progress = None;
                                }
                            }
                            _ => {}
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_XBUTTONDOWN => {
                let xbtn = ((wparam.0 >> 16) & 0xFFFF) as u16;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        let pane = ctx.state.current_tab().active_pane;
                        if xbtn == 1 {
                            if let Some(prev) = ctx.state.current_tab_mut().pane_mut(pane).go_back() {
                                send_navigate(ctx, pane, prev, None );
                            }
                        } else if xbtn == 2 {
                            if let Some(next) = ctx.state.current_tab_mut().pane_mut(pane).go_forward() {
                                send_navigate(ctx, pane, next, None );
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(1)
            }
            WM_LUMA_FILES_UPDATE => {
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        let events = ctx.engine.drain_events();
                        for ev in events {
                            match ev {
                                WorkerEvent::PlacesLoaded { places, drives } => {
                                    ctx.state.sidebar_places = places;
                                    ctx.state.sidebar_drives = drives;
                                }
                                WorkerEvent::PropertiesAclLoaded { path, acl_lines, owner_name, child_summary } => {
                                    if let Some(pm) = ctx.state.properties_modal.as_mut()
                                        && pm.path == path
                                    {
                                        pm.security_acl_lines = acl_lines;
                                        if let Some(ow) = owner_name {
                                            pm.owner_name = ow;
                                        }
                                        if child_summary.is_some() {
                                            pm.child_summary = child_summary;
                                        }
                                    }
                                }
                                WorkerEvent::PanePageAppended {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    path,
                                    mut entries,
                                    done,
                                } => {
                                    let target_tab_idx = if tab_id == 0 {
                                        Some(ctx.state.active_tab_idx)
                                    } else {
                                        ctx.state.tabs.iter().position(|t| t.id == tab_id)
                                    };
                                    if let Some(ti) = target_tab_idx {
                                        let p_ok = {
                                            let p = ctx.state.tabs[ti].pane(pane);
                                            (req_gen == 0 || p.active_request_id == req_gen)
                                                && normalize_path_key(&p.current_path) == normalize_path_key(&path)
                                        };
                                        if p_ok {
                                            for row in &mut entries {
                                                let key = normalize_path_key(&row.full_path.to_string_lossy());
                                                row.tag = ctx.state.tags.get(&key).copied();
                                            }
                                            ctx.state.tabs[ti].pane_mut(pane).entries.extend(entries);
                                            if done {
                                                let mut merged = std::mem::take(&mut ctx.state.tabs[ti].pane_mut(pane).entries);
                                                ctx.state.sort_rows(&mut merged);
                                                ctx.state.tabs[ti].pane_mut(pane).entries = merged;
                                            }
                                        }
                                    }
                                }
                                WorkerEvent::PaneLoaded {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    path,
                                    mut entries,
                                    select_file,
                                    error,
                                } => {
                                    let target_tab_idx = if tab_id == 0 {
                                        Some(ctx.state.active_tab_idx)
                                    } else {
                                        ctx.state.tabs.iter().position(|t| t.id == tab_id)
                                    };
                                    let Some(ti) = target_tab_idx else {
                                        continue;
                                    };
                                    let expected_gen = ctx.state.tabs[ti].pane(pane).active_request_id;
                                    if req_gen != 0 && expected_gen != req_gen {
                                        continue;
                                    }
                                    if req_gen == 0
                                        && normalize_path_key(&ctx.state.tabs[ti].pane(pane).current_path) != normalize_path_key(&path)
                                    {
                                        continue;
                                    }
                                    let is_active_tab = ti == ctx.state.active_tab_idx;
                                    for row in &mut entries {
                                        let key = normalize_path_key(&row.full_path.to_string_lossy());
                                        row.tag = ctx.state.tags.get(&key).copied();
                                    }
                                    if path != "shell:ThisPc" {
                                        ctx.state.sort_rows(&mut entries);
                                    }
                                    let compact_rows = ctx.state.compact_rows;
                                    let mut trigger_auto_rename = false;
                                    let saved_override = ctx.state.folder_view_overrides.get(&normalize_path_key(&path)).copied();
                                    let mut preview_to_req: Option<String> = None;
                                    let (dir_changed, auto_view, need_clear_preview) = {
                                        let p = ctx.state.tabs[ti].pane_mut(pane);
                                        let dir_changed = normalize_path_key(&p.current_path) != normalize_path_key(&path);
                                        p.current_path = path;
                                        p.entries = entries;
                                        p.loading = false;
                                        p.error_message = error;
                                        let detected_tpl = detect_folder_template(&p.current_path, &p.entries);
                                        p.active_template = detected_tpl;
                                        if detected_tpl == FolderTemplate::Downloads {
                                            p.entries.sort_by(|a, b| b.modified_epoch.cmp(&a.modified_epoch));
                                        }
                                        let mut auto_view: Option<ViewStyle> = None;
                                        if dir_changed {
                                            p.scroll_y = 0.0;
                                            p.selected_paths.clear();
                                            p.primary_selected = None;
                                            p.selection_anchor = None;
                                            if let Some(saved) = saved_override {
                                                auto_view = Some(saved);
                                            } else if p.current_path != "shell:ThisPc" {
                                                auto_view = Some(detected_tpl.default_view_style());
                                            }
                                        } else {
                                            let valid_set: std::collections::HashSet<String> = p
                                                .entries
                                                .iter()
                                                .map(|e| e.full_path.to_string_lossy().into_owned())
                                                .collect();
                                            p.selected_paths.retain(|sp| valid_set.contains(sp));
                                            if let Some(ref ps) = p.primary_selected
                                                && !valid_set.contains(ps)
                                            {
                                                p.primary_selected = p.selected_paths.iter().next().cloned();
                                            }
                                        }
                                        let mut need_clear_preview = p.primary_selected.is_none() && select_file.is_none();
                                        if let Some(sf) = select_file {
                                            let norm_sf = normalize_path_key(&sf);
                                            if let Some((pos, matched)) = p
                                                .entries
                                                .iter()
                                                .enumerate()
                                                .find(|(_, e)| normalize_path_key(&e.full_path.to_string_lossy()) == norm_sf)
                                            {
                                                let full = matched.full_path.to_string_lossy().into_owned();
                                                p.selected_paths.clear();
                                                p.selected_paths.insert(full.clone());
                                                p.primary_selected = Some(full.clone());
                                                p.selection_anchor = Some(pos);
                                                let row_h = if compact_rows { 28.0 } else { 34.0 };
                                                let target_y = (pos as f32) * row_h;
                                                if target_y < p.scroll_y || target_y > p.scroll_y + 280.0 {
                                                    p.scroll_y = (target_y - row_h * 2.0).max(0.0);
                                                }
                                                preview_to_req = Some(full);
                                                need_clear_preview = false;
                                                trigger_auto_rename = true;
                                            }
                                        }
                                        (dir_changed, auto_view, need_clear_preview)
                                    };
                                    if is_active_tab {
                                        if let Some(full) = preview_to_req {
                                            ctx.state.preview_gen = ctx.state.preview_gen.wrapping_add(1);
                                            let pg = ctx.state.preview_gen;
                                            ctx.engine.send(WorkerCmd::PreviewFile {
                                                req_gen: pg,
                                                path: PathBuf::from(full),
                                                max_edge: 480,
                                                pdf_page: 0,
                                            });
                                        }
                                        if let Some(av) = auto_view {
                                            ctx.state.view_style = av;
                                        }
                                        if dir_changed {
                                            ctx.state.breadcrumb_scroll_x = f32::INFINITY;
                                        }
                                        if trigger_auto_rename && ctx.state.pending_auto_rename {
                                            ctx.state.pending_auto_rename = false;
                                            start_inline_rename(ctx);
                                        }
                                        if need_clear_preview {
                                            ctx.state.preview_gen = ctx.state.preview_gen.wrapping_add(1);
                                            ctx.state.preview = PreviewContentUi::Empty;
                                        }
                                    }
                                }
                                WorkerEvent::SearchResults {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    mut entries,
                                    warming_hint,
                                } => {
                                    let target_tab_idx = if tab_id == 0 {
                                        Some(ctx.state.active_tab_idx)
                                    } else {
                                        ctx.state.tabs.iter().position(|t| t.id == tab_id)
                                    };
                                    let Some(ti) = target_tab_idx else {
                                        continue;
                                    };
                                    if req_gen != 0 && ctx.state.tabs[ti].pane(pane).active_request_id != req_gen {
                                        continue;
                                    }
                                    for row in &mut entries {
                                        let key = normalize_path_key(&row.full_path.to_string_lossy());
                                        row.tag = ctx.state.tags.get(&key).copied();
                                    }
                                    ctx.state.indexing_warming_hint = warming_hint;
                                    {
                                        let p = ctx.state.tabs[ti].pane_mut(pane);
                                        p.entries = entries;
                                        p.loading = false;
                                        p.scroll_y = 0.0;
                                    }
                                    let _ = prune_selection_to_visible(ctx, ti, pane);
                                    if ti == ctx.state.active_tab_idx && pane == ctx.state.current_tab().active_pane {
                                        sync_preview_for_active_tab(ctx);
                                    }
                                }
                                WorkerEvent::OpenWithReady(modal) => {
                                    ctx.state.open_with = Some(modal);
                                    ctx.state.active_popup = ActivePopup::OpenWithModal;
                                }
                                WorkerEvent::OpenWithStale => {
                                    if let Some(m) = ctx.state.open_with.as_mut() {
                                        m.stale_token = true;
                                    }
                                }
                                WorkerEvent::LocalExeFeedback(msg) => {
                                    if let Some(m) = ctx.state.open_with.as_mut() {
                                        m.local_exe_status = Some(msg);
                                    }
                                }
                                WorkerEvent::PreviewReady { req_gen, preview } => {
                                    if req_gen == ctx.state.preview_gen {
                                        ctx.state.preview = preview;
                                    }
                                }
                                WorkerEvent::BatchProgress(bp) => {
                                    let done_flag = bp.finished;
                                    let had_err = bp.failed_reason.is_some();
                                    sync_transfer_progress_window(&bp);
                                    update_taskbar_progress_fallback(ctx.hwnd, &bp);
                                    if bp.finished && bp.can_undo {
                                        ctx.state.last_undo_label = Some(bp.title.clone());
                                    }
                                    ctx.state.batch_progress = Some(bp);
                                    if done_flag {
                                        if ctx.state.main_hidden_for_transfer && !had_err {
                                            // r123 P1: Post WM_CLOSE asynchronously instead of calling DestroyWindow
                                            // synchronously inside APP.borrow_mut() (fixes RefCell re-entrancy 0xC0000409!).
                                            unsafe {
                                                let _ = PostMessageW(Some(ctx.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                                            }
                                        } else {
                                            unsafe {
                                                let _ = SetTimer(Some(ctx.hwnd), TIMER_PROGRESS_CLEAR, 3000, None);
                                            }
                                        }
                                    }
                                }
                                WorkerEvent::Toast(t) => {
                                    set_toast(ctx, t);
                                }
                                WorkerEvent::RefreshPane(pane) => {
                                    let path = ctx.state.current_tab().pane(pane).current_path.clone();
                                    send_navigate(ctx, pane, path, None);
                                }
                                WorkerEvent::UndoSummary(summary) => {
                                    ctx.state.last_undo_label = summary;
                                }
                                WorkerEvent::CrossVolumeBackupsLoaded(list) => {
                                    ctx.state.cross_vol_backups = list;
                                }
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut pt);
                }
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        // 1. Modals capture and consume ALL wheel events (zero bleed-through!)
                        if matches!(ctx.state.active_popup, ActivePopup::QuickLookModal) {
                            let max_q = ctx.renderer.quick_look_max_scroll;
                            if max_q > 0.0 {
                                ctx.state.quick_look_scroll_y =
                                    (ctx.state.quick_look_scroll_y - delta * 0.5).clamp(0.0, max_q);
                            }
                            return;
                        }
                        if matches!(ctx.state.active_popup, ActivePopup::SettingsModal) {
                            let max_st = ctx.renderer.settings_max_scroll;
                            if max_st > 0.0 {
                                ctx.state.settings_scroll_y =
                                    (ctx.state.settings_scroll_y - delta * 0.5).clamp(0.0, max_st);
                            }
                            return;
                        }
                        if matches!(
                            ctx.state.active_popup,
                            ActivePopup::PropertiesModal
                                | ActivePopup::OpenWithModal
                                | ActivePopup::CrossVolumeBackupsModal
                                | ActivePopup::ConflictModal
                        ) {
                            return;
                        }
                        // 2. Any other open modal/popup consumes wheel events
                        if !matches!(ctx.state.active_popup, ActivePopup::None) {
                            return;
                        }
                        let fx = pt.x as f32;
                        let fy = pt.y as f32;
                        // 2b. Tab Bar horizontal wheel scroll when tabs overflow titlebar width
                        let (tl, tt, tr, tb) = ctx.renderer.tab_strip_rect;
                        if fx >= tl && fx <= tr && fy >= tt && fy <= tb {
                            let max_tx = ctx.renderer.tab_max_scroll_x;
                            if max_tx > 0.0 {
                                let cur = ctx.state.tab_scroll_x.clamp(0.0, max_tx);
                                ctx.state.tab_scroll_x = (cur - delta * 0.65).clamp(0.0, max_tx);
                            } else {
                                ctx.state.tab_scroll_x = 0.0;
                            }
                            return;
                        }
                        // 3. Left Navigation Sidebar independent vertical scroll (Windows Explorer hover-scroll)
                        if ctx.state.show_nav_pane {
                            let (sl, st_y, sr, sb) = ctx.renderer.sidebar_rect;
                            if fx >= sl && fx <= sr && fy >= st_y && fy <= sb {
                                let max_sb = ctx.renderer.sidebar_max_scroll;
                                if max_sb <= 0.0 {
                                    ctx.state.sidebar_scroll_y = 0.0;
                                } else {
                                    ctx.state.sidebar_scroll_y =
                                        (ctx.state.sidebar_scroll_y - delta * 0.45).clamp(0.0, max_sb);
                                }
                                return;
                            }
                        }
                        // 4. Right Preview Pane captures wheel events to scroll preview content
                        if ctx.state.preview_open {
                            let (pl, pt_y, pr, pb) = ctx.renderer.preview_pane_rect;
                            if fx >= pl && fx <= pr && fy >= pt_y && fy <= pb {
                                let max_p = ctx.renderer.preview_max_scroll;
                                if max_p > 0.0 {
                                    let base = if ctx.state.motion_level == MotionLevel::Off {
                                        ctx.state.preview_scroll_y
                                    } else {
                                        ctx.state.preview_scroll_target_y
                                    };
                                    let next_t = (base - delta * 0.55).clamp(0.0, max_p);
                                    ctx.state.preview_scroll_target_y = next_t;
                                    if ctx.state.motion_level == MotionLevel::Off {
                                        ctx.state.preview_scroll_y = next_t;
                                    } else {
                                        kick_motion_timer(hwnd, ctx.state.motion_level);
                                    }
                                }
                                return;
                            }
                        }
                        // 5. Breadcrumb bar horizontal scroll
                        if pt.y >= 40 && pt.y <= 78 && !ctx.state.editing_address() {
                            let max_bc = ctx.renderer.breadcrumb_max_scroll;
                            let cur = ctx.state.breadcrumb_scroll_x.clamp(0.0, max_bc);
                            ctx.state.breadcrumb_scroll_x = (cur - delta * 0.7).clamp(0.0, max_bc);
                            return;
                        }
                        // 5b. Ctrl + MouseWheel: smoothly cycle Windows icon/list view style!
                        if (wparam.0 & 0x0008) != 0 {
                            let zoom_in = delta > 0.0;
                            let next_style = ctx.state.view_style.step_zoom(zoom_in);
                            if next_style != ctx.state.view_style {
                                let old_vs = ctx.state.view_style;
                                ctx.state.view_style = next_style;
                                ctx.state.trigger_view_anim(old_vs);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                                let key = normalize_path_key(&ctx.state.current_tab().active().current_path);
                                ctx.state.folder_view_overrides.insert(key.clone(), next_style);
                                crate::config::update_folder_view_atomic(&key, next_style);
                                set_toast(ctx, format!("视图已切换为：{}", next_style.label()));
                            }
                            return;
                        }
                        // 6. Hovered file list pane (Left or Right in dual-pane mode), falling back to active pane
                        let target_pane = if ctx.state.current_tab().dual_pane {
                            let (rl, rt_y, rr, rb) = ctx.renderer.right_pane_rect;
                            let (ll, lt_y, lr, lb) = ctx.renderer.left_pane_rect;
                            if fx >= rl && fx <= rr && fy >= rt_y && fy <= rb {
                                PaneId::Right
                            } else if fx >= ll && fx <= lr && fy >= lt_y && fy <= lb {
                                PaneId::Left
                            } else {
                                ctx.state.current_tab().active_pane
                            }
                        } else {
                            PaneId::Left
                        };
                        let max_s = ctx.renderer.max_scroll_for(target_pane);
                        let ml = ctx.state.motion_level;
                        let p = ctx.state.current_tab_mut().pane_mut(target_pane);
                        if max_s <= 0.0 {
                            p.scroll_y = 0.0;
                            p.scroll_target_y = 0.0;
                        } else {
                            let eff_ml = shell_core::anim::effective_motion_level().min(ml as u8);
                            let base = if eff_ml == 0 {
                                p.scroll_y
                            } else {
                                p.scroll_target_y
                            };
                            let raw_next = base - delta * 0.55;
                            let next_t = raw_next.clamp(0.0, max_s);
                            p.scroll_target_y = next_t;
                            let over_delta = if raw_next < 0.0 {
                                -raw_next
                            } else if raw_next > max_s {
                                max_s - raw_next
                            } else {
                                0.0
                            };
                            if eff_ml == 0 {
                                p.scroll_y = next_t;
                            } else {
                                if over_delta.abs() > 0.5 {
                                    if target_pane == PaneId::Left {
                                        ctx.state.overscroll_left.push_impulse(over_delta);
                                    } else {
                                        ctx.state.overscroll_right.push_impulse(over_delta);
                                    }
                                }
                                if target_pane == PaneId::Left {
                                    ctx.state.scrollbar_expand_left.animate_to(1.0, 140.0, false);
                                } else {
                                    ctx.state.scrollbar_expand_right.animate_to(1.0, 140.0, false);
                                }
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let use_sizewe = APP.with(|cell| {
                        cell.borrow().as_ref().is_some_and(|ctx| {
                            if ctx.col_resize_drag.is_some() {
                                return true;
                            }
                            let (hx, hy) = ctx.state.hover_pos;
                            matches!(ctx.renderer.hit_test(hx, hy), Some(HitTarget::ColDivider { .. }))
                        })
                    });
                    if use_sizewe {
                        unsafe {
                            if let Ok(cur) = LoadCursorW(None, IDC_SIZEWE) {
                                let _ = SetCursor(Some(cur));
                            }
                        }
                        return LRESULT(1);
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                // r132 P0 / r137 P1 #9: Clicking a non-foreground window activates it immediately BEFORE arming capture/buttons,
                // including synthetic PostMessage clicks via AttachThreadInput fallback when SetForegroundWindow is blocked.
                unsafe {
                    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
                    use windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow;
                    use windows::Win32::UI::WindowsAndMessaging::{
                        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
                    };
                    let fg = GetForegroundWindow();
                    if fg != hwnd && !SetForegroundWindow(hwnd).as_bool() {
                        let fg_tid = if !fg.0.is_null() {
                            GetWindowThreadProcessId(fg, None)
                        } else {
                            0
                        };
                        let cur_tid = GetCurrentThreadId();
                        let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                        let _ = BringWindowToTop(hwnd);
                        let _ = SetForegroundWindow(hwnd);
                        let _ = SetActiveWindow(hwnd);
                        if attached {
                            let _ = AttachThreadInput(cur_tid, fg_tid, false);
                        }
                    }
                }
                let mut need_capture = false;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        let pre_hit = ctx.renderer.hit_test(x, y);
                        ctx.state.pressed_pos = Some((x, y));
                        ctx.state.kb_focus_idx = None;
                        ctx.pressed_button = None;
                        ctx.pending_tab_click = None;
                        ctx.pending_row_click = None;
                        ctx.drag_start = None;
                        ctx.pending_collapse_click = None;
                        ctx.marquee_start = None;
                        ctx.scrollbar_drag = None;
                        ctx.col_resize_drag = None;
                        if let Some(ref btn_hit) = pre_hit
                            && is_deferred_button(btn_hit)
                        {
                            ctx.pressed_button = Some(btn_hit.clone());
                            need_capture = true;
                            return;
                        }
                        if let Some(HitTarget::ColDivider { col, start_w }) = pre_hit {
                            ctx.state.active_popup = ActivePopup::None;
                            ctx.col_resize_drag = Some((col, x, start_w));
                            unsafe {
                                SetCapture(hwnd);
                            }
                            return;
                        }
                        if let Some(HitTarget::ScrollbarTrack { pane, top, bottom }) = pre_hit {
                            ctx.scrollbar_drag = Some((pane, top, bottom));
                            let frac = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                            let max_s = ctx.renderer.max_scroll_for(pane);
                            let p = ctx.state.current_tab_mut().pane_mut(pane);
                            p.scroll_y = frac * max_s;
                            p.scroll_target_y = p.scroll_y;
                            return;
                        }
                        let was_addr_focused = ctx.state.editing_address();
                        let was_search_focused = ctx.state.search_focused();
                        let was_renaming = matches!(ctx.state.input_focus, InputFocus::InlineRename { .. });
                        ctx.input_text_drag = false;
                        ctx.preview_text_drag = false;
                        if !matches!(pre_hit, Some(HitTarget::PreviewTextArea)) {
                            ctx.state.preview_focused = false;
                        }
                        let mut handled_selected_row_drag = false;
                        // r139 P0 #10: Tab body uses press-to-arm, release-on-same-tab-to-activate, drag-off-to-cancel (while preserving tab reorder & tear-off).
                        if matches!(ctx.state.active_popup, ActivePopup::None)
                            && let Some(HitTarget::Tab(ti)) = pre_hit
                        {
                            ctx.tab_drag = Some((ti, x, y, false));
                            ctx.pending_tab_click = Some(ti);
                            handled_selected_row_drag = true;
                        } else if matches!(ctx.state.active_popup, ActivePopup::None)
                            && let Some(HitTarget::FileNameZone { pane, idx } | HitTarget::FileRow { pane, idx }) = pre_hit
                        {
                            let row_info = {
                                let p = ctx.state.current_tab().pane(pane);
                                ctx.state
                                    .visible_entries(p)
                                    .into_iter()
                                    .enumerate()
                                    .find(|(_, (oi, _))| *oi == idx)
                                    .map(|(vis_pos, (_, r))| {
                                        let full = r.full_path.to_string_lossy().into_owned();
                                        let already_sel = p.selected_paths.contains(&full);
                                        let sel_cnt = p.selected_paths.len();
                                        (vis_pos, full, already_sel, sel_cnt)
                                    })
                            };
                            if let Some((vis_pos, clicked_path, already_sel, sel_cnt)) = row_info {
                                let (preserve_drag, defer_collapse) =
                                    crate::should_defer_multiselect_collapse_and_drag(
                                        already_sel,
                                        sel_cnt,
                                        is_ctrl_down(),
                                        is_shift_down(),
                                    );
                                if preserve_drag {
                                    ctx.state.activate_pane(pane);
                                    ctx.state.clear_input_focus();
                                    ctx.state.active_popup = ActivePopup::None;
                                    let srcs = selected_path_list(ctx);
                                    if !srcs.is_empty() {
                                        ctx.drag_start = Some((x, y, pane, srcs));
                                    }
                                    if defer_collapse {
                                        ctx.pending_collapse_click = Some((pane, clicked_path, vis_pos));
                                    }
                                    handled_selected_row_drag = true;
                                } else {
                                    // r139 P0 #10: Unselected file row also uses press-to-arm, release-on-same-row-to-select, drag-off-to-cancel.
                                    ctx.pending_row_click = Some((pane, idx));
                                    if matches!(pre_hit, Some(HitTarget::FileNameZone { .. })) {
                                        ctx.drag_start = Some((x, y, pane, vec![PathBuf::from(clicked_path)]));
                                    } else if ctx.state.current_tab().pane(pane).current_path != "shell:ThisPc" {
                                        ctx.marquee_start = Some((pane, x, y));
                                    }
                                    handled_selected_row_drag = true;
                                }
                            }
                        }
                        if !handled_selected_row_drag {
                            handle_left_click(ctx, x, y);
                            match pre_hit {
                                Some(HitTarget::AddressBar) if was_addr_focused => {
                                    let rel = x - ctx.renderer.addr_text_left;
                                    let ci = ctx.renderer.hit_test_text_char(&ctx.state.address_input.text, rel);
                                    ctx.state.address_input.caret = ci;
                                    if !is_shift_down() {
                                        ctx.state.address_input.anchor = ci;
                                    }
                                    ctx.input_text_drag = true;
                                }
                                Some(HitTarget::SearchBox) if was_search_focused => {
                                    let rel = x - ctx.renderer.search_text_left;
                                    let ci = ctx.renderer.hit_test_text_char(&ctx.state.search_input.text, rel);
                                    ctx.state.search_input.caret = ci;
                                    if !is_shift_down() {
                                        ctx.state.search_input.anchor = ci;
                                    }
                                    ctx.input_text_drag = true;
                                }
                                Some(HitTarget::RenameInput) if was_renaming => {
                                    let rel = x - ctx.renderer.rename_text_left;
                                    let ci = ctx.renderer.hit_test_text_char(&ctx.state.rename_input.text, rel);
                                    ctx.state.rename_input.caret = ci;
                                    if !is_shift_down() {
                                        ctx.state.rename_input.anchor = ci;
                                    }
                                    ctx.input_text_drag = true;
                                }
                                Some(HitTarget::PreviewTextArea) => {
                                    ctx.state.preview_focused = true;
                                    if let Some(ci) = ctx.renderer.hit_test_preview_char(x, y, ctx.state.preview_scroll_y) {
                                        ctx.state.preview_sel_caret = Some(ci);
                                        if !is_shift_down() || ctx.state.preview_sel_anchor.is_none() {
                                            ctx.state.preview_sel_anchor = Some(ci);
                                        }
                                        ctx.preview_text_drag = true;
                                    }
                                }
                                Some(HitTarget::Tab(ti)) => {
                                    ctx.tab_drag = Some((ti, x, y, false));
                                }
                                Some(HitTarget::FileNameZone { pane, .. }) => {
                                    let srcs = selected_path_list(ctx);
                                    if !srcs.is_empty() {
                                        ctx.drag_start = Some((x, y, pane, srcs));
                                    }
                                }
                                Some(HitTarget::FileRow { pane, .. }) | Some(HitTarget::PaneBlank(pane)) => {
                                    ctx.marquee_start = Some((pane, x, y));
                                }
                                _ => {}
                            }
                        }
                        if ctx.drag_start.is_some()
                            || ctx.tab_drag.is_some()
                            || ctx.marquee_start.is_some()
                            || ctx.scrollbar_drag.is_some()
                            || ctx.input_text_drag
                            || ctx.preview_text_drag
                        {
                            unsafe {
                                SetCapture(hwnd);
                            }
                        }
                    }
                });
                if need_capture {
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
                repaint(hwnd);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut need_paint = false;
                let mut release_cap = false;
                let mut external_drag_sources: Option<(PaneId, Vec<PathBuf>)> = None;
                let lbtn_down = (wparam.0 & 0x0001) != 0;
                let mut client_rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut client_rc) };
                let cw = (client_rc.right - client_rc.left).max(0) as f32;
                let ch = (client_rc.bottom - client_rc.top).max(0) as f32;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        ctx.state.hover_pos = (x, y);
                        if lbtn_down {
                            if ctx.state.pressed_pos.is_some() {
                                ctx.state.pressed_pos = Some((x, y));
                            }
                        } else {
                            let _ = ctx.state.pressed_pos.take();
                            ctx.pressed_button = None;
                        }
                        let hkey = ctx.renderer.hover_key_at(x, y);
                        if ctx.state.set_active_hover_key(hkey) {
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        if !matches!(ctx.state.active_popup, ActivePopup::None)
                            || ctx.state.motion_level != MotionLevel::Off
                        {
                            need_paint = true;
                        }
                        if !lbtn_down {
                            if cancel_all_pointer_drags(ctx) {
                                need_paint = true;
                                release_cap = true;
                            }
                        }
                        if let ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: cur_sub } = ctx.state.active_popup {
                            if let Some(HitTarget::CtxAction(act)) = ctx.renderer.hit_test(x, y) {
                                let next_sub = match act {
                                    "sendto" => Some(FileCtxSubmenu::SendTo),
                                    "more_ext" => Some(FileCtxSubmenu::MoreExt),
                                    _ => None,
                                };
                                if next_sub.is_some() && next_sub != cur_sub {
                                    ctx.state.active_popup = ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: next_sub };
                                if next_sub.is_some() {
                                    ctx.state.submenu_anim.open_from(0.0, 48.0);
                                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                }
                                    need_paint = true;
                                }
                            }
                        }
                        if let ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, submenu: cur_sub } = ctx.state.active_popup {
                            if let Some(HitTarget::BlankAction(act)) = ctx.renderer.hit_test(x, y) {
                                let next_sub = match act {
                                    "view" => Some(BlankSubmenu::View),
                                    "sort" => Some(BlankSubmenu::Sort),
                                    "group_by" => Some(BlankSubmenu::GroupBy),
                                    "new_menu" => Some(BlankSubmenu::New),
                                    _ => None,
                                };
                                if next_sub.is_some() && next_sub != cur_sub {
                                    ctx.state.active_popup = ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, submenu: next_sub };
                                    need_paint = true;
                                }
                            }
                        }
                        if ctx.input_text_drag {
                            match ctx.state.input_focus {
                                InputFocus::AddressBar => {
                                    let rel = x - ctx.renderer.addr_text_left;
                                    ctx.state.address_input.caret =
                                        ctx.renderer.hit_test_text_char(&ctx.state.address_input.text, rel);
                                    need_paint = true;
                                }
                                InputFocus::SearchBox => {
                                    let rel = x - ctx.renderer.search_text_left;
                                    ctx.state.search_input.caret =
                                        ctx.renderer.hit_test_text_char(&ctx.state.search_input.text, rel);
                                    need_paint = true;
                                }
                                InputFocus::InlineRename { .. } => {
                                    let rel = x - ctx.renderer.rename_text_left;
                                    ctx.state.rename_input.caret =
                                        ctx.renderer.hit_test_text_char(&ctx.state.rename_input.text, rel);
                                    need_paint = true;
                                }
                                _ => {}
                            }
                        } else if ctx.preview_text_drag {
                            if let Some(ci) = ctx.renderer.hit_test_preview_char(x, y, ctx.state.preview_scroll_y) {
                                ctx.state.preview_sel_caret = Some(ci);
                                need_paint = true;
                            }
                        } else if let Some((mut tab_idx, mut start_x, start_y, _was_det)) = ctx.tab_drag {
                            let dx = x - start_x;
                            let dy = y - start_y;
                            let can_detach = ctx.state.tabs.len() > 1;
                            let detached = can_detach && (y < -18.0 || y > 58.0 || dy.abs() > 38.0);
                            if detached {
                                ctx.pending_tab_click = None;
                                ctx.state.drag_tab_idx = Some(tab_idx);
                                ctx.state.drag_tab_offset_x = 0.0;
                                let title = ctx.state.tabs.get(tab_idx)
                                    .map(|t| t.active().display_title())
                                    .unwrap_or_else(|| "标签页".to_string());
                                show_global_drag_capsule(&format!("拖出为独立窗口 → {title}"), false);
                            } else {
                                hide_global_drag_capsule();
                                if dx.abs() >= 6.0 || ctx.state.drag_tab_idx.is_some() {
                                    ctx.pending_tab_click = None;
                                    ctx.state.drag_tab_idx = Some(tab_idx);
                                    ctx.state.drag_tab_offset_x = dx;
                                    if let Some(&(cur_l, cur_w)) = ctx.renderer.tab_rects.get(tab_idx) {
                                        let cur_center = cur_l + cur_w * 0.5 + dx;
                                        if dx < 0.0 && tab_idx > 0
                                            && let Some(&(pl, pw)) = ctx.renderer.tab_rects.get(tab_idx - 1)
                                            && cur_center < pl + pw * 0.5
                                            && ctx.state.move_tab(tab_idx, tab_idx - 1)
                                        {
                                            tab_idx -= 1;
                                            start_x -= pw + 6.0;
                                            ctx.state.drag_tab_idx = Some(tab_idx);
                                            ctx.state.drag_tab_offset_x = x - start_x;
                                        } else if dx > 0.0 && tab_idx + 1 < ctx.state.tabs.len()
                                            && let Some(&(nl, nw)) = ctx.renderer.tab_rects.get(tab_idx + 1)
                                            && cur_center > nl + nw * 0.5
                                            && ctx.state.move_tab(tab_idx, tab_idx + 1)
                                        {
                                            tab_idx += 1;
                                            start_x += nw + 6.0;
                                            ctx.state.drag_tab_idx = Some(tab_idx);
                                            ctx.state.drag_tab_offset_x = x - start_x;
                                        }
                                    }
                                }
                            }
                            ctx.tab_drag = Some((tab_idx, start_x, start_y, detached));
                            need_paint = true;
                        } else if let Some((col, start_x, start_w)) = ctx.col_resize_drag {
                            ctx.state.col_widths.set_clamped(col, start_w + (x - start_x));
                            need_paint = true;
                        } else if let Some((pane, top, bottom)) = ctx.scrollbar_drag {
                            let frac = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                            let max_s = ctx.renderer.max_scroll_for(pane);
                            let p = ctx.state.current_tab_mut().pane_mut(pane);
                            p.scroll_y = frac * max_s;
                            p.scroll_target_y = p.scroll_y;
                            need_paint = true;
                        } else if let Some((pane, sx, sy)) = ctx.marquee_start {
                            if (x - sx).hypot(y - sy) >= 5.0 || ctx.state.marquee_box.is_some() {
                                ctx.pending_row_click = None;
                                ctx.state.marquee_box = Some((pane, sx, sy, x, y));
                                let hit_indices = ctx.renderer.rows_in_rect(pane, sx, sy, x, y);
                                let p = ctx.state.current_tab_mut().pane_mut(pane);
                                p.selected_paths.clear();
                                p.primary_selected = None;
                                for idx in hit_indices {
                                    if let Some(row) = p.entries.get(idx) {
                                        let full = row.full_path.to_string_lossy().into_owned();
                                        if p.primary_selected.is_none() {
                                            p.primary_selected = Some(full.clone());
                                        }
                                        p.selected_paths.insert(full);
                                    }
                                }
                                need_paint = true;
                            }
                        } else if let Some((sx, sy, src_pane, srcs)) = ctx.drag_start.clone() {
                            let dist = (x - sx).hypot(y - sy);
                            if dist >= 6.0 || ctx.state.drag_visual.is_some() {
                                ctx.pending_collapse_click = None;
                                ctx.pending_row_click = None;
                                if crate::should_trigger_external_ole_drag(true, lbtn_down, x, y, cw, ch) {
                                    external_drag_sources = Some((src_pane, srcs));
                                    let _ = cancel_all_pointer_drags(ctx);
                                    release_cap = true;
                                    need_paint = true;
                                } else {
                                    let (dest_path, dest_lbl) = resolve_drop_target(ctx, x, y, src_pane, &srcs);
                                    let is_copy = is_ctrl_down()
                                        || dest_path
                                            .as_ref()
                                            .zip(srcs.first())
                                            .map(|(d, s)| !same_drive(s, d))
                                            .unwrap_or(false);
                                    let cap_lbl = match &dest_lbl {
                                        Some(t) => format!("{} {} 项 → {t}", if is_copy { "复制" } else { "移动" }, srcs.len()),
                                        None => format!("{} {} 项", if is_copy { "复制" } else { "移动" }, srcs.len()),
                                    };
                                    show_global_drag_capsule(&cap_lbl, is_copy);
                                    let prev_dx = ctx.state.drag_visual.as_ref().map(|d| d.cur_x).unwrap_or(sx);
                                    ctx.state.drag_pendulum.apply_velocity((x - prev_dx) * 60.0);
                                    ctx.state.drag_visual = Some(DragVisualState {
                                        sources: srcs,
                                        source_pane: src_pane,
                                        cur_x: x,
                                        cur_y: y,
                                        is_copy,
                                        target_label: dest_lbl,
                                    });
                                    need_paint = true;
                                }
                            }
                        } else {
                            let next_tip = compute_tooltip_for_point(ctx, x, y).map(|t| (t, x, y));
                            let next_hint = next_tip
                                .as_ref()
                                .map(|(t, _, _)| t.clone())
                                .or_else(|| {
                                    ctx.renderer
                                        .hit_test(x, y)
                                        .map(|ht| hint_for_hit_target(&ht))
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string)
                                })
                                .unwrap_or_default();
                            if ctx.state.hint_text != next_hint {
                                ctx.state.hint_text = next_hint;
                                if !ctx.state.hint_text.is_empty() {
                                    ctx.state.hint_anim.snap(0.0);
                                    ctx.state.hint_anim.set_target(1.0);
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
                                }
                                need_paint = true;
                            }
                            let changed = match (&ctx.state.hovered_tooltip, &next_tip) {
                                (None, None) => false,
                                (Some((a, _, _)), Some((b, _, _))) => a != b,
                                _ => true,
                            };
                            if changed {
                                ctx.state.hovered_tooltip = next_tip;
                                need_paint = true;
                            }
                        }
                    }
                });
                if release_cap {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                if need_paint {
                    repaint(hwnd);
                }
                if let Some((ext_src_pane, ext_srcs)) = external_drag_sources {
                    let (ext_copy, ext_lbl) =
                        crate::format_drag_capsule_feedback(ext_srcs.len(), is_ctrl_down(), true, None);
                    set_ole_drag_capsule_guard(true, ext_src_pane, ext_srcs.clone());
                    show_global_drag_capsule(&ext_lbl, ext_copy);
                    unsafe {
                        let _ = SetTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE, 8, None);
                    }
                    let locs: Vec<file_engine::shell::ShellLocation> = ext_srcs
                        .into_iter()
                        .map(file_engine::shell::ShellLocation::Path)
                        .collect();
                    let drop_source: IDropSource = LumaDropSource.into();
                    let drag_res = file_engine::interop::start_drag(&locs, &drop_source, true, true);
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE);
                    }
                    set_ole_drag_capsule_guard(false, PaneId::Left, Vec::new());
                    hide_global_drag_capsule_force(true);
                    if let Ok(effect) = drag_res
                        && (effect.0 & DROPEFFECT_MOVE.0) != 0
                    {
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow_mut().as_mut() {
                                let pane = ctx.state.current_tab().active_pane;
                                let p = ctx.state.current_tab().pane(pane).current_path.clone();
                                send_navigate(ctx, pane, p, None);
                            }
                        });
                    }
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                let mut need_paint = false;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(ctx) = guard.as_mut()
                    {
                        need_paint = cancel_all_pointer_drags(ctx);
                        if msg == WM_CANCELMODE {
                            ctx.pressed_button = None;
                        }
                    }
                });
                if msg == WM_CANCELMODE {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                if need_paint {
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_DROPFILES => {
                let hdrop = HDROP(wparam.0 as *mut std::ffi::c_void);
                let mut pt = POINT::default();
                let _ = unsafe { DragQueryPoint(hdrop, &mut pt) };
                let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
                let mut dropped = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let len = unsafe { DragQueryFileW(hdrop, i, None) };
                    if len > 0 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        let got = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
                        if got > 0 {
                            dropped.push(PathBuf::from(String::from_utf16_lossy(&buf[..got as usize])));
                        }
                    }
                }
                unsafe {
                    DragFinish(hdrop);
                }
                if !dropped.is_empty() {
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            let fx = pt.x as f32;
                            let fy = pt.y as f32;
                            let (dest_dir, dest_lbl) = match ctx.renderer.hit_test(fx, fy) {
                                Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) => {
                                    let p = ctx.state.current_tab().pane(pane);
                                    if let Some(row) = p.entries.get(idx)
                                        && row.is_dir
                                    {
                                        (Some(row.full_path.clone()), row.name.clone())
                                    } else {
                                        (Some(PathBuf::from(&p.current_path)), p.display_title())
                                    }
                                }
                                Some(HitTarget::PaneBlank(pane) | HitTarget::PaneBar(pane)) => {
                                    let p = ctx.state.current_tab().pane(pane);
                                    (Some(PathBuf::from(&p.current_path)), p.display_title())
                                }
                                Some(HitTarget::Breadcrumb(path) | HitTarget::SidebarPlace(path))
                                    if !path.starts_with("shell:") =>
                                {
                                    let lbl = PathBuf::from(&path)
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| path.clone());
                                    (Some(PathBuf::from(path)), lbl)
                                }
                                _ => {
                                    let p = ctx.state.current_tab().active();
                                    (Some(PathBuf::from(&p.current_path)), p.display_title())
                                }
                            };
                            if let Some(dest) = dest_dir {
                                let dest_str = dest.to_string_lossy();
                                if !dest_str.to_ascii_lowercase().starts_with("shell:") && dest.is_dir() {
                                    let filtered: Vec<PathBuf> = dropped
                                        .into_iter()
                                        .filter(|s| s != &dest && s.parent() != Some(dest.as_path()))
                                        .collect();
                                    if !filtered.is_empty() {
                                        let is_move = !is_ctrl_down()
                                            && filtered
                                                .first()
                                                .map(|s| same_drive(s, &dest))
                                                .unwrap_or(false);
                                        let cnt = filtered.len();
                                        start_copy_or_move(ctx, filtered, dest, is_move);
                                        set_toast(
                                            ctx,
                                            format!(
                                                "正在{} {} 个外部项目到 {}",
                                                if is_move { "移动" } else { "复制" },
                                                cnt,
                                                dest_lbl
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    });
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut need_paint = false;
                let mut exec_deferred = false;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        hide_global_drag_capsule();
                        if ctx.state.pressed_pos.take().is_some() {
                            need_paint = true;
                        }
                        if let Some(armed_btn) = ctx.pressed_button.take() {
                            need_paint = true;
                            if ctx.renderer.hit_test(x, y) == Some(armed_btn) {
                                exec_deferred = true;
                            }
                        }
                        ctx.drag_start = None;
                        let pending_collapse = ctx.pending_collapse_click.take();
                        let pending_tab = ctx.pending_tab_click.take();
                        let pending_row = ctx.pending_row_click.take();
                        if ctx.col_resize_drag.take().is_some() {
                            let widths = ctx.state.col_widths;
                            crate::config::update_config_field_atomic(|c| c.col_widths = widths);
                            need_paint = true;
                        }
                        if let Some((tab_idx, _, _, detached)) = ctx.tab_drag.take() {
                            ctx.state.drag_tab_idx = None;
                            ctx.state.drag_tab_offset_x = 0.0;
                            // r128 P2: Always repaint on tab drag release so highlight/offset resets immediately!
                            need_paint = true;
                            if detached && ctx.state.tabs.len() > 1
                                && let Some(tab) = ctx.state.tabs.get(tab_idx)
                            {
                                // r128 P1: Preserve BOTH left & right paths when tearing off a dual-pane tab!
                                let open_p = tab.left.current_path.clone();
                                let dual_r = if tab.dual_pane {
                                    Some(tab.right.current_path.clone())
                                } else {
                                    None
                                };
                                // r128 P2: Anchor new window to message drop point clamped cleanly inside monitor work area!
                                let mut pt = POINT { x: x.round() as i32, y: y.round() as i32 };
                                let _ = unsafe { ClientToScreen(hwnd, &mut pt) };
                                let (work, _dpi) = monitor_work_and_dpi_at(pt);
                                let win_w = 1260;
                                let win_h = 800;
                                let max_x = (work.right - win_w).max(work.left);
                                let max_y = (work.bottom - win_h).max(work.top);
                                let wx = (pt.x - 180).clamp(work.left, max_x);
                                let wy = (pt.y - 20).clamp(work.top, max_y);
                                if let Ok(exe) = std::env::current_exe() {
                                    let mut cmd = std::process::Command::new(exe);
                                    cmd.arg("--open")
                                        .arg(&open_p)
                                        .arg("--pos")
                                        .arg(format!("{wx},{wy}"));
                                    if let Some(rp) = dual_r {
                                        cmd.arg("--dual").arg(rp);
                                    }
                                    let _ = cmd.spawn();
                                }
                                ctx.state.close_tab(tab_idx);
                                ctx.state.breadcrumb_scroll_x = f32::INFINITY;
                                ensure_active_tab_visible(ctx);
                            } else if let Some(armed_ti) = pending_tab
                                && ctx.renderer.hit_test(x, y) == Some(HitTarget::Tab(armed_ti))
                            {
                                dispatch_hit_target(ctx, HitTarget::Tab(armed_ti), x, y);
                            }
                        }
                        ctx.scrollbar_drag = None;
                        ctx.input_text_drag = false;
                        ctx.preview_text_drag = false;
                        if ctx.marquee_start.take().is_some() {
                            if ctx.state.marquee_box.take().is_some() {
                                trigger_preview_for_primary(ctx);
                                need_paint = true;
                            }
                        }
                        if let Some(drag) = ctx.state.drag_visual.take() {
                            need_paint = true;
                            if let (Some(dest_dir), Some(lbl)) =
                                resolve_drop_target(ctx, x, y, drag.source_pane, &drag.sources)
                            {
                                let is_move = !drag.is_copy;
                                let cnt = drag.sources.len();
                                start_copy_or_move(ctx, drag.sources, dest_dir, is_move);
                                set_toast(
                                    ctx,
                                    format!(
                                        "正在{} {} 个项目到 {}",
                                        if is_move { "移动" } else { "复制" },
                                        cnt,
                                        lbl
                                    ),
                                );
                            }
                        } else if let Some((armed_pane, armed_idx)) = pending_row {
                            if let Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) =
                                ctx.renderer.hit_test(x, y)
                                && pane == armed_pane
                                && idx == armed_idx
                            {
                                dispatch_hit_target(ctx, HitTarget::FileRow { pane: armed_pane, idx: armed_idx }, x, y);
                                need_paint = true;
                            }
                        } else if let Some((pane, path, vis_pos)) = pending_collapse {
                            let p = ctx.state.current_tab_mut().pane_mut(pane);
                            p.selected_paths.clear();
                            p.selected_paths.insert(path.clone());
                            p.primary_selected = Some(path);
                            p.selection_anchor = Some(vis_pos);
                            trigger_preview_for_primary(ctx);
                            need_paint = true;
                        }
                    }
                });
                unsafe {
                    let _ = ReleaseCapture();
                }
                if exec_deferred {
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            handle_left_click(ctx, x, y);
                        }
                    });
                    need_paint = true;
                }
                if need_paint {
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        ctx.pending_collapse_click = None;
                        ctx.state.clear_input_focus();
                        let dbl_hit = ctx.renderer.hit_test(x, y);
                        if let Some(HitTarget::ColDivider { col, .. }) = dbl_hit {
                            ctx.state.col_widths.reset_col(col);
                            let widths = ctx.state.col_widths;
                            crate::config::update_config_field_atomic(|c| c.col_widths = widths);
                        } else if let Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) = dbl_hit {
                            ctx.state.activate_pane(pane);
                            if let Some(row) = ctx.state.current_tab().pane(pane).entries.get(idx).cloned() {
                                if row.is_dir {
                                    let next = row.full_path.to_string_lossy().into_owned();
                                    ctx.state.current_tab_mut().pane_mut(pane).navigate_to(next.clone());
                                    send_navigate(ctx, pane, next, None);
                                } else {
                                    ctx.engine.send(WorkerCmd::OpenDefault { path: row.full_path });
                                }
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        let hit = ctx.renderer.hit_test(x as f32, y as f32);
                        match hit {
                            Some(HitTarget::Tab(ti)) => {
                                ctx.state.active_popup = ActivePopup::TabContextMenu { x, y, tab_idx: ti };
                                return;
                            }
                            Some(HitTarget::AddressBar) => {
                                if !ctx.state.editing_address() {
                                    let cur = ctx.state.current_tab().active().current_path.clone();
                                    ctx.state.address_input.set_all(cur, true);
                                    ctx.state.input_focus = InputFocus::AddressBar;
                                }
                                ctx.state.active_popup = ActivePopup::EditContextMenu { x, y };
                                return;
                            }
                            Some(HitTarget::SearchBox) => {
                                if !ctx.state.search_focused() {
                                    let cur_q = ctx.state.current_tab().active().search_query.clone();
                                    ctx.state.search_input.set_all(cur_q, true);
                                    ctx.state.input_focus = InputFocus::SearchBox;
                                }
                                ctx.state.active_popup = ActivePopup::EditContextMenu { x, y };
                                return;
                            }
                            Some(HitTarget::RenameInput) => {
                                ctx.state.active_popup = ActivePopup::EditContextMenu { x, y };
                                return;
                            }
                            _ => {
                                ctx.state.clear_input_focus();
                            }
                        }
                        match hit {
                            Some(HitTarget::ColHeader(_)) => {
                                ctx.state.active_popup = ActivePopup::ColumnMenu { x, y };
                            }
                            Some(HitTarget::FileNameZone { pane, idx }) => {
                                ctx.state.activate_pane(pane);
                                if let Some(row) = ctx.state.current_tab().pane(pane).entries.get(idx).cloned() {
                                    let full = row.full_path.to_string_lossy().into_owned();
                                    let p = ctx.state.current_tab_mut().pane_mut(pane);
                                    if !p.selected_paths.contains(&full) {
                                        p.selected_paths.clear();
                                        p.selected_paths.insert(full.clone());
                                    }
                                    p.primary_selected = Some(full);
                                }
                                {
                                    let ext_s = ctx
                                        .state
                                        .current_tab()
                                        .pane(pane)
                                        .primary_selected
                                        .as_deref()
                                        .and_then(|sp| std::path::Path::new(sp).extension())
                                        .and_then(|e| e.to_str())
                                        .unwrap_or("")
                                        .to_string();
                                    ctx.state.ctx_menu_session_id = ctx.state.ctx_menu_session_id.wrapping_add(1).max(1);
                                    let sess_id = ctx.state.ctx_menu_session_id;
                                    let target_owned = ctx
                                        .state
                                        .current_tab()
                                        .pane(pane)
                                        .primary_selected
                                        .clone();
                                    ctx.state.ctx_menu_target_path = target_owned.clone();
                                    ctx.state.ctx_more_ext_page = 0;
                                    ctx.state.ctx_menu_scroll_y = 0.0;
                                    ctx.floating_ctx_hover = (-1.0, -1.0);
                                    let mut cpt = POINT { x, y };
                                    if unsafe { ClientToScreen(hwnd, &mut cpt) }.as_bool() {
                                        ctx.state.ctx_menu_screen_pos = Some((cpt.x, cpt.y));
                                    }
                                    if !ctx.state.ctx_menu_cfg.load_shell_extensions {
                                        ctx.state.active_ext_verbs.clear();
                                        ctx.state.ctx_menu_loading_exts = false;
                                    } else {
                                        let _ = &ext_s;
                                        let cached_items = target_owned
                                            .as_deref()
                                            .and_then(crate::shell_ext::get_cached_live_context_menu_items);
                                        if let Some(live_items) = cached_items {
                                            ctx.state.active_ext_verbs = live_items;
                                            ctx.state.ctx_menu_loading_exts = false;
                                        } else {
                                            ctx.state.active_ext_verbs.clear();
                                            ctx.state.ctx_menu_loading_exts = true;
                                            if let Some(tp) = target_owned {
                                                crate::shell_ext::prefetch_live_context_menu_async(
                                                    tp,
                                                    ctx.hwnd.0 as isize,
                                                    WM_APP_CTX_EXTS_READY,
                                                    sess_id,
                                                );
                                            }
                                        }
                                    }
                                    ctx.state.active_popup = ActivePopup::ContextMenu { x, y, pane, submenu: None };
                                    ctx.state.closing_ctx_menu = false;
                                    ctx.state.ctx_menu_anim.open_from(0.0, 0.0);
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
                                }
                            }
                            Some(HitTarget::FileRow { pane, idx }) => {
                                ctx.state.activate_pane(pane);
                                let row_is_selected = ctx
                                    .state
                                    .current_tab()
                                    .pane(pane)
                                    .entries
                                    .get(idx)
                                    .map(|r| {
                                        let full = r.full_path.to_string_lossy().into_owned();
                                        ctx.state.current_tab().pane(pane).selected_paths.contains(&full)
                                    })
                                    .unwrap_or(false);
                                if row_is_selected {
                                    {
                                    let ext_s = ctx
                                        .state
                                        .current_tab()
                                        .pane(pane)
                                        .primary_selected
                                        .as_deref()
                                        .and_then(|sp| std::path::Path::new(sp).extension())
                                        .and_then(|e| e.to_str())
                                        .unwrap_or("")
                                        .to_string();
                                    ctx.state.ctx_menu_session_id = ctx.state.ctx_menu_session_id.wrapping_add(1).max(1);
                                    let sess_id = ctx.state.ctx_menu_session_id;
                                    let target_owned = ctx
                                        .state
                                        .current_tab()
                                        .pane(pane)
                                        .primary_selected
                                        .clone();
                                    ctx.state.ctx_menu_target_path = target_owned.clone();
                                    ctx.state.ctx_more_ext_page = 0;
                                    ctx.state.ctx_menu_scroll_y = 0.0;
                                    ctx.floating_ctx_hover = (-1.0, -1.0);
                                    let mut cpt = POINT { x, y };
                                    if unsafe { ClientToScreen(hwnd, &mut cpt) }.as_bool() {
                                        ctx.state.ctx_menu_screen_pos = Some((cpt.x, cpt.y));
                                    }
                                    if !ctx.state.ctx_menu_cfg.load_shell_extensions {
                                        ctx.state.active_ext_verbs.clear();
                                        ctx.state.ctx_menu_loading_exts = false;
                                    } else {
                                        let _ = &ext_s;
                                        let cached_items = target_owned
                                            .as_deref()
                                            .and_then(crate::shell_ext::get_cached_live_context_menu_items);
                                        if let Some(live_items) = cached_items {
                                            ctx.state.active_ext_verbs = live_items;
                                            ctx.state.ctx_menu_loading_exts = false;
                                        } else {
                                            ctx.state.active_ext_verbs.clear();
                                            ctx.state.ctx_menu_loading_exts = true;
                                            if let Some(tp) = target_owned {
                                                crate::shell_ext::prefetch_live_context_menu_async(
                                                    tp,
                                                    ctx.hwnd.0 as isize,
                                                    WM_APP_CTX_EXTS_READY,
                                                    sess_id,
                                                );
                                            }
                                        }
                                    }
                                    ctx.state.active_popup = ActivePopup::ContextMenu { x, y, pane, submenu: None };
                                    ctx.state.closing_ctx_menu = false;
                                    ctx.state.ctx_menu_anim.open_from(0.0, 0.0);
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
                                }
                                } else {
                                    ctx.state.active_popup = ActivePopup::BlankContextMenu { x, y, pane, submenu: None };
                                    ctx.state.closing_ctx_menu = false;
                                    ctx.state.ctx_menu_anim.open_from(x as f32, y as f32);
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
                                }
                            }
                            Some(HitTarget::PaneBlank(pane)) => {
                                ctx.state.activate_pane(pane);
                                ctx.state.active_popup = ActivePopup::BlankContextMenu { x, y, pane, submenu: None };
                            }
                            Some(HitTarget::SidebarPlace(path)) => {
                                let label = if path.eq_ignore_ascii_case("shell:ThisPc") {
                                    "此电脑".to_string()
                                } else if path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                                    "回收站".to_string()
                                } else if path.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
                                    "网络".to_string()
                                } else {
                                    ctx.state
                                        .sidebar_places
                                        .iter()
                                        .chain(ctx.state.sidebar_drives.iter())
                                        .find(|p| p.path.eq_ignore_ascii_case(&path))
                                        .map(|p| p.label.clone())
                                        .unwrap_or_else(|| path.clone())
                                };
                                ctx.state.active_popup = ActivePopup::SidebarContextMenu { x, y, path, label };
                            }
                            _ => {
                                ctx.state.active_popup = ActivePopup::None;
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_SYSKEYDOWN => {
                let vk = wparam.0 as u16;
                if is_alt_down() {
                    let mut handled = false;
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            let pane = ctx.state.current_tab().active_pane;
                            if vk == VK_LEFT.0 {
                                if let Some(prev) = ctx.state.current_tab_mut().pane_mut(pane).go_back() {
                                    send_navigate(ctx, pane, prev, None );
                                }
                                handled = true;
                            } else if vk == VK_RIGHT.0 {
                                if let Some(next) = ctx.state.current_tab_mut().pane_mut(pane).go_forward() {
                                    send_navigate(ctx, pane, next, None );
                                }
                                handled = true;
                            } else if vk == VK_UP.0 {
                                let cur = ctx.state.current_tab().pane(pane).current_path.clone();
                                let parent = PathBuf::from(&cur)
                                    .parent()
                                    .map(|p| p.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "shell:ThisPc".to_string());
                                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(parent.clone());
                                send_navigate(ctx, pane, parent, None );
                                handled = true;
                            } else if vk == 0x44 {
                                let cur = ctx.state.current_tab().active().current_path.clone();
                                ctx.state.address_input.set_all(cur, true);
                                ctx.state.input_focus = InputFocus::AddressBar;
                                handled = true;
                            }
                        }
                    });
                    if handled {
                        repaint(hwnd);
                        return LRESULT(0);
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                let is_repeat = (lparam.0 & (1 << 30)) != 0;
                let ctrl = is_ctrl_down();
                let shift = is_shift_down();
                let mut release_cap = false;
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        if vk == VK_ESCAPE.0 {
                            let _ = cancel_all_pointer_drags(ctx);
                            let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
                            if eff_ml > 0 && matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. }) {
                                ctx.state.closing_ctx_menu = true;
                                ctx.state.ctx_menu_anim.close_to_origin();
                                ctx.state.submenu_anim.close_to_origin();
                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                sync_floating_ctx_menu(ctx);
                            } else {
                                ctx.state.closing_ctx_menu = false;
                                ctx.state.active_popup = ActivePopup::None;
                            }
                            ctx.state.quick_look_hold_mode = false;
                            ctx.state.clear_input_focus();
                            release_cap = true;
                        } else if ctx.state.input_focus != InputFocus::None {
                            if ctrl {
                                match vk {
                                    0x41 => {
                                        if let Some(inp) = ctx.state.active_input_mut() {
                                            inp.select_all();
                                        }
                                    }
                                    0x43 => {
                                        if let Some(sel) = ctx.state.active_input_mut().and_then(|i| i.selected_text()) {
                                            let _ = copy_text_to_clipboard(ctx.hwnd, &sel);
                                        }
                                    }
                                    0x58 => {
                                        if let Some(inp) = ctx.state.active_input_mut() {
                                            if let Some(sel) = inp.selected_text() {
                                                let _ = copy_text_to_clipboard(ctx.hwnd, &sel);
                                                inp.delete_selection();
                                            }
                                        }
                                        sync_search_query(ctx);
                                    }
                                    0x56 => {
                                        if let Some(txt) = read_text_from_clipboard(ctx.hwnd) {
                                            if let Some(inp) = ctx.state.active_input_mut() {
                                                inp.insert_str(&txt);
                                            }
                                            sync_search_query(ctx);
                                        }
                                    }
                                    _ => {}
                                }
                            } else if vk == VK_LEFT.0 {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.move_left(shift);
                                }
                            } else if vk == VK_RIGHT.0 {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.move_right(shift);
                                }
                            } else if vk == VK_HOME.0 {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.move_home(shift);
                                }
                            } else if vk == VK_END.0 {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.move_end(shift);
                                }
                            } else if vk == VK_BACK.0 {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.backspace();
                                }
                                sync_search_query(ctx);
                            } else if vk == VK_DELETE.0 {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.delete_forward();
                                }
                                sync_search_query(ctx);
                            } else if vk == VK_RETURN.0 {
                                commit_active_input(ctx);
                            }
                        } else if ctrl {
                            match vk {
                                0x43 => {
                                    if let Some(sel_txt) = ctx.state.preview_selected_text() {
                                        if copy_text_to_clipboard(ctx.hwnd, &sel_txt) {
                                            set_toast(ctx, "已复制选中的预览文本");
                                        }
                                    } else {
                                        let paths = selected_path_list(ctx);
                                        if !paths.is_empty() {
                                            let cnt = paths.len();
                                            write_files_to_system_clipboard(ctx.hwnd, &paths, false);
                                            ctx.state.clipboard_paths = paths;
                                            ctx.state.clipboard_cut = false;
                                            set_toast(ctx, format!("已复制 {cnt} 个项目（支持跨应用粘贴）"));
                                        }
                                    }
                                }
                                0x58 => {
                                    let paths = selected_path_list(ctx);
                                    if !paths.is_empty() {
                                        let cnt = paths.len();
                                        write_files_to_system_clipboard(ctx.hwnd, &paths, true);
                                        ctx.state.clipboard_paths = paths;
                                        ctx.state.clipboard_cut = true;
                                        set_toast(ctx, format!("已剪切 {cnt} 个项目"));
                                    }
                                }
                                0x56 => {
                                    let dest_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                                    if let Some((sys_paths, sys_cut)) = read_files_from_system_clipboard(ctx.hwnd) {
                                        start_copy_or_move(ctx, sys_paths, dest_dir, sys_cut);
                                    } else if !ctx.state.clipboard_paths.is_empty() {
                                        let sources = ctx.state.clipboard_paths.clone();
                                        let is_move = ctx.state.clipboard_cut;
                                        if is_move {
                                            ctx.state.clipboard_paths.clear();
                                            ctx.state.clipboard_cut = false;
                                        }
                                        start_copy_or_move(ctx, sources, dest_dir, is_move);
                                    }
                                }
                                0x41 => {
                                    if ctx.state.preview_focused && !ctx.renderer.cached_preview_body.is_empty() {
                                        let len = ctx.renderer.cached_preview_body.chars().count();
                                        ctx.state.preview_sel_anchor = Some(0);
                                        ctx.state.preview_sel_caret = Some(len);
                                    } else {
                                        let tf = ctx.state.tag_filter;
                                        let tags_snap = ctx.state.tags.clone();
                                        ctx.state.current_tab_mut().active_mut().select_all(tf, &tags_snap);
                                    }
                                }
                                0x5A => {
                                    ctx.engine.send(WorkerCmd::UndoLast);
                                }
                                0x4C => {
                                    let cur = ctx.state.current_tab().active().current_path.clone();
                                    ctx.state.address_input.set_all(cur, true);
                                    ctx.state.input_focus = InputFocus::AddressBar;
                                }
                                0x46 => {
                                    let cur_q = ctx.state.current_tab().active().search_query.clone();
                                    ctx.state.search_input.set_all(cur_q, true);
                                    ctx.state.input_focus = InputFocus::SearchBox;
                                }
                                0x54 => {
                                    if shift {
                                        if let Some(new_idx) = ctx.state.reopen_last_closed_tab() {
                                            let (lp, rp, is_dual) = {
                                                let t = &ctx.state.tabs[new_idx];
                                                (t.left.current_path.clone(), t.right.current_path.clone(), t.dual_pane)
                                            };
                                            ensure_active_tab_visible(ctx);
                                            sync_preview_for_active_tab(ctx);
                                            send_navigate(ctx, PaneId::Left, lp, None);
                                            if is_dual {
                                                send_navigate(ctx, PaneId::Right, rp, None);
                                            }
                                            kick_motion_timer(hwnd, ctx.state.motion_level);
                                            set_toast(ctx, "已恢复关闭的标签页");
                                        }
                                    } else {
                                        let cur = ctx.state.current_tab().active().current_path.clone();
                                        ctx.state.add_tab(cur.clone());
                                        ensure_active_tab_visible(ctx);
                                        sync_preview_for_active_tab(ctx);
                                        send_navigate(ctx, PaneId::Left, cur, None);
                                    }
                                }
                                0x57 => {
                                    let idx = ctx.state.active_tab_idx;
                                    ctx.state.close_tab(idx);
                                    sync_preview_for_active_tab(ctx);
                                }
                                _ => {}
                            }
                        } else if vk == VK_UP.0 {
                            move_keyboard_selection(ctx, -1, None, shift);
                        } else if vk == VK_DOWN.0 {
                            move_keyboard_selection(ctx, 1, None, shift);
                        } else if vk == VK_PRIOR.0 {
                            move_keyboard_selection(ctx, -10, None, shift);
                        } else if vk == VK_NEXT.0 {
                            move_keyboard_selection(ctx, 10, None, shift);
                        } else if vk == VK_HOME.0 {
                            move_keyboard_selection(ctx, 0, Some(false), shift);
                        } else if vk == VK_END.0 {
                            move_keyboard_selection(ctx, 0, Some(true), shift);
                        } else if vk == VK_RETURN.0 {
                            if let Some(fidx) = ctx.state.kb_focus_idx
                                && let Some(tgt) = ctx.renderer.focusable_hits.get(fidx).cloned()
                            {
                                dispatch_hit_target(ctx, tgt, 0.0, 0.0);
                            } else {
                                let pane = ctx.state.current_tab().active_pane;
                                if let Some(sel) = ctx.state.current_tab().active().primary_selected.clone() {
                                    let pb = PathBuf::from(&sel);
                                    if pb.is_dir() {
                                        ctx.state.current_tab_mut().pane_mut(pane).navigate_to(sel.clone());
                                        send_navigate(ctx, pane, sel, None);
                                    } else {
                                        ctx.engine.send(WorkerCmd::OpenDefault { path: pb });
                                    }
                                }
                            }
                        } else if vk == VK_BACK.0 {
                            let pane = ctx.state.current_tab().active_pane;
                            let cur = ctx.state.current_tab().pane(pane).current_path.clone();
                            let parent = PathBuf::from(&cur)
                                .parent()
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "shell:ThisPc".to_string());
                            ctx.state.current_tab_mut().pane_mut(pane).navigate_to(parent.clone());
                            send_navigate(ctx, pane, parent, None);
                        } else if vk == VK_SPACE.0 {
                            if let Some(fidx) = ctx.state.kb_focus_idx
                                && let Some(tgt) = ctx.renderer.focusable_hits.get(fidx).cloned()
                            {
                                dispatch_hit_target(ctx, tgt, 0.0, 0.0);
                            } else if !is_repeat {
                                ctx.space_down_at = Some(Instant::now());
                                ctx.space_hold_triggered = false;
                                unsafe {
                                    let _ = SetTimer(Some(hwnd), TIMER_SPACE_HOLD, 220, None);
                                }
                            }
                        } else if vk == 0x09 /* VK_TAB */ && !is_ctrl_down() {
                            let max_slots = ctx.renderer.focusable_hits.len();
                            if max_slots > 0 {
                                let next = match ctx.state.kb_focus_idx {
                                    None => 0,
                                    Some(cur) => {
                                        let c = cur.min(max_slots - 1);
                                        if is_shift_down() {
                                            if c == 0 { max_slots - 1 } else { c - 1 }
                                        } else {
                                            (c + 1) % max_slots
                                        }
                                    }
                                };
                                ctx.state.kb_focus_idx = Some(next);
                            } else {
                                ctx.state.kb_focus_idx = None;
                            }
                        } else if vk == VK_F2.0 {
                            start_inline_rename(ctx);
                        } else if vk == VK_APPS.0 || (vk == VK_F10.0 && is_shift_down()) {
                            let pane = ctx.state.current_tab().active_pane;
                            let p = ctx.state.current_tab().pane(pane);
                            if let Some(target_path) = p.primary_selected.clone() {
                                let (mx, my) = (180i32, 200i32);
                                ctx.state.active_popup = ActivePopup::ContextMenu { x: mx, y: my, pane, submenu: None };
                                ctx.state.closing_ctx_menu = false;
                                    ctx.state.ctx_menu_anim.open_from(0.0, 0.0);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                                ctx.state.ctx_menu_session_id = ctx.state.ctx_menu_session_id.wrapping_add(1);
                                ctx.state.ctx_menu_target_path = Some(target_path.clone());
                                ctx.state.ctx_more_ext_page = 0;
                                ctx.state.ctx_menu_scroll_y = 0.0;
                                ctx.floating_ctx_hover = (-1.0, -1.0);
                                let mut cpt = POINT { x: mx, y: my };
                                if unsafe { ClientToScreen(hwnd, &mut cpt) }.as_bool() {
                                    ctx.state.ctx_menu_screen_pos = Some((cpt.x, cpt.y));
                                }
                                if !ctx.state.ctx_menu_cfg.load_shell_extensions {
                                    ctx.state.active_ext_verbs.clear();
                                    ctx.state.ctx_menu_loading_exts = false;
                                } else if let Some(live_items) = crate::shell_ext::get_cached_live_context_menu_items(&target_path) {
                                    ctx.state.active_ext_verbs = live_items;
                                    ctx.state.ctx_menu_loading_exts = false;
                                } else {
                                    ctx.state.active_ext_verbs.clear();
                                    ctx.state.ctx_menu_loading_exts = true;
                                    crate::shell_ext::prefetch_live_context_menu_async(
                                        target_path,
                                        ctx.hwnd.0 as isize,
                                        WM_APP_CTX_EXTS_READY,
                                        ctx.state.ctx_menu_session_id,
                                    );
                                }
                                sync_floating_ctx_menu(ctx);
                            }
                        } else if vk == VK_F5.0 {
                            let pane = ctx.state.current_tab().active_pane;
                            let path = ctx.state.current_tab().active().current_path.clone();
                            send_navigate(ctx, pane, path, None );
                        } else if vk == VK_DELETE.0 {
                            let paths = selected_path_list(ctx);
                            if !paths.is_empty() {
                                if shift {
                                    ctx.engine.send(WorkerCmd::DeletePermanent { targets: paths });
                                } else {
                                    ctx.engine.send(WorkerCmd::Recycle { targets: paths });
                                }
                            }
                        }
                    }
                });
                if release_cap {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                repaint(hwnd);
                LRESULT(0)
            }
            WM_KEYUP => {
                let vk = wparam.0 as u16;
                if vk == VK_SPACE.0 {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_SPACE_HOLD);
                    }
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            if ctx.space_hold_triggered {
                                ctx.state.active_popup = ActivePopup::None;
                                ctx.state.quick_look_hold_mode = false;
                            } else if ctx.space_down_at.is_some()
                                && ctx.state.input_focus == InputFocus::None
                            {
                                ctx.state.quick_look_hold_mode = false;
                                if ctx.state.active_popup == ActivePopup::QuickLookModal {
                                    ctx.state.active_popup = ActivePopup::None;
                                } else {
                                    ctx.state.active_popup = ActivePopup::QuickLookModal;
                                    let (ql_ox, ql_oy) = ctx.renderer.primary_icon_center.unwrap_or((ctx.width * 0.5, ctx.height * 0.5));
                                    ctx.state.trigger_modal_open(ql_ox, ql_oy);
                                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                }
                            }
                            ctx.space_down_at = None;
                            ctx.space_hold_triggered = false;
                        }
                    });
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_CHAR => {
                if wparam.0 == 0x0D || wparam.0 == 0x0A {
                    // Enter is already committed once in WM_KEYDOWN(VK_RETURN); ignore WM_CHAR CR/LF to prevent double submit.
                    return LRESULT(0);
                }
                if !is_ctrl_down() {
                    let unit = (wparam.0 & 0xFFFF) as u16;
                    let resolved_ch: Option<char> = if (0xD800..=0xDBFF).contains(&unit) {
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow_mut().as_mut() {
                                ctx.pending_high_surrogate = Some(unit);
                            }
                        });
                        None
                    } else if (0xDC00..=0xDFFF).contains(&unit) {
                        let hi_opt = APP.with(|cell| {
                            cell.borrow_mut()
                                .as_mut()
                                .and_then(|ctx| ctx.pending_high_surrogate.take())
                        });
                        hi_opt.and_then(|hi| char::decode_utf16([hi, unit]).next().and_then(|r| r.ok()))
                    } else {
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow_mut().as_mut() {
                                ctx.pending_high_surrogate = None;
                            }
                        });
                        char::from_u32(unit as u32)
                    };
                    if let Some(ch) = resolved_ch
                        && !ch.is_control()
                    {
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow_mut().as_mut() {
                                if let Some(inp) = ctx.state.active_input_mut() {
                                    inp.insert_str(s);
                                    sync_search_query(ctx);
                                }
                            }
                        });
                        repaint(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_ACTIVATEAPP => {
                if wparam.0 == 0 {
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut()
                            && matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. })
                        {
                            ctx.state.active_popup = ActivePopup::None;
                            sync_floating_ctx_menu(ctx);
                        }
                    });
                }
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE => {
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        sync_os_reduce_motion(Some(ctx));
                    } else {
                        sync_os_reduce_motion(None);
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                let has_xfer = APP.with(|cell| {
                    cell.borrow().as_ref().is_some_and(|ctx| ctx.engine.has_active_transfer())
                });
                if has_xfer {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        MessageBoxW, IDCANCEL, IDNO, IDYES, MB_ICONWARNING, MB_YESNOCANCEL,
                    };
                    let title_w: Vec<u16> = "Luma Files — 文件传输进行中\0".encode_utf16().collect();
                    let body_w: Vec<u16> = concat!(
                        "当前有文件正在传输中。

",
                        "• 点击「是」：关闭主窗口并在后台继续传输（独立进度窗口保持显示，完成后自动退出）
",
                        "• 点击「否」：立即取消传输、清理未完成文件并退出
",
                        "• 点击「取消」：返回文件管理器\0"
                    ).encode_utf16().collect();
                    let ans = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(body_w.as_ptr()),
                            PCWSTR(title_w.as_ptr()),
                            MB_YESNOCANCEL | MB_ICONWARNING,
                        )
                    };
                    if ans == IDYES {
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow_mut().as_mut() {
                                ctx.state.main_hidden_for_transfer = true;
                                if let Some(mut bp) = ctx.state.batch_progress.clone() {
                                    bp.show_window = true;
                                    sync_transfer_progress_window(&bp);
                                }
                            }
                        });
                        unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
                        return LRESULT(0);
                    } else if ans == IDNO {
                        APP.with(|cell| {
                            if let Some(ctx) = cell.borrow().as_ref() {
                                ctx.engine.cancel_active_transfer();
                            }
                        });
                        // r123 P1: Wait for transfer I/O thread to unwind, close handles, and delete .luma-part.*!
                        let wait_start = std::time::Instant::now();
                        while wait_start.elapsed() < std::time::Duration::from_secs(5) {
                            let still_running = APP.with(|cell| {
                                cell.borrow().as_ref().is_some_and(|ctx| ctx.engine.has_active_transfer())
                            });
                            if !still_running {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        unsafe { let _ = DestroyWindow(hwnd); }
                        return LRESULT(0);
                    } else if ans == IDCANCEL {
                        return LRESULT(0);
                    }
                }
                unsafe { let _ = DestroyWindow(hwnd); }
                LRESULT(0)
            }
            WM_DESTROY => {
                let tw = TRANSFER_WIN_HWND.with(|c| c.replace(0));
                if tw != 0 {
                    unsafe { let _ = DestroyWindow(HWND(tw as *mut std::ffi::c_void)); }
                }
                APP.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().take() {
                        let tabs_snap: Vec<crate::config::SavedTabSession> = ctx
                            .state
                            .tabs
                            .iter()
                            .take(16)
                            .map(|t| crate::config::SavedTabSession {
                                left_path: t.left.current_path.clone(),
                                right_path: t.right.current_path.clone(),
                                dual_pane: t.dual_pane,
                            })
                            .collect();
                        let active_snap = ctx.state.active_tab_idx;
                        crate::config::update_config_field_atomic(|c| {
                            c.saved_tabs = tabs_snap;
                            c.saved_active_tab = active_snap;
                        });
                        ctx.engine.send(WorkerCmd::Shutdown);
                    }
                });
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => {
                let reload_id = wm_reload_files_config_id();
                if reload_id != 0 && msg == reload_id {
                    let cfg = load_config();
                    APP.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            let need_nav = ctx.state.show_hidden != cfg.show_hidden
                                || ctx.state.show_system != cfg.show_system;
                            ctx.state.show_nav_pane = cfg.show_nav_pane;
                            ctx.state.compact_rows = cfg.compact_rows;
                            ctx.state.show_checkboxes = cfg.show_checkboxes;
                            ctx.state.show_extensions = cfg.show_extensions;
                            ctx.state.show_hidden = cfg.show_hidden;
                            ctx.state.show_system = cfg.show_system;
                            ctx.state.preview_open = cfg.preview_open;
                            ctx.state.visible_cols = cfg.visible_cols;
                            ctx.state.col_widths = cfg.col_widths;
                            ctx.state.group_by = cfg.group_by;
                            ctx.state.motion_level = cfg.motion_level;
                            shell_core::anim::set_global_motion_level(cfg.motion_level as u8);
                            ctx.state.view_style = cfg.default_view;
                            ctx.state.ctx_menu_cfg = cfg.context_menu;
                            if need_nav {
                                let pane = ctx.state.current_tab().active_pane;
                                let cur = ctx.state.current_tab().pane(pane).current_path.clone();
                                send_navigate(ctx, pane, cur, None);
                            }
                        }
                    });
                    repaint(hwnd);
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
    }

    fn commit_active_input(ctx: &mut AppContext) {
        match ctx.state.input_focus {
            InputFocus::AddressBar => {
                let next = ctx
                    .state
                    .address_input
                    .text
                    .trim()
                    .trim_matches('"')
                    .trim()
                    .to_string();
                ctx.state.clear_input_focus();
                if !next.is_empty() {
                    let is_virtual = next.to_ascii_lowercase().starts_with("shell:") || next.starts_with("\\\\");
                    if !is_virtual && !std::path::Path::new(&next).exists() {
                        ctx.state.trigger_addr_shake();
                        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                        set_toast(ctx, format!("路径不存在：{next}"));
                    } else {
                        let pane = ctx.state.current_tab().active_pane;
                        ctx.state.current_tab_mut().pane_mut(pane).navigate_to(next.clone());
                        on_navigated(ctx);
                        send_navigate(ctx, pane, next, None);
                    }
                }
            }
            InputFocus::SearchBox => {
                sync_search_query(ctx);
                let pane = ctx.state.current_tab().active_pane;
                let q = ctx.state.search_input.text.clone();
                let root = ctx.state.current_tab().active().current_path.clone();
                send_search(ctx, pane, q, Some(PathBuf::from(root)));
            }
            InputFocus::InlineRename => {
                if ctx.state.alias_editing {
                    ctx.state.alias_editing = false;
                    ctx.state.input_focus = InputFocus::None;
                    if let Some(target_path) = ctx.state.rename_target_path.take() {
                        let alias_val = ctx.state.rename_input.text.trim().to_string();
                        let key = normalize_path_key(&target_path.to_string_lossy());
                        if alias_val.is_empty() {
                            ctx.state.item_aliases.remove(&key);
                            crate::config::update_folder_alias_atomic(&key, None);
                            set_toast(ctx, "已清除自定义别名".to_string());
                        } else {
                            ctx.state.item_aliases.insert(key.clone(), alias_val.clone());
                            crate::config::update_folder_alias_atomic(&key, Some(alias_val.clone()));
                            set_toast(ctx, format!("已设置别名：{alias_val}"));
                        }
                    }
                    return;
                }
                let pane = ctx.state.current_tab().active_pane;
                let new_name = ctx.state.rename_input.text.trim().to_string();
                if let Some(target_path) = ctx.state.rename_target_path.clone() {
                    if !new_name.is_empty() {
                        ctx.engine.send(WorkerCmd::Rename {
                            path: target_path,
                            new_name,
                            pane,
                        });
                    }
                }
                ctx.state.clear_input_focus();
            }
            InputFocus::None => {}
        }
    }

    fn prune_selection_to_visible(ctx: &mut AppContext, tab_idx: usize, pane: PaneId) -> bool {
        let visible_paths: std::collections::HashSet<String> = {
            let p = ctx.state.tabs[tab_idx].pane(pane);
            ctx.state
                .visible_entries(p)
                .into_iter()
                .map(|(_, r)| r.full_path.to_string_lossy().into_owned())
                .collect()
        };
        let p = ctx.state.tabs[tab_idx].pane_mut(pane);
        let prev_len = p.selected_paths.len();
        let prev_prim = p.primary_selected.clone();
        p.selected_paths.retain(|sp| visible_paths.contains(sp));
        if let Some(ref prim) = p.primary_selected
            && !visible_paths.contains(prim)
        {
            p.primary_selected = p.selected_paths.iter().next().cloned();
        }
        if p.selected_paths.is_empty() {
            p.selection_anchor = None;
        }
        p.selected_paths.len() != prev_len || p.primary_selected != prev_prim
    }

    fn sync_search_query(ctx: &mut AppContext) {
        if ctx.state.input_focus == InputFocus::SearchBox {
            let q = ctx.state.search_input.text.clone();
            ctx.state.current_tab_mut().active_mut().search_query = q;
            let ti = ctx.state.active_tab_idx;
            let pane = ctx.state.current_tab().active_pane;
            if prune_selection_to_visible(ctx, ti, pane) {
                sync_preview_for_active_tab(ctx);
            }
        }
    }

    fn resolve_drop_target(
        ctx: &AppContext,
        x: f32,
        y: f32,
        src_pane: PaneId,
        sources: &[PathBuf],
    ) -> (Option<PathBuf>, Option<String>) {
        let candidate = match ctx.renderer.hit_test(x, y) {
            Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) => {
                if let Some(row) = ctx.state.current_tab().pane(pane).entries.get(idx) {
                    if row.is_dir {
                        Some((row.full_path.clone(), row.name.clone()))
                    } else if pane != src_pane {
                        let p = ctx.state.current_tab().pane(pane);
                        Some((PathBuf::from(&p.current_path), p.display_title()))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Some(HitTarget::PaneBlank(pane)) | Some(HitTarget::PaneBar(pane)) if pane != src_pane => {
                let p = ctx.state.current_tab().pane(pane);
                Some((PathBuf::from(&p.current_path), p.display_title()))
            }
            Some(HitTarget::SidebarPlace(path) | HitTarget::Breadcrumb(path)) if !path.starts_with("shell:") => {
                let lbl = PathBuf::from(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| path.clone());
                Some((PathBuf::from(path), lbl))
            }
            _ => None,
        };
        if let Some((dest, lbl)) = candidate
            && is_valid_drop_destination(sources, &dest)
        {
            (Some(dest), Some(lbl))
        } else {
            (None, None)
        }
    }

    fn start_inline_alias(ctx: &mut AppContext) {
        let pane = ctx.state.current_tab().active_pane;
        let sel = ctx.state.current_tab().pane(pane).primary_selected.clone();
        if let Some(p_str) = sel {
            let p = PathBuf::from(&p_str);
            let existing = ctx
                .state
                .item_aliases
                .get(&normalize_path_key(&p_str))
                .cloned()
                .unwrap_or_default();
            ctx.state.rename_target_path = Some(p);
            ctx.state.alias_editing = true;
            ctx.state.rename_input.set_all(existing, true);
            ctx.state.input_focus = InputFocus::InlineRename;
        }
    }

    fn start_inline_rename(ctx: &mut AppContext) {
        ctx.state.alias_editing = false;
        let sel_opt = {
            let p = ctx.state.current_tab().active();
            p.primary_selected
                .clone()
                .or_else(|| p.selected_paths.iter().next().cloned())
        };
        if let Some(sel) = sel_opt {
            let pb = PathBuf::from(&sel);
            let is_dir = pb.is_dir();
            if let Some(name) = pb.file_name().map(|n| n.to_string_lossy().into_owned()) {
                ctx.state.preview_focused = false;
                ctx.state.active_popup = ActivePopup::None;
                ctx.state.rename_target_path = Some(pb);
                ctx.state.rename_input.set_rename_target(name, is_dir);
                ctx.state.input_focus = InputFocus::InlineRename;
            }
        }
    }

    fn selected_path_list(ctx: &AppContext) -> Vec<PathBuf> {
        let pane = ctx.state.current_tab().active();
        if !pane.selected_paths.is_empty() {
            pane.selected_paths.iter().map(PathBuf::from).collect()
        } else if let Some(p) = &pane.primary_selected {
            vec![PathBuf::from(p)]
        } else {
            Vec::new()
        }
    }

    /// Returns true for standard push/caption/toolbar/nav/sidebar/modal buttons that follow
    /// Windows native "press-to-arm (show pressed visual), release-inside-to-execute" semantics.
    fn is_deferred_button(hit: &HitTarget) -> bool {
        matches!(
            hit,
            HitTarget::WinMinimize
                | HitTarget::WinMaximize
                | HitTarget::WinClose
                | HitTarget::NavBack
                | HitTarget::NavForward
                | HitTarget::NavUp
                | HitTarget::NavRefresh
                | HitTarget::CopyAddressPath
                | HitTarget::ClearSearch
                | HitTarget::CmdNewFolder
                | HitTarget::CmdCut
                | HitTarget::CmdCopy
                | HitTarget::CmdPaste
                | HitTarget::CmdRename
                | HitTarget::CmdZip
                | HitTarget::CmdDelete
                | HitTarget::CmdSelectAll
                | HitTarget::CmdInvertSel
                | HitTarget::CmdClearSel
                | HitTarget::BtnSortMenu
                | HitTarget::BtnViewMenu
                | HitTarget::BtnToggleDual
                | HitTarget::BtnTogglePreview
                | HitTarget::BtnMoreMenu
                | HitTarget::AddTab
                | HitTarget::CloseTab(_)
                | HitTarget::SidebarPlace(_)
                | HitTarget::SidebarTag(_)
                | HitTarget::ToggleSidebarGroup(_)
                | HitTarget::ToggleSidebarDir(_)
                | HitTarget::ClearTagFilter
                | HitTarget::ColHeader(_)
                | HitTarget::OpenWithClose
                | HitTarget::QuickLookClose
                | HitTarget::CopyStatusPath
                | HitTarget::PaneMoveToOther(_)
                | HitTarget::PaneCopyToOther(_)
                | HitTarget::PaneSwap
                | HitTarget::PaneSync
                | HitTarget::PaneSelectDiff(_)
                // r141: In-window popup & context menu items follow press-to-arm, release-on-same-HitTarget-to-execute, drag-off-cancel
                // (BlankAction submenu parents "view"/"sort"/"group_by"/"new_menu"/"new_folder" keep immediate submenu switch).
                | HitTarget::EditCtxAction(_)
                | HitTarget::ViewPick(_)
                | HitTarget::SortPick(_)
                | HitTarget::SortDir(_)
                | HitTarget::GroupByPick(_)
                | HitTarget::NewItem(_)
                | HitTarget::ToggleNavPane
                | HitTarget::ToggleCompact
                | HitTarget::ToggleCheckboxes
                | HitTarget::ToggleExtensions
                | HitTarget::ToggleHidden
                | HitTarget::MoreAction(_)
                | HitTarget::ColToggle(_)
                | HitTarget::ResetColWidths
                | HitTarget::SidebarCtxAction(_)
                | HitTarget::CtxAction(_)
                | HitTarget::CtxRunShellExt(_)
        ) || matches!(
            hit,
            HitTarget::BlankAction(act)
                if !matches!(*act, "view" | "sort" | "group_by" | "new_menu" | "new_folder")
        )
    }

    fn handle_left_click(ctx: &mut AppContext, x: f32, y: f32) {
        let hit = ctx.renderer.hit_test(x, y);
        if !matches!(hit, Some(HitTarget::AddressBar) | Some(HitTarget::SearchBox) | Some(HitTarget::RenameInput) | Some(HitTarget::EditCtxAction(_))) {
            ctx.state.clear_input_focus();
        }
        let Some(hit) = hit else {
            ctx.state.active_popup = ActivePopup::None;
            return;
        };
        dispatch_hit_target(ctx, hit, x, y);
    }

    fn dispatch_hit_target(ctx: &mut AppContext, hit: HitTarget, _x: f32, _y: f32) {
        match hit {
            HitTarget::WinMinimize => unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, WM_SYSCOMMAND};
                let _ = PostMessageW(Some(ctx.hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
            },
            HitTarget::WinMaximize => unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{SC_MAXIMIZE, SC_RESTORE, WM_SYSCOMMAND};
                let cmd = if IsZoomed(ctx.hwnd).as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
                let _ = PostMessageW(Some(ctx.hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
            },
            HitTarget::WinClose => unsafe {
                let _ = PostMessageW(Some(ctx.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            HitTarget::Tab(i) => {
                ctx.state.active_tab_idx = i;
                ensure_active_tab_visible(ctx);
                ctx.state.breadcrumb_scroll_x = f32::INFINITY;
                ctx.state.active_popup = ActivePopup::None;
                sync_preview_for_active_tab(ctx);
            }
            HitTarget::CloseTab(i) => {
                if let Some(tid) = ctx.state.tabs.get(i).map(|t| t.id)
                    && ctx.state.tabs.len() > 1
                {
                    ctx.engine.send(WorkerCmd::CloseTab { tab_id: tid });
                }
                ctx.state.close_tab(i);
                sync_preview_for_active_tab(ctx);
            }
            HitTarget::AddTab => {
                let target = "shell:ThisPc".to_string();
                ctx.state.add_tab(target.clone());
                                    ensure_active_tab_visible(ctx);
                sync_preview_for_active_tab(ctx);
                send_navigate(ctx, PaneId::Left, target, None);
            }
            HitTarget::NavBack => {
                let pane = ctx.state.current_tab().active_pane;
                if let Some(prev) = ctx.state.current_tab_mut().pane_mut(pane).go_back() {
                    on_navigated(ctx);
                    send_navigate(ctx, pane, prev, None );
                }
            }
            HitTarget::NavForward => {
                let pane = ctx.state.current_tab().active_pane;
                if let Some(next) = ctx.state.current_tab_mut().pane_mut(pane).go_forward() {
                    on_navigated(ctx);
                    send_navigate(ctx, pane, next, None );
                }
            }
            HitTarget::NavUp => {
                let pane = ctx.state.current_tab().active_pane;
                let cur = ctx.state.current_tab().pane(pane).current_path.clone();
                let parent = PathBuf::from(&cur)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "shell:ThisPc".to_string());
                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(parent.clone());
                on_navigated(ctx);
                send_navigate(ctx, pane, parent, None );
            }
            HitTarget::NavRefresh => {
                let pane = ctx.state.current_tab().active_pane;
                let cur = ctx.state.current_tab().pane(pane).current_path.clone();
                send_navigate(ctx, pane, cur, None );
            }
            HitTarget::AddressBar => {
                let cur = ctx.state.current_tab().active().current_path.clone();
                ctx.state.address_input.set_all(cur, true);
                ctx.state.input_focus = InputFocus::AddressBar;
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::Breadcrumb(target_path) => {
                let pane = ctx.state.current_tab().active_pane;
                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(target_path.clone());
                on_navigated(ctx);
                send_navigate(ctx, pane, target_path, None );
            }
            HitTarget::CopyAddressPath => {
                let path = ctx.state.current_tab().active().current_path.clone();
                if copy_text_to_clipboard(ctx.hwnd, &path) {
                    set_toast(ctx, "已复制当前目录路径");
                }
            }
            HitTarget::CopyStatusPath => {
                let active = ctx.state.current_tab().active();
                let path = active
                    .primary_selected
                    .clone()
                    .unwrap_or_else(|| active.current_path.clone());
                if copy_text_to_clipboard(ctx.hwnd, &path) {
                    set_toast(ctx, "已复制路径到剪贴板");
                }
            }
            HitTarget::SearchBox => {
                let cur_q = ctx.state.current_tab().active().search_query.clone();
                ctx.state.search_input.set_all(cur_q, true);
                ctx.state.input_focus = InputFocus::SearchBox;
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::ClearSearch => {
                ctx.state.search_input.set_all(String::new(), false);
                let ap = ctx.state.current_tab().active_pane;
                let cur_path = {
                    let p = ctx.state.current_tab_mut().pane_mut(ap);
                    p.search_query.clear();
                    p.current_path.clone()
                };
                send_navigate(ctx, ap, cur_path, None);
            }
            HitTarget::BtnViewMenu => {
                ctx.state.active_popup = if ctx.state.active_popup == ActivePopup::ViewMenu {
                    ActivePopup::None
                } else {
                    ActivePopup::ViewMenu
                };
            }
            HitTarget::BtnSortMenu => {
                ctx.state.active_popup = if ctx.state.active_popup == ActivePopup::SortMenu {
                    ActivePopup::None
                } else {
                    ActivePopup::SortMenu
                };
            }
            HitTarget::BtnMoreMenu => {
                ctx.state.active_popup = if ctx.state.active_popup == ActivePopup::MoreMenu {
                    ActivePopup::None
                } else {
                    ActivePopup::MoreMenu
                };
            }
            HitTarget::BtnToggleDual => {
                let tab = ctx.state.current_tab_mut();
                tab.dual_pane = !tab.dual_pane;
                if tab.dual_pane && tab.right.entries.is_empty() {
                    let rpath = tab.right.current_path.clone();
                    send_navigate(ctx, PaneId::Right, rpath, None);
                }
                ctx.state.sync_panel_anim_targets();
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::BtnTogglePreview => {
                ctx.state.preview_open = !ctx.state.preview_open;
                ctx.state.sync_panel_anim_targets();
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                persist_config(&ctx.state);
            }
            HitTarget::ToggleSidebarGroup(g) => ctx.state.toggle_sidebar_group(g),
            HitTarget::ToggleSidebarDir(path) => {
                let _ = ctx.state.toggle_sidebar_dir(&path);
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::SidebarPlace(path) => {
                let pane = ctx.state.current_tab().active_pane;
                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(path.clone());
                on_navigated(ctx);
                send_navigate(ctx, pane, path, None );
            }
            HitTarget::SidebarTag(tag) => {
                ctx.state.tag_filter = if ctx.state.tag_filter == Some(tag) { None } else { Some(tag) };
                ctx.state.current_tab_mut().active_mut().scroll_y = 0.0;
            }
            HitTarget::ClearTagFilter => {
                ctx.state.tag_filter = None;
                ctx.state.current_tab_mut().active_mut().scroll_y = 0.0;
            }
            HitTarget::PaneBar(pid) => ctx.state.activate_pane(pid),
            HitTarget::PaneSwap => ctx.state.swap_panes(),
            HitTarget::PaneSync => {
                let other = ctx.state.current_tab().active_pane.other();
                let next = ctx.state.sync_other_pane_to_active();
                send_navigate(ctx, other, next, None );
            }
            HitTarget::PaneCopyToOther(src_pane) => {
                let dst_pane = src_pane.other();
                let sources: Vec<PathBuf> = ctx
                    .state
                    .current_tab()
                    .pane(src_pane)
                    .selected_paths
                    .iter()
                    .map(PathBuf::from)
                    .collect();
                let dest_dir = PathBuf::from(&ctx.state.current_tab().pane(dst_pane).current_path);
                start_copy_or_move(ctx, sources, dest_dir, false);
            }
            HitTarget::PaneMoveToOther(src_pane) => {
                let dst_pane = src_pane.other();
                let sources: Vec<PathBuf> = ctx
                    .state
                    .current_tab()
                    .pane(src_pane)
                    .selected_paths
                    .iter()
                    .map(PathBuf::from)
                    .collect();
                let dest_dir = PathBuf::from(&ctx.state.current_tab().pane(dst_pane).current_path);
                start_copy_or_move(ctx, sources, dest_dir, true);
            }
            HitTarget::PaneSelectDiff(pane) => {
                let other_names: std::collections::HashSet<String> = ctx
                    .state
                    .current_tab()
                    .pane(pane.other())
                    .entries
                    .iter()
                    .map(|e| e.name.to_lowercase())
                    .collect();
                let p = ctx.state.current_tab_mut().pane_mut(pane);
                p.selected_paths.clear();
                p.primary_selected = None;
                for row in &p.entries {
                    if !other_names.contains(&row.name.to_lowercase()) {
                        let full = row.full_path.to_string_lossy().into_owned();
                        if p.primary_selected.is_none() {
                            p.primary_selected = Some(full.clone());
                        }
                        p.selected_paths.insert(full);
                    }
                }
                let cnt = p.selected_paths.len();
                set_toast(ctx, format!("已选中 {cnt} 个对侧不存在的差异项"));
            }
            HitTarget::ColHeader(field) => {
                let ap = ctx.state.current_tab().active_pane;
                ctx.state.capture_reorder_snapshot(ap);
                ctx.state.toggle_sort(field);
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::PaneBlank(pane) => {
                ctx.state.activate_pane(pane);
                ctx.state.current_tab_mut().pane_mut(pane).clear_selection();
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx } => {
                ctx.state.activate_pane(pane);
                ctx.state.active_popup = ActivePopup::None;
                let ctrl = is_ctrl_down();
                let shift = is_shift_down();
                let vis_paths: Vec<(usize, String)> = {
                    let p = ctx.state.current_tab().pane(pane);
                    ctx.state
                        .visible_entries(p)
                        .into_iter()
                        .map(|(oi, r)| (oi, r.full_path.to_string_lossy().into_owned()))
                        .collect()
                };
                if let Some(vis_pos) = vis_paths.iter().position(|(oi, _)| *oi == idx) {
                    let full = vis_paths[vis_pos].1.clone();
                    let p = ctx.state.current_tab_mut().pane_mut(pane);
                    if shift {
                        let anchor = p.selection_anchor.unwrap_or(vis_pos).min(vis_paths.len() - 1);
                        p.selection_anchor = Some(anchor);
                        let lo = anchor.min(vis_pos);
                        let hi = anchor.max(vis_pos);
                        p.selected_paths.clear();
                        for item in &vis_paths[lo..=hi] {
                            p.selected_paths.insert(item.1.clone());
                        }
                        p.primary_selected = Some(full);
                    } else if ctrl {
                        if p.selected_paths.contains(&full) {
                            p.selected_paths.remove(&full);
                            if p.primary_selected.as_deref() == Some(full.as_str()) {
                                p.primary_selected = p.selected_paths.iter().next().cloned();
                            }
                        } else {
                            p.selected_paths.insert(full.clone());
                            p.primary_selected = Some(full);
                        }
                        p.selection_anchor = Some(vis_pos);
                    } else {
                        p.selected_paths.clear();
                        p.selected_paths.insert(full.clone());
                        p.primary_selected = Some(full);
                        p.selection_anchor = Some(vis_pos);
                    }
                    trigger_preview_for_primary(ctx);
                }
            }
            HitTarget::ViewPick(v) => {
                if ctx.state.view_style != v {
                    let old_vs = ctx.state.view_style;
                    ctx.state.view_style = v;
                    ctx.state.trigger_view_anim(old_vs);
                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                }
                ctx.state.current_tab_mut().active_mut().scroll_y = 0.0;
                ctx.state.active_popup = ActivePopup::None;
                let key = normalize_path_key(&ctx.state.current_tab().active().current_path);
                ctx.state.folder_view_overrides.insert(key.clone(), v);
                crate::config::update_folder_view_atomic(&key, v);
            }
            HitTarget::SettingsDefaultView(v) => {
                ctx.state.view_style = v;
                let p = ctx.state.current_tab_mut().active_mut();
                p.scroll_y = 0.0;
                p.scroll_target_y = 0.0;
                crate::config::update_config_field_atomic(|c| c.default_view = v);
                set_toast(ctx, format!("默认视图已设为「{}」", v.label()));
            }
            HitTarget::SettingsMotionLevel(m) => {
                ctx.state.motion_level = m;
                shell_core::anim::set_global_motion_level(m as u8);
                crate::config::update_config_field_atomic(|c| c.motion_level = m);
                set_toast(ctx, format!("动效级别已设为「{}」", m.label()));
            }
            HitTarget::ToggleNavPane => {
                ctx.state.show_nav_pane = !ctx.state.show_nav_pane;
                ctx.state.sync_panel_anim_targets();
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                let v = ctx.state.show_nav_pane;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    ctx.state.active_popup = ActivePopup::None;
                }
                crate::config::update_config_field_atomic(|c| c.show_nav_pane = v);
            }
            HitTarget::ToggleCompact => {
                ctx.state.compact_rows = !ctx.state.compact_rows;
                let v = ctx.state.compact_rows;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    ctx.state.active_popup = ActivePopup::None;
                }
                crate::config::update_config_field_atomic(|c| c.compact_rows = v);
            }
            HitTarget::ToggleCheckboxes => {
                ctx.state.show_checkboxes = !ctx.state.show_checkboxes;
                let v = ctx.state.show_checkboxes;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    ctx.state.active_popup = ActivePopup::None;
                }
                crate::config::update_config_field_atomic(|c| c.show_checkboxes = v);
            }
            HitTarget::ToggleExtensions => {
                ctx.state.show_extensions = !ctx.state.show_extensions;
                let v = ctx.state.show_extensions;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    ctx.state.active_popup = ActivePopup::None;
                }
                crate::config::update_config_field_atomic(|c| c.show_extensions = v);
            }
            HitTarget::ToggleHidden => {
                ctx.state.show_hidden = !ctx.state.show_hidden;
                let v = ctx.state.show_hidden;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    ctx.state.active_popup = ActivePopup::None;
                }
                crate::config::update_config_field_atomic(|c| c.show_hidden = v);
                ctx.engine.send(WorkerCmd::SetListFilters {
                    include_hidden: ctx.state.show_hidden,
                    include_system: ctx.state.show_system,
                });
            }
            HitTarget::ToggleSystem => {
                ctx.state.show_system = !ctx.state.show_system;
                let v = ctx.state.show_system;
                crate::config::update_config_field_atomic(|c| c.show_system = v);
                ctx.engine.send(WorkerCmd::SetListFilters {
                    include_hidden: ctx.state.show_hidden,
                    include_system: ctx.state.show_system,
                });
            }
            HitTarget::SettingsClose | HitTarget::PropertiesClose => {
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::PropertiesCopyPath => {
                if let Some(pm) = &ctx.state.properties_modal {
                    let s = pm.path.to_string_lossy().into_owned();
                    if copy_text_to_clipboard(ctx.hwnd, &s) {
                        set_toast(ctx, "已复制完整路径");
                    }
                }
            }
            HitTarget::PropertiesTab(t) => {
                if let Some(pm) = ctx.state.properties_modal.as_mut() {
                    pm.tab = t;
                }
            }
            HitTarget::PropertiesToggleReadonly => {
                if let Some(pm) = ctx.state.properties_modal.as_mut() {
                    let w = HSTRING::from(pm.path.to_string_lossy().as_ref());
                    let cur = unsafe { GetFileAttributesW(&w) };
                    if cur != u32::MAX {
                        let next = if pm.readonly { cur & !FILE_ATTRIBUTE_READONLY.0 } else { cur | FILE_ATTRIBUTE_READONLY.0 };
                        if unsafe { SetFileAttributesW(&w, windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(next)) }.is_ok() {
                            pm.readonly = !pm.readonly;
                        }
                    }
                }
            }
            HitTarget::PropertiesToggleHidden => {
                if let Some(pm) = ctx.state.properties_modal.as_mut() {
                    let w = HSTRING::from(pm.path.to_string_lossy().as_ref());
                    let cur = unsafe { GetFileAttributesW(&w) };
                    if cur != u32::MAX {
                        let next = if pm.hidden { cur & !FILE_ATTRIBUTE_HIDDEN.0 } else { cur | FILE_ATTRIBUTE_HIDDEN.0 };
                        if unsafe { SetFileAttributesW(&w, windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(next)) }.is_ok() {
                            pm.hidden = !pm.hidden;
                        }
                    }
                }
            }
            HitTarget::SortPick(f) => {
                ctx.state.toggle_sort(f);
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::SortDir(asc) => {
                ctx.state.sort_asc = asc;
                ctx.state.resort_all_open_panes();
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::GroupByPick(g) => {
                ctx.state.group_by = g;
                ctx.state.collapsed_groups.clear();
                let pane = ctx.state.current_tab().active_pane;
                ctx.state.current_tab_mut().pane_mut(pane).scroll_y = 0.0;
                ctx.state.active_popup = ActivePopup::None;
                crate::config::update_config_field_atomic(|c| c.group_by = g);
            }
            HitTarget::GroupHeaderToggle(lbl) => {
                if !ctx.state.collapsed_groups.remove(&lbl) {
                    ctx.state.collapsed_groups.insert(lbl);
                }
            }
            HitTarget::ColDivider { .. } => {}
            HitTarget::ResetColWidths => {
                ctx.state.col_widths = DetailsColumnWidths::default();
                let widths = ctx.state.col_widths;
                crate::config::update_config_field_atomic(|c| c.col_widths = widths);
                ctx.state.active_popup = ActivePopup::None;
                set_toast(ctx, "已重置所有列宽为默认值");
            }
            HitTarget::ColToggle(k) => {
                match k {
                    "modified" => ctx.state.visible_cols.modified = !ctx.state.visible_cols.modified,
                    "created" => ctx.state.visible_cols.created = !ctx.state.visible_cols.created,
                    "extension" => ctx.state.visible_cols.extension = !ctx.state.visible_cols.extension,
                    "file_type" => ctx.state.visible_cols.file_type = !ctx.state.visible_cols.file_type,
                    "size" => ctx.state.visible_cols.size = !ctx.state.visible_cols.size,
                    "tag" => ctx.state.visible_cols.tag = !ctx.state.visible_cols.tag,
                    _ => {}
                }
                persist_config(&ctx.state);
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::RenameInput | HitTarget::PreviewTextArea | HitTarget::ModalBody => {}
            HitTarget::ModalBackdrop => {
                ctx.state.active_popup = ActivePopup::None;
                ctx.state.properties_modal = None;
                ctx.state.open_with = None;
            }
            HitTarget::SidebarCtxAction(act) => {
                let target_path = if let ActivePopup::SidebarContextMenu { ref path, .. } = ctx.state.active_popup {
                    Some(path.clone())
                } else {
                    None
                };
                ctx.state.active_popup = ActivePopup::None;
                if let Some(tp) = target_path {
                    match act {
                        "open" => {
                            let pane = ctx.state.current_tab().active_pane;
                            send_navigate(ctx, pane, tp, None );
                        }
                        "open_new_tab" => {
                            ctx.state.add_tab(tp.clone());
                                    ensure_active_tab_visible(ctx);
                            send_navigate(ctx, PaneId::Left, tp, None );
                        }
                        "copy_path" => {
                            if copy_text_to_clipboard(ctx.hwnd, &tp) {
                                set_toast(ctx, "已复制路径到剪贴板");
                            }
                        }
                        "empty_recycle" => {
                            let root = crate::recycle_bin_volume_root(&tp);
                            ctx.engine.send(WorkerCmd::EmptyRecycleBin {
                                owner_hwnd: ctx.hwnd.0 as isize,
                                root,
                            });
                        }
                        "properties" => {
                            open_custom_properties(ctx, PathBuf::from(tp));
                        }
                        _ => {}
                    }
                }
            }
            HitTarget::CmdNewFolder => {
                ctx.state.active_popup = if matches!(ctx.state.active_popup, ActivePopup::NewMenu { .. }) {
                    ActivePopup::None
                } else {
                    ActivePopup::NewMenu { x: 14, y: 114 }
                };
            }
            HitTarget::NewItem(kind) => {
                ctx.state.active_popup = ActivePopup::None;
                let pane = ctx.state.current_tab().active_pane;
                let dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                ctx.state.pending_auto_rename = true;
                match kind {
                    "folder" => {
                        ctx.engine.send(WorkerCmd::NewFolder {
                            parent_dir: dir,
                            name: "新建文件夹".to_string(),
                            pane,
                        });
                    }
                    "txt" => {
                        ctx.engine.send(WorkerCmd::NewFile {
                            parent_dir: dir,
                            base_name: "新建文本文档".to_string(),
                            ext: "txt".to_string(),
                            initial_content: Vec::new(),
                            pane,
                        });
                    }
                    "md" => {
                        ctx.engine.send(WorkerCmd::NewFile {
                            parent_dir: dir,
                            base_name: "新建文档".to_string(),
                            ext: "md".to_string(),
                            initial_content: b"# 
".to_vec(),
                            pane,
                        });
                    }
                    "json" => {
                        ctx.engine.send(WorkerCmd::NewFile {
                            parent_dir: dir,
                            base_name: "新建数据".to_string(),
                            ext: "json".to_string(),
                            initial_content: b"{}
".to_vec(),
                            pane,
                        });
                    }
                    "url" => {
                        ctx.engine.send(WorkerCmd::NewFile {
                            parent_dir: dir,
                            base_name: "新建快捷方式".to_string(),
                            ext: "url".to_string(),
                            initial_content: b"[InternetShortcut]
URL=https://
".to_vec(),
                            pane,
                        });
                    }
                    "zip" => {
                        let empty_zip = vec![
                            0x50, 0x4B, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                        ];
                        ctx.engine.send(WorkerCmd::NewFile {
                            parent_dir: dir,
                            base_name: "新建压缩文件夹".to_string(),
                            ext: "zip".to_string(),
                            initial_content: empty_zip,
                            pane,
                        });
                    }
                    _ => {
                        ctx.state.pending_auto_rename = false;
                    }
                }
            }
            HitTarget::CmdCut => {
                let paths = selected_path_list(ctx);
                if !paths.is_empty() {
                    let cnt = paths.len();
                    write_files_to_system_clipboard(ctx.hwnd, &paths, true);
                    ctx.state.clipboard_paths = paths;
                    ctx.state.clipboard_cut = true;
                    set_toast(ctx, format!("已剪切 {cnt} 个项目"));
                }
            }
            HitTarget::CmdCopy => {
                let paths = selected_path_list(ctx);
                if !paths.is_empty() {
                    let cnt = paths.len();
                    write_files_to_system_clipboard(ctx.hwnd, &paths, false);
                    ctx.state.clipboard_paths = paths;
                    ctx.state.clipboard_cut = false;
                    set_toast(ctx, format!("已复制 {cnt} 个项目（支持跨应用粘贴）"));
                }
            }
            HitTarget::CmdPaste => {
                let dest_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                if let Some((sys_paths, sys_cut)) = read_files_from_system_clipboard(ctx.hwnd) {
                    start_copy_or_move(ctx, sys_paths, dest_dir, sys_cut);
                } else if !ctx.state.clipboard_paths.is_empty() {
                    let sources = ctx.state.clipboard_paths.clone();
                    let is_move = ctx.state.clipboard_cut;
                    if is_move {
                        ctx.state.clipboard_paths.clear();
                        ctx.state.clipboard_cut = false;
                    }
                    start_copy_or_move(ctx, sources, dest_dir, is_move);
                }
            }
            HitTarget::CmdRename => start_inline_rename(ctx),
            HitTarget::CmdZip => {
                let sources = selected_path_list(ctx);
                let base_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                let dest = crate::pick_non_conflicting_zip_path(&base_dir, "归档");
                if !sources.is_empty() {
                    ctx.engine.send(WorkerCmd::ZipCreate { sources, dest_zip: dest });
                }
            }
            HitTarget::CmdDelete => {
                let paths = selected_path_list(ctx);
                if !paths.is_empty() {
                    ctx.engine.send(WorkerCmd::Recycle { targets: paths });
                }
            }
            HitTarget::CmdSelectAll => {
                let tf = ctx.state.tag_filter;
                let tags_snap = ctx.state.tags.clone();
                ctx.state.current_tab_mut().active_mut().select_all(tf, &tags_snap);
            }
            HitTarget::CmdInvertSel => {
                let tf = ctx.state.tag_filter;
                let tags_snap = ctx.state.tags.clone();
                ctx.state.current_tab_mut().active_mut().invert_selection(tf, &tags_snap);
            }
            HitTarget::CmdClearSel => {
                ctx.state.current_tab_mut().active_mut().clear_selection();
            }
            HitTarget::MoreAction(act) => {
                ctx.state.active_popup = ActivePopup::None;
                match act {
                    "undo" => ctx.engine.send(WorkerCmd::UndoLast),
                    "cross_vol_backups" => {
                        ctx.state.cross_vol_confirm_discard_id = None;
                        ctx.state.active_popup = ActivePopup::CrossVolumeBackupsModal;
                        ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
                    }
                    "luma_settings" => {
                        let shell_running = unsafe { FindWindowW(w!("LumaShellDesktop"), None) }.is_ok();
                        let open_id = wm_open_shell_settings_id();
                        if shell_running && open_id != 0 {
                            unsafe {
                                let _ = PostMessageW(Some(HWND_BROADCAST), open_id, WPARAM(4), LPARAM(0));
                            }
                            ctx.state.active_popup = ActivePopup::None;
                        } else {
                            ctx.state.settings_scroll_y = 0.0;
                            ctx.state.active_popup = ActivePopup::SettingsModal;
                        }
                    }
                    "properties" => {
                        let p = ctx
                            .state
                            .current_tab()
                            .active()
                            .primary_selected
                            .clone()
                            .unwrap_or_else(|| ctx.state.current_tab().active().current_path.clone());
                        open_custom_properties(ctx, PathBuf::from(p));
                    }
                    "media_server" | "add_network" | "map_drive" | "disconnect_drive" => {
                        ctx.engine.send(WorkerCmd::OpenSystemTool { tool: act });
                    }
                    _ => {}
                }
            }
            HitTarget::EditCtxAction(act) => {
                ctx.state.active_popup = ActivePopup::None;
                let hwnd = ctx.hwnd;
                if let Some(inp) = ctx.state.active_input_mut() {
                    match act {
                        "cut" => {
                            if let Some(s) = inp.selected_text()
                                && !s.is_empty()
                                && copy_text_to_clipboard(hwnd, &s)
                            {
                                inp.delete_selection();
                            }
                        }
                        "copy" => {
                            if let Some(s) = inp.selected_text()
                                && !s.is_empty()
                            {
                                copy_text_to_clipboard(hwnd, &s);
                            }
                        }
                        "paste" => {
                            if let Some(txt) = read_text_from_clipboard(hwnd) {
                                inp.insert_str(&txt);
                            }
                        }
                        "delete" => {
                            inp.delete_selection();
                        }
                        "select_all" => {
                            inp.select_all();
                        }
                        _ => {}
                    }
                }
                sync_search_query(ctx);
            }
            HitTarget::PropertiesAdvancedSec => {
                if let Some(pm) = ctx.state.properties_modal.as_ref() {
                    let p = pm.path.clone();
                    ctx.engine.send(WorkerCmd::ShowProperties { path: p, owner_hwnd: ctx.hwnd.0 as isize, page: Some("安全".to_string()) });
                }
            }
            HitTarget::PropertiesNativeTab(tab_name) => {
                if let Some(pm) = ctx.state.properties_modal.as_ref() {
                    let p = pm.path.clone();
                    ctx.engine.send(WorkerCmd::ShowProperties {
                        path: p,
                        owner_hwnd: ctx.hwnd.0 as isize,
                        page: Some(tab_name.to_string()),
                    });
                }
            }
            HitTarget::PropertiesSecUser(idx) => {
                if let Some(pm) = ctx.state.properties_modal.as_mut() {
                    pm.security_selected_idx = idx;
                }
            }
            HitTarget::PropertiesChangeOpenWith => {
                if let Some(pm) = ctx.state.properties_modal.as_ref() {
                    let p = pm.path.clone();
                    ctx.state.active_popup = ActivePopup::None;
                    ctx.engine.send(WorkerCmd::ListOpenWith { path: p, no_association: false });
                }
            }
            HitTarget::BlankAction(act) => {
                let pane = ctx.state.current_tab().active_pane;
                if let ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, .. } = ctx.state.active_popup {
                    match act {
                        "view" => {
                            ctx.state.active_popup = ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, submenu: Some(BlankSubmenu::View) };
                            return;
                        }
                        "sort" => {
                            ctx.state.active_popup = ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, submenu: Some(BlankSubmenu::Sort) };
                            return;
                        }
                        "group_by" => {
                            ctx.state.active_popup = ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, submenu: Some(BlankSubmenu::GroupBy) };
                            return;
                        }
                        "new_menu" | "new_folder" => {
                            ctx.state.active_popup = ActivePopup::BlankContextMenu { x: bx, y: by, pane: bp, submenu: Some(BlankSubmenu::New) };
                            return;
                        }
                        _ => {}
                    }
                }
                ctx.state.active_popup = ActivePopup::None;
                match act {
                    "refresh" => {
                        let cur = ctx.state.current_tab().active().current_path.clone();
                        send_navigate(ctx, pane, cur, None );
                    }
                    "open_terminal" => {
                        let cur = ctx.state.current_tab().active().current_path.clone();
                        let _ = std::process::Command::new("wt.exe")
                            .args(["-d", &cur])
                            .spawn()
                            .or_else(|_| std::process::Command::new("powershell.exe").current_dir(&cur).spawn());
                    }
                    "paste" => {
                        let dest_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                        if let Some((sys_paths, sys_cut)) = read_files_from_system_clipboard(ctx.hwnd) {
                            start_copy_or_move(ctx, sys_paths, dest_dir, sys_cut);
                        } else if !ctx.state.clipboard_paths.is_empty() {
                            let sources = ctx.state.clipboard_paths.clone();
                            let is_move = ctx.state.clipboard_cut;
                            if is_move {
                                ctx.state.clipboard_paths.clear();
                                ctx.state.clipboard_cut = false;
                            }
                            start_copy_or_move(ctx, sources, dest_dir, is_move);
                        }
                    }
                    "select_all" => {
                        let tf = ctx.state.tag_filter;
                        let tags_snap = ctx.state.tags.clone();
                        ctx.state.current_tab_mut().active_mut().select_all(tf, &tags_snap);
                    }
                    "invert_sel" => {
                        let tf = ctx.state.tag_filter;
                        let tags_snap = ctx.state.tags.clone();
                        ctx.state.current_tab_mut().active_mut().invert_selection(tf, &tags_snap);
                    }
                    "properties" => {
                        let cur = ctx.state.current_tab().active().current_path.clone();
                        open_custom_properties(ctx, PathBuf::from(cur));
                    }
                    _ => {}
                }
            }
            HitTarget::PreviewOpenWith => {
                if let Some(sel) = ctx.state.current_tab().active().primary_selected.clone() {
                    ctx.engine.send(WorkerCmd::ListOpenWith {
                        path: PathBuf::from(sel),
                        no_association: false,
                    });
                }
            }
            HitTarget::PreviewQuickLook => {
                ctx.state.quick_look_hold_mode = false;
                ctx.state.active_popup = ActivePopup::QuickLookModal;
                let (ql_ox, ql_oy) = ctx.renderer.primary_icon_center.unwrap_or((ctx.width * 0.5, ctx.height * 0.5));
                                    ctx.state.trigger_modal_open(ql_ox, ql_oy);
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::PreviewCopyText => {
                if let Some(txt) = ctx.state.copyable_preview_text()
                    && copy_text_to_clipboard(ctx.hwnd, &txt)
                {
                    set_toast(ctx, "已复制预览文本到剪贴板");
                }
            }
            HitTarget::PreviewSetTag(tag_opt) | HitTarget::CtxSetTag(tag_opt) => {
                let paths = selected_path_list(ctx);
                if !paths.is_empty() {
                    ctx.state.set_tag_for_paths(&paths, tag_opt);
                    let path_strs: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    ctx.state.tags = tags::merge_and_save_tags(&path_strs, tag_opt);
                    set_toast(
                        ctx,
                        match tag_opt {
                            Some(t) => format!("已标记为「{}」", t.label()),
                            None => "已清除标记".to_string(),
                        },
                    );
                }
                if matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. }) {
                    ctx.state.active_popup = ActivePopup::None;
                }
            }
            HitTarget::QuickLookClose | HitTarget::OpenWithClose => {
                ctx.state.active_popup = ActivePopup::None;
                ctx.state.quick_look_hold_mode = false;
            }
            HitTarget::OpenWithChoice(row_id) => {
                ctx.engine.send(WorkerCmd::OpenWithChoice { row_id });
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::OpenWithRefresh => {
                if let Some(m) = &ctx.state.open_with {
                    ctx.engine.send(WorkerCmd::ListOpenWith {
                        path: m.file_path.clone(),
                        no_association: m.no_association,
                    });
                }
            }
            HitTarget::CrossVolUndo(id) => {
                ctx.state.cross_vol_confirm_discard_id = None;
                ctx.engine.send(WorkerCmd::UndoById { id });
                ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
            }
            HitTarget::CrossVolDiscardArm(id) => {
                ctx.state.cross_vol_confirm_discard_id = Some(id);
                set_toast(ctx, "再次点击「确认清理!」将永久移除所选跨卷备份副本");
            }
            HitTarget::CrossVolDiscardConfirm(id, confirmed_state) => {
                ctx.state.cross_vol_confirm_discard_id = None;
                ctx.engine.send(WorkerCmd::DiscardCrossVolumeBackup { id, confirmed_state });
                ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
            }
            HitTarget::CrossVolRefresh => {
                ctx.state.cross_vol_confirm_discard_id = None;
                ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
            }
            HitTarget::OpenWithDefaultSettings => {
                ctx.engine.send(WorkerCmd::OpenDefaultAppsSettings {
                    owner_hwnd: ctx.hwnd.0 as isize,
                });
                ctx.state.active_popup = ActivePopup::None;
            }
            HitTarget::PdfStep(delta) => {
                if let Some(sel) = ctx.state.current_tab().active().primary_selected.clone() {
                    let next = (ctx.state.preview_pdf_page as i32 + delta).max(0) as u16;
                    ctx.state.preview_pdf_page = next;
                    ctx.state.preview_gen = ctx.state.preview_gen.wrapping_add(1);
                    let pg = ctx.state.preview_gen;
                    ctx.engine.send(WorkerCmd::PreviewFile {
                        req_gen: pg,
                        path: PathBuf::from(sel),
                        max_edge: 960,
                        pdf_page: next,
                    });
                }
            }
            HitTarget::ScrollbarTrack { .. } => {}
            HitTarget::SettingsPickTab(t) => {
                ctx.state.settings_tab = t;
                ctx.state.settings_scroll_y = 0.0;
            }
            HitTarget::SettingsPickCtxScope(sc) => {
                ctx.state.ctx_scope_tab = sc;
                ctx.state.settings_scroll_y = 0.0;
            }
            HitTarget::CtxCfgToggle(key) => {
                match key {
                    "load_shell_extensions" => {
                        ctx.state.ctx_menu_cfg.load_shell_extensions = !ctx.state.ctx_menu_cfg.load_shell_extensions;
                        crate::shell_ext::invalidate_live_context_menu_cache();
                    }
                    "open_with" => ctx.state.ctx_menu_cfg.show_open_with = !ctx.state.ctx_menu_cfg.show_open_with,
                    "open_new_tab" => ctx.state.ctx_menu_cfg.show_new_tab = !ctx.state.ctx_menu_cfg.show_new_tab,
                    "copy_path" => ctx.state.ctx_menu_cfg.show_copy_path = !ctx.state.ctx_menu_cfg.show_copy_path,
                    "zip" => ctx.state.ctx_menu_cfg.show_zip = !ctx.state.ctx_menu_cfg.show_zip,
                    "sendto" => ctx.state.ctx_menu_cfg.show_sendto = !ctx.state.ctx_menu_cfg.show_sendto,
                    "tags_row" => ctx.state.ctx_menu_cfg.show_tags_row = !ctx.state.ctx_menu_cfg.show_tags_row,
                    _ => {}
                }
                persist_config(&ctx.state);
            }
            HitTarget::CtxCfgMove(key, delta) => {
                ctx.state.ctx_menu_cfg.move_item(key, delta);
                persist_config(&ctx.state);
            }
            HitTarget::CtxCfgToggleExt(id) => {
                ctx.state.ctx_menu_cfg.toggle_ext(&id);
                persist_config(&ctx.state);
            }
            HitTarget::CtxCfgRescanExt => {
                crate::shell_ext::invalidate_live_context_menu_cache();
                ctx.state.shell_ext_catalog = crate::shell_ext::scan_catalog();
                let n = ctx.state.shell_ext_catalog.all_extensions().len();
                set_toast(ctx, format!("已扫描到 {n} 项系统 Shell 扩展"));
            }
            HitTarget::CtxRunShellExt(cmd) => {
                ctx.state.active_popup = ActivePopup::None;
                let target = ctx
                    .state
                    .current_tab()
                    .active()
                    .primary_selected
                    .clone()
                    .unwrap_or_else(|| ctx.state.current_tab().active().current_path.clone());
                crate::shell_ext::execute_shell_ext(&cmd, &target);
            }
            HitTarget::CtxRunSendTo(idx) => {
                ctx.state.active_popup = ActivePopup::None;
                if let Some(entry) = ctx.state.shell_ext_catalog.send_to.get(idx).cloned()
                    && let Some(sel) = ctx.state.current_tab().active().primary_selected.clone()
                {
                    crate::shell_ext::execute_send_to(&entry.target_path, std::path::Path::new(&sel));
                }
            }
            HitTarget::CtxAction(act) => {
                if let ActivePopup::TabContextMenu { tab_idx, .. } = ctx.state.active_popup {
                    ctx.state.active_popup = ActivePopup::None;
                    match act {
                        "tab_dup" => {
                            if let Some(t) = ctx.state.tabs.get(tab_idx) {
                                let p = t.active().current_path.clone();
                                ctx.state.add_tab(p.clone());
                                    ensure_active_tab_visible(ctx);
                                send_navigate(ctx, PaneId::Left, p, None );
                            }
                        }
                        "tab_close" => {
                            ctx.state.close_tab(tab_idx);
                            sync_preview_for_active_tab(ctx);
                        }
                        "tab_close_others" => {
                            if tab_idx < ctx.state.tabs.len() {
                                let keep = ctx.state.tabs.remove(tab_idx);
                                ctx.state.tabs.clear();
                                ctx.state.tabs.push(keep);
                                ctx.state.active_tab_idx = 0;
                            }
                        }
                        "tab_close_right" => {
                            if tab_idx + 1 < ctx.state.tabs.len() {
                                ctx.state.tabs.truncate(tab_idx + 1);
                                if ctx.state.active_tab_idx >= ctx.state.tabs.len() {
                                    ctx.state.active_tab_idx = ctx.state.tabs.len().saturating_sub(1);
                                }
                            }
                        }
                        "tab_new_win" => {
                            if let Some(t) = ctx.state.tabs.get(tab_idx)
                                && let Ok(exe) = std::env::current_exe()
                            {
                                let _ = std::process::Command::new(exe)
                                    .arg(&t.active().current_path)
                                    .spawn();
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                if let ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, .. } = ctx.state.active_popup {
                    if act == "sendto" {
                        ctx.state.active_popup = ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: Some(FileCtxSubmenu::SendTo) };
                        return;
                    }
                    if act == "more_ext" {
                        ctx.state.active_popup = ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: Some(FileCtxSubmenu::MoreExt) };
                        return;
                    }
                    if act == "more_ext_next_page" {
                        ctx.state.ctx_more_ext_page = ctx.state.ctx_more_ext_page.wrapping_add(1);
                        ctx.state.active_popup = ActivePopup::ContextMenu { x: cx, y: cy, pane: cp, submenu: Some(FileCtxSubmenu::MoreExt) };
                        return;
                    }
                }
                ctx.state.active_popup = ActivePopup::None;
                let pane = ctx.state.current_tab().active_pane;
                let paths = selected_path_list(ctx);
                let sel_opt = ctx.state.current_tab().active().primary_selected.clone();
                match act {
                    "open" => {
                        if let Some(sel) = sel_opt {
                            let pb = PathBuf::from(&sel);
                            if pb.is_dir() {
                                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(sel.clone());
                                send_navigate(ctx, pane, sel, None );
                            } else {
                                ctx.engine.send(WorkerCmd::OpenDefault { path: pb });
                            }
                        }
                    }
                    "open_with" => {
                        if let Some(sel) = sel_opt {
                            ctx.engine.send(WorkerCmd::ListOpenWith {
                                path: PathBuf::from(sel),
                                no_association: false,
                            });
                        }
                    }
                    "open_in_terminal" => {
                        if let Some(sel) = sel_opt {
                            let _ = std::process::Command::new("wt.exe")
                                .args(["-d", &sel])
                                .spawn()
                                .or_else(|_| {
                                    std::process::Command::new("powershell.exe")
                                        .current_dir(&sel)
                                        .spawn()
                                });
                        }
                    }
                    "set_wallpaper" => {
                        if let Some(sel) = sel_opt {
                            use windows::Win32::UI::WindowsAndMessaging::{
                                SystemParametersInfoW, SPI_SETDESKWALLPAPER,
                                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                            };
                            let w: Vec<u16> = sel.encode_utf16().chain(std::iter::once(0)).collect();
                            unsafe {
                                let _ = SystemParametersInfoW(
                                    SPI_SETDESKWALLPAPER,
                                    0,
                                    Some(w.as_ptr() as *mut _),
                                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(3),
                                );
                            }
                            set_toast(ctx, "已设置为桌面背景");
                        }
                    }
                    "unzip_here" => {
                        if let Some(sel) = sel_opt {
                            let cur = ctx.state.current_tab().active().current_path.clone();
                            let archive = PathBuf::from(&sel);
                            let base_dir = PathBuf::from(&cur);
                            let dest_dir = crate::pick_non_conflicting_extract_dir(&base_dir, &archive);
                            let folder_label = dest_dir
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "解压文件".to_string());
                            ctx.engine.send(WorkerCmd::ZipExtract { archive, dest_dir });
                            set_toast(ctx, format!("正在安全提取到「{folder_label}」…"));
                        }
                    }
                    "run_as_admin" => {
                        if let Some(sel) = sel_opt {
                            use windows::Win32::UI::Shell::ShellExecuteW;
                            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                            let target_w = HSTRING::from(sel.as_str());
                            unsafe {
                                let _ = ShellExecuteW(
                                    None,
                                    windows::core::w!("runas"),
                                    &target_w,
                                    None,
                                    None,
                                    SW_SHOWNORMAL,
                                );
                            }
                        }
                    }
                    "cut" => {
                        if !paths.is_empty() {
                            let cnt = paths.len();
                            write_files_to_system_clipboard(ctx.hwnd, &paths, true);
                            ctx.state.clipboard_paths = paths;
                            ctx.state.clipboard_cut = true;
                            set_toast(ctx, format!("已剪切 {cnt} 个项目"));
                        }
                    }
                    "copy" => {
                        if !paths.is_empty() {
                            let cnt = paths.len();
                            write_files_to_system_clipboard(ctx.hwnd, &paths, false);
                            ctx.state.clipboard_paths = paths;
                            ctx.state.clipboard_cut = false;
                            set_toast(ctx, format!("已复制 {cnt} 个项目"));
                        }
                    }
                    "copy_path" => {
                        if let Some(sel) = sel_opt
                            && copy_text_to_clipboard(ctx.hwnd, &sel)
                        {
                            set_toast(ctx, "已复制路径到剪贴板");
                        }
                    }
                    "rename" => start_inline_rename(ctx),
                    "set_alias" => start_inline_alias(ctx),
                    "zip" => {
                        if !paths.is_empty() {
                            let base_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                            let dest = crate::pick_non_conflicting_zip_path(&base_dir, "归档");
                            ctx.engine.send(WorkerCmd::ZipCreate { sources: paths, dest_zip: dest });
                        }
                    }
                    "delete" => {
                        if !paths.is_empty() {
                            ctx.engine.send(WorkerCmd::Recycle { targets: paths });
                        }
                    }
                    "open_new_tab" => {
                        if let Some(sel) = sel_opt {
                            let pb = PathBuf::from(&sel);
                            let dir = if pb.is_dir() {
                                sel
                            } else {
                                pb.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or(sel)
                            };
                            ctx.state.add_tab(dir.clone());
                                    ensure_active_tab_visible(ctx);
                            send_navigate(ctx, PaneId::Left, dir, None );
                        }
                    }
                    "properties" => {
                        if let Some(sel) = sel_opt {
                            open_custom_properties(ctx, PathBuf::from(sel));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocated_size_aligns_uncompressed_to_4k_and_preserves_compressed_and_resident() {
        // Real regression case from q10-props.png: apps_index.rs (10883 bytes) on 4KiB NTFS
        assert_eq!(compute_allocated_size_bytes(10883, false, None, Some(12288), 4096), 12288);
        // Fallback when handle open fails: still rounds up to 4KiB cluster boundary
        assert_eq!(compute_allocated_size_bytes(10883, false, None, None, 4096), 12288);
        assert_eq!(compute_allocated_size_bytes(4096, false, None, None, 4096), 4096);
        assert_eq!(compute_allocated_size_bytes(4097, false, None, None, 4096), 8192);
        assert_eq!(compute_allocated_size_bytes(0, false, None, None, 4096), 0);
        // NTFS MFT-resident small file (AllocationSize == 0, <= 1024 bytes)
        assert_eq!(compute_allocated_size_bytes(128, false, None, Some(0), 4096), 0);
        // Compressed / sparse file uses GetCompressedFileSizeW physical size
        assert_eq!(compute_allocated_size_bytes(65536, true, Some(8192), None, 4096), 8192);
    }

    #[test]
    fn recycle_bin_volume_root_scopes_drive_only_and_rejects_virtual_paths() {
        assert_eq!(recycle_bin_volume_root("f:\\"), Some("F:\\".to_string()));
        assert_eq!(recycle_bin_volume_root("C:\\Users"), Some("C:\\".to_string()));
        assert_eq!(recycle_bin_volume_root("shell:RecycleBinFolder"), None);
        assert_eq!(recycle_bin_volume_root("\\server\\share"), None);
        assert_eq!(recycle_bin_volume_root(""), None);
    }

    #[test]
    fn zip_create_and_extract_paths_avoid_overwriting_existing_entries() {
        let base = std::env::temp_dir().join(format!(
            "luma_files_q11_zip_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // ZipCreate conflict resolution
        let z0 = pick_non_conflicting_zip_path(&base, "归档");
        assert_eq!(z0.file_name().unwrap(), "归档.zip");
        std::fs::write(&z0, b"z0").unwrap();
        let z1 = pick_non_conflicting_zip_path(&base, "归档");
        assert_eq!(z1.file_name().unwrap(), "归档 (1).zip");
        std::fs::write(&z1, b"z1").unwrap();
        let z2 = pick_non_conflicting_zip_path(&base, "归档");
        assert_eq!(z2.file_name().unwrap(), "归档 (2).zip");

        // ZipExtract conflict resolution (never overwrites existing folder/file)
        let arch = base.join("bundle.zip");
        let d0 = pick_non_conflicting_extract_dir(&base, &arch);
        assert_eq!(d0.file_name().unwrap(), "bundle");
        std::fs::create_dir(&d0).unwrap();
        let d1 = pick_non_conflicting_extract_dir(&base, &arch);
        assert_eq!(d1.file_name().unwrap(), "bundle (1)");
        std::fs::create_dir(&d1).unwrap();
        let d2 = pick_non_conflicting_extract_dir(&base, &arch);
        assert_eq!(d2.file_name().unwrap(), "bundle (2)");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn external_ole_drag_triggers_only_when_active_button_down_and_outside_client() {
        assert!(!should_trigger_external_ole_drag(true, true, 500.0, 300.0, 1100.0, 760.0));
        assert!(!should_trigger_external_ole_drag(true, true, 0.0, 0.0, 1100.0, 760.0));
        assert!(should_trigger_external_ole_drag(true, true, 1105.0, 300.0, 1100.0, 760.0));
        assert!(should_trigger_external_ole_drag(true, true, -2.0, 300.0, 1100.0, 760.0));
        assert!(should_trigger_external_ole_drag(true, true, 500.0, -1.0, 1100.0, 760.0));
        assert!(should_trigger_external_ole_drag(true, true, 500.0, 760.0, 1100.0, 760.0));
        assert!(!should_trigger_external_ole_drag(true, false, 1105.0, 300.0, 1100.0, 760.0));
        assert!(!should_trigger_external_ole_drag(false, true, 1105.0, 300.0, 1100.0, 760.0));
    }

    #[test]
    fn floating_menu_clamps_to_monitor_work_area_and_flips_submenu_near_edge() {
        let (x, y, left_sub) = compute_floating_menu_screen_rect(200, 200, 282, 500, 248, 0, 0, 1920, 1040);
        assert_eq!((x, y, left_sub), (200, 200, false));
        let (x2, y2, left_sub2) = compute_floating_menu_screen_rect(1850, 900, 282, 500, 248, 0, 0, 1920, 1040);
        assert!(left_sub2);
        assert!(x2 >= 8 && y2 + 500 <= 1040);
        assert_eq!(compute_drag_capsule_screen_pos(100, 200, 96), (116, 220));
        assert_eq!(compute_drag_capsule_screen_pos(100, 200, 144), (124, 230));
    }

    #[test]
    fn selected_row_drag_preserves_multiselect_and_defers_collapse_until_release() {
        // Already-selected single row (filename OR blank column): arm drag immediately, no collapse needed
        assert_eq!(should_defer_multiselect_collapse_and_drag(true, 1, false, false), (true, false));
        // Already-selected row in a multi-selection: preserve full selection for drag, defer collapse to mouse-up
        assert_eq!(should_defer_multiselect_collapse_and_drag(true, 3, false, false), (true, true));
        // Ctrl or Shift modifiers must go through normal toggle/range click logic
        assert_eq!(should_defer_multiselect_collapse_and_drag(true, 3, true, false), (false, false));
        assert_eq!(should_defer_multiselect_collapse_and_drag(true, 3, false, true), (false, false));
        // Unselected row goes through normal click/marquee logic
        assert_eq!(should_defer_multiselect_collapse_and_drag(false, 2, false, false), (false, false));
    }

    #[test]
    fn drag_capsule_feedback_uses_ctrl_and_same_drive_and_keeps_target_label() {
        assert_eq!(
            format_drag_capsule_feedback(2, false, true, Some("parent_dir")),
            (false, "移动 2 项 → parent_dir".to_string())
        );
        assert_eq!(
            format_drag_capsule_feedback(2, true, true, Some("parent_dir")),
            (true, "复制 2 项 → parent_dir".to_string())
        );
        assert_eq!(
            format_drag_capsule_feedback(1, false, false, Some("F:\\")),
            (true, "复制 1 项 → F:\\".to_string())
        );
        assert_eq!(
            format_drag_capsule_feedback(3, false, true, None),
            (false, "移动 3 项".to_string())
        );
    }
}
